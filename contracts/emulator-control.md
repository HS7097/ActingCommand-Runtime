# Emulator instance control

Runtime slice #316-B. `RuntimeOperation::ControlEmulatorInstance { instance_alias, action }`
starts, stops or restarts the emulator instance itself through the provider that discovered it.
It is the only path that dispatches the vendor's documented `control` subcommand. A restart is
a Stop phase and then a Start phase composed by the host (Workflow #381 B, "Restart" below);
the vendor's `control ... restart` is never dispatched. The application lifecycle inside a
running instance (`ApplicationLifecycle`) is unchanged.

## Operation and origin gate

- `action` is `start`, `stop` or `restart` (`EmulatorInstanceAction`, snake_case). No lease or
  holder id is part of the request: the host takes the instance's key for it (see "The
  operator's claim and the fence").
- `RuntimeRequest::validate` admits the operation from every envelope of the client set since
  Workflow #434 LAB-6S1b (0.12.58; [lab-two-entries.md](lab-two-entries.md) §2.4), the Lab's
  `(Lab, Lab)` included. Before it, it admitted it only when `(actor, source)` was `(User, Ui)`
  or `(Cli, Cli)`, every other origin being `invalid_emulator_control_origin` (retired). The
  scheduler sends no request, and there is no policy that restarts the emulator by itself. The startup package (slice
  #316-B3, "Startup package hook" below) is the one thing a successful `start` / `restart`
  sets in motion: a configuration-declared, fully ledgered contained task, not a restart.
- The instance must be a registered physical instance (`fixture_execution_scope_forbidden`
  otherwise).
- (Workflow #437 MAPP-1b, since 0.12.57; [device-group.md](device-group.md), "Device-level
  actions"; [v012-register.md](v012-register.md) §1.330.) A member of a device group of several is
  refused before any device step and before its intent with `device_group_action_refused`
  (`alias` the member, `operation` `control_emulator_instance`). A control of one member would
  rebind and refresh that member only and leave the other members' endpoints and device facts as
  they were. In the same group, the configured start (`start_emulator`), the idle action and the
  ladder's `emulator_restart` rung are refused at assembly, so no path of the first slice stops or
  starts the emulator of a group of several. A group of one is unchanged.

## The operator's claim and the fence

<!-- Workflow #369 S6b (H-4): emulator control as a holder of the instance's key. -->
Since Workflow #369 S6b (model-369-queue H-4) an emulator control is an operator claim on the
instance's key in its one queue (`ClaimKind::EmulatorControl`, holder minted by the host, the
scheduler's default lease TTL, the request's own connection):

- **Its turn.** After its `command.received`, the request waits at most 5 s for the key (W-3).
  A free instance with no eligible waiting claim grants it at once (`lease.requested`,
  `scheduler.admitted`, `lease.granted` under the request's links); otherwise it waits as an
  operator entry (`lease.requested` + `scheduler.queued`), which a scheduling pause does not
  hold back. Not granted within the 5 s, its entry is removed and the request is refused
  `lease_queue_expired` (`RuntimeErrorCode::QueueExpired`, receipt state `denied`; detail
  `timeout_ms=5000`, `holder_kind=<the holder's kind>` when the instance has a holder,
  `queue_position=<n>`): one `scheduler.denied` `lease.queue_expired` at Warning under the
  request's links is the receipt's terminal, and nothing is driven. A restart is one claim.
- **A stopped instance.** The claim takes neither the bound-endpoint check nor the
  performance-control lease gate, and is granted with drain capacity (Q-2a), so a pending
  (stopped) instance can be started; no `instance_not_running` is recorded for it.
- **One hold.** The claim holds the key through the Stop, the Start, the ADB baseline and the
  connection preparation. It is renewed before the provider step, to the step's bound plus 5 s
  (a Stop 245 s, a Start 250 s with the ADB baseline, including the name reads;
  each phase of a restart separately), and
  again before the preparation, to 30 s plus 5 s, before the action's `command.validated`
  (Q-5; review L-3). A renewal is recorded as every renewal is (`scheduler.admitted`,
  `lease.transition_intent`, `lease.renewed`, Info, under the request's links). A refused
  renewal (`lease_expired`, `lease_missing`) ends the hold with the action's failure pair
  (`command.rejected` + `runtime.failed`) carrying that code.
- **The fence.** Under the per-instance admission guard, held across the device steps so no
  keyless observe meets the changing emulator, the request is fenced on its own key: the
  instance's lease must be that key (lease id and holder id), unexpired, with no destructive
  step open; otherwise the request is denied `emulator_control_busy` (`RuntimeBusy`, receipt
  state `denied`; the `runtime.failed` record's outcome carries `fence=<active_lease |
  lease_expired | destructive_step_active | preemption_pending | takeover_cooldown |
  queued_lease_requests>` as the `raw_text` of a `foreign_other_error` link, from
  `monitor_recovery_admission`). Other holders, waiting claims and the
  takeover cooldown are met in the queue, not by the fence. A concurrent READ-ONLY observation
  such as `capture_sequence` / `observe` holds no key: it fails typed with `capture.failed` once
  the session is closed.
- **The end.** The hold ends with the request's explicit release (`lease.transition_intent`,
  `lease.released` under its links), after the action's records: after a `start` / `restart`
  whose preparation passed it hands the key to the startup package's claim ("Startup package
  hook"). A hold that hands no startup claim over (a stop, a failed preparation) first cancels
  the instance's queued startup claim; then, after a failed preparation that admits a ladder,
  the release hands the key straight to that ladder ("Stuck-recovery ladder"); otherwise it
  hands the key to the next eligible claim, or frees the instance. A failed action ends the
  key as a failed lease end does (`lease.released` under the lease's own links, the key handed
  on), except after an unconfirmed close, which keeps it. Since Workflow #369 S6c a failed
  action that hands no startup claim over, one whose provider step itself failed included,
  first cancels the instance's queued startup claim as well (coordinator ruling on review #716,
  item 1).

## Close before the action

For every action (`start` included since slice #316-B2, because a session must not outlive the
endpoint it was opened on) the instance's retained device session is closed first through
`close_retained_instance_while_guarded` under the control's key (the daemon keeps running; other
instances are untouched; closing when no session is open is a no-op); a close failure is recorded
through the existing session-close lifecycle path and fails the request. After `start` /
`restart` of a device self-checked instance the connection preparation phase
(`runtime-fact-store.md`) reopens the session on the control's key, with no dedicated preparation
lease, and keeps it open (Workflow #191 H: the session belongs to the instance and only an
external command disconnects it; an instance outside the multi-Nemu gate closes it again, as
before). After `stop` nothing reopens it; it opens on its next use.

## Tool dispatch, timeouts and wait criteria

`actingcommand-device::mumu_manager::control_instance(manager_path, index, action, wait)`:

- Dispatches `MuMuManager.exe control -v <index> launch | shutdown` (no console window),
  bounded by `MUMU_MANAGER_CONTROL_TIMEOUT` = 60 s. A `restart` reaching it is refused before
  any vendor command with the device stage `mumu_manager_restart_refused` (effect
  `not_performed`); the host never passes one (Workflow #381 B, coordinator answer D4). The vendor documents only the
  syntax: no return value, exit code, JSON or blocking behaviour. A non-zero exit
  (`mumu_manager_control_exit`; the exit code equals `errcode` when an envelope is present) or
  an `{"errcode","errmsg"}` envelope with `errcode != 0` and exit 0
  (`mumu_manager_control_errcode`) is a typed failure carrying the exit code and a bounded
  (<= 1 KiB, control characters other than `\n` `\r` `\t` stripped) stdout+stderr summary.
  `{"errcode": 0, "errmsg": ""}` with exit 0 is the success acknowledgment (observed, below)
  and the readiness wait proceeds; an `errcode` of `0` is never read as a failure by any
  `MuMuManager` reader. A spawn failure is `mumu_manager_run`; an expired 60 s bound is
  `mumu_manager_timeout`.
- Then polls `info -v <index>` every 1 s, each poll bounded by `MUMU_MANAGER_COMMAND_TIMEOUT`
  = 10 s, through the lax reader `read_instance_state` (`InstanceState`): the flat and the map
  shape are both accepted, `adb_port` and `player_state` may be absent (a stopped instance
  has neither), the booleans and a consistent `index` are required, `launch_err_code` /
  `launch_err_msg` default to `0` / empty when absent. The answer has a second member for an error,
  `error_code` (both 0 while nothing is wrong); which of the two carries the tool's launch time-out
  (below) was not observed, so since 0.12.205 either one does, and it is the `launch_err_code` of this
  contract; any other `error_code` is not read. A poll whose 10 s bound expires
  (`mumu_manager_timeout`, observed while stopping) is no observation yet: the loop keeps
  polling until the action deadline. Only an envelope with `errcode != 0`
  (`mumu_manager_errcode` / `_entry` / `_exit`), a shape or other typed reader failure
  (`_shape`, `_decode`, `_json`, `_output_bound`, `_run`) or, during a `start`, a
  `launch_err_code` other than 0 and the tool's own launch time-out (below) ends the wait early.
- Success: `start` when `is_process_started && is_android_started && adb_port != 0`, or (since
  0.12.205) when the answer contradicts itself as "A status that contradicts itself" says: the
  outcome then carries the tool's `launch_err_code`, and the host confirms the emulator by its name
  and then by ADB before the start counts as done; `stop`
  when `!is_process_started` and no vendor device process of the instance is left (below).
  Default waits `MUMU_MANAGER_STATE_WAIT_START` = 120 s and `MUMU_MANAGER_STATE_WAIT_STOP` =
  120 s (raised from 60 s: `info` may not answer for more than 30 s while the instance is
  stopping), counted from the moment `control` returned.
- Stop's process check (Workflow #381 B F2, review M2): a stop is confirmed only when `info`
  reports `!is_process_started` **and** the system process listing shows no `MuMuNxDevice.exe`
  carrying `-v <index>` (observed on 10-09: Android stopped in about 11 s, the vendor's device
  process lived 41 s). The listing runs only after `info` reported the process stopped, at most
  once per `MUMU_MANAGER_PROCESS_LIST_INTERVAL` = 5 s, each one bounded by
  `MUMU_MANAGER_PROCESS_LIST_TIMEOUT` = 10 s (one PowerShell `Win32_Process` query, 1-3 s in
  practice, no console window). A listing that fails or passes its bound is a failed listing:
  `info`'s answer confirms the stop and the outcome records `device_process_present=unknown`
  (a warning, below); a failed listing never becomes a timeout. The outcome of a stop carries
  `device_process_present` (`false`, or `unknown`); a failed stop carries `true` when its last
  listing still showed the device process, `unknown` otherwise. A stop's worst case is 60 s
  (`control`) + 120 s (wait) + 10 s (last poll) + 10 s (last listing) = 200 s.
- Failure: a `start`'s `launch_err_code != 0` (`mumu_manager_launch_error`, carrying
  `launch_err_msg` in the summary) at once, or the deadline (`mumu_manager_wait_timeout`, carrying
  the last observed
  state, or `no observation` when no poll answered, and the counts of expired and failed polls).
  Since 0.12.205 the code the tool notes when a launch passes the tool's own bound of about 30 s
  (-30105, in `launch_err_code` or `error_code`) does not end the wait, since the virtual machine goes
  on coming up: the start waits on to
  its one deadline, which leaves it about 90 s after that bound, and sends no second launch. An
  instance that has not come up by then, its last answer still carrying the code, fails
  `mumu_manager_launch_error` there, with the whole time waited. A `stop` reads no
  `launch_err_code`: its answers still carry the one of the launch before it, and only the instance
  being gone confirms it (before 0.12.205 such a stop failed `mumu_manager_launch_error` although the
  tool had stopped the instance).
  EMU-BIND A (since 0.12.28): during a Start's wait a poll that `info` refuses (a non-zero exit,
  an errcode envelope, a shape error or another typed stage) is no observation yet, as an expired
  poll is, and the wait goes on to its deadline, which then carries the last refusal's text; the
  observation of 6.5.7.0 below (`info` answered throughout the launch) does not hold on 6.8.4.0,
  whose `info` exited non-zero once while the VM of the first launch after a reboot came up.
  During a Stop's wait an `info` refusal still ends the wait at once with its typed stage.
  EMU-BIND C (Fail Loud): a failure that a refused poll ended or followed carries that poll's own
  text (its exit status, stdout and stderr) after the control command's output in the summary,
  which the failure record links as `foreign_mumu_manager_error`; `exit_code` stays the control
  command's.
- `player_state` is undocumented: it is recorded opaquely and never branched on, but for its
  `start_finished` in a status that contradicts itself (below), where ADB decides.
- The hidden `api` subcommand is never dispatched.

## A status that contradicts itself (since 0.12.205)

Observed on a production host: a launch took longer than the vendor tool's own bound (opening the
system disk the instances of one Android version share was slow). The tool noted its launch time-out
and left the virtual machine alone, which came up half a minute later. From then on `info` carried
that `launch_err_code` and answered `is_android_started: false`, while the same answer gave the ADB
port and `player_state` `start_finished`, until the instance was next shut down. Taken at its word the
instance was off: bound to nothing, given no work, and not restarted either, since its process ran.

- **The answer.** `is_process_started`, not `is_android_started`, `launch_err_code != 0` (or the tool's
  launch time-out in `error_code`), an `adb_port` and `player_state` `start_finished`, all five. The
  answer for one index has each of these members, and `start_finished` is what an instance that runs as
  it should carries. Every other answer is read as it stands and costs nothing more; one that says
  Android started is taken so whatever else it carries.
- **The name first.** Only an answer found to be of the instance's own emulator
  ([provider-startup.md](provider-startup.md), "The emulator under a number") is settled. One without a
  name, with an unsettled one or of another emulator is handled as that section says, and no port it
  gives is bound or asked for anything; the answer a start ended with is no exception (below).
- **ADB decides.** One probe (`ensure_device`, as the ADB baseline's, at most 5 s) at the reported port,
  bound or not, through the instance's own adb. Answered, the emulator is running; silent, it is as the
  tool says. An adb child the probe leaves unconfirmed fences the instance, as every ADB check's does.
  No other device is connected to or asked.
- **Where.** Every read that decides whether the emulator is on: the watch's polls, a self-check's first
  read, the last read of a watch, recognition or idle wake claim, the read after a failed control, and the read
  of the name just before a start. That last one, answered, sends no launch: the emulator is up, and the
  start goes on as one that ended (binding, ADB baseline, preparation, startup package), its
  `command.validated` with effect `not_performed`. So does the configured start at a daemon start, whose
  discovery read the instance as stopped. A console's window and an on-demand discovery's reading ask
  nothing of their own and go by ADB's last answer to one of these; both need the name too, and the
  discovery reads the denial from `player_state` and the port alone, the launch error being known from
  the read ADB was asked for.
- **A start that came up late** needs its name: an answer without one, or of another emulator, binds and
  asks nothing and ends the start as refused, `emulator_state_read_failed` or, the instance held,
  `emulator_control_unavailable`, its effect `indeterminate`. The emulator is left running, and a later
  poll that names it as the instance's own recognizes it. Named, its reported port is bound, and its ADB
  baseline wait ("Cold start") lasts at least what the start's own wait had left. ADB silent to its end,
  the start fails
  `emulator_control_adb_not_ready` with the tool's code as `launch_error_code` and the whole time
  waited as `elapsed_ms`. An `emulator_control_failed` for a launch error carries `launch_error_code` too.
- **Recorded** as `emulator_status_contradictory` (warning; `alias`, `launch_error_code`, `adb_port`,
  `running` whether ADB answered, and ADB's failure as the cause when it did not): a
  `device_state_observed` record under the instance and a report line, once for as long as the tool goes
  on so and ADB's answer stays the same. An answer that agrees with itself, or a confirmed stop, ends the
  stretch. With answers that agree nothing of this section is asked or recorded.
- **Cleared** only by the vendor tool, when the instance is shut down. The Runtime writes nothing of the
  tool's and stops no emulator for it.

## Restart (Workflow #381 B)

An operator `restart` (the Lab's `emu restart`, MCP `ac_emu_restart`) is a Stop phase
and then a Start phase under one instance admission guard, each through the same drive path as
`stop` and `start` (fence, close before the action, provider control, rebinding, self-check
invalidation, ADB baseline after the Start), as the ladder's emulator-restart rung does. Each
phase is its own provider call with its own deadline, measured from its own `control` return:
the Stop with `MUMU_MANAGER_STATE_WAIT_STOP`, the Start with `MUMU_MANAGER_STATE_WAIT_START`;
the vendor's `restart` verb is never dispatched (the 10-09 incident: the vendor's self-restart
of its shell was lost when that shell's own shutdown hung, and the instance stayed stopped).

- The Start follows a confirmed Stop, or a Stop that ended in `mumu_manager_wait_timeout`. After
  any other Stop failure (`control_exit`, `control_errcode`, `run`, `launch_error` and every
  other stage) no Start is dispatched.
- #411 A50: the Start is dispatched only after the old VM has exited. After a Stop that ended in
  `mumu_manager_wait_timeout`, the restart reads the emulator status as a self-check does
  (`MuMuManager info`, bounded): the bounded read after the Stop's failure (else the failure's
  last observation), then one read every 500 ms on the Runtime clock, until one reads the
  process stopped, at most `emulator_control.restart_exit_wait_ms` (default 60 s,
  [runtime-config.md](runtime-config.md)); a failed read is no observation. Still running at the
  bound, the restart fails `emulator_restart_previous_instance_running` (its `caused_by` the
  Stop's `emulator_control_wait_timeout`) and dispatches no Start, so the new instance never
  comes up on another ADB port beside the old one. The key is renewed to the wait's bound first.
  A confirmed Stop needs no wait (the device's own `info` read showed it stopped). The ladder's
  emulator-restart rung drives its Stop through the same path and waits the same way.
- #503 EMU-UNSTOP (since 0.12.128; the owner on 2026-12-03: a hung emulator may be recovered by
  the Runtime itself): while `emulator_control.end_unstoppable_instance` is true (the default;
  [runtime-config.md](runtime-config.md)), still running at that bound (and no shutdown
  requested) the restart first ends the instance's own emulator process ("An instance's own
  processes" below), and only when it ended nothing does it fail as above. Ended, the status is
  read again the same way for at most the same bound (EMU-HANG H5, since 0.12.139: the key is
  renewed before each wait to its bound and the last status read including its possible
  confirmation, 20 s, and before the end, not after it, to a fresh 20 s name check, the end's
  5 s, the second wait and its last read with confirmation, so no
  refused renewal follows an ended process);
  read stopped, the Start follows as after any expired Stop, and the Stop's failure
  (`emulator_control_wait_timeout`, an operator restart's `emulator_restart_stop_failed`, the
  rung's Stop record) carries `ended_process_count` 1. Still running then (its virtual machine,
  which is never ended, may hold it), the restart fails `emulator_restart_previous_instance_running`
  with `instance_process_problem` `still_running` and `ended_process_count` 1, `elapsed_ms` both
  waits, and dispatches no Start, so the new instance still never comes up beside the old one.
  Nothing ended, the failure says why in `instance_process_problem` (`unread`,
  `processes_unlisted`, `root_unknown`, `command_line_unreadable`, `created_unreadable`,
  `not_found`, `several_found`, or `end_failed` with the system's `os_error`). Only here, and at an
  automatic Stop (below), does the Runtime end a process of an emulator: a person's, an agent's or
  the Lab's single `stop`, any other Stop failure and a `start` end nothing. With the key false
  nothing of this is read, recorded or ended, as before 0.12.128.
- EMU-HANG H1 (since 0.12.139; the coordinator's rulings of 12-06: an idle Stop of a hung emulator
  failed at its readiness wait again and again, until a person's restart ended the instance's
  emulator process). An automatic Stop, the idle action's `stop_emulator` (relief's stop goes
  through it too), that ended in `mumu_manager_wait_timeout` waits for the old emulator to exit as a
  restart's Stop does: its key renewed to the wait's bound first, the status read for at most
  `emulator_control.restart_exit_wait_ms`, and still running at that bound, with the key true, the
  end of the instance's one own emulator process and the same wait again. Once it reads stopped the
  Stop counts as stopped and ends as a Stop that returned its emulator stopped: the start gate's
  share of it ended, `emulator_stop_process_unverified` (no listing of the device's own ran), the
  endpoint back to pending, the facts invalidated, `command.validated`; so the idle action is done
  and the instance sleeps owing its wake, a cold start. Still running (nothing ended, several or
  none found, a process that could not be read, the end refused, still running after the end, or
  with the key false), the Stop fails as before with its `emulator_control_wait_timeout`, which
  then carries `instance_process_problem` (`unread` with the key false) and `os_error`,
  `ended_process_count` as above; the idle check then holds the instance's idle actions back for a
  while ([runtime-config.md](runtime-config.md), "What wakes an idle instance", H2). Fix round 1
  (H6): just before the end, an automatic Stop looks at the instance once more; held by a
  scheduling pause (its own or the global one, whatever its reason) or with an operator's request
  (a person's, an agent's, the Lab's) waiting for it, it ends nothing and fails the same way with
  `instance_process_problem` `instance_held`: the Runtime ends no process of an instance a person
  has taken over. A person's, an agent's and the Lab's `stop`, and both restarts (which do not ask
  this), are as before.
- A restart succeeds only when both phases are confirmed; it then ends exactly as a successful
  start does (connection preparation, startup package scheduling; #411 A50: the package is
  queued whether or not the preparation passed; #411 A71: also while a pause holds the
  instance, and it then runs after the resume), and the
  receipt result is
  `EmulatorInstanceControlled { action: restart, .. }` with `elapsed_ms` the whole request's
  provider and ADB baseline time.
- A restart whose Stop was not confirmed by its provider control fails
  `emulator_restart_stop_failed` (phase `stop`) whatever its Start did; a confirmed Stop
  followed by a failed provider control of the Start fails `emulator_restart_start_failed`
  (phase `start`). Every other failure of a phase (a busy fence, a session close, a rebinding,
  the ADB baseline) fails the restart with its own code, as for `start` and `stop`.
- Bounds: each dispatch allows 20 s for the name and its possible confirmation. A Stop phase
  allows 200 s for the vendor and 20 s to check its state after a failure. A Start allows
  200 s for dispatch, readiness and confirmation, then 30 s for ADB. The client
  waits 1315 s for a restart's receipt ("Client and CLI"; 445 s before #411 A50 added the wait
  for the old VM, at most `emulator_control.restart_exit_wait_ms`, whose maximum is 300 s; 745 s
  before #503 EMU-UNSTOP added the end, 5 s allowed, and the second wait of the same bound).

### An instance's own processes (#503 EMU-UNSTOP, since 0.12.128)

What a running instance is made of, as the coordinator's read of the production host's process
list found it on 2026-12-03 (observations, not vendor guarantees): two processes of its own, and
processes every instance shares.

- Its emulator process, `MuMuNxDevice.exe`, under the installation root's
  `nx_device\<version>\shell`, a child of the host program, which shows its window. Its command
  line is the program, unquoted (a doubled separator seen in it), then `--vm
  MuMuPlayer-<version>-<index>`; the one a person ended on 12-01 read `MuMuNxDevice.exe -v
  <index>`. Both shapes are read.
- Its virtual machine, `MuMuVMMHeadless.exe`, in the vendor's hypervisor directory (not under the
  installation root), a child of the hypervisor service, its command line `"<program>" --comment
  MuMuPlayer-<version>-<index> --startvm <id> --vrde config`.
- Shared, no instance's: the host program `MuMuNxMain.exe` and its helpers, the hypervisor
  services (`MuMuVMMSVC.exe`, `MuMuNxSVC.exe`), the vendor's command line.

A process is the instance's own only when all of this holds: it is of the emulator process's
image; its command line could be read and names the instance's number and no other (`-v <index>`,
or `--vm MuMuPlayer-<version>-<index>` whose part after the last `-` is the number), the number
compared whole, so `-v 8` is not `-v 80` nor `MuMuPlayer-12.0-0` `MuMuPlayer-12.0-10`, and any
other value after either option is doubt; the program it runs lies under the installation root
(the parent of the directory of the vendor command line the instance's discovery binding names):
its image path, or, when that cannot be read, the program its command line starts with (up to the
closing quote, or without quotes up to the image name), compared without regard to ASCII case,
`/` as `\`, a verbatim prefix as its plain form and a run of separators as one; its creation time
could be read and is before the time its Stop was sent (the Runtime clock, read once just before
the Stop's `control`). Exactly one such process, with no process of that image whose command line
could not be read and none whose creation time could not be, is ended, by its id and only while
its id names the process of that creation time (one that has exited by then counts as ended),
waited for at most 1 s; the provider reads afresh for the end. Anything else ends nothing. The
virtual machine is never ended: on 12-01 ending the emulator process alone let the next restart
come up, and nothing yet says the virtual machine needs ending; a virtual machine whose command
line names the instance in `--comment` is only noted. The host program, its helpers, the services
and every other instance's processes are never read as the instance's own.

Records. Every Stop of any kind (an operator's `stop`, either restart's Stop, an idle stop) reads
the instance's own processes just before its `control`, ending nothing, while the key is true and
the provider can read them: `emulator_instance_processes_read` (info; `alias`, `count` of its own
emulator processes, `virtual_machine_found`, and `instance_process_problem` when no one of them
would be ended), so a person sees on every Stop whether the read finds a running instance's
process. The end is `emulator_instance_process_ended` (warning; `alias`, `count` 1, `pid`). Each is
a `runtime.failed` record under the instance and a daemon line, and carries no path, command line
or other detail of the machine. A provider without a discovery binding for the instance, or a
platform without a process table, reads nothing and records nothing, and the restart's failure then
says `unread`.

### Observed on MuMuManager 6.5.7.0 (acceptance run of #437; observations, not vendor guarantees)

- `control -v 2 launch` returned in about 1 s with exit code 0 and stdout exactly
  `{"errcode": 0, "errmsg": ""}` (35 bytes, stderr empty). It does not block: 5 s later
  `info -v 2` showed `is_process_started=true`, `is_android_started=false`, `adb_port=16448`,
  `player_state="starting_rom"`; about 15 s later `is_android_started=true`,
  `player_state="start_finished"`. `info -v 2` answered normally throughout the launch.
- `control -v 2 shutdown` (dispatched by the Runtime) also exited 0; the instance went to
  `player_state="stopping"` with `is_android_started=false` while `adb_port` was still
  present, and during that phase `info -v 2` did NOT answer for more than 30 s (a bounded poll
  expired). A stopped instance answers `info -v 2` with a FLAT object:
  `{"android_version","created_timestamp","disk_size_bytes","error_code":0,"hyperv_enabled","index":"2","info_source":"rpc","is_android_started":false,"is_main","is_process_started":false,"name"}`:
  no `adb_host_ip`, no `adb_port`, no `player_state`, no `launch_err_code`, and the key is
  `error_code` (not `errcode`), so it is not an envelope.
- `info -v all` lists a stopped instance with those same flat fields (no `adb_port`).

### Observed on MuMuManager 6.8.4.0 (production host, 10-29, after a machine reboot; observations, not vendor guarantees)

- The first `control -v <index> launch` after the reboot exited 0 with `{"errcode": 0, "errmsg":
  ""}`; its VM process appeared about a second later, and about a second after that one
  `info -v <index>` poll exited non-zero. A later `info` read the instance running. Before
  EMU-BIND this ended the Start as `emulator_control_failed` with the launch's output only, and
  the running emulator kept its endpoint pending until a person started it ("Emulator watch",
  recognition).

## Cold start (slice #316-B2)

A configured instance that discovery reports stopped is bound PENDING at startup instead of
refused (`contracts/provider-startup.md`): the registry entry carries the discovered facts and
the host the binding will be completed with, but no port; the startup `runtime.instance_bound`
event carries `binding_source: discovered` with the discovered index, name and provider version
and with `adb_host` and `adb_port` omitted; the Lab's `status <instance>` reports `adb_port: null`
for it. Nothing is ever bound with a guessed port. A stopped instance elsewhere in the inventory
does not break discovery either. An instance whose entry discovery did not resolve is not pending:
no emulator is known for it, and every control of it is refused `emulator_control_unavailable`
until a later start, or a change of the entry the running Runtime takes, resolves the entry
(`contracts/provider-startup.md`, "An entry the discovery does not resolve", since 0.12.200).

Every command to the vendor's tool goes by the number, so just before one is sent the Runtime reads the
name of the emulator under it (since 0.12.200; `contracts/provider-startup.md`, "The emulator under a
number"). Where that is another than the instance's own, nothing is sent, a stop neither: a control ends
`emulator_control_unavailable` with `emulator_name_mismatch` as its cause (a configured start as held, below),
a restart whose old emulator did not exit ends no process, and an emulator a start found to be another only
once it ran is left running, bound to nothing. If a different name cannot be confirmed or refuted
by the next read, the attempt alone is refused, including during an old-VM wait. A forced process
end or another launch after host withdrawal always requires a fresh positive check. A watch claim
must also obtain a name on its status
read and its last check before Start; an unnamed answer is a failed read, not authority to start.

While the binding is pending, every path that would open the instance's device session refuses
typed before any backend is touched, host code `instance_not_running` (`invalid_request`,
receipt state `denied`):

- lease acquisition (`acquire_lease` and `queue_lease`, before the scheduler prepares or queues
  anything) and read-only observation (`observe`, `capture_sequence`, `observe_contained_page`,
  after `command.received`) record `command.rejected` (diagnostic `runtime_diagnostic`, effect
  `not_performed`, the receipt terminal) plus one `runtime.failed` (stage
  `runtime_lifecycle_operation_cleanup`) whose outcome names the alias as the `raw_text` of a
  `foreign_other_error` link (`instance_alias=<alias>; adb_endpoint=pending; ...`);
- the monitor probe records `monitor.failed` (diagnostic `runtime_diagnostic`, runtime code
  `invalid_request`) plus the same `runtime.failed` instead of a command event, and the probe
  is rescheduled as after any other refusal.

Explicit entries and fixture instances are never pending. The registry keeps one last typed
guard so nothing can bypass the host checks: `open_input`, `open_capture` and
`control_application` on a pending entry fail with a device error at stage
`adb_endpoint_pending` (category `protocol`).

**An instance asleep by its idle action** (#486 ASLEEP-4, since 0.12.82;
[v012-register.md](v012-register.md) §1.520, the coordinator's ruling 4 of 11-23). A self-check
reads the emulator's status first (#411 A48,
[runtime-fact-store.md](runtime-fact-store.md), "Emulator status first"); when that read finds no
emulator process on an instance whose idle action holds its emulator stopped (`stop_emulator`, or
`auto`'s highest tier, its wake not come: `IdlePlanner::emulators_held_stopped`), the instance is
asleep, not broken. The check still ends `instance_not_running` (stage `read_instance_state`): its
answer names that code as its `failure_code`, nothing opens, the instance stays unavailable and
asleep, and a failed check's other steps happen as before. Nothing of it is recorded: no
connection-preparation `runtime.failed` for the step and no `instance_preparation_finished` for the
preparation, whose error-severity records said a failure where the idle action's own
`instance_idle_action` record of the stop already says the emulator is stopped. So a person's
the Lab's `emu selfcheck`, a placement's self-check and an instance resume's
reconnect on a sleeping instance leave no error in the ledger. A start records nothing for it
either: the start prepares no instance whose emulator its restored idle action holds stopped
(ASLEEP-1). Production 0.12.81 on 11-23: such an instance got an error-severity
`instance_not_running` at a start after a deployment and at a placement's self-check. An instance
not running for any other reason (its emulator stopped by a person or outside the Runtime, a status
read that failed on a pending binding, an instance whose idle action closed only its application)
keeps both records, of error severity, as before. No code, severity or answer moved.

Emulator control itself works on a pending instance: its claim, the fence and the close-before
step do not require a bound endpoint (Workflow #369 Q-2a). After a successful Start (a `start`, or a restart's Start phase), still
under the per-instance admission guard, the registry binds the entry to the host it was
registered with and the port the control outcome reported (`EmulatorControlOutcome.adb_port`), the host refreshes its
`registered_instances` record (endpoint and audit endpoint together, under the registry lock
that every identity check now also holds), and one more `runtime.instance_bound` event for the
instance (same discovered fields, now with `adb_host` and `adb_port`, linked to the control
request) is appended after `command.validated` and before `runtime.fact_recorded`. A running
outcome that carries no port fails typed with `emulator_control_endpoint_unresolved`
(`backend_operation_failed`, receipt state `failed`, effect `indeterminate`); the binding stays as
it was and the request may be repeated.

Nemu target resolution (CAP-IDX, since 0.12.27). A discovery-bound entry's capture takes its
MuMu index from the binding (`instance_index`), never from the ADB port: the registry gives the
Nemu IPC capture the bound index when the entry is built and on every rebinding. MuMu takes the
next free port when an index's base ADB port is still busy at launch, so a started instance can
be bound to a shifted port; capture opens it with the bound index. A port that derives a
different index (another index's base port) is still refused, nemu resolution reason
`target_identity_mismatch`. Before a Nemu IPC capture or paired session opens on a port that is
not the index's base port, the registry reads `info -v <index>` once (the bounded read of "State
after a failure" below, never `api`) and requires the reported `adb_port` to be the bound port.
Otherwise the open is refused with `target_identity_mismatch`, its cause naming both ports (a
failed read refuses with the read's error, `target_identity_unavailable` when it carries no
reason of its own); outward it is `capture_backend_open_failed`, or `paired_backend_open_failed`
for a paired session, and only that instance is affected. On the base port nothing extra is
read. An entry without a discovery binding derives the index from its port by the same strict
rule: only a base port derives one (the former tolerance of two ports either side is gone).

Lease queue/acquire uses only the stable instance identity to locate its admission lock.
After acquiring that lock it resolves the current Host/registry binding again; the endpoint
check and scheduler preparation, queue context and commit use that same current binding.
Stop/start cannot admit or reject a waiting lease request using its earlier endpoint snapshot:
while the control holds the instance's key no other lease is granted on it (Workflow #369 H-4),
and the device-registry endpoint gate remains.

ADB baseline (slice #316-B3): the vendor reports `running` a few seconds before adbd answers,
so a bound Start succeeds only once the ADB baseline answers. Still under the
admission guard, after the rebinding, the host probes the bound endpoint (`ensure_device`
with a connect attempt allowed) every 500 ms against one absolute 30 s deadline; the probes are not recorded,
the wait is part of the receipt's `elapsed_ms`. Each get-state/connect/get-state command uses
only its remaining budget, checks shutdown before spawn, during process polling and before
success, and the next poll/sleep shares that deadline. The existing bounded process/pipe
cleanup remains mandatory and can finish after the execution deadline; no late success or
hard FFI cancellation is claimed. Original command errors and unconfirmed cleanup survive;
an unconfirmed cleanup of the wait's own ADB child or pipe fences the instance and fails the
action with `instance_resources_fenced` ("Resource fence" below, Workflow #387 D1c-G); it ends
the Runtime only where no fence may take it. Other callers retain their default command
timeouts; the client receipt budgets are in "Client and CLI". A timeout fails typed with
`emulator_control_adb_not_ready` (`backend_operation_failed`, receipt state `failed`, effect
`indeterminate`; the `raw_text` of its outcome's `foreign_other_error` link carries the alias,
the port, the milliseconds waited and the last ADB error): `command.validated`, the second
`runtime.instance_bound`, `device.connected` and the startup package are all withheld, the
binding keeps the reported port, and the request may be repeated. After a successful `stop`
the entry returns to pending and `status` shows `adb_port: null` again; no event beyond the existing `device.connected`
invalidation records that transition.

State after a failure (Workflow #381 B F4, review M3): after any failed provider control
(`start`, `stop`, either phase of a restart, the ladder's rung 3) the host reads the instance's
state once through the provider's read-only surface (`info -v <index>`, bounded by
`MUMU_MANAGER_COMMAND_TIMEOUT` = 10 s, no device session) and applies it, still under the
admission guard and before the failure is recorded:

- stopped (`!is_process_started`): the binding returns to pending, the `backend.selfcheck.*`
  facts are invalidated, `device.connected` is recorded `false` and the stop invalidations
  follow (`device.connected`, the foreground and the task facts, `device_closed`);
- running: the reported port is bound (a changed binding records one more
  `runtime.instance_bound` under the request's links) and the self-check facts are invalidated;
- no settled observation (the read failed, or the instance is between the two): when the vendor
  command ran (effect `indeterminate`) the self-check facts and `device.connected` are
  invalidated; otherwise nothing changes, so a refusal that changed nothing keeps a running
  instance connected.

A restart's Stop, or the rung's, whose old emulator reads stopped only in the wait for it to exit
("Restart" above; its process ended or not) applies the first of these then, before its failure is
recorded, so the registry reads that emulator off. Still running at the bound, or not read, it
leaves what the one read applied.

Each request still gets exactly one terminal.

A control command that passed its own bound (#411 A38; device stage `mumu_manager_timeout`, the
60 s `control` dispatch of a `stop` or `start`, of either phase of a restart, or of the ladder's
rung 3) is judged by that one read before anything is recorded. When the read shows the
requested state (a Stop: the process not started; a Start: running, with Android started and a
port), the step counts as done: one `runtime.failed` record `emulator_control_timeout_settled`
(warning, `stability_warning`) under the request's links carries the read (`process_started`,
`android_started`, `adb_port_present`), the command's time (`elapsed_ms`) and the timeout as its
`caused_by` link (`emulator_control_failed` with its vendor text), and the action goes on as a
confirmed one (rebinding, `command.validated`, and for a Stop, whose process listing did not
run, `emulator_stop_process_unverified` first). Any other read, or none, fails the step with the
existing `emulator_control_failed`, whose outcome now carries the read's `process_started`,
`android_started` and `adb_port_present` when the read answered. The read is a status read only:
nothing is dispatched again, and a readiness wait that expired (`mumu_manager_wait_timeout`)
keeps its own handling.

Note for #322 readers: the port recorded by the newest `runtime.instance_bound` of an instance
represents that instance from then on; older events keep the port they were recorded with.

The registry (`ExecutionBackendRegistry::control_instance`) serves discovery-bound entries only,
using the `MuMuManager.exe` path carried on the `DiscoveredInstanceBinding`; an explicit entry
refuses with `emulator_control_binding` (host code `emulator_control_unavailable`,
`invalid_request`, `denied`), a handset (`device.kind` `handset`, Workflow #398 RD-1b,
[device-binding.md](device-binding.md)) and a fixture instance likewise, and a provider without a control
surface keeps the trait default `emulator_control_support`
(`emulator_control_unsupported`). No device session is opened or touched by the registry path.

## Application state read

#402 HS-3 ([v012-register.md](v012-register.md) §1.271; since 0.12.39). The one MuMuManager call
outside discovery, emulator control and the state reads above:
`actingcommand-device::mumu_manager::read_application_state(manager_path, index, package)`
dispatches `MuMuManager.exe control -v <index> app info -pkg <package>` (no console window), which
the vendor's command reference documents as the query of one application's state, answering
`{"state": "running" | "stopped" | "not_installed"}`. It runs only before a paired Nemu session
opens (touch and capture `nemu_ipc`) whose configuration names no `nemu_app_index` and that holds
no resolution yet ([device-binding.md](device-binding.md), "Backends"): at most once per emulator
start in practice, never for a handset, never for any other backend, never while a resolution is
kept.

- Bounded by `MUMU_MANAGER_COMMAND_TIMEOUT` = 10 s like every read here, requiring exit 0 and
  strict UTF-8 JSON (`run_json`): a spawn failure is `mumu_manager_run`, an expired bound
  `mumu_manager_timeout`, a non-zero exit `mumu_manager_exit`, an `{"errcode","errmsg"}` envelope
  with `errcode != 0` `mumu_manager_errcode`; output that is not UTF-8, not JSON or over the bound
  is `mumu_manager_decode`, `_json` or `_output_bound`, and any other document (a `state` of
  another value included) `mumu_manager_shape`. The first group is `info_unavailable`, the second
  `info_malformed` (`nemu_app_index_problem`).
- The sibling `control -v <index> app info -i` and every mutating `control ... app` subcommand are
  never dispatched.
- The vendor publishes the call's syntax and one example answer only, not its behaviour on errors
  or while the instance starts, so its first real use is checked on an experimental instance before
  production runs it (#402, the coordinator's answer Q3). This contract describes the reader; the
  observations of that check are added here when it is made.

## Event shape

Every request is recorded intent -> result, all linked to the instance:

1. `client.cli_command` (Cli) or `client.ui_action` (Ui) and `command.received`, action
   `emulator.instance.start | stop | restart`. A restart then writes, for each phase under the
   restart's links, `command.received` with the phase's action (`emulator.instance.stop`, then
   `emulator.instance.start`) and the phase's own events below; on success the Start phase's
   `command.validated` is the receipt terminal (Workflow #381 B M1: the event sequence of a
   restart changed, its structure did not).
2. When a device session was open, the existing resource-close events of that session
   (`runtime.lifecycle_observed` with `resource_quiescence`, or the session-close failure).
3. On success `command.validated` with effect `performed` (the receipt terminal; since 0.12.205
   `not_performed` for a Start that found its emulator up and sent no launch, "A status that
   contradicts itself"), then after a Start one `runtime.instance_bound` carrying the resolved
   `adb_host` and `adb_port`, then `runtime.fact_recorded` for `device.connected` (and after a Stop a
   `runtime.fact_invalidated` with reason `device_closed`). A Stop that `info` alone confirmed
   because its process listing failed first records one `runtime.failed` at Warning,
   `emulator_stop_process_unverified` (`instance_id`, `device_process_present=unknown`,
   `stop_elapsed_ms`), under the request's links (on rung 3 the ladder's), before its
   `command.validated`.
4. On denial or failure `command.rejected` (the receipt terminal; diagnostic
   `backend_operation_failed` for tool failures, `lease_fencing_denied` for the busy denial,
   `runtime_diagnostic` otherwise; effect `not_performed` before the tool ran, `indeterminate`
   once it ran) plus one `runtime.failed` (stage `runtime_lifecycle_operation_cleanup`) whose
   `outcome` is the failure (ledger revision 3, Workflow #378 A3): the host code with the
   values `operation` (`control_emulator_instance`) and `runtime_code`. For a failed provider
   control the outcome also carries the device failure's observations as values: `elapsed_ms`,
   `exit_code` once the vendor command exited, `process_started`, `android_started` and
   `adb_port_present` when a last state was observed, and a Stop's `device_process_present`.
   Its `caused_by` link holds the bounded vendor output as `raw_text` (`raw_text_sensitivity`
   `sensitive`, so the record is Sensitive): `foreign_mumu_manager_error` with the command's
   exit status as `exit_code` once the command exited (0 for an errcode envelope, a launch
   error or the wait deadline; never an OS error), otherwise `foreign_other_error` with the
   device's text. The record's primary detail is `{category, stage, backend: mumu_manager,
   operation: control_instance}`, typed tokens only, where `stage` is the typed step
   (`mumu_manager_control_exit`, `_control_errcode`, `_launch_error`, `_wait_timeout`, `_run`,
   `_timeout`, `_path`, an `info` reader stage, `emulator_control_binding`,
   `emulator_control_support`). Workflow #469 H3 (since 0.12.62;
   [v012-register.md](v012-register.md) §1.399): an `emulator_control_failed` outcome also
   carries that stage as its value `stage` (a location) and, when the failure carries a device
   diagnostic, that category as its value `device_category` (vocabulary `device_category`); a
   failure without a device diagnostic carries `stage` at the default `mumu_manager_control` and
   no `device_category` (its detail keeps the default category `child_exit`, which no device
   observed). The receipt carries both values, and so does a settled timeout's `caused_by` link
   (the failure's outcome whole). This record gains only `device_category`: its `stage` stays
   `runtime_lifecycle_operation_cleanup`, the lifecycle stage the host writes into the `stage` of
   every `runtime.failed` record. A reader who needs the device stage reads the receipt. The
   other codes of a provider control failure (`emulator_control_wait_timeout`,
   `emulator_control_unavailable`, `emulator_control_unsupported`) carry neither. The detail, the
   stop-result table and a restart's wrapping are unchanged: a failed restart's `caused_by` link
   is a newly built outcome of the failing phase's code and operation alone (item 5), so it
   carries neither value; the stage that phase failed at stays in the restart record's primary
   detail.
5. A failed restart records one `command.rejected` (action `emulator.instance.restart`, the
   receipt terminal) and one `runtime.failed`, after its Start phase when one ran (coordinator
   answer D2); a failed phase records nothing of its own. For `emulator_restart_stop_failed` and
   `emulator_restart_start_failed` the primary detail's stage and the vendor output's
   `foreign_mumu_manager_error` (with its `exit_code`) or `foreign_other_error` link are the
   failing phase's. The outcome's values are `restart_phase` (`stop` or `start`, vocabulary
   `emulator_restart_phase`), `stop_result` (`confirmed`, or the token the host's stop-result
   table gives the Stop's stage, vocabulary `emulator_stop_result`, Workflow #378 A2-P; absent
   for a stage the table does not list), `stop_elapsed_ms`, `start_dispatched`,
   `start_elapsed_ms` (when the Start ran), `process_started`, `android_started`,
   `adb_port_present` (the last state, when known: the Start's success, or the state read after
   the failing phase, or its last observation) and `device_process_present` (the Stop's process
   check); the failing phase's control code (`emulator_control_wait_timeout` or
   `emulator_control_failed`, operation `control_emulator_instance`) is a `caused_by` link of the
   outcome. A Start that succeeded after a Stop whose wait expired still prepares the
   connection and schedules the startup package before that record.

Host codes: `lease_queue_expired` (`queue_expired`, denied; the claim's wait, see "The operator's
claim and the fence"), `emulator_control_busy` (`runtime_busy`, denied), `emulator_control_unavailable`
and `emulator_control_unsupported` (`invalid_request`, denied), `emulator_control_wait_timeout`,
`emulator_control_failed`, `emulator_control_endpoint_unresolved`,
`emulator_control_adb_not_ready`, and for a restart `emulator_restart_stop_failed` and
`emulator_restart_start_failed` (`backend_operation_failed`, failed; registered, pending since
0.12.0); `emulator_stop_process_unverified` is the stop's Warning record. Device-facing requests on a pending instance are denied with `instance_not_running`
(`invalid_request`), see "Cold start". The receipt carries the host code on top of its
`outcome`, with its operation as the `operation` value (receipt v2, Workflow #378 A4), so
the Lab shows, for example, `host code emulator_control_busy during control_emulator_instance`.

## The `device.connected` program fact

On success the host records the instance-scoped runtime fact `device.connected` =
`boolean(running)` (`observed_at_unix_ms` = the host clock, source `runtime`, no TTL) through
`record_runtime_fact`, ledger first. After `stop` the key is additionally invalidated with reason
`device_closed`; an absent key is not an error there. This is the first producer of the Runtime
fact store (`runtime-fact-store.md`).

## Result schema

`RuntimeResult::EmulatorInstanceControlled`:

```json
{
  "kind": "emulator_instance_controlled",
  "instance_alias": "<alias>",
  "action": "start | stop | restart",
  "instance_index": 0,
  "running": true,
  "adb_port": 16384,
  "elapsed_ms": 12345,
  "startup_package": "scheduled",
  "startup_package_withheld": "instance_paused"
}
```

`adb_port` is omitted when the last observation carried none (a stopped instance). The receipt
state is `completed` with the `command.validated` event as terminal. `startup_package` is
`scheduled` when a successful `start` / `restart` handed its key to, or queued, the claim of the
instance's configured startup package (see "Startup package hook"), `none` otherwise (nothing
configured, or `stop`). `startup_package_withheld` (#411 A50; since 0.12.25, #411 A71) says
which scheduling pause holds the queued startup package until the resume: `instance_paused`
(its own scheduling pause holds it) or `scheduling_paused` (the global one does); it is absent
otherwise. From A50 to A71 it stood beside `startup_package: none`, because a pause withheld
the package and the resume never ran it (#411 A71).

## Startup package hook (slice #316-B3)

An instance may declare `startup_package { "package": <locator> }` in its `actingd`
configuration (`contracts/actingd-check-config.md`), the same locator semantics as
the package of the Lab's `run start` (Workflow #336 PKG-S4: no digest). Nothing is opened or
hashed at startup. The full contract lives in `contracts/application-lifecycle.md`; the part
that belongs to emulator control:

- Only a successful `start` / `restart` sets the package in motion, and success includes the
  ADB baseline answering ("Cold start" above); `stop`, a refused or failed action (including
  `emulator_control_adb_not_ready`), and a daemon that finds the instance already running at
  startup schedule nothing. A configured package is always invoked; an instance without one
  never has anything pulled.
- The control request only *schedules* it, after `command.validated`, the second
  `runtime.instance_bound`, the `device.connected` fact and the connection preparation (#411
  A50: whether or not the preparation passed, since the game the package starts is what a capture
  by package needs; before A50 only a passing one). #411 A71 (since 0.12.25; emu-watch, Alice's
  ruling 35: a pause holds only dispatches): a scheduling pause that holds the instance (its own
  or the global one) schedules it too, as it does after a configured start ("Configured start
  at daemon start"): the package's claim waits queued behind the pause as a gated entry and
  runs once after the resume, and the operator's answer says which pause holds it
  (`startup_package_withheld`). The claim waits until every pause that holds it is lifted: when
  both the instance's own pause and the global pause hold it, the answer names the instance's
  (`instance_paused`), by the one order of the control gates ([player-hold.md](player-hold.md),
  R-7a §2.6; Workflow #429 R-7a2, register §1.234), and an instance resume alone leaves the claim
  waiting for the global resume (the sweep's pump grants it then). The answer never names a
  player hold: a hold refuses the control itself (R-7b). Since 0.12.26 (W2-B; review W1-6 M1)
  the package survives a restart before the resume: the Runtime stop disconnects the claim
  (`lease.queue_disconnected`), but `host.idle_state` keeps the package as queued
  ([runtime-fact-store.md](runtime-fact-store.md)) from the hand-off until its claim is granted
  or a control cancels it (below), and the next start, once its daemon-start preparation is
  done, schedules it again (a new `startup_package_scheduled` under the instance, a fresh
  causation id) behind the restored pause, so it still runs once after the resume, never twice
  (a resume that came before the Runtime stop, whose claim never got the key, leaves no pause:
  the claim is then granted at once); before 0.12.26 the resume after such a restart ran none.
  The same holds for a configured start's package ("Configured start at daemon start"). From
  A50 to A71 such a pause scheduled none and cancelled the instance's queued startup claims, so
  the resume ran no startup package (10-24: a start under a pause left the application unstarted
  after the resume). Scheduling it:
  one `runtime.lifecycle_observed` (phase `startup_package_scheduled { instance_id }`, the
  package locator in the audit machine path, links of the control request plus a freshly
  minted causation id) is appended, the control's key goes to the package's claim, and the
  receipt returns as before with `startup_package: scheduled`. The control's receipt wait is
  never spent on the package.
- Workflow #369 H-4, M6 (S6b): the claim is a routine claim (high priority, no deadline, never
  preempting). The control hands it the instance's key as it releases the key, through the
  gate: with the gate open the claim's own `lease.requested` + `scheduler.queued` (under the
  causation id) are followed by the control's `lease.transition_intent`, the claim's
  `lease.transition_intent`, `lease.transferred` and the control's `lease.released`; the
  claim takes no `lease.granted` of its own and bypasses the queue, so no dispatch can see the
  instance free between the start and the startup run. A startup claim queued while a
  scheduling pause holds the instance or the global gate (a restored pause included; since #411
  A71 again the claim of an operator start or restart of a paused instance) waits as a gated
  routine entry: no startup run happens until the resume, whose reconnect claim runs first and whose
  release hands the key to the startup claim (`contracts/scheduling-pause.md`). #411 A50: when
  the start's failed preparation admitted a ladder, the startup claim is queued and the
  control's release hands the key to the ladder; the claim waits behind it. A claim of a kind
  that takes the admission checks passes them first; a refusal is recorded as the package's failure and the receipt still says
  `scheduled`. A new startup claim cancels one still queued for the same instance
  (`scheduler.denied lease_queue_cancelled`, warning), and so does a control whose hold hands
  no startup claim over (a `stop`; from #411 A50 to A71 a `start` / `restart` of a paused
  instance, before A50 one whose preparation failed; and since Workflow #369 S6c a failed control, one
  whose provider step failed included): a startup run against a stopped emulator is
  meaningless, so a stop leaves no startup run at the resume. For the same reason a resume's
  reconnect or a self-check whose preparation failed and admitted no ladder cancels it before its claim's
  release (Workflow #369 S6c review low (b); `contracts/scheduling-pause.md`). Since 0.12.26
  (W2-B) the claim's grant, and each cancellation by a control that hands no startup claim
  over, a reconnect or a self-check, ends what `host.idle_state` keeps of the package, so no
  later start schedules it again; a new startup claim that replaces a queued one is kept as it
  waits; the shutdown's disconnection and an install drain's cancellation end nothing.
- The instance's worker (`actingd-instance-<alias>`, Workflow #369 W-2) runs the package on
  the claim's key as an ordinary contained task under the same causation id: self-minted
  request and correlation ids, the claim's holder and synthesized connection, origin
  `(Agent, Adapter)`, hash admission, no lease of its own, and the complete
  `command.received` -> `command.validated` -> `task.requested` ... `task.completed` /
  `task.failed` -> `lease.released` chain (the release under the run's links ends the claim's
  hold). Its success or failure is read from those events, never from the control receipt.
- The worker runs the package only after one more ADB baseline probe of the instance; a
  probe failure is `startup_package_adb_not_ready` (`backend_operation_failed`), recorded
  before the run, and the claim's key is released. Admission refusals fail typed before the
  run:
  `startup_package_missing` when the locator does not exist (the loader's
  `content_directory_missing`), `startup_package_admission_failed` for every other admission
  refusal (the loader's code attached as related failure, a resource declaration rejection
  carried along). Workflow #336 PKG-S1: every locator is read by its path and no digest is
  compared. Every failure of the run is recorded as `runtime.failed` (stage
  `runtime_lifecycle_operation_cleanup`, category `startup_package`) linked to the instance and
  the causation id; a fatal one poisons the host as any other.

## Stuck-recovery ladder (slice #316-B4; Workflow #387 D1c)

Workflow #387 D1c (frozen model M387 v1.2): what starts a ladder, the rungs it climbs, their
bounds, the hold, the cool-down and five rules are the `recovery_ladder` section of `actingd`'s
configuration (`contracts/runtime-config.md`, "The recovery ladder section"), with every default
in `actingd.defaults.json` and none in code (Alice 10-09). Each key can change while the Runtime
runs (`ConfigureSettings`); a ladder takes the section in effect when it is admitted as its
snapshot and climbs by that one to its end, queue included. The defaults are the behaviour
before D1c, except that the trigger items now read a code's class (see "Triggers").

### Triggers

The section's `triggers` are an ordered list of trigger items. An item names its `id`, the
`stages` it looks at (`task`, `startup_preparation`, `connection_preparation`,
`stability_warnings`), and `classes` (ladder classes of the outcome catalog) or `codes` (codes,
or `prefix*`), with `start`, `start_rung` and `respect_cooldown` taken from `trigger_defaults`
when it leaves them out. A code is matched as follows: when `exclude_codes` names it (or a
prefix of it) its failure starts nothing by itself; otherwise the first item, in order, that names
the stage and the code (or its prefix, by code) or the code's class in the embedded catalog (by
class) starts the ladder; when none does, nothing starts and nothing is recorded. A code the
embedded catalog does not list reads as class `none` and is recorded once per process as
`recovery_ladder_code_unclassified` (warning, `raw_code`). Workflow #490 ENTRY-A (since 0.12.77,
[policy-suspension.md](policy-suspension.md), "A failure at the entry"): an excluded code of class
`pack_logic_mismatch` that a scheduled run meets at its entry, before its main package started,
blocks the run's instance, and the block's own recovery climbs under the item that takes the
class at the task stage, matched with `exclude_codes` not read (with the shipped triggers
`pack_logic`); an excluded code failing after the main package started, or of any other class,
still starts nothing.

The defaults (M387 §7.1): `navigation_exhausted` (stage `task`, code
`contained_task_navigation_recovery_exhausted`, `start_rung` 3: a navigation recovery chain
already returned home and restarted the application, so the climb starts at the emulator restart;
Workflow #373 M-373 §15 ruling 1); `pack_logic` (stage `task`, class `pack_logic_mismatch`);
`foreground_lost` (FG-LOST, the coordinator's ruling of 12-11: stage `stability_warnings`, the
code `application_foreground_unknown` alone, 3 failures within 1 800 000 ms, `start_rung` 2: a
guest that answers ADB no more, whose switch before every run fails at its foreground read
([device-group.md](device-group.md), "Never a ladder from a failed switch"), climbs from the
application restart, skipped while ADB does not answer, toward the emulator restart, which the
instance's rungs or the start gate may leave out; it stands before `stability_burst`, so an idle
`close_app` whose foreground read fails and an external step whose check fails (they write the
same code) count here too, no more there); `stability_burst` (stage
`stability_warnings`, classes `stability_warning` and `environment_fault`, 3 records within
600 000 ms); `preparation_backend` (the two preparation
stages, codes `input_backend_open_failed`, `capture_backend_open_failed`,
`paired_backend_open_failed`, `capture_backend_operation_failed`); `task_capture_backend`
(stage `task`, codes `capture_backend_open_failed`, `paired_backend_open_failed`,
`capture_backend_operation_failed`, `capture_frame_invalid`: a contained task's capture failure
of the instance, which fails only that run, #411 A7; with the capture self-check failed its
`return_home` and `application_restart` rungs are skipped `capture_unavailable`, so the climb
reaches the emulator restart); exclusions `contained_task_prerequisite_*` and
`contained_task_return_home_entry_unmatched` (the gate codes of `contracts/linear-steps.md`,
"Prerequisite packages" and "Return-home fallback"), and `device_link_lost` (Workflow #398
RD-2, the coordinator's ruling on model-398 §16 item 5: a cable is not something the ladder can
fix).
`contained_task_navigation_entry_unconfirmed` is not excluded (Workflow #373 NAV-5, wave-17
acceptance ruling 7, in place of M-373 §9.4's proposal): the page list says the run reached its
entry and the package's own check says it did not, so the Runtime does not know where it is,
which is the ladder's job, as for `contained_task_page_unknown`; it starts the ladder by
`pack_logic`. So does `contained_task_linear_unrecorded_screen` (Workflow #463 U1, class
`pack_logic_mismatch`, the owner's ruling on board #463), as `page_confirmation_failed` does; its
scheduled run also pauses its pair ([policy-suspension.md](policy-suspension.md)). A failure of the
vision provider while a run evaluates a page (Workflow #387 D1c-G) or a step's guard, an
operation's `when` or an expected identity (#469 D4b, since 0.12.63; the owner's approval on board
#469) ends the run with `contained_task_vision_provider_failed`, class `environment_fault`: it
starts no ladder at the task stage, and `stability_burst` counts it (direction ①, below). A real
evaluation error there keeps its class-4 code (`contained_task_recognition_failed`,
`contained_task_guard_evaluation_failed`) and starts the ladder by `pack_logic`. For the guard,
the `when` and the identity, everything else that changes is what a page evaluation's provider
failure already does (register §1.401 names the same places; `crates/runtime-host/src/host/`
unless named): (1) at the scheduled run's failed lease end (`ladder_at_lease_end`,
`recovery_ladder.rs`) no item matches at `task`, so no ladder is admitted, the run's key is
released, not handed on, and no cool-down window opens either (one opens only when an item matches
under `cooldown_opens_on` `triggered`, `admit_or_suppress_ladder`, or when an admitted ladder gets
the key under `admitted`, `climb_recovery_ladder`); (2) direction ① counts the run's terminal
record (`count_stability_record`): the third such failure of one instance within 600 000 ms is a
`stability_burst`, whose ladder climbs from its return-home rung; (3) a guard that fails so on a
retry attempt whose failure decision asks for recovery (`refuse_before_input`,
`crates/execution-kernel/src/contained_task/observation_window.rs`) still ends the run with
`contained_task_requires_scheduler`, its `failure_code` the provider code (`requires_scheduler`),
and a select step's confirmation guard that fails so writes its confirmation record
(`guard_failed`, `confirm` in `contained_task/selection.rs` and `contained_task/scan/select.rs`)
with the provider code as its outcome; (4) a return-home rung's run that ends so is not held on
the busy-screen probe (`climb_screen_gate`, `busy.screen.classes`); (5) a guard's provider failure
pins no `GuardRejection` frame (`execute_contained_task_with_lease`, `contained_task.rs`); (6) the
task geometry recheck (`recheck_task_geometry`) does not run after a `when`'s or an identity's;
(7) in the return-home entry layer (`run_preflighted_contained_task`) and the prerequisite layer
(`gate_layer`, `close_open`, `prerequisite.rs`) a `when` or an identity that fails so takes the
branch of a failure that is not a recognition failure: the layer's facts are written by the
entry-fact writer (`record_entry_fact`), which first checks that the run is still active
(`ensure_active`: a write at the very moment of a deadline, a cancellation or a pause is refused
with that end's own code), and the layer's error carries its code only, without the kernel's
detail text (`fail_contained_task_entry`, `layer_task_failure`), so the main package's terminal
record has no native detail for it and its failure identity's key has no `operation=` fragment
(`failure_detail_fingerprint`, `crates/runtime-host/src/failure_identity.rs`), as for a page
evaluation's provider failure; (8) the policy settles it under the provider code, in the same
streak as a page evaluation's provider failure (`same_error`, `policy_control.rs`), rerun only, its
count staying 1 ([policy-suspension.md](policy-suspension.md), "Every other failure is rerun
only"); (9) while the provider stays down, what stops the package is the burst (the default: three
such failures of one instance in ten minutes start the ladder from its return-home rung) and its
own `on_failure`, whose `retry_limit` and `escalation_threshold` pause it only at `retry_limit` 0
(then `action` decides) or `escalation_threshold` 1, since the count stays 1. Before, the first such
failure started the ladder at once.

- **Task stage.** A scheduled (policy) contained task run on a physical instance whose
  `task.failed` terminal's outcome code (ledger revision 3; the relayed spelling's `raw_code`
  for `outcome_relay_unregistered`, `scheduled_failure_code_str`) an item matches at `task` starts a
  ladder for the instance, unless the instance's `stuck_recovery` is `false`. Fixture-simulated
  instances, startup package runs and the ladder's own rung runs never trigger one, nor (since
  0.12.147) the terminal of a failure that carries no task failure evidence (a handset's start gate,
  among others; [policy-suspension.md](policy-suspension.md), "A failure
  without task evidence"), whatever item names its code; direction ① counts that run's failure
  once, as before, whichever of its records comes first. A direct
  task run (the Lab's `run start` on the command line and through MCP, the console's task run) starts none while
  `rules.direct_runs` is `exempt` (the default; Workflow #369-3, coordinator rulings Q1 and P1:
  the ladder exists for the routine; whoever ran it has the receipt and decides); under
  `trigger` its failed end queues the ladder its item admits once its key is released. The
  ladder never runs on the run's thread. Workflow #369 H-1: a scheduled run's ladder is decided
  inside the run's failed lease end, before its release; an admitted ladder whose item starts
  `immediately` turns that end into a transfer of the instance's key to the ladder's claim (the
  claim's own `lease.requested` + `scheduler.queued`, high, no deadline; the releaser's and the
  receiver's `lease.transition_intent`; `lease.transferred` naming the claim; then
  `lease.released` under the run's links), so nothing can take the instance between the failure
  and the climb. An item that starts `after_performance_release` hands nothing on: the run's
  key is released and the ladder's claim waits in the instance's queue, as a routine claim does,
  until performance control releases the instance (until P-s: while its directive asks for
  neither suspension nor shutdown); then it takes the key without a person. `task.failed` and
  every receipt keep their shape; the original task is never re-run.
- **Preparation stages.** Ordinary physical-instance backend failures during startup or
  connection preparation also enter this owner after the original temporary resources and
  installed session backends have confirmed disposition, when an item matches the preparation's
  failure code at its stage. Its ladder is queued as a claim (routine, high, no deadline): after
  a daemon-start preparation, whose dedicated lease has been released, the free instance grants
  it at once; after a preparation on a claim's key (an emulator `start` / `restart` since
  Workflow #369 S6b, a resume's reconnect, a self-check), the claim's release hands that key
  straight to the ladder's claim (its own `lease.requested` + `scheduler.queued`, then
  `lease.transferred`, no `lease.granted` of its own), so no claim queued earlier, such as a
  startup claim held back by a pause, takes the instance first (H-1, P1). With no hand-off (a
  pause closed the gate since the admission, a destructive step is open, or the ladder waits for
  performance release or behind another ladder) the ladder waits as a claim and the key is
  released. A failed preparation on a claim's key that admits no ladder (stuck recovery off, a
  ladder the cool-down suppresses, a failure no item matches) first cancels the instance's
  queued startup claim, then releases the key ("Startup package hook"; Workflow #369 S6c
  review low (b)). A connection preparation is the one after emulator `start` / `restart` (including
  the Lab's `emu start` of a logon script), an instance resume or `SelfCheckInstance`;
  its failure keeps starting a ladder (Workflow #369-3, coordinator ruling P1). Successful
  fallback, invalid input parameters/configuration, admission/budget denial, owner/ledger
  failure and unconfirmed resource disposal do not enter this path. An ordinary failure is a
  failed open with confirmed disposal whose diagnostic category is `handshake`, `child_exit`,
  `command_write`, `command_flush`, `protocol`, `response` or `native`, or, whatever its category,
  a failed capture-backend open (`capture_backend_open_failed`; #411 A7, register §1.98 A7-2: a
  Nemu IPC open that gets no positive connect handle reports none); an open whose observations
  hold a failed input-parameter check never is. Preparation performed by the
  ladder has `stage: recovery_preparation` and never triggers another ladder (no item may name
  that stage). The current owner remembers only the latest preparation event; a ladder whose
  preparation a later one superseded is suppressed (`preparation_superseded`) while
  `rules.preparation_superseded` is `suppress` (the default), and climbs under `keep`.
- **Direction ① (`stability_warnings`, M387 §3.4; Workflow #387 D1c-H, Alice 10-14).** As
  each record is committed, the Runtime counts, in memory and per instance, failures: a record
  of warning severity or worse whose outcome code a `stability_warnings` item matches counts as
  part of the failure it belongs to, and one failure counts once, however many matching records
  it commits. A record's failure is, in this order: the run it belongs to (its `run_id` link);
  else the request it answers (its `request_id` link); else the failure of the record it entered
  from (a `runtime.failed` record's `entered_event_id`, followed to the failure that record
  belongs to); else the record alone. So a lifecycle failure and its cause records, a run's
  records (`capture.failed`, `runtime.failed`, `task.failed`), a monitor probe's records, a
  command's records, a preparation's records, and a fence record and the unconfirmed failure it
  entered from each count once. A failure counts at its first matching record; the item's `count`-th
  failure within its `window_ms` registers a burst, and every window of the instance starts
  empty again, while the failures already counted stay counted, so their later records do not
  count again. #411 A24: a record's time is its producer's, not its commit time, so records can
  arrive out of time order (a run's diagnostic stream failure carries the stream's start and is
  committed at the run's end); a window counts the failures whose times lie within `window_ms`
  of its latest failure, whatever order their records were committed in, and a burst's first
  and last failure are the earliest and latest of those. An item that names both
  `environment_fault` and `stability_warning` (as the default `stability_burst` does) counts
  failures of the two classes in one window. Not counted:
  a record without an outcome (a backend open observation carries none: an open failure counts
  through the preparation, capture, input or task record that carries it); the records of an
  instance a ladder climbs on (its own work); while `rules.direct_runs` is `exempt`, every record
  committed while manual work holds the instance's key, the set a resource fence treats as manual
  (a direct task run, a client lease, an application or input command, a Lab operation), under
  `trigger` they count; every record committed while an autostart claim holds the instance's
  key (a configured start, the daemon start's or the emulator watch's: emu-watch, Alice's ruling
  35, whose own bound limits those starts, R3); every failure of an instance whose backends a changed
  file replaced, until the new ones opened once ([runtime-interface.md](runtime-interface.md), "A change
  of an entry"), those counted before the change dropped with it; and codes the catalog does not list.
  An emulator control command is not manual work, so its records count, and the connection preparation
  after an emulator `start` or `restart` still starts its ladder as above (coordinator ruling
  P1). The count takes no lock but its own: it reads the holder kind the scheduler last
  reported for the instance's key (the
  scheduler reports it under its own lock at every grant, transfer, release, expiry and
  rollback), and it records nothing and admits nothing on the write path. The lease sweep admits
  each burst's ladder (trigger `stage: stability_warnings`, the burst's last code, no run, task
  or preparation) and queues its claim. Its return-home rung takes the recovery package the
  instance's startup package resolves, as a preparation's ladder does.
  Windows and failures are memory only: a restart starts every window empty. A failure counted,
  and the failure each record belongs to, are kept for the longest `window_ms` among the items:
  1 800 000 ms with the shipped items since FG-LOST's `foreground_lost` (it was 600 000 ms; fix
  round 1, the review's S5), so a later record of a run's or a request's failure already counted
  does not count again for up to 30 minutes, where it could after 10 before.
- **Resource fence (Workflow #403).** An unconfirmed close of one instance's own resources (an
  application, input or capture backend, or a session close, that could not confirm its
  processes or handles gone) fences that instance instead of ending the whole Runtime. The work
  that met it fails with `instance_resources_fenced` (non-fatal), recorded once as a
  `runtime.failed` caused by the unconfirmed failure and entering from that failure's record
  when it has one (`entered_event_id`, Workflow #387 D1c-H); the instance's policy availability is
  withheld, a policy dispatch to it is refused with that code, and its routine claims wait. The
  lease sweep hands the fence to a ladder admitted as every ladder is (trigger
  `stage: resource_fence` with the unconfirmed failure's code, no run, task or preparation, and
  no trigger item: it starts at `trigger_defaults.start_rung` and respects the cool-down as
  `trigger_defaults.respect_cooldown` says), whose claim waits for the instance's key; a ladder
  already holding or waiting for the instance decides instead. An ADB check of one instance's
  own whose ADB child or pipe could not be confirmed gone fences that instance the same way
  (Workflow #387 D1c-G): a ladder's checks (the `application_restart` entry probe; the
  `emulator_restart` readiness wait's boot check and ADB probes), the startup package's ADB probe
  (a startup run, a rung's startup run, a return-home run), the foreground read of a switch before
  a run, of an idle `close_app`, of an external step's check and of `ForegroundView`
  (`contracts/application-lifecycle.md`) and the ADB wait after an emulator `start` or `restart`
  ("ADB baseline" above). The work that met it fails with `instance_resources_fenced`; a rung
  that met it fails, and the ladder, which holds the instance, goes on and decides at its end.
  A command of one instance's own application backend (an `ApplicationLifecycle` request, a
  task's `application` effect, the `application_restart` rung's stop) that fails with a fatal
  device error whose resources were confirmed (`application_backend_operation_failed`) fences
  that instance the same way (#411 A46): the command or run fails with
  `instance_resources_fenced` caused by it, a rung that met it fails, and the host and the other
  instances go on. Before, that failure kept its fatal projection, and a ladder rung returned it
  to the instance's worker, which marked the whole Runtime fatal.
  A fence that manual work met
  (the instance's key held by a direct task run, a client lease, an application or input command
  or a Lab operation) starts no ladder and waits for a person at once while `rules.direct_runs` is
  `exempt` (M387 B1, coordinator ruling 4 of D1c); under `trigger` it goes to a ladder as a
  routine fence does. Since 0.12.205 a fence that met a look at an iPhone for its window
  ([live-view.md](live-view.md), "An iPhone's window") starts none under either and waits for a
  person at once. A fence's ladder skips its return-home rung (`resource_fence`): it never prepares the
  instance again. The application restart rung, after its stop, prepares the instance again on
  the key; the emulator restart rung prepares it in its readiness wait. Only a preparation whose
  self-check passes proves the close and lifts the fence (`resource_fence_lifted`, naming that
  preparation); a person's resume (allowed while the instance is fenced without a pause),
  emulator start or restart, or self-check lifts it the same way. #402 HS-5c (since 0.12.40,
  [v012-register.md](v012-register.md) §1.278): so does a backend switch's preparation of its
  candidate backends, or of the previous ones it restores, on an instance whose fence's cause is
  its own backend open that failed (`input_backend_open_failed`, `capture_backend_open_failed`,
  `paired_backend_open_failed`), which lets the switch through; the lift record carries the
  switch's request ([runtime-config.md](runtime-config.md), "Switching an instance's backends").
  A fence of any other cause still refuses the switch (`instance_fenced`). A ladder that ends
  with the instance still fenced, or a fence no ladder may take, leaves the instance waiting for a
  person (`Status`: `resource_fence.awaiting_person`). The fence is memory only: a restart prepares and
  self-checks the instance again, as every start does. Unconfirmed resources that no single
  registered instance owns, and ledger failures, still retain the owner and end the Runtime. So
  does any unconfirmed close once the Runtime is shutting down (a requested shutdown, or after a
  fatal): a fence would end with the process before a ladder or a person could take it, so the
  shutdown records the close failure and the owner journal says `unconfirmed`, as before.
  #411 A38: entering that wait records `instance_resources_fence_awaiting_person` (warning, the
  instance's links; the fence's cause as `failure_code`, the rechecks allowed as `limit_count`,
  their interval as `retry_after_ms`, the first one's time as `next_occurrence_unix_ms`). While
  the instance waits, the lease sweep runs its self-check periodically (the recheck): every
  `recovery_ladder.fence_recheck.interval_ms` after the wait began, then after each failed
  recheck ended, at most `recovery_ladder.fence_recheck.max_attempts` per wait (`0`: none), on a
  self-check claim of the instance's queue (it waits for the key as a person's
  `emu selfcheck` does). The recheck is the preparation and self-check the Lab's `emu selfcheck` makes (no
  game input, no application launch, no emulator start), recorded as the Runtime's own recovery
  preparation (`instance_preparation_finished` stage `recovery_preparation`): it starts no
  ladder, and direction ① counts none of its records. A passing recheck lifts the fence as a
  person's self-check does; its `resource_fence_lifted` record carries
  `instance_resources_fence_recheck_passed` with the recheck's number (`attempts`) and
  `limit_count`, and ends the wait. A failing one records `instance_resources_fence_recheck_failed`
  (warning; `attempts`, `limit_count`, the self-check's `failure_code` when it named one, and the
  next recheck's `next_occurrence_unix_ms`, absent after the last) and the instance stays fenced
  and waiting. After the last recheck the instance waits for a person with no further recheck,
  until the fence is lifted (a person's resume, emulator start or restart, or self-check; or,
  for a fence its own backend open caused, a backend switch, #402 HS-5c) and a later fence begins
  a new wait. `Status` shows the wait as `resource_fence.person_wait`
  (`since_unix_ms`, `recheck_attempts`, `recheck_max_attempts`, `next_recheck_unix_ms`, absent
  while a recheck runs, after the last one and while the recheck is off); `ac_overview` shows the
  same member in the instance's row.

Instance aliases, indices, tool paths and addresses come from formal configuration and the
registered provider binding. Provider control polls discover the current process state and
port; the new Start must match the registered instance index. Native process identity is
resolved by the configured backend when it opens on that binding. Application identities,
package locators/digests, game/server and target pages come from resource/configuration
declarations. The ladder contains no host-specific paths, ports, process IDs or game rules;
vendor protocols remain in the existing provider adapter.

### Rungs

`rungs` lists one to three actions, each at most once, in the order they climb; an element that
names only its `action` takes every bound from the defaults file's element of that action. The
default order is `return_home`, `application_restart`, `emulator_restart` (Alice 09-25). A
trigger item's `start_rung` (from 1) skips the rungs before it (`before_start_rung`); the plan
still lists them. Each rung is existing work under the ladder's key (Workflow #369 H-3). Before
each rung run the ladder renews the key to the run's response deadline plus the heartbeat
reserve and queues its own continuation (ordered first, never gated); the run's release, under
its own run links, hands the key back to that continuation. Rung 2's entry and stop, and rung
3's Stop, Start and readiness wait, are each preceded by a renewal to their configured bound
plus `hold.margin_ms`; a claim and each continuation are granted `hold.claim_ttl_ms`, and a key
within `host_claims.renewal_slack_ms` of a step's bound is not renewed.

The scheduler takes a renewal only above its heartbeat bound (5 000 ms) and at most the longest
renewal, a task's longest deadline plus that bound. The ladder asks for none outside these bounds,
which it takes from the scheduler's own configuration: a longer one is cut to the longest renewal,
and a due one no longer than the heartbeat bound (at the default `hold.margin_ms`, that margin
alone) is made to the shortest the scheduler takes, a millisecond above the bound. A renewal the
scheduler refuses all the same, whatever the code, concerns this climb alone and never stops the
Runtime ([runtime-outcomes.md](runtime-outcomes.md), "Failure scope"). This holds for every renewal
the ladder makes of its key, those within rung 3's Stop and Start included (before the wait for the
old emulator to exit, before the end of its process, before a launch is sent a second time); a
rung's package run renews the key it was handed as every run does. What the refusal does to the
climb depends on what it came before:

- a rung's step or run: that rung fails with the refusal, and the climb goes on to the next rung
  while the ladder still holds its key;
- a hold, a probe after a hold or the settle gate's rerun: the climb ends, the return-home rung
  recorded failed with the refusal and the ladder `exhausted`;
- the settle gate's first probe (nothing held yet): no probe is made, the return-home rung is
  recorded failed with its own run's code, and the climb goes on to the next rung while the ladder
  still holds its key; with no rung left the ladder ends `exhausted`, interrupted by the refusal.

A rung failed with the refusal is recorded with the refusal's code, except when the key has expired
or is gone (`lease_expired`, `lease_missing`): that is a holding interruption, so the rung is
recorded `recovery_ladder_interrupted` caused by that code, and a climb that has not ended with it
ends at its next holding check. The rungs:

- `return_home`: the failed run's bound recovery package (`--recovery-package`) runs as a
  standalone contained task (default response deadline, self-minted request and correlation
  ids, the ladder's holder and connection, no lease of its own, its `task.*` chain under the
  ladder's causation id). When the run had none bound, the return-home package the standard-pack
  registry of the failed package's game names for its server (Workflow #373 NAV-3a,
  `bundle.json` `maintenance[]` use `return_home`) runs instead, with the
  rung's `configured_package_deadline_ms`; one that is not the package of its registry entry is
  refused with `contained_task_prerequisite_mismatch`, one that does not match the failed package's game,
  server or resolution, fails a check of a return-home chain layer or declares a prerequisite
  package of its own is refused before the run with `contained_task_prerequisite_incompatible`
  (Workflow #336 L2d; `contracts/linear-steps.md`, "Return-home fallback"). Skipped with
  `no_recovery_package` when the run had none bound and the registry names none (a broken game
  root is recorded as a `standard_pack_read` lifecycle record and names none). A ladder without a
  failed run (a preparation's, a burst's) resolves the game/server through the configured
  startup package's containment admission, then uses its bound recovery package or the
  registry's return-home package. Each actual run admits its own material. An ADB baseline probe
  failure, when the admitted actions need ADB, is `recovery_ladder_adb_not_ready`; admission
  refusals keep the loader's code; failures are recorded as `runtime.failed` with category
  `recovery_ladder`. Workflow #437 LADDER-FRONT (since 0.12.205): on a member of a device group of
  several the package runs only with the member's own application in front. Before every run of it, a
  rerun after a busy end or after the settle gate's hold too, the ladder renews the key to
  `hold.claim_ttl_ms` and reads what is in front once, as a switch does. With another application or
  the home screen there (on an iOS handset: its own not installed, not running or suspended) the
  package is not run, the rung is recorded `skipped` with the outcome
  `recovery_rung_skipped_not_in_front` and no skip reason, and the climb goes on, without a probe or
  a hold, to the next rung; with none left it ends `exhausted`, caused by that outcome. Where the
  device does not say (no resumed activity reported, or no answer of an iOS handset) or the read
  fails, the package runs if the ladder knows the application in front under the lease it holds:
  from an earlier read, or from an application restart rung whose startup package ended busy, which
  stopped the others and started it. The lease stays the ladder's through its rungs' runs and holds
  (each run hands the key straight back to the continuation); a ladder that got the device anew knows
  nothing yet. Where it does not know it, no answer skips the rung as above, the outcome then caused
  by `application_foreground_unknown` (with an iOS handset's `ios_front_problem` and `acib_problem`
  where the read gave them; without that cause the device said that something else is in front), and
  a read that fails fails it with its own code; a read that left the instance fenced does so either
  way. A pause, a tool's hold or a shutdown that came while the read was made starts nothing: the
  ladder makes its holding check again right after it ([device-group.md](device-group.md), "Where the
  switch runs").
- `application_restart`: the assigned application is restarted (Workflow #369-2). The checks
  the startup package's run makes come first: a known unavailable capture or input channel its
  entry needs (`capture_unavailable` / `input_unavailable`), or an ADB baseline that does not
  answer within the rung's `adb_probe_ms` (`adb_unavailable`), skips the rung, or fails it with
  that code under `rules.entry_unavailable = fail`, with the game untouched. Then the assigned
  `application_id` is force-stopped by a host-minted `ApplicationLifecycle { stop }` request
  under the ladder's causation id, on the ladder's key (`command.received`,
  `command.validated`, `application.intent`, `application.completed`); a failed stop fails the
  rung with its code, recorded as `runtime.failed`, and leaves the ladder's key with the ladder,
  so the climb goes on to its next configured rung (#411 A47; before, the stop's failed lease
  end released the key and the climb ended `recovery_ladder_key_lost`). A stop failure that
  fenced the instance (#411 A46) does not stop the climb either: the next rung's preparation
  can lift the fence, and the instance waits for a person only when the ladder ends with the
  fence still held. Then the instance's startup package is
  scheduled (`startup_package_scheduled` under the ladder's links, a fresh causation id) and run,
  as after `emulator start`; after the stop an unavailable entry fails the rung instead of
  skipping it. A startup package that cannot be admitted, whose prerequisite chain is refused,
  or that declares resource readings (a startup run's incompatibility) is run without the stop,
  so its refusal is recorded as before and the game is left alone. Skipped with
  `no_startup_package` when none is configured. The entry hold (`entry_hold_ms`) covers the probe
  and the stop.
- `emulator_restart`: Stop and then Start through this contract's existing provider control
  path, under one instance admission guard, on the ladder's key: the control's fence admits that
  key (lease id and holder id, no destructive step open), the retained session is closed under
  it, and the readiness preparation runs on it and releases nothing. Each action records
  `command.received`, then `command.validated` or `command.rejected` + `runtime.failed` (a
  failed Stop's record carries `device_process_present`, `true` when its last process listing
  still showed the device process; coordinator answer D5). A confirmed Stop records
  `recovery_instance_stopped` and the Start follows. Workflow #381 B F3: a Stop that ended in
  `emulator_control_wait_timeout` also leads on to the Start and the readiness wait; its
  `command.rejected` serves as the `stop` of `recovery_environment_ready`, and no
  `recovery_instance_stopped` is written. Every other Stop failure, an ambiguous identity or an
  unconfirmed close ends the rung without Start, with its code as the rung's outcome; a Start
  that fails or times out fails the rung with its code, so an instance left stopped is reported,
  never left down silently. Admission/fencing is checked again before Start. Start binds its
  newly observed port and completes the existing ADB baseline. Then (Workflow #369-1) the rung
  waits for readiness within `readiness_window_ms` of Start: Android must report a resumed
  activity (the read-only foreground query of the ADB baseline; no session is opened) and a
  fresh input/capture preparation (stage `recovery_preparation`) must pass. Only
  `capture.ok && touch.ok` without a failure `outcome` records `recovery_environment_ready`,
  naming the passing preparation. A failed preparation is retried only when it is an ordinary
  acquisition failure with confirmed disposal and successful cleanup whose code the trigger
  items name for a connection preparation, or the ADB baseline does not answer; any other
  failure ends the rung `recovery_environment_not_ready` at once. Before every retry the rung
  polls the ADB baseline every `readiness_poll_ms` until it answers again (bounded by the
  window), then waits the next `readiness_backoff_ms` value (its last value repeated), never past
  the window; each attempt writes its own `instance_preparation_finished`, makes the ladder's
  holding check and renews the key to the window's end. The instance admission guard is held
  across Stop, Start and the first attempt, and released while waiting. The waits stop at the
  next poll on shutdown (`recovery_ladder_shutdown_requested`; a shutdown accepted while the
  holding check runs, `recovery_ladder_drain_requested`, which an install drain raised until
  0.12.62), a scheduling pause or a capacity refusal
  (`recovery_admission_denied`) or a lost key (`recovery_ladder_key_lost`). Not ready within the
  window fails the rung `recovery_environment_not_ready`, or `recovery_android_not_booted` when
  the boot check never passed and so no preparation ran. The ladder runs on its instance's
  worker and holds only that instance: other instances' host work runs on their own workers,
  and the policy thread is not blocked. Skipped with `no_emulator_control` when the instance is
  not discovery-bound. With no startup package the rung and ladder finish `environment_ready`.
  With a package, the rung then schedules it (`startup_package_scheduled` under the ladder's
  links) and runs it; the environment fact remains separate and its ordinary bounded run must
  reach the package target before the rung and ladder finish `recovered`. After the restart, an
  unavailable capture, input or ADB entry of that run fails the rung instead of skipping it.
  Shared managers, ADB servers and other instances are outside this instance control operation.
  `stop_bound_ms` and `start_bound_ms` may not be shorter than the device layer's own Stop and
  Start bounds (the section check refuses them).

**The start gate (#503 MEM-3, since 0.12.108; [v012-register.md](v012-register.md) §1.573).** The
emulator restart's Start is an automatic start, so it asks the start gate of the configured starts
("Commit headroom and spacing" below) through the same function, once, with a read of its own: it
passes only when no automatic start holds the start turn, no other rung's Start is under way (below)
and the gate's decision passes (the available commit at or above the reserve, the spacing passed). It
is not asked for physical memory ("Physical memory" below), and an automatic start that holds the
turn waiting for that memory does not hold it (#503 MEM-5, since 0.12.191). A
pass stamps nothing: it marks the rung's Start as under way, in the start turn's memory, under the
turn's lock. The mark is released when that Start returns (where the Start stamps the spacing, as
every Start does, under the same lock) or when the rung ends in any other way (a failure, a holding
check's interruption, an error, a panic's unwinding: a guard that every way out drops). While it is
set the gate lets no automatic start go on (the claim is held as the spacing holds it, and nothing
is told) and gives no other rung a pass (that rung is held as behind a turn). A failed read lets the
Start go on (told `emulator_autostart_commit_unknown`, once per failing streak), the reserve `0`
reads nothing, and the gate's episode records are written under whichever asker the episode meets
first. Where it asks depends on whether the instance's idle wake can bring it back, judged once at
the holding check before the Stop, on the ladder's key, by what relief asks of an instance it stops:
the idle check plans for it (its idle keys are in effect); its idle plan may stop its emulator (its
idle action `stop_emulator`, or `auto` allowing that tier, with a startup package and
`start_emulator` on in effect; never `none`, `close_app` or `return_home`); no fence lies on it;
and the idle planner holds it in a phase relief's hand-off takes as it is (active or rested, or
woken after `stop_emulator`).

What this guarantees, for each case below: between a rung's pass and its Start's return no
automatic start and no other rung passes the gate, and the spacing then counts from that Start's
return. Where the wake can bring the instance back the pass comes after the Stop, so this holds from
the Stop's confirmation on; where it cannot, the pass comes before the Stop and the mark is held
across the Stop and the Start, so nothing automatic takes what the Stop frees. It does not hold a
person's, an agent's or the Lab's start, which can still coincide with a rung's, and a commit read
that fails lets a start go on.

- **It can.** The gate is asked at the holding check before the Start, once the Stop is confirmed
  (or a timed-out Stop's old process has exited). Held, the emulator stays stopped: the instance's
  queued startup claims are cancelled and the instance is handed to the idle planner as relief's
  stop hands one over ("Relief below the start gate" below, by the planner's own hand-off: an
  active or rested instance takes `stop_emulator` with its wake from the scheduler's latest plan
  and that stop's end as done, one woken after `stop_emulator` owes that wake again), kept in
  `host.idle_state`, before the ladder releases its key. The rung is recorded `failed` with
  `recovery_ladder_interrupted` caused by `recovery_emulator_start_commit_short` (warning;
  `commit_available_bytes`, `commit_limit_bytes`, `commit_reserve_bytes`) when the commit held it,
  or by `recovery_emulator_start_behind_another` (info; `retry_after_ms` when the spacing held it,
  none when an automatic start holds the turn or another rung's Start is under way); the climb ends
  there, `exhausted` at warning, as an interrupted climb, climbing no further and counting no
  failure of the game (an entry block holds its recovery again as after any interruption, and no
  person is told by the block for it). The instance's wake is then an automatic start, which waits
  at the gate and in the turn as every other one; with memory ample and another start merely under
  way the wake starts it a little later, which is intended: one path, no second wait inside the
  ladder. While the ladder holds the key the planner's phase of the instance only goes from failed
  or rested to active, so the judgement made before the Stop holds at the hand-off as far as the
  planner goes; the hand-off asks the same question again, and should the instance no longer be one
  its wake can bring back (a person's instruction since the Stop, such as `start_emulator` turned
  off, or a fence), the Start goes on as before 0.12.108, so the emulator is never left stopped with
  nothing owning it, and one record says so: `recovery_emulator_start_hand_off_refused` (warning;
  `alias`; caused by what held the Start), a `runtime.failed` record under the instance. That Start
  is not held and may coincide with another start or land below the reserve.
- **It cannot** (any condition fails: no idle keys, an idle plan that may not stop the emulator,
  no startup package, `start_emulator` off, a fence, which a resource fence's ladder always meets,
  or a planner phase relief's hand-off does not take: asleep after `close_app` or `stop_emulator`,
  woken after `close_app`, its idle action failed, an action or a rest of its own under way). The
  gate is asked at the holding check before the Stop; held, the rung is recorded `skipped` with
  `recovery_rung_skipped_start_held` (info; caused by what held it, as above; no skip reason word
  is added to the ledger) and stops nothing: the stuck emulator keeps its commit, and once stopped
  no idle wake would bring it back. Only the emulator watch would ("Emulator watch" below: an
  instance whose `start_emulator` is on and that no pause holds, while the watch is on and its
  bound of restarts is not used up), a fenced instance among them, since the watch's restart does
  not look at a resource fence and the preparation after its Start, its self-check passing, lifts
  the fence; with any of those missing nothing would (stated so since EMU-HANG H8, the
  coordinator's rulings of 12-07). The climb goes on to its next rung as after any skipped rung.
  Passed, its mark is held across the Stop and the Start. EMU-HANG H3 (since 0.12.139; the
  coordinator's rulings of 12-06: a fenced instance's rung was skipped round after round with its read a little
  below the reserve, while the hung emulator it would have stopped held that commit): here, while the instance's emulator reads running in the Runtime's registry (its latest reading
  `on`; no vendor command is sent for it), the ask counts the commit the rung's own Stop frees, one
  `emulator_control.start_ramp_reserve_bytes`, with the read: a restart stops before it starts. A
  read that only this credit lets through, with no automatic start holding the turn (or, H8 below,
  one held short), no other rung's Start under way and the spacing passed, passes; the rung stops
  and starts as any passed rung, its mark held from that pass, across the Stop, to its Start's return, so no automatic start
  takes what the Stop frees; and one record says so: `recovery_emulator_start_stop_credited` (info;
  `alias`, `commit_available_bytes`, `commit_limit_bytes`, `commit_reserve_bytes`,
  `commit_stop_credit_bytes`, and the share of the emulators just started while it is not 0), a
  `runtime.failed` record under the instance and its report line. That ask opens and ends no short
  episode. Held even with the credit, held by an automatic start holding the turn that the gate
  did not hold short at its latest ask (below), with the emulator read stopped or unknown, or with
  `start_ramp_reserve_bytes` `0`, the rung is held as before, its outcome without the credit.
  A read the credit lets through while the spacing has not passed (or another rung's Start is
  under way) holds the rung as behind another start, `recovery_emulator_start_behind_another`
  (`retry_after_ms` for the spacing), not as short, and opens no short episode (fix round 1, H7).
  The rung that asks after its Stop counts none.

  EMU-HANG H8 (0.12.140; the coordinator's rulings of 12-07: with memory short an automatic start
  often holds the turn waiting for the very commit the hung emulator holds). Such a rung, its own
  Stop counted (asked before the Stop, the emulator read running, a credit above `0`), is not held
  behind an automatic start holding the turn that the gate held short at its latest ask (each ask
  of the holder sets or clears this by its verdict, a pass clearing it at once; where the host
  program runs holding the holder, or the holder leaving the turn, clears it too): a restart stops
  before it starts. It is decided as with no holder, and its pass marks its Start under way, so
  the start it went ahead of is held by that mark until the rung's Start returns, then by the
  spacing. A pass only the credit allowed names that start (`commit_stop_credit_overtaken_alias`
  on `recovery_emulator_start_stop_credited`); a read enough by itself tells nothing more. An
  autostart claim gives the turn back however it ends, a panic of its worker included.

With the gate open, no turn held and no other rung's Start under way the rung restarts as before,
its pass holding the automatic starts and the other rungs until its Start has returned. The stretch
of entry blocks ([policy-suspension.md](policy-suspension.md), "Where a block's recovery starts and
when") is marked as having restarted the emulator once the rung's Stop is dispatched, not before,
so a rung skipped before its Stop leaves the stretch unmarked. Nothing of this is configured: the
gate's own keys decide it.

R1/R2 channel eligibility uses the hash-admitted program and current typed backend facts. A
known failed capture/input channel makes an entry that needs it unavailable
(`capture_unavailable` or `input_unavailable`); an actual failed ADB baseline required by
application actions makes it unavailable with `adb_unavailable`; such a rung is skipped, or
fails under `rules.entry_unavailable = fail`. An `any` linear application entry needs neither
capture nor input before its application action, and neither does a page-graph application
entry, which a rung runs first (Workflow #390 EXEC-3, [Application
lifecycle](application-lifecycle.md)). A page entry still needs capture for its
entry/prerequisite gate. Missing/unknown channel observations are attempted through the normal
provider path. Input unavailability never establishes ADB unavailability. A rung is escalated
past at most once; the return-home rung runs again after a busy hold (#411 B37, below), and
`rungs_tried` counts distinct rungs.

A rung recovers when its package run completes `success` (its target page reached) on a mapping
that is not `busy`; any other end fails it, with the failure code as its `outcome`
(`recovery_rung_target_not_reached` for a run that completed without reaching its target; a
holding interruption such as `recovery_ladder_shutdown_requested` when the host is shutting down
is the `caused_by` link of `recovery_ladder_interrupted`). The first successful application rung
ends the ladder `recovered`; a successful cold environment without a package ends it
`environment_ready`. When every rung failed or was skipped it ends `exhausted`. No result replays
an uncertain business operation.

**The game's update dialog (UPD-1, since 0.12.30; design `rd-1029/design-upd1.md` §5.2).** A
rung's package run (the return-home package or, after the application stop, the startup package)
that ends with `contained_task_application_update_required` (a shared interrupt page whose
`interrupts.json` entry declares `result: "application_update_required"`,
[package-reference.md](package-reference.md)) stops the ladder there: the rung is recorded
`failed` with `recovery_ladder_interrupted` caused by that code, and the ladder ends `exhausted`
at warning with the same outcome, climbing no further. An old client is cured by no restart, so
the emulator is not restarted for it; the instance's `health.application.update_required` is
true and its store update task runs ([scheduling-blackout.md](scheduling-blackout.md), position
4a). This rule stays in code (as below; no configuration key): it reads the code, not its class.
The code's ladder class is `planned_stop` (since 0.12.62, Workflow #469 D4a: the package declares
the page and the run stops on purpose), which no default trigger item names, so no default
trigger item opens a ladder for it, and a startup package that ends with it opens none either (a
startup package never does).

**A page for a person (#479 PERSON, since 0.12.116).** A rung's package run that ends with
`contained_task_person_required` (a shared interrupt page whose entry declares `result:
"person_required"`) stops the ladder there in the same way, by its code: the rung is recorded
`failed` with `recovery_ladder_interrupted` caused by that code, and the ladder ends `exhausted` at
Warning, climbing no further: no application or emulator restart runs for it, since the screen is
the person's to deal with. The instance's `health.application.person_required` names the page,
and the instance waits until a person's resume with the word that the page is dealt with
(`person_dealt_with`, [scheduling-pause.md](scheduling-pause.md), "Resume") ends the wait
([scheduling-blackout.md](scheduling-blackout.md), "Order of the deferrals"). An entry block's
recovery that ended so is not climbed again in its stretch (`entry_recovery_end` `person_required`)
until the person's word ends the stretch with the wait. The code's class is `planned_stop`, so no
default trigger item opens a ladder for it. Fix round 1 (the coordinator's ruling 3): while the
instance waits, or another member of its device does, the wait holds its ladders as a scheduling
pause does (A6): whatever triggers one (a startup or connection preparation that failed, a
stability burst, a direct run under `trigger`, a drill), its admission is refused
(`recovery_ladder_suppressed` `admission_denied`), a climb under way is interrupted at its next
holding check (`recovery_admission_denied`; a rung that took the application down hands its
startup run off behind the routine gate, which the wait holds as well), a recovery the cool-down
kept and one an unavailable instance's probe held are let go with their record at the lease
sweep's tick, and an entry block's held recovery waits; so nothing restarts the application or the
emulator of a waiting device. Its automatic emulator start is held too (`automatic_start_hold`,
`skip_reason` `person_required`): the configured start at daemon start, the emulator watch's
restart and recognition, and an idle wake after `stop_emulator`; relief may still stop its
emulator ("Relief below the start gate"), which then stays stopped until the person's word.

**A game closed for maintenance (MAINT-HOLD, since 0.12.153).** A rung's package run that ends
with `contained_task_maintenance` (a shared interrupt page whose entry declares `result:
"maintenance"`) stops the ladder there in the same way, by its code: the rung is recorded `failed`
with `recovery_ladder_interrupted` caused by that code, and the ladder ends `exhausted` at Warning,
climbing no further, since no restart opens a game before its maintenance ends. The rung's run
already counted the instance's `health.application.maintenance` one higher and, where the instance
declares a startup package, stopped its application. Unlike the two above, the instance's entry block, if
one stands, ends there and its held recovery is dropped with its record, and the stretch stays open
to later climbs: once the maintenance deferral's time has passed
([scheduling-blackout.md](scheduling-blackout.md), "Order of the deferrals") a candidate is
dispatched, which is the next try, rather than the instance waiting for a person. Nothing else
holds its ladders, starts or idle actions.

**Busy ends (#411 B37, slice A35-S1; coordinator decisions Q1 to Q3 of 2026-10-21).** A rung's
package run that completes `success` on a `scheduling_outcome` mapping its package marks `busy`
([resource-declarations.md](resource-declarations.md), "Busy outcome mappings") ended on a page
that shows an activity still in progress: it does not recover the instance. The rung is recorded
`failed` with `recovery_rung_busy_outcome` (info; `outcome_key`, `page_id` the final page,
`held_ms` the time since the climb's first busy end, `limit_ms` the configured
`recovery_ladder.busy.outcome.max_wait_ms`, and `retry_after_ms` while the ladder holds). While
the climb has a return-home package (the return-home rung of the rungs it climbs, with a recovery
package it can run; never on a resource fence's ladder) and `held_ms` is below `limit_ms`, the
ladder holds its key, doing nothing, for `busy.outcome.recheck_ms`, no longer than what is left of
the limit (`retry_after_ms`), and then runs the return-home rung again: a busy end of the
application restart's or the emulator restart's startup package is held and re-checked the same
way, by the return-home package. Before the hold the key is renewed to the hold plus
`hold.margin_ms`; during it the ladder makes its holding check every `busy.poll_ms`, so a
shutdown, an install drain, a scheduling pause, a capacity refusal, a lost key or device link
ends the climb at the next poll (the return-home rung it was about to run again is recorded
failed with that interruption). The hold and the reruns repeat until a run ends:

- not busy: as above (recovered, or a failure the climb handles as before, going on to the next
  rung);
- busy at the limit, or busy without a return-home package: `busy.outcome.on_exhausted`
  decides. `stop` (the default) ends the ladder `exhausted` with `recovery_ladder_hold_exhausted`
  (warning; `held_ms`, `limit_ms`; caused by the last `recovery_rung_busy_outcome`): no
  application or emulator restart runs, the instance is not fenced, and the next trigger may
  start a new ladder once the cool-down allows. `escalate` goes on to the next rung, the last
  busy record carrying `held_ms` at least `limit_ms`. A climb without a return-home package
  always goes on as under `escalate`. `max_wait_ms` 0 holds nothing: `on_exhausted` applies at
  the first busy end.

**Settle gate (#411 A35, slice A35-S2; design `a35-design.md` §2.1, §4.3; coordinator decisions
of 2026-10-21, Q8 revised: the frame-change measure).** A return-home rung that fails, not by a
holding interruption, with a code whose ladder class `recovery_ladder.busy.screen.classes` lists
(default `pack_logic_mismatch`; `[]` turns the gate off), on a climb that has a return-home
package, does not escalate at once. Between the rung runs, with no run in flight, the ladder
first makes its holding check (an interruption: the failure is recorded as before and the climb
ends at its next holding check), renews its key to the probe's span plus `hold.margin_ms`, and
probes the screen: one host-minted `ObserveReadonly` request under the ladder's causation id
(`command.received`, `command.validated`) takes `busy.screen.probe_frames` read-only frames,
`busy.screen.probe_interval_ms` apart, each an ordinary keyless observer's capture with its own
records (#411 A49). Two consecutive frames are unchanged when the Runtime's one frame-change
measure between them ([color-digest.md](color-digest.md), "Frame change", the whole frame) is at
most `busy.screen.change_max_milli`.

- **Settled** (every consecutive pair unchanged): the rung is recorded failed with its run's own
  code and the climb goes on, as before the gate. An unknown screen that stays still is
  restarted as before.
- **Changing**: the rung is recorded `failed` with `recovery_rung_screen_changing` (info,
  `planned_stop`; `count` the frames probed, `score_milli` the largest change between two
  consecutive frames, `held_ms` the time since the climb's first changing verdict, `limit_ms` the
  configured `busy.screen.max_wait_ms`, and `retry_after_ms` while the ladder holds; caused by the
  run's code). While `held_ms` is below `limit_ms`, the ladder holds as after a busy end, for
  `busy.screen.recheck_ms`, no longer than what is left, and probes again: settled, it runs the
  return-home rung again (whose end is handled as every return-home end, this gate and the busy
  hold included); changing, it first compares the probe's last frame with the return-home
  package's entry pages and, when the frame shows one, runs the return-home rung again as on a
  settled screen, whether or not the screen still changes; otherwise it records the verdict and
  holds again (#411 A56, below). At the limit
  `busy.screen.on_exhausted` decides: `escalate` (the default; an unknown screen that never stops
  moving may be hung) goes on to the next rung, `stop` ends the ladder `exhausted` with
  `recovery_ladder_hold_exhausted` caused by the last `recovery_rung_screen_changing`.
  `max_wait_ms` 0 probes only: `on_exhausted` applies at the first changing verdict.
- **Probe unavailable**: a probe capture that fails or is refused (the capture path records its
  own failure), or frames the measure cannot compare (recorded as `capture_frame_invalid`,
  caused by the measure's refusal), make no verdict: the climb goes on as before the gate (after
  a hold, to the next rung). A renewal refused before a probe makes no probe either: before the
  first one the climb goes on while the ladder holds its key, after a hold it ends ("Rungs").

The screen hold's budget is its own, counted from the first changing verdict of the climb; the
busy hold's is the busy ends'. A climb that starts at a later rung (a start rung past
`return_home`) is not gated (decision Q4).

**Entry pages on a recheck (#411 A56, since 0.12.25; #411 comment 6355995369, fix 1).** A screen
that keeps moving is not always a load: a page with an animated background changes on every
probe, and its return-home package may know it. So on a recheck (a probe after a hold; the first
probe makes no comparison, since the run that just failed saw that screen), a changing probe's
last frame is compared with the return-home package's entry pages: the package the rung runs,
admitted again, its declared `entry_page` (one page or an entry page set; a `linear_steps`
package's first step page), evaluated on that frame as the package recognises its pages (the
frame read back from its artifact, through the display adapter's frame gate under the game's
declaration, [display-adapter.md](display-adapter.md)). When the frame shows one of them, the
return-home rung runs again at once, as after a settled probe: no changing verdict is recorded
for that recheck, and the run's end is handled as every return-home end. Since the comparison
spends part of what the probe's renewal left, the ladder first renews its key to
`hold.margin_ms`, or to the shortest renewal the scheduler takes when the margin is shorter
("Rungs"); a renewal refused there ends the climb. A page-graph package whose
`entry_page` is `any` (a return-home package starts from any screen) is compared too
(LADDER-ANY, the coordinator's ruling of 12-10), with the pages its run recognises at its entry:
every page of the package, the ones its first wait for any page evaluates, in one scene
evaluation of that one frame, without the wait's loading judgement or a target consensus's
samples (the rerun's own wait still applies both); the frame shows a page when it matches exactly
one (more than one is that wait's `contained_task_recognition_conflict`, a comparison that cannot
be made, as is a package whose pages need a consensus over more than one frame). A rerun that
ends busy is held as every busy end (`busy.outcome`: its own recheck, limit and `on_exhausted`),
the screen hold's time not reset. A package whose run
acts before it looks is never compared: a `linear_steps` package whose first step starts from
`any`, and a page-graph application entry (its first operation a `from: "any"` application
effect); nor is a page-graph package without `entry_page`; the hold goes on as before. A
comparison that cannot be made (the package not admitted, the game's standard-pack root refused,
the frame unreadable, refused by the frame gate or not evaluated) is recorded (`runtime.failed`
under the frame's links, with its own code) and counts as no entry page shown, so the hold goes
on as before; only a failure that poisons the Runtime ends it. Nothing new is configured or
recorded for the comparison itself.

While a hold waits, `Status` shows it as the instance's `ladder_busy_hold` (#411 A35-S5,
coordinator decision Q7): `kind` what the ladder waits for, a closed vocabulary (`busy_outcome`
for a busy end; `screen_changing` for A35-S2's changing-screen hold, shown once that hold passes
it), `held_ms` the time since the climb's first hold of that kind began, on the Runtime clock at
the read (the reruns between holds included), and `limit_ms` that kind's configured
`max_wait_ms`. The member is absent while no hold waits, also while the return-home rung runs
again (that run is the instance's run). It is the ladder's own state in memory: nothing is
recorded for it and no configuration is read for it. `ac_overview` shows the same member in the
instance's row.

### Ladder profiles (Workflow #398 RD-4)

Model-398 v1.1 §6.2-§6.6, option B (coordinator ruling of 2026-10-15): a ladder climbs the rungs
of the profile its instance takes. `recovery_ladder.profiles` names profiles
(`{"<name>": {"rungs": [...]}}`; a name is 1 to 64 bytes of lowercase letters, digits and `_`,
starting with a letter), each profile's `rungs` written and checked as the section's are;
`recovery_ladder.kind_profiles` gives a device kind (`emulator`, `handset`;
[device-binding.md](device-binding.md)) a profile; an instance's own `recovery_ladder_profile`
(its `instances[]` entry) comes first. The order of use is the instance's key, then the kind
table, then the section's `rungs`. The defaults give the kind `handset` the profile `handset`:
`return_home`, then `application_restart`, with no emulator restart and no new action (a handset
has no emulator to restart, and the Runtime never restarts the phone); an emulator names no
profile and climbs the section's `rungs`. A ladder takes its profile with its snapshot when it is
admitted, so a profile changed while it waits applies to the next trigger only, and its
`recovery_ladder_started` names it (`profile`). A start rung is a position in the rungs the
instance climbs; `recovery_ladder.rules.start_beyond_profile`, the sixth rule beside B1-B5, says
what a start beyond a profile's rungs does:

- `exhaust` (the default): the climb starts, every rung of the profile is recorded skipped
  (`before_start_rung`), and the ladder ends `exhausted` with `rungs_tried` 0, as a ladder whose
  rungs are all skipped ends: no rung runs, the key is released once, and the cool-down opens as
  `rules.cooldown_opens_on` says. On a handset under the defaults, `navigation_exhausted` (start
  rung 3: the navigation recovery already returned home and restarted the application) ends this
  way, so nothing that recovery just did is done again;
- `last_rung`: the climb starts at the profile's last rung (on the default handset profile, the
  application restart);
- `refuse`: every trigger item's start rung and `trigger_defaults.start_rung` must lie within
  every profile's rungs; the section check refuses any other with `recovery_ladder_config_invalid`
  (`start_rung_out_of_range`, `config_key` `recovery_ladder.profiles.<name>`) at start and in
  check-config, and through an instruction the same value is `config_value_invalid` and the
  configuration in effect stays.

Under `exhaust` and `last_rung` a start rung is checked against the section's `rungs` only, as
before. No code, skip reason or record member is added for the rule. B5 applies to a handset's
start gate ([application-lifecycle.md](application-lifecycle.md), "The handset start gate"): a
rung whose run the gate holds before its first step (`device_locked`, `device_thermal_hold`,
`device_battery_low`, `device_in_use`, and since Workflow #515 NO-WAKE `device_asleep`) is skipped
`device_not_ready` (`recovery_rung_skipped_device_not_ready`), or fails with that code under
`rules.entry_unavailable = fail`; after the application restart's stop it fails, as every
unavailable entry after the stop does.

### Cool-down, suppression and interruption

Cool-down: `cooldown_secs` (default 600), overridden per instance by
`stuck_recovery_cooldown_secs`; at most one ladder per window. The window opens when a ladder
gets the key under `rules.cooldown_opens_on = admitted` (the default), or whenever an item
matches under `triggered`. A trigger inside the window whose item respects the cool-down
records `recovery_ladder_suppressed { reason: "cooldown", until_unix_ms, rule }` and starts no
ladder then; since #503 LADDER-HOLD (0.12.112) a scheduled run's task-stage trigger so suppressed
is not dropped but held for the window's end (below), as AVAIL-1 and ENTRY-A hold theirs, and a
preparation's or a direct run's still does nothing else; a trigger while a ladder holds or
waits for the instance (read from the scheduler) records `reason: "already_running"` (`until_unix_ms` is the window end) under
`rules.already_running = suppress` (the default), and under `queue` waits behind that ladder in
the same queue and is judged against the cool-down again when it gets the key. Scheduling
pause, shutdown or capacity denial suppresses admission (`admission_denied`); so ends a ladder that
waits behind an instance's pause when a change of the instance's entry replaces its application
(Workflow #513 B1-4, since 0.12.192; [runtime-interface.md](runtime-interface.md), "A change of an
entry").

Workflow #489 AVAIL-1 (since 0.12.76; [scheduling/README.md](scheduling/README.md), "An
unavailable instance is probed again"): a trigger the cool-down suppresses (at admission, or a
queued ladder judged again when it gets the key) while its instance is unavailable by a failed
device self-check no longer does "nothing else": the recovery is held with the instance until the
`until_unix_ms` its suppression names. At that time (no later than the lease sweep's next tick)
the instance's self-check runs as a probe; passing, the instance is available and the held
recovery is dropped; failing, the instance's window in force is read again (fix round 1): one a
later climb or a `triggered` admission opened meanwhile keeps the recovery held until its end,
when the next probe runs; once no window runs, the held recovery is admitted as it would have been
without the cool-down (the scheduling pause, shutdown, capacity, a blackout and a ladder that holds
or waits for the instance still decide it), as a new ladder of the same trigger with a request id,
a causation id, a holder and a claim of its own (a ladder suppressed on its key under `queue` had
its claim granted and released under its first ids), and its claim queued. The window still holds a recovery back
while it runs; a person's drill it refuses is not held; a pause, a fence or an idle stop of the
instance drops a held recovery. Fix round 2 (item 4): one recovery is held per instance, a later
suppression replaces it, only a failed probe's settlement releases it, and each drop (replaced,
the instance leaving the unavailable instances, a pause, a fence, an idle stop) writes the dropped
ladder's own `recovery_ladder_suppressed` `cooldown` once more, its `until_unix_ms` the end it was
held to; a trigger so ends in `recovery_ladder_started`, a suppression of another reason, or a
second `cooldown` suppression. Which windows open, and when, is unchanged: a suppression never
opens the window that suppressed it (the admission reads the window's end before a `triggered`
item writes a new one), so a `cooldown` suppression names a window an earlier admitted ladder
(`admitted`) or an earlier matched trigger (`triggered`) opened.

#503 LADDER-HOLD (0.12.112; the third shape of the hole AVAIL-1 and ENTRY-A closed, see
[scheduling/README.md](scheduling/README.md)): a scheduled run's task-stage trigger the cool-down
suppresses on an instance that is available and not blocked at its entry (the run's main package
started and failed, so ENTRY-A blocks nothing) is no longer let go at the run's settlement. The
instance keeps it, one per instance (a later suppression replaces it, the replaced one's drop
recorded as AVAIL-1 records its drops), and the lease sweep, after the entry blocks', admits it as
AVAIL-1 admits its held recovery (the cool-down not read, every other admission rule as for every
ladder) once the instance's window in force, read again at each tick, has ended and no ladder
holds or waits for the instance; one window, one ladder still, and no count bounds it. Fix round 2:
from the moment the lease sweep takes it up until its admission has had its result (its ladder's
claim queued, or its refusal recorded) the evaluation still reads it as kept, so no evaluation
finds the instance with neither the kept recovery nor its ladder. While it is kept, a run on the
instance that succeeds (a scheduled run, a client's or the Lab's, a startup package, a rung's run),
anything that ends an entry block (a recovery, a fence) and a resume of the instance or the global
one drop it at once; a pause of the instance or the global one, an idle stop, a blackout that
covers the instance and an entry block set on it drop it at the lease sweep's next tick; each drop
writes the same `recovery_ladder_suppressed` `cooldown` once more. It lives in memory only, as the
window does: a Runtime restart drops it with the window, unrecorded. A trigger so ends in
`recovery_ladder_started`, a suppression of another reason, or a second `cooldown` suppression; no
code is added. The pair (instance, task) whose failure started a ladder or had it so suppressed is
not dispatched again on the instance before that window's end, nor (fix round 1) while a cool-down
window is in force there or the instance keeps such a recovery, nor (fix round 2) while a ladder
holds or waits for the instance, each read again at every evaluation, so the kept recovery and the
window its ladder opens come first; that wait follows the pair's latest failure alone and ends for
good at the first evaluation that finds none of these ([policy-suspension.md](policy-suspension.md),
"A pair whose runs keep failing").

The rules that stay in code (M387 §2.2b, Alice 10-10): only a physical instance starts a ladder;
the ladder's own preparation never does; shutdown and an install drain refuse a trigger and end
a climb; a lost key ends a climb; a capacity refusal and a scheduling pause refuse a trigger and
end a climb; an interrupted climb ends `exhausted` at warning and one whose rungs failed on their
own at error. Once a ladder holds the key (Workflow #369 H-3, ruling Q8), every rung boundary,
every control step, every readiness poll, every busy-hold poll (#411 B37), the settle gate's
probe (#411 A35) and (#480 PG-2b, since 0.12.73; [scheduling-pause.md](scheduling-pause.md),
"The dispatch gate") the application rung's first stop (on a member of a device group of several
the stop of the other members, else the stop of the assigned application), each rung's startup
package run and the settle gate's rerun of the return-home package, just before them, checks that it
still holds the key and that no
scheduling pause or capacity refusal (`recovery_admission_denied`) or shutdown
(`recovery_ladder_shutdown_requested`; one accepted while the check runs is
`recovery_ladder_drain_requested`, which an install drain raised until 0.12.62) intervenes; a key it no longer holds is `recovery_ladder_key_lost` (its continuation is
cancelled). Such an interruption fails the current rung (`recovery_ladder_interrupted`, caused
by that reason) and ends the ladder `exhausted` at warning, followed by its one release. A
scheduling pause that interrupts a rung after it took the application down or brought the
emulator up, before its startup run, leaves that run owed: the rung hands it off as an emulator
start under a pause hands off its startup package, its claim queued behind the pause (#480
PG-2b fix round 1; [scheduling-pause.md](scheduling-pause.md), "The dispatch gate"). A
superseded preparation trigger records `preparation_superseded`; these two reasons use
`until_unix_ms: 0` (no inferred wake time).

### Drills (Workflow #390 DRILL-1)

Forced compromise T-08 (the recovery route could not be tried by hand) and coordinator ruling 9
of wave 13: a person may ask for a drill of one physical instance's ladder,
`DrillRecoveryLadder { instance_alias, mode }`, an option-two operation (the Lab's
`drill <selector> [--device]`, MCP `ac_drill` with `instance` and
`device`; [runtime-interface.md](runtime-interface.md)). Until Workflow #434 LAB-6S1b only an
explicit User+Ui or Cli+Cli request could issue it (the emulator control origin gate: a drill may
restart the emulator); since then every client envelope may, the Lab's `drill` included. It is
only for a physical instance. The direct-run rule does not change: a direct task run still
starts no ladder while `rules.direct_runs` is `exempt`.

- **Recorded like a real ladder, tagged `drill`.** The request is recorded as a command
  (`command.received`, then `command.validated` or `command.rejected`). The drill is a ladder
  with trigger `stage: drill`, `failure_code` `recovery_ladder_drill_requested`, no run, task,
  preparation, rule or match, and `start: immediately`; it matches no trigger item, so it starts
  at `trigger_defaults.start_rung` and the cool-down holds it as
  `trigger_defaults.respect_cooldown` says, as a resource fence's ladder does. It is admitted as
  every ladder is (shutdown, the scheduling pause, business capacity, a ladder that holds or
  waits for the instance under `rules.already_running`, the cool-down), its claim
  is queued (routine, high, no deadline; claim kind `ladder`, so a later trigger sees it as a
  ladder), and it climbs on the instance's worker by the same plan, holding checks and records as
  any ladder. Every record of its own (`recovery_ladder_started`, `recovery_rung_finished`,
  `recovery_instance_stopped`, `recovery_environment_ready`, `recovery_ladder_finished`,
  `recovery_ladder_suppressed`) carries the payload member `drill: true`; no other record
  carries it, and a `recovery_ladder_started` carries it exactly when its trigger's stage is
  `drill`. Its records are linked to the instance and the request's correlation id, under the
  drill's own request id (`ladder_request_id`) and causation id.
- **Never the device unless the request says so.** `mode: plan` (the default of both frontends)
  never acts on the device: the plan is recorded as it is, every rung the ladder would run is
  recorded `skipped` with `recovery_rung_skipped_drill_plan` (reason `drill_plan`), and the climb
  ends `recovery_ladder_finished { ladder_result: "planned", rungs_tried: 0 }` at info. A plan
  drill changes nothing the ladder keeps: it opens no cool-down window and leaves a resource
  fence's stage as it was. `mode: device` climbs the rungs on the instance exactly as a real
  ladder does, under the same key, admission guard, fences and holding checks, opens the
  cool-down window as a ladder that got the key does, and ends as a real climb ends. Since
  0.12.108 (#503 MEM-3, "Rungs" above) its emulator-restart rung asks the start gate as a real
  ladder's does, one path: held after its Stop the instance sleeps until its idle wake, held before
  it the rung is skipped, and the drill's records and its `recovery_ladder_finished` show that end
  as any rung's. A plan drill reads nothing and asks no gate.
- **Answer and refusals.** Once the drill is admitted and its claim queued the request completes
  (`request_drill_recovery_ladder_completed`) with `RecoveryLadderDrillQueued { drill:
  {instance_alias, mode, ladder_request_id} }`, before the drill climbs. Refused, after its
  `command.rejected`: `recovery_ladder_drill_disabled` (stuck recovery is off for the instance),
  `recovery_ladder_drill_already_running` and `recovery_ladder_drill_cooling_down`
  (`next_eligible_unix_ms`), each after the drill's `recovery_ladder_suppressed`, and
  `recovery_admission_denied` when shutdown, a pause or capacity refused the admission (also
  after its suppression record); a refused claim keeps the claim's own refusal.

### Records

Facts are `runtime.lifecycle_observed` events (origin `(Runtime, Runtime, Runtime)`) linked to
the instance and the trigger's actual correlation id, under a fresh request id and the ladder's
own causation id. Phases (`kind`, snake_case, unknown fields refused):

| phase | fields | severity |
| --- | --- | --- |
| `instance_preparation_finished` | `stage` (a preparation stage: never `task` or `stability_warnings`), `capture`, `input` (typed backend observation statuses), `outcome?` (the preparation's failure); linked to the instance and real self-check request | a failure: its outcome's category; otherwise info |
| `recovery_ladder_started` | `trigger { stage, run_id?, task_id?, preparation?, failure_code, rule?, matched?, start }`, `rungs: [{ rung, state: "pending" \| "skipped", reason? }]` (one to three, in the configured order, no action twice; `reason` exactly when skipped), `config_digest` (64 lowercase hexadecimal digits: the SHA-256 of the section's values the ladder climbs by), `profile?` (the name of the ladder profile the instance climbs by, Workflow #398 RD-4; absent when it climbs the section's `rungs`) | info |
| `recovery_instance_stopped` | `stop { sequence, event_id }` (confirmed Stop command terminal) | info |
| `recovery_environment_ready` | `stop`, `start`, `preparation` (actual event references in increasing sequence order) | info |
| `recovery_rung_finished` | `rung`, `rung_result: "recovered" \| "environment_ready" \| "failed" \| "skipped"`, `run_id?`, `outcome?` (why a rung failed or was skipped; a skip is `recovery_rung_skipped_<reason>`, info; a busy end is `failed` with the busy run's `run_id` and `recovery_rung_busy_outcome`, info, #411 B37; a return-home failure on a changing screen is `failed` with `recovery_rung_screen_changing`, info, caused by the run's code, once per changing verdict, #411 A35); `environment?`. One rung may have several records in one ladder: the return-home rung's, once per run after a busy hold and once per changing verdict of the settle gate | its outcome's category when it has one; otherwise info |
| `recovery_ladder_finished` | `ladder_result: "recovered" \| "environment_ready" \| "exhausted" \| "planned"`, `rungs_tried` (distinct rungs executed, not skipped; at most 3; 0 for `planned`, above 0 for `recovered` and `environment_ready`), `outcome?` (exactly when `exhausted`: `recovery_ladder_exhausted`, caused by the outcome of the last rung that failed or, since 0.12.205, was skipped with `recovery_rung_skipped_not_in_front` (no cause when every rung was skipped for another reason), `recovery_ladder_interrupted`, caused by the holding interruption, or `recovery_ladder_hold_exhausted`, caused by the last busy rung's outcome, #411 B37, or by the last `recovery_rung_screen_changing`, #411 A35); `planned` only on a drill's record (Workflow #390 DRILL-1) | success and `planned` info; `exhausted` error (`recovery_ladder_exhausted`) or warning (`recovery_ladder_interrupted`, `recovery_ladder_hold_exhausted`) |
| `recovery_ladder_suppressed` | `reason: "cooldown" \| "already_running" \| "preparation_superseded" \| "admission_denied" \| "blackout"` (`blackout`: a trigger inside a blackout, `until_unix_ms` its end; written from SR-4a on, read from v0.12.0 on, [scheduling-blackout.md](scheduling-blackout.md)), `until_unix_ms`, `rule?` (the trigger item that matched; absent for a fence's ladder) | admission denial warning; otherwise info |

Ledger revision 3 (Workflow #378 A3): a phase's severity is its `outcome`'s category, else
the event type's (`info`); `outcome` is the record envelope (`contracts/v012-register.md`
§1.9, E3, E6).

A trigger names `rule` (the item's `id`: 1 to 64 bytes of lowercase letters, digits and `_`,
starting with a letter) and `matched`: `{ "by": "code" }`, `{ "by": "class", ladder_class }` or
`{ "by": "warning_burst", count, window_ms, first_unix_ms, last_unix_ms }`; and `start`
(`immediately` or `after_performance_release`). Validation checks only that a record agrees
with itself (no code table): task triggers use `stage: task` (the deserialization default),
require task/run IDs and a rule matched by code or class, and omit `preparation`; preparation
triggers require `preparation` (sequence above 0), a rule matched by code or class and omit
task/run IDs; `stability_warnings` triggers name nothing but a rule matched as a warning burst of
at least one record in a window above 0 whose first record is not after its last;
`recovery_preparation` triggers are refused; `resource_fence` and `drill` triggers name no run,
task, preparation, rule or match. A record of any other phase never carries `drill: true`, and an
`instance_preparation_finished` never names the stage `drill` (Workflow #390 DRILL-1).
`environment_ready` is valid only for R3, with no run ID and an
`environment` event reference. `recovered` continues to require a real successful package run
ID. Unknown fields are refused.

`rung` is `return_home`, `application_restart` or `emulator_restart`; a skip `reason` is
`no_recovery_package`, `no_startup_package`, `no_emulator_control`, `capture_unavailable`,
`input_unavailable`, `adb_unavailable`, `resource_fence`, `before_start_rung`,
`device_not_ready` (a handset's start gate held the rung's run before its first step;
Workflow #398 M398 §6.4, §6.5, written from RD-4 on) or `drill_plan` (a plan drill did not run the rung; Workflow
#390 DRILL-1). Since 0.12.77 (Workflow #490 ENTRY-A fix round 4, [policy-suspension.md](policy-suspension.md),
"Where a block's recovery starts and when") the `emulator_restart` rung of an entry-blocked
instance's ladder, after a ladder of the instance's stretch of entry blocks ran it already, is
planned `pending` and recorded `skipped` in its `recovery_rung_finished` with the outcome
`recovery_rung_skipped_emulator_restarted_in_stretch` and no new skip reason, as a plan drill's
rungs are: the emulator is restarted at most once in a stretch. A ladder with no recovery package,
no startup package and
no emulator control records `recovery_ladder_started` (all rungs skipped), one
`recovery_rung_finished` (`skipped`) per rung and `recovery_ladder_finished` (`exhausted`,
`rungs_tried` 0).

Host configuration: the `recovery_ladder` and `host_claims` sections reach the host in the
configuration manifest (a host started without one reads the defaults file's).
`RuntimeHostConfig::with_stuck_recovery` takes per-alias settings for an instance the manifest
does not carry; `validate` refuses an invalid alias or a cool-down outside `1..=86400` with
`invalid_stuck_recovery`, and startup refuses an alias that is not registered with
`stuck_recovery_instance_unknown` (both fatal).

## Configured start at daemon start (Workflow #369 S6c)

<!-- Workflow #369 S6c (model-369-queue v3.1 H-5, §7 row 8): #643's configured start rebuilt as
one claim per instance in the instance's one queue. -->
An instance configured with `"start_emulator": true` (`actingd` configuration, Workflow #369
S6a: off unless the instance names it; discovery-bound instances only,
`start_emulator_requires_discovery_binding` otherwise; manifest parameter
`instance.<instance_id>.start_emulator`) whose emulator is stopped when the daemon starts (its
ADB endpoint is pending) is started by the Runtime itself, on an autostart claim
(`ClaimKind::Autostart`). An instance already running gets the usual start preparation only.
emu-watch (Alice's ruling 35: starting the emulators belongs to the Runtime; a pause holds only
dispatches; #414 option 3): a scheduling pause, the instance's own or the global one (a restored
one included), never holds or queues the claim and never makes it yield. PAUSE-AUTO (since
0.12.34, "Pauses (PAUSE-AUTO)" below): the instance's own pause keeps the daemon start from
requesting the claim, and ends one it meets on the claim's key, without a Start; #480 PG-1 (since
0.12.72, "Pauses (PG-1)" below): so does the global pause. Workflow #429 R-3
(since 0.12.39; [runtime-config.md](runtime-config.md), "Starting an instance's emulator"): the key
is settable, and the daemon start claims the instances it is on for in effect at that start (the
file's value or a restored instruction's), not a list taken from the file: the configured ones in
configuration order, then any other discovery-bound instance an instruction turned on, by alias.
`RuntimeHostConfig::with_emulator_autostart` is what the key is for an instance whose
configuration does not carry it (a host started without actingd's manifest).

- **When.** `actingd` enqueues the claims once, after policy initialization succeeded (without
  a `policy` section, right after the host started) and before `runtime_ready`; the enqueue
  does not block, so `runtime-info.json` is not delayed. Host configuration:
  `RuntimeHostConfig::with_emulator_autostart` takes the aliases in configuration order;
  startup refuses an alias that is not registered (`emulator_autostart_instance_unknown`) or a
  fixture instance (`emulator_autostart_requires_physical_instance`), both fatal, with the
  alias; `RuntimeHost::enqueue_emulator_autostart` enqueues the claims.
- **The claim.** A Runtime-internal claim that no scheduling pause holds (emu-watch; it was a
  routine claim before): no deadline (`scheduler.queued` carries `u64::MAX`), normal priority,
  never preempting, under its own `AcquireLease` request (origin `(Agent, Adapter)`, the host's
  synthesized connection), with a 120 s key. Like an operator control it takes neither the
  bound-endpoint check nor the performance-control lease gate and is granted with drain
  capacity, so a stopped (pending) instance is granted it. Every claim is visible: a holder from
  the enqueue (`lease.requested`, `scheduler.admitted`, `lease.granted` under the claim's
  request; status `lease_active`), paused or not, or a queued entry behind another holder
  (`lease.requested` + `scheduler.queued`), which counts as waiting work. A takeover cooldown is
  waited out in the queue. A pending instance stays withheld from policy until its start and
  preparation pass.
- **Network first.** Once granted, the claim waits on its instance's worker
  (`actingd-instance-<alias>`) while it holds the key, never on a shared thread. It reads the
  operating system's connectivity status at once and every 5 s, for at most 600 s (on Windows
  `GetNetworkConnectivityHint`; internet access and constrained internet access count). The
  Runtime opens no connection and resolves no name. An unknown status (the operating system
  reports an unknown level, the query fails or does not exist) goes on at once and is reported
  once. When no internet access is reported within 600 s, the start is refused: the claim's
  `command.received`, then `command.rejected` + `runtime.failed` with
  `emulator_autostart_network_unready` (`alias`, `elapsed_ms`), and the claim releases its key;
  the instance stays stopped.
- **Holding checks.** The wait ticks every 500 ms. At each tick the claim renews its key to
  120 s whenever less than 30 s is left (the usual renew set, Info, under the claim's request;
  a refused renewal refuses the start with the pair, carrying `lease_expired` or
  `lease_missing`), and it ends its hold before the Start:
  - on a drain or a shutdown: it releases its key (the next daemon start enqueues it again);
  - when an operator emulator control waits on the instance: it is superseded and releases its
    key with no `command.*` record, so the operator's control is granted within its 5 s; once
    the Start is being driven the claim does not yield, and an operator control that arrives
    then waits its 5 s and may be refused `lease_queue_expired` naming holder `autostart`;
  - when the instance already runs (an operator started it): it releases its key and does
    nothing;
  - PAUSE-AUTO (since 0.12.34): when the instance's own scheduling pause holds it ("Pauses
    (PAUSE-AUTO)" below), or (#480 PG-1, since 0.12.72) the global pause: it releases its key and
    starts nothing;
  - Workflow #429 R-3 (since 0.12.39), after the pause: when the instance's `start_emulator` is
    off in effect (turned off while the claim waited): it releases its key with no `command.*`
    record and no failure pair, starts nothing, and reports `emulator_autostart_skipped`
    (`skip_reason` `start_emulator_off`, also a `device_state_observed` record under the
    instance), once: the claim ends. A watch claim's request leaves the watch's bound; an idle
    wake's claim spends the wake, which is not owed again. A recognition claim (EMU-BIND) starts
    nothing and does not ask.
- **Pauses (PAUSE-AUTO, since 0.12.34; Alice's ruling 117 A of 10-31, on the review's constraint
  that a start queued before the pause must not slip past it; production 10-31: every instance
  is paused, and the emulators are started by hand for maintenance).** Every automatic emulator
  start asks one question before it starts an emulator: may this instance be started now
  (`automatic_start_hold`, `host/emulator_autostart.rs`, the one place #429 R-7b extends with the
  player hold). The instance's own scheduling pause, in any stage (`draining`, `paused`,
  `released`, a restored pause included), says no; since 0.12.72 the global pause does too
  ("Pauses (PG-1)" below). The daemon start
  asks it before it requests a claim: an instance it holds gets no claim and is not counted in
  `emulator_autostart_queued`, and one `emulator_autostart_skipped` (info; `alias`,
  `skip_reason` `instance_paused`, no `watch_kind`; a `device_state_observed` record under the
  instance and its report line) says so. The claim asks it again on its key at every tick of its
  hold, so the last time just before the Start: a claim requested before the pause began (waiting
  for the network, its turn or a blackout's end) ends there, releases its key with no `command.*`
  record and no failure pair, starts nothing, and records the same skip. IDLE-1's wake after
  `stop_emulator` asks it the same way ("Emulator watch", "Idle stop (IDLE-1)"), and so do the
  emulator watch's restart and recognition claims (R3, EMU-BIND; the coordinator's rulings of
  10-31 on rulings 112 and 117 A): the watch asks before it requests a claim (WATCH-P), and a
  claim requested before the pause began asks again on its key and ends the same way, starting,
  binding and preparing nothing, its skip with its `watch_kind` (`restart` or `recognize`); the
  request it counted against the watch's bound is given back, so a skipped restart or recognition
  takes no place among `emulator_control.restart_attempts`. Each start records its skip once per
  pause revision (the memory of WATCH-P's skips, never persisted; each of the watch's kinds shares
  one entry between its polls and its claim). The pause is
  still no routine gate of the claim: it neither queues it nor makes it yield. After the resume a
  next daemon start, the watch's first poll and the next idle check behave as before; the daemon
  start does not run again at the resume, so an emulator a paused daemon start left stopped is
  started by the watch (R3, while `emulator_control.watch_enabled`) or by a person. An explicit
  emulator control (the Lab's `emu start|stop|restart`, on the command line and through MCP) never asks it and runs under a pause
  as before. No configuration key.
- **Pauses (PG-1, since 0.12.72; #480, the owner's requirement on board #480 of 11-17: after
  "pause all" the Runtime starts no emulator and launches no game by itself, and a pause she
  presses stands; production 11-17: under the global pause the watch restarted the emulator of the
  one instance without a pause of its own).** The global pause, a restored one included, holds
  every automatic emulator start as the instance's own pause does: the configured start at daemon
  start, the watch's restart and its recognition (both paths), IDLE-1's wake after
  `stop_emulator`, and on its key every claim of them requested before the global pause began, up
  to just before the Start (the watch's request given back to its bound, an idle wake owed again);
  since PG-1's fix round the claim asks once more after its last status read, so a pause pressed
  while that read runs stops the Start too, and since its fix round 2 once more with the
  instance's admission guard in hand: as the last thing before the provider's Start (after its
  wait for that guard, the close of the old session and the renewal), and, for a recognition, once
  it has that guard, before its preparation reads the status and binds. Since fix round 3 (the
  coordinator's ruling: a start that a pause stopped was never a command) the start's
  `command.received` is written only after that last ask, just before the provider's Start, so a
  start held anywhere before it records no `command.*` and no `runtime.failed` record at all, only
  its skip, as every held start does; a start that fails before that ask (its fence, the close of
  the old session, its renewal) records its `command.received` and then its failure pair, as a
  start refused before anything was driven does. Either then ends as held on its key, as above,
  nothing started or bound. A person's, an agent's or the Lab's explicit emulator control records
  its `command.received` first, as before, and its records and their order are unchanged. A pause
  pressed during the
  recognition's own bounded status read, under the guard, does not stop its bind; the startup
  package it queues then waits behind the pause's gate.
  Its skip is `emulator_autostart_skipped` with `skip_reason` `global_paused` (info; its own word,
  one cause), once per global pause revision, start and instance, counted against no bound and
  reporting no used-up bound; a lifted and set again global pause is a new revision and records
  again. An instance that both pauses hold records `instance_paused` (one stable word: the
  instance's own pause answers first), and its own resume under the global pause leads to one
  `global_paused` at the next skip. After the global resume nothing special is owed: the first
  poll restarts or recognizes as for any instance, and a withheld idle wake is taken up at the
  next idle check, as after an instance resume. What a person sees: under the global pause an
  emulator that is off stays off (and a running one is not bound or prepared by the watch); after
  the resume the watch brings it back. `Status` (the overview's `global_pause` block and the
  instance's `emulator_state`) already shows both halves of that, so no member is added; the skip
  is a `device_state_observed` record under the instance and the same daemon report line. A Start
  that has begun is not interrupted (its readiness wait is shared with a person's control): an
  instance pause waits it out, with no bound of its own, and is never lifted because of it
  ([scheduling-pause.md](scheduling-pause.md), "Instance pause: three stages", (c)). An explicit
  emulator control still never asks.
- **Order.** The claims holding their keys take a start turn one at a time, the first in
  configuration order first, so their Starts follow one another in that order; a claim that
  waits queued takes part once it is granted. The turn holds no key and no queue position, and
  a claim waiting for it keeps renewing its key. The turn knows a claim by its instance (EMU-HANG
  F6, 0.12.141): the place is the configuration order at the claim's request and only orders the
  claims (one place, then by instance), so after an instance is removed while the Runtime runs,
  two claims whose places came out the same still start one after the other.
- **Commit headroom and spacing (#503 MEM, since 0.12.102; [v012-register.md](v012-register.md)
  §1.556).** Each emulator the Runtime starts commits several gibibytes, and a host whose commit
  reaches its limit fails allocations in every program on it, the Runtime included. So, with the
  turn in hand and before the last checks and the Start, the claim asks the start gate at every
  tick. Two configuration keys decide it ([runtime-config.md](runtime-config.md), "The
  `emulator_control` section"): the host's available commit (on Windows `GlobalMemoryStatusEx`,
  `ullAvailPageFile`, beside the commit limit `ullTotalPageFile`; a page file that could still
  grow is not counted) must be at or above `emulator_control.start_commit_reserve_bytes` (default
  16 GiB; `0` turns the check off and reads nothing), and `emulator_control.start_spacing_ms`
  (default 2 minutes since 0.12.191, 30 s before; `0` none) must have passed since the latest
  emulator Start of any kind returned from the provider. The claim reads the commit at once and then every 5 s, and reads both keys
  in effect at every tick, so an instruction applies at the next tick. While the gate holds, the
  claim keeps the turn and its key and ticks on, so the claims behind it wait for the turn as
  before, and whatever ends a hold above ends this wait (a drain or a shutdown, an emulator
  control waiting on the instance, the pauses, `start_emulator` turned off); the wait has no
  deadline, so the instance is not handed to nobody and the watch counts no second restart (it
  requests none while a claim waits). An idle wake held here stays under way and is admitted late,
  never dropped or moved earlier. What a person and a reader of the state are told (each a
  `runtime.failed` record under the instance's links, its severity the code's category, and the
  same report line; the gate's records are not the start's, so a start a pause holds afterwards
  still records no `command.*` and no `runtime.failed` of its own, as "Pauses (PG-1)" says): `emulator_autostart_commit_short` (warning; `alias` the instance first in line,
  `commit_available_bytes`, `commit_limit_bytes`, `commit_reserve_bytes`, and `idle_action`
  `stop_emulator` for an idle wake) once per short episode for the whole host, from the first
  short read until an automatic start passes the gate again; `emulator_autostart_commit_ready`
  (info; `alias`, `elapsed_ms` since the episode began, the read that passed and the reserve) when
  that start passes; `emulator_autostart_commit_unknown` (warning; `alias`, `failure_code` the
  read's code, `commit_reserve_bytes`) once per failing streak, from the first failed read until a
  read succeeds: a read that fails lets the start go on (the spacing still applies), since a guard
  that cannot see must not stop the starts. The spacing wait alone records nothing: it ends by
  itself within `start_spacing_ms`. Never held, and never asking the gate: a person's, an agent's
  or the Lab's emulator control (start, stop, restart), any Stop, a recognition (EMU-BIND, it
  launches nothing), a startup package and an application start. Their Starts only stamp the time
  the spacing counts from, so a person's start delays the next automatic one. Since 0.12.108 (#503
  MEM-3, [v012-register.md](v012-register.md) §1.573) the ladder's emulator-restart rung asks this
  gate too, through the same function, once before its Start ("Rungs" above): it is held while an
  automatic start holds the turn (since EMU-HANG H8, not one the gate held short at its latest
  ask where the rung counts its own Stop; since #503 MEM-5, not one that waits for physical
  memory) or another rung's Start is under way, and its pass marks
  its Start as under way until that Start returns (or the rung ends otherwise). While a rung's Start is under
  way the claim whose turn has come is held after the headroom check, where the spacing holds it,
  and nothing is told for it; the rung's Start stamps the spacing where it returns, as every Start
  does, and the pass stamps nothing. The gate's three records are written under whichever asker the
  episode or the streak meets first. The gate's memory (the latest Start's time, the open episode,
  the failing streak, the rung's Start under way, and since EMU-HANG H8 whether the start holding
  the turn was held short at its latest ask) is the Runtime's memory only; a restart begins
  with none. The network wait, the pauses, the claims and their order are unchanged, and with no
  rung under way so is everything a claim reads and records.
- **The share of the emulators just started (#503 MEM-4, since 0.12.120).** An emulator takes its
  commit over minutes after its Start returns, so the reserve the gate requires, of an automatic
  start and of the ladder's rung alike, is `start_commit_reserve_bytes` plus
  `emulator_control.start_ramp_reserve_bytes` (default 6 GiB) for each emulator whose Start of any
  kind returned within `emulator_control.start_ramp_ms` (default 5 minutes), counted from its
  latest Start and once. Only a Stop of any kind that returns the emulator stopped ends its share;
  after a Stop that failed the emulator most likely still runs, and it counts to the window's end.
  The asker's own instance is never counted: an automatic start (the daemon start's, the watch's
  restart, an idle wake) asks because its emulator does not run now, so the share its last Start
  left has no process any more, and the ladder's rung asks for the emulator it stops itself. The
  gate's records keep the reserve alone in
  `commit_reserve_bytes` and, while the share is not 0, add it (`commit_ramp_reserve_bytes`) and
  the emulators counted (`commit_ramp_count`); either key `0`, or the reserve `0`, turns the share
  off and leaves the gate as it was.
- **Physical memory (#503 MEM-5, since 0.12.191; the coordinator's rulings of 12-26).** A host can
  use up its physical memory while its commit is far from the limit, and an emulator started then
  slows every program on it. So an automatic start the commit and the spacing let go on also waits
  while the host's available physical memory (the sample the capture frame stores budget from, read
  beside the commit, at once and every 5 s) is below `emulator_control.start_memory_reserve_bytes`
  (default 6 GiB; `0` turns the check off and reads nothing). It keeps the turn and its key and
  ticks on, and what ends the gate's wait above ends this one. Short physical memory only slows the
  host, so this wait has an end: `emulator_control.start_memory_wait_ms` (default 10 minutes) after
  the memory first held it the start goes on all the same. Each start waits its own time, counted on
  the Runtime clock, whatever else held it meanwhile. Told as the gate's other lines are (a
  `runtime.failed` record under the instance and the same report line):
  `emulator_autostart_memory_short` (warning; `alias` the instance first in line,
  `memory_available_bytes`, `memory_total_bytes`, `memory_reserve_bytes`, and `idle_action`
  `stop_emulator` for an idle wake) once per short episode for the whole host, until a start goes on
  or none is left that waits; then `emulator_autostart_memory_ready` (info; `elapsed_ms` since the
  episode began) when the memory is back, or `emulator_autostart_memory_waited_out` (warning;
  `elapsed_ms` since the memory first held this start) when the wait is over. A read that fails holds
  nothing and is recorded once per failing streak with the read's own code
  (`performance_memory_status_failed`). Never held for physical memory: a person's, an agent's or the
  Lab's control, any Stop, and the ladder's emulator-restart rung, which stops before it starts; nor
  is a rung held behind an automatic start that waits for it.
- **Relief below the start gate (#503 MEM-R, since 0.12.105; [v012-register.md](v012-register.md)
  §1.561).** The gate looks at the commit only when an automatic start's turn has come; after the
  starts another program may grow while an emulator runs nothing (blocked at its entry after a
  failed run, or idle between wakes a few minutes apart). So at every sample of the performance
  monitor (the host's one periodic sample, every 1 to 5 s as the `performance` section sets it; relief
  adds no thread and no timer, and a host started without a performance monitor and without frame
  retention samples nothing and has no relief) the Runtime reads the commit with the gate's own
  read and judges it against the relief line in effect: the lesser of
  `emulator_control.relief_commit_bytes` (default 6 GiB) and
  `emulator_control.start_commit_reserve_bytes`. **Relief needs the gate:** while either key is
  `0` relief is off and reads nothing, since without the gate an emulator relief stopped would be
  started again at once. A relief line closer to the reserve than one emulator's commit lets the
  gate's next start push the headroom below the line, so that another instance's idle emulator is
  then stopped; the defaults leave about ten gibibytes between them. When every sample has been
  below the line for `emulator_control.relief_confirm_ms` (default 30 s; `0`: the first sample
  below it), the Runtime stops one emulator:
  - **which.** Of the instances the idle check plans for, one whose emulator runs, whose idle
    action in effect may stop it (`stop_emulator` that can bring it back, with its startup package
    and its configured emulator start; `auto` where it may take that tier), and on which nothing
    runs and nothing is held: no lease (a run, a client's session, a recorded press, another claim),
    no queued request (a dispatch admitted, a person's control), no keyless work on its admission
    guard (a Lab look, a ladder, a probe), no scheduling pause or blackout (a person's or the Lab's
    hold, a recording, which holds its instance by a pause), no automatic start held, no dispatch
    of the policy in flight, no fence, no idle action, rest or wake of its own under way, and no
    unanswered wake that withholds the stop of its emulator ("What wakes an idle instance" in
    [runtime-config.md](runtime-config.md); since 0.12.195 for relief its hold counts from the wake
    itself, below). Since 0.12.195 an instance asleep whose emulator runs all the same is one of them
    (`auto`'s `close_app` tier closed its application and left the emulator on): the stop done, it
    sleeps on as after `stop_emulator`, its wake no later than the one it owed; given up on its key
    or failed, it sleeps on as before, owing the same wake. First an instance blocked at its entry, the
    longest-blocked first; then the one whose next due time is farthest (none counts as farthest).
    The gap to its next task, which keeps the idle check from stopping it, is what relief
    overrides.
  - **the last resort** (since 0.12.195, the owner's ruling of 12-27). With none of those left to
    stop, one whose idle action keeps its emulator always on (`none`, `return_home` or `close_app`,
    its application open or closed), on every other condition above and in the same order, provided
    its wake could bring it back (a startup package and `start_emulator` on in effect). It always
    waits a further `relief_confirm_ms`, every sample still below the line, whether the others have
    been stopped or are all in use: counted from the end of relief's last stop, or from the first
    confirmed sample that finds one of these alone free to stop; another emulator free by then goes
    first. It is stopped and told in the same way, with
    `relief_cause` `always_on`, and then sleeps as after any `stop_emulator`: its next due task
    starts it again through the start gate, and until then its idle action, which never was the one
    taken, does not wake it, across a restart too (`always_on` in `host.idle_state`).
  - **a wake no run answered** (since 0.12.195). An emulator an idle wake started, with no scheduled
    run admitted on the instance since, is not stopped by relief, of either kind above, before the
    wake's hold has passed: the length the idle check's hold has, counted from the time the wake was
    queued, not from a check or a sample that met it. One `instance_idle_stop_withheld` per such wake
    says that it kept relief from the emulator (`operation` `sample_performance`, `relief_cause` why
    relief would have chosen the instance, `next_eligible_unix_ms` the hold's end).
  - **how.** By the idle action's own stop: the planner takes `stop_emulator` on the instance with
    its wake from the plan (its next due time less `idle.stop_emulator_wake_lead_ms`, at once when
    that has passed), and the action's emulator-control claim is queued; on its key the stop is
    checked again as every idle action is (a pause, a queued request, a shutdown leave the
    instance alone), and held to the policy's runs on the instance, not to the plan's gap. Then,
    still on the key and just before the stop (since the fix round of 0.12.105), the commit is read
    once more with the gate's read: at or above the line in effect, or when that read fails (a
    guard that cannot see stops nothing), the stop is abandoned as an idle action is on its key,
    the instance is again what it was and nothing of relief is told for it; the run of samples starts
    again. The instance then sleeps owing its wake, as after any `stop_emulator`, and its records
    are those of an idle action (`instance_idle_action`, the stop's command records). What it
    asks of the instance before its gap is the idle check's own (one rule for both: free, active
    or rested, no pause, its emulator on, a plan made after its work settled), so a condition added
    there holds for relief too; an instance asleep with its emulator on is asked it as an active one.
  - **the hysteresis.** Whatever starts the instance again is an automatic start: its idle wake's
    configured start, which the start gate holds until the commit is back at the reserve. So an
    emulator is stopped below the relief line and started at or above the reserve. While the
    instance is stopped its idle stop owns it: the emulator watch does not restart it, and neither
    an entry block's held recovery nor an unavailable instance's probe is taken up; once its wake
    is under way, the wake's claim holds its key while the gate holds it, and a ladder admitted then
    waits behind it (a ladder's claim neither preempts nor supersedes an autostart claim). If that
    claim ends without its Start (a status read that fails, a refused renewal, `start_emulator`
    turned off), the key goes to the ladder waiting behind it, whose emulator-restart rung asks the
    gate since 0.12.108 (#503 MEM-3, "Rungs" above): held, it leaves the emulator stopped and hands
    the instance, still woken after `stop_emulator`, back to the idle planner by this same hand-off
    (it owes its wake again), or, on an instance no wake can bring back, is skipped before its Stop.
    The rung's Start then goes on below the reserve only where the hand-off finds the instance no
    longer one its wake can bring back (a person's instruction or a fence since its Stop), and
    `recovery_emulator_start_hand_off_refused` says so.
  - **one at a time.** While the stop is under way, and after it, the run of samples starts again,
    so a second emulator is stopped only if the commit is still below the line for another
    confirm time.
  - **told** (each a `runtime.failed` record, its severity the code's category, and the same
    report line, as the gate's wait is told): `emulator_stopped_commit_short` (warning; under the
    instance, after the stop's own records; `alias`, `commit_available_bytes` the reading taken on
    the stop's key, `commit_limit_bytes`, `commit_relief_bytes` the line then in effect,
    `relief_cause` `entry_blocked`, `idle` or `always_on`) on each stop carried out;
    `emulator_relief_unavailable` (warning; under the system links; the read and the line) once
    per episode when the line was confirmed while emulators of the instances the idle check plans
    for are on and none of them could be stopped (relief goes on looking at every sample and stops
    one once one is free); with none of those emulators on, a confirmed sample tells nothing;
    `emulator_relief_ended` (info; under the system links; `elapsed_ms`, the read and the line)
    once, when a sample at or above the line ends an episode that told either, so an episode that
    told nothing ends without a word. A sample at which the policy is busy (its plans are read
    without waiting) chooses nothing and tells nothing, and the next sample asks again. An episode
    runs from the first sample below the line to the first at or above it. A read that fails does
    nothing and opens no episode (the run of samples below the line starts again after it); the
    gate's `emulator_autostart_commit_unknown` says a failing read.
  - **never stopped:** a run in progress (relief never cuts one, however short the commit), a
    dispatch admitted, a recording, a lease, a person's or the Lab's hold, an emulator no wake could
    start again, the Runtime itself, any other program. **An emulator started by hand is not
    exempt.** A person may stop or start an emulator by hand at any time, and a start by hand is
    not held by the start gate; but relief stops any emulator that runs nothing and that it may
    stop, whoever started it, as the idle plan's own rule also
    stops an emulator a person started once nothing is due on it. To keep one on, a person pauses
    its instance (`PauseScheduling` with the instance's scope; the Lab's `pause <instance>`, which
    a recording's `record start` also takes) or pauses scheduling everywhere (the Lab's `pause`
    with no instance). The player hold (`AcquirePlayerHold`, the Lab's `hold`) is reserved for
    #429 R-7b and this build answers it `not_implemented`, so it keeps nothing on yet.
  - **unchanged:** on a host whose commit never stays below the line for the confirm time, and
    with relief off, every evaluation, decision, start and stop is as before. Relief's memory (the
    run of samples, the episode, the stop under way) is the Runtime's memory only, kept with the
    gate's; a restart begins with none.
- **The Start.** With the turn, after a last check of the above, the claim drives the operator
  start path ("The operator's claim and the fence") on its own key: its `command.received`
  (Runtime origin, written only now, so a claim that ended before leaves no open command), the
  fence on its key, the close, the renewal before the provider step, the provider Start, the
  binding, the ADB baseline, the renewal before the preparation, `command.validated` or
  `command.rejected` + `runtime.failed`, `runtime.instance_bound`, `device.connected` and the
  connection preparation on the key. A passing preparation hands the key to the startup
  package through the gate ("Startup package hook"); a failing one hands it to the ladder it
  admits ("Stuck-recovery ladder"); a failed start ends the key as a failed operator control
  does. emu-watch: a scheduling pause does not withhold the startup package (#411 A71: nor
  after an operator's start since 0.12.25): its claim waits queued behind the pause as a gated
  entry, so the package runs only after the resume (an instance resume's reconnect first). Since
  0.12.26 (W2-B) a restart before that resume does not lose it: `host.idle_state` keeps it and
  the next start schedules it again behind the restored pause ("Startup package hook").
- **Report.** Each outcome is one report line, which `actingd` writes as a daemon line
  (`OUTCOME actingd:` with the developer line, Workflow #378 A6a): `emulator_autostart_queued`
  (`count`) when the claims are enqueued, nothing when no instance names `start_emulator`;
  per claim `emulator_autostart_network_ready` (`alias`, `elapsed_ms`) or
  `emulator_autostart_network_status_unknown` (`alias`, `connectivity_reason`, `os_error`), and
  one of `emulator_autostart_started`, `emulator_autostart_preparation_failed` (the backend
  self-check after the start did not pass), `emulator_autostart_failed` (`caused_by` the
  failure), `emulator_autostart_network_unready`, `emulator_autostart_superseded`,
  `emulator_autostart_skipped` (already running; PAUSE-AUTO, since 0.12.34: with `skip_reason`,
  held by the instance's own pause; PG-1, since 0.12.72: or by the global pause) and
  `emulator_autostart_interrupted` (a drain
  or a shutdown), each with the `alias` (emu-watch retires `emulator_autostart_yielded`: no
  pause makes the claim yield). #503 MEM (since 0.12.102): the start gate's
  `emulator_autostart_commit_short`, `emulator_autostart_commit_ready` and
  `emulator_autostart_commit_unknown` ("Commit headroom and spacing" above) are report lines too,
  beside their records; so are #503 MEM-5's (since 0.12.191) `emulator_autostart_memory_short`,
  `emulator_autostart_memory_ready` and `emulator_autostart_memory_waited_out` ("Physical memory"
  above). EMU-BIND (since 0.12.28): `emulator_autostart_skipped` and
  `emulator_autostart_preparation_failed` with `watch_kind` `recognize` end the emulator watch's
  recognition of a running emulator, which starts nothing ("Emulator watch"). A report line that
  cannot be written never stops the daemon.
  Only a failure the Runtime does not survive (a ledger append) stops the host.

## Emulator watch (emu-watch)

<!-- Slice EMU-W (Alice's ruling 35; #414 option 3; review item 5 of 10-24, in 0.12). -->
The Runtime watches the emulators of its instances and starts a configured one it finds
stopped. `actingd` starts the watch (`RuntimeHost::start_emulator_watch`) right after it enqueued
the configured starts; the watch ends with the host.

- **Polls (R2).** While `emulator_control.watch_enabled` (default `true`), a poll is due every
  `emulator_control.watch_interval_ms` (default 60 000 ms; the first one interval after the
  watch started); the watch reads both keys at every 250 ms tick, so an instruction changes
  them while the Runtime runs. A poll reads the emulator status of every discovery-bound
  instance through the existing read (`MuMuManager info`, bounded; it never starts anything; no
  `api`), under the instance's admission guard. A busy instance with a lease or queued request gets
  one tick for that guard to come free; if still busy it is read at a later poll. The reading replaces the
  instance's `emulator_state` (`on` when the emulator runs with Android and an ADB port, as a
  discovery reads it, `off` otherwise). When it differs from the reading the Runtime held, a
  `runtime.lifecycle_observed` record (phase `device_state_observed`) under the instance carries
  `emulator_watch_state_changed` (info; `alias`, `process_started`, `android_started`,
  `adb_port_present`). Since 0.12.205 a status that contradicts itself (the section above) is first
  settled by ADB, and the reading is what ADB says. A read that fails is `emulator_state_read_failed` (warning; `alias`, the
  read's failure text its foreign cause), once per failing streak; the reading stays. Workflow
  #511 HOSTDESK-HELD (since 0.12.155): a poll reads every instance first and requests the restarts
  and recognitions below only after its last read, each under its conditions as they stand then,
  so the first start it requests does not place the emulator host program while the poll's own
  reads still run the vendor's command line.
- **Restarts (R3).** An instance configured with `start_emulator` (Workflow #429 R-3, since
  0.12.39: on in effect at the poll, the file's value or an instruction's, read at every poll; its
  claim reads it once more on its key, "Holding checks" above) whose read shows no emulator
  process, whose key no claim holds and on which no autostart or emulator control claim waits
  (never two starts for one instance at once), is started again unless a scheduling pause holds
  it, its own ("Pauses (WATCH-P)" below) or, since 0.12.72, the global one ("Pauses (PG-1)"
  above):
  `emulator_autostart_queued` (info; `count` 1, `alias`, `attempts`, `limit_count`), then one
  autostart claim marked `watch`, held as a daemon start's claim ("Configured start at daemon
  start"), except that it does not ask whether the binding is pending (an emulator that stopped
  behind the Runtime's back is still bound): with the turn, just before the Start, it reads the
  emulator status once more and ends as `emulator_autostart_skipped` when the emulator process
  runs, or as `emulator_autostart_failed` (caused by `emulator_state_read_failed`) when the read
  fails. Its Start and the result are recorded as every configured start's (`command.received`,
  `command.validated` or `command.rejected` + `runtime.failed`, the report lines). Within
  `emulator_control.restart_window_ms` (default 30 min) the watch starts one instance at most
  `emulator_control.restart_attempts` times (default 3), whether the Start passed or failed (a
  restart whose claim a pause ended on its key before its Start counts not, PAUSE-AUTO since
  0.12.34); once they are used up, `emulator_watch_restart_exhausted` (warning; `alias`, `attempts`,
  `limit_count`, `retry_after_ms`) is recorded once, and the instance is not started again until
  the oldest of those restarts leaves the window or a person's emulator control of the instance
  (the Lab's `emu start|stop|restart`) clears the count; since 0.12.139 (EMU-HANG H4) only one
  granted its key, so a control refused before it (`lease_queue_expired`, a danger state of where
  the emulator host runs) clears nothing. Nothing else starts it meanwhile: the
  stuck-recovery ladder's direction ① counts no record committed while an autostart claim holds
  the instance's key ("Stuck-recovery ladder", "Triggers"), so the watch's failed Starts never
  admit a ladder whose emulator-restart rung would start the emulator beyond the bound.
- **Recognition (EMU-BIND, since 0.12.28).** An instance, configured with `start_emulator` or
  not, whose read shows its emulator running (Android started and an ADB port reported) while the
  Runtime holds its endpoint pending or bound to another port, is recognized under the same
  conditions as a restart (its key free, no autostart or emulator control claim waiting, not
  held stopped by its idle action), unless its own scheduling pause holds it ("Pauses
  (WATCH-P)" below; before 0.12.32 paused or not) or, since 0.12.72, the global pause ("Pauses
  (PG-1)" above):
  `emulator_autostart_queued` (info; `count` 1, `alias`, `attempts`, `limit_count`,
  `watch_kind` `recognize`), then one autostart claim marked `recognize`. The claim takes no
  network wait and no start turn; inside a blackout of its instance it waits (queued, or holding
  its key) until the blackout's end. On its key it runs the preparation of a self-check (#411
  A48, [runtime-fact-store.md](runtime-fact-store.md), "Emulator status first"): the emulator
  status read, the reported port bound
  with `runtime.instance_bound`, the ADB baseline, `device.connected`, the opens of input and
  capture (CAP-IDX: a port that is not the index's base port is checked when capture opens on
  it). The hold then ends as after a start: once the endpoint is bound, the instance's startup
  package is queued and takes the key through the gate (behind a scheduling pause it waits
  queued as a gated entry), or waits behind the ladder a failed preparation admitted; an
  endpoint still pending queues none. It never sends a launch or a shutdown. Its report line is
  `emulator_autostart_recognized` (info; `alias`, `watch_kind` `recognize`; since 0.12.139,
  EMU-HANG H4, the coordinator's rulings of 12-06: until then `emulator_autostart_skipped`, one
  code with two meanings, which keeps only "not needed any more" and "held") when the self-check
  passed, or
  `emulator_autostart_preparation_failed` (`watch_kind` `recognize`) when it did not, the failing
  step recorded on that instance only (an adb child the ADB wait left unconfirmed fences that
  instance only, #419). The bound is the restarts' (`emulator_control.restart_attempts` within
  `emulator_control.restart_window_ms`), counted apart from them: once used up,
  `emulator_watch_restart_exhausted` with `watch_kind` `recognize`, once, and no recognition
  until the oldest leaves the window or a person's emulator control of the instance granted its
  key clears both counts. A watch claim (R3) or an idle wake's claim whose read just before its Start finds the
  emulator so (running, its endpoint pending or bound to another port) recognizes it the same way
  instead of ending as `emulator_autostart_skipped` without it; one that finds the process
  running without Android or a port still ends skipped, and the next poll recognizes it once it
  runs. `watch_enabled = false` stops recognitions with the polls.
  EMU-BIND fix 1 (since 0.12.28; review M1: a Start that bound the reported port and then
  failed, at its ADB baseline with `emulator_control_adb_not_ready` or at its deadline with a
  read that saw the emulator running, left the instance bound and `on` with its self-check
  facts dropped, and no startup package and no ladder followed): the watch also recognizes an
  instance bound to the reported port that holds no `backend.selfcheck.*` fact at all (dropped,
  not failed), whose key no claim holds or waits for, and that neither its idle action
  (IDLE-1, whatever its action), a scheduling pause of the instance in stage `released` (its
  resume's reconnect recognizes it) nor a #403 fence (its ladder, recheck or person) holds;
  same bound, same claim. On its key, just before the recognition, the claim reads the
  emulator status once more (review L2): when no recognition is needed any more (the instance
  bound to the reported port and prepared meanwhile, or the emulator not running with Android
  and a port) it ends as `emulator_autostart_skipped` with `watch_kind` `recognize` and the
  read's `process_started`, `android_started` and `adb_port_present`, also a
  `device_state_observed` record under the instance, and closes, prepares and queues nothing;
  a failed read ends it as `emulator_autostart_failed`. Every line that ends a recognition
  (`emulator_autostart_failed`, `_interrupted`, `_superseded` too, review L1) carries
  `watch_kind` `recognize`.
- **Pauses (WATCH-P, since 0.12.32; Alice's ruling 112 of 10-30 on the recommendation
  「暂停中的实例，监视只看状态、不重启、不识别绑定，和「玩家持有」一样；恢复时照常检查」; production 10-29
  21:35 and 21:38: the watch restarted an instance twice while it was paused for a person's own
  check).** For the watch, ruling 112 replaces ruling 35's "a scheduling pause holds only
  dispatches". An instance that its own scheduling pause holds, in any stage
  (`draining`, `paused` or `released`, a restored pause included; the player hold of #429 R-7 is
  not a pause but its own state, [player-hold.md](player-hold.md), and R-7b adds it at
  `automatic_start_hold` with `skip_reason` `player_held`, first before the pause; corrected by
  R-7a, register §1.233), is polled and recorded as every instance (R2: the reading,
  `emulator_watch_state_changed`, `emulator_state_read_failed`), but the watch requests no restart
  (R3) and no recognition for it, neither of an endpoint pending or bound to another port nor of
  an instance unprepared on the reported port (EMU-BIND fix 1). Where it would have requested
  one, it records `emulator_autostart_skipped` (info; `alias`, `watch_kind` `restart` or
  `recognize`, `skip_reason` `instance_paused`; a `device_state_observed` record under the
  instance and the same report line) once per pause revision and `watch_kind`, not once per
  poll. A skip requests no claim, counts against neither bound and records no
  `emulator_watch_restart_exhausted`. The resume adds nothing: its reconnect and self-check run
  as before ([scheduling-pause.md](scheduling-pause.md)), and the first poll after the pause is
  gone restarts or recognizes as for any instance, a resume and a new pause starting a new
  revision. Since 0.12.72 the global pause holds both the same way, with `skip_reason`
  `global_paused` ("Pauses (PG-1)" above). Since 0.12.34 a restart or recognition claim the watch
  requested before the pause began asks the pause again on its key and, held, releases the key
  and starts, binds and prepares nothing (`emulator_autostart_skipped`, its `watch_kind`,
  `skip_reason` `instance_paused`, once per revision with the polls' skips; "Pauses
  (PAUSE-AUTO)"), and the request it counted leaves the bound again. The watch asks the same
  question as every automatic start (`automatic_start_hold`). No configuration key: `watch_enabled = false` still
  stops the polls altogether.
- **Observe only (R4).** An instance without `start_emulator` (since 0.12.39: off in effect) is
  read and recorded, never started (EMU-BIND: a running one is recognized). The watch never stops or restarts a running
  emulator, and no record names a device: an emulator instance is its `alias`.
- **Idle stop (IDLE-1).** An instance whose emulator its idle action `stop_emulator` stops, or
  stopped and has not woken yet ([runtime-config.md](runtime-config.md), "The `idle` section"),
  is read and recorded but not started again by the watch: its wake starts it, through the same
  autostart claim (`emulator_autostart_queued` with `idle_action` `stop_emulator`), at its next
  due task minus `idle.stop_emulator_wake_lead_ms`, or at once for an earlier due task. The idle
  stop itself is the emulator-control Stop described above, on an emulator-control claim of the
  instance's key: the fence on the key, the retained session's close, the provider's Stop, the
  endpoint back to pending. #405 IDLE-1P: the hold survives a restart (`host.idle_state`), and the
  configured emulator start at daemon start leaves such an emulator stopped for its wake too.
  #405 O-2 (since 0.12.25, review M-1): a wake's claim that reads the emulator running (a restart
  came after that wake had started it, while its startup package waited behind a pause or an
  install hold) ends as `emulator_autostart_skipped` and still queues the instance's startup
  package once, under the claim's links, as its Start would have handed it the key.
  PAUSE-AUTO (since 0.12.34, Alice's ruling 117 A): while the instance's own scheduling pause
  holds it, in any stage, the wake is not queued: no `instance_idle_action` wake record, no claim,
  no Start; the instance stays kept closed owing its wake (`host.idle_state`), and one
  `emulator_autostart_skipped` (`alias`, `skip_reason` `instance_paused`, `idle_action`
  `stop_emulator`; a `device_state_observed` record under the instance) per pause revision says
  so. A wake's claim requested before the pause began meets it on its key: it releases the key,
  starts nothing and records the same skip, and the instance owes the wake again, kept closed (not
  woken) with its wake at the time it was woken. The first idle check after the resume queues the
  wake as before. A `close_app` wake, which starts no emulator, is unchanged. PG-1 (since 0.12.72):
  the global pause holds the wake the same way, its skip `skip_reason` `global_paused`, and the
  first idle check after the global resume queues it.
  IDLE-2 (since 0.12.54): under `idle.action` `auto` the idle stop is the tier a gap of at least
  `idle.stop_emulator_min_gap_ms` (or no next task) takes, on an instance whose emulator the
  Runtime starts; it is this same Stop, held and woken as above, and `idle_action` names
  `stop_emulator`, never `auto`. `auto`'s other tiers start or stop no emulator: `close_app`,
  and a rest at home (the game's declared return-home package run once on the idle action's
  claim, a host run outside the stuck-recovery ladder whose failure climbs no rung).
  Workflow #429 R-3 (since 0.12.39): the wake's configured start is the instance's
  `start_emulator` in effect at the wake. Off (an instruction turned it off together with the
  action, which `stop_emulator` otherwise needs), the wake records its `instance_idle_action` but
  requests no claim and queues nothing: one `emulator_autostart_skipped` (`skip_reason`
  `start_emulator_off`, `idle_action` `stop_emulator`; a `device_state_observed` record under the
  instance) says so, and the woken instance is active again once it is free, its emulator left as
  it is (a person's start, or the watch's recognition of a running one, brings it back). A
  wake's claim that meets the key off on its key ends the same way ("Holding checks" above).
  #486 ASLEEP-1 (since 0.12.77; register §1.497): while the idle stop holds the emulator stopped
  and nothing else withdrew or holds the instance, the instance is asleep, not unavailable, for the
  scheduler ([scheduling/README.md](scheduling/README.md), "An asleep instance"): its wake comes for
  a task that would be dispatched, at once, or at the release of the gate that holds its next task,
  less the lead. A wake whose claim drove the emulator's Start binds the next idle stop: the idle
  check does not stop that emulator again until a scheduled run has been admitted on the instance
  since the wake, and says so once (`instance_idle_stop_withheld`;
  [runtime-config.md](runtime-config.md), "What wakes an idle instance"); a claim that read the
  emulator running started nothing and binds nothing. Fix round 1: the daemon-start preparation
  prepares no instance whose emulator the restored idle stop holds stopped (it withdraws its
  availability as for every device self-checked instance and opens nothing), so the instance is
  asleep after a start as before it, and its wake's configured start prepares it.

Each of the watch's records is also a report line, which `actingd` writes as a daemon line. Its
keys are the `emulator_control` section's ([runtime-config.md](runtime-config.md)). Its codes
(#420 S4): two of its own, `emulator_watch_state_changed` and `emulator_watch_restart_exhausted`;
the rest are existing codes (`emulator_state_read_failed`, `emulator_autostart_queued`, and
`runtime_monitor_spawn_failed` when its thread cannot be spawned), and its operation is the
location `emulator_watch`. EMU-BIND adds no code and no configuration key: the value
`watch_kind` (vocabulary `emulator_watch_kind`: `restart`, `recognize`) on
`emulator_autostart_queued`, `emulator_autostart_skipped`,
`emulator_autostart_preparation_failed` and `emulator_watch_restart_exhausted` tells a
recognition from a restart; since 0.12.28 also on `emulator_autostart_failed`,
`emulator_autostart_interrupted` and `emulator_autostart_superseded`. WATCH-P (since 0.12.32) adds
no code and no configuration key either: the value `skip_reason` (vocabulary
`emulator_autostart_skip_reason`: `instance_paused`) on `emulator_autostart_skipped` marks a
restart or recognition the watch did not request because the instance's own pause held it.
PAUSE-AUTO (since 0.12.34) adds no code, key or token: the same `skip_reason` marks a start the
daemon start or IDLE-1's wake did not request, or that ended on its key, and `idle_action`
(already on `emulator_autostart_queued`) tells the wake's from the daemon start's. Workflow #429
R-3 (since 0.12.39) adds no code: the token `start_emulator_off` of `skip_reason` marks a claim that
met the instance's `start_emulator` off on its key, and an IDLE-1 wake that found it off, and it
makes the existing key settable. #480 PG-1 (since 0.12.72) adds the token `global_paused` of
`skip_reason` (info), which marks a start the global pause held, and, on the pause's side, one code:
`scheduling_pause_kept_at_shutdown` (error), the answer of an instance pause whose hand-back a
shutdown interrupted while it waited for an automatic start alone, or (fix round 3) found nothing
in the way any more on an instance outside the multi-Nemu gate, whose session it would still have
closed; it keeps the pause ([scheduling-pause.md](scheduling-pause.md), "Instance pause: three
stages"). #480 PG-2c (since 0.12.73) makes that code informing (a person's pause kept at a
shutdown, whatever is in the way, answers Completed with it as the cause) and adds
`scheduling_pause_standing` (info): a person's pause that answered before its instance was quiet,
the automatic start among what is in the way (`automatic_start`) when its claim holds the key, its
Start or bind past its last question included ([scheduling-pause.md](scheduling-pause.md), "Two
modes", "An automatic start past its last question"; fix round 2 withdrew the commit mark). Since 0.12.200
the token `emulator_name_mismatch` of `skip_reason` marks a start another emulator under the instance's
number held, once per hold and start: every automatic start asks it after the two pauses and before a
person's wait, a wake owed stays owed, and the watch, which reads such an instance on, requests none.

## Client and CLI

`RuntimeClient::control_emulator_instance(instance_alias, action)` sends the operation with an
explicit receipt wait (`emulator_control_response_timeout(action)`) and returns the
`EmulatorInstanceControlled` result verbatim:

- Stop: 260 s. The phase allows 5 s for the process inventory, 20 s for the name and confirmation,
  60 s control, 120 s readiness, the last poll and process listing (10 s each), and 20 s for a
  failure's status and confirmation. Each request adds one 5 s queue wait and 10 s IO margin.
- Start: 405 s. The phase allows 30 s for host placement and withdrawal, up to two launches each
  with its own 20 s identity check and 60 s dispatch, 120 s readiness, a 20 s last poll and
  confirmation, 30 s ADB baseline and 30 s connection preparation, plus the shared 15 s.
- Restart: 1315 s. Both phases, one queue and IO allowance, and up to two old-VM waits of
  300 s plus 20 s each for a final read and confirmation. Before a forced end, allow another
  20 s for a positive identity check and 5 s for the end itself. A timeout never resubmits.

```
actinglab status <alias>
actinglab emu start   <alias> [--wait <duration>]
actinglab emu stop    <alias> [--wait <duration>]
actinglab emu restart <alias> [--wait <duration>]
```

(The Lab's core rows; until Workflow #434 LAB-7 `actingctl emulator status|start|stop|restart`.)

`status` is the existing `Status` read filtered to the alias (that instance's
`RuntimeInstanceStatus`, or `instance_unknown`); `start` / `stop` / `restart` print the result
JSON above with its `outcome` (`instance_emulator_controlled`, Workflow #378 A5). All four
require `--instance`.
`RuntimeInstanceStatus` also carries `resource_package { path, kind }` when the instance declares a
default resource package (`contracts/actingd-check-config.md`), and omits the key otherwise.

Workflow #390 九处-1 (board #390 comment 6095942731, item 1; corrected wave-18 ruling 4):
`RuntimeInstanceStatus` always carries `emulator_state`, whether the instance's emulator runs as
the Runtime last read it: `{"state": "on" | "off", "observed_at_unix_ms"}` or
`{"state": "unknown"}`. The host keeps the reading in memory with the registered instance (no
record, no fact, no poll) and replaces it only where the Runtime already reads the emulator:

- the start's discovery: a discovery-bound instance bound to its reported port is `on`, one bound
  pending is `off`, both at the time the start registered the discovery's result;
- every (re)binding of a discovery-bound instance after a confirmed start (`on`) or stop (`off`),
  a restart's two phases and the ladder's rung 3 included, and the state read after a failed
  control: stopped is `off`, running is `on` (whether or not its port changed), and no settled
  observation after the vendor command ran (effect `indeterminate`) is `unknown`;
- an answered on-demand `DiscoverInstances`: each discovery-bound instance its answer lists is
  `on` or `off` as reported, one it no longer lists is `unknown`. Since 0.12.205 one the tool denies
  although its start finished is `on` when it has the instance's name and ADB answered when that was last
  settled ("A status that contradicts itself"); `running` in the answer's list stays the tool's word.

An instance that is not discovery-bound (an explicit HOST:PORT or serial entry, a handset, a
fixture) is never read and stays `unknown`; nothing defaults to `off`. The Lab's `status` (each instance row,
on the command line and through MCP) shows it. `emulator_state` is the
emulator's running state only, never its health: the capture and input health is each overview
row's `backend_selfcheck`, read from the self-check facts `backend.selfcheck.<entry>.*` of the
instance's last recorded opens (#411 A7, register §1.98 A7-1).

## Instance discovery query

`RuntimeOperation::DiscoverInstances` (`{"operation": "discover_instances"}`, no fields) re-runs
the provider's instance discovery on demand (`ExecutionBackendProvider::discover_instances`, the
same `MuMuManager` resolution as startup, see `provider-startup.md`). It spawns the vendor tool,
so its origin gate was the emulator control one until Workflow #434 LAB-6S1b deleted it (only
`(User, Ui)` or `(Cli, Cli)`, otherwise `invalid_emulator_control_origin`, retired); since then
every client envelope may ask, the Lab's `discover` included. No lease, admission guard, fence or device session is
involved, and nothing is bound, rebound or registered.

`RuntimeResult::InstancesDiscovered`:

```json
{
  "kind": "instances_discovered",
  "discovery": {
    "provider_version": "<MuMuManager version>",
    "source": {
      "ledger_committed_head": 42,
      "sampled_started_at_unix_ms": 1790000000000,
      "sampled_completed_at_unix_ms": 1790000000800
    },
    "instances": [
      {
        "instance_index": 0,
        "instance_name": "<name>",
        "adb_host": "127.0.0.1",
        "adb_port": 16384,
        "running": true,
        "bound_alias": "<alias>",
        "android_version": "12"
      }
    ]
  }
}
```

Instances are ordered by index without duplicates; each name is 1-256 bytes (the startup
binding's `MAX_DISCOVERED_INSTANCE_NAME_BYTES`). `adb_host`, `adb_port`, `bound_alias` and
`android_version` are omitted when absent. `bound_alias` is the registered instance whose
discovery binding carries this index, else the explicit HOST:PORT instance configured with this
ADB port. No `MuMuManager` path, install root or resolution source is on the wire. An
answered request appends no ledger record (Workflow #383 AO-4q): `source` is the state source
of `runtime-state-observation.md` (the ledger's committed head and the sampling interval; the
two store revisions are absent until AO-3), and the receipt is `completed` without a terminal,
like `Status`.

A refusal appends `command.rejected` (the receipt terminal, diagnostic
`backend_operation_failed` or `runtime_diagnostic`, effect `not_performed`) plus one
`runtime.failed` (stage `runtime_lifecycle_operation_cleanup`) whose outcome keeps the
provider's device error as the `raw_text` of a `foreign_other_error` link (ledger revision 3,
Workflow #378 A3); the primary detail `{category, stage, backend: execution_backend_provider,
operation: discover_instances}` is a controlled template of typed tokens. Host operation
`discover_instances`:

| Provider refusal | Host code | Projection | Receipt |
| --- | --- | --- | --- |
| `instance_discovery_unavailable`, stage `instance_discovery_unsupported` (no discovery surface) | `instance_discovery_unavailable` | `invalid_request` | `denied` |
| `instance_discovery_unavailable`, any other stage (no install, tool spawn, exit, timeout, decode, JSON) | `instance_discovery_unavailable` | `backend_operation_failed` | `failed` |
| `mumu_manager_version_unsupported` | `mumu_manager_version_unsupported` | `backend_operation_failed` | `failed` |
| An answer the contract refuses (duplicate index, empty or over-long name) | `instance_discovery_unavailable` | `backend_operation_failed` | `failed` |

`RuntimeClient::discover_instances()` (and `RuntimeProjectClient::discover_instances()`) waits
25 s for the receipt: two vendor commands (`version`, `info -v all`) of at most 10 s each, plus
the IO margin.

The Lab's `discover` (no instance) prints the
`RuntimeInstanceDiscovery` above as one JSON line with its `outcome` (`instances_discovered`,
`count`) and exits 0; a refusal prints `{"outcome": …}` and the developer line
`<LEVEL> actinglab: <code> …` on stderr, and exits non-zero (Workflow #378 A5).

## Offline instance discovery (`actingd discover`, Workflow #453 S10, since 0.12.59)

The same listing while no Runtime runs: before a root exists (an installer runs the release's own
actingd), on a fresh root, or with the Runtime stopped. It is the Runtime's discovery without the
Runtime, so it lives beside the query above: the same vendor reads, the same instance shape, the
same refusal codes. Board #453, slice S10 and its fixes 1 and 2; register §1.346. The online query
and the core row `discover` are unchanged.

```
actingcommand-actingd discover [--config <file> [--install-root <root>]] [--mumu-root <dir>]
```

- **Arguments.** Each option at most once, with a non-empty value; `--install-root` only with
  `--config`; `--mumu-root` an absolute folder. Anything else is `invalid_arguments` (the
  contract's shared code), before anything is read.
- **Read only.** No state root, no owner lock, no ledger, no socket; nothing is written and no
  lock is held. Of the configuration file it reads only `mumu_root`
  and the entries' binding keys (`instance_index`, `instance_name`), each by
  the rule a start applies to it: the file is loaded as check-config loads it (its refusals at
  stage `config_load`), then `mumu_root_invalid`, `device_config_invalid` and
  `instance_binding_key_invalid` at stage `config_assemble`. Nothing else of the file is
  assembled, so no other file is opened (a handset's private binding file in the state root
  included). `--install-root` is checked by check-config's rule
  (`check_config_install_root_invalid`); nothing the command reads depends on it.
- **A configuration check-config would refuse** still gets its listing: the command reads only
  the members it needs and judges no other, so a file whose other members a start refuses (a
  device group's rules or an undeclared shared device, say) is answered, and its `bound_alias` is
  then only a hint of what a start would bind.
- **The installation**, as check-config reports it (`mumu_root` in
  [actingd-check-config.md](actingd-check-config.md)), with `--mumu-root` first: `--mumu-root`,
  else the file's `mumu_root`, else the resolver's own rungs (a running emulator process, the
  uninstall registry, the vendor folders).
- **What it runs.** The vendor tool `MuMuManager.exe` of the installation, `version` and then
  `info -v all`, each once and each within `MUMU_MANAGER_COMMAND_TIMEOUT` (10 s), as the start's
  discovery runs them (`crates/device/src/mumu_manager.rs`, `discover_mumu_installation`); a run
  past its bound is that tool's process stopped, never an emulator. Only when no folder is named
  (no `--mumu-root`, no `mumu_root`) the resolver also lists the running
  processes once, with `powershell.exe -NoProfile -ExecutionPolicy Bypass -Command <the
  Win32_Process listing>` (`crates/device/src/discovery.rs`), within
  `MUMU_MANAGER_PROCESS_LIST_TIMEOUT` (10 s), as a Stop's process check lists: the listing is the
  third read of `MumuManagerReads`, `BoundedMumuManagerReads` here, and at its bound only the
  PowerShell process it started is ended and the discovery is refused (below). Since 0.12.102
  (Workflow #503 NOISE-B, register §1.553) check-config, a start, an on-demand discovery and the
  debug bridge's and the capture's resolvers, which listed without a bound of their own, list the
  same way within 60 s (`SYSTEM_PROCESS_LISTING_TIMEOUT`, the watchdog's and the installer's
  bound of the same query): at the bound only the PowerShell process the listing started is
  ended, the listing fails as a device failure each caller already handles, and no console
  window opens. Before it starts anything, actingd makes its own
  stdout and stderr not inheritable, as the daemon does at its start (WD-MT; a failure is the
  warning `host_stdio_inheritance_failed` as a developer line on stderr, and the discovery goes
  on), so no descendant of the vendor tool or of PowerShell holds open the pipe a caller reads the
  report from. Nothing else: no other subcommand of the vendor tool (no `control`, no `launch`, no
  `api`), no adb, no emulator started, stopped or changed.
- **The answer**, one line, schema `actingcommand.actingd.discover.v1`:
  `{schema_version, outcome, report}`, the outcome `actingd_discover_completed` (exit 0; the
  prefix `actingd_`, which only actingd owns, since `discover_` is other components', fix 2) and
  `report` `{mumu_root: {path, source}, provider_version, instances}`. `path` is the installation
  folder as check-config reports it: a folder `--mumu-root` or the file's `mumu_root` names, as written;
  one the resolver found, canonical. `source` is `person` (`--mumu-root`,
  the word of the vocabulary `mumu_root_source` for a folder a person gave), `config` (the file's
  `mumu_root`), `running_process`, `registry_uninstall` or `vendor_enumeration`.
  `instances` has the shape of `RuntimeInstanceDiscovery`'s above (`instance_index`,
  `instance_name`, `adb_host`, `adb_port`, `running`, `bound_alias`, `android_version`; ordered by
  index, absent members omitted) and is held to the same rule; no tool path is in it.
- **`bound_alias`** is the alias of the file's entry that a start would bind to the instance by
  discovery (an entry that is neither a fixture nor a handset): its `instance_index` is the
  instance's index, or its `instance_name` is the instance's name and no other listed instance
  carries that name (a start refuses such an entry as ambiguous). Of several such entries, the
  one with the smallest `instance_id`, as the Runtime's answer above takes it (its registry in
  instance id order) and as a device group's key is its members' smallest instance id. Only a
  configuration a start refuses has several: two entries outside one device group on one instance
  are `undeclared_shared_device`, and every group of several is `several_members_unsupported`
  until the slice "order within one device" ([device-group.md](device-group.md)). Without
  `--config` no instance has one. An entry given as an explicit host and port is matched by the
  online discovery (by its port) and never by this one: it carries no binding key, and no Runtime
  is asked which port it holds.
- **Refusals** (exit 1, the report line with the outcome only, the developer line on stderr):
  `mumu_manager_version_unsupported` when the version is below the Runtime's floor or cannot be
  read; `instance_discovery_unavailable` for any other failure of the discovery (no installation,
  a process listing or a tool that did not run, exited non-zero or ran past its bound, a tool that
  printed no JSON of the documented shape, and a list the contract refuses). A process listing
  past its bound is a discovery that could not be made: `instance_discovery_unavailable`, caused
  by `provider_native_failed` with the listing's text as its link and no `mumu_root`. Each has the
  device failure as its `caused_by` link, as provider startup records it
  (`config::device_failure_outcome`): the resolution reason with its context, else
  `provider_native_failed` with `device_category`, with `mumu_root` the folder named when one was,
  and the device's text as a `foreign_other_error` link; a list the contract refuses has the
  contract's refusal instead (`invalid_instance_discovery`, or the alias rule's code for an
  entry's alias the rule refuses). A report that cannot be encoded is `serialization_failed`.
- **Beside a running Runtime** it is a second reader of the same vendor tool; its behaviour under
  two `info` calls at once has not been verified.

**The rescue row `emulators`** (module `rescue`, offline, writes nothing). It runs the live build's
`<root>\runtime\actingcommand-actingd.exe discover --config <the root's selected configuration>
--install-root <root>` within 60 s (`programs::DISCOVER_TIMEOUT_MS`: the child's own three bounds
of 10 s, the process listing and the two vendor reads, and as much again as a margin; a bound of
those bounds, not a key). At the bound the child is ended, reaped and no longer read: it is read
only, so ending it loses nothing, and a child left running would be taken for the root's Runtime
by an installer's plan (`runtime_running`) and by the watchdog, one more with every retry. It is
the one child of the module that is ended at its bound; every other keeps the stall rule. A
completed discovery is `install_command_done` (operation `install_emulators`, actingd's outcome
its `related` link) with actingd's `report` as the answer's `report`. Anything else is
`install_command_refused` with `install_refusal` `emulator_discovery_failed` and, as its
`caused_by` link, actingd's outcome, or the child's failure when it printed no discover report (a
build before this subcommand refuses the words as a start would: `foreign_other_error` with its
exit code and stderr); a child ended at the bound has `timeout_ms` the bound (60000) and no cause
link. A configuration the module cannot read is its usual `config_unreadable` or
`install_section_invalid`. The row is `actinglab emulators` on the command line, an operation of
`actinglab serve --stdio`, and a tool of the Lab's MCP server, as every rescue row the module
serves.

## Where the emulator host runs (Workflow #511 HOSTDESK-1 and HOSTDESK-2, since 0.12.114; HOSTDESK-3, since 0.12.115; HOSTDESK-4, since 0.12.116)

A read of where the emulator host program (the vendor's program that starts the emulators) runs:
one bounded read of the desktops of the Runtime's own window station, within 2 s, made for a
`Status` answer on a connection that is not the console's, for a decision to start an emulator
and, FGBG-1, once at the end of each poll of the emulator watch (no thread of its own). It only
reads: it starts, stops, ends and replaces nothing and creates, opens for writing or switches no
desktop (the placement below is apart). A read (`placement`) gives:

- `host`, by `kind`: `not_running` (no process of the host program runs), `on_desktop {desktop}`
  (every top-level window of the host program is on that desktop) or `unreadable {cause,
  desktop?, os_error?}` (the read could not tell). `cause` is `window_station_unreadable`,
  `window_station_not_interactive` (the Runtime's window station is not `WinSta0`),
  `processes_unlisted`, `desktops_unlisted`, `desktop_unopenable` (with `desktop`),
  `process_identity_changed` (a process whose window counts ended, or its id names another
  process by its creation time, since the snapshot), `host_without_window`,
  `host_on_several_desktops` or `read_bound_exceeded`; `os_error` the system's error number.
- `emulators`: one side `{desktop, instance_indices, unnumbered}` per desktop that holds an
  emulator's window, one desktop too, its emulators' vendor instance numbers and how many give
  none; empty when the read failed before the windows (`host` then says why).
- `service_duplicated`: a service the emulators share runs twice.
- `runtime_desktop`: the desktop the Runtime itself runs on; absent when it cannot be named.

**Status.** `Status` carries `emulator_host {observed_at_unix_ms, placement, next_start,
background_desktop, mismatch?}` (`runtime-client` 18): the read made for the answer, the setting
`emulator_host.next_start` and `emulator_host.background_desktop` in effect
([runtime-config.md](runtime-config.md), "The `emulator_host` section"), and why the read differs
from the setting's desktop (`foreground` is the default desktop `Default`): `host_on_other_desktop`
(the host program runs on another desktop), else `emulators_on_other_desktop` (an emulator's window
is on another desktop); absent while nothing differs and while `host` is `unreadable`. The answer
records and holds nothing. The member is absent where the provider has no emulator host to read
(no instance bound by the vendor's discovery, or not Windows), and on a connection bound to no
channel. The Lab's `status` (the `emulator_host` block) and its MCP `ac_status` show it.

**The kept read and the console (FGBG-1, `runtime-client` [18, 25]).** The Runtime keeps its
latest read in memory with when it ended: the read a poll of the emulator watch made (one per
poll, after the poll's own reads and the requests they called for, so the watch's
`emulator_control.watch_interval_ms` is its pace and nothing is read while `watch_enabled` is off)
or the read a `Status` answer on any other connection made for itself; a read that finds no
emulator host leaves nothing kept, and a start decision's reads keep nothing. A connection bound
to `ui`, or one that came `via` the UI, is not read for: its `Status` carries the kept read
(`observed_at_unix_ms` the kept read's) with the setting in effect now, and nothing until a read
was kept. A console of `runtime-client` 17 or lower refuses any status that carries
`emulator_host`, so this release raises `min` to 18. A reader of 18 to 24 decodes only revision
18's words and members, every level of the member refusing what it does not know: **no enum or
structure of revision 18's shape (`host`'s `kind`, `cause`, `mismatch`, `next_start`,
`placement`, a side) gains a word or a member until `min` has risen past the revision that adds
it**; what a later slice needs to add goes into `pending_move`, which only a request that asks
receives.

**What a move waits for (FGBG-1, `runtime-client` 25).** A `Status` that asks it (the request
member `with_pending_move`, on any channel, the console's included) gets `emulator_host` with
`pending_move {to, running, unmanaged, phase}`, computed from the read the answer carries (the
console's from the kept read, no read made for it), while that read finds the host program on
another desktop than the setting's (`mismatch` `host_on_other_desktop`). A `Status` without the
member gets no `pending_move` on any connection, whatever the read finds: revision 18's shape
alone. Asked, it is absent while the setting is met, while the host program does not run (its
next start places it) or only its emulators are elsewhere, and while `host` is `unreadable`. A
client asks it only of a Runtime whose manifest declares `runtime-client` 25 or later: the Lab's
`status` (and its MCP `ac_status`) reads the program root's Runtime manifest first, and asks
nothing of a Runtime that declares less or whose manifest it cannot read. It shows and does nothing:
no dispatch, start, stop or placement reads it. `to` is `next_start` in effect; `unmanaged` counts
the emulator windows the read found that are no application's (an instance number no
application's discovery binding names, or none); `phase` is `waiting` (the vocabulary grows with
the slice that moves the host program). `running` holds one `{alias, held_by}` per application
bound by its vendor's discovery whose instance number a side of the read lists, by alias;
`held_by` is the first of these that applies, read now:

| `held_by` | Read from |
|---|---|
| `person` | the application's own pause in `stand` (a pause a start held, which has no mode, too), the global pause, or a person's wait of it or of another member of its device |
| `tool` | the application's own pause in `quiet_or_lift` (a deployment's, a placement's, a configuration change's, an instance change's or a recording's hold) |
| `operator` | a claim that holds the key, or waits for it, until its holder lets go: an emulator control, a safe reset or application command, a Lab operation, a client's lease |
| `not_autostarted` | `instance.<instance id>.start_emulator` off in effect |
| `run` | any other claim that holds or waits for the key, each ending by itself: a dispatch, a ladder and its continuation, a startup package, an automatic emulator start, the daemon start's preparation, a direct run, a self-check, a backend switch, a resume's reconnect, a session's close |
| `none` | none of these: the Runtime could stop the emulator itself |

A #403 fence is no word of its own (with nothing else, `none`).

**Two danger states hold and refuse a start, nothing else does (HOSTDESK-2).** A new emulator
lands on the host program's desktop while it runs, and on the Runtime's own while it does not
(the vendor's command line brings the host program up there). Emulators on two desktops do not
come up together. So a decision to start an emulator reads, and:

- *split*: the emulators' windows are on two desktops or more, or a service runs twice. A service
  running twice alone (a hand-over shows it for a moment) counts only when a second read,
  `emulator_host.duplicate_confirm_ms` later on the Runtime clock, finds it again.
- *misplaced*: every running emulator's window is on one desktop and the new one would land on
  another.

An automatic start (the daemon start's configured start, the emulator watch's restart, an idle
wake, the recovery ladder's emulator-restart rung) is held just before the start gate while a
danger state lasts, reading again every 5 s, and goes on by itself once it is gone:
`emulator_autostart_host_split` or `emulator_autostart_host_misplaced` once per episode and change
of state, `emulator_autostart_host_clear` when it ends (the rung's skip or sleep names the state as
its cause). A person's, an agent's or the Lab's start or restart is refused before its claim and
before anything is driven, `emulator_control_host_split` or `emulator_control_host_misplaced`
naming each running emulator's desktop and number (`emulators`) and the desktop it would land on.
A stop never reads and is never held. **A read that cannot tell holds and refuses nothing**: it is
told once per change, `emulator_host_unreadable`. **A setting not met holds and refuses nothing**:
it is a preference, which the status shows and the placement below meets when it may.

**The placement (Workflow #511 HOSTDESK-3, since 0.12.115).** A start decision that nothing held
or refused places the host program on the setting's desktop before the vendor's command line runs:
a person's, an agent's or the Lab's start or restart before its claim, an automatic start once its
start gate opened, the ladder's rung once its gate passed (a recognition starts nothing and places
nothing). It reads again and acts only on strong evidence: no emulator process, no virtual machine
of one and no run of the vendor's command line by the process table (not only by the windows), no
service twice, and a read that could tell.

- The host program does not run and the setting's desktop is not the Runtime's own: the Runtime
  starts it there, without arguments (as the vendor's shortcut does), in its own directory, with
  the user's default environment, outside the Runtime's job, creating the desktop when it does not
  exist and keeping it open while the Runtime runs; then waits until a read sees it alone there.
- The host program runs on another desktop: replaced back to back. It is ended only while its
  process id still names the process the read found (its creation time), waited for, and started
  at once on the setting's desktop with its own arguments; then the helper processes that are its
  own children (by their parent, created after it) are ended, and no other process. Not while its
  updater runs (`emulator_host_updater_running`).
- HOSTDESK-4 (since 0.12.116): when the setting's desktop is the default one (`foreground`), the
  Runtime starts nothing. A host program running on another desktop is only ended, then its own
  helpers, while the Runtime's own desktop is the default one (`emulator_host_replaced` without
  `pid`): the vendor's command line, run next for the start, brings the host program up there. So a
  host program the Runtime starts only ever runs on a desktop other than the default one, and
  setting `foreground` again is a way back that always works.
- Anything else is left as it is. With nothing to do nothing is recorded: the host program is
  already there; it does not run and the setting's desktop is the Runtime's own (where the
  vendor's command line brings it up) or the default one (where the Runtime starts none); it runs
  elsewhere, the setting's desktop is the default one and the Runtime's own is another, so that
  ending it would not bring it up there; or the Runtime's own desktop, which a start and an end
  need, could not be named. Workflow #511 HOSTDESK-HELD (since 0.12.155): a start, a replacement
  or an end that was due but that the process table held is recorded as
  `emulator_host_placement_held`, its `placement_hold` the first of `emulator_running` (an
  emulator's process or window), `service_twice`, `host_ambiguous` (more than one host program, or
  its creation time unread), `changed_meanwhile` (the processes changed under the placement: the
  read and the listing disagree on whether the host program runs, or a fresh listing just before
  the end or the start finds an emulator, a busy process or, before a start, a host program) and
  `busy_process`, with the host program's desktop (`host_desktop`, absent while it does not run)
  and the image names listed (`running_images`, at most 32).
- HOSTDESK-HELD: when nothing but a busy process (a virtual machine of an emulator on its way out,
  or a run of the vendor's command line) holds a due placement, no updater runs and an attempt may
  be made, the placement waits for it: it reads and lists again every 250 ms. When a third of
  `emulator_host.placement_wait_ms` since it began has passed first, it is held by
  `busy_process`. A table found quiet before that is acted on as above once the listing one tick
  later is quiet as well, within the whole `emulator_host.placement_wait_ms` from the beginning,
  so the end, the start and the new host program showing keep the rest of the bound. An emulator's
  process or window holds it at once, with no wait. While an updater runs or within the spacing a
  busy process holds nothing: the placement does not wait and is `emulator_host_updater_running`
  or `emulator_host_placement_spaced`, as without it.

**Plain paths, and the rule of the withdrawal (Workflow #511 HOSTDESK-4, since 0.12.116).**
On 12-02 the first replacement left a host program that the vendor's command line could not drive
(every `control ... launch` exited `-502` until it was ended); the Runtime had started it by a
verbatim path (`\\?\`), the vendor's command line starts it by a plain one. Discovery finds the
vendor's command line by a canonical path, which is verbatim on Windows, and runs it by that path as
before; the host program's executable is taken from that installation by its plain path (`\\?\X:\`
as `X:\`, `\\?\UNC\server\share\` as `\\server\share\`), so its executable, its command line and
its working directory carry no verbatim prefix. An installation whose root has no plain form (a
volume named by its GUID) is not placed. A replaced host program's own arguments are found after
its program in either writing, in quotes or not, a plain path with blanks too.

No read-only query of the vendor's command line tells whether a host program takes its commands:
while the host program of 12-02 refused every launch, discovery's `info -v all` kept answering. Nor
does a memory of the placements, which a restart of the Runtime loses and a later start decision
could clear before any launch checked it. So **one rule, nothing remembered**: a host program that
runs on a desktop other than the default one is the Runtime's to manage, whoever started it; one on
the default desktop, where a person may be looking at its window, is never withdrawn.

The rule is asked when the vendor's command line refuses a Start's launch (a non-zero exit,
whatever its code, or an `{"errcode","errmsg"}` envelope with exit 0; not a launch that did not
run, one that passed its 60 s bound, or one it took and whose readiness wait then failed), whichever
instance's, before or after a restart of the Runtime. It reads again and ends something only when
all of this holds: the host program runs, on one desktop it could tell, and that desktop is not the
default one; no emulator process, virtual machine, run of the vendor's command line or updater runs
and no service runs twice (the placement's strong evidence); and exactly one host program runs.
Then it ends that host program only while its process id still names the process of the read's
creation time (one that has exited by then counts as ended), waited for at most 1 s; once so ended,
the helper processes that are its own children (by their parent, created after it), of the listing
before its end and of a second one after it, each only while its id names the process listed and
waited for at most 1 s; nothing else. When its id names another process by then, nothing is ended.
What it did is recorded as `emulator_host_placement_failed` with `placement_failure`
`not_taking_commands`: `desktop` where the host program ran, `pid` the host program, `exit_code`
the refused launch's, `remaining_count` what could not be ended, and `os_error` when the system did
not let the host program end (then nothing was ended). Only when it was ended is the launch
dispatched once more, once, in the same start, after a new positive name check on its key renewed
to cover both the check and the Start's bound, so that the
vendor's command line brings the host program up its own way; that launch's answer is the Start's,
its time (`elapsed_ms`) the whole Start's, the first launch and the withdrawal included, and a
second refusal fails it as any refused launch (`emulator_control_failed`), with no third. When
nothing was ended nothing more is dispatched and the start fails as before. The withdrawal is an
attempt, so the next placement is `emulator_host.placement_spacing_ms` later at the earliest; the
rule itself is held by no spacing and counts nothing. A second launch only ever follows a
withdrawal; the recovery ladder's time limits count one launch.

**It holds the start no longer than `emulator_host.placement_wait_ms`** (HOSTDESK-HELD; before,
it never held it), beside a wait for its turn: placements and withdrawals run one at a time, so a
start may first wait behind another start's placement or a withdrawal. Whatever it did, the start
goes on as before. What it did is one record under the instance (an automatic start's also its
report line): `emulator_host_started`, `emulator_host_replaced`, `emulator_host_placement_failed`
(the step in `placement_failure`), `emulator_host_breakaway_refused` (the Runtime's job lets no
child leave it: nothing is started inside it), `emulator_host_updater_running`,
`emulator_host_placement_spaced` or `emulator_host_placement_held` (HOSTDESK-HELD; once per word
within `emulator_host.placement_spacing_ms`, host-wide: a placement held by another word, one that
placed the host program or one with nothing to do tells again from then on). Two attempts are at
least `emulator_host.placement_spacing_ms` apart on the Runtime clock, by time and never by count; a
held placement is no attempt. One placement, the wait for a busy process (a third of it at most),
the exit of the replaced host program and the new one showing included, is bounded by
`emulator_host.placement_wait_ms`. Placements and withdrawals run one at a time; no thread or timer
places.

**Not supported.** Whether the emulators on a desktop other than the default one keep running and
showing frames is not guaranteed after the session is locked and unlocked, after the display has
slept, or after a remote desktop took the session over. HOSTDESK-4: an installation reached through
a junction, a `subst` drive or a mapped drive is found by its resolved path, so the Runtime starts
the host program by that path, not the one the vendor's own tools write.

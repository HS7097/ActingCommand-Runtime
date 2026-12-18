# Application lifecycle: task effect, foreground gate, startup package

Runtime slice #316-B3. Three things, all free of game knowledge:

1. a task package can (re)start or stop *the application the instance is assigned* as one
   operation effect, without naming a package or a coordinate;
2. no pointer input reaches a physical instance unless the package Android reports in the
   foreground is that assigned application (`application.foreground`, an instance program
   fact);
3. an instance may declare a startup package that the host runs by itself, as an ordinary
   contained task, after a successful emulator `start` / `restart`.

The pointer is always the instance configuration's `application_id`: one instance runs one
application, assigned by a person or an agent, and packages never carry a package name. ADB is
the baseline for all three (`am force-stop`, `monkey ... LAUNCHER`, `dumpsys activity
activities`; Workflow #515 T3: on an Android handset `am force-stop --user`, `am start --user` of
the launcher activity and the resumed activity's Android user too,
[device-binding.md](device-binding.md), "The application commands of an Android handset"): a Nemu
paired session, when one is open, neither starts applications nor
answers the foreground question, and `device.connected` stays the only health anchor. A
paired session does not need the application running (#402 HS-5a, since 0.12.40;
[device-binding.md](device-binding.md), "Backends"): while the application's package has no
display it captures the main display (the desktop, as an adb session does), and the frames
after the application starts come from the package's display, the session unchanged. The
arrival wait goes on across that change (#402 HS-5d, since 0.12.40): an observation whose frames
do not keep one geometry (`recognition_sample_geometry_changed`: a target consensus's frames on
both sides of the change) ends as a frame that did not confirm the step, in a page graph's step
confirmation and in a step plan's wait after an input or an application effect, and the wait
takes its next observation in the same window, after the same pause; a window it spends ends
the wait with the wait's own code, as before. A phone's frames turn instead of moving display
(Workflow #479 IOS-ENTRY, since 0.12.119; the coordinator's ruling of 12-02): behind a landscape
application its screen is its home screen, upright, and an application a `launch` or a `restart`
has just started turns it a moment later. So the arrival wait after a `launch` or a `restart`
(a page graph's step confirmation of such a step, a step plan's wait after it), and only it, takes
a frame the frame gate refuses as turned upright (`display_map_unresolved`,
`orientation_mismatch`, `display_map_build`) as HS-5d's: a frame that did not confirm the step,
the next observation in the same window after the same pause, a spent window ending the wait
with its own code and limit (`page_confirmation_failed`,
`contained_task_linear_application_unconfirmed`), the gate's code neither the code nor a cause.
After an input, at the entry and in every other wait such a frame still ends the run
([display-adapter.md](display-adapter.md) section 8, "The frame gate").

(MAPP, not built yet; Workflow #437, [device-group.md](device-group.md).) Several instances may
declare one device as a device group. Each is still one application, and everything above and
below holds for each member with its own `application_id`; the foreground gate compares a
member's input with that member's application. In a group of several, before a member's run and
before every start of a member's application, the Runtime makes the switch: it stops the
application of the member in front (or of every other member when the front is no member's) and
runs the member's startup package to its home ("The switch before a run" there). So at most one
member's application is alive on a device. A group of one is today's instance, byte for byte, but
the switch before a run of an iOS handset alone and (since 0.12.146) of an instance alone that
declares a startup package ("The startup package hook" below).

Before the application write, Host holds the instance's existing admission mutex
and prepares its retained Session through the original resource-close owner. A
current ResourceClose step closes independent capture/input backends in their
original order; every worker/check reference is released and that step finishes
before Host admits the separate Business application step. The Session and its
generation remain registered. Paired Nemu keeps its original owner and invalidates
the display in the application command as before. Pending/committed input frames
are cleared, and capture cannot reopen backends between preparation and the write.

The existing lifecycle ResourceQuiescence fact records the prepared backend count;
the owner remains InUse while its Session is retained. A failed preparation skips
the application, keeps its original failure/secondary causes and, for an uncertain
close, retains Unconfirmed and the fatal owner boundary. A consumed backend with a
failed close remains a cached failure owned by that Session; terminal Close returns
it without repeating the native attempt. Business and LocalOnly authority cannot
substitute for ResourceClose. Unprepared independent backends are refused without
taking them away from their close owner. No RPC or event schema is added.

## The `application` effect (task.json 0.6)

An operation carries exactly one effect: the existing `click` object, or

```json
{
  "id": "relaunch",
  "from": "any",
  "to": "<game>/home",
  "application": { "action": "restart" }
}
```

- `action` is `launch`, `restart` or `stop` (`ApplicationLifecycleAction`, snake_case). No
  other key is accepted inside `application`; `click` and `application` on one operation, or
  neither, is a declaration error.
  Null is not an effect: two absent/null effects are rejected at the source declaration
  entrance with the original structured path/reason, before parsing or packaging.
- Execution resolves the instance's `application_id` and drives the existing
  `ApplicationLifecycle` path (`control_application`: adb `force-stop` for `stop`, `monkey`
  launch for `launch`, both for `restart`; on an Android handset under its Android user, Workflow
  #515 T3) under the run's lease, with the task and run ids on
  every event. The step records no `task.effect_intent` (there is no input to sample); its
  chain is `task.step_started` -> `application.intent` -> `application.completed` ->
  `task.effect_completed`, then the ordinary post-step observation and `task.step_finished`.
  An `application.failed` ends the step and the task with no `task.effect_completed`. No
  guard is evaluated and no foreground gate runs for this step:
  the effect is what brings the assigned application to the foreground.
- A task-owned application failure keeps its original TaskFailureEvidence and lease until
  the Task owner closes its resources, commits the real terminal fact and releases the
  lease. This applies to ordinary, scheduled/startup and entry-recovery execution. The
  independent ApplicationLifecycle request retains its own failure cleanup/release path.
  Ledger failures and unconfirmed resource closure retain their fatal boundary.
- Success is the target page, exactly as for a click: the recognition pack must report the
  operation's `to` page before the step timeout (`step_timeout`, the same default and bound as
  every other step). An application that does not reach the page fails the task with the
  ordinary step-timeout outcome; the effect itself failing (adb error) fails the step with the
  `application_backend_operation_failed` chain the `ApplicationLifecycle` request already
  uses. When that failure is fatal and its resources were confirmed, the instance is fenced
  (#411 A46; `contracts/emulator-control.md`, "Resource fence") and the step, the command or
  the ladder rung fails with `instance_resources_fenced` caused by it, nonfatal: the Runtime
  and the other instances go on.
- An instance without an assigned application cannot run the effect:
  `application_effect_requires_assigned_application` (`invalid_request`, denied) before any
  device write. Registered device instances always carry one (`application_identity_missing`
  is a configuration error), so this refuses fixture-simulated runs and providers without an
  application surface.
  Capability is checked before any operation in an application-bearing task; the Task
  failure code and Runtime `invalid_request` / `denied` receipt agree. Entry recovery uses
  the same assigned capability and application core as its owning run.
- Lab (`actinglab package build` / `validate`), `pack-containment` and the execution kernel
  accept the effect in the same declaration slot; the `resource_declaration_invalid` /
  `unknown_field` path treats `application` as a known operation field.

The minimal "application start" package is therefore one entry (`any`), one step
(`application.restart`) and one target page (the home page the recognition pack declares).
It is also the second rung of the recovery ladder (#316-B4, out of this slice): return-home
package -> this package -> `emulator restart` -> this package again.

For the first `from:any` application effect, a real initial frame with verified geometry,
provenance, lease and remaining deadline may have no recognized page. Its recognition fact
remains unmatched and the step's source is `<unrecognized>`; the run state does not invent
a current page. The same run state machine dispatches that initial application operation,
then requires the declared target recognition through its existing postcondition path.
Known pages and already recognized terminal pages keep their original selection/termination
rules. Coordinate inputs still require a recognized page. No desktop recognition template
is required solely to start the assigned application.

**In a run the host starts itself** (Workflow #390 EXEC-3, forced compromise E-02; R24): in the
run of a startup package and in the run of a recovery ladder rung, a page-graph package whose
`entry_page` is `"any"` and whose first operation is a `from: "any"` application effect is an
application entry, as a `linear_steps` one is. The run begins with that effect, before any
capture: `task.step_started` from `<unrecognized>`, the `application.*` chain, then the effect's
arrival wait, which takes the run's first frame (so the host's first-capture rule applies to
it: a failure of the instance's capture there fails only the run, after the one ADB baseline
probe, #411 A7). A page the screen already shows, the terminal page included, does not skip
the effect, so a recovery or startup package restarts the application whatever the screen
shows; the run's pages and operations take over from the frame the effect arrived on. Such a
rung needs neither capture nor input before the effect. Every other run of the package (a client or scheduled run,
an entry recovery or prerequisite layer) keeps the rule above.

In `linear_steps` packages ([Linear steps](linear-steps.md), Workflow #336 R24/R25) any
operation may carry this effect instead of a click. Only the first may be `from: "any"`, with
`entry_page` `"any"`, and that application entry captures and recognizes nothing before its
effect. The step records `task.step_started`, `application.intent`, then
`application.completed` followed by `task.effect_completed`; an `application.failed` ends the
step and the task with no `task.effect_completed` (no guard, no foreground gate, no
`task.effect_intent`). Its arrival is the next step's recognition, and it is never retried.
The capability check above runs for linear packages too, before any capture. A `stop` may be
followed only by a `launch` or `restart`, and the main interface must follow the last
`launch` or `restart` of the package: a page whose canonical anchor is `home`, or
`step_<digits>_home` exactly (the page Lab records for `--page home`). Only `linear_steps`
packages accept the second form; page-graph packages keep the literal `home`.

## The foreground gate

Before any pointer input (`tap`, `long_tap`, `swipe`, `single_touch_drag_with_vertical_brake_v1`,
`single_touch_drag_with_pause_and_brake_v1`) reaches a physical instance, the host reads the
foreground package through ADB and compares it with the instance's `application_id`. The check
sits in the single input choke point (`HostShared::input`, after the input-frame resolution and
before the input is prepared), so one check covers the adb and the Nemu touch backends alike, for
client `Input` requests and for every step of a contained task. Since Workflow #463 KB-1
(0.12.69, `v012-register.md` §1.447) a `key` input passes the same gate as a tap: a package's key
step and the Lab's `key` alike. So an agent cannot leave another application with the back key:
a `key back` while another package is in front is refused `application_not_foreground` (or
`application_foreground_unknown`), nothing sent. `text` and `reset` inputs and fixture instances
are not gated.

- Query: `adb -s <serial> shell "{ dumpsys activity activities; echo ac_dumpsys_rc=$?; } | grep -e topResumedActivity= -e ResumedActivity: -e ac_dumpsys_rc="`
  (filtered on the device; a missing or non-integer `ac_dumpsys_rc=` status and a non-zero
  one are ADB failures), package of the first
  `ActivityRecord{... u<user> <package>/<activity> ...}` behind `topResumedActivity=`, then
  `mResumedActivity:` / `ResumedActivity:`. The provider goes through the same bound-endpoint
  guard as `control_application` and opens no session. Only a failed query re-checks the
  transport (get-state, one connect when allowed, get-state); the query runs once more only
  when that connect brought adbd back to `device`.
- Match: the input proceeds, and the instance program fact `application.foreground` =
  `string(<package>)` is recorded ledger first (`runtime.fact_recorded`) whenever the observed
  value differs from the stored one (`contracts/runtime-fact-store.md`, "Producers").
- Mismatch: `application_not_foreground` (`invalid_request`, receipt state `denied`):
  `command.rejected` for the input's own action (diagnostic `runtime_diagnostic`, effect
  `not_performed`, the receipt terminal) plus one `runtime.failed` (stage
  `runtime_lifecycle_operation_cleanup`) whose outcome names the alias, the observed package and
  the assigned one as the `raw_text` of a `foreign_other_error` link. The fact
  is still recorded, so the ledger shows which application took the foreground. Inside a
  contained task the refusal travels the ordinary refused-input path of the run.
- No resumed activity reported (a transition, an empty display):
  `application_foreground_unknown`, same shape, nothing recorded.
- ADB failure (the query, or the transport re-check it triggers): the ADB baseline is lost. The host
  invalidates `device.connected`, `application.foreground` and `task.page` with reason
  `adb_unreachable` (`runtime.fact_invalidated`, absent keys ignored) and refuses with
  `application_foreground_unknown`, even while a Nemu session still delivers frames. The next
  successful gate re-records `application.foreground`; `device.connected` is written again by
  the next emulator control action, `task.page` by the next matched contained-task recognition.
  When the ADB command's child or pipe cleanup is unconfirmed, the three facts are invalidated
  the same way first, then the instance is fenced (Workflow #387 D1c-G;
  `contracts/emulator-control.md`, "Resource fence"): the input is refused as above and fails
  with `instance_resources_fenced`. Only where no fence may take it (no registered owner, a
  ledger failure, a shutdown) does the host poison under the unconfirmed device-resource rule
  (`application_foreground_unknown`, `runtime_halted`), with no `command.rejected` written.
- A contained task's capture on an instance (#316-P4; #411 A7, Alice 2026-10-19): a failure
  with one of the instance's capture codes (`capture_backend_open_failed`,
  `paired_backend_open_failed`, `capture_backend_operation_failed`, `capture_frame_invalid`)
  whose temporary resources are confirmed released fails only that run: nonfatal
  (`capture_failed`; `task.failed` not severe, its severity the code's category; lease
  released); a failed open leaves the instance's capture self-check `failed`; the Runtime and
  the other instances go on; a scheduled run's failure starts the recovery ladder by the
  configuration (item `task_capture_backend`). On a physical instance's first capture one ADB
  baseline probe (task deadline) runs first. When it fails too, the host invalidates
  `device.connected`, `application.foreground` and `task.page` with `adb_unreachable`. When its
  adb child cannot be confirmed gone, the instance is fenced (#403). Any other capture failure
  keeps its fatality: resources released unconfirmed that no registered instance owns, or a
  code that is not the instance's (the execution or capture-geometry kernel closed or
  poisoned).

Rule (ADB baseline, Alice 09-19): whatever other connection is open, the ADB endpoint must
stay bound and answering; Nemu never replaces ADB as instance identity (the port, #322) or as
the health anchor. The per-input query is that health probe while inputs flow; no separate
periodic ADB probe is added by this slice. A handset's baseline (Workflow #398 RD-1b,
[device-binding.md](device-binding.md)) is its USB transport, addressed by its bound serial:
no path runs `adb connect` against it, the ADB baseline probe included.

**The read of what is in front** (Workflow #515 FOCUS-READ, `runtime-client` 31): the request
`ForegroundView` (the Lab's `foreground`) answers, through the same endpoint, the resumed activity
the gate reads and the window that holds the focus of each display that names one, `dumpsys window
displays` filtered on the device as the gate's query is (the `mCurrentFocus` line of each block
whose header is `Display: mDisplayId=<n>`: an application's `<package>/<activity>` with its user, a
system window's word as written, or `null`): every display whose focus line it reports, at least
one, none picked; an answer that names no display's focus is a failed read. The resumed activity
and the focus are two queries, one after the other, not one moment. It is a read only: it records
nothing, writes and invalidates no fact and changes nothing the gate compares; a query that fails
ends that request alone (`application_foreground_unknown`, operation `read_foreground_view`), but
an adb child or pipe it leaves unconfirmed fences the instance as the gate's query does
(`instance_resources_fenced`); an iOS handset is refused as every operation it has no backend for.

**A named tap** (Workflow #515 NAMED-TAP, `runtime-client` 31): a client `Input`'s plain `tap` may
name the Android package of the window it is for (`named_application_id`; the Lab's `tap
--named-application-id`), such as a system dialog over the game; any other action that names one
is refused by the request's validation (`invalid_input_named_action`). Such a tap passes, in order,
each step stopping it with nothing sent (`command.rejected` and `runtime.failed` as every refused
input, receipt `denied`, the lease kept):

- (a) the instance is an Android handset, else `application_named_tap_not_android_handset` at the
  input's admission, before anything of the device is read (an emulator, an iOS handset);
- (b) `named_tap.allowed_application_ids` lists the package ([runtime-config.md](runtime-config.md),
  "The `named_tap` section"; default `[]`), else `application_named_tap_not_allowed` before the
  foreground is read;
- (c) the resumed activity, read and recorded (`application.foreground`) as for every input, is the
  instance's own application (its package and user, as above) or the named package (an activity's
  dialog; its package alone), else `application_not_foreground`;
- (d) the window holding the focus of the handset's default display (display 0), read as
  `ForegroundView` reads it, is an application's window of the named package, else
  `application_not_foreground` (another package, a system window, no focus, or no block of that
  display); a focus read that fails is `application_foreground_unknown`, as a failed read of the
  gate's own query is (nothing invalidated; an adb child left unconfirmed fences the instance as
  above). Every refusal of (c) and (d) names `expected=` the named package in its detail. For now
  the window's Android user is recorded, not compared: the input's intent names the package and that
  user (`named_application`, `ledger` 18), until samples of a clone's dialog settle which user it runs
  under.

No touch binds the named package (Workflow #515 FREE-TOUCH: an ACIPB handset's touch binds
nothing, [device-binding.md](device-binding.md), "The ACIPB backends"): the gate above is the whole
check, whatever the touch.

**The window focus of an Android handset** (Workflow #515 FREE-TOUCH, 0.12.175): every other input
the gate checks on an Android handset, whatever its touch (a tap that names no package, a long tap,
a swipe, a drag, a key; a store step's tap too), has, once its resumed activity passed, the window
holding the focus of the default display read as (d) reads it, and it must be an application's
window of the package the input expects (the instance's application, or a store step's store),
compared by its package alone. Another package's window, a system window, no focus (read once: the
gate's read of the resumed activity has no read again to follow) and no block of that display are
`application_not_foreground`, a focus read that fails `application_foreground_unknown`, as for (d);
the detail names the display, the focus read and `expected=` the package; nothing is sent and the
lease is kept. An emulator, an iOS handset and a fixture read no focus: their inputs pass the gate
byte for byte as before.

## The handset start gate (Workflow #398 RD-5b)

Before the first step of every package run on a bound handset (a direct run, a routine run, a
recovery ladder's package, a startup package; model-398 v1.1 §7.2), the host reads the handset's
device state through the closed command sets of the device layer (Workflow #398 RD-5a): only
read-only reads and the two screen-check actions below. An emulator instance gets no
device-state command. In order:

1. Thermal and battery: at or above `device_state.thermal_hold_at` (a held handset until below
   `device_state.thermal_resume_below`) the run does not start, `device_thermal_hold`; on no power
   source below `device_state.battery_min_percent`, `device_battery_low`. A held handset is not
   woken.
2. The screen check, under one step of the run's lease (`begin_destructive_step` issues its
   Business witness): a dark screen gets exactly one `input keyevent KEYCODE_WAKEUP` and
   `device_state.wake_settle_ms`, then must read awake (`device_screen_woken`), else
   `device_wake_failed`; a keyguard without a credential gets one `wm dismiss-keyguard` under
   `device_state.keyguard_insecure = dismiss`, else `device_keyguard_dismiss_failed`; a keyguard
   with a credential, or one without under `wait`, is `device_locked`: nothing is sent and a
   person unlocks the handset.
3. Under `device_state.in_use_gate`, the foreground (the foreground gate's query): another
   application than the instance's `application_id` and the home activity's package is
   `device_in_use`. No resumed activity counts as no other application. For a store update
   package's own run (STORE-FG-2, "Store foreground allowance" below), its declared
   `store_application_id` is no other application either; every other run is unchanged.
4. `settings get system screen_off_timeout`, for the keepalive below; a failed read records
   `device_state_unreadable` and the run starts without the keepalive.

Workflow #515 NO-WAKE: steps 2 and 4 are as written under `device_state.screen_asleep = wake`.
Under `wait`, the default, a screen that is not awake gets nothing in step 2: the run does not
start (`device_asleep`, warning, `planned_stop`), the handset holds (`device_state:asleep`) and the
next sample that reads its screen awake lifts the hold; step 4 is not done. The keepalive below
then sends nothing to the handset: before each input it reads the latest reading the Runtime keeps
of the screen (the start gate's, or a later sample's power read, at most
`device_state.fact_ttl_ms` old; none or an older one counts as awake), and one that found the
screen not awake ends the run `device_asleep` before the input.

A read that fails or answers an unknown shape is `device_state_unreadable`. A refusal ends the
run before its first step with its own code (not fatal), and no input reaches the device;
`device_locked`, `device_thermal_hold`, `device_battery_low` and `device_in_use` also hold the
handset ([instance-fact-store.md](instance-fact-store.md), `device_state:<hold>`), as
`device_asleep` does (Workflow #515 NO-WAKE, of the same class). The four are
warnings of the ladder class `planned_stop` (`device_locked` since 0.12.62, Workflow #469 D4a):
the run stops on purpose, so the errors view's run-recovery grouping counts their records as no
failure of the run ([global-ledger-query.md](global-ledger-query.md)); a ladder rung whose run
the gate holds is skipped `device_not_ready` ([emulator-control.md](emulator-control.md)).

**Keepalive.** Inside a run, an input that comes later than the screen-off timeout less
`device_state.keepalive_margin_ms` after the last interaction (the start gate, then each input)
is preceded by the same screen check; a check that does not end ready ends the run with its code,
before the input.

The gate changes no setting of the handset, never presses the power key and never enters a
credential.

## Store foreground allowance (STORE-FG-2, since 0.12.29)

Alice's ruling of 2026-10-29 10:1x: a client update from outside the game comes only from the
official app store, as a pack of its own (design `rd-1029/design-store-fg.md`; the package's
member is [resource-declarations.md](resource-declarations.md), "Store update packages"). A
store update package declares, in `control.json`, `store_update.store_application_id` (the
store's Android package id) and its store steps (`store_operations`, each a guarded tap with its
listing proof). The operator allows stores in the configuration,
`store_foreground.allowed_application_ids` ([runtime-config.md](runtime-config.md), "The
`store_foreground` section"; default `[]`, not settable while the Runtime runs). The Runtime
compares package ids for equality only and names no store.

- **Run start.** The package's own run (a direct or scheduled run of the package; never a layer,
  a recovery entry or a declared operation's run) is checked before the handset start
  gate and before any capture or input: a store the list does not name ends the run
  `application_store_not_allowed` (`declaration_error`, `invalid_request`, receipt state
  `denied`; values `alias`, `application_id` the declared store; operation
  `admit_store_foreground`), recorded as the run's failure. The kernel asks the same at its
  run start (`ContainedTaskRuntime::admit_store_foreground`).
- **The store tap.** A declared store step's tap reaches the foreground gate as a store input
  (`ContainedTaskRuntime::store_input`). For a plain `Tap` the gate first checks the list again
  (`application_store_not_allowed`, operation `require_foreground_application`, the same
  `command.rejected` and `runtime.failed` as any refused input, before the foreground is read),
  then expects **exactly** `store_application_id` in front: the game in front (a store that
  closed), another package (a sign-in activity, a browser) or no resumed activity refuse the tap
  as above (`application_not_foreground`, whose detail names `foreground=` the observed package
  and `expected=` the store; `application_foreground_unknown`). A match records
  `application.foreground` = the store when it changed. Any other action of a store step expects
  the assigned application.
- **Every other input is unchanged.** The package's other steps (the game's own update dialog),
  every input of every other package, of a layer, of a Lab operation (the store step's included)
  and of a client `Input` expect the assigned application, as above.
- **The handset start gate** does not count the declared store in front as another application
  for that run (above, item 3).
- **Never a layer or a startup package.** A store update package as a prerequisite, return-home,
  navigation, interrupt or `then.run` package is refused with `reason=store_update` (the kernel's
  prerequisite incompatibility); as a startup package it is refused
  `startup_package_admission_failed` with `reason=store_update`; a ladder rung's restart entry
  runs the restart alone.
- **The way back** is the package's own `application` `launch` or `restart`, ungated as always;
  the first ordinary tap after it records `application.foreground` = the assigned application
  again. The Runtime adds no relaunch of its own when a store run fails (Alice's question 97,
  option A): a scheduled run's failure takes the recovery ladder, a direct run's runner relaunches
  the game (`ac_app restart`).
- Nothing persists: the allowance holds for the store taps of that one run only (no fact, no
  flag, no instance state).

## The startup package hook

Instance configuration (`actingd`, `contracts/actingd-check-config.md`):

```json
{
  "alias": "mumu.c",
  "instance_id": "...",
  "application_id": "<assigned package>",
  "instance_index": 1,
  "startup_package": { "package": "packages/neutral-startup.zip" }
}
```

Same semantics as the Lab's `run start <instance> <locator>`: the locator (relative paths
resolve against the configuration file's directory; the assembled path must be absolute)
names the package, a directory or a `.zip` or `.json` file read as its path chooses
(`contracts/package-reference.md`); the response deadline is the contract maximum. Workflow
#336 PKG-S4 (option 丙): the declaration is `{package}` only, and one that still names
`expected_sha256` fails `config_decode_failed`. Nothing is opened or hashed at assembly or startup: `check-config` echoes
the declaration per instance and counts them as `instances_startup_package_count`; host
startup binds each alias to a registered physical instance
(`startup_package_instance_unknown`, `startup_package_requires_physical_instance` are fatal;
a fixture instance is refused at assembly with `instance_config_invalid`).

Behaviour (`contracts/emulator-control.md`, "Startup package hook"): only a successful
`start` / `restart` schedules the package, and success includes the ADB baseline answering
(the host waits up to 30 s for adbd after the vendor reports `running`;
`emulator_control_adb_not_ready` otherwise); the control request appends one
`runtime.lifecycle_observed` (phase `startup_package_scheduled`, the locator in the audit
path, a fresh causation id), hands the instance's key to the package's claim as it releases
the key, through the scheduling gate (Workflow #369 H-4, S6b; under a scheduling pause the
claim waits until the resume), and returns `startup_package: scheduled`; the instance's worker
then runs the package on the claim's key as an ordinary contained task under that causation
id, with self-minted request and correlation ids, the claim's holder and synthesized
connection, origin `(Agent, Adapter)`, hash admission, no lease of its own and the full
`task.*` chain. A configured package is always invoked; no configuration, `stop`, a failed action, or an
instance found already running at daemon startup pull nothing.

The host also runs it by itself in three more places, each named where it is built: the idle
action's wake ([runtime-config.md](runtime-config.md), "The `idle` section"), the switch
before a run of a member of a device group of several or of an iOS handset
([device-group.md](device-group.md), "The switch before a run", "An iOS handset alone"), and
(SWITCH-LONE, since 0.12.146; the coordinator's ruling of 12-08) the switch before a run of any
instance alone on its device that declares a startup package: before each run the policy
dispatches (a fact refresh's included; a person's direct run takes none) the host reads the
application in front once, and when it is not the instance's own it records the package read as
`application.foreground`, runs the startup package on the run's key (renewed first to the startup
run's own lease time when less is left) and the run goes on after it
([device-group.md](device-group.md), "An instance alone that declares a startup package"). Seen
with 0.12.144: the owner used the emulator by hand and left the application in the background,
and every scheduled run after that was refused by the foreground gate with nothing to bring the
application back.

The package runs only after ADB is ready: the worker probes the ADB baseline once more
before admission, and a failed probe is `startup_package_adb_not_ready`
(`backend_operation_failed`), recorded before the run; the claim's key is then released. A
probe whose own ADB child or pipe cleanup is unconfirmed fences the instance instead and the
run fails with `instance_resources_fenced` before it starts (Workflow #387 D1c-G;
`contracts/emulator-control.md`, "Resource fence"). Typed admission codes:
`startup_package_missing` (a locator that does not exist, the loader's
`content_directory_missing`), `startup_package_admission_failed` (every other admission
refusal, with the loader's code as the related failure). Workflow #336 PKG-S1: every locator
is read by its path and no digest is compared. Both are `package_invalid`; all three are recorded
before the run as `runtime.failed` (category `startup_package`, stage
`runtime_lifecycle_operation_cleanup`) under the instance and the causation id. Failures after
admission are the ordinary contained task failures (`task.failed`, lease
release, `runtime.failed` on the cleanup path).

#503 UPD-START (since 0.12.122): a successful run of the instance's startup package, however it
started (an emulator start or restart, a direct run of the package, the switch before a run, a
ladder rung), records the instance's `health.application.update_required` false before its
terminal when it is true, as a store update package's own run does
([instance-fact-store.md](instance-fact-store.md), "Application update facts"). The run's
package is the startup package when its path and the configured one resolve to one location; a
copy elsewhere is not.

(MAPP, not built yet; [device-group.md](device-group.md).) Every member of a device group of
several declares a startup package (`device_group_config_invalid`, `startup_package_missing`,
proposed). Each of its runs goes through the switch first: after an emulator start, after a player
hold, on the ladder's application restart rung, and before the member's own runs. In a switch, the
startup run's end hands the key back to the run it serves, not to another claim. A startup run
that fails in a switch fails the run it serves with `application_switch_failed` (proposed), and as
always starts no ladder; the member then waits out its switch cooldown before it competes for the
device again.

## Expected ledger sequence (one `emulator restart` with a startup package)

A restart is a Stop phase and then a Start phase under the restart's links (Workflow #381 B,
`emulator-control.md` "Restart"); the sequence below changed with it, its records did not.

```
client.cli_command / command.received          emulator.instance.restart
command.received                                emulator.instance.stop (the Stop phase)
runtime.lifecycle_observed ...                  (resource close of a retained session, if any)
command.validated (performed)                  emulator.instance.stop
runtime.fact_recorded / runtime.fact_invalidated  device.connected = false, then device_closed
command.received                                emulator.instance.start (the Start phase)
command.validated (performed)                  emulator.instance.start, receipt terminal
runtime.instance_bound                          adb_host + adb_port
runtime.fact_recorded                           device.connected = true
runtime.lifecycle_observed                      startup_package_scheduled, causation C
lease.requested / scheduler.queued              the startup claim (high, no deadline), causation C
scheduler.admitted / lease.granted              granted as the control lets the instance go
--- the instance's worker, every event below carries causation C ---
command.received / command.validated            runtime.task_run (scheduler / runtime)
task.requested / task.started ... task.step_started
application.intent / application.completed      application.restart
task.effect_completed ... task.step_finished
runtime.fact_recorded                           application.foreground = <assigned package>
                                                (first gated pointer input, if the package has one)
task.completed | task.failed
lease.released                                  under the run's links; ends the claim's hold
```

## Typed codes

`application_not_foreground`, `application_foreground_unknown` (`invalid_request`, denied;
an unconfirmed ADB cleanup fences the instance, `instance_resources_fenced`, and is
`runtime_halted` only where no fence may take it);
`application_effect_requires_assigned_application` (`invalid_request`, denied);
`startup_package_missing`, `startup_package_admission_failed` (`package_invalid`, denied);
`emulator_control_adb_not_ready`, `startup_package_adb_not_ready`
(`backend_operation_failed`, failed); startup-time fatal: `startup_package_instance_unknown`,
`startup_package_requires_physical_instance`, `invalid_startup_package`; `actingd` assembly:
`startup_package_path_invalid`, `startup_package_invalid`.
Fact invalidation reason: `adb_unreachable`. A contained task's capture failure of the
instance keeps the kernel's `capture_backend_open_failed`, `paired_backend_open_failed`,
`capture_backend_operation_failed` or `capture_frame_invalid` (`capture_failed`, nonfatal, on
any capture of the run; #411 A7); no code is added.
A failed or denied receipt carries its host code on top of its `outcome`, with its operation as
the `operation` value (receipt v2, Workflow #378 A4; `contracts/client-interactions.md`).

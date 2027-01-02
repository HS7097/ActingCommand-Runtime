# Device binding: device kind, private binding file, fingerprint

Workflow #398 R1 (model-398 v1.1 §3, §9, §10, §11), slice RD-1b. An instance drives either an
emulator or a handset, a real phone on USB. A handset is identified by its adb serial, and the
serial lives in one file only: the private binding file of the state root. The Runtime reads that
file, records the device by a fingerprint and shows it to people as a label; no configuration,
record, log, export or archive holds the serial.

## Device kind

An instance entry of the actingd configuration takes an optional member `device`:

```json
{"alias": "neutral.phone", "instance_id": "instance_<32 hex>", "application_id": "neutral.application",
 "touch_backend": "adb_shell_input", "capture_backend": "adb",
 "device": {"kind": "handset", "transport": "usb"}}
```

- `kind` is `emulator` or `handset`. An entry without `device` is an emulator: everything an
  emulator entry did before stays as it was (HOST:PORT or discovery binding, the port as the
  instance's identity, emulator control).
- `transport` is a handset's member only: `usb`, the one transport of R1, and also what an absent
  `transport` means. `tcp` (wireless) is reserved and refused, and an emulator names no
  transport.
- A handset names no `serial`, `host`, `port` or `connect` (its target is the bound serial, and
  USB has no `adb connect`), no discovery key (`instance_index`, `instance_name`) and no
  `nemu_app_index`.
- A handset selects only the backends a handset has: input `adb_shell_input`, `maatouch`,
  `minitouch` or `acipb`; capture `adb`, `scrcpy` or `acipb`. Nemu IPC does not exist on a phone,
  and DroidCast is a third-party component no handset may select. `scrcpy` is an explicit choice
  only; an emulator may select it too since 0.12.170 (#402 SCRCPY-EMU, `actingd-config` 52),
  beside a touch backend other than `nemu_ipc` (Nemu touch pairs only with Nemu capture).
- Workflow #515 ACIPB-WIRE (`actingd-config` revision 55): `acipb` (touch and capture) is an
  Android handset's alone, an explicit choice only, with no pairing rule between the two; an
  emulator that names it for either is `backend_kind_unsupported` ("The ACIPB backends", below).
- A handset's alias is at most 248 bytes, so its label `handset:<alias>` fits the 256 bytes of a
  `name` value (coordinator ruling 2026-10-13).
- A fixture entry names no `device` (`fixture_device_fields_forbidden`).

- Workflow #479 F-2 (since 0.12.74, `actingd-config` revision 34): `system` is a handset's member
  only, `android` (also what an absent `system` means) or `ios` ("An iOS handset", below); an iOS
  handset names no touch or capture backend and no member only a device reached through adb has
  (`adb_path`, `command_timeout_ms`, a touch tool's member).
- Workflow #515 T3 (`actingd-config` revision 54): `android_user_id` and `launch_component` are an
  Android handset's members only ("The application commands of an Android handset", below); an
  emulator and an iOS handset name neither.

A declaration that breaks one of these rules is refused at stage `assemble`, by check-config and
by a start alike, with `device_config_invalid` and the value `device_config_problem`
(`kind_unknown`, `transport_unsupported`, `endpoint_with_handset`, `serial_in_config`,
`discovery_key_with_handset`, `backend_kind_unsupported`, `alias_too_long`; since 0.12.74
`system_unsupported`, `adb_member_with_ios`; since Workflow #515 T3 `android_handset_member`).
check-config prints `{alias, device_config_problem}` as `error.detail`.

## The application commands of an Android handset (Workflow #515 T3)

One package may be installed on one phone under several Android users (the owner's `0`, a clone's,
for example `999`); each installation is an application of its own. An Android handset's entry
names which with two optional members: `android_user_id` (an integer, the user the package is
installed for; absent, `0`) and `launch_component` (`<package>/<activity>`, the package the entry's
`application_id`, every character of both a letter, a digit, `.` or `_`; any other form is
`instance_config_invalid`, a `$` too, since the phone's shell would expand it, so a nested class
such as `.Outer$Inner` cannot be named). Neither is a key of the key table
or a manifest row; both are read once at assembly.

- **Launch.** The launcher activity is `launch_component` when the entry names one; otherwise one
  read-only `cmd package resolve-activity --brief --user <user> -a android.intent.action.MAIN -c
  android.intent.category.LAUNCHER <package>`, whose last line must be `<package>/<activity>` of the
  package in the same form (`No activity found`, a chooser, another package's activity or an
  activity with a `$`: the launch fails with
  `application_backend_operation_failed`, device stage `adb_launch_activity_resolve`, and nothing is
  started). Then one `am start --user <user> -a android.intent.action.MAIN -c
  android.intent.category.LAUNCHER -f 0x10200000 -n <component>`: the launcher's own intent (action,
  category, `FLAG_ACTIVITY_NEW_TASK` and `FLAG_ACTIVITY_RESET_TASK_IF_NEEDED`), so an application
  already running is brought to the front with its task and not started again. `am start` reports
  some failures with exit status 0, so an `Error:` line on its output fails the launch too (device
  stage `adb_launch_activity_start`); the `Warning:` of a task brought to the front is a success.
- **Stop.** `am force-stop --user <user> <package>`: the package under that user only (without
  `--user` Android stops it under every user).
- **Foreground.** The user of the resumed activity (the `u<user>` of its record) is read with its
  package, and the instance's application is in front only when both are its own: the same package
  under another user is not, for an external step's check and the switch before a run alike.
- **An emulator** keeps its commands byte for byte (`monkey -p <package> -c
  android.intent.category.LAUNCHER 1`, `am force-stop <package>`) and compares the package alone.
- **Not carried by the user.** The device-state check's "another application in front" (`in_use`,
  [runtime-config.md](runtime-config.md), "The `device_state` section") compares packages only, so the
  instance's own package under a user no instance has counts as no other application there; an
  external runner is handed the adb and the
  device's address only, and starts what it starts by its own means; the input bridge's touch names
  neither a package nor a user (Workflow #515 FREE-TOUCH: nothing binds), and since 0.12.185 no
  input of an Android handset is compared with either.

The manifest reports the kind of an instance that names `device` as the parameter
`instance.<instance id>.device_kind` (section `instance`, not settable, read at assembly); an
instance without `device` has no such row, and no row ever holds a serial.

## Backends

#402 HS-1 ([v012-register.md](v012-register.md) §1.267; since 0.12.39). The manifest reports every
device instance's backends as `instance.<instance id>.touch_backend` and
`instance.<instance id>.capture_backend` (section `instance`, by the device layer's own names,
settable since #402 HS-2: a change switches the device, [runtime-config.md](runtime-config.md),
"Switching an instance's backends"); a fixture has neither. Which backends each kind has is the
rule above (an emulator: every touch backend and every capture backend but `acipb`, `scrcpy` since
0.12.170; a handset: no `nemu_ipc`, no `droidcast_raw`), and Nemu touch works only beside Nemu
capture. actingd applies it
to the file (`device_config_invalid` with `backend_kind_unsupported`;
`nemu_input_requires_paired_capture`); the configuration's whole-instance check applies the same
rule, which the host fills in from the device layer, to the values in effect, and so to an
instruction from HS-2 on (`config_value_invalid` with `backend_kind_unsupported` or
`backend_pair_required`; a fixture has no backend at all; [runtime-config.md](runtime-config.md),
"Backends").

`nemu_app_index` (`actingd-config` revision 26): an emulator entry may name it whatever its
backends; it is checked whenever named (`nemu_app_index_invalid`) and used only by Nemu touch, which
no longer needs it in the file. A handset still names none.

#402 HS-3 ([v012-register.md](v012-register.md) §1.271; since 0.12.39). The Nemu application index
is resolved when the paired session opens (touch and capture `nemu_ipc`), never when the registry is
built: Nemu touch without `nemu_app_index` passes check-config and a start.

- **The file's value wins.** The registration keeps a named index whatever its backends, so a
  switch to Nemu touch opens with it too; nothing is read from MuMuManager, and
  `device.backend_switched` records it with `nemu_app_index_source` `file`.
- **Otherwise one read.** Before the paired open the registry reads
  `MuMuManager control -v <MuMu index> app info -pkg <application_id>` once
  ([emulator-control.md](emulator-control.md), "Application state read"), bounded as every
  MuMuManager read (10 s, `MUMU_MANAGER_COMMAND_TIMEOUT`) and inside the preparation's own time. A
  discovery-bound instance reads through its binding's MuMuManager and index; an instance bound by
  HOST:PORT through the one MuMuManager under the MuMu root its capture resolves and the index the
  capture names or derives from the port. `running` resolves index 0, the main application (source
  `resolved`), and since #402 HS-5b (0.12.40, register §1.277) so does `stopped`: the index is the
  MuMu clone's whether the application runs or not, and a paired session without its package's
  display takes the main display (HS-5, below). Every other answer refuses the paired open,
  `paired_backend_open_failed`, with `nemu_app_index_missing` as its `caused_by` and that cause's
  `nemu_app_index_problem`: `package_not_installed` (`not_installed`), `info_unavailable` (no
  MuMuManager to read through, a failed or expired run, a non-zero exit, an errcode envelope) or
  `info_malformed` (not UTF-8, not JSON, over the output bound, or no known `state`).
  `application_not_running` stays in the vocabulary and is no longer reported since 0.12.40. Only
  that instance's open fails (#419); a refusal is not kept, so the next open reads again. A preparation (start, emulator control, resume, self-check) records the refusal as every
  failed open (`backend.open_observed`, the `backend.selfcheck.*` facts, `device.self_check` with
  `paired_backend_open_failed`) and, though it acquired nothing, with the `runtime.failed` record of
  stage `runtime_lifecycle_connection_preparation` that a failed open with released resources gets:
  that record's outcome carries the cause and its problem.
- **The resolution is kept** in the registry entry, in memory only, for the entry's MuMu index,
  package and root: a later paired open reads nothing. Only a rebinding after emulator control
  (`rebind_discovered_endpoint`) drops it (since #402 HS-5b: an open that fails, the application
  stopping or starting keep it); the next paired open reads again. With the multi-Nemu gate closing
  the session at every lease end, an emulator start usually costs one read.
- **A handset never reads MuMuManager**: its kinds of backends have no Nemu, and the registry
  refuses a paired open on a handset before any read (`info_unavailable`).

#503 NEMU-VER (since 0.12.123). The `MuMuManager version` the Nemu input requires (at least
6.3.2.0) is the installation's: the registry reads it once per binding, right before the binding's
first paired open, bounded by the instance's adb command timeout, and keeps the version beside the
resolved index, in memory, until a rebinding (`rebind_discovered_endpoint`); a later paired open
reads nothing. A read whose answer the input cannot use, neither past its bound nor below the
floor, is read again: three reads in all, one second and then two seconds apart on the Runtime
clock (constants of the build, not configuration). The last failure is
`paired_backend_open_failed` as before (`capture_open_cause` `manager_version_failed`, past its
bound `manager_version_timeout`), with `manager_version_problem` (`launch_failed`,
`exit_nonzero` with `exit_code`, `output_invalid`, `json_invalid`, `version_missing`,
`below_minimum`, `timeout`) and `attempts`; nothing is kept, so the next paired open reads again.

#402 HS-2 ([v012-register.md](v012-register.md) §1.270; since 0.12.39). A switch replaces the
registration's two backends under the registration's own checks (both explicit, one target, Nemu
touch only beside Nemu capture) and recomputes its capability table from them, merged with the
provider's rows as at registration; every other setting of the two backends (adb, target,
timeouts, tool paths, the Nemu folder, the binding's MuMu index) stays the registration's. It opens
nothing and is refused while the instance's session is open (`execution_endpoint_rebind_session_open`,
the rebind's guard); the provider's refusal is `execution_endpoint_rebind_failed`. A switch never
`adb connect`s, `kill-server`s or `start-server`s by itself: the preparation after it opens the
backends through the existing bounded opens. A handset's switch offers only its own backends (the
kind rule above), so it never touches Nemu or MuMuManager. Since HS-3 (above) a switch to Nemu touch
opens with the file's index, or resolves one at the candidate's paired open; its
`device.backend_switched` names the index with `nemu_app_index_source` `file` or `resolved`.

#402 HS-5 ([v012-register.md](v012-register.md) §1.276 HS-5a, §1.277 HS-5b; since 0.12.40). A
Nemu-touch instance whose application does not run behaves as an adb-touch one: whether the
application runs is not an open's condition.

- **The paired session's display.** Before every capture, every resolution probe and every touch
  the paired session looks its package's display up (`nemu_get_display_id`). With one it addresses
  that display; without one (the application does not run, or its display is not up yet) it
  addresses the main display, the one a capture-only Nemu session captures (the configured
  `display_id`, 0), and captures the desktop as an adb session does; the lookup fails nothing and
  no paired session reports `display_missing` any more. A display that appears, goes or changes,
  also from the main display 0 to the package's display 0, invalidates the geometry of every
  earlier frame, so no touch is decided on a frame of another display; the session itself stays,
  so a run keeps its geometry producer. Application commands still invalidate the display, and the
  geometry fence, deadlines and the unconfirmed-contact rules are unchanged. Since 0.12.190 a key and
  a text, which go out through the instance's adb, are looked up the same way and name that display
  (`input -d`); that Nemu's number of a display is Android's is not proven (`adb_display_mapping`
  `unproven` in a frame's geometry).
- **An open that fails releases what it made.** An open that fails after it connected (its
  resolution probe, its first frame, its memory admission) and before it handed its backend over
  releases the connection it made itself under `LocalOnly`, nothing having been pressed on it; the
  open then fails with its resources confirmed (#411 A7: only the work that opened it fails), not
  fenced ([nemu-owned-resource-close.md](nemu-owned-resource-close.md), "The opener's own
  connection").
- **The index read**: `stopped` resolves 0 and only a rebinding drops the resolution (HS-3, above).
- **Pointer input** while the application does not run is sent as any other, as on adb touch (since
  0.12.185; [application-lifecycle.md](application-lifecycle.md), "The foreground gate"): it
  presses on the display the session addresses, the main one then. The
  reset of a contact never pressed calls nothing.

No record, key, code or word is added; the switch's refusal no longer names `display_missing` or
`application_not_running`, and a switch to Nemu touch no longer needs the application running.

## A press on a named screen

Since 0.12.206, beside the press on a frame, the touches `nemu_ipc` and `acipb` perform a tap, a
long tap and a swipe on the screen their caller names, with no frame: its width, its height and,
when the caller was told one, its rotation. Just before the press the touch reads the screen anew
and presses only on the device's main display (Nemu's display 0), of that size and that rotation.
Otherwise nothing is pressed, the session and its lease go on, and the refusal says which part
differs (the display before the size, the size before the rotation) with the screen as it was read,
its display's number too. A handset's display is the one its InputBridge's `capabilities` name
(`display_id`, Android's number of it, 0 the main one); an answer that names none, or none that can
be read, is not taken for the main display, and nothing else of that answer changes. A handset
turned by half a turn keeps its size, so its rotation alone tells; Nemu reads none. A handset whose
screen changed after it was read refuses the press itself (`layout_changed`): that presses nothing
and keeps the session too, with no screen read to tell. The screen can be read alone too: that
opens the touch and takes no frame, and only the session that read it is pressed through; one that
waits for its owner's close after a failure presses nothing and is left to that close
(`execution_session_close_pending`). Every other input and every other touch refuses before
anything is sent. A press on a window's live video is made so ([live-view.md](live-view.md), "Control
on the live video"), and nothing else is; the press on a frame is unchanged.

## The ACIPB backends (Workflow #515 ACIPB-WIRE)

`acipb` (display name "ACIPB") is an Android handset's touch and capture through its InputBridge
module: the touch keeps one writer's session (since 0.12.183; one session per gesture before) and
the capture one stream of frames (Workflow #515 S2d, since 0.12.195; one single-frame command per
frame before), and either ends without the other. Whether a phone runs
it is its handshake's alone: nothing reads the phone's model, kernel or properties, and no list of
phones is kept. scrcpy, MaaTouch, minitouch and adb screencap are unchanged.

- **Selection.** `touch_backend: "acipb"` and `capture_backend: "acipb"` (`actingd-config` 55), each
  an explicit choice of a bound Android handset alone, either beside any other backend a handset
  has. An emulator naming it is `device_config_invalid` `backend_kind_unsupported` (by check-config
  and a start; an instruction `config_value_invalid` `backend_kind_unsupported`); an iOS handset
  names no backend. The Lab's capability table lists each with `device_kinds: ["handset"]` and the
  status `unverified`; `instance add --handset android` takes them.
- **The touch's open is its handshake.** First the self-check: the policy's, the controlled root's
  and the touch channel's status. It holds the phone back only for a quarantine it says in so many
  words (`policy_quarantined`, `kernel_quarantined`, `broker_quarantined`); everything else it
  noted goes into the open's report as closed words (`self_check <word>`). Then one session: its
  hello (it must list protocol version 2), the handshake's `ping` and the session's `capabilities`;
  since 0.12.183 that session is not closed but kept ("The kept session", below). Done, the open
  passes and its report ([backend-open-observation.md](backend-open-observation.md), "ACIPB")
  records the screen the capabilities answered; the protocol is no warning (an open that
  passed spoke version 2), so an open whose self-check noted nothing is an info record. The Runtime
  keeps the hello's `idle_timeout_ms` for the admission of the inputs that follow. Another writer
  holding the phone's one writer seat is `device_in_use` (`acipb_problem` `writer_busy`, with
  `device_label`): refused, not waited for, not taken, not asked again, and never a code that climbs
  the ladder (the preparation's self-check fails with that code too, and the instance is unavailable
  by its self-check with it, after a run's open as after a preparation's; the `device.self_check`
  record's own `failure_code` stays `input_backend_open_failed`, its list having no other). A hello
  that says input is not available is `device_asleep` (`input_unavailable`), likewise: nothing is
  sent and nothing wakes the phone. Every other handshake not done (no hello, a first line that is no
  hello, no version 2, a session that ended before its hello, a handshake refused) is
  `input_backend_open_failed` with its one closed cause.
- **A gesture** (a tap, a long tap, a swipe, the three drags of a prepared plan) goes on the kept
  session (one session of its own before 0.12.183) (Workflow #515 FREE-TOUCH: the module's touch is
  free; nothing binds or unbinds, no frame carries a binding's generation, and the writer's session
  presses as soon as its handshake is done). Before anything is pressed the device layer checks
  one thing: the width and height of the screen the
  session's `capabilities` answer are the frame's the input rests on and, when that frame's
  producer read one (an ACIPB frame's header), its rotation too (`capture_frame_stale` with
  `frame_stale`); `capabilities` refused are `capabilities_unanswered`. No package, user or window
  focus is checked, here or (since 0.12.185) before the input. The
  device layer asks again only within the input's own time limit; a layout or touch device changed
  at the press is `capture_frame_stale` (`layout_changed`), and the run ends there (a scheduled
  rerun starts over on a new frame). An outcome not known (`outcome_unknown`, `still_pressed`, an
  answer that did not come or could not be read; a `code` none of the module's words, the three a
  binding gave among them) is `input_backend_operation_failed` and is never asked again. Since
  FREE-TOUCH (0.12.175) `not_in_front`, `bind_refused`, `bound_other_package` and
  `bound_other_user` are no longer given; they stay in `acipb_problem` as released words.
- **The kept session** (since 0.12.183; the coordinator's rulings of 12-20 on the kept session).
  The touch keeps the session its open's handshake made. Each gesture asks its `capabilities` once
  and presses on it. No `ping` is sent between inputs; the module's idle watchdog may end it.
  Before a gesture the session is closed and a new one opened when its child ended, a line came
  that nothing asked for, an answer said its connection is closing, the hello's `idle_timeout_ms`
  less one second has passed since its last answer, or it took 90,000 requests (a constant of this
  build). Nothing is pressed before the new one is open. The new one repeats the handshake alone
  (no self-check); its `capabilities` are the gesture's one screen read, and its open is recorded
  in the open's shape, passed or failed. A failure that pressed nothing keeps the session while its
  connection stays alive. A failure once something may have been pressed closes it: its outcome
  stays as it is, never replayed, and the next gesture opens another. A `capabilities` or a `down`
  refused, not executed, with `DISPLAY_NOT_INTERACTIVE` is `device_asleep` (`input_unavailable`):
  nothing is pressed and nothing wakes the phone. The touch's close closes the session's input,
  reads its exit and confirms its child ended (one resource); an end it cannot confirm fails the
  close with the resources unconfirmed. A touch dropped without its close ends its session's child.
- **The admission** (fix round 1). An input this touch does not perform is denied before its intent,
  nothing sent and no input record written, on a code of no ladder class: a coordinate input that
  rests on no frame the Runtime committed is `input_acipb_frame_required` (`frame_missing`); a point
  outside that frame (`point_outside`), a plan whose longest gap between two frames is not under the
  `idle_timeout_ms` of the touch's last open less one second (`plan_unusable`; no ping keeps a
  session alive, so a press held 9 s or longer against the usual 10 s ends every run with it),
  another key (`key_unsupported`) and a text (`text_unsupported`) are `input_acipb_unsupported`. The
  session keeps its own checks as a second line: one it meets after the admission (the touch not
  opened yet when the input was admitted) is refused before anything is pressed, on the same code,
  denied, its record saying its effect not performed.
- **Keys and text.** The back key alone, as the system's `input keyevent KEYCODE_BACK` through
  adb's shell (the `adb_shell_input` way), not yet verified on a phone whose touch is ACIPB; every
  other key and every text are refused before anything is sent (`input_acipb_unsupported`, above).
  The reset presses nothing. `touch-probe` sends one under a lease of its own (0.12.183), so the
  Runtime opens this touch for it (self-check and handshake) when it is not open; the probe
  answers by the reset's receipt, its code when it failed.
- **A frame** is one of the capture's stream (`exec-out`, one adb kept running: PNG, the screen's
  own size, at most five a second): its 40-byte header and its PNG picture, decoded when it is
  given. Its geometry is the header's width, height and rotation (`acipb_frame_header`, rotation
  source `frame_header`, untransformed); the display's geometry is that of the frame given last, and
  no command reads `wm size` or `dumpsys display`. The open's first frame is the capture's handshake
  (`capture_check`). Which frame a capture gets, a stream backend's, is
  [backend-open-observation.md](backend-open-observation.md), "Stream backends and frame freshness".
- **The stream** (since 0.12.195) starts with a capture and is ended 10 s after the last one, by the
  close, or by itself after 3,000 frames, so that none runs on on the phone for long whatever
  happens to the Runtime; the next capture starts another. A picture of another size than its
  header names, or one that is none, is passed over; three in a row, bytes that are no header, an
  output that ends, no first frame within 10 s and none for 3 s after one break the stream. Its
  start again, and why, is recorded as an open
  ([backend-open-observation.md](backend-open-observation.md), "ACIPB"). When that does not help
  the capture fails, its cause the `acipb_problem` `no_answer`, `session_ended` or `adb_not_started`,
  or, with `capture_frame_invalid`, `frame_unreadable` or `picture_size_mismatch` with both sizes
  (`frame_width`, `frame_height` the header's, `picture_width`, `picture_height` the picture's); a
  capture that gets no new enough frame in time names the step it waited at instead. An adb that
  cannot be confirmed ended is `not_ended`, and so is a reader of its output or its errors that is
  still not at its end 3 s after the next capture or the close began to wait for it (on a busy
  machine a reader may come to it well after its adb ended, which is no failure): no other stream
  is started and the close fails with the resources unconfirmed. No other way to a frame stands
  behind the stream; an instance whose stream does not work is set to `capture_backend: "adb"`.
- **Device state.** A handset whose touch backend in effect is `acipb` is awake and unlocked by
  convention: the start gate's and the in-run screen checks read neither its power nor its
  keyguard and send it nothing (no wake, no dismissal), and a sample records `device.screen` and
  `device.keyguard` as `by_convention`. Its thermal, battery and in-use checks are as for any
  handset.
- **Privacy.** The module's session, self-check and frames keep no text the phone answered and
  never its serial: a failure of theirs carries its cause and the handset's label, and the open's
  report names neither. The back key goes adb's way, and its failure carries adb's answer as the
  `adb_shell_input` key's does.

## The private binding file

`<state root>\private\device-bindings.json`, read-only for the Runtime:

```json
{"schema": "actingcommand.device-bindings.v1",
 "bindings": [{"alias": "neutral.phone", "serial": "TESTSERIAL0001",
               "bound_at_unix_ms": 1700000000000, "bound_via": "cli"}]}
```

- One binding per handset instance, by alias. An alias is bound once and a serial is bound once
  (one device drives one instance), but for the members of one device group (Workflow #479 G1,
  0.12.115, below). A serial is 1 to 64 bytes of printable ASCII without white space; an alias
  is an instance alias of at most 248 bytes. `bound_via` is `cli`, `mcp`, `ui` or `manual`. The
  file is at most 1 MiB.
- Workflow #479 G1 (0.12.115): one device (one serial, or one iOS device key) may be bound to
  several aliases when they are the members of one device group
  ([device-group.md](device-group.md), "The configuration form"). The file's shape is unchanged
  and so is its schema; a build before 0.12.115 refuses such a file as `duplicate_serial`. The
  file's reader no longer refuses a device bound twice: only the two readers that know the
  configuration can tell a group, and each holds the file to it. actingd's assembly refuses a
  device bound to an alias no handset of the configuration has (`device_binding_file_invalid`
  `duplicate_serial`, as before) and compares the handsets of one device by the group rules
  (`undeclared_shared_device` outside one group, `device_mismatch` within one); the Lab's `devices
  bind` checks the group in the configuration it binds against ("Choosing a device").
- Writers: the Lab's `devices bind` and `devices unbind` (RD-1c; the UI calls the same rows) and a person.
  The Runtime never writes it. Workflow #479 INST-H (since 0.12.117): and the Lab's `instance add
  --handset ios` and `instance device`, through the same module and the same rules: the file
  they would write is staged beside it as a part, checked with their candidate configuration by
  check-config's `--device-bindings <file>` ([actingd-check-config.md](actingd-check-config.md)),
  and swapped in by their journalled operation ([install-cli.md](install-cli.md), "A handset").
  Workflow #479 INST-HA (since 0.12.126): `--handset android` too, an Android handset's row
  written by the same rules ([install-cli.md](install-cli.md), "An Android handset"). Workflow
  #437 AG-2 (since 0.12.135): with `--device-group` as well, a second alias of one serial written
  only when every alias the serial is bound to names that group ("Choosing a device"). Workflow #513
  (since 0.12.198): and `instance remove` of a handset takes its row out, `config replace` and `config
  restore` one of a handset their file has not that stands beside another handset's of the same device
  ([install-cli.md](install-cli.md), "The applications of one phone").
- Workflow #479 INST-H: an operation that stops between its two swaps leaves a handset the file
  does not bind (the configuration is swapped first when a binding is added, the file first when
  one is taken away), which a start registers unbound and goes on (the table below), never a row
  of an alias no handset has. In a device group of several the other members are bound, so that
  state is `device_group_config_invalid` `device_mismatch` at a start as well; the operation is
  unfinished, so no start of the Lab or the watchdog runs before `op resume` or `undo`. Workflow
  #513 B1-H2 (since 0.12.134; the coordinator's rulings of 12-05): the one exception is
  `instance add --handset android` while a Runtime runs that applies it without a restart: that
  path swaps the file first and the configuration after it ([install-cli.md](install-cli.md),
  "An Android handset without a restart"), so a stop between the two leaves a row of an alias no
  handset has yet, which a start notes (`device_binding_unused`) and binds nothing where it is the
  only row of its phone, and refuses (`duplicate_serial`) beside another alias's, and `op
  resume` swaps the configuration in and asks the Runtime to apply both; never a handset a
  running Runtime would hold unbound until its next start. `instance remove` of a handset (since
  0.12.198) leaves the same by the other order, the configuration first and the file after it; and so
  does `instance device` without a restart (since 0.12.201), by the first order to a handset and by the
  other back to an emulator. A file of the two another hand (`devices bind`, a person) replaced meanwhile is judged by what it has of the
  handset ([install-cli.md](install-cli.md), "The applications of one phone"). The
  restart path of `instance add` keeps the order above. Workflow #437 AG-2 (since 0.12.135; the coordinator's rulings of 12-05):
  so does a member added to a group of Android handsets that has one where that takes the restart (before
  Runtime 0.12.197 always), and `instance device --handset android --device-group`: a stop
  between their two swaps leaves the new member unbound beside bound members, the case of a
  group of several above, until `op resume` or `undo`.
- The Lab's `instance binding` changes just the private file for an existing, ungrouped
  handset. Its [conditional write](#conditional-handset-binding) requires an answering Runtime
  and verifies that the active binding changed before reporting success. The separate
  [group operation](#conditional-handset-group-binding) moves all members of a named group
  in the same private file.
- Lab writers coordinate on the private directory of the resolved state root, including a
  `devices bind --config` against a candidate pointing to that root. The installer takes its
  writer lock first. On Windows the Lab pins the directory without blocking child renames and
  exclusively creates an empty `device-bindings.lock` there. If the name already exists,
  the Lab refuses the write and leaves the existing file alone. It holds the new file open
  until the operation finishes, including any rollback. Windows removes it on close.
  Recovery uses the journal and file versions, never the lock file, to determine what ran.
  A replacement checks the destination and the file version again;
  a non-cooperating writer's edits are not protected by the Lab's lock.
- Readers: actingd's configuration assembly, once per start and per check-config, and only when
  the configuration has a handset. A change takes effect at the next start. Workflow #513 B1-H1
  (since 0.12.134; the coordinator's rulings of 12-05): and each `ApplyInstanceChange` the
  configuration it reads has a handset for, by the same assembly; an apply that adds an Android
  handset the file binds takes that handset in without a restart, and its dry run reads the file as
  it stands, without the row the Lab has not swapped in yet ([runtime-interface.md](runtime-interface.md),
  "Changing one instance while the Runtime runs"). Since 0.12.200 a `devices bind` or `devices unbind`
  alone has the Runtime that runs take it at once (the same page, "A handset bound anew"). One it did
  not take, and any before 0.12.200, takes effect at the next start; until then every dry run of another
  change is refused `unsupported_change` and the next `instance add` takes the restart.
- It is not part of the actingd configuration: no configuration generation, configuration
  check, manifest parameter or defaults file carries it, and the evidence export, the ledger
  maintenance archive, the kept-frame folders, the forensic reads and the diagnostic paths never
  read it (architecture guard RD-1b-T10: the file's path constants and reader are named only in
  `crates/actingcommand-contract/src/device_binding.rs`, actingd's binding reader
  `apps/actingd/src/config/device_binding.rs` and the Lab's `crates/lab-ops/src/devices.rs`).
  A new state root needs its own binding.
- Absent, the file binds nothing.
- Workflow #479 F-2 (since 0.12.74): an iOS handset's row is `{alias, system: "ios", device_key,
  bound_at_unix_ms, bound_via}`, its `device_key` the phone's key under the installation's own
  secret (`sha256:` and 64 lowercase hexadecimal digits, `device_key_invalid` otherwise), never an
  identifier of the phone. A file that holds one is `actingcommand.device-bindings.v2`; a file of
  Android rows alone is written as `v1`, byte for byte as before, and a `v1` file loads as before.
  A `v1` file with an iOS row, and a row of any other shape, is `malformed` (fix round 1: each
  kind of row is read by its own members, so a `v1` file is read exactly as before this slice: an
  Android row with a `system` member, `null` included, is `malformed`); two iOS rows of one key are
  one device bound twice (Workflow #479 G1: held to a device group as two Android rows of one
  serial are, above). A row of another device system than its handset's
  configuration names (`system_mismatch`) binds nothing (fix round 1): a start registers that
  handset unbound, writes one warning daemon line `device_binding_ignored` `{alias,
  device_binding_problem}` (no identifier) and starts every other instance; check-config refuses
  the file (`device_binding_file_invalid` `system_mismatch`).

| Condition | Code | check-config | Start |
|---|---|---|---|
| The file cannot be read, is not JSON of its shape and schema, is too large, names an alias twice, binds a device to an alias no handset of the configuration has beside another alias (Workflow #479 G1; before it, any serial twice), or holds a serial of the wrong form | `device_binding_file_invalid` (`path`, `device_binding_problem`: `unreadable`, `malformed`, `duplicate_alias`, `duplicate_serial`, `serial_invalid`) | fails at `assemble`, `error.detail` `{path, device_binding_problem}` | refused |
| A handset has no binding | `device_binding_missing` (`alias`) | since 0.12.205 passes, one note for each such handset (before, it failed at `assemble` on the first) | goes on; the handset is registered unbound (below) |
| The file binds an alias no handset of the configuration has | `device_binding_unused` (`alias`, info) | one warning `device_binding_unused:<alias>`, status stays `ok` | nothing |
| Workflow #479 F-2 fix round 1: a handset's row is of another device system than its configuration names | `device_binding_file_invalid` (`path`, `system_mismatch`) at check-config; `device_binding_ignored` (`alias`, `device_binding_problem`, warning) at a start | fails at `assemble` | goes on; that handset alone is registered unbound, one warning daemon line |

## Unbound handset

A handset without a binding is registered (its alias, instance id and records exist) with a
stand-in target that names no device. The registry refuses every session-opening path on it
(input, capture, application control, ADB baseline probe, foreground query) before any adb
command, with the stage `device_endpoint_unbound`. Its policy availability
`session.instance.available` is `false` with `source_detector` `runtime.device-link` and
`source_snapshot_id` `device_link:unbound`, published at the start and kept whatever its
self-check says ([instance-fact-store.md](instance-fact-store.md), "Backend self-check
availability"); the other instances run. Binding it makes it a bound handset, since 0.12.200 without a
restart.

Since 0.12.205 the host refuses an application command of one itself, before it asks the registry:
Denied `application_backend_operation_failed` (`control_application`), its `application.failed` with
the effect `not_performed` and, as the `detail` of an unbound handset's `capture.failed` and
`input.failed`, the stage `device_endpoint_unbound`. No refusal of an unbound handset fences it
(before, the registry's refusal of such a command did, `instance_resources_fenced`).

Since 0.12.205 one such handset stops neither a start nor an update of the installation: check-config
notes it and passes, so the Lab's `up`, `deploy` and `rollback` and every change of another instance go
on, and say so ([install-cli.md](install-cli.md), "A handset without a phone"). The Lab's `status` shows
it: the row of an Android handset has `device` `{kind: "handset", system: "android", bound}`, as an iOS
handset's does, where the install's Runtime declares `runtime-client` 50 or later. That a handset comes
with its binding is asked where one is added: the Lab's `instance add
--handset` and `instance device --handset` refuse their own instance without one
([install-cli.md](install-cli.md), "A handset"). Which build judges matters on the way back: a build
before 0.12.205 refuses the same configuration, so a rollback to one needs the handset bound, or its
entry removed, first. A row of another device system than its handset's (`system_mismatch`) still fails
check-config, and so does a device group of several with a member unbound (`device_mismatch`), which a
start refuses too; `devices unbind` leaves no group so.

## Identity, label and fingerprint

- **Identity.** A handset is its serial; an emulator is its port (#322).
- **One device, several instances** (Workflow #437 MAPP-1, since 0.12.56;
  [device-group.md](device-group.md); register §1.328). Several instance entries may drive one
  emulator only as one device group (`device_group`), whose members name the device by one key with
  one value; until the slice "order within one device" a group of several is refused at load. Two
  entries outside one group that name the same device are refused at assembly, and after the
  start's discovery when two keys resolve to one emulator (`device_group_config_invalid`,
  `undeclared_shared_device`). Before MAPP-1 nothing refused them, and both drove the device.
  Workflow #479 G1 (0.12.115): a handset is a member like any entry; its device is the one the
  private binding file binds it to ("The private binding file", above), so the members of one
  group are bound to one device, and two handsets outside one group bound to one device are
  `undeclared_shared_device`. Until the slice "order within one device" such a group is refused at
  load like any group of several (`several_members_unsupported`), but for one (Workflow #479 G7,
  0.12.116): a group whose members are all iOS handsets bound to one device is accepted, its
  members switching by "The application in front" (below). Workflow #437 AG-1 (since 0.12.135;
  the coordinator's rulings of 12-05): so is a group whose members are all Android handsets bound
  to one serial ([device-group.md](device-group.md), "Handsets of one Android device").
- **Label** (`device_label`): what people, logs and records see. An emulator's is `HOST:PORT`, a
  handset's `handset:<alias>`. The device layer's `DeviceSerial` shows only the label in `Debug`
  and `Display`, has no `Serialize`, and hands the raw serial out for the adb command line only;
  adb output and error text name a bound serial only as `[device:<label>]`, with
  `raw_text_redacted` (RD-1a, [adb-target-recovery.md](adb-target-recovery.md)). Workflow #437
  AG-1: one serial bound to several members is redacted under the label of the member bound last
  in the process; each record's own `device_label` stays its own member's.
- **Fingerprint.** The ledger's salted SHA-256 (`secret_fingerprint_salt`) of the serial under
  the field `device_serial`: `sha256:<64 hex>`, never equal to the serial. #398 DB-2: a device
  listing's `device_key` is this fingerprint, made by the same function under the caller's salt
  or under the installation's own `secret_fingerprint_salt` ("Choosing a device", below).

`runtime.instance_bound` ([provider-startup.md](provider-startup.md), "Instance binding"):

- An instance addressed by a serial (`serial_configured` `true`) records no `adb_host` and no
  `adb_port`; the sanitization refuses a record that names them (`invalid_instance_binding_device`).
- A handset records the optional member `device`: `{kind: "handset", fingerprint, bound_at_unix_ms,
  bound_via}` for a bound handset, `{kind: "handset"}` for an unbound one. The fingerprint, the
  time and the channel are present together or not at all. An emulator records no `device`, so
  its record is the one it was.

Forensic reads (`ledger-forensics::instance_bindings`, [global-ledger-query.md](global-ledger-query.md))
group every instance id ever bound to the same fingerprint in `devices`, beside the port map of
the emulators.

## Connect, emulator control, status

- A handset's targets carry `connect: false`: no path runs `adb connect` against it, the ADB
  baseline probe included ([application-lifecycle.md](application-lifecycle.md), "ADB
  baseline").
- Emulator control refuses a handset as it refuses every instance bound without discovery
  (`emulator_control_unavailable`, [emulator-control.md](emulator-control.md)).
- The Lab's `status` gives no ADB port for an instance addressed by a serial, as before; check-config
  prints `adb_host` and `adb_port` `null` for a handset.

## Choosing a device (RD-1c)

Workflow #398 RD-1c (model-398 v1.1 §3.3). A person or an agent picks a handset's device from
what adb discovers; the UI's device page will call the same command. Three core rows of
the Lab (subcommands of `actingctl` until Workflow #434 LAB-7), on the command line and through
the Lab's MCP server:

| CLI | MCP | Answer |
|---|---|---|
| `actinglab devices [--config <file>] [--root <install root>] [--key-salt <text> \| --key-salt-env <NAME>]` | `ac_devices` | `{devices: [{handle?, device_key?, transport, state, model?, bound_aliases?, endpoint?}], bindings_unread?: {why, cause?}, device_keys_unmade?: {why, cause}}` |
| `actinglab devices --with-runtime [--root <same install root>]` | `ac_devices {with_runtime: true}` | the same listing and `runtime_bindings` (below) |
| `actinglab devices --with-runtime --binding-ticket` | `ac_devices {with_runtime: true, binding_ticket: true}` | also `runtime_bindings.binding_ticket` on a complete, verified match (see [Conditional handset binding](#conditional-handset-binding)) |
| `actinglab devices --with-runtime --group-binding-ticket <group>` | `ac_devices {with_runtime: true, group_binding_ticket: group}` | also `runtime_bindings.group` and `runtime_bindings.group_binding_ticket` on a complete, eligible match (see [Conditional handset group binding](#conditional-handset-group-binding)) |
| `actinglab devices bind <alias> (<handle> \| --device-key <key> [--key-salt <text> \| --key-salt-env <NAME>]) [--config <file>] [--root <install root>]` | `ac_devices_bind {instance, handle \| device_key}` | `{alias, handle, model?, changed_aliases?, restart_required: true}`; by key `{alias, device_key, handle?, model?, changed_aliases?, restart_required: true}` |
| `actinglab devices unbind <alias>` | `ac_devices_unbind {instance}` | `{alias, unbound, restart_required, warnings?}` |

- They never start the Runtime and record nothing in the ledger; the next start records a binding
  by fingerprint in `runtime.instance_bound`, so a change takes effect at the next start
  (`restart_required`).
- **Comparing effective bindings** (`runtime-client` 50). Only `--with-runtime` asks for this read.
  The installed Lab uses the selected configuration and its own salt; another root or state root,
  `--config`, `--key-salt` and `--key-salt-env` are refused. Discovery runs once as usual:
  `devices[].bound_aliases` always describes the file, never what the Runtime has taken in use.
  For this comparison the adb listing must have exactly one `List of devices attached` heading
  and complete lines (LF or CRLF). Blank lines and `* daemon …` notices are not device rows.
  A heading with no rows is an empty list. Every row needs a serial and a state, but no optional
  metadata. A missing heading, incomplete row, unterminated last line or UTF-8 replacement character
  refuses the whole read (`device_list_failed` with `adb_path`, no adb text).
  A plain listing retains its previous decoding and row handling.
  The additional `runtime_bindings` compares three separate observations:
  - `instances`: every registered handset, in alias order, even one not listed. Each row names
    `instance_id`, `instance_alias`, `system`, `device_group` (null for none), `effective_device_key`
    from the running registry and `file_device_key` from the same file image that supplied the
    listing. A null key means unbound. Each key uses the installation's device fingerprint.
    `effective_usb` and `file_usb` are `unbound`, `listed` or `not_listed` for the respective key.
    Neither absence from USB nor an offline device implies an unbound handset.
  - `usb`: each USB row in listing order, by `system` and `device_key`, with `effective_aliases`
    and `file_aliases` in alias order (empty when unused). Presence says nothing about readiness:
    the ordinary row's transport and state, the self-check and the usual binding rules still apply.
  - `state` is `matched` or `different` for each pair of keys and each pair of alias sets. The
    overall state is `matched` only when every instance agrees. `owner_epoch` identifies the single
    Status read. `file_state` is `present` or `absent`: a confirmed absent file binds nothing,
    which can differ from the running registrations. The file must be absent at both checks:
    this agrees with an entirely unbound first installation, not one still using an earlier phone.
  - If the comparison cannot be verified, the command refuses or gives
    `runtime_bindings: {state: "unavailable", why}` without a partial comparison. A missing member,
    truncated answer, help text or earlier epoch proves no match. This read grants no permission
    to change anything and is not a version check for a later write.
- **The Runtime that runs** (Workflow #513 hot slice 6, since 0.12.200). `bind` and `unbind` write the
  file, then ask the Runtime that runs on the state root to take it
  ([runtime-interface.md](runtime-interface.md), "A handset bound anew"). A member `binding_file` says
  which file is there then: `new`, the one written; `restored`, the one of before, put back;
  `changed_elsewhere`, one another hand changed meanwhile, which is left as it is.
  - Taken: `restart_required` `false` and a new member `applied` `true`. An application under no pause
    starts working on the phone as soon as its self-check passes there: pause it first where it is not
    certain which phone it is. What is open on the phone before is not closed.
  - Left to the next start, which takes it: `restart_required` `true`, `applied` `false` and `not_applied`,
    why, an outcome envelope: the Runtime's refusal (`unsupported_change`, as of a phone's group moved or
    by a Runtime before 0.12.200); `runtime_operation_unsupported`; `config_generation_mismatch` when the
    configuration file is not the one in use, which is then not asked for; or `instance_resources_fenced`,
    the fence behind a refusal: the phone it had was not let go of cleanly (it broke, it was unplugged).
    Nobody can hand that back, and the restart ends it.
  - Refused, the file put back and the refusal the answer, exit 1 (`instance_change_refused`): while
    somebody has the phone (`instance_change_problem` `instance_not_quiet`, no fence behind it), and when a
    start would refuse the file too (`candidate_invalid`, the start's refusal its cause).
  - No answer: the client's failure, exit 1, and the file keeps the change (`new`).
  - No Runtime there, a bind against a candidate, and an `unbind` that found no binding: the answer as
    before, without these members.
- **The applications of one phone** (since 0.12.200). A start takes a device group of several bound to one
  device and no other ([device-group.md](device-group.md), "The configuration form"). So `bind` of one of
  them, against a candidate too, binds every other handset of its `device_group` to that device in the same
  write, with the same time and channel; `changed_aliases` names them all, the alias given first. One bound
  to it already keeps its row, and `changed_aliases` is absent when no other row changed. A running Runtime
  leaves the move to its next start. `unbind` of one of them is refused before anything is written and before
  a Runtime is asked, whether one runs or not: `device_bindings_invalid` with `path`,
  `device_binding_problem` `group_member_unbound` and `aliases`, all of them, exit 1. No start takes a file
  without the row of one of them, nor one without a row of any, so neither is supported yet: to take the
  phone away, take the applications out of the configuration first (`instance remove`). They are the entries
  that name the alias's `device_group` in the selected configuration. Where that configuration cannot be
  read, they are the aliases the file binds to the alias's device, and the answer of an `unbind` that goes on
  has a member `warnings` with the reader's refusal (none for a program outside any install root, which has
  no configuration to read); a root of the A/B layout is no such case, and `unbind` refuses it as `bind`
  does (below), nothing written.
- Both take the install root and the state root of the root the Lab runs from. A success line carries `device_list_reported` or
  `device_binding_changed`.
- **The adb** is the install root's, `<install root>\tools\platform-tools\adb.exe` (Workflow #337),
  the install root found as the Lab's `packs` finds it (`--root`, else the install root the
  executable runs from; `install_root_unresolved` without
  one; against a candidate configuration, and for a listing without a state root, as below). Since
  0.12.200 a root of the A/B layout, given or found, is refused before anything is listed
  ([install-cli.md](install-cli.md), "A root of the A/B layout"). It runs `adb devices -l` once per `list` and once per `bind`.
- **A row** is one device of adb's list: `handle` `<transport>:<transport_id>` (the adb server's
  session number for the device, never a device value; it changes when the device is replugged
  or the server restarts), `transport` (below), `state` as adb reports it (`device`,
  `unauthorized`, `offline`, …), `model`, the aliases the private file binds the device to
  (`bound_aliases`, compared locally; Workflow #479 G1, 0.12.115: every one of them, in the
  file's order, where the member `bound_alias` named the first alone) and, for a `tcp` row whose
  address is a loopback address (an emulator), `endpoint`. A row without a `transport_id` has no
  handle. **No row names a serial.**
- **A row's transport** (Workflow #515 DEVICE-ROW) is `usb` when the row has a `usb:` segment.
  adb writes that segment only on a system that prints a device's USB path: **on a system that
  does not (Windows), the row of a device plugged in by USB has no `usb:` segment**. So a row
  without one is read by the form of its serial alone: `tcp` for a network serial,
  `<host>:<port>` (an IPv4 address, a host name or an IPv6 address in brackets, and a decimal
  port), or one holding adb's wireless-debugging service (`._adb-tls-connect._tcp`,
  `._adb-tls-pairing._tcp`, or the older discovery's `._adb._tcp`), and for a local emulator's
  console serial, `emulator-<digits>`; `usb` for any other serial. The handle follows: a phone on
  USB is `usb:<transport_id>` on every system. Until Workflow #515 a row without the segment was
  `tcp`, so on Windows a phone plugged in by USB was `tcp:<transport_id>` and no handset could be
  bound to it.
- **`bind`** checks that the selected configuration has the alias as a handset (`instance_unknown`
  with `instance_selector` when it has no such instance, `device_kind_unsupported` with `alias`
  when the instance is not a handset; actingd reports a handset's broken fields as
  `device_config_invalid`), reads adb's list again (`device_handle_unknown` with `handle` when
  the handle is not in it), and writes the device's serial for the alias, with
  `bound_at_unix_ms` and `bound_via` `cli` or `mcp` (or `ui`, below). #398 DB-2: before anything
  is written it refuses a row that cannot be the handset's device ("What a bind refuses", below).
  The new file is checked by the file's own
  rules before it is written, and a device bound to another alias already is refused
  (`device_bindings_invalid`, `duplicate_serial`), unless (Workflow #479 G1, 0.12.115) every alias
  it is bound to names, in the configuration the bind runs against (the selected one, or the
  candidate below), the `device_group` the alias bound names. Nothing else of that configuration
  is looked at: the group's other rules are check-config's. A binding of the same alias is
  replaced. The file is replaced whole through a temporary sibling
  (`device_bindings_write_failed` with its `path` when that fails).
- **Against a candidate configuration** (#398 DB-1, 0.12.71; [v012-register.md](v012-register.md)
  §1.460; the coordinator's ruling on board #398). An installer that binds a phone while it
  installs creates the folders (the state root created empty), lays the programs, writes the
  candidate configuration, binds, runs check-config on the candidate, adopts the root and starts
  it for the first time. check-config refused a handset without a binding
  (`device_binding_missing`, above; since 0.12.205 it notes it, so an installer that will not go on
  with an unbound phone reads that note), and `bind` looked its alias up in the selected configuration,
  which a new installation does not have yet: neither could come first. `devices bind <alias>
  <handle> --config <file>` (the Lab's row `devices bind` with `config`; `actingctl devices bind`
  took it too until Workflow #434 LAB-7, the command being one) binds against the candidate `file`
  instead:
  - the alias is checked in `file` by the same rules and codes (`instance_unknown`,
    `device_kind_unsupported`); a file that cannot be read is `config_read_failed`, one that does
    not decode `config_decode_failed`, each with its `path`;
  - the binding goes into the private file of the state root `file` names, its `state_root`, which
    must be absolute (else `install_state_root_unresolved` with `config_path`, the rule the Lab
    locates a state root by): the file actingd's check-config of `file` reads, with or without
    `--install-root`, and so the Lab's rescue row `check-config <file>`, which runs it;
  - **no configuration of a root is read**, and no located state root: the Lab's line carries neither the
    located `--state-root` nor the located `--root` then (`--state-root` beside `--config` is
    `conflicting`). The install root gives its adb alone: the root `--root` names when it is
    given (on the Lab's command line a further `--root`, the row's parameter `root` since #398
    DB-2 fix round 1), else the root the program runs from by
    its place (`locate::root_of_place`: a program in a kept build or in a
    single-location root belongs to that root), else `install_root_unresolved`. So a root whose files are
    laid and that has no configuration yet binds;
  - before the bind the candidate and the install root's adb must exist; **the bind creates the
    state root's folder and its `private` folder when they are missing**, and the private file,
    nothing else of the state root. So an operation that requires an empty state root must come
    before the bind. Of today's operations that is one: the rescue row `new` (`install new`), which
    refuses a state root that exists and is not an empty folder (`install_command_refused`
    `state_root_not_empty`, answered by `new` alone, `crates/lab-rescue/src/install/new.rs`). The
    installer does not use `install new`: it creates the folders itself;
  - **the first start accepts the state root the bind made**, which holds exactly
    `private\device-bindings.json`: the start reads the state root's installation record before it
    writes anything (no `installation.json`: `unclaimed`, and it goes on), claims the state root
    under the owner lock, reading only `installation.json` and the installation's
    `install\identity.json` (it mints the identity and places the record,
    [state-root-installation.md](state-root-installation.md), "The claim"), and takes the storage
    as new while none of `runtime-state.sqlite`, `runtime-state.key`, `ledger`, `release-blobs` and
    `artifacts` is there. The code that decides it: `RuntimeHost::start_with_provider` in
    `crates/runtime-host/src/host.rs` (`state_root_installation::check` and `::claim` in
    `state_root_installation.rs`, then the storage's materials); check-config's catalog preview
    judges the state root by the same five names (`policy_host/catalog_preview.rs`,
    `STATE_MATERIALS`). Neither a start nor a check asks a state root to be empty;
  - the answer is `bind`'s and `config`, the file as given.
- **The channel `ui`** (#398 DB-1). `--bound-via ui` (the row's `bound_via`, not named `via`,
  which is `actinglab`'s global option) writes `bound_via` `ui`, the installer's; another word is
  `actingctl_usage_invalid` `not_recognised` (the table types it `enum:ui`, so a front refuses it
  first). Without it a binding records `cli` on the Lab's command line, through `serve --stdio`
  and through the Lab's MCP server (which serves the row with the command line's code), as `mcp`
  did through `actingctl mcp-serve`'s `ac_device_bind` until Workflow #434 LAB-7. The Lab's MCP tool
  `ac_devices_bind` does not offer it (its schema has `instance`, `handle` and `config`), and one
  sent there is refused `arguments_invalid` `unknown`. The next start records `ui` as
  `runtime.instance_bound`'s `device.bound_via`; nothing decides by it.
- **Before an installation is selected** (#398 DB-2, 0.12.72; [v012-register.md](v012-register.md)
  §1.467). An installer shows the attached phones on a page that comes before it installs, when
  the root holds only its tools: no configuration, no state root. `devices` lists there:
  - with neither `--state-root` nor `--config` (the Lab's row where its place locates no state
    root: its line then carries neither the module's state root nor its root) it reads no binding,
    takes its adb as a bind against a candidate does (the root `--root` names, else the root the
    program runs from by its place; else `install_root_unresolved`),
    and its answer says so: `bindings_unread` `{why, cause?}`, `why` `state_root_unknown`, so that
    rows without `bound_aliases` never read as "nothing is bound". The place's own refusal is then
    not the answer: a listing needs no state root; it is the member's `cause` (fix round 1: the
    Lab's row hands it on, so that a selection that cannot be read, or a configuration that names
    no state root, is not lost), as an outcome envelope; a listing that asked no place (the
    command line's own `devices list` without a state root) has `why` alone;
  - with `--config <file>` it reads the bindings of the state root the candidate names, its adb
    found the same way, the line carrying neither the module's state root nor its root;
  - with a state root (the located installation, as before) it reads that state root's bindings
    and the adb as before. The Lab's row takes `root`, which stands for the located root.
- **Device keys** (#398 DB-2). A handle lives only as long as the adb server's session; a row
  also carries `device_key`, the same at every listing while its key is the same, which tells
  nothing of the serial to whoever lacks the key: the fingerprint above (the contract's one
  function, `sha256:` and 64 lowercase hexadecimal digits). Its key is, in this order: the
  caller's salt, 16 to 1024 bytes of text, given as `--key-salt <text>` or read from the
  environment variable `--key-salt-env <NAME>` names in the Lab's own process; else the
  installation's own `secret_fingerprint_salt`, of the selected configuration (read as `bind`
  reads it) or of the candidate `--config` names, when it is text of 16 to 1024 bytes; else the
  row has no `device_key`. **A listing never refuses for want of a key** (fix round 1): a selected
  configuration that cannot be read or decoded provides no secret, so its rows carry no
  `device_key` and the answer says so, `device_keys_unmade` `{why, cause}`, `why`
  `config_unreadable`, `cause` the reader's refusal (`config_read_failed` or
  `config_decode_failed`, with its `path`) as an outcome envelope; the older `actingctl devices
  list --state-root` and `ac_devices` of `actingctl mcp-serve` reached the same code and answered
  the same until Workflow #434 LAB-7. A configuration without the secret, or with one outside its bounds, is no such
  failure: no key and no member, as before. Under the installation's
  secret the key is the fingerprint the ledger records for the device. A command line is visible
  to the other processes of the same user (process listings, and the system's log where it records
  command lines), so `--key-salt-env` is the form for a salt that must not be. The salt and the
  variable's value are never printed, logged or written; a refusal names the flag only:
  `--key-salt` outside its bounds `out_of_range` (`range_min` 16, `range_max` 1024);
  `--key-salt-env` naming no possible variable (empty, or holding `=` or NUL) `not_recognised`,
  an unset, empty or non-UTF-8 variable `unusable`, a value outside the bounds `out_of_range`;
  both forms `--key-salt-env` `conflicting` (each `actingctl_usage_invalid`).
- **Bind by key** (#398 DB-2). `devices bind <alias> --device-key <key>` names the device by its key
  in place of its handle (neither: `handle` `required`; both: `--device-key` `conflicting`). The
  bind lists the devices again and takes the row whose key, under the salt given with it, else
  under the installation's own secret, is the key; neither salt nor secret is `--key-salt`
  `required`, a salt without `--device-key` its flag `conflicting`. No such row is
  `device_key_unknown` (nothing written). The binding written is the one a bind by the row's
  handle writes; the answer names the `device_key` and the row's current `handle`. On an installed
  root whose selected configuration cannot be read a bind, by key with a salt or without, is
  refused `config_read_failed` (with its `path`) before any key is made: its alias is checked in
  that configuration first, as a bind by handle's is.
- **What a bind refuses** (#398 DB-2). By handle or by key, before anything is written: a row
  adb reports in another state than `device`, the state of an authorized device online
  (`unauthorized`, `offline`, no permissions, which `adb devices -l` prints as `no`,
  `authorizing`, `recovery` and the rest), and a row whose transport is not the one the handset
  declares (`device.transport`, `usb` when it names none: a handset on USB is not bound to a `tcp`
  row, an emulator's loopback row among them). The transport is the row's as read above ("A
  row's transport", Workflow #515 DEVICE-ROW): a row with a `usb:` segment, or without one and
  with a serial of no network or emulator form (a phone plugged in by USB on Windows), has the
  transport of a handset on USB; a row of a network address, a wireless-debugging service or an
  emulator's console is refused, `transport: tcp` staying reserved. Each is
  `device_row_unbindable` with `alias`, the row's `handle` when it has one and
  `device_row_problem` (`state_not_device`,
  `transport_mismatch`); fix round 1: `state_not_device` with `device_link_state`, the row's state
  as a word of that vocabulary (`unauthorized`, `offline`, `no_permissions` for adb's `no`,
  `other`), never the row's text. This changes what `bind` accepted before 0.12.72, which bound
  any row adb listed by its handle.
- **What a client asks the Lab** (#398 DB-2). No interface name says what a Lab can do: a client
  asks the Lab it carries for the rows of the operation table its build embeds,
  `actinglab --json help devices` and `actinglab --json help devices bind` (`command.params`, each
  parameter's `name`, `form`, `type`, `required`, `note` and `written`, how the command line
  writes it, as `--root <dir>`), which reads nothing else and sends nothing. A Lab whose `devices`
  declares `root`, `key_salt` and `key_salt_env` and whose `devices bind` declares `config`,
  `device_key` and `root` lists before an installation and binds by key. Every option either row
  takes is among its `params` (fix round 1: `devices bind`'s `--root`, a flag only the command
  line handed on before, is the row's `root` now, written where it went before: beside a located
  root it is `--root` `repeated`; `serve --stdio` takes it; its MCP tool leaves it out, the
  server handing on the root it runs from).
- **Through MCP** (#398 DB-2). The Lab's MCP tools take `config`, `root` (`ac_devices`) and
  `device_key` as the table gives them, and neither `key_salt` nor `key_salt_env` (a tool call's
  arguments stay in the client's transcript, and a variable of the server's process is no
  caller's to name): there a device key is made with the installation's own secret alone.
  `ac_devices_bind` takes no `root` (fix round 1). `actingctl mcp-serve`'s `ac_devices` carried
  the keys of the installation's secret too, and `device_keys_unmade` where its configuration
  could not be read, until Workflow #434 LAB-7; its tools took no new argument.
- **`unbind`** removes the alias's binding; an alias without one answers `unbound: false` and
  writes nothing. A start then registers the handset unbound (above).
- A private file that breaks its rules is refused before anything is listed or written
  (`device_bindings_invalid` with `path` and `device_binding_problem`). adb that does not start
  or fails is `device_list_failed` with `adb_path`, caused by `foreign_os_error` or by
  `foreign_adb_error` with adb's exit code and text, every serial the file binds replaced by
  `[device:handset:<alias>]` and `raw_text_redacted`.
- The subcommands take the flags of their row and nothing else (Workflow #382 A1-FLAG): an
  unknown or repeated flag or a stray word is `actingctl_usage_invalid` naming it.

## Conditional handset binding

Use the installed Lab on Windows and a running Runtime that supports `runtime-client` 51.
Check `actinglab --json help devices` for the `binding_ticket` switch and
`actinglab --json help instance binding` for the separate write. If either is missing, do
not substitute `devices bind`, `devices unbind` or `instance device`: their preconditions
and recovery rules are different.

1. Ask for `devices --with-runtime --binding-ticket`. Review the complete comparison,
   including the original row and the phone to use. Only `runtime_bindings.state: matched`
   with a `binding_ticket` provides a basis for this operation. A partial reply, an absent
   ticket, `different` or `unavailable` cannot be used. Requesting a ticket without
   `--with-runtime` is a conflicting argument. A Runtime without revision 51 is
   `unavailable` for the ticket (`runtime_operation_unsupported`). Without the new switch
   the revision 50 read keeps its original shape; an ordinary listing still makes no
   Runtime connection.
2. Use the exact alias, the complete ticket and **one** explicit choice:

   | CLI | MCP |
   |---|---|
   | `actinglab instance binding <alias> --expect <ticket> --device-key <key>` | `ac_instance_binding {alias, expect, device_key}` |
   | `actinglab instance binding <alias> --expect <ticket> --unbind` | `ac_instance_binding {alias, expect, unbind: true}` |

   The source must be an existing handset with no declared device group. Its registered
   binding must match the private file. A confirmed missing file and a registration with
   no key can describe a first binding. A phone absent from USB can still be bound.
   `--unbind` requires an existing binding; it refuses an already unbound source.
   A target is an installation fingerprint from the listing, never a handle, serial, port,
   name or row number. It must identify one usable USB phone of the same system, not held
   by any other alias. Android requires state `device`; iOS requires the matching USB key
   under the installation's own secret. No caller-supplied salt or candidate root is accepted.
3. A ticket has the form `b1:<comparison>:<usb>`, two 64-digit lowercase hexadecimal digests.
   Treat the whole string as opaque. The first part binds the installation, owner epoch,
   selected configuration and settings versions, original file state and complete registry.
   The second covers the usable USB keys independently of listing handles or order. A bind
   or rebind rechecks both parts and the chosen key. Unbinding rechecks the first part and
   the exact old row without needing to enumerate phones again. A mismatch requires a fresh
   review; the Lab cannot silently substitute another ticket.

The [installer's journal and recovery rules](install-cli.md#conditional-handset-binding)
distinguish an unchanged target, an applied change, a confirmed refusal and an unresolved
request. A binding change never edits the configuration, restarts the Runtime or changes
scheduling pauses.

## Conditional handset group binding

To move a **named group**, including one with a single member, check the installed Lab's
`--json help devices` for `group_binding_ticket`, and `--json help instance group-binding`
for the group write. The ticket read and write require the same running installation with
`runtime-client` 52. Revision 51's conditional operation still handles only an ungrouped
handset. Never construct a group move from individual writes.

1. Ask for `devices --with-runtime --group-binding-ticket <group>`. The option takes the
   exact group name and cannot be combined with `--binding-ticket`. The installed root and
   salt rules of the comparison still apply. A complete match adds these two members to
   `runtime_bindings`:

   - `group`: `{device_group, system, device_key, members: [{instance_alias, instance_id}]}`.
     The key identifies the **current** phone. All members must already be bound to it on
     the same system, in both the private file and the running registry. The list is sorted
     by alias, independently of configuration order or device handles.
   - `group_binding_ticket`: `g1:<comparison>:<usb>`, two 64-digit lowercase hexadecimal
     digests. It covers the same evidence as the [single ticket](#conditional-handset-binding)
     plus the requested name and complete ordered membership. It cannot replace a `b1` ticket
     or be used for a different group.

2. Review all members and select a **different**, available USB phone of the same system
   from this listing. The installation key must identify it uniquely. A phone already
   assigned to any instance is not eligible, including one temporarily absent from USB.
3. Repeat `--member` once per member in the order shown, even if the smallest id comes last.
   Missing, extra, repeated or out-of-order ids are refused. Only the binding moves; there
   is no unbind, merge, split or change of group.

   | CLI | MCP |
   |---|---|
   | `actinglab instance group-binding <device_group> --member <instance_id> ... --expect <ticket> --device-key <key>` | `ac_instance_group_binding {device_group, member: [id, ...], expect, device_key}` |

A `different` comparison gives no ticket. On an otherwise matching comparison, an unknown,
unbound or ineligible group gives `unavailable` with `why: binding_source_invalid`.
Earlier listing or registry failures keep their own refusal or `unavailable` reason. A
Runtime without revision 52 gives `unavailable` with `why: runtime_operation_unsupported`.
Never act on a partial answer. See [group apply and recovery](install-cli.md#conditional-handset-group-binding).

## An iOS handset (Workflow #479 F-2, since 0.12.74)

[v012-register.md](v012-register.md) §1.482; the owner's rulings of 11-18 on board #479 (an
iPhone is scheduled like any instance; the release may carry `acib`; the phone's frames may be kept
in the state root); the rest are the coordinator's rulings in the work order. `acib`, the
project's iOS device bridge (`apps/acib`), is a program of its own, as adb is the Android one.
Since Workflow #479 F-3a (0.12.75, [v012-register.md](v012-register.md) §1.486) this build takes
a bound iOS handset's frames through `acib` for the read-only observations ("The capture", below);
it presses nothing on it. Since Workflow #479 IOS-APP (0.12.111) it also launches, stops and
restarts the handset's application through `acib` ("The application commands", below). Since
Workflow #479 IOS-RUN (0.12.116) it prepares, self-checks, gates, presses on and runs packs on a
bound iOS handset like any instance ("Scheduled like any instance" and the items after it, below,
which replace what the earlier items say of inertness, of the input and of a run's capture). Since
Workflow #479 IOS-ENTRY (0.12.119) a run on it first brings its application to the front with its
startup package when `acib front` does not answer it in front, alone on its device too ("The
application in front"), a run's first frame of the other orientation ends the run as a screen the
package does not know ("A portrait frame at the entry"), and a failed input open says why ("The
preparation").

- **The configuration.** `"device": {"kind": "handset", "system": "ios"}`. `system` is a closed
  pair, `android` or `ios`; absent means `android`; beside another kind, or another word, it is
  `device_config_invalid` `system_unsupported`. The manifest reports it as
  `instance.<instance id>.device_system` only for an entry that names it (no default, read at
  assembly, not settable). An iOS handset names no touch or capture backend
  (`backend_kind_unsupported`) and uses no adb: fix round 1, a member only a device reached
  through adb has (`adb_path`, `command_timeout_ms`, `maatouch_local_path`,
  `minitouch_local_path`, `push_touch_tool`, `handshake_timeout_ms`, `shutdown_timeout_ms`,
  `tap_hold_ms`) is refused, `adb_member_with_ios`, never ignored. The configuration names no path
  of `acib` (fix round 1: the member that did, which nothing read, went): the Lab runs the install
  root's `tools\acib.exe`, the one place one function names. Workflow #479 F-3a: the Runtime runs
  the same one (the contract's `acib_path`, the Lab's and the Runtime's one function), and no
  member is added (`actingd-config` stays 34). A configuration written before this slice loads
  unchanged.
- **The private row.** `{alias, system: "ios", device_key, bound_at_unix_ms, bound_via}` ("The
  private binding file", above): the key `acib` makes of the phone's identifier under the
  installation's own `secret_fingerprint_salt`, by the function the ledger fingerprints a handset's
  serial with. No identifier of the phone (UDID, serial, name) is stored, answered, recorded or
  logged by anything outside `acib`. Changing the secret orphans every iOS binding: each phone is
  bound again.
- **The Lab's `devices`.** After adb's rows come the phones `acib devices` lists, each
  `{device_key?, system: "ios", transport, bound_aliases?}`: its key under the caller's salt
  (`--key-salt`, `--key-salt-env`), else under the installation's secret, by the rule adb's rows
  have; `transport` is `acib`'s connection (`usb`, `network`, `unknown`); `bound_aliases` are the
  aliases of the iOS rows whose key is the phone's key under the secret, in the file's order
  (Workflow #479 G1; `acib` is asked for both keys in one call). An adb row names no `system`: it
  is Android, as an entry without `system` is. A salt reaches `acib` only as a variable of that
  one child's environment, under the Lab's names
  `ACTINGCOMMAND_ACIB_KEY_SALT` and `ACTINGCOMMAND_ACIB_BINDING_SALT` (never an argument, a log
  line or an answer; the caller's own `--key-salt-env` variable is not inherited by it), and `acib`
  is started as adb is: standard input from nowhere, pipes for its output and errors (register
  §1.475). Fix round 1: the call carries `acib`'s own deadline, `--timeout-ms 10000`, well under
  the installer's 30 s; the Lab waits for the child 12 s at most and reads at most 64 KiB of each
  of its streams (its errors read and dropped), and ends the child (its own) past either. When
  `acib` is not installed and the configuration the listing reads has no iOS handset, nothing is
  asked and the answer is the one of before. Otherwise a listing `acib` did not give answers adb's
  rows as before and one member, `ios_devices_unlisted` `{why}`, `why` a word of
  `ios_list_problem`: `not_installed` (no file), `not_started`, `answer_unreadable`, fix round 1's
  `no_answer_in_time` (not ended with its answer within the Lab's wait; ended), `answer_too_long`
  (more than the cap on a stream; ended) and `not_ended` (the Lab asked it to end and ending it
  failed: it may still run; fix round 2, that cause alone), fix round 2's `state_unreadable` (the
  Lab could not read whether it had ended, so it ended it, and it did end: what it answered is not
  known; a state that cannot be read and an end that then fails is `not_ended`), or
  one of `acib`'s own words for `devices` (`usbmuxd_unreachable` when Apple's device service does
  not answer, `usbmuxd_list_failed`, `deadline_passed`, `async_runtime_failed`,
  `command_line_invalid`, `key_salt_unusable`, `binding_salt_unusable`); the listing is a success.
- **`devices bind` and `unbind`.** For an alias whose configuration says `ios`, `bind` takes the
  listing's `device_key` (with the salt it was listed under, else under the secret), has `acib`
  list the phones under that salt and the secret, and writes the row with the phone's key under
  the secret; the answer is `{alias, device_key, system: "ios", restart_required: true}` (and
  `config` against a candidate). The refusals of an Android bind keep their words: an alias that is
  no handset `device_kind_unsupported`, a key no phone has `device_key_unknown`, a phone bound to
  another alias `device_bindings_invalid` `duplicate_serial` (Workflow #479 G1: to an alias
  outside the device group of the alias bound, as for Android). A handle (adb's) or an Android
  device's key for an iOS handset, and an iOS phone's key for an Android handset, are
  `device_row_unbindable` `system_mismatch` (with the adb row's handle where there is one).
  `acib` giving no list is `device_ios_list_failed` with `alias` and `ios_list_problem`; a
  configuration without the secret is `device_binding_secret_missing`. Nothing is written by a
  refusal; `unbind`, `restart_required`, the Runtime that runs and the bind against a candidate are as for
  Android.
- **The Runtime.** An iOS handset is bound when its private row is there; it is registered either
  way. Its `runtime.instance_bound` records `device` `{kind: "handset", fingerprint,
  bound_at_unix_ms, bound_via}` with the stored key as the fingerprint, as it is (it is one under
  the installation's salt), and `{kind: "handset"}` while unbound: the record of an Android
  handset's shape, so no `ledger` revision. Until the capture slice it is never available to
  policy: `session.instance.available` `false` under `source_detector` `runtime.device-system` and
  `source_snapshot_id` `device_system:ios`, bound or not, whatever its self-check says
  (`availability_source` `device_system`). Fix round 1: the host refuses every input, capture and
  application operation on it at the front of its admission (`HostShared::input`,
  `control_application_of`, a read-only observe, a capture sequence, a Lab or recovery look, a
  run's capture, a monitor's configuration), before any key table, read of its screen, ADB baseline
  or backend of its stand-in registration is looked at, denied with the operation's own failure
  code (`input_backend_open_failed`, `capture_backend_open_failed`,
  `application_backend_operation_failed`) and the cause `device_system_backend_missing` (error,
  ladder class `declaration_error`): this build has no backend for that operation on that device
  system; nothing is recorded or changed. Behind it the registry refuses the same way (the stage
  `device_system_unsupported`, the same codes and cause), the ADB baseline probe and the
  foreground query included, before anything is opened or run. Only that instance's operation
  fails. Fix round 2: the paths a person starts that would otherwise reach its stand-in
  registration are refused at their entry the same way, denied, each with its own failure code
  caused by `device_system_backend_missing`: a self-check (`SelfCheckInstance`), before its claim
  and its preparation, `input_backend_open_failed` (the code a preparation ends with at its first
  open, the input's); a drill of its recovery ladder (`DrillRecoveryLadder`, plan or device),
  `recovery_ladder_drill_unsupported` (error, exit 1), after the command's `command.rejected` and
  before any ladder is admitted, so neither a rung nor the readiness's baseline probe and
  foreground query meets the stand-in. Its pause and its resume are never refused, since one
  instance never keeps the others from being paused, held, resumed, placed or deployed (tools
  pause and resume every instance at once). An instance pause of it, a person's (`stand`) or a
  tool's hold (`quiet_or_lift`), is quiet at once: the gate closes and the stages move to
  `released` with nothing drained, waited for (a lease, a queued entry, a run or the admission
  guard: none can reach its device) or handed back and closed, so no stage fails and a hold over
  several instances that includes it is quiet as it would be without it and never lifted because
  of it. Its resume (`ResumeScheduling`), a person's or a tool's, succeeds: the pause's refusals
  are those of every instance; the pause is lifted (or held again by a `start_paused` not yet
  applied, as for every instance) and no reconnect is attempted, as the start's preparation
  attempts none: no claim, no preparation, no open. The answer is `SchedulingResumed` with a
  self-check of both sides `ok: false`, no values and no `failure_code`, the receipt's success
  code caused by `scheduling_resume_without_backend` (info), and the ledger holds one
  `device_state_observed` record of it under the pause's links (the instance's own, under fresh
  system links, when no request set the pause: [scheduling-pause.md](scheduling-pause.md), "A
  pause's life in the ledger"); nothing is answered or recorded as a failure. A fenced one
  (Workflow #403) is resumed the same way, paused or not: the pause, if one holds, is lifted, the
  answer and the record are the same, and the fence stays, because nothing can certify the
  instance again (the reconnect's preparation and its passing self-check, which every other fenced
  instance's resume runs) until this build has a backend for its device system; an inert handset
  has no way to be fenced by a run, since nothing it runs opens a session or a backend whose close
  could be left unconfirmed or whose command could fail. It is inert (fix round 1): the start's
  preparation, the idle planner and every other party that acts on an instance without a person asking skip it, so
  nothing is attempted, and no failure, ladder or stability count arises from it. What the ledger
  says of it is the availability withdrawal above, information and no failure, and the program
  facts `device.system` (`ios`) and `device.bound` (boolean), which the Lab's status shows on its
  row as `device` `{kind: "handset", system, bound}` (neither fact is recorded for an Android handset,
  whose row has the member by another read: "Unbound handset", above; an emulator's has none). Fix
  round 2, when they are written: on change, the rule every other availability
  withdrawal follows (Workflow #398 RD-1b's unbound handset, `device_link:unbound`, is the
  precedent; the device link's, the device state's and the backend self-check gate's at a start
  follow it too). The start's preparation, and the self-check gate wherever it decides again,
  writes the withdrawal of a policy instance (one the configuration's policy inputs seed; an
  instance without a seed has no availability) only when the record in effect is not already that
  withdrawal: the first start with the handset writes it once, and a restart over the same ledger
  writes none, because the fact store reloads that record from the ledger and it stays in effect
  (a person reading the ledger finds it there, written by the earlier start, and the scheduler's
  explanation reads `availability_source` `device_system` from it). The program facts are written
  when their value changes, as `device.link`'s are. The status says it at every read: its
  capability table names no backend, every row unsupported and unavailable, its source
  `device_system:ios`, its failure semantics why. No adb device-link watch or device-state read
  concerns it.
- **The capture** (Workflow #479 F-3a, since 0.12.75, `runtime-client` 13; the design
  `rd-1119/design-479-f3.md` and the coordinator's disposition of 11-19; where it differs, this
  replaces what is said above of a capture). A bound iOS handset's frame is taken from `acib` the
  way an Android device's is taken from `adb exec-out screencap -p`: one child per frame.
  - **What opens, what stays refused.** A read-only observe (`ObserveReadonly`: the Lab's frame,
    the capture of `detect-page` and `current-page`), a capture sequence (`CaptureSequence`, the
    Lab's frames) and the frames of an observation (`ObserveContainedPage`) open, and so does the
    look of a Lab operation under a lease; their observations answer `capture_backend`
    `acib_screen_capture`. An input, an application command (until IOS-APP, below), a self-check, a
    drill, a run's capture and a monitor's configuration stay refused at the front of the host's
    admission with their own
    failure codes caused by `device_system_backend_missing`, whose one cause is still "this build
    has no backend of that operation for that device system". The predicate is split: the
    capture's (`DeviceOperation::has_backend_on`) and the input's, which keeps such a handset inert
    (the start's preparation and the idle planner skip it, its policy availability stays withdrawn
    under `device_system:ios`, nothing is ever scheduled on it, and its pause and resume answer as
    above). An unbound iOS handset's capture answers what an unbound handset's does (the stage
    `device_endpoint_unbound`). The status's capability table: the frame's row
    (`EmulatorCapability::CaptureFrame`) is implemented by `acib_screen_capture`, not verified;
    every other row is unsupported and unavailable from `device_system:ios`.
  - **The child.** `<install root>\tools\acib.exe screenshot --device-key <the stored key>
    --key-salt-env ACTINGCOMMAND_ACIB_KEY_SALT --out - --via screen_capture --timeout-ms 8000`, the
    salt (the installation's own `secret_fingerprint_salt`, under which the stored key was made) a
    variable of that one child's environment, never an argument, a log line or a record; standard
    input from nowhere, pipes for its output and errors, no console window. Its errors are read and
    dropped unread; its output is read up to a line of 4 KiB and a picture of 64 MiB (the frame size
    cap of the other backends), the line then exactly `bytes` bytes, as `apps/acib/README.md`
    states. `acib`'s own deadline (8 s) is below the Runtime's wait (10 s), so a child left behind
    ends by itself. Past the wait the child is ended and its end confirmed as the `adb` runner's (a
    kill, then up to 500 ms for its exit); **a child whose end cannot be confirmed leaves the
    capture's resources unconfirmed, which fences that instance and no other**, and only a restart
    of the Runtime lifts that fence in this slice. The backend holds nothing between frames, so its
    open takes no frame and every frame is an operation's (`capture_backend_operation_failed`).
  - **The causes.** A capture that takes no frame is `capture_backend_operation_failed` (or
    `capture_backend_open_failed` when the registration knows no `acib` at all) caused by
    `capture_ios_failed`, with the existing failure records, its one cause the required
    `ios_capture_problem` and, beside it, `acib`'s own word (`acib_problem`) and stage
    (`acib_stage`) where it answered them: `ios_device_not_listed`,
    `ios_device_service_unreachable`, `ios_not_paired`, `ios_tunnel_failed`,
    `ios_screen_capture_failed`, `acib_deadline_passed`, `acib_call_refused` (words of `acib`'s),
    `acib_no_answer_in_time`, `acib_answer_incomplete`, `acib_answer_unreadable`,
    `acib_errors_unreadable`, `acib_answer_too_long`, `acib_state_unreadable`, `acib_not_ended`,
    `ios_picture_unreadable`, `ios_picture_color_space_unsupported`, `acib_missing`,
    `acib_not_started`, `acib_readers_not_started` (what the Runtime saw); never `acib`'s error
    text, its standard error, a session number or the command line. `acib`'s words map to the
    cause their step names (the vocabulary's texts in `contracts/outcome-codes/catalog.json` list
    each cause's words): `device_key_unknown`, `device_not_listed` → `ios_device_not_listed`;
    `usbmuxd_unreachable`, `usbmuxd_list_failed`, `pair_record_unreadable` →
    `ios_device_service_unreachable`; `not_paired` → `ios_not_paired`; `lockdown_unreachable`,
    `lockdown_read_failed`, `lockdown_value_unexpected`, `session_refused`, `service_refused`,
    `tunnel_failed`, `rsd_unreachable`, `rsd_handshake_failed` → `ios_tunnel_failed`;
    `service_not_listed`, `service_unreachable`, `service_handshake_failed`, `channel_refused`,
    `screenshot_failed` → `ios_screen_capture_failed`, the screen capture service or its picture
    request failed, or a service of the tunnel or the screen capture service could not be reached
    (fix round 2: `acib` answers `service_unreachable` both for the screenshot's own service and
    for a service the tunnel opens, and the Runtime cannot tell the two apart); `deadline_passed` →
    `acib_deadline_passed`; `picture_header_truncated`, `picture_header_unknown` →
    `ios_picture_unreadable`; `command_line_invalid`, `async_runtime_failed`, `key_salt_unusable`
    → `acib_call_refused`. Of the Runtime's own (fix round 1): an output that cannot be read is
    `acib_answer_unreadable`, standard error that cannot be read `acib_errors_unreadable` (the
    answer is not taken), and readers the system did not start `acib_readers_not_started`, the
    child ended at each.
  - **A refused picture request is asked again** (Workflow #503 IOS-SHOT-RETRY, since 0.12.125).
    A child that ends with its answer `screenshot_failed`, and only that word, is asked again by a
    new child, three asks in one capture at most, 200 ms and then 400 ms apart (constants of the
    build, not configuration), and not once the capture has used more than 3 s; each ask again is
    one warning line of the daemon's log, `capture_ios_retried` with `attempts` (the ask it
    starts) and `acib_problem`, naming no device. A capture that still takes no frame ends as
    above with `attempts` beside its cause when it asked more than once (3 when every ask answered
    `screenshot_failed`), and with none after one ask.
  - **The frame.** The picture is decoded and becomes an **8-bit sRGB** frame (RGB, 3 bytes a pixel),
    and no original is kept, so the store writes the 8-bit picture and the Lab and a run read the
    same bytes. Its colour space is read from the picture, never guessed: a `cICP` chunk decides
    when present (primaries 1 or 12, transfer 13, matrix 0, full range), else an `sRGB` chunk means
    sRGB; neither, or other `cICP` numbers, is `ios_picture_color_space_unsupported`. `iCCP` is not
    parsed and `eXIf` is not read. RGB of 8 or 16 bits only (else `ios_picture_unreadable`). sRGB of
    8 bits passes as it is; of 16 bits each sample `v` becomes `(v·255 + 32767) / 65535`, which maps
    every `257·k` to `k`. Primaries 12 (P3-D65): each sample to [0, 1], decoded by the sRGB curve to
    linear light, multiplied by the matrix from P3-D65 to BT.709 derived from the chromaticities
    ITU-T H.273 gives for code points 12 (R 0.680, 0.320; G 0.265, 0.690; B 0.150, 0.060; white
    0.3127, 0.3290) and 1 (R 0.640, 0.330; G 0.300, 0.600; B 0.150, 0.060; the same white), each `M`
    the RGB-to-XYZ matrix whose columns are the primaries' XYZ at luminance 1 scaled to make RGB
    (1, 1, 1) the white: `M709⁻¹ · MP3` = [1.2249401763, −0.2249401763, 0; −0.0420569547,
    1.0420569547, 0; −0.0196375546, −0.0786360456, 1.0982736001], each row summing to 1; each
    channel clipped to [0, 1], encoded by the sRGB curve and rounded to 8 bits; a neutral sample is
    the same grey in both and takes the 16-to-8 rounding exactly. No turn is made: the picture is
    passed in the orientation it comes in, so a 750×1334 picture is a frame of 750 by 1334 whose
    producer geometry is unknown (`producer_observation_absent`), as an Android screencap frame's.
  - **The black picture** (the coordinator's ruling 3 on #479 F-3). A picture whose every byte is
    zero once converted is never passed on as a frame: `capture_backend_operation_failed` caused by
    `capture_frame_all_black`, with the capture's failure records. It **closes no session, fences
    nothing and stores no picture**: the backend refuses the frame and stays open, the kernel keeps
    the session, and the next capture uses the same backend. No lock state is ever read. Fix round
    1: the kernel, the session's worker and the host's close keep the session only for a failure
    that carries that mark (`FrameRefusal`) and leaves no resource unconfirmed
    (`ExecutionKernelError::frame_refused_holding_nothing`); one that carries the mark beside an
    unconfirmed resource is an unconfirmed resource: its session is closed and its instance fenced.
    **In a run** (Workflow #479 IOS-BLACK, since 0.12.135): a wait for a page (the arrival or
    confirmation after an effect or an input, a step plan's waits, a page wait, an entry wait, the
    settled reading, a navigation hop's arrival) counts such a capture as a frame on which no
    awaited page passed and goes on in its own window after its own pause; a window it spends ends
    the wait with the wait's own code (a hop not confirmed, for a hop), and the run's failure names
    the last such capture as its cause (`caused_by`). Only the observation's own first capture
    counts so: a later sample of it, its frame after its samples and a reading's agreement frames
    after its frame that see no picture end the run as every other failure does, their error and
    class as the capture gave them. Each keeps its failure records as above; the backend opens such
    a capture made are recorded but become no self-check fact and change no policy availability (a
    preparation's own capture check is unchanged). Every other failure, and such a capture anywhere
    else in a run (a single observation before an input, a recheck, an observation window, a scan,
    a navigation's locate), ends the run as before. It takes none of the asks again of a refused
    picture request.
  - **Where `acib` is.** `<install root>\tools\acib.exe` under the install root the Runtime takes
    its adb from, by the one function the Lab's listing and binding use (`acib_path`); no
    configuration member. When the file is not there (or the Runtime runs from no install root),
    that handset's captures answer `acib_missing`; a start is not refused, and check-config says it
    as a note, `device_acib_missing` (`aliases`, `program`), never a refusal: a configuration that
    names an iOS handset passes while the program is not there. No `version` command is asked.
    Since 0.12.111 the Tools archive carries `acib.exe`, with its third-party notices
    `acib-third-party-notices.md`, both in its manifest, so an installation has it at this place.
  - **Nothing persisted changes.** No ledger record carries a capture backend's value on the
    read-only path; the run's geometry record, which names a frame's backend, is not written for an
    iOS handset, whose run capture stays refused, and (fix round 1) its check refuses
    `acib_screen_capture` as its frame's, its producer's or its observation's backend, on the
    write and on the read, until the slice that lets a run capture from such a handset, which
    removes that refusal together with the ledger revision that admits the value. So `ledger`
    stays [3, 9]; the receipts and the status carry `acib_screen_capture`, which a reader of
    `runtime-client` 12 or lower refuses.
- **The application commands** (Workflow #479 IOS-APP, since 0.12.111). A bound iOS handset's
  application command (launch, stop, restart of the configured bundle) runs one `acib` child per
  command, from the program, under the salt and through the launcher of "The capture": `acib
  launch ... --bundle <bundle> --via appservice --timeout-ms 15000` (no `--relaunch`); `acib stop
  ... --bundle <bundle> --via appservice --signal kill --timeout-ms 15000`; a restart a stop, then
  a launch, no launch after a failed stop. Since Workflow #479 IOS-APPSVC-RT (0.12.131, the
  coordinator's ruling) both take `acib`'s application service way in place of the instruments
  server's process control, through which a launched application hung on a phone some minutes
  later; the way and the signal are always named, and no setting brings the earlier way back. A
  stop is done only when its answer says the application does not run (`acib`'s looks at the
  instruments server's list after the signals); a launch's `service_*` words are the application
  service's (`ios_application_service_failed`), a stop's the instruments server's
  (`ios_instruments_server_failed`). A failure is `application_backend_operation_failed` caused by
  `application_ios_failed` (required `ios_application_problem`; `acib`'s word and stage in
  `acib_problem`, `acib_application_stage`), not fatal: that command alone fails and nothing is
  fenced, but a child whose end cannot be confirmed (`acib_not_ended`) fences that instance alone,
  as a capture's does. The capability table's three application rows are
  `acib_application_lifecycle`, not verified. Its input still has no backend, so the handset stays
  inert and unscheduled (availability withdrawn under `device_system:ios`). Since Workflow #479
  IOS-RUN (0.12.116) a stop that succeeded and a launch that succeeded after it (a restart, or the
  two commands) also settle a press not known to have ended ("The input", below).
- **Scheduled like any instance** (Workflow #479 IOS-RUN, since 0.12.116, `ledger` 12; the
  coordinator's work order `rd-1123/brief-479-ios-input.md`; where it differs, this replaces what is
  said above). A handset is inert while its device system lacks any one of three things: an input, a
  run's capture and a preparation (its self-check); until 0.12.196 a foreground gate was a fourth. An
  iOS handset has them all, so it is no longer inert: the start prepares it, its policy availability
  follows its self-check as any instance's (an earlier build's `device_system:ios` withdrawal is lifted by the
  first passing self-check, and replaced by the self-check's own when it fails), the idle planner
  and the scheduler act on it, and its pause, resume and self-check are an ordinary instance's. Its
  ADB baseline is none (a bound one has nothing to wait for), and it reports no Android foreground
  (its assigned application beside none; Workflow #479 G3: beside its own application when `acib
  front` answers `in_front` of it, "The application in front"). A key, a text
  (`input_backend_open_failed`), a monitor's configuration (`capture_backend_open_failed`) and a
  drill (`recovery_ladder_drill_unsupported`) stay refused at their entry with
  `device_system_backend_missing`. A recovery ladder's readiness reads Android's foreground, so a
  rung that waits for it ends not ready on an iOS handset (the emulator restart's, which a
  handset's profile does not hold). The capability table names `acib_touch` for the tap, long tap,
  swipe, segmented swipe and reset rows, not verified.
- **The preparation.** Its input's open is one read-only `acib hid-probe --device-key <key>
  --key-salt-env ACTINGCOMMAND_ACIB_KEY_SALT --wait-ms 4000 --timeout-ms 10000` (the Runtime waits
  12 s): it passes when the display service and the HID service answer and the HID service lists
  the main touchscreen (Workflow #479 IOS-PROBE, 0.12.118: the line's `hid_surfaces.touchscreen`,
  where `acib` writes it; 0.12.116 and 0.12.117 read `touchscreen` at the top of the line, which
  `acib` never wrote, so the input of no real phone opened: `input_backend_open_failed`, the
  instance unavailable by its self-check); its open report names `acib_touch` with its input
  check passed. A probe that fails is the open's failure, `input_backend_open_failed` caused by
  `input_ios_failed` with its one cause `ios_input_problem` and, beside it, `acib`'s own word
  (`acib_problem`) where it answered one ("The input"); never `acib`'s error text, its command line
  or the salt. Workflow #437 GROUP-PROBE (0.12.136; the coordinator's rulings of 12-05): when the
  probe's line names no `problem` and one of its three parts (`media_support`, `stream_status`,
  `hid_surfaces`, in that order) is not `answered`, the first such part rides beside the cause as
  `acib_probe_part` in `acib`'s own words, `<part>:<outcome>` or `<part>:<outcome>:<error_kind>`
  (`stream_status:no_answer`, `media_support:failed:device_refused`); a word `acib` does not answer
  is not carried. It is a diagnosis only: the cause (`ios_touch_service_failed` for a tunnel built
  and a service that did not answer), the open's verdict and everything after it are unchanged.
  Workflow #479 IOS-INPUT (0.12.136; the coordinator's rulings of 12-05): such a probe, and only
  such a one (`ios_touch_service_failed` with no `acib_problem`), is asked again by a new child,
  three asks in one open at most, 200 ms and then 400 ms apart, and not once the open has used more
  than 3 s, so that the probe (at most 3.4 s and one more wait of 12 s) and the first frame (at most
  13.4 s) stay within `CONNECTION_PREPARATION_WAIT_MS`; each ask again is one `input_ios_retried`
  ("The input"). Every other failure of the probe ends the open at once; one that still fails ends
  with the last ask's cause and part.
  Workflow #479 IOS-ENTRY (0.12.119): a preparation (the start's, a resume's, a
  self-check's) whose input open failed so writes that failure as its own `runtime.failed` record
  (stage `connection_preparation`) beside its `instance_preparation_finished`, whose outcome stays
  the bare code, as a preparation does for a paired open refused for want of an application index;
  until 0.12.118 only the bare code was recorded, and what `acib` said could not be found. Its
  capture's first frame is the capture check and, as its open reached nothing, its connection's
  too: a first frame that passes its check passes the capture open report's `connection`, so the
  capture entry of the self-check passes as an Android handset's does. Nothing touches the screen.
- **The orientation before an input** (since 0.12.196; the owner's decision of 12-24 that an input is
  no longer refused by the application in front; the coordinator's rulings of 12-25 on the foreground
  gate, ruling 2). Before every coordinate input (a tap, a long tap, a swipe, a drag) the host runs one
  read-only `acib orientation --device-key <key> --key-salt-env ACTINGCOMMAND_ACIB_KEY_SALT --via
  springboard --timeout-ms 8000` (the Runtime waits 10 s): that one reader, which builds no tunnel. What
  is in front is not asked. An orientation of the shape of the frame the input was decided on
  (`landscape_right` or `landscape_left` for one wider than it is high, else `portrait`) is that
  input's, and its touch is sent in it. One of the other shape is `capture_frame_stale` with
  `ios_front_mismatch` `ios_orientation_differs`: the frame is no longer the phone's screen (the home
  screen is upright, a landscape game is not). An orientation that could not be read, or upside down on
  a portrait frame, which `acib`'s touch does not take, is `input_ios_failed` with `ios_input_problem`
  `ios_front_unread` and why in `ios_front_problem` (and `acib_problem`). Each denies the input before
  its intent: `command.rejected`, effect `not_performed`, nothing sent; a child whose end cannot be
  confirmed fences that instance. A coordinate input that names no frame is denied before the read,
  `input_ios_frame_required`; actinglab captures one first on an instance whose table names
  `acib_touch`, as on the emulator's own input.
- **What follows from it.** An input goes to whatever is in front when the interface is turned as the
  frame, as on every other device since 0.12.185: another application in the game's orientation takes
  the tap, and the ledger records it. A package run finds it by its pages: a frame that shows another
  application matches none of them, so the run stops there and presses nothing
  (`contained_task_page_unknown`); the application step and the switch before a run bring the game back.
  **The exception** is another server's client of the same game, whose screens are alike: its frames may
  match the run's pages, and the run then presses in it, on that client's account. No check of an input
  tells the two apart. What is left is the switch before the run, which stops the other members of the
  device's group unless it reads this one in front, and the ledger, which records every input
  (`input.intent` with its instance, its run and the frame it was decided on), so that what was pressed
  can be gone through afterwards. A screen no page is recognised on is not pressed unless the phone says
  that the application is in front ("The application in front").
  Until 0.12.196 a foreground gate asked `acib front` here instead and denied such an input
  `application_not_foreground` or `application_foreground_unknown`; an input refused so is of an older
  record.
- **A portrait frame at the entry** (Workflow #479 IOS-ENTRY, since 0.12.119; the coordinator's
  ruling on the work order `rd-1123/brief-479-ios-entry.md`). A run's first frame that the frame
  gate refuses because it is of the other orientation than the run's package
  (`display_map_unresolved` with `display_problem` `orientation_mismatch` at stage
  `display_map_build`, [display-adapter.md](display-adapter.md) section 2.1), before the run's main
  package started (no entry fact says it started, and no application entry's effect ran before
  that frame, as a startup run's restart does), shows no page of the game: on a phone that is the
  application not in front in its orientation (the home screen, another application, the game still
  starting in portrait). So on an iOS handset such a run ends with `contained_task_page_unknown`, the
  gate's refusal kept whole as its cause (`caused_by`: `display_map_unresolved` with its
  `display_problem`, `stage` and sizes), and is then what any run that met a screen its package
  does not know is: at its entry (a prerequisite chain's or a page graph's entry check, a home
  entry's preflight) a failure at the entry, which blocks the instance and climbs the block's
  recovery, the handset's profile's return home and application restart
  ([policy-suspension.md](policy-suspension.md), "A failure at the entry"); elsewhere (a fact
  refresh's run, which checks no entry) the `pack_logic` trigger's ladder at its lease end. Until
  0.12.118 such a run ended `display_map_unresolved` (class `declaration_error`), which no trigger
  takes, so each task only failed and the next one was dispatched. Since 0.12.205 (Workflow #522) a
  run on any other handset ends so too, but for one the host starts itself, a ladder's rung among
  them, whose climb goes on to its next rung at once, and for a person's on an instance whose rule is
  `calibrated`, which ends with the refusal itself ([display-adapter.md](display-adapter.md)
  section 15, "A first frame that gives no factor"); and on every handset the run's entry check,
  where it asked for that frame, is recorded as one that matched no page, closed with that failure.
  Only that refusal of a run's
  first frame on a handset changes: another `display_problem`, a later frame, a run whose main
  package started (a frame after an application entry's own start included, which the arrival
  wait after a `launch` or a `restart` takes as a frame that did not confirm the step,
  [display-adapter.md](display-adapter.md) section 8) and every other instance end as before,
  their records unchanged; the frame's
  geometry record (`task.geometry_observed`) is written as before and no recheck is added.
- **The application in front** (Workflow #479 G3, 0.12.116; the coordinator's work order
  `rd-1123/brief-479-ios-group-g3g7.md`). Wherever the Runtime asks which application is in front
  of an iOS handset without a frame (the switch before a run of a device group's member and,
  Workflow #479 IOS-ENTRY since 0.12.119, of an iOS handset alone on its device, the start
  of a member's application and the ladder's application restart rung before it, the idle action's
  check), it asks `acib front` (`--device-key <key> --key-salt-env ACTINGCOMMAND_ACIB_KEY_SALT
  --bundle <bundle> --expect <shape> --timeout-ms 8000`, the Runtime waiting 10 s;
  `apps/acib/README.md`, "Is it in front") of the configured bundle: once with `--expect landscape`,
  and once more with `--expect portrait` only when the first answers `not_in_front`
  with `orientation_differs`. `in_front` is the handset's own application in front; every other
  answer (`not_in_front`, `unknown`, a press not known to have ended, no `acib`) is no application
  in front, so the switch stops every other member and runs the member's startup package, as when
  an Android device reports no member's package in front ([device-group.md](device-group.md), "The
  switch before a run"). Since 0.12.205 the ladder's return-home rung asks it too, and tells two of
  them apart: `not_in_front` with `not_installed`, `not_running` or `suspended` says that the
  application is not in front; any other but `in_front` says nothing
  ([emulator-control.md](emulator-control.md), "Rungs", `return_home`). A child whose end cannot be
  confirmed fails the read as an ADB failure
  does (the switch's step `foreground_read`, the instance fenced). It leaves no reading for an
  input, which reads its own orientation. `in_front` does not rule out that the application left the
  front within the last second (seen on a phone: the application just left still says `Running` for
  about a second): a read in that second may take the member as in front and skip the switch; the
  run then meets frames of another application, matches none of its pages and presses nothing, but for
  another server's client of the same game: its frames may match, and the whole run may go on in it,
  which only the ledger's records of its inputs show ("What follows from it"). A run
  before it presses by itself on a screen no page is recognised on asks it too,
  once, for the frame's shape alone; without an answer it presses nothing there
  ([contained-page-observation.md](contained-page-observation.md), "A screen no page is recognised
  on").
- **The input.** One child per input, from the program, under the salt and through the launcher of
  "The capture": `acib tap`, `long-tap`, `swipe` or `drag` with `--frame <W>x<H> --orientation
  <o>` (the frame and the orientation read for this very input, taken once: without that
  reading nothing is sent, `ios_front_unread`) and the gesture's own flags (a segmented drag is one
  `drag`: the vertical brake's and the pause and brake's points with their pause at the second
  point, the path's with its corner hold at every inner point; fix round 2: `acib drag` takes 2 to
  32 points, as many as the Runtime's path drag sends); the reset is one `acib release`.
  `acib`'s own deadline is the gesture's length, 6 s for what comes before the press (3 s for a
  gesture of a person's window, since 0.12.205, which goes over USB alone with the read before it:
  `--usb-only`, [live-view.md](live-view.md), "An iPhone's window") and the 3 s
  `acib` keeps to end it; the Runtime waits 2 s longer and **never ends a touching child before
  that wait**, whatever its streams do, so it ends no gesture `acib` is still within. A failure is
  `input_backend_operation_failed` (`input_backend_open_failed` for the probe) caused by
  `input_ios_failed`, its one cause `ios_input_problem`. **A gesture whose child ended without an
  answer saying it pressed nothing or lifted its press** (killed, crashed, ended past the wait,
  unreadable, `release_failed`) has an unknown result (its effect indeterminate), and the phone
  may still hold a finger down: every later coordinate input of the handset is denied before its
  intent, `input_ios_press_unsettled`, nothing asked or sent, until its application was stopped and then
  launched again through the Runtime; an `acib release` does not lift it (on a phone it stopped the
  stream and left the press). Fix round 2: such a gesture is followed at once by one `acib release`
  within its own deadline and wait, as the reset's, which stops the screen's stream a killed child
  leaves on the phone; neither its success nor its failure changes the input's result or lifts the
  unsettled press, and its failure is kept beside the input's as that cause's `cleanup` link
  (`input_ios_failed` with the release's own `ios_input_problem`). None follows while the
  gesture's child may still run (its end not confirmed, `acib_not_ended`). A child whose state no
  look could read until the wait passed is ended then and is `acib_state_unreadable`. The unsettled
  press is the Runtime's own state, in memory, and a restart of the Runtime forgets it. A child whose
  end cannot be confirmed fences that instance alone. No
  hardware button (power and lock among them), keyboard, scroll, edge gesture or text is ever
  sent: `acib` has no command for one.
- **An ask that pressed nothing is asked again** (Workflow #479 IOS-INPUT, since 0.12.136; the
  coordinator's rulings of 12-05), except a gesture of a person's window (since 0.12.205), which
  buys one ask ([live-view.md](live-view.md), "An iPhone's window"). A gesture's ask pressed nothing when its answer names a word of a
  step before the press and its line names no `gesture` or one whose `pressed` is false: the
  causes `ios_device_not_listed`, `ios_device_service_unreachable`, `ios_not_paired`,
  `ios_tunnel_failed`, `ios_touch_service_failed`, `ios_touchscreen_not_listed`,
  `ios_stream_start_failed`, `ios_hid_surfaces_failed`, `ios_clearing_failed` (the clearing lifts
  and presses nothing), `ios_no_time_left`, `acib_deadline_passed` (`apps/acib/README.md`,
  "Deadlines": of a touch, only before the stream) and `acib_call_refused`; or when the system could
  not start its child (`acib_not_started`). Such an ask is asked again by a new child of the same
  command, on the frame and orientation read for that input (taken once), three asks in
  one input at most, 200 ms and then 400 ms apart (constants of the build, not configuration), and
  not once the input has used more than the wait of a gesture of no length (11 s). Fix round 1 (the
  coordinator's rulings of 12-05): that reading was taken before the first ask, so after the wait and
  before each ask again the orientation is read once more as before the input (since 0.12.196 `acib
  orientation`, until then `acib front`), which leaves no reading for another input; only the same
  orientation asks again. Any other answer (the other shape, the other side, one not read) or any
  mishap of that read ends the input with the last ask's failure, its code and cause unchanged, and
  nothing more is written; a read whose child's end
  cannot be confirmed leaves its resources unconfirmed beside that failure, and the instance is
  fenced as for the read before the input. The 11 s is judged before that read, whose time is the
  input's: a tap with its asks again ends within 32.45 s (the 11 s, the 400 ms wait, the read's
  10 s and the last ask's 11.05 s), and the release after a last ask whose press is not known adds
  its own wait (11 s) as before. The kernel and the host see one input and one result (one intent,
  one completion, the frames after it newer than its last ask). Each ask again is one warning line of
  the daemon's log, `input_ios_retried` with `attempts` (the ask it starts) and the failed ask's
  `ios_input_problem` (with its `acib_problem`), naming no device; nothing is recorded in the
  ledger. An ask again that is done makes the input done; an input whose last ask fails ends as
  above with that ask's cause. An ask whose press is not known to have ended or was made
  (`ios_gesture_cut`, `ios_release_failed`, `ios_stream_stop_failed`, and every other way the
  Runtime saw of a child) is never asked again, and its handling is unchanged; a refusal before
  any child, and a reset, are not asked again.
- **A run's frames** (`ledger` 12). A run captures through `acib` as the observations do, and each
  frame carries its geometry: the picture is its display, whole and untransformed, in the
  orientation the interface shows (a landscape application in front gives a landscape picture,
  never turned), its source `{kind: "acib_screenshot", shape}` and its rotation by its shape alone
  (`picture_shape`: `r0` for a portrait picture, `r90` for a landscape one, whichever side the phone
  was turned to). F-3a's refusal of `acib_screen_capture` in a geometry record is gone with this
  revision; a reader of `ledger` 11 or lower refuses such a record.
- **The safe area.** An iOS handset's configuration entry takes `display_safe_area.model` as any
  instance's does ([display-adapter.md](display-adapter.md), section 9). A run whose game's display
  declaration measures on the safe area needs one: without it a handset's frame has no insets and
  the run ends `contained_task_geometry_unavailable` (`safe_area_unavailable`). A phone without a
  notch declares a model whose forms give 0 on every side, one form for each display size and
  rotation its pictures come in: its portrait picture at `r0` and its landscape picture at `r90`
  (for a 750 x 1334 screen, `{"display": {"width": 750, "height": 1334}, "rotation": "r0"}` and
  `{"display": {"width": 1334, "height": 750}, "rotation": "r90"}`). A phone with a notch can only
  declare landscape insets that hold on both sides (the notch's width left and right), since its
  pictures do not tell which side it is turned to.
- **Its application in the game's table** (Workflow #479 APP-SYS, since 0.12.116). The bundle an
  iOS handset's commands name is its configuration's `application_id`, as every instance's. A game
  root's `applications.json` may declare a server's iOS identifier apart from its Android one
  (`system_application_ids`, [resource-declarations.md](resource-declarations.md), "The
  applications table"); where the Runtime compares an instance's application with the one its
  game declares (the idle action's `close_app`), it takes the row of the instance's device system,
  `ios` for an iOS handset, and the server's `application_id` when no such row is written.

## Later slices

- RD-1c: done, "Choosing a device" above.
- RD-2: the device link (`device.link`, `device_link:<state>` for the other link states).
- Wireless (`transport: tcp`): reserved; identity stays the serial (`ro.serialno`), and neither
  label nor fingerprint holds an address.

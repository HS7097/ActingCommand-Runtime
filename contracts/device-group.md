# Device groups: several applications on one device (MAPP, not built yet)

Workflow #437 MAPP-C (contracts only; [v012-register.md](v012-register.md) §1.323). **Every rule of
this file is (MAPP, not built yet)** unless its section names MAPP-1 ([v012-register.md](v012-register.md)
§1.328, Runtime 0.12.56), MAPP-1b (§1.330, Runtime 0.12.57), MAPP-2a (§1.342, Runtime 0.12.59),
MAPP-2b (§1.353, Runtime 0.12.60), MAPP-2d (§1.360, Runtime 0.12.60), ORD-1c (§1.373, Runtime
0.12.60) or G1 (§1.433, Runtime 0.12.67):
no code, key, code, value key or word named here exists until the code slices of §1.323 build it,
and every code, value key and vocabulary word below is proposed but those MAPP-1 registers:
`device_group`, `instance.<instance id>.device_group`, `device_group_config_invalid` with the
vocabulary `device_group_problem`, `device_group_assembled`, `device_group_waiting` with the
vocabulary `device_group_wait`, (MAPP-1b) `device_group_action_refused`, (MAPP-2a)
`application_switch_failed` with the vocabulary `application_switch_step`, (MAPP-2b) the key
`scheduling.device_group.switch_failure_cooldown_ms` and the optional value `failure_code` of
`dispatch_instance_cooldown`, (MAPP-2d) the word `lease_renewal` of
`application_switch_step`, (ORD-1c) the key `scheduling.device_group.max_queue_wait_ms`, and (G1)
the code `device_held_for_member_close` and the word `close_unconfirmed` of `device_group_wait`. The
coordinator cut
MAPP-1 in two: MAPP-1a (§1.328) builds the configuration form and its checks, the refusal of every
group of several, the member → device key map, the scheduler keyed by device and the evaluator's
one pick per device; MAPP-1b (§1.330) builds the host's worker, occupancy, admission guard and
pause per device, the gates of the group, the session rule, the refusals of device-level actions
and a chain handover's successor before the device's other members. The player hold's own
acquire, release and second-hold refusal are not built (the player hold itself is not built yet,
Workflow #429 R-7b). The coordinator cut MAPP-2 in two as well: MAPP-2a (§1.342, built in Runtime
0.12.59) builds the switch's parts (another member's stop under the device's key, the member's
startup run on the borrowed key, the stopped member's page forgotten), their one entry and its
code, with no caller in the Runtime; MAPP-2b (§1.353, built in Runtime 0.12.60) calls the switch
from the run paths, takes its time out of the run's clock, settles a run with its failure, adds
the member's switch cooldown and its key, and sized a member's dispatch lease for the switch and
the run ("The switch before a run"); MAPP-2d (§1.360, built in Runtime 0.12.60) replaces that
lease: a member's dispatch is granted an instance alone's lease, the switch runs inside it, and
the run renews its lease after the switch's startup run ("The key's time"). The load still
refuses every group of several, so no root reaches any of it. The other contracts point here
instead of repeating the rules.

The owner settled the direction on 2026-11-11 (board #437): one device may hold several applications
that the scheduler serves in turn; one application is in front at any time; one device has one
queue, and a task of another application that comes due waits in it even where waiting loses some
yield; a task package that is running is never interrupted; the queue's order is by weight and by
time; and 「切换到另一个应用时，原先的应用直接杀掉就行」, starting and killing by package name through
ADB. Everything else in this file is the coordinator's rulings of 11-11 and its answers of 11-12 to
the fourteen questions of §1.323, written as the code allows them, not her words. Those questions
are settled; each answer stands in the section it belongs to, and §1.323 lists them.

MAPP-1c ([v012-register.md](v012-register.md) §1.350, built in Runtime 0.12.60) closes the two
cases in which a member's session stayed open after a keyless observation ("The session close of
a keyless observation"; "Device-level actions", rows 7 and 15) and keys the device's queue-order
lock by the device. MAPP-1d ([v012-register.md](v012-register.md) §1.359, built in Runtime
0.12.60) closes the three gaps MAPP-1c's review found and listed as open: the monitor's probe
("The monitor's probe in a device group"; row 15), the hand-over at a lapsed run lease's expiry
(row 7) and the queue's grant judged by one member's gate ("One queue, one worker, one lease per
device"). What a section says of MAPP-1c and MAPP-1d is built. G1 ([v012-register.md](v012-register.md)
§1.433, built in Runtime 0.12.67) closes the two items "Release." still listed: an unconfirmed
close of one member holds the device for it until its fence is lifted ("A failure stays where it
belongs"; row 7), and a member's own performance wait leaves the device's queue to the other
members ("One queue, one worker, one lease per device"); the load still refuses every group of
several.

## Words (MAPP, not built yet)

- **Device**: one emulator of the emulator manager, or one handset: what one ADB endpoint reaches.
  An emulator is its port, a handset its serial ([device-binding.md](device-binding.md), "Identity,
  label and fingerprint").
- **Instance**: today's instance entry, unchanged: one application on one device, with its own
  alias, instance id, `application_id`, policy identity (its `policy.facts.instances[]` row, one
  game and one server), facts, counters, pause, hold and history.
- **Device group**: the instances that declare the same device. Every instance is in exactly one
  group; an instance that declares none is a group of one. **Member**: an instance of a group.
  **The member in front**: the member whose `application_id` the device reports in the foreground.
- Nothing a person reads calls an instance an account. (An account is the login of one
  application; the Runtime does not model it.) How the console and the command line show a device
  with its applications is a later slice ("Later slices").

## The configuration form (MAPP-1, built)

An `instances[]` entry takes one optional member, `device_group` (`actingd-config` revision 29,
in force from Runtime 0.12.56: [component-interfaces.md](component-interfaces.md), row 29 and
"Planned: Workflow #437 MAPP"):

```json
{"alias": "neutral.a", "instance_id": "instance_<32 hex>",
 "application_id": "com.example.fixture.a", "instance_index": 2,
 "touch_backend": "adb_shell_input", "capture_backend": "adb",
 "startup_package": {"package": "packages/neutral-a-startup.zip"},
 "idle": {"action": "none"}, "recovery_ladder_profile": "handset",
 "device_group": "device.one"}
```

- `device_group` is a name of 1 to 64 bytes under the alias rules (`validate_alias`,
  `crates/runtime-host/src/provider.rs`); any other value is refused with `name_invalid` (below).
  It names no device value: no serial, no port, no index.
  Entries that name the same value are one group. The scheduler treats a named group of one
  like an entry without a group. For a [conditional handset group binding](device-binding.md#conditional-handset-group-binding)
  the name matters even with one member: confirm the entire group, never just an alias.
- It is read once at assembly and is not settable. The manifest reports it as the row
  `instance.<instance id>.device_group` (section `instance`, not settable, read at assembly), as it
  reports `device_kind`. An entry without the member has no such row.
- **Why a member of the entry.** The entry already holds everything else of the instance, its
  device keys included. It denies unknown members (`InstanceConfig`,
  `apps/actingd/src/config.rs:1036-1169`, `#[serde(deny_unknown_fields)]` at 1037), so every build
  before revision 29 refuses the file with `config_decode_failed` (config.rs:1476) at check-config
  and at start. A top-level section would be refused just as well (the file denies unknown
  members), but it would be a second list of aliases that must be kept equal to the entries.

**A group of several** (two or more entries with one `device_group`) is assembled only when every
rule below holds. Each broken rule refuses the configuration at stage `assemble`, in check-config
and at start alike, with `device_group_config_invalid`. That code is registered (MAPP-1): error,
ladder class `none`, owner `actingd`. Its values are `aliases` (the entries concerned), `config_key`
(the member that breaks the rule) and `device_group_problem` (a registered vocabulary). MAPP-1
checks the name first, on every entry that names a group (`name_invalid`), then the kind rule
(`fixture_member`) before `device_mismatch`, then the table's order
([v012-register.md](v012-register.md) §1.328, points 1 and 4). Workflow #479 G1 (0.12.115)
removed the kind rule `handset_member`: a handset is a member like any entry, named by the device
the private binding file binds it to.

| Rule | `config_key` | `device_group_problem` |
|---|---|---|
| Every entry that names `device_group` names it by a name of 1 to 64 bytes under the alias rules: not empty, at most 64 bytes, no control character. It applies to a group of one too, and `aliases` is the entry: its alias is right, its member is not | `device_group` | `name_invalid` |
| Every member names the same device by the same key with the same value: all the same `instance_index`, all the same `instance_name`, or all the same `host` and `port` (and the same `serial` when one is named). check-config never runs discovery ([actingd-check-config.md](actingd-check-config.md), "Discovery-bound instances"), so it cannot prove that an index and a name reach one emulator. Workflow #479 G1 (0.12.115): a handset member (`device.kind` `handset`) names its device by the private binding file's row ([device-binding.md](device-binding.md), "The private binding file"): all the members are bound to one device (one serial, or one iOS device key), or none is bound. Members bound to different devices, some bound and some not, and a handset beside an entry of another kind are refused on `device` | the key that differs; `device` for a handset | `device_mismatch` |
| No member is a fixture entry | `fixture_backend` | `fixture_member` |
| Every member has its own `application_id` under its own Android user: Workflow #515 T3, two members of one `application_id` are refused only when their `android_user_id` (`0` when an entry names none) is the same too. The kill and the switch tell members apart by package name and, on an Android handset, by its Android user ("Identity on the device") | `application_id` | `application_shared` |
| Every member declares a `startup_package`. The switch reaches the member's home only through it ("The switch before a run") | `startup_package` | `startup_package_missing` |
| No member turns on a device-level action that slice 1 does not make group-aware ("Device-level actions"): `start_emulator` `true`; an `idle.action` in effect other than `none` and (Workflow #526 A3a, `actingd-config` revision 58) `return_home` (the defaults file's `close_app` included, so a member names `none` or `return_home`); a ladder profile in effect whose rungs hold `emulator_restart`. The profile in effect is the member's `recovery_ladder_profile`, else its kind's profile, else the section's `rungs` ([emulator-control.md](emulator-control.md), "Ladder profiles"). An emulator names no profile by default and climbs the section's `rungs`, which hold that rung, so a member names a profile without it: the neutrally named profile MAPP-1 adds to the defaults file's `recovery_ladder.profiles` (a value of that existing key, with no `emulator_restart`; its name is MAPP-1's), or the defaults file's `handset` (`return_home`, `application_restart`). Under the default `rules.start_beyond_profile` `exhaust`, a trigger that starts beyond it (`navigation_exhausted`, start rung 3) ends `exhausted`, as on a handset | `start_emulator`, `idle.action`, `recovery_ladder_profile` | `device_action_unsupported` |

Workflow #526 rest here (since 0.12.193, `actingd-config` revision 70): at most one member of a group
has `idle.rest_device_here` `true` ("The member the device rests on"). This one is no rule of the
table: a second is refused by the whole-instance check, in check-config, at start and with an
instruction alike, `config_value_invalid` with `config_value_problem` `section_check` on that
member's key; and so is the one, on its key too, while `device_state.in_use_gate` is `true`. That gate
reads the application a move uncovers as somebody's, and holds every member of the device for it: with
nobody there to close it, the device would do no work any more.

A member's setting that conflicts with its group is refused, never overridden: the file is
corrected by a person (fail loud).

**Until the slice "order within one device"** ("Later slices", "Release"), a build refuses every
group of several at stage `assemble`, in check-config and at start alike, with
`device_group_config_invalid`, `config_key` `device_group` and `device_group_problem`
`several_members_unsupported` (MAPP-1). It is checked after the rules of the table, so a group
that breaks one of them is refused with that rule's problem first. A group of one is accepted. The
slice that builds the order within one device removes this refusal. Workflow #479 G7 (0.12.116;
the coordinator's work order `rd-1123/brief-479-ios-group-g3g7.md`): a group of several whose
members are all handsets the private binding file binds to one iOS device is accepted, its members
read in front by `acib front` ([device-binding.md](device-binding.md), "The application in
front"); every other group of several (emulators, Android handsets, unbound handsets) is still
refused so, and a group of mixed kinds is `device_mismatch` first. Workflow #437 AG-1 (since
0.12.135; the coordinator's rulings of 12-05): a group whose members are all handsets bound to one
device of either system is accepted, so one of Android handsets bound to one serial too ("Handsets
of one Android device"); a group of emulators or of unbound handsets stays refused so, and a group
of Android and iOS handsets is `device_mismatch` first.

While the Runtime runs, an instruction that would break the table's last rule on a member of a
group of several is refused by the whole-instance check: `config_value_invalid` with
`config_value_problem` `section_check` on the key ([runtime-config.md](runtime-config.md),
"`ConfigureSettings`"). The keys are `instance.<id>.start_emulator`, `instance.<id>.idle.action`,
the section's `idle.action` where a member takes it, `instance.<id>.recovery_ladder_profile`, and
the `recovery_ladder` profile a member climbs by. Since Workflow #526 A3a an instruction of
`return_home` on either `idle.action` key passes, as one of `none` does.

**Undeclared sharing.** Today nothing refuses two entries on one device. The registry refuses only
a duplicate alias and a duplicate instance id (`crates/runtime-host/src/provider.rs:1161-1186`).
The start's discovery resolves every deferred entry and keeps one alias per discovered index
(`apps/actingd/src/config/provider_startup.rs:105-120`, `bound.insert` overwrites). One worker is
created per registered instance (`crates/runtime-host/src/host/host_claims.rs:117-143`). So an
older build given two entries on one emulator registers both and drives the device from two
workers.

From MAPP on, two or more entries that are not one group and name the same device are refused with
`device_group_config_invalid`, `device_group_problem` `undeclared_shared_device`, and `config_key`
the shared key. The check runs in two places:

- **At assembly and in check-config**, when the entries name the same `instance_index`,
  `instance_name`, `serial`, or `host` and `port`. An explicit entry that names a `serial` is
  addressed by it, and its `host` and `port` are the daemon's defaults when it names none: two
  explicit entries are one device when both name the same serial, or when neither names a
  serial and their `host` and `port` are equal; a serial beside another serial or beside an
  endpoint proves no sharing ([v012-register.md](v012-register.md) §1.328, point 10).
- **At start, after the discovery**, when entries of different groups resolve to the same
  discovered index or ADB port: an explicit `HOST:PORT` beside a discovery-bound entry, or an index
  and a name of one emulator. An explicit entry that names a `serial` is left out of this
  comparison (its endpoint may be the daemon's default, the first emulator's port). It is
  recorded as every discovery refusal is, as a Provider startup failure
  ([provider-startup.md](provider-startup.md)).

Handsets were covered by the private binding file, which refused one serial bound to two aliases.
Since Workflow #479 G1 (0.12.115) the file may bind one device to several aliases, and the
assembly compares handsets by the device it binds each to: two handsets outside one group bound to
one device are refused `undeclared_shared_device` with `config_key` `device`; a device the file
binds to an alias no handset of the configuration has is refused as before
(`device_binding_file_invalid` `duplicate_serial`, [device-binding.md](device-binding.md), "The
private binding file").
This refusal is the one difference a configuration without `device_group` can see, and only a
configuration that drives one device from two workers today meets it. Before MAPP-1 ships, the
production configuration files are read, read only, for two entries that name one device, so that
no production root meets the refusal at its start unannounced.

**What check-config and the start print.**

- check-config: the `instances[]` report row of a member that names `device_group` carries
  `device_group`, the name. A row of an entry without it is as today.
- The start: one daemon line per group of several, `device_group_assembled` (MAPP-1; info;
  values `aliases`, `device_label`, the latter the `HOST:PORT` the first member is bound to and
  absent while that endpoint is pending, and for a group of handsets, whose endpoint is a stand-in
  that names no device, Workflow #479 G7). It goes to the daemon log only, and nothing new is
  recorded in the ledger: each member records its own `runtime.instance_bound`, with the same
  endpoint.
- A group of one prints nothing new.

## A group of one is today (MAPP-1)

**The rule the code slices are tested against.** With no entry declaring a shared device, every
decision, every record, every key and every byte the Runtime persists is what it is today, and no
data is migrated. It holds because:

- The group is derived from the file at assembly ("Derived, never stored") and is the member
  alone. Its device key is the member's own instance id, so every map keyed by the device key has
  today's keys and values ("One queue, one worker, one lease per device").
- The new reason (`device_group_waiting`), the switch and its cooldown exist only when another
  member has the device, which a group of one never has (since Workflow #479 IOS-ENTRY, 0.12.119,
  but the switch and its cooldown of an iOS handset, "An iOS handset alone" below; since
  SWITCH-LONE, 0.12.146, those of an instance alone that declares a startup package, "An instance
  alone that declares a startup package" below). The group
  rules of the form apply only to a group of several, but the name's (`name_invalid`), which a
  file without `device_group` never meets.
- No record type, payload member, phase word, fact key, tag or closed vocabulary of the ledger is
  added ("Interfaces").
- A file without `device_group` keeps its revision (28 or lower). check-config's report and the
  manifest gain nothing for it but the switch cooldown's key (below). The worker thread keeps its
  name, `actingd-instance-<alias>`.
- The owner journal's active instances are the same ids (`protected_instance_ids`,
  `crates/scheduler/src/lib.rs:2585-2593`, written by `persist_active_instances`,
  `crates/runtime-host/src/host/lease.rs:3242-3247`).

There are three exceptions:

- the refusal of undeclared sharing above;
- the switch cooldown's key `scheduling.device_group.switch_failure_cooldown_ms` ("The switch
  before a run"). From MAPP-2b (Runtime 0.12.60) on, like every key of the `scheduling` section,
  it is a row of the manifest and of the program fact `config.parameters.scheduling` on every
  root, with its default ([runtime-config.md](runtime-config.md), "The `scheduling` section").
  Nothing a group of one does reads it, but an iOS handset's failed switch (since 0.12.119, "An
  iOS handset alone" below) and the failed switch of an instance alone that declares a startup
  package (since 0.12.146, "An instance alone that declares a startup package" below);
- the defaults file's ladder profile `without_emulator_restart` (MAPP-1, "The configuration
  form"), a member of the default of `recovery_ladder.profiles`. On a root whose file and
  instructions leave that key at its default (a profile set the file names replaces the default
  whole), three things change, and only these: the value of the manifest's row
  `recovery_ladder.profiles`, which gains the profile; the program fact
  `config.parameters.recovery_ladder`, which carries that row; and the ladder's configuration
  digest, `config_digest` of `recovery_ladder_started`, the SHA-256 of the section's values in
  effect ([runtime-config.md](runtime-config.md), "The recovery ladder section"). A root whose
  instruction set the key keeps the instruction's value, and its start notes
  `config_override_base_changed` on the key, as for any default that changed under an
  instruction. Nothing climbs by the profile unless an entry names it
  (`instance.<id>.recovery_ladder_profile`): the defaults' `kind_profiles` do not name it, so
  every ladder climbs the rungs it climbs today.

**An iOS handset alone (Workflow #479 IOS-ENTRY, since 0.12.119; the coordinator's work order
`rd-1123/brief-479-ios-entry.md` and rulings).** Until 0.12.118 this section said "a group of one
never makes a switch", and so nothing ever started a handset's application before a run. Seen on
a phone with 0.12.118 (one iOS handset, its entry naming a group of one): the application not
running and the phone's home screen in front, upright, every run the policy dispatched took its
first frame, a portrait one, and ended `display_map_unresolved` (`orientation_mismatch`) after
about a second with no step, task after task, each then waiting its retry backoff; no run asked for
the application. From 0.12.119 the switch before a run ("The switch before a run"), and only it,
takes an iOS handset (`"device": {"kind": "handset", "system": "ios"}`) alone on its device too,
whether its entry names a `device_group` alone or none (`HostShared::switches_before_run`):

- **Its read decides.** On the run's key, after the run's own checks and before its request
  lifecycle, one read of the application in front ([device-binding.md](device-binding.md), "The
  application in front": `acib front` of the handset's own bundle). `in_front`: nothing more, no
  record and no renewal, the read's time the switch's as a member's ("The run's clock"). Any other
  answer (a read that tells nothing counted as not in front): the handset's own startup package
  runs on the run's key (step 3; nothing is stopped first, there being no other member), the run
  renews its lease (step 4), and only then does the run take its own first frame. No startup
  package: `application_switch_failed` at `startup_package` (`startup_package_missing`), as for a
  member.
- **Who starts the application, and before which frame** (the coordinator's check of 12-02, read
  in the code; nothing added for it). On a phone whose application is not in front the screen
  is the home screen, upright, and the frame gate refuses an upright frame for a landscape package
  ([display-adapter.md](display-adapter.md) section 2.1): no run can recognise a page on it. The
  startup run is a run the host starts itself, so a startup package that is an application entry
  (its `entry_page` `"any"` and its first operation, or its first linear step, a `from: "any"`
  application effect: the startup package's shape, [application-lifecycle.md](application-lifecycle.md),
  "In a run the host starts itself") begins with that effect before any capture: its `restart`
  is `acib stop` then `acib launch` of the handset's bundle (`control_ios_application`, the path
  the ladder's application restart rung takes), and the run's first frame is taken only after
  the launch, by the effect's arrival wait. So the switch needs no launch of its own on an iOS
  handset, a member's or one alone. The frames that wait takes while the phone still shows the
  home screen, or the launch's passage, upright are no failure (the coordinator's ruling of
  12-02, since 0.12.119): the arrival wait after a `launch` or a `restart` takes a frame the gate
  refuses as turned upright as a frame that did not confirm the step and goes on in its window
  ([display-adapter.md](display-adapter.md) section 8; [application-lifecycle.md](application-lifecycle.md));
  a window spent so ends the startup run with the wait's own code (`page_confirmation_failed` for
  a page graph's package, `contained_task_linear_application_unconfirmed` for a step plan's), and
  the switch fails at `startup_package` with it. **A known limit:** a startup package that is no
  application entry (one that checks an entry page or names a prerequisite first) takes its
  first frame before any effect, on the upright home screen, and that frame still ends its run
  (`display_map_unresolved`, `orientation_mismatch`), so the switch fails at `startup_package`
  with that code. Either is a member's failed switch in every way below.
- **A failed switch is a member's.** "When the switch fails", "How the run ends", "Never a ladder
  from a failed switch" and "The member's switch cooldown" apply as written: the run is settled
  failed before its request lifecycle, no ladder starts at its end (a foreground read that fails
  counts toward direction ①, FG-LOST), and the handset's candidates are held for
  `scheduling.device_group.switch_failure_cooldown_ms`. A startup run that ends on the game's
  update dialog (`contained_task_application_update_required`) or on a page for a person
  (`contained_task_person_required`) fails the switch at `startup_package` with that code, as for a
  member, and the instance's fact (`health.application.update_required`,
  `health.application.person_required`) then holds it as it holds any instance.
- **Nothing else of a group of several.** No other member is stopped, no member in front is noted
  ("The member in front"), a person's `ApplicationLifecycle` start and the ladder's application
  restart rung stop nothing first ("Where the switch runs"), and the device map handed to the
  evaluator names no such device. Every other instance alone on its device (an emulator, an Android
  handset) meets the switch only when it declares a startup package (since 0.12.146, "An instance
  alone that declares a startup package" below); one that declares none never meets it, its
  records and its bytes as before.
- **A switch that keeps failing** (since 0.12.147, "A switch that keeps failing" below). When such
  a handset's application never comes to the front (the phone locked, the application closing as
  it starts), each try is one failed switch per cooldown and per pair's pacing, and no ladder
  climbs; once the handset's failed switches in a row have lasted
  `scheduling.unavailable_probe.attention_after_ms`, a person is told once
  (`instance_switch_failing_awaiting_person`). Each run's `application_switch_failed` failure and
  its pair's failed execution record, the startup run's own failure records, the schedule
  explanation's `dispatch_instance_cooldown` and #503 PACE's `instance_task_failure_waiting` say the
  rest, as before; only a rule's own `on_failure` pauses a task.

**An instance alone that declares a startup package (SWITCH-LONE, since 0.12.146; the
coordinator's ruling of 12-08).** Until 0.12.145 every instance alone on its device but an iOS
handset never met the switch. Seen on an emulator with 0.12.144: the owner used the emulator by
hand and left the application in the background. Every scheduled run after that was refused by
the foreground gate of the time at its first input (`application_not_foreground`), ended with no terminal, so
no ladder and no entry block saw it, and nothing brought the application back: the host runs the
startup package by itself after an emulator start, at the idle action's wake and in a switch only,
and a resume reconnects the backend alone. From 0.12.146 the switch before a run, and only it, takes
every instance alone on its device that declares a startup package (an emulator, an Android
handset), on the iOS handset's path above, nothing written anew (`HostShared::switches_before_run`):

- **Its read decides.** One foreground read on the run's key (step 1). The instance's own
  application in front: nothing more and no renewal, and since 0.12.185 the package is recorded as
  the instance's `application.foreground` when it changed; the
  read's time is the switch's. Anything else (another package, no resumed activity): its startup
  package runs on the run's key, nothing being stopped first, the run renews its lease, and only
  then does the run take its own first frame. Since fix round 1 (the review's S2) the package read,
  when one was, is recorded first as the instance's `application.foreground` (when it changed), so
  the ledger keeps what was in front, and since 0.12.185 the instance's own is recorded again once
  the startup run succeeded. A failed
  switch is a member's, as for the iOS
  handset: `application_switch_failed` at its step, the run settled failed before its request
  lifecycle, no ladder at its end (a foreground read that fails counts toward direction ①,
  FG-LOST), the instance's candidates held for
  `scheduling.device_group.switch_failure_cooldown_ms`; a startup run ending on the update dialog
  or on a page for a person fails it at `startup_package` with that code, and the instance's fact
  holds the instance.
- **Scheduled runs only** (fix round 1, the review's M2; the coordinator's ruling of 12-08). Every
  run the policy dispatches takes it, a fact refresh's run included. A person's direct run (`run
  start` from the Lab or MCP, a standard pack trial, `lab run`) of such an instance takes none, as
  until 0.12.145 (`HostShared::direct_run_switch_applies`): a person chose the state it starts
  from (a cold start from the desktop among them), and its failed switch would hold the instance's
  scheduled candidates. A member and an iOS handset switch before a direct run as before.
- **The startup run's time** (fix round 1, the review's M1). A fact refresh's run holds
  `60 000 + R` ms, too little for a startup package that starts the application cold. So for every
  instance that switches, a key with less than the startup run's lease time left is renewed to it
  before the startup run (step 3, "The key's time"), and the run renews to its own lease after it.
- **An instance alone that declares none** never meets the switch: its records, its bytes, its
  lease and the cooldown table are as before (the MAPP-2b gate test pins it).
- **The idle action's wake** already runs the startup package on its own claim before any run of
  the instance (`close_app`, `stop_emulator`); the run's switch then reads the application in
  front and runs nothing more, so the package runs once.
- **Known, not changed.** A person who uses another application on the device without pausing the
  instance has it covered by the instance's application at the next run's switch: pause the
  instance to use the device by hand. An application store updating the application while the
  Runtime does not know it (`health.application.update_required` not set) has the startup package
  launch the application over the store; not verified on a device. No code, no configuration key
  and no interface revision is added.
- **A switch that keeps failing** (fix round 1, the review's S1; since 0.12.147, "A switch that
  keeps failing" below). A failed switch starts no ladder at its run's end. A foreground read that
  fails is counted by direction ① since FG-LOST ("Never a ladder from a failed switch"): a guest
  that answers ADB no more starts a ladder, from its application restart rung, at its third such
  failure within 30 minutes. Any other failed switch climbs to nothing: when another package's
  activity covers the application (a permission dialog, a sign-in prompt, a store page) or the
  application closes as it starts, each switch cooldown ends with one more try, each try one more
  launch or restart of the application by the startup package, with no escalation. Once the
  instance's failed switches in a row have lasted `scheduling.unavailable_probe.attention_after_ms`
  and no ladder brought it back meanwhile (one that does ends the series, FG-LOST fix round 1), a
  person is told once (`instance_switch_failing_awaiting_person`), as for an iOS handset above.
  Besides it the owner finds each try's `application_switch_failed` and the pair's failed execution
  record, the startup run's own failure records, the instance's `application.foreground` naming
  the package that was read in front, and the schedule explanation's `dispatch_instance_cooldown`
  while the cooldown runs.
- **A known boundary: a pause waits for the startup run** (fix round 1, the review's S3). The
  startup run inside a switch is a run of its own that no stop may end ("A stop or a shutdown in
  mid-switch"), so a pause or a stop of the instance's run that comes during it takes effect only
  once it has ended: usually a minute or two, and at most the startup run's deadline when it is
  stuck on a page it does not know. Until 0.12.145 a scheduled run of such an instance ran no
  startup package, and a pause stopped it at its next check.

## Derived, never stored (MAPP-1: the map, the scheduler and the evaluator; MAPP-1b: the workers and the guards)

At assembly the configuration gives one map, member → device key. A group's device key is the
smallest instance id of its members (`InstanceId` order); a group of one's is the member's own id.
The map is handed to the scheduler, the workers, the admission guards and the evaluator, and lives
in memory only. The group adds no persisted state: no state file, no fact, no tag. (The standing
rule: what survives a restart lives only in tagged ledger records. Alice's rule of 10-07: one
queue, no second state.)

A restart rebuilds the map from the configuration in effect at that start, and with it empty queues,
the workers and the guards, as every start does today: leases and queues are memory only already
(`ClaimKind`, `crates/scheduler/src/lib.rs:107-108`, "it is never persisted"). The owner journal
keeps the member ids it keeps today. The next start maps each listed id to its group by the
configuration in effect and gives the whole group the takeover cooldown (`SeedScheduler::new`,
lib.rs:923-939).

## One queue, one worker, one lease per device (MAPP-1: the scheduler; MAPP-1b: the worker, the in-flight registration, the admission guard and the pause's wait; MAPP-1d: each entry by its own member's gate; G1: a member's own performance wait, built in Runtime 0.12.67)

Today "the queue" of an instance is three things, each keyed by its instance id:

- **The scheduler's state**: `InstanceState { lease, last_release, cooldown_until_monotonic_ms,
  queue }` in `SeedScheduler.instances: BTreeMap<InstanceId, InstanceState>` (lib.rs:892-908).
- **The instance's worker**: `InstanceWorkers.senders: BTreeMap<InstanceId, Sender>`
  (host_claims.rs:107-143), thread `actingd-instance-<alias>`.
- **The in-flight registration** of a handed-off policy run, which is the instance's occupancy
  until its settlement (`policy_run_registered`,
  `crates/runtime-host/src/host/policy_dispatch.rs:101-134`; [scheduling/README.md](scheduling/README.md),
  "Per-Instance Lanes").

A policy dispatch is never queued: it goes only to a free instance (`ClaimKind::PolicyDispatch`,
lib.rs:111). The group keys these as follows:

- **The scheduler** keys `InstanceState` by the device key: one lease, one queue, one cooldown and
  one last release per device. There is no lock beside the queues: the one `InstanceState` per
  device is the exclusion.
  - A queue entry keeps, in memory, the member it serves. `QueueEntry` (lib.rs:594-607) holds no
    instance today, because the map key gave it.
  - **Each entry is judged by the gate of the member it serves** (MAPP-1d, built): every grant
    from the device's queue (the queue's own grant, the transfers at a lease's end, the immediate
    grants and the queueing) reads the routine gate of each member of the device
    (`HostShared::device_gates`, `host/device_group.rs`: the pauses, a #403 fence and blackout
    silence, as `routine_gate` reads them) and hands the scheduler one gate per member
    (`MemberGates`). An entry its own member's gate holds (a paused or fenced member's routine
    claim) stays in its place in the queue and does not block the entries of the device's other
    members behind it: the first entry, in the queue's order (priority, then arrival), that its own
    member's gate lets through is granted. Nothing is reordered, so once the gate opens the held
    entry is first again, in its place. A dedicated close lease is not such a grant: it is
    refused, as for an instance alone, by every waiting entry that the routine gate of the member
    asking for it lets through (`grant_dedicated_instance_lease`;
    [read-session-resource-close.md](read-session-resource-close.md)), so a claim its own member's
    gate holds refuses it too and the refusal stays #411 A52's non-fatal one (judged per member,
    that claim refused nothing, the scheduler refused the close lease as a queue ahead,
    `lease_busy`, and a member's capture failure on a free device ended the whole Runtime: found by
    MAPP-1d's review, fixed before its merge). The queue's
    grant then names the member the entry serves: its performance directive and a ladder's
    performance release are read for that member, and its `lease.granted` names that member (the
    grant of a member's entry pumped by another member named the pumping member before). The
    hand-offs to a holder's own ladder or claim keep the holder's member's gate: they concern that
    member's claim only. A person's hold is not a routine gate today (Workflow #429 R-7b builds the
    hold's gate); the group's hold of the policy's dispatch is MAPP-1b's (`player_hold`). For an
    instance alone on its device every entry is its own, its one gate is read once, and nothing
    changes.
  - **A member's own performance wait leaves the queue to the others** (Workflow #437 G1, Runtime
    0.12.67, register §1.433). The queue's own grant (`pump`) reads the device's eligible entries
    in the queue's order (`SeedScheduler::grant_candidates`) and passes over an entry its own
    member holds back: a kind that takes today's admission checks while that member's
    performance-control directive asks for suspension or shutdown (review L4), or a ladder's claim
    whose trigger item starts it after performance release while that member is not released
    (Workflow #387 D1c). Such an entry stays in its place and holds back every later entry of its
    own member, so a member's own order is kept; the first entry of another member that its own
    member lets through is granted. When the member's directive releases it, its entry is first
    again, in its place. The entry is chosen before the device's admission guard (a pump that would
    grant nothing takes no guard, as before) and chosen again under the guard and the device's
    queue-order lock, which every change of the queue takes, with the same gates and one clock
    reading; that entry, and no other, is prepared by its request
    (`SeedScheduler::prepare_queued_grant_of`) and granted, and a business claim that was not the
    first read's choice asks for capacity there. For an instance alone on its device every entry
    is its own, so a withheld entry still grants nothing, as before.
  - A lease's token keeps the member's instance id (`LeaseToken::new`, lib.rs:1167-1173), so every
    record's links, the run's identity check (`PolicyRunLeaseInstanceMismatch`,
    `crates/runtime-host/src/host/contained_task.rs:7868-7877`) and the fence of a write stay the
    member's. `lease_locations` maps a lease to its device key.
  - Every entry point that takes an instance id resolves it to its device key first. An answer
    about the device (is there a holder, a waiting claim, a cooldown) is the device's. An answer
    about one member (does this member hold the device) compares the token's instance.
- **One worker per device.** The device's worker takes every member's host claims and handed-off
  policy runs, one at a time. Its thread is `actingd-instance-<alias>` for a group of one and
  `actingd-device-<device_group>` for a group of several (thread names are not persisted).
- **The in-flight registration** stays per member (decision id, member), and a member's occupancy
  reads it across the group. While any member's run is registered, the device is held for every
  member (`InstanceOccupancy::Held`, `crates/runtime-host/src/policy_host.rs:328-342`, `holder_kind`
  `policy_dispatch`). The admission's own check reads the same (`dispatch_held_error`,
  policy_dispatch.rs:182-214).
- **The admission guard** (`instance_guard`, lease.rs:3230-3240) is keyed by the device key, so a
  device step of one member never meets a keyless observation of another.
- **A scheduling pause of one member** waits only for that member's own work. Today the pause's
  release reads `active_lease(instance_id)` (`release_paused_instance`, policy_dispatch.rs:3126-3170),
  which would be the device's lease. It waits for a lease only when its token names the member, and
  refuses for a queued claim only when the claim serves the member.

So a group of several has one queue (the device's claims and the one pick of a round), one worker
and one lease. Every other key stays the member's: decisions, facts, counters, pauses, holds and
history are keyed by the member's alias or id, as today.

## One pick per device per round (MAPP-1: the one pick and `selected`; MAPP-1b: the host's `held`, `player_hold` and `fenced`)

Today an evaluation selects at most one candidate per instance: `selected_instances`
(`crates/policy/src/evaluator.rs:2186`), checked at 2236 (reason `instance_already_selected`,
2282-2285) and filled at 2502. The set becomes keyed by the device key:

- **How the evaluator learns the groups.** It takes the member → device map as an argument of its
  own, in memory, beside the instance holds (`InstanceHolds`, evaluator.rs:343-380) and the run
  slots. The map is never a member of `EvaluationFacts` (`InstanceSnapshot` denies unknown members,
  evaluator.rs:181-191) and never part of a decision identity (`deterministic_decision_id`,
  evaluator.rs:2332-2340, keeps the member's alias).
- **Who wins.** The candidates are already one ordered list across every instance
  (`allocation_order`, evaluator.rs:2166). The device's first candidate in that order wins the
  device, and every later candidate of any member of the device waits.

**Ranking across members: the order within one device (ORD-1b, since 0.12.60).** With the
order's inputs beside the map, the members of one device are ordered as
[scheduling/README.md](scheduling/README.md), "Order within one device", writes (register
§1.352; the owner's rulings on board #437):

- **The limit.** Every task has a longest time it may wait in the queue: its `max_queue_wait_ms`
  ([scheduling/v2/README.md](scheduling/v2/README.md)), else the order's default.
- **Stay with the front.** The device stays with the application in front while one of its due
  tasks, in that member's own order, ends before any waiting task of another member passes its
  limit.
- **Switch.** Otherwise the waiting task whose limit ends first goes (at equal ends, the earlier
  in the allocation order), and its run switches the application ("The switch before a run"). A
  running task is never interrupted.
- **Within a member** its own order stays (promoted, then the maintenance tier, then the business
  tier by `B ÷ E`); across members it is replaced by the rule above. The values of two members
  (`B`, the resource terms) are never compared, and the time a switch takes counts in no order and
  not in a run's own duration.

Without the order's inputs the device's first candidate in the allocation order wins it, as MAPP-1
built it. **From ORD-1c (Runtime 0.12.60, register §1.373) the Runtime passes them at every policy
cycle whose device map names a device of several**: the member it holds in front of each device,
the start of each waiting pair's wait and `scheduling.device_group.max_queue_wait_ms` ("The member
in front"); a cycle whose map names none is handed the map alone, as before. Until the release
that first accepts a group of several, the load refuses every such group ("The configuration
form", "Release").

**The reason a member waits: `device_group_waiting`** (registered by MAPP-1; info, ladder class
`none`, owner `policy`). A candidate of a member that does not get the device because another member has it
carries this reason. It takes the place of the code a lone instance would give
(`instance_already_selected`, `dispatch_instance_held`, the control gates' codes) and has no wake
of its own: the other member's settlement, release or lifting wakes the next evaluation, as today.
With `selected` the candidate waits with exactly the state, the eligibility and the wake of a
candidate behind its own instance's winner (`instance_already_selected`); only the code and its
values differ (settled by the coordinator, [v012-register.md](v012-register.md) §1.328). Its
values:

- `instance_id` (required): the candidate's alias, as the policy's reasons name it.
- `alias` (required): the member that has the device.
- `device_group_wait` (required; a vocabulary registered by MAPP-1):
  - `selected`: the other member's candidate won the device this round;
  - `held`: a claim or a run of the other member holds the device, or waits for it first;
  - `player_hold`: a person holds the device through the other member ("Pause and hold");
  - `fenced`: the other member is fenced ("A failure stays where it belongs");
  - `close_unconfirmed` (Workflow #437 G1, 0.12.67): the other member's fence met an unconfirmed
    close of its own resources and the device is held for it until the fence is lifted ("A failure
    stays where it belongs"); it comes before `fenced`.
  - `person_required` (#479 PERSON, 0.12.116): the other member waits for a person (its
    `health.application.person_required` names a page, [scheduling-blackout.md](scheduling-blackout.md),
    "Order of the deferrals"); no run of this member is dispatched, so no switch takes that member's
    application from the front, until a person's resume of that member with the word that the page
    is dealt with (`person_dealt_with`) ends its wait. Read from the cycle's projected facts, and
    from the fact store at an admission; it comes after `fenced` and before `held`. Fix round 1: the
    whole device waits as under a pause of each member: no member's ladder is admitted or climbs, no
    member's startup package or automatic emulator start runs, and the idle check acts on none of
    them ([emulator-control.md](emulator-control.md), "A page for a person").
- `task_id` (optional): the other member's task, with `selected`, and with `held` while a policy
  run of the other member holds the device.
- `holder_kind` (optional): with `held`, the claim kind (`vocab:claim_kind`).

It travels where reasons travel today: the decision; the not-run explanation (`ac_schedule`,
the Lab's `schedule`); a dispatch decision record's `decision_candidate_not_selected` `why`; and
the not-run history. When a member's own holder or gate holds it, that holder or gate keeps its
own code.

## Never interrupted (MAPP-1: a client `QueueLease`'s preemption rule; MAPP-1b: a chain handover's successor; the rest, not built yet)

A running task package of one member is never stopped for another member's task. A policy dispatch
is never queued (lib.rs:111), only a client `QueueLease` may ask for a preemption (lib.rs:605-606),
and the device's lease is held until the run's end. In a group of several, a client `QueueLease`
naming one member waits in the device's queue and asks for no preemption of a holder that serves
another member. On its own member it keeps today's rule.

Whatever today's rules run next on one instance runs next on its device:

- A ladder handed the key at the run's failed end ([emulator-control.md](emulator-control.md),
  "Triggers", task stage: the lease end becomes a transfer).
- A ladder's continuation, which is ordered first and never gated.
- A chain handover's successor, which goes before the candidates that outranked it on its instance
  (evaluator.rs:2167-2182). The device's other members wait behind it as any candidate ranked after
  it does (MAPP-1b, register §1.330: it is also moved before the candidates of the device's other
  members that outranked it, which wait `device_group_waiting` `selected` once it is dispatched; a
  device has at most one handover in a round, the first in rank order, and the candidates that
  wait under `policy_chain_handover_waiting` stay those of its own instance).
- An owed rerun, an immediate retry and a remedy's request. These are candidates of the member with
  their own rank: they keep the device when they win it in the round, as on a lone instance they
  win the instance.

Another member's due task queues behind: it waits with `device_group_waiting` until the device is
free and it wins a round.

## The switch before a run (MAPP-2a: its parts and its entry, built in Runtime 0.12.59; MAPP-2b: its callers, the run's clock, the failure's settlement and the cooldown, built in Runtime 0.12.60; MAPP-2d: the lease across the switch and its renewal, built in Runtime 0.12.60)

In a group of several, before a run of a member, the Runtime brings that member's application to
the front, under the device's lease.

**What is built (MAPP-2a, Runtime 0.12.59).** The steps below, as the parts
`HostShared::stop_member_application` (step 2, in `crates/runtime-host/src/host/switch.rs` over
`control_member_application` in `host/input.rs`), `HostShared::run_startup_package_on_borrowed_key`
(step 3, `host/startup_package.rs` over `run_prepared_package_on_borrowed_key` in
`host/contained_task.rs`) and `HostShared::forget_stopped_application_facts` (step 2's forgetting,
`host/runtime_facts.rs`), and their one entry `HostShared::switch_application` (also public as
`RuntimeHost::switch_application`). **What MAPP-2b builds (Runtime 0.12.60, register §1.353):**
the calls from the run paths named below (`HostShared::switch_before_run` and
`HostShared::stop_others_before_start`, `host/switch.rs`), the switch's time taken out of the run's
clock ("The run's clock"), a member's dispatch lease sized for the startup run and the run
(replaced by MAPP-2d), a run's failed settlement with `application_switch_failed` ("When the
switch fails"), and the member's switch cooldown and its key ("The member's switch cooldown").
**What MAPP-2d builds (Runtime 0.12.60, register §1.360):** the lease across the switch ("The
key's time"): a member's dispatch is granted the lease of an instance alone, the startup run of
step 3 takes what is left of it, and the run renews its lease after it (step 4,
`HostShared::renew_after_switch`) and takes the renewed token at every later step
(`HostShared::run_token`); a renewal that fails is the step `lease_renewal`. Every part
and every caller begins from a member of a group of several (`HostShared::switch_applies`, over
`in_group_of_several`), which the load refuses (`several_members_unsupported`), so no root reaches
them; since Workflow #479 G7 (0.12.116) a root reaches them with a group of handsets bound to one
iOS device ("The configuration form"). Since Workflow #479 IOS-ENTRY (0.12.119) a run's switch,
and nothing else of it, also begins from an iOS handset alone on its device
(`HostShared::switches_before_run`; "A group of one is today", "An iOS handset alone"), and since
SWITCH-LONE (0.12.146) from any instance alone that declares a startup package ("An instance alone
that declares a startup package"). An instance alone on its device that declares none keeps its
path unchanged because the run path's existing
gates (the ED-2 gate among them) pass unchanged and because the slice's only entry is that
group-of-several check; the MAPP-2b gate test pins that the entry is never taken (no device step
of the switch, the lease `D_run + R`, a switch time of 0 for the settlement, no cooldown entry)
and that the run's records are equal, payload by payload with ids and times normalised, to a host
on which the entry is switched off.

**Where the switch runs** (MAPP-2b).

- For a policy run: inside `run_scheduled_contained_task` (`host/contained_task.rs`), after the
  run's context, identity, package and outcome checks (the outcome declaration's check is the last)
  and before the run's request lifecycle is appended (`append_scheduled_request_lifecycle`). So a
  run that its own checks refuse stops nothing. It runs on the device's worker, or on the driver's
  thread with `scheduling.parallel.enabled` off.
- For a run a person starts (a direct task run from the Lab, the console or MCP `ac_run_pack`,
  `run_contained_task`): on its claim's key once granted and its deadline set, before the run
  executes. Its request lifecycle was appended at its receipt, before its claim. Not for an
  instance alone that declares a startup package (SWITCH-LONE fix round 1: "An instance alone that
  declares a startup package", "Scheduled runs only").
- Before a start of a member's application outside a switched run, the switch's steps 1 and 2
  only (`stop_others_before_start`: the member in front stopped, or every other member with the
  front unknown, nothing with the member's own package in front), since the caller's own action
  then starts the member's application: an `ApplicationLifecycle` `launch` or `restart` a person
  asks for (`ac_app`), on the request's key after its claim and before its command; and the
  ladder's application restart rung ([emulator-control.md](emulator-control.md), "Rungs"), on the
  ladder's key before the rung stops the member's own application. Not built, because nothing
  reaches it on a member: a startup package after an emulator start (an operator's emulator
  control of a member is refused, "Device-level actions", row 5, and a member names no
  `start_emulator`) and the release of a player hold (the player hold itself is Workflow #429
  R-7b's).
- Before the package of the ladder's return-home rung, step 1 only (Workflow #437 LADDER-FRONT, since
  0.12.205; `own_application_in_front`, `host/switch.rs`, called by `return_home_kept_back`,
  `host/recovery_ladder.rs`), on the ladder's key: a ladder that waited for its key gets it with the
  application of the member that held the device before it in front, and that one may show a page the
  package knows (another server's client of the same game). With the member's own application not in
  front the rung is skipped ([emulator-control.md](emulator-control.md), "Rungs") and nothing is
  stopped or pressed; the climb's next rung, the application restart, then switches, and a climb
  with no such rung left ends `exhausted` on the skip. It is asked before every run of the package,
  a rerun after a hold too. A device that does not say what is in front (no resumed activity
  reported; an iOS handset that gives no answer) has the member's application not in front, its skip
  caused by `application_foreground_unknown`, and a read that fails fails the rung with its own code,
  the application restart rung's own read then deciding there; but not where the ladder knows the
  application in front under the lease it holds (`HostKey::own_front`, `host/host_claims.rs`): by an
  earlier read, or because its application restart rung stopped the others and its startup package
  then ended busy on a page of its own. What it knows stands there, short of a read that fenced the
  instance, and the package runs again: an application the ladder waits for is not restarted for want
  of an answer. Only a device that says that something else is in front keeps such a rerun back. A
  ladder that lost the device and got it anew knows nothing yet. What a person opens by hand during a hold is not watched for, but the
  Runtime looks at what is in front before each rerun and, where it sees another application, leaves
  it alone: the package does not run. Since 0.12.205 the
  application restart rung also renews the key again between its stop of the others and its own.
- Never inside a run. A package's own `application` effect restarts the member's application,
  which is in front already.
- Never while another member's run holds the device: the switch runs only at the start of a run
  that already holds the device's key, so a running task is never interrupted ("Never
  interrupted").

**Its steps, on the device's key** (the key of the member's run: its token on its connection).

1. **Read.** The key must still validate as the device's (`validate_write`); a key that does not
   fails the step `foreground_read` with the scheduler's refusal, before any device step. Then one
   foreground query through the member's registration: the read-only query of
   [application-lifecycle.md](application-lifecycle.md), "The foreground gate"
   (`observe_foreground_application`). When the package in front is the
   member's own `application_id`, nothing more is done and the run starts: no stop, no startup run,
   and the one record is the package as the member's `application.foreground` when it changed
   (since 0.12.185, by a run's switch; until then no record). Which member's package is in front is told by the `application_id`
   each member's registration assigns, read from memory (`assigned_application_id` of the
   execution provider): no other device query is made. Workflow #479 G3 (0.12.116): on an iOS
   handset the query is `acib front` of the member's own bundle
   ([device-binding.md](device-binding.md), "The application in front"): `in_front` is the
   member's own package in front, and every other answer is no package in front; nothing is
   recorded of either (the switch never writes `application.foreground` for an iOS handset; an
   external step's check writes what it read of one as of any other). SWITCH-LONE fix
   round 1 (the review's S2): a run's switch that goes on to its startup run records the package
   read, when one was, as the member's `application.foreground` (when it changed), once the key's
   time check of step 2 has passed and before any stop.
2. **Stop.** Before any stop of a run's switch, the key must have time enough left for the startup
   run of step 3 to start (step 3, "The key's time"); otherwise the step `startup_package` fails
   with `contained_task_deadline_unavailable` and nothing is stopped. (A start outside a run runs
   no startup package, so it asks no time.) When the package in front is
   another member's `application_id`, that member's application is force-stopped under the
   device's key; when the package in front is no member's, or no resumed activity is reported,
   every other member's application is stopped the same way, in id order, one stop each, because
   the Runtime cannot tell which one may still run. Each stop (`stop_member_application`):
   - **Under the device's key.** The key's holder must be a member of a group of several and the
     member to stop another member of the same group, and the key must validate as the device's;
     a key of another device, and a member outside the holder's group, are refused before any
     device step (`instance_mismatch`). The application command validates the key as the device's
     key, not as the stopped member's.
   - **The stopped member's records.** A host-minted `ApplicationLifecycle { stop }` request for
     that member, with the switch's causation id C, writes `command.received` and
     `command.validated`, then the existing application command acts on that member's
     registration and package: `scheduler.admitted`, `application.intent` and
     `application.completed`, all under the stopped member's links (its instance, the key's lease,
     the request and C). This is how the ladder's application restart rung stops its application,
     on another member. Nothing is recorded under the member to run.
   - **No session left.** The session the stop used is closed under the key, whatever the stop's
     result ("Device-level actions", row 7).
   - **The page forgotten.** Once the force-stop has succeeded, before the session's close and
     whatever that close then does, the stopped member's `application.foreground` and `task.page`
     are dropped (`runtime.fact_invalidated`, reason `device_closed`, as an emulator stop drops
     them), so no chain handover of that member fires on a page it no longer shows. Its other
     facts stay. Who reads `application.foreground` and why dropping it is right:
     the switch before a run and an external step's check (each records a new reading when the value
     changes, so a dropped value makes
     the next reading recorded), the overview's `foreground` block (the Lab's `status`,
     `ac_overview`, the Lab: it shows no package rather than one no longer running), and the
     generic fact listing and the ledger's fact-key filter, which show the drop.
   What `am force-stop` does to a package that is not running is not verified on the devices.
3. **Start and home.** The member's startup package runs on the key as a host run, as after an
   emulator start ([application-lifecycle.md](application-lifecycle.md), "The startup package
   hook"), on the borrowed key (`run_startup_package_on_borrowed_key`).
   - It writes `runtime.lifecycle_observed` phase `startup_package_scheduled` under the run's
     request links with the causation id C the stops of step 2 carry.
   - The startup run then runs under C: self-minted request and correlation ids, origin
     `(Agent, Adapter)`, its full `task.*` chain. Once it succeeded, a run's switch records the
     member's own package as its `application.foreground` (since 0.12.185, when it changed, nothing
     read again; not an iOS handset's).
   - Its first step is its `application` effect, `restart`: a force-stop and then a `monkey` launch
     of the member's `application_id` (provider.rs:902-929). So the application is started by its
     package name through the one existing path, an application launch over ADB, and the run
     succeeds only on the home page its package declares. Nothing on the launcher is tapped. On
     an iOS handset the restart is `acib stop` then `acib launch` of its bundle (Workflow #479
     IOS-APP), and, the startup run being a run the host starts itself, it comes before the run's
     first frame, which the upright home screen would fail ("A group of one is today", "An iOS
     handset alone", "Who starts the application, and before which frame").
   - **The borrowed key.** The startup run never renews the key and never ends it: no release, no
     queued continuation, no new token (a renewal replaces the token, and the key goes back to the
     run with the token it lent). When the startup run ends, on success or on failure, the key is
     the run's again, its token unchanged and valid, and a claim of another member queued on the
     device stays queued. A key the startup run lost (it no longer validates) fails the step. The
     run renews the key itself once it is back (step 4).
   - **The key's time** (MAPP-2d). Every dispatch is granted the same lease, a member's as an
     instance alone's: its run's response deadline `D_run` and the heartbeat reserve `R` (the
     scheduler's `maximum_client_heartbeat_interval_ms`, 5 000 ms by default), `D_run + R`, at
     the policy admission and for a direct run's claim (`contained_task_lease_ttl`). The switch
     runs inside that lease, and its startup run takes what is left of it: the startup run's
     deadline is the earlier of its own response deadline `D_s` and the key's expiry less `R`
     (`RunNeed::Renews`, `borrowed_key_deadline`). **Renewed for the startup run** (SWITCH-LONE
     fix round 1, the review's M1; the coordinator's ruling of 12-08): when the key, just before
     the startup run (after the stops), has less than the startup run's lease time `D_s + R`
     left, the run renews its lease to `D_s + R` first (`HostShared::renew_for_startup_run`, the
     renewal of step 4 under the run's request, within the same cap), and the startup run takes
     the renewed token, so it always has its whole `D_s`; a refused renewal fails the step
     `lease_renewal`. Every instance that switches takes it, a member, an iOS handset and an
     instance alone alike; MAPP-2a's `RunNeed::For` renews nothing. Until then the startup run
     could have less than `D_s`: a fact refresh's run (`60 000 + R`) left a cold start too little
     to reach its home. What is left is
     too little for the startup run to start at all when the key has no more than `R` left: its
     deadline would then not lie after now, which is where the deadline check of every run
     (`contained_task_deadline_until`, the check MAPP-2a's startup run on the borrowed key goes
     through) refuses it. The switch asks that before any stop and again before the startup run
     (`borrowed_key_admits`); a key with no more than `R` left fails the step `startup_package`
     with `contained_task_deadline_unavailable`, as any failure of the switch does (the run
     settled failed, the member's switch cooldown, no ladder), never as a refusal of the member's
     declaration. "Too little" means only that the startup run cannot begin. A key with a little
     more than `R` left is used: the other members are stopped first, the key is renewed for the
     startup run (above, since SWITCH-LONE fix round 1), and a startup run that then runs out of
     time (its own deadline `D_s` comes before its home) fails the switch at `startup_package`
     like any other failure of that step (the member's switch cooldown, no ladder). The run itself
     is never squeezed: it starts only after a startup run that reached its home, and then on a
     full renewed lease, `D_run + R` from the renewal (step 4). A caller that states the time it
     still needs on the key after the startup run
     (MAPP-2a's form, `RunNeed::For`, the public `RuntimeHost::switch_application`) is asked, as
     MAPP-2a built it, for the startup run's lease time `D_s + R` and that time.
   - **Where the read, the stops and the startup run go.** Their time comes out of the granted
     lease, not out of the run's: the run renews its own lease after them (step 4). The one
     exception is a member already in front, whose switch is its read alone and renews nothing
     (step 4, "When nothing is renewed"). A switch whose
     read and stops leave no more than `R` fails at `startup_package` before the startup run, and
     one whose startup run ends at its own deadline (since SWITCH-LONE fix round 1 on a key
     renewed for it) before its home fails there too. Nothing of the run's clock bounds the read
     and the stops:
     each ADB command they run ends within the ADB command timeout of the registration that runs
     it (an entry's `command_timeout_ms`, 12 000 ms by default), and a switch makes one read and
     at most one stop per other member.
   - **With the deadlines a configuration gives.** Every startup package request
     (`apps/actingd/src/config.rs`, `StartupPackageConfigFile::request`), every configured
     procedure's request and every composed pack request
     (`crates/runtime-host/src/host/standard_pack_schedule.rs`) carries the longest response
     deadline, 1 800 000 ms, and a fact refresh's request 60 000 ms. A member's dispatch is
     granted its run's `D_run + R` as an instance alone's, the startup run takes what is left of
     it (renewed first to its own `D_s + R` when less is left, so always for a fact refresh's
     run), and the run then holds its own `D_run + R` from the renewal: no member is refused for
     its deadlines.
   - **History** (MAPP-2b, §1.353). MAPP-2b granted a member `D_s + D_run + R`, asked the key at
     each check for the run's own share of that lease (`RunNeed::OwnTime`), and refused a member
     whose `D_s + D_run` exceeded 1 800 000 ms at its admission and before a direct run's claim
     (`contained_task_deadline_unavailable`). With the deadlines a configuration gives that refused
     every run of every member, a known gap the list "Release." carried. MAPP-2d (§1.360) replaced
     that lease, its check and its refusal by the rules above and step 4.
4. **Renew** (MAPP-2d). Once the startup run has handed the key back, the run renews its lease to
   its own response deadline and the reserve, `D_run + R`, counted from that moment, before its
   request lifecycle (`HostShared::renew_after_switch`, over the host's renewal of a Runtime-held
   lease, `renew_held_lease`, the one a startup claim uses before its package:
   `scheduler.admitted`, `lease.transition_intent` and `lease.renewed`, under the run's request
   links with the lease). The scheduler bounds the renewal by the cap of a grant (the longest
   response deadline plus `R`), counted from the renewal (`renew_with_ttl`), and reads no queue:
   a claim of another member queued on the device stays queued behind the run, and the renewal is
   not refused because of it.
   - **The token.** The renewal keeps the lease (its id, its holder, its member and the owner
     epoch) and replaces the token: the scheduler then holds a token with the new expiry, and the
     token the run was granted no longer validates. So every step of the run after the switch
     takes the token the scheduler holds, resolved by the lease's id and holder on the run's
     connection (`HostShared::run_token`): the deadline computed from the lease (as it is computed
     from a granted one), the request lifecycle and every validation of the key during the run,
     the run's release at its end, and the release of a policy run's failed settlement
     (`ensure_scheduled_policy_lease_released`), which with the granted token would find no lease,
     write it as already removed and leave the renewed lease held. A policy run's context keeps
     the granted token unchanged and no copy of the renewed one is stored; its other readers read
     the lease id and the member only, which a renewal keeps. A direct run replaces its own token
     with the resolved one.
   - **When nothing is renewed.** With the member's own package in front (no startup run) and for
     an instance alone on its device, nothing is renewed and the granted token is the run's
     throughout (`run_token` returns it; for an instance alone it reads nothing; since 0.12.119 an
     iOS handset alone, and since 0.12.146 an instance alone that declares a startup package, is
     read as a member, its switch renewing after a startup run). So a member
     already in front pays for its switch's one foreground read out of its run's own deadline:
     the deadline, moved on by the switch's time, is computed again from the granted lease and the
     earlier is kept, which is the granted lease's (the grant plus `D_run`, as an instance
     alone's), so the read's time comes off the run's `D_run`. That is at most one device
     command's time limit: the read is one ADB command, which ends within the registration's
     `command_timeout_ms` (12 000 ms by default). It is the consequence of renewing only after a
     startup run: no startup run, no renewal.
   - **Its failure.** A renewal that is refused or fails (the lease lost, lapsed, fenced or taken
     over) fails the switch at the step `lease_renewal`, caused by the refusal; a Runtime-level
     failure of its records is the run's Runtime failure. The device is then as the startup run
     left it: every member the switch meant to stop stopped, this member started at its home, and
     no task of the run ran.
   - **Its time** is the switch's: the renewal ends before the switch's time is taken, so it adds
     nothing to the run's own time.
5. **Run.** The member's run starts on the same lease.

**The run's clock** (MAPP-2b). The time a switch takes counts in no order and in no run's own
duration (board #437). So the switch's time (from before its read to its end, the startup run
and, MAPP-2d, the renewal included, on the Runtime clock) is taken out of the run's own time:

- **The deadline.** The run's deadline, set before the switch, moves on by the switch's time,
  within the key's lease (`ContainedRunControl::postpone_deadline`; a direct run's deadline,
  anchored at its receipt, the same). MAPP-2d: after a renewal the deadline is computed again
  from the renewed lease as it is from a granted one, and the earlier is kept, so a run whose
  switch renewed has its grant's deadline moved on by the switch's time and nothing taken from it.
  A member already in front renews nothing, so its deadline stays the granted lease's and its
  switch's one read comes out of it (step 4, "When nothing is renewed").
- **The dispatch clock.** A policy run's switch time is kept with its dispatch clock until its
  settlement (`PolicyDispatchClock::switch_ms`, in memory), which subtracts it from the elapsed time:
  the execution record's `runtime_ms`, and from it the run-duration sample, the
  `task.<task id>.last_duration_ms` fact and the budget comparison (with a factor segment above
  1000, the budget time less that segment's reduction), are the run's own. The record's
  `observed_at_unix_ms` stays the instant the run ended. A settlement after a restart measures the
  run from its own request, after the switch, as before. A run with no switch (an instance alone
  on its device that takes none) subtracts 0, so its runtime, its sample and its verdict are what
  they were.
- **Nothing else.** No sample of the switch's time is kept, no default switch time and no key for
  it exist, and the quiet-hours horizon is not changed.

After a switch the earlier application is not running, so at most one member's application is
alive on a device. A person who starts another application by hand is outside this rule ("Pause
and hold").

**No input is compared** with a member's `application_id` since 0.12.185, an iOS handset's since
0.12.196: the switch before its run is what brings a member to the front, and a run finds by its pages
that another one took it, but for another server's client of the same game, whose pages may match
([device-binding.md](device-binding.md), "What follows from it").

**When the switch fails.** Each failure fails the member's run only, before any effect of the run,
with `application_switch_failed` (registered by MAPP-2a: error, ladder class `none`, owner
`runtime-host`, since 0.12.59), whose cause (`caused_by`) is the step's own failure. Its values are
`alias` (the member to run), `application_switch_step` (a vocabulary registered by MAPP-2a:
`foreground_read`, `stop`, `startup_package`, and by MAPP-2d `lease_renewal`), `failure_code`
(the step's own code) and `application_id` (the package the step concerned: the member's own for
`foreground_read`, `startup_package` and `lease_renewal`, the stopped member's for `stop`). The
steps done before the failed one stay done. Two refusals come
back as themselves, not as `application_switch_failed`, because that code's required `alias` or
`application_id` would name nothing: a member to run, a key's holder or a member to stop that the
registry does not hold (`instance_mismatch`), and a member to run or a member to stop whose
registration assigns no application (`application_effect_requires_assigned_application`). Each
comes before any device step of the part that meets it, and neither is reachable while the load
refuses every group of several.

**How the run ends** (MAPP-2b). A policy run whose switch failed ends there, before its request
lifecycle, and is settled as every run refused before its request lifecycle is: a failed
settlement of the pair, its failure the code's top node, its lease released
(`run_scheduled_policy_task`, `host/policy_lanes.rs`, then `record_scheduled_policy_failure` and
`complete_scheduled_policy_failure`, `host/policy_outcome.rs`; MAPP-2d: with the token the
scheduler holds for the lease, `HostShared::run_token`, so a lease renewed before a later step
failed is really released). A direct run's switch fails after
its request lifecycle: its key is released (`cleanup_composite_failure`) and its receipt is failed
with the code. An `ApplicationLifecycle` request's stop fails the request the same way, its key
released, and its own command is not sent. The ladder's application restart rung fails with the
code as its reason, and the ladder keeps its key and goes on as after any failed rung.

**Never a ladder from a failed switch** (MAPP-2b; the survey's "not verified" settled by reading the
code). A ladder takes the device's key only at the failed end of a run that committed a
`task.failed` terminal: the policy run's ladder trigger is its control's committed failed terminal
(`ContainedRunControl::ladder_trigger`, which takes it with the ladder source noted before the
switch), read only by `cleanup_composite_failure_with_run_links` at a run-linked lease end, and a
direct run's queues one only through `ladder_after_direct_run` at the same function's unlinked end
(staged by `with_recovery_ladder_staging` at the end of the direct path, which a failed switch
returns before). A run whose switch failed has no `task.*` record of its own (the startup
run's are the startup run's, which never starts a ladder), and its key is released by
`ensure_scheduled_policy_lease_released`, which passes no trigger, or, for a direct run, by
`cleanup_composite_failure`, which releases the key and queues nothing.

**A foreground read that fails counts toward direction ①** (FG-LOST; the coordinator's ruling of
12-11). A guest that answers ADB no more fails every switch at its read, and before FG-LOST nothing
climbed. Now a read that fails and fences nothing is recorded as itself too: one
`runtime.failed` of `application_foreground_unknown` under the
instance and the run's request and lease, adb's own text its foreign `caused_by`, and no
`command.rejected` (no input was asked for). Direction ① counts it
([emulator-control.md](emulator-control.md), "Triggers"): under the shipped item
`foreground_lost` (that code alone, 3 failures within 1 800 000 ms, from the application restart
rung) the third such failure starts a ladder at the next lease sweep, from no run. What brings the
guest back is not certain (fix round 1, the review's S4): the application restart, skipped while
ADB does not answer, may do it first; else the emulator restart may; and nothing does where the
instance's rungs have no emulator restart (the shipped profiles `handset` and
`without_emulator_restart`) or the start gate holds that rung (#503 MEM-3: it is skipped before
its Stop where no wake brings the instance back; where one does, the instance is stopped and
handed to the idle plan, and its wake brings it back later). The run's end still starts none, and
`application_switch_failed`, its settlement and the cooldown are as they were; a ladder that
brings the instance back ends the series below (fix round 1, the review's M1; "What ends it").
Direction ① is not ended by a success between the failures: three reads that fail on and off
within the window restart the instance once. Every other record of the same code goes
to the same item: the idle action's (a
`close_app` whose foreground read fails) and an external step's check; until 0.12.185 the
foreground gate's refusal of an input too. No code, no configuration key and
no interface revision is added. What follows from it, and is left so in this slice (fix round 1,
the review's S2 and S6):

- **The host's own ADB broken.** When ADB fails on the host's side (its server restarted by
  another tool, two versions of it ending each other's server, a host too busy for the query's
  time limit), every emulator that switches collects its 3 failures and starts a ladder of its
  own. An emulator restart does not cure the host's ADB, and the ladder's cool-down stays as it is
  (`recovery_ladder.cooldown_secs`, 600 s as shipped), so while it lasts each such instance climbs
  about once every 15 to 20 minutes. No cap is added.
- **An Android handset alone.** A handset alone on its device that declares a startup package and
  whose cable comes loose reads no foreground either, so its failures go to this item too (its
  code is not `device_link_lost`, which the exclusions name): its profile `handset` has the first
  two rungs only, the application restart is skipped while ADB does not answer, and the ladder
  ends `exhausted`.

| Step | What its failure is and does |
|---|---|
| `foreground_read` | A key that no longer validates as the device's (the scheduler's refusal), before any device step. On the query's ADB failure the member's `device.connected`, `application.foreground` and `task.page` are invalidated with `adb_unreachable`, and an unconfirmed ADB cleanup fences the member. `failure_code` is `application_foreground_unknown` or `instance_resources_fenced`; the former is recorded as itself too, with adb's text, and direction ① counts it (FG-LOST, above) |
| `stop` | A key of another device or a member outside the holder's group, before any device step (`instance_mismatch`), or a key that no longer validates. The stop's own failure records, as the rung's (`application.failed` and the lifecycle failure). A fatal device error with confirmed resources fences the member whose application was being stopped (#411 A46). The stopped member's page is not forgotten. A failed close of the session the stop used fails the step too: after a force-stop that succeeded, with the close's own code, the page forgotten all the same; after a failed one, as that failure's related cleanup failure |
| `startup_package` | A key with too little time left for the startup run to start (for a run's switch, no more than the heartbeat reserve; MAPP-2d), before any stop and again before the startup run (`contained_task_deadline_unavailable`); no startup package (`startup_package_missing`); the startup run's admission refusal (`startup_package_admission_failed`, `startup_package_adb_not_ready`) or its failed terminal; a key the startup run lost. A home that is not reached is the step's timeout, at the latest the key's expiry less the reserve. The stopped member's application stays stopped and the member's own is not known to run, and the key stays with the run until the run's end releases it |
| `lease_renewal` | MAPP-2d: the run's renewal of its lease after the startup run handed the key back (since SWITCH-LONE fix round 1, or its renewal for the startup run before it, "The key's time"), refused by the scheduler (the lease lost, lapsed, fenced or taken over; `failure_code` the scheduler's code, `lease_mismatch`, `lease_expired`, `lease_missing` and the like) or failed; its failure records are the renewal's (`lease.transition_intent` and the lease failure). The key, when it still lives, stays with the run until the run's end releases it, with the token the scheduler holds |

What each failing step leaves on the device: at `foreground_read`, nothing stopped and nothing
started; at `stop`, the members stopped before the failed one stay stopped, the one whose stop
failed is as its device left it, and the member's own application is not started; at
`startup_package`, every member the switch meant to stop is stopped, and the member's own
application was not brought to its home (its startup run may have restarted it); at
`lease_renewal` (MAPP-2d), every member the switch meant to stop is stopped, the member's own
application is at its home (its startup run reached it), and no task of the run ran; at the
renewal for the startup run (SWITCH-LONE fix round 1), the same but the member's own application,
not started.

**What a person sees of a failed switch on the policy path** (MAPP-2b; no view changes). The run's
failure, `application_switch_failed` with its step and its cause, as the run's failure record
under the run's links, and the pair's failed execution record (`policy.execution_recorded`, its
failure the same code): both in the ledger and in its Errors view. The member's
`dispatch_instance_cooldown` with `failure_code` `application_switch_failed` and
`next_eligible_unix_ms` in the schedule explanation (the Lab's `schedule`, MCP `ac_schedule`) for as
long as the cooldown runs. **No row in the run list**: the run list is built from task records,
and a policy run whose switch failed has none (it fails before its request lifecycle writes
`task.requested`); the startup run's own `task.*` records, when step 3 ran, are the startup run's.

**A stop or a shutdown in mid-switch** (MAPP-2b; read in the code, the stop request pinned by the
MAPP-2b gate). Mid-switch is after the other member's stop and before this member's startup run
ends.

- **A stop request** (`StopInstanceRun` naming the run, `ac_stop_run`): the run's control is in
  the run registry from its preparation (a policy run) or its receipt (a direct run), so the stop
  reaches it and answers at once that the run is still stopping. Nothing of the switch reads it:
  the stops already made stay made and the startup run (a run of its own, which no stop may end)
  goes on to its end, and the run renews its lease after it (MAPP-2d). The run then stops at its
  first check, as a run stopped during its preparation does: it ends `contained_task_cancelled`,
  the Runtime resets the device on the run's key (the renewed one) before the key's release
  (`reset_stopped_run`), and a policy run settles as one
  `stopped` execution record, its runtime its own time as for any settlement, no failure of the
  pair, no owed rerun, an interruption in the routine summary. The key is released at the run's
  end as a stopped run's, and no ladder starts. Left on the device: the other member stopped,
  this member's application at its home (unless its startup run failed, which fails the switch
  as above), then the stop's reset. No switch cooldown starts: the switch did not fail.
- **A shutdown request** (`RequestShutdown`, the Lab's `shutdown`): the device's key is
  held, so it is refused at once, `runtime_shutdown_denied` (`runtime_busy`), its
  `shutdown_request` record naming the decision `busy`, as during any run. The switch and the run
  go on as if it had not come: key, settlement, device and cooldown are those of the switch
  without it.
- **The Runtime's own stop** (its process ending, `RuntimeHost::close`), which is not refused: of
  the switch's steps only the startup run's ADB readiness probe reads it, and gives up once it is
  asked. Asked before that probe, it makes the startup run refused (`startup_package_adb_not_ready`),
  so the switch fails at `startup_package` and ends as any failed switch: the run settled failed,
  the key released, no ladder, the other member stopped and this member not started, and the
  cooldown it starts ends with the process. Asked after the probe, the startup run and the run go
  on to their end.

What a failed switch does to each party:

- **To the task:** one failed settlement of its (task, member) pair, with its streak and retry as
  for any failure.
- **To the member's ladder:** nothing at the run's end. The run has no `task.failed` terminal at
  the task stage, and startup runs never start a ladder ([emulator-control.md](emulator-control.md),
  "Triggers"). So a member whose application does not start backs off through its pairs' failures;
  only a foreground read that fails counts toward direction ① (FG-LOST, above).
- **To the other members:** their applications are as the step left them; a stopped member is
  started again by its own next switch. A fence holds the whole group ("A failure stays where it
  belongs").
- **To the member's other due work:** the member's switch cooldown (below).

**The member's switch cooldown** (MAPP-2b, built in Runtime 0.12.60). After a failed switch the
member does not compete for the device for `scheduling.device_group.switch_failure_cooldown_ms`
(milliseconds `1..=3600000`, default `300000`, five minutes). Without it, a member with many due
tasks would try each of them in turn, each try a kill and a restart of an application, and starve
the device's other members. It is the scheduling contract's takeover cooldown, kept per member:
position 2 of [scheduling-blackout.md](scheduling-blackout.md), "Order of the deferrals".

- **Start and end.** It starts when a run's switch fails with `application_switch_failed` (a
  policy run's or a direct run's; `HostShared::switch_before_run`), just before the run's failed
  settlement or failed receipt on the same thread, and ends at that instant plus the value in
  effect then. A change of the key applies to cooldowns that start after it. A start outside a run
  (an `ApplicationLifecycle` request, the ladder's rung) whose stop fails starts none.
- **Where it lives.** In the host's memory, one deadline per member on the Runtime's monotonic
  clock (`HostShared::switch_cooldowns`, `host.rs`), never stored: a restart drops it as it drops
  leases and queues ("Derived, never stored"). An ended cooldown is forgotten at the next policy
  cycle. The device's own cooldown (the takeover cooldown) stays one per device.
- **What it holds.** Every policy candidate of the member, an owed rerun, an immediate rerun, a
  remedy request or retry and a chain's successor included. Each is deferred at position 2, after
  the member's own control gates and before any wait for another member of its device, with
  `dispatch_instance_cooldown`: `instance_id` the member, `next_eligible_unix_ms` the cooldown's
  end, and the existing key `failure_code` `application_switch_failed`, an optional value of that
  code (registered by MAPP-2b) that tells it from a takeover cooldown. Its wake is the cooldown's
  end, and like any hold of positions 1 and 2 it raises no fact refresh demand
  ([scheduling/README.md](scheduling/README.md), "Fact Refresh"). The host passes the members in
  their cooldown to each evaluation (`policy_switch_cooldowns`, `PolicyEvaluationContext::
  switch_cooldowns`); the eligibility callback answers each asked candidate with the deferral
  (`fact_refresh::member_hold`), and the member is held whole in the evaluator's instance holds
  (`InstanceHolds`), so a candidate the round settles before asking (behind another member's
  winner of the device, the shared run limits or a chain handover) waits with the same reason.
  The evaluator's choice among members is not changed.
- **What it does not hold.** The device's other members compete for the device as before, so the
  device serves them meanwhile. A person's request for the member (a direct run, an
  `ApplicationLifecycle` request) is not held. A direct run goes through the switch, and its failed
  switch starts the cooldown again; a direct run of an instance alone that declares a startup
  package takes no switch (SWITCH-LONE fix round 1), so it never starts one.
- **No ladder.** The failure still starts no recovery ladder at the run's end (above; a foreground
  read that fails counts toward direction ①, FG-LOST), and the cooldown is no rung.
- **The key.** A member of the `scheduling` section (`device_group.switch_failure_cooldown_ms`,
  `actingd-config` revision 30, Runtime 0.12.60), settable, default from the defaults file, read
  when a switch fails. It names no application and has no per-instance or per-group form: a group
  has no configuration of its own beyond its members' `device_group` ("The configuration form"),
  and the section's nearest failure wait, `scheduling.fact_refresh.failure_backoff_ms`, has none
  either. Until 0.12.118 a group of one never made a switch, so it never met the key; since
  Workflow #479 IOS-ENTRY (0.12.119) an iOS handset alone on its device does, and since
  SWITCH-LONE (0.12.146) an instance alone that declares a startup package, and its failed
  switch starts this cooldown as a member's ("A group of one is today", "An iOS handset alone",
  "An instance alone that declares a startup package").

**A switch that keeps failing** (SWITCH-ALERT, built in Runtime 0.12.147; the coordinator's ruling
of 12-09). A failed switch has no run and no terminal, so no ladder at its end and no entry block
sees it (since FG-LOST a foreground read that fails counts toward direction ①, above).
Each instance that switches (a member, an iOS handset alone, an instance alone that declares a
startup package) keeps its failed switches in a row in the host's memory
(`HostShared::switch_failing`): when the first failed, how many, the latest one's step and that
step's own code, and whether a person was told.

- **What counts.** Every `application_switch_failed` of the switch before a run, at any step, the
  `foreground_read` of a lost connection included, but one whose step's own code (`failure_code`)
  is of the ladder class `planned_stop` (the game's update dialog, a page for a person, a handset's
  start gate), which has its own fact and its own word to a person: it neither counts nor ends the
  series. A refusal as itself (`instance_mismatch`, a member with no application) and a Runtime-level
  failure of the switch count nothing either.
- **What ends it.** A switch of the instance that succeeds; a scheduled or a direct run of it that
  succeeds (a run the host starts itself, a startup package or a rung's, ends none); since FG-LOST
  fix round 1 (the review's M1), a recovery ladder of it that ends `recovered`, and its emulator
  restart rung that left the emulator stopped and handed the instance to the idle plan because the
  start gate held its Start (#503 MEM-3; the wake runs the startup package before the next run),
  each ended before the ladder's end is recorded; a resume of it or the global one, ended before
  the resume lifts the pause (a resume refused after that leaves the series ended, the instance
  still paused); its removal; a restart (memory only). The resume a tool sends to hand back a hold
  it set itself (the Lab's `release-hold`, or a composite's release such as `place`'s,
  [install-cli.md](install-cli.md)) ends it too, as it ends an entry block: a resume does not say
  who sent it.
- **When a person is told.** At a lease sweep tick, once the series holds two failures at least and
  has lasted `scheduling.unavailable_probe.attention_after_ms` from its first (the threshold
  AVAIL-1's and ENTRY-A's attentions read), while nothing owns the instance: no pause, fence or
  idle stop, and no wait for a person, the instance's own or another member's of its device (the
  wait of a page only a person can deal with, [policy-suspension.md](policy-suspension.md),
  "Condition termination and owed reruns", which owns an instance as a pause does). As for
  AVAIL-1's attention the series' clock runs on meanwhile, and it is told at the first tick
  nothing owns it: one warning `instance_switch_failing_awaiting_person` under the instance
  (`elapsed_ms`, `limit_ms`, `count`, the latest `application_switch_step` and `failure_code`), a
  `runtime.failed` record handed to the daemon's log too, once per series. One failure with no
  task due after it tells nobody; a second failure after the threshold is told at the next tick.
- **Nothing else changes.** The cooldown, the run's failed settlement and the absence of a ladder
  at the run's end are as above; no configuration key and no interface revision is added. Since
  FG-LOST a foreground read that fails also counts toward direction ① (above), and since its fix
  round 1 a ladder that brings the instance back ends the series ("What ends it"): the word to a
  person is left to an instance no ladder brought back (a ladder that ended `exhausted`, an
  emulator restart the start gate skipped before its Stop, no ladder at all).

## The member in front (ORD-1c, built in Runtime 0.12.60)

The order within one device ("Ranking across members" above; [scheduling/README.md](scheduling/README.md),
"Order within one device") reads three inputs beside the device map, which the host keeps and
passes from ORD-1c on (register §1.373; the coordinator's rulings 1 to 4 on board #437, not the
owner's words). All three live in the host's memory only: nothing of them enters the ledger, a
fact, a snapshot or a decision identity, and an instance alone on its device never meets them.

- **The member in front.** One map from a device key to the member in front
  (`HostShared::device_fronts`, `crates/runtime-host/src/host.rs`), with one writer: the function
  the switch's two entries share (`switch_front`, `host/switch.rs`; "The switch before a run").
  When the switch's own steps end with the member's application in front or started (its
  `Ok(Ok)`), the member is in front of its device, whether or not the run's lease renewal after
  the steps then fails (the device's state is what counts); when the switch is refused or fails
  (its `Ok(Err)`), the device has none in front, since a stop may already have run. Workflow #526
  rest here: the idle check's switch to the member the device is told to rest on ("The member the
  device rests on") writes it by the same rule. Both entries
  write it: the switch before a run (a policy run, a direct run) and the switch before a start
  outside a run (an `ApplicationLifecycle` `launch` or `restart`, the ladder's application restart
  rung). Since fix round 2 the writer is also called after a step of a member's own run launched
  or restarted the member's application and its command succeeded
  (`front_after_own_application_effect`, `host/switch.rs`, called by `control_application` in
  `host/contained_task.rs`): the member's own application is then in front or started, as after
  its switch. A policy cycle reads it as it builds the device map (`policy_device_groups`,
  `host/policy_dispatch.rs`) and names the member in front by its alias. Workflow #526 A3a: the
  idle check reads it to take the one member whose rest is the device's ("Device-level actions",
  row 3); with none in front nothing rests. Workflow #526 rest quiet (since 0.12.189): with none in
  front the map tells two cases apart, for the idle check alone (the order within one device reads
  both as none in front). *Down*: the Runtime stopped the application in front, or a switch failed
  after its stops, so there is nothing to rest, and no withheld rest is recorded. *Not known* (no
  entry): since the start, or since something whose result the host cannot tell; the withheld rest
  is recorded as `front_unknown`. Down: a switch that failed after it had stopped every member it
  had to stop; the ladder's application restart rung that failed after it stopped the others,
  whatever it failed at (its own stop of the member's application included); the stop at a
  maintenance page and the idle action's close, whatever the stop's result; and an
  `ApplicationLifecycle` `stop`, or a step's own, that succeeded. Not known: such a stop that
  failed, and a `launch` or `restart` (the request's or a step's) whose command failed, since the
  command may never have been sent and the member's application may still be in front; a switch that
  failed before its stops were done; and the *device* cases below. But for those, a front already
  down stays down until a switch or a start puts a member in front again, also through a switch
  whose foreground read failed, with two ends more. It is not known again once a switch read what is
  in front and was then refused (the key's time, a stop that failed; Workflow #526 rest here: or the
  idle check's switch then left the device to whoever uses it); and once a scheduling pause of
  a member of the device, or the global one, ends (by a resume, which is also how a person hands an
  instance back, or at the pause's deadline; `front_after_pause`, `host/switch.rs`), since someone
  may have put an application in front by hand meanwhile. Nothing is read from the device for it.
- **Who forgets it** (register §1.373, fix round 1; the coordinator's ruling). One remover,
  `forget_front` (`host/switch.rs`), called in one line where what is in front changes without a
  switch's result (since 0.12.189 at a switch's refusal or failure too, as above). It forgets the
  device's entry whoever it names (*device*) or only while it names the member (*member*):
  - a Runtime-level failure of the switch's steps (its `Err`), since a stop may already have run
    then too (device);
  - an `ApplicationLifecycle` `stop` of the member, and a `launch` or `restart` whose own command
    fails after the switch put the member in front (`host/input.rs`; member);
  - by the same rule, a step of the member's own run: its `stop` of the member's application, and
    its `launch` or `restart` whose command fails, before the failure is returned
    (`host/contained_task.rs`, through `front_after_own_application_effect`; member; fix round 2);
  - the ladder's application restart rung when it fails after it stopped the others, and (fix
    round 2) when it ends with a Runtime-level failure after the stop, forgotten before that error
    is returned as it is (`host/recovery_ladder.rs`; since 0.12.189 whoever the entry names);
  - the stop of the member's application at a maintenance page its run met, before the stop is
    sent (`host/maintenance_hold.rs`; member);
  - the ladder's emulator restart rung, before its Stop (`host/recovery_ladder.rs`; device);
  - the idle action's close of the member's application, before the stop is sent
    (`host/idle.rs`; member).

  The last two are device-level actions a member does not turn on today ("Device-level actions");
  the forget is in place for when they are made group-aware. Nothing forgets it at the reset after
  a stopped run (`host/stop_instance_run.rs`), at a person's hold (`host/requests.rs`, not built)
  or at an operator's emulator control (`host/device_group.rs`, refused for a member).
- **The queue waits.** Kept beside the eligibility ages in the policy host (`QueueWaits`,
  `crates/runtime-host/src/policy_host.rs`), with their staging: an evaluated cycle's verdicts are
  applied when the next evaluation starts, and that evaluation passes the starts of the members not
  in front. Which decisions start, keep or end a wait is the clock of
  [scheduling/README.md](scheduling/README.md), "Order within one device", "The inputs". The
  admission of a pair's dispatch ends its wait; a member's switch that puts it in front ends every
  wait of its pairs, and an evaluation that read the member as waiting before that switch stages
  none of its pairs (the members that took the front since the last apply are skipped, and the
  next apply clears them); a member that loses the front waits anew from the first evaluated round
  after.
- **The default limit.** `scheduling.device_group.max_queue_wait_ms` in effect as the cycle starts
  (milliseconds `60000..=86400000`, default `1800000`, settable, `actingd-config` revision 32),
  the limit of a task that declares no `max_queue_wait_ms`. It names no application and has no
  per-instance or per-group form, as its sibling `switch_failure_cooldown_ms`.

**What a restart forgets.** Everything: a start holds none in front and no wait, as it holds no
lease, queue or switch cooldown ("Derived, never stored"). After a restart every member's queued
pairs wait from the first evaluated cycle, so a task can wait up to one more limit; with equal
limits the first pick of a device is the allocation order's, as MAPP-1's.

**What a stale entry costs.** The member in front is only a preference of the order: a member
named in front that is not (an emulator or an application crashed, a person worked on the device
by hand, a Lab raw input or a run's own inputs brought another package to the front; register
§1.373, fix round 2) is preferred while its tasks end by the waiting tasks' limits, and its next
run's switch reads the real foreground, brings it to the front and writes what is in front. So a
stale entry costs at most one switch, and lets a waiting task start at most one startup run late:
the order counted the named member's next run as needing no switch, and that run's switch takes
one startup run more; no task waits without end, since a waiting task's wait still counts against
its limit. The other way round, a stop command that failed and the emulator restart rung when it
returns before its Stop forget a member whose application may still be in front: that costs at
most one switch made early. A device with none in front orders every member's pairs as waiting.
Workflow #526 A3a: the idle rest of a stale entry's member presses only on a page its package
knows, so on another member's application, whose pages it does not know, it presses nothing, its
failure is recorded as a rest's, and the device's idle stretch counts as rested. Since 0.12.185
nothing else holds a press back: two members of one game look alike, and such a rest may press on
the other's.
Past a limit nothing is written: no record, no held-set rule, no code.

**A device of one.** The host names only devices of several, so on a host without one the map is
handed to the evaluator alone, exactly as before ORD-1c, the policy host stages no wait and the
switch writes nothing here: a group of one never reaches it, but an iOS handset's run since
0.12.119 and the run of an instance alone that declares a startup package since 0.12.146, whose
switch notes no member in front ("A group of one is today", "An iOS handset alone", "An instance
alone that declares a startup package").

## The member the device rests on (Workflow #526 rest here, built in Runtime 0.12.193)

A device of several rests on its member in front, the one that worked last (row 3 of "Device-level
actions"). `instance.<instance id>.idle.rest_device_here` `true` on one member D (at most one of a
group; [runtime-config.md](runtime-config.md), "The member a device rests on") rests it on D instead:
the idle check moves the device to D once it has been idle long enough, and D then rests by its own
`idle.action` and `idle.standby_package`. Until then, and whenever a condition below fails, the
member in front rests as without the key. Without the key nothing here happens.

**When** (`IdlePlanner::rest_here`, `crates/runtime-host/src/idle_action.rs`; the gaps in effect are
D's, its own or the section's, whatever its `idle.action`), all of it at one check:

- nobody has used the device for `idle.return_home_min_gap_ms`. Use is work: a claim held or queued on
  the device, any run, reconnect, self-check, ladder, input or application command on it, and a
  person's pause and resume. The idle check's own rests are none, and neither is a look (an
  observation, a monitor's probe). A start knows of no quiet time and begins one. **A person's own
  touches are not seen**: somebody who plays the member in front on the device itself, with no pause,
  is nobody to the Runtime, and once this gap has passed that application is stopped. To play on the
  device yourself, pause the application, or take it over, first;
- no work of the device is due, and its earliest next work, of any member whose plan a rest reads, is
  at least `idle.min_gap_ms` away, or none is planned;
- another member is known in front.

**What keeps the device where it is**: the member in front paused, or in a blackout; D paused, in a
blackout, not dispatchable (`IdleNotRun::undispatchable`), waiting for its client's update
(`health.application.update_required`) or deferred by a maintenance page it met
(`maintenance_pending`), or a handset that may not rest; a member that waits for a person, is held by
a player or is fenced; nothing known in front (after a start, until the next switch). Another
member's pause does not, and neither does the member in front naming `idle.action` `none`: the key is
the whole device's.

**The move** (`HostShared::switch_to_rest`, `host/switch.rs`) runs on an idle action's claim of D, on
whose key all of the above is read again, the quiet time too: work that came since the check gives the
move up. It is the switch before a run ("The switch before a run", steps 2 and 3) but for this:

- *Somebody may be using the device.* The screen is read first: dark or locked, nothing is done
  (`handset_unready`). It is not read, and taken as awake and unlocked, on an iOS handset and on one
  whose touch is ACIPB. Then the foreground read must find the member the Runtime holds in front. That
  member, and no other, is stopped, and D's startup package run. Any other application or the home
  screen (`outside_in_front`), another member (`other_in_front`) or no answer (`front_unknown`): no
  application is stopped or started, nothing of what was read is recorded, one
  `instance_idle_rest_withheld` (`operation` `run_idle_action`) says so, and what is in front is not
  known any more, so nothing rests or moves until the device's next work has switched. D itself is
  such another member (`other_in_front`, naming D): the Runtime did not put it there, so somebody
  opened it, and it is neither moved to nor rested on. An iOS handset names no application but the one
  asked of; the member held in front is asked for itself, and the device is moved only when it answers
  that it is.
- *A pause up to the stop counts.* Right before the stop a pause, a blackout, a player's hold and a
  fence are looked for once more; one that came meanwhile gives the move up, with nothing sent and
  nothing recorded.
- *What shows after the stop is told, and started over.* Right before D is started what is in front is
  read again (not on an iOS handset, which cannot name it). An application X there, neither the home
  screen nor D's own, is recorded (`instance_idle_rest_here_taken_meanwhile`, info, its package in
  `application_id`), and D is started over it; X is neither stopped nor pressed, nothing is set aside,
  and D is in front. The reason: what a forced stop uncovers is mostly an application left below the
  stopped one, not one a person opened in that second or two. Left there, the handset would stay on an
  application that may not keep its screen on, the member in front stopped already, which is far worse
  than covering, once in a rare while, one a person has just opened. A person at the device is guarded
  by what comes before the stop (nothing is stopped unless the member held in front is read there; a
  pause up to the stop), not by this read, so a read that fails is recorded and D started all the same.
- *It is a rest.* D's startup package runs with the rest's mark: on a handset it wakes nothing and
  dismisses no keyguard, whatever `device_state` says; a screen it finds dark or locked ends it
  (`device_asleep`, `device_locked`) and enters no hold. The holds for heat and for a low battery are
  entered as by any start (the one for another application in front is off on such a device, "The
  configuration form").
- No switch cooldown starts, and it counts in no series of failed switches ("A switch that keeps
  failing").

Done, D is in front: one `instance_idle_action` (`idle_action` `rest_here`), and D's next check rests
it. Work of the device that comes meanwhile waits behind the claim, as behind any rest, and is
dispatched after it; the order within the device then prefers D's work, as after any switch.

**When it fails**, `application_switch_failed` is recorded under D with its step and cause, and the
move is set aside: one `instance_idle_rest_here_set_aside`, no other move for 10 minutes, doubled for
each failure in a row, at most two hours. The device's next dispatch switches as always. After the
hold, and a quiet time anew, the move is tried again: from the member in front while the host still
holds it there (a move that failed before it read what is in front leaves it so; one that failed after
that and before its stop was done leaves the front not known), or, when the failed move had stopped it
and it did not come back, from the home screen (an iOS handset cannot tell its home screen, so there
the try is left at `front_unknown`). A front the Runtime left down otherwise is not moved from. D in
front, the key cleared and a start end the row of failures. A move that a person's pause stopped is no
failure. A dark or locked screen is set aside by the same holds and in the same row, and recorded
(`handset_unready`) once until the device is used again.

**Three failed moves in one idle stretch give it up** (`MOVES_FAILED_PER_STRETCH`, `idle_action.rs`).
The record of each says how many more may fail (`remaining_count`); the third's says 0 and no
`next_eligible_unix_ms`, and the device then stays where it is until its next work, which begins the
count anew (the row, and so the next hold, goes on). A stretch runs from one use of the device to the
next, but here the upkeep of its connection is no use: a restored link, a reconnect and a self-check
begin the quiet time anew, not the count, or a link that keeps breaking would let a D that never starts
stop and start the member in front without end. So in one stretch the Runtime stops an application at
most 6 times and runs a startup package at most 6 times, whatever fails (a package whose first step is
a restart stops its own application once more in it). A dark or locked screen, on which nothing is sent,
is none of the three. The count is in memory; after a start nothing is known in front, so nothing moves
before the device's next work, and the count begins there.

**The member the move had stopped comes back** (`HostShared::carry_out_rest_back`, `host/idle.rs`).
With D not started nothing would be in front, and nothing would keep a handset's screen on. So after a
move that failed once it had asked for its stop, whatever came of that stop, the member it had stopped
is started again, once, on a claim of its own, by the same switch with the same mark, whatever is in
front: D there is stopped first, the home screen has nothing to stop, and any other application is told
and started over as above, for the same reason. Only itself in front, opened by somebody or never
stopped, is left alone (`other_in_front`). A move tried again from the home screen that fails too
brings back the member the move before it had stopped. In front again: one `instance_idle_action`
(`idle_action` `rest_here_back`), and the hold of the failed move runs on.

Not started again: one `instance_idle_rest_here_not_back` under it, apart from the move's own failure.
No member is left stopped with nothing said. Without `idle_hold` its start failed. With it the start
was not tried: against a pause, a blackout, a fence or a dark or locked screen; while a member of the
device waits for a person, D on a page it met as it started above all (`person_wait`, naming the member
that waits: D is then in front and stays there, and the device waits as for any page for a person);
when work put another member in front first (`other_in_front`, naming it); or when the device was acted
on since the failure, by a restored link among others, and tells nothing in front (`front_unknown`).
Acted on and telling what is in front, it is started as ever. A move that a person's pause stopped
brings nothing back, since somebody is at the device; the member it had stopped is told so, naming the
pause. Only a stopping Runtime says nothing.

## Identity on the device (MAPP, not built yet)

On the device, a member is its `application_id` (the package name), with its `nemu_app_index` as
today ([device-binding.md](device-binding.md), "Backends").

- **Start, kill and foreground are by package name.** The kill and the start go through ADB by
  package name (`force_stop`, `launch_package`, `crates/device/src/adb.rs`). The foreground answer
  keeps the package and drops the Android user (the `u<user>` behind `topResumedActivity`,
  [application-lifecycle.md](application-lifecycle.md)).
- **So a same-package clone cannot be a member in slice 1.** A clone with the same package name
  under another Android user is refused (two members with one `application_id`:
  `application_shared`). What would have to change for it is a later slice ("Later slices").
- **Workflow #515 T3: on an Android handset, by package and Android user.** An Android handset's
  member is its `application_id` under its `android_user_id` (`0` when the entry names none): its
  start, its kill and its foreground carry that user ([device-binding.md](device-binding.md), "The
  application commands of an Android handset"), so a clone of one package under another user is a
  member of its own, and two members are `application_shared` only under one user. The member in
  front is the one whose package and user the device reports. An emulator's member stays its
  package alone, as above.
- **The emulator manager's mutable application commands stay unused**
  ([emulator-control.md](emulator-control.md)).

## Device-level actions (MAPP-1: the refusals at assembly; MAPP-1b: rows 5, 7, 10 and 15; MAPP-1c and MAPP-1d: rows 7 and 15; the switch's parts: MAPP-2a; their calls, row 4's included: MAPP-2b)

These act on the device, not on one application. The starting point: each such setting is read
from one place per group; a member that carries a conflicting one is refused at assembly; anything
not made group-aware yet is refused in a group of several rather than run per member. The table
lists each action, where it is today, and what slice 1 does in a group of several.

| # | Action | Where today | Slice 1 in a group of several |
|---|---|---|---|
| 1 | Configured start at daemon start (`start_emulator`) | `InstanceConfig::start_emulator`, config.rs:1118-1122; `resolve_emulator_autostart`, `enqueue_emulator_autostart`, `crates/runtime-host/src/host/emulator_autostart.rs:264`, `:350`; [emulator-control.md](emulator-control.md), "Configured start at daemon start" | **Refused**: `start_emulator` `true` (`device_action_unsupported`), and the instruction by `section_check` |
| 2 | Emulator watch: status read, restart, binding recognition | `crates/runtime-host/src/host/emulator_watch.rs:1-40`; `request_watch_autostart`, `request_watch_recognition`, emulator_autostart.rs:536, :575; "Emulator watch" | The status read stays per member (read-only, under the device's guard). A restart never happens, because it needs `start_emulator` (row 1). A recognition stays per member, on the device's key |
| 3 | Idle action (`close_app`, `stop_emulator`, `auto`) and its wake | `crates/runtime-host/src/host/idle.rs:1-125` (`idle_close_app` :1451, `idle_stop_emulator` :1623); [runtime-config.md](runtime-config.md), "The `idle` section" | **Refused**: `idle.action` in effect other than `none` and (Workflow #526 A3a, `actingd-config` revision 58) `return_home`. The member in front rests by its own `idle.standby_package` when it names one (Workflow #526 standby); another member's never runs. Since 0.12.193 a member may be named that the idle device is moved to first ("The member the device rests on"). A `close_app` wake runs the member's startup package ahead of the device's pick, and a stop stops every member's device. **`return_home` by device** (A3a): the device rests at the home of the member the Runtime holds in front ("The member in front"), by that member's own action and on every member's plan read together (any member's work due or closer than the rest's threshold, or a plan that does not count a member's last run, keeps it from resting; the rest's next due time is the device's earliest); nothing rests while none is known in front or a member is fenced or held by a player, the member in front's own pause holds it, another member's pause does not, and every other member's work waits in the device's queue while the rest holds the key. The plan of another member a scheduling pause holds is not read, nor its lack of one or a run it does not count, at the check and on the rest's key alike: its work waits for its pause, not for the device (a blackout is no such pause). Since 0.12.188 neither is the plan of another member on which the latest evaluation could dispatch nothing whatever the task (nothing selected, a decision held by `instance_unavailable`, `instance_entry_blocked` or `activity_profile_missing`), read again on the rest's key; the member in front so held itself keeps the device from resting as before |
| 4 | Ladder rung `emulator_restart` | [emulator-control.md](emulator-control.md), "Rungs" and "Ladder profiles"; `crates/runtime-host/src/host/recovery_ladder.rs` | **Refused**: a profile in effect whose rungs hold it. The rungs `return_home` and `application_restart` stay per member on the device's key; since 0.12.205 the former runs only with the member's own application in front and is skipped otherwise (LADDER-FRONT, "Where the switch runs"); before the latter stops and starts the member's own application, it stops the member in front, or every other member with the front unknown (MAPP-2b, "The switch before a run") |
| 5 | Operator emulator control (the Lab's `emu start`, `emu stop`, `emu restart`, on the command line and through MCP, and the console) | [emulator-control.md](emulator-control.md), "Operation and origin gate", "The operator's claim and the fence" (`ClaimKind::EmulatorControl`) | **Refused** before any device step with `device_group_action_refused` (registered by MAPP-1b; error, ladder class `none`, owner `runtime-host`; values `alias`, `operation` `control_emulator_instance`), before its intent. It would rebind and refresh only the asking member (`rebind_discovered_endpoint`, [device-binding.md](device-binding.md), "Backends") and leave the other members' endpoints and device facts as they were |
| 6 | Device binding: the handset's private file, and the discovery binding | `apps/actingd/src/config/device_binding.rs`; provider_startup.rs:105-141; `bound_alias`, `crates/runtime-host/src/host/instance_discovery.rs:171-194` | **Handsets** were refused (`handset_member`) until Workflow #479 G1 (0.12.115), which binds one handset device to several members through the private binding file ("The configuration form"); the refusal of every group of several stands but for a group of handsets bound to one iOS device (G7, 0.12.116) or one Android device (#437 AG-1, 0.12.135). Discovery-bound members resolve the same index. The discovery answer and the startup record name one `bound_alias` per index (instance_discovery.rs takes the lowest instance id; provider_startup.rs keeps the last deferred entry). Slice 1 names the group's first member in alias order in both; the console slice decides how the others are shown |
| 7 | Capture and input sessions (retained session, Nemu pairing, the touch tool on the device) | `keeps_device_session`, the multi-Nemu gate, `crates/runtime-host/src/host/resource_close.rs:115-155` | A member of a group of several keeps no session across lease ends (`keeps_device_session` false): each member opens its own on its turn, so that two members' sessions are not open on one device at once. A member's lease end closes the member's session under that lease, before its release or its transfer (`end_lease_device_use`), when that close is admitted; a keyless observation closes its own before it lets the device go (MAPP-1c, "The session close of a keyless observation"), and so does the monitor's probe (MAPP-1d, "The monitor's probe in a device group"). A run's lease that lapses in its end phase (MAPP-1d): its close under the lapsed lease is refused and fences the member, as before (#411 A64, `fence_lapsed_lease_close`); that end then hands the device to no one (no transfer, whatever claim waits), and before the device's admission guard is let go the member's session is closed under a session close ahead ("The session close of a keyless observation"), which no waiting claim refuses (`HostShared::cleanup_token_guarded`, `close_lapsed_run_session_guarded`, `crates/runtime-host/src/host/lease.rs`, `resource_close.rs`); the claim that waited first is then granted in its place by the queue's own grant (its own member, holder and lease time). Every other lease of a member that lapses with the member's session open (Workflow #458, Runtime 0.12.60: a client's, a Lab session's, an operator's or the Runtime's own claim) ends the same way at its expiry: the close under the lapsed lease is refused and fences the member (`fence_expired_lease_close`), the expiry hands the device to no one, and the member's session is closed under the session close ahead before the guard is let go (`close_expired_lease_session_guarded`). So does such a lease's own end before the lease sweep meets it (Workflow #461, Runtime 0.12.66): a client's disconnect or a backend failure's lease end, whose close under the lapsed lease is refused, and a failed input's clean-up, whose close under its lapsed lease is refused before its lease end is; each refusal fences the member, the lease's end hands the device to no one, and the member's session is closed under the session close ahead before the guard is let go. So does a close under a member's lapsed key before the lease sweep meets it (Workflow #475, Runtime 0.12.67): a failed run's hand-over of its key to its ladder, a pre-emption's hand-over, an application command's preparation, a backend switch, and a member switch's close of the stopped member's session under the run's key, whose refusal fences the stopped member; the key's end then hands the device to no one and closes every session the key owes under the session close ahead before the guard is let go. A close that cannot be confirmed fences the member (it is fenced already) and keeps its close lease, as every dedicated close lease is kept then; when the lease sweep ends that lease at its time to live, the device stays held for the member until its fence is lifted (Workflow #437 G1, "A failure stays where it belongs"): that end hands the device to no one, and no other member is given it meanwhile but on its own way out when its own fence holds the device too; nothing ends the Runtime. Whether two members' sessions could coexist on one emulator (two Nemu connections, two touch servers) is not verified, and slice 1 never tries |
| 8 | Backend switch (#402 HS-2) | `crates/runtime-host/src/host/backend_switch.rs`; [runtime-config.md](runtime-config.md), "Switching an instance's backends" | Per member, on the device's key: it closes the member's session and opens the new backends while no other member runs |
| 9 | Self-check, resume reconnect, connection preparation | [emulator-control.md](emulator-control.md), "Triggers", preparation stages | Per member, on the device's key, with the member's own session, closed at the lease end (row 7). RESUME-DEFER (since 0.12.164): a member's resume whose reconnect claim another member's lease keeps past its wait lifts the pause and queues the reconnect on a claim of the Runtime's own, which runs once the device is free, before the member's startup package and dispatch ([scheduling-pause.md](scheduling-pause.md), "A member whose device another member holds"); a self-check keeps its refusal |
| 10 | Resource fence (#403) and its recheck | [emulator-control.md](emulator-control.md), "Resource fence"; `crates/runtime-host/src/host/resource_fence.rs` | Per member as today (cause, ladder, recheck, lift). Every other member waits (`device_group_waiting` `fenced`) until the fence is lifted |
| 11 | Facts a device event invalidates (`device.connected`, `application.foreground`, `task.page` with `adb_unreachable`; `device_closed`) | [application-lifecycle.md](application-lifecycle.md), "The foreground gate"; [emulator-control.md](emulator-control.md), "The `device.connected` program fact" | Per member as today: the member that met the failure. Another member's `device.connected` is checked again by the read of its own next switch before a run or by its own next probe; since 0.12.185 no input checks it. Fanning the invalidation out to the group is a later slice |
| 12 | Performance pacing per instance (level, factor, share, `R_eff`) | [performance-control.md](performance-control.md), "Directive", "Tracked value" | Per member as today. It acts on no device: it slows a member's own steps, and a group runs one member at a time |
| 13 | Shared run limits (`max_concurrent_runs`, heavy-scene slots) | [scheduling/README.md](scheduling/README.md), "Shared Run Limits" | Unchanged; a group adds at most one run |
| 14 | Handset device state (sampling, holds, start gate) | `crates/runtime-host/src/host/device_state.rs:1-30`, `:1017` | Not reached: handsets were refused (row 6); since Workflow #479 G1 they are members, and every group of several is still refused at load but one of handsets bound to one iOS device (G7, 0.12.116), whose members have no device state (an iOS handset's is not sampled). Workflow #437 AG-1 (0.12.135): and one of handsets bound to one Android device, whose device state is read once per device and handed to every member ("Handsets of one Android device") |
| 15 | Keyless read-only observations (`observe`, `capture_sequence`) | [emulator-control.md](emulator-control.md), "The operator's claim and the fence" | Under the device's admission guard. **Refused** with `device_group_action_refused` (`operation` `observe_readonly`, with `scheduler.denied` and the failure's record) while another member holds the device, because it would open a second member's session on the device (row 7). Served on a free device it keeps no session: for its duration (each frame's capture, under the device's guard) no other member's run starts, and its session is closed before the guard frees the device (MAPP-1b, the coordinator's ruling of 11-12, register §1.330), under a session close ahead that neither a claim waiting in the device's queue nor the device's takeover cooldown refuses (MAPP-1c, register §1.350, "The session close of a keyless observation"). The monitor's probe, a keyless capture of its own (`run_monitor_probe`, `crates/runtime-host/src/host/monitor_control.rs`), is made group-aware by MAPP-1d ("The monitor's probe in a device group"): under the device's guard it is judged as a keyless observation is; while another member holds the device the round is not made, and on a free device its session is closed before it lets the device go |

**A device lent to an external runner** (Workflow #501 S4, [linear-steps.md](linear-steps.md),
"External steps", "The host"). From the start of an external step's program to the end of its
process tree the run marks its instance lent, and once the program answered its handshake it
closes the instance's own session under the device's admission guard (a close not confirmed fences
the instance, row 7's rule). Row 15 is refused while the instance is lent, with
`device_lent_external` (`operation` `observe_readonly`, `scheduler.denied` and the failure's
record), and the monitor's probe of it makes no round and stays due, as for another member's hold.
Every other path that opens a session (a backend switch, a self-check, the watch's recognition, a
person's emulator control) waits for the run's key as before; another member of the device meets
the run's hold of the device (rows 7 and 15). The run's own next capture after the step opens a new
session.

**The limits of slice 1 on a device with several members.** The Runtime does not start, stop or
restart that device's emulator (rows 1, 2 and 5); it does not close the application or the
emulator when the device is idle (row 3; since Workflow #526 A3a it rests the device at the home of
its member in front, and since Workflow #526 rest here stops that one to start the member the device
is told to rest on); and it does not restart the emulator after a major
failure (row 4). A person restarts it by hand in the emulator manager. These are limits of slice
1, not of the design: the later slice "device-level actions by device" ("Later slices") lifts
them, and it comes before the first real use of a group of several.

## Handsets of one Android device (Workflow #437 AG-1, built in Runtime 0.12.135)

The coordinator's rulings of 12-05. The members of a group bound to one Android serial keep their
own entries everywhere (records, availability, holds, pauses, facts); what is per device is:

- **Device state** ([runtime-config.md](runtime-config.md), "The `device_state` section"; row
  14): a sample reads the device once, through its first member in id order (the device key's),
  and hands the reading to every member; what a member's start gate or keepalive finds of the
  device (thermal and
  battery, the screen check's `locked`, the foreground's `in_use`, the gate passed, the last
  interaction) is handed to every member too. Each member records its own `device_*` record and
  has its availability decided again; the run's own member's entry is its run's failure, as
  before. The foreground's "another application" is one no member of the device is assigned, so a
  member left in front is no other application; a person playing one of the members' applications
  by hand is not told apart (the in-use gate is off by default).
- **The link** ([runtime-config.md](runtime-config.md), "The `device_link` section"): under
  `kick_once` one `offline` episode of the device sends one reconnect, the first member's in id
  order; each member still waits, records and is prepared again as its own handset. Since 0.12.198
  a member an instance pause holds is left alone until the pause ends, and keeps no other member
  back; and a member's preparation that is due while the device is held for another member's
  unconfirmed close waits for that hold's end, told once (`device_held_for_member_close`, `alias`
  the fenced member) and refused nothing.
- **A member added or removed** while the Runtime runs (since 0.12.197, Workflow #513; before, both
  took the restart path): a handset joins the members of its phone and leaves them without a restart,
  while nobody has the phone and without moving the key of another
  ([runtime-interface.md](runtime-interface.md), "Changing one instance while the Runtime runs", *The
  applications of one phone*); from then on the members take turns as after a start. The member whose id is the device key
  of others leaves by a restart. The Lab (Workflow #437 AG-2, since 0.12.135): `instance add
  --handset android --device-group` follows the Runtime's answer, and `instance device --handset android
  --device-group` restarts wherever the Runtime takes no such change (always until 0.12.201); since 0.12.198 the addition gives the group to an application that
  ran alone on the phone too, which takes one restart, and `instance remove` takes a member out with its
  binding row ([install-cli.md](install-cli.md), "The applications of one phone", "An Android handset",
  "An Android handset without a restart" and "What device drives an instance"). A stop between the swaps of the two files, on either
  path, keeps every start from succeeding until `op resume` or `undo`, as for an iOS
  device ([device-binding.md](device-binding.md), "The private binding file").
- Unchanged: a member still names `idle.action` `none`, or since Workflow #526 A3a `return_home`
  (row 3: the device rests by its member in front); two members' sessions never coexist (the
  device's lock and lease, row 7); the application's start and stop, the foreground read and the
  ladder are a member's as before. adb's raw text names the shared serial under the label of the
  member bound last ([device-binding.md](device-binding.md), "Identity, label and fingerprint").
- Not verified on a phone: a force-stop and a start through the startup package on its system, the
  foreground's parse, the cost and reliability of opening and closing the input and capture
  backends at every run, each startup package from a cold start, the watch's output for one serial
  of several aliases, and heat and the keyguard across members' turns.

## The session close of a keyless observation (MAPP-1c, built in Runtime 0.12.60)

A keyless observation of a member on a free device (row 15) captures under the device's
admission guard, and every grant of the device's key either waits for that guard or tries it and
leaves it (the queue's own grant, a claim's or a client lease's immediate grant, a policy
admission's bounded try): so while the guard is held no lease of any member begins. Before the
observation lets the guard go, the member's session is closed (`close_keyless_session_of_group`,
`crates/runtime-host/src/host/resource_close.rs`) under a **session close ahead**
(`SeedScheduler::prepare_session_close_ahead`, `crates/scheduler/src/lib.rs`):

- a resource-close-only lease of the member (kind `resource_close`, the scheduler's lease TTL,
  the Runtime's close connection), prepared only on a free device: a holder of any member refuses
  it, so it never interrupts, shortens or ends a run's lease;
- granted whatever waits in the device's queue and while the device's takeover cooldown runs. It
  takes no entry out of the queue, ends no cooldown and carries no write authority
  (`validate_write` refuses it, `resource_close_only`); the cooldown's refusal is lifted for its
  own token's close only (`begin_resource_close`), and while the cooldown runs it hands the device
  to no one (no transfer at its end);
- released, once the close is confirmed, with `LeaseReleaseReason::SessionClosed`, which names no
  transfer. The guard's drop then grants the claim that waited first, in its place in the queue,
  by the queue's own grant (`scheduler.admitted`, `lease.granted` under that claim's request, its
  own member, holder and lease time), as it would have been granted had the observation not run;
  in a takeover cooldown the claim waits for the cooldown's end, as before;
- a close that fails fails the observation (fail loud), its records written by the close path; an
  unconfirmed close fences the member and keeps the lease, as every dedicated close lease is kept
  then. A member whose own lease holds the device (a run, a ladder's settle probe) leaves its
  session to that lease's end, which closes it under that lease when the close is admitted (row
  7; a run's lease that lapses in its end phase while another member's claim waits, which MAPP-1c
  left open there, is closed by MAPP-1d under the same session close ahead).

**Which way, and why.** The work order allowed two: close the observing member's session before
another member's lease begins, or never leave one open. MAPP-1c closes it before, under the guard
the observation already holds: the guard is what keeps every other grant out, so "the close,
then the waiting claim's grant" holds without touching the queue's order. Never opening one would
mean a capture under a lease of its own: a keyless observation would become a keyed one, queue
behind claims, be refused in a takeover cooldown and write a lease's records, which no released
reader of an observation expects. MAPP-1b already closed under a dedicated close lease; only the
two refusals below were in its way.

**The two cases MAPP-1b left open** (register §1.330, point 11), now closed:

- *A claim queued during the capture.* A claim of any member asked while the capture ran meets the
  guard and waits in the queue. The dedicated close lease was refused (`lease_transfer_not_safe`),
  the refusal recorded once and the session left to the member's next lease end, while the waiting
  claim, another member's included, was granted as the guard dropped: two members' sessions were
  open on the device for that claim's lease. The close ahead is not refused by the queue, so the
  observing member's session is closed before that claim's lease begins.
- *The device's takeover cooldown.* The cooldown refused the dedicated close lease
  (`lease_cooldown`): the observation failed after its capture and its session stayed open. The
  close ahead is granted through the cooldown.

**Why the cooldown allows the close.** A takeover makes every token of the earlier owner epoch
invalid, while a client of that epoch may still hold on to its lease until its next heartbeat; so
the start gives each device the earlier epoch held a cooldown longer than the longest client
heartbeat interval (`takeover_cooldown_ms`; a start with a shorter one is refused), during which no
lease is granted and no write admitted, so that no new holder writes to the device before such a
client has learnt its lease is gone. The close ahead does none of that: it retires only the session
this epoch's keyless observation opened in the same cooldown (an observation takes no key, and the
cooldown never held it back), sends no input and no application command, admits no write and
grants the device to no holder, whose first grant still waits for the cooldown's end. So the
cooldown keeps its purpose, and the close does not defeat it.

**What stays as it was.** An instance alone on its device keeps its session after a keyless
observation, as before, and meets none of this (`close_keyless_session_of_group` returns before
it). The capture-failure close of an observation and every other close path are unchanged. MAPP-1d
uses the same session close ahead for the monitor's probe ("The monitor's probe in a device
group") and for the session a lapsed run lease of a member left open (row 7).

**What was open, and is closed by MAPP-1d.** The session close of a keyless observation alone did
not make "two members' sessions are not open on one device at once" hold everywhere: a run's lease
that lapsed in its end phase while another member's claim waited, and the monitor's probe, left a
member's session open beside another member's lease, and the queue's grant judged the device's
queue by one member's gate (register §1.350, findings 2, 4 and 5). MAPP-1d (register §1.359)
closes the three (row 7, row 15, "One queue, one worker, one lease per device").

**The one lock order** of the paths that touch more than one member (register §1.350, "The lock
order", with file and line for each): an outer gate of the policy (`detection_write_gate`, or
`governance_write_gate` then `policy_outcome_gate` then `policy`) is taken before the device's
admission guard, which is only tried under them; then the device's admission guard, then the
device's queue-order lock, then the scheduler's lock, then the owner's. Every other lock of these
paths is taken and released on its own, never held while one of these is asked. The queue-order
lock is keyed by the device since MAPP-1c, as the queue it orders and the admission guard are; it
was keyed by the member, so a member's pump could grant another member's claim before that claim's
context was registered. MAPP-1d's paths (the monitor's probe, the lapsed run lease's end and the
close of its session, the gates of each member read before the queue-order lock) keep this order
(register §1.359, "The lock order").

## The monitor's probe in a device group (MAPP-1d, built in Runtime 0.12.60)

The monitor's probe (`run_monitor_probe`, `crates/runtime-host/src/host/monitor_control.rs`) is
a keyless capture of one instance on the resident monitor's thread, under the device's admission
guard, held to the probe's end (a plain guard, whose drop pumps nothing, as before). For a member
of a device group of several:

- **The judgement.** Under the guard, before anything is issued or recorded, the probe is judged
  as a keyless observation of the member is (`device_held_by_another_member`,
  `host/device_group.rs`, which `refuse_keyless_observation_of_group` uses too): another member
  holds the device when a lease of the device names another member (lapsed or not), or the
  device's occupancy names another member (its registered run, or its claim that waits first,
  each judged by its own member's gate).
- **The device held by another member: this round is not made.** Nothing is captured, no
  session is opened, no request, start, failure or recovery coordination is recorded, no lease is
  taken, and the member's monitor state is left as it is: its run count, its last verdict and its
  last error are not touched, so the round counts toward no failure and replaces no verdict. The
  probe stays due, and it is not passed over as a probe a blackout covers is
  ([scheduling-blackout.md](scheduling-blackout.md), "Complete silence": that one is set aside
  before the tick's bound and takes nothing): at every tick of the resident loop (every 25 ms,
  `MONITOR_POLL_INTERVAL`) the waiting probe takes one of the tick's 16 places
  (`MAX_MONITOR_PROBES_PER_TICK`) and the device's admission guard (a blocking lock) for its
  judgement, until the device is free. The monitor's status shows it as a probe that is due and
  has not run (`next_due_unix_ms` passed, the run count unchanged); the row has no member that
  says why a probe waits (`RuntimeMonitorInstanceStatus`, `runtime-client`), and none is added
  (what a person sees: "Later slices", "The console and the command line").
- **The device free: the probe runs and closes its session.** The probe runs as before, and
  before it lets the guard go the member's session is closed under a session close ahead
  (`close_keyless_session_of_group`, "The session close of a keyless observation"), which neither
  a claim that waited meanwhile nor the takeover cooldown refuses; a claim that waited is granted
  afterwards, in its place, by the queue's own grant (at the next pump: the sweep's tick, or
  another guard's drop). A device the member's own lease holds leaves the session to that lease's
  end, which closes it. A failed close is recorded by the close path, an unconfirmed one fences
  the member there; the probe keeps its own records, and only a failure that poisons the Runtime
  is returned.
- **Neither former fatal path is reached.** A capture that fails closes under the member's own
  lease or, since Runtime 0.12.110 (Workflow #456), under the session close ahead when the member
  holds no lease of its own (a lease of another member, which refused that close busy and ended
  the Runtime, cannot hold the device under the guard once the round is made; a waiting claim,
  one its own gate holds back included, and the takeover cooldown do not refuse the session close
  ahead, so the refusal #411 A52 recorded once is no longer met on this path); the recovery
  coordination (`monitor_recovery_admission`) runs under the same guard and reads no lease of
  another member (whose token made it fatal). The capture failure of a keyless capture during a
  takeover cooldown closes the same way since 0.12.110 (board #456;
  [read-session-resource-close.md](read-session-resource-close.md), "Device session lifetime").
- **An instance alone on its device** meets none of this: the judgement and the close return
  before any lock, and its probe is exactly as before.

## A failure stays where it belongs (MAPP-1b: the group's waits, `held` and `fenced`; G1: the device held for an unconfirmed close, built in Runtime 0.12.67)

- **An application's failure** (its run, its startup, its ladder up to the application restart)
  touches that member only: the run's failed settlement, the member's pairs, and the member's
  ladder on the device's key. The ladder holds the device for its climb, so the other members wait
  (`held`), as behind any claim.
- **A device's failure** (capture, input, ADB, the emulator) is met by the member whose work met it,
  and handled as today for that member: its run fails, its ladder runs on the device's key, a fence
  fences it.
- **A fence of one member holds every member of the group** (`device_group_waiting` `fenced`). The
  resources a fence is about (capture, input, ADB children, a session) are the device's, and slice
  1 does not tell a device's cause from an application's. The fence's ladder, recheck and lift stay
  the fenced member's, and the lift frees the group.
- **An unconfirmed close of one member keeps the device from the other members until it is
  confirmed** (Workflow #437 G1, Runtime 0.12.67, register §1.433). A member whose fence stands
  for resources of its own whose state is not confirmed (`ResourceFence::holds_device`) holds the
  device until that fence is lifted, whichever step left them so; only a preparation of that
  member whose self-check passes lifts it, as for every fence, and nothing else ends the hold
  (fix round 1, the coordinator's rule). The settlements that mark a fence so, whether they fence
  the member or meet its fence, are: `settle_unconfirmed_resources`, a close or a device step
  whose resources were left unconfirmed (a lease end's close, a dedicated close lease's, the
  session close ahead, a capture of a run, of a keyless observation or of a monitor probe, an
  input, an application command, the application stop of a ladder, of an idle action or of a
  switch); `settle_unconfirmed_adb`, an ADB check whose child or pipe clean-up was left
  unconfirmed (the startup package's probe, an external step's check, the emulator control's ADB wait,
  the ADB checks of an idle action, of a ladder or of a self-check, a switch's foreground read);
  and
  `fence_contained_failure` when the contained failure's resources were left unconfirmed (an
  instance failure a boundary contains, a stopped run's failed reset). A fence whose resources are
  confirmed holds nothing: a close refused before it began (`settle_refused_close`: #411 A64 at
  the lease's expiry and again at the run's end, Workflows #456, #458, #461, #475) fences the
  member as before, but the close that follows (the session close ahead) closes the session before
  the device is handed on, and holds the device only if it, too, ends unconfirmed; and a fatal
  failure of the member's own application backend whose resources were confirmed
  (`fence_application_backend_failure`, #411 A46). While the device is so held, it is given to no
  other member:
  - each other member's entries in the device's queue are judged by the gate `DeviceHeld`, which
    lets none of them through but a holder-owned continuation (`HostShared::member_gate`): the
    queue's own grant passes them over in their places, and a lease's end (the kept close lease's
    expiry included) transfers the device to none of them, so it names no transfer to them. A
    fence is marked under the device's admission guard, and every grant reads the gates and
    whether the device is held under that guard: the queue's own grant and a claim's immediate
    grant, which read them first to decide whether to take the guard, read them again once they
    hold it (fix round 1), and only the entry chosen under the guard is prepared and granted;
  - a client's `QueueLease` of another member is queued in its place, and so is every Runtime
    claim of it (a ladder, a startup package): they wait, and are granted by the queue once the
    fence is lifted, as MAPP-1d's lapsed run lease grants the claim that waited first;
  - a request of another member that asks for the device at once or as a person's or a client's
    work (`AcquireLease`, a Lab operation, a direct run, an input or application command, a
    self-check, a resume, a backend switch, a policy dispatch admitted in the same moment) is
    refused with `device_held_for_member_close`, `alias` the fenced member, `scheduler.denied`
    under the request, projected as `lease_busy`; so is the dedicated lease of its own connection
    preparation at the start, recorded once as that preparation's failure, which leaves the member
    unavailable. Such a member comes back by itself (fix rounds 1 and 2): once the hold has ended
    and the device is idle (no lease holds it, no takeover cooldown runs, and no entry of its
    queue is eligible now, each by its own member's gate, so that an entry parked behind its own
    member's closed gate keeps nothing back; the train's fix round 1), the
    lease sweep only queues, as it queues a fence's recheck, one self-check claim of the Runtime's
    own for it, and the device's worker makes the start's preparation on that claim's key
    (`queue_members_after_device_hold`, `run_held_start_preparation`); the sweep waits for no
    device step. A member is passed over while the hold stands, while its scheduling is paused
    with a released pause (as the start passes it over; its resume prepares it) and inside a
    blackout of it ([scheduling-blackout.md](scheduling-blackout.md), "Complete silence", as a
    recheck is), and it is queued once: not again while its claim waits or runs, and never once a
    preparation of it is granted its key or lease (memory only). A preparation that fails is
    recorded as every preparation is and leaves the member unavailable, and nothing queues it
    again (its ladder, a person's self-check or resume, or a restart prepares it); a claim the
    queue refuses is recorded once, and is queued again once another member's hold has ended only
    when its refusal is `device_held_for_member_close` (the claim is a self-check, an operator's,
    which a hold that came back refuses at once; read from the refusal's own code since the
    train's fix round 1);
  - an operator's claim of another member that met the device's admission guard taken waits in
    the queue instead of being refused, held in its place; when its wait ends while the hold
    stands, its refusal `lease_queue_expired` names the hold as its cause
    (`device_held_for_member_close`, the fenced member; fix round 2);
  - its policy candidates wait `device_group_waiting` with `device_group_wait`
    `close_unconfirmed`, `alias` the fenced member (before `fenced`), in the decision, the not-run
    explanation and the admission's refusal; the fenced member keeps its own codes
    (`dispatch_resource_fenced`, its availability withheld by the self-check gate);
  - its row of `Status` (the Lab's `status`) carries `device_held`
    `{device_group_wait: close_unconfirmed, alias}`, `alias` the fenced member (fix round 1;
    `runtime-client` 10 since fix round 2, "Interfaces"), while the fenced member's own row
    carries its `resource_fence`;
  - its keyless observation is refused and its monitor probe's round is not made, exactly as while
    another member's lease holds the device (`device_held_by_another_member`, rows 7 and 15);
  - no switch starts, since no run of it is granted.

  The fenced member's own way out is unchanged: whatever its fence lets through today (a ladder's
  claim, a person's work, a self-check, a resume, a recheck) passes on the device, other members'
  waiting entries never queue ahead of it. **When two members of a device are both fenced for
  resources not confirmed, each one's own way out (its self-check, its ladder's claim, a person's
  work on it) is not held by the other's hold** (fix round 1, the coordinator's rule): a member
  whose own fence holds the device is judged by its own gate (`HostShared::device_held_for` names
  no other member for it), so either can prove its close, and every member none of whose fences
  holds the device stays held until both are lifted. The waits of
  the other members' tasks in the order within one device end while they wait `close_unconfirmed`,
  as with any fence (it keeps no queue wait), and begin anew once the fence is lifted. Fences are
  memory only: none survives a restart of the Runtime, whose start gives the device the takeover
  cooldown when the earlier epoch held it and prepares and self-checks every member, the fenced
  one included, as every start does. An instance alone on its device meets none of this.
- **Other devices go on.** One device's fault never stops the Runtime or another device's group
  (#419). A failure of the whole Runtime stays the Runtime's, as today.

## Pause and hold (MAPP-1b: the pause's wait per member and the hold's gate of the group; the hold's acquire, its second-hold refusal and its release, not built yet: the player hold itself is Workflow #429 R-7b's, and the switch MAPP-2's)

- **A scheduling pause** stays per instance (alias) and global, as today
  ([scheduling-pause.md](scheduling-pause.md)). Pausing one member leaves the other members
  scheduled, and its drain waits only for the paused member's own work ("One queue, one worker,
  one lease per device"). RESUME-DEFER (since 0.12.164): resuming one member while another member's
  lease holds the device is not refused for that holder: the pause is lifted, and the member's
  reconnect waits in the device's queue on a claim of the Runtime's own, with the member's routine
  gate closed until it is granted, so it comes before the member's startup package and dispatch
  (`scheduling_resume_reconnect_deferred`, [scheduling-pause.md](scheduling-pause.md), "A member
  whose device another member holds"). A fenced member and the member's own holder still refuse it
  `lease_queue_expired`, and a device held for another member's unconfirmed close still refuses it
  (`device_held_for_member_close`, or `lease_queue_expired` caused by it when the hold came while
  the claim waited). A pause of the member asked meanwhile cancels the waiting reconnect claim
  first, so the pause does not wait for the other member's holder, and the member's next resume
  reconnects it.
- **A player hold** holds the device, not dispatch ([player-hold.md](player-hold.md): "a hold holds
  the device"). A hold on one member holds the device for the whole group: while a person uses
  one member by hand, the whole device waits.
  - The acquire drains the device's holder, whichever member's work it is, as it drains the
    member's own work today (finished or cancelled within `drain_timeout_ms`). Not built yet: it
    comes with the slice that builds player holds (Workflow #429 R-7b).
  - While held, no member is dispatched (the other members' candidates carry `device_group_waiting`
    `player_hold`, `alias` the holding member; MAPP-1b), and no claim of any member is granted
    except those a hold admits today (with R-7b).
  - A second hold on another member of the same group is to be refused, as a second hold of one
    instance is (`player_hold_already_held`), naming the hold. Not built yet: no build refuses it
    until the slice that builds player holds (R-7b).
  - The release runs the holding member's startup package as today, through the switch, since a
    person may have left any application in front. Not built yet (R-7b; the switch's stop part,
    `stop_others_before_start`, is built by MAPP-2b for it to call).
  - The hold's record and state stay the holding member's (`runtime-client` and `ledger` are
    unchanged). What it takes in code: the hold's drain and gate read the device's holder (the
    scheduler's per-device answer), and every member's control gates read the group's holds.

## Interfaces (MAPP, not built yet)

- **`actingd-config` 29** ([component-interfaces.md](component-interfaces.md), row 29 and
  "Planned: Workflow #437 MAPP"): the entry member `device_group` and check-config's report member
  `device_group` (MAPP-1, in force from Runtime 0.12.56). A build before it refuses a file that
  names the member (`config_decode_failed`: the entry denies unknown members). A file that names
  it nowhere keeps its revision, so the Runtime reads 5 to 29 and declares [5, 29]. The console
  and the installer, the other two parties, follow.
- **`actingd-config` 30** ([component-interfaces.md](component-interfaces.md), row 30; MAPP-2b,
  Runtime 0.12.60): the `scheduling` section's member `device_group.switch_failure_cooldown_ms`
  (0.12.56 shipped revision 29 without it, and MAPP-2a moved no revision). A build before it
  refuses a file that names the member (`config_decode_failed`: the section denies unknown
  members); a file that does not name it keeps its revision, so the Runtime reads 5 to 30 and
  declares [5, 30]. The console must reach revision 30 before it edits the key, and before a
  release pairs with this Runtime (the UI repository's work).
- **`actingd-config` 32** ([component-interfaces.md](component-interfaces.md), row 32; ORD-1c,
  Runtime 0.12.60): the `scheduling` section's member `device_group.max_queue_wait_ms` (31 is #453
  S2's). A build before it refuses a file that names the member (`config_decode_failed`: the
  section's `device_group` member denies unknown members); a file that does not name it keeps its
  revision, so the Runtime reads 5 to 32 and declares [5, 32]. The consoles and installers that
  read `actingd-config` must accept 32 before an installation is moved to a release that carries
  it (the UI repository's work).
- **`ledger` does not move.** Every record that a group of several writes and a group of one never
  writes has an existing shape:
  - reasons with new codes and value words in decisions and their records
    (`decision_candidate_not_selected`, the not-run history's rows), which the reader only spells
    (the `ledger` rows 5 and 6 of [component-interfaces.md](component-interfaces.md); a received
    outcome is relayed unchanged and only an emission is checked against the catalog,
    `crates/actingcommand-contract/src/outcome/check.rs:3-6`);
  - the switch's host-minted `ApplicationLifecycle` records, the `runtime.lifecycle_observed` phase
    `startup_package_scheduled` and the startup run's `task.*` chain, all existing types, members
    and phases;
  - the failed settlement with `application_switch_failed`, an existing result kind with a new
    code;
  - the switch cooldown's reason `dispatch_instance_cooldown`, an existing code with one more
    optional value (`failure_code`, an existing key).

  `EventLinks` keep `instance_id` alone, the member's, and deny unknown members
  (`crates/actingcommand-contract/src/event/envelope.rs:46-49`), so no group member is added to
  them.
  An older reader (a Runtime that declares `ledger` [3, 8], the console, the Tools) reads each of
  these as it reads the same record with another code.
- **`runtime-client` does not move.** `Status` keeps its shape per instance: a waiting member's
  `not_running` row has `why` `device_group_waiting` with its values, and every request takes an
  alias, the member's. Showing the group in `Status` (a member `device_group?` per row) is proposed
  for the console slice, which then raises `runtime-client`. G1 fix round 2 (Runtime 0.12.67)
  raises it to [3, 10] for the row's member `device_held` ("A failure stays where it belongs";
  [component-interfaces.md](component-interfaces.md), row 10); its `min` rises to 10 in the slice
  that lets a group of several load. Workflow #479 G7 (0.12.116), that slice for a group of iOS
  handsets, moves nothing: the Runtime declares [12, 18], whose `min` is past 10 already, and no
  answer gains a member.
- **`runtime-outcomes`:** new codes and words in the catalog only, and the optional value
  `failure_code` of the existing `dispatch_instance_cooldown`.
- **Untouched:** `package`, `install-selection`, `install-control`, `install-cli`, `tools-layout`
  and `player-hold`.

## Later slices (named, not written here)

- **Order within one device.** Its rules are written by ORD-1b ("Ranking across members" above;
  [scheduling/README.md](scheduling/README.md), "Order within one device"), and the host's slice,
  ORD-1c, passes the order's inputs ("The member in front"). The time a switch takes counts in no
  order and not in a run's own duration (board #437, 2026-11-13). Not built: a forgetting of the
  member in front where the Runtime does not see what changed in front (an emulator or an
  application that crashes, a person's work by hand, a Lab raw input, a run's own inputs that
  bring another package to the front; register §1.373 lists them with what they cost, and "Who
  forgets it" the places that forget since fix rounds 1 and 2).
- **The normalized weight.** Superseded by the order within one device (ORD-1b, "Ranking across
  members" above): no weight is compared across the members of one device.
- **Device-level actions by device.** It lifts the limits of slice 1 ("Device-level actions") and
  comes before the first real use of a group of several. Rows 1, 3, 4, 5, 11 and 15 of the table,
  per device:
  - one configured start and one watch restart per group;
  - the idle action per device: close the application in front, and stop the emulator only when no
    member has work soon (Workflow #526 A3a built the rest at the home of the member in front,
    `return_home`, row 3; closing and stopping stay for this slice);
  - the emulator restart rung and the operator's control, with every member rebound and its facts
    refreshed;
  - the invalidation fanned out to every member;
  - observation of a device held by another member.
- **The console and the command line.** How a device with its applications is shown and named, and
  `Status` with the group (`runtime-client`). While a member's monitor probe waits for its device
  ("The monitor's probe in a device group"), a person sees today only that the row's due time has
  passed and its run count is unchanged, with no reason, so the row has to say that the probe waits
  for the device.
- **Clones.** A member's identity becomes its package name with its Android user (or its clone
  index). The start, the force-stop and the foreground query then carry the user (keeping the
  `u<user>` the foreground parse drops today, `crates/device/src/adb.rs`). This waits for a test on
  a device of how a clone is addressed: whether a clone is another package or another user is not
  verified.

**Release.**

- MAPP-1a shipped in Runtime 0.12.56 with every group of several refused at load (corrected by the
  coordinator on 11-12, register §1.330).
- MAPP-1c is built in Runtime 0.12.60 (register §1.350): a member's keyless session closed under a
  session close ahead that neither a waiting claim nor the takeover cooldown refuses, and the
  device's queue-order lock keyed by the device; the load still refuses every group of several, so
  no installation reaches it, and nothing is added to the catalog, the configuration or an
  interface.
- MAPP-1d is built in Runtime 0.12.60 (register §1.359): the monitor's probe of a member made only
  on a free device and its session closed before it lets the device go, a lapsed run lease of a
  member handed on only after the member's session is closed, and each claim of a device's queue
  judged by its own member's gate; the load still refuses every group of several, so no
  installation reaches it, and nothing is added to the catalog, the configuration or an
  interface.
- MAPP-2a is built in Runtime 0.12.59 (register §1.342): the switch's parts, their one entry and
  the code `application_switch_failed` with the vocabulary `application_switch_step`, with no
  caller in the Runtime; the load still refuses every group of several, and the catalog gains one
  code and one vocabulary.
- MAPP-2b is built in Runtime 0.12.60 (register §1.353): the switch's callers, the run's clock that
  leaves the switch out, a member's lease sized for the startup run and the run, the failure's
  settlement and the member's switch cooldown with its key, in `actingd-config` revision 30; the
  load still refuses every group of several, so no installation reaches any of it.
- MAPP-2d is built in Runtime 0.12.60 (register §1.360): the lease across a switch (a member's
  dispatch granted an instance alone's lease, the startup run taking what is left of it, the
  run's renewal after it with the token the renewal returns, and the step `lease_renewal`); the
  load still refuses every group of several, so no installation reaches any of it, and nothing is
  added to the configuration or an interface.
- ORD-1a and ORD-1b are built in Runtime 0.12.60 (register §1.352): a task's
  `max_queue_wait_ms` and the selection among a device's members, with no input passed by the
  host. ORD-1c is built in Runtime 0.12.60 (register §1.373): the host keeps the member in front,
  the queue waits and passes them with `scheduling.device_group.max_queue_wait_ms`, in
  `actingd-config` revision 32 ("The member in front"); the load still refuses every group of
  several, so no installation reaches any of it, and a host without a device of several hands the
  evaluator the map alone, as before.
- The release that first accepts a device group of more than one member carries the host's rows
  (MAPP-1b), the switch before a run (MAPP-2a, MAPP-2b and MAPP-2d) and the slice "order within
  one device" together, so that no released build runs a group of several without the switch.
  Until then every build refuses such a group at load (`device_group_config_invalid`,
  `several_members_unsupported`; "The configuration form"), and no release ships the switch after
  every task.
- *History.* MAPP-2b (§1.353) added to this list "the member that cannot fit": with the request
  deadlines a configuration gives, its lease bound refused every run of every member, and main
  had to end that before the load accepts a group of several. MAPP-2d (§1.360) ended it (no
  member is refused for its deadlines, "The key's time"), and the gate test that pinned the
  refusal (`mapp2b_known_gap_a_member_that_cannot_fit_is_selected_and_refused_every_round`) is
  replaced by `mapp2d_the_member_that_could_not_fit_is_dispatched_and_runs`.
- MAPP-2's key `scheduling.device_group.switch_failure_cooldown_ms` came with MAPP-2b, in
  `actingd-config` revision 30.
- The slice "device-level actions by device" comes before the first real use of a group of
  several.
- Workflow #479 G7 (0.12.116; the coordinator's work order `rd-1123/brief-479-ios-group-g3g7.md`)
  lets the load accept a group of handsets bound to one iOS device ("The configuration form")
  before that slice. Of the rows that slice lifts, rows 1, 2 and 5 are an emulator's, row 4's rung
  is not in a handset's profile, a member names `idle.action` `none` (row 3), the invalidation
  stays the member's that met the failure (row 11), and an iOS handset has no device state (row
  14). Workflow #479 G3 (0.12.116) reads the member in front by `acib front` (step 1 of the switch).
  Every other group of several stays refused.
- Workflow #437 AG-1 (0.12.135; the coordinator's rulings of 12-05) lets the load accept a group of
  handsets bound to one Android device in the same build as its device state per device and its
  one reconnect per device ("Handsets of one Android device"); Workflow #437 AG-2 (0.12.135) lets
  the Lab's `instance add` and `instance device` write such a member (`--device-group` beside
  `--handset android`), the first member of a group without a restart and every other on the
  restart path. A group of emulators or of unbound handsets stays refused.
- **Before the load accepts a group of several**, besides the slices above (MAPP-2b, MAPP-2d,
  "order within one device" and "device-level actions by device"), these must be on main (found by
  MAPP-1d and its review, register §1.359; MAPP-1c's open findings 2, 4 and 5, register §1.350, are
  closed by MAPP-1d; the two items that stood here until G1 are closed by G1, register §1.433):
  - *History (G1, 0.12.67, register §1.433).* Before G1 this list named: an unconfirmed close of one
    member, whose close lease held the device only for its time to live, after which the device
    passed on, so that two members' sessions could be open together (row 7); and a pump candidate
    blocked by its own member's performance directive or ladder wait (`pump`), which blocked the
    whole device's queue, so that one member's performance pause stopped the others. Each is
    closed as "A failure stays where it belongs" and "One queue, one worker, one lease per device"
    now say: the device is held for a member whose fence met an unconfirmed close until that fence
    is lifted (`device_held_for_member_close`, `device_group_wait` `close_unconfirmed`), and the
    queue's grant passes over an entry its own member holds back, in its place.
  - *History (MAPP-1d, 0.12.60).* Before MAPP-1d this list named: a run's lease that lapses in
    its end phase while a claim of another member waits (the expiry transferred the device to that
    claim and left the member's session open under it, row 7); the monitor's probe, which was not
    refused while another member's lease held the device, did not close its session, and could end
    the whole Runtime by a close lease refused busy or by reading another member's token in its
    recovery coordination (row 15); and the queue's grant, which judged the device's whole queue by
    the gate of the member it was asked for, as the transfers and the queueing did. Each is closed
    as row 7, "The monitor's probe in a device group" and "One queue, one worker, one lease per
    device" now say; the dedicated close lease keeps the asking member's gate, as before (fix round
    1, register §1.359).
  - *History (Workflows #456 and #458, 0.12.60, register §1.364).* Before #458 this list named a
    member's non-run lease that lapses while its session is open: the sweep's close under the
    lapsed lease was refused, the sweep marked that error fatal and the whole Runtime stopped, for
    every member of a group of several and, already, for an instance alone whose session must
    close at a lease end (two or more instances on the emulator's native capture, the multi-Nemu
    gate, or a session that needs its close). Now that refusal fences the member, the expiry hands
    the device to no one, and the member's session is closed under the session close ahead before
    any other member's lease begins ([read-session-resource-close.md](read-session-resource-close.md)).

## Codes, value keys and words (MAPP-1 registers the first three codes and two vocabularies, MAPP-1b the fifth code, MAPP-2a the fourth code and the third vocabulary, MAPP-2b one optional value and the key, MAPP-2d one word, G1 the sixth code and one word)

| Code | Owner | Category, ladder class | Values | State |
|---|---|---|---|---|
| `device_group_config_invalid` | `actingd` | error, `none` | `aliases`, `config_key`, `device_group_problem` | registered, MAPP-1 |
| `device_group_assembled` | `actingd` | info, `none` | `aliases`, `device_label`? | registered, MAPP-1 |
| `device_group_waiting` | `policy` | info, `none` | `instance_id`, `alias`, `device_group_wait`, `task_id`?, `holder_kind`? | registered, MAPP-1 |
| `application_switch_failed` | `runtime-host` | error, `none` | `alias`, `application_switch_step`, `failure_code`, `application_id` | registered, MAPP-2a (0.12.59) |
| `device_group_action_refused` | `runtime-host` | error, `none` | `alias`, `operation` | registered, MAPP-1b |
| `device_held_for_member_close` | `runtime-host` | error, `none` | `alias` | registered, G1 (0.12.67) |
| `instance_switch_failing_awaiting_person` | `runtime-host` | warning, `none` | `instance_id`, `elapsed_ms`, `limit_ms`, `count`, `application_switch_step`, `failure_code` | registered, SWITCH-ALERT (0.12.147) |

New value keys, each with its vocabulary:

- `device_group_problem` (registered, MAPP-1): `name_invalid`, `device_mismatch`,
  `fixture_member`, `application_shared`, `startup_package_missing`,
  `device_action_unsupported`, `undeclared_shared_device`, `several_members_unsupported`; and
  `handset_member` until Workflow #479 G1 (0.12.115), which removed it with its rule.
- `device_group_wait` (registered, MAPP-1): `selected`, `held`, `player_hold`, `fenced`; and
  (registered, G1, 0.12.67) `close_unconfirmed`, the other member's fence that met an unconfirmed
  close holds the device ("A failure stays where it belongs").
- `application_switch_step` (registered, MAPP-2a): `foreground_read`, `stop`, `startup_package`;
  and (registered, MAPP-2d, 0.12.60) `lease_renewal`, the run's renewal of its lease after the
  startup run.

Every other key is an existing key of the one key table
(`crates/actingcommand-contract/src/outcome/keys.rs`).

One existing code takes one more optional value (registered, MAPP-2b, 0.12.60):
`dispatch_instance_cooldown` (`runtime-host`, info) takes `failure_code`, an existing key, which is
`application_switch_failed` for a member's switch cooldown and is absent for a takeover cooldown.
Its description and causes name both cooldowns. No code is added.

One configuration key (registered, MAPP-2b, 0.12.60, `actingd-config` revision 30):
`scheduling.device_group.switch_failure_cooldown_ms`, milliseconds `1..=3600000`, default
`300000`, settable ("The switch before a run"). A second (ORD-1c, 0.12.60, `actingd-config`
revision 32): `scheduling.device_group.max_queue_wait_ms`, milliseconds `60000..=86400000`,
default `1800000`, settable ("The member in front"). ORD-1c adds no code, value key or word.

## Not verified

- What `am force-stop` does to a package that is not running, on an emulator or a phone.
- Whether two sessions of two members (two Nemu connections, two touch servers) can be open on one
  emulator at once; slice 1 never opens two.
- Whether an emulator's ADB port stays the same across its restart.
- How an application clone is addressed on an emulator or on a phone (another package, or the same
  package under another Android user), and which one `monkey` starts when both exist. Workflow #515
  T3 addresses a phone's clone as the same package under its Android user; that the launcher's
  intent started with `am start --user` brings a running application to the front without starting
  it again is the intent's documented behaviour, not yet seen on a phone.
- Whether the readers of check-config's report (the installer, the Lab) deny unknown members.

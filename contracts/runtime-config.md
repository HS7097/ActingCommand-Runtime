# Runtime configuration mechanism

Workflow #387 D1b (frozen model M387 v1.2 §5, §6, §12). The shared mechanism every
configuration section of v0.12.0 uses: the key table, the defaults file, the file layer, the
instruction layer `ConfigureSettings`, and how both layers are recorded. The sections themselves
arrive with their slices (D1c `recovery_ladder` and `host_claims`, AO-1, P-c, SR-*, D2-S*;
[v012-register.md](v012-register.md) §5).

## Where it lives

| Part | Where |
|---|---|
| Section structures, the key table, merge, whole-section checks, the defaults file, the instruction layer | crate `crates/runtime-config` (`actingcommand-runtime-config`), below runtime-host, depending on the contract only; one source file per section (`src/<section>.rs`, a shared section `src/<section>/<subsection>.rs`) |
| Reading the files, `check-config`, the start-up manifest | actingd |
| The configuration in effect, `ConfigureSettings`, restoring instruction values at start | runtime-host (`host/runtime_config.rs`) |

## Layers

| Layer | What | Who changes it | Takes effect |
|---|---|---|---|
| File | `actingd.defaults.json` ⊕ the committed `actingd.config.json` | the person, through `acsetup --commit-config` | at the next start |
| Instruction | `host.config_overrides` | the three counters (the Lab's `config set\|clear` on the command line and through MCP `ac_config_set`, the console) through `ConfigureSettings` | at once, for a settable key |

Workflow #513 B1-1a (since 0.12.131): a running Runtime tells which one instance a candidate file
beside its configuration file changes against the file layer in use (`ApplyInstanceChange` with
`dry_run`, [runtime-interface.md](runtime-interface.md), "Changing one instance while the Runtime
runs"): it reads the candidate as its start reads the file and records and changes nothing.
Workflow #513 B1-1b (since 0.12.132): the apply of one instance added to the configuration file
takes that file's layer into effect while the Runtime runs (`ApplyInstanceChange` without
`dry_run`), as a start of it would: the instruction values in effect restored over it, its
configuration facts recorded. Workflow #513 B1-3a (since 0.12.137): so does the apply of one
emulator or fixture instance in no device group removed from the file, once the instance is paused
at `released` and quiet: its instruction values are dropped as a start of the file drops them
(`config_override_dropped`), `host.config_overrides` recorded again without them, and the
instance's own `config.parameters.instance.<instance id>` is recorded empty. Workflow #501 E1
(since 0.12.190): so does the apply of a file that differs in the section `external_runners` alone
("External runners" below). Workflow #513 B1-4 (since 0.12.192): so does the apply of a file that
differs in one instance's entry alone, in `start_paused`, `resource_package`, `start_emulator`,
`stuck_recovery`, `stuck_recovery_cooldown_secs`, `recovery_ladder_profile`, `scheduling`,
`execution`, `idle`, `display_layout` or `display_safe_area`, and, while that instance is paused and
quiet, in `application_id`, `recognition_package` or `startup_package`
([runtime-interface.md](runtime-interface.md), "A change of an entry", which also says when a
realtime takeover keeps `execution` and the two display members from changing): the rows of its
per-instance keys are those a start of the file has. Any other change of the file still takes effect at the next
start.

- **Defaults file.** `distribution/windows/actingd.defaults.json`, compiled into the program and
  shipped in the Runtime artifact beside the example configuration; the exact-SHA build checks
  that the shipped file's SHA-256 is the `defaults_sha256` `check-config` reports. It holds
  exactly the keys whose `default` is `file`, parsed by `DefaultsFile` (no required top-level
  member; a member without parsing code is refused). D1c fills it with the `recovery_ladder` and
  `host_claims` sections (M387 §7.1), P-c with the `performance` section (PERF §10), SR-1 with
  the `scheduling` section, AO-1 with the `ledger_observer` section.
- **Merge.** A key the file names is `explicit`, otherwise `default` (from the defaults file, the
  section-level key or code). A list or object the file names replaces the default whole. The
  example configuration stays a skeleton: a configuration names only the keys it changes. A key
  whose default is a section-level key (`section:<key>`) and that the file does not name follows
  that key's value in effect, its instruction value included (D1c); an instruction on the
  section-level key records the dependent section again. A host started without a manifest
  reads the defaults file's values.
- **Checks.** After the merge each section passes its whole-section check, at start (a start and
  `check-config` refuse the same way, with the failure's own code) and after every instruction.
  A check that needs a fact of another crate reads it from the check context the caller fills
  in: the scheduler's `maximum_client_heartbeat_interval_ms`, (D1c) the device layer's own
  bounds of the application stop, the emulator Stop and the emulator Start
  (`recovery_ladder_device_bounds`) and (#402 HS-1, since 0.12.39) the backends each kind of
  device has, by the device layer's own rule (`backend_kind_rules`, `CheckContext::with_backends`;
  a context nobody fills in has no backend on any kind, so it refuses every backend in effect
  rather than pass one unchecked); #428 SCHED-C1e (since 0.12.54): for an instruction only, the
  pools the active catalog generation gives each instance with a declared valuation
  (`CheckContext::with_valued_pools`; a context without them asks nothing of an instance's
  `scheduling.pool_lines` pools, so a start's restore keeps such a value). A section's broken rule refuses a start or `check-config`
  with the section's own code; the same values sent by an instruction are refused as
  `config_value_invalid` with the same `config_key` and `config_value_problem`.

## Key table

One row per key ([v012-register.md](v012-register.md) §5 lists the sections):

| Column | Meaning |
|---|---|
| `key` | as `config.parameters` names it; a per-instance key is `instance.<instance id>.<member>` |
| `file_path` | where the file holds it: at the key, at another dotted path (none since Workflow #385 P-c made the pressure streaks keys of the `performance` section at their file members), in the `instances[]` entry with the same `instance_id` (under the member's name, or at a dotted path in it: `device_kind` ← `device.kind`), or nowhere |
| `type` | boolean, integer, milliseconds, string, decimal, list, object (decimal, list and object are reported as canonical JSON text) |
| `range` | allowed values (schema, not a threshold) |
| `default` | `file`, `none`, `section:<key>` or `code` (a key whose default no slice has moved yet) |
| `settable` | whether an instruction may change it while the Runtime runs; `false` names why: used before the ledger opens, read once at assembly, no file member, or derived |
| `reader`, `since` | the slice that reads it; the release from which it has this row |

D1b's rows: every key the start-up manifest reported before it (none settable, M387 §12
question 2: change it in the file, commit, restart; four of them settable since 0.12.197, "Keys a
start read once" below) and the per-instance `stuck_recovery`
(boolean) and `stuck_recovery_cooldown_secs` (integer 1..=86400), settable, default
`section:recovery_ladder.enabled` and `section:recovery_ladder.cooldown_secs` (D1c). D1c's rows:
the `recovery_ladder` and `host_claims` sections below (all settable, default `file`) and
`standard_packs.root` (Workflow #373 NAV-6, moved here: string, default `none`, not settable,
read once at assembly); Workflow #398 RD-4 adds `recovery_ladder.rules.start_beyond_profile`,
`recovery_ladder.profiles` and `recovery_ladder.kind_profiles` to the section and the
per-instance `recovery_ladder_profile` (string, default `none`, settable). P-c's rows: the
`performance` section below; Workflow #429 R-2 adds to it `performance.presets` (object, default
`file`, not settable, read once at assembly; since 0.12.31) and makes four keys settable (the
section below). Workflow #386 SR-1's rows: the `scheduling` section below.
Workflow #383 AO-1's rows: the `ledger_observer` section below.
Workflow #398 RD-1b's row: the per-instance `device_kind` (string
`emulator` or `handset`, from the entry's `device.kind`, default `none`, not settable, read once
at assembly; [device-binding.md](device-binding.md)), present only for an instance that names
`device`. Workflow #479 F-2's row (since 0.12.74, `actingd-config` revision 34): the per-instance
`device_system` (string `android` or `ios`, from the entry's `device.system`, a handset's member
only, default `none`, not settable, read once at assembly; [device-binding.md](device-binding.md),
"An iOS handset"), present only for an entry that names it, so a configuration without it renders
the rows it rendered before. Workflow #515 T3 (`actingd-config` revision 54) adds no row: an
Android handset's entry members `android_user_id` and `launch_component` are read once at assembly
and reported nowhere ([device-binding.md](device-binding.md), "The application commands of an
Android handset"). Workflow #384 D2-S2's row: the per-instance `recognition_package` (string, the location
of the instance's recognition maintenance package, from the entry's `recognition_package.package`
resolved against the configuration file's directory; a location only, never a digest; default
`none`, not settable, read once at assembly; [resource-readings.md](resource-readings.md),
"Recognition maintenance packages"), present only for an instance that names it. Workflow #369
S6a's row: the per-instance `start_emulator` (boolean, from the entry's `start_emulator`, default
`none`, so a file that does not name it leaves it off and reports no row; read once at assembly
until Workflow #429 R-3 makes it settable, since 0.12.39, [v012-register.md](v012-register.md)
§1.272, "Starting an instance's emulator" below; allowed only on a discovery-bound instance,
`start_emulator_requires_discovery_binding`, [actingd-check-config.md](actingd-check-config.md));
the daemon acts on it from S6c on. Workflow
#389 U-2's rows: the top-level `lab_module_authoring` and `lab_module_debugging` (boolean, default
`file`, `false` in `actingd.defaults.json`, not settable, read once at assembly), the Lab's two
options ([runtime-interface.md](runtime-interface.md), "Lab options"); a file names one
only when it is `true`, and only the installer writes them (the Lab's `new --lab-authoring`; the
model's `install config lab-options`, the planned row `config file lab-options`; Workflow #429
R-0). Until U-6 they are
read and reported only: nothing is refused by them. Workflow #390 DISC-1's rows: the
`startup_discovery` section below (default `file`, not settable, read once at assembly).
Workflow #406 T12's rows: the `touch` section below (default `file`, settable). PERF-B1's rows:
the `execution` section below (default `file`, settable). Workflow #407 PF-1's row: the
`artifact_store` section below (default `file`, settable; since 0.12.37). #285 S12's rows: the
`storage` section below (default `file`, settable; since 0.12.205). Workflow #392 DA-4b-D's rows: the
`display_safe_area` section below (default `file`, settable) and the per-instance
`display_safe_area.model` (string, default `section:display_safe_area.model`, settable). RB-2's
rows: the `host` section below (string `normal` | `low`, default `file`, not settable: applied
before the ledger opens; since 0.12.28). The adb gate's rows: the `adb_gate` section below
(`server_port`, integer, default `file` `5037`, not settable: read once at assembly; since 0.12.195;
`mode`, string, default `file` `enforce`, and `allow`, list, default `file` `[]`, both settable since
0.12.197; `check_device_registration`, boolean, default `file` `true`, settable since 0.12.203).
STORE-FG-2's row: the `store_foreground` section below
(list, default `file` `[]`, not settable: only the configuration file widens it; since 0.12.29).
Workflow #432 AGT-1a's rows: the `agent_wake` section below (default `none` on every row: whole or
absent; since 0.12.37).
Workflow #501 S2's row (since 0.12.165, `actingd-config` revision 49): the top-level
`external_runners` (object, default `none`, not settable: read at the assembly of a file, a
start's or, Workflow #501 E1, an applied one's; "External runners" below), reported in `config.parameters.top_level` only for a file that names it; the
members of a runner, its optional `probe` and (fix round 1 of Workflow #501 S4, revision 49 still)
`handshake_ms` among them, and (External runners E3, revision 67) `label` and `describe` and (External runners R1, revision 71) `kind`, `home` and `instance`, are no rows of their own, and the defaults of those it may leave out
are the section's, not the defaults file's.
The diagnostic JSON reclamation's row (`actingd-config` revision 50): the top-level
`frame_retention_diagnostic_max_age_days` (integer `1..=3650`, default `none`, settable, read at
each pass start of the frame cleaner; "The `ledger_observer` section" below), reported in
`config.parameters.top_level` only while a file names it or an instruction sets it.
#402 HS-1's rows ([v012-register.md](v012-register.md) §1.267; since 0.12.39): the per-instance
`touch_backend` (string `adb_shell_input`, `maatouch`, `minitouch` or `nemu_ipc`; Workflow #515
ACIPB-WIRE, `actingd-config` 55: also `acipb`) and `capture_backend` (string `adb`,
`droidcast_raw`, `nemu_ipc` or `scrcpy`; Workflow #515 ACIPB-WIRE: also `acipb`), the `instances[]`
entry's existing members by the device layer's own names (actingd reports an alias the device
layer reads, such as touch `adb`, as `adb_shell_input`; `auto` and `auto-fastest` are no value of
either, and a file that names one is refused as before, `touch_backend_must_be_explicit`,
`capture_backend_must_be_explicit`); default `none` (a device instance's entry names both, a
fixture's neither), so a fixture reports no row of either; settable since #402 HS-2
([v012-register.md](v012-register.md) §1.270, same release): an instruction that changes them
switches the instance's device backends first ("Switching an instance's backends" below). Their
whole-instance check is part of the per-instance section's (see "Backends" below).
#428 SCHED-C1e's row ([v012-register.md](v012-register.md) §1.299 SC1-12; since 0.12.54): the
per-instance `scheduling.pool_lines` (object, default `none`, settable; "Pool lines for one
instance" below), reported only for an instance whose entry names it or an instruction sets it.
Workflow #513 A1 (since 0.12.129, `actingd-config` revision 44) retires two of D1b's rows, the
top-level `frame_retention_enabled` and `device_diagnostic_mode`: the frame cleaner always runs and
the device diagnostic mode is always `shadow`. Neither has a row or a parameter, and a file that
names either is refused as an unknown member (`config_decode_failed`).
Workflow #513 A2 (since 0.12.130, `actingd-config` revision 45) retires four more of D1b's rows,
`policy.monitor.io_timeout_ms`, `.retry_limit`, `.retry_backoff_ms` and `.retry_backoff_max_ms`,
with the section `policy.monitor` and the policy monitor's retry of its own request, which
nothing ran since Workflow #383 AO-7 ([actingd-check-config.md](actingd-check-config.md)): none
has a row or a parameter, and a file whose `policy` names `monitor` is refused as an unknown
member (`config_decode_failed`).
Workflow #513 A3 (since 0.12.137, `actingd-config` revision 46) retires three more,
`agent_dispatcher.max_attempts`, `.max_session_ms` and `.max_projection_events`, with the section
`agent_dispatcher` and the agent dispatcher: none has a row or a parameter, and a file that names
`agent_dispatcher` is refused as an unknown member (`config_decode_failed`).
0.12.185 (`actingd-config` revision 64) retires Workflow #515 NAMED-TAP's one row,
`named_tap.allowed_application_ids`, with its section ("The `named_tap` section" below).
Workflow #513 (since 0.12.196, `actingd-config` revision 74) retires two more of D1b's rows,
`allow_env_overrides` and `governance.allowed_clients`: neither has a row or a parameter, and a
file that names `allow_env_overrides` or `governance` is refused as an unknown member
(`config_decode_failed`), as is one that names `governance_capability` or
`vision_provider_manifest`, two older keys that had codes of their own
([actingd-check-config.md](actingd-check-config.md), "Retired members").

**Keys a start read once, settable since 0.12.197** (Workflow #513; no new key, no `actingd-config`
revision). Setting or clearing one by instruction needs no restart; a changed configuration file
still takes effect at the next start, where the file's change wins over an instruction as for every
key ("Restore at start" below):

| Key | Type, default | In force |
|---|---|---|
| `frame_retention_dedup_error`, `frame_retention_dedup_lab` | boolean, `code` (`true`, `false`) | from the frame cleaner's next pass start; a pass under way keeps those it began with ([ledger-store.md](ledger-store.md), "Frame cleaner") |
| `capacity_thresholds.hard_bytes`, `capacity_thresholds.soft_bytes` | integer from 1, `code` (536870912, 2147483648) | before the request is answered; a start's first capacity check reads the file's pair, whatever an instruction set ([capacity-admission.md](capacity-admission.md), "Changing the thresholds") |
| `performance.monitor.sample_interval_ms` | milliseconds `1000..=5000`, `file` (2000) | from the next performance tick, the freshness windows with it ([performance-control.md](performance-control.md), "The sampling period") |

The two thresholds are checked as a pair, at start and after every instruction: `hard_bytes` not below
`soft_bytes` is `config_value_invalid` (`section_check`, `config_key` `capacity_thresholds.hard_bytes`).
To move both past one of the present values, name both in one request.

A `hard_bytes` set by instruction above the space that is free now is taken as it is, and so is one
a start restores. The Runtime does not stop, and a start prepares every instance as usual, but no
new work is let in: a lease, a run or a monitor's probe is refused `capacity_admission_refused`, and
a startup package is refused once and not queued again. Since 0.12.198 the scheduler waits for the
space: a due task is deferred with that code, dispatched by no evaluation and recorded by none, and
the schedule explanation says so ([capacity-admission.md](capacity-admission.md), "While the gate is
closed"); in 0.12.197 every evaluation dispatched it and had it refused, with three records or more.
That lasts until the free space is at `hard_bytes` or above, or the value is lowered, and the next
evaluation, which that change wakes, dispatches as usual; a disk that is really full does the same.
To end it, clear the key (`config clear`, the file's value is in force again) or set a lower one:
neither is held by the capacity check, and both are in force before the request is answered.

A manifest key the table does not have fails
the start (`config_key_unknown`). The manifest lists the exact keys in row order
(`recovery_ladder`, `host_claims`, `standard_packs`, `performance`, `scheduling`,
`ledger_observer`, the two Lab options), then each instance's per-instance keys together.

## The recovery ladder section (D1c)

Frozen model M387 v1.2 §3, §4, §7; [emulator-control.md](emulator-control.md), "Stuck-recovery
ladder", describes what each key does. Every key can change while the Runtime runs; a ladder
climbs by the section it was admitted with (§4.7).

| Key | Type | Default (`actingd.defaults.json`) |
|---|---|---|
| `recovery_ladder.enabled` | boolean | `true` |
| `recovery_ladder.cooldown_secs` | integer 1..=86400 | `600` |
| `recovery_ladder.trigger_defaults.start` | `immediately` \| `after_performance_release` | `immediately` |
| `recovery_ladder.trigger_defaults.start_rung` | integer 1..=3 | `1` |
| `recovery_ladder.trigger_defaults.respect_cooldown` | boolean | `true` |
| `recovery_ladder.triggers` | list of trigger items `{id, stages, classes?, codes?, count?, window_ms?, start?, start_rung?, respect_cooldown?}` | `navigation_exhausted` (`start_rung` 3), `pack_logic`, `foreground_lost` (FG-LOST: `stability_warnings`, the code `application_foreground_unknown` alone, `count` 3, `window_ms` 1 800 000, `start_rung` 2; before `stability_burst`, so every record of that code counts here), `stability_burst`, `preparation_backend`, `task_capture_backend` |
| `recovery_ladder.exclude_codes` | list of codes or `prefix*`: a failure whose code it names starts no ladder by itself; since 0.12.77 (Workflow #490 ENTRY-A) such a code of class `pack_logic_mismatch` that a scheduled run meets at its entry blocks the instance, whose own recovery climbs under the item that takes the class, the list not read ([emulator-control.md](emulator-control.md), "Triggers"; [policy-suspension.md](policy-suspension.md), "A failure at the entry") | `contained_task_prerequisite_*`, `contained_task_return_home_entry_unmatched`, `device_link_lost` |
| `recovery_ladder.rules.direct_runs` | `exempt` \| `trigger` | `exempt` |
| `recovery_ladder.rules.preparation_superseded` | `suppress` \| `keep` | `suppress` |
| `recovery_ladder.rules.already_running` | `suppress` \| `queue` | `suppress` |
| `recovery_ladder.rules.cooldown_opens_on` | `admitted` \| `triggered` | `admitted` |
| `recovery_ladder.rules.entry_unavailable` | `skip` \| `fail` | `skip` |
| `recovery_ladder.rules.start_beyond_profile` | `exhaust` \| `last_rung` \| `refuse` (Workflow #398 RD-4) | `exhaust` |
| `recovery_ladder.rungs` | list of `{action, <bounds>}`, one to three, no action twice | return home (`configured_package_deadline_ms` 1 800 000), application restart (`adb_probe_ms` 30 000, `entry_hold_ms` 90 000), emulator restart (`stop_bound_ms` 210 000, `start_bound_ms` 220 000, `readiness_window_ms` 120 000, `readiness_backoff_ms` [5 000, 10 000, 20 000], `readiness_poll_ms` 500) |
| `recovery_ladder.hold.claim_ttl_ms` | milliseconds | `120000` |
| `recovery_ladder.hold.margin_ms` | milliseconds; a due renewal that comes out no longer than the scheduler's heartbeat bound, as this margin alone does at its default, is made a millisecond longer than that bound ([emulator-control.md](emulator-control.md), "Rungs") | `5000` |
| `recovery_ladder.profiles` | object, profile name to `{rungs}` (Workflow #398 RD-4) | `handset`: return home, application restart (each rung's bounds the defaults file's of its action) |
| `recovery_ladder.kind_profiles` | object, device kind (`emulator`, `handset`) to profile name (Workflow #398 RD-4) | `handset` → `handset` |
| `recovery_ladder.fence_recheck.interval_ms` | milliseconds 10000..=86400000 (#411 A38) | `300000` |
| `recovery_ladder.fence_recheck.max_attempts` | integer 0..=1000 (#411 A38); `0` turns the recheck off | `12` |
| `recovery_ladder.busy.poll_ms` | milliseconds 100..=`busy.outcome.recheck_ms` (#411 B37) | `500` |
| `recovery_ladder.busy.outcome.recheck_ms` | milliseconds; plus `hold.margin_ms` within the longest renewal (#411 B37) | `60000` |
| `recovery_ladder.busy.outcome.max_wait_ms` | milliseconds 0..=86400000 (#411 B37); `0` holds nothing | `3600000` |
| `recovery_ladder.busy.outcome.on_exhausted` | `stop` \| `escalate` (#411 B37) | `stop` |
| `recovery_ladder.busy.screen.classes` | list of ladder class tokens, each once (#411 A35); `[]` turns the settle gate off | `["pack_logic_mismatch"]` |
| `recovery_ladder.busy.screen.probe_frames` | integer 2..=5 (#411 A35) | `5` |
| `recovery_ladder.busy.screen.probe_interval_ms` | milliseconds 100..=10000; `(probe_frames - 1)` intervals plus `hold.margin_ms` within the longest renewal (#411 A35) | `1000` |
| `recovery_ladder.busy.screen.change_max_milli` | unsigned 32-bit integer, the frame-change threshold (#411 A35; [color-digest.md](color-digest.md), "Frame change") | `1500` |
| `recovery_ladder.busy.screen.recheck_ms` | milliseconds, at least `busy.poll_ms`; plus `hold.margin_ms` within the longest renewal (#411 A35) | `15000` |
| `recovery_ladder.busy.screen.max_wait_ms` | milliseconds 0..=86400000 (#411 A35); `0` probes only | `900000` |
| `recovery_ladder.busy.screen.on_exhausted` | `escalate` \| `stop` (#411 A35) | `escalate` |

The whole-section check (`recovery_ladder_config_invalid`, `config_key` and
`config_value_problem`): trigger ids are tokens and unique (`duplicate_id`); an item names one or
more of `task`, `startup_preparation`, `connection_preparation`, `stability_warnings`, each once
(`stage_not_allowed`), and classes or codes (`match_missing`); every class is a ladder class and
every code or prefix is in the embedded catalog (`code_unknown`, `code_retired`); `count` and
`window_ms` are present, above 0, exactly on an item that names `stability_warnings`
(`burst_invalid`); every start rung is within the rungs (`start_rung_out_of_range`); the rungs
are one to three known actions, each once, each element naming only its own action's bounds
(`rungs_invalid`); `configured_package_deadline_ms` is within a task's longest deadline,
`adb_probe_ms` at least 1 000, `entry_hold_ms` at least the probe and the device's application
stop, `stop_bound_ms` and `start_bound_ms` at least the device's own, `readiness_backoff_ms`
non-empty without 0, `readiness_window_ms` at least its first wait and `readiness_poll_ms`
within 100 and the window (`bound_out_of_range`); every other bound plus `hold.margin_ms` within
the longest renewal, a task's longest deadline plus the heartbeat bound (`renewal_cap_exceeded`);
`hold.claim_ttl_ms` above the heartbeat bound, within the longest renewal and not below the
margin (`claim_ttl_out_of_range`). Elements a list leaves out take their schema values: a
trigger item's `start`, `start_rung` and `respect_cooldown` from `trigger_defaults`, a rung's
bounds from the defaults file's rung of the same action.

#411 A38 (`actingd-config` revision 8): `fence_recheck` is the periodic self-check of a fenced
instance that waits for a person ([emulator-control.md](emulator-control.md), "Resource fence"):
the first one `interval_ms` after the wait began, each next one `interval_ms` after the failed one
before it ended, at most `max_attempts` per wait. The lease sweep reads both at each tick, so a
change through an instruction (`ac_config_set`) applies from the next tick; `Status` reports
`max_attempts` in effect. A value outside its range is `out_of_range` (with `range_min` and
`range_max`). The defaults (every five minutes, at most twelve times, one hour of rechecks) let a
device that came back by itself, such as a capture channel that could not open for a moment, run
again within minutes, without a self-check every few seconds while a device is really away; after
the last one a person is needed, as before.

#411 B37 (slice A35-S1; `actingd-config` revision 8, extended; coordinator decision Q3 of
2026-10-21): `busy` is the ladder's hold after a rung run that ended on a mapping its package
marks `busy` ([emulator-control.md](emulator-control.md), "Busy ends"). After such an end the
ladder holds its key for `outcome.recheck_ms` and runs the return-home rung again, as long as the
climb has held less than `outcome.max_wait_ms` since its first busy end (each hold no longer than
what is left); at that limit `outcome.on_exhausted` either ends the ladder without a restart
(`stop`, `recovery_ladder_hold_exhausted`) or goes on to the next rung (`escalate`). While it
holds, the ladder makes its holding check every `poll_ms`. The check adds: `poll_ms` from 100 to
`outcome.recheck_ms` and `outcome.max_wait_ms` within a day (`bound_out_of_range`), and
`outcome.recheck_ms` plus `hold.margin_ms` within the longest renewal, the renewal a hold makes
before it waits (`renewal_cap_exceeded`); `on_exhausted` is one of its two words (`out_of_range`,
like the section's other rules). All four keys are settable and part of the section's digest; a
ladder holds by the values it was admitted with. The defaults (recheck every minute, at most one
hour, then stop) bring an instance home within a minute of an activity's end and never restart
the game while its package says it is busy; they are recalibrated after the real-device check.

#411 A35 (slice A35-S2; `actingd-config` revision 9; design `a35-design.md` §3 with decision Q8
of 2026-10-21): `busy.screen` is the settle gate after a return-home failure
([emulator-control.md](emulator-control.md), "Settle gate"). After a return-home failure whose
ladder class `screen.classes` lists, the ladder takes `screen.probe_frames` read-only frames
`screen.probe_interval_ms` apart; two consecutive frames are unchanged when the Runtime's one
frame-change measure between them ([color-digest.md](color-digest.md), "Frame change") is at
most `screen.change_max_milli` (default and range those of the measure's threshold: 1500, an
unsigned 32-bit integer). While the screen changes the ladder holds `screen.recheck_ms` and
probes again, within `screen.max_wait_ms` of its first changing verdict; at that limit
`screen.on_exhausted` goes on to the next rung (`escalate`) or ends the ladder without a restart
(`stop`, `recovery_ladder_hold_exhausted`). The check adds: a class that is not a ladder class
token (`code_unknown`; another JSON value `wrong_type`) or a class named twice (`duplicate_id`);
`probe_frames` from 2 to 5, `probe_interval_ms` from 100 to 10000, `change_max_milli` from 0 to
4294967295 and `max_wait_ms` within a day (`bound_out_of_range`); `busy.poll_ms` above
`screen.recheck_ms` (`bound_out_of_range` on `busy.poll_ms`, whose range ends at the shorter of
the two rechecks); `screen.recheck_ms` plus `hold.margin_ms`, and `probe_frames - 1` intervals
plus `hold.margin_ms`, within the longest renewal, the renewals the ladder makes before it waits
and before it probes (`renewal_cap_exceeded`); `on_exhausted` is one of its two words
(`out_of_range`). All seven keys are settable and part of the section's digest; a ladder holds
by the values it was admitted with. The defaults (five frames a second apart, a recheck every 15
seconds, at most 15 minutes, then escalate) are recalibrated after the real-device check.

Workflow #398 RD-4 (model-398 v1.1 §6.2, §6.6; [emulator-control.md](emulator-control.md),
"Ladder profiles") adds to the check: a profile name is a token (1 to 64 bytes of lowercase
letters, digits and `_`, starting with a letter; `wrong_type` on `recovery_ladder.profiles`), each
profile is `{rungs}` and its rungs pass every rule of `rungs` above, a refusal naming the profile
as `recovery_ladder.profiles.<name>`; every member of `kind_profiles` is a device kind naming one
of the profiles (`out_of_range`); each instance's `recovery_ladder_profile` names one of the
profiles (`out_of_range` on `instance.<instance id>.recovery_ladder_profile`, so a change of the
per-instance section checks this section too); and under `rules.start_beyond_profile = refuse`
every trigger item's start rung and `trigger_defaults.start_rung` lie within every profile's
rungs (`start_rung_out_of_range` on `recovery_ladder.profiles.<name>`). A profile set or object
the file names replaces the default whole, as a list does, so a file whose `profiles` leave out
`handset` is refused unless its `kind_profiles` no longer name it. The per-instance `recovery_ladder_profile` (string, the
entry's member, default `none`: reported only for an instance that names it or, since 0.12.31
(Workflow #429 R-1, "Keys the file does not write"), that an instruction sets it for) is
settable; a ladder takes the instance's profile with the section's snapshot when it is admitted.

The digest a ladder records (`recovery_ladder_started` `config_digest`) is the SHA-256 of the
canonical JSON of the section's values in effect when the ladder was admitted; a ladder climbs by
that snapshot to its end, its wait in the queue included, and the next trigger reads the values
in effect then (M387 §4.7, §5.8).

## The `host_claims` section (D1c)

Frozen model M387 v1.2 §2.1 row 8, §4.3: what every Runtime-held key (a recovery ladder's, a
startup package's) leaves alone before a step. Its own section, since both renew through the same
function.

| Key | Type | Default (`actingd.defaults.json`) |
|---|---|---|
| `host_claims.renewal_slack_ms` | milliseconds, settable (read at the next renewal) | `1000` |
| `host_claims.run_end_grace_ms` | milliseconds, `10000..=600000`, settable (read when any run's end begins, and by the lease sweep at a running run's lapsed lease; LEASE-GONE, below) | `120000` |

Before a step a Runtime-held key renews to the step's bound (capped at a task's longest deadline
plus the heartbeat bound, as every claim TTL), unless its remaining time plus
`renewal_slack_ms` already covers that bound. The value is read at each renewal; a value that is
not milliseconds is refused (`config_value_invalid`, `wrong_type`).

#411 A64 (ruling C-43, `actingd-config` revision 11): a contained run that reaches its deadline
while it still holds its lease enters its end phase. Before any of its end work (the diagnostic
seal, the capture summary, the terminal, the close) its lease is renewed once to
`run_end_grace_ms` from then, and every step of its end runs under that lease. The lease sweep
leaves the lease of a run inside its end grace alone, also when that renewal was refused; after
the grace it may expire it as any lapsed lease. A close in the end phase that meets the lapsed
lease fences only that instance (Workflow #403; the refusal is recorded once per run), and once
the lapsed lease has ended the instance's session, which the multi-Nemu rule closes at every lease
end, is closed under a dedicated resource-close lease (left to a holder that took the key on). A
terminal that finds its lease already expired by the sweep is still recorded, its outcome
carrying `lease_expired`, and fences the instance; neither stops the Runtime. A run whose lease
ended before its end began enters no end phase, and every other lease (an ordinary client lease
included) keeps its behaviour from before C-43.

ISO-5a (Workflow #419, ISO-M rows A08, A11; C-43 point 3, since Runtime 0.12.27; no new key, no
revision): a contained run that ends otherwise (a success, another failure, a cancel) enters its
end phase the same way while it holds its lease and the lease has not lapsed yet (since LEASE-GONE,
below, lapsed or not); a run whose failure poisons (a ledger failure) and that did not end at its
deadline ends as before, with no end phase. Its lease is renewed once to
`run_end_grace_ms` from then only when it would lapse inside that grace; a lease that outlasts the
grace is kept as it is. The key is therefore read when any run's end begins. A scheduled run
whose success terminal was committed and whose lease end then met its lease already ended (its end
ran past the grace) settles as a success; only its receipt fails, never the Runtime.

LEASE-GONE (the owner's rule that an error of one run fails only that run; no new key, no
revision, no new code). A run's lease lasts
its deadline plus the heartbeat reserve and is not renewed while the run runs, so a long wait, a
device step or a stop can take the run past it before its end begins:
- **The sweep waits for a running run.** A lapsed lease whose run still executes under it and has
  not begun its end is left to that run until the run's host deadline plus `run_end_grace_ms`
  (the value in effect, read at the sweep); meanwhile the instance stays the run's, as while it
  runs, and the run reaches the device no more (its deadline and the lapsed lease stop its next
  capture or write). Past that bound the sweep expires the lease as any lapsed lease, with its
  device handling. So a lease's `lease.expired` can come up to that grace later than the lease's
  own end. The scheduler's expiry itself is unchanged.
- **Every end keeps a held lease.** Whatever the run ended with (a success, a failure, its
  deadline, a cancel, a pause), its end enters the end phase above while the scheduler still holds
  its lease, lapsed or not. A deadline end is renewed as before (a renewal the lapsed lease
  refuses is recorded by the renewal, and the end goes on under the old token). An end that is not
  the deadline and begins with its lease already lapsed attempts no renewal (the lapsed lease
  refuses it every time) and goes on under its token; its closes under that lease are not #411
  A64's but those of a holder's own end of a lapsed lease
  ([read-session-resource-close.md](read-session-resource-close.md), Workflows #461 and #475):
  recorded once, fenced, owed, and the key handed to no one until the close is made.
- **A session closed at every lease end.** On an instance whose session closes at every lease end
  (two or more instances on the Nemu IPC, a member of a device group of several) the close of an
  end that runs under a lapsed lease is refused by it and fences that instance, as #411 A64's
  deadline end does: the run's terminal is written, the Runtime goes on, the other instances (the
  other members, whose device a refused close's fence does not hold) are untouched, and the fence
  is lifted as any is, by a preparation whose self-check passes (the fence's recovery ladder, its
  recheck while it waits for a person, a person's self-check or resume). Until then the fenced
  instance gets no dispatch; on an instance that keeps its session the next run runs at once.
- **A lease gone before the end.** A run whose lease the scheduler no longer holds when its end
  begins (the sweep took it past that bound, or it was released or handed on, so the instance may
  be another holder's), a shutdown asked or not, writes no terminal and makes no step that needs
  the lease (no capture summary, reset, release, close, ladder or fence); it closes only its own
  diagnostic stream and ends with the scheduler's refusal (`lease_missing` or `lease_mismatch`),
  not severe. A direct run's receipt is that failure; a scheduled run settles as a run without a
  terminal, its settlement writing the lease's run-linked release, and the settlement's end of
  that lease under the run's old token does nothing to the device (the session may be the new
  holder's). It is told once as a breach of a run is
  ([runtime-outcomes.md](runtime-outcomes.md), "A breach of one run's own account"). The Runtime
  and the instance are not stopped or fenced. A run whose failure poisons (a select record the
  ledger refused) and that ended at its deadline ends with that failure instead, the lease's
  refusal joined to it, and stops the Runtime as that failure does.

## The `standard_packs` section (Workflow #373 NAV-6; moved by D1c)

| Key | Type | Default |
|---|---|---|
| `standard_packs.root` | string (a path), not settable (read once at assembly) | none: without it no standard-pack root is read |
| `standard_packs.check_interval_ms` | milliseconds, `1000..=3600000`, settable (ROUT-L RL-1b, since 0.12.13) | `60000` |
| `standard_packs.cached_generations` | integer, `0..=8`, settable (ROUT-L RL-1b, since 0.12.13) | `1` |

The directory that holds one root per game (`<root>/<game>/`), written once by the installer. A
relative path resolves against the configuration file's directory; an empty one is refused.
D1c moves the section's structure from actingd's own configuration into this crate (NAV-6
deviation 5); the file member and its meaning are unchanged, and `config.parameters.standard_packs`
reports it as the file writes it when the file names it. Changing it needs a commit and a
restart.

ROUT-L RL-1b (frozen model v1.0 §3.3, §3.8; [standard-pack-schedule.md](standard-pack-schedule.md),
"The scheduler workbench"): when the `policy` section names no `catalog` (composer mode), the
scheduler workbench composes the rules from the `schedule.json` of the games in use, and
`standard_packs.root` is required (`config_value_invalid`, `config_key` `standard_packs.root`).
`check_interval_ms` is the least time between two checks of the games in use, at the start of a
policy cycle; `cached_generations` is how many composed generations older than the active one
stay in memory (it replaces the fixed bound of 8). Both are read at each check and can change
while the Runtime runs. A configuration that names `policy.catalog` keeps the configured catalog
path as before; the workbench then reads nothing.

## The performance section (Workflow #385 P-c)

Frozen model PERF v1.4.2 §10 (`contracts/v012-register.md` §5): every key of performance pacing,
parsed, checked and defaulted from v0.12.0 on, though most are read by later slices (order-v012
R4). The defaults are PERF §10's, all in `actingd.defaults.json`; a configuration names only what
it changes, so a key it leaves out takes the running release's default. Neither the example
configuration nor any installer writes a performance key.

| Subsection (file) | Keys | Read by |
|---|---|---|
| `performance.monitor.*`, `performance.load.*`, `performance.pressure.*`, `performance.pressure_start_samples`, `performance.pressure_end_samples` (`src/performance/monitor.rs`) | PERF §10.1, 15 keys: sampling period (1 000..=5 000 ms), context window, summary interval, sample bounds, process coverage, failures, control freshness, stutter gap, heavy load threshold, the two pressure streaks (1..=30), `pressure.thresholds` and `pressure.severity` (objects), `pressure.gpu_aggregate` (`max_engine_type` \| `sum`) | every key, read once by the start-up assembly (`MonitorSettings`, Workflow #385 PM-CFG) and handed to the performance monitor, its host sampler (process thresholds and coverage) and the performance controller (`load.heavy_threshold_milli`, which the controller's resource overlay hands to the policy evaluator, so both judge heavy work by it); since 0.12.197 (Workflow #513) the sampling period alone is read again, at every performance tick; the streaks keep their file members |
| `performance.responsiveness.*` (`src/performance/responsiveness.rs`) | PERF §10.2, 37 keys: window, smoothing, staleness, the timer and message probes, the capture, touch, recognition and page-settle signals (per-backend initial baselines are objects with a `default` member), the baseline; and since 0.12.179 (`actingd-config` 59) twelve more, `signals.touch_response.slow.*` and `signals.capture_acquire.slow.*`, each `enabled` (default true), `ratio_milli` (5 000), `floor_us` (300 000 and 400 000), `quantile` (50), `sustain_ms` (600 000), `recover_ms` (120 000): the slow judgment ([performance-control.md](performance-control.md), "Slow judgment"); and since `actingd-config` 60 two more, `signals.touch_response.slow.exempt_host_score` and `signals.capture_acquire.slow.exempt_host_score` (default true): a signal judged slow scores no host responsiveness until it recovers ([performance-control.md](performance-control.md), "Responsiveness input") | P-m |
| `performance.pacing.*` (`src/performance/pacing.rs`) | PERF §10.3, 26 keys: `mode` (`observe` \| `pace` \| `full`; default `pace` since 0.12.31, Workflow #429 R-2 and Alice's ruling 98, `observe` before), `interpolate`, `curve` (a list of at most 70 points), the factor cap, hysteresis and sustains, pause timing, waits and gaps, `pressure_floor.*`, `tax_exempt_from_stage`, `heavy_dispatch_limit.normal` / `.paused`, `clock_jump_ms`, `hold.*`, `pause_probe.*`; and Workflow #427-B's optional `max_concurrent_runs` (an integer `1..=65535`, **no default**: a configuration that does not name it has no such limit and no `config.parameters` row; since 0.12.22; settable since 0.12.31, whether or not the file names it, Workflow #429 R-1 and R-2) | `clock_jump_ms`: the performance controller, handed over by the start-up assembly (P-c; before, code constants). `heavy_dispatch_limit.*` and `max_concurrent_runs` (from #427-B: at most that many policy dispatches admitted or running across every instance, those chosen earlier in the round included; `1` runs one at a time; [scheduling/README.md](scheduling/README.md), "Shared Run Limits"): handed over by the start-up assembly too, and since 0.12.31 (Workflow #429 R-2) read from the configuration in effect at every policy evaluation and forward projection, the heavy limits by the controller's resource overlay and `max_concurrent_runs` by the policy host; the assembly's values hold only for a key the configuration does not carry (a host without actingd's manifest, or `max_concurrent_runs` unset, which is no limit as at assembly). `pre_input_wait_base_ms`, `curve[].extra_retries` and `pressure_floor.extra_retries`: P-k (the pre-input wait and the extra wait rounds each step is handed, Workflow #385 P-k S5); `mode`: P-m at every evaluation; the rest: P-m, P-k, P-s, P-h |
| `performance.presets` (`src/performance/presets.rs`; Workflow #429 R-2, since 0.12.31) | one key, an object: preset name → `{mode, max_concurrent_runs?, heavy_dispatch_limit_normal, parallel_enabled}` (below, "Presets") | read once at assembly, checked with the section; the CLI, MCP and the console read it from `config.parameters.performance` |
| `performance.calibration.*` (`src/performance/calibration.rs`) | PERF §10.4, 19 keys: `apply`, `band_bp`, `trouble_codes` (a list of catalog codes), the learning period, `learning_max_stage` (S0..=S4), the backstop, interval, minimum steps, `tolerance.s0` / `.s1` / `.s2` / `.stop`, `bounds.s1` to `bounds.s4` (`[min, max]` basis points; PERF's `bounds.S1`, lowercase since a key is a token), `max_shift_bp`, `pressure_max_stage` | `apply`, `learning_max_stage` and `learning_backstop_bp`: P-m's learning view (`LearningSettings`); the others: P-a, which is not built (Workflow #469 V0): they are checked and read by nothing, `trouble_codes` among them |

- **Settable:** `performance.pacing.curve` and `performance.pacing.hold.*` (M387 §5.5), and since
  0.12.31 (Workflow #429 R-2, design `429-A-runtime.md` A.1 契约 1) `performance.pacing.mode`,
  `performance.pacing.max_concurrent_runs` and `performance.pacing.heavy_dispatch_limit.normal` /
  `.paused`, and since 0.12.197 (Workflow #513) `performance.monitor.sample_interval_ms`; every other
  key is read once at assembly and changes by the file, a commit and a restart. Each settable key
  takes effect where it is read, and no run in progress is cut:

  | Key | Read again | A run in progress |
  |---|---|---|
  | `mode` | by P-m at every evaluation of the shadow measurement | its next step's `step_pacing()` answer carries the factor of the new mode; the factor segments before stay as they were ([performance-control.md](performance-control.md), "Step pacing") |
  | `max_concurrent_runs` | by the policy host at every evaluation, from the configuration in effect | not cancelled; a lower limit defers the next round's extra candidates, `policy_concurrent_runs_deferred` with the new `limit_count` |
  | `heavy_dispatch_limit.normal` / `.paused` | by the controller's resource overlay at every evaluation and forward projection | as above; the next round's heavy-scene slots follow |
  | `monitor.sample_interval_ms` | by the performance tick, for the sleep after it | not touched |

  `mode` `full` stays a file-only choice: an instruction that sets it is `config_value_invalid`
  with `config_value_problem` `out_of_range` (its learning phase, P-a, is no state to switch to and
  from while the Runtime runs), and a recorded value `full` is not restored. Leaving a file's
  `full` by instruction (`observe` or `pace`, or a preset) is allowed; clearing that instruction
  returns to the file's `full`.
- **Whole-section check** (`perf_config_invalid`, `config_key` and `config_value_problem`; through
  an instruction `config_value_invalid` with the same key and problem): the curve has at most
  **70 points** (`out_of_range` beyond; coordinator ruling 2026-10-14: 70 is the largest count
  whose serialized JSON fits the 8 KiB `ConfigureSettings` value limit for every curve these
  rules allow, the longest being 117 × points − 1 bytes, 8 189 for 70 and 8 306 for 71, so any
  curve a file may hold can also be sent by an instruction) and runs from
  `r_bp` 10 000 down to 0, strictly falling; each point is `{r_bp, stage, factor_milli,
  extra_retries, share_milli}`, its factor within 1 000 and `max_factor_milli`, its share within
  0 and 1 000, its stage S0 to S3; as R falls the factor never falls, the share never rises and
  the stage never steps back; no two neighbours drop the share from 1 000 straight to 0 (PERF
  §4.1). `tolerance` rises strictly; each `bounds.sN` has min below max, and a deeper stage's
  bounds lie no higher than the stage before it; `pressure_max_stage` is S0 to S2;
  `trouble_codes` are active catalog codes (`code_unknown`, `code_retired`) (PERF §10.4; P-a, the
  key's reader, is not built, so the list is checked and read by nothing, Workflow #469 V0). The
  context window and summary interval are at least the sampling period; each threshold pair
  ends below where it starts; an elevated severity is not above the critical one; each
  per-backend baseline has `default` and positive values; the baseline window holds at least
  its minimum and its clamp floor is not above its ceiling; `pressure_floor.kinds` are known
  pressure kinds, each once; `heavy_dispatch_limit.paused` is not above `.normal`. A value of the
  wrong type or outside a key's range is `config_value_invalid`. At start and in `check-config`
  the refusal comes before the ledger opens, exit code 1.

**Presets (Workflow #429 R-2, design `429-A-runtime.md` A.1 契约 2, Alice's rulings 98 and 99;
since 0.12.31).** `performance.presets` is the table of presets a person switches between; the
Runtime defines it and the three counters share it (the Lab's `preset set <name>` and `preset`,
MCP `ac_preset_set` and `ac_preset`, the console's top bar). It is an object, preset name → `{mode,
max_concurrent_runs?, heavy_dispatch_limit_normal, parallel_enabled}`; its default is in
`actingd.defaults.json`, it is read once at assembly and is not settable. The mapping table, in
`runtime-config` (`performance::presets::MEMBERS`), names the key each member sets, in this order:
`mode` → `performance.pacing.mode`, `max_concurrent_runs` → `performance.pacing.max_concurrent_runs`
(the only optional member), `heavy_dispatch_limit_normal` →
`performance.pacing.heavy_dispatch_limit.normal`, `parallel_enabled` →
`scheduling.parallel.enabled`. The shipped table, with the labels the console shows (the wire
names stay `standard`, `adaptive`, `light` and `custom`):

| Preset | Console label (zh / en) | `mode` | `max_concurrent_runs` | `heavy_dispatch_limit_normal` | `parallel_enabled` |
|---|---|---|---|---|---|
| `standard` | 标准（不额外放慢）/ Standard | `observe` | unwritten (no limit) | 2 | `true` |
| `adaptive` | 自适应（电脑忙时自动放慢）/ Adaptive | `pace` | unwritten | 2 | `true` |
| `light` | 轻载（我在用电脑）/ Light | `pace` | 1 | 1 | `true` |

- **Checks** (with the section's, `perf_config_invalid` naming `performance.presets`): an object;
  each name 1 to 64 bytes of `a-z`, `0-9` and `_` and not `custom` (`out_of_range`); each preset
  an object of exactly the four members, `max_concurrent_runs` optional (`wrong_type`); each
  member a value its key takes (`wrong_type`, `out_of_range`), and `mode` not `full`, which no
  instruction sets (`out_of_range`); no two presets with the same members (`section_check`).
- **Applying a preset** is one `ConfigureSettings` of its members, every key at once, all or none,
  so `host.config_overrides` is recorded once; no request kind is added. A member the preset
  leaves unwritten is a change without a value: it clears that key's online override and never
  writes a value. Any preset may be applied over a file that writes `mode` `full`: that leaves
  `full` through `mode`'s online override, and clearing it returns to the file's `full`.
- **The current preset** (`performance::presets::current_preset`, a pure function the CLI, MCP and
  the console share) is the name of the preset whose every member equals the value in effect of
  its key, else `custom`; a key without a value in effect (an unwritten `max_concurrent_runs`, no
  `config.parameters` row) equals only an unwritten member. The console reads the values from the
  rows of `config.parameters.performance` and `config.parameters.scheduling`; no row is derived
  from the current preset. A file that writes `full` with no override is `custom`. A file that
  writes `max_concurrent_runs` keeps its value after `standard` or `adaptive` (clearing returns to
  the file's value; no instruction writes "no limit"), so it is `custom` then, and `light`
  after `light`.
- **Concepts.** "Tasks at once" is `max_concurrent_runs`, policy dispatches only (Alice's ruling
  99); no key counts running emulators ([performance-control.md](performance-control.md)).
- **Defaults (Alice's ruling 98).** Since 0.12.31 the defaults file is `adaptive`'s members:
  `performance.pacing.mode` `pace` (was `observe`), `scheduling.parallel.enabled` `true` (was
  `false`), `heavy_dispatch_limit.normal` 2 and no `max_concurrent_runs`; so a new install with no
  override is `adaptive`. Online overrides an install already holds are kept across the update and
  are what its current preset is judged by; a key without one takes the new default.
- **Revision.** `actingd-config` revision 22 ([component-interfaces.md](component-interfaces.md))
  adds `performance.presets`; a file that does not name it keeps its revision, so the Runtime reads
  revisions 5 to 21 and declares [5, 22].

## The `scheduling` section (Workflow #386 SR-1)

Frozen scheduling model v1.4.2 §9 and [v012-register.md](v012-register.md) §5: every key is
parsed, checked and defaulted from v0.12.0 on, all settable, default `file` (but
`fact_refresh.overdue_ms`, which has none); the Runtime reads
`scheduling.recognition.sample_timeout_retries` and the instance's pacing factor in effect
(`performance.pacing.mode`, Workflow #385 P-k; see
[performance-control.md](performance-control.md), "Step pacing") at each step of a contained
run (the kernel's `step_pacing()`), the others take effect with the 0.12.x slices that read
them. Their meaning is
in [policy-suspension.md](policy-suspension.md) (`recognition`, `rerun`),
[cost-commit.md](cost-commit.md) (`cost_commit`) and [scheduling-blackout.md](scheduling-blackout.md)
(`blackout`); `feature_lock.*` (how long a recorded locked feature stays valid, and the codes
that end a run on one) is for slices SR-5a and SR-5b, which are not built: nothing reads either
key, and no run ends with `contained_task_feature_locked` (Workflow #469 V0); `not_run.diagnose_rows` (the most rows
`ac_diagnose` lists under `not_run` per instance) by MCP-19b (Workflow #386 SR-6b: the Lab's `diagnose`
reads it, on the command line and through MCP, from the program fact `config.parameters.scheduling` at every diagnosis). Workflow #384 D2-S2 reads
`fact_refresh.recognition_join_timeout_ms` when a successful run joins the readings it handed
to recognition ([resource-readings.md](resource-readings.md), "Kernel reading"); Workflow #384
D2-S4 reads `fact_refresh.enabled`, `min_interval_ms`, `daily_limit`, `failure_backoff_ms` and
`max_consecutive_failures` at every policy cycle, the pace of the scheduler's recognition
maintenance package dispatches ([scheduling/README.md](scheduling/README.md), "Fact refresh"); a
change takes effect from the next round. Workflow #490 FR-1 (since 0.12.81; no key, name or
default changed): `failure_backoff_ms` is both the least time from a failed reading to the next
dispatch and the unit of the rest once the failed readings in a row since the last success reach
`max_consecutive_failures` (the latest in the current activity day): the rest lasts
`failure_backoff_ms × 2^(k+1)`, `k` the failures beyond `max_consecutive_failures` (0 at it), at
most two hours, from the latest failed dispatch and never past the activity window's end, so with
the defaults 20, 40 and 80 minutes after the third, fourth and fifth failure in a row and two
hours from the sixth on; a successful scheduled run of another task on the instance, dispatched
after that failed dispatch, ends it at once. A `failure_backoff_ms` of 0 gives no backoff and no rest (the arithmetic saturates):
`min_interval_ms` and `daily_limit` then bound the readings. #503 REFRESH-MISS (since 0.12.136;
the coordinator's rulings of 12-05; no key, name or default changed): `min_interval_ms` is also the
unit of one key's own wait after successful readings in a row that left that key unknown,
`min_interval_ms × 2^(n−1)` after the end of the latest of `n`, at most two hours; every other key
keeps its own pace ([scheduling/README.md](scheduling/README.md), "A key a reading left unknown").
Workflow #384 D2-S5 reads `fact_refresh.overdue_ms`
at every policy cycle: how long one instance's candidates may wait for one key before the
transition recorder reports `fact_reader_overdue`; it has no default, so without it nothing is
reported; an instruction can set it whether or not the configuration file names it (before
0.12.31 only when the file named it, `config_key_unknown` otherwise), and clearing an
instruction over a file that does not name it leaves it unset (Workflow #429 R-1, "Keys the file
does not write"). Workflow #336 PKG-S3 reads
`suspension.lift_check_min_interval_ms` at each suspension lift check: a package's content
hash is measured at most once per interval ([policy-suspension.md](policy-suspension.md),
"Lifting (R19)"). Workflow #463 U1b (since 0.12.63, `actingd-config` revision 33, register
§1.389) reads `suspension.break_in_runs` and `suspension.break_in_ms` before each scheduled run
executes, so an instruction counts from the next run: a pair's break-in of one package content
lasts until at least that many of its runs have settled as a success or a failure and at least
that long has passed since the first of them; inside it, a linear step that meets a screen its
package never recorded ends with `contained_task_linear_unrecorded_screen` and pauses its pair at
once, after it with `page_confirmation_failed` ([policy-suspension.md](policy-suspension.md), "A
failure that pauses at its first occurrence"). No per-instance form. Workflow #386 SR-3 reads `pack_admission.check_in_check_config` in
`check-config`, `pack_admission.check_after_start` when the background admission after start
runs, and `pack_admission.suspend_codes` at each refusal of a scheduled run's preparation and in
both checks ([policy-suspension.md](policy-suspension.md), "Task package suspension").

| Key | Type | Default (`actingd.defaults.json`) |
|---|---|---|
| `scheduling.recognition.sample_timeout_retries` | integer `0..=4294967295` | `2` |
| `scheduling.rerun.condition_codes` | list of codes the catalog lists and has not retired | the model's eight codes and, since 0.12.28 (the owner's decision 92, 2026-10-29), `contained_task_paused`, and since 0.12.30 (UPD-1, a changed default), `contained_task_application_update_required`, and since 0.12.116 (#479 PERSON, a changed default), `contained_task_person_required`, and since 0.12.153 (MAINT-HOLD, a changed default), `contained_task_maintenance` ([policy-suspension.md](policy-suspension.md), "Which runs") |
| `scheduling.rerun.max_per_occurrence` | integer `0..=4294967295` | `2` |
| `scheduling.rerun.resume_stage` | `s0`…`s4` (vocabulary `pacing_stage`) | `s2` |
| `scheduling.rerun.resume_settle_ms` | milliseconds | `60000` |
| `scheduling.rerun.promote`, `.refund_counts` | boolean | `true`, `true` |
| `scheduling.rerun.expires` | `window_end` | `window_end` |
| `scheduling.cost_commit.promote` | boolean | `true` |
| `scheduling.cost_commit.max_stage` | `s0`…`s4` | `s2` |
| `scheduling.cost_commit.margin_ms` | milliseconds | `60000` |
| `scheduling.blackout.host` | list of host blackout entries | `[]` |
| `scheduling.blackout.quiet_margin_ms`, `.hard_quiet_ms` | milliseconds | `60000`, `0` |
| `scheduling.blackout.stop_in_flight_at_start` | boolean | `true` |
| `scheduling.blackout.quiet_horizon` (Workflow #386 SR-4a1) | `deadline` \| `expected` | `deadline` |
| `scheduling.day_boundary.quiet` (Workflow #386 SR-4a1) | boolean | `true` |
| `scheduling.feature_lock.locked_valid_for_ms` (read by nothing: SR-5a and SR-5b are not built) | milliseconds | `86400000` |
| `scheduling.feature_lock.codes` (read by nothing: SR-5a and SR-5b are not built) | list of codes, as `rerun.condition_codes` | `["contained_task_feature_locked"]` |
| `scheduling.not_run.diagnose_rows` | integer `0..=4294967295` | `10` |
| `scheduling.random_delay.enabled` (Workflow #405) | boolean | `false` |
| `scheduling.random_delay.min_ms`, `.max_ms` (Workflow #405) | milliseconds `0..=86400000` | `60000`, `3600000` |
| `scheduling.fact_refresh.enabled` (Workflow #384 D2-S4) | boolean | `true` |
| `scheduling.fact_refresh.min_interval_ms`, `.failure_backoff_ms` (Workflow #384 D2-S4) | milliseconds | `300000`, `600000` |
| `scheduling.fact_refresh.daily_limit`, `.max_consecutive_failures` (Workflow #384 D2-S4) | integer `0..=4294967295` | `96`, `3` |
| `scheduling.fact_refresh.recognition_join_timeout_ms` (Workflow #384 D2-S2) | milliseconds `0..=1800000` | `10000` |
| `scheduling.fact_refresh.overdue_ms` (Workflow #384 D2-S5) | milliseconds | none (unset: not reported) |
| `scheduling.fact_refresh.expected_duration_ms` (SCH-M ED-1) | milliseconds `1..=1800000` | `60000` |
| `scheduling.expected_runtime.enabled` (SCH-M ED-1) | boolean | `true` |
| `scheduling.expected_runtime.runs` (SCH-M ED-1) | integer `1..=16` | `5` |
| `scheduling.expected_runtime.margin_ms` (SCH-M ED-1) | milliseconds `0..=3600000` | `300000` |
| `scheduling.suspension.lift_check_min_interval_ms` (Workflow #336 PKG-S3) | milliseconds | `60000` |
| `scheduling.suspension.break_in_runs` (Workflow #463 U1b, since 0.12.63) | integer `1..=4294967295` | `20` |
| `scheduling.suspension.break_in_ms` (Workflow #463 U1b, since 0.12.63) | milliseconds | `604800000` |
| `scheduling.pack_admission.check_in_check_config`, `.check_after_start` (Workflow #386 SR-3) | boolean | `true`, `true` |
| `scheduling.pack_admission.suspend_codes` (Workflow #386 SR-3) | list of codes, as `rerun.condition_codes` | `["recognition_sample_budget_invalid"]` |
| `scheduling.remedy.enabled` (Workflow #411 B15) | boolean | `true` |
| `scheduling.remedy.max_per_round` (Workflow #411 B15) | integer `1..=8` | `2` |
| `scheduling.remedy.choices` (Workflow #411 B15) | list of remedy choice rows (objects) | `[]` |
| `scheduling.parallel.enabled` (Workflow #427-A) | boolean | `true` (since 0.12.31, Workflow #429 R-2 and Alice's ruling 98; `false` before) |
| `scheduling.evaluation.retry_ms` (ISO-PE, #419) | milliseconds `1..=3600000` | `15000` |
| `scheduling.evaluation.escalate_after` (ISO-PE, #419) | integer `1..=4294967295` | `3` |
| `scheduling.no_progress.enabled` (SS-4, since 0.12.34) | boolean | `true` |
| `scheduling.resource_book.enabled` (Workflow #522 BOOK-B4a-3, since 0.12.190) | boolean | `false` |
| `scheduling.resource_book.spending` (Workflow #522 BOOK-B4b-4b, since 0.12.198) | boolean | `false` |
| `scheduling.task_held.enabled` (Workflow #438 HELD-1, since 0.12.56) | boolean | `true` |
| `scheduling.task_held.after_ms` (Workflow #438 HELD-1, since 0.12.56) | milliseconds `60000..=86400000` | `1800000` |
| `scheduling.device_group.switch_failure_cooldown_ms` (Workflow #437 MAPP-2b, since 0.12.60) | milliseconds `1..=3600000` | `300000` |
| `scheduling.device_group.max_queue_wait_ms` (Workflow #437 ORD-1c, since 0.12.60) | milliseconds `60000..=86400000` | `1800000` |
| `scheduling.unavailable_probe.first_interval_ms` (Workflow #489 AVAIL-1, since 0.12.76) | milliseconds `10000..=86400000` | `60000` |
| `scheduling.unavailable_probe.factor` (Workflow #489 AVAIL-1, since 0.12.76) | integer `1..=16` | `2` |
| `scheduling.unavailable_probe.max_interval_ms` (Workflow #489 AVAIL-1, since 0.12.76) | milliseconds `10000..=86400000` | `1800000` |
| `scheduling.unavailable_probe.attention_after_ms` (Workflow #489 AVAIL-1, since 0.12.76) | milliseconds `60000..=604800000` | `3600000` |
| `scheduling.realtime.run_out_within_ms` (a realtime takeover handed over, since 0.12.196) | milliseconds `60000..=86400000` | `1200000` |
| `scheduling.realtime.look_interval_ms` (a realtime takeover handed over, since 0.12.196) | milliseconds `1000..=3600000` | `20000` |
| `scheduling.realtime.resume_rounds` (a realtime takeover handed over, since 0.12.196) | integer `1..=10` | `3` |

**A realtime takeover handed over (since 0.12.196; `actingd-config` revision 75;
[scheduling-pause.md](scheduling-pause.md), "A battle that runs out").** `run_out_within_ms` is how
long at most a battle handed over runs out under the Runtime's own pause, `look_interval_ms` how far
apart the Runtime looks at it at most (sooner after a look that pressed), and `resume_rounds` in how
many rounds it presses the resume of one it finds paused, the hand-over's own among them. Since 0.12.197
they hold for a realtime takeover handed over by its deadline too, `look_interval_ms` also for the time
between the two looks outside the battle that end such a takeover, and `run_out_within_ms` for how long
after the deadline they are waited for. The first and the last are read at the hand-over (the first also
while such a takeover waits), the interval at every look, so an instruction applies from the next; a
deadline already set stays. None has a per-instance form.

**The probes of an unavailable instance (Workflow #489 AVAIL-1, since 0.12.76; `actingd-config`
revision 35; [scheduling/README.md](scheduling/README.md), "An unavailable instance is probed
again").** The four `scheduling.unavailable_probe` keys are settable and read at every lease sweep
tick while an instance is unavailable by a failed device self-check (or, since fix round 1, by
another failed step of a connection preparation), so an instruction applies from the next tick;
none has a per-instance form. The wait before probe *n* is `first_interval_ms`
times `factor` to the power *n* − 1, never above `max_interval_ms` (a first interval above the cap
is the cap; `factor` 1 keeps every interval the first), counted from the latest of: the end of
the probe before, the instance's latest recorded self-check or dropped self-check facts (a run's,
a rung's or a preparation's opens touched the device), and the latest sweep tick at which a claim
held or waited for the instance's key. `attention_after_ms` is how long such an instance stays unavailable before a person
is told, once per unavailability, counted from its entry into the unavailable instances, not from
an earlier withdrawal (UNAVAIL-SINCE, the coordinator's ruling of 12-12). No cross-key rule refuses a value. The same intervals pace a
pair that keeps failing at its entry (Workflow #490 ENTRY-A, [policy-suspension.md](policy-suspension.md),
"A pair that keeps failing at its entry") and, since 0.12.100 (#503 PACE, register §1.545), a pair
whose scheduled runs keep failing otherwise: after its n-th failure in a row, n of 2 or more, it is
not dispatched on its instance before the interval for n − 1 has passed since that failure's
settlement ([policy-suspension.md](policy-suspension.md), "A pair whose runs keep failing"), read
at that settlement; no key is added for either. Since 0.12.153 (MAINT-HOLD) they also time the
maintenance deferral: an instance whose `health.application.maintenance` holds *n* waits the
interval for *n* from that fact's observation, read at each evaluation
([scheduling-blackout.md](scheduling-blackout.md), "Order of the deferrals"); `attention_after_ms`
tells no one of it. No key is added.

The section is checked whole at start, in `check-config` and after every instruction: a code
list entry the catalog does not list is `config_value_invalid` with `code_unknown`, a retired
one `code_retired`; a blackout entry (of the host list or, Workflow #386 SR-4a1, of an
instance's own list) that breaks a rule of [scheduling-blackout.md](scheduling-blackout.md)
("Configuration blackouts": `weekly` and `once` entries, at most 64 per list) refuses a start and
`check-config` with `blackout_config_invalid` (`field`, `blackout_source` naming the list, and
`blackout_id` when the entry has a usable id: one to 256 bytes, no control character) and an
instruction with `config_value_invalid` (`section_check`);
`random_delay.min_ms` above `random_delay.max_ms` is `config_value_invalid` (`section_check`) for
`min_ms`.

**Per instance (Workflow #405).** `instance.<instance id>.scheduling.random_delay.enabled`,
`.min_ms` and `.max_ms`, in the file the entry's `scheduling.random_delay` member, settable,
default `section:scheduling.random_delay.<member>`. The pair in effect (each side the
instance's own or the section's) is checked: `min_ms` above `max_ms` is `config_value_invalid`
(`section_check`) for the instance's `min_ms` key, so a change of one side alone is checked
against the other. The scheduler reads them from #405 D1 on: at every policy cycle it reads, for
each instance of the snapshot, the pair in effect (each member the instance's own key, otherwise
the section's), and an instance whose `enabled` is true in effect delays every task the policy
dispatches to it ([scheduling-blackout.md](scheduling-blackout.md), "Order of the deferrals",
position 9). Every member is settable while the Runtime runs; a change applies to the draws made
after it (a draw already made keeps its delay), and `enabled = false` releases the instance's
waiting tasks at the next evaluation.

**Blackouts and the day boundary per instance (Workflow #386 SR-4a1, SCH-M §3.2 D-1, D-6;
`actingd-config` revision 11).** `instance.<instance id>.scheduling.blackout`, in the file the
entry's `scheduling.blackout` member, is the instance's own blackout list: no default (an instance
whose entry names none has no entries of its own and reports no row), settable once the entry
names one, its entries checked as the host list's are.
`instance.<instance id>.scheduling.day_boundary.quiet`, in the file the entry's
`scheduling.day_boundary.quiet`, settable, default `section:scheduling.day_boundary.quiet`. Accessors `EffectiveConfig::instance_blackouts` and
`EffectiveConfig::day_boundary_quiet`; SR-4a2 reads them, and `scheduling.blackout.quiet_horizon`,
at every policy cycle.

**A client's blackout entries (Workflow #429 BX-1, since 0.12.39;
[v012-register.md](v012-register.md) §1.273).** A client (the console) builds and checks the
entries of either list with the parser the configuration check runs and the shape it reads,
through the crate it pins (`actingcommand-runtime-config`), and keeps no copy of the shape.
`BlackoutListKey` (`Host`, `Instance(<instance id>)`) names the list, its key (`config_key()`) and
its `blackout_source` (`source()`). `BlackoutEntry::parse` (one element of the list) and
`BlackoutEntry::parse_list` (the key's value) give the typed entries or the refusal `check-config`
gives (`blackout_config_invalid` with `field`, `blackout_source` and `blackout_id`), `field` pointing
into the value passed instead of the file; one element alone has no list, so the bound of 64 and
the unique ids are `parse_list`'s; a value that is not a list is `config_value_invalid`
(`wrong_type`), as `ConfigureSettings` refuses it. `BlackoutEntry::to_json` and
`BlackoutEntry::list_json` give the value the key takes, `kind` always written and members in name
order, so its text is the canonical JSON the Runtime keeps for the key: the same entries are the
same bytes, and they read back as the same entries. The Runtime's own reading does not change, and
no wire shape is new.

**Expected duration (SCH-M slice ED-1, frozen model v1.0 §3.4; `actingd-config` revision
11).** `scheduling.expected_runtime.enabled`, `.runs` and `.margin_ms` set the expected duration E
of a task package on an instance: the mean of its latest `runs` successful scheduled runs, rounded
up, plus `margin_ms`, at most the task's `loop_budget.max_runtime_ms` (SS-3, since 0.12.30: no
ceiling when the task does not write it); with no run, or with
`enabled` false, the declared value ([scheduling/README.md](scheduling/README.md), "Settlement
Feedback And Eligibility Age"). Each is also per instance,
`instance.<instance id>.scheduling.expected_runtime.<member>`, in the file the entry's
`scheduling.expected_runtime` member, settable, default `section:scheduling.expected_runtime.<member>`;
`EffectiveConfig::expected_runtime(instance_id)` returns each member's value in effect, the
instance's own or the section's. `scheduling.fact_refresh.expected_duration_ms` is the declared
duration D of a fact refresh read. ED-1 parses and checks the keys; slice ED-2 reads them: each
instance's `enabled`, `runs` and `margin_ms` at every write of a run-duration sample and every
projection of the evaluation inputs ([instance-fact-store.md](instance-fact-store.md), "Run duration
facts"), and `scheduling.fact_refresh.expected_duration_ms` at every evaluation and admission of a
fact refresh read, whose intent record carries a value other than the spec's nominal 60 000, so
recovery reserves it again. ED-2 adds no key.

**No-progress guard (SS-4, Alice's ruling 105 A; `actingd-config` revision 23; since 0.12.34).**
`scheduling.no_progress.enabled` (default `true`, settable) turns the no-progress guard on
([scheduling/README.md](scheduling/README.md), "No-progress guard"): a (task, instance) pair whose
latest run succeeded and none of whose basis facts has read a value other than at its admission
since waits, `policy_no_progress`, until one has, while it is due for the cause that run was
admitted on (SS-4b, since 0.12.55: due for another cause, it is not held). It is also per instance,
`instance.<instance id>.scheduling.no_progress.enabled`, in the file the entry's
`scheduling.no_progress.enabled` member, settable, default `section:scheduling.no_progress.enabled`;
`EffectiveConfig::no_progress_enabled(instance_id)` returns the value in effect, the instance's own
or the section's. The host reads it for every instance of the snapshot at every evaluated policy
cycle, so an instruction takes effect at the next one. `false` on an instance: the evaluation of
its pairs is the one before SS-4, the guard captures nothing for it and forgets what it kept for
it, so turning the key off and on again releases every guard of the instance.

**Resource books (Workflow #522 BOOK-B4a-3, since 0.12.190; `actingd-config` revision 65,
[component-interfaces.md](component-interfaces.md)).** `scheduling.resource_book.enabled` (boolean,
default `false`), in the file the `scheduling` section's `resource_book` member, says whether the
scheduler reads an instance's resource book ([resource-readings.md](resource-readings.md),
"Bookings"; [instance-fact-store.md](instance-fact-store.md), "Projection into the evaluation"). It is
also per instance, `instance.<instance id>.scheduling.resource_book.enabled`, in the file the entry's
`scheduling.resource_book` member, default `section:scheduling.resource_book.enabled`; both are
settable. `EffectiveConfig::resource_book_enabled(instance_id)` returns the value in effect, the
instance's own or the section's, read for every instance of the snapshot at every evaluated policy
cycle and every policy admission. The book is written the same either way, but that only with `true` a
run whose package leaves a key to its own later reading opens the key's row on it (Workflow #522 BOOK-RB;
[resource-readings.md](resource-readings.md), "Bookings", *Read back*), and a run that went on from a press
no page confirmed, or that ended without a terminal, stops rows for it (Workflow #522 BOOK-B4b-4a, since
0.12.198; *Not confirmed* and *Stopping* there). With `false`, never turned
on, no book is read, and every evaluation, admission and identity is the one before the key, and so is
every record but the book and its warnings: whatever the switch, since the same version, a run books
nothing on a reading a timeline reset has cleared ([resource-readings.md](resource-readings.md),
"Bookings", *Stopping*).

*Turned on*, the rows in force count from the next evaluation, and each key whose row had stopped on
its current record is read once first. Turning the switch, on or off, wakes no evaluation: it counts
from the next one, which another record or the scheduler's own time brings, and an intent refused at
its admission because the switch was turned since waits for that one too. What to check before turning
it on for an instance: [scheduling/README.md](scheduling/README.md), "Before an instance's books are
put in use".

*Turned off by an instruction* (`ConfigureSettings`, the Lab's `config set`), the record of a key says
nothing of what was booked on it since, and may say more than there is: each key a run had booked on
stays unknown until it is read once, asked for as any unknown key is, and after that nothing of the
book is read. What keeps it so is held in memory. So does a file that turns it off for one instance and
that the running Runtime applies (Workflow #513 B1-4, since 0.12.192; "A change of an entry" of
[runtime-interface.md](runtime-interface.md)). **Turn it off by one of the two, never by editing the
file while the Runtime is stopped**: a start that finds the switch off does not know which keys were
booked, and takes each record as it stands. The same holds for a key not yet read when the Runtime
stops after the instruction. A pool's line or reserve may then let that key be spent twice, until its
reading expires at the latest.

*Going back to a version that does not know the switch* (`actingd-config` below 65), from an instance
it is on for, is the same case, since that version reads no book: turn it off by an instruction, wait
until every key a run had booked on was read once, and only then take the member out of the file.

*Whether its rows stand for the runs before them* (Workflow #522 BOOK-B4b-4b, since 0.12.198;
`actingd-config` revision 77). `scheduling.resource_book.spending` (boolean, default `false`), in the file
the same `resource_book` member of the section and of an instance's own `scheduling`, also
`instance.<instance id>.scheduling.resource_book.spending`, default
`section:scheduling.resource_book.spending`; both settable, read with `enabled` at the same places. With it
on, a spending gate goes on by a key's row where a run told its turns would else have the key read first,
for the rows of which the Runtime knows enough ([resource-readings.md](resource-readings.md), "Bookings", *A
row that stands for the runs before it*). **It decides what is spent, and what is spent cannot be taken
back**: what to look at first is in [scheduling/README.md](scheduling/README.md), "Before its rows stand for
the runs before them". It does nothing where `enabled` is off for the instance:
`EffectiveConfig::resource_book_spending(instance_id)` returns `false` there, whatever is written.

Turned off, by an instruction or in the file, the next evaluation has none of it: each key a run told its
turns took since its reading is read once, and nothing is left to wait for, so the record alone never says
too much by it. Going back to a version that does not know it (`actingd-config` below 77) takes the member
out of the file and nothing else; going back below 65 is as above, by turning `enabled` off first.

**Held records (Workflow #438 HELD-1, since 0.12.56; `actingd-config` revision 29,
[component-interfaces.md](component-interfaces.md); [v012-register.md](v012-register.md) §1.327).**
`scheduling.task_held.enabled` (boolean, default `true`) and `scheduling.task_held.after_ms`
(milliseconds `60000..=86400000`, default `1800000`), in the file the `scheduling` section's
`task_held` member, say whether a pair held past `after_ms` leaves a held record and when
([scheduling/README.md](scheduling/README.md), "Held records"). Both are also per instance,
`instance.<instance id>.scheduling.task_held.enabled` and `.after_ms`, in the file the entry's
`scheduling.task_held` member, default `section:scheduling.task_held.<member>`;
`EffectiveConfig::task_held(instance_id)` returns each member's value in effect. All four are
settable; the host reads the pair in effect for every instance of the snapshot at every evaluated
policy cycle, so an instruction takes effect at the next one. A change touches no decision and no
hold's start (the not-run explanation's `since_unix_ms`): a lower `after_ms` reports, at the next
evaluated cycle, every run already past it; a higher one withdraws nothing written; `enabled`
`false` writes no new held record for the instance and still writes the end of each hold already
reported. Off by the file or an instruction, nothing else of the Runtime changes. A Runtime before
HELD-1 refuses a file that names either member (the section and the entry deny unknown members).

**The switch cooldown of a device group's member (Workflow #437 MAPP-2b, since 0.12.60;
`actingd-config` revision 30, [component-interfaces.md](component-interfaces.md);
[v012-register.md](v012-register.md) §1.353).** `scheduling.device_group.switch_failure_cooldown_ms`
(milliseconds `1..=3600000`, default `300000`, settable), in the file the `scheduling` section's
`device_group` member, is how long a member of a device group of several whose switch before a
run failed does not compete for its device ([device-group.md](device-group.md), "The member's
switch cooldown"). The host reads it when a switch fails, so an instruction applies to the
cooldowns that start after it; the cooldown itself is kept in memory only. It names no application
and has no per-instance form. A group of one never reads it; it is one more row of the manifest
and of `config.parameters.scheduling` on every root. A Runtime before MAPP-2b refuses a file that
names it (the section denies unknown members).

**The default queue wait of a device group's member (Workflow #437 ORD-1c, since 0.12.60;
`actingd-config` revision 32, [component-interfaces.md](component-interfaces.md);
[v012-register.md](v012-register.md) §1.373).** `scheduling.device_group.max_queue_wait_ms`
(milliseconds `60000..=86400000`, default `1800000`, settable), in the file the second member of
the `scheduling` section's `device_group` member, is the longest time a task of a member of a
device group of several waits in its device's queue when its task declares no
`max_queue_wait_ms` ([scheduling/README.md](scheduling/README.md), "Order within one device";
[device-group.md](device-group.md), "The member in front"). The host reads it at every policy cycle
whose device map names a device of several, so an instruction applies from the next round. It
names no application and has no per-instance form. A host without a device of several never reads
it; it is one more row of the manifest and of `config.parameters.scheduling` on every root. A
Runtime before ORD-1c refuses a file that names it (the `device_group` member denies unknown
members).

**Pool lines for one instance (#428 SCHED-C1e, register §1.299 SC1-12; `actingd-config` revision
28; since 0.12.54).** `instance.<instance id>.scheduling.pool_lines`, in the file the entry's
`scheduling.pool_lines` member (object, default `none`, settable), gives one instance its own lines
of its pools ([scheduling/README.md](scheduling/README.md), "Lines for one instance"): an object
of at most 32 members, each named by a pool id as the instance's `schedule.json` writes it (a
composed copy's id without `@<alias>`; in catalog mode the catalog's id, by the identifier rule:
1 to 128 bytes, a lowercase ASCII letter or digit first, then lowercase ASCII letters, digits,
`.`, `_`, `:` and `-`), each `{"stop_line", "hard_line", "trigger_line"?}`, every line an integer
in `0..=9007199254740991` or `{"type": "fact", "fact_key", "offset"}` (a fact key by the same
identifier rule, an offset within ±9007199254740991, no other member), a reference read in the
pool's scope. For a pool it names, on that instance, the set replaces the catalog's lines whole (a
`trigger_line` it does not write is the capacity); every other pool and instance keeps the
catalog's lines. `EffectiveConfig::pool_lines(instance_id)` returns the set in effect; the host
reads it for every instance of the snapshot at every evaluated policy cycle and hands it to the
evaluation, so an instruction takes effect at the next one, and a change ends no capped episode.
The instance's whole-instance check refuses, `config_value_invalid` with the instance's key and the
JSON pointer into the value of what breaks the rule (`/<pool id>`, `/<pool id>/<line>`,
`/<pool id>/<line>/<member>`): a value, a pool's value, a line or a reference of another shape or
with another member (`wrong_type`); a pool beyond the 32nd, a member that is no pool identifier, a
constant, an offset or a fact key outside its range (`out_of_range`); a set without both lines, at
the one missing, and `H < S ≤ T` broken between two constants or two references to one fact, at
the hard line or the trigger line (`section_check`). A start and `check-config` refuse the file's
value the same way. Only an instruction also asks the active catalog generation: each pool the
request's value names must be one the generation gives the instance with a declared valuation,
else `config_value_invalid` (`section_check`, pointing at the pool); the host fills the check
context with those pools before the request is checked (`CheckContext::with_valued_pools`), as it
fills the backends. A start's restore, `check-config` and a change of another key do not ask it,
so a value whose pool a later generation no longer gives the instance is kept and changes nothing
while the pool is absent. Channels: the Lab's `config set` and `config clear`, MCP `ac_config_set`
(observer tier, as every key but the backends), the console (no tier row: hidden until the UI
repository adds one).

**Per-instance lanes (Workflow #427-A; `actingd-config` revision 19).**
`scheduling.parallel.enabled` (default `true` since 0.12.31, Workflow #429 R-2 and Alice's ruling
98, `false` before; settable) chooses where the policy driver runs
an admitted scheduled run: `false`, on its own thread, one run after another, as before;
`true`, on the run's instance worker (`actingd-instance-<alias>`), so a long run on one instance
holds neither the round nor another instance ([scheduling/README.md](scheduling/README.md),
"Per-Instance Lanes"). actingd reads it at the start of every policy round, the initial round
included, so an instruction (`ac_config_set`, the Lab's `config set`) takes effect at the next
round; a run already handed to a worker finishes and is settled there. Accessor
`EffectiveConfig::scheduling_parallel_enabled`.

**Skipped evaluations (ISO-PE, #419; `actingd-config` revision 20, which RB-2 raised in the same
release).** A policy evaluation whose failure is not global is skipped and recorded
(`policy_evaluation_skipped`), and evaluated again `scheduling.evaluation.retry_ms` later
(default `15000`, `1..=3600000`: never zero, so a failure that repeats is no busy loop);
`scheduling.evaluation.escalate_after` skips in a row (default `3`, at least `1`) record
`policy_evaluation_awaiting_person` once, and the Runtime keeps running
([scheduling/README.md](scheduling/README.md), "Evaluation failures"). An outcome projection not
ready yet waits one debounce instead, at most `escalate_after` times in a row (each wait counts
toward the run), before it is skipped the same way. Both are settable; the
host reads them at every skipped evaluation, so an instruction takes effect at the next one. In
the file they are the `scheduling` section's `evaluation` member; a Runtime before 0.12.28
refuses a file that names it, because the section denies unknown members. Read with
`EffectiveConfig::scheduling` (`SchedulingConfig::evaluation`).

**Remedies (Workflow #411 B15, [remedies.md](remedies.md); parsed and checked by slice R3,
v0.12.3).** `scheduling.remedy.enabled` turns declared remedies on (`false`: every remedy key is a
plain named outcome again, the package checks still run); `scheduling.remedy.max_per_round` is the
number of remedy requests per blocked layer and round (`1..=8`); `scheduling.remedy.choices` is the
host-wide list of remedy choice rows, objects of the shape of the instance fact
`session.remedy.choices` (`{"row": "allow", "need", "capability"}`, `{"row": "none", "need"}`,
`{"row": "parameter", "capability", "parameter", "value"}`; tokens `^[a-z][a-z0-9_]{0,63}$`,
`none` never a capability, no duplicate row, no `none` with an `allow` of the same need, no two
values for one parameter of a capability, at most 256 rows). Per instance,
`instance.<instance id>.scheduling.remedy.choices` (in the file the entry's
`scheduling.remedy.choices` member), default `section:scheduling.remedy.choices`: when
set, it replaces the section's list as a whole. All four are settable; their defaults live only
in `actingd.defaults.json`, never as code constants. A row that breaks the shape refuses the
configuration as `config_value_invalid` (`config_key`) at load, in `check-config` and in
`ConfigureSettings`, with `config_value_problem` `wrong_type` (a row that is no object; a `row` or
field missing or not a string; a member its kind does not have), `out_of_range` (an unknown `row`;
a name outside the charset; `none` as a capability; more than 256 rows) or `section_check`, at the
later row (a row twice; a `none` with an `allow` of the same need; two `parameter` rows of the same
capability and parameter with different values); a row whose names the bound packages do not
declare is not refused here but is a check-config note `policy_remedy_declaration_unusable` and, at use, a stop for a person
(slices R4 and R7). The section rows are recorded in `config.parameters.scheduling`, the
per-instance rows in `config.parameters.instance.<instance id>`. The four keys raise `actingd-config` to
revision 6 in the release that carries them (once per release, whichever slice of the release
needs it first): v0.12.3 declares [5, 6]. The chain depth (3) is no key.

## The `ledger_observer` section (Workflow #383 AO-1)

[ledger-observer.md](ledger-observer.md) §15 and [v012-register.md](v012-register.md) §5: every
key is parsed, checked and defaulted from v0.12.0 on, default `file`. The Runtime reads
`write_attempts`, `write_retry_backoff_ms`, `flush_attempt_stall_ms`, `health_probe_interval_ms`
and `dump_max_bytes` when the ledger opens: they make the writer's failure plan
([ledger-observer.md §9](ledger-observer.md#9-write-failure-retry-dump-fatal-ao-1)); a host
started without actingd's manifest reads the defaults file's values. The other keys take effect
with AO-2 (the capture queue, its batches and the request ring), AO-5 (the tag rules) and AO-8
(the probes and status).

| Key | Type | Default (`actingd.defaults.json`) | Settable |
|---|---|---|---|
| `ledger_observer.buffer_bytes` | integer, at least 1 | `67108864` (64 MiB) | no |
| `ledger_observer.buffer_records` | integer, at least 1 | `20480` | no |
| `ledger_observer.buffer.tier1_ratio`, `.tier2_ratio`, `.tier3_ratio` | decimal | `0.6`, `0.75`, `0.9` | no |
| `ledger_observer.buffer.hysteresis_ratio` | decimal | `0.1` | no |
| `ledger_observer.spill_batch_bytes` | integer, at least 1 | `4194304` (4 MiB) | no |
| `ledger_observer.dump_max_bytes` | integer, at least 1 | `1073741824` (1 GiB) | no |
| `ledger_observer.flush_batch_records`, `.flush_batch_records_busy` | integer, at least 1 | `256`, `2048` | no |
| `ledger_observer.write_attempts` | integer `1..=4294967295` | `5` | no |
| `ledger_observer.write_retry_backoff_ms` | list of milliseconds, one per attempt | `[0, 100, 250, 500, 1000]` | no |
| `ledger_observer.flush_attempt_stall_ms` | milliseconds, at least 1 | `120000` | no |
| `ledger_observer.flush_lag_warn_ms` | milliseconds, at least 1 | `5000` | yes |
| `ledger_observer.health_probe_interval_ms` | milliseconds, at least 1 | `1000` | no |
| `ledger_observer.probe_interval_ms` | milliseconds, at least 1 | `60000` | yes |
| `ledger_observer.probe_sample_keys` | integer, at least 1 | `1024` | yes |
| `ledger_observer.request_index_records` | integer, at least 1 | `4096` | no |
| `ledger_observer.status_gap_window_ms` | milliseconds, at least 1 | `86400000` | yes |
| `ledger_observer.read_budget_ms` (#411 A51) | milliseconds `1..=9999` | `1000` | no |
| `ledger_observer.close_timeout_ms` (#411 A51) | milliseconds, above `read_budget_ms` | `60000` | no |
| `ledger_observer.open_timeout_ms` (P0-LO) | milliseconds `10000..=600000` | `600000` | no |
| `ledger_observer.open_warn_ratio_milli` (P0-LO) | integer `100..=1000` (thousandths) | `500` | no |
| `ledger_observer.history_page_rows` (#422 LN-5) | integer `1..=4096` | `256` | no |
| `ledger_observer.writer_reply_timeout_ms` (#422 LN-TUNE) | milliseconds `1000..=600000`, above `read_budget_ms` | `10000` | no |
| `ledger_observer.open_verify_tail_records` (#422 LN-8) | integer `1..=1000000` | `4096` | no |
| `ledger_observer.scrub_rows_per_second` (#422 LN-9) | integer `1..=100000` | `625` | yes |
| `ledger_observer.scrub_chunk_rows` (#422 LN-9) | integer `1..=4096` | `256` | no |
| `ledger_observer.scrub_pass_interval_ms` (#422 LN-9) | milliseconds `60000..=86400000` | `2400000` | no |
| `ledger_observer.read_check_vm_steps` (#422 LN-WS) | integer `100..=1000000` | `10000` | no |
| `ledger_observer.history_scan_rows` (#422 LN-WS) | integer `1024..=1048576` | `65536` | no |
| `ledger_observer.frame_query_steps_per_second` (#422 LN-7c Q) | integer `1000..=100000000` | `500000` | yes |
| `ledger_observer.frame_query_chunk_frames` (#422 LN-7c Q) | integer `1..=4096` | `256` | no |
| `ledger_observer.scrub_whole_file_check_interval_ms` (0.12.193) | milliseconds `3600000..=2592000000` | `86400000` | no |
| `ledger_observer.wal_checkpoint_interval_ms` (0.12.193) | milliseconds `100..=60000` | `1000` | no |
| `ledger_observer.wal_limit_bytes` (0.12.193) | integer `16777216..=17179869184` (bytes) | `1073741824` | no |
| `ledger_observer.wal_over_limit_ms` (0.12.193) | milliseconds `1000..=86400000` | `300000` | no |
| `ledger_observer.scrub_progress_interval_ms` (0.12.196) | milliseconds `60000..=86400000` | `600000` | no |
| `ledger_observer.scrub_overdue_days` (0.12.196) | integer `1..=365` (days) | `7` | no |
| `ledger_observer.scrub_whole_file_check_wal_limit_bytes` (0.12.200) | integer `16777216..=68719476736` (bytes), not below `wal_limit_bytes` | `17179869184` | no |
| `ledger_observer.fact_snapshot_interval_ms` (0.12.205) | milliseconds `60000..=3600000` | `600000` | yes |
| `ledger_observer.scrub_table_check_bytes_per_second` (0.12.205) | integer `1048576..=1073741824` (bytes) | `33554432` | no |
| `ledger_observer.scrub_table_check_burst_bytes` (0.12.205) | integer `65536..=268435456` (bytes) | `4194304` | no |
| `ledger_observer.scrub_table_check_memory_yield_milli` (0.12.205) | integer `10..=500` (thousandths of the physical memory) | `125` | no |
| `ledger_observer.scrub_table_check_memory_yield_min_bytes` (0.12.205) | integer `67108864..=68719476736` (bytes) | `536870912` | no |
| `ledger_observer.scrub_table_check_memory_yield_max_bytes` (0.12.205) | integer `67108864..=68719476736` (bytes), not below the one before | `8589934592` | no |
| `ledger_observer.scrub_table_check_memory_resume_milli` (0.12.205) | integer `1000..=2000` (thousandths of the yield line) | `1250` | no |
| `ledger_observer.scrub_table_check_estimate_window_ms` (0.12.205) | milliseconds `0` (no estimate) or `60000..=86400000` | `0` | no |
| `ledger_observer.scrub_table_check_deferrals_warn` (0.12.205) | integer `2..=100` | `3` | no |
| `ledger_observer.start_read_log_path` (0.12.206) | an absolute path | none: no row, and nothing is written | no |
| `ledger_observer.tag.workbench_patterns` | list of key patterns | ledger-observer.md §15 | no |
| `ledger_observer.tag.reobserve_prefixes` | list of key prefixes | ledger-observer.md §15 | no |

A key that is not settable is read when the ledger opens, before any instruction value is
restored ("used before the ledger opens"): the capture queue and the writer with its probe
exist from then on. The section is checked whole at start, in `check-config` and after every
instruction; a broken rule is `config_value_invalid` (`section_check`) for the key it concerns:
the tiers rise strictly within (0, 1] (`tier1_ratio` above 0 and below `tier2_ratio`,
`tier2_ratio` below `tier3_ratio`, `tier3_ratio` at most 1); `hysteresis_ratio` lies within
(0, 1); (`tier3_ratio` − `tier2_ratio`) × `buffer_bytes` is at least `spill_batch_bytes`;
`write_retry_backoff_ms` lists exactly `write_attempts` waits; the tag lists hold non-empty texts
without spaces or control characters; `read_budget_ms` lies below the writer's reply limit
`writer_reply_timeout_ms` (#411 A51; #422 LN-TUNE) and `close_timeout_ms` above `read_budget_ms`
(#411 A51). A ratio or a wait of the wrong type is `wrong_type`.

P0-LO (Runtime v0.12.11, `actingd-config` revision 10): `open_timeout_ms` is the deadline of the
start's ledger open (it was a fixed 120 s): the host's own open takes it as its maintenance
deadline, in whole seconds rounded up, and so does the frame retention recovery right after the
open; the offline `ledger-maintenance` keeps its own 120 s, and `unlock-owner`, which opens the
ledger as a start does, takes this key's default since 0.12.205 whatever the file sets. Since 0.12.193
one read of the open is not held to it: the read of every owner record, made only when the open
cannot bound its owner read, has no fixed limit, ends with the history and says how far it is in
the daemon's log ([ledger-store.md](ledger-store.md), "Open, ownership and append durability");
the time it takes still counts in the measured time below.
`ledger_opened` and `ledger_open_measured` report it as `timeout_ms`. When the open's measured
time (the sum of the phases `ledger_opened` reports) exceeds `open_timeout_ms` ×
`open_warn_ratio_milli` / 1000, actingd writes one warning `ledger_open_slow` (`elapsed_ms`,
`timeout_ms`, `event_count`) right after `ledger_opened`
([ledger-observer.md §15](ledger-observer.md#15-configuration-keys-ledger_observer)). Both keys
are read when the ledger opens (not settable); a value outside its range is `config_value_invalid`
(`out_of_range`).

#422 LN-5 (v0.12.13, `actingd-config` revision 12): `history_page_rows` is the rows of one page of a
history read; the ledger reads its history from SQLite a page at a time, and the Runtime's paged
history reads take as many events per page, at most a query page's 1 024
([ledger-observer.md §15](ledger-observer.md#15-configuration-keys-ledger_observer)). It is read
when the ledger opens (not settable); a value outside `1..=4096` is `config_value_invalid`
(`out_of_range`).

#422 LN-TUNE (`actingd-config` revision 12): `writer_reply_timeout_ms` is how long a caller waits
for one reply of the ledger writer (until LN-TUNE the ledger's fixed 10 s): every writer command,
a subscription's replay page and the host's boundaries that confirm deferred appends wait it (since
0.12.197 not the ledger's close, which confirms them within `close_timeout_ms`); one that runs out
is `writer_response_timeout`
([ledger-observer.md §15](ledger-observer.md#15-configuration-keys-ledger_observer)). Since
0.12.193 an append, a scheduled settlement and the reads of a start do not, nor since 0.12.195 the
reads the running Runtime cannot go on without (ledger-observer.md §9.1): they wait until the
writer answers or is judged stuck, in a write or in anything else (`flush_attempt_stall_ms`). It is read
when the ledger opens (not settable); a value outside `1000..=600000` is `config_value_invalid`
(`out_of_range`), and a `read_budget_ms` not below it is `config_value_invalid`
(`section_check`) for `read_budget_ms`.

#422 LN-8 (`actingd-config` revision 13): `open_verify_tail_records` is how many of the newest
records the start's ledger open reads and authenticates; the open reads no older record, which a
reader authenticates when it reads it and `ledger-maintenance verify --full` and the background re-check
read in full ([ledger-observer.md §15](ledger-observer.md#15-configuration-keys-ledger_observer);
[ledger-store.md](ledger-store.md#open-ownership-and-append-durability)). #422 LN-VERIFY:
`ledger-maintenance verify` without flags reads the same number from the file. It is read when the
ledger opens (not settable); a value outside `1..=1000000` is `config_value_invalid`
(`out_of_range`).

#422 LN-9 (`actingd-config` revision 13; LEAN-L §6, Alice's ruling 57): the pace and the limits
of the ledger's background scrub of the whole chain
([ledger-observer.md §15](ledger-observer.md#15-configuration-keys-ledger_observer)).
`scrub_rows_per_second` is the rows a second it reads and authenticates; it is settable, and the
scrub reads the value in effect after each chunk (at start, once the instruction values are
restored, and after every instruction). `scrub_chunk_rows` is the rows of one chunk, each in a
read transaction of its own, and `scrub_pass_interval_ms` the least time from the start of one
pass to the start of the next; both are read when the ledger opens (not settable). The defaults
read 1.5 million records in about 40 minutes. A value outside its range is
`config_value_invalid` (`out_of_range`).

#422 LN-WS (`actingd-config` revision 14; the production stop of 2026-10-26 19:12:43):
`read_check_vm_steps` is how often, in SQLite virtual-machine steps, a read that serves a Runtime
request looks at its `read_budget_ms` inside a statement, and `history_scan_rows` how many
sequences one history statement of a view page spans at most
([ledger-observer.md §15](ledger-observer.md#15-configuration-keys-ledger_observer)). Both are
read when the ledger opens (not settable); a value outside its range is `config_value_invalid`
(`out_of_range`).

#422 LN-7c Q (`actingd-config` revision 16; `rd-1026/ln7c/final-query.md` §1.5, §5):
`frame_query_steps_per_second` is the SQLite virtual-machine steps a second the frame
cleaner's statements take; it is settable, and the cleaner reads the value in effect after
each statement. `frame_query_chunk_frames` is the frames of one statement L or K, read at
start (not settable). A value outside its range is `config_value_invalid` (`out_of_range`).

0.12.193 (`actingd-config` revision 69; the production stop of 2026-12-27,
[ledger-observer.md §15](ledger-observer.md#15-configuration-keys-ledger_observer)):
`scrub_whole_file_check_interval_ms` is the least time between two of the scrub's whole-file
checks (until 0.12.196 also from each open of the ledger to the first; since then a restart does not
start it again); a due check runs at the end of a pass.
`wal_checkpoint_interval_ms` is how often the database's write-ahead log is copied back into the
database file in the background; no commit copies it. `wal_limit_bytes` is the length the log should
not pass (until 0.12.200 also the one above which the whole-file check gave its read snapshot back,
so that it did not end on a busy Runtime), and `wal_over_limit_ms` how long the log may
stay longer than that before `ledger_wal_over_limit` says so (again each time it doubled). All four
are read when the ledger opens (not settable); a value outside its range is `config_value_invalid`
(`out_of_range`).

0.12.196 (`actingd-config` revision 73;
[ledger-observer.md §15](ledger-observer.md#15-configuration-keys-ledger_observer)):
`scrub_progress_interval_ms` is how often at most the scrub records how far its pass is, so that a
restart goes on there; a shorter one lets a restart read less twice and writes more records.
`scrub_overdue_days` is after how many days without a round, a pass over every record and the
whole-file check at its end, the warning `ledger_check_overdue` is written, then once a day until one
ends; it is written no earlier than a day after a whole-file check fell due
(`scrub_whole_file_check_interval_ms`), whatever number of days is set. Both are read when the
ledger opens (not settable); a value outside its range is `config_value_invalid` (`out_of_range`).

0.12.200 (`actingd-config` revision 78;
[ledger-observer.md §15](ledger-observer.md#15-configuration-keys-ledger_observer)):
`scrub_whole_file_check_wal_limit_bytes` is the write-ahead log's limit while the scrub's whole-file
check reads one table of the file, whose read snapshot keeps the log from being copied back. A longer
log ends that table's read, which is tried again at the end of the next pass; and meanwhile
`ledger_wal_over_limit` is judged by this limit. The disk needs that much room beside the database. It
is read when the ledger opens (not settable); a value outside its range is `config_value_invalid`
(`out_of_range`), and so is one below `wal_limit_bytes` in effect (`section_check`).

0.12.205 (#285 S1, `actingd-config` revision 80;
[runtime-fact-store.md](runtime-fact-store.md), "Periodic snapshot"):
`fact_snapshot_interval_ms` is the least time between two writes of the Runtime's whole fact store
into the ledger, made only while the store changes; until then it was 60 000 ms and no key. Each
change of a fact is a record of its own the moment it is made, whatever the interval, and a start
rebuilds the store from the last whole one and the changes after it. So a longer interval writes
less and, when the process crashed, leaves the next start more changes to read, never fewer facts.
A power loss can take the newest observations whatever the interval, and in one case more of them
with a longer one (the same section says which). The first write of each start does not wait for the
interval: it is due a minute after the start, and a write the ledger's writer did not answer in time
is tried again a minute later; neither minute is a key. It is settable: the host reads the
value in effect at every performance tick and measures it from the last time one ended. A value
outside its range is `config_value_invalid` (`out_of_range`).

0.12.205 (`actingd-config` revision 81;
[ledger-observer.md §15](ledger-observer.md#15-configuration-keys-ledger_observer)): what the scrub's
check of one table of the file may use. The first six were fixed until then, at their defaults.
`scrub_table_check_bytes_per_second` is how much it reads a second, by its estimate, and
`scrub_table_check_burst_bytes` how much at once before it waits. It gives way when the machine's
available memory is at or below `scrub_table_check_memory_yield_milli` thousandths of the physical
memory, kept between `scrub_table_check_memory_yield_min_bytes` and
`scrub_table_check_memory_yield_max_bytes`, and begins again once available memory has reached
`scrub_table_check_memory_resume_milli` thousandths of that line.
`scrub_table_check_estimate_window_ms` turns the estimate on: before each table the scrub works out
how long its check would take and what the write-ahead log, growing as it did over that time, would
become; a table whose check the log would not outlast within `scrub_whole_file_check_wal_limit_bytes`
is not begun. An hour (`3600000`) suits a large database: about as long as its largest table takes, so
that neither a lull nor a burst stands for what is usual. `0`, the default, measures and estimates
nothing. `scrub_table_check_deferrals_warn` is after how many deferrals of the same table in a row, for
whatever cause, the warning `ledger_check_table_deferred` is written, and then after each as many more;
and a table that was not begun for its estimate that many times in a row is begun the next time all the
same, within the log's limit as ever.
All are read when the ledger opens (not settable); a value outside its range is
`config_value_invalid` (`out_of_range`), and so are a greatest yield line below the least and a window
between 0 and a minute (`section_check`).

0.12.206 (Workflow #285 R4, `actingd-config` revision 87;
[ledger-observer.md §15](ledger-observer.md#15-configuration-keys-ledger_observer)):
`start_read_log_path` is for the rehearsal of a reclaim on a copy of a state root, never for a Runtime at
work: the file in which the Runtime says which ledger records it read. Without it, the default, nothing
is kept and nothing written. A path that is not absolute is `config_value_invalid` (`section_check`).

The top-level key `frame_retention_evidence_max_age_days` (integer `1..=3650`, default `15`,
settable; beside the two dedup switches of revision 4, settable since 0.12.197 and taken at each
pass start too, and once beside `frame_retention_enabled`, which Workflow #513 A1 retired) is the
age, by a frame's
ingestion time, at which the cleaner removes an evidence frame in `kept\` that no agent or
person confirmed reading; a confirmed one goes at its next pass, whatever its age. The
cleaner takes it at each pass start, so an instruction takes effect at the next pass; a value
outside its range or of another type is `config_value_invalid`. actingd reports it in
`config.parameters.top_level`, which `actingledger frames` reads
([ledger-store.md](ledger-store.md), "Frame cleaner" and "Frame listing"). There is no 14-day
key (the 14-day question answered A).

The top-level key `frame_retention_diagnostic_max_age_days` (`actingd-config` revision 50; integer
`1..=3650`, **no default anywhere**, settable, console tier `hidden`) is the age, by its ingestion
time, at which the frame cleaner removes a diagnostic JSON object of an ended run with its use lock
([ledger-store.md](ledger-store.md), "Frame cleaner"); one of a run confirmed as read after it was
written goes at the next pass, whatever its age, and a Lab run's never goes, confirmed or not. While
neither the configuration file names it nor an instruction sets it, the cleaner lists, asks about
and removes no JSON object, a confirmed run's neither; a file that does not name it renders no row
of it. The cleaner takes the value in effect at each pass start, so an instruction, or clearing one,
takes effect at the next pass; a value outside its range or of another type is
`config_value_invalid`.

## The `device_link` section (Workflow #398 RD-2)

Model-398 v1.1 §4.6 and [v012-register.md](v012-register.md) §1.52: how the Runtime watches the
wired link of a bound handset (one `adb track-devices` process per Runtime, only while a bound
handset is configured) and restores it. Every key is read where it is used, so an instruction may
change each while the Runtime runs: the watch's keys at its next restart, the others at the next
link change, restore or timer. The values are starting points the real-device check may tune.

| Key | Type | Default (`actingd.defaults.json`) | Settable |
|---|---|---|---|
| `device_link.watch.restart_backoff_ms` | list of milliseconds, the last one reused for every later restart | `[1000, 5000, 30000]` | yes |
| `device_link.watch.restart_limit` | integer `1..=100` | `5` | yes |
| `device_link.watch.restart_window_ms` | milliseconds, at least 1 | `600000` | yes |
| `device_link.settle_ms` | milliseconds `0..=60000` | `3000` | yes |
| `device_link.offline_action` | `wait` or `kick_once` | `wait` | yes |
| `device_link.restore_retry_ms` | list of milliseconds, one per new preparation after a failed one | `[5000, 15000, 60000]` | yes |

- A watch that ends is started again after its restart wait (`device_watch_restarted`); more
  restarts than `watch.restart_limit` within `watch.restart_window_ms`, a watch that cannot
  start, or an output of unknown shape is `device_watch_failed`: every handset is `unwatched`
  and unavailable until a person's self-check of a handset starts the watch again. Since 0.12.197
  each such record is also a line of the daemon's log, `ERROR actingd: device_watch_failed` with
  its `device_watch_problem`.
- Since 0.12.198 a watch that runs and gives no first list is told too. adb writes the list as soon
  as it is asked, so the watch has the time its adb has for one command from its opening, a restart's
  included (`command_timeout_ms` of the first bound handset by alias, 12 000 ms by default; no key of
  its own). Then it is one `device_watch_failed` with `first_list_overdue`, with its line in the
  daemon's log, and every handset is `unwatched` and unavailable. The watch is left running: its
  first list, when it comes, is `device_watch_recovered`, and each handset goes on by its state in
  it, one at `device` through `settle_ms` and its preparation, with nobody asked. If the watch ends
  instead it is started again as above; a person's self-check of a handset starts another at once.
- The watch reads one frame each time the device list changes: four hexadecimal digits, the
  payload's length in bytes, then the payload, one line `<serial>`, a tab, `<state>` and a newline
  per device (`0000` for no device). A Windows adb writes each newline as a carriage return and a
  newline while the length still counts the newline alone; since 0.12.197 the pair is read as the
  newline (until 0.12.196 it was an output of unknown shape). A carriage return without its newline
  still is one. Since 0.12.198 a line is cut at its first tab and its serial kept as it is, spaces
  included. A line that is no text, or has no serial or no printable state around that tab, is left
  out and the others are read; a list with more such lines than the one before it is one
  `device_watch_lines_skipped` with their `count`. A payload in which no line can be read is still an
  output of unknown shape (until 0.12.197 one such line, or a serial with a space, made it one).
- A run whose device fails (its capture or its input does not open or fails) while the watch sees
  its handset at another state than `device` ends with `device_link_lost`, that failure its cause.
  Since 0.12.197 two failures keep their own code: any met while the handset is `unwatched`, when
  nobody knows whether it left, and one of the run's display map or task geometry
  (`display_map_unresolved`, `display_map_stale`, a mapped input outside its box, the
  `contained_task_geometry_*` codes), whose frame the device delivered; a read of the display's
  geometry that failed, or found the frame's producer gone, is the device's. What that costs while
  the handset is `unwatched`: the failure is handled as any instance's, not as a link that is
  waited for. A scheduled run whose input failed fatally isolates its instance and, where its
  package is no `linear_steps` one, pauses that pair of tasks; one whose capture failed starts a
  ladder, which the link's guard stops at once; a direct run isolates nothing. The other
  applications of the handset are not touched. Either way a person's self-check of the handset is
  what brings it back, as before, when the watch failed.
  Since 0.12.198 an end the run itself decided on what the handset had shown keeps its own code too,
  whatever the link: its navigation's (`contained_task_navigation_*`), a page or a dialog's (an
  interrupt page's limit or end, `contained_task_application_update_required`,
  `contained_task_person_required`, `contained_task_maintenance`,
  `contained_task_environment_reset`, a choice on a screen no page is recognised on), and a capture
  pause for memory that the run's stop ended. A device failure met on the way there is still the
  link's.
- A handset back at `device` for `settle_ms` gets its preparation on a self-check claim; a failed
  one is tried again after each wait of `restore_retry_ms`, and when they are used up the Runtime
  waits for the next link change or a person's self-check.
- Since 0.12.198 every application of one phone comes back with it, each by its own preparation, one
  after the other on the phone's queue; one whose self-check fails is unavailable alone. The first
  list finds a handset prepared only when this Runtime prepared it, whatever a self-check kept by a
  clean restart says. While the phone is held for another member's unconfirmed close
  ([device-group.md](device-group.md), "A failure stays where it belongs") a member's preparation
  stays owed and spends no wait of `restore_retry_ms`; it is told once, by a
  `device_held_for_member_close` record of that member with the other one as its `alias`.
- Since 0.12.198 a handset an instance pause holds, in any stage, is left alone
  ([scheduling-pause.md](scheduling-pause.md), "Restore at start"): the first list, a link that
  comes back and a late first list queue no preparation of it and open nothing (until 0.12.197 they
  prepared one without a passed self-check). It stays withheld until its self-check, and the
  phone's other applications come back without it. The end of the pause prepares it: the reconnect
  of its resume or of its deadline, after which nothing is owed, or, when the pause ended without
  one or that reconnect failed, the link's own preparation at once. The global pause is no such
  pause: under it a handset is prepared as ever.
- Since 0.12.198 a handset's availability names a link state (`device_link:<state>`) only while its
  link is in it. At a start, back at `device`, and once a person's self-check started the watch
  again, the handset is withheld by the self-check gate instead (`backend_selfcheck:unchecked`,
  `availability_source` `self_check`) until its preparation passes. One that fails is then the
  reason, and the handset is probed as any instance its self-check made unavailable
  ([scheduling/README.md](scheduling/README.md), "An unavailable instance is probed again").
- `kick_once` sends one `adb -s <serial> reconnect` per `offline` episode (only that transport);
  `wait` sends nothing. No value makes the Runtime run `kill-server`, `reboot`, `usb` or `tcpip`.
  Workflow #437 AG-1 (since 0.12.135): the members of a device group bound to one serial share
  that one reconnect per episode; each still waits and is prepared again as its own handset
  ([device-group.md](device-group.md), "Handsets of one Android device").

The section is checked whole at start, in `check-config` and after every instruction; a broken
rule is `config_value_invalid` (`section_check`) for the key it concerns: both lists are
non-empty and `watch.restart_window_ms` is at least the first restart wait. A wait that is no
number of milliseconds is `wrong_type`.

## The `device_state` section (Workflow #398 RD-5b)

Model-398 v1.1 §7.8 and [v012-register.md](v012-register.md) §1.59: how the Runtime reads the
device state of a bound handset and when that state holds it. Every key is read where it is used,
so an instruction may change each while the Runtime runs: the sampling keys at the next sample,
the others at the next start gate or input. The values are starting points the real-device check
may tune; `in_use_gate` is off because the handset is a dedicated one (Alice, 2026-10-13,
model-398 §16 item 2).

| Key | Type | Default (`actingd.defaults.json`) | Settable |
|---|---|---|---|
| `device_state.sample_interval_ms` | milliseconds `5000..=3600000` | `60000` | yes |
| `device_state.fact_ttl_ms` | milliseconds, at least the sampling interval | `180000` | yes |
| `device_state.wake_settle_ms` | milliseconds `100..=10000` | `1000` | yes |
| `device_state.keepalive_margin_ms` | milliseconds | `60000` | yes |
| `device_state.keyguard_insecure` | `dismiss` or `wait` | `dismiss` | yes |
| `device_state.screen_asleep` | `wait` or `wake` | `wait` | yes |
| `device_state.battery_min_percent` | integer `0..=100` | `15` | yes |
| `device_state.thermal_hold_at` | a thermal status (`none`, `light`, `moderate`, `severe`, `critical`, `emergency`, `shutdown`) | `severe` | yes |
| `device_state.thermal_resume_below` | a thermal status below `thermal_hold_at` | `moderate` | yes |
| `device_state.in_use_gate` | boolean | `false` | yes |
| `device_state.in_use_backoff_ms` | milliseconds `10000..=3600000` | `300000` | yes |

- A bound handset whose link is `device` is read every `sample_interval_ms` (read-only commands
  only; a sample never wakes the screen) and its `device.*` facts live for `fact_ttl_ms`.
- At a run's start, and before an input of a run once the time since the last one reaches the
  screen-off timeout read on the handset less `keepalive_margin_ms`, a dark screen gets one wake
  key and waits `wake_settle_ms`; a keyguard without a credential gets one dismissal under
  `dismiss`, or waits for a person under `wait`.
- Workflow #515 NO-WAKE (`actingd-config` 53): the wake key above is sent only under
  `screen_asleep` `wake`. Under `wait`, the default, a screen that is not awake gets nothing: at
  a run's start the run does not start (`device_asleep`), and the handset holds
  (`device_state:asleep`) until a sample reads its screen awake; no sample and no start gate reads
  the two screen-timeout settings. Before an input of a run nothing is sent to the handset: the
  latest reading the Runtime keeps of the screen (the start gate's, or a later sample's, at most
  `fact_ttl_ms` old; none or an older one counts as awake) decides, and one that found it not
  awake ends the run `device_asleep` before the input. Changing the default moved no running
  instance: no production instance was a bound handset when it changed.
- On no power source below `battery_min_percent`, at or above `thermal_hold_at`, and (with
  `in_use_gate`) another application in front at a run's start, the handset holds; a thermal hold
  lifts only below `thermal_resume_below`, an in-use hold only at a sample after
  `in_use_backoff_ms`. No value makes the Runtime change a setting of the handset, press its
  power key or enter a credential.
- Workflow #437 AG-1 (since 0.12.135): the members of a device group bound to one serial are read
  once per sample, and what a sample or a member's run finds of the device holds or lifts every
  member, each with its own record and availability; another member's application in front is no
  other application ([device-group.md](device-group.md), "Handsets of one Android device").

The section is checked whole at start, in `check-config` and after every instruction; a broken
rule is `config_value_invalid` (`section_check`) for the key it concerns: `fact_ttl_ms` is at
least `sample_interval_ms` and `thermal_resume_below` is below `thermal_hold_at`. Since 0.12.193
`in_use_gate` is not `true` while a device group of several rests on one of its members
(`instance.<id>.idle.rest_device_here`, "The member a device rests on"), whatever the device; the
refusal names that member's key.

## The `startup_discovery` section (Workflow #390 DISC-1)

Coordinator ruling 2 of wave 18 and [v012-register.md](v012-register.md) §1.89: how often a start
tries the instance discovery again while it answers `instance_discovery_unavailable`, as after a
boot where the Runtime starts before the emulator ([provider-startup.md](provider-startup.md),
"Discovery unavailable at start"). The host reads the section once, from the manifest (the
defaults file's values for a host started without one), and hands it to the provider startup,
which runs before any instruction value is restored; so no key is settable, and the file changes
them at the next start.

| Key | Type | Default (`actingd.defaults.json`) | Settable |
|---|---|---|---|
| `startup_discovery.attempts` | integer `1..=100`, the most attempts of one start, the first included (`1` tries once) | `25` | no (read once at assembly) |
| `startup_discovery.retry_interval_ms` | milliseconds `1000..=300000`, the wait after each failed attempt but the last, on the Runtime clock | `10000` | no (read once at assembly) |

The defaults wait 24 times 10 s, about four minutes, which covers a normal cold start of the
emulator (about three minutes) with room to spare; each attempt itself takes at most
MuMuManager's 10 s timeout. A value outside its range refuses a start and `check-config` as
`config_value_invalid` (`out_of_range`, with `range_min` and `range_max`) for its key.

## The `touch` section (Workflow #406)

Workflow #406 T12 (plan Q13; [v012-register.md](v012-register.md) §1.136;
[resource-declarations.md](resource-declarations.md), "Touch sampling"): how a box press's point
is drawn around the box's center and how long the Runtime remembers where its presses landed.
Host-wide. The host reads every key at each step of a run and at each choice of a landing point,
so an instruction may change each while the Runtime runs and takes effect at the next step.
`actingd-config` revision 7 ([component-interfaces.md](component-interfaces.md)) adds the
section; a file that does not name it keeps its revision.

| Key | Type | Default (`actingd.defaults.json`) | Settable |
|---|---|---|---|
| `touch.sampling.sigma_ratio_milli` | integer `1..=1000`, the spread of a centre-hotspot draw in thousandths of the box's width and of its height | `250` (the box's edge lies two spreads from its center) | yes |
| `touch.sampling.max_redraws` | integer `0..=64`, how often a draw outside the box is drawn again before the center is taken | `8` | yes |
| `touch.sampling.candidate_count` | integer `1..=16`, the candidates of a single-region press (`1`: one point, no least-recent choice) | `4` | yes |
| `touch.history.points_per_box` | integer `1..=256`, the most landing pixels one box remembers (the newest) | `16` | yes |
| `touch.history.max_boxes` | integer `1..=65536`, the most boxes one instance remembers (the box unused longest is forgotten) | `1024` | yes |

A value outside its range is `config_value_invalid` (`out_of_range`, with `range_min` and
`range_max`) for its key at start, in `check-config` and in `ConfigureSettings`; a value that is
no integer is `wrong_type`. The rows are those of `config.parameters.touch`. The landing history
itself is memory only and never recorded.

## The `emulator_control` section (#411 A50)

#411 A50 ([v012-register.md](v012-register.md) §1.158; [emulator-control.md](emulator-control.md),
"Restart"): how long a restart waits for its old VM to exit before it launches. A restart (an
operator's `emulator restart`, or the ladder's emulator-restart rung) whose Stop's readiness wait
expired reads the emulator status (as a self-check does) until it reads the old VM stopped, at
most this long; still running at the bound, the restart fails
`emulator_restart_previous_instance_running` and launches nothing. Host-wide. The host reads the
key at every such restart, so an instruction may change it while the Runtime runs.
`actingd-config` revision 8 ([component-interfaces.md](component-interfaces.md)) adds the section;
a file that does not name it keeps its revision.

| Key | Type | Default (`actingd.defaults.json`) | Settable |
|---|---|---|---|
| `emulator_control.restart_exit_wait_ms` | milliseconds `1000..=300000`, the longest wait for the old VM to exit, on the Runtime clock | `60000` | yes |
| `emulator_control.watch_enabled` | boolean: whether the emulator watch polls the emulator status of the discovery-bound instances (emu-watch R2) | `true` | yes |
| `emulator_control.watch_interval_ms` | milliseconds `5000..=3600000`, the time between two polls, on the Runtime clock | `60000` | yes |
| `emulator_control.restart_attempts` | integer `1..=100`, the most starts of one configured instance's stopped emulator by the watch within `restart_window_ms` (emu-watch R3) | `3` | yes |
| `emulator_control.restart_window_ms` | milliseconds `60000..=86400000`, the window `restart_attempts` counts in | `1800000` | yes |
| `emulator_control.start_commit_reserve_bytes` (#503 MEM, since 0.12.102) | integer `0..=1099511627776`, the host's available commit, in bytes, an automatic emulator start requires; `0` checks nothing | `17179869184` | yes |
| `emulator_control.start_spacing_ms` (#503 MEM, since 0.12.102) | milliseconds `0..=600000`, how long after the latest emulator Start of any kind returned an automatic start may go on, on the Runtime clock; `0` spaces nothing (the default was `30000` before 0.12.191) | `120000` | yes |
| `emulator_control.relief_commit_bytes` (#503 MEM-R, since 0.12.105) | integer `0..=1099511627776`, the relief line, in bytes: below the lesser of it and `start_commit_reserve_bytes` for the confirm time the Runtime stops one emulator that runs nothing; `0` turns relief off | `6442450944` | yes |
| `emulator_control.relief_confirm_ms` (#503 MEM-R, since 0.12.105) | milliseconds `0..=600000`, how long the available commit stays below the relief line at every sample before relief acts, on the Runtime clock; `0` acts at the first sample below it | `30000` | yes |
| `emulator_control.start_ramp_ms` (#503 MEM-4, since 0.12.120) | milliseconds `0..=3600000`, how long after an emulator's Start of any kind returned the start gate still counts its share, on the Runtime clock; `0` counts none | `300000` | yes |
| `emulator_control.start_ramp_reserve_bytes` (#503 MEM-4, since 0.12.120) | integer `0..=1099511627776`, the share, in bytes, the start gate adds to `start_commit_reserve_bytes` for each emulator of another instance than the asker's whose Start returned within `start_ramp_ms` and that no Stop has returned stopped since; `0` adds none | `6442450944` | yes |
| `emulator_control.end_unstoppable_instance` (#503 EMU-UNSTOP, since 0.12.128) | boolean: whether a restart whose old emulator still runs at `restart_exit_wait_ms` ends the instance's one own emulator process and waits again (since 0.12.139, EMU-HANG H1, so does an automatic Stop: the idle action's `stop_emulator`), and every Stop reads the instance's processes first; `false` leaves both out | `true` | yes |
| `emulator_control.start_memory_reserve_bytes` (#503 MEM-5, since 0.12.191) | integer `0..=1099511627776`, the host's available physical memory, in bytes, an automatic emulator start waits for, at most `start_memory_wait_ms`; `0` checks nothing | `6442450944` | yes |
| `emulator_control.start_memory_wait_ms` (#503 MEM-5, since 0.12.191) | milliseconds `1000..=3600000`, how long at most an automatic start waits for that memory before it goes on all the same, on the Runtime clock | `600000` | yes |

A value outside its range is `config_value_invalid` (`out_of_range`, with `range_min` and
`range_max`) at start, in `check-config` and in `ConfigureSettings`; a value that is no integer is
`wrong_type` (`watch_enabled`: no boolean). The rows are those of
`config.parameters.emulator_control`. The client's receipt wait of a restart adds the range's
maximum of `restart_exit_wait_ms` twice (1050 s; 745 s before #503 EMU-UNSTOP).

emu-watch (Alice's ruling 35; [emulator-control.md](emulator-control.md), "Emulator watch"): the
watch reads its four keys at every tick, so an instruction changes them while the Runtime runs;
`watch_enabled` false stops the polls (and so the watch's restarts) until it is true again.
EMU-BIND (since 0.12.28): the watch's recognitions of a running emulator whose endpoint is pending
or bound to another port, or bound to the reported port but unprepared (EMU-BIND fix 1, since
0.12.28: the instance holds no `backend.selfcheck.*` fact), stop with the polls too, and
`restart_attempts` within `restart_window_ms` bounds them as well, counted apart from the
restarts (no new key).
`actingd-config` revision 11 ([component-interfaces.md](component-interfaces.md)) adds the four
keys; a file that names none of them keeps its revision.

**The start gate of the automatic emulator starts (#503 MEM, since 0.12.102; `actingd-config`
revision 36; [emulator-control.md](emulator-control.md), "Commit headroom and spacing";
[v012-register.md](v012-register.md) §1.556).** `start_commit_reserve_bytes` and
`start_spacing_ms` hold an automatic emulator start (the daemon start's configured start, the
emulator watch's restart, an idle wake after `stop_emulator`) whose turn has come until the host's
available commit is at or above the reserve and the spacing has passed since the latest emulator
Start of any kind returned. Since 0.12.108 (#503 MEM-3, [v012-register.md](v012-register.md)
§1.573; [emulator-control.md](emulator-control.md), "Rungs") the recovery ladder's
emulator-restart rung asks the same gate through the same function, once before its Start, reading
both keys in effect then: it is also held while an automatic start holds the start turn or another
rung's Start is under way, and from its pass until its Start has returned (or the rung has ended
otherwise) no automatic start and no other rung passes; its Start stamps the spacing where it
returns. A person's, an agent's or the Lab's emulator control and any stop are not held, and can
still coincide with a rung's Start. Both keys are settable and read by the waiting claim at every
tick of its wait (every 500 ms), so an instruction applies at the next tick without a restart; no
per-instance form; no cross-key rule refuses a value. No key is added for the rung. The keys are
`hidden` in the console's tiers (the `advanced` tier holds its eight keys): a person sets them with
the Lab's `config set`, MCP `ac_config_set` or the configuration file. A file that names neither
keeps its revision, and the defaults file's values apply.

**Relief below the start gate (#503 MEM-R, since 0.12.105; `actingd-config` revision 37;
[emulator-control.md](emulator-control.md), "Relief below the start gate";
[v012-register.md](v012-register.md) §1.561).** `relief_commit_bytes` and `relief_confirm_ms`:
when the host's available commit, read at every sample of the performance monitor by the start
gate's own read, has stayed below the line in effect (the lesser of `relief_commit_bytes` and
`start_commit_reserve_bytes`) at every sample for `relief_confirm_ms`, the Runtime stops one
emulator that runs nothing by the idle action's `stop_emulator`, and a second only after another
confirm time still below the line; one whose idle action keeps it always on (`none`, `return_home`,
`close_app`) only once no other is free to stop, and always a further confirm time later (since
0.12.195; no key). Relief needs the gate: with `start_commit_reserve_bytes` `0`
relief is off whatever `relief_commit_bytes` says, and with both set the line in effect is the
lesser of the two, so a line above the reserve acts at the reserve; without the gate an emulator
relief stopped would be started again at once. A relief line closer to the reserve than one
emulator's commit lets the gate's next start push the headroom below the line, so that another
instance's idle emulator is then stopped; the defaults leave about ten gibibytes between them.
Both keys are settable and read at every sample,
so an instruction applies at the next sample without a restart; no per-instance form; no cross-key
rule refuses a value (the lesser of the two is taken). The keys are `hidden` in the console's
tiers, as the gate's: a person sets them with the Lab's `config set`, MCP `ac_config_set` or the
configuration file. A file that names neither keeps its revision, and the defaults file's values
apply.

**The share of the emulators just started (#503 MEM-4, since 0.12.120; `actingd-config` revision
41; [emulator-control.md](emulator-control.md), "Commit headroom and spacing").** An emulator
takes its commit over minutes after its Start returns, so the start gate (an automatic start's and
the ladder's rung's) requires `start_commit_reserve_bytes` plus `start_ramp_reserve_bytes` for
each emulator of another instance than the asker's whose Start of any kind returned within
`start_ramp_ms` and that no Stop has returned stopped since (a failed Stop leaves it counted),
an emulator started again counted once from its latest Start. Either key `0`, or the reserve
`0`, turns the share off. Both keys are settable and read at every ask of the gate; no
per-instance form; no cross-key rule refuses a value; `hidden` in the console's tiers, as the
gate's. A file that names neither keeps its revision, and the defaults file's values apply.

**The physical memory an automatic start waits for (#503 MEM-5, since 0.12.191; `actingd-config`
revision 66; [emulator-control.md](emulator-control.md), "Physical memory").** An automatic emulator
start the commit and the spacing let go on also waits while the host's available physical memory is
below `start_memory_reserve_bytes`, for at most `start_memory_wait_ms` from when the memory first
held it, and then goes on all the same. `start_memory_reserve_bytes` `0` turns the check off and
reads nothing; the wait takes no `0`, so it always ends. The recovery ladder's emulator-restart rung
and a person's, an agent's or the Lab's control are never held for it. Both keys are settable and
read at every tick of the waiting claim; no per-instance form; no cross-key rule refuses a value;
`hidden` in the console's tiers, as the gate's. A file that names neither keeps its revision, and
the defaults file's values apply.

**The end of an instance's own emulator process (#503 EMU-UNSTOP, since 0.12.128; `actingd-config`
revision 43; [emulator-control.md](emulator-control.md), "Restart" and "An instance's own
processes").** `end_unstoppable_instance` true (the default): a restart (an operator's, or the
recovery ladder's emulator-restart rung) whose old emulator still runs at `restart_exit_wait_ms`
ends the instance's one own emulator process, never its virtual machine, and reads the status
again for at most the same bound before it fails; every Stop of any kind first reads the instance's
own processes, ending nothing, and records what it found. EMU-HANG H1 (since 0.12.139; the
coordinator's rulings of 12-06): an automatic Stop (the idle action's `stop_emulator`, relief's
among them) whose readiness wait expired waits and ends the same way, and counts as stopped once
the status reads stopped; with `false` it still waits, ends nothing, and fails with
`instance_process_problem` `unread`. A person's, an agent's or the Lab's single `stop` ends
nothing. `false`: nothing is read, recorded or ended, as before 0.12.128. Settable, read at every
Stop and at every such restart or automatic Stop, so an instruction applies at the next one without
a restart; no per-instance form; a value that is no
boolean is `config_value_invalid` (`wrong_type`); `hidden` in the console's tiers. A file that
does not name it keeps its revision, and the defaults file's value applies.

## The `emulator_host` section (Workflow #511 HOSTDESK-2)

Where the emulator host program belongs, and how a start decision reads where it runs
([emulator-control.md](emulator-control.md), "Where the emulator host runs"). Host-wide, no
per-instance form; console tier `hidden`, but `next_start`, which is `daily` since FGBG-1 (the
console shows it beside the status's `emulator_host`). `actingd-config` revision 38
([component-interfaces.md](component-interfaces.md)) adds the section; a file that does not name
it keeps its revision. Revision 39 (Workflow #511 HOSTDESK-3, since 0.12.115) adds the keys
`placement_spacing_ms` and `placement_wait_ms`; a file that names neither keeps its revision.

| Key | Type | Default (`actingd.defaults.json`) | Settable |
|---|---|---|---|
| `emulator_host.next_start` | `foreground` (the default desktop, the vendor's own way) or `background` (`background_desktop`): the desktop the host program's next start belongs on | `foreground` | yes |
| `emulator_host.background_desktop` | the desktop `background` names: 1 to 64 ASCII letters, digits, `-`, `_` or `.`, never `Default` in any case | `ActingCommandHost` | no (the configuration file changes it at the next start) |
| `emulator_host.duplicate_confirm_ms` | milliseconds `1000..=60000`: how long after a read that finds only a service running twice a second read confirms it, on the Runtime clock | `5000` | yes |
| `emulator_host.placement_spacing_ms` | milliseconds `60000..=86400000`: how long after one placement attempt of the host program the next may be made, on the Runtime clock (Workflow #511 HOSTDESK-3); HOSTDESK-HELD: also how long a held placement's word is told only once; within it a busy process is not waited for and holds no placement | `600000` | yes |
| `emulator_host.placement_wait_ms` | milliseconds `1000..=20000`: the bound of one placement, the replaced host program's exit and the new one showing on the desktop included; its top keeps a placement inside the margin an automatic start's key is renewed by (Workflow #511 HOSTDESK-3); HOSTDESK-HELD: the wait for a busy process that alone holds a placement is inside it too, and ends a third of it after the placement began, so acting keeps the rest | `15000` | yes |

`next_start` moves nothing by itself, and a host program on another desktop holds no start; the
status shows the setting and why the host program's place differs from it. Since Workflow #511
HOSTDESK-3 a start decision that nothing holds places the host program on the setting's desktop
when it may ([emulator-control.md](emulator-control.md), "Where the emulator host runs", "The
placement"), so a changed setting takes effect at the next such decision, and never by switching a
running host program while an emulator runs. The Lab and MCP change it with `config set` /
`ac_config_set`, and since FGBG-1 the console with a `ConfigureSettings` on `ui`; a change moves
nothing at once, and the status's `emulator_host.pending_move` (asked with
`Status.with_pending_move`) shows what a move waits for while the host program runs elsewhere. A value outside its range is `config_value_invalid` (`out_of_range`; `wrong_type`
for a value of another type) at start, in `check-config` and in `ConfigureSettings`.

## The `watchdog` section (#411 A66)

#411 A66 ([runtime-watchdog.md](runtime-watchdog.md), "Start window"; coordinator ruling 10-24):
how long a start may take before the watchdog, or the manual start of the Lab's `restart`, calls it
`start_timeout`. The same window bounds which open watchdog start an
answering owner belongs to, and a waiter for the watchdog's `run.lock` waits it plus 20 s. actingd
parses and checks the section with the rest of the file (its row is that of
`config.parameters.watchdog`) but never uses it. The watchdog and the Lab's rescue module read it from
the configuration file they already read for the state root, at every tick or command, through this
crate (`watchdog::start_window_ms`), never from the configuration in effect, so it is not settable.
`actingd-config` revision 11 ([component-interfaces.md](component-interfaces.md)) adds the section;
a file that does not name it keeps its revision.

| Key | Type | Default (`actingd.defaults.json`) | Settable |
|---|---|---|---|
| `watchdog.start_window_ms` | milliseconds `60000..=3600000`, the longest a start may take | `900000` | no (read from the file by the watchdog and the Lab's rescue module) |

A value outside its range is `config_value_invalid` (`out_of_range`, with `range_min` and
`range_max`) at actingd's start, in `check-config`, and on every watchdog tick or manual start
(the Lab's `restart`, `up`; the tick's `watchdog_misconfigured`); a value that is no integer is `wrong_type`.

## The `execution` section (PERF-B1, Workflow #407 B1)

PERF-B1 ([v012-register.md](v012-register.md) §1.177; [resource-declarations.md](resource-declarations.md),
"Capture cadence"): the keys the contained-task kernel takes from the configuration, so far its
capture cadence (`execution.capture.*`), how often a run captures while a step waits for a page; the
planned `execution.defaults.*` (register §5) would join the section. A package
declares its capture interval for every wait (`control.capture_interval_ms`, 50 ms when it declares
none) and for one step's wait (`expect_after.interval_ms`; a `linear_steps` transition's
`interval_ms`). The run refuses a package that declares an interval above
`capture.max_interval_ms` before its first capture, with the code admission gives a broken
interval (`contained_task_control_invalid`; `contained_task_linear_invalid`,
`reason=transition_interval`, for a transition); admission itself bounds an interval only by the
key's range maximum. While a step waits for a page (the page wait and the confirmation of the
page-graph path, the waits of a `linear_steps` step), each frame unchanged from the wait's frame
before it by the Runtime's frame-change measure (#411 B12, the whole frame) doubles the next pause,
up to `capture.idle_ceiling_ms` or the declared interval, whichever is longer, and the first changed frame
returns it to the declared interval; the pause is still cut at the wait's remaining time and the
task's deadline. Host-wide. The host hands the three keys to the kernel with each step's pacing, so
an instruction may change each while the Runtime runs: the ceiling takes effect at the next run, the
back-off at the next step. A runtime without the configuration (offline simulation, fixtures) uses
the default ceiling and no back-off. `actingd-config` revision 11
([component-interfaces.md](component-interfaces.md)) adds the section; a file that does not name it
keeps its revision.

| Key | Type | Default (`actingd.defaults.json`) | Settable |
|---|---|---|---|
| `execution.capture.max_interval_ms` | milliseconds `5000..=1800000`, the largest capture interval a package may declare (at least the bound every package was held to before PERF-B1; at most the longest wait a step may declare) | `60000` | yes |
| `execution.capture.backoff_enabled` | boolean, whether a step's wait for a page lengthens its pause over unchanged frames | `true` | yes |
| `execution.capture.idle_ceiling_ms` | milliseconds `50..=60000`, the longest pause the back-off reaches unless the declared interval is longer | `5000` | yes |
| `execution.capture.still_limit_ms` (STILL-1, since 0.12.37) | milliseconds, `0` or `30000..=1800000`: how long a wait may see unchanged frames it does not accept before it ends; `0` is off | `0` | yes |
| `execution.smoothed_retry.enabled` (Workflow #392 RM-1, since 0.12.141) | boolean, whether a template of a `ccoeff_normed` package that did not reach its bar on a frame the frame gate resampled is compared once more, both sides smoothed ("A second comparison on a resampled frame" below) | `false` | yes |
| `execution.scan.measured_margin_milli` (SCAN-MEASURED, since 0.12.169) | integer `1000..=5000`, the margin in thousandths by which a select step's scan multiplies the longest projection it has measured to take the need of its later viewports ("A scan's need from what it measured" below) | `1500` | yes |

A value outside its range is `config_value_invalid` (`out_of_range`, with `range_min` and
`range_max`) at start, in `check-config` and in `ConfigureSettings`; a value of another type is
`wrong_type`. The rows are those of `config.parameters.execution`. Each run's effective
intervals stay where they were recorded (`EffectiveTaskTiming.capture_interval`, each operation's
`interval`); a pause the back-off lengthened is the span of its wait boundary
(`page_recognition_wait`, `postcondition_wait`).

**The still limit** (STILL-1, Workflow #407, [v012-register.md](v012-register.md) §1.249;
[resource-declarations.md](resource-declarations.md), "Capture cadence"). It is also per instance,
`instance.<instance id>.execution.capture.still_limit_ms`, in the file the entry's
`execution.capture.still_limit_ms` member, settable, default
`section:execution.capture.still_limit_ms`. `EffectiveConfig::still_limit_ms(instance_id)` returns
the value in effect, the instance's own or else the section's, and the host hands it to the kernel
with each step's pacing, so an instruction takes effect at the next step. The key table holds
`0..=1800000`; a value between `1` and `29999` is refused by the whole-section check as
`config_value_invalid` (`out_of_range`, with `range_min` `30000` and `range_max` `1800000`), at
start, in `check-config` and in `ConfigureSettings`. It holds in wall time, whatever the step's
pacing factor is and whether the back-off is on. `actingd-config` revision 24 adds the section's
member and the entry's; a file that names neither keeps its revision.

**How a step goes on after its input (ACT-1, ACT-2, Workflow #407; register §1.250; `actingd-config`
revision 24; since 0.12.37).** The `execution.action_gap` keys. `mode` `declared`, the default, is
the order before these keys, byte for byte: nothing below happens. `mode` `settled` gives a step the
settled path and its gap ([performance-control.md](performance-control.md), "Step pacing").

| Key | Type | Default (`actingd.defaults.json`) | Settable |
|---|---|---|---|
| `execution.action_gap.mode` | `declared` or `settled` | `declared` | yes |
| `execution.action_gap.kind` | `fixed`, `random` or `performance`, what a `settled` step waits before the frame that decides its input; `performance` waits nothing there | `fixed` | yes |
| `execution.action_gap.fixed_ms` | milliseconds `0..=60000`, the gap of `fixed` | `0` | yes |
| `execution.action_gap.random_min_ms`, `random_max_ms` | milliseconds `0..=60000`, the range of `random`; `random_min_ms` at most `random_max_ms`, each as it is in effect (`section_check`) | `0`, `0` | yes |
| `execution.action_gap.poll_ms` | milliseconds `0..=1000`, the pause between two frames of the settled path | `50` | yes |
| `execution.action_gap.settle_frames` | integer `1..=8`, how many consecutive destination frames the settled path takes; 1 goes on the first | `1` | yes |
| `execution.action_gap.settle_change_max_milli` | integer `0..=1000000`, the largest frame change between two of them; read only from 2 frames | `500` | yes |
| `execution.action_gap.settled_max_stage` | `s0` to `s4`, the highest pacing stage at which a step takes the settled path | `s1` | yes |
| `execution.action_gap.fallback_hold_ms` | milliseconds `0..=86400000`, how long an operation that failed while the path was handed keeps its `post_delay_ms`; 0 holds it for its run only | `3600000` | yes |
| `execution.action_gap.settled_limit_ms` (ACT-4, register §1.254, since 0.12.37) | milliseconds `0..=5000`, the limit of the settled path's reading for a tap that declares no `post_delay_ms` (the bound of a declared one), within its confirmation's timeout; the confirmation then goes on from what the reading spent, adding no wait and starting no new timeout. A limit, never a wait. 0 sends such a tap to its confirmation at once, as before ([resource-declarations.md](resource-declarations.md), "Capture cadence") | `2000` | yes |

Each key is also per instance, `instance.<instance id>.execution.action_gap.<member>`, in the file
the entry's `execution.action_gap` member; its default is `none`: an instance that names it reports a
row and an instruction may set it (clearing that instruction leaves the section's), and every other
instance reads the section's key. `EffectiveConfig::action_gap(instance_id)` returns the keys in
effect; the host reads them at each step, so an instruction takes effect at the next step. The
shipped example configuration writes `kind` `performance`: no gap beyond the pacing curve's term.

**The loading mode (LOAD-3, Workflow #407; register §1.260; `actingd-config` revision 24; since
0.12.37).** How a page-graph run's waits treat the package's loading pages
([resource-declarations.md](resource-declarations.md), "Waits on loading pages"), and from 0.12.38
a `linear_steps` run's (LOAD-4, register §1.262; [linear-steps.md](linear-steps.md), "Loading
pages"); the key itself is unchanged.

| Key | Type | Default (`actingd.defaults.json`) | Settable |
|---|---|---|---|
| `execution.loading.mode` | `off` (no loading page is evaluated; every decision is the one before LOAD-3), `shadow` (evaluated and recorded on every frame of a wait; no decision changes) or `on` (a transition frame pauses the wait within the input's allowance; one after the allowance is spent ends it, named) | `off` | yes |

It is also per instance, `instance.<instance id>.execution.loading.mode`, in the file the entry's
`execution.loading.mode` member; its default is `none`: an instance that names it reports a row and
an instruction may set it (clearing that instruction leaves the section's), and every other instance
reads the section's key. Another word is `config_value_invalid` (`out_of_range`), another type
`wrong_type`, at start, in `check-config` and in `ConfigureSettings`.
`EffectiveConfig::loading_mode(instance_id)` returns the mode in effect, the instance's own or else
the section's; the host hands it to the kernel with each step's pacing, so an instruction takes
effect at the next step. Lab operations always run under `off`. `actingd-config` revision 24 adds the
section's member and the entry's, within the same revision as STILL-1 and ACT-1/ACT-2 (one revision
for the release); a file that names neither keeps its revision.

## The `install` section (Workflow #421 INST-1)

Workflow #421 ([install-cli.md](install-cli.md)): the tunables of the installer (the Lab's
rescue module), the installer of a single-location root (Alice 10-09: 「绝不硬编码」). actingd parses and checks the
section with the rest of the file (its rows are those of `config.parameters.install`) but never
uses it. The installer reads it from the root's configuration file at every command,
through this crate (`install::settings`), never from the configuration in effect, so no key is
settable. `actingd-config` revision 17 ([component-interfaces.md](component-interfaces.md), Runtime
v0.12.18) adds the section; a file that does not name it keeps its revision. Revision 18 (Runtime
v0.12.19, Workflow #421 INST-2) adds the keys marked "revision 18" below and retires
`install.guard.blocked_windows`. The section and each of its objects deny unknown members.

| Key | Type | Default (`actingd.defaults.json`) | Read by |
|---|---|---|---|
| `install.lock_wait_ms` | milliseconds `1000..=600000` | `60000` | the wait for `install\writer.lock` |
| `install.stop.drain_timeout_ms` | milliseconds `1000..=3600000` | `300000` | the hold's drain (INST-2): how long a tool's hold waits at most for the runs in flight on the instances it holds to end on their own (the Runtime adds its `30_000` ms grace), once for the whole pause step: a pause it sends again asks only for what is left of this time (HOLD-WAIT fix round 1); it stops none (HOLD-WAIT), and a run still in flight then makes the hold give up, changing nothing ([scheduling-pause.md](scheduling-pause.md), "Two modes"). Every value of the range is one the Runtime takes (`PauseScheduling.drain_timeout_ms`, since HOLD-WAIT `1_000..=3_600_000`); one place, deploy, rollback, `down`, configuration swap or instance change may wait that long, the held instances paused meanwhile |
| `install.stop.shutdown_wait_ms` | milliseconds `10000..=600000` | `60000` | the close (INST-2) |
| `install.start.ready_timeout_ms` | milliseconds `60000..=3600000` | `900000` | the installer start's readiness (INST-2) |
| `install.start.attempts` | integer `1..=5` | `2` | start attempts after an error terminal outcome (INST-2) |
| `install.hold_after_start` | boolean | `true` | a composite update ends held (INST-2) |
| `install.hot.idle_wait_ms` | milliseconds `0..=3600000` | `600000` | hot placement's idle wait (INST-4) |
| `install.rollback.open_margin_ms` | milliseconds `0..=600000` | `20000` | the rollback gate's open-time part |
| `install.guard.min_available_memory_mb` | integer `0..=1048576` | `2000` (`10000` until 0.12.204) | guard `memory` (INST-2) |
| `install.guard.before_next_start_ms` | milliseconds `0..=86400000` | `900000` | guard `schedule_near`, informational: what is due within it is listed, never refused (INST-2; Alice's decision 75 of 10-27) |
| `install.guard.blocked_windows` | list | `[]` | **retired in revision 18** (since v0.12.19, Alice's decision 75 of 10-27): accepted when it is a list, no effect; every installer command notes it (below) |
| `install.guard.adb_timeout_ms` | milliseconds `1000..=60000` | `15000` | guard `adb` (INST-2) |
| `install.child.check_config_timeout_ms` | milliseconds `10000..=3600000` | `900000` | each `actingd check-config` the installer runs (INST-1b-F fix round 1) |
| `install.child.ledger_read_timeout_ms` | milliseconds `10000..=3600000` | `300000` | each `actingledger` read: S0, each page of the rollback gate's reader part (INST-1b-F fix round 1) |
| `install.child.ledger_verify_timeout_ms` | milliseconds `60000..=86400000` | `1800000` | the `actingd ledger-maintenance verify` of an update or rollback (INST-1b-F fix round 1) |
| `install.mcp_entry.poll_ms` | milliseconds `100..=60000` | `2000` | how often the MCP entry looks at the install (MCP-ENTRY, through the rescue row `mcp plan`) |
| `install.mcp_entry.settle_ms` | milliseconds `0..=600000` | `10000` | how long a change must stay put before the entry asks for a plan (MCP-ENTRY) |
| `install.mcp_entry.verify_timeout_ms` | milliseconds `1000..=600000` | `60000` | a candidate child's verification, the plan and a handle count (MCP-ENTRY) |
| `install.mcp_entry.drain_max_ms` | milliseconds `0..=86400000` | `600000` | how long a switch waits for outstanding handles before its status says so; it keeps waiting (MCP-ENTRY) |
| `install.mcp_entry.refused_retry_max_ms` | milliseconds `1000..=86400000` | `300000` | the cap of the entry's wait before the next plan after consecutive refusals; the wait doubles from `settle_ms` (MCP-ENTRY fix round 1) |
| `install.start.sample_interval_ms` | milliseconds `1000..=600000` | `30000` | how often the installer's start journals a progress sample: the start log's size, the starting Runtime's reads (INST-2, revision 18, since v0.12.19) |
| `install.start.stall_after_ms` | milliseconds `60000..=3600000` | `720000` | the stall rule's detection: a start log that did not grow for this long is the caveat `start_stalled`; nothing is killed (INST-2, revision 18, since v0.12.19) |
| `install.start.stall_read_bytes` | integer `0..=1099511627776` | `53687091200` | the stall rule's detection: a starting Runtime that read more than this before it was ready is the caveat `start_stalled`; nothing is killed (INST-2, revision 18, since v0.12.19) |
| `install.start.memory_wait_ms` | milliseconds `0..=3600000` | `30000` (`120000` until 0.12.204) | how long a start attempt waits for guard `memory` to pass (the pages of a Runtime that just stopped are released over time) before it refuses (INST-2 fix round 1, revision 18, since v0.12.19) |
| `install.stop.busy_wait_ms` | milliseconds `0..=3600000` | `300000` | how long the hold waits for an instance's queued requests to clear when the Runtime refuses its pause, before it pauses it again once (a run in flight is left to the pause's own drain) (INST-2 fix round 1, revision 18, since v0.12.19); it never makes the pause step outlast `install.stop.drain_timeout_ms`: the wait is cut at the end of the step's drain, and the pause sent again asks only for what is left of it (HOLD-WAIT fix round 1) |

A child still running at its `install.child.*` deadline is left running, never killed (the
stall rule), and reported with its `pid` and the key ([install-cli.md](install-cli.md),
"Children and their deadlines").

`install.guard.blocked_windows` is retired in `actingd-config` revision 18 (Runtime v0.12.19,
Alice's decision 75 of 10-27: there is no allowed or blocked deploy time span; the hold records
and hands back the deferred work instead). A file may still name it: a list is accepted and
has no effect, its windows are not judged, and every installer command that reads
the section notes it as `install_caveat_noted` (`install_caveat` `config_key_retired`,
`config_key` the key); a value that is not a list is `config_value_invalid` (`wrong_type`). The
defaults file keeps `[]`, which is not noted. The Mon/Thu restart is no longer data in this key.

A value outside its type or range is `config_value_invalid` (`out_of_range` with `range_min` and
`range_max`, or `wrong_type`) at actingd's start, in `check-config` and for every installer
command that reads the section; an unknown member of the section or of one of its
objects for the installer is `config_value_invalid` (`section_check`) for its key. actingd refuses an unknown member of the section as it refuses any
unknown member of the file (`config_decode_failed`).

## The `idle` section (IDLE-1)

IDLE-1 (Alice's ruling 41 of 10-24: when an instance has no task, close the game inside the
emulator, and the startup package relaunches it when a task is due; her ruling of 10-25:
「没有任务的时候直接关闭模拟器……任务结束或者接下来一段时间比如30分钟内没有任务的时候关闭应用程序」, two options
of one function; Workflow #386 comment 6393646823): what the Runtime does with an instance that
has no task soon, and when it brings the instance back. Each key is also per instance,
`instance.<instance id>.idle.<member>`, in the file the `idle` member of the `instances[]` entry,
default the section's key of the same name (`section:idle.<member>`). Every key is settable: the
Runtime reads them at every idle check, so an instruction takes effect at the next one; an
instance that is idle when its action in effect changes is brought back at once. `actingd-config`
revision 12 ([component-interfaces.md](component-interfaces.md)) adds the section and the entry's
member; a file that names neither keeps its revision.

| Key | Type | Default (`actingd.defaults.json`) | Settable |
|---|---|---|---|
| `idle.action` | one of `none` (nothing ever happens, but for memory relief's last resort, below), `close_app` (the game's application is stopped inside the emulator, which stays on but for the same last resort), `stop_emulator` (the instance's sessions are closed and its emulator is stopped), since 0.12.54 `auto` (IDLE-2: one tier by the gap to the next task, below), and since `actingd-config` 57 `return_home` (Workflow #526 A1: `auto`'s rest alone, below) | `close_app` | yes |
| `idle.min_gap_ms` | milliseconds `60000..=86400000`, the least time to the scheduler's next due task for the instance before the action runs | `1800000` | yes |
| `idle.close_app_wake_lead_ms` | milliseconds `0..=3600000`, how long before the next due task an instance whose application was closed is brought back (the startup package); the default covers a game's cold start (80 to 141 s in production on 10-27; #405 IDLE-1P, it was `60000`) | `300000` | yes |
| `idle.stop_emulator_wake_lead_ms` | milliseconds `0..=3600000`, how long before the next due task an instance whose emulator was stopped is brought back (the emulator's boot and the startup package) | `300000` | yes |
| `idle.return_home_min_gap_ms` | IDLE-2, since 0.12.54: milliseconds `60000..=86400000`, under `auto` (and `return_home`) the least gap to the next task at which the instance rests at home; a starting value to be measured | `600000` | yes |
| `idle.stop_emulator_min_gap_ms` | IDLE-2, since 0.12.54: milliseconds `60000..=86400000`, under `auto` the least gap to the next task at which the instance's emulator is stopped; a starting value to be measured | `7200000` | yes |

A value outside its range is `config_value_invalid` (`out_of_range`, with `range_min` and
`range_max` for the milliseconds) at start, in `check-config` and in `ConfigureSettings`; a value
of another type is `wrong_type`. The whole-section check, the section's and each instance's keys in
effect: each wake lead is shorter than `idle.min_gap_ms` (`section_check` on the lead's key), and
an instance whose action in effect is `stop_emulator` is one whose emulator the Runtime starts
(`instance.<id>.start_emulator` true; `section_check` on `instance.<id>.idle.action`), since its
wake starts the emulator through that configured start. The rows are those of
`config.parameters.idle` and, per instance, `config.parameters.instance.<instance id>`. IDLE-2 (since 0.12.54):
while the action in effect is `auto` (the section's, or an instance's), the whole-section check also
holds `idle.return_home_min_gap_ms` ≤ `idle.min_gap_ms` ≤ `idle.stop_emulator_min_gap_ms`
(`section_check` on `return_home_min_gap_ms` when it is above the gap, on
`stop_emulator_min_gap_ms` when it is below); another action's thresholds are range-checked only.
`auto` needs no `start_emulator`: on an instance without it the tier stops at `close_app` (below),
which is no error. Both thresholds' defaults are starting values, to be measured on an
experimental instance; the wake leads' defaults and `idle.action`'s default (`close_app`) do not
change. `actingd check-config` lists both keys with the others, and `config.parameters.idle` and
`config.parameters.instance.<instance id>` carry their rows. `actingd-config` revision 28
([component-interfaces.md](component-interfaces.md)) adds the value and the two keys: a build
before IDLE-2 refuses a file that names any of them.

`auto` (IDLE-2, since 0.12.54; Alice's words of 11-11: 「根据任务间隔时间自动选择是关闭模拟器还是关闭应用还是回到主页面」;
the coordinator's rulings on Workflow #386, comment 6787682270). When the idle check finds an
instance free on every condition below but the gap (no lease, no queued request, no keyless
work, no pause, player hold, blackout or fence, its emulator running, a plan that counts the end of
its last run, below, with nothing due), it reads the gap `g` to the instance's next work in that
plan (its next
task's wake or its fact-refresh reading, the earlier, as `idle.min_gap_ms` reads it) and takes one
tier, directly, a gap of exactly a threshold taking the tier that starts there:

| Gap `g` | Tier |
|---|---|
| below `idle.return_home_min_gap_ms` | nothing |
| from `idle.return_home_min_gap_ms`, below `idle.min_gap_ms` | a rest at home, once per idle stretch |
| from `idle.min_gap_ms`, below `idle.stop_emulator_min_gap_ms` | `close_app`, exactly as above, with its wake |
| from `idle.stop_emulator_min_gap_ms`, or no next work | `stop_emulator`, exactly as above, with its wake; `close_app` on an instance whose emulator the Runtime does not start (`start_emulator` off) |

An instance without a startup package never closes or stops (one `instance_idle_action_unsupported`
with `idle_action` `auto` and `member` `startup_package`, as for the other actions), but it may
still rest: a rest needs no way back. A rest runs the return-home package the game's standard pack
declares for the instance's server (`bundle.json`'s maintenance entry whose `uses` holds
`return_home`, read as the stuck-recovery ladder and the prerequisite chain read it; no new
declaration in any resource repository; the game and the server are the instance's policy
identity's, as `close_app`'s application is) as a host run of its own on the idle action's
emulator-control claim, its response deadline `idle.return_home_min_gap_ms` (at most a task's
longest), so it ends before the next task is due. It is one `instance_idle_action` (`operation`
`run_idle_action`, `idle_action` `return_home`, `next_occurrence_unix_ms` the next due time; no
`at_unix_ms`, no wake follows). Whatever its end, the instance is rested for this idle stretch: it
owes no wake, has no row in `host.idle_state`, and rests no more until work holds it (a lease, a
queued request, keyless work), which ends the stretch as it ends an idle one; a later plan with a
longer gap takes a higher tier from it as from a free instance. A rest's failure is recorded as any
host run's failure (its task records, and its failure record under the instance and the rest's
causation, category `run_idle_action`), enters no
stuck-recovery ladder, owes no wake, is not tried again in the same stretch, and stops neither the
instance nor the Runtime (#419). A game root that declares no return-home package for the server
(or an instance whose policy identity names none): no rest runs, one
`instance_idle_action_unsupported` (`idle_action` `return_home`, `member` `maintenance`, `operation`
`run_idle_action`) per start and instance, and the higher tiers are unaffected. While a scheduling
pause, a player hold, a blackout or a resource fence holds the instance, no rest runs, as no
action does. `host.idle_state` holds the tier taken (`close_app` or `stop_emulator`), never `auto`;
under `auto` "the action in effect changed", which wakes an idle instance at once, means that the
tier it took is no longer one `auto` allows on it (`stop_emulator` once its emulator start is off,
either tier once its startup package is gone), not that the configured word differs, so a restart
that restores a closed application under `auto` does not wake it at once. A start that cannot read
what the action left treats an `auto` instance as closed after the highest tier it can take. An
instance whose application is closed is not raised to a stopped emulator by a later, longer gap
(this release; its wake only moves earlier), only by memory relief (since 0.12.195,
[emulator-control.md](emulator-control.md), "Relief below the start gate"). What a person sees while an instance rests: in
the Lab's `status`, the instance's key held by the Runtime's claim and the
return-home package's run, as for a startup package's run; then the instance free with its
application open, no closed row and no wake.

`return_home` (Workflow #526 A1, `actingd-config` revision 57,
[component-interfaces.md](component-interfaces.md)): `auto`'s rest alone. On the same conditions
as `auto` (a free instance, its emulator running, a plan that counts its last run, nothing due),
below `idle.return_home_min_gap_ms` nothing happens; from it, however far the next task is and
also with no next task planned, the instance rests at home once per idle stretch, by exactly the
path of `auto`'s rest above: the same declared return-home package, claim, deadline, records
(`idle_action` `return_home`), failure handling and one `instance_idle_action_unsupported` per
start and instance for a game that declares none. It never takes a higher tier: it never closes
the application nor stops the emulator, owes no wake and has no row in `host.idle_state` (memory
relief's last resort, below, stops the emulator under it all the same, and then it has both). A rest
needs no way back, so no startup package or `start_emulator` is asked of it and no
`startup_package` warning is given. Its threshold is range-checked only: `auto`'s order of the
three gaps is not asked. For the evaluator it is as `none`: an instance under it is never asleep
and no sleeper of #484's look ahead ("What wakes an idle instance" below). Since 0.12.180 (the
coordinator's ruling of 12-20; production: a device whose members all name it never rested, the plan's
next wake always a regenerating pool's next step, closer than the threshold) the plan its rest is
decided by is read as a sleeper's: on it, and on every member of its device of several whose plan
that rest reads, a decision a gate without a time holds and one whose wake is only a regenerating
pool's next projection step contribute no wake (as below for an instance whose idle action can
stop its emulator); nothing runs at those times, the application stays open, and the evaluation in
which a task can be dispatched dispatches it. Since 0.12.181 (the coordinator's ruling of 12-20)
that plan is read as a sleeper's in full: a later position that names no time holds a candidate
back there too ("A later position that names no time" below), a decision a cooldown defers wakes
it at the cooldown's end ("What wakes an idle instance" below), and an instance under `auto` with no
startup package, which can only rest, and every member of its device of several, are read so as
well. The ladder's emulator-restart hand-off never stops its emulator (as for `none`); memory
relief does so only as its last resort, since 0.12.195 (the owner's ruling of 12-27; `none` and
`close_app` alike): when the host's commit stays short and no emulator an idle action may stop is
free to stop, an always-on
one that runs nothing is stopped too, and its next due task starts it again
([emulator-control.md](emulator-control.md), "Relief below the start gate"). An instance idle after
another action whose action becomes `return_home` is woken at once
(the switch); a start that cannot read what the action left restores nothing closed for it. On
an emulator's instance it takes effect where the idle check acts at all, one whose emulator the
Runtime reads running. A handset alone on its device (Workflow #526 A2) rests under it on the same
conditions, "it may rest" standing for "its emulator running": it is bound, no device-link or
device-state hold holds it, its stored self-check passes, no fence holds it, and an Android handset
not taken as awake by convention (ACIPB) has its latest screen reading (a sample's, or a start
gate's) awake and at most `device_state.fact_ttl_ms` old by the sampler's clock; an iOS handset
has neither a link nor a screen reading. All of it is read from memory: nothing is sent to the
handset and nothing read from the ledger; a handset whose alias no longer resolves (removed
meanwhile) may not rest, and this is no error. It is read only under `return_home`. A handset that
may not rest at the check that would rest it gives this idle stretch up: no rest, no record, and
none later in the stretch, however soon it could rest again (only work on it starts the next
stretch); so does one found unable to rest again on the rest's key, its key released. The rest's
own run wakes nothing, dismisses no keyguard and holds nothing, whatever
`device_state.screen_asleep` and `device_state.keyguard_insecure` say: its start gate's screen
check sends nothing, so a screen it finds dark ends the run `device_asleep` and one on a keyguard
`device_locked`; its check before an input reads only the latest reading, as under `wait`, and one
not awake ends the run `device_asleep` before the input; none of these enters a hold, and the
stretch counts as rested, the run's failure recorded as any rest's. `close_app` and `auto` take no
idle step on a handset (`close_app` is the default; `stop_emulator` cannot be configured on one),
only the one `instance_idle_action_unsupported` each gives, as on any instance, when the handset
has no startup package to bring it back; `return_home` gives none. A member of a device group of
several (Workflow #526 A3a, `actingd-config` revision 58) may name it as it names `none`, every
other value staying refused there (`section_check`, [device-group.md](device-group.md)). Such a
device rests by one member: the one the Runtime holds in front of it (its switch's or its own
launch's, in memory only), by its own action, so under `none` nothing rests and no other member
rests in its place. The plans of every member of the device are read together: any member's task
or reading due or closer than `idle.return_home_min_gap_ms`, or a plan that does not count a
member's last run, keeps the device from resting, and the rest's `next_occurrence_unix_ms` is the
device's earliest next due time. While none is known in front (after a start, or a failed switch,
until the next switch) nothing rests: nothing is read from the device and nothing recorded. A
fence or a player hold of any member keeps the device from resting; the member in front's own
pause or blackout holds it as on any instance, another member's pause does not, and a person's
wait of any member holds every member as before. The plan of another member a scheduling pause
holds is left out of the device's, with its lack of one and a run it does not count: its tasks stay
due behind the pause, and they wait for the pause, not for the device (a blackout is no such
pause; its plan wakes at the blackout's end). Nor, since 0.12.188 (the coordinator's ruling of
12-26), is the plan of another member read on which the latest evaluation could dispatch nothing:
none of its tasks nor its fact-refresh reading was selected, and one of them was held by a reason
that holds the whole instance, `instance_unavailable`, its entry block `instance_entry_blocked`
(with no store update task due, which passes that block) or `activity_profile_missing`. Those name
no time that ends them, so the member's tasks triggered by a condition alone and its reading stayed
due and kept the device from resting for as long as they lasted. A reason of one task
(`capability_missing`, `instance_override_disabled`), or one that another run's end lifts within
minutes (`device_group_waiting`, `policy_concurrent_runs_deferred`), leaves the plan read as before,
and so does an evaluation that does not count the member's last run. The member in front's own plan
is read whatever holds it: unavailable or blocked itself with a task due, it does not rest. The
member in front of a handset device may rest as a handset alone may (above). On the rest's key all
of it is read again, the plans of the same members by the same reading included (the rest is given
up there when such a member is held no more and work of it is due); while the rest holds the
device's key every other member's work waits in the
device's queue (`device_group_waiting` `held`), as behind any claim of the device, and goes after
it.

A rest withheld (Workflow #526 rest withheld, since 0.12.181; the coordinator's ruling of 12-20;
production: a device set to `return_home` never rested, and nothing said why). Under an idle action
that rests the instance (`return_home`, or `auto` on an instance with no startup package, which
can only rest), an idle stretch begins at the first idle check that finds the instance free (no
lease, no queued request, no keyless work); work on it ends the stretch, and so does a rest or an
action decided (a rest given up on its key opens it again). Once the instance has been free for
`idle.return_home_min_gap_ms` in effect and a check decides no rest, one
`instance_idle_rest_withheld` warning (`operation` `check_idle_instances`; a `device_state_observed`
record under the instance and the same report line) names what held it, `idle_hold`; another comes
in the same stretch only when the word changes. Two cases say nothing (Workflow #526 rest quiet,
since 0.12.189; the coordinator's ruling of 12-26), and neither rests anything. A device of several
whose front the Runtime left down has nothing to rest: a switch that failed after its stops, the
ladder's application restart that failed, the stop at a maintenance page, or another stop that
succeeded ([device-group.md](device-group.md), "The member in front"), until a switch or a start
puts a member in front again, or until a switch read what is in front and was then refused, or a
scheduling pause ends, after either of which what is in front is not known. And a task or a reading
due while the latest evaluation selected work of the instance or of its device, whose dispatch takes
it next, gives no `task_due` or `reading_due` before the instance has stayed free so for
`idle.return_home_min_gap_ms`. A selection never dispatched does, and so does one its admission
refuses each time: between a refusal and the next evaluation the word is `run_uncounted`, and the
time since the first selection runs on; only a plan that counts every run with nothing selected, or
the end of the stretch, starts it anew. Once the stretch has said `task_due` or `reading_due`, and
for as long as that time runs, `run_uncounted` and `plan_outdated` give no record: they say no more
than that the work due is not dispatched, and would come in turn with its word at every evaluation.
A plan that counts every run with nothing selected and nothing due, or the end of the stretch, ends
that: they are recorded as before, and so is the due word when it lasts for the threshold again. A
task or a reading due with nothing selected gives its word at once. The record carries
`idle_action`, `at_unix_ms` (when the stretch began), `next_occurrence_unix_ms` (the plan's next task
or reading), `idle_hold_alias` (the member of a device of several the word is about), for `task_due`
`task_id`, and since 0.12.188, for `task_due` and `reading_due`, `gate_code` (the code that task or
reading waits with, the last reason of its decision in the latest evaluation; none when it was
selected); nothing of an account. A
device of several is recorded once: under its member in front when that member names
`return_home`, otherwise under its first member in id order that does. The words, one for each way
the check decides no rest, in the order it reads them: `paused` (a scheduling pause of the instance,
the global pause, or its resume's reconnect still waiting), `player_held` (a player holds the
instance or a member of its device), `person_wait` (a person's wait), `fenced` (a resource fence of
the instance or of a member), `blackout`, `emulator_off` (its emulator not running as the Runtime
reads it), `front_unknown` (what is in front is not known, as after a start), `other_in_front`
(the member in front names an action that rests nothing), `no_plan`, `run_uncounted` (the plan does
not count a run the policy dispatched), `plan_outdated` (the plan was evaluated before the last
check that found the instance in use), `task_due`, `reading_due`, `next_work_close` (the next task
or reading closer than the threshold), `device_cannot_rest` (a handset under `auto`),
`handset_unready` (a handset that may not rest gave the stretch up), `failed_stop_hold` (the hold of
a failed idle stop) and `abandoned_on_key` (a rest decided, given up on its key and decided again).
The record changes nothing of whether or when the instance rests. No key is added. Since 0.12.193
(Workflow #526 rest here, "The member a device rests on" below) the same code with `operation`
`run_idle_action` is another case: a device that was to move to the member it is told to rest on was
left as it was, for `outside_in_front` (an application of none of its members, or its home screen;
this word comes only here), `other_in_front` (that member itself too, when somebody opened it),
`front_unknown` or `handset_unready`.

When (the Runtime host, `host/idle.rs`): at every policy cycle, right after its evaluation and
before actingd admits its dispatches, and between cycles every second of the lease sweep, the idle
check takes each registered physical instance the configuration names. The action runs once when
the instance has no lease, no queued request and no keyless work holding its admission guard, no
scheduling pause holds it (nor a resource fence), its emulator runs (a handset alone on its device
under `return_home`: it may rest, above; a member of a device group of several: it is the member
in front, above), it can be brought back (a startup package, and for
`stop_emulator` its configured emulator start), and the latest policy
evaluation, one that counts the end of the instance's last run, has no due task for it and no next
wake closer than `idle.min_gap_ms` (the not-run explanation's due candidates and next wake of the
instance, the evaluator's own; no other estimate). It does not stop an emulator, or (#486
ASLEEP-2, since 0.12.78) close an application, that an idle wake started while no scheduled run
admitted on the instance since answers that wake, and (#486 ASLEEP-3, since 0.12.79) only for
that wake's hold ("What wakes an idle instance" below). An
evaluation counts the end of the instance's
last run (IDLE-3, #447, since 0.12.57, [v012-register.md](v012-register.md) §1.332) when it
counted the end of every run the policy dispatched on the instance: at the time it read its inputs
the policy held no dispatch of the instance that was still open (from its intent to the record of
its completion, which the settlement appends with the record of its execution and which the next
task of a chain reads), and none has been opened since; and, for work the policy does not dispatch
(manual, direct, Lab, ladder and host runs), when it was evaluated after the last idle check that
found the instance in use. This holds for every idle step, a rest under `auto` too, whichever check
reads the plan, the cycle's or the lease sweep's; a wake is unchanged. It runs on an
emulator-control claim of the instance's key, where the instance is checked once more: a scheduling
pause, a blackout or a fence, a request queued meanwhile, or (IDLE-3) a latest policy evaluation,
read again, that does not count the end of the instance's last run or that shows work due or closer
than the gap the step is taken from (`close_app`'s `idle.min_gap_ms`; under `auto`
`stop_emulator`'s `idle.stop_emulator_min_gap_ms` and a rest's `idle.return_home_min_gap_ms`) leaves
the instance alone: nothing is sent and nothing is recorded, and a later check decides again.
`close_app` stops the application `<standard_packs.root>/<game>/applications.json`
declares for the instance's server (`servers.<server>.application_id`; since 0.12.116, Workflow
#479 APP-SYS, the row of the instance's device system in the server's `system_application_ids`
when it writes one, [resource-declarations.md](resource-declarations.md), "The applications
table"), which must be the instance's assigned application, through the application lifecycle
path; `stop_emulator` is the
emulator-control Stop on the claim's key (the fence on the key, the retained session's close, the
provider's Stop, never MuMuManager `api`). The wake comes at the next due time minus the action's
wake lead, or at once when a later evaluation shows a due task: after `close_app` the startup
package is queued, after `stop_emulator` the configured emulator start, which hands the key to the
startup package. While an instance's emulator is held stopped the emulator watch does not start
it. PAUSE-AUTO (since 0.12.34, Alice's ruling 117 A): while the instance's own scheduling pause
holds it, in any stage, a wake after `stop_emulator` is not queued: the instance stays closed owing
its wake, one `emulator_autostart_skipped` (`skip_reason` `instance_paused`, `idle_action`
`stop_emulator`) per pause revision says so, and a wake's configured start that meets the pause on
its key starts nothing and leaves the wake owed again; the first idle check after the resume
queues it ([emulator-control.md](emulator-control.md), "Pauses (PAUSE-AUTO)"). A wake after
`close_app` queues its startup package behind the pause as before. Since 0.12.201 a wake after
`stop_emulator` of an application that is on a phone by then ([runtime-interface.md](runtime-interface.md),
"An emulator and a phone"), whether it was moved while the Runtime ran or over a restart, is a wake after
`close_app`: due at once, since the phone's action is another one, it queues the startup package alone, behind
a pause too, and starts no emulator and stops none. #480 PG-1 (since 0.12.72): the
global pause holds such a wake the same way (`skip_reason` `global_paused`), and the first idle
check after the global resume queues it ([emulator-control.md](emulator-control.md), "Pauses
(PG-1)").

What wakes an idle instance (IDLE-WG, since 0.12.27; production v0.12.26 on 10-29 02:43: an
instance resume's reconnect claim held an idle instance, its candidates waited
`dispatch_instance_held` with no wake, and the plan woke the closed game for tasks its closed
activity window then refused, one startup package spent for nothing): a due task is one that could
be dispatched now, a selected decision or an eligible one with no wake of its own later than the
evaluation, on an instance no blackout covers ([scheduling-blackout.md](scheduling-blackout.md))
and whose activity window is open at the evaluation. So the wake comes at once for a task really
due, for a switched action, for a wake whose time has come (also one that fell due while a pause,
an install hold or a claim held the instance, whose claims then wait behind the holder), and for
the start's owed wake (an instance restored woken, or with no usable record; since 0.12.79 only as
a sleeping instance's wake comes, with the start's first plan, "At a start" below). It does not come for
a task a time-bound gate holds back: a blackout that covers the instance, or its closed activity
window (`policy_activity_window_closed`), also when its decision names a hold that comes before
those gates in the order of the deferrals (a scheduling pause, `dispatch_instance_held` for a claim
on the instance's key such as a resume's reconnect). Such a task moves the wake only to the time
the gates let it through, the blackout's end and then the next opening of the activity window,
minus the action's wake lead, and an earlier wake in effect stays. The evaluation's decisions and
the not-run explanation are unchanged; only the plan the idle check reads counts the gates.

The same holds for every gate a hold of the instance hides (#484 IDLE-W2, since 0.12.75,
[v012-register.md](v012-register.md) §1.488; production 0.12.74 on 11-19 from 08:00 to 08:12: an
application the action had closed, its next work ten hours away, was started cold again half a
second later, seven times in twelve minutes, because the evaluation that fell inside the close's
own claim, a Lab run or a start's preparation deferred the only candidate `dispatch_instance_held`
with no wake while its budget was spent). A candidate that a hold of its instance defers (positions
1 and 2 of [scheduling-blackout.md](scheduling-blackout.md), "Order of the deferrals": a control
gate such as a pause, a claim on its key, a cooldown, a wait for another member of its device) is
counted, for the idle plan only, as positions 3 to 8 of that order would answer it once the hold is
gone: a suspended package, a blackout, a client update, a closed pack schedule, an owed rerun's
pacing, the quiet before a blackout or the day boundary, a remedy round, a spent budget, a backoff,
the activity interval, a closed activity window or a task pause make it not due, and its wake is
that position's own release (none when it names none) less the action's wake lead (with a
time-bound gate as well, the later of the two). A hold with a time of its own, a cooldown, lets
the candidate through no earlier than its end: its wake is the later of the cooldown's end and
that position's release, none when either names none (fix round 1). Only a candidate no later
position holds back is due, and it still wakes the instance at once, under the hold too (the case
above, unchanged) while the instance is available: a held key, an occupancy, a cooldown, a pause
that stands on an available instance. The exception (fix round 3, the coordinator's ruling): on an
instance a hold holds and whose availability is withdrawn, no task wakes it until the hold ends
(below; a wake whose time has come, a switched action and the start's owed wake still come, as
above). Each position is read as the evaluation reads it, read only: no lift check runs
(a suspended package and a paused task count as standing until the evaluation without the hold
checks them), nothing is copied, drawn (the random delay of position 9 is not read) or noted for a
clock slot. A position that cannot answer there leaves the candidate counted as before, due, and
its failure is not hidden: one that stops the Runtime ends the evaluation, as it ends the
evaluation that reads that position itself; any other is written to the daemon's log as a skipped
background step is (the reporter's `step_skipped`: the failure's code and operation), and the
evaluation goes on. Nothing a dispatch decides changes: the order, each deferral's code and wake,
the not-run explanation, the clock-slot records and the budgets are the evaluation's as before.
What a person watching an instance sees: an application closed as idle stays closed until work can
really be dispatched (or its planned wake), whatever claims, Lab runs or pauses come in between,
except behind a later position that names no time of its own (a suspended package, a paused
task): once the hold ends, the evaluation without it defers such a candidate with no wake, and the
plan counts it due and wakes the instance, as before this rule (#486 ASLEEP-3, since 0.12.79: not
on an asleep instance, "A later position that names no time" below). A client's run on it meets the
closed application as before (whether it should wake it first is not this rule's). So after a
restart and after a resume, too: the first evaluation after a start reads a restored pause and a
claim on the key as any hold, and an application closed as idle stays closed until its planned
wake, with the same exception. That includes a candidate the evaluation blocks before the order
of the deferrals because its instance is unavailable (`instance_unavailable`, fix round 2), which
reaches no position of that order: on an instance the action closed, while a hold of positions 1
or 2 holds it too, such a candidate counts for the idle plan as held back by a later position that
names no time: not due, and its trigger's next time is no wake. That is the exception above, the
rule since fix round 3 (the coordinator's ruling): a hold under which the Runtime let go of the
instance means hands off, the Runtime starts no application there, and nothing could be dispatched
before the hold ends anyway. The holds that leave an instance unavailable themselves: every
instance pause a start restores or holds itself (each is `released`; the start withholds the
availability of every instance it prepares until its self-check passes, and prepares none such a
pause holds), until the resume's reconnect and its self-check prove it again (a resume that holds
the instance again with `instance.added` reconnects nothing); and a resource fence, until the
passing preparation that lifts it. A pause made on a running Runtime does not, in either mode and
at no stage, `released` included: its hand-back keeps the device session or closes it and leaves
the availability as it was (but for a close left unconfirmed, whose fence withholds it), so the
instance stays available under it and the case above applies; nor does the global pause, under
which a start prepares as before. The wake comes with the hold's end: once no hold of positions 1
or 2 stands, the evaluation reads the candidate as before fix round 2, whether or not the instance
is available; after a resume whose reconnect and self-check pass, the first evaluation wakes the
instance at once for a task really due, one cold start later than before fix round 2. What this
slice leaves: an instance the action closed that is unavailable and under no hold (its emulator
stopped by the idle action itself, a reconnect that failed, a hold that ended before the
availability came back) is still woken for a task that cannot be dispatched, at its trigger's next
time or at once as before this slice, a spent budget included: the look ahead never reads a
candidate the placement blocks. That is an issue of its own.

An instance whose emulator its idle action stopped is asleep, not unavailable (#486 ASLEEP-1,
since 0.12.77, [v012-register.md](v012-register.md) §1.497; the first case above). While its idle
action stops or holds its emulator stopped and nothing but that stop withdrew its availability
(its configured seed available; no fence, no device link, device state or device system
withdrawal; no failed self-check or preparation step of its own), the evaluation judges it as if
it were available and selects nothing on it ([scheduling/README.md](scheduling/README.md), "An
asleep instance"): every candidate carries the decision of the gate that holds it, and the one the
round would select there waits with `instance_asleep_wake_due` and, since 0.12.83 (#486 ASLEEP-5),
no wake of its own (before, the evaluation's time). The plan counts that one due and names it, so the wake comes at once for a task that would be
dispatched (the emulator's start, then the startup package), and counts every other decision as on
an available instance: a spent budget, a backoff or the activity interval wakes the instance at its
release less the lead, and a candidate whose trigger has not come at its trigger's time less the
lead. The case of an instance whose reconnect or self-check failed after `close_app` is AVAIL-1's
([scheduling/README.md](scheduling/README.md), "An unavailable instance is probed again"). A pause
holds an asleep instance's wake as any `stop_emulator` wake (PAUSE-AUTO above).

An instance whose application its idle action closed is asleep too (#486 ASLEEP-2, since 0.12.78,
[v012-register.md](v012-register.md) §1.506; production v0.12.76 on 11-21: eleven rounds of close
and wake in sixteen minutes, each wake four seconds after the close, for a judged task the real
evaluation deferred by a gate without a time). While its idle action closes or holds its
application closed (`close_app`, or `auto`'s `close_app` tier: asked for and not ended, its claim
holding the key while the close runs, and done, its wake not come), its startup package configured,
and nothing withdrew its availability (no fence; no failed self-check or preparation step of its
own), the evaluation judges it as it is, an available instance, and selects nothing on it: the one
candidate the round would select there waits with `instance_asleep_wake_due` (since 0.12.83 with
no wake of its own, #486 ASLEEP-5), and the plan wakes the instance for it alone, by its startup package. No
candidate of such an instance is due through #484's look ahead (above): while a hold of positions 1
or 2 holds it (the idle action's own claim while the close runs, a person's pause, a Lab run's
claim), a candidate no later position of the order holds back, or one whose later positions cannot
answer, counts as held back by a later position that names no time (not due, no wake of its own),
since the look ahead reads no benefit gate, no pool line and no no-progress guard; once the hold
ends the evaluation judges it, and only the task it would select wakes the instance. A closed
instance whose availability is withdrawn, whatever withdrew it, is not asleep, as before.

A decision a gate without a time holds wakes no instance whose emulator the idle action can stop
(#486 ASLEEP-1 fix round 1, the coordinator's ruling 2 of the round). On an instance whose idle
action in effect is `stop_emulator`, or `auto` with `stop_emulator` within its reach (its startup
package and its configured emulator start in effect), a decision the benefit gate holds (its benefit
unknown or not positive), the no-progress guard holds or a pool's lines hold contributes no wake to
the idle plan, whatever next time its trigger names: that time would start a stopped emulator when
nothing can be dispatched. This holds for the plan the action itself is decided by, since a wake
only ever moves earlier, so the wake fixed at the stop is already without them. Nothing is lost but
the lead: every evaluation judges an asleep instance as available, so the evaluation in which such
a task can be dispatched finds it due and wakes the instance. A decision a time-bound gate holds
keeps contributing that gate's release, and one whose trigger has not come its trigger's time.
#486 ASLEEP-2 (ruling 2): the same holds on an instance whose idle action in effect can close its
application, `close_app` and `auto` at any tier, with its startup package in effect, whose closed
application the trigger's time would start for nothing. Since 0.12.180 the same holds for the plan
a `return_home` rest is decided by (the `idle` section above), and since 0.12.181 for that of `auto`
with no startup package, which can only rest; and since 0.12.195 for that of an instance whose idle
action is `none` and whose emulator memory relief may stop as its last resort (a startup package and
`start_emulator` on), in all this section says of such a plan: nothing but relief reads it. On every
other instance whose idle action is `none` (and no
member of a device of several whose member in front rests), or one it cannot take (`close_app` or
`stop_emulator` with no startup package), the plan is as before.

A regenerating pool's next step wakes no such instance either (#486 ASLEEP-2, ruling 7; production
v0.12.77 on 11-22: instances set to `stop_emulator`, and before them to `close_app`, never idled,
because each plan held a wake less than five minutes ahead, the wake of a candidate blocked
`trigger_false` whose trigger reads a pool that gains one unit every five minutes). A
`resource_projection` trigger, and the benefit of a judged candidate that consumes a regenerating
pool, name the pool's next projection step as their wake: that is when the evaluation reads the
pool again, no time a task is due. On an instance whose idle action in effect can stop its emulator
or close its application, a decision whose wake is such a step (one of the next projection steps
of the regenerating pools the evaluation read, `actingcommand_policy::pool_projection_steps`),
whatever its code, contributes no wake to the idle plan. The evaluation goes on at those steps as
before; the one in which the candidate would be selected wakes the asleep instance for it
(`instance_asleep_wake_due`), one wake lead later than a wake at the crossing would have (the
evaluator names no time at which a projection crosses a threshold). A wake a time names stays: a
clock or timeline time of the trigger, a cooldown's end, a budget's release, an activity window's
opening, a deadline, a reading's expiry. Since 0.12.180 such a step wakes nothing in the plan a
`return_home` rest is decided by either (the `idle` section above). An instance whose idle action
is `none` (but for relief's last resort, above), and the plan the evaluation's own rows show, are as
before. Since 0.12.181 (the
coordinator's ruling of 12-20) a cooldown's end stays also where the evaluator's wake hides it: a
decision a cooldown defers names, beside its own wake (the earlier of the cooldown's end and its
trigger's next time, unchanged for the policy driver and the not-run explanation), the cooldown's
end itself, never serialized, and on these instances and in the plan a rest is decided by that end
is the decision's wake, whichever pool's step it equals. Before, a trigger on a pool held above its
line took the pool's next step as that wake and the plan dropped it, so the instance was put to
sleep and woken again minutes later at the cooldown's end; a short clock in a long cooldown kept it
from its action.

A consumer below its pool's trigger line wakes an asleep instance only when the pool reaches the
line (#503 WAKE, since 0.12.101, [v012-register.md](v012-register.md) §1.549; the owner's direction
of 11-28: an asleep instance waits until the pool has reached its trigger line and is then woken to
spend it; an awake one counts goals and spends as before). Before 0.12.101 a judged consumer of a
regenerating pool below its trigger line, with no capped episode under way, became the task an
asleep instance is woken for as soon as one run fit above the hard line: the instance was started
for one run and stopped again each time one run's cost had regenerated. Now the evaluation defers
such a consumer on an asleep instance with `instance_asleep_below_trigger_line` until its release,
the earlier of the time the pool's projection reaches the trigger line and the end of the task's
chance less its expected duration ([scheduling/README.md](scheduling/README.md), "An asleep
instance", "Below a pool's trigger line"). The idle plan does not count that decision due, and its
release is its wake on every instance, also on one whose idle action can put it to sleep when the
release is a regenerating pool's next projection step: the instance is woken at the release less
the wake lead (`planned_time_reached`), and awake, the consumer is judged and dispatched as on any
awake instance. A blackout covering the instance or its closed activity window holds that wake
until it lets the instance through, and one that names no such time leaves none (fix round 2). Another task of the instance that is due still wakes it at once, as before.

Three more answers wake nothing (#503 WAKE, ruling 3). A decision whose last reason is
`fact_refresh_unbound` (a realistic key no reader can read), `selection_input_unknown` (a selection
input no reading supplies) or `resource_reserve_insufficient` carrying `amount_after` (a known
amount below the reserve) counts as held by a gate without a time, as the benefit gate's holds do:
it is never due, and on an instance whose idle action can put it to sleep it names no wake. Only a
change of the facts, the catalog or the configuration lets such a candidate through, and each such
change wakes the policy driver. Before 0.12.101 each counted due: an awake instance whose only
candidates were of these kinds never took its idle action, and an asleep one was woken for nothing,
again at growing intervals (#486 ASLEEP-3's hold). The list is closed; due as before: a reserve hold
without `amount_after` (its amount unknown: a reading may be what is missing), the shared run limits'
waits (`heavy_scene_budget_deferred`, `policy_concurrent_runs_deferred`), `instance_already_selected`,
`device_group_waiting` and `policy_chain_handover_waiting` (each ends with another run within
minutes), and the fact refresh's waits for a reading (IDLE-1: a task waiting for a reading wakes the
instance for it). #455 RR3e fix round 1 (since 0.12.104; register §1.560): but a producer held as
not positive (`policy_benefit_nonpositive` among its reasons) that waits for a reading of a pool a
run left unread wakes nothing: its decision counts as one that ends in `policy_benefit_nonpositive`,
and on an instance the idle action closed neither its fact refresh nor the reading of a list it
waits on is given until the instance is awake for another reason.

A Runtime start keeps an asleep instance asleep (#486 ASLEEP-1 fix round 1, ruling 5). The start
restores the instance stopped with its wake (IDLE-1P above), withdraws its availability as for every
device self-checked instance (`backend_selfcheck:unchecked`), and does not prepare it: its emulator
is stopped, so the start's preparation could only fail and take the instance into the unavailable
instances the probes take up, which are not asleep. So after the start it is asleep with its wake,
judged as available, never selected, and woken for the task that would be selected, as before the
start; its wake's configured start prepares it.

What is known and not changed here (#486 ASLEEP-1 fix round 1, ruling 3): a task whose trigger has
not come when the plan sets the wake, and whose budget will still be spent at that time, wakes an
asleep instance at its trigger's time for nothing (the plan reads the later positions as of the
evaluation, not as of the trigger's time); the rule below then keeps the emulator running until a
scheduled run is admitted on the instance (since 0.12.79 for the wake's hold at most, #486
ASLEEP-3), and `instance_idle_stop_withheld` says so. A later slice
lets the plan read the later positions as of the trigger's time.

A wake that started the emulator must be answered (#486 ASLEEP-1, ruling 6; the bound on what the
rule above does not foresee). After an idle wake whose configured start started the instance's
emulator (the autostart claim drove its Start; one that found the emulator running started
nothing), the idle check does not stop that emulator again until a scheduled task's run has been
admitted on the instance since the wake (its admission counts, whatever follows: a run admitted and
then refused or failed answers the wake; since 0.12.79 the admission of the instance's fact
refresh reading does not, #486 ASLEEP-3 fix round 2, ruling 2): under `auto` the tier stops at `close_app` (a rest and `close_app` as before), under
`stop_emulator` nothing is taken. The first check that would otherwise have
stopped it records one `instance_idle_stop_withheld` warning for that wake (`operation`
`check_idle_instances`; `alias`, `idle_action` `stop_emulator`, `idle_wake_cause`, `task_id` with
`task_due`, `at_unix_ms` when the wake was queued, and since 0.12.79 `next_eligible_unix_ms` when
its hold ends; a `device_state_observed` record under the instance and the same report line). The
status has no idle row, so nothing else says it. The memory is the idle planner's and in memory
only: a scheduled task's run admitted on the instance after the wake, a Runtime start and another
`idle` configuration of the instance end it (a catalog's activation did too until 0.12.79, #486
ASLEEP-3 fix round 2, ruling 1), and (#486 ASLEEP-3) its hold's end lets the action be taken again
("The withheld action expires by itself" below). No key is added.

A wake that started the application must be answered too (#486 ASLEEP-2, ruling 3). After an idle
wake after `close_app` whose startup package ran to its end (a package that failed, or never got
the key, started nothing and binds nothing), the idle check does not close that application again
until a scheduled run has been admitted on the instance since the wake (the same admission as
above): under `auto` the tier stops at the rest at home (taken once per idle stretch, as always),
under `close_app` nothing is taken. The first check that would otherwise have closed it records
the one `instance_idle_stop_withheld` of that wake, as above, with `idle_action` `close_app`. The
same things end it. A wake after `stop_emulator` is bound by its configured start alone, as
above: the startup package it hands the key to binds nothing more.

A Runtime start keeps an instance its idle action holds closed asleep (#486 ASLEEP-2, ruling 4).
`host.idle_state` already keeps it (its row `close_app` with its wake), and the start restores it
closed with that wake (IDLE-1P above). Unlike a stopped emulator it is prepared as every instance
is, before the start's first evaluation: its emulator runs, so its self-check passes and its
availability comes back, and from that evaluation on it is asleep with its wake. One whose
restored pause the start leaves unprepared stays unavailable, and so not asleep, until the resume's
reconnect proves it again; under that pause its candidates count as held back with no time (#484
fix round 2 above). Nothing is added for the start, and the memory of ruling 3 is not kept across
it.

The withheld action expires by itself (#486 ASLEEP-3, since 0.12.79,
[v012-register.md](v012-register.md) §1.512, the coordinator's ruling 1; production v0.12.78 on
11-22: a wake for a task its pack's closed schedule held back started an emulator, and with no
scheduled run admitted the stop stayed withheld with no end). The two rules above withhold the
action for a hold, counted from the first check that withholds it: the larger of twice the wake
lead in effect of the action the wake brought the instance back from
(`idle.stop_emulator_wake_lead_ms` or `idle.close_app_wake_lead_ms`) and 10 minutes, doubled for
each consecutive unanswered wake of the instance before it (a wake that started what it woke,
none answered since), at most two hours (fix round 1, ruling 2: a floor and a cap that no setting
moves, a lead of 0 included): with a lead of 5 minutes or less 10, 20, 40, 80, then 120 minutes.
Once the hold has passed (strictly
after its end), the check takes the action as if no wake had been, recorded as every action
(`instance_idle_action`). The one `instance_idle_stop_withheld` of the wake names the hold's end
(`next_eligible_unix_ms`). What answers the wake (the admission of a scheduled task's run on the
instance, another `idle` configuration) ends the streak, so the next wake's hold is the first
again; a Runtime start forgets the streak with the rest of that memory. Fix round 2 (rulings 1
and 2): a catalog's activation answers nothing and clears neither the hold nor the streak (the
resource side's placements activate a catalog several times an hour), and neither does the
admission of the instance's fact refresh reading (the reading an awake instance refreshes after a
wake whose task was not dispatched). Since 0.12.195 memory relief is held back by the same length
counted from the wake itself, and says so apart
([emulator-control.md](emulator-control.md), "Relief below the start gate"). No key is added. So a loop of closing and waking, whatever a
plan gets wrong and however often catalogs are activated and readings run, waits at least one
hold each round, whatever the lead: four stops and four wakes in its first two hours, then one
every two hours. Only a scheduled task's run admitted on the instance starts the doubling over.

A later position that names no time makes no task due for the idle plan (#486 ASLEEP-3, ruling 3
and its fix round 1; the production case above). On an instance whose idle action can put it to
sleep, awake or asleep, and under no hold of positions 1 or 2, a candidate that a later position
of the order of the deferrals defers with no time of its own (a suspended package, a closed pack
schedule's row with no end, Workflow #500 SV-2's value set on the application that excludes the
task's rule (position 5a, since 0.12.81), an external runner its package needs that is not attached
to the application (position 5b, since 0.12.194), an owed rerun's pacing, a remedy round, an
availability denial with no
release; the quiet before a blackout always names its time) counts for the idle plan as held back by a later position that
names no time, as #484's look ahead counts it behind a hold: not due, no wake of its own
(`PolicyHost::evaluate`, `hold_back_untimed`). "An eligible decision with no wake of its own is
due" stays for what it was made for, a hold of the instance itself (positions 1 and 2: a pause, a
held key or claim). Before, the plan counted such a decision due: it woke a sleeping instance for a
task the next evaluation held back again, and it kept an awake one from its action for as long as
the gate stood (packs the resource side holds closed would have kept every instance awake). Once
such a gate opens, the evaluation lets the candidate through: on an awake instance it is selected,
on an asleep one it is the task the instance is woken for (`instance_asleep_wake_due`). The
decision, its reason and wake, and the not-run explanation are the evaluation's as before; an
instance's entry block (position 4b) still counts its candidates due, as ASLEEP-1 settled (since
0.12.188 the rest of another member of its device no longer reads them, the `idle` section above);
an instance whose idle action is `none`, or one it cannot take, plans as before. Since 0.12.181 (the
coordinator's ruling of 12-20) this and ASLEEP-4 below hold in the plan a rest is decided by too
(the `idle` section above), for the idle plan alone: such a candidate keeps no rest from coming.

So does the candidate before its time (#486 ASLEEP-4, since 0.12.82, the coordinator's rulings 1 to 3
of 11-23; [v012-register.md](v012-register.md) §1.520). Production 0.12.81 on 11-23: an instance
under `stop_emulator`, asleep since 00:07, was woken at 03:34:40 (`planned_time_reached`) for a
reading task whose trigger turned true at 03:39:40; at that time its pack schedule, closed with no
end, held the task back, nothing was admitted, and the emulator was stopped again at 03:49:50. While
the task waited for its trigger, the plan took the trigger's time. Now, on the same instances, a
decision whose own wake is a time that has not come (its trigger's next time, a cooldown's end, a
time-bound position's release) gives the idle plan no wake when a position of the list above would
hold the candidate back once that time has come: the plan asks each of them (the package's
suspension without its lift check, the pack schedule's row, the value set on the application or the
rule's value the package refuses, since 0.12.194 the external runner not attached, an owed rerun's
pacing, a remedy round) for the candidate as if
its earlier position had let it through, through the reader the evaluation asks for an eligible
candidate, and judges the answers as above (`PolicyHost::evaluate`, `names_no_time`,
`hold_back_with_no_time`). It reads only what the time that has not come does not decide: not the
availability (budgets, the activity window and interval, a backoff, a task's pause: the admission
preview judges them on the dispatch the evaluation builds for an eligible candidate), no benefit
gate, no pool line, no no-progress guard. Where it cannot tell, the candidate keeps its wake, a
failure said in the daemon's log as #484's look ahead says its own. The decision keeps its own wake,
so the evaluation still runs at that time and judges the candidate again: a position that opened
meanwhile without a fact (a repaired package, whose suspension the lift check lifts when the
candidate reaches it) costs the instance its lead, never the task. A position opened by a fact (a
pack schedule's edit, a value set or cleared) wakes the policy driver (`FactsChanged`), whose plan
takes the candidate's time again, or names it the task the instance is woken for once it is
eligible; nothing of that path changed. An awake instance with such a candidate is not kept from
its action by that time. What wakes an instance for a task that is due, the hold of a withheld
action and its lengths, a regenerating pool's `task_due` and an instance whose idle action is
`none` are as before.

When the policy driver looks again for an asleep instance (#486 ASLEEP-5, since 0.12.83,
[v012-register.md](v012-register.md) §1.524; [scheduling/README.md](scheduling/README.md), "An
asleep instance"): the task it is woken for names no wake in the evaluation, and after each
evaluated cycle's idle check the host names, beside the evaluation's own wake, the earliest time
the plan of an instance that check left closed or stopped, owing its wake, holds that instance's
tasks back to, when its plan counts no task due and that time has not come; none otherwise. A
wake queued, an action under way and a wake a pause holds name none: the end of each claim hands
the key back and raises the host's business notification, and the lease sweep's check wakes a
held wake once the pause no longer holds it. Before, the task's wake was the evaluation's time, so
the driver evaluated again at once whenever the plan did not wake the instance. Nothing the idle
plan decides changes, and no key is added.

An instance asleep after `stop_emulator` whose emulator runs is awake (#503 IDLE-AWAKE, since
0.12.113; production 0.12.111 on 12-01: a person started such an emulator through the Runtime, and
the planned wake hours later ran the startup package against the open game as a cold start, which
failed). When the idle check finds such an instance, its wake not owed to the start, with its
emulator on and its endpoint bound in the Runtime's own registry, and the Runtime knows that
emulator stopped in this sleep (the idle action's own stop, which leaves the endpoint pending, or an
earlier check that read it not running), it turns it awake instead of judging its wake: no wake and
no startup package are queued, under a pause too, one `instance_idle_action` says so (`operation`
`check_idle_instances`, `idle_action` `stop_emulator`, `idle_wake_cause` `emulator_running`,
`at_unix_ms` the wake dropped), its row leaves `host.idle_state`, and its next action waits for a
plan made after that check and comes with a wake of its own. A wake the start owes, an emulator
started outside the Runtime (its endpoint stays pending, or a start restores the sleep with it
already running and no check reads it stopped) and a closed application are as before.

At a start (#486 ASLEEP-3, ruling 3), the wake of a restored instance obeys the same judgement as
a wake from sleep. A wake the start owes (an instance restored woken whose startup package had not
run, or one restored closed because the start could not use a record) no longer comes at the
start's time or the time it was woken: it waits for the start's first plan (a check with no
evaluated cycle yet wakes nothing) and comes, as a sleeping instance's, for a task the evaluation
counts due, judged with every gate the dispatch applies, for a switched action, or at the plan's
own time less the lead; the record still names the time the start owed it at until a check
replaces it with the plan's wake. A reading alone never wakes it (fix round 1, ruling 1: IDLE-1P's
rule for a sleeping instance holds at a start too), whatever readings wait: review N-1's wake at
the start is gone. The known limit, accepted: an instance none of whose tasks can become
selectable without a fresh reading (its only task waits for a status reading that expired, which
waits for the wake) sleeps until a task with a real time (a clock, a cooldown's end) comes due. An
instance restored so after `stop_emulator` whose emulator in fact runs (its
emulator state on, its endpoint bound), for which no wake comes, gets the ordinary check's action
instead, with no startup package first: when the plan lets an active instance's check take the
action, its emulator is stopped with its wake from the plan, recorded as every action; when it
does not (a task near, a pause), it stays closed, owing its wake. Its readings are left out of
that judgement and of the check on the action's key (fix round 2, ruling 4): an instance for which
only readings wait is stopped, not left running until a task with a real time comes due; an
action not carried out on its key leaves it closed, owing its wake. A wake whose start then finds
the emulator running still queues the startup package (review M-1 below). #486 ASLEEP-4 (since
0.12.82, ruling 4): a start prepares no instance whose emulator its restored idle action holds
stopped (ASLEEP-1), so it records no `instance_not_running` for it; neither does a self-check of
such an instance, a person's, a placement's or a resume's reconnect, which answers the code as
before ([emulator-control.md](emulator-control.md), "An instance asleep by its idle action").

Each action and each wake is one `instance_idle_action` record (`operation` `run_idle_action`
or `queue_idle_wake`, `idle_action` naming the action). A wake's record says why it came (#484
IDLE-W2, since 0.12.75): `idle_wake_cause`, the first that holds of `task_due` (a task of the
instance due that can be dispatched now; the record names it as `task_id`, a catalog task's id,
nothing of an account), `action_changed` (the action in effect is no longer the one taken),
`owed_at_start` (the start's owed wake: an instance restored woken, or with no usable record, since
0.12.79 woken with the start's first plan at the plan's own time) and
`planned_time_reached` (its planned time came). The value is optional on a pending code of the
catalog, and a record without it reads as before. An instance whose action in effect cannot
bring it back (its `instances[]` entry has no `startup_package`, or for `stop_emulator` no
`start_emulator`) never acts, and the first idle check that finds it records one
`instance_idle_action_unsupported` warning (`member` naming what the entry lacks, `operation`
`check_idle_instances`) and the same report line, once per action in effect; after a start that is
the first policy cycle or lease sweep. A failed close or stop is recorded and goes through the one
decision point (`contain_failure`, #419), so it fails only that instance's action: the instance is
left as it is, no wake follows, its next due task goes through the normal path, and only a failure
that is the Runtime's as a whole latches it.

A stop that cannot stop the emulator (EMU-HANG, since 0.12.139; the coordinator's rulings of 12-06:
an idle stop of a hung emulator failed at the vendor's readiness wait, the instance was used again
and the stop sent again, round after round, until a person's restart ended the emulator's
process). H1: a `stop_emulator` (relief's stop among them) whose readiness wait expired waits for
the old emulator to exit as a restart's Stop does, ending the instance's one own emulator process
at `emulator_control.restart_exit_wait_ms` while `emulator_control.end_unstoppable_instance` is true
([emulator-control.md](emulator-control.md), "Restart"); once it reads stopped, the stop is done
(`instance_idle_action`, the instance asleep owing its wake, which is a cold start). It ends nothing
of an instance a scheduling pause or an operator's request has come to hold since the stop was sent
(fix round 1, H6: the stop fails with `instance_process_problem` `instance_held`). H2: a
`stop_emulator` not performed holds every idle action of the instance back, and relief's stop of
it, for a hold counted from the end of that stop: the larger of twice
`idle.stop_emulator_wake_lead_ms` and 10 minutes, doubled for each idle stop of the instance that
failed in a row before it, at most two hours (with the factory lead 10, 20, 40, 80, then 120
minutes; the same rule as the withheld action's hold above, no key). Strictly after the hold's end
the check takes its action as before. The first check the hold holds back records
`instance_idle_held_after_failed_stop` once (`idle_action` the action held back, `attempts` the
idle stops that failed in a row, `next_eligible_unix_ms` the hold's end); the instance stays usable
meanwhile, and only no Stop is sent. An idle stop done ends the streak; a Runtime start forgets it.

Across a start (#405 IDLE-1P; on 10-27 a restart at 17:32 forgot a game closed since 14:35 and its
17:54 wake, and its 18:01 task met the closed game): every change of the instances the action
closed, or is closing, is recorded as the runtime fact `host.idle_state` (scope Runtime, a record
list: first a writer row naming the recording start's `start_anchor` alone, then one row per
instance: `instance_alias`, `action`, and `wake_at_unix_ms` when a wake is planned; tagged in
`ledger_observer.tag.workbench_patterns`, so a start loads it,
[runtime-fact-store.md](runtime-fact-store.md)). Since 0.12.25 (#405 N-2) the writer row names
the start anchor, the start event sequence of the start that wrote it as `host.contained_settlement`
names it, instead of the owner epoch: an owner that ran no Runtime start to its settlement in
between (an offline ledger maintenance, a deploy's ledger check, a start that failed before its
settlement) no longer makes the record stale. A woken instance stays in the record until its
startup package has run (#405 O-2, since 0.12.25): its wake only queues claims, which wait in
memory behind a scheduling pause or an install hold, so its row says `woken` (true) with the time
it was woken as `wake_at_unix_ms`, and the instance is no longer kept once its wake's claims have
ended (its startup package ran, or the claims ended without it: a claim an emulator control
cancelled) and an idle check finds it free. A wake's configured emulator start that finds the
emulator already running (after `stop_emulator`, a restart that came once the wake had started it)
ends as `emulator_autostart_skipped` and still queues the startup package once, as its Start would
have handed it the key ([emulator-control.md](emulator-control.md)). A start restores them from a
record the last start that completed its settlement wrote (the anchor `host.contained_settlement`
named before this start), as the scheduling pauses are restored and before any instance is
prepared, and records them again under its own anchor: each comes back
idle, owing its wake, which the start's first idle check queues when its time has passed or a plan
shows a task due, so an instance restarted within its wake lead is brought back at once; a woken
one whose startup package had not run owes its wake to the start, which since 0.12.79 (#486
ASLEEP-3, "At a start" above) comes with the start's first plan as a sleeping instance's. An action
in flight at the stop counts as done. After an earlier start that kept no record, with a record another start wrote
(a start that kept none ran in between, such as a rollback's older build, whose idle action was not
recorded), or with a record of another shape (`invalid_runtime_state_fact`, operation
`restore_idle_state`, recorded, and the start goes on; a record a build before 0.12.25 wrote under
its owner epoch is one), the start does not know what the action left: every instance whose action in effect
could have run on it (its startup package, and for `stop_emulator` its emulator start) counts as
closed, never as open, and owes its wake to the start (review N-1; its row names the start's
time): since 0.12.79 (#486 ASLEEP-3, "At a start" above) the start's first plan wakes it as it
wakes a sleeping instance, and one whose emulator in fact runs after `stop_emulator` gets the
ordinary check's action when no wake comes. Woken, its startup package waits behind a scheduling
pause or an install hold as after every wake (for `stop_emulator` after its configured emulator
start; since 0.12.34 the instance's own pause holds the wake itself, PAUSE-AUTO above, and since
0.12.72 the global pause does too, PG-1, [emulator-control.md](emulator-control.md)), and the next
plan closes it again with its proper wake. Since 0.12.79 (fix round 1, ruling 1) an instance whose
only work waits for a status reading that expired meanwhile is no longer woken at the start for
that reading: it sleeps until a task with a real time comes due (the known limit, "At a start"
above). The configured emulator start at daemon
start leaves an emulator the action holds stopped to its wake.

The scheduler's fact refresh on a closed instance (#405 IDLE-1P): its recognition maintenance
package (R_I, [scheduling/README.md](scheduling/README.md)) is held back until the instance's next
natural wake unless a candidate it would read for is due (its trigger true): R_I's decision carries
`instance_idle_action` and the waiting candidates `fact_refresh_pending` with `gate_code`
`instance_idle_action` and no wake. When one of R_I's own gates holds it as well (its minimum
interval, its failure backoff, a limit), the candidates name that gate instead, and its wake stays
on R_I alone: no wake of R_I's becomes a candidate's, so the end of R_I's cooldown never wakes the
closed game. The idle check reads the plan's tasks and its
reading apart: a reading alone neither wakes an idle instance nor sets its wake (a task due that
waits for a reading does), while on an active instance a reading due, or one within
`idle.min_gap_ms`, keeps it from the action as a task does. The daily limit and the other gates of
R_I are unchanged.

### The standby package

Workflow #526 standby, since 0.12.192 (`actingd-config` revision 68). An instance may name a package
it rests by in place of its game's return-home package:

| Key | Type | Default | Settable |
|---|---|---|---|
| `instance.<instance id>.idle.standby_package` | a `package_id` of 1 to 128 bytes, never a path (`out_of_range`); in the file the entry's `idle.standby_package`; the section `idle` has no such member and refuses it | none: the return-home package | yes; read at every idle check |

Wherever the instance would rest at home (`idle.action` `return_home`, or the rest of `auto`), the
rest runs that package instead, once, under the rest's own conditions, threshold and deadline, and
leaves the instance on its last screen: one `instance_idle_action` (`run_idle_action`) with
`idle_action` `standby` and the `package_id`. No value of `idle.action` changes with it, and an action
that closes something is not a rest. Work that comes while it runs waits for it, as for a rest at
home. On a handset it wakes, unlocks and holds nothing, as a rest at home; on a screen no page is
recognised on nothing is pressed for it (`unknown_screen` is for a run on its way home). Of a device
group of several the member in front rests by its own standby package.

**Which package.** The game root registers it: an entry of `bundle.json` `maintenance` for the
instance's server whose `uses` holds `standby` ([package-reference.md](package-reference.md)); a
server may have several. Registered, it must still only walk: it is refused when it, or a package its
prerequisite chain runs before it, is one no run the Runtime starts itself may be (a store update,
readings, adjustments, bookings, a list reading, field lists, a loop, a block gone through again, a
press of a maximum, an external step), reads fields after admission, names a designated operation or
effect set, starts, restarts or stops the application, marks a capability `irreversible`, presses a
control a declared number of times (`presses`, whatever the count is read from), has a select step, is
registered to consume a pool or to produce one (`schedule.json`, `pack-catalog.json`), or is run as
business (a rule of `schedule.json` that does not declare `maintenance` names it, a later step of a
chain too, or its entry of `pack-catalog.json` has a value or a mark); and when a page it may end on is
neither one the return-home package declares and does not list as an error page, nor one of
`pages.json` from which `navigation.json` leads to the home page over the server's packages. Pages are
compared by their ids alone. `standby_problem` names the first rule it breaks, `page_id` the page and
`pool_id` the pool, `blocking_package_id` the package before it that breaks it. The rules may refuse a
package that would only walk; write it with plain clicks, as a package of its own. **Register none
while a Runtime before 0.12.192 may read the game root**: that Runtime refuses the whole `bundle.json`
over the word, and with it every package of the game.

The rule is asked twice. An instruction that names a package it refuses is `config_value_invalid`
(`standby_package_unfit`) and changes nothing; the file's value and one a start restores are kept
unasked. And before each run of it, on the package about to run: one that may not be a standby
package any more is not run, and nothing is sent. The Lab's `standby`, `standby set` and `standby
clear` (since 0.12.193) list the packages an instance may name, by the same rule, and name and clear
one; its `standby packages` (since 0.12.200) lists those of a game root without a Runtime
([lab-two-entries.md](lab-two-entries.md) section 9.3, "The standby package").

**Not again.** The instance counts as rested for as long as its device was not acted on since. An act
is the begin of any run, reconnect, self-check, emulator control or ladder on the device, the
preparation of a handset's connection that came back, an input or an application command no run sent,
and a client's pause and resume (a global resume is one on every instance). Looking is none: an
observation, a monitor's probe or the emulator watch's read ends the idle stretch, as before, but runs
nothing again. Another package named is rested by at the next check, and with the key cleared the
instance goes home. A start knows of no rest and rests once more.

**When it does not complete**, or may not be one any more, it is set aside: one
`instance_idle_standby_set_aside` warning, and the next check rests the instance at home. It is tried
again after 10 minutes, doubled for each failure in a row, at most two hours; its completion, another
package named, the key cleared and a start end the row. The same package named again while the key
still holds it does not. A run a person's pause stopped is no failure of the package: nothing is set
aside, the row stays as it was, and once the pause is lifted the instance rests by the package again.

### The member a device rests on

Workflow #526 rest here, since 0.12.193 (`actingd-config` revision 70). A device shared by several
applications rests on the one in front; it may be told to rest on a given one instead:

| Key | Type | Default | Settable |
|---|---|---|---|
| `instance.<instance id>.idle.rest_device_here` | boolean; in the file the entry's `idle.rest_device_here`; the section `idle` has no such member and refuses it | none: `false` | yes; read at every idle check |

`true` on one member of a device group at most, in the file and with instructions together
(`config_value_invalid`, `section_check`); one request that sets one member `false` (or clears it) and
another `true` moves it. Not beside `device_state.in_use_gate` `true`, refused in the same way on the
member's key whichever of the two was set last: the application a move uncovers would hold the whole
device as somebody's, its work too, until somebody closes it. On an instance alone on its device it has
no effect. The device is moved to
that member once nobody has used it for the member's `idle.return_home_min_gap_ms` and no work of the
device is closer than its `idle.min_gap_ms`: the application in front is stopped and the member's
startup package run; then the member rests by its own `idle.action`. Somebody who plays on the device
itself without a pause is not seen, and the application is stopped under them: pause it, or take it
over, first. The conditions, what is never touched and what a failure does are
[device-group.md](device-group.md)'s, "The member the device rests on". Clear the key before going
back to a Runtime before 0.12.193. The Lab's `standby` shows the member named, and its `standby here
set` and `standby here clear` (since 0.12.205) name one, in one such request, and clear it
([lab-two-entries.md](lab-two-entries.md) section 9.3, "The standby package").

### Reading the standby state

Workflow #526 standby read, since 0.12.205 (`runtime-client` revision 53). A `Status` with
`with_standby: true` answers `standby` on every instance, on any channel, or on none: an idle check
holds what it is read from while it writes its records, and a status waits for that half a second at
most. It is then answered as ever, without the member on any instance and with
`standby_unread: "idle_check_busy"` beside `instances`. That says nothing of the instances: keep what
was shown and ask again. Send `with_standby` only to a Runtime whose manifest includes 53; without it
the request and the answer are those of before, byte for byte.

| Member | Value | Absent |
|---|---|---|
| `rest` | `{state, place?}`, whether the instance rests now (below) | never |
| `set_aside` | `{package_id, failures, until_unix_ms}`: the standby package the instance names is set aside after `failures` rests on it in a row did not complete; up to that time its rests go home | while none is set aside |
| `plan` | `{evaluated_at_unix_ms, next_work_unix_ms?}`: the scheduler's plan as the latest idle check read it, and when the next work is due, a task or a fact reading. Of a device of several, the earliest over the instance and every other member a rest reads (not one that is paused, nor one nothing can be dispatched on). Work due already gives `evaluated_at_unix_ms`; `next_work_unix_ms` is absent while none with a time is planned | before the first evaluation the idle check read, and for an instance it has not looked at since the start |
| `device` | `{rests_on, set_aside?}`: the alias of the member the device is told to rest on, the same on every member's row; `set_aside` `{failures, until_unix_ms?}` while the move to it is held back after `failures` moves in a row failed or met a dark or locked screen, without the time once it is given up until the device's next work | for a device told nothing, and for an instance alone on its device |

`rest.state` is one of:

- `not_resting`: in use, or free and not rested yet, or rested at home and its device acted on since, or
  its `idle.action` closed the application or stopped the emulator.
- `moving`: the device is being moved to this member, the one it is told to rest on. It rests next.
- `resting`: a rest is under way, its package waiting for the device or running; `place` says on what.
- `rested`: the rest's package ran to its end and left the instance on `place`, and its device was not
  acted on since ("The standby package", "Not again", says what an act is: a press through the Runtime, a
  takeover and its end among them).
- `missed`: the one rest of this idle stretch is spent and did not get there: its package did not run to
  its end, the return-home package ended on a page it marks `busy` (an activity still in progress), none
  was declared, or the handset could not rest. None is tried before the next work, with one exception:
  an instance that names a standby package rests on it again once it is no longer set aside, in the same
  stretch, unless its handset could not rest.

`place` is `{"kind": "return_home"}`, the game's home, or `{"kind": "standby", "package_id": …}`, the
standby package's last screen: the words `idle_action` has for them in the records.

It is what the Runtime holds in memory as of its latest idle check, and nothing is read from the device for
it: `rested` says where the Runtime left the instance. The check comes about once a second, later while
the scheduler is busy evaluating, since it does not wait for it. It does not see a person's own touches
on the device, nor an emulator that stopped since. A start knows of no rest. The Lab's `status` (and
`ac_status`) shows the member on each instance row, and `standby_unread` with `incomplete` when it has
none to show.

Read it beside the rest of the row: do not show `rested` while the instance shows an `activity` or a
`pause`, while all scheduling is paused, or while its `emulator_state` is `off`. `plan` can mislead in
three ways:

- Work that is due but held back by a pause gives `evaluated_at_unix_ms`, as work about to run does.
- Under `idle.action` `none`, `next_work_unix_ms` may be only a pool's next step, with no work due then.
- An instance the check stopped looking at keeps what it showed last; `evaluated_at_unix_ms` then stands
  still.

## The `display_safe_area` section (Workflow #392 DA-4b-D)

Workflow #392 DA-4b-D (Alice's ruling 69 of 2026-10-26: 「只有安全区适配不做，但是需要留出来声明式的安全区接口，
也就是说可以依照声明的文件直接切换安全区形态」, 「一份文件对应一个机型或多个机型，并且修改设置后实时生效」;
[display-adapter.md](display-adapter.md) section 9): where the declared safe areas live, how often
the Runtime reads them, and which device model an instance declares. The model is also per
instance, `instance.<instance id>.display_safe_area.model`, in the file the `display_safe_area`
member (`{model}`) of the `instances[]` entry, default the section's key
(`section:display_safe_area.model`). Every key is settable: the Runtime reads them at every frame
of a run whose game's display declaration measures on the safe area, so an instruction takes
effect from the next frame. `actingd-config` revision 15
([component-interfaces.md](component-interfaces.md)) adds the section and the entry's member; a
file that names neither keeps its revision.

| Key | Type | Default (`actingd.defaults.json`) | Settable |
|---|---|---|---|
| `display_safe_area.directory` | string, the directory of the declaration files (`actingcommand.display-safe-area.v1`); a relative path resolves against the Runtime's state root | `display-safe-area` | yes |
| `display_safe_area.check_interval_ms` | milliseconds `0..=3600000`, the least time between two reads of the directory; 0 reads it at every frame that needs it | `1000` | yes |
| `display_safe_area.model` | string, the device model every instance declares unless it names its own; empty declares none | empty | yes |

A value of another type is `config_value_invalid` (`wrong_type`); an empty directory or an interval
outside its range is `out_of_range`, at start, in `check-config` and in `ConfigureSettings`. The
rows are those of `config.parameters.display_safe_area` and, per instance,
`config.parameters.instance.<instance id>`. What the declarations hold, which insets a frame takes and how a
broken declaration is refused (`display_map_unresolved` with its `display_problem`) is
[display-adapter.md](display-adapter.md) section 9.

## The `artifact_store` section (Workflow #407 PF-1)

Workflow #407 PF-1 ([v012-register.md](v012-register.md) §1.248): how many bytes of an open stream
one capacity decision covers. A run's diagnostic stream takes one write per record, and one measured
production run spent 95% of its diagnostic writing on a decision per write
([capacity-admission.md](capacity-admission.md) is the rule; it says what a chunk changes).

| Key | Type | Default (`actingd.defaults.json`) | Settable |
|---|---|---|---|
| `artifact_store.stream_admit_chunk_bytes` | integer `0..=67108864`, the bytes one decision covers; 0 takes a decision for every write | `1048576` (1 MiB) | yes |

- **When it takes effect.** The host hands the value in effect to its artifact store at start, once
  the instruction values are restored, and after every `ConfigureSettings`. A stream takes it when
  it opens, so an instruction takes effect at the next stream; an open stream keeps its own.
- **Refusal.** A value of another type is `config_value_invalid` (`wrong_type`), one outside its range
  `out_of_range`, each naming the key, at start, in `check-config` and in `ConfigureSettings`.
- `actingd-config` revision 24 ([component-interfaces.md](component-interfaces.md)) adds the section;
  a file that does not name it keeps its revision. The row is reported in
  `config.parameters.artifact_store`, and the key is `hidden` in the console's tiers.

## The `storage` section (#285 S12)

Since 0.12.205: how often the Runtime reads how much it stores and how long the disk lasts, and the two
lines under which it warns ([capacity-admission.md](capacity-admission.md), "How much is stored and how
long the disk lasts"). The lines only warn; what refuses new work is `capacity_thresholds`. Since 0.12.206
(`actingd-config` revision 85) two more, `ledger_holds.*`: what a person's marks of a run or a time go by
([ledger-store.md](ledger-store.md), "Ledger holds").

| Key | Type | Default (`actingd.defaults.json`) | Settable |
|---|---|---|---|
| `storage.sample_interval_ms` | milliseconds `60000..=86400000`, how far apart two readings are; each records one fact | `1800000` | yes |
| `storage.free_warn_bytes` | integer `0..=1125899906842624`, the free space of the state root's volume below which the Runtime warns; 0 is off | `34359738368` (32 GiB) | yes |
| `storage.days_left_warn` | integer `0..=3650`, the days that space lasts at the last day's growth below which the Runtime warns; 0 is off | `30` | yes |
| `storage.warn_repeat_ms` | milliseconds `3600000..=2592000000`, how long a warning that still holds goes unsaid | `86400000` | yes |
| `storage.ledger_holds.widen_records` | integer `0..=1000000`, how many of the ledger's records more than its two times say a ledger hold of a time takes at each end; 0 takes that time's own records alone, and a record whose time stepped back then lies in the hold by its time only | `4096` | yes |
| `storage.ledger_holds.max_holds` | integer `1..=256`, how many ledger holds there may be; 256 is what the one fact that has them carries | `256` | yes |

- **When it takes effect.** The host reads the section on its performance loop and judges each reading by
  the values in effect then, so a changed line speaks at the next reading. It reads `ledger_holds.*` at each
  request about the holds: a changed `widen_records` is the next hold's and changes none there is, and a
  `max_holds` below how many there are lets none of them go and takes no new one until there is room.
- **Refusal.** A value of another type is `config_value_invalid` (`wrong_type`), one outside its range
  `out_of_range`, each naming the key, at start, in `check-config` and in `ConfigureSettings`.
- `actingd-config` revision 82 ([component-interfaces.md](component-interfaces.md)) adds the section, and
  revision 85 its member `ledger_holds`; a file that does not name them keeps its revision. The rows are
  reported in `config.parameters.storage`, and the keys are `hidden` in the console's tiers.

## The `host` section (RB-2)

RB-2 (Alice's ruling of 2026-10-29 10:2x, 「设回正常」; [v012-register.md](v012-register.md)
§1.202): the memory priority and the I/O priority actingd gives its own process. After the
machine's reboot of 2026-10-29 05:23 the watchdog's scheduled task (task priority 7) started
actingd, and the process inherited the task's memory priority 2 and I/O priority Low: no code set
them. The operating system evicts the pages of a low memory priority first, so the ledger's cached
pages (a 7.7 GB file) never stayed in memory and its reads went to disk for hours (6 600 to 8 600
physical reads a second on its drive); an actingd a deploy starts had normal priorities and did not
show this. So at every start, right after it read its configuration and before the Runtime host
starts (before the ledger opens), actingd sets both priorities of its own process to these keys'
levels and reads them back. **The CPU priority class stays as the process was started** (below
normal under the watchdog's task): no key names it and the start never changes it.

| Key | Type | Default (`actingd.defaults.json`) | Settable |
|---|---|---|---|
| `host.process_memory_priority` | string `normal` \| `low`: Windows' memory priority 5 (`MEMORY_PRIORITY_NORMAL`) or 2 (`MEMORY_PRIORITY_LOW`), set with `SetProcessInformation(ProcessMemoryPriority)` and read back with `GetProcessInformation` | `normal` | no (applied before the ledger opens) |
| `host.process_io_priority` | string `normal` \| `low`: Windows' I/O priority hint 2 (`IoPriorityNormal`) or 1 (`IoPriorityLow`), set with ntdll's `NtSetInformationProcess(ProcessIoPriority)` and read back with `NtQueryInformationProcess`, both resolved at run time | `normal` | no (applied before the ledger opens) |

- **Read at start only.** Both keys are read once, from the configuration in effect at the start
  (the file and the defaults file; no instruction value is known before the ledger opens), so
  `ConfigureSettings` refuses them (`config_key_not_settable`); the file changes them at the next
  start. `actingd-config` revision 20 ([component-interfaces.md](component-interfaces.md)) adds
  the section; a file that does not name it keeps its revision.
- **Refusal.** A value that is no string is `config_value_invalid` (`wrong_type`), a string other
  than `normal` or `low` `config_value_invalid` (`out_of_range`), each naming its key (`config_key`),
  at start and in `check-config`. `check-config` checks the section and applies nothing.
- **The I/O priority call.** Windows documents no call that sets a process's I/O priority: its
  `SetPriorityClass(PROCESS_MODE_BACKGROUND_END)` only ends a background mode the process entered
  itself (a process of a below-normal task is in none), and `SetFileInformationByHandle`
  (`FileIoPriorityHintInfo`) sets one file handle's hint. The native class `ProcessIoPriority` has
  kept its number and values since Windows Vista. What was observed: on 2026-10-29 the actingd
  the watchdog's scheduled task started read I/O priority Low (1) through this class. Raising a
  process's own I/O priority to normal needs no privilege. Its risk: a later Windows may change or
  refuse it; then the call fails with its NTSTATUS, recorded as below, and the start goes on.
- **Record.** The start writes one outcome as its daemon lines (`OUTCOME actingd:`), at once,
  before the ledger opens: `host_process_priority_applied` (info) when every call succeeded and
  each level read back is the one asked for, else `host_process_priority_failed` (warning). Both
  carry `memory_priority_requested` and `io_priority_requested` (the Windows levels above) and,
  where the read succeeded, `memory_priority_read` and `io_priority_read`; each failed call is a
  `caused_by` `foreign_os_error` link whose `operation` names it (`process_memory_priority_set`,
  `process_memory_priority_read`, `process_io_priority_set`, `process_io_priority_read`; a native
  call's NTSTATUS is its `raw_code`, `0x` and eight lowercase hex digits such as `0xc0000022`).
  Memory is set and read first, then I/O; a failed call does not skip the next. **A failure is
  never fatal**: the Runtime starts with whatever priorities the process has.
- **Elsewhere.** On an operating system without these priorities (not Windows) nothing is set
  or read, and the record is `host_process_priority_applied` with the two levels asked for and no
  level read. The tests apply the section through a fake of the same calls.

## The `adb_gate` section

Since 0.12.195. Every device of a machine, emulator or phone, is reached through one adb server;
when it ends, every instance's connection drops at once. What ends it most often is another
program's adb of another version: it asks the server to end and starts its own. This section is the
first step towards keeping such programs off the Runtime's server: which server the Runtime uses is
said in one place, and every adb the Runtime starts is started in one way.

| Key | Type | Default (`actingd.defaults.json`) | Settable |
|---|---|---|---|
| `adb_gate.server_port` | integer `1..=65535`, the TCP port of this machine the adb server listens on | `5037`, adb's own | no (read once at assembly) |
| `adb_gate.mode` (since 0.12.197) | `enforce`, `observe` or `off`: how to handle an unlisted client on a managed device and whether to end other adb servers (*Modes* below) | `enforce` | yes: applies to the next request |
| `adb_gate.allow` (since 0.12.197) | list of 0 to 64 objects `{"program", "sha256"}`: direct clients other than adb registered for managed devices; full path and file SHA-256 in 64 lowercase hexadecimal digits, with `sha256:` before them or without, each program once | `[]` | yes: applies to the next request, including on an existing connection |
| `adb_gate.check_device_registration` (since 0.12.203) | boolean: check whether the Runtime manages the device an unlisted direct client asks for | `true` | yes: applies to the next request |

- **One way to start adb.** Every adb child of the Runtime, of the Lab, of the deploy check and of
  the adb guard ([linear-steps.md](linear-steps.md), "The adb guard") is made by
  `actingcommand_contract::adb_child::adb_command`; an architecture test names every other start of
  a program and refuses one it does not know. The child's own environment is given the port
  (`ANDROID_ADB_SERVER_PORT`) and `ADB_REJECT_KILL_SERVER=1`, and is taken `ANDROID_SERIAL`,
  `ADB_SERVER_SOCKET` and `ANDROID_ADB_SERVER_ADDRESS`, whatever the parent inherited: a variable of
  the Runtime's own environment no longer chooses its adb server.
- **A server that does not end on request.** An adb client that finds no server starts one, which
  keeps the client's environment. With `ADB_REJECT_KILL_SERVER` set such a server does not end when
  a client asks it to, so any adb of this workspace may be the one that starts it. The switch is
  adb's own; the pinned adb honours it (measured on a spare port: the request is answered with a
  failure and the server goes on). It takes effect with the next
  server that starts, never on one that runs. Such a server ends with its process alone: neither
  `adb kill-server` nor an adb of another version ends it, one the Runtime itself is configured with
  (`adb_path`) included, whose commands then fail and say so.
- **Never in the Runtime's environment.** The port is a value of the device layer and a variable of
  the adb children alone. An external program is started with the user's environment and none of
  adb's five variables above, those a person set for themselves included; the adb guard is told the
  port in a variable of its own (`ACTINGCOMMAND_ADB_GUARD_SERVER_PORT`).
- **Who reads the port.** The Runtime once, at its assembly, so `ConfigureSettings` refuses it
  (`config_key_not_settable`) and the file changes it at the next start; `devices` of the Lab from
  the selected configuration or the candidate it is given (adb's own port where neither is there or
  can be read); the guard `adb` of a deploy ([install-cli.md](install-cli.md), "Guards"). Changing
  the port moves no server: the next adb command starts one on the new port, and the old one keeps
  running until its process ends, which "Changing the port" below says who does.
- **Refusal.** A value that is no integer is `config_value_invalid` (`wrong_type`), 0 or a number no
  port has `config_value_invalid` (`out_of_range`, with `range_min` and `range_max`), each naming
  the key, at start, in `check-config` and by the Lab's `devices`. Another word than the three of
  `mode` is `out_of_range`; an entry of `allow` that is no object, or a member that is no text, is
  `wrong_type`, another member `member_unknown`, one left out `required_missing`, a path that is not
  whole `path_not_absolute`, a digest that is none `sha256_invalid`, and a program listed twice or named
  as adb is (`adb.exe`, wherever it lies: only the protected one passes, and it needs no entry)
  `section_check`; so at start, in `check-config`, by an instruction and by the watchdog's tick.
  For `check_device_registration`, `null` in the file counts as omitted. A value of another type,
  such as the string `"false"`, is `wrong_type`.
  `actingd-config` revision 72 ([component-interfaces.md](component-interfaces.md)) adds the section,
  revision 76 adds `mode` and `allow`, and revision 79 adds `check_device_registration`. A file that
  omits the new key keeps its revision. Before going back below 79, clear any instruction for the key
  and remove it from the configuration file: an earlier reader rejects the explicit member.

### The adb gate

Since 0.12.195, `apps/adb-gate`, the program `<install root>\tools\actingcommand-adb-gate.exe`. **While
`adb_gate.server_port` is 5037, the default, there is none**: nothing asks for one or starts one, and
the adb server, the watchdog and the deploy check are as they were. On another port it stands on
5037, the port every adb of the machine looks for its server on, while the real server listens on the
configured one: it tells which program connects, judges each request, hands an allowed one to the real
server byte for byte and its answer back, and answers a refused one in adb's own form of a failure,
which an adb prints and ends at.

- **Who starts it.** The Runtime, at its start and the moment the gate it knew ends, on a thread of
  its own with growing rests (0, 1, 5, 30, 60 s) for one that ends again and again, by the port it
  started with; and the watchdog's tick, by the configuration's, while no Runtime holds its owner lock
  ([runtime-watchdog.md](runtime-watchdog.md), "The adb gate"). So a file that was changed under a
  running Runtime starts no gate, neither by a tick nor by a second Runtime: a start looks after the
  gate once it holds the owner lock and its ledger is open, before its devices, and one that finds the
  lock held ends without a look. Either asks the gate over its control channel, two seconds at most,
  and starts one where none answers, or where the one that does is this installation's with another
  build, adb or port. The program and the protected adb have to be the files the Tools'
  `BUILD-MANIFEST.json` lists, else none is started. The gate of another installation is left alone.
  It runs outside its starter's job, without a window, and writes `watchdog\adb-gate.log`. Where that job
  lets no process leave it, as the task scheduler's does for a tick on some machines, the system refuses
  such a start (its error 5), and whoever starts the gate, the tick or the Runtime, has WMI start it
  instead (`Win32_Process.Create`, since 0.12.200), as the watchdog does with the Runtime; the gate is told
  its log then (`--log`), which is the same one, and since 0.12.205 the moment forty seconds after it was
  asked for, WMI's thirty to answer and the ten the gate is waited for after that (`--not-after`, in
  milliseconds of the Unix time): one that comes past it says so in the
  log and ends, with nothing on 5037 touched. Without that option, as where a person starts it, a gate
  stands whenever it comes. Never is it started inside the job: it would end with that,
  and the adb server it started too, and every device's connection with them. A gate that
  cannot be had stops nothing: `adb_gate_not_standing` says why, `adb_gate_trouble` in one word:
  `start_refused` is the first way, for another reason than the job, `wmi_start_refused` (`return_value`)
  and `wmi_unanswered` (`timeout_ms`, or the cause) the second, `log_refused` a log that cannot be opened,
  `silent` a gate that does not answer, such as one WMI did start and that came past its moment:
  `adb-gate.log` says so then.
- **Whose rules it judges by.** The gate starts with `mode`, `allow` and `check_device_registration`
  from the configuration file. After startup the Runtime sends the effective rules, including
  overrides, on the next watch tick after `config set` or `config clear` (a quarter of a second)
  and at the next regular check after a gate restart or replacement (ten seconds). Once the gate
  receives them they apply to the next request. While no Runtime holds the owner lock, the watchdog
  restores the file's rules on its next tick. Until told otherwise a running gate keeps its last rules.
  **Put rules needed during a restart or update in the file.** For example, if only an override sets
  `off`, a gate started with `enforce` or `observe` can end other adb servers before it gets that
  override.
- **The real server** is the one on the configured port. The gate takes it on where the protected adb
  listens there, whoever started it, and has the protected adb start one (`start-server`, with the port
  and the switch above) where nobody listens, at most once a minute and after it saw to 5037. It starts
  none where another program listens, and none beside an adb server that stands on 5037 and that it does
  not end, or beside a process there it cannot tell (`adb_gate_server_unready`): two servers would take
  the phones on USB from each other. It cannot keep the Runtime's own adb from starting one then. The
  server outlives the gate.
- **Whose server is ended.** Another program's adb may not push the shared server out (the owner's
  ruling of 12-27), and an adb server on 5037 that is not the real one keeps the gate from its port,
  the protected adb's own too; whoever uses the protected adb reaches the real server through the gate.
  So where the gate finds its port taken, it ends the process there, and only when all of this is
  known, twice, the second time while it holds the process:
  - its mode is `enforce` or `observe`, regardless of the registration switch. Under `off` it leaves
    the server in place (`port_mode_off`);
  - one process listens where a client of 127.0.0.1:5037 arrives, and its file is the protected adb or
    goes by adb's own name;
  - on the configured port nobody listens, or another process that runs the protected adb. The same
    process on both is the real server, which was given a forward of 5037 (`port_the_server`): take the
    forward away, `adb -P <adb_gate.server_port> forward --remove tcp:5037` with the protected adb;
  - its adb is not the one another installation of this software has: `tools\platform-tools\adb.exe`
    of a folder with a `runtime\BUILD-MANIFEST.json`, with the SHA-256 that folder's
    `tools\BUILD-MANIFEST.json` lists for it, and not below the gate's own installation. Such a one is
    only said (`port_other_installation`): it may be the server of a Runtime that runs. Every other adb
    is another program's, whatever its version: also one with the protected adb's bytes at another
    place, one anywhere else in an installation, the gate's own among them, and one whose manifest
    cannot be read or lists other bytes.

  In every other case nothing is ended; it is said and tried again every five seconds. A program whose
  server was ended three times within ten minutes is left too (`port_keeps_coming`) until the first of
  them is ten minutes ago: something starts it again, which ending it does not stop. Every server ended
  is a line of `adb-gate.log`, and the last one of the watchdog's log (`adb_gate_server_closed`). Nothing
  but the mode `off` turns this off.
- **Other programs' servers on other ports** (since 0.12.198). An adb server another program starts on
  any other port would take the phones on USB from the real one, so the gate looks every five seconds, as
  long as it has its own port, at every process of the machine that listens, and ends such a server. **One
  that is started again each time, as the tools another program brings along do, is ended each time, for
  as long as the gate stands and however often that is: what that program needs an adb server of its own
  for does not work any more, the tools of an emulator with an adb of theirs among it. The way to let such
  servers live is `adb_gate.mode` `off`**, which leaves the mandatory checks in force (*Modes* below).
  The setting applies to all programs. The Runtime is not
  affected, since its own adb goes to the configured port directly. Whoever uses the protected adb instead
  reaches the real server through the gate. A client is never ended. All of this has to be known, twice,
  the second time while the gate holds the process:
  - its mode is `enforce` or `observe`; by `off` it does not even look;
  - its file goes by adb's own name and is not the protected adb, whose servers are never ended here, on
    whichever port;
  - its command line has an adb server's words before any command: `server` with `fork-server`, as an adb
    starts its server, or with `nodaemon`;
  - it listens on a TCP port, and none of its ports is the configured one. Another adb there may be what
    the Runtime speaks to and is only said (`server_other_program`);
  - its adb is not the one another installation of this software has, as above.

  With one of them missing it is no such server and nothing is said; nor is anything of one that ended by
  itself meanwhile. Where one cannot be told of what may be one, it is left and said (`elsewhere_untold`):
  an adb whose process, file or command line cannot be read, as another user's, and a program of another
  name that was started with an adb server's words. A process the system does not let the gate end is left
  too (`elsewhere_close_refused`): the gate takes no more rights than it has, and tries that process again
  after a minute, then after twice as long each time, up to an hour. What has a bound is what is said, not
  what is ended: the first server ended of each program is `adb_gate_server_closed` with its port and one
  line of `adb-gate.log`, and the further ones are counted (`closed` of the gate's counts); what is left is
  `adb_gate_server_left`, once a day at most for each program and reason, and `left_servers` of the gate's
  own answer has what the last look left.

  *A server of the protected adb on another port than the configured one*, as the one from before that port
  was changed, takes the phones too. It is never ended, and it is told: `protected_elsewhere` of the
  gate's own answer has its process and its port for as long as it runs, and so has the fact below. End it
  by hand once it is seen to be none that is used.

  *Two installations that run at once, both on ports of their own*: the gate that stands on 5037 is one of
  the two's. It knows the server of the other by its adb and leaves it. A server on the other's configured
  port that another adb started there, as where an instance of that installation names one (`adb_path`), is
  another program's to it and is ended, each time, and the devices of that installation are gone with it.
- **An update** replaces the gate's file while it runs ([install-cli.md](install-cli.md), "the
  short-lived helpers"). The gate of the new build then takes the earlier one's place: that one stops
  listening and ends every connection it has, and ends itself once the new one has the port; when the
  new one does not have it within two seconds, the earlier one goes on. The adb server and the
  Runtime's own connections are not touched. What the earlier one did or refused and no Runtime had
  recorded yet is in `adb-gate.log` alone.
- **The control channel** is a named pipe only the current user can open. Over it a program asks how the
  gate stands, sets its rules, reads what was judged and what is to be recorded, says what of that is,
  says what an external step lends for as long as it holds the line (since 0.12.198), hands the port over
  and tells the gate to leave (`crates/adb-gate-link`). Since 0.12.203 the Runtime opens a separate
  connection to its own installation's gate on that same pipe. After `serve_asked_devices`
  (`serve_devices` before 0.12.205) / `serving_devices` the gate asks about one target at a time, by
  SHA-256 of its normalised name and, since 0.12.205, whether it may be a port of this machine and
  the SHA-256 of `127.0.0.1` with its port where it names one;
  the Runtime answers `managed`, `unmanaged` or `unknown`, the last also when its registered set stays
  taken for some tens of milliseconds. This exchange carries no device name,
  address or list. Neither a digest nor the target goes in the gate's records. The Runtime
  reconnects after a gate restart or a broken exchange; answers are never reused. An older gate's
  missing switch reads as `true` for handover, but only the handshake establishes support.
- **Telling it to leave.** `tools\actingcommand-adb-gate.exe --leave 5037` ends the gate that stands,
  which starts no adb server any more, and prints the process id of the one behind it, which runs on.
  Exit 0 once no gate stands, 1 with the reason else. Whoever keeps a gate starts another, so this is
  for when neither the Runtime nor the watchdog's task does.
- **Changing the port, the adb, or removing the installation.** Nothing but a person ends the protected
  adb's server on a port other than 5037; it does not end on request (above), only with its process.
  - *From 5037 to a port of its own.* The gate ends the server on 5037 itself, takes the port and then
    starts one on the new port; only a server it leaves (`port_other_installation`, and with
    `adb_gate.mode` `off` any, `port_mode_off`) has to be ended by hand. So that there are never two
    servers: see that nobody listens on the new port and that the system does not reserve it
    (`netsh interface ipv4 show excludedportrange protocol=tcp`); `down`; `config replace` with the port;
    wait for the watchdog's next tick, until `actingwatch status` shows `stand` and `server` of
    `adb_gate.status` as `held`; `up`. `adb_gate_started` in the watchdog's log is the gate's start, by
    either way; where `adb_gate_not_standing` comes instead, its word says what to do, and nothing was
    touched on 5037 while no gate was started. After `wmi_unanswered` or `silent` a gate may stand all the
    same, and it has no `adb_gate_started` line: `stand` and `server` of `actingwatch status` say whether
    one does. Since 0.12.205 one that comes later than forty seconds after it was asked for does not stand,
    but each tick asks anew while the port is in the file. So before the port is set back run
    `--leave 5037` once more, and see who listens on 5037 at least a minute after the change. Where a gate
    does, run `--leave 5037` again and end the process it names, once its file is seen to be the
    installation's `tools\platform-tools\adb.exe`. A `config replace` while the Runtime runs
    comes to the same, except that the Runtime's first adb command may start the new server a moment
    before the gate ends the old one.
  - *From such a port to another one, or back to 5037*: `watchdog uninstall`; `down`; `--leave 5037`; end
    the process it names, once its file is seen to be the installation's `tools\platform-tools\adb.exe`;
    `config replace`; `watchdog install`; `up`. Without this the old server stays beside the new one,
    and back on 5037 the gate stays too, which nobody keeps then.
  - *An update with another `adb.exe`*, which cannot be replaced while it runs: the same up to the end of
    that process, then the update, `watchdog install` and `up`.
  - *Removing the installation*: the same up to the end of that process, then the folder.
  - *What `up` says at the end of the second and the third.* No adb server runs then, so its answer has
    `install_caveat_noted` with `install_caveat` `guard_failed` and the guard `adb`. That is expected
    and holds nothing up: the Runtime starts, and with it the gate and its server, or on 5037 the server
    alone, with the Runtime's first adb command, and the guard finds a server from then on. `actingctl
    install start` refuses there instead and takes `--ack-guard adb`. On another port than 5037, waiting
    for `stand` and `server` to be `held` before `up`, as in the first, avoids it.
- **Who connects** (rules since 0.12.203). The gate identifies the connecting process and its file
  when it takes the connection. In every mode it refuses an unidentified caller, uncertain job or
  server identity, and a connection back from the adb server itself. An adb must be the installed
  one, by resolved path **and** manifest SHA-256. Another adb fails even at the version query, even
  with identical bytes, a list entry or a loan. If the protected file cannot be verified, no adb
  passes. The protected adb needs no registration and keeps its usual device selection.
- **An external step** is identified by its running job. Only its live loan authorises the job's
  programs, including the protected adb, and only for the operations and device lent. Registering a
  runner directory or listing a program grants the job nothing. Its restrictions and the filtering
  of lists apply in every mode ([linear-steps.md](linear-steps.md), "The adb gate").
- **What nobody may**, the protected adb included, in every mode: what touches the whole server.
  That is ending it (`host:kill`), clearing every forward or connection (`host:killforward-all`,
  `host:disconnect:` without an address, `host:reconnect-offline`), and a forward, a removal of one
  or a `reverse` that names the server's port, or the gate's, however adb would read it. Every
  request of a connection is judged, the one behind a choice of a device as the first. No device's
  name hides one of these: what adb could not part into a device and a request counts as one. What a
  request is, the adb guard ([linear-steps.md](linear-steps.md), "The adb guard") judges by the same
  classification, `actingcommand_contract::adb_request`.
- **Direct clients** other than adb and outside an external job may ask device-independent questions
  such as `host:version`, `host:host-features` and `host:devices`. Every other request must identify
  one device, even for a listed client or with registration checking disabled. A choice by name
  takes effect only when the server accepts it. The next request is judged anew; an explicit target
  never falls back to the earlier choice. A missing or ambiguous target, including an automatic
  choice, is refused (`target_unknown`). The same applies to a forward unless its local end is
  free or belongs to the named device; removal requires that device to hold it.
- **Device registration.** A direct client on `allow` by both path and SHA-256 needs no ownership
  inquiry. For an unlisted client the gate checks the target against the Runtime's current Android
  handset and emulator bindings, including idle and paused instances. A free slot, an iOS device
  or a fixture claims no adb target. A valid `emulator-<n>` serial names console port `n` and
  matches the loopback adb endpoint on port `n + 1`. No port is inferred from an emulator index.
  Other serials are compared literally. `localhost`, `127.0.0.1` and `[::1]` with the same port
  denote one local endpoint. The Runtime reads its live bindings without
  contacting a device. A change to the list or a binding applies to subsequent requests on the same
  connection. It does not interrupt a service already handed to the device.
  Since 0.12.205 an emulator the Runtime cannot place now (its entry unresolved, another emulator under
  its number, its state unknown, or on without a port) leaves ownership unsettled only for a target
  that may be a port of this machine, and a phone on USB is judged as usual. Only a plain serial counts
  as no such port: every address does, also one elsewhere, and so do `emulator-<n>` and a name with
  a dot, as adb gives a device it found on the network.
  Since 0.12.205 a target with the port of a managed device and another host is unsettled too, whatever
  that host: its name may lead to the same machine, this one among them, and nothing here resolves it.
  One with a port no managed device has is unmanaged. adb takes a host's name without a port for its
  device of that host, so for a name without one the gate also looks at the real server's list and asks
  about each device there of that host; where the list does not come the request is refused
  (`target_unknown`).
- **Modes.** With `check_device_registration` on, an unlisted client reaches an unmanaged device.
  For a managed device, `enforce` refuses it (`not_listed`); `observe` lets it through and counts
  what would have been refused. If the Runtime cannot settle ownership, is absent or does not answer
  in time, **both refuse** (`registry_unavailable`). Setting `check_device_registration` to `false`
  skips only this inquiry. Mode `off` also skips it, counts only refusals and ends no adb server.
  Neither setting removes the gate or relaxes the caller, target, whole-server or loan restrictions.
- **What it keeps**: in memory alone, how often and when first and last which program asked which
  class of request, for a device or none, and what became of it. The first refusal of each program
  for each reason is one line on its standard error. It keeps 1000 rows and as many first refusals:
  what is new to full rows is counted together in one, a refusal that is new to full first ones is not
  said, and that a table is full is one line. Since 0.12.197 the first refusals and what the gate itself
  did wait there until a Runtime recorded them, a thousand at most; how many more there were, with every
  refusal that is new to full first ones, is counted as lost. Since 0.12.198 also, for a thousand programs
  at most, how often it ended an adb server of theirs on another port, and the last one; each of a program
  that is new to a full table is ended as well and counted as lost.
- **What it does not stop**: a program that looks for the real server's port, one that reaches a
  device without an adb server, a server another adb starts on a third port until the next look finds it,
  one the protected adb is told to start there, which it only tells, one of an adb under another name,
  a managed phone under the name or address it has on the network, where its debugging over Wi-Fi is on
  (only its serial on USB is registered), and a program that ends processes. It is no sandbox.

### What the Runtime records of the gate

Since 0.12.197, and only while the Runtime keeps a gate: with `adb_gate.server_port` 5037 it asks,
records and answers nothing of all this. Every ten seconds it asks the gate over its channel and
records what there is, each a `runtime.lifecycle_observed` record of the existing phase
`device_state_observed` under system links whose severity is its code's; none of it is a failure of the
Runtime's:

- `adb_gate_program_refused` (warning, also a line of the daemon's log): the first refusal of a program
  for a reason, with who it was, what it asked, why it was refused and the one adb that passes.
  For `not_listed`, the fact **`provider.adb_gate`** (below) gives `program` and `sha256` in the
  form an entry of `adb_gate.allow` takes. A ledger page shows the program, its
  digest and the adb in the `forensic` profile alone; `ui`, `normal`, `lab` and `verbose` show the code,
  the severity, the reason and the request. The same file from another place is not said once more.
- `adb_gate_refusals_counted`: how often a program was refused by now, for one that was refused again; at
  most one record an hour for each program and reason, the twenty that grew most apart and the others
  together. An hour after its start a Runtime records each count there is, also one the Runtime before it
  recorded. Under `observe` only requests let through instead of refused for `not_listed` go to
  `adb_gate_refusals_observed`; actual refusals still go to `adb_gate_refusals_counted`.
- `adb_gate_server_closed` (warning), each adb server the gate ended on 5037 and, since 0.12.198, the
  first one of each program on another port; `adb_gate_closes_counted` (since 0.12.198), how many of that
  program's it ended on other ports by now, for one that came back: at most one record an hour for each
  program, told by its adb's bytes wherever they lie, the twenty that grew most apart and the others
  together. The fact below has how many servers were ended and when the last one was, and, of the program
  whose was ended last on another port, where its adb lies, how many and on which port.
- `adb_gate_server_left` (warning, since 0.12.198), another program's it left on another port, once a day
  at most for each program and reason, while the fact below says for as long as it stands there.
- `adb_gate_server_started` and `adb_gate_server_taken_on`, the real server it started or found;
  `adb_gate_relieved`, the earlier gate whose place it took; `adb_gate_news_lost` (warning), how much it
  had no room to keep, when that is first heard of and at most once an hour from then on. Past a thousand
  programs, each new place of one that unpacks itself counted, that is where their refusals are seen, by
  their number alone, and `counts_incomplete` of the fact below says that the counts are not whole.
- `adb_gate_not_standing` and `adb_gate_server_unready` (warning), once each for as long as it lasts, when
  the gate has not answered, or been without its port or its server, for half a minute. **While the gate
  does not answer nothing it refuses is recorded: no record of a refusal then does not mean that none was
  refused.**
- `adb_gate_registry_unavailable` (warning, since 0.12.203) is recorded separately, at the first
  failure to open or keep the registration channel, once until reconnection. It names the trouble
  and, where available, the system error. The gate itself may still be listening. Right after an update
  `silent` may mean that the gate and the Runtime are of different versions, which do not understand each
  other on this channel: until the Runtime's own gate has taken the earlier one's place, every unlisted
  program is refused each device (`registry_unavailable`).

The run records `adb_gate_step_untold` (warning) under its own links. Since 0.12.203
`job_unnamed` means the Runtime could not obtain a job visible across sessions: the program is
not started (`external_run_spawn_failed`, stage `job`). With a machine-wide job, a failure to tell
the gate of the loan is a warning and the Runtime tries again while the step runs
([linear-steps.md](linear-steps.md), "The adb gate").

The gate says each thing until it is told that it is recorded, so what it did while no Runtime ran is
recorded by the next one, as long as that gate runs. A Runtime that ends between a record and telling
the gate so records it twice. How the gate stands and which twenty programs it refused last is the
runtime fact `provider.adb_gate` ([runtime-fact-store.md](runtime-fact-store.md)), the block `adb_gate` of
the Lab's `status`.

## The `store_foreground` section (STORE-FG-2)

STORE-FG-2 (Alice's ruling of 2026-10-29 10:1x: a client update comes only from the official app
store, as a pack of its own; her question 95, option A; design `rd-1029/design-store-fg.md`
§2.2): the store applications a store update package may tap in
([application-lifecycle.md](application-lifecycle.md), "Store foreground allowance"). A package
names the store its steps are written for (`control.json` `store_update.store_application_id`);
its run starts only while this list names that store.

| Key | Type | Default (`actingd.defaults.json`) | Settable |
|---|---|---|---|
| `store_foreground.allowed_application_ids` | list of 0 to 16 unique Android package names (two or more dot-separated segments, each a letter followed by letters, digits or `_`; at most 256 bytes) | `[]` (no store) | no (only a person widens it, in the configuration file) |

- **Read at start only.** No instruction changes the list (`ConfigureSettings` refuses it,
  `config_key_not_settable`), so no agent can widen it while the Runtime runs; the configuration
  file changes it, and the Runtime takes it at its next start. `actingd-config` revision 21
  ([component-interfaces.md](component-interfaces.md)) adds the section; a file that does not
  name it keeps its revision. The host reads the list in effect at each store run's start (until
  0.12.185 at each of its store taps too); the row is reported in `config.parameters.store_foreground`.
- **Refusal**, each `config_value_invalid` naming the key (`config_key`), at start and in
  `check-config`: a value that is no list, or an entry that is no string, `wrong_type`; more than
  16 entries or an entry that is no Android package name, `out_of_range`; an entry listed twice,
  or an entry equal to a configured instance's `application_id` (a game is never its own store),
  `section_check`.

## The `named_tap` section (removed)

Since 0.12.185 (`actingd-config` revision 64; the coordinator's rulings of 12-25 on the foreground
gate) no tap names a package and the section has no reader: a file that still names it, whatever
its members, is refused as an unknown member (`config_decode_failed`), by a start and by
`check-config`, so it comes out of the file before this version is installed.

## The `live_view` section (the console's live view, S2)

The bounds of the console's live views ([live-view.md](live-view.md); the coordinator's rulings of
12-20, items 7 and 9, and on S2, item 7); the code writes none of them. Since 0.12.182,
`actingd-config` revision 61: nine keys; a file that does not name the section keeps its revision.
Since 0.12.185 (S6, `actingd-config` revision 63; the coordinator's rulings of 12-20 on S6, items 3
and 4) five more, `display_stream.*`: the stream the Runtime manages for the views alone
([live-view.md](live-view.md), "The managed stream"); a file that does not name `display_stream`
keeps its revision. Since 0.12.206 (`actingd-config` revision 84) four more, `control.*`: how long a
window that took the device over keeps it, and how old a picture a person may act on
([live-view.md](live-view.md), "Window control"); a file that does not name `control` keeps its
revision. Revision 86 of the same release adds twelve to them, of control on the window's live video
itself ([live-view.md](live-view.md), "Control on the live video"): `control.presence_alone_ms` and
those that follow it in the table, but for the last, `control.press_margin_ms`, which is revision 88's.

| Key | Type | Default (`actingd.defaults.json`) | Settable |
|---|---|---|---|
| `live_view.max_streams` | integer `1..=16`: the views open at once, whatever their connection or device | `2` | yes |
| `live_view.original_max_edge` | integer `320..=4096`: the longest edge of an original view's picture | `2560` | yes |
| `live_view.fps_by_level.<level>` | integer `0..=60` for each of `normal`, `dispatch_paused`, `throttled`, `yield_requested`, `qos_reduced`, `suspended`, `shutdown_requested`: the most frames a second at that performance level (`normal`'s is the everyday bound; there is no other), so a cap below the request's rate has the reason `performance_level`; 0 pauses the view `host_busy` | `60`, `30`, `30`, `15`, `10`, `0`, `0` | yes |
| `live_view.display_stream.instances` | list of 0 to 64 unique application aliases: emulator devices for which an ordinary preview may request a stream; naming a handset or an unknown application does nothing and, since 0.12.190, gives a warning, `config_live_view_stream_instance_unusable`, in `check-config` and in the daemon's log, never a refusal | `[]` (no stream opened for ordinary previews) | yes |
| `live_view.display_stream.video_bit_rate` | integer `100000..=100000000`: the bits a second the stream's server encodes | `8000000` | yes |
| `live_view.display_stream.max_fps` | integer `1..=60`: the most frames a second it encodes | `60` | yes |
| `live_view.display_stream.retry_ms` | milliseconds `1000..=3600000`: how long after a stream that did not open or stopped by itself the next is tried, never before | `30000` | yes |
| `live_view.display_stream.linger_ms` | milliseconds `0..=600000`: how long ordinary previews keep the stream after they stop using it | `5000` | yes |
| `live_view.control.hold_ms` | milliseconds `60000..=1800000`: how long a window that takes the device over has it, from the grant and again from each renewal | `120000` | yes |
| `live_view.control.refreshes_alone_ms` | milliseconds `0..=3600000`: how long refreshes alone go on renewing that, counted from the grant or from the last gesture on a current picture; 0: they never do | `300000` | yes |
| `live_view.control.picture_max_age_ms` | milliseconds `500..=30000`: how old the picture of an emulator or an Android handset may be as the gesture on it starts | `3000` | yes |
| `live_view.control.ios_picture_max_age_ms` | milliseconds `4000..=60000`: how old an iPhone's picture may be as the finger lands on it; a gesture's command starts at least 3 seconds before that age, so nothing at or below 3 seconds could ever press | `10000` | yes |
| `live_view.control.presence_alone_ms` | milliseconds `0..=3600000`: how long the word that somebody is there (`presence`) goes on renewing the hold with no press, counted from the grant or from the last press; 0: it never does | `300000` | yes |
| `live_view.control.video_max_lag_ms` | milliseconds `200..=30000`: the longest the device's screen may have been another one than the frame pressed on as the gesture began, and the furthest the video may be behind the device; a press past it is refused | `3000` | yes |
| `live_view.control.video_quiet_ms` | milliseconds `200..=30000`: the longest the video must have sent nothing before the lag of the last picture, which the screen stands still on, counts no more; one that came late by less waits only as long as it was late | `3000` | yes |
| `live_view.control.video_lag_window_ms` | milliseconds `10000..=3600000`: how far back the fastest picture is looked for from which the lag of the others is counted | `600000` | yes |
| `live_view.control.changed_gesture_max_ms` | milliseconds `0..=60000`: the longest gesture still played on a screen that changed since the frame it was made on; while the screen did not change there is no such bound | `3000` | yes |
| `live_view.control.picture_keep_ms` | milliseconds `0..=10000`: for how long after it left the window a frame of the video is kept for the picture of a press; 0 keeps the newest alone | `3000` | yes |
| `live_view.control.picture_fine_ms` | milliseconds `0..=3000`: for how much of that time the frames are kept close together | `600` | yes |
| `live_view.control.picture_fine_step_ms` | milliseconds `10..=1000`: how far apart they lie in that time | `50` | yes |
| `live_view.control.picture_coarse_step_ms` | milliseconds `20..=2000`: how far apart they lie before it | `200` | yes |
| `live_view.control.picture_after_ms` | milliseconds `0..=5000`: how long after a press the picture after it is taken; 0 takes none | `400` | yes |
| `live_view.control.picture_queue_max` | integer `1..=32`: the most pictures of presses that wait to be stored, of all windows together; the windows opened with different values go by the one pressed on last | `8` | yes |
| `live_view.control.picture_stop_within_ms` | milliseconds `0..=9000`: how long the Runtime's stop goes on storing them; what is left then is recorded as not stored | `5000` | yes |
| `live_view.control.press_margin_ms` | milliseconds `3000..=10000`: how much longer than its gesture a press on the live video keeps the window's lease at least, for what comes before the finger and for the answer (below); 30 000 less this is what a gesture has to stay under (`live_view_control_gesture_outlasts_window`) | `5000` | yes |

- A read-only video window (`OpenLiveView.request.window_for`, `runtime-client` 47) asks for
  a stream independently of `instances`. It shares the device's stream and does not start or
  extend an ordinary preview's `linger_ms`. No new configuration key is needed.
- **`control.hold_ms` is a lease of the scheduler**, whose own `scheduler.lease_ttl_ms` stays as it
  is: besides its range it is above `scheduler.maximum_client_heartbeat_interval_ms` and at most
  1 800 seconds plus that interval, as `recovery_ladder.hold.claim_ttl_ms` is, or it is refused
  `section_check`. A refresh or a gesture renews only once less than half of it is left, so what is
  started then has to end within half of it. Hence its least, a minute: an iPhone's first refresh also
  looks for the phone and at its screen, and a ledger that is slow to take the records of a grant or a
  hand-over must not outlast the lease they are about. Half of that least is as long as a window's
  longest lease, so a press that its window lasts for has the time of the hold as well.
- **What `control.press_margin_ms` has to hold**, all of it between the moment the press is let through
  and the console's next renewal: the wait for another work that is taking a picture of the same device,
  which lasts as long as that capture does; the ledger's records of the input, before the finger and
  behind it, which a slow disk makes long; **a handset's touch opened again after it rested for 9 s**,
  some 1.6 s as a rule and up to 10 s before it is given up; an emulator's wait for its vendor's library,
  short as a rule; and the answer itself. Where it is not enough before the finger, the press is refused
  `live_view_control_time_ran_out` and the window keeps the device. Hence its least, 3 s: with one of a
  second a long press on a handset could hardly ever be made after a rest.
- **The frames kept** (`control.picture_keep_ms`, `picture_fine_ms`, `picture_fine_step_ms`,
  `picture_coarse_step_ms`) are 120 a window at most, or `picture_keep_ms` is refused
  `section_check`: the fine time divided by its step, the rest of the time by the other, each rounded
  up, and three. Each is a whole picture of the video in memory, 1.4 MB at 1280 x 720 and 5 MB at
  2800 x 1272, and only while a window holds the device on its video; the defaults keep 27.
- **Read at each `OpenLiveView`**: a view keeps the values it opened with, for every takeover of it
  too; an instruction applies to the views opened after it. A managed stream is opened with the
  values of the view that had it opened, and shared as it is by the device's other views. No
  per-instance form; console tier `hidden`; the rows are reported in `config.parameters.live_view`.
- **Refusal**: a value of another type, `wrong_type`; one past its range, `out_of_range`; of the
  list, an entry that is no string `wrong_type`, more than 64 entries or one that is no alias
  `out_of_range`, one listed twice `section_check`; each `config_value_invalid` naming the key.

## The `agent_wake` section (Workflow #432 AGT-1a)

[agent-wake.md](agent-wake.md) is the section's contract: its 19 keys, its ranges and its refusals.
Every row's default is `none`, so the section is whole or absent: neither code nor the defaults file
holds a value of it, a file that does not name it reports no row, and `ConfigureSettings` then
answers `config_key_unknown`. Settable, read at the next use: every key but `body.dir` and
`delivery.queue_capacity`, which the assembly reads once. A broken rule is
`agent_wake_config_invalid` (`config_key`, `config_value_problem`) at start and in `check-config`,
and `config_value_invalid` with the same key and problem through an instruction. The rows are
reported in `config.parameters.agent_wake`, and the keys are `hidden` in the console's tiers.
`actingd-config` revision 25 (Workflow #432 AGT-2b, 0.12.38) adds a rule's `on.at_minute_of_day` and
`on.utc_offset_minutes`, the time of a `daily_summary` rule, inside the list `agent_wake.rules`; no
key is added. Revision 82 (#285 S12, 0.12.205) adds the word `storage_low` to a rule's `on.kinds`; no
key is added. Revision 83 (since 0.12.205) adds nine words of a rule's `on.kinds` there, the kinds of
what went wrong; no key and no default is added.
- The Runtime compares package ids for equality only; no store is named in code, defaults or
  tests. The operator adds the official store's package id once Alice confirmed it (question 95).

## Backends (#402 HS-1)

#402 HS-1 ([v012-register.md](v012-register.md) §1.267; design HS-M §2.1; since 0.12.39). Each
device instance's `instance.<instance id>.touch_backend` and `.capture_backend` (Key table, above)
pass a whole-instance check, part of the per-instance section's, at start and in `check-config`
over the file layer and after every instruction over the values in effect:

| Rule | Refusal (`config_value_invalid`, `config_value_problem`) | Key named |
|---|---|---|
| each backend is one the instance's kind of device has: an emulator (an entry without `device`, or `device.kind` `emulator`) has every touch backend and every capture backend but `acipb`, `scrcpy` included since 0.12.170 (#402 SCRCPY-EMU, `actingd-config` 52; an explicit choice only, as on a handset); a handset (`instance.<instance id>.device_kind` `handset`) has no `nemu_ipc` and no `droidcast_raw`, and `acipb` touch and capture (Workflow #515 ACIPB-WIRE, `actingd-config` 55; an explicit choice only, with no pairing rule; [device-binding.md](device-binding.md), "The ACIPB backends"); a fixture, the instance whose file layer names neither backend, has none | `backend_kind_unsupported` | the backend's key |
| touch `nemu_ipc` is only beside capture `nemu_ipc` (the other way round is free: Nemu capture beside any touch backend is today's production) | `backend_pair_required` | the touch key |

The kinds' backends are the device layer's (`TouchBackendChoice::allowed_on`,
`CaptureBackendChoice::allowed_on`, the rule actingd's device check applies to the file,
[device-binding.md](device-binding.md)); the host fills them into the check context. actingd
refuses a file that breaks either rule earlier, with its own codes (`device_config_invalid`,
`backend_kind_unsupported`; `nemu_input_requires_paired_capture`), so at start the check is a second
line, and the first one an instruction meets (#402 HS-2, since 0.12.39: both keys are settable).
Through an instruction a `backend_pair_required` refusal carries the registry's own code,
`nemu_input_requires_paired_capture`, as its `caused_by`.

The `scrcpy` capture backend's server (Workflow #402 SCRCPY-STILL, since 0.12.170) has its
control channel open for one message only, the video reset of a capture on a still screen
([backend-open-observation.md](backend-open-observation.md), "Stream backends and frame
freshness"): it never sends a touch, key, text, clipboard, rotation or power message, so touch
stays on the instance's `touch_backend`, and what the device sends on the channel is read and
dropped. The server is started with `cleanup=true`: once it runs, it deletes the file pushed to
the device, so no file stays there; every option its clean-up would restore stays off, so the
clean-up changes nothing else on the device.

## Switching an instance's backends (#402 HS-2)

#402 HS-2 ([v012-register.md](v012-register.md) §1.270; design HS-M §2.2, §3, §8; since 0.12.39).
A `ConfigureSettings` whose changes name an instance's backend keys (only that instance's, one or
both: `backend_switch_not_alone` otherwise) and leave its backends in effect other than they are
switches the instance's device backends before it commits. One that leaves both as they are (a
clear back to the same values) commits at once, as any other change. A configuration file that
changes them is another way (since 0.12.197): it needs the instance paused, not its emulator running,
and opens nothing ([runtime-interface.md](runtime-interface.md), "A change of an entry").

**The boundary.** Only a free instance switches. The switch is an operator claim of its own kind,
`backend_switch` (`vocab:claim_kind`), in the instance's one queue: it waits at most
`CONNECTION_PREPARATION_CLAIM_WAIT_MS` (3 s, the contract constant a self-check's claim waits;
no key). A run (a scheduled run, a startup package, a direct run, including one that stands between
two of its steps), a recovery ladder, a client's lease, a Lab operation, a self-check or an emulator
control that holds the instance longer refuses it; the switch is never deferred. An instance pause
is a boundary: the claim passes the paused instance's closed gate, so a person who wants to switch
mid-task pauses the instance, lets it drain, switches, and resumes it (the resume's reconnect
self-checks the new backends once more). Between two Lab operations is a boundary too; a frame the
Lab held from the old session is no longer committed, so the Lab observes again (#402 HS-L: the Lab
keeps no Runtime frame between two commands, every online `do` observes the instance before it
presses, and an input that still names a frame of the closed session is refused
`input_frame_unavailable`).

**The steps.** (1) The request is checked under the settings' gate, as every `ConfigureSettings`
is (the version, the keys, the values, the instance's backend check), and the gate is left. (2) The
claim. (3) Under the instance's admission guard, without the settings' gate (a status read is not
blocked): the control gates (a player's hold, a #403 fence a switch does not remedy, a pending
endpoint or an unbound handset; the first two are also read before the claim, which then is not
taken); the instance's kept session closes through the fenced close path; the registration takes
the new backends with
its own checks (both explicit, one target, Nemu touch only beside Nemu capture) and recomputes the
instance's capability table, merged with the provider's rows; a connection preparation on the
switch's key opens and self-checks them, reading the emulator status first, as a self-check does,
but its failure starts no recovery ladder. (4) Passed: under the settings' gate the changes apply
again over the configuration in effect (no version is compared: the instance's backend keys change
only under the switch's claim, and every other key keeps its value), then `host.config_overrides`,
`config.parameters.instance.<instance id>`, `device.backend_switched`
([backend-open-observation.md](backend-open-observation.md)) and `command.validated` are recorded,
the values take effect and the receipt is Completed with the new `config_version`. The kept session
follows the multi-Nemu gate as after every preparation. (5) Failed, or the ledger refused
`host.config_overrides`: the candidate's session closes, the registration takes the previous
backends, and they are prepared again as a self-check is (that preparation may start a ladder,
which the switch's key goes to); the request is refused. Nothing of a refused switch is committed:
no `host.config_overrides` row and no `device.backend_switched`; its opens are recorded as every
open is.

**The refusals.** `backend_switch_refused` (error, owner `runtime-host`; values `alias`,
`backend_switch_problem`), its cause as its `caused_by`:

| `backend_switch_problem` | When | Cause | Receipt |
|---|---|---|---|
| `instance_busy` | the claim was not granted within its wait | `lease_queue_expired` (`holder_kind`, `timeout_ms`) | Denied |
| `player_held` | a player holds the instance | `player_hold_active` | Denied |
| `instance_fenced` | a #403 fence holds it (a self-check lifts it) whose cause a switch does not remedy: since 0.12.40 (#402 HS-5c) a fence its own backend open caused lets the switch through ("A fence a switch remedies" below); also a kept session whose close the fence then took | `instance_resources_fenced` | Denied (Failed for the close) |
| `endpoint_unavailable` | its endpoint is pending (the emulator is stopped) or its handset is not bound | — | Denied |
| `open_failed` | the new backends did not open or failed their self-check; the previous ones are back | the failing step's code (`input_backend_open_failed`, `capture_backend_open_failed` with `capture_open_cause`, `paired_backend_open_failed`, a check or close code; #402 HS-3: a paired open that resolved no Nemu application index has `nemu_app_index_missing` with `nemu_app_index_problem` as its own cause, [device-binding.md](device-binding.md), "Backends") | Failed |
| `restore_failed` | the new backends failed and the previous ones did not open again: the instance is unavailable (its failed self-check withholds it), no other instance is touched (#419) | both failures, the candidate's then the restore's | Failed |

A refused `host.config_overrides` keeps its own refusal, `host_config_overrides_persist_failed`
(Failed), after the device's restore; a restore that failed then is its `note`. A value, a kind, a
pair or a mix of keys stays `config_value_invalid` (Denied). Each refusal is the command's
`command.rejected` and nothing else is recorded but the opens it made.

**A fence a switch remedies** (#402 HS-5c, [v012-register.md](v012-register.md) §1.278; design
HS-5 §4.5; since 0.12.40). A #403 fence whose cause (`resource_fence.cause`) is the
instance's own backend open that failed, `input_backend_open_failed`,
`capture_backend_open_failed` or `paired_backend_open_failed`, in any stage, lets the switch
through at both reads of the control gates: other backends are its remedy (a person clears the
keys back to the file's backends, or names others). The switch then runs its steps as on a free
instance; a recovery ladder that holds the instance still makes its claim wait and refuse
(`instance_busy`). The candidate's passing self-check lifts the fence on its way, as every
passing preparation does ([emulator-control.md](emulator-control.md), "Resource fence": one
`resource_fence_lifted` of `instance_resources_fence_lifted`, carrying the switch's request and
naming the candidate's preparation), which ends a wait for a person, before the commit. A failed
candidate restores the previous backends as above: their passing self-check lifts the fence too
(`open_failed`); a restore that fails as well (`restore_failed`) leaves the fence, its wait for a
person, its rechecks so far and the next one's time as they were. A refused `host.config_overrides`
after a lift restores the previous backends as above and does not fence the instance again (only
new unconfirmed resources would). Every other cause still refuses the switch
(`instance_fenced`), because other backends do not remedy it: an input contact left unconfirmed,
an adb child or pipe left unconfirmed (every backend shares adb), the application backend, a
session that died twice, a failed capture operation (`capture_backend_operation_failed`), any
other contained failure. No code, key, word or member is new.

**The wait.** A client waits `BACKEND_SWITCH_WAIT_MS` plus its IO margin for the receipt of a
`ConfigureSettings` that names a backend key (`runtime-client`'s receipt wait;
`actingcommand_contract::is_instance_backend_key`). Every other `ConfigureSettings` answers at once.
The contract constant is the switch's worst case, the bounds of its steps in their order (#402
HS-2b, [v012-register.md](v012-register.md) §1.274): the claim (`CONNECTION_PREPARATION_CLAIM_WAIT_MS`,
3 s), the kept session's close (`PLAYER_HOLD_CLOSE_ALLOWANCE_MS`, 30 s: no source bounds a session
close, and this is the contract's allowance for one), the candidate's preparation
(`CONNECTION_PREPARATION_WAIT_MS`, 30 s), the commit's ledger write (its `host.config_overrides`
record, one writer reply at the default of `ledger_observer.writer_reply_timeout_ms`,
`LEDGER_WRITER_REPLY_WAIT_MS`, 10 s), the candidate's close (30 s) and the restore's preparation
(30 s): 133 s. A commit whose record is written writes three more records and restores nothing,
which the last two terms exceed.

**A lost receipt.** A client whose wait ran out (`runtime_receipt_timeout`) holds an unconfirmed
result, never "not applied": the switch may still be running, or may have committed after the
client stopped waiting (`config_version` moves only at the commit). Before it sends the change
again it re-reads the settings' `config_version` (`RuntimeFactSnapshot`) and the instance's
`activity` in `Status` (a switch shows as a `selfcheck` with the request's `request_id` while it
runs): a moved version with the requested backends in effect is the switch applied, and an
activity of the request is a switch still running, read again later. A Runtime whose writer reply
limit is configured above its default, or a close slower than its allowance, can outlast the wait;
the rule covers it.

**The restore at start** (design HS-M §3.8). After the instruction values are restored (an
instance's restored backends that break its backend check with this start's file layer are dropped
together, "Restore at start" below), the start writes each instance's backends in effect into the
registry when they differ from its registration, before any instance is prepared; no session exists
yet, so no device is touched. A restored backend that does not open leaves its instance unavailable
(its start self-check failed) and is never replaced by the file's: a person clears the keys
(`config clear`), which is itself a switch. A registration that refuses backends the configuration's
check passed is an internal invariant: the start fails, as for a registration it refuses from the
file.

**Channels.** The Lab's `config set instance.<id>.touch_backend=… instance.<id>.capture_backend=…`
and `config clear` (the command line); MCP `ac_config_set` (the Lab's MCP server has no tiers; the
first MCP server's operator tier for a backend key and its refusal `tier_not_enabled` are retired
with it since 0.12.168, Workflow #434 LAB-7); the console's
settings page ("The console's device backends group" below); the Lab's `session backend` (HS-L,
below). There is one state per instance: no backend holds for a Lab session only.

**The Lab** (#402 HS-L, [v012-register.md](v012-register.md) §1.275; design HS-M §2.2 and §7 row
HS-L; since 0.12.40). `actinglab --instance <alias> session backend [--touch <name>]
[--capture <name>] [--clear]` takes the instance's id from the Runtime's `Status` (an alias it does
not register is `instance_not_found`) and sends one `ConfigureSettings` on the `lab` channel, with
`via` when MCP or the console forwarded the work (actinglab's `--via`,
[runtime-interface.md](runtime-interface.md), "Binding"): `--touch` and `--capture` name
`instance.<instance id>.touch_backend` and `.capture_backend` with the given names (both in the one
request when both are given), `--clear` names both without a value, back to the file's values, which
is itself a switch, and takes neither of the others. The request carries no `expected_version`, as
`config set`'s does not. The receipt wait is the one `runtime-client`'s `configure_settings` takes
for a backend key ("The wait" above); the Lab computes none of its own. Each option is given at most
once; the names are the Runtime's to judge. A completed switch answers `{instance, instance_id,
settings, config_version}` (`settings` the receipt's, each changed key in effect with its source). A
refusal with a receipt is the command's failure with the receipt's top code as its `code` (exit 2
for `config_value_invalid`, `config_key_unknown` and `config_key_not_settable`, exit 4 otherwise),
`details` `{instance, outcome, config_key?, config_value_problem?, backend_switch_problem?,
receipt_state, runtime_outcome}` (`runtime_outcome` the whole outcome with its causes); a failure
without a receipt is reported as every Runtime-backed Lab command reports it (`runtime_not_running`,
`device_error`). `--dry-run` refuses it (`dry_run_unsupported`) before any connection. No MCP tool
forwards it. The Lab's instance listing, `session instance list` and
`session instance registry`, gains the column `runtime_backends`, read from the Runtime (`Status` and
`RuntimeFactSnapshot`'s `config.parameters.instance.<instance id>`), never from the Lab's file: per listed
instance whose id is a registered alias `{registered: true, instance_id, touch_backend,
capture_backend}`, each `{value, source}` or null when the Runtime reports no row of the key;
`{registered: false}` otherwise; and beside the list `runtime_backends_read`, `{read: true,
config_version}` or, when the Runtime could not be read, `{read: false, error: {code, message}}`
with every column null. The file's own columns (`capture_backend`, the registry's `effective`) are
unchanged.

## Starting an instance's emulator (#429 R-3)

Workflow #429 R-3 ([v012-register.md](v012-register.md) §1.272; board #429 row R-3, 「`start_emulator`
在线修改」; Alice's ruling 117 A of 10-31; since 0.12.39). `instance.<instance id>.start_emulator`
(boolean, Key table above) is settable while the Runtime runs: whether the Runtime starts the
instance's stopped emulator by itself and starts it again when it stops. The console's rescue bar
turns it on and off (UI-3e1-b, its automatic rules).

**The whole-instance check.** `true` in effect is allowed only on an instance whose emulator the
Runtime can start: a registered physical instance bound by discovery (`instance_index` or
`instance_name`, pending or bound), as the host's registry holds it and fills it into the check
context. Any other instance (a fixture, a handset, an instance bound by its port) is refused,
`config_value_invalid` (`config_value_problem` `discovery_binding_required`, `config_key` the
instance's key), at start over the file layer and after every instruction over the values in
effect; `false`, and no value, pass on every instance. actingd refuses the same file value
earlier with its own code (`start_emulator_requires_discovery_binding`,
[actingd-check-config.md](actingd-check-config.md)), so at start the check is a second line, and
the first one an instruction meets. The idle section's rule still holds: an instance whose
`idle.action` in effect is `stop_emulator` needs `start_emulator` `true` (`section_check`), so a
request that turns it off there changes the action too.

**What reads it.** Every automatic emulator start reads the value in effect at its next decision,
never a copy taken at the start ([emulator-control.md](emulator-control.md)):

| Consumer | Decision |
|---|---|
| the configured start at daemon start | claims the instances it is on for at that start (the file's value or a restored instruction's) |
| the emulator watch's restart (R3) | requests a restart, at each poll, only for an instance it is on for; observes every other one (R4) |
| IDLE-1's wake after `stop_emulator` | starts the emulator only while it is on; off, the wake starts and queues nothing, one `emulator_autostart_skipped` (`skip_reason` `start_emulator_off`, `idle_action` `stop_emulator`) says so, and the woken instance is active again once it is free, its emulator left as it is |
| each of their claims | reads it once more on its key, after the pause, up to just before the Start: off, it releases the key and starts nothing (`emulator_autostart_skipped`, `skip_reason` `start_emulator_off`; the watch's request leaves its bound, an idle wake's is spent) |

A change takes effect at the consumer's next decision: setting or clearing the key starts and
stops nothing by itself, and a running emulator is never stopped because the key turned off.
The emulator watch's recognition of a running emulator (EMU-BIND) reads no `start_emulator`, as
before. An instance turned on by an instruction takes its turn after those the file turned on
(the configured ones in configuration order, then the others by alias).

**Pauses (Alice's ruling 117 A).** While the instance's own scheduling pause holds it, in any
stage, or (#480 PG-1, since 0.12.72) the global pause does, no automatic start launches its
emulator, whatever the key says, and the pause is asked
again on every claim's key just before the Start (PAUSE-AUTO, `automatic_start_hold`, the one
place R-7b extends with the player hold; [emulator-control.md](emulator-control.md), "Pauses
(PAUSE-AUTO)"). An explicit emulator control (a person, an agent, Lab) asks neither.

**Restore.** As every instance key ("Restore at start" below), re-checked against this start's
instances.

**Channels.** The Lab's `config set instance.<id>.start_emulator=true|false` and `config clear`;
MCP `ac_config_set` (observer tier, as every key but the backends); the console. Tier `daily`
("Console tiers" below). No `actingd-config` step: the entry's member is unchanged, and an
instruction row is no file shape.

## Device groups (Workflow #437 MAPP; MAPP-1 built, register §1.328)

The contract is [device-group.md](device-group.md). What it changes in this mechanism (the
switch cooldown is MAPP-2's, not built yet):

- **The entry's member `device_group`** (`actingd-config` 29, in force from Runtime 0.12.56) is a
  file member read at assembly and not settable. The manifest reports it as the row
  `instance.<instance id>.device_group` (section `instance`, not settable, read at assembly), only
  for an entry that names it; so it is a row of the key table (`device_group::ROW`, default none,
  `NotSettable::ReadAtAssembly`), as `device_kind` is, because every manifest row is one. Its
  console tier is `hidden` (`advanced` holds its eight keys; how the console shows a group is the
  console slice's). A value that is not a name of 1 to 64 bytes under the alias rules is refused
  at assembly, first of the group checks (`device_group_config_invalid`, `config_key`
  `device_group`, `name_invalid`; MAPP-1).
- **Keys a member of a group of several may not turn on**, refused at assembly
  (`device_group_config_invalid`, `device_action_unsupported`; MAPP-1):
  `instance.<id>.start_emulator` `true`; `idle.action` in effect other than `none` and (Workflow
  #526 A3a, `actingd-config` revision 58) `return_home`, the instance's or the section's (the
  defaults file's `close_app` included, so a member names `none` or `return_home`); and a ladder
  profile in effect whose rungs hold `emulator_restart` (the member's `recovery_ladder_profile`,
  else its kind's profile, else the section's `rungs`). A conflicting setting is refused, never
  overridden. MAPP-1 adds to the defaults file's `recovery_ladder.profiles` the profile
  `without_emulator_restart` (`return_home`, `application_restart`) for members to name (a value of
  the existing key).
- **Instructions.** The whole-instance check applies the same rule to the values in effect, so an
  instruction that would break it is `config_value_invalid` with `config_value_problem`
  `section_check` on the key, and the configuration in effect stays (MAPP-1,
  `EffectiveConfig::device_action_in_effect`). The key the refusal names is the one whose value
  turns the action on: `instance.<id>.start_emulator`, `instance.<id>.idle.action`, the section's
  `idle.action` while a member takes it, `instance.<id>.recovery_ladder_profile` (also when a
  change of `recovery_ladder.profiles` puts `emulator_restart` into the profile it names), and
  `recovery_ladder.kind_profiles` or `recovery_ladder.rungs` where a member climbs by them. The same
  check, in the file and with an instruction alike, refuses a second member whose
  `instance.<id>.idle.rest_device_here` is `true` (Workflow #526 rest here, "The member a device rests
  on"), on that member's key in the order of `instances`. At a start whose file rests the device on
  another member, the instruction values of this key of the group are dropped
  (`config_override_dropped`) and no other. It refuses the one member too while
  `device_state.in_use_gate` is `true`; at a start whose file turned that key on the member's
  instruction value is dropped, and at one whose file rests the device there that key's.
- **Until the slice "order within one device"**, every group of several is refused at assembly
  (`device_group_config_invalid`, `config_key` `device_group`, `several_members_unsupported`;
  MAPP-1), after the rules above; a group of one is accepted
  ([device-group.md](device-group.md), "The configuration form" and "Release"), and (Workflow #479
  G7, since 0.12.116) so is a group of handsets all bound to one iOS device.
- **The switch cooldown** (MAPP-2): `scheduling.device_group.switch_failure_cooldown_ms`
  (proposed), milliseconds `1..=3600000`, default `300000`, a member of the `scheduling` section
  (planned: it comes with MAPP-2 and takes the next free revision of `actingd-config`; 0.12.56
  ships revision 29 without it), settable, default `file`, read at every policy cycle. After a
  failed switch (`application_switch_failed`) the member's candidates are deferred for that long
  with `dispatch_instance_cooldown`, as during a takeover cooldown, while the other members go on;
  a change applies to cooldowns that start after it. No per-instance or per-group form
  ([device-group.md](device-group.md), "The switch before a run").
- **The default queue wait** (ORD-1c, built in 0.12.60, `actingd-config` revision 32):
  `scheduling.device_group.max_queue_wait_ms`, milliseconds `60000..=86400000`, default
  `1800000`, the second member of the section's `device_group`, settable, default `file`, read at
  every policy cycle of a host with a device of several: the limit of a member's task that
  declares no `max_queue_wait_ms` in the order within one device. No per-instance or per-group form
  ([device-group.md](device-group.md), "The member in front").
- **A group of one is unchanged:** none of these rules applies to it but the name's, and no key of
  today changes for it. The switch cooldown's key and (ORD-1c) the default queue wait's key are
  each one more row of the `scheduling` section on every root, in the manifest and in
  `config.parameters.scheduling`, which a group of one never meets: it makes no switch and has no
  order within one device. The default of `recovery_ladder.profiles` gains
  `without_emulator_restart`: on a root that leaves the key at its default, the row's value, the
  program fact `config.parameters.recovery_ladder` and the ladder's `config_digest` change, and
  nothing climbs by the profile unless an entry names it ([device-group.md](device-group.md), "A
  group of one is today").

## An entry that starts paused (Workflow #453 S2, since 0.12.60)

`instance.<instance id>.start_paused`, in the file the `instances[]` entry's optional boolean
member `start_paused` (`actingd-config` revision 31, [component-interfaces.md](component-interfaces.md);
[v012-register.md](v012-register.md) §1.362). Absent is `false`. `true` asks the Runtime to hold
the instance with the instance pause `instance.added` at the first start that sees the entry, once
([scheduling-pause.md](scheduling-pause.md), "Pauses held at a first start"): the start records the
entry's instance id in the tagged runtime fact `host.start_pause_applied`
([runtime-fact-store.md](runtime-fact-store.md)), and no later start holds it again, so the member
may stay in the file after a person resumed the instance. An instance a pause of another reason
holds at that start keeps that pause; the member is applied when that pause is released, which
holds the instance with `instance.added` instead (fix 1). An instance id removed from the
configuration loses its row at the next record of the fact, so if it comes back with the member it
is held again. Workflow #513 B1-1b: an instance added while the Runtime runs
(`ApplyInstanceChange`, [runtime-interface.md](runtime-interface.md)) is seen first by that apply,
which holds it so and records its row as the start does; the apply refuses an added entry the rule
would not hold (`unsupported_change`). Workflow #513 B1-3a: an instance removed while the Runtime
runs keeps its row, as across a start of the file without it, until the fact's next record drops
it; the apply does not record the fact again (the coordinator's ruling 76), only forgets the
rule's memory of the id: recording it again would make a start after a removal that stopped
halfway differ from a start after the completed one.

- **The key** is a row of the key table (`instance::ROWS`, `START_PAUSED`): boolean, no default
  (no row for an entry that does not name it), `NotSettable::ReadAtAssembly`, console tier
  `hidden`. The manifest and check-config report it as every instance key, only for an entry that
  names it, so a configuration without the member renders the rows, and `config.parameters`
  records the facts, it rendered and recorded before. An instruction is refused
  (`config_key_not_settable`): it takes effect at the next start only, through the file.
- **A non-boolean** is refused as the entry's other members are: the entry does not decode
  (`config_decode_failed`), at a start and in check-config alike.
- **The installer** writes it on an instance it adds while the Runtime is stopped: the Lab's
  rescue module's `instance add` with no Runtime answering (Workflow #453 S3, since 0.12.60;
  [install-cli.md](install-cli.md), "Instances, the first slice", "While the Runtime is stopped"),
  on the new entry only. Nothing else in this repository writes it.
- **The tag list.** `host.start_pause_applied` is in the default of
  `ledger_observer.tag.workbench_patterns`. Today's start replays the program facts from the latest
  snapshot and every later record whatever the tags, so it reads the fact with or without the key
  in the list; the list decides only the fact's index row and whether its record is written
  synchronously. The default holds the key because the rule for program state is tagged records
  and a later ledger change is to load a start's program facts by tag. A configuration that names
  its own list and leaves the key out is therefore noted by check-config, only for a configuration
  with such an entry, with the warning `ledger_tag_key_unclassified` (`fact_key`
  `host.start_pause_applied`), the ledger's code for a workbench key that no tag list classifies;
  it stays a note.
- **Older Runtimes** refuse a file that names it (the entry denies unknown members): remove the
  member before going back below 0.12.60.

## Template allowance (#479 TPL-ALLOW, since 0.12.116)

`instance.<instance id>.execution.template_allowance_milli`, in the file the `instances[]` entry's
member `execution.template_allowance_milli` (`actingd-config` revision 40,
[component-interfaces.md](component-interfaces.md)): the instance's template score allowance, in
thousandths of a normalized score. A package's templates and thresholds are recorded on frames of
its base; a device whose frames are brought to the base by a pure scale scores the same element a
few thousandths lower, so a threshold set tight to the base fails there. The allowance is that
device's measure, which a person or the resource side sets; the Runtime never derives one from a
frame's size, and no package changes.

- **The key** is a row of the key table (`execution::INSTANCE_TEMPLATE_ALLOWANCE_ROW`): integer,
  range `0..=80`, the schema's only bound; no default row (an instance whose entry names none and
  no instruction sets has none, 0), settable (an instruction sets it over no base, and clearing it
  leaves none), no section key, console tier `hidden`. A value outside the range is
  `config_value_invalid` (`out_of_range`, `range_min` 0 and `range_max` 80) for the key, another
  type `wrong_type`, at a start, in check-config and in an instruction. A configuration without it
  renders the rows, and `config.parameters` records the facts, it rendered and recorded before; the
  instance's row in `config` (`ac_config`) shows the allowance in effect, and an instance without a
  row has none.
- **What it changes.** The host reads it whenever it prepares a package or an observation for the
  instance (a run's package, its prerequisite and recovery layers, a standard pack's feature,
  handler and navigation packages, a recovery ladder's packages, a Lab operation and a live
  observation), so an instruction takes effect at the instance's next run. Every template
  comparison of the instance's frames then takes one bar, the declared threshold less the
  allowance, never below 0 (`TemplateAllowance::bar`): a page's `required`, `any_of`, `optional`
  and `forbidden` targets, a check's members, an operation's guard (`verify_template`, a check, a
  located text's anchor), an `expect_after`'s targets, the waits and the scans: a candidate
  layout's anchor, its features read at an offset and its pool's colour verdicts, and the anchor of
  a relative OCR region. A forbidden mark that reaches only the lowered bar counts as present, as
  the same element on such a frame scores low either way. Colour, OCR, NN, colour digest and frame
  change are no template comparisons and keep their own limits, as do an identity mapping's own
  `minimum_score_milli` and margins over a pool's scores.
- **Evidence.** A template evaluation under an allowance above 0 carries `allowance`
  `{allowance_milli, reached}`, `reached` `threshold` (the declared threshold reached), `allowance`
  (only the lowered bar: a required mark seen, a forbidden mark counted present, by the allowance
  alone) or `neither`; its `threshold` stays the declared one. The task diagnostics' template row
  and an OCR anchor's evidence carry it ([task-diagnostic-stream.md](task-diagnostic-stream.md);
  `ledger` revision 12); without an allowance no record changes.
- **Offline.** `actinglab detect-page` and `layout probe` (MCP `ac_detect_page`,
  `ac_layout_probe`) take `--template-allowance-milli <n>`, the same allowance, so a saved frame of
  the instance answers what its runs see; their answers mark a comparison made under it the same
  way (`template.allowance`, a probed mark's `allowance`). #479 TPL-OFFLINE (0.12.120): so do
  `recognize`, `current-page`, `is-visible`, `tap-target` and `navigate`, and the `--scene` paths
  of `observe`, `do`, `ensure` and `wait` (MCP members `template_allowance_milli`; a `--capture`
  path refuses it, `conflicting`), each judging by the evaluator's own rule a run takes. The value
  is held to this key's range (`validation_failed`, `out_of_range` with `range_min` and
  `range_max`), and an answer given it carries `template_allowance_milli`; without it every answer
  is as before.
- **Live.** #479 TPL-LIVE (0.12.121): the Lab's forms that take an instance's frames through the
  Runtime and judge its templates on the Lab's side, `do --capture --dry-run`, `ensure --capture`
  (planned or pressed), `wait --capture` and `recover --capture`, and their MCP tools, judge under
  the instance's allowance in effect, the value its runs are prepared with: read from the Runtime
  (`Status` for the instance's id, `RuntimeFactSnapshot` for its row of this key in
  `config.parameters.instance.<instance id>`, an instruction's value included) by the configuration's own
  reading, and taken by the evaluator's own rule. An answer judged under an
  allowance above 0 carries `template_allowance_milli`, and its template evaluations `allowance`;
  with none every answer is as before. An allowance that cannot be read refuses the form before
  anything is captured, never judging without it: `instance_not_found` for an alias the Runtime
  has not registered, `invalid_fact_snapshot_record` for a fact that does not read back,
  `config_value_invalid` for a value the key does not take, a Runtime that does not answer as for
  every Runtime-backed Lab command. `--template-allowance-milli` beside `--capture` stays refused
  (`conflicting`): a live form takes only the instance's own. `observe --capture`, `do --capture`
  and `do --operation` are judged by the Runtime itself, under the same allowance.
- **Older Runtimes** refuse a file that names it (the entry's `execution` member denies unknown
  members): remove the member before going back below 0.12.116.

## An instance's display layout (Workflow #392 DA-2b-B, since 0.12.123)

An instance may carry its own display layout rule, the mapping side of a game's
`display-layout.json` ([display-adapter.md](display-adapter.md), section 2), for a game whose root
declares none (`actingd-config` revision 42, [component-interfaces.md](component-interfaces.md)).
In the file it is the `instances[]` entry's member `display_layout`, written as the game file
writes it:

```json
{"instance_id": "...", "display_layout": {"scale": {"by": "height", "area": "screen"}, "anchor_area": "screen"}}
```

- **The keys** are three rows of the key table (`display_layout::INSTANCE_ROWS`; a fourth, the
  factor's, and a fifth, the calibration's generation, below), per instance only:
  `instance.<instance id>.display_layout.scale.by` (`height` or `width`; `factor` and `calibrated`
  below),
  `instance.<instance id>.display_layout.scale.area` and
  `instance.<instance id>.display_layout.anchor_area` (`screen` or `safe_area`). No default row
  and no section key: an instance whose entry names none and that no instruction sets has no rule,
  and a configuration without it renders the rows it rendered before. Settable: an instruction
  sets them over no base. The three come together or not at all: one or two alone is
  `config_value_invalid` (`section_check`) for the first one missing, at a start, in check-config
  and in an instruction (an instruction sets or clears the three in one request); a word outside a
  key's list is `out_of_range`, another type `wrong_type`. Console tier `hidden`.
- **What it changes.** The host reads the rule in effect each time it prepares a run for the
  instance (its package and every layer of it, and a ladder's comparison of a frame with its entry
  pages), so an instruction takes effect at the instance's next run (fix round 1: a run the
  scheduler dispatches, a direct run, a package the host starts and a ladder's comparison all settle
  it in the one place a run's preparation reads its game root). A game root that holds its own
  `display-layout.json` decides for its runs, and the instance's rule is not read and nothing warns
  that it was passed over (the run's record names the game's rule); without one the
  instance's rule is the run's declaration, its `scale` and `anchor_area` as written (no nearest
  correction, which no map reads); with neither, a run maps as before: the identity, a pure scale
  (within a pixel of the base's shape, F-3b) or `layout_undeclared`. A rule that measures on the
  safe area takes the instance's declared insets ([display-adapter.md](display-adapter.md),
  section 9) as a game's does, and is refused as a game's is without them.
- **What a run records.** The run's `task.geometry_observed` records name the map and the rule it
  was built by (`display_map`: `scale_by`, `scale_area`, `anchor_area`, `declared` true), as for a
  game's rule; the record does not say whether the rule was the game's or the instance's (that
  needs a member the `ledger` interface does not have; the configuration in effect says it).
- **Older Runtimes** refuse a file that names it (the entry denies unknown members): remove the
  member before going back below 0.12.123.
- **A factor given** (Workflow #522 S1, `actingd-config` revision 49; the coordinator's ruling of
  12-14, item 2). A rule may give its factor instead of measuring it: `scale.by` `factor` and a
  fourth key, `instance.<instance id>.display_layout.scale.factor_milli`, the factor in
  thousandths, an integer of 1000 to 8000 (1 to 8; 1735 is 347/200). It belongs to the instance
  alone, since a factor goes with its display's size; a game root's `display-layout.json` that
  writes `factor` is `display_layout_invalid` at `/scale/by`.

  ```json
  {"instance_id": "...", "display_layout": {"scale": {"by": "factor", "factor_milli": 1735}, "anchor_area": "screen"}}
  ```

  Under `factor` the factor and `anchor_area` are required and `scale.area` is refused (nothing is
  measured, and no key is kept that nothing reads); under `height` and `width` `scale.area` and
  `anchor_area` are required and the factor is refused. Each is `config_value_invalid`
  (`section_check`) for the first key, in the order `scale.by`, `scale.area`, `anchor_area`,
  `scale.factor_milli`, that is missing or not allowed; a factor outside its range is
  `out_of_range`, another type `wrong_type`. The factor's row is settable, has no default row and
  no section key, console tier `hidden`, as the other three; an instruction sets or clears the keys
  in one request, and it takes effect at the instance's next run. The map takes the factor as it
  is ([display-adapter.md](display-adapter.md), section 2.3), and the run's records name `factor`,
  the factor as their `scale_num / scale_den` and no `scale_area` (`ledger` revision 14). A Runtime
  before #522 S1 refuses a file that writes the word or the member: take such a rule out of the
  instance (or write it by `height` or `width`) before going back. Workflow #522 S3a: under a rule
  by `factor` a search hint (a template's search region, a text to locate) is, along each axis, the
  envelope of its places by the start, the middle and the end, the region grown by the room's
  absolute value towards the room's side and cut to the frame ([display-adapter.md](display-adapter.md),
  section 3), so a mark the game moves with another zone than its region's corners' is still found
  there; under `height` and `width`, and for every positional box and point, nothing changes.
- **A factor the Runtime finds** (Workflow #522 C2b, `actingd-config` revision 62, since 0.12.183;
  the coordinator's rulings of 12-20 on the first-run calibration, items 4, 5, 9 and 14, after the
  owner's direction of 12-14 and 12-20). A rule may leave its factor to the Runtime: `scale.by`
  `calibrated`, with `anchor_area`. A fifth key, `instance.<instance id>.display_layout.calibration.generation`,
  an integer of 0 to 4294967295, absent 0, belongs to it; changing it asks for a new calibration.

  ```json
  {"instance_id": "...", "display_layout": {"scale": {"by": "calibrated"}, "anchor_area": "screen", "calibration": {"generation": 1}}}
  ```

  Under `calibrated` `anchor_area` is required and `scale.area` and the factor are refused; the
  generation is refused under every other word. Each is `config_value_invalid` (`section_check`)
  for the first key, in the order `scale.by`, `scale.area`, `anchor_area`, `scale.factor_milli`,
  `calibration.generation`, that is missing or not allowed; a generation outside its range is
  `out_of_range`, another type `wrong_type`. The generation's row is settable, has no default row
  and no section key, console tier `hidden`. A rule by `factor` stays a factor given and is never
  calibrated; a game root's `display-layout.json` still decides over both.
  The word is the configuration's own: no record names it (`display_map.scale_by` keeps its words).
  Since 0.12.184, each run that needs this rule resolves a factor on its first frame and
  whenever the display shape changes ([display-adapter.md](display-adapter.md) section 15).
  A measured factor is stored in the instance's `display.calibration` fact. A manually given
  factor and a game declaration neither read nor write that fact. A Lab request, a recovery
  ladder comparison and `DisplayRuleView` take the factor stored for their frame's shape, as a
  factor given, and answer `calibration_missing` where none is; none starts a calibration
  ([display-adapter.md](display-adapter.md) section 15, "The entries that only read"). A Runtime
  before 62 refuses a file that writes the word or the member: take such a rule out of the instance
  (or write it by `height`, `width` or `factor`) before going back.

## Template variants (Workflow #392 DA-V, since 0.12.138)

`instance.<instance id>.execution.template_variants`, in the file the `instances[]` entry's member
`execution.template_variants` (`actingd-config` revision 47,
[component-interfaces.md](component-interfaces.md)): the template variants the instance reads, in
order, the names under which a package carries another image of its templates
([package-reference.md](package-reference.md), "Template variants"). A person or the resource
side names them; the Runtime derives none from a device.

```json
{"instance_id": "...", "execution": {"template_variants": ["phone_a"]}}
```

- **The key** is a row of the key table (`execution::INSTANCE_TEMPLATE_VARIANTS_ROW`): a list of 1
  to 4 variant names (`[a-z0-9_-]`, 1 to 32 bytes, not starting with `-`), none twice, in order; no
  default row (an instance whose entry names none and no instruction sets has none), settable (an
  instruction sets it over no base, and clearing it leaves none), no section key, console tier
  `hidden`. A value that is no list, or an item that is no string, is `config_value_invalid`
  (`wrong_type`) for the key; an empty list (write nothing instead), more than four names or a name
  that breaks the rule `out_of_range`; a name written twice `duplicate_id`; at a start, in
  check-config and in an instruction.
- **What it changes.** The host reads it with the template allowance, whenever it prepares a
  package or an observation for the instance (the same places "Template allowance" lists), so an
  instruction takes effect at the instance's next preparation. Each template of the package is
  read from the first variant, in the order written, under which the package holds an image of
  it, and otherwise from its own path; a template no variant holds is read as before. Its rules,
  thresholds, regions and clicks are the package's, unchanged. An instance without the key reads
  every template as before, byte for byte.
- **Offline** (Workflow #392 V5b, 0.12.139). The Lab's readings of a saved frame take
  `--template-variants <name>[,<name>...]` (MCP member `template_variants`), the variants of the
  instance whose frame it is, held to this key's rule (`validation_failed`: `out_of_range` with
  `range_min` and `range_max` for more than four names, `not_recognised` for a name off the rule,
  `repeated` for one written twice, `value_missing`): `recognize`, `detect-page`, `current-page`,
  `is-visible`, `tap-target`, `navigate` and `layout probe`, and the `--scene` paths of `observe`,
  `do`, `ensure` and `wait` (a `--capture` path refuses it, `conflicting`). The package is read as
  it is prepared for such an instance, each template by the same choice (the layout probe searches
  with the image so chosen), and an answer given the option carries `template_variants`, the names
  given; without it every answer is as before.
- **Records.** Nothing new is recorded: the instance's row in `config.parameters.instance.<instance id>` and the
  run's admitted content hash say which image each template was read from.
- **Live.** Workflow #392 (0.12.139; the coordinator's rulings of 12-06, item 9): the Lab's forms of
  "Template allowance", "Live" (`do --capture --dry-run`, `ensure --capture`, `wait --capture`,
  `recover --capture`, and their MCP tools) read the instance's variants in effect from the same
  reads as its allowance (its row of this key in `config.parameters.instance.<instance id>`, by the
  configuration's own reading) and read each template for them as the host does (a loose pack of
  `recover` below its `--pack-root`). Without the row (an instance that names none, or a Runtime
  before 0.12.138, which renders none) every answer is as before; a row that does not read back
  refuses the form as an allowance that cannot be read does (`invalid_fact_snapshot_record`,
  `config_value_invalid` with the key and its problem), before anything is captured.
- **Older Runtimes** refuse a file that names it (the entry's `execution` member denies unknown
  members): remove the member before going back below 0.12.138.

## A second comparison on a resampled frame (Workflow #392 RM-1, since 0.12.141)

`execution.smoothed_retry.enabled`, in the file the `execution` section's member
`smoothed_retry.enabled` (`actingd-config` revision 48,
[component-interfaces.md](component-interfaces.md)): whether a template that did not reach its bar
on a frame the display adapter's frame gate resampled is compared once more, both sides smoothed
([display-adapter.md](display-adapter.md), section 8, "A second comparison on a resampled frame";
the coordinator's rulings of 12-06).

```json
{"execution": {"smoothed_retry": {"enabled": true}}}
```

- **The key** is a row of the key table (`execution::ROWS`, `SMOOTHED_RETRY_ENABLED`): boolean,
  default `false` from the defaults file (fix round 1, the coordinator's ruling of 12-06, item
  20), settable, host-wide only (no per-instance form), console tier `hidden`. Another type is
  `config_value_invalid` (`wrong_type`) at a start, in check-config and in an instruction.
  `config.parameters.execution` records its row. So a Runtime of 0.12.141 judges every frame as
  before until the key is set `true`, by the file or by an instruction while it runs.
- **Why it is off.** The second comparison lifts every score near its bar, a similar template
  that differs from the shown one only in a detail too, so the Runtime compares once until the
  frames it is meant for have been checked: the Lab's offline readings of saved frames, given
  `--smoothed-retry`, are that check (each match found so carries `smoothed`), and the key is turned
  on once they show only the right marks. Without the switch those readings say what a Runtime as
  shipped finds: they compare once, as this key's default says ("Offline" below).
- **What it changes.** The host reads it with an instance's template allowance and variants,
  whenever it prepares a package or an observation (the places "Template allowance" lists), so an
  instruction takes effect at the next preparation. On, a template target of a package that
  compares by `ccoeff_normed` none of whose candidates reached its bar in gray on a resampled frame
  is compared once more; off, every frame is judged as before 0.12.141, byte for byte. A package
  that compares by `ccorr_normed` (one that declares no metric) and a frame of the base's size are
  judged as before either way (fix round 1, the coordinator's ruling of 12-06, item 11). A
  template the instance reads from one of its variants ("Template variants" above) is compared
  once, as with the switch off, its region not widened (Workflow #392 RM-1b); one read at its own
  path is compared a second time. No package, threshold or allowance changes.
- **Records.** A match found by the second comparison carries `smoothed`
  `{sigma_milli, scale_milli, dx, dy}` on its template evaluation (the task diagnostics' template
  row, `ledger` revision 13, [task-diagnostic-stream.md](task-diagnostic-stream.md); a Lab answer's
  template evaluation); no other record changes.
- **Live.** The Lab's forms of "Template allowance", "Live" read the switch in effect from the same
  `RuntimeFactSnapshot`, its row in `config.parameters.execution`, by the configuration's own
  reading, and judge by it as the instance's runs do. A Runtime before 0.12.141 renders no row, and
  the switch is then off, as that Runtime compares once. A row that does not read back refuses the
  form as an allowance that cannot be read does (`invalid_fact_snapshot_record`,
  `config_value_invalid` with the key and its problem), before anything is captured.
- **Offline.** The Lab's readings of a saved frame larger than the base compare a template once,
  this key's default, and a second time only with `--smoothed-retry` (MCP `smoothed_retry`), given
  to judge as a Runtime whose key is `true`: `layout probe` with a calibration root since 0.12.198
  ([display-adapter.md](display-adapter.md) section 14), every other one since 0.12.199
  ([actinglab-capabilities.md](actinglab-capabilities.md) lists them), which until then compared a
  second time whatever the key said. They read no Runtime, so the switch is not taken from this key:
  each answer says how it compared, `smoothed_retry` `true` or `false`.
- **Why a switch.** `ledger` 13 is one way; the switch turns the second comparison off without
  going back.
- **Older Runtimes** refuse a file that names it (the section denies unknown members): remove the
  member before going back below 0.12.141.

## A scan's need from what it measured (SCAN-MEASURED, since 0.12.169)

`execution.scan.measured_margin_milli`, in the file the `execution` section's member
`scan.measured_margin_milli` (`actingd-config` revision 51,
[component-interfaces.md](component-interfaces.md)): the margin, in thousandths, by which a select
step's scan multiplies the longest candidate projection it has measured to take the need it
checks each later viewport against, where that is less than the layout's declared need
([business-identity-consensus.md](business-identity-consensus.md), the select step's budget).

```json
{"execution": {"scan": {"measured_margin_milli": 2000}}}
```

- **The key** is a row of the key table (`execution::ROWS`, `SCAN_MEASURED_MARGIN_MILLI`):
  integer `1000..=5000`, default `1500` from the defaults file, settable, host-wide only (no
  per-instance form), console tier `hidden`. A value outside the range is `config_value_invalid`
  (`out_of_range`, with `range_min` and `range_max`), another type `wrong_type`, at a start, in
  check-config and in an instruction. `config.parameters.execution` records its row.
- **When it takes effect.** The host hands it to the kernel with each step's pacing, so an
  instruction takes effect at the next step. The first viewport a scan reads, a single-frame
  select, its confirmation and a list reading are checked against the declared need whatever it
  says; admission is unchanged. The Lab takes it as a run does: an operation the Runtime runs for
  the Lab (`do --operation`) is paced at each step from the Runtime's own configuration in effect,
  by the same reading as a run's step, the margin with it (a select step is not yet such an
  operation, so nothing it runs scans today). A Runtime before 0.12.169 hands no margin, and every
  viewport is checked against the declared need. Nothing the Lab runs over saved frames (a scan's
  dry run or replay, a recording's trial) reads a Runtime: those check every viewport against the
  declared need.
- **Older Runtimes** refuse a file that names it (the section denies unknown members): remove the
  member before going back below 0.12.169.

## External runners (Workflow #501 S2, since 0.12.165)

`external_runners`, a top-level member of the configuration file (`actingd-config` revision 49,
[component-interfaces.md](component-interfaces.md); the coordinator's rulings of 12-14): the
programs an external step of a package may run on this machine, each by an identifier, with its
executable and every file it reads as code or configuration and, optionally, the SHA-256 of each.
A package names only the identifier; the paths and the digests are this machine's. A start and
check-config read the section, and (Workflow #501 S4) the host runs the programs of a run's
external steps from it ([linear-steps.md](linear-steps.md), "External steps", "The host"): each
runner's working directory is `<state root>\private\external-runners\<runner id>`, made at its
first step; a step's limit is the lesser of the runner's `max_ms` and the step's own (and the
run's time left); its program's handshake waits at most the runner's `handshake_ms`; a `probe`
`level` `frames` is greeted `events` in this build (no image is kept yet), with one warning
`external_probe_level_lowered` a step, and `probe.max_events` and `probe.max_bytes` bound what one
step keeps (`external_probe_cap_reached` past either). Workflow #501 P2 (Runtime 0.12.169,
`actingd-config` 51): a runner's `device_access` may be `proxy`, whose program reaches no device
and is served by the run itself, a capture at most every `capture_interval_ms`.

```json
{"external_runners": {"<runner id>": {
  "kind": "<what a package's external step names, optional>",
  "home": "<absolute path of the program's own folder>", "instance": "<an application's alias>",
  "program": "<absolute path>", "sha256": "<64 lowercase hex digits, optional>",
  "files": [{"path": "<absolute path>", "sha256": "<64 lowercase hex digits, optional>"}],
  "args": ["<fixed leading argument>"], "max_ms": 600000, "handshake_ms": 30000,
  "device_access": "lent", "capture_interval_ms": 1000,
  "probe": {"level": "events", "max_events": 10000, "max_bytes": 1073741824},
  "label": "<one line, optional>",
  "describe": {"file": "<absolute path of one of the files above>",
               "name": "<JSON pointer>", "version": "<JSON pointer>"}}}}
```

The Lab writes an entry from a declaration and changes one without a restart (`external-runner add`,
`remove` and `update`, External runners E3; [install-cli.md](install-cli.md), "Changing one external
runner"; [external-runner-declaration.md](external-runner-declaration.md)); a person may write one by
hand all the same. From a declaration of the second version (External runners L2, since 0.12.196) no
digest is written for a file of the program's own folder, which is updated freely: it is only checked
to be there. `program` always has its digest from such a declaration, whichever folder it is in.

- **The key** is one row of the key table (`external_runners::ROWS`): object, no default (the
  defaults file holds no runner; a file that does not name it renders no row and has none; `{}`
  renders the row `{}`), console tier `hidden`. **Not settable**, as
  `store_foreground.allowed_application_ids` and for the same reason: only a person widens the
  list, in the configuration file, and the Runtime takes it, and checks its files, at its next
  start or when that file is applied ("Changed while the Runtime runs" below); no instruction can
  add a program. An instruction that names the key is refused
  `config_key_not_settable` whether or not the file names the section (a key with no default
  counts once its section, here the top level, is in the configuration).
- **Changed while the Runtime runs** (Workflow #501 E1, since 0.12.190; `runtime-client` 38). A
  runner is added, removed or replaced without a restart by the configuration file and never by an
  instruction: `config set` and `config clear` of the key stay refused as above, and what changes
  is the file, which the Runtime reads again at once when it is asked to apply it
  (`ApplyInstanceChange`, [runtime-interface.md](runtime-interface.md), "Changing one instance while
  the Runtime runs", "The external runners"). The file may differ from the one in use in this
  section alone; with anything else changed beside it, it is refused and takes effect at the next
  start as before. No instance is paused and no run is stopped: a run of a package that names none
  of the changed runners goes on, and a runner that is removed or replaced while a run of a package
  that names it is registered is refused (`external_runner_in_use`, the runs' instances named),
  nothing waited for. External runners R2 (since 0.12.194): it is the runner's own application that is
  asked, so another's run of the same kind holds back nothing, and a runner whose program's processes
  could not be confirmed gone is in use, with no run registered, until its application's fence is
  lifted. From the apply on every run reads the new section; a restart of the file
  leaves the same. An apply completes whatever state the programs' files are in, as a start does:
  a runner one of whose files does not pass is set aside, and what says so is its
  `external_runner_unavailable` in the row `external_runners` of the `config.subsystems` the apply
  records ("The files" below); the apply's answer does not name it, and no daemon line is written as
  at a start. The working directory the Runtime keeps for a runner goes by its identifier and is
  never emptied: a program that takes over an identifier, by a replacement or by a removal and a
  later addition, finds what the one before it left there.
- **What is recorded.** The section's content goes, as written, into the start's record of its
  parameters (`config.parameters.top_level`, the row's value; an apply's record too) and into
  `check-config`'s report
  (`config_manifest`): every path, digest and argument of every runner. Put no secret (a password,
  a token, a key) in `args` or anywhere else in the section. That record, with every other
  top-level key in it, fits one snapshot part of the Runtime's facts (524288 bytes,
  [runtime-fact-store.md](runtime-fact-store.md), "Records"), so a runner names the few files it
  reads as code or configuration, not a whole folder of resources: past it a start, check-config
  and the dry run of a change refuse the configuration `runtime_fact_snapshot_payload_too_large`
  with `fact_key` `config.parameters.top_level`, `actual_bytes` and `limit_bytes`.
- **A runner.** Its identifier is 1 to 32 bytes of `a-z`, `0-9` and `_`. `program` and each
  `files[].path` are absolute; each `sha256` may be left out (the owner's direction of 12-14: a
  digest never holds up an update of a program or of what it reads; such a file is only checked
  to be there) and, when written, is 64 lowercase hexadecimal digits; `files` (what the
  program reads as code or configuration: a script, a library, a profile) and `args` (put, as
  written, before the arguments the package gives) may be left out or empty; `max_ms`, the
  longest one run may take on this machine, is 1 to 1800000; `handshake_ms` (Workflow #501 S4 fix
  round 1, optional), the longest the host waits for the program's reply to its greeting from its
  start, is 1000 to 600000, by default 30000 (the time an adapter takes to start and load its
  engine, with room; a step's limit, when shorter, bounds it); `device_access` is required and takes
  `lent` (the Runtime lends the instance's device for the run and the program connects to it) or
  (Workflow #501 P2, since 0.12.169, `actingd-config` 51) `proxy` (the program reaches no device:
  the run takes every frame and sends every input it asks for, through its own capture and input,
  [external-proxy.md](external-proxy.md); served on an emulator, refused on an instance whose
  entry declares a handset before any layer of a run runs, [linear-steps.md](linear-steps.md),
  "External steps", "The runner" and "The host"); `capture_interval_ms` (Workflow #501 P2, since
  0.12.169, optional), the shortest time between two frames a `proxy` program's run takes for it,
  is 200 to 10000, by default 1000 (a capture asked sooner is answered once it has passed; a
  `lent` program takes no frame through the Runtime, so its value decides nothing there). No
  member names a working directory: the Runtime fixes it below the state root, one per runner.
- **One copy, one application** (External runners R1, since 0.12.194, `actingd-config` 71; the
  owner's direction of 12-27). An external program is only ever attached to a configured application,
  and one copy of it to one at most: such a program does not run twice from one folder, so a second
  application takes a second copy in another folder. Three optional members say so:
  - `kind`, what a package's external step names, of an identifier's form; the runner's own
    identifier when left out.
  - `home`, the program's own folder, which is the copy: an absolute path on a drive of this machine
    without `..`; a network path is none. The folder must be on a disk of this machine: a drive letter
    mapped to a network share is written as any other, and the runner is set aside once the disk
    resolves it to the share (`home_unresolved`, "The files" below).
  - `instance`, the alias of the application the runner is attached to. Left out, it is attached to
    none, as every entry written before this revision is; nothing is refused over it, and a start
    (one line of its log) and check-config (a `note`) name each such runner,
    `external_runner_not_attached`. An application's side of it is read from here and kept nowhere
    else: what an application may use is every runner that names it, none by default. A task whose
    package needs a kind that none attached to its application is of is not dispatched there
    (External runners R3, since 0.12.194): it waits with the same code, naming the application, the
    task, the package and that kind, until one is attached
    ([scheduling-blackout.md](scheduling-blackout.md), "Order of the deferrals", position 5b).
  - `{home}` in an argument of `args` is given to the program as `home`, as it is written there
    (without a `home` an argument stays as written). A runner with an `instance` has a `home`, and
    either its `program` lies in it or an argument holds `{home}`: the folder compared is then the
    folder the program is told.
  - Two runners are one copy when the `home` of one is the other's or lies in it, or the `program` or
    a file of one lies in the other's `home`: the section is refused, attached or not and whatever
    their identifiers and kinds, so to attach a copy that is registered already, its own entry is
    changed. Several may start one `program` that lies in no `home`. The paths are compared by their
    letters: case, `/` and `\`, a doubled or trailing separator, a `.` and a leading `\\?\` make no
    difference. One application has one runner of a `kind` at most.
  - Two runners are one copy too when one of them is attached and an argument of its `args`, `{home}`
    filled, names the other's `home` or a path in it (External runners R2 fix round 1). An argument
    names a path where the whole of it, or what follows a `=` or a `;` in it (`name=path`, a list of
    paths), is an absolute path on a drive. A relative path, and one that leads to a network share, is
    compared with nothing, and the arguments a package's own step gives are not looked at.
  - What the disk says comes after and refuses nothing, as with the files below: with every link
    resolved, those of the paths arguments name included, two runners that are one copy are both set
    aside, and so is one whose `home` is no folder now or cannot be resolved ("The files" below).
  - A run finds its runner by the kind its package names and its own application (External runners R2,
    since 0.12.194): with none attached there it ends `external_runner_unknown` before it reaches the
    device, whatever runner of that kind another application has
    ([linear-steps.md](linear-steps.md), "External steps").
- **The probe.** `probe`, optional, says what the host keeps of what the program reports during
  one external step and the most one step keeps; each of its three members is optional and takes
  its default when left out, and a runner without `probe` takes all three: `level` `off`
  (nothing), `events` (its events) or `frames` (its events and its images), by default `events`;
  `max_events`, the most events one step keeps, 1 to 1000000, by default 10000; `max_bytes`, the
  most bytes one step keeps, events and images together, 1048576 to 8589934592, by default
  1073741824. Like the rest of the section it is not settable.
- **For a person** (External runners E3, since 0.12.191, `actingd-config` 67). `label`, one line
  of 1 to 128 bytes, is the name the runner is shown by; `describe` says where the program's own name
  and version are read: `file`, the absolute path of the runner's program or of one of its `files`,
  and `name` and `version`, JSON pointers into it, all three required in it. Both are optional. The
  Runtime checks their shape, records them with the section and reads neither for a run; it never
  opens `describe.file` for them. The Lab reads the file when it answers. A file that changes these
  two alone in a runner replaces no runner, so its apply is not refused while a run uses it.
- **Refusals**, at a start and in check-config, each `config_value_invalid` naming
  `external_runners` (`config_key`) with one `config_value_problem`: another JSON type
  `wrong_type`; an identifier outside its form `runner_id_invalid`; a required member left out
  `required_missing`; a member a runner, a file or a `probe` does not take (`work_dir` among them)
  `member_unknown`; a relative path `path_not_absolute`; a digest written in another form
  `sha256_invalid`; `max_ms`, `handshake_ms`, `capture_interval_ms`, `probe.max_events` or
  `probe.max_bytes` out of its range `out_of_range` (with `range_min`, `range_max`); a
  `device_access` other than `lent` and `proxy` `device_access_unknown`; a `probe.level` other than
  `off`, `events` and `frames`
  `probe_level_unknown`; (External runners E3) a `label` that is not one line of its length
  `label_invalid`, a `describe.name` or `describe.version` that is no JSON pointer to a member
  `pointer_invalid`, and a `describe.file` the runner does not register
  `describe_file_unregistered`; (External runners R1) a `kind` outside an identifier's form
  `runner_id_invalid`, a `home` that is none `path_not_absolute`, an `instance` without a `home` or
  with one that neither holds the program nor is named by an argument `required_missing`, an
  `instance` no application of the file has `instance_unknown` (`alias` what it names), two runners
  that are one copy `runner_home_shared` and two of one `kind` on one application
  `runner_kind_repeated`, each of the last two naming the later runner in identifier order, the
  earlier one's entry (`keys`) and the application that one is attached to (`alias`, when it is).
  Each also names the runner (`external_runner`) and, for a mistake of its
  `program` or of an entry of `files`, the file by its place (`external_runner_file`: 0 the
  program, n the n-th entry of `files`), never its path; an entry's own identifier outside its form
  (`runner_id_invalid`), itself the mistake, and a section of another JSON type name no runner.
- **The files.** A start and check-config then look at each runner's program and files, in
  identifier order: what is at the place first, then the file opened for reading (on Windows
  sharing it for reading only) and the SHA-256 of each that has one written compared with it. A
  place where no file is, or where a folder or anything else that is no regular file is, is
  `missing`; a file that cannot be read `unreadable` (the operating system's failure its
  `caused_by`); another digest than the one written `sha256_mismatch`. None of them refuses the
  configuration (fix round 2 of the review: a program or a file updated, moved or deleted never
  keeps the Runtime from starting). The runner is set aside as unavailable, every other runner
  stays as it was, and the start goes on: one `external_runner_unavailable` (warning) per such
  runner, for its first file that does not pass, with `external_runner` the runner,
  `external_runner_file` the file by its place (never its path) and `state`; the start writes it
  as a warning daemon line, and `check-config` passes with it as a `note`. A file that names the
  member, even `{}`, has the subsystem row `external_runners` in `config.subsystems`, after the
  rows every start has: `config_subsystem_configured`, enabled when at least one runner passed, and each
  `external_runner_unavailable` a `note` link of it (as a program a channel of `agent_wake` names
  that is not there, [actingd-check-config.md](actingd-check-config.md)). That row is what the
  start, or (Workflow #501 E1) the latest apply of a file, found; nothing reads it to hold a run
  back, and a change of an instance is not refused because it would turn on or off meanwhile.
  External runners R1: a runner whose folder does not hold on the disk is set aside the same way,
  over that and not over a file, with `state` `home_shared` (`keys` the entries of the others; each
  of them is set aside too) or `home_unresolved` (no folder is there, the operating system does
  not resolve it, its failure the `caused_by`, or it leads to a network share); `external_runner_file`
  is then 0 and names no file.
  External runners E2: the state of every file now, not only the first, is the Lab's
  `external-runner check` ([install-cli.md](install-cli.md), "The external runners of a
  configuration").
- **The adb guard** (since 0.12.194; [linear-steps.md](linear-steps.md), "External steps", "The adb
  guard"). What the Runtime hands an external program in place of adb is a file of the
  installation, `<install root>\tools\actingcommand-adb-guard.exe`: no member of this section, or of
  any other, names it or turns it off. A start and check-config, for a file that names a runner and
  is judged from an install root, check it against the SHA-256 the Tools' `BUILD-MANIFEST.json`
  lists: one that is not there or does not pass is one warning `external_adb_guard_unready`
  (`program`, `state`), a daemon line, a `note` and a `note` link of the row `external_runners`,
  which is then off. Nothing is refused by it; the host checks the guard anew before each run that
  needs it and refuses that run. A fixed argument (`args`) that is the instance's own adb is handed
  as the guard.
- **The host's recheck** (`ExternalRunners::recheck`, read from the section in effect) looks at
  one runner's files again, the same way, before each start of its program; it is the check that
  keeps a program from running, whatever the start found. On a match it hands back the program,
  `args`, `max_ms`, `handshake_ms` (written or at its default), `device_access`,
  `capture_interval_ms` (Workflow #501 P2, written or at its default), the `probe` in
  effect (each of its three members, written or
  at its default) and whether the program's digest was compared this time
  (`program_sha256_checked`, `false` when the section leaves it out; the host records it with the
  run) with every file still open, so that none can be written, renamed or deleted until the
  caller lets them go once the program has started. A runner the section does not have is
  `external_runner_unknown`; a file that does not pass is `external_runner_hash_mismatch` with the
  values above (`external_runner`, `external_runner_file`, `state`). Either way no program starts
  and no device is touched. A runner set aside at the start whose files are back as written
  passes its recheck without a restart (and one whose files were updated on purpose passes it once
  the file with their new digests is applied). Workflow #501 S4: the host rechecks a run's runners once
  its start is recorded, before any layer of it runs, and again at each step, whose files it lets
  go once its program started. External runners R2: it looks at the runner's folder again too, with the
  files open: one that is another runner's on the disk now, or is gone, is
  `external_runner_hash_mismatch` with the `state` the start sets it aside with (`home_shared`,
  `home_unresolved`).
- **Older Runtimes** refuse a file that names the member (the file denies unknown members): remove
  it before going back below 0.12.165. A Runtime before 0.12.169 (Workflow #501 P2,
  `actingd-config` 51) refuses a runner whose `device_access` is `proxy` or that names
  `capture_interval_ms`: take both out before going back below it. A Runtime before 0.12.191
  (External runners E3, `actingd-config` 67) refuses a runner that names `label` or `describe`, and
  with it, as with each of these, the whole file: it does not start (`config_value_invalid`,
  `member_unknown`), where a runner whose files do not pass is only set aside. Take both members out
  of every runner before going back below it (an update from a declaration without them does). A
  Runtime before 0.12.194 (External runners R1, `actingd-config` 71) refuses the whole file the same
  way for a runner that names `kind`, `home` or `instance`: take the three out, and write the folder
  itself where an argument says `{home}`, before going back below it.

## Facts

| Fact (scope `runtime`) | Rows | Recorded |
|---|---|---|
| `config.subsystems` | unchanged; Workflow #384 D2-S2 adds the row `recognition_packages` when the configuration binds a recognition package: enabled when the start kept one, with one `note` link of `fact_reader_binding_ignored` per binding it runs without; SCH-M CF-1 adds the always-on row `condition_edges` (the catalog edge members, [actingd-check-config.md](actingd-check-config.md)); SCH-M CF-2 adds the always-on row `resource_reading_time` (completion-time readings, [actingd-check-config.md](actingd-check-config.md)); #386 CF-4 adds the always-on row `fact_reference` (a `fact` predicate that compares with another fact plus an offset, [actingd-check-config.md](actingd-check-config.md)); #386 CF-5 adds the always-on row `pool_fact_reference` (a pool's capacity and a `resource_projection`'s value read from a fact, [actingd-check-config.md](actingd-check-config.md)); SS-2h adds the always-on row `pool_lines` (a pool's stop line and hard line, and the capped spending order, [actingd-check-config.md](actingd-check-config.md)); #428 SCHED-C1a adds the always-on row `benefit_fixed_value` (a task's fixed value, [actingd-check-config.md](actingd-check-config.md)); #428 SCHED-C1c adds the always-on row `pool_trigger_line` (a pool's trigger line, [actingd-check-config.md](actingd-check-config.md)); #428 SCHED-C1f1 adds the always-on row `consumption_fact` (a `consumes` entry's `amount` read from a fact with a fallback, [actingd-check-config.md](actingd-check-config.md)); Workflow #437 ORD-1a adds the always-on row `queue_wait` (a task's `max_queue_wait_ms`, [actingd-check-config.md](actingd-check-config.md)); Workflow #411 P19 adds the always-on row `reset_exclusions` (a timeline event's `excludes_fact_prefixes`, and a reset keeps a task's own last result, [actingd-check-config.md](actingd-check-config.md)); SCH-M ED-2 adds the always-on row `expected_runtime` (the run-duration samples and E, [actingd-check-config.md](actingd-check-config.md)); SS-5 adds the always-on row `fact_unknown_probe` (a `fact` predicate's `on_unknown: probe`, [actingd-check-config.md](actingd-check-config.md)); Workflow #501 S2 fix round 2 adds the row `external_runners` when the file names the member: enabled when at least one runner passed the start's look at its files, with one `note` link of `external_runner_unavailable` per runner set aside ("External runners" above) | at start |
| `config.selection` | one: `config_sha256`, `defaults_sha256` (`sha256:<hex>`), `config_generation` (decimal text; only in the record of a Runtime of an A/B installation, which none is since 0.12.200, and still read there) | at start; Workflow #513 B1-1b: also at each applied change of one instance and (Workflow #501 E1) of the external runners alone, the applied file's |
| `config.catalog` (Workflow #389 MCP-9a, register A5) | one, the active policy catalog generation: `catalog_id`, `catalog_version` (decimal text), `catalog_hash`, `activated_event_id` (the event id of the `catalog.activated` or `catalog.rolled_back` record that made it active), and when known `approval_id` and `approval_disposition` (the latest approval decision whose target is that generation), `previous_catalog_id` and `previous_catalog_version` (decimal text; the generation that record replaced); no fact while no generation is active | at start, after each committed catalog transition and after each approval decision, each time only when it changed |
| `config.catalog_warnings` (#428 CW-1, register §1.290, since 0.12.47) | the compile warnings of the active composed generation ([standard-pack-schedule.md](standard-pack-schedule.md), "The scheduler workbench"): one count row `{warning, game?, count}` per warning code and game (`count` an integer), then one place row `{warning, game?, pointer}` per warning, `pointer` its JSON pointer in that game's `schedule.json`; at most 256 rows, never cut silently (fix 1): past them the place rows are cut first, then the count rows, and the last row `{counts_omitted, places_omitted}` (integers, one of them not 0) says how many of each are missing; no fact while no composed generation had a warning | by the scheduler workbench after each composition the active generation holds, only when it changed; recorded empty once the active generation has none |
| `config.catalog_provenance` (#428 SCHED-C1b, register §1.299, since 0.12.53) | who wrote the values of the active composed generation ([standard-pack-schedule.md](standard-pack-schedule.md), "Provenance"): one count row `{game, kind, origin, count}` per game, kind (`fixed_value`: a judged rule's fixed value; `valuation`: a pool's declared valuation block) and origin (`pack`: no origin member; `model`: the origin member `"model"`) that has at least one value (`count` an integer), in the order game, kind, origin; then one id row `{game, kind, origin, id}` per rule or pool, `id` its id in that game's `schedule.json`, in the same order and each list in file order; at most 256 rows, never cut silently, as `config.catalog_warnings`: the id rows are cut first, then the count rows, and the last row `{counts_omitted, ids_omitted}` (integers, one of them not 0) says how many of each are missing; no fact while no composed generation had a fixed value or a declared valuation; no record of its own | by the scheduler workbench where and when it records `config.catalog_warnings` (also after a composition whose rules digest is the active one's, so when only an origin changed), only when it changed; recorded empty once the active generation has none |
| `config.parameters.<section>` | one per key of the section, in manifest order: `key`, `value`, `source` (`explicit`, `default`, `discovered`, `instruction`), `settable`; the section is the key's first segment, `top_level` for a key without a dot; at most 256 rows each. Workflow #515 INSTANCE-FACTS (`runtime-client` 29): the per-instance keys `instance.<instance id>.<member>` are one fact per instance, `config.parameters.instance.<instance id>`, holding that instance's rows alone (the row's `key` is still the whole key, its members as before), so the number of instances adds no rows to one fact; there is no `config.parameters.instance` of every instance any more | at start, each section and each instance's fact; again when an instruction changes a key of it: a key of one instance records that instance's fact alone, a section key that is the default of every instance's key (a `section:` default) the section's fact and every instance's; a section or an instance's fact an earlier start recorded and this one has not is recorded empty (so the one `config.parameters.instance` of a build before 29 is recorded empty at the first start of a build of 29 or later, and a start of an older build records each instance's fact empty). Workflow #515 CONFIG-PREFLIGHT: such an older build records every instance's rows together again, so its start passes its configuration stage only while those rows, with the ones its restore of the instructions in effect adds, are at most 256; past that it does not start, and the installer's rollback gate refuses the way back where it can count those rows: with a Runtime answering it counts the rows the instructions in effect add with the file's, and with none answering it counts the file's rows alone, so it does not see a configuration that passes the bound only once the instructions are restored ([install-cli.md](install-cli.md), "The rollback gate", part 4) |
| `host.config_overrides` | one per instruction value: `config_key`, `value_json`, `base_json`, `base_source` (`explicit` or `default`), `set_unix_ms`, `set_in_owner_epoch`, `request_id`; `channel` from U-2 on | at every `ConfigureSettings`, and at start when it held rows (tagged, `tag.workbench_patterns`) |

The Lab's `config` returns `config.subsystems`, `config.selection` when recorded and
every `config.parameters.<section>` in key order (each instance's own fact among them), and
(Workflow #429 R-4, since 0.12.36) the
settings' version `config_version` read with them. `check-config` reads only the files: its
report carries `config_selection` and names `instruction_values` in `not_checked`.

## `ConfigureSettings`

A general instruction (Workflow #389: the three counters send it; no origin gate beyond the
client sources). Request `{changes: [{key, value?}], expected_version?}`: 1 to 64 changes, each
key named once; a change without `value` (or `null`) returns the key to its file value;
`expected_version` (Workflow #429 R-4, since 0.12.36) below. Malformed shape:
`invalid_configure_settings`.

All changes or none:

| Check | Refusal (Denied) |
|---|---|
| (#402 HS-1, since 0.12.39; first, before any key is looked at) a request that names a backend key (`instance.<instance id>.touch_backend` or `.capture_backend`) names only the backend keys of that one instance, one or both, so that all of it or none of it is one switch of one device | `config_value_invalid` (`backend_switch_not_alone`), naming the first key that is not one of them: another key, or another instance's backend key |
| the key is in the key table (a per-instance key of a configured instance); a key whose default is `none` counts whether or not the file writes it, once its instance (a per-instance key) or its section (an exact key) is in the configuration (Workflow #429 R-1, since 0.12.31) | `config_key_unknown` |
| the key is settable | `config_key_not_settable` |
| the value has the key's type and range, and is one an instruction may set (not `performance.pacing.mode` `full`, Workflow #429 R-2, since 0.12.31: `out_of_range`); no key is named twice; the changed sections pass their whole-section check (#402 HS-1: an instance's backends, "Backends" above; Workflow #429 R-3, since 0.12.39: an instance's `start_emulator`, "Starting an instance's emulator" above; #428 SCHED-C1e, since 0.12.54: an instance's `scheduling.pool_lines`, and the pools a value of it names are pools the active generation gives the instance with a declared valuation, "Pool lines for one instance" above) | `config_value_invalid` (`config_value_problem`: `wrong_type`, `out_of_range`, `repeated_key`, `section_check`, `backend_kind_unsupported`, `backend_pair_required`, `discovery_binding_required`; `range_min`, `range_max` for a bounded key) |
| (Workflow #515 CONFIG-PREFLIGHT; last, before anything is recorded or switched) each record the change writes is one the ledger takes: the whole new `host.config_overrides` (one row per instruction value, at most 256), then each `config.parameters.<fact section>` it records again | the record's refusal: for a record list past its bound `runtime_fact_record_list_too_large` with `fact_key` (the record), `count` and `limit_count` (its rows against 256, or the fields of its widest row against 64); for a record of more bytes than one snapshot part carries `runtime_fact_snapshot_payload_too_large` with `fact_key`, `actual_bytes` and `limit_bytes` (524288) |

#402 HS-2 (since 0.12.39): a request that passes these checks and changes an instance's backends
in effect switches the device first and commits only once the new backends opened, with
`device.backend_switched` before `command.validated`; its own refusals and its wait are in
"Switching an instance's backends" above.

Records: `cli.command` (or the counter's own) and `command.received`; on a refusal
`command.rejected` carrying the refusal as its outcome, and nothing else; otherwise the whole new
`host.config_overrides`, each changed `config.parameters.<section>`, then `command.validated`
(action `runtime.action`), and the values take effect. Receipt Completed with
`{settings: [{key, value, source}]}`, each changed key as it is in effect afterwards, and the
outcome `request_configure_settings_completed` (success; receipt v2, Workflow #378 A4). A
`host.config_overrides` the ledger refuses changes nothing: `command.rejected` carries
`host_config_overrides_persist_failed` with the ledger's refusal as its `caused_by` (Failed).
The receipt of a refusal in the table above, or of that failure, carries the outcome its
`command.rejected` carries on top, with `operation` (`configure_settings`,
`persist_config_overrides`), `runtime_code` (`invalid_request`, `ledger_failure`) and
`host_halted` added as values; `invalid_configure_settings` tops its Denied receipt with
`runtime_code` `invalid_request`.
Workflow #515 CONFIG-PREFLIGHT: the order is check, then record. Every record above is checked
as the ledger takes it (the last row of the table) before `host.config_overrides` is written, so a
change whose records the ledger would refuse is Denied with nothing recorded, no instruction row
left behind and the Runtime running; before that slice the new `host.config_overrides` was
recorded first and a section record refused after it stopped the Runtime, whose next start
restored the same values and met the same refusal. Once it is recorded, a section record the
ledger still refuses (its own failure, not the record's shape) stops the Runtime; the next start
restores the recorded values, so the ledger and the values in effect never part.

**The settings' version and compare-and-swap** (Workflow #429 R-4, design `429-A-runtime.md` A.6
rules 2, 3 and 7; [v012-register.md](v012-register.md) §1.239; since 0.12.36).

- **The version.** One token of the configuration in effect: the first 63 bits (a non-negative
  integer) of the SHA-256 of every key in effect in manifest order (its key, value, source and
  `settable`) followed by the `host.config_overrides` rows of the instruction values in effect
  (every field, the stamps included), each part length-prefixed (`EffectiveConfig::version`). Two
  configurations have one token exactly when they hold the same values from the same sources over
  the same rows: every committed change gives another token (its row's stamp at the least), and
  a start that restores the same rows over the same file layer gives the token the previous start
  ended with. It is opaque: a client compares two tokens for equality only, never orders them,
  never computes with one and never relates one to a ledger sequence. No column is added:
  `host.config_overrides` keeps its row shape.
- **`expected_version`.** With it the changes apply only while the version is that one. The
  Runtime compares it under the gate every commit of the settings holds, before any check of the
  changes. Another version refuses the request, Denied `fact_observation_version_conflict` with
  `fact_key` `host.config_overrides` and `current_version` the version now (with `operation`,
  `runtime_code` `invalid_request` and `host_halted`), recorded as the command's
  `command.rejected` and nothing else: no value, no record of `host.config_overrides` or of a
  section, the version unchanged. A codes-mode receipt (the console's default) keeps
  `current_version`, as it keeps `host_halted`. Without `expected_version` nothing is compared
  and the last writer wins, as before 0.12.36.
- **The receipt and the read points.** A Completed receipt carries `config_version`, the version
  after the change, the next `expected_version`. The current version is read from
  `RuntimeFactSnapshot`'s `config_version` (beside the snapshot, read with it under the same
  gate, so the snapshot's `config.*` records are those of that version), which
  the Lab's `config` and `facts --config` (MCP `ac_config`, `ac_facts`) answer beside their
  records; the Lab's `config set|clear` prints the receipt's beside `settings`, and
  `ac_config_set` answers it. There is no `config get`: `config` is the read point.
- **Failure and an uncertain result** (rule 3). A refusal changes nothing; a
  `host.config_overrides` the ledger refuses changes nothing (`host_config_overrides_persist_failed`,
  Failed). A client whose receipt was lost reads the current `config_version` and the values in
  effect before it does anything else, and never sends the same write again unread.
- **One key at a time** (rule 7). A commit changes only the keys it names: every other key keeps
  its value in effect, its source and `settable`, and every other `host.config_overrides` row
  stays as it was. The only keys that follow a changed one are those whose default is
  `section:<that key>` (the merge rule above). The console sends one change per key the player
  changed, a preset only its members, never the whole configuration.

**Keys the file does not write** (Workflow #429 R-1, design `429-A-runtime.md` A.6 rule 4, since
0.12.31). A key whose default is `none` has no value while the file does not write it, and no
`config.parameters` row. An instruction may still set it: the key's own checks apply unchanged
(its type, its range, its section's whole-section check, and `config_key_not_settable` for a
key that is not settable, whether or not the file writes it), and its `host.config_overrides`
row records the base as absent, in the existing row shape: `base_source` `default`, `base_json`
`null` (the JSON text; no value of any key is that text). The key then has a
`config.parameters` row with source `instruction`. A change without a value returns it to no
value: the row goes, and the receipt reports the key as `{key, value: "null" (string), source:
default}`, the base it was set over, since nothing is in effect. Settable keys with no default
today: the per-instance `scheduling.blackout` and `recovery_ladder_profile`,
`scheduling.fact_refresh.overdue_ms`, since 0.12.31 (Workflow #429 R-2),
`performance.pacing.max_concurrent_runs`, since 0.12.39 (#402 HS-2) the per-instance
`touch_backend` and `capture_backend` (a device instance's file always writes both; a fixture's
have no value and its backend check refuses any) and, since 0.12.39 (Workflow #429 R-3), the
per-instance `start_emulator` (on a discovery-bound instance only, "Starting an instance's
emulator" above); the other keys with no default (`standard_packs.root`, the per-instance
`device_kind` and `recognition_package`) are read once at assembly and stay
`config_key_not_settable`.

## Restore at start (M387 §12 question 3: the later change wins)

Before any instance is prepared, each `host.config_overrides` row is compared with the file
layer of this start:

| Row | File layer now | Result |
|---|---|---|
| key gone, no longer settable, or value no longer fits (or one no instruction sets, `mode` `full`; R-2) | — | dropped, `config_override_dropped` (warning) |
| overrode an explicit value | the file still names the key with that value | kept |
| overrode an explicit value | the file changed or removed it | dropped, `config_override_superseded` (info) |
| overrode a default | the file names the key now | dropped, `config_override_superseded` (info) |
| overrode a default | the file still does not name it; the default is unchanged | kept |
| overrode a default | the file still does not name it; the default changed | kept, over the new default, `config_override_base_changed` (warning) |
| overrode a key the file did not write (`base_source` `default`, `base_json` `null`; R-1, since 0.12.31) | the file still does not write it | kept |
| overrode a key the file did not write | the file writes it now | dropped, `config_override_superseded` (info) |

Since 0.12.31 (R-1) a key whose default is `none` that the file does not write is still a key
of the configuration while its instance or section is, its base `null`; so the two rows above
apply to it, and a value that overrode an explicit value of such a key the file no longer
writes is `config_override_superseded` (before 0.12.31 it was `config_override_dropped`, the key
being gone). A key whose instance or section is gone is still dropped.

**Rollback** (R-1). The rows R-1 writes have the existing row shape (the row parser is
unchanged since 0.12.30), so a Runtime before 0.12.31 reads them: its configuration has no setting
of a key the file does not write, so it drops each such row, `config_override_dropped`, listed in
`StartReport`'s `instructions_dropped`, and never refuses the record. No `actingd-config`
revision changes: the configuration file's format is unchanged.

**Rollback** (Workflow #429 R-2; [v012-register.md](v012-register.md) §1.220). The rows of
`performance.pacing.mode`, `.max_concurrent_runs` and `.heavy_dispatch_limit.normal` / `.paused`
have the existing row shape; Runtime 0.12.30 reads them, finds those keys not settable and drops
each row (`config_override_dropped`, listed in `instructions_dropped`) without refusing the
record, and its next record of `host.config_overrides` no longer holds them. A row of
`scheduling.parallel.enabled` is kept (settable there too), over 0.12.30's default `false`
(`config_override_base_changed` when it was set over this release's `true`). A configuration file
that names `performance.presets` is refused by 0.12.30 at start and in `check-config` (an unknown
member of the section), so the operator removes that member before rolling back; nothing else
needs clearing.

**Rollback** (Workflow #429 R-4, design A.6 rule 5; [v012-register.md](v012-register.md) §1.239;
since 0.12.36). A row of a key the starting Runtime does not have in its key table (a later
release's key) or may not set is dropped, `config_override_dropped`, named in `StartReport`'s
`instructions_dropped`, and its next record of `host.config_overrides` no longer holds it; the
other rows are restored and counted in `instructions_restored`, and the record is never refused.
The console shows the keys of `instructions_dropped` as reset by the rollback. No dropped row is
kept anywhere (no old-version compatibility, Alice 10-11). The version of the settings after such
a start differs from the one before it, so a console's token from before is refused and the
console reads the settings again.

#402 HS-1 (design HS-M §3.8; since 0.12.39). Before that check, an instance whose restored
`touch_backend` or `capture_backend` breaks its backend check ("Backends" above) with this start's
file layer (its kind, the Nemu pair) drops both of its restored backend values and nothing else
(`config_override_dropped`), so its file's backends are in effect; the rest of the per-instance
section is then checked as below. #402 HS-2 (same release): the keys are settable, so the rows
that pass are kept, and the start writes the restored backends into the registry before it
prepares any instance ("Switching an instance's backends", "The restore at start", above). A
rollback to 0.12.38 drops every row of either key (`config_override_dropped`: a key that release
does not have), and the instance comes back with its file's backends.

Workflow #429 R-3 ([v012-register.md](v012-register.md) §1.272; since 0.12.39). An instance's
restored `start_emulator` is restored as the other instance keys are (a value set over a file
that does not write the key is kept while the file still does not, and superseded once it does;
one over the file's value is kept while the file's value is unchanged). Before the section check,
a restored `true` of an instance this start's registry does not hold as bound by discovery (its
entry is a fixture's, a handset's or bound by its port now) no longer fits: that value alone is
dropped (`config_override_dropped`, listed in `StartReport`'s `instructions_dropped`), the rest
of the instance's values are kept, and its file's value is in effect. A rollback to 0.12.38 drops
every row of the key (`config_override_dropped`: a key that release may not set), and each
instance's file value is in effect again.

The restored values then pass the whole-section check of their sections with this start's file
layer; a section that fails it drops every value restored into it (`config_override_dropped`).
Each note is a `runtime.failed` record whose outcome is the code with `config_key`, its severity
the code's category. A row not of the shape this build writes fails the start, and every later
start until the ledger is repaired (`host_config_overrides_fact_invalid`).

## Console tiers (`ui_tier`)

Workflow #429 R-4 (design `429-A-runtime.md` A.6 rule 8; [v012-register.md](v012-register.md)
§1.239; since 0.12.36). `actingcommand_runtime_config::ui_tier(key) -> UiTier` (`hidden`,
`daily`, `advanced` and, since 0.12.197, `developer`) gives the console's tier of a key as `config.parameters` names it; the table
is `UI_TIERS`, by key-table row, so a per-instance row stands for that member of every instance.
A key the table does not list is `hidden`, a key the key table does not have included. The
console reads the tiers through the crate it pins; no wire shape changes. `advanced` holds at
most eight keys (`MAX_ADVANCED_KEYS`). Since Workflow #434 LAB-6S3 (0.12.58) the Runtime holds
the `ui` channel to the tiers: a `ConfigureSettings` on `ui` that names a key of no tier (`hidden`),
or one not settable, is refused `channel_request_refused` with that `config_key` and
changes nothing ([lab-two-entries.md](lab-two-entries.md) §2.3 step 5).

`developer` is for a person who declared to the console that they are a developer: the console shows
these keys only then. The declaration is the console's own, in its own configuration; the Runtime
neither stores nor asks for it, and takes a change of such a key on `ui` as one of any other tier. The
Lab knows no tiers.

| Key | Tier | Settable | Note |
|---|---|---|---|
| `performance.pacing.mode` | daily | yes | shown through the performance preset, not on its own |
| `performance.pacing.max_concurrent_runs` | daily | yes | through the preset |
| `performance.pacing.heavy_dispatch_limit.normal` | daily | yes | through the preset |
| `scheduling.parallel.enabled` | daily | yes | through the preset |
| `scheduling.blackout.host` | daily | yes | the host's quiet times |
| `instance.<instance id>.scheduling.blackout` | daily | yes | the instance's own quiet times |
| `instance.<instance id>.start_emulator` | daily | yes (Workflow #429 R-3, since 0.12.39; a discovery-bound instance only) | whether the Runtime starts and watches the instance's emulator automatically (the daemon start, the emulator watch's restart, IDLE-1's wake); `daily`, not `advanced`, which holds its eight |
| `instance.<instance id>.idle.action` | daily | yes | what an idle instance does |
| `instance.<instance id>.idle.return_home_min_gap_ms` | daily | yes (Workflow #526 A1) | how long an instance has no task before it rests at home (`auto`'s rest, `return_home`'s only step); the section's key stays `hidden` |
| `instance.<instance id>.idle.standby_package` | daily | yes (Workflow #526 standby, since 0.12.192) | the package an idle instance rests by in place of the return-home package ("The standby package") |
| `instance.<instance id>.idle.rest_device_here` | daily | yes (Workflow #526 rest here, since 0.12.193) | whether a device of several applications rests on this one ("The member a device rests on") |
| `emulator_host.next_start` | daily | yes (FGBG-1) | the desktop the emulator host program's next start belongs on, `foreground` or `background`; it moves nothing at once ("The `emulator_host` section") |
| `mumu_root` | advanced | no | the MuMu root; the file changes it |
| `frame_retention_evidence_max_age_days` | advanced | yes | the age of unconfirmed evidence frames |
| `host.process_memory_priority` | advanced | no (applied before the ledger opens) | the file changes it at the next start |
| `host.process_io_priority` | advanced | no (applied before the ledger opens) | the file changes it at the next start |
| `lab_module_authoring` | advanced | no | shown read-only; the installer changes it |
| `lab_module_debugging` | advanced | no | shown read-only; the installer changes it |
| `instance.<instance id>.touch_backend` | advanced | yes (#402 HS-2: a change switches the device) | the instance's touch backend (#402 HS-1, since 0.12.39) |
| `instance.<instance id>.capture_backend` | advanced | yes (#402 HS-2: a change switches the device) | the instance's capture backend (#402 HS-1, since 0.12.39) |
| `adb_gate.server_port` | developer (since 0.12.197; `hidden` before) | no | the adb server's port; the file changes it at the next start |
| `adb_gate.mode` | developer (since 0.12.197) | yes | unlisted access to managed devices and handling of other adb servers |
| `adb_gate.allow` | developer (since 0.12.197) | yes | direct clients registered by path and digest |
| `adb_gate.check_device_registration` | developer (since 0.12.203) | yes | check whether the Runtime manages an unlisted client's target |

With the two backend rows (#402 HS-1, coordinator's answer Q4) `advanced` holds its eight keys; a
later key of that tier needs the limit raised first.

### The console's device backends group (#402 HS-2)

#402 HS-2 (design HS-M §6, handed to the console's settings page, Workflow #429; since 0.12.39). No
wire shape is new: the group reads every `config.parameters.instance.<instance id>` and `config_version` and writes
`ConfigureSettings` with `expected_version`; the receipts and refusals are the existing shapes with
the one new code and the words above.

- **The group.** One per instance, named 设备后端 (device backends), two rows; shown for a device
  instance only (a fixture has neither key).
- **The rows and the values offered**, filtered by the instance's kind
  (`instance.<instance id>.device_kind`; no row is an emulator):

  | Key | Row | Values and their names | Tier | Settable | Takes effect |
  |---|---|---|---|---|---|
  | `instance.<instance id>.touch_backend` | 触控后端 | `adb_shell_input` 「ADB 输入」, `maatouch` 「MaaTouch」, `minitouch` 「minitouch」, `nemu_ipc` 「MuMu 原生（Nemu IPC）」 (an emulator only), `acipb` 「ACIPB」 (an Android handset only; Workflow #515 ACIPB-WIRE) | advanced | yes | at once on a free instance, after a wait of at most 3 s; the instance reconnects and self-checks once (the receipt within `BACKEND_SWITCH_WAIT_MS`, 133 s, plus the IO margin; #402 HS-2b), shown as 切换中 (switching) |
  | `instance.<instance id>.capture_backend` | 截图后端 | `adb` 「ADB 截图」, `droidcast_raw` 「DroidCast」 (an emulator only), `nemu_ipc` 「MuMu 原生（Nemu IPC）」 (an emulator only), `scrcpy` 「scrcpy」 (both kinds; an emulator since 0.12.170, #402 SCRCPY-EMU), `acipb` 「ACIPB」 (an Android handset only; Workflow #515 ACIPB-WIRE) | advanced | yes | as above |

- **The pair.** Touch `nemu_ipc` offers capture `nemu_ipc` only; choosing it with another capture
  sends both keys in one request. Changing the capture of a Nemu-touch instance first asks which
  touch backend goes with it, then sends both. Both in one request means one `ConfigureSettings`
  with `expected_version` and two changes.
- **What each row shows.** The value in effect and its source (file, or instruction with its time
  and channel); an instruction value offers 恢复为文件值 (back to the file's value), which sends a
  clear and is itself a switch; beside the rows, the instance's current self-check
  (`backend.selfcheck.input`, `.capture`, `.nemu` `.status`).
- **The refusals it must show**, by top code, problem and cause, never a bare "failed":

  | Code, problem | What the console says |
  |---|---|
  | `config_value_invalid`, `backend_kind_unsupported` | 这台设备没有这个后端 |
  | `config_value_invalid`, `backend_pair_required` | MuMu 原生触控必须配 MuMu 原生截图 |
  | `config_value_invalid`, `backend_switch_not_alone` | the console's own fault; it never sends such a request |
  | `fact_observation_version_conflict` | 设置被别处改过，重读后再试 |
  | `backend_switch_refused`, `instance_busy` | 这台正在忙 with its `holder_kind` (a run, a ladder, a Lab operation…); wait for it, or pause the instance first |
  | `backend_switch_refused`, `player_held` | 你正在玩这台，交还后再切 |
  | `backend_switch_refused`, `instance_fenced` | 这台被围栏了，先自检 |
  | `backend_switch_refused`, `endpoint_unavailable` | 模拟器没开，或真机没绑定 |
  | `backend_switch_refused`, `open_failed` | 新后端没打开，已保留原来的, with the cause: `input_backend_open_failed`, `capture_backend_open_failed`, `paired_backend_open_failed` (the last two with `capture_open_cause`: `display_missing`, the application is not running; `connection_failed`; `other`; the paired one's own cause may be `nemu_app_index_missing` with `nemu_app_index_problem`: `package_not_installed`, `application_not_running`, `info_unavailable`, `info_malformed`; since 0.12.40 a paired open reports neither `display_missing` nor `application_not_running`, #402 HS-5, [device-binding.md](device-binding.md), "Backends") |
  | `backend_switch_refused`, `restore_failed` | 新的没打开，原来的也没恢复，这台暂时不可用, with both failures; suggest a self-check |
  | `host_config_overrides_persist_failed` | 没写进记录，已回退 |

  (`tier_not_enabled`, the first MCP server's refusal, is retired since 0.12.168 with that server,
  Workflow #434 LAB-7: no request meets it.)

- **A wait that ran out** (#402 HS-2b). `runtime_receipt_timeout` on such a request is an
  unconfirmed result, never a refusal and never "not applied": the group re-reads the settings'
  `config_version` and the instance's `activity` before it offers to send the change again ("A
  lost receipt" above).
- **Tiers.** The tier is `ui_tier`'s (the table above).

Not in the table, because none is a key of the key table: the diagnostics export (a command),
the vision device (the configuration file's `vision` section) and an instance's
ADB path (its `instances[]` entry's `adb_path`), which actingd reads at assembly and reports no
`config.parameters` row of. The second tier's other groups are not keys either: task switches
and parameters, cultivation targets, updates, and the console's own language and font size.
Start at log-on is the watchdog's scheduled task ([runtime-watchdog.md](runtime-watchdog.md)),
not a key.

## Codes

Owner `runtime-config`: `config_key_unknown`, `config_key_not_settable`, `config_value_invalid`,
`config_override_superseded`, `config_override_base_changed`, `config_override_dropped`,
`recovery_ladder_config_invalid` and `recovery_ladder_code_unclassified` (D1c emits them),
`blackout_config_invalid` (registered by SR-0; host blackout entries are parsed in this crate,
so the code moved here; SR-1 emits it at start and in `check-config`), `perf_config_invalid`
(Workflow #385 P-c; domain `perf_`), `agent_wake_config_invalid` (Workflow #432 AGT-1a; domain
`agent_`), and (fix round 2, a warning) `external_runner_unavailable` (Workflow #501 S2, since
0.12.165; domain `external_runner_`, shared with the contract; values `external_runner`,
`external_runner_file`, `state` and, External runners R1, `keys`) and (External runners R1, info,
since 0.12.194) `external_runner_not_attached` (value `external_runner`; External runners R3: with
`instance_id`, `task_id` and `package_id` the host's reason of a task that waits for one). The recheck's `external_runner_unknown` and
`external_runner_hash_mismatch` (same values) are the contract's shared codes, which a run's
external step also emits ([linear-steps.md](linear-steps.md), "External steps"). Owner
`runtime-host`:
`host_config_overrides_fact_invalid`, `host_config_overrides_persist_failed`,
`host_config_overrides_fact_clock_overflow`, `host_config_value_type_invalid`, and (Workflow
#429 R-4, reused, since 0.12.36) the shared `fact_observation_version_conflict` with `fact_key`
and `current_version` for a `ConfigureSettings` at another version; (#402 HS-2, since 0.12.39)
`backend_switch_refused` (values `alias`, `backend_switch_problem`), whose causes reuse
`lease_queue_expired`, `player_hold_active`, `instance_resources_fenced`, the open codes and
`nemu_input_requires_paired_capture` (the cause of `backend_pair_required` through an
instruction) and (#402 HS-3) `nemu_app_index_missing` with `nemu_app_index_problem` under a
paired open's failure. Owner `contract`: `invalid_configure_settings`. Vocabulary `config_value_problem`
(source `crates/runtime-config/src/codes.rs`); vocabulary `backend_switch_problem` (source
`crates/runtime-host/src/codes.rs`).
Every one is ladder class `none` (the Runtime's own configuration, decision-table row 7), but
`external_runner_unknown` and `external_runner_hash_mismatch`, `declaration_error` (row 3: a run
of an external step meets them before it touches the device, the same on every run; no default
trigger starts a ladder on them); `external_runner_unavailable`, which only a start and
check-config give, is `none`.

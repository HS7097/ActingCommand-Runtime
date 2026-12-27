# actingd configuration check

`actingd check-config` validates a configuration file exactly as startup would
and stops before the first side effect. It runs the configuration load, the
typed assembly of `actingcommand.actingd.config.v1`, the check of the install
root's adb (see "Default ADB"),
`RuntimeHostConfig::validate`, the listing of the vision root (see "Vision
root") and the instance resource package admission (see "Instance resource
package"), the same checks as startup's first step, reports
the MuMu install root startup would use (resolved read-only when `mumu_root` is
not configured, see "MuMu install root") and the state of the install root's
adb, then previews startup's catalog plan against the state root (see
"Catalog plan") and drops the assembly. It reads the ledger read-only: it never
writes the database, takes no lock (no owner lock, no slot change) and stages
nothing under `state_root`, binds no socket and records no lifecycle failure, so
it runs beside a running daemon. On a cleanly stopped root SQLite may leave the
database's `-wal` / `-shm` sidecars behind, as every read-only reader of the
database does. A passing check is not a startup: the daemon's own startup path remains
the only authority on the state root, and a vision model's content is read and
hashed only when the model is first used.

## Invocation

```text
actingd check-config --config <path> [--install-root <root>] [--device-bindings <file>]
    [--instructions <file>]
```

`--device-bindings <file>` (Workflow #479 INST-H, since 0.12.117): the handsets are bound by
`<file>` in place of the state root's private binding file, read by the same rules
([device-binding.md](device-binding.md), "The private binding file"); a file that is not there
is `device_binding_file_invalid` `unreadable`, and every refusal of the file names `<file>`.
Nothing else is judged differently, and without the option the check is what it was. The Lab
passes the candidate binding file it staged beside its candidate configuration
([install-cli.md](install-cli.md), "A handset"); a start has no such option. A build before
0.12.117 refuses the option (`check_config_usage_invalid`, more than two option pairs), so a Lab
newer than the live build ends such a command `config_refused_by_target` with that code as its
cause.

`--instructions <file>` (Workflow #479 INST-H fix round 1, since 0.12.117): `<file>` holds a
running Runtime's run-time instructions, `{"schema":
"actingcommand.actingd.check-config.instructions.v1", "rows": [...]}`, each row a
`host.config_overrides` row whole, each field its fact scalar (`{"type", "value"}`). Once every
other check passed, the rows are restored over the configuration as a start restores them: the
file layer checked whole, then each row by the start's restore rules (dropped when its key no
longer exists, is no longer settable or its value no longer fits; superseded when the file names
or changed its key; a restored value that breaks its section's whole check drops every value
restored into that section, every instance's for the `instance` section), with the start's check
context. The report gains `instructions`, `{"rows": <count>, "not_restored": [{"config_key"}]}`,
the key of each instruction a start would not restore as it was, and the outcome a `note` for each
of them, `config_override_dropped` or `config_override_superseded` with its `config_key`, which
says why (the report names no code);
no value of the file is printed, and `instruction_values` leaves `not_checked`. The check still
passes: the Lab decides. One thing a start knows that this check does not: which instances its
discovery binds, so a `start_emulator` instruction on an instance no discovery binds (a handset)
is never dropped here, as for the configuration itself (the Lab refuses that instruction by its
key). A file that cannot be read, is not of that shape, or holds a row a start would refuse is
`check_config_instructions_invalid` naming it. Workflow #515 CONFIG-PREFLIGHT: then the
configuration in effect over the restored rows passes the two checks a start makes of what it
records from it, before anything is recorded: each record it writes (`config.subsystems`,
`config.selection`, the restored `host.config_overrides`, and each `config.parameters.<fact
section>`, one per instance for the per-instance rows) is one the ledger takes, and the manifest in
effect passes the manifest's own check. A configuration that does not is refused at stage
`config_validate` with the start's refusal (for a record list past its bound
`runtime_fact_record_list_too_large` with `fact_key` the record, `count` its rows against
`limit_count` 256, or the fields of its widest row against 64): a start of it would not get past
its configuration stage. A record of more bytes than one snapshot part of the Runtime's facts
carries is refused the same way, `runtime_fact_snapshot_payload_too_large` with `fact_key` the
record, `actual_bytes` its bytes in a part of its own and `limit_bytes` 524288 (an
`external_runners` that names a few thousand files is one: `config.parameters.top_level`). Without
the option the same two checks are made of the file's own configuration, as a start that holds no
instruction records it, and the report is what it was.

`--config <path>` is required. `--install-root <root>` (Workflow #421 INST-1,
[install-cli.md](install-cli.md)) judges the install root as `<root>` instead of
from the running executable: the install root's adb (see "Default ADB") and the
default vision root `<root>\vision` (see "Vision root"), exactly as a daemon
running from `<root>\runtime` would. The installer (the Lab's rescue module) runs a kept build's
check-config with it, because from `<root>\install\builds\<commit>\runtime\` the
executable's own root is the kept build's folder. `<root>` must be an install
root itself (it holds `runtime\BUILD-MANIFEST.json`); otherwise the check ends
with `check_config_install_root_invalid` (`path`, the given root) as an argument
error. A relative `standard_packs.root`, a relative vision `root` and every other
relative path still resolve against the configuration file's directory, as at
startup. The daemon start has no such option.

Argument errors print the report with their outcome alone, without `stage` or
`report` (see "Result"): `check_config_usage_invalid` (more than four option
pairs), `check_config_option_invalid` (an option other than `--config`,
`--install-root`, `--device-bindings` and `--instructions`, a repeated option, a dangling flag
or an empty path),
`check_config_config_missing` (no `--config`) and
`check_config_install_root_invalid`, each with its developer line
`ERROR actingd: <code> <text>` on stderr and exit code 1.

Policy sections are assembled as at startup: catalog documents are read and
resource packages are stat'ed from disk. A procedure binding names its package by its path
only (Workflow #336 PKG-S4, option 丙: a binding that still names `package_digest` fails
`config_decode_failed`). A relative `scheduled_execution.package_path` resolves against the
configuration file's directory, and then, if that is relative, against the process working
directory, exactly as startup does; the path keeps its components. The path chooses the
reading, as in `contracts/package-reference.md`, "Content-directory admission": it must name a
directory or a `.zip` or `.json` file (ASCII case-insensitive, "Containers"); another file
fails `procedure_package_container_unsupported`, and a path that is neither a file nor a
directory fails `procedure_package_not_regular`. Procedure packages are not read here: their
content is admitted when the task runs. An empty `instances` array passes, as at startup,
and describes a control-plane-only daemon.

Workflow #361 C1 moves every policy check startup used to make after catalog activation into
the assembly, so this command and startup refuse the same configurations before anything is
recorded. After the catalog compiles and `catalog_approval_ids` equals the catalog's
`approval_refs` (`policy_catalog_approval_mismatch`, as before):

- every configured approval id must pass the approval decision record's own rule (the
  `approval:` prefix, then only `[a-z0-9._:-]`, at most the identifier bound):
  `policy_catalog_approval_invalid`. A catalog may declare a reference such as
  `daily-v12` or a URL that this rule refuses;
- every catalog task's `procedure_ref` must have a `procedure_manifest` binding:
  `procedure_manifest_entry_missing`;
- the set of `policy.facts.instances[].instance_id` must equal the set of configured
  instance aliases (`policy_instance_set_mismatch`), and every policy instance's `host_id`
  must be in `policy.resources.hosts` (`policy_instance_host_unknown`). These are the rules
  of the first policy cycle's input check (`policy_instance_metadata_untrusted`,
  `policy_resource_metadata_untrusted`), which still runs.

All four codes are stage `config_assemble`. Startup then plans the catalog transition and checks
the approval history before it activates anything (`contracts/client-interactions.md`).

The optional `policy.catalog_transition` (Workflow #361 A) asks for a switch to another
catalog id or a rollback to a generation that was active before:

```json
{"policy":{"catalog_transition":{"kind":"replace","expected_active_catalog_hash":"sha256:<64 hex>"}}}
```

`kind` must be `replace` (`catalog_transition_kind_unknown`) and the hash a lowercase
`sha256:` digest (`catalog_transition_invalid`), both stage `config_assemble`; unknown fields are
refused as everywhere else. Whether the transition applies is decided against the ledger
(see "Catalog Lineage" in `contracts/scheduling/README.md`): startup refuses
`catalog_transition_expectation_mismatch` when the expected hash is not the active generation,
`catalog_replace_version_not_newer` for a never-active generation of a catalog id at or below
a version of that id that was active, and `catalog_activation_not_newer` without the field
(its values name both generations, `active_catalog_id`, `_version`, `_hash` and
`configured_catalog_id`, `_version`, `_hash`, so the `replace` transition, expecting the
active hash, that would apply can be written from it; Workflow #378 A6a).
When present, the manifest carries `policy.catalog_transition.kind` and
`policy.catalog_transition.expected_active_catalog_hash` (`explicit`).

`policy.monitor` (Workflow #397: the I/O timeout and the retry of the policy monitor's own
request to its Runtime) is retired (Workflow #513 A2, `actingd-config` revision 45): since
Workflow #383 AO-7 the policy monitor wakes the driver from the host's business notifications
and sends no request to its Runtime, so nothing used its four keys (`io_timeout_ms`,
`retry_limit`, `retry_backoff_ms`, `retry_backoff_max_ms`). A file whose `policy` still names
`monitor` is refused as an unknown member (`config_decode_failed`), so the section comes out of
a configuration before it is deployed. The manifest carries no `policy.monitor.*` parameter,
and the codes `policy_monitor_request_retried`, `policy_monitor_retries_exhausted`,
`policy_monitor_runtime_identity_changed` and `policy_monitor_config_invalid` are retired in
0.12.130.

## Result

Exactly one JSON line is written to stdout on every exit, the v2 report
(Workflow #378 A6a): `{schema_version, outcome, report?}`. `outcome` is the full
`actingcommand.outcome.v1` envelope; with `ACTINGCOMMAND_DETAIL=codes` in the
environment it keeps only its registered names (`"detail":"codes"`), and
`report` is unchanged. A configuration that passes is `check_config_passed`
(success) with `report`, which holds the members v1 printed beside `status`, less
`warnings` and `mumu_root_unresolved`: what the check noted is a `note` link of
the outcome instead (described after the members below). v2 is the form v0.12.0
prints.

```json
{"schema_version":"actingcommand.actingd.check-config.v2","outcome":{"schema_version":"actingcommand.outcome.v1","code":"check_config_passed","category":"success","values":{},"causes":[{"code":"env_override_ignored","category":"warning","relation":"note","values":{"variable":"ACTINGCOMMAND_ADB_PATH"}}]},"report":{"config_path":"runtime.json","state_root":"D:/runtime/state","bind_host":"127.0.0.1","bind_port":0,"instance_count":3,"instances":[{"alias":"fixture.b","mode":"fixture_simulation","binding":"explicit","adb_host":null,"adb_port":null,"startup_package":null,"stuck_recovery":true,"stuck_recovery_cooldown_secs":600},{"alias":"mumu.c","mode":"device_registry","binding":"discovery_pending","instance_index":1,"instance_name":null,"startup_package":{"package":"D:/runtime/packages/neutral-startup.zip"},"stuck_recovery":true,"stuck_recovery_cooldown_secs":1800,"start_emulator":false},{"alias":"node.a","mode":"device_registry","binding":"explicit","adb_host":"127.0.0.1","adb_port":16384,"startup_package":null,"stuck_recovery":false,"stuck_recovery_cooldown_secs":600,"resource_package":{"path":"D:/runtime/packages/neutral.zip","kind":"file"}}],"policy_configured":false,"performance":{"pressure_start_samples":{"value":3,"source":"default"},"pressure_end_samples":{"value":5,"source":"explicit"}},"device_paths":{"nemu_folder":null,"nemu_ipc_dll":{"path":"D:/runtime/MuMuPlayer/nx_device/12.0/shell/sdk/external_renderer_ipc.dll","source":"explicit"},"droidcast_apk":null,"minitouch_path":null,"maatouch_path":null},"config_manifest":{"subsystems":[...],"parameters":[...]},"config_selection":{"config_sha256":"sha256:<64 hex>","defaults_sha256":"sha256:<64 hex>"},"not_checked":["vision_model_content","instruction_values"],"mumu_root":{"path":"D:/runtime/MuMuPlayer","source":"config"},"adb_default":null,"vision":null,"standard_packs":{"root":null,"root_problem":null,"games":[]},"policy_plan":{"state":"read","active":null,"driver":"off","configured":null,"plan":null,"approvals":null,"phase_ms":{"compile":0,"ledger":12,"projection":3,"approvals":1,"total":16}}}}
```

`config_manifest` for a zero-instance configuration that names only
`bind_host`, `bind_port` and the salt, with no `ACTINGCOMMAND_*` variable set
(the parameter list is shortened here to one entry per group; the real object
carries every key listed below):

```json
{"subsystems":[{"name":"frame_retention","enabled":true,"outcome":{"code":"config_subsystem_always_on","category":"info","values":{}}},{"name":"governance","enabled":true,"outcome":{"code":"config_subsystem_always_on","category":"info","values":{}}},{"name":"policy_driver","enabled":false,"outcome":{"code":"config_subsystem_section_absent","category":"info","values":{}}},{"name":"vision_provider","enabled":false,"outcome":{"code":"config_subsystem_section_absent","category":"info","values":{}}},{"name":"device_diagnostic","enabled":true,"outcome":{"code":"config_subsystem_always_on","category":"info","values":{}}},{"name":"performance_monitor","enabled":true,"outcome":{"code":"config_subsystem_always_on","category":"info","values":{}}},{"name":"mumu_discovery","enabled":false,"outcome":{"code":"config_subsystem_discovery_unbound","category":"info","values":{}}},{"name":"emulator_control","enabled":false,"outcome":{"code":"config_subsystem_discovery_unbound","category":"info","values":{}}},{"name":"runtime_fact_snapshot","enabled":true,"outcome":{"code":"config_subsystem_always_on","category":"info","values":{}}},{"name":"env_overrides","enabled":false,"outcome":{"code":"config_subsystem_flag_absent","category":"info","values":{}}}],"parameters":[{"key":"bind_host","value":{"type":"string","value":"127.0.0.1"},"source":"explicit","settable":false},{"key":"bind_port","value":{"type":"integer","value":0},"source":"explicit","settable":false},{"key":"secret_fingerprint_salt_bytes","value":{"type":"integer","value":64},"source":"explicit","settable":false},{"key":"allow_env_overrides","value":{"type":"boolean","value":false},"source":"default","settable":false},{"key":"governance.allowed_clients","value":{"type":"string","value":"any"},"source":"default","settable":false},{"key":"instances_count","value":{"type":"integer","value":0},"source":"explicit","settable":false},{"key":"instances_deferred_count","value":{"type":"integer","value":0},"source":"explicit","settable":false},{"key":"instances_startup_package_count","value":{"type":"integer","value":0},"source":"explicit","settable":false},{"key":"scheduler.lease_ttl_ms","value":{"type":"duration_ms","value":120000},"source":"default","settable":false},{"key":"policy_cadence.debounce_ms","value":{"type":"duration_ms","value":250},"source":"default","settable":false},{"key":"io_timeout_ms","value":{"type":"duration_ms","value":5000},"source":"default","settable":false},{"key":"maximum_frame_bytes","value":{"type":"integer","value":1048576},"source":"default","settable":false},{"key":"performance_control.escalation_samples","value":{"type":"integer","value":2},"source":"default","settable":false},{"key":"performance.monitor.sample_interval_ms","value":{"type":"duration_ms","value":2000},"source":"default","settable":false},{"key":"capacity_thresholds.hard_bytes","value":{"type":"integer","value":536870912},"source":"default","settable":false},{"key":"mumu_manager.control_timeout_ms","value":{"type":"duration_ms","value":60000},"source":"default","settable":false}]}
```

The frame cleaner always runs (Workflow #513 A1, `actingd-config` revision 44,
retired the switch `frame_retention_enabled` and, with it,
`device_diagnostic_mode`, whose one value was `shadow`; a file that names either
is refused as an unknown member, `config_decode_failed`). The `frame_retention`
subsystem is reported `config_subsystem_always_on`, and neither key is a
parameter. The frame cleaner (Workflow #375 R5d, `contracts/ledger-store.md`,
"Frame cleaner") removes due frames and moves error and Lab frames into
`<state root>\kept\` within 2 s of the start: its first sweep covers every
historical frame that is due, and it does not wait for low disk capacity. It
records nothing in the ledger, so the first removal or move makes the state root
one-way: an earlier Runtime refuses to start on it. Startup also completes
previously committed pending `EvictionIntent` records. The manifest reports
effective configuration, not evidence that a sweep or deletion has occurred.

The failed-run keys `frame_retention_failed_run_successes` (K) and
`frame_retention_failed_run_days` (T) are retired (Workflow #382 L-5b), with the
K/T policy they configured (`contracts/ledger-store.md`). A configuration that
still names either one is refused as an unknown member when it is loaded, by a
start and by `check-config` alike (`config_decode_failed`, before any
assembly); `config.parameters` no longer reports them, and an instruction that
names one is `config_key_unknown`. Frames of failed runs follow the frame
classes.

`frame_retention_dedup_error` (boolean, default `true`) and
`frame_retention_dedup_lab` (boolean, default `false`) are the frame classes'
two dedup switches (Workflow #375 R5c, `contracts/ledger-store.md`, "Frame
classes"). Ordinary frames are always deduplicated and have no switch. With
`frame_retention_dedup_error` on, each 30 s error window drops its interior
near-duplicates; with `frame_retention_dedup_lab` on, Lab output drops its
interior near-duplicates, except Lab operation evidence. A change applies only
to frames not yet moved into a kept folder. Omission and explicit values keep
their `default` or `explicit` sources in the manifest. They are actingd-config
revision 4 (`contracts/component-interfaces.md`): a Runtime up to v0.11.4
refuses a file that names either key, and a file that names neither keeps its
revision.

The members of `report`:

- `config_path` is the path as given; `state_root` is the configured value,
  neither resolved nor inspected.
- `bind_port` `0` means the OS chooses the listening port.
- `instances` lists the assembled registry in alias order. `mode` is
  `device_registry` or `fixture_simulation`. `binding` is `explicit` for a
  configured entry, whose `adb_host` and `adb_port` are the configured ADB
  target of a device entry and `null` for a fixture entry and for a handset
  (Workflow #398 RD-1b: addressed by its serial, see "Devices"), or
  `discovery_pending` for an instance bound by `instance_index` or
  `instance_name`, which echoes that key (the other key is `null`) and carries
  no ADB fields: the target is completed by one `MuMuManager` discovery inside
  host startup (see `contracts/provider-startup.md`), which this command never
  runs. Nothing is probed and no serial is parsed. `startup_package` is the
  instance's `startup_package { package }` declaration as assembled (slice
  #316-B3, `contracts/application-lifecycle.md`): the locator with a relative
  path resolved against the configuration file's directory, or `null` when none
  is declared. Workflow #336 PKG-S4 (option 丙): the declaration names the
  package by its path only; one that still names `expected_sha256` fails
  `config_decode_failed`. The package is neither opened nor hashed here;
  admission happens when the package runs. A `startup_package` on a fixture
  instance fails assembly with `instance_config_invalid`; a non-absolute locator
  or a request the contract refuses fail with `startup_package_path_invalid`,
  `startup_package_invalid`. `stuck_recovery` and `stuck_recovery_cooldown_secs`
  are the instance's effective stuck-recovery ladder settings (slice #316-B4,
  `contracts/emulator-control.md`, "Stuck-recovery ladder"): the configured
  values or the `recovery_ladder` section's `enabled` and `cooldown_secs`
  (Workflow #387 D1c; defaults file `true` and `600`), on every instance. A cool-down
  outside `1..=86400` fails assembly with `stuck_recovery_cooldown_invalid`;
  `false` turns the ladder off for the instance, and a fixture instance never
  starts one. The same values are the manifest parameters
  `instance.<instance_id>.stuck_recovery` and
  `instance.<instance_id>.stuck_recovery_cooldown_secs` (see `config_manifest`).
  A `discovery_pending` entry also carries `start_emulator` (Workflow #369 S6a):
  `true` when the instance names `start_emulator: true`, `false` otherwise (see
  "Discovery-bound instances"); an `explicit` entry has no such member.
  `resource_package` is present only on an instance
  that declares one: the admitted `{ path, kind }` (see "Instance resource
  package"); an instance without the field carries no `resource_package` key.
  Workflow #384 D2-S2: `recognition_package` is present only on an instance
  that binds one: `{ package, fact_keys }`, the resolved location and the keys
  its reading marks write (see "Recognition maintenance package").
- `policy_configured` states whether a `policy` section was assembled.
- `performance` echoes the effective pressure streaks of the performance
  monitor (see "Performance and device paths"): `pressure_start_samples` and
  `pressure_end_samples`, each `{ value, source }` with `source` `explicit`
  when the file's `performance` section named it and `default` otherwise. The
  values are read from the manifest, so they equal the
  `performance.pressure_start_samples` / `performance.pressure_end_samples`
  parameters there and what the Lab's `config` shows after startup.
- `device_paths` echoes the daemon-level device tool paths, always with all
  five names (`nemu_folder`, `nemu_ipc_dll`, `droidcast_apk`,
  `minitouch_path`, `maatouch_path`): `{ path, source: "explicit" }` for a
  configured path, `null` for an absent one (the injected environment variable
  when `allow_env_overrides` is `true`, else discovery or the bundled tool, then
  applies; nothing discovered or injected is reported here).
- `config_manifest` is the in-memory runtime configuration manifest exactly
  as `assemble` hands it to the host (`RuntimeConfigManifest`, see
  `contracts/runtime-fact-store.md`, "Producers"); at startup the daemon
  records it as the program facts `config.subsystems` and
  `config.parameters.<section>`, which the Lab's `facts --program` returns
  whole and the Lab's `config` returns on their own. Every parameter
  carries `settable` (Workflow #387 D1b). Printing it here has no side effect.
- `config_selection` (Workflow #387 D1b): what startup records as the program
  fact `config.selection`: `config_sha256` and `defaults_sha256`
  (`sha256:<hex>`) and, for an installed Runtime, `config_generation`. The
  exact-SHA build compares `defaults_sha256` with the shipped
  `actingd.defaults.json`. This command reads only the files: the instruction
  values a running Runtime holds are not read, and `not_checked` names
  `instruction_values` ([runtime-config.md](runtime-config.md)).
  - `subsystems` (`name`, `enabled`, `outcome`): `outcome` says why the
    subsystem is on or off, as a registered code (ledger revision 3, Workflow
    #378 A3: it replaced the former prose `reason` inside check-config v1,
    without a schema bump; v2, Workflow #378 A6a, is the form v0.12.0 prints and
    keeps it). It is an outcome in record form, `{ code, category, values, causes }`:
    `category` is `info` for every code below, `values` is always present (`{}`
    when empty) and `causes` only when the outcome has links. The codes:
    - `config_subsystem_configured`: the flag is `true` or the section is
      present.
    - `config_subsystem_configured_off`: the flag is `false`.
    - `config_subsystem_flag_absent`: the file does not name the flag, so its
      default applies.
    - `config_subsystem_section_absent`: the file has no section for the
      subsystem.
    - `config_subsystem_always_on`: the Runtime always runs the subsystem.
    - `config_subsystem_discovery_bound`: at least one instance is bound by
      `instance_index` or `instance_name`; the value `count` is how many.
    - `config_subsystem_discovery_unbound`: no instance is bound that way.

    The subsystems, in this order:
    - `frame_retention`: always on (`config_subsystem_always_on`; Workflow
      #513 A1 retired its flag `frame_retention_enabled`).
    - `agent_wake` (Workflow #432 AGT-1a): this row is there only with an
      `agent_wake` section. `config_subsystem_configured` or
      `config_subsystem_configured_off` by `agent_wake.enabled`, with a `note`
      link for what is wrong with the channel registry ("Agent wake" below).
      Workflow #513 A3 (`actingd-config` revision 46) retired the row
      `agent_dispatcher` that stood before it with its section: a file that
      names `agent_dispatcher` is refused as an unknown member
      (`config_decode_failed`).
    - `governance`: always on (`config_subsystem_always_on`). With a
      `governance` section the value `count` is the size of the effective
      allow-list; without one there is no `count` (any well-formed card is
      accepted). See "Governance".
    - `policy_driver` (the `policy` section) and `vision_provider` (the
      `vision` section): `config_subsystem_configured` or
      `config_subsystem_section_absent`.
    - `device_diagnostic` and `performance_monitor`: always on
      (`config_subsystem_always_on`). The device diagnostic mode is always
      `shadow` and is no parameter (Workflow #513 A1); the sample interval is
      the parameter `performance.monitor.sample_interval_ms`.
    - `mumu_discovery` and `emulator_control`: on only when at least one
      instance is bound by `instance_index` or `instance_name`
      (`config_subsystem_discovery_bound` with `count`, else
      `config_subsystem_discovery_unbound`).
    - `runtime_fact_snapshot`: always on (`config_subsystem_always_on`); it
      rides the performance monitor thread.
    - `condition_edges` (SCH-M CF-1): always on (`config_subsystem_always_on`).
      The Runtime reads the catalog edge members `since_own_run` and
      `once_per_reading` ([scheduling/README.md](scheduling/README.md),
      "Condition edges"); the catalog generator writes them only for a Runtime
      that names this row.
    - `resource_reading_time` (SCH-M CF-2): always on
      (`config_subsystem_always_on`). The Runtime admits completion-time
      reading marks (`timestamp_ms`) and publishes their times
      ([resource-readings.md](resource-readings.md), "Completion times");
      a pack that declares one is placed only on a Runtime that names this
      row.
    - `standard_pack_schedule` (ROUT-L RL-1b): always on
      (`config_subsystem_always_on`). The scheduler workbench composes the
      standard packs' `schedule.json` when the `policy` section names no
      `catalog` ([standard-pack-schedule.md](standard-pack-schedule.md), "The
      scheduler workbench (RL-1b)"); a `schedule.json` that requires it is
      composed only by a Runtime that names this row.
    - `fact_reference` (#386 CF-4): always on (`config_subsystem_always_on`).
      The Runtime reads a `fact` predicate whose value is another fact of its
      scope plus an offset ([scheduling/README.md](scheduling/README.md),
      "Fact references"); a `schedule.json` whose rule writes one requires it,
      so it is composed only by a Runtime that names this row.
    - `pool_fact_reference` (#386 CF-5): always on
      (`config_subsystem_always_on`). The Runtime reads a pool's `capacity` and
      a `resource_projection`'s `value` written as a fact of the pool's scope
      plus an offset ([scheduling/README.md](scheduling/README.md), "Pool fact
      references"); a `schedule.json` that writes either requires it, so it is
      composed only by a Runtime that names this row.
    - `pool_lines` (SS-2h, since 0.12.46, register §1.289): always on
      (`config_subsystem_always_on`). The Runtime reads a pool's `stop_line`
      and `hard_line`, each a fact of the pool's scope plus an offset or a
      constant, and keeps the capped spending order
      ([scheduling/README.md](scheduling/README.md), "Pool lines", "Capped
      spending order"); a `schedule.json` whose pool writes them requires it,
      so it is composed only by a Runtime that names this row.
    - `benefit_fixed_value` (#428 SCHED-C1a, since 0.12.52, register §1.299):
      always on (`config_subsystem_always_on`). The Runtime reads a task's
      `benefit_fixed_value_milli`, its fixed value, the known net benefit of a
      judged rule less the cost of what it consumes
      ([scheduling/README.md](scheduling/README.md), "Fixed values written in
      the pack"); a `schedule.json` whose rule writes `fixed_value_milli` or
      whose pool writes `valuation_origin` requires it, so it is composed only
      by a Runtime that names this row.
    - `pool_trigger_line` (#428 SCHED-C1c, since 0.12.53, register §1.299):
      always on (`config_subsystem_always_on`). The Runtime reads a pool's
      `trigger_line`, the reading at which its capped episode begins (the
      capacity without one; [scheduling/README.md](scheduling/README.md), "Pool
      lines", "The trigger line"); a `schedule.json` whose pool writes it
      requires it beside `pool_lines`, so it is composed only by a Runtime that
      names this row.
    - `pool_list_rows` (#455 P2, since 0.12.79, register §1.505): always on
      (`config_subsystem_always_on`). The Runtime gives a pool whose
      `observation` is of the kind `list_rows` its reading, computed from its
      instance's list before each evaluation
      ([scheduling/README.md](scheduling/README.md), "A pool read from rows of
      a list"); a `schedule.json` whose pool writes the kind requires it, so it
      is composed only by a Runtime that names this row.
    - `pool_target_defaults` (#455 B3-P, since 0.12.82, register §1.522):
      always on (`config_subsystem_always_on`). The Runtime reads a pool's
      `target_defaults`, the step and the importance a goal on a pool without a
      valuation takes when it carries none of its own
      ([scheduling/README.md](scheduling/README.md), "A goal's step and
      importance on a pool without a valuation"); a `schedule.json` whose pool
      writes it requires it, so it is composed only by a Runtime that names
      this row, and the installer's plan refuses a rollback below 0.12.82 while
      an installed or kept schedule requires it.
    - `pool_spend_line` (#455 SL1, since 0.12.97, register §1.540): always on
      (`config_subsystem_always_on`). The Runtime reads a pool's `spend_line`,
      which says a line governs the pool's spending, and judges a task that
      consumes such a pool with that consumption costing nothing while no line
      is set ([scheduling/README.md](scheduling/README.md), "A pool whose
      spending a line governs"); a `schedule.json` whose pool writes it requires
      it, so it is composed only by a Runtime that names this row, and the
      installer's plan refuses a rollback below 0.12.97 while an installed or
      kept schedule requires it.
    - `pool_goal_tiers` (#455 RR3b, since 0.12.98, register §1.542): always on
      (`config_subsystem_always_on`). The Runtime reads a pool's `goal_tiers`,
      which weighs the part of a goal's gap the recorded characters need by its
      own importance and caps the part a stored goal asks beyond it
      ([scheduling/README.md](scheduling/README.md), "A goal's gap in two
      parts"); a `schedule.json` whose pool writes it requires it, so it is
      composed only by a Runtime that names this row, and the installer's plan
      refuses a rollback below 0.12.98 while an installed or kept schedule
      requires it.
    - `fixed_value_any` (#503 FIXV, since 0.12.101, register §1.550): always on
      (`config_subsystem_always_on`). The Runtime reads a task's fixed value of
      either sign, 0 included, and beside a production of a pool whose
      valuation is a block or the pending marker, the fixed value then the
      task's base value alone and the productions feeding only its goal terms
      ([scheduling/README.md](scheduling/README.md), "Fixed values written in
      the pack"); a `schedule.json` whose rule writes a fixed value of 0 or
      below, or a fixed value beside such a production, requires it beside
      `benefit_fixed_value`, so it is composed only by a Runtime that names this
      row, and the installer's plan refuses a rollback below 0.12.101 while an
      installed or kept schedule requires it.
    - `catalog_business` (#477 CV-2, since 0.12.80, register §1.508): always
      on (`config_subsystem_always_on`). The composer takes a game root's
      business part (each rule's effects, fixed value and marks) from its
      version 2 `pack-catalog.json`
      ([standard-pack-schedule.md](standard-pack-schedule.md), "`requires`");
      a `schedule.json` whose rules write none of it requires it, so it is
      composed only by a Runtime that names this row. check-config's preview
      of the schedule composes such a root with its catalog, and names
      `pack-catalog.json` in a refusal of a part taken from there.
    - `rule_variables` (Workflow #500 SV-2, since 0.12.81, register §1.511):
      always on (`config_subsystem_always_on`). A dispatch of a rule hands its
      run the values the rule carries for its package's variables (its
      `variables`, source `rule`), and a rule whose value is not the one set on
      the application waits (`goal_value_excludes_rule`), as does one whose
      value its package's declaration in force no longer takes
      (`goal_value_rule_refused`)
      ([standard-pack-schedule.md](standard-pack-schedule.md), "A rule's
      variable values"); a `schedule.json` any of whose rules carries the member
      requires it, so it is composed only by a Runtime that names this row. The
      installer's plan reads the name as it reads every name `requires` lists
      ([install-cli.md](install-cli.md), "Subsystems the schedules require").
    - `clock_monthly` (#477 CK-1, since 0.12.83, register §1.510): always on
      (`config_subsystem_always_on`). The Runtime reads a clock of the kind
      `monthly`, minute M of day D (1 to 28) of every calendar month in its
      source's local time ([scheduling/README.md](scheduling/README.md),
      "Clock Sources"); a `schedule.json` whose rule's clock or timeline event
      writes one requires it, so it is composed only by a Runtime that names
      this row, and the installer's plan reads the name as it reads every
      other.
    - `trigger_once_per_window` (since 0.12.181, the coordinator's ruling of
      12-20): always on (`config_subsystem_always_on`). The Runtime reads a
      `once_per_window` predicate, true while the task has not ended
      successfully in its instance's current activity window
      ([scheduling/README.md](scheduling/README.md), "Once per activity
      window"); a `schedule.json` whose rule writes one requires it, so it is
      composed only by a Runtime that names this row, and the installer's plan
      reads the name as it reads every other.
    - `consumption_fact` (#428 SCHED-C1f1, since 0.12.54, register §1.303):
      always on (`config_subsystem_always_on`). The Runtime reads a `consumes`
      entry's `amount` written as a fact with a fallback, one run's amount read
      at each evaluation from the instance's fact
      ([scheduling/README.md](scheduling/README.md), "A run's consumption read
      from a fact"); a `schedule.json` whose rule writes one requires it, so it
      is composed only by a Runtime that names this row.
    - `queue_wait` (Workflow #437 ORD-1a, since 0.12.60, register §1.352):
      always on (`config_subsystem_always_on`). The Runtime reads a task's
      `max_queue_wait_ms`, the longest time a candidate of the task may wait
      in its device's queue while another application of the device is in
      front ([scheduling/v2/README.md](scheduling/v2/README.md)); a
      `schedule.json` whose rule writes it requires it, so it is composed only
      by a Runtime that names this row.
    - `reset_exclusions` (Workflow #411 P19, since 0.12.25): always on
      (`config_subsystem_always_on`). The Runtime reads a timeline event's
      `excludes_fact_prefixes`, and its resets never clear a task's own last
      result for the task's own edges
      ([scheduling/README.md](scheduling/README.md), "Reset exclusions and the
      task's own last result"); a `schedule.json` whose event writes the
      member requires it, so it is composed only by a Runtime that names this
      row.
    - `fact_unknown_probe` (SS-5, since 0.12.32): always on
      (`config_subsystem_always_on`). The Runtime reads a `fact` predicate's
      `on_unknown: probe`: a fact only the task's own package reads admits the
      task once per unknown period ([scheduling/README.md](scheduling/README.md),
      "Self-read fact probe"); a `schedule.json` whose rule writes the member
      requires it, so it is composed only by a Runtime that names this row.
    - `expected_runtime` (SCH-M ED-2): always on
      (`config_subsystem_always_on`). The Runtime keeps the run-duration
      samples (`health.run_duration`) and dispatches by the expected duration
      E ([scheduling/README.md](scheduling/README.md), "Settlement Feedback And
      Eligibility Age"); the catalog generator emits catalog v35 only for a
      Runtime that names this row.
    - `scheduling_blackout` (Workflow #386 SR-4a2): always on
      (`config_subsystem_always_on`), with `count` the number of entries of
      `scheduling.blackout.host`. The policy reads blackouts of all three
      sources (the host list, each instance's own list and catalog
      `maintenance` events) and the day-boundary fit
      ([scheduling-blackout.md](scheduling-blackout.md), "Order of the
      deferrals"); a catalog generator emits `maintenance` events only for a
      Runtime that names this row.
    - `env_overrides`: on only when `allow_env_overrides` is `true`
      (`config_subsystem_configured`, `config_subsystem_configured_off` or
      `config_subsystem_flag_absent`). When the flag is off, the outcome
      carries one `note` link per ignored variable: the outcome
      `env_override_ignored` (category `warning`) with the value `variable`.
      See "Environment overrides".
    - `external_runners` (Workflow #501 S2 fix round 2): this row is there
      only with an `external_runners` member (`{}` included), right after
      `env_overrides`.
      `config_subsystem_configured`, enabled when at least one runner the
      section names passed the start's look at its files, with one `note` link
      `external_runner_unavailable` per runner set aside (see "External
      runners"). It is what the start found; the host's recheck before each
      start of a program decides whether it runs.

    The `config.subsystems` program fact holds one row per subsystem: `name`,
    `enabled`, `code` (the outcome's code) and each scalar value of the
    outcome under its own key (`count` where present). A row carries no links;
    instead the `env_overrides` row names the `variable` of each `note` link
    under `ignored_variables`, comma-separated in link order, so an ignored
    variable is never silent.
  - `parameters` (`key`, `value`, `source`): the effective values of
    `bind_host`, `bind_port`, `frame_retention_dedup_error`,
    `frame_retention_dedup_lab`, `secret_fingerprint_salt_bytes` (the byte
    length only; the salt itself is never printed), `allow_env_overrides`
    (boolean, default `false`), `governance.allowed_clients` (string: the
    effective allow-list joined with `,`, which always includes
    `actingd-policy-driver`, or `any`; `explicit` when the file has a
    `governance` section, see "Governance"), `mumu_root` (only when
    set), `device_paths.<name>` (only the configured ones, see "Performance
    and device paths"), `instances_count`, `instances_deferred_count`,
    `instances_startup_package_count` (instances declaring a startup package),
    the per-instance keys below, the
    `capacity_thresholds.*` bytes, every key of the `performance` section
    (Workflow #385 P-c, [runtime-config.md](runtime-config.md), "The performance
    section"; the pressure streaks are `performance.pressure_start_samples` /
    `performance.pressure_end_samples`); plus the values the daemon
    applies without a file field: `scheduler.*`, `policy_cadence.*`,
    `io_timeout_ms`, `maximum_frame_bytes`, `performance_control.escalation_samples`,
    `.recovery_samples`, `.transition_cooldown_ms` and `mumu_manager.*`. Per
    configured instance, in declaration order (Workflow #318, cfg3):
    `instance.<instance_id>.stuck_recovery` (boolean) and
    `instance.<instance_id>.stuck_recovery_cooldown_secs` (integer), keyed by
    the registry's bounded `instance_id` (`instance_<32 hex>`; an alias may
    exceed the 128-byte key bound), each `explicit` when the instance named
    the field; since Workflow #387 D1b the configuration mechanism resolves
    them (`instances[]` entry with the same `instance_id`); a field the
    instance does not name takes the `recovery_ladder` section's value. Workflow #398
    RD-1b adds `instance.<instance_id>.device_kind` (string, `emulator` or `handset`,
    not settable) for an instance that names `device`, and nothing for one that does
    not (see "Devices"). Workflow #369 S6a adds `instance.<instance_id>.start_emulator`
    (boolean, `explicit`; not settable until Workflow #429 R-3, settable since 0.12.39,
    [runtime-config.md](runtime-config.md), "Starting an instance's emulator") for an instance
    that names `start_emulator`, and nothing for one that does not (default `none`: off). This
    command checks the file alone: a `true` on an instance not bound by discovery is refused here
    as `start_emulator_requires_discovery_binding` (below), the same rule the running Runtime
    applies to an instruction as `config_value_invalid` (`discovery_binding_required`). Workflow
    #453 S2 adds `instance.<instance_id>.start_paused` (boolean, `explicit`, not settable,
    `actingd-config` 31; [runtime-config.md](runtime-config.md), "An entry that starts paused")
    for an instance that names `start_paused`, and nothing for one that does not (absent is
    `false`); a non-boolean does not decode (`config_decode_failed`). Workflow #398 RD-4 adds
    `instance.<instance_id>.recovery_ladder_profile` (string, `explicit`, settable) for an
    instance that names `recovery_ladder_profile`, the ladder profile it climbs by, and nothing
    for one that does not; a name no profile of the `recovery_ladder` section has fails assembly
    with `recovery_ladder_config_invalid`. #402 HS-1 (since 0.12.39) adds, beside
    `device_kind`, `instance.<instance_id>.touch_backend` and
    `instance.<instance_id>.capture_backend` (string, `explicit`, not settable until HS-2) for
    every device instance, by the device layer's own names (touch `adb` is reported as
    `adb_shell_input`), and nothing for a fixture; the per-instance section's check refuses a
    backend the instance's kind does not have (`backend_kind_unsupported`) and Nemu touch beside
    another capture backend (`backend_pair_required`), each `config_value_invalid`, though an
    entry that breaks either is refused earlier with its own code (see "Discovery-bound
    instances" and "Devices"). They form
    the section `instance`, which with every other section counts against its own
    256-parameter bound ([runtime-config.md](runtime-config.md)). Workflow #387
    D1c adds, before the per-instance keys, the sections the mechanism resolves:
    the 18 `recovery_ladder.*` keys (Workflow #398 RD-4 adds
    `rules.start_beyond_profile`, `profiles` and `kind_profiles`) and
    `host_claims.renewal_slack_ms` (settable,
    `default` from `actingd.defaults.json` unless the file names them; a list is
    one parameter of canonical JSON text) and `standard_packs.root` when the
    file names it (not settable). A `recovery_ladder` section that breaks a rule
    fails assembly with `recovery_ladder_config_invalid`
    ([runtime-config.md](runtime-config.md), "The recovery ladder section"). Every
    value of the other keys is read back from the assembled `RuntimeHostConfig` (Workflow #318,
    cfg2), never copied from a library `Default`; a host that cannot report
    one (no performance monitor configuration installed) fails assembly with
    `config_manifest_incomplete`; a key the configuration key table does not
    have fails it with `config_key_unknown`, and a section that fails its
    whole-section check with `config_value_invalid`. `source` is `explicit` when the file named
    the value and `default` otherwise; `discovered` is reserved and not
    produced yet (`instruction` exists only in the running Runtime's facts).
    `settable` says whether an instruction may change the key while the
    Runtime runs. A `value` is a typed scalar (`string`, `integer`,
    `boolean`, `duration_ms`).
- `not_checked` lists what this command did not validate. It always starts
  with `vision_model_content` (a model's files are read, hashed and loaded only
  on its first use, see "Vision root") and `instruction_values` (the settings a
  running Runtime holds by instruction; Workflow #387 D1b). `state_root_absent` is appended when
  the configured state root does not exist (see "Catalog plan"); an existing
  state root is read. Since Workflow #336 PKG-S1 every `resource_package` is
  admitted in full by its path (see "Instance resource package"), so no package
  entry is ever added here.
  `mumu_discovery` is appended when no MuMu install root could be resolved
  (`mumu_root` is `null`).
- `mumu_root` is always present, `null` when no MuMu install root could be
  resolved; the resolution's failure is then a `note` link of the outcome (v1's
  `mumu_root_unresolved`; see "MuMu install root").
- `adb_default` is always present: `null` when the daemon does not run from an
  install root, otherwise `{ path, state }` for the install root's adb, with
  `state` `ok`, `missing` or `sha256_mismatch` (see "Default ADB"). It is
  computed whenever an install root is recognised, also for a configuration
  with no instance; a state other than `ok` fails the check only when an
  instance uses that adb.
- `vision` is always present: `null` without a `vision` section, otherwise
  the listed vision root `{ root, execution_provider, onnxruntime_library,
  ocr_models, nn_models }`, and for `execution_provider` `directml` also
  `directml` (Workflow #407 GPU-1 D; see "Vision root").
- `standard_packs` is always present (Workflow #373 NAV-6): `{ root,
  root_problem, games }`, `root` `null` without a `standard_packs` section (see
  "Standard packs").
- `standard_pack_schedule` is present when the configuration has a `policy`
  section (ROUT-L RL-1b): `{ composer_mode, games, rules, pools, profiles,
  events, unclassified, problems, left_out, rules_digest }`, the composition the scheduler
  workbench would make for the configured instances from the game roots below
  `standard_packs.root`, in either mode; `composer_mode` is `true` when the
  `policy` section names no `catalog`. Each refused `schedule.json`
  (`standard_pack_root_invalid`) is in `problems` and is also a note of
  `check_config_passed`; a game in use whose game root is broken is in
  `left_out` (its problem is `standard_packs`'s). Workflow #453 S5b (since
  0.12.73; register §1.474): `rules_digest`, the composition's rules digest
  (`StandardPackComposition::rules_digest`, the digest the scheduler workbench
  records as a generation's `rules_digest` and by which it decides whether a
  check activates a new generation), `null` when the composition is refused.
  The preview composes with catalog version 1 and the workbench with the
  ledger's head plus one; the version enters the catalog's hash, not the
  digest, which covers the compiled items and the procedure manifest. The
  rescue module's check after a placement compares it with the running
  Runtime's generation ([install-cli.md](install-cli.md), "The composition
  after a placement"). The member is new in the report; its schema is
  unchanged.
- `state_root_installation` is always present (Workflow #453 S11, since 0.12.60,
  [state-root-installation.md](state-root-installation.md)): what the state root's record
  `installation.json` says for the installation the configuration belongs to, judged as the start
  judges it and read only (nothing is minted or written). The installation root is the root
  `--install-root` names, else the directory of `--config`, each only when it holds the
  installer's own `install\state.json`. `not_installed`: there is none, and nothing is read;
  `unclaimed`: the state root holds no record; `claimed_by_this`: the record names this
  installation. The contract's two other states refuse the configuration with the start's codes
  at stage `config_state_root`, so they are never a value: `claimed_by_other` is
  `state_root_installation_mismatch` (`path` the state root, `at_unix_ms` the record's claim time;
  another installation's record, or a record while this installation has no identity file) and
  `record_invalid` is `state_root_installation_record_invalid` (`path` the file that cannot be
  read or has another shape). The check comes after the recognition bindings and the notes and
  before the catalog plan. The member is new in the report; its schema is unchanged.

ROUT-L RL-1c (#411; v0.12.20): in composer mode (a `policy` section without
`catalog`) the notes check-config computes over the configured catalog and
`policy.procedure_manifest` (`fact_reader_missing`, `pack_admission_suspended`
and `policy_remedy_declaration_unusable`, below) are computed over what the
configuration schedules instead: the composition the scheduler workbench makes
for the configured instances from the game roots below `standard_packs.root`
(the same composer, the same games in use, the configuration manifest's
subsystems), with its procedure bindings as the workbench installs them (each
`package.<package_id>` at its package's place below its game root). A game
whose root is broken or whose `schedule.json` is refused is left out of it (its
problem is the `standard_packs` or `standard_pack_schedule` note); a
composition refused as a whole gives none of these notes, as a catalog that
does not compile gives none.

What the check noted is not a member of `report`: each is one `note` link of
`check_config_passed` (Workflow #378 A6a; v1's `warnings` strings and
`mumu_root_unresolved`), in this order:

- one `env_override_ignored` (warning, value `variable`) per `ACTINGCOMMAND_*`
  fallback variable that is set while `allow_env_overrides` is off, in the order
  of "Environment overrides";
- the MuMu resolution's failure when `mumu_root` is `null` (see "MuMu install
  root");
- Workflow #398 RD-1b: one `device_binding_unused` (info, value `alias`) per
  alias the private binding file binds that no handset of the configuration has,
  in file order (see "Devices");
- Workflow #453 S2: one `ledger_tag_key_unclassified` (warning, value
  `fact_key` `host.start_pause_applied`) when an entry declares `start_paused`
  `true` and `ledger_observer.tag.workbench_patterns` in effect (the file's own
  list) leaves that key out. Today's start still reads the fact (it replays the
  program facts from the snapshot and every later record whatever the tags; the
  list decides only the index row and the synchronous write); the note asks for
  the key because the rule for program state is tagged records and a later
  ledger change is to load by tag ([runtime-config.md](runtime-config.md), "An
  entry that starts paused"); a configuration without the member is not read
  for it;
- Workflow #501 S2 fix round 2: one `external_runner_unavailable` (warning,
  values `external_runner`, `external_runner_file`, `state`) per external runner
  whose program or a file is missing, unreadable or of another digest, or
  (External runners R1; also `keys`) whose folder does not hold on the disk, in
  identifier order (see "External runners"); then, since 0.12.194, one
  `external_runner_not_attached` (info, value `external_runner`) per external
  runner that is attached to no application, in identifier order;
- since 0.12.190: one `config_live_view_stream_instance_unusable` (warning,
  values `config_key` `live_view.display_stream.instances`, `alias` the entry,
  `config_value_problem` `instance_unknown` or `emulator_required`) per entry of
  the file's list that does nothing, in the list's order
  ([live-view.md](live-view.md), "The managed stream");
- Workflow #373 NAV-6: the root's problem when the standard-pack root itself
  cannot be listed, then the problem of each broken game root (see "Standard
  packs");
- Workflow #407 GPU-1 D: for a `directml` section DirectML cannot run, one
  `vision_gpu_unavailable` (warning, values `execution_provider`,
  `gpu_unavailable_reason`, `gpu_fallback`, `stage` `config_vision`; see
  "DirectML" under "Vision root");
- Workflow #384 D2-S2: one `fact_reader_missing` (warning, values
  `instance_id`, `fact_key`, `task_id`) per realistic fact a catalog task reads
  in an instance's scope that the instance's reader does not mark, or that an
  instance without a reader cannot refresh (see "Recognition maintenance
  package");
- Workflow #386 SR-3: with `scheduling.pack_admission.check_in_check_config` on
  (the default), this Runtime's kernel admits every package
  `policy.procedure_manifest` locates, each location once, and each package it
  refuses with a code of `scheduling.pack_admission.suspend_codes` is one
  `pack_admission_suspended` note (`package_id`, `actual_digest` its content
  hash measured right after the refusal, `failure_code`, `runtime_commit`); any
  other refusal gives no note (the dispatch reports it). Nothing is written
  ([policy-suspension.md](policy-suspension.md), "Task package suspension");
- Workflow #411 B15 R7 ([remedies.md](remedies.md) sections 7.1 and 10): with a
  policy, the remedy table is built from the packages `policy.procedure_manifest`
  locates, for the instances of the policy inputs, and each finding is one
  `policy_remedy_declaration_unusable` note (`remedy_problem`
  `capability_unbound`, `cycle` or `parameters_mismatch`, with `task_id`,
  `outcome_key`, `need`, and `capability`, `instance_id`, `package_id` where
  known); then each row of `scheduling.remedy.choices` and of each
  `instance.<instance id>.scheduling.remedy.choices` the file sets whose names
  the bound packages do not declare is one such note: `choice_invalid` with
  `need` (and `capability` when the need is declared but does not list it),
  `parameter_invalid` with `capability`, and `instance_id` for an instance's own
  list; each row's note also writes a developer line on stderr naming the list's
  key and the row. A package that cannot be read gives no note (the dispatch
  reports it) but, as at run time, the developer line
  `actingd remedy_table unreadable code=<code> tasks=<tasks> path=<path>` on
  stderr. Nothing is written.

A note is not a failure, even one whose own category is `error` (a MuMu
resolution failure, a standard-pack problem, `pack_admission_suspended`): the
outcome stays `check_config_passed` and the exit code `0`.

```json
{"schema_version":"actingcommand.actingd.check-config.v2","outcome":{"schema_version":"actingcommand.outcome.v1","code":"config_decode_failed","category":"error","values":{"stage":"config_load"}}}
```

A refused configuration prints no `report`. Its outcome is the code startup
would fail with; the value `stage` names the check that refused it, a
registered location (Workflow #378 A6a: v1's `error {code, stage, detail}` and
the stage tokens `load`, `assemble`, `vision`, `validate` and `resource_package`
are gone), and its other values and links name what was refused. The stage is
`config_load`
(`config_unavailable`, `config_size_invalid`, `config_read_failed`,
`config_decode_failed`), `config_assemble` (the typed configuration codes, for example
`config_invalid`, `bind_host_not_loopback`, `duplicate_instance_alias`,
`duplicate_instance_id`, `stuck_recovery_cooldown_invalid`, `invalid_pressure_samples`,
`device_path_invalid`,
`instance_binding_key_invalid`, `mumu_root_invalid`,
`scheduled_execution_instance_unknown`, `policy_catalog_approval_mismatch`,
`policy_catalog_approval_invalid`, `procedure_manifest_entry_missing`,
`policy_instance_set_mismatch`, `policy_instance_host_unknown`,
`catalog_transition_kind_unknown`, `catalog_transition_invalid`,
`procedure_package_not_regular`,
`procedure_package_container_unsupported`, `governance_capability_retired`,
`governance_allowed_clients_invalid`, `config_manifest_value_out_of_range`, `config_manifest_invalid`,
`config_manifest_incomplete`, `vision_provider_manifest_retired`,
`vision_config_invalid`, the `prerequisite_package*` and `return_home_package*` codes
of "Prerequisite packages", the device codes `device_config_invalid`,
`device_binding_file_invalid` and, after the typed assembly, `device_binding_missing`
of "Devices", `start_emulator_requires_discovery_binding` (Workflow #369 S6a, with
the value `alias`), and after the typed assembly the install root's
adb check `adb_install_missing` / `adb_install_mismatch`, see "Default ADB"),
`config_vision` (`vision_root_unavailable`,
`vision_root_in_program_slot`, `vision_runtime_unavailable`,
`vision_models_empty`, `vision_model_folder_invalid`, see "Vision root"),
`config_validate` (`invalid_runtime_host_config`,
`invalid_runtime_config_manifest`, `invalid_stuck_recovery`,
`invalid_governance_policy` and the other
`RuntimeHostConfig::validate` codes),
`config_resource_package` (`resource_package_missing`, `resource_package_invalid`),
`config_recognition_binding` (`fact_reader_binding_invalid`, see "Recognition
maintenance package"), `config_state_root` (Workflow #453 S11:
`state_root_installation_mismatch`, `state_root_installation_record_invalid`, see
`state_root_installation` above) or
`policy_state` (startup's catalog plan refused, or the state root unreadable, see
"Catalog plan"), in
that order; the execution registry's own refusals (`duplicate_instance_alias`,
`duplicate_instance_id`, stage `config_assemble`) are met after the vision
listing, and a refusal while the report is built (for example
`config_manifest_incomplete`, stage `config_assemble`) after the recognition
bindings. A refusal of a runtime-config rule names its key as the value
`config_key`. The secret fingerprint salt is never printed.

What a refusal names is in its values and links (v1's `error.detail`,
`loader_code` and `loader_message` are gone): a resource package refusal names
`alias` and `path`, with the package loader's code as its `caused_by` link when
the loader refused the file or directory; `fact_reader_binding_invalid` names
`instance_id` (the alias), `path` and `reader_problem`, with `package_id` once
the package was read and `fact_key` for a claimed key (see "Recognition
maintenance package"); the adb, device, vision and catalog plan refusals are
described in their sections. The text a check gives beside its code (the
loader's message, for example) is only on the developer line:

```json
{"schema_version":"actingcommand.actingd.check-config.v2","outcome":{"schema_version":"actingcommand.outcome.v1","code":"resource_package_invalid","category":"error","values":{"alias":"node.a","path":"D:/runtime/packages/neutral.zip","stage":"config_resource_package"},"causes":[{"code":"contained_task_admission_failed","category":"error","relation":"caused_by","values":{}}]}}
```

`alias` is the instance and `path` the absolute path that was checked. Workflow
#336 PKG-S1: no digest is compared, so a changed file is admitted as it now is.

## Catalog plan

Workflow #361 C3. After every other check passed, the command previews the
catalog plan startup would make (see "Catalog Lineage" in
`contracts/scheduling/README.md` and the driver's approval rules in
`contracts/client-interactions.md`), with the same decision and approval
functions. It reads the state root's ledger without the owner lock and without
referenced material (SQLite read-only), and without the whole-file
`PRAGMA quick_check`. In one read transaction it
authenticates the keyed head, checks that the stored sequences are exactly 1 to
the head, and reads and authenticates only the head record and the records the
plan uses: `state.migrated`, the four `catalog.*` transition types and
`approval.decision`, with their link and artifact rows. Other records are not
read, so the preview does not establish their integrity; the Runtime's background
re-check and `actingd ledger-maintenance verify --full` check every record (the start's
open and `verify` without flags, the newest records). A segment ledger is read
whole. The command then reads the State documents through a read-only view of
the same database, opened the same way, and the catalog generations from their
immutable directories; the configured catalog is compiled in memory, nothing is
staged. Page-level damage in parts of the file the preview does not read is
found by the Runtime's background re-check and `actingd ledger-maintenance verify
--full` and `verify --structure`, which run SQLite's `quick_check`. The ledger read is bounded to
60 seconds, well under the 90 seconds `acsetup` gives this command, so a slow
read fails with the reader's own `ledger_read_budget_exceeded` at stage
`policy_state`. A missing state root is previewed as a fresh one; an existing root
without any state material (`runtime-state.sqlite`, `runtime-state.key`,
`ledger`, `release-blobs`, `artifacts`) reads as a fresh one too.

`report` carries `policy_plan`:

```json
{"policy_plan":{"state":"read","active":{"catalog_id":"...","catalog_version":12,"catalog_hash":"sha256:..."},"driver":"on","configured":{"catalog_id":"...","catalog_version":12,"catalog_hash":"sha256:..."},"plan":"unchanged","approvals":{"record":[],"reapprove":[],"revoke":[]},"phase_ms":{"compile":40,"ledger":700,"projection":900,"approvals":300,"total":1940}}}
```

- `state` is `read` or `state_root_absent`.
- `active` is the generation the ledger projects as active (also the last
  active one while the driver is off), or `null`.
- `driver` is `off` without a `policy` section; `configured`, `plan` and
  `approvals` are then `null`.
- `plan` is `unchanged`, `first`, `forward`, `switch` or `rollback`.
- `approvals` lists the approval ids startup would record, approve again and
  revoke.
- `phase_ms` is the time of each phase in milliseconds: `compile` (the
  configured catalog), `ledger` (opening the database without its whole-file
  check, then the head, contiguity and the records above),
  `projection` (the State documents, the catalog lineage and the active
  generation), `approvals` (the approval decisions, the plan and its approvals)
  and `total`. A fresh or absent state root reads no ledger.

A refusal fails the check at stage `policy_state` with the code startup would
fail with (`catalog_activation_not_newer`,
`catalog_transition_expectation_mismatch`, `catalog_replace_version_not_newer`,
`policy_catalog_approval_conflict`, `policy_catalog_approval_invalid`), and an
unreadable state root with the reader's own code, or
`policy_state_ledger_incomplete`, `catalog_active_source_mismatch`,
`catalog_legacy_pointer_pending` (a pre-migration active-pointer file that only
startup migrates). Since 0.12.145 (the coordinator's ruling of 12-08 on the Lab's
gaps, second slice, fix round 1) a ledger and an active pointer that disagree
are read again whole, at once, up to three reads within the ledger's deadline (an
activation the running daemon commits between the two reads, in one transaction,
is read as the new generation), and `phase_ms` `ledger` and `projection` sum the
reads; only a root that disagrees at every read is `catalog_active_source_mismatch`.
Such a failure's outcome carries the refusal's own values and
links: a `catalog_activation_not_newer` names both generations
(`active_catalog_id`, `_version`, `_hash` and `configured_catalog_id`,
`_version`, `_hash`), from which the `replace` transition, expecting the active
hash, that would switch or roll back instead can be written. v1's
`error.detail` (`operation`, `message`, `remedy`, `elapsed_ms`) is gone
(Workflow #378 A6a); the developer line names `elapsed_ms=<ms>`, the time the
preview ran before it failed. Since `acsetup --commit-config` runs the
selected slot's `check-config` before it commits, a CAS mismatch, a wrong
approval or an approval conflict stops the commit before the installation or
the running daemon changes.

## Vision root

Workflow #360 replaces `vision_provider_manifest` with the optional top-level
`vision` section; `contracts/vision-model-folders.md` defines the vision root:

```json
"vision":{"execution_provider":"cpu"}
```

`execution_provider` is `cpu`, `cuda` or (since 0.12.44, see "DirectML" below)
`directml`; `cuda` requires `cuda_device
{ ordinal, expected_stable_identity }` and `cpu` refuses it
(`vision_config_invalid`, stage `config_assemble`). `root` is optional: without it the
vision root is `<install root>\vision` when the daemon runs from an install
root (for check-config, also the root `--install-root` names), else `vision`
next to the configuration file; a relative `root` resolves
against the configuration file's directory. A file that still names
`vision_provider_manifest`, whatever its value, fails with
`vision_provider_manifest_retired`, and an install selection that still names a
provider file fails loading with `install_provider_retired`.

The check lists the vision root exactly as startup does and reads no model
file: the root must exist (`vision_root_unavailable`) outside the install root's
`A\` and `B\` (`vision_root_in_program_slot`), `models\` must be readable
(`vision_root_unavailable`), `ort\onnxruntime.dll` must exist, with
`ort\onnxruntime_providers_cuda.dll` for `cuda` (`vision_runtime_unavailable`),
and `models\` must hold at least one folder (`vision_models_empty`). A folder
that breaks the folder rule fails the check with `vision_model_folder_invalid`
and the value `invalid_models`, one record `{ model_name, path, failure_code }`
per such folder (Workflow #378 A6a; each folder's reason is developer text on
the developer line), although daemon startup records such a folder and keeps
running (only the targets naming it fail). The other `config_vision` failures
carry their code, with the listing's cause as a `caused_by` link when it has one;
their message is on the developer line.

On success `vision` reports the canonical `root`, the `execution_provider`, the
`onnxruntime_library` path and every model folder by name: `ocr_models`
entries `{ model_ref, layout, detector, description_sha256, languages }`
(`layout` `flat` or `nested`, `detector` whether a detector is present) and
`nn_models` entries `{ model_ref, description_sha256, languages }`.

### DirectML (`actingd-config` revision 27)

Workflow #407 GPU-1 D (Runtime 0.12.44; design `rd-1031/perf-407/design-gpu1.md`
§1.2, §1.4, §2.5, §6.3; register §1.286) adds `execution_provider`
`directml`, which names one DXGI adapter by its stable identity
([vision-model-folders.md](vision-model-folders.md), "DirectML runtime"):

```json
"vision":{"execution_provider":"directml","directml_device":{"expected_identity":"dxgi-pci:1234:5678:9abcdef0:01"},"gpu_fallback":"cpu"}
```

`directml_device` is required for `directml` and refused for `cpu` and
`cuda`; `directml` refuses a `cuda_device`; `gpu_fallback` (`cpu`, the
default, or `refuse`) is refused beside `cpu` and `cuda`; `expected_identity`
is `dxgi-pci:` and lowercase hexadecimal of 4, 4, 8 and 2 digits, and the
device names no DXGI index or LUID (an unknown member, `config_decode_failed`).
Each other broken rule is `vision_config_invalid` at stage `config_assemble`.
The section takes effect at the next Runtime start: it is no key of the
configuration key table and no setting a running Runtime changes.

For `directml` the check, like a start, requires ONNX Runtime's DirectML build
as pinned: `ort\onnxruntime.dll` and `ort\onnxruntime_providers_shared.dll`
are hashed against the pin, and one that is missing, differs or cannot be read
fails with `vision_runtime_unavailable` (stage `config_vision`, the file as
`path`, the OS failure as its link). Then it lists every DXGI adapter and
resolves the configured identity exactly as the engine does, and hashes
`ort\DirectML.dll`. Neither fails the check: when DirectML cannot be used (no
adapter with the identity, `adapter_missing`; only indirect-display, software or
paravirtualized copies, `adapter_not_physical`; two or more physical ones,
`adapter_ambiguous`; `DirectML.dll` missing, `directml_library_missing`, or
off the pin or unreadable, `directml_library_mismatch`), the passed outcome
carries one `note` link `vision_gpu_unavailable` with `execution_provider`,
`gpu_unavailable_reason`, `gpu_fallback` and stage `config_vision`. The
library's reason is named before the adapter's.

`vision.directml` reports what was found:

```json
{"expected_identity":"dxgi-pci:1234:5678:9abcdef0:01","gpu_fallback":"cpu",
 "adapters":[{"dxgi_index":0,"identity":"dxgi-pci:1234:5678:9abcdef0:01","luid":"0x0000000000014ad3","physical":true,"software":false,"indirect_display":false,"paravirtualized":false,"pci_address":"01:00.0"}],
 "resolved":{"dxgi_index":0,"luid":"0x0000000000014ad3"},"unavailable_reason":null,
 "runtime_pin":{"onnxruntime":"ok","providers_shared":"ok","directml":"ok"},
 "nn_execution_provider":"cpu"}
```

`adapters` lists every adapter in `EnumAdapters1` order with its identity, its
LUID (valid until the next boot, never compared), whether it is physical and
why not, and its PCI location (`bus:device.function`, `null` when the kernel
gave none). `resolved` is the adapter the identity resolves to, `null` when
none does; `unavailable_reason` is the note's reason, `null` without a note;
`runtime_pin` gives each pinned file's `file_state` (the two ONNX Runtime files
are always `ok` in a passed report); NN models run on the CPU under `directml`
(`nn_execution_provider`). The first OCR model load of the running Runtime
resolves the adapter again, and that decision is the one in effect.

A start does the same: it records two `provider.startup` bindings beside the
runtime closure, `execution_provider` (configured `directml`, resolved
`directml`, or, when DirectML cannot be used, `cpu` under `gpu_fallback` `cpu`
and `none` under `refuse`) and `directml_adapter` (configured the expected
identity, resolved `<identity>;index=<n>;luid=<luid>` or `none`), and the
closure it records is the DirectML one (`DirectML.dll` right before
`onnxruntime.dll`) only when DirectML can be used. When it cannot, the start
goes on and writes the one warning `vision_gpu_unavailable` (stage
`vision_startup`) as actingd's daemon lines on stderr; the warning is no ledger
record.

## Instance resource package

An instance may declare `resource_package`, the local path of its default
resource package: a package file (ZIP) or a package directory. A relative path
resolves against the configuration file's directory, as
`startup_package.package` does, and is then made absolute. The field carries no
digest and URLs are not accepted: whoever writes the configuration downloads the
package first. Daemon startup runs the same admission right after assembly,
before any side effect, and refuses the start with the same codes and values,
written before the ledger opens as its daemon lines on stderr (Workflow #378
A6a): the developer line `ERROR actingd: <code> <text>`, whose text names
`instance "<alias>" resource_package "<path>"` (followed by
`; loader <code>: <message>` when the loader refused the file), and
`OUTCOME actingd: <envelope>`.

- `resource_package_missing`: the path does not exist (or is empty).
- `resource_package_invalid`: the path exists but is neither a file nor a
  directory, or the contained-task package loader (`PreparedContainedTask::load_path`,
  the loader the Lab's `run start` uses, no vision provider, one 60 s deadline)
  refuses it. Workflow #336 PKG-S1: the path chooses the reading (a directory, a
  `.json` or `.zip` container, or a `.zip` assembled package;
  `contracts/package-reference.md`, "Content-directory admission"), admission is
  structural only, no digest is computed or compared and no name is read as an
  identity; a refusal carries the loader's code.
- Packages declare no application id (`contracts/application-lifecycle.md`), so
  nothing is compared against the instance's `application_id`.

The admitted `{ path, kind }` (`kind` is `file` or `directory`) is echoed here
and reported by the instance status entry (`RuntimeInstanceStatus`,
`ProjectInstanceView`) as `resource_package`, omitted when none is configured.
Nothing else consumes it yet.

## Recognition maintenance package

Workflow #384 D2-S2 (`contracts/resource-readings.md`, "Recognition maintenance
packages"). An instance may bind its recognition maintenance package with
`recognition_package: { "package": "<path>" }`: a location only, never a digest
(option 丙). A relative path resolves against the configuration file's
directory. `check-config` prepares each bound package (the metadata-only
`PreparedContainedTask::describe_path`, one 60 s deadline) and refuses a binding
that is no reader with `fact_reader_binding_invalid` at stage
`config_recognition_binding`, the first in alias order: `reader_problem`
`package_unreadable` when the package cannot be read, `recognize_only`,
`stability_termination`, `designated_operation` or `no_marks` when it does not
qualify, and `policy_fact_authority` when one of its marks writes a key the
configuration's `policy.facts` declares for the instance. A key a `ledger_fact`
pool of the configured catalog observes is no conflict since Workflow #390
POOL-1: its reading is the pool's base (`live_pool_key` is no longer given).
`acsetup --commit-config` therefore does not commit such a binding. Daemon
startup does not prepare the bound packages: it reads their marks, runs without
a binding it cannot read or whose marks are claimed, and notes each one in the
`recognition_packages` row of `config.subsystems` (`fact_reader_binding_ignored`,
caused by its `fact_reader_binding_invalid`); the start goes on.

## Standard packs

Workflow #373 NAV-6 (model M-373 v1.1 §4.3, §7) adds the optional top-level
section `standard_packs` with one key, `root`: the directory that holds one root
per game, `<root>/<game>/` (`contracts/package-reference.md`, "Standard package
root"). The installer writes it once; a relative path resolves against the
configuration file's directory, and an empty one is refused with
`config_decode_failed`. It is a startup key: actingd reads it when it starts,
and a change needs a restart. Without the section no standard-pack root is read.

```json
"standard_packs":{"root":"packages"}
```

This command reads every game root as startup does, root files only and no
package admitted, and reports `standard_packs`:

```json
"standard_packs":{"root":"D:/runtime/packages","root_problem":null,"games":[{"game":"neutral","bundle_version":3,"pack_count":4,"root_files":["bundle.json","pages.json","interrupts.json"],"problem":null},{"game":"other","bundle_version":null,"pack_count":null,"root_files":["bundle.json","interrupts.json"],"problem":{"code":"standard_pack_root_invalid","category":"error","values":{"operation":"standard_pack_read","game":"other","path":"D:/runtime/packages/other/interrupts.json","standard_pack_problem":"pages_missing","json_pointer":""}}}]}
```

`root_files` lists the root files present: `bundle.json`, `pages.json`,
`interrupts.json` and (Workflow #373 NAV-5) `navigation.json`, which is checked
against `pages.json` and the registry as a run's preparation checks it, and
(Workflow #392 DA-4) `display-layout.json`, the game's display declaration,
checked as a run's preparation checks it (`package-reference.md`, "Standard
package root").

Workflow #357 DB-1 (model M-357a v1.1 §2.3; `v012-register.md` §1.65 TB3): each
sound game root also lists `tables`, its `tables/` files in file name order as
the Runtime's startup reads them (`package-reference.md`, "Standard package
root", "Tables"), each `{table_id, path, row_count?, problem?, expired_columns?}`:
`row_count` when the table is read; `problem` (`standard_pack_table_invalid` or
`standard_pack_table_unreadable`) when it is refused; `expired_columns` when a
column's `valid_until_unix_s` has passed on the system clock. `tables` is empty
without a `tables/` directory and `null` for a broken root, whose tables are not
read. Each refused table adds its problem as a `note` link, each expired column
one `standard_pack_table_column_expired` (warning; `game`, `path`,
`table_column`), and a `tables/` that cannot be listed its
`standard_pack_table_unreadable`; the outcome stays `check_config_passed`.
Workflow #428 TB-R1 (since 0.12.50; `v012-register.md` §1.293): an entry of
`tables/` whose name is one a replacement in place leaves (ending in `.part`,
or holding `.old-`, `.abandoned-` or `.rolledback-`: a part, a kept old copy,
what `undo` sets aside) has no row in `tables` and adds no note, and it does not
count toward the 64 tables: the limit counts the listed entries, in file name
order, after the skip. A directory or any other name in `tables/` is listed as
before (`package-reference.md`, "Tables"):

```json
{"game":"neutral","bundle_version":4,"pack_count":1,"root_files":["bundle.json"],"problem":null,"tables":[{"table_id":"unit_scores","path":"D:/runtime/packages/neutral/tables/unit_scores.json","row_count":3,"expired_columns":["secondary_milli"]},{"table_id":"unit_ranks","path":"D:/runtime/packages/neutral/tables/unit_ranks.json","problem":{"code":"standard_pack_table_invalid","category":"error","values":{"operation":"standard_pack_read","game":"neutral","path":"D:/runtime/packages/neutral/tables/unit_ranks.json","standard_pack_problem":"table_row_duplicate","json_pointer":"/rows/1"}}}]}
```
A directory that holds none of the root files is not a game root and is not
listed. A broken game root is listed with its `problem` and adds that problem as
one `note` link of the outcome; the outcome stays `check_config_passed`, because
the configuration itself is valid: the root's
problem is reported by this list and by the startup record, and a run that
needs the root is refused when it is prepared. `root_problem` is set when the
root directory itself cannot be listed (`standard_pack_root_unreadable`).

## Prerequisite packages

Workflow #373 NAV-3a (model M-373 v1.1 §4.3): the configuration names no
prerequisite and no return-home package. A run finds every prerequisite package
a package declares, and the return-home package of its game and server, in the
standard-pack registry of its game (`standard_packs.root`, "Standard packs"
above; `contracts/package-reference.md`, "Standard package root"), read when the
run uses it, so an installed or replaced standard pack is used by the next run
with no configuration change and no restart. The top-level keys
`prerequisite_packages` and `return_home_packages` (Workflow #336 L2b, L2c) are
retired with no compatibility: a configuration that still carries either fails
`config_decode_failed` at stage `config_load`, and their eleven assembly codes
are gone. A Lab recording's `record stop` prints, as its
`prerequisite_entry_example` (`contracts/lab-recording.md`, "Output"), where its
package goes in this registry: the game root's `bundle.json` that lists it, its
`packs[]` entry and its directory; it names no configuration entry.

A scheduled task paused by a failure is lifted once the content hash of a
package its paused run went through changes (Workflow #336 PKG-S3, option 丙):
the main package at its procedure binding's `scheduled_execution.package_path`
or, for a `linear_steps` task, a prerequisite package its run went through, as
the standard-pack registries list it now, or the registry's return-home package
of its game and server is another package or that package's content changed. A package changed in place takes
effect at the pair's next due evaluation, without a restart; a binding names no
package content (PKG-S3) and has no `package_digest` key (PKG-S4). `actingd suspended
--config <path>` loads and assembles the
configuration exactly as this command does and lists the paused, lifted and
repeating tasks (`contracts/policy-suspension.md`, "Lifting (R19)" and
"`actingd suspended`").

## Performance and device paths

Workflow #318 (cfg2) adds two optional top-level sections. Both are checked
here exactly as at startup, at stage `config_assemble`.

`performance { pressure_start_samples, pressure_end_samples }` sets the
performance monitor's pressure streaks (`PerformanceMonitorConfig` in
`crates/runtime-host/src/performance.rs`): the consecutive samples above a start
threshold before a pressure is recorded, and below an end threshold before it
is ended. Each is optional, default `3` (from `actingd.defaults.json`), range
`1..=30`; a value outside the range fails with `invalid_pressure_samples` before
host validation. The effective values appear as `performance` here and as the
manifest parameters `performance.pressure_start_samples` /
`performance.pressure_end_samples` (`explicit` when named). Since Workflow #385
P-c the `performance` section holds every key of performance pacing
([runtime-config.md](runtime-config.md), "The performance section"); a rule the
section breaks fails with `perf_config_invalid` at stage `config_assemble`, as at
startup.

`device_paths { nemu_folder, nemu_ipc_dll, droidcast_apk, minitouch_path,
maatouch_path }` names the device tool paths every device instance's backend
configuration receives: `nemu_folder` and `nemu_ipc_dll` become
`NemuIpcConfig.nemu_folder` / `.dll_path` (the explicit MuMu root and capture
DLL of Nemu IPC capture and input), `droidcast_apk` becomes
`DroidcastRawConfig.local_apk`, and `minitouch_path` / `maatouch_path` become
the `MinitouchConfig` / `MaaTouchConfig` `local_path`. Each is optional; a set
path must be absolute and exist (`device_path_invalid` otherwise; nothing is
opened, resolved or compared against `mumu_root`). An absent path falls back
to the `ACTINGCOMMAND_NEMU_FOLDER`, `ACTINGCOMMAND_NEMU_IPC_DLL`,
`ACTINGCOMMAND_DROIDCAST_RAW_APK` and `ACTINGCOMMAND_MINITOUCH_PATH`
environment variables only under `allow_env_overrides` (see "Environment
overrides"), then to MuMu discovery and the bundled tool lookup. A per-instance
`minitouch_local_path` /
`maatouch_local_path` keeps precedence over the daemon-level value. A
discovery-bound instance receives the same paths when it is registered after
discovery. Configured paths are reported as the manifest parameters
`device_paths.<name>` with source `explicit`; unconfigured ones are omitted
from the manifest and `null` in `device_paths` here (no `discovered` value
is produced).

## Governance

Workflow #318 (cfg4) retires the shared governance secret: governance
connections declare an identity card instead (`contracts/client-interactions.md`,
"Governance connections: the identity card"). The top-level
`governance_capability` key no longer exists. A file that still contains it,
whatever its value (including `null`), fails at stage `config_assemble` with
`governance_capability_retired`, before any other assembly check, both here and
at startup; delete the key. `policy_governance_capability_missing` is retired
with it: a `policy` section needs no governance setting.

The optional top-level section `governance { allowed_clients }` restricts which
card `client` names the daemon accepts. `allowed_clients` is required inside the
section: at most 32 entries, each following the card's client rule (`1..=64`
bytes of `[A-Za-z0-9._-]`), no duplicates; anything else fails with
`governance_allowed_clients_invalid`. An empty list accepts only the daemon's
own driver. The client `actingd-policy-driver` is always allowed, whatever the
list names: it is the card the daemon's policy driver declares on its own
(User, Ui) connection before it records the configured `catalog_approval_ids`
and revokes the approvals of superseded catalogs.
Without the section any well-formed card is accepted. The effective list is the
manifest parameter `governance.allowed_clients`. Its size is the value `count`
of the `governance` subsystem's outcome, present only with the section (see
`config_manifest`).

```json
{"governance":{"allowed_clients":["ui"]}}
```

gives the parameter value `actingd-policy-driver,ui` (`explicit`) and the
`governance` subsystem outcome
`{"code":"config_subsystem_always_on","category":"info","values":{"count":2}}`,
so its `config.subsystems` row carries `count` `2`.

## Environment overrides

Workflow #318 (cfg3) adds the optional top-level boolean
`allow_env_overrides` (default `false`; manifest parameter
`allow_env_overrides`, `explicit` when named). The device and PPOCR provider
crates no longer read any `ACTINGCOMMAND_*` variable themselves: each former
read point takes a value `actingd` injects (`EnvOverrides` in
`crates/device/src/adb.rs`), and `actingd` fills those values from its
environment only when `allow_env_overrides` is `true`. The variables, in
warning order:

- `ACTINGCOMMAND_ADB_PATH`: preferred over a configured ADB by the device
  crate's ADB resolver. `actingd` itself never hands that resolver an empty
  ADB path: an instance without `adb_path` uses the install root's adb when the
  daemon runs from an install root (see "Default ADB"), otherwise an explicit
  instance is refused and a discovery-bound one takes the discovered MuMu adb;
  an instance with `adb_path` uses the configured one. The injected value
  therefore still has no reader in the daemon.
- `ACTINGCOMMAND_NEMU_FOLDER`: the `MuMuManager.exe` resolver's environment
  rung (startup discovery and "MuMu install root" here) and the Nemu IPC
  capture root when `device_paths.nemu_folder` is absent.
- `ACTINGCOMMAND_NEMU_IPC_DLL`: the Nemu IPC capture DLL when
  `device_paths.nemu_ipc_dll` is absent.
- `ACTINGCOMMAND_DROIDCAST_RAW_APK`: the DroidCast_raw APK when
  `device_paths.droidcast_apk` is absent.
- `ACTINGCOMMAND_MINITOUCH_PATH`: the minitouch path in place of the bundled
  one, below `device_paths.minitouch_path` and a per-instance
  `minitouch_local_path`.
- `ACTINGCOMMAND_PPOCR_NODE_PLACEMENT_DIAGNOSTIC`: sent to the PPOCR ONNX
  provider with each OCR request (`node_placement_diagnostic`, omitted when
  not injected); the provider requires exactly `1`. A CUDA session reads its
  node placement only with it; a DirectML session always reads it, so the
  variable is met there (Workflow #407 GPU-1 B1, design §2.2); a CPU session
  refuses it.

Precedence is otherwise unchanged: configured `device_paths`, then a
per-instance `*_local_path`, then the injected variable (flag on only), then
discovery or the bundled tool. `PATH`, `ProgramFiles`, `ProgramFiles(x86)`
and `SystemRoot` stay discovery sources and are not governed by the flag.

When the flag is off (absent or `false`), every variable above that is set is
ignored and reported. This command's outcome carries it as a `note` link
`env_override_ignored` with the value `variable` (Workflow #378 A6a; v1 listed
`env_override_ignored:<VAR>` in `warnings`). The `env_overrides` manifest subsystem's outcome
carries it as a `note` link, here and in the manifest startup hands to the
host:

```json
{"name":"env_overrides","enabled":false,"outcome":{"code":"config_subsystem_flag_absent","category":"info","values":{},"causes":[{"code":"env_override_ignored","category":"warning","relation":"note","values":{"variable":"ACTINGCOMMAND_ADB_PATH"}}]}}
```

The host records the manifest as the `config.subsystems` program fact. Its
rows keep the code and the scalar values but no links (ledger revision 3,
Workflow #378 A3), so the `env_overrides` row names every ignored variable
under `ignored_variables`, comma-separated in the order above, for example
`"ignored_variables":"ACTINGCOMMAND_ADB_PATH"`. The flag is never silent: an
ignored variable is named both here and in the ledger. No
`provider.startup_observed` kind carries a warning. The variable's value is
never printed. When the flag is `true` nothing is ignored and there is no such
note; a bad injected value fails where it is used (for example the MuMu
resolution's failure below, or the backend open).

## Devices

Workflow #398 RD-1b ([device-binding.md](device-binding.md)). An instance entry's
optional `device { kind, transport }` names the kind of device it drives:
`emulator` (also when `device` is absent) or `handset`, a real phone on `usb`.
Checked here exactly as at startup, at stage `config_assemble`:

- the declaration (`device_config_invalid`, values `alias` and
  `device_config_problem`): a known `kind`; `transport` `usb` or absent on a
  handset and absent on an emulator; on a handset no `serial`, `host`, `port`,
  `connect`, `instance_index`, `instance_name` or `nemu_app_index`, only the
  input backends `adb_shell_input`, `maatouch`, `minitouch` and the capture
  backends `adb`, `scrcpy`, and an alias of at most 248 bytes; `scrcpy` on an
  emulator is refused the same way (#402);
- when a handset is configured, the private binding file
  `<state root>\private\device-bindings.json`, read once and never written
  (`device_binding_file_invalid`, values `path` and
  `device_binding_problem`);
- after the typed assembly, each handset's binding (`device_binding_missing`,
  the value `alias` of the first handset without one). A start does not
  refuse it: it registers that handset unbound and unavailable and runs the
  others.

A handset is addressed by its bound serial: its `instances[]` entry has
`binding` `explicit` and `adb_host` / `adb_port` `null`, and no serial is
printed anywhere in the report. An alias the private file binds that no handset
has is the note `device_binding_unused` with the value `alias`. An emulator-only
configuration reads no private file and reports what it reported before.

## Discovery-bound instances

An instance bound by `instance_index` or `instance_name` runs through the same
registration function as an explicit entry, with a stand-in ADB target, so a
refusal carries the code startup would report, at stage `config_assemble`.

Checked here, without discovery:

- the binding key and a declared `serial` (`instance_binding_key_invalid`);
  a non-empty `adb_path` and `host` and a non-zero `port` when declared
  (`instance_config_invalid`);
- at an install root, an absent `adb_path` or one that names the install
  root's adb: that adb is selected here and its files are hashed
  (`adb_install_missing`, `adb_install_mismatch`, see "Default ADB");
- `application_id` (`application_identity_missing`), explicit backends
  (`touch_backend_invalid`, `capture_backend_invalid`,
  `touch_backend_must_be_explicit`, `capture_backend_must_be_explicit`) and
  timeouts (`timeout_invalid`);
- the Nemu pair: `touch_backend` `nemu_ipc` only beside `capture_backend`
  `nemu_ipc` (`nemu_input_requires_paired_capture`); and `nemu_app_index`, which
  (#402 HS-1, `actingd-config` revision 26, since 0.12.39) an emulator entry
  may name whatever its backends, is checked whenever named
  (`nemu_app_index_invalid`) and used only by Nemu touch, which no longer
  needs it in the file. Since HS-3 (the same release) the Runtime resolves a
  missing index when the paired session opens
  ([device-binding.md](device-binding.md), "Backends"), so this command
  passes Nemu touch without one: it registers the instance, reads no
  MuMuManager for it and reports nothing about the index. A named index is
  kept whatever the backends. Before 0.12.39 these were
  `nemu_paired_input_configuration_missing` and
  `nemu_app_index_requires_paired_input` (both retired), and HS-1's interim
  `nemu_app_index_missing` at this command is gone;
- alias and application identity as the execution registry accepts them
  (`instance_registration_invalid`), and duplicate aliases or instance ids
  (`duplicate_instance_alias` / `duplicate_instance_id`);
- (Workflow #437 MAPP-1, since 0.12.56; [device-group.md](device-group.md), "The configuration
  form"; register §1.328) the device groups, refused with `device_group_config_invalid`:
  - first, an entry whose `device_group` is not a name of 1 to 64 bytes under the alias rules
    (`name_invalid`, `aliases` the entry, `config_key` `device_group`);
  - a group of several whose members name the device by different keys or values, include a
    fixture (a handset is a member since Workflow #479 G1), share an `application_id`, lack a
    `startup_package`, or turn on a device-level action the first slice refuses;
  - two entries outside one group that name the same `instance_index`, `instance_name`, `serial`,
    or `host` and `port` (`undeclared_shared_device`; `host` and `port` are compared only between
    entries that name no serial);
  - until the slice "order within one device", every group of several, after the rules above
    (`several_members_unsupported`), but one whose members are all handsets bound to one iOS
    device, which is accepted (Workflow #479 G7, since 0.12.116).

  The report row of an entry that names `device_group` carries it (`"device_group": "<name>"`);
  the row of an entry without it is as before. Before MAPP-1 nothing here refused two entries on
  one device;
- Workflow #369 S6a: the optional `start_emulator` (boolean, absent is off) is
  allowed only on a discovery-bound instance; on a fixture or on an instance bound
  otherwise it fails assembly with `start_emulator_requires_discovery_binding`,
  whose value `alias` names the instance. A discovery-bound entry of
  the result carries `start_emulator`. The daemon starts such an instance's
  stopped emulator at its start from Workflow #369 S6c on; this command starts
  nothing. Workflow #429 R-3 (since 0.12.39): the key is settable while the
  Runtime runs (`instance.<instance_id>.start_emulator`), with the same rule as
  this check applies to the file ([runtime-config.md](runtime-config.md),
  "Starting an instance's emulator"); this command reads the file only and names
  `instruction_values` in `not_checked`.

Still deferred to startup, because each needs the discovery result
(`contracts/provider-startup.md`): the `MuMuManager` version floor and
capability admission, exactly one discovered instance matching the key
(`instance_discovery_no_match`, `instance_discovery_ambiguous`), a declared
`host` or `port` against the discovered values and any other declared
`adb_path` against the discovered MuMu adb (`instance_discovery_conflict`),
the ADB endpoint itself, and (Workflow #437 MAPP-1, since 0.12.56) two entries outside one device
group that resolve to the same discovered index or ADB port (`device_group_config_invalid`,
`undeclared_shared_device`). A declared `adb_path` that names the install
root's adb is recognised and hashed here instead, without the discovery
result; every other declared `adb_path` is only compared at startup, never
resolved here (see "Default ADB").

## Default ADB

Workflow #337 ships the official Android platform-tools in the Tools artifact,
installed as `<install root>\tools\platform-tools\`. An instance without
`adb_path` (key omitted) uses that adb when the daemon runs from an install
root; an empty or blank `adb_path` is still refused.

The install root is judged once per assembly from the running executable
alone (check-config's `--install-root <root>` names it instead: `<root>`, its adb
`<root>\tools\platform-tools\adb.exe`; Workflow #421 INST-1): `R` is two levels above the canonical path of the `actingd` executable,
and `R` is an install root only when `R\runtime\BUILD-MANIFEST.json` is a file
(the same evidence acsetup takes for "installed"). The install root's adb is
then `R\tools\platform-tools\adb.exe`. Under the A/B layout an `actingd` in
`<root>\<A|B>\runtime` holds its slot lock, and the install root is the root
`<root>` that the lock names: its adb is `<root>\tools\platform-tools\adb.exe`,
never a slot's (Workflow #359). acsetup runs `check-config` with the `actingd`
of the slot it prepares, so that check sees and hashes the root's adb; acsetup
runs nothing from its staging directory. A development build, the boot smoke of
the exact-SHA build and a staging directory named after the zip files (older
acsetup) are no install root and behave as before.

Explicit instances (`serial`, or `host` and `port`):

| `adb_path` | install root | adb used |
|---|---|---|
| absent | yes | the install root's adb, hashed below |
| absent | no | refused, `instance_config_invalid` |
| empty or blank | either | refused, `instance_config_invalid` |
| names the install root's adb | yes | the install root's adb, hashed below |
| anything else (including a relative path such as `adb`) | either | the configured path, not hashed |

Discovery-bound instances (`instance_index` or `instance_name`):

| `adb_path` | install root | adb used |
|---|---|---|
| absent | yes | the install root's adb, hashed below |
| absent | no | the discovered MuMu adb |
| canonically the discovered MuMu adb | either | the discovered MuMu adb |
| names the install root's adb | yes | the install root's adb, hashed below |
| anything else | either | refused at startup, `instance_discovery_conflict` / `adb_path_conflict`, whose message lists the accepted values |

Whether a declared `adb_path` names the install root's adb needs no discovery
and not even the file: only an absolute path can; it is canonicalized, or,
when it does not exist, its nearest existing ancestor is canonicalized and the
remaining components are joined back; the result is compared with the install
root's adb ignoring case. A removed or quarantined adb therefore still
refuses before the ledger opens. The MuMu adb is never hashed.

When at least one instance uses the install root's adb, the three distributed
binaries `platform-tools/adb.exe`, `platform-tools/AdbWinApi.dll` and
`platform-tools/AdbWinUsbApi.dll` under `R\tools\` are read and their SHA-256
compared with the `distributed_files` pin of
`scripts/windows-tools/windows-tool-sources.v1.json`, the same pin the
exact-SHA build verified the shipped bytes against (it embeds the file at
build time, so there is one source of the expected values). Nothing is
started: a file with the pinned SHA-256 is the file the build ran
`adb version` on. The check runs after the typed assembly, before any side
effect, identically here and at daemon startup:

- `adb_install_missing`: a binary cannot be read (absent, quarantined, not a
  file);
- `adb_install_mismatch`: every binary can be read, but at least one has
  another SHA-256 (or the pin embedded in the build cannot be read, so no file
  can be confirmed).

Both are fatal (Workflow #378 A6a: a damaged installation that only an external
fix repairs), so this command exits `2`; they are stage `config_assemble` here.
At startup they refuse the start before the ledger is opened, as the daemon
lines `FATAL actingd: <code> <text>` and `OUTCOME actingd: <envelope>`, so
nothing is recorded. There is no fallback to the MuMu adb. The outcome names
the adb (`adb_path`), the instances that use it (`aliases`), the Tools folder
acsetup reinstalls (`tools_dir`) and every file that is not as pinned
(`files`); each file's OS error, or a pin the build cannot read
(`adb_install_pin_invalid`), is a `caused_by` link. v1's `remedy` is gone: what
to do is the code's catalog `handling`, and the developer line names it.

```json
{"schema_version":"actingcommand.actingd.check-config.v2","outcome":{"schema_version":"actingcommand.outcome.v1","code":"adb_install_mismatch","category":"fatal","values":{"adb_path":"\\\\?\\C:\\ActingCommand\\tools\\platform-tools\\adb.exe","aliases":["node.a"],"tools_dir":"\\\\?\\C:\\ActingCommand\\tools","files":[{"path":"\\\\?\\C:\\ActingCommand\\tools\\platform-tools\\adb.exe","state":"sha256_mismatch","expected_sha256":"sha256:<64 hex>","actual_sha256":"sha256:<64 hex>"}],"stage":"config_assemble"}}}
```

A file that cannot be read is `{"path":"...","state":"missing"}` when it is
absent and `"state":"unreadable"` otherwise, with its OS error as a
`foreign_os_error` `caused_by` link of the outcome. The developer line's text
carries the same facts:
`AC-installed adb "<path>" used by instance(s) ["node.a"]: "<file>" sha256 expected <hex>, actual <hex>; fix: ...`
(`missing "<file>" (<cause>)` for a file that cannot be read).

`adb_default` reports the result whenever an install root is recognised, also
when no instance uses the adb (so a zero-instance smoke check shows it);
outside an install root it is `null`. Paths are canonical (on Windows a `\\?\`
verbatim path). The selected adb reaches the ledger only through the existing
effective device configuration strings; nothing here is a configuration field
or a ledger value.

Rollback to v0.9.0: v0.9.0 requires `adb_path` on every explicit instance and
compares a discovery-bound `adb_path` with the MuMu adb only. Before rolling
back, give every explicit instance without `adb_path` an adb that still exists
afterwards (not the install root's adb, which v0.9.0's Tools do not ship), and
remove an `adb_path` that names the install root's adb from discovery-bound
instances; otherwise v0.9.0 refuses with `instance_config_invalid` or
`instance_discovery_conflict`.

## MuMu install root

`mumu_root` reports the MuMu install root the daemon's `MuMuManager` discovery
would use, so a caller can pin it into the configuration's `mumu_root`. It has
three shapes:

- `mumu_root` configured: `{"path":"<configured path>","source":"config"}`.
  The path is echoed as configured, after the usual assembly check (a relative
  or empty value still fails with `mumu_root_invalid` at stage `config_assemble`);
  nothing is resolved.
- `mumu_root` absent and resolved:
  `{"path":"<resolved root>","source":"<source>"}`. The command runs
  `resolve_mumu_manager` once with no explicit root, the same resolution as
  startup: `ACTINGCOMMAND_NEMU_FOLDER` (only under `allow_env_overrides`, see
  "Environment overrides"), then the install root of a running MuMu
  process, then the Windows uninstall registry entries, then the vendor
  folders. `path` is the canonical root the resolver returns (on Windows a
  `\\?\` verbatim path), which startup accepts as `mumu_root`. `source` is
  `env` (flag on only), `running_process`, `registry_uninstall` or
  `vendor_enumeration`.
- `mumu_root` absent and not resolved: `"mumu_root":null`, the resolution's
  failure as a `note` link of `check_config_passed` (Workflow #378 A6a; v1
  printed a sibling `mumu_root_unresolved {reason, message}`), and
  `mumu_discovery` is appended to `not_checked`. This is not a check failure:
  the outcome stays `check_config_passed` and the exit code `0`; startup runs
  this resolution only when an instance is discovery-bound
  (`contracts/provider-startup.md`). The note is the outcome provider startup
  records for the same device failure: the resolver's resolution reason as its
  code (`installation_absent`, `installation_ambiguous`, `candidate_absent`,
  `candidate_outside_root`, `registry_entry_invalid`,
  `registry_source_unavailable`), with the context its resolving step recorded
  as values (Workflow #378 A7: `count_kind`, `count`, `count_known`,
  `install_source`, `configured_adb_class`, `explicit_root`, `explicit_dll`,
  each only when recorded); else `provider_native_failed`, with the value
  `device_category` when the device error has a category (none, for example,
  for a root path that cannot be canonicalized). The resolver's own message is
  its `foreign_other_error` `caused_by` link (`raw_text`).

```json
{"code":"installation_absent","category":"error","relation":"note","values":{…},"causes":[{"code":"foreign_other_error","category":"error","relation":"caused_by","values":{…}}]}
```

The resolution is read-only: it uses the injected `ACTINGCOMMAND_NEMU_FOLDER`
value (flag on only), the process list (on Windows one `Get-CimInstance Win32_Process` query through PowerShell,
as startup does), the uninstall registry keys and the file system. It never
runs `MuMuManager.exe` or ADB, starts or stops no instance and records nothing.
With two installations the winner can differ between runs (a running process
comes first), which is why a configured `mumu_root` is preferred.

## Agent wake

Workflow #432 AGT-1a ([agent-wake.md](agent-wake.md)). With an `agent_wake` section,
`check-config` and a start check it whole at stage `config_assemble`. A broken rule fails with
`agent_wake_config_invalid` (`config_key`, `config_value_problem`):

- a key left out, or an empty section: the section is whole or absent;
- rule ids are unique, `kinds` come from the closed list, `run_failed` needs `codes`, and codes are
  catalog codes not retired;
- a `daily_summary` rule names that kind alone, no `codes`, `at_minute_of_day` (0 to 1439) and
  `utc_offset_minutes` (−720 to 840), and `daily_cap` 1, and a rule of another kind names neither
  member (`daily_summary_shape`; Workflow #432 AGT-2b);
- `instances` are `"*"` or configured aliases;
- `rule.daily_cap` ≤ `budget.daily_cap` ≤ `delivery.history_rows` (at most 256, the key's range);
- `body.dir` is a relative folder outside `ledger`, `artifacts`, `release-blobs` and `kept`;
- `panic_backoff_ms` ≤ `panic_backoff_max_ms`;
- `quiet.windows` keep the rules of a blackout entry;
- every registered channel's message fits `summary.max_chars` at its floor (`message_floor`, naming
  `agent_wake.summary.max_chars`).

`check-config` reads the channel registry under the state root and nothing else of it. A registry
that is missing or unreadable, a rule's `to` it does not list and a program a channel names that is
not there are `note` links on the `agent_wake` subsystem row and never a refusal (#419). No message
is sent and no channel is contacted.

## External runners

Workflow #501 S2 ([runtime-config.md](runtime-config.md), "External runners", since 0.12.165).
With an `external_runners` member, `check-config` and a start check its shape at stage
`config_assemble`: a mistake refuses as `config_value_invalid` naming `external_runners` with its
`config_value_problem`, the runner (`external_runner`) and, for its program or an entry of its
`files`, the file by its place (`external_runner_file`; no path). Then they look at each runner's
program and files and compare the SHA-256 of each that has one written (a digest is optional). A
file that is missing (a folder at its place included), unreadable or of another digest refuses
nothing (fix round 2 of the review), as a program a channel of `agent_wake` names that is not
there refuses nothing: the runner is set aside, and one `external_runner_unavailable` (warning;
`external_runner`, `external_runner_file`, `state`; no path) per such runner is a `note` of
`check_config_passed` and a `note` link of the `external_runners` subsystem row; a start writes
the same as a warning daemon line and goes on. The host's recheck before each start of a program
refuses such a runner (`external_runner_hash_mismatch`). It runs no program.

External runners R1 (since 0.12.194; [runtime-config.md](runtime-config.md), *One copy, one
application*): check-config, a start and the reading of a change of the file check alike which
application each runner is attached to (`instance`) and the folder its program is of (`home`). Two
runners that are one copy by what is written (`runner_home_shared`), one kind twice on one
application (`runner_kind_repeated`) and an application the file does not have (`instance_unknown`)
refuse the configuration; two folders that are one only on the disk, and one that is gone, set those
runners aside as a file that does not pass does; and a runner attached to no application is read and
noted (`external_runner_not_attached`; a start writes it as a daemon line).

## Exit code

The process exits by the outcome's category (Workflow #378 A6a): `0` for
`check_config_passed`, notes included; `1` for an error refusal; `2` for a fatal
one (for example `adb_install_missing`, `adb_install_mismatch`). A refused check
prints its report line, then its developer line `<LEVEL> actingd: <code> <text>`
on stderr; a passed check writes no developer line.

# ActingLab global `--dry-run`

`--dry-run` is a global ActingLab option. It is read at any argv position and folded into the
global options before dispatch; a command never receives the token itself. This contract states
what every command does when the flag is present (Workflow #341). The capability entries of
`capabilities`, help and `list commands` carry the same declaration (`actinglab-capabilities.md`).

## Rule

Every actinglab command declares its behaviour under the global `--dry-run` flag as exactly one of
`preview`, `refused` or `no_effect`; a command whose forms differ is `mixed` and declares each
form. `--dry-run` is read from any argv position. A change that adds or alters a side effect
declares the command's mode in the same commit; a command without a declaration is reported as
`undeclared` and is a defect. Agents read `commands[].dry_run_mode` before probing.

- `preview`: with `--dry-run` the command sends no input, controls no application, makes no
  state-changing Runtime request and writes no file, configuration or ledger entry beyond the
  writes registered in "Bootstrap and transient writes". Its data carries the marker declared in
  `dry_run_marker`; previews added by #341 carry `dry_run: true` with a `planned` or `validated`
  status, input previews also `executed: false`, write previews also `persisted: false`. A preview
  is not an admission: what it did not check is listed in `not_checked`.
- `refused`: with `--dry-run` the command fails before any Runtime connection and before any
  write, with `dry_run_unsupported` (exit 2, `details.dry_run: true`, `details.executed: false`)
  unless the table names another code. Argument checks listed for the form run first; the others
  run only on a real invocation. A refusal is not an argument error: do not drop `--dry-run` and
  retry unless the user asked for the action. `refused` says only that the flag is rejected; it
  does not imply a side effect.
- `no_effect`: the command has no side effect beyond the registered bootstrap and transient writes
  (it reads or prints, is retired or reserved, or always refuses); `--dry-run` does not change its
  behaviour.

Retired resource production is refused during pure parsed admission, before the installation
is looked at, configuration loading, recording directories or locks, and output
files. The same refusal applies when an explicitly named retired command carries `--dry-run`
or `--version`. Author a content directory or use the retained Lab recording workflow, then
use `package bundle` (`package digest` is retired, Workflow #336 PKG-S5).

## Capability fields

Each capability entry carries `dry_run_mode` (`preview`, `refused`, `no_effect`, `mixed` or, for
a defect, `undeclared`) and one conditional field:

| Mode | Field | Value |
|---|---|---|
| `preview` | `dry_run_marker` | `dry_run`: `data.dry_run == true`; `executed_false`: `data.executed == false`; `capture_dry_run`: `data.capture.dry_run == true` |
| `refused` | `dry_run_refusal_code` | the refusal code of the table below |
| `mixed` | `dry_run_forms` | one object per form: `form`, its `dry_run_mode` and that mode's field |

An entry the declaration table does not list is `no_effect` when its status is `retired`,
`reserved` or `unavailable`, and `undeclared` otherwise.

## Refusal codes

| Code | Exit | Commands | Marker |
|---|---|---|---|
| `dry_run_unsupported` | 2 | the #341 refusals below | `details.dry_run: true`, `details.executed: false`, `blocked_by: []` |
| `explicit_offline_entry_required` | 3 | `lab run` | none; identified by this table and `dry_run_refusal_code` |
| `offline_device_scope_forbidden` | 2 | `package dry-run`, `replay` | none |
| `resource_production_retired` | 2 | `package build-task/build-pack`, `resource convert`, `record build-task/promote/publish`, including `session record` aliases | none; unconditional retirement refusal |
| `validation_failed` | 2 | `scheduling compile`, `scheduling timeline` | none |
| `record_flag_unsupported` | 2 | `observe --capture --record`, `do --capture --record`, `session app --record`, `session instance app --record`, #463 S1-1: `tap --record`, `swipe --record`, `long-tap --record` | none |

The `dry_run_unsupported` envelope:

```json
{"ok":false,"command":"session app","error":{"code":"dry_run_unsupported",
 "message":"session app restart has no dry run; this is not an argument error and nothing was sent or written. Run `session status --diagnostics` for a read-only view; drop --dry-run only if the user asked for this action.",
 "blocked_by":[],
 "details":{"form":"session app restart","dry_run":true,"executed":false,
            "read_only_alternative":"session status --diagnostics",
            "action":"restart","instance":"<resolved instance>"}}}
```

`read_only_alternative` is `null` when the form has none. The human-readable line is
`dry_run_unsupported: <message> (dry run: nothing executed or stored)`.

## Preview shapes added by #341

Direct input (`tap`, `swipe`, `long-tap`, `key`, `text`), exit 0. The instance is resolved by the
same selector as the real command; an `--instance` alias is echoed and only checked against the
Runtime on a real invocation, so `planned` is not an admission:

```json
{"status":"planned","mode":"dry_run","dry_run":true,"executed":false,
 "backend":"runtime_proxy","control_mode":"direct_trusted_manual",
 "instance":"<id>","action":{"type":"key","key":"4"},
 "checked":["arguments","instance_selection"],
 "not_checked":["runtime_instance","lease"],
 "input_outcome":{"input_stage":"not_submitted","input_receipt":null}}
```

With `--resume-first` (since 0.12.195) `tap`, `swipe`, `long-tap` and `key` have no preview: the flag
is refused `validation_failed` (`argument` `resume_first`, `reason` `conflicting`), nothing sent.

`config set`, exit 0, `config.json` unchanged: the key and value pass the same validation as the
real command.

```json
{"config_path":"<path>","key":"<key>","value":"<value>","status":"validated","dry_run":true,
 "persisted":false,"next":"re-run without --dry-run to write config.json"}
```

`detect` with a detector that has no steps, exit 0: the detection is evaluated on `--scene` and
returned with `status: "validated"`, `dry_run: true`, `steps_executed: false`, `persisted: false`,
`next` and the `result`, without `result_path`. No result file is written, so `env resolve`,
`env status` and `{env:…}` markers keep reading the stored result. A detector with steps keeps its
existing `planned` preview.

The human-readable line of any response whose data has `dry_run: true` ends with
` (dry run: nothing executed or stored)`; JSON output is unchanged.

## Commands

Commands in the current inventory and capability declarations. "Checks first" lists the local checks a
refused form runs before it refuses; every other check runs only on a real invocation.

| Command | Mode | Code or marker | Checks first / notes |
|---|---|---|---|
| `help` | no_effect | | |
| `version` | no_effect | | |
| `paths` | no_effect | | |
| `capabilities` | no_effect | | |
| `doctor` | no_effect | | |
| `status` | no_effect | | since Workflow #434 LAB-2b the CLI module's core row (it only reads), not actinglab's own command; no capability entry |
| `devices` | no_effect | | retired |
| `schema` | no_effect | | |
| `list` | no_effect | | |
| `touch-probe` | refused | `dry_run_unsupported` | positional arguments, `--touch-backend`; alternative `session status --diagnostics` |
| `tap` | preview | `dry_run` | input preview |
| `swipe` | preview | `dry_run` | input preview |
| `long-tap` | preview | `dry_run` | input preview |
| `look` | refused | `dry_run_unsupported` | its own flags and their values first; alternative `frame` (#517 LOOK-2: a look releases its frames' Lab pins and writes its image) |
| `realtime pause` | refused | `dry_run_unsupported` | its own flags first; no read-only alternative (Realtime S5: the Runtime may press the battle's pause) |
| `realtime resume` | refused | `dry_run_unsupported` | its own flags first; no read-only alternative (Realtime S5: the Runtime presses the battle's resume) |
| `realtime step` | refused | `dry_run_unsupported` | `--ms` and its value first; no read-only alternative (Realtime S5: the Runtime resumes the battle and pauses it again) |
| `key` | preview | `dry_run` | input preview; named keys are normalized (`back` is `4`) |
| `text` | preview | `dry_run` | input preview |
| `capture` | mixed | | `--out <path>` (any form other than diagnose): refused, `dry_run_unsupported`, flag parsing only, alternative `capture diagnose`; `diagnose` / `--diagnose`: no_effect |
| `detect` | preview | `dry_run` | `validated` without steps, `planned` with steps |
| `detect-page` | no_effect | | |
| `recognize` | no_effect | | |
| `recognize-artifact` | no_effect | | |
| `observe` | mixed | | `--capture --record`: refused, `record_flag_unsupported`; `--with-frame <path>` (offline and `--capture`, without `--record`): refused, `dry_run_unsupported`, flag parsing only, alternative `observe` without `--with-frame`; `--preview` (Workflow #410 item 1: a JPEG file written): refused the same way, alternative `observe` without `--preview`; a bare `--with-frame` and other forms without `--record`: no_effect |
| `replay` | refused | `offline_device_scope_forbidden` | positional arguments; the command only reads, the whole package (Workflow #308 SEL-L6a) and one select step's scan with `--select` and `--scan` (SEL-L6b) |
| `recognition-regression` | refused | `offline_device_scope_forbidden` | positional arguments; the command only reads (Workflow #331 RSU-1) |
| `package list-check` | refused | `offline_device_scope_forbidden` | positional arguments; the command only reads a package and its saved frames and writes nothing (Workflow #503 LIST-A3, [resource-readings.md](resource-readings.md), "Offline") |
| `do` | preview | `executed_false` | `--capture --dry-run` writes the registered debug audit events; `--preview` (Workflow #410 item 1, the frame after a performed action) is refused with `validation_failed` under any dry run |
| `ensure` | preview | `executed_false` | as `do` |
| `wait` | no_effect | | |
| `current-page` | no_effect | | |
| `is-visible` | no_effect | | |
| `locate` | no_effect | | |
| `layout probe` | no_effect | | reads a package and one saved frame; with `--calibration-root`, also the game's registry, page list and calibration declaration; writes nothing (Workflow #392 DA-L0, #522 C4, [display-adapter.md](display-adapter.md) section 14) |
| `layout boxes` | mixed | | without `--out`: no_effect, it reads a package and a saved frame (or a frame's size) only; `--out <png>`: refused, `dry_run_unsupported`, after the flags and before the package is read, alternative `layout boxes` without `--out` (its picture is a file written; Workflow #522 C, [display-adapter.md](display-adapter.md) section 14) |
| `unknown-screen probe` | no_effect | | reads a game root's registry, page list and `interrupts.json`, one feature package and one saved frame; writes nothing ([contained-page-observation.md](contained-page-observation.md), "The offline trial") |
| `color probe` | no_effect | | reads saved frames; writes nothing ([actinglab-capabilities.md](actinglab-capabilities.md), "Colors of an area") |
| `tap-target` | preview | `executed_false` | |
| `navigate` | preview | `executed_false` | |
| `monitor` | no_effect | | retired |
| `stream` | mixed | | `stream check`: no_effect; every other form, `--input-relay` included: preview, `capture_dry_run` |
| `record` | mixed | | `start`, `step`, `amend`, and (Workflow #449 REC-ARCH) `archive` and `reopen`: refused, `dry_run_unsupported`, action name only, alternative `record status` (start, archive, reopen) or `record candidates` (step, amend); `status`, `candidates`, (#463 S2-1, its own entries `record ready` and `session record ready`) `ready` and (#463 S2-13) `frames`: no_effect; (#463 S2-2, its own entries `record review` and `session record review`) `review`: mixed, `--no-preview` no_effect, without it refused, `dry_run_unsupported`, after the flags and before the recording is read, alternative `record review --no-preview` (its previews are files written); `stop`, `mark`: preview, `dry_run`; `build-task`, `promote`, `publish`: refused, `resource_production_retired`; `draft` (`record` only, since Workflow #434 LAB-5G4c, its own entry `record draft`): no_effect, it changes nothing |
| `explain` | no_effect | | |
| `config get` | no_effect | | |
| `config set` | preview | `dry_run` | `validated`, `persisted: false` |
| `env resolve` | no_effect | | |
| `env status` | no_effect | | |
| `lab run` | refused | `explicit_offline_entry_required` (exit 3) | flag parsing, legacy routing flags; alternative `package dry-run` |
| `lab validate` | no_effect | | |
| `lab signatures` | refused | `dry_run_unsupported` | `register`, `match`, `retire`; no check first; alternative the read-only `actingledger --state-root <historical-root-up-to-4-GiB> signatures --through <sequence> --catalog-state-root <registered-ledger-root-up-to-4-GiB> --catalog-through <sequence>`, which refuses a longer ledger (`diagnostic-signatures.md`) |
| `lab debug-package` | refused | `dry_run_unsupported` | no check first; alternative `lab validate` |
| `lab watch` | no_effect | | |
| `lab unpin` | refused | `dry_run_unsupported` | no check first; alternative `lab watch` |
| `lab export-evidence` | refused | `dry_run_unsupported` | no check first; no alternative |
| `lab replay-evidence` | no_effect | | |
| `lab start` | no_effect | | reserved, always refuses |
| `lab status` | no_effect | | |
| `lab lease` | no_effect | | retired |
| `lab preempt` | no_effect | | retired |
| `lab release` | no_effect | | retired |
| `lab receipt` | no_effect | | |
| `lab evidence` | no_effect | | |
| `lab arbitrator` | no_effect | | retired |
| `lab vendor-stdio-selftest` | no_effect | | registered transient log |
| `package validate` | no_effect | | |
| `package preflight` | no_effect | | shared contained-task preparation |
| `package check` | no_effect | | reads only: the Runtime's structural admission (Workflow #411 A5) |
| `package dry-run` | refused | `offline_device_scope_forbidden` | positional arguments, `--version` |
| `package inspect` | no_effect | | |
| `package run` | refused | `dry_run_unsupported` | flag parsing, legacy routing flags, `--zip`, package validation, instance selector; alternative `package dry-run` |
| `package build-task` | refused | `resource_production_retired` | pure parsed admission |
| `package build-pack` | refused | `resource_production_retired` | pure parsed admission |
| `package bundle` | refused | `dry_run_unsupported` | flag parsing only; alternative `package preflight` |
| `package fmt` | mixed | | `--check`: no_effect; without `--check`: refused, `dry_run_unsupported`, flag parsing only, alternative `package fmt --check` (Workflow #390 TOOL-1) |
| `package loading` | mixed | | `--check`: no_effect; `--write`: preview, `dry_run`: every check of `--write` runs and nothing is written; `status: "preview"`, `written: false`, a pack `--write` would write with `state: "stale"` (Workflow #407 LOAD-1) |
| `package edit` | preview | `dry_run` | the edits are applied and the edited package admitted in memory; `validated`, `written: false`, `persisted: false`, no file written (Workflow #390 TOOL-1) |
| `package fix-select` | preview | `dry_run` | the conversion is made and the converted package admitted in memory; `validated`, `written: false`, `persisted: false`, no file written (#463 SEL-F, [lab-recording.md](lab-recording.md), "Converting a package from its own files") |
| `package variables` | no_effect | | reads one package's control declaration only (Workflow #463 V3) |
| `standard-pack adopt` | preview | `dry_run` | every check runs, the check tree under the state directory's `adopt-check/` included; `validated`, `written` empty and `would_write` what it would write; nothing is written in the repository and no copy is kept (Workflow #464 P1) |
| `operation validate` | no_effect | | |
| `operation inspect` | no_effect | | |
| `operation explain` | no_effect | | |
| `operation dry-run` | no_effect | | reserved |
| `operation run` | no_effect | | always refuses (`lab_lease_required`) |
| `control inspect` | no_effect | | |
| `control verify` | no_effect | | |
| `control probe-click` | no_effect | | always refuses |
| `control export` | no_effect | | reserved |
| `control diff` | no_effect | | |
| `scheduler status` | no_effect | | reserved |
| `scheduler pause` | no_effect | | reserved |
| `scheduler resume` | no_effect | | reserved |
| `scheduler start` | no_effect | | reserved |
| `scheduler stop` | no_effect | | reserved |
| `scheduling compile` | refused | `validation_failed` | argument size bound; the command is read-only |
| `scheduling timeline` | refused | `validation_failed` | as `scheduling compile` |
| `resource restore` | refused | `dry_run_unsupported` | flag parsing, `--repo`; no alternative |
| `resource validate` | no_effect | | |
| `resource convert` | refused | `resource_production_retired` | pure parsed admission |
| `resource compile-maa` | no_effect | | |
| `resource` import route of the external-tool data (reserved) | no_effect | | reserved; one of the two inventory entries whose names the C2 genericity guard keeps out of `contracts/` |
| `resource` drift route of the external-tool data (reserved) | no_effect | | reserved; the other such entry |
| `resource check-release` | no_effect | | retired (Workflow #411 RV-1): refused with `resource_check_release_retired` (exit 2), which names `resource verify`, until 0.12.47; since then (Workflow #434 LAB-2) the word is gone and the code is retired |
| `resource verify` | refused | `dry_run_unsupported` | flag parsing (Workflow #411 RV-1: it writes its work directory and report); no alternative |
| `resource regression` | no_effect | | reads the checkout's cases and packages only (#463 RC-1, [resource-regression-case.md](resource-regression-case.md)) |
| `standard-pack check` | no_effect | | reads an installed game root only (Workflow #373 NAV-T) |
| `standard-pack compose` | refused | `dry_run_unsupported` | flag parsing only (ROUT-L RL-1a: it writes a new directory); alternative `standard-pack check` |
| `standard-pack build` | refused | `dry_run_unsupported` | flag parsing (Workflow #464 P2: it writes its product and its work into `--out`); no alternative |
| `standard-pack ready` | no_effect | | reads a game root only (Workflow #464 P3) |
| `standard-pack status` | no_effect | | reads a game root, its packs' directories, the trial records of the state directory and, with `--repo`, the checkout's packs only (Workflow #463 S3-14) |
| `standard-pack trial` | mixed | | `--plan`: no_effect, it reads the package directory, `--root` and the state directory's place only, writes nothing and sends nothing (Workflow #463 S3-10); without `--plan` (the run, and `--collect`): refused, `dry_run_unsupported`, after the flags and before anything is read, alternative `standard-pack trial --plan` (Workflow #463 S3-11: the run sends one run and writes its record, `--collect` writes the record) |
| `standard-pack catalog` | mixed | | `--plan`: no_effect, it reads the game root's `bundle.json`, `schedule.json`, `pack-catalog.json` and `ui.json` and answers the document it would write, writing nothing (Workflow #477 PC-1; fix round 1: of a resource repository's checkout it reads `applications.json` and `packs/` instead of `bundle.json` and makes the registry in a scratch directory of the system's temporary folder, removed again before it answers, a transient write); without `--plan`: refused, `dry_run_unsupported`, after the flags and before anything is read, alternative `standard-pack catalog --plan` (the line writes `pack-catalog.json`) |
| `runtime reset` | refused | `dry_run_unsupported` | positional arguments, Runtime flags, `--state-root`, instance; no alternative; no capability entry |
| `runtime observe` | no_effect | | |
| `ledger show` | no_effect | | retired |
| `ledger events` | no_effect | | retired |
| `ledger receipts` | no_effect | | retired |
| `ledger diagnose` | no_effect | | retired |
| `ledger evidence` | no_effect | | retired |
| `session status` | no_effect | | |
| `session bootstrap` | no_effect | | retired |
| `session throat-policy` | no_effect | | |
| `session capture-policy` | no_effect | | |
| `session record-policy` | no_effect | | |
| `session self-heal-policy` | no_effect | | |
| `session self-heal-plan` | no_effect | | retired |
| `session phase-c-plan` | no_effect | | retired |
| `session readiness` | no_effect | | retired |
| `session connect-plan` | no_effect | | retired |
| `session stream-plan` | no_effect | | retired |
| `session queue` | no_effect | | retired |
| `session command-check` | no_effect | | retired |
| `session submit-plan` | no_effect | | retired |
| `session validation-plan` | no_effect | | retired |
| `session start` | no_effect | | retired |
| `session stop` | no_effect | | retired |
| `session cleanup` | no_effect | | retired |
| `session daemon` | no_effect | | retired |
| `session request` | no_effect | | retired (always exit 6) |
| `session contract` | no_effect | | |
| `session api` | no_effect | | |
| `session transport` | no_effect | | `plan`: retired (always exit 6, `trusted_remote_transport_retired`) |
| `session journal` | no_effect | | retired |
| `session events` | no_effect | | retired |
| `session response` | no_effect | | retired |
| `session request-state` | no_effect | | retired |
| `session monitor-policy` | mixed | | `status`: no_effect; `set`, `clear`: refused, `dry_run_unsupported`, action name, flag parsing and legacy flags first (the `set` value checks run only on a real invocation), alternative `session monitor-policy status` |
| `session instance` | mixed | | `list`, `registry` and the retired verbs: no_effect (#402 HS-L: `list` and `registry` read the Runtime's backends in effect for their `runtime_backends` column, a read); `app <launch\|stop\|force-stop\|restart>`: refused as `session app` |
| `session app` | refused | `dry_run_unsupported` | the verb, legacy routing flags, `--package`, configuration read and instance resolution, verb validity; alternative `session status --diagnostics`; `details` carry `action` and `instance` |
| `session backend` | refused | `dry_run_unsupported` | the options (`--touch <name>`, `--capture <name>` or `--clear` alone, each once, no other option or word) and `--instance`; alternative `session instance list`, whose `runtime_backends` column reads the backends in effect; `details` carry `instance` and `change` `{touch, capture, clear}` (#402 HS-L, since 0.12.40) |
| `session capture` | mixed | | as `capture` |
| `session stream` | preview | `capture_dry_run` | the `check` form (its own entry `session stream check`): no_effect |
| `session recover` | preview | `executed_false` | the `--stale-capture` form (its own entry): no_effect |
| `session lease` | no_effect | | retired |
| `session record` | mixed | | as `record` |
| `run list` | no_effect | | |
| `run show` | no_effect | | since Workflow #434 LAB-2b the CLI module's core row (it only reads), not actinglab's own command |
| `run open` | no_effect | | |
| `run summary` | no_effect | | |
| `run export` | refused | `dry_run_unsupported` | the run id, configuration read, `--out`; no alternative; `details.run_id`; no capability entry |
| `report export` | refused | `actingctl_usage_invalid` (exit 1) | since Workflow #467 RPT-1 (0.12.61) the CLI module's core row ([problem-report.md](problem-report.md)), not actinglab's own command, whose placeholder (`--last-error`) is gone: `--dry-run` is no parameter of the row and is refused by name (`argument_problem` `unknown`) before anything is read or written; the row itself only reads and writes its one archive into `--out`; no capability entry |

`record stop` and `session record stop` run the L4 generator and self-checks in memory under
`--dry-run`, return `dry_run: true` and status `validated`, and preserve the recording and output
artifacts. A missing session returns `not_started` with the same dry-run marker. `record mark`
and its session alias likewise preview the mark changes with `dry_run: true`.

`resource catalog` is `no_effect`: it reads the authoring catalog and its validation results.

All nine device recording forms (#463 S1-1: the last three rows, each with its own capability
entry since its fix round 2) declare `refused` and stop before recording locks, Runtime access or
saved recording changes. `--dry-run` is recognized at
every argv position.

| Form | `dry_run_refusal_code` | Refusal owner |
|---|---|---|
| `capture --record` | `dry_run_unsupported` | capture entry, before configuration/recording access |
| `session capture --record` | `dry_run_unsupported` | the same capture entry |
| `observe --capture --record` | `record_flag_unsupported` | the shared record flag gate before dispatch |
| `do --capture --record` | `record_flag_unsupported` | the shared record flag gate before dispatch |
| `session app --record` | `record_flag_unsupported` | the shared record flag gate before dispatch |
| `session instance app --record` | `record_flag_unsupported` | the shared record flag gate before dispatch |
| `tap --record` | `record_flag_unsupported` | the shared record flag gate before dispatch |
| `swipe --record` | `record_flag_unsupported` | the shared record flag gate before dispatch |
| `long-tap --record` | `record_flag_unsupported` | the shared record flag gate before dispatch |

## Bootstrap and transient writes

These writes exist today, are not changed and are not side effects for this contract; they apply
to `preview` and `no_effect` alike:

- the salt `<state>/env-detection/.local_salt`, generated only when it is missing, by `detect`,
  `env resolve`, `env status` and by resolution of `{env:…}` markers in `session recover`; a request without a marker
  does not reach it;
- the session state directory that retained `record` / `session record` actions, `status`
  and `candidates` included, create before they run;
- the existing per-instance recording lock and its holder metadata, used by `record stop`
  and `record mark` previews to read one consistent recording; the operating-system lock
  is released when the command exits;
- the `lab vendor-stdio-selftest` log under the system temporary directory, deleted afterwards;
- the Runtime debug audit events of `do` / `ensure` with `--capture --dry-run`.

## Read audit boundary

A read request leaves the read-only audit events the Runtime itself writes, such as the
`command.received` of a read-only observation; a status read writes none (Workflow #383 AO-4q).
These are not side effects for this contract. The previews and
refusals added by #341 do not send even a read request: they open no Runtime connection.

## Agent guidance

- Read `commands[].dry_run_mode` before probing a command with `--dry-run`.
- `refused` only means the flag is rejected; it does not mean the command has a side effect
  (`scheduling compile`, `scheduling timeline`, `package dry-run`, `replay` and
  `recognition-regression` only read).
- A dry-run refusal is not an argument error. Run the read-only alternative it names; never drop
  `--dry-run` and retry on your own.
- `planned` and `validated` are not an admission; `not_checked` names what was not checked.

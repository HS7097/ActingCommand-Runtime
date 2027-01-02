# Command-line installation (the Lab's rescue module)

Workflow #421 (Alice, #405, 2026-10-24: 「你这边直接开始使用/新增命令行安装的方式就行」). The
frozen model is INST-M v1.0 (`rd-1024\install-design\model.md`). The Lab's rescue module
(`actinglab <row>`, "The Lab's rescue module" below) installs, updates and rolls back a **single-location root** from the command line: verified release
builds kept under the root, an in-place update with a journal, a gated rollback, the
configuration candidate, the instances, the standard packs and a fresh root. It is the
installer of a single-location root ([runtime-watchdog.md](runtime-watchdog.md), "Layout").
Until Workflow #434 LAB-7 (0.12.168) `actingctl install` ran the same commands; LAB-7 deleted it.

A UI drives these commands as child processes (`actinglab <row>`) and reads their one result
line; which rows the Lab's MCP server serves, and how, is [lab-two-entries.md](lab-two-entries.md)
§5's. The commands are game-neutral: every alias, game, package and value comes from the configuration
or a bundle; nothing in Tools names one, nor a path of a machine.

Slices (model §12): INST-0 this document and the codes; **INST-1** release verify and stage,
adopt, update plan and apply, rollback with its gate, undo, resume, status, leftovers, the
journal, the writer lock, `actingd check-config --install-root`, the `install` configuration
section and watchdog row 7a″; INST-2 the formal stop and start, the hold, the guards and the
composite update; INST-3 the configuration candidate; INST-R and INST-5 the instances; INST-4
the packs; INST-6 a fresh root; INST-7 the offline preparation check. Each section names its
slice; a command of a later slice is refused by an earlier build as an unknown command
(`actingctl_usage_invalid`).

## Layout

A single-location root `<root>` holds `runtime\BUILD-MANIFEST.json`, no `install\active.json`,
and its configuration `actingd.config.json`. The installer owns `<root>\install\`:

| Path | What | Writer |
|---|---|---|
| `install\writer.lock` | held exclusively for every change of `runtime\`, `tools\`, the configuration file or a game root; created when missing | installer |
| `install\state.json` | `actingcommand.install-state.v1` (below): the live build, the kept builds, the pack register, the committed configuration's SHA-256 | installer (`.part`, flush, rename) |
| `install\current.json` | the one unfinished operation `{operation_id, kind, started_at_unix_ms}`; absent when none | installer |
| `install\operations\op-<unix_ms>.json` | `actingcommand.install-operation.v1`, the journal (below) | installer |
| `install\builds\<commit40>\runtime\`, `tools\`, `release.json` | kept builds, each verified against its own manifests; the source of every update and rollback | `release stage`, `adopt` |
| `install\candidate\actingd.config.json`, `base.json` | the staged configuration and the SHA-256 of the live file it was built on (INST-3) | `config *`, `instance *` |
| `install\identity.json` | `actingcommand.installation-identity.v1`, the installation's number (Workflow #453 S11, [state-root-installation.md](state-root-installation.md)); not the installer's: no installer command writes, moves, renames, keeps or lists it, so an update, a rollback, an undo, `status`, `leftovers` and `place` leave it as it is | the Runtime: the first start of the installation that finds none (`.part`, flush, then a hard link that fails when the file is there, or an exclusive create where hard links are not supported; once) |
| `install\runner-hosts\` | External runners L3 (since 0.12.198): what a runner's host is unpacked into before it is placed, and what of one was given up or taken back | `external-runner host place`, its `undo` |
| `<root>\runner-hosts\<kind>\<version>\` | External runners L3: the hosts of external programs, each version in a folder of its own, never replaced and never removed ("The hosts placed in the root") | `external-runner host place` |

**Kept files.** On a single-location root Tools deletes nothing but what the step `prune` that ends
an update that succeeded removes: the kept builds beyond the 10 listed last and the renamed program
files of the operations before the update but the newest one ("What an update keeps", #503
INST-KEEP, since 0.12.133); `install leftovers` lists what is kept. The single-location kept files:

- `<file>.old-<ms>`: a replaced program file, game-root item or game root;
- `<file>.rolledback-<ms>`: a file an undo moved aside (of the configuration and the build manifests,
  since 0.12.205, a copy of it);
- `actingd.config.json.prev-<ms>`: a replaced configuration (INST-3);
- `<kept file>.copy`: since 0.12.205, a kept copy of the configuration or a build manifest, or a
  swap's part made again as its file was put back, whose writing was cut off ("Stopped while a file is
  replaced"); nothing reads it, and it refuses no plan;
- `<name>.new-<ms>.part`: a file or folder an operation is staging; `<name>.abandoned-<ms>` when an
  undo abandoned it; the rescue module's `instance add` (INST-5) writes its candidate so before its
  operation opens, `<ms>` the command's own milliseconds;
- `install\builds\<commit>.pruning-<ms>`: a kept build's folder an update's `prune` set aside and
  could not wholly remove; the next update's `prune` removes it (#503 INST-KEEP fix round 1);
- `install\current.json.finished-<ms>`: the marker of a finished operation.

`<ms>` is the operation's Unix milliseconds (`op-<ms>`), so each kept name says which operation
made it. `.old-<unix_ms>` and `.part` are names the bundle grammar reserves for exactly this
(`package.rs`, reserved ids), so they never collide with a pack directory. No installer command
touches the state root or the ledger; the rescue module's `new` (INST-6, built by Workflow #453
S4) only creates the empty state-root directory.

**The installation's entries beside the Runtime's** (Workflow #452; the coordinator's ruling of
2026-11-13 on board #452, a requirement on the slice that builds the inventory, R-15e). Directly
under a single-location root the graphical installer writes entries that belong to the
installation without being the Runtime's own: the files `acui.toml` (the console's settings of that
root), `install-wizard.log` (the graphical installer's log) and `install-wizard.config.json` (the
complete configuration it hands to `config replace`), and the directory `licenses` (the third-party
licence texts it places). The inventory, when it is built, lists none of them as `foreign`; which
other class each takes is that slice's to state. `vision` is not one of them: it is the
root-relative default of the configuration's vision root, governed by the configuration and not by
this statement. Nothing reads this list yet: no installer command of this build takes an
inventory.

### A root of the A/B layout

Since 0.12.200 no program of the Runtime runs from the old two-slot layout (`<root>\A`, `<root>\B`, the
slot in use named by `install\active.json`). A root that holds `install\active.json`, whatever the
file holds, is refused by the installer, the watchdog, the Lab and `actingd`, and never used as a
single-location root; so is each of these programs started from a slot, or from a kept build of such a
root, whatever the root holds. An `actingd` that runs from anywhere else refuses such a root's
configuration as its `--config`: a file beside `install\`, as the root's own, and any file below
`install\generations\`, where the layout kept one for each generation (a file that is not there is
`config_unavailable`, as ever). The installer, the watchdog and the Lab answer
`install_command_refused` with `layout_ab_unsupported`, the file or the slot as its `path`; `actingd`
and the programs that cannot name that code, `install_process_slot_mismatch`. The variables
`ACTINGCOMMAND_INSTALL_ROOT` and `ACTINGCOMMAND_INSTALL_SELECTION` are not read. What the layout wrote
still reads, and the members it filled keep their place in every report, with a single-location root's
value (fixed: the watchdog's `layout` `single`, `generation` and `slot` null; no `config_generation` in
a Runtime's `config.selection`).

## Common rules

- **Form.** This document names the installer's commands `install <group> <verb>`, as their
  journals and codes name them (`operation` `install_release_verify`, `install_adopt`, …;
  `install adopt`, `install undo`, `install resume`, `install status` and `install leftovers` have
  no verb), with the inputs the installer takes (`--root <root>`, `--plan <id>`, `--preview`,
  `--accept-ledger-one-way`, `--stop --hold <reason> --start`, `--known-pause`, `--ack-guard`,
  `--with-config`). A person runs each as the Lab's rescue row that "The Lab's rescue module" maps
  it to (`actinglab <row>`): the row acts on the root of the `actinglab.exe` that runs it, takes
  none of those inputs and sets them as that section says (one call plans and applies, a one-way
  ledger edge is journalled, every pause is known, a failed guard is noted). The state root comes
  from the root's configuration.
- **Output.** Exactly one JSON line on stdout, `{…result, "outcome": …}`, through the Lab's
  result line (`crates/lab-ops`' `cli_line`, #378 A5). A refusal's line carries the members that say why (for example the
  failed `edges` of a plan) beside its outcome. A warning, error or fatal top adds its developer
  line on stderr. The exit code is the top outcome's category: 0 success, info or warning; 1
  error (usage included); 2 fatal. `ACTINGCOMMAND_DETAIL` is honoured. No English prose on the
  interface: codes and fixed-key values only.
- **Codes** (ruling 54, "Outcome codes" below). Every command answers one code of the family,
  its value `operation` naming the command (`install_release_verify`, `install_adopt`, …):
  **done** (`install_command_done`), a **caveat** (`install_caveat_noted`, a warning: the work
  went on, `install_caveat` says what was left unchecked or pending; a `note` link of done, or
  the top when the command's result is itself the caveat), or a **refusal**
  (`install_command_refused`, `install_refusal` says why). A step that fails after a change on
  disk is `install_operation_interrupted` (fatal). Below, "refuses `x`" names the
  `install_refusal` token `x` and "the caveat `y`" the `install_caveat` token `y`; a mutating
  command's done carries `installation_changed`, `false` when there was nothing to do.
- **Read-only commands** write nothing: `release verify`, every `plan`, `status`, `guards`,
  `config show`, `config diff`, `leftovers`.
- **Mutating commands** each open one operation, journalled step by step (below). A root has
  at most one unfinished operation (`install\current.json`); every other mutating command then
  refuses `operation_unfinished` with its `install_operation_id` and leaves the root alone.
- **Plan and apply.** `update`, `rollback`, `pack place`, `pack remove` and `config commit`
  apply only with `--plan <plan_id>` from a plan of the same inputs. `plan_id` is `plan-` and
  the first 16 hex digits of the SHA-256 of the canonical plan document (members sorted, no
  whitespace), which covers the inputs, the builds, the file and item actions, the interface
  edges, the defaults diff, the configuration SHA-256 values and the check-config summaries;
  process ids, times and the rollback gate's ledger figures are not in it. Apply recomputes the
  plan under the writer lock and refuses `plan_changed` on any difference.
- **Guards** (INST-2). Each command lists its guards as `guards: [{id, result: pass | fail |
  not_evaluated, values}]`. A `fail` or `not_evaluated` refuses `guard_failed`
  (`install_guards`) unless the person names it with `--ack-guard <id>`; acknowledgments are
  journalled.
- **Which program runs it.** The root's `tools\actinglab.exe`, or a kept build's
  `install\builds\<c>\tools\actinglab.exe` ("A deploy since LAB-7" below). The running program
  is the installer **I** of the interface checks; its ranges are its own declaration
  (`component-interfaces.json`, the same file its manifest carries). A scratch copy of a root for
  a rehearsal is a root of its own, run by its own `tools\actinglab.exe`.
- **Progress.** The journal is rewritten after every step; `install status --operation <id>`
  answers it.

## Release verify and stage (INST-1)

```text
actinglab release verify <dir> [--facts <release-facts.json>] [--expect-tag <tag>] [--expect-commit <hex8+>]
actinglab release stage  <dir> [--facts …] [--expect-tag …] [--expect-commit …] [--local-build]
```

`--dir` holds `actingcommand-runtime-<c>.zip`, `actingcommand-tools-<c>.zip` and `SHA256SUMS`
(`<sha256 hex>  <file name>` lines), as the Release workflow publishes them, or (Workflow #429
R-15b, A.4 b, since 0.12.35) a **UI release**: `acui-windows-<u>.zip` and `SHA256SUMS`, as the UI
repository's release workflow publishes them, its files at the zip's root. The reader tells the
two apart by the zip names. `--facts` is the
release-facts file `actingcommand.release-facts.v1` that a fetch script or a UI downloader
writes from the release (Tools reads no token; its network access is only the downloads of
"Downloads" below):

```json
{"repository": "<owner>/<name>", "tag": "<tag>", "commit": "<40 hex>", "prerelease": true,
 "assets": [{"name": "<file name>", "size": 0, "digest": "sha256:<64 hex>"}]}
```

An optional `schema_version` member, when present, is `actingcommand.release-facts.v1`. The
assets name both zips and `SHA256SUMS`.

**Downloads** (Alice, ruling 45, #421 comment 6380164338). `release stage` and `install new` may
download a release's files, and the vision and OCR models of a fresh root, from fixed GitHub
release URLs. The URLs and the expected SHA-256 values come from the configuration or from the
release metadata (the release-facts file, its asset digests), never from the program: nothing in
Tools names a URL. A downloaded file is used only after its SHA-256 matches its expected value;
a mismatch refuses as the local checks do (`digest_mismatch`). No other network access: Tools
reads no token and no `gh` configuration. INST-1 does not download: its `release verify` and
`release stage` read a folder the fetch script or a downloader filled; the download comes in a
later slice (with INST-6's fresh root, whose vision models need it). **Amended by Workflow #453
S4** (the coordinator's ruling on board #453, not the owner's words): a fresh root downloads
nothing, so `install new` and the fresh root's models leave this paragraph, which now holds for
`release stage` only. The rescue module's `new` takes a release folder or a kept build folder
that is already there (`--build`); a fresh root's vision and OCR models come by the rescue row
that places a vision root, never by a download.

Checks (every failure is listed, not only the first; each is a `release_check` token):

1. Exactly one Runtime zip and one Tools zip, of the same commit `<c>`, or exactly one UI zip of
   commit `<u>` and no other release zip (`zip_set`). Since 0.12.35 (R-15b) a zip the reader
   recognises as none of the three (any name ending `.zip`, in any case, that is not
   `actingcommand-runtime-<40 hex>.zip`, `actingcommand-tools-<40 hex>.zip` or
   `acui-windows-<40 hex>.zip`) refuses `zip_set` too, one failure per zip with its name as
   `file`, instead of being passed over; so does a UI zip beside another release zip, each zip
   named. Files that are not zips (a facts file, notes) are not looked at. `SHA256SUMS` lists
   every zip (`sums_missing`) with its SHA-256 (`sums_mismatch`).
2. With facts: the file reads (`facts_invalid`); each zip's and `SHA256SUMS`' SHA-256 equals its
   asset digest (`digest_mismatch`); `facts.commit` is `<c>` (`facts_commit_mismatch`);
   `--expect-tag` equals `facts.tag` (`tag_mismatch`; `--expect-tag` without `--facts` is a
   usage error). Without facts the result is the caveat `release_unconfirmed` as the top (a
   warning, with done's `commit_sha`): tag and digests not checked.
3. Each zip is extracted (`zip_unreadable`) into the stage's `.part` folder, or a work folder
   under `%TEMP%` for `verify`: its root `BUILD-MANIFEST.json` reads (`manifest_invalid`); its
   layout is `distribution-v1` (Runtime) or `platform-tools-v3` (Tools) (`manifest_layout`); its
   `repository` equals `facts.repository` when facts are given (`manifest_repository`); its
   `commit_sha` is `<c>` (`manifest_commit`); the extracted files are exactly the manifest's
   files and `BUILD-MANIFEST.json` (`file_set`); every file has the manifest's size and SHA-256
   (`file_mismatch`).
4. Both manifests declare `interfaces` valid by the parse rules of
   [component-interfaces.md](component-interfaces.md) (`interfaces_invalid`) and equal
   `speaks` (`interfaces_differ`). `--expect-commit` is a prefix of `<c>`
   (`commit_prefix_mismatch`).
5. **A UI release** (R-15b): the facts' `repository` is the UI repository's, and the checks of 2
   and 3 apply to its one zip, extracted into `ui\`: the manifest reads (`manifest_invalid`), its
   `repository` equals the facts' (`manifest_repository`), its `commit_sha` is `<u>`
   (`manifest_commit`), the files are exactly the manifest's (`file_set`) with their sizes and
   SHA-256 (`file_mismatch`); a UI manifest names no payload layout. Its `interfaces` is a UI
   declaration valid by the parse rules (`interfaces_invalid`), and its
   `installation_selection_schema` is `actingcommand.install-selection.v<N>` with N in the
   declared `install-selection` range (`selection_schema_mismatch`; a manifest without one breaks
   it too, except, since 0.12.200, where the declared range is [0, 0]). Results and the kept `release.json` carry `member: "ui"`; a Runtime pair's carry no
   such member, so they are as before.

Results: done (`commit_sha`, `tag`) with the result members `commit`, `tree`, `tag`,
`prerelease`, `interfaces` and `files` (the count), or the refusal `release_check_failed`
(`release_checks`) with `failures: [{check, file?, expected_sha256?, actual_sha256?}]`.
`verify` writes nothing under any root; its work folder is left under `%TEMP%` and named in the
result (`work_dir`).

`stage` is a journalled operation (`kind` `release_stage`). It needs facts or `--local-build`
(`facts_missing`); `--local-build` accepts an exact-SHA Actions build for rehearsals and is
journalled. Steps: `extract` into `install\builds\<c>.new-<ms>.part\{runtime,tools}`, then
`verify_tree`, then `place_build` (the part folder renamed `install\builds\<c>` with
`release.json`: the facts, the verification result and `local_build`), then `record_state` (the
build added to `state.json`). The checks that need no extraction run before the operation
opens, so their refusal writes nothing; a check of the extracted files that fails renames the
part folder `install\builds\<c>.abandoned-<ms>` and finishes the operation with the refusal.
Staging a build that is already kept and verifies answers done with `installation_changed:
false` (the member `unchanged: true`) and opens no operation. A root that `release stage` writes
need not be adopted yet: it writes only `install\`.

A **UI release's stage** (R-15b) is the same journalled operation with three steps: `extract`
into `install\ui-builds\<u>.new-<ms>.part\ui`, `verify_tree`, and `place_build` (the part renamed
`install\ui-builds\<u>` with its `release.json`). It writes no `state.json`: `install-state` v1
lists no UI build. A kept UI build that verifies answers `unchanged`; one that does not refuses
`build_invalid`. `resume` and `undo` take its journal as they take a Runtime stage's; a folder
that holds the other kind of release when a stage resumes ends it interrupted with `zip_set`.

## Adopt (INST-1)

```text
actinglab adopt [--mcp true|false]
```

The first command on a root that scripts installed. It verifies `runtime\` and `tools\` against
their own manifests (the same commit, every listed file's SHA-256; files the manifests do not
list, such as `.old-*`, are ignored), copies exactly the listed files and both manifests to
`install\builds\<live commit>\`, and writes `state.json`: the live build, the pack register from
each `<standard-pack root>\<game>\bundle.json` (the configuration's `standard_packs.root`; source
repository and commit, `package_range: null`, since a placed root keeps no `interfaces.json`) and
the live configuration's SHA-256. A listed live file that differs from its manifest refuses
`live_build_modified` (`count`, `files`). A second adopt of the same live build answers done
with `installation_changed: false` (the member `unchanged: true`). Adopt is a journalled
operation (`kind` `adopt`: `copy_build`, `place_build`, `record_state`). `--mcp false` (since
0.12.195) takes the root over without the two MCP programs ("Without the MCP programs"); without
`--mcp` a root not adopted yet that lacks them refuses `live_build_modified`, as before. An adopt of
the build recorded as live with the other `--mcp` than the root has recorded refuses
`actingctl_usage_invalid` (`argument` `--mcp`, `argument_problem` `unusable`) and changes nothing,
whether the two programs are there or not; another build laid over the root is adopted as asked.

## Update and rollback (INST-1)

```text
actinglab deploy <commit> --plan                 # install update plan --build <commit> --preview
actinglab deploy <commit> [--dir <dir>]          # install update apply, with stop, hold and start (below)
actinglab rollback [--to <commit>] --plan        # install rollback plan
actinglab rollback [--to <commit>]               # install rollback apply, with stop, hold and start
actinglab undo <id>                              # install undo --operation <id>
actinglab op resume <id>                         # install resume --operation <id>
actinglab op status [<id>] [--check-rollback]    # install status [--operation <id>] [--check-rollback]
actinglab leftovers                              # install leftovers
```

`<commit>` is the full 40-hex commit of a kept build. INST-2 adds `--stop --hold <reason>
[--known-pause ALIAS=REASON]… [--start] [--ack-guard <id>]… [--detach]` to apply ("Formal stop,
start and the hold"), and INST-3 adds `--with-config`; without `--stop` apply needs the Runtime
stopped, and until INST-3 it leaves the configuration alone.

**Plan** (read-only; `--preview` allows a running Runtime and reports it instead of refusing):

- **Builds.** The live build: the `runtime\` and `tools\` manifests name one commit and every
  listed file verifies (`live_build_modified` otherwise). The target:
  `install\builds\<commit>` verified again (refused `build_not_kept` or `build_invalid`).
  The root must be adopted (`not_adopted`) and single-location (`not_single_location`; with
  `install\active.json` `layout_ab_unsupported`).
- **Interface edges** (below), one row each in `edges`. A failed edge refuses
  `interface_edge`. An unknown pack declaration is the caveat `pack_declaration_unknown`
  (`game`), a `note` link.
- **File plan.** Per manifest file of the target, `new`, `replace` or `same` (by SHA-256);
  `BUILD-MANIFEST.json` too. Live files outside the target's manifests are listed as `extra` and
  left in place. The target's files the root does without are no row; the plan lists them as
  `not_placed` ("Without the MCP programs").
- **Defaults diff.** Each key whose default differs between the live and the target
  `runtime\actingd.defaults.json`, and each key added or removed, with the live configuration's
  source of the key: `file` when the configuration names it, else `default`. (Instruction values
  are Runtime state; INST-2's stop reads them.)
- **check-config.** The target build's `actingd check-config --config <root>\actingd.config.json
  --install-root <root>`, and the live build's (`<root>\runtime\`, in place, without the
  option). The plan carries both summaries (outcome code, catalog plan, pending approvals, note
  codes, the standard packs registered with their pack counts) and `differs`, the summary members
  that differ, and `target_install_root`, whether the target's answer was given the option. The
  target refusing refuses the plan (`config_refused_by_target`, its outcome as the link); no
  answer refuses `check_config_unanswered`.
  - A target whose `actingd-config` range ends below 17 (every build before v0.12.18, which
    refuses more than `--config <path>` with `check_config_usage_invalid`) is run without the
    option, and a target that refuses its arguments with it (an error before any check: no
    `report` and no value) is asked again without it (INST-1b-F fix round 1, review S1 F1). Run
    from `install\builds\<c>\runtime\`, it judges the kept build's folder as the install root
    (its adb and its default vision root); the plan carries the caveat
    `check_config_without_install_root` (`commit_sha`, `path` its actingd), a `note` link, and
    only the answer's category counts.
- **Subsystems the schedules require** (Workflow #429 RB-1, since 0.12.80; register §1.514). An
  update and a rollback alike: the target build must name every subsystem that a `schedule.json` a
  start of it would read lists in `requires` ([standard-pack-schedule.md](standard-pack-schedule.md),
  "`requires`": a Runtime that does not name one refuses the file, and a start compiles the active
  catalogue generation composed from such files).
  - *What the target names*: the enabled rows of `config_manifest.subsystems` in its own
    check-config answer, the one above (the set a start of that build gives the composer); a row
    `enabled: false` names nothing. A passing answer without them (a build without the member)
    names none, so any `requires` refuses it. 0.12.77, 0.12.78 and 0.12.79 print it with a
    configuration they pass (read at their tags); 0.12.77 and 0.12.78 name neither
    `pool_list_rows` nor `catalog_business`, 0.12.79 names `pool_list_rows` and not
    `catalog_business`.
  - *A target whose check-config did not pass* (fix round 1, the coordinator's ruling): the check
    does not run, so there is neither row nor member. Its answer judged nothing (a refusal prints
    no report), and both plans refuse already for the true reason, as before: an update
    `config_refused_by_target`, a rollback the gate's part `config` (`rollback_gate_failed`), for
    which a person restores the configuration first.
  - *What is read*: the `schedule.json` of each game in use (each `game_id` of
    `policy.facts.instances`) below `standard_packs.root`; and each fragment
    (`fragments/<game>.json`) of the active generation's directory in the state root's catalogue
    store (`policy\catalogs\generations\<hex>\`), the generation each check-config answer, the
    target's and the live build's, previews as active (`policy_plan.active.catalog_hash`). Each
    file is read by the one reader of `schedule.json`: a file that is not there requires nothing,
    nor does one the reader refuses (every Runtime refuses it as well, and check-config notes it).
    **Not seen**: a generation that only a dispatch still in flight pins, which a start compiles
    too (register §1.505, "At deploy"); its hash is in the ledger alone, which the plan does not
    read.
  - *The refusal*: when a file requires a name the target does not name, or a file or the folder
    of fragments cannot be read, the plan has one more edge row, `requires`
    `next_names_required`, failed (party `R*`, source `check_config`, no range), and its document
    the member `requires_missing`, one entry per such file: `game`, `source` (`root` or
    `generation`), `catalog_hash` (a fragment's generation), `path`, `missing` (the names the
    target does not name, in the file's order) and, for a file or a folder that could not be read,
    `unread` (its failure as a warning; `game` absent for the folder, `missing` empty). The plan
    refuses `interface_edge` with that row counted; apply, which plans again, refuses the same
    before any change; a rollback's gate is not reached. `undo` judged as a rollback, `status
    --check-rollback` and a composite's automatic rollback plan the same way and carry on the
    plan's refusal alone, its outcome `install_command_refused` `interface_edge` with `count` (the
    answer of `undo`, the cause of a refused automatic rollback's `rollback_gate_failed`, `refused`
    of `status --check-rollback`), not `requires_missing`: the list is in the answer of the plan a
    person asks for (`rollback plan --to <commit>`). The two answers' active generations are both read when they differ. When
    nothing is missing there is neither row nor member: the plan is the plan it was. The check
    writes nothing and runs nothing beyond the two check-configs above.
  - *The way out* (no flag passes it): place schedules that do not require the name, let the
    Runtime of the live build compose and activate a generation without it (its workbench's next
    check after the placement), and plan again. A person sees that the state no longer holds such
    a generation in the plan itself: its `requires_missing` then lists no `generation` entry, the
    active generation being another than the `catalog_hash` it named (the Runtime's own is the
    `catalog_hash` of its schedule explanation, `ac_schedule`).
- **Ledger verify.** When the target's `ledger` range differs from the live one, apply first
  runs the target's `actingd ledger-maintenance verify --config <root>\actingd.config.json`
  (cold) and refuses `ledger_verify_failed` unless it exits 0 (the acsetup gate of
  [component-interfaces.md](component-interfaces.md), "Checks per operation"). A target from
  0.12.36 on answers these arguments with its bounded check (#422 LN-VERIFY,
  [ledger-maintenance.md](ledger-maintenance.md), "`verify` of a formal root"): what its start's
  ledger open does to authenticate the ledger, with its own decoder, in memory that does not grow
  with the history, changing nothing. It does not read an older record: a damaged one is found
  when it is read, by the background re-check or by `--full`, which the installer never passes.
- **Children and their deadlines** (INST-1b-F fix round 1, review S1 F4). Every program the
  installer runs has a deadline, a key of the `install` section: each check-config
  `install.child.check_config_timeout_ms`, each actingledger read (S0, each page of the rollback
  gate's reader part) `install.child.ledger_read_timeout_ms`, the ledger verification
  `install.child.ledger_verify_timeout_ms`. A child still running at its deadline is left
  running, never killed (the stall rule), and reported: the refusal its failure gives carries
  the child's `pid` and the key as `config_key`, and no cause link. Before the operation opens
  (both check-configs, S0, the gate) the command refuses as that child's failure says
  (`check_config_unanswered`, `ledger_head_unreadable`, the gate's `ledger_readability`) and
  nothing changes; the person runs it again once the child has ended. A ledger verification
  left running ends apply `install_operation_interrupted` with `ledger_verify_failed` as its
  link: nothing has been swapped, and the operation stays for `resume` (which verifies again)
  or `undo`, so the watchdog does not start the Runtime while the verification reads.
- **Running state.** An `actingcommand-actingd.exe` under the root (`runtime_running`) or a held
  owner lock (`owner_lock_held`) refuses unless `--preview`; a running state that cannot be read
  (the process probe, the state root's owner journal) refuses `processes_unreadable`. Images under the root that would be
  replaced while running: the Lab's MCP server `actinglab-mcp.exe` (since 0.12.57, Workflow #434
  LAB-5G6; since LAB-7, 0.12.168, it alone: `actingctl.exe` is deleted), in `tools\` or `runtime\`, is renamed aside and keeps running
  (listed as `running_renamed`); `adb.exe` is never moved and any other image waits
  (`running_image_blocks`, `path`, `pid`). INSTALL-BUSY: but a short-lived helper, the iOS bridge
  `acib.exe` (the Runtime and the Lab start one per command), is renamed aside as
  `actinglab-mcp.exe` is, by the swap's own rename, and runs on to its end on the old file: the plan lists it in
  `running.renamed_helpers` (absent when none runs), never in `running.renamed`, so it asks no MCP
  client to reconnect. It rests on one premise, read from the helper's own source: each of its
  commands ends by its own deadline (`--timeout-ms`, which every caller gives). LAB-DECOUPLE (since
  0.12.190): a running `actinglab.exe` or `actingledger.exe` does not refuse either; each is
  renamed aside the same way and runs on to its own end on the old file, listed in
  `running.renamed_lab` (absent when none runs; the program that plans is in `running.renamed_own`,
  "Running images"). While a Runtime answers, any other actingd under the root refuses
  `running_image_blocks` ("An actingd that is not the Runtime"). A `.part` of
  another operation under `runtime\` or `tools\` refuses `foreign_part` (`path`).
- **State disk** (#503 INST-DISK, since 0.12.132). With `--preview`, the plan of an apply with
  `--stop`, the free space of the state root's volume is held to the configuration's soft line
  after everything above and before a rollback's gate: `state_disk_low` or
  `state_disk_unreadable`, as its apply refuses ("The state disk before a restart"). A plan that
  changes nothing, and a plan without `--preview`, read nothing.
- **Notice block** for the person's notice before the change: what changes, whether MCP servers
  must reconnect, and whether the rollback window will be bounded (a one-way ledger edge).
  `mcp_clients_reconnect` counts only a renamed image that serves MCP (an `mcp-serve` command
  line, or since 0.12.57 the image `actinglab-mcp.exe`, "Running images") whose parent process
  is not an MCP entry running under the root (`actingcommand-mcp-entry.exe`, and since 0.12.57
  `actingcommand-mcp-entry-g2.exe`): an entry switches its own child to the live build ("The MCP
  entry"; #411 P49, v0.12.25).

**Apply.** Steps in order, each journalled:

1. The preconditions above, under the writer lock (2), and the plan recomputed: a different
   `plan_id` refuses `plan_changed`.
2. `install\writer.lock` exclusive, created when missing; contention waits
   `install.lock_wait_ms` (`writer_lock_failed` after it).
3. (INST-2: `--stop`.)
4. **S0**: the ledger head, read with the live build's `actingledger --state-root <state> export
   --performance --after 0 --through 0 --limit 1` (its `snapshot_latest_sequence`), recorded in
   the journal's `s0.head` (`ledger_head_unreadable` refuses). On an SQLite root that is a range
   read: one read transaction that authenticates the keyed head row, the contiguity of the
   stored sequences and the head row, and reads no other row (INST-1b-F fix round 1, review S1
   F2; until then S0 was `actingledger open`, a whole-file check and a read of every record, in
   the window with the Runtime stopped). A segment root is read whole, as that command reads it.
5. `ledger_verify`, when planned.
6. `stage_file` for every `new` or `replace` file: the kept build's file copied to
   `<dst>.new-<ms>.part` and its SHA-256 checked.
7. `swap_file`, `tools\` first, then `runtime\`: a replaced `<dst>` renamed `<dst>.old-<ms>`,
   then the part renamed `<dst>`; a build manifest stays at its path ("Stopped while a file is
   replaced", below). Unchanged files are never touched.
8. `verify_tree`: every manifest file in place.
9. `record_state`: `state.json`'s live build is the target, installed by this operation.
10. (INST-3: `--with-config`; INST-2: `--start`.)
11. `prune` (#503 INST-KEEP, since 0.12.133): once every step above is done and no automatic
    rollback began, journalled when it is reached ("What an update keeps"). An update only; a
    rollback has none.
12. The lock released and `current.json` renamed `current.json.finished-<ms>`.

Result: done (`install_operation_id`, `commit_sha`, `installation_changed: true`) with the
members `operation_id`, `from_commit`, `to_commit`, `replaced`, `added`, `verified` (since
0.12.182, the coordinator's ruling of 12-20: the files `verify_tree` verified, journalled in its
evidence as `files_verified`, or after an automatic rollback those its `reverse_files` verified;
the tree is not hashed again for the count. An operation an earlier build journalled without it
counts the live manifests' entries; a manifest that cannot be read gives 0 with its
`live_build_invalid` as a `note` link),
`running_renamed: [{pid, mcp_serve}]` and `next` (the undo form; `since` 0.12.36 a composite whose
start spawned leaves it out when the edges below would refuse that undo, register §1.242). When
`running_renamed` is not
empty the caveat `mcp_clients_on_previous_build` (`count`) is a `note` link. A live build equal
to the target answers done with `installation_changed: false` and changes nothing. A step that
fails after the first change on disk leaves the journal and `current.json` and ends
`install_operation_interrupted` (fatal, `operation`, `install_operation_id`) with the step's
failure as its link: the root cannot run normally until `resume` or `undo`.

**Rollback** `--to <commit>` is an update to a kept build, with the rollback gate (below) in its
plan and evaluated again under the writer lock immediately before the first change. A failed
gate refuses `rollback_gate_failed` (`rollback_gate_parts`, and `ledger_sequence` when the
target's reader refused a page): forward fix only. Success answers done, as an update does. A
failed interface edge refuses `interface_edge` whatever the ledger holds; `--accept-ledger-one-way`
governs only the upgrade direction, and once the build has started `undo` cannot go around the
edges or the gate ("Undo and resume", below).

Resolve every `emulator_name_mismatch` before rolling back to a build before 0.12.200. That
build does not check the name and can record another emulator as the intended one. For a verified
rename, run `actinglab emu selfcheck <instance> --accept-name "<name>"` on each affected application.

**Undo and resume.**

- `undo` reverses an unfinished operation, or the last finished one when no operation followed
  it; once a Runtime of the undone build has started, inside the operation or after it (below), the
  undo is a rollback and the interface edges, then the whole rollback gate, must pass; with none
  started neither is judged. Every step is reversed as the step table says; every displaced file
  is kept. Result: done (`install_operation_id`). Workflow #515 START-ROLLBACK fix round 2: a
  `swap_file` step that replaced a file whose kept copy is gone while the path still holds the
  operation's version refuses the undo before anything is moved or written: `swap_not_reversed`
  (`files`: the file, the copy, the part, each as it is now), caused by `build_invalid` naming the
  copy; put the copy back, then undo again. Since 0.12.198 (Workflow #513) the undo of a `config_replace`
  with the private binding file whose one file another hand replaced since is refused alike while the two
  would not agree after it on an application the operation put in or took out: `swap_not_reversed`
  (`alias`, `files`), `pair` saying what each file would have, `next` `op resume` of an unfinished
  operation, else the `instance remove` or `instance add` that changes both; an undo that goes on names
  the files it leaves to that hand (`left`).
- `resume` continues an unfinished operation: each step's postcondition is checked on disk, a
  step already true is done, a missing half is finished. Result: done (`install_operation_id`)
  with the operation's own result members, and the operation's own result as its `related`
  link; an operation that ends refused answers its refusal. An operation whose end (or its
  undo's end) is in its journal while `current.json` still names it (a crash or a failed rename
  between the journal's last write and the rename of `current.json`) is not run again: `resume`
  only renames `current.json` `current.json.finished-<ms>` and answers the end it recorded (the
  journal's `result`; done of `install_undo` for an undo) as its `related` link (INST-1b-F fix
  round 1, review S1 F5); of the undo of a `pack_place` operation, with the
  `schedule_changes` its undo record holds and their warnings (Workflow #463 S3-18 fix round 1,
  "The packages the undo of a placement makes enter or leave scheduling"). A failure of that last
  write or rename is
  `install_operation_interrupted`, so the person knows to resume.
- `undo` of a finished update or rollback reads the state root's owner journal: a journal that
  cannot be read or whose last record this installer does not recognise refuses
  `processes_unreadable`, and one a running owner holds locked refuses `owner_lock_held`;
  neither counts as "no owner started" (review S1 F6).
- **An undo once the build has started** (`since` 0.12.36; register §1.242). `undo` of an update or
  rollback, finished or not, is judged as a rollback to the build before it whenever a Runtime of
  the undone build has been started; a composite's own start counts, so stopping that Runtime by
  any means but an install command does not get around the judgment. First the interface edges:
  the rows of "The rollback gate" part 1 that the declared ranges, the packs and the
  configuration's keys decide (`--accept-ledger-one-way` is never given), so an undo across
  `previous_max_in_next` is refused whatever the ledger holds. The two builds' ranges are those
  the operation's journalled plan read from their manifests; a journal without them refuses
  `state_invalid`. Failed edges refuse `interface_edge` (`commit_sha` the build before the
  operation, `count` the failed rows; the result's `edges`, each row as a plan's, with the parties'
  ranges). Then the whole rollback gate (below): a failed part refuses `rollback_gate_failed`
  (`rollback_gate_parts`, `ledger_sequence`). Both refuse before the writer lock with nothing
  changed, and leave a forward fix or, for an unfinished operation, `resume`. A running actingd
  still refuses first (`runtime_running`). An undo already under way goes on unjudged, and so does
  the undo of an automatic rollback that began, since it records itself only once its gate passed.
  - **What counts as started.** A `start` step of the operation, not an automatic rollback's, whose
    evidence shows a process spawned (an attempt ready or ended, a progress sample, an owner a
    resumed start found), including one that exited during startup or was left running at its
    deadline; a `start` step begun with no evidence while the operation is unfinished, which a crash
    before its first progress leaves and the journal cannot tell from no spawn; or, once the
    operation is finished, an owner record that began after the operation did, whether inside it or
    after its end and whoever wrote it: a Runtime, or any pass of `ledger-maintenance`, which takes
    the owner too. The operation's own `ledger_verify` is such a pass. So a finished update or
    rollback between two builds of different `ledger` ranges counts as started, also one onto a
    stopped root that started nothing.
  - **What does not.** A finished update or rollback between two builds of one `ledger` range after
    which neither a Runtime nor a `ledger-maintenance` pass ran on the state root, any operation
    interrupted before its `start`, a `start` refused before any spawn (`guard_failed`,
    `runtime_running`, `owner_lock_held`, a run lock not taken: the operation ended with no evidence on
    the step), and a spawn that failed on every attempt, the last two where the operation had no
    `ledger_verify`. These undo as they did.
  - **An update the previous build cannot follow**, one that raises the `ledger` `max` past what that
    build reads (so 0.12.206 over every build before it, for its ledger revision 22). Three things
    follow from the above:
    - *Interrupted before its `start`*, its files swapped or not: `resume` finishes it and `undo` takes it
      back; neither asks the edges.
    - *Finished without a start*, onto a stopped root: `undo` is refused `interface_edge`, by the ledger's
      `previous_max_in_next`, for its own `ledger_verify` counts. Start the new build, or fix forward.
    - *Once the new build was started*: there is no way back to the previous one, only a fix forward. The
      automatic rollback of a composite whose start or post-start check failed is refused the same way
      ("The composite's failures", next): the new build and the hold stay.
  - **The composite's failures.** A failed post-start check or a new start that exited begins the
    automatic rollback. When its gate refuses it, by the edges or any other part
    (`rollback_gate_failed`, the new build and the hold kept), the undo of that operation is judged
    the same way once its Runtime has stopped: a refused automatic rollback stays a forward fix
    until the gate passes. A rollback that ran (`deploy_rolled_back`) leaves the previous build
    live: the operation has nothing to undo (`actingctl_usage_invalid`). One interrupted past its
    gate is undone unjudged, its files perhaps reversed already.
- An operation id that names no journal, an operation `resume` cannot continue (finished) or one
  `undo` may not reverse (not the last) is `actingctl_usage_invalid` (`argument` `--operation`,
  `argument_problem` `unusable`).

**Stopped while a file is replaced** (Workflow #453, since 0.12.205). Every row finds the root by
`runtime\BUILD-MANIFEST.json` and the state root by `actingd.config.json`. Those two files and
`tools\BUILD-MANIFEST.json` are replaced with a copy of the old one kept first (`.old-<ms>`,
`.prev-<ms>`) and the part then renamed over the path in one rename, so that a stop anywhere in the
swap leaves a file there, the old one or the new one. An undo and an automatic rollback put them back
the same way: a copy of the new one kept first (`.rolledback-<ms2>`), then the kept old one renamed over
the path. Where the configuration or the private binding file is put back otherwise (the automatic return
to a replaced configuration, a change a running Runtime refused, the undo of an external runner's change
it took, the recovery of a change that allows no restart), that copy is the swap's part again
(`<file>.new-<ms>.part`) and not a `.rolledback-`; it too is whole before it has its name, so the command
run again goes on from a stop in its write. A rename the system refuses, another process holding the
file open, changes nothing at the path; the command run again goes on once it is let go. Only a build
before 0.12.205 still leaves no file there: between the two renames of its swap, and between the two by
which its undo or its automatic rollback puts the old one back. From there:

- `undo`, `op resume` and `op status`, and no other row, find the root by the folder their program lies
  in and the unfinished operation of its `current.json`, when that journal's swap names the missing file
  and the kept copy beside it is there (a journal that names another file is `state_invalid`, a
  `related` link); the state root is read from the kept configuration. A file no unfinished operation
  accounts for is not guessed: the answer is `install_root_unresolved` or
  `install_state_root_unresolved` as before, with `operation_unfinished` naming an unfinished operation
  as a `related` link.
- `undo` and `op resume` first rename the kept copy back when the stop left the file away: its swap is
  recorded started, or an undo or an automatic rollback began. They do so under the writer lock and,
  where the command itself goes on by it, the stopped rule: not for a change made while the Runtime runs,
  nor in the undo of a configuration replaced with a restart, whose new Runtime may run. Then they go on
  as from any other stop. A file of a done swap that another hand took is not put back; give it back.
- Nothing goes on by itself: the watchdog stands aside (row 7a″) until a person, or an agent, runs one.
  Run it with a kept build's program (`install\builds\<commit>\tools\actinglab.exe`) when the live
  one is itself between its two renames.
- A rollback to a build before 0.12.205 that stops once a manifest's copy is kept and its part is not in
  yet: that build's Lab, the live one by then, cannot resume it (it takes the copy for a swap half done,
  moves nothing and answers `build_invalid` every time). Run `op resume` with the kept newer build's
  program, or `undo`.

**Status** (done) answers, since 0.12.205 and only while an operation is unfinished, where it stands and
what goes on from there. `stopped_at`: `running` (`true` while a command holds the writer lock; `false`
when it is free and this kind of operation holds it while it runs; `null` when the lock does not say,
with a `note` that says whether a command still runs cannot be told: a stop, a release of a hold, a
staging, an adopt, a host placed, and the undo of a configuration replaced with a restart, of a placement
made while the Runtime ran or of any other operation that takes no lock); `undo` (one began); `ended`
(its end is journalled, only `current.json` is left to retire); `step` `{n, kind, target, state}`, the
first step not done, or the next one the undo reverses, `null` when there is none; `steps`, how many
there are; `missing`, those of the files above it replaces that are not there now. `next`: `resume` (`op
resume <id>`) and `undo` (`undo <id>`), each only where it goes on, and only while `running` is `false`:
absent while a command runs, while that cannot be told, and when neither goes on. `undo` of an update or
a rollback is left out while an actingd runs under the root or the processes cannot be read, since it
would be refused `runtime_running` or `processes_unreadable`. Status
always answers the layout, the live and kept builds, the pack
register, the committed configuration SHA-256 and whether a candidate exists, the unfinished
operation, the last finished operations, the leftovers count, and the rollback window's cheap
parts (`rollback_window`, one row `{commit, ledger_edge_passes}` per kept build but the live one;
whether an owner started since the live build's operation). The cheap parts read manifests only:
since 0.12.182 (the coordinator's ruling of 12-20) the live side is read from the live manifests,
no file verified or hashed, so a live tree whose files differ from its manifests gives its rows as
its manifests say (`null` before). A row tells **the ledger's edge
only** (the live build's `ledger` `max` within the kept build's range, as the plan's
`previous_max_in_next`), not the other edges: a plan toward a kept build whose row is `true` can
still be refused by another edge. So since 0.12.75 (#480 PG-2e, register §1.485) a kept build
whose tools end below `runtime-client` 12 (0.12.72, 0.12.71) passes the ledger's edge, its row is
`true`, and its rollback plan is refused by `installer_meets_next`. `--operation <id>` answers
that journal. `--check-rollback` evaluates the
whole gate toward the previous build.

**Leftovers** (done, `count`) lists every kept file and folder with its
operation id and size. It deletes nothing; after an update it lists what that update's `prune`
left ("What an update keeps"), a folder it set aside and could not remove included. The operation
is the one whose journal records the
item (an undo's `kept`, an abandoned part), the one a `current.json.finished-<ms>` names, or
`op-<ms>` of the name's `<ms>` when the root keeps that journal. An item no journalled operation
of the root made has `operation_id: null`: a deploy kit's `<file>.old-<stamp>` or
`<file>.rolledback-<stamp>`, whatever its stamp. Such files are tolerated everywhere: `adopt`
ignores them (they are not listed), and a plan lists them under `extra` and leaves them in place;
only a `.part` refuses (`foreign_part`).

### `actingd check-config --install-root <root>` (INST-1)

check-config judges the install root from its own executable; from
`install\builds\<c>\runtime\` that is the kept build's folder. `--install-root <root>` judges it
as `<root>`, exactly as a daemon running from `<root>\runtime` would
([actingd-check-config.md](actingd-check-config.md), "Invocation"). The option comes with
`actingd-config` revision 17 (Runtime v0.12.18); a build before it refuses it
(`check_config_usage_invalid`), so the installer runs such a target without it (the plan's
check-config above).

## Formal stop, start and the hold (INST-2)

```text
actinglab down [--reason <reason>]         # install stop --hold <reason> (the module's lab-<operation>-<ms> unless named)
actinglab up                               # install start
actinglab release-hold <reason>            # install release-hold --reason <reason>
actinglab guards --for stop|start          # install guards --for stop|start
actinglab deploy <commit> [--dir <dir>] [--detach]   # install update apply --stop --hold lab-deploy-<ms> --start
```

Workflow #421 INST-2 (Runtime v0.12.19; #421 deploy design §4, §8 S2; fix round 1 after review
S2). Alice's decisions: 74 A (an automatic rollback only between the new start and the resume),
75 as changed on 10-27 (no allowed or blocked deploy time span: the installer holds and records
every deferred action, switches, and hands the recorded work back; `schedule_near` only lists,
`install.guard.blocked_windows` is retired). Every command here is one journalled operation
(`kind` `stop`, `start`, `release_hold`; the composite is the update's or rollback's own), every
step resumable with `install resume`; nothing is killed, and nothing is deleted but by the step
`prune` that ends an update that succeeded (#503 INST-KEEP, "What an update keeps"). Each operation
journals the
configuration file's SHA-256 when it began (`inputs.config_sha256`), which the check `config`
judges against.

- **The hold** (`stop`, and the composite's first steps). Read from the running Runtime before
  anything changes: S0 (the owner epoch; every pause `{global, instances: [{alias, reason,
  revision, expires_at_unix_ms?}]}`, since 0.12.190 with the deadline of an instance pause that has
  one; every run-time instruction `[{config_key, value_json}]` from the program fact
  `host.config_overrides`) is journalled in `s0`, and the hold's **deferred record** in the pause
  step's evidence (`deferred`): per instance it takes, its queued lease requests, whether a run is
  in flight (its lease), and by the Runtime's latest plan (`ScheduleExplanation` with candidates)
  its selected decision, its due tasks and its earliest wake. The owed idle wakes have no read in
  the builds this records from and are recorded as not read (`owed_idle_wakes_read`
  `not_available`). The hold takes every instance S0 shows unpaused (and one already paused with
  `--hold`, a hold a failed step kept): all are paused at once with reason `--hold` (one pause
  per instance, side by side, so no instance keeps dispatching while another drains), each run
  in flight left to reach its end (the Runtime's own drain of a tool's hold, `quiet_or_lift`:
  HOLD-WAIT, [scheduling-pause.md](scheduling-pause.md), "Two modes": no run is asked to stop or
  cut, nothing is killed; `install.stop.drain_timeout_ms`, `1_000..=3_600_000`, is how long the
  hold waits at most, the Runtime's `30_000` ms grace after it); how each drain ended is journalled
  (`drained: [{alias, finished, cancelled}]`, `cancelled` always 0 from a Runtime with
  HOLD-WAIT). A run still in flight at the end of that time fails the instance's pause
  (`scheduling_pause_drain_incomplete`, `count` the runs; the Runtime lifts that pause and the run
  goes on): the step ends `runtime_stop_failed` (`alias`) caused by it, the hold not taken, as for
  any pause that cannot be taken below; nothing has changed, and the operation can run again once
  the run has ended, or after a person paused the instance. A pause the Runtime refuses while the
  instance has a queued request or a lease (an operator's `ac_run_pack` waiting) is tried again
  once after the status shows no queued request (a run in flight is left to the pause's own
  drain: re-review S2 N2), read every 500 ms within `install.stop.busy_wait_ms`;
  otherwise `runtime_stop_failed` with `alias` and `count` the requests still queued (the
  request ids are not readable from the status). `status` must then show the hold on every
  instance it took and, on every other instance, the pause S0 had or none (its owner may lift it
  meanwhile); `runtime_stop_failed` with `count` and `aliases` otherwise. A hold refused here,
  before anything changed, journals the drains that ran (re-review S2 N3), resumes the instances
  it paused (`hold.kept: false`) and still ends refused. HOLD-WAIT fix round 1: the pause step has
  one span of time, `install.stop.drain_timeout_ms` from its start, which every refused pause
  shares. The first pauses ask for the whole drain; the wait for a refused pause's queue is cut at
  the end of that span, and the pause sent again asks only for the drain left of it, never a
  whole drain again; with less than `1_000` ms left (the least drain the Runtime takes) it is not
  sent again and the step ends refused with that instance's first refusal. Which way the step goes
  is read from the time alone, never from the refusal's code: a pause whose drain ran to its end
  (and, since the first pauses answer together, every pause refused with it) has used the time
  and is not sent again; one refused at once still has time and is. So the step waits at most the
  drain and the Runtime's grace, whatever the number of instances, as the key says. Tools pauses only with `--hold` and resumes only that reason; another party's pause is
  kept and allowed only when named by `--known-pause` with exactly its reason; a global pause and
  an unnamed pause refuse (`guard_failed`, which no acknowledgment passes). A Runtime that does
  not answer refuses `runtime_not_running`.
- **The close**: `request-shutdown` and its wait (the owner record closed and the process
  gone) within `install.stop.shutdown_wait_ms`; nothing is killed (a wait that passes refuses
  `runtime_stop_failed`). Workflow #503 SD-1 (0.12.83, `contracts/v012-register.md` §1.525): a
  refused `request-shutdown` whose outcome says when to ask again (`retry_after_ms`, which the
  Runtime's `runtime_shutdown_settling` carries: lifecycle work still in flight, its settling
  window open; [runtime-interface.md](runtime-interface.md), "A shutdown request that finds work
  in flight") is asked again after that long, as long as the next ask comes before
  `install.stop.shutdown_wait_ms` from the first has passed; the wait for the stop after an
  accepted ask has its whole `install.stop.shutdown_wait_ms` from that ask (fix round 1), so a
  shutdown accepted on a later ask, however late, is an ordinary close. Any other refusal,
  and a settling answer whose retry would pass that time, fails the step at once
  (`runtime_stop_failed` caused by the last answer, every earlier answer a `related` link of the
  operation's result). The close step's evidence lists every ask and its answer (`asks`: each
  refused one `{accepted: false, refusal, retry_after_ms}`, then `{accepted: true}`). Just
  before `request-shutdown` S0's run-time instructions and the
  other parties' pauses (since 0.12.190 each with its deadline, when it has one) are read again and
  journalled (what another session set or lifted
  during the drains is what the start restores), and (Workflow #454, 0.12.59) whether that
  Runtime is in its root's first epoch, from its program fact `config.start`, read with the
  configuration facts (the close step's evidence `first_epoch`, "The post-start checks
  (INST-2)"). The closed start's terminal outcome is read
  from the start logs, each dated by the file's own modification time as the watchdog's F
  (WD-MT, since 0.12.28; `contracts/runtime-watchdog.md`, Observation 4): one that is not a stop
  (its category neither `info` nor `success`, as the
  watchdog judges it), or none found, is the caveat `stop_terminal_unconfirmed` (the Runtime is
  gone all the same). S0's ledger head is then read with the live build's reader
  (`ledger_head_unreadable` otherwise) and the running state checked again (`runtime_running`,
  `owner_lock_held`; the closed Runtime known by its process id, the close's evidence `pid`, and any
  other actingd waited for: "An actingd that is not the Runtime"). The upgrade state
  (`install-control` 2) is not used: no build ships it.
  `stop` answers done (`installation_changed: false`) with `s0`, `held` and `next` (the
  `install start` form: the Runtime is down, so `release-hold`, which needs a running Runtime,
  is no next step; the hold is released from the start's result), and the caveat
  `idle_wakes_rederived` (`count` the held instances whose idle action is neither `none` nor,
  Workflow #526 A1, `return_home`, which closes nothing: their owed idle wakes were not read and
  the Runtime derives them again). HOLD-WAIT retired the caveat
  `runs_not_continued` with its source: no drain of the hold stops a run. A failed step keeps the hold's
  pauses and ends the operation refused; while the Runtime still runs its `next` names
  `release-hold`, and once the Runtime is down or may be going down (a close whose wait passed
  after `request-shutdown`: re-review S2 N1) it names only `install start`, the hold again
  released from the start's result (`install start` refuses a Runtime still running). These two
  `next` rules are Workflow #429 R-15b's (design v4.1 §3.6, review v2-4) and hold for every
  answer of the family: a Runtime that is down, or may be going down, gets `start` and never
  `release-hold`. This build still names `release-hold` beside `install start` there
  (`hold_kept`).
- **Start**: no live owner, no actingd under the root (an update's or a rollback's own start goes on
  beside one that is no Runtime: "An actingd that is not the Runtime"), the configuration passes the
  check-config of `runtime\` (`config_refused_by_target`); guard `adb`; `writer.lock` and
  `<root>\watchdog\run.lock` held; before every attempt the `memory` guard, read again every
  500 ms until it passes within `install.start.memory_wait_ms` (attempt 1 then refuses
  `guard_failed` before any spawn; `install start --ack-guard memory` passes it, a stop's or
  composite's `--ack-guard memory` does not); the watchdog's manual start with the log
  `<root>\watchdog\actingd-<ms>.log`; readiness every 500 ms until
  `install.start.ready_timeout_ms`; every `install.start.sample_interval_ms` a progress sample
  `{at_unix_ms, log_bytes, read_bytes, stalled}` journalled in the start step's evidence, and
  the stall rule's detection, the caveat `start_stalled` (`path` the log) when the log did not
  grow for `install.start.stall_after_ms` or the starting Runtime read more than
  `install.start.stall_read_bytes`: it reports and never kills (§7: ending a process is the
  person's decision). An exit with an error terminal outcome starts the next attempt up to
  `install.start.attempts`, a fatal one does not; a start not ready at its deadline is
  `start_timeout`, left running and never started again beside it. Then the post-start checks
  (below) against the S0 and the hold of the newest operation that stopped the Runtime, unless a
  start log newer than that operation's end shows a Runtime started since (a watchdog restart,
  a reboot): then without an S0; a mismatch is the caveat `post_check_mismatch` (`count`).
  Result: done (`pid`, `owner_epoch`,
  `log`) with `start` (the evidence) and `post_check`, or the refusal `runtime_start_failed`
  (`path` the log) with the start path's own code as its link (`exited_during_startup`;
  `start_timeout`, the process left running).
- **release-hold** resumes only the instances paused with exactly `--reason`, each by the pause
  it shows (`ResumeScheduling` with the owner epoch and revision it saw; another party's pause is
  never touched), and hands the deferred work back: from the hold's deferred record (this
  operation's, else the newest operation whose hold has that reason) it records per instance
  whether it was resumed, each due task and selected decision with `re_evaluated` (the Runtime's
  latest plan was evaluated since the release) or `pending_evaluation`, and its queued requests
  (the caveat `idle_wakes_rederived` with `count`; HOLD-WAIT removed each row's
  `runs_stopped_at_checkpoint` and `runs` and the caveat `runs_not_continued`, which no drain of
  the hold has a source for any more). The Runtime itself
  evaluates the deferred dispatches again from its next cycle; the installer sends nothing the
  record names, so no operation already sent is replayed. Result: done (`count` the instances
  resumed) with `release`. Since 0.12.197 its `release` lists in `selfchecks_failed` each instance
  resumed whose reconnect failed (`alias`, `cause` the code), done all the same but after a change of
  backends ("Replacing the configuration without a restart").
  `install.hold_after_start` (default `true`) keeps a composite `update
  apply --stop --start` held until the person releases it. INSTALL-BUSY: every release of a hold
  (`release-hold`, a composite's release, the hand-back after a refusal) asks every instance it
  is to resume, one at a time, a resume that lifts nothing never stopping the others, and waits
  for nothing more (no wait for an idle device: a resume the Runtime refuses is not asked again).
  One that could not hand each back ends refused, the hold kept, its `release` naming the
  instances resumed (`resumed`) and those still paused with the reason (`unreleased`); one code
  for one cause: a resume no Runtime answered (no receipt came back) is `runtime_not_running`
  (`alias`, the client's failure the cause), as is a status read that finds no Runtime or fails;
  one an answering Runtime refused `lease_queue_expired` (a run held the device and the
  reconnect's turn did not come within the Runtime's own wait) is `instances_not_idle`
  (`hold_reason`, and `aliases` and `count` every such instance, the last refusal the cause); any
  other refusal of an answering Runtime is `hold_release_refused` (`alias`, the Runtime's refusal
  the cause). The first of these in that order is the refusal and every other one a `related`
  link of it.
- **guards** reports the guards a `stop` (`foreign_pauses` and `schedule_near` from the running
  Runtime, `not_evaluated` without one; `adb`) or a `start` (`memory`, `adb`) would evaluate now
  and changes nothing (done, `count` the guards that would refuse, with `guards`; the
  informational `schedule_near` is never counted). A hot placement's guards come with INST-4.
- **The composite update** `update apply … --stop --hold <reason> [--start]`. Its plan is made
  with `update plan … --preview` while the Runtime runs (the plan document does not hold the
  running state, so the ids agree); apply recomputes it as a preview, refuses a running image that
  would change and may not be renamed (`running_image_blocks`; INSTALL-BUSY: a running helper
  `acib.exe`, whoever started it, is renamed aside and never refused, nor, since 0.12.190, is a
  running `actinglab.exe` or `actingledger.exe`), takes `writer.lock` before the
  hold and keeps it to the end, evaluates the guards (`foreign_pauses`, `schedule_near` (listed
  only), `adb`, and with `--start` `memory`, where the working set of the running Runtime, which
  the stop releases, counts as available), and journals one operation: `pause`, `close`, the
  update's own steps (S0's head read at the close), then with `--start` the steps `start`,
  `post_check` and, unless `install.hold_after_start` keeps the hold, `release_hold`. Result:
  the update's done (with `start`, `post_check` and `hold`), its caveats as `note` links
  (`idle_wakes_rederived` whether or not the hold was released). A
  composite refused before its first file step resumes what its hold paused, as `stop` does; one
  refused after the close names `install start` in `next`, but one refused there for an actingd that
  is not the Runtime starts the Runtime again itself ("An actingd that is not the Runtime").
- **The automatic rollback** (decision 74 A; only a composite update with `--start`, only between
  the new start and the resume). A fail-class post-start check that fails, or a new start that
  ends without readiness (an exit; not `start_timeout`, the stall rule's), journals the rollback's
  steps before anything acts (fix round 1, review S2 H2: a crash from then on resumes the
  rollback, never judges the new build again): the planned steps not begun are marked
  `{"skipped": "rollback"}` and after them come `close` (`rollback: true`: first, before anything
  is closed (Runtime v0.12.25, Workflow #421 6441776975), the rollback gate (below) toward the
  build the update replaced, with this operation's S0, judged as a preview while the new Runtime
  may still run: that Runtime and its owner lock, which the close ends, do not refuse it, a
  running image that would change and may not be renamed does (`running_image_blocks` as its
  cause). A gate that fails ends the command with its refusal `rollback_gate_failed`
  (`rollback_gate_parts`, `ledger_sequence`; the result's `gate` and `failed_checks`) and closes
  nothing: the new build, its Runtime (still running, held) and the hold stay, `next` names
  `release-hold` (and `install start` only when no Runtime runs under the root, as after a new
  start that exited); the person decides, a forward fix only. A gate that passes journals
  `rollback {started_at_unix_ms, to, failed, reversed_at_unix_ms}` and its pass in the evidence of
  `reverse_files`, and a close resumed past it does not judge it again. Then the new Runtime is
  closed when it runs, `request-shutdown`; one that does not stop within
  `install.stop.shutdown_wait_ms` ends the command `post_check_failed`, nothing killed; S0 stays
  the operation's own), `reverse_files` (`{to, failed}`: the gate's pass journalled by the close;
  one that finds none judges the gate now, as above but after the close; then, also in a rollback
  resumed past its gate, no owner lock held and no actingd running under
  the root, as `undo` checks (re-review S2 N4; otherwise `install_operation_interrupted` with
  `runtime_running` or `owner_lock_held`, the operation left unfinished for `install resume`; since
  0.12.190 waited for first, and a running Lab program's child does not stop it: "An actingd that is
  not the Runtime"),
  then every file step of the operation is reversed as `undo` reverses it, every displaced file
  kept, the previous build verified in place and `state.json` rewritten), `start` and `post_check` of
  the previous build, and `release_hold` when its checks passed (otherwise the hold stays and the
  caveat `post_check_mismatch` says so). The
  command ends refused `deploy_rolled_back` (`commit_sha` the previous build, `count` the failed
  checks; the result's `failed_checks`, `post_check` and `rollback`): loud, never a success,
  also when scheduling resumed. After the resume nothing rolls back by itself; `install rollback
  plan|apply` (gated) remains. A composite rollback, or a stop or start of their own, never rolls
  back: a failed fail-class check ends it `post_check_failed` (the hold stays).
- **The return to the replaced configuration** (Workflow #515 START-ROLLBACK; the coordinator's
  work order of 12-16, not the owner's words). A `config_replace` operation with a hold (the rescue
  module's `config replace`, `config restore`, and `instance add` and `instance device` on their
  restart path) whose new start ends without readiness (not `start_timeout`, whose process the
  stall rule leaves running) returns by itself, once, to the file it replaced. The build is the
  same, so no rollback gate is judged. Before anything acts it journals `rollback` (`to` the
  replaced file's `sha256:<hex>`, `failed` `["ready"]`), marks the new file's checks `{"skipped":
  "rollback"}` and plans, each `rollback: true`: `close` (no Runtime answering: `already_stopped`;
  fix round 2: a Runtime that does not stop, or after the close the owner lock held, an actingd
  under the root or processes that cannot be read, leave the operation unfinished as the reversal's
  check does, never ended on the new files);
  `reverse_files` (no owner lock held and no actingd under the root, else the operation stays
  unfinished; then each swap put back as it was, **in the reverse of the order it was swapped in,
  the last one first**, as `undo` and a failed second swap put them back (fix round 1, the
  coordinator's ruling of 12-16): a handset added or made one, the binding file's, then the
  configuration's; a binding taken away (`instance device` back to an emulator), the
  configuration's, then the binding file's. The forward order ("A handset") leaves, stopped between
  its two swaps, a handset the file does not bind, never a row of an alias the configuration has no
  handset of; put back in reverse, a return stopped between the two leaves that same state. Each by
  a copy of the new file kept as its part and the replaced file renamed over it in one replacing
  rename, both checked, each step recorded undone once its file is back; then the parts set aside
  `.abandoned-<ms2>` and `reversed_at_unix_ms` recorded); `start` and `post_check` on the replaced
  file (`config` judged against `inputs.replaced_sha256`, never the new file's; `no_seeding` reads
  the first epoch of the close that stopped S0's Runtime); and `release_hold` when those checks
  passed. Whether the operation returned is read from `reversed_at_unix_ms` (its swaps put back),
  never from the `rollback` record alone, which is written before the return's steps (fix round 2:
  a crash between those writes leaves a record with nothing returned, and `op resume` starts the
  new files again; one that comes ready ends as the operation's own start would). Its answers, never
  a success: every step ran: refused `config_rolled_back`
  (`install_operation_id`; fix round 1: one code for this one end, as `deploy_rolled_back` is the
  update's), caused by the new start's `runtime_start_failed` (`path` the new start's log, the start
  path's own code its cause), with `start` (here the new file's start's evidence) and `rollback` `{to,
  candidate: {config_sha256, failure, terminal, log}, config_restored, runtime_running, start,
  post_check, released}` (`terminal` the code the new start's log ended with, `runtime_running`
  whether a Runtime answers now, `false` too when its status cannot be read), the hold handed back,
  or kept with `next` `release_hold` and the
  caveat `post_check_mismatch` when the return's checks failed. The return's own
  start ends too: `runtime_start_failed` of that start, the replaced files in place, no Runtime, the
  hold kept (`next` `start` and `release_hold`), `start` here the return's start's evidence,
  `rollback` `config_restored: true`, `runtime_running: false`. The return's release refused (the
  fourth end): the release's own refusal at the top (as the module's `release-hold` refuses, e.g.
  `hold_release_refused`), not `config_rolled_back`, with what that release kept and `rollback`
  (`config_restored: true`, `released: false`). A swap that cannot be put back, or (fix round 2) a
  close of the return refused: `install_operation_interrupted` caused by `swap_not_reversed`
  (`files`) or by the close's refusal, nothing more put back or started, the hold kept, the
  operation unfinished; the rescue module adds `rollback` (`config_restored: false`, `stopped_at {n,
  kind}`), `hold` `kept: true` and `next` `resume` alone (`op resume <op>`: once the cause is gone,
  the close, the rest put back, the start, its checks and the release); and an `op resume` that
  stops again answers the same members. Fix round 2: never `undo` there: with a kept copy gone it
  would leave the path without a file, with an actingd running it would move files under it. Clear
  the cause first (put the kept copy back, let the actingd end), then `op resume`. Since 0.12.196 a
  replaced file another hand put back already (`.prev-<ms>` copied over the live file, as a person
  does whose Runtime does not come up) is the put-back, its swap recorded `by_hand`: the return, the
  command's own or `op resume`'s, goes on to the start on that file, and ends as above (before,
  `swap_not_reversed` at every `op resume`, no Runtime running). A failed
  post-start check after a start that came ready returns nothing by itself (`post_check_failed`,
  the hold kept), as before. The `install_refusal` word `config_rolled_back` is new; no key or
  location is.
- `--detach` first refuses an unfinished operation and a configuration or install section that
  cannot be read, then runs the same command again without it through the watchdog's
  manual-run method (WMI `Win32_Process.Create`, hidden, no handle of the caller, so it outlives
  the session that started it), its output appended to `install\detached-<ms>.log`, and answers
  at once (done, `installation_changed: false`, `pid`, `log`; `next` names `install status`).
  A stale `--plan` or a refusing guard still shows only in that log.
- **MCP servers on old images.** `install status` lists `mcp_servers_on_old_images: [{pid,
  path, mcp_serve}]`, the running processes under the root that serve MCP (an `mcp-serve`
  command line, or since 0.12.57 the image `actinglab-mcp.exe`, "Running images") whose image an
  update renamed aside (`<file>.old-<ms>`); their clients reconnect, except an MCP entry's child,
  which its entry switches. Since 0.12.190 `lab_on_old_images`, rows of the same form, lists the
  running `actinglab.exe` and `actingledger.exe` images an update renamed aside: a resident
  `actinglab serve --stdio` there answers from the build before until it is started again.

### The post-start checks (INST-2)

Each `{id, result: pass | fail | not_evaluated, fail_class, values}`, judged against S0, the
configuration and `state.json`, never against per-release expectations. The started build's
own report of its start, the read `StartReport` ([runtime-interface.md](runtime-interface.md)), is
used when the build knows it; a build before it (a rollback target before v0.12.19) is checked
from its status, its configuration facts and its start log's `OUTCOME actingd:` lines, and what
they cannot show is `not_evaluated`. A `StartReport` read that fails otherwise (its client did
not report `runtime_operation_unsupported`) fails the fail-class checks it feeds (`no_seeding`,
`bindings`, `packs`, `instructions`, `no_dispatch`), never a vacuous pass. Only a failed
fail-class check acts (the automatic rollback, or `post_check_failed`); `not_evaluated` never
does. Since 0.12.205 the row `ready` also shows `timings`, how long each stage of the start and
each instance's self-check took, as the report of a build of `runtime-client` 55 says it; nothing
is judged by it.

The `post_check` step's evidence is `{commit, checks, failed}`: every row, and the ids of the
fail-class checks that failed. A step whose checks pass, and one that begins an automatic rollback
(with the member `rollback`), is `done` with it as before. Workflow #454 (0.12.59): a step whose
failed check ends the command `post_check_failed` (a composite rollback, the rescue module's
`config replace`, `config restore` and `instance add`) is closed `done` with the same evidence in
the write that records the operation's result, so the record says which row failed and what it
read; before, it stayed `started` with no evidence, the rows only in the answer's `post_check` and
`failed_checks`. A crash before that write leaves the step `started`, and `install resume` runs the
checks again. So a `post_check` step in state `done` says only that the checks ran to their end;
whether they passed is its `failed` member (empty: every fail-class check passed). That is true of
every `done` step, also where a failed check does not end the command `post_check_failed`: the
checks of `install start` (a failed one is the caveat `post_check_mismatch`) and those of an
automatic rollback's own start (the command still ends `deploy_rolled_back`, its hold kept) close
their step `done` with a `failed` that is not empty, and a step that begins an automatic rollback
is `done` with its `failed` and `rollback`.

Workflow #454 (0.12.59; register §1.348; fix 1): the close also records whether the Runtime it
stops is in its root's first epoch, in its step's evidence; S0 keeps its four members. Just before
`request-shutdown`, S0's second read of the pauses and instructions reads that Runtime's status
and its configuration facts, and with them its program fact `config.start` (one row `{owner_epoch,
first_start, tagged_state}`, [runtime-fact-store.md](runtime-fact-store.md), "Producers"; no other
read and no other connection). The close's evidence then carries:

- `first_epoch`: `true` when the fact is of S0's owner epoch and says `first_start: true` with
  `tagged_state` `seed` (that start found no earlier start record, so it wrote no seeding marker,
  [ledger-observer.md](ledger-observer.md) §11.5) and no other journal of the root records an S0
  of another owner epoch; `false` otherwise.
- `first_epoch_unread`, only when the close could not read the fact: the code of the status or
  fact read that failed (a read that timed out included), `runtime_not_running` when no Runtime
  answered the status read, or `fact_absent` when the Runtime records no `config.start` (every
  build before 0.12.59).
- `first_epoch_guard`, only when the fact said the first epoch but the root's own journals say
  otherwise (the second guard): `{operation_id, owner_epoch}` of the first operation whose S0 names
  another owner epoch, `{operation_id, journal_unread}` of a journal that could not be read, or
  `{journals_unlisted}` when the journals could not be listed (as in `first_epoch_unread`, the
  member names what could not be read and holds the failed read's code); `first_epoch` is then
  `false`. The guard sees only the Runtimes an operation of this installer stopped.

With `first_epoch` the root's next start seeds by design, and `no_seeding` passes it; in every
other case (a later start, a fact of another epoch, which an older build leaves in place, no fact,
a read that failed) `no_seeding` requires `load` as before. The checks of the operation's own start
read it from the newest close step before them that is not an automatic rollback's; `install
start` reads it from the close of the operation that stopped the Runtime (`last_stop`, carried in
its journal's `inputs` as `"first_epoch": true`), and only when that operation began no start of
its own after its close. Since 0.12.205 the undo of that operation keeps the close's evidence whole,
`kept` beside it, as it keeps a pause's (before, it was replaced, and the start after the undo of an
update stopped in the middle failed `no_seeding` on a root started once). An automatic rollback's
checks judge without it (their start follows the new build's Runtime, not S0's). Two cases judge a
true first epoch not first, the safe side: (a) a close that finds no Runtime answering its status read, as when a close is resumed after the
Runtime it stopped is gone, records `first_epoch` `false` with `first_epoch_unread`
`runtime_not_running` and takes no fact; (b) an operation with a `start` step in any state other
than `planned` counts as having started the Runtime itself (that start may have written the
seeding marker), also when its start never reached a Runtime, and carries no `first_epoch` to
`install start`. In both the root's next start seeds and fails `no_seeding` as before Workflow
#454, with what a failed check does in that command; that start found the first epoch's start
record, so it wrote the seeding marker, and a start after it loads: the person runs the command
once more, or, where the Runtime is down, starts it with `install start` (the rescue module's
`up`).

| id | Judged | Fail-class |
|---|---|---|
| `ready` | the start reached readiness (`ready_ms`), and the owner it made ready still answers (a Runtime gone or restarted at check time fails) | yes |
| `open` | the open's phases sum within its deadline and no `ledger_open_slow` (report, else the start log) | no |
| `no_seeding` | a root that ran before (an S0) loaded its tagged state, not seeded again (`{tagged_state}`); with the close's `first_epoch` (Workflow #454) `seed` passes as `load` does (`{tagged_state, first_epoch: true}`); without an S0 it passes (`{tagged_state, earlier_runtime: false}`) | yes |
| `bindings` | every instance alias of the configuration the start was given bound: the root's file as the checks read it (Workflow #454, 0.12.59: after the swap of `config replace`, `config restore` and `instance add`, the new file; before, the file as the command read it before the swap) | yes |
| `emulators` | (since 0.12.200) of the start of a file the operation put in place: no instance the start left without an emulator but one the closed start had left so too and whose entry the operation left as it was in the members that find the emulator; of every other start nothing, the row names them ("An instance the start left without an emulator" below) | yes |
| `packs` | every game of the pack register registered, with its pack count | yes |
| `pauses` | S0's pauses, plus the hold on every instance it took, (Workflow #515 CATALOG-PREFLIGHT) except those of an instance the configuration the start was given no longer has and the started Runtime does not run; (Workflow #453 S3, since 0.12.60) an instance pause `instance.added` on an instance that S0 and the hold leave unpaused and whose entry of the configuration the start was given declares `start_paused: true` is the Runtime's own hold at a first start ([scheduling-pause.md](scheduling-pause.md), "Pauses held at a first start") and is expected, those instances named in the row's `start_paused` (absent when none; any other extra pause still fails the row); (since 0.12.190) without a takeover's hold that is gone, named in the row's `takeovers_gone`, and with a new takeover's where nothing else was expected, named in its `takeovers_new` ("A takeover that ends or begins during the operation" below); (since 0.12.197) without the Runtime's own pause `takeover.running_out` that is gone, named in its `run_outs_gone`, and with that pause in the place of a takeover's hold handed back, named in its `takeovers_handed_over` (the same place) | yes |
| `instructions` | S0's run-time instructions in effect as S0 recorded them, and none the start did not restore (the report's `instructions_dropped`: dropped or superseded). An instruction kept over a default that changed (`instructions_base_changed`, `config_override_base_changed`) is restored: it is named in the row's `base_changed` and never fails it (#421 S2-IF) | yes |
| `no_dispatch` | no dispatch admitted on a held instance since the start (report; else no lease on one) | yes |
| `new_keys` | each key the update adds `default`, or `explicit` where the file names it (`config.parameters.*` sources) | yes |
| `config` | the configuration file's SHA-256 is the one the operation began with (`inputs.config_sha256`: a change during the operation fails, an edit after the adopt does not); a `state.json` hash that differs is reported (`committed_differs`), never failed | yes |
| `indexes` | the open noted no incomplete derived index | no |
| `one_way` | the one-way watch (S6, a later slice): `not_evaluated` | no |

**A takeover that ends or begins during the operation** (since 0.12.190). A takeover's hold ends by
itself at its deadline or when its agent hands it back ([lab-two-entries.md](lab-two-entries.md)
§9.3), and an agent can take an application over as soon as the started Runtime answers, so either
can fall between the close's last read of the pauses and these checks; neither is a failure of the
start, whichever command runs the checks. S0 records with each instance pause its deadline when it
has one (`expires_at_unix_ms` beside `alias`, `reason` and `revision`). A pause is a takeover's when
its reason is a takeover id and its deadline exactly that id's.

- **Gone.** When a registered instance no longer shows such a pause S0 holds, and shows no other in
  its place but another takeover's, the row `pauses` does not fail for it, nothing is rolled back
  for it, and the row, in the answer's `post_check` and the step's evidence, names it:
  `takeovers_gone: [{alias, reason, expires_at_unix_ms, expired}]`, `expired` whether that deadline
  had come when the row was judged (`false`: it ended before its deadline, as a hand-back ends it);
  absent when none. Those with `expired` `false` are named at the top of the answer of `deploy` and
  `rollback` too, beside its `steps`: `takeovers_gone_early`, absent when none.
- **New.** A takeover's pause more than expected does not fail the row either, and the row names it:
  `takeovers_new: [{alias, reason, expires_at_unix_ms}]`, absent when none. Only where nothing else
  was expected: neither S0 nor the operation's hold expects a pause of that instance, or the one
  expected is a takeover's pause of S0's that is gone. A takeover's pause in the place of a person's,
  a recording's or the operation's own is that pause missing.

**A battle that runs out** (since 0.12.197). The Runtime's own pause `takeover.running_out`
([scheduling-pause.md](scheduling-pause.md), "A battle that runs out") ends by itself: once the
battle is seen over, at its deadline, or, that deadline come while no Runtime ran, by not being
restored. When a registered instance no longer shows such a pause S0 holds with its deadline, the
row `pauses` does not expect it and nothing is rolled back for it; the row names it:
`run_outs_gone: [{alias, expires_at_unix_ms, expired}]`, `expired` as above, absent when none. One
still there is expected as every pause S0 holds. What the instance shows in its place is judged as
on an instance S0 holds no pause of: a new takeover's is named in `takeovers_new`, any other fails
the row. That pause, with its deadline, in the place of a takeover's hold S0 holds is what the hold
becomes when its agent hands it back with its battle still on, on every instance of the device: it
is expected, and the row names the takeover's hold, `takeovers_handed_over: [{alias, reason,
expires_at_unix_ms}]`, absent when none. In the place of any other pause, a person's among them, it
is that pause missing. A takeover's hold that is gone with neither in its place is judged as above
("Gone").

Any other pause that is missing (a person's, a tool's, one with a takeover's reason and another
deadline or none), any other pause more than expected and a missing hold of the operation's own fail
the row as before. So does a recording's pause that `record stop` releases, or a person's that a
`resume` lifts, between the start's readiness and these checks: a composite update is then rolled
back, as before. An S0 an installer before 0.12.190 recorded holds no deadline, so no pause of it is
a takeover's, and one that is gone or replaced fails the row.

**An instance the start left without an emulator** (since 0.12.200). A start goes on without the
emulator of an entry its discovery refuses for itself alone ([provider-startup.md](provider-startup.md),
"An entry the discovery does not resolve"). Such an instance is registered, so `bindings` passes it,
and nothing runs on it until a start, or a change of its entry applied without a restart
("Replacing the configuration without a restart"), resolves it. The row `emulators` names each, from
the start's own log: `unresolved: [{alias, outcome}]`, `outcome` that start's refusal of the entry. An
instance held because another emulator is under its number ("The emulator under a number" there;
`emulator_name_mismatch`) is named and judged alike, and one held at any time while the closed start's
Runtime ran counts as one that start had left out. The closed log is scanned to its captured end,
not just the 4 MiB used to find the new start's open. A line over 4 MiB makes that log unreadable.

- **Judged** only of the start of a file the operation put in place: `config replace`, `config
  restore`, `instance add` and `instance device` on their restart path. Against the log of the
  start the operation closed (the close step's `log`), the row fails for an instance that start had
  not left out (`new`), and for one it had left out whose emulator the operation has a start look for
  anew and did not mend (`changed`): the instance `instance add` or `instance device` names, and of
  `config replace` and `config restore` each whose entry of `instances` differs between the file the
  operation replaced (`backup`) and the one it put in place in a member by which a start finds the
  emulator, or that only the second has (one added, or taken out before and added again; an alias given
  to another `instance_id` is one added again). Those members are `instance_index` and `instance_name`,
  looked up in the discovery's answer, and `adb_path`, `host` and `port`, which must be the discovered
  ones where the entry declares them; `null` is a member left out. Every other member may differ: a file
  that moves the packages of every instance fails nothing for one long without an emulator. Of the two
  files these members of the entries alone are compared, and the row says nothing of them but the alias.
  The command then ends `post_check_failed` as for any other row: the new file stays, the replaced one
  is kept, the hold stays. Any other instance the closed start had left out fails nothing.
- **Not evaluated**, failing nothing, `why` saying what is missing: `start_log_unread`, the start's
  own log; `closed_start_log_unread`, with an instance to judge, the closed start's log read up to
  its open; `replaced_config_unread` or `current_config_unread`, with an instance that start had left
  out too, one of the two files, which cannot be read or is no longer the version the journal records
  (`inputs.replaced_sha256`, `inputs.config_sha256`). The member of that name without `_unread` has
  the failure, `build_invalid` for another version. An instance in `new` fails the row without the
  two files too. `op resume` judges the same: by the journal, the logs and the two files.
- **Only named** of every other start: an update's, a rollback's, `install start`'s and a return's
  to the file of before. The row passes, and nothing is rolled back for it.
- **Said.** Whatever the row's result, the answer names them at its top, `emulators_unresolved:
  [<alias>]` (absent when none; beside its `steps` where the module's answer has them), and the
  operation's outcome notes the caveat `emulators_unresolved` (`count`, `names`). Correct the entry
  with `config replace`, or the emulator and restart.

**A handset without a phone** (since 0.12.205). A handset the private binding file binds no device to
refuses no start, update, rollback or change of the configuration; nothing is scheduled on it
([device-binding.md](device-binding.md), "Unbound handset"). The answers of `up`, `deploy`, `rollback`,
`config replace` and `config restore` name each at their top, `unbound_handsets: [<alias>]` (absent when
none), with the caveat `handsets_unbound` (`count`, `names`), from the live files as the command ends; a
binding file that cannot be read then is noted with its failure.

What S2 does not do yet (#421 deploy design §8 and decision 75 of 10-27, for a later slice): the
owed idle wakes are not
recorded before the stop (the Runtime derives them again after its start, IDLE-2; the caveat
`idle_wakes_rederived`) nor queued again by the installer; the one-way watch (S6); the
Runtime-chosen window (S4); the configuration transition in the same command (S7); checks a
release ships as data (the design's "any check the release adds"); `packs` compares counts only
when `state.json` records them (it does not yet) and its register is the adopt's.

## Configuration, instances, packs and a fresh root (INST-3 to INST-6)

```text
install config show|diff     --root <root>
install config set           --root <root> KEY=JSON...
install config bind          --root <root> --instance <alias> (--maintenance | --startup <id> | --recognition <id> | --resource-package <id>) [--replace]
install config policy        --root <root> --section <file> [--catalog-dir <dir> --catalog-name <name>] [--transition replace]
install config lab-options   --root <root> [--authoring true|false] [--debugging true|false]
install config commit plan|apply --root <root> [--plan <id>] [--while-running]
install config discard       --root <root>
install config restore       --root <root> --prev <actingd.config.json.prev-<ms>>
actinglab instance add <alias> --game <g> --server <s> (--mumu-index <n> --touch-backend <b> --capture-backend <b> | --handset ios|android …) [--like <alias>] [--application-id <id>]
actinglab instance remove <alias>
actinglab instance binding <alias> --expect <ticket> (--device-key <key> | --unbind)
actinglab instance group-binding <device_group> --member <instance_id> ... --expect <ticket> --device-key <key>
install pack plan    --root <root> --zip <bundle.zip> --sums <SHA256SUMS> [--facts <file>] [--hot]
install pack place   --root <root> --zip … --sums … [--facts …] --plan <id> [--hot [--known-pause …]] [--accept-restart-needed] [--ack-guard <id>]...
install pack remove  plan|apply --root <root> --game <game> [--plan <id>] [--hot]
install pack restore --root <root> --operation <id>
actinglab new <new_root> --build <kept build dir or verified release dir> [--new-state-root <dir>] [--mumu-root <dir>] [--lab-authoring true|false] [--mcp true|false] [--watchdog]
```

These are the installer's commands as the model names them; the last line is the Lab's rescue
row `new` (Workflow #453 S4), and the `instance` lines are the Lab's rescue rows, which
compose and commit each change in one call, below (INST-5's planned `install instance
add|remove --root <root> --alias <a> … [--commit-plan]` is not built). Of the others `install
config restore` and `install pack plan|place` are not built, and the Lab's own rows `config
restore <backup> [--sha <sha256>]` (the kept file put back as `config replace` puts one) and
`place <bundle> [--sums <file>] [--facts <file>] [--plan]` do that work in their own forms ("The
Lab's rescue module"); the rest are designed and not built, and hold the planned rescue rows
`config file show|diff|set|bind|policy|lab-options|commit|discard`, `pack remove` and `pack
restore` ([lab-operations.json](lab-operations.json)).

- **Configuration** (INST-3). Every write goes to the candidate; the first write copies the live
  file and records its SHA-256 in `base.json` (refused `config_base_changed` once the live file
  changed). `set` takes only keys of the running installer's key table; the Lab options are
  written only by `lab-options` (`lab_options_locked`); `secret_fingerprint_salt`
  is never accepted, printed, diffed or journalled. `commit` plans with the check-config of the build that will run
  (`--install-root <root>`; `config_refused_by_target`, `catalog_plan_unexpected`), then
  applies under the writer lock: candidate → `actingd.config.json.part`, live →
  `.prev-<ms>`, part → live, read back (done; with the Runtime running only with
  `--while-running`, which adds the caveat `restart_required`). `restore` commits a
  kept `.prev-<ms>` the same way. Installer commands never set run-time instructions.
- **Instances** (INST-5, on INST-R, as planned and not built: `add` and `remove` writing the
  candidate only, a commit following). What is built is the rescue module's: `instance add`
  (since 0.12.52), `instance device` (since 0.12.117) and `instance remove` (since 0.12.139), each
  composing its candidate and committing it in one call, below. The separate
  [conditional handset binding](#conditional-handset-binding) changes the private binding
  of an ungrouped instance; [group binding](#conditional-handset-group-binding) moves a
  complete named group. A minted `instance_id` is never
  reused; there is no default backend; no device serial is read or written; an instance the
  configuration does not have as asked is refused `instance_invalid`.
- **Instances, the first slice** (Workflow #421 INST-5, since 0.12.52; register §1.300; the
  coordinator's work order of 11-11). Only the Lab's rescue module serves it, as `instance add
  <alias> --game <g> --server <s> --mumu-index <n> --touch-backend <b> --capture-backend <b>
  [--application-id <id>]`, every parameter but the application id required and none with a
  default; it adds one emulator instance, bound by its index. Not in this slice: the model's
  `install instance add` and `instance remove`, INST-3's candidate commands, a handset, and INST-R
  (the instance written in one place). It does not wait for INST-3 and INST-R: it composes and
  commits the candidate itself, in one call.
  - **The application id** (Workflow #452, since 0.12.59; register §1.300, "Fix #452"). The
    configuration's assembly requires an `application_id` of every entry bound by discovery
    (`application_identity_missing`), so the entry carries one: `--application-id <id>` when it
    is given, else the id the game's root under `standard_packs.root` declares for the server,
    `<game>\applications.json`, `servers.<server>.application_id` (the member the Runtime's idle
    action reads; a leading byte-order mark is skipped). Since 0.12.116 (Workflow #479 APP-SYS)
    it is the one the server declares on Android, the system of the emulator the command adds: the
    `android` row of the server's `system_application_ids` when it writes one, else
    `application_id`, by the one rule the idle action reads it by
    ([resource-declarations.md](resource-declarations.md), "The applications table"); a
    `system_application_ids` that breaks its rules is refused as no declared id is (below). A
    given id is checked by the assembly's
    own rule and no stricter one: not blank, at most 256 bytes, no control character (otherwise
    `actingctl_usage_invalid`, `unusable`, `--application-id`; one of another type
    `wrong_type`). A given id is written whether or not the root declares another; no refusal
    compares the two. The Runtime later judges an instance by the id its game's root declares
    only in the idle action: its `close_app` (and `auto` when it takes that tier) checks that
    the instance's configured application is the declared one and, when they differ, refuses
    before its stop request with `invalid_application_identity` (`alias`, the declared
    `application_id`), recorded for that instance alone; the application is left running and no
    wake is owed.
  - **Refused before anything is written**, each `instance_invalid`: an alias the configuration
    has, an entry of `instances` or a row of `policy.facts.instances` (`alias`); an emulator index
    an entry binds, `instance_index` (`alias`, `instance_index`, the entry's alias as `aliases`); a
    game whose root under `standard_packs.root` holds no `bundle.json` the contract crate reads
    (`game`, `path`, the read's failure as the cause; `config_key` `standard_packs.root` when the
    configuration names no such root), or a server no pack of that bundle names (`game`,
    `server`, `path`); (Workflow #452) no `--application-id` and no id the game's root declares
    for the server (no `applications.json`, one that does not read or is no JSON, no member of the
    server, no `application_id` there, (Workflow #479 APP-SYS) a `system_application_ids` that
    breaks its rules, or one the assembly's rule refuses), with `game`, `server`,
    the file's `path` and the read's failure as the cause when there is one; a configuration
    without the list `instances` or `policy.facts.instances` (`config_key`, the list's key);
    (Workflow #453 S1) a configuration without `policy`, absent or `null` (`config_key`
    `policy`); with `policy.facts.instances` empty, the refusals of a first row (below). A
    parameter missing or malformed is `actingctl_usage_invalid`. With no Runtime answering, the
    stopped rule refuses first ("While the Runtime is stopped", below; before Workflow #453 S3 it
    refused `runtime_not_running`).
  - **The candidate**: the selected configuration with the entry `{alias, instance_id,
    application_id, instance_index, touch_backend, capture_backend}` appended to `instances` and
    the row
    `{instance_id: <alias>, server_id, game_id, host_id, available: true,
    capability_operation_ids, preferred_task_ids: []}` appended to `policy.facts.instances`, the
    host and the capabilities those of a row of the same game and server, else of the same game,
    else of the first row (a first row's, below, when there is none); both places, as the
    configuration's assembly requires until INST-R (`policy_instance_set_mismatch`); every other
    member as it was, in its order, with the live file's line ends. The `instance_id` is minted
    (`instance_<32 hex>`) and is none the live file names and none a journal of the root recorded
    as added.
  - **A first row** (Workflow #453 S1, since 0.12.60; register §1.357; the coordinator's work
    order of 11-14 on board #453, not the owner's words). When `policy.facts.instances` is empty,
    as on a fresh root, the row is composed from the configuration alone, after every check above
    and at the place the copied row's check stood. Its host is the one
    `policy.resources.hosts[].host_id`: no host list, an empty one, several hosts, or one host
    without a `host_id` text are refused `instance_invalid` with `config_key`
    `policy.resources.hosts`. Its capabilities are exactly the composer's one operation
    (`operation.package.run`, the policy crate's `STANDARD_PACK_OPERATION_ID`), and only in
    composer mode (`policy.catalog` absent or `null`, as the configuration's assembly reads it):
    in catalog mode the catalog, not the installer, says what an instance can run, so an empty
    list is refused as before, `instance_invalid` with `config_key` `policy.facts.instances`.
    The candidate then passes the assembly's policy check (the set of
    `policy.facts.instances[].instance_id` equals the configured aliases, every `host_id` is a
    declared host) by construction. Nothing else differs: the candidate file, its place, the
    commit and every other refusal are those of a configuration with rows, and a configuration
    with rows composes the same bytes as before (a commit while the Runtime is stopped came with
    Workflow #453 S3, below). `install new` is what writes a first `policy`; this slice writes
    none (Workflow #453 S4: the rescue module's `new`, "Fresh root").
  - **The commit** is `config replace`'s ("The Lab's rescue module"): the candidate, written
    beside the live file as `actingd.config.json.new-<ms>.part` (`<ms>` the command's own
    milliseconds) so that its relative paths resolve as the live file's, passes the live build's
    check-config (`--install-root`; a refusal is `config_refused_by_target` with check-config's
    outcome as its cause, whole); then, while a Runtime runs (without one: "While the Runtime is
    stopped", below), the hold of every unpaused instance (`lab-instance-<ms>`,
    every other pause kept) and its global pause (INST-5b, below), the close, the swap with the
    replaced file kept as
    `actingd.config.json.prev-<ms>` (the candidate is the swap's own part, so nothing else is
    staged), the start and its post-start checks: one journal of kind `config_replace` with the
    initiator and the input `instance_add` (what was added, its `instance_id`, the pause reason,
    `capabilities_from`, the alias of the row whose host and capabilities were taken; since
    Workflow #452 also `application_id` and `application_id_from`, `given` or `declared`; since
    Workflow #453 S1 `capabilities_from` is `null` for a first row, the member always present).
    The answer's `added` is the same record.
  - **The new instance starts paused** (the coordinator's ruling of 11-11, not Alice's words):
    with a Runtime running, after the start, before `alive` and the release of the hold, it is
    paused with its own reason
    `instance.added`, a pause reason name ([scheduling-pause.md](scheduling-pause.md):
    `[a-z0-9_.-]`, 1 to 64 bytes), drained as every pause is; the release hands back only the
    hold's own pauses, so it stays paused until a person lifts it (the console's resume,
    or the Lab's `resume <alias>`) when the account is ready. Not
    registered by the started Runtime: from 0.12.59 (Workflow #454) the post-start check
    `bindings`, which judges the new file, fails (`post_check_failed`, `failed_checks`
    `bindings`, the row's `missing` the alias), the hold kept, and the pause is tried as after
    every stop after the swap (below); its pause refused: `post_check_failed` (`alias`, `count`
    1), the hold kept, and `next` names `pause_added`, the Lab's core pause (`pause <alias>
    --reason instance.added`; until LAB-7 the core pause as actingctl ran it). An
    operation that stops after the swap pauses it the same way while a Runtime answers. A stopped
    Runtime takes no pause of an alias it did not register, so the instance's own pause comes only
    after the new Runtime's readiness; the global pause below holds it until then.
  - **No moment unpaused** (Workflow #421 INST-5b, since 0.12.53; register §1.300, "INST-5b"; the
    coordinator's ruling of 11-11, not Alice's words). The hold's pause step, after its instance
    pauses and before the close, also sets one global pause with the hold's own reason
    (`lab-instance-<ms>`: a global pause and the instance pauses are separate scopes, each with
    its own revision, so one reason names the whole hold), unless a global pause is in effect
    (anyone's: it sets none and leaves that one alone, reason and revision, since it holds every
    instance as well). The Runtime persists it and restores it at its start before any physical
    instance is prepared ([scheduling-pause.md](scheduling-pause.md), "Persistence and expiry"),
    so every instance, the new one too, is held from the new Runtime's readiness to the new
    instance's own pause. The step's intent asks for it (`global: true`), and its evidence records
    it as the operation's own (`own_pauses.global`, its revision, in `own_pauses.owner_epoch`); the
    close's second read of S0 lists it, which the start restores, so the post-start check `pauses`
    expects it. Only after the new instance's own pause does the release hand it back, first, then
    the hold's instance pauses (the release's `global_resumed: true`). A Runtime that does not
    answer when it is to be set, or that refuses it, refuses the pause step
    (`runtime_not_running`; `runtime_stop_failed`, the Runtime's failure as the cause) before
    anything changed on disk, the hold's own pauses handed back. Every failure after it keeps it as
    the hold is kept: when the new instance's pause fails, the command ends `post_check_failed`
    with both kept and `next` names `pause_added` and `resume_global` (the core global resume,
    "Ways out of a kept hold"; `actingctl_resume_global` until LAB-7) beside `release-hold <its reason>`, which hands back the
    global pause and the hold's instance pauses and nothing else. `config replace`, `config
    restore` and every other composite set no global pause.
  - **Its answer**: `install_command_done` (`install_instance_add`, `install_operation_id`,
    `alias`, `game`), the steps `check_config`, `swap`, `pause_added`, `alive` and `release`, the
    `backup` and `added` (as the journal's input records it, `application_id` and
    `application_id_from` included). A candidate refused after it was written (by check-config,
    or a Runtime gone) stays beside the live file, kept as every part: nothing deletes it, and
    `leftovers` lists it.
  - **While the Runtime is stopped** (Workflow #453 S3, since 0.12.60; register §1.365; the
    coordinator's rulings on board #453, not the owner's words). With no Runtime answering the
    status read, `instance add` no longer refuses `runtime_not_running`. Before the candidate is
    written it applies the stopped rule the update applies after its close and `install start`
    before it spawns (one function, `install::launch::refuse_running`, which `place` while the
    Runtime is stopped applies too): an `actingcommand-actingd.exe` running under the root refuses
    `runtime_running` (`path`, `pid`), the state root's owner lock held `owner_lock_held`
    (`path`), a probe that cannot decide `processes_unreadable` (the failed read as the cause); a
    status read that fails is `processes_unreadable` as before. Each leaves the root as it was.
    The candidate is the one above with the new entry, and no other, carrying `start_paused: true`
    as its last member ([runtime-config.md](runtime-config.md), "An entry that starts paused").
    The live build's check-config judges it as above, so a live build before 0.12.60 (before
    Workflow #453 S2), which does not know the member, refuses it: `config_refused_by_target`
    with check-config's own refusal (`config_decode_failed`) as its cause, nothing swapped, the
    part kept and listed by `leftovers`. The commit takes the writer lock, refuses an unfinished
    operation and applies the stopped rule again (the candidate's member keeps it on this path, so
    a Runtime that came up since the first read is refused here, never held), then opens one
    `config_replace` operation without hold, S0 or guards: the steps `stage_file` (nothing to
    copy: the candidate is the part) and `swap_file` (the live file kept as
    `actingd.config.json.prev-<ms>`, the part renamed in, its SHA-256 checked), `current.json`
    retired at the end; its input `instance_add` records `start_paused: true` (absent for a
    candidate committed with a Runtime). Nothing is started and nothing is paused: the Runtime's
    next start holds the instance with `instance.added` ([scheduling-pause.md](scheduling-pause.md),
    "Pauses held at a first start") until a person resumes it, and the post-start row `pauses` of
    `install start` expects that pause ("The post-start checks (INST-2)"). The answer:
    `install_command_done` (`install_instance_add`, `install_operation_id`, `alias`, `game`), the
    steps `check_config` and `swap` (no `pause_added`), `backup`, `runtime_running: false` and
    `added`. A failure after the first rename is `install_operation_interrupted`, the journal and
    `current.json` kept for `resume` and `undo`; while it is unfinished the watchdog stands aside
    (`config_replace` is off row 7a″'s pass list). The `resume` and the `undo` of a
    `config_replace` begun while no Runtime answered (its journal holds no hold and no S0: this
    path, and `config replace` and `config restore` while stopped) take the writer lock and apply
    the same stopped rule before anything is moved (`owner_lock_held`, `runtime_running`,
    `processes_unreadable` of `install_resume` or `install_undo`; no status read comes first, so a
    running Runtime is `owner_lock_held`), as those of `place` while stopped do; those of a
    `config_replace` begun with a Runtime are unchanged. Since 0.12.205 a stop between the swap's
    two renames leaves the live configuration in place, and `undo` and `resume` both go on from it ("Stopped
    while a file is replaced"; before, neither found the root). With a Runtime answering, the
    candidate, its commit and its answer are as before: no entry gains the member. Kept off the
    production root until 0.12.62 ("Journals across versions").
  - **Taking it back**: `config restore <backup>` puts the kept file back by the same path.
    `bindings` judges the restored file (Workflow #454, 0.12.59; before, the file from before the
    restore, and the removed instance failed it too). Workflow #515 CATALOG-PREFLIGHT: so does
    `pauses`: an instance the file the start was given no longer has and the started Runtime does
    not run is gone, so neither its pause from before the restore nor the hold's is expected, and
    the command ends done and hands the hold back (before, the instance it removed showed as a
    `pauses` failure: it ended `post_check_failed` with its hold kept, and `release-hold <its
    reason>` handed the hold back). The same holds for every `config replace` of a file without
    an instance the Runtime ran.
    `instance remove` (since 0.12.139, "Removing an instance", below) is the clean way while the
    Runtime runs.
  - **A handset** (Workflow #479 INST-H, since 0.12.117; the work order
    `rd-1123/brief-479-inst-handset.md` and the coordinator's ruling on it, not the owner's
    words). `instance add <alias> --game <g> --server <s> --handset ios --device-key <key>
    [--like <alias>] [--application-id <id>] [--device-group <name>] [--key-salt-env <NAME>]`
    adds an iOS handset in place of an emulator: `--handset` beside `--mumu-index`,
    `--touch-backend` or `--capture-backend`, or `--device-group`, `--device-key` or
    `--key-salt-env` without it, is `actingctl_usage_invalid` `conflicting` (so was `--like`
    before 0.12.129: "An emulator like another", below); `--device-key` is
    required, of the key's form (`unusable` otherwise). These two commands, `instance add --handset`
    and `instance device --handset`, never leave their own handset unbound: since
    0.12.205, when check-config came to note an unbound handset (`device_binding_missing`) instead of
    refusing it, the command itself looks, after that check and before anything live changes, for its
    own instance's row in the binding file that goes in with the candidate, and without one is
    `install_command_refused` `instance_invalid` with `alias` and `config_key` `device_binding`. Any
    other handset of the file without a row is named in the step `check_config` (`unbound_handsets`)
    and stops nothing. `config replace` and `config restore` put a file with an unbound handset in
    place and say so ("A handset without a phone", above).
    The entry is `{alias, instance_id, application_id, device: {kind: "handset", system: "ios"}}`,
    then `device_group`
    and `idle: {action: "none"}` when a group is given, then the `startup_package` and
    `recognition_package` the `--like` entry names (an alias no entry of the same game has is
    `instance_invalid` with `aliases` and `game`), then `start_paused` as an emulator's; no
    discovery key, backend, `start_emulator` or member only a device reached through adb has. The
    application id, when none is given, is the one the server declares on iOS (the `ios` row, else
    `application_id`). The row of `policy.facts.instances` is an emulator's. **The binding**: under
    the writer lock, before check-config, the private binding file with the handset's row is
    staged beside the live one as `<file>.new-<ms>.part` by `devices bind`'s rules and refusals by
    key (`bound_via` `cli`; `device_key_unknown`, `device_ios_list_failed`,
    `device_binding_secret_missing`, `device_bindings_invalid` and the rest, nothing live
    written); check-config judges the candidate with that part (`--device-bindings`); a refusal
    leaves both live files as they were and opens no operation (both parts kept, as every
    refused candidate's). The one `config_replace` operation then swaps the configuration and,
    after it, the binding file (its own `stage_file` and `swap_file`, the path absolute, a file
    there kept as `.prev-<ms>`), so a stop between the two leaves a handset the file does not
    bind ([device-binding.md](device-binding.md), "The private binding file"). A failure of the
    second swap (not a crash) puts the first back (its file renamed its part again, the kept file
    renamed in, both checked) and records its step started again; one that cannot be put back is
    `swap_not_reversed` with the `path` of the copy kept; either way the operation is unfinished
    for `op resume` and `undo`. Through MCP `key_salt_env` is not offered: the key is the
    installation's secret's. The answer's `check_config` step names the part as
    `device_bindings`; `added` has `device` (and `device_group`, `like`) in place of the
    emulator's three members. An emulator's candidate, journal input and answer are those of
    before. Fix round 1: **the binding file's version**: the part records the live file's
    SHA-256 as read before its rows; the live file must still hold it (be absent when it was)
    when the operation opens, else `bindings_changed` naming it, nothing written, and again at its
    swap, else `bindings_changed` as the cause of `install_operation_interrupted` with nothing of
    it replaced and the configuration's swap put back; another hand's change (`devices bind`, a
    person) is never overwritten. **No change**: a handset the live file binds to that phone
    already (its row by alias, system and key; the time and the channel are not compared) stages
    no part, and with the configuration unchanged too the answer is `unchanged: true` with nothing
    paused, closed or started. **A put-back never empties a path**: the earlier swap is put back
    by a copy of the operation's version kept as its part, then the kept file renamed over it in
    one replacing rename; a half of the failed swap that cannot be put back does not keep the
    earlier one from being put back; `swap_not_reversed` carries `files`, each file of the two
    swaps against its version from before the operation and each copy kept. **Leftovers**: the
    binding file's parts, its `.prev-<ms>` copies and the copies an undo sets aside lie in the
    private folder of the configuration's state root, which `leftovers` (and the count `status`
    gives) lists beside the root's. **A Lab newer than the live build**: the live build's
    check-config is asked with `--device-bindings`, and one before 0.12.117 refuses its arguments
    (`check_config_usage_invalid`); the command then ends `config_refused_by_target`, that code as
    its cause, nothing written: deploy the build first.
  - **An Android handset** (Workflow #479 INST-HA, since 0.12.126). `instance add <alias> --game
    <g> --server <s> --handset android --device-key <key> --touch-backend <b> --capture-backend
    <b> [--like <alias>] [--application-id <id>] [--key-salt-env <NAME>]` writes the Android
    handset entry of [device-binding.md](device-binding.md), "Device kind": `{alias, instance_id,
    application_id, touch_backend, capture_backend, device: {kind: "handset", transport: "usb"}}`,
    then the `--like` members and `start_paused` as above. `--device-key` is the key `devices`
    lists the phone's adb row by; the two backends are required, with no default, and judged by
    check-config as an emulator's (a handset takes `adb_shell_input`, `maatouch`, `minitouch` or,
    since Workflow #515 ACIPB-WIRE, `acipb`, and `adb`, `scrcpy` or `acipb`; an emulator never
    `acipb`, [device-binding.md](device-binding.md), "The ACIPB backends"); `--mumu-index` beside it is `conflicting`; the application id, when
    none is given, the one the server declares on Android. Its private row is the Android row of
    that device, staged by `devices bind`'s rules by key (an iOS phone's key `device_row_unbindable`
    `system_mismatch`, a key no row carries `device_key_unknown`) and committed as an iOS
    handset's. Workflow #437 AG-2 (since 0.12.135; the coordinator's rulings of 12-05, not the
    owner's words): `[--device-group <name>]` beside it as beside an iOS handset (before 0.12.135
    it was refused), the entry then `device_group` and `idle: {action: "none"}` after `device`
    ([device-group.md](device-group.md), "Handsets of one Android device"). The phone is bound to a
    second alias only when every alias it is bound to names that group (`devices bind`'s rule,
    "Choosing a device" of [device-binding.md](device-binding.md)): otherwise
    `device_bindings_invalid` `duplicate_serial` before anything is written. Nothing is asked of
    a startup package: once a second member joins, check-config names a member without one
    (`device_group_config_invalid` `startup_package_missing`). Which path it takes is the
    running Runtime's to say ("An Android handset without a restart", below); the module does not
    look at who else is in the group. The iOS form and an emulator's are those of before. Workflow
    #515 T3 (`actingd-config` 54; [device-binding.md](device-binding.md), "The application
    commands of an Android handset"): `[--android-user-id <n>] [--launch-component
    <package>/<activity>]` beside it, each written, only when given, as the entry's
    `android_user_id` and `launch_component` after its device (and its group's two members), and
    named in `added` and the journal input; their values are check-config's to judge. Beside an
    emulator's three parameters or `--handset ios` either is `conflicting`.
  - **An emulator like another** (Workflow #513 B0, since 0.12.129). `instance add <alias> --game
    <g> --server <s> --mumu-index <n> --touch-backend <b> --capture-backend <b> --like <alias>`
    names an emulator's entry (no `device`, or `device.kind` `emulator`) whose row of
    `policy.facts.instances` is of the same game and server; the new entry takes its
    `startup_package`, `recognition_package`, `resource_package` and `start_emulator`, each only
    when that entry names it, in that order after the emulator's three members (before
    `start_paused`), and nothing else of it. Any other alias (no entry, another game or server, a
    handset's entry) is `instance_invalid` with `aliases` and `game`, before anything is written.
    `added` and the journal input then name `like` and `copied` (the members taken, by name).
    Without `--like`: "The packages its server declares", next; a
    handset's `--like` is unchanged (its two members, from an entry of the same game).
  - **The packages its server declares** (Workflow #453 P3, since 0.12.205; the coordinator's ruling, not
    the owner's words). Without `--like`, the first application of a game included, `instance add` of an
    emulator or a handset takes the startup package and the recognition package the game's `bundle.json`
    declares for the asked server (`maintenance`, the uses `startup` and `recognition`;
    [package-reference.md](package-reference.md)): the new entry names each as `startup_package` and
    `recognition_package` `{package: <standard_packs.root>/<game>/<package_id>}`, the root as the
    configuration writes it, where a `--like` entry's members go. Only that server's declarations are
    read: another server's package is never taken in their place. `added` and the journal input name both,
    `default_packages` `{startup_package, recognition_package}`, each the package's id or `null`. One the
    server does not declare is `null` and not written, the instance added all the same, and every answer
    of the command that has `added` notes the caveat `default_packages_undeclared` (`game`, `path` the
    `bundle.json`, `names` the members not written). check-config judges the two as it judges any entry's:
    it opens the recognition package, and one it refuses ends the command `config_refused_by_target`,
    nothing swapped; it does not open the startup package, so one that cannot be used shows only at its
    first run. With `--like` the candidate, the journal input and the answer are those of before, and a
    member the `--like` entry does not name is not filled from the bundle. Fix round 1: **the first
    recognition package takes one restart.** The paths are not alike there: while the running Runtime
    uses no recognition package (its configuration names none, or none it can use), it refuses the dry
    run of an instance that brings one (`subsystems_changed`, its `keys` `recognition_packages`). So the
    addition takes the restart path, and with `--hot-only` it is refused, nothing swapped; the next
    instance with a recognition package needs no restart for that. The answer says so in
    `default_package` `{member, package_id, declared_in, note}`, in the step `dry_run` beside its
    `restart_keys` where the restart follows: the package, the `bundle.json` that declares it, and in
    `note` the reason and, of the refusal, what to do, in words and never as a `next`: the command without
    `--hot-only`, which restarts the Runtime once, or that command while the Runtime is stopped. A
    declared recognition package check-config refuses has the same member, whose `note` says that nobody
    named the package and what to do: mend it first (`place` of a good bundle), or `--like` another entry.
  - **Requiring a hot addition or removal** (Workflow #513). Add `--hot-only` to
    `instance add <alias> …` or `instance remove <alias>` (Lab serve and MCP:
    `hot_only: true`). Only one ungrouped emulator is eligible. The default behavior
    below applies without the switch. There is no offline commit, global pause, shutdown,
    start, change of the private binding file, or fallback to `config replace` with it.
    An unsupported Runtime, a different owner or selection, a rejected check-config or
    dry run, or a change of another instance refuses the operation; so does the first
    recognition package the Runtime would use ("The packages its server declares", above).
    An addition starts paused (`instance.added`). A removal uses only its target's existing lasting pause
    or takes one quiet pause (`instance.removing`). A deadline pause is not borrowed.
    A successful removal takes the target's pause and only its own run-time instructions
    with it. Every remaining instruction must still match in full. The owner lock must
    be held and the current connection's status must identify the same owner as the
    installation's runtime-info. An unlocked journal entry cannot substitute for it.

    The v1 `config_replace` journal starts with `guard_instance`, followed by the
    configuration's `stage_file`, `swap_file` and `apply_change`. Older Labs reject the
    unknown step before executing any step. The guard records the owner, selection,
    settings, target id, comparison of the other registrations and pauses, and each
    request's ids in the same write as its send boundary. A connection failure before
    that write leaves the request unsent. A completed apply needs its terminal, exact kind,
    alias, id and file hash, the matching live selection, registration and pause
    checks and unchanged peers. The answer identifies the operation, `hot_only: true`
    and `runtime_restarted: false`.

    After an interruption use `op status <id>` and `op resume <id>`. Recovery never
    sends a pause or apply. With no apply sent, or a confirmed rejection, it can put
    back only the operation's own file and return only its own pause by the answering
    epoch and revision, once. While the owner it was sent to answers, `undo` cannot bypass
    a possibly sent apply, and an apply whose reply was lost is settled by its terminal
    alone, looked up in the ledger by its two ids (since 0.12.205). Without one, and with a
    changed file, the operation stays interrupted with its original error. Neither a matching
    reason nor the old or new selection alone settles a request. Once that owner is gone,
    "Settling a change whose Runtime is gone" below applies; no pause is then set or
    handed back: `next.resume` names the resume of the application when the operation's own pause
    may still hold it. An answered success can be checked again without sending it again. If the pause was returned but the reconnect self-check
    failed, the answer reports failure and keeps the return revision, the original
    failure and the self-check cause. Recovery does not return the pause again.
    No recovery suggestion drops the restriction.
  - **Without a restart** (Workflow #513 B1-2, since 0.12.132; the coordinator's rulings 27 to 31
    on board #513, and 32 to 38 of its fix round 1, not the owner's words). With a running Runtime
    whose root's Runtime manifest declares `runtime-client` 21 or later, an emulator's candidate
    starts paused (as while stopped; `added` and the journal input say `start_paused: true`) and,
    after check-config, its dry run (`ApplyInstanceChange`, [runtime-interface.md](runtime-interface.md);
    the client waits 30 s for its receipt, an apply 180 s, each plus its IO timeout) picks the
    path. The instance added is swapped in and applied with no hold, no pause of another instance,
    no close and no start (one `config_replace` journal without hold, S0 or guards: `stage_file`,
    `swap_file`, `apply_change`; the steps `check_config`, `dry_run`, `apply`), then checked by
    one read of the Runtime's status and one of its fact snapshot: registered (`bindings`), held
    `instance.added` (`pauses`), `config.selection` the new file's hash (`config`); a failure is
    `post_check_failed` with `failed_checks`, the file kept. A dry run refused
    `not_single_instance`, `subsystems_changed` or `unsupported_change`, or one the Runtime does
    not know (the client's `runtime_operation_unsupported`), takes the restart path above with the
    same candidate: its new entry starts paused, so the new Runtime holds the instance
    `instance.added` at its start; unlike the restart path of a Runtime that declares less (whose
    candidate and requests are those of before), no `PauseScheduling` is asked of the new instance,
    the step `pause_added` finds it paused (`already_paused`), the post-start row `pauses` names it
    in `start_paused`, the ledger holds its `host.start_pause_applied` row, and the gap named under
    "What device drives an instance" is not there. Another refusal is `config_refused_by_target`
    (the Runtime's refusal its cause), nothing swapped; Workflow #515 CONFIG-PREFLIGHT: among them a
    configuration fact the apply could not record (`candidate_invalid` caused by
    `runtime_fact_record_list_too_large` with `fact_key`, `count` and `limit_count`), which the dry
    run judges as the apply does. Under the writer lock, before the hot
    operation or the restart path's opens (and on the restart path of a Runtime that declares
    less, and while stopped), the live file must still be the one the candidate was composed
    from: else `config_base_changed` (`path`), nothing held, swapped or journalled. A refused apply
    is recorded in the step's evidence (`refused`) before anything else; then the Runtime is read:
    the new file in use is the change applied, checked; none answering, the stopped rule; else the
    file is put back (only the operation's own version is replaced) and the operation ends
    `config_refused_by_target`; the restart path follows only for `unsupported_change` (any other
    problem says something changed since the dry run). A file another hand replaced since the swap
    is left as it is and the operation ends refused all the same, with `swap_not_reversed` naming
    the file, its `.prev-<ms>` and the part (`files`), nothing unfinished. An apply with no answer
    (a connection dropped before its receipt included) stays for `op resume`, which keeps what the
    first run recorded and adds its own run to `resumed`: a refusal recorded, the refused apply's
    end above (`unsupported_change` then names `instance add` again in `next`); none answering,
    the stopped rule, then, while the live file is the new one ("The base, looked at again"), done
    unchecked (its answer's `post_check` is the step's record, with no
    `verified`, and `next` names `up`, then `undo` should the Runtime not come up); the new file
    in use, checked; the old one, applied again. `undo` is refused `change_applied` once the apply
    was sent (answered or not, the operation ended or not) while a Runtime answers; it puts the
    file back before the apply is sent, after a refusal, and once no Runtime runs (the stopped
    rule; a stopped Runtime holds nothing of the instance and its next start reads the old file).
    Known limit: while an apply stays unfinished the watchdog does not start a Runtime that
    stopped meanwhile (`current.json`), until `op resume` or `undo`. An iOS handset's add, and an
    add for a Runtime that declares less, are those of before; an Android handset's is below.
  - **An Android handset without a restart** (Workflow #513 B1-H2, since 0.12.134; the
    coordinator's rulings of 12-05, not the owner's words). With such a Runtime, `instance add
    --handset android` takes the path above with its binding: its candidate starts paused and its
    dry run picks the path as an emulator's does. The dry run names no binding (the Runtime reads
    the private binding file as it stands, without the new row), so an apply may be refused after
    a dry run that passed. A Runtime before 0.12.134 refuses a handset's dry run
    `unsupported_change`, and the restart path above follows with the same candidate and the same
    binding file's part, in that path's order (the configuration swapped before the binding file),
    otherwise unchanged. The path without a restart takes no writer lock of its own: it holds the
    one taken to stage the binding file's part, under which the live binding file must still be the
    version the part was staged against (else `bindings_changed`, its steps so far answered,
    nothing journalled; again at its swap, the operation then interrupted with nothing of it
    replaced). Its one `config_replace` journal stages both parts, then swaps **the binding file
    first and the configuration after it**, the reverse of the restart path's order, then
    `apply_change`, whose intent names the binding file's swap (`bindings_swap`). A stop between
    the two swaps leaves a row of an alias no handset of the configuration has yet, which a start
    only notes (`device_binding_unused`, [device-binding.md](device-binding.md)): `op resume`
    swaps the configuration in and sends the apply (a Runtime that started meanwhile holds that row
    already, which the apply accepts), and `undo` puts the binding file back. The checks after the
    apply stay three: with the binding file swapped first, the three passing say it binds the
    handset. Their record also carries the handset's link as the fact snapshot shows it (`link`,
    its `device.link`); with `unwatched` (its watch could not start; only a person's self-check
    opens it again, a resume does not) the answer's `next` names `selfcheck`, `emu selfcheck
    <alias>`. A refused apply puts both files back, the configuration's swap first, then the
    binding file's, each recorded undone; `unsupported_change` then takes the restart path with the
    same pair of parts. A file of the two another hand replaced since its swap is left as it is,
    `swap_not_reversed` naming it (fix round 1, the coordinator's rulings of 12-05), and since 0.12.198
    what that file has of the handset says where the other one goes ("Another hand's file", below); the
    operation ends `config_refused_by_target` with no restart, its `files` listing both files as they are
    now (each against its version from before the operation, then its `.prev-<ms>` and its part). `next`
    naming `instance add` again names the command and the alias alone: the journal keeps no device key.
    **In a device group** (Workflow #437 AG-2, since 0.12.135; the coordinator's rulings of
    12-05): `--device-group` changes nothing above. The first member of a group, alone in it, is
    added without a restart, and since Runtime 0.12.197 so is a later one, while nobody has the phone
    (`instance_not_quiet` naming the application that has it, else) and under an id larger than the
    others' ([runtime-interface.md](runtime-interface.md), "The applications of one phone"). A Runtime
    before that ("The applications of one phone", below, says what the Lab does of each) refuses the
    dry run of a member added to a group that has
    one `unsupported_change` (by the groups the candidate declares, before its assembly,
    [runtime-interface.md](runtime-interface.md), "Changing one instance while the Runtime runs";
    an apply so refused takes the same way), and the restart path follows with the same pair of
    parts, the configuration swapped before the binding file: there each phone's first application
    is added without a restart and every later one restarts the Runtime once. While no Runtime
    runs, every member is committed by the swaps alone, both files written, as any handset. A
    stop between the restart path's two swaps leaves the new member unbound beside the members
    the file binds, and one between the two swaps of the path without a restart a row of no handset
    on a phone others have, so no start succeeds until `op resume` or `undo`, as for a group on an iOS
    device ([device-binding.md](device-binding.md), "The private binding file"). A live build
    whose check-config refuses a group of several Android handsets (before 0.12.135) has the
    command end `config_refused_by_target` with nothing written and no dry run: deploy the build
    first.
    Known limitation: a `devices bind` or `devices unbind` alone that the running Runtime did not
    take (before 0.12.200 none; since, its answer says `applied` `false`) takes effect at the next
    start; until then every dry run is refused `unsupported_change`, so the next `instance add`, an
    emulator's too, takes the restart path, which applies that binding as well.
  - **Removing an instance** (Workflow #513 B1-3b, since 0.12.139; the coordinator's rulings of
    12-04 to 12-06, not the owner's words). `instance remove <alias>` takes an instance out while
    the Runtime runs, without a restart only; it has no restart path of its own. Its candidate is
    the live file without the instance's entry and its `policy.facts.instances` row, written whole
    as `instance add` writes its own: every other value, the members' order, members the Lab does
    not know and `null`s as they were, the layout of the text not kept (an alias the file has not:
    `instance_invalid`, nothing written; so, since 0.12.194, is one an external runner is attached to,
    `next` naming that runner's removal), staged beside the live file and judged by check-config.
    Refused with nothing held, swapped or journalled, each answer's `next` naming `config replace`
    of that candidate (`config_replace`, the restart path): no Runtime answering
    (`runtime_not_running`); a root whose Runtime manifest declares `runtime-client` below 21
    (`interface_edge`, the edge in `edges`, nothing asked); a dry run refused `not_single_instance`,
    `subsystems_changed` or `unsupported_change` (before Runtime 0.12.197 any handset, since then the
    one whose id keys the others of its phone; an instance the Runtime does not
    hold) or one the Runtime does not know
    (`config_refused_by_target`, its answer the cause). The candidate holds only for the live file
    it was composed from and is to be used at once: a live file changed since is
    `config_base_changed` (the other refusal its related link) and no way out is named. Otherwise, under
    the writer lock, one `config_replace` journal (input `instance_remove`): the hold of that
    instance alone (`instance.removing`, drained to `released`; no global pause; another party's
    pause of it is kept and none set), in whose step a live file changed since the candidate was
    composed is `config_base_changed`, the pause handed back; then `stage_file`, `swap_file` and
    `apply_change` (`remove: true`), checked by one read of the status and of the fact snapshot:
    the alias not registered (`bindings`), no pause row of it (`pauses`: none in the status and
    none among the rows of `host.scheduling_pause`; that fact missing or not read fails it,
    `pause_rows_unread`), `config.selection` the new file's hash (`config`); a failure is
    `post_check_failed`, the file kept. Done, no hold
    stays: the pause went with the instance. The steps `check_config`, `dry_run`, `pause`,
    `apply`. A refused apply (`instance_not_quiet` among them) is recorded first, then the file
    put back (unless the Runtime uses the new file: then checked), then the operation's own pause
    handed back, never another party's; it ends with the refusal, no retry. An apply with no
    answer leaves the file and the pause (`next` names `op resume`): the new file in use is
    checked; the old one has the target held again when nothing holds it (recorded in the step
    before the pause is asked, so `release-hold instance.removing` hands it back as the module's
    own), then the apply sent;
    with no Runtime, a recorded refusal puts the file back (the pause kept, `release-hold` named),
    else, while the live file is the new one, the step is done unchecked (`next` names `up`).
    `undo` before the apply is sent puts the file back, then hands the pause back, then records the pause step undone; with no Runtime to
    take the hand-back the pause step stays as it was, the answer says the hold stays (`hold`
    `kept: true`, `next` its `release-hold`), and `release-hold instance.removing` once a Runtime
    runs hands it back. It is refused `change_applied` once the apply was sent, answered or not,
    whether a Runtime runs or not, and before it while an answering Runtime uses the new file
    (its `config.selection`); `next` names `op resume` of an unfinished operation, and `instance
    add` of the alias again of an ended one: a new instance, what the fact store keeps by the
    alias still there.
  - **The applications of one phone** (Workflow #513, since 0.12.198; the coordinator's rulings of
    12-27, not the owner's words), with a Runtime 0.12.197 or later
    ([runtime-interface.md](runtime-interface.md), "The applications of one phone").
    **One that joins** (`--device-group`) gets an id larger than every other one of the group, whose
    smallest keys the phone. An application that ran there alone and names no group is given it in the
    same candidate (`device_group`, and `idle.action` `none` where the action in effect is one no member
    may have), if it names a `startup_package` as every member must; else, and when it names another
    group, the phone is refused `duplicate_serial` as before. `added` names what was written (`grouped`
    `[{alias, written}]`). Two entries change then, which the Runtime takes only with a restart
    (`not_single_instance`; the step `dry_run` has the keys in `restart_keys`): one, and none for the
    next application of that phone. That restart is not taken while an application of the phone is under a
    takeover, of either mode, or `takeover.running_out`: refused before anything is held, `waiting_for`
    saying who and until when (as "Not free now", below). An iOS handset's add takes the restart as
    before.
    **One that leaves** (`instance remove`, of an iOS handset too) takes its row of the private binding
    file with it: check-config judges both parts (`--device-bindings`), one journal swaps the
    configuration, then the binding file, then sends the apply. A swap that fails puts the other back; a
    refused apply puts both back, the binding file first. A stop between the two leaves a row of no
    handset: beside another application of the phone no start succeeds until `op resume` or `undo`, else a
    start only notes it. The application whose id keys the others is refused (`restart_keys` its
    `device_group`), `next` naming `config replace` of the candidate; `config replace` and `config
    restore` take out, in the same operation, the row of a handset the file has not where its phone is
    bound to another alias too, configured or not (before, check-config refused such a file), and name
    those aliases (`unbound` `{aliases, note}`, and in the step `check_config`): `undo` brings the rows
    back, `config restore` of the backup alone does not.
    **Another hand's file.** A file of the two that another hand replaced between its swap and the refused
    apply is never touched. What it has of the application, not who wrote it, says where the other one
    goes: both have it, or neither (`pair` `{alias, in_configuration, in_device_bindings, note}`). Neither
    has the change: `next` names the command again. Both have it already: `next` names nothing, the
    Runtime runs as before until its next start, which takes it. One exception: a row that is the only one
    of its phone may stay without its handset, as a start only notes it (`next` the `undo`, which then
    moves nothing). Two files that cannot be made to agree (both replaced, or one unreadable) are no end:
    `install_operation_interrupted`, `pair` saying which has it, `next` `op resume` alone, which ends the
    operation once a person made the two agree; so with a base changed meanwhile ("The base, looked at
    again").
    **Not free now** (`instance_not_quiet`) is never answered with a restart: `waiting_for` `{aliases,
    hold_reason?, due_at_unix_ms?, note}` names the applications that have the phone and, of a takeover,
    its hold and deadline (so does a removal of an application that is itself held until a deadline);
    `next` names the command again and `handback` of the takeover, or `selfcheck` for a close that is not
    confirmed. Under `takeover.running_out` nobody holds it any more and no hand-back is named.
  - **Replacing the configuration without a restart** (Workflow #513 B1-4, since 0.12.192).
    `config replace <file>` and `config restore <backup>` have two paths. Once check-config passed
    the file, with a Runtime running whose manifest declares `runtime-client` 21 or later, the file
    is staged beside the live one and the Runtime is asked for its dry run (`ApplyInstanceChange`;
    [runtime-interface.md](runtime-interface.md), "A change of an entry"), nothing held yet.
    **Answered as one instance's entry changed**, the file is applied without a restart: under the
    writer lock, while the live file is still the one the command read (`config_base_changed`
    otherwise, nothing held or swapped), one `config_replace` journal (input `instance_change`:
    `alias`, `instance_id`, `changed_members`, `quiet`) of `stage_file`, `swap_file` and
    `apply_change` (`change: true`), checked by the alias still registered (`bindings`),
    `config.selection` the new file's hash (`config`) and the instance's run-time instructions as
    they were (`instructions`, below). No instance is paused, unless a changed member needs the
    instance quiet (`application_id`, `recognition_package`, `startup_package`, since 0.12.197
    `touch_backend` and `capture_backend`, and since 0.12.200 `instance_index`, `instance_name` and
    `nemu_app_index`): then that instance alone is held
    first (`pause`, the command's own reason; another party's pause of it kept and none set) and
    released after the apply (`release_hold`). The steps `check_config`, `dry_run`, `pause` (when
    held), `apply`; the answer's `changed` is the journal's input. A handset's entry takes this path too
    (since 0.12.196) while its `device` and its row of the private binding file are as they were: every
    member taken so may change but its `application_id`, which takes the restart; the handset alone is
    held, no other member of its device. **The backends** (since 0.12.197). The Runtime takes changed
    backends without opening them, so the emulator may be stopped, and whether they open is known only
    when the instance's pause ends and its device is prepared, the file in place by then. The answer's
    `backends` says it: `alias`, `members` and `opened`, as the release's own resume found it. `true`:
    they opened and passed their self-check. `false`: they did not (`cause`, its code); the command ends
    `post_check_failed` with that cause, `failed_checks` naming `selfcheck`, the file in place, the hold
    handed back, the instance unavailable until its file, or a `config set`, names backends that open, and
    `next` the `config restore` of the file before (which gives the values that file names, not an
    instruction the change superseded). `null`: not known yet, for one of these reasons alone: the
    emulator does not run (`cause` `instance_not_running`) or its device is not recognized
    (`emulator_device_unrecognized`), another writer has the phone's input (`device_in_use`), the phone
    is asleep (`device_asleep`), the reconnect was deferred, or another party's pause stays; the command
    is done, `note` says so, and `change_back`, never in `next`, is that same
    `config restore`, for when they then do not open. Every other failure of the reconnect is `false`, so
    two are too that the backends before would meet as well: an emulator that does not run whose entry is
    bound by no discovery (its status is not read), and a phone that is not connected. A `release-hold` of
    the hold such a change kept, ended before its own release (a dropped instruction, below), opens them
    first and says and ends the same. **An emulator renumbered** (since 0.12.200; a changed
    `instance_index`, `instance_name` or `nemu_app_index`). The answer's `device` says the emulator the
    instance was on and the one it is on now: `alias`, `from` and `to` as the Runtime answered them
    ([runtime-interface.md](runtime-interface.md), "The emulator") and `same_name`. `true`: the hold is
    released as ever (`hold.release` lists in `selfchecks_failed` a reconnect that failed). `false` (so
    of an instance the start had left without an emulator, whose `from` has no name), or
    `null` when the Runtime's answer never came: the change is made and the command done, but the pause it
    set stays (`hold.kept` `true`), so that a person looks first whether that emulator is the one meant:
    `note` says so, `next` names the `release-hold` that ends the pause, and `change_back` is the `config
    restore` of the file before. An `op resume` that finds no Runtime running leaves the pause too:
    nobody said which emulator it is, the next start takes the file, and while none runs the command ends
    `runtime_not_running`, as the release of any hold does then, its `device` (`same_name` `null`) saying
    to look first all the same. Another party's pause stays as ever and is not the command's to keep. A
    number the vendor's tool does not report, or another entry has, is refused at the apply, the file put
    back and the pause handed back. **A fence** other backends do not remedy refuses the change
    (`instance_not_quiet` caused by `instance_resources_fenced`), the way back of a `config restore`
    too; when the backends in use cannot pass a self-check, or the emulator in use is gone, only a restart
    ends it, and the answer's
    `way_out` names it: `steps`, in order `down`, `config replace` of the file, which with no Runtime
    running only swaps it, and `up`, and a `note`. **The instructions** compared
    are those on the changed instance's own keys, the ones the file can drop or supersede: each that
    S0, recorded just before the apply is sent, holds must be in effect as it was. One of another
    instance or of no instance set or cleared meanwhile, and one set on the instance itself since, is
    no fault of the file's and fails nothing (nobody sets one while a Runtime is restarted, so the
    post-start check compares them all). One the file drops or supersedes (a `config set` of a
    key the file now names) ends the command `post_check_failed` with `failed_checks` naming
    `instructions` and `instructions` its `expected`, `actual` and `dropped` keys, the file applied
    and in place and the command's own hold kept (`next` its `release-hold`), as after a restart. The
    file's value of such a key is in use then: nothing is left to do unless the instruction is wanted
    again. Since 0.12.196 the answer has the way back to it beside `next`, never in it, since it is no
    step of the change: `optional_revert` `{config_set, note}`, `config_set` one `config set` of the
    dropped keys with the values the instructions had, `note` saying that it is optional and sets
    those old values over the file's. Dropped instructions on the instance's backends are in a `config
    set` of their own, `config_set_backends`, since the Runtime takes them with no other key; each of the
    two is there only when it has a key. With no hold to release there is no `next`.
    **Another party's pause with a deadline** (a takeover) on an instance a change needs quiet
    refuses the command before anything is held or swapped, `runtime_stop_failed` caused by
    `scheduling_pause_held_until_deadline` with the instance, the pause's reason and its deadline: an
    instance is given no other application or package under the hands of who holds it, and the
    Runtime is not restarted for it either. This is unlike the path with a restart, which every such
    file took until 0.12.190 and which borrows that pause. `next` names the way on: `handback` of the
    takeover whose hold it is, by whoever took the instance over (`handback <instance> --takeover
    <id>`; absent for another tool's hold, which ends at its deadline), then `config_replace`, the
    command again. The same two are named when the Runtime refuses the apply because the takeover is
    realtime (`instance_not_quiet` with `hold_reason`: `execution`, `display_layout` or
    `display_safe_area` changed), the file put back. Where that hold is `takeover.running_out`
    ([scheduling-pause.md](scheduling-pause.md), "A battle that runs out") the takeover was handed
    back already and there is none to hand back: `next` names `config_replace` alone, for once the
    battle is over or its deadline came, or sooner after a person resumed the application's
    scheduling. **Every other answer**, an instance
    added or removed so, `external_runners` (which the rows of "Changing one external runner" change
    without one), no change, a refusal and no answer among them, takes the path with a restart as
    "The Lab's rescue module" says it; the step `dry_run` carries the Runtime's answer, or its
    refusal and in `restart_keys` the keys it names.
    A refused apply is recorded, then the file put back, then the operation's own pause handed back;
    it ends with the refusal (`instance_not_quiet` among them: ask again once what kept it is over;
    a ladder or a startup package its pause holds back keeps nothing waiting), but one refused
    `unsupported_change` with nothing left held goes on to the restart in the same call. An apply
    with no answer leaves the file and the pause (`next` names `op resume`, which checks a file in
    use, and otherwise holds the instance again when nothing holds it and sends the apply once more).
    `undo` puts the file back before the apply is sent, or once no Runtime runs; while the Runtime
    runs on the new file, or the apply was sent, it is `change_applied`, `next` naming `op resume` of
    an unfinished operation and `config restore` of the kept file of an ended one.
  - **The base, looked at again** (Workflow #513 hot slice 1, since 0.12.196), of `instance add` on
    every path, `instance remove` and a change of one entry without a restart, in the command's own run
    and in `op resume`. Until the configuration is swapped in, the live file is looked at before each
    close, stage and swap: one that is no longer the file the candidate was composed from ends the
    operation `config_base_changed` (`path` the live file), so that another hand's change is never
    swapped over. That file stays as it is; a handset's binding file swapped in already is put back;
    the operation's own pauses are handed back (after a close, with no Runtime running, they stay,
    `next` naming `start` and `release_hold`; a close begun and not recorded done, the Runtime still
    answering, hands them back and names `start`, since that Runtime may go down yet; the watchdog
    starts none after a formal close, so `up` is a person's to run); nothing is unfinished:
    `instance add` and `instance remove` run again compose from the file as it is now, and the file of a `config replace` is to be
    made anew from it. A live file that cannot be read says nothing: the operation stays, for `op
    resume`.
    **A file put back by hand.** When the Runtime refuses the apply of one of these three and another
    hand put the file from before back already (`.prev-<ms>` copied over the live file; a first binding
    file taken away), that is the put-back: the operation ends with the refusal and nothing unfinished
    (before, `swap_not_reversed` at every `op resume`), the swap recorded `by_hand`. The candidate went
    with the file it replaced, so no restart follows even for `unsupported_change`; `next` then names
    the command again (`instance_add`, `instance_remove`, `config_replace` of the file given).
    **With no Runtime running**, `op resume` of one of these three whose apply got no answer reads the
    live files before it says done: the next start reads what is there. Another hand's configuration
    in place of the operation's, the one from before put back included, ends it `config_base_changed`
    (`path` the live file; for a handset whose binding file alone was changed, `bindings_changed`
    naming that one), nothing unfinished. That file stays; a handset's other file is put back as after
    a refused apply; a file neither the operation's nor the one from before is named by a related
    `swap_not_reversed` (`files`). The pause a removal or a change set on its instance waits for the
    next start, which restores it: `hold` says so (`reason`, `kept: true`), and `next` names `start`,
    then `release_hold`. Before, it answered done whatever file was there, and said nothing of that
    pause.
  - **What device drives an instance** (Workflow #479 INST-H, since 0.12.117). `instance device
    <alias> (--handset ios --device-key <key> [--device-group <name>] [--key-salt-env <NAME>] |
    --mumu-index <n> --touch-backend <b> --capture-backend <b>) [--application-id <id>]` changes
    the entry of an instance and nothing else: to a handset its discovery keys, endpoint,
    backends, `start_emulator` and adb members are taken out and `device` (and with a group
    `device_group` and `idle: {action: "none"}`) put at the place of the first; back to an
    emulator `device`, `device_group` and a group's `idle` are taken out and the index and the
    backends put at the place of the first; the `application_id`, the one given or the one its
    game declares for its server on the new system, in its place. Fix round 1: to a handset, the
    entry's own `idle` whose action is `stop_emulator` (an emulator's alone) is taken out too, and
    `changed` names the members taken out (`removed`) and those written (`written`), by name only.
    The explicit emulator form writes only the index and the two backends (and the application
    id): what else the emulator's entry had (`start_emulator`, adb members, another discovery key,
    its own `idle`) is not written back. **`instance device <alias> --restore`** (alone or with `--hot-only`; beside a
    device parameter or `--application-id` `conflicting`) puts the emulator's entry back as it
    was: the newest operation of the root's journals that made the instance a handset from an
    emulator (a `config_replace` with the input `instance_device` of `to` `handset`, its
    configuration swapped, not undone, whose kept copy `.prev-<ms>` holds an emulator's entry of
    the alias) gives that entry; its members only an emulator has, `device`, `device_group`,
    `idle` and `application_id` come back from it at their places, every other member of it as the
    entry holds it now, then the members the entry gained since but `device`, `device_group` and a
    group's `idle`; the binding row is taken out, and `changed` names `restored_from`, the
    operation. No such operation is `device_change_unrecorded` (`alias`); a copy that cannot be read
    or holds no entry of the alias `device_change_backup_unusable` (`alias`,
    `install_operation_id`, the copy's `path`); each refused before anything is written. When the
    entry was not changed between the two commands and the file was written by the module (its
    encoding), a change there and back by this form gives the file's bytes again. It needs a
    running Runtime: with none, `runtime_not_running` before
    anything is written (the run-time instructions it holds cannot be read). A `start_emulator`
    instruction of an instance made a handset is `instance_instruction_conflict` with `alias` and
    its `config_key`, before anything is held. **The run-time instructions** (fix round 1; `instance
    add` too, with a Runtime running): in the hold, after its pause and before the close, the
    running Runtime's `host.config_overrides` rows, when it holds any, are written whole to the
    private folder of the state root as `instructions.new-<ms>.part` and handed to the live build's
    check-config with the candidate configuration and its binding file (`--instructions`,
    [actingd-check-config.md](actingd-check-config.md)), which restores them over the candidate as
    a start restores them. An instruction a start would not restore as it was (dropped, or
    superseded by the new entry), the new instance's or any other instance's (a value that breaks
    the `instance` section's whole check drops every instance's), ends the operation refused
    `instance_instruction_conflict` (`alias`, `count`, one `caused_by` link per instruction with its
    `config_key` and `config_override_dropped` or `config_override_superseded`; never a value),
    the hold handed back, nothing closed and no live file changed; the parts are kept as every
    refused candidate's. A check-config that does not answer is `check_config_unanswered`, one
    that refuses or answers without `instructions` `config_refused_by_target`, each ending the same
    way. Workflow #515 CONFIG-PREFLIGHT: check-config then checks the configuration in effect over
    the restored instructions as a start checks what it records (each record and the manifest), so
    a file a start could not record is refused here, before the close, `config_refused_by_target`
    with check-config's refusal as its cause (a record list past its bound:
    `runtime_fact_record_list_too_large` with `fact_key`, `count` and `limit_count`), and not by a
    Runtime that no longer starts; the rescue module's `config replace` and `config restore` hand
    the instructions over the same way (the composites below). What this check cannot see: which
    instances a start binds by discovery (hence the `start_emulator` refusal above, by key); the
    command clears no instruction. An index another
    entry binds is `instance_invalid` as for `instance add`. The commit is `instance add`'s, the
    binding file's row written for a handset or taken out for an emulator (the file swapped first
    then), journal input `instance_device`, answer member `changed` (`to` `handset` or
    `emulator`), irreversible, the initiator recorded. After the start the hold's own pause of the
    instance is lifted while the hold's global pause holds every instance and the instance is
    paused `instance.device_changed` (step `pause_changed`, `from_hold`), so the release leaves it
    paused until a person resumes it; a pause of another party stays as it is. Workflow #479
    INST-HA (since 0.12.126): `--handset android --device-key <key> --touch-backend <b>
    --capture-backend <b> [--key-salt-env <NAME>]` makes it an Android handset: its discovery keys,
    endpoint, `start_emulator`, backends (and an `idle` of action `stop_emulator`) are taken out,
    the members only a device reached through adb has stay, and the two backends and `device`
    (`instance add`'s) are put at the place of the first; `changed` names the backends beside
    `device`; its binding as for `instance add`. Workflow #437 AG-2 (since 0.12.135; the
    coordinator's rulings of 12-05): `[--device-group <name>]` beside it as for an iOS handset,
    `device_group` and `idle: {action: "none"}` put after `device`, on the restart path wherever the
    Runtime takes no such change ("Between an emulator and a handset without a restart", below); since 0.12.198
    an application added beside an Android handset
    that runs alone puts that one in the group too ("The applications of one phone"). Back to an emulator, by `--restore` or by the explicit form, `device`,
    `device_group` and the group's `idle` are taken out as above. **A known gap** of the restart path
    (there is none without a restart, below): the operation is recorded finished before the instance's own
    pause is set; a process that ends between the two leaves the instance with the hold's pause
    alone, which `release-hold` lifts, so the instance runs unpaused on its new device. `instance
    add` has the same gap since INST-5 (its new instance then held by the hold's global pause
    alone), on its restart path for a Runtime that declares `runtime-client` below 21 (or whose
    manifest cannot be read) and for a handset; without a restart (Workflow #513 B1-2) the
    Runtime holds the new instance before any record of it, and there is no gap, nor on the
    restart path a dry run or an apply sends it back to (fix round 1: its entry starts paused, so
    the new Runtime holds the instance at its start).
  - **Between an emulator and a handset without a restart** (Workflow #513, since 0.12.201; the
    coordinator's rulings of 12-28, not the owner's words). `instance device`, `--restore` included, asks a
    running Runtime whose manifest declares `runtime-client` 46 or later for a dry run once check-config
    passed. Answered as the change of that one entry, it is applied without a restart; by default every other answer (a
    refusal, `unsupported_change` and `subsystems_changed` among them, a Runtime that does not know the
    request, none at all) takes the restart path above, unchanged, the step `dry_run` saying why
    (`restart_keys`). A Runtime that declares less is not asked, nor is an application moved from one phone to
    another.
    **Forbid a restart** (Workflow #518). `--hot-only` (MCP `hot_only: true`) applies to every
    `instance device` form, including `--restore`. An unchanged pair still needs no operation.
    Otherwise an absent or insufficient declaration refuses `interface_edge` with `edges`. Moving
    between handsets with a binding change refuses `config_refused_by_target` with `config_key`
    `device_binding`. Any dry run other than the requested alias and id's single change refuses
    `config_refused_by_target`, keeping the cause and the `dry_run` result, including `restart_keys`
    when supplied. Staged parts can remain; no hold, pause, live swap or restart follows these refusals.
    **The order.** The instance alone is held first, `instance.device_changed`, drained to `released`
    (a pause that is there already, another party's or that of an earlier change, stays and none is set; one
    with a deadline refuses the command with `waiting_for`, as "Not free now" says it); in that step the
    run-time instructions are checked as on the restart path. Then one `config_replace` journal (input
    `instance_device`) moves the two files, **the binding file first to a handset and last to an emulator**, the
    reverse of the restart path's order, so that a stop between the two leaves only a row no handset has,
    which check-config notes. Both swaps precede `apply_change`; the binding being removed is already gone
    when the Runtime reads the configuration. Each live file must still be the one read (`config_base_changed`,
    `bindings_changed`). When the phone was already bound or there was no row to remove, there is no
    binding swap. The journal's `instance_device.unchanged_bindings_sha256` then identifies the same
    bytes used to choose the row, or is explicitly null for a missing file. No key or serial is
    recorded. That version is checked before moving a file, on resume, before sending and at
    verification. A changed version or a missing reference in an older operation refuses
    `bindings_changed`; an interrupted move stays interrupted, with no write to the binding file
    and no release of the pause. The run-time instructions are checked again against the live pair
    before sending an apply, including on resume. **The pause stays**: nothing of the command ends it, a person's `resume <alias>` does,
    and opens the new device for the first time. It is no hold for `release-hold`, which would end every
    application's that waits so (`hold_not_owned`). The checks after the apply are those of a changed entry
    and `pauses`: an instance pause without a deadline still holds it (else `post_check_failed`;
    `next.pause_changed` if none, `device.due_at_unix_ms` if the pause expires).
    **The answer**: on success `runtime_restarted` says which path was taken; its absence does not
    establish a restart. `device` gives the alias, `from` and `to` when the Runtime answered them,
    `same_name` between two emulators alone, a note and the change back. When moving to a handset leaves
    an emulator running, the note says so: the Runtime no longer manages it. The pause
    `instance.device_changed` has `hold` `{reason, kept: true}` with `next.resume`; a different pause has
    `device.pause_reason`. On either path, `kept_members`
    `{members, note}`, those of `display_layout`, `display_safe_area` and `execution` the entry has: they may
    have been written for the screen before, the command changes none, and a person is to look at each.
    **Refused, stopped, undone.** A refused apply puts both files back, the last one swapped first, then hands
    back the pause this command set and no other; `next` names the command again (`instance_device`, a handset
    without its key), a takeover's `handback` or a fence's `selfcheck`, and `way_out` the restart that ends a
    fence no self-check can. By default `unsupported_change` goes on to the restart in the same call.
    With `--hot-only` the operation ends with its actual refusal, operation id and recovery evidence
    instead. An unanswered apply stays interrupted for `op resume` by id; neither outcome means that
    nothing was written. The journal keeps `inputs.instance_device.hot_only: true` so even after
    recovery any suggested device command retains `--hot-only`. No restart, start or whole-file
    restore is offered as a way forward or back in this mode. Where another
    hand's configuration is in place that has the change, or may have it, the pause stays instead, `device.note`
    saying so: the next start reads that file. **Recovery.** Before continuing a move, `op resume` reads
    `config.selection`. With the new file in use it restores the selected pair from the operation's parts
    if a put-back was interrupted, then checks it without resending. Only in the default mode does
    the exact old selection permit resending an unanswered apply.
    **With `--hot-only`**, the first pause, a replacement pause and the apply are each sent at
    most once. An unanswered pause or apply keeps the operation interrupted with its original
    error and id. Neither an empty queue nor a pause of the same reason is a receipt. A pause
    this operation takes is identified by the answering owner's epoch and the receipt's revision;
    a replacement with the same reason is not its own. While the Runtime runs, an unconfirmed
    pause blocks both continuation and undo, even before the apply step starts. A confirmed
    refusal of a replacement pause allows the operation's own files to be returned on resume.
    An apply that already started is never sent again: the old selection may precede a late
    success. The first send still requires revision 46 or later; a missing declaration cannot
    downgrade it. Before continuing the file swaps, even between them, a completed
    pause step is checked against live status. A takeover, an active lease, a withheld device or a
    pause not yet at `released` prevents the move. Status counts queued requests without their
    kinds. The Runtime judges them under the device's queue-order lock on apply: a startup package
    or ladder waiting behind the pause does not block it. Other requests for the instance refuse
    `instance_not_quiet`; the Lab returns the files and hands back only its own pause as above.
    Before the first apply (or a default-mode replay), a lifted pause is set again and drained first;
    only then are the selection, files and current instructions checked against the complete
    candidate. A device move can hand back only the pause it recorded taking, with its owner
    epoch and revision still current. A deadline or conflicting instruction prevents the send.
    A replay refusal is not proof the original
    failed: the selection is read again before any put-back. An absent or unrelated selection leaves the
    operation interrupted. With **no Runtime**, once the owner lock and process check prove it stopped,
    an unconfirmed move is never advanced: put the files back in reverse order, including before the first
    send, and refuse `runtime_not_running`. Another writer's version is never overwritten. No pause is
    lifted or asserted. Only the default mode offers `next.up`. After a person checks the instance
    and its pause, `next.instance_device` names the command to use, retaining `--hot-only` when given.
    A second stop during this return resumes the return unless a Runtime proves the new selection.
    `undo`
    puts both files back until the apply is sent, or once no Runtime runs; after that it is `change_applied`,
    `next` naming `op resume`, or of an ended operation the change back. `config replace` and `config restore` of
    a file that changes a `device` restart as before: they end their hold with the change.
- **Packs** (INST-4). Plan with the contract crate's own readers (`BundleIndex::validate`,
  `read_standard_pack_root`), the package interface edge, the delta per item and the
  Runtime-semantic rules (`pack_binding_broken`, `pack_maintenance_drift`, the caveat
  `pack_restart_needed`); place cold or hot in the reader's order, each item `.part` →
  `.old-<ms>` → in place; the register records game, source repository, commit, tag and the
  declared `package` range, never a digest (done; `instances_not_idle`, the instances staying
  paused; the caveat `pack_full_check_skipped`). `remove` renames the game root
  `packages\<game>.old-<ms>`; `restore` puts one pack operation's kept items back.
- **Fresh root** (INST-6; built by Workflow #453 S4, since 0.12.60; register, "Slice #453 S4"; the
  coordinator's rulings on board #453, not the owner's words). Only the Lab's rescue module serves
  it, as the row `new <new_root> --build <dir> [--new-state-root <dir>] [--mumu-root <dir>]
  [--lab-authoring true|false] [--mcp true|false] [--watchdog]`, so that the Lab's command line and
  its MCP server both have it. The positional is `new_root` and
  the state root's option is `--new-state-root` (parameter `new_state_root`), never `--state-root`:
  the module refuses a parameter named `root` or `state_root` on every row (the coordinator
  accepted the name after the review); the row declares every parameter. It is the one rescue
  row served without a located root: it acts on the root it names, not on the root of the program
  that runs it, so the release's own `actinglab.exe` (the Tools zip unpacked anywhere) and the
  Lab's MCP server run it before any root exists. Nothing is started; the vision and OCR models
  are not this row's (the vision root is placed by its own rescue row, never by a download).
  - **`--build`**: a release folder that verifies, read by the release reader as `release verify`
    reads it (both zips, `SHA256SUMS`, and `release-facts.json` in the folder when it is there;
    without it the answer carries the caveat `release_unconfirmed` as a `note` and the kept build
    is recorded `origin` `local_build`), its zips extracted into a new work folder that is left in
    place and named (`work_dir`); or a kept build folder (`runtime\BUILD-MANIFEST.json` in it,
    checked against its own manifests, its `release.json` taken with it). The build's Runtime
    member must carry the first configuration's template, `actingd.config.first.json`.
  - **The state root**: `--new-state-root`, else `<new_root>\state`, written absolute.
  - **Refused before anything is written** (`install_command_refused` of `install_new`, each its
    own token): a `new_root` that exists and is not an empty folder, `root_not_empty` (`path`; a
    root that holds an unfinished operation of `new` also names it, `install_operation_id`, and
    `next` the ways on); a state root that exists and is not an empty folder,
    `state_root_not_empty` (`path`); a `--build` that does not verify, the release reader's
    `release_check_failed` (`release_checks`, the reader's refusal as the cause, its `failures`
    beside), or for a kept build folder, a UI release or a build without the template
    `build_invalid` (`path`, `count` and `files` for files that differ); an empty `actingd-config`
    edge `I ∩ R` between the running installer and the build, `interface_edge` (`commit_sha`,
    `count`, the row in `edges`; "Interface checks"). A refusal that comes after the release
    reader unpacked a release folder (the edge, a UI release, a build without the template, a
    facts file or a manifest that cannot be read) names that work folder, `work_dir`, left in
    place (fix round 1); nothing under the new root or the state root is written.
  - **One journalled operation** of kind `new` (off row 7a″'s pass list, so no watchdog starts a
    Runtime on the root while it is unfinished; a watchdog never starts a root that never started),
    its initiator recorded, under `install\writer.lock`, its steps in this order: `copy_build` (the
    build's listed files and both manifests into `install\builds\<c>.new-<ms>.part`, with its
    `release.json`), `verify_tree` of that part, `place_build` (renamed `install\builds\<c>`), one
    `stage_file` and then one `swap_file` for every file of the kept build, both manifests included,
    into `tools\` and `runtime\` (all new, no `.old`), `verify_tree` of the live tree,
    `write_config`, `create_state_root`, `create_vision_root` (fix round 1, below) and
    `record_state` (`state.json` v1: the live build
    installed by this operation, the kept build with `origin` `release` or `local_build` and its
    tag, `packs: []`, the configuration's `config_sha256`). After the first write a failed step
    ends `install_operation_interrupted`, the journal and `current.json` kept. Since LAB-7
    (0.12.168): once the configuration is in place, `next` names `resume` and `undo`, the new root's
    own `<new_root>\tools\actinglab.exe op resume <id>` and `… undo <id>`; before it no row of the
    Lab finds the root (every row but `new` locates it from its configuration) and a second `new`
    into the folder is refused `root_not_empty`, so the answer names no command and carries
    `move_aside` in place of `next`: `folder` (the new root) and `note`, which says that the state
    root is created only after the configuration is written, that everything written so far into
    the new root is inside that folder (a release's work folder, which the answer names as
    `work_dir`, is apart from it), and to move it aside and run `new` again (the coordinator's decision: no
    Lab row is built for it, since nothing of an installation exists yet). A `root_not_empty`
    refusal of a root that holds such an unfinished operation answers the same way. `resume`
    continues each step by its postcondition;
    `undo` (the unfinished operation, or the last finished one, under the writer lock and the
    stopped rule: `owner_lock_held`, `runtime_running`, `processes_unreadable`) sets each written
    item aside from the last, `state.json.rolledback-<ms2>`, the vision root's folder as
    `vision.rolledback-<ms2>`, the state root's folder as
    `<folder>.rolledback-<ms2>` when the operation made it (one that was there, empty, stays),
    `actingd.config.json.rolledback-<ms2>` and the part `actingd.config.json.abandoned-<ms2>`, each
    program file `.rolledback-<ms2>`, each part `.abandoned-<ms2>`, the kept build
    `<c>.rolledback-<ms2>`: nothing is deleted, and the root's folder, its `install\` and the
    journal stay.
  - **The first configuration** comes from the template the Runtime member ships beside the
    example, `actingd.config.first.json` (the example is unchanged: CI starts the Runtime from it):
    the example's members, a composer-mode `policy` (no `catalog`) with one host and no instance,
    and `standard_packs.root` `packages`, relative to the configuration's folder, the new root.
    The host's `cpu_available_milli`, `gpu_available_milli` and `io_available_milli` are 1000
    each, the most a host may declare: the evaluator's placement check only asks that a task's own
    load fit them, and the performance controller overlays a host's responsiveness, third-party
    pressure and heavy-dispatch budget, never these. The command fills only `state_root`
    (absolute), `secret_fingerprint_salt` (32 bytes of the operating system's generator written
    as 64 lowercase hexadecimal digits; never printed, journalled, diffed, logged or answered),
    `lab_module_authoring` (`--lab-authoring`; absent: `true`) and `mumu_root` when
    `--mumu-root` is given; nothing in Tools names a configuration value. `write_config` writes it
    beside the live file as `actingd.config.json.new-<ms>.part` (a part an earlier attempt wrote
    is checked as it is, its salt kept), runs the new live build's check-config with
    `--install-root <new_root>` and renames it `actingd.config.json`; a refusal ends the operation
    refused, `config_refused_by_target` (`path` the part, check-config's outcome as the cause),
    the part kept, and (since LAB-7, the configuration not being written) `move_aside` in place
    of `next`, as above; a check-config that does not answer is
    `install_operation_interrupted` with `check_config_unanswered`.
  - **Not this command's** (Workflow #453 S11, [state-root-installation.md](state-root-installation.md)):
    `new` mints no installation identity (`install\identity.json`) and writes no state-root record
    (`installation.json`). It creates the state root's folder, empty, and writes `install\state.json`,
    which makes the root an installation root: its first start mints the identity and claims the
    state root.
  - **The empty vision root** (fix round 1; the coordinator's ruling of 11-14 after the review of
    `vision place`, not the owner's words). The rescue row that places a vision root refuses one
    that does not exist and never creates it, so `new` creates the vision root a start resolves by
    default, `<new_root>\vision` ([vision-model-folders.md](vision-model-folders.md), "Vision
    root": a `vision` section without `root`, a daemon run from an install root), empty, as the
    step `create_vision_root`, when the template's `vision` section names no `root` of its own (the
    shipped template has no `vision` section). It changes no start: a configuration without a
    `vision` section is never resolved against it, and with one, a missing root and an empty one
    are refused alike (`vision_root_unavailable`: the start lists `models\`, which neither holds).
  - **`--mcp false`** (since 0.12.195): the two MCP programs have no `stage_file` and no `swap_file`
    step, and `record_state` records it ("Without the MCP programs"). The kept build is whole.
  - **`--watchdog`**: after the operation ended and the writer lock is released, the rescue row
    `watchdog install` for the new root, last; it registers the task and starts nothing (a root
    that never started stays down, [runtime-watchdog.md](runtime-watchdog.md), row 3). Its report
    is the answer's `watchdog`; a registration that failed is the answer's top, the root's members
    beside it, and `next` names the row again.
  - **Its answer**: `install_command_done` (`install_new`, `install_operation_id`, `commit_sha`,
    `installation_changed: true`) with `operation_id`, `root`, `state_root`, `config_sha256`,
    `lab_options_enabled` (`["lab_module_authoring"]` or `[]`), `build` (`commit`, `origin`, `tag`,
    `source`), `check_config`, `work_dir` for a release folder, and `next` naming the rows that
    follow, each run by the new root's own `tools\actinglab.exe`: `place` (standard packs),
    `instance add` and `up`.
- **Lab options** (Alice, ruling 44, #421 comment 6380164338; INST-3 and INST-6). The CLI install
  asks for each Lab option (`lab_module_authoring`, `lab_module_debugging`) in the middle of
  `install new` when it runs interactively (its console is a terminal), with the labels of the
  UI installer's Lab page. Run non-interactively it installs with full permissions: every Lab
  option on, unless `--lab-authoring false` or `--lab-debugging false` names it off. Every option
  an installer command turns on is listed in its JSON result (`lab_options_enabled`). `config
  lab-options` changes them later through the candidate and a commit, and lists the same way.
  Updates keep the values a root has.
- **Lab options from the graphical wizard** (Workflow #429 A.4 h, R-15a, since 0.12.30). Each of
  `--lab-authoring` and `--lab-debugging` takes an explicit `true` or `false`, and a flag given
  decides its option as given, interactive or not; only an option no flag names is asked for or
  defaulted on. The graphical wizard (acsetup, which drives `install new` as a child process)
  **always** passes both, `--lab-authoring true|false` and `--lab-debugging true|false`, with the
  person's choice on its Lab page; it never leaves either out, so the non-interactive default
  (both on) never decides for it. It shows the result's `lab_options_enabled` to the person as
  the CLI returns it, neither recomputed nor filtered. Workflow #453 S4 built the command as the
  rescue row `new` ("Fresh root" above): it asks nothing and takes `--lab-authoring true|false`
  only, absent `true`; `lab_module_debugging` is retired ([lab-two-entries.md](lab-two-entries.md)
  §8.3) and `--lab-debugging` is refused as an unknown option, so a wizard passes
  `--lab-authoring` alone. No flag of an existing command changes.

## Conditional handset binding

`actinglab instance binding <alias> --expect <ticket> (--device-key <key> | --unbind)`
is the rescue operation for a single handset outside any device group. The
[device listing](device-binding.md#conditional-handset-binding) defines the ticket and
target. It requires the running owner of this installation, with `runtime-client` 51.
It never falls back to a restart, asks for a pause or releases one.

The Lab takes the installation writer lock before the binding writer guard. It checks the
reviewed versions and the actual registration again, including a confirmed absent file for
an unbound installation. It stages only the private file. A dry run checks that precise
candidate against the unchanged selection, settings and registration. The Runtime checks
again on apply. No other instance, group, backend or configuration member can change.
An outstanding lease, queue entry or unresolved resource on the affected device blocks
the change. The old device's video window cannot follow the new binding.

Success gives `alias`, `changed`, `applied` and `restart_required: false`. Selecting the
phone already bound answers `changed: false`, `applied: false` without a write. A journalled
change also has an `operation_id`; `request_id` and `correlation_id` identify the prepared
apply. The presence of those ids does not prove it was sent. A file swap alone is never a
successful apply.

**Journal.** The operation is a `config_replace` in `actingcommand.install-operation.v1`.
Its `inputs.instance_binding` records the instance identity and the comparison needed for
recovery, including the original request identifiers before submission. The journal stores
no binding row, device key, serial, salt or request body. It contains the private file's
`swap_file` and a distinct `apply_binding` step from the start. There is no configuration
swap or `apply_change`: both versions have the same configuration hash. A Lab that cannot
read the new step refuses to resume or undo this operation before running any step.
The unfinished marker continues to hold off a start as for any other `config_replace`, but for the
starts "Settling a change whose Runtime is gone" names.

**Recovery.** Read `op status <operation_id>`. Use `op resume <operation_id>` to reconcile
the original request; it never submits an apply. A still `planned` apply proves it was not
sent. Once the owner, registration and files are verified, recovery restores the original
file state, including absence, and reports `binding_not_submitted`. Once submission is
possible, a read of the old state alone cannot rule out a late apply while the owner it was sent
to answers. Require a unique `command.received` and its `command.validated` or `command.rejected`
with the original request and correlation. Check the effect, terminal identity, registration and
file versions.

- A validated apply with the intended registration and file completes the change. To
  reverse it, review a new comparison and issue a separate conditional change.
- A confirmed rejection with the original registration and this operation's file still
  in place permits returning that file. Keep the refusal and its cause.
- Missing or conflicting evidence, an unconfirmed owner or a file replaced by another
  writer leaves the change unresolved. Keep the original error and identifiers. Neither
  `op resume` nor `undo` may overwrite another writer's change or replay an uncertain apply.
  Since 0.12.205 another writer's file that the Runtime uses ends the operation, once the apply is
  answered or was never sent (`superseded`, below).

### Settling a change whose Runtime is gone

Since 0.12.205, of a conditional binding (one instance or a group) and of an addition or removal
with `--hot-only`. Another owner, or none, proves the one the request went to gone: nothing can
take the request any more, so `op resume` and `undo` always have an end to reach. Nothing is sent.

- **Another owner answers.** The terminal of the original request is looked up by its ids on the
  current connection and kept in the journal when there is one. Whatever it says, when there is
  none, and when that ledger cannot be read (`lookup_failed`, the failure, in the answer and the
  journal), the operation ends only where what this owner uses (the configuration, and the
  registration of every handset or of the instance) and the file are the same version. Both the
  candidate: the change is in effect, `applied: true`, also when the original request had been
  refused, since a start takes the files. Both the version before: it is not, and `op resume` ends
  refused, `binding_not_submitted` or the Runtime's refusal where either is certain, else
  `post_check_failed`. Any other pair stays interrupted and nothing is moved. `undo` of a change in
  effect is `change_applied`.
- **No Runtime runs** (no owner lock, no daemon under the root). What the journal holds decides:
  - **A recorded success**, received or found in the ledger: the change stays with its file,
    `applied: true`. It may have been in effect for days. `undo` is `change_applied`.
  - **A removal that was sent** and not refused stays as well, as the ordinary removal does: a Runtime
    that takes an instance out drops its pause, and the file from before would bring the application
    back without the pause a person set. `undo` is `change_applied`.
  - **A change another Runtime ran on since**, its file in place, stays too: that Runtime read the file and
    may have used it for days. So does one that was never sent, and one that was refused: what counts is
    that a Runtime ran on the file, not what the one asked said. `undo` is `change_applied`. Only a Runtime
    that was ready counts. It is an owner that the owner journal of the state root
    ([owner-journal.md](owner-journal.md)) holds after the one that was asked, or any owner of a journal
    begun anew since, and a start's log written since it opened (`actingd-*.log`, in the root, its
    `watchdog` folder and the console's log folder) holds actingd's `runtime_ready` line with its process
    id.
    - A start that took the state root and failed before it was ready does not count: the file may be why it
      failed. **Of a removal it may have dropped the application's pause already**: a start drops, for good,
      the pause of an application its file does not name, before it is ready. So where the file from before
      goes back in such a case (the removal never sent, or refused), the outcome notes the caveat
      `pause_may_be_dropped` (`names` the application): before the application may run, look whether its
      pause is still there, and set it again if not. Nothing else that goes back says so: there was no such
      start, or the change was an addition or a binding. That one was made is known by its records in the
      owner journal, more than an opening and a close, or by the line a start writes once it holds the state
      root (`actingd vendor_output`) in a start's log written since.
    - Neither does the epoch `ledger verify` and `state-root claim` open there without a Runtime, closed or
      cut off half way.
    - Neither does a Runtime nothing says was ready: one started by hand without such a log, or one whose
      log is gone.
    - When the journal cannot be read, or a log cannot and no other one says that a Runtime ran, none
      counts, and the answer and the operation's journal say why (`lookup_failed`).
  - **Anything else** goes back to the file from before, from whichever step, by `op resume` and by
    `undo`: a file in place is no proof that the change took effect. `op resume` ends refused,
    `binding_not_submitted` or the Runtime's refusal where either is certain, else
    `runtime_not_running`.
- **Another change put its own file there** while the operation was unfinished: a binding file (a direct
  `devices bind` or `devices unbind`), or the configuration of an addition or removal. Its file is neither
  version; with no Runtime also the one from before, beside a recorded success or a sent removal. With no
  Runtime, and with another owner that uses that file, the operation ends refused, `bindings_changed` or
  `config_base_changed` (`path`), by `op resume` and by `undo`: that file stays, and nothing is moved. So
  does a binding while the owner it went to uses that file, once nothing of the request can be on its way.
  That change usually holds this one as well (a direct bind rewrites one row of the file as it is), so the
  answer does not say whether this one is in effect: `applied`, and a binding's `changed`, are null, and
  the `note` says so; compare before asking for it anew. Of a sent removal the note adds that the
  application's pause may be gone. A conditional binding whose configuration another hand changed stays
  interrupted until the configuration is back as it was.

An undo that began and did not finish goes on by `op resume`. Where the change turns out to be in effect
since, because a Runtime was started by hand on the file still in place, `op resume` ends the operation
with the change in effect, and the undo's record goes.

**While the owner it went to answers**, `op resume` of an addition or removal with a recorded success no
longer waits for the other applications' pauses to be as they were when the apply was sent, and neither
does the return of one refused or never sent. A recorded success still does not end while what that owner
uses no longer compares with it: a setting changed since, or the pause of the new instance lifted.
`op resume` then answers `way_out {steps, note}`: `restart`, which goes on beside the operation with its
file (below), then `op resume`, which ends it under the new owner.

The answers say `settled_by`: `in_use`, `answered` (the recorded success), `kept` (the removal nobody
answered), `later_start` (another Runtime ran on the file since), `returned` or `superseded`, and say in
`note` what nobody could compare any more. `next.up` names the start of an addition or removal that
stays. An operation that had ended and was not retired yet keeps its recorded end.

**A start goes on** beside two states of these changes, their files all in place. The watchdog starts
a Runtime beside one that owes only its answer and beside one whose success is recorded, and names the
operation (`unsettled_operation`, [runtime-watchdog.md](runtime-watchdog.md)); `op resume` then settles
it as above. The Lab's `restart` goes on beside a recorded success alone and names it the same way.
`up` ends such a one first, as `op resume` does, and names it (`settled_operation` `{operation_id,
applied, settled_by, outcome}`, also where another change overtook it). For one that owes its answer,
`restart`, `up` and every other installer command refuse as for any unfinished operation: with no
Runtime, `op resume` first, then `up`.

## Conditional handset group binding

`instance group-binding` requires `runtime-client` 52. Use the
[group ticket and member list](device-binding.md#conditional-handset-group-binding)
for the exact named group, even a group of one. The private file and running registry must
already bind the whole group to one phone. The target must be a different, unused USB phone
of the same system. This operation cannot bind an unbound group or remove its bindings.

Under the same locks as [single binding](#conditional-handset-binding), the Lab rechecks the
ticket, all member ids in alias order and the destination. It stages one file with the same
row order, replacing only the selected group's bindings. A single dry run and at most one
apply cover the whole candidate. Both must match the
[group result](runtime-interface.md#conditional-handset-group-binding), including every
alias and id in order. No member can be busy, leased, queued or awaiting resource cleanup.
Old windows and the old phone's input authority cannot transfer. The configuration, original
member order, scheduling key, priorities, idle settings and pauses stay unchanged.

Success gives `device_group`, `members` (each `instance_alias` and `instance_id` in alias
order), `changed: true`, `applied: true` and `restart_required: false`. The journalled move
identifies one `operation_id`, `request_id` and `correlation_id`. The smallest member id links
the command to the scheduler's key. The caller must still confirm every member.

**Recovery.** The v1 `config_replace` journal contains one private `swap_file` and a distinct
`apply_group_binding` from the start. An older Lab cannot load it to perform an ordinary
`apply_change` or a single `apply_binding`. The journal's `inputs.instance_group_binding`
records identities and comparison digests but no ticket, device key, binding rows or request
body. Use `op status <operation_id>` and
`op resume <operation_id>`. Neither recovery nor undo sends a replacement request.

- To restore the old file, verify the original registration of **every** member and the
  operation's file versions. Require proof either that the apply never started or that the
  original request ended in a confirmed rejection.
- After submission, and while the original owner answers, require its unique received command and
  validated terminal, the corresponding selection and file versions and the complete adopted registry
  for success. Per-member `runtime.instance_bound` records are evidence of progress only. Restoring a
  committed group to its former phone requires a new reviewed group move.
- A missing answer, conflicting evidence, partial registration or outside edit cannot justify
  replay or overwriting another writer's file. Keep the original cause and both request
  identifiers. While unresolved, `next.resume` names only the original operation.
- Once the original owner is gone, settle it as
  [a single binding](#settling-a-change-whose-runtime-is-gone), by the whole registry.

## The Lab's rescue module (Workflow #434 LAB-3, since 0.12.48)

[lab-two-entries.md](lab-two-entries.md) §5 to §7; the rows of module `rescue` in
[lab-operations.json](lab-operations.json); register §1.287, "Slice LAB-3". The installer's code
moved from `apps/actingctl` to `crates/lab-rescue` (LAB-3). Since LAB-7 (0.12.168) deleted
`actingctl install`, which kept the face of the command forms above, the Lab's
rescue module (`actinglab <row>`, `actinglab serve --stdio`) is the one program that runs them,
with the rescue face. The rows that run the installer's commands:

| The installer's command | The rescue row |
|---|---|
| `install release verify` | `release verify <dir> [--facts <file>] [--expect-tag <tag>] [--expect-commit <hex>]` |
| `install release stage` | `release stage <dir> [--facts <file>] [--expect-tag <tag>] [--expect-commit <hex>] [--local-build]` |
| `install adopt` | `adopt [--mcp true\|false]` |
| `install update plan --preview` | `deploy <tag\|commit> --plan` |
| `install update apply --stop --hold --start` (with `release stage` of `--dir`) | `deploy <tag\|commit> [--dir <dir>] [--detach]`, the hold `lab-deploy-<ms>` |
| `install rollback plan`, `install rollback apply` | `rollback [--to <tag\|commit>] [--plan] [--detach]` |
| `install undo --operation <id>` | `undo <id>` |
| `install resume --operation <id>` | `op resume <id>` |
| `install status [--operation <id>] [--check-rollback]` | `op status [<id>] [--check-rollback] [--state-root-installation]` |
| `install leftovers` | `leftovers` |
| `install stop --hold <reason>` | `down [--reason <reason>]` |
| `install start` | `up` |
| `install release-hold --reason <reason>` | `release-hold <reason>` |
| `install guards --for stop\|start` | `guards --for stop\|start` |
| the composites of the module | `config replace <file> [--sha <sha256>]`, `config restore <backup> [--sha <sha256>]` (the kept file put back as `config replace` puts one; the installer's `install config restore` is not built), `instance add <alias> …`, `instance device <alias> …`, `instance binding <alias> …`, `instance group-binding <device_group> …`, `instance remove <alias>`, `place <bundle> [--sums <file>] [--facts <file>] [--plan]` (the installer's `install pack plan\|place` is not built), `new <new_root> --build <dir> …` |

The rescue face:

- **No root word.** It acts on the root of the `actinglab.exe` that runs it (`<root>\tools\`;
  LAB-7 keeps it there); `--root` and `--state-root` are refused as unknown arguments.
- **The initiator.** Every journal an operation of the module writes has `initiator` (§4.3 of the
  contract's words) from before its first step; an `undo` records its own initiator in the undo
  record; a resumed operation keeps the face its journal began with. `unlock` passes the initiator
  as actingd's `--actor`; an unlock that is not done also answers `released` and `owner_lock`, and one
  that got no report from actingd is `install_refusal` `unlock_unanswered` (#285 S2, since 0.12.205;
  [actingd-unlock-owner.md](actingd-unlock-owner.md), "Through the Lab").
- **No confirmation parameters.** `--plan <id>` for an apply, `--accept-ledger-one-way`,
  `--known-pause`, `--ack-guard`, `--ui-confirmed` and `--via` are refused
  (`actingctl_usage_invalid`, `argument_problem` `unknown`). `deploy`, `rollback`, `config replace`
  and `place` plan and apply in one call under the writer lock; `--plan` (a switch) answers the
  plan only. A one-way ledger edge is journalled `one_way: true` instead of acknowledged. `place`'s
  `--authorization` and `--enables` (Workflow #463 S3-2, since 0.12.64; "The authorization a
  placement names", below) are statements of the caller that the tool records, not confirmations
  it asks for.
- **Every pause is known.** A hold takes every pause it finds on an affected instance as known,
  keeps it and lists it; a global pause too is kept and listed (the `foreign_pauses` row notes it)
  and the stop goes on. The hold's reason is the module's `lab-<operation>-<unix ms>` unless the
  caller names one (`down --reason`; `deploy` takes none).
- **Only its own hold** (LAB-3 fix 1 and 2, lab-two-entries.md §5). A hold of the module never
  takes a pause it did not set: `down --reason <r>` with a reason an instance already shows refuses
  `hold_not_owned` (`hold_reason`, `aliases`) before anything is paused. What is the module's own
  comes from the operation's journal alone: the reason its pause step took and the instances that
  step paused (each pause the Runtime accepted, `drained`, and the instances its evidence record
  `own_pauses` shows paused with the reason, with the owner epoch and revisions as evidence).
  `release-hold <reason>` (the reason is required) hands back only a hold that a journal of the
  module in this root recorded in its pause step, and of it only the instances that step paused,
  each only while its pause shows that reason now, in whatever owner epoch the Runtime runs; any
  other reason (another party's, `alice-116-scheduler-stop` say) refuses `hold_not_owned` and
  nothing is resumed. No alias the step did not pause and no instance whose pause shows another
  reason is ever resumed; an instance the hold was to pause that shows its reason though the step
  did not pause it is left and named by the same refusal (`left`). Every composite that releases
  (`deploy`, `rollback`, `config replace`, `config restore`, `place`, and an automatic rollback's
  release) follows the same rule, and no answer's `next` names a `release-hold` of a hold the
  module does not own. A hold whose ownership the module cannot read (the reason does not parse,
  the root or its operations folder cannot be read) is left out of `next` all the same, and the
  answer says so (fix 3): the note `install_caveat_noted` of `install_release_hold` with
  `install_caveat` `hold_ownership_unconfirmed`, `hold_reason` when the reason parses, the read
  failure as its cause.
  Workflow #421 INST-5b: a global pause is the module's own only when the pause step of such a
  journal recorded it (`own_pauses.global`, only `instance add`'s does) and it shows the hold's
  reason now; in the owner epoch the step recorded, only at the revision it recorded, in a later
  one (the restore numbers it 1) by its reason. Every hand-back of the hold (`release-hold`, a
  composite's release, the hand-back after a refusal) resumes it first, by the owner epoch and
  revision the Runtime shows; no other global pause is ever touched.
- **Why the reason and the alias, not the revision** (fix 2). A changed owner epoch alone never
  denies the hand-back: the real Runtime's restore does not keep a pause's revision. Every start
  that is not installer-held (the installer's and the module's starts, which run the watchdog's
  manual start, the watchdog's own, a reboot's) restores each persisted pause at revision 1 with
  its reason (`crates/runtime-host/src/host/scheduling_pause.rs`, `restore_scheduling_pauses`);
  only an installer-held start (actingd's `--install-held`, which neither `actingctl install` nor
  the module passed, and which Workflow #434 LAB-6S4a deleted in 0.12.63) kept the pauses its
  transition restored; since 0.12.63 every start restores them so. So the module matches the reason
  and the alias across epochs, and resumes by the epoch and revision the running Runtime shows. A
  start of the module whose readiness was never seen (it timed out and was left running) or whose
  status could not be read therefore leaves no dead end.
- **No residue after a refusal.** A refusal after the module paused instances and before anything
  changed on disk (the pause step refused, the close did not complete, `place`'s instances not idle
  in time) hands its own pauses back at once by the rule above and says so: `hold` `kept: false`
  with the release's `resumed` and `left`; `kept` is false only because nothing of the operation's
  own stays paused. HOLD-WAIT: every pause of the module is a tool's hold
  ([scheduling-pause.md](scheduling-pause.md), "Two modes"), which stops no run; a run still in
  flight at the end of the drain (`install.stop.drain_timeout_ms`) and the grace fails that
  instance's pause, which the Runtime lifts, and the pause step refuses `runtime_stop_failed`
  (`alias`) caused by `scheduling_pause_drain_incomplete` (`count` the runs): `deploy`,
  `rollback`, `down`, `place`, `instance add`, `instance device`, `instance remove`, `config
  replace` and `config restore` end so before anything changed, the run goes on, and the operation
  runs again once it has ended (or after a person's `pause` of the instance, which the hold then
  keeps as a known pause). A hand-back that fails keeps the hold (`kept: true`), its failure a note. After
  a change on disk the hold stays (a failed start or post-check,
  `place`'s failed checks), with `kept: true`, `next` naming the ways out below (and `undo` where it
  applies); Workflow #515: a `config replace`, `config restore`, `instance add` or `instance
  device` whose new file does not start first returns to the file it replaced and hands the hold
  back when that start's checks pass, refused `config_rolled_back` ("The return to the replaced
  configuration"). `undo` keeps the
  record of the operation's pause step whole (`kept` beside it), so `release-hold <its reason>`
  after an undo still hands back the hold's global pause and each instance pause (before, the
  record was replaced and it answered `hold_not_owned`). A `release-hold` that finds no Runtime answering (or cannot read its status) refuses
  `runtime_not_running`, its hold kept: `kept: true`, `next` with `up` when none runs.
  INSTALL-BUSY: a release of the module's own hold (`release-hold`, the hand-back after a refusal)
  asks the hold's global pause and every instance as the installer's `release-hold` does and refuses by
  the same rule ("Formal stop, start and the hold", `release-hold`): `runtime_not_running` only
  when no Runtime answered, `instances_not_idle` for a busy device, `hold_release_refused` for
  another refusal of an answering Runtime, `kept: true` with `release` naming `resumed` and
  `unreleased`.
- **A placement's release owed** (C3, the coordinator's ruling of 12-08 on the Lab's gaps; fix
  round 1, the coordinator's ruling on its review). Once `place` has placed its items and its checks
  passed, its step `release_hold` hands back each instance its hold paused one at a time: an
  instance whose status shows a lease or a queued request is not asked until it shows neither (but
  for what waits behind that hold: "What waits behind the placement's own pause", below), and
  one whose resume the Runtime refuses (the instance, or the device it shares with another instance,
  is held by a run: `lease_queue_expired` after the Runtime's own wait) is asked again. Each round
  reads the status once and asks the instances due; 500 ms pass between one round and the next, and
  a refused ask itself takes the Runtime's own wait first, all within `install.hot.idle_wait_ms`. Two
  cases differ: a status read that finds no Runtime (no owner holds the state root's owner lock)
  ends the release `runtime_not_running` at once; a status read that fails while one runs (it holds
  the lock and does not answer) counts every instance not yet handed back as still owed, its failure
  the last refusal, and the wait goes on. An instance still owed then leaves the operation
  unfinished, never refused and never `runtime_not_running`: `install_operation_interrupted`, caused
  by `instances_not_idle` (`hold_reason`, `aliases` and `count` the instances owed, the last refusal
  below it); the step stays `started` with `unreleased` in its evidence (`op status --operation`
  shows it), the answer's step `place` names what was placed, checked and handed back, `hold`
  `kept: true` and `next` `resume` (`op resume <operation>`), which runs the release again. While
  only the release is owed the watchdog does not stand aside (row 7a″ passes such a placement as an
  unfinished `release_hold`; a placement whose items are not all placed and checked still holds a
  start back): a Runtime that stopped meanwhile is started by the watchdog as usual and restores
  the hold's pauses by their reason, and the release still waits for `op resume`; `restart`
  passes row 7a″ alike. `up` runs `install start`,
  which opens an operation of its own and so still refuses `operation_unfinished` until the
  placement ends, as every other write does.
  With no Runtime answering the release refuses `runtime_not_running` as before, its hold kept, and
  the answer's step `place` still names what was placed and checked.
- **What waits behind the placement's own pause** (PLACE-OWN-PAUSE). A routine request an instance
  pause holds back (a startup package, a recovery ladder) leaves the queue only once that pause is
  released, so neither wait of `place` waits for it: an instance with no lease and a queued request
  counts as idle before the first item, and is asked in the release, while the pause it shows is
  the placement's own (the hold's reason, on an instance its pause step paused) at stage
  `released`, once its status has shown no lease and no request more than before for 75 s without a
  break; a lease or one more request starts that time again (fix round 1). Under any other pause or
  none, and while the device is in its takeover cooldown or held for another instance's unconfirmed
  close (a person's request waits there too, and the status names no request's kind), a queued
  request counts as before.
  Why so long: the pause holds back no person's run, the status only counts the requests, and such a
  run read its whole package before it queued and compares nothing with the disk once it is granted,
  so one still queued when the items change would drive the device with the old package. Elsewhere
  too it can wait with no lease shown: while a capture without a lease (a frame, a Lab observation)
  holds the device's admission guard; while the Runtime has no business capacity; while performance
  control asks for the instance's suspension; and while its grant's records wait for a slow ledger,
  the lease shown only after them. It waits there at most 60 s before it is refused
  `lease_queue_expired` (the contract constant `DIRECT_TASK_RUN_CLAIM_WAIT_MS`, counted from once the
  two records of its queueing are written, so somewhat longer on a slow ledger), a routine request
  without a limit, so what is left after 75 quiet seconds, that limit and a margin of 15 s, is what
  the pause holds back. No configuration key moves that time. A placement that does not see it within
  `install.hot.idle_wait_ms` ends as any whose instances are not idle: refused before the first item
  with nothing placed, or its release owed.
- **A hand-back the Runtime answers by holding the instance again** (Workflow #453 S3, since
  0.12.60; register §1.365; the coordinator's ruling 4 on board #453). From 0.12.60 the Runtime
  answers the resume of an instance whose entry declares `start_paused` and that its start left
  unapplied (under the hold's pause) by lifting the hold's pause and holding the instance with
  `instance.added` ([scheduling-pause.md](scheduling-pause.md), "Pauses held at a first start"):
  `SchedulingResumed` with the new pause's revision and the self-check's `failure_code`
  `dispatch_paused_instance`. Every hand-back of the module's own hold (`release-hold`, a
  composite's release, the hand-back after a refusal) reads that answer: the instance is not
  among the release's `resumed` (so not in `release-hold`'s `count`, and its hand-back row says
  `resumed: false`) but in `held_again`, `[{alias, reason, revision}]` as S0 records a pause, the
  reason `instance.added` and the revision the Runtime answered: it stays paused as a newly added
  instance and waits for a person's resume. `held_again` is absent when no instance was held
  again, so every other release records and answers as before. No vocabulary word is added.
- **Ways out of a kept hold** (fix 2; since LAB-7, 0.12.168). Every answer of the module whose own
  pauses stay says `hold` `kept: true` and gives in `next` only ways out that work today, none
  naming another party's hold: `release_hold`, the module's own `release-hold <reason>`;
  `resume`, one Lab `resume <alias>` per instance the pause step paused that the running Runtime
  shows paused with the reason now (none when no status can be read); and (Workflow #421 INST-5b)
  `resume_global`, the Lab's `resume`, the core global resume, when the running Runtime shows the
  hold's own global pause. The Lab's core rows bind the Lab channel, and since LAB-6S1b (0.12.58)
  the Runtime no longer refuses a resume from the Lab's envelope (lab-two-entries.md §2.4).
  `instance add`'s `pause_added` (and `instance device`'s `pause_changed`) is the Lab's
  `pause <alias> --reason <reason>` with the operation's own pause reason. Before
  LAB-7, `next` named actingctl's forms instead (`actingctl_release_hold`, `actingctl_resume`,
  `actingctl_resume_global`).
- **Its own running image.** The module runs from `<root>\tools\actinglab.exe`, which an update
  replaces: the image of the process that plans (matched by its process id) is renamed aside as
  `actinglab-mcp.exe` is and runs on (`running.renamed_own` in the plan). Since 0.12.190
  (LAB-DECOUPLE) so is any other running `actinglab.exe` under the root (an MCP server's child or
  another CLI run), listed in `running.renamed_lab`: nothing has to be closed first. Until then it
  refused `running_image_blocks`.
- **Guards report.** Every row of "Guards" below is evaluated and none
  refuses: a row that fails or is not evaluated is noted with the warning `install_caveat_noted`,
  `install_caveat` `guard_failed` and the rows as `install_guards`, and the journal keeps the rows.
  A start waits for memory up to `install.start.memory_wait_ms` as before, then goes on and
  journals the row. The preconditions, the writer lock, an unfinished operation, the interface
  checks, the rollback gate and the checks of the inputs still refuse, and (#503 INST-DISK, since
  0.12.132) so does the state disk ("The state disk before a restart").
- **The composites** (operation kinds `config_replace` and `pack_place` are the module's own;
  `deploy` and `rollback` are an `update` and a `rollback` journal): `deploy <tag|commit>` stages
  (`--dir`, with its `release-facts.json` when present, or a kept build), plans, and with a Runtime
  running applies the composite update (stop with hold, apply, start and its checks), waits for the
  watchdog's `watchdog_alive` within `install.start.ready_timeout_ms` and releases the hold.
  Since 0.12.183 (the coordinator's ruling of 12-20), `deploy` with `--dir` does not read `--dir`
  when the target is kept already: `state.json` matches it as `deploy` without `--dir` does, and
  the kept build's folder holds both manifests (looked at for presence only). Its stage step then
  answers the kept build with `dir_read: false`, and the plan verifies that build. A broken
  archive in `--dir` then goes unreported, since it is not what is installed. A kept build whose
  folder or a manifest is gone is staged from `--dir` as before.
  `config replace <file>` checks the file with the live build's check-config (`--install-root`)
  before anything changes, then stops with hold, stages it as `actingd.config.json.new-<ms>.part`,
  swaps it in with the replaced file kept as `actingd.config.json.prev-<ms>`, starts, waits for
  `alive` and releases (the file's content is never printed, only its SHA-256); `config restore
  <prev>` does the same with a kept `.prev-<ms>`. Workflow #513 B1-4: a file that changes one
  instance's entry in what a running Runtime takes is applied without any of that ("Replacing the
  configuration without a restart", above). Workflow #515 CONFIG-PREFLIGHT: in the hold,
  after its pause and before the close, both hand the running Runtime's `host.config_overrides`
  rows, when it holds any, to the live build's check-config with the file (`--instructions`, as
  "What device drives an instance" says for `instance device`). Fix round 1: the file handed over
  is the one the command checked before the operation opened (`--config` names it, not its part,
  which the stage step copies only after the close), and only once it still holds the SHA-256 the
  command read it with (the stage step's `sha256`), checked right before; a file another hand
  changed since ends the command `build_invalid` naming it, before check-config is asked, the hold
  handed back, nothing closed and the live file unchanged. A file whose configuration in
  effect over them a start could not record ends the command `config_refused_by_target` with
  check-config's refusal as its cause (`runtime_fact_record_list_too_large` with `fact_key`,
  `count` and `limit_count` for a record list past its bound), the hold handed back, nothing
  closed and the live file unchanged; an instruction the file supersedes or that no longer fits
  refuses neither (the start drops it, and the post-start check's `instructions` row names it).
  Workflow #515 CATALOG-PREFLIGHT ("A composition refused as a whole" of
  [standard-pack-schedule.md](standard-pack-schedule.md)): with a Runtime running, a file whose
  check-config report gives the composition of the scheduler workbench's rules refused as a whole
  (`standard_pack_schedule` in composer mode, a problem `policy_catalog_compile_failed` naming no
  game) and that makes the composition worse ends `config replace`, `config restore` and the
  restart path of `instance add` and `instance device` `config_refused_by_target` naming the file,
  that problem its cause (`count` the instances composed, caused by the compiler's diagnostic with
  `actual_bytes` and `limit_bytes`, or `count` and `limit_count`), before anything is held,
  paused, closed, swapped or journalled: a Runtime started from it would keep the rules it has and
  never take the file's. Fix round 1 (the coordinator's ruling): only such a file has the live
  file judged, by the live build's check-config (`--install-root`) read the same way, and it makes
  the composition worse when the live file's composition is not refused as a whole, or when it
  binds an instance the live file does not (an alias its `policy.facts.instances` rows name, by
  `instance_id`, that no row of the live file names). So while the running composition is refused
  as a whole already, a file that binds no instance more goes through (an instance removed or
  moved to another device, a parameter changed, the same file put back: none makes it worse, and
  some mend it), and one that adds an instance is still refused. A live file check-config does
  not answer for, or refuses, counts as one whose composition is not refused, so the file is
  refused, check-config's failure a `note` of the refusal naming the live file
  (`check_config_unanswered`, or `config_refused_by_target` caused by check-config's refusal); a
  file whose rows cannot be read again counts as one that binds more, the read's failure a
  `note`. A file that composes goes through whatever the running Runtime's composition is (the
  way to mend one refused as a whole), and a problem of a game's own file refuses nothing here
  (check-config keeps it a note, and a start keeps that game's last good rules). Check-config
  itself still passes such a file;
  with no Runtime answering both swap the file
  alone, and (Workflow #453 S3, since 0.12.60; register §1.365) only after the stopped rule,
  under the writer lock and before the operation opens: an `actingcommand-actingd.exe` under the
  root refuses `runtime_running` (`path`, `pid`), the state root's owner lock held
  `owner_lock_held` (`path`), a probe that cannot decide `processes_unreadable`, nothing swapped
  (before, one status read decided, and a Runtime that was starting, which answers none yet,
  could have its file swapped under it), and the `resume` and `undo` of such an operation apply
  the rule again first ("Instances, the first slice", "While the Runtime is stopped");
  `place <bundle.zip>` checks the `package` edge
  first (of the zip's `interfaces.json` it reads `schema_version`, which must be
  `actingcommand.component-interfaces.v1`, and `speaks`, where, by the parse rules of
  [component-interfaces.md](component-interfaces.md), every value under any name must be a pair of
  integers `[min, max]` with `min <= max`, a malformed one making the declaration unreadable, and
  `package` must be named; it takes `speaks.package`. Other names are otherwise neither required
  nor checked, and other members such as `validated_with` are not read, so a bundle that declares
  `package` alone, as a resource repository's release does, is read (Workflow #451 PLACE-PKG,
  since 0.12.59; before it `place` asked a bundle for all six v1 interfaces, the rule of a
  Runtime's declaration, and refused every released bundle); a missing, unreadable or malformed
  file, a malformed value under any name of `speaks` included, or a declared maximum
  outside the running installer's `package` range, is `interface_edge` with the path of the file
  and the game), then plans with the contract crate's readers (the layout: the root files,
  `packs/<listed id>/…`, `tables/<listed id>.json`, from `package` 10 the notices directory
  `notices/` under the rules of [package-reference.md](package-reference.md), "Notices", and,
  from 0.12.59 (Workflow #451 LOAD-P), the loading templates directory `loading/<file>`, exactly
  the templates the zip's own `loading.json` declares, read with `parse_standard_pack_loading`:
  a `loading/` member the file does not declare, a deeper path and any `loading/` member of a zip
  without `loading.json` are refused `pack_invalid` naming the member, a declared template the zip
  lacks `pack_invalid` caused by `standard_pack_root_invalid` `loading_template_invalid` (`path`
  the missing member below the zip, the pointer of the target that reads it), a problem of the
  file itself as a root file's, and a pack named `loading` in any ASCII case beside the directory
  `loading_pack_name` (`path` `<zip>\bundle.json`, `package_id`), all before the hold; an installer
  before it refuses such a zip at its layout check, naming the first `loading/` member, before
  anything is paused or written), then, while a Runtime runs (without one: "`place` while the
  Runtime is stopped", below), holds
  the instances bound to the bundle's game (the game comes from the bundle; HOLD-WAIT: its pauses
  wait for the runs in flight on those instances to end, within `install.stop.drain_timeout_ms`
  and the Runtime's grace, and stop none: one still running then ends the placement refused at its
  pause step, `runtime_stop_failed` caused by `scheduling_pause_drain_incomplete`, with no file
  placed and the hold handed back), waits until they are
  idle (no lease and nothing queued but "What waits behind the placement's own pause", above),
  places each item `.part` → `.old-<ms>` → in place (step `pack_item`), checks the bundle
  again, runs `<root>\tools\actinglab.exe standard-pack check` on the placed game root and checks
  the composition ("The composition after a placement", below), releases and reads the schedule
  (a failed check ends it `post_check_failed` with the hold kept, `next` naming its
  `release_hold` and, since 0.12.145, the placement's `undo`, to take first: released alone, the
  instances would go on over the root that failed);
  the notices directory is one item (kind `notices`, Workflow
  #444 NOTICES-2), placed first and, when the zip no longer carries it, set aside as a root file
  is; the loading templates directory is one item (kind `loading`, `<game root>\loading`, Workflow
  #451 LOAD-P), placed after the packs and before the root files, so the templates are in place
  before the `loading.json` that declares them, and, when the zip no longer carries it, set aside
  as `loading.old-<ms>` as `loading.json` is (not when a pack of the bundle is named `loading`);
  from 0.12.60 (Workflow #455 G-R1, `package` 12) the goal declaration `goals.json` is a root file
  of the layout, placed last among the root files and, when the zip no longer carries it, set
  aside as `goals.json.old-<ms>` as the other root files the readers open are, and a zip that
  carries it declares a `package` maximum of 12 at least (`pack_invalid`, `goal_undeclared` at
  `<zip>\interfaces.json`, in the plan, as `notice_undeclared`); from 0.12.61 (Workflow #463 V1
  fix round 1, `package` 14) a zip whose packs' `control.json` declare `variables` declares a
  `package` maximum of 14 at least (`pack_invalid`, `variable_undeclared` at
  `<zip>\interfaces.json` with the first such pack's `package_id`, in the plan), and (fix round 3,
  `goals.json` version 2, the only version this build reads) a zip that carries `goals.json`
  declares 14 at least (`goal_undeclared`, as before at 12); from 0.12.92 (Workflow #455 RR1,
  `package` 28, [standard-pack-goal-tables.md](standard-pack-goal-tables.md)) `goals.json`, then of
  version 3, asks 28, and the tables of goals `goal-tables.json` is a root file placed after
  `schedule.json` and before `goals.json`, set aside as `goal-tables.json.old-<ms>` (after
  `goals.json`) when the zip no longer carries it, a zip that carries it declaring 28 at least
  (`pack_invalid`, `goal_tables_undeclared` at `<zip>\interfaces.json`, in the plan); from 0.12.68 (Workflow #477 PC-1,
  [pack-catalog.md](pack-catalog.md); fix round 1: a zip that carries it declares `package` 16,
  which an installer of 0.12.67 or earlier refuses at its `package` edge, and this `place` asks no
  revision of it) the package declaration `pack-catalog.json` is the last root file of the layout, placed with
  its SHA-256 as its item's digest and, when the zip no longer carries it, set aside as
  `pack-catalog.json.old-<ms>` as the other root files are; a zip whose `pack-catalog.json` is
  wrong in its business part against the zip's `bundle.json` and `schedule.json` is refused
  `pack_invalid` caused by `standard_pack_root_invalid` (the file's error at its pointer), in the
  plan, before the hold; `ui.json`, which `pack-catalog.json` replaced, is no root file of the
  layout any more: a zip that carries it is refused as a member no layout knows, and every
  placement sets an installed one aside as `ui.json.old-<ms>`; from 0.12.106 (#503 SPC-1, register
  §1.567; [standard-pack-schedule.md](standard-pack-schedule.md), "Outcome keys a rule names") a
  zip whose `schedule.json` names, in a member of any rule, held or not, a pool or a profile, an
  outcome key of a rule that the rule's pack does not declare (its `control.json`'s
  `entry_task_id`, that task's `resources/operations/<task>/task.json`, its `scheduling_outcome`
  mappings) is refused `pack_invalid` caused by `standard_pack_rule_outcome_undeclared` (`path` the
  zip's `schedule.json`, the member's `json_pointer`, `task_id` the rule, `package_id` its pack,
  `outcome_key`), in the plan, before the hold, by the policy crate's one comparison (from 0.12.112,
  Workflow #482 K1-C, then a rule's `feedback_stop` that names a key the pack's mapping declares
  `"uncertain": true` is refused the same way, caused by `standard_pack_rule_stop_uncertain` with
  the same values); since fix
  round 1 a pack of such a rule whose files do not say what it declares is refused there too,
  `pack_invalid` with `package_id`, `game` and `path` the file that does not say (the pack's
  directory without a `control.json`, its `control.json` when it is no JSON naming its entry task
  under `resources`, the entry task's document when it is missing, no JSON or holds a
  `scheduling_outcome` that does not read), before the hold; the plan reads these from the zip
  itself, a second reader beside the Runtime's metadata reader that `standard-pack check` runs,
  both through the contract crate's declaration; no interface revision moves; from 0.12.145 (D2,
  the coordinator's ruling of 12-08 on the Lab's gaps) the plan holds the variables the zip's packs
  declare (each `control.json`'s `variables`, read by the contract crate's reader against its
  `provides`; one that does not read counts none, its admission being the post check's) to each
  other and to the zip's `goals.json` by the contract crate's `judge_root_variables`: the first
  `variable_conflict` or `variable_out_of_limits` is `pack_invalid` caused by
  `standard_pack_root_invalid` (`path` the pack's `control.json` below the zip, its
  `json_pointer`, `game`, `package_id`), before the hold; `variable_cap_range`, which needs the
  execution kernel's reading of caps, is the post check's (`standard-pack check`, which refuses
  every problem of the root check of variables since that release);
  `alive [--wait]`
  is the watchdog's status of the root; `instance add <alias> …` (Workflow #421 INST-5, first
  slice; "Configuration, instances, packs and a fresh root", "Instances, the first slice") composes
  the candidate and commits it as `config replace` does, with the new instance paused after the
  start (step `pause_added`) before the release, and its hold's global pause kept across the
  restart until that release (INST-5b); with no Runtime answering (Workflow #453 S3) after the
  stopped rule, its new entry declaring `start_paused`, by the swap alone. `--detach` runs the
  module's own command again through the WMI start with the same initiator. The download stays
  outside.
- **The composition after a placement** (Workflow #453 S5, since 0.12.59; register §1.345; the
  coordinator's rulings of 11-13 on board #453, not the owner's words). The journal of `place`
  records, as the input `bound`, the instances the running Runtime's status binds to the bundle's
  game, paused or not (those its hold is chosen from). The row `composition` of its `post_check`
  reads the catalog the Runtime's latest evaluation ran under. When the game's `schedule.json`
  changes (placed, replaced or set aside) and `bound` is not empty, it compares rules digests
  (Workflow #453 S5b, since 0.12.73; register §1.474; the coordinator's rulings of 11-18 on board
  #453, not the owner's words). A catalog's hash carries the catalog version, the ledger's head
  when the workbench composes, so it cannot be had beforehand; the rules digest, by which the
  workbench decides whether a check activates a new generation (it stages one only when the digest
  changed), does not move with the version.
  - *Expected.* The checks run the live build's check-config of the live configuration with
    `--install-root <root>`, as without a Runtime, for the expected digest alone: its result is
    no row of these checks (fix round 1: a note of check-config that names the placed game and
    that the running Runtime goes on with, such as a table's column past its date by the system
    clock or a package's declaration that cannot be read, fails nothing here; the rows stay
    `rerun`, `standard_pack_check` and `composition`). Its preview
    `standard_pack_schedule.rules_digest` is the expected digest: the composition of the
    installation as placed by the same composer over the same inputs as the workbench's (every
    game of the configured instances, the daemon's own reading of the packages and the
    subsystems), but the catalog version, which the digest does not cover
    ([actingd-check-config.md](actingd-check-config.md)).
  - *The Runtime's.* The rules digest of the generation its latest evaluation ran under: the
    catalog it answers names a directory of its catalog store below the state root
    (`policy\catalogs\generations\<hex>`), published once under that hash and never written
    again, whose composition record `standard-packs.json` holds `rules_digest` (none for a
    generation the workbench did not compose). The rescue module reads the daemon's own layout:
    both take it from the contract crate's constants (`CATALOG_STORE_PATH`,
    `CATALOG_GENERATIONS_DIRECTORY`, `STANDARD_PACK_COMPOSITION_RECORD_FILE` and its schema). A
    record not found where the row looks gives no digest, so a layout that moved on one side only
    could make the row `fail` (the wait ends with no digest read) or `not_evaluated` (a record it
    cannot read), never a false `pass`.
  - *The outcomes.* `expected` is `unchanged` when the expected digest is the one of the
    generation read before the hold, else `new`. The row passes once the Runtime's digest is the
    expected one, reading again every 500 ms within `standard_packs.check_interval_ms` plus
    `install.hot.idle_wait_ms`: `pass` with `catalog_hash`, `catalog_before`, `expected` and
    `rules_digest`, and with `expected` `unchanged` also `schedule_changed_rules_unchanged`
    `true`, the file changed and the composition did not (a `schedule.json` whose only new rules
    name held packages, which are not composed), at the first read; `fail` when the wait ends
    first, with `catalog_hash` (the last read), `waited_ms`, `expected` and the three digests
    `rules_digest_before` (the generation read before the hold), `rules_digest_expected` and
    `rules_digest` (the last read). A catalog or a composition record that cannot be read is
    `not_evaluated` with the failure.
  - *No expected digest* (fix round 1; the coordinator's ruling of 11-18 on board #453). When
    check-config gives no digest the row says why, with `catalog_before`, `expected` `unknown`,
    `rules_digest_expected` `null` and the cause: `check_config`, the code of check-config's
    outcome, and `problems`, its preview's `standard_pack_schedule.problems` as they are (`null`
    without a preview), or, when check-config did not answer, `failure`
    (`check_config_unanswered` of the placement, with the child's `pid` and the deadline's key, or
    its cause). It **fails** only when the placed game is the cause: check-config's outcome
    names the game (its value `game`), or its preview's composition is refused and its problems
    name the game, each problem by its value `game`, judged as the row `check_config` judges them
    without a Runtime: a problem naming the game (then also in `composition_problems`); a problem
    naming no game, the composition refused as a whole, which composes the placed game too
    (`composition_refused`); a `rule_id_conflict` recorded on another game, which cannot tell
    whether the placed bundle caused it (`collisions`, `collision_cause` `not_told`). Anything
    else is **`not_evaluated`**, not a failed row, as a catalog that cannot be read is: another
    game's `schedule.json` refused (the preview as a whole then composes nothing, while the
    workbench falls back for that game alone and goes on), a check-config refused for a reason
    that names another game or none, one that did not answer, a configuration without `policy`.
    The operation then ends as its other rows say: with them passing, done, its hold released.
  - *check-config beside an activation* (C1, since 0.12.145; the coordinator's ruling of 12-08 on
    the Lab's gaps, as its fix round 1 settled it). check-config reads the ledger and then the
    State's active pointer without the daemon's lock; a generation the Runtime activates between
    the two reads is read again in check-config's own preview, which answers the new generation
    ([actingd-check-config.md](actingd-check-config.md)). The row knows no code of the Runtime's
    for it: an answer without a digest is judged as above.

  With `bound` empty it passes at its first read, `expected` `unchanged` and `bound` `[]`: the
  workbench reads only the games of configured instances (a game root no instance binds is never
  read), so no new composition comes. When the file does not change it passes at its first read,
  `expected` `unchanged`, as before. A journal without `bound` (an operation an earlier build
  began, resumed by this one) keeps the wait for a catalog other than the one read before the
  hold, reading again every 500 ms within the same time: `pass` with `expected` `new`, else
  `fail` with `waited_ms`. A catalog that cannot be read is `not_evaluated`, as before.

  #503 PLACE-R (Runtime 0.12.107, register §1.569; this command is unchanged): a placement that
  changes a package and not the composition is read by the Runtime after its scheduler workbench's
  next check (the check runs once per `standard_packs.check_interval_ms`; the remedy table is built
  again in the first evaluation after it that is not deferred), whatever this row
  answers: beside the declarations the workbench reads itself, the remedy table (a provider's
  parameters, their options and default) and the recognition maintenance packages' marks
  ([remedies.md](remedies.md) section 7.1). The row does not wait for that check, so the
  placement can answer before it.
- **`place --check`** (C2, since 0.12.145; the coordinator's ruling of 12-08 on the Lab's gaps;
  MCP `check`): only the checks of a bundle already in place. The plan is made as for a placement;
  one that changes something (an item `new`, `replace` or `retire`) is `actingctl_usage_invalid`
  (`unusable`, `<bundle>`, the bundle not being the one in place; `--check` until its fix round 1)
  beside the plan, and with `--plan` the switch is `conflicting`. Otherwise
  the checks after a placement run over the game root as it is, as the step `check` (`game`,
  `checks`, `failed`), with no writer lock, no journal, no hold and no write: `rerun`, answered by
  the plan itself, `standard_pack_check`, and with a Runtime `composition` (the catalog read now as
  `catalog_before`, the schedule taken as unchanged, so never `schedule_changed_rules_unchanged`),
  without one `check_config` and `composition` `not_evaluated`, as a placement while stopped. A
  failed row ends the command `post_check_failed` (`count`, `game`), the rows also as `checks`;
  else `install_command_done` with `installation_changed` false. Fix round 1: a row
  `not_evaluated` proves nothing, so either top then also notes the caveat `check_not_evaluated`
  (`game`, `count` and `names` those rows). The authorization is not read.
- **`place` while the Runtime is stopped** (Workflow #453 S6, since 0.12.59; register §1.345; the
  coordinator's rulings of 11-13 on board #453, not the owner's words; fix 1 after the
  independent review). With no Runtime answering, `place` no longer refuses
  `runtime_not_running`. The status read after its plan chooses this path: it answers "no
  Runtime" only while the state root's owner lock is not held, and a held lock whose Runtime does
  not answer (one starting, or one that does not answer) is `processes_unreadable` at that read,
  caused by the failed read, before anything is written. After its plan, which holds no running
  state (the same plan and `plan_id` as with a Runtime; `--plan` answers it as before), it takes
  the writer lock, refuses an unfinished operation, and applies the stopped rule the update
  applies after its close, before any file changes, and `install start` before it spawns (the
  update plan refuses by the same two tests): the state root's owner lock held refuses
  `owner_lock_held` (`path`), an `actingcommand-actingd.exe` running under the root
  `runtime_running` (`path`, `pid`), a probe that cannot decide `processes_unreadable`; each
  before anything is written, judged under the lock, so no watchdog tick starts a Runtime in
  between. After the status read, `owner_lock_held` here is a Runtime that took the lock since
  that read, and `runtime_running` an actingd under the root that holds no lock yet. It then
  opens one `pack_place` operation whose inputs say
  `cold: true` and `bound`, the instances the configuration binds to the bundle's game (the
  `instance_id` of each row of `policy.facts.instances` whose `game_id` is the game; none without
  a `policy`), and no `hold`, `known_pauses` or `instances`, without S0 or guards, with one
  `pack_item` step per item that changes and one `post_check`: no `pause`, no `release_hold`, and
  no item waits for idle instances (there is no Runtime to ask). Each item is placed as with a
  Runtime: `<dst>.new-<ms>.part`, the item in place renamed `<dst>.old-<ms>` and kept, the part
  renamed in, its content checked; nothing is deleted. The checks after the placement are `rerun`
  and `standard_pack_check` as with a Runtime, `check_config`, and `composition` `not_evaluated`
  with `runtime` `stopped`.
  - **`check_config`** runs the live build's check-config of the live configuration with
    `--install-root <root>`, as `config replace` checks a file, and judges two things. First,
    check-config's own result for the whole configuration: a configuration it refuses `fail` with
    its `answer`; one it does not answer within `install.child.check_config_timeout_ms` `fail`
    with `check_config_unanswered` (the child's `pid`, the key as `config_key`). Second, the
    placed game: check-config answers a problem of a game's root and a problem of a composition
    as a note beside `check_config_passed`, never as its result. Its outcome keeps at most 32
    links within 32 KiB and joins the composition's problems last, so those are cut first; its
    `report` beside the outcome is not cut. So the row judges the game from the report (fix 2)
    and from the outcome's notes, and fails on each of these, each in its own member:
    - the game's entry of `standard_packs.games` records a problem: its root's `problem`, or a
      table's `problem` or `expired_columns` (the entry, `game_root`);
    - a problem of `standard_pack_schedule.problems` names the game (`composition_problems`);
    - a problem of `standard_pack_schedule.problems` names no game: the composition is refused
      as a whole, which fails every placement whatever binds the game (`composition_refused`);
    - a `rule_id_conflict` of `standard_pack_schedule.problems` names another game: a collision
      across the games in use is recorded on the game whose name sorts later and names that game
      alone, so it cannot tell whether the placed bundle caused it (`collisions`, with
      `collision_cause` `not_told`); a file's own repeated id gives the same problem and fails
      the row alike;
    - a note of the outcome names the game (`game_notes`, fix 1), which also carries the one
      problem of the game the report does not: a `tables/` check-config could not list (the
      entry's `tables` then empty);
    - the outcome says its links were cut (`notes` `cut`, with `causes_total`) and the game's
      entry lists no table, so that one problem cannot be ruled out (`game_tables`
      `not_judged`). A cut outcome whose report lists a table of the game is judged from the
      report, and still says `notes` `cut`.

    Such a problem is of that game's root or its tables, which check-config reads below
    `standard_packs.root` whatever binds the game, or of a composition, which check-config
    previews only for the games of `policy.facts.instances`. With `bound` empty it did not
    preview the game's composition: the row says `composition` `not_previewed` beside `bound`
    `[]`, and its result is then check-config's result, the game's root and its tables, a
    composition refused as a whole and a collision. The row never judges the composition the
    Runtime will make.
  - **The composition is judged at a start**, by the Runtime's scheduler workbench, for the
    games of the configured instances only: a game no instance binds is not read until an
    instance bound to it is configured. So the answer's `next` names `composition_at_start`
    (`up`) when an instance is bound to the game (`bound` not empty), and
    `composition_at_start_once_bound` (`up`) when none is (fix 2): that game's composition is
    first judged at the first start after an instance is bound to it, not at the next start.
    A bundle that does not compose does not stop that start: the start reads and records
    every game root, a broken one never stopping it. At its check the workbench records a
    `schedule.json` the composer refuses once as `standard_pack_root_invalid`, and that game
    keeps the rules of its last good file in the catalog the Runtime had, or has no rules when it
    never had one (on a new root, none), the other games composed as they are; a broken game root
    (its `bundle.json` or another root file) keeps the catalog the Runtime had as it is until it
    is fixed, and on a new root, with no catalog yet, the Runtime runs with none.
  - **A failed row** ends the command `post_check_failed` (`count`, `game`), the items placed and
    the operation ended, its `post_check` step closed `done` with what it read (`game`, `checks`,
    `failed`) in the write that records the result, as Workflow #454 closes the post-start
    checks (from fix 1 also with a Runtime; before, the step stayed `started` with no evidence);
    no hold is kept, and `next` names `undo <operation>`, which reverses the items as for a
    placement with a Runtime (each placed item set aside as `.rolledback-<ms2>`, each kept one put
    back).
  - **Its `undo` and its `resume`** (an operation whose input `cold` is `true`) take the writer
    lock and then apply the same stopped rule before anything is moved, refusing as the placement
    does, as `install undo` or `install resume` (`owner_lock_held`, `runtime_running`,
    `processes_unreadable`); no status read comes first there, so a running Runtime is
    `owner_lock_held`. The `undo` and the `resume` of a placement begun with a Runtime are
    unchanged. The `undo` of a placement, with a Runtime or without one, asks for no
    authorization (Workflow #463 S3-2, since 0.12.64, does not change it): it restores the content
    the placement replaced, so a package the placement made leave scheduling is scheduled again,
    and no record says under which authorization. Since 0.12.69 (Workflow #463 S3-18) it says so
    before, in its answer and on record ("The packages the undo of a placement makes enter or
    leave scheduling", below), and still asks for none.

  The answer's steps are `plan` and `place`, with no `schedule`. While the operation is unfinished
  the watchdog stands aside (`pack_place` is off row 7a″'s pass list), so no Runtime starts on a
  half-placed game root; the next start reads the placed game root.
- **The packages a placement makes enter or leave scheduling** (Workflow #463 S3-1, since
  0.12.64; register §1.408; the coordinator's rulings on board #463, not the owner's words). A
  placement is the act that enables: once a game root is placed, the workbench composes it and
  dispatches every package a rule names and no hold keeps back. So the plan of `place` (its
  `--plan` answer and the answer's step `plan`) says which packages enter or leave scheduling,
  in its member `schedule_changes`, before anything is placed. It is read only: the plan
  document, the plan id, the items and every check are as before, and nothing a placement writes
  reads it.
  - **The classification.** The packages of the bundle's game are classified on the installed
    game root (`<standard_packs.root>\<game>` as it is: `bundle.json`, `pages.json`,
    `interrupts.json`, `navigation.json` and `display-layout.json` read as every reader reads
    them, the bundle's `maintenance` entries, and `schedule.json`; since fix round 2 each file
    read as readiness reads a game root's file, at most 32 MiB) and on the zip's root (the same
    files of the zip), each by the contract crate's own `standard_pack_maintenance_packages` and
    `classify_standard_pack_packages`, the functions readiness calls. A side is **composed** when
    its root holds a `schedule.json` that the contract crate's reader and the composer's own
    reference check (`validate_standard_pack_schedule_references`: every rule's and every held
    entry's package is a package of the root, every `server` a server of one) both take: the
    workbench leaves a game root without `schedule.json` out of its composition, and a game whose
    file its composer refuses keeps the rules of the active generation, which the plan does not
    read ([standard-pack-schedule.md](standard-pack-schedule.md), "Unload", "Last good rules").
  - **A package's part** on one side, `{state, reason?, reference?, roles?}`: `state` is
    `scheduled` (named by a rule and not held), `held` (with the entry's `reason` and, when
    written, its `reference`), `maintenance_role` (a role only), `unclassified` (in no set),
    `absent` (not listed by that root's `bundle.json`: a game's first root, a pack the zip no
    longer carries) or `unread` (below); on a root without `schedule.json` it is what the root
    files say (`maintenance_role` or `unclassified`). `roles`, present only when there is one,
    names the supporting parts the root files give it, in readiness's words (the vocabulary
    `readiness_role`, [standard-pack-schedule.md](standard-pack-schedule.md), "Readiness"), each
    found by calling `standard_pack_maintenance_packages` on the entries of one use, or on one
    list, alone, and (since fix round 3) the plan's own word `prerequisite`, which is not one of
    readiness's words: a layer of a prerequisite chain (below). The plan lists them in this
    order: `startup`, `return_home`, `recognition`, `standby` (the uses of its `bundle.json` `maintenance`
    entry), `features` (`pages.json`), `edge`, `chain` (the edges and the recovery chain of
    `navigation.json`), `handler`, `then_run` (the handlers and the `then.run` packages of
    `interrupts.json`), `prerequisite`. A package held or scheduled that has a role is `held` or
    `scheduled` with its `roles`; a package used only as a prerequisite keeps the state the
    classification gives it (`unclassified`, say) with the role `prerequisite`. Workflow #482 P
    (since 0.12.110): the classification, called with the prerequisites the side's packs name, sets
    such a package apart as `prerequisite`, which the plan's states do not split from
    `unclassified`: it stands `unclassified`, as before, and readiness's own word `prerequisite` is
    given by readiness's rule, not the plan's chains.
  - **The prerequisite chains** (since fix round 3). A pack's `control.json` may name, in
    `prerequisite_package_id`, the package the host runs as a layer of the pack's runs
    ([linear-steps.md](linear-steps.md), "Prerequisite packages"; the Lab's recorder writes it
    from `requires`). On each side, from each package that is scheduled or holds one of
    readiness's words, the plan follows that member as the host resolves it when a run is
    prepared: the member of the `control.json` in the package's directory that the side's
    registry (its `bundle.json`) gives, the package it names looked up in the same registry,
    then that package's own, at most three layers (the execution kernel's
    `MAX_PREREQUISITE_DEPTH`; the host refuses a fourth). Each layer reached holds the role
    `prerequisite`; a package that holds only that role starts no chain of its own. A layer the
    side's registry does not list, or one already in the chain, ends the chain and counts
    nothing: the host refuses that run at preparation, which is another check's refusal, and the
    plan says nothing of it; so does a `control.json` that is no JSON object or whose member is no
    string (the package's admission refuses it). In that case, and with a fourth layer, the host
    refuses the whole run while the plan still counts the package that starts the chain and the
    layers before its end as used, so the lists hold more than what runs, as for a root the
    composer would refuse (below). The installed side's `control.json` is read as
    its root files are (at most 32 MiB), the zip's from its member
    `packs/<directory>/control.json`. The rescue module does not link the host or the execution
    kernel, and the contract crate has no reader of the member, so the plan reads it itself, with
    the zip reader and the bounded file read it uses for the root files.
  - **`packages`**: each package whose part or pack content changes, or that one of the lists
    names, by package id, `{package_id, before, after, content?}`; `content` is the state of its
    pack item (`new`, `replace`, `unchanged`), absent for a pack the zip no longer carries (its
    folder stays in place; only `bundle.json` stops listing it).
  - **`enters`** lists the packages that, by the schedule, the root files and the prerequisite
    chains of the two sides, will be dispatched or used after the placement and were not before:
    the sorted package ids `scheduled` after and not before, or holding a role after that they
    did not hold before (`prerequisite` included), whichever root file or chain the role comes
    from. Only a composed side counts: on a side that is not composed, and on an installed side
    that could not be read, no package counts as scheduled or as holding a role, for `enters`,
    `leaves` and `content_only` alike. So a lifted hold enters; a package that becomes the
    prerequisite of a scheduled one enters, and the prerequisite of a held one does not; on a
    game's first root, and over an installed root without `schedule.json`, every package the zip
    schedules or gives a role enters; a zip without `schedule.json` makes nothing enter. A
    package of a server to which no instance is bound is listed like any other: binding an
    instance later needs no placement, so the authorization covers it now. The plan does not run
    the composer: a root the composer would refuse for another reason than the reader's and the
    reference check's (in its `read_game`: a member whose subsystem `requires` does not name, a
    subsystem this Runtime does not name, a member only the composer writes, a `limited` that is
    not `true` or sits on a maintenance rule, a realization, limited or fixed-value mark on a
    rule of a maintenance-role package, a timeline event that invalidates the application update
    fact; after it: a package another game's rules already name or an id two composed items
    share, `rule_id_conflict`, and the compile of the joined catalog) is counted as composed, so
    the lists then say more than will happen; for a game bound to an instance the placement's own
    post check fails in that case (the composer leaves out a game no instance is bound to, and the
    post check does not judge it), and a placement made while a Runtime runs keeps its hold. **`leaves`**: `scheduled` before
    and not after, a role it held before and does not after (so every package used before leaves
    when the zip carries no `schedule.json`, and a prerequisite leaves with the last package
    whose chain reached it), or no longer carried by the zip (also one never scheduled).
    **`content_only`**: a package the scheduler uses before and after in the same way and whose
    pack is replaced (one used only as a prerequisite too). A package may enter and leave at once
    (it loses its rule and gains a role). The plan of a bundle that changes nothing lists nothing
    in any of the four.
  - **`unread`**, present only when a side could not be read: `[{root, failure}]`, `root`
    `installed` or `bundle`, the failure as a warning (`{outcome}`). A file of the installed root
    that cannot be read, or one larger than the bound (`foreign_os_error`; `io_kind`
    `file_too_large` for the bound; since fix round 3 a pack's `control.json` too, one the pack's
    directory does not hold naming no prerequisite), or root files the reader refuses
    (`standard_pack_root_invalid` at the file, its problem and pointer) leave every package of
    that side `unread` without roles; a `schedule.json` that the reader or the composer's
    reference check refuses
    (`standard_pack_root_invalid` at that file, its problem and pointer; the plan itself checks
    neither side's) leaves each package of that side `unread` with its roles. The zip's side is
    unread only through its `schedule.json`: the plan refuses a zip whose other root files the
    reader refuses. An unread installed side counts nothing before, so every package scheduled
    or holding a role after enters, and `leaves` and `content_only` are not complete. With the
    zip's side unread the answer carries `packages` and `unread` and none of the three lists:
    what the scheduler uses after the placement is not known. Nothing is refused for it.
- **The authorization a placement names** (Workflow #463 S3-2, since 0.12.64; register §1.409;
  the coordinator's rulings on board #463, not the owner's words). The owner's rule is that
  nothing enters normal scheduling without her explicit authorization, and the placement is the
  act that enables. So a placement whose plan changes something names the authorization it acts
  under and, one by one, the packages it enables; `place --plan` and the placement of a plan
  that changes nothing (every item `unchanged`) need neither and read neither.
  - **The parameters.** `--authorization <reference>`: the reference of the authorization (a
    board comment's address, say), non-blank, at most 1024 bytes, no control character.
    `--enables <package_id>`, repeated: every package of the plan's `enters`, once each (since
    S3-1's fix round 3 also a package used only as a layer of the prerequisite chain of a
    package scheduled or holding one of readiness's words), and absent when nothing enters. There is no default, no variable and no
    switch that places without them.
  - **The checks**, after the plan and before the hold, any pause and any write, once for both
    paths (with a Runtime and while it is stopped), in this order, each refusal with `plan_id`
    and `game`: no `--authorization`, or a blank one, is `install_command_refused`
    `place_authorization_missing`; one longer than 1024 bytes or holding a control character
    `actingctl_usage_invalid` (`unusable`, `--authorization`); a plan that answers no `enters`
    (the zip's side unread: its `schedule.json` refused by the reader or the composer's reference
    check, so the plan carries `packages` and `unread` and none of the three lists)
    `place_enables_unknown`, the plan's `schedule_changes` beside the outcome, whose `unread` names
    the refusal (`standard_pack_root_invalid` at the file): the packages the placement would
    enable cannot be named. The plan alone decides this; the check reads only its answer. The
    zip's other root files are refused `pack_invalid` in the plan already; an installed game root
    that cannot be read refuses nothing, since a placement is how a broken root is repaired: it
    counts nothing before, so its `enters` are every package scheduled or holding a role after.
    Last, `--enables`, sorted, not exactly the plan's `enters` (a name missing, one too many, one
    given twice, or any when nothing enters) is `place_enables_mismatch`, the answer's `expected`
    (`enters`) and `given` (`--enables`), each sorted, beside the outcome. A caller without a
    reference learns that first.
  - **The record.** The `pack_place` journal's `inputs` gain `authorization` (the reference as
    given) and `enabled` (the sorted list of the packages the placement enables, `[]` when none),
    with a Runtime and without one; `op status <op>` shows them with the journal. A journal
    an earlier build began has neither member: it loads and is resumed and undone as before, and
    its authorization reads as not recorded, never as an empty one.
  - **What the tool does not do.** It records an authorization and grants none: it does not judge
    the reference, and never supplies one. `--enables` is the caller's statement that it knows
    which packages it is enabling; the plan's `enters` is what the tool holds it to. A plan that
    lists `enters` is not an authorization, and neither is a passed check.
- **The packages the undo of a placement makes enter or leave scheduling** (Workflow #463 S3-18,
  since 0.12.69; register §1.452; the coordinator's rulings on board #463, not the owner's
  words). The `undo` of a placement restores what the placement replaced, so a package the
  placement made leave scheduling (its rule removed, a hold added, a pack no longer carried) enters
  again, and one the placement made enter leaves. The owner's rule is that no tool lets a package
  enter scheduling by itself without the person seeing it; so the `undo` of a `pack_place`
  operation says what it changes of scheduling, before, in its answer and on record.
  - **The computation.** Before its first step (after the refusals it gives before it writes,
    and, for a placement begun while no Runtime ran, under the writer lock and after the stopped
    rule), the undo computes `schedule_changes` from the game root as it is to the game root as the
    undo leaves it, by the placement plan's own judgement ("The packages a placement makes enter
    or leave scheduling", above): the same classification of the same files, read as the plan
    reads the installed game root, the side after the undo reading at each place the undo changes
    what it leaves there, the kept `.old-<ms>` item that it puts back or nothing where it sets the
    placed item aside and puts nothing back, by the rules of its `pack_item` steps it reverses (the
    steps started or done; a place that holds neither the placed item nor nothing stays as it
    is). Nothing is reversed or moved for it: the side after the undo is read where its files are
    now. The game and its game root are those the operation's `post_check` step records.
  - **What it answers.** `schedule_changes` has the plan's members with the plan's meaning:
    `packages` (`before` is the game root as it is, `after` as the undo leaves it; `content` the
    state of what the undo does to the pack: `retire` for a pack it sets aside with nothing put
    back, `replace` for a kept pack put back over the placed one, `new` for a kept pack put back
    where nothing is), `enters`, `leaves`, `content_only`, and `unread`, whose `root` is
    `installed` (the game root as it is) or `undone` (as the undo leaves it). With the side after
    the undo unread there is no list: `packages` and `unread` only, as in the plan. So the undo of
    a placement that added two packs, each named by a rule, lists both in `leaves` and nothing in
    `enters`; the undo of one that removed a pack's rule or held it lists that pack in `enters`;
    the undo of one that only replaced a pack's content lists it in `content_only` alone.
  - **The warnings**, each a note link of the answer's outcome (`outcome.causes`, relation
    `note`; `install_caveat_noted` of `install_undo` with `game`), on the command line and through
    MCP alike, exit 0, never a refusal: `undo_enters_scheduling` when `enters` is not empty, its
    `names` those packages, sorted (the undo lets them enter scheduling, or take a supporting
    role, again); `undo_scheduling_unknown` when the side after the undo could not be read, so no
    list is answered, the failure of that side (`unread`'s `undone` entry) as its cause: what the
    undo changes of scheduling is not known. One cause per word. The undo goes on as before in
    both cases.
  - **Before: `--plan`.** The rescue module's `undo <op> --plan` (the row's switch `plan`), for a
    `pack_place` operation only (another kind is refused `actingctl_usage_invalid`, `unusable`,
    `--plan`, once its journal is loaded and before anything else of its undo is judged;
    the installer's own face, `actingctl install undo`'s until LAB-7, does not take the flag and
    refuses it as unknown), judges what the undo judges before its
    first write, the same refusals in the same order (for a placement begun while no Runtime ran,
    its stopped rule), but takes no writer lock and writes nothing, as no plan form does; then
    answers `install_command_done` of `install_undo` (`install_operation_id`,
    `installation_changed` `false`, the warnings above as notes) with `operation_id`, `reverses`
    (the steps the undo would reverse, in its order, each `{n, kind, target}`) and
    `schedule_changes`: the lists the undo, run next on the same root, answers.
  - **In the answer** of the undo done: `schedule_changes` as computed before its first step,
    beside `operation_id` and `kept`, and the warnings above as notes of its
    `install_command_done`.
  - **An undo run again after it stopped** (fix round 1). Once the undo record is written, the
    game root is half undone (the steps are reversed from the last, so a root file such as
    `schedule.json` is put back before the packs), and computed again the lists would no longer
    name what the undo lets enter. So nothing is computed again: an undo that goes on after it
    stopped answers the `schedule_changes` its undo record holds, `{enters, leaves}` (both `null`
    when they were not known), as `op status` shows it, and its warnings from it:
    `undo_enters_scheduling` naming the recorded `enters` when not empty, `undo_scheduling_unknown`
    when they are `null`, without a cause (the record keeps no failure; the first run's answer
    carried it). Its plan form answers the same, and so does `op resume` of an undo that ended its
    steps but whose `current.json` was not retired: its `schedule_changes` beside the outcome, the
    warnings as notes of the undo's own `install_command_done`, which `op resume` links `related`.
    An undo an earlier build began, whose record holds no `schedule_changes`, answers none and no
    warning. Only the undo's first run, and the plan form before it, compute.
  - **On record.** The journal's undo record gains `schedule_changes` `{enters, leaves}`, each the
    sorted list, both `null` when they were not known, written with the record when the undo
    starts (an undo that goes on after it stopped keeps the record it has, and answers it);
    `op status <op>` shows it with the journal. A record without it (the undo of another kind, or
    one an earlier build wrote) loads and is shown without it.
  - **What it does not do.** It asks for no authorization and records none: whether the undo of a
    placement must name an authorization, as the placement does, is the owner's to rule and is
    open. What the undo reverses, its order, its refusals, its writer lock and stopped rule, and
    the undo of every other kind of operation are unchanged.
- **What the placements enabled** (Workflow #463 S3-15a, since 0.12.69; register §1.451; the
  coordinator's rulings, not the owner's words). The one public read the rescue crate offers
  another module, beside its rows (`crate::rescue::placements_enabling`, used by `actinglab
  standard-pack status --installation`, [standard-pack-schedule.md](standard-pack-schedule.md),
  "The installation's part"): for an installation located as the module's rows locate one and a
  game root, first whether the game root is the installed one of its game (the configuration's
  `standard_packs.root`, a relative one against the root, and the game below it, as `place` finds
  one), else nothing more is read and the answer says so (`OtherRoot`, with the installed game root
  where the configuration names one); then every journal by the journal's own reader, which stays
  private and unchanged, and per package id the newest `pack_place` operation of that game that
  finished (`finished_at_unix_ms`) with every `pack_item` step `done`, was not undone (an `undo`
  record, begun or ended, excludes it) and not rolled back (a `rollback` record excludes it), and
  names the package in its input `enabled`: its `authorization` as given, its `initiator`, its
  `finished_at_unix_ms` and its operation id. A placement that ended before it placed an item (its
  instances not idle in time) has its items `planned` and does not count; one whose check after
  the placement failed placed them and counts. A journal an earlier build began names neither input
  and enables nothing here. A journal that cannot be read is named (`operations_unread`) and hides
  none of the others; the answer also counts the journals read. It writes nothing, starts nothing
  and asks no Runtime; a root it cannot resolve is `install_command_refused` `state_invalid`, a
  configuration it cannot read `config_unreadable`, an operations folder it cannot list that
  listing's failure, each of the operation `install_status`. No journal, no write and no row of the
  module changes. Fix round 1 (register §1.451, "Fix round 1"): the read is two calls, so that a
  caller can start other work between them (`standard-pack status` starts its `actingd suspended`
  there): `placements_enabling` checks the game root only, comparing it with the installed one as
  written, then resolved (by `diagnose`'s one comparison of two directories, `lab-ops`
  `diagnose::same_directory`), and answers `OtherRoot` or `Installed`; the journals are read by
  `Installed`'s `placements()`, which answers the listing's failure.
- **`vision manifest --provider cpu|directml` and `vision check`** (Workflow #453 S7, since
  0.12.60; register §1.355; [vision-model-folders.md](vision-model-folders.md), "The manifest";
  the coordinator's rulings on board #453, not the owner's words). Two read-only rows, `runtime`
  `offline`, `writes` false. `vision manifest` runs the live
  build's `actingd vision manifest --provider <p>` and answers its manifest as `report`
  (`install_command_done`, operation `install_vision_manifest`). `vision check` reads the root's
  configuration as every row does; then (fix 1, in this order), for each game root below the
  configured `standard_packs.root` (a relative one against the configuration's folder; each
  folder there that is no junction or link, whose name is UTF-8 and that holds `bundle.json`, by
  name; none when the root names none or it does not exist), the Tools' `<root>\tools\actinglab.exe
  --json standard-pack check --root <game root>`, as `place` runs it; then the live build's
  `actingd vision check --config <the root's configuration> --install-root <root>` with
  `--model <model_ref>` for each model those checks name, so that actingd computes the identity
  of their folders too. It joins the checks' `models`: `required_models`, each `{model_ref,
  model_sha256, games: [{game, packages}], present, identity_matches}`, by `model_ref` then
  `model_sha256`, judged against the folders actingd listed (fix 2: a name actingd lists
  `absent` is no folder, so not `present`). The answer holds actingd's
  `report`, `standard_packs {root, games, skipped}` and `required_models`; it is
  `install_command_done` (operation `install_vision_check`) when every manifest file is `ok` and
  every model matches, else `install_caveat_noted` with `install_caveat` `vision_incomplete` and
  `count`. **Nothing below the standard-pack root is skipped silently** (fix 1): every entry
  there that is not checked is named in `skipped`, `{name, why}` by name, `why` one of `link`
  (a junction or a symbolic link: the Runtime lists no game root through one, so the check does
  not check it either), `name_not_utf8` (a folder whose name is not UTF-8, named lossily: the
  Runtime lists none), `no_bundle` (a folder without `bundle.json`: it holds no pack a Runtime
  runs) and `not_a_folder` (a file). A game root whose `standard-pack check` fails keeps
  refusing the row, and the refusal names that root (`pack_invalid` with `game` and `path`).
  Every child runs within a bound of what it does and is ended there, never left running, as the
  row `emulators` ends its child: `actingd vision manifest` 30 s (it reads only what is compiled
  into it); each `standard-pack check` 300 s (it admits every package of one game root, each
  within 60 s); `actingd vision check` 160 s (fix 1: it hashes at most 512 MiB in all, the
  manifest's files included, each folder's file at most 256 MiB; 512 MiB at 4 MiB/s is 128 s,
  and 32 s is the process's start and its listing). The row `vision check` also has a limit in
  all (fix 1): its children's bounds add up to 160 s and 300 s per game root, and the row runs at
  most 900 s, the default of `install.child.check_config_timeout_ms`, the longest `place` waits
  for one such check: a row that only reads does not keep a person or an installer waiting longer
  in all than the installer waits for one check of one game root. Each child runs within its own
  bound or what is left of the 900 s, whichever is less. A refusal for a child ended at a bound
  has `timeout_ms` and no cause: the child's own bound, or 900000 when the row's limit ran out
  first; a child that would start with nothing of the limit left is not started and refused the
  same way. Refusals: `vision_report_unanswered` (fix 1) when actingd gives no usable report
  (`vision manifest`: every failure of the row, which resolves no root; `vision check`: actingd
  printed no report, refused with no stage, which is every refusal but those below (its
  installation check or slot lock, `--install-root`, its command line, among them more than 64
  models the packs need or a model name no folder may have, its own registry), printed one
  without its lists, did not run, or was ended), its outcome or the child's failure as the cause;
  `vision_root_unresolved` (of these two rows only `vision check`, and `vision place` below; fix 2:
  decided by the stage actingd names, not by what its refusal is not) when actingd refused at a
  stage, which it names only where it loads the configuration (`config_load`), assembles its
  `vision` section (`config_assemble`) and resolves
  the vision root (`config_vision`): its outcome, for example `vision_root_unavailable`, as the
  cause;
  `config_unreadable` for a `standard_packs.root` that cannot be listed or a `bundle.json` whose
  kind cannot be read; `pack_invalid` (`game`, `path`) for a game root whose check gives no
  models. Nothing is written, downloaded or placed; placing the files is `vision place`'s (below).
- **`vision place --from <dir>`** (Workflow #453 S9, since 0.12.60; register §1.367;
  [vision-model-folders.md](vision-model-folders.md), "Placing a vision root from a folder"; the
  coordinator's rulings on board #453, not the owner's words). A row of this module only
  (`writes` true, `runtime` `offline`). It fetches
  nothing and names no address.
  - **Which files, and where.** The live build's `actingd vision check --config <the root's
    configuration> --install-root <root>` (as `vision check` runs it, without `--model`, within its
    160 s and ended there) resolves the configured vision root and its provider as a start does,
    and answers every file of that provider's manifest with its size, SHA-256 and state there; the
    files whose state is not `ok` (`missing`, `sha256_mismatch`, `unreadable`) are the ones to
    place. A `directml` configuration's manifest holds every file of the `cpu` one and DirectML's
    own, so a configuration that can fall back to the CPU (`gpu_fallback` `cpu`) gets what both
    need; one without a `vision` section, or of `cuda`, has no manifest. The module links no vision
    crate. A refusal of actingd at a stage is `vision_root_unresolved` (a vision root that does not
    exist yet included: actingd resolves it as a start does, so its folder must exist), any other
    failure `vision_report_unanswered`, as for `vision check`; both before anything is written.
    **The row never creates the vision root** (the coordinator's ruling on board #453): to create
    it, it would have to resolve the configured root itself, repeating actingd's resolution, or
    write before it holds the writer lock; the slice that builds a fresh root creates the folder.
    **A file in its place that cannot be read** (`unreadable`) is treated as one that differs (the
    same ruling): renamed aside under its kept name `<dst>.old-<ms>` and replaced. When that rename
    itself fails (another process holds the file), the step fails after the earlier steps wrote:
    the command ends `install_operation_interrupted` with the OS failure as its cause, and the
    operation is unfinished, so `op resume` (once the file is free) finishes it and `undo` reverses
    what it placed.
  - **`--from`** is laid out as a vision root: each file at its `vision_root_path` below it. Before
    anything is written, each file to place is read from it and compared with its pin, its size
    and then its SHA-256: one missing, of another size or another SHA-256, or unreadable refuses the
    whole command `vision_source_invalid` with its `path` (the answer's `source` names its place,
    its state and its pin; an OS failure is the cause); a `--from` that is no folder is refused the
    same way. A file below `--from` that the manifest does not name is neither read nor copied; the
    answer's `ignored` counts them. Every file of this build's manifest is pinned, its license
    files too (S7, "The manifest"); a report that names a file without a size and a SHA-256 is
    `vision_report_unanswered`, so no file is ever copied unverified.
  - **While stopped.** Then, under the writer lock, with no operation unfinished, the stopped rule
    of the update path (as `place` applies it while no Runtime answers: `owner_lock_held`
    (`path`), `runtime_running` (`path`, `pid`), `processes_unreadable`), before anything is
    written. **The files to place are taken again under the lock**, each manifest file of the
    vision root compared with its pin as actingd compares it (its size, then its SHA-256): another
    run that placed them while this one waited for the lock leaves none, and the answer is then a
    complete root's (no operation opened, so no `undo` of this run could set aside what the other
    placed); a file found wrong only then is verified below `--from` first, as above.
  - **The operation** (kind `vision_place`; off row 7a″'s pass list, so the watchdog stands aside
    while it is unfinished): its inputs `commit`, `provider`, `vision_root`, `from`, `ignored` and
    `config_sha256`; no plan, no S0, no guards; one `vision_file` step per file to place, in the
    manifest's order (the file copied from `--from` to `<dst>.new-<ms>.part` and checked, a file in
    its place renamed `<dst>.old-<ms>` and kept, the part renamed in and checked again), then
    `post_check`, the same `actingd vision check`: one row `vision_check`, passed when every
    manifest file is `ok`, every manifest model's identity matches and the vision root is the one
    placed into. Done is `install_command_done` (`install_operation_id`, `installation_changed`
    true) with `provider`, `vision_root`, `from`, `ignored`, `placed` (each step's evidence: the
    place, the file and the kept names), `checks` and `next` (`undo`). A failed row ends the
    command `post_check_failed` (`count`), its step closed with what it read, the files placed and
    `next` naming `undo`. A step that fails after a change on disk is
    `install_operation_interrupted`; a copy or a placed file that does not hold its pin is its
    cause as `vision_source_invalid` (`path` that file).
  - **A complete root** answers `install_command_done` with `installation_changed` false,
    `placed` `[]` and actingd's `report` (as actingd read the root before the lock), and opens no
    operation.
  - **`resume` and `undo`** (`op resume`, `undo`) take the writer lock and apply the stopped rule
    again before anything is moved. A crash between the two renames of a step leaves the file of
    before renamed `.old-<ms>` and the part waiting: `resume` renames the part in, `undo` renames
    the `.old-<ms>` back. `undo` sets each placed file that holds its pin aside as
    `.rolledback-<ms2>`, puts a kept `.old-<ms>` back and sets a part left behind aside as
    `.abandoned-<ms2>`. Nothing is deleted, and no file the manifest does not name and no other
    folder under `models\` is touched. `leftovers` lists no item of a vision root, as it lists
    none of a game root.
  - **A configuration without a `vision` section** (since 0.12.205), as a fresh root's: `vision
    place --from <dir> --provider cpu|directml [--directml-device <identity>]` places the files and
    writes the section, in the one operation.
    - The files are those of the live build's `actingd vision manifest --provider <provider>`
      (within its 30 s), compared here with what the default vision root `<root>\vision` holds; the
      row creates that folder when it is not there (only here: nothing configured is resolved).
      Files a person put there already are only checked, `--from` may name that folder itself, and a
      complete one still gets its section.
    - **`directml` names its adapter**, which its section must
      ([actingd-check-config.md](actingd-check-config.md), "DirectML"). Without
      `--directml-device` the one adapter a section can name on this machine is taken (`--adapters`,
      [vision-model-folders.md](vision-model-folders.md), "The manifest"); with none or several the
      row is `actingctl_usage_invalid` of `--directml-device` (`required`; `unusable` for one given
      that no section can name), the answer's `adapters` listing them, before anything is written.
      `gpu_fallback` is not written, so it is `cpu`.
    - After the files, the step `vision_config`: the configuration with the section, every other
      member as it was, written beside the live file, passed by the live build's check-config
      (`--install-root <root>`), the version from before copied to `actingd.config.json.prev-<ms>`,
      and the live file replaced in one rename, so that its path never goes without a whole file;
      then `post_check`. The answer's `config` is `{path, section, config_sha256, backup}`.
    - **A file laid out by hand is laid out anew, whole**: two spaces a level, one member or item a
      line, no byte order mark, a number or an escape in its usual spelling. Every value, the order of
      the members and the line ends stay; the version from before is kept byte for byte. A
      configuration `new` wrote has that layout already.
    - **The kept versions hold the salt, and a person deletes them.** `.prev-<ms>`,
      `.rolledback-<ms2>` and `.abandoned-<ms2>` beside the configuration are whole versions of it,
      `secret_fingerprint_salt` included; no row and no update ever deletes one (`undo` needs
      `.prev-<ms>`, so delete that one once no undo is wanted). Each is made with the
      access control list the configuration itself has, not the folder's, and so is the version put in
      its place: none is open to more than the configuration was.
    - **All or nothing.** A check-config that refuses it (`config_refused_by_target`) or does not
      answer (`check_config_unanswered`), a live file another hand changed meanwhile
      (`config_base_changed`; looked at again after check-config and right before the rename, so that
      it is never written over) and a failed `post_check` (`post_check_failed`) take everything back
      without being asked: the version from before over the configuration, then every placed file set
      aside, a replaced one in its place. The operation ends refused, the answer `taken_back` `true`
      with `kept` (the paths set aside) and no `next`. One stopped on the way goes on taking back
      under `op resume`, and never ends as done. A step the machine fails (a full disk, a file held
      open) leaves the operation unfinished as above, the configuration whole.
    - **But never from under another hand's section.** A configuration another hand changed once the
      section was in, or that another hand gave a `vision` section before, may name the placed files:
      then nothing is taken back and nothing moved, and the operation stays unfinished,
      `install_operation_interrupted` caused by `config_base_changed` (`path`), what else was found
      (`post_check_failed`) its related link, with `taken_back` `false` and `next` naming `op resume`.
      Put the file right (the operation's version again, or the one from before), then `op resume`.
    - `undo` puts the version from before back over the configuration, the operation's own kept as
      `.rolledback-<ms2>`, before it sets the files aside. With such a configuration of another hand
      it is refused `config_base_changed`, and with the kept version gone `build_invalid`, nothing
      moved.
    - With a `vision` section already, both options only have to agree with it (`unusable` when one
      does not, the answer's `provider` the section's); nothing else of the row changes. Without
      `--provider`, a configuration without the section is refused as above, `next` the same row with
      each provider (`cpu`, `directml`).
  - Until 0.12.62 it fell under the operating rule that kept the module's rows off the production
    root ("Journals across versions" below).
- **The external runners of a configuration** (External runners E2, since 0.12.190;
  [runtime-config.md](runtime-config.md), "External runners"). Two rows, `writes` false, `runtime`
  `optional`: they answer the same with a Runtime running and with none, but for what only a
  running one knows.
  - **Which configuration.** The root's own file as it is now, or, with `--config <file>`, a
    candidate that is not swapped in (as `devices bind --config`,
    [device-binding.md](device-binding.md)): an installer lists and checks one before the first
    start. With it no install root is needed and no Runtime is asked. The section is read as a
    start reads it. A file that cannot be read or decoded, or whose section a start would refuse
    (`config_value_invalid`, `config_key` `external_runners` beside it), is `config_unreadable`
    (`path`) with that failure as its cause. A file that registers no runner answers an empty
    list, never an error.
  - **`config` `{path, sha256, in_effect}`**, in both answers: the file read and its SHA-256
    (`sha256:<hex>`). **`in_effect`** says whether it is the file the running Runtime uses (its
    SHA-256 against the `config_sha256` of `config.selection`): `yes`; `no` (another file, or this
    one as it was before a change); `runtime_stopped` (no Runtime runs; its next start reads the
    root's file); `unknown` (a Runtime runs and what it uses could not be read, `warnings` saying
    why, or it records none); `not_applicable` (`--config`). Each runner's row repeats it.
  - **`external-runner`** answers `runners`, one row per runner in identifier order: `runner`,
    `in_effect`, `program`, `program_sha256_written`, `device_access`, `max_ms`, `files` (how many
    entries `files` has), `files_sha256_written` (how many of them write a SHA-256) and `last_run`,
    the newest run that carries its tag, `{request_id, instance_id, device_access, state,
    first_fact_unix_ms, terminal_unix_ms, failure_code}`, or `null`. The runs are asked of a
    running Runtime only (`QueryRuns`), those of the last seven days, newest first, at most 500;
    `runs` `{since_unix_ms, examined, complete}` says how far they were read (`complete` `false`: a
    runner without a run here may have an older one in that week), `null` when none were asked or
    they could not be read. A run refused before its external step began carries no tag.
  - **`external-runner check [<runner>]`** answers `ok` and `runners`, each `{runner, in_effect,
    ok, files}`, **every file** of it: `file` its place (0 the program, n the n-th entry of
    `files`), `path`, `sha256_written` and `state`, `ok`, `missing`, `sha256_mismatch` or
    `unreadable` (the operating system's failure as `cause`). The Lab reads the files itself, by
    the code the host's recheck runs before each start of a program, which stops at the first file
    that does not pass. A file without a written SHA-256 is only found there, never compared:
    `state` `ok` with `sha256_written` `false`. The top is `install_command_done` when every file
    passes; else `external_runner_unavailable` (a warning, exit 0; `external_runner`,
    `external_runner_file`, `state`) for the first runner with a file that does not, each other
    such runner a `note` of it. A runner the file does not register is `install_command_refused`
    with `install_refusal` `runner_not_registered` (`path`, `external_runner`).
  - A Runtime that holds the state root and does not answer, or refuses a read, is a warning
    (`warnings`), never the row's refusal.
  - External runners E3: a row of the list shows `label` and `describe` `{file, name, version, read,
    cause?}` when the entry writes them
    ([external-runner-declaration.md](external-runner-declaration.md), "Label and description").
  - External runners L1 (since 0.12.194; [runtime-config.md](runtime-config.md), "One copy, one
    application"): a row also says `kind`, what a package's external step names, `home`, the program's
    own folder, and `instance`, the application the runner is attached to; the last two `null` for a
    runner attached to none, as one registered before 0.12.194 is until an `update` attaches it.
    `instances` says the same from the applications' side: a row `{instance, runners}` for each
    application the file has, in its order, `runners` each `{runner, kind}` it may use, `[]` for none.
    `last_run` is a run of the runner's kind on its own application; of a runner attached to none, on
    any.
- **Knowing a program by its folder** (External runners L2, since 0.12.196;
  [external-runner-declaration.md](external-runner-declaration.md), "The second version"). One row,
  `writes` false, `runtime` `optional`: `external-runner inspect <folder> [--instance <alias>]
  [--declaration <file>] [--dir <name>=<absolute path>...] [--kind <kind>] [--config <file>]` says which
  program is in a folder before anything is registered. It runs nothing.
  - **Where a declaration is looked for.** The one `--declaration` names, and then no other. Without it,
    since 0.12.198, that of the newest version of each kind placed in the root the Lab runs from ("The
    hosts placed in the root"; with `--config` too), and every `external-runner.json` in a folder of the
    folder `runner-hosts` beside the program's own (`<around>\runner-hosts\<any name>\external-runner.json`
    for `<around>\<program>`, once links are resolved). **A placed one goes first** (the coordinator's
    ruling of 2026-12-28): its files were checked when it was placed and its versions are told apart, while
    whoever may write the folder around the program may put one beside it. One beside the program is asked
    only where its kind is not placed in the root and no placed one knows the program. `declarations`
    lists each one looked at, `{path, source, id, state, missing?, cause?, skipped?}`: `source` `given`,
    `installed` or `beside_program`; `state` `recognised`, `file_missing` (`missing` the file of its
    `detect` that is not there), `no_detect` (one of the first version, which does not say how to know its
    program) or `unread` (`cause`); `skipped` `true` for one that knows the program and was not asked.
    `searched` lists the folders looked through.
  - **Nothing is guessed.** No declaration that knows the program is `runner_not_recognised` (`path`,
    `count` how many were looked at, `json_pointer` for one that was named), a kind whose placed version
    does not know it and that is `skipped` beside it too; more than one of those asked
    `runner_kind_ambiguous` (`path`, `count`): name the one meant. One that does not read refuses nothing by itself and is linked to such
    a refusal.
  - **`in_use`** `{path, external_runner, alias}`, beside a refusal too: the folder is a copy that runner
    has already, for that application (`null` for a runner attached to none); another application takes
    a copy in another folder. `null` when it is nobody's.
  - **What is found**: `kind`, `label`, `declaration` `{path, source, skipped?}` (`skipped` the paths of
    those beside the program that know it too and were not asked, when there are any; an `add` answers it
    too), `version` `{min, max, file, version, read, in_range, cause?}` (`null` for a declaration without `versions`; `in_range` `null` when
    it cannot be told, `false` shown and never refused), `adb_server` as the declaration writes it, and
    `folders`, the declaration's others, `{name, from, optional, path}`, `path` `null` for one the caller
    has not given.
  - **`registration`**: what `external-runner add --plan` of the same words answers of the entry, `null`
    when none can be composed. With `--instance` its `entry_sha256` is what the `add`'s `--expect` takes.
    **`add_refused`** is the outcome that `add` would be refused with over the entry, or `null`; the
    root's Runtime and check-config judge only the `add`. Without `--instance` a `null` does not say
    that an `add` would pass: which application has a runner of the kind already, and whether another
    runner has a folder the arguments name, is judged only with the application. Ask again with it.
- **The hosts placed in the root** (External runners L3, since 0.12.198;
  [external-runner-declaration.md](external-runner-declaration.md), "The attachment of a host"). Two rows:
  `external-runner host place <zip> --sums <file> [--plan]` (`writes`, `runtime` `offline`: it asks no
  Runtime, and whether one runs makes no difference) and `external-runner host list [--verify]` (`writes`
  false, `runtime` `optional`). With a host placed, a person gives an `add` the program's own folder and nothing
  else.
  - **Where.** `<root>\runner-hosts\<kind>\<version>\`. A version that is there, whatever is in it, is
    `runner_host_version_exists` (`path`): none is replaced and none removed, since runners are registered
    with its files' digests. The refusal has `compared`, what is there beside the attachment, every file
    read: `{whole, files, extra}`, `whole` `true` when it is the attachment byte for byte, else `files`
    each packed file that is not there as it was packed, `{file, state, cause?}` with `state` `missing`,
    `sha256_mismatch` or `unreadable`, and `extra` the files that were not packed; `null` when the folder
    could not be listed (linked). **No registration changes**: a runner goes on with the version it was
    registered with, until `external-runner update <runner> --declaration <the new version's declaration>`.
  - **Nothing is written before the whole attachment was judged**, both files on a drive of this machine:
    the `SHA256SUMS`, every entry, that each file unpacks to what was packed, the declaration. What is
    wrong is `runner_host_attachment_invalid` (`runner_host_problem`, `path`). `--plan` stops there and
    lists what is in it (`contents`).
  - **One operation**, `runner_host_place`, on row 7a″'s pass list: `extract` into
    `install\runner-hosts\<kind>-<version>.new-<ms>.part`, `verify_tree`, those files read again against the
    zip, and `place_host`, that folder renamed to the version's. A version's folder is whole or not there.
    A step that fails is `install_operation_interrupted`, the answer naming the folder it left (`left`) and
    `next` `op resume`, which goes on from the same zip, and `undo`. Files that are not what the zip holds
    (a virus scanner took one) end it refused, `written_differs`, the folder kept as `.abandoned-<ms>` and
    named (`abandoned`).
  - **The answer**: `kind`, `label`, `name` and `version` as the host says them, `folder`, `declaration`,
    `program`, `files`, `bytes`, `unnamed`, `beside` (the kind's other versions, the newest first),
    `newest`, `zip`, `zip_sha256`.
  - **Which version is newest.** What is before the first `-` is compared part by part, its numbers as
    numbers (`1.10` after `1.9`, `1.2.0` after `1.2`); of two that are the same there, the one with nothing
    after it is the newer (`1.2.0` after `1.2.0-rc2`), else what follows is compared the same way. Only a
    `-` marks what comes before a release: `1.2.0rc1` is newer than `1.2.0`.
  - **`undo`**, while no operation followed, moves the version's folder to
    `install\runner-hosts\<kind>-<version>.rolledback-<ms2>`, but not while a runner the configuration
    registers uses it: `runner_host_version_in_use` (`path`, `external_runner`, `alias`), nothing moved.
  - **The list**: `hosts`, a row `{kind, newest, versions}` for each kind, `versions` each `{version,
    folder, label, used_by, cause?}`, the newest first, `used_by` the runners `{external_runner, instance}`
    whose program or a file lies in it; `others`, what else is in the folder; `config` as the runners' list.
    It reads no file of a version but its declaration. **`--verify`** reads every one again beside the
    digests its placement journalled: `verified`, a row `{kind, version, operation_id, compared}` for each
    version, `compared` as above, both `null` for one no journal of this root says was placed; a version
    that lost its declaration, which `versions` leaves out, has its row too. Nothing is mended.
- **Changing one external runner** (External runners E3, since 0.12.191; the coordinator's rulings
  of 2026-12-26 under the owner's direction that a program is added and removed without a restart;
  [external-runner-declaration.md](external-runner-declaration.md)). Three rows, `writes`,
  `irreversible`, `runtime` `optional`: `external-runner add --instance <alias> --home <absolute path>
  [--declaration <file>] [--dir <name>=<absolute path>...] [--kind <kind>] [--id <id>]`, `external-runner
  update <runner> [--instance <alias>] [--home <absolute path>] [--declaration <file> --dir ...]` and
  `external-runner remove <runner>`. Each makes one change of `external_runners` in
  the live file, every other value and the members' order as they were. Nothing is downloaded.
  - **Attached to an application** (External runners L1, since 0.12.194; the owner's direction of
    2026-12-27; [runtime-config.md](runtime-config.md), "One copy, one application"). A program is
    registered for one application, in one entry, so registering and attaching it are done together or
    not at all. `--instance` is that application's alias (one the file does not have is
    `instance_invalid`, `alias`) and `--home` the program's own folder, the copy the application gets,
    on a drive of this machine; `add` needs both. An application's packages name the runner by its
    `kind`: `--kind`, or the declaration's identifier.
    - **`{home}`.** Wherever an argument of the entry names that folder or a place in it, the Lab writes
      `{home}`, which the Runtime fills in at each start: the folder compared with the other runners'
      is then the one the program is told. It is written only where it fills back to the argument letter
      for letter: one that names the folder in another case, or with `/` for `\`, stays as it is. The
      declaration goes on naming its folders by `--dir`. A `--home` the program does not lie in and no
      argument names is `runner_home_unrelated` (`path`, `external_runner`); so is one the program
      lies in that no argument names while one names another folder (`json_pointer` that argument): the
      program registered is a host of its own then, and what it loads is in the other folder. An `update`
      without a declaration that leaves an attached runner its folder and its arguments is not asked it
      again.
    - **One copy, one application.** An entry that would be a copy another runner has already is
      `runner_home_in_use`: `path` the folder in use, `external_runner` that runner, `alias` the
      application it is attached to (left out for one attached to none). Folders are compared as a
      start compares them, what the arguments name too, and as the disk resolves them as well, so
      another spelling, a link, a folder in it or around it is the same copy. `json_pointer` says what
      of the entry is that copy: `/home`, the folder given itself, which another application gets
      nothing by but a copy in another folder; or, the folder given another one, the first of
      `/program`, `/files/<n>` and `/args/<n>` (each list counted from 0) that still names the other
      runner's, a `--dir` not given anew. What two runners share is kept outside the folder of each.
      One application has one runner of a kind: a second is `runner_kind_in_use` (`alias`,
      `external_runner`).
    - **`update`** with `--instance` gives the runner to another application, with `--home` follows
      its program to another folder: without a declaration the program and the files of the entry that
      lay in the old folder are those at the same places of the new one, one that is not there is
      `runner_file_unmatched`, and one that is not the file registered `runner_file_changed` (`path`,
      `external_runner`, `expected_sha256`, `actual_sha256`). An argument that still names the old
      folder where `{home}` was not written for it is `runner_home_left_named` (`path` that folder,
      `external_runner`, `json_pointer` the argument), found in a longer text and in another spelling
      too, but not where a space ends the path or its characters are written otherwise (`%20`): `args`
      of a `--plan` shows every one. What is not given stays. **An entry written before 0.12.194** is
      attached to none; `external-runner update <runner> --instance <alias> --home <folder>` attaches
      it without its declaration, and one of the two alone is refused, the other `required`. Without
      either an update leaves where the entry belongs as it was.
    - **`remove`** takes the entry with its application: no registration stays that is attached to
      none. It answers `kind`, `home` and `instance` as they were.
    - **A Runtime that does not read it.** For a root whose Runtime manifest declares `actingd-config`
      below 71 an `add`, and an `update` with either option, is `interface_edge` (`edges`), whether a
      Runtime runs or not, `--plan` too: such a Runtime refuses the whole file. With `--config` no root
      says so, and check-config judges the file, as everything else of it.
    - **`instance remove`** of an application a runner is attached to is `instance_invalid` (`alias`,
      `config_key` `external_runners`, `external_runner` the first), with nothing written; `next`
      `external_runner_remove` names the removal of each.
    - Changing where a runner belongs needs no restart, whatever the application's device is: only
      `external_runners` changes, never the application's own entry.
  - **From the program's folder alone** (External runners L2, since 0.12.196). Without `--declaration` an
    `add` takes the one declaration that knows the program in `--home`, looked for and refused as
    `external-runner inspect` does; an `update` looks for none, and without one keeps the entry's files as
    before. A declaration of the second version says which folder is the program's own, so a `--home` that
    is not is `runner_not_recognised`, one that is the declaration's own, in it or around it
    `runner_home_of_host`, and two applications are never given one engine by two wrong folders; one of
    the first version still needs its `--dir`. An `update` from one of the second needs neither: the
    folder the runner has is taken. Their answers have `declaration`, `version`, `adb_server` and
    `folders` too, and no digest is written for the program's own files but `program`. So an `update
    --home` without the declaration cannot tell whether the folder is that program's: of a file without
    a digest it asks only that one is at its place there. Give the declaration with it, which knows the
    program by its `detect`.
  - **The entry.** `add` composes it from the declaration and its folders and registers it by `--id`,
    where one that is registered already is `runner_exists`, or without it by its kind, or by
    `<kind>_<n>` with the first free number from 2 on, which the answer's `runner` says. `update`
    with a declaration composes it again, whatever identifier the declaration has, and answers
    `changes` `{changed, added, removed}`, paths, `changed` the files whose digest is another, one at
    the same place of a program's folder that moved among them (and in `added` too). **Only a
    declaration computes a digest** (since 0.12.194): a digest holds the program to the file a person
    looked at, so an update without one keeps the entry's files and digests as they are registered
    (`file_list` `kept`), looks at none that stays where it is, and takes one to another folder only
    when it is the same file. An update of the runner alone, which up to 0.12.193 computed them again,
    is refused (`--declaration`, `required`), and so is `--dir` without `--declaration`: the
    configuration keeps no folder's name. So a new version of a program, in its folder or beside the
    old one, is an update given its declaration again with its folders. An update that leaves the entry
    as it is answers `unchanged` and changes nothing.
  - **`--plan`** (every row) writes nothing, runs no program and asks the Runtime no change. It
    answers what the entry would be: `program`, `args` with the declaration's placeholders filled in and
    `{home}` as written, `files` (how many), `bytes` (theirs and the program's; `null` when a file of
    an entry kept is not there), `files_sha256_written`, `device_access`, `max_ms`, `kind`, `home`,
    `instance`, `label`, `describe`, `unchanged`, `config` as the list's, and **`entry_sha256`**: the
    SHA-256 of the whole entry's canonical JSON (`sha256:<hex>`). From a declaration also `matched`, the files
    each of its items matches, and `outside`, what a link led out of its folder
    ([external-runner-declaration.md](external-runner-declaration.md), "Files", "Places and folders").
  - **What takes effect with it.** The file may hold another runner's change that was never in effect,
    made by hand. The Runtime takes the file whole, as a start does, so that change takes effect with
    this one; it is not refused, since the next start would take it unasked. `--plan` and the finished
    change name every such runner in `also_takes_effect`: rows `{runner, change, undo_takes_back}`,
    `change` `add`, `remove` or `update` as the running Runtime sees it, `undo_takes_back` always
    `false`: `undo` applies the file from before this change, which holds the others too, so they stay
    in effect. `[]` when there is none; `null` when no Runtime answered (none runs, or its
    configuration could not be read, which is a warning): the next start reads the whole file. A
    difference elsewhere in the file is not in it: it stops the row, below.
  - **`--expect <digest>`** is that `entry_sha256`, required by an `add` and by an `update` that
    changes the entry ([lab-two-entries.md](lab-two-entries.md) §5): an entry lets a program run
    beside a device, and this holds what is registered to what was looked at, its arguments and its
    device access too. Without it the row is refused (`--expect`, `required`); when the entry composed
    now has another, `runner_entry_changed` (`expected_sha256`, `actual_sha256`), also when the entry
    composed now is the one registered already and nothing would change. `remove` takes none.
  - **With a Runtime running** the change takes effect at once: no instance is paused, no run
    stopped, nothing closed or started. The candidate is staged beside the live file, judged by
    check-config, then by a dry run of `ApplyInstanceChange`
    ([runtime-interface.md](runtime-interface.md), "The external runners"). Then, under the writer
    lock and only onto the live file the change was composed from (else `config_base_changed`), one
    `config_replace` operation with no hold, its input `external_runner` `{action, runner,
    entry_sha256, replaced_entry_sha256, also_takes_effect?}`: `stage_file`, `swap_file`, and
    `apply_change`, the apply and one read of the configuration facts with two checks, `config` (the
    new file is in use) and `external_runner` (the entry in effect is the one written, or none after a
    removal); one that fails is `post_check_failed` (`failed_checks`), the file kept. The answer has
    `backup`, `runtime_running`, `applied`, `also_takes_effect` and the steps `check_config`,
    `dry_run`, `apply`. A change the Runtime's configuration has already (the file held one that was
    never in effect) swaps the file alone, `applied` `false`.
  - **Tasks that waited for the runner** (External runners E4, since 0.12.192). The Runtime itself
    releases the tasks that waited because a runner the file registers was missing or its files were
    not the registered ones ([policy-suspension.md](policy-suspension.md), "A pair whose runs keep
    failing", *Released by its external runner*). A task its own rule paused over it stays paused:
    `paused_tasks`, only when there are any, names each, `{instance_alias, task_id, external_runner}`,
    in the finished change's answer and, for a removal undone, in the undo's `external_runner`; a
    person lifts one with `task lift`. They are asked of a Runtime whose manifest declares
    `runtime-client` 40; with an older one the change is made as before and nothing is said of them.
    Since 0.12.195 `op resume` of such a change names them too, when a run of the apply was answered.
    **`paused_tasks` `null`** there is not "none": the change took effect and its answer was lost, and
    the Runtime, which refuses the apply of a file it uses, cannot be asked for them again. Read once
    more then what each application waits for (`schedule`): a task of the runner's application held
    `policy_task_paused` over `external_runner_unknown` or `external_runner_hash_mismatch` is one to
    lift. An undo whose own apply got no answer names none of them either: read it there as well.
  - **It never restarts a Runtime.** What only a restart would take stops the row with nothing
    swapped, and `next` names `config replace` of the candidate, for a person to choose: a Runtime
    whose manifest declares less than `runtime-client` 38 is `interface_edge` (`edges`), not asked; a
    live file that differs from the one in use in anything else too (`not_single_instance`), or a
    Runtime that answers it does not make the change, is `config_refused_by_target` caused by that
    answer.
  - **A runner in use.** A runner a registered run's package names is neither removed nor replaced:
    the apply is refused, the file put back, and the row ends `config_refused_by_target` with the
    runs' instances as `aliases`, caused by `external_runner_in_use`, whose `keys` name the runners
    in use: this one, or another whose change would take effect with it. Nothing is waited for. An
    update of `label` or `describe` alone replaces no runner and is made whatever runs.
  - **With none running**, after the stopped rule (`owner_lock_held`, `runtime_running`,
    `processes_unreadable`), the swap alone (steps `check_config`, `swap`); the next start reads the
    file.
  - **`op resume`** of an apply with no answer checks the change when the Runtime uses the new file,
    sends the apply again when it does not, ends a refusal that was recorded, and with no Runtime
    answering is done unchecked, `next` naming the start and the undo.
  - **`undo`** is allowed after the apply too: made backwards, the change is gone. The file is put
    back, and when the Runtime answering uses the change (it applied it, or started on the file) the
    file from before is applied to it and checked; with none running the file alone. So it is after an
    apply with no answer, whatever the Runtime shows: it may still be making the change. A runner in
    use refuses the undo as it refuses a removal, the change standing as it did; `undo` again once the
    runs named ended. A live file that is neither version is another hand's: `config_base_changed`,
    nothing moved. One that is the version from before already (`backup` copied back by hand) is taken
    as put back: the rest is done as above, and an undo refused then leaves that file and nothing
    under way. The answer's `external_runner` is `{runner, undone, applied, also_takes_effect?,
    paused_tasks?}`,
    `applied` whether a running Runtime took the file from before; the runners that took effect with
    the change stay in effect and are named again. An `undo` whose apply got no answer is run again:
    since 0.12.195 `applied` is `true` when the Runtime used the change as that undo began and uses the
    file from before now (up to 0.12.194 it said `false`), and `null` when it is not known: the Runtime
    did not show the change then, so it may have taken it since and given it back or never have had it,
    or none runs any more. The file and the Runtime are checked all the same.
  - **How long it can be undone.** As every undo, only the newest operation's, and `up` is one: a
    change made while no Runtime ran is undone before the `up` after it, or, when the watchdog or a
    start without the installer started the Runtime, as long as no other operation followed.
  - **What a removal leaves.** Only the entry goes; the last one leaves an empty section. The folder
    the Runtime keeps for the runner's process stays, whatever is in it, and is named (`work_dir`
    `{path, exists}`). `named_by` `{packages, unread}` names the installed packages with an external
    step of the runner, a hint that refuses nothing: a run of one ends `external_runner_unknown`
    before any device is reached. `unread` names what could not be read, a configured standard-pack
    root that is not there too; a configuration that names no such root has both empty.
  - **`--config <file>`** changes that candidate in place of the root's own configuration, as the
    list reads one: no install root is needed, no Runtime asked and no operation journalled, so an
    installer registers a program before the first start. The version before is kept as
    `<file>.prev-<ms>` (`backup`); check-config is the caller's to run, as before any first start. It
    is for a configuration no Runtime was started with yet, and for a copy: it takes no lock, journals
    nothing and tells a Runtime nothing. The configuration of the root the program runs in is no
    candidate (`--config`, `unusable`), and while which file that is cannot be told (the root's
    configuration does not read) no file is one, that failure the cause; a root that has
    no configuration yet has none of its own. Another root's configuration the program knows only by
    where it is: the `actingd.config.json` of an install root is refused `owner_lock_held` while
    the owner lock of the state root it names is held (`processes_unreadable` when that cannot be
    read), `--plan` too. Since 0.12.195 that is the one file refused so, and any other file in that
    folder, the program's own root's too, is a copy and a candidate while the Runtime runs, for a plan
    and a change alike. Only where the root does not say which file its Runtime uses is every file
    below it refused as before: a root without that file, and one with an install selection. The
    configuration of a root whose Runtime is stopped is not told from a candidate there:
    use that root's own program without the option.
- **`state-root claim [--new-identity]`** (Workflow #453 S12, since 0.12.60; register §1.368;
  [state-root-installation.md](state-root-installation.md), "Handing a state root over"; the
  coordinator's rulings on board #453, not the owner's words). `writes`, `irreversible`, `runtime`
  `offline`. It reads the root's configuration as every row does,
  applies the update path's stopped rule (`owner_lock_held`, `runtime_running` with the image's
  `pid`, `processes_unreadable`), then runs the live build's `actingd claim-state-root --config
  <the root's configuration> --actor <initiator>` (and `--new-identity` when given) within
  `install.child.check_config_timeout_ms`, as `unlock` runs `unlock-owner`: no installer command
  writes into a state root, actingd does. A completed claim is `install_command_done` (operation
  `install_state_root_claim`, `path` the state root, `installation_changed` as actingd's
  `changed`, actingd's outcome `state_root_claimed` as its `related` link) with actingd's report
  as `report`, the initiator as `actor` and, when a record was replaced, its claim time as
  `previous {claimed_at_unix_ms}` (when it could be read) and the note `install_caveat_noted` with
  `install_caveat` `fingerprints_discontinuous` (`path` actingd's `kept_record`, the record set
  aside) whenever a record of another installation or one that could not be read was replaced,
  and (fix round 1) whenever a record was written while the state root held an old record an
  earlier hand-over kept (`path` the newest such record): the ledger's records that
  carry fingerprints were made with the salt of the configuration that wrote them, and the command
  cannot know whether this configuration's salt is the same. actingd's refusal is the answer, as
  `unlock`'s is; no report from actingd (it did not run, printed none or was left running at its
  deadline) is `install_command_refused` with `install_refusal` `state_root_claim_unanswered`
  (`path` the state root), the child's failure as the cause or `pid` and `config_key`. The row
  itself writes nothing in the root.
- **`op status --state-root-installation`, the member `state_root`** (Workflow #453 S12, since
  0.12.60; fix round 1, the coordinator's ruling after the review). **Only when the caller asks
  with the switch `state_root_installation`** (off by default, declared in the operation table,
  read by the module and never handed to `install status`) does the rescue module's `op status`
  also read the live build's check-config of the root's configuration (`--install-root <root>`)
  and answer `state_root {path, installation}`: the configured state root and its installation
  state as check-config reports it, `claimed_by_this`, `unclaimed` or `not_installed` (`null` from
  a build before 0.12.60, whose report has no such member); when check-config refuses (another
  installation's record is `state_root_installation_mismatch`, a file that cannot be read
  `state_root_installation_record_invalid`, each at stage `config_state_root`) or gives no answer,
  `installation` is `null` and `check_config` holds that outcome. **Without the switch it starts
  no process and its answer is byte for byte what it was before S12.** With the switch while
  `install status` names an unfinished operation, the answer is the status without the member and
  no process is started: the update path refuses or waits for any actingd under the root
  (the stopped rule, the plan's running images, "An actingd that is not the Runtime"), and a
  background operation's answer tells its caller to follow it with `op status`, so a check-config
  started then could refuse the operation or keep its Runtime closed longer; the answer's own
  `unfinished` says why the member is not there. Read only.
- **Until LAB-6** a request the module sends to a running Runtime goes on the CLI channel with the
  CLI envelope, as `actingctl install`'s do.
- **Journals across versions** (the coordinator's ruling of 2026-11-10, LAB-3 fix 1; no
  `install-root` raise). An installer of
  v0.12.47 or older does not read a journal the module wrote (its `initiator`, `one_way`, the
  kinds `config_replace` and `pack_place`; since 0.12.60, Workflow #453 S9, the kind
  `vision_place` and its step `vision_file`, which a build before 0.12.60 does not read either):
  the testing phase keeps no old-version compatibility
  (the owner, 2026-10-11). This build reads the journals `actingctl install` wrote.
  **Operational rule until LAB-7** (a record; lifted in 0.12.62): until 0.12.62 production
  deployed through `actingctl install` (the coordinator's deploy kit) and kept the module's
  `deploy`, `rollback`, `place`, `config replace`, (Workflow #453 S9) `vision place` and
  (Workflow #453 S12) `state-root claim` off the production root, so that no journal an older
  installer cannot read appeared there. The owner's ruling of 2026-11-15 keeps nothing compatible
  with earlier builds, so that reason went: only the build a deploy replaces must read the
  module's journals, and that build (v0.12.61 for 0.12.62) read every kind above, its
  `actingctl install` being the module's own code (`crates/lab-rescue`). From 0.12.62 until
  LAB-7 production deployed through the module (`release stage`, `deploy`, `op status`, run from
  the live build's kept `actinglab`), with `actingctl install` of the build it replaced as the
  way back; the rule kept no row of the module off the production root any more.
- **A deploy since LAB-7** (Workflow #434 LAB-7, since 0.12.168; register §1.287, "Slice LAB-7";
  the owner's ruling of 11-15 that nothing is kept compatible with earlier builds). `actingctl`
  is deleted, and production deploys through the Lab's own rows, run from the root's
  `tools\actinglab.exe` (or a kept build's `install\builds\<commit>\tools\actinglab.exe`):
  `release stage <dir>`, then `deploy <commit> [--dir <dir>]` (one call: stage, plan, stop with
  its hold, apply, start, alive, release), `op status` to follow it, `release-hold <reason>` for a
  hold it kept, and `guards --for stop|start` beforehand. A Runtime half without `actingctl.exe`
  plans as any other: a live file the target lacks is listed under `extra` and left in place
  (`runtime\actingctl.exe` and `tools\actingcommand-mcp-entry.exe` of the build before stay on
  disk until a person removes them; no deploy deletes them). An interrupted `new` whose
  configuration is not written yet is the one case no row of the module reaches (every row but
  `new` locates its root from its configuration, and a second `new` into the folder is refused
  `root_not_empty`): its answer names no command, only `move_aside` (the new root's folder and
  why), since nothing of an installation exists yet (see "Fresh root").

## Interface checks

From [component-interfaces.md](component-interfaces.md), "Checks per operation". The parties:
**I** the running installer (its own declaration), **Rp** the live build, **R\*** the build that
will run, **B** a placed bundle (the register's declared range) or a new one (its
`interfaces.json`), **C** the configuration file, **U\*** the UI that runs after the operation
("UI edges" below).

| Operation | Edges (all must pass; each a row of `edges`) |
|---|---|
| update, rollback | `ledger`: Rp.max ∈ R\*; R\*.max > Rp.max needs `--accept-ledger-one-way` (journalled; it closes later rollbacks by the same edge). `runtime-outcomes`: R\*.max ∈ I. `install-control`: I ∩ Rp and I ∩ R\*. `runtime-client`: I ∩ Rp and I ∩ R\*. `package`: every placed B.max ∈ R\* (unknown: the warning). `actingd-config`: C passes R\*'s check-config, and I's key table knows every key C names in the sections the configuration mechanism resolves. Each build's Runtime and Tools manifests declare equal `speaks`. Since 0.12.80 (Workflow #429 RB-1): `requires`, R\*'s check-config names every subsystem the schedules a start of R\* would read require (`next_names_required`, a row only when it fails; "Subsystems the schedules require" above). |
| config commit, restore | C passes the check-config of the build in `runtime\`. |
| pack place | B.max ∈ the live Runtime's `package` and ∈ I's, checked before the layout; a bundle that carries `notices/` declares B.max ≥ 10 (`pack_invalid`, `notice_undeclared`); from 0.12.60 a bundle that carries `goals.json` declares B.max ≥ 12 (`pack_invalid`, `goal_undeclared`), from 0.12.61 ≥ 14 (`goals.json` version 2), from 0.12.92 ≥ 28 (`goals.json` version 3); from 0.12.92 one that carries `goal-tables.json` declares B.max ≥ 28 (`pack_invalid`, `goal_tables_undeclared`); and from 0.12.61 one whose packs declare `variables` declares B.max ≥ 14 (`pack_invalid`, `variable_undeclared`). |
| new | I ∩ R for `actingd-config` (Workflow #453 S4: `installer_meets_next`, before anything is written); R's check-config passes the first configuration (`write_config`). |

An edge row is `{interface, check, result: pass | fail | warning, parties: [{party, source,
range}]}` (`source` `manifest`, `register` or `bundle`); every failed edge names both parties,
the source of each range and the ranges.

### UI edges (Workflow #429 A.4 a, R-15a, since 0.12.30)

**U\*** is the UI that runs after the operation. Its ranges are the declaration its UI build
carries: the interface repository's declaration file, which the UI build
copies unchanged into its `BUILD-MANIFEST.json` as `interfaces`, read by the parse rules of
[component-interfaces.md](component-interfaces.md) (all six v1 interfaces named; a declaration
that breaks them is no U\*). A declaration that does not name `runtime-outcomes` counts as
[0, 0]. The U\* side of "Checks per operation":

| Interface | Check | Edge |
|---|---|---|
| `actingd-config` | `installer_ui_next_common` | one revision common to I, U\* and R\* (I ∩ U\* ∩ R\* not empty; I writes R\*'s configuration, the console edits it, R\* reads it) |
| `ledger` | `previous_max_in_ui` | Rp.max ∈ U\* |
| `ledger` | `next_max_in_ui` | R\*.max ∈ U\* |
| `runtime-client` | `ui_meets_next` | U\* ∩ R\* |
| `runtime-outcomes` | `next_max_in_ui` | R\*.max ∈ U\* |

`install-selection` has no edge here: a single-location root holds no `install\active.json`, so
the installer writes no selection that R\* or U\* would read (neither side is checked for it).
Each row names every party of its check with the source and the range of its own side: I
`declaration`, Rp and R\* `manifest`, U\* `manifest`, or `default` for a `runtime-outcomes` its
declaration does not name ([0, 0]). A failed U\* edge counts in `interface_edge` like any other.
`component-interfaces.md` defines no edge of the UI being replaced, so there is no such party.

A root has no U\*: the update and rollback plans and the rollback gate's part 1 hold no U\* row.

## Safety

### Preconditions

| Command | Runtime | owner.lock | writer.lock | Other |
|---|---|---|---|---|
| `update` / `rollback apply` without `--stop` | stopped: no actingd under the root | unlocked | taken | no unfinished operation; no `.part` of another operation; no running image that would change but `actinglab-mcp.exe` (and the planning module's own image), (INSTALL-BUSY) the helper `acib.exe` and (since 0.12.190) `actinglab.exe` and `actingledger.exe`; a running `adb.exe` never changes |
| with `--stop` (INST-2) | running (stop is step 3) | — | taken before the hold | as above after the stop; before the hold, the state disk at the soft line (#503 INST-DISK) |
| `config commit apply` (INST-3) | stopped, or `--while-running` | — | taken | candidate base = live |
| `pack place` (INST-4) | any (cold when stopped; `--hot` when running) | — | taken | hot: its guards |
| `start` (INST-2) | stopped | unlocked | taken (or already held) + `run.lock` | configuration passes check-config |
| `stop` (INST-2) | running | — | not taken alone; taken inside an update | its guards |
| `new` (INST-6; the rescue row, Workflow #453 S4) | — (never started) | — | created | the root and the state root absent or empty folders; the build verifies; I ∩ R for `actingd-config` |
| the rescue module's `config replace`, `config restore` (LAB-3; Workflow #453 S3; Workflow #513 B1-4) | running (stop with hold; or, when its dry run takes one instance's entry changed, applied without a restart), or stopped: no actingd under the root | unlocked when stopped | taken | the file passes the live build's check-config; stopped judged under the writer lock before the operation opens; running, on the path with a restart, the state disk at the soft line before the hold (#503 INST-DISK) |
| the rescue module's `instance add` (INST-5; Workflow #453 S3; Workflow #513 B1-2) | running (stop with hold; the new instance paused after the start; or, when its dry run takes the one instance added, applied without a restart), or stopped: no actingd under the root (the new entry declares `start_paused`) | unlocked when stopped | taken | stopped judged before the candidate is written and again under the writer lock; the candidate passes the live build's check-config; on the path with a restart, the state disk at the soft line before the hold (#503 INST-DISK; `instance device` too) |

### Locks and the watchdog

- `install\writer.lock` is held exclusively from before the first change to after the last one;
  in a composite update from before the hold until after readiness. While it is held the
  launcher runs nothing, a tick answers `watchdog_installer_busy` (row 7a), and the Lab's
  `restart` (the watchdog's manual start) refuses. A free lock is held shared by a tick until the tick ends; the installer
  waits `install.lock_wait_ms` for it.
- `<root>\watchdog\run.lock` is held by the installer's start, as by the watchdog's manual start
  (the Lab's `restart`).
- A `request-shutdown` close is a formal close (row 6); the installer's start is a formal start
  for the watchdog.
- **Row 7a″.** While `install\current.json` names an unfinished update or rollback (or the undo
  of one, which keeps its kind), a tick that would consider a start answers
  `watchdog_installer_unfinished` (warning, `install_operation_id`) and starts nothing, and
  the Lab's `restart` refuses the same way
  ([runtime-watchdog.md](runtime-watchdog.md), "Decision"). The OS releases the writer lock when
  an installer dies, so without the row the watchdog would start a half-swapped root. An
  unfinished `release stage` or `adopt` changes only `install\` and does not hold a start back
  (INST-1b-F fix round 1, review S1 F7); a `current.json` that cannot be read still does. The
  code lists the kinds that pass (`release_stage`, `adopt`, `stop`, `start`, `release_hold`, and,
  External runners L3, since 0.12.198, `runner_host_place`, which changes nothing a start reads);
  every other kind stands aside, but (C3 fix round 1) a `pack_place` whose journal says it owes
  only the release of its hold: every `pack_item` and its `post_check` `done`, its
  `release_hold` `started` with `unreleased` in its evidence ("A placement's release owed"); a
  journal that cannot be read, or of any other shape, stands aside. Since 0.12.205 the tick also starts
  beside a change that owes only its Runtime's answer, and the tick and the Lab's `restart` beside one
  whose success is recorded ("Settling a change whose Runtime is gone"). Workflow #453 S4's kind `new`
  is off it too: a root `new` is building is not started (a watchdog before the kind reads the
  file as unreadable and stands aside as well).
- `owner.lock` is only read, never locked. The ledger verification and check-config take their
  own locks as their contracts say.
- **`tools\actingwatch.exe` since Workflow #434 LAB-4.** It no longer speaks only through a command
  line: it runs the watchdog's tick itself, so it reads the root's
  configuration itself and sends the Runtime `Health`
  ([runtime-watchdog.md](runtime-watchdog.md), "Launcher"). A
  single-location root replaces `runtime\` and `tools\` together, so actingwatch and the Runtime
  it watches come from one release: no interface revision now.

### Running images

The Lab's MCP server's images are renamed aside while running and keep running (since LAB-7,
0.12.168, no longer `actingctl.exe` images, which no build carries);
`adb.exe` is never moved and `adb kill-server` is never used; any other running image under the
root that would change refuses (`running_image_blocks`); unchanged files are never
touched; MCP servers left on renamed images are listed so the person reconnects them (an MCP
entry switches its own child; #411 P49). The Lab's MCP server (Workflow #434 LAB-5G6, 0.12.57;
the coordinator's ruling 5 on board #434): an `actinglab-mcp.exe` image, in `tools\` or
`runtime\`, is renamed aside by the file name, and
listed (`running.renamed` in the plan, `running_renamed` and the caveat
`mcp_clients_on_previous_build` after apply). It serves MCP by its image name, whatever its
command line: the process probe's one predicate marks `mcp_serve` for an `mcp-serve` command line
and for an image named `actinglab-mcp.exe`, also once renamed aside (`actinglab-mcp.exe.old-<ms>`),
so `install status` lists it among `mcp_servers_on_old_images` and the notice's
`mcp_clients_reconnect` counts it as an MCP server; and the second MCP entry,
`actingcommand-mcp-entry-g2.exe`, is an entry as the first is, so a server it started asks no
client to reconnect (the coordinator's ruling of 2026-11-12). The rows keep their members (`pid`,
`path`, `mcp_serve`): `path` names the program. The Lab's rescue module (LAB-3 fix 1): the image
of the
process that plans, matched by its process id (`<root>\tools\actinglab.exe` running the module),
is renamed aside the same way and listed as `running.renamed_own`.

LAB-DECOUPLE (since 0.12.190; the coordinator's ruling 3 of 2026-12-26): every other running
`actinglab.exe` and every running `actingledger.exe`, in `tools\` or `runtime\`, by its file name
and whoever started it, is renamed aside the same way and runs on to its own end on the old file,
listed as `running.renamed_lab` in the plan, never with the MCP servers: no caveat, no
`mcp_clients_reconnect`. `prune` leaves a renamed file its process still runs (`prune_item_held`),
and a later update removes it once the process has ended. What such a process opens beside its
program after the swap is the new build's file: a `resource verify` that began before the swap and
reads its manifest after it answers `resource_verify_tools_mismatch`. It speaks its own build's
requests to the Runtime it finds: a connection to the Runtime that was closed fails with it (another
owner epoch is `runtime_owner_epoch_changed`), a request the new one cannot decode ends the
connection without a receipt, and an answer the old program cannot decode is refused
([component-interfaces.md](component-interfaces.md), "Bump rule"). Two operations that change the
installation still exclude each other by `writer.lock` and `current.json`, not by their images.

**An actingd that is not the Runtime** (LAB-DECOUPLE fix 1, since 0.12.190). `check-config`, `record
draft`, `diagnose`, `vision check` and other Lab commands run `runtime\actingcommand-actingd.exe` as a
child of their own for a short while. The Runtime is the process that holds the owner lock, as the
Runtime that answers names it, with what it started; any other actingd under the root is such a child,
never known by its file name alone:

- *The plan* lists it in `running.blocked` with its `parent_pid` and, when the parent runs under the
  root, its `parent_path`, and a deploy or rollback refuses `running_image_blocks` (`path`, `pid`)
  before anything is paused. Run it again once the child ended.
- *After the close*, one that started since the plan is waited for, looked at every 500 ms, at most
  `install.stop.shutdown_wait_ms`, once per operation. When it stays, a composite update or rollback
  with `--start` changes no file: the close's evidence records it (`beside`), the steps not begun are
  `{"skipped": "rollback"}`, and the automatic rollback's own steps `start`, `post_check` and
  `release_hold` (`rollback: true`) start the build that ran again beside it, check it and hand the
  hold back; no gate is judged, since the build is the same. The command ends refused
  `running_image_blocks` (`path`, `pid`, `install_operation_id`), or `processes_unreadable` when the
  processes could not be read for that long, with `blocked_by` (the rows of `beside`), `rollback {to,
  start, post_check, released}` and `replaced`, `added` and `verified` 0; a return whose start or
  release is refused ends with that refusal, this one its `related` link. Every other operation that
  closes the Runtime (`stop`, one without `--start`, `config replace` and its kind) waits the same and
  then ends `runtime_running`, as before.
- *A start of an update or a rollback* waits the same (once the operation waited it out, it looks
  once) and goes on beside what stays, its evidence's `beside`: the owner lock, checked before every
  attempt, keeps two Runtimes apart.
- *An automatic rollback* is not refused by its gate for it, and reverses the files beside the child
  of a Lab program running under the root; any other actingd that stays leaves the reversal unfinished,
  as before.

INSTALL-BUSY (the short-lived helpers): an `acib.exe` image, in
`tools\` or `runtime\`, by its file name and whoever started it (the Runtime starts one per
screenshot, touch and application command of an iOS handset, the Lab one per listing), is renamed
aside as an `actinglab-mcp.exe` image is and listed as `running.renamed_helpers`, never with the MCP servers: no
caveat, no `mcp_clients_reconnect`. The premise, read from its own source: every command it takes
ends by its own deadline (`--timeout-ms`, which every caller gives; the Runtime's are seconds, a
gesture's at most its length and a margin), so the old image ends by itself. Only its name puts it
on the list; every other image, `adb.exe` above all, is judged as before, and the plan document and
its id do not change. Since 0.12.194 the adb guard `actingcommand-adb-guard.exe`
([linear-steps.md](linear-steps.md), "The adb guard") is on the list too: an external program starts
one per adb command, and the process tree of its step, which has a limit, holds each. Since 0.12.196
the adb gate `actingcommand-adb-gate.exe` ([runtime-config.md](runtime-config.md), "The adb gate") is
on it as well: it runs on, through the Runtime's stop too, until the gate of the new build, which the
Runtime or the watchdog's next tick starts, takes its place.

### The rollback gate

A binary rollback (`rollback apply`, or `undo` of an update or rollback whose build has started)
restores exactly
the program files of `runtime\` and `tools\`, from a kept build or from the operation's
`.old-<ms>` files; never the state root, the ledger, `packages\`, `policy\` or the configuration
file (a configuration restore is `config restore`, a pack restore `pack restore`). The gate is
evaluated at `rollback plan`, again at apply under the writer lock, by `status
--check-rollback`, and by a composite's automatic rollback before it closes the new Runtime
(v0.12.25); all four parts must pass (`rollback_gate_part`):

1. `interface_edges`: the update edges with R\* the target and Rp the live build; the live
   build's `ledger` max ∈ the target's range. (Since 0.12.80 the row `requires`
   `next_names_required` is among them; failed, it refuses the plan first, "Subsystems the
   schedules require".)
2. `ledger_readability`: S0 is the ledger head the operation that installed the live build
   recorded (its journal's `s0.head`). The **target build's own** `actingledger --state-root
   <state> events --after <S0> --limit 1024` reads every page up to the head with exit 0; the
   first page it refuses closes the window (`rollback_gate_failed` with `ledger_sequence`). A
   live build no journalled operation installed has no S0, and this part fails. A composite's
   automatic rollback evaluates the gate before it closes the new Runtime (v0.12.25), so the
   target's reader reads the ledger as of that moment and the pages the closing Runtime writes
   afterwards are not read ahead by it; a ledger interface the target cannot read is already
   refused by part 1 (`interface_edges`).
   - **Only toward the build the live one replaced** (INST-1b-F fix round 1, review S1 F3). S0
     covers only the records written since the live build was installed, so the part passes
     only for the target that operation replaced (its journal's `previous.live`, the build
     `status --check-rollback` checks). Any other target fails the part with `s0: null` and
     `previous` naming the one target it may pass for: a rollback past the previous build is a
     rollback to it first, then another.
   - **The first refused sequence** (review S1 F11). `ledger_sequence` is the least `t` for
     which the target's reader refuses `events --after <a> --through <t> --limit 1024` within
     the refused page (`a` its `--after`, its rows ending at `a + 1025`), found by halving it.
     Every read also authenticates the head row (and, for events with artifacts, the eviction
     rows after the rows read), so `t = a + 1` also when only those refuse: that is as precisely
     as the reader allows. A read that gives no answer ends the search at the least refusing `t`
     found, its failure attached too. The row lists `s0`, `previous`, `page_after` and
     `first_refused` (`null` when the reader gave no usable answer at all).
3. `open_time`: the target's open deadline is the configuration's
   `ledger_observer.open_timeout_ms` when the file names it, else the target's
   `actingd.defaults.json` value; a target whose defaults lack the key is a build before v0.12.11
   and fails. The open time is that of the **target build's own** last ledger open on this root
   (the open time depends on the build that will open): the sum of all eight phases its
   `ledger_opened` daemon line reports (`sql_read_ms`, `verify_ms`, `material_ms`, `restore_ms`,
   `meta_ms`, `tail_ms`, `index_ms`, `import_ms`; a phase a build before LN-8 does not report
   counts 0), unscaled. It must be at most the deadline minus `install.rollback.open_margin_ms`.
   Since 0.12.193 an open that reads every owner record of the history is not stopped at the
   deadline ([ledger-store.md](ledger-store.md), "Open, ownership and append durability"), and
   its phases report the whole time: a last open past that limit fails the part, although the
   target would open the root again.
   The start logs (`actingd-<ms>.log` in the root, `<root>\watchdog\` and the console's log
   folder; `<ms>` the start, else the log's modified time, read from the file itself and not
   from its directory entry, which NTFS can leave stale while another process holds the log
   open: WD-MT, since 0.12.28; `contracts/runtime-watchdog.md`, Observation 4) are
   attributed to builds by the
   operation journals: the build live on the root at `<ms>` is the one the newest journalled
   change before it made live (an adopt's build from the adopt on, an update's or rollback's
   previous build from its start and its target from its end, the previous build again from the
   end of its undo); before the first journalled operation the journals name no build. The
   newest attributed log of the target is judged: when it holds no open line (a start whose
   open failed: a budget exit, a stall) the part fails, and no older open is judged instead
   (INST-1b-F fix round 1, review S1 F8). When the target has no attributed log at all, the
   newest open line of any start log is judged and the gate carries the caveat
   `open_time_from_other_build` (`commit_sha` the target, `path` the log), a `note` link of the
   command's result; no open line at all fails the part. The gate row lists `deadline_ms`,
   `margin_ms`, `estimate_ms`, `log` and `from_target_build`. (Until INST-1b-F the part summed
   only the four complete-read phases of the live build's newest open and scaled them by the head
   over its `event_count`: since LN-8 those phases are 0 and the estimate was 0.)
4. `config`: the live configuration passes the target's check-config (`--install-root
   <root>`, or without it for a target that does not take the option, as the plan's
   check-config says, judged by its outcome's category; the row lists `check_config` and
   `install_root`); a key of a newer `actingd-config` revision fails here, so the person
   restores the configuration first. Workflow #515 CONFIG-PREFLIGHT: a target whose
   `runtime-client` range ends below 29 records every instance's configuration rows as the one
   fact `config.parameters.instance`, at most 256 rows, and a start of it whose rows there pass
   that bound fails at its configuration stage and is not returned from again. Toward such a
   target the part also counts those rows: the per-instance rows (`instance.<instance id>.<member>`)
   of the target's check-config report's `config_manifest`, plus one for each instruction in
   effect in the root's running Runtime on a per-instance key of an instance that manifest has
   and has no row of (a key whose default is none that the file does not write, which the
   target's restore adds; read once, by the instructions' keys alone). More than 256 fails the
   part, its cause `runtime_fact_record_list_too_large` (`fact_key` `config.parameters.instance`,
   `count` the rows together, `limit_count` 256). The row's member `instance_rows` is
   `{count, limit_count, file, restored}` (`restored` `null` when no Runtime answered the read,
   then the file's rows alone are counted, so a configuration that passes 256 only once the
   instructions a stopped Runtime holds are restored passes this part; `file` and `count` `null`,
   and the part failed, when the report holds no manifest, its cause then `check_config_failed`
   with `path` the target's `actingcommand-actingd.exe` and not the record's bound: fix round 1),
   and `null` toward a target of 29 or later, whose start records each instance's rows apart. To
   roll back past such a configuration, take instances out of it or clear the instructions on keys
   the file does not write first. Workflow #515 CATALOG-PREFLIGHT: the target's check-config
   previews its start's catalog plan from the state root and so reads the active generation; a
   generation past the target's own bounds (a composed document's file past its catalog bound, or
   the documents together) is that check-config's refusal at stage `policy_state`
   (`catalog_file_too_large`, or `catalog_generation_invalid` when the target cannot compile it),
   so this part fails and the rollback is refused: a target whose bounds are lower than the
   generation the running build composed is not returned to.

A failed gate leaves a forward fix only.

### Guards (INST-2, INST-4)

| id | Check | Key | Commands |
|---|---|---|---|
| `memory` | available physical memory ≥ the key (the watchdog's hidden CIM query); before a stop the working set of the root's running Runtime, which the stop releases, counts as available (`runtime_working_set_mb`, `available_after_stop_mb`); each start attempt reads it again every 500 ms within `install.start.memory_wait_ms`. A stop's or composite's `--ack-guard memory` passes the row before the stop only; the start's own guard is passed only by `install start --ack-guard memory` | `install.guard.min_available_memory_mb`, `install.start.memory_wait_ms` | start (each attempt), update with `--start` |
| `schedule_near` | **informational** (Alice's decision 75 of 10-27): it lists what is due on an instance the hold takes within the key, by the Runtime's latest plan (a selected decision or a due task due now, a wake within the key due then; `not_evaluated` when the plan cannot be read), which the hold defers and records; it never refuses, and `--ack-guard schedule_near` is accepted with no effect | `install.guard.before_next_start_ms` | stop, hot place, update with `--stop` |
| `blocked_window` | retired: never evaluated. Decision 75 of 10-27 has no allowed or blocked deploy time span (the hold records and hands back the deferred work instead); `install.guard.blocked_windows` is retired in `actingd-config` revision 18 (accepted when it is a list, no effect, the caveat `config_key_retired`), and the Mon/Thu restart is no longer data in it | `install.guard.blocked_windows` (retired) | — |
| `foreign_pauses` | no global pause; no unnamed pause of another party on an affected instance; neither is passed by an acknowledgment (a pause is allowed only when `--known-pause` names it) | — | stop, hot place |
| `ladder_holding` | no affected instance in a ladder busy hold | — | hot place |
| `adb` | each configured instance with a known port answers `shell echo ok` through an adb server already running from `<root>\tools\platform-tools\` (a probe that does not answer is tried once more; one still running at its deadline is left running and not tried again); no server is `not_evaluated`; Tools never starts, connects or kills one. Since 0.12.195 the server is the one on the configuration's `adb_gate.server_port` ([runtime-config.md](runtime-config.md), "The `adb_gate` section"), which every probe asks: on 5037, the default, it is there while an `adb.exe` of that folder runs, as before; on another port, only when the one process a connection to it on 127.0.0.1 reaches is one, whatever listens on that number at another address (else `server` `not_running` with `port` and, where a process has it, `listener`: its `pid` and `program`, the latter absent when the system does not say it) | `install.guard.adb_timeout_ms` | stop, start, hot place |

The person's notice before a change (D0) is no guard; every plan prints the facts it needs.

### The state disk before a restart (#503 INST-DISK, since 0.12.132)

The coordinator's ruling after a production update stopped the Runtime on a state disk with about
0.1 GB free: the files were swapped, and the Runtime's own capacity admission
([capacity-admission.md](capacity-admission.md): below `capacity_thresholds.hard_bytes` a start is
refused) refused the new build's start and the old one's alike, so the operation ended
`runtime_start_failed` with no Runtime. An operation that stops the Runtime and starts it again
looks at the state disk first.

- **Which operations.** `update apply` and `rollback apply` with `--stop` (so the rescue module's
  `deploy` and `rollback` while a Runtime answers), and the rescue module's `config replace`,
  `config restore`, `instance add` and `instance device` on their path that stops a running
  Runtime and starts it again. Not an apply without `--stop`, a swap or an `instance add` while no
  Runtime answers, an `instance add` a running Runtime applies without a restart (Workflow #513
  B1-2), `stop`, `start`, `place`, `vision place`, `undo`, `resume` (the operation began already),
  a composite's automatic rollback, nor the Lab's `restart` (the start family's, not the
  installer's).
- **Where.** Before anything is paused, closed, swapped or journalled. An apply: under the writer
  lock, once the plan is recomputed (after `plan_changed` and the `unchanged` answer), before the
  rollback gate, the hold's reads and guards and the journal. The rescue module's swaps: after the
  candidate's check-config and the writer lock, before the hold. `--detach` (the rescue module's
  `deploy` and `rollback` while a Runtime answers; actingctl's, which needed `--stop`, until LAB-7) judges it
  before it detaches, without the plan; the detached run judges it again.
- **The plan.** `update plan --preview` and `rollback plan --preview`, the plan of an apply with
  `--stop` (the rescue module's `deploy` and `rollback` plan so while a Runtime answers, `--plan`
  included), judge it as the apply does, after the plan and before a rollback's gate, so a script
  that reads the plan first knows. A plan that changes nothing (the target is the live build and
  no file changes) reads nothing, as its apply answers `unchanged` and stops nothing.
- **What is read.** The bytes free to the installer's process on the volume that holds the
  configuration's `state_root`, read once per judgment by the Runtime's own capacity sampler (the
  `host-metrics` crate's: the nearest existing ancestor resolved to its actual volume, junctions
  and other reparse points followed, then that volume's free space for the caller, quotas
  included).
- **The line.** `capacity_thresholds.soft_bytes` of the root's `actingd.config.json`, read from
  the file as actingd reads it, no Runtime asked: absent or `null`, the default 2147483648 (2 GiB);
  otherwise both `hard_bytes` and `soft_bytes`, integers, no other member, `0 < hard_bytes <
  soft_bytes`. A member actingd would refuse (its start refuses the file too) is `config_unreadable`
  (`path` the file, `config_key` `capacity_thresholds`; a member that does not parse, its parse as
  the cause), and no disk is read. The live file is read: a `config replace` or `config restore`
  whose file moves the line is judged by the live file's line. A line set by instruction (Workflow
  #513, since 0.12.197) is not read here: the start that follows checks its capacity by the file's.
- **Refusals.** Free space below the line: `state_disk_low` (`path` the state root, `free_bytes`
  the bytes read, `limit_bytes` the line). A read that fails: `state_disk_unreadable` (`path`,
  `limit_bytes`; the cause `foreign_os_error` with the sampler's step as `operation` and the OS
  error number when there is one). A plan's refusal carries the plan, as its other refusals do; the
  rescue module's answer the steps so far (`stage` for `deploy`, `check_config` for a swap).
  Nothing is paused, closed, swapped or journalled; a staged candidate's part stays, as after any
  refusal before the operation opens. Not a guard: no `--ack-guard` passes it, and the rescue
  module, whose guards only report, refuses with it all the same.
- **Where it may differ from the Runtime's admission.** The installer reads the state root's
  volume alone; the Runtime also samples its installation folder and its Artifact folders, which
  may lie on other volumes. It reads as the installer's account, the Runtime as its own (a
  per-user quota may differ). It holds to the soft line, the Runtime's start to the hard one: the
  margin is what the operation itself writes before the start (an update's staged and kept program
  files lie on the root's volume, which may be the state root's) and what others write meanwhile.

### What an update keeps (#503 INST-KEEP, since 0.12.133)

The coordinator's work order after a root kept every build it had installed and every program file
its updates had renamed aside until the state disk was full and the Runtime could not start; fix
round 1 (0.12.133 still), the coordinator's rulings of 2026-12-04 after its review. An update that
succeeded ends with the step `prune`. Its two limits, 10 kept builds and the renamed program files
of 2 operations (the update's own and the newest before it), are constants of this contract, not
configuration keys; no interface revision changes.

- **When.** Once every other step of an `update apply` is done and no automatic rollback began: in
  a composite after the start, the post-start checks and, when it is planned, the release of the
  hold; in an update without `--start` after `record_state`. It is journalled when it is reached,
  not with the plan, so an update refused, interrupted or rolled back has none and removes nothing;
  `resume` runs it again from the disk; `undo` reverses nothing of it (nothing it removes is one an
  undo reads). A `rollback apply` has none: the next update prunes. The rescue module's `deploy`
  runs it inside its apply, before its own `alive`, and without a running Runtime its apply is an
  update without `--start`. So it does not wait for a confirmed start of the build: not in an update
  without `--start`, not before the rescue module's `alive`, and a post-start check that only
  mismatches (`post_check_mismatch`) counts as passed. The builds it keeps whatever their rank and
  the renamed files it keeps whatever the clock (below) leave the rollback to the build replaced and
  the undo of the update possible after any of these.
- **Stopped while it runs.** A process ended while the step runs, or a journal that cannot be
  written, leaves the update unfinished: `current.json` names it, the watchdog and a manual start
  (the Lab's `restart`) do not start the Runtime, and every other installer command refuses
  `operation_unfinished`, until `install resume` runs the step again from the disk and ends the
  update (or `install undo` undoes it). The step keeps that window short: a build's folder is set
  aside by one rename before it is removed.
- **Kept builds.** The listing is `state.json`'s `builds`, an entry appended when its build is kept
  (`release stage`, `adopt`, `new`); a build is kept when its entry and its folder
  `install\builds\<commit>` are both there. An entry whose folder is gone is dropped from the
  listing, the caveat `build_folder_missing` (`count`, `names` the commits); it is no rollback
  target and no error. An entry whose name holds no folder is left as it is with its entry
  (`prune_item_failed`, the cause's `io_kind` `not_a_directory`) and takes no rank. Of the others
  the 10 listed last stay (the listing's order, not the clock of the operation an entry names), and
  beyond them the live build, the build it replaced (the rollback target, the one the gate passes
  toward), and the live build of the state before the live build's operation with the build that
  one replaced (what an undo of that operation makes live, and then its rollback target). Every
  other folder is set aside first, renamed `install\builds\<commit>.pruning-<ms>` (`<ms>` the
  update's, or the first free one after it), its entry dropped once the renames are done, then the
  folder set aside is removed; one not wholly removed keeps that name (`prune_item_failed`),
  `install leftovers` lists it, and the next update's `prune` removes it, as it removes every
  `<commit>.pruning-<ms>` folder it finds. A build's own name is free again at once. While
  `install\` or `install\builds\` is a junction or another reparse point, is no folder or cannot be
  read, no build is set aside, nothing of `install\builds\` is removed and no entry is dropped
  (`prune_build_linked` or `prune_item_failed`, `path` that folder). An entry whose commit is not
  40 lowercase hex digits, and any other folder of `install\builds\`, stay as they are. An undo of
  the update writes the listing back as it was before it; an entry whose folder the update removed
  is then dropped by the next update.
- **Renamed program files.** `<file>.old-<ms>` and `<file>.rolledback-<ms>` (`<file>` not empty,
  `<ms>` 1 to 20 decimal digits alone), plain files directly in `runtime\` and `tools\`, not in
  their subfolders; a program folder that is a junction or another reparse point, or no folder, is
  not read and its files stay (`prune_build_linked` or `prune_item_failed`, `path` the folder). A
  file belongs to the newest journalled operation that began at or before its `<ms>`: an update's
  `.old-<ms>` is its own (`op-<ms>`), an undo's or an automatic rollback's `.rolledback-<ms2>` the
  operation undone or rolled back; a `<ms>` before the first journal is an operation of its own.
  Whatever the clock, the files of the update itself stay, those of every operation whose `<ms>` is
  not before the update's (a clock set back), and those of the operation that installed the live
  build; of the operations before the update, the files of the newest that left any stay too, and
  every other one is removed. An undo reverses only the last operation, from that operation's own
  `.old-<ms>`, and a rollback copies from a kept build, so neither reads a file removed. A deploy
  kit's 14-digit stamp (`yyyyMMddHHmmss`) reads as a time after every operation, so such a file is
  never removed.
- **Never touched.** Any other name (`.abandoned-`, `.prev-`, `.new-<ms>.part`,
  `current.json.finished-`, a stamp that is not digits alone), any other file or folder of the
  root, of `install\` or of `install\builds\` (but a build's folder and `<commit>.pruning-<ms>`
  above), the state root, the ledger.
- **What stays, noted, the update done.** A build folder, or one set aside, that is or holds a
  junction or another reparse point, read without following one (`prune_build_linked`, `path` the
  point, `commit_sha`); an item a running process's image is or lies below, by the process probe of
  "Running state" (`prune_item_held`, `path`, `commit_sha` of a build); an item whose removal, or a
  read it needed, fails (`prune_item_failed`, `path`, the OS failure as the cause; a build's folder
  whose rename fails keeps its name and its entry, which the next update tries again); every item
  while that probe fails (`prune_unprobed`, `count` the items left, its failure as the cause: none
  is set aside). The probe runs only when there is something to remove. Each is a `note` of the
  update's done: the update stands, exit 0.
- **The record.** The step's evidence holds `keep_builds`, `keep_operations`, `protected`,
  `builds_removed` (set aside, their entries dropped unless the listing's write failed, noted),
  `builds_unlisted`, `folders_removed` (the folders set aside that were removed, an earlier
  update's included), `files_removed`, `left` (each `{path, why: held | failed | linked, commit,
  failure}`) and `unprobed` (`{count, failure}` or `null`). Each list but `protected` (at most six
  builds) holds its first 64 items, and `<list>_total` its length when it is longer;
  `build_folder_missing`'s `count` is all the entries dropped, its `names` the first 64, and a note
  is made of each item `left` holds. `install status --operation` answers it, the notes are read
  from it (a resumed update answers them too), and the update's answer has no new member. `install
  leftovers` lists what stayed.
- **Older installers.** An installer before 0.12.133 does not read the journal of any update that
  succeeded with one from 0.12.133 on: the step `prune` is unknown to it. So after an update to a
  build before 0.12.133 (a downgrade), the root's own installer refuses `install undo` of it,
  `install status --check-rollback` and the rollback gate (it cannot read the operation that
  installed the live build); and an undo of an update from such a build that stopped once `tools\`
  held that build's programs again leaves an installer that cannot `install resume` or `install
  undo` it. Run those commands with the installer of a kept build of 0.12.133 or later, below
  `install\builds\<commit>\`: an update keeps the build it installed and the build it replaced
  whatever their rank. The journal's shape does not change for older readers.

### Secrets, identifiers, digests

The salt never leaves the configuration file and the candidate. The rescue module's `new`
(Workflow #453 S4) makes a fresh root's salt from 32 bytes of the operating system's generator and
writes it only into the first configuration's part. No device serial is read or
written by any install command. No package digest is computed, pinned or compared; zip SHA-256
values appear only as the download check's evidence.

## Documents

### `install\state.json` (`actingcommand.install-state.v1`)

```json
{"schema_version": "actingcommand.install-state.v1",
 "live": {"commit": "<40 hex>", "operation_id": "op-<ms>" | null},
 "builds": [{"commit": "<40 hex>", "tag": "<tag>" | null, "origin": "release" | "local_build" | "adopted",
             "operation_id": "op-<ms>"}],
 "packs": [{"game": "<id>", "repository": "<owner>/<name>" | null, "commit": "<hex>" | null,
            "tag": "<tag>" | null, "package_range": [min, max] | null}],
 "config_sha256": "sha256:<64 hex>" | null}
```

A root that does without the MCP programs has one more member, `"without": ["mcp"]` ("Without the
MCP programs", since 0.12.195); any other root has none.

`live.operation_id` is the operation that installed the live build (`null` after `adopt`).
Written to `state.json.part`, flushed and renamed; read back by the next command, which refuses
any other schema (`state_invalid`).

### `install\operations\op-<ms>.json` (`actingcommand.install-operation.v1`)

```json
{"schema_version": "actingcommand.install-operation.v1",
 "operation_id": "op-<ms>", "kind": "release_stage" | "adopt" | "update" | "rollback" | "stop" | "start" | "release_hold",
 "root": "<root>", "installer": {"commit": "<40 hex>" | null, "path": "<path>"},
 "inputs": {…}, "plan_id": "plan-<16 hex>" | null, "plan": {…} | null,
 "guards": [], "acknowledged": ["accept_ledger_one_way", …],
 "s0": {"head": 123, "epoch": null, "pauses": null, "instructions": null} | null,
 "previous": {"live": "<40 hex>" | null, "state": {…} | null},
 "steps": [{"n": 1, "kind": "<step>", "target": "<relative path>", "intent": {…},
            "state": "planned" | "started" | "done" | "undone", "evidence": {…} | null}],
 "undo": {"started_at_unix_ms": 0, "finished_at_unix_ms": 0 | null} | null,
 "rollback": {"started_at_unix_ms": 0, "to": "<40 hex>", "failed": ["<check id>"], "reversed_at_unix_ms": 0 | null},
 "result": {…} | null, "finished_at_unix_ms": 0 | null}
```

The Lab's rescue module (LAB-3) adds two members after `installer`, which `actingctl install`
(deleted by LAB-7) never wrote: `"initiator": "<word>"` (lab-two-entries.md §4.1) and `"one_way": true` (a one-way
ledger edge it applied; absent otherwise); its undo record carries `"initiator"` too, and
(Workflow #463 S3-18, since 0.12.69) the undo record of a `pack_place` operation
`"schedule_changes": {"enters": [...] | null, "leaves": [...] | null}` ("The packages the undo of
a placement makes enter or leave scheduling"; absent in a record of any other kind and in one an
earlier build wrote). Kinds
`config_replace` and `pack_place` are the module's, and (Workflow #453 S4) `new`, whose inputs
record the build, the folder it is copied from, the state root and the options, never the salt;
its `record_state` step's undo sets `state.json` aside (there is no previous state); and (Workflow
#453 S9, since 0.12.60) `vision_place` with its step `vision_file`, and (Workflow #513 B1-2, since
0.12.132) the step `apply_change` of a `config_replace` ("Without a restart"), and (#503 INST-KEEP,
since 0.12.133) the step `prune` that ends an update that succeeded ("What an update keeps"). An
older reader that refuses unknown members does not read such a journal; `install-root` does not
change (lab-two-entries.md, open point 5). Every update that succeeds with an installer of 0.12.133
or later journals `prune`, so an installer before it reads none of them; "What an update keeps",
Older installers, says which installer to run then.
LAB-3 fix 1: the evidence of the module's `pause` step carries `"own_pauses": {"reason",
"owner_epoch", "revisions": {"<alias>": <revision>}}`, the pauses it set; with the step's
`drained` it names the instances the module's release may hand back, matched by reason and alias
(fix 2: no start step records it any more, and the epoch and revisions are evidence only; "The
Lab's rescue module").

Workflow #515 START-ROLLBACK: the `rollback` record of a `config_replace` operation's return to
the file it replaced names that file's `sha256:<hex>` as `to` ("The return to the replaced
configuration"); its steps carry `rollback: true`, `reverse_files` too.

Workflow #454 (0.12.59; register §1.348; fix 1): the evidence of a `close` step that is not an
automatic rollback's carries `first_epoch` and, when they apply, `first_epoch_unread` and
`first_epoch_guard` ("The post-start checks (INST-2)"), written by the close of the rescue
module (and of `actingctl install` before LAB-7); a `start` journal's `inputs` may carry `"first_epoch":
true`, carried from the close of the operation that stopped the Runtime. Both are free-form
values every version reads: `s0` and every other member keep the shape they have before 0.12.59,
so an older reader reads such a journal (its `undo`, `resume`, `status` and the S0 a standalone
start judges against included), and `install-root` does not change.

The journal is written `.part` → flushed → renamed before each step starts and after it ends.
`current.json` is written before the first step and renamed `current.json.finished-<ms>` at the
end (also at the end of an undo).

### Steps

Each step has a postcondition checked on the disk or the Runtime; it never trusts the journal's
state alone, so a step repeated after a crash is either already true or done again safely.
Since 0.12.182 (the coordinator's ruling of 12-20), the one exception is an `update apply` or
`rollback apply` that opened its operation just now, its plan having verified the live tree and
the target build under the same writer lock: a `stage_file` or `swap_file` step its journal
records as not started runs without that look first, and a listed file such a swap puts in place
is not hashed again there (its part was; the `verify_tree` step after it hashes it in place; a
manifest is still checked after its swap). `resume` and every other command look first as the
table says, and its postconditions are unchanged.

| Step | Postcondition | `resume` | `undo` |
|---|---|---|---|
| `extract` | the part folder holds the zips' files | extract again into the same part | part → `.abandoned-<ms2>` |
| `copy_build` | the part folder holds the live listed files | copy again | part → `.abandoned-<ms2>` |
| `verify_tree` | every manifest file matches | verify again | — |
| `place_build` | `install\builds\<c>` holds the verified build | finish the rename | `install\builds\<c>` → `<c>.rolledback-<ms2>` |
| `ledger_verify` | the target's verify exited 0 | run again | — |
| `stage_file` | `<dst>.new-<ms>.part` holds the wanted SHA-256 | copy again | part → `.abandoned-<ms2>` |
| `swap_file` | `<dst>` holds the new SHA-256; a replaced file's `.old-<ms>` holds the old one | finish whichever half is missing | `<dst>` → `.rolledback-<ms2>`; `.old-<ms>` → `<dst>`; an added file → `.rolledback-<ms2>`. The configuration and the build manifests: "Stopped while a file is replaced" |
| `record_state` | `state.json` says so | rewrite | rewrite the previous state |
| `pause` | `status` shows the hold on every instance of the intent and every other pause as S0 had it (no Runtime: its pauses persist) | pause what is not yet held | — (the hold stays until `release-hold`; Workflow #515: the step's record kept whole, `kept` beside it, which `release-hold` reads) |
| `close` | no Runtime answers; S0's head recorded | close again | — |
| `start` | a Runtime answers whose owner started at or after the step's first spawn | start again | — |
| `post_check` | — | check again | — |
| `release_hold` | no instance paused with the reason | release again | — |
| `reverse_files` | the previous build verified in place (Workflow #515, a `config_replace`'s return: every swap put back, the last one swapped first) | reverse what is not yet reversed | — |
| `config_swap` | INST-3 | | |
| `pack_item` | INST-4, as `swap_file` per item | | |
| `write_config` | Workflow #453 S4 (`new`): `actingd.config.json` is in place | check the part (written first when it is not there) with the live build's check-config, then rename it in | `actingd.config.json` → `.rolledback-<ms2>`; its part → `.abandoned-<ms2>` |
| `create_state_root` | Workflow #453 S4 (`new`): the state root's folder is there | create it | the folder → `<folder>.rolledback-<ms2>` when the operation made it |
| `create_vision_root` | Workflow #453 S4 fix round 1 (`new`): `<root>\vision` is there | create it | the folder → `vision.rolledback-<ms2>` |
| `apply_binding` | The original command's terminal and the live registration confirm this one private binding change | [Reconcile by id](#conditional-handset-binding), never send again | Return only an unsent change with verified ownership; never reverse a committed apply |
| `apply_group_binding` | One command terminal, the private file and the entire registered group agree | [Reconcile the original group move](#conditional-handset-group-binding), never send again | Never undo one member or reverse a committed group move |
| `vision_file` | Workflow #453 S9: `<dst>` holds the pin's SHA-256; a file of before is kept as `<dst>.old-<ms>` | a part that is not the file set aside `.abandoned-<ms>` and written again; finish whichever half is missing | `<dst>` holding the pin → `.rolledback-<ms2>`; `.old-<ms>` → `<dst>`; a part → `.abandoned-<ms2>` |
| `vision_config` | Since 0.12.205 (`vision place --provider`): `actingd.config.json` is the version with the `vision` section; the one from before is kept as `.prev-<ms>` | check the part (written again when it is not whole), then replace the file in one rename; a finding recorded as `taken_back` goes on taking back | a copy of the operation's version → `.rolledback-<ms2>`, `.prev-<ms>` renamed over `actingd.config.json`; a part → `.abandoned-<ms2>`; refused while another hand's file is there that may name the placed files |
| `apply_change` | Workflow #513 B1-2 (`instance add` without a restart): the Runtime uses the file (`config.selection`), the alias registered and held `instance.added` | fix round 1: the first run's record kept, each later run's added to `resumed`; a refusal recorded: put the file back and end refused; else read the Runtime: none answering, the stopped rule, then done unchecked while the live files are the operation's own, else ended refused ("The base, looked at again"); the file in use, check; else apply again | — before it is sent, after a refusal, or once no Runtime runs (the stopped rule; then the swap is put back); after it is sent while a Runtime answers, refused `change_applied` |
| `prune` | #503 INST-KEEP (an update that succeeded, its last step): no kept build beyond the limits and no folder set aside (`<commit>.pruning-<ms>`) but those that stay noted, the listing without entries whose folder is gone, no renamed program file of an operation it does not keep (fix round 1: the update's own, those not before it, the live build's operation's and the newest before it stay) but those that stay noted | run again from the disk | — (nothing put back) |
| `place_host` | External runners L3 (`external-runner host place`): the version's folder holds the attachment's files and no other, and the part is gone | the part held to the journal's digests, unpacked again when it is not whole, then the rename | the version's folder → `install\runner-hosts\<kind>-<version>.rolledback-<ms2>` when the part is gone |

Workflow #479 INST-H: a `stage_file` or `swap_file` step whose `dst`, `part`, `source` or `old`
is absolute (the private binding file of `instance add --handset` and `instance device`, outside
the root) names that path as it is; a relative one is below the root, as before. Workflow #513
B1-H2 (since 0.12.134): the `apply_change` of an Android handset added without a restart names
the binding file's swap too (`bindings_swap`, before the configuration's), which a refused apply
puts back after the configuration's ("An Android handset without a restart"). Workflow #513 hot slice
1 (since 0.12.196): a `close`, `stage_file` or `swap_file` of `instance add`, `instance remove` or a
change of one entry runs, resumed or not, only while the live configuration is the one its candidate
was composed from ("The base, looked at again").

`<ms2>` is the undo's own Unix milliseconds. Crash points: before the first swap the live tree is
untouched (resume restages, undo abandons the parts); between swaps every file is old or new,
never torn (a rename is atomic), and between the two renames of one swap the live file is its
`.old-<ms>` and the part waits (resume renames the part in, undo renames the `.old-<ms>` back; the
configuration and the build manifests stay at their path, "Stopped while a file is replaced");
after the swaps the new tree is complete and the Runtime stopped (resume finishes, undo rolls
back by record); after the end is journalled and before `current.json` is renamed, resume only
renames it. While `current.json` exists every other mutating
command refuses and the watchdog stands aside (row 7a″). A `.part` of another operation refuses
(`foreign_part`); Tools never removes it.

## Configuration keys

The section `install` of `actingd.config.json` ([runtime-config.md](runtime-config.md), "The
`install` section"; `actingd-config` revision 17, Runtime v0.12.18; revision 18, Runtime
v0.12.19, adds INST-2's `start` and `stop` keys and retires `install.guard.blocked_windows`).
actingd parses and validates it and otherwise
ignores it; the Lab's rescue module (`crates/lab-rescue`) reads it from the root's configuration
file through `actingcommand-runtime-config`. The deadlines of the installer's children are its `child` keys
(INST-1b-F fix round 1, "Children and their deadlines" above). Fixed by this contract, not
tunable: the readiness probe period (500 ms, also the period of the start's memory reads and of
the hold's busy-instance reads), the 2 s clock slack, the layouts, schema names and
file names, the ledger page of the gate (1024 events), and the `actingd-config` revision whose
check-config takes `--install-root` (17). The MCP entry's tunables are its `mcp_entry` keys
("The MCP entry" below).

## The MCP entry (Workflow #421 MCP-ENTRY, Runtime v0.12.18)

Every client (Claude Code, Codex, Antigravity, DSH) starts one stable entry instead of the MCP
server itself. Since Workflow #434 LAB-7 (0.12.168) the first generation (`g1`,
`actingcommand-mcp-entry.exe`, whose child was `actingctl mcp-serve`) is deleted with `actingctl`:
no build carries it, no row plans for it or prints its registration, and a client still
registered with it stops working (register §1.287, "Slice LAB-7", "At deploy"); a client
registers the second generation ("The second generation and its rows" below). The first
generation keeps its description under its own title, since the second is described by how it
differs.

### The first generation (`g1`), deleted by Workflow #434 LAB-7

A record of a program no build carries since LAB-7: nothing in this subsection can be run. Its
form was:

`<root>\mcp-entry\g1\actingcommand-mcp-entry.exe --root <root> --client <name> -- mcp-serve --tier …`

- **What it was.** A small program the Tools half shipped until LAB-7 (listed in its `BUILD-MANIFEST.json`).
  `g1` is the entry's own generation (`--generation` prints it); it changes only when the contract
  between the entry and its children changes (`entry_protocol`, 1 for `g1`). Each generation is a
  program of its own with its own file name, in its own `g<N>` directory: `g1\` only ever holds
  the first program, `actingcommand-mcp-entry.exe`, and `tools\actingcommand-mcp-entry.exe` was
  that first generation in every build up to LAB-7; `g2\` only ever holds the second (below). Nothing
  overwrites a running entry. Placing an entry was a deploy step (`g1\`: a person copied
  `tools\actingcommand-mcp-entry.exe`); placement by `install update` was a follow-up, and that
  step, if it is built, creates under `g2\` only and never writes `g1\`. The second generation
  differs from it as "The second generation and its rows" says.
- **What it did.** It piped JSON-RPC between the client and one current child,
  `<root>\runtime\actingctl.exe` with the words after `--` unchanged (so `--tier` and the client's
  permission scope stayed as they were), and kept the client's handshake to replay it. It watched
  the size and time of `runtime\BUILD-MANIFEST.json` and `runtime\actingctl.exe`; a change that
  stayed put for `install.mcp_entry.settle_ms` made it run
  `actingctl mcp-entry plan --root <root> --entry-protocol 1 --current-build <commit> -- <words>`
  of the current install, never while `install\writer.lock` was held. Whether an unfinished
  operation blocks it is the plan's decision (`operation_unfinished`). The first plan after a
  child started names that child's build only if the install has not changed since the child
  started; otherwise its build is a planned switch. A planned switch whose install changes again
  before its candidate starts is dropped, and the change is planned again once it stays put for
  `settle_ms`, so a candidate never runs a newer file under an older plan's build (#411 P49,
  v0.12.25).
- **The plan** (`actingctl mcp-entry plan`, operation `install_mcp_entry_plan`) printed
  `{switch, reason (build_changed, same_build, no_current_build), build {commit, manifest_sha256},
  child [exe, words…], tunables {poll_ms, settle_ms, verify_timeout_ms, drain_max_ms,
  refused_retry_max_ms}, entry_protocol, outcome}`. It refused with `install_command_refused`:
  `writer_lock_failed`, `operation_unfinished`, `live_build_invalid` / `live_build_modified` (the
  installed files checked against their manifests, as `install adopt` checks them),
  `config_unreadable`, `install_section_invalid`. It reads the configuration before it checks the
  installed files, and every refusal after that read carries `tunables` too. Consecutive refusals
  double the entry's wait before the next plan, from `settle_ms` up to
  `install.mcp_entry.refused_retry_max_ms`.
- **A switch** happens only between calls. Before it, the entry asks the current child
  `actingcommand/entryStatus` (`{outstanding_handles, kinds, handles, calls_in_flight}`: background
  jobs other than runs whose handle went out to the client and whose results were not read yet,
  jobs still running (a run while it is still being submitted), and calls still running); a child
  before v0.12.18 answers "method not found", which counts as none when no call is in flight. A
  `0` counts only if no call reached the child after the question. While some are outstanding the
  switch waits (status `deferred: handles`, with the `handles`, which `ac_get_run` collects); past
  `install.mcp_entry.drain_max_ms` it still waits and the status says so. Run handles are Runtime
  request ids and need nothing. Cursors (`next_cursor` of `ac_events` and similar tools) belong
  to the child that issued them: after a switch they answer `cursor_invalid`, and the caller
  reads again from `after_sequence`. The candidate child gets the client's `initialize` (and
  `notifications/initialized`) or, for a 2026-07-28 client, `server/discover` with the client's
  `_meta`, then `tools/list`; a different protocol version, an error or no answer within
  `install.mcp_entry.verify_timeout_ms` refuses it, and the current child keeps serving; the
  same install is tried once more after `settle_ms`, then not again until it changes. A
  request in flight when its child ends is answered `mcp_entry_outcome_unknown` (since Workflow
  #434 LAB-7, 0.12.168, the first entry is deleted and that code retired; the second generation's
  is `mcp_entry_g2_outcome_unknown`, which a client inspects with `ac_run_show` or `ac_status`)
  and never sent again; the next request goes to a fresh child.
  When the first plan after a fresh child names a build other than its predecessor's, the client
  gets the change notice below.
- **The notice.** Legacy clients get `notifications/tools/list_changed` (the entry answers their
  `initialize` with `capabilities.tools.listChanged: true`). 2026-07-28 clients get the same
  notification on each `subscriptions/listen` stream that asked for `toolsListChanged`, with
  `_meta["io.modelcontextprotocol/subscriptionId"]`; the entry acknowledges and owns those streams
  across children. Whether `tools/list` followed is recorded.
- **Status.** Each entry writes `<root>\mcp-entry\state\entry-<pid>.json`
  (`actingcommand.mcp-entry-status.v1`): generation, pid, the process's creation time as the
  operating system reports it (`process_created_at_unix_ms`, Unix ms; `null`, with an error line
  on the entry's stderr, when it did not say; #411 P49, v0.12.25), client, protocol, child (pid,
  build, since), previous children, last switch, deferral, last candidate failure, last plan,
  notice and whether `tools/list` followed, and the client's refresh entry (`tools_list_changed`
  for Claude Code, `codex_reload`, `antigravity_refresh`, `dsh_plugin_reload`, else
  `client_restart`). `actingctl mcp-entry list --root <root> [--all]` (operation
  `install_mcp_entry_list`) printed them, as the rescue row `mcp entries [--all]` lists them now
  (below), with `stale` when the entry is gone: no process runs with
  its pid, or the one that does is another, since Windows reuses pids. That process's creation
  time differs from `process_created_at_unix_ms`, or, in a file without it (an entry before
  v0.12.25), is later than `started_at_unix_ms`, which the entry read after it was created. Only
  `--all` lists stale ones. A process probe that cannot decide (a session without elevation is
  refused the query for a process of another account) answers only its own row, which is listed
  with or without `--all`: `stale: null` and `probe_failed` (`{outcome}`: `process_probe_failed`,
  `pid`, caused by the probe's reason). The answer then has `warnings` with one
  `process_probe_failed` caused by each of those rows' failures (#411 P49 fix round 1, review
  M1). Nothing deletes a status file.
- **Registration.** `actingctl mcp-config --client claude|codex|antigravity|dsh --entry --root
  <root> [--tier …]` printed the snippet; it wrote no client file.

### The second generation and its rows

- **The second generation** (Workflow #434 LAB-5G5a, 0.12.57; the coordinator's ruling of
  2026-11-12 on board #434, which replaces ruling 6 of 6775192250). A second program,
  `actingcommand-mcp-entry-g2.exe`, the first generation's code with these differences only:
  `<root>\mcp-entry\g2\actingcommand-mcp-entry-g2.exe --root <root> [--client <name>] -- [<server words>…]`.
  - `--generation` prints 2, and it asks for `entry_protocol` 2.
  - Its child is `actinglab-mcp.exe`, looked for at each fresh start in `<root>\runtime\`, then in
    `<root>\tools\`, with every word after `--` unchanged and none required (`--tier` reaches the
    server, which refuses it). `--client` stays the entry's: the status file's `client` and the
    refresh entry, as for `g1`; no child is given it.
  - It watches the size and time of `runtime\BUILD-MANIFEST.json` and of the `actinglab-mcp.exe`
    it would start now (not `runtime\actingctl.exe`).
  - Its plan is `actinglab.exe --json mcp plan --entry-protocol 2 [--current-build <commit>]`,
    that program found the same way, with no `--root` (the rescue module acts on the root of the
    program that runs it) and no server words; the last line printed is the answer. Of the answer
    it reads `entry_protocol` (2; any other value makes the answer a refusal), `switch`, `build
    {commit, manifest_sha256}`, `child[0]` (the server program to start; the rest of `child` is
    not read, and the entry's own words follow it), `tunables` (the five members above; a
    refusal's too) and `outcome` (kept in the status file's `last_plan`); `reason` is not read.
    The rescue row `mcp plan` answers it (LAB-5G5b, the last bullet of this section).
  - Its own refusals are `mcp_entry_g2_outcome_unknown` (inspect with `ac_run_show` or
    `ac_status`), `mcp_entry_g2_child_unavailable` and `mcp_entry_g2_usage_invalid`: the meanings
    of `g1`'s three codes, owned by the second program.
  - Its status file is the same file with the same members, `<root>\mcp-entry\state\entry-<pid>.json`
    (`actingcommand.mcp-entry-status.v1`), with `entry_generation` and `entry_protocol` 2, so
    `mcp entries` lists both generations' entries side by side.
  - No release or Tools archive carries it before the packaging slice (LAB-5G6), and placing it in
    `g2\` is a manual step until an installer step exists. `actingctl mcp-serve` and
    `actingctl mcp-entry plan --entry-protocol 1` went with actingctl (LAB-7, 0.12.168), after the
    owner's registrations moved to `g2\`.
- **The rescue module's rows** (Workflow #434 LAB-5G5b, 0.12.57; register §1.287, "Slice
  LAB-5G5b"). Three rows of the operation table, read only, which `actinglab <row>` and `actinglab
  serve --stdio` serve on the root of the `actinglab.exe` that runs them (no `--root`, "The Lab's
  rescue module"). The first generation has no row: its plan, list and registration were
  actingctl's (`mcp-entry plan|list`, `mcp-config --entry`) and went with it (LAB-7).
  - **`mcp plan --entry-protocol 2 [--current-build <commit>]`** is the second generation's plan
    (operation `install_mcp_entry_plan`), and answers exactly what that entry reads: `{switch,
    build {commit, manifest_sha256}, child [server], tunables {poll_ms, settle_ms,
    verify_timeout_ms, drain_max_ms, refused_retry_max_ms}, entry_protocol 2, outcome}`, no
    `reason` and no other member. `switch` is true when `--current-build` names another build
    than the installed one (case-insensitive), false when it names the installed one or is not
    given. `child` has one element and takes no words: the server program `actinglab-mcp.exe` of
    the installed build, `<root>\runtime\actinglab-mcp.exe` when the Runtime member's manifest
    lists it, else `<root>\tools\actinglab-mcp.exe` when the Tools member's does (where the entry
    itself looks, in its order; a listed file is checked against its manifest with the rest of
    the build). Its rules and refusals are the first generation's plan's: the same order of
    checks, `layout_ab_unsupported`, `not_single_location`, `config_unreadable`,
    `install_section_invalid`, then with `tunables` `operation_unfinished`, `writer_lock_failed`,
    `live_build_invalid`, `live_build_modified`. A build whose manifests list no
    `actinglab-mcp.exe` (every build before the packaging slice) refuses
    `install_command_refused` with `install_refusal` `mcp_server_not_in_build` (`commit_sha` the
    build, `path` the last place looked), with `tunables`: never a path that does not exist,
    never `actingctl.exe`. Another `--entry-protocol`, the first generation's 1 included, is refused
    `actingctl_usage_invalid` (`--entry-protocol`, `not_recognised`).
    A root that does without the MCP programs refuses `mcp_not_installed` instead ("Without the MCP
    programs", below), with the same members and `tunables`, once its live build verified.
  - **The sample.** `crates/lab-rescue/tests/fixtures/mcp-plan-entry-protocol-2.json` is one
    answer of `mcp plan`, for a made-up root `C:\ActingCommand` whose build carries the server in
    its Tools member and a current build of another commit. The row's test produces it from such
    a root and compares; the second generation's test reads the same file with the entry's own
    reader and accepts it. The file is the contract between the two programs: a change to what
    the row answers or to what the entry reads changes it, and both tests.
  - **`mcp entries [--all]`** (operation `install_mcp_entry_list`) lists the entries' status files,
    both generations side by side (the same file, the
    same members), each row with `generation` when its file states one (`entry_generation`).
  - **`mcp config --client claude|codex|antigravity|dsh [--list <module>[,<module>...]]`**
    (operation `install_mcp_config`) prints the second generation's registration snippet, in
    the shape the first generation's registration had:
    `<root>\mcp-entry\g2\actingcommand-mcp-entry-g2.exe --root <root> --client <client> --`, no
    `--tier` (the server has no tiers), and `--list <modules>` after `--` when `list` is given.
    `list` takes the
    server's `--list` words, the ids of the table's module rows of role `operations`: another
    word, an empty one or no word is refused `not_recognised`, a word twice `repeated`, each as
    `actingctl_usage_invalid` naming `--list`; an unknown client `--client` `not_recognised`. The
    answer is `{client, entry, snippet}` (the snippet's text as the client takes it); it writes no
    client file and reads none. While the program is not placed in `g2\`, the answer still gives
    the snippet and carries the warning `install_caveat_noted` (`install_caveat`
    `mcp_entry_not_placed`, the program as `path`), a `note` of its outcome and its `warnings`.

### Without the MCP programs

Since 0.12.195 (the owner's decision that the installation wizard asks whether an agent will use
MCP). `new` and `adopt` take `--mcp true|false`. With `false` the root does without two files of its
Tools member, `actinglab-mcp.exe` and `actingcommand-mcp-entry-g2.exe`; `actinglab.exe`, the command
line, is always there. Without the option `new` places them, and `adopt` goes by what the root has
recorded, a root not adopted yet having to hold them.

- **The record** is `install\state.json`'s `without`, `["mcp"]`, written only by such a root; every
  update, rollback, undo and stage keeps it. A `state.json` that cannot be read, this member's value
  included, refuses (`state_invalid`); it is never taken for a root that made no choice. `op status`
  answers the same member, absent when there is none. A build before 0.12.195 does not know the
  member, so its installer refuses such a root (`state_invalid`): after a rollback to one, run a later
  kept build's own `install\builds\<commit>\tools\actinglab.exe`, which acts on this root.
- **A `state.json` that cannot be read** is set aside by hand and written anew by `adopt`, with
  `--mcp false` on such a root (without it the missing files refuse `live_build_modified`). It then
  lists the live build alone: no rollback until the next update.
- **The checks.** Every check of the live tree (the plan of an update or a rollback, `verify_tree`,
  an automatic rollback, `undo`, `up`, `mcp plan`) and of a kept build that is to be installed leaves
  the two files out, there or not. An update or a rollback never puts them back: its plan lists them
  as `not_placed` (`tools/<file>`, absent from any other plan). A copy a hand put into `tools\` is not
  the installer's: it is listed in `extra` and neither replaced nor updated.
- **`mcp plan`** refuses `mcp_not_installed`: the installation is whole and chose to do without.
- **The kept builds.** `tools\` only is meant. A kept build that `new` or `release stage` made holds
  the two files, and started by hand from `install\builds\<commit>\tools\` they work: this is a
  choice, not a lock. The build that `adopt --mcp false` keeps is a copy of the live tree and holds
  neither, though its manifests list them; updates, rollbacks and undos on that root take it as it
  is, while `release stage` of that very commit refuses it (`build_invalid`). Whatever puts the
  programs in later needs a whole build of the same commit as its source and, without one, has to
  name the files that are missing.

## Outcome codes

Registered by INST-0 in `contracts/outcome-codes/actingctl.json` (owner `actingctl`, `ladder_class`
`none`: request refusals and configuration of the person's own installer, decision-table row 7)
and `actingd.json` (`check_config_install_root_invalid`). Folded by ruling 54 (#420 S4, Alice:
「54就是按推荐做」): one domain code per kind of outcome; the value `operation`, a location
the fragment registers, names the command.

| Code | Category | Values |
|---|---|---|
| `install_command_done` | success | `operation`; `installation_changed` on a mutating command (`false`: nothing to do); `install_operation_id`, `commit_sha`, `tag`, `plan_id`, `count`, `game`, `alias`, `path`, `pid`, `owner_epoch`, `log` as the command has them |
| `install_caveat_noted` | warning | `operation`, `install_caveat`; `commit_sha`, `count`, `game`, `package_id`, `config_key`, `path`, `names` (Workflow #463 S3-18) as the caveat has them |
| `install_command_refused` | error | `operation`, `install_refusal`; `release_checks`, `rollback_gate_parts`, `ledger_sequence`, `install_guards`, `plan_id`, `install_operation_id`, `commit_sha`, `path`, `pid`, `count`, `files`, `game`, `package_id`, `alias`, `aliases`, `config_key`, `hold_reason` (LAB-3), `server` and `instance_index` (INST-5), `free_bytes` and `limit_bytes` (#503 INST-DISK) as the reason has them |
| `install_operation_interrupted` | fatal | `operation`, `install_operation_id`: a step failed after a change on disk; the journal names `resume` and `undo`, and until one runs the root cannot run normally |
| `watchdog_installer_unfinished` | warning | `install_operation_id` when known: the watchdog's decision row 7a″, also the cause of `start_runtime_refused` |
| `check_config_install_root_invalid` (actingd) | error | `path`: `--install-root` names no install root |

- **Locations** (`operation`): `install_release_verify`, `install_release_stage`,
  `install_adopt`, `install_update_plan`, `install_update_apply`, `install_rollback_plan`,
  `install_rollback_apply`, `install_undo`, `install_resume`, `install_status`,
  `install_leftovers` (INST-1); `install_stop`, `install_start`, `install_release_hold`,
  `install_guards_report` (INST-2); `install_config_show`, `install_config_diff`,
  `install_config_set`, `install_config_bind`, `install_config_policy`,
  `install_config_lab_options`, `install_config_commit_plan`, `install_config_commit_apply`,
  `install_config_discard`, `install_config_restore` (INST-3); `install_pack_place`,
  `install_pack_remove_plan`, `install_pack_remove_apply`, `install_pack_restore` (INST-4);
  `install_instance_add`, `install_instance_remove` (INST-5); `install_new` (INST-6). INST-4's
  `install_pack_plan` is retired in 0.12.180 (Workflow #378, the coordinator's ruling of 12-20):
  `install pack plan` was not built, and the rescue module's `place --plan` answers
  `install_pack_place`.
- **Workflow #429 R-15b** (since 0.12.35) registered the codes and words of the A/B layout, which
  Workflow #429 AB-1 (0.12.78) removes with it. What stays: the keys `attempt_phase`,
  `hold_reason`, `s0_from`, `player_hold_range`, `confirm_argv`, `child_pid`, `child_state`,
  `child_exit_code`, `inherited_sha256`, `active_sha256` and `install_member` with the
  vocabularies `install_attempt_phase`, `entry_child_state` and `install_member` they name (the
  key table only grows); `release_check` `selection_schema_mismatch` ("Release verify and
  stage"); `install_guard` `player_holds` ([player-hold.md](player-hold.md), "Interactions"),
  which no guard list of this build evaluates; and the single location's words of two
  vocabularies:
  - vocabulary `install_operation_kind`: `release_stage`, `adopt`, `update`, `rollback`, `stop`,
    `start`, `release_hold`; the rescue module's composites add (Workflow #434 LAB-3, since
    0.12.48) `config_replace`, `pack_place`, its new row (Workflow #453 S4, since 0.12.60) `new`,
    its vision place row (Workflow #453 S9, since 0.12.60) `vision_place`, and its host place row
    (External runners L3, since 0.12.198) `runner_host_place`, which a build before it does not read.
  - vocabulary `install_step_kind`: `extract`, `copy_build`, `verify_tree`, `place_build`,
    `pause`, `close`, `ledger_verify`, `stage_file`, `swap_file`, `record_state`, `start`,
    `post_check`, `release_hold`, `reverse_files`; the rescue module's place composite adds
    (Workflow #434 LAB-3, since 0.12.48) `pack_item`, its new row (Workflow #453 S4, since
    0.12.60) `write_config`, `create_state_root` and (fix round 1) `create_vision_root`, and its
    vision place row (Workflow #453 S9, since 0.12.60) `vision_file` and (since 0.12.205)
    `vision_config`, whose journal a build before it refuses at load; the step `apply_change` of a
    `config_replace` without a restart (Workflow #513 B1-2, since 0.12.132; listed in 0.12.180);
    an update's `prune` (#503 INST-KEEP, since 0.12.133); a host's `place_host` (External runners L3,
    since 0.12.198).
- **`install_refusal`, INST-2**: `runtime_not_running`, `runtime_stop_failed`,
  `post_check_failed`, `deploy_rolled_back` ("Formal stop, start and the hold").
- **Workflow #434 LAB-3** (since 0.12.48; "The Lab's rescue module"): `install_caveat`
  `guard_failed` (`install_guards`); `install_refusal` `hold_not_owned` (fix 1; `hold_reason`,
  `count`, `aliases`), which only the rescue module answers; `install_command_refused` takes the
  existing key `hold_reason`.
- **Workflow #421 INST-5** (since 0.12.52; "Instances, the first slice"): `install_command_refused`
  takes the existing keys `server` and `instance_index` (`instance_invalid`); no code, location,
  key or word is new.
- **Workflow #434 LAB-5G5b** (since 0.12.57; "The MCP entry", "The rescue module's rows"): the
  location `install_mcp_config` (the rescue module's `mcp config`); `install_refusal`
  `mcp_server_not_in_build` (`commit_sha`, `path`), which only the rescue module's `mcp plan`
  answers; `install_caveat` `mcp_entry_not_placed` (`path`). `mcp plan` and `mcp entries` answer
  with the existing locations `install_mcp_entry_plan` and `install_mcp_entry_list`; no code or key
  is new.
- **Without the MCP programs** (since 0.12.195): `install_refusal` `mcp_not_installed` (`commit_sha`,
  `path`), which only the rescue module's `mcp plan` answers; no code, location or key is new.
- **Workflow #453 S5 and S6** (since 0.12.59; "The composition after a placement", "`place` while
  the Runtime is stopped"): with no Runtime answering, `install_pack_place` refuses with the
  existing `runtime_running` (`path`, `pid`), `owner_lock_held` (`path`) and
  `processes_unreadable`, no longer `runtime_not_running`; no code, location, key or word is new.
- **Workflow #453 S7** (since 0.12.60; "The Lab's rescue module", `vision manifest` and `vision
  check`): the locations `install_vision_manifest` and `install_vision_check`; `install_refusal`
  `vision_report_unanswered` (fix 1: either row, and since S9 `vision place`; actingd gave no usable report: its outcome or
  the child's failure as the cause, or `timeout_ms` for a child ended at its bound or at the
  `vision check` row's limit) and `vision_root_unresolved` (`vision check`, and since S9 `vision place`: actingd refused
  at a stage where it loads, assembles or resolves the vision configuration, `config_load`,
  `config_assemble` or `config_vision` (fix 2), its outcome as the cause), and `install_caveat`
  `vision_incomplete` (`count`), which only these rows answer; the existing `config_unreadable`
  and `pack_invalid` (`game`, `path`, `timeout_ms`) for the standard-pack root and a game root's
  check; no code or key is new here (actingd's `vision_manifest_reported` and
  `vision_check_completed` are actingd's own).
- **Workflow #453 S4** (since 0.12.60; "Fresh root"): the location `install_new` (registered by
  INST-0) is answered, by the rescue module's `new` only; `install_refusal` `root_not_empty`
  (`path`, and `install_operation_id` for a root holding an unfinished `new`) and
  `state_root_not_empty` (`path`), which only `new` answers; the existing `release_check_failed`,
  `build_invalid`, `interface_edge`, `config_refused_by_target`, `check_config_unanswered`,
  `owner_lock_held`, `runtime_running` and `processes_unreadable`, and the caveat
  `release_unconfirmed`; the operation kind `new` and the step kinds `write_config`,
  `create_state_root` and (fix round 1) `create_vision_root`; no code or key is new.
- **Workflow #453 S9** (since 0.12.60; "The Lab's rescue module", `vision place`): the location
  `install_vision_place`; `install_refusal` `vision_source_invalid` (`path`), which only this row
  answers; the operation kind `vision_place` and the step kind `vision_file`; it answers the
  existing `vision_root_unresolved`, `vision_report_unanswered` (`timeout_ms`),
  `owner_lock_held`, `runtime_running`, `processes_unreadable`, `operation_unfinished`,
  `writer_lock_failed` and `post_check_failed` (`count`); no code or key is new.
- **Workflow #453 S1** (since 0.12.60; "Instances, the first slice", "A first row"):
  `install_instance_add`'s `instance_invalid` gives the existing key `config_key` two more
  values, `policy` and `policy.resources.hosts`, beside those it gave before; no code, location,
  key or word is new.
- **Workflow #453 S3** (since 0.12.60; "Instances, the first slice", "While the Runtime is
  stopped"; "The Lab's rescue module", "The composites" and "A hand-back the Runtime answers by
  holding the instance again"): with no Runtime answering, `install_instance_add` refuses with the
  existing `runtime_running` (`path`, `pid`), `owner_lock_held` (`path`) and
  `processes_unreadable`, no longer `runtime_not_running` (which it still answers when a Runtime
  ran at its first read and none answers at the commit), and `install_config_replace` and
  `install_config_restore` refuse with the same three, as do `install_resume` and
  `install_undo` of a `config_replace` begun while no Runtime answered (fix 1); no code,
  location, key or word is new.
- **Workflow #453 S12** (since 0.12.60; "The Lab's rescue module", `state-root claim`): the
  location `install_state_root_claim`; `install_refusal` `state_root_claim_unanswered` (actingd
  gave no report: the child's failure as the cause, or `pid` and `config_key` for a child left
  running at its deadline) and `install_caveat` `fingerprints_discontinuous` (`path` the kept
  record), which only this row answers; the existing `owner_lock_held`, `runtime_running` and `processes_unreadable`
  for its stopped rule; no code or key is new.
- **Workflow #463 S3-2** (since 0.12.64; "The Lab's rescue module", "The authorization a
  placement names"): `install_refusal` `place_authorization_missing`, `place_enables_mismatch`
  (the answer's `expected` and `given`, not values) and `place_enables_unknown` (no cause is
  attached: why the lists cannot be stated is in the plan's `schedule_changes` beside the outcome,
  whose `unread` names the refusal, `standard_pack_root_invalid` at the file), each with `plan_id`
  and `game`, which only `install_pack_place` answers, each before the hold and any write; the
  existing `actingctl_usage_invalid` (`unusable`, `wrong_type`) for a malformed `--authorization`
  or `--enables`; no code, location or key is new.
- **Workflow #463 S3-18** (since 0.12.69; "The Lab's rescue module", "The packages the undo of a
  placement makes enter or leave scheduling"): `install_caveat` `undo_enters_scheduling` (`game`,
  `names` the packages that enter, sorted) and `undo_scheduling_unknown` (`game`, the failure of
  the game root as the undo leaves it as its cause; fix round 1: no cause when an undo run again
  after it stopped, its plan form or `op resume` answers it from the undo record, whose lists are
  `null`), each a warning, exit 0, a note of
  `install_command_done` of `install_undo` of a `pack_place` operation, done or planned
  (`--plan`), which only the rescue module answers; `install_caveat_noted` takes the existing key
  `names`; the existing `actingctl_usage_invalid` (`unusable`, `--plan`) for `--plan` of another
  kind of operation; no code, location or key is new.
- **`install_caveat`, INST-2**: `start_stalled`, `stop_terminal_unconfirmed`; the third,
  `runs_not_continued` (runs a hold's drain stopped at a checkpoint), was removed from the
  vocabulary by HOLD-WAIT with its source: a tool's hold stops no run, so no answer carries it.
- **`install_refusal`**: `not_single_location`, `layout_ab_unsupported`, `not_adopted`,
  `state_invalid`, `operation_unfinished`, `foreign_part`, `writer_lock_failed`,
  `release_check_failed`, `live_build_invalid`, `live_build_modified`, `build_not_kept`,
  `build_invalid`, `config_unreadable`, `install_section_invalid`, `config_refused_by_target`,
  `check_config_unanswered`, `config_base_changed`, `lab_options_locked`,
  `catalog_plan_unexpected`, `runtime_running`, `owner_lock_held`, `processes_unreadable`,
  `running_image_blocks`, `interface_edge`, `ledger_verify_failed`, `ledger_head_unreadable`,
  `plan_changed`, `rollback_gate_failed`, `guard_failed`, `runtime_start_failed`,
  `pack_invalid`, `pack_binding_broken`, `pack_maintenance_drift`, `instances_not_idle` (the
  instances stay paused), `instance_invalid`. Nothing changed, but what the reason says.
- **Workflow #479 INST-H** (since 0.12.117; "A handset", "What device drives an instance"): the
  location `install_instance_device`; `install_refusal` `instance_instruction_conflict`
  (`alias`, `config_key`; nothing written) and `swap_not_reversed` (fix round 1: `files`, each
  file of the two swaps and each copy kept; the cause of `install_operation_interrupted`); fix
  round 1: `bindings_changed` (`path` the binding file), `device_change_unrecorded` (`alias`) and
  `device_change_backup_unusable` (`alias`, `install_operation_id`, `path` the copy); no key is
  new. Workflow #479 INST-HA (since 0.12.126; "An Android handset"): `device_group_unsupported`
  (`alias`, `config_key` `device_group`; nothing read or written); no key is new. Workflow #437
  AG-2 (0.12.135) retired it, with no compatibility: an Android handset joins a device group.
- **Conditional handset binding**: location `install_instance_binding`, with `install_refusal`
  `binding_ticket_changed` (the reviewed version changed), `binding_source_invalid` (not an
  eligible ungrouped handset), `binding_target_invalid` (the chosen USB key does not identify
  one available phone of the same system), `binding_not_submitted` (an unsent change was
  returned to its original state) or `binding_outcome_unconfirmed` (the original apply
  cannot yet be reconciled, a cause of `install_operation_interrupted`). A refusal returned
  after the file was put back keeps `config_refused_by_target` and the Runtime's cause.
- **Conditional handset group binding**: location `install_instance_group_binding`, with the
  same five refusal words. `binding_source_invalid` concerns the entire named group, including
  its exact ordered membership. `binding_target_invalid` also rejects the source phone.
  `binding_outcome_unconfirmed` includes a move lacking proof for even one member.
- **Workflow #513 B1-2** (since 0.12.132; "Without a restart"): `install_refusal`
  `change_applied` (`alias`, `install_operation_id`; the undo of an `instance add` whose apply was
  sent while a Runtime answers, nothing moved) and the journal step `apply_change`; fix round 1:
  `instance add` answers the existing `config_base_changed` (`path` the live file; it changed since
  the candidate was composed, nothing held, swapped or journalled) and, for a refused apply whose
  file another hand replaced, the existing `swap_not_reversed` (`files`) as a link of
  `config_refused_by_target`; no code or key is new.
- **Workflow #513 B1-H2** (since 0.12.134; "An Android handset without a restart"): fix round 1:
  a refused apply that leaves a file another hand replaced answers `config_refused_by_target` with
  the existing `files` (each file of the two swaps as it is now, its `.prev-<ms>` and its part)
  beside the `swap_not_reversed` link of each such file, and the existing `next` with `undo`; no
  code or key is new.
- **Workflow #513 hot slice 1** (since 0.12.196; "The base, looked at again"): the existing
  `config_base_changed` (`path`) also ends an operation of `instance add`, `instance remove` or a
  change of one entry before its swap, `op resume`'s run too, and, like the existing
  `bindings_changed` (`path`), an `op resume` that finds no Runtime and another hand's file in place
  of the operation's; `next` has the form `instance_remove`, and the answer of a change that dropped
  an instruction the member `optional_revert` (`config_set`, `note`) beside `next`; no code, location
  or key is new.
- **#503 INST-DISK** (since 0.12.132; "The state disk before a restart"): `install_refusal`
  `state_disk_low` (`path`, `free_bytes`, `limit_bytes`) and `state_disk_unreadable` (`path`,
  `limit_bytes`, the read's failure as the cause), of `install_update_plan`,
  `install_update_apply`, `install_rollback_plan`, `install_rollback_apply`, `install_deploy` (its
  detached form), `install_config_replace`, `install_config_restore`, `install_instance_add` and
  `install_instance_device`; `install_command_refused` takes the existing keys `free_bytes` and
  `limit_bytes`; the existing `config_unreadable` (`config_key` `capacity_thresholds`) for a line
  actingd would refuse; no code, location or key is new.
- **#503 INST-KEEP** (since 0.12.133; "What an update keeps"): `install_caveat`
  `build_folder_missing` (`count`, `names`), `prune_item_held` (`path`, `commit_sha` of a build),
  `prune_item_failed` (`path`, the OS failure as the cause), `prune_build_linked` (`path`,
  `commit_sha`) and `prune_unprobed` (`count`, the probe's failure as the cause), each a note of
  `install_command_done` of `install_update_apply` (and of `install_resume` through its `related`
  link); the journal step `prune`; no code, location or key is new.
- **C2 fix round 1** (since 0.12.145; "`place --check`"): `install_caveat` `check_not_evaluated`
  (`game`, `count`, `names` the rows), a note of the top of `place --check` with a row
  `not_evaluated`; no code, location or key is new.
- **INSTALL-BUSY** ("Formal stop, start and the hold", `release-hold`; "Running images"):
  `install_refusal` `hold_release_refused` (`alias`, none for the global pause; the answering
  Runtime's refusal the cause) of every release of a hold; such a release answers the existing
  `instances_not_idle` (`hold_reason`, `aliases`, `count`) for a busy device and
  `runtime_not_running` (`alias`) only for a resume no Runtime answered, every other pause not
  handed back a `related` link; the plan's `running.renamed_helpers` (rows as `running.renamed`'s);
  no code, location or key is new.
- **LAB-DECOUPLE** (since 0.12.190; "Running images"): the plan's `running.renamed_lab` (rows as
  `running.renamed`'s); no code, location or key is new. Fix 1 ("An actingd that is not the
  Runtime"): the existing `running_image_blocks` for one (`running.blocked`'s row with `parent_pid`
  and `parent_path`), the answer's `blocked_by`, and `install status`'s `lab_on_old_images`; no code,
  location or key is new.
- **Workflow #515 START-ROLLBACK** ("The return to the replaced configuration"): a
  `config_replace` operation's return whose every step ran answers `install_refusal`
  `config_rolled_back` (fix round 1; `install_operation_id`, caused by the new start's
  `runtime_start_failed` with `path` and the start path's code as its cause), which only the rescue
  module answers; a return whose own start ends answers the existing `runtime_start_failed` of that
  start (`path`, the start path's code as its cause), one with a file it cannot put back the
  existing `swap_not_reversed` (`files`, the cause of `install_operation_interrupted`), and each
  the result's `rollback`; no code, location or key is new. Fix round 2: a close of the return
  refused is `install_operation_interrupted` caused by the close's existing refusal
  (`runtime_stop_failed`, `runtime_running`, `owner_lock_held`, `processes_unreadable`), and
  `install undo` answers the existing `swap_not_reversed` (`files`, caused by `build_invalid`) for a
  swap whose kept copy is gone; no code, location or key is new.
- **External runners E2** (since 0.12.190; "The external runners of a configuration"): the
  locations `install_external_runner` and `install_external_runner_check`; `install_refusal`
  `runner_not_registered` (`path`, `external_runner`), which only `external-runner check` answers;
  `install_command_refused` takes the existing key `external_runner`; the existing
  `config_unreadable`, and `external_runner_unavailable`, the start's warning, as the check's top;
  the vocabulary `config_in_effect`, the words of the answers' `in_effect`; no code or key is new.
- **External runners E3** (since 0.12.191; "Changing one external runner"): the locations
  `install_external_runner_add`, `install_external_runner_remove` and
  `install_external_runner_update`; `install_refusal` `runner_exists` (`path`, `external_runner`),
  `runner_declaration_invalid` (`path`, `json_pointer`), `runner_file_unmatched` (`path`,
  `json_pointer`), `runner_files_too_many` (`path`, `count`, `limit_count`) and `runner_entry_changed`
  (`external_runner`, `expected_sha256`, `actual_sha256`), each before anything is written, and
  `runner_not_registered` of a removal and an update too; `install_command_refused` takes the
  existing keys `json_pointer`, `limit_count`, `expected_sha256` and `actual_sha256`, and
  `install_command_done` `external_runner`; the existing `config_refused_by_target`,
  `interface_edge`, `config_base_changed`, `post_check_failed`, `operation_unfinished` and the stopped
  rule's three; no code or key is new.
- **External runners L1** (since 0.12.194; "Changing one external runner", *Attached to an
  application*): `install_refusal` `runner_home_in_use` (`path`, `external_runner`, `alias`,
  `json_pointer`), `runner_kind_in_use` (`alias`, `external_runner`), `runner_home_unrelated` (`path`,
  `external_runner`, caused by the reader's `config_value_invalid` or with `json_pointer`),
  `runner_file_changed` (`path`, `external_runner`, `expected_sha256`, `actual_sha256`) and
  `runner_home_left_named` (`path`, `external_runner`, `json_pointer`), each before anything is written;
  the existing `instance_invalid` of `add`, `update` and `instance remove`, and `interface_edge` with
  the edge `runtime_reads_attachment` of `actingd-config`; no code, location or key is new.
- **External runners L2** (since 0.12.196; "Knowing a program by its folder"): the location
  `install_external_runner_inspect`; `install_refusal` `runner_not_recognised` (`path`, `count`,
  `json_pointer`) and `runner_kind_ambiguous` (`path`, `count`), of `external-runner inspect` and `add`,
  the first of `update` too, and `runner_home_of_host` (`path`, `json_pointer`) of `add` and `update`,
  which an `inspect` shows as `add_refused`; a version's file that is too large is the existing
  `mcp_file_too_large` (`path`, `limit_bytes`) as the `cause` of `version`; no code or key is new.
- **External runners L3** (since 0.12.198; "The hosts placed in the root"): the locations
  `install_external_runner_host_place` and `install_external_runner_host_list`; `install_refusal`
  `runner_host_attachment_invalid` (`runner_host_problem`, `path`, and as the problem has them
  `json_pointer`, `count`, `limit_count`, `limit_bytes`, `expected_sha256`, `actual_sha256`) and
  `runner_host_version_exists` (`path`, and the answer's `compared`) of the first, and `runner_host_version_in_use` (`path`,
  `external_runner`, `alias`) of its `undo`; the key and the vocabulary `runner_host_problem`; the
  operation kind `runner_host_place` and the step kind `place_host`; the existing
  `runner_declaration_invalid`, `operation_unfinished` and `config_unreadable`; no code is new.
- **An instance without an emulator** (since 0.12.200; "An instance the start left without an
  emulator"): `install_caveat` `emulators_unresolved` (`count`, `names` the aliases), a note of the
  outcome of every operation whose start left one, done or refused; no code, location or key is new.
- **A handset without a phone** (since 0.12.205; the section of that name): `install_caveat`
  `handsets_unbound` (`count`, `names` the aliases), a note of the outcome of `up`, `deploy`, `rollback`,
  `config replace` and `config restore`; no code, location or key is new.
- **Workflow #453 P3** (since 0.12.205; "The packages its server declares"): `install_caveat`
  `default_packages_undeclared` (`game`, `path`, `names`), a note of every answer of `instance add` that
  has `added`; no code, location or key is new.
- **A removal that went back after a failed start** (since 0.12.205; "Settling a change whose Runtime is
  gone"): `install_caveat` `pause_may_be_dropped` (`names` the application), a note of the outcome of the
  `op resume` or `undo` that put the file from before back; no code, location or key is new.
- **`install_caveat`**: `release_unconfirmed`, `mcp_clients_on_previous_build`,
  `pack_declaration_unknown`, `post_check_mismatch`, `restart_required`,
  `config_overridden_by_instruction`, `pack_restart_needed`, `pack_full_check_skipped`,
  `open_time_from_other_build` (INST-1b-F: the rollback gate judged another build's open),
  `check_config_without_install_root` (INST-1b-F fix round 1: the target's check-config ran
  without `--install-root`).
- **Keys**: `install_operation_id` (id), `plan_id` (id), `install_refusal` (vocabulary
  `install_refusal`), `install_caveat` (vocabulary `install_caveat`), `release_checks` (list of
  `release_check`), `rollback_gate_parts` (list of `rollback_gate_part`), `ledger_sequence`
  (integer), `install_guards` (list of `install_guard`); the rest are existing keys.

A refusal's causes chain the Runtime's or the contract's own code: check-config's outcome, the
start path's code, a child process's failure (`foreign_other_error`), an OS error
(`foreign_os_error`). A child left running at its deadline is no cause: the refusal names it by
its `pid` and the deadline's key (`config_key`).

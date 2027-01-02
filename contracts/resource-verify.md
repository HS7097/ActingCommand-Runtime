# `actinglab resource verify`

Workflow #411 RV-1 (register [v012-register.md](v012-register.md) §1.126). One command checks one
commit of a resource repository the way the repository's CI does, in one process, with this
build's own checks, and writes a report bound to the commit, its tree, its base and the build.
The repository wrapper keeps only what is policy of the repository (below, "What stays in the
wrapper").

## The command

```text
actinglab [--json] resource verify --repo <checkout> --source-repository <owner>/<name>
    --work <new directory> --report <new file> [--commit <40-hex>] [--base <commit-ish>]
```

- **What it is.** It checks one commit of a resource repository the way the repository's CI
  does, in this process, with this build's own checks. The repository is read as the **source of
  a standard-package bundle**:
  - the root inputs of `package bundle`: `applications.json`, `maintenance.json` and the root
    files `pages.json`, `interrupts.json`, `navigation.json`, (ROUT-L RL-1a) `schedule.json`,
    (Workflow #392 DA-4) `display-layout.json` and (Workflow #407 LOAD-1) `loading.json`, given
    as `--loading` with the templates of its `loading/` directory, when present; the bundle's
    root then holds the `loading/` directory too, and the installed root holds it beside
    `loading.json`;
  - (Workflow #444 NOTICES-3) the notices directory `notices/`, the package author's notice
    texts, given as `--notices` when present; the bundle's root, the zip and the installed root
    then hold it too, and the zip's `interfaces.json` declares `package` [10, 10];
  - (Workflow #455 GOALS-PACK-1, since 0.12.77; register [v012-register.md](v012-register.md)
    §1.498) `goals.json`, the game's goal declaration
    ([standard-pack-goals.md](standard-pack-goals.md)), when present: checked by the one goal check
    once the bundle is written and laid beside `bundle.json` (the `bundle` step below); the zip,
    the read-back and the installed root then hold it too, and the zip's `interfaces.json` declares
    `package` [14, 14], the highest of 3, 10 (with `notices/`) and 14 (with `goals.json`). The
    command reads no pack's content for its declaration: a pack that declares `variables` or a
    shared read's `lines` does not raise it; only `standard-pack build` raises its declaration by
    content ("The `package` revision" below);
  - (Workflow #455 RR1, since 0.12.92; register [v012-register.md](v012-register.md) §1.535)
    `goal-tables.json`, the game's tables of goals
    ([standard-pack-goal-tables.md](standard-pack-goal-tables.md)), when present: checked with
    `goals.json` by the same check and laid, zipped, read back and installed as it is; a zip that
    carries it, or `goals.json` (of version 3 since), declares `package` [28, 28];
  - `packs/<package_id>/`, the bundle index v4 `path` form;
  - `declaration-exclusions.json`;
  - `regression/`, the regression cases. Their contract, reader and runner are
    [resource-regression-case.md](resource-regression-case.md) (#463 RC-1), and `resource
    regression` runs them offline; this command only checks that their files are the committed
    ones: the step that runs them here (Workflow #411 RV-2a) is not built yet.

  It knows no other layout and no game: the game is `applications.json`'s `game`.
- **`--repo`** is the top of a Git work tree (a linked worktree is fine) whose HEAD is the commit
  to verify. **`--commit`**, when given, must equal HEAD.
- **Clean.**
  - No tracked change anywhere.
  - No untracked file anywhere.
  - No ignored file under `packs/` or `regression/`, and no ignored root input.
  - Every file under `packs/` and `regression/` and every root input (the five above,
    `declaration-exclusions.json`, `manifest.yaml` and, Workflow #455 GOALS-PACK-1, `goals.json`,
    and, Workflow #455 RR1, `goal-tables.json`) is the committed blob, byte for byte (no filters).

  Otherwise the command fails the `checkout` step (`resource_verify_checkout_dirty`), and no
  other step runs: nothing read from such a tree is bound to the commit. (Workflow #455
  GOALS-PACK-1, 0.12.77: since `goals.json` is a root input, a commit without the file whose work
  tree holds a `goals.json` that git ignores fails here, where 0.12.76 and before passed over the
  file: the person sees `resource_verify_checkout_dirty` with `dirty_problem`
  `ignored_in_read_path`, its `first_path` `goals.json` when no other read path is ignored, and
  every content step `not_run`, until the file is committed or taken out of the work tree. It is
  the one case in which a repository without the file is not verified as before.)
- **`--base`.** Without it, the declarations are every tracked `packs/**/*.json` plus the root
  declaration files the commit tracks (`applications.json`, `maintenance.json`,
  `declaration-exclusions.json`, `pages.json`, `interrupts.json`, `navigation.json`): the CI's
  manual-run selection, with the root files added. With it:
  - the base must name a commit that is an ancestor of HEAD (`resource_verify_base_invalid`);
  - the declarations add `git diff --no-renames --name-status -z <base> HEAD -- '*.json' '*.yaml'
    '*.yml'`, the CI's pull-request selection with its deletions (`D` is a removal; `A`, `M` and
    `T` are not; any other status is `resource_verify_git_failed` with `git_command` `diff`).
- **`--source-repository`** is written into `bundle.json` `source` as a release writes it, with
  HEAD as the commit.
- **`--work` and `--report`.**
  - Both must not exist, nor `<report>.part`, and their parents must exist
    (`resource_verify_output_exists`).
  - The command writes only below `--work` and the report. The report is written as
    `<report>.part`, then renamed, on success and on failure alike. Nothing is deleted; a failed
    `package bundle` leaves its `bundle.part` as `package bundle` does.
- **Git.** The command runs the `git` found on `PATH`, in `--repo`, with `GIT_OPTIONAL_LOCKS=0` and
  `-c core.quotepath=off`, read-only plumbing only: `rev-parse` (`--show-toplevel`, `--verify
  --quiet` of `HEAD^{commit}`, `HEAD^{tree}` and `<base>^{commit}`), `merge-base --is-ancestor`,
  `status --porcelain=v1 -z --untracked-files=all --ignored=matching`, `ls-files -s -z`, `ls-files
  -z -- 'packs/*.json'`, `ls-files -z -- 'packs/*.json' '*procedure-manifest*.json'`,
  `hash-object --no-filters --stdin-paths` (one call for every read path) and `diff`. It never
  checks out, fetches or writes the index, a ref or the work tree; LFS is not involved.
  `GIT_DIR`, `GIT_WORK_TREE`, `GIT_INDEX_FILE` and `GIT_COMMON_DIR` are not passed on, so `--repo`
  alone names the repository. A git that cannot start, or ends with a code that is no answer of
  its command, is `resource_verify_git_failed`.
- **Every step runs.**
  - Only a failed `checkout` precondition leaves the content steps `not_run`.
  - There is no switch that skips, selects or stops early.
  - Steps do not stop at their first finding when the underlying check can go on:
    `declarations`, `admission`, `format`, `pins` and `bundle`'s index and read-back checks list
    every failure.
- **Result.** Since Workflow #434 LAB-2b the command prints the CLI module's line
  ([lab-two-entries.md](lab-two-entries.md) §9.3), and every error exits 1; with `--via` (MCP's
  actinglab child, which does not run this command) the envelope and the exit codes below in
  parentheses stay until LAB-5.
  - **Exit 0:** the line's member `report` is the whole report, unchanged, beside the line's own
    `outcome` `lab_operation_completed`: the report has its own top-level `outcome`, so it is never
    flattened (the coordinator's ruling of 2026-11-10 on LAB-2b; envelope: `ok: true`, the data is
    the report).
  - **Exit 1 (2), a failed step:** `resource_verify_failed`. `details` is the report; its outcome's
    causes are each failed step's first failure, with `step`.
  - **Exit 1 (2), a precondition:** `resource_verify_checkout_invalid`,
    `resource_verify_checkout_dirty`, `resource_verify_base_invalid` or
    `resource_verify_git_failed`, with the report in `details`.
  - **Exit 1 (2), a usage error before anything is read:** `validation_failed` or
    `resource_verify_output_exists`, and no report.
  - **A report that cannot be written:** `resource_verify_report_write_failed` (exit 1 (2)).
    stdout still carries the whole result: `details` is the report.
- **Refusals.**
  - Global `--dry-run`: `dry_run_unsupported`, after flag parsing only, with no alternative (the
    command writes its work directory and report).
  - Device, Runtime and instance options (`--instance`, `--instances`, `--runtime-endpoint`,
    `--capture-backend`, `--touch-backend`, `--game`, `--server`, `--profile`, `--resource-root`,
    `--run-root`): `offline_device_scope_forbidden`, as for `replay`.
  - Any other flag, a flag given twice, a flag without its value, or a positional argument:
    `validation_failed`. `--commit` must be 40 lowercase hexadecimal characters,
    `--source-repository` `<owner>/<name>` of GitHub name segments, and `--base` at most 256
    bytes that do not start with `-`.
- **Load and isolation.** It opens no Runtime connection, touches no device, writes no ledger and
  executes no repository code. It runs as one process, single-threaded but for the writer of the
  one `hash-object` call's stdin (one `labslot` slot).

## Steps

| Step | Runs | Reuses (in process) | Versus CI |
|---|---|---|---|
| `tools` | Reports `runtime_head` (compiled in), `cli_version`, `runtime_version`, the executable and its SHA-256. When `BUILD-MANIFEST.json` lies beside the executable, its `commit_sha` must be this head and its `actinglab.exe` entry's `sha256` this executable's bytes, otherwise `resource_verify_tools_mismatch` (`commit`, `executable_sha256`, or `manifest_invalid` when it does not read as a build manifest). Without the manifest `build_manifest` is `null`, which is no failure. | `ACTINGCOMMAND_RUNTIME_HEAD`, `sha2` | new: lets the wrapper bind the report to the pin without trusting the wrapper |
| `checkout` (precondition) | the top level; `HEAD^{commit}`, `HEAD^{tree}`; `--commit`; `--base` resolved and an ancestor; a clean status; the no-filter blob identity of the read paths (`bundle.ps1:236-257`) with **one** `git ls-files -s -z` and one `git hash-object --no-filters --stdin-paths`. A missing read file is a `blob_mismatch`. One `resource_verify_checkout_dirty` per kind found. | git plumbing | CI checks out fresh; this proves the same of a local tree |
| `declarations` | the selection (above), built in process from `git ls-files` / `git diff --name-status -z` as (path, deleted) pairs, so no list file is written and the checkout stays clean. It goes through the reader of `resource validate`, once over the whole selection, exactly as CI does. If that fails, every remaining path (after the one it stopped at) is validated on its own, so each further invalid declaration is named too, with `found_after_first: true`; the step's first failure is the one CI reports. Warnings (`resource_pool_producer_missing`) are carried. | `resource_declarations::validate_declaration_selection`, the reader of `resource validate` taking a selection | the same verdict as CI; lists more |
| `pins` | the rule of the resource repositories' `resource-declarations.yml:67-101`, typed: every file `git ls-files -z -- 'packs/*.json' '*procedure-manifest*.json'` lists carries no member named `package_digest`, and a file under `packs/` no member named exactly `sha256`, at any depth; every member is visited, a duplicated member each time; a BOM is accepted. Each hit is one `resource_verify_pin_committed` (`path`, `json_pointer` per RFC 6901, `member`); a file that is not UTF-8 JSON is `resource_declaration_invalid` naming it. The Runtime names a package by its path and ignores these keys until PKG-S1b refuses them again ([selection-graph.md](selection-graph.md), the select step's `policy`). | new; a JSON walk | identical rule |
| `admission` | the layout of `packs/` (`bundle.ps1:221-234`): pack directories and `packs/README.md` only, `applications.json`, `maintenance.json` and `packs/` present; for **every** pack: admitted as `package preflight` admits it, its `package_id` the directory name, its game `applications.json`'s and its server declared there. Every refused pack is listed: `package_invalid` (caused by the admission's own code) or `resource_verify_layout_invalid` for the layout and identity rules. | `package_cli::preflight_admission` (`contained_resources::load` + `PreparedContainedTask::from_bundle`) | superset of CI's touched-pack load; equal to `bundle.ps1:259-289`, but lists every refused pack |
| `format` | `package fmt --check` of every pack directory: one `package_fmt_check_failed` per pack with unformatted files, with `path` and `unformatted` | `package_tool::canonical_changes` | identical |
| `bundle` | `bundle.ps1:189-465` with the root files and the installed root, under `--work`: `packs-root/` (the pack directories staged), `bundle/` (`package bundle` with `applications.json`, `maintenance.json`, the source and the root files present, and (Workflow #444 NOTICES-3) the repository root's `notices/` as `--notices` when it holds one, found as the root files are), the index and copy checks (`resource_verify_bundle_mismatch`), `out/<game>-resources-<sha7>.zip` (entries in ordinal order, `/`-separated, the `notices/` files among them, with `interfaces.json` `{schema_version actingcommand.component-interfaces.v1, speaks {package [3, 3]}, validated_with {repository HS7097/ActingCommand-Runtime, commit <runtime_head>}}` beside `bundle.json`, LF-terminated; `package` [10, 10], the contract crate's `NOTICES_PACKAGE_REVISION`, when the bundle carries `notices/`) and `out/SHA256SUMS` (`<hex>  <name>\n`), `read-back/<game>/` (the same entries and bytes, and `interfaces.json` as written: `resource_verify_readback_mismatch`), `installed/<game>/` (the root files beside `bundle.json`, the `notices/` files in `notices/`, each `packs/<id>/` as `<id>/`) checked by `standard-pack check` (its `root_files` must be `bundle.json` and the root files given, and its `notices` the count and bytes of the zip's `notices/` files, absent without them; its warnings `package_bundle_entry_page_unlisted`, `package_bundle_interrupt_page_shadowed` (since 0.12.28) and `package_bundle_remedy_invalid` are carried), and every read-back pack admitted again, stating the indexed `package_id`, server and entry task. Without `notices/` every byte the step writes is what it wrote before NOTICES-3. Workflow #455 GOALS-PACK-1 (0.12.77): with `goals.json` at the repository's top, once `package bundle` wrote `bundle/` the file is held to the game root it makes by the one goal check ([standard-pack-goals.md](standard-pack-goals.md), "Who reads it"; `check_bundle_goals`); a refused file fails the step with every problem, each `standard_pack_root_invalid` (`game`, `path` the repository's file, `standard_pack_problem`, `json_pointer`, `step`) in file order; the index and copy checks then still run on `bundle/` without the file, so that the same run names their failures too (fix round 1), and the step stops before the zip: no `out/` and no zip is written, and the `bundle/` the step made stays in the work directory, without the file; an accepted one is laid in `bundle/` beside `bundle.json` byte for byte (a root file of the index and copy checks), the zip, the read-back and the installed root carry it, `standard-pack check` of the installed root reads it among its `root_files`, the counts name it (`goals`), and `interfaces.json` declares `package` [14, 14] (`GOALS_PACKAGE_REVISION`), the highest of 3, 10 with `notices/` and 14 with the file (no pack's content is read for it). Without `goals.json` every byte the step writes is what it wrote before (a `goals.json` that git ignores fails the `checkout` step first, "Clean" above). | `actingcommand_resource_tooling::package_bundle`, `check_bundle_goals`, `check_standard_pack_root`, `package_cli::preflight_admission`, `zip` | for a release script that checked the zip layout, it replaces that check by the installed root the Runtime's registry reads |

The index and copy checks (`resource_verify_bundle_mismatch`, its `bundle_problem`):
`index_schema` (bundle.json is no bundle v4 index); `maintenance_differs` (the maintenance read
back, from the answer and from `bundle.json`, differs from `maintenance.json`, order of members
aside); `root_file_differs` (the bundle root holds other entries than `applications.json`,
`bundle.json`, `packs`, the root files given, (Workflow #444 NOTICES-3) `notices` when the
repository holds it and (Workflow #455 GOALS-PACK-1) the accepted `goals.json` the step laid, or a
root file differs from its source);
`applications_differs` (the bundled `applications.json` bytes, the index's game, or a game that is
no directory name); `source_differs`; `pack_list_differs` (the indexed packs are not the pack
directories, or a pack's path, server or entry task differs from its source); `pack_copy_differs`
(a copy is not its source, file for file and byte for byte); `pack_counts_differ` (`file_count`
or `byte_count`); `default_package_unmatched` (a server's `default_package_id` names not exactly
one bundled pack of that server); `root_files_unread` (`standard-pack check` of the installed
root read other root files, another number of packs or another game, or (Workflow #444
NOTICES-3) counted other notices files or bytes than the zip carries). A pack is copied only as
`control.json` and `resources/`, so any other file in a pack directory is a `pack_copy_differs`.

Each step's failures are outcome envelopes, either existing codes or the codes below. A failure
carries `step` where its code declares the key.

## Report

`actinglab.resource-verify.v1`, a Lab-side file and the CLI answer's data (on success) or
`details` (on failure); never a ledger record.

```json
{
  "schema_version": "actinglab.resource-verify.v1",
  "result": "passed | failed",
  "outcome": "<actingcommand.outcome.v1 envelope, full detail: resource_verify_passed / resource_verify_failed / a precondition code>",
  "started_at_unix_ms": 0,
  "finished_at_unix_ms": 0,
  "repository": {
    "root": "<absolute>",
    "commit": "<40 hex>",
    "tree": "<40 hex>",
    "base": null,
    "source_repository": "<owner>/<name>",
    "game": "<applications.json game, as data>"
  },
  "tools": {
    "cli_version": "…",
    "runtime_version": "…",
    "runtime_head": "<40 hex, compiled in>",
    "executable": "<absolute>",
    "executable_sha256": "<64 hex>",
    "build_manifest": null
  },
  "work": "<absolute>",
  "steps": [
    {
      "step": "tools | checkout | declarations | pins | admission | format | bundle",
      "result": "passed | failed | not_run",
      "duration_ms": 0,
      "counts": {},
      "failures": ["<outcome envelopes>"],
      "warnings": ["<outcome envelopes>"]
    }
  ],
  "failed_steps": ["…"]
}
```

- **`repository.commit`, `tree`** are `null` when the precondition failed before it knew them;
  **`game`** is `null` when `applications.json` does not read.
- **`base`** is `{"rev": "<as given>", "commit": "<40 hex>"}` when `--base` is given (`commit`
  `null` when it names no commit).
- **`build_manifest`**, when the file lies beside the executable: `{"path", "sha256",
  "commit_sha", "actinglab_sha256"}`.
- **`counts` per step** (`{}` for `tools` and a step that did not run):

  | Step | Counts |
  |---|---|
  | checkout | `files_checked` (the read files whose blob identity was checked) |
  | declarations | `selected`, `deleted`, `valid`, `excluded`, `read_files`, `read_bytes`, `found_after_first` |
  | pins | `files` |
  | admission | `packs`, `admitted` |
  | format | `packs`, `json_files`, `unformatted` (files) |
  | bundle | `packs`, `files` and `bytes` (the indexed packs' `file_count` and `byte_count`), `zip {name, sha256, entries}` (`null` when no zip was written), `root_files`, `package_revision` (3, or (Workflow #444 NOTICES-3) 10 when the bundle carries `notices/`, or (Workflow #455 GOALS-PACK-1) 14 when it carries `goals.json`, the highest of them); (Workflow #455 GOALS-PACK-1) `goals {game, path, entries}` when the step accepted and laid the repository's `goals.json`: the game whose root it was held to, `goals.json`, and how many entries of each type of version 2 it holds, every type named (`{heading, note, resource, tier, variable}`), and (Workflow #455 RR1) `records` when it holds one; absent otherwise, so that the counts of a repository without the file are as before. Workflow #455 RR1 (since 0.12.92): `package_revision` 28 when it carries `goals.json` (version 3) or `goal-tables.json`, and `goal_tables {game, path, entries {tables, items}}` when the step accepted and laid the repository's `goal-tables.json`, absent otherwise; Workflow #455 RR4a (since 0.12.100): `package_revision` 32 when the laid `goal-tables.json` writes `names` |

- **No prose.** Messages appear only on the CLI's human line and in developer lines on stderr.
  Failures and warnings are outcome envelopes with typed values. Paths are absolute and native for
  files on disk, and `/`-separated and repository-relative for repository content. Paths are data;
  nothing in the report names a game except as data read from the repository.
- **One schema per kind of run.** The wrapper accepts only the schema versions it knows, and
  requires every step the version defines to be present and `passed`.

## Codes

All in the actinglab fragment, `ladder_class` `none`, review `pending`, since 0.12.4:
`resource_verify_passed` (success, `step_count`), `resource_verify_failed` (`failed_step_count`),
`resource_verify_output_exists` (`path`), `resource_verify_git_failed` (`git_command`,
`exit_code?`; caused by `foreign_os_error` or `foreign_other_error` with git's stderr as
`raw_text`), `resource_verify_checkout_invalid` (`repo`, `checkout_problem`),
`resource_verify_checkout_dirty` (`path_count`, `first_path`, `dirty_problem`),
`resource_verify_base_invalid` (`base`, `base_problem`), `resource_verify_tools_mismatch`
(`manifest_path`, `tools_problem`), `resource_verify_layout_invalid` (`path`, `layout_problem`),
`resource_verify_pin_committed` (`path`, `json_pointer`, `member`),
`resource_verify_bundle_mismatch` (`path`, `bundle_problem`), `resource_verify_readback_mismatch`
(`entry`, `readback_problem`) and `resource_verify_report_write_failed` (`path`). The codes it
reuses carry the optional keys this slice declares on them: `resource_declaration_invalid`
(`path`, `json_pointer`, `found_after_first`, `step`), `package_invalid` (`path`, `step`),
`package_fmt_check_failed` (`path`, `unformatted`, `step`), and `step` on `validation_failed`,
`standard_pack_root_invalid` and the `package_bundle_*` errors.

`resource check-release` is retired: it answered `checked` without checking. It was refused with
`resource_check_release_retired` (exit 2), whose catalog text names `resource verify`; since
0.12.47 (Workflow #434 LAB-2) the word is gone, an unknown resource command, and the code is
retired.

Workflow #464 P2 (since 0.12.61), `standard-pack build`'s own codes, in the same fragment:
`resource_build_output_invalid` (`path`), `resource_build_failed`
(`failed_step_count`) and `resource_build_write_failed` (`path`).

## `standard-pack build`

Workflow #464 P2 (register [v012-register.md](v012-register.md) §1.376; the coordinator's rulings
on board #464, not the owner's words): one operation from a game's working root to the thing an
installation's placement accepts.

```text
actinglab [--json] standard-pack build --repo <checkout> --source-repository <owner>/<name>
    --out <directory> [--commit <40-hex>]
```

- **One function.** It runs the steps above, `tools` to `bundle`, every one of them, on the one
  function `resource verify` runs them on, its work under `<out>/work/` as `resource verify`'s is
  under `--work` (`packs-root/`, `bundle/`, `out/`, `read-back/`, `installed/`). `resource verify`
  runs them as before, so its report is the same for the same input. The build differs in four
  things only (Workflow #455 GOALS-PACK-1, 0.12.77: `goals.json`, which the build alone carried,
  giving it to `package bundle` as `--goals`, is checked and carried by the `bundle` step of both
  rows, "Steps" above, and is a root input of both):
  - the checkout's read paths are every input its bundle carries: besides those of "Clean" above,
    `schedule.json`, `display-layout.json`, `loading.json`, `pack-catalog.json` (Workflow #477
    PC-1; `ui.json` before it) and every file under `loading/`, `notices/` and `tables/`, each the
    committed blob and none an ignored file;
  - the repository's tables, `tables/<table_id>.json` at its root, read as the Runtime reads a game
    root's tables (`read_standard_pack_tables`; a refused table fails the `bundle` step with its
    `standard_pack_table_invalid` or `standard_pack_table_unreadable` and is not carried), go into
    the zip as `tables/<file>`, byte for byte, and into the installed root, and the zip's
    `bundle.json` lists them in `tables`, in file name order (the index member an updater reads,
    [package-reference.md](package-reference.md)); without a table the zip's `bundle.json` is the
    one `package bundle` wrote;
  - (fix round 1, `ui.json`; since Workflow #477 PC-1, 0.12.68, [pack-catalog.md](pack-catalog.md))
    the repository's `pack-catalog.json`, a root file of the standard package root
    ([package-reference.md](package-reference.md), "Standard package root") that `place` places
    and sets aside when a zip carries none, goes into the zip's root byte for byte, and into the
    installed root, when its reader `parse_standard_pack_catalog` takes its business part against
    the zip's `bundle.json` and the pools the repository's `schedule.json` declares; each error of
    a refused file fails the `bundle` step as `standard_pack_root_invalid` (`game`, `path`,
    `standard_pack_problem`, `json_pointer`) and the file is not carried; its display defects are
    the installed root's check's warnings. A repository that still holds `ui.json` gets the
    `bundle` step's warning `standard_pack_ui_retired`, and the zip never carries that file.
    `package bundle` still has no flag for the catalog: the build adds it to the zip, as it adds
    the tables. Workflow #477 CV-2 fix round 1 (register §1.508): `resource verify` carries it
    too, by the same rule, when the repository's `schedule.json` names `catalog_business` (its
    rules take their business part from the file, and the installed root's check composes them
    with it), and its `interfaces.json` then declares the highest of its 3, 10 or 14 and the
    file's revision (24 for version 2); a repository whose `schedule.json` does not name it is
    verified as before, byte for byte;
  - `interfaces.json` declares the `package` revision the zip's content needs ("The `package`
    revision" below), not resource verify's 3, 10 or (Workflow #455 GOALS-PACK-1) 14.
- **Clean, and bound to its commit.** The `checkout` precondition refuses a tree with a change, an
  untracked file or an ignored file where the build reads, so every build has a commit and a tree.
  `--commit`, when given, must be HEAD. There is no `--base`.
- **`--out`** is a directory that does not exist, whose parent does, or an existing empty
  directory, and never `--repo` or a place inside it (by their real paths). Anything else is
  `resource_build_output_invalid` (`path`), before anything is read. Fix round 1: a `--out` that
  does not exist is made by the `bundle` step, the first step that writes, so only once the
  `checkout` precondition passed: a call it refuses (a tree with a change, for example) leaves
  nothing behind; one that cannot be made fails that step (`package_bundle_write_failed`, caused
  by the OS failure). A `--out` inside an installation root is not refused: no code of the Lab or
  the rescue module tells whether a directory lies inside one.
- **The product**, written only when every step passed: the steps' zip
  `<out>/<game>-resources-<sha7>.zip`, copied byte for byte from `<out>/work/out/`,
  `<out>/SHA256SUMS` (`<hex>  <name>\n`), and `<out>/build.json`. Fix round 1: each is written
  under its name with `.part` added, and only when all three are complete are they renamed, the
  zip, then `SHA256SUMS`, `build.json` last; a final name that exists is never replaced. A failure
  while they are written leaves no file under a final name. Fix round 2: a rename that fails half
  way can leave the zip, or the zip and `SHA256SUMS`, under their final names without `build.json`.
  `build.json` is the mark of a complete build: it is there only beside the other two, and a reader
  takes a directory without it as incomplete. For a commit whose repository holds no table and no
  `pack-catalog.json` and whose packs need no revision above 3, the zip is `resource verify`'s zip
  of that commit, byte for byte (Workflow #455 GOALS-PACK-1: with or without `goals.json`, which
  both rows carry and declare 14 for).
- **Steps that did not all pass** write no product: `resource_build_failed`
  (`failed_step_count`), caused by the steps' outcome (`resource_verify_failed` with each failed
  step's first failure, or the precondition's own code, `resource_verify_checkout_dirty` for a dirty
  tree); its details are `{outcome, report}`, `report` the steps' `actinglab.resource-verify.v1`
  document, which is no file. `--out` then holds what the steps wrote below `work/` and nothing
  else; when the precondition refused the call, a `--out` the build was to make does not exist. A
  file of the product that cannot be written or renamed is `resource_build_write_failed` (`path`,
  caused by the OS failure); the files already written stay.
- **The answer** (exit 0, the CLI module's line, its members flat): `build` (the document of
  `build.json`), `out`, `files` (`zip`, `sums`, `build`, `work`, absolute paths) and `steps` (each
  step as the report lists it); and (#463 S3-7, since 0.12.63; register
  [v012-register.md](v012-register.md) §1.414) `readiness`, `warnings` and `next`:
  - **`readiness`** is the readiness of the installed root the `bundle` step laid out and checked,
    `<out>/work/installed/<game>/`. The build keeps that root after a successful build, in every
    case: the step makes it, nothing of the build deletes, and a build whose steps all passed has
    laid it out. It is judged by the resource tooling's one function,
    `judge_standard_pack_readiness`, called, not copied, as `standard-pack ready --root` calls it on
    that root: no installation and no declared `package` range handed in. So the answer is that
    row's answer for that root ([standard-pack-schedule.md](standard-pack-schedule.md),
    "Readiness"): `installation` `not_read`, the five installation items `not_judged`
    (`installation_not_read`), I3 an information line, and each pack `waiting` with every reason,
    `ready_to_place` or `not_scheduled`, never `dispatchable`.
  - It is judged once the product is written, while the root exists, and changes nothing of the
    build's success. A root the function refuses (one no longer there, unreadable, or refused by
    the structure check) is not judged: `readiness` is then absent and `readiness_refused` is the
    function's refusal in the envelope's error form (`code`, `message`, `blocked_by`, `details`;
    its code one of the function's own), and the build still exits 0. No readiness is ever
    answered that was not computed.
  - **`warnings`** (fix round 2), present only when not empty, each `{outcome}` as the Lab's
    answers carry a warning: beside such a refusal exactly one, `resource_build_readiness_refused`
    (warning; `path` the installed root), caused by the refusal's own code, so that a reader of
    the answer's outcome and warnings sees it. Its developer line is the program's form, `WARN
    actinglab: resource_build_readiness_refused path=<root> [caused_by: <code>] <message>`, on
    stderr.
  - The readiness of a real game makes the answer large: through the Lab's MCP server an answer
    above its budget is exported whole to a file by that server's overflow rule
    ([lab-two-entries.md](lab-two-entries.md) §9.3, "The Lab overflow rule") and never cut.
  - **`next.place`** is the placement's plan of the files written as the words of the Lab's
    command line after the program's name, as every `next` of the Lab holds a command (fix round
    2): `["place", "<zip>", "--sums", "<SHA256SUMS>", "--plan"]`, the two paths those of `files`,
    as the build wrote them, for the `actinglab` of the installation the bundle is to be placed
    into (`place` acts on the root of the `actinglab.exe` that runs it:
    [install-cli.md](install-cli.md), "The Lab's rescue module"). It is the plan's line only: a
    placement is an act under the owner's authorization, and no answer hands out the line that
    places.
  - **`build.json` carries none of them.** Readiness is a judgement of a root at a moment, which any
    reader can ask for again (`standard-pack ready --root`); the file records the build. Its
    members, its schema `actingcommand.standard-pack-build.v1` and the capability's `build_schema`
    stay as they are.
- **Refusals** as `resource verify`'s: global `--dry-run` `dry_run_unsupported`, after flag parsing
  only, with no alternative; the device, Runtime and instance options
  `offline_device_scope_forbidden`; any other flag, a flag twice, a flag without its value, a
  positional, a `--commit` that is no 40 lowercase hexadecimal characters or a
  `--source-repository` that is no `<owner>/<name>` `validation_failed`.
- It writes nothing into the repository and deletes nothing. The MCP tool of its row is
  `ac_standard_pack_build` ([lab-operations.json](lab-operations.json)), served through a `serve`
  child. `capabilities` lists it with `build_schema: "actingcommand.standard-pack-build.v1"`.

### `build.json`

`actingcommand.standard-pack-build.v1`, exactly these members:

```json
{
  "schema_version": "actingcommand.standard-pack-build.v1",
  "game": "<the zip's bundle.json game>",
  "source_repository": "<owner>/<name>",
  "commit": "<40 hex: HEAD>",
  "tree": "<40 hex: HEAD^{tree}>",
  "tools": {"runtime_head": "<40 hex, compiled in>", "executable_sha256": "<64 hex>"},
  "package": [14, 14],
  "root_files": ["applications.json", "bundle.json", "goals.json", "interfaces.json"],
  "root_directories": ["notices"],
  "packs": [{"package_id": "…", "server": "…", "entry_task_id": "…", "file_count": 4, "byte_count": 1234}],
  "zip": {"name": "<game>-resources-<sha7>.zip", "sha256": "<64 hex>", "bytes": 0}
}
```

`game`, `package` (the range of the zip's `interfaces.json`), `root_files` (the files at the zip's
root, in byte order), `root_directories` (its directories but `packs`, in byte order) and `packs`
(its `bundle.json` packs in their order, without `path`) are read back from the zip written, whose
name, SHA-256 (the one `SHA256SUMS` names) and size `zip` gives; `commit` and `tree` are the
checkout's, `executable_sha256` the `tools` step's. It has no readiness member: (#463 S3-7) the
build's answer carries the readiness of its installed root and the next command ("The answer"
above), and the file does not.

### The `package` revision

[component-interfaces.md](component-interfaces.md): "A bundle writes `package`: its `max` is the
revision its packs need. Give `min` the same value." The build declares `[r, r]`, `r` the highest
revision any entry of its zip needs, 3 (the bundle formats of Runtime v0.12.0) when none needs a
later one. The table holds what each `package` row of that document names (row 15, the ending
pages of a `linear_steps` task, Workflow #463 K2, register §1.380, since Workflow #464 P2b,
register §1.385, so the build computes 15 for a bundle it builds; row 17, a `linear_steps` task's
key step, since Workflow #463 KP-1's fix round 1, register §1.448, so it computes 17; row 18, a
select step's scan without an end, Workflow #463 K-c, register §1.454, since Workflow #463 S2-9b,
register §1.458, so it computes 18; row 19, an `interrupts.json` entry without handlers or with the
`result` `environment_reset`, Workflow #463 INT-1, register §1.473, so it computes 19 for a zip
whose `interrupts.json` holds such an entry; row 20, a `repeated_anchor` layout's shared read,
Workflow #463 SEL-2L, register §1.480, so it computes 20 for a zip whose pack holds such a layout;
row 21, the lines of a shared read's name boxes, Workflow #463 SEL-GRID G2, register §1.491, so it
computes 21 for a zip whose pack declares them; row 22, a `linear_steps` task's list reading,
Workflow #428 S168-LK, register §1.500, so it computes 22 for a zip whose `linear_steps` pack has
one; row 23, a pack's variables beside a capability its own `provides` marks irreversible,
Workflow #455 G-SLx, register §1.501, so it computes 23 for a zip whose pack holds that pair and
for no other; row 24, a version 2 `pack-catalog.json`, Workflow #477 CV-1, register §1.507, so it
computes 24 for a zip that carries one; row 25, a `linear_steps` press step's count, Workflow #477 LR-1, register §1.513, so
it computes 25 for a zip whose `linear_steps` pack has an operation that declares `presses`;
row 26, a variable only a rule gives, Workflow #455 TK-1, register §1.532, so it computes 26 for a
zip whose pack's `control.json` has a variable that writes `given_by`; row 27, a list reading of
the wanted keys only, Workflow #503 LIST-A, register §1.533, so it computes 27 for a zip whose pack
has a `read_list` that declares `others`; row 29, a `repeated_anchor` layout's picture pool,
Workflow #503 LIST-B, register §1.536, so it computes 29 for a zip whose pack has a candidate layout
that declares `identity_templates` or a layout feature that declares `region`; row 30, a scan's end
that must also be stationary, Workflow #503 LIST-C, register §1.541, so it computes 30 for a zip
whose pack has a scan whose `end` writes `require_stationary`; row 31, a layout's own budget of OCR
and NN evaluations, Workflow #503 LIST-D, register §1.544, so it computes 31 for a zip whose pack
has a candidate layout that writes `provider_evaluations`; row 32, the names of a root's tables of
goals, Workflow #455 RR4a, register §1.546, so it computes 32 for a zip whose `goal-tables.json`
writes `names`);
and, P2's
fix round 1, what the
register sections it cites and the B train's sections put into a revision (their members joined revision 6, "which BT-PK6
declares", and DB-2 declared 6 in 0.12.37), each in the file it stands in and under its condition. The files of a pack: `control.json`; a task file
`resources/operations/<task>/task.json`; a selection-policy document
`resources/operations/<task>/policies/<name>.json`; the navigation projection below
`resources/navigation/`. "Under `x`": a member of an object that the member `x` holds, itself or
as an element of its array.

| Revision | File | What needs it | Source |
|---|---|---|---|
| 4 | task | `remedy` under `mappings` | B15, §1.110 B15-10, §1.111 |
| 4 | control | `provides` | B15 |
| 5 | task, navigation | a member `kind` that holds `single_touch_path_drag_v1` (a click) | T3, §1.137 |
| 6 | policy | `tables` of the document | DB-2, §1.65 TB6, §1.244 |
| 6 | policy | a member `source` that holds `table` | DB-2 |
| 6 | task | `post_admission_ocr` of a task of schema `0.9` only; a `0.7` or `0.8` task writes it and keeps its revision | OCR-SCALE-1, §1.251 OS-1 |
| 6 | task | `target_present`, `target_gone` under `expect_after` | ACT-4, §1.254 |
| 6 | task | `loading` under `expect_after` | LOAD-2, §1.258 LD2-1 |
| 6 | task | `wait_page` under `expect_after` | A35-S3, §1.176 S3-2; LOAD-2 LD2-2 |
| 6 | pack | its loading copy, `resources/loading.json` or a file under `resources/loading/` | LOAD-1, §1.257 LD1-2 |
| 6 | policy | a member `kind` that holds `integer_compare` | BT-B2, §1.146 B2-1 |
| 6 | task | `part` under `integer` (an `ocr_integer` feature) | BT-B2 B2-2 |
| 6 | task | `alternatives` under `color_probes` or under `color_check` | BT-B3, §1.149 |
| 6 | task | `busy` under `mappings` | A35-S1, §1.152 B37-1 |
| 6 | task, control | `end_pages`, `entry_pages` under `phases` | BT-B5, §1.154 B5-1, B14-1 |
| 6 | task | a member `kind` that holds `still_frames` under `input_recheck` | BT-B12, §1.155 B12-1 |
| 6 | task | `input_recheck` under `operations`, in a pack whose `control.json` `execution_mode` is `linear_steps` only | BT-B12 B12-4; resource-declarations.md, "until then it, and an input recheck under `linear_steps`, are admitted by code" |
| 6 | task | `dictionary` under `value`, in a value whose `type` is `unsigned_integer` only (the `dictionary` of a `dictionary_entry` value is older) | BT-B1, §1.163 B1-1 |
| 6 | task | `agreement` under `left`, `right` (a value-test side) or `resource_readings` (a reading mark) | BT-B1 B1-2 |
| 6 | task | `max_runs`, `on_max_runs` under `operations`; `on_guard_refused` under `operations` when it holds an object (the text `next_candidate` is older) | BT-KEY, §1.164 KEY-1, KEY-2 |
| 6 | task | `luma_floor` under `anchors` or `verify_templates` | BT-B13, §1.165 B13-1 |
| 6 | task | `confirm` under `select`, whatever it holds | BT-B4, §1.166 B4-1 |
| 6 | task | `wait` under `operations` | A35-S3, §1.176 S3-1 |
| 6 | task | a member `type` that holds `timestamp_ms` under `value` | CF-2, §1.181 CF2-1 |
| 6 | root `interrupts.json` | `limit_cause`, `result` under `interrupts` | B43, §1.203 B43-1; UPD-1a, §1.215 UPD-1 |
| 6 | control | `store_update` | STORE-FG-1, §1.207 SF-1 |
| 6 | task | `preprocess` under `ocr_targets` or `shared_ocr` | CFL-2, §1.208 CFL2-1 |
| 7 | task | a member `value` that holds `anchor_milli` under `features` | FS-2, §1.283 FS2-1 |
| 7 | task | a member `confirm` that holds `track`, and `track_px`, under `select` | FS-3, §1.284 FS3-1 |
| 7 | task | a `repeated_anchor` layout of `candidate_layouts` whose `anchor` names a template target of its pack that declares `mask`, `maskRange` or `scales`: an entry of `anchors` (target `page/<id>`) or of `verify_templates` (target `<id>`) of any task file of the pack, as the parser resolves the anchor (fix round 2; it looked at the task's own `anchors` only) | FS-1, §1.282 FS1-3 |
| 8 | task | `read_list` under `operations` | S168-4, §1.291 S168C-1 |
| 8 | policy | a member `source` that holds `table_max_over_list` | S168-5a, §1.291 S168C-5 |
| 9 | policy | `lower_bound_column` | S168-LB1b, §1.309 LB1-7, §1.312 |
| 10 | root | a file under `notices/` | NOTICES-2, §1.335 |
| 11 | task | `field_lists` of the task | FL-1, §1.343 |
| 13 | task | `select` under `operations` when it holds an object (a select step), in a pack whose `control.json` `execution_mode` is `linear_steps` only (a page-graph select step keeps its revision): where the kernel's admission finds it (`TaskOperation.select`; `TaskProgram::validate_linear`, `LinearEffect::Select`), a reader private to the kernel crate, which actinglab does not depend on, so the table reads the same member | K1, §1.374; [linear-steps.md](linear-steps.md), "Select steps" |
| 14 | control | `variables` of the document, whatever it holds, as the installer's `place` reads it (`variable_undeclared` below 14) | V1, §1.378; [package-variables.md](package-variables.md) |
| 14 | root | `goals.json`, by its presence at the zip's root, as `place` reads it (`goal_undeclared` below 14), whatever version it holds; since Workflow #455 RR1 row 28's | G-R1, §1.356 (12, version 1); V1 fix round 3, §1.378 (14, version 2) |
| 15 | control and its entry task | an ending page, in a pack whose `control.json` `execution_mode` is `linear_steps` only: a page of a `terminal_pages` under `mappings` of the `scheduling_outcome` of the task file of the control's `entry_task_id` (`resources/operations/<entry_task_id>/task.json`, the package's program; no other task file of the pack) that is none of that task's `target_page` (one page or a set) and none of the `from` of its `operations` whose `select` holds an `on_empty` (absent or `null`, none), each page compared with the prefix `<game>/`, the control's `game`, taken off where it is written. That is the kernel's own test of an admitted package (`PreparedContainedTask::declares_linear_endings`, `canonical_page_anchor`), a reader private to the kernel crate, which actinglab does not depend on, so the table reads the same members | K2, §1.380; [linear-steps.md](linear-steps.md), "Endings"; P2b, §1.385 |
| 16 | root | `pack-catalog.json`, by its presence at the zip's root (`CATALOG_PACKAGE_REVISION`), so that an installer that knows no such root file refuses the zip at its `package` edge; `place` asks nothing of it | PC-1 fix round 1, §1.438; [pack-catalog.md](pack-catalog.md), "Interface" |
| 17 | task | `key` under `operations` when it holds an object (a key step), in a pack whose `control.json` `execution_mode` is `linear_steps` only (every build refuses a key in a page-graph task): where the kernel's admission finds it (`TaskOperation.key`; `TaskProgram::validate_linear`, `LinearEffect::Key`), as row 13 finds a select step | KP-1 fix round 1, §1.448; [linear-steps.md](linear-steps.md), "Key steps" |
| 18 | task | a `scan` object under the `select` of an element of `operations` that declares no `end` (absent or `null`, as the declaration gate reads it), in a pack of any execution mode (a Runtime before 18 requires `end` in its declaration gate in every pack): a member left out, which no member row can find, so read on its own (`scan_without_end`); whether the scan declares `early_stop`, without which this build refuses it, is the gate's | K-c, §1.454; S2-9b, §1.458; [selection-graph.md](selection-graph.md), "A scan without an end" |
| 19 | root `interrupts.json` | `handlers` under `interrupts` when it holds an empty array (an entry that names no handler), and `result` under `interrupts` when it holds `environment_reset`; an entry with handlers and a `result` of before keep row 6's revision, and a file without them its bytes | INT-1, §1.473; [package-reference.md](package-reference.md), "An entry without handlers" |
| 20 | task | `shared_ocr` of an element of `candidate_layouts` whose `kind` is `repeated_anchor`, in a pack of any execution mode (a Runtime before 20 refuses it in its declaration gate, `UnknownField`, in every pack): a member a row finds only beside its layout's `kind`, so read on its own (`anchored_shared_read`); a `fixed_slots` layout's `shared_ocr` keeps its revision (row 6 for its `preprocess`) | SEL-2L, §1.480; [selection-graph.md](selection-graph.md), "Shared OCR read" |
| 21 | task | `lines` under `shared_ocr`, of a layout of either kind, in a pack of any execution mode (a Runtime before 21 refuses it in its declaration gate, `UnknownField` at `…/shared_ocr/lines`, in every pack); a shared read without it keeps its revision | SEL-GRID G2, §1.491; [selection-graph.md](selection-graph.md), "The lines of a name box" |
| 22 | task | `read_list` under `operations` when it holds an object (a list reading), in a pack whose `control.json` `execution_mode` is `linear_steps` only (a page-graph list reading keeps row 8's revision): where the kernel's admission finds it (`TaskOperation.read_list`; `TaskProgram::validate_linear`, `LinearEffect::ReadList`), as rows 13 and 17 find a select step and a key step; a Runtime before 22 refuses it at admission, `contained_task_linear_invalid`, `reason=read_list` | S168-LK, §1.500; [linear-steps.md](linear-steps.md), "List reading steps" |
| 23 | control | `variables` of the document, whatever it holds, beside an element of `provides` whose `irreversible` holds `true` (a Runtime before 23 refuses such a package at admission, `variables_on_irreversible`): two members of one file, so read on its own (`variables_beside_irreversible`); `variables` beside a capability marked `false` or not marked keeps row 14's revision, an irreversible capability without `variables` row 4's | G-SLx, §1.501; [package-variables.md](package-variables.md), "A package that can do something irreversible" |
| 24 | root | `pack-catalog.json` whose `schema_version` is `actingcommand.pack-catalog.v2` (`CATALOG_V2_PACKAGE_REVISION`, by the contract crate's `catalog_package_revision`); a file of any other version keeps row 16's revision; `place` asks nothing of it | CV-1, §1.507; [pack-catalog.md](pack-catalog.md), "Interface" |
| 25 | task | `presses` under `operations`, whatever it holds (a whole number, `{fact_key, minus?}` or `null`), in a pack whose `control.json` `execution_mode` is `linear_steps` only: where the kernel's admission finds it (`TaskOperation.presses`; `TaskProgram::validate_linear`), as rows 13, 17 and 22 find a select step, a key step and a list reading; a Runtime before 25 refuses the member's name at its declaration gate, `UnknownField` at `/operations/<i>/presses`, in every pack, and this build refuses it in a page-graph task (`presses requires linear_steps`), which therefore counts nothing | LR-1, §1.513; [linear-steps.md](linear-steps.md), "Pressing on one page" |
| 26 | control | `given_by` of an entry of `variables`, whatever it holds: every Runtime before 26 refuses the member at the declaration (`variables_invalid` at `/variables/<i>/given_by`), in every pack | TK-1, §1.532; [package-variables.md](package-variables.md), "A variable a rule gives" |
| 27 | task | `others` under `read_list`, whatever it holds, in a pack of any execution mode (a Runtime before 27 refuses the member's name at its declaration gate, `UnknownField` at `/operations/<i>/read_list/others`, in every pack); a list reading without it keeps row 8's or row 22's revision (`LIST_OTHERS_REVISION`) | LIST-A, §1.533; [resource-readings.md](resource-readings.md), "A list of the wanted keys only" |
| 28 | root | `goals.json` (row 14's, moved: version 3 since, whatever version it holds, `goal_undeclared` below 28) and `goal-tables.json`, each by its presence at the zip's root, as `place` reads it (`goal_tables_undeclared` below 28), whatever it holds | RR1, §1.535; [standard-pack-goal-tables.md](standard-pack-goal-tables.md), "Interface" |
| 29 | task | `identity_templates` under `candidate_layouts` (a layout's pool; a slot's stands under `slots` and keeps its revision) and `region` under `features`, whatever they hold, in a pack of any execution mode (a Runtime before 29 refuses either member's name at its declaration gate, `UnknownField` at the member, in every pack) (`LAYOUT_POOL_REVISION`) | LIST-B, §1.536; [business-identity-consensus.md](business-identity-consensus.md), "A layout's pool" |
| 30 | task | `require_stationary` under `end` (a scan's end, of a select step or of a list reading), whatever it holds, in a pack of any execution mode (a Runtime before 30 refuses the member at its admission, whose reader of `end` denies every member but `check`, in every pack); the same name under another member needs nothing, and a scan without it keeps its revision (`STATIONARY_END_REVISION`) | LIST-C, §1.541; [selection-graph.md](selection-graph.md), "An end that must also be stationary" |
| 31 | task | `provider_evaluations` under `candidate_layouts` (a layout's own budget of OCR and NN evaluations for one projection, of either kind), whatever it holds, in a pack of any execution mode (a Runtime before 31 refuses the member's name where it reads a layout, its recognition pack's reader and its declaration gate, `UnknownField` at `/candidate_layouts/<i>/provider_evaluations`, in every pack); a layout without it keeps its revision (`LAYOUT_EVALUATIONS_REVISION`) | LIST-D, §1.544; [candidate-projection.md](candidate-projection.md), "Budgets" |
| 32 | root | `goal-tables.json` whose document writes `names`, whatever it holds (`GOAL_TABLE_NAMES_PACKAGE_REVISION`, by the contract crate's `goal_tables_package_revision`, as row 24 reads `pack-catalog.json`'s version); the same name inside a table needs nothing, and a file without it keeps row 28's revision; `place` asks nothing of it beyond row 28 | RR4a, §1.546; [standard-pack-goal-tables.md](standard-pack-goal-tables.md), "Names for people" and "Interface" |
| 33 | task | `loop` of a task file (a member of its top level), whatever it holds (a loop, `null`), in a pack whose `control.json` `execution_mode` is `linear_steps` only: where the kernel's admission finds it (`TaskProgram.linear_loop`; `TaskProgram::validate_linear`), as rows 13, 17, 22 and 25 find their steps; a Runtime before 33 refuses the member's name at its declaration gate, `UnknownField` at `/loop`, in every pack, and this build refuses it in a page-graph task (`loop requires linear_steps`), which therefore counts nothing; the same name under another member needs nothing (`LOOP_REVISION`) | #506 S1, §1.564; [linear-steps.md](linear-steps.md), "A bounded loop" |
| 34 | task | `reads` under `loop` (the marks a loop's round reads for the selects of its body), whatever it holds (the ids, `null`; fix round 1: this build's gate and kernel read `reads: null` as no `reads`, and it still needs 34, since a Runtime of 0.12.106 refuses the name), in a pack whose `control.json` `execution_mode` is `linear_steps` only, as row 33 reads `loop`; a Runtime of 0.12.106 refuses the member's name at its declaration gate, `UnknownField` at `/loop/reads`, and every one before it refuses `/loop` (row 33); the same name elsewhere in the file needs nothing, and a loop without it keeps row 33's revision (`LOOP_READS_REVISION`) | #506 S2, §1.570; [linear-steps.md](linear-steps.md), "A bounded loop", "What a round reads" |
| 35 | task | what stands for a reading's number, whatever it holds, in a pack of any execution mode: `words` under `dictionary` (of a reading mark's or a value-test side's `value`, or of a feature's `integer`), `dictionary` under `integer` (an `ocr_integer` feature's), `when_seen` under `resource_readings` (a reading mark's) and under `integer`; a Runtime before 35 refuses each at its declaration gate (`UnknownField` at `…/dictionary/words` and at `/resource_readings/<i>/when_seen`; a feature's `integer`, which denies unknown members, `InvalidType` at its layout), in every pack; the same names under another member need nothing, and a pack without them keeps its revision (`STAND_IN_REVISION`) | #506 S5, §1.571; [ocr-fields.md](ocr-fields.md), the paragraph of Workflow #506 S5; [resource-readings.md](resource-readings.md), "A check that stands for the number"; [business-identity-consensus.md](business-identity-consensus.md), "A check that stands for a number" |
| 36 | task | `maximum` under `presses` (a press step that presses a dialog's maximum), whatever it holds (`true`; `false` and `null`, which this build refuses, still name the member), in a pack whose `control.json` `execution_mode` is `linear_steps` only, as row 25 reads `presses`; every Runtime before it refuses the member's name at its declaration gate, `UnknownField` at `/operations/<i>/presses/maximum`, and this build refuses `presses` in a page-graph task (`presses requires linear_steps`), which therefore counts nothing; the same name elsewhere in the file needs nothing, and a press step of either other form keeps row 25's revision (`MAXIMUM_PRESS_REVISION`). Row 35 is another slice's | #506 S4, §1.572; [linear-steps.md](linear-steps.md), "The maximum" |
| 37 | task | `seek` under `page_order` (a select step's scan that seeks its page by a variable), whatever it holds, in a pack of either execution mode; every Runtime before it refuses the member at its kernel's reader of `page_order`, which denies unknown members (`contained_task_program_invalid`); the same name elsewhere in the file needs nothing, and a `page_order` without it keeps its revision (`SEEK_REVISION`) | #500 SEEK; [selection-graph.md](selection-graph.md), "A scan that seeks its page" |
| 38 | task | `others` under `select` (a select step that passes over a name out of its dictionary), whatever it holds (`pass_over`; another word and `null`, which this build refuses or reads as absent, still name the member), in a pack of either execution mode; every Runtime before it refuses the member's name at its declaration gate, `UnknownField` at `/operations/<i>/select/others`; a list reading's `others` is row 27's, the same name elsewhere in the file needs nothing, and a `select` without it keeps its revision (`SELECT_OTHERS_REVISION`) | #482 K1-S1; [selection-graph.md](selection-graph.md), "Passing over a name out of the dictionary" |
| 39 | task | `passed_over_fact_key` and `on_unresolved` under `read_list` (a list reading that writes how many positions it passed over, or whose list must be read whole), whatever they hold (`null` too, which this build reads as absent, still names the member), in a pack of either execution mode; every Runtime before it refuses either member's name at its declaration gate, `UnknownField` at `/operations/<i>/read_list/<member>`; the same names elsewhere in the file need nothing, and a `read_list` without them keeps its revision (`LIST_PASSED_OVER_REVISION`) | #482 K1-L and 6b; [resource-readings.md](resource-readings.md), "How many were passed over" and "A list that must be read whole" |
| 39 | task | `passed_over_key` under `on_empty` (a select step's second key for a passed-over end) and `uncertain` under `mappings` (a mapping of that end), whatever they hold (`null`, `false` and a refused value still name the member), in a pack of either execution mode; every Runtime before it refuses each name at its declaration gate, `UnknownField` at `/operations/<i>/select/on_empty/passed_over_key` and at `/scheduling_outcome/mappings/<j>/uncertain`; the same names elsewhere in the file need nothing, and an `on_empty` or a mapping without them keeps its revision (`PASSED_OVER_END_REVISION`) | #482 K1-S2; [selection-graph.md](selection-graph.md), "A second key for a passed-over end" |
| 40 | task | an `on_empty` (absent or `null`, none) under the `select` of the element of `operations` whose `id` is the `first` of the task file's `loop`, the select step that opens each round of a loop, in a pack whose `control.json` `execution_mode` is `linear_steps` only (this build refuses a `loop` in a page-graph task, which therefore counts nothing): members of an existing select step, which no member row can tell apart, so read on its own (`loop_opens_with_on_empty`); every Runtime before it refuses such a package at admission, `contained_task_linear_invalid`, `reason=loop_select_on_empty`; an `on_empty` of any other step, and a loop whose `first` declares none, keep their revision (`LOOP_ON_EMPTY_REVISION`) | #482 LOOP-EMPTY; [linear-steps.md](linear-steps.md), "A bounded loop", "A round" |
| 41 | root | `applications.json` whose entry of a server writes `system_application_ids`, whatever it holds (`SYSTEM_APPLICATION_IDS_PACKAGE_REVISION`, by the contract crate's `applications_write_system_ids`, as row 24 reads `pack-catalog.json`'s version); every Runtime before it reads the table as if the member were not there, and every Lab before it refuses it in `resource validate`; the same name elsewhere in the file needs nothing, and a table without it needs nothing of its own | #479 APP-SYS; [resource-declarations.md](resource-declarations.md), "The applications table" |
| 42 | task | `within_page` under `seek` (a seek's drag within its sought page), whatever it holds, in a pack of either execution mode; every Runtime before it refuses the member at its kernel's reader of `seek`, which denies unknown members (`contained_task_program_invalid`); the same name elsewhere in the file needs nothing, and a `seek` without it keeps row 37's revision (`WITHIN_PAGE_REVISION`) | [selection-graph.md](selection-graph.md), "A scan that seeks its page", "The drag within the sought page" |
| 42 | task | `band_height` under `lines` (a shared read's band of one line), whatever it holds (`null` too, which this build refuses, still names the member), of a layout of either kind, in a pack of either execution mode; every Runtime before it refuses the member's name at its declaration gate, `UnknownField` at `/candidate_layouts/<i>/shared_ocr/lines/band_height`; lines without it keep row 21's revision (`LINE_BAND_REVISION`) | OCR-BAND; [selection-graph.md](selection-graph.md), "A band of one line" |
| 43 | task | an element of `operations` whose `select` holds an object and whose `expect_after.expect_identity` names that element itself (`choice_of` its `id`), a select step's own `expect_identity`, in a pack whose `control.json` `execution_mode` is `linear_steps` only: members of a page graph's `expect_identity`, which no member row can tell apart, so read on its own (`select_reads_its_own_identity`); every Runtime before it refuses such a package at admission, `contained_task_linear_invalid`, `reason=expect_identity`; an `expect_identity` absent or `null`, one on any other step and a page-graph pack's keep their revision (`LINEAR_OWN_IDENTITY_REVISION`) | LINEAR-IDENTITY; [linear-steps.md](linear-steps.md), "Select steps" |
| 44 | root `interrupts.json` | `result` under `interrupts` holding `maintenance` (a game closed for maintenance), which every Runtime before it refuses as `malformed`, so the whole game root is `standard_pack_root_invalid` there (`MAINTENANCE_REVISION`) | MAINT-HOLD; [package-reference.md](package-reference.md), `interrupts.json` `result` |
| 45 | task | `again` (a block of the step plan gone through again), the member of the task file itself, whatever it holds (`null` too), in a pack whose `control.json` `execution_mode` is `linear_steps` only; every Runtime before it refuses the member's name at its declaration gate, `UnknownField` at `/again`, in a pack of any mode; this build refuses it in a page-graph pack at admission (`again requires linear_steps`), so it needs nothing there (`AGAIN_REVISION`) | LINEAR-AGAIN; [linear-steps.md](linear-steps.md), "Going again" |
| 46 | task | `on_unresolved` under `read_list` holding `warn` (a list that only warns when it gives no reading), in a pack of either execution mode; every Runtime before it refuses the word at its declaration gate, `InvalidValue` at `/operations/<i>/read_list/on_unresolved`; `fail` and `null` keep row 39's revision. And `on_unresolved` under `field_lists` (a field list's own word), whatever it holds (`null` too), in a pack of either execution mode; every Runtime before it refuses the member's name at its declaration gate, `UnknownField` at `/field_lists/<i>/on_unresolved`; a field list without it keeps row 11's revision (`READ_LOUD_REVISION`) | READ-LOUD; [resource-readings.md](resource-readings.md), "A list that must be read whole" |
| 47 | task | `external` under `operations` (an external step), whatever it holds (`null` too), in a pack whose `control.json` `execution_mode` is `linear_steps` only; every Runtime before it refuses the member's name at its declaration gate, `UnknownField` at `/operations/<i>/external`, in a pack of any mode; this build refuses it in a page-graph pack at admission (`external requires linear_steps`), so it needs nothing there (`EXTERNAL_REVISION`) | Workflow #501 S3; [linear-steps.md](linear-steps.md), "External steps" |
| 48 | task | `mode` under `region` holding `between_templates` (an OCR target's region between two templates), in a pack of either execution mode; every Runtime before it refuses the word at its declaration gate, `InvalidValue` at `/ocr_targets/<i>/region/mode`; a region of another mode keeps its revision (`BETWEEN_TEMPLATES_REVISION`) | [ocr-fields.md](ocr-fields.md), "A region between two templates" |
| 49 | task | `display_anchor` wherever it stands in the task file (a box's display anchor, on an `anchors[]`, `verify_templates[]`, `color_probes[]` or `ocr_targets[]` entry or its `color_check`), whatever it holds (`null` too), in a pack of either execution mode; every Runtime before it refuses the member's name at its declaration gate, `UnknownField` at the member; a task file without it keeps its revision (`DISPLAY_ANCHOR_REVISION`) | Workflow #522 S4b; [resource-declarations.md](resource-declarations.md), "A box's display anchor" |
| 50 | task | an element of `operations` whose `select` holds an object and whose `from` is the one page every destination it declares names (its `to` and its `expect_after.page_id`, each a page or a list of one, present and not `null`, at least one of them; a page compared as written or without the task file's `game` prefix), a select step that stays on its page, in a pack whose `control.json` `execution_mode` is `linear_steps` only: members of any select step, which no member row can tell apart, so read on its own (`select_stays_on_its_page`); every Runtime before it refuses such a package at admission, `contained_task_linear_invalid`, `reason=to_equals_from`; a select step whose destination is another page, and a page-graph pack's, keep their revision (`SELECT_STAY_REVISION`) | Workflow #463 SELECT-STAY; [linear-steps.md](linear-steps.md), "Select steps", "Choosing on one page" |
| 51 | task, navigation | `display_anchor` in a `click` (an input's own display anchor: a task operation's, a navigation edge's, a page operation's or a control point's click), and `click_display_anchor` wherever it stands in the task file (an `ocr_targets[]` entry's), whatever they hold (`null` too), in a pack of either execution mode; every Runtime before it refuses each name at its declaration gate, `UnknownField` at the member; a pack without them keeps its revision (`INPUT_ANCHOR_REVISION`) | Workflow #522 S4d; [resource-declarations.md](resource-declarations.md), "A box's display anchor" |
| 52 | task | `pause_ms` under `advance`, `reposition` or `within_page` holding an object (a scan's drag whose pause is written as a range, `{min_ms, max_ms}`), in a pack of either execution mode; every Runtime before it refuses it at its kernel's reader of the drag, which takes a whole number alone, `contained_task_program_invalid`; a whole number and `null` keep their revision (`PAUSE_RANGE_REVISION`) | the coordinator's work order of 12-20; [selection-graph.md](selection-graph.md), "Declaration", a drag's `pause_ms` |
| 53 | root | `realtime.json`, by its presence at the zip's root, as `place` reads it (`realtime_undeclared` below 53), whatever it holds (`REALTIME_PACKAGE_REVISION`); every installer before it refuses the zip as a member no layout knows | Realtime S1, the coordinator's rulings of 12-20; [package-reference.md](package-reference.md), "Standard package root", `realtime.json` |
| 54 | task | `resource_bookings`, a member of the task file itself, whatever it holds, in a pack of either execution mode; every Runtime before it refuses the member at its declaration gate, `UnknownField` at `/resource_bookings` (`BOOKINGS_REVISION`) | Workflow #522 BOOK-B2, the coordinator's rulings of 12-20; [resource-readings.md](resource-readings.md), "Bookings" |
| 55 | task | `display_anchor` of an element of `candidate_layouts` (a candidate layout's display anchor, of either kind), whatever it holds (`null` too), in a pack of either execution mode; every Runtime before it refuses the member at its declaration gate, `UnknownField` at `/candidate_layouts/<i>/display_anchor`; row 49 counts the same name anywhere in a task file, so a layout's gives 55 by this row; a pack without it keeps its revision (`LAYOUT_DISPLAY_ANCHOR_REVISION`) | Workflow #522 S4e, the coordinator's rulings of 12-20 on anchored scans; [resource-declarations.md](resource-declarations.md), "A box's display anchor" |
| 56 | root | `display-calibration.json`, by its presence at the zip's root, as `place` reads it (`display_calibration_undeclared` below 56), whatever it holds (`DISPLAY_CALIBRATION_PACKAGE_REVISION`); every installer before it refuses the zip as a member no layout knows. When both rows 55 and 56 apply, `standard-pack build` takes 56. | Workflow #522 C2a, the coordinator's rulings of 12-20 on the first-run calibration; [package-reference.md](package-reference.md), "Standard package root", `display-calibration.json` |
| 57 | root `interrupts.json` | `unknown_screen`, a member of the file itself, whatever it holds (`null` too); every Runtime before it refuses the member (`malformed`), so the whole game root is `standard_pack_root_invalid` there; the same name in an entry of `interrupts` or elsewhere needs nothing, and a file without it keeps its revision (`UNKNOWN_SCREEN_REVISION`) | the coordinator's rulings of 12-25 on the unknown screen; [package-reference.md](package-reference.md), "Standard package root", `unknown_screen` |
| 58 | task | `share` of an element of `color_probes` (the share of an area's pixels near a few colors), whatever it holds (`null` too), in a pack of either execution mode; every Runtime before it refuses the member at its declaration gate, `UnknownField` at `/color_probes/<i>/share`; a pack without it keeps its revision (`COLOR_SHARE_REVISION`) | the coordinator's rulings of 12-26 on the two color judgements; [resource-declarations.md](resource-declarations.md), "a share of an area's pixels" |
| 59 | root `bundle.json` | the use `standby` of a `maintenance` entry, read from its bytes (`STANDBY_PACKAGE_REVISION`); every reader before it refuses the whole file (`malformed`); a bundle that registers none keeps its revision | Workflow #526 standby; [runtime-config.md](runtime-config.md), "The standby package" |
| 60 | task | `instance_suppress_iou_milli` of an element of `candidate_layouts` (the suppression of a `repeated_anchor` layout's instance rectangles), whatever it holds (`null` too), in a pack of either execution mode; every Runtime before it refuses the member at its declaration gate, `UnknownField` at `/candidate_layouts/<i>/instance_suppress_iou_milli`; a pack without it keeps its revision (`LAYOUT_INSTANCE_SUPPRESS_REVISION`) | since 0.12.206; [candidate-projection.md](candidate-projection.md), "Generation" |

Revisions 13 and 14 (after the train 0.12.61a; register §1.376): no content needs 12 any more.
Revision 12 brought version 1 of `goals.json`, which this build reads no more; revision 14 brought
version 2, so a zip that carries the file declares 14. A version 1 file is not told apart here: it
is refused by the check, `goal_version_retired` at `/schema_version` (`package bundle --goals`
refuses it, so the build fails at its `bundle` step and writes no product), not by the revision.

Revision 15 (after the train 0.12.61c; register §1.385): the row reads two files of a pack
together, its `control.json` and its entry task file, as revision 7's layout row reads the task
files of a pack together. Like the kernel's test, it counts a terminal page on the path (a page an
operation leaves or reaches) too; every build refuses such a package at admission
(`contained_task_linear_invalid`, `reason=terminal_page`), so that raises the revision of a package
nothing admits. A terminal page in a task file that is not the entry task's needs nothing: no
admission reads it as the package's program.

Nothing else needs a revision: a game root's `tables/` (row 6: no member of a pack reads them),
`ui.json` (§1.240; no zip carries it since §1.438), the other root files and every other file of a
pack need 3. A
member is found by its name, its file and its place, not by the declaration reader, and where an
older member of the same name exists, by the value or the condition that tells them apart. Fix
round 2: a member the table counts under a holder is matched by the name of its direct holder
(the member that holds its object, itself or through its array); a member it counts anywhere in
its file is matched in the whole file, so a structure of another meaning that used the same
member name there would raise the number. None is known that the readers accept. A JSON file
that does not read needs nothing here (the `format` step refuses it). A feature that adds a
`package` revision adds its row, in its own slice
(`apps/actinglab/src/resource_verify/revision.rs`). `resource verify` keeps its rule, the highest
of 3, 10 with `notices/` and (Workflow #455 GOALS-PACK-1, register §1.498) 14 with `goals.json`
(Workflow #455 RR1, register §1.535: 28 with `goals.json` or `goal-tables.json`; Workflow #455
RR4a, register §1.546: 32 with a `goal-tables.json` that writes `names`, read from the laid file's
bytes by the function row 32 names, as it reads a carried `pack-catalog.json`'s version);
it reads no pack's content for it, so the two rows can still declare different revisions for one
commit (a follow-up slice on `resource verify`).

## What stays in the wrapper

The repository wrapper keeps what is the repository's policy, not a Runtime rule:

- the Tools pin (the release download, the archive SHA-256, `BUILD-MANIFEST.json` and the files
  beside the executable): the pin is the repository's Actions configuration and needs the network;
  a binary cannot attest that it is the pinned one, so the command reports its compiled head and
  its executable's SHA-256 for the wrapper to compare;
- the clean detached worktree (where temporary trees live, LFS and disk rules): the command only
  proves the tree is clean and at the commit;
- the commit author and committer allowlist (personal e-mail addresses; its range depends on pull
  request or push);
- the report index, the pre-push hook and "the base is contained in the remote main" (git hooks
  and the merge policy).

## Versioning against the pin

- **What versions the command:** its capability entry (`capabilities` lists `resource verify`
  with `report_schema: "actinglab.resource-verify.v1"`), the report's `schema_version`, and the
  regression case contract's `schema_version` (`actingcommand.resource-regression-case.v1`,
  [resource-regression-case.md](resource-regression-case.md)). The first Tools release that ships
  the command and the cases a repository needs is that repository's minimum pin.
- **A pin that predates the command.** The wrapper verifies the local Tools against the pin first,
  then reads `capabilities`. With no `resource verify`, or an unknown `report_schema`, it stops and
  names the minimum release; it never falls back to earlier steps silently. A repository keeps its
  earlier validation until its own pin bump.
- **A pin that lags the deployed Runtime.** The repositories are then checked by older rules than
  production applies. After each Runtime deployment the three repositories bump the Tools pin to
  that release, with a passing `verify`, so the pin never lags production by more than one
  deployment (coordinator decision D5, 2026-10-19).
- **A newer verify, older cases.** A case of another `schema_version` is never skipped silently:
  the runner answers it `not_run` with the warning `case_schema_unsupported` and it fails nothing
  (#463 RC-1, [resource-regression-case.md](resource-regression-case.md), "The reader"). What this
  command does with such a case is decided with its step, RV-2a, not built yet.

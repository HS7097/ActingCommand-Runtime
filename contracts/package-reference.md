# Package references and local source material

Workflow #336 option 丙: a package is identified by the `package_id` its `control.json`
declares (recorded as `package_label`) and found by its path. Since PKG-S4 no input surface
takes a package digest: the Runtime requests (`ContainedTaskRequest` and its recovery
binding, `PackageDebugRequest`, the contained Lab operation, contained observation and
saved-artifact OCR requests), the actingd configuration (`instances[].startup_package`,
`policy.procedure_manifest[]`), the Lab's `run start`, the MCP
tools and the actinglab flags name a package by its path alone, and a request or a
configuration that still names `expected_sha256` or `package_digest` does not decode. Since
PKG-S5 no package reference type remains (`PackageRef`, its content-directory and legacy ZIP
forms and the `sha256:`-prefixed serializers are gone with their last users): the bundle index
names each pack by its `package_id` (bundle v4, below), a Lab recording writes
`<package_id>.<ext>`, and `actinglab package digest` is an unknown command. The
`content-directory.v1` value below is only the content hash of the suspension rule.

## Content-directory admission

Workflow #336 PKG-S1 (option 丙): a package is admitted by its path, structurally. Neither a
digest of the package nor a pin inside it (a legacy manifest's per-file hashes, a select
step's `policy.sha256`, an OCR dictionary's or truth set's `sha256`) is computed or compared,
and no name is read as an identity; the one exception (Workflow #463 CH-1) is the content hash
the admission of a run's package computes once, only to record it (item 1 below). The path
alone chooses the reading:

| Path | Reading |
|---|---|
| a directory | the content directory, a source package |
| `*.json` | the single JSON container, a source package |
| `*.zip` without `resources/manifest.json` | the ZIP container, a source package |
| `*.zip` holding `resources/manifest.json` | an assembled (legacy) package, expanded as it is |

A source package never holds `resources/manifest.json` (`source_contains_derived_output`),
so the two kinds of ZIP are never confused. The locator itself is canonicalized first (links
above it are resolved); every entry inside a directory is read without following links, and
a file is opened without following a link. Admission runs in this order under one deadline:

1. The locator must be absolute. Nothing names the package but its path (PKG-S4). Since
   PKG-S2 the ledger and the evidence name a package by its `package_id` (`package_label`:
   `PackageAdmitted`, the entry-recovery facts, the Lab and observation evidence), never by a
   digest; since PKG-S4 neither does a package debug summary. Since Workflow #463 CH-1
   (Runtime 0.12.71, ledger revision 9; the owner's ruling of 11-16, which relaxes option 丙
   for computing and recording only) a run's admission record `PackageAdmitted` also carries
   the content hash its admission measured on the bytes it read (`content_hash`,
   [policy-suspension.md](policy-suspension.md), "Content hash"): only recorded, never a name
   of the package, never compared, never a reason to refuse.
2. The content is read into memory exactly once, as a table of `/`-separated relative paths
   and their bytes. A directory contributes every regular file at any depth; empty
   directories do not contribute. A regular file is read whole and treated by its extension
   (the table above, and "Containers"). Anything else fails
   `content_directory_not_directory`. Links, junctions and every other reparse point,
   including cloud placeholders, fail with `content_directory_link_or_type`. A relative
   path in a directory must be UTF-8 (`content_directory_path_encoding`). Every entry, from
   any container, passes the same rules with the same codes: the path is safe as defined
   for `bundle_path` and contains no `.git` segment (`content_directory_path_invalid`);
   paths that differ only by ASCII case fail with `content_directory_case_collision`;
   executable or script extensions are rejected as for ZIP entries. A file that starts with
   `version https://git-lfs.github.com/spec/v1` fails with
   `content_directory_lfs_pointer`. The existing file count, per-file, total and
   resident limits apply, and nesting is limited to 64 segments.
3. A directory's file identity (its volume and file index) is read before and after the
   read; if they differ, the directory was replaced while it was read (for example by the
   two renames of an in-place package update) and admission fails
   `content_directory_changed_during_read`, so a table read part from the old directory and
   part from the new one is never admitted (D16). A container or an assembled ZIP is read as
   one file and needs no such check.
4. The same snapshot is assembled in memory ("In-memory assembly" and the
   self-contained layout below) and issued. Nothing is read from disk afterwards.

The content hash `content-directory.v1` is the lowercase hex SHA-256 of the line
`actingcommand.package.content-directory.v1` followed by one line per file,
`<lowercase hex SHA-256 of the raw bytes>  <relative path>` (two spaces), ordered by the
UTF-8 bytes of the `/`-separated relative path; every line ends with `\n`. Raw bytes are
hashed: line endings, byte-order marks, alternate data streams, timestamps and
attributes are neither normalized nor included, and paths are not Unicode-normalized.
`actingcommand_contract::content_directory_digest` is the single implementation. It is the
content hash of the suspension rule (Workflow #336 M-PKG §3.3, [policy-suspension.md](policy-suspension.md)):
since PKG-S5 its one caller is containment's `measure_content_hash`, measured when a failure
suspends a pair and at a lift check (an assembled package ZIP is measured as the SHA-256 of the
whole file); no admission, authoring tool or recording computes it (guards S1-T7, S3-T6,
S5-T5). The same value can be recomputed with coreutils (Git Bash or Linux):

```sh
cd <package directory> && { printf 'actingcommand.package.content-directory.v1\n'; find . -type f -printf '%P\0' | LC_ALL=C sort -z | xargs -0 sha256sum -b | sed 's/ \*/  /'; } | sha256sum -b | cut -c1-64
```

## Containers

Workflow #336: the same content can be held by three containers. All three have the one
content hash; the container is chosen by the locator alone (a directory, or a regular file by its extension, ASCII case-insensitive) and
is recorded nowhere: requests and ledger records are unchanged. A Lab recording's
`record stop` writes its package as `<package_id>.zip` or `<package_id>.json` in these
containers (`lab-recording.md`, "Container and name").

| Container | Locator | Table entries |
|---|---|---|
| Directory | a directory | one per regular file, its raw bytes |
| ZIP | a regular file named `*.zip` | one per file entry, its decompressed bytes; directory entries (names ending in `/`) are ignored |
| Single JSON | a regular file named `*.json`, schema below | one per key of `files`, the UTF-8 encoding of its string value |

A regular file with another extension fails `content_container_unsupported`, and a container
file larger than the compressed-package limit (512 MiB) fails
`content_container_size_limit`. Every expanded entry then passes the entry rules of
"Content-directory admission" with the directory's codes; a path repeated inside one ZIP
fails `content_directory_case_collision` like two paths that differ only by case.

ZIP rules:

- An entry name is its raw bytes read as UTF-8, whether or not the entry sets the UTF-8 flag
  (never the CP437 reading of an unflagged name); bytes that are not UTF-8 fail
  `content_zip_entry_invalid`.
- A name must already be a `/`-separated relative path: no `\`, no `:`, no `..` segment and
  no leading `/` (`content_zip_entry_invalid`, the rule of ZIP package entries).
- Entry names are paths from the archive root (`control.json`, not `<D>/control.json`): zip
  the directory's contents, not the directory itself. Windows Explorer "Send to > Compressed
  (zipped) folder" and `Compress-Archive -Path <D>` add a top-level `<D>/`, and the package
  then has no `control.json` at its root and fails admission;
  `Compress-Archive -Path <D>\* -DestinationPath <D>.zip`
  or Python `shutil.make_archive(<out>, "zip", root_dir=<D>)` put the entries at the root.
- A symbolic link or any other non-regular entry fails `content_zip_entry_invalid`.
- An archive that cannot be read, an encrypted entry, an unsupported compression method or
  damaged entry data fails `content_zip_invalid`.

The single JSON container, `actingcommand.package.content-json.v1`:

```json
{"schema_version":"actingcommand.package.content-json.v1",
 "files":{
   "control.json":"{\n  \"schema_version\": \"Lab-1y.control.v2\",\n  ...\n}\n",
   "resources/operations/resources.json":"{\n  \"schema_version\": \"1.0\",\n  \"resources\": [],\n  \"resource_count\": 0\n}\n",
   "resources/operations/<task>/task.json":"{\n  \"schema_version\": \"0.9\",\n  ...\n}\n"}}
```

- The document is UTF-8 JSON without a byte-order mark, with exactly the two keys
  `schema_version` (exactly the value above) and `files`, an object with at least one key;
  anything else fails `content_json_invalid`.
- Every value of `files` is a string (`content_json_file_not_string`). A path that appears
  twice fails `content_json_duplicate_path`; it is never resolved by keeping either value.
- Any all-text content directory fits, with any number of tasks and files; a file that is not
  UTF-8 text (an image, for example) needs a directory or a ZIP.

Why one content has one content hash in every container: the hash depends only on the table of
paths and bytes, sorted by path, so ZIP compression, timestamps and entry order, and JSON key
order, whitespace and escaping (`"\u00e9"` or `"é"`) take no part. A JSON string decodes to
exactly one sequence of code points (unpaired surrogate escapes and non-UTF-8 input are
refused) and has exactly one UTF-8 encoding. Nothing is normalized: line endings, byte-order
marks inside a file and key order stay as they are. Extracting a ZIP, or writing every JSON
string to its path as a file, gives a directory with the same hash; zipping a directory's
contents with `/`-separated UTF-8 names, or storing each file of an all-text directory as its
string, gives a container with the same hash. Files stay strings rather than inline JSON
objects so that the bytes, and the hash, never depend on how a serializer writes JSON.

`actingcommand_pack_containment::expand_content_container` expands container bytes in
memory under these rules; `Containment::load_content_entries` (and its
`ExternallyVerifiedBundle` and `PreparedContainedTask` wrappers) admits such a table as
admission of a read locator does from step 2 on, entry rules included (and, like every
admission, compares no digest), so a container can be checked before it is written. Since
Workflow #336 PKG-S1 an instance's `resource_package` and `startup_package`
(`contracts/actingd-check-config.md`) are read by their path like every other locator.

A Runtime from before Workflow #336 refuses a container file with
`content_directory_not_directory`, and its configuration check refuses a procedure binding
that points at one with `procedure_package_not_regular` (see
`contracts/actingd-check-config.md`), in both cases before any package is admitted.

To expand a JSON container into a directory (Python 3, standard library only; the target
directory must not exist):

```python
import json, os, sys

SCHEMA = "actingcommand.package.content-json.v1"

def unique(pairs):
    found = {}
    for key, value in pairs:
        if key in found:
            sys.exit(f"content_json_duplicate_path: {key}")
        found[key] = value
    return found

source, target = sys.argv[1], sys.argv[2]
with open(source, "rb") as handle:
    document = json.loads(handle.read().decode("utf-8"), object_pairs_hook=unique)
if not isinstance(document, dict) or set(document) != {"schema_version", "files"} \
        or document["schema_version"] != SCHEMA \
        or not isinstance(document["files"], dict) or not document["files"]:
    sys.exit("content_json_invalid")
os.mkdir(target)
for path, text in document["files"].items():
    if not isinstance(text, str):
        sys.exit(f"content_json_file_not_string: {path}")
    parts = path.split("/")
    if "\\" in path or ":" in path or any(part in ("", ".", "..") for part in parts):
        sys.exit(f"content_directory_path_invalid: {path}")
    destination = os.path.join(target, *parts)
    os.makedirs(os.path.dirname(destination), exist_ok=True)
    with open(destination, "xb") as handle:
        handle.write(text.encode("utf-8"))
```

The coreutils formula above, run in the resulting directory, gives the container's content hash.

## Git source-tree references

The Git source-tree loader is retired (Workflow #288 A4), and Workflow #336 PKG-S5 removed the
reference type with the rest of `PackageRef` (and the code `source_tree_loader_retired` with
it): no input names a package by a source tree, and containment never runs Git.
`actinglab capabilities` does not list it.

## In-memory assembly

Only after the entire snapshot is read may it be parsed. The same in-memory bytes
feed the pure parser owned by `pack-containment::source` and the normal reference
closure/recognition/navigation validation. The entry execution document also uses the
existing `canonical_task` transformation (including inferred guards and canonical click
geometry). The loaded capability retains original source entry bytes for provenance and
restore alongside that derived execution document.

## Self-contained source layout

The bundle contains `control.json` with the existing Lab control fields, and:

- `resources/operations/resources.json`: shared resource IDs and optional authored
  `control_points` used by navigation parsing.
- `resources/operations/<task>/task.json`: original operation declarations. The entry
  operation supplies `locale`, `coordinate_space` and `defaults` for parsing;
  `control.json` supplies canonical `game`, `server` and `entry_task_id`. **`server` (required,
  not blank) says which server the package was made on**: the client its pages, texts and
  templates were taken from ([server-keys.md](server-keys.md)). The scheduler gives a package only
  to instances of that server. A run started by hand on an instance of another server is not
  refused for it: that is how a package is tried there (a select step alone still ends such a run,
  `selection_fact_context_mismatch`). `package check` and `packs` show it.
- All referenced templates, OCR dictionaries/truth sets and operation dependencies at
  their declared local paths inside this tree.
- Optional `resources/navigation/<game>.<server>.projection.json` source annotations.
- Optional `resources/loading.json` (`actingcommand.pack-loading.v1`) and `resources/loading/`,
  the pack's loading copy (Workflow #407 LOAD-1, since 0.12.37;
  [resource-declarations.md](resource-declarations.md), "Loading pages"), written by `actinglab
  package loading --write`. The loader compiles it with the pack (Workflow #407 LOAD-2, since
  0.12.37, "The compiled copy" there): its pages join the derived page set's member `loading`,
  outside its pages, and its targets the derived recognition pack. No run waits on them yet
  (LOAD-3 runs them). A file below `resources/loading/` is part of the copy.

Recognition pack/pages, navigation, operation index, primitives and the derived manifest
(only its `entry_task_id`, no file hashes since Workflow #336 PKG-S1) are derived only in
memory. A source tree containing those generated output
paths is rejected. All operations and shared dependencies in the self-contained bundle
are parsed together; references to missing resources fail before any input.

## Template variants

Workflow #392 DA-V (since 0.12.138; the coordinator's rulings of 12-06): a package may carry
another image of any of its templates for the instances that name a variant
([runtime-config.md](runtime-config.md), "Template variants"), at
`resources/template_variants/<name>/<template_path>`. `<name>` is 1 to 32 bytes of `[a-z0-9_-]`,
not starting with `-`. No rule changes, and a template without a variant image is read at its own
path.

Workflow #392 V5b (0.12.139): **`<template_path>` is the template's whole path below
`resources/`**, the path its image has in the package with `resources/` taken off, which is not
always the path a rule writes:

- A source package's rules write a template's path relative to the directory of the operation
  that declares it (`anchors[].template`, `verify_templates[].template` and
  `operations[].verify_template` of `resources/operations/<operation>/task.json`). Its variant is
  `resources/template_variants/<name>/operations/<operation>/<the path as the rule writes it>`.
- A recognition pack's `template_path` (an assembled package's `.pack.json`) is already the whole
  path below `resources/`, and is written after `<name>/` as it is.

For example, with made-up names, a source package whose operation `sample_task` declares a
verify template `"template": "assets/confirm.png"` and an anchor `"template": "assets/title.png"`,
with a variant `handset_a` of the first and a variant `tablet_b` of both:

```text
resources/
  operations/sample_task/task.json
  operations/sample_task/assets/confirm.png
  operations/sample_task/assets/title.png
  template_variants/handset_a/operations/sample_task/assets/confirm.png
  template_variants/tablet_b/operations/sample_task/assets/confirm.png
  template_variants/tablet_b/operations/sample_task/assets/title.png
```

`template_variants/handset_a/assets/confirm.png`, the path as the rule writes it without its
operation's directory, stands for no template and refuses the package (`shadows_nothing`). Before
placing a package with variants, run `actinglab package check --package <package>`: its answer's
`template_variants` names each variant with how many of the package's templates it covers
(`covers`) beside how many there are (`templates`), so that a misspelt directory or an image left
out shows before any instance reads it. The Lab's offline readings of a saved frame read the
package for the variants `--template-variants` names ([runtime-config.md](runtime-config.md),
"Template variants", "Offline"). `actinglab standard-pack adopt --replace` and a new recording
replace the whole pack directory: variants they do not bring are put back by hand (adopt warns
`adopt_template_variants_dropped`, [standard-pack-authoring.md](standard-pack-authoring.md)).

Admission checks the directory whichever instance the package is prepared for, file by file in
path order, and refuses the package at the first file that breaks a rule,
`package_template_variant_invalid` with `template_variant_problem`: `name_invalid` (the directory
is no variant name), `shadows_nothing` (the path below it is no template of the package, or the
template's own file is not there) or `size_differs` (not the template's width and height); the
refusal names the file's `path` inside the package, and `package check` answers both in
`details.outcome.values`. Each variant's images then pass the template admission that reads pixels
(a mask, the `ccorr_normed` flat-field floor, scales;
[resource-declarations.md](resource-declarations.md)) as the templates do, refused with that
rule's code (`resource_declaration_invalid`, its text naming the variant); an image that does not
decode is refused as a template that cannot be read. A variant image is cut with its
template's own box from a frame brought to the package's base (the Lab's frames are), never from
the device's own frame; its box cannot be checked, only its size. Variant images are part of the
package's content hash, and each package carries its own: a template shared by several packages
takes its variant in each. `package` does not move: an earlier Runtime admits such a package and
reads its templates alone.

## Content-directory tools and the bundle index

Workflow #336 PKG-S5 retired `actinglab package digest`: it is an unknown package command. No
tool names a package by a digest; a pack is named by the `package_id` its `control.json`
declares.

`actinglab package bundle --applications <file> --packs-root <directory> --out <new
directory> [--source-repository <owner>/<name> --source-commit <commit>] [--maintenance <file>]
[--pages <file>] [--interrupts <file>] [--navigation <file>] [--schedule <file>]
[--display-layout <file>] [--loading <file>] [--notices <directory>] [--goals <file>]
[--goal-tables <file>] [--realtime <file>] [--display-calibration <file>]` lays out the resource
section of a standard package:

```text
applications.json              the given applications table, copied byte for byte
bundle.json                    actingcommand.bundle.v4
pages.json                     with --pages, copied byte for byte (Workflow #373 NAV-T)
interrupts.json                with --interrupts, copied byte for byte
navigation.json                with --navigation, copied byte for byte
schedule.json                  with --schedule, copied byte for byte (ROUT-L RL-1a)
display-layout.json            with --display-layout, copied byte for byte (Workflow #392 DA-4)
goals.json                     with --goals, copied byte for byte (Workflow #455 G-R1)
goal-tables.json               with --goal-tables, copied byte for byte (Workflow #455 RR1)
realtime.json                  with --realtime, copied byte for byte (Realtime S1)
display-calibration.json       with --display-calibration, copied byte for byte (Workflow #522 C2a)
loading.json                   with --loading, copied byte for byte (Workflow #407 LOAD-1)
loading/<file>.png             with --loading, every template it declares, byte for byte
notices/<path>                 with --notices, every file of the directory, byte for byte (Workflow #444)
packs/<package_id>/control.json
packs/<package_id>/resources/...
```

Every entry of `--packs-root` must be one pack source directory (anything else fails
`package_bundle_packs_root_invalid`), and it must hold one at least: an empty one fails
`package_bundle_packs_empty` with `path` `packs`, the standard package's pack directory, never
the given directory's local path (Workflow #411 A40). Each is read with the loader's snapshot; only
`control.json` and `resources/**` are copied into `packs/<package_id>/`, named by the
`package_id` that `control.json` declares, and the copy is read again and admitted in full by
its path (structural admission; no digest is computed). A `package_id` that is not one path
segment or is a name the game root reserves, or that two pack directories both declare, fails
`package_bundle_index_invalid`. The reserved names (`reserved_package_id`, any ASCII case) are
`tables` (the game root's tables directory), a root file's name, every one of which is
`<kind>.json` (Workflow #373 NAV-T, M-373 §3.1), and what a replacement in place leaves,
`<name>.part` and `<name>.old-<unix_ms>`. Its `control.json` must state
the applications table's `game` and one of its servers (`package_bundle_pack_mismatch`), and
every `servers.<server>.default_package_id` must name a pack of that server
(`package_bundle_default_package_missing`). The output is written to `<out>.part` and renamed
to `--out` only when complete; `--out` and `<out>.part` must not exist
(`package_bundle_out_exists`). A failure leaves `<out>.part` in place and names it; nothing
is removed.

**Standard-pack root files** (Workflow #373 NAV-T, M-373 §3.9 second row). `--pages`,
`--interrupts` and `--navigation` name the root files the standard package carries beside
`bundle.json` (a flag without its path is refused, a file that cannot be read is
`validation_failed` naming it). With any of them every pack is admitted for real
(`PreparedContainedTask::describe_navigation_path`, the admission of `describe_path`), the game
root the bundle makes is read by the one structure check every reader runs
(`read_standard_pack_root`, "Standard package root" below: a refused file is
`standard_pack_root_invalid` with `game`, the given file's `path`, `standard_pack_problem` and
`json_pointer`), and its packages are cross-checked. Every package of the registry
(`bundle.json`) is admitted, once, by its directory, with or without the navigation files
`pages.json`, `interrupts.json` and `navigation.json` (Workflow #411 A25); a package already
admitted by its path is not admitted again, and none is skipped. The packages the files name are
checked for their parts, as the Runtime checks them when a run first uses them:

1. each feature package of `pages.json` is a `recognize_only` package of the game and its bundle
   server whose pages are exactly the listed pages (its admission checks the REC-M static budget
   of its page set);
2. each edge's package can be a layer of a run of its server, its entry holds the edge's `from`
   (its `entry_page`, or a `linear_steps` package's first step page), it ends on the edge's `to`,
   and its entry is no application entry (`any`);
3. each recovery chain, handler and `then.run` package can be a layer and declares no
   prerequisite package of its own;
4. each handler's entry holds its interrupt page;
5. (Workflow #411 B15, [remedies.md](remedies.md); slice R1, register §1.111) across the packages
   of the game root: every capability a mapping's `remedy` names is provided by a package of the
   root, the packages' remedies and provided capabilities form no cycle, and the providers of one
   capability declare identical parameters. A remedy that breaks this is reported (below), never
   refused: the Runtime stops such a remedy for a person at run time.

"Can be a layer" is the Runtime's predicate (`prerequisite_incompatibility_with`): no
`store_update` package (STORE-FG-1, since 0.12.29; [resource-declarations.md](resource-declarations.md),
"Store update packages"), no `recognize_only` package, stability termination, post-admission OCR,
readings, adjustments, `on_empty` select step or designated operation, and the game, the package's
bundle server, and
the resolution of that server's feature package (the one every run of the server that navigates
or handles a shared interrupt page uses; a server without one compares no resolution). A
package that does not fit is `package_bundle_navigation_package_invalid` with `package_id` and
the `navigation_role` and `navigation_problem` the Runtime's
`contained_task_navigation_package_invalid` would carry; a package that cannot be admitted is
`admission_failed` with the loader's refusal as its cause. Then the report "entry page not in
the list" (M-373 §4.4, §10.1 NAV-4): one `package_bundle_entry_page_unlisted` warning (with
`package_id` and `page_ids`) in `warnings` per pack whose entry pages, as the Runtime's entry
gate reads them when its game has navigation data, are not all listed in `pages.json`. Then,
with `interrupts.json` (Workflow #411 B35), one `package_bundle_interrupt_page_shadowed` warning
(with `package_id` and `page_id`) in `warnings` per package of the registry and shared interrupt
page it declares itself, in registry order and then `interrupts.json` order: a page a package
declares is its own, so that shared interrupt page does not act for its runs
([README.md](README.md), "Shared interrupt pages"), and a shared interrupt page added later changes
nothing for it. A feature package of `pages.json` (its pages are the list's) and a handler of
that page (its entry holds the page) declare it by their part and are not reported; UPD-1
(since 0.12.30): so does a store update package (`control.json` `store_update`) for a page whose
entry names a `result`, the page its run starts from; nothing is refused. Then, with or without the navigation files (STORE-FG-1, since 0.12.29; design-store-fg
§8.1), one `package_bundle_store_tap_unlocated` warning (with `package_id` and
`pack_operation_id`) in `warnings` per package of the registry and declared store operation
(`control.json` `store_update`) whose click taps a fixed place (`point`, `rect`,
`specific_rect`) instead of a target located on the frame, in registry order and then
declaration order: a store's buttons move between devices; nothing is refused. Then, with or
without `pages.json` (Workflow #428 CFL-2), one
`package_bundle_preprocess_divergent` warning (with `package_id`, `target_id` and the shared
read's `json_pointer` in the pack's recognition pack) per package of the registry and OCR target
that a layout's shared read would serve but whose `preprocess` chain differs from the read's, so
that it reads on its own ([selection-graph.md](selection-graph.md), Shared OCR read,
Preprocessing), in registry order and then the recognition pack's order; nothing is refused.
Next, with or without `pages.json`, the anchors' cross-check (Workflow #522, since 0.12.184;
the coordinator's rulings of 12-20 on the anchors' cross-check). On each common page, compare
targets and candidate layouts of the same kind and id as in [display-adapter.md](display-adapter.md)
section 14, "The boxes of a page". Compare the declared words, not inherited values:
`display_anchor`, `click_display_anchor` and `color_check/display_anchor`. An operation's own click
does not count. For each member the first package in registry order with that box is the baseline.
A target without a click, for example, neither sets nor tests the baseline of a click.
Different words, or a word missing on one side only, give one `package_bundle_anchor_divergent`
warning per later package, target or layout and member, at the first differing page in its page set.
It names `package_id`, `baseline_package_id`, `page_id` without the game prefix, `target_id` or
`layout_id`, and `member`; `display_anchor` and `baseline_display_anchor` each appear only when
declared. When a page or target id does not fit the key table, the check still compares it in
full. The warning gives the page's zero-based `index` in its page set instead of `page_id`, or
the target's `json_pointer` in the recognition pack instead of `target_id`, as needed.
The warning changes neither admission nor the package revision.
After them, the report of item 5: one `package_bundle_remedy_invalid` warning in `warnings` per finding,
with `package_id`, `remedy_problem` (`capability_unprovided`: no package of the root provides the
capability; `cycle`: one entry per package on the cycle; `parameters_mismatch`: two providers of
one capability declare different parameters) and `need`, `capability` and `outcome_key` where they
apply; a root whose remedies are all provided reports nothing new. Since 0.12.200, after it, with or
without `pages.json`, one `package_bundle_page_brightness_unchecked` (info) per package of the
registry and page of its page set that has required targets and none that checks colour or
brightness, with `package_id`, `page_id` without the game prefix and `count`, how many required
targets the page has, its anchor among them. A template's score is a normalized correlation and a
text is read by its shapes: both stay as they were when a popup darkens the whole screen, so such a
page is recognised below the popup as if nothing covered it, unless one of its `forbidden` targets
knows that popup. What notices the darker screen is a color probe (`expected`, `digest` or `share`),
a template's `color_check` and a template's `luma_floor` that sets one of its floors; a check counts
when it is `all_of` and one member does, or `any_of` and every member does. Only required targets
count: an `any_of` group of the page and a `forbidden` target do not, and a page without a required
target is not judged. To be rid of the hint, give one required template a `color_check` or a
`luma_floor`, or add a required color probe. The hint changes neither admission nor the package
revision, and a bundle written without any root file is not cross-checked, so it has none.
ROUT-L RL-1a
([standard-pack-schedule.md](standard-pack-schedule.md)): with `--schedule`, every pack is admitted
for real as with the other root files, and after the report the file is composed by the Runtime's
composer with one bound instance per server of the registry: a refusal is
`standard_pack_root_invalid` with `game`, the given file's `path`, `standard_pack_problem`
(`schedule_invalid`, `rule_package_unregistered` or `rule_id_conflict`) and `json_pointer`, and each
package of the registry that is neither maintenance-role, named by a rule nor held is one
`standard_pack_package_unclassified` warning (with `game` and `package_id`) in `warnings`.
UPD-1 fix round 1 (since 0.12.30; [standard-pack-schedule.md](standard-pack-schedule.md), "The
store update rule"): then a rule whose package declares `store_update` (read by the Runtime's
metadata reader) and whose `cooldown_ms` is 0 is refused the same way, `schedule_invalid` at
`/rules/<i>/cooldown_ms`: with no cooldown, a store that has no new version yet would have the
store update package and the game's next run meet the dialog in turn without a pause. Workflow
#392 DA-4 (model 392 v1.2 §4.1): `--display-layout` names the game's display
declaration; every pack is admitted for real as with the other root files, the file is read by
the one structure check ("Standard package root", `display-layout.json`: a refusal is
`standard_pack_root_invalid` with `game`, the given file's `path`, `standard_pack_problem` and
`json_pointer`), and it is laid beside `bundle.json` as `display-layout.json` whatever the given
file is named; it names no package, so the cross-check checks nothing more of it. Workflow #455
G-R1 (since 0.12.60; [standard-pack-goals.md](standard-pack-goals.md)): `--goals` names the game's
goal declaration; every pack is admitted for real as with the other root files, and after the
composition (with `--schedule`) the file is read and its references held to the root the bundle
makes, no table judged (the bundle holds none): a refused file is `standard_pack_root_invalid` with
`game`, the given file's `path`, `standard_pack_problem` (one of the file's words, its first
problem) and `json_pointer`, and an accepted one is laid beside `bundle.json` as `goals.json`.
Workflow #455 RR1 (since 0.12.92; [standard-pack-goal-tables.md](standard-pack-goal-tables.md)):
`--goal-tables` names the game's tables of goals, read with `--goals` by the same check (its
items' pools held to the root's, its tables given to the records entries of `--goals`): a refused
file is refused the same way, after a refused `--goals`, and an accepted one is laid beside
`bundle.json` as `goal-tables.json`. Realtime S1 (since 0.12.181): `--realtime` names the game's
realtime declaration ("Standard package root" below), held to the packages it names after the
cross-check: a refused file is refused the same way, an accepted one is laid beside `bundle.json`
as `realtime.json`, and each entry whose package recognises over several frames or with an OCR or
NN model adds `package_bundle_realtime_consensus` or `package_bundle_realtime_model` to `warnings`.
Workflow #522 C2a (since 0.12.183): `--display-calibration` names the game's calibration
declaration ("Standard package root" below), held after the cross-check to the bundle's page list
and to every feature package of it: a refused file is refused the same way, and an accepted one is
laid beside `bundle.json` as `display-calibration.json`.
The root files are copied byte for byte last.

**Loading pages** (Workflow #407 LOAD-1, since 0.12.37; [resource-declarations.md](resource-declarations.md),
"Loading pages"). `--loading` names the game's `loading.json`, with its templates in the
`loading/` directory beside it. Before anything is written, every pack of `--packs-root` is
checked as `package loading --check` checks it (below), for the applications table's game; any
issue refuses the bundle with every issue listed, and nothing is written. Then the file is laid
beside `bundle.json` as `loading.json`, and every template it declares as `loading/<file>.png`,
byte for byte, after the other root files: they are there for audit only, and no reader of the
installed root uses them but `standard-pack check`. Without `--loading`, a pack that carries a
loading copy (`resources/loading.json` or `resources/loading/`) is refused with
`standard_pack_root_invalid`, `standard_pack_problem` `loading_pack_stale`, its `package_id` and
the copy's `path`, one per such pack, and nothing is written: a copy is never bundled unchecked.

`actinglab package loading --root-file <loading.json> --packs-root <directory> (--write |
--check)` (Workflow #407 LOAD-1, since 0.12.37) copies a game's loading pages into its packs, or
checks the copies. `--packs-root` is read as `package bundle` reads it (every entry one pack
directory, read with the loader's snapshot and admitted by its path); the game is the packs'
game. The root file is checked by the contract crate's `parse_standard_pack_loading`, and every
template it declares must be a PNG of more than one colour in the `loading/` directory beside it
(`loading_template_invalid` otherwise). A pack's copy is the root file's pages that apply to the
pack's server, only the targets they name and their templates, the root file's `defaults`,
`coordinate_space` and `max_ms` (`StandardPackLoading::for_server`); a pack that
`exclude_packages` names, or of a server no page applies to, takes none. These are refused, each
an issue: a pack of another game (`game_mismatch`, its `package_id`), an `exclude_packages` entry
that names no pack (`package_not_listed`), a pack that takes pages and declares another
`coordinate_space` (`loading_coordinate_mismatch`) or a page or target of a copied id itself
(`loading_page_collision`, `loading_target_collision`, at the page's or target's id in the root
file). Every refusal is `standard_pack_root_invalid` (exit 2) with `game`, `path`,
`standard_pack_problem`, `json_pointer` and, for a pack's issue, `package_id`; `details.issues`
lists every issue and `details.outcome` is the first; nothing is written. A copy is current when
its `resources/loading.json` reads (`parse_pack_loading`) as the copy the root file makes and its
`resources/loading/` holds exactly the copy's templates, byte for byte; a pack that takes none is
current when it carries neither.

- `--check` writes nothing. It answers `{status: "checked", game, root_file, max_ms, packs}`, each
  pack `{package_id, server, pages, excluded, state: "current"}`, or refuses with one
  `loading_pack_stale` per pack that is not current, its `path` the first file that differs.
- `--write` writes every file of every pack that is not current, each to `<file>.part` and renamed
  over the file, the templates before `resources/loading.json`, and answers `status: "written"`,
  a pack it wrote with `state: "written"`. It removes nothing: a pack that holds a file its copy
  no longer has (a template no page reads any more, or a copy of a pack that now takes none) is
  refused first, one `loading_pack_stale` per such file, and nothing is written. A failed write is
  `package_bundle_write_failed` naming the file and the files already written.
- Under the global `--dry-run`, `--write` refuses what it refuses, writes nothing and answers
  `status: "preview"` with `dry_run: true`, `written: false`, a pack it would write with
  `state: "stale"`.

**A pack that carries a loading copy needs a Runtime that reads it.** From LOAD-2 (0.12.37) the
loader compiles the copy and refuses one that breaks a rule against its pack; a Runtime before it
admits such a pack and runs it as without the copy, and no Runtime of 0.12.37 waits on a loading
page yet (LOAD-3 runs them). So the resource side writes copies only for a Runtime that reads
them, and deploys in that order: the Runtime first, then the packs. `package loading` itself
reads each pack without its copy (the copy is what it compares and rewrites), so a stale or
broken copy is reported and rewritten, never refused by the loader first.

`actinglab standard-pack check --root <game root>` runs the same checks on an installed game
root `<standard_packs.root>/<game>/` (the game is the directory's name; its packages are the
directories its `bundle.json` lists): the root files it holds, the cross-check and the report,
and (ROUT-L RL-1a) the root's `schedule.json` as `--schedule` is checked above, and (Workflow
#392 DA-4) its `display-layout.json` as `--display-layout` is, and (Workflow #407 LOAD-1) with
its `loading.json`, every package's loading copy as `package loading --check` checks it, the
templates read from the root's `loading/` (the file is then listed in `root_files`, last), and
without it, every package that carries a loading copy is refused (`loading_pack_stale`); from
LOAD-2 this check runs before the cross-check admits the packages, whose loader compiles a copy,
so a stale copy is named as stale. Workflow #455 G-R1 (since 0.12.60): with `goals.json` (listed
in `root_files` after `display-layout.json`), the file is read after the composition and held to
the root (Workflow #463 V1: no table since); each problem of a refused file is one
`standard_pack_root_invalid` warning, last, in file order, and the root is checked as without the
file ([standard-pack-goals.md](standard-pack-goals.md), "Who reads it"). Workflow #463 V1 (since
0.12.61, register §1.378): before it, the root check of the variables the packages' control
declarations declare, each problem one `standard_pack_root_invalid` naming the package's
`control.json` and (since 0.12.145) its `package_id`; since 0.12.145 (D1) the check refuses the
root with them (a non-zero exit, `details.issues` every one), until 0.12.144 each was a warning
([package-variables.md](package-variables.md), "Shared names and the root check"). It only
reads. Every package of the registry is admitted, once, by its directory, with or
without the navigation files (Workflow #411 A25): a package a root file names first for its
part, every other package of the registry after them. Its answer is `{status: "checked", root,
game, root_files, pack_count, warnings}`, and (Workflow #444 NOTICES-3) `notices` `{files,
bytes}` when the root holds `notices/`, whose files it checks by the notices rules ("Notices"
below; `notices` never joins `root_files`), given only once every package of the registry was
admitted; `pack_count` is the registry's length, and `warnings` is the report (empty when there
is nothing to report; its entry-page entries need `pages.json`). Workflow #453 S8 (since 0.12.60,
register §1.355): last, always, `models`, the models the root's packs need: the union of the
models their recognition packs' OCR and NN targets name (`model_ref`, `model_sha256`), read from
the packages the cross-check admitted, each `{model_ref, model_sha256, packages}`, a model several
packs name listed once with each of them, in byte order of `model_ref`, then of `model_sha256`,
each model's `packages` in byte order of `package_id`; `[]` for a root whose packs name none. It
is an added member: every member before it and the exit code are as before. Workflow #463 V1 (since
0.12.61, register §1.378): after it, `variable_provenance` `{pack: [names], model: [names]}` when a
package of the root declares variables, each variable that applies by who wrote its default
([package-variables.md](package-variables.md); from V1 fix round 1 to 0.12.77 also `not_applying`
`[{name, standard_pack_problem}]`, absent when empty, each variable a package that counted as
irreversible by the whole root declared, `variable_irreversible_by_root`, a member Workflow #455
G-SLx, 0.12.78, removed with the rule); absent otherwise, so a root without variables answers as
before. Workflow #522 BOOK-B6 (since 0.12.190; [resource-readings.md](resource-readings.md),
"Bookings", "The Lab's checks"): then `resource_bookings`, every booking the packages declare, absent
when none books, each with `turn_counting` since 0.12.202. In `warnings`, before the variables'
problems: `standard_pack_booking_key_unread`, `standard_pack_booking_amount_differs` and, since
0.12.202, `standard_pack_booking_turns_uncounted` for each uncountable entry. A root without any
root file is `standard_pack_root_invalid` `bundle_missing`; a `bundle.json` whose `packs` lists no pack is
`package_bundle_packs_empty` with `path` `bundle.json` and `json_pointer` `/packs` (Workflow #411
A40); a package a root file names that cannot be admitted (its directory missing too) is
`admission_failed` for its part; any other package of the registry that fails admission, or whose
directory is missing, is `package_invalid` naming its directory (exit 2). Its `details.outcome`
(Workflow #411 A41) is `package_invalid` with the directory below the game root as `path`, caused
by the admission's own outcome; a task declaration that is no JSON document is
`source_operation_invalid` with the declaration's `path` inside the package and, where the parser
gives one, its `line` and `column`, caused by the parser's text (`foreign_data_error`).

`resource verify` runs this check on the installed root it lays out from the bundle
([resource-verify.md](resource-verify.md), Workflow #411 RV-1).

`actinglab standard-pack compose --root <standard_packs.root> --instance <alias>=<game>/<server>
... --out <new directory>` (ROUT-L RL-1a) composes the schedule rules of the bound games below
`--root` for the given bindings, as the Runtime composes them, and writes the four V2 documents and
`manifest.json` into a new directory; its rules and its answer are in
[standard-pack-schedule.md](standard-pack-schedule.md), "Tools".

The bundle index v4 (`actingcommand_contract::BundleIndex`, checked by `validate()`) is a file
format only and is never recorded in the ledger:

```json
{"schema_version":"actingcommand.bundle.v4","game":"neutral",
 "source":{"repository":"example-owner/neutral-resources","commit":"<40 lowercase hex digits>"},
 "packs":[{"package_id":"neutral.test.task","server":"test","entry_task_id":"task",
           "path":"packs/neutral.test.task","file_count":4,"byte_count":1234}],
 "maintenance":[{"package_id":"neutral.test.task","server":"test","uses":["startup"]}],
 "tables":["unit_scores"]}
```

`game` and `server` are 1-128 bytes of `[a-z0-9._-]` usable as one path segment;
`package_id` and `entry_task_id` are trimmed text of 1-128 bytes, and `package_id` is one safe
path segment (no `/`, `\`, `:` or other characters a file name cannot hold, never `.` or `..`)
and never `tables` in any ASCII case (`invalid_bundle_pack_path`; Workflow #357 M-357a §2.1).
At least one pack is listed, package ids are unique (`duplicate_bundle_pack`), `path` is
exactly `packs/` plus `package_id` and `file_count` is positive. No member carries a digest.
`source` is optional information (`<owner>/<name>` and a 40 or 64 digit lowercase hex commit)
and never part of a pack's identity; the index carries no version or tag. It names no default
package: the applications table beside it does. `maintenance` is optional ("Maintenance
declarations" below). `tables` is optional (M-357a TB12): at most 64 unique table ids of
`[a-z][a-z0-9_]{0,63}`, the tables the standard package ships in the game root's `tables/`
directory; a reader checks it (`invalid_bundle_index`) and otherwise ignores it, and only an
updater uses it: it replaces exactly the listed tables, leaves the root's other tables alone,
and replaces the tables before the package directories. `package bundle` writes no `tables`
member; the resource repositories' bundle script adds it (PKG-S7), and so does `standard-pack
build` (Workflow #464 P2, "The built standard pack" below). Bundle index versions 1, 2
and 3 (`actingcommand.bundle.v1`, `.v2`, `.v3`) are other shapes no reader of this build
accepts: a root whose `bundle.json` holds one is `standard_pack_root_invalid` with
`standard_pack_problem` `malformed` (no old version is read).

### The built standard pack

Workflow #464 P2 (since 0.12.61; [resource-verify.md](resource-verify.md), "`standard-pack
build`"; register [v012-register.md](v012-register.md) §1.376). `actinglab standard-pack build
--repo <checkout> --source-repository <owner>/<name> --out <directory> [--commit <40-hex>]` builds
one game's whole standard pack from one commit of its working root (a resource repository checkout
in the source layout: the root files at its top, `packs/<package_id>/`, `tables/`, `notices/`), on
the steps of `resource verify`, and writes it into a new or empty directory, never into the
repository:

```text
<out>/<game>-resources-<sha7>.zip   the bundle as place takes it: applications.json, bundle.json
                                    (with tables when the repository has some), interfaces.json,
                                    the root files and directories the repository holds
                                    (pages.json, interrupts.json, navigation.json, schedule.json,
                                    display-layout.json, goals.json, goal-tables.json,
                                    pack-catalog.json, loading.json with loading/, notices/,
                                    tables/),
                                    packs/<package_id>/
<out>/SHA256SUMS                    <hex>  <zip name>
<out>/build.json                    actingcommand.standard-pack-build.v1
<out>/work/                         the steps' work, kept
```

**What it is.** The zip is what `place <zip> --sums <SHA256SUMS>` places ([install-cli.md](install-cli.md)):
its `interfaces.json` declares `package [r, r]`, `r` computed from the content (resource-verify.md,
"The `package` revision": every member, file and value a `package` row of
[component-interfaces.md](component-interfaces.md) or the register puts into a revision, where it
stands and under its condition), never written by hand. Fix round 1: the zip carried the
repository's `ui.json`; Workflow #477 PC-1 (0.12.68): it carries the repository's
`pack-catalog.json` instead ([pack-catalog.md](pack-catalog.md)), byte for byte, checked by its
reader against the zip's `bundle.json` and the repository's `schedule.json` (an error of its
business part fails the build; a display defect is a warning), so placing the zip keeps the
console's labels; a leftover `ui.json` is not carried and is the warning
`standard_pack_ui_retired`; the three files are written under
`.part` names and renamed when all three are complete, `build.json` last; `--out` is made only once
the checkout precondition passed.

**How it is identified.** By its source commit: `bundle.json` carries `source {repository,
commit}` and no version or tag (above), and `build.json` names the source repository, the commit
and its tree, the Tools head and the executable's SHA-256 that built it, and, read back from the
zip, the game, the `package` range, the root files and directories, every pack with its file count
and size, and the zip's name, SHA-256 and size. The build refuses a tree with any change, so every
build has a commit; no digest names a pack. `build.json` has no readiness member: the build's
answer carries the readiness of the installed root it laid out and the placement's plan line, and
the file does not (#463 S3-7, since 0.12.63; [resource-verify.md](resource-verify.md),
"`standard-pack build`").

### Maintenance declarations

`package bundle --maintenance <file>` writes the bundle's `maintenance` declarations. The file
is a JSON array of the shared `BundleMaintenance` entries, for example:

```json
[{"package_id":"neutral.test.start","server":"test","uses":["startup"]},
 {"package_id":"neutral.test.home","server":"test","uses":["return_home"]}]
```

The bundle index then carries the required declarations as `maintenance`; an explicitly empty
array is written as `[]` and still requests the full qualification below. Without the flag the
index has no `maintenance` member and each pack is admitted structurally only. The input is
bounded by the existing package input byte limit (32 MiB). The output contains the declaration
only in `bundle.json`; the source declaration file is not copied.

Resource repositories name the source input `maintenance.json` at their root. The existing
`resource validate` declaration reader decodes this shared array and calls
`validate_bundle_maintenance_declarations` for its source-only structural rules, under
the declaration reader's own bounds: 16 MiB per document and 64 MiB in total over the distinct
files a run reads, each file counted once (Workflow #428 RD-BUDGET-1). It does not load
pack material. The bundle index validator reuses those same rules and adds index closure;
generation then checks actual material and full chains through the kernel.

Each entry has exactly `package_id`, `server` and `uses`. Uses are a nonempty set of at
most the four values `startup`, `return_home`, `recognition` (Workflow #384
D2-S2: the standard package's recognition maintenance package,
[resource-readings.md](resource-readings.md), "Recognition maintenance packages") and, since
`package` 59, `standby` (Workflow #526 standby: a package an idle instance of the server may be left
on the last screen of, [runtime-config.md](runtime-config.md), "The standby package"; it only walks,
and `package bundle` refuses one whose own declarations say otherwise; it is a package of its own,
never one a business rule runs, since the use makes it maintenance-role for the composer too).
**Do not write `standby` in a standard pack before every Runtime that reads it is 0.12.192 or later**:
an earlier one refuses the whole `bundle.json` over the word (`malformed`), and every package of that
game with it. The use
`prerequisite` is retired (Workflow #373 NAV-3a, M-373 §3.8): every pack of a bundle is a
prerequisite package of its game's registry ("Standard package root" below), so no
declaration names one. An entry that still names it is an unknown use and is refused, with no
compatibility reading: `package bundle --maintenance` and `resource validate` refuse the
declaration file, and a game root whose `bundle.json` holds it is `standard_pack_root_invalid`
with `standard_pack_problem` `malformed`. A reference
must name a pack in this index with the same server; the package/server pair is unique. Each
server has at most one startup, one return-home and one recognition entry, and any number of standby
entries. Unknown versions, fields or uses,
duplicate uses or roles and missing references fail explicitly. There are at most as
many entries as packs. `BundleIndex::validate()` checks them with the rest of the index.

`PreparedContainedTask::describe_path(instance_label, locator, deadline)` in
execution-kernel admits actual material by its path through Containment's metadata-only
capability (Workflow #336 PKG-S5: by its path alone), performs the same task preparation as
Runtime and returns a read-only `TaskPackageDescriptor`. It returns no runnable task and
performs no provider inference. The descriptor exposes the actual package/task identity,
mode, game, server, resolution, declared prerequisite, resolved linear entry page,
maximum step count, use qualification and (Workflow #384 D2-S2) the keys of its reading marks.
Insufficient material fails preparation;
callers must treat its identity/qualification as unknown, never infer it from paths,
application names or index labels. This does not prove execution or recognition results.

`validate_bundle_maintenance(&index, &descriptors)` checks that the admitted material set
matches every indexed identity `(package_id, server, entry_task_id)` and the index's game
(the index carries no digest, Workflow #336 PKG-S5). It then checks each use, and every
complete prerequisite chain against the registry the bundle becomes (Workflow #373 NAV-3a):
every pack of the bundle binds a prerequisite package, a declared prerequisite the bundle
does not hold is `contained_task_prerequisite_unbound`, and `return_home` binds each server's
fallback. Startup
uses ordinary task admission and rejects resource readings (and, STORE-FG-1, a `store_update`
package) through
`PreparedContainedTask::startup_incompatibility`, the same predicate used by Host before
its startup lease. Prerequisites retain the existing exclusions for
recognize-only, stability termination, post-admission OCR/fields, resource readings and
designated operations, and (STORE-FG-1) refuse a `store_update` package. Return-home packages additionally declare no prerequisite of
their own. A recognition package is no `recognize_only` package, declares no stability
termination and no designated operation and carries at least one reading mark (Workflow #384
D2-S2); it takes no part in the chains. A package whose step plan holds an external step
(Workflow #501 S3 fix rounds 1 and 2, [linear-steps.md](linear-steps.md), "External steps")
qualifies for none of the three uses, `reason=external_step`. The shared `PrerequisiteChain` predicate owns game/server/resolution
compatibility, cycle detection, three declared layers and the 1,000-step aggregate bound.
A return-home fallback is outside the three declared layers. A layer with a page entry
and no declared prerequisite selects that fallback: a linear package with a resolved
first-step page, and (Workflow #373 NAV-3a) a page-graph layer below the chain's own package
whose entry is checked; an application entry does not, and a page-graph package as the
chain's own package keeps its home entry instead. Host retains loading, deadlines, failure
facts and execution, consuming this same predicate incrementally.

Consumers validate structure and actual material before deriving bindings: `startup`
supplies the instance's existing `startup_package`; `recognition` supplies the instance's
`recognition_package` (a location only, Workflow #384 D2-S2). Since 0.12.205 (Workflow #453 P3) the
Lab's `instance add` without `--like` writes both of the instance's server into the new entry, so a
server whose declarations name neither gives its first instance neither, and the answer says so
([install-cli.md](install-cli.md), "The packages its server declares"). Workflow #373 NAV-3a (M-373
§4.3): the Runtime itself reads an installed bundle as its game's registry ("Standard package
root" below), so every listed package can be a prerequisite package and `return_home` names
the game/server return-home package there; neither is copied into the configuration any more
(the keys `prerequisite_packages` and `return_home_packages` are retired), and the use
`prerequisite` is gone. Configuration conflict handling and application belong to the installer. No declaration triggers a
task directly or adds a Runtime execution mode, ledger field or persistent authority.

Publication callers requesting maintenance must require the machine-readable result's
`index.schema_version` **and the written `bundle.json` schema_version** to equal
`actingcommand.bundle.v4` with a `maintenance` member, and read back its validated maintenance
declarations. A zero exit status from a tool that ignored an unknown flag is insufficient.
Consumers that do not understand v4 must reject it before deriving bindings.

### Formatting and editing a content directory

Workflow #390 TOOL-1 (forced compromise P-03). Two `actinglab` tools work on a content
directory named by its path (`--package <directory>`, relative to the working directory when it
is not absolute; a file such as a `.zip` or `.json` container is a usage error,
`validation_failed`). Each reads the directory once with the loader's own snapshot (the rules of
"Content-directory admission": no links, no LFS pointers, the same limits; a refusal is
`package_invalid`). Neither computes, compares nor reports a digest, and a changed package needs
no other step: the next admission reads it as it is (option 丙).

The canonical serialization of a JSON file of a package: UTF-8 without a byte-order mark;
two-space indentation, one object member or array element per line, `": "` after a member name,
an empty object or array as `{}` or `[]`; members in their document order; only what JSON
requires escaped (text stays UTF-8, a line break inside a string stays `\n`); every line ends
with LF, the last one included, so a CRLF file is rewritten with LF (the coordinator's wave-15
ruling: line endings are no part of a package's identity under option 丙, and the Lab and
resource tooling write LF). An integer keeps its digits; any other number is written in the
shortest form that reads back the same value (`0.90` becomes `0.9`). A file is a JSON file by
its extension `.json` (ASCII case insensitive); a JSON file that does not parse (a byte-order mark is accepted on input) is
`package_invalid`, and nothing is written.

`actinglab package fmt --package <directory> [--check]` rewrites every JSON file of the
directory that is not in the canonical serialization and leaves every other file byte for byte:

```json
{"mode":"package_fmt","package":"<directory>","json_files":12,"reformatted":["resources/operations/task/task.json"]}
```

With `--check` it writes nothing. When every JSON file is canonical it answers
`{"mode":"package_fmt_check","package":…,"json_files":…,"unformatted":[]}`; otherwise it fails
with `package_fmt_check_failed` (exit 2), whose details carry `package`, `json_files` and
`unformatted`, the paths in the directory's `/`-separated form, so a CI job can require it.

`actinglab package edit --package <directory> --patch <file>` applies a list of edits, each an
RFC 6902 `add` or `replace` operation on one JSON file of the package:

```json
[{"file":"resources/operations/task/task.json","op":"replace","path":"/defaults/template_threshold","value":0.92},
 {"file":"resources/operations/task/task.json","op":"add","path":"/operations/-","value":{"id":"…"}}]
```

`file` is a path in the directory (`\` is read as `/`), `path` an RFC 6901 JSON pointer (`""` is
the whole document, `~1` is `/`, `~0` is `~`) and `value` any JSON value; no other member is
accepted, and the file is at most 32 MiB. `--file <path> --add <pointer> --value <JSON>` (or
`--replace <pointer>`) gives one edit instead of `--patch`. As RFC 6902 says, `add` sets an
object member (an existing member is replaced in its place, a new one goes last) or inserts
into an array at an index up to its length (`-` appends), and its parent must exist; `replace`
needs the member or element to exist. The edits apply in order, in memory, each seeing the ones
before it. A list that cannot be read, an unknown operation or member, a file the package does
not hold or that is not a JSON file, or a path that is not a JSON pointer is
`package_edit_patch_invalid`; a pointer that names no place its operation can take is
`package_edit_pointer_unresolved`. Both name the edit by its index (`edit`, with `file` and
`path`).

Then the edited content table, each edited file in the canonical serialization, is admitted
structurally, as actingd admits a content directory (the shared entry rules, source
compilation, declaration validation and task preparation; `PreparedContainedTask::load_content_entries`).
A refusal is `package_edit_admission_refused` (details: `package`, the admission's `code`,
`detail` and `declaration` with its file, JSON pointer and reason, `written: false`) and nothing
is written. So control.json and a task that must agree are edited in one list, and a list that
leaves them apart is refused. Only after admission are the files the edits changed written:

```json
{"mode":"package_edit","package":"<directory>","package_id":"neutral.test.task","task_id":"task","edits":2,"files":["resources/operations/task/task.json"],"admission":"passed","written":true}
```

With the global `--dry-run` the edits are applied and admitted the same way and nothing is
written (`written: false`, `status: "validated"`, `dry_run: true`, `persisted: false`).

Both tools write a file to `<name>.<process id>.part` beside it and rename it over the old one,
so a reader sees the old file or the new one. A failed write stops at that file:
`package_fmt_write_failed` or `package_edit_write_failed`, with `package`, `file`, the files
already `written` and `part_left`, the `.part` file left behind (`null` when none); nothing is
removed.

## Consumers

Workflow #336 PKG-S4 (option 丙): the Lab's `run start <instance> <path>` and the optional
`--recovery-package <path>` name the packages by their paths; `--expected-sha256`,
`--package-ref` and their `--recovery-*` forms are refused as unknown flags. Package-consuming
Lab commands (debug/run, observe, do, preflight, dry run and resource restore) take
`--package <path>` (a directory, or a `.zip` or `.json` file, read as the path chooses) or
`--zip <path>` (a published `.zip`) and refuse the retired digest flags by name. MCP
`ac_run_pack` takes `package` and `recovery_package`, and `ac_pack_check` takes `package`.
A recovery package is used only where the run's entry or the ladder can use it; otherwise the
direct run is refused (`contained_task_recovery_binding_unused`, `linear-steps.md`).
Workflow #411 A5 (M-PKG §3.2, S5-T4): `actinglab package check --package <path>` (a directory,
a `.zip` or a `.json` file; no other flag, no positional argument) is the Runtime's own
structural admission, `PreparedContainedTask::describe_path`, the one check-config and the
daemon apply to a pack, so it admits exactly what the Runtime admits and a declared OCR model
need not be installed locally. It answers `{status: "admitted", package_id, server,
entry_task_id}` (exit 0), the three as the package's control declares them, and refuses with
`package_invalid` (exit 2) whose `details.code` is the admission's own code
(`content_directory_*`, `content_container_*`, `resource_declaration_invalid` with
`details.declaration`, `contained_task_*`); a usage error is `validation_failed` (exit 2). It
only reads. `ac_pack_check {package}` runs it and answers its data verbatim; `package
preflight` and `ac_binding_draft`, which runs preflight, are unchanged. Workflow #411 A39: the
refusal of `package check`, and a `package preflight` refused at task preparation, also carry
`details.outcome`, the admission's outcome with the values it names (a
`contained_task_program_invalid` that names its rule: `program_problem`, the task declaration's
`path` inside the package and `json_pointer`). MARK-LOUD ML8 (since 0.12.161): so do the checks of
the task declaration against its schema and its control declaration: `timeout_mismatch` at
`/timeout_ms` and `max_steps_mismatch` at `/max_steps` (declared before task schema 0.7, or not
the control's own), `task_id_mismatch`, `game_mismatch`, `server_out_of_scope`,
`coordinate_space_mismatch`, `error_page_blank`, `post_admission_ocr_invalid`,
`entry_page_set_unsupported` and `schema_version_unknown`, each at its member; what is refused is
as before. Workflow #411 B34: the answer also lists
`warnings`, the outcome of each `package_check_click_box_single_point` warning, in declaration
order (empty when there is none): an operation's click whose declared box is one point, a
`point` click or a long press without a box (each a box of 1×1 at its point) or a `rect`,
`specific_rect` or long-press box of 1×1, with `pack_operation_id` and the box (`box_x`,
`box_y`, `box_width`, `box_height`). A click located on the frame (`target`, `target_center`,
`offset`) and a drag are not judged. The package still passes (exit 0). Workflow #482 SC (since
0.12.111): after them, one `package_check_scan_step_beyond_overlap` warning per operation whose
scan (a select step's or a list reading's) declares a largest step beyond the window of its step,
with `pack_operation_id` and `gap_px`, by how many pixels ([selection-graph.md](selection-graph.md),
"The window of a step"); lower the step by that much, or shorten the drag. A page flip by page-order
evidence is not measured, but its seek's drag within the sought page (`within_page`, `package`
42) is. The package still passes. Workflow #407 LOAD-2
(since 0.12.37): a package that carries a loading copy also answers `loading: {pages, max_ms}`,
the loading set its loader compiled (each page id without the game, in the copy's order, and the
allowance of one confirmation; [resource-declarations.md](resource-declarations.md), "Loading
pages"); a package without one answers as before, without the member.
A procedure binding's `scheduled_execution.package_path` may equally name a directory or a
container file. Evidence replay continues to
use its independent evidence ZIP hash (`lab replay-evidence --expected-sha256`).

Runtime requests carry the package path only. Workflow #336 PKG-S2 (option 丙): prepared
observations, effective configuration, task/recovery facts and Lab results name the package
by its `package_id` (`package_label`), and `EvidencePackage` by its file name; none of them
carries a package digest, and a stored record that still carries one is not read. `scheduled_execution`
uses its existing `package_path` locator; since Workflow #336 PKG-S3 the binding names no
package content (the binding fingerprint hashes the tuple v3,
`actingcommand.procedure-binding.v3`, procedure alias, operation ID, ordered yield points),
the run's identity check compares the request's path with the binding's `package_path`, and
since PKG-S4 the binding has no `package_digest` key at all. A prerequisite or return-home
package is the package its `package_id` names (Workflow #373 NAV-3a: a registry entry): one
whose control declares another `package_id` is refused with
`contained_task_prerequisite_mismatch` (M-PKG D7), as a chain layer, as the return-home
package of a page-graph entry and on the recovery ladder's first rung.
The calendar driver transports the typed request/context through the existing calls.

Forensics and resource restore require the separately supplied original package for
reconstruction, named by its path and paired with the records by its `package_id`. Evidence ZIP export/replay
keeps its own byte SHA-256 and does not archive source material or guarantee its future
availability. Current ZIP production and resource deployment remain available.

## Standard package root

Workflow #373 NAV-6 (model M-373 v1.1 §3, §4.3, §7). An installed standard package keeps its
data files beside its package directories, one directory per game below the configured
`standard_packs.root` (`contracts/actingd-check-config.md`, "Standard packs"):

```text
<standard_packs.root>/<game>/
  bundle.json        the bundle index (above); its packs are the game root's registry
  pages.json         actingcommand.pages.v1: the game's page ids and its feature packages
  interrupts.json    actingcommand.interrupts.v1: the shared interrupt pages
  navigation.json    actingcommand.navigation.v1: the edges and the recovery chain (NAV-5)
  tables/            actingcommand.table.v1: the shared tables, <table_id>.json (#357 DB-1)
  schedule.json      actingcommand.schedule.v1: the game's schedule rules (ROUT-L RL-1a)
  display-layout.json  actingcommand.display-layout.v1: the game's display declaration (#392 DA-4)
  pack-catalog.json  actingcommand.pack-catalog.v1, optional: one declaration per package (#477 PC-1)
  goals.json         actingcommand.goals.v3, optional: the goal entries the game offers (#455 G-R1; v2 #463 V1; v3 #455 RR1)
  goal-tables.json   actingcommand.goal-tables.v1, optional: the game's rules for raising, which records entries name (#455 RR1)
  realtime.json      actingcommand.realtime.v1, optional: the game's realtime battles and how each is paused (Realtime S1)
  display-calibration.json  actingcommand.display-calibration.v1, optional: what a wide display's first-run calibration measures against (#522 C2a)
  loading.json       actingcommand.loading.v1, optional: the game's loading pages, for audit (#407 LOAD-1)
  loading/           the templates loading.json declares (#407 LOAD-1)
  notices/           the package author's notice texts; no reader of the Runtime opens them (#444)
  <directory>/       one package directory per bundle pack
```

- **Naming.** A root file is `<kind>.json` with `schema_version` `actingcommand.<kind>.v<N>`
  and a `game` equal to its directory's name (and to `bundle.json`'s). Readers look only at the
  directories `bundle.json` lists.
- **Registry.** Package id → package directory: the game root plus the pack's `path` without
  its `packs/` prefix, that is the game root plus the `package_id` (bundle v4, Workflow #336
  PKG-S5); and (Workflow #373 NAV-3a) server → return-home package, the `maintenance[]` entry
  whose `uses` holds `return_home`. The registry is held in memory only. `tables/` is a
  reserved directory of the game root (Workflow #357 M-357a §2.1), so no pack is named
  `tables`. The registry is where the Runtime finds every prerequisite package (in the registry
  of the dependent package's game) and the return-home package of a game and server
  (`linear-steps.md`, "Prerequisite packages", "Return-home fallback"); no configuration key
  names either.
- **`pages.json`.** `{schema_version, game, features, pages}`: `features` names 1–8 packages of
  the registry, at most one per server (the feature package: a `recognize_only` package whose
  pages are exactly the listed ones); `pages` lists 1–256 pages `{id, kind}`, each `id` 1–64
  bytes of `[a-z][a-z0-9_]*` and listed once, `kind` `page` or `overlay`. A package's page is
  the listed page whose id equals the package's page id without the game prefix. Unknown
  members are refused.
- **`interrupts.json`.** `{schema_version, game, interrupts, unknown_screen?}`: at most 32 entries
  `{page, handlers, then, max_per_run, limit_cause?, result?}`; `page` is a page of `pages.json`, named
  once; `handlers` names 1–8 packages of the registry, at most one per server (Workflow #463 INT-1:
  0–8, none only where `then` is `"end_run"`, "An entry without handlers" below); `then` is
  `"resume"`, `"end_run"` or `{"run": [packages]}` (1–8 packages, at most one per server);
  `max_per_run` is 1–8. The file requires `pages.json`.
  - **`limit_cause`** (Workflow #411 B43, since 0.12.28; optional): what a run that meets the
    page once more than its `max_per_run` says. `"pack_logic"`, the default when the member is
    absent, ends the run with `contained_task_interrupt_limit_reached`: the standard pack no
    longer matches the game, and a scheduled task pair that fails so again is paused
    ([policy-suspension.md](policy-suspension.md), "Which failures accumulate").
    `"environment"` declares that the page keeps coming back because of the environment the
    game runs in (its network or its servers, for example a retry dialog during a
    maintenance), not because of the pack: the run ends with
    `contained_task_interrupt_environment_limit_reached` (error, ladder class
    `budget_or_permission`: the handling attempts the data allows the page are spent, as
    `contained_task_navigation_limit_reached`'s), which is rerun only and never accumulates
    toward a pause. The recovery ladder follows its configuration: no default trigger matches
    the class, so by default the code starts no ladder (an outage of the game's network or
    servers is not cured by restarting the application or the emulator); an operator who wants
    a ladder for it adds a trigger item that names the code. The member covers the
    page's own limit only: a run's 17th handling of all pages together still ends with
    `contained_task_interrupt_limit_reached`. Which pages are environment problems is the
    resource repository's data; the Runtime names no page. Any other value or type is
    `malformed`, as an unknown member is. The member joins `package` revision 6, which BT-PK6
    declares at the end of the B train; until then the Runtime admits it by code. A Runtime
    before 0.12.28 refuses a file that names it (the entry denies unknown members), so the
    whole game root is `standard_pack_root_invalid` there: a resource repository adds the
    member only for a Runtime that reads it. An entry without it reads and serializes as
    before.
  - **`result`** (UPD-1, since 0.12.30; optional; Alice's rulings 95 and 96 of 2026-10-29):
    what a run that this page ends says, a word of a closed vocabulary. Its first value (the
    second, `"environment_reset"`, is Workflow #463 INT-1's, below),
    `"application_update_required"`, declares the page the game's "client out of date" dialog:
    after its handler (which may tap the game's own button that opens the store's page of the
    game) the run ends with `contained_task_application_update_required` (warning, ladder class
    `planned_stop` since 0.12.62, Workflow #469 D4a; `page_id`) instead of
    `contained_task_interrupt_escalated`, and before its terminal the
    Runtime records the instance fact `health.application.update_required` true
    ([instance-fact-store.md](instance-fact-store.md), "Application update facts"), which holds
    every other task of the instance until a store update package's run, or (#503 UPD-START) a
    run of the instance's own startup package, succeeds there
    ([scheduling-blackout.md](scheduling-blackout.md), position 4a). The member is allowed only
    with `then: "end_run"`; on another `then` it is `interrupt_result_invalid` at
    `/interrupts/<i>/result`; another value or type is `malformed`. The shared parser refuses it
    so for the Runtime, `package bundle` and `standard-pack check` alike. An ordinary task
    package must not declare the page itself (the shared interrupt would not act for its runs,
    and B35 reports it); a store update package declares it as its entry page by its part. The
    `interrupt_handled` record is unchanged (`then` `end_run`). **A handler that fails** (UPD-1
    fix round 1, the coordinator's decision of 2026-10-29): the page seen is what matters, and
    the store update package starts from the dialog page itself, so when the handler fails short
    of fatal (its step not confirmed, the store's page not reached, a chooser in the way) its
    layer is still recorded failed with its own code (`EntryRecoveryFailed`, `role:
    interrupt_handler`), no `interrupt_handled` follows, and the run still ends with
    `contained_task_application_update_required` (`page_id`), the handler's failure its `related`
    link, the fact recorded true first. A fatal failure of the handler poisons the run as before,
    and a stop of the run while the handler runs (a cancellation, an operator pause, the deadline)
    ends it as that stop. The member joins `package`
    revision 6 (BT-PK6 names it beside `limit_cause`), admitted by code until then; a Runtime
    before 0.12.30 refuses a file that names it, so the whole game root is
    `standard_pack_root_invalid` there. An entry without it reads and serializes as before.
  - **An entry without handlers** (Workflow #463 INT-1, since 0.12.73; register §1.473, the
    coordinator's rulings on board #463): an entry whose `then` is `"end_run"` may name no handler
    (`handlers: []`); with `"resume"` or `{"run": [...]}` an empty `handlers` stays
    `packages_count` at `/interrupts/<i>/handlers` (a page that is not acted on and then resumed
    would be met again at once). Such an entry has no handler to pick a server by, so it acts for
    the runs of every server of the game (that has a feature package) whose package does not
    declare the page itself. Its page is recognised where the shared interrupt pages are looked at
    ("Shared interrupt pages" below, and a `linear_steps` step's closing decision,
    [linear-steps.md](linear-steps.md), "A screen the package never recorded"); nothing is pressed,
    no handler layer runs, nothing is counted, and the run ends at that first meeting, before any
    limit is looked at, with the code its `result` gives: `"environment_reset"`
    `contained_task_environment_reset` (below); `"application_update_required"`
    `contained_task_application_update_required`, the instance's fact recorded true first (above);
    no `result` `contained_task_interrupt_escalated`, as an entry with handlers ends today: the
    data says the page means the standard pack no longer fits the game, the program does the same
    next (the failure accumulates and the default ladder starts as before), so it is that code, not
    a cause of its own. At a `linear_steps` step's closing decision, which only recognises the
    pages, the Runtime answers the kernel's recognition (`ContainedTaskRuntime::shared_interrupt_shown`)
    on a frame whose one page is such an entry's with that same end of the run
    (`SharedInterruptShown::Ended`), and the kernel's `linear_closing_decision` carries it out as it
    is: never the verdict `interrupt_shown`, never `check_failed` (an error of the recognition still
    is), and a page whose entry names a handler, or two pages at once, stay `interrupt_shown` there.
    With `"application_update_required"` the fact is recorded only where the run then ends by it,
    in the same order everywhere: the fact, then the end. `max_per_run` keeps its range 1–8 and is
    never reached: the first meeting ends the run. `limit_cause` cannot apply (no meeting is one more than `max_per_run`) and is
    refused beside an empty `handlers`, `interrupt_limit_cause_invalid` at
    `/interrupts/<i>/limit_cause`, as `result` beside another `then` is refused. The shared parser
    refuses so for the Runtime, `package bundle` and `standard-pack check` alike, and
    `package_bundle_interrupt_page_shadowed` is unchanged: a package that declares the page itself
    (a start-up or return-home package that declares the screen it starts from) keeps it as its
    own and is warned, and the entry does not end its runs. **What the ledger holds of such a run**,
    record by record: the run's own records up to the frame that showed the page (its recognition
    and capture records), no `entry_recovery_package_admitted`, `entry_recovery_completed` or
    `entry_recovery_failed` of `role: interrupt_handler` and no `interrupt_handled` record (its
    `handler_package_label` is a required member, and no handler ran), then the run's failed
    terminal (`task.failed`) whose outcome is the code with `page_id`, and for a scheduled run its
    `policy.execution_recorded` failure. A run that a handler's `end_run` ended holds, between that
    frame and the terminal, the handler's `entry_recovery_package_admitted`, its own step records,
    its `entry_recovery_completed` (each of `role: interrupt_handler`) and one `interrupt_handled`
    (`then` `end_run`). No record type or member is added; the ledger revision does not move. A
    file that holds such an entry joins `package` revision 19 ([component-interfaces.md](component-interfaces.md)):
    a Runtime before 0.12.73 refuses an empty `handlers` (`packages_count`) and the word
    `"environment_reset"` (`malformed`), so the whole game root is `standard_pack_root_invalid`
    there; a resource repository adds such an entry only for a Runtime that reads it. A file
    without one reads and serializes as before.
  - **`"environment_reset"`** (Workflow #463 INT-1, since 0.12.73): the word of `result` that says
    the environment took the game out of the task (a session that ended, an account signed in
    elsewhere, a day that rolled over): the game is back at a screen from which the next run's
    entry gate, the return-home package or the start-up package goes on. Only with `then:
    "end_run"` (else `interrupt_result_invalid`), with handlers or without: the run ends with
    `contained_task_environment_reset` (error, `page_id`), after its handler and its
    `interrupt_handled` where there is one (a handler that fails ends the run with its own code, as
    for every entry but UPD-1's). The code stands outside the `contained_task_interrupt_` prefix
    whose failures accumulate, so a scheduled run that ends with it is rerun only
    ([policy-suspension.md](policy-suspension.md), "Which failures accumulate"): it never pauses or
    suspends its task pair, which the next evaluation reruns at once (R22). Its ladder class is
    `budget_or_permission`, which no default trigger item reads (`pack_logic` reads
    `pack_logic_mismatch`, `stability_burst` `stability_warning` and `environment_fault`), so no
    default trigger opens a recovery ladder. A file that names the word joins `package` revision
    19, as above.
  - **`"person_required"`** (#479 PERSON, since 0.12.116): the word of `result` that says only a
    person can deal with the page (a sign-in box, a confirmation the system lays over the game).
    Only with `then: "end_run"` (else `interrupt_result_invalid`), with handlers or without: the
    handler runs first where there is one (a handler that fails short of fatal still ends the run
    so, its failure linked, as UPD-1's), and the run ends with `contained_task_person_required`
    (warning, ladder class `planned_stop`, `page_id`), the instance fact
    `health.application.person_required` naming the page recorded first
    ([instance-fact-store.md](instance-fact-store.md), "Person required facts"). The instance then
    waits for a person: every task of it, and of the other members of its device, waits
    ([scheduling-blackout.md](scheduling-blackout.md), "Order of the deferrals"), and only a
    person's resume of the instance that says the page is dealt with (`person_dealt_with`) ends the
    wait. The data gives the page no tap: whether to press
    anything is the handler's. A scheduled run that ends so ends by a condition
    ([policy-suspension.md](policy-suspension.md), "Which runs"). A file that names the word joins
    `package` revision 41: a Runtime before 0.12.116 refuses the word (`malformed`), so the whole
    game root is `standard_pack_root_invalid` there.
  - **`"maintenance"`** (MAINT-HOLD, since 0.12.153): the word of `result` that says the game is
    closed for maintenance. Only with `then: "end_run"` (else `interrupt_result_invalid`), with
    handlers or without; a handler that fails short of fatal still ends the run so, as UPD-1's.
    The run ends with `contained_task_maintenance` (warning, ladder class `planned_stop`,
    `page_id`); first the instance fact `health.application.maintenance` is recorded one higher
    ([instance-fact-store.md](instance-fact-store.md), "Maintenance facts") and, on an instance
    that declares a startup package, the application is stopped, so the next run starts the game
    cold. Every task of the instance then waits for a time that grows with the count
    ([scheduling-blackout.md](scheduling-blackout.md), "Order of the deferrals"); the run
    dispatched after it is the next try. An instance that declares no startup package keeps its
    application, since nothing would start it again by itself: the run dispatched after the wait
    sees what was left on screen, the notice included, and meets the page again; such an instance
    comes back only through a handler of this entry that closes the notice, or a startup package
    configured for it. Otherwise write no handler that presses the notice away: a notice left on
    screen, or pressed away, is not shown again by the game, and the Runtime presses nothing either.
    Leave the page out of every startup, return-home
    and ladder package, which would otherwise shadow it and "succeed" on it. A file that names the
    word joins `package` revision 44: a Runtime before 0.12.153 refuses the word (`malformed`).
  - **`unknown_screen`** (since 0.12.185; optional, a member of the file beside `interrupts`; the
    owner's direction of 12-25, the coordinator's rulings of 12-25 on the unknown screen): what a
    run on its way to the home page may do by itself on a screen no page is recognised on: it reads
    the screen whole, presses the one button whose text is a close word, tries the declared icons it
    finds, the declared places and the back key where the screen shows none of the words, ends
    without a press where two or more of the words show, and leaves the screen where one choice word
    alone does
    ([contained-page-observation.md](contained-page-observation.md), "A screen no page is
    recognised on"). A run acts by the member since 0.12.186, by `icon_targets` and `back_key` since
    0.12.188; 0.12.185 reads it and no run uses it.
    Every member is required (the two lists that may be empty are written empty), and nothing has a
    default:

    | Member | Bound | What it is |
    |---|---|---|
    | `text_target` | 1–128 bytes | the OCR target of every feature package of `pages.json` that reads the whole screen: its region `full_frame`; `locate` with `blocks: "detect"` and a `line_merge` of `"none"` or a `gap_factor` of at most 2 (checked since 0.12.186), since a larger one reads two buttons side by side as one box, whose text is neither's word; its `timeout_ms` at most 10000 (checked since 0.12.186), since the read holds its recognition model from its first box to its last and every other instance's read by that model waits behind it (the time the request's own first load of the model takes is not counted in it) |
    | `close_words` | 1–32 words of 1–32 characters | the texts of a button that closes the screen or goes back; none of either list is two or more of the words of both in a row, once normalized (checked since 0.12.187): a text that equals it is taken for as many buttons read as one box, and no button of it is ever pressed |
    | `choice_words` | 0–64 words of 1–32 characters | the texts of a button that answers a question: a screen that shows one is left alone, and beside any other of the words it ends the run; one alone does not end it (since 0.12.188), since a download may show its cancel button |
    | `icon_targets` | 0–8 ids of 1–128 bytes | template targets of every feature package: icons that close the screen or go back, each pressed where it is found on a screen without any of the words, before the `positions` |
    | `positions` | 1–8 of `{id, x, y, width, height, display_anchor?}` | the places to press, in this order, each a box in base pixels within the base (1280x720, and the base of every feature package); `id` written as a page id, each once; `display_anchor` the anchor the box moves with on a display of another shape |
    | `back_key` | `true` or `false` | whether the device's back key may be pressed, after everything else; an instance whose input sends none (`minitouch`, an iOS handset) passes it over |
    | `settle_ms` | 3000–60000 | how long the screen stays unchanged before anything is done, and a screen a press brought before one of the `positions` or the back key is pressed on it; how long screens that do not stand still are seen before their words alone are gone by, and between two such tries, up to eight times as long while they show none of the words; and how long a screen that goes blank after a press is waited for |
    | `after_press_ms` | 500–10000 | the wait after a press before the screen is looked at again |
    | `max_presses` | 1–16 | the most presses of one run, those that changed nothing counted |
    | `max_ms` | 10000–300000 | the most time one run spends so, reading the screen included; at least `settle_ms`, the `timeout_ms` of `text_target`, `after_press_ms` and 23000 together (checked since 0.12.186), or a run on an iOS handset could not press once (another device keeps 3000 in place of the 23000; a game root does not know its device). Screens that do not stand still are read only while twice the `timeout_ms` of `text_target` and 1000 more than that are left |

    A text is compared with a word whole, both normalized as OCR names are (full width folded,
    lower case, white space removed), so two words equal once normalized are one word: written
    twice in a list, or in both, they are refused. The file's one reader (the Runtime's, `package
    bundle`'s, `standard-pack check`'s, `resource validate`'s and the installer's `place`) refuses
    what the member shows by itself: `unknown_screen_out_of_limits`,
    `unknown_screen_word_duplicate`, `unknown_screen_word_conflict` (at the choice word),
    `unknown_screen_position_duplicate` and `unknown_screen_position_outside`, each at its pointer
    below `/unknown_screen`; a member missing, unknown or of another type is `malformed`. `package
    bundle` and `standard-pack check` (so also `resource verify`, `standard-pack build` and the
    check after a placement) then hold it to the words once normalized (the same two words, and
    `unknown_screen_word_blank` for one that normalizes to nothing and `unknown_screen_word_joined`
    for one that is others in a row) and to every feature package:
    `unknown_screen_target_unknown`, `unknown_screen_text_not_ocr`,
    `unknown_screen_text_not_full_frame`, `unknown_screen_text_not_detected`,
    `unknown_screen_text_merge_wide`, `unknown_screen_text_timeout_long`,
    `unknown_screen_icon_not_template` and (at `max_ms`) `unknown_screen_max_ms_short`. A
    `text_target` refused for anything but its time reads nothing in a run of a root placed without
    them either. Either refuses the whole root
    (`standard_pack_root_invalid`). `standard-pack check` alone also warns, once per package,
    `standard_pack_unknown_screen_time_short` (since 0.12.187): a package that leads to the home page
    (its server's `startup` or `return_home` package, or a step of the `recovery_chain`) whose
    control's `timeout_ms` is less than the sum `max_ms` is held to, `required_ms`, so that on an iOS
    handset it could never press; nothing is refused. Nor is anything where it warns, once per feature
    package, `standard_pack_unknown_screen_moving_short` (since 0.12.188): `max_ms` (`limit_ms`) is less
    than three times the `timeout_ms` of `text_target`, 1000, `settle_ms`, `after_press_ms` and 23000
    together (`required_ms`), so that a run on an iOS handset would never read a screen that does not
    stand still. A target named here need not stand in any page
    of the feature package: a target no page names is admitted as it is. A file that writes the member
    joins
    `package` revision 57: a Runtime before 0.12.185 refuses it (`malformed`); a file without it
    reads and serializes as before.
- **`navigation.json`** (Workflow #373 NAV-5, M-373 §3.5). `{schema_version, game, edges,
  recovery_chain}`: at most 1024 edges `{from, to, package_id}`, each "run `package_id` on the
  page `from` to reach the page `to`"; `from` and `to` are different pages of `pages.json`
  (never `any`, never a draft's `@origin`: `edge_page_invalid`, `edge_page_unlisted`,
  `edge_self_loop`), no two edges with the same `from`, `to` and `package_id`
  (`edge_duplicate`); `recovery_chain` names 1–8 distinct packages (`recovery_chain_count`,
  `recovery_chain_duplicate`). Every package is a package of the registry; both lists may name
  packages of every server, and a run uses those of its own. The file requires `pages.json`.
- **Tables** (Workflow #357 DB-1, model M-357a v1.1 §2; `v012-register.md` §1.65 TB1).
  `tables/` is a reserved directory of the game root; its files are table files, not
  packages, and it makes a directory a game root as the root files do (`tables/` without
  `bundle.json` is `standard_pack_root_invalid` `bundle_missing`). A table is
  `tables/<table_id>.json`, `table_id` 1–64 bytes of `[a-z][a-z0-9_]*`, in canonical JSON (no
  floating point number, no integer outside the safe range, no duplicate key: `malformed`) of
  at most 2 MiB: `{schema_version: "actingcommand.table.v1", game, table_id, row_key, columns,
  rows}`, unknown members refused. `table_id` equals the file name without `.json`
  (`table_id_mismatch`). `columns` are 2–32 `{name, type, nullable?, valid_until_unix_s?}`
  with distinct names of `[a-z][a-z0-9_]*` (1–64 bytes); `type` is `key` (exactly one column,
  `row_key[0]`, never nullable: non-empty strings of at most 128 bytes without a control
  character), `integer` (with `min` ≤ `max`, safe integers), `boolean` or `enum_string` (with
  `allowed`: 1–1024 distinct values of 1–128 bytes of `[a-z0-9_.:-]`); `nullable` (default
  `false`) lets a cell be `null` (required data missing, nothing is chosen by it);
  `valid_until_unix_s` (nullable columns only) makes every cell of the column read `null` from
  the second after it (`table_column_invalid` otherwise). `row_key` is 1–8 distinct declared
  columns led by the key column, none nullable (`table_row_key_invalid`). `rows` are 1–8192
  arrays as long as `columns` with each cell of its column's type (`table_row_invalid`), within
  its range or `allowed` and `null` only in a nullable column (`table_value_out_of_range`),
  unique on the row key (`table_row_duplicate`). More than 8192 rows or 2 MiB, or a game root's
  65th table or later by file name, is `table_too_large`; the first 64 are read. **Names a
  replacement in place leaves** (Workflow #428 TB-R1, since 0.12.50; `v012-register.md`
  §1.293): an entry of `tables/` whose name ends in `.part` or holds `.old-`, `.abandoned-` or
  `.rolledback-` (the contract crate's `replacement_leftover_name`) is no table. These are the
  part written before a swap and left by an interrupted one (`<name>.new-<ms>.part`), the
  replaced table kept beside it (`<name>.old-<ms>`, as a deploy kit keeps it too), and what the
  Lab rescue module's `undo` sets aside (`<name>.abandoned-<ms>`, `<name>.rolledback-<ms>`). Such
  an entry is skipped by every reader of `tables/`: it is not read, has no row (check-config's
  `tables`, the Lab's `packs` (MCP `ac_packs`), `actinglab resource validate`'s family
  `standard_pack_tables`), adds no record at startup, and does not count toward the 64, at
  startup or in a run's preparation: the limit counts the entries that are read, in file name
  order, after the skip. In a resource repository a selected file of such a name takes no row of
  the family `standard_pack_tables` and is judged as any path no parser is mapped to. A table's file name,
  `<table_id>.json`, never matches; a directory or any other name in `tables/` (a file
  `notes.txt`, say) is read and reported as before. The Runtime deletes and moves nothing. A
  refused table is `standard_pack_table_invalid` (`game`, `path`, `standard_pack_problem`, `json_pointer`);
  one that cannot be read, or a `tables/` that cannot be listed, is
  `standard_pack_table_unreadable` with its OS error as the cause. A refused table never breaks
  its game root; the tables of a broken root are neither read nor listed. In a resource
  repository the tables are `tables/*.json` at the repository root only. The Runtime names no
  table, column or value: they are resource data, final values only.
- **`schedule.json`** (ROUT-L RL-1a, [standard-pack-schedule.md](standard-pack-schedule.md)).
  `{schema_version, requires, rules, pools, activity, timeline, held}`: the game's V2 tasks
  (rules, each naming its `package_id`), pools, activity profiles and timeline events, with no
  scope, no instance, no package path and no approval; `held` lists the packages kept from
  scheduling with a reason. It has no `game` member: the game is the directory's. A rule belongs to
  the server of its package in `bundle.json`. Every package of the registry is maintenance-role by
  the root files, named by a rule, or held; any other is `standard_pack_package_unclassified` (a
  warning) and is not scheduled. The file is read by
  `parse_standard_pack_schedule` and composed per bound instance by the policy crate's
  `compose_standard_pack_rules`, which the Runtime's scheduler workbench (RL-1b), `package bundle
  --schedule`, `actinglab standard-pack check` and `standard-pack compose` all run; a refused file
  is `standard_pack_root_invalid` (problems `schedule_invalid`, `schedule_requires_missing`,
  `rule_package_unregistered`, `rule_id_conflict`). A run's preparation never reads it.
- **`display-layout.json`** (Workflow #392 / #401 DA-4, model 392 v1.2 §4.1). `{schema_version,
  game, scale: {by, area}, anchor_area, correction: {radius_px}}`: how the game's interface
  follows a display that is not its packages' base size. `scale.by` is `height` or `width` (the
  scale factor is the layout area's height or width over the base's), `scale.area` and
  `anchor_area` are `screen` or `safe_area` (the area the factor is measured on and the area the
  nine anchors sit on), and `correction.radius_px` is the nearest correction's radius in base
  pixels, 0 to 64 (0: none; 64 is the shape's bound, not a tunable). Every member is required,
  no other is read, and the Runtime has no default for any. A member that is missing, unknown or
  not of its type or version is `malformed` at that member's pointer (empty for the whole
  document: no JSON object, a repeated member); a `game` that is not the directory's is
  `game_mismatch`; a radius above 64 is `display_layout_invalid` at `/correction/radius_px`. The
  file is read by `parse_standard_pack_display_layout`; it needs no `pages.json`, and without
  `bundle.json` it is `bundle_missing`. The display adapter (model 392, DA-2a and later) reads
  the declaration a run's preparation read; until then nothing uses it, and a run is as it was
  without the file. No resource repository's standard package carries one yet.
- **`pack-catalog.json`** (Workflow #477 PC-1, since 0.12.68; `v012-register.md` §1.438;
  [pack-catalog.md](pack-catalog.md) is the contract). Optional. The game root's one declaration
  per package: its **display part** (the groups a client sorts the game's packages into, per
  package a title, a summary, its group and opaque risk words, each text per locale, and the
  display the game supports) and its **business part** (per package the pools of `schedule.json`
  it consumes and produces, each with an optional quantity), from which the Lab computes the
  index both ways (per pool, which packages produce it and which consume it). An error of the
  business part or of the file as a whole makes the root's declaration wrong
  (`standard_pack_root_invalid`); a display defect is a warning
  (`standard_pack_catalog_display_invalid`) and that package shows by its `package_id`, as does
  every package without an entry and every package of a root without the file. Readers:
  the Lab's `packs` (MCP `ac_packs`), `actinglab standard-pack check`, `standard-pack build` and the
  installer's `place`; the Runtime's root reader, its startup and run preparation, the policy crate
  and check-config never read it, so the file never changes a run. It is written by `actinglab
  standard-pack catalog`, not by hand: on a resource repository's checkout (fix round 1) it writes
  the file at the checkout's root, from which the build carries it, and a zip that carries it
  declares `package` 16. The file makes a directory a game root for its readers, so
  `pack-catalog.json` without `bundle.json` is `bundle_missing`.
- **`ui.json`** (Workflow #429 R-11, 0.12.36 to 0.12.67; `v012-register.md` §1.240) is retired:
  `pack-catalog.json` replaced it outright (the owner's answer 1 on board #477), its display part
  holding what `ui.json` held but `parameters` (a package's variables carry their own texts,
  [package-variables.md](package-variables.md)). No program reads `ui.json` any more; a root that
  still holds it gets the warning `standard_pack_ui_retired` from `packs`, `standard-pack check`,
  `standard-pack catalog` and `standard-pack build`, the build does not carry it, and the
  installer's `place` sets an installed one aside like any root file a bundle no longer carries.
  `standard-pack catalog` takes each new entry's display from it.
- **`goals.json`** (Workflow #455 G-R1, since 0.12.60; `v012-register.md` §1.356;
  [standard-pack-goals.md](standard-pack-goals.md) is the contract). Optional. The goal entries the
  game offers on one page, in file order: each entry's stable name, its type (one of eight in
  version 1; since Workflow #463 V1, 0.12.61, one of the five of version 2,
  `actingcommand.goals.v2`, a version 1 file being `goal_version_retired`), its block, its texts
  and what it governs (a pool or rules of `schedule.json`, or in version 1 packages of
  `bundle.json`; in version 2 a placement names a variable a package declares instead); no value
  is stored in it. `actinglab standard-pack check` and `package bundle
  --goals` read it after the composition they already run: the check reports each problem of a
  refused file as a `standard_pack_root_invalid` warning and never fails the root for it, and the
  bundle refuses a refused file. The installer's `place` places it as the last root file (since
  Workflow #477 PC-1 the last but `pack-catalog.json`) and sets it aside when a later bundle
  carries none; a bundle that carries it declares `package` [12, 12]
  ([component-interfaces.md](component-interfaces.md), row 12), for version 2 [14, 14] (row 14),
  and `place` refuses one that declares a maximum below 12 (`goal_undeclared`, G-R1 fix round 1;
  below 14 since Workflow #463 V1 fix round 3). The Runtime's root reader, its
  startup, a run's preparation, the policy crate and check-config never read it in G-R1, so the
  file changes no run yet. Workflow #455 RR1 (since 0.12.92): version 3 (`actingcommand.goals.v3`),
  version 2's types and `records`, a version 2 file `goal_version_retired`; a bundle that carries it
  declares [28, 28] (row 28), and `place` refuses one that declares less (`goal_undeclared`).
- **`goal-tables.json`** (Workflow #455 RR1, since 0.12.92; `v012-register.md` §1.535;
  [standard-pack-goal-tables.md](standard-pack-goal-tables.md) is the contract). Optional. The
  game's rules for raising: its items (each with its pool and how it is made) and its tables (the
  lists a table's progress is read from, its columns, its classes with their ladders, its keys),
  which the `records` entries of `goals.json` name. `standard-pack check`, `package bundle
  --goal-tables`, `resource verify` and `standard-pack build` check it with `goals.json` by the same
  check; the installer's `place` places it after `schedule.json` and before `goals.json` and sets it
  aside when a later bundle carries none; a bundle that carries it declares `package` [28, 28]
  (row 28), and `place` refuses one that declares less (`goal_tables_undeclared`). The Runtime's
  scheduler workbench reads it with `goals.json`, once per content; a refused one applies no
  records entry. Nothing is computed from it in 0.12.92.
- **`realtime.json`** (Realtime S1, since 0.12.181; the coordinator's rulings of 12-20; the contract
  crate's `standard_pack_realtime` is the reader). Optional. How the game's realtime battles are
  paused while an agent holds a takeover: `{schema_version, game, servers}`, `servers` 1 to 8
  entries `{server, package_id, settle_within_ms, sets}`, each server once; `package_id` a
  `recognize_only` package of the root that `bundle.json` lists under that server, whose pages
  and recognition targets the entry names; `sets` 1 to 8 sets `{id, battle_pages, paused_pages,
  pause, resume, confirm_within_ms, max_presses, repress_after_ms, resume_lead_ms,
  operable_while_paused}`, `id` and every page of the form of a page id, 1 to 8 pages per list,
  no page in two parts within a server. List every page a battle can show, its sub-pages too: a
  page of the package that is in no set counts as outside the battle, so a takeover handed back on
  one releases the application at once and the battle is lost. `pause` and `resume` are a navigation edge's single click,
  `{"kind": "target", "target_id"}`, `{"kind": "offset", "target_id", "offset": {x, y, width,
  height}}` or `{"kind": "rect", x, y, width, height}` (never `point`), a box within the package's
  base. A click that follows a target takes the box the Runtime's judgement presses, by the one
  judgement both read (Realtime S3 fix round 1, from 0.12.182 on; the coordinator's rulings of 12-20
  on S3, item 7): a `target` click a template target, or a colour, OCR or NN target that declares
  its `click`; an `offset` click a template target only; any other target, a colour probe of a task
  file among them, is `realtime_target_boxless` (before 0.12.182 every target but a click-only,
  composite or value test one passed; no package used the file, so no revision moved). Every member is
  required; the bounds are the format's: `settle_within_ms` and `confirm_within_ms` 100 to 10000,
  `max_presses` 1 to 3, `repress_after_ms` 0 to 10000, `resume_lead_ms` 0 to 5000. A package that
  recognises over several frames (a target consensus) or with an OCR or NN model is warned of,
  never refused. `standard-pack check`, `package bundle --realtime`, `resource verify` and
  `standard-pack build` check it; the installer's `place` places it after `goals.json` and sets it
  aside when a later bundle carries none; a bundle that carries it declares `package` [53, 53]
  (row 53), and `place` refuses one that declares less (`realtime_undeclared`). Realtime S2 (since
  0.12.181): the Runtime reads it only when a takeover is declared realtime (`RealtimeControl`,
  [runtime-interface.md](runtime-interface.md)), and of it only the entry of the application's
  server, held to its package as the tools hold it; its start, its runs and the scheduler never
  read it, so a file that is refused or absent refuses that declaration and nothing else.
- **`display-calibration.json`** (Workflow #522 C2a, since 0.12.183; the owner's direction of
  12-14 and 12-20; the coordinator's rulings of 12-20 on the first-run calibration; the contract
  crate's `standard_pack_display_calibration` is the reader). Optional. What the first-run
  calibration of a wide display measures against: `{schema_version, game, pages}`, `pages` 1 to 4
  entries `{page, marks}`, tried in file order, each page once; `page` a page of `pages.json`;
  `marks` 2 to 8 template targets, each once in its entry, of the recognition pack of every feature
  package of `pages.json`. Every member is required; there is no default. A mark's template is
  searched at the factor 1000 alone (no `scales`), within a rectangle of the base (never
  `full_frame`), and its place in the base must be told on both axes: its box is the one the Lab's
  recording grows around a crop (48 pixels each side, held to the base), or the target declares its
  own `display_anchor`. Since 0.12.198 the marks' places give the factor more exactly than their
  scores, where a mark lies far enough from its anchor to tell
  ([display-adapter.md](display-adapter.md#15-first-run-calibration), "The factor the marks' places
  give"): name at least one mark 200 times the factor or more from it, in base pixels (400 at a
  factor of 2), and declare each mark's `display_anchor`, the one the game really lays it out by.
  Best are two far marks that share one anchor and lie on either side of it: an anchor area measured
  a pixel or two wrong then hardly moves the factor. A mark's box must be the one the recording
  grows for its places to count, with a `display_anchor` too: from any other box its base place
  cannot be read on that axis, and there it takes no part in the factor nor in the check of it.
  `standard-pack check` and `package bundle --display-calibration` answer one
  `package_bundle_calibration_marks_near` (info) per page and feature package whose marks tell no
  factor of 2, with the largest they do tell (`factor_limit_milli`), a mark without an anchor taken
  by the third of the base it lies in; they refuse nothing for it. On a display above that factor
  the calibration keeps the factor its scores placed.
  The problems: `display_calibration_out_of_limits`,
  `display_calibration_duplicate`, `display_calibration_page_unknown`,
  `display_calibration_mark_unknown`, `display_calibration_mark_not_template`,
  `display_calibration_mark_scaled`, `display_calibration_mark_unboxed`,
  `display_calibration_mark_unplaced`, and `pages_missing` for a root without `pages.json`, each at
  its pointer. `standard-pack check`, `package bundle --display-calibration`, `resource verify` and
  `standard-pack build` check it; the installer's `place` places it after `realtime.json` and sets
  it aside when a later bundle carries none; a bundle that carries it declares `package` [56, 56]
  (row 56), and `place` refuses one that declares less (`display_calibration_undeclared`). No
  reader of the Runtime opens it in 0.12.183, so it changes no run.
- **`loading.json`** (Workflow #407 LOAD-1, since 0.12.37; [resource-declarations.md](resource-declarations.md),
  "Loading pages"). Optional; laid with its `loading/` templates by `package bundle --loading`, for
  audit only. What runs is each pack's own copy (`resources/loading.json`), which the pack's
  version freezes. Only `actinglab standard-pack check` reads the file (every package's copy is
  checked against it, and without it no package may carry a copy), from LOAD-2 `actinglab
  resource validate` of the repository's file and of a pack's copy, and from 0.12.59 the
  installer's `place` for the templates it declares (below). The Runtime's root reader, its
  startup, a run's preparation, the policy crate and check-config never read it; the pack loader
  compiles a pack's copy (LOAD-2, since 0.12.37) and no run waits on it yet: **a pack that carries
  one needs a Runtime that reads it, so the Runtime is deployed first, then the packs.**
  **The installer's `place` places the `loading/` directory from 0.12.59** (Workflow #451 LOAD-P;
  `v012-register.md` §1.338; [install-cli.md](install-cli.md), "The Lab's rescue module"). It
  takes a bundle zip's members `loading/<file>` exactly for the templates the zip's own
  `loading.json` declares (`parse_standard_pack_loading`, each template `loading/<file>.png`, the
  member of the same name), in the plan, before the hold and before any write: a `loading/` member
  the file does not declare, a deeper path and any `loading/` member of a zip without
  `loading.json` are refused `pack_invalid` naming the member; a template the file declares and the
  zip lacks is refused caused by `standard_pack_root_invalid` `loading_template_invalid`, `path` the
  missing member below the zip. It reads the declaration and the names only: what a template shows
  stays `standard-pack check`'s, which `place`'s `post_check` runs on the placed game root. The
  directory is one item of kind `loading`, placed after the packs and before the root files, and
  set aside as `loading.old-<ms>` when the game root holds one and the zip carries none (not when a
  pack of the bundle is named `loading`); `undo` puts back what was there. No `package` revision
  moves: the bundle format has carried the directory since LOAD-1. An installer before 0.12.59
  refuses a zip that carries it at its layout check, naming the first `loading/` member, before
  anything is paused or written. The installed `loading/` directory makes a package id `loading`
  collide with it; the bundle index does not reserve that name (`reserved_package_id` is
  unchanged), so a resource repository must not name a pack `loading` in any ASCII case. From
  0.12.59 `place` refuses a bundle that carries the directory and lists such a pack
  (`standard_pack_root_invalid`, `loading_pack_name`, `path` `<zip>\bundle.json`, with its
  `package_id`); a bundle without the directory may still name a pack so.
- **Notices** (Workflow #444 NOTICES-1, since 0.12.58; `v012-register.md` §1.334). A bundle zip
  may carry one directory `notices/` at its root, beside `packs/`, holding the texts a package's
  author must ship with it; the installer places it in the game root as it is, byte for byte. It
  is called the notices directory, apart from the person's notice before a change
  ([install-cli.md](install-cli.md), "Notice block"). It is not listed in `bundle.json` and enters
  no identity the Runtime computes: no pack's `file_count`, `byte_count`, listing or content hash.
  Its rules, stated once by the contract crate's module `standard_pack_notices` for every reader:

  | Rule | Value |
  |---|---|
  | directory | `notices`, at the root of a bundle zip and of a game root, in exact lower case: a member `Notices/…` is not of it |
  | depth | at most 2 segments below it, `notices/<name>` or `notices/<directory>/<name>` (`notice_depth`) |
  | segment | 1 to 64 bytes of `[A-Za-z0-9._-]`, the first a letter or a digit, and a segment `safe_source_path` accepts: no trailing dot, no device name (`CON`, `NUL`, `COM1` and the others, before the first dot, in any case) (`notice_name`) |
  | a file name's suffix | none (no dot), or after the last dot `md`, `txt`, `tsv` or `csv`, in any ASCII case; any other is refused (`notice_name`). The last suffix decides: `a.tar.md` is accepted, `a.md.html` refused, and a trailing dot (`NOTICE.`) refused; a dot in a directory's name is no suffix |
  | uniqueness | no two paths equal under ASCII case folding; no file whose path, in any ASCII case, is another path's directory; no two directories whose names are equal under ASCII case folding and not byte for byte, `A/x.md` beside `a/y.md`, refused at the later path (NOTICES-2: a file system that folds case holds them in one directory, which then no longer lists as the zip does); one directory named alike by several paths is kept (`notice_name`) |
  | pack | a bundle that carries the directory lists no pack whose `package_id` is `notices` in any ASCII case (`notice_name`). The bundle index does not reserve the name (`reserved_package_id` is unchanged, so a reader of an earlier `package` revision accepts what it accepted), and a bundle without the directory may still name a pack so |
  | count | at most 64 files (`notice_count`) |
  | one file | 1 to 2,097,152 bytes, 2 MiB (`notice_bytes`) |
  | total | at most 8,388,608 bytes, 8 MiB, the files together (`notice_total_bytes`) |
  | text | strict UTF-8; a byte-order mark at the start accepted; none of U+0000 to U+0008, U+000B, U+000E to U+001F and U+007F (`notice_not_text`); TAB, LF, FF and CR allowed, so LF, CRLF, CR and mixed line ends are; nothing else refused, so a U+FEFF after the start is an ordinary character; the bytes are judged, never changed |
  | revision | a bundle that carries the directory declares a `package` maximum of 10 at least (`notice_undeclared`, from NOTICES-2) |

  The bounds are format bounds that every writer and reader share, constants of the module, not
  configuration keys. A listing of the directory (each file's path with its size: a zip's
  declared sizes, a directory's lengths on disk) is judged in the byte order of its paths, in this
  order: the count, each path and its size, the total, the three collisions; so the first rule
  broken is the same whatever order the listing comes in. A broken rule is
  `standard_pack_root_invalid` with `standard_pack_problem` its word, `path` the member it names
  (`notices/<path>`, the directory `notices` for the count and the total, `bundle.json` with
  `package_id` for a pack), `json_pointer` empty, and where the rule has a bound the bound broken
  and the value found: `limit_count` and `count` for the count and the depth, `limit_bytes` and
  `actual_bytes` for a segment's length (1 or 64), a file's size (1 or 2,097,152) and the total.
  **Readers.** The installer's `place`, `package bundle` (`--notices`) and `actinglab
  standard-pack check` (a game root that holds the directory), each through these rules. The
  Runtime's root reader, its startup, a run, the policy crate and check-config never read it.
  **The installer's `place` reads it from NOTICES-2** (since 0.12.58; `v012-register.md` §1.335;
  [install-cli.md](install-cli.md), "The Lab's rescue module"), which raises the `package`
  interface to revision 10. It checks the `package` edge first, then the directory in the zip's
  member table (the listing with the declared sizes, the pack rule, each file read through its
  bound plus one byte and held to the size and text rules), in the plan, before the hold and
  before any write; a broken rule refuses the bundle `pack_invalid` caused by
  `standard_pack_root_invalid` as above, `path` below the zip (`<zip>\notices\…`, `<zip>\notices`,
  `<zip>\bundle.json`, and `<zip>\interfaces.json` for `notice_undeclared`). It places the
  directory as one item of kind `notices`, first among the items, `new`, `replace` or
  `unchanged`, and sets it aside as `notices.old-<ms>` (`retire`) when the game root holds one and
  the zip carries none (unless a pack of the bundle is named like it); `undo` puts back what was
  there. An installer before NOTICES-2 refuses a zip that carries the directory at its layout
  check, as any unknown member (`pack_invalid` naming the member). **The Tools read it from
  NOTICES-3** (since 0.12.58; `v012-register.md` §1.336). `package bundle --notices <directory>`
  lists the directory (each file's path below it with its length on disk) before it creates
  anything, where the root files are checked, and holds the listing, the packs of the bundle it
  builds and each file, read through its bound plus one byte, to the rules; a link below it, or
  an entry that is neither a file nor a directory, is refused as the pack loader refuses one in a
  pack directory (`package_invalid`, `content_directory_link_or_type`), and a path that names no
  directory, or a directory that holds no file, as a `--loading` that names no file
  (`validation_failed`). A broken rule is `standard_pack_root_invalid` as above, `path` the file in
  the source directory (the directory for the count and the total, the pack's source directory
  with `package_id` for a pack named like it), and nothing is written, neither `--out` nor its
  `.part`; then it lays every file byte for byte into `<out>/notices/<path>` (no line end,
  byte-order mark or case of a name changed). It writes no `interfaces.json` and lists nothing in
  `bundle.json`; without the flag its output is what it was. `actinglab standard-pack check`
  checks a game root's `notices/` by the same rules, right after the root files, when no package
  of its `bundle.json` is named `notices` in any ASCII case (such a folder is that pack's, as
  `place` treats it, and is checked as the pack it is), refuses a broken rule naming the file
  below the game root, and answers `notices` `{files, bytes}`; a root without the directory
  answers as before, and what `place` leaves beside it (`notices.old-<ms>`,
  `notices.rolledback-<ms>`, a `.part`) is not looked at. `actinglab resource verify`'s `bundle`
  step passes a repository root's `notices/` as `--notices`, declares `package` [10, 10] in the
  zip's `interfaces.json` (the contract crate's `NOTICES_PACKAGE_REVISION`; [3, 3] without it),
  zips it with the rest, lays it into the installed copy and requires the check of that copy to
  count it ([resource-verify.md](resource-verify.md)). The coordinator's placement kit and the
  resource repositories' packer do not know the directory yet; until they do, no bundle that
  carries it is released.
- **One check, three readers.** The contract crate's checks (`parse_standard_pack_pages`,
  `parse_standard_pack_interrupts`, `parse_standard_pack_navigation`, (Workflow #392 DA-4)
  `parse_standard_pack_display_layout`,
  `validate_standard_pack_references`, `validate_standard_pack_navigation_references`,
  `StandardPackRegistry`) are shared by the Runtime's reader, check-config and
  `actinglab resource validate` (`resource-declarations.md`). Workflow #373 NAV-T: a whole game
  root is read by `read_standard_pack_root`, which the Runtime's reader, `package bundle` and
  `actinglab standard-pack check` run alike ("Content-directory tools and the bundle index"). A refused file is
  `standard_pack_root_invalid` with `game`, `path`, `standard_pack_problem` and `json_pointer`
  (empty for the whole document); a file that cannot be read for another reason than its
  absence is `standard_pack_root_unreadable`, its OS error the cause. Workflow #357 DB-1: a table
  is checked by `parse_standard_pack_table` and a game root's `tables/` read by
  `read_standard_pack_tables`, shared by the Runtime's startup, check-config, the Lab's `packs`
  (`ac_packs`) and `actinglab resource validate` (family `standard_pack_tables`).
- **When the Runtime reads it.** At startup every game root, root files only and no package
  admitted: each is recorded as a `runtime.lifecycle_observed` `standard_pack_read` record
  (`standard_pack_registered` with the package count, or the root's failure); a broken root
  never stops the Runtime. Workflow #357 DB-1: at startup every table of a sound game root is
  also read, only to report the refused ones, one more `standard_pack_read` record each
  (`standard_pack_table_invalid` or `standard_pack_table_unreadable`); an entry whose name a
  replacement in place leaves is no table and adds no record (Workflow #428 TB-R1, "Tables"
  above); nothing is kept and a run
  reads no table (DB-2 binds them to runs: [selection-graph.md](selection-graph.md), "Tables"). In a run's preparation, the root of the run's game when it holds
  `interrupts.json`, (Workflow #373 NAV-5) `navigation.json` or (Workflow #392 DA-4)
  `display-layout.json`, and (Workflow #373 NAV-3a)
  when the run resolves a prerequisite package
  or the return-home package: a broken root refuses the run before any lease and any task
  record; a registry that differs from the one read last (its packages or its return-home
  packages) is recorded as `standard_pack_registered` with the added and removed package ids;
  what was read stays fixed for the run. A game root the run does not use is not read for
  it, and the run is as it was without NAV-6.
  Packages are admitted by their path when a run first uses them; a file replaced in place is
  used from the next run on, with no restart.
- **Shared interrupt pages** (§6). A run uses its server's feature package and the
  interrupts whose handlers name a package of its server (Workflow #463 INT-1: and every entry that
  names no handler, whatever the run's server). Each frame on which the running
  package's own expectation failed (its entry check's verdict, a page-graph frame no page of the
  package matched, a frame of a wait for a step's, transition or `expect_after` page, a frame of
  an operation's observation window that shows none of its destinations) is
  evaluated against the interrupt pages the running package does not declare itself, in one
  scene evaluation of the feature package. One match is handled: the handler runs as a layer of
  the run (`EntryRecovery*` records with `role: interrupt_handler`), then the `then.run`
  package, and the run resumes (a wait's budget is paused while it is handled), or ends with
  `contained_task_interrupt_escalated` (`end_run`; UPD-1: with
  `contained_task_application_update_required` when the entry's `result` is
  `"application_update_required"`, the instance's `health.application.update_required` recorded
  true first, and so too when that entry's handler fails short of fatal, its failure linked;
  Workflow #463 INT-1: with `contained_task_environment_reset` when its `result` is
  `"environment_reset"`; #479 PERSON: with `contained_task_person_required` when its `result` is
  `"person_required"`, the instance's `health.application.person_required` recorded first, as
  UPD-1's, and so too when that entry's handler fails short of fatal; MAINT-HOLD: with
  `contained_task_maintenance` when its `result` is `"maintenance"`, the instance's
  `health.application.maintenance` recorded one higher and its application stopped first where it
  declares a startup package); an
  `interrupt_handled`
  record follows each handled page. A page whose
  entry names no handler (INT-1) is not handled: nothing is pressed, no layer runs and no
  `interrupt_handled` follows; the run ends there with the code its `result` gives ("An entry
  without handlers" above).
  Two or more matches are an `interrupt_ambiguous` record and nothing is handled. A page
  handled `max_per_run` times, or a run that handled 16 pages, ends the run with
  `contained_task_interrupt_limit_reached`; a page whose `limit_cause` is `"environment"`
  (Workflow #411 B43) ends it at its own limit with
  `contained_task_interrupt_environment_limit_reached` instead (`page_id`, `count`,
  `limit_count` as the other). A feature, handler or `then.run` package that is
  not of the run's server, cannot be admitted or is not eligible (a `recognize_only` feature
  package of the run's game, server and resolution with exactly the listed pages; a handler or
  `then.run` package eligible as a prerequisite layer of the run, declaring no prerequisite
  package, a handler's entry holding its page) ends the run with
  `contained_task_navigation_package_invalid` and its `navigation_role` and
  `navigation_problem`. A handler or `then.run` package never looks at the interrupt pages
  itself.
- **Navigation** (Workflow #373 NAV-5, M-373 §4.4, §5). A run navigates at its entry gate when
  its game root holds `pages.json` and `navigation.json`, its server has a feature package, its
  package's entry pages (a `linear_steps` package's first step page; a page-graph package's
  `entry_page`, one page or a set, whether or not the gate checks it without navigation data)
  are all pages of `pages.json`, and the run is not one the host starts itself (a startup
  package, a ladder rung; their gate is as before). An entry the page list does not hold is
  recorded as `contained_task_navigation_entry_unlisted` (warning) and the run is as without
  navigation data. The gate's order: the run's own entry check (its last frame offered to the
  shared interrupt pages); then an explicit layer (the package's declared prerequisite chain,
  or a request's own recovery package of a page-graph package, which must end on a page of
  the entry or the run fails before any navigation, README "Entry page sets") and the entry
  checked again; then, when the entry still does not pass, the navigation, which takes the
  place of the return-home fallback (no return-home layer is resolved for the run's own
  package):
  - **Locate.** The feature package evaluates every listed page on one frame, in one scene
    evaluation: the entry check's last frame first, a new frame for every later locate. A shared
    interrupt page the run's package does not declare is handled first (as above) and the run
    locates again; two of them are `contained_task_interrupt_ambiguous`. Exactly one other page
    is `contained_task_navigation_located` and becomes the run's `task.page` fact
    (`<game>/<page id>`); no page is `contained_task_navigation_page_unrecognized`, several
    `contained_task_navigation_page_ambiguous`; nothing is guessed. Each locate is a
    `navigation_located` record (`attempt`, the matched pages, at most 8 listed and all counted,
    the interrupt page it handed on, the outcome).
  - **Route and hops.** The fewest-hops route from the located page to an entry page over the
    edges of the run's server, ties going to the edge the file names first (a
    `navigation_route_planned` record); page ids are compared as equal or not. No route is
    `contained_task_navigation_route_missing`. Each hop's package is admitted on its first use
    in the run and checked for the edge (eligible as a prerequisite layer of the run, its entry
    holding `from`, ending on `to`, no application entry); it runs as a layer
    (`EntryRecovery*` with `role: navigation_hop`), and the feature package then awaits `to`
    alone, a frame every capture interval of the hop's package for its step timeout (an
    `entry_recognition` of phase `navigation_target`). A hop that did not arrive is
    `contained_task_navigation_hop_unconfirmed` and the run locates again.
  - **Recovery chain.** Unrecognised, ambiguous or without a route, the next step of the run's
    server's chain is admitted (eligible as a prerequisite layer, declaring no prerequisite
    package of its own; an application entry package may be one) and runs as a layer
    (`role: recovery_chain`). It is a run the host starts itself, with the option of a startup
    package and a ladder rung: a page-graph application entry begins with its effect (Workflow
    #390 EXEC-3, wave-17 ruling 1). Then the run locates again. A spent chain ends the run with
    `contained_task_navigation_recovery_exhausted` (`count` the steps run, caused by the last
    verdict that sent the run to the chain). A step whose run ended on a page that exactly one of
    its `scheduling_outcome` mappings of condition `no_designated_effect` lists, a mapping it
    marks `busy` ([resource-declarations.md](resource-declarations.md), "Busy outcome mappings"),
    ends the run instead with `contained_task_entry_busy` (warning, ladder class `planned_stop`;
    `package_id` the step's package, `page_id` the page it ended on, `outcome_key` the mapping's
    key; #411 B37, slice A35-S4), after its `EntryRecoveryCompleted`: the run does not locate
    again and the chain's next step is neither admitted nor run, so an instance that shows an
    activity still in progress is never followed by a step that may restart its application.
  - **Arrival.** On an entry page of the page list, the run's package's own recheck decides,
    for its step timeout: it starts (its steps after the navigation's layers'), or the run ends
    with `contained_task_navigation_entry_unconfirmed`.
  - **Bounds.** 16 locates and 16 hops per gate; a layer (or the run's package) whose
    `max_steps` would take the run past 1000 steps is not run;
    `contained_task_navigation_limit_reached` names the bound (`navigation_limit`). An edge or
    chain package that is not of the run's server is not used; one that cannot be admitted or
    is not fit for its part ends the run with `contained_task_navigation_package_invalid`
    (`navigation_role` `edge` or `chain`). A layer's own failure ends the run with its own
    code; a layer on a page that the stage it starts at has no operation from ends with
    `contained_task_state_invalid`, `state_problem` `no_move_from_page`, `page_id` and
    `phase_id` (Workflow #428 DIAG-SI, since 0.12.55). The navigation's layers, an interrupt's handler and the run the host starts itself
    never navigate. Requests carry no field for any of these packages.

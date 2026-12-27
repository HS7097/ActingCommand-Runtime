# The declaration of an external runner

External runners E3, since 0.12.191; the coordinator's rulings of 2026-12-26 on adding and removing
external runners. Code: `crates/lab-rescue/src/install/runner_declaration.rs`. This page describes the
first version of the format, which is read as before; "The second version" below says what the second
(External runners L2, since 0.12.196) has more and has otherwise. A new declaration is written in the
second.

An external runner is a program an external step of a package may run on this machine
([runtime-config.md](runtime-config.md), "External runners"). Its entry in the configuration holds
absolute paths and digests, which are this machine's. A **declaration** says the same without them:
which files of the program matter, named below folders whose places it does not know. It is a small
JSON file written by whoever supplies the program's adapter and kept with it, not in this
repository. The Lab's `external-runner add` and `external-runner update`
([install-cli.md](install-cli.md), "Changing one external runner") read it against the folders the
caller names and compose the entry. Nothing is downloaded: every folder is already on the machine. A
declaration that comes with the host itself is of the form "The attachment of a host" says.

```json
{
  "schema_version": "actingcommand.external-runner-declaration.v1",
  "id": "engine_a",
  "label": "Engine A",
  "program": "host:runner.exe",
  "files": ["adapter:start.txt", "adapter:parts/*.txt", "engine:lib/**/*.bin", "engine:about.json"],
  "exclude": ["engine:lib/samples/**/*"],
  "args": ["--start", "{file:adapter:start.txt}", "--engine", "{dir:engine}"],
  "digests": "files",
  "max_ms": 900000,
  "device_access": "lent",
  "describe": {"file": "engine:about.json", "name": "/name", "version": "/version"}
}
```

with `--dir host=<absolute path> --dir adapter=<absolute path> --dir engine=<absolute path>`, and
`--instance <alias> --home <the engine's folder>` for the application it is attached to.

## Members

| Member | | What it is |
|---|---|---|
| `schema_version` | required | as above |
| `id` | required | the runner's identifier, 1 to 32 bytes of `a-z`, `0-9` and `_`: what packages name it by, unless `--kind` gives another word, and what it is registered by, unless `--id` does or it is taken |
| `program` | required | the place of the executable |
| `files` | optional | the places of the files the program reads as code or configuration, `*` and `**` allowed |
| `exclude` | optional | places, written as in `files`, of files to leave out |
| `args` | optional | the fixed arguments put before the ones a package gives |
| `digests` | optional | `files` (the default) or `none` |
| `max_ms`, `handshake_ms`, `device_access`, `capture_interval_ms`, `probe` | as in the entry | taken into the entry as written; `max_ms` and `device_access` are required there |
| `label` | optional | the name a person is shown, one line |
| `describe` | optional | where the program's own name and version are read: `file`, a place, and `name` and `version`, JSON pointers into it |

Any other member is refused, and so are a member given twice and a number that is no integer.

## Places and folders

- **A place** is `<folder>:<relative path>`. The folder's name has an identifier's form and stands
  for the folder `--dir <name>=<absolute path>` gives. With one folder alone the name may be left
  out. The relative path is written with `/`; an empty component, `.`, `..`, `\` and the characters
  no Windows file name holds are refused.
- **As many folders as the declaration uses**, each given once. One it uses and nobody gave refuses
  the command (`actingctl_usage_invalid`, `argument` `--dir <name>`, `required`), and one given that
  it never uses too (`unusable`). A folder only an argument uses is used.
- **Canonical paths.** Every folder and every file is resolved, so the entry holds its canonical
  absolute path: a link to a folder is registered as the folder it leads to now.
- **What a link leads out of its folder** is taken, since an installation may be made with links, and
  is named: `outside` in the answer of `--plan` and of the finished change, a row `{item, place,
  path}` for each program, file or folder that is not below the folder its place names, `item` the
  JSON pointer of the declaration's item (`/program`, `/files/2`, `/args/0`, `/describe/file`) and
  `path` where it is. No such member when there is none.

## Files

- **`*`** stands for any characters, none included, in the last component alone. **`**`** stands for
  any number of folders, none included; at most once in a place and never last (`lib/**/*` is every
  file below `lib`). `program`, `describe.file` and the placeholders take neither.
- **Names match whatever their case**, as the file system finds them.
- **What is listed**: every file an item of `files` matches, less every file an item of `exclude`
  matches, less the program, each once. An item of `files` that matches nothing, what is excluded
  counted, is refused; an item of `exclude` that takes nothing out is named in the answer
  (`exclude_unmatched`).
- **How many each item matches** is in the answer: `matched` `{files, exclude}`, each a row `{item,
  count}` for each item in the declaration's order, `count` the files the item of `files` matches
  (before `exclude`, and before a file two items match is listed once) or the item of `exclude` takes
  out.
- **Their order** is that of their relative path in lowercase with `/`, then of their folder's name.
  A refusal and a check that name a file by its place (`external_runner_file`: 0 the program, n the
  n-th entry of `files`) count in it.
- **At most 512** (the program not counted). A declaration lists code and configuration, never the
  images, models or data the program works on: those are updated freely, and a registered file that
  is updated keeps the program from running until its entry is updated too.
- **Links.** `**` enters no link to a folder; it, a link that leads nowhere and a name that is not
  UTF-8 are named in the answer (`passed_over`, each `{place, why}`, `why` `link` or
  `name_not_utf8`). A component written out that is a link to a folder is entered, after `**` too, and
  a link to a file is that file.

## Digests

With `digests` `files` the SHA-256 of the program and of every file listed is computed and written
into the entry. With `none` none is written, the program's neither, and the Runtime only checks that
each file is there. Only a declaration computes them (since 0.12.194): an `external-runner update`
without one keeps the digests the entry has, so an updated program is given its declaration again.

## Arguments

Three placeholders are filled in, anywhere in an argument, each with a canonical absolute path:

| Placeholder | |
|---|---|
| `{dir:<name>}` | the folder |
| `{dir:<name>:<relative folder>}` | a folder below it, which must be there |
| `{file:<name>:<relative file>}` | a file the entry registers: its program or one of its files |

External runners L1 (since 0.12.194): the entry an `add` or an `update` writes has `{home}` in place of
the program's own folder (`--home`) wherever an argument so filled in names it or a place in it, and
the Runtime fills that in at each start ([install-cli.md](install-cli.md), "Changing one external
runner", *Attached to an application*). A declaration does not write it: one of the first version does
not say which of its folders is the program's own, and none says which application the runner is for;
the caller does.

Every other `{` or `}` is refused; there is no way to write one. The placeholders a package's own
arguments use ([linear-steps.md](linear-steps.md), "External steps") are filled in by the Runtime at
each run and have no place here.

## The second version

External runners L2 (since 0.12.196; the owner's direction of 2026-12-27): a person gives the program's
own folder, and the declaration says the rest. The program's host and its declaration are kept together,
in a folder of their own: placed in the install root (since 0.12.198, "The attachment of a host"), which
goes first, or beside the program's ([install-cli.md](install-cli.md), "Knowing a program by its folder").

```json
{
  "schema_version": "actingcommand.external-runner-declaration.v2",
  "id": "engine_a",
  "label": "Engine A",
  "home": "engine",
  "detect": ["lib/engine.dll", "about.json"],
  "versions": {"file": "lib/engine.dll", "min": "1.2", "max": "1.4"},
  "adb_server": "It can stop the adb server when it ends. Its host sets that off and takes no argument for it.",
  "folders": {
    "host": {"from": "declaration"},
    "overlay": {"from": "caller", "optional": true}
  },
  "program": "host:runner.exe",
  "files": ["host:parts/**/*", "engine:lib/engine.dll"],
  "args": ["--engine", "{dir:engine}", ["--overlay", "{dir:overlay}"]],
  "max_ms": 900000,
  "device_access": "lent"
}
```

| Member | | What it is |
|---|---|---|
| `home` | required | the name of the folder that is the program's own: the entry's `home`, the copy an application gets. The caller gives it (`--home`); `--dir <that name>` is the same folder, and another one is refused (`--home`, `conflicting`). The program lies in it, or an argument names it. The folder the declaration is in is its host's, never the program's own: one that is that folder, lies in it or holds it is `runner_home_of_host` |
| `detect` | required | the relative paths, one at least and without `*`, of files that are all in that folder when it is this program's. One that lacks a file is `runner_not_recognised`, whichever command is given it |
| `adb_server` | required | the answer, in up to 2048 bytes, to one question: does the program have a switch or a command that stops, restarts or replaces this computer's adb server, and how does its host keep it from doing so? Every application shares that server. A person is shown the answer as it is written |
| `versions` | optional | `min` and `max`, one of them at least: the versions the host serves, numbers parted by `.`, both included and compared on the numbers each writes (`max` `1.4` takes 1.4.9). `file`, a relative path in the program's folder, is where the version is read: with `pointer` the text that JSON pointer leads to, without it the file version of a program's or a library's version resource. Without `file`, or when it says none or has more than 64 MiB, the version is not read, never guessed. One outside the range is shown and refuses nothing |
| `folders` | optional | every other folder the declaration names, each used: `{"from": "declaration"}` is the folder the declaration is in, `{"from": "caller"}` one the caller gives by `--dir`, which `"optional": true` lets it leave out |

- **A folder left out** takes what names it along: an item of `files` or `exclude`, `describe`, and an
  argument. An item of `args` may be a list of texts, which stay or go together, so an option and its
  folder are written in one list. The program's folder may not be optional.
- **Digests** (`digests` `files`) are written of what is not in the program's own folder: the host's
  program and files, and a caller's. The program itself is updated freely, so its files are registered
  to be there and no more: one that is another file now keeps nothing from starting, one that is gone
  does. List in `files` those of the program a start may not be without. `program`, and every file in
  the folder the declaration is in, always have their digest, whatever name their folder is given and
  with `digests` `none` too, which leaves out only a caller's files.
- Every place names its folder; the name is never left out.

## The attachment of a host

External runners L3 (since 0.12.198). A host that is made elsewhere comes as one zip and a `SHA256SUMS`
that lists it, and `external-runner host place` ([install-cli.md](install-cli.md), "The hosts placed in the
root") puts it in the root. The zip holds, at its root and with no folder around them:

| Entry | |
|---|---|
| `external-runner.json` | the declaration, of the second version |
| the file `describe` names, such as `runner-about.json` | what the host says of itself: JSON with its name and its version where `describe` points |
| the program and everything the declaration's `files` name of its folder | an executable and the folder it is made of, the jobs it is given |
| `THIRD-PARTY-NOTICES.txt` | the notices of what it is made of, a text |

```json
{
  "schema_version": "actingcommand.external-runner-declaration.v2",
  "id": "engine_a",
  "home": "engine",
  "detect": ["lib/engine.dll"],
  "adb_server": "...",
  "folders": {"host": {"from": "declaration"}, "overlay": {"from": "caller", "optional": true}},
  "program": "host:runner.exe",
  "files": ["host:_internal/**/*", "host:jobs/**/*", "host:runner-about.json"],
  "args": ["--engine", "{dir:engine}", ["--overlay", "{dir:overlay}"]],
  "max_ms": 900000,
  "device_access": "lent",
  "describe": {"file": "host:runner-about.json", "name": "/name", "version": "/version"}
}
```

- **What the declaration has to say.** `program` and `describe.file` lie in the folder the declaration is in
  (`"from": "declaration"`), and `files` names the second too, since a start shows nothing but a registered
  file. Every item of `files` of that folder matches a file of the zip. The program's own folder is not
  there yet, so `detect`, `args` and the items of other folders are judged only when a program is
  registered.
- **The two names.** The kind is `id`, the version what `describe.version` leads to: 1 to 64 of `a-z`, `0-9`
  and `._-`, not begun with `.` or `-`, not ended with `.` and no device's reserved name. Each version that
  is given out has another one; a version is compared by its numbers, and what follows a first `-` makes it
  older than the same without (`1.2.0-rc1` before `1.2.0`). Only a `-` does: write `1.2.0-rc1`, never
  `1.2.0rc1`, which is newer than `1.2.0`.
- **What runs is named.** A program, a library, a script, a `.pth` file or a zip (a host may load what it
  runs out of one, such as `_internal/base_library.zip`) the declaration names by neither `program` nor
  `files`, or takes out by `exclude`, refuses the whole attachment, by its ending or its first bytes: no
  digest of it would be registered. `host:_internal/**/*` names all of that folder. Any other file that is
  not named is placed and listed (`unnamed`).
- **The zip.** At most 512 files, all of them counted, and 256 MiB, packed and unpacked. Names are relative
  with `/`, without `..`, a drive, a character or an ending no file of this system has or a device's name;
  no links; no two entries at one place, whatever their case, and each folder written in one way
  (`_internal` and `_Internal` are refused). Entries for folders and compressed files are read as any. The `SHA256SUMS` is text, a line `<SHA-256 in
  hex>  <the zip's file name>`.

## Label and description

`label` and `describe` go into the entry (`describe.file` as its path), so that a list can say what
each runner is without the declaration at hand. No run reads them. The Lab reads the two texts
`describe` points to each time it answers, from the file as it is then; a text or a number of at most
256 bytes is shown. What cannot be read is said (`read` `false`, the text `null`, the file's failure
as `cause`) and refuses nothing.

## Refusals

Each before anything is written, `install_command_refused` with its `install_refusal`:

| `install_refusal` | |
|---|---|
| `runner_declaration_invalid` | the file does not read or is not of this format: `path`, `json_pointer` the member at fault. The entry's own shape is judged by the reader a start uses: then the pointer is empty and the cause is its `config_value_invalid` |
| `runner_file_unmatched` | nothing is where an item names a file or a folder: `path` the place looked at, `json_pointer` the item |
| `runner_files_too_many` | more than 512 files: `count`, `limit_count` |
| `runner_not_recognised` | (the second version) the folder given is not the program's: `path` the folder, `json_pointer` the item of `detect` that is not there |
| `runner_host_attachment_invalid` | (an attachment) `runner_host_problem` says why: `zip_unreadable`, `sums_missing`, `sums_mismatch` (`expected_sha256`, `actual_sha256`), `member_path`, `member_link`, `member_repeated`, `files_too_many` (`count`, `limit_count`), `bytes_too_many` (`limit_bytes`), `file_missing`, `declaration_unfit`, `about_unread`, `name_invalid` (each of the four with `json_pointer` where a member of the declaration is at fault) or `executable_unnamed` (`count`); `path` the zip, the `SHA256SUMS` or the entry below the zip |
| `runner_home_of_host` | (the second version) the folder taken for the program's own (`path`) is the one the declaration is in, lies in it or holds it, however it is written or linked; `json_pointer` `/home`. Attached by its host's folder, one program could be given to two applications, each by a host of its own. Keep the host and its declaration in a folder beside the program's, and have `home` name the program's |

A folder that cannot be listed or a file that cannot be read is the operating system's failure, with
its `path`.

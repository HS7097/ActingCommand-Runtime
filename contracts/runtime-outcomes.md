# Runtime outcomes (`runtime-outcomes`, revision 1)

Workflow #378. Every result that leaves a Runtime process, success included, carries one
registered **code** with one **category**, typed **values** under the keys of one key table,
and optionally a nested chain of **links**. The Runtime stores no explanation next to a code:
meanings live in the catalog, and the UI adds the ZH and EN sentences. Runtime English exists
only in developer log lines and `Display`.

Slice A1 (v0.12.0) delivers the contract module (`actingcommand_contract::outcome`), the
catalog files and the drift guard `tools/outcome-guard`. The surfaces below adopt the envelope
in later slices (A3 ledger, A4 IPC, A5 CLI/MCP/watchdog, A6a actingd); until a surface has
moved, it keeps its v0.11 shape.

## Envelope `actingcommand.outcome.v1`

```json
{"schema_version":"actingcommand.outcome.v1","code":"adb_install_mismatch","category":"fatal",
 "values":{"stage":"check_adb","adb_path":"F:\\Runtime\\tools\\platform-tools\\adb.exe",
   "aliases":["main"],
   "files":[{"path":"F:\\Runtime\\tools\\platform-tools\\AdbWinApi.dll","state":"unreadable"}]},
 "causes":[{"code":"foreign_os_error","category":"error","relation":"caused_by",
   "values":{"path":"F:\\Runtime\\tools\\platform-tools\\AdbWinApi.dll","os_error":5,
             "io_kind":"permission_denied","io_op":"open","raw_source":"os",
             "raw_text":"Access is denied. (os error 5)"}}]}
```

| Member | Rule |
|---|---|
| `schema_version` | top only, `actingcommand.outcome.v1` |
| `code`, `category` | always; one category per code (`success`, `info`, `warning`, `error`, `fatal`) |
| `values` | required (may be `{}`) unless `detail` is `codes`; keys and types from the catalog `keys` |
| `causes` | optional; links `{code, category, relation, values, causes?}` |
| `causes_total` | top only, present when links were cut: the full link count |
| `detail` | `codes` when data values were withheld; absent means full |

- **Readers** ignore unknown members, and keep an unknown code or relation readable as it came
  (`CodeStr`, `Relation`).
- **Relaying.** A received envelope is attached as a link, `{code, category, relation, values,
  causes?}`: it keeps its code, category, values and nested links, takes the relation the
  relaying outcome gives it, and has no `schema_version`, `detail` or `causes_total`.
- **Relations** (vocabulary `cause_relation`): `caused_by` (default), `cleanup`, `secondary`,
  `recording`, `related`, `after_commit`, `note`, `diagnostic_summary`, the 21 names the Runtime
  host passes to `with_related_failure` and the 3 `RuntimeFailureRelation` joins.
- **Bounds.** At most 32 links within depth 8, kept breadth first; at most 32 KiB per envelope
  (the emitter first empties `raw_text` from the deepest link up, then drops the deepest links);
  any cut sets `causes_total`. `raw_text` keeps at most 4096 bytes and sets `raw_text_truncated`;
  a list or records value keeps 64 items and adds `<key>_total`. Cut text goes to the
  diagnostic sink. The record form (ledger, A3) is the same body without `schema_version` and
  `detail`, always full.
- **Codes mode** (`detail: "codes"`) keeps every node's `code`, `category` and `relation`, and
  only the values whose type is `code`, `location`, `vocab:*` or a list of them. One exception:
  a denied or failed receipt keeps its top's `host_halted` in every detail mode, because the
  client's own fatal handling runs on it (Workflow #378 A4, coordinator ruling A-M1).
- **Foreign text** goes only into `raw_text` on a `foreign_*` or `panic_caught` link, verbatim,
  except a native detail's (`LifecycleNativeDetail`), which is cleaned where it is made (since
  NATIVE-DETAIL): a control character other than `\n` `\r` `\t` becomes U+FFFD, from a word of a
  secret on (one split by control characters too) the text is dropped for `[redacted]`, and it
  keeps at most 1 KiB; no other foreign text is cleaned. A child process's foreign code carries
  `exit_code` when the process exited.

## Categories and exit codes

| Category | Meaning | Exit code |
|---|---|---|
| `success` | done as asked | 0 |
| `info` | a neutral fact or state change | 0 |
| `warning` | done or continuing, but something was skipped, degraded, uncertain or caught | 0 |
| `error` | the operation failed; the Runtime, a restart or its operator can recover | 1 |
| `fatal` | the Runtime cannot return to normal operation without an external fix | 2 |

A fatal link requires a fatal top. A process exits by its top outcome's category (A6a).

## Classes

| Class | Channel | Default |
|---|---|---|
| (a) full-function client | IPC with `source: ui` | `codes` |
| (b) CLI and agents | IPC from `cli`, `adapter`, `lab`; the Lab's stdout (actingctl's until Workflow #434 LAB-7); MCP; actingd subcommand reports | `full` |

A request's `detail` (`codes` or `full`), `ACTINGCOMMAND_DETAIL` (and actingctl's `--detail` until LAB-7), and
the MCP server option override the default. Daemon `OUTCOME` lines and logs are always full.
Between Runtime modules outcomes always travel full.

## Deciding from an outcome (Workflow #469 A-3, the owner's option A on board #469; for new code)

**Decide by class or by word, never by name.** A new decision point (code that chooses what
happens next from an outcome) reads the code's `category`, its `ladder_class`, or a value of a
closed vocabulary that the outcome carries, and names no code one by one: no `==`, `.is(…)`,
`matches!`, list, table or prefix of codes. Building, relaying, recording or printing a code is
not a decision. Where neither the class nor a carried word separates the cases, the implementer
stops and asks the coordinator, with the list of codes it wanted to write and what each would
get; the answer is a new word, a new code with its own class, or a written exception that names
the slice removing it. Existing comparisons stay until a slice moves them; a configuration key
that lists codes is such a comparison and needs the same question.

## Surfaces and line formats

| Surface | Form | Slice |
|---|---|---|
| actingd lifecycle | `OUTCOME actingd: <envelope>` on stderr, written in the same `write_all` as its developer line `<INFO\|WARN\|ERROR\|FATAL> actingd: <code> <text>` | A6a |
| start refusal before the ledger opens | the same two lines; also appended to `%LOCALAPPDATA%\ActingCommand\logs\actingd-<ms>.log` when stderr is not a file or a pipe, with `install_root` once known | A6a |
| actinglab (actingctl until Workflow #434 LAB-7) | with `--json`, exactly one stdout JSON line per exit, `{…result, "outcome": …}` or `{"outcome": …}`, before any stderr text; the Lab's MCP server prints none | A5 |
| check-config | `actingcommand.actingd.check-config.v2`, `{schema_version, outcome, report?}` | A6a |
| watchdog | `actingcommand.watchdog.report.v2`, `{outcome, attention: [outcome…], …}` | A5 |
| IPC | request v4 `detail`; receipt v2 `outcome` on every receipt | A4 |
| MCP tool error | `{class, outcome}`; JSON-RPC transport errors put the code's spelling in `error.message` and `{outcome}` in `error.data` | A5 |
| ledger | `outcome` member of result-bearing payloads, `severity` = category | A3 |
| developer text | `DIAG <program>:` lines from the diagnostic sink; never an interface | A6a |

## Catalog files

| File | Holds |
|---|---|
| `contracts/outcome-codes/catalog.json` | the header: `schema_version` `actingcommand.outcome-codes.v1`, `keys`, `vocabularies`, `domains`, `fragments` |
| `contracts/outcome-codes/<owner>.json` | one owner's `codes` and `locations` (`{owner, codes, locations}`) |
| (merged catalog, not committed) | the header and every fragment merged into one document, the one every reader uses: the contract crate's `build.rs` generates it into its `OUT_DIR` and embeds it, and `outcome-guard merge` prints the same text (Workflow #420 S2) |
| `contracts/outcome-codes/released/<version>.json` | per-release release file in the compact form, written by the release PR with `ci/outcome_release.py` (`0.12.0.json` first, #378 A8b; compact since #420 S3) |

- **`fragments`** maps each owner to its workspace member (`"runtime-host": "crates/runtime-host"`).
  Every workspace member has exactly one owner; an owner's fragment file exists once it
  registers an entry. Owner names are the package names without `actingcommand-`.
- **`domains`** maps a prefix (ending in `_`) to its owners; an entry's longest matching prefix
  decides. `setup_` and `console_` belong to the UI (`ui`); `foreign_` and `panic_` to the
  contract crate.
- **`keys`**: `{type, description, fields?, relative?}`. Types: `code`, `location`, `vocab:<name>`,
  `token`, `name`, `id`, `path`, `pointer`, `url`, `integer`, `duration_ms`, `unix_ms`,
  `boolean`, `hash`, `commit`, `version`, `json` (Workflow #463 V2 fix round 1, Runtime 0.12.61:
  the compact JSON text of a value, at most 1024 bytes, no control character; `value_json`),
  `evidence` (`raw_text` only), `list<T>` (T a scalar or
  vocabulary) and `records` (flat; `fields` maps each field, itself a key, to `required` or
  `optional`). Keys are append-only: a key is never renamed, retyped or reused. Keys named
  `setup_*` or `console_*` belong to the UI's own table.
- **`vocabularies`**: `{description, tokens: {token: {description, category?}}, source?, review?}`.
  `source` `{file, enum}` names the Rust enum the tokens must equal; every `event_type` token has
  a category. Within a ledger revision an event type's category is frozen: a record without an
  outcome stores it as its severity, so recategorising a token needs a ledger revision bump.
- **Code entry**: `category`, `ladder_class`, `owner`, `layer`, `uncertain`, `values`
  (`key: required|optional`), `review` (`pending`|`settled`), `status` (`active`|`retired`),
  `since`, `description`, `common_causes`, `handling` (`TBD` while pending), and `retired_in`,
  `replaced_by` once retired. A location entry has `owner`, `layer`, `review`, `status`, `since`,
  `description`.
- **`ladder_class`** (Workflow #387 D1a): how the recovery ladder's trigger matching reads the
  code. Every code entry, retired ones included, names exactly one token of the vocabulary
  `ladder_class`; a `stability_warning` code is of category `warning` or `error`. The class does
  not decide whether a code starts the ladder; the ladder's configuration does, by class or by
  code. Once settled, the class never changes (G9). The class is the first row, in this order,
  whose rule the code meets:

  | # | `ladder_class` | Rule |
  |---|---|---|
  | 1 | `planned_stop` | a person, a rule or the pack's design stopped the run on purpose |
  | 2 | `budget_or_permission` | the work lacked time, samples, attempts, quota or permission |
  | 3 | `declaration_error` | a pack, a binding or a configuration the work uses is itself wrong or incompatible; decided without looking at the screen, the same on every run |
  | 4 | `pack_logic_mismatch` | the screen or the flow differs from what the pack declares; known only by looking at the screen |
  | 5 | `environment_fault` | a device, a backend, ADB, the emulator or the vision provider could not open or failed, and the work ended because of it |
  | 6 | `stability_warning` | a device, connection, capture or input anomaly on one instance that the Runtime retried or survived (category `warning` or `error`) |
  | 7 | `none` | a success or an info, a Runtime-internal invariant, a refused request or contract value, a client error or a configuration error |

  Rows 1-6 describe how work on an instance (a run, its preparation, its device) ended or
  degraded. A code of a process start or a command line, a client or MCP call, the Runtime's own
  configuration or a refused contract value is row 7, whatever its words; a pack, binding or
  configuration that a run uses and finds wrong is row 3. Rows 3 and 4 part at the screen: a
  condition decided from the declarations alone is row 3, one that needs the screen is row 4.
  A receipt or projection code takes the class of the outcome it projects: `recognition_failed`
  is `pack_logic_mismatch`, `capture_failed` is `environment_fault`.
- **Release files** (compact since Workflow #420 S3): `{schema_version:
  "actingcommand.outcome-codes.release.v2", release, codes: {name: {category, ladder_class,
  review, status, values: {key: {type, required}}}}, locations: {name: {review, status}}}`, one
  entry per line, in name order. An entry's signature is these members; `type` is the key's type
  in the key table and `required` whether the entry requires the key. A release file holds only
  the entries its release binds, the settled and the retired ones, and of those only the ones
  whose signature no earlier release file holds; a release that changed none has a file with
  empty `codes` and `locations`. Together the release files hold every signature any release
  bound, so G9 checking each file is G9 checking each release's full snapshot. The release PR
  writes `X.Y.Z.json` with `py -3 -I -B ci/outcome_release.py X.Y.Z`, from the header and the
  fragments, and nothing edits it afterwards; G9 holds every later catalog to the signatures,
  and G10 stops a release whose file is missing. A release candidate `X.Y.Z-rc.N` has no file
  of its own.

### The merged catalog is generated, not committed (Workflow #420 S2)

A code change edits only the header and the owner fragments; nothing regenerates, downloads or
commits a merged file. The contract crate's `build.rs` merges the fragments with the guard's own
loader (`tools/outcome-guard/src/catalog.rs`) into its `OUT_DIR` at every build, and a header or
fragment that does not load fails the build with every error. So a pull request that changes
codes is green on its first push, and two pull requests that change different fragments never
meet in one file. After a rebase or merge from `main`, keep both sides' entries in the fragments
and the header. `contracts/outcome-codes.json` is no longer tracked: a branch that still carries
it deletes it when it merges `main` (accept the deletion) and keeps only its fragment changes.

### Reading the catalog: `actingledger codes`

`actingledger codes [--code <code>] [--json | --markdown]` (#378 A8b) prints the codes of the
catalog its build embeds, offline: it takes no `--state-root` and reads no ledger. Every form
lists the codes in name order, or only the code `--code` names.

| Form | Output |
|---|---|
| (default) | one line per code, tab-separated: code, `category`, `ladder_class`, `review`, `status`, `description` (each on one line) |
| `--markdown` | the line ``Outcome catalog SHA-256 `<hex>`.``, an empty line, then a table of the same columns, the code in backticks and a pipe in a cell escaped with a backslash |
| `--json` | one line `{schema_version: "actingcommand.actingledger.codes.v1", catalog_sha256, codes: {name: entry}}`, each entry as the catalog holds it |

`catalog_sha256` is the SHA-256 of the embedded merged catalog (the text `outcome-guard merge`
prints for the same fragments), the content half
of the catalog's version; the Runtime release is the other half and lives only in the release
tag, so no binary prints it. A code the catalog does not list is `outcome_code_unknown`, and a
catalog that does not parse, has no codes table or holds an entry without one of the row's text
members is `outcome_catalog_unreadable` (both at `read_outcome_catalog`, the codes the Lab's
`codes` answers with too); a usage error is `invalid_arguments` at `parse_arguments`. Each prints
`actingledger: <code> during <location>: <text>` on stderr and exits 1, like every
actingledger failure. The Lab's `codes` (MCP `ac_codes`; #389 MCP-14) reads the same
catalog as pages for agents.

### The index (Workflow #439 CODES-IX)

[`contracts/outcome-codes/index/`](outcome-codes/index/README.md) shows a person who reads the
repository what the catalog holds: its `README.md` counts the codes by status, the active codes by
category, by text (`common_causes` and `handling` both written, or `TBD` or empty) and by review,
and the same per owner, with a link to each owner's file; `<owner>.md`, one per owner fragment,
lists the fragment's codes sorted by code, each with its category, ladder class, `since`, status
(with `replaced_by` where a retired code names one), review, text (`written` or `TBD`) and its
description's first sentence, cut at a space within 160 characters. `ci/outcome_codes_index.py`
generates it from the header and the fragments, which it reads with `ci/outcome_release.py`'s
`owner_fragments`; nobody edits it by hand, and it holds nothing that changes without the catalog
(no time, no commit). Unlike the merged catalog it is committed: a pull request that changes a
fragment regenerates it (`py -3 -I -B ci/outcome_codes_index.py` from the workspace root), and the
`rust` check runs the script with `--check`, which fails naming the first file of the committed
index that differs; two such pull requests meet in `README.md`, so the later one regenerates the
index after it merges `main`. The index lists codes, not locations, and is no interface:
`actingledger codes` and the Lab's `codes` (MCP `ac_codes`) stay the lookups of one code.

## Drift guard `tools/outcome-guard`

A source scanner that links no workspace crate; its tests run in `cargo test --workspace`.
Crate roots come from each manifest (`[lib]`, `[[bin]]`) and Cargo's defaults; the module tree
is walked from them. Code under `#[cfg(test)]` or `#[cfg(all(test, ...))]`, `#[test]` functions
and files reached only through them are skipped; any other predicate, `not(test)` included, is
scanned. An unparsable registry macro fails G1.

| Check | Fails on | On since |
|---|---|---|
| G1 | a registry entry (`outcome_codes!`, `outcome_locations!`) missing from the fragments, or of another owner, category or ladder class, or retired; an active fragment entry with no registry entry; a spelling registered twice | A1; ladder class #387 D1a |
| G2 | a string-typed field or parameter named `code`, `*_code`, `reason`, `*_reason`, `failure`, `operation`, `*_operation`, `stage`, `*_stage`, `boundary`; a `Result` whose error is a string; a getter `code`, `*_code`, `reason`, `*_reason`, `key`, `operation`, `stage` returning a string. A tuple, array or slice holding a string type counts. A non-test `include!` is reported too, since the guard cannot see the included source | A2a-A2e, member by member |
| G3 | a `json!` key `code`, `*_code`, `reason`, `*_reason`, `category`, `operation`, `*_operation`, `stage`, `*_stage`, `boundary` | A2a-A2e |
| G4 | `From<String>`/`FromStr`/a string constructor for `Code`, `Location`, `CodeStr`, or a registry constructor, outside the outcome module | A2a-A2e |
| G5 | a non-test string literal equal to a registered code or location outside its registry | A2a-A2e |
| G6 | persisted prose fields in contract types | A3 |
| G7 | `outcome_keys!` differs from the catalog `keys`; a vocabulary enum (`outcome_vocabulary!` or a `source` enum) differs from its catalog vocabulary | A1 |
| G8 | an entry since 0.12.0 that breaks `^[a-z][a-z0-9]*(_[a-z0-9]+)+$` (3-64 bytes); a prefix outside its owners; a reserved prefix | A1 |
| G9 | the header and fragments do not parse or merge (a spelling registered twice included); a released settled entry missing or changed (category, ladder class, key types, required set); a released retired entry active again. Read from the fragments and the compact release files only: no merged file is committed or compared (#420 S2, S3) | A1; ladder class #387 D1a; #420 S2 |
| G10 | a settled entry without text (`description`, and for a code `common_causes` and `handling`, empty or `TBD`); at a release `X.Y.Z`, no release file `released/X.Y.Z.json`, or, from v0.13.0 on, a pending entry (a final of the 0.12 series may carry pending entries; coordinator decision of 2026-10-19); at a release candidate `X.Y.Z-rc.N` of any version, a pending entry; an entry is a code, a location or, since 0.12.205, a vocabulary whose `review` is `pending` (one without a `review` is not pending) | A8b; boundary v0.13.0 (2026-10-19); candidates and vocabularies since 0.12.205 |

Loading the catalog, which every check does first, refuses a code entry without a
`ladder_class`, with a class that is not a token of the vocabulary `ladder_class`, or a
`stability_warning` code of another category than `warning` or `error` (#387 D1a).

The G2-G5 allow list (`ALLOW_LIST` in the guard) starts with every workspace member, one reason
each; each A2 part removes the members it converts. Standing entries, kept after B6: wire
decoders, MCP's JSON-RPC `error_response`, `tools/actinglab-architecture`,
`tools/outcome-guard`, and G5 for the configuration manifest's subsystem names (vocabulary
tokens; `runtime_fact_snapshot` equals a runtime-client location).

An entry names a whole member (`item: None`), or one item of one file: a function, which covers
the findings inside it and in its signature, or a struct or variant field, named `Type.field` or
`Enum::Variant.field`, which covers only that field's G2 finding. A method is named by its impl's
self type, `Type::method` (also inside `impl Trait for Type`), or by its trait, `Trait::method`,
so an entry allows exactly one function; a free or nested function keeps its bare name. A
channel that a converted member cannot type yet, because another owner's code fills it or a
later slice replaces it, stays a string behind such an item entry (a bridge); its reason names
the slice that removes it.

## Rust API (`actingcommand_contract::outcome`)

- One registry per owning crate, in `src/codes.rs`:
  `outcome_codes! { pub enum HostCode { InstanceDiscoveryUnavailable => "instance_discovery_unavailable": error / environment_fault } }`
  (category, then the ladder class after `/`)
  and `outcome_locations! { pub enum HostLocation { DiscoverInstances => "discover_instances" } }`.
  They generate `ALL`, `as_str`, `category` and `ladder_class` (a `LadderClass`) or `location`,
  and `From` into `Code` or `Location`, which nothing else can build. `outcome_vocabulary!`
  declares a vocabulary enum. Attributes on the enum and its variants, serde attributes included,
  pass through unchanged.
- `Outcome::new(code)` with one typed setter per key (`.path(p)`, `.stage(location)`,
  `.io_kind(kind)`, …), `.caused_by(link)`, `.link(relation, link)`, `Outcome::from_io_error`,
  and `.envelope(Detail::Codes | Detail::Full)`. A vocabulary key accepts only tokens of its
  own vocabulary (checked at compile time). `Outcome` keeps its fields behind one box, and its
  equality ignores whether it was received.
- `Outcome::from_io_error` is only for an error the OS or std raised. An `io::Error` the
  Runtime builds itself (`io::Error::new` or `other` with its own text) gets its own registered
  code.
- Debug and test builds check each emitted outcome against the embedded catalog: required keys,
  only declared keys, record fields, the category, and the fatal-link rule (not for a received
  outcome). They read the committed merged file the build embeds, so a fragment change is seen
  once its regenerated merged file is committed.
- `install_diagnostic_sink` (once per binary) and `diagnostic(&outcome, text)`; the contract
  crate never writes to stderr itself.
- `catalog()` returns the embedded merged file; `catalog_json()` parses it once and shares the
  parsed document with every reader.

## Failure scope (Workflow #419, ISO-M; Runtime 0.12.12)

Alice (#419): one emulator's fault must not stop the whole ActingCommand. Every failure the
Runtime host meets has exactly one **scope**, and only a `Global` failure may stop the Runtime.
The frozen model is `rd-1024/iso-design/model.md` (ISO-M) §5 and §6; ISO-1 builds the
mechanism, and the later ISO slices move their paths onto it.

| Scope | Means | At a boundary |
|---|---|---|
| `Global` | the Runtime as a whole cannot run normally | latches the Runtime (its fatal state; actingd then closes) |
| `Instance(i)` | the failure originates in, or concerns only, instance `i` | fences `i` (Workflow #403: one `runtime.failed` record of `instance_resources_fenced` caused by the failure when it is newly fenced, its policy availability withheld, then the ladder or a person); the work ends with the fence's non-fatal failure; every other instance goes on |
| `Operation` | one request or operation failed and its instance is sound | only that operation fails, with its own code |

**The scope rule** (`RuntimeHostError::scope_at`; R0.1-R0.4):
- The constructor carries the scope, and the wrappers (`into_fatal`, the request poisons,
  `with_caused_by`) keep it. `instance_fault(code, operation, runtime_code, instance)` builds a
  failure that leaves its instance's state unknown: it is severe for its own work (a fatal
  projection) and `Instance` of that instance. `instance_scoped()` tags an existing failure as
  one instance's; without an instance of its own it takes the boundary's.
- A failure tagged as one instance's stays `Global` when its code is on the Global list below,
  or when neither it nor its boundary names an instance.
- An **untagged** failure is `Global` when it is fatal and `Operation` otherwise. This is the
  fail-safe default: a path no slice has classified keeps halting as before. A contained run's
  checks of its own account are classified (Runtime 0.12.149, "A breach of one run's own account"
  below): they fail only their run.
- A failure joined with a `Global` failure (B7, `with_complete_failure`) is `Global`.
- `halts_runtime()` is `scope() == Global`. `is_fatal()` and the projection's `fatal` say only
  how severe the failure is for the work that met it (`failure_severe`, the ladder).

**One decision point** (`contain_failure(error, boundary_instance)` in
`crates/runtime-host/src/host/failure_scope.rs`; R0.5-R0.7): `Global` latches, `Instance` fences,
`Operation` fails the operation. A fence that fails (its ledger record) latches the fence's
failure, and an `Instance` failure that no registered instance owns latches as itself:
containment never fails silently.

**The five boundaries** that call it (R0.5):

| Boundary | Where | Since |
|---|---|---|
| the request door, also the direct run's boundary: a failure that would poison the Runtime is contained against the request's instance (its lease token's, else the registered instance of its alias) | `host/requests.rs`, `process_request_at_door` | ISO-1 |
| the scheduled run and the host package run | `host.rs`, `startup_package.rs` | ISO-2 |
| the instance worker: a payload's error, against the payload's own instance (its key's; its lease's for a policy run); a panic that left that instance's own locks poisoned, and a second panic, fence it (below) | `host/host_claims.rs`, `instance_worker_loop` | #503 ISO-A (Runtime 0.12.102; planned as ISO-3) |
| each per-instance step of a shared loop | the sweep, pump, fence and monitor loops | ISO-4a |
| actingd's policy driver, per intent (through `halts_runtime()`) | `apps/actingd/src/main.rs` | ISO-6 |

**Receipts** (#411 A54, §5.4): a denied or failed receipt says `host_halted: true` only when the
Runtime latched (it holds a fatal state when the receipt is written); how severe the failure
was for its request does not make it say so. A failure that latched nothing (a read-only
observe whose capture failed, an IPC input or safe reset whose backend failed, a contained
`Instance` failure) answers `host_halted: false`, with its own `runtime_code`. On a host that
latched, a receipt is as before. A direct contained run's failed receipt keeps its failure's
severity as `host_halted`: the client reads it to know whether the run kept its OCR fields
report, which the host aborts for a fatal failure. Since ISO-2 a capture of the instance's dead
session (ISO-M row A01) and a failed geometry read (A03) fail the run non-fatally; a fatal
input failure (E02) keeps its severity and latches nothing. Since Runtime 0.12.27 (ISO-5a; W2-E
review, question 4) a kernel refusal that fails only its operation (a refused frame commit or
resolve, and an input that met its session closing, its endpoint changed or its frame no longer
committed) answers `runtime_code` `backend_operation_failed` where it said the catch-all
`runtime_halted`; a code `execution` maps itself (`capture_failed`, ...) keeps its mapping, and
a refusal that stays Global keeps `runtime_halted`.

**A recovery ladder's renewals**: the ladder asks for no renewal shorter or longer than the
scheduler takes ([emulator-control.md](emulator-control.md), "Rungs"). One the scheduler refuses
all the same, those within the emulator restart's Stop and Start included, is `Operation`, also
with a code of the Global list below (`invalid_scheduler_config`, `lease_expiry_overflow`): it
fails the ladder's step and latches nothing. A failure of the renewal's own records (the ledger),
of a clock or of a shared lock stays `Global`.

**Device and kernel failures** (ISO-2, Runtime 0.12.13; R1, R2): a failure of the execution
kernel (the device, its session, its capture and input backends) concerns only the session's
instance: `RuntimeHostError::execution` tags it `Instance`, of the instance it names, else of
its boundary's, and keeps the kernel's code and severity. A kernel code on the Global list below
(the session registry, an OS thread) stays `Global`. So:
- a scheduled run, a host package run (a startup package, a ladder rung), a handset's link
  step and an emulator control whose failure would stop the Runtime fence that instance
  instead, and fail with the fence's non-fatal failure; actingd's driver goes on with the
  other instances;
- a run's capture that met its instance's dead, closing or changed session fails only the run,
  as a capture failure (the failure's close retired the session, and the next capture opens a
  fresh one); a geometry read that failed with its resources confirmed fails the run as
  `contained_task_geometry_unavailable`; a frame commit or resolve the session refused fails
  only its run, observe or Lab operation;
- every fatal failure of the instance's own application command fences the instance (#411 A46,
  widened to every kernel code);
- a retained session's close before an emulator control, a pause or a handset's link loss, and
  a session close at a lease end, that failed with its resources confirmed holds nothing: its
  failure is recorded and the work goes on. An unconfirmed close fences the instance (#403).
- a session close refused before it began for a reason of the instance's own key fences that
  instance as an unconfirmed close does, and the Runtime goes on (Runtime 0.12.60): at a
  lease's expiry, the refusal by the lapsed lease (`lease_expired`; #411 A64 for a run's lease in
  its end phase, Workflow #458 for every other lease), the same refusal met before the lease
  sweep meets it at a client's disconnect, at a backend failure's lease end and in a failed
  input's clean-up (Workflow #461, Runtime 0.12.66), and at a failed run's hand-over of its key
  to its ladder, at a pre-emption's hand-over or end of the lease, in an application command's
  preparation, in a backend switch and in a member switch (Workflow #475, Runtime 0.12.67), in a
  connection preparation's close under a held key, in an emulator control's close of the retained
  session under its own key and in an explicit release whose close meets the lease lapsed after
  its validation (#503 HALT-1, Runtime 0.12.87; each answers `lease_expired` of its own, not
  fatal), and after a capture failure, its close
  lease refused by the takeover cooldown, a queued claim the routine gate holds back or a lapsed
  lease (Workflow #456; [read-session-resource-close.md](read-session-resource-close.md)). A
  failure of the Runtime itself in those paths (a record, a lock, the owner's journal) stays
  `Global`.

Since Runtime 0.12.26 (W2-C; ISO-M rows A01, A05, E13-E15) the codes of a closing or changed
session (`execution_session_close_in_progress`, `execution_instance_identity_mismatch`) and of a
refused frame commit or resolve (`input_frame_capture_mismatch`, `input_frame_not_committed`,
`input_frame_session_missing`) are not on the policy's always-severe list
(`is_severe_policy_failure`): a scheduled run that fails with one at its capture or at a frame
commit or resolve is an ordinary failure toward its task's failure pause. Since Runtime 0.12.26
(W2-E; ISO-M rows E13, A05) the same holds at an input: an input whose kernel failure is
`execution_session_close_in_progress`, `execution_instance_identity_mismatch` or
`input_frame_not_committed` (the Nemu input's frame no longer committed) fails only that
input, non-fatal (`failure_severe` false), with the kernel's code, and keeps the failure's
context, so a close merged into it is still recorded; an unconfirmed close and a code on the
Global list keep their severity. Every other kernel failure of an input keeps the kernel's
severity: a device or backend fault (E02), and the five session-death codes until an input's
deaths are counted as a capture's are. An application command that meets a closing or changed
session still fences its instance (#411 A46 widened, ISO-M row C01).

**ISO-2b** (Runtime 0.12.25; R1, outcome-code spec §7 amendment 10-24):
- **A session that dies twice in a row holds its instance.** A capture (a run's, an observe's, a
  Lab operation's) that meets its instance's session dead (`execution_session_panicked`,
  `execution_session_state_poisoned`, `execution_session_closed`,
  `execution_session_unavailable`, `execution_session_response_lost`) fails only its work and
  retires the session, as above. When no capture of that instance succeeded since its previous
  such death, the instance is fenced at once (`contain_failure`, whatever the work's boundary):
  the work ends with the fence's non-fatal failure, the capture's own record kept, and every
  other instance goes on. The fence ends the count; after the instance's recovery its next
  death is a first one again. A session death that an input meets is not counted. The
  monitor's probe neither counts a death nor clears the count; that is left to ISO-4a. A
  session-death code is not on the policy's always-severe list (`is_severe_policy_failure`), so
  a scheduled run's first death is an ordinary failure toward its task's failure pause.
- **Operation invariants fail only the operation.** A capture sequence whose result cannot be
  formed (`capture_sequence_result_invalid`, `capture_sequence_terminal_missing`), an observe
  whose observation cannot be formed from its frame (`readonly_observation_invalid`) and a Lab
  declared operation whose own state broke (`contained_task_effect_invalid`,
  `contained_task_state_invalid`, `contained_task_effect_frame_identity_mismatch`) fail their
  request or operation, non-fatal (`capture_failed`, resp. `backend_operation_failed`); the Lab
  operation's record is written. Nothing is fenced (ISO-M rows E45, E48). Since 0.12.55
  (Workflow #428 DIAG-SI) `contained_task_state_invalid` names its kind in `state_problem`
  (`no_move_from_page`, `transition_refused`, `runtime_invariant`, `held_state_unusable`), a
  token kept in codes mode; a Lab declared operation's own state is `runtime_invariant`.
- **A Nemu input stopped by its check names why** (ISO-M row E08). The device's input check
  (`InputOperationCheck`) answers an input that the work admitting it ended with the stop
  (`DeviceError::input_check_stopped`: its deadline, its lease, its cancellation), not a device
  failure, and the kernel's failure carries it. Unless the stop left the contact unconfirmed
  (#403 fences then) or the failure carries a second one (a session close that failed with its
  resources confirmed: the kernel's failure stays, so that close is recorded too), the input
  fails only its operation with that work's own code: the run's
  `contained_task_deadline_exceeded`, `contained_task_cancelled` or `contained_task_paused` (so
  the run ends as on its own deadline or cancel), or the lease's refusal (`lease_expired`,
  `lease_missing`, ...). The input's own command timeout, the clock, the scheduler's own failures
  and a close's check stay the device's failure, as before.

### A breach of one run's own account

RUN-SCOPE (Runtime 0.12.149; the owner's rule that an error of one instance or one run fails only
that run or holds only that instance). The Lab operation's invariants above fail only the operation;
a contained run's do now too, on the run's path (`host/contained_task.rs`):

- **Which checks.** The host's checks of what one run's kernel sent it (the order, pairing,
  identity, count and size of the run's records: a step's start and end, a seed or a record of a
  step that is not open, a recognition's start and end, a frame's completion with no frame, an
  effect on another frame, the hand-over of readings, adjustments and lists, the post-admission
  OCR and stability records, the capture summary's counts, frames, pins and phase, the step index,
  an input no input could be, `Finalizing` while a step is open) and of the host's own state of
  that run (its control's deadline, ladder source and package, a cancellation its control does
  not hold, its seeds, its identifiers' text, a host package run's request and key, a deadline out
  of reach) are an operation's: a failed one is a **breach of that run's own account**, with its
  own code (its catalog entry says which). They were untagged fatal failures until 0.12.149 and
  stopped the whole Runtime.
- **How the run ends.** Only that run ends, with that code, not severe (`failure_severe` false, no
  instance fenced): its failure terminal is written and its lease ended as for any failure of a
  run in its course; a policy run settles as an ordinary failure. Its failed terminal is handed to
  no recovery ladder, whatever `recovery_ladder.triggers` lists (a code or a code prefix that
  matches the breach's code included): the run takes it off its own control once it is written,
  as it does a boundary terminal's, so its lease end finds no trigger. A breach met before the run
  executes refuses the run with no terminal, as its other refusals before it do. A
  breach met in the run's end work (its capture summary, its readings' publication) writes the
  failed terminal it can; one in a failure diagnostic of a run that already fails is dropped with
  that diagnostic, and the run keeps its own failure. A run-ending select record that its own
  check refuses is not written, and the run keeps its own failure.
- **Nothing more of the run.** The run keeps its first breach. Every later request of its kernel
  (a capture, an input, a seed, a record, a check, its layers' requests) and every record its
  layers write is answered with that failure before anything reaches the device or the ledger; a
  kernel that took the failure and went on (a linear step's closing decision passes such a failure
  on now) meets it again. Whatever the kernel returns then, a success included, the run ends failed
  with its first breach; a success whose `Finalizing` did not announce it is a breach too.
- **Told once.** One warning `contained_task_breach_contained` per breach of a run, a
  `runtime.failed` record under the run's links, handed to the daemon's log too: the breach's code
  (`failure_code`), its `operation`, the instance's `alias` and the run's `request_id`. The run's
  terminal keeps the breach's own code. A warning the ledger refuses is that refusal, the Runtime's
  failure: from then on it, not the breach, answers every later request of the run and is the
  run's end, which writes no terminal and stops the Runtime as any refused record does. The same
  warning also tells of a run whose lease was gone when its end began and of a scheduled run whose
  context does not match it (the two items below); neither writes a terminal. So a run tells it at
  most twice: once for its first breach, and once more when its lease is then gone at its end.
- **A lease gone before the run's end** (LEASE-GONE). The sweep leaves a running run's lapsed
  lease to it until the run's host deadline plus `host_claims.run_end_grace_ms`, and every end of
  a run whose lease the scheduler still holds enters its end phase
  ([runtime-config.md](runtime-config.md), "LEASE-GONE"). A run whose lease is gone when its end
  begins, a shutdown asked or not, writes no terminal and nothing that needs the lease, and ends
  with the scheduler's refusal (`lease_missing`, `lease_mismatch`), not severe; a policy run
  settles as a run without a terminal. It is told with the same warning, its `failure_code` the
  lease's code and its `operation` `read_task_lease_connection`, besides any breach the run told
  before. A run whose failure poisons and that ended at its deadline is not one run's: with its
  lease gone it ends with that failure, the lease's refusal joined to it, and tells nothing.
- **A record the ledger's content check refuses** (REC-CONTENT). These records of the run's path
  leave through one exit: its steps' and recognitions' facts and records, its captures' records
  (requested, completed, failed), its geometry, the entry facts of its layers (navigation, shared
  interrupts, prerequisite gates). The exit drafts each and runs the ledger's content check on it
  once, under the fact write gate as before, and hands the draft that passed to the write
  unchanged: a record that passes is written as it was, in the same order and with the same
  sequence. A draft the check refuses for what the record itself holds is a breach of the run,
  with the check's own code (`invalid_task_*`, ...) and the record's operation (most often
  `run_contained_task`); nothing of it is written. Since 0.12.200 a recognition refused for one of
  its targets (`invalid_task_recognition_targets`) names it in the run's receipt and terminal:
  `target_id`, its region as `box_x`, `box_y`, `box_width` and `box_height`, and the frame's size,
  `frame_width` and `frame_height`. A draft refused for what is not the record's
  content (`fingerprinter_failed`, `invalid_fingerprint`, the artifact store's issue and
  verification codes, a query's filter codes, `policy_runtime_budget_exceeded`, and
  `invalid_timestamp` of a clock that gave 0) stays the Runtime's. A pair whose first record was
  written and whose second was refused (a recognition's start or end, a step's end) keeps the
  first in the ledger, followed by the run's failed terminal, as for any run that failed on its
  way; nothing compensates it. A scheduled run that breaches so after its entry check and before
  its main package began fails at its entry ([policy-suspension.md](policy-suspension.md), "A
  failure at the entry"), where only a code of class `pack_logic_mismatch` blocks the instance: a
  content check's code (class `none`) is settled as before and blocks nothing.
- **Refused, and the run keeps its own failure.** A record of a run that already fails is dropped
  when the check refuses it, and the refusal is told once with the warning above; the run ends
  with its own failure, its terminal's code and the recovery that failure starts unchanged: a
  linear failure's detail, recorded after the run's terminal, and the geometry recheck after a
  kernel's failure. The dropped detail's failure goes on without that detail and marked recorded
  by the run's terminal, so a scheduled run's failure record, its settlement and a cleanup joined
  to it do not meet the refused text again; a failure after the detail's record was written (the
  fact store's synchronization) is the Runtime's, whatever its code. A capture failure that
  poisons, or that is its session's second death, keeps its own end (the Runtime's, or its instance
  fenced) without its record; the breach is only told, and the failure goes on without its device
  text (its native detail). What else of the device such a failure holds (its outcome, its
  diagnostic detail, its causes' own texts) can still be refused in a later record of it (its fence
  record, a scheduled run's failure record), which stops the Runtime. A cause's native detail among
  them is cleaned where it is made (since NATIVE-DETAIL), so it is no longer refused for a control
  character or a word of a secret, only for what else the check refuses.
- **Not through that exit, and why.** The input's intents (their values are the kernel's action
  and the display map's, and the map's send checked the point against the device's frame first);
  a package's refused resource declaration (`resource_declaration_rejected`, the package's
  declaration, not the screen or the device); the lifecycle record of a run-ending select record
  (its own check ran first). The capture backend's open observations and a capture failure's
  observations, and the lifecycle records after a capture failure and after a failed geometry
  read, carry the device's own text, which is cleaned where its native detail is made (since
  NATIVE-DETAIL): a control character in it becomes U+FFFD, and from a word of a secret
  (`authorization:`, `token:`, ...) on it is dropped for `[redacted]`, so neither has these records
  refused any more. What else the check refuses in them has them refused, which stops the Runtime.
  Still the Runtime's: the run's terminal and capture
  summary (and the summary built again at the terminal), the breach warning itself, an artifact's
  own record (`artifact_event_sanitize_failed`), the ledger's own rules of a run (one
  `task.operation_capped` per run, `task.effect_refused` after its `task.effect_completed`), which
  it answers as a failed write, and the check of what the fact store writes after the record.
- **A scheduling context that does not match its run** (CTX). The checks of a policy run's
  context against the run (`policy_run_request_invalid`, `policy_run_identity_mismatch`, among them
  the package path its procedure's binding locates, `policy_run_lease_instance_mismatch`,
  `policy_task_request_invalid`, `policy_run_execution_identity_mismatch`) refuse only that run,
  before any device read or write, with their own code, not severe and with no terminal: its
  settlement releases the dispatch's lease and records a `recoverable` failure, as for its other
  refusals before it executes. Each is told with the same warning.
- **What stays the Runtime's.** The ledger: a record whose write failed or that cannot be read
  (a record the content check refused before its write is the run's breach, above). Identifier
  issuance, the clocks, a lock every instance shares, the configuration, frames and diagnostics
  written to disk, the fact store, the kernel's session table, and a device child not confirmed
  closed with no instance to fence, on the same path as anywhere. The policy's own validation of a
  scheduling context against its dispatch and catalog, a lease gone at the terminal of a run that
  entered no end phase (one whose failure poisons and that did not end at its deadline) or after
  its end phase began while a shutdown is asked, and two terminals or two summaries of one run in
  the ledger keep halting until their own slices. A run-ending select
  record whose write the ledger refused, or whose failure record it refused, stops the Runtime
  with that record's own failure, also when the kernel returned no failure;
  `contained_task_selection_record_unreturned` only ends its run.

**A lock of one instance alone** that guards no data (its device's admission guard, its
queue-order lock; R8; each a `Mutex<()>`): when a panic of a payload on the instance's worker left
one poisoned, the worker's root clears the poison and fences the instance with
`instance_lock_poisoned` (error, ladder class `none`), an `Instance` failure of that instance
(#503 ISO-A, below). `lock_instance` clears and fails the same way at a site that takes such a
lock; the sites still take them through the shared `lock` (their conversion is a later slice), so
a touch of the lock in the moment between the unwind and the worker's clear still answers
`runtime_state_poisoned`. A poisoned lock that every instance shares stays `Global`
(`runtime_state_poisoned`).

**The instance worker** (#503 ISO-A, Runtime 0.12.102; the owner's rule of 10-24: a fault of one
instance stops only that instance). The worker of a device runs its payloads one at a time (a host
claim's work, a handed scheduled run) and is their boundary:
- *A payload that ends with an error* goes to `contain_failure` with the payload's own instance
  and the links its panic would be recorded under. `Global`: the Runtime latches, as before, and
  the worker ends. `Instance`: the instance is fenced, and the fence's own record says so.
  `Operation`: one `runtime.failed` record of the error's own code (stage `operation_cleanup`;
  none more when the payload's own path recorded it). The classification is the scope rule's
  above; nothing new decides it. Then what a panic ends for the payload's kind is ended the same
  way: a scheduled run's lane is ended and the driver told the run was dropped (its registration
  left for the reconciliation, as after a panic); a probe of an unavailable instance ends its
  probes and tells a person with `instance_unavailable_awaiting_person` whose `failure_code` is the
  error's own code; a recovery ladder that an entry block waits for is noted ended by its worker's
  contained error (`entry_recovery_end` `worker_failed`, fix round 1: one cause, one word, so the
  record no longer says the worker panicked), which decides as `worker_panicked` does: nothing
  climbs again in that block, a person is told, and the error's own record names it. A payload
  that ended with an error is a finished payload. The worker goes on.
- *A panic*: first of all, before any record, the poison is cleared on the payload's instance's
  two locks above, without waiting for either. Then the panic's ends and its `panic_caught` record
  (thread, boundary, raw text), as before; the payload is dropped, not retried, and its key lapses
  at its TTL. When either lock was poisoned the instance is then fenced, its fence caused by
  `instance_lock_poisoned`. A panic before any lock (nothing poisoned) records only `panic_caught`.
- *A second panic* before the rebuilt worker finished a payload fences the payload's instance,
  the fence caused by that panic's `panic_caught` (with its values), instead of latching
  `runtime_restart_required` for the whole Runtime (until 0.12.101); the worker goes on.
- `instance_worker_unavailable` is answered only by a post to a worker that ended on a `Global`
  failure, or a failure of the containment's own records and ends, which latched the Runtime.

**The closed Global list** (`GLOBAL_CODES`; R0.3), 138 codes in ten families, plus every catalog
code of category `fatal` (family `CatalogFatal`). Workflow #513 A3 (0.12.137) took four off the
list with the agent dispatcher, whose codes it retired: `agent_ledger_failure`,
`agent_dispatcher_config_missing`, `agent_dispatcher_config_invalid` and `agent_wake_issue_failed`.

| Family | Codes | List |
|---|---|---|
| ledger: write, commit, integrity, format, dump, a failed append, the fact store out of step | 31 | `ledger_failure`, `monitor_ledger_failure`, `catalog_failure_fact_undurable`, `release_failure_fact_undurable`, `runtime_fact_store_desync`, `fact_store_sync_failed`, `fact_store_recovery_failed`, `runtime_fact_replay_failed`, `ledger_migration_required`, `ledger_write_failed`, `ledger_insert_incomplete`, `ledger_io`, `ledger_sqlite_failed`, `critical_event_not_durable`, `deferred_append_unconfirmed`, `writer_unavailable`, `writer_panicked`, `corrupt_ledger_record`, `corrupt_segment`, `ledger_record_mismatch`, `ledger_meta_mismatch`, `duplicate_event_id`, `state_database_corrupt` (#422 LN-9: what a full verification and the ledger's scrub find), `ledger_index_mismatch`, `ledger_tag_index_mismatch`, `sequence_discontinuity`, `sequence_exhausted`, `ledger_format_unsupported`, `ledger_format_marker_mismatch`, `ledger_dump_failed`, `ledger_dump_unsupported` |
| configuration: actingd configuration, effective configuration, catalog, approvals | 32 | `invalid_runtime_host_config`, `invalid_runtime_config_manifest`, `policy_inputs_unconfigured`, `procedure_manifest_unconfigured`, `performance_config_invalid`, `performance_control_config_invalid`, `config_read_failed`, `config_decode_failed`, `effective_configuration_too_large`, `invalid_capacity_thresholds`, `host_config_overrides_fact_invalid`, `host_config_overrides_persist_failed`, `host_config_value_type_invalid`, `catalog_compile_failed`, `catalog_manifest_invalid`, `catalog_pointer_invalid`, `catalog_generation_invalid`, `catalog_plan_generation_mismatch`, `catalog_migration_source_missing`, `catalog_state_create_failed`, `policy_catalog_mismatch`, `policy_catalog_approval_conflict`, `policy_catalog_unavailable`, `policy_catalog_compile_failed`, `policy_catalog_approval_invalid`, `approval_projection_query_failed`, `approval_projection_position_invalid`, `approval_projection_capacity_exceeded`, `approval_projection_order_invalid`, `approval_projection_origin_invalid`, `approval_projection_payload_mismatch`, `approval_projection_record_invalid` |
| the owner lock and the owner journal I/O | 15 | `owner_lock_failed`, `owner_file_open_failed`, `owner_file_missing`, `owner_write_failed`, `owner_sync_failed`, `owner_record_encode_failed`, `owner_revision_overflow`, `owner_epoch_issue_failed`, `owner_compaction_cleanup_failed`, `owner_compaction_rewrite_failed`, `owner_compaction_side_read_failed`, `owner_compaction_stage_failed`, `owner_unlock_failed`, `owner_seek_failed`, `owner_compaction_unrecoverable` |
| identifier issuance | 13 | `runtime_identifier_issue_failed`, `event_issuer_failed`, `event_id_issue_failed`, `action_id_issue_failed`, `policy_identifier_issue_failed`, `monitor_probe_id_issue_failed`, `run_id_issue_failed`, `task_id_issue_failed`, `readonly_capability_issue_failed`, `lab_projection_id_issue_failed`, `lab_frame_id_issue_failed`, `lab_recognition_id_issue_failed`, `observation_recognition_id_issue_failed` |
| an invalid or regressed clock | 9 | `system_clock_invalid`, `system_clock_overflow`, `monotonic_clock_regressed`, `monotonic_clock_overflow`, `policy_admission_clock_regressed`, `policy_admission_clock_overflow`, `policy_dispatch_clock_regressed`, `policy_execution_clock_regressed`, `clock_before_epoch` |
| a poisoned lock every instance shares; the kernel session registry | 7 | `runtime_state_poisoned`, `fatal_state_poisoned`, `capacity_projection_poisoned`, `deferred_replies_poisoned`, `execution_kernel_state_poisoned`, `execution_kernel_closed`, `execution_session_generation_exhausted` |
| the process: IPC listener, OS threads, state root, runtime information file | 21 | `runtime_bind_failed`, `runtime_listener_address_failed`, `runtime_listener_config_failed`, `runtime_socket_mode_failed`, `runtime_accept_failed`, `runtime_accept_spawn_failed`, `runtime_connection_spawn_failed`, `runtime_sweeper_spawn_failed`, `runtime_monitor_spawn_failed`, `runtime_performance_spawn_failed`, `runtime_pack_admission_spawn_failed`, `instance_worker_spawn_failed`, `execution_session_spawn_failed`, `runtime_thread_panicked`, `state_root_create_failed`, `state_root_inspect_failed`, `runtime_info_invalid`, `runtime_info_create_failed`, `runtime_info_write_failed`, `runtime_info_publish_failed`, `runtime_info_replace_failed` |
| the scheduler's cross-instance invariants | 6 | `invalid_scheduler_config`, `invalid_connection_id`, `identifier_issuance_failed`, `lease_expiry_overflow`, `lease_queue_sequence_overflow`, `lease_step_sequence_overflow` |
| the shared policy projection out of step with the ledger | 2 | `policy_admission_event_invalid`, `policy_state_ledger_incomplete` |
| the installer's transitions | 2 | `runtime_component_not_prepared`, `runtime_component_already_prepared` (Workflow #434 LAB-6S4a, 0.12.63: `install_abort_state_invalid` and `install_release_state_invalid` retired with `InstallTransition`, and `approval_replay_conflict` and `approval_replay_payload_mismatch` of the configuration family with `RecordApprovalDecision`) |

## Open items

- **UI keys the UI names next.** By model section 3.4 these draft keys are not keys and wait for
  the UI's next revision: `reason`, `subject`, `context`, the generic `source`, `key`, `value`,
  `party`, `layout`, `expected`, `actual`, `op` (split into `io_op`, `setup_*` stage locations
  and `invocation`). The records `changes`, `edges`, `items`, `rows` and `steps` are registered
  without those fields.

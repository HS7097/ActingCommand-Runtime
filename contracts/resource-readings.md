# Resource readings

Workflow #335 S5. A package declares, per resource, where the Runtime reads its current amount
during a task: which page, which OCR target, how the text is parsed, the lowest confidence it
accepts, how long the reading stays valid and the instance fact key it becomes. Such a
declaration is a reading mark (Workflow #384 D2-S2): it may stand on any page of the task, the
whole page or a region of it. The Runtime reads only what the package declares and writes each
reading back as an instance fact. It never writes a `produces` amount, a weight or any other
amount computed by the policy.

This document covers the declaration, its admission and the kernel reading (slice S5a, with
Workflow #384 D2-S2's marks on any page, hand-off and join), the host bridge that publishes the
readings as instance facts (slice S5b, "Host" below), the recognition maintenance package
(D2-S2, "Recognition maintenance packages" below) and the resource adjustments of an operation
(Workflow #384 D2-S3, "Adjustments" below). A mark writes one number; a list a page shows,
every position of it, is written as one `record_list` fact by a list reading (Workflow #428
S168-4, "List readings" below) or, for a list a run reads one position per frame, by a field list
(Workflow #450, "Lists from fields" below).

## Declaration

`resource_readings` is an optional top-level family of an operation `task.json`. In a content
directory (`contracts/package-reference.md`) it is
`resources/operations/<task_id>/task.json`; the resource repository source layout uses the same
file. The following is the member only, not a complete task:

```json
"resource_readings": [
  {
    "id": "credits",
    "fact_key": "resource.credits",
    "page_id": "home",
    "target_id": "ocr/credits",
    "trim": "whitespace_v1",
    "value": { "type": "unsigned_integer", "min": 0, "max": 9007199254740991, "format": "comma_grouped" },
    "minimum_confidence_milli": 900,
    "valid_for_ms": 21600000
  }
]
```

| Field | Rule | Rejection @ pointer |
| --- | --- | --- |
| the array | `1..=16` entries; the task declares `scheduling_outcome` | empty or longer: `InvalidValue` @ `/resource_readings`; no outcome: `MissingField` @ `/scheduling_outcome` |
| `id` | `[A-Za-z0-9_\-/.:]`, `1..=128` bytes, unique in the task | `InvalidValue` @ `/resource_readings/<i>/id` |
| `fact_key` | starts with `resource.` or `inventory.`, never with `inventory.list.` (from Workflow #428 S168-4: that prefix holds list readings only, "Capacity and reserved keys" below), satisfies the instance fact key rule, unique in the task | `InvalidValue` @ `…/fact_key` (reason `resource_reading_fact_key_invalid`) |
| `capacity_fact_key` | optional (Workflow #390 READ-1); only with `value.format` `current_capacity`; the key rule of `fact_key`, so never under `inventory.list.` either; unique in the task among every key the task's marks write | `InvalidValue` @ `…/capacity_fact_key` (reason `resource_reading_capacity_fact_key_invalid`, or `resource_reading_fact_key_duplicate`) |
| `page_id` | an identifier like `id` (not `any`) naming a page the task declares: its entry, target, error or `scheduling_outcome` pages, or a page one of its operations leaves, reaches or passes through (Workflow #384 D2-S2; it was a terminal page only); the page gate may use any recognition backend | `InvalidValue` @ `…/page_id`; cross-reference: `package_invalid` naming `…/page_id`; before any input the Runtime refuses a page its detector does not hold (`page_undeclared`) |
| `target_id` | an identifier like `id`, exactly one entry of the task's own `ocr_targets`; a page gate may also name it (Workflow #396 REC-6), and the gate's observation of the frame handed to recognition is then the reading's | `InvalidValue` @ `…/target_id`; cross-reference: `package_invalid` naming `…/target_id`; a target the projection metadata marks personal is refused by the Runtime before any input |
| `trim` | `whitespace_v1` only | `InvalidValue` @ `…/trim` |
| `value` | `type` `unsigned_integer` or (SCH-M CF-2) `timestamp_ms`. `unsigned_integer`: `format` one of `ascii_decimal` (the default), `comma_grouped`, `current_capacity`, `times_prefixed`, `clock_hms`; `min <= max <= 2^53-1`; no `base`. `timestamp_ms` ("Completion times" below): exactly `type`, `format` `clock_hms` and `base` `observation`, both required | `InvalidValue` @ `…/value/type`, `…/value/format`, `…/value/min`, `…/value/max` (a copied `u64::MAX` is refused at `…/value/max`), `…/value/base`; a member of the other type: `UnknownField` @ `…/value/<member>` |
| `value.dictionary` | optional (Workflow #411 B1): the number's dictionary, applied after the trim and before the parser ([ocr-fields.md](ocr-fields.md), the paragraph of Workflow #411 B1) | `InvalidValue` @ `…/value/dictionary/<member>` as listed there |
| `minimum_confidence_milli` | `1..=1000` | `InvalidValue` @ `…/minimum_confidence_milli` |
| `valid_for_ms` | `1..=31_536_000_000` | `InvalidValue` @ `…/valid_for_ms` |
| `agreement` | optional (Workflow #411 B1): `{"frames", "interval_ms", "k"?}`, `frames` `2..=5`, `interval_ms` `1..=1000`, and `k`, when present, equal to `frames`: a mark writes a fact, so every frame must read its value ("Kernel reading" below) | `InvalidValue` @ `…/agreement/frames`, `…/agreement/k`, `…/agreement/interval_ms`; `MissingField`, `InvalidType` and `UnknownField` at their member |
| `when_seen` | optional (Workflow #506 S5, since 0.12.108): 1 to 4 entries of exactly `target_id` and `value`, the checks of the mark's page that stand for its number ("A check that stands for the number" below); only beside a `value` of type `unsigned_integer` whose `format` is not `current_capacity` or `clock_hms`; each `value` in `min..=max` | `InvalidValue` @ `…/when_seen` (count, a completion time, a format), `…/when_seen/<k>/target_id`, `…/when_seen/<k>/value`; `MissingField`, `InvalidType` and `UnknownField` at their member; a mark whose `min` exceeds its `max` is refused at `…/value/min` before any entry or word is judged (fix round 1); before any input `contained_task_resource_reading_invalid` `<id>:<reason>` naming `…/when_seen/<k>/target_id`, the reason one of `seen_target_repeated`, `seen_target_mark_target`, `seen_target_not_of_page`, `seen_target_required`, `seen_target_forbidden` (the four of fix round 1 and two of the first build) or `seen_target_no_confidence` |
| any other member | none | `UnknownField` @ `…/<member>` |

Wrong JSON types are `InvalidType` and absent members `MissingField` at their own pointer. The
reasons are the existing closed `ResourceDeclarationReason` set. The declaration gate checks the
structure field by field; the value rules are the shared `ResourceReadingDeclaration::validate`
in the contract crate, whose reason names the field the gate reports. The cross-references are
checked by the package parser's validation of the source tree (a content directory is parsed
on admission).

`ResourceReadingDeclaration::parse` (trim, then the `OcrUnsignedIntegerFormat` parser with the
declared range) and `ocr_confidence_milli` (`floor(clamp(confidence, 0, 1) * 1000)`; a missing
or non-finite confidence has none) are the only implementations of reading parse and confidence
conversion. Workflow #308 slice 2 reuses both. The declaration type enters no event, artifact
or report.

### Second reading key

Workflow #390 READ-1 (forced compromise O-08). A `current_capacity` mark reads a fraction such as
`17/20`; with `capacity_fact_key` it writes both parts, the current value (`17`) as `fact_key`
and the capacity (`20`) as `capacity_fact_key`:

```json
{
  "id": "storage",
  "fact_key": "resource.storage",
  "capacity_fact_key": "resource.storage_capacity",
  "page_id": "home",
  "target_id": "ocr/storage",
  "trim": "whitespace_v1",
  "value": { "type": "unsigned_integer", "min": 0, "max": 999, "format": "current_capacity" },
  "minimum_confidence_milli": 900,
  "valid_for_ms": 21600000
}
```

The two readings come from one evaluation of the mark's target: one parse, one confidence, one
frame, the mark's `valid_for_ms`. `min..=max` bounds the current value only; the capacity is
written as read, and a capacity beyond `2^53-1` makes the mark give no reading (`out_of_range`).
A mark gives both readings or none: a mark that gives no reading is one miss, which names its
`fact_key`. Without `capacity_fact_key` a `current_capacity` mark writes the current value alone,
as before. The two readings are published as two observations, the capacity right after the
value, like the readings of two marks on one frame: the capacity's `source_snapshot_id` is the
value's followed by `/capacity` (the record table below). The fact store groups the records of
one snapshot id into one observation and refuses a second observation under a snapshot id that
already names an active record (`fact_observation_version_conflict`), so the value and the
capacity are refreshed, adjusted and invalidated each on its own.
`ResourceReadingDeclaration::parse_parts` returns both parts; `fact_keys` lists the keys a mark
writes (its `fact_key`, then its `capacity_fact_key`), which is what "the keys of a
mark" means everywhere below: a requested key set, an adjustment's mark of its key, the
recognition maintenance package's marked keys and their checks.

### Completion times

SCH-M CF-2 (frozen model `rd-1024/sched-design/model.md` D-9). A mark may read a completion time:
a countdown the screen shows, the time left until some work is done. Its `value` is

```json
{ "type": "timestamp_ms", "format": "clock_hms", "base": "observation" }
```

- `format` is required and is `clock_hms` only ([ocr-fields.md](ocr-fields.md)): `H:MM:SS`,
  the time left in seconds. Any other format is `InvalidValue` @ `…/value/format`.
- `base` is required and is `observation` only: the countdown is added to the device capture
  time of the frame the reading was taken on. Any other value is `InvalidValue` @
  `…/value/base`.
- `min`, `max` and `dictionary` are members of `unsigned_integer` only (`UnknownField` at the
  member), and `capacity_fact_key` is refused as for every mark that is not a fraction.
- **The published value** is `timestamp_ms` = the frame's `observed_at_unix_ms` + the seconds ×
  1000 ("Host" below). The fact key keeps the mark key rule (`resource.` or `inventory.`) and
  `valid_for_ms` stays as declared. The catalog predicate `fact_time_reached` reads it
  ([scheduling/README.md](scheduling/README.md), "Fact-time wake").
- **An agreement** compares the instants its frames convert to, not the countdowns ("Kernel
  reading" below), so a running countdown agrees with itself.
- **No adjustment.** A completion time is no amount: a `resource_adjustments` entry that names
  the key of a completion-time mark, with or without `amount`, is refused at declaration,
  `InvalidValue` @ `/resource_adjustments/<i>` (coordinator ruling of 2026-10-24; the shared
  rule's reason is `resource_declaration_invalid`, and Runtime admission refuses it as
  `contained_task_resource_reading_invalid` with that reason).
- **An absent countdown.** A slot whose region shows no countdown gives no reading (the mark's
  miss and its warning, as today); nothing is published for it. A catalog covers an emptied slot
  with `once_per_reading` and a free-slot count fact (SCH-M CF-1).
- A resource side that keys completion times uses a sub-prefix that no reset invalidates
  (`resource.<…>.ready.<name>`) and lists the counter prefixes its daily resets clear (model
  D-10, data side).

### A check that stands for the number

Workflow #506 S5 (register §1.571; `package` revision 35, since 0.12.108). After a purchase the
owner wants the real numbers read back, "sold out" included as an explicit 0. A screen shows that
nothing is left in one of four ways: a word or a short phrase where the number stands, which the
number's dictionary reads (`words`, [ocr-fields.md](ocr-fields.md), the paragraph of Workflow
#506 S5); a stamp or a ribbon over the item's picture, or a grey veil over the whole card, which
no text read can see and a check of the page can; or the card leaving the list, which a list read
by identity already reads as no row. A mark says which check stands for which number:

```json
"when_seen": [{ "target_id": "check/left_none", "value": 0 }]
```

- **Declaration.** 1 to 4 entries, the table above. Before any input the Runtime refuses an entry
  whose target is not one the declaration of the mark's page names (as a required, an `any_of`,
  an optional or a forbidden target: `seen_target_not_of_page`), so it is evaluated on the very
  frame the mark reads, and one that is not exactly one template, OCR or NN target, the kinds
  whose evaluation gives a confidence the reading can carry (`seen_target_no_confidence`); each
  refusal is `contained_task_resource_reading_invalid` with the detail `<id>:<reason>` and the
  declaration issue at `/resource_readings/<i>/when_seen/<k>/target_id`, as the mark's own target
  is checked.
- **A constant reading is refused** (fix round 1), each with its reason, before the two above and
  in this order: an entry that names the same target as an earlier entry
  (`seen_target_repeated`); an entry that names the mark's own `target_id`, whose read the check
  would stand beside (`seen_target_mark_target`); then, of a target the page's declaration names,
  one that every declaration of the page requires (in `required`, or alone in an `any_of`
  group), which passes on every frame of the page, so that the text would never be read
  (`seen_target_required`), and one that each forbids, which never passes
  (`seen_target_forbidden`). A check stands only where its verdict can go either way: an
  `optional` target, or one of an `any_of` group of two or more.
- **A check counts as seen by its own pass rule** (fix round 1, the rule of both forms): the
  reading it gives carries the check's score where the check has one and none where it has none;
  a page's reading mark, whose value is published as a fact and must carry a score, refuses a
  check that has none (`seen_target_no_confidence`), and that difference is deliberate. A card's
  integer may stand on such a check and then carries no confidence
  ([business-identity-consensus.md](business-identity-consensus.md), "A check that stands for a
  number").
- **Judging.** On each frame the mark reads (its handed-off frame and, with an agreement, each
  frame its agreement reads), the recognition evaluates the checks in their order, before the
  mark's text, until one passes. The first that passes holds: the reading is its `value`, checked
  against the range as every reading is (`out_of_range`), at the confidence the check's
  evaluation gives (a template's score, an OCR result's confidence, an NN target's selected score,
  converted to milli as a feature's is; `confidence_missing` when it gives none), and the mark's
  text is not read on that frame. Only a check that passed gives a reading, so a template check's
  is always its score; the 1000 less its score that a template check that did not pass carries as
  a card's `passed` feature plays no part here. The mark's `minimum_confidence_milli` is the floor
  of its text's read; a check passes by its own declared threshold. Where none passes, the text is
  read and judged as before.
- **A check that cannot be judged.** A check whose evaluation fails (its region cannot be placed,
  its provider fails) counts as not seen, and the next entry, then the text, is judged: a number
  that is readable is still read, and a number hidden under a stamp the check could not see fails
  as it does without the member (`invalid_integer` or the read's own problem). A failed check never
  gives a number, and never fails the run. A card's check is judged otherwise: its failed
  evaluation fails the card's projection, as every feature's does (register §1.571, fix round 1).
- **Evidence.** Each check evaluated is recorded on its frame, at the join, before the mark's
  text's evaluation: a task diagnostic target row of the phase `post_admission` that names the
  check's id and its verdict (or, when its evaluation failed, a recognition error row of that
  phase naming it). A reading given by a check has no OCR row of the mark's target on that frame;
  one given by its text has the OCR row as before. The reading itself is an ordinary published
  integer: the same `fact.published` record, `source_detector` and confidence member as any.
- A Runtime before 0.12.108 refuses a mark that declares `when_seen` at its declaration gate
  (`UnknownField` @ `/resource_readings/<i>/when_seen`).

### Version gate

The family is accepted in task schema `0.8` and `0.9` only; in `0.3`–`0.7` it is
`UnconsumedField` @ `/resource_readings`. The task schema, `content-directory.v1`,
`control.json`, `resources.json` and the derived `pack.json` and `pages.json` versions are
unchanged; a task without the family parses, derives, simulates and runs exactly as before.

A Runtime older than this family refuses a package that declares it, on both load paths: a
sealed ZIP and a content directory both pass the same declaration gate, which reports
`UnknownField` @ `/resource_readings`. Nothing ignores the family silently. Likewise a Runtime
older than Workflow #390 READ-1 refuses a mark that declares `capacity_fact_key`, with
`UnknownField` @ `/resource_readings/<i>/capacity_fact_key`. Both are part of `package`
revision 3, which Runtime v0.12.0 declares once ([component-interfaces.md](component-interfaces.md)).
Workflow #411 B1's `agreement` and `value.dictionary` join `package` revision 6, which the B
train declares at its end (register §1.163); until then they are admitted by code, and a
Runtime before them refuses them with `UnknownField` at the member.
SCH-M CF-2's `value` `timestamp_ms` joins `package` revision 6 as well (BT-PK6 declares it;
until then it is admitted by code). A Runtime before CF-2 refuses such a mark at its value,
never silently: its declaration gate knows neither the member `base` nor the type
`timestamp_ms`, and refuses the first with `UnknownField` @ `…/value/base`. So a pack that
declares one is placed only on a Runtime that names the subsystem `resource_reading_time` in
its `config.subsystems` ([actingd-check-config.md](actingd-check-config.md)).

### Two uses, one declaration

- A recognition maintenance package: a package that only navigates and reads, the standard
  package's one reader of instance facts ("Recognition maintenance packages" below). A zero-input
  observation package (`operations: []`, schema `0.8`, the Workflow #308 zero-input observation
  package) is the simplest one.
- A mark in a business package: a task that changes the resource, or passes a page that shows
  it, marks that page; the reading is taken there.

The whole page is a mark whose OCR target covers the whole frame; no field is added for it. A
`linear_steps` package may carry marks (Workflow #384 D2-S2; it was refused before).

Not provided: an amount derived from a settlement (a constant or predicted amount) and a value
read from a pixel target. The value type is a closed set. Workflow #384 D2-S3: an amount that an
operation spends or gains comes only from live recognition after the operation is confirmed,
either a mark read after it or the change the screen shows (`+N`) read on its confirmation
frame ("Adjustments" below), never from the policy's `produces` or a constant in the package.

## Kernel reading

Workflow #384 D2-S2 (`rd-1009/d2/model-d2-fact-refresh.md` §3.4, §3.5). A run reads its marks on
the frames it reaches their pages on:

- **Hand-off.** When the run recognizes a page it reads marks on, on a frame that starts a pass
  of that page (the page differs from the page of the frame before: a stay on one page is one
  pass, and a page passed again is read again), the kernel records the in-memory trace
  `ContainedTaskTrace::ResourceReadingFrame { captured_at }` with that frame's device capture
  time and hands the frame to recognition. The run does not wait: the marks' OCR targets are
  evaluated on their own thread while the run goes on. A page-graph run hands off from its
  observations (its entry and every page it then recognizes); a `linear_steps` run from its
  entry frame and the frame each step arrives on. Workflow #396 REC-6: a mark's target that the
  page gate observed on a page-graph frame goes with the frame, and its recognition takes that
  observation instead of calling the provider again.
- **Join.** A successful run joins its readings in `finish_success`, after the operation `0.8`
  fields report (when the task has one) and always before `Finalizing`: frame by frame in
  hand-off order it waits for the frame's recognition, all frames together for at most the
  runtime's join timeout (`scheduling.fact_refresh.recognition_join_timeout_ms`, default
  10000; a runtime without the configuration waits until each recognition returns). Each mark's
  evaluation is recorded in the task diagnostic stream with the phase label `post_admission`, on
  its frame (Workflow #506 S5: after the checks of its `when_seen` it evaluated, and not when one
  of them passed), then the text is trimmed and parsed and the confidence converted. A reading holds
  when the parse succeeds and the confidence is present and at least `minimum_confidence_milli`.
  For each frame the kernel then records the in-memory trace `ContainedTaskTrace::ResourceReadings
  { captured_at, readings, unresolved }`: per reading that holds the declaration, the key it
  writes, the integer value (SCH-M CF-2: a completion-time mark's countdown in seconds) and
  the confidence milli (a mark with a second reading key gives two,
  its value then its capacity); per mark that gave no reading the declaration and its
  `reading_problem` (`empty`, `invalid_integer`, `overflow`, `out_of_range`,
  `region_unresolved`, `provider_failed`, `confidence_missing`, `low_confidence`, and
  `join_timeout` for a recognition that had not returned when the join timeout ended, and
  Workflow #411 B1's `no_agreement` below). The traces are never serialized.
- **Agreement** (Workflow #411 B1, register §1.163). On a pass of a page whose wanted marks
  declare an `agreement`, the kernel captures after the frame it hands off as many more frames
  as the largest agreement needs (`frames - 1`), each the largest declared `interval_ms` after
  the one before (paced as every wait), records each as a capture and as a
  `ResourceReadingFrame`, and hands each to recognition for the marks whose agreement reads it.
  A mark with an agreement reads the handed-off frame and the next `frames - 1`. It holds only
  when each of them gives the same readings (its value and, with a second reading key, its
  capacity); its readings are then the handed-off frame's, at the lowest confidence of its
  frames. A frame whose recognition failed or had not returned gives the mark `provider_failed`
  or `join_timeout`; any other difference is the miss `no_agreement`, and the mark writes no
  fact: no default, no last value. Each later frame's evaluations are recorded on that frame,
  and the frame is joined after the handed-off one, with no readings of its own. A runtime that
  does not sample refuses the pass with `recognition_sampling_runtime_unsupported`, and a
  capture failure or a cancellation between these captures ends the run, as during target
  consensus sampling. Without an agreement a pass hands off its one frame, as before.
  SCH-M CF-2: a completion-time mark's frames agree when each gives its reading and the
  instants they convert to (each frame's capture time plus the countdown it shows) lie within
  (`frames` - 1) × `interval_ms` + 1000 ms of one another, the latest minus the earliest;
  otherwise the miss is `no_agreement`. Its reading is the handed-off frame's countdown.
- **A mark's miss never fails the run.** Each mark that gave no reading is the warning
  `contained_task_resource_reading_unresolved` (`reading_id`, `fact_key`, `reading_problem`;
  [Host](#host) writes it, in the run's diagnostic stream and, MARK-LOUD, in the ledger and the
  daemon's log when it is new for the mark: "A reading the run left unresolved" there), the run
  settles as it would without the mark, and an earlier fact of the key stays until its own
  expiry. READ-LOUD (`package` revision 46): this holds for a mark only; a list that gives no
  reading fails its run unless it declares `on_unresolved: warn`
  (section "A list that must be read whole" below). A run that fails or is cancelled joins nothing and
  publishes nothing. Workflow #506 S5: a text that a declared word stands for, and a frame on
  which a declared check passed, are no miss: each gives its number, a published integer as any
  ("A check that stands for the number" above); a text no word declares stays
  `invalid_integer`.
- **A requested key set** (`PreparedContainedTask::run_for_reading_keys`; the scheduler's
  reading dispatch, D2-S4) reads only the marks of its keys (a mark that writes any key of the
  set, READ-1, gives all its readings). A `linear_steps` package whose path
  starts on a page, ends on it and returns to it on the way, without optional operations, has
  one segment per return; with a key set, a segment that reaches no page marking one of its keys
  is not run, and the run stays on the entry page it starts and ends on. Any other package runs
  whole. A run without a key set (a manual `task-run`, MCP `ac_run_pack`, the Lab) reads every
  mark and runs every segment.
- Not in offline simulation: `actinglab package dry-run` reads nothing and reports
  `post_admission_ocr.pending_real_execution: true` for a task that declares OCR fields or
  readings.
- Not in a bound recovery entry, a prerequisite package or `recognize_only` (which cannot
  declare a scheduling outcome).

`judge_resource_reading` is the exported function the kernel judges one mark's evaluation with.

Before any input, the Runtime refuses a package whose reading target is not one OCR target,
locates text, or is marked personal by the projection metadata, with
`contained_task_resource_reading_invalid` and the detail `<id>:<reason>` (`target_not_ocr`,
`target_locates_text`, `target_personal`), and (Workflow #506 S5, "A check that stands for the
number") an entry of `when_seen` with `seen_target_repeated`, `seen_target_mark_target`,
`seen_target_not_of_page`, `seen_target_required`, `seen_target_forbidden` or
`seen_target_no_confidence` at `/resource_readings/<index>/when_seen/<k>/target_id`. A program
that violates the declaration rules is refused with the same code and the rule's reason as
detail; from Workflow #428 S168-4 (0.12.50) a
mark's own rule (`ResourceReadingDeclaration::validate`) is `<id>:<reason>`, the mark's id before
its reason, and the rules of the marks together (their count, a repeated id or key) keep the
reason alone.

For these three target qualification refusals, the kernel attaches the verified bundle's
operation path and `/resource_readings/<index>/target_id` as a `ResourceDeclarationIssue`
with the operation schema and `InvalidValue`. For a manual request, the Host's existing
declaration rejection path records `runtime.failed` with the declared/verified package
identity and request links, then records the original code and `<id>:<reason>` in its linked
lifecycle failure. The ordinary receipt remains `PackageInvalid`, `Denied`, `fatal=false`
and references that declaration rejection. This occurs before task/run identifiers, lease
acquisition or input.
The lifecycle native detail retains its existing sensitive classification; no OCR text,
frame or observed amount is included. A failure to write either required ledger fact follows
the existing fatal ledger path instead of returning an unrecorded ordinary refusal.

## Host

Only the host writes readings, through `publish_facts`, the instance fact store's one
publication path; no write site is added.

**The traces.** The host accepts `ResourceReadingFrame` only before `Finalizing` and before the
run joins any frame, and only for the frame it captured last: the trace's `captured_at` must
equal the capture time the host kept with that frame's id, which the host keeps with the
hand-off. It accepts one `ResourceReadings` per handed-off frame, before `Finalizing` and in
hand-off order: its `captured_at` must be the next handed-off frame's. A hand-off after the join
began or after `Finalizing`, or readings after `Finalizing`
(`contained_task_resource_reading_duplicate`), a trace without a frame to name
(`contained_task_resource_reading_frame_missing`), one of another frame
(`contained_task_resource_reading_frame_mismatch`), and a successful `Finalizing` before every
handed-off frame is joined (`contained_task_finalizing_state_invalid`) end that run alone with
their code; they no longer poison the Runtime (since Runtime 0.12.149, a breach of the run's own
account: [runtime-outcomes.md](runtime-outcomes.md), "A breach of one run's own account"). The
readings that held travel in memory on the run's terminal draft, frame by frame. Each mark that
gave no reading is written at once as one task diagnostic row of kind `error`
(`TaskDiagnosticErrorData::Recognition`, phase `post_admission`, the mark's `target_id`) whose
`outcome` is the warning `contained_task_resource_reading_unresolved`, on its frame; a mark's
evaluation is recorded on its frame too.

**A reading the run left unresolved** (MARK-LOUD, since Runtime 0.12.161; the coordinator's ruling
of 12-13). The diagnostic row above is written by every run and goes when its stream is evicted; a
successful run also says it in the ledger and in the daemon's log, when something changed:

- The host notes each reading the run judged: a mark on each frame it was read on, an adjustment's
  amount on its confirmation ("Adjustments" below), a list (a `read_list` step's, by its
  operation's id, or a field list's, by its id) where it was read. A reading judged more than once
  in a run counts as read when any judgement read it, else as unresolved with the
  `reading_problem` of its last miss. A reading the run did not judge (its page not reached, its
  key not requested) is not noted.
- Per instance, package and reading, the host keeps in memory the readings that the last
  successful run that judged them left unresolved, each with its problem; a start keeps none.
  After the success terminal is committed (`TerminalCommitted`, `success`) and before the run's
  lease ends, the run's readings are compared with it and the memory takes them:
  - a reading the run left unresolved that the host did not hold so (the last run read it, or the
    Runtime has not held it unresolved since its start), or held with another `reading_problem`:
    the run's one Warning `runtime.failed` record `contained_task_resource_reading_unresolved`,
    under the run's links: `reading_id`, `fact_key` and `reading_problem` of the first such
    reading, `reading_misses` (each `reading_id`, `fact_key` and `reading_problem`) every reading
    the run left unresolved, `instance_id` (the instance's alias), `package_id`, `request_id` and
    `operation` `run_contained_task`;
  - a reading the run read that the host held unresolved: the run's one info `runtime.failed`
    record `contained_task_resource_reading_recovered`, with the same values of those readings,
    each `reading_problem` the problem its last miss gave;
  - both, the warning first, when both happened; neither when the run leaves the same readings
    unresolved with the same problems and reads none the host held unresolved.

  Each record is also handed to the daemon's log, as its developer line (`WARN actingd: …`, or
  `INFO actingd: …` for the info) and its `OUTCOME actingd:` line. After a restart every reading
  still unresolved writes the warning once more.
- A list that does not declare `on_unresolved: warn` fails its run at its miss ("A list that must
  be read whole" below), so only a mark, an adjustment's amount and a list that warns reach a
  success unresolved. A run that fails or is cancelled notes nothing and writes neither record, as
  it publishes nothing.
- Nothing else changes: the run still succeeds, its receipt, its terminal and the facts it
  publishes are as above, the diagnostic row is written as before, and the Lab's
  `unresolved_readings` still reads the stream. A record the ledger refuses stops the Runtime, as
  every refused record does.

**Run kinds.** A manual `task-run` and a policy dispatch both write. A startup package or a
stuck-recovery return-home package that declares readings is refused after admission, before
any lease and any input, with the request failure
`contained_task_resource_reading_run_kind_unsupported` (recorded as that package's
`runtime.failed`, `host_code=...`). A bound recovery entry and `recognize_only` take no
readings.

**The record.** Each reading is one `fact.published` with one record:

| Field | Value |
| --- | --- |
| `scope` | `{"kind": "instance", "instance_id": <the run's registered instance alias>}` |
| `key` | `fact_key`; for a mark's capacity, its `capacity_fact_key` (Workflow #390 READ-1; every other field but `source_snapshot_id` is as for the mark's value, `source_detector` included) |
| `content` | inline `integer`, the reading; SCH-M CF-2: for a completion-time mark inline `timestamp_ms`, `observed_at_unix_ms` + the countdown's seconds × 1000 (a sum beyond `u64` is a record the fact record cannot hold: `contained_task_resource_reading_rejected`, `<id>:fact_observation_invalid`) |
| `observed_at_unix_ms` | the device capture time of the frame the reading was taken on, in Unix ms. It is wall clock time, the clock domain of the Runtime clock that refuses an observation in the future |
| `expires_at_unix_ms` | `observed_at_unix_ms + valid_for_ms` |
| `ttl_policy` | `{"minimum_ms": valid_for_ms, "maximum_ms": valid_for_ms, "source": "detector_contract"}` |
| `confidence_milli` | the reading's `ocr_confidence_milli` |
| `source_detector` | `resource_reading:<entry task id>/<reading id>` |
| `source_snapshot_id` | `run:<run id>/frame:<frame id>/<reading id>`, the canonical `run_<hex>` and `frame_<hex>` ids; for a mark's capacity `run:<run id>/frame:<frame id>/<reading id>/capacity` (Workflow #390 READ-1, `resource_reading_capacity_snapshot_id`) |
| `schema_version` | `fact.v1` |
| `resource_bundle_hash` | the lowercase hex SHA-256 of `package:<package_id>`, the admitted package's `package_id` (Workflow #336 PKG-S2, option 丙): a package changed in place keeps the value, two packages never share one, and no package content is hashed |
| `invalidate_on` | `[]` |

The event has source `runtime`, actor `runtime`, origin module `fact-store` and system links.
It carries no run link: the run and the frame are named in `source_snapshot_id`.

**When.** Only a terminal whose outcome is `Success` and that carries readings or an adjustment
plan goes through the three stages below. Every other terminal, including every run without
readings or confirmed adjustments, runs the original terminal flow once, unchanged. (Workflow
#390 POOL-1 removed stage 0, the refusal of a reading of a live pool's key; see "Live pools".)

1. Under `fact_write_gate`, the original checks run: the run's chain, an already committed
   terminal, the capture summary and the settlement projection. Then the gate is released. An
   already committed terminal is rejected as before; a refused projection is rewritten as before
   (`contained_task_outcome_*`). Neither publishes. A successful projection of this terminal is
   the confirmed settlement.
2. No lock is held. Every record must fit a fact record first (else
   `contained_task_resource_reading_rejected`, `<id>:fact_observation_invalid`, before anything is
   published). Workflow #384 D2-S3: each planned drop is then one `fact.invalidated`, under
   `fact_write_gate`, of the record it names; a key whose record was replaced since the plan is
   `fact_observation_version_conflict`. Then each reading, frame by frame in the order of the
   frames' capture times and in mark order within a frame, and each adjustment write at its
   confirmation frame's time (after the readings of the same millisecond), is published through
   `publish_facts` as its own single-record observation; a key read on two frames is published
   twice, and the store keeps the newer observation. A reading uses the ordinary purpose; an
   adjustment write the `ResourceAdjustment` purpose, under which `publish_facts` checks, in the
   same hold of `fact_write_gate` as the write, that the key's record is still the one it
   adjusted (else `fact_observation_version_conflict`). A non-fatal refusal stops publishing: the
   records already written stay, and the terminal becomes the failure
   `contained_task_resource_reading_rejected`. A fatal store failure poisons the Runtime, as for
   every publication.
3. The gate is taken again and the original flow runs in full: the chain, an already committed
   terminal, the summary, the projection, the summary and terminal appends and the failed
   terminal note.

A refusal in stage 2 rewrites the terminal as a refused projection does: outcome `Failure`
with that code, no final page, no settlement, and the projection failure severity (`warning`
for a policy run). The request fails as `Failed` with that code and the failure terminal; the
detail is the failure's native detail. Workflow #457 (since 0.12.60, register §1.363): a direct
run (a person's or an agent's `RunContainedTask`) refused here ends its lease before it answers, as
a failed direct run's lease ends ([runtime-interface.md](runtime-interface.md), the activity
`direct_run`, says when a direct run's lease ends); until 0.12.60 it answered with the lease still
held, until its client's connection closed or the lease expired. A policy run's lease is released
by its settlement, as for any failed policy run.

`publish_facts` takes `fact_write_gate` itself, so nothing is published under the gate, and the
`policy` lock is never taken under it. Between stage 2 and stage 3 another path can commit the
run's terminal. Stage 3 then rejects the attempt as
`contained_task_terminal_already_committed`, and the facts stay written: they are real
observations of the frames they were read on, and the rejection is reported on its own.

**Ledger order.** `Finalizing` is the event `task.terminal_intent` and `TerminalCommitted` is
`task.completed` or `task.failed`.

- Success: the frames' recognitions, `Finalizing` (`success`), `fact.published` once per
  reading that held, `capture.summary_committed`, `TerminalCommitted` (`success`). MARK-LOUD:
  then, when the run changed what the host holds unresolved ("A reading the run left unresolved"
  above), its Warning `runtime.failed` (`contained_task_resource_reading_unresolved`) and its
  info `runtime.failed` (`contained_task_resource_reading_recovered`), each only when due, before
  the run's lease ends.
- Refused in stage 2: `Finalizing` (`success`), the readings published before the refusal,
  `capture.summary_committed`, `TerminalCommitted` (`failure`). This is the same sequence as for
  a refused settlement projection.

**Failure codes.** `TerminalCommitted.failure_code` holds the code alone. The detail is the
native detail of the run's host failure (`RuntimeHostError`). A policy run's driver receives
that error, and its failure record keeps the detail when the error was not already recorded.
The IPC receipt of a manual `task-run` carries the code (the top of its `outcome`, receipt v2)
but has no native detail field.

| Code | When | Native detail | Reading why from the ledger |
| --- | --- | --- | --- |
| `contained_task_resource_reading_invalid` | a declaration refused before any input | `<id>:<reason>` | the package admission refusal |
| `contained_task_resource_reading_run_kind_unsupported` | a startup or return-home package declares readings | none | the package's `runtime.failed` |
| `contained_task_resource_reading_rejected` | stage 2 | `<id>:<fact store code>` | see below |

For `contained_task_resource_reading_rejected`, the fact store code can be traced in the ledger:

- `fact_observation_not_newer`: a newer `fact.published` of the same scope and key.
- `policy_fact_authority_conflict`: the configuration's `policy.facts` declares the key.
- `fact_observation_incomplete_refresh`: the key's active record came from an observation with
  other keys.
- `fact_observation_in_future`: the Runtime clock is behind the device clock.
- `fact_store_capacity_exceeded`: the count of the instance's own active facts against its bound
  (since Workflow #498, 0.12.76: each instance's own bound, 224; [instance-fact-store.md](instance-fact-store.md),
  "Capacity ledger"; before it the count of the host's fact identities against 256). The instance
  was said to be near it first (`fact_store_capacity_share_reached`, a Warning `runtime.failed`
  under the instance, at 80% of its bound).

Since Workflow #498 (0.12.76) a refusal of the store itself (a record it refused at publication, or
an adjustment's invalidation it refused) is also the `caused_by` link of the run's failure, on its
`task.failed` terminal and its answer, so the ledger names the store's code beside the native
detail; a record refused before it reached the store (`fact_observation_invalid`, an adjustment's
base replaced) carries no such link, as before. Each refused run records its refusal once, on its
own terminal; a scheduled run refused so settles as a failure of its task (`failure_streak`), never
as a success.

The detail `<id>:fact_observation_invalid` also names a reading that a fact record cannot hold.

A refused run is a failed run for the policy (`failure_streak`). None of these codes triggers
stuck recovery. `contained_task_resource_reading_unresolved` is no failure code since Workflow
#384 D2-S2: a mark that gives no reading is a warning (task diagnostic row above; MARK-LOUD, also
the run's Warning `runtime.failed` after its terminal when it is new, which is no failure either)
and the run settles as it would without it; it adds nothing to `failure_streak`. A list that
gives no reading writes the same warning and then, unless it declares `on_unresolved: warn`, fails its run with
`contained_task_list_reading_unresolved` (READ-LOUD; "A list that must be read whole" below).
That code is none of the codes above, and unlike them it can start stuck recovery: its class is
`pack_logic_mismatch`, so with the shipped triggers a scheduled run's failure on a physical
instance starts the recovery ladder at its first rung, `return_home` (within the instance's
cool-down window, the ladder is kept for the window's end), and its pair waits for that window to
end. For the policy it is a failure that is rerun only, which repeating never pauses; "A list that
must be read whole" says what follows it.

**What the Lab shows of a miss** (Workflow #482 6a, 0.12.111). The Lab's `run show` and
`standard-pack trial` answer an ended run's misses, read from its task diagnostic stream, as
`unresolved_readings`: one row per `contained_task_resource_reading_unresolved` row, in the order
the run wrote them, `step_index` (the step the run was in; absent outside a step) and then the
warning's values (`reading_id`, `fact_key`, `reading_problem`, a list's `count`). An answer
without a miss is unchanged; a stream that could not be read (larger than 8 MiB, evicted, a line
of a miss that does not decode) is `unresolved_readings_unread` with the read's outcome. It only
shows: the run's end, its failure count and a trial's record stay as they are.

**What the Lab shows of a pass-over** (Workflow #482 K1-V, 0.12.113). The same read answers what
the run's steps passed over as `passed_over`: one row per
`contained_task_resource_reading_passed_over` row (a `read_list` step's list) and per
`selection_passed_over` row (a select step, [selection-graph.md](selection-graph.md), "Passing
over a name out of the dictionary") whose `count` is not 0, in the order the run wrote them:
`step_index` as above, `step_kind` (`list` or `select`), then the note's values (`reading_id` and
`fact_key`, or `pack_operation_id`; `count`; `passed_over_positions`, and a select step's
`passed_over_slots`). A note that passed over nothing is not listed, and an answer without one is
unchanged; a stream that could not be read, or a line of a step's start or of such a note that
does not decode, is `passed_over_unread` with the read's outcome, as `unresolved_readings_unread`
is.

**Live pools.** Workflow #390 POOL-1 (forced compromise S-04): a `ledger_fact` pool takes its
data from readings. A reading, or an adjustment write, of the key the pool observes in the
run's instance scope is published like any other, with its empty `invalidate_on`, and is the
pool's base: its value at its observation time. The next reading or adjustment of the key
resets the base; no input invalidates it. The pool's value at an evaluation is that base
projected by the pool's regeneration rule (`contracts/scheduling/README.md`, "Pool
Projection": each complete period since the observation adds `amount`, up to `capacity`), as
long as the record is unexpired, at least the pool's minimum confidence and an integer within
`0..=capacity`; regeneration never revives an expired record. Such a record needs no input
invalidation: `pool_fact_invalidation_binding_missing` holds only for a record of the key that
is not a package reading or adjustment the Runtime published (its `source_detector` starts
with `resource_reading:` or `resource_adjustment:`), or that lost its native instance binding
(`docs/live-fact-pools.md`). A pool without a usable record asks for a reading: the task its
projection gates raises the fact refresh's demand for the key ([scheduling/README.md](scheduling/README.md),
"Fact Refresh"). A resource target on the pool reads the same projected inventory
([resource-targets.md](resource-targets.md)). An adjustment write keeps D2-S3's value (the
base's value plus or minus the amount, observed at the confirmation): regeneration between the
base's reading and the confirmation is known only from the next reading.

## Adjustments

Workflow #384 D2-S3 (`rd-1009/d2/model-d2-fact-refresh.md` §3.6). An operation that changes a
resource declares it, and the Runtime keeps the instance fact up to date from what the screen
shows after the operation; the amount is never written in the package.

### Declaration

`resource_adjustments` is an optional top-level family of an operation `task.json`, beside
`resource_readings`:

```json
"resource_adjustments": [
  {"id": "spent", "fact_key": "resource.credits", "operation_id": "buy"},
  {"id": "gained", "fact_key": "resource.points", "operation_id": "buy",
   "amount": {"target_id": "ocr/points_delta", "direction": "gain"}}
]
```

| Field | Rule | Rejection @ pointer |
| --- | --- | --- |
| the array | `1..=16` entries; the task declares `scheduling_outcome` | empty or longer: `InvalidValue` @ `/resource_adjustments`; no outcome: `MissingField` @ `/scheduling_outcome` |
| `id` | the identifier rule of a mark's `id`, unique in the task | `InvalidValue` @ `/resource_adjustments/<i>/id` |
| `fact_key` | the key rule of a mark (`resource.` or `inventory.`); one operation adjusts a key at most once; without `amount`, the task has a mark of the key (one that writes it, as `fact_key` or as `capacity_fact_key`); SCH-M CF-2: not the key of a completion-time (`timestamp_ms`) mark, with or without `amount` | `InvalidValue` @ `…/fact_key`; a completion-time key: `InvalidValue` @ `/resource_adjustments/<i>` (the shared rule's reason `resource_declaration_invalid`) |
| `operation_id` | an operation of the task | `InvalidValue` @ `…/operation_id` |
| `amount` | absent: the new value is read after the operation (a mark of the key); present: `{target_id, direction}` only | an amount source other than `target_id` (a constant, for example): `UnknownField` @ `…/amount/<member>` |
| `amount.target_id` | an identifier like `id`, exactly one entry of the task's own `ocr_targets`; the same target qualification as a mark's (`target_not_ocr`, `target_locates_text`, `target_personal`) | `InvalidValue` @ `…/amount/target_id`; cross-reference: `package_invalid` naming `…/amount/target_id` |
| `amount.direction` | `consume` (subtracted) or `gain` (added) | `InvalidValue` @ `…/amount/direction` |

The family is accepted in task schema `0.8` and `0.9` only (`UnconsumedField` @
`/resource_adjustments` otherwise); a Runtime older than the family refuses it with
`UnknownField`. The value rules are the shared `validate_resource_adjustments` in the contract
crate (`resource_adjustment_*` and `resource_adjustments_count_invalid` reasons); the kernel
refuses a program that breaks them with `contained_task_resource_reading_invalid`, the reason as
detail. A startup or return-home package and a prerequisite package that declare adjustments are
refused as for readings (`resource_adjustments`).

An amount is the change the screen shows, read on the confirmation frame by the OCR target and
the reading parser: the trimmed text, at most one sign of its direction (`+` for a gain, `-` for
a consumption), then ASCII decimal digits in `0..=2^53-1`; its confidence must be present and
at least the OCR target's `minimum_confidence`.

### Kernel

- **Confirmation.** When a step's operation succeeds (its `StepFinished` with the page it
  reached: a page-graph postcondition, a linear arrival), and the operation declares
  adjustments, the kernel records the in-memory trace
  `ContainedTaskTrace::ResourceAdjustmentConfirmed { captured_at, operation_label }` for the
  frame it arrived on, and hands that frame to recognition for each amount; the run does not
  wait. That is the frame captured last, or (Workflow #522 BOOK-RB) an earlier one where a mark of
  the page it arrived on declares an `agreement`, whose other frames were captured since; the host
  takes the last frame and any frame handed to recognition since the run's last effect, and refuses
  any other as before. Until then a mark with an `agreement` on the page an adjusting operation
  arrives on failed the run (`contained_task_resource_reading_frame_mismatch`). An operation whose effect is not confirmed (a failed, retried or unconfirmed attempt)
  confirms nothing; nor does (Workflow #463 K2, since 0.12.61) a linear operation that arrives on
  an ending page ([linear-steps.md](linear-steps.md), "Endings").
- **Join.** A successful run joins, after its readings and before `Finalizing`, within the same
  join timeout, each confirmation in order: `ContainedTaskTrace::ResourceAdjustments
  { captured_at, adjustments }`, each adjustment with its amount (value and confidence) or the
  `reading_problem` it gave no amount for. An amount's evaluation is recorded on the
  confirmation frame. A run that fails or is cancelled joins and writes nothing.

### Host

- **The plan.** When the last confirmation is joined, before `Finalizing`, the host reads each
  adjusted key's current record (under `fact_write_gate`) and decides, confirmation by
  confirmation in order:
  - Without `amount`: a reading of the key that held on the confirmation frame or later is the
    new value and the adjustment writes nothing. Without one, the key's record is dropped and
    the adjustment is `fact_adjustment_skipped` (`after_read_missing`). What such a reading does for
    the key's resource book: "Bookings" below, *Read back*.
  - With `amount`, in this order: an amount that gave no reading is
    `contained_task_resource_reading_unresolved` (warning; `reading_id` is the adjustment's id;
    MARK-LOUD, a reading left unresolved as a mark's miss is, [Host](#host))
    and `fact_adjustment_skipped` (`amount_unresolved`), and the key's record is dropped; a
    reading of the key on the confirmation frame or later, or a current record observed after
    the confirmation or published after its step, is `newer_observation`; no current integer
    record is `base_missing`; an expired one `base_expired`; a result below zero is
    `fact_adjustment_underflow` (warning) and the key's record is dropped. Otherwise the
    adjustment writes the key: the current record's value plus or minus the amount.
  - The current record is the latest of the key's record before the run, the run's readings of
    it before the confirmation and the run's earlier adjustment writes of it.
  - A key whose record is dropped keeps none of the run's records of it.
  Each adjustment's outcome is one task diagnostic row of kind `error`
  (`TaskDiagnosticErrorData::Recognition`, phase `post_admission`, the amount's `target_id`) on
  the confirmation frame, as a mark's miss is. `fact_adjustment_skipped` and
  `fact_adjustment_underflow` carry `instance_id` (the run's instance alias), `fact_key`,
  `adjustment_reason` (skipped only) and `task_id` (the package's entry task). The run succeeds
  in every case.
- **The write.** An adjustment write is one `fact.published` with one record, published in
  stage 2 below:

| Field | Value |
| --- | --- |
| `scope`, `key`, `schema_version`, `resource_bundle_hash`, `invalidate_on` | as a reading's |
| `content` | inline `integer`, the current value plus or minus the amount |
| `observed_at_unix_ms` | the confirmation frame's device capture time |
| `expires_at_unix_ms` | the adjusted record's own (a change never extends a fact's freshness) |
| `ttl_policy` | `{"minimum_ms": expires - observed, "maximum_ms": expires - observed, "source": "detector_contract"}`, none for a record without expiry |
| `confidence_milli` | the lower of the adjusted record's and the amount's |
| `source_detector` | `resource_adjustment:<entry task id>/<adjustment id>` |
| `source_snapshot_id` | `run:<run id>/frame:<frame id>/<adjustment id>/base:<event id>`: the run, the confirmation frame and the `fact.published` of the adjusted record |

- **The drop.** A dropped record is one `fact.invalidated` of the key's record from before the
  run, triggered by the confirmed step's `task.step_finished` (an adjustment invalidation, see
  [instance-fact-store.md](instance-fact-store.md)); a key without such a record, or whose
  record is newer than the confirmation, is left as it is.

## Bookings

Workflow #522 BOOK-B2 (since 0.12.182; `package` revision 54; the owner's plan for v1.0.0, the
coordinator's rulings of 12-20). A package whose spending and gaining are fixed declares what a run
that succeeded changed, and the Runtime books it on the instance's resource book `session.book`
([instance-fact-store.md](instance-fact-store.md), "Resource book facts"), never on the reading key
itself. The scheduler reads the book of an instance only while `scheduling.resource_book.enabled` is on
for it (Workflow #522 BOOK-B4a-3, since 0.12.190; off by default; *Read by the scheduler* below).

```json
"resource_bookings": [
  {"id": "spent", "fact_key": "resource.neutral_a", "direction": "consume", "amount": 30,
   "per": {"operation_id": "confirm"}, "on_outcomes": ["done"], "max_runs": 8},
  {"id": "got", "fact_key": "inventory.neutral_b", "direction": "gain", "amount": 1,
   "per": "run", "on_outcomes": ["done"], "max_runs": 8}
]
```

- **Declaration.** Task schema `0.9` and a `scheduling_outcome`; 1 to 16 entries, each of exactly
  these members: `id` (the mark's identifier rule, distinct from the task's marks', adjustments'
  and lists' ids), `fact_key` (the mark's key rule, not a completion time's key), `direction`
  (`consume` or `gain`), `amount` (a constant, `1..=2^53-1`: an object's members are unknown),
  `per` (`"run"`, or `{"operation_id"}` naming one operation that is no `read_list` and no `wait`
  step), `on_outcomes` (1 to 8 distinct keys of the task's mappings that are not `busy`) and
  `max_runs` (`1..=1000`, the most runs booked on one reading). Two bookings of one key counted
  alike are refused (`booking_key_duplicate`), and so is a booking counted on an operation that
  adjusts its key (`booking_adjustment_overlap`). The declaration gate refuses at the member
  (`resource_declaration_invalid`), admission with `contained_task_resource_reading_invalid` and
  `<id>:<member>` or `<id>:<rule>`, by one rule (`validate_resource_bookings`). A recognition
  maintenance package that books is no reader (`reader_problem` `bookings`); a startup package or
  a ladder rung that books is refused (`contained_task_resource_reading_run_kind_unsupported`), and
  so is a layer that books (a prerequisite or return-home package, a request's entry recovery
  package: the layer's own refusal, the word `resource_bookings`), never admitted with its bookings
  left unbooked.
- **Counting.** A confirmation is an adjustment's: the operation's step finished on its arrival
  (`ResourceBookingConfirmed`, in memory only, on the frame it finished on); a linear step that
  arrives on an ending page confirms nothing. A confirmation that does not match its frame is the
  book's alone: the run goes on, its own bookings book nothing and their rows stop.

  Turns (Workflow #522 BOOK-B4b-1; the coordinator's rulings of 12-26 on B4b, question 5). A run may
  make several turns, and a booking counts them only where each turn confirms what it counts. The
  kernel reads from the package how it makes its turns:

  | The package | A booking per confirmation | A booking per run |
  |---|---|---|
  | 1. takes no number of turns: a run is one turn (a constant press count is part of it) | books | books |
  | 2. as 1, but may do one of its operations again, up to a constant cap above 1 (`max_repeats`, an operation's `max_runs`): the cap says at most how often, not how often | books | does not book |
  | 3. makes them one after another: the rounds of a `loop`, or designated effects whose `max_repeats` is read from `run_cap` or a stored fact | books, on an operation of the loop's body or on such an effect; on any other, not | does not book |
  | 4. sets the number on one page and confirms once: `presses` read from `run_cap` or `{"maximum": true}`, a select step whose policy reads `run_cap` or `spend_bounded` | does not book | does not book |
  | 5. goes by another value that may be a number of turns, so how many it made is not known: any other value of the dispatch, wherever the package reads it (a variable of any type, a capability's parameter, another schedule value; in `presses`, `max_repeats`, a select step's policy, the page its scan seeks); a stored fact in `presses` or in a select step's policy; an external step, with a `{var:<name>}` argument or without one | does not book | does not book |

  Rows 2 and 5 hold for every run, and so does row 3 where a stored fact gives the cap. Rows 3 and 4
  otherwise hold for a run that may make more than one turn: one its dispatch told a `run_cap` other
  than 1 or `spend_bounded` `false`, and one no policy dispatched; any other run of them made one turn
  and books as row 1, or as row 2 with such a cap too. What is not booked is never booked as one turn:
  it stops the row ("Stopping" below, `turns_uncounted`). The declaration is not refused.

  A select step, then, by what its policy goes by (a name chooses which, or a multiplier by its name):

  - a value of the dispatch, a variable's option among them: not counted, whatever the run was told
    (row 5; `run_cap` and `spend_bounded` alone say the turns, row 4);
  - a stored fact, a balance or a stock, or a loop round's own reading in its place: not counted
    (row 5);
  - its frame and what the policy itself writes down (a name, an order), nothing else: counted
    (row 1), as it chooses the same thing every run.

  The kernel does not see that a package of the last kind chooses a multiplier by what its page shows,
  nor that a page graph goes round by itself with no cap declared. **A package that chooses how many at
  once by a reading or by what its page shows declares no `resource_bookings`**, and one that goes
  round books per confirmation, never per run.
- **Not confirmed** (Workflow #522 BOOK-B4b-4a, since 0.12.198). A press may take effect though its page
  did not come in time. What it took is then in no confirmation, so where a run that succeeded went on
  from such a press its turns are not counted, and it ends the row `turns_uncounted` ("Stopping" below).
  It went on from one when

  - it tried a step again (`retryable`) after an attempt that had pressed, whether or not a later attempt
    was confirmed. An attempt that pressed nothing (its guard refused) is none, nor is one whose page came
    late, before another press;
  - it left a step with no confirmation of its operation, where a booking counts that operation or an
    adjustment reads the amount it moved; or
  - a round of `again` did not take.

  Which keys: one booked per confirmation, or adjusted by the amount shown, when the press was of that
  operation; one booked per run when it was of any operation of the package, since the declaration does
  not say which one changes the key; after such a round of `again`, every key the package books or adjusts
  by the amount shown. A key it leaves to its own reading ("Read back" below) is never one: that reading
  is the balance, whatever was pressed before it. **A press the run ends on, on an ending page, is not one
  either**: the run books what its package's `on_outcomes` says of that end. Each retry that pressed thus
  costs a reading of the key.

  It holds only while `scheduling.resource_book.enabled` is on for the instance, read as the run ends.
  Off, the book is written as without this rule, and what it holds is doubted in memory
  ([instance-fact-store.md](instance-fact-store.md), "What a row cannot be trusted for").
- **Booking.** A run whose terminal is a success on an outcome every booking of the key lists books
  its changes in the order they were confirmed (a booking of the run at the run's end) on the row
  in force that rests on the record the key held before the run. A run counts once even with no
  change. Past the fewest `max_runs` of the key's bookings the row ends (`max_runs`); a step out of
  range, below 0 or past the largest integer, ends it (`underflow`, Warning
  `resource_book_underflow`). A booking `per` `"run"` is booked at the run's end, after every
  reading of the run: a package that reads the key after the effect it books (a page that shows the
  balance once the claim is made) opens its row on a reading that already holds that change and
  books it twice; such a key is booked per confirmation of the operation before the reading, or
  not at all. **A consumption is counted on the operation that is confirmed once the amount is gone
  from the key**, never on an earlier one (a start confirmed, its cost taken at the settlement): it is
  taken off at that confirmation, and a key that regenerates and is full until the real deduction would
  be booked with what comes back from the one to the other, above what it holds.

  What regenerated (Workflow #522 BOOK-B4b-2, since 0.12.193; the coordinator's rulings of 12-26 on B4b,
  question 6). Of a key whose regenerating pools all have one rule and one capacity `C`, all of exactly
  the run's instance's scope ("Reconciliation" below, "A regenerating key"), what came back since the row
  was last set is booked as well, before each change of the run and up to its end, whether the run
  changes the key or only counts; on a row no run booked on yet, the run's own new one or one the head
  of its chain opened ("In a chain" below), since its reading was observed. Each stretch
  between two changes counts its whole periods and drops the rest, so each entry may leave out up to
  one period and never adds one; a value below `C` comes back up to `C` and no further, one at or above
  it does not. A gain of the run counts here as if it had come when the run began, since it may have, and
  a loss at its confirmation; a confirmation is never later than the run's end. The rule and the
  capacity are those of the catalog in force at the run's end. A capacity read from its fact counts
  only from when the fact has held it, the observation of the first of its records that read it without
  another between: a smaller one before may have held the key back (a level gained raises the capacity
  and refills nothing), so nothing is booked of the time before, and a record that reads the same
  again changes nothing. So the row holds no more than the key does while its bookings are right and
  the catalog's rule, with a capacity the catalog itself writes, is what it was when the row was last
  set: a catalog that changed them since counts by the new ones over the whole of that stretch, and a
  faster rule or a larger capacity may then book more than came back, until the key's next reading. On
  the same terms `spendable`, which leaves out the gains no reading showed, holds no more even where a
  gain never came. The row's `regenerated` says how much was booked so. Of a key that pools of
  different rules or of a wider scope regenerate, of one whose capacity cannot be read, and while no
  catalog is in force, nothing is booked so: the row holds the changes alone, below what the key holds.
- **Adjustments** (the coordinator's rulings of 12-20, rulings 1 and 5). An adjustment writes its
  key exactly as without a book. When the key's row in force rests on the record it adjusted, its
  change (the amount the screen showed) is booked on the row too, whichever package adjusts and
  whether it books or not, and the row then rests on the write; its base stays the reading it
  opened on. A write is never a reading: no row opens on it and it is never compared; a real
  reading that later replaces it is compared with the row's value ("Reconciliation" below). A
  key its run's catalog task changes, or a run of no catalog task, stops the row instead.
- **Opening a row** (rulings 2 and 6). With no such row, a run that books the key opens one only on
  a real reading (a reading mark's record the Runtime published, never an adjustment's write or a
  client's publication) that has not expired: the run's own reading of the key (only the changes
  confirmed after it are booked), or a reading observed after everything else that moved on the
  instance (this start, the begin of every other run and activity on it, the last input no run
  sent and the last takeover, until its resume, or its deadline when no resume came before it:
  the second fix round's ruling 13) while no takeover holds it, and after books came into use on
  this host. Otherwise the run books nothing and runs as without a book. A run's own reading of a
  key it did not book, when the run may have changed the key after it (it books the key, its
  catalog task consumes or produces it, it adjusts it, or it is a run submitted from outside),
  gets an ended row on the run's last record of the key (`run_unbooked`), so no other run opens a
  row on that reading (the second fix round's ruling 11); a recognition maintenance package's
  reading opens rows as before. When such a run books nothing and its instance holds no book, no
  book is made for it: its end is a move of the instance instead, in memory, at the end and never
  before that reading, so no reading observed until then opens a row and the next real reading
  opens one as before (the coordinator's rulings of 12-20, ruling 19). One such run opens a row on its
  own reading all the same: "Read back" next.
- **Read back** (Workflow #522 BOOK-RB; the coordinator's rulings of 12-27 on B4b, supplement I). A
  package that takes an amount it does not know, one confirmation for as many rounds as the game was
  set to, books nothing. It shows the balance instead: every operation that changes the key declares a
  `resource_adjustments` entry without `amount`, no booking names the key, and the package reads the key
  on a page it passes after the last of them. A scheduled run of it that succeeded then opens a new row
  on its own last reading of the key: `runs` 1, `first_run` and `last_run` the run, no gain and no loss,
  the value the reading (with what the key regenerated from that frame to the run's end, "What
  regenerated" above), whatever its catalog task changes and however many turns it was told.

  **Only when that reading was taken after the last press of each operation that changes the key,
  confirmed or not.** A press that took effect while its arrival was never confirmed, on a run that went
  on and ended well, would leave an earlier reading above what there is. The host compares places, no
  clock: how many frames the run had handed to recognition when an effect of such an operation completed
  (an operation without one, a `wait` or a `read_list`, counts from the start of its step), and the
  place of the frame that gave the reading, which must be that one or a later. A run that pressed none
  of them opens the row too: the balance never moved. The rest is as for every row: the reading is still
  the key's record, unexpired, cleared by no reset, with nothing else moved on the instance since the
  run began.

  Everything else ends as without this rule: an adjustment of the key with an `amount`, or a booking of
  it, in the same package; an external step anywhere in it (what its runner took is not in the package);
  a reading that did not come (the key's record is dropped, "Adjustments" above, and no row rests on
  it); a run that did not succeed; one that ended on an outcome its package marks `busy`
  ([resource-declarations.md](resource-declarations.md), "Busy outcome mappings"), however few it
  pressed, since the activity still going on there, its own or an earlier run's, takes more after the
  reading; one submitted from outside. **It holds only while
  `scheduling.resource_book.enabled` is on for the instance**, read as the run is dispatched: off, such
  a run brings no books into use and its end writes what it wrote before.

  For the package: read a page that only appears once the settlement is closed, or give the mark an
  `agreement`, so that the balance shown is the new one. A stale one is not found by whichever reading
  comes next: of the runs of such packages only a reading taken before the run's first press of the key,
  or by a run that pressed none, is compared with the row ("Reconciliation" below), and else the reading
  of another package. So **read the key once before the first press too**: each run then checks the row
  the run before it left. A key that such packages alone read, each only after its press, is never
  checked.
- **Stopping.** Every other end (a failure, a cancellation, an end by a condition, a reading the
  store refused, an outcome a booking does not list), a run of a scheduled task whose catalog task
  consumes or produces the key's pool with no booking of it (ruling 12), but for a chain's head that
  hands the key on ("In a chain" below) and a run that read the key back ("Read back" above), and an
  adjustment of a key
  with no booking whose run cannot book it ends the row in force that rests on the record the key
  held before the run (`run_unbooked`). Which keys its catalog task changes is read from the catalog
  its dispatch was judged by, noted then, and from the one in force at its end (Workflow #522
  BOOK-B4b-1), so a catalog changed while it ran hides none; when the first could not be read, the
  run ends every row in force of a key it does not book. A run that succeeded on an outcome each
  booking of the key lists, but made turns one of them does not count ("Counting" above), ends that
  row `turns_uncounted` instead, and so says the ended row its own reading of the key gets ("Opening
  a row" above). So does one that went on from a press no page confirmed ("Not confirmed" above); there a
  row no run had booked on, one the run would have opened itself or one the head of its chain opened, ends
  as the run's own (`runs` 1), with what it did confirm, so that the key is not known until it is read:
  ended with no run on it, it would say nothing, and the record it rests on would stand for what there is.
  A run of no catalog task submitted from outside (a
  client's, the Lab's `run start`) ends every row in force of a key its package does not book
  (ruling 3). A run the Runtime starts itself (a startup package, a return home when idle or on a
  ladder, a ladder's other rungs) books nothing and stops nothing, as a layer of a scheduled run
  does not (the second fix round's ruling 12): such a package may not book, so it is taken to
  change no resource, and a change it makes all the same shows as drift at the next reading. A run
  that failed at its entry (it checked its entry and its main package never started) changes
  nothing.

  A row on which no run booked yet (Workflow #522 BOOK-B4b-4b, since 0.12.198). A run that ends one,
  the one it would have opened itself or the one the head of its chain opened, ends it as its own
  (`runs` 1, the run its first and last, nothing of it booked), whatever ended it: a failure, an outcome
  not listed, a step out of range, an end without a terminal (next). The reading such a row rests on is
  of before the run, and no dispatch is counted against it where the head took it on its way, so a row
  that said nothing would leave what there was before the run spent to be spent again; as the run's own
  it leaves the key not known until it is read. The ended row a run leaves on its own reading, so that no
  other run opens one there ("Opening a row" above), stays with `runs` 0, and an evaluation reads that
  reading as it is. **It may be of before the run spent**: a run that was not told its turns (a step of a
  chain after its head, and just as much a task of its own that writes no reserve on the pool and is under
  no line of it), that reads the key on its way, then takes some of it and ends on an outcome its booking
  does not list, or with turns that cannot be counted, leaves the amount from before what it took. No
  dispatch is counted against that reading, whichever switch is on, so what is dispatched next is judged by
  it, once: until the key is read again. (A run that was told its turns itself leaves the pool unread, as
  ever.) Two things keep a package out of it, and they are not alike:
  - *to list every outcome it may end on after it spent* helps against an outcome not listed, and against
    nothing else;
  - *to read the key again after its last press* helps against both. Where its turns may be such that they
    cannot be counted ("Counting" above) only this does: the row ends whatever outcomes are listed.

  A run that ends without a terminal (Workflow #522 BOOK-B4b-4a, since 0.12.198). The book is written
  beside the run's terminal ("Writes" below), so such a run would leave every row as it was, whatever it
  took: one whose lease is gone when its end begins, one whose failure writes none
  ([policy-suspension.md](policy-suspension.md), "A failure without task evidence"), one whose terminal
  the Runtime could not write, and one a panic ended. Once its own package's run had begun, unless it
  failed at its entry, it ends **every** row in force of its instance (`run_unbooked`, by the run), since
  nothing says which keys it changed: before its lease ends, where the run ends it itself, and else as its
  execution is left, whichever way that is. A run the Runtime starts itself ends none, as above. It holds
  only while `scheduling.resource_book.enabled` is on for the instance, read then; off, nothing is written
  and what the rows hold is doubted in memory, and so it is where a panic ended the run
  ([instance-fact-store.md](instance-fact-store.md), "What a row cannot be trusted for"). A run a stop of
  the Runtime cut off needs none of it: the next start ends every row.

  The start ends every row in force of every book the store holds, its instance's device attached
  or not (`restart`, rulings 7 and 11); a client's pause of the instance (`takeover`) and every
  input no run sent on it, a client's `Input` and a Lab operation's alike (`outside_input`), end
  its rows in force. No run is named by these, so a row with `runs` 0 keeps that; since 0.12.198 its key
  is not known until it is read all the same, as a step of the chain whose head opened it may have been
  under way.
  An adjustment's write of a key whose row stopped holds nothing of what the row booked, so the
  stopped row goes with it (Workflow #522 BOOK-B4a-1, the coordinator's rulings of 12-26, ruling 3):
  when a run's adjustments wrote over the record a row rests on, the row that run stops, or one
  already stopped before it, rests on the run's last write of the key (`base_event`), whatever the
  run's end, and nothing else of it changes. A row that ended `drift` rests on a real reading and a
  row with `runs` 0 that a run left holds nothing: neither goes with a write.
  A run after a timeline reset of the key, before the key's next reading, books nothing on a row
  based at or before the reset, nor opens one on such a reading (Workflow #522 BOOK-B4a-3; the reset
  as "Not compared" below judges it, by the run's end): what the row holds is of before the reset, so
  the row ends `run_unbooked`, and a step it could not take is no `underflow`.
- **In a chain** (Workflow #522 BOOK-B4b, the chain's head, since 0.12.193; the coordinator's rulings of
  12-26 on B4b). The head of a chain declares in the catalog what the whole chain takes, though it may
  only go to the page and a later step takes and books it
  ([standard-pack-schedule.md](standard-pack-schedule.md), "A chain is judged once, at its head"). A
  scheduled run that succeeded and completed no designated effect, whose package makes one turn a run
  with nothing it may do again (row 1 of "Counting") and neither books nor adjusts a key its catalog
  task changes, *hands the key on* when its task is the head of a chain and the steps after it, by the
  chain links of their triggers ([scheduling/README.md](scheduling/README.md), "Ties and chain heads"),
  directly or further down, among those that run on the instance, are such that

  - each step whose own catalog entry changes the key books it the way the entry says (`consume` for a
    pool it consumes, `gain` for one it produces), and
  - every way on from the head comes to a step whose package books the key the way the head's own entry
    changes it: a claim that only gives does not stand for what the head consumes. Of several steps
    each may be the one that runs, so each must.

  Its end neither books nor stops the key's row, and its own reading of the key is not blocked. With no
  row on the key's record it opens one on which nothing is booked (`runs` 0), where "Opening a row" lets
  a run that books the key open one, for the step after it: the head began after that reading, so that
  step could not open it itself. The step's own end then books, or stops the row, by the rules above,
  what the key regenerated since that reading with it, as on a row the step had opened itself.

  Which task is the head: one that no chain link leads up from, or a business task none of whose links
  lead up to a business task. What a step's package books is read from the packages bound to the
  catalog's tasks, as the Runtime last read their declarations. Where any of it cannot be told (a
  package that could not be read, one whose files changed since, another catalog in force than the one
  the dispatch was judged by), and for a head that did not succeed or did more than the above, the row
  stops as above, and its own reading of the key opens none, on an instance that holds no book too.

  That a package books nothing does not say that it takes nothing, and in two cases the Runtime cannot
  tell, so a package keeps out of them. **A head that takes some of the key itself declares its own
  booking of it, and one that may not declare it ("Counting": how many at once chosen by a reading or
  by its page) heads no chain whose later step books the key the same way**: one that hands the key on
  all the same leaves the row too high until the next real reading, which drifts from it
  ("Reconciliation" below). **A step after the head that changes the key books it, or names its pool in
  its own catalog entry**, which stops the row; one that does neither stands in no chain that books the
  key.
- **Read by the scheduler** (Workflow #522 BOOK-B4a-3, since 0.12.190; the coordinator's rulings of
  12-26). Where `scheduling.resource_book.enabled` is on, an evaluation and the admission of its
  intents read a key at its row's booked value, the spending gates at what they may count on, and a
  key whose row stopped after it booked as unknown, which asks for its reading
  ([instance-fact-store.md](instance-fact-store.md), "What a row says to an evaluation";
  [scheduling/README.md](scheduling/README.md), "Fact Refresh" and "Pool lines"). Everything above and
  below is done the same whether it is on or off, but for "Read back" and "Not confirmed" above and the end
  of a run without a terminal ("Stopping"), which are done only while it is on. BOOK-B4b-3: the evaluator
  can also take a row as covering the runs before it, so a run told its turns no longer costs a reading
  ("Pool lines" there, *A run its row covers*); which rows the Runtime marks so, and where, is the next
  entry's.

  Shown (Workflow #522 BOOK-B5-1, since 0.12.192; `runtime-client` revision 39; the coordinator's
  rulings of 12-26 on B5): a view of the application's pools that asks for it says beside each reading
  what the scheduler reads of its key instead: the booked amount, whether a gain no page has shown is
  in it, the reading it rests on, when it was last set and how many runs were booked, or that the key
  waits for a reading and why ([runtime-interface.md](runtime-interface.md), "The pools of an
  application"; the Lab's `pools`). `current` there stays the reading. The booked amount of a pool that
  regenerates is an estimate on the low side: every entry leaves out the part of a period before it
  ("What regenerated" above), and the next reading may be above it though every booking was right. The
  forward projection and the strategy report go on reading the real readings alone, whatever the
  switch.
- **A row that stands for the runs before it** (Workflow #522 BOOK-B4b-4b, since 0.12.198;
  `actingd-config` revision 77). A run told its turns leaves the pools its task consumes unread, and what
  is spent next waits for a reading. Where `scheduling.resource_book.spending` is on (off by default; it
  does nothing where `scheduling.resource_book.enabled` is off), the Runtime marks a key's row as
  covering the runs before it, at each evaluation and at the admission of its intents, and the spending
  gates go on by the row ([scheduling/README.md](scheduling/README.md), "Pool lines", *A run its row
  covers*). What is spent cannot be taken back, so a row is marked **only when every one of these is known
  to hold**; whatever is not known, not recognised or no longer remembered leaves it unmarked, and the key
  is read once, as without the switch:
  - the row is in force on the key's record, runs booked on it, and nothing is doubted of it
    ([instance-fact-store.md](instance-fact-store.md), "What a row cannot be trusted for");
  - fewer runs booked on it than the fewest `max_runs` declared by the runs on it. One more than that would
    end the row, and a reading is compared only with a row in force ("Reconciliation" below), so at its
    last run the key is read while the row stands: an amount that is wrong by now shows as a drift there. A
    row on which no package declared a booking of the key (read back, or adjusted by an amount shown) has
    its reading's expiry alone;
  - the Runtime has seen it since its first run: what it remembers of the key's latest row names the same
    first and the same last run ("Reconciliation" below, *Proved*). A start remembers none;
  - every package content that booked on it, and that of every chain's head that handed it on, is proved
    for the key on the instance. The one content that opened the row by reading the key back ("Read back"
    above) needs none, since the row's base is its own reading; every other that booked on that row since
    does;
  - the last run on it changed something, or is the one that read the key back. One let through that
    found nothing to do says that the row, or the page, is not what it was taken for;
  - no package on it, a head's included, has a select step, whatever its policy goes by, a shared table
    included: such a step may take how many at once from what it sees, and the match of one multiplier
    says nothing of another;
  - one catalog, the one in force now, has been in force since the row's first run. Another in between
    unmarks the row for good, also when the first comes back: how fast the key returns, how much it holds
    and which task takes it were that other's meanwhile;
  - the key does not regenerate, or all its regenerating pools are of one rule and of the instance's own
    scope, and the capacity, where a fact gives it, has been what it is since before the row was last set:
    a larger one since would have the row's amount come back above what there is;
  - the key's record has an expiry, so that no row stands for ever;
  - every run that goes on on the instance has its lease. One whose lease is gone may have changed any
    key, and says so of the rows only as it ends ("Stopping" above). Until then a row on which no run
    booked yet leaves its key not known either: that run may be the step that takes it.

  *What it costs.* A package content has to be proved for each key by one reading, the one after its next
  run, whenever nothing of it is proved: after a start, after its content changed, after a row it was on that
  no reading was compared with, and after a match in a range too wide to prove it, which of a key that is
  full again whenever it is read is every round ("Reconciliation" below, *Proved*). Where the row ended too,
  as a start ends every one, the key is read once before that run as well: two readings before the first row
  stands. After a drift it is the reading after its **second** run: no row opens on the reading that
  drifted, so the first run books nothing and the reading after it is compared with nothing. Each key is
  read once whenever a catalog of another content is put in force; and every `max_runs` runs, or as its
  reading expires, at the latest.

  *How far it can go wrong.* Between one reading of a key and the next that is compared with its row, the
  instance can at worst have spent more than the row says by **`max_runs` times what one run takes more than
  it declared** (a run of several turns: all of them). The gates hold the row to the reserve or the line,
  not what there truly is: so the true amount can lie that much below it, where without the switch it is
  what one run takes too much. Of a chain in which S steps book the same key (its head among them where it
  books it too) it is `max_runs` − 1 + S runs: a chain is judged once, at its head, which may go on by a row
  one run short of its last, and each of the S then runs. The step past the bound ends the row, so the next
  reading is compared with nothing and only the row after it shows the error ("Reconciliation" below, *A row
  no reading was compared with*).

  *What it does not see.* The declared amounts are the package's word, and these hold only by the next
  match, `max_runs` and the reading's expiry: a price the game changed (an event that doubles what a turn
  takes, an update), since the package's content, by which it is proved, stays the same: the runs until the
  next reading that is compared are booked at the old one (*How far it can go wrong*, above); an amount
  declared too small, of a key that regenerates, where all of it on a row is less than the smallest change
  there, which a match may not show ("Reconciliation" below, *Proved*), so that each later turn leaves the
  row that much too high until the key is read; a package that takes some of a key and declares nothing of it; a balance read back from a
  page that had not refreshed; an operation booked per confirmation that ends the run on an ending page
  `on_outcomes` lists, which books 0 of it ("Not confirmed" above); how many at once a page remembers from
  the last time; an amount that differs by a value the package is given, a stage or an item chosen by a
  variable, though its content is the same; what an activity takes that a run left going on (it ended on an
  outcome marked `busy`, which books nothing and ends the row) once the key was read after that run, since
  the next row rests on that reading; what another instance on which the same account is signed in takes,
  since each keeps a book of its own; and what is spent outside the Runtime. What to look at before
  the switch is turned on: [scheduling/README.md](scheduling/README.md), "Before its rows stand for the
  runs before them".

  *The way back* is one instruction: with `spending` off, the next evaluation marks no row, and each key a
  run told its turns took since its reading is read once. Nothing is left to wait for, unlike with the
  first switch ([runtime-config.md](runtime-config.md), "Resource books").
- **Writes.** In the hold of the fact write gate the run's terminal is committed in, before it;
  the book holds only what was booked, never an amount or a bound the package declared. Nothing of
  the book's path changes a run's terminal, its records or its readings: a write it cannot make
  (the store's refusal, a lock, the clock, a confirmation that could not be counted, a row past
  the format's bound) is a Warning `resource_book_unwritten` naming its cause, and only a fatal
  failure that every other path meets too (a broken store, ledger or lock) latches the Runtime,
  as every fact publication's does, once the run's terminal is committed. No record or log line
  names an amount. A clock that cannot be read when a package that books is first prepared is a
  Warning `resource_book_unwritten` too: books stay out of use, that run books nothing, and the
  next preparation of a package that books tries again (the second fix round's ruling 15). A row
  whose stop could not be written stays in force in the store, so the scheduler takes no row of the
  instance after any `resource_book_unwritten` until its key is read again (the second fix round's
  ruling 18; [instance-fact-store.md](instance-fact-store.md), "What a row cannot be trusted for"). A
  stored book the format cannot read is told once: the first path that
  meets it (a run's end, a stop, the start) replaces it whole by the book it writes, an empty one
  when it writes nothing else, with one Warning `resource_book_record_unreadable` (the second fix
  round's ruling 14).
- **Cost.** Until a book is in the store or a package that books is prepared, nothing of a book is
  noted, read or written; a scheduled run of a package that leaves a key to its own reading brings books
  into use too, where the instance's switch is on ("Read back" above). The switch is read for such a
  package, and (Workflow #522 BOOK-B4b-4a) at the end of a run that went on from a press no page confirmed
  and of one without a terminal, for no other run. A run of a package that books nothing on an instance
  that holds no book reads that it holds none and nothing more, but when it read a key itself it may have
  changed after: then it reads its catalog task's keys when it must and notes the move of ruling 19, and
  still writes nothing. A scheduled run whose catalog task changes a key its package does not book
  reads, in memory, whether it hands the key on ("In a chain" above) and, when it does, goes on as a
  run that books. Once books are in use, and for a run whose package books, a scheduled run's
  dispatch reads its catalog task once in the catalog it was judged by (Workflow #522 BOOK-B4b-1). An
  input no run sent and a takeover read the
  instance's book and stop there unless it holds a row in force (the second fix round's ruling
  16).
- **The Lab's checks** (Workflow #522 BOOK-B6, since 0.12.190). `actinglab standard-pack check` and
  `package bundle --schedule` answer `resource_bookings`, every booking the packages declare, each
  entry as written beside its `package_id`, in the registry's order and then the package's; the
  member is absent when no package books. Since 0.12.202 each entry also says `turn_counting`.
  The check has no dispatch. It applies the run's own rule ("Counting" above) twice to the admitted
  task, once without a one-turn limit and once with it:

  - `countable`: this `per` counts the turns in either case;
  - `policy_one_turn_only`: only when a policy dispatch tells the run to make one turn
    (`run_cap` 1, or no `run_cap` and `spend_bounded` not false). A direct run has no such limit;
  - `uncountable`: neither case lets this `per` count the turns.

  This says nothing of an actual run's confirmations or outcome. Each declaration is judged
  separately; if even one cannot count the turns of a successful run on a listed outcome, the
  run books nothing on **that key**, including its other declarations. Among the checks'
  `warnings`, in order, refusing nothing:
  - `standard_pack_booking_key_unread`, once per package and booked key (`game`, `package_id`,
    `server`, `fact_key`, `json_pointer` its first booking in the entry task): no reading mark writes
    the key, neither one of the package itself nor one of the recognition maintenance package
    `bundle.json` declares for its server, so once the book of the key stops nothing the scheduler
    runs for it reads it again;
  - `standard_pack_booking_amount_differs`, once per rule of `schedule.json` (held or not), side and
    pool (`game`, `path`, `json_pointer` the rule's amount, `task_id`, `package_id`, `pool_id`,
    `fact_key`, `booked_amount`, `effect_amount`): the rule's `consumes` (for `consume`) or
    `produces` (for `gain`) writes another whole `amount` of a `ledger_fact` pool read from the key
    than its package books `per` `"run"`; several entries of the pool on that side are added up, and
    a rule that takes its business part from `pack-catalog.json` is told there. Not compared: a key
    the package also books per confirmation of an operation on that side, an amount that is
    `"pending"`, read from a fact or in thousandths (`expected_amount_milli`), and a pool the rule
    does not name on that side;
  - `standard_pack_booking_turns_uncounted` (since 0.12.202), once per `uncountable` entry
    (`game`, `package_id`, `server`, `fact_key`, `json_pointer` its `/resource_bookings/<index>/per`
    in the package's entry task, counting from zero). The conditional case gives no warning.
    Like the first warning this needs no `schedule.json` in a root check. The bundle lists and
    warns only with `--schedule`; when it defers to a root check only that check warns.

  `actinglab package dry-run` books nothing and adds nothing up: its answer, its result file's
  `simulation` and the details of a refused decision carry `resource_bookings` `{executed: false,
  pending_real_execution: true, bookings}`, the entries as declared, which only a real run books
  (absent for a task that books nothing), and `post_admission_ocr.pending_real_execution` is `true`
  as for a task with marks.

### Reconciliation

Workflow #522 BOOK-B3 (since 0.12.182; the coordinator's rulings of 12-20 on B3). Each real reading
a successful run publishes (a package's reading mark, a recognition maintenance package's, a direct
run's) is compared with its key's row when that row is in force on the very record the reading
replaces: the run's first record of the key. An adjustment's write and a client's publication are
no reading and are never compared, and a reading that follows the run's own write of the same key
in that run (an adjustment's) replaces that write, not the row's record: it is not compared. The
record a reading replaces is read once before the run's first record is published, not in the hold
of the reading's own publication: a client's publication of the same key between the two may pair
the reading with the wrong row (rare, and it tells or misses a drift, changing no reading; the
coordinator's rulings of 12-20 on B3, ruling 32).

- **Expectation.** The row's value `V`; when the run books the key itself, each change of its
  bookings confirmed on or before the reading's frame, at that confirmation's frame, `d_1 … d_n`
  (a booking `per` `"run"` is booked at the run's end, after every reading, and a change confirmed
  after the frame is booked on the row the reading opens, as above). When a confirmation of such a
  run could not be counted, the expectation is unknown and nothing is compared; nor is it known
  (Workflow #522 BOOK-B4b-1) when turns a booking of the key does not count ("Counting" above) may
  have been made by the reading's frame: a booking of the run, or one whose operation was confirmed on
  or before it; nor (Workflow #522 BOOK-B4b-4a) when a press no page confirmed may have changed the key by
  then ("Not confirmed" above): the reading's frame is a later one than the last before the first such
  press. A key that no
  `ledger_fact` pool which regenerates reads must read exactly `V + d_1 + … + d_n`.
- **A regenerating key** (the coordinator's rulings of 12-20 on B3, rulings 22 and 28; wide rather
  than a false drift): a key whose regenerating pools all have one rule (`amount` every `per_ms`)
  and one capacity `C`, all of exactly the run's instance's scope, must lie between two bounds,
  each walked forward from the row's `as_of` through each change at its frame's instant to the
  reading's frame. On each stretch a value below `C` regenerates, up to `C` and no further, and a
  value at or above `C` does not; then the change is added, which `C` never holds back. The lower
  bound starts at `V` and counts each stretch's whole periods, none before the capacity's fact has held
  `C` ("What regenerated" above). The upper bound starts at `V` less the
  row's `regenerated` (Workflow #522 BOOK-B4b-2: what was booked of regeneration is not counted twice),
  with the most that could have regenerated between the row's base and `as_of` (its periods rounded up)
  and one period more, not held to `C` (the row holds only sums, and a gain may have taken the value
  past `C` after it regenerated), and counts each stretch's periods rounded up. When in its run a change
  happened is known only as after the run began and by its confirmation, so the lower bound regenerates
  as if the run's gains had come, and the upper as if its losses had, when it began. The rule and the
  capacity are read from the catalog in force at the run's end, the capacity as an evaluation reads it
  (the number the catalog writes, or its capacity fact with its offset). When pools that regenerate and
  pools that do not both read the key, the regenerating pools' rule is the key's.
- **Not compared.** A key that pools of different rules regenerate; one that a pool of a server's
  or a game's scope regenerates, which counts as wider than the instance whichever instances it
  covers; and, silently (no warning: none of them is a failure), every key while no catalog is in
  force, one whose capacity fact gives no capacity, and one whose rule has a `per_ms` of 0. Such a
  reading replaces its row's record as any reading does, and nothing checks the book of such a key.
  Nor, silently, a key a timeline reset cleared between the row's base and the reading (Workflow
  #522 BOOK-B4a-1, the coordinator's rulings of 12-26, ruling 6): an event of the catalog in force
  that covers the instance and whose `invalidates_fact_prefixes` cover the key occurred at or after
  `base_observed_at` and at or before the reading's frame, as an evaluation judges a reset. The
  row's value is of before the reset, so the reading is neither a drift nor a match; a row that
  opens on it is compared at the next reading as before. Nor, silently, a key the run leaves to its own
  reading ("Read back" above) when it pressed for the key before that reading, at the places that rule
  goes by: by how much it changed is not known, so a lower balance is no drift. A reading it took before
  its first press, and any reading of a run that pressed none, is compared as before.
- **A match** changes nothing: the run's end goes on as above, the reading the key's new base on
  which a row opens when it may. Since 0.12.205 (Workflow #515) it is told, whether the instance's
  switch is on or off: one Info `resource_book_matched` per key, under the run's links after its
  terminal, a `runtime.lifecycle_observed` of the phase `device_state_observed` and no failure, with
  `alias`, `fact_key`, `operation`, `match_exact` and `first_run_id`, the first run that booked on the
  row (absent while none did). No amount, no count and no instant is in it. So a reading of a booked
  key that has neither this record nor a drift's was not compared ("Not compared" above).

  `match_exact` is true where one value alone would have matched and the reading was it, as of a key that
  does not regenerate. It is false where the reading lay within a range, as of a key that regenerates,
  whatever it read there, and **such a match does not by itself say that the booked amount is right**: it
  may be wrong by as much as the range is wide, and of a key that was full when it was read by as much as
  may have regenerated since the row's base, so after long enough by any amount, however narrow the range
  ("Proved" below says when such a match shows more).

  With the switch off two readings are compared, and told as a match or a drift, that are not compared
  with it on: one a run took after a press no page confirmed ("Not confirmed" above), and one a run that
  leaves the key to its own reading took after it pressed for the key ("Read back" above). And a run that
  ended without a terminal leaves its rows in force then ("Stopping" above), so the next reading is
  compared with them. Of a key that regenerates, such a reading may match by chance.
- **A drift** ends the row (`end_reason` `drift`, `end_by` the run whose reading it was, its
  identifier's text), resting on the reading (`base_event`), so no row opens on that reading; the
  next real reading of the key opens one as before, a later reading of the same run included. The
  row keeps its sums, runs and `as_of`. Drifts in a row are not counted, no amount is
  learned and no declaration changes. One Warning `resource_book_drift` per key, under the run's
  links after its terminal: `alias`, `fact_key`, the row's `booked_runs`,
  `base_observed_at_unix_ms`, `book_as_of_unix_ms`, `first_run_id` and `last_run_id`, and
  `drift_by`, the reading less the expectation's upper bound when above it, less its lower bound
  when below. The reading and the expectation are in no failure record (the reading is in its own
  fact record); the daemon's log line names the code, the operation, the instance and the key, no
  number.
- **Proved** (Workflow #522 BOOK-B4b-1; the coordinator's rulings of 12-26 on B4b, question 4). A
  comparison has three ends: a match, a drift, and none made, which is never a match. A match proves,
  for the key on the instance, every package content that booked a change on the row since it opened,
  and the content of the reading's own run when the expectation held a change of it; a run that
  counted and booked no change proves nothing. A drift takes that back from every content that booked
  on the row and from the reading's own (from every content of the key when who booked on the row is
  not known). It is kept in memory alone: a start knows none, a package whose content changed is
  another content, and a write of the book the store refused proves nothing and still takes back.
  Since 0.12.198 (Workflow #522 BOOK-B4b-4b) an evaluation and the admission of its intents go by it where
  `scheduling.resource_book.spending` is on ("Bookings" above, *A row that stands for the runs before
  it*); no view does.

  The content of a chain's head that only handed the key on ("In a chain" above) is kept with the row it
  opened or left, and proved and taken back with the others (Workflow #522 BOOK-B4b-4a, since 0.12.198):
  that it took nothing is shown by a match alone, and a head whose package changed is another content, not
  covered by what its step or the head before it proved. It booked no change to measure a range by (below),
  so the smallest change any run booked on the row stands for it, and where none did it is not proved. A
  row a run opened on a reading of its own holds no head from before that reading.

  What else is kept of a key's latest row (Workflow #522 BOOK-B4b-4a), by which the Runtime marks a row as
  covering the runs before it ("Bookings" above, *A row that stands for the runs before it*):
  - *the content that opened it by reading the key back* ("Read back" above). It is said at that run's end,
    never read off the row: a run that books and confirmed nothing leaves the very same one, its base taken
    before what it did. Such a run booked no change, so its content is never proved by its row and has
    nothing to be proved of: that row's base is the run's own real reading, taken after its last press.
    The mark exempts that content, whoever books on the row after it: a row no other run
    booked on since needs no proof at all, and one that packages which book went on with needs every other
    content on it proved, never that one, or it could never be marked. A run that books and changed nothing
    is not exempt;
  - *the latest run that booked on it*, and whether it booked a change;
  - *the fewest `max_runs`* declared by the runs that booked on it (since 0.12.198);
  - *whether a reading was compared with it* since a run last booked on it or handed it on (next);
  - *whether a package on it has a select step*, a head's included. How many at once such a step chooses may
    follow what its page shows, or a shared table that is no part of the package's content;
  - *the catalog in force* at the end of every run on it, by its hash: none once two differ, one is not
    known, or (since 0.12.198) another was put in force while the row stood.

  A row this memory did not see from its first run on holds a content that is not known, which is never
  proved.

  **A row no reading was compared with** (Workflow #522 BOOK-B4b-4b, since 0.12.198). A proof is of what the
  package took then; that it still takes as much is shown only by comparing each later row too. A reading is
  not compared with a row that stopped before it, whatever stopped it ("Stopping" in "Bookings": a failure, an
  outcome not listed, turns that cannot be counted, a step out of range, a run past `max_runs`, a takeover,
  an outside input, an end without a terminal), with one whose record something else replaced or a reset
  cleared, nor where the rule or the run's own changes are not known ("Not compared" above). So once another
  row takes the place of one no reading was compared with since it last changed, what was proved of every
  content on that row, a head's included, is taken back, as by a drift (every content of the key where one on
  it is not known). The next reading that matches proves each again: one reading more, and never more than
  without the switch.

  A regenerating key (Workflow #522 BOOK-B4b-2; the coordinator's rulings of 12-26 on B4b, 21:12, G)
  matches anywhere in its range, so a match proves a content only where the range is narrower than the
  smallest change that content booked on the row, the reading's own run's changes included: there one
  change booked too few or too many would have been a drift. Where it is not, the match counts as no
  comparison for that content: it does not prove it, and (since 0.12.198) what was proved of it before is
  taken back, since a price that is wrong by now would not have shown, as of a key that is full again
  whenever it is read. A content that booked no change on the row is left as it was. Where the capacity
  held a regeneration back, the bounds lie close only because the key is full, whatever was spent before,
  so the width then counted is all that may have regenerated since on top of the row's value. A reading
  outside its range is a drift however wide the range is. What a match in a narrow range still leaves open
  is an error whose sum over the row's runs is below that smallest change (10 declared where 12 is taken,
  once): the next rows then hold that much too much a turn, for at most `max_runs` runs each. A key that
  does not regenerate shows an error of 1.
- **Nothing of the run changes.** The readings are published, and the run's terminal, receipt and
  other records written, exactly as without a book: the comparison is planned in the book's write
  before the terminal, its warning written after it. What goes wrong on its path (a lock, a catalog
  or a clock that cannot be read, a book that cannot be written) is one Warning
  `resource_book_unwritten` naming its cause; nothing is compared then, and the host goes on.
- **Cost** (the coordinator's rulings of 12-20 on B3, rulings 20 and 30, as "Cost" above). While
  books are not in use on the host, a run that publishes readings reads nothing of a book. Once
  they are, before its first record a run that reads keys reads its instance's book once and, for
  each of those keys whose row is in force, the key's record: nothing more where no such row is in
  force. The catalog is read only for a run whose first record of such a key is a reading, and the
  clock only for such a key's capacity read from its fact or for a key a reset of the catalog
  names. Workflow #522 BOOK-B4a-3: a run that books or adjusts a key reads the catalog's resets for it
  once too ("Stopping" above), the clock only for a key one of them names. BOOK-B4b-2: and the rule its
  pools regenerate by ("What regenerated" above), the clock only for a capacity read from its fact.

## Scheduling connection

The only connection to the scheduling catalog is `fact_key`: it equals the
`observation: {"kind": "fact", "fact_key": ...}` of a pool (`contracts/scheduling/`), and the
reading supplies only pools observed through such a fact. A pool observed through a task
outcome is unchanged and never supplied by a reading. A `ledger_fact` pool takes the reading as
its base and regenerates from it (Workflow #390 POOL-1, "Live pools" above); a
`static_snapshot` pool keeps the caller's snapshot, and only its targets read the reading. No pool id and no `resources.json` id is
named; the fact scope is always the instance of the run. The integer is the amount in the
pool's `valuation.unit` (Workflow #335 S2), without conversion.

An agent should not publish a reading's key by hand once a package reads it. A manual
observation that combines that key with other keys makes a later single-key reading an
incomplete refresh (`fact_observation_incomplete_refresh`), and a newer manual observation makes
it `fact_observation_not_newer`; publish at most that one key per observation.

## Recognition maintenance packages

Workflow #384 D2-S2 (`rd-1009/d2/model-d2-fact-refresh.md` §3.2, §3.10). The standard package's
recognition maintenance package is the one package the scheduler runs to read an instance's
facts (D2-S4). It is an ordinary task package that only navigates and reads.

- **Declaration.** The standard package root's `maintenance.json` names it with the use
  `recognition` ([package-reference.md](package-reference.md), "Maintenance declarations");
  each server has at most one (`duplicate_bundle_maintenance_role`), and a reader that does not
  know the use refuses the declaration.
- **Qualification** (`TaskPackageDescriptor::use_incompatibility(Recognition)`, the reader
  problem token): no `recognize_only` package (`recognize_only`), no stability termination
  (`stability_termination`), no designated operation (`designated_operation`), at least one
  mark (`no_marks`). Navigating into a page is allowed; it may not declare `cost_commit`
  (scheduling slice SR-10). Workflow #501 S3 fix round 2: its step plan holds no external step
  (`external_step`; [linear-steps.md](linear-steps.md), "External steps").
- **Binding.** The instance's `instances[].recognition_package` names it by location only,
  `{"package": "<path>"}` (never a digest, option 丙); a relative path resolves against the
  configuration file's directory ([runtime-config.md](runtime-config.md)). acsetup writes it
  from the bundle's declaration (D2-S6).
- **`check-config`** prepares each bound package and refuses a binding that is no reader with
  `fact_reader_binding_invalid` (stage `config_recognition_binding`; `reader_problem`: the
  qualification's token, `package_unreadable` with the loader's refusal as its cause, or
  `policy_fact_authority` for a mark whose key the configuration's `policy.facts` declares for
  the instance, since the fact store would refuse every such reading; a key a `ledger_fact`
  pool observes is no conflict since Workflow #390 POOL-1, and `live_pool_key` is no longer
  given). It reports `instances[].recognition_package`
  (`package`, `fact_keys`) and warns `fact_reader_missing:<instance>:<fact key>` for each
  realistic fact (`resource.*`, `inventory.*`) a catalog task's trigger or stop predicate reads
  in an instance's scope that the instance's reader does not mark, or that an instance without
  a reader cannot refresh.
- **A Runtime start** reads each bound package's marks without preparing it and runs without a
  binding it cannot read or whose marks the configuration claims; the `recognition_packages`
  row of `config.subsystems` notes each such binding as `fact_reader_binding_ignored` (caused by
  its `fact_reader_binding_invalid`) and the start goes on. The scheduler's reading dispatch
  checks the qualification again when it prepares the package (D2-S4). #503 PLACE-R (since
  0.12.107, [v012-register.md](v012-register.md) §1.569): in composer mode the marks are read
  again, the same way and each binding at its own location, at each check of the scheduler
  workbench that finds the files of a game in use's packages changed
  ([standard-pack-schedule.md](standard-pack-schedule.md), "The workbench reads the declarations
  again"), so a placement that changes what a reader marks is read without a restart; a binding
  whose marks cannot be read then binds no key, and every candidate that needs it says so
  (`fact_refresh_unbound`, `package_unreadable`), as at a start. Nothing is recorded for the read.
  Fix round 1: such a binding is read again at every later check of the workbench until its marks
  read (a package half written while it was placed is bound at the next check); a read that fails
  again records nothing more. **What the re-read does not do** (the coordinator's ruling of 11-29
  on that round): it reads again the marks of the packages the start kept, and only those; it
  does not apply the start's judgement of a binding whose marks write a key the configuration's
  `policy.facts` also declares for the instance (`policy_fact_authority`), and it does not rewrite
  the start's `recognition_packages` row of `config.subsystems`. So a package that gains such a key
  by a placement binds it until the next start, which runs without the binding and notes it as
  before; a binding the start ran without is not taken up again before the next start.
- **Resource validation.** `package bundle --maintenance` adds one warning
  `recognition_pack_undeclared` (`package_id`) to its output's `warnings` for each pack that
  qualifies as a reader of a server (variant) that declares no `recognition` package. Only the
  one a server declares counts (Workflow #411 A32): the other qualifying packs of a server that
  declares one raise nothing. The resource repositories make it an error once their readers are
  declared (D2-S6).

## List readings

Workflow #428 S168-4 (Runtime 0.12.50), written ahead of its code by S168-0
([v012-register.md](v012-register.md) §1.291, the S168-4 subsection there). A list reading reads
a list a page shows, across as many viewports as it takes, and writes it as one instance fact of
value `record_list`: one row per position, keyed by the position's business identity, with the
values the package declares for it. It is one of two ways a package's reading becomes a
record-list fact; the other is a field list ("Lists from fields" below), which groups OCR fields
read one position per frame into the same fact. An OCR field never becomes a fact on its own
([ocr-fields.md](ocr-fields.md)). **Status:** built by
S168-4, `package` revision 8 ([component-interfaces.md](component-interfaces.md)); a Runtime
before 0.12.50 refuses a package that declares one (`UnknownField` at
`/operations/<i>/read_list`). Workflow #428 S168-LK (Runtime 0.12.78, [v012-register.md](v012-register.md)
§1.500): a step of a `linear_steps` task may read a list too, declared, read, ended and published
as here ([linear-steps.md](linear-steps.md), "List reading steps"), `package` revision 22; a
Runtime before 0.12.78 refuses such a step at admission (`contained_task_linear_invalid`,
`reason=read_list`). Workflow #503 LIST-A (Runtime 0.12.90, [v012-register.md](v012-register.md)
§1.533): a reading may want only the keys its identity declares (`others: pass_over`, section "A
list of the wanted keys only" below), `package` revision 27; a Runtime before 0.12.90 refuses the
member at its declaration gate (`UnknownField` at `/operations/<i>/read_list/others`).

### Declaration

A list is read by a step: an operation of a task schema `0.9` task whose effect is `read_list`,
beside `click`, `application`, `select`, `wait` and, in a step plan, `key`; a page-graph task or
(Workflow #428 S168-LK, since 0.12.78) a `linear_steps` task. The following is the operation
only; the numbers and names are neutral examples, not values:

```json
{"id": "read_kind_a", "from": "list_page", "to": "list_page",
 "read_list": {"layout_id": "layout/members", "key_feature": "member", "key_column": "id",
               "columns": [{"column": "rank", "feature": "rank"},
                           {"column": "open", "feature": "open"}],
               "fact_key": "inventory.list.members_kind_a", "valid_for_ms": 86400000,
               "scan": {"identity_feature": "member", "axis": "vertical", "advance": {…},
                        "reposition": {…}, "settle": {…}, "track": {…}, "start": {…},
                        "end": {…}, "bounds": {…}}},
 "guard": {…}}
```

| Member | Rule | Refusal @ pointer |
| --- | --- | --- |
| the effect | exactly one of `click`, `application`, `select`, `wait`, `read_list`, (from Workflow #428 S168-5b) `judge` and (Workflow #463 KP-1, a step plan's) `key`; task schema `0.9` only; a page-graph task (`navigable_route`, phased or not) or (Workflow #428 S168-LK, since 0.12.78) a `linear_steps` task, which checks these members first and then the rules of [linear-steps.md](linear-steps.md), "List reading steps"; the task declares `scheduling_outcome`; at most 16 `read_list` operations in a task | an older schema: `UnconsumedField` @ `/operations/<i>/read_list`; another effect, a `key` included (since 0.12.78, in either mode): `InvalidValue` @ `/operations/<i>/read_list`; no outcome: `MissingField` @ `/scheduling_outcome`; a 17th: `InvalidValue` @ `/operations` |
| `to` | the `from` page: the step stays on its page | `InvalidValue` @ `/operations/<i>/to` |
| `layout_id` | a `repeated_anchor` layout the task declares on the `from` page, whose `unknown_identity` is `reject`. Workflow #503 LIST-D (since 0.12.99, `package` revision 31): a layout whose cards need more than 16 OCR and NN evaluations on one viewport (sixteen cards of two fields read on the card are 32) declares its own limit, `provider_evaluations`, 17 to 64, and its reading's step declares the time for it ([selection-graph.md](selection-graph.md), section Rules; [candidate-projection.md](candidate-projection.md), section Budgets) | `InvalidValue` @ `…/read_list/layout_id` |
| `key_feature` | an `identity` feature of the layout; the scan's `identity_feature`. Its identity is read from text (`ocr_aliases`, a target at an offset) or, since 0.12.93 (Workflow #503 LIST-B, `package` revision 29), from pictures: a `repeated_anchor` layout's picture identity scored against the layout's pool (`icon_templates`, section "A list of cards identified by pictures" below) | `…/read_list/key_feature` |
| `key_column` | a token `^[a-z][a-z0-9_]{0,31}$`: the row member that holds the business ID | `…/read_list/key_column` |
| `columns` | 0 to 63 entries `{column, feature}`: `column` a token as `key_column`, distinct, never the `key_column`; `feature` a feature of the layout other than `key_feature`, each at most once, of value `passed` (a `boolean` column), `ocr_integer` (an `integer` column) or `identity` (a string column, the business ID it reads) | `…/read_list/columns/<j>/column`, `…/columns/<j>/feature` |
| `fact_key` | starts with `inventory.list.`, satisfies the instance fact key rule, and is unique among every key the task writes (each mark's `fact_key` and `capacity_fact_key`, each other list, a field list's included) | `…/read_list/fact_key` |
| `valid_for_ms` | `1..=31_536_000_000` | `…/read_list/valid_for_ms` |
| `scan` | required: a select step's `scan` ([selection-graph.md](selection-graph.md), "Select step"), with every static check admission runs on it, but no `early_stop`: every position is read; so its `end` is required, which a select step's scan may leave out beside `early_stop` since Workflow #463 K-c (0.12.70); a `null` `end` is a missing one, as in a select step's scan (its fix round 1). Workflow #503 LIST-C (since 0.12.97, `package` revision 30): its `end` may write `require_stationary: true`, as a select step's (below, "An end that must also be stationary") | `MissingField` @ `…/read_list/scan`; `early_stop`: `UnknownField` @ `…/scan/early_stop`; no `end`, or a `null` one: `MissingField` @ `…/scan/end`; `require_stationary` written `false`: `InvalidValue`, as anything else but `true`: `InvalidType`, @ `…/scan/end/require_stationary`; another member of `end`: `read_list`, as every malformed scan; the static checks as a select step's |
| `guard` | required, any guard a select step takes; judged on every viewport | `MissingField` @ `/operations/<i>/guard` |
| `others` | optional (Workflow #503 LIST-A, since 0.12.90, `package` revision 27): the one word `pass_over` of a closed vocabulary, `null` being an absent member; a card the identity mapping marks none of the wanted keys then makes no row and does not make the list unread (section "A list of the wanted keys only" below). Without it every rule of this section is as before, byte for byte | another word: `InvalidValue` @ `…/read_list/others`; another type: `InvalidType` @ `…/read_list/others`; a Runtime before 0.12.90: `UnknownField` @ `…/read_list/others`; Workflow #503 LIST-B: `pass_over` over a picture identity whose pool holds no `other` entry, which could never pass a card over: admission's `read_list/others` |
| `passed_over_fact_key` | optional (Workflow #482 K1-L, since 0.12.112, `package` revision 39), beside `others: pass_over` only, `null` being an absent member: the integer instance fact key the count of positions passed over is written under, beside the list read whole (section "How many were passed over" below); a mark's key rule (under `resource.` or `inventory.`, never under `inventory.list.`) and unique among every key the task writes, its own list's included | beside no `others`, under `inventory.list.`, outside a mark's key rule, or a key the task writes elsewhere (a mark's keys, another list's count): `InvalidValue` @ `…/read_list/passed_over_fact_key`; another type: `InvalidType`; a Runtime before 0.12.112: `UnknownField` |
| `on_unresolved` | optional (Workflow #482 6b, since 0.12.112, `package` revision 39): a word of a closed vocabulary, `null` being an absent member: `fail`, and (READ-LOUD, `package` revision 46) `warn`. A list that gives no reading fails its run at the step, absent or with `fail`; with `warn` it warns and the run goes on, as every list did before READ-LOUD (section "A list that must be read whole" below) | another word: `InvalidValue` @ `…/read_list/on_unresolved`; another type: `InvalidType`; a Runtime before 0.12.112: `UnknownField`; `warn` before READ-LOUD: `InvalidValue` |
| the operation's other members | as the table "Members of a `read_list` step" below says | as that table says |
| any other member of `read_list` | none | `UnknownField` @ `…/read_list/<member>` |

**Members of a `read_list` step.** Every member the task schema lets an operation carry (the
operation members of the declaration gate, `DeclarationValidator::operation` in
`crates/pack-containment/src/source/declarations.rs`, with the effects of S168-4 and S168-5b)
either applies to a `read_list` step with its existing meaning or is refused, as follows. The
declaration gate refuses at the pointer shown, and admission, which runs the same validation
before the common operation checks (as it checks a wait step's members first), refuses with
`contained_task_resource_reading_invalid` as for every row above:

| Member | On a `read_list` step | Refusal @ pointer |
| --- | --- | --- |
| `id` | applies: the operation's id, the `reading_id` of its warning and part of its `source_detector` | as for every operation |
| `from` | applies: the step's page, which is the page of its layout, so never `any` | the `layout_id` row above |
| `to` | the `from` page | the `to` row above |
| `read_list` | the effect | the rows above |
| `click`, `application`, `select`, `wait`, `judge`, `key` | refused: exactly one effect (`key` since Workflow #428 S168-LK, 0.12.78, in either mode: a step plan admits a reading) | the first row above |
| `guard` | required | the `guard` row above |
| `when` | applies with its meaning ([resource-declarations.md](resource-declarations.md), "Task schema `0.9` candidate operations"): a step whose `when` does not hold is withdrawn and the page's next candidate is taken; it has not run, so the once-per-run rule below does not pass it over yet. A step plan refuses it as it refuses every step's ([linear-steps.md](linear-steps.md), `reason=when`) | as for every operation |
| `retryable` | `false` or absent: the scan's moves are inputs, and a retry would repeat them | `true`: `InvalidValue` @ `/operations/<i>/retryable` |
| `max_attempts`, `retry_interval_ms`, `on_error` | refused: the step is never retried, and after its moves the run does not recover within itself (section Reading) | `UnknownField` @ `/operations/<i>/<member>` |
| `unguarded_trusted_coordinate`, `verify_template` | refused: the step declares its guard; `verify_template` is a click's source form of one | `UnknownField` @ `/operations/<i>/<member>` |
| `expect_after`, `post_delay_ms`, `input_recheck`, `observation_window`, `on_guard_refused` | refused: the step confirms nothing after its moves (its end check is its evidence), has no tap to wait after or recheck, and a guard refusal on a viewport fails the scan | `UnknownField` @ `/operations/<i>/<member>` |
| `max_runs`, `on_max_runs` | refused: the step runs once per run by its own rule (below) | `UnknownField` @ `/operations/<i>/<member>` |
| `transition`, `optional` | refused: `linear_steps` members, which a list reading takes in neither mode (since Workflow #428 S168-LK a step plan's reading too: it has no input whose intermediate state could be awaited, and its page is its list) | `UnknownField` @ `/operations/<i>/<member>` |
| `threshold`, `method`, `mask`, `maskRange`, `rect_move`, `maa_task`, `maa_task_id` | refused by the gate's existing rule: only beside `verify_template`, which the step refuses | `UnconsumedField` @ the member |
| `destructive` | refused, as on every operation | `UnconsumedField` @ the member |
| `purpose`, `provenance`, `verified_live`, `effect` (the string member, not an effect), `timeout_ms`, `pre_delay_ms`, `pre_wait_freezes_ms`, `post_wait_freezes_ms`, `consumes`, `produces` | apply with their existing meaning: the gate checks their types and the kernel reads none of them (the scan paces its moves by its own `settle`); `purpose`, `consumes` and `produces` go to the step's primitive as for every operation ("Derived documents" below) | as for every operation |

A list that fits one viewport declares `scan` too: its start and end checks then both pass on its
first viewport and the step makes no input. A layout of another kind is refused: one frame of a
list cannot show where the list ends, and a list without positive evidence of both ends is never
written.

The declaration gate (`resource validate` and every parse) checks the structure, and the parser
the references, each refusal naming the task's `task.json` and the pointer of the offending field
as for a select step. Runtime admission runs the same validation on the sealed task and refuses
a program that breaks it, before any input, with `contained_task_resource_reading_invalid` and
the detail `<operation id>:<reason>`. S168-4 built it so: the declaration gate checks the step's
structure in the operation's own check (`Declaration::read_list_step`) and the rules of the whole
task with its references in the task's own `candidate_layouts` (`Declaration::list_readings`);
admission's own checks run before the common operation checks (`validate_list_reading_members`)
and with the recognition pack (`prepare_list_readings`), and `<reason>` is the member the gate
refuses at, below the operation (`read_list`, also for another effect beside it, `to`, `guard`,
`retryable`, a refused member, `read_list/layout_id`, `read_list/columns/<j>/feature`, …),
`scheduling_outcome` or `operations` for a rule of the whole task, and
`read_list/scan <key>=<value>` for a select step's static check of the scan. One case differs: a
`read_list` whose members do not make up a declaration (one missing, `scan` for example, or one of
the wrong type) is refused at `read_list`, where the gate names the member (`read_list/scan`).
Admission runs the declaration gate on the sealed task before its own checks, so a
sealed task that breaks a rule the gate checks is refused there first, with
`resource_declaration_invalid` at the pointer; in a run, admission's own refusal is the one of a
rule only it checks (the scan's values against a select step's static checks, the references
against the recognition pack), and its other checks stand behind the gate's. A startup,
stuck-recovery return-home or prerequisite
package that declares one is refused as for readings
(`contained_task_resource_reading_run_kind_unsupported`); a bound recovery entry and
`recognize_only` take none. Workflow #428 S168-LK (since 0.12.78): a `linear_steps` task runs the
same member checks first, in `TaskProgram::validate_linear` before its own rules, with the same
refusals, and then the plan's rules ([linear-steps.md](linear-steps.md), "List reading steps");
the references and the scan's static checks are the same; a step plan with a reading is no startup,
return-home or prerequisite package either.

Workflow #448 SBUD-1 (since 0.12.57; [v012-register.md](v012-register.md) §1.333): admission also
compares the step's sampling with its scan's `max_ms`, capped by the task's `timeout_ms`, as for a
select over a scan: in a pack that declares target consensus, one page recognition, which every
capture of the scan samples; then the candidate projection's provider need of its layout
([selection-graph.md](selection-graph.md), "Select step"), which a list reading's identity key
feature always makes compared. A larger need is refused with `recognition_sample_budget_invalid`
(`required_ms`, `limit_ms`, `pack_operation_id`); a need equal to the limit is admitted.

**Once per run.** A `read_list` step runs at most once in a run: once it ran, the page's
operations are chosen without it, as for an operation whose `max_runs` 1 was reached with
`on_max_runs` `next_candidate` ([README.md](README.md), "Per-run operation caps"). The static walk
takes it as an edge from its page to the same page and then follows the page's next operation. A
requested key set (`run_for_reading_keys`) never leaves one out: a page-graph package runs whole,
and (Workflow #428 S168-LK) a step plan runs every segment that holds a reading. A step of a step
plan runs once by the plan.

### Reading

One `read_list` step runs:

1. **Scan.** The scan session of a select over a scan, its steps 1 and 2
   ([selection-graph.md](selection-graph.md), "Select over a scan"): the dispatched frame settled
   as the first viewport; the start check, with a rewind when declared; then the coverage
   viewports, each with its move, settle, page, guard, alignment, gap and spacing checks and the
   reading of every position, until the end check passes (Workflow #503 LIST-C: with
   `end.require_stationary`, until it passes on the viewport on which the list has stopped
   moving; below). No policy is evaluated, so nothing stops it early.
2. **Rows.** Each position's fixed Known reading is one row: `{<key_column>: <business ID>,
   <column>: <value>, …}`, each declared column the fixed reading of its feature. The rows are
   ordered by key, in ascending byte order.
3. **End.** No `Return`, no `Confirm`, no tap. The kernel records the step's `StepFinished` with
   `page_label` its page as recognized on its last viewport (for a phased task, `phase` with
   `completed: false`), and the run goes on. Workflow #428 S168-LK: in a step plan the next step
   decides on that last viewport, as the page graph chooses the page's next operation on it.

The list holds only when every position was read. Otherwise it gives no reading:

| `reading_problem` | When |
| --- | --- |
| `list_position_unread` | a position that was readable at least once holds no fixed Known reading of its identity or of a column's feature: never Known, contradicted later, or out of the dictionary, which counts as Unknown. Workflow #506 S5: an integer column whose feature declares a word that the card's text equals, or a check of the card that passed ([business-identity-consensus.md](business-identity-consensus.md), "A check that stands for a number"), holds that Known number, so a card that shows sold out is a row with its 0 |
| `list_duplicate_key` | two positions read the same business ID |
| `list_rows_exceeded` | a 1025th position was read (since S168-LB1a, 0.12.55; before it, a 257th): the list holds more rows than one fact can (1024, before S168-LB1a 256; section "Rows" below). The scan stops there; nothing is cut to fit |
| `list_bytes_exceeded` (since S168-LB1a, 0.12.55) | the list was read whole, within the row bound, and its record is larger than one observation can hold (512 KiB; section "Rows" below). Nothing is cut to fit. The host finds it when it takes the step's list, measured on the record the run's end would publish. Before S168-LB1a such a list failed its run at publication instead |

Each is the warning `contained_task_resource_reading_unresolved` (`reading_id` the operation's
id, `fact_key`, `reading_problem`, and `count`: the unread positions, the repeated keys, 1025
(since S168-LB1a, 0.12.55; before it 257), or for `list_bytes_exceeded` the rows read;
`count` is an optional value S168-4 adds to that code, [v012-register.md](v012-register.md)
§1.291 S168C-3),
written at once as one task diagnostic row of kind `error` (`TaskDiagnosticErrorData::Recognition`,
phase `post_admission`, without `target_id`) on the step's last viewport, and the key's earlier
record stays until its own expiry. READ-LOUD: the run then fails at the step (section "A list
that must be read whole" below), unless the reading declares `on_unresolved: warn`, whose step
completes and whose run goes on and settles as it would without the list, as every reading did
before. A list that gave no reading is never written in part: no row, no empty list and no
earlier value is published for it.

A failure of the scan itself (the start, a settle, an alignment, a gap, the spacing,
`selection_scan_identity_mismatch`, the end, `selection_scan_bounds_exceeded`, the page, the
guard, the geometry, the budget, a projection) ends the run with its code, with the stage
`read_list`, as for a select over a scan: the moves were inputs, so the step is not retried and
the run does not recover within itself. A run that fails or is cancelled publishes no list.

Zero positions, with both checks passed, is an empty list: a reading that holds, with no row.
At this step a layout whose anchor template matches nothing on the page cannot be told from a
list that is really empty: both read zero positions and, when both checks pass, publish an empty
list. A package must therefore make its start and end checks specific to the list page, so that
they do not both pass where the list does not show.

**An end that must also be stationary** (Workflow #503 LIST-C, since 0.12.97, `package` revision
30; [v012-register.md](v012-register.md) §1.541). Where no check on one frame tells the list's foot
from some positions in its middle (a popup list without a scroll bar or a footer, whose rows stand
at a fixed pitch), an end check that passes in the middle would write the list without its tail,
and nothing would say so. The scan's `end` then writes `"require_stationary": true`: the coverage
is complete only on the viewport on which the list has stopped moving (the second consecutive
forward viewport that repeats the one before it) and the end check passes there; a pass after which
the list moves on counts for nothing, and a list that stops where the check does not pass fails
`selection_scan_end_unconfirmed` at the stage `read_list`. The two repeats are coverage viewports:
they count against `max_viewports` and `max_ms`. The list is built from every position read, as
always; its observation (`ListReadingFrame`, `observed_at_unix_ms`) is the frame of the viewport
that completed the coverage. Nothing else of the step changes, and a reading whose scan does not
write the member reads as before. The rule, its limit (a list that stops responding at a
look-alike position passes both tests) and its offline answer are
[selection-graph.md](selection-graph.md)'s, "An end that must also be stationary" and "Offline".

### A list of the wanted keys only (Workflow #503 LIST-A, since 0.12.90)

[v012-register.md](v012-register.md) §1.533; the coordinator's rulings on board #503. An inventory
screen is often a grid of cards, and an item held at zero has no card: a reading that looks for
one card finds nothing, and its fact stays missing. A list read whole counts a key it does not
hold as 0 ([scheduling/README.md](scheduling/README.md), "A pool read from rows of a list"), but
a list reading reads every card of its screen, and such a screen shows many cards nobody wants.
The member `others: pass_over` lets a list want only the keys its key feature's identity declares
(its entries, [business-identity-consensus.md](business-identity-consensus.md), "Identity and
readable attributes"); a grid of cards in rows and columns is read as any list, its rows by the
scan's `spacing.columns`.

- **The mark, one judgement.** Whether a card is none of the wanted keys is a mark the identity
  mapping of the recognition pack gives each read of its name, beside the known key and the
  unread reading (`CandidateIdentityDeclaration::mark_ocr`, read on the text and the confidence
  the projection mapped, `CandidateLayout::name_mark`). A read is *none of the wanted keys* only
  when all of these hold: its text is not empty; its confidence is at least the identity's
  `minimum_confidence_milli`; and its distance to every alias of every entry is greater than
  `max_distance + minimum_margin`. Anything else is the read it was: an empty text, a confidence
  missing or below the floor, a read near a wanted name that does not match it, an ambiguous one,
  and every read of an icon identity, which has no text. The feature, its records and the
  decisions taken on it do not change: a read so marked keeps its Unknown `low_confidence`
  feature. Readers take the mark; none sorts the feature's reasons itself. Workflow #503 LIST-B
  (since 0.12.93): a picture identity read from a `repeated_anchor` layout's pool is marked by its
  own judgement, through the same function of the layout (`CandidateLayout::name_mark`), section
  "A list of cards identified by pictures" below.
- **The position, one judgement across viewports.** A position is *passed over* when the mapping
  marked every read of it none of the wanted keys, on every viewport that read it. A position
  passed over makes no row and does not make the list unread. A position the mapping marked so on
  one viewport and not on another (a known key on one, or an unread read) is unread, whatever it
  fixed: `list_position_unread`, and nothing is written.
- **Whole, and zero.** The list is whole when the scan reached its declared end and no position is
  unread: its rows are the wanted keys a card showed, in ascending byte order. A wanted key no card
  showed has no row, and a pool that reads its row counts it 0 by the rule that exists. A scan in
  which every card was passed over writes the empty list, at the confidence 1000 an empty list
  carries, where the rules above write one. Every other rule of this section holds as written:
  both checks, every miss and its order, the 1025th position read (passed over or not, the scan's
  bound counts every position it read), the bytes, the publication and its staleness. Fix round 1
  (the independent review): with the member, a screen that shows only cards nobody wants is an
  empty list where it was `list_position_unread`. So the rule above, that a package makes its start
  and end checks specific to the list page, reaches further for such a list: the checks must be
  specific to the tab and the filter the wanted cards show under too, since on another tab of the
  same page, or under a filter that hides them, both checks may pass, every card is passed over,
  and every wanted key reads 0.
- **What the run says.** A list that declares the member says how many positions it passed over,
  whole or not: a task diagnostic row of the existing shape (a recognition error row of the
  post-admission phase, without a target), whose outcome is the info code
  `contained_task_resource_reading_passed_over` with `reading_id` the operation's id, `fact_key`
  and `count` (0 included), on the frame the list is observed on (for a miss, before its warning
  row on the same frame). No card's text is written: a card's name is what the account holds. The
  run's `ListReading` record carries the count in memory (`ListReadingDeclaration::passed_over`,
  `None` for a list without the member and for a field list). Workflow #482 K1-L (since 0.12.112):
  when it passed over any, the row also names where each stands, by numbers only:
  `passed_over_positions`, in first-seen order, each the coverage viewport that first read it
  (`viewport_index`) and its index in first-seen order (`position_index`), the place the Lab's
  offline check names a position by.
- **The cost.** A wanted card whose name is read wrong, far from every alias, with confidence,
  every time, reads 0 every time, and the next reading does not correct it. The remedy is an
  alias for the misreading in the identity's entries. The count in the run's row only says how
  many positions were passed over; it names none. The check that finds such a misreading is the
  Lab's offline check of a list reading (Workflow #503 LIST-A3, since 0.12.91; register §1.534):
  `actinglab package list-check --package <path> --frames <directory> [--step <operation id>]`
  (MCP `ac_package_list_check`), over frames saved on this machine, prints for every position the
  step's scan read what it was read as, its confidence, the nearest wanted key and alias with
  their distance and the limit the distance had to exceed, and the wanted keys no card showed
  ("Offline" below). A wanted key listed as shown by no card while a position passed over has it
  as its nearest name is the misreading; the person who writes or accepts the package adds the
  text it was read as to that key's aliases. The texts go to that answer on this machine and to
  nothing else: no ledger record, no log, no file. Nothing of the Runtime is paused, held or
  lowered on a reading of zero: a pool read 0 is read, and its goal and its lines take it as any
  reading.

A list without the member reads every card as before: an unwanted card is
`list_position_unread` (READ-LOUD: which fails the run unless the reading declares
`on_unresolved: warn`), and the run writes no count. A selection step that reads the same mark,
the end of a field list on a page outside its capture, and a single reading that takes "no card"
for zero are not part of Workflow #503 LIST-A.

**A passed-over position is judged on its identity alone** (Workflow #503 LIST-B, ruling 6; it
held in 0.12.90 already, and is pinned since 0.12.93 for both identity kinds). Whether a position is
passed over is decided by the marks of its identity's reads before anything else of it: what its
other features read (a count the column's format refuses, an abbreviated number, a column that
changed) does not make the list unread. A key's position whose column does not read is unread
(`feature_unread`), as before.

### How many were passed over (Workflow #482 K1-L, since 0.12.112)

A card read so wrongly that it lies far from every alias is passed over as a card nobody wants,
and the list then reads its key as absent (a `keyed_fact` read gives `absent`, known). A rule that
must not take such a list for sure declares, beside `others: pass_over`, `passed_over_fact_key`:
whenever the list is published, the Runtime writes beside it how many positions it passed over,
an instance fact the rule reads as any integer fact (`{"source": "fact"}`,
[selection-policy.md](selection-policy.md)), for example a gate that holds only on 0.

- **Beside the list, and only then.** The count is written at the run's successful end with its
  list, 0 included, and only when the list is: a list that gave no reading (every miss, and
  `list_bytes_exceeded`) writes neither, and both earlier records stay.
- **Its record.** The list's scope, `observed_at_unix_ms`, `expires_at_unix_ms`, `ttl_policy`,
  `source_detector`, `resource_bundle_hash` and `invalidate_on`; the value an inline integer; the
  confidence 1000 (the scan's own count, which no feature's confidence lowers); the snapshot
  `run:<run id>/frame:<frame id>/<operation id>/passed_over`. It is its own observation, of the
  Runtime's ordinary kind, published just before its list, so a refused count publishes no list;
  a refusal of either fails the run as a list's refusal does (section Publication), and a count
  published before its list was refused stands beside the list from before.
- **Its cost.** One more fact identity of the instance's bound, as a list's
  (section "Capacity and reserved keys").

### A list that must be read whole (Workflow #482 6b, since 0.12.112; READ-LOUD, the default)

A `read_list` that declares `"on_unresolved": "fail"` makes a list that gives no reading a failure
of its run: after the step records its miss (its warning row is written as for every list, on the
step's last viewport), the run ends at the step with `contained_task_list_reading_unresolved`
(error, `pack_logic_mismatch`: `reading_id` the operation's id, `fact_key`, `reading_problem` and
`count` as the warning gives them, `stage` `read_list`), before any later step, and counts as a
failed run. `list_bytes_exceeded`, which only the host finds when it takes the list, fails the run
the same way: the kernel asks the host after every list it handed over whole
(`ContainedTaskRuntime::list_reading_unkept`). A list read whole ends the run as before.

READ-LOUD (the coordinator's ruling; `package` revision 46): this is the default. A list that
gives no reading, of a `read_list` step or of a field list ("Lists from fields" below), by any of
its misses (`list_position_unread`, `list_duplicate_key`, `list_rows_exceeded`, `list_start_unseen`,
`list_end_unseen`, `list_bytes_exceeded`), fails its run so, whether it declares `fail` or nothing:
a run that settled as a success without the list's reading said a failure was a success, and the
warning then reached only the run's diagnostic stream. Only a list that declares
`"on_unresolved": "warn"` warns and goes on, as every list did before; since MARK-LOUD its miss is
also a reading left unresolved, told in the ledger and the daemon's log when it is new
([Host](#host), "A reading the run left unresolved"). A field list fails at its own
frames: the same code and values, no `stage`, and the warning's `frame_indices` (none for
`list_bytes_exceeded`); its run ends on the frame the list was decided on, or at its successful end
for `list_end_unseen`. Nothing else changes: the warning row is written first, the list is written
whole or not at all, and a key the whole list does not hold still counts 0. The failed run
publishes none of its other readings either and runs no later step, and a rule's `feedback_stop`
that reads the run's outcome is no longer met by it (a failed run projects no outcome). What
follows the failure (READ-LOUD fix round 1; [policy-suspension.md](policy-suspension.md), with the
shipped values of `distribution/windows/actingd.defaults.json`):

- *Rerun only.* The code is not one of the failures that accumulate (policy-suspension.md, "Which
  failures accumulate"): its failure identity never repeats the one before, its count of the same
  error stays 1, and failures in a row never pause the rule. A rule that pauses at a first failure
  still pauses at this one: a task marked `sensitive`, an `escalation_threshold` of 1, a
  `retry_limit` of 0 with `action` `pause`.
- *Stuck recovery.* Its class is `pack_logic_mismatch`, which the shipped trigger `pack_logic` takes
  at the stage `task`: a scheduled run's failure on a physical instance (its `stuck_recovery` not
  `false`) starts the recovery ladder at its first rung, `return_home`, or, within the instance's
  cool-down window (`cooldown_secs`, 600 by default), has it suppressed and kept for that window's
  end. Either way the pair (instance, task) is not dispatched on that instance again before the
  window ends, its first failure included (#503 LADDER-HOLD; policy-suspension.md, "A pair whose
  runs keep failing", *A failure that met the recovery ladder*). A direct run starts no ladder
  (`rules.direct_runs` `exempt`) and holds nothing.
- *Failures in a row* (#503 PACE, the same section). From the pair's second failure in a row in one
  activity window, it waits `scheduling.unavailable_probe`'s interval after each failure's
  settlement: 1, 2, 4, 8 and 16 minutes, then 30 for every later one, never past the window's end.
  A failure whose wait is the longest counts against the pair when another scheduled run succeeded
  on the instance since the pair's previous failure (and its record is not
  `performance_tax_exempt`); when that count reaches the rule's `on_failure.escalation_threshold`,
  in a window the policy knows, the pair is set aside on that instance until the window's end,
  which ends it by itself. While nothing else succeeds there it is never set aside, and once its
  waits reach the longest it is tried again every 30 minutes.

A mark's miss still never fails its run.

### A list of cards identified by pictures (Workflow #503 LIST-B, since 0.12.93)

[v012-register.md](v012-register.md) §1.536; the coordinator's rulings and Addendum 1 on board
#503. On many inventory screens a card carries a picture, a count and a rarity colour, and no
name; the name shows only in a panel for the one selected card. A list reading may read such a
grid: its layout is a `repeated_anchor` layout whose key feature is a picture identity, scored in
a region of each card against one pool of pictures declared on the layout for every card
([selection-graph.md](selection-graph.md), "Rules";
[business-identity-consensus.md](business-identity-consensus.md), "A layout's pool"). The pool
holds the pictures of the keys and the pictures of known cards that are none of the keys (`other`
entries).

- **The mark, one judgement.** The identity mapping judges a read once, from every score of the
  pool: a key, none of the keys, or unread. A read is *none of the keys* only when the best `other`
  entry's score is at least the identity's `minimum_score_milli` and exceeds the best key entry's
  by at least `minimum_margin_milli`; its feature is Unknown `out_of_domain`, the reason that says
  the read names something outside the identity's domain (a text read none of the keys keeps
  `low_confidence`, the reason its mapping gave it before LIST-A). An entry whose colour check
  failed does not compete; one whose colour was not measured (its template did not reach its
  target's own threshold on the card) competes on its score and holds the others to the margin
  (fix round 1). The scan of a run and the dry run ask one function of the layout for a
  position's mark, for a text identity and a picture identity alike (`CandidateLayout::name_mark`);
  no reader compares scores.
- **No rule "far below every key".** A card that no picture of the pool recognises is unread,
  whatever its scores, and the list is not written (`list_position_unread`). The picture of an
  item the account has never held cannot be checked on a real card; a rule that passed over
  whatever scored low would read such an item 0 at every run from the day its card appears, with
  no record saying so. So the first card of a kind the pool has no picture of stops the list,
  loudly, until its picture is added.
- **The list.** LIST-A's rules hold as written: with `others: pass_over` a position is passed over
  when every read of it on every viewport was marked none of the keys; a position marked so on one
  viewport and not on another is unread (`partly_passed_over` in the dry run); the list is whole
  when the scan reached its declared end with no unread position; a key no card showed has no
  row and counts 0 by the rule that exists. A passed-over position is judged on its identity
  alone (above).
- **What the run says.** As LIST-A: the info row `contained_task_resource_reading_passed_over`
  with the count of positions passed over. No card's identity goes anywhere but into the rows,
  and the pool's scores go nowhere: the mapping's judgement of a read is kept beside the
  projection for the viewport it was read on, and only the dry run keeps it longer.
- **The cost.** Every kind of card the view shows needs a picture in the pool, a key's or an
  `other`; a card of a kind the pool has no picture of makes the list unread until its picture is
  added, so the form suits a view whose kinds are closed. A key's picture entered as `other` reads
  that key 0 at every run and nothing corrects it: the offline check shows it ("Offline" below),
  and the person who accepts such a package compares frames for every key the account holds.
  Pictures that differ only in colour (the grades of one item) are told apart only by their
  targets' colour checks, and there a second wrong zero stands (fix round 1, the review): a card
  whose own entry fails its colour check by a little (a highlight on the selected card, a badge
  over the patch the check reads) while an `other` entry of the same drawing passes is passed
  over with confidence, and its key reads 0; where the entry that passes is a key, the card is
  read as that key. So the colour checks of entries that share a drawing accept disjoint colours
  in every state a card can show, and the acceptance of such a package compares frames of each
  state against the offline check
  ([business-identity-consensus.md](business-identity-consensus.md), "What a colour check
  risks"). Nothing of the Runtime is paused, held or lowered on a reading of zero.
- **The bound.** At most 128 templates, each scored once over each of at most 64 instances on a
  viewport (8192 evaluations), bounded only by the step's deadline (its scan's `max_ms`, checked
  before each evaluation); no budget of the projection counts them, and the cost was not measured.
  A deadline that falls inside a pool fails the run (`candidate_sample_deadline_exceeded`, at the
  list reading), and no list is published; admission does not count a template's time, so a pool
  too slow for its step is admitted and then fails at every run, which the first run on a device
  shows.
- **Not built.** A selection step or a scan that selects over such a layout is refused in this
  release ([selection-graph.md](selection-graph.md), "Rules"); it is left open, not closed off.
  An abbreviated count (ten thousand and more) is not read as a number: a key's card whose count
  is abbreviated is unread, so such an item is not put in such a list.

### Rows (S168-LB1a, since 0.12.55)

Workflow #428 S168-LB1 ([v012-register.md](v012-register.md) §1.309; the coordinator's ruling 1
of 11-11, not Alice's words). Before S168-LB1a a list held at most 256 rows, and a roster or a list
of holdings longer than that is never written: the run succeeds, warns `list_rows_exceeded` and
publishes nothing, so a selection that reads the list has nothing. Since S168-LB1a:

- **1024 rows.** A list holds at most 1024 rows, the bound of a business identity domain
  (`MAX_IDENTITY_ENTRIES`; [selection-policy.md](selection-policy.md), "Limits": enumerated
  members 1024). A row is one business ID and a list read whole never repeats one, so a list
  never holds more rows than its dictionary has IDs. The kernel counts the positions it has
  read, whatever their identity, and stops the scan on the viewport that reads the 1025th
  (`list_rows_exceeded`, `count` 1025), before it resolves that position's key.
- **One constant, the format's.** `MAX_LIST_READING_ROWS` is 1024 and equal to the row bound of
  a `record_list` fact, a constant of its own apart from the store's record counts
  ([instance-fact-store.md](instance-fact-store.md), "List reading facts", "Row bound"). It is no
  configuration key: every reader of the fact checks it, so a configured value would let one
  build write a record that another refuses.
- **The scan's bounds stay.** At most 128 viewports (`max_viewports`,
  [selection-graph.md](selection-graph.md), "Select step"), within `bounds.max_ms` and the task's
  `timeout_ms`: a list whose first viewport shows *f* positions and whose every advance brings *n*
  new ones reads at most *f* + 127 × *n* positions, so 1024 rows need about 8 new positions per
  advance. A scan that runs out of its bounds before its end check passes fails as today
  (`selection_scan_bounds_exceeded`).
- **The observation's bytes stay.** One list is one observation of at most 512 KiB (section
  Publication), each row at most 64 fields, each string at most 1024 bytes. Measured on the
  serialized record by the read-only survey of 11-11 (register §1.309): a row of the key and 3
  short columns takes about 170 bytes, of the key and 8 about 356 bytes, of the key and 63 about
  2.6 KB, so 512 KiB hold about 3,079, 1,470 and 203 such rows. 1024 rows fit up to about the key
  and 8 short columns; a wider list meets the byte bound first. Before S168-LB1a that failed its run at
  publication (`contained_task_resource_reading_rejected`), as a list of the key and 63 columns
  did near 200 rows. Since S168-LB1a it is a miss of the list, as a list over the row bound is
  (`list_bytes_exceeded` above; the coordinator's answer to question 4 of §1.309): the run settles
  as without the list, the previous record stays, and the warning says so at every run. A list
  that grows with its account must not start failing its run one day.
- **One instance's whole read stays within one frame.** All of an instance's records together
  cross the 1 MiB frame of the instance fact read, which is refused past it
  ([instance-fact-store.md](instance-fact-store.md), "Reading the seeds"): about 6,000 rows of the
  key and 3 short columns, or about 2,900 of the key and 8, over every list of the instance, less
  its other records.

### Publication

The host writes the lists, through `publish_facts`, at a successful terminal, in stage 2 of
"Host" above: the run's lists travel in memory on its terminal draft, as its readings do (a
successful terminal that carries lists goes through the three stages as one that carries
readings), and each list is its own single-record observation, published in the order of the capture times of
the viewports their end checks passed on, after the readings of the same frame. No write site is
added. Workflow #482 K1-L: a list whose reading declares `passed_over_fact_key` has its count
published just before it, in the same stage (section "How many were passed over").

| Field | Value |
| --- | --- |
| `scope` | `{"kind": "instance", "instance_id": <the run's registered instance alias>}` |
| `key` | `fact_key` |
| `content` | inline `record_list`, the rows in ascending byte order of their key |
| `observed_at_unix_ms` | the device capture time of the viewport the end check passed on |
| `expires_at_unix_ms` | `observed_at_unix_ms + valid_for_ms` |
| `ttl_policy` | `{"minimum_ms": valid_for_ms, "maximum_ms": valid_for_ms, "source": "detector_contract"}` |
| `confidence_milli` | the lowest confidence of the features the rows read that carry one (an identity always does; a `passed` feature of a color or composite target carries none); 1000 for an empty list, whose evidence is its passed start and end checks. A `passed` feature whose template did not pass carries how sure its "no" is, 1000 less the template's score ([selection-graph.md](selection-graph.md), "Feature values"), so a column of such misses no longer pulls the record down |
| `source_detector` | `list_reading:<entry task id>/<operation id>` |
| `source_snapshot_id` | `run:<run id>/frame:<frame id>/<operation id>`, the frame of the observation time |
| `schema_version` | `fact.v1` |
| `resource_bundle_hash` | as a reading's |
| `invalidate_on` | `[]` |

A row holds at most 64 fields (63 columns and the key). Since S168-LB1a (0.12.55) a list whose record is over 512 KiB is the miss `list_bytes_exceeded`,
written when its step ends ("Reading" above); before it such a record failed the run here. A
record the fact record cannot otherwise hold is `contained_task_resource_reading_rejected` with
`<operation id>:fact_observation_invalid`, before anything is published, as for a reading; the
store's refusals are those of "Host" above, `fact_store_capacity_exceeded` among them, and fail
the run the same way.

### Staleness

- **Every complete read is published**, also when its rows did not change: a new observation (its
  run and frame) with a strictly newer observation time. A list's age is therefore the age of its
  last complete read, and `valid_for_ms` bounds it. A document that reads it states its own
  `max_age_ms` ([selection-policy.md](selection-policy.md), "Record lists").
- **No invalidation.** A run that changes what a list holds does not drop the list: the package
  reads it again, or its rows stand until their expiry.
- **At the run's end.** A run's lists are published at its successful end, so a later step of
  the same run (a judge step) reads them as they stood before the run.
- **Nothing refreshes a list on demand.** The fact refresh raises demand only for keys a catalog
  predicate reads, and no predicate reads a record list ([selection-policy.md](selection-policy.md),
  "Scheduling consumer"); the standard package schedules its reading task itself. Since S168-LB1a
  (0.12.55) the scheduler's fact projection leaves every key under `inventory.list.` out,
  and the catalog compile refuses a catalog that names one to read
  ([instance-fact-store.md](instance-fact-store.md), "Projection into the evaluation"): a list is
  the selection's input, never the scheduler's. #455 P1 (0.12.78): a pool may declare that its
  inventory is read from rows of a list (an observation of the kind `list_rows`,
  [scheduling/README.md](scheduling/README.md), "A pool read from rows of a list"); the list still
  does not enter the projection, and its one other reader is the host, from #455 P2 on (0.12.79),
  which computes the pool's number from the rows before each evaluation (in 0.12.78 nothing read it
  for a pool). Such a pool asks no refresh either: its unknown reading raises no fact refresh
  demand, and the package that reads the list is scheduled by its own rule. #455 RR3e (since
  0.12.104; register §1.560): except once a run leaves such a pool unread (its production told
  under a goal's gap, or its consumption under a `run_cap`, made the reading stale) while a candidate
  waits on it: then the task whose scheduled run published the list's record in force is owed a run
  that reads it, treated as triggered once in the pool's unread episode (`list_reading_owed`) and
  held by every gate a candidate meets ([scheduling/README.md](scheduling/README.md), "The list's
  reader"). The fact refresh still never reads a list. Which task that is, the host notes in memory
  when the run publishes the list; a list a client or the Lab published, and every list after a
  start until a scheduled run publishes it again, has no reader and waits for its own rule, as
  before. Fix round 1: a publication the store refuses leaves the list the reader it had; the
  reading is never owed to a reader that waits on the list itself, nor to one whose own dispatch
  left the pool unread (that list waits for its own rule, or another run's reading); a consumer the
  pool's lines or its reserve hold on the unknown amount waits on the list too; and a candidate held
  as not positive never makes it owed on an instance the idle action closed.

### Capacity and reserved keys

- Each list is one fact identity, `(instance scope, fact_key)`, whatever its rows and however
  often they change: the store replaces the record in place. Since Workflow #498 (0.12.76) an
  identity counts against the bound of its instance's own active facts, 224 for each instance
  ([instance-fact-store.md](instance-fact-store.md), "Capacity ledger"; before it the store's 256
  identities, shared by the whole host and never reclaimed). A package may declare several lists,
  for example one per kind of member, each under its own key: *n* lists cost *n* identities on
  every instance that runs it, each of that instance's own bound. On an instance at its bound the
  publication is refused (`fact_store_capacity_exceeded`, the run fails
  `contained_task_resource_reading_rejected` with the store's refusal as its cause); nothing is
  evicted, and the other instances' lists go on. Workflow #482 K1-L: a list that declares
  `passed_over_fact_key` costs one more identity, its count's.
- A client never writes a list: a `PublishFact` or `PublishFacts` of a key under
  `inventory.list.` is refused before the fact write gate, as the non-fatal request error
  `list_reading_key_reserved` (`fact_key`), with nothing appended, from every client envelope
  and on the Runtime's own ordinary publication path. Since Workflow #434 LAB-6S1b every client
  envelope may publish facts (the agent dispatcher's (Agent, Adapter), the CLI's (Cli, Cli), the
  console's (User, Ui), the Lab's (Lab, Lab)); before it only the first reached the Runtime with
  such a key, the others being refused when the request was formed
  (`invalid_agent_dispatcher_origin`, retired), as for any publication of a key outside the
  families with the origin exception.
- A mark never writes under `inventory.list.` either: from S168-4, a mark's `fact_key` or
  `capacity_fact_key` under that prefix is refused with the refusals of a mark's other key rules
  (`ResourceReadingDeclaration::validate`, "Declaration" above). The declaration gate refuses it
  as `InvalidValue` @ `…/fact_key` with reason `resource_reading_fact_key_invalid`, or @
  `…/capacity_fact_key` with `resource_reading_capacity_fact_key_invalid`; Runtime admission
  refuses the program before any input with `contained_task_resource_reading_invalid` and the
  detail `<id>:<reason>`. So every record under the prefix is the `record_list` of a list reading
or of a field list ("Lists from fields" below). The
  key rule is the marks' and the adjustments' one rule, so an adjustment's `fact_key` under the
  prefix is refused too. As for the step (section Declaration), admission runs the gate on the
  sealed task first, which refuses such a mark at its pointer before admission's own check.

### Evidence

The list's evidence is the run's own records: the fact record names the run and the viewport;
every viewport is a capture with its recognition records and every move a `task.effect_intent`
with its input, as a scan's; a miss is its warning row. No record type and no member is added.
Workflow #503 LIST-A: a list that passes over adds its count of positions passed over, a task
diagnostic row of the existing shape whose outcome is `contained_task_resource_reading_passed_over`
("A list of the wanted keys only" above).
The rows are account data: they stay in the instance fact store and the ledger, and no Runtime
path writes them anywhere else. Offline, `package dry-run` reads no list and reports the task's
post-admission reading as `pending_real_execution`, as for a task with marks.

### Offline

Workflow #428 S168-LK (since 0.12.78; the coordinator's ruling 6 on board #428, for a later slice:
the Lab's self-check of a recorded read step on saved frames). The kernel's
`dry_run_list_reading(task, operation_id, frames)` runs one `read_list` step's scan over saved
viewports, of a page-graph or a `linear_steps` package alike, and answers what the step's run
records. The frames are as a select's scan dry run takes them ([selection-graph.md](selection-graph.md),
"Offline"): the step's dispatched frame, then every capture the scan takes, in order; without a
target consensus a viewport settles once two captures agree (their anchors in the core of the
scan's `track.area` pair one to one, each pair within `position_tolerance_px` on both axes, in
whatever order they lie), so a forward run of viewports v0 … vn is the frames v0, v0, v1, v1, …,
vn, vn. The dispatched frame must be the step's page
(`select_page_mismatch`, as for a select's dry run). The scan and its rows are the run's own (one
function, which the step of either mode calls), within the scan's `max_ms` and with no wait between
captures; nothing is recorded, published or pressed. The answer, `ListReadingDryRun`, holds the
list's declaration (the step, `fact_key`, `valid_for_ms`), the coverage viewports in order (each
with its motion, frame, content offset, counts and the end check it read; since 0.12.206, over a
layout that declares `instance_suppress_iou_milli`, also `suppressed_instances`, how many anchor
matches of the viewport's frame that left out, 0 among them, which `package list-check` also prints
without `--json`, one line a step; [candidate-projection.md](candidate-projection.md), "Generation")
and the list whole
(its rows and confidence) or its miss (`reading_problem` and `count`), whose warning
(`contained_task_resource_reading_unresolved` with `reading_id`, `fact_key`, `reading_problem` and
`count`) it gives as a run writes it; the list's byte bound (`list_bytes_exceeded`) is the host's
and is not judged. Beside the list it holds `unknown`, the positions the scan read but could not
read whole, in first-seen order, each as a select's dry run lists an unknown position (its index in
first-seen order, its place in content coordinates, the viewport that first read it, its cause
`identity_unread`, `feature_unread`, `contradicted` or (Workflow #503 LIST-A3, since 0.12.91)
`partly_passed_over`, and the identity it kept, if any), so that
a self-check can name the place that was not read: none for a list read whole, and for
`list_position_unread` exactly the positions its `count` counts; a run records none of them.
Workflow #503 LIST-A: a position a list that passes over passed over is not among them, and one the
identity mapping marked none of the wanted keys on one viewport and not on another is; the
declaration carries the count of positions passed over, as the run's does. A
failure of the scan is the error, with the stage `read_list`, as it ends a run; a move backward (a
rewind or a corrective) or a capture past the last frame is `selection_scan_replay_frame_missing`,
never a list. An operation that declares no list reading is
`contained_task_resource_reading_invalid`, `<operation id>:read_list`; an operation the task does
not declare is `contained_task_operation_missing`. It is in memory only. Workflow #503 LIST-C
(since 0.12.97): the session being the run's, a scan whose end requires the list to be stationary
answers here what a run would: on frames that end with the two repeats at the list's foot, the
run's list; on frames that end at the first viewport whose end check passes, as a recording that
stopped there saved them, `selection_scan_replay_frame_missing`: the scan asks for its next move's
frame, as a run moves on, because the list was not yet seen to stop. `package list-check` answers
the same, through this entry.

Workflow #503 LIST-A3 (since 0.12.91; register §1.534; the coordinator's rulings on board #503).
The dry run answers, beside the list, every position the scan read, on a list with `others` and on
one without:

- **Where it stands**, what the scan tracks a position by: its index in first-seen order, its place
  in content coordinates (the start of its instance rectangle along the scan's axis and across
  it), the coverage viewport that first saw it and the one that first read it.
- **The reads of its name**, one for each coverage viewport that read it: the viewport, the read's
  mark (`known`, `unread` or `none_of_the_keys`, the one a list that passes over judges by) and,
  for each OCR sample the projection mapped the identity from, the text as read, its confidence,
  the mark of that sample, why it names no key when it names none (`low_confidence`,
  `beyond_distance`, `ambiguous` and the other words of a select's `select_name_unread`), and the
  nearest wanted name: the key, the alias, the distance and the limit `max_distance +
  minimum_margin` a distance must exceed for a read to be none of the keys. The distance is the
  true one, not bounded at the margin. It is the identity mapping's
  ([business-identity-consensus.md](business-identity-consensus.md), "Identity and readable
  attributes"); the dry run and the Lab compute none themselves. A near miss is a read whose
  nearest distance is not above the limit. Workflow #503 LIST-B (since 0.12.93): a read of a
  picture identity of the layout's pool has no OCR sample; it carries `pictures`, one for each
  sample, as the identity mapping judged it beside the projection: the mark, why it names no key
  (`out_of_domain` for none of the keys, `low_confidence`, `ambiguous`), the best key entry (its
  key, variant, target and score), the best `other` entry (its target and score), the threshold
  `minimum_score_milli` and the margin `minimum_margin_milli` it was judged by, and how many
  entries did not compete because their colour check failed. The dry run and the Lab carry them
  and compare no score; a key's picture entered as `other` shows there as a key passed over with
  that key's target its best `other`.
- **What it gives the list**, by the one judgement the rows are built by: its known key; passed
  over; or unread, with its cause, the identity it kept and, when it kept none, why its identity
  read Unknown. The causes are the dry run's own words, which no record carries: `identity_unread`
  (no read of its identity was Known), `feature_unread` (its identity was Known and no reading
  complete), `contradicted` (a later Known reading of a column's feature differed from the fixed
  one) and `partly_passed_over` (in a list that passes over, the mapping marked one read of it none
  of the wanted keys and another not: a known key on one viewport passed over on another). When
  several hold, the first in the order `contradicted`, `partly_passed_over`, `feature_unread`,
  `identity_unread` is given. Until 0.12.91 the dry run gave `contradicted` to both of the first
  two; `unknown` holds the unread positions with the same causes.
- **The list's summary**: whether the list is whole, how many positions the scan read, how many it
  passed over and how many are unread, the wanted keys (the entries of the key feature's identity)
  a card showed, read Known by some position on some viewport, and those no card showed.

The reads of a name are kept by the dry run only: a run's scan keeps none, and what a run does,
records and publishes is unchanged. The texts are in the answer only. The Lab's operation over
them is `package list-check` ([lab-operations.json](lab-operations.json); `--package`, `--frames`
as `replay` takes them, `--step`, and since 0.12.199 `--smoothed-retry`), offline: it answers each
checked step in its JSON, and as text for a person on the command line without `--json`; a list not
whole is `package_list_check_not_whole`, a scan that failed its own code, each with the whole answer
in its details. A template short of its bar on a frame brought to the package's base is compared
once, as the Runtime ships, and a second time only with the switch; the answer says which
(`smoothed_retry`; [runtime-config.md](runtime-config.md), "A second comparison on a resampled
frame").

### Derived documents

As [selection-graph.md](selection-graph.md), "Select step", "Derived documents" says for a select
step, with the list reading's own effect:

- **Navigation edge and page operation:** none. The step's moves are inputs a route never
  passes and its `to` is its `from`, so the source build skips it as it skips a select or wait
  step.
- **Primitive:** the shape of a click primitive with `click: null` and the declared `guard`, with
  `purpose`, `consumes` and `produces` as for every operation, and the `read_list` object added as
  declared, as a select step's primitive adds `select`. The primitives stay at schema `0.6`.
- **Sealed task** (`canonical_task`): keeps `read_list` and the declared guard (its page ID
  canonicalized as for every guard); no click is inferred.
- **Operation index:** unchanged.
- **`task.effect_completed`:** none. Each scan move is a `task.effect_intent` of the step's action
  followed by its input and by no `task.effect_completed`, as a scan's moves are
  ([selection-graph.md](selection-graph.md), "Select over a scan"); with no tap, the step has no
  `task.effect_completed` of its own.

## Lists from fields

Workflow #450 FL-1 (Runtime 0.12.59; [v012-register.md](v012-register.md) §1.343; the owner
approved the feature on 11-13, board #450). A package that reads a set of items one by one (it
opens an item's detail page, reads its name and its exact quantity as OCR fields, and steps to the
next) groups those fields into one list: a **field list**. The host writes it as one instance fact
of value `record_list` under `inventory.list.<name>`, exactly as it writes a list reading's
("List readings" above): the same record shape, row bound and order, so a reader of the fact
cannot tell the producer. **Status:** built by FL-1 (the declaration, the gate and the kernel;
0.12.59), the host's halves proved on a fake device by FL-2 (0.12.60,
[v012-register.md](v012-register.md) §1.354) with no change to the host; `package` revision 11
([component-interfaces.md](component-interfaces.md)); a Runtime before it refuses a package that
declares one (`UnknownField` at `/field_lists`). `actinglab resource verify` does not write this
revision, as it wrote neither 8 nor 9: a bundle whose packs use a field list declares `package`
[11, 11] itself.

### Declaration

`field_lists` is an optional top-level family of a task schema `0.8` or `0.9` `task.json` that
declares `post_admission_ocr` in the `fields_v1` form ([ocr-fields.md](ocr-fields.md)). The
names are neutral examples:

```json
"field_lists": [
  {"id": "list_a", "group": "row", "key_field": "name", "key_column": "id",
   "columns": [{"column": "count", "field": "amount"}],
   "minimum_confidence_milli": 900,
   "fact_key": "inventory.list.example_kind_a", "valid_for_ms": 86400000,
   "start": {"forbidden": ["mark/previous"]},
   "end": {"page_ids": ["last"]}}
]
```

| Member | Rule | Refusal (gate: `resource_declaration_invalid` at the pointer) |
| --- | --- | --- |
| the array | exactly 1 entry in this revision; task schema `0.8` or `0.9`; the task declares `post_admission_ocr` (`fields_v1`) and `scheduling_outcome` | an older schema: `UnconsumedField` @ `/field_lists`; empty or longer: `InvalidValue` @ `/field_lists`; `MissingField` @ `/post_admission_ocr` or `/scheduling_outcome` |
| `id` | the identifier rule of a mark's `id`; distinct from every operation id and mark id of the task (it names the producer in `source_detector`) | `…/id` |
| `group` | a `group` of the task's fields | `…/group` |
| `key_field` | a field of that group of type `dictionary_entry`; its canonical entry is the row's key | `…/key_field` |
| `key_column` | a token `^[a-z][a-z0-9_]{0,31}$` | `…/key_column` |
| `columns` | 0 to 63 `{column, field}`: `column` a distinct token other than `key_column`; `field` another field of the group, at most once: `unsigned_integer` whose `max` is at most 2^53−1 (an integer column) or `dictionary_entry` (a string column) | `…/columns`, `…/columns/<j>/column`, `…/columns/<j>/field` |
| the named fields | `privacy` `public`, and their targets not marked personal by the projection metadata | `…/key_field`, `…/columns/<j>/field`; admission: `<id>:target_personal` |
| `minimum_confidence_milli` | `1..=1000`, required; applies to the key and every column, on top of each target's own `minimum_confidence` | `…/minimum_confidence_milli` |
| `fact_key` | starts with `inventory.list.`, a valid instance fact key, unique among every key the task writes (marks, `read_list` steps, this list) | `…/fact_key` |
| `valid_for_ms` | `1..=31_536_000_000` | `…/valid_for_ms` |
| `start` | `{page_ids?, required?, forbidden?}` with at least one condition: `page_ids` 1 or 2 distinct field pages; `required` and `forbidden` each 0 to 8 distinct template, colour or (`package` 58) colour share targets of the task (no OCR, so a condition makes no provider call) | `…/start`, `…/start/<member>`, `…/start/<member>/<k>` |
| `end` | `{page_ids, required?, forbidden?}`: `page_ids` 1 or 2 distinct pages, each a field page and a terminal page of the fields' `fields_recorded` mapping; the rest as `start` | `…/end/<member>`, `…/end/<member>/<k>` |
| `on_unresolved` | optional (READ-LOUD, `package` revision 46): `fail` or `warn`, a `read_list` step's words, `null` being an absent member. Absent or `fail`, a list that gives no reading fails its run; `warn`, it warns and the run goes on, as every field list did before (section "A list that must be read whole" above) | another word: `InvalidValue` @ `…/on_unresolved`; another type: `InvalidType`; a Runtime before READ-LOUD: `UnknownField` |
| any other member | none | `UnknownField` @ `…/<member>` |

The pointers lie below `/field_lists/<i>`. Wrong JSON types are `InvalidType` and absent members
`MissingField` at their own pointer; a floor beyond 16 bits is `InvalidValue`. The rules of the
values are one function of the contract crate (`validate_field_lists`), which the declaration
gate and admission share: the gate reports its pointer and reason, admission its detail. The
package parser checks the targets of `start` and `end` against the derived recognition pack
(`package_invalid` naming `…/start/required/<k>`, …). Admission runs the gate on the sealed task
first, then the same rule against the task's declared fields, then the targets against the
recognition pack (template or colour) and the fields against the projection metadata; it refuses
with `contained_task_resource_reading_invalid` and the detail `<id>:<member>` (`list_a:key_field`,
`list_a:start/required/0`, `list_a:target_personal`), or the task's member alone (`field_lists`,
`post_admission_ocr`, `scheduling_outcome`). A startup, stuck-recovery return-home or prerequisite
package that declares one is refused as for readings (`contained_task_resource_reading_run_kind_unsupported`;
a layer's check names `field_lists`, or `post_admission_ocr` first); a bound recovery entry,
`recognize_only` and a declared operation's one step read none. Offline, `package dry-run`
reports the task's post-admission reading as `pending_real_execution`, as for a task with marks.

### When the list is whole

The list's frames are the frames the fields collector collects, in collection order, each named by
its fields report `frame_index`. A list frame is a frame a step's field observation captures; the
frame the kernel captures again before an input when an action gap is configured is not one, since
no input came between it and the frame its step started from, which shows the same item (the
fields report collects it as before, so a list's frame indices skip it). The collector keeps each
frame's key and column values with the confidences of their observations, in memory; the fields
report and its projection do not change.

1. **Start.** The list's first frame meets `start`: on one of its `page_ids` when declared, every
   `required` target passing and no `forbidden` one, each judged with its own declaration as a page
   rule judges it. Otherwise the list's miss is `list_start_unseen`.
2. **End.** The first frame that meets `end` ends the list, and the list is decided on that frame.
   The end pages are terminal pages, where the run ends. A frame of the group collected after the
   list was decided fails the run (`contained_task_state_invalid`), so a list is never published
   with a frame after its end. Workflow #503 LIST-A (since 0.12.90): the refusal's `state_problem`
   is `frame_after_list_end`, a cause of its own: the package's route brought the run back to a
   page of the group after the list's end (a stage of a phased route that goes on past the end
   page, for example), an authoring error of the package and no invariant of the Runtime; before
   0.12.90 it was `runtime_invariant`. The offline replay answers it by the same name (its refused
   end's outcome carries the value). A successful run that collected frames of the group and met
   no `end` is `list_end_unseen`; so is a run whose end page lay past `max_frames` and was not
   collected.
3. **A frame's reading.** The key and every column are `resolved` ([ocr-fields.md](ocr-fields.md))
   and each observation's confidence (`ocr_confidence_milli`) is present and at least
   `minimum_confidence_milli`. Otherwise the frame is unresolved: `list_position_unread`. A
   low-confidence key or value therefore fails the list (a field the package marks `required`
   still ends the run when it does not resolve, as every field does); READ-LOUD: and the list's
   miss fails the run, unless the list declares `on_unresolved: warn`.
4. **Repeats.** A key read on two frames of the list, adjacent or not, with equal or different
   columns, is `list_duplicate_key`. The core never folds, never sums and never picks one (the
   coordinator's decision of 11-13: the measured repeats were different items sharing a display
   name). A page or tab that shows items sharing a display name cannot be a field list in this
   revision.
5. **Every item visited** rests on the start condition on the first frame, the end condition on
   the last, and one guarded, confirmed tap between consecutive frames. No total is checked. A
   package that declares a field list therefore shows each item on one list frame. A declaration
   that makes the kernel collect one item on several frames inside one step feeds every one of them
   to the list: an `observation_window` on a field page, a wait step that holds a field page, or an
   `expect_after.wait_page` that is a field page. The list then fails `list_duplicate_key`, or, on
   its end page, the run fails on the frame after the end. A `stability_termination` collects no
   more frames inside a step, but it ends the run only after consecutive steps whose frames did not
   change, and those steps' frames are list frames of one item: the list then fails
   `list_duplicate_key` or `list_end_unseen`, or the run fails on a frame after the end.
6. **Rows.** One row per frame: `{<key_column>: <canonical dictionary entry>, <column>: <value>,
   …}`, an integer column as an integer and a string column as its canonical entry, in ascending
   byte order of the key. The record's `confidence_milli` is the lowest confidence of the fields
   the rows read. A field list is never empty, because its end frame holds a position.
7. **Order of misses.** Start, unread, repeated key, rows: the first that applies is the list's one
   miss.

| `reading_problem` | `count` | `frame_indices` |
| --- | --- | --- |
| `list_start_unseen` | the frames collected | the first frame |
| `list_position_unread` | the unresolved frames | those frames |
| `list_duplicate_key` | the repeated keys | every frame that holds a repeated key |
| `list_rows_exceeded` | 1025, the position past the bound | its frame |
| `list_end_unseen` | the frames collected | the last frame |
| `list_bytes_exceeded` | the rows read (the host's, as for a list reading) | none |

Each is the warning `contained_task_resource_reading_unresolved` (`reading_id` the list's `id`,
`fact_key`, `reading_problem`, `count`, and the optional value `frame_indices`, the fields report's
frame indices in ascending order, at most 64 with `frame_indices_total` past that), written at once
as one task diagnostic row, on the frame the list was decided on, or for `list_end_unseen` on the
frame captured last at the run's successful end. With the frame index, `run evidence` and the
fields projection show that frame's text, reason and confidence. A list that is not whole writes
nothing, in part or empty, and the key's earlier record stays. READ-LOUD: after the row the run
fails with `contained_task_list_reading_unresolved` (`reading_id` the list's `id`, `fact_key`,
`reading_problem`, `count` and `frame_indices` as the warning gives them, no `stage`), on that
frame or at that end, unless the list declares `on_unresolved: warn`; `list_bytes_exceeded`, which
the host finds when it takes the list whole, fails it the same way, the kernel asking after every
field list it handed over whole as after a `read_list` step's. A failed or cancelled run publishes
nothing; its fields report is saved as before.

**Bounds.** Rows: at most `max_frames`, at most 256, so the 1024-row bound of a record list
("Rows" above) is checked (`list_rows_exceeded`) but cannot be reached in this revision; it is
kept, though its reason (a dictionary of at most 1024 business IDs) does not carry over to a
fields dictionary of up to 4096 entries. Bytes: the host's 512 KiB check, unchanged. Steps and
time: one run reads at most about min(`max_frames`, `max_steps` + 1, the task's timeout ÷ the time
per step) positions. A list longer than one run is split by the package (one reader, one start,
one end and one key per tab or category; a list maximum reads 1 to 16 lists), not by raising
`max_frames`, the fields contract's bound that the client's projection checks.

### Kernel and host

- **Admission.** `prepare_field_lists` (`crates/execution-kernel/src/contained_task/field_list.rs`)
  runs after the fields are prepared, with the key set of the task's marks and `read_list` steps.
  `has_list_readings` counts field lists, so the startup, layer and offline paths treat them as
  list readings.
- **The run.** On each list frame of the group the collector keeps the key's and the columns'
  readings; for the capture before an input under an action gap the kernel takes the lists out of
  the collector and puts them back after it.
  On the list's first frame the kernel judges `start`, on each its `end`, after the frame's field
  failure check and before any reading hand-off. On the end frame, the frame captured last, it
  builds the list (`field_list_of`) and records `ListReadingFrame` when the list is whole, then
  `ListReading` with the list's declaration (`operation_id` the list's `id`), the frames a miss
  names riding with it. At a successful end, before the readings join, a list that collected frames
  and was not decided records `ListReading` with `list_end_unseen` on the frame captured last; the
  kernel notes every frame a run captures for it. READ-LOUD: once `ListReading` is recorded, a list
  that gave no reading (its miss, or `ContainedTaskRuntime::list_reading_unkept` asked after a list
  handed over whole) fails the run with `contained_task_list_reading_unresolved`, unless the list
  declares `on_unresolved: warn`. Fix round 1: the kernel judges every list due on the same frame,
  or at the successful end, and records each one's `ListReading` before it fails the run with the
  first such list's values, so no list's warning row is lost (this revision admits one list per
  task; the order holds for more). A record that fails, and a frame collected after its list was
  decided, still end the run at once.
- **The host.** Every trace is one the host takes for a `read_list` step, in an order it accepts:
  a whole list is published at the run's successful end with `source_detector`
  `list_reading:<entry task>/<list id>` and `source_snapshot_id`
  `run:<run>/frame:<end frame>/<list id>`, the observation time the end frame's capture time; a
  miss is its warning row at once. "Publication", "Staleness", "Capacity and reserved keys" and
  "Evidence" above apply unchanged. FL-2 (0.12.60, [v012-register.md](v012-register.md) §1.354)
  proved the host's halves on a fake device; the host needed no change.
- **Ledger.** No record shape changes and `ledger` stays 8: a list is a `fact.published` of the
  existing `record_list` value; a miss is an existing warning row whose outcome gains two words of
  `reading_problem` and the optional value `frame_indices`, which a reader relays unchanged.

## Never written

`produces` amounts, effective weights, gaps and any other amount the policy computes are never
written back. Workflow #384 D2-S3: an adjustment's amount comes only from live recognition after
its operation is confirmed (a mark read after it, or the change the screen shows), never from
the policy or a constant in the package. Workflow #522 BOOK-B2: this holds for every reading key;
a package's constant amount is only booked on the instance's `session.book` ("Bookings"), never
written to a reading key. No event type, no persisted field and no diagnostic record kind is
added.

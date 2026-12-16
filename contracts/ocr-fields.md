# Operation 0.8 OCR fields

Operation schema `0.8` requires `post_admission_ocr.mode = fields_v1`.
Operation `0.9` may declare the same form (section Task schema `0.9` fields tasks); what this
contract says of a `0.8` fields task holds for it.
Operation `0.7` continues to use its existing truth-set collection declaration and output.
Fields and collection declarations cannot be mixed. Fields declarations, limits, field
definitions, value types and dictionary references reject unknown members and variants.
Recognition targets, page admission, Containment, provider routing and GlobalLedger remain
the existing owners. No game-specific values are part of this contract.

The following is the `post_admission_ocr` member of an operation, not a complete package:

```json
{
  "mode": "fields_v1",
  "page_ids": ["panel"],
  "fields": [
    {
      "id": "count",
      "group": "snapshot",
      "target_id": "ocr/count",
      "required": true,
      "privacy": "public",
      "trim": "whitespace_v1",
      "value": { "type": "unsigned_integer", "min": 0, "max": 1000000 }
    }
  ],
  "limits": {
    "max_frames": 2,
    "max_items": 8,
    "max_string_bytes": 64,
    "max_total_bytes": 4096,
    "max_truth_entries": 8
  },
  "outcome_key": "fields_recorded"
}
```

`fields_recorded` is the fixed report key for this mode. Exactly one existing scheduling
mapping must bind it at admission. Successful collection records the fields report under
this key through the existing artifact facts. Host derives the task's scheduling disposition
from its actual effect facts and terminal page's unique mapping: a run that observes an
existing result can therefore have a different business outcome from a run that performed
the designated operation. The 0.7 OCR comparison still selects its comparison outcome key,
which Host checks against that same effect/page mapping. Missing or conflicting mappings
and failed field collection retain their existing failures. No Global event shape changes.

No field value is written as an instance fact on its own. A value the Runtime writes back as an
instance fact is a resource reading (`resource-readings.md`), declared separately even on a task
that also collects fields. A list the Runtime writes back as one `record_list` fact is a list
reading (Workflow #428 S168-4; `resource-readings.md`, "List readings"), which a `read_list` step
reads from a candidate layout's features over a scan, or a field list (Workflow #450;
`resource-readings.md`, "Lists from fields"): one group of these fields, keyed by one of them, one
position per collected frame. A field list changes neither the fields report nor its projection.

A `0.8` fields task may declare `operations: []` in `navigable_route` mode with
`stop_on_confirmation` omitted or true. It may declare several outcomes (Workflow #390
OUT-1, forced compromise O-05): one `fields_recorded` mapping and any others. Its fields-page
set must coincide with the `fields_recorded` mapping's terminal-page set, and its nonempty
target-page set with the union of every mapping's terminal pages, under the existing
game-prefix page normalization, with no duplicate aliases and no page in two mappings.
Every mapping has `no_designated_effect`, there is no designated operation, and the task
has no recovery or stability declaration. A task of another schema, a `0.9` task that declares
no fields, or one with recovery, that
declares `operations: []` is refused `contained_task_program_invalid` with `program_problem`
`operations_empty`, the task declaration's `path` inside the package and `json_pointer`
`/operations` (Workflow #411 A39). Build-task and Runtime admission apply the same
contract predicate; the offline package consumer delegates fields-package deep validation
to Runtime admission. The first frame is page-admitted before fields are read from that
same frame. Reaching a `fields_recorded` terminal page produces the ordinary verified
report and successful receipt with zero executed steps and zero input calls (after a
prerequisite gate, `executed_steps` counts the prerequisite packages' steps; the outcome is
still judged on the task's own recognition, `linear-steps.md`); reaching
another mapping's terminal page produces a successful receipt with that outcome, no OCR
observation and no fields report. A page that is no target cannot advance an empty task
and fails without fields success or input.

Only a run that passes a field page collects fields (OUT-1, O-05). The collector reads a
frame of every field page the run recognizes, so a successful run of any fields task that
passed no field page ends without an OCR observation or a fields report instead of failing
with `contained_task_post_admission_ocr_observation_missing`; the host accepts that
success. A run that passes a field page keeps every rule below.

An entry is required Home when `entry_page`, after removing the exact current game prefix,
is `home` and its resolved page definition has nonempty `any_of`. The same resolver governs
admission, scheduling outcome coverage and execution, across operation schema versions.
Ordinary `PreparedContainedTask::run` and `run_with_options`, including offline simulation,
require a captured frame to uniquely identify that Home before anything else runs. Offline
simulation and runtimes without the production checkpoint use the interpreter's original
first captured frame. In the Runtime (Workflow #371-3) the entry waits within a bounded
window: one frame every capture interval until Home matches or `min(step_timeout_ms, task
timeout)` is spent; a pack with target consensus keeps its single consensus verdict. Frames
before the verdict feed no collector and record no entry fact. This check follows complete
page recognition and precedes fields collection, target completion and input planning. A
different or missing page at the end of the window fails with
`contained_task_home_entry_not_matched` and the existing typed entry-recognition fact,
recorded once. Ambiguous recognition retains the existing `contained_task_recognition_conflict`
failure. Only the entry evaluation has this constraint; subsequent legal pages execute
normally.
Scheduling outcome coverage starts at this enforced Home while retaining the complete
observable page domain for operation reference resolution. Without an enforced Home,
coverage still starts at every observable page. Operation priority, designated-effect
completion and the unique scheduling mapping retain their meanings; `entry_page: "any"`
keeps its existing path.

For zero-input fields the entry decision and observations use the frame that matched Home.
The Host records the existing no-recovery and target-disposition facts from that decision.
Tasks with actions retain the Host's preflight, bound recovery and recheck captures, followed
by the ordinary interpreter's own first capture. Passing preflight does not authorize a
later non-Home first interpreter frame. Its failure occurs before target input or fields;
the previous recovery decision remains the original fact.

The Host's existing hash-bound recovery call uses `run_entry_recovery`, which checks
`is_entry_recovery_compatible` before using the same interpreter. Compatible recovery
packages have no stability or post-admission OCR/fields declaration and no prerequisite
package; their scheduling outcome is judged as the configured return-home package's is (#433
RH-1, since 0.12.39): allowed and ignored without a designated operation
(`contracts/linear-steps.md`, "Ladder and page-graph home entry").
This restricted call keeps the recovery package's existing entry applicability; it exposes
no general entry-skip option or CLI/RPC operation. The Host still owns the exact hash,
instance and lease binding, actual Home terminal result, subsequent recheck and combined
step cap. Recovery does not recursively invoke target preflight.

`package dry-run` admits both nonempty and zero-input `0.8` packages through the typed
Runtime validator, including field, dictionary, privacy and outcome declarations. It
uses the existing production interpreter with OCR disabled for offline simulation;
`post_admission_ocr` reports `declared: true`, `executed: false` and
`pending_real_execution: true`. The local Lab execution loader and its validation entry
retain their `0.3` through `0.7` version boundary. Fields execution uses Runtime task-run.

There are one or two unique admitted pages and 1–32 ordered fields. Each field has a unique
ID and OCR target; its group ID associates fields within one admitted frame only. IDs are
1–128 ASCII alphanumeric characters or `_-/.:`. Each target must be a bounded OCR ROI.
Workflow #396 REC-6: the page's recognition gate may use any recognition backend and may name
a field target, directly or as a member of a check; the gate's observation of that target on
the admitted frame is the field's observation. Fields are collected at the existing
post-admission capture points, in declaration order, with one provider observation per
target. Parsing and dictionary mapping never call OCR again.

An OCR target may locate its ROI relative to a template matched in the current frame.
The source and sealed pack use this same region object:

```json
{
  "mode": "template_relative",
  "anchor_target_id": "item/icon",
  "offset": { "x": -4, "y": 18 },
  "width": 48,
  "height": 20
}
```

Only OCR accepts this region. The anchor must be a template in the same admitted pack,
with a static rectangle or `full_frame` search region. Selected builds retain that direct
template and its hashed assets, including a template declared by an otherwise unselected
source bundle; they do not select the donor task or its OCR. Missing and non-template
references fail admission. Width and height are positive `i32`; offsets are signed `i32`.
The recognition owner adds offsets to the actual best match's top-left coordinates with
checked arithmetic. The entire ROI must fit in the current frame. When the anchor declares
`scales` (Workflow #396 REC-5), the offset, width and height scale by the factor the anchor
matched at (`resource-declarations.md`, section Task schema `0.9` multi-scale templates); the
region evidence keeps the declared offset and size and its `roi` is the scaled rectangle.
Otherwise it never scales. It never clips or substitutes a declared search rectangle. Existing absolute/full-frame OCR is retained.

Page recognition and field collection share a Scene-bound template evaluation context.
A previously evaluated template is reused; an unevaluated anchor is evaluated once in
that Scene. The text reads of locate targets (section Located text) and of value tests
(`resource-declarations.md`, section Task schema `0.9` value tests) are remembered per request
within that Scene. The observation a page gate makes of a field or reading target (or of a
`0.7` collection target) is kept by target and taken once by that frame's collection or
reading, with its execution evidence; its PP-OCR reports stay with the gate's evaluation.
The gate's provider call for such a target counts in the page recognition's text read budget
(section Located text, Workflow #396 REC-8).
Other OCR output is not cached, and callers cannot import an old template result.
The context is bounded by admitted target identities and is released with the frame.
Best-match score, threshold and the existing color check govern the anchor. An anchor that
declares `unique` (`resource-declarations.md`, section Task schema `0.9` unique matches) is
matched only while no second place lies within its margin; otherwise this API does not
establish match uniqueness. Resource authors choose discriminating icons and search areas
and calibrate offsets for their actual layouts.

An unmatched anchor, checked-coordinate overflow, or out-of-frame ROI produces
`region_unresolved` with its typed reason and no OCR invocation/execution evidence.
Required fields then fail the existing fields criterion; optional fields retain their
unresolved result without a fabricated value. Real provider failures keep their original
classification. Field/page gates, capture return values and backend session ownership
retain their existing contracts. Where a target's pass or fail is asked (a page rule, a
check member, a guard), an unmatched anchor is no error: the target did not pass, with
`failure` `ocr_region_unresolved` and this region evidence (Workflow #390 R-10,
`resource-declarations.md`); an overflowing or out-of-frame ROI stays an evaluation error.

OCR observations and field records carry `region` evidence: anchor identity, actual
matched rectangle/raw score/score/threshold/pass decision, offset, frame dimensions,
requested dimensions and resolved ROI or unresolved reason. The Host commits this through
the existing DiagnosticJson lifecycle with the exact Task/Run/FrameId and original frame
artifact reference/hash before client projection. The client checks the native frame and
artifact lifecycle and the report/observation ROI binding. Online page projections expose
these actual ROI facts. Workflow #392 DA-2b-R: on a frame of another size than the package's
base this evidence is in the device frame's pixels ([display-adapter.md](display-adapter.md),
section 8, "Evidence"), the size its frame's recognition record names. Anchor, OCR target and field annotations contribute to the existing
personal-data union; public output redacts personal text, values and detail. GlobalLedger
schema and provider/backend identities are unchanged. Actual icons/layouts and real-device
calibration remain resource-authoring and Final Audit work.

`whitespace_v1` trims Unicode whitespace using Rust `str::trim`. An `unsigned_integer`
then parses the complete text using its explicit `format`. Omitting `format` selects
`ascii_decimal`, which requires ASCII decimal digits; zero and leading zeros are legal.
Default declarations retain their existing serialized shape. The parsed value must fit
`u64` and the inclusive declared `min..=max`. Empty, invalid, overflow and out-of-range
results remain distinct. No display abbreviation is expanded into an exact value.

```json
{ "type": "unsigned_integer", "min": 0, "max": 10000000, "format": "comma_grouped" }
```

`comma_grouped` accepts canonical decimal grouping: `0`, an unpadded one-to-three-digit
integer, or a nonzero-leading group of one to three digits followed by one or more comma
groups of exactly three digits. Thus `1,234,567` resolves to `1234567`; `1234`, `01,234`,
`0,123` and `1,23` are invalid in this format. It does not delete arbitrary punctuation.

`current_capacity` accepts exactly two nonempty ASCII decimal strings separated by one
`/`. Both components must fit `u64`; only the current (left) value is returned and checked
against `min..=max`. Capacity is validated but is not a field output, a range bound or a divisor;
a reading mark may write it as its second reading key (`capacity_fact_key`, Workflow #390
READ-1, [resource-readings.md](resource-readings.md), "Second reading key").
Zero capacity and a current value greater than capacity are legal. `17/20` resolves to
`17`; `17/20x`, `17/ 20` and a capacity overflow fail. Leading zeros follow the ordinary
ASCII decimal rule on both sides.

`times_prefixed` accepts at most one optional multiplier prefix, `x` (U+0078), `X` (U+0058)
or `×` (U+00D7), immediately followed by one or more ASCII decimal digits and nothing else.
`x2`, `×6`, `X10` and `1` resolve to `2`, `6`, `10` and `1`; the prefix alone, a space after
the prefix, a repeated prefix, any other leading character such as `<1`, and a trailing
prefix are invalid.

`clock_hms` (Workflow #396 REC-6) accepts `H:MM:SS`: 1 to 3 ASCII digits of hours, then two
ASCII digits each of minutes and seconds in `00..=59`, separated by `:`. The value is the number
of seconds: `1:05:00` resolves to `3900`; `1:5:00`, `1:05:60` and `1234:00:00` are invalid. Fields
and readings accept it like the other formats. It is the only format of a completion-time
reading (`timestamp_ms`, SCH-M CF-2), whose seconds are added to the frame's capture time
([resource-readings.md](resource-readings.md), "Completion times"). Internal whitespace, signs, decimal points and
non-ASCII digits are invalid in every format. Group separators are exclusive to `comma_grouped`; unknown
formats fail declaration admission. A pack that declares `times_prefixed` needs Runtime
v0.11.3 or later; an older Runtime refuses its program at admission.

Workflow #411 B1 (register §1.163). A value-test side's `value` and a reading mark's `value`
(not an operation `0.8` field's) may declare a `dictionary`, the number's own confusion table;
there is no global one:

```json
{ "type": "unsigned_integer", "min": 0, "max": 999,
  "dictionary": { "confusions": [["O", "0"], ["l", "1"]], "affix": { "suffix": "pt" },
                  "digits": { "min": 1, "max": 3 } } }
```

After the trim and before the format's parser, the `prefix` and the `suffix` are stripped when
the text starts or ends with them, each character a `confusions` pair names becomes its digit,
and the text must then hold `digits.min..=digits.max` ASCII digits, else it is not an integer
(`invalid`, `invalid_integer`). Each member is optional: `confusions` holds 1 to 32 pairs, each
`from` one character named once and each `to` one ASCII digit; `prefix` and `suffix` hold 1 to
64 bytes; `1 <= digits.min <= digits.max <= 20`. A refused member is `InvalidValue` at its
pointer (`…/dictionary/confusions`, `…/confusions/<j>/0` or `/1`, `…/affix/prefix`,
`…/affix/suffix`, `…/digits/min`, `…/digits/max`), a wrong JSON type `InvalidType`, another
member `UnknownField`. The read text stays verbatim in evidence (`raw_text` `1O0`); the parsed
value shows the substitution (`100`). `IntegerDictionary::apply` is the one implementation;
without a dictionary the text is parsed as before.

Workflow #506 S5 (register §1.571; `package` revision 35, since 0.12.108). A dictionary may
also declare `words`, exact texts shown where the number stands, each with the number it stands
for; and a candidate layout's `ocr_integer` feature takes the same `dictionary` under its
`integer` ([business-identity-consensus.md](business-identity-consensus.md), "Identity and readable
attributes"), so the three places that read a number (a reading mark, a value-test side, a
feature) take one grammar:

```json
{ "type": "unsigned_integer", "min": 0, "max": 99,
  "dictionary": { "words": [{ "text": "STOCK-NIL", "value": 0 }, { "text": "LIMIT-NIL", "value": 0 }] } }
```

The words are tried first, after the trim and before everything else: a text equal to a
declared `text`, byte for byte, is that `value`, which is then checked against the range as any
reading is; any other text goes on to the affix, the confusions, the digit count and the parser
as before, so a word nobody declared stays `invalid_integer` (`invalid` on a value-test side,
`out_of_domain` on a feature). `words` holds 1 to 16 entries of exactly `text` (1 to 64 bytes,
none declared twice) and `value`; a refused entry is `InvalidValue` at `…/dictionary/words`,
`…/words/<j>/text` or `…/words/<j>/value`, a wrong JSON type `InvalidType` and another member
`UnknownField` at its pointer. A word stands for one number, so `words` is refused
(`InvalidValue` at `…/dictionary/words`) beside `current_capacity` (two numbers) and `clock_hms`
(a time), and a word whose `value` lies outside the reading's `min..=max` is refused at its
`value` (`IntegerDictionary::refused_beside`). Fix round 1, words that cannot be right, each
refused at its `…/words/<j>/text`: a text with a blank at either end, which the trim removes
before a text is compared, so that it could never match (`IntegerDictionary::refused_member`; on a
value-test side whose `trim` is `whitespace_all_v1`, a blank anywhere in it); and a text the
reading already reads as a number without its words (the dictionary's affix, confusions and digit
count, then the format's parser, the range aside), whose read number the word would replace
(`refused_beside`, which judges each word's text before its number). The range is judged before
the words: a reading whose `min` exceeds its `max` is refused at `…/value/min` (a feature's
`integer` at `…/integer`). On a candidate layout's feature these pointers are the recognition
pack's reader's; the containment crate's declaration gate, which reads the layout whole, refuses
the same at the layout (`/candidate_layouts/<i>`: `InvalidType` for a wrong shape, `InvalidValue`
for a rule; [business-identity-consensus.md](business-identity-consensus.md), "A check that stands
for a number"). The evidence is that of any dictionary: the read
text stays verbatim (`raw_text` `STOCK-NIL`) and the value is the word's number. A published `0` from
a word is an ordinary integer fact; nothing records that a word gave it but the read text. A
Runtime before 0.12.108 refuses a dictionary that declares `words` at its declaration gate
(`UnknownField` at `…/dictionary/words`).

The contract owner's pure `OcrUnsignedIntegerFormat::parse` entry is shared by execution
and official client value verification. Its `parse_parts` (Workflow #396 REC-6) returns both
parts without a range check: the value, and for `current_capacity` the capacity, which a value
test reads and (Workflow #390 READ-1) a reading mark with `capacity_fact_key` writes; `parse`
checks the value against the range, and fields keep their output. It retains the original
raw/trimmed text, ROI/FrameId binding, observation budgets and existing field value/reason types; parsing
does not invoke OCR or create another observation or ledger event.

The other value type is:

```json
{
  "type": "dictionary_entry",
  "dictionary": { "path": "words.json" }
}
```

The path is relative to the task's operation directory, bounded to 256 bytes and cannot
escape it. Workflow #336 PKG-S2 (option 丙): a `sha256` the reference may still carry is
optional and ignored, whatever its value; it is neither validated nor compared, and no
report echoes it (PKG-S1b refuses the key again once the resource repositories no longer
carry it). The dictionary uses `actingcommand.ocr-truth-set.v1` (`items`) or `.v2`
(`items`, optional `aliases` with `observed`/`canonical`). Trim/lowercase matching selects
one canonical item, preserving the item's declared spelling. Alias canonical references
must exactly name a declared item. Duplicate normalized items, duplicate/conflicting
aliases and invalid canonical references fail admission as ambiguous. Unknown observations
remain unresolved; no tolerant substitution or retry is applied to fields.

Dictionary and post-admission truth-set preparation read the exact resource-relative
path from the admitted bundle. Workflow #336 PKG-S2: no hash is compared or validated at any
step; a declared `sha256` of a dictionary or a truth set is ignored, a manifest's per-file
hashes are not read, and the comparison report names its truth set by `truth_set_path` only
(it has no `truth_set_sha256`). Only the existing size limits apply to the bytes: dictionaries above the field
declaration's `max_total_bytes` fail `ocr_fields_dictionary_limit_exceeded`, a truth set above
it `contained_task_post_admission_ocr_truth_mismatch`.

A `dictionary_entry` field may explicitly declare `text_extraction`:

```json
{
  "mode": "strip_declared_suffix_v1",
  "suffix": [
    { "type": "ascii_digits", "count": 2 },
    { "type": "literal", "value": "/" },
    { "type": "ascii_digits", "count": 4 },
    { "type": "literal", "value": ":" },
    { "type": "ascii_digits", "count": 2 },
    { "type": "literal", "value": " expires" }
  ]
}
```

The field still queries the complete trimmed input first, including exact aliases.
Only an unknown dictionary entry triggers extraction. The shared contract rule matches
the entire declared suffix once from the right, trims the remaining prefix, and passes
that prefix to the same exact dictionary lookup. For example, `Sample09/2803:59 expires`
can resolve to the declared item `Sample`. Unknown suffixes, empty prefixes and unknown
items remain unresolved. The declaration does not establish other date layouts.

There is one suffix sequence of 1–16 segments. An ASCII digit segment has exactly 1–8
digits; a literal is nonempty and at most 64 UTF-8 bytes. The complete suffix is at most
256 bytes. Unknown modes, segment types, invalid limits and use on another field type
fail admission. Omitting `text_extraction` preserves the existing declaration output and
full-input behavior. Resource authors own the literals and the source text budget.

`raw_text` stays the original bounded observation, and `normalized_text` stays its
Unicode-whitespace-trimmed form. A successful suffix extraction adds `extraction` with
`rule_version: "strip_declared_suffix_v1"`, `matched_suffix: {"start": ..., "end": ...}`,
`extracted_text`, and `extracted_range` in the same range shape. Both ranges are half-open
UTF-8 byte offsets in `normalized_text`. The client recomputes the evidence with the
shared rule under the existing frame/artifact/declaration binding; inconsistent text,
ranges or rule versions fail projection. Personal fields also redact this evidence.
The default path omits it. Extraction makes no additional OCR call and retains no state.

Original text and block text are counted before extraction. An over-budget observation
retains the existing truncation failure; a shorter extracted value cannot avoid it.
This capability does not increase or reset a resource's declared limits.

A field accepts a value only when its observation meets the `minimum_confidence` that its
OCR target declares in the recognition pack (Workflow R-11). The check runs after parsing,
dictionary mapping and any extraction have resolved a value. If the observation's aggregate
confidence is missing or below that minimum, the field stays unresolved with the reason
`low_confidence`. It then has no value, but keeps its raw text, trimmed text and any
extraction evidence. Like any other unresolved reason, `low_confidence` fails a required
field and stays visible on an optional one. When the report's `failure` is `low_confidence`,
the task fails with `ocr_field_low_confidence`; every other field failure still fails with
`contained_task_ocr_fields_unresolved`. The check makes no further OCR call.

Limits retain the existing maxima: 256 frames, 4096 observations, 4096 bytes per string,
4 MiB total observed text/error detail, and 4096 dictionary entries. Aliases are bounded to
1024 per dictionary. Total loaded dictionary bytes are also bounded by `max_total_bytes`.
At the declared frame cap, collection stops at that cap. A text or item budget exhaustion
retains the bounded prefix and prior observations, marks the incomplete field and remaining
fields explicitly, and fails the task. It never silently reports a complete inventory.

Each frame produces one record per group, in first-declared group order, with fields in
declaration order. Subsequent frames produce additional records; values are never merged
or overwritten. Records retain the admitted page, observation index, field/target IDs,
raw and trimmed text, typed value or explicit reason, and bounded provider error detail.
`required` is mandatory. A required unresolved field fails after the frame's raw observation
and parsed report are saved; parsing failures still allow the other fields in that frame
to be read once. Provider or budget failures stop further calls and mark missing fields.
Optional unresolved fields remain visible in a successful report. Observation counts are
not field values and provide no item identity or inventory coverage.

Once at least one frame has been collected, ordinary task failures such as a guard
refusal, task timeout or OCR provider failure save the accumulated bounded fields report
once before returning the original task error. Capture, action-seed and input callback
errors do the same only when their error owner explicitly classifies them as nonfatal.
The production adapter uses `RuntimeHostError::is_fatal()`; an adapter without a declared
classification defaults to unknown. A capture failure of the instance's own capture
(`application-lifecycle.md`, #316-P4; #411 A7: its capture codes with confirmed disposal, on
any capture of the run) is classified nonfatal (the task failure is not severe); with no frame
collected it saves no report. The execution result retains the original error and
distinguishes nonfatal operation failures from record failures. Parsed facts from earlier
frames retain their declarations, groups and values. Fatal or unknown operation failures,
all record failures, and artifact/ledger persistence failures propagate without another
report attempt, including failure after a report was already saved.

The host saves raw observations and `actingcommand.runtime.post-admission-ocr-fields.v1`
reports inside the existing created/verified `DiagnosticJson` artifact chain. The existing
comparison envelope carries the versioned report. Task/run and minted FrameId links remain
host-owned; report frame indices resolve only to that run's verified observation artifacts.

`RuntimeClient::run_contained_task` and the Lab's `run start` expose
`official_ocr_fields_projection` with schema
`actingcommand.runtime.official-ocr-fields-projection.v2`. It contains the declaration,
ordered records, each record's FrameId and observation artifact, report artifact lifecycle
references, provider evidence and explicit failure. Provider evidence is
`provider_executions`, one entry per provider binding with its evidence list: a run may
read different targets with different models, but each target keeps one binding (one
model and session) for the whole run, and a target found under two bindings fails with
`runtime_official_ocr_provider_evidence_mismatch` (Workflow #360). The collection-mode
projection (`actingcommand.runtime.official-ocr-projection.v3`) carries
`provider_executions` the same way. A binding (here and in the kernel's post-admission
OCR) does not compare `fallback_observed` (Workflow #407 GPU-1 C fix 1, since 0.12.44):
under DirectML it is per call, whether a model role that ran in that read had a node on
the CPU, and each read's evidence keeps its own; an entry's `fallback_observed` is true
when any of its calls observed it. The client validates the ledger
created/verified lifecycle, hashes, run/task/frame identity, complete field grouping, raw
observation binding and budgets before projecting. The collection-mode output key and
shape remain unchanged.

A fields failure retains the failed Runtime receipt and terminal in the returned flow.
The report's `failure` describes field collection or parsing; it may be null when all
collected fields resolved and a later ordinary task operation failed. The task outcome
remains in the receipt. The CLI writes the structured JSON and uses the receipt's error
to exit nonzero. No field projection can turn a failed task into success.

For failed runs, the client establishes fields mode from verified observation markers,
the typed report schema or a fields-failure terminal (`contained_task_ocr_fields_unresolved`
or `ocr_field_low_confidence`) before requiring a fields report. Fields-mode missing, malformed, mismatched or unverified evidence fails
explicitly. A 0.7 collection run with partial observations and a later ordinary provider
failure retains its original nonfatal rejection and terminal; it does not require a
final comparison report. Other Runtime errors retain their existing error behavior.
The OCR projection applies only when the rejection's terminal is a `task.failed` event;
a rejection with any other terminal, such as `command.rejected`, is returned as-is.

`privacy` is mandatory and is either `public` or `personal`; omission is not public.
For personal fields, the program-facing projection removes raw text, trimmed text,
canonical/numeric values and provider detail, and sets `redacted: true`. Status, field
identity, grouping and artifact provenance remain available. Raw personal observations
and reports stay at the existing controlled artifact paths with `DebugFull` retention and
`Pending` redaction, never falsely marked as publicly redacted. Consumers of outward
profiles must use the redacted fields projection; raw references identify restricted
evidence and do not authorize exporting its contents. Frame coverage and acquisition
remain the responsibility of the resource task and its authorized execution window.

## Task schema `0.9` fields tasks

Workflow #428 OCR-SCALE-1, since 0.12.37. A task of schema `0.9` may declare
`post_admission_ocr` in the `fields_v1` form; without it the task is as it was. With it, the
declaration, its pages and targets, its dictionaries, limits and outcome, a zero-input task's
rules, the collection, the reports and the projections are those of schema `0.8`, with the same
refusals. Its `anchors[]` may then declare what schema `0.9` gives them, such as `scales` and a
mask, so one pack reads a value at more than one interface zoom. The task's `control.json` is
`Lab-1y.control.v2`, as for every schema `0.9` task; another control is refused
`contained_task_phases_invalid`. A `linear_steps` task still declares no `post_admission_ocr`
(`linear-steps.md`). A pack that uses this needs `package` revision 6
(`component-interfaces.md`); an older Runtime refuses it at its declaration gate
(`resource_declaration_invalid`, `UnconsumedField` at `/post_admission_ocr`).

Only `fields_v1`. The `0.7` collection form stays in schema `0.7`: its comparison selects the
run's scheduling outcome, and the keyed ends schema `0.9` adds (`on_max_runs`, a keyed
`on_guard_refused`, a wait step's `on_timeout`) would be a second source for it, which ends a run
in `contained_task_state_invalid` (since 0.12.55 with `state_problem` `runtime_invariant`). In schema `0.9` it is refused `resource_declaration_invalid`
at its first member `fields_v1` does not name.

A `template_relative` box on an anchor that declares `scales` follows the anchor by one rule:

- It hangs from the top-left corner of the anchor's match. `offset`, `width` and `height` are
  written at factor 1000, the template's own size.
- Each scales by the factor the anchor matched at: `(|v| * f + 500) div 1000` with the sign of
  `v`, a width or height at least 1. A reading beside a scaled icon is in the same interface layer
  and scales with it, so a box of unscaled size would take in its neighbours or, moved by an
  unscaled offset, cut the reading.
- When more than one factor matches, the highest score wins, and on equal scores the earlier
  factor in the list (`resource-declarations.md`, section Task schema `0.9` multi-scale templates).
- An anchor that does not match leaves the box unresolved: `region_unresolved`, `unresolved`
  `anchor_not_matched`, no provider call, and a required field fails the task with
  `contained_task_ocr_fields_unresolved`. There is no fallback to a fixed box.
- The evidence keeps the declared `offset`, `width` and `height`; `anchor_match.rect` is the
  resampled template's box and `roi` the scaled rectangle.

For example, `offset` `(28, 0)`, 56 by 20, on an anchor that matched at `(90, 70)` at factor 900
reads the rectangle `(115, 70, 50, 18)`. On an anchor without `scales` the same box stays 56 by
20 wherever the anchor matched.

## A region between two templates

`package` revision 48, `ledger` revision 15. An OCR target's region may lie between two templates,
for a text whose width changes: `{"mode": "between_templates", "left": {"anchor_target_id",
"inset"}, "right": {"anchor_target_id", "inset"}, "top": {"from", "offset"}, "height",
"min_width"}`, every member required, no Runtime default. The two anchors are distinct templates of
the same pack whose search region is static (a rectangle or `full_frame`) and that declare `unique`.
As the anchor of such a region a template is not unique when a second place in its search region
(one whose box does not meet its match's) reaches the template's own bar, its threshold less the
instance's template allowance, its joint acceptance (a relative colour, a luma floor) holding there
too, however far below the best that place scores; such an anchor did not match. Its declared
`margin_milli` plays no part there. Everywhere else (a page rule, a check member, a guard, a
`template_relative` region's anchor) the same template is judged as before: only a second place
within that margin of the best fails it. The difference is deliberate: two places that both look
like the anchor, one scoring a little below the other, would leave the region to whichever scored
higher, and the text it reads could belong to either. Each `inset` is `0..=` the coordinate
space's width, `top.offset` `-height..=height` of it (its height either way, so that no region
placed from an anchor inside a frame leaves the `i32` range), `height` `1..=` its height,
`min_width` `1..=` its width, `top.from` `left` or `right`.

On each frame both anchors are evaluated, and in checked `i32` arithmetic:

1. either anchor that did not pass leaves the region unresolved, `anchor_not_matched`;
2. a length follows the factor its own anchor matched at (each `inset`), the others that of the
   `top.from` anchor (`top.offset`, `height` and `min_width`, these two at least 1), each as a
   `template_relative` box's lengths scale; a value out of range is `coordinate_overflow`;
3. the left bound is the left anchor's matched right edge (`x + width`) plus its inset, the right
   bound the right anchor's matched left edge (`x`) less its inset, the top the `top.from` anchor's
   matched top plus `top.offset`; a value out of range is `coordinate_overflow`;
4. a width (right bound less left bound) below `min_width`, the bounds crossed included, is
   `region_too_narrow`;
5. a rectangle `(left, top, width, height)` not inside the frame is `out_of_frame`, its rectangle
   kept in `roi`;
6. else it is the region read.

There is no fallback to a fixed box or a fixed bound: a region that cannot be placed between its
two anchors is not read and no provider is called. A required field fails the task with
`contained_task_ocr_fields_unresolved`, a reading has the problem `region_unresolved`, a value
test's side `region_unresolved`. Asked whether it passed (a page rule, a check member, a guard), a
region with `anchor_not_matched` or `region_too_narrow` did not pass (`failure`
`ocr_region_unresolved`, Workflow #390 R-10); `out_of_frame` and `coordinate_overflow` stay
evaluation errors. Such a target is refused in a page's `forbidden`, directly or as a check member,
and it is never located (`locate`), sampled (`target_consensus`, a sample's jitter), a candidate
layout's slot target, feature or shared read's target, or a color check's region; neither anchor
declares `target_consensus`.

Its evidence (`ledger` 15) names no `anchor_target_id`, `anchor_match` or `offset`; `between` holds
both anchors with their matches (whether or not they passed) and declared insets, `top_from`,
`top_offset` and `min_width`, as declared. `width` and `height` are the rectangle's when there is
one (read or `out_of_frame`), else the declared `min_width` and `height`. A run's evidence brings
both anchors' boxes to the device frame as a single anchor's (`display-adapter.md`, section 8).

## Located text

Workflow #396 REC-1. An OCR target of recognition pack schema `0.7` (task schema `0.9`
`ocr_targets[]`) may declare `locate`; it is then a locate target. It finds one of its
`expected` names among the blocks the provider read in its region, and a `target` or
`offset` click takes the found block, or the declared cell holding it, as its click box.
Every member is written by the pack; there is no Runtime default.

```json
"locate": {"normalize": "identity_v1", "blocks": "detect", "line_merge": {"gap_factor": 0},
           "cells": {"x": 0, "y": 0, "width": 140, "height": 230,
                     "pitch_x": 150, "pitch_y": 240, "columns": 4, "rows": 2}}
```

- `normalize`: `identity_v1`, the identity normalization of candidate names without
  confusions (full-width folding, voiced kana composition, lowercase, whitespace removed).
  Blocks and `expected` values are normalized alike.
- `blocks`: `detect` runs the detector inside the region (rectangle, `full_frame` or
  `template_relative`) and reads every box on its own, with its own rectangle; padding is
  clipped to the requested region. `region` reads the whole region as one block whose
  rectangle is the region; it is refused with `full_frame`. A model folder without
  `det.onnx` fails a `detect` read as a provider failure, never as "not found".
- `line_merge`: required with `detect`, refused with `region`. `"none"` merges no boxes;
  `{"gap_factor": n}` (0..=16) applies the folder's line merge with `n` in place of
  `detector.merge_gap_factor` (`vision-model-folders.md`). Workflow #463 SEL-GRID G2 (since
  0.12.76): a select's shared read, which takes `blocks` and `line_merge` in these words, may also
  declare the `lines` of its name boxes ([selection-graph.md](selection-graph.md), "The lines of a
  name box"; OCR-BAND, their `band_height`, "A band of one line"); a locate target takes no
  `lines` (`UnknownField` at `…/locate/lines`), and a located text reads every block whole, as
  before.
- `cells` (optional): a grid relative to the region's top-left corner, cell
  `k = row * columns + column` from 0; `x`, `y` >= 0, `width`, `height` >= 1,
  `pitch_x` >= `width`, `pitch_y` >= `height`, 1 to 64 cells, the whole grid inside the
  region (a `template_relative` region by its declared size).

Each block is compared on its own, never across blocks: `exact` needs the normalized block
to equal a normalized `expected` value, `contains` to contain it. A block without a
normalized text (longer than 128 characters, blank or holding a control character) matches
nothing. A match is a hit only when the block's confidence is present and at least
`minimum_confidence`. The hit with the highest confidence in milli (rounded down) wins; on a
tie the earlier block in the sorted order `(y, x, height, width, text)`. With `cells`, the
cell holding the hit's center `(x + floor(w/2), y + floor(h/2))` is the found cell.

A locate target that does not pass carries its typed reason as `failure`:
`text_locate_not_found` (no hit; `count` is the number of blocks read) or
`text_locate_outside_cells` (the hit's center lies in no cell). A passing target carries
`located`: the hit's block index, rectangle and confidence in milli, the cell index and
rectangle when `cells` is declared, and `truncated`. When the detector found more boxes
than the folder's `max_boxes`, a read without a hit fails with the evaluation error
`text_read_blocks_truncated` (`count` boxes detected, `limit_count` the folder's
`max_boxes`), and so does a hit of a target that declares `unique` (Workflow #396 REC-2); any
other hit passes with `truncated: true`. A target that declares `unique` fails with
`target_match_not_unique` when another matching block lies within its margin
(`resource-declarations.md`, section Task schema `0.9` unique matches). The task diagnostic stream records
`failure` on the target row, `located` on its OCR row and the outcome of an evaluation
error on its recognition error row.

#463 RG-1 (since 0.12.71): the Lab's `recognize` (MCP `ac_recognize`) answers a locate target
that passed with `matched_rect` the box a `target` or `offset` click starts from there: the found
cell when `cells` is declared, else the found block, `{x, y, width, height}` in the coordinates a
template's `matched_rect` has in that answer (the package's base when the scene was reduced to
it). The box comes from the one function the run takes its click box from, never a second copy,
and the answer's `evaluation.matched_rect` is the same box. A locate target that did not pass (no
hit, a hit outside every cell, or a second match within its `unique` margin, the refusal the run
gives as well) and an OCR target without `locate` answer `matched_rect` `null`, as before; every
other target, and every other member of the answer, is answered as before. The answers built by
the same function carry the box too: the `evaluation` of `is-visible`, and that of `tap-target` in
the drive record of its recognition. What `tap-target`'s dry run plans to press is the target's
declared static `click`, not the located box: where the OCR target declares one, the dry run plans
that `click` and its answer's `evaluation` carries the box; where it declares none, the dry run is
refused `validation_failed` (the target has no click field) after that drive record is written,
and answers no box.

Reads are counted per consumer: one page recognition (every page rule of the page set) or
one guard evaluation. The reads are those of locate targets and (Workflow #396 REC-6) of value
tests' sides, which read an ordinary OCR target as one request of its own region. Workflow #396
REC-8: a page recognition also reads each field, reading or `0.7` collection target of its task
that a page names, directly or as a member of a check; since that observation is kept by
target, each such target is one read of its own region, even when another read has the same
request. Other ordinary OCR targets are not reads. A consumer
reads with at most 4 provider calls and at most one frame
of summed region area, each distinct request once; requests are the same when their
resolved region, model, languages, timeout, `blocks`, `line_merge` and (Workflow #428 CFL-2,
since 0.12.29) `preprocess` chain are equal: one region read with two chains is two requests,
and two targets that copy one chain verbatim are one ([recognition-preprocess.md](recognition-preprocess.md),
"Hand-over"). Within one
Scene a request calls the provider once; a later locate target with the same request reads
the remembered result, with the chain's evidence and without running the chain again.
Admission counts every consumer statically (a `template_relative`
region counts as its own request) and refuses an exceeded budget with
`resource_declaration_invalid` at the page (`/pages/<i>`) or guard
(`/operations/<i>/guard`) that exceeds it. A read that would exceed the budget at run time
fails before the provider call with `text_read_budget_exceeded` (`text_read_budget`
`calls` or `area`, `count` used, `limit_count`). A sample deadline too short for the read
calls no OCR.

A guard declares `verify_text` naming its own target, a locate target (task schema `0.9`).
Its input is taken by a `target` or `offset` click: the click box is the found cell when
`cells` is declared, else the found block; `offset` is relative to that box's top-left
corner. A text guard never takes `target_center`. A click box outside the frame fails with
`contained_task_input_out_of_bounds`. A locate target that does not pass refuses the guard
(`contained_task_guard_refused`, its reason as the `cause=` token of the detail); an
evaluation error fails the guard evaluation (`contained_task_guard_evaluation_failed`), and a
failure of the vision provider, which fails or answers invalidly, fails it with
`contained_task_vision_provider_failed` and the same detail (#469 D4b, since 0.12.63). In every
case no input is sent.

A locate target is refused as an OCR field or reading `target_id`, an OCR relative anchor,
a candidate layout slot target or feature, and with `target_consensus`. Every locate
declaration error is refused with `resource_declaration_invalid` at its JSON pointer.

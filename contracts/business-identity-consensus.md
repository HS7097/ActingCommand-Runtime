# Business identity, consensus and catalog authoring

These optional declarations extend recognition pack `0.7` targets, candidate layouts and task
source declarations (task `0.6` through `0.9`). The package carrier, physical `{layout_id}#{slot}` IDs, feature limit
(8), slot limit (64), provider evaluation limit (16 OCR/NN calls per projection), and 32 KiB
core projection limit remain unchanged. An undeclared capability uses the single-frame path.

## Identity and readable attributes

A feature has `value: "identity"` and a required `identity` object:

```json
{
  "name": "business_id",
  "value": "identity",
  "identity": {
    "entries": [{"id": "item_a", "variant": "short", "aliases": ["Item A", "A item"]}],
    "recognition": {
      "kind": "ocr_aliases",
      "max_distance": 1,
      "minimum_margin": 1,
      "minimum_confidence_milli": 850,
      "confusions": {"0": "o"}
    }
  }
}
```

The existing slot `targets` map binds an OCR identity feature to its OCR target. When the layout
declares a shared OCR read (Workflow #396 REC-8, `selection-graph.md`, section Shared OCR read)
and the target lies inside it, the target's text is that of the read's blocks whose centers lie
in its region, joined in `(y, x)` order, with the lowest of their confidences; a region without
blocks reads an empty text without a confidence, which is Unknown by the rules below. The pack
declares the identity domain as its entries: 1..=1024 unique `(id, variant)` pairs, with no
separate cap field; identifiers/variants are nonempty, control-free, at most 128 bytes. Each entry has 1..=8 aliases of at most 128 Unicode characters/512 bytes.
Normalization folds fullwidth ASCII and halfwidth katakana, composes voiced kana, lowercases,
removes whitespace, then applies up to 32 explicit simultaneous single-character confusion
substitutions. The same normalization applies to aliases and readings. The bounded edit
distance is at most 8; the required runner-up margin is 1..=9. Confidence is integer milli
in 0..=1000, with a required floor in 1..=1000; missing confidence remains unknown.

Icon recognition instead declares `{"kind":"icon_templates","minimum_score_milli":900,
"minimum_margin_milli":50}` and each slot supplies `identity_templates[feature_name]`, with
1..=16 `{id, variant?, target_id}` entries naming existing template targets. Thresholds are
1..=1000, margins 1..=1000. The template score is normalized integer milli. Each pool closes
against the feature's identity domain and contains no repeated target ID. A slot's entry is
evaluated as its target is, in the target's own region; its target's colour check changes only
the target's own pass (and, for a check relative to the match, which match the score is taken
at), never whether the entry competes. A slot's pool takes no `other` entry (`UnknownField` at
`…/slots/k/identity_templates/<feature>/<n>/other`); a `repeated_anchor` layout declares its pool
on the layout ("A layout's pool" below).

**A layout's pool** (Workflow #503 LIST-B, since 0.12.93; [v012-register.md](v012-register.md)
§1.536). A `repeated_anchor` layout may declare a picture identity feature: an `identity` feature with `icon_templates` recognition and a `region`, the
rectangle relative to each instance's origin in which its pictures are scored (its corner moves
with the instance as a feature's `offset` does, scaled by the factor the anchor matched at; its
size is kept; a sample's jitter shifts it). The layout declares the feature's pool once, for every
instance, in its own `identity_templates` (a map from the feature's name to its entries, as a
slot's): 1 to 128 entries, of two kinds:

- `{id, variant?, target_id}`, the picture of a key, an entry of the feature's identity;
- `{"other": true, target_id}`, the picture of a known card that is none of the keys; it names no
  `id` and no `variant`, and `other` is written only as `true`.

The pool holds at least one key entry and names no target twice. Every entry's target is a raw
`template` target without `mask`, `scales`, `unique` or `luma_floor`, whose `color_check`, when it
declares one, is `template_relative`. Of the target the pool uses its image and its colour check;
its own region (its search region) is not used. Its own threshold judges no entry, the identity's
`minimum_score_milli` and `minimum_margin_milli` do; but (fix round 1, the review) for a target
with a colour check it decides where the colour is measured at all: only at a match that reaches
it. So a target of the pool that declares a colour check keeps its own threshold (its own, else
the pack's default) at or below `minimum_score_milli / 1000`: a score that could win has then had
its colour judged. Each refusal names its pointer
(`/candidate_layouts/<i>/identity_templates/<feature>/<n>/…`, `…/features/<j>/region`).

**The judgement, one place.** On each actionable instance every entry is scored in the feature's
region (`SceneEvaluation::evaluate_template_regions`, the image matched inside the region), and the
identity mapping judges the read once, with every score
(`CandidateIdentityDeclaration::read_pool`):

- an entry whose target declares a colour check that failed where the template matched does not
  compete at all: it is neither the best key nor the best `other`, so two entries of one drawing in
  two colours are told apart by their colour checks, and the margin is judged among the entries
  that remain. A colour that was not measured (the template did not reach its target's own
  threshold on this instance) is no failed check: the entry competes on its score, which by the
  rule above is below `minimum_score_milli`, so it cannot be the read but still holds every other
  entry to the margin (fix round 1: counting it as failed let an `other` picture pass over a card
  whose key stood just under its threshold). Where the template did reach its threshold a verdict
  was due, and a colour that could not be read there did not hold;
- **a key**: the key entries that compete judged as a slot's pool is (the best at
  `minimum_score_milli` or above and clear of every other key by `minimum_margin_milli`), with the
  best `other` entry counted as one more competitor of a different identity for the margin;
- **none of the keys** only when the best `other` entry's score is at least `minimum_score_milli`
  and exceeds the best key entry's by at least `minimum_margin_milli`; its feature is Unknown
  `out_of_domain`;
- **unread** in every other case, with the reasons that exist: `low_confidence` when no key reached
  the threshold or none competed, `ambiguous` for a key and an `other` within the margin or two
  keys within it.

A pool without an `other` entry whose entries all compete answers the feature a slot's pool answers
over the same scores. There is no rule that passes over a card whose every score is low: a card no
picture recognises is unread.

**What a colour check risks, for the author** (fix round 1, the review). Entries that share one
drawing are told apart by their colour checks alone: the margin cannot separate them, their scores
are equal. If a card's own entry fails its colour check by a little (a highlight on the selected
card, a badge over the patch the check reads) while another entry of the same drawing passes, the
card is read, with confidence, as that other entry: as a wrong key, or, when the other entry is an
`other` picture, as none of the keys, which reads its key 0 and is corrected by nothing. The
tolerance is the `max_distance` (and the `alternatives`) the target's `color_check` declares. So
the colour checks of entries that share a drawing accept disjoint colours, each in every state a
card can show (selected, marked, dimmed); the patch a check reads lies where no overlay falls; and
whoever accepts such a package compares frames of every state against the offline check's answer
(`package list-check`: the best key, the best `other` entry and the count of entries whose colour
failed, [resource-readings.md](resource-readings.md), "Offline").

**Beside the projection.** The full scores go nowhere else: not into the projection, not into a
hash, not into a record. The projection carries the mapped feature (the known key, or Unknown with
its reason) and no recognition evidence of the feature (the evidence is optional per feature, and
the shape admits no smaller form without a new variant). What the mapping judged of each sample
(its mark, the best key and the best `other` entry with their scores, the threshold and the
margin) is handed beside the projection (`CandidatePoolJudgements`), as a select's dry run is
handed the reads of a name; the layout's one function gives every reader a position's mark from
it (`CandidateLayout::name_mark`), and only a list reading's dry run keeps it past its viewport.

**The bound and the diagnostics.** One viewport needs at most 128 × 64 = 8192 template evaluations
(entries × instances), bounded only by the step's deadline, checked before each evaluation; the
projection's limits do not count them (they are no OCR or NN evaluation, and nothing of them enters
the projection). The run's timing counts a pool's evaluations on a projection in aggregate, as one
evaluation of their time together; a template that was evaluated writes no diagnostic row of its
own (a slot pool's entry writes one), and the row a task diagnostic writes has no member that could
say "a pool of N templates over M instances", so none is written for the pool beyond the timing. A
template whose evaluation fails is recorded as any failed evaluation is (its diagnostic row with
the recognition error) and fails the projection, `candidate_feature_failed` naming the target. A
person diagnosing a slow pool reads the run's timing (its evaluations' count and time); one
diagnosing a wrong read runs the Lab's `package list-check` over saved frames
([resource-readings.md](resource-readings.md), "Offline"). The cost of the evaluations was not
measured.

A select step, with a scan or without, over such a layout is refused in this release
([selection-graph.md](selection-graph.md), "Rules"). A pack that declares the members needs
`package` revision 29 ([component-interfaces.md](component-interfaces.md)): a Runtime before 0.12.93
refuses them at its declaration gate (`UnknownField` at `/candidate_layouts/<i>/identity_templates`
and `…/features/<j>/region`).

A destination may also read a chosen identity back from images (Workflow #308 SEL-L4b-T,
[selection-graph.md](selection-graph.md), "Expected identity"): an `expect_identity` with
`templates`, 1..=16 `{id, target_id}` entries naming existing template targets of one shared
rect, closes against the identity domain of its `choice_of` step, whichever recognition kind
that identity uses. That pool is not the slot's `identity_templates`: each entry passes by its
own target's threshold, and exactly one business ID among the passing entries is the reading,
with no separate score or margin.

Best/runner-up comparison is between different business IDs. Multiple aliases or templates
of one ID are not competitors. An equally good unresolved variant of the winning ID is
ambiguous. Missing, out-of-domain, low-confidence and ambiguous readings are typed `unknown`
features.

Workflow #503 LIST-A (since 0.12.90, `v012-register.md` §1.533). Beside the known identity and the
unread reading, the OCR mapping gives each read one more mark, *none of the wanted keys*, in the
same judgement (`CandidateIdentityDeclaration::mark_ocr`): its normalized text is not empty, its
confidence is at least `minimum_confidence_milli`, and its distance to every alias of every entry
is greater than `max_distance + minimum_margin` (the distances the mapping bounds at that limit,
plus one). Every other unknown read is *unread*: empty, missing or below the confidence floor,
within `max_distance + minimum_margin` of an alias without matching one, ambiguous; an icon
identity reads no text and gives the mark to no read. The mark changes no feature, hash, record
or decision: a read so marked keeps its `low_confidence` feature. A list reading that declares
`others: pass_over` takes it ([resource-readings.md](resource-readings.md), "A list of the wanted
keys only"), from the projection's own recognition evidence of the read (`CandidateLayout::
name_mark`); no reader judges a distance or sorts the unknown reasons itself.

Workflow #503 LIST-A3 (since 0.12.91, `v012-register.md` §1.534). Beside the mark, the OCR mapping
gives a read its *nearest wanted name* (`CandidateIdentityDeclaration::nearest_ocr`): the entry
and the alias whose normalized text lies at the smallest edit distance from the read's normalized
text, the first in declaration order among equals, with that distance and the limit
`max_distance + minimum_margin`. The distance is measured as the mark's is, after the same
normalization and confusions, by the same distance function, here not bounded at the limit: a
read seven edits from its nearest alias says 7, where the mark's comparison stops at the limit
plus one. A text that normalizes to nothing (empty or overlong) has none, and an icon identity,
which reads no text, gives none. The read's confidence plays no part in it. `read_ocr` gives a
read whole as a reader shows it: its text and confidence, the mark, why it names no key (the words
of `map_ocr_with_cause`) and the nearest name; the layout hands the mapping the projection's own
evidence of each sample (`CandidateLayout::name_readings`). The dry run of a list reading shows it
([resource-readings.md](resource-readings.md), "Offline"); it changes no feature, hash, record or
decision, and no reader computes a distance itself. A known `identity` feature carries `value` (business ID), `variant`, `source`,
`distance` and `confidence`; selection-policy consumes `value` through its existing
`enum_string` field and inline lookup. Its declared enum must equal the identity domain, so
the policy's enumerated-member limit is 1024 as well. A large domain reads per-identity values
from a record-list fact through `keyed_fact` (see selection-policy.md) rather than from a
lookup, which stays bounded to 512 entries.

For current numeric attributes, `value: "ocr_integer"` requires
`integer: {min, max, format?, part?, minimum_confidence_milli}`. It reuses the existing
`OcrUnsignedIntegerFormat` parser after whitespace trim. `format` defaults to `ascii_decimal`;
`comma_grouped`, `current_capacity`, `times_prefixed` and `clock_hms` keep their
`ocr-fields.md` semantics. `part` (Workflow #411 B2) names the part of a `current_capacity`
text `a/b` the feature reads, as a value test side's `part` does: `capacity` the right-hand part
`b`, `current` the left-hand part `a`; without `part` the feature reads `a`, as before. The range
applies to the part read. `part` is declared only with `current_capacity`; with another format the
layout is refused (`InvalidValue`). It belongs to `package` revision 6. Bounds satisfy
`0 <= min <= max <= 2^53-1`; confidence is 1..=1000. The result is a real integer, not a milli
quantity. Missing/low confidence and failed parsing produce typed Unknown. `passed` and
`measure_milli` retain their existing meanings, including OCR confidence for `measure_milli`.
A `passed` feature whose template did not pass carries the confidence 1000 less the template's
score (the score held to 0..=1000 first), how sure its "no" is; one whose template passed, and
every other kind's, carries the evaluation's own as before.
Workflow #506 S5 (`package` revision 35, since 0.12.108): `integer` may also declare
`dictionary`, the number's dictionary of a reading mark's value, `words` included
([ocr-fields.md](ocr-fields.md), the paragraph of Workflow #506 S5), applied after the trim and
before the parser, and `when_seen`, checks of the same card that stand for a number ("A check that
stands for a number" below). Without either the feature reads its text as before.

The layout's `unknown_identity` defaults to `reject`. Explicit `readable_attributes` allows
ranking using known current attributes. Hard gates cannot substitute a passing verdict for
Unknown. Scoring substitutions are allowed only for identity terms and only if their weighted
contribution is nonpositive; all other scoring inputs must be known. An unresolved declared
consensus rejects the candidate regardless of this fallback.

The candidate content hash includes identity ID, variant and source, all scalar feature
values, Unknown reasons, and physical geometry. Confidence, directory distance, raw sample
evidence and frame identity remain evidence outside the hash. H1/H2 independently construct
their projections. A changed identity, variant, attribute or slot arrangement invalidates
confirmation. Confirmation evidence retains the typed H2 projection when it has recognition
evidence; the click rectangle and input frame reference come from its current final frame. A
select over a scan (Workflow #308 SEL-L4b, [selection-graph.md](selection-graph.md), "Select
over a scan") confirms differently: by the business identity at the chosen content position
only, on a fresh frame aligned against the scan's content map. It compares no hash and no
other instance.

### A check that stands for a number

Workflow #506 S5 (register §1.571; `package` revision 35, since 0.12.108). A card may show that
its number is gone without a text where the number stands: a stamp or a ribbon over its picture,
or a grey veil over the whole card. Such a card is read by a check of the card, and the
`ocr_integer` feature says which check stands for which number:

```json
{"name": "stamp", "value": "passed", "target": "card/stamp", "offset": {"x": 4, "y": 4}},
{"name": "left", "value": "ocr_integer", "target": "card/left", "offset": {"x": 60, "y": 40},
 "integer": {"min": 0, "max": 99, "minimum_confidence_milli": 800,
             "when_seen": [{"feature": "stamp", "value": 0}]}}
```

- **Declaration.** `when_seen` holds 1 to 4 entries of exactly `feature` and `value`. `feature`
  names a `passed` feature of the same layout declared before the integer feature: a card's
  features are judged in their declared order, so the check's verdict for the same card is known
  when the integer is judged (else `InvalidValue` at `…/integer/when_seen/<k>/feature`). `value`
  lies in the feature's `min..=max`; the member is refused beside `current_capacity` and
  `clock_hms`, and with other than 1 to 4 entries (the layout's rule,
  `CandidateIntegerDeclaration::validate`, which judges the range first, so a reversed range is
  refused as a range).
- **Refusals of a reading no check would judge** (fix round 1). An entry that names the same
  `feature` as an earlier entry, and one whose check reads the integer's own target at the same
  place (both declare the same `target` at the same `offset`, or a slot maps both names to one
  target: the check would stand beside the very text it stands for), are refused, each
  `InvalidValue` at `…/integer/when_seen/<k>/feature` with its own message
  (`CandidateLayout::misplaced_seen_feature`). A card's features carry no page declaration, so
  the page's required and forbidden targets that refuse a mark's check
  ([resource-readings.md](resource-readings.md), "A check that stands for the number") have no
  counterpart here.
- **Where each refusal points.** The recognition pack's reader (`validate_candidate_layouts_wire`,
  then the pack's rules) refuses a wrong JSON type (`InvalidType`) or another member
  (`UnknownField`) of `dictionary`, of a word or of an entry at its own pointer, the rules of
  `CandidateIntegerDeclaration::validate` at `…/features/<j>/integer`, and an entry's check at
  `…/integer/when_seen/<k>/feature`. The declaration gate of the containment crate reads a layout
  whole: it refuses a wrong shape of either member at the layout (`InvalidType` at
  `/candidate_layouts/<i>`, with the parser's message) and the rules of `validate` at
  the layout too (`InvalidValue` at `/candidate_layouts/<i>`); only an entry's check it refuses at
  `…/integer/when_seen/<k>/feature`.
- **Judging.** For each actionable card, the entries are judged in their order before the text is
  read. The first whose `passed` feature the card carries as `true` holds: the feature is
  `Integer {value, confidence}`, the entry's number at the check's own confidence (none for a check
  whose kind gives none), checked against the range as a read text is, and the integer's target is
  not evaluated for that card. A check the card carries as `false` is not seen, and so is one the
  card does not carry (a slot that maps no target to it). Where no entry holds, the text is read as
  before: a number that is readable is still read, and a number hidden under a stamp the check did
  not see stays `out_of_domain` as before. A `passed` feature has a verdict wherever its target
  was evaluated; an evaluation error fails the projection as before: a card's check whose
  evaluation fails is not taken as not seen (a mark's is; register §1.571, fix round 1, says why
  the card's is the safe direction).
- **A check counts as seen by its own pass rule** (fix round 1, the rule of both forms): the
  reading it gives carries the check's score where the check has one and none where it has none;
  a page's reading mark, whose value is published as a fact and must carry a score, refuses a
  check that has none, and that difference is deliberate. On a card any `passed` feature may
  stand: a colour, colour digest, colour share or composite check gives `Integer {value, confidence: null}`, and
  the integer's own `minimum_confidence_milli`, the floor of its text's read, does not apply to
  it. A grey veil with no text is seen only by such a check.
- **Evidence.** A feature given by a check has one evidence sample on the transaction's current
  frame whose input is `scalar`, the check's own value (`{"type": "boolean", "value": true, ...}`),
  where a read feature's input is the OCR text; the check is the first entry of `when_seen` the
  card carries as true, and its target's evaluation is recorded as every evaluated target's is.
  No member, record or code is added; the candidate content hash covers the feature's value as for
  any integer.
- **Consumers.** A list reading's column and a select's field read the integer as any integer:
  a card with a check that holds is a known row with that number (its confidence the check's),
  where before an unreadable number made the list's position unread and the whole list give no
  reading; a policy compares it as a number.
- A Runtime before 0.12.108 refuses a feature's `integer` that declares `dictionary` or
  `when_seen` at its declaration gate (the `integer` object denies unknown members:
  `resource_declaration_invalid`, `InvalidType` at the layout).

## Finite consensus

The task and recognition pack can declare `target_consensus`, keyed by an existing target ID:

```json
{"target_consensus":{"ready":{"samples":[{"frame":0},{"frame":1},{"frame":2}],"k":2,"sample_interval_ms":50}}}
```

OCR, template, color and color-digest predicates use `k`-of-N through
`SceneEvaluation::evaluate_target`; page rules, composite checks and input guards consume
that same result. A target's frame indices are contiguous from zero, its interval is bounded
to 1..=1000 ms when multiple frames are used, and multiple targets share the pack's interval.
At least one sample uses the current frame with zero jitter. The current sample supplies
the result's geometry. Single-frame target parameter variants require no additional captures.
NN and composite targets do not declare sampling; composite members may declare it.
Candidate feature mapping declares its own sampling on raw targets. One raw target has one
sampling declaration owner: targets throughout a candidate feature's reference closure,
including composite members, and OCR per-frame template anchors use raw recognition.
Raw OCR observation explicitly refuses
predicate consensus; authors use a separate raw reading target for inventory fields.

Workflow #411 B1 (register §1.163). A value test whose side declares an `agreement`
([resource-declarations.md](resource-declarations.md), value tests) is sampled as a target
under `target_consensus` is, though it declares none (a declared `target_consensus` on a value
test is refused as before): the evaluator holds for it an entry of one unperturbed sample on each
of its frames, the current frame last, at the agreement's `interval_ms`, so every observation of
the task takes its frames and the budgets below count them (its provider time is its sides'
timeouts on each frame). Its interval is the pack's one interval like every multi-frame
declaration's. The agreement, not the entry's `k`, decides each side's value: the one value read
on at least `k` of the side's frames (the `k_of_n` rule of `ocr_integer` below), otherwise
`no_agreement`. Each frame's evaluation of the test is recorded as a sample with the guard
phase `agreement_sample` (`contracts/v012-register.md` §1.153 LR-6), the others' as
`candidate_sample`; a provider failure on a frame fails the evaluation without a sample row.

Each feature may declare `consensus: {samples, aggregate}`. `samples` has 1..=5 entries:

```json
{
  "samples": [{"frame":0}, {"frame":1,"dx":1}, {"frame":2,"dy":-1}],
  "aggregate": {"kind":"majority","k":2}
}
```

`frame` defaults to 0 and lies in 0..=4. `dx`/`dy` default to 0 and lie in -8..=8 pixels.
The union of declared frames must be contiguous from 0. A multiple-frame layout requires
`sample_interval_ms` in 1..=1000; single-frame layouts require 0 (the default). Jitter shifts
fixed regions or existing template-relative offsets; keyword regions with nonzero jitter
are refused. Rectangles must remain in the coordinate space. The optional `template_metric`
is the existing `ccorr_normed` or `ccoeff_normed` parameter; non-template targets reject it.
OCR, template, color and color-digest targets support sampling. NN and composite targets
retain their single evaluation semantics and cannot declare consensus.

The sample list is the one total budget: frames, jitter and parameter variants are not
multiplied into separate hidden lists. Samples must differ in actual frame, region or effective
recognition parameter. Duplicate declarations, including an explicit default metric paired
with the same implicit default, are refused before execution. Reusing a frame reference does
not create another frame. Shared references to the same target/sample share its recorded evaluation. Unaggregated
attributes are read from the transaction's latest frame. Evaluations cannot be reused across
transactions, geometry changes, effects, or H1/H2.

| Feature | Aggregation |
| --- | --- |
| `passed` | `k_of_n {k}`: true at k true votes; false when even all unknown votes cannot reach k; otherwise Unknown |
| `measure_milli`, `ocr_integer` | `median`: lower middle observed value for even N, all samples required; or `k_of_n {k}`: one unique value with at least k identical readings |
| `identity` | `majority {k}`: meet k votes first, then higher vote count, then smaller observed directory distance; an unresolved tie is ambiguous |
| `identity` | `closest_single {maximum_distance}`: smallest observed directory distance under the explicit 0..=1000 cap; a tied different identity/variant is ambiguous |

`k` is 1..=N. Votes group the stable `(id, variant)` tuple after each sample's alias/template
mapping. Samples missing because of a provider, capture, recognition or ledger failure fail
the operation; they are never negative votes. The typed `recognition_evidence` in the core
projection includes each frame index/RGB8 SHA-256, input text/confidence, icon scores or scalar
reading, and its mapped value; Workflow #503 LIST-B: but a layout's pool, whose scores are judged
beside the projection and go nowhere else: not into the projection, not into a hash, not into a
record ("A layout's pool" above). Aggregation is a pure function of these recorded values.
The original artifact and projection byte limits apply; a refusal never truncates a decision.

The kernel owns capture and waiting under its existing Runtime lease/cancellation checks.
For one select, admission sums `2*C + (2*F-1)*P + G*(1 + (F>1))`: `C` is one candidate
projection's declared provider timeouts and waits, `F` its frame count, `P` one complete page
capture transaction's provider timeouts and target-sample waits, and `G` one guard's provider
timeouts. H1 and H2 each add `F-1` page capture transactions, H2 has one fresh initial capture,
and an H2 projection that adds frames also checks its guard on the final frame. The initial
page transaction before StepStarted has its own entry-observation budget. The sum must fit
the original step/task limits at preparation and the remaining budget before selection starts.
The sum is taken where the pack declares target consensus or the layout declares consensus.
EMPTY-CONFIRM: a single-frame select whose decision ends it on one frame confirms that end on a
further frame with the H2 part of the same sum, `C + F*P` and its guards, which a selected
candidate's confirmation spends; the sum and admission are unchanged, and with less than that part
left the end stands unconfirmed ([selection-graph.md](selection-graph.md), "Confirming a one-frame
end"). A layout with consensus takes that frame at once; without consensus the kernel may first
wait for the layout's slots to be still, within the step's deadline less what that frame then
takes, comparing only the slots of the frames it waits on, which it does not recognize.
Workflow #448 SBUD-1 (since 0.12.57; [v012-register.md](v012-register.md) §1.333): a layout
with consensus, or with a feature that reads an identity or an integer, is projected through
the candidate sampling even without consensus, and the projection checks, once its frames are
taken and before any provider call, that what is left of the step's deadline holds `C` less
the waits between its frames. Admission compares that need, taken from the same function, with
the step's limit for every select step, single-frame or over a scan, and every list reading
([resource-readings.md](resource-readings.md), "List readings"): the smaller of the step and
task timeouts, or a scan's `max_ms` capped by the task's. A larger need is refused with
`recognition_sample_budget_invalid` (`required_ms`, `limit_ms`, `pack_operation_id`); a need
equal to the limit is admitted. In a pack with target consensus a list reading's `P` is compared
with its scan's `max_ms` too, since every capture of its scan samples its page. Before 0.12.57
only the sum was compared, so a layout without consensus passed admission whatever its need
and its step failed at every run with `candidate_sample_budget_insufficient`.
SCAN-MEASURED (since 0.12.169): admission keeps the declared need, and so does every
run check of a single-frame select, its confirmation and a list reading. A select over a scan
checks the first viewport it reads against the declared need too; each later viewport it reads
(coverage, rewind, return and the confirmation frame alike) is checked against the smaller of
the declared need and the longest projection the scan has measured on the budget clock (from
before its first check to after its recognition) times `execution.scan.measured_margin_milli`
thousandths ([runtime-config.md](runtime-config.md), "A scan's need from what it measured"), both
before a layout with consensus takes its frames and before the recognition; a refusal by the
measured need carries `required_measured`. A runtime that hands no margin checks every viewport
against the declared need. The step's deadline does not move. Each recognition of a projection
still checks its own limit against the sample deadline before it starts (in the recognition
pack); its refusal is `candidate_sample_deadline_exceeded` when the deadline had passed and
otherwise `candidate_sample_budget_insufficient`, `required_ms` that recognition's limit (or, for
a recognition over several frames, the sum of the limits of the frames it still had to read) and
`remaining_ms` what is left, never `candidate_feature_failed`. So a layout whose names one shared
text read serves (Workflow #396 REC-8) gains nothing from the measured need: its declared need is
then that read's own limit, which the read still checks against what is left (a known limit).
Page references include all predicate roles and composite members; sampled target cache reuse
is counted once per context, while ordinary provider references retain their actual call count.
Capture, local computation and ledger costs use the same absolute deadline without a separate
duration allowance. Execution also checks remaining time; bounded waits
are recorded as page-recognition waits and actual backend time as recognition evaluation.
No sample delay occurs after an input Intent. For a select over a scan (Workflow #308 SEL-L4b)
this rule applies to the selecting tap; the scan's moves, inputs that come before that tap, are
each followed by their declared settle waits (`scan.settle`). The final tap still uses the
normal fenced input path. A consumer that does not sample (`sampling_supported`) explicitly
refuses sampled task execution; the sampling checkpoint only reports a cancellation, under its
own code.

**Observe-only retries (Workflow #386 SR-1).** An observation (a capture with its samples and
recognition) whose sampling runs past its window is made again in a new window of the same
length, within the task deadline, without repeating any input: before the input the step's frame
is captured and guarded or selected again (a selection writes another record; `StepStarted` is
not written again), after the input the wait for the destination observes again. The number of
retries is the step's pacing, `scheduling.recognition.sample_timeout_retries` (default 2) plus
the pacing curve's extra retries of the step's stage (Workflow #385 P-k). Once they are spent
the run ends with `recognition_sample_deadline_exceeded` or `candidate_sample_deadline_exceeded`
and `attempts` (the retries made), `timeout_ms` (the window) and `stage` (which observation:
`observation_entry`, `observation_before_input`, `observation_after_input` or
`observation_page_wait`). A new window whose remaining task time cannot hold the recognition
ends before any capture with `recognition_sample_budget_insufficient` or
`candidate_sample_budget_insufficient` (`required_ms`, `remaining_ms`). The one sampling
deadline check before an input precedes its effect intent. Workflow #411 B1 (follow-up
BT-B1-FIX): every recognition a timed-out observation started ends before the observation is
made again. The deadline after the frame's capture is checked before its recognition starts; a
recognition whose evaluation finished records its completion before the timeout; one the timeout
cut short, or that matched more than one page of an exclusive set, has no result and is closed by
its `recognition.failed` record (`outcome` `recognition_sample_deadline_exceeded` with the retries
made so far, the window and the stage).

The kernel captures one bounded frame transaction for page detection, required-home checks
and input guards; it checks geometry and cancellation between captures and records each
backend call before continuing. Target raw outcomes carry typed sample frame hashes, effective
parameters, actual durations and optional verdicts (`null` on a failed call). Target aggregate
rows retain `k`, per-sample evidence and the verdict. Sample records and their OCR children do
not claim the latest capture's frame ID. The existing diagnostic artifact keeps raw inputs;
single-frame offline consumers retain them inside `sample_evaluations` instead.

The select deadline is fixed at StepStarted and capped by the existing task deadline. H1/H2,
each additional page capture, target and candidate evaluation, confirmation guard and final
pre-input check inherit it. A select over a scan (Workflow #308 SEL-L4b) has the deadline
min(StepStarted + `scan.bounds.max_ms`, task deadline), and the step timeout does not apply to
it; its preparation budget and every state of its scan are checked against that deadline.
Entry-recognition and postcondition observation loops likewise retain the deadline established
by their caller for that observation phase.

`SceneEvaluation::project_candidates` is the single-frame adapter;
`project_candidates_with_samples` consumes the exact scene set and uses the same mapping and
aggregation. Offline `observe` and online contained observation use this owner. Offline
`observe`, `do`, `detect-page`, `current-page`, `recognize`, `is-visible`, `ensure` and `wait`
take up to five `--scene` frames, oldest first, the last the current frame; target consensus and
page detection use the last frames they require and a layout its last `required_frames()`; too
few, too many, mismatched sizes or extra frames for a package without multi-frame agreement are
refused with `validation_failed` (`argument: --scene`). Offline frames carry no time, so the
declared interval is the author's to respect; the frames are taken as one screen, without a page
check per frame, as replay takes its frames (#411 Lab B-2).
The Lab's `--capture` client forms (`do --capture --dry-run`, `ensure --capture` and
`wait --capture`) supply the same frame set from the Runtime: the frames target consensus
requires, read-only captures the declared interval apart (unscaled), oldest first, the last the
current frame, for each observation and each wait poll, evaluated as offline frames are; an input
on the instance between the first and the last capture fails them with
`observation_samples_interrupted` (#411 Lab L5c,
[contained-lab-operation.md](contained-lab-operation.md)).
Online contained observation (observe, and every observation of a Lab `do`) supplies the
frames target consensus requires, captured as one transaction
([contained-page-observation.md](contained-page-observation.md)), and reports
`recognition_coverage` with `provided_frames` equal to `required_frames`; a Lab `do`'s
observations are page observations and, like the kernel's page waits and guards, do not
project a layout that needs more than one frame (`candidate_projection_skipped`,
`aggregation: not_requested`), which does not make them partial (#411 Lab L5). Online
`observe` projects a candidate layout that needs more frames over its own series: further page
observations the layout's interval apart, each on the same page and frame size (else
`candidate_sample_page_or_geometry_changed`), projected as a select step projects them, at most
25 frames per observation (a layout beyond that is refused with `candidate_samples_unavailable`
and recorded as a partial observation with no successful recognition) (#411 Lab L5b,
[contained-page-observation.md](contained-page-observation.md)). Public candidate rows use the strictest privacy of
their referenced targets; full inputs stay in controlled evidence. Target sampling likewise
reports required/provided frames and `recognition_coverage`; an observation with fewer frames
than its target consensus requires has no successful recognition. Required raw sample
evidence exceeding the existing observation budget fails instead of being omitted; it is
admitted before any omittable row, so only required evidence that alone exceeds the budget
fails (#411 A21, [contained-page-observation.md](contained-page-observation.md)).

## One static catalog

`actinglab resource catalog --repo <root> --catalog <JSON> --catalog-server <server>
[--field business_id]` returns deterministic authoring JSON without network access. The input
schema is `actingcommand.business-catalog.v1`: `catalog_id`, `recognition` (the identity
recognition object above), `pools` (ID to positive capacity) and 1..=1024 `entries`.

Each entry has a unique stable `id`, optional `variant`, `names` (server to 1..=8 names/aliases),
optional `duration_seconds`, `costs: [{pool_id, amount?}]`, `rewards`, optional
`preference_milli`, and `source: {uri, date}` with a calendar-valid `YYYY-MM-DD` date.
Variants that need different lookup values have their own stable row IDs. Input is at most
1 MiB, output at most 2 MiB; identifiers, pool counts and effect counts are bounded. Unknown
fields, duplicate row IDs and unclosed pool references are errors. The selected server must
have a name mapping for every row. Icon target pools remain part of the existing layout.

A reward is `{pool_id, quantity_milli?, probability_milli?, batches?, confidence_milli?,
observation_source, observed_amount?}`. Quantity is per successful batch in milli real units;
probability and confidence are separate 0..=1000 values; batches are 1..=1,000,000.
`observation_source` retains the scheduling values `self_reported`, `scan_verified`, `inferred`.
`observed_amount` is retained only as provenance, never published as an inventory fact.

The generated object carries the exact source SHA-256 and source rows, `identity_feature`,
the matching selection-policy `policy_field`, and existing typed `lookup_transforms` for
duration, costs, expected rewards, probabilities, evidence confidence and preferences.
Duration/cost values are converted to milli units for `value_milli`; already-milli dimensions
keep their units. Missing keys have no default and remain lookup misses, with explicit
`unknown_values`. Authors assign policy weights and all business hard gates themselves.

`scheduling_produces` targets `actingcommand.scheduling.v2` and emits only
`expected_amount_milli`, never `amount`. It computes
`quantity_milli * probability_milli * batches / 1000` with checked bounds and requires exact
milli representability, `expected <= pool.capacity * 1000`, and `expected <= 2^53-1`.
`1000 * 400 * 1 / 1000 = 400`
means 0.4 real units. Evidence confidence does not multiply this number. Missing expectation
dimensions or confidence omit that effect and report their unknown fields; a genuine known
zero remains zero. Static catalog JSON is never a Runtime input parser or inventory owner.

## Preparation coverage

`actinglab package preflight --package <directory | .zip | .json container>` (Workflow #336
PKG-S4: the package by its path only; its answer names it by `package_label`) uses structural
containment and `PreparedContainedTask::from_bundle`, the same task/control,
version, phase, reference and select-policy preparation owner as production. It does not
execute recognition, a task, a provider or a device. Its response/error distinguishes package
load and declaration coverage from task preparation and execution. `package validate` continues
to report package-format coverage and explicitly says task preparation was not run.
This authoring command is not a resource CI gate; resource CI remains declaration/identity only.

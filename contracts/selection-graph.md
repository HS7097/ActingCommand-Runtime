# Selection graph

This document collects the selection graph of
[Workflow #308](https://github.com/HS7097/ActingCommand-Workflow/issues/308). Each section is
frozen by the #308 slice that adds it; this revision holds the sections **Checks**,
**Candidate layouts**, **Select step** and **Records**. Nodes, edges and gates are frozen by
later #308 slices. No game-specific values are part of this contract.

## Checks

A check is a named combination of existing recognition targets that is judged as one
unit. The check states which targets it combines, and so which backends; each member keeps
its own threshold. No package is forced onto a single backend.

Implementation status: recognition pack schema `0.7` admits and evaluates `composite`,
`color_digest` and (`package` 58) `color_share` targets and per-target color `max_distance`. The source parser admits the
`checks` family, digest entries and `max_distance` in task sources, `guard.check`, and a
digest named by `guard.color_probe` (`resource-declarations.md`, section Pack schema `0.7`
declarations).

### Declaration

A task source declares checks in the top-level `checks` family of `task.json`. The family
is accepted for task schema `0.6` through `0.9`; the task schema version does not change.

```json
"checks": [
  {"id": "check/claim_ready", "all_of": ["digest/claim_button", "ocr/claim_text"]},
  {"id": "check/home_any", "any_of": ["page/home", "digest/home_bar"]}
]
```

Each check derives one recognition target of type `composite`:

```json
{"type": "composite", "id": "check/claim_ready", "mode": "all_of", "members": ["digest/claim_button", "ocr/claim_text"]}
```

- Exactly one of `all_of` and `any_of` is declared; it becomes `mode`.
- A check has 2 to 8 members, and no member appears twice.
- Every member is an existing `template`, `color`, `color_digest`, `color_share`, `ocr` or `nn` target.
  A composite never nests another composite and never has a `click_only` member.
- Check IDs share one namespace with all target IDs. The same ID with an identical
  definition is kept once; the same ID with a different definition is rejected, as for OCR
  targets. The older declaration families keep their first-declaration rule.
- Thresholds stay on the member targets. A composite is never clicked and never locates
  anything.

### Pack schema `0.7`

Only `pack.json` is written at schema `0.7`, and only when it uses a construct of that
version: a `composite` target, a `color_digest` target (see `color-digest.md`), a `color_share`
target ([resource-declarations.md](resource-declarations.md), "a share of an area's pixels"), a
per-target color `max_distance` or (Workflow #411 B3) color `alternatives` (on a `color`
target or a template's `color_check`), or a candidate layout (section Candidate layouts). Every
other derived document, including the page set, stays at `0.6`. Packs of schema `0.1` and
`0.3` through `0.6` load and judge exactly as before, but for a `color` target whose region is not
wholly inside `coordinate_space`, refused since `package` 58
([resource-declarations.md](resource-declarations.md), "A color's region"). A reader that accepts only `0.1`
through `0.6` rejects a `0.7` pack explicitly, and a `0.7` construct in an older pack is
rejected with the pointer of the offending field.

A per-target `max_distance` is a finite number `>= 0`. When it is absent, the package's
`defaults.color_max_distance` applies, as before. The color evaluation records the
threshold that was applied.

### Evaluation

- Every member is evaluated, in declaration order, through the same scene evaluation as
  the rest of the frame. A template member reuses that frame's template result; the
  composite result itself is not cached, because OCR output is never cached
  (`ocr-fields.md`).
- `all_of` passes when every member passed; `any_of` passes when at least one member
  passed. Evaluation does not stop at the first decisive member.
- An evaluation error of any member is the composite's error, in both modes. It is
  reported on the existing error path with the composite and member IDs, and it is never
  counted as a member that did not pass. Evaluation stops at that member, as a page does.
- The composite's evaluation lists every member as `{target_id, passed, evaluation}` with
  the member's own evaluation, and its message names the members that did not pass. The
  members' PP-OCR reports travel with the composite on success and on error. A member keeps
  its own privacy treatment wherever the composite is serialized, and a composite with a
  personal member is itself personal in page projections and observation facts
  (`page-projection.md`).
- Serialized evaluations gain a `composite` object, a `color_digest` object for digest
  targets and a `color_share` object for share targets, only for those kinds. Every other evaluation serializes exactly as before.

### Where a check may be used

| Place | Composite | Color digest, color share |
|---|---|---|
| Page rules `required`, `any_of`, `optional`, `forbidden` | Yes | Yes |
| Operation guard | Yes, with `guard.check` | Yes, with `guard.color_probe` |
| A linear loop's `continue` | Yes | Yes |
| A scan's `start.check`, `end.check` and `advance.page_order.checks` | Yes | Yes |
| `target`, `target_center` and `offset` clicks | No | No |
| Page gating post-admission OCR | Yes (Workflow #396 REC-6: any backend) | Yes |
| OCR field `target_id`, OCR relative anchor, navigation `target_center` | No | No |
| Lab observe, is-visible, probe `ObserveTargets` | Yes, without geometry | Yes, without geometry |
| Lab `wait --stable` | Rejected explicitly | Yes, by its region |

Workflow #396 REC-6: a page may reference a post-admission OCR field or reading target,
directly or as a member of a composite the page references; the gate's observation of the
frame is the field's or reading's. A composite may hold a value test
(`resource-declarations.md`, section Task schema `0.9` value tests), and then is never in
`forbidden`.

A `target` or `offset` click takes its box from a template guard (`guard.verify_template`)
or, from task schema `0.9`, from a located-text guard (`guard.verify_text`, `ocr-fields.md`,
section Located text); a `target_center` click takes a template guard only (Workflow #396
REC-1).

### Relation to pages

A page is `all_of(required)`, each `any_of` group, and `none_of(forbidden)`; these fields
do not change. A page rule references a check by its ID like any other target. The task
record keeps its shape: `task.recognition_completed` records a composite as one recognized
target without a region, and a color digest target with its declared region.

### Selection-graph mapping

- A node's recognition slot names a check ID; checks replace custom recognition.
- A direct hit is a node without a check.
- Inversion belongs to the gate.
- Numeric gates on read values, such as a value at or above a threshold, are value tests
  (Workflow #396 REC-6, `resource-declarations.md`, section Task schema `0.9` value tests).

## Candidate layouts

A candidate layout declares, for one page, where the candidates of a select step lie and which
feature values each candidate carries. On one frame it yields a candidate projection
([candidate-projection.md](candidate-projection.md)), which a selection policy evaluates.

Implementation status: recognition pack schema `0.7` admits `fixed_slots` and
`repeated_anchor` layouts and the recognition pack projects them. The source parser admits the
`candidate_layouts` family of `task.json` and derives it into `pack.json` (section Source
declaration).

### Source declaration

A task source declares its layouts in the top-level `candidate_layouts` family of `task.json`,
in the shape of the pack below, with `page_id` naming one of the task's pages as everywhere
else in `task.json` and `targets` naming derived target IDs, as check members do. The family
is accepted for task schema `0.6` through `0.9`; the task schema version does not change. An
older task schema refuses it with `UnconsumedField` at `/candidate_layouts`.

The declaration gate (`resource validate` and every parse) checks each layout's structure
against `task.json`'s own `coordinate_space`. The parser then checks the references while it
derives the pack. Each refusal names the task's `task.json` and the pointer of the offending
field:

| Rule | Pointer | Checked by |
| --- | --- | --- |
| The fields of the layout's kind, of the right JSON types: `id`, `page_id`, `kind` and `features`, with `slots` for `fixed_slots`, or `anchor`, `max_instances`, `order`, `instance_rect`, `click` and the optional `suppress_iou_milli`, `readable_band` and (since 0.12.206, `package` revision 60) `instance_suppress_iou_milli` for `repeated_anchor`. Either kind may add `shared_ocr` (a `repeated_anchor` layout since 0.12.74, Workflow #463 SEL-2L) and (Workflow #503 LIST-D, since 0.12.99) `provider_evaluations`. Unknown fields and fields of the other kind are refused. | the field | gate |
| Workflow #503 LIST-D (since 0.12.99, `package` revision 31): `provider_evaluations`, a layout's own limit of OCR and NN evaluations for one projection, is an unsigned integer of 17 to 64, as `max_instances` is bounded: 16 and less, and above 64, `InvalidValue`; another type, `null` included, `InvalidType`. A Runtime before 0.12.99 refuses the member with `UnknownField` (section Rules). | `/candidate_layouts/i/provider_evaluations` | gate |
| Workflow #522 S4e (since 0.12.183, `package` revision 55): a layout of either kind may write `display_anchor`, one of the nine anchor words, which its slots' `rect`, its `readable_band` and its shared read's rectangle, and the `track.area` and the drags of every scan of it, move with on a display of another shape ([resource-declarations.md](resource-declarations.md), "A box's display anchor"; [display-adapter.md](display-adapter.md), section 8, "Scans"); another word `InvalidValue`, another type `InvalidType`. A scan's `track`, `advance`, `reposition` and a seek's `within_page` take none of their own (`UnconsumedField` at `…/display_anchor`). A Runtime before 0.12.183 refuses the member with `UnknownField`. | `/candidate_layouts/i/display_anchor`; `…/scan/track/display_anchor` and the drags' | gate |
| The ID matches `^[a-z0-9][a-z0-9_./-]{0,63}$`. | `/candidate_layouts/i/id` | gate |
| The kind is `fixed_slots` or `repeated_anchor`. | `/candidate_layouts/i/kind` | gate |
| 1 to 8 features `{name, value}`, with distinct names matching `^[a-z][a-z0-9_]{0,31}$` and a value of `passed`, `measure_milli`, `identity`, `ocr_integer` or (Workflow #404 FS-2, since 0.12.43) `anchor_milli`. A feature may add its own `target` (a string) and `offset` (`{x, y}` integers), both or neither; every `repeated_anchor` feature declares both, except an `anchor_milli` feature, which declares neither (`UnknownField` at the `target` or `offset` it names). Only a `repeated_anchor` layout declares `anchor_milli` (`InvalidValue` at `…/features/j/value` in a `fixed_slots` layout). | `…/features`, `…/features/j/name`, `…/features/j/value`, `…/features/j/target`, `…/features/j/offset` | gate |
| A `fixed_slots` layout has 1 to 64 slots `{rect, click, targets}`. | `/candidate_layouts/i/slots` | gate |
| `rect` and `click` are integer rectangles with a non-negative origin and a positive size, entirely inside the task's `coordinate_space`. | `…/slots/k/rect`, `…/slots/k/click` (a field's type or sign at `…/x` and so on) | gate |
| Each `targets` key is a declared feature that reads no target of its own, and each value a string. | `…/slots/k/targets/<name>` | gate |
| A `repeated_anchor` layout names its `anchor` (a string), `max_instances` 1 to 64, an `order` of `top_to_bottom` or `left_to_right`, and optionally `suppress_iou_milli` 0 to 999. | `/candidate_layouts/i/anchor`, `…/max_instances`, `…/order`, `…/suppress_iou_milli` | gate |
| Since 0.12.206 (`package` revision 60): a `repeated_anchor` layout optionally writes `instance_suppress_iou_milli`, an unsigned integer of 0 to 999 as `suppress_iou_milli` is: above 999 `InvalidValue`, another type, `null` included, `InvalidType`; in a `fixed_slots` layout `UnknownField`. A Runtime before 0.12.206 refuses the member with `UnknownField`. | `/candidate_layouts/i/instance_suppress_iou_milli` | gate |
| Its `instance_rect` and `click` are integer rectangles relative to the anchor match: a signed origin and a positive size. Its optional `readable_band` is an integer rectangle with a non-negative origin and a positive size, entirely inside the task's `coordinate_space`. | `/candidate_layouts/i/instance_rect`, `…/click`, `…/readable_band` (a field's type or value at `…/x` and so on) | gate |
| Workflow #396 REC-8: a `fixed_slots` layout may declare `shared_ocr` (section Shared OCR read) from task schema `0.9` on, and (Workflow #463 SEL-2L, since 0.12.74) so may a `repeated_anchor` layout, which a Runtime before 0.12.74 refuses with `UnknownField`; an older task schema refuses it with `UnconsumedField`. Its `region` is a `rect` or `full_frame` region in the form of an OCR target's; `languages` are strings; `timeout_ms` is an unsigned integer; `model_ref`, `model_sha256` and `blocks` are strings; the optional `line_merge` is a string or `{"gap_factor": n}` with an unsigned `n`. Workflow #428 CFL-2: the optional `preprocess` is a chain of [recognition-preprocess.md](recognition-preprocess.md), refused at its own pointer below `…/shared_ocr/preprocess`, and a `threshold` of `"otsu"` in it is `InvalidValue` at `…/preprocess/steps/<k>/value` (section Shared OCR read, Preprocessing). Workflow #463 SEL-GRID G2 (since 0.12.76): the optional `lines` is `{"max": m, "line_height": h}`, both unsigned integers (another member `UnknownField`, one left out `MissingField`, another type `InvalidType`, each at its own pointer below `…/shared_ocr/lines`), of a layout of either kind; a Runtime before 0.12.76 refuses it with `UnknownField` at `…/shared_ocr/lines` (section Shared OCR read, "The lines of a name box"). OCR-BAND (`package` revision 42): `lines` may also write `band_height`, an unsigned integer (`InvalidType` at `…/shared_ocr/lines/band_height` otherwise, `null` too); a Runtime before it refuses it with `UnknownField` there. | `/candidate_layouts/i/shared_ocr` and its fields | gate |
| Workflow #463 SEL-2L (since 0.12.74): a `repeated_anchor` layout's `shared_ocr` covers its `readable_band`, or the task's whole `coordinate_space` where it declares none: its region is `full_frame`, or a `rect` that holds the band (section Shared OCR read, "A `repeated_anchor` layout's shared read"). Otherwise `InvalidValue`. | `/candidate_layouts/i/shared_ocr/region` | gate |
| The page is a page the declaring task itself declares (its `entry_page`, `target_page`, `error_pages`, `scheduling_outcome` terminal pages, or an operation's `from`, `to` or `expect_after.page_id`). Every build of the task therefore holds it. | `/candidate_layouts/i/page_id` | parser |
| Each slot target is a `template`, `color`, `color_digest`, `color_share`, `composite`, `ocr` or `nn` target of the derived pack; a `measure_milli` feature never reads a composite. Every layout of the selected tasks needs its targets in the same build, as a check does. | `…/slots/k/targets/<name>` | parser |
| A feature's own `target` is a `template`, `color`, `color_digest` or `ocr` target of the derived pack: an `nn`, `composite` or `color_share` feature cannot be read at an offset. | `…/features/j/target` | parser |
| A `repeated_anchor` layout's `anchor` is a `template` target of the derived pack. | `/candidate_layouts/i/anchor` | parser |
| Workflow #404 FS-2: an `anchor_milli` feature derives as `{name, value}`; the parser refuses it in a `fixed_slots` layout and with a `target`, as the gate does (`InvalidValue`). | `…/features/j/value`, `…/features/j/target` | parser |
| The same layout ID with an identical derived definition, repeated by several tasks, is kept once; any other reuse of the ID is refused at the entry that reuses it. Layout IDs have their own namespace, separate from target IDs. | `/candidate_layouts/i/id` | parser |

The derived layout keeps the source's structure, with two normalizations: `page_id` becomes the
full page-set ID `<game>/<page>` that the page set declares and the load-site check compares
exactly (an ID that already holds `/` is kept as written), and the fields of a layout, a
feature, a slot and a rectangle are written in the order of the examples below (since 0.12.206 an
`instance_suppress_iou_milli`, as declared, right after `suppress_iou_milli`); a slot's
`targets` keep their declared order. A feature writes `name`, `value`, `target` and `offset`,
then `identity`, `consensus` and `integer` as declared. A layout writes its `shared_ocr` last,
with its region in the pack's form (a rectangle or `full_frame`) and its other members as
declared (since 0.12.76 its `lines`, when it declares them, last of them). Workflow #503 LIST-D: a layout that declares `provider_evaluations` writes it last of all, as declared. Workflow #522 S4e: a layout that declares `display_anchor` writes it after that, as declared. Layouts are written in the order the tasks declare them,
after `targets`. The pack's own rules (layouts per page and per pack, OCR and NN evaluations per
projection) are checked by the recognition pack when the derived pack is validated or loaded
(section Rules).

`pack.json` is written at schema `0.7` when it holds a layout; the page set, navigation,
operation index and primitives stay at `0.6`. A source without layouts derives every document
byte for byte as before.

### Pack schema `0.7`

The derived `pack.json` carries the layouts in its top-level `candidate_layouts`:

```json
"candidate_layouts": [
  {"id": "layout/main_slots", "page_id": "list_page", "kind": "fixed_slots",
   "features": [
     {"name": "open", "value": "passed"},
     {"name": "marked", "value": "passed"},
     {"name": "mark_score", "value": "measure_milli"}],
   "slots": [
     {"rect":  {"x": 214, "y": 204, "width": 176, "height": 90},
      "click": {"x": 224, "y": 214, "width": 156, "height": 60},
      "targets": {"open": "state/slot_0_open", "marked": "ui/slot_0_mark", "mark_score": "ui/slot_0_mark"}}]}]
```

A `repeated_anchor` layout declares one anchor template instead of slots. Every accepted match
of the anchor is one instance; `instance_rect`, `click` and each feature's `offset` are
relative to the match's top-left corner:

```json
{"id": "layout/rows", "page_id": "list_page", "kind": "repeated_anchor",
 "anchor": "ui/row_marker", "max_instances": 12, "order": "top_to_bottom", "suppress_iou_milli": 0,
 "instance_rect": {"x": -20, "y": -10, "width": 600, "height": 70},
 "click": {"x": 400, "y": 5, "width": 120, "height": 40},
 "readable_band": {"x": 0, "y": 120, "width": 1280, "height": 480},
 "features": [{"name": "open", "value": "passed", "target": "state/row_open", "offset": {"x": 480, "y": 10}}]}
```

- Only recognition pack schema `0.7` accepts the key. A pack of any other schema that has it
  is rejected with `UnconsumedField` at `/candidate_layouts`. An absent key means no layouts,
  and a pack without layouts loads and judges exactly as before.
- Unknown fields, fields of the other layout kind and wrong JSON types are rejected with the
  pointer of the field, and so are a `kind` other than `fixed_slots` or `repeated_anchor`, an
  `order` other than `top_to_bottom` or `left_to_right`, and a feature `value` this runtime
  does not know.
- The anchor's `region` is the search region, and its threshold and a `template_relative`
  `color_check` apply at every position; with `alternatives`, any declared color within the
  check's distance qualifies a position (Workflow #411 B3, `resource-declarations.md`, section
  Task schema `0.9` several expected colors). `order` numbers the matches: `top_to_bottom` by
  (`y`, `x`), `left_to_right` by (`x`, `y`). Matches above `max_instances` fail the
  projection, and a search that runs out of its 5 s limit fails with
  `candidate_search_incomplete` ([candidate-projection.md](candidate-projection.md), section
  Generation).
- Workflow #404 FS-1 (since 0.12.43): every position of the anchor's region, `full_frame`
  included, is scored on the exact score map, never through the downsampled pyramid. The
  anchor may declare a `mask` and `scales` as any template target does
  ([resource-declarations.md](resource-declarations.md), sections Task schema `0.9` template
  masks and multi-scale templates): only the pixels the mask selects are scored, each factor is
  searched on its own map, and the matches of every factor are merged before they are ordered
  and suppressed, so one object found at several factors is one instance. An instance's
  `instance_rect`, `click` and each feature's `offset` scale with the factor its match hit,
  `(|v| × f + 500) div 1000` with the sign of `v`, a width or height at least 1; the target a
  feature reads keeps its own size. A select over a scan refuses an anchor that declares
  `scales` (section Select over a scan).
- Since 0.12.206 (`package` revision 60): `suppress_iou_milli` compares the anchor matches' own
  boxes, the template's size. Two matches of a narrow anchor a few pixels apart do not overlap, so
  one object can be two instances whose `instance_rect`s lie almost on each other.
  `"instance_suppress_iou_milli": n`, 0 to 999, compares the instance rectangles too: taken by
  score, the highest first, a match whose instance rectangle overlaps one already taken by more than
  `n` thousandths of their union is no instance
  ([candidate-projection.md](candidate-projection.md), section Generation). Absent, there is no such
  step, which is not the same as `0`: `0` leaves out every instance that overlaps another one at
  all. An author writes a value above the overlap of two neighbouring objects' instance rectangles
  (`0` only where they never touch) and below that of one object found twice. Too low a value leaves
  a real object out, which a layout without a scan never fails for: `observe` of a saved frame says
  how many matches were left out. Of two matches on one object the one of the higher score stays,
  which need not be the one placed right: the value cannot choose between them, the anchor must score
  the right place higher. Nor does it stand in for the anchor's threshold: a false match far from
  every object stays an instance.
- Workflow #404 FS-2 (since 0.12.43): a feature `{"name", "value": "anchor_milli"}` reads no
  target: it carries the instance's own anchor match score (section Feature values).
- `readable_band` is an absolute rectangle; absent, it is the whole frame. An instance is
  actionable, and its features are evaluated, only when its `instance_rect` and its `click`
  both lie inside the band. Any other instance keeps its anchor position and rectangles in the
  projection.
- A slot's `targets` maps a feature name to the ID of one of the pack's own targets, the
  derived target ID, as a check member does. A slot may leave a declared feature out; that
  feature is then absent from the slot's candidate, and the selection policy's `on_unknown`
  decides.
- Each slot reads existing targets. A feature of either kind may instead declare its own
  `target` and `offset`: it reads that target with its region moved to the instance origin
  (the slot rectangle's origin, or the anchor match's top-left corner) plus the offset, keeping
  the target's own size. A template read this way goes through the recognition pack's template
  region evaluation, the evaluation of one template over the regions of several instances.
- A layout declares no privacy. A candidate's privacy derives from the targets its features
  read ([candidate-projection.md](candidate-projection.md)).
- Workflow #503 LIST-D (since 0.12.99, `package` revision 31): a layout of either kind may declare
  `"provider_evaluations": n`, 17 to 64, the most OCR and NN evaluations one projection of it may
  perform ([candidate-projection.md](candidate-projection.md), section Budgets). Absent, the limit
  is 16. A list of cards whose two fields must each be read on the card is the case: sixteen cards
  are 32 evaluations, and a layout that declares 32 is projected and bounded as 32 evaluations,
  while every other layout keeps 16 (section Rules).

### Shared OCR read

Workflow #396 REC-8. A `fixed_slots` layout may declare one OCR detection read that its slots
share (and, since 0.12.74, a `repeated_anchor` layout one that its instances share: "A
`repeated_anchor` layout's shared read" below):

```json
{"id": "layout/roster", "page_id": "list_page", "kind": "fixed_slots",
 "features": [{"name": "member", "value": "identity", "identity": {}}],
 "slots": [],
 "shared_ocr": {"region": {"x": 40, "y": 120, "width": 1200, "height": 480},
                "languages": ["en"], "timeout_ms": 5000,
                "model_ref": "<model>", "model_sha256": "<64 hex>",
                "blocks": "detect", "line_merge": {"gap_factor": 0}}}
```

- The read runs the detector in its region, a rectangle or `full_frame`, and reads every box on
  its own, with the declared line merge (`blocks` and `line_merge` as for located text,
  [ocr-fields.md](ocr-fields.md), section Located text).
- An OCR target without `locate` that a slot or a feature reads takes its text from the read
  when its `model_ref`, `model_sha256` and `languages` equal the read's and its region lies
  entirely inside the read's region. The region is the one the sample reads: moved to the slot
  origin plus the feature's offset, shifted by the sample's jitter, or placed at its anchor's
  match. The target's text is that of the blocks whose center `(x + floor(w/2), y + floor(h/2))`
  lies in its region, in the sorted order `(y, x, height, width, text)`, joined with `\n`; its
  confidence is the lowest of theirs, and absent without blocks or when one block has none.
  Without blocks the text is empty, and the feature's existing rules make it Unknown. The
  target's verdict and evidence are those of an OCR target that read this text. Every other OCR
  target reads on its own.
- **The order of a target's blocks**, in plain words (Workflow #463 SEL-2L states it; the order is
  unchanged and the same for both kinds of layout): blocks are ordered by their top, then their
  left. Two blocks of one line whose tops differ by a pixel therefore come in the order of their
  tops, the higher first, also where it stands to the right of the other; nothing groups blocks
  into lines before they are ordered. An author who sees one line come back as two blocks raises
  `line_merge`'s `gap_factor`, so that the provider joins the two before the order is applied.
- One projection calls the provider once for each frame whose read serves a target; the read's
  PP-OCR reports go with the first target it serves.
- When the read had more blocks to recognize than the model folder's `max_boxes` (since 0.12.76
  only the blocks of the name boxes it serves: "What the read recognizes" below), the projection
  fails with `candidate_feature_failed`, whose cause is the evaluation error
  `text_read_blocks_truncated` (stage `text_read_shared`, `count` boxes detected, `limit_count`
  the folder's `max_boxes`, and `requested` the served blocks when the read named name boxes): a
  slot may lack its blocks.
- The read counts as one provider evaluation for each frame it serves, and a target it serves
  counts none ([candidate-projection.md](candidate-projection.md), section Budgets). Admission
  knows a target's region before the frame unless it is `template_relative`; such a target
  keeps its own evaluation in the count, and the frame may still serve it.

#### Preprocessing (Workflow #428 CFL-2, since 0.12.29)

The read may declare `preprocess`, the chain of
[recognition-preprocess.md](recognition-preprocess.md), with the white-text example:

```json
"shared_ocr": {"region": {"x": 40, "y": 120, "width": 1200, "height": 480},
               "languages": ["en"], "timeout_ms": 5000,
               "model_ref": "<model>", "model_sha256": "<64 hex>",
               "blocks": "detect", "line_merge": {"gap_factor": 0},
               "preprocess": {"steps": [
                 {"kind": "keep_colors", "colors": [[255, 255, 255]], "tolerance": 40},
                 {"kind": "invert"}
               ]}}
```

- **Pixel by pixel only.** A shared read's chain takes no `threshold` of `"otsu"`: Otsu's
  threshold reads the whole region, so a target's part of the shared result would differ from
  what the target gives on its own. Admission refuses it with `resource_declaration_invalid`,
  `InvalidValue`, at `/candidate_layouts/<i>/shared_ocr/preprocess/steps/<k>/value` (the
  source's own pointer in `task.json`). Every other step works pixel by pixel.
- **Which targets it serves.** Besides the rules above, a target takes its text from the read
  only when its own `preprocess` equals the read's, step by step and with the colors of
  `keep_colors` in their declared order; neither declaring one is equal too. A target with
  another chain, an `otsu` one among them, reads on its own. The admission rule "at least one
  target takes its text from the read" counts with chains.
- **The read.** The chain runs once over the read's region before the provider call, the
  provider reads the processed region ([recognition-preprocess.md](recognition-preprocess.md),
  "Hand-over") and the processed region is kept for the projection. After the chain the sample
  deadline is checked again, as before the read.
- **Evidence.** Every evaluation the read serves carries `shared_read`: the read's `rect`, the
  detector's `detected` and `limit` when the provider gives them (since 0.12.76 also `served`, the
  blocks of the name boxes the read served), and with a chain the read's own `kept_milli` and
  `threshold_value`. With a chain its `preprocess` evidence has `scope`
  `shared`, `rect` the target's own region and `source_rect` the read's; its `kept_milli` is
  counted over the target's own region of the kept processed region, without running the chain
  again, and equals what the target would report on its own. Both are read-only and Lab
  output; the ledger is unchanged.
- **Truncation** still fails the projection with `text_read_blocks_truncated`, with a chain as
  without one.
- **The authoring warning.** `package bundle` and `actinglab standard-pack check` report one
  `package_bundle_preprocess_divergent` warning (`package_id`, `target_id`, `json_pointer` of
  the read in the recognition pack) for each target that lies in the read with its model and
  languages but declares another chain, so that it reads on its own. Nothing is refused.

#### A `repeated_anchor` layout's shared read (Workflow #463 SEL-2L, since 0.12.74)

A `repeated_anchor` layout may declare `shared_ocr` too, so that a name of one or two lines in a
card's title box is read by the detector rather than as one block:

```json
{"id": "layout/cards", "page_id": "list_page", "kind": "repeated_anchor",
 "anchor": "ui/card_icon", "max_instances": 16, "order": "top_to_bottom",
 "instance_rect": {"x": 0, "y": 0, "width": 140, "height": 236},
 "click": {"x": 10, "y": 208, "width": 120, "height": 26},
 "readable_band": {"x": 620, "y": 122, "width": 606, "height": 496},
 "features": [{"name": "member", "value": "identity", "target": "card/name",
               "offset": {"x": 4, "y": 4}, "identity": {}}],
 "shared_ocr": {"region": {"x": 620, "y": 122, "width": 606, "height": 496},
                "languages": ["en"], "timeout_ms": 5000,
                "model_ref": "<model>", "model_sha256": "<64 hex>",
                "blocks": "detect", "line_merge": {"gap_factor": 0}}}
```

- **Its region covers the readable band**, or the whole frame where the layout declares none: a
  rectangle that holds the band, or `full_frame`. Any other region is refused at
  `/candidate_layouts/<i>/shared_ocr/region`: by the source gate with
  `resource_declaration_invalid`, `InvalidValue`, and by the recognition pack's rules (section
  Rules). Its other members follow the rules above.
- **The read.** On the frame of a projection the detector runs once over the region, one provider
  call whatever the instances; a select over a scan projects its viewports as before, each
  projection with its one read (the scan's settle and window rules are unchanged). Each OCR target
  the read gives
  text to (by the rules above: no `locate`, the read's model, languages and chain) that an
  actionable instance's feature reads takes its text from the read, its region placed at the
  instance as the feature places it: the blocks whose center lies in that region, in the order
  above, joined with `\n`, with the lowest of their confidences. A block belongs to the instance
  whose region holds its center; a block that lies across the regions of two instances belongs to
  the one that holds its center, and a block in no instance's region is dropped. An instance whose
  region holds no block reads empty text, which its feature's rules make Unknown. An instance
  outside the band is not actionable and is not read, as before.
- **Every actionable instance is served by the read**: none falls back to a read of its own. The
  band holds every actionable instance, and the read covers the band; a region placed at a scaled
  match may reach past the band, where the read holds no block.
- **The count** ([candidate-projection.md](candidate-projection.md), section Budgets): the read is
  one evaluation for each frame it serves, whatever the instances; the targets it serves count
  none; a target it does not serve counts once for each actionable instance, as before. The bound
  of provider time admission takes is the read's timeout once for each frame it serves, and the
  instances' own reads for as many instances as the evaluations the read leaves allow, at most
  `max_instances`. Workflow #503 LIST-D: of the layout's own limit where it declares
  `provider_evaluations` (section Rules): the read takes its evaluation once a frame, and the
  instances get what is left.
- **Truncation**: as above, `text_read_blocks_truncated` fails the projection.
- **Unchanged**: a `repeated_anchor` layout without the member (its projection, its count and its
  answers), a `fixed_slots` layout's read, and a located target's own rule
  ([ocr-fields.md](ocr-fields.md), section Located text). A pack that declares the member needs
  `package` revision 20 ([component-interfaces.md](component-interfaces.md)): a Runtime before
  0.12.74 refuses it at its declaration gate (`UnknownField` at
  `/candidate_layouts/<i>/shared_ocr`).

#### What the read recognizes (Workflow #463 SEL-GRID G1, since 0.12.76)

A card list of several columns holds far more text than names: prices, limits, print on the
covers, buy keys. The read detects once over its region, as before, and then recognizes and counts
only the blocks of the regions it serves, so that the model folder's `max_boxes` bounds the names a
frame shows, not every text on its cards. Nothing is declared for it, in a package or a recording.

- **The name boxes.** Before the first shared read of a frame the kernel places the regions the
  read serves on that frame: for every target the read gives text to, on every actionable
  instance (a `repeated_anchor` layout's placed cards, a `fixed_slots` layout's slots whose target
  lies inside the read) and for every sample of that frame, its region exactly as the read then
  gives the target its blocks by: moved to the slot or the instance (on a `repeated_anchor` layout
  to the feature's `offset` from the match, which scales with the factor the match hit, while the
  region keeps its own declared size: Workflow #404 FS-1 above), shifted by the sample's jitter.
  These are the read's name boxes. An instance that is not actionable, a card the readable band
  cuts among them, has none; nothing new decides where a box lies.
- **The request.** The read sends the provider its name boxes with the request, in the coordinates
  of the picture the provider is given: the frame's (the package's base when the frame was reduced
  to it) without a chain, moved onto the processed region's origin with one
  ([recognition-preprocess.md](recognition-preprocess.md), "Hand-over"). Every other read (a
  located text, an OCR target read on its own, a page's, a guard's or a field's text) sends none,
  and the provider answers it as before, its cap included.
- **What the provider recognizes.** The detector runs over the read's region and merges its boxes
  into lines as before; then, before the model folder's `max_boxes`, the provider keeps only the
  boxes whose center `(x + floor(w/2), y + floor(h/2))` lies in a name box, its left and top edges
  inside and its right and bottom edges outside: the rule by which the read gives a block to a
  target, written once for both (in the contract crate,
  `CandidateRect::holds_centre_of`). It recognizes the first `max_boxes` of the boxes it kept, each
  on its own, and answers `detected`, every box found, and `served`, the boxes kept.
- **Every name reads as before**, byte for byte: the detection, its padding and the merge come
  before the name boxes and do not depend on them; a box is recognized on its own whatever else is
  recognized; and a target takes exactly the blocks whose center its region holds, each of which
  lies in a name box. What the read no longer recognizes, no target took.
- **Truncation**: the read fails only when its served blocks are more than `max_boxes`:
  `text_read_blocks_truncated`, its one cause, more blocks to recognize than the folder's cap,
  with `count` the boxes detected and `requested` the served ones, the count that was over. A frame
  that failed before because its boxes, not its names, passed the cap now reads.
- **Evidence.** `shared_read` gains `served`; `block_source_order` is the order the provider
  returned, now among the served blocks. Names, decisions and codes are unchanged; the ledger's
  records keep their shape.
- **When the read is sent no box.** When a target the read serves has a `template_relative` region
  (known only on the frame, by its anchor), or a target cannot be placed or resolved (an error its
  own evaluation fails the projection with, as before), the frame's read is sent no box and
  recognizes every detected block, as before. A target the read serves whose region is not among
  the boxes the read was sent fails its evaluation rather than read without its blocks.
- **Unchanged**: every member of a package and the `package` range [3, 20]; what a recording
  generates and how the Lab's self-checks call the kernel; a located target's own rule
  ([ocr-fields.md](ocr-fields.md), section Located text) and every read that is not a layout's
  shared read; the model folder's parameters.

#### The lines of a name box (Workflow #463 SEL-GRID G2, since 0.12.76)

On a list whose card names hold one line or two, the two lines of a name stand 3 to 4 px apart,
and at some scroll positions the detector answers them as one block, about twice the height of a
line. The recognizer reads a block as one line, so such a name read poorly and was unread. A
shared read may declare the lines its name boxes hold, of a layout of either kind:

```json
"shared_ocr": {"region": {"x": 620, "y": 122, "width": 606, "height": 496},
               "languages": ["en"], "timeout_ms": 5000,
               "model_ref": "<model>", "model_sha256": "<64 hex>",
               "blocks": "detect", "line_merge": {"gap_factor": 0},
               "lines": {"max": 2, "line_height": 21}}
```

- **The member.** `max`, the most lines a name box holds, 1 to 3; `line_height`, the height of one
  line in pixels of the package's base, at least 8 (section Rules). Absent, the read is exactly
  what it was, byte for byte.
- **What the read sends.** The read sends the lines with its name boxes ("What the read
  recognizes" above), in the pixels of the picture the provider is given: every frame is brought
  to the package's base before recognition and a chain's processed region moves the picture and
  never scales it, so the declared height is the height in that picture, as the name boxes are its
  rectangles. A read sent no name box is sent no lines and reads as before; admission refuses lines
  on a read that gives text to a `template_relative` target, whose box is never placed before the
  frame.
- **What the provider does with them**, between the cap's count and the recognizer, for each
  served block (the vision boundary's `ocr_name_line_plan`, which the text provider calls on the
  picture it is given, the pixels the recognizer is given):
  - a block lower than half a line (`height × 1000 < line_height × 500`) is **not read**: it is in
    no text, and the provider answers it apart, below the floor;
  - a block at least 1.25 lines high (`height × 1000 ≥ line_height × 1250`), with `max` of 2 or
    more, is **cut** into `max(round(height / line_height), 2)` strips of its full width, each
    recognized on its own, unless `round(height / line_height)` exceeds `max`: a block of more
    lines than the name box declares is **not cut** and is read whole, exactly as without the
    member, so that no strip holds a line and a half and the member reads no name worse than
    without it; the Lab's refusal of such a name lists the block's height
    ([lab-recording.md](lab-recording.md), "The refusal lists the blocks"), from which the author
    sees that `max` must be raised;
  - every other block is recognized whole, as without lines; a name of one line in a box that
    allows two is about one line high, under the factor, and reads as without the member. Where
    `lines` writes `band_height`, a block of one line taller than the band is the exception: it
    is read by its band ("A band of one line", below).
- **Where the cut goes.** Not blindly at the equal positions `round(k × height / n)`: within a
  quarter of `line_height` around each, the row with the least ink, the equal position when no
  row has less, and of rows with equally least ink the closest, the upper one at the same
  distance; the row of a cut is the first row of the lower strip. **Ink** is counted on the pixels
  the recognizer is given, the picture inside the block: for each row, the sum of the absolute
  differences of luma (`(299 R + 587 G + 114 B) / 1000`, a gray pixel's own value) between
  horizontally neighbouring pixels. It does not depend on the colour of the text: a row of
  background holds none, whatever its colour or a gradient from top to bottom, and a row through
  letters holds their edges, dark letters on light and light ones on dark alike. A cut that would
  make a strip lower than 8 px is not made: the block is read whole.
- **The factors** are constants of the code, measured on 11-19 on the list that started the work: a
  name of two lines detected as one block is 42 to 43 px high where one of its lines is 21 to 23
  px, the lines 3 to 4 px apart. 1.25 lines lies above any one line and below the block of two;
  half a line lies below any line of a name, so what is lower is print or a speck.
- **The join.** A cut block's text is its strips' texts, top to bottom, joined by the one join of a
  name box: the texts in their order joined with `\n`, the join by which the blocks of a name box
  make a target's text (above); a strip that reads nothing is left out, as a block that reads
  nothing is. Its confidence is the lowest of its strips' by the same rule. So a name read through
  a cut is the name read when its lines were detected apart: the same text, the same confidence,
  the same identity. The kernel checks it: a cut block whose text or confidence is not its strips',
  a strip outside its block or above the one before it, or more strips than `max`, is the provider's
  invalid response (`vision_provider_invalid_response`).
- **The cap counts strips.** Each strip is one recognition, so a cut block counts as its strips
  against the model folder's `max_boxes`, a block below the floor as none; `served` and the
  outcome's `requested` are then the recognitions of the served blocks. Served blocks under the cap
  whose strips exceed it end the read `text_read_blocks_truncated`, its one cause.
- **Evidence.** A cut block's `blocks[]` entry carries `strips`, each strip's `text`, `rect` and
  `confidence`, beside the block's own; a target's evaluation carries `below_floor`, the
  rectangles of the blocks below the floor whose center its region holds (their count is its
  length). Both are absent without the member. The ledger's records and the task diagnostic keep
  their shape.
- **A provider that cannot cut** refuses the read (`Unavailable`), so that no read with lines
  silently reads two lines as one.
- **A band of one line** (OCR-BAND, `package` revision 42). `lines` may also write `band_height`,
  in the same pixels, 8 to `line_height` (section Rules). The detector boxes each line of small
  print with margins, and where two lines stand a pixel or two apart the box of one takes in most
  of the other's rows, which the recognizer then reads into the name. With the member, a served
  block that is not below the floor, is under the cut factor (one line) and is taller than
  `band_height` is recognized by its middle `band_height` rows alone, its full width, from row
  `floor((height − band_height) / 2)` of the block. Its `blocks[]` entry keeps the block's
  rectangle and carries one strip, the band, whose text and confidence are the block's (the join
  above); it counts as one recognition. Every other block is read as without the member: a block no
  taller than the band whole; a block that is cut is cut as above and its strips are not narrowed
  (an outer strip has its margin on one side only, and its middle would cut its letters); a block
  of more lines than `max`, or of 1.25 lines or more under `max` 1, whole and not narrowed (the
  middle of two lines reads a clean part of a name, which could be another name, so it stays
  unread rather than guessed). The detection, its margins and merge, the served boxes and their
  count, the floor, the factors and the identity's thresholds do not change. Absent, nothing of it
  is written or sent and every block is read as before. What an author must know:
  - `line_height` is the height the detector gives a block of one line, its margins included (the
    pieces of one line merged into one block get their margins again and are taller), not the
    height of the ink; `band_height` is no lower than the tallest ink of a line;
  - a block cut short at the edge of the read's region is banded about its shortened middle; a
    region that leaves a margin around the names avoids it;
  - the plan sees a block's height alone, not the lines it holds. A block at the cut factor or
    above that is not cut (`max` 1, or more lines than `max`) is read whole, as above. A box under
    the cut factor that in fact holds two lines (a long name set in two lines of a smaller print,
    say) is taken as one line and read by its band, which may hold one of its lines only and read
    a clean but partial name; a layout whose names may be set so declares no `band_height`;
  - the band is lower than its block and as wide, so the picture the recognizer is given is flatter
    and wider: scaled to the folder's `recognizer.input_height`, a band whose width at that height
    exceeds `recognizer.max_width` is squeezed across ([vision-model-folders.md](vision-model-folders.md),
    Parameters), which an author weighs in setting `band_height` and the width of the name boxes.
- **Package.** A pack that declares the member needs `package` revision 21
  ([component-interfaces.md](component-interfaces.md)): a Runtime before 0.12.76 refuses it at its
  declaration gate (`UnknownField` at `/candidate_layouts/<i>/shared_ocr/lines`). A pack without it
  keeps its revision. A pack whose lines write `band_height` needs revision 42: every Runtime
  before it refuses the member at its declaration gate (`UnknownField` at
  `…/shared_ocr/lines/band_height`); lines without it keep 21.

### Rules

The recognition pack checks every rule that needs only the pack when its evaluator is built.
Each failure message starts with the pointer of the offending field.

| Rule | Pointer |
|---|---|
| The ID matches `^[a-z0-9][a-z0-9_./-]{0,63}$` and is unique in the pack. | `/candidate_layouts/i/id` |
| The page ID is non-empty, at most 256 bytes and free of control characters; a page has at most 4 layouts. | `/candidate_layouts/i/page_id` |
| A pack has at most 64 layouts. | `/candidate_layouts` |
| The kind is `fixed_slots` or `repeated_anchor`, and the layout declares only its own kind's fields; a `fixed_slots` layout declares no `readable_band`. | `/candidate_layouts/i/kind`, the field |
| 1 to 8 features, with distinct names matching `^[a-z][a-z0-9_]{0,31}$`. | `/candidate_layouts/i/features`, `…/features/j/name` |
| A `fixed_slots` layout has 1 to 64 slots; a `repeated_anchor` layout has none. | `/candidate_layouts/i/slots` |
| A `repeated_anchor` anchor is a raw `template` target with a static search region; a `color_check`, when it declares one, is `template_relative`. Since 0.12.43 (Workflow #404 FS-1) it may declare `mask` and `scales`. | `/candidate_layouts/i/anchor` |
| `max_instances` is 1 to 64, `order` is declared, `suppress_iou_milli` is 0 to 999, and so is `instance_suppress_iou_milli` (since 0.12.206, `package` revision 60; a value that is not an unsigned integer is refused on the wire, `InvalidType` at the member), `instance_rect` and `click` have a positive size, and `readable_band` has a non-negative origin and a positive size and lies inside `coordinate_space`. | `…/max_instances`, `…/order`, `…/suppress_iou_milli`, `…/instance_suppress_iou_milli`, `…/instance_rect`, `…/click`, `…/readable_band` |
| Every `repeated_anchor` feature reads a target at an offset, except an `anchor_milli` feature (Workflow #404 FS-2), which reads none, and (Workflow #503 LIST-B, since 0.12.93) a picture identity, which is scored in its `region` against the layout's pool. Its consensus samples one frame only, so its samples may differ in jitter and template metric but never in frame: a scan cannot capture further frames. | `…/features/j`, `…/features/j/consensus` |
| Workflow #503 LIST-B (since 0.12.93, `package` revision 29; [business-identity-consensus.md](business-identity-consensus.md), "A layout's pool"): a feature's `region` is a picture identity's (`icon_templates`) of a `repeated_anchor` layout, which then reads no `target` and no `offset`; it has a positive size and lies, for each of its samples, inside `instance_rect`; a picture identity of a `repeated_anchor` layout declares it. Its corner is placed as an `offset` is (scaled by the factor the anchor matched at), its size kept. | `…/features/j/region` |
| Workflow #503 LIST-B: a `repeated_anchor` layout's `identity_templates` maps each of its picture identity features, and nothing else, to its pool, one for every instance: 1 to 128 entries, at least one a key entry `{id, variant?, target_id}` of the feature's identity, the others `{"other": true, target_id}` (no `id`, no `variant`, `other` only `true`), no target twice; each target a raw `template` target without `mask`, `scales`, `unique` or `luma_floor`, whose `color_check`, when it declares one, is `template_relative`. Of each target the pool uses its image and its colour check, not its own region. A slot's pool stays 1 to 16 key entries and takes no `other` entry. One viewport then needs at most 128 × 64 template evaluations, bounded only by the step's deadline; no budget of the projection counts them, and the cost was not measured. | `…/identity_templates/<feature>`, `…/identity_templates/<feature>/<n>`, `…/<n>/target_id`, `…/<n>/other`; `…/slots/k/identity_templates/<feature>/<n>/other` |
| Workflow #503 LIST-B: no select step, with a scan or without, chooses over a `repeated_anchor` layout whose identity is read from pictures in this release; left open, not closed off. Kernel admission refuses it, `contained_task_select_invalid` with `select/layout_id … identity=pictures`. | the step's `select/layout_id` |
| Workflow #404 FS-2: only a `repeated_anchor` layout declares an `anchor_milli` feature, and it declares no `target` or `offset`; it takes no `identity`, `integer` or `consensus` either. | `…/features/j/value`, `…/features/j` |
| A feature's `target` and `offset` appear together. The target exists, is raw, and is a `template`, `color`, `color_digest` or `ocr` target with a rectangle region; a template's `color_check` is `template_relative`; an identity or `ocr_integer` feature reads OCR, and an icon identity reads its template pool instead. | `…/features/j`, `…/features/j/target`, `…/features/j/identity` |
| The region a feature reads at an offset, for each of its samples, lies inside the `instance_rect`, or inside each slot's `rect`; a slot's `targets` never map such a feature. | `…/features/j/offset`, `…/slots/k`, `…/slots/k/targets/<name>` |
| `rect` and `click` have a non-negative origin and a positive size and lie entirely inside `coordinate_space`. | `…/slots/k/rect`, `…/slots/k/click` |
| Each `targets` key is a declared feature; its target exists and is a `template`, `color`, `color_digest`, `color_share`, `composite`, `ocr` or `nn` target, never `click_only`; a `measure_milli` feature never reads a composite. | `…/slots/k/targets/<name>` |
| One projection needs at most 16 OCR and NN evaluations, unless the layout declares more (Workflow #503 LIST-D, the next row), up to 64: one per distinct OCR or NN target the slots read, and one per OCR or NN member of each distinct composite they read; a shared OCR read counts one for each frame it serves and the targets it serves none (section Shared OCR read). One instance of a `repeated_anchor` layout needs at most the layout's limit; the producer checks the product with the actionable instances on each frame against the same limit. Workflow #463 SEL-2L: a `repeated_anchor` layout's shared read is counted once for each frame it serves, apart from that product. The message names the layout's limit (`… OCR and NN evaluations exceed the <limit>-evaluation projection budget`). | `/candidate_layouts/i/slots`, `…/features` |
| Workflow #503 LIST-D (since 0.12.99, `package` revision 31): a layout of either kind may declare `provider_evaluations`, an unsigned integer of 17 to 64, the most OCR and NN evaluations one projection of it may perform; it only raises the limit of 16, which a layout without it keeps. Another value is refused as `max_instances` is (`/candidate_layouts/i/provider_evaluations must be 17..=64`); a value that is not an unsigned integer is refused on the wire, `InvalidType` at the member. The limit counts as the row above says, and the admission bound of a `repeated_anchor` layout counts as many instances as the layout's own limit lets one projection evaluate (section Select step, the provider need admission compares with the step's limit). | `/candidate_layouts/i/provider_evaluations` |
| Workflow #396 REC-8: a `fixed_slots` layout declares `shared_ocr`, and since 0.12.74 (Workflow #463 SEL-2L) a `repeated_anchor` layout too, whose region covers its `readable_band`, or `coordinate_space` where it declares none. Its region is a rectangle with a non-negative origin and a positive size inside `coordinate_space`, or `full_frame`; `blocks` is `detect` with a `line_merge` whose `gap_factor` is 0 to 16; `timeout_ms` is 1 to 60000; and at least one OCR target of its slots or features takes its text from it. | `/candidate_layouts/i/shared_ocr`, `…/shared_ocr/region`, `…/shared_ocr/blocks`, `…/shared_ocr/line_merge`, `…/shared_ocr/timeout_ms` |
| Workflow #463 SEL-GRID G2 (since 0.12.76): a shared read's `lines` has `max` 1 to 3 and `line_height` of at least 8, and no OCR target it gives text to has a `template_relative` region. OCR-BAND (`package` revision 42): its `band_height`, when written, is an unsigned integer of 8 to `line_height`. | `…/shared_ocr/lines/max`, `…/shared_ocr/lines/line_height`, `…/shared_ocr/lines/band_height`, `…/shared_ocr/lines` |
| Workflow #506 S5 (since 0.12.108, `package` revision 35; [business-identity-consensus.md](business-identity-consensus.md), "A check that stands for a number"; [ocr-fields.md](ocr-fields.md), the paragraph of Workflow #506 S5): an `ocr_integer` feature's `integer` may declare `dictionary` and `when_seen`. On the wire, the shape of either (exactly its members, of their types) and the dictionary's own rules (1 to 16 words, a text of 1 to 64 bytes, none twice, none with a blank at either end) are refused at their member; then, at the integer, the range first, then words beside `current_capacity` or `clock_hms`, a word its format already reads as a number or one outside `min..=max`, and `when_seen` other than 1 to 4 entries, beside those two formats or for a number outside the range. Each entry names a `passed` feature declared before the integer, no feature twice, and none that reads the integer's own target at the same place (the same `target` at the same `offset`, or one target a slot maps to both). The containment crate's declaration gate refuses the shape and the integer's rules at the layout instead, and an entry's check at its member. | `…/features/j/integer/dictionary/…`, `…/features/j/integer/when_seen/k/…` (shape); `…/features/j/integer` (the rules); `…/features/j/integer/when_seen/k/feature` (the check) |

`coordinate_space` is required for every pack schema, so layouts need no rule of their own for
it.

The pack has no pages. A loader that holds the page set checks that each layout's `page_id`
is a declared page, after it has validated the page set against the pack, and rejects the
package with a message that names `/candidate_layouts/i/page_id`: contained task admission
with `contained_task_recognition_invalid`, and online observation preparation with
`observation_resources_invalid`.

### Feature values

Identity and OCR integer values, explicit attribute fallback, and finite consensus are defined
in [business-identity-consensus.md](business-identity-consensus.md). They extend this same
source/pack family and projection owner within its existing budgets.

| Target kind | `passed` | `measure_milli` | `confidence` |
|---|---|---|---|
| `template` | verdict | `floor(score × 1000)` | `floor(score × 1000)` |
| `color` | verdict | `floor(distance × 1000)` | `null` |
| `color_digest` | verdict | `mean_milli` | `null` |
| `color_share` | verdict | `share_milli` (the more the nearer, unlike the two above) | `null` |
| `composite` | verdict | not allowed | `null` |
| `ocr` | verdict | `ocr_confidence_milli(confidence)` | `ocr_confidence_milli(confidence)` |
| `nn` | verdict | `floor(selected_score × 1000)` | `floor(selected_score × 1000)` |

A `passed` feature is a boolean and a `measure_milli` feature an integer. An OCR confidence goes
through `ocr_confidence_milli`, `floor(clamp(confidence, 0, 1) * 1000)`, the one conversion that
resource readings use as well ([resource-readings.md](resource-readings.md)); every other score
is widened from `f32` to `f64` before it is multiplied. An OCR result without a confidence or an
NN result without a selected score has no measure and no confidence: its `measure_milli` feature
is absent and its `confidence` is `null`; no value is defaulted. A `passed` feature of a template
that did not pass carries `1000 - clamp(floor(score × 1000), 0, 1000)` as its `confidence`, how
sure its "no" is; every other feature of the table keeps the column's value.

Workflow #404 FS-2 (since 0.12.43): an `anchor_milli` feature of a `repeated_anchor` layout
reads no target. It is an integer, `floor(score × 1000)` of the instance's own anchor match
(the normalized score of the position and factor the enumeration took, widened to `f64`), and
its `confidence` is the same value. Like every feature it is carried only by an actionable
instance. A policy reads it as `integer`, in the domain 0..=1000.

## Select step

A select step is an operation whose effect is one tap on a candidate that a selection policy
chooses, at run time, among the candidates a layout of the step's page projects.

Implementation status: the source parser admits the `select` effect and its policy document,
contained task admission and the interpreter execute it, and the host appends its
`task.selection_evaluated` record. Lab's own package reader (`lab validate`, and the Lab
validation of a task schema `0.6`/`0.7` package that `package dry-run` runs) refuses a select
step with `lab_run_select_unsupported`. Workflow #308 SEL-L4b (frozen selector model S0 v2.1
§1.2–§1.4, §1.7, §2, §3) lets a select step declare `scan`, a select over a list read across
viewports (section Select over a scan), and `on_empty`, a normal end of the run when nobody
listed is present (section Ending empty), and lets the `expect_after` of any operation declare
`expect_identity` (section Expected identity).

### Declaration

```json
{"id": "choose_slot", "from": "list_page", "to": "detail_page",
 "select": {"layout_id": "layout/main_slots",
            "policy": {"path": "policies/main_slots.json"}},
 "guard": {"page_id": "list_page", "target_id": "ui/close",
           "expected_rect": {"x": 1124, "y": 86, "width": 30, "height": 31},
           "verify_template": "assets/close.png"},
 "expect_after": {"page_id": "detail_page", "timeout_ms": 10000, "interval_ms": 500},
 "retryable": false, "max_attempts": 1, "retry_interval_ms": 1, "post_delay_ms": 200}
```

- `select` is the third effect of an operation: exactly one of `click`, `application` and
  `select` is declared. It is accepted for task schema `0.6` through `0.9`; an older schema
  refuses it with `UnconsumedField` at `/operations/<i>/select`.
- `layout_id` names a candidate layout that the same task declares on the step's `from` page.
- `policy` is a selection-policy document ([selection-policy.md](selection-policy.md)) at
  `policies/<name>.json` in the task's directory. Workflow #336 PKG-S2 (option 丙): a `sha256`
  the policy may still declare is optional and ignored, whatever its value: it is neither
  validated nor compared, and no record carries it (PKG-S1b refuses the key again once the
  resource repositories no longer carry it). The document is part of the package like every
  task file.
- `guard` is required. It may be any guard the parser and admission accept:
  `verify_template`, `color_probe` (a color or a color digest target) or `check`. The rule
  that a `target`, `target_center` or `offset` click needs a template guard does not apply. The
  guard is judged on the confirmation frame.
- `expect_after` is required, and `unguarded_trusted_coordinate` is refused.
- `select` may also declare `scan` (below), which makes the step a select over a scan; a step
  without it is a single-frame select.
- `select` may also declare `on_empty: {"outcome_key": "<key>"}` (section Ending empty). A
  single-frame select may declare it only when its layout is `fixed_slots`: one frame of a
  `repeated_anchor` list cannot show that the list ends, so a list that fits one screen declares
  `scan`, whose start and end checks then both pass on its first viewport.
- Workflow #482 K1-S1 (since 0.12.111, `package` revision 38): `select` may also declare
  `"others": "pass_over"` (section Ending empty, "Passing over a name out of the dictionary"). The
  source gate takes the word `pass_over` alone (`InvalidValue` for another word, `InvalidType` for
  no string, at `/operations/<i>/select/others`); `null` is absent.
- Workflow #482 K1-S2 (since 0.12.112, `package` revision 39): a step that declares `others` may
  also declare `on_empty: {"outcome_key": "<key>", "passed_over_key": "<key>"}` (section Ending
  empty, "A second key for a passed-over end"). The source gate takes `passed_over_key` as a
  string (`InvalidType` otherwise) only beside `others` and only when it differs from
  `outcome_key` (`InvalidValue` for either, at `/operations/<i>/select/on_empty/passed_over_key`);
  `null` is absent.
- A single-frame select may also declare `confirm` (Workflow #411 B4, register §1.166):
  `"candidate_set"`, the default, compares the candidate sets of the two frames (section
  Execution); `"decision"` compares their decisions (section Confirming by the decision). A
  select over a scan confirms the chosen identity, and admission refuses it with
  `confirm: "decision"` (`contained_task_select_invalid`, detail `confirm=decision
  scan=declared`). The source gate refuses a `confirm` that is no string (`InvalidType`) or
  another string (`InvalidValue`) at `/operations/<i>/select/confirm`; `null` is absent. The
  member belongs to `package` revision 6.
- Workflow #404 FS-3 (since 0.12.43, register §1.284): a single-frame select over a
  `repeated_anchor` layout may declare `confirm: "track"` with `track_px`, an integer
  1..=64: the choice is found again on the confirmation frame within `track_px` pixels and
  tapped where that frame shows it (section Confirming by tracking). Admission refuses either
  member anywhere else with `contained_task_select_invalid`, its detail naming the rule:
  `track_px` without `track` (`track_px=declared confirm=not_track`), `track` without
  `track_px` (`confirm=track track_px=absent`), a `track_px` outside 1..=64
  (`confirm=track track_px=<n> range=1..=64`), `track` beside `scan`
  (`confirm=track scan=declared`) and `track` on a `fixed_slots` layout
  (`confirm=track layout=not_repeated_anchor`). The source gate takes the value `track` and
  refuses a `track_px` that is no unsigned integer (`InvalidType` at
  `/operations/<i>/select/track_px`); `null` is absent. Both belong to `package` revision 7.
- The `expect_after` of any operation may add `expect_identity: {"target_id", "choice_of"}`,
  or from SEL-L4b-T `expect_identity: {"choice_of", "templates": [{"id", "target_id"}]}`
  (section Expected identity).

A scan is declared with every member but `early_stop`, and, beside `early_stop`, `end` may be
left out too (Workflow #463 K-c, since 0.12.70, `package` revision 18: the scan of a select that
scrolls straight to the item it knows; section Select over a scan, "A scan without an end"); the
Runtime supplies no default. The numbers below are neutral examples, not values:

```json
"scan": {"identity_feature": "member", "axis": "vertical",
  "advance": {"kind": "drag", "from": {"x": 560, "y": 600, "width": 160, "height": 30},
              "to": {"x": 560, "y": 400, "width": 160, "height": 30}, "duration_ms": 1000,
              "min_content_step_px": 170, "max_content_step_px": 240},
  "reposition": {"kind": "drag", "from": {"x": 560, "y": 640, "width": 160, "height": 30},
                 "to": {"x": 560, "y": 260, "width": 160, "height": 30}, "duration_ms": 600,
                 "max_content_step_px": 460},
  "settle": {"interval_ms": 200, "timeout_ms": 3000},
  "track": {"area": {"x": 0, "y": 140, "width": 1280, "height": 560}, "edge_margin_px": 12,
            "signature": {"rect": {"x": 0, "y": 0, "width": 160, "height": 160},
                          "columns": 8, "rows": 8},
            "signature_max_distance_milli": 3000, "position_tolerance_px": 6,
            "min_overlap_instances": 3,
            "spacing": {"max_axis_gap_px": 300, "columns": 6, "max_trailing_gap_px": 320,
                        "max_cross_lead_px": 40, "max_cross_gap_px": 210}},
  "start": {"check": "check/list_start", "rewind": true},
  "end": {"check": "check/list_end"},
  "bounds": {"max_viewports": 80, "max_reposition_viewports": 40, "max_ms": 240000},
  "early_stop": "upper_bound"}
```

- `identity_feature` names the layout's identity feature that identifies a position; `axis` is
  `vertical` or `horizontal`.
- `advance` is the move to the next viewport, with `min_content_step_px` and
  `max_content_step_px`, the smallest and largest content displacement one move gives (measured,
  not the finger's displacement); a corrective move is `advance` reversed. `reposition` is the
  longer move, with `max_content_step_px`, used reversed to rewind and in either direction to
  return. A drag is sampled between random points of its `from` and `to` rectangles; the
  further forms of both moves are SEL-L3b's (register §1.58, L3B-3). REDRAG-FAR: an `advance`
  drag made right after a forward viewport that did not move is pressed instead in the part of its
  `from` rectangle that lies, along each axis of at least 3 px, at least a third of the
  rectangle's length (rounded up) from where the `advance` before it pressed (of the two sides of
  that press, the one keeping more pixels, the lower on a tie); its effect intent names that part
  as the sampling region of the press, and its `to` rectangle is as declared.
- A drag's `pause_ms` (SEL-L3b; an `advance` or `reposition` of the kind `drag`, a seek's
  `within_page`) is a whole number of milliseconds, held as written, or (`package` revision 52,
  since 0.12.180, the coordinator's work order of 12-20) `{"min_ms": a, "max_ms": b}`: each drag
  then holds one whole number drawn uniformly from a to b by its own action seed (the step's seed
  mixed with the drag's index, apart from the draw of its points), so a replay draws it again, and
  its effect intent's action and its input carry the number drawn (`pause_ms` of
  `single_touch_drag_with_pause_and_brake_v1`); a = b is the number a. Admission refuses
  (`contained_task_select_invalid`, `hold=invalid`, a seek's `within_page=hold_invalid`) a of 0, a
  above b, and a drag whose `duration_ms`, b and its brake's `duration_ms` together pass the bound
  of an input's duration, 60 000 ms, as it does a whole number past it. A scan's `max_ms` is the
  author's: each move it makes takes its `duration_ms`, its pause (up to b) and its brake before the
  settle starts.
- `settle` paces the fresh frames after a move; `track` says where instances are tracked
  (`area`, `edge_margin_px`), how they are told apart (`signature`, compared within
  `signature_max_distance_milli`), how far positions may differ and still be one
  (`position_tolerance_px`), how many must overlap between viewports (`min_overlap_instances`)
  and how they are spaced (`spacing`).
- `start` is `{check, rewind}` and `end` is `{check}`: checks that give positive evidence of the
  list's two ends; `rewind: true` lets the scan move toward the start until its check passes. A
  scan without `end` has no evidence of its list's end, so it never covers its list: a step that
  declares `on_empty` beside it is refused, and so is a scan that declares neither `end` nor
  `early_stop`, which could only fail. Workflow #503 LIST-C (since 0.12.97, `package` revision
  30): `end` may also write `"require_stationary": true`, `{"check": "check/list_end",
  "require_stationary": true}`, for a list whose end check can pass in its middle too: the end
  check then ends the coverage only once the list has also stopped moving (section Select over a
  scan, "An end that must also be stationary"). The member is written only `true`; without it the
  end check alone ends the coverage, as before.
- `bounds` caps the coverage viewports (`max_viewports`), the rewind and return viewports
  together (`max_reposition_viewports`) and the scan's time (`max_ms`, section Select over a
  scan). `early_stop: "upper_bound"` lets the scan stop before the list's end once no position
  not yet read can outrank the best member.

These rules are checked by the declaration gate (`resource validate` and every parse) and
again by contained task admission, which runs the same declaration validation on the sealed
task. Each refusal names its file and the JSON pointer of the offending field:

| Rule | Pointer | File |
| --- | --- | --- |
| `select` holds `layout_id` and `policy`, and optionally `scan` and `on_empty`, of the right JSON types. | the field | `task.json` |
| `scan` holds `identity_feature`, `axis`, `advance`, `reposition`, `settle`, `track`, `start`, `end` and `bounds` (`MissingField`), and optionally `early_stop`; any other member is `UnknownField`. Admission reads their values. Workflow #463 K-c (since 0.12.70, `package` revision 18): `end` may be left out when the scan declares `early_stop`; a scan with neither is refused as a missing `end` always was (`MissingField`), because it could only fail; a `null` member is an absent one. | `…/select/scan/<member>` | `task.json` |
| Workflow #463 K-c: a step whose `scan` declares no `end` declares no `on_empty` (`InvalidValue`): such a scan never covers its list, so rule 1 of section Select over a scan, which needs complete coverage, could never end the step empty. | `…/select/on_empty` | `task.json` |
| Workflow #503 LIST-C (since 0.12.97, `package` revision 30): a scan's `end`, of a select step or of a list reading ([resource-readings.md](resource-readings.md), "List readings"), that writes `require_stationary` writes it `true`, as a layout pool's entry writes `other` (section Rules): `false` is `InvalidValue`, any other value (`null` included) `InvalidType`. The rest of `end` is admission's, as before: its reader takes `check` and this member and refuses any other (`contained_task_program_invalid` for a select step, `contained_task_resource_reading_invalid` `<operation id>:read_list` for a list reading), which is also how a Runtime before revision 30 refuses `require_stationary` itself. A scan whose pages are placed by page-order evidence takes the member as any other scan. | `…/scan/end/require_stationary` | `task.json` |
| `on_empty` is `{outcome_key}`, a string. Workflow #482 K1-S2 (since 0.12.112, `package` revision 39): it may also hold `passed_over_key`, a string, beside the step's `others` only and another than `outcome_key` (`InvalidValue` otherwise). | `…/select/on_empty/outcome_key`, `…/select/on_empty/passed_over_key` | `task.json` |
| `expect_after.expect_identity` holds `choice_of` and optionally `target_id`, both strings, and optionally `templates`, an array of `{id, target_id}`, both strings (SEL-L4b-T); any other member is `UnknownField`. Admission requires exactly one of `target_id` and `templates`. | `/operations/<i>/expect_after/expect_identity/<member>`, `…/expect_identity/templates/<j>/<member>` | `task.json` |
| `layout_id` matches `^[a-z0-9][a-z0-9_./-]{0,63}$`. | `/operations/<i>/select/layout_id` | `task.json` |
| `policy` is `{path}`: a safe task-local `policies/<name>.json` path (an optional `sha256` is ignored). | `…/select/policy/path` | `task.json` |
| No other effect is declared. | `/operations/<i>/select` | `task.json` |
| `guard` and `expect_after` are declared (`MissingField`); `unguarded_trusted_coordinate` is not `true`. | `/operations/<i>/guard`, `…/expect_after`, `…/unguarded_trusted_coordinate` | `task.json` |
| The task declares the layout, and the layout's page is the step's `from` page. | `/operations/<i>/select/layout_id` | `task.json` |
| The document is at most 512 KiB, decodes as a selection-policy document, has an unambiguous canonical form (no floats, no unsafe integers, no duplicate keys) and validates, in that order. | the document | the policy |
| Each `gate_id` and `term_id` is a token (lowercase ASCII letters, digits, `_`, `.`, `:`, `-`), the form of the `rule_id` a selection reason carries (`InvalidValue`). | `/gates/<j>/gate_id`, `/scoring/<k>/term_id` | the policy |
| `applies_to.candidate_layout_id` is the step's `layout_id`. | `/applies_to/candidate_layout_id` | the policy |
| Each `fields[j]` names a feature of the layout and is `boolean` for a `passed` feature, `integer` for a `measure_milli`, `ocr_integer` or (Workflow #404 FS-2) `anchor_milli` feature; an `anchor_milli` field only on a `repeated_anchor` layout, the one kind that carries it (the gate takes it since FS-2b, register §1.285; on any other layout it is a field typed unlike its feature). A layout feature the document does not read is allowed. | `/fields/<j>/name`, `/fields/<j>/value_type` | the policy |
| `selection.required_count` is `1`. | `/selection/required_count` | the policy |

A select step whose policy declares more than one candidate is a multi select (Workflow #357,
frozen model M-357b v1.0); it takes effect from slice DB-3b, and until then admission refuses
it as above. Its record shape is already part of ledger revision 3 (section Records,
`multi_select`).

`actinglab resource validate` reports a policy document with the family `selection_policy`.

Contained task admission then checks the step against the loaded package and refuses it before
any input with its own codes:

| Code | When |
| --- | --- |
| `contained_task_select_invalid` | The step lacks its guard or `expect_after`, is a trusted coordinate, or its `select` is malformed; or the layout is not a layout of the recognition pack, or not on the step's `from` page. |
| `contained_task_select_policy_missing` | The document is not in the package. |
| `contained_task_select_policy_invalid` | The document does not read as a selection-policy document. |
| `contained_task_select_policy_mismatch` | The document does not apply to the layout, as above. |

The binding of a select step is therefore the document path inside the package the run
admitted; since Workflow #336 PKG-S1 neither the document's declared SHA-256 nor a package
digest is compared. A per-request policy binding is not part of v1.

Workflow #308 SEL-L4b adds these admission checks, each refused with
`contained_task_select_invalid` and a detail naming the rule. A `scan` passes the static checks
of S0 §2.1, where *b* is the readable band's extent on the axis and *e* the `instance_rect`
extent on the axis:

- the layout is `repeated_anchor` with an `instance_rect`, `identity_feature` names one of its
  identity features, its `unknown_identity` is `reject`, and its consensus samples one frame
  only;
- Workflow #404 FS-1 (since 0.12.43): its anchor declares no `scales` (detail `scan
  anchor=scaled`): a scan tracks its instances and their signatures at the declared offsets
  from each match, unscaled; an anchor's `mask` is taken;
- the policy's last tie-break key is `candidate_id lowest_first`, so that rows with the same
  business ID never end `ambiguous` and the first one seen wins;
- `signature` has 1–8 columns and 1–8 rows, and its rectangle lies inside `instance_rect`;
- `settle.interval_ms` is 1..=5000, and `settle.timeout_ms` is at least the interval and at most
  `bounds.max_ms`;
- `max_viewports` is 2..=128, `max_reposition_viewports` 1..=128, and `max_ms` at least 1 and at
  most the task's `timeout_ms`;
- `min_overlap_instances`, `spacing.columns` and every `spacing` distance are at least 1;
- the readable band lies inside `track.area`, which lies inside the frame; `edge_margin_px` is at
  least `position_tolerance_px`; and the core, the area less the margin at both of its axis
  edges, is at least *e* long;
- the largest finger displacement a drag's two rectangles allow is at most its
  `max_content_step_px`; 1 ≤ `advance.min_content_step_px` ≤ `advance.max_content_step_px` ≤
  *b* − *e*; and 1 ≤ `reposition.max_content_step_px` ≤ *b*;
- `start.check`, `end.check` (when the scan declares `end`) and every page check of a page flip are
  targets of the pack.

**The window of a step** (Workflow #482 SC, since 0.12.111; no admission check). An alignment
pairs the cards that lie whole inside `track.area` on both viewports, so a move of the list keeps
the pairs it needs at every phase of the list only up to *a* − *e* − ⌈`min_overlap_instances` /
`spacing.columns`⌉ × *P* (*a* the area's extent on the axis, *P* `spacing.max_axis_gap_px`), and
the alignment takes a move up to the largest step plus `position_tolerance_px`. The kernel's
`overlap_window` computes it from the declaration alone; a largest step (a drag's, a page flip's
paged by overlap, or, `package` revision 42, the drag within a sought page's) above that window
less the tolerance is admitted as before, its runs
align or not by where the rows lie, and `package check` warns
`package_check_scan_step_beyond_overlap` ([package-reference.md](package-reference.md)).

For a step that declares `scan` or `on_empty`, every field the policy reads has a domain the
layout gives it: a `passed` feature boolean, a `measure_milli` or (Workflow #404 FS-2)
`anchor_milli` feature 0..=1000, an `ocr_integer` feature its declared range, and the step's
identity feature its entries. An
identity field other than the step's identity feature is refused, because one hypothesis fixes
one identity.

A step that declares `on_empty` is admitted only when its policy's `selection.mode` is
`none_allowed` (`exactly_one` gives `insufficient` on zero survivors), its task declares
`scheduling_outcome`, a single-frame select's layout is `fixed_slots`, the task's
post-admission OCR is no comparison (a run would otherwise have two sources for its key), and,
when the task declares `post_admission_fields`, their `page_ids` include the step's `from` page.
The step's state is also a terminal of the task's route: exactly one mapping with the effect
condition of that state lists the step's page, and its key is the `on_empty` key. A page-graph
task without phases checks this in its scheduling-outcome coverage check
(`contained_task_outcome_declaration_incomplete`), a phased task in its route check
(`task_phases_outcome_incomplete`; [README.md](README.md), phases), and a `linear_steps` task in
its linear admission (Workflow #463 K1: `contained_task_linear_invalid`,
`reason=select_on_empty_terminal`; [linear-steps.md](linear-steps.md), "Select steps"). A package with an `on_empty`
step serves neither as a prerequisite package (`contained_task_prerequisite_incompatible`,
detail `reason=select_on_empty`) nor for return-home use, which reads the same reason, because
an early end on the step's page would leave the dependent package short of its entry page.

An `expect_identity` is admitted only when `choice_of` names a select step of the same task that
is the declaring step or precedes it (in phase order, or in operation order without phases), that
step has an identity feature (`choice_of=no_identity` otherwise), the declaring operation is not
retryable (a retry would tap again after a mismatch), and exactly one of `target_id` and
`templates` is declared (`expect_identity=target_and_templates`, `=neither`). The text path
(`target_id`) needs a step whose identity feature is recognized by `ocr_aliases` (the read text
is mapped through it; `choice_of=identity_not_text`) and an OCR target of the pack
(`target=not_ocr`). The template path (Workflow #308 SEL-L4b-T, `templates`) is admitted for an
identity of either recognition kind; its pool holds 1..=16 entries (`templates=count`), and each
entry names a template target of the pack (`template=not_template`) that no other entry names
(`template=duplicate`), an `id` that is an entry ID of the step's identity declaration
(`template=out_of_domain`), a target whose effective threshold is above 0
(`template=threshold_zero`) and whose region is a `rect` (`template=region_not_rect`), the same
rect for every entry (`template=regions_differ`). Each refusal is `contained_task_select_invalid`
with the detail token shown. A `linear_steps` package admits only a select step's own (`choice_of`
naming the declaring step) on top of these rules (LINEAR-IDENTITY, `package` 43;
[linear-steps.md](linear-steps.md), "Select steps").

Workflow #448 SBUD-1 (since 0.12.57; [v012-register.md](v012-register.md) §1.333): admission also
compares the candidate projection's provider need of every select step with the step's limit,
the smaller of its step and task timeouts, or for a select over a scan its `max_ms` capped by the
task's `timeout_ms`. The need is the run's own rule
([business-identity-consensus.md](business-identity-consensus.md), the select step's budget): a
layout with consensus, or with a feature that reads an identity or an integer, needs its declared
provider timeouts and waits less the waits between its frames; any other layout is projected on
the step's frame alone and is not compared. A larger need is refused with
`recognition_sample_budget_invalid` (`required_ms`, `limit_ms`, `pack_operation_id`), a suspend
code by default ([policy-suspension.md](policy-suspension.md)); a need equal to the limit is
admitted.

Workflow #503 LIST-D (since 0.12.99): the declared provider timeouts of a `repeated_anchor` layout
count one instance's own reads once for each instance its evaluations' limit lets one projection
evaluate, after its shared read, at most `max_instances`; that limit is the layout's own
`provider_evaluations` where it declares one (section Rules). So a layout that may evaluate 32
times is bounded as 32 evaluations, and the step that reads it declares the time for that: nothing
is waived. A layout without the member is bounded exactly as before.

### Derived documents

- A select step becomes no navigation edge and no page operation, so no route passes one.
- Its primitive keeps the shape of a click primitive with `click: null` and the declared
  `guard`, and adds the `select` object as declared. The primitives stay at schema `0.6`.
- The sealed task (`canonical_task`) keeps `select` and the declared `guard` (its page ID
  canonicalized as for every guard); no click is inferred.
- The operation index is unchanged.

### Tables

Workflow #357 DB-2 (Runtime 0.12.37; [selection-policy.md](selection-policy.md), "Tables and `table`";
register §1.244). **Admission reads the document, never a table**: a document that declares one needs
a layout whose `unknown_identity` is `reject`, and each `table` read's `key_field` is the layout's
identity field (`contained_task_select_policy_mismatch`; the declaration gate refuses the same with
`resource_declaration_invalid`). So admission depends only on the package and the kernel, and a
suspension or its lift never meets a table.

**The run's preparation reads them.** For each package of the run that declares a table, its game's
root is read (a broken root refuses with the root's own code), each table once, each document bound.
Any failure refuses this one run, before any lease and any task record: the receipt is `denied` with
`runtime_code` `package_invalid` and one of `standard_pack_table_missing` (no root, no game root, no
file), `standard_pack_table_unreadable`, `standard_pack_table_invalid`,
`standard_pack_table_mismatch`, with its `table_mismatch`. Nothing else stops: not the root, not the
Runtime, not another instance. A refusal in preparation is not a failure of the task and never
suspends it. A layer the run admits later (a shared interrupt's handler, `then.run`, a navigation
package, an entry recovery package) binds its tables at its admission, and a table failure ends that
run with the same code.

**Fixed for the run.** `ContainedTaskRuntime::standard_pack_table` answers from what was bound and
reads no file, so a single frame, each viewport of a scan and a confirmation by decision read one
table; a file replaced in place is the next run's. A runtime without tables answers none, and the step
fails `selection_evaluation_failed`. The limits are the format's (`tables/` in
[package-reference.md](package-reference.md)), not configuration keys.

**Dropped by the table.** A static table drop is no unknown instance. In a single-frame step it is
left out of `unknown_check`. In a scan it is listed in `candidates[]`, numbered in first-seen order
with the members, with its `unknown_dropped` verdict; it has no score, never counts toward *S*, is
never chosen and is not in `unknown[]`, and it counts toward the 64 candidates. Nobody left to rank,
`exactly_one` is `insufficient` (`selection_not_selected`), and `none_allowed` with `on_empty` is
`empty`. A candidate not of the class is gated out. A pinned fact unavailable stays an unknown
instance, with rules 2 and 3 of the scan. `task.selection_evaluated` gains no member.

**What a run's records add.** Tables are outside every content hash, so a run that binds a table
says which file it read: one more `runtime.lifecycle_observed` record of phase `standard_pack_read`
per table per run, `standard_pack_table_read` (info), with `game`, `path` and `actual_sha256`, the
digest of the file as it was read. It is written once, on the success path, in the run's preparation,
or at the admission of a layer the run admits later; a failed bind keeps its refusal and writes none,
and a run that reads no table writes none. Like every `standard_pack_read` record it has system
links, so a reader finds it by `game` and `path` at or before the run's start. That digest, with the
game root's release, is how a reader locates the table a selection record's `input_sha256` read.

### Execution

One attempt of a single-frame select runs, before any input:

1. The step's frame F1 (the frame the step was dispatched on, recognized as its `from` page) is
   projected with the step's layout: the projection P1 and its `candidate_set_sha256` H1.
2. The runtime supplies the instance fact snapshot and the evaluation instant. The host reads
   its policy inputs and releases them, takes the instance's snapshot under the fact write gate
   (`instance_fact_snapshot`) and samples its clock; it holds no policy lock. The snapshot's
   context is the instance alias with the game and server of the instance's configured policy
   identity, or of the package's `control.json` when none is configured.
3. The policy is evaluated over P1's actionable candidates, each feature a field of its name (a
   `passed` feature a boolean, a `measure_milli`, `ocr_integer` or `anchor_milli` feature an
   integer), with the
   snapshot's facts at that instant.
4. When the outcome is `selected` (one candidate), and, for a step that declares `on_empty`, no
   unknown instance blocks it (rules 2 and 3, section Select over a scan), a confirmation frame
   F2 is captured and recognized like every frame, with its capture and recognition records and
   the `CapturePage` timing boundary, but it feeds neither the stability sampling nor the
   post-admission OCR collector. F2 must be the step's page, the step's guard must pass on F2,
   and the projection P2 of F2 must hash to H1 (a step that declares `confirm: "decision"`
   compares the decisions instead, section Confirming by the decision; one that declares
   `confirm: "track"` finds its choice again on P2, section Confirming by tracking).
5. The decision is recorded once as `task.selection_evaluated` (section Records). A step that
   declares `on_empty` adds `unknown_check` to its v1 record. EMPTY-CONFIRM: a decision that
   ends the step on its one frame also has the decision of each further frame it confirms that
   end on recorded: two records in all, three after a frame the step took up, one where the end
   stood unconfirmed (section Ending empty, "Confirming a one-frame end").
6. On a match, one tap is sampled inside the chosen candidate's `click` rectangle (taken from
   P2, equal to P1's since the hashes are equal; for `confirm: "track"`, the click of the
   candidate found again on P2) as a `rect` click is sampled, with the step's action seed.
   `task.effect_intent` records it and the input follows, bound to F2's committed input
   frame.
7. The step's `expect_after` is awaited as for every step.

Any outcome other than `selected` (`empty`, `insufficient`, `ambiguous`, `unknown`) is the v1
fallback, an abort: the step fails with `selection_not_selected` and detail
`<kind>:<outcome_key>`. A policy document never names a task. One candidate is chosen per step;
choosing several, fallback choices and data tables are not part of v1. A step that declares
`on_empty` (Workflow #308 SEL-L4b) differs in two ways: an `empty` decision with no unknown
instance ends the run normally (section Ending empty), and a decision that unknown instances
could change fails `selection_result_blocked` (rules 2 and 3, section Select over a scan). Its
unknown instances are the actionable candidates the kernel keeps from the evaluator (an
unresolved consensus feature, an identity feature that read no identity) and those the
evaluator drops as unknown; its confirmation is unchanged (H1 = H2).

Every failure of a single-frame select happens before the input and takes the pre-execution
guard path: the first attempt fails, with neither retry nor recovery, as a failed click guard
does. A task-level retry belongs to the scheduler. A single-frame select adds one capture and
one recognition to its step, within the task's timeout. A select over a scan moves the list
before its tap, so its failures follow other rules (section Select over a scan).

| Failure | Code | Record |
| --- | --- | --- |
| F1 cannot be projected | `candidate_projection_budget_exceeded`, `candidate_feature_failed`, `candidate_feature_provider_missing`, `invalid_candidate_projection` | none |
| The runtime has no snapshot or instant, or an invalid one | `selection_state_unavailable` | none |
| The snapshot's game or server is not the package's | `selection_fact_context_mismatch` | none |
| The evaluator refuses its inputs, or the decision cannot be mirrored into the record | `selection_evaluation_failed` | none |
| The outcome is not `selected` | `selection_not_selected` | `not_attempted` |
| F2 is not the step's page | `selection_page_changed` | `page_changed` |
| The guard fails on F2 | the guard's own code | `guard_failed` with that code |
| F2 cannot be captured, validated or recognized, or projected | that failure's code | `capture_failed` with that code |
| The runtime's capture of F2 fails, nonfatally or fatally | the runtime's own error, unchanged | `capture_failed` with `selection_confirmation_capture_failed` |
| P2 hashes differently | `selection_projection_mismatch` | `mismatched` |
| `confirm: "decision"`: F2 cannot be decided, or its decision hash cannot be formed | that failure's code (`selection_evaluation_failed`) | `capture_failed` with that code |
| `confirm: "decision"`: F2's decision hashes differently | `selection_decision_mismatch` | `decision_mismatched` |
| `confirm: "track"`: F2 cannot be decided, its decision hash cannot be formed, or its choice has no anchor match origin | that failure's code (`selection_evaluation_failed`) | `capture_failed` with that code |
| `confirm: "track"`: F2's decision selects nobody, or a candidate farther than `track_px` | `selection_decision_mismatch`, values `confirm` `track` and `selection_kind` (nobody) or `shift_px` (too far) | `track_lost` |
| EMPTY-CONFIRM: the frame that confirms a one-frame end is not the step's page, or the guard fails on it; or, once the step took a frame up, it decides neither that frame's end nor a failure (section Ending empty, "Confirming a one-frame end") | `selection_page_changed`, the guard's own code; `selection_decision_mismatch`, value `selection_kind` | none of that frame for the page or the guard; that frame's decision, `not_attempted`, for `selection_decision_mismatch`; the end's own frame keeps its `not_attempted` record |
| The record exceeds 64 KiB or is invalid | `selection_record_too_large`, or the record's own validation code | none |

A failure before the decision writes no `task.selection_evaluated` record, because the record
holds a decision. It is reported where every task failure is: the run's terminal event
(`task.failed`) carries the code, the task diagnostic stream's terminal record carries the code
and its detail, the client's receipt carries the code, and the step's `task.step_started`
precedes it in the ledger. A record that cannot be written (too large or invalid) is reported
the same way, and no input follows. A failure of the runtime's own record path ends the run as
for every record, without a further record.

A fatal failure of the runtime's capture of F2 (on the host, a device capture failure after
`capture.failed`) ends the run, and its decision is still recorded: the record is appended
after `capture.failed` and before the run's terminal events, and the task fails with the
runtime's original error. When that record cannot be written (the task's deadline passed or
it was cancelled or paused during the capture, the record fails its own validation, or its
append fails), the task still fails with the original error and its code, on a manual and on
a scheduled run alike. The host records the refusal when it happens, before the run's terminal
events: one `runtime.failed` lifecycle record linked to the run, with stage
`runtime_lifecycle_selection_record` and the refusal's own code and detail. The runtime is
poisoned when the refusal poisons it. Only when the ledger refuses that record as well does the
host join the refusal to the run's failure as the related failure `selection_record` in its
native detail, and poison the runtime. A capture failure its runtime cannot classify forbids
further records and returns without one.

### Confirming by the decision

Workflow #411 B4 (B-train plan §2.4, D3; register §1.166). A row's reading may change between
F1 and F2 without changing what the step would choose, for example a counter on a row the
gates reject; its candidate set then hashes differently, and the default comparison taps
nothing. A single-frame select that declares `confirm: "decision"` compares only the decisions:

1. Steps 1 to 3 and F2's capture, page and guard checks and projection P2 run as in section
   Execution.
2. P2 is decided again by the step's policy with the same instance fact snapshot and the same
   instant as P1, over P2's actionable candidates as in step 3.
3. The decision hash of each decision is formed over its own projection: the SHA-256, as 64
   lowercase hexadecimal digits, of the compact JSON

   ```text
   {"candidates":[{"id","click":{"x","y","width","height"},"status"}],"selected":[…],"outcome_key"}
   ```

   in exactly this member order: the projection's actionable candidates in projection order,
   each with its click rectangle and its verdict's `status` (`ranked`, `gate_rejected` or
   `unknown_dropped`; `null` for an actionable candidate the kernel keeps from the evaluator,
   an unresolved consensus feature or an identity feature that read no identity), the
   decision's `selected` IDs in its order and its `outcome_key`. No feature value, score, rank,
   gate result or reason enters it. It is the step's own comparison hash, never a package
   digest; the writer forms it and no reader recomputes it.
4. Equal hashes record `decision_matched` (section Records) and the tap of step 6 follows,
   inside the chosen candidate's click rectangle on P2, bound to F2. Different hashes record
   `decision_mismatched` and the step fails `selection_decision_mismatch` before any input,
   as every other failure of a single-frame select does. A failure of F2's decision, or of a
   hash, records `capture_failed` with that failure's code, as a projection failure of F2 does.

The decision of record is P1's in either case; the record keeps F2's candidate-set hash and
F2's decision hash in its confirmation, and P1's decision hash equals the latter exactly when the
confirmation is `decision_matched`. A step without `confirm`, or with `"candidate_set"`,
compares and records as before.

### Confirming by tracking

Workflow #404 FS-3 (since 0.12.43; register §1.284; ledger revision 7). A target that moves
between F1 and F2, such as a marker on a figure that walks around, never confirms by the
candidate set or by the decision, because both hashes cover the click rectangles. A
single-frame select over a `repeated_anchor` layout that declares `confirm: "track"` with
`track_px` finds its choice again on F2 instead:

1. Steps 1 to 3 run on F1 as in section Execution: P1 is projected and decided, and its one
   selected candidate is c1. F2's capture, page and guard checks and projection P2 run as
   there too.
2. P2 is decided again by the step's policy with the same instance fact snapshot and the same
   instant as P1, over P2's actionable candidates; its decision hash is formed over P2 as in
   section Confirming by the decision.
3. When that decision is `selected` with one candidate c2, the shift is the Chebyshev distance
   in pixels, `max(|x1 − x2|, |y1 − y2|)`, between the anchor match origins of c1 and c2: the
   top-left corner of the anchor match each instance was placed at (candidate-projection.md,
   Generation step 3), on F1 and on F2. The origins are the producer's and enter no hash and no
   record.
4. A shift of at most `track_px` records `tracked` (section Records) and the tap of step 6
   follows inside **c2's** `click` rectangle on P2, bound to F2. c2's ID may differ from c1's:
   the numbering follows the declared order on each frame.
5. Otherwise (F2's decision selects nobody, or the shift is above `track_px`) the step records
   `track_lost` and fails `selection_decision_mismatch` before any input, as every other
   failure of a single-frame select does. Its values are `confirm` `track` with `shift_px`, the shift, or,
   when F2's decision selected nobody, `selection_kind`, its kind. A failure of F2's decision,
   of its hash or of an origin records `capture_failed` with that failure's code, as a
   projection failure of F2 does.

The decision of record is P1's: `selected` keeps c1. F2's choice is identified by its decision
hash, which covers F2's selected ID. Only one frame pair is compared (F1 and F2); no target is
followed across more frames, and the step taps once. `track_px` is part of the package, not a
configuration key: how far a target may move between two frames is a property of what the
package shows.

### Select over a scan

Workflow #308 SEL-L4b (S0 §1.3, §2.2, §3.2). A select step that declares `scan` reads its list
across viewports with the scan session of SEL-L3 and SEL-L3b (register §1.49, §1.58), then
decides, returns to the chosen member and confirms it. One attempt runs:

1. **Pin.** One instance fact snapshot and one evaluation instant serve the whole attempt, and
   every record list the policy declares is resolved. The step's dispatched frame F1 is settled
   before it becomes the first viewport.
2. **Scan.** The start check (with a rewind when declared), then the coverage viewports: each
   `advance`, the settle, the page and the guard, the alignment against the previous viewport,
   the gap and spacing checks, the reading of every position and the evaluation of the
   positions the viewport fixed, until the end check passes (coverage `complete`) or the early
   stop holds (`early_stopped`). Two consecutive forward viewports that repeat the one before them
   (the list stopped moving) fail the scan at the stage `select_scan_end`: with `end` declared
   `selection_scan_end_unconfirmed`, without it `selection_scan_early_stop_unreached` (below, "A
   scan without an end"). REDRAG-FAR: the `advance` after the first of them is pressed in the
   part of its `from` rectangle at least a third of the rectangle's length, along each axis, from
   where the `advance` the list did not follow pressed (section Declaration, `advance`), so that a
   press on a strip of the list that takes no finger is not repeated; where the list does not
   move then either, the scan fails as before.
   Workflow #503 LIST-C: an `end` that writes `require_stationary` is
   passed only on the second of those two viewports, when its end check passes there; a pass
   anywhere else ends nothing (below, "An end that must also be stationary").
3. **Decide.** A position that was tracked but never readable fails
   `selection_scan_position_unread`, and the spacing of the whole list is checked. The members,
   the positions whose fixed reading the evaluator ranked, are numbered `<layout>#NN` in
   first-seen order: by the viewport that fixed them, then by axis start, then by cross-axis
   start. The policy is evaluated once over them, with the pinned snapshot and instant, and rules
   1–3 below decide whether the decision stands.
4. **Return.** Let [*L*, *R*] be the content offsets at which the chosen member's content
   rectangle lies inside the readable band, an interval *b* − *e* wide. When the latest offset
   `last` lies in it, `Confirm` follows at once. Otherwise let *D* be the distance from `last` to
   the nearer end of the interval and *T* = max(`advance.max_content_step_px`,
   `reposition.max_content_step_px` − (*b* − *e*)). The scan moves toward the interval with one
   `reposition` while *D* > *T*, and with one `advance` (reversed toward the start) once
   *D* ≤ *T*, so no move passes the interval. Each settled return viewport passes the page and
   the guard, is aligned directly against the content map (every tracked coverage position,
   never a chain of return viewports) within its move's window, and sets `last`. Every return
   viewport counts toward `max_reposition_viewports`, together with the rewind viewports; past it
   the scan fails `selection_scan_bounds_exceeded` (`scan_bound: reposition_viewports`). Return
   failures are reported at the stage `select_return`.
5. **Confirm.** A fresh frame F2, settled as after an input. In this order: its capture and
   settle; its page (`selection_page_changed`); the step's guard; its alignment against the
   content map within `last` ± `position_tolerance_px` (`selection_scan_alignment_rejected` at
   the stage `select_confirm`); then the identity at the chosen member's content position, where
   the nearest instance within `position_tolerance_px` on both axes must be actionable and read
   the chosen business ID. Nothing else on F2 is compared: no hash and no other instance. While
   that position reads an Unknown identity, F2 is captured again every `settle.interval_ms` until
   `settle.timeout_ms`, with no input in between; another Known ID fails at once. No actionable
   instance there, an Unknown reading at the timeout, or another ID fails
   `selection_identity_unconfirmed` (stage `select_confirm`, `expected_identity`,
   `identity_state` `absent`, `unknown` or `different`, and `observed_identity` for `different`).
6. **Tap.** The decision is recorded (section Record per path), and one tap is sampled with the
   step's action seed in the confirmed instance's click rectangle (the layout's `click`, placed
   by the instance F2 shows), as a `task.effect_intent` and its input, bound to F2. The step's
   one `task.effect_completed` follows, then its `expect_after` and, when declared, its
   `expect_identity`.

| # | When | Result |
| --- | --- | --- |
| 1 | `empty` over complete coverage, with no unknown instance | With `on_empty`, the run ends normally (section Ending empty); without it, `selection_not_selected`, as for a single-frame select |
| 2 | `empty` or `insufficient`, with at least one unknown instance | `selection_result_blocked`, `selection_blocking: unknown_instances` |
| 3 | `selected` with the chosen score *S*, and the largest upper bound *U* over the unknown instances is unbounded or above *S* | `selection_result_blocked`, `selection_blocking: outranked_possible`; no runner-up is chosen and nothing is confirmed |

An unknown instance is a position that was readable at least once but holds no fixed Known
reading: its identity or a feature the policy reads was never Known, a later reading
contradicted it, or the evaluator dropped it as unknown. Out of the dictionary counts as
Unknown, never as recognized. Its upper bound is taken at its Known identity, or over the whole
identity domain without one. Rule 3 compares strictly, so a tie never blocks; a member set,
whose scores are all equal, is never blocked by it. An `ambiguous` decision, and an
`insufficient` one with no unknown instance, fail `selection_not_selected`. An evaluator abort
(`unknown`) while scanning, or a declared record list that is unusable at `Pin`, is recorded and
fails `selection_not_selected`.

`selection_result_blocked` (execution-kernel, error) carries the stage `select_decide`,
`selection_kind` (the evaluator's kind verbatim: `selected`, `empty`, `insufficient`,
`ambiguous` or `unknown`), `outcome_key` (the decision's own key from the policy's
`outcome_keys`), `selection_blocking` (`unknown_instances` or `outranked_possible`) and `count`
(the unknown instances). Rules 2 and 3 apply in the same way to a single-frame select that
declares `on_empty`.

Every scan move (advance, corrective, rewind and return) is a `task.effect_intent` of the
step's action, linked to the frame it was sampled on and followed by its input, and none is
followed by `task.effect_completed` (register §1.49 L3-1, §1.58 L3B-2). The task evidence
report (`actingledger export --task-evidence`, [README.md](README.md)) pairs each input with the
step's intent linked to the input's own before-frame, and gives an intent only the inputs
sampled on its frame, so the moves and the tap of one step stay distinct.

The step's deadline is min(StepStarted + `scan.bounds.max_ms`, task deadline); the step timeout
does not apply to it. The step's preparation budget is checked against it, and every state of
the scan checks it first (`selection_scan_bounds_exceeded`, `scan_bound: duration`).
SCAN-MEASURED: each viewport the scan reads checks what is left of it against its projection's
need before the projection: the first against the layout's declared need, each later one against
the smaller of that and the longest projection the scan has measured times
`execution.scan.measured_margin_milli`
([business-identity-consensus.md](business-identity-consensus.md), the select step's budget);
the deadline itself is unchanged. Every scan
capture (settle, viewport, rewind, return and F2) is taken without the post-admission OCR
collector, so it feeds neither the post-admission OCR nor the stability sampling; only the
dispatched frame F1 does.

The scan's moves are inputs that come before the selecting tap, so a failure after one is a
failure after input: the step is not retried, the task does not recover within itself, and the
run fails with the failure's code. The selecting tap still comes after every failure path.

**A scan without an end** (Workflow #463 K-c, since 0.12.70; the owner's ruling on board #463,
option A of question 221: a scrolling choice that knows the item it wants scrolls straight to it,
so its recording never reaches the list's end, and its package may carry no end mark). A scan
that declares `early_stop` may declare no `end` (section Declaration). It never passes an end
check, so its coverage is never `complete`, and its decision is acted on only when the early
stop holds (`early_stopped`): then `Decide`, `Return`, `Confirm` and the tap run exactly as
above. When the list stops moving before the early stop holds, the detection that fails a scan
with `end` (two consecutive forward viewports repeating the one before them), the step fails
`selection_scan_early_stop_unreached` (execution-kernel, error, class `pack_logic_mismatch`;
`stage` `select_scan_end`, `viewport_index` the last of those viewports): a failure after input
like every scan failure, with no retry, no tap and no record of a decision (section Record per
path, "a failure before the decision"). A lower preference the scan read is not pressed: without
positive evidence of the list's end, that nothing better follows is not known. Nothing ends such
a step empty, so it declares no `on_empty`. `selection_scan_end_unconfirmed` keeps its one cause,
a declared end that never passed; the bounds (`max_viewports`, `max_reposition_viewports`,
`max_ms`) fail with `selection_scan_bounds_exceeded` as for every scan. The forward window is not
widened for a scan without an end (so a move in the middle of a list that falls short stays a
failure): each forward viewport is aligned in the window a scan with `end` has before its end
passes, no move, [*p* − *t*, *p* + *t*], or a step, [*p* + *m* − *t*, *p* + *M* + *t*], where
*p* is the previous viewport's offset, *t* is `track.position_tolerance_px`, and *m* and *M* are
`advance.min_content_step_px` and `advance.max_content_step_px`. Let *d* be the displacement of
the list's last move that still moved it, the move onto its foot. When *d* ≤ *t* or
*d* ≥ *m* − *t*, that viewport aligns and the repeats that follow reach
`selection_scan_early_stop_unreached`; when *t* < *d* < *m* − *t*, no part of the window holds it
and the viewport fails `selection_scan_alignment_rejected` (stage `select_scan_align`) first. A
declaration with *m* ≤ 2*t* + 1 therefore always reaches the new code, and that is what the author
of a scan without an end declares instead of a wider window (a recording's measured
`min_content_step_px` of 1 is such a value); with a larger *m*, a last move that falls between
ends as an alignment failure. A scan whose pages are placed by page-order evidence (SEL-L3b) is
not aligned in this window, so this failure never comes before the new code there. The scan judges
that the list stopped on the second consecutive forward viewport that repeats the one before it,
so it takes two coverage viewports beyond the last one that moved the list by more than *t*: the
author declares a `bounds.max_viewports` that allows them, or `selection_scan_bounds_exceeded`
(`scan_bound` `coverage_viewports`) comes first. For authors: this failure is of the class of a
package-logic failure (`pack_logic_mismatch`) and is treated as one, rerun by the scheduling policy
and never pausing its pair by repeating, for it is not among the failures that accumulate
([policy-suspension.md](policy-suspension.md), "Which failures accumulate"), and starting the
default recovery ladder by its trigger `pack_logic` ([emulator-control.md](emulator-control.md),
"Triggers"), so where the wanted item may be absent on some days the package declares an end and
an ending instead (`end` and `on_empty`, rule 1 above). The offline entry `dry_run_scan_decide`
(section Offline) runs the same session and the same `Decide`, so it answers the same on the same
frames.

**An end that must also be stationary** (Workflow #503 LIST-C, since 0.12.97, `package` revision
30; [v012-register.md](v012-register.md) §1.541). The end check is a check on one frame, and some
lists have no frame that only their foot shows: a popup list with no scroll bar and no footer, for
example, whose foot is a few pixels of background under its last row. Where the rows stand at a
fixed pitch, the frames of some positions in the middle of the list (those where a gap between two
rows lies where the background lies at the foot) are, apart from what the cards show, the frame
of the foot, so the end check passes there, the coverage is `complete` without the list's tail, and
nothing says so. An `end` that writes `"require_stationary": true` asks for more:

- The coverage is `complete` on the forward viewport on which the stopped-moving judgement above
  holds (the second consecutive forward viewport that repeats the one before it) **and** the end
  check passes on that viewport. Until then the scan goes on advancing and reads every viewport as
  any scan does, the viewports whose end check passes included.
- A pass after which the list still moves counts for nothing: the scan goes on.
- When the list stops and the end check does not pass on that viewport, the step fails
  `selection_scan_end_unconfirmed` at the stage `select_scan_end` with that `viewport_index`, as a
  scan with `end` always did: a list that stopped without positive evidence of its end.
- A list of one screen, whose start and end checks both pass on its first viewport, follows the
  same rule: two advances that do not move it complete it.
- Each forward viewport is aligned in the window its own end check gives it, as for any scan with
  `end`: one whose check passes in [*p* − *t*, *p* + *M* + *t*] (so the last move onto the foot may
  be shorter than *m*, and the repeats at the foot lie in it), any other in the window of no move or
  a full step. A short last move onto the foot followed by two repeats completes the coverage.
- A scan whose pages are placed by page-order evidence (SEL-L3b) has the same judgement (a forward
  viewport that shows the same page as the one before it repeats it), so the member means the same
  there.
- The two repeats are coverage viewports: they count against `bounds.max_viewports` and `max_ms`
  as any viewport, so an author who writes the member allows for them, or
  `selection_scan_bounds_exceeded` (`scan_bound` `coverage_viewports` or `duration`) comes first,
  as "A scan without an end" says for its own two.
- Nothing new is recorded: the coverage's end evidence stays `end_check` (the check did pass), the
  repeats are in the record's coverage viewports as every coverage viewport is, and a list
  reading's end frame (`ListReadingFrame`, [resource-readings.md](resource-readings.md), "List
  readings") is the frame of the viewport that completed the coverage. `Decide`, `Return`,
  `Confirm` and the tap, and a list reading's rows, follow as for any complete coverage.

A known limit, not solved here: a list that stops responding while it shows a look-alike position
(a frozen application, or an overlay that lets the list show through and takes the moves) passes
both tests. The page check and the guard of every viewport are what stand against it, as for any
scan. The recorder does not write the member ([lab-recording.md](lab-recording.md), "A scrolling
choice: reading the list to its end" is unchanged): a package gains it by hand, and a package that
writes it declares `package` 30 ([component-interfaces.md](component-interfaces.md)). The offline
entries follow the session (section Offline).

**A scan that seeks its page** (Workflow #500 SEEK, since 0.12.110, `package` revision 37). A
select step's scan paged by page-order evidence may write `seek` in its `page_order`:
`{"variable": <name>, "members": [[<the option values page 0 shows>], …]}`, one group per page
check. Admission (`contained_task_select_invalid`, `scan seek …`) holds the variable to one the
package declares, `ordered` with `min_count` and `max_count` 1, every option of it on exactly one
page, every member an entry of the identity feature's dictionary, and the step to no `on_empty` and
no first select of a loop; a list reading takes no `seek`. At `Pin` the step reads the key the
variable ranks first and its page *t* (a run that holds none:
`contained_task_variable_value_missing`). There is no start check and no rewind: the first frame
shows any one page *p* by its page checks, and while *p* ≠ *t* the scan taps `rect` (*p* < *t*)
or `back_rect` (*p* > *t*); each frame of the seek is judged by its guard and its page checks only,
and shows *p* ± 1 that way or *p* again, an absorbed tap. A second absorbed tap in a row is `selection_scan_start_unconfirmed`; no page check,
two, or another page is `selection_scan_alignment_rejected` (stage `select_scan_start`); every tap
is a rewind viewport against `max_reposition_viewports` (`selection_scan_bounds_exceeded`). Page *t*
alone is read, as the one coverage viewport at offset 0, and the record keeps its values: coverage
`early_stopped`, start `start_check` without a tap and `rewind_check` after one, the taps as
`rewind_viewports`. `Decide`, `Return`, `Confirm` and the tap follow as for any scan: the wanted key
absent from page *t* is `selection_not_selected`, an unread instance blocks by rules 2 and 3. A
replay takes the seek's taps, either way, from its next frames. A scan without `seek` is unchanged.

**The drag within the sought page** (`package` revision 42). Page *t* may hold more rows than one
frame shows. Its `seek` may then write `within_page`, a drag of the shape of a drag advance
(`kind: drag`, `from`, `to`, `duration_ms`, `pause_ms?`, `brake?`, `min_content_step_px`,
`max_content_step_px`) that moves the list inside page *t*; the scan's `bounds`, `settle`, `track`
and `max_ms` hold for it too. Admission (`contained_task_select_invalid`, `scan seek
within_page=…`) refuses another `kind` (`not_drag`), a pause of 0 or a brake that does not move or
takes no time (`hold_invalid`), a rectangle outside the frame (`outside_frame`), a finger
displacement above `max_content_step_px` (`finger_beyond_max_step`), and steps outside
1 ≤ `min_content_step_px` ≤ `max_content_step_px` ≤ *b* − *e* or a `min_content_step_px` above
2 × `position_tolerance_px` + 1 (`steps_invalid`: the page has no end check to widen the window
below, so its two parts must join). Written beside `seek` in `page_order` the member is the kernel
reader's unknown member (`contained_task_program_invalid`); written at the scan's top level the
declaration gate refuses it (`resource_declaration_invalid`, `UnknownField` at
`/operations/<i>/select/scan/within_page`). `package check` measures its largest step against the
window of a step (above). The run:

- The first frame of page *t* is read as above. It decides the step only where the scan declares
  `early_stop`, the early stop holds on that frame **and** the frame's own coverage checks pass
  there: its leading spacing, and `Decide`'s coverage checks with the scan stopped at it (no
  position before the readable band that was tracked and not read, the rows before its tracking
  area full, every row close along the cross axis). A frame scrolled a few pixels into the page,
  whose first row lies in `track.area` but out of the band, does not decide. Where it decides
  nothing changes: no drag, and the record is the one the same scan without `within_page` writes.
  An evaluator abort there ends the step as before. A scan without `early_stop` reads the whole page
  first.
- Otherwise that frame leaves the coverage (its captures stay recorded). The drag reversed moves
  up, each a reposition viewport at the stage `select_scan_start`, until two frames in a row repeat
  the one before them: the page's top, the start evidence `rewind_check`. `rewind_viewports` counts
  the flips and these drags together.
- From the top the page is read as a scan reads its list: the top is the start viewport at offset
  0; each drag down is a coverage viewport aligned against the one before it in the window of no
  move or one full step of the drag, [*o* − *τ*, *o* + *τ*] or [*o* + *m* − *τ*, *o* + *M* + *τ*]
  (*o* the offset before it, *τ* `position_tolerance_px`, *m* and *M* the drag's smallest and
  largest steps; never wider, and admission's *m* ≤ 2*τ* + 1 makes the two one interval, so a last
  move onto the page's foot shorter than a step aligns), read, checked for spacing, a gap between
  bands closed by one reversed drag. The page's `start` and `end` checks are evaluated on every
  viewport as on any scan's, and judge nothing here: they judge the list, not the page. The scan
  stops where its early stop holds, the positions it has not seen bounded by page *t*'s group of
  `members` alone, and is then not held to the next rule.
- Where two forward frames in a row repeat the one before them (the page's foot), its trailing
  spacing and `Decide`'s coverage checks are judged, and then every key of page *t*'s group of
  `members` must have been read at some position. Frames that do not move are weak evidence of a
  top or a foot (two drags the list did not take look the same); the page's declared keys all read
  are the positive evidence that it was read whole. A key not read fails
  `selection_scan_end_unconfirmed` (stage `select_scan_end`, `viewport_index` the foot's), as a list
  that stopped without positive evidence of its end; a false top fails so too, its first keys never
  read. The wanted key is one of page *t*'s, so it is read there or the step fails there; a page
  that never shows one of its declared keys fails as well, nothing pressed, and its author corrects
  the group. With every key read the coverage is `complete`, recorded with the end evidence
  `end_check` (no other word exists for it).
- The bounds are the scan's. The two frames at the foot that do not move are coverage viewports and
  count against `max_viewports` as every coverage viewport does (past it
  `selection_scan_bounds_exceeded`, `coverage_viewports`); past `max_ms` the same code with
  `duration`. The flips to page *t*, the drags up to its top and the return's drags share one
  `max_reposition_viewports` (past it the same code, `reposition_viewports`): an author who raises
  it so that a long page can be read raises the bound of the flips with it.
- Every frame after such a drag (up, down, a corrective, a return and F2) is judged by its guard and
  its page left or kept as every frame is, and by its page checks: exactly one passes and it is
  page *t*'s, else `selection_scan_alignment_rejected` (on F2, `reposition_failed` at `confirm`).
  Recognition, the readable band and the alignment's rules are those of every scan: a row out of
  the band is not read until a frame shows it whole, and one position read as two identities fails
  `selection_scan_identity_mismatch`.
- `Decide` follows. On every path the return moves by the drag alone (the frame that decided at
  once needs none), never by a flip or the reposition, in the window of a return of at most
  `max_content_step_px`, each frame counted as a return viewport; `Confirm` reads the chosen
  identity on a fresh F2 and taps its own click box there. Every failure comes before the tap.

A replay takes these drags, either way, from its next frames, and fails
`selection_scan_replay_frame_missing` where they run out. The recorder does not write the member: a
package gains it by hand.

The same scan session reads a list for a `read_list` step (Workflow #428 S168-4,
[resource-readings.md](resource-readings.md), "List readings"), of a page graph or (Workflow #428
S168-LK, since 0.12.78) of a step plan ([linear-steps.md](linear-steps.md), "List reading
steps"): steps 1 and 2 only, with no policy, no early stop, no `Return`, no `Confirm` and no tap.
Its scan failures end the run as here, with the stage `read_list`; a position it could not read is
a miss of the list, not a failure. It stops on the viewport that reads one position more than a list may hold, the miss
`list_rows_exceeded`: the 1025th since S168-LB1a (0.12.55; [v012-register.md](v012-register.md)
§1.309, §1.311), the 257th before it. The scan's own bounds above do not move, so with at most 128
viewports a list reaches 1024 rows only when each advance brings about 8 new positions
([resource-readings.md](resource-readings.md), "Rows").

### Record per path

Workflow #308 SEL-L4b (S0 §3.4). A failure before the decision exists writes no record, as for a
single-frame select. Once the decision exists, exactly one `task.selection_evaluated` precedes
the step's return (a select over a scan confirms no one-frame end), with these members:

| Path | `selection_result` | `confirmation` | `unknown_check.blocking` | `coverage.state` | Task result |
| --- | --- | --- | --- | --- | --- |
| A failure before the decision: start, settle, alignment, gap, spacing, an identity mismatch while scanning (`selection_scan_identity_mismatch`), end (and, Workflow #463 K-c, a scan without an end that stopped moving before its early stop held, `selection_scan_early_stop_unreached`), unread position, bounds, page, guard, geometry, budget, projection | no record | | | | the failure's code |
| A declared record list is unusable at `Pin` | `unknown` | `not_attempted` | `none` | `not_started` | `selection_not_selected` |
| The evaluator aborts in a viewport | `unknown`, no verdicts | `not_attempted` | `none` | `incomplete` | `selection_not_selected` |
| Rule 1 with `on_empty` | `empty` | `not_attempted` | `none` | `complete` | the run ends Completed with the `on_empty` key |
| `empty` without `on_empty`; `ambiguous`; `insufficient` with no unknown instance | verbatim | `not_attempted` | `none` | `complete` | `selection_not_selected` |
| Rule 2 | `empty` or `insufficient` | `not_attempted` | `unknown_instances` | `complete` | `selection_result_blocked` |
| Rule 3 | `selected` | `not_attempted` | `outranked_possible` | `complete` | `selection_result_blocked` |
| `selected`; F2's capture or settle fails (a capture error, `selection_scan_settle_incomplete`, `candidate_sample_page_or_geometry_changed`, the scan's deadline), its page changed, or the guard fails on it | `selected` | `capture_failed`, `page_changed` or `guard_failed` | `none` | `complete` or `early_stopped` | that code |
| `selected`; `Return` fails | `selected` | `reposition_failed {outcome, stage: return}` | `none` | the same | that code |
| `selected`; F2 does not align against the content map | `selected` | `reposition_failed {outcome, stage: confirm}` | `none` | the same | `selection_scan_alignment_rejected` |
| `selected`; F2's identity is absent, Unknown until the timeout, or another ID | `selected` | `identity_unconfirmed {identity_state, observed_identity?, identity_unknown?}` | `none` | the same | `selection_identity_unconfirmed` |
| `selected`; confirmed | `selected` | `identity_matched {candidate_id, frame_id, content_offset_px}` | `none` | the same | the tap, then `expect_after` and `expect_identity` |

The record of a select over a scan carries the projection `actingcommand.candidate-projection.v2`
(register §1.19, SL1): the coverage, the coverage viewports, the rewind and return viewport
counts (`reposition`), the members numbered as at `Decide` (`candidates`), the unknown positions
(`unknown`) and `gated_out {count, identities_sha256}`, where `identities_sha256` is the SHA-256,
as 64 lowercase hexadecimal digits, of the compact JSON array of the gated-out positions'
business IDs in ascending order. Its `unknown_check` is always present (SL3), and an abort keeps
no verdict. `identity_matched` names the selected candidate and F2 with its aligned content
offset; `observed_identity` is present exactly when the state is `different`.
`identity_matched`, `identity_unconfirmed` and `reposition_failed` are used only with v2, and
`matched` and `mismatched` only with v1 (SL2). A failure of the runtime itself after the
decision is recorded, its confirmation naming `selection_confirmation_capture_failed`, only
when the runtime classifies it as fatal, as for a single-frame confirmation; any other returns
without a record.

A single-frame select that declares `on_empty` keeps its v1 record and adds `unknown_check`. Its
paths are those above without `coverage`, and in place of the identity variants it records
`matched` or `mismatched` as before. EMPTY-CONFIRM: where its decision ends the step on its one
frame (the `on_empty` end, a passed-over end, a loop's exit), the records of the frames that
confirm that end follow its record: two in all, three after a frame the step took up, one only
where the end stood unconfirmed ("Confirming a one-frame end" below).

### Ending empty

Workflow #308 SEL-L4b (S0 §1.4). A select step that declares `on_empty` ends the run normally
when rule 1 holds: the evaluator decided `empty` (mode `none_allowed`), the coverage is complete
(for a single-frame select, its frame is the coverage, and since EMPTY-CONFIRM a further frame must
decide the same before the step ends, "Confirming a one-frame end" below), and no instance is
unknown. No further operation runs and no input follows: the step records no tap, no
`task.effect_intent` for it and no `task.effect_completed`. After the step's records, the kernel
records the step's `StepFinished` with `page_label` the step's page as recognized on its last
frame (a scan's last viewport; a single-frame select's confirmation frame, or its own frame when the
end stood unconfirmed) and, for a phased task, `phase` with
`completed: false`, because the step completes no stage. It moves the run to Completed on that
page (a `linear_steps` task, which builds no run state machine, records the same `StepFinished` and
finishes the same way; Workflow #463 K1, [linear-steps.md](linear-steps.md), "Select steps") and
finishes it with `executed_steps` including the step, `final_page` that page and
`selected_scheduling_outcome` the `on_empty` key. The host derives the scheduling disposition
from that last `StepFinished` as for any end: the mapping of the run's effect condition that
lists the page, whose key it checks against the kernel's. Of a select step's results this is the
only normal end in the middle of a stage (with, since Workflow #482 K1-S2, its second key below,
"A second key for a passed-over end"); a judge step ends the run there with every result
(below), and so do the other keyed ends ([resource-declarations.md](resource-declarations.md),
"Per-run operation caps and keyed guard refusals", "Wait steps and wait pages"). An `empty`
decision without `on_empty` still fails. The admission of
`on_empty`, including the route's terminal and the prerequisite and return-home refusal
`select_on_empty`, is in section Declaration.

A judge step (Workflow #428 S168-5b, section Judge step) ends the run on its page the same way,
after its record and with no input, for every result it reaches: a decision with or without
candidates judged worth, a decision with unknown instances, and an `unknown` evaluation. Its end
key is the step's `outcome_key` only for a known decision whose unknown check does not block and
in which no candidate is `unknown_dropped`, and its `unknown_outcome_key` otherwise (section Judge
step, "Which key"); the `unknown_outcome_key` is mapped by a mapping that declares `uncertain`,
as a select step's `passed_over_key` is (section Judge step, "Mapping the two keys").

#### Passing over a name out of the dictionary

Workflow #482 K1-S1 (since 0.12.111). With `"others": "pass_over"`, an actionable candidate whose
name the identity mapping reads, at or above its floor, further than `max_distance +
minimum_margin` from every alias (`CandidateLayout::name_mark`, as a list reading passes over; over
a scan, on every viewport that read it) is passed over. It stays an unknown instance, so an `empty`
decision beside it is blocked as before and never ends on the `on_empty` key (since 0.12.112 a
step may give such an end a second key, the next section); only when the step selects does its
upper bound leave out the chosen key. A single-frame select with `others` applies
these rules as one with `on_empty` does. After the record, one diagnostic row
`selection_passed_over` (info) names the cells (`passed_over_slots` or `passed_over_positions`) and
those the decision did not stand by (`selection_blocking`), never their text. Admission refuses it
(`contained_task_select_invalid`) beside a loop's opening select (`others loop=declared`), a seek
(`others seek=declared`), a layout not `reject` (`others layout=not_reject`), no identity feature
(`others identity=absent`) or one not read as text (`others identity=not_text`), and on a
single-frame layout not `fixed_slots` (`others layout=not_fixed_slots`).

#### A second key for a passed-over end

Workflow #482 K1-S2 (since 0.12.112, `package` revision 39). A step that declares `others` may
give its `on_empty` a second key, `passed_over_key`, and a mapping of `scheduling_outcome` may
declare `"uncertain": true`. The names are neutral examples:

```json
"select": {"layout_id": "layout/tabs", "policy": {"path": "policies/tabs.json"},
           "others": "pass_over",
           "on_empty": {"outcome_key": "tab_absent", "passed_over_key": "tab_absent_unsure"}}
"mappings": [
  {"outcome_key": "bought", "effect": "designated_effect_completed", "terminal_pages": ["result"]},
  {"outcome_key": "tab_absent", "effect": "no_designated_effect", "terminal_pages": ["shop"]},
  {"outcome_key": "tab_absent_unsure", "effect": "no_designated_effect", "terminal_pages": ["shop"],
   "uncertain": true}]
```

- **Which end.** An `empty` decision whose unknown instances are all cells the step passed over
  (each read at or above its floor and, over a scan, marked out of the dictionary on every
  viewport that read it) ends the run normally on the step's page with `passed_over_key`, as an
  `on_empty` end does: no input, the step's `StepFinished` on its page, `selected_scheduling_outcome`
  the key. The record is the one a blocked decision writes (`empty`, `unknown_check.blocking`
  `unknown_instances` and their count, `not_attempted`), and the row `selection_passed_over` names
  the cells as before. One unknown instance that was not passed over (a name read near a key or
  below its floor, a scan's card marked so on one viewport only) keeps the decision blocked,
  `selection_result_blocked`. An `empty` decision with nothing unknown ends with `outcome_key` as
  before, and a step that selects is not changed.
- **Mappings.** A mapping that declares `uncertain` maps only such an end; every other end of the
  task (a target page, an end page, `outcome_key` and every other keyed end) is mapped among the
  mappings without it, by the rules as before. Two mappings overlap
  (`invalid_scheduling_outcome_declaration`, field `mapping_overlap`) only when they have the same
  effect condition, list a page both list, and both or neither declare `uncertain`. An `uncertain`
  mapping declares neither `busy` nor `remedy` (`invalid_scheduling_outcome_declaration`, field
  `uncertain`; a remedy would spend for an end not known to want it). Any effect condition is
  taken.
- **The state rule.** For the step's state (its `from` page and the effect condition the route
  reaches it under), exactly one `uncertain` mapping with that condition lists the page, and its key
  is `passed_over_key`, as exactly one mapping without the member lists it with `outcome_key`
  (`contained_task_outcome_declaration_incomplete` in a page graph, `task_phases_outcome_incomplete`
  in a phased route, `contained_task_linear_invalid` `reason=select_on_empty_terminal` in a
  `linear_steps` task; a `linear_steps` task's `terminal_page_duplicate` counts two mappings of one
  kind only).
- **No orphan.** Admission refuses (`contained_task_outcome_declaration_invalid`) an `uncertain`
  mapping whose key is no select step's `passed_over_key` (detail `uncertain_mapping
  outcome_key=<key> passed_over_key=absent`) or that lists a page that is not the `from` page of
  a step whose `passed_over_key` it is (`uncertain_mapping outcome_key=<key> page=<page>
  passed_over_step=absent`).
- **The host** derives the disposition from the run's last `StepFinished` as for any end, and
  matches the mapping on the run's effect condition, the page and, when the kernel's key is an
  `uncertain` mapping's, among the `uncertain` mappings, every other run among the others; it
  checks the mapping's key against the kernel's. Nothing is added between the kernel and the host.
- **For whoever writes the rule.** A run that ends uncertain is a success, so when the rule runs
  again is its `trigger`'s and its `cooldown_ms`'s: a daily clock's occurrence is served by any
  dispatch admitted at or after it ([scheduling/README.md](scheduling/README.md)), so a rule
  triggered by a daily clock alone does not come back that day after an uncertain end; a rule over
  such a package gives a trigger that can come true again the same day (an interval clock, say),
  with its `cooldown_ms`. `standard-pack adopt` never derives a `feedback_stop` on an uncertain key
  ([standard-pack-authoring.md](standard-pack-authoring.md), "What is derived").
- **Persistence.** No persisted record carries either member; a declaration without them
  serializes byte for byte as before.

#### Confirming a one-frame end

EMPTY-CONFIRM. A single-frame select (one without `scan`) whose decision on its frame F1 would end
the step successfully confirms that end on a further frame F2 before the step ends. The ends are
three: the `on_empty` end, the end on `passed_over_key` (section "A second key for a passed-over
end" above), and the `empty` decision of the step that opens a round of a linear loop, the loop's
exit ([linear-steps.md](linear-steps.md), "A bounded loop"). Two frames decide the same end when
both decide the same one of the three with the same key. A select over a scan reads every viewport,
its first included, on a frame its settle accepted, and confirms no end; a judge step confirms
nothing either (section Judge step). A selected candidate's path is unchanged, frame for frame.

1. F1's decision is recorded at once, as before: `not_attempted`, with its `unknown_check` (and,
   for a step that passes over, its row `selection_passed_over` after it).
2. F2 needs the step's time. Where the step's selection has a sampling budget (the pack declares
   target consensus or the layout consensus), F2 needs the part of the admitted sum a selected
   candidate's confirmation frame takes: one page capture, the projection with its further frames
   and the guard (`C + F·P` and `G`, or `2·G` when the projection adds frames;
   [business-identity-consensus.md](business-identity-consensus.md)). Otherwise only the candidate
   projection compares with the step's deadline, by its own need, where the layout has one (an
   identity or integer feature: the layout's declared worst provider time). When nothing of the
   step's time is left, or less than F2 needs, the end stands on F1 unconfirmed, as before this
   confirmation existed; so does it when a check of the step's time refuses F2
   (`recognition_sample_budget_insufficient`, `recognition_sample_deadline_exceeded`,
   `candidate_sample_budget_insufficient`, `candidate_sample_deadline_exceeded`). The time never
   turns an end into a failure, and admission is unchanged.
3. A layout that declares consensus takes F2 at once, as a selected candidate's confirmation frame
   is taken. Any other first waits for its slots to be still: it takes a frame at once and compares
   each slot's rectangle with the frame before (F1 for the first) by the Runtime's one frame-change
   measure at its default threshold, the default of an input recheck's `still_frames`
   ([color-digest.md](color-digest.md), "Frame change"). While a slot changed by more, it waits one
   capture interval of the control and takes another frame, for at most 1000 ms (a kernel constant;
   no configuration key sets it) and never into the time F2 then takes: what is left of the step's
   time less F2's need above and, where the selection has no sampling budget, F2's own page
   recognition and guard (their declared worst provider times), so that a wait never leaves F2 too
   little time. The frame taken when the slots held still, or when that time is up, is F2. Each
   wait is a page-recognition wait. A frame the wait passes over is captured and recorded as every
   capture is (its `CaptureCompleted`, within the `CapturePage` timing boundary), and only its
   slots are compared: it is not recognized as a page and writes no recognition record. Only F2 is
   recognized.
4. F2 is captured and recognized as a selected candidate's confirmation frame is: it feeds neither
   the stability sampling nor the post-admission OCR, and no reading mark reads it. It must be the
   step's page (`selection_page_changed`, detail `operation=<id> from=<page> observed_page=<page>`),
   the step's guard must pass on it (the guard's own failure otherwise) and the layout is projected
   on it (its own failures otherwise); a projection that takes further frames makes the last of
   them F2, and its guard is judged again there.
5. F2 is decided with F1's fact snapshot, tables and instant, and that decision is recorded as F1's
   was: a second `task.selection_evaluated` of the step.
   - The same end: the step ends there, on F2's page; after a loop's exit the next operation
     decides on F2. For a step that passes over, F2's record has no row `selection_passed_over`
     after it: the end's row is the one after F1's record, written once, so a reader of the rows
     lists each passed-over cell of the step once.
   - A selected candidate, or another of the three ends: F2 is taken up as the step's frame, once,
     its row after its record for a step that passes over. A selected candidate is confirmed on a
     further frame and tapped exactly as on any frame (section Execution). Another end is confirmed
     on a further frame by these same rules, except that a decision there which is neither that end
     nor a failure is recorded (`not_attempted`, with its row for a step that passes over) and then
     fails `selection_decision_mismatch` (`selection_kind` the kind of that frame's decision)
     before any input.
   - A decision that fails (`selection_result_blocked`, `selection_not_selected`): the step fails
     with it, as it would on F1.

The records tell what was confirmed. An end confirmed on F2 holds two records of the step, F1's and
F2's, deciding the same end; one confirmed after a frame the step took up holds three, F1's, the
taken frame's and that of the frame that confirmed (or, with `selection_decision_mismatch`, did not
confirm) the taken frame's end; an end that stood unconfirmed holds F1's alone. No member or kind is
added to the record, so the `ledger` revision is unchanged; a confirmation is attempted only for a
`selected` outcome, as before. A loop's exit is no end of the run, so the step leaves the loop also
when its exit stood unconfirmed (step 2), and the next operation then decides on the frame the exit
was decided on.

### Expected identity

Workflow #308 SEL-L4b (S0 §1.3). `expect_after.expect_identity: {target_id, choice_of}` reads
back what a select step chose. Once the step's destination page (`expect_after.page_id`)
matches, `target_id`, an OCR target on that page, is read on that frame and on every poll at
`expect_after.interval_ms` until a Known reading or `expect_after.timeout_ms`; no input occurs.
The text is mapped through the identity declaration of the step `choice_of` names, with its
entries, normalization, `max_distance`, `minimum_margin` and confidence floor. The business ID
that step chose in this run passes. Another Known ID fails at once, only Unknown readings until
the timeout fail, and a `choice_of` step that chose nothing in this run fails. Each failure is
`selection_identity_mismatch` (execution-kernel, error) at the stage `select_expect_identity`,
with `identity_state` `different`, `unknown` or `no_choice`, `expected_identity` (absent for
`no_choice`) and `observed_identity` (for `different`); the step's `StepFinished` precedes it.
It comes after the tap, so it appears only in the task's terminal outcome; the decision record
is unchanged. There is no retry and no fallback. A target whose evaluation fails ends the run with
`contained_task_recognition_failed`, or, when the vision provider failed or answered invalidly,
with `contained_task_vision_provider_failed` (#469 D4b, since 0.12.63), the evaluation's error as
the detail in both; so on the template path below.

LINEAR-IDENTITY (`package` revision 43; [linear-steps.md](linear-steps.md), "Select steps",
"Reading the choice back"): a `linear_steps` select step may declare its own `expect_identity`,
`choice_of` naming itself, read the same way once its arrival passed on its one destination page
(each poll recognized against that page alone) and compared with what its own tap chose in this
attempt; a mismatch ends the run before any later input and leaves the dialog open. Where the
destination is a confirmation dialog, its name is mapped through the list's one identity
declaration; a name wrapped over two lines mostly reads as unknown and fails the run without the
press; a name cut short reads as unknown or as a shorter known name within the declaration's
distance, so a choice of that shorter name could pass; and a part of a name both the list and the
dialog drop or cut is not caught. A poll whose capture fails (a black picture among them) ends the
run, as on the page graph. The reading is a second piece of evidence, not a guarantee.

Workflow #308 SEL-L4b-T: the template path reads the identity where the destination shows it as
an image. The neutral example below is not a value:

```json
"expect_after": {"page_id": "detail", "timeout_ms": 10000, "interval_ms": 500,
  "expect_identity": {"choice_of": "pick",
    "templates": [{"id": "member.a", "target_id": "page/detail_title_a"},
                  {"id": "member.b", "target_id": "page/detail_title_b"}]}}
```

Each entry is a business ID of the `choice_of` step's identity domain and an existing template
target of the pack; several entries may share an `id` (two images of one identity). On every
frame of the destination page, the first and each poll, every entry's target is evaluated by its
own declaration (threshold, metric, mask, colour check and scales); REC-7's flat-field floor and
mask minimums already held for it at package admission. All entries search one rect, the
destination's identity region. The business IDs of the entries that pass are the frame's
reading: none is `absent`, exactly one is that Known ID, two or more are `unknown`. There is no
margin setting beyond the targets' thresholds. The chosen ID passes; another Known ID fails at
once (`different`); `absent` and `unknown` poll again, and at `expect_after.timeout_ms` the step
fails with the state of the last frame read, `absent` or `unknown`; a `choice_of` step that chose
nothing fails `no_choice`. The code, stage, values, poll loop and boundaries are the text path's,
and the template path applies to a choice of either recognition kind, a single-frame select or a
select over a scan.

### Offline

`package dry-run` evaluates a select step with an empty fact snapshot
(`snapshot:offline:empty` at position 1 of no ledger, instance `offline.simulation`, the
package's game and server) at the instant the Lab process read when the dry run started, and
confirms on the same saved frame. The result carries that instant as `selection_now_unix_ms`,
and the decision fingerprint binds it, only when a select step was evaluated; every other
result and fingerprint is unchanged. The kernel's `dry_run_select` evaluates one select step on
one saved frame with given facts and instant, for the `actinglab select` tool of a later slice.
#411 Lab RP: it takes the instance fact snapshot and the package's run parameters, overlaid on
the snapshot as a run's select step holds them (`session.dispatch.parameter.<name>`; the
declared defaults, or given values in their place; [remedies.md](remedies.md), section 4), and
evaluates the rows of the record lists the evaluated policy declares.

`actinglab replay --package <path> --frames <directory> [--facts <file>]` (Workflow #308
SEL-L6a) replays the whole package over a saved frame sequence, the PNG files of the directory
in file-name order, with the production interpreter. Every capture takes the next frame: a
select step's confirmation frame is the frame after the one it was evaluated on, and every
sample of a multi-frame consensus is a frame of its own. A select step evaluates the snapshot of
`--facts`, the instance answer of the Lab's `facts <instance>` or MCP `ac_facts` read without a
key prefix (`replay_facts_invalid` otherwise), at that answer's `read_at_unix_ms`; without
`--facts` it evaluates the empty offline snapshot at the instant the replay started. The
coordinator's rulings of 12-08: the answer's `snapshot` is the instance's view, read into a
snapshot of the view's alias, server and game (id `snapshot:replay:` and the file's SHA-256, the
offline position 1); a view that binds no server and no game is `replay_facts_invalid`, and the
report `facts` names `instance_alias`. The replay
reports each step's decision record, its inputs, which perform nothing, and the page it reached;
a run that does not complete exits with `replay_run_refused`, its end's outcome in the details.
#411 Lab L6: it also reports the readings and fields the run took. `readings` holds one entry
per frame the run handed to recognition, in hand-off order: `frame`, the frame's position in the
sequence from 1, `readings`, the readings that held (`{reading_id, fact_key, value,
confidence_milli}`, in mark order), and `unresolved`, the marks that gave none (`{reading_id,
fact_key, reading_problem}`). `fields` is the run's fields report (`fields_v1`) as the Runtime
records it, with every field its declaration classifies `personal` redacted (no `raw_text`,
`normalized_text`, `value`, `detail` or `extraction`; `redacted` true). Each is absent when the
run took none.

Since 0.12.206, over a layout that declares `instance_suppress_iou_milli`
([candidate-projection.md](candidate-projection.md), "Generation"), the tools say how many anchor
matches that left out, `suppressed_instances`, 0 among them: a whole `replay` in each single-frame
select step, of the frame the step's decision record was decided on; the kernel's `dry_run_select`
beside its projection; and a scan's replay (`--select`, `--scan`) and dry run in each coverage
viewport. Over any other layout the answers are as before, byte for byte. A scan that failed gives no
viewport; `observe` over the saved frame says what was left out of it.

Workflow #406 T4: `package dry-run` and a whole `replay` draw every box point as a run does, from
the run's seed (`--seed <u64>`, else 0) and the touch keys of the root configuration the Lab
reads, each step from its own action seed, without a landing history
([resource-declarations.md](resource-declarations.md), "The Lab's draw"). The dry run's
`would_click` and each replayed effect carry `sampling`, the draw's evidence as the ledger records
it, when the click drew a box point, and the result carries `seed` when a click drew from it; a
replay given the reported seed draws every point again. A decision or effect without a drawn
point serializes as before. A scan replay (`--select`, `--scan`) does not read `--seed`, and
refuses it (`validation_failed`, `argument_problem` `conflicting`).

REPLAY-BIND: `package dry-run` and a whole `replay` bind every frame they capture, as a Runtime
binds the frame it committed, so a select over a scan writes its decision record (each coverage
viewport and the confirmation frame name their frame) and goes on to its tap. A run's `n`-th
capture, a repeated confirmation frame included, is the frame `frame_` followed by sixteen zeros
and `n` in sixteen hexadecimal digits: `n` is the dry run's `capture_count` and the replay's
`frames_read` once that capture is counted, the `frame` of the replay's `readings` for it. No
Runtime issues such an identity, the same input always answers the same ones, and they appear
only in the command's own answer, neither command writing a ledger. As on a Runtime, a frame of
another size than the first among one observation's samples is a changed geometry
(`recognition_sample_geometry_changed`, `candidate_sample_page_or_geometry_changed`); the
unbound frames of before were never compared so. The scan replay (`--select`, `--scan`) binds
nothing and answers each viewport's `frame_id` null as before. A whole replay's refused end carries,
beside its outcome, the kernel's detail text of the failure (`end.detail`), as the dry run's refused
decision carries `detail`; it is absent when the failure gave none.

REPLAY-CLOCK: `package dry-run` sleeps through none of its waits: each passes at once and moves the
run's clock on by its full declared length, while the time recognition takes counts as it passes,
so every limit falls where it would on a device. A whole `replay` keeps time the same way, and a
time its answer reports, such as an outcome's `remaining_ms`, is read on that clock, every declared
wait counted in full.

EMPTY-CONFIRM: a whole `replay` takes the frame that confirms a single-frame select's one-frame end
(section Ending empty, "Confirming a one-frame end") from the sequence, as it takes every capture.
A sequence holds one frame more than before right after the frame such a step decided on, and one
more for each further capture while the step's slots change between saved frames (its waits pass
at once). Where the run ends on that end, the frame is the sequence's last, and without it the
replay ends `offline_fixture_exhausted`, as for any frame. A loop's exit does not end the run: its
confirmation frame sits in the middle of the sequence, before the frames of the operations after
the loop. A sequence saved before this confirmation existed has the next operation's first frame
there (a page after the loop, say), which the replay takes as the confirmation frame: it then ends
`selection_page_changed` (or decides on that frame), not `offline_fixture_exhausted`, though the
package itself is unchanged; such a sequence needs the frame inserted, or a new recording.
`package dry-run` confirms such an end on the same saved frame, as it confirms a selected
candidate, so it needs no further frame.

`actinglab replay --package <path> --frames <directory> --select <operation> --scan <file>
[--facts <file>]` (Workflow #308 SEL-L6b) replays the scan of the select step `<operation>`
through the kernel's own scan path (`dry_run_scan`) instead of the whole package. The frames are
the step's dispatched frame and then every capture its scan took, in order, as a forward run
records them; the scan's inputs perform nothing. `--scan` is the step's scan declaration (S0
§2.1), read from the file. Since SEL-L4b a package declares a step's `scan` itself (section
Declaration), and the replay still takes the declaration `--scan` gives; the session's own
checks apply to it, while the static checks of a package's admission (section Declaration) are
not run on it. Workflow #463 K-c: one of them refuses a declaration with neither `end` nor
`early_stop`, which could only fail and which no package can carry
(`contained_task_select_invalid`, `scan end=absent early_stop=absent`). The replay never runs
`Return` or `Confirm` (section Select over a scan). The scan's policy evaluates the facts a whole replay gives a select step, checked as the step checks them
(`selection_state_unavailable`, `selection_fact_context_mismatch`), with the rows of the record
lists the step's policy declares. The result is `mode` `offline_scan_replay`, the package,
task and operation, `end` and `scan`: its coverage, start evidence, coverage viewports, members,
unknown and gated-out positions, and the evaluator's decision when it ended the scan. A scan
that covers its list (`end.status` `covered`, coverage `complete` or `early_stopped`) exits 0;
one the evaluator ended before its coverage (`aborted`) or that failed (`failed`, its outcome in
`end.outcome`) exits with `replay_scan_refused`. A move the sequence holds no frame for (a
corrective, a rewind, a capture after the last frame) fails
`selection_scan_replay_frame_missing`; it never passes.

#411 Lab RP: the scan's snapshot also holds the package's run parameters, as a run's select step
holds them ([remedies.md](remedies.md), section 4): `session.dispatch.parameter.<name>` for
every parameter the package declares, with its declared default, observed at the replay's
instant, added before the snapshot is checked. `--parameter <name>=<value>`, repeatable with one
flag per distinct name, replaces that parameter's default, as a dispatch's chosen value does.
Every refusal is `validation_failed` (exit 2) with the details `{argument: "--parameter",
argument_problem, arguments: [{argument, argument_problem}]}`, never an ignored flag: before
anything is read, a flag without its value is `value_missing`, a value that is not
`<name>=<value>` `not_recognised`, a name given twice `repeated`, and `--parameter` without
`--select` (a whole replay, which reads the declared defaults) `conflicting`; once the package is
admitted and before any frame is read, a name the package does not declare (any name, on a
package that declares none) or a value that is not one of its declared options is
`not_recognised`. A package that declares no parameter replays exactly as before.

Workflow #463 K-R3a: the kernel's `dry_run_scan_decide` dry-runs a select over a scan as far as
its decision, for the Lab's self-test of a recorded scan select. It takes the step's own admitted
`scan` (a step that declares none: `contained_task_select_invalid`), the frames as `dry_run_scan`
takes them, and the snapshot, instant and run parameters as `dry_run_select` takes them, with no
shared table. Without a target consensus a capture takes one frame and a viewport settles once two
captures agree (their anchors in the core of `track.area` pair one to one, each pair within
`position_tolerance_px` on both axes, in whatever order they lie), so a forward run of viewports
v0 … vn is the frames v0, v0, v1, v1, …, vn, vn. The
session runs as a run's does to its coverage checks, then `Decide` (section Select over a scan)
decides as the step does: the evaluator's abort, or the members evaluated once, and the
unknown-instance rules. The result holds the session's account as `dry_run_scan` gives it, the
decision, the unknown-instance check as the step's record carries it, and the chosen member when
the decision selected one candidate and nothing blocks it (a selected candidate the scan holds no
member for is `selection_evaluation_failed`, never a missing choice); nothing returns, confirms or
is pressed, and a failure before the decision is the error. A draft policy in place of the sealed
one is checked as `dry_run_select` checks one and then by every admission rule of a scan step that
reads its policy, in admission's order: its last tie-break key `candidate_id lowest_first`, the
mode `none_allowed` where the step declares `on_empty`, and the upper bound's inputs; else
`contained_task_select_invalid` with the admission's detail. Workflow #463 K-c: the session and
`Decide` are the run's own, so a scan without an end answers here what it answers in a run (section
Select over a scan, "A scan without an end"): a decision once its early stop held, else the error
`selection_scan_early_stop_unreached` with the run's stage and viewport. Workflow #503 LIST-C
(since 0.12.97): so does a scan whose end requires the list to be stationary (section Select over a
scan, "An end that must also be stationary"): on saved frames that end with the two repeats at the
foot it decides as the run does; on frames that end at the first viewport whose end check passes
(as a recording that stopped there, or a run without the member, saved them) the session asks for
its next move's frame, and the dry run answers what a run's next move would have found out, that
the list had not yet been seen to stop: `selection_scan_replay_frame_missing`, the error of every
dry run whose frames run out.

Workflow #428 S168-LK (since 0.12.78): `dry_run_list_reading` dry-runs a `read_list` step's scan
over the same frames, with the run's own session and rows, and answers the list whole or its miss
with the coverage viewports ([resource-readings.md](resource-readings.md), "Offline"); the select
dry runs above refuse a step that is no select step, as before.

## Judge step

Workflow #428 S168-5b, written ahead of its code by S168-0 and corrected by its fixes
([v012-register.md](v012-register.md) §1.291). A judge step evaluates the candidates one frame
shows with a selection policy, records the decision, and ends the run with one of two keys its
package declares. It performs no input. Its decision is advice kept in the ledger: no Runtime
component acts on it. **Status:** until S168-5b a package that declares one is refused
(`UnknownField` at `/operations/<i>/judge`).

### Declaration

The names are neutral examples:

```json
{"id": "judge_choices", "from": "choice_page", "to": "choice_page",
 "judge": {"layout_id": "layout/choices", "policy": {"path": "policies/choices.json"},
           "outcome_key": "choices_judged", "unknown_outcome_key": "choices_unknown"}}
```

| Rule | Refusal |
| --- | --- |
| `judge` is an effect: exactly one of `click`, `application`, `select`, `wait`, `read_list` and `judge`; task schema `0.9` only; a page-graph task | an older schema: `UnconsumedField` at `/operations/<i>/judge`; `linear_steps`: `contained_task_linear_invalid`, `reason=judge` |
| `judge` holds `layout_id`, `policy`, `outcome_key` and `unknown_outcome_key`, all four required: `layout_id`, `outcome_key` and `unknown_outcome_key` strings, `policy` the object `{path}` with `path` a string, a safe task-local `policies/<name>.json` | `MissingField`, `InvalidType` or `UnknownField` at the member; a `path` outside `policies/<name>.json`: `InvalidValue` at `…/judge/policy/path` |
| `outcome_key` and `unknown_outcome_key` are distinct | `judge keys=equal` |
| `to` is the `from` page | `judge to=not_from` |
| `layout_id` names a `fixed_slots` layout the task declares on the `from` page, whose `unknown_identity` is `reject`: one frame shows every candidate it can hold. A list that scrolls is read by a list reading, never judged on one frame, and a judge declares no `scan` | `judge layout=not_fixed_slots`, `judge scan=declared` |
| The document passes every check of a select step's (the 512 KiB limit, decode, canonical form, `validate`, `applies_to.candidate_layout_id`, `fields`), with `selection.mode` `none_allowed` and `required_count` at least the layout's slot count (so at most 64 are chosen). Its `required_count` above 1 does not make the step a multi select | `contained_task_select_policy_missing`, `_invalid`, `_mismatch`; `judge mode=not_none_allowed`, `judge required_count=below_slots` |
| The admission rules of a step that declares `on_empty` apply to a judge step, each as written today in section Select step, "Declaration": the task's post-admission OCR is no comparison (a run would otherwise have two sources for its key; the paragraph "A step that declares `on_empty` is admitted only when…", today `TaskProgram::validate_on_empty_post_admission`); when the task declares `post_admission_fields`, their `page_ids` include the step's `from` page (the same paragraph and function); and every field the policy reads has a domain the layout gives it (the paragraph "For a step that declares `scan` or `on_empty`…", today `bound_inputs` in `prepare_select_steps`), which the upper bound of step 4 of section "Execution of a judge step" is computed with | `judge post_admission_ocr=comparison`, `judge post_admission_fields=from_page_absent`, `upper_bound <detail>` (the details of the `on_empty` rules, with `judge` in place of `on_empty`) |
| The task declares `scheduling_outcome`, and the step's state is mapped for both keys: exactly one mapping with that state's effect condition and without `uncertain` lists the `from` page, with key `outcome_key`, and exactly one with `uncertain` lists it, with key `unknown_outcome_key` (section "Mapping the two keys"; [README.md](README.md), phases; the outcome coverage check of a task without phases) | `contained_task_outcome_declaration_incomplete`, `task_phases_outcome_incomplete` |
| No member an input uses, and every other member of the operation as the table "Members of a judge step" below says | as that table says; mostly `judge <member>=declared` |
| The step is a terminal: the static walk ends there (paragraph "The static walks" below). It is neither the designated operation nor a member of a designated effect set, since it has no effect | `judge designated=declared` |
| A package with a judge step is no prerequisite or return-home layer, as a package with an `on_empty` step is not: an early end on the step's page would leave the dependent package short of its entry page | `contained_task_prerequisite_incompatible`, `reason=judge_end` |

The declaration gate refuses the structure with `resource_declaration_invalid` at the pointer;
the parser and Runtime admission refuse the rest before any run, the step rules with
`contained_task_select_invalid` and the detail token shown.

**Members of a judge step.** Every member the task schema lets an operation carry (the operation
members of the declaration gate, `DeclarationValidator::operation` in
`crates/pack-containment/src/source/declarations.rs`, with the effects of S168-4 and S168-5b)
either applies to a judge step with its existing meaning or is refused, as follows. A member that
only concerns an input, its confirmation, a retry or recovery of it, or a repeat of the step is
refused: a judge has none of them. Admission checks these members of a judge step before the
common operation checks, as it checks a wait step's members (`TaskProgram::validate_wait_steps`;
[resource-declarations.md](resource-declarations.md), "Wait steps and wait pages"), so a refused
member gives the refusal shown, the first one in this order:

| Member | On a judge step | Refusal |
| --- | --- | --- |
| `id` | applies: the operation's id | as for every operation |
| `from` | applies: the step's page, which is the page of its layout, so never `any` | a layout on another page: `contained_task_select_invalid`, as for a select step |
| `to` | required: the `from` page | `judge to=not_from` |
| `judge` | the effect (the table above) | the table above |
| `click`, `application`, `select`, `wait`, `read_list` | refused: exactly one effect | the first row of the table above |
| `when` | applies with its meaning ([resource-declarations.md](resource-declarations.md), "Task schema `0.9` candidate operations"): judged on the frame the step would start on; a judge whose `when` does not hold is withdrawn, writes no record, ends nothing, and the page's next candidate is taken | as for every operation |
| `retryable` | `false` or absent: a judge's failures end the run on its first attempt, with neither retry nor recovery, as a single-frame select's do | `true`: `judge retryable=declared` |
| `guard`, `unguarded_trusted_coordinate`, `verify_template`, `expect_after`, `post_delay_ms`, `input_recheck`, `observation_window`, `on_guard_refused` | refused: a guard and its source form, a confirmation, a wait after an input, a recheck of an input, a window after a confirmation, a guard refusal; a judge has no input to guard or confirm | `judge <member>=declared` |
| `max_attempts`, `retry_interval_ms`, `on_error` | refused: a judge is never retried and never recovers within the run | `judge <member>=declared` |
| `max_runs`, `on_max_runs` | refused: a judge ends the run the first time it runs, so a per-run cap is never reached | `judge <member>=declared` |
| `pre_delay_ms`, `pre_wait_freezes_ms`, `post_wait_freezes_ms` | refused: timings around an input, which the kernel does not read and a judge has no use for | `judge <member>=declared` |
| `transition`, `optional` | refused: `linear_steps` members, and a judge runs in a page graph | `judge <member>=declared` |
| `threshold`, `method`, `mask`, `maskRange`, `rect_move`, `maa_task`, `maa_task_id` | refused by the gate's existing rule: only beside `verify_template`, which a judge refuses | `UnconsumedField` at the member |
| `destructive` | refused, as on every operation | `UnconsumedField` at the member |
| `purpose`, `provenance`, `verified_live`, `effect` (the string member, not an effect), `timeout_ms`, `consumes`, `produces` | apply with their existing meaning: the gate checks their types and the kernel reads none of them; `purpose`, `consumes` and `produces` go to the step's primitive as for every operation (section "Derived documents of a judge step" below) | as for every operation |

**The static walks.** What they do today, read in the code on main `7910349a`: no rule refuses a
judge step as an end in the middle of a stage, because no walk knows the step; the declaration
gate refuses `judge` itself first (`UnknownField`, Status above). Were a judge step handed to
them unchanged, the phased route's walk, `validate_phased_route_from`
(`crates/actingcommand-contract/src/taskflow.rs`), would take it as an ordinary operation of its
stage: no keyed end (`TaskPhaseOperation::keyed_ends` knows `on_empty`, a keyed `on_max_runs`, a
keyed `on_guard_refused` and a wait step's `on_timeout`), and one destination, its `to`, which is
its `from`. That destination leads back to the state the walk is in, so the path adds nothing
there: the judge's end is no terminal, its two mappings are not checked, and a route whose only
end is a judge step is refused `task_phases_unreachable` (no terminal); where the page is a
target or an end page of the stage, the destination would even count as the stage's advance or
an end page. The page graph's coverage check, `validate_scheduling_outcome_coverage`
(`crates/execution-kernel/src/contained_task.rs`), likewise takes it as an edge to its own page.
S168-5b changes them:

- `TaskPhaseOperation` carries the judge's two keys; its two builders fill them,
  `validate_phases_bundle` (`crates/pack-containment/src/source/mod.rs`) and
  `TaskProgram::phase_operations` (`crates/execution-kernel/src/contained_task.rs`).
- `validate_phased_route_from` takes a judge step's state as a terminal under the state rule of
  "Mapping the two keys" (`task_phases_outcome_incomplete` otherwise), counts it as a terminal,
  and follows no destination of it: the run ends there. A judge that declares `when` may be
  withdrawn, so the page's next candidate is followed too, as after every such candidate.
- `validate_scheduling_outcome_coverage` does the same in a page graph
  (`contained_task_outcome_declaration_incomplete`).
- The judge's `outcome_key` and every other terminal are mapped among the mappings without
  `uncertain`, its `unknown_outcome_key` among those with it ("Which ends"). Each mapping count of
  one (`keyed_terminal_holds`, `end_page_terminal` and the last stage's target check in
  `validate_phased_route_from`; the coverage check's terminal count and `keyed_end_coverage`)
  already counts by `uncertain` since Workflow #482 K1-S2 (section Ending empty, "A second key for
  a passed-over end"): the judge's `unknown_outcome_key` is one more uncertain keyed end there, as
  a select step's `passed_over_key` is.

### Execution of a judge step

One judge step runs, with no input:

1. Its frame F1, the dispatched frame recognized as its `from` page, is projected with the
   layout: P1 (as section Execution, step 1).
2. The host supplies the instance fact snapshot, with the record lists the document declares and
   the run's parameters, and the evaluation instant, as for a select step (section Execution,
   step 2). The tables are the run's (section Tables).
3. The policy is evaluated over P1's actionable candidates (section Execution, step 3).
4. The unknown instances are counted as for a single-frame select that declares `on_empty`: the
   actionable candidates the kernel keeps from the evaluator (an unresolved consensus feature,
   an identity feature that read no identity; out of the dictionary counts as unknown) and those
   the evaluator drops as unknown, with their upper bound computed as there. A static table drop
   is no unknown instance here either, as there (section Tables, "Dropped by the table"): the
   record's unknown check does not count it. For the judge's key it still counts as a candidate
   that could not be judged ("Which key" below). When the evaluation is `unknown` there is no
   verdict and nothing the evaluator dropped: the check still counts the slots the kernel kept
   from the evaluator, with their upper bound, as a select over a scan counts its unknown
   positions when the evaluator aborts (section Select over a scan: "nothing blocks it"), and it
   never blocks: `blocking` is `none` whatever their count. The run then ends with
   `unknown_outcome_key` because of the evaluation, not because of the check.
5. The decision is recorded once, as `task.selection_evaluated` (section Records), with the
   confirmation `judge_only` and `unknown_check`.
6. The kernel records the step's `StepFinished` with `page_label` its page as recognized on F1
   (for a phased task, `phase` with `completed: false`), moves the run to Completed on that page
   and finishes it with `executed_steps` including the step, `final_page` that page and
   `selected_scheduling_outcome` the step's `outcome_key` or its `unknown_outcome_key`, as the
   table below says. The host derives the disposition from that last `StepFinished` as for any
   end, with the mapping of section "Mapping the two keys".

No confirmation frame is captured, no guard is judged, no point is sampled, and no
`task.effect_intent`, input or `task.effect_completed` belongs to the step.

**Which key.** The run ends with `outcome_key` only when all three hold:

- the evaluation is known (not `unknown`);
- the record's unknown check does not block (no unknown instance);
- no candidate of the layout was dropped because a read was Unknown: a table read with no row
  for the key, a null cell with no fallback, an unusable list, a list maximum that is Unknown
  ([selection-policy.md](selection-policy.md), "Table maximum over a list"). In the record's
  words, no candidate is `unknown_dropped`.

Otherwise it ends with `unknown_outcome_key`. A static table drop is such a drop: it is not an
unknown instance and the unknown check does not count it (step 4), and it still makes the run end
with `unknown_outcome_key`. A candidate that a gate decides against on a known value (the class
gate's `absent`, a comparison whose operands are known) is a known decision, `gate_rejected`, and
does not count.

**A list maximum read as a lower bound** (Workflow #428 S168-LB1b, amending this planned text:
the read since 0.12.55, [v012-register.md](v012-register.md) §1.312; this paragraph not built
yet: S168-5b, not on main when S168-LB1b was built, builds it; §1.309; the coordinator's ruling
8 of 11-11, not Alice's words; [selection-policy.md](selection-policy.md), "Lower bound of a list
maximum"). A
reference that opts in and reads "at least L" is no Unknown read. A comparison the bound settles
is a known verdict, `ranked` or `gate_rejected`, and does not count against `outcome_key`: the
judgment is `judged`. A comparison the bound does not settle is Unknown: its candidate is
`unknown_dropped` under `drop_candidate`, or the evaluation `unknown` under `abort_evaluation`,
and the run ends with `unknown_outcome_key`: the judgment is `unknown`. A score taken at L is a
`ranked` verdict, `judged`; the record carries the bound in the read's
`selection_table_list_max` (`bound` `at_least`, `lower_bound`, `lower_bound_identity`,
`unknown_count`) and in the decision's `selection_decided_on_lower_bound`. The record gains no
member and its unknown reasons no word (an unsettled comparison reads `lookup_miss`), so the
judge's `ledger` row does not move for it. Whichever of S168-LB1b and S168-5b merges second
builds this paragraph.

**Every result ends the run Completed, with one of the two keys:**

| Result | The record | The run |
| --- | --- | --- |
| A decision, `selected` (candidates judged worth) or `empty` (none), in which every candidate was judged: the evaluation is known, the record's unknown check does not block, and no candidate is `unknown_dropped` (each is `ranked` or `gate_rejected`) | verbatim; `unknown_check.blocking` `none` | Completed with `outcome_key` |
| The same with candidates that could not be judged, the named gap: unknown instances (the unknown check blocks), or a candidate `unknown_dropped`, a static table drop included (the check does not block on that alone) | verbatim, with every verdict it has; `blocking` `unknown_instances` and `unknown_instances` their count when there are unknown instances, else `blocking` `none` | Completed with `unknown_outcome_key` |
| `unknown`: the evaluator ended the evaluation (an unusable record list, an `abort_evaluation` rule) | `unknown`, no verdict, its reason and rule; `unknown_check.blocking` `none`, `unknown_instances` the slots the kernel kept from the evaluator (step 4) | Completed with `unknown_outcome_key` |

Neither end makes any input, and the record is the same whichever key ends the run. The run's
scheduling outcome tells a judgment from "could not judge": `outcome_key` for a judgment of every
candidate, `unknown_outcome_key` otherwise, so that a catalog can tell the two apart,
for example to run the judge again. The record tells the rest apart: the decision's
own `outcome_key`, the string the document's `applies_to.outcome_keys` declares for its outcome,
and `unknown_check`. Each verdict tells one candidate apart: `ranked` and chosen (judged worth),
`gate_rejected` (not worth; the gate that decided names why), `unknown_dropped` (could not be
judged; its reason).

**Failures before the decision** end the run with their code and write no record, as for a
single-frame select (section Execution): F1 not projected (`candidate_projection_budget_exceeded`,
`candidate_feature_failed`, `candidate_feature_provider_missing`,
`invalid_candidate_projection`), `selection_state_unavailable`,
`selection_fact_context_mismatch`, `selection_evaluation_failed`, and a record too large or
invalid (`selection_record_too_large`). None of them follows an input: there is none.

### Mapping the two keys

The keyed-terminal rule ([README.md](README.md), phases;
[resource-declarations.md](resource-declarations.md), "Per-run operation caps and keyed guard
refusals") maps one page under one effect condition to exactly one mapping, and the host derives
a run's key from the mapping of the run's effect condition that lists its final page (section
Ending empty). That is how an `on_empty` key is mapped. A judge's two keys end on the same page
under the same effect condition, so that means alone cannot tell them apart. A judge step uses the
member a select step's second key uses (Workflow #482 K1-S2, since 0.12.112; section Ending empty,
"A second key for a passed-over end"): its `unknown_outcome_key` is mapped by a mapping that
declares `"uncertain": true`, its `outcome_key` by one without it. The names are neutral examples:

```json
"mappings": [
  {"outcome_key": "choices_judged", "effect": "no_designated_effect",
   "terminal_pages": ["choice_page"]},
  {"outcome_key": "choices_unknown", "effect": "no_designated_effect",
   "terminal_pages": ["choice_page"], "uncertain": true}
]
```

| Mapping | The end it maps |
| --- | --- |
| without `uncertain` | a judge step's end with its `outcome_key`: a known evaluation, an unknown check that does not block, and no candidate `unknown_dropped` |
| `uncertain` | a judge step's end with its `unknown_outcome_key`: an `unknown` evaluation, unknown instances, or a candidate `unknown_dropped` (section "Execution of a judge step", "Which key") |

- **Which ends.** A mapping with `uncertain` maps only an uncertain end, a judge step's
  `unknown_outcome_key` or a select step's `passed_over_key`, on the pages it lists. The judge's
  `outcome_key` and every other end of the task are mapped among the mappings without it, by the
  rules as before; so the one mapping without it that lists a judge step's page under a condition
  maps the judge's `outcome_key` there.
- **Overlap.** `SchedulingOutcomeDeclaration::validate`
  (`crates/actingcommand-contract/src/event/payload.rs`) refuses two mappings that have the same
  effect condition, list a page both list, and both or neither declare `uncertain`
  (`invalid_scheduling_outcome_declaration`, field `mapping_overlap`), since Workflow #482 K1-S2.
  The two mappings of the example above, one of each kind, are admitted.
- **The state rule.** For a judge step's state (its `from` page and the effect condition the walk
  reaches it under), exactly one mapping with that condition and without `uncertain` lists the
  page, and its key is the step's `outcome_key`; exactly one mapping with that condition and
  `uncertain` lists it, and its key is the step's `unknown_outcome_key`. A judge state reachable
  under both effect conditions would need two mappings with one key, which unique keys forbid, so
  it is refused.
- **The host** derives the disposition from the run's last `StepFinished` as for any end, and
  matches the mapping on the run's effect condition, the page and, when the kernel's key is an
  `uncertain` mapping's (the judge's `unknown_outcome_key`), among the `uncertain` mappings, every
  other run among the others; it checks the mapping's key against the kernel's. This is the host
  of Workflow #482 K1-S2, unchanged by the judge step.
- **Persistence.** No persisted record carries the member. A mapping without it serializes byte
  for byte as before. The member is `package` revision 39's (Workflow #482 K1-S2); the judge step
  joins its own revision ([component-interfaces.md](component-interfaces.md), "Planned: Workflow
  #428 168").

| Rule | Refusal |
| --- | --- |
| `uncertain` is a boolean, never beside `busy` or `remedy` (Workflow #482 K1-S2) | the source parser: `resource_declaration_invalid`, `InvalidType` at `…/uncertain`; `invalid_scheduling_outcome_declaration`, field `uncertain` (the source parser: `InvalidValue` at the declaration) |
| every `uncertain` mapping's key is a judge step's `unknown_outcome_key` or a select step's `passed_over_key`, and every page it lists is the `from` page of such a step of that key | Runtime admission: `contained_task_outcome_declaration_invalid` (Workflow #482 K1-S2 checks a select step's key, detail `uncertain_mapping …`; S168-5b adds the judge step's) |
| no two mappings overlap: the same effect condition, a page both list, and both or neither `uncertain` (bullet "Overlap" above) | `invalid_scheduling_outcome_declaration`, field `mapping_overlap` |
| the state rule above | `contained_task_outcome_declaration_incomplete` in a page graph, `task_phases_outcome_incomplete` in a phased route |

### No input, and how that is enforced

Three layers, each sufficient on its own:

1. **Declaration.** The effect excludes every other effect and every member an input uses, and
   its layout is `fixed_slots` without a scan, so nothing moves on the page. The declaration
   gate, the parser and admission refuse anything else before any run.
2. **Kernel.** The judge path is a function of the projection, the snapshot, the instant, the
   tables and the document that returns the step's end; it is not handed the run's input port or
   the step's action seed, so it cannot sample a point or send an input. The run is Completed
   after it, so no later operation runs.
3. **Host.** The host accepts no `task.effect_intent` and no input for a judge step's action: one
   would end the run with `contained_task_judge_input_refused` (runtime-host, error) before the
   input reaches the device. It ends that run only, never the Runtime or another instance.

So a judge step that ran is followed in the ledger by no `task.effect_intent`, input or
`task.effect_completed` of its action. The tests of [v012-register.md](v012-register.md) §1.291
pin all three layers.

### Derived documents of a judge step

As section "Derived documents" says for a select step, with the judge's own effect:

- **Navigation edge and page operation:** none. A judge step makes no tap and its `to` is its
  `from`, so the source build skips it as it skips a select or wait step, and no route passes
  one.
- **Primitive:** the shape of a click primitive with `click: null` and `guard: null` (it declares
  no guard), with `purpose`, `consumes` and `produces` as for every operation, and the `judge`
  object added as declared, as a select step's primitive adds `select`. The primitives stay at
  schema `0.6`.
- **Sealed task** (`canonical_task`): keeps `judge` as declared; no click and no guard are
  inferred.
- **Operation index:** unchanged.
- **`task.effect_completed`:** none, and no `task.effect_intent` (section "Execution of a judge
  step").

### Account data and offline

The verdicts and the list maxima a judge reads depend on what the instance holds: they are
account data, written to the ledger only, and no Runtime path writes them anywhere else.
`actinglab replay` runs a judge step with the production interpreter and reports its record;
`package dry-run` evaluates it with the empty offline snapshot, as it evaluates a select step
(section Offline), and confirms nothing.

## Records

### `task.selection_evaluated`

A select step records its decision in the task ledger as the event
`task.selection_evaluated` (family `task`), carrying the task fact

```json
{"kind": "selection_evaluated", "step_index": 3, "operation_label": "choose_slot",
 "selection": { … }}
```

Each select attempt that reaches a decision appends exactly one. A single select appends it
before any input and before any failure return (section Select step). EMPTY-CONFIRM: a
single-frame select whose decision ends the step on one frame appends one more for the frame that
confirms that end, and a frame it takes up appends its own, as does the frame that then fails
`selection_decision_mismatch` (section Ending empty, "Confirming a one-frame end"). A multi
select (section Multi select below) appends it once, when its tap sequence ends, at its first failure or where
it stops, before the step's `task.effect_completed`; a decision with nothing to tap is appended
after the decision, as for a single select. The host appends it linked to the step's action and
to the last frame the attempt read. A judge step (Workflow #428 S168-5b, section Judge step)
appends exactly one as well, linked to its action and to F1, before its `StepFinished`. A
package without a select or judge step never produces the event.

The record has the shape of a `policy.*` decision: identity hashes and a complete breakdown.

| Field | Meaning |
| --- | --- |
| `layout_id`, `page_id` | The evaluated layout and its page; equal to the projection's. |
| `projection` | The full core candidate projection of the step's frame ([candidate-projection.md](candidate-projection.md)), including its `candidate_set_sha256`. |
| `policy.path` | The package-relative path of the policy document the step declares, `operations/<task>/<declared path>` below the resource root. |
| `policy.policy_sha256` | The evaluator's canonical document identity, `sha256:<hex>`. |
| `policy.policy_id` | The document's `policy_id`. |
| `fact_snapshot_id`, `input_ledger_position` | The instance fact snapshot the evaluation read and its ledger position. |
| `now_unix_ms` | The instant the host supplied to the evaluation. |
| `input_sha256` | The evaluator's canonical identity of candidates, facts and instant, `sha256:<hex>`. |
| `outcome`, `outcome_key`, `selected[]` | The decision, its resource-declared key and the chosen candidate IDs. |
| `verdicts[]` | One breakdown per evaluated candidate: status, score, rank, gates, terms, reasons. |
| `reasons[]` | The decision's reason chain, each reason's outcome (`code`, `category`, `values`; Workflow #378 A2-P). |
| `confirmation` | How the confirmation frame compared, below. |

`confirmation` is one of

| `kind` | When |
| --- | --- |
| `not_attempted` | The outcome is not `selected`. |
| `matched` `{candidate_set_sha256}` | The confirmation frame's candidate set hashes like the evaluated one. |
| `mismatched` `{candidate_set_sha256}` | It hashes differently; no input follows. |
| `decision_matched` `{candidate_set_sha256, decision_sha256}` | A step with `confirm: "decision"` (ledger revision 4, register §1.153 LR-1; written since §1.166): the confirmation frame's decision hashes like the evaluated decision. `candidate_set_sha256` is the confirmation frame's own and may differ from the evaluated projection's; `decision_sha256` is its decision hash (section Confirming by the decision). |
| `decision_mismatched` `{candidate_set_sha256, decision_sha256}` | As `decision_matched`, but the confirmation frame's decision hashes differently; no input follows. |
| `tracked` `{candidate_set_sha256, decision_sha256, shift_px}` | A step with `confirm: "track"` (ledger revision 7, Workflow #404 FS-3, register §1.284): the confirmation frame's decision selected one candidate whose anchor match origin lies `shift_px` (0..=`track_px`, so at most 64) from the evaluated choice's; the tap goes into that candidate's click box on the confirmation frame. `candidate_set_sha256` and `decision_sha256` are the confirmation frame's own (section Confirming by tracking). |
| `track_lost` `{candidate_set_sha256, decision_sha256, shift_px?}` | As `tracked`, but the confirmation frame's decision selected nobody (`shift_px` absent) or a candidate farther than `track_px` (`shift_px` its shift); no input follows. |
| `page_changed` | The confirmation frame is not the step's page. |
| `guard_failed` `{code}` | The step's guard failed on the confirmation frame. |
| `capture_failed` `{code}` | The confirmation frame could not be captured. |
| `judge_only` | A judge step's record, whatever its outcome (Workflow #428 S168-5b, section Judge step; planned `ledger` revision 8, [component-interfaces.md](component-interfaces.md), "Planned: Workflow #428 168"): no confirmation is attempted and no input follows. No member. |

A confirmation is attempted exactly when the outcome is `selected`, except in a judge step's
record, whose confirmation is always `judge_only` and never attempted. Together with the
projection, a matched or mismatched record holds both candidate-set hashes. A record with
`unknown_check` (Workflow #308 SEL-L4b) attempts it only when, besides, nothing blocks the
decision, and a select over a scan records the v2 projection and its own confirmation kinds
(section Record per path).

#### Multi select

Workflow #357 (frozen model M-357b v1.0 §5, slice DB-3s): a step whose policy declares more
than one candidate (2–16) chooses up to N of them in one attempt and records them in one
`task.selection_evaluated`, with one confirmation per pick. DB-3s brings the shape, its
readers and its rules; DB-3b (single frame) and DB-3c (scan) write it. A single select's record
carries none of it and keeps its bytes.

The record gains the optional member `multi_select`, after `unknown_check`:

| Member | Meaning |
| --- | --- |
| `declared_count` | The policy's `selection.required_count`, 2–16. |
| `required_count` | N, 1..=`declared_count`: min(`declared_count`, `free_slots`) when `free_slots` is present, else `declared_count`. |
| `free_slots` | The free-slot fact's reading, 1–65535; absent when the policy declares none or the reading was unavailable. |
| `order` | `rank` or `content`: the step's tap order. `selected` keeps the evaluator's rank order; the tap order is in `picks`. |
| `mark_feature` | The step's mark feature, a feature name of the layout. |
| `pick_set_sha256` | The decision frame's unmarked hash, 64 lowercase hex digits; present exactly with a v1 projection. Its definition is the writer's; a reader checks its presence and grammar and never recomputes it. |
| `picks` | At most 16, in tap order: `{candidate_id, confirmation, tap_check?}`, the confirmation before the pick's tap and the check after it, present only when that check reached a result. |

`confirmation` gains six kinds and `reposition_failed` the stage `tap_check`:

| `kind` | Where | Meaning |
| --- | --- | --- |
| `pick_matched` `{frame_id}` | a v1 pick's confirmation | The frame confirmed the pick before its tap: F2 for the first pick, the previous pick's tap-check frame for every later one. |
| `pick_moved` `{frame_id, pick_set_sha256}` | a v1 pick's first confirmation or any tap check | The frame's unmarked hash differs from the decision frame's: the list moved. |
| `mark_unconfirmed` `{candidate_id, mark_expectation, mark_state, frame_id}` | a pick's confirmation or tap check | The mark of `candidate_id` (an actionable v1 candidate, or a selected v2 one) read `marked`, `unmarked` or `unknown` where `marked` or `unmarked` was required; never the reading required. |
| `tap_marked` `{frame_id}` | a tap check | The tapped pick reads as marked. |
| `picks_confirmed` `{count}` | the top level | Every pick was confirmed, tapped and checked. |
| `picks_stopped` `{count}` | the top level | The sequence stopped outside the record (a deadline, the task timeout, an input failure, the run's end) after `count` picks were tapped and checked. |
| `reposition_failed` stage `tap_check` | a v2 tap check | The frame after the tap did not align. |

Rules M1–M8 (M-357b §5.2) hold beside the path rules; a violation is
`invalid_task_selection_record` with the field named:

- M1 (`multi_select`): the counts and N as above; the outcome is not `ambiguous`; `selected`
  holds at most N and `insufficient.required` is at most N; `mark_feature` is a feature name;
  `pick_set_sha256` as above.
- M2 (`picks`): when the top-level confirmation was attempted, the picks are exactly
  `selected`, each once, in `selected`'s order for `rank` and in increasing candidate index for
  `content`.
- M3 (`picks`): a v1 pick's first confirmation is `pick_matched`, `pick_moved`,
  `mark_unconfirmed`, `page_changed`, `guard_failed`, `capture_failed` or `not_attempted`, and
  every later one `pick_matched` on the previous pick's tap-check frame or `not_attempted`; a
  v2 pick's confirmation is `identity_matched` naming the pick, `identity_unconfirmed`,
  `reposition_failed` at `return` or `confirm`, `mark_unconfirmed`, `page_changed`,
  `guard_failed`, `capture_failed` or `not_attempted`; a tap check is `tap_marked`,
  `mark_unconfirmed`, `page_changed`, `guard_failed` or `capture_failed`, a v1 one also
  `pick_moved` and a v2 one also `reposition_failed` at `tap_check`.
- M4 (`picks`): the picks succeed (confirmed, then `tap_marked`) up to a first pick j whose
  confirmation failed (no tap check), whose tap check failed, that was confirmed with no tap
  check, or that was not attempted (no tap check); every pick after j was not attempted.
- M5 (`confirmation`): the top level is `not_attempted` exactly when there is no pick; it is
  `picks_confirmed` with the number of picks when every pick succeeded, a verbatim copy of j's
  failed confirmation or tap check, or `picks_stopped` with j when j was confirmed with no tap
  check or not attempted. A multi-select record's top level is never `matched`, `mismatched`,
  `identity_matched`, `pick_matched` or `tap_marked`; a single select's never one of the six
  kinds or the stage `tap_check`.
- M6 (`path_rule_4`): `unknown_instances` blocks a partial `selected` (fewer than N) with an
  unknown instance too.
- M7 (`path_rule_5`): `outranked_possible` needs a full `selected` (N), and compares the bound
  with the lowest selected score.
- M8 (`path_rule_1`): an early-stopped scan holds a full `selected` and no
  `selection_quota_unfilled` decision reason.
- "A record with `unknown_check` chooses exactly one candidate" holds only without
  `multi_select`, and (Workflow #428 S168-5b) without the confirmation `judge_only`.

Each tap is one `task.effect_intent` linked to its pick's confirmation frame, before the
record; a scan's moves between picks never link to a confirmation frame; the step has one
`task.effect_completed`, after the record. The record's frame is the last tap-check or failing
frame. No reader requires the record before the step's first intent.

#### Evaluator mirror

The breakdown types belong to the contract and mirror the selection-policy evaluator
(`crates/selection-policy/src/evaluator.rs`, `facts.rs`) field for field, with the same serde
shape. The contract does not depend on the evaluator; the kernel converts one into the other,
and the evaluator is unchanged.

| Contract type | Evaluator type | Fields and serde shape |
| --- | --- | --- |
| `TaskSelectionOutcome` | `SelectionOutcome` | tagged by `kind`: `selected{count}`, `empty`, `insufficient{surviving, required}`, `ambiguous{candidate_ids}`, `unknown{reason, detail}` |
| `TaskSelectionUnknownReason` | `UnknownReason` | `fact_missing`, `fact_expired`, `fact_stale`, `fact_low_confidence`, `fact_not_scalar`, `field_missing`, `type_mismatch`, `lookup_miss` |
| `TaskSelectionVerdict` | `CandidateVerdict` | `candidate_id`, `status`, `score_milli` (absent when none), `rank` (absent when none), `gates`, `terms`, `reasons` |
| `TaskSelectionCandidateStatus` | `CandidateStatus` | `ranked`, `gate_rejected`, `unknown_dropped` |
| `TaskSelectionGateResult` | `GateResult` | `gate_id`, `outcome` |
| `TaskSelectionGateOutcome` | `GateOutcome` | tagged by `kind`: `passed`, `failed`, `unknown_substituted{reason, passes}`, `unknown_dropped{reason}` |
| `TaskSelectionTermResult` | `TermResult` | `term_id`, `outcome`, `weight_milli`, `contribution_milli` |
| `TaskSelectionTermOutcome` | `TermOutcome` | tagged by `kind`: `scored{transformed_milli}`, `unknown_substituted{reason, transformed_milli}`, `unknown_dropped{reason}` |
| `PolicyReasonRecord` | `DecisionReason` | the reason's `outcome` (`code`, `category`, `values`); the `detail` is not recorded |

The record takes the remaining decision fields under its own names: `policy_id` and
`policy_sha256` into `policy`, `candidate_layout_id` as `layout_id`, `evaluated_at_unix_ms` as
`now_unix_ms`, and `candidates` as `verdicts`; `input_sha256`, `fact_snapshot_id`, `outcome`,
`outcome_key`, `selected` and `reasons` keep their names. The decision's `schema_version` is
not recorded: it is the schema of the policy document that `policy_sha256` identifies.

#### Validation and bounds

A record is checked when it is written and when it is read:

- the projection is valid and its sealed hash equals the recomputed one; `layout_id` and
  `page_id` equal the projection's;
- `policy_sha256` and `input_sha256` are `sha256:<hex>`, `fact_snapshot_id` is a token,
  `input_ledger_position` and `now_unix_ms` are positive; `policy` has no other member
  (Workflow #336 PKG-S2: a record that carries `policy.package_sha256` is not read);
- at most 64 verdicts, each for a distinct actionable candidate of the projection;
- `selected` holds exactly `count` distinct IDs of `ranked` verdicts for a `selected` outcome
  and nothing otherwise; `selected` has a positive count and `insufficient` fewer survivors
  than required;
- `matched` carries the projection's hash and `mismatched` a different 64-hex hash;
- `tracked` and `track_lost` (ledger revision 7) belong to a record without `multi_select`
  whose projection is v1 of a `repeated_anchor` layout, carry two 64-hex hashes and, like the
  other confirmations, an optional embedded projection that seals the first; a `tracked`
  `shift_px` is at most 64; neither the decision hash nor the shift is recomputed;
- `judge_only` (Workflow #428 S168-5b; planned `ledger` revision 8) belongs to a record without
  `multi_select` whose projection is v1 of a `fixed_slots` layout and which carries
  `unknown_check` with `blocking` `none` or `unknown_instances` (with a `selected` or `empty`
  outcome, `none` exactly when `unknown_instances` is 0; with an `unknown` outcome always `none`,
  whatever `unknown_instances` counts; never `outranked_possible`); its outcome is `selected`,
  `empty` or `unknown`, and `selected` holds exactly the `ranked` verdicts, 0 to 64 of them, in
  rank order;
  any other confirmation never comes with a judge step's decision;
- reason codes and confirmation codes are tokens, reason details text of at most 1024 bytes,
  the decision chain holds 1–128 reasons, as for a policy dispatch; labels and IDs are at most
  256 bytes without control characters.

A structural violation is `invalid_task_selection_record` with the field it concerns. Only
the writer measures bytes, on the current encoding: the projection within its 32 KiB budget
(`candidate_projection_budget_exceeded`) and the record's compact JSON within 64 KiB
(`selection_record_too_large`). The producer runs the same check before any input, so an
oversized record fails the task and nothing is truncated; a multi select's producer runs it
once before its first tap (M-357b §5.3), so that bound too fails before any input.

#### Ledger placement

- Durability: durable. A single select's record is the decision an input follows; a multi
  select's is the decision and the confirmations of the taps that preceded it.
- Views: the event stream, Errors by severity and Lab by request context. The Observation
  and Changes type lists are compiled into the stored view DDL and compared at every open,
  so the event joins them only together with a view schema upgrade.
- Privacy: the ledger is a controlled surface. v1 values are booleans and integers, like the
  targets of `task.recognition_completed`, and the record carries no text read from the
  screen. The `Ui` and `Normal` profiles project it in the public payload like every task
  fact.
- Compatibility: the event is an added variant; no existing persisted structure gains a
  field, and every existing record re-serializes to the same bytes. A reader built before the
  variant rejects a ledger that contains it, so the UI and `actingledger` move to a Runtime
  that knows it before such a ledger reaches them.
  The same holds for `multi_select` and the six multi-select kinds (M-357b §5.1): a reader
  built before DB-3s rejects a ledger that holds one, so the UI build paired with v0.12.0
  pins a Runtime revision that includes DB-3s, and so does `actingledger`. They join ledger
  revision 3 because DB-3s merges before the v0.12.0 tag; 0.12.x adds no member to them.
  The confirmation `judge_only` (Workflow #428 S168-5b) joins `ledger` revision 8, shared with
  Workflow #434's LAB-6 in one Runtime release: a reader built before it rejects a ledger that
  holds one, as for `tracked`, so the console and `actingledger` move to a Runtime that knows it
  before such a ledger reaches them.

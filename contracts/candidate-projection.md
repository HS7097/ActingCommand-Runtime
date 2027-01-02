# Candidate projection `actingcommand.candidate-projection.v1`

A candidate layout declared for a page yields, on one frame, a bounded set of candidates:
the rectangles a select step may act on, each with the feature values a selection policy
reads ([Workflow #308](https://github.com/HS7097/ActingCommand-Workflow/issues/308)). This
document freezes the projection's shape, its identifier grammar, its hash, its budgets, its
public and controlled forms and their validation.

The contract crate owns all of these (`crates/actingcommand-contract/src/candidate_projection.rs`).
The recognition pack produces a projection from a scene and a pack through one entry that the
in-task select step, the online observation and the offline Lab share; the same scene and
pack give byte-identical output everywhere. A feature that needs a provider the offline Lab
does not have fails with `candidate_feature_provider_missing`. Implementation status: the
contract types, the ledger record, the producer for `fixed_slots` and `repeated_anchor` layouts
(section Generation), the observation outputs and the single-frame select step exist. This
document is the only projection of a single-frame select and of every observation. A select
step that scans a list (Workflow #308, list selector) records a scan-level projection,
`actingcommand.candidate-projection.v2`, which a later slice defines; nothing produces it yet.

## Shape

```json
{"schema_version": "actingcommand.candidate-projection.v1",
 "page_id": "list_page", "layout_id": "layout/main_slots", "layout_kind": "fixed_slots",
 "frame": {"width": 1280, "height": 720},
 "candidates": [
   {"id": "layout/main_slots#00", "instance_index": 0, "actionable": true,
    "rect": {"x": 214, "y": 204, "width": 176, "height": 90},
    "click": {"x": 224, "y": 214, "width": 156, "height": 60},
    "features": {"mark_score": {"type": "integer", "value": 991, "confidence": 991},
                 "marked": {"type": "boolean", "value": true, "confidence": 991},
                 "open": {"type": "boolean", "value": true, "confidence": null}}}],
 "candidate_set_sha256": "e45f4db1262ff314e6ffd40c588bfc02bbf4be76d9eb626434c7158488719e37"}
```

| Field | Meaning |
| --- | --- |
| `page_id` | The recognized page the layout is declared for. |
| `layout_id`, `layout_kind` | The declared layout; `fixed_slots` or `repeated_anchor`. |
| `frame` | Width and height of the frame the projection was taken on; not its identity. |
| `candidates[]` | In instance order: `instance_index` equals the position, `0` first. |
| `rect`, `click` | Frame pixels. `click` is where an input may be sampled. |
| `actionable` | `false` for a `repeated_anchor` instance whose `rect` or `click` reaches outside the layout's readable band, the whole frame by default; it carries no features and is never evaluated. A `fixed_slots` candidate is always actionable. |
| `features` | By declared name, sorted by name; at most one value per name. A feature the layout declares but the candidate lacks is absent. |
| `candidate_set_sha256` | The sealed hash below. |

An actionable candidate's `rect` and `click` lie entirely inside the frame. A rectangle has a
positive width and height; its origin is signed because an instance at the frame edge may
start outside it.

A scalar feature is `{"type": "boolean"|"integer", "value": …, "confidence": …}`. A `passed` feature
is a boolean; a `measure_milli` feature is an integer, and so (Workflow #404 FS-2, since 0.12.43)
is an `anchor_milli` feature, the instance's own anchor match score, whose `confidence` is its
value. `confidence` is the backend's own
confidence in integer milli for template, OCR and NN targets (the same value as their
measure; a `passed` feature whose template did not pass carries 1000 less it, as
[selection-graph.md](selection-graph.md), "Feature values", says), and `null` for color, color
digest and composite targets. v1 does not hand
`confidence` to the evaluator.

The optional identity, OCR-integer and consensus features, their typed Unknown results and
controlled `recognition_evidence` are specified in [business-identity-consensus.md](business-identity-consensus.md).
Identity features hash `value`, `variant` and `source`; Unknown features hash `reason` and
`source`. Distance, confidence and raw recognition evidence do not enter the content hash.

## Candidate IDs

A candidate ID is `{layout_id}#{NN}`: the layout ID, `#`, and the instance index as two
zero-padded decimal digits (`00`–`63`). It is structurally the pair (layout ID, instance
index). A layout ID matches `^[a-z0-9][a-z0-9_./-]{0,63}$` and so never holds `#` or `[`;
a candidate ID cannot collide with a page element ID, which starts with `[`. A feature name
matches `^[a-z][a-z0-9_]{0,31}$`.

`candidate_id(layout_id, index)` formats an ID and `parse_candidate_id(id)` splits one; both
reject any other form with `invalid_candidate_id`.

## Candidate-set hash

`candidate_set_sha256` is the SHA-256, as 64 lowercase hexadecimal digits, of the compact
JSON (no whitespace) of

```text
{schema_version, page_id, layout_id, layout_kind, frame{width, height},
 candidates[{id, instance_index, actionable, rect{x, y, width, height},
             click{x, y, width, height}, features{name: {type, value}}}]}
```

in exactly this field order, with the features of each candidate sorted by name. It covers
every candidate's geometry and every feature's type and value, integer measures included. It
does not cover `confidence` and never the frame's identity, so two captures of an unchanged
screen hash alike. The core computes it over the full projection; the public form carries it
unchanged and nothing recomputes it from a withheld form.

For the projection above the hashed text is

```text
{"schema_version":"actingcommand.candidate-projection.v1","page_id":"list_page","layout_id":"layout/main_slots","layout_kind":"fixed_slots","frame":{"width":1280,"height":720},"candidates":[{"id":"layout/main_slots#00","instance_index":0,"actionable":true,"rect":{"x":214,"y":204,"width":176,"height":90},"click":{"x":224,"y":214,"width":156,"height":60},"features":{"mark_score":{"type":"integer","value":991},"marked":{"type":"boolean","value":true},"open":{"type":"boolean","value":true}}}]}
```

and its hash is `e45f4db1262ff314e6ffd40c588bfc02bbf4be76d9eb626434c7158488719e37`.

A select step confirms its choice on a second frame by this hash. Because it covers every
feature value, one that declares `confirm: "decision"` (Workflow #411 B4) compares the two
frames' decision hashes instead, which cover the actionable candidates' IDs, click rectangles
and verdict statuses, the selected IDs and the outcome key, and no feature value
([selection-graph.md](selection-graph.md), section Confirming by the decision). One over a
`repeated_anchor` layout that declares `confirm: "track"` (Workflow #404 FS-3, since 0.12.43)
decides the second frame again and finds its choice there by the distance between the two
choices' anchor match origins, within the step's `track_px` ([selection-graph.md](selection-graph.md),
section Confirming by tracking); the producer hands each instance's origin beside the
projection, and no origin enters the projection or its hash. The candidate-set hash itself is
unchanged.

## Budgets

Every budget is a contract constant. Exceeding one is an error that names the item; nothing
is truncated.

| Item | Limit | Constant | Error |
| --- | --- | --- | --- |
| Candidates per layout; for a `repeated_anchor` layout, its declared `max_instances` (1..=64) | 64 | `CANDIDATE_PROJECTION_MAX_CANDIDATES` | `candidate_projection_budget_exceeded` (`candidates`) |
| Features per layout | 8 | `CANDIDATE_PROJECTION_MAX_FEATURES` | same (`features`) |
| Layouts per page | 4 | `CANDIDATE_PROJECTION_MAX_LAYOUTS_PER_PAGE` | same |
| Layouts per package | 64 | `CANDIDATE_PROJECTION_MAX_LAYOUTS_PER_PACKAGE` | same |
| OCR and NN feature evaluations per projection; for a `repeated_anchor` layout, one instance's evaluations times its actionable instances. Workflow #396 REC-8: a layout's shared OCR read is one evaluation for each frame it serves, and the targets it serves count none ([selection-graph.md](selection-graph.md), section Shared OCR read); Workflow #463 SEL-2L (since 0.12.74): a `repeated_anchor` layout's shared read too, once for each frame whatever its actionable instances, beside the product of its instances' own evaluations. Workflow #503 LIST-D (since 0.12.99, `package` revision 31): a layout of either kind may declare a larger budget for its own projections, its member `provider_evaluations`, 17 to 64 ([selection-graph.md](selection-graph.md), section Rules); the limit is then the layout's number, and a layout that declares none keeps 16 | 16, or the layout's `provider_evaluations` (at most 64) | `CANDIDATE_PROJECTION_MAX_PROVIDER_EVALUATIONS`; the declared bound `CANDIDATE_PROJECTION_MAX_DECLARED_PROVIDER_EVALUATIONS` | same (`provider_evaluations`; `limit_count` the layout's limit) |
| Compact JSON of one core projection | 32 KiB | `CANDIDATE_PROJECTION_MAX_BYTES` | same (`projection_bytes`) |
| Compact JSON of every public candidate set of one observation | 32 KiB | `CANDIDATE_SETS_MAX_BYTES` | `candidate_sets_budget_exceeded` (`candidate_sets_bytes`), raised when the observation is built, not when an artifact is written |

The layout counts per page and per package are checked when the recognition pack is admitted
([selection-graph.md](selection-graph.md), section Candidate layouts); the producer checks the
candidate, feature and provider-evaluation budgets again before it evaluates any feature. A
`repeated_anchor` layout's candidate and provider-evaluation counts depend on the frame, so the
producer checks them after it has enumerated the anchor matches.

Workflow #503 LIST-D (since 0.12.99): the evaluations' limit is not raised for everyone. Every
package admitted before was written and bounded against 16, and the limit enters a layout's
admission bound ([selection-graph.md](selection-graph.md), section Rules), so only a layout that declares
`provider_evaluations` is held to its own number, at its admission, before anything is read and
after its anchor matches are enumerated, and is bounded by it. Every layout without the member,
and so every package without it, is admitted, projected, recorded and bounded as before, byte for
byte. The other budgets of a projection do not move: candidates 64, features 8, 32 KiB of one core
projection.

The observation total keeps a Lab terminal record within its 256 KiB artifact: the before
observation holds a 32 KiB page projection, 64 KiB of facts and 32 KiB of candidate sets,
and the after observation holds 32 KiB and 64 KiB and no candidate sets. An evidence
artifact adds the controlled candidate features, a subset of the full sets, and stays within
the same bound.

## Public and controlled forms

The core projection carries no privacy. Observation surfaces follow the page observation's
`facts` / `private_facts` precedent:

- A candidate's privacy is the strictest privacy of the targets its features read.
- The public form (`PublicCandidateSet`) keeps every set-level field, the hash included. A
  `personal` candidate keeps `id`, `instance_index`, `actionable`, `privacy`, `rect` and
  `click` and has no `features` key; every other candidate keeps its features.
- The controlled form (`private_candidate_features`) maps each personal candidate's ID to its
  features. It appears only in evidence.

`CandidateProjection::split(privacy)` takes one privacy per candidate, in candidate order, and
returns both forms without rehashing.

## Validation

`CandidateProjection::new` checks the candidates, seals the hash and checks the byte budget.
`validate` checks, in addition, that a decoded projection's sealed hash equals the recomputed
one:

- `schema_version` is `actingcommand.candidate-projection.v1`;
- `page_id` is non-empty, at most 256 bytes and free of control characters;
- `layout_id` follows its grammar; the frame has no zero dimension;
- candidate `k` has `instance_index` `k` and ID `{layout_id}#{k:02}`;
- every rectangle is non-empty; an actionable candidate's rectangles lie inside the frame;
- a candidate that is not actionable carries no features; feature names follow their grammar;
- the budgets above hold.

A shape violation is `invalid_candidate_projection` with the field it concerns. The public
form is validated the same way, except that the hash cannot be recomputed, and exactly the
personal candidates withhold their features.

## Generation

`SceneEvaluation::project_candidates(layout_id)` of the recognition pack
(`crates/recognition-pack/src/candidate_layout.rs`) is the only producer. Its inputs are the
scene and the admitted pack, nothing else; the layouts it reads are declared as in
[selection-graph.md](selection-graph.md), section Candidate layouts.

1. The pack declares a `fixed_slots` or `repeated_anchor` layout `layout_id`, or the projection
   fails with `candidate_layout_unknown`. The frame has the pack's coordinate space, or it fails
   with `invalid_candidate_projection` (`frame`).
2. Before anything is evaluated, the slots, the features and the OCR and NN evaluations the
   layout needs are within their budgets, or it fails with
   `candidate_projection_budget_exceeded` (`candidates`, `features`, `provider_evaluations`; the
   evaluations' limit is the layout's own `provider_evaluations` where it declares one, Workflow
   #503 LIST-D).
   The OCR and NN evaluations are one per distinct OCR or NN target the slots read and one per
   OCR or NN member of each distinct composite they read; a target that a feature reads at an
   offset counts once per slot, or once per instance.
3. Slot `k` becomes candidate `{layout_id}#{k:02}` with `instance_index` `k`, `actionable`
   `true`, and the slot's `rect` and `click`.

   A `repeated_anchor` layout enumerates its anchor instead
   (`SceneEvaluation::evaluate_target_all`). Since 0.12.43 (Workflow #404 FS-1) every position
   of the anchor template in its region, `full_frame` included, is scored on the exact score map
   (`Scene::match_template_all_scaled`): the cheaper of the direct and the transform (FFT)
   engine, with the direct scorer's scores bit for bit, never through the downsampled pyramid.
   An anchor that declares a `mask` scores only the template pixels it selects; one that
   declares `scales` is searched at each factor on its own map over the same region. A position
   is a match when its score reaches the anchor's threshold and its `template_relative` color
   check, when it declares one, passes there, the color region scaled by the factor. The
   matches of every factor are merged and taken greedily by score descending, then the earlier
   declared factor, then `y`, then `x`; a match is suppressed when
   `1000 × intersection > suppress_iou_milli × union` with one already taken, over the
   resampled templates' boxes (integer arithmetic; `0`, the default, suppresses any overlap), so
   one object found at several factors is one match. Scoring, collecting, sorting and
   suppression all count against the one 5 s limit; when it runs out the projection fails with
   `candidate_search_incomplete` (values `stage` `candidate_search_repeated_anchor`, `timeout_ms`
   5000 and `count`, the positions that had passed the threshold and the color check by then:
   `0` while the maps are summed) and returns no partial set.

   Since 0.12.206 (`package` revision 60) a layout that declares `instance_suppress_iou_milli`
   suppresses what that leaves a second time, by the instances' own rectangles: in the same greedy
   order, a match is left out when `1000 × intersection > instance_suppress_iou_milli × union` of
   its instance rectangle with that of one already taken, each rectangle placed and scaled as the
   candidate's `rect` below (integer arithmetic; `0` suppresses any overlap, and an overlap of
   exactly the value suppresses nothing). So of two matches on one object the one of the higher
   score stays, in whatever order they were found; the step judges the score alone, never which of
   the two is placed right, and a value below the overlap of two neighbouring objects leaves one of
   them out with no failure of the projection. A layout without the member has no such step and
   projects as before, byte for byte. The anchor rectangles a scan settles by are the same
   instances, so a match the step leaves out cannot keep a list from standing still, nor its next
   viewport from being placed.

   How many matches the step left out is in no projection, hash or decision record, and a run's
   evidence does not hold it. The tools give it as `suppressed_instances`, 0 among them, for a
   layout that declares the member only: `observe`, on a saved frame or a captured one
   ([contained-page-observation.md](contained-page-observation.md), "How many matches a layout left
   out"); a whole `replay` and the kernel's dry run of a single-frame select, and, for each viewport,
   the replay of a select's scan ([selection-graph.md](selection-graph.md), "Offline") and
   `package list-check` ([resource-readings.md](resource-readings.md), "List readings", "Offline").
   The detail of the budget failure below names it too.

   More matches than `max_instances` after suppression (both, where the layout declares the second)
   fail with `candidate_projection_budget_exceeded`
   (`candidates`); nothing is truncated. The matches are numbered by `order`: `top_to_bottom`
   by (`y`, `x`), `left_to_right` by (`x`, `y`). Match `k` becomes candidate
   `{layout_id}#{k:02}`, whose `rect` and `click` are the declared `instance_rect` and `click`,
   scaled by the factor the match hit (`(|v| × f + 500) div 1000` with the sign of `v`, a width
   or height at least 1; unchanged at 1000), placed at the match's top-left corner. It is
   actionable when both lie inside the readable band; otherwise it keeps its rectangles,
   carries no features and is never evaluated.
4. For each declared feature of an actionable candidate, in declaration order, that reads a
   target, the target is evaluated through the frame's scene evaluation, the same one pages
   use; each distinct target is evaluated once per projection, and a template reuses the
   frame's template result. A feature that declares its own `target` reads it with its region
   moved to the instance origin (the slot rectangle's origin, or the anchor match's top-left
   corner) plus `offset`, keeping the target's own size; a template read this way goes through
   the template region evaluation of the recognition pack. The `offset` of a `repeated_anchor`
   feature scales with the factor its instance's match hit, as the instance's rectangles do.
   The feature takes the target's `passed` verdict as a boolean or its `measure_milli` as an
   integer, with the target's `confidence`, as the table in selection-graph.md defines. An
   `anchor_milli` feature (Workflow #404 FS-2) reads no target: it is the integer
   `floor(score × 1000)` of the instance's own anchor match, with that value as its
   `confidence`.
5. A measure or confidence the backend does not give is absent: a `measure_milli` feature of
   an OCR result without a confidence, or of an NN result without a selected score, is left out
   of the candidate, and a `passed` feature then carries `confidence` `null`. Nothing is
   defaulted.
6. Any evaluation error fails the whole projection: `candidate_feature_provider_missing` when
   the target, or a member of a composite target, needs an OCR or NN provider the evaluator was
   built without, and `candidate_feature_failed` otherwise, including a template, color or NN
   value that has no finite integer milli value. The detail names the target and the recognition error code, and
   the recognition error, with its PP-OCR reports and region evidence, travels with the
   failure. No partial projection is returned.
7. `CandidateProjection::new` checks the candidates, seals the hash and checks the byte budget.
   Workflow #404 FS-3: `project_candidates_placed` (and `…_with_samples`) returns the same
   projection with each candidate's origin, in candidate order: the anchor match's top-left
   corner of a `repeated_anchor` instance, a slot rectangle's origin for `fixed_slots`. The
   origins are for a select step's confirmation by tracking only; they are not part of the
   projection.

## Consumers

- The task ledger's `task.selection_evaluated` record embeds the full core projection of the
  step's frame; see [selection-graph.md](selection-graph.md), section Records.
- Online and offline observation outputs and Lab artifacts carry the public form.
- `actinglab do <layout_id>#<NN> --projection-hash <H>` names a candidate and the hash of the
  set it was read from.

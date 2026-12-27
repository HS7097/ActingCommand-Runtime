# Read-only resource declaration validation

Candidate identity, readable integer, consensus and catalog authoring fields use the same
declaration owner; see [business-identity-consensus.md](business-identity-consensus.md).

`actinglab --json resource validate --repo <root> --changed-path <relative-path>`
validates the selected program declarations. `--changed-path` is repeatable.
`--changed-paths-file <path>` accepts the NUL-terminated status/path pairs from
native Git (git diff --name-status --no-renames -z), as an absolute path, or relative to the same repository root;
the paths inside the list stay repository-relative. The list file is not a declaration; an absolute one, wherever
it is (for example in the Git directory of a linked worktree), is read as a bounded regular file and is not in
`read_files`. An empty Git selection is
reported with an empty `entries` array. Each supplied path has a result; unknown
JSON/YAML declaration families fail rather than count as validated, except inside a directory
the repository declares in `declaration-exclusions.json` (below).

`resource verify` ([resource-verify.md](resource-verify.md)) builds the same selection from Git
and validates it in process (Workflow #411 RV-1).

`actinglab --json operation validate --repo <root> --operation-dir <relative-dir>`
uses the same task and resource-table declaration parsers and retains the existing
`unresolved_coords` safety refusal and operation response envelope. `operation inspect`
and `operation explain` keep their existing behavior.

| Declaration | Existing rule owner |
| --- | --- |
| `operations/*/task.json`, `operations/resources.json` | `pack-containment::source` declaration APIs (an operation carries exactly one effect: `click`, the `application { action }` effect of `contracts/application-lifecycle.md`, or a `select` step of `contracts/selection-graph.md`; Workflow #501 S3, since 0.12.165: or an `external` step of [linear-steps.md](linear-steps.md), "External steps", whose shape the gate holds in a task of any mode and which only a `linear_steps` task admits: a page-graph task that declares one is refused at admission, `contained_task_operation_invalid`, detail `operation=<id> external requires linear_steps`) |
| Task truth-set and dictionary JSON | The task owner's `declaration_file_requests` and declaration validation |
| Task selection-policy documents (`operations/*/policies/*.json`) | The task owner's `declaration_file_requests` (read category `SelectionPolicy`) and the selection-policy crate's document reading, with the select step's checks (`contracts/selection-graph.md`, section Select step); reported with the family `selection_policy` |
| `recognition/*.pack.json` | `load_pack_from_json_str` |
| `recognition/*.pages.json` | `load_page_set_from_json_str` |
| `navigation/*.navigation.json` | `validate_navigation_declarations` |
| `navigation/*.projection.json` | `ProjectionMetadata::parse` |
| `env-detection/detections.json` | `parse_environment_catalog_value` |
| `scheduling/{tasks,pools,activity,timeline}.json` | The production scheduling document parser and schema-version check |
| `scheduling/procedure-manifest.*.json` | Shared `ProcedureBindingConfigFile` / `ScheduledExecutionConfigFile` serde declarations |
| `control.json` | The source control declaration validator and production task-control parser |
| `applications.json` (repository root only) | The actinglab applications table check (`actingcommand.applications.v1`) |
| `maintenance.json` (repository root only) | Shared `Vec<BundleMaintenance>` decoding and `validate_bundle_maintenance_declarations`; reported with family `maintenance` |
| `pages.json` (repository root only) | The standard-pack page list (`actingcommand.pages.v1`, Workflow #373 NAV-6): the contract crate's `parse_standard_pack_pages`, the Runtime reader's own check; reported with family `standard_pack_pages` |
| `declaration-exclusions.json` (repository root only) | Resource tooling's `DeclarationExclusions::parse` (`actingcommand.declaration-exclusions.v1`, Workflow #396 TOOL-2); reported with family `declaration_exclusions` |
| `privacy-zones.json` (repository root only) | Resource tooling's `PrivacyDeclaration::parse` (`actingcommand.privacy-zones.v1`, #463 PRIV-1, [privacy-zones.md](privacy-zones.md)): a refusal is `resource_declaration_invalid` with the declaration's issue (`declaration_file`, its JSON pointer and reason); its removal needs no other document; reported with family `privacy_zones` |
| `interrupts.json` (repository root only) | The shared interrupt pages (`actingcommand.interrupts.v1`, Workflow #373 NAV-6): `parse_standard_pack_interrupts` against the repository root's `pages.json` (its `game`, its page ids); reported with family `standard_pack_interrupts` |
| `navigation.json` (repository root only) | The edges and the recovery chain (`actingcommand.navigation.v1`, Workflow #373 NAV-5): `parse_standard_pack_navigation` against the repository root's `pages.json` (its `game`, its page ids); reported with family `standard_pack_navigation` |
| `schedule.json` (repository root only) | The schedule rules (`actingcommand.schedule.v1`, ROUT-L RL-1a, RL-T): `parse_standard_pack_schedule`, the reader every composer runs ([standard-pack-schedule.md](standard-pack-schedule.md), "The file"); a refusal is `resource_declaration_invalid` whose details name `standard_pack_problem` and `json_pointer`; the packages its rules and `held` name, and the composition, are checked by `package bundle --schedule`; reported with family `standard_pack_schedule` |
| `tables/<table_id>.json` (repository root's `tables/` only) | A shared table (`actingcommand.table.v1`, Workflow #357 DB-1, M-357a v1.1 §2): `parse_standard_pack_table`, the Runtime reader's own check (the table names its game itself), and `table_too_large` for the directory's 65th file or later by file name; reported with family `standard_pack_tables`. The binding and coverage checks of the family come with DB-2 |
| `loading.json` (repository root only) | A game's loading pages (`actingcommand.loading.v1`, Workflow #407 LOAD-1, LOAD-2 since 0.12.37; section [Loading pages](#loading-pages)): `parse_standard_pack_loading`, then every template it declares as `package loading` reads them; a refusal is `resource_declaration_invalid` whose details name `standard_pack_problem` and `json_pointer`; reported with family `standard_pack_loading` |
| `<pack>/resources/loading.json` | A pack's loading copy (`actingcommand.pack-loading.v1`, LOAD-2): `parse_pack_loading`, then, with the repository root's `loading.json`, the copy that file makes for the pack (`<pack>` read as `package loading` reads it, its templates byte for byte), else no copy at all; a stale copy is `resource_declaration_invalid` naming the copy, `standard_pack_problem` `loading_pack_stale`, `json_pointer`, the pack's `package_id` and every issue; reported with family `pack_loading`. Its templates (`.png`) are no declaration document |
| `goals.json` (repository root only) | The game's goal declaration (`actingcommand.goals.v3`, [standard-pack-goals.md](standard-pack-goals.md); Workflow #503 NOISE-B, since 0.12.102): `parse_standard_pack_goals`, the one reader every tool runs, for the `game` of the repository root's `pages.json` (a root without that file, or with one its reader refuses, is refused naming `pages.json`, as for `interrupts.json`); a refusal is `resource_declaration_invalid` whose details name `standard_pack_problem` and `json_pointer` of the first issue, every issue in the message; what it names of the root (pools, packages, rules, tables, variables) is held by `resource verify`'s `bundle` step and `standard-pack build` ([resource-verify.md](resource-verify.md)), not here; its removal needs no other document; reported with family `standard_pack_goals` |
| `goal-tables.json` (repository root only) | The game's tables of goals (`actingcommand.goal-tables.v1`, [standard-pack-goal-tables.md](standard-pack-goal-tables.md); NOISE-B, since 0.12.102): `parse_standard_pack_goal_tables`, the file alone, for the `game` of the repository root's `pages.json` as for `goals.json`; a refusal as for `goals.json`; its removal needs no other document; reported with family `standard_pack_goal_tables` |
| `realtime.json` (repository root only) | The game's realtime declaration (`actingcommand.realtime.v1`, [package-reference.md](package-reference.md), "Standard package root"; Realtime S1, since 0.12.181): `parse_standard_pack_realtime`, the file alone, for the `game` of the repository root's `pages.json` as for `goals.json`; a refusal as for `goals.json`; what it names of the packages (their listing, mode, pages, targets and bases) is held by `package bundle --realtime`, `resource verify`'s `bundle` step and `standard-pack build`, not here; its removal needs no other document; reported with family `standard_pack_realtime` |
| `display-calibration.json` (repository root only) | What the game's first-run calibration of a wide display measures against (`actingcommand.display-calibration.v1`, [package-reference.md](package-reference.md), "Standard package root"; Workflow #522 C2a, since 0.12.183): `parse_standard_pack_display_calibration`, the file alone, for the `game` of the repository root's `pages.json` as for `goals.json`; a refusal as for `goals.json`; what it names of the root (its pages and the feature packages' template targets) is held by `package bundle --display-calibration`, `resource verify`'s `bundle` step and `standard-pack build`, not here; its removal needs no other document; reported with family `standard_pack_display_calibration` |
| `pack-catalog.json` (repository root only) | The game root's package declaration of either version (`actingcommand.pack-catalog.v1` or `.v2`, [pack-catalog.md](pack-catalog.md); NOISE-B, since 0.12.102): the contract crate's `parse_standard_pack_catalog_alone`, for the `game` of the repository root's `pages.json` as for `goals.json`: every error its readers find in the file alone, and none that needs another file of the root (`package_not_listed` needs the bundle's registry; `catalog_pool_undeclared`, `catalog_rule_unknown` and the `catalog_value_conflict` of a value beside a production of a valued pool need `schedule.json`), which `resource verify`'s `bundle` step and `standard-pack build` keep; its display defects, warnings of those readers, are not reported here; a refusal as for `goals.json`; its removal needs no other document; reported with family `standard_pack_catalog` |
| Parser semantic-mapping and task-facts declarations | The parser's existing declaration-pair rules |

A task of schema `0.8` or `0.9` may declare the top-level family `resource_readings`
(`contracts/resource-readings.md`); in `0.3`–`0.7` it is `UnconsumedField` @
`/resource_readings`. The declaration gate reports each entry's field pointer
(`/resource_readings/<i>/<field>`); the parser's source validation adds the page and target
cross-references, each naming the entry's field pointer. Workflow #384 D2-S3: the family
`resource_adjustments` follows the same gate (`UnconsumedField` @ `/resource_adjustments` before
`0.8`; field pointers `/resource_adjustments/<i>/<field>`, an amount's unknown member
`UnknownField` @ `/resource_adjustments/<i>/amount/<member>`), and the source validation adds the
amount's target cross-reference. No task schema, content-directory, `control.json`,
`resources.json` or derived pack/pages version changes.

A task of schema `0.7` or `0.8` requires `post_admission_ocr` (`MissingField`), in the form
`ocr-fields.md` gives its schema. A task of schema `0.9` may declare it, in the schema `0.8`
`fields_v1` form only (Workflow #428 OCR-SCALE-1, since 0.12.37; `ocr-fields.md`, section Task
schema `0.9` fields tasks); a member of another form is `UnknownField` at its pointer. Before
`0.7` it is `UnconsumedField` @ `/post_admission_ocr`.

The applications table may carry an optional top-level `label`: the game's display name for people, free text (bilingual `中文 / English` recommended) of 1-128 bytes after trimming, without control characters; consumers fall back to `game` when it is absent.

Each `servers.<server>` entry of the applications table carries `application_id`,
`label` and an optional `default_package_id`. When present, `default_package_id` is a
non-empty string of at most 128 bytes matching `^[a-z0-9]+(\.[a-z0-9_]+)+$`; when
absent the server declares no default package. The validator does not check it against
sealed packs; the resource repository's bundle generator does and fails when the named
package is not sealed. Since 0.12.116 an entry may also carry `system_application_ids`, the
server's application per device system ([The applications table](#the-applications-table)).

The source maintenance array uses exactly `package_id`, `server` and `uses`, with the
shared bundle field types and identifier bounds. An empty array is valid. The contract
owner checks nonempty, distinct supported uses, unique package/server entries and at
most one startup and return-home entry per server. Unknown fields, uses and malformed
values fail. This declaration read uses the existing path/document/aggregate budgets;
it reads no packs. Bundle references, content digests, actual use eligibility and full
prerequisite chains are checked by the formal bundle generator and execution kernel
before generation, as specified in [package-reference.md](package-reference.md).

The standard-pack root files are checked as the Runtime's root reader checks them
(`package-reference.md`, "Standard package root"): shape, version, `game`, page ids, counts
and, for `interrupts.json` and (Workflow #373 NAV-5) `navigation.json`, its pages against
`pages.json`. The packages they name are
checked against the packed bundle by the bundle generator, as maintenance declarations are
(Workflow #373 NAV-T: `package bundle --pages --interrupts --navigation` admits each and
cross-checks it for its part, and reports the packs whose entry page the list does not hold;
`package-reference.md`, "Standard-pack root files").

Navigation declarations share the source validator's required fields, coordinate
representations and click grammar. Drive navigation applies its static-region and
overlap checks when compiling and consuming its execution graph. Workflow #373 NAV-5
(wave-17 ruling 21): a destructive page operation (`destructive_actions`) is read in every
click form a navigation edge takes (`point`, `rect`, `target`, `offset`, `drag`, `long_press`;
before, any but `point` and `rect` made the graph unreadable, so `navigate` could not route
such a package). Its rectangle, long press box and drag boxes are its region without a frame;
a `target` or `offset` click covers the box its target matches (plus the offset) on the frame
a route resolves its edge on, and covers nothing there when its target does not pass. A
route's plan checks the regions known without a frame; its execution also checks those of the
frame.

Workflow #390 LAB-2 (forced-compromises mapping T-03): the generated navigation, the
projection of a task's click operations, also collects an operation whose `to` is a page set,
as an edge `{"id", "from_page", "to_pages": [...], "click", "source"}` with every page it may
reach (game-qualified, in name order) instead of one `to_page`. An edge names exactly one of
`to_page` (a string) and `to_pages` (at least one string): both are `UnknownField` at
`to_pages`, an empty set `InvalidValue`, neither `MissingField` at `to_page`. Such an edge is a
navigation element of the page projection like any other, and no route passes it (the drive
graph and actinglab's navigation tools leave it out), since its click does not decide which page
comes. Offline `observe` lists such an operation of the observed page in `actions` as `{"id",
"task_id", "from_page", "to_pages", "click", "input"}` (Workflow #308 SEL-L6a), `click` as its
task file declares it; #411 A13 B part: `input` is built from its row of the generated navigation
as an edge's `input` is, so it equals the `input` of an edge with the same click (a tap of a box
or a point at its centre, a drag with its two boxes and their centres, a target click by its
target), with no coordinate resolved on the frame, and `null` for a segmented or path drag, as an
edge's, or when the navigation holds no row for the operation. LAB-WAIT (0.12.29): a wait step
(`wait` and none of `click`, `application` and `select`, as pack containment tells one; [Wait
steps and wait pages](#wait-steps-and-wait-pages)) makes no input and is no click operation, so,
as the generated navigation holds no row for it, offline `observe` lists no action for it, whether
its destinations are a page-set `to` or `expect_after.page_id`; the package loads, and the step's
destinations are the kernel's. Before 0.12.29 a wait step whose `to` is a page set refused the
package (`missing field 'click'`). A click step whose `to` is a page set still requires its
`click`. A `long_press` navigation click
is read as a drag that does not move (one point held for its `duration_ms`). #411 Lab L3: wherever the Lab presses it (online `do <element-id>`, a route
of `ensure`, `navigate` or `session recover`), it sends `InputAction::LongTap` at that point over the duration, as
the kernel presses a pack's long press, and every other drag one `InputAction::Swipe`; a `drag`
whose two rectangles are the same is pressed as a long tap too. Workflow #406 T4: given a seed, a
route of the Lab presses each box at the point drawn from it ("The Lab's draw" below). Each input of an `ensure
--capture` route names the Runtime frame its edge's guard was decided on (the frame reference of
that capture), as online `do` names its before frame, so the route also runs on an instance whose
input is `nemu_ipc`, which presses only on a frame the Runtime captured.

#411 Lab L2 (the Lab loads every click kind the Runtime runs): both navigation readers, the
kernel's drive reader and actinglab's, read a segmented drag, the click
`single_touch_drag_with_vertical_brake_v1` in the form source compilation writes it,
`{"kind", "from_rect", "corner_rect", "horizontal_duration_ms", "corner_hold_ms",
"brake_distance_px", "brake_duration_ms"}`, in an edge to a page, an edge to a page set and a
page operation. They check its shape as pack containment does (exactly these members, the two
rectangles of integer `x`, `y`, `width` and `height`, an integer `brake_distance_px`, unsigned
durations) and refuse another form with their existing refusal (`drive_plan_invalid` in the
kernel, actinglab's usage refusal, `observation_resources_invalid` for the online observation's
admission). A package holding one is admitted by the online observation (the carrier package of
`observe --capture` and `do --capture`) and by actinglab's `observe`, `do`, `ensure` and `wait`
as a package holding a plain `drag` is; the online observation checks that its two boxes lie in
the coordinate space, as it checks a drag's. The Lab does not perform the gesture: its page
projection element has no input ([page-projection.md](page-projection.md),
`gesture_not_projectable`), so `do` on it is `lab_element_unavailable`; offline `observe` lists
its edge in `actions` with `input: null`; and no route passes it, as none passes a page set. As a
destructive page operation it covers the boxes its touch stops in: `from_rect`, `corner_rect`, and
`corner_rect` moved up by `brake_distance_px`, where the brake releases the touch. A package run
performs it as before. #411 Lab BD: a Lab recording can declare the gesture
([lab-recording.md](lab-recording.md), "Drags and long presses"), and `record stop` generates it in
its source form; executing it from the Lab is not available in this version
(`record_gesture_execution_unsupported`).

Workflow #390 lpbox (coordinator ruling 6 of wave 16, from Alice's rule of 10-09 that pack taps
use click boxes, never fixed points): a `long_press` (alias `long_tap`) click, in a task
operation and in a navigation edge, is either a click box `{"kind", "x", "y", "width",
"height", "duration_ms"}` or, as before, a point `{"kind", "x", "y", "duration_ms"}`. A box
names both `width` and `height` (one without the other is `MissingField` at the absent one),
each at least 1, and lies inside the task's resolution. The kernel holds a point of the box for
`duration_ms`, drawn with the step's action seed as a `rect` click's tap point is (Workflow #406
T12: as "Touch sampling" below says), and records the seed and the box as the effect intent's
one sampling region; without a seed it holds the box's center. A point long press holds its
point and records no sampling. Drive navigation and actinglab's navigation tools hold a box's
center, as they tap a `rect` click's, unless the Lab is given a seed (Workflow #406 T4, "The Lab's
draw" below); a guard synthesized from the click takes the box as its `expected_rect`. The whole box must be harmless on every frame the press can fire on: an author
sizes it to the pressed control, and declares a point only for a target without a stable extent.

**Touch sampling** (Workflow #406 T12; Alice 2026-10-13 「…默认都是中心热点…」 and 2026-10-14
「…我们选择距离上一次被选择的点击点最久的一个就行…」; [v012-register.md](v012-register.md) §1.136).
Every box a package run presses is drawn around its center from the step's action seed, so a
replay from the seed draws the same points. The box `x, y, width, height` has the center
`(x + width / 2, y + height / 2)`, the point an unseeded press takes. With the configuration's
`touch.sampling` keys ([runtime-config.md](runtime-config.md), "The `touch` section"), one
centre-hotspot point is drawn as follows, all arithmetic in 128-bit integers, divisions
truncating toward zero, and every draw continuing the state of the action's earlier ones (the
state starts as `xorshift64_uniform_rect_v1`'s: the seed, or `0x9e3779b97f4a7c15` for the seed
0, and each value is the next xorshift64 output):

- a standard normal value × 1000 is `((2·s − 12·(2^24 − 1)) · 1000) / (2·2^24)`, where `s` is
  the sum of twelve values, each the next output shifted right by 40 (24 bits);
- two such values `zx`, `zy` give `px = cx + zx · sigma_ratio_milli · width / 1 000 000` and
  `py = cy + zy · sigma_ratio_milli · height / 1 000 000`; a point with `x ≤ px < x + width` and
  `y ≤ py < y + height` is taken, otherwise a new pair is drawn, at most `max_redraws` times
  more, and after the last the center is taken.

A single-region press (a `rect`, `specific_rect`, `long_press` box, `target` or `offset` click,
a select step's confirmed candidate, a scan's page flip, a `linear_steps` step) draws
`candidate_count` such points as its candidates, in order, and lands on the first whose pixel
its box's landing history does not hold, else on the one whose pixel was used longest ago, ties
to the first: `center_hotspot_least_recent_v1`, whose evidence names the spread, the redraws,
the candidate count and the chosen candidate (0-based). With `candidate_count` 1 it draws one
point and makes no choice: `center_hotspot_normal_v1`, which names the spread and the redraws.
A box whose candidates are one pixel (a 1 × 1 box) presses it, with no error and no code. A drag
(`drag`, `single_touch_drag_with_vertical_brake_v1`, a scan's drags) draws one point in each of
its two boxes, in order, with `center_hotspot_normal_v1` and no landing history. The landing
history is the Runtime's, in memory only: per instance and per box (its sampling region's `x`,
`y`, `width` and `height`), the pixels pressed there, ordered by the instance's uses, at most
`touch.history.points_per_box` per box (the newest; a forgotten pixel counts as unused) and
`touch.history.max_boxes` boxes per instance (the box unused longest is forgotten). A choice is
a use when it is made. The policy runs and the direct runs of an instance share it; it is never
recorded and is empty after a restart, and nothing of it is reported to the scheduler. A `point`
click and a `target_center` click press their point, as before. A runtime without the touch
configuration (a kernel test runtime; the Lab when no root configuration names the keys, "The
Lab's draw" below) draws each box uniformly with `xorshift64_uniform_rect_v1`, or presses its
center without a seed, as before.

**One seed per step.** The Runtime derives a step's action seed from the run's seed and the action
the step's start is recorded under, and hands each seed out once per run. Each start of a step asks
for it once: a draw made again in that start, after the observation before its input ran past its
sampling deadline and was made again, takes the first draw, which was never sent; a press step's
later presses draw from it with their numbers mixed in ([linear-steps.md](linear-steps.md),
"Pressing on one page", "One seed per step"), a scan's drags with their indexes. A package's retry
of a step and a page graph's new attempt record a new start, whose seed is asked for afresh. A run
that asks again for a seed it was handed ends there, before the input the seed was asked for is
sent: `contained_task_sampling_seed_reused` (operation `derive_contained_task_action_seed`), not
severe, the run's failure terminal written and its lease ended as for any failure of a run in its
course; the Runtime, its other instances and later runs go on. One exception: where the second
ask comes from the handler of a shared interrupt page whose entry ends the run with a `result`
(`application_update_required`, `person_required`; [package-reference.md](package-reference.md),
"Shared interrupt pages"), the run ends with that result's code, as for any failure of such a
handler short of fatal, and this failure is its `related` link. A run whose own seed is missing
(`contained_task_sampling_seed_missing`) ends alike, that run alone (since Runtime 0.12.149, a
breach of the run's own account; [runtime-outcomes.md](runtime-outcomes.md), "A breach of one run's
own account").

**The Lab's draw** (Workflow #406 T4; plan-405-406 Q20, Q14; Alice 2026-10-19 「Lab的资源制作应当包含所有可用后端的识别以及触控」;
[v012-register.md](v012-register.md) §1.138). The Lab draws the points of the boxes it presses
as a package run draws them, from its own seed:

- **The touch keys** are those of the root configuration the Lab reads, as its OCR loader reads
  it (an installation's selected configuration, else a single-location root's
  `actingd.config.json`, Workflow #411 A12): the configuration's `touch` section over the
  defaults file the program embeds, as that root's Runtime starts with them (values an
  instruction sets while the Runtime runs are not seen). A process outside both has none, and
  every box is drawn uniformly (`xorshift64_uniform_rect_v1`, plan Q14); nothing is drawn with
  built-in values. A configuration that cannot be read, does not decode, or holds a value outside
  its key's range refuses every draw with that failure (`config_read_failed`,
  `config_decode_failed`, `config_value_invalid`), exit 2.
- **Seeds.** The action seed of the step `i` (from 0) with the operation `l` of a run with the
  seed `s` is the first eight bytes, read big-endian, of SHA-256 over `ActingCommand offline
  action seed v1`, a NUL, `s` (eight bytes, big-endian), `i` (four bytes, big-endian), the
  length of `l` in bytes (eight bytes, big-endian) and the bytes of `l` (UTF-8). The Lab derives
  the seed of each press the same way: `i` is the press's place in its command (0 for `do` and
  `tap-target`, the edge's place for a route), `l` the target, element or edge id it presses (the
  empty label for a recorded click).
- **No landing history.** A box is drawn as a run draws a single-region press with one candidate,
  one centre-hotspot point (`center_hotspot_normal_v1`), and a drag's two boxes as a run draws a
  drag's.
- **Offline runs** (`package dry-run`, `replay` of a whole package) always draw: the run's seed is
  `--seed <u64>` when given, else 0. A decision `would_click` carries `sampling`, the evidence as
  the ledger records an effect intent's (`algorithm`, `action_seed`, `source_regions`,
  `parameters`), absent for a click that draws no box point; each effect of a replayed step
  carries its `sampling` the same way; and the result carries `seed` when a click drew from it (a
  path drag's points are generated from it too). A run given that seed draws every point again.
  A decision without sampling serializes as before.
- **The Lab's presses** (offline `do --scene`, `do --capture --dry-run`, `do --capture --record`,
  `tap-target`, and the routes of `ensure --capture`, `navigate` and `session recover`) draw only
  when given `--seed <u64>`; without it they press each box's centre, as before. A drawn press
  answers how it was drawn: `do`'s `actual_click` carries `seed` and `sampling`, `tap-target` its
  `sampling`, each route step its `sampling`, and a recorded click names its rule (`point_rule`
  and `sampling`, [lab-recording.md](lab-recording.md)). The online press stays a plain input,
  with no landing history and no evidence. Online `do <element-id>` is pressed by the Runtime at
  its projection's point, and `--tap` / `--swipe` press their coordinates, so `--seed` with
  either is refused (`validation_failed`, `argument_problem` `conflicting`), as it is on every
  path that presses nothing (`ensure` without `--capture` or with `--dry-run`, a planned
  `navigate`, `session recover --dry-run`, `--stale-capture` or `--startup-login`, a scan
  replay). MCP `ac_lab_do` passes its `seed` as `--seed`.

**The path drag** (Workflow #406 T3; Alice 2026-10-13 「…同时支持在特定方框里在一个拖动下拐很多弯的拖动方法」,
the path generated by the kernel; plan-405-406 Q17 to Q19; [v012-register.md](v012-register.md)
§1.137, §1.18 H1; `package` revision 5, [component-interfaces.md](component-interfaces.md)). The
click `single_touch_path_drag_v1` is one press that turns many times inside one box and is
released once. A task file declares `{"kind": "single_touch_path_drag_v1", "box": {"x", "y",
"width", "height"}, "turns", "min_segment_px", "duration_ms", "corner_hold_ms"}`; source
compilation writes `box` as `box_rect`, in the compiled task operation and in the generated
navigation (an edge to a page, an edge to a page set, a page operation and its destructive
action), as it writes a vertical-brake drag's boxes. Its bounds: the box inside the task's
resolution (`coordinate_space`), `x` and `y` at least 0, `width` and `height` at least 1;
`turns` 1..=30 (the drag has `turns + 2` points, at most `MAX_PATH_DRAG_POINTS` 32);
`min_segment_px` 1..=⌊(max(width, height) − 1) / 2⌋; `duration_ms`
`turns + 1 ..= (turns + 1) × 60 000`; `corner_hold_ms` 0..=60 000. The declaration gate refuses
anything else at package admission with `resource_declaration_invalid` (`InvalidValue` at the
member: the box, `turns`, `min_segment_px`, `duration_ms` or `corner_hold_ms`; the box at its `x`,
`y`, `width` or `height` for a negative place or an empty side), and the kernel's own click check
with `contained_task_operation_invalid`.

The kernel generates the path from the step's action seed (the state of "Touch sampling" above;
seed 0's state without a seed), so a replay from the seed generates the same path:

- the first point is one draw in the box: a centre-hotspot point with the `touch.sampling` keys,
  without them one uniform point (`xorshift64_uniform_rect_v1`);
- each next point, `turns + 1` times, is the first of up to `max_redraws + 1` such draws (one
  without the touch keys) whose Euclidean distance from the previous point is at least
  `min_segment_px` (compared as squared integers); when none is, the box's corner pixel farthest
  from the previous point (`(x, y)`, `(x + width − 1, y)`, `(x, y + height − 1)`,
  `(x + width − 1, y + height − 1)`, the first of equally far ones in this order), which by the
  bound on `min_segment_px` is always far enough, so a generation never fails;
- `duration_ms` is split over the segments in proportion to their lengths in whole pixels (the
  integer square root of the squared length): in order, each segment but the last takes
  ⌊`duration_ms` · length / total length⌋, held within 1..=60 000 ms and within what leaves
  every later segment 1..=60 000 ms (only at the bounds of `duration_ms` does this change a
  share), and the last takes the remainder, so the durations sum to `duration_ms`;
- `corner_hold_ms` is held at every inner corner.

The result is one `InputAction::SingleTouchPathDragV1` holding the box, every point, the segment
durations and the corner hold. It carries no sampling evidence (an earlier 0.12 build's reader
refuses sampling on a path drag), and the input intent records no execution plan, as the drag
with a pause and a brake records none: the action, which the effect intent and the input
intent's provenance hold, is the record (event action `input.swipe`).

A run performs it as one segmented plan: the press at the first point, each segment along the MAA
2.0 curve over its duration (moves of 16 ms, at most 60 per segment), a hold of `corner_hold_ms`
at every inner corner, and one release at the last point. Every input backend that performs
segmented swipes performs it, never as a straight swipe: `nemu_ipc` (on a frame the Runtime
captured, within its input command timeout), MaaTouch and minitouch from the plan's events, and
`adb_shell_input` from the device's Android SDK level 23 on (plan Q18 (a)), which it reads with
`getprop ro.build.version.sdk` when it connects (location `input_sdk_level`; an adb failure of
that read fails the connect as the earlier connect steps' failures do). There a segmented plan, the
path drag and both brake drags alike, is sent as one `adb shell` invocation of `;`-separated
commands: `input motionevent DOWN x y`, each move `input motionevent MOVE x y` after `sleep` of
its wait (seconds with three decimals; no sleep for a wait of 0), each hold a `sleep`, and
`input motionevent UP x y` at the last point, every point first passing the backend's bounds
check; the invocation's timeout covers the plan's waits plus 1 s per motionevent command and 2 s.
Every `input` call starts a process on the device, so the timing is coarse until a device check
measures it. Below level 23, or when the level the device answers is no decimal number, the
backend performs no segmented plan, and the plan is refused with the segmented swipe capability
error (`input_backend_operation_failed`, stage `input_segmented_swipe_capability`) before any
command.

The kernel's drive reader reads the click as a segmented drag, as #411 Lab L2 reads the
vertical-brake drag: exactly its six members, `box_rect` a rectangle of four integers, unsigned
numbers within the bounds above, else `drive_plan_invalid`; no route passes its edge, the online
observation lists its element without an input (`gesture_not_projectable`) after checking its box
lies in the coordinate space, and as a destructive page operation it covers its box. Workflow
#406 T4: actinglab's navigation reader and the Lab bundle read it the same way (exactly its six
members in the compiled form, the box at `x`, `y` >= 0 inside the resolution, the numbers within
the bounds above; anything else is refused with their existing refusals); its page-projection
element in offline `observe` is listed without an input (`gesture_not_projectable`), so `do` on
it is `lab_element_unavailable`; offline `observe` lists its edge in `actions` with `input:
null`; no route of the Lab passes it; the Lab's input port refuses it before any port opens; and
an offline run of a package that holds one reports the path the kernel generated from the run's
seed in `would_click`'s `action` (without `sampling`). A Lab recording declares it
([lab-recording.md](lab-recording.md)). The online Lab does not perform a path drag (B-3).

Workflow #390 LAB-2 item 7: both navigation input readers, the kernel's drive reader and
actinglab's, read an `offset` click `{"kind": "offset", "target_id", "offset": {"x", "y",
"width", "height"}}`, the click a Lab recording generates for `--click` with `--click-follow`
(Workflow #396 REC-4) and source compilation generates for a `rect_move`, of a navigation edge,
a page operation or a control point. It presses the box at the top-left corner of the box its
`target_id` matches plus the offset; for a template with `scales` each of the four numbers is
scaled by the factor it matched at, as a task's `offset` click is (REC-5). An offset whose width
or height is not positive, or a click without a string `target_id`, is refused by the reader.
The online page observation, and so a carrier package of `observe` and `do`
([lab-recording.md](lab-recording.md)), admits a package whose navigation holds one; its element
resolves by `target_evaluation` to that box on the frame observed, a target that did not pass
or matched no template box gives none, and its semantic input is listed as
`{"type": "target_offset", "target_id", "offset"}` until it is resolved. A route passes it like
a `target` edge: the target is evaluated on the current frame and the box's center is tapped.

The named directories describe conventional resource layouts; explicitly selected
pack/pages/navigation/projection filenames also use their native parsers at the
root. Paths are relative to their actual repository or resource subroot. Nested self-owned
roots are supported without identifying a game in the Runtime. Task validation
reads the corresponding `operations/resources.json` and only the JSON
dependencies requested by the shared declaration parser. MAA pair validation
uses the first operation's declared game, matching the existing parser.

Repository provenance (`manifest.yaml`), `.github` configuration, upstream and
archived material, art catalogs (including historical equipment metadata), and
current authoring/reference files have an
explicit `excluded` result. This includes `task.src.json`, split clicks,
components, preparation files, generated operation index/primitives, resource
safety/migration notes, task annotations/catalog, Home-fact templates, recovery
notes and recognition overrides. The formal resource reader consumes the
materialized operation declarations and generated recognition/navigation files.
Adding another program consumer requires mapping its declaration parser.

A repository names the directories of its own non-declaration material, such as its
regression case families, in the root file `declaration-exclusions.json` (Workflow #396
TOOL-2):

```json
{"schema_version": "actingcommand.declaration-exclusions.v1", "directories": ["regression"]}
```

No other member is accepted. `directories` holds 1-64 distinct repository-relative
directories, each written as `/`-separated normal segments (no empty, `.` or `..` segment, no
leading or trailing `/`, no `\`, `:` or control character) of at most 1024 bytes. A selected
path inside one of them, at any depth and compared segment by segment as Git spells it, to
which no declaration parser is mapped (a path that would otherwise fail with "no mapped
parser", or on removal with "no mapped current-reference check") has the `excluded` result
with reason `repository_declared_exclusion`. A mapped family inside a declared directory (for
example a `*.pack.json` or a `control.json`) is still validated, and an unmapped JSON/YAML
file outside every declared directory still fails. The declaration is read from the selected
tree once per run, when the first unmapped path needs it: a repository without it declares
nothing, and a declaration that does not parse fails that path with
`resource_declaration_invalid` and the declaration's own issue (`declaration_file`
`declaration-exclusions.json`, its JSON pointer and reason). Its removal needs no other
document.

Only explicit Git D entries are removal requests; missing added/modified files
fail. For removed operation declarations or JSON dependencies, the reader validates
the remaining tasks and their required JSON in the same operation scope.
Remaining scheduling catalogs must retain their four input documents;
remaining projection metadata retains its pack/pages/navigation inputs; a MAA
pair is present together or absent together. Removal results state this local
reference scope. Unmapped removals fail explicitly.

The adapter bounds each selection to 4096 paths, each document to 16 MiB, the distinct
files a run reads to 64 MiB in total, and the Git path list to 1 MiB. A file counts against
the total once, at its first read: the reader keeps its bytes for the rest of the run and
answers a later read of the same path from them, reading nothing from disk, under that read's
own bound (Workflow #428 RD-BUDGET-1). The answer's `read_bytes` is that count, the bytes read
from disk. The first read of a file that takes the count past 64 MiB fails with
`resource_declaration_invalid`, "declaration read budget exceeded", naming that file.
Relative normal paths are required;
links, reparse points, paths outside the root, unreadable files and exceeded
bounds fail. The task owner's smaller dependency bounds remain effective.

Success uses `actinglab.resource-declarations.v1`, with per-path results, the warnings
(below) and the actual JSON read paths/byte count. Native parser errors retain their reason and
file context. Structured declaration errors retain the shared JSON-pointer details.
Validation does not convert resources, build a package, load image/model bytes,
create an evaluator, detect an environment or acquire a Runtime/device holder.
Production keeps its subsequent asset, reference, admission and execution checks.

### A pool nothing publishes

Workflow #390 nine6 (Alice's nine additions of 2026-10-10, item 6). When the validator reads a
scheduling `pools.json` (selected, or rechecked because a sibling catalog document was removed)
and the document is valid, it checks each `ledger_fact` pool for a producer. A live pool takes
its value only from a reading mark or an adjustment of its key ([resource-readings.md](resource-readings.md),
"Live pools"), and both write an instance fact in the run's instance scope ("Host"), while the
pool reads its key in its own scope. So the pool has a producer when it is of `instance` scope
and some operation `task.json` of the repository declares a `resource_readings` mark whose
`fact_key` or `capacity_fact_key` is the pool's key, or a `resource_adjustments` entry of that
key. The operations are every `<directory>/operations/<task>/task.json` of the repository at any
depth, outside `.git` and the excluded material above (upstream and archived material, art
catalogs, authoring and reference files); a directory of `declaration-exclusions.json` is not
skipped, as a mapped declaration inside it is still validated. The repository is listed and the
operations are read once per run, only when a document has a live pool, within the read
budgets above and at most 262,144 listed entries; a link, an unreadable operation or a mark or
adjustment that does not decode as the contract's declaration fails the run as any declaration
does (`resource_declaration_invalid`, naming the file).

A live pool without a producer is a warning, not a refusal: the document's entry stays `valid`,
the command succeeds, and the answer's `warnings` array (empty when there is none) holds one
`{"code": "resource_pool_producer_missing", "path", "json_pointer", "fact_key"}` per pool, with
the document's path, the pool's pointer (`/pools/<i>`) and its key; actinglab also writes it as
a `WARN actinglab:` developer line on stderr. A pool of `server` or `game` scope always gets it.
A `static_snapshot` pool takes its value from the configuration's `policy.resources` and is not
checked.

## Pages and recognition backends in `task.json`

`pack-containment::source` turns the pages a task names (`entry_page`, `target_page`,
`error_pages`, `scheduling_outcome` terminal pages, `post_admission_ocr` pages, and an
operation's `from`, `to` or `expect_after.page_id`) into generated page definitions. A page is
declared by a template anchor (an `anchors[]` entry whose `id` is the page or starts with
`<page>_`) or by a `page_rules.<page>` entry with a non-empty `required`, `optional` or
`any_of`. No recognition backend is mandatory. A page declared only by its rule gets no
implicit `page/<page>` target: its requirements are exactly the rule's targets, in any
combination of `anchors` and `verify_templates` (template), `color_probes` (color or color
digest), `ocr_targets` (OCR) and `checks` (named checks). A page with an anchor keeps its
`page/<page>` requirement (or the `any_of` group of its `<page>_*` variants, which a positive
rule replaces) and adds the rule's targets. Every generated page needs a `required` target or
an `any_of` group; the page detector refuses one without.

A page rule's `any_of` is an array of groups, each an array of target ids. Workflow #411 B28: an
`any_of` that is no array, or an entry of it that is no array, is refused as before
(`resource_declaration_invalid`, `invalid_type` at that member), and the refusal's outcome names
the shape `any_of` must have: `expected_shape` `array_of_arrays`.

A check that combines backends is either one page rule requiring one target per backend,
usually over the same region, or a named check of the `checks` family (below) that a page
rule or an operation guard references as one target. The page matches only when every
`required` target passes its own threshold, every `any_of` group has a passing target and no
`forbidden` target passes. Located text, value tests and checks holding either are evaluated
lazily (section Task schema `0.9` value tests); the match is the one a full evaluation gives:

```json
{
  "color_probes": [
    {"id": "state/claim_ready", "region": {"mode": "rect", "rect": {"x": 1100, "y": 620, "width": 120, "height": 40}},
     "expected": [250, 210, 60]}
  ],
  "ocr_targets": [
    {"id": "text/claim_ready", "region": {"mode": "rect", "rect": {"x": 1100, "y": 620, "width": 120, "height": 40}},
     "languages": ["en"], "timeout_ms": 1000, "match_mode": "contains", "expected": ["Claim"],
     "case_sensitive": false, "minimum_confidence": 0.8,
     "model_ref": "PP-OCRv6_medium", "model_sha256": "<64 lowercase hex digits of the model>"}
  ],
  "page_rules": {
    "claim_ready": {"required": ["state/claim_ready", "text/claim_ready"]}
  }
}
```

| Backend | Declared in | A target passes when |
| --- | --- | --- |
| Template | `anchors[]`, `verify_templates[]` | its match score reaches its `threshold` (default: the task's `defaults.template_threshold`); with `unique`, no second place lies within its margin (section Task schema `0.9` unique matches); with a mask, only the template pixels it selects are scored (section Task schema `0.9` template masks); with `scales`, the template is searched resampled by each declared factor (section Task schema `0.9` multi-scale templates) |
| Template with color | `anchors[].color_check`, `verify_templates[].color_check` (task schema `0.9`) | one candidate meets the template threshold and the color condition together (`template-relative-color.md`); the color distance is the check's `max_distance`, or the package default when absent; with `alternatives`, the nearest declared color counts (section Task schema `0.9` several expected colors) |
| Color | `color_probes[]` with `expected` | the mean RGB of its region is within the target's `max_distance` of `expected` (with `alternatives`, of the nearest declared color, section Task schema `0.9` several expected colors); when `max_distance` is absent, the package's `defaults.color_max_distance` applies, taken from the entry task's `defaults` (20 when absent) |
| Color digest | `color_probes[]` with `digest` | the `color_digest.v1` digest of its region is within the declared `max_mean_milli` (and `max_cell`, when declared) of the declared cells (`color-digest.md`); there is no default |
| Color share | `color_probes[]` with `share` (task schema `0.9`) | at least `min_milli` thousandths of its region's pixels are within `tolerance` of one of `colors` on each of R, G and B (section Task schema `0.9` a share of an area's pixels); there is no default |
| OCR | `ocr_targets[]` | the recognized text matches one `expected` value under `match_mode` and `case_sensitive`, with confidence at least `minimum_confidence`; with `preprocess`, the provider reads the target's region after its chain (section Task schema `0.9` recognition preprocessing) |
| Located text | `ocr_targets[]` with `locate` (task schema `0.9`) | one block read in the region matches one `expected` value under `match_mode` after the identity normalization, with confidence at least `minimum_confidence`, and lies in a declared cell when `cells` is declared (`ocr-fields.md`, section Located text); with `unique`, no other matching block lies within its margin |
| Check | `checks[]` | `all_of`: every member passes; `any_of`: at least one member passes. Every member is evaluated with its own threshold (`selection-graph.md`, section Checks) |
| Value test | `checks[]` with `value_test` (task schema `0.9`) | both sides read, and the left value compared with the right one holds; `parses` needs only the left side to read (section Task schema `0.9` value tests) |

Workflow #392 RM-1 (0.12.141): on a frame the display adapter resampled to the package's base (a
device larger than the base), a template or template-with-color target of a package whose
`defaults.match_metric` is `ccoeff_normed`, none of whose candidates reaches its threshold in gray,
is compared once more with the frame's region and the template both smoothed, at the same
threshold, and passes when that comparison reaches it; a `forbidden` target found so counts as
present, and a color condition is still read on the frame's own pixels; a candidate that reached
the threshold in gray and failed its color, floor or `unique` is not compared again
([display-adapter.md](display-adapter.md), section 8, "A second comparison on a resampled frame").
A package that compares by `ccorr_normed`, the default when it declares no metric, is judged as
before on every frame. A `repeated_anchor` anchor's instances and a candidate layout's features
read at an offset and its pool are compared once, as before. Nothing in a package declares it, and
a frame of the base's size is judged as before.

### A box's display anchor

Workflow #522 S4b (0.12.170, `package` 49; [display-adapter.md](display-adapter.md), sections 3,
4 and 8). A recognition target with a box of its own may write `display_anchor`, the anchor the
game moves that box with on a display of another shape than the base: one of the nine words
`top_left`, `top`, `top_right`, `left`, `center`, `right`, `bottom_left`, `bottom`, `bottom_right`
(across, the `left` words keep to the start, `top`, `center` and `bottom` to the middle, the
`right` words to the end; down, the `top` words to the start, `left`, `center` and `right` to the
middle, the `bottom` words to the end). In a task file it stands on an `anchors[]`,
`verify_templates[]`, `color_probes[]` (any kind) or `ocr_targets[]` entry whose `region` is of
the mode `rect`, and on such an entry's `color_check` whose region is a rectangle; a colour check
without one of its own takes its entry's. Each field of a reading or a field list is an OCR target
of its own and writes its own. The derived recognition pack carries the member as written, on the
target (a `template`, `color`, `color_digest`, `color_share`, `ocr` or `nn` target whose `region` is
four numbers) and on its `color_check`; a target without it derives byte for byte as before. A value that is no
text is `InvalidType`, a word outside the nine `InvalidValue`, and the member beside a `full_frame`
region, a region relative to a match (`template_relative`, between two templates) or a colour check
relative to its template `UnconsumedField`, each at the member. Workflow #522 S4c: on a translated
display the target's `click`, and every input that follows a box found of it (a `target`,
`target_center` or `offset` click, a `rect_move`), take its anchor too ([display-adapter.md](display-adapter.md),
section 10, "Found boxes"). A loading copy's target
(`resources/loading.json`) takes none in this slice (`UnconsumedField`). A target's `click` (a bare
rectangle), an operation and a control point themselves, a check, a value test, a candidate layout
and a scan keep their members, so the name there is `UnknownField` as before (a candidate layout
takes it from Workflow #522 S4e, below). A package that writes
the member needs `package` 49 ([component-interfaces.md](component-interfaces.md)); one that does
not keeps its revision.

Workflow #522 S4d (`package` 51; [display-adapter.md](display-adapter.md), sections 10 and 11): an
input with a box or a point of its own may name its anchor too. A click of the kinds `point`,
`rect`, `specific_rect`, `long_press`, `long_tap`, `drag` and
`single_touch_drag_with_vertical_brake_v1` writes `display_anchor` in the click itself, one word for
the whole click (its point, its box, a drag's two ends, a vertical-brake drag's press and corner);
so may a navigation edge's, a page operation's and a control point's `click` of the kinds `point`,
`rect`, `specific_rect`, `long_press`, `long_tap` and `drag` (the operations a source's task file
declares carry it into the navigation they derive). A recognition target with a `click` names that
click's own anchor beside it, `click_display_anchor` (in a task file an `ocr_targets[]` entry; in a
recognition pack a `color`, `ocr` or `nn` target), since its `display_anchor` names the anchor of
its `region`; a click without it takes the target's, and a target without either is placed as
before. A word outside the nine is `InvalidValue` and a value that is no text `InvalidType`; the
member on a click that follows a found box (`target`, `target_center`, `offset`, or a click its
operation's own `rect_move` turns into an offset), on a path drag, on a navigation click of a
segmented drag, on one end of a navigation drag, and `click_display_anchor` beside no `click`, are
`UnconsumedField`, each at the member. A `rect_move` the operation does not write but takes from a
template's source (its own template's, its verify template's or its `from` page anchor's) turns the
click into an offset only when the source is compiled, and the compilation refuses the member there
(`package_invalid`, naming the operation). A package that writes either needs `package` 51; one
that does not keeps its revision.

Workflow #522 S4e (0.12.183, `package` 55; the coordinator's rulings of 12-20 on anchored scans;
[display-adapter.md](display-adapter.md), sections 3, 4 and 8): a `candidate_layouts[]` entry of
either kind may write `display_anchor`, one word for the whole layout: its slots' `rect`, its
`readable_band` and its `shared_ocr` rectangle move with it, and so do the `track.area` and every
drag of a scan of it (a select step's or a `read_list` step's). The derived recognition pack carries
it on the layout, last; a layout without it derives byte for byte as before. A word outside the nine
is `InvalidValue` and a value that is no text `InvalidType`, at the member; the scan's drags follow
its tracking area, so `display_anchor` on a scan's `track`, `advance`, `reposition` or a seek's
`within_page` is `UnconsumedField`, and on a slot, a feature or a shared read `UnknownField`, as
before. A layout's `click`, `instance_rect` and its features' offsets keep to the found anchor.
Fix round 1 (items 10 to 13): every tap placed from the layout or its scan is read and tapped by the
same map: the tap of the selected candidate (a slot's `click`, or a `repeated_anchor` layout's
`click` placed from its found anchor, which goes back to the base in the anchor's zones) and a
scan's page flip (`advance.rect`, `advance.back_rect`, `reposition.rect`, `reposition.back_rect`)
take the layout's anchor; each such box must lie wholly inside the scale frame where the anchor
places it (`outside_frame` at `display_input_map`, nothing sent) and its sampling region carries
the anchor. An operation's own click keeps the anchor it declares of its own (Workflow #522 S4d). A
package that writes it needs `package` 55; one that does not keeps its revision.

### Pack schema `0.7` declarations

Task schemas `0.6` through `0.9` accept the following declarations without a schema change.
An older task schema refuses each of them with `UnconsumedField` at its pointer. A source that
uses none of them derives every document byte for byte as before.

| Declaration | Rule |
| --- | --- |
| `checks[]` | `{"id", "all_of": [...]}` or `{"id", "any_of": [...]}`: exactly one of the two, with 2 to 8 distinct member IDs. Each member is a template, color, color digest, color share, OCR or NN target or a value test of the derived pack, never another `all_of` or `any_of` check. Task schema `0.9` also accepts `{"id", "value_test": {...}}` (section Task schema `0.9` value tests). |
| `color_probes[].max_distance`, `anchors[].color_check.max_distance` | Optional finite number `>= 0`, the target's own color threshold. |
| `color_probes[].digest` | A color digest entry (`color-digest.md`, section Package declaration). A color probe declares exactly one of `expected`, `digest` and (task schema `0.9`) `share`; a digest entry has no `max_distance`. |
| `operations[].guard.check` | A string naming the check, or (task schema `0.9`) the value test, that guards the input; the guard evaluates its `target_id`, which is that check. |
| `candidate_layouts[]` | `{"id", "page_id", "kind": "fixed_slots", "features": [...], "slots": [...]}`: the candidate layouts of a page the task declares (`selection-graph.md`, section Candidate layouts, Source declaration). Each slot's `rect` and `click` lie inside the task's `coordinate_space`; each slot target is a template, color, color digest, color share, check, OCR or NN target of the derived pack, and a `measure_milli` feature never reads a check. |
| `operations[].select` | `{"layout_id", "policy": {"path": "policies/<name>.json"}}`, the operation's only effect, with a declared `guard` of any accepted kind, an `expect_after` and no trusted coordinate (`selection-graph.md`, section Select step). The layout is one the task declares on the step's `from` page; the policy document is read as a selection-policy document and applies to the layout. A `sha256` the policy may still declare is optional and ignored, whatever its value (Workflow #336 PKG-S2). |

A check, like a color digest or a color share, is never clicked and never locates anything. `guard.check`
requires the guard target to be a `composite` or (Workflow #396 REC-6) `value_test` target. `guard.color_probe` accepts a color, a
color digest or a color share target. A `target` or `offset` click requires a template guard
(`guard.verify_template`) or a located-text guard (`guard.verify_text`, below); a
`target_center` click requires a template guard.

### Task schema `0.9` located text

Workflow #396 REC-1. Task schema `0.9` accepts the following declarations; an older task
schema refuses each with `UnconsumedField` at its pointer. A source that uses neither
derives every document byte for byte as before; one that uses `locate` derives pack schema
`0.7`.

| Declaration | Rule |
| --- | --- |
| `ocr_targets[].locate` | `{"normalize": "identity_v1", "blocks": "detect" \| "region", "line_merge"?, "cells"?}` (`ocr-fields.md`, section Located text). The target is never an OCR field or reading target, an OCR relative anchor, a candidate layout slot target or feature, nor declares `target_consensus`; its region is never one between two templates (`InvalidValue` at `/targets/<i>/locate`). |
| `operations[].guard.verify_text` | A string naming the guard's own `target_id`, a locate OCR target. The guard evaluates that target; a `target` or `offset` click takes the found cell, or block, as its box; `target_center` is refused. |

### Task schema `0.9` value tests

Workflow #396 REC-6. A task schema `0.9` `checks[]` entry may declare a value test instead of
members; an older task schema refuses `value_test` with `UnconsumedField`, and an entry that
declares it beside `all_of` or `any_of` is refused at that member. It derives a recognition pack
schema `0.7` target of type `value_test` with the same `left`, `op` and `right`; an older pack
schema refuses the type. A source that declares none derives every document byte for byte as
before.

```json
{"id": "chk/count_matches_remaining",
 "value_test": {
   "left":  {"target_id": "ocr/count", "trim": "whitespace_v1",
             "value": {"type": "unsigned_integer", "format": "ascii_decimal", "min": 0, "max": 999}},
   "op": "eq",
   "right": {"target_id": "ocr/remaining", "trim": "whitespace_all_v1",
             "value": {"type": "unsigned_integer", "format": "current_capacity", "min": 0, "max": 999},
             "part": "current", "mul": 1, "add": 0}}}
```

| Member | Rule |
| --- | --- |
| a side (`left`, an operand `right`) | `target_id` names an OCR target of the pack without `locate` and without `target_consensus`; `trim` is `whitespace_v1` (both ends, as `str::trim`) or `whitespace_all_v1` (every Unicode whitespace character: `1 / 3` reads `1/3`); `value` is `{"type": "unsigned_integer", "min", "max", "format"?}` with `min <= max` and a format of the shared parser (`ocr-fields.md`, default `ascii_decimal`); `part` (`current` or `capacity`) is required with `current_capacity` and refused with any other format |
| `op` | `eq`, `ne`, `lt`, `le`, `gt`, `ge` or `parses`; `parses` has no `right` (`UnconsumedField`), every other `op` requires one (`MissingField`) |
| `right` | `{"const": n}` with `0 <= n <= 2^53-1`, or another side with `mul` (1 to 1,000,000) and `add` (`-(2^53-1)` to `2^53-1`), both required; `mul` and `add` are refused on `left` |
| a side's `value.dictionary` | optional (Workflow #411 B1): the number's dictionary ([ocr-fields.md](ocr-fields.md), the paragraph of Workflow #411 B1), `InvalidValue` at the refused member below `…/value/dictionary` |
| a side's `agreement` | optional (Workflow #411 B1): `{"frames", "interval_ms", "k"?}` with `frames` 2 to 5, `interval_ms` 1 to 1000, equal to the interval of every other agreement and multi-frame `target_consensus` declaration of the pack, and `k` 1 to `frames` (`frames` when absent); `InvalidValue` at `…/agreement/frames`, `…/agreement/k` or `…/agreement/interval_ms` |

Each side reads its OCR target once per request and frame, within the text read budget of its
consumer (`ocr-fields.md`, section Located text), trims the text and parses it with the shared
`OcrUnsignedIntegerFormat` parser; the declared part must lie in `min..=max`, and the read's
confidence must be present and at least the OCR target's `minimum_confidence`. The right value
is the read value times `mul` plus `add`; both sides compare as 128-bit integers, without
overflow. A side that does not read fails the test with `failure` `value_test_unresolved`
(`target_id`, `value_side` `left` or `right`, the left side first, and `value_problem`
`empty`, `invalid`, `overflow`, `out_of_range`, `region_unresolved` or `low_confidence`); a
comparison that does not hold fails it with `value_test_not_met` (`target_id`, `value_op`). A
provider failure is an evaluation error. The read text and values travel only in the value
test's evidence (`value_test`: each side's `target_id`, `raw_text`, `value` or `problem`, `op`,
the right side as `{"kind": "const", "const"}` or `{"kind": "operand", "operand", "mul", "add"}`,
and `passed`) on its evaluation and on the task diagnostic target row; a projection treats a
value test, and a check holding one, as personal when a side's OCR target is personal, and
redacts that evidence.

Workflow #411 B1 (register §1.163). A side's dictionary is applied after the trim and before
the parser; `raw_text` stays as read and `value` shows the substitution. A test whose side
declares an `agreement` is read on each of its last `frames` frames (the most any of its sides
declares), oldest first, both sides on each, and each such evaluation is recorded in the task
diagnostic stream as a sample of the test with the guard phase `agreement_sample` (register
§1.153 LR-6). A side with an agreement then has the one value read on at least `k` of its last
`frames` frames; otherwise it is unread with `value_problem` `no_agreement` (LR-5; the side's
evidence carries that problem, the frames' evidence their texts), so a page rule that requires
the test does not match and a guard on it refuses its input (`contained_task_guard_refused`,
`cause=value_test_unresolved`). A side without an agreement has its read on the current frame.
The test is sampled as a target under target consensus is
([business-identity-consensus.md](business-identity-consensus.md), "Finite consensus"): every
observation of the task takes its frames, and like such a target it is not a `when` target. A
provider failure on any frame is an evaluation error, as on one frame. Without a dictionary and
an agreement a value test is evaluated, and its evidence recorded, as before. Both members join
`package` revision 6, declared at the end of the B train.

A value test may stand in a page rule's `required`, `any_of` and `optional`, as a member of a
check, and as an operation's `guard.check` (directly or through a check); a guard whose value
test does not pass refuses its input (`contained_task_guard_refused`, the code as its `cause=`
token). In `forbidden`, directly or through a check, it is refused at the page set's
`/pages/<i>/forbidden/<j>` (`InvalidValue`): a test that cannot read does not pass, which there
would let the page match unseen; declare the opposite comparison in `required` instead. A value
test is never clicked, locates nothing, and is refused as a candidate layout slot target or
feature and with `target_consensus`.

Workflow #390 R-10. An OCR target whose region is `template_relative` (`ocr-fields.md`) cannot
be evaluated while its anchor template does not pass: wherever its pass or fail is asked (a page
rule, a member of a check, `guard.target_id`, `guard.check`) it did not pass, with `failure`
`ocr_region_unresolved` and its region evidence (`unresolved` `anchor_not_matched`), and calls
no provider. In `required` its page does not match, in `any_of` it is one member that did not
pass, and a guard on it refuses its input (`contained_task_guard_refused`); every other page of
the frame is recognized as before. In `forbidden`, directly or as a member of a check, such a
target is admitted only when its anchor template stands directly in the same page's
`required`; otherwise it is refused at the page set's `/pages/<i>/forbidden/<j>`
(`InvalidValue`), for the reason a value test is: without its anchor it would let the page match
unseen. With the anchor required, a missing anchor rules the page out through `required`, and a
present one evaluates the text as usual (the text present rules the page out). An anchor inside
a required check does not count. A region between two templates (`ocr-fields.md`, "A region
between two templates") does not pass either when it cannot be placed (`anchor_not_matched`,
`region_too_narrow`), which two templates found elsewhere may be with both anchors required, so in
`forbidden`, directly or as a member of a check, it is always refused (`InvalidValue` at
`/pages/<i>/forbidden/<j>`).

A page recognition evaluates each page's immediate targets first, in the order `required`,
`any_of`, `optional`, `forbidden`. Its lazy targets (located text, value tests and checks
holding either) follow in the order `required`, `any_of`, `forbidden`, `optional`, and only
while the page can still match: once an immediate `required` target failed, an `any_of` group
of immediate targets all failed, an immediate `forbidden` target passed, or a lazy `required`
target failed, every remaining lazy target is skipped. A skipped target did not pass, calls no
provider and carries `skipped` (`page_unmatched`) on its page result and task diagnostic row,
with no evidence. The page results keep the declared order, and the match, including a frame
that matches more than one page, is the one a full evaluation gives.

### Task schema `0.9` unique matches

Workflow #396 REC-2. Task schema `0.9` accepts `"unique": {"margin_milli": n}` on
`anchors[]`, `verify_templates[]` and `ocr_targets[]` entries; an older task schema refuses it
with `UnconsumedField` at its pointer. It passes to the derived target as declared, and a
source that uses it derives pack schema `0.7`; a source that does not derives every document
byte for byte as before. In the recognition pack, `unique` is a member of a template target or
of an OCR target that declares `locate`; another target, or a pack schema before `0.7`,
refuses it with `UnconsumedField`. `margin_milli` is required (`MissingField`), an integer
(`InvalidType`) from 1 to 1000 (`InvalidValue`); there is no default.

The declaration holds wherever the target is evaluated: page rules, guards, clicks, OCR
anchors, checks and candidate layout slots. The one exception is an anchor of an OCR region
between two templates: there any second place that reaches the template's bar fails it, whatever
its margin (`ocr-fields.md`, "A region between two templates"). A candidate layout feature read
at an offset and a `repeated_anchor` anchor (`candidate-projection.md`) check no second place,
so a template that declares `unique` is refused in either role when the evaluator is built, at
the feature's `target` or the layout's `anchor`. A target that would pass fails when a second place
scores at least the best match's score minus `margin_milli`. Scores are compared in milli,
rounded down: a template's normalized match score under its own metric, a text block's
confidence (0 when absent).

- **Template.** The best match is found by the target's ordinary rules: the highest score,
  with the target's threshold and color check (`template-relative-color.md` for a relative
  color, which picks the highest joint candidate). A second place is a position whose box
  does not intersect the best match's box, that meets the target's own acceptance condition
  (a relative color is checked at each position; an absolute color holds for all positions
  alike) and scores within the margin; a score below the threshold counts when it is within
  the margin. Without a relative color, a margin of 1000 therefore fails whenever the search
  region holds a second box that does not overlap the best one.
- **Located text.** A second place is another block whose text matches an `expected` value
  (`ocr-fields.md`, section Located text), whether its confidence reaches
  `minimum_confidence` or not, and whatever its cell. A detection with more boxes than the
  model folder's `max_boxes` fails the target with `text_read_blocks_truncated`, since the
  dropped boxes could hold a second place.

A second place makes the target fail with `failure` `target_match_not_unique` (`target_id`,
`target_kind` `template` or `ocr`, `score_milli`, `second_score_milli`, `margin_milli`): a
guard refuses its input (`contained_task_guard_refused`, the code as its `cause=` token) and a
page rule does not hold. A target that declares `unique` and otherwise passes carries
`uniqueness` (`score_milli`, `margin_milli`, and `second_score_milli` and `second_rect` when a
second place exists) on its evaluation and on the task diagnostic target row.

A template that declares `unique` is scored at every position of its search region from exact
integer sums, `full_frame` included: the products `sum(T * I)` by an FFT cross-correlation
rounded to integers, or directly when that is cheaper, and the window sums from the exact
integral images. Its scores are bit for bit the direct scorer's; for `ccorr_normed` they can
differ from the default search in the last bit, and a large region can find the true best
that the default coarse search misses, so authors calibrate thresholds again with the same
engine. Admission sets no limit on the search's work. The search keeps the five-second limit;
past it, evaluation fails with `target_match_search_incomplete` (`target_id`, `timeout_ms`)
and the target never passes on a partial search: a guard's evaluation fails
(`contained_task_guard_evaluation_failed`, the code as its `cause=` token). The joint
relative-color search and the `ccoeff_normed` search of a bounded region use the same exact
scores for every target, with their results unchanged.

### Task schema `0.9` template masks, `verify_templates` color checks and the threshold floor

Workflow #396 REC-7. Task schema `0.9` accepts a gray-range mask on `anchors[]` and
`verify_templates[]` entries: the MAA form `"maskRange": [lower, upper]` or the object
`"mask": {"type": "range", "lower", "upper"}`, one of the two, with integer bounds from 0 to 255 and
`lower <= upper` (`InvalidType` or `InvalidValue` at the offending member; `InvalidValue` at
`maskRange` when both forms are declared). An older task schema refuses either with
`UnconsumedField`, and operations still refuse both. Both forms derive the template target's
`"mask": {"type": "range", "lower", "upper"}`, and a source that uses a mask derives pack schema
`0.7`; a source that does not derives every document byte for byte as before. In the
recognition pack, schema `0.7` accepts a template `mask` of `type` `range` only (another `type`
is `InvalidValue` at `/targets/<i>/mask/type`, bounds outside 0..=255 or `lower > upper`
`InvalidValue`); schema `0.6` still refuses every mask with `UnconsumedField`, and schemas `0.1` to
`0.5` keep loading one as a semantic this build cannot evaluate.

A template pixel whose gray value, as every search reads the template, lies in
`lower..=upper` is scored, and every other pixel is ignored. Over the `n` selected pixels,
`ccorr_normed = sum_m(T*I) / sqrt(sum_m(T^2) * sum_m(I^2))` and
`ccoeff_normed = (sum_m(T*I) - sum_m(T) * sum_m(I) / n) / sqrt((sum_m(T^2) - sum_m(T)^2 / n) * (sum_m(I^2) - sum_m(I)^2 / n))`,
0 when the denominator is 0. A masked template is scored on the exact score map (section Task
schema `0.9` unique matches): the three sums stay exact integers, summed directly or by FFT
cross-correlations rounded to integers. Its search keeps the five-second limit; past it,
evaluation fails with `target_match_search_incomplete` at the stage `target_match_exact`
(`target_match_unique` when the target also declares `unique`). The mask holds wherever the
target is evaluated (page rules, guards, clicks, OCR anchors, checks, `target_consensus`,
candidate layout slots and, since 0.12.43 (Workflow #404 FS-1), a `repeated_anchor` layout's
anchor, whose enumeration scores the masked pixels at every position on the exact score map) and
combines with `color_check` and `unique`. A candidate layout feature read at an offset is
searched over every template pixel, so a masked template is refused in that role when the
evaluator is built; template-region batch evaluation refuses a masked target too.

For resource authors: a page rule scores every position of its template exactly, whatever the
search's size, only when the template declares `mask`, `unique` or `scales`, a
`template_relative` `color_check` or `luma_floor`; without them a search above the coarse-search
size (50,000,000 multiply-adds, any template of 8×8 pixels or more over a whole 1280×720 frame)
takes the downsampled pyramid, which may miss a match that a
`repeated_anchor` layout's exact enumeration of the same template finds, so a whole-frame
marker that a page rule and a layout share declares `mask` (or `scales`, or a
`template_relative` `color_check`; a layout's anchor may declare neither `unique` nor
`luma_floor`).

Task schema `0.9` `verify_templates[]` entries take `color_check` as `anchors[]` entries do:
absolute or `template_relative`, with an optional `max_distance` (`template-relative-color.md`).
An older task schema refuses it with `UnconsumedField`. The derived template target carries the
check, so a guard whose `verify_template` names that target checks the color with the template.

Where a package is admitted with its bytes (the Runtime, `actinglab package digest` and
`actinglab package bundle`), admission reads the template of every target this build can
evaluate; the declaration gate and metadata-only validation read no image.

- A mask selects at least 16 template pixels (a contract constant), and under `ccoeff_normed`
  they are not all of one value.
- Under `ccorr_normed` (the pack's `defaults.match_metric`, or the Runtime default), a threshold
  above 0 is at least the template's flat-field score in milli plus 50
  (`TEMPLATE_FLAT_FIELD_MARGIN_MILLI`, a contract constant). The flat-field score is
  `sum(T) / sqrt(n * sum(T^2))` over the scored pixels (the masked ones when the target declares a
  mask), the score of the template at any region of one non-zero brightness, in milli rounded
  down, and 0 for a template whose scored pixels are all black. A threshold of 0 declares a target
  that always passes and is not checked; `ccoeff_normed` scores a region of one brightness 0 and
  has no floor.

A refusal is `resource_declaration_invalid`, reason `InvalidValue`, at the recognition pack's
`/targets/<i>/mask`, or at the threshold in effect: `/targets/<i>/threshold`, or
`/defaults/template_threshold` when the target declares none. A pack derived from source writes
every template's threshold on its target, so the refusal names the derived pack's target; the
developer text names every template below its floor with its ID, `flat_score_milli` and floor.
This rule refuses packages that were admitted before it: run `actinglab package bundle` over a
resource repository before deploying a build that has it.

Color digest and check IDs share one namespace with every other target ID. The same ID with
an identical definition, repeated by several tasks, is kept once; any other reuse of the ID
is refused at the digest or check entry that reuses it (`/color_probes/<i>/id`,
`/checks/<i>/id`), whichever family declared the ID first. The older families keep their
first-declaration rule among themselves.

Candidate layout IDs have their own namespace. The same layout ID with an identical derived
definition, repeated by several tasks, is kept once; any other reuse is refused at
`/candidate_layouts/<i>/id`.

Refusals carry the task's `task.json` and the JSON pointer of the offending field, with the
reason `InvalidValue`, `InvalidType`, `MissingField`, `UnknownField` or `UnconsumedField`. A
check member that is not a target of the derived pack, or is another check, is refused at
`/checks/<i>/all_of/<j>` (or `any_of`). Every check of the selected tasks needs its members in
the same build. A candidate layout's structure and rectangles are checked by the declaration
gate; its page is refused at `/candidate_layouts/<i>/page_id` when the declaring task does not
declare that page, and a slot target that is not an evaluable target of the derived pack at
`/candidate_layouts/<i>/slots/<k>/targets/<name>`. Every layout of the selected tasks needs its
targets in the same build. The derived layout names its page by the full page-set ID
`<game>/<page>`.

Only `pack.json` is written at schema `0.7`, and only when it holds a `composite`,
`color_digest` or (task schema `0.9`) `value_test` or `color_share` target, a per-target `max_distance`, (task
schema `0.9`) color `alternatives` or a candidate layout. The page set,
navigation, operation index and primitives stay at `0.6`.

A select step's refusals name the task's `task.json` (`/operations/<i>/select/…`, its `guard`,
`expect_after` or `unguarded_trusted_coordinate`) or the policy document itself (the document, `/applies_to/candidate_layout_id`,
`/fields/<j>/name`, `/fields/<j>/value_type`, `/selection/required_count`). A select step is no
navigation edge and no page operation; its primitive has `click: null`, its declared `guard`
and the `select` object, and the sealed task keeps `select` and the declared guard.

### Task schema `0.9` multi-scale templates

Workflow #396 REC-5 (REC-M v1.2.1 §7). Task schema `0.9` accepts
`"scales": {"factors_milli": [...]}` on `anchors[]` and `verify_templates[]` entries; an older
task schema refuses it with `UnconsumedField`, and operations do not take it. It passes to the
derived template target as declared, and a source that uses it derives pack schema `0.7`; a
source that does not derives every document byte for byte as before. In the recognition pack,
schema `0.7` template targets accept it; an older pack schema refuses it with `UnconsumedField`
at `/targets/<i>/scales`. `factors_milli` is required (`MissingField`), an array (`InvalidType`)
of 1 to 4 integers (`InvalidType` for another value), each from 500 to 2000 and none repeated
(`InvalidValue` at `/targets/<i>/scales/factors_milli/<k>`; at the array for another count).
There is no default and the factors are the package's: a factor describes the interface's own
zoom in the package's base coordinates, never a device resolution, and the frame is converted
to the base coordinates before any template is resampled.

```json
{"id": "icon/a", "template": "assets/a.png", "region": {"x": 0, "y": 80, "width": 1280, "height": 560},
 "threshold": 0.88, "scales": {"factors_milli": [1000, 750]}}
```

The template's gray image is resampled to `round(width * f / 1000)` by
`round(height * f / 1000)` pixels (rounded half up) for each factor `f` with the resampling
primitive of `actingcommand-recognition` (`resample`: an axis that shrinks averages areas, an
axis that grows or keeps its length interpolates linearly between pixel centres; 16.16
fixed-point weights; each value rounded half up; the same bytes on every host; Workflow #392
converts frames with the same primitive). Every resampled template is scored over the target's
region on the exact score map (section Task schema `0.9` unique matches), with the region's
transforms shared by every factor and one five-second search limit for all of them. The highest
score wins; an equal score keeps the earlier factor in the list, then the earlier `(y, x)`
position. Only `[1000]` scores like a target without `scales` wherever that target is already
scored exactly (`ccoeff_normed` on a region below the coarse-search size, a relative color, a
mask or `unique`); a `ccorr_normed` target is then scored exactly as the direct scorer scores
it, as a target that declares `unique` is.

The match's box is the resampled template's, and the factor it hit at scales the package
lengths that hang on the match, each `(|v| * f + 500) div 1000` with the sign of `v`, a width or
height at least 1: a relative color region (`template-relative-color.md`), a
`template_relative` OCR region whose anchor declares `scales` (`ocr-fields.md`; a field's box in
section Task schema `0.9` fields tasks there) and a click
`offset` (a `target` click takes the resampled box itself). With `unique`, a position at
another factor whose box does not intersect the best one is a second place like any other. A
mask applies to each resampled template's gray values. The evaluation and the task diagnostic
target row carry the factor as the template's `scale_milli`; a target without `scales` carries
none.

A target that declares `scales` is refused when the evaluator is built as a `target_consensus`
target (each frame would take its own factor) or as a candidate layout feature read at an
offset (it searches the template as declared), and template-region batch evaluation refuses it
too. Since 0.12.43 (Workflow #404 FS-1) a `repeated_anchor` layout's anchor may declare it: the
enumeration searches every factor, merges their matches and suppresses overlaps across them,
and each instance's `instance_rect`, `click` and feature offsets scale with the factor its
match hit, as the lengths above do ([selection-graph.md](selection-graph.md), section Pack
schema `0.7`); a select over a scan refuses such an anchor. Where a package is admitted with
its bytes, every resampled
template keeps at least 4 pixels a side (`TEMPLATE_SCALED_MIN_SIDE`, a contract constant) and
fits its region (its rectangle, or the coordinate space for `full_frame`), with
`resource_declaration_invalid` (`InvalidValue`) at `/targets/<i>/scales/factors_milli/<k>`
otherwise; the mask minimum and the `ccorr_normed` threshold floor (section Task schema `0.9`
template masks) hold for each resampled template, whose floor refusal names its `scale_milli`.

### Task schema `0.9` several expected colors

Workflow #411 B3 (Alice's reading (a), 2026-10-20). Task schema `0.9` accepts `alternatives`,
1 to 7 colors `[r, g, b]` besides `expected`, on a `color_probes[]` entry that declares
`expected` and on the `color_check` of `anchors[]` and `verify_templates[]` entries. An older
task schema refuses it with `UnconsumedField`, and so does a digest entry. The declaration gate
refuses, at `…/alternatives`, a value that is no array with `InvalidType`, and with
`InvalidValue` no color or more than 7, a color that is not three integers from 0 to 255, a
color listed twice and a copy of `expected`. It passes to the derived `color` target or
`color_check` as declared, and a source that uses it derives pack schema `0.7`; a source that
does not derives every document byte for byte as before. In the recognition pack, schema `0.7`
`color` targets and `color_check` objects accept it, an older pack schema refuses it as an
unknown field, and the evaluator refuses the same counts, repeats and copies when the pack
loads.

```json
{"id": "state/card", "region": {"mode": "rect", "rect": {"x": 40, "y": 300, "width": 12, "height": 12}},
 "expected": [60, 110, 220], "alternatives": [[150, 70, 210], [230, 180, 50]], "max_distance": 30}
```

One rule decides every color: a color probe, a template's absolute or relative `color_check`
and the `repeated_anchor` anchor's color predicate (`selection-graph.md`, section Candidate
layouts). The region's mean color is measured against `expected` and then each
alternative in order; the nearest of them, the earliest among equal distances, is the matched
color, and the region passes when its distance is within the one `max_distance` (the package
default when absent). In the joint template and relative color search
(`template-relative-color.md`) any declared color qualifies a candidate. No outcome code is
added: a region within no color's distance fails as a single color does. The color evidence
names the matched color as `expected` with its `distance`, so the persisted task diagnostic
keeps its shape; the read-only and Lab evaluation output also give `expected_index`, 0 for
`expected` and `n` for the `n`th alternative, when the probe or check declares alternatives. A
probe or check without `alternatives` evaluates exactly as before. The member belongs to package
interface revision 6, declared at the end of the 0.12.x B train; until then it is admitted by
code.

### Task schema `0.9` a share of an area's pixels

`package` 58. A `color` probe judges the mean color of its region, so whatever covers part of the
region, a glyph over the block, a column of the edge, moves the mean and with it the verdict.
Task schema `0.9` accepts `share` on a `color_probes[]` entry in place of `expected`: how much of the
region is near a few colors. An older task schema refuses it with `UnconsumedField`.

```json
{"id": "state/tab_on", "region": {"mode": "rect", "rect": {"x": 604, "y": 96, "width": 40, "height": 20}},
 "share": {"colors": [[250, 210, 60]], "tolerance": 16, "min_milli": 700}}
```

- A pixel is near when the difference to at least one of `colors` is at most `tolerance` on each of
  R, G and B, which is what `keep_colors` keeps ([recognition-preprocess.md](recognition-preprocess.md)).
- The share is `floor(1000 * near pixels / pixels)`, and the target passes when it is at least
  `min_milli`. Everything is integer arithmetic; the same frame gives the same answer on every host.
- The derived target is `{"type": "color_share", "id", "region", "colors", "tolerance",
  "min_milli"}`, with `display_anchor` when the entry writes it; a source that uses it derives pack
  schema `0.7`, and a source that does not derives every document byte for byte as before.
- Every evaluation gives its numbers, `region`, `pixels`, `near_pixels`, `share_milli`, `min_milli`,
  `colors`, `tolerance` and `median` (the region's per-channel median), passed or not: in the task
  diagnostic's target row ([task-diagnostic-stream.md](task-diagnostic-stream.md), `color_share`)
  and in the offline readers' `evaluation`. A median beside a declared color says that the least
  share or the place is a little off; another color's, that the thing is not there. A target that
  does not pass carries no failure code, as a color's does not.

Nothing has a default. The Lab's `color probe` measures all of it on saved frames
([actinglab-capabilities.md](actinglab-capabilities.md), "Colors of an area"); 16 and 700 are a start.
A gradient takes several colors, not a wider tolerance.

| Pointer below `/color_probes/<i>` | Refused | Reason |
| --- | --- | --- |
| `/share` | an older task schema | `UnconsumedField` |
| `/share` | beside `expected` or `digest` | `InvalidValue` |
| `/max_distance`, `/alternatives` | written on the entry | `UnconsumedField` |
| `/region/mode` | not `rect` | `InvalidValue` |
| `/region/rect` | not inside `coordinate_space`; a negative origin or a size below 1, at its member | `InvalidValue` |
| `/share/colors` | no array (`InvalidType`); none or more than 8, or one listed twice; a color that is not three integers from 0 to 255, at the color | `InvalidValue` |
| `/share/tolerance` | no unsigned integer (`InvalidType`); above 32 | `InvalidValue` |
| `/share/min_milli` | no unsigned integer (`InvalidType`); outside 1 to 999 | `InvalidValue` |
| `/share/min_milli` | lost by one pixel: `1000 (w - 1)(h - 1) < min_milli * w * h` for a region of `w` by `h` | `InvalidValue` |
| `/share/<member>` | left out (`MissingField`); another one | `UnknownField` |

The recognition pack's reader holds a `color_share` target to the same rules
(`actingcommand_recognition::color_area::ShareRule` is the one place they stand).

**The rule of one pixel.** A frame resampled to the base lies up to a pixel off, so a share that the
thing moved by one pixel across and down would lose is refused when the package is read: with 700 a
region of 3 x 12 or 6 x 6 is refused and one of 7 x 7 is taken. A region one pixel wide or high is
refused whatever it asks. The rule says nothing of the mixed pixels of an edge: draw the region in
from the thing's edges by 2 pixels. A thin strip (the line two or three pixels high under a selected
tab, a scroll bar) holds little of its share a pixel off (3 x 12: 611): compare two areas instead,
once a probe can, or ask a lower `min_milli`; never draw the region past the strip.

**Where it may stand.** A page rule's `required`, `any_of`, `optional` and `forbidden`; a member of a
check; `guard.color_probe`; an operation's `when`; a linear loop's `continue`
([linear-steps.md](linear-steps.md), "A bounded loop"), held to the rule of a `when`: not passed,
`present` does not hold and `absent` does, and an evaluation that fails ends the run with
`contained_task_loop_condition_unresolved`; `expect_after.target_present` and `target_gone`; a field
list's `start` and `end`; a `fixed_slots` slot's `targets`; a scan's `start.check`, `end.check` and
`advance.page_order.checks` ([selection-graph.md](selection-graph.md), "Select over a scan"), whose
admission asks only that the pack has the target: not passed, the list is not at that end or does not
show that page, and an evaluation that fails ends the run with `contained_task_recognition_failed`.
Not a feature a layout reads at an offset, not a target consensus or a feature's `consensus`, not a
loading page, not a template's `color_check`, and never a click: each refuses it as it refuses a kind
it does not take.

**What it does not tell.**

- **Not which words are written.** Two labels on one ground have the same colors. The text is read
  by OCR.
- **Not alone that something may be spent.** A share is never the only evidence on which a step that
  spends is judged.
- **Not alone which page it is.** A loading picture, a dialog or another page may show the color
  there; write it with an OCR target or an area elsewhere.
- **Not a translucent thing.** What lies behind it shifts its color: one measured shift added 39 to
  every channel, more than the largest tolerance, so its share falls to 0. A tolerance wide enough to
  pass would take in other colors, which is why 32 is the most.
- **Not a shape.** Another thing of the color passes as well.
- **Not that the thing is gone.** A share that does not pass says that the color is not there, not why:
  a screen dimmed by a dialog, or a translucent layer over it, can take the share of a thing that is
  still there to 0. `target_gone`, an `absent` (of a `when` or a loop's `continue`), a page's `forbidden`
  and a keyed `on_guard_refused` all take that for the thing not being there. Where a layer may lie
  over it, let something seen on the same frame say so as well: the page it ends on, a
  `target_present`.

**A color's region.** Since the same revision a `color_probes[]` entry with `expected`, and a `color`
target of a recognition pack, whose region is not wholly inside `coordinate_space` is refused when the
package is read, `InvalidValue` at `/color_probes/<i>/region/rect` (a negative origin or a size below
1 at its member), as a digest's always was. Before, a region past the right or the lower edge was
admitted, and what became of it depended on the display:

- on a frame of the base's size, and on one brought to the base as a pure scale, every evaluation of
  it failed;
- on a translated frame ([display-adapter.md](display-adapter.md), sections 3 and 4: a wider or a
  taller display, and under a declared display rule any other whose map is not the base scaled,
  1334x750 on a 1280x720 base too) it was read. Without `display_anchor` it moved with the zone of
  its centre, was cut to the frame, and the mean of what was left was judged (nothing left:
  `outside_frame`); with one it was read where the whole of it lay in the frame.

So a package with such a region that worked because it ran on translated frames alone is refused from
this revision on. That is meant: the region has no whole place in the picture the package is written
against, and what it read changed with the display. Write the region wholly inside the base picture,
where the thing lies there, and beside it the `display_anchor` the thing moves with where the zone of
the region's centre is not the one it moves with ("A box's display anchor"). The anchor alone does not
admit a region past the base.

### Task schema `0.9` brightness and contrast floors

Workflow #411 B13 (B-train plan §2.10 with D9). Task schema `0.9` accepts
`"luma_floor": {"mean_ratio_milli"?, "contrast_ratio_milli"?}` on `anchors[]` and
`verify_templates[]` entries; an older task schema refuses it with `UnconsumedField`, and
operations do not take it. The declaration gate refuses, at `…/luma_floor`, a value that is no
object with `InvalidType` and another member with `UnknownField`, and a member that is no
non-negative integer with `InvalidType` at that member. It passes to the derived template
target as declared, and a source that uses it derives pack schema `0.7`; a source that does not
derives every document byte for byte as before. In the recognition pack, schema `0.7` template
targets accept it; an older pack schema refuses it with `UnconsumedField` at
`/targets/<i>/luma_floor`, and at a member refuses an integer outside 0..=4294967295 with
`InvalidValue` and another value with `InvalidType`.
Either member may be left out (no floor on that ratio); with both left out the target sets no
floor and still records its ratios.

```json
{"id": "button/confirm", "template": "assets/confirm.png", "region": {"x": 880, "y": 600, "width": 300, "height": 120},
 "threshold": 0.9, "luma_floor": {"mean_ratio_milli": 800, "contrast_ratio_milli": 600}}
```

The window a candidate matched is read on the gray images every search reads, over the
template's scored pixels: every pixel, or the pixels its mask selects (section Task schema `0.9`
template masks), of the template as searched (resampled by its factor, section Task schema
`0.9` multi-scale templates). The mean ratio is the window's mean over the template's own, the
contrast ratio the window's standard deviation over the template's own, each times 1000 and
rounded down (exact integer sums; a ratio above 4294967295 counts as 4294967295). A candidate
qualifies only when each declared ratio is at least its floor. This is part of the one joint
acceptance of the template search (`template-relative-color.md`): a target that declares
`luma_floor` is searched with it on the exact score map, as one with a relative color check is;
a candidate must meet the threshold, its relative color check when it declares one, and the
floor, and with `unique` a second place counts only when it qualifies too. An absolute color
check holds for every candidate alike and decides beside it. A target whose candidates all fall
below the floor does not pass, with a developer message that says so and no outcome code of
its own; the best template remains the evidence. A template whose scored pixels are all black
or all of one value has no brightness or contrast to compare with, and evaluating its floor is
a recognition error. The floor is not a frame-change measure (`color-digest.md` keeps the one
frame-change measure).

The evaluation and the task diagnostic `target` row carry the chosen candidate's ratios as the
template's `luma` `{mean_ratio_milli, contrast_ratio_milli}` (ledger revision 4,
[v012-register.md](v012-register.md) §1.153 LR-2): the accepted candidate's, else the best
template's. A target without `luma_floor` evaluates exactly as before and carries no `luma`.
A target that declares the floor is refused when the evaluator is built as a `repeated_anchor`
anchor or as a candidate layout feature read at an offset (neither checks it), and
template-region batch evaluation refuses it too. The member belongs to package interface
revision 6, declared at the end of the 0.12.x B train; until then it is admitted by code.

### Task schema `0.9` recognition preprocessing

Workflow #411 A58, #428 CFL-2 (design CF v2 §5, since 0.12.29). Task schema `0.9` accepts
`"preprocess": {"steps": [...]}` on `ocr_targets[]` entries and on a `fixed_slots` layout's
`shared_ocr` (`selection-graph.md`, section Shared OCR read, Preprocessing): one fixed chain
of 1 to 4 steps whose syntax, arithmetic, evidence and golden values
[recognition-preprocess.md](recognition-preprocess.md) defines. An older task schema refuses it
with `UnconsumedField`; `anchors[]`, `verify_templates[]`, `color_probes[]`, checks and
operations do not take it (`UnknownField`). It passes to the derived recognition pack as
declared, and a source that uses it derives pack schema `0.7`; a source that does not derives
every document byte for byte as before. In the recognition pack, schema `0.7` `ocr` targets and
`shared_ocr` accept it; an older pack schema refuses it with `UnconsumedField` at
`/targets/<i>/preprocess`, and any other target type with `UnknownField`.

```json
{"id": "ocr/item_count",
 "region": {"mode": "template_relative", "anchor_target_id": "icon/item",
            "offset": {"x": 40, "y": 52}, "width": 56, "height": 24},
 "languages": ["en"], "timeout_ms": 1000, "match_mode": "exact", "expected": ["0"],
 "case_sensitive": false, "minimum_confidence": 0.9,
 "model_ref": "<model>", "model_sha256": "<64 lowercase hex digits>",
 "preprocess": {"steps": [
   {"kind": "keep_colors", "colors": [[255, 255, 255], [240, 240, 232]], "tolerance": 40},
   {"kind": "invert"}
 ]}}
```

The declaration gate (source and pack alike, one parser) refuses with
`resource_declaration_invalid`, at the declaration's pointer (`/ocr_targets/<i>` or
`/candidate_layouts/<i>/shared_ocr` in `task.json`, `/targets/<i>` or
`/candidate_layouts/<i>/shared_ocr` in the pack) followed by:

| Pointer | Refused when | Reason |
|---|---|---|
| `/preprocess` | not an object | `InvalidType` |
| `/preprocess/<member>` | a member other than `steps` | `UnknownField` |
| `/preprocess/steps` | missing; not an array | `MissingField`; `InvalidType` |
| `/preprocess/steps` | empty, or more than 4 steps | `InvalidValue` |
| `/preprocess/steps/<k>` | a step that is not an object | `InvalidType` |
| `/preprocess/steps/<k>/kind` | missing; not a string; an unknown kind; the chain's shape breaks (first step, order, repetition) | `MissingField`; `InvalidType`; `InvalidValue`; `InvalidValue` |
| `/preprocess/steps/<k>/<member>` | a member the kind does not have; one it requires is missing | `UnknownField`; `MissingField` |
| `/preprocess/steps/<k>/<member>` (and `…/<color>/<channel>`) | a number that is no integer, or a value of another type | `InvalidType` |
| `/preprocess/steps/<k>/<member>` (and `…/<color>/<channel>`) | an integer outside 0 to 255; a color or bound that is not three integers; an unknown `space`; a `value` that is neither 1 to 255 nor `"otsu"`; and every refusal of the chain itself (`ColorCount`, `ColorRepeated`, `HueOutOfRange`, `BoundsReversed`, `ContrastBoundsReversed`, `ThresholdZero`) | `InvalidValue` |
| `/preprocess` of an OCR target | its region is the whole frame (`full_frame`, or a `rect` or `template_relative` region the size of `coordinate_space`) and it does not declare `locate` | `InvalidValue` |
| `/candidate_layouts/<i>/shared_ocr/preprocess/steps/<k>/value` | a shared read's `threshold` of `"otsu"` | `InvalidValue` |

Why the whole frame needs `locate`: a chained read hands the provider only the processed region,
so it can no longer tell the whole frame from a part of it; an implicit read of the whole frame
would also drop the detector's boxes beyond the model folder's `max_boxes` without a count, and
a color keep on the whole frame makes such boxes easily. With `locate` the block mode is explicit
and a truncated read fails loud (`text_read_blocks_truncated`). A shared read is `detect`
already.

What a chained read does, its evidence and where the evidence goes are in
[recognition-preprocess.md](recognition-preprocess.md), section Hand-over. A target without
`preprocess` reads exactly as before. A target has one chain and is read once with it; a region
that needs two chains is declared as two targets. Readings, fields, value tests, `target_consensus`,
`agreement` and candidate features name the target as before and read through its chain. The
member belongs to package interface revision 6, declared at the end of the 0.12.x B train; until
then it is admitted by code.

### Task schema `0.9` lines of a shared read's name boxes

Workflow #463 SEL-GRID G2 (since 0.12.76, register §1.491). A layout's `shared_ocr`, of either kind,
accepts `"lines": {"max": m, "line_height": h}` ([selection-graph.md](selection-graph.md), "The
lines of a name box"). It passes to the derived recognition pack as declared, the shared read's
last member; a source without it derives every document byte for byte as before. The declaration
gate (source and pack alike) refuses with `resource_declaration_invalid` at:

| Pointer | Refused when | Reason |
|---|---|---|
| `/candidate_layouts/<i>/shared_ocr/lines` | not an object | `InvalidType` |
| `/candidate_layouts/<i>/shared_ocr/lines/<member>` | a member other than `max` and `line_height` | `UnknownField` |
| `/candidate_layouts/<i>/shared_ocr/lines/max`, `…/line_height` | missing; not an unsigned integer | `MissingField`; `InvalidType` |

Their values are the recognition pack's rules: `max` 1 to 3, `line_height` at least 8, and no OCR
target the read gives text to with a `template_relative` region. The member belongs to package
interface revision 21; a Runtime before it refuses it with `UnknownField` at
`/candidate_layouts/<i>/shared_ocr/lines`.

### Task schema `0.9` observation windows and input rechecks

Workflow #390 EXEC-2 (forced-compromises mapping, rows E-05 and E-06). An operation of a
page-graph task may declare an observation window, and a click may declare an input recheck.
An older task schema refuses either with `UnconsumedField`; a `linear_steps` task refuses an
observation window at admission (`contained_task_linear_invalid`, `reason=observation_window`,
[Linear steps](linear-steps.md)). Workflow #411 B12: a click of a `linear_steps` task may declare
an input recheck of any kind, and the kind `still_frames` waits for a still screen. A task that
declares neither runs as before.

```json
"observation_window": {"until": "window_end", "window_ms": 60000}
"observation_window": {"until": "stable", "window_ms": 10000, "frames": 3}
"input_recheck": {"kind": "fresh_frame"}
"input_recheck": {"kind": "stable_frames", "frames": 3}
"input_recheck": {"kind": "still_frames", "frames": 3}
"input_recheck": {"kind": "still_frames", "frames": 3,
                  "region": {"x": 0, "y": 600, "width": 1280, "height": 120},
                  "max_distance_milli": 500}
```

| Member | Declaration gate | Runtime admission (`contained_task_operation_invalid`) |
| --- | --- | --- |
| `observation_window` | `until` is `window_end` (members `until`, `window_ms`) or `stable` (members `until`, `window_ms`, `frames`); every member is required (`MissingField`), `window_ms` and `frames` are unsigned integers (`InvalidType`), another member is `UnknownField` and another `until` `InvalidValue` | `window_ms` from 1 to 60,000; `frames` from 2 to 32, and `frames - 1` confirmation intervals (`expect_after.interval_ms`, else the control capture interval) fit in `window_ms`; the operation declares a destination (`to` or `expect_after`) |
| `input_recheck` | `kind` is `fresh_frame` (member `kind`), `stable_frames` (members `kind`, `frames`) or `still_frames` (members `kind`, `frames`, and the optional `region` and `max_distance_milli`), with the same refusals; `region` is an object of the integers `x`, `y`, `width` and `height` (`InvalidType`, another member `UnknownField`) and `max_distance_milli` an unsigned integer (`InvalidType`) | the operation's effect is a click (not an `application` effect, not a select step, which confirms its candidate on a fresh frame already); `frames` from 2 to 32, and `frames - 1` control capture intervals fit in the control step timeout; a `region` has a positive size and lies in the coordinate space |

`still_frames` joins `package` revision 6, which is declared at the end of the 0.12.x B train;
until then it, and an input recheck under `linear_steps`, are admitted by code.

The post-input delay keeps its bound of 5,000 ms.

**Observation window.** When a destination of the operation passed after its input, the step
does not finish at once: frames are taken one confirmation interval apart and evaluated as
confirmation frames are. An error page fails the step as during the confirmation. A frame on
which no destination passed (another page of the package, or none) is offered to the shared
interrupt pages ([Package references](package-reference.md), "Shared interrupt pages"), and one
that is handled extends the window by the time the handling took.

- `window_end` watches the whole window for a late popup. A frame on which another destination
  passes ends it at once: the step finishes on that page. Otherwise the window ends at its end on
  a frame that shows a destination; when the latest frame shows none, frames go on up to the
  operation's confirmation budget after the end, and the step is unconfirmed, as a confirmation
  that timed out, when none passes.
- `stable` ends on the frame that makes `frames` consecutive frames of one destination, the frame
  of the arrival included: the step finishes on that page. A window that ends first ends the run
  with `contained_task_observation_stability_unconfirmed` (`pack_operation_id`, and `timeout_ms`
  the window); the input is never repeated.

The step's `StepFinished` names the page it finished on, and the run goes on from that frame.

**Input recheck.** It comes after the guard passed on the step's frame, before the action is
drawn, the one sampling deadline check before the input and the effect intent (Workflow #386
SR-1).

- `fresh_frame`: one fresh frame is captured and recognized, and the guard is evaluated on it;
  the input is drawn from and bound to that frame. A guard that does not pass there refuses the
  input with `contained_task_guard_refused`, through the operation's failure decision as a
  refusal on the step's frame does; a fresh frame on which no page of the package passes is
  `contained_task_page_unknown`.
- `stable_frames`: fresh frames are taken one control capture interval apart until the guard
  passed on the step's page on `frames` consecutive frames, the step's frame included; a frame on
  which it does not pass, or on which no page of the package passes, starts the count again. The
  input is drawn from and bound to the last frame. When the control step timeout, counted from
  the start of the wait, ends first, the input is refused with
  `contained_task_input_stability_unconfirmed` (`pack_operation_id`, and `timeout_ms` the step
  timeout), through the operation's failure decision.
- `still_frames` (Workflow #411 B12): as `stable_frames`, and each frame is also compared with the
  frame before it, whatever that frame showed, by the Runtime's one frame-change measure
  ([color-digest.md](color-digest.md), section Frame change) over `region` (the whole frame when
  absent). A frame whose change exceeds `max_distance_milli` (the measure's default threshold,
  1500, when absent) and on which the guard passes starts the count again at one. The input is
  drawn from and bound to the last frame. When the control step timeout ends first, the input is
  refused with `contained_task_input_still_unconfirmed` (`pack_operation_id`, and `timeout_ms`
  the step timeout), through the operation's failure decision.

Under `linear_steps` (Workflow #411 B12) the recheck follows the guard on the step's frame as on
the page-graph path, and each fresh frame is evaluated against the step's page only, as a linear
task observes; a refusal of the recheck ends the run with its code, as a guard refusal does there,
with no input and no retry ([Linear steps](linear-steps.md)).

Each fresh frame is an observation before the input: it feeds no collector, and a sampling
timeout of it takes the step's observe-only retries ([Business identity, consensus and catalog
authoring](business-identity-consensus.md), "Observe-only retries"). The frames of a window and
of a recheck are recorded as every capture, recognition and guard evaluation is; no record is
added.

### Task schema `0.9` designated effect sets

Workflow #390 OUT-2 (forced-compromises mapping, rows O-01, O-02, R-03 and S-01). A page-graph
task's `scheduling_outcome` may name a designated effect set in `designated_effects` instead of
the one `designated_operation`. Each member is an operation of the task whose effect is a
designated effect, with an explicit cap on how often it may complete in one run. A loop over a
counted business step (collect one item, come back, collect the next) declares its step a member
and leaves the loop through the page's next operation once the cap is reached; the cap, not
`max_steps`, bounds the loop. An older task schema refuses the member with `UnconsumedField`.

```json
"scheduling_outcome": {
  "designated_effects": [
    {"operation_id": "collect", "max_repeats": 5},
    {"operation_id": "start", "max_repeats": {"fact_key": "session.example.start.remaining"}},
    {"operation_id": "confirm"}
  ],
  "mappings": [...]
}
```

| Rule | Refusal |
| --- | --- |
| 1 to 8 members; each `operation_id` names one operation of the task, at most once in the set | `contained_task_outcome_declaration_invalid` |
| `max_repeats` is absent (once), a constant from 1 to 1,000, or `{"fact_key": <instance fact key>}` | `contained_task_outcome_declaration_invalid` |
| `designated_effects` and `designated_operation` are not both declared | `contained_task_outcome_declaration_invalid` |
| the set is a task schema `0.9` declaration (declaration gate: `UnconsumedField`) | `contained_task_outcome_declaration_invalid` |
| in a phased route, no member is retryable | `contained_task_phases_invalid` |

**Selection.** A member that completed as often as its cap is not selected again: the page's
operations are chosen as before (the first whose `from` names the page, then the first from
`any`, within the stage of a phased route), without the capped members. The static reachability
check follows each path with the members that completed on it: wherever a member may have
reached its cap (a fact cap may be 0; a constant cap after the member completed), the page's next
operation is followed too, and a page left without one refuses the task
(`contained_task_outcome_declaration_incomplete`; in a phased route
`task_phases_unreachable`). A member may be reached again after its effect; the one
`designated_operation` still may not.

**Fact caps** (FCM S-01: the decision layer writes the fact, the package reads it). The caps are
read once, before the run's first step, from the instance's ledger-pinned fact snapshot (the one a
select step reads): the record of the key must be an unexpired integer from 0 to 1,000. A cap of 0
means the member does not run. Otherwise the run ends before any input with
`contained_task_designated_effect_cap_unresolved` (`pack_operation_id`, `fact_key`; with
`unknown_reason` `fact_missing`, `fact_expired`, `fact_not_scalar` or `type_mismatch`, or with
`count` and `limit_count` for an integer out of range; neither when the Runtime has no fact
snapshot for the run).

**Outcome.** The mapping condition `designated_effect_completed` holds when any member completed,
`no_designated_effect` when none did. The terminal's scheduling disposition records the set's run
as `{"kind": "designated_effects", "effects": [{"operation_label", "count", "max_repeats"}]}`: one
tally per member in declaration order, `count` the times its effect completed (0 when it did not)
and `max_repeats` the cap the run held it to, so a run that did a step n times and one that found
nothing to do are told apart in the ledger. A member that completed more often than its cap, or
twice in one step, fails the run's outcome with `contained_task_outcome_designated_effect_duplicate`.
The policy inputs are unchanged: a catalog reads the mapped outcome key; the counts stay in the
ledger.

**Whose effects count** (since 0.12.193; the one `designated_operation` and a set alike). A
designated effect is completed by the steps of the package that declares it, and by no other step
of its run: the mapping condition, a member's `count` and cap and the check for a duplicate take the
run's own package's steps alone. A step of a layer (a prerequisite, return-home, navigation, entry
recovery or interrupt package) completes none of them, whatever its operation is named, so packages
that run together may name their steps alike. Whose a step is, the run's own records say: a
layer's steps are those recorded from its `EntryRecoveryPackageAdmitted` to its
`EntryRecoveryCompleted` ([linear-steps.md](linear-steps.md), "Prerequisite packages", *Ledger*), an
interrupt layer's between the steps of the package it interrupts; the run's own package's are those
recorded while no layer is open. No layer brings a designated effect of its own into a run: a
package that declares one is refused as a layer (`contained_task_prerequisite_incompatible` with the
reason `designated_operation`; a navigation or interrupt package
`contained_task_navigation_package_invalid`; a request's own entry recovery package
`contained_task_home_recovery_package_incompatible`), so its declaration judges only the runs of
which it is the own package.

### Task schema `0.9` remedies and provided capabilities

Workflow #411 B15 ([remedies.md](remedies.md)), package interface revision 4. **Status.** Written
ahead of its code (B15 R0); implemented by slice R1 ([v012-register.md](v012-register.md) §1.111):
kernel admission, the metadata reader and the declaration gate read both members.

A mapping of `scheduling_outcome` may declare a `remedy`: the run that ends on its key is a
success whose business result is not the expected one, and the opaque `need` names what may make
it reachable; `capabilities` are the opaque capabilities that can serve it, and `default` the
ones the package allows when no target record and no configuration decide. A package's
`control.json` may declare what it `provides`, with the named parameters whose options and
default state an irreversible capability's consumption scope. The Runtime compares the names for
equality only; it never pairs a need with a capability or orders capabilities.

```json
"mappings": [
  {"outcome_key": "blocked_k", "effect": "no_designated_effect", "terminal_pages": ["page_b"],
   "remedy": {"need": "need_a", "capabilities": ["cap_x", "cap_y"], "default": ["cap_x"]}}
]
```

```json
"provides": [
  {"capability": "cap_x"},
  {"capability": "cap_y", "irreversible": true,
   "parameters": [{"name": "param_p", "options": ["opt_1", "opt_2"], "default": "opt_1"}]}
]
```

| Member (`task.json` mapping) | Rule | Refusal |
| --- | --- | --- |
| `remedy` | optional, at most one per mapping | `invalid_scheduling_outcome_declaration`, field `remedy` |
| `remedy.need` | a token `^[a-z][a-z0-9_]{0,63}$` | the same, field `remedy.need` |
| `remedy.capabilities` | 1 to 8 unique tokens of the same charset; never `none` | the same, field `remedy.capabilities` |
| `remedy.default` | optional; unique, a subset of `capabilities`; absent or `[]` is no package default | the same, field `remedy.default` |

| Member (`control.json`) | Rule | Refusal (`contained_task_control_invalid`) |
| --- | --- | --- |
| `provides` | optional, 1 to 8 entries, capabilities unique | `reason=provides_invalid` |
| `provides[].capability` | the capability charset; never `none` | `reason=provides_invalid` |
| `provides[].irreversible` | optional boolean, default `false` | `reason=provides_invalid` |
| `provides[].parameters` | optional, 0 to 8 entries; at least one when `irreversible` | `reason=provides_parameters_invalid` |
| `parameters[].name` | a token `^[a-z][a-z0-9_]{0,63}$`, unique across the package's whole `provides` | `reason=provides_parameters_invalid` |
| `parameters[].options` | 1 to 16 unique tokens | `reason=provides_parameters_invalid` |
| `parameters[].default` | one of `options` (required) | `reason=provides_parameters_invalid` |
| `variables` | optional, 1 to 16 entries ([package-variables.md](package-variables.md)); beside an irreversible capability too since Workflow #455 G-SLx (Runtime 0.12.78, `package` 23; until 0.12.77 none when the package provided one, `reason=variables_on_irreversible`) | `reason=variables_invalid`, `reason=variable_name_taken` |
| `variables[].name` | a token `^[a-z][a-z0-9_]{0,63}$`, unique across the package's `variables` and every `provides[].parameters[].name` | `reason=variable_name_taken` |

Workflow #463 V1: kernel admission's refusal of `variables` also carries the JSON pointer of what
breaks the rule (`reason=<word> json_pointer=<pointer>`); the source parser refuses it
`resource_declaration_invalid`, `invalid_value` at that pointer, its message ending with the word.

**Static rules** (the package check, kernel admission and the source parser alike; the parser's
refusal is `resource_declaration_invalid` with the JSON pointer):

1. the members parse with the rules above; unknown members stay refused;
2. a package does not provide a capability one of its own remedies names (a one-package cycle):
   `contained_task_control_invalid` `reason=provides_own_remedy`;
3. parameter names are unique across the package's `provides` and its `variables` (Workflow #463
   L4), so a name belongs to one capability or one variable;
4. the rules across the packages of a game root (every named capability provided, no cycle,
   identical parameters per capability) are the bundle and standard-pack check's report
   ([package-reference.md](package-reference.md)), not a refusal.

A mapping without `remedy` and a `control.json` without `provides` and `variables` serialize byte
for byte as before. Every execution mode that can be a policy task may provide capabilities, and a package may
both provide capabilities and declare remedies.

Wherever another rule names a package's designated operation (a recognition package, a
prerequisite package, a `linear_steps` task, a zero-input fields task), a designated effect set is
refused the same way, with the same reason token (`designated_operation`).

### Busy outcome mappings

#411 B37 (slice A35-S1, [v012-register.md](v012-register.md) §1.152; coordinator decision Q11 of
2026-10-21). A mapping of `scheduling_outcome` may declare `"busy": true`: a run that ends on its
key ended on a page that shows an activity still in progress (one that ends by itself), and the
expected end page has not been reached. For scheduling the run is a success with that key, as
any mapped run; the recovery ladder never counts it as recovered, holds and runs its return-home
rung again ([emulator-control.md](emulator-control.md), "Busy ends"). A return-home package maps
the activity page it recognises to such a key.

```json
"mappings": [
  {"outcome_key": "returned", "effect": "no_designated_effect", "terminal_pages": ["home"]},
  {"outcome_key": "still_running", "effect": "no_designated_effect",
   "terminal_pages": ["page_a"], "busy": true}
]
```

| Member (`task.json` mapping) | Rule | Refusal |
| --- | --- | --- |
| `busy` | optional boolean, default `false`; only on a `no_designated_effect` mapping, never together with `remedy` | `invalid_scheduling_outcome_declaration`, field `busy` (the source parser: `resource_declaration_invalid`, `InvalidType` at `…/busy` for no boolean, `InvalidValue` at the declaration for a broken rule) |

A mapping without `busy` serializes byte for byte as before; `"busy": false` is the same as
leaving it out. The member joins
package revision 6, which the closing slice of the release declares; until then the Runtime
admits it by code. No persisted record carries it: the ladder's records name the busy run's key
as a value of `recovery_rung_busy_outcome`.

### Task schema `0.9` candidate operations

Workflow #390 EXEC-1 (forced-compromises mapping, rows E-04 and E-13). One page of a page-graph
task may carry several ordered candidate operations. An operation may declare `when`, the
condition under which it is a candidate, and a click may declare `on_guard_refused`, so that a
refusal of its guard falls to the page's next candidate instead of ending the run. An older task
schema refuses either with `UnconsumedField`; a `linear_steps` task refuses either at admission
(`contained_task_linear_invalid`, `reason=when` or `reason=on_guard_refused`,
[Linear steps](linear-steps.md)). A task that declares neither runs as before.

```json
"when": {"present": "check/claim_ready"}
"when": {"absent": "check/claim_ready"}
"on_guard_refused": "next_candidate"
```

| Member | Declaration gate | Runtime admission (`contained_task_operation_invalid`) |
| --- | --- | --- |
| `when` | an object with exactly one member, `present` or `absent`, naming a target (a string, `InvalidType` otherwise); no member is `MissingField` at `when`, both are `InvalidValue` at `when`, another member `UnknownField` | the target is a target of the recognition package that is judged on one frame: not a `click_only` target and not one under target consensus; not declared on the entry application (the first operation, an `application` effect from `any`, which runs before any page is known); its text reads, one consumer, stay within the static budget of a guard's ([OCR fields](ocr-fields.md)), refused otherwise as a guard's are at `/operations/<i>/when` |
| `on_guard_refused` | the string `next_candidate` (`InvalidValue` for another string), or (#411 B22) the keyed form of section [Per-run operation caps and keyed guard refusals](#per-run-operation-caps-and-keyed-guard-refusals) | the operation is a click with a declared guard (not an `unguarded_trusted_coordinate` click, not an `application` effect, not a select step) |

**Candidates.** The candidates of a page are the operations chosen as before, in order: those
whose `from` names the page in the task's operation order, then those from `any`; within the
stage of a phased route, and without the members of a designated effect set that reached their
cap. The first candidate is taken.

- **`when`.** Before its step starts, the candidate's target is evaluated on the frame the step
  would start on, the frame the run is on: `present` holds when the target passes, `absent` when
  it does not. A candidate whose `when` does not hold is withdrawn: no step starts and no step
  index is taken, and the next candidate is taken on the same frame. The evaluation is recorded
  as a guard evaluation is, with the diagnostic phase `when` ([Task diagnostic
  stream](task-diagnostic-stream.md)); one that does not conclude ends the run with
  `contained_task_recognition_failed`, or, when the vision provider failed or answered
  invalidly, with `contained_task_vision_provider_failed` (#469 D4b, since 0.12.63), with the same
  detail.
- **`on_guard_refused: next_candidate`.** When the click's guard refuses
  (`contained_task_guard_refused`) on its step's frame at the step's first attempt, before any
  input of the step, the step finishes on the frame's page without an input (a `StepFinished`
  with no `EffectIntent`), stays counted in the run's executed steps, and the next candidate is
  taken on the same frame as the next step. A guard that could not be evaluated
  (`contained_task_guard_evaluation_failed`, or `contained_task_vision_provider_failed` when the
  vision provider failed or answered invalidly, #469 D4b, since 0.12.63), a sampling timeout
  (observe-only retries), a refusal on a later attempt and a refusal of an input recheck (Workflow
  #390 EXEC-2) keep the operation's failure decision.
- A candidate passed over in either way is not taken again on that frame; the next frame of the
  run starts the page's candidates again.
- **No candidate left.** When every candidate of the page was passed over on the frame, the run
  ends before any further input with `contained_task_operation_candidates_exhausted` (`page_id`
  the frame's page, `count` the candidates passed over). A frame that matches more than one page
  is still `contained_task_recognition_conflict`.

**Static checks.** The page-graph reachability check of a scheduling outcome and the phased route
check follow every candidate that may run: after a candidate that declares `when` or
`on_guard_refused`, the page's next candidate is followed too, so each terminal page it reaches
needs its mapping. A page left without a candidate after such candidates only ends that path (the
run's `contained_task_operation_candidates_exhausted`); a page left without one once a member of a
designated effect set may have reached its cap is refused as before.

### Per-run operation caps and keyed guard refusals

#411 B16 part 1 and B22 (B-train plan §2.11; register §1.164). An operation of a task schema
`0.9` page-graph task may cap how often one run dispatches it, and a guard refusal may end the run
on a named key. An older task schema refuses the new members with `UnconsumedField`, a
`linear_steps` task refuses `max_runs` and `on_max_runs` at admission
(`contained_task_linear_invalid`, `reason=max_runs`) and the keyed `on_guard_refused` as it
refuses every `on_guard_refused`. A task that declares none runs as before. The members join
package revision 6, which the closing slice of the B train declares; until then the Runtime
admits them by code.

```json
"max_runs": 3,
"on_max_runs": "next_candidate"
"on_max_runs": {"outcome_key": "key_a"}
"on_guard_refused": {"outcome_key": "key_b"}
"on_guard_refused": {"outcome_key": "key_b", "failed": "check/member_a"}
```

| Member | Declaration gate | Runtime admission (`contained_task_operation_invalid` at the member) |
| --- | --- | --- |
| `max_runs` | an unsigned integer (`InvalidType` otherwise) | 1..=1000, declared together with `on_max_runs`; never on a designated operation or a member of a designated effect set, which have their own cap (`max_repeats`): the phased route check refuses it `task_phases_designated_effect_invalid`, the page-graph check `contained_task_outcome_declaration_invalid` |
| `on_max_runs` | the string `next_candidate` (`InvalidValue` for another string) or an object with the string member `outcome_key` (`MissingField`, `InvalidType`, `UnknownField` otherwise) | declared together with `max_runs`; a keyed one names a key and the task declares a `scheduling_outcome` |
| `on_guard_refused` (keyed) | an object with the string member `outcome_key` and the optional string member `failed` (`MissingField`, `InvalidType`, `UnknownField` otherwise) | as every `on_guard_refused`; it names a key, the task declares a `scheduling_outcome`, and `failed`, when declared, is the guard target itself or one member of it (a composite) |

- **`max_runs`.** The run counts, per operation, the dispatches that started a step: a guard
  pass-over (`on_guard_refused: next_candidate`) counts, a withdrawal by `when` does not (D10).
  Once the run dispatched the operation `max_runs` times, `on_max_runs: next_candidate` passes it
  over like a capped member of a designated effect set: the page's next operation is dispatched.
  With `on_max_runs: {"outcome_key": K}`, when the capped operation is the one the page would
  dispatch, no step starts and the run ends Completed on the current page with K as its
  scheduling outcome. It records one `task.operation_capped` (ledger revision 4, register §1.153
  LR-7: the step index the dispatch would have taken, the operation, `count` its dispatches,
  `limit_count` its cap) whose outcome is `contained_task_operation_runs_capped` (info, values
  `pack_operation_id`, `count`, `limit_count`, `page_id`, `outcome_key`).
- **A keyed `on_guard_refused`.** When the click's guard refuses (`contained_task_guard_refused`)
  on its step's frame at the step's first attempt, before any input, and the named target
  (`failed`, else the guard target) was evaluated with a definite fail, the step finishes on the
  frame's page without an input (a `StepFinished` with no `EffectIntent`, as a pass-over does) and
  the run ends Completed there with K. A definite fail is "read, and not met": the target did not
  pass, either as a value test whose comparison does not hold (`value_test_not_met`) or with no
  registered reason (a plain miss); a composite fails definitely when its members' definite fails
  decide it (one of `all_of`, every one of `any_of`). A page mismatch, `value_test_unresolved` and
  every other registered reason, a guard that could not be evaluated
  (`contained_task_guard_evaluation_failed`, or `contained_task_vision_provider_failed` for a
  failure of the vision provider, #469 D4b), a sampling timeout, a refusal on a later attempt or
  by an input recheck, and another member failing alone keep the operation's failure decision.
  The failing member is read from the guard target's evaluation, never from a developer detail.
  It adds no code and no record.
- **The one keyed-terminal rule.** `on_empty` (Workflow #308 SEL-L4b), a keyed `on_max_runs` and a
  keyed `on_guard_refused` (and later B23 and B18) are keyed ends: in the static checks, the
  operation's state (its page and whether a designated effect completed on the way) is a terminal
  that needs exactly one mapping with that effect condition listing the page, and that mapping's
  key is K (`task_phases_outcome_incomplete` in a phased route,
  `contained_task_outcome_declaration_incomplete` in a page graph). A state reachable under both
  effect conditions would need two mappings with the one key, which unique keys forbid, so it is
  refused. The walk goes on past the operation, which may also run.
- **No layer.** A package with a keyed `on_max_runs` or a keyed `on_guard_refused` ends short of
  its target pages, so it is neither a prerequisite package nor a return-home package
  (`contained_task_prerequisite_incompatible`, `reason=max_runs_end` or `reason=guard_refused_end`).
  A `busy` mapping (#411 B37) is no keyed end.

### Wait steps and wait pages

#411 B36 and B19 (slice A35-S3, [v012-register.md](v012-register.md) §1.176; design A35 §2.3;
coordinator decisions Q9 to Q11 of 2026-10-21). An operation of a task schema `0.9` page-graph
task may be a wait step, which makes no input, and a step's confirmation may declare a wait page.
One kernel wait serves both: the confirmation's. An older task schema refuses either with
`UnconsumedField`; a `linear_steps` task refuses a wait step at admission
(`contained_task_linear_invalid`, `reason=wait`, [Linear steps](linear-steps.md)) and, from
LOAD-2 (since 0.12.37, [Loading pages](#loading-pages)), admits a wait page, on which nothing
waits there until LOAD-4. A task that declares neither runs as before. The members join package revision 6, which the closing slice
of the release declares; until then the Runtime admits them by code.

```json
{"id": "op_wait", "from": "page_a",
 "wait": {"max_ms": 1500000, "on_timeout": "still_busy"},
 "expect_after": {"page_id": "page_b", "timeout_ms": 15000, "interval_ms": 2000}}
"expect_after": {"page_id": "page_b", "timeout_ms": 15000,
                 "wait_page": {"page_id": "page_a", "max_ms": 1500000}}
```

| Member | Declaration gate | Runtime admission (`contained_task_program_invalid`, `program_problem` as below, the task declaration's `path` and the refused member as `json_pointer`) |
| --- | --- | --- |
| `wait` | an object with the unsigned member `max_ms` and the optional string member `on_timeout` (`MissingField`, `InvalidType`, `UnknownField` otherwise); it stands for the operation's effect, so the operation needs no `click` | the operation declares no `click`, `application`, `select`, `guard`, `unguarded_trusted_coordinate`, `retryable`, `max_attempts`, `retry_interval_ms`, `post_delay_ms`, `on_error`, `input_recheck`, `observation_window`, `on_guard_refused` and no wait page of its own (`wait_member_refused` at the first one); `from` is one page of the package, not `any`, no target page and no error page (`wait_from_invalid`); a destination (`to` or `expect_after`) is declared (`wait_destination_missing`); `max_ms` is 1..=1800000 (`wait_max_invalid`); the operation is no designated operation and no member of a designated effect set (`wait_designated`); `on_timeout` names the key of a mapping of the task's `scheduling_outcome` that lists `from` (`wait_timeout_unmapped`) and declares `busy` ([Busy outcome mappings](#busy-outcome-mappings); `wait_timeout_not_busy`). `when` and `max_runs` stay allowed |
| `expect_after.wait_page` | an object with the string member `page_id` and the unsigned member `max_ms` (`MissingField`, `InvalidType`, `UnknownField` otherwise) | the page is one page of the package, no destination of its operation and no error page (`wait_page_invalid`); `max_ms` is 1..=1800000 (`wait_max_invalid`) |

The source build takes a wait page's `page_id` into the task's page set, as an operation's
destination, and infers no click and no guard for a wait step; a wait step is no navigation edge.

- **A wait step's run.** The step starts on its `from` page (`StepStarted`) and makes no input: no
  guard, no `EffectIntent`, no input, no `EffectCompleted`, as a pass-over. It takes a frame every
  `expect_after.interval_ms`, else every capture interval (Q10: no interval of its own).
  - A frame on exactly one destination finishes the step on it (`StepFinished`), and the run goes
    on from that frame as after any confirmed step.
  - A frame on `from` keeps it waiting, up to `max_ms` from the step's start on the run's budget
    clock (Q9: paced like every kernel wait, bounded by the task deadline), and restarts the away
    clock from zero.
  - A frame on an error page fails the run with `contained_task_error_page_reached`, as a
    confirmation does (Workflow #469 K2: `confirmation_problem` `error_page`).
  - A frame of neither (another page, or none) is offered to the shared interrupt pages first; a
    handled one pauses both clocks. Otherwise it runs the away clock: `expect_after.timeout_ms`,
    else the step timeout. The away clock running out fails the run with
    `contained_task_step_unconfirmed` (`pack_operation_id`, `page_ids` the destinations, `attempts`
    1, `page_id` the last frame's page when it matched one; Workflow #469 K2: and the
    `confirmation_problem` of a page-graph confirmation, [linear-steps.md](linear-steps.md)).
  - `max_ms` reached on `from` ends the run there: with `on_timeout`, Completed on `from` with that
    key as its scheduling outcome, the step finishing on `from` (a keyed end); without it,
    `contained_task_step_unconfirmed` with `page_id` the wait page (Workflow #469 K2: and
    `confirmation_problem` `wait_max_reached`).
  - The task deadline gives `contained_task_timeout`, as everywhere.
- **A wait page.** In the confirmation of a `click`, `application` or `select` step, frames on the
  wait page pause the confirmation clock, as a handled shared interrupt does, up to `max_ms` of
  time on the wait page in all (the time since the confirmation's frame before each one); beyond
  that they count as frames of no destination and the clock runs again. Everything else is
  unchanged: the retry policy, the failure decision, the extra wait rounds.
- **A still screen.** A frame of the page a wait holds on (a wait step's `from`, a wait page) is a
  page the wait accepts: a still unrecognised screen counted unpaced (#411 A43b) no longer holds
  across it.
- **Static checks.** The walk takes a wait step as an edge from `from` to its destinations. Its
  `on_timeout` is a keyed end at its state under the one keyed-terminal rule (section
  [Per-run operation caps and keyed guard refusals](#per-run-operation-caps-and-keyed-guard-refusals);
  `task_phases_outcome_incomplete` in a phased route, `contained_task_outcome_declaration_incomplete`
  in a page graph), and its mapping declares `busy` (`task_phases_outcome_incomplete` in the
  phased route otherwise).
- **A layer.** A wait step's `on_timeout` ends the run on a busy mapping, which a layer may: unlike
  the other keyed ends it keeps the package a prerequisite or return-home package. A return-home
  package waits there through an activity and ends busy only when the activity outlasts `max_ms`.
- No code and no record are added: the step writes `StepStarted` and `StepFinished` and the
  frames their capture and recognition records.

### Final-state targets

ACT-4 (Workflow #407, since 0.12.37, [v012-register.md](v012-register.md) §1.254; design
`model-check.md` §1.5 and its addendum items 5 and 6). A step's `expect_after` of a task schema
`0.9` page-graph task may say which targets its final frame shows and which it no longer shows, so
that a click whose effect is a change on the same page (a popup closed, a button lit) needs no
second page. An older task schema refuses either member with `UnconsumedField`; a `linear_steps`
task refuses them at admission (`contained_task_linear_invalid`, `reason=expect_targets`). A task
that declares neither runs as before.

```json
"expect_after": {"page_id": "page_a", "timeout_ms": 3000, "target_gone": ["mark/popup_close"]}
"expect_after": {"page_id": "page_a", "target_present": ["mark/confirm_lit"]}
```

| Member | Declaration gate | Runtime admission (`contained_task_program_invalid`, `program_problem` as below, the task declaration's `path` and the list entry as `json_pointer`, `/operations/<i>/expect_after/<member>/<j>`) |
| --- | --- | --- |
| `expect_after.target_present`, `expect_after.target_gone` | each an array of strings (`InvalidType` otherwise) | the two lists share no target and list none twice (`expect_targets_overlap`, at the later entry); each entry names a target of the package's recognition pack (`expect_target_unknown`) that is judged on one frame: a template, colour or (`package` 58) colour share target, not under `target_consensus` (`expect_target_kind`; located text, value tests, checks, OCR, model and digest targets are refused, lazy or multi-frame targets being out of this slice); and it stands in the rules (`required`, `any_of`, `optional`, `forbidden`) of the operation's `from` page or of one of its destinations, directly or as a member of a check standing there (`expect_target_unreachable`; `from` `any` names no page of its own) |

- **The final state.** A frame after the step's input is the step's final state when its page is
  exactly one of the step's destinations, every `target_present` passes on it and every
  `target_gone` has a definite non-match: evaluated, not passed, and no registered reason that
  leaves the result open (a template that is not unique, for one). A target that was not
  evaluated, whose evaluation failed or whose region the frame cannot give is neither present nor
  gone. One judgement serves the settled path, the confirmation and the observation window
  (section Task schema `0.9` observation windows and input rechecks): to each of them a frame of a destination page that is not the final state is a frame of no
  destination, so the confirmation waits on (and offers it to the shared interrupt pages), the
  window does not count it, and the step's timeout and failure are those of a destination that
  does not show.
- **Evidence on the same page.** Where the step's destinations name the page it left and the
  instance runs the settled path ([performance-control.md](performance-control.md), "Step
  pacing"), the step goes at once only on a final state that turned one listed target from the
  frame that decided its input: a `target_present` that definitely did not pass there and passes
  now, or a `target_gone` that passed there and definitely does not now. The two frames are two
  captures, and where the runtime gives frame ids, the two ids differ. A final state already true on
  the decision frame is not this input's effect: the step keeps its `post_delay_ms` and its
  confirmation, as before. A select step's tap is drawn on a frame of its own, so a select step with
  such a destination keeps them too.
- **Records.** Each evaluation is a guard row of the task diagnostic stream with the phase
  `expect_after`, on the frame it judges ([task-diagnostic-stream.md](task-diagnostic-stream.md)),
  and its time is one of that frame's `recognition_evaluate` samples. Each listed target is
  evaluated on each destination frame by itself: a template is matched again, since the page
  recognition keeps its template results in its own scene context, and a colour target is
  computed. No code and no ledger shape are added.

### Capture cadence

PERF-B1 (Workflow #407 B1, [v012-register.md](v012-register.md) §1.177): how often a run captures
while a step waits for a page. No new member, code or record; any task schema.

- **A wait's own interval.** `control.capture_interval_ms` is the interval of every wait of the
  package (50 ms when it declares none). A step's `expect_after.interval_ms` is the interval of
  that step's one wait: the confirmation after its input, or a wait step's wait; a `linear_steps`
  transition's `interval_ms` is that of its intermediate page's wait. The package's other steps
  keep their own interval. A long wait declares a long interval on its own step, for example a
  wait step on a page that shows an activity for many minutes:
  `"expect_after": {"page_id": "page_b", "timeout_ms": 1800000, "interval_ms": 30000}`.
- **The ceiling.** Admission takes a declared interval in `1..=1800000`. The run refuses one above
  the configured ceiling `execution.capture.max_interval_ms` (default 60000,
  [runtime-config.md](runtime-config.md), "The `execution` section") before its first capture,
  with the code admission gives a broken interval: `contained_task_control_invalid` for
  `capture_interval_ms` and `expect_after.interval_ms`, `contained_task_linear_invalid`
  (`reason=transition_interval`) for a transition's.
- **Back-off on a still screen.** While a step waits for a page (a page wait, a confirmation, a
  wait step's wait, the waits of a `linear_steps` step), each frame that is unchanged from the
  wait's frame before it by the Runtime's frame-change measure (#411 B12, the whole frame) doubles
  the next pause, up to `execution.capture.idle_ceiling_ms` (default 5000) or the declared interval,
  whichever is longer; the first changed frame returns it to the declared interval, and so does a
  handled shared interrupt page. An interval declared above the idle ceiling is never changed.
  The pause is still cut at the wait's remaining time and the task's deadline, so no wait passes
  its own limit or the task's deadline; a page that appears during a long pause is seen at the
  next frame. `execution.capture.backoff_enabled` (default `true`) switches it off. Entry
  checks, observation windows, input rechecks, samples and a scan's settle keep their interval.
- **The still limit** (STILL-1, since 0.12.37, [v012-register.md](v012-register.md) §1.249). With
  `execution.capture.still_limit_ms` not 0 (default 0, off; [runtime-config.md](runtime-config.md),
  "The `execution` section"), a page wait or a confirmation (a wait step's wait included) whose
  frames stay unchanged by the same measure for that long, in wall time, ends at the first frame
  at or past it, without its remaining time or extra rounds. Each counted frame is one the wait
  does not accept: a page wait's frame of no page, a confirmation's frame of no page or of a page
  that is no destination (ACT-4: or of a destination page that is not the step's final state,
  [Final-state targets](#final-state-targets)). A frame of the page the wait holds on (a wait step's own page, a wait
  page within its `max_ms`) never counts; it, a changed frame, a handled shared interrupt page and
  a failed observation restart the clock. The wait fails as its own limit fails it, with no new
  code: `contained_task_page_unknown` for a page wait, and for a confirmation the operation's
  failure decision (`contained_task_step_unconfirmed`, or `page_confirmation_failed` for an
  operation without a retry policy), its other values unchanged, and `held_ms` (how long the frames
  had stayed unchanged) and `limit_ms` (the limit in effect) on the outcome. A declared retry still
  applies, and its confirmation starts a new clock. The waits of a `linear_steps` step, observation
  windows and input rechecks have no still limit.
- **`post_delay_ms` under the settled path (ACT-1, since 0.12.37).** Where the instance runs
  `execution.action_gap.mode` `settled` ([performance-control.md](performance-control.md), "Step
  pacing"), a tap's `post_delay_ms` is the longest it reads frames for its destination, not a wait
  that must pass. Nothing changes for a package: it declares what it declared. A destination that
  names the operation's own page proves nothing on its first frame, so that step keeps the wait,
  unless it lists final-state targets (ACT-4, [Final-state targets](#final-state-targets)).
- **A tap without `post_delay_ms` (ACT-4, since 0.12.37).** Admission keeps refusing
  `post_delay_ms` 0; a package that wants no blind wait leaves the member out. Under the settled
  path such a tap reads frames up to `execution.action_gap.settled_limit_ms` (default 2000;
  [runtime-config.md](runtime-config.md), "The `execution` section"), within its confirmation's
  timeout, and the confirmation then goes on from what the reading spent: no wait is added and its
  timeout does not start again. A confirmation limit is not a sleep. With the key 0, or without the
  settled path, the tap goes to its confirmation at once, as before.

### Store update packages

STORE-FG-1 (since 0.12.29; [v012-register.md](v012-register.md) §1.207; design
`rd-1029/design-store-fg.md` §2, §3 and §8). A package updates its game's client through the
store application with its own `control.json` member `store_update`: which store application its
store steps run in, and which steps those are. The Runtime compares package ids for equality only
and names no store. The member joins package revision 6, which the closing slice of the B train
(BT-PK6) declares; until then the Runtime admits it by code, and a Runtime before 0.12.29 refuses
a package that names it (`UnknownField`), so such a package is written for 0.12.29 or later. A
package without the member runs, and serializes, as before.

```json
"store_update": {
  "store_application_id": "test.store.alpha",
  "store_operations": [{"operation": "tap_update", "proof": ["listing_title", "listing_publisher"]}]
}
```

| Member (`control.json`) | Declaration gate (`resource_declaration_invalid` at the member) | Kernel admission (`contained_task_control_invalid`, `reason=store_update_invalid`) |
| --- | --- | --- |
| `store_update` | an object with exactly the members below (`InvalidType`, `UnknownField`, `MissingField`) | the execution mode is `navigable_route` or `linear_steps` |
| `store_application_id` | a string; an Android package name `^[A-Za-z][A-Za-z0-9_]*(\.[A-Za-z][A-Za-z0-9_]*)+$` of at most 256 bytes (`InvalidValue`) | the same |
| `store_operations` | an array of objects `{operation, proof}`; 1 to 8 entries, operations unique (`InvalidValue`) | the same |
| `store_operations[].operation` | a string, not blank, at most 256 bytes | the same |
| `store_operations[].proof` | an array of strings; 1 to 4 unique target ids, not blank (`InvalidValue`) | the same |

**Cross-checks** (kernel admission, `contained_task_program_invalid` with `program_problem`, the
path `control.json` and the refused member as `json_pointer`):

- each store operation names one operation of the task whose effect is a guarded click that
  draws a tap (`point`, `rect`, `specific_rect`, `target`, `target_center`, `offset`), from one
  page of the package (not `any`): it declares a `guard` whose `page_id` is its `from` page and is
  never an `unguarded_trusted_coordinate`. A long press, a drag, a select step, a wait step, an
  `application` step and an unguarded tap are refused (`store_operation_invalid`, at
  `/store_update/store_operations/<i>/operation`);
- each proof target is an OCR target of the pack (an `ocr_targets[]` entry, plain or located;
  its `expected` is never empty) that stands directly in the `required` list of that operation's
  `from` page (`store_proof_invalid`, at `/store_update/store_operations/<i>/proof/<j>`). A
  frame shows the `from` page only when its proof passed, and the kernel compares the page of
  every frame a guarded tap is drawn for with the guard's page before the input: the decision
  frame, a pre-input sampling retry, an input recheck and a retry after an unconfirmed tap alike
  (an unguarded tap skips that comparison, so its retry could land on the store's next page,
  where the same place is the download's cancel). So a store step taps only on a frame that
  showed its proof. What the texts are is the package's data:
  the title, the publisher or the id the store shows. A store page that is not the package's own
  listing does not match the `from` page, so no store step is dispatched on it; the package names
  that end with its error pages or its scheduling outcome;
- the package declares an `application` operation that launches or restarts the assigned
  application, its way back (`store_way_back_missing`, at `/store_update`).

Workflow #463 K2 (since 0.12.61): a `linear_steps` store update package declares no ending page,
since every success of a store update package clears the update fact and a run that finished on an
ending page is a success (`contained_task_linear_invalid`, `reason=store_update_endings`;
[linear-steps.md](linear-steps.md), "Endings").

**Layers.** A `store_update` package is never a layer: the prerequisite incompatibility answers
`store_update`, so it is no prerequisite, return-home, navigation edge, recovery chain, interrupt
handler or `then.run` package (`contained_task_prerequisite_incompatible` `reason=store_update`,
`contained_task_navigation_package_invalid` and `package_bundle_navigation_package_invalid`
`role_ineligible`), and the startup incompatibility answers `store_update`, so it is no startup
package and no ladder rung.

**Run.** Only the package's own run (a direct or scheduled run; not a layer, a recovery entry or a
declared operation's run) asks the runtime once, before any capture or input, whether it may tap
in the declared store (`ContainedTaskRuntime::admit_store_foreground`). The tap of a declared store
operation is then an ordinary input, as every other input of every run (since 0.12.185). A runtime
without an allowance (offline simulation, fixtures) admits every store. The host's allowance is
STORE-FG-2's
([application-lifecycle.md](application-lifecycle.md), "Store foreground allowance"): the run
starts only when `store_foreground.allowed_application_ids` names the store.

**Waiting while the store updates** (design §8.3). After the store tap, the package waits without
input with a wait step on the store's updating page ([Wait steps and wait pages](#wait-steps-and-wait-pages);
`max_ms` up to 1800000, a long `expect_after.interval_ms`), or lets the tap's own confirmation
hold on that page (`expect_after.wait_page`, `max_ms` up to 1800000). A wait makes no input, so
nothing taps the cancel control of the download. The run's own `timeout_ms` is at most 1800000
as well and ends the run whatever its wait still allows, so a store update package sets the
wait's `max_ms` to at most its `timeout_ms` less the time its other steps take.

**The check's warning** (design §8.1). `package bundle` and `actinglab standard-pack check` warn
with `package_bundle_store_tap_unlocated` of each store operation whose click taps a fixed place
(`point`, `rect`, `specific_rect`): a store's buttons move between devices, so a store step taps a
text target located on the frame, whose expected text is the button's own label
([package-reference.md](package-reference.md), the cross-check). Admission still takes it.

### Loading pages

Workflow #407 LOAD-1 (since 0.12.37; [v012-register.md](v012-register.md) §1.257; design
`rd-1031/check-speed/model-loading.md` §2). A game's loading pages (screens that only show the
game is between two pages) are declared once, at the root of its resource repository, and copied
into each pack, whose version then freezes them. The root reader and a run's preparation never
read `loading.json`; the pack loader compiles a pack's copy (LOAD-2, since 0.12.37, "The compiled
copy" below) and admits the operations that adjust it ("Operation-level loading" below). A page
graph's waits run on them under `execution.loading.mode`, `off` by default (LOAD-3, since 0.12.37,
"Waits on loading pages" below), and so do a step plan's (LOAD-4, since 0.12.38,
[Linear steps](linear-steps.md), "Loading pages").
The tools check the files ([package-reference.md](package-reference.md), `package loading`,
`package bundle --loading`, `standard-pack check`, `resource validate`). A pack that carries a
copy needs a Runtime that reads it: the Runtime is deployed first, then the packs.

**The root file.** `<repository>/loading.json`, with its templates in `<repository>/loading/`:

```json
{"schema_version": "actingcommand.loading.v1", "game": "neutral",
 "coordinate_space": {"width": 1280, "height": 720},
 "defaults": {"template_threshold": 0.9, "match_metric": "ccoeff_normed"},
 "max_ms": 30000,
 "anchors": [{"id": "loading/spinner", "template": "loading/spinner.png",
              "region": {"mode": "rect", "rect": {"x": 600, "y": 320, "width": 80, "height": 80}},
              "threshold": 0.8}],
 "verify_templates": [],
 "color_probes": [{"id": "loading/backdrop",
                   "region": {"mode": "rect", "rect": {"x": 0, "y": 0, "width": 16, "height": 16}},
                   "expected": [8, 8, 8]}],
 "pages": [{"id": "transition", "required": ["loading/spinner", "loading/backdrop"]},
           {"id": "download", "servers": ["test"], "required": ["loading/spinner"],
            "forbidden": ["loading/backdrop"]}],
 "exclude_packages": ["neutral.test.store"]}
```

| Member | Rule (refused with `standard_pack_problem`) |
| --- | --- |
| the document | an object of exactly these members; `schema_version`, `game`, `coordinate_space`, `max_ms` and `pages` required; a member repeated in one object, unknown, missing or not of its type (`malformed`) |
| `schema_version` | `actingcommand.loading.v1` (`malformed`) |
| `game` | the game of the packs, of the bundle or of the game root's directory (`game_mismatch`) |
| `coordinate_space` | `{width, height}`, positive integers, the frame size the regions are declared in (`malformed`); every pack that takes a page declares the same (`loading_coordinate_mismatch`) |
| `defaults` | optional; `template_threshold` in (0, 1], `color_max_distance` at least 0, `match_metric` `ccorr_normed` or `ccoeff_normed`, nothing else (`malformed`) |
| `max_ms` | the game's allowance for one confirmation, 1 to 1800000 (`loading_max_invalid`) |
| `anchors`, `verify_templates`, `color_probes` | optional; targets as `task.json` declares them. Each `id` is `loading/<name>`, the name 1 to 64 bytes of `[a-z][a-z0-9_]*`, unique across the three (`loading_target_invalid`); each has an object `region` (`malformed`); a template target's `template` is `loading/<stem>.png`, the stem 1 to 64 bytes of `[a-z0-9_-]` not starting with `-` (`loading_target_invalid`). The template must exist, be a PNG and not be of one colour throughout: a black or white screen is no loading page (`loading_template_invalid`, checked by the tools). The other members are carried as written and checked by the pack's declaration gate when the copy is compiled (LOAD-2). Only single-frame template and colour targets are declared: no OCR or other lazily evaluated target |
| `pages` | 1 to 16 pages (`pages_count`); each `{id, required, any_of?, forbidden?, servers?}` as a `task.json` page rule: `id` a page id, 1 to 64 bytes of `[a-z][a-z0-9_]*` (`page_id_invalid`), listed once (`page_duplicate`); every id it names is a target of the file and `required` holds a template target, so a colour target goes only with a template (`loading_page_invalid`); `any_of` a list of non-empty groups; `servers` a non-empty list of distinct server words (`[a-z0-9._-]`, 1 to 128 bytes), absent for every server (`malformed`) |
| `exclude_packages` | optional; distinct package ids that take no loading page (`malformed`); each names a pack (`package_not_listed`, checked by the tools) |

**The copy.** `resources/loading.json` (`actingcommand.pack-loading.v1`) and `resources/loading/`
inside a pack: the pages that apply to the pack's server, in the root file's order and without
`servers`; only the targets they name, as declared, in the root file's order; the root file's
`defaults`, `coordinate_space` and `max_ms`; and in `resources/loading/` exactly the templates of
those targets, byte for byte (a template's path `loading/<file>.png` is relative to the pack's
`resources/`). It carries no `game`, no `exclude_packages`, no digest and no source commit (option
丙): the pack's version is what freezes it. An excluded pack, and a pack of a server no page
applies to, carries no copy. A pack that takes a page and declares a page of a copied page's id
itself, or a target of a copied target's id, is refused (`loading_page_collision`,
`loading_target_collision`). Every refusal is `standard_pack_root_invalid`, with `package_id`
when the issue is a pack's; a copy that is not the one the root file makes is `loading_pack_stale`.

**The compiled copy** (Workflow #407 LOAD-2, since 0.12.37, [v012-register.md](v012-register.md)
§1.258). The loader of a source pack (a directory, a `.json` or `.zip` container; the Runtime, Lab,
`package check`, `package preflight` and the tools that admit a pack) reads `resources/loading.json`
and compiles it with the pack. A refusal of a rule of the copy is `standard_pack_root_invalid` with
the pack's `game` and `package_id`, `path` the file inside the pack and the copy's `json_pointer`;
a refused member is `resource_declaration_invalid` in `resources/loading.json`:

| Rule | Refusal |
| --- | --- |
| the copy keeps the rules of `parse_pack_loading` (the table above, without `game`, `servers` and `exclude_packages`) | its first issue (`malformed`, `loading_target_invalid`, ...) |
| `coordinate_space` is the pack's (its entry task's) | `loading_coordinate_mismatch` at `/coordinate_space` |
| each target is a declaration of its family as a task schema `0.9` `task.json` declares one, checked by the pack's declaration gate in the copy's frame; a colour target declares no `digest` (a loading page reads single-frame template and colour targets only) | `resource_declaration_invalid` at the member (`UnconsumedField` for `digest`) |
| `defaults.match_metric`, when declared, is the pack's own (its entry task's, else `ccorr_normed`): one recognition pack matches every template with one metric | `resource_declaration_invalid` at `/defaults/match_metric` (`InvalidValue`) |
| no page id is a page of the pack, compared under the game as the pack's pages are | `loading_page_collision` at `/pages/<i>/id` |
| no target id is a target of the pack's recognition pack | `loading_target_collision` at `/<family>/<i>/id` |
| each template the copy reads is in the pack, a PNG not of one colour throughout | `loading_template_invalid` at `/<family>/<i>/template` |
| no other file lies below `resources/loading/`, and no file lies there without the copy | `loading_pack_stale`, `path` that file, `json_pointer` empty |

Its targets join the derived recognition pack as declared, under their own ids: a template's
`threshold` is its own, else the copy's `defaults.template_threshold`, else the pack's; a colour
target's `max_distance` is its own, else the copy's `defaults.color_max_distance` (else the pack's
default applies); the pack is written at schema `0.7` when a target needs it. Its pages join the
derived page set as the member `loading`, `{"max_ms": <the copy's>, "pages": [...]}`, each id under
the game (`<game>/<page>`) and never among the page set's `pages`: a page reference, an entry, a
destination, `page_ids` and every whole-set page recognition leave them out, and only an
evaluation that names them reads them. A loading page reads template and colour targets only.
`package check` answers the set as `loading: {pages, max_ms}`, each page without the game, in the
copy's order ([package-reference.md](package-reference.md)); a pack without a copy answers and
compiles as before.

**Operation-level loading** (LOAD-2, since 0.12.37; task schema `0.9`, `UnconsumedField` before
it). A confirmation's `expect_after.loading` adjusts the pack's loading pages for that one wait:

```json
"expect_after": {"page_id": "page_b", "timeout_ms": 20000, "loading": "off"}
"expect_after": {"page_id": "page_b",
                 "loading": {"except": ["transition"], "add": ["page_c"], "max_ms": 300000}}
"expect_after": {"page_id": "page_b", "wait_page": {"page_id": "page_c", "max_ms": 1200000}}
```

The confirmation's loading pages are, from the highest priority: none with `"off"`; else the pack's
less `except`, with `add` and the wait page. Its allowance is `loading.max_ms`, else the wait
page's `max_ms`, else the pack's; with no loading page there is none. A wait step may declare it,
for its away clock. A page graph runs it under `execution.loading.mode` `on` ("Waits on loading
pages" below), and from 0.12.38 a step plan (LOAD-4, [Linear steps](linear-steps.md), "Loading
pages").

| Member | Declaration gate | Runtime admission (`contained_task_program_invalid`, `program_problem` as below, the task declaration's `path`, `json_pointer` the member below `/operations/<i>/expect_after`) |
| --- | --- | --- |
| `loading` | the string `off` (`InvalidValue` for another string), or an object with the optional members `except`, `add` (arrays of strings) and `max_ms` (an unsigned integer), nothing else (`InvalidType`, `UnknownField`) | `off` beside a `wait_page` (`loading_conflict`, at `loading`); LOAD-4 (since 0.12.38): loading pages for which no limit is named, no `loading.max_ms`, no `wait_page` and no loading copy in the pack, as pages `add`ed to a pack without a copy have (`loading_max_missing`, at `loading`), in a page graph and in a step plan |
| `loading.max_ms` | as above | 1..=1800000 (`wait_max_invalid`); never beside a `wait_page`, whose `max_ms` is the allowance already (`loading_conflict`, at `loading/max_ms`) |
| `loading.except[]` | as above | names one loading page the pack compiled, with or without the game, once (`loading_except_unknown`, at the entry) |
| `loading.add[]` | as above | one page of the pack, once; in a page graph not the operation's `from` page, a destination or an error page, since a click that changes nothing would read as loading (`loading_page_invalid`, at the entry). In a step plan a page added, or the wait page, that is the step's `from`, destination or transition page is `contained_task_linear_invalid`, `reason=loading_page` ([Linear steps](linear-steps.md)); from 0.12.38 (LOAD-4b) so is any other page the step's waits await, an optional page its input may reach or its run's skip target ([Linear steps](linear-steps.md), "Loading pages") |

The source build takes each `add` page into the task's page set, as a wait page. A step plan
checks a wait page as a page graph does (`wait_page_invalid`, `wait_max_invalid`). An older
task schema refuses `loading` (`contained_task_operation_invalid` at admission).

**Waits on loading pages** (Workflow #407 LOAD-3, since 0.12.37, [v012-register.md](v012-register.md)
§1.260; design `rd-1031/check-speed/model-loading.md` §3, §4, §6). Under
`execution.loading.mode` ([runtime-config.md](runtime-config.md), "The `execution` section"; per
instance, settable, the host hands it with each step's pacing, [performance-control.md](performance-control.md),
"Step pacing"):

- `off`, the default and every Lab operation's: no loading page is evaluated and every decision is
  the one before LOAD-3, a wait page's included (it pauses its confirmation up to its `max_ms` and
  then counts as a frame of no destination).
- `shadow`: every frame of a page-graph wait is evaluated against the wait's loading pages and
  recorded as below; the allowance is counted as `on` would spend it; no decision changes.
- `on`: the judgement below decides.

*One judgement.* The settled path, the confirmation (with its extra rounds and observe-only
retries), the failure decision's confirmation, a wait step's wait, a page wait (the run's first,
`AwaitPage`, a step without a destination, the frame after an action gap) and an observation window
judge each frame by one rule, row by row: (1) two or more pages, or a destination that is an error
page: `contained_task_recognition_conflict`, as before; (2) an error page, as before (a page wait
takes it as any page); (3) one or more of the wait's loading pages held on the frame, several being
no ambiguity, or its page is one the confirmation adds as one (`loading.add`, the wait page): a
**transition frame**; (4) what the wait waits for: the step's final state (ACT-4, "Final-state
targets"), a page wait's page; (5) anything else, as before. The loading pages are evaluated by id
on the frame just recognized, in a scene context of their own (their targets are their own). A
transition frame suppresses the page under it: it is never the step's final state (ACT-4 is not
asked on it, so it is no `target_present` or `target_gone` evidence and never flip evidence), never
an entry or the frame a step decides on, feeds no collector and no reading, and is never still
(STILL-1 and the rule of a still unrecognised screen stop on it, as on a held page). A black, white
or unrecognised screen is no transition frame and gets no exemption.

*The allowance.* The wait's loading pages are, for a confirmation, the operation's ("Operation-level
loading" above) and for a page wait the pack's; their allowance is `loading.max_ms`, else the wait
page's `max_ms`, else the pack's (a set with no limit anywhere is refused at admission from 0.12.38,
`loading_max_missing`; a run that meets one anyway gives it none: its first transition frame ends
the wait). One allowance serves one input: its settled path, its confirmation and its failure
decision's confirmation share it, and the next input takes a new one; a wait step and a page wait
take one each. A transition frame is offered to the shared interrupt pages first: a handled one
pauses the wait as a handled interrupt does and spends nothing. Otherwise it spends the budget time
since the wait's frame before it, at most what is left, and the wait's clock pauses for it (the
settled path hands the step to its confirmation at once with it). The task deadline, the host's
wall-clock deadline, cancellation and capacity refusals hold as before. A transition frame after the
allowance is spent ends the wait on it, through the wait's own path and code, without further time
or extra rounds: a page-graph confirmation `contained_task_step_unconfirmed` when its operation
decides to fail, else `page_confirmation_failed`; a page wait `contained_task_page_unknown`. The
failure carries `loading_page_id`, `loading_ms` and `loading_limit_ms` beside its other values;
`page_id` names the page the loading page suppressed, if one held; the transition frame is never
the failure's frame, so a failure decision that retries has no frame to tap on and adds no input.
Under `on` a wait page is one of the loading pages, so past its `max_ms` the wait ends, named,
instead of counting the page as a frame of no destination. An observation window only suppresses:
its transition frames are frames of no destination and spend nothing. The back-off over transition
frames is the one over a held page's frames.

*Records* (`shadow` and `on`, the run's diagnostics only, no ledger shape): each frame's evaluation
of the loading pages as page rows of the phase `loading`, with its time; and
`contained_task_loading_recorded` (info) on the frame it names, `loading_event` `entered` (the first
transition frame of a stretch; `page_id` the page it suppresses), `left` (the first frame after it;
`page_id` the page on it, `loading_exit_gap_ms` the time since the stretch's last transition frame)
or `limit_reached` (once per allowance), with `loading_page_id` (the stretch's first loading page),
`loading_ms`, `loading_limit_ms` and `pack_operation_id` (none for a page wait).

### The applications table

Workflow #479 APP-SYS (since 0.12.116; `package` revision 41,
[component-interfaces.md](component-interfaces.md)). One server's application may be known by
another identifier on another device system: an Android package name, an iOS bundle identifier. A
`servers.<server>` entry of `applications.json` may therefore write, beside its
`application_id`, the member `system_application_ids`, a list of rows:

```json
"servers": {"test": {
  "application_id": "com.example.neutral", "label": "Test",
  "system_application_ids": [{"system": "ios", "application_id": "com.example.Neutral-Phone"}]
}}
```

- **Its rules.** A list of 1 to 2 rows; each row an object of exactly `system` and
  `application_id`; `system` a word of the closed pair of device systems, `android` or `ios`
  (the words of an instance's `device.system`, [device-binding.md](device-binding.md)), each
  system once at most; `application_id` a dotted identifier of at most 255 bytes of its system's
  form: Android's as the entry's own `application_id` (each segment a letter followed by letters,
  digits or `_`), iOS's each segment one or more letters, digits or `-`. `null` is no list.
- **What it means.** The application of a server on a device system is the `application_id` of
  that system's row, and the entry's `application_id` for a system without a row; a table without
  the member is read as before, byte for byte, by every reader. One function says it, the contract
  crate's `server_application_id`, and every reader takes it: the Runtime's idle action
  `close_app`, which takes the application of the instance's device system (its registration's:
  a handset's own system, an emulator's Android) and checks, as before, that it is the instance's
  configured `application_id` (`invalid_application_identity` otherwise, naming the declared one;
  [runtime-config.md](runtime-config.md), the idle action), and the Lab's `instance add`, which
  writes the one on Android for the emulator it adds ([install-cli.md](install-cli.md)). Every
  other place where the Runtime needs an instance's application (its application commands, an
  external step's check, a handset's start gate, a device group's switch) takes the instance's own
  configured `application_id`, as before: that identifier is already its own device's.
- **Who checks it.** One check, the contract crate's `check_system_application_ids`, in each tool,
  each refusal the tool's existing one with its place: `resource validate`
  (`resource_declaration_invalid`, its message naming
  `servers.<server>.system_application_ids[<row>].<member>`), `package bundle`
  (`package_bundle_applications_invalid`, the same place) and `standard-pack check` of a root
  that holds the table (`standard_pack_root_invalid`, `standard_pack_problem` `malformed`,
  `json_pointer` `/servers/<server>/system_application_ids/<row>/<member>`; a table that does not
  read as JSON there is refused at the document's pointer). A word that is neither `android` nor
  `ios` is refused at the row's `system`, and a system written twice at the second row's `system`.
  The Runtime's reader runs the same check: a member that breaks its rules refuses `close_app`
  (`invalid_application_identity`, its place in the detail), whatever system was asked for.
- **An earlier build.** A Runtime of 0.12.115 or before reads the table as if the member were not
  there: its `close_app` compares the instance's application with `application_id` alone, so an
  instance whose system's row differs from it has its close refused (that instance's action alone;
  its application is left running), and an iOS handset is never acted on by its idle action (it
  is inert there). Its Lab refuses the table in `resource validate` (an unknown member), lays it
  byte for byte in `package bundle`, and writes `application_id` in `instance add`. A bundle whose
  table writes the member declares `package` [41, 41], which the installer's `place` of an earlier
  build refuses at its `package` edge.

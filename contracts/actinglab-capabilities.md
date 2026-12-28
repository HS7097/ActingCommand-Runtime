# ActingLab capability declarations

`capabilities`, help and `list commands` use the existing command inventory.
Lab2 verb/schema summaries consume the same command declarations. These queries
do not connect to Runtime, start a provider, inspect a device, load a model or
fetch backend assets. The Lab recording entries (`record mark`, `capture --record`,
`session capture --record`, `observe --capture --record`, `do --capture --record`,
`session app --record` and `session instance app --record`, Workflow #336) are
declared like any other command; their behaviour is `lab-recording.md`.
Both `record mark` aliases and the L4 `record stop` aliases declare a `dry_run` preview;
`resource catalog`, `package preflight` and `package check` declare `no_effect`. Their metadata
is shared by capabilities, help and command listing. `package check` (Workflow #411 A5) needs
`offline` and `read_only` and is `available`.
`resource verify` (Workflow #411 RV-1, [resource-verify.md](resource-verify.md)) needs `offline`,
is `available` and declares `refused` (`dry_run_unsupported`); its entry carries one more
member, `report_schema: "actinglab.resource-verify.v1"`, the schema of the report it writes, so a
repository wrapper reads from `capabilities` whether the Tools it pins can verify.
`standard-pack build` (Workflow #464 P2, [resource-verify.md](resource-verify.md), "`standard-pack
build`") needs `offline`, is `available` and declares `refused` (`dry_run_unsupported`); its entry
carries `build_schema: "actingcommand.standard-pack-build.v1"`, the schema of the `build.json` it
writes, so a wrapper reads from `capabilities` whether the Tools it pins can build.
`resource regression` (#463 RC-1, [resource-regression-case.md](resource-regression-case.md))
needs `offline` and `read_only`, is `available` and declares `no_effect`: it reads a checkout's
regression cases and their packages and writes nothing.
`resource check-release` was `retired`, with `reason_code` `resource_check_release_retired`; since
0.12.47 (Workflow #434 LAB-2) its entry and its word are gone, and the code is retired.
`package loading` (Workflow #407 LOAD-1, since 0.12.37; [package-reference.md](package-reference.md),
"Content-directory tools and the bundle index") needs `offline`, is `available` and declares
`mixed`: `--check` `no_effect`, `--write` a `dry_run` preview.
`session backend` (#402 HS-L, since 0.12.40; [runtime-config.md](runtime-config.md), "The Lab")
needs `running_runtime` and `device`, so its status is `unverified`, and declares `refused`
(`dry_run_unsupported`). `session instance list` and `session instance registry` stay `offline` and
`available`: their `runtime_backends` column reads the Runtime when it runs and says, beside the
list, when it could not (`runtime_backends_read`).
The six device `--record` forms declare `refused`. Capture and its session alias use
`dry_run_unsupported`; observe/do with `--capture --record` and both session application
recording forms use `record_flag_unsupported`, before recording locks or Runtime access.

The Lab2 verbs `observe`, `do`, `ensure` and `wait` declare only options some path of them
reads (#411 Lab L1). Each path (offline with `--scene`; online with `--capture`, and for `do` and
`ensure` with `--capture --dry-run`) refuses every option it does not read with
`validation_failed` (exit 2) before it loads, captures or presses anything: the details name the
first refused option as `argument` with its `argument_problem` (`conflicting` when another path
of the verb reads it, otherwise `unknown`) and every refused option in `arguments`. Global
options are not verb options. MCP `ac_lab_do` and `ac_lab_observe` take only arguments the CLI
declares. An option a path takes once and that is given more than once is refused the same way,
with `argument_problem` `repeated`, instead of the last one winning; only the offline paths'
`--scene` may be given one to five times, oldest first, the last the current frame, as may the
`--scene` of `recognize`, `detect-page`, `current-page` and `is-visible`
([business-identity-consensus.md](business-identity-consensus.md); MCP's `sample_scenes` are
the earlier frames, passed before `scene`'s; #411 Lab B-2). `recognize`, `is-visible`,
`detect-page` and `current-page` refuse every other repeated option the same way, and
`tap-target` and `navigate`, which read one frame, every repeated option, `--scene` included,
each before it reads anything. `tap-target` and `navigate` only plan, on a saved scene with
`--dry-run` (`--capture` is refused, the retired legacy semantic capture); without `--dry-run`
they are refused `validation_failed`, the refusal naming what presses on an instance: `do
--capture` with the package and the target, an element, or `--tap x,y`, and `ensure --capture`
for a route (Workflow #434 LW-1, 0.12.67).

Workflow #392 DA-5, the train of DA-5ab and DA-5cd (0.12.67; [display-adapter.md](display-adapter.md)
sections 11 and 12): a frame of another size than its package's base is taken by one function,
whether it is a `--scene` file (the offline paths of the four verbs, `recognize`, `detect-page`,
`current-page`, `is-visible`, and the dry runs of `tap-target` and `navigate`) or a Runtime capture
(the `--capture` forms): a frame of the base's ratio, not smaller and in its orientation, is
reduced to the base once, and the answer names `frame_coordinates` in the base form; any other is
refused before anything is evaluated, `lab_scene_size_unsupported` (exit 2 on a `--via` line;
actinglab's own line and `serve --stdio --front mcp` exit 1 for every refusal) for a `--scene` file
and `display_map_unresolved` for a Runtime capture. A frame of the base's size answers as before.
Every `--record` form judges the recording and the frame it took before anything is sent or
written ([lab-recording.md](lab-recording.md), "A recording's size").

Workflow #392 V5b (0.12.139; [runtime-config.md](runtime-config.md), "Template variants",
"Offline"; [package-reference.md](package-reference.md), "Template variants"): the readings of a
saved frame, `recognize`, `detect-page`, `current-page`, `is-visible`, `layout probe`, the dry
runs of `tap-target` and `navigate` and the `--scene` paths of the four verbs, take
`--template-variants <name>[,<name>...]` (MCP `template_variants`), the template variants of the
instance whose frame it is, and read the package as it is prepared for such an instance: each
template from the first variant given that holds an image of it at
`resources/template_variants/<name>/<template_path>` (the template's whole path below
`resources/`), else from its own path; the layout probe searches with the image so chosen. An
answer given the option names them (`template_variants`); without it every answer is as before.
`package check` answers, for a package that carries variants, `template_variants` `{templates,
variants [{name, covers}]}`.

#479 TPL-LIVE (0.12.121; [runtime-config.md](runtime-config.md), "Template allowance", "Live"):
the client forms that judge templates on Runtime captures themselves, `do --capture --dry-run`,
`ensure --capture` (planned or pressed), `wait --capture` and `recover --capture`, judge under the
instance's template allowance in effect, read from the Runtime (`Status`, `RuntimeFactSnapshot`)
before anything is captured, as its runs are judged; an answer judged under one above 0 carries
`template_allowance_milli`. One that cannot be read refuses the form (`instance_not_found`,
`invalid_fact_snapshot_record`, `config_value_invalid`), never judging without it. Workflow #392
(0.12.139): they read each template for the instance's template variants in effect, read with the
allowance and refused as it is ([runtime-config.md](runtime-config.md), "Template variants",
"Live"); and the first three judge each frame set by the Runtime's own answer (`DisplayRuleView`)
when its manifest declares `runtime-client` 22 or later ([display-adapter.md](display-adapter.md)
section 11, "The rule in effect"). Workflow #392 RM-1 (0.12.141): with them they read the
Runtime's switch of the second comparison on a resampled frame (`execution.smoothed_retry.enabled`,
off by default and on a Runtime that renders no row of it), refused alike, and judge by it as its
runs do ([runtime-config.md](runtime-config.md), "A second comparison on a resampled frame",
"Live"); a template evaluation of any answer that reached its bar only on that comparison carries
`smoothed` `{sigma_milli, scale_milli, dx, dy}`. Workflow #392 RM-1b: a
template read from one of the instance's variants is compared once, live and offline alike, as
the instance's runs compare it.

Since 0.12.199 the offline readings of a saved frame larger than the base compare a template once
too, as the Runtime ships, and a second time only with `--smoothed-retry` (MCP `smoothed_retry`),
given to judge as a Runtime whose `execution.smoothed_retry.enabled` is `true` does; until then they
compared a second time whatever the switch said (but for the page of `observe --scene`, compared
once, beside targets compared twice). The commands that take it are `recognize`,
`detect-page`, `current-page`, `is-visible`, the dry runs of `tap-target` and `navigate`, the
`--scene` paths of `observe`, `do`, `ensure` and `wait`, `unknown-screen probe`, `resource
regression` (one switch for the whole run), `replay` (with and without `--select`), `package
list-check` and `package dry-run`, beside `layout probe --calibration-root`, below, since 0.12.198.
Each answer says which it was, `smoothed_retry` `true` or `false`, and so do the details of a
refusal the reading decided (no page, two pages, the page of no guard, a target not found, a wait
not met, a failed run of cases, frames or list steps). It reads no Runtime: whoever asks says how
the Runtime is set. Where no saved frame is judged the switch is refused `validation_failed`
(`conflicting`): beside `--capture`, without `--scene`, with `detect-page --check-pages`, which
evaluates nothing and whose answer does not carry the member (nor does `recognize`'s for a
click-only target). `recover --scene`, `locate`, `layout probe` without a calibration root and
`recognition-regression` compare once in any case and do not take it.

Workflow #392 DA-L0 (0.12.83; [display-adapter.md](display-adapter.md) section 14): `layout probe
--scene <png> (--package <path> | --zip <file>) [--page <id>] [--tolerance-px <n>]
[--template-allowance-milli <n>]` (#479 TPL-ALLOW, 0.12.116: the option, which `detect-page`
takes too, is an instance's template allowance, [runtime-config.md](runtime-config.md), "Template
allowance"; a mark found by it alone carries `allowance` `reached` `allowance`; #479 TPL-OFFLINE,
0.12.120: every offline reading of a saved frame takes it, within the key's range, and its answer
then carries `template_allowance_milli`; Workflow #392 V5b, 0.12.139: and `[--template-variants
<name>[,<name>...]]`, above) (MCP
`ac_layout_probe`), a row of the authoring module, needs `offline` and `read_only`, is
`available` and declares `no_effect`. It reads its package and its scene as `recognize` does and
takes a frame of the base's orientation, at least its height and of its ratio or wider, brought to
the base's height and resampled once (a frame the run path's frame gate takes as the base's has no
room); for every template mark the chosen pages name, with the rule that names it, it answers where
the mark is found on that frame against the place the base gives it (`dx`, `dy`, the base place
taken per axis from the recording's default box, `unknown` where it cannot be), how many places
reach its threshold, a class (`start`, `centre`, `end`, `other`, `missing`, or `as_mapped` without
room; none for a found mark whose base place across is unknown, counted `unknown`), the counts,
the distinct `dx` values and one line of reading per page and overall, and lists every other mark
as not probed. Every option is given once; the line is parsed by its read list. A frame of another
orientation, lower than the base or narrower than its ratio is refused `lab_scene_size_unsupported`
with `orientation_mismatch`, `scale_below_base` or `ratio_below_base`. Workflow #522 S2
([display-adapter.md](display-adapter.md) sections 12 and 14): `[--factor-milli <n>]
[--anchor-area screen|safe_area] [--inset-left-px <n>] [--inset-top-px <n>] [--inset-right-px
<n>] [--inset-bottom-px <n>]` measure under a display rule by factor, any frame the frame gate
takes under it, both rooms and each mark's place along each axis answered; `--sweep
[--sweep-from-milli <n>] [--sweep-to-milli <n>] [--sweep-coarse-milli <n>] [--sweep-fine-milli
<n>] [--sweep-marks <id>[,<id>...]] [--sweep-limit-s <n>]` sweeps the factor and answers at the
best, with the curve. `recognize`, `detect-page`, `current-page` and `is-visible` take the same
rule's options and read their saved frames under it, their answers naming `display_rule`.

Workflow #522 C4 ([display-adapter.md](display-adapter.md) section 14): `layout probe` with
`--calibration-root <game directory>` (MCP `calibration_root`) reads the root's registry, page
list and calibration declaration, that server's feature package and one saved scene. It takes
the template options, anchor area, insets and `--sweep-limit-s`, refusing a manual factor, page,
tolerance or sweep. The run's three steps and page rules yield only a `first_frame_candidate`;
expiry or a failed match yields no candidate. The Runtime alone takes a second frame and stores
a verified result. Since 0.12.198 its page check compares a template once, as the Runtime ships, and
a second time only with `--smoothed-retry` (MCP `smoothed_retry`, for a Runtime whose
`execution.smoothed_retry.enabled` is `true`); the answer says which.

Workflow #522 C (0.12.183; [display-adapter.md](display-adapter.md) section 14, "The boxes of a
page"): `layout boxes (--scene <png> | --frame-width-px <n> --frame-height-px <n>) (--package
<path> | --zip <file>) [--page <id>] [--factor-milli <n>] [--anchor-area screen|safe_area]
[--inset-left-px <n>] [--inset-top-px <n>] [--inset-right-px <n>] [--inset-bottom-px <n>] [--out
<png>]` (MCP `ac_layout_boxes`), a row of the authoring module beside `layout probe`, needs
`offline`, is `available` and declares `mixed` (`--out` refused under `--dry-run`, its picture a
file written). For every box of the chosen pages it answers where a run places it on that display,
by the display adapter's own placement, its anchor and whether it fits; with `--out` it writes the
frame with the boxes drawn on it to that file. Every option is given once; the line is parsed by
its read list.

The offline trial of an unknown screen (0.12.186;
[contained-page-observation.md](contained-page-observation.md), "The offline trial"):
`unknown-screen probe --scene <png> --root <game root> --server <server>
[--template-allowance-milli <n>] [--template-variants <name>[,<name>...]] [--factor-milli <n>]
[--anchor-area screen|safe_area] [--inset-left-px <n>] [--inset-top-px <n>] [--inset-right-px <n>]
[--inset-bottom-px <n>]` (MCP `ac_unknown_screen_probe`), a row of the authoring module, needs
`offline` and `read_only`, is `available` and declares `no_effect`. It answers what a run would
press on a saved frame no page is recognised on, and why, with every text read. Every option is
given once; the line is parsed by its read list.

Colors of an area: `color probe (--scene <png>... | --pos <png>... --neg <png>...) --rect
<x,y,width,height> [--against <x,y,width,height>] [--color <r,g,b>]... [--tolerance <n>]
[--base-width-px <n> --base-height-px <n>]` (MCP `ac_color_probe`), a row of the authoring module,
needs `offline` and `read_only`, is `available` and declares `no_effect`. It measures one rectangle
of saved frames, so that an author chooses colors and thresholds from numbers; the answer holds
numbers, never a pixel's place, a text or a file's name. A package declares the first of the two,
`share`, on a color probe ([resource-declarations.md](resource-declarations.md), "a share of an area's
pixels"); none declares the second yet.

- **Where the rectangles lie.** With a base (`--base-width-px`, `--base-height-px`, for example 1280
  and 720) `--rect` and `--against` are in the base's pixels, and a frame of another size is brought
  to the base first, by the frame gate and the one resample a run's frame takes; a frame the gate
  refuses is `lab_scene_size_unsupported`. Without a base they are in the frames' own pixels, and the
  frames are all of one size. A rectangle that does not lie there is refused, never cut.
- **`share`**, with a color: `floor(1000 * near / all)` of the rectangle's pixels, a pixel being near
  when it is within `tolerance` (0 to 32, 16 without it) of one of the colors on each of R, G and B,
  as `keep_colors` keeps it ([recognition-preprocess.md](recognition-preprocess.md)). `by_tolerance`
  is the same at 8, 16, 24 and 32, `inset` with the rectangle drawn in by 1 and 2 pixels on every
  side (null when nothing is left).
- **`compare`**, with `--against`, a rectangle that shares no pixel with the first: the per-channel
  median of each (the value at which half of the pixels is reached), and the first less the second,
  in luma (`luma_delta`, of `floor((2126 R + 7152 G + 722 B) / 10000)`; above 0 where the first is
  lighter) and on each channel (`rgb_delta`). One constant added to both rectangles leaves the
  differences as they are, but where it cuts one off at 255.
- **`moved`**: the least and the greatest of the same with the rectangles in their place and moved
  together by a pixel each of the eight ways; `ways` counts those that stay in the frame.
  `one_pixel` is what the size alone holds: `share_limit_milli`, `floor(1000 (w - 1)(h - 1) / (w h))`,
  above which a share is lost by one pixel, and `medians_hold`, whether `2 (w - 1)(h - 1) > w h` for
  both rectangles. A thin strip holds little (3x12: 611) and is answered as it measures.
- **`main_colors`**: the three colors most of the rectangle is made of, the largest first, each with
  its pixels and its share. They are taken one after another from the pixels left over: the colors
  left are sorted into cubes of `tolerance + 1` levels a side, counted from 0; every pixel left within
  `tolerance` of the median of the fullest cube belongs to the color, and the median of those pixels
  is the color. Of equals the lower in R, then G, then B goes first, so the answer depends on the
  pixels alone, not on their order. No pixel is counted twice: the share a color has as `--color` may
  be larger.
- **`range`** is the least and the greatest over the frames of `--scene`. **`groups`**, with frames
  that should pass (`--pos`) and frames that should not (`--neg`), counts each frame by the worst of
  its place and of those a pixel off: its lowest share and luma difference in `pos`, its highest in
  `neg`. Where the lowest of `pos` is above the highest of `neg`, `suggested` is halfway between
  them, rounded up, with each group's distance from it (`margin_pos`, `margin_neg`); otherwise
  `separable` is false, `suggested` null, and `reading` says why. For a share it also says whether
  the rectangle's size holds that threshold a pixel off (`holds_a_pixel`). For `rgb_delta` the two
  groups are spans on each channel over all those places, and suggested is the middle of the
  differences of `pos` (`delta`) with the tolerance halfway between the furthest of `pos` and the
  nearest of `neg` from it, at most 32.

#463 SEL-F (0.12.83; [lab-recording.md](lab-recording.md), "Converting a package from its own
files"): `package fix-select --package <directory> --variable <name> [--fixed <name,name,...>]`
(MCP `ac_package_fix_select`), a row of the authoring module beside `package edit`, needs
`offline`, is `available` and declares `preview` (`dry_run`). It converts a package's select whose
wanted item is a package variable into the fixed form from the package's own files, the converted
package admitted in memory before the files it changed are written as `package edit` writes them;
a refusal (`record_select_invalid` with its `select_problem`) writes nothing.

Workflow #503 LIST-A3 (0.12.91; [resource-readings.md](resource-readings.md), "List readings",
"Offline"): `package list-check --package <path> --frames <directory> [--step <operation id>]`
(MCP `ac_package_list_check`), a row of the authoring module, needs `offline` and `read_only`, is
`available` and declares `refused` with `offline_device_scope_forbidden`, as `replay` does: it reads
its package and its frames as `replay` does and writes nothing. For one `read_list` step, or every
one of the task, it answers the kernel's dry run of the list reading over the frames: every
position the scan read with the reads of its name (the text, its confidence, the mark, the nearest
wanted key and alias, the distance and the limit) and what it gives the list, and the wanted keys a
card showed and those none showed; without `--json` it prints that as text for a person. A list
not whole is `package_list_check_not_whole`; every option is given once, and the line refuses a
flag off its list and any positional. Workflow #503 LIST-B (0.12.93): for a position whose key is
a picture identity of a layout's pool, each read carries `pictures`, the identity mapping's
judgement of each sample (the mark, the best key and the best `other` entry with their targets and
scores, the threshold and the margin), which the check prints and compares nothing of.

Each command has `status`, `available`, `reason_code`, `needs`,
`availability_scope: offline_declaration` and `dry_run_mode`, with
`dry_run_refusal_code`, `dry_run_forms` or `dry_run_marker` as that mode requires
(`actinglab-dry-run.md`). `available` is true only for the
`available` status. Status values are:

- `available`: an implemented offline handler has a normal path with its caller
  supplied inputs; this does not promise a particular input will validate.
- `retired`: the current route returns its defined retirement error.
- `reserved`: the route has no implemented normal operation.
- `unavailable`: the current handler always refuses the requested operation,
  with the existing failure code stated in `reason_code`.
- `unverified`: required Runtime, device, provider, configuration or material
  availability is not established by this offline query.

Runtime-dependent entries remain unverified even when the client code is
compiled. Their normal execution still requires the existing admission and
error handling. Retired command entries remain discoverable; the query does
not invoke their handlers. Session access/transport summaries mark the retired
file queue and daemon authority explicitly and identify Runtime as the current
execution authority. Lease, authentication and direct-device-access constraints
remain in their existing contracts.

Capture backends retain their declared choices and asset requirements, with
`declared_support` separate from `available`. Client configuration and asset
names do not establish the Runtime's actual backend or provider readiness.
Backend availability is unverified and `availability_checked` is false.
Workflow #411 Lab L4: the backend listing names what the Runtime can use.
`capture_backends` lists the capture choices an actingd instance may name
(`capture_backend`): `adb`, `droidcast_raw`, `nemu_ipc`, `scrcpy` and (Workflow
#515 ACIPB-WIRE) `acipb`, `scrcpy`
with `device_kinds: ["emulator", "handset"]` (`["handset"]` before 0.12.170,
#402 SCRCPY-EMU) since both kinds select it (`device-binding.md`), `acipb` with
`device_kinds: ["handset"]`, an Android handset's alone; each has
`declared_support: true` and status
`unverified`. The automatic choices `auto` and `auto-fastest` stay listed with
`declared_support: false`, status `unavailable` and `reason_code`
`capture_backend_must_be_explicit`, because actingd refuses an instance that
names one. `touch_backends` lists the input backends an instance may name
(`touch_backend`; Workflow #515 ACIPB-WIRE: `acipb` the fifth, with `device_kinds:
["handset"]`, its `gestures` the coordinate gestures and the three segmented drags, on a
frame the Runtime captured, its back key alone in the capability table's `input.key`
row as `adb_shell_input`'s, not yet verified on such a phone), each with `gestures`,
the Runtime input actions it performs,
as declared support with status `unverified`: `nemu_ipc` performs `tap`, (HS-4,
#402, since 0.12.39) `long_tap` and `swipe`, and the three segmented drags
(`single_touch_drag_with_vertical_brake_v1`,
`single_touch_drag_with_pause_and_brake_v1` and, Workflow #406 T3, the path drag
`single_touch_path_drag_v1`), only on a frame the Runtime captured
(`nemu_input_frame_required`), the back key on such a frame too (Workflow #463 KB-1), and, since
0.12.190, `key` for every key given by Android's key code and `text` for a text of printable ASCII
characters, neither needing a frame: all keys and texts go out through the instance's adb
([runtime-interface.md](runtime-interface.md), "The keys an input sends"); its reset needs no
frame (`v012-register.md` §1.268). Workflow #434 LW-1 (0.12.67, §1.435): actinglab's `tap`,
`swipe` and `long-tap` without `--record` read the instance's status once, on every instance,
and, where its capability table names `nemu_ipc` as the input of the press, capture one frame
through the Runtime first (its reference alone) and send the press on it (the answer's
`input_frame`), as a recorded press does; on every other instance they capture nothing. Where the
Lab reads "this input needs a frame": the `evidence_ref` of an input row of the instance's
capability table (`input.tap`, `input.long_tap`, `input.swipe`, …, in `Status`) is the instance's
configured touch backend, and the Lab decides as the Runtime does, which presses only on a frame
when that backend is `nemu_ipc` (`runtime-host` `host/nemu_input.rs`, `nemu_input_check`, reads
the configured `input_backend`); the table has no member of its own for it (one would be an
interface revision). A status that cannot be read stops no press: it is sent without a frame, as
before LW-1, and the Runtime refuses it where the input needs one (`nemu_input_frame_required`);
the answer's `touch_backend_warnings` says the status was not read (fix round 2: a refusal's is
in its `details`, the Runtime's refusal of that press too). A frame the Runtime no longer
holds when the press names it (`input_frame_unavailable`) is captured once more and the press
sent once more under the same lease, once (`input_frame_captured_twice`). A key of another
spelling and any other text are refused there (`nemu_input_capability_unsupported`, nothing sent),
the refusal's `details.hint` saying what that input takes. Workflow #463 KB-1
(0.12.69, §1.447): actinglab's `key` is sent by that same path: where the capability table names
`nemu_ipc` as the input of `input.key`, `key back` reads the status, captures one frame and is
sent on it, with the one retry and the warnings of a press; every other key is
sent without a frame; elsewhere nothing is captured. The refusal of `key` and `text`
carries `details.hint`, what presses instead, where the capability table says the instance's
input does not implement `input.key` or `input.text` (since KB-1 the table says `input.key`
supported on `adb_shell_input`, whose row's failure semantics name the back key
alone; KB-1 fix round 1: a refused key outside the key vocabulary there, such as `key home`,
carries the hint that this input sends only `back`, decided by the key vocabulary and the input
the table names, not by the refusal's code); `maatouch` performs `tap`, `long_tap`, `swipe`,
the three segmented drags, `key` (every key it is given) and `text`; `minitouch` the same without
`key` and `text` (a key answers a fatal device error before anything is sent, and the table says
`input.key` unsupported); `adb_shell_input` performs `tap`, `long_tap` (as a swipe that stays at
its point), `swipe` and (Workflow #406 T3, plan Q18 (a)) the three segmented drags
through `input motionevent`, from the device's Android SDK level 23 (Workflow #406
T4 corrected this list, which named no segmented drag for `adb_shell_input` and no
path drag), and (KB-1) the back key alone, as one `input keyevent KEYCODE_BACK` through the same
`adb shell` path its taps take (fix round 1: every other key is refused by the Runtime before
anything is sent and before an intent is written; since the key train with its
own code, `input_key_unsupported`).
The `gestures` lists name `key` only for an input that sends more than the back key
(`maatouch`, `nemu_ipc`); the back key of `adb_shell_input` is in the capability table's
`input.key` row. The value lists of `schema control`
(`capture_backend`, `touch_backend`) and `session instance registry`
(`capture_backends`, `touch_backends`) name the same explicit choices, without
the automatic ones.
Discovered recognition-pack metadata is likewise unverified until normal
resource admission. Built-in template/color operations and Runtime provider
requirements are distinguished in the engine summary.

`schema_domains` and Lab2 `schema_versions` describe separate contract domains:
CLI envelope, legacy task, task operation, recognition pack, control and package
locator. No common highest version is defined. Each resource still passes
its existing version-specific validation; schema support does not prove an
installed resource or provider is usable. Workflow #336 PKG-S4 (option 丙): the package
locator domain, `package_locator`, says a package is found `by` its `path` and lists the
`readings` its path may choose (`["directory", "zip", "json"]`, `package-reference.md`
"Containers"); no package reference or digest form is offered. The recognition pack domain lists `0.1` and `0.3` through
`0.7`; a pack is written at `0.7` only when it declares a `color_digest`, a `color_share` or
`composite` target or a per-target color `max_distance` (`selection-graph.md`).

`lab unpin --artifact-id <artifact-id> --pin-sequence <sequence>
--pin-event-id <event-id>` requires `running_runtime`. It releases only the named
object's exact Lab pin through RuntimeDebugSession and the existing Runtime
channel. Repeated flags, extra targets, and noncanonical identifiers are rejected.
The Lab/Lab request carries its own request/correlation identity; Runtime and the
Ledger resolve the original material identity rather than trusting a supplied
identity or requiring the old capture correlation.

The result's receipt contains the verified identity, original pin, durable Lab
request and durable PinReleased reference. `already_released` returns the original
release without appending another release. Unknown or non-Lab pins and sealed
eviction objects are denied. Communication timeout remains an unknown result
associated with the original request; the command does not retry a state change
or require a follow-up event query after a successful response. A release proves
neither deletion nor current eligibility: other pins, permanent evidence, Lab
references after the release prefix, close/summary/settlement and success
conditions still govern the original eviction path.

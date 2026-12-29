# Lab recording (`record start` / `mark` / `status` / `stop`, `--record`)

A Lab recording turns a sequence of real screens into a linear-steps task package: each
step is one screen with its recognition marks and at most one effect, a click rectangle or
an application operation (R24), and the last step only recognizes. This contract
(Workflow #336) covers the recording state, the commands that build it, the six mark
families (#411 Lab B-9 added the value test) with their mark-time self-test, steps and
transitions, remediation, application
steps, optional steps, `--record` on the device commands and the recording lock, and then
the package `record stop` generates, checks and writes ("Package generation"). Workflow #449
REC-ARCH: a recording kept only as material is ended with `record archive` and made active again
with `record reopen` ("Archiving"), and a swipe sent with `--record` is a step ("`--record` on
device commands"). #463 L1: `do --capture --record` records a whole step in one call, its marks,
its press and the next step's frame ("One call per step"). #463 R1: a step may choose in a list of
fixed slots by the name read in each slot, its click the slot it chooses ("Selecting in a list").
#463 R2: a stopped recording takes an ending from a frame, a screen that ends the business another
way after its last press, without recording again ("Endings"). #463 R4: it also takes an optional
step after the effect of one of its steps, a pop-up after which the path goes on, from a frame and
without recording again ("Inserting an optional step after stop"); and #464 P4: `record stop` keeps
the output an earlier stop wrote, refuses a `--lab-dir` inside an installed root and answers the
skeleton of the adoption ("Writing", "Output"). #463 S1-1: `tap`, `swipe` and `long-tap --record`
record a press by the command that makes it, with the screen before it and the screen after it, no
rectangle and no carrier package ("Recording while playing"). #463 S1-7: a recording holds its
instance: `record start` pauses the instance's scheduling with a reason of its own and the end of
the recording resumes only that pause ("A recording holds its instance"). #463 S2-1: `record ready`
lists at once everything a recording still lacks before `record stop` can make its package, and its
state ("What a recording still lacks: `record ready`"). #463 S2-2: `record review` answers each step
as the screen before, the press and the screen after, and writes previews with the press and the
boxes drawn on copies ("Reviewing a recording step by step: `record review`"). #463 S2-7: a page
transition may name frames the recording already stored in place of files, and a press before the
last can be dropped when its stored frames do not contradict that it changed nothing (fix round 1:
by two comparisons, the whole frame and the neighbourhood of the press), and given back
("Transitions", "Steps, frames and remediation"). #463 S2-6: a step that chooses one item among
several is marked first as holding a choice and refined later by its select, the mark kept in the
recording meanwhile and listed by `record ready` until it is refined; the wanted value of every
select, the refined choice's among them, is a variable of the package (fix round 1; "Marking a
choice first", "The wanted value is a variable of the package"). #463 S2-8': the swipes recorded
before a press are folded into one scrolling search of that press, no steps of the package any
more, and unfolded again ("Folding swipes into a scrolling search"), on an active recording or
(fix round 1) on a stopped one as an amendment ("Marking after stop"). #463 KR-1: a step's effect
may be the back key in place of a click, declared on the recording after the fact and never sent
while recording; a click it replaces is kept inside it and given back when the key is taken back
("Key steps"). #463 S1-R: the previews `record review` writes may carry a ruler, on copies only
("A ruler on the pictures a recording hands back"). #463 SEL-F: a select that only finds the
package's own way gives the item it looks for, fixed, and its package declares no variable for it
("A select the package fixes").

The recording state lives in the Lab state directory. Nothing in this document writes to
the Runtime ledger; the clicks and application operations themselves are executed by the
Runtime and recorded there as any `do --capture` or `session app` is, and (#463 S1-7) a
recording's hold is a scheduling pause the Runtime sets, lifts and records as every pause.

## Files

```
<state>/record-<instance>.json                               the `record` command file (unchanged)
<state>/record-<instance>.lock                               recording lock (operating-system lock, empty file)
<state>/record-<instance>.lock.json                          {pid, command, acquired_at_unix_ms} of the holder
<state>/record-artifacts/<record_id>/lab/recording.json      actingcommand.lab-recording.v1
<state>/record-artifacts/<record_id>/lab/frames/<sha256>.png frames, content-addressed
<state>/record-artifacts/<record_id>/lab/crops/<sha256>.png  template crops, content-addressed
<state>/record-artifacts/<record_id>/lab/out/<package_id>.<zip|json>  the package record stop generated
<state>/record-artifacts/<record_id>/lab/archive-manifest-<n>.json      actingcommand.lab-recording-archive.v2 (Workflow #449; #463 S1-5: v1 on disk is read)
<state>/record-artifacts/<record_id>/lab/preview/s<nn>-<before|after>.png  previews record review writes (#463 S2-2); nothing reads them
<state>/record-artifacts/<record_id>/lab/preview/s<nn>-<before|after>-ruled-<edges|grid>.png  ruled previews record review --ruler writes (#463 S1-R); nothing reads them
```

`<instance>` and `<record_id>` use the file-stem rule of the `record` command: ASCII
letters, digits, `-`, `_` and `.` are kept, every other character becomes `_`.

The `record` command file is never written by the Lab recording; the step actions (`step`,
`candidates`, `amend`) keep their behaviour. The Lab recording
reads its `record_id`, `task_id`, `instance`, `status` and `started_at_unix_ms`, and
`recording.json` stores the first four (`record_started_at_unix_ms` for the last). Every
command compares them; a difference makes the Lab part unavailable
(`record_lab_unavailable`, reason `lab_recording_mismatch`). A `recording.json` that does not
decode is unavailable the same way, reason `lab_recording_unreadable`; the file is left as it
is (#411 A10).

Every stored frame or crop is read back only after its sha256 matches the recorded value
(`record_frame_hash_mismatch`). Writes are atomic (temporary file, then rename); a failed
command deletes nothing and names the files it already wrote.

## recording.json

```json
{"schema_version":"actingcommand.lab-recording.v1",
 "record_id":"…","record_started_at_unix_ms":0,"task_id":"daily_open","instance":"emulator-0",
 "status":"active",
 "game":null,"server":null,"locale":null,
 "defaults":{"template_threshold":0.95,"color_max_distance":20,"match_metric":"ccoeff_normed"},
 "coordinate_space":{"width":1280,"height":720},
 "created_at_unix_ms":0,"updated_at_unix_ms":0,
 "steps":[{"index":1,"page":"home","dropped":false,"converted_to_transition":false,
   "frames":[{"frame_id":"f0001","role":"primary","path":"…","sha256":"…","width":1280,"height":720,
     "byte_count":0,"source":"local_png","runtime_artifact":null,"capture_backend":null,
     "freshness":null,"recorded_at_unix_ms":0,"superseded":false}],
   "marks":[…],"reused":[],
   "click":null,"click_guard":null,"transition":null,
   "closed":false,"closed_by":null,"initiator":"Lab-CLI"}],
 "artifact":null}
```

- Workflow #434 LAB-2 ([lab-two-entries.md](lab-two-entries.md) §4.2 and §4.3, "Recordings";
  open point 6, the coordinator's ruling): every step and every mark carries `initiator`, the
  word of the process that added it: `Lab-CLI`, or `Lab-制包` / `Lab-救急` from
  `ACTINGCOMMAND_INITIATOR`. The recording lock carries the holder's word, and the save writes it
  on each step and mark the command added; those of earlier commands keep theirs. The member is
  required: a recording written before LAB-2 does not decode (no compatibility in the testing
  stage). A `session record step` of the session file carries it too.

- `index` is a serial number inside the recording, starting at 1 and never reused. Dropped
  steps and steps converted into a transition stay in the file. Every option that names a
  step (`--step`, `--drop-step`, …) uses the serial number. The package numbers the
  effective steps (neither dropped nor converted) again as 1..n; `record status` shows that
  number as `artifact_step`.
- Frame roles: `primary`, `sample`, `transition`, `transition_sample`. Frame sources:
  `local_png`, `lab_capture` (`capture --record`), `runtime_observation`
  (`observe --capture --record`, with the Runtime frame reference in `runtime_artifact`).
- All frames of a recording have one size; it becomes the package coordinate space and
  resolution (`record_frame_size_mismatch`). #463 R2 fix 1: an ending's frame given at a pure
  scale of that size is converted to it, and its frame entry keeps `scaled_from: {width,
  height}`, the size it was given at ("Endings"). Workflow #392 DA-5cd: that size is the base
  size, 1280×720 ("A recording's size"): `record start` writes it in the recording's header and
  refuses a display the Runtime last observed at another size, the first frame of another size is
  refused, `record stop` refuses a recording not at the base size, and (the train of DA-5) every
  path that records judges the recording and the frame it took before it sends anything; the
  first frame still records it as the recording's `coordinate_space`. The owner's direction of
  12-20 (0.12.183): on a display that is a pure scale of that base (1920×1080, 2560×1440,
  1334×750, …) every device frame is reduced to the base as it arrives, and its entry keeps
  `scaled_from`, the device frame's size; `scaled_from` thus marks any frame the Lab reduced, and
  a recording made at the base size holds none.
- Fields added later use `serde(default, skip_serializing_if)`: `application` (see
  "Application steps") and `optional` (see "Optional steps") are absent on steps without
  one; so are a click's `follow`, a template mark's `scales`, `mask` and `unique`, and a
  self-test's `matched_scales_milli` (see "Following a template", Workflow #396 REC-4); and
  (Workflow #390 LAB-2) a step's `forbidden` and `anchor`, a click's `gesture`, an
  execution's `to_point` and `duration_ms`, and the recording's `amended_at_unix_ms` (see
  "Forbidden marks and anchors", "Drags and long presses" and "Marking after stop"). #411 Lab
  B-9: a value-test mark keeps its declaration in `value_test: {left, op, right?}`, absent on
  every other mark, and has no `region` (see "Value tests"). #463 L2: a located-text mark keeps
  its `locate` in its `ocr` and its margin in `unique`, both absent on every other OCR mark (see
  "Following a located text"), and (fix 1) a click's `follow` keeps
  `names_changed_after_press: true` only when the followed mark's names were changed after the
  click was executed. A build before #463 L2 does not decode a `recording.json` that holds one
  (`ocr` and `follow` refuse the unknown member): its Lab part is unavailable,
  `lab_recording_unreadable`, and the file is left as it is; do not mix versions during a
  recording. #463 R1 (since 0.12.61): a step's `select` is absent on every step without one
  ("Selecting in a list"), so a recording without a select is byte-identical to one an earlier
  build wrote; a build before 0.12.61 does not decode a recording that holds one (the step refuses
  the unknown member), `lab_recording_unreadable` as above. #463 R2 (since 0.12.61): the
  recording's `endings` is absent on a recording without one ("Endings"), so such a recording is
  byte-identical to one an earlier build wrote; a build before 0.12.61 does not decode a recording
  that holds one, `lab_recording_unreadable` as above. Fix 1: a frame's `scaled_from` is absent on
  every frame the Lab did not convert. #463 R4 (since 0.12.63): a step's `inserted_after`, the
  recorded step an optional step inserted after the stop runs after ("Inserting an optional step
  after stop"), is absent on every other step, so a recording without one is byte-identical to one
  written before; the frames of such a step may carry `scaled_from` as an ending's do. #463 S1-1
  (since 0.12.64): a click execution's `before_frame`, `after_frame` and `after_capture` are absent
  on every press but one recorded by the command that makes it ("Recording while playing"), and its
  `sent_on_unstored_capture` on every press but such a press sent on a capture its command did not
  store (fix round 3), so a recording without such a press is byte-identical to one an earlier
  build wrote. #463 S1-2 (since 0.12.64): `after_capture`'s `interval_ms` and `still_ms` are absent
  on a record S1-1's build wrote, which loads as one whose screen after was not tested for
  stillness (`still` `null`); its `unfinished` is absent on every record but one whose after loop a
  failed capture ended. #463 S1-5 (since 0.12.64): an application operation's completed receipt
  keeps `executed_at_unix_ms`, when it was recorded (the Lab's clock, as a click execution's),
  absent on every operation an earlier build recorded ("Archiving", "The manifest",
  `at_unix_ms`). #463 S2-6 (since 0.12.68): a step's `choice` (`{marked_at_unix_ms}`, "Marking a
  choice first") is absent on every step not marked as holding a choice, so a recording without one
  is byte-identical to one an earlier build wrote; a build before 0.12.68 does not decode a
  recording that holds one, `lab_recording_unreadable` as above. #463 S2-8' (since 0.12.70): a
  folded swipe's `folded_into` and its press step's `scan_fold` ("Folding swipes into a scrolling
  search") are absent on every other step, so a recording without a fold is byte-identical to one
  an earlier build wrote; a build before 0.12.70 does not decode a recording that holds one (the
  step refuses the unknown member), `lab_recording_unreadable` as above. #463 KR-1 (since 0.12.70):
  a step's `key` (`{key, declared_at_unix_ms, replaced?, replaced_guard?}`, "Key steps") is absent
  on every step without one, so a recording without a key is byte-identical to one an earlier build
  wrote; a build before 0.12.70 does not decode a recording that holds one,
  `lab_recording_unreadable` as above, and nothing is owed to it. LINEAR-AGAIN: the recording's
  `again` ("Going again after stop") is absent on a recording without one, which is byte-identical
  to one an earlier build wrote; an earlier build does not decode one that holds it,
  `lab_recording_unreadable` as above.

## Commands

All commands accept the global `--json` and `--instance`. `record` and `session record`
are the same command. Errors use the 0.2 envelope and the exit codes 2 usage, 3 safety, 4
device, 5 Runtime/state, 6 not implemented.

### record start

```
record start --task-id <id> [--locale <l>] [--metric ccoeff_normed|ccorr_normed]
             [--template-threshold <0..1>] [--record-id <id>] [--force] [--holder …] [--lease-id …]
             [--display-frame-id <frame_id>] [--state-dir <dir>]
```

The `record` command file is written as before. The Lab recording is created next to it
with status `active`. Game and server come from the global options or the instance
configuration and may be left open; the locale must be given explicitly before stop.
Defaults: metric `ccoeff_normed`, template threshold 0.95, color distance 20.

The Lab part is `unavailable` (the session itself still starts) when the task id does not
match `^[a-z0-9][a-z0-9_]{0,63}$` (reason `task_id_invalid_for_lab_package`: the id names
the package task folder) or when the Lab directory of the record id already exists (reason
`record_id_reused`, for example `--record-id X --force`). A session started by v0.9.0
gets its Lab recording on the first `record mark`, with the defaults.

Output adds `lab_recording{status, reason?, path, record_id, defaults}`,
`record_flag_state_dir` (the state root `--record` commands use: `ACTINGLAB_SESSION_STATE_DIR`
or the default) and `record_flag_reachable` (whether this state root is that one; when it is
not, frames can only be added with `record mark --frame`).

#463 S1-7: `record start` holds the instance (its scheduling paused with the recording's own
reason, or another party's pause it finds), keeps the hold in the session header (`hold`; fix
round 2: written before the pause is sent, put back when the Runtime refuses the pause; #480 PG-2a,
since 0.12.73: put back after a pause that failed only when it is known that no pause with the
hold's reason stands) and answers `hold{state, reason?, taken_over?, paused?, warnings?,
runtime_error?, replaced_header?}`; it waits as the pause waits, up to 335 s; a pause the Runtime
refuses starts nothing ("A recording holds its instance").

Workflow #392 DA-5cd: before that, it reads the instance's display as the Runtime last observed it
and refuses one of another size than the base size 1280×720, `record_display_not_base`, before
anything is written or paused; it answers `display_last_observed` (`{width, height,
observed_at_unix_ms}`, or `null` when no display was observed). Fix round 1: it writes the base
size in the recording's header (`base_size`), and the recording's first frame is checked against
it ("A recording's size"). The owner's direction of 12-20 (0.12.183): a display that is a pure
scale of the base size starts a recording too, once the recording names its game (else
`record_game_missing`) and the Runtime maps such a display by a pure scale under the display
layout rule in effect (`DisplayRuleView`); `record_display_not_base` is a display that is neither.

**A phone frame for the start.** If the rule needs a rotation, give `--display-frame-id`
(MCP `display_frame_id`) the `artifact.frame_id` of one observation in an existing `frames`
(`ac_frames`) receipt, under `receipt.result.sequence.observations`. Use a frame of this
instance at the size the Runtime last observed. This is the Runtime's frame ID, not a recording
step's local frame number. The reference identifies an observation, not the command that returned
it, and grants no access. The Runtime keeps rotations for up to 64 observations per instance in
memory, with no time limit. A retained frame proves neither the current orientation nor that its
capture coincided with the size observation. The ID is not saved or reused for the first frame.

The option is single-valued and must name a canonical frame (`frame_` and 32 lowercase hex
digits). It requires a running Runtime, a known display larger than the base at the base's ratio,
a game and an installation declaring `runtime-client` 45 or later. Bad syntax or the base size
is `validation_failed`, a missing size is `device_error`, and an insufficient or unknown revision
is `runtime_operation_unsupported`. A non-recordable size and a missing game keep the refusals
above. The same connection and the same one size read are used. The single `DisplayRuleView`
names that ID, never an inferred rotation; no frame is captured. A refusal or a translation
keeps its own error. Only a pure scale with a recorded rotation from the Android ACIPB frame
header (`frame_header`) or iOS ACIB picture (`picture_shape`, matching its shape) passes.
An accepted map without that evidence is `device_error`, even when the Runtime could map the
size without knowing a rotation. There is no retry without the ID. A refusal precedes the status
read, session header, hold takeover and pause, including with `--force`.

### record mark

```
record mark [--step <n>] [--frame <png>] [--sample <png>]… [--page <name>]
            [--template <id>=x,y,w,h[@x,y,w,h]]… [--scales <f>,…] [--color <id>=x,y,w,h]… [--reuse <id>]…
            [--forbid <id>]… [--anchor <id> | --no-anchor] [--box <recognize|press>=x1,y1:x2,y2]…
            [--click x,y,w,h | --click-from <id> | --click-follow <id> | --click x,y,w,h --click-follow <id>
             | --click x,y,w,h --drag-to x,y,w,h --duration-ms <ms> | --long-press x,y,w,h --duration-ms <ms>
             | --click x,y,w,h --brake-corner x,y,w,h]
            [--click-guard <id>] [--click-retry <n>]
            [--replace-click] [--remove <id>]… [--optional [--settle-ms <0..60000>] | --not-optional]
            [--dry-run] [--state-dir <dir>]
record mark [--step <n>] [--frame <png>] [--template …]… [--color …]… [--reuse <id>]…
            --application <launch|restart|stop|force-stop> [--replace-click]
record mark --step <k> --transition none|page|window [--frame <png>] [--sample <png>]…
            [--template …]… [--color …]… [--reuse <id>]… [--transition-timeout-ms <ms>]
            [--min-ms <a> --max-ms <b>] [--replace-transition]
record mark --drop-step <n> | --reopen-step <n> | --close-step | --to-transition <n>
record mark --fold-scan <b> --fold-first <a> | --unfold-scan <b>
record mark --ending --frame <png> --outcome-key <key> [--sample <png>]… [--page <name>]
            [--template <id>=x,y,w,h[@x,y,w,h]]… [--scales <f>,…] [--color <id>=x,y,w,h]… [--reuse <id>]…
record mark --remove-ending <key>
record mark --optional-after <k> --frame <png> [--sample <png>]… [--page <name>]
            [--template …]… [--scales <f>,…] [--color …]… [--reuse <id>]…
            (--click x,y,w,h | --click-from <id> | --click-follow <id> | …) [--settle-ms <0..60000>]
record mark --remove-inserted <n>
record mark [--step <k>] [--click-guard <id>] [marks…] --key back [--replace-click]
record mark [--step <k>] --no-key
record mark --request <file> | --request-json <json>
```

#463 KR-1: `--key back` (request form `"key": {"key": "back"}`) makes the step's effect the back
key, declared and never sent; `--no-key` (`"key": false`) takes it back ("Key steps").

The request form (`actingcommand.lab-record-mark.v1`) carries every capability, including
the color digest, OCR, check and value-test families:

```json
{"schema_version":"actingcommand.lab-record-mark.v1",
 "step":null,"frame":"D:\\frames\\f1.png","samples":[],"page":"home",
 "add":[{"id":"ui/start","family":"template","region":{"x":1180,"y":664,"width":73,"height":25}},
        {"id":"state/start","family":"color","region":{"x":1173,"y":680,"width":1,"height":1}},
        {"id":"hud/strip","family":"color_digest","region":{"x":0,"y":640,"width":1280,"height":80},
         "columns":16,"rows":2,"max_mean_milli":1500,"max_cell":12},
        {"id":"text/start","family":"ocr","region":{"x":1180,"y":664,"width":73,"height":25},
         "languages":["en"],"timeout_ms":1000,"match_mode":"contains","expected":["START"],
         "case_sensitive":false,"minimum_confidence":0.8,"model_ref":"model","model_sha256":"<64 hex>"},
        {"id":"check/ready","family":"check","all_of":["ui/start","state/start"]}],
 "reuse":[],"remove":[],
 "click":{"from":"ui/start"},"click_guard":null,"retry":null,"replace_click":false,
 "transition":null,"replace_transition":false,"step_action":null,"application":null,
 "optional":null,"optional_settle_ms":null}
```

A value test (#411 Lab B-9, request form only): a value read at the left region must be at
least 25000, and a second one at most twice a capacity read at the right region:

```json
{"schema_version":"actingcommand.lab-record-mark.v1","step":2,
 "add":[{"id":"value/count","family":"value_test",
         "left":{"region":{"x":1040,"y":20,"width":120,"height":28},"languages":["en"],
                 "timeout_ms":1000,"minimum_confidence":0.8,"model_ref":"model",
                 "model_sha256":"<64 hex>","trim":"whitespace_v1",
                 "value":{"type":"unsigned_integer","min":0,"max":9999999}},
         "op":"ge","right":{"const":25000}},
        {"id":"value/pair","family":"value_test",
         "left":{"region":{"x":600,"y":20,"width":80,"height":28},"languages":["en"],
                 "timeout_ms":1000,"minimum_confidence":0.8,"model_ref":"model",
                 "model_sha256":"<64 hex>","trim":"whitespace_all_v1",
                 "value":{"type":"unsigned_integer","min":0,"max":999,"format":"current_capacity"},
                 "part":"current"},
         "op":"le",
         "right":{"region":{"x":600,"y":20,"width":80,"height":28},"languages":["en"],
                  "timeout_ms":1000,"minimum_confidence":0.8,"model_ref":"model",
                  "model_sha256":"<64 hex>","trim":"whitespace_all_v1",
                  "value":{"type":"unsigned_integer","min":0,"max":999,"format":"current_capacity"},
                  "part":"capacity","mul":2,"add":0}}]}
```

A page transition after the click of step 3, a window transition, clearing it, and one step
operation:

```json
{"schema_version":"actingcommand.lab-record-mark.v1","step":3,
 "transition":{"kind":"page","frame":"D:\\frames\\loading.png","samples":[],
   "add":[{"id":"load/bar","family":"color","region":{"x":600,"y":358,"width":8,"height":4}}],
   "reuse":[],"timeout_ms":null},
 "replace_transition":false}
```
```json
{"schema_version":"actingcommand.lab-record-mark.v1","step":3,
 "transition":{"kind":"window","min_ms":1000,"max_ms":3000}}
```
```json
{"schema_version":"actingcommand.lab-record-mark.v1","step":3,"transition":{"kind":"none"}}
```
```json
{"schema_version":"actingcommand.lab-record-mark.v1","step_action":{"kind":"drop_step","step":4}}
```

The other step operations are `{"kind":"reopen_step","step":n}`, `{"kind":"close_step"}` and
`{"kind":"to_transition","step":n}`, and (#463 S2-7, the request form only)
`{"kind":"restore_step","step":n}`, which gives back a step `drop_step` dropped. #463 S2-8':
`{"kind":"fold_scan","step":b,"first":a}` (`--fold-scan b --fold-first a`) folds the swipes `a` to
`b - 1` into the scrolling search of the press `b`, and `{"kind":"unfold_scan","step":b}`
(`--unfold-scan b`) undoes it ("Folding swipes into a scrolling search"); `first` is
`fold_scan`'s alone. Unknown fields are refused at every level of the request
(`validation_failed`, exit 2).

#463 S2-7 (the request form only): a page transition whose frame is a frame the recording already
stored, named by its frame id (`record status` and `record frames` list them), here the loading
screen stage one captured after the press of step 3:

```json
{"schema_version":"actingcommand.lab-record-mark.v1","step":3,
 "transition":{"kind":"page","frame_id":"f0007","sample_frame_ids":[],
   "add":[{"id":"load/bar","family":"color","region":{"x":600,"y":358,"width":8,"height":4}}],
   "reuse":[],"timeout_ms":null}}
```

A click that follows a template mark, and a template mark with factors, a mask and a margin of
uniqueness (Workflow #396 REC-4, see "Following a template"):

```json
{"schema_version":"actingcommand.lab-record-mark.v1","frame":"D:\\frames\\f1.png",
 "samples":["D:\\frames\\f1_moved.png"],
 "add":[{"id":"ui/a","family":"template","region":{"x":40,"y":300,"width":64,"height":64},
         "search":{"x":0,"y":280,"width":640,"height":120},
         "scales":{"factors_milli":[1000,750]},"mask":{"type":"range","lower":150,"upper":255},
         "unique":{"margin_milli":50}}],
 "click":{"follow":"ui/a"}}
```

`"click":{"region":{…},"follow":"ui/a"}` declares the offset form.

A click that follows a located-text mark, the card whose name is `BETA` in a row of four cards,
on a screen its title template recognizes (#463 L2, see "Following a located text"):

```json
{"schema_version":"actingcommand.lab-record-mark.v1","frame":"D:\\frames\\cards.png",
 "samples":["D:\\frames\\cards_shuffled.png"],
 "add":[{"id":"ui/title","family":"template","region":{"x":40,"y":40,"width":200,"height":48}},
        {"id":"text/card","family":"ocr","region":{"x":100,"y":200,"width":600,"height":240},
         "languages":["en"],"timeout_ms":1000,"match_mode":"exact","expected":["BETA"],
         "case_sensitive":false,"minimum_confidence":0.8,"model_ref":"model","model_sha256":"<64 hex>",
         "locate":{"normalize":"identity_v1","blocks":"detect","line_merge":{"gap_factor":0},
                   "cells":{"x":0,"y":0,"width":140,"height":240,"pitch_x":150,"pitch_y":240,
                            "columns":4,"rows":1}},
         "unique":{"margin_milli":50}}],
 "click":{"follow":"text/card"}}
```

A page that forbids a mark of another step and is anchored by its own template, and the
gestures (Workflow #390 LAB-2, see "Forbidden marks and anchors" and "Drags and long presses"):

```json
{"schema_version":"actingcommand.lab-record-mark.v1","frame":"D:\\frames\\f2.png",
 "add":[{"id":"ui/title","family":"template","region":{"x":40,"y":20,"width":64,"height":24}}],
 "forbid":["ui/popup_close"],"anchor":"ui/title",
 "click":{"region":{"x":600,"y":500,"width":80,"height":80},
          "drag_to":{"x":600,"y":160,"width":80,"height":80},"duration_ms":400}}
```
```json
{"schema_version":"actingcommand.lab-record-mark.v1","step":3,
 "click":{"long_press":{"x":620,"y":340,"width":40,"height":40},"duration_ms":800},
 "replace_click":true}
```

A drag with a vertical brake (#411 Lab BD, see "Drags and long presses"):

```json
{"schema_version":"actingcommand.lab-record-mark.v1","step":3,
 "click":{"region":{"x":1000,"y":520,"width":60,"height":60},
          "brake_corner":{"x":200,"y":500,"width":60,"height":60}},
 "replace_click":true}
```

A path drag in a box (Workflow #406 T4, see "Drags and long presses"):

```json
{"schema_version":"actingcommand.lab-record-mark.v1","step":3,
 "click":{"region":{"x":400,"y":300,"width":480,"height":240},
          "path_drag":{"turns":4,"min_segment_px":60,"duration_ms":2000,"corner_hold_ms":50}},
 "replace_click":true}
```

`"clear_anchor": true` (`--no-anchor`) clears the step's anchor; `remove` takes a forbidden
mark off the page again.

Rules:

- `--request` cannot be combined with the shortcut flags; single-valued flags given twice,
  unknown flags and positional arguments are refused (`validation_failed`, exit 2).
- Order: locate the step, the frame, remove, add, reuse, samples, click, self-test. All
  marks pass or nothing is written (`record_mark_rejected`, exit 3, `details.marks[]` with
  one `{id, reason, …}` per refusal: one per refused mark, and a select's one per frame, or per
  screen and row of a scrolling select, all with the id `select`). #463 SEL-2L-a (since 0.12.74):
  its message, `N of M marks failed; nothing recorded`, counts marks on both sides: `N` the
  distinct ids `details.marks[]` names, `M` the marks the command judged, as before (a select
  counted as one); a select refused on 23 screens of 16 rows is `1 of M`, no longer `368 of M`.
  `details` is unchanged. `--dry-run` runs everything and writes nothing
  (`marks_validated`).
- Mark ids: 1–128 bytes without surrounding whitespace or control characters, not starting
  with `page/` or (#463 R1, the ids of a select's generated targets) `select/`
  (`record_mark_id_reserved`), unique among the marks of the effective steps
  and their transitions (`record_mark_id_conflict`). A removed or dropped mark frees its id.
- Template crops become `assets/<id lowercased, characters outside [a-z0-9_.-] replaced by
  _>.png`; two ids with one asset name are refused (`record_asset_name_conflict`).
- `--reuse <id>` adds a mark of another effective step to this step and tests it on this
  step's frames. The step's marks are its own marks plus the reused ones.
- `--sample <png>` adds a frame of the same screen; every mark of the step is tested on it. #463
  S2-5: beside a recognize box, a sample on which a box of the request is below its threshold is
  not added and not stored ("Drawing a box").
- `--remove <id>` removes the entry only; a mark reused elsewhere, named by a check or used
  as the click guard is refused (`record_mark_in_use`), and (the train of 0.12.70) so is the
  click guard a key keeps to give back with the click it replaced (`key.replaced_guard`, "Key
  steps").
- `--page <name>` (`^[a-z0-9][a-z0-9_]{0,47}$`) names the step's page.
- Workflow #390 LAB-2: `--template <id>=x,y,w,h@x,y,w,h` gives the template its search area
  (`search`, the part after `@`) as the request form does; only `--template` takes one
  (`validation_failed`, exit 2). `--forbid`, `--anchor`, `--no-anchor`, `--drag-to`,
  `--long-press`, `--duration-ms` and (#411 Lab BD) `--brake-corner` are described in
  "Forbidden marks and anchors" and "Drags and long presses".
- Click: exactly one of a rectangle (`--click`, inside the frame with width and height ≥ 1),
  a mark of the step (`--click-from`, copying the mark's region; for a template that is
  the crop, not the search area; a check or a value test has no region:
  `record_click_source_invalid`), and a
  template mark or (#463 L2) a located-text mark of the step the click follows
  (`--click-follow`, alone or with `--click`; see "Following a template" and "Following a
  located text"). `follow` with `from` is `validation_failed`.
  A second click needs `--replace-click` (`record_click_exists`); an executed click
  cannot be replaced before `--reopen-step` (`record_click_executed`). `--click-guard`
  names a template, color, color digest, check or value-test mark of the step, or (#463 L2
  fix 1) the located-text mark the click follows, which is its guard anyway
  (`record_guard_family_invalid` for any other mark, an OCR mark the click does not follow among
  them, the message naming the mark the click follows; a click that no longer follows the OCR
  mark its guard names is refused the same way). `--click-retry <n>` declares `{max_attempts n (2..5),
  interval_ms 1000}`; the request form takes any `interval_ms` in 1..5000.

Output: `{status, record_id, step, step_opened, frame, samples, marks, reused, removed,
click, application, transition, step_state{marks, frames, effect, transition, closed,
optional, forbidden?, anchor?}, closed_step, dry_run, forbidden?, after_stop?, select?, ending?,
removed_ending?, boxes?, choice?, scan_fold?}` (#463 S2-8': `scan_fold`, the fold of the swipes
recorded before the step, is present only on a press step that holds one, and `status` is
`scan_folded` or `scan_unfolded` for the fold's step actions, "Folding swipes into a scrolling
search"; #463 S2-6: `choice`, the step's choice mark
`{marked_at_unix_ms}`, is present only on a step marked as holding a choice, "Marking a choice
first"; #463 S2-5: `boxes`, the request's boxes as the step took them, is present
only with boxes, "Drawing a box"; #463 R2: `ending`, the ending the command took, and `removed_ending`, the one it
gave up, are present only then; such an answer names no step, its `status` is `ending_recorded` or
`ending_removed`, `marks_validated` with `--dry-run`; "Endings"; #463 R4: an optional step
inserted after the stop answers as a step, `step` its new serial number, with the status
`optional_step_inserted`, and one given up with `optional_step_removed`, `marks_validated` with
`--dry-run`; its `step_state` carries `inserted_after`, absent on every other step; #506 T2: a
press step inserted before a step answers so with `press_step_inserted` and `press_step_removed`,
its `step_state` carrying `inserted_before` and `presses`; #506 T3: a loop declared or given up
answers as an ending does, naming no step, with `loop_declared` and `loop`, or `loop_removed` and
`removed_loop`; #463
R1: `select`, the step's select with its self-test, is present only on a step that has one;
Workflow #390 LAB-2: `forbidden` lists the page's forbidden marks tested on the step's frames, and
`after_stop: true` says the recording is stopped and `record stop` will generate its package
again; both are absent otherwise). `step_state.effect` is `none`, `click_declared`,
`click_executed`, `click_indeterminate`, `application_declared` or `application_executed`, or
(#463 KR-1) `key_declared`, a key being never sent; `step_state.optional` is `null` or
`{settle_ms}`. #463 KR-1: `key`, the step's key as `recording.json` holds it (with the click it
replaced), is present only on a step that presses one ("Key steps").

### record status

The existing output, plus `lab`: `null` without a Lab recording, `{status:"unavailable",
reason}`, or

```
{record_id, status, coordinate_space, defaults, open_step,
 steps:[{index, artifact_step|null, page, dropped, converted_to_transition,
         frames[{frame_id, role, sha256, w, h, superseded}],
         marks[{id, family, self_test{status}, margin, value_test?, located_text?}], reused,
         entry: "any" | "page",
         click{rect, source, executed, outcome, attempts, needs_review, gesture?,
               names_changed_after_press?}|null,
         application{action, cli_verb, source, executed, attempts[], needs_review}|null,
         optional: null | {settle_ms},
         transition: null | {kind:"page", frames, marks, timeout_ms, source} | {kind:"window", min_ms, max_ms},
         closed, closed_by, forbidden?, anchor?, select?, choice?, inserted_after?,
         folded_into?, scan_fold?, key?}],
 artifact|null, amended_at_unix_ms?, endings?, record_flag_state_dir, record_flag_reachable}
```

#463 S2-8': a swipe folded into a press step's scrolling search carries `folded_into` (that press
step's serial number) and `artifact_step: null`, as it is no effective step; the press step carries
`scan_fold`, as `recording.json` holds it ("Folding swipes into a scrolling search"). Both are
absent on every other step.

#463 KR-1: a step's `key` (`{key, declared_at_unix_ms, replaced?, replaced_guard?}`, fix round 1:
`replaced_guard` the click guard the step had when the key was declared) is present only on a step
that presses the back key, as `recording.json` holds it; such a step's `click` is `null`, the click
the key replaced being `key.replaced` ("Key steps").

#463 S2-6: a step's `choice` (`{marked_at_unix_ms}`) is present only on a step marked as holding a
choice, as `recording.json` holds it, refined when the step has a `select` too ("Marking a choice
first"). What a recording still lacks, a choice not refined among it, is read with `record ready`
(`select_unrefined`); `record status` keeps no list of its own.

#463 R4: `steps` are listed in the order a run meets them: the steps recorded on the path by their
serial numbers, each followed by the optional steps inserted after it after the stop, by theirs (the
same order `artifact_step` numbers); `inserted_after` is present only on such a step ("Inserting an
optional step after stop").

#463 R2: `endings` is present only on a recording that holds one, as `recording.json` holds them
("Endings").

#463 R1: `select` is present only on a step that chooses in a list, as `recording.json` holds it
(its `declaration`, `marked_at_unix_ms` and `self_test`; "Selecting in a list"); its click's
`source` is `select`.

Workflow #390 LAB-2: `gesture`, `forbidden` and `anchor` are present only on a drag or long
press, a page that forbids marks and an anchored page; `amended_at_unix_ms` only on a stopped
recording marked again since its package was generated ("Marking after stop"). #411 Lab B-9:
`value_test` is present only on a value-test mark, its declaration ("Value tests"). #463 L2 fix 1:
`names_changed_after_press: true` is present only on a click whose followed located-text mark had
its names changed after the click was executed: its `rect` is where the new names are found, and
the recorded press is not what the package presses ("Following a located text"). #463 L2 fix 2:
`located_text` is present only on a located-text mark (an OCR mark that declares `locate`): the
mark as the recording holds it, every member a request that changes only its names gives again.

`click.outcome` is `declared` (no outcome yet), `executed` (Performed) or `indeterminate`
(the outcome of the last `do --capture --record` is unknown); `attempts` counts the earlier
outcomes moved aside by `--reopen-step`.

Workflow #449 REC-ARCH: for an archived recording (its session header `archived`) `record.status`
and `lab.status` are both `archived`: the instance has no active recording. The step table, which
archiving never rewrites, still says `active`; `lab.status` gives the session's state.

#463 S1-7: `hold{state, reason?}`, what the recording holds, read from the session header alone
(no Runtime is asked): `own`, `foreign` with the other party's reason, `none`, or `kept` ("A
recording holds its instance").

### record stop

Without Lab steps `record stop` behaves as before and adds `lab: null`; an empty active Lab
recording is stopped with the session. With Lab steps it generates, checks and writes the
package: see "Package generation". A build without the generator (#336 L3, L3b, L3c) refuses
with `record_stop_generation_not_implemented` (exit 6) and leaves both states active; the #336
L4 build refuses a recording with an optional step the same way (`details.reason:
"optional_steps"`). #463 S1-7: a stop that ended the recording (no dry run) then releases the
recording's own hold and adds `hold` when the recording held one; a refused stop keeps it ("A
recording holds its instance").

## Marks and the mark-time self-test

Every mark is tested when it is recorded, on every live frame of its step (primary and
samples, not superseded frames). The result is `passed`, `failed` or `not_evaluated`; any
`failed` refuses the batch. A step with one frame shows `single_sample: true`.

| family | fields | self-test |
|---|---|---|
| template | `region` (crop), `search?` (must contain it and lie in the frame; Workflow #390 LAB-2: by default the crop grown by 48 px on each side and clamped to the frame, never the crop alone where the frame leaves room, so a control that moved a little still matches; `--template <id>=x,y,w,h@x,y,w,h` or the request's `search` replaces it), `threshold?`; Workflow #396 REC-4: `scales?` (`{"factors_milli"}`, REC-5; `--scales f,…` gives every `--template` of the command these factors), `mask?` (`{"type": "range", "lower", "upper"}`, REC-7), `unique?` (`{"margin_milli"}`, REC-2), as the task's `verify_templates[]` declares them, never added on their own | the crop from the primary frame is matched in `search` with the recording metric; every frame needs score ≥ threshold; `min_score`, `margin` = min score − threshold, `matched_rect`, `location_ambiguous` (a match elsewhere than the crop still passes). A mark with `scales`, `mask` or `unique` is evaluated on every frame as the Runtime evaluates the target the package declares for it (a recognition pack `0.7` template target; a declaration its rules refuse is `validation_failed`): with `scales`, `matched_scales_milli` lists the factors it passed at, and an own mark must pass at every factor on at least one frame of its step (put a sample of each zoom in the step); with `unique`, a second place within the margin fails the frame and the failure gives it as `uniqueness{score_milli, second_score_milli, margin_milli, second_rect}`, so the author can set the margin |
| color | `region`, `max_distance?` | `expected` is the mean color of `region` on the primary frame; every frame's mean color must be within the distance; `margin` = limit − largest distance |
| color_digest | `region`, `columns`, `rows`, `max_mean_milli`, `max_cell?`, `exclude_cells?` (no defaults) | `cells` from the primary frame (`color_digest.v1`); every frame must pass; `margin` = `{mean_milli, max_cell}` limits minus the worst values |
| ocr | `region`, `languages`, `timeout_ms`, `match_mode` (`exact`/`contains`), `expected`, `case_sensitive`, `minimum_confidence`, `model_ref`, `model_sha256`, all required; #463 L2: `locate?` (`normalize`, `blocks`, `line_merge`, `cells?`, as the task's `ocr_targets[].locate` declares them) and, with it, `unique?` (`{"margin_milli"}`), never added on their own; #482 R1: `reading?`, without `locate` ("Reading a number"); LINEAR-IDENTITY: `identity_of?`, a select step's serial number ("Reading the choice back on the next step") | the OCR target the package declares for the mark is evaluated on every frame with the Lab's OCR provider (see "OCR in the Lab"); every frame must pass; a provider or evaluation error is `failed` with `self_test_error`. Without an OCR model it is `not_evaluated` (`lab_ocr_unavailable`), and not evaluated is never reported as passed. #463 L2: a located-text mark passes a frame when one of its names is found there (in a cell when `cells` is declared, alone within the margin when `unique` is declared); a frame on which it does not is `self_test_failed` with the evaluation's typed reason as `failure` (`text_locate_not_found`, `text_locate_outside_cells`, `target_match_not_unique` with the second place as `uniqueness`), and an evaluation error (`text_read_blocks_truncated` among them) is `self_test_error` with its outcome as `failure`; a declaration the Runtime refuses is `validation_failed` (see "Following a located text") |
| check | `all_of` or `any_of`: 2..8 distinct marks of the step, no checks | derived: all_of fails on any failed member and passes when all pass; any_of passes on any passed member and fails when all fail; otherwise not evaluated |
| `value_test` | `left`, `op`, `right?` (each side an OCR read: `region`, `languages`, `timeout_ms`, `minimum_confidence`, `model_ref`, `model_sha256`, `trim`, `value`, `part?`; the right side may be `{const}` or a side with `mul` and `add`) | the value test the package declares for the mark is evaluated on every frame with the Lab's OCR provider; every frame must hold; `value_test_unresolved` / `value_test_not_met` are the failure's details; without an OCR model it is `not_evaluated` (`lab_ocr_unavailable`) |

Shape errors (missing or misplaced fields, an invalid grid) are `validation_failed` (exit
2); a region outside the frame (`region_outside_frame`), an invalid search area
(`search_invalid`), a check member that is not a mark of the step (`check_member_invalid`)
and failed self-tests are reasons inside `record_mark_rejected`.

### Value tests

#411 Lab B-9 (Alice 2026-10-19: 「Lab的资源制作应当包含所有可用后端的识别以及触控」). A
`value_test` mark (request form only, as the color digest, OCR and check families) is the
value test of task schema `0.9` ([resource-declarations.md](resource-declarations.md),
section Task schema `0.9` value tests) with its sides read inline: each side is an OCR read of
its own region. Its members follow the Runtime's rules: `op` is `eq`, `ne`, `lt`, `le`, `gt`,
`ge` or `parses`; `parses` has no `right` and every other `op` needs one; `right` is `{"const":
n}` with `0 <= n <= 2^53-1` or a side with `mul` (1 to 1,000,000) and `add` (`-(2^53-1)` to
`2^53-1`), both required there and refused on `left`; `trim` is `whitespace_v1` or
`whitespace_all_v1`; `value` is `{"type": "unsigned_integer", "min", "max", "format"?}` with
`min <= max` and the format `ascii_decimal` by default; `part` (`current` or `capacity`) is
given exactly when the format is `current_capacity`; each side has non-empty `languages`,
`timeout_ms > 0`, `minimum_confidence` in 0..=1, a `model_ref` and a lowercase 64-hex
`model_sha256`. The mark has no `region`, `search`, `threshold` or any other family's field.
Anything else is `validation_failed` (exit 2); a side region outside the frame is
`region_outside_frame` inside `record_mark_rejected`.

- **Self-test.** On every live frame of the step the Runtime's evaluator evaluates the mark
  over a one-test pack (its side OCR targets and the value test) with the Lab's OCR provider,
  as an OCR mark's self-test does. It is `passed` only when the test holds on every frame; a
  frame on which it does not hold refuses the batch with reason `self_test_failed` and the
  details `{frame_id, failure, value_test}`: `failure` is the evaluation's outcome,
  `value_test_unresolved` (with `value_side` and `value_problem`) or `value_test_not_met` (with
  `value_op`), and `value_test` its evidence. A provider failure is `self_test_error`. Without
  an OCR model it is `not_evaluated` (`lab_ocr_unavailable`), never passed. The read texts and
  values appear only in these details and are not stored.
- **Recording and use.** `recording.json` keeps the declaration as `value_test: {left, op,
  right?}`; the mark output and the steps of `record status` show it. A check may name it as a
  member, and `--click-guard` may name it.
- **Refusals.** Where the Runtime refuses a value test, the Lab refuses the mark: another page
  cannot forbid it, directly or through a check (`validation_failed`, details `{mark_id,
  family}`); it is never an anchor (`anchor_invalid`, `not_own_template`), never a click source
  (`record_click_source_invalid`: it has no region) and never a followed template
  (`record_click_follow_invalid`, `not_template`). Its side targets take the ids
  `<id>/left` and `<id>/right`; a mark whose id or side id another mark id (or side id) of the
  recording already takes is refused with `record_mark_id_conflict`.
- **Use.** To act only when a value holds, mark the value test on an optional step's page
  ("Optional steps").

### Reading a number

#482 R1 (since 0.12.111). An OCR mark (request form only) may declare `reading: {id, fact_key,
value, minimum_confidence_milli, valid_for_ms}`, the number its region shows as an instance fact.
`record stop` writes one entry of the entry task's `resource_readings` per such mark
([resource-readings.md](resource-readings.md)): its `id`, `fact_key`, `value`, floor and validity,
`page_id` the page the mark recognizes (its step's, a press step's being the page it presses on, or
its ending's), `target_id` the mark's OCR target, `trim` `whitespace_v1`. A recording without one
generates the bytes it generated before.

- **Rules.** `ResourceReadingDeclaration::validate` judges the reading as the declaration gate
  does (a key outside `resource.` and `inventory.`, an id or a mark id outside the identifier rule,
  a range, a floor or a validity out of bounds): `validation_failed` (2), `details{mark,
  reading_code}`. A located-text mark (`reason: target_locates_text`) and a mark of a page
  transition, which a run only passes through and reads no mark on (`reason: on_transition`),
  declare none, `validation_failed` (2) too; a step whose mark declares one is not converted into a
  transition (`record_to_transition_invalid`, `mark_declares_reading`). `validate_resource_readings`
  judges it beside the recording's other readings (at most 16, ids and fact keys unique):
  `record_mark_rejected` (3), reason `reading_invalid` with its `reading_code`.
- **Read at the mark.** On every live frame of its step the mark's target is read and judged by the
  kernel's `judge_resource_reading` (the parse with the declared value, then the floor); a frame
  that gives no reading refuses the batch, `record_mark_rejected`, reason `reading_unread` with
  `frame_id` and the kernel's `reading_problem`; no text or value is named, and nothing is written.
  Without an OCR model the reading is not evaluated, as its mark is not.
- **The mark stays a mark of its page** (fix round 1). Its page requires it, by its own
  `match_mode` and `expected`, whatever number the screen shows, so its `expected` must pass on any
  number: `contains` with the ten digits `"0"` to `"9"`, or `contains` with a fixed text the region
  always shows beside the number (the `/` of `17/20`, a word). An `expected` that is the number shown
  when recording passes every frame then and no other number after: where, on a live frame, the
  `expected` entry the mark's verdict took is (trimmed, lowercased unless `case_sensitive`) the whole
  text read there, the batch is refused, `record_mark_rejected`, reason
  `reading_expected_is_read_text` with `frame_id`; no text or value is named, and nothing is
  written. A one-digit number read whole by an `expected` that holds all ten digits under `contains`
  is no copy, and a fixed text beside the number is not the whole text.
- **Loops.** The step that takes a loop's page generates none of its own marks ("Declaring a loop
  after stop"): a reading declared there is `record_mark_rejected`, reason `reading_on_loop_page`,
  and a loop whose step after its last holds one is `record_mark_in_use`. A reading of the loop's
  first page is named in the loop's `reads` by its `id` (#482 R2, `--loop-reads`).
- A public recording's cases withhold the mark's region as every reading's ("Regression cases
  written with the package").

### Following a template

Workflow #396 REC-4 (REC-M v1.2.1 §6). A click may follow a template mark of its step (own or
reused) instead of clicking a fixed rectangle, for a button whose position moves:

- `--click-follow <id>` (`"click":{"follow":"<id>"}`): the package clicks the box the template
  matches on the frame it runs on, `{"kind": "target", "target_id": "<id>"}`. The step's
  `click.rect` is the crop and `click.source` is `followed_mark`.
- `--click x,y,w,h --click-follow <id>` (`"click":{"region":{…},"follow":"<id>"}`): the package
  clicks the matched box's top-left corner plus the offset, `{"kind": "offset", "target_id":
  "<id>", "offset": {x, y, width, height}}`, where the offset is the rectangle minus the crop's
  top-left corner (width and height kept). For a template with `scales` the kernel scales the
  offset by the factor it matched at. `click.rect` is the declared rectangle, `click.source`
  `declared`.
- `recording.json` records `click.follow{mark_id, form: "target" | "offset", offset?,
  names_changed_after_press?}` (the last only on a located-text follow, #463 L2 fix 1). The
  recorded rectangle is what `do --capture --record` executes and `record status` shows.
- The click's guard is the followed template: `target_id` the template, `verify_template` its
  asset, `expected_rect` its search area. A step without `follow` generates the same bytes as
  before, and no generated click is ever `target_center`.
- A template is not made `unique` for being followed; declare `unique` with a margin when a
  second copy could appear, using the second place its self-test reports.

`record_click_follow_invalid` (exit 3; `details.outcome` names `mark_id` and `follow_problem`)
refuses the command, and nothing is written, when the declaration cannot hold; the rules are
checked again on every `record mark` of the step:

| `follow_problem` | when |
|---|---|
| `not_template` | the followed mark is neither a template mark nor (#463 L2) a located-text mark of the step |
| `not_required` | the template is a member of an `any_of` check of the step, so it is not a required mark of the page (the guard comes from the required marks); #463 L2: so is a followed located-text mark that an `any_of` check of the step names |
| `guard_conflict` | `--click-guard` (or the step's guard) names another mark |
| `page_needs_followed_text` | #463 L2 fix 1, a click that follows a located-text mark: the step's page would need the located text to be recognized, because no other mark of the step recognizes the page or a check of the step names the located text ("Following a located text") |

The followed template cannot be removed while the click follows it (`record_mark_in_use`). On
every live frame of the step (the primary frame and the samples) the click must hold too;
otherwise the batch is refused under `record_mark_rejected` with one `{id: <the template>,
reason: "record_click_follow_invalid", frame_id, outcome, …}` for the first frame that does
not hold:

| `follow_problem` | when |
|---|---|
| `primary_mismatch` | on the primary frame the template's best match is not the crop itself (an earlier equal match elsewhere wins), or a template with `scales` matches there at another factor than 1000 |
| `template_unmatched` | on a frame the template does not pass in its search area |
| `click_outside_frame` | on a frame the followed box (with the scaled offset) does not lie inside the frame |
| `press_outside_found_box` | #463 L2, a click that follows a located-text mark: on the primary frame the press of the step's executed click lies outside the box the names are found in there ("Following a located text") |

The search area should cover every position the template moves to; with a search area equal
to the crop the generated box is the recorded rectangle. Whether the whole box is harmless to
click on every frame is for the author to check on the frames.

### Following a located text

#463 L2 (the owner's rule: an item is chosen by its name read on the screen, never by its
position; it is confirmed on a fresh frame before it is pressed; a name that is not found ends
with a named result, never with a guess). A click may follow a located-text mark instead of a
template: one screen, the name found on it, no scrolling.

- **The mark.** An OCR mark of the request form that declares `locate` is a located-text mark:
  the task's locate target ([ocr-fields.md](ocr-fields.md), "Located text") member for member.
  `locate` has `normalize` (`identity_v1`), `blocks` (`detect` or `region`), `line_merge`
  (`"none"` or `{"gap_factor": n}`, exactly with `detect`) and the optional `cells`
  (`x`, `y`, `width`, `height`, `pitch_x`, `pitch_y`, `columns`, `rows`, the grid relative to the
  region's corner); the mark may add `unique` (`{"margin_milli"}`, 1 to 1000). Its `expected`
  names, `match_mode`, `minimum_confidence`, `case_sensitive` (false, as normalized names are
  compared) and model are the OCR mark's own. Every member is the author's; the Lab adds no
  default the task format does not give. The Runtime's declaration rules are applied when the
  mark is recorded, with or without an OCR model: a declaration they refuse (a `line_merge`
  with `region`, a grid that leaves the region, `case_sensitive: true`, a name that normalizes
  to nothing) is `validation_failed` (exit 2). `locate` or `unique` on another family, and
  `unique` on an OCR mark without `locate`, are `validation_failed` too. There is no shortcut
  flag: the request form (`record mark --request` or `--request-json`, MCP `ac_record_mark`)
  declares the mark, and `--click-follow` may then follow it.
- **The click.** `"click": {"follow": "<id>"}` clicks the box the names are found in on the
  frame the package runs on: the found block, or the declared cell holding the block's center
  when `cells` is declared (`{"kind": "target", "target_id": "<id>"}`). The step's `click.rect`
  is that box on the primary frame, `click.source` `followed_mark`. `"click": {"region": {…},
  "follow": "<id>"}` clicks that box's top-left corner plus the offset (`{"kind": "offset",
  "target_id", "offset"}`), the offset being the rectangle minus the box's corner on the primary
  frame, width and height kept, never scaled; `click.rect` is the declared rectangle,
  `click.source` `declared`. The offset is fixed when the click is declared; on every later
  `record mark` of the step `click.rect` is the box the primary frame gives (the found box, or
  its corner plus the offset), which `do --capture --record` presses.
- **The guard, not the page** (fix 1, the coordinator's ruling; "the wanted thing is not on the
  screen today" must not look like "the package does not know this screen"). The followed
  located-text mark is the click's target and its guard's target and no mark of the step's page:
  the page rule does not list it, and the step's page is recognized by its other marks. So the
  step needs at least one other mark that recognizes its page (a template, a color, a color
  digest, a check or an OCR mark that is not the followed one); a step without one, and a step
  with a check that names the located-text mark (the page would need the name through it), are
  refused `record_click_follow_invalid` with `follow_problem` `page_needs_followed_text`, checked
  on every `record mark` of the step as the other follow rules are (removing the step's only
  other mark is refused the same way), and nothing is written; `record stop` refuses a recording
  in that state the same way when it generates the package. The Lab cannot judge how well a mark
  recognizes the page; the refusal says what the mark is for (fix 2): it tells this screen from
  the other screens of the task, for example a template of the screen's title or of a fixed
  element, and a mark that also holds on the next screen does not help. The rule of "Following a template"
  that the followed mark is a required mark of the page does not apply; the others hold with the
  followed mark in the template's place: `not_template` names a followed mark that is neither a
  template nor a located-text mark (an OCR mark without `locate` among them), `not_required` one
  that an `any_of` check of the step names, `guard_conflict` a click guard that names another
  mark. `--click-guard` may name the followed located-text mark, the guard the package has
  anyway; another OCR mark is refused `record_guard_family_invalid`, the message naming the mark
  the click follows. The followed mark cannot be removed while the click follows it, except by a
  request that removes it and adds a located-text mark of the same id again, which the click then
  follows (see "The names" below).
- **The self-test**, on every live frame of the step with the Lab's OCR provider, as the Runtime's
  guard evaluates the target: the mark's own self-test (one of its names found, in a cell, unique
  within the margin, with the kernel's typed reason otherwise, see the table above), and the
  step's page recognized on every live frame without it (each of the step's other marks passes on
  every live frame, as every mark's self-test requires); then `record_click_follow_invalid` under
  `record_mark_rejected`, naming the frame, when the click box on a frame does not lie inside it
  (`click_outside_frame`) or, once the step's click was executed, when its press lies outside the
  box the primary frame gives (`press_outside_found_box`: the recording would say one thing and
  the package do another). The press check holds whenever the follow is declared or the mark is
  changed in any way other than its names; a request that changes only the names is not held to
  it (below). Without an OCR model the mark is `not_evaluated` (`lab_ocr_unavailable`) as any OCR
  mark, and a click that follows it cannot be declared or checked: `record mark` on its step is
  refused `lab_ocr_unavailable` (exit 3, `blocked_by: ["ocr_model"]`, the mark as `target_id`) and
  nothing is written.
- **The names are the first form of a variable** (the owner: the variable can also be changed
  after the recording by an agent through the Lab or in the package). An agent changes them, also
  after `record stop` ("Marking after stop"), with one `record mark` on the existing step that
  removes the followed mark and adds it again with the same id and every other member equal and
  only its new `expected`. "Every other member" is every member the recording holds but the
  mark's `self_test`, `created_at_unix_ms` and `initiator`: for a located-text mark its `family`,
  `region` and `unique` and its OCR members `languages`, `timeout_ms`, `match_mode`,
  `case_sensitive`, `minimum_confidence`, `model_ref`, `model_sha256` and `locate`, which the
  request gives at its top level. The agent reads them in `record status`, which shows a
  located-text mark as the recording holds it in `steps[].marks[].located_text` (fix 2; the OCR
  members there are under `ocr`); elsewhere only `recording.json` and the `marks` of the
  `record mark` answer that added the mark hold them:

  ```json
  {"schema_version":"actingcommand.lab-record-mark.v1","step":1,"remove":["text/card"],
   "add":[{"id":"text/card","family":"ocr","region":{"x":100,"y":200,"width":600,"height":240},
           "languages":["en"],"timeout_ms":1000,"match_mode":"exact","expected":["GAMMA"],
           "case_sensitive":false,"minimum_confidence":0.8,"model_ref":"model","model_sha256":"<64 hex>",
           "locate":{"normalize":"identity_v1","blocks":"detect","line_merge":{"gap_factor":0},
                     "cells":{"x":0,"y":0,"width":140,"height":240,"pitch_x":150,"pitch_y":240,
                              "columns":4,"rows":1}},
           "unique":{"margin_milli":50}}]}
  ```

  Such a request is the change of the wanted value, not of the demonstration: the press check is
  not applied to it, nor to a later `record mark` that leaves the mark as it is. The self-test
  still needs one of the new names on every live frame of the step, by the same rules, and the
  step's `click.rect` becomes the box the new names give on the primary frame. When the step's
  click was executed, the click's `follow` records `names_changed_after_press: true`, which
  `record mark`'s `click` and `record status` show (the recorded press is then not what the
  package presses), and `record stop`'s cross-check lists the step in
  `names_changed_after_press` (see "Package generation"). A request that changes any other member
  of the mark (its region, its cells, its `locate`, its `minimum_confidence`, any member listed
  above) is held to the press again, and a passing one clears the record; when its press lies
  outside the box, the `press_outside_found_box` rejection lists the members besides the names in
  which the request differs from the recorded mark, by name, as `differing_members` (fix 2).
  `record mark --reopen-step` clears the record too, the press becoming an attempt. A
  name that is on no recorded frame cannot be declared yet (`text_locate_not_found`): record a
  sample that shows it; a later slice, the variable's, lifts this limit.
- **The package** (see "Package generation"): the mark is an `ocr_targets[]` entry with its
  `locate` and `unique`, named by no page rule; the click step's guard is `{"page_id",
  "target_id": "<id>", "expected_rect": <the region>, "verify_text": "<id>"}`, and the step
  declares `"input_recheck": {"kind": "fresh_frame"}` ([linear-steps.md](linear-steps.md),
  Workflow #411 B12; [resource-declarations.md](resource-declarations.md), "Task schema `0.9`
  observation windows and input rechecks"): after the guard passed on the step's frame, one fresh
  frame is captured, only the step's page is recognized on it, the guard (the locate target) is
  evaluated on it again, and the input is drawn from that frame's found box. A name that is not on
  the screen at run time leaves the step's page recognized by its other marks, and the guard
  refuses: the run fails with `contained_task_guard_refused` and the typed cause
  (`cause=text_locate_not_found` or the other typed reason), with no input, as a hand-written
  package does; the same on the fresh frame of the recheck. A located-text click has no normal end
  for "not found"; a select has one (#463 R1, "Selecting in a list").

A screen with a row of four cards, the wanted card found by its name: the request above
("record mark") declares the title template `ui/title`, which recognizes the screen, and
`text/card` over the row, the four cards as cells, the name `BETA` and a margin of 50, and the
click on the found cell. On the primary frame `BETA` stands in cell 1, so
the step's click is cell 1 (`{"x": 250, "y": 200, "width": 140, "height": 240}`); on the sample,
where the cards were shuffled, it stands in cell 3 and the self-test passes there too, its cell
inside the frame. The package declares:

```json
"ocr_targets": [{"id": "text/card", "region": {"mode": "rect", "rect": {"x": 100, "y": 200, "width": 600, "height": 240}},
  "languages": ["en"], "timeout_ms": 1000, "match_mode": "exact", "expected": ["BETA"],
  "case_sensitive": false, "minimum_confidence": 0.8, "model_ref": "model", "model_sha256": "<64 hex>",
  "locate": {"normalize": "identity_v1", "blocks": "detect", "line_merge": {"gap_factor": 0},
             "cells": {"x": 0, "y": 0, "width": 140, "height": 240, "pitch_x": 150, "pitch_y": 240, "columns": 4, "rows": 1}},
  "unique": {"margin_milli": 50}}],
"operations": [{"id": "step_01_click", "from": "step_01", "to": "step_02",
  "click": {"kind": "target", "target_id": "text/card"},
  "guard": {"page_id": "step_01", "target_id": "text/card",
            "expected_rect": {"x": 100, "y": 200, "width": 600, "height": 240}, "verify_text": "text/card"},
  "input_recheck": {"kind": "fresh_frame"}, "…": "…"}],
"page_rules": {"step_01": {"required": ["ui/title"]}, "…": "…"}
```

and its run presses the cell that holds `BETA` on the fresh frame, wherever the card stands; on a
day without `BETA` on the row the screen is still `step_01` and the guard refuses with
`cause=text_locate_not_found`, no input.

### Selecting in a list

#463 R1 (since 0.12.61, [v012-register.md](v012-register.md) §1.381; the owner's rule on board
#463: what stands in a list is chosen by what is read, never by its position; it is confirmed on a
fresh frame before the press; when the wanted item is not there the run ends normally with a
result that has a name, and never guesses; the rules here are the coordinator's). A step may
choose in a list of fixed slots on one screen by the name read in each slot: the request's
`select` (request form only, `record mark --request` or `--request-json`, MCP `ac_record_mark`, and
the mark request of "One call per step"; no shortcut flag). `record stop` generates it as the
select step of a `linear_steps` task ([linear-steps.md](linear-steps.md), "Select steps"). A list
that scrolls is #463 S2-9a's ("A scrolling choice: reading the list to its end"); an ending added
after the stop is #463 R2's ("Endings"). #463 S2-6
(since 0.12.68, [v012-register.md](v012-register.md) §1.442): a step may be marked first as holding
a choice and refined later by its select ("Marking a choice first"); fix round 1 (the coordinator's
ruling R1): the wanted value of every select, marked first or given whole, is a variable of the
package of kind `ordered` whose default is the recorded `wanted.default` ("The wanted value is a
variable of the package" below), so the mark decides nothing in the package. #463 SEL-F (since
0.12.83): but for a select that gives `wanted.fixed` in place of `wanted.default`, the item the
package itself looks for, which is no variable ("A select the package fixes" below).

```json
{"schema_version":"actingcommand.lab-record-mark.v1","step":3,
 "add":[{"id":"ui/list_title","family":"template","region":{"x":40,"y":20,"width":160,"height":32}}],
 "select":{
   "slots":[{"rect":{"x":100,"y":200,"width":180,"height":240},"name":{"x":110,"y":400,"width":160,"height":30}},
            {"rect":{"x":300,"y":200,"width":180,"height":240},"name":{"x":310,"y":400,"width":160,"height":30}}],
   "read":{"languages":["en"],"timeout_ms":1000,"minimum_confidence_milli":850,
           "model_ref":"model","model_sha256":"<64 hex>"},
   "names":[{"id":"item_a","aliases":["Item A"]},{"id":"item_b","aliases":["Item B"]}],
   "match":{"max_distance":1,"minimum_margin":1},
   "wanted":{"name":"list_item","default":"item_b"},
   "pressed":"item_a"}}
```

- **The members.** `slots`, 1 to 16 (the projection's OCR budget of one frame), each its `rect`,
  an optional `click` (the box a tap is drawn in, default `rect`) and `name`, the region its name is
  read in; `read`, the OCR members of every name read (`languages`, `timeout_ms`,
  `minimum_confidence_milli` 1 to 1000, `model_ref`, `model_sha256`); `names`, the identity domain:
  every name the list may show, each an `id` of the grammar `^[a-z][a-z0-9_]{0,63}$` (the parameter
  grammar, so a later slice needs no rename) and 1 to 8 `aliases`, the texts it is read as, up to
  1024 names; `match`, the `ocr_aliases` mapping's `max_distance` (0 to 8) and `minimum_margin` (1
  to 9); `wanted`, the wanted value: its `name` (the same grammar, its own in the recording) and its
  `default` (one of the names), or (#463 SEL-F) in place of `default` its `fixed`, the names the
  package itself looks for ("A select the package fixes" below), or (LAB-SELECT-B) in place of both
  `given_by: "rule"` ("A variable a rule gives" below); `pressed`, the name the agent
  presses now as a demonstration (absent: the default, or the first of `fixed`; given with
  `given_by`); `on_empty_key`,
  the key of the run's normal end when the wanted name is on no slot
  (`^[a-z0-9][a-z0-9_]{0,127}$`, default `<task_id>_not_found`, so a second select of the recording
  gives its own: the default would be the first one's, `on_empty_key_taken`); `confirm`,
  `candidate_set` (the kernel's default) or `decision`. #463 SEL-2L-a (since 0.12.74): `read` may
  also carry `blocks` and `line_merge`, together, so that the names are read by detecting their
  blocks ("Reading names by detecting blocks" below); #463 SEL-2L-rows (since 0.12.74): so may a
  scrolling select's.
- **What the Lab reads, and what only the kernel admits** (fix 1). The Lab's own reading of the
  request refuses `validation_failed` (exit 2): an unknown member or a wrong type; a slot count
  outside 1 to 16; a rectangle without width or height; an empty `languages` or a blank language, a
  `timeout_ms` of 0, a `minimum_confidence_milli` outside 1 to 1000, a blank `model_ref` or a
  `model_sha256` that is not 64 lowercase hex digits; and the identity domain and `match` as the
  identity declaration validates them (1 to 1024 names, 1 to 8 aliases each that normalize to a
  text, the match's distance and margin). Every other bound of the read is the kernel's alone, and
  the Lab does not copy it: a `timeout_ms` above what an OCR target admits, more languages than it
  takes or a `model_ref` it does not admit passes the Lab's reading and is refused by the kernel's
  admission of the probe package at the self-test, `record_select_invalid` with `kernel_refused`
  (exit 3), the kernel's code in `details.loader_code` and its text in `details.detail`.
- **`clear_select`** (fix 1; request form only, `true` or absent, not with `select`:
  `validation_failed`) takes the step's select off, also after `record stop`: see "The click"
  below. #463 R2: a step without a select has nothing to take off: `record_select_invalid`,
  `no_select`, and nothing is written.
- **The click.** The select is the step's effect: its click (`click.source: "select"`) is the
  click box of the slot the decision selects for `pressed` on the primary frame, which `do
  --capture --record` and the one call press as any recorded click ("One call per step": nothing
  there changed). A click with an outcome on record stays, the demonstration the self-test checks:
  a select declared on a step whose tap was recorded, or declared again after its press (to change
  its default, also after `record stop`). A click without an outcome, the select's own among them,
  is replaced only with `replace_click` (`record_click_exists`, so that a one-call step sent again
  presses nothing twice); a click declared in its place with `replace_click`, and an application
  operation, end the select. `--click-guard` names the select step's guard as a click's.
- **A recorded tap turned into a select** (fix 1), on an active recording or after `record stop`
  ("Marking after stop"): a select declared on a step whose tap has an outcome on record makes that
  tap the select's click (`source: "select"`, its rectangle the click box of the slot the pressed
  name selects on the primary frame) without recording again, when the tap lies in that slot; the
  whole select is self-tested again on the step's kept frames. It is refused when the tap does not
  lie there (`select_press_mismatch`), when the recorded click was a drag or a long press
  (`with_gesture`), followed a mark (`with_follow`) or declares a retry (`with_retry`), and on the
  last step of a stopped recording (`on_final_step`). The tap's own rectangle, source and mark are
  kept beside the select in `recording.json` (`select.click_before`) and carried over when the
  select is declared again.
- **Taking a select off** (fix 1): `clear_select` gives a tap the select took over its own
  rectangle, source and mark back (`click_before`), so the step is the one recorded before the
  select and the next `record stop` generates the package it generated before; the select's own
  click without an outcome goes with the select, with its click guard (the step has no effect
  again). The select's own press, once executed, has no click of its own to give back:
  `record_click_executed` (exit 3; `--reopen-step` first, which a stopped recording does not take).
- **The guard.** A select step needs a guard (its confirmation evaluates it on the fresh frame): the
  guard comes from the page's required marks as a click's does ("Pages and documents"). A page with
  only OCR marks gives none: `record_select_invalid`, `guard_missing`.

`record_select_invalid` (exit 3, `details{step, select_problem, outcome}`) refuses the command and
nothing is written; every rule is checked again on every `record mark` of the step and when `record
stop` generates the package:

| `select_problem` | when |
|---|---|
| `with_follow` | the request's click follows a mark, or the step's recorded click does |
| `with_gesture` | the request declares a drag, a long press, a brake drag or a path drag, or the step's recorded click is one |
| `with_click` | the request declares a click rectangle or a click source beside the select |
| `with_retry` | the request declares a click retry, or the step's click has one |
| `on_optional_step` | the request makes the step optional, or the step is |
| `with_application` | the request or the step declares an application operation (fix 1: also on the application entry step, which has no frame; a select on any other step without a frame is `record_step_frame_missing`, as a mark is) |
| `on_final_step` | the select is marked on the last step of a stopped recording: the package ends on its page, which would then be the select's empty end too (the kernel refuses that, `select_on_empty_target`); on an active recording the last step is the open step and gets its next screen |
| `slot_outside_frame` | a slot's rectangle, click box or name region does not lie inside the frame |
| `name_id_invalid` | a name's `id` breaks its grammar |
| `wanted_name_invalid` | `wanted.name` breaks its grammar (fix 1) |
| `name_duplicate` | two names have one `id` |
| `default_not_in_names` | `wanted.default` is no name's `id`; #463 SEL-F: or a name of `wanted.fixed` is none |
| `pressed_not_in_names` | `pressed` is no name's `id` |
| `wanted_name_taken` | another select step of the recording has the same `wanted.name` |
| `on_empty_key_invalid` | `on_empty_key` breaks its grammar |
| `on_empty_key_reserved` | the `on_empty` key is `<task_id>_done`, the key of the run's usual end (fix 1) |
| `on_empty_key_taken` | the `on_empty` key is another select step's of the recording (a second select that leaves `on_empty_key` out takes the first one's default) |
| `guard_missing` | the step's page gives no guard |
| `kernel_refused` | the kernel's admission refuses the select step as `record stop` generates it (`details.loader_code`, the kernel's code, and `details.detail`): a bound of the read only the kernel checks ("What the Lab reads, and what only the kernel admits") |
| `no_select` | #463 R2: `clear_select` names a step that has no select |
| `on_empty_key_of_ending` | #463 R2 fix 1: the `on_empty` key is the outcome key of an ending of the recording, a select declared after the ending ("Endings"); at `record stop` the ending's own check refuses the pair (`record_ending_invalid`, `key_of_select`) |
| `choice_not_refined` | #463 S2-6, `record stop` and its dry run only (the code of `record ready`'s item `select_unrefined`): a step marked as holding a choice has no select yet ("Marking a choice first") |
| `no_choice` | #463 S2-6 fix round 1: the request's `choice: false` names a step that is not marked as holding a choice, so there is nothing to take off ("Marking a choice first") |
| `drop_of_choice` | #463 stage two, train, fix round: `drop_step` names a step that holds a choice, marked as holding one or refined by a select, the last step too; withdraw the choice first ("Steps, frames and remediation") |
| `transition_of_choice` | #463 stage two, train, fix round: `to_transition` names a step that holds a choice; a page transition holds none, so the conversion would lose it; withdraw the choice first ("Steps, frames and remediation") |
| `check_region_outside` | #482 S1: a check's region, relative to the card's top-left corner, does not lie inside every slot, or inside the row ("Checks on a card") |
| `check_from_outside_frame` | #482 S1: a template, colour or digest check's `from` does not lie inside the frame ("Checks on a card") |

**The mark-time self-test**, on every live frame of the step, is the kernel's own dry run of the
select step (`dry_run_select`, called, never copied) on a probe package: the step alone as `record
stop` generates it (its page with every mark it names, its layout, slot targets, policy document and
`on_empty` end), followed by a page that never passes, so that the step's page is the one page of
the probe on its frames; its budgets are the largest a package declares, since a budget is checked
by `record stop` only. Its refusals are reasons of `record_mark_rejected`, `{id: "select", reason,
frame_id, …}`, checked once every mark of the step holds:

| reason | when |
|---|---|
| `select_name_unread` | a slot's name reads no known name (nothing read, too low a confidence, a text out of the domain, two names within the margin): `slot` and the typed `cause` of the first, `unread` all of them, and `default`, the default's decision there (fix 1: `blocked` when it selects nothing). Workflow #463 SEL-GRID G2 (since 0.12.76): the causes are the identity feature's reasons, `missing`, `out_of_domain`, `low_confidence` (no confidence, or one under `minimum_confidence_milli`), `ambiguous` and `no_consensus`, and `beyond_distance`, a reading that passed the confidence and that no alias matches within `max_distance`, which the feature, its records and its decisions keep as `low_confidence` (the kernel's mapping gives the word, `CandidateIdentityDeclaration::map_ocr_with_cause`, on the read the dry run made); and the refusal lists what the first slot's read saw ("Reading names by detecting blocks", "The refusal lists the blocks") |
| `select_pressed_absent` | on the primary frame the pressed name selects no slot (`pressed`; `decision`, its kind) |
| `select_press_mismatch` | the step's press was executed and lies outside the slot the pressed name selects on the primary frame (`slot`, `click_rect`, `point`) |
| `select_other_page_passes` | fix 1: the page of another effective step the mark knows (every step before it; on a stopped recording every other step), or its page transition's page, passes on a live frame of the select step too, each of its marks evaluated as its self-test evaluates it (`step`, the other step's index; `transition`, whether it is the transition's page); the run's select would not know its page there. Pages of steps recorded later are checked by `record stop` (self-check item 8) |
| `select_page_passes_on_other_frame` | #463 SC-1, the other way round, a cause of its own: the select step's page, as this mark leaves it, passes on a live frame its confirmation can meet that is not its own, and on that frame another page the mark knows (another step's, a page transition's, the select step's own transition's too) passes as well (`select_step`, the select step's index; `step` and `transition`, the other page's step and whether it is its page transition's; `frame_step` and `frame_transition`, whose frame it is). The run's select confirms, before its press, on a fresh frame that exactly one page of the whole package is recognised there (`contained_task_recognition_conflict` otherwise); that frame shows the select step's own screen or, taken on arrival, the screen left after the press of the step before it. Fix round 1 (the coordinator's ruling after the review): the frames judged are those of the step before the select step, the nearest effective step before it in the path that is not optional (the optional steps between are self-check item 7b's), its page transition's frames when it has one, else its own (the group item 7a calls `previous`). A frame after the select step's press, its own page transition's among them, is no such frame and is not judged at the mark; `record stop` and `record ready` warn of a later one (`record_select_page_passes_after_press`, "Self-checks", item 8) |
| `self_test_error` | the dry run fails on a frame (`failure`: the kernel's `code` and `detail`), or (fix 1) a mark of another step's page cannot be evaluated on it (`step`, `mark_id`, `error`); #463 SC-1: or a mark of the select step's page or of another page cannot be evaluated on a frame of the step before it (`step` the step whose frame it is, `mark_id`, `error`) |
| `select_check_failed` | #482 S1: on the primary frame the card the demonstration pressed (the one whose click box holds the executed press; before a press, the one the pressed name selects without the checks) fails a check of the select (`slot`, `pressed`, `checks`: each check's verdict there) ("Checks on a card"); `record stop`'s item 8 answers it as `record_step_self_mismatch` with this `reason` |

A sample frame on which the pressed name stands in another slot is accepted: that is the point of
the select. The decision with the wanted value's default is reported on every frame, never a
refusal. Fix 1: each decision is reported by its kind, so that a frame on which the run would fail
shows: `{"result": "selected", "slot"}`, `{"result": "empty"}` (the run's normal end with the
`on_empty` key), `ambiguous`, `insufficient` and `unknown` (the evaluator's kinds of a decision the
run fails on) and `blocked` (an empty or insufficient decision while a slot reads no known name,
which the run refuses, since that slot may hold the wanted name). Without an OCR model the select
is `not_evaluated` (`lab_ocr_unavailable`), never passed, and `record stop` lists it in
`marks_not_evaluated` as `select/<page>`; a select whose step has no recorded press to keep a click
from is then refused `lab_ocr_unavailable` (exit 3), since its click comes from the read names.

**`recording.json`** keeps the step's `select`: `{declaration, marked_at_unix_ms, self_test{status,
reason?, frames[{frame_id, pressed, default}]}, click_before?}`, `pressed` the decision for the
pressed name and `default` the default's, each by its kind as above (on a sample frame without the
pressed name, `pressed` is `empty`); `click_before{rect, source, from}` (fix 1) the tap the select
took over, present only then. A step without a select has no key.

**What `record stop` generates** for a select on step i (page `step_ii`, [linear-steps.md](linear-steps.md)
"Select steps"):

- `task.json` `candidate_layouts[]`: `{"id": "layout/step_ii", "page_id": "step_ii", "kind":
  "fixed_slots", "features": [{"name": "name", "value": "identity", "identity": {"entries":
  [{"id", "aliases"}…], "recognition": {"kind": "ocr_aliases", "max_distance", "minimum_margin",
  "minimum_confidence_milli"}}}], "slots": [{"rect", "click", "targets": {"name":
  "select/step_ii/slot_kk"}}]}`;
- `ocr_targets[]`: `select/step_ii/slot_kk` per slot, its `name` region and the `read` members,
  `match_mode: "contains"`, `case_sensitive: false`, `minimum_confidence` the read's in milli / 1000,
  and `expected` the names' distinct aliases in declaration order, at most 64 (an OCR target lists
  at most 64 values; nothing reads the target's own verdict: the layout's identity feature maps the
  read text over the whole domain, so a domain with more aliases lists its first 64);
- the operation `step_ii_select`: `from`, `to`, `expect_after` and `post_delay_ms` as a click step,
  `select: {"layout_id": "layout/step_ii", "policy": {"path": "policies/step_ii_select.json"},
  "on_empty": {"outcome_key": K}}` (with `confirm` when declared), the guard, no click and no retry;
- `policies/step_ii_select.json`, the selection-policy document (#463 S2-6 fix round 1: its gate
  and its term read the package's variable of the wanted value, "The wanted value is a variable of
  the package" below; `R` stands for `{"source": "keyed_fact", "fact_key":
  "session.dispatch.parameter.list_item", "key_field": "name", "value_column": "rank", "absent":
  {"type": "integer", "value": 0}}`):

  ```json
  {"schema_version": "actingcommand.selection-policy.v1", "policy_id": "step_ii_select",
   "applies_to": {"candidate_layout_id": "layout/step_ii",
     "outcome_keys": {"selected": "<task_id>_step_ii_selected", "empty": "K",
                      "insufficient": "<task_id>_step_ii_insufficient",
                      "ambiguous": "<task_id>_step_ii_ambiguous", "unknown": "<task_id>_step_ii_unknown"}},
   "fields": [{"name": "name", "value_type": {"type": "enum_string", "allowed": ["item_a", "item_b"]}}],
   "facts": [{"fact_key": "session.dispatch.parameter.list_item", "max_age_ms": 31536000000,
              "minimum_confidence_milli": 1000,
              "value_type": {"type": "record_list", "key_column": "key",
                             "columns": {"rank": {"type": "integer"}}}}],
   "gates": [{"gate_id": "wanted.list_item",
              "predicate": {"kind": "integer_at_least", "value": R, "threshold": 1},
              "on_unknown": {"kind": "abort_evaluation"}}],
   "scoring": [{"term_id": "rank.list_item", "value": R, "transform": {"kind": "identity"},
                "weight_milli": -1000, "on_unknown": {"kind": "abort_evaluation"}}],
   "selection": {"mode": "none_allowed", "required_count": 1},
   "tie_break": [{"kind": "candidate_id", "direction": "lowest_first"}]}
  ```

- `control.json` `variables`, one entry per select step in path order (#463 S2-6 fix round 1;
  "The wanted value is a variable of the package" below); #463 SEL-F: none for a select that fixes
  its item, whose policy document compares the name with the fixed names instead ("A select the
  package fixes" below), so a package whose every select fixes its item declares no `variables`;

- `scheduling_outcome`: after `<task_id>_done`, the mapping `{K, no_designated_effect, [step_ii]}`;
- the step's provenance: the declaration, the pressed name, K, `marked_at_unix_ms` and the
  self-test's decisions; the output `lab.selects[{step, record_index, op, layout, wanted, pressed,
  on_empty_key, frames[{frame_id, pressed, default}]}]`, each decision by its kind as at mark time
  (`frames[{frame_id, result: "undetermined"}]` without an OCR model);
- the default task timeout adds `S` (one confirmation capture) per select step.

**The wanted value is a variable of the package** (#463 S2-6, since 0.12.68, register §1.442; fix
round 1, the coordinator's ruling R1: of every select step, marked as a choice first or given whole;
from R1 until then it was a constant of the package, the gate keeping `allowed: [<default>]`; #463
SEL-F: of every select that gives `wanted.default`, not of one that gives `wanted.fixed`, "A select
the package fixes" below). The recording keeps the wanted value's name in `select.wanted.name`; the
package's gate is `wanted.<name>` and its field is `name`, the layout's identity feature.

- `control.json` `variables` holds one entry per select step, in path order
  ([package-variables.md](package-variables.md), "The declaration"):

  ```json
  {"name": "list_item", "type": "ordered", "title": {"<locale>": "list_item"},
   "options": [{"value": "item_a", "title": {"<locale>": "Item A"}},
               {"value": "item_b", "title": {"<locale>": "Item B"}}],
   "min_count": 1, "max_count": 2, "default": ["item_b"]}
  ```

  `name` is `wanted.name`; the options are the names in their order, each `value` its `id` and its
  `title` its first alias of 1 to 128 bytes, else its `id`; the variable's own `title` is
  `wanted.name`; every text is under the package's locale; nothing else is invented. A value is a
  list of the names in an order of preference, 1 to `min(32, names)` of them, of which the run takes
  the first the screen shows; the default is `[wanted.default]` alone, the order the recording holds.
- The policy document reads it as a run is handed it ([package-variables.md](package-variables.md),
  "The run" and "The overlay"): the value set on the application, else the default, overlaid as the
  record list `session.dispatch.parameter.<name>` of rows `{key, rank}`, rank from 1; a run without
  a dispatch (a direct run, a Lab run, the offline simulation and replay) reads the default. Its
  `facts` declare that list (`max_age_ms` the fact bound, 31536000000; confidence 1000); its one gate
  `wanted.<name>` keeps a name the list holds (`keyed_fact` rank at least 1, absent 0;
  `abort_evaluation`, as a gate that reads a record list declares) and the term `rank.<name>`
  (weight −1000) puts the first of the order first. None of the listed names on any slot is the
  decision `empty`, the run's normal end with the `on_empty` key. **A run handed no value chooses
  what the constant chose:** its gate keeps the default alone, as the constant's `allowed: [<default>]`
  did, and the term gives every slot it keeps the same score, so the tie-break decides among them as
  before.
- The gate's `on_unknown` is `abort_evaluation` where the constant's was `drop_candidate`, with no
  effect a run can meet: the field `name` is unknown only on a slot whose name reads no known name,
  and the kernel leaves such a slot out before the policy (an empty decision beside it is `blocked`,
  as before); the rank is never unknown, a name the list does not hold reading 0.
- The value is set by name on an application (`goals set <inst> list_item '["item_b","item_a"]'`,
  MCP `ac_goals_set`; [package-variables.md](package-variables.md), "Reading and setting a value by
  name"). The default is changed by `record mark` on the step with the select declared again with
  another `wanted.default` (on a stopped recording too, "Marking after stop"), then `record stop`
  (`regenerated`); or, in the package, by the variable's `default` in `control.json`. A variable's
  name is a name of the game root: two packages of one root that declare it differently are
  `variable_conflict` there and neither applies.
- The mark-time self-test, the first decision (self-check item 3) and item 8 decide the default's
  choice with every variable of the package at its default, as a run without a dispatch reads it;
  the pressed name is decided with R1's constant document holding the pressed name alone.
- **What fix round 1 changes for a recording that exists** (accepted by the coordinator's ruling
  R1): a package generated again from a recording made before it, with a select step, gains
  `variables` in `control.json` and its policy document in the variable form, so its content hash
  changes, and it needs the `package` revision variables need (14, "`package` revision" below). A
  package declares at most 16 variables ([package-variables.md](package-variables.md), "The
  declaration"), so a recording with more than 16 select steps is refused at the kernel's admission
  (`variables_invalid`), as `record stop` reports a refused admission, by the existing limit.

**Self-checks** (see "Self-checks"): admission by the kernel (the select-step rules of
[linear-steps.md](linear-steps.md)), the first decision of a select at step 1 and item 8.

**Which to use.** A control found by its fixed label whose position moves (a "Confirm" button):
a click that follows a located text ("Following a located text"). An item chosen by a value that
may change, where "not there" is a normal result: a select. A list that scrolls: its swipes folded
and a select with `rows` and `scan` (#463 S2-9a, "A scrolling choice: reading the list to its end").
The located text's `expected` names were the first form of the variable; since R1 the variable
belongs to the select. #463 SEL-F: `wanted.default`, and with it a variable the package declares,
is for a choice of taste a person really makes. A variable of the kind "which item to buy" is no
such choice: it exists only in packages made before this rule, stays there until the model decides
that value, and no new package adds one. A select that finds the package's own way (the free one of
several places, a tab of a side list by its name) is a fixed step: it gives `wanted.fixed`, and the
package declares no variable for it ("A select the package fixes" below).

**`package` revision.** A `linear_steps` task with a select step needs `package` 13
([component-interfaces.md](component-interfaces.md), row 13). `record stop` writes no revision: a
content directory declares none, and the revision of a bundle is the packaging's (the resource
repository's, and since Workflow #464 P2 the Lab's own `standard-pack build`, whose revision table
counts a select step as 13, [resource-verify.md](resource-verify.md), "The `package` revision");
an earlier Runtime refuses such a package at admission (`contained_task_linear_invalid`,
`reason=operation_effect`). #463 S2-6 fix round 1: such a package declares `variables` too (one per
select step, above), so a bundle that holds it declares `package` 14
([package-variables.md](package-variables.md), "Interface"), which the revision table of
`standard-pack build` counts; `standard-pack adopt` copies `control.json` as it is. #463 SEL-F: a
package whose every select fixes its item declares no `variables`, and needs 13 for its select
steps alone.

### Reading the choice back on the next step

LINEAR-IDENTITY (the coordinator's ruling). A select whose tap opens a confirmation dialog may
have the dialog's name read back before the dialog is confirmed ([linear-steps.md](linear-steps.md),
"Reading the choice back"): an OCR mark of the request form on the step right after the select
step, the dialog's, declares `"identity_of": <the select step's serial number>`. There is no
shortcut flag, and a request without the member is byte for byte what it was.

- **The mark.** Its region is where the dialog shows the chosen item's name; its OCR members are
  the author's, as any OCR mark's. It is no mark of its step's page (as a followed located text
  is none): the page rule does not list it, and the step's other marks recognize the page; a step
  whose only marks read a choice back has no recognition (`record_step_without_recognition` at
  `record stop`, `page_recognition` in `record ready`). Its own `expected` and `match_mode` are
  required as every OCR mark's are, and decide nothing: its self-test is the reading below.
  `identity_of` on a mark of another family, on a mark of a page transition (`details.reason`
  `on_transition`) or of an ending (`on_ending`), or beside a `reading` (`with_reading`), is
  `validation_failed` (exit 2). A step that holds such a mark is not converted into a page
  transition (`record_to_transition_invalid`, reason `mark_reads_choice_back`, nothing written), so
  the mark never becomes a transition's; the package reads a choice back only by a mark of a
  step's own.
- **Where it stands.** Where the kernel admits the reading, judged on every `record mark` that
  touches the mark (one of its step's, its select's, or one of a step that names it), else
  `record_mark_rejected` with the reason `identity_of_invalid` and its `problem`, nothing written:
  `not_select` (`identity_of` names no select step), `not_next_step` (the mark's step is not the
  next step of the path: it comes before, or a required step stands between),
  `expect_identity_optional` (the mark's step is optional, or optional steps stand between),
  `expect_identity_ending` (the mark's step is the last and the recording holds an ending),
  `followed` (the step's click follows it), `with_locate` (it declares `locate`), `other_gate`
  (it is a click guard, a check's member, or a mark another page reuses or forbids),
  `on_loop_page` (its step takes a loop's page, whose own marks are not generated) and
  `second_mark` (another mark already reads that select back); the details name `select_step`
  and `step`, serial numbers as `identity_of` is, and, where steps stand between, `between`.
  Taking the select off (`clear_select`) while a mark reads it back is refused at once
  (`identity_of_invalid`, `not_select`): take the mark off first. A recording that changes shape
  later by an optional step inserted after the select, an ending taken or a loop declared keeps
  the mark: `record ready` lists it (`identity_of_invalid`) and `record stop` refuses with the
  same refusal; the mark is never dropped silently.
- **The self-test.** On every live frame of its step the mark's target is read (its own OCR
  target, with the Lab's OCR provider) and its text mapped by the select's own identity
  declaration (its names and aliases, `max_distance`, `minimum_margin` and confidence, as the
  kernel maps it); the result must be the name the select pressed in this recording. A frame on
  which it is another name or none is `record_mark_rejected`, reason `identity_mismatch`, with
  `frame_id`, `select_step` (the select step's serial number) and the kernel's words:
  `identity_state` (`different` with
  `observed_identity`, or `unknown`), `expected_identity`, and `read`, what the mapping says of the
  text (the text, its confidence, why it names no key, the nearest name). Without an OCR model it
  is `not_evaluated`, never passed.
- **The package.** `record stop` writes the mark as an `ocr_targets[]` entry named by no page rule,
  and the select operation's `expect_after.expect_identity` `{"choice_of": <the select operation>,
  "target_id": <the mark>}`; the mark-time probe of the select holds it too, so the probe's
  operation and the package's differ only by `expect_after.timeout_ms`. The default task timeout
  adds the arrival timeout for such a select. A package with it needs `package` 43
  ([component-interfaces.md](component-interfaces.md), row 43), which `standard-pack build`
  counts. `record stop`'s cross-check reads the mark again on every live frame of its step with
  the admitted package ("Self-checks", item 4).
- **What shows it.** `record status` gives the mark its `identity_of` and the select step
  `identity_read{mark_id, step}`; `record review` gives the select step `identity_read` too.
- **Its limits** are the kernel's: the list and the dialog share one identity declaration; a name
  the dialog wraps over two lines mostly reads as unknown; a name it cuts short reads as unknown or
  as a shorter known name within the declaration's distance, so a choice of that shorter name could
  pass; where both drop or cut the same part of a name the reading does not catch it. It is a
  second piece of evidence, not a guarantee. A reading that is not the chosen name ends the run
  before any later input: the dialog stays on the screen and nothing presses its cancel, so the
  next run starts with the dialog open.

### A select the package fixes

#463 SEL-F (since 0.12.83, [v012-register.md](v012-register.md) §1.523; the owner found on an
application's goal page a choice among a package's own steps that was no choice, and agreed to
clearing such variables off the page, board #463; the rules here are the coordinator's). The
variable form, `wanted.default` and the variable its package declares, is for a choice of taste a
person really makes. A variable of the kind "which item to buy" is no such choice: it exists only in
packages made before this rule, where it stays until the model decides that value, and no new
package adds one. A select that only finds the package's own way, the free one of several places or
a tab of a side list by its name, is a fixed step: its item is part of the package, as a click's
target is, and a person who sets it to another item makes the package fail at its next step. Such
a select gives the item it looks for, fixed, and the package declares no variable for it.

```json
"wanted": {"name": "list_item", "fixed": ["item_b", "item_a"]}
```

- **The member.** `wanted.fixed` in place of `wanted.default`: 1 to `min(32, names)` names (the
  count a value of the variable form holds), each one of the names and each once, in an order of
  preference. The Lab's reading refuses `validation_failed` (exit 2) a `wanted` with both or neither
  of `default` and `fixed`, an empty list, a longer one, and a name given twice; a name that is none
  of the names is `record_select_invalid` with `default_not_in_names`, the word of a default that is
  none. `pressed` absent is the first fixed name. Every other member and rule of the select is as
  above: its slots or rows and `scan`, its read, its names, `match`, `confirm`, `on_empty_key`, its
  marks, the mark-time self-test and the self-checks; `wanted.name` names its gate and term, and is
  the recording's own, as before (`wanted_name_taken`). A Lab before 0.12.83 does not read a
  recording whose select declares `fixed` at all: its reading refuses the whole recording, as any
  recording with a member it does not know (it denies unknown members), and so misreads none. A
  recording is session state of one machine, read by the Lab installed there; no mark of the form is
  added to it.
- **The policy document** is R1's, its one gate `wanted.<name>` keeping the fixed names, the
  literals (`string_in` over the field `name`, an unknown name dropped, as R1's gate did), and the
  term `rank.<name>` scoring each by its place in the order through a `lookup` of the same
  literals, 1 for the first, under the weight −1000, so that the first fixed name the screen shows is
  chosen; it declares no fact. For `["item_b", "item_a"]`:

  ```json
  "facts": [],
  "gates": [{"gate_id": "wanted.list_item",
             "predicate": {"kind": "string_in", "value": {"source": "field", "field": "name"},
                           "allowed": ["item_b", "item_a"]},
             "on_unknown": {"kind": "drop_candidate"}}],
  "scoring": [{"term_id": "rank.list_item", "value": {"source": "field", "field": "name"},
               "transform": {"kind": "lookup",
                             "entries": [{"key": {"type": "string", "value": "item_b"}, "value_milli": 1},
                                         {"key": {"type": "string", "value": "item_a"}, "value_milli": 2}]},
               "weight_milli": -1000, "on_unknown": {"kind": "drop_candidate"}}]
  ```

  Every member is one the selection-policy document has ([selection-policy.md](selection-policy.md),
  "Transforms", and the `string_in` predicate), so no `package` revision moves, and the kernel
  admits and runs it as any select step's document. None of the fixed names on any slot or row is
  the decision `empty`, the run's normal end with the `on_empty` key on the step's page, as the
  variable form's; over a scan the early stop (`upper_bound`) bounds an unread row by its place, as
  the variable form's by its rank. So several fixed names over a scan of `stop: "wanted"` that
  declares no end do not fall back: where the list does not show the first name, an unread row could
  still hold it, the scan cannot stop early on the second, and it ends
  `selection_scan_early_stop_unreached` where the list stops moving, as the variable form does with
  several names in its value. With one fixed name the document keeps what the variable form
  keeps with that default and no value handed: the same gate's survivors, the same score for each,
  the same tie-break.
- **What `record stop` generates otherwise** is the select as above: the layout, the targets, the
  operation with its `on_empty` and `confirm`, the scan, the mapping of its `on_empty` key, the
  provenance (its `wanted` `{name, fixed}`, as the declaration holds it), `lab.selects` (its
  `wanted` the same) and the regression cases, none of which sets a value. `control.json` declares
  no variable for the step: nothing a console lists or sets for it, and a direct run given a value
  of its name is refused as for any name the package does not declare (`run_variable_undeclared`,
  [package-variables.md](package-variables.md)).
- **What a public recording records** of it: its entry's `wanted` is `{name, fixed}`, each named
  ("What a public recording records of a select").
- **A recording without `fixed`** reads, writes and generates byte for byte as before.

#### Converting a package

Two routes convert a package whose select was generated with a variable that only finds the
package's own way into the fixed form; neither records again, and neither needs a device or a
Runtime.

- **The package route** ("Converting a package from its own files" below) needs nothing but the
  package's content directory. It is the route for every such package, the one whose recording is
  gone or can no longer be marked too: a recording is session state of one machine, not kept with
  the package and not promised to be kept at all.
- **The recording route** ("Converting through the recording" below) is for a package whose
  recording is still at hand and can be marked (a stopped one its instance's session header names,
  or an archived one); it generates the package again and writes its regression cases again.

Either way the game root that places the variable, or carries a value for it, drops that in the
same change ("What a conversion leaves the root" below).

#### Converting a package from its own files

#463 SEL-F, Addendum 1 (since 0.12.83; the coordinator's ruling 8). `actinglab package fix-select
--package <content directory> --variable <name> [--fixed <name,name,...>]` (MCP
`ac_package_fix_select`): a row of the operation table's authoring module beside `package edit`
(`writes` true, `irreversible` false, offline, the Lab's entries), `--dry-run` its preview (the
conversion made and admitted, nothing written). It reads the content directory once, as `package
edit` reads it; it needs no recording, no device and no Runtime.

- **What it reads back**, all of which `record stop` wrote into the package: in `control.json` the
  variable's declaration (by its `name`), `package_id` and `entry_task_id`; in the entry task's
  `task.json` its `locale`, the one select operation whose policy document reads the variable, and
  that select's layout (`select.layout_id`; the identity entries of its feature `name`, which are
  the select's names with their aliases, in order); the policy document's `facts`, `gates` and
  `scoring`. The select's slots or rows, `scan`, `on_empty`, `confirm`, read and match stay as the
  variable form wrote them, which is what the fixed form writes.
- **The names it fixes**: `--fixed`, 1 to `min(32, names)` of the select's names, each once, in an
  order of preference; without it, the variable's default (the item the package looked for when
  nobody set anything), in its order.
- **What it writes**, with the generator's own functions: the policy document's `facts`, `gates`
  and `scoring` the fixed form's ("The policy document" above); `control.json` without the
  declaration (without `variables` when it was the last); and in `task.json` one entry more in
  `provenance.select_fixes`, `{operation: "package fix-select", step_operation, variable, default,
  fixed}`, which tells a converted package from a recorded one (admission asks of `provenance` only
  that it is an object). The converted package is admitted in memory first; then the files it
  changed are written as `package edit` writes them (`package_edit_write_failed` when one cannot
  be). `control.json` and the policy document are byte for byte what `record stop` generates for
  the same recording declared `fixed` with those names, and every other file but `task.json` is
  untouched. `task.json` differs from that recording's package in its provenance only: the
  top-level `provenance` (its `select_fixes`; in `steps[].select` the recorded declaration, its
  `wanted` `{name, default}`, and that recording's own times) and the select operation's
  `provenance.select.wanted`, which keeps `{name, default}`. The regression cases are not touched:
  a case holds pages and targets, and sets no value in either form.
- **Its answer**: `package_id`, `operation` (the select step's), `variable`, `default`, `fixed`,
  `files` (each with the JSON pointers of the members it changed: `/variables/<i>`, or `/variables`
  when none is left, of `control.json`; `/facts`, `/gates` and `/scoring` of the policy document;
  `/provenance/select_fixes` of `task.json`), `admission: "passed"`, `written`, and `root`: the
  variable and `drop_in_the_same_change`, the two members of a game root the package does not see
  and the root must drop with it, each with what it is otherwise ("What a conversion leaves the
  root"). Nothing in it is read from a frame.
- **It refuses rather than guesses**, `record_select_invalid` (exit 3) with its `select_problem`, in
  this order; a refused conversion writes nothing. Names given that are no list of 1 to
  `min(32, names)` names, each once, are `validation_failed` (exit 2).

  | `select_problem` | When |
  |---|---|
  | `variable_missing` | `control.json` declares no variable of that name (a package converted already, too) |
  | `variable_read_elsewhere` | anything but one select step's policy document reads it: another step, another policy document, any other JSON file of the package that names its key `session.dispatch.parameter.<name>` (`readers` lists the files) |
  | `members_edited` | what it would rewrite or reads back is not as `record stop` writes it for a select with that variable: the policy's `facts`, `gates` or `scoring`, the select's layout, the task's `locale`, the declaration but its default (`file` and `member` name it) |
  | `default_not_names` | the variable's default is no list of names, each once |
  | `default_not_in_names` | a name of the default, or a name given, is none of the select's names (`name`) |
  | `kernel_refused` | the converted package is not admitted (`loader_code`, `detail`) |

#### Converting through the recording

1. The recording: a stopped one that its instance's session header names takes the select declared
   again ("Marking after stop"); an archived one is made active first with `record reopen`
   ("Archiving"), which takes no hold.
2. `record mark --request` on the select's step with the step's select declared again whole, as
   `recording.json` holds it in `steps[].select.declaration` (and `record status` answers it), its
   `wanted` `{"name": <name>, "default": <d>}` written `{"name": <name>, "fixed": [<d>]}`. The
   recorded press stays the select's click, its frames are self-tested again offline, and nothing is
   sent to a device.
3. `record stop`: the package is generated again (`regenerated` on a stopped recording), with no
   variable for the step and the item it looked for by default fixed, so a run chooses what a run
   handed no value chose before, and its regression cases are written again.

A worked example: a package whose select has `wanted` `{"name": "list_item", "default": "item_b"}`
declares `list_item` in `control.json`, its default `["item_b"]`, and the goal page lists it. The
select declared again with `{"name": "list_item", "fixed": ["item_b"]}` and the next `record stop`
give a package without `variables`, whose gate keeps `item_b` alone: on the list it presses item_b's
slot, as before; where item_b is on no slot it ends with the `on_empty` key, as before.

A stopped recording its instance's session header no longer names (a later `record start` replaced
the header) takes no `record mark`, and this slice adds no way to it: such a package takes the
package route.

#### What a conversion leaves the root

Both routes leave the same package, and the same root behind it. A value an application stored
under the variable's name stays where it is; no package declares the name any more, so the goal
page shows it among the stored values no entry shows ([package-variables.md](package-variables.md),
"Reading and setting a value by name"), as it shows any such value, and `goals clear` removes it.
What a game root holds of the name is not in the package, and neither route sees it: **the root that
places the variable in `goals.json`, or names it in a rule of `schedule.json`, drops it in the same
change as the converted package.** Otherwise:

- **A `goals.json` entry that places the name** is `goal_variable_unknown`, as a placement of any
  name no package declares ([standard-pack-goals.md](standard-pack-goals.md), "The checks"). The
  file is then refused whole and none of its entries applies for that game, the others too ("A
  refused file never fails its game root"). `standard-pack check` gives it as a warning and checks
  the root as without the file: it **exits 0**, so the installer's `place`, whose post check reads
  that exit, passes. `package bundle --goals`, and the `bundle` step of `resource verify` and
  `standard-pack build` for a repository that holds the file, refuse it (`standard_pack_root_invalid`,
  no zip written).
- **A rule of `schedule.json` that carries a value for the name** (`variables`) is refused by the
  composer as any value for a name its package does not declare: `schedule_invalid` at
  `/rules/<i>/variables/<name>`, the whole composition refused. `standard-pack check` fails,
  `standard_pack_root_invalid` with that `standard_pack_problem`, and **exits 2**; the installer's
  `place` then ends `post_check_failed` with the items placed (`undo` puts them back).

So the resource side converts the package, takes the placement and every rule value of the name
out of its root in the same change, and places them together.

### A variable a rule gives

LAB-SELECT-B (request form only). A select of fixed slots or a scrolling one may say that a rule
gives its variable's value ([package-variables.md](package-variables.md), "A variable a rule
gives"), the way a paged choice's is given ("A paged choice: straight to the wanted page"):

```json
"wanted": {"name": "list_item", "given_by": "rule"}, "pressed": "item_a"
```

- **The member.** `wanted.given_by: "rule"` in place of `default` and `fixed`, with `pressed`, the
  demonstrated name (no default stands for it). `given_by` beside a `default` or `fixed`, and
  `given_by` without `pressed`, are `validation_failed` (exit 2), nothing written. Every other
  member and rule of the select is as above. A paged choice may give the member too: its variable
  is one a rule gives already, and its self-test, its checks and its variable are its own, as
  before.
- **What `record stop` generates**: the variable `ordered` as a default's variable is written (its
  options, `min_count` 1, `max_count` `min(32, names)`), with `given_by: "rule"` and no `default`;
  the policy document is the variable form. A package of it needs `package` 26; `record stop`
  writes no revision.
- **The value the Lab tries it with.** The mark-time self-test, the self-checks of `record stop`
  (the first decision, item 8, a scrolling select's offline entry and its absent name) and the
  offline simulation of the package hand the variable the pressed name as the rule's value, as a
  run is handed its rule's; a run that holds no value of it is the kernel's
  `contained_task_variable_value_missing`, before any input. The public record's `wanted` is
  `{name, given_by}`.

### Checks on a card

#482 S1 (since 0.12.110; the coordinator's rulings: the Lab's recording, its command line, its
operation table, documents and codes only, no kernel or contract crate and no interface revision).
A select, of fixed slots or scrolling, may declare `checks`, up to 7, which every slot or row must
pass to be chosen besides its name (a price in a certain currency, a card that is not sold out):

```json
"checks": [
  {"name": "sold_out", "region": {"x": 2, "y": 2, "width": 6, "height": 6}, "want": false,
   "read": {"kind": "color", "from": {"x": 10, "y": 10, "width": 6, "height": 6}, "max_distance": 20}},
  {"name": "price", "region": {"x": 2, "y": 12, "width": 20, "height": 8}, "want": true,
   "read": {"kind": "ocr_contains", "text": "Gold"}}]
```

- `name` is the layout feature's and the policy field's (`^[a-z][a-z0-9_]{0,31}$`, not `name`, each
  once); `region` is relative to the top-left corner of each slot's `rect` or of the row and lies
  inside every slot, or the row (`check_region_outside`); `want` is the value the card is chosen
  with. `read.kind` is `template` (`threshold_milli` 1..=1000 optional), `color` (`max_distance`
  optional, the task default otherwise), `color_digest` (`columns`, `rows`, `max_mean_milli`,
  `max_cell` optional) or `ocr_contains` (`text`, read with the select's OCR members, contains,
  case-insensitive; `minimum_confidence_milli` optional, the read's otherwise). The first three are
  measured on the step's own frame (a select of fixed slots: its primary frame; a scrolling select:
  the list's first screen) at `from`, a rectangle of the region's size inside the frame
  (`check_from_outside_frame`): the template's picture is cut there, the colour's mean and the
  digest's cells measured there by the self-test and kept in `recording.json` (`select.measured`).
  Any other shape is `validation_failed`.
- **What `record stop` generates.** Each check is a `passed` feature of the layout, after `name`:
  of fixed slots, read by a target of each slot (`select/step_ii/slot_kk/<name>`, its region the
  slot's rectangle moved by the check's region); of a scrolling select, a feature with `target`
  `select/step_ii/check/<name>` and the `offset` of the check's region from the row's anchor. The
  policy declares a boolean field and the gate `check.<name>` (`boolean_equals` the field, `expected`
  `want`, `on_unknown: drop_candidate`) after the wanted value's gate, in both forms of the wanted
  value. A select whose checks read text and whose projection needs more than 16 OCR evaluations
  (one per OCR target the slots read that no shared read serves, and one per shared read; of a
  scrolling select, a row's own reads once for each of `max_instances`) declares
  `provider_evaluations` with that count, last of the layout; the kernel's admission holds it to its
  bound (`kernel_refused`). A template check's picture is the asset
  `assets/select/step_ii_check_<name>.png`, a kept picture for a public recording's cases as a
  template mark's crop is.
- **The self-test** reports each check of each slot or actionable row on every frame
  (`frames[].checks`, `[{slot, checks: {<name>: passed|failed|unknown}}]`, in `recording.json`, the
  mark's answer and `lab.selects`; a public recording's records leave it out) and refuses
  `select_check_failed` where the card the demonstration pressed fails one. An `ocr_contains` check
  that reads nothing reads `false`: with `want: true` that card is not chosen, with `want: false`
  it is.
- **`--name-contains <text>`** (MCP `name_contains`), beside `--request` or `--request-json` whose
  select gives `wanted.name` alone, only expands: every name one of whose aliases contains the text
  (compared as the identity compares a read) becomes `wanted.fixed`, in declaration order; nothing
  else is recorded of the text. Names not all known (an open list) are not covered here.
- A select without `checks`, and a request without `--name-contains`, generate byte for byte what
  they generated. `package fix-select` does not convert a select with checks (`members_edited`: its
  gates are not the variable form's alone).

### Reading names by detecting blocks

#463 SEL-2L-a (since 0.12.74, [v012-register.md](v012-register.md) §1.479; the rules here are the
coordinator's). A select reads each slot's name box as one block, the single-line read of an OCR
target without `locate` on a region smaller than the frame, so a name drawn on two lines in one
title box reads poorly on every frame (`select_name_unread`, `low_confidence`). A layout of fixed
slots has the read that fits: its shared read ([selection-graph.md](selection-graph.md), "Shared OCR
read"), which runs the text detector over one region once per frame and gives each slot the blocks
detected in its box. #463 SEL-2L-rows (since 0.12.74, register §1.484): so does a scrolling
select's layout of rows found by their anchor, whose shared read covers its readable band
([selection-graph.md](selection-graph.md), "A `repeated_anchor` layout's shared read"). A select's
`read`, of fixed slots or of rows, asks for it with two members, in that read's own words:

```json
"read":{"languages":["en"],"timeout_ms":1000,"minimum_confidence_milli":800,
        "model_ref":"model","model_sha256":"<64 hex>",
        "blocks":"detect","line_merge":{"gap_factor":0}}
```

- **The members.** `blocks`: `"detect"`, the one word, the text detector over the read's region.
  `line_merge`: `{"gap_factor": n}`, the model folder's merge of the detected boxes into lines with
  the factor `n` in place of its own, or `"none"`, no two boxes merged. The two come together or
  not at all: one without the other is the Lab's own reading, `validation_failed` (exit 2), its
  message naming the member that is missing; another word or shape does not decode
  (`validation_failed`). The bound of `n` (0 to 16) is the kernel's, which the Lab does not copy:
  another is refused by the kernel's admission of the probe at the self-test, `record_select_invalid`
  with `kernel_refused`. Absent, the select reads as before, and the recording, the mark's answer
  and the package are byte for byte what they were: the members are not written when absent.
- **What `record stop` generates** for a select of fixed slots that declares them: the layout of
  "What `record stop` generates" above with, after its `slots`, `"shared_ocr": {"region": {"mode":
  "rect", "rect": R}, "languages", "timeout_ms", "model_ref", "model_sha256", "blocks",
  "line_merge"}`, `R` the bounding rectangle of the slots' `name` boxes and every other member the
  read's (no `preprocess`); the slot targets are unchanged. Every slot target is so one the shared
  read serves (an OCR target without `locate` whose model, digest, languages and chain are the
  read's, its region inside the read's): on each frame the kernel calls the OCR provider once over
  `R`, and a slot's text is the blocks whose centre lies in its name box, in `(y, x)` order joined
  by line feeds, at the lowest of their confidences. A block whose centre lies in a neighbour's name
  box is the neighbour's; one in no name box is nobody's; a slot without a block reads no text
  (`low_confidence`, as an empty read today); two names within the margin are `ambiguous` and a low
  confidence `low_confidence`, as before. A slot target the read would not serve would read its name
  box alone; the generator refuses to generate it (`validation_failed`, nothing written) rather
  than read it so in silence. No interface revision moves: a layout of fixed slots with
  `shared_ocr` is in the task schema the Lab writes.
- **What `record stop` generates for a scrolling select** that declares them (#463 SEL-2L-rows):
  the `repeated_anchor` layout of "A scrolling choice: reading the list to its end" with, after its
  `features`, `"shared_ocr": {"region": {"mode": "rect", "rect": L}, "languages", "timeout_ms",
  "model_ref", "model_sha256", "blocks", "line_merge"}`, `L` the request's `scan.list`, which is the
  layout's `readable_band` (a scan always declares its list, so a layout the Lab generates always
  has a band, and the region covers it exactly), every other member the read's, by the one writer
  a select of fixed slots uses; the name target `select/step_ii/name` and everything else of the
  package are unchanged. On each frame the kernel calls the OCR provider once over `L`; each row
  the band holds whole reads the blocks whose centre lies in its name region, placed at the row's
  anchor, as a slot reads its box; a row the band's edge cuts is not actionable and not read, so a
  block over its name goes to nobody. **Every row the band holds is served by the read**: the
  generator refuses (`validation_failed`, nothing written) a name target the read would not give
  text to (one with another model, digest, languages or chain, or with `locate`, or whose region,
  the name region on the list's first screen, does not lie inside `L`: the row lies in the list and
  the name in the row, so it does); on a `repeated_anchor` layout that is the kernel's whole test,
  since its read covers the band and only a row inside the band is read, its name region inside
  the row. Such a package needs `package` revision 20
  ([component-interfaces.md](component-interfaces.md), row 20): `record stop` writes no revision
  (no `interfaces.json`), and `standard-pack build` counts the layout's `shared_ocr` as 20
  ([resource-verify.md](resource-verify.md), "The `package` revision"); a Runtime before 0.12.74
  refuses such a package at every run (`UnknownField` at `/candidate_layouts/<i>/shared_ocr`). A
  scrolling select without the members generates byte for byte what it generated, so its package
  keeps its revision.
- **The self-tests read as the run reads.** The mark-time self-test, `record ready` and `record
  stop`'s self-checks judge such a select through the same generated probe package, the kernel's dry
  run of the step: on each of its dry runs the OCR provider is asked for the shared read alone. Of a
  scrolling select, every screen of the demonstration, and the kernel's offline entry over its
  forward screens, read through it; a screen captured while the list still moved, its names
  smeared, reads them poorly and is refused there as any unread row is (`select_name_unread`, one
  refusal per row the band holds whole, the select counted once in the message).
- **The regression cases** ("Regression cases written with the package") paste into a case's scene
  only the regions its own page's targets read (#482 CROP): the slots' name boxes, which a
  recorded page does not require, are on no case's scene, nor is the rest of `R` (or `L`). So no
  scene reproduces the read the recording made. That does not matter today because the case runner evaluates no candidate
  layout, so no case reads through the shared read.
- **The lines of a name box** (Workflow #463 SEL-GRID G2, since 0.12.76, register §1.491): a read
  that declares `blocks` and `line_merge` may declare `lines` too, `{"max": m, "line_height": h}`,
  the words of a layout's `shared_ocr.lines` ([selection-graph.md](selection-graph.md), "The lines
  of a name box"): at most `m` lines of `h` pixels of the package's base in a name box, so that the
  kernel's text provider cuts a block too tall for one line into its lines before it reads them,
  and reads a name of two lines found as one block as the name read when its lines are found apart.
  `lines` without `blocks` is the Lab's own reading, `validation_failed` (exit 2), its message
  saying `lines without blocks`; its bounds (`max` 1 to 3, `line_height` at least 8) are the
  kernel's, which the Lab does not copy: another value is refused by the kernel's admission of the
  probe at the self-test (`record_select_invalid`, `kernel_refused`). `record stop` writes it into
  the shared read it generates, of a select of fixed slots and of a scrolling select alike, after
  `line_merge`; the mark-time self-test, `record ready`, `record stop`'s self-checks and the fold's
  offline entry read through the same probe, so with it. A block of more lines than `max` is not
  cut and is read whole, as without the member; the refusal of its name lists the block with its
  `height` ("The refusal lists the blocks"), from which the author sees that `max` must be raised.
  Absent, the member is not written: the recording and the package are byte for byte what they
  were, and so is the kernel's reading of the package, which sends no lines and reads every block
  as before. A mark's answers are not all what they were, with or without the member: since
  0.12.76 every `select_name_unread` refusal carries `blocks`, and `below_floor` when there are any
  (below), and its `cause` is `beyond_distance` where a reading passed the confidence and matched
  no name within `max_distance`, which it named `low_confidence` before. A package whose read
  declares it needs `package` revision 21 ([component-interfaces.md](component-interfaces.md), row
  21), which `standard-pack build` counts; a Runtime before 0.12.76 refuses such a package at every
  run (`UnknownField` at `/candidate_layouts/<i>/shared_ocr/lines`). OCR-BAND: `lines` may also
  write `band_height`, the words of `shared_ocr.lines.band_height`
  ([selection-graph.md](selection-graph.md), "A band of one line"), its bounds (8 to
  `line_height`) the kernel's admission of the probe as above; absent, it is not written.
  `record stop` writes it into the generated lines as declared, and every self-check reads
  through the same probe, so a block of one line taller than the band is read by its band, and
  the refusal of its name lists the block with the band as its one strip ("The refusal lists the
  blocks"). A package whose lines write it needs `package` revision 42. Of a select of fixed
  slots, the region of the generated shared read is the bounding rectangle of the slots' name
  boxes, and the detector's margins of a block that reaches its edge are cut off by it, so that
  the block is shorter and its band off the middle of the line; so the name boxes of a select
  whose lines write `band_height` leave room around their names, more than the text
  ([selection-graph.md](selection-graph.md), "A band of one line").
- **The refusal lists the blocks** (Workflow #463 SEL-GRID G2): every `select_name_unread`, of the
  mark-time self-test and of `record ready`'s and `record stop`'s self-checks, of a slot or of a
  row, of a select with `lines` or without, lists what that slot's or row's read saw, so that an
  author sets the name box, the lines and the chain from what the read saw rather than adding
  misreadings to an alias table: `blocks`, the blocks its name box held, each with its `rect`, its
  `height` and its `text`, and a cut block with its `strips`, each with its `rect`, `height` and
  `text`; and, when there are any, `below_floor`, the blocks lower than half a line that were not
  read, each with its `rect` and `height`. They come from the kernel's dry run of the step, which
  gives the evidence of each name's read beside the projection (`SelectionDryRun::name_reads`, not
  serialized; only the dry run reads it, a run's projection makes none), and are absent for a name
  that was not read from OCR. These members, and the cause `beyond_distance`, are answers to the
  recording agent, in the refusal's details; they never enter a package file. No outcome code or
  reason is added.

### Marking a choice first

#463 S2-6 (since 0.12.68, [v012-register.md](v012-register.md) §1.442; the owner's direction on
board #463 on 11-15: a choice inside a step is singled out by marking that the step holds one, and
refined afterwards; the rules here are the coordinator's). Stage one records the business by playing
it: the press on the item chosen is a press like any other. Stage two marks, on the draft, that the
step holds a choice, and refines later what the choices are and how each is recognized; until then
the mark is kept in the recording and listed by `record ready`, so it is never lost.

```json
{"schema_version":"actingcommand.lab-record-mark.v1","step":3,
 "add":[{"id":"ui/list_title","family":"template","region":{"x":40,"y":20,"width":160,"height":32}}],
 "choice":true}
```

- **The mark.** The request's `choice` (request form only, as `select`: `record mark --request` or
  `--request-json`, MCP `ac_record_mark`, which hands the request on as it is, and the mark request
  of "One call per step"): `true` marks the step, `false` takes the mark off, absent leaves it.
  Fix round 1 (the coordinator's ruling R2): `false` on a step that carries no mark has nothing to
  take off and is refused, `record_select_invalid` with `no_choice` (exit 3), nothing written, as
  `clear_select` on a step without a select is `no_select`. The mark means only "this choice is not
  refined yet": it decides nothing in the package (fix round 1, ruling R1). It
  is taken on an active recording (a reopened one included) and on a stopped one ("Marking after
  stop"), on a step with a frame. The demonstration is the step's own press as stage one recorded
  it: a tap of `tap --record`, recorded by its point (`source: "point"`), is one, as is a click
  recorded any other way. `recording.json` keeps `choice: {marked_at_unix_ms}` on the step (a mark
  given again keeps its time; `record archive` and `record reopen` never rewrite it); the answer of
  `record mark` and the step in `record status` carry it.
- **Its rules** are a select step's, with their words of `record_select_invalid` ("Selecting in a
  list"): a step marked so is not optional (`on_optional_step`), has no application operation
  (`with_application`, also on the application entry step) and its click declares no retry, gesture
  or follow (`with_retry`, `with_gesture`, `with_follow`); the last step of a stopped recording holds
  none (`on_final_step`). Beside a transition `choice` is `record_transition_has_click`, as a click
  is; beside a step operation `validation_failed`; beside an ending `record_ending_invalid` and
  beside an inserted optional step `record_optional_after_invalid`, both `with_other_change` naming
  `choice`. #463 stage two, train, fix round (the coordinator's ruling; §1.440, "Fix round of the
  train"): a step that holds a choice, marked or refined by a select, is not dropped, the last step
  too (`drop_of_choice`): the press may have chosen the item that was already selected, so that the
  frames show no change, and it still matters to a run handed another value; and it is not
  converted into a page transition (`transition_of_choice`), which holds no choice. Both refuse with
  nothing written; withdraw the choice first (`choice: false` where the step carries the mark, and
  `clear_select` where a select refines it), then drop or convert the step ("Steps, frames and
  remediation").
- **Refining** is declaring the step's select ("Selecting in a list"), whole, on that step, as on any
  step whose press is recorded: the recorded press becomes the select's click when it lies in the
  slot `pressed` selects on the primary frame (`select_press_mismatch` otherwise: give `pressed` the
  name the press chose), its own rectangle, source and mark kept in `select.click_before`, and the
  select is self-tested on the step's kept frames. A select given in the request that marks the
  choice refines it at once. The mark stays beside the select: a step with both is refined.
  `clear_select` takes the select off and leaves the choice to refine again; `choice: false` on a
  refined step takes the mark off and nothing else: the select stays, and since the wanted value of
  every select is the package's variable (fix round 1) the package is the same with the mark or
  without it. No tool proposes the choices, the slots or the names: the agent declares them.
- **What is missing meanwhile.** `record ready` lists each effective step marked as holding a choice
  and without a select as an item of `missing` ("What a recording still lacks: `record ready`"):
  `what` `select_unrefined`, `code` `record_select_invalid`, the step, its number in the package and
  the frame its press was sent on, in the order of the other items (by step; within the step after
  its effect and its recognition). `record stop` and its dry run refuse it as any other item, with the
  first item the generator meets: here `record_select_invalid` with `select_problem:
  choice_not_refined`, `details.missing_total` and `details.hint: "record ready"`; nothing is written,
  and a stopped recording keeps the package it generated before. A marked choice knows no names, and a
  package never presses by position where a name can be read.
- **What `record stop` generates for a choice** is what it generates for the same select given
  whole without the mark ("Selecting in a list"); the mark adds nothing to the package: the select
  step, its wanted value the package's `ordered` variable whose default is the recorded
  `[wanted.default]`, and the policy document that reads it ("The wanted value is a variable of the
  package"). A run handed no value chooses what the select chose before this slice, when its wanted
  value was a constant.
- A recording without a select is generated byte for byte as before; one with a select gains the
  variable form of fix round 1 ("The wanted value is a variable of the package", "What fix round 1
  changes for a recording that exists").

### Folding swipes into a scrolling search

#463 S2-8' (since 0.12.70, [v012-register.md](v012-register.md) §1.456; the owner's rule on board
#463 that a scrolling choice has two kinds, scrolling to the list's end when what it holds is not
known and straight to the wanted item when it is; the rules here are the coordinator's). Stage one
records a choice in a scrolling list as what the agent did: several swipes, each a step of its own
with its screen before and after it ("Recording while playing"), then the press on the wanted row.
A package does not replay those swipes: its select declares one scan
([selection-graph.md](selection-graph.md), "Select over a scan") and the kernel moves the list
itself. Folding says,
after the fact, that these swipes and this press are one scrolling search: the swipes stop being
steps of the package and become the demonstration of the scan that the next slice declares on the
press step. This slice only folds and unfolds; it declares no scan and generates nothing new. The
agent names the steps; the tool finds no range by itself.

```json
{"schema_version":"actingcommand.lab-record-mark.v1","step_action":{"kind":"fold_scan","step":5,"first":2}}
```
```json
{"schema_version":"actingcommand.lab-record-mark.v1","step_action":{"kind":"unfold_scan","step":5}}
```

```
record mark --fold-scan <b> --fold-first <a>
record mark --unfold-scan <b>
```

- **The request.** A step action of the mark request (MCP `ac_record_mark` with its
  `request_json`, or `fold_scan` and `fold_first`, `unfold_scan`): `fold_scan {step: b, first: a}`
  folds the steps `a` to `b - 1`, the swipes recorded before the press `b`, into the scrolling
  search of `b`. `first` is `fold_scan`'s alone (`validation_failed` beside another step action, or
  `fold_scan` without it; on the command line `--fold-first` needs `--fold-scan` and the other way
  round). It is a step operation: beside marks, clicks, samples, frames, pages or transitions it is
  `validation_failed`. Fix round 1 (the coordinator's ruling): a fold changes no screen and sends
  nothing, so it is an amendment of the kind a mark after stop is, and the two step actions
  `fold_scan` and `unfold_scan` are taken in these states of a recording: **active** (a reopened one
  included); **stopped**, its package generated, as an amendment ("Marking after stop"): the write
  sets `amended_at_unix_ms`, the answer says `after_stop: true`, adoption finds the recording not
  current until the next `record stop` generates its package again, and that stop meets the fold as
  every stop does (refused `scan_not_selected` while a fold stands, below; after `unfold_scan` it
  generates the package it generated before the fold, but for its generation time); **not
  archived**, as no mark is (`record_session_not_active`; `record reopen` makes it active again).
  Every other step operation stays refused on a stopped recording.
- **What it writes.** Each folded step stays in `recording.json` whole, with its frames and its
  press, and takes `folded_into: b`; the press step takes `scan_fold {first, axis, moves,
  folded_at_unix_ms}`: its first step, the axis the swipes run along (`vertical` or `horizontal`),
  each folded step in order with its `direction` against the first swipe's (`forward` or `back`),
  and when it was folded. The fold records which swipes are forward and which are back; it records
  no kind of choice: the agent states the kind in the next slice's request. Nothing is moved,
  renumbered or deleted. A step without a fold carries neither member, so that a recording without
  a fold is byte for byte what an earlier build wrote; a build before 0.12.70 does not decode a
  recording that holds one (the step refuses the unknown member), `lab_recording_unreadable` as
  for every later member of `recording.json`.
- **A folded step is no effective step**: no page, no operation, no regression case and no item of
  its own in `record ready`; the package numbers the effective steps again without it, so that the
  step before the swipes presses and the run waits for the press step's page.
- **The refusals.** Every refusal is `record_scan_invalid` (exit 3) with its `scan_problem`, and
  nothing is written; the details name the press step (`step`), `first` and the step the refusal is
  about (`at`) where it is known. In order:
  - `fold_range_invalid`: `a` is not below `b`; a step of `a..b` does not exist, is dropped, is
    converted into a transition, or is folded or holds a fold already; `b`'s effect is no executed
    tap (a performed click without a gesture, no application operation); a step between them is no
    executed swipe (a performed drag with its two points on record: a tap, a long press, an
    application operation, a key or a step without an effect is none).
  - `inserted_in_range` (fix round 1): a step of `a..b`, `b` included, is an optional step a
    stopped recording inserted after the stop ("Inserting an optional step after stop"), no step
    recorded on the path. Such a step takes the next serial number, above every recorded step, so
    only `b` can be one; it is checked where the step's other states are, before `b`'s effect.
  - what a folded step would lose, step by step, each with its word: marks of its own
    (`would_lose_marks`), a page name (`would_lose_page`), `optional` (`would_lose_optional`), a
    choice, marked or refined by a select (`would_lose_choice`), a transition after its effect
    (`would_lose_transition`). The agent takes it off first (`remove`, `optional: false`,
    `choice: false`, `transition none`; a page name cannot be taken off, so fold another range),
    or picks another range. A mark the step reuses or forbids is no loss: it stays in the file and
    comes back with the step. Fix round 1, after each step's words above: an optional step a stopped
    recording inserted after it after the stop and has not given up (`would_lose_inserted`, the
    details' `inserted` naming it), which would run after no step of the package; give it up first
    (`remove_inserted`), or fold another range. An optional step inserted after the step before the
    swipes, or after `b`, is not refused. An ending a stopped recording took ("Endings") names no
    step: its frame is a file the caller gave, its marks carry step 0, and a mark of a step it reuses
    is that step's own mark, which `would_lose_marks` refuses already; so no ending is checked.
  - `move_axis_unclear`: a swipe does not run clearly along one axis, or the swipes of the range run
    along different axes. The rule, in the numbers of the swipe's own two points (its execution's
    `point` and `to_point`): it runs along the vertical axis when its vertical move is not zero and
    at least twice its horizontal move, along the horizontal axis the other way round, and along
    neither otherwise (a move of 30 across and 30 up is unclear; 70 up and 2 across is vertical;
    fix round 1: exactly twice is along the axis, so 40 up and 20 across is vertical and 40 up and
    21 across unclear, and a swipe that ends where it began is unclear).
    Swipes of different lengths along the same axis in the same direction are accepted; nothing
    requires them to be equal. The details add the swipe's `from` and `to`.
  - `move_after_back`: after a swipe against the first swipe's direction, another in the first
    swipe's direction. The demonstration is forward as often as needed, then back as often as
    needed, then the press: forward swipes only (the second kind of choice, straight to the wanted
    item) and forward then back (the first kind, to the end and back) are both accepted.
- **Undoing it.** `unfold_scan {step: b}` takes `scan_fold` off `b` and `folded_into` off every step
  folded into it, and nothing else: when nothing else changed in between, `recording.json` is byte
  for byte what it was before the fold but for `updated_at_unix_ms`, which every write sets, and
  the package `record stop` generates is the one it generated before the fold, but for its
  generation time. A step that holds no fold is `not_folded` (the details' `folded_into` names the
  press step when the step named is a folded swipe). #463 S2-9a: a scrolling select on the press
  step reads the fold ("A scrolling choice: reading the list to its end"); `unfold_scan` is refused
  while that select stands (`scan_selected`, nothing written): `clear_select` first.
- **A fold without a scrolling select is listed, not generated.** `record ready` lists the press
  step with the item `scan_without_select` (code `record_scan_invalid`), and `record stop` and its
  dry run refuse it among their pre-checks, in the one function both use, with `scan_problem:
  scan_not_selected`, `details.missing_total` and `details.hint: "record ready"`; nothing is
  written. Declare the scrolling select on the press step (#463 S2-9a, below), or undo the fold to
  make the package without it. A fold that a scrolling select reads is generated, and is no item.
- **The readers of the step table.** `record status`: a folded step's row carries `folded_into`
  and `artifact_step: null`, the press step's row `scan_fold`. `record review`: a folded step is no
  step of the answer, and `--step` naming one is `step_in_fold`; the press step's sheet lists its
  folded swipes in order (`folded[{step, direction, before, press, after}]`, each `before` and
  `after` a frame as a step's own, with its preview named by the swipe's serial number), so that
  the agent sees the screens of the list: the first screen (the first swipe's `before`), and the
  screen after each forward swipe and after each swipe back. `record frames --step` lists the
  frames around a folded swipe's press as around any step's, with `artifact_step: null`. `record
  ready` and the generator's survey leave folded steps out (no page, no operation, no case: a
  folded recording runs no self-check, `scan_without_select`). The archive's material
  ("Archiving") keeps a folded swipe as recorded: its press is a press of the material.
- **Acting on a step of a fold.** `drop_step`, `restore_step`, `reopen_step`, `close_step` and
  `to_transition` naming a folded swipe or the press step that holds the fold, marks, a page, a
  click, a transition or (the train of 0.12.70) a key on a folded swipe (`record mark --step`), and
  an optional step inserted after a folded swipe after the stop (`optional_after`) are refused
  `step_in_fold` (the details' `fold_step` names the press step): undo the fold first. A press step
  that holds a fold takes marks, a choice and a select as any press step, but (the train of 0.12.70)
  no key: `record_key_invalid` with `holds_fold`, or `holds_choice` once a select reads the fold
  ("Key steps"); and the drop of a press before the fold compares
  the next step's screen as the run meets it, the screen before the first folded swipe ("Steps,
  frames and remediation").

### A scrolling choice: reading the list to its end

#463 S2-9a (since 0.12.70, [v012-register.md](v012-register.md) §1.457; the owner's rule on board
#463 that a scrolling choice has two kinds, and that a list whose content is not known is scrolled
to its end; the rules here are the coordinator's). Stage one recorded the demonstration as it was
played: swipes forward to the list's end, swipes back to the wanted row, the press on it; S2-8'
folded the swipes into the press step ("Folding swipes into a scrolling search"). The press step's
select then declares the choice over the list read across those screens, and `record stop`
generates it as a select over a scan ([selection-graph.md](selection-graph.md), "Select over a
scan"; [linear-steps.md](linear-steps.md), "Select steps"). This is the first kind; the second
(straight to a known item) is #463 S2-9b's ("A scrolling choice: straight to the wanted item").

```json
{"schema_version":"actingcommand.lab-record-mark.v1","step":7,
 "select":{
   "rows":{"row":{"x":2,"y":24,"width":40,"height":8},"anchor":{"x":4,"y":24,"width":8,"height":6},
           "name":{"x":18,"y":24,"width":16,"height":6}},
   "scan":{"list":{"x":0,"y":20,"width":128,"height":80},"start":{"x":60,"y":20,"width":16,"height":4},
           "end":{"x":60,"y":84,"width":16,"height":6},"stop":"end"},
   "read":{"languages":["en"],"timeout_ms":1000,"minimum_confidence_milli":800,
           "model_ref":"model","model_sha256":"<64 hex>"},
   "names":[{"id":"item_a","aliases":["Item A"]},{"id":"item_b","aliases":["Item B"]}],
   "match":{"max_distance":1,"minimum_margin":1},
   "wanted":{"name":"list_item","default":"item_b"}}}
```

- **The request** (request form only, as every select): on a press step that holds a fold, `rows`
  and `scan` in place of `slots`, beside the members a select has ("Selecting in a list": `read`,
  `names`, `match`, `wanted`, `pressed`, `on_empty_key`). `rows {row, anchor, name, click?}`: one
  row of the list as its first screen shows it, the anchor that repeats in every row, the region a
  row's name is read in and the box a tap is drawn in (absent: the row). `scan {list, start, end?,
  stop, numbers?}`: the list's area, the start mark, the end mark, the kind of the choice (`stop`,
  required: `"end"`, the list read to its end and then chosen, or, #463 S2-9b, `"wanted"`, below;
  another value does not decode, `validation_failed`), and numbers given in place of the measured ones
  (below). Every region is the agent's; no tool proposes one, a choice or a value. The select is
  declared, declared again and taken off (`clear_select`) as any select, on the active or the
  stopped recording ("Marking after stop"), and keeps a select step's rules.
- **Tall rows: a tracking area and a signature region** (LAB-SCAN-GEOM, request form only).
  `scan.track`, a rectangle around the list inside the frame, is the area the scan tracks its rows
  in (`track.area`) and the anchor is searched in (absent: the list); `rows.signature`, a part of
  the row, is the region each row's signature is taken from (`track.signature.rect`, its grid by
  that region's shape; absent: the row). Where a screen shows one whole row of the list, give a
  track that holds the rows above and below it, and a signature on the part of the row that looks
  the same on every screen, so that neighbouring screens share a tracked row. Every row the track
  holds is read only where the list shows it whole: one it holds above the list on the first
  screen, or below it on the last, is never read, and the offline entry fails
  `selection_scan_position_unread`. A request without them is generated byte for byte as before;
  a recording with them is read by no earlier Lab. A paged choice (`stop: "seek"`) takes neither
  (`validation_failed`).
- **Refusals of the request**, `record_select_invalid` (exit 3), nothing written, each its
  `select_problem`: `scan_without_fold` (the step holds no fold), `rows_with_slots`,
  `confirm_with_rows` (the kernel confirms a scrolled choice itself, on a fresh frame after its
  return to the chosen row), `scan_stop_missing`, `scan_region_outside_frame` (a region outside the
  frame, the track too), `scan_region_outside_list` (the row outside the list),
  `scan_region_outside_row` (the anchor, the name region, the click box or the signature region
  outside the row; a track that does not hold the list is the kernel's admission of the probe,
  `kernel_refused` with `track_area=outside` in `details.detail`), `scan_number_not_measured` (a
  number the demonstration does not hold what it is measured from, a swipe recorded without its after
  loop's record, and the request does not give it; `details.number`). `rows` without `scan` or the
  other way round, a rectangle without width or height, a number `numbers` does not know or a given
  0 are the Lab's own reading, `validation_failed` (exit 2). #463 SEL-2L-rows: the `read` may
  declare `blocks` and `line_merge`, which the request no longer refuses beside `rows` ("Reading
  names by detecting blocks").
- **Where each image comes from.** The screens are the fold's, in order: the first screen (the
  first folded swipe's screen before it), then the screen after each swipe, forward or back. The
  row, its anchor, its name and the start mark are taken from the first screen; the end mark from
  the last screen after a forward swipe. A fold with no swipe back, whose last forward screen is the
  press step's screen, is the same case. The package's templates are those regions cut from those
  screens (the anchor searched in the list, the start and end marks each at its own region, unmoved,
  so that each passes only where the list stands at that end); the name is an OCR target at the
  first screen's name region, which the layout moves to every row's anchor. The start and the end
  mark may lie anywhere in the frame: they are checks, not rows (a header above the list, a footer
  below it). **An end mark cut from a screen that is not the list's true end cannot be told
  offline: the package then ends its coverage early and takes later names as not in the list; cut
  the end mark from the list's true last screen.** A swipe recorded without its screens (`do
  --capture --record` stores no screen after it) leaves the select a screen it cannot read: the
  mark is refused `record_step_frame_missing` (`details.step`, the press step). A list that fits
  on one screen has no swipe to fold and takes the fixed-slot select ("Selecting in a list").
- **The numbers** the Lab writes from those regions and from the demonstration (`b` and `e` the
  list's and the row's extents along the fold's axis, `V` the first screen and the screens after a
  forward swipe), each kept in the select with its label (`origin`; fix round 1, the coordinator's
  ruling: `measured`, read off the agent's regions or the demonstration; `default`, a constant of
  the generator, named in the table; `derived`, the table's formula over measured numbers;
  `given`, the request's) and what it comes from (`from`), and listed so in `record review`. The
  package's advance and reposition are a drag between one-pixel boxes at the first forward swipe's
  two points, whatever the other forward swipes measured.

| Number | Label | From | The constant or the formula |
|---|---|---|---|
| `advance_min_content_step_px` | default | `generator` | 1 |
| `advance_max_content_step_px` | derived | `overlap_window` | #482 SC: the kernel's window of the step over the numbers the select takes, `b − e − ⌈m / c⌉ × P − t` (`P` the spacing's gap along the axis, `c` its columns, `m` the overlapping rows, `t` the tolerance); before the screens are read, `b − e`. LAB-SCAN-GEOM: `b` there the tracking area's extent (`scan.track`, else the list), the result at most `b − e` of the list, which admission holds the step to |
| `advance_duration_ms` | measured | `first_forward_swipe` | that swipe's duration |
| `reposition_max_content_step_px` | derived | `list_and_row` | `b − e` |
| `settle_interval_ms` | measured | `first_forward_swipe` | that swipe's after loop's interval |
| `settle_timeout_ms` | derived | `fold_swipes` | twice the longest time a swipe's screen was captured after it, plus the interval |
| `position_tolerance_px` | derived | `row` | `max(2, e / 10)` |
| `edge_margin_px` | derived | `row` | the tolerance |
| `signature_columns`, `signature_rows` | derived | `row` | the row (`rows.signature` where given) in as many square cells as its shape gives (at most 8) along its long side, one across |
| `signature_max_distance_milli` | default | `frame_change_bound` | the Runtime's frame-change bound, 1500 |
| `min_overlap_instances` | default | `generator` | 1 (every pair of rows matches by the name read) |
| `spacing_columns` | measured | `screens` | the most rows across the axis at one place on a screen |
| `spacing_max_axis_gap_px` | derived | `screens` | the largest gap along the axis between two rows of a screen, and the first screen's first row from the list's leading edge, plus the tolerance; LAB-SCAN-GEOM: over every row the scan tracks (whole in the tracking area), as the kernel's spacing check reads them |
| `spacing_max_trailing_gap_px` | derived | `screens` | the last row of the last screen after a forward swipe from the list's trailing edge, plus the tolerance (#463 S2-9b, a scan without an end: `b`, from `list_and_row`) |
| `spacing_max_cross_lead_px`, `spacing_max_cross_gap_px` | derived | `screens` | the rows' lead and gap across the axis, plus the tolerance |
| `max_instances` | derived | `screens` | the most anchors on a screen plus 2, at most 64 (a scan without an end: `(b / e + 2)` in each column and no fewer, from `list_and_row`) |
| `max_viewports` | derived | `fold_swipes` | `2V`, at least 2, at most 128 (a scan without an end: `2V + 2`) |
| `max_reposition_viewports` | derived | `fold_swipes` | `2V`, at most 128 |
| `max_ms` | derived | `scan_moves` | the viewports and the return viewports and one more, each an advance and its settle, plus one screen's reads of every anchor |
| `anchor_threshold_milli` | given | `recording_defaults` | LAB-SCAN-GEOM: listed, last, only where `scan.numbers` gives it (its `measured` the recording's default template threshold, which the anchor takes otherwise), and only then written as the anchor template's `threshold` |

- **A number given** in `scan.numbers` (by its name, any of the table's) wins: it is kept with
  `origin: "given"` and the value the Lab would have written beside it (`measured`), and the
  numbers computed from it follow it. A bound only the kernel checks (a window beyond `b − e`, a
  declared largest step shorter than the first swipe's finger move) is the kernel's admission of
  the probe, `kernel_refused`. A scan's time above the task's is not met by the probe, which takes
  the largest budgets a package declares, but by `record stop`'s self-check `admission` of the
  package (`record_artifact_admission_failed` with the kernel's `loader_code`). **A first swipe
  longer than the kernel admits** (the finger's move along the list more than `b − e − 1`) no number
  cures: the self-test refuses it before any probe, `record_select_invalid` with
  `scan_swipe_too_long` (`details.swipe`, `displacement_px`, `most_px`, `hint`): record the scroll
  again with shorter swipes, so that neighbouring screens share at least one row (fix round 1).
  **#482 SC (since 0.12.111): one window bounds the step.** Once the screens are read, the first
  swipe's finger move plus one, the largest step written and every content step of the
  demonstration are held to the window of the step ([selection-graph.md](selection-graph.md), "The
  window of a step"), whatever `advance_max_content_step_px` is given as: a longer first swipe is
  `scan_swipe_too_long` with its `most_px`, a longer content step `scan_step_outside_window` with
  `hint`. A demonstration whose list moved between `b − e` and that window, which earlier marks
  took, is refused now: drag a little less each time. A select marked before keeps its numbers, and
  `record stop` generates it as before.
- **The self-test at mark time**, on probe packages the kernel admits (`kernel_refused` with
  `details.loader_code` otherwise), refusals of `record_mark_rejected` (`{id: "select", reason,
  frame_id, …}`): every screen of the demonstration is read by the kernel's dry run of the step,
  each row the anchor finds there that lies in the list reads a known name (`select_name_unread`,
  `self_test_error` with the kernel's failure, `scan_rows_not_found` when the first screen shows no
  row); the start mark passes on the first screen and on no later forward screen
  (`scan_start_mark_missing`, `scan_start_mark_repeated`); the end mark passes on the last screen
  after a forward swipe (`scan_end_mark_missing`) and on no forward screen before it: the kernel's
  end check is its template passing, and the kernel ends its coverage on the first screen where it
  passes, so a mark that passes earlier and then not is `scan_end_mark_lost`, and one that passes
  earlier and on every later screen `scan_end_mark_early` (fix round 1; both with the frame it
  first fails or passes on, and `passed_on` or `last_frame_id`); on the step's own frames the
  pressed name selects a row whose click box holds the recorded press (`select_pressed_absent`,
  `select_press_mismatch`), which becomes the step's click box; the content step of each forward
  swipe, measured by the kernel's offline entry in the widest window `[1, b − e]`, lies in the
  window declared (`scan_step_outside_window`, `details.content_step_px` and `window`); the
  kernel's offline entry (`dry_run_scan_decide`, called, never copied) over the first screen and
  the screens after a forward swipe, each fed twice as a forward run captures it, with the
  package's variables at their defaults and the pressed name's constant policy, covers the list
  completely (`scan_coverage_incomplete`), reads every position (`scan_position_unread`) and decides
  the pressed name (`scan_decision_mismatch`); once more with the first name of `names` no screen
  shows, it decides empty over complete coverage (`scan_absent_not_empty`; not run when every name
  is on a screen). LAB-SCAN-GEOM: where the offline entry fails, `self_test_error`'s `failure`
  holds the kernel's `code`, `detail` and the `values` of its outcome (an alignment's `stage`,
  `viewport_index`, `scan_alignment_failure`, `count` and `limit_count`, a spacing check's
  `scan_spacing_failure` and `gap_px`, …); `frame_id` is the screen of that `viewport_index` and
  `swipe` the swipe it follows, and `too_few_matches` adds `hint`: neighbouring screens share no
  tracked row, so swipe less, or give a larger `scan.track` and a smaller `rows.signature`.
  `record stop`'s self-check `selects` answers the same. Without an OCR model a scrolling select
  is refused `lab_ocr_unavailable`: its numbers are measured on the names read.
  **`recording.json`** keeps the select's `scan {axis,
  advance_from, advance_to, screens[{frame, step, role, regions, names, content_offset_px?}],
  numbers[{name, value, origin, from, measured?}], outcome?{coverage, positions, pressed, steps,
  absent?}}`, `record mark` answers it, and `record status` shows it with the select.
- **The end of the list not recorded.** A select without `end` stands (the self-test reads its
  screens and its press, and runs no offline entry); `record ready` lists the press step with
  `scan_end_not_recorded` (code `record_scan_invalid`), and `record stop` and its dry run refuse it
  among their pre-checks with `scan_problem: end_not_recorded`: the demonstration never reached
  the list's end. Record the business again and scroll to the end once.
- **What `record stop` generates** for a scrolling select on step i (page `step_ii`): the select
  step's operation `step_ii_select`, its `select` R1's (the layout, the policy document, `on_empty`)
  with `scan` whole as the declaration requires it (`identity_feature: "name"`, `axis`, `advance`
  and `reposition` the drag above, `settle`, `track` with the list as its area and the row as its
  signature, `start {check: "select/step_ii/start", rewind: true}`, `end {check:
  "select/step_ii/end"}`, `bounds`; no `early_stop`, no `confirm`); the layout `layout/step_ii`,
  `repeated_anchor`, its anchor `select/step_ii/anchor`, `max_instances`, `order` along the axis,
  `instance_rect`, `click` and the name's `offset` relative to the anchor on the first screen, the
  list as its `readable_band`, the one identity feature `name` over `names` (#463 SEL-2L-rows: and,
  last, `shared_ocr` over the list when the `read` declares `blocks`, "Reading names by detecting
  blocks"); `ocr_targets[]`
  `select/step_ii/name`; `verify_templates[]` `select/step_ii/anchor`, `…/start`, `…/end`, their
  assets under `assets/select/`; the policy document, `variables` and the `on_empty` mapping as a
  fixed-slot select generates them (unchanged: R1 generates `on_empty` for every select, its key
  the request's `on_empty_key` or `<task_id>_not_found`, so that a name the list does not hold is
  the run's normal end). The default task timeout adds the scan's `max_ms`. The same recording
  generates the same bytes again.
- **The self-checks** (the one function `record ready` and `record stop` share, "Self-checks"):
  admission; in `first_decision`, a scrolling select at step 1 is the kernel's offline entry over
  its forward screens with the package's variables at their defaults, which must cover the list
  and read every position: `{status: "would_select", operation_label, name, position, frames}` or
  `{status: "would_end_empty", …}`; in `selects`, the step's own frames as a fixed-slot select's,
  every screen of the demonstration read by the kernel's dry run of the package (another page of
  the package passing there is the kernel's `select_page_mismatch`, `self_test_error`, as on any
  frame of a select step; a row's name unread is `select_name_unread` about the target
  `select/step_ii/name`), and the offline entry for the pressed name and for a name no screen shows,
  as at mark time; each failure `record_step_self_mismatch` with its `reason`; `lab.selects[]` adds
  `scan {screens, coverage, positions, pressed, steps, absent?}` (#463 PRIV-SCAN: of which a public
  recording's provenance records `coverage`, `pressed` without its `position` and `absent` without
  its `name` alone, "What a public recording records of a select"). The regression case of the step
  is made on its first screen, where a run meets its page; the other screens are judged by the
  offline entry, not by cases (one case per step, as for every step).
- **The readers.** `record review`'s sheet of the step adds `scan {rows, scan, screens, numbers,
  outcome?}`: the screens in order with the regions taken from each and the names read on each,
  every number with its origin, the offline entry's decision; its `folded` lists the swipes with
  their screens and previews (S2-8'). `unfold_scan` is refused while the select stands
  (`scan_selected`); `clear_select` takes the select off and leaves the fold, which `record ready`
  lists again (`scan_without_select`).
- **What cannot be judged offline**, for the trial on the device: the list's inertia and how long
  it takes to settle after a drag; a list opened in its middle (the rewind toward the start mark);
  the drag's real displacement against the declared window; the return to the chosen row and its
  confirmation on a fresh frame; a list that loads more rows while it scrolls.

### A scrolling choice: straight to the wanted item

#463 S2-9b (since 0.12.70, [v012-register.md](v012-register.md) §1.458; the owner's rule on board
#463 that a scrolling choice has two kinds, and her ruling there, option A of question 221, that a
package of the second kind may carry no end mark: found, it presses; when the list stops moving
and the wanted item was not found, the run fails with a named reason; the rules here are the
coordinator's). When the wanted item is known, stage one swipes forward until its row shows and
presses it: the list's end may never be on a recorded screen. The press step's select states it
with `scan.stop: "wanted"`; everything else of the request is the first kind's ("A scrolling
choice: reading the list to its end": `rows`, the list, the start mark, every region the agent's,
the numbers the Lab measures, listed and given in their place).

- **The end mark is optional.** Given (the demonstration reached the list's end once), the package
  declares it and the step runs as the kernel runs a scan with an end and an early stop. Left out,
  the package declares none ([selection-graph.md](selection-graph.md), "Select over a scan", "A scan
  without an end"), and `record ready` lists no `scan_end_not_recorded` for it.
- **What `record stop` generates**: the first kind's select step, its scan with `early_stop:
  "upper_bound"` after `bounds` (it stops on the screen where the wanted item first shows); with an
  end mark, `end` and R1's `on_empty` and its mapping; without one, no `end`, no `on_empty` and no
  mapping of its key. **Such a package cannot end normally where the wanted item is not found: it
  fails there with the kernel's `selection_scan_early_stop_unreached`, so an ending for "not in the
  list" (`on_empty_key`) beside a scan without an end mark is refused at the mark**
  (`record_select_invalid`, `select_problem: on_empty_without_end`, exit 3, nothing written), and
  the rules of the `on_empty` key
  (`on_empty_key_reserved`, `on_empty_key_taken`, `on_empty_key_of_ending`) do not apply to such a
  select. **Where the wanted item may be absent on some days, record the list's end once and
  declare the end mark: the run then ends normally with the `on_empty` key; the form without an end
  mark is for an item that is always in the list** (its failure is a package-logic failure to the
  scheduling policy and the default recovery ladder, [selection-graph.md](selection-graph.md)).
- **The numbers**, taken as the first kind's (a given one wins, `origin: "given"`), but for a scan
  without an end mark, whose demonstration stops at the wanted row and not at the list's end. A
  number is labelled by what it is (`origin`; the coordinator's ruling after S2-9a's review):
  `measured`, read off the agent's regions or the demonstration; `default`, a constant of the
  generator; `derived`, a stated formula over measured numbers; `given` (the first kind's table). The
  numbers the first kind derives from the screens up to the list's end are derived here by other
  formulas, from what the screens up to the wanted row show (`b` and `e`
  the list's and the row's extents along the axis, `V` the first screen and the screens after a
  forward swipe, up to the wanted row): the trailing gap `b` (`list_and_row`; the kernel checks it
  only on the screen where an end check passes, which such a scan never reaches); the most anchors
  `(b / e + 2)` in each column (as many rows as the list holds whole and the two its edges cut,
  since rows not shown may be shorter), and no fewer than a screen showed plus 2, at most 64
  (`list_and_row`); the viewports `2V + 2`, at most 128 (`fold_swipes`): the kernel tells that the
  list stopped moving only on two more screens than its last new one, so the bound allows for them
  beyond a list twice as long as the demonstration showed (a longer list without the item fails
  `selection_scan_bounds_exceeded`; give `max_viewports` for it); the return viewports `2V`
  (`fold_swipes`), and the scan's time from those (`scan_moves`). With an end mark the
  demonstration reached the list's end, and the numbers are the first kind's. The smallest content
  step `m` is at most `2t + 1`, `t` the position tolerance (the Lab writes `m` 1 and `t` at least
  2, so only a given number can break it): where the list stops, the kernel reaches the
  failure of a scan without an end when the last displacement is at most `t` or at least `m − t`
  and the alignment's failure in between, so the self-test refuses a given `m` above `2t + 1`
  (`record_mark_rejected`, `scan_min_step_too_large` with `min_content_step_px`,
  `position_tolerance_px` and `most`). Both numbers are listed in `record review` with the others.
- **The self-test at mark time** is the first kind's, but the kernel's offline entry over the first
  screen and the screens after a forward swipe, with the package's variables at their defaults
  (and the pressed name's constant policy when it is not the default), must stop early on the
  pressed name: coverage `early_stopped` (with an end mark, `complete` too, where the end check
  passes on the wanted item's screen; the kernel checks the end first on each screen), every
  position read, the pressed name decided (`scan_coverage_incomplete`, `scan_position_unread`,
  `scan_decision_mismatch`). No screen needs to show an end mark. With an end mark the run for a
  name no screen shows is made as for the first kind (`scan_absent_not_empty`). **Without one it is
  not made: such a scan judges an absent item only where the list stops moving, on screens beyond
  the demonstration, which no recording holds and no offline entry can be fed; on the device it is
  the kernel's `selection_scan_early_stop_unreached`.**
- **The self-checks** (`first_decision`, `selects`) run the same: the pressed name's run stops early;
  without an end mark no absent name is run, and the wanted default is a name read on the first
  screen or on one after a forward swipe, else `selects` fails `record_step_self_mismatch` with the
  reason `scan_default_not_shown` (`details.default`): a run with the package's default values
  could find it only beyond the recorded screens (#463 SEL-F: of a select that fixes its item, the
  first fixed name, `details.default` too). `record ready` lists it (`what: "selects"`) and
  `record stop` refuses it. `lab.selects[]` carries `on_empty_key: null` for a select without an end
  mark, and its `scan` no `absent`.
- **The readers.** `record review`'s `scan` adds `when_absent {kind, end_declared, run,
  outcome_key?, fails_with?}`: the kind (`scan.stop`), whether an end mark is declared, and what a
  run does when the wanted item is in no row: `ends_normally` with `outcome_key` (an end mark
  declared, either kind), or `fails` with `fails_with: "selection_scan_early_stop_unreached"` (the
  second kind without one). Absent for the first kind without an end mark, which makes no package.
- **The package format.** A package whose scan declares no `end` needs the `package` revision 18
  ([component-interfaces.md](component-interfaces.md), row 18): `standard-pack build` counts it
  ([resource-verify.md](resource-verify.md), "The `package` revision"); `record stop` writes no
  `interfaces.json`. A package with an end mark keeps its revision.
- **What cannot be judged offline**, for the trial on the device: the first kind's list, and a list
  without the wanted item, which only the device shows stopping.

### A paged choice: straight to the wanted page

Workflow #500 SEEK-REC (since 0.12.113; the recording's half of #500 SEEK,
[selection-graph.md](selection-graph.md), "A scan that seeks its page"). A list of pages turned by
two page controls (a next and a previous button), each page showing its own mark at one place and
a few rows, is recorded as it is played: the list on its first page (a list that opens on the page
last shown is set to its first page before the recording), a tap on the forward control to each
next page up to the last, taps on the back control to the wanted page, the press on the wanted row.

```json
{"schema_version":"actingcommand.lab-record-mark.v1","step_action":{"kind":"fold_scan","step":9,"first":3,
 "pages":{"forward":{"x":1180,"y":330,"width":60,"height":60},"back":{"x":40,"y":330,"width":60,"height":60},
          "axis":"vertical"}}}
```

- **The fold.** `fold_scan` with `pages {forward, back, axis}` (request form only) folds the taps
  from `first` to `step - 1` as a fold of swipes is folded ("Folding swipes into a scrolling
  search", its range and loss rules alike), each tap told forward or back by the box its point lies
  in; `axis` is the axis the rows run along on each page. The fold keeps the two boxes
  (`scan_fold.pages`; absent on a fold of swipes). Refused, `record_scan_invalid`: a tap in neither
  box (`tap_outside_controls`), a first tap on the back control (`back_before_forward`), a forward
  tap after a back one (`move_after_back`), a step between that is no executed tap
  (`fold_range_invalid`); two boxes that overlap, lie outside the frame or have no size, or `pages`
  beside another step action, `validation_failed`.
- **The select.** The press step's select gives `rows` and `scan {list, start, stop: "seek",
  numbers?}`, `start` the region of the page mark (at the same place on every page), `wanted` its
  `name` alone and `pressed`, the demonstrated name; a rule gives the variable's value. Refused,
  `record_select_invalid`: `stop_not_of_fold` (seek on a fold of swipes, end or wanted on a fold of
  taps), `end_with_seek`, `wanted_value_with_seek` (a default or fixed names), `on_empty_with_seek`,
  `seek_pressed_missing`; a number of a scrolling select's advance, or a threshold above 1000, is
  `validation_failed`.
- **What the self-test reads** (`record_mark_rejected` reasons, and `record_step_self_mismatch` in
  `record stop`'s `selects`): each page's names are those its first screen reads (the first screen,
  then the one after each forward tap); a name read on two pages (`seek_name_on_two_pages`, the
  name and both pages), a name of `names` no page shows (`seek_name_on_no_page`), a page shown again
  after a tap back, or the offline entry's run to it, that does not read exactly its names
  (`seek_member_unread`, `missing` and `other`), a page without rows (`scan_rows_not_found`) are
  refused. Every page's mark is scored on every screen: the page marks' threshold `T` must lie the
  margin `M` = 30 thousandths above every other page's score and below every page's own
  (`seek_page_marks_alike`, the two pages named, or `seek_page_mark_unmatched`). Then the kernel's
  offline entry (`dry_run_scan_decide`) runs from the first page to each page with its first name
  as the rule's value, and from the last page back over the screens after the back taps with the
  pressed name: each stops early on its page, reads every position and decides that name
  (`scan_coverage_incomplete`, `scan_position_unread`, `scan_decision_mismatch`). `scan.pages`
  keeps the boxes, `members`, `marks {closest, own}` and `runs`; each screen its `page`.
- **The numbers** (`b`, `e` the list's and the row's extents along the axis, `c` the list's across
  it, `N` the pages): `reposition_max_content_step_px` `b − e`; `settle_interval_ms` the first
  forward tap's after loop's (`first_forward_tap`), `settle_timeout_ms` twice the longest wait plus
  it (`fold_taps`); tolerance, margin, signature as a scrolling select's; `spacing_columns` 1, the
  gaps along the axis and the trailing gap `b`, across it `c` (`list_and_row`: the scan reads one
  page, whose rows the self-test proves read whole); `max_instances` the most anchors on a page's
  screen plus 2; `max_viewports` 2; `max_reposition_viewports` `2 (N − 1)`, 1 to 128 (`pages`);
  `max_ms` as a scrolling select's with a tap's own time 0; `page_step_px` `b`;
  `anchor_threshold_milli` the recording's default template threshold (`recording_defaults`);
  `page_mark_threshold_milli` that default or the closest other page's score plus `M`, at most
  1000 (`page_marks`). Each may be given in `scan.numbers`; one not measured is
  `scan_number_not_measured` with its name.
- **What `record stop` generates**: the scan with `advance` and `reposition` of `kind: "rect"`
  (`rect` the forward box, `back_rect` the back box), the advance's `page_order {checks, page_step_px,
  seek {variable, members}}`, the checks `select/step_ii/page_kk` cut from each page's first screen
  at `start` with the page marks' threshold, `start {check: page_00, rewind: true}` and `end
  {check}` the last page's; the anchor's template with its threshold; no `early_stop`, no
  `on_empty` and no mapping of one (a value its page does not show fails the run,
  `selection_not_selected`); the variable `ordered` with `min_count` and `max_count` 1 and
  `given_by: "rule"`, no default. A package of it needs `package` 37 (the seek). The self-checks run
  the offline entry as at mark time; `first_decision` of one at step 1 runs it along the
  demonstrated way with the pressed name as the value, and the offline simulation of a package with
  one is handed the pressed name as each such variable's value. A recording without a fold of page
  taps is generated byte for byte as before.

### Endings

#463 R2 (since 0.12.61, [v012-register.md](v012-register.md) §1.384; the owner's requirement on
board #463 that the business is done with its last press, that every declared ending is a normal
end and that a rare ending can be added later without recording again; the coordinator's rulings 4
and 5 on the design of board #463 and the rulings of its work order). A business may end otherwise
after its last press (too little balance, nothing to collect). A stopped recording takes such a
screen as an **ending**, from a frame and without recording again, and `record stop` generates it as
an ending page of the `linear_steps` task ([linear-steps.md](linear-steps.md), "Endings"): a run
whose last press reaches that screen finishes Completed on it, keyed by the ending's key, and its
pause written for that screen (Workflow #463 U1) lifts once the package that holds the ending is in
place.

```json
{"schema_version":"actingcommand.lab-record-mark.v1",
 "ending":{"frame":"D:\\frames\\short.png","samples":[],"page":"short",
           "outcome_key":"daily_open_short",
           "add":[{"id":"ui/short_dialog","family":"template","region":{"x":480,"y":260,"width":320,"height":48}}],
           "reuse":[]}}
```
```json
{"schema_version":"actingcommand.lab-record-mark.v1","remove_ending":"daily_open_short"}
```

- **The members.** `frame`, the ending's screen, a PNG file on the caller's machine (required);
  `samples`, more frames of it; `page`, the name of its page (the grammar of a step's `--page`,
  `validation_failed` otherwise); `outcome_key`, the key of the run's end on it (required,
  `^[a-z0-9][a-z0-9_]{0,127}$`); `add`, its marks, of every family, made from its frame as a step's
  are; `reuse`, marks of steps its page requires too. The command form is `record mark --ending
  --frame <png> --outcome-key <key> [--sample <png>]… [--page <name>] [--template …]… [--color …]…
  [--reuse <id>]…`: `--ending` makes these flags the ending's; `record mark --remove-ending <key>`
  gives an ending up. The MCP tool `ac_record_mark` takes the request form and hands it to this
  command unchanged, so the two faces answer the same.
- **Alone.** An ending is no step and changes none: its request names nothing else, no step, no
  frame, mark or click of a step, no step operation (`with_other_change`, `details.members` naming
  them); nothing of it is cut away.
- **Its frames** are stored as a step's are, content-addressed in the recording's `frames/` with the
  next `frame_id`, and have the recording's size: fix 1, a frame given at a pure scale of it is
  converted to it first ("Where the frame comes from", below), and any other size is
  `record_frame_size_mismatch`. The caller's path is written nowhere: `recording.json` names the
  stored copy, the package and its provenance the frame's sha256.
- **Its marks** are self-tested on its frames, the primary one and the samples, as any mark is
  (`record_mark_rejected` when one fails, nothing written). Its own marks share the recording's ids
  and asset names (`record_mark_id_conflict`, `record_asset_name_conflict`); a step's mark it reuses
  is in use (`record_mark_in_use` for a `remove` of it). Its marks carry `step` 0, the number of no
  step.
- **`recording.json`** keeps `endings[{outcome_key, page, frames, marks, reused, marked_at_unix_ms,
  initiator}]` in the order they were taken, absent without one. Taking or giving up an ending sets
  `amended_at_unix_ms`, and the next `record stop` generates the package again (`regenerated`).
  `remove_ending` takes the ending out of the list (its stored files stay, as every stored file
  does), so that the next `record stop` generates the package it generated before.
- **What `record stop` generates** ("Pages and documents"): the page `ending_kk` or
  `ending_kk_<page>` whose rule requires the ending's marks, its marks' targets, and its
  `scheduling_outcome` mapping `{outcome_key, "no_designated_effect", [its page]}` after the usual
  ending's and the select steps'; then self-check item 9 ("Self-checks"). `record stop` writes no
  `package` revision; a `linear_steps` task with an ending page needs `package` 15
  ([component-interfaces.md](component-interfaces.md), row 15), and an earlier Runtime refuses it
  at admission (`contained_task_linear_invalid`, `reason=terminal_page`).

`record_ending_invalid` (exit 3, `details{outcome_key, ending_problem, outcome}`) refuses the
command and nothing is written; the key rules are checked again when `record stop` generates the
package, and `ocr_alone_unchecked` is `record stop`'s alone:

| `ending_problem` | when |
|---|---|
| `recording_active` | the recording is active: an ending is taken, or given up, after `record stop`, which records the usual ending first |
| `with_other_change` | the request names a member of a step beside `ending` or `remove_ending`, or both of these (`details.members`) |
| `key_invalid` | the outcome key breaks `^[a-z0-9][a-z0-9_]{0,127}$` |
| `key_reserved` | the outcome key is `<task_id>_done`, the key of the run's usual end |
| `key_of_select` | the outcome key is a select step's `on_empty` key (fix 1: a select declared after the ending with its key is refused where it is declared, `record_select_invalid` with `on_empty_key_of_ending`; `record stop` checks the key again) |
| `key_exists` | another ending of the recording has the outcome key |
| `key_unknown` | `remove_ending` names a key no ending has (`details.endings`, the keys there are) |
| `page_exists` | another ending of the recording has the page name |
| `no_marks` | the ending adds and reuses no mark |
| `ocr_alone_unchecked` | fix 1, `record stop`'s self-check item 9: the ending's page rests on OCR marks alone (every mark it requires is an OCR mark or a value test, or a check whose members all are) and the Lab has no OCR model, so whether it passes on a screen the run may show instead could not be checked (`details{page, against, frames, step \| other_outcome_key}`, the first such screen); an ending that passed there would turn a failure into a silent success |

**Where the frame comes from.** A run that met a screen its package never recorded ends with
`contained_task_linear_unrecorded_screen` ([linear-steps.md](linear-steps.md), "A screen the
package never recorded"); its `artifact_id` names the frame of the run's `Failure` pin, the closing
decision's last frame. That id is no material ref: `run evidence <request_id>` (actinglab,
MCP `ac_run_evidence`) lists the run's frames as material refs
`<seq>:<event_id>:<artifact_id>`, the run's last one as `final.frame_ref`, and the ref whose last
part is the failure's `artifact_id` is the frame; `material <ref> --out <dir>` (actinglab) writes
it whole as `<dir>/<sha256>.png`, the file `--frame` takes (MCP `ac_material` with `mode: export`
writes the same file into the server's materials folder). Take it in time: a pinned frame nobody
confirmed as read is removed once `frame_retention_evidence_max_age_days` (a top-level key, 15 by
default) have passed since its ingestion, and one confirmed as read (`evidence mark-seen`) at
the next pass ([ledger-store.md](ledger-store.md), the evidence-frame rule of the frame cleaner).

The pinned frame is the device's own capture: on an instance whose resolution differs from the one
the recording was made at, it has another size. Fix 1 (the coordinator's ruling): the Lab converts
it itself, as the Runtime converts every frame before it recognises anything
([display-adapter.md](display-adapter.md), section 8). When the display adapter's map of the frame
onto the recording's size is a pure scale (the recording's ratio, larger, neither cropped nor
turned; the map built without a display declaration, as the Lab's dry runs map), the frame is
resampled once to the recording's size with the REC-5 primitive (area average): the two calls the
kernel's frame gate makes (`DisplayMap::build`, `resample_pixels`), called, never copied. The
converted frame is the ending's frame, stored, hashed and self-tested as such; its entry in
`recording.json` and in the answer keeps `scaled_from: {width, height}`, the size it was given at.
The marks' regions are in the recording's pixels, on the converted frame the answer's `frame.path`
names. Any other size is refused as before (`record_frame_size_mismatch`, `details{expected,
actual}`): take the frame on an instance whose resolution is the recording's or a pure scale of
it. Give the file `material` wrote as it is: a frame scaled by another program cannot be told from
a pinned one, and a run would compare it with a frame the Runtime scaled its own way.

**What the kernel's admission asks of an ending** ([linear-steps.md](linear-steps.md), "Endings"):
none of its rules can refuse a generated ending page, which is a page of its own name, in one
mapping, off the path, no transition, loading or wait page, in a package whose control declares
no `store_update` (`terminal_page`, `ending_page`, `terminal_page_duplicate`,
`store_update_endings`). A key that the usual ending, a select step or another ending already has
is refused at the mark with its own word. A package with an ending is no prerequisite and no
return-home package (`contained_task_prerequisite_incompatible`, `reason=linear_endings`): that
binds a later use of the package, and `binding_requires` says so.

**Beside a select.** An ending stands after the last press and is no step; a select stands on no
last step of a stopped recording (`on_final_step`): the two never meet on one step. A select step
before the last press whose tap reaches the ending's screen ends the run on it
([linear-steps.md](linear-steps.md), "Endings"). An ending page that passes on the frames of the
step before the last press is item 9's `previous`, a select step's or not; one that passes on the
frames of an earlier select step is item 8's refusal (the run's select would not know its page
there). Fix 1: a select declared after an ending whose `on_empty` key is the ending's key is
refused where it is declared, `record_select_invalid` with `on_empty_key_of_ending` ("Selecting in
a list").

**An archived recording** takes no ending: `record mark` on it is `record_session_not_active`, as
every `record mark` of a session that is not active ("Other commands on an archived recording");
reopened, it is active (`recording_active`) until `record stop` generates its package.

**What cannot be added this way:** an ending that needs a press to close (its message is left on
the screen, and the next task's start clears it: the owner's default); a result after any press but
the last; a branch that continues the business; a pop-up after which the path goes on (#463 R4: an
optional step inserted after the stop, "Inserting an optional step after stop"); an ending that
looks like the screen before the last press, the last step or another ending on the recorded frames
(item 9).

### Forbidden marks and anchors

Workflow #390 LAB-2 (forced-compromises mapping row LAB-2, compromise L-02). A step's page may
forbid marks and may be anchored by one of its templates; a page transition only requires its
marks (`--forbid`, `--anchor` and `--no-anchor` with `--transition` are `validation_failed`).

- `--forbid <id>` (`"forbid": [...]`, repeatable) adds a mark the page must not show: an own
  mark of another effective step, as `--reuse` takes one. An id no step has is refused with
  reason `forbidden_source_missing` inside `record_mark_rejected`; a mark the page itself
  requires (an own or reused mark of the step) is `validation_failed`. #411 Lab B-9: forbidding
  a value test, or a check with one as member, is `validation_failed` (details `{mark_id,
  family}`), as the page detector refuses a value test in `forbidden` (a test that cannot read
  does not pass, which there would let the page match unseen; require the opposite comparison
  instead). `--remove <id>` takes a forbidden mark off the page again.
- On every `record mark` of the step, each forbidden mark is evaluated on every live frame of
  the step as its self-test evaluates it (a check from its members on that frame). One that
  passes on a frame refuses the batch with reason `forbidden_mark_passes` and the `frame_id`; an
  evaluation that fails is `self_test_error` (with `forbidden: true`); an OCR mark without an OCR
  model is not evaluated. The output lists them in `forbidden[{id, family, status, frames}]`,
  `status` `absent` or `not_evaluated`.
- A mark another page forbids is in use on its own step: removing it, dropping its step and
  turning its step into a transition are refused as for a reused mark.
- `--anchor <id>` (`"anchor": "<id>"`) makes an own template mark of the step the page's anchor;
  `--no-anchor` (`"clear_anchor": true`) clears it, and giving both is `validation_failed`. The
  anchor must be an own template mark the page requires: otherwise the batch is refused with
  reason `anchor_invalid` and `problem` `not_own_template` (a color, color digest, OCR, check,
  value-test or reused mark, or no mark of the step; a value test is never an anchor) or
  `not_required` (a member of an `any_of` check of the
  step). The anchor cannot be removed while it anchors the page (`record_mark_in_use`).
- A step that forbids marks or has an anchor cannot become a transition
  (`record_to_transition_invalid`, reason `page_rule`).
- `recording.json` keeps `forbidden: [ids]` and `anchor: id` on the step; `step_state` and the
  steps of `record status` show them when present.

### Drags and long presses

Workflow #390 LAB-2. A step's effect may be a drag or a long press instead of a tap:

- `--click x,y,w,h --drag-to x,y,w,h --duration-ms <ms>` (`"click": {"region", "drag_to",
  "duration_ms"}`) declares a drag that presses a point of the click rectangle, moves to a point
  of the destination rectangle and lifts there after the duration; a fast drag is a swipe.
- `--long-press x,y,w,h --duration-ms <ms>` (`"click": {"long_press": {"x", "y", "width",
  "height"}, "duration_ms"}`) declares a long press in that click box, held for the duration;
  the box is the step's click rectangle (Workflow #390 lpbox, Alice's rule of 10-09 that pack
  taps use click boxes: size it to the pressed control, so that every point of it is harmless).
  A bare point `x,y` is `validation_failed`; `x,y,1,1` is the box of one pixel.
- The duration is 1..=60000 ms. A drag needs its rectangle, its destination and a duration; a
  long press its box and a duration and no `--click` rectangle; neither takes `--click-from` or
  `--click-follow`; every rectangle lies inside the frame. Anything else is `validation_failed`
  (exit 2). Guard, retry and `--replace-click` apply as to a tap.
- #411 Lab BD: `--click x,y,w,h --brake-corner x,y,w,h` (`"click": {"region",
  "brake_corner"}`) declares a single-touch drag with a vertical brake: it presses a point of
  the click rectangle, moves to a point of the corner box, holds there and brakes 100 px
  straight up before it lifts, with the Runtime's fixed timings (horizontal move 200 ms, hold
  at the corner 150 ms, brake 200 ms; 550 ms in all), so it takes no duration. Both boxes lie
  inside the frame with width and height ≥ 1, and the corner's `y` is at least 100, so that the
  brake ends inside the frame (pack containment's bound). With `--duration-ms`, `--drag-to`,
  `--long-press`, `--click-from` or `--click-follow` (or their request members) it is
  `validation_failed` (exit 2); so is a corner whose `y` is less than 100 or a box outside the
  frame. Guard, retry and `--replace-click` apply as to a tap. A Lab operation does not press it
  (see "`--record` on device commands"); the package declares it as the Runtime runs it.
- Workflow #406 T4: the request form `"click": {"region", "path_drag": {"turns",
  "min_segment_px", "duration_ms", "corner_hold_ms"}}` declares a single-touch path drag in the
  click rectangle, its box ([resource-declarations.md](resource-declarations.md), "The path
  drag"): one touch that turns `turns` times inside the box, each segment at least
  `min_segment_px` long, over `duration_ms`, holding `corner_hold_ms` at each inner corner; the
  kernel generates its path when a package run performs it. The box lies inside the frame with
  width and height ≥ 1, and the numbers within the path drag's bounds (`turns` 1..=30,
  `min_segment_px` 1..=⌊(max(width, height) − 1) / 2⌋, `duration_ms`
  `turns + 1 ..= (turns + 1) × 60000`, `corner_hold_ms` 0..=60000); it takes no `duration_ms`
  of the click, `drag_to`, `long_press`, `brake_corner`, `from` or `follow`. Anything else is
  `validation_failed` (exit 2, a conflicting member named as `argument` with `argument_problem`
  `conflicting`, numbers outside their bounds `out_of_range`). The request form is the one way to
  declare it (`record mark --request` or `--request-json`; MCP `ac_record_mark`). Guard, retry and
  `--replace-click` apply as to a tap; it lasts `duration_ms` plus `turns × corner_hold_ms` in the
  task timeout. A Lab operation does not press it, as the brake drag.
- `recording.json` records `click.gesture`: `{"kind": "drag", "to", "duration_ms"}`,
  `{"kind": "long_press", "duration_ms"}`, (#411 Lab BD) `{"kind":
  "single_touch_drag_with_vertical_brake_v1", "corner"}` or (Workflow #406 T4) `{"kind":
  "single_touch_path_drag_v1", "turns", "min_segment_px", "duration_ms", "corner_hold_ms"}`;
  `record status` shows it on the click.
- Workflow #390 lpbox: the generated `long_press` click declares the box, and the kernel holds a
  point it picks inside the box, as it taps a `rect` click (the `long_press` paragraph of
  [resource-declarations.md](resource-declarations.md)). Every generated click is a box.

### OCR in the Lab

Workflow #396 LAB-3. actinglab and the Lab load the OCR provider the Runtime uses: the
in-process `ppocr-ctc` engine over the model folders (`models\<model_ref>\`) of the vision root
that the Runtime configuration's `vision` section names (`root`, else `vision` beside the install
root), always on the CPU whatever `vision.execution_provider` says. actinglab reads, on a
single-location root (`runtime\BUILD-MANIFEST.json` two levels above it; Workflow #411 A12),
`<root>\actingd.config.json`; outside every root there is none. As in the Runtime, model files are read
and ONNX Runtime is initialised on the first OCR request. The mark
self-test, `record stop`'s first decision and cross-check, `observe`, `recognize`, `is-visible`,
`detect-page`, `current-page`, the guard target of `do`/`wait` and the `package dry-run` replay
evaluate OCR targets with it. #411 Lab B-9: value-test marks are OCR: their self-test, `record
stop`'s first decision and cross-check read their sides with the same provider. #463 R1: so is a
select: its self-test, `record stop`'s first decision and self-check item 8 read the slots' names
with it ("Selecting in a list").

#411 Lab L6: the provider serves the root's NN model folders as well, so the same commands
evaluate NN targets with it; `observe` evaluates an action's NN target when the provider holds
its model, and otherwise leaves it not evaluated (`dynamic_target_not_evaluated`), as before. A
root whose folders hold NN models and no OCR model gives the provider too, as the Runtime accepts
such a root: NN targets evaluate, while OCR is unavailable as below, caused by
`lab_ocr_model_missing`. `observe` also fills the values (`fields`) of every target it
evaluated, as the online observation does ([page-projection.md](page-projection.md)).

Without a usable OCR model OCR is unavailable: `lab_ocr_unavailable`, whose `caused_by` link says
why (`lab_ocr_vision_unconfigured`, a configuration read or decode code,
`vision_root_unavailable`, `vision_models_empty`, `lab_ocr_model_missing` or
`lab_ocr_runtime_missing`). It is never skipped silently, and it fails only a command whose
purpose is to evaluate an OCR target:
- `recognize`, `is-visible`, `observe --targets` and the guard target of `do`/`wait` on an OCR
  target (directly, as a composite member, or as the side of a value test, Workflow #396 REC-6),
  and `observe`, `detect-page` and `current-page` on a page set with such a target, refuse with
  `lab_ocr_unavailable` (exit 3, `blocked_by: ["ocr_model"]`, `details.outcome` the outcome with
  the OCR target as `target_id`) before evaluating anything;
- an OCR or value-test mark's self-test and `record stop`'s first decision report it as their
  reason (#463 L2 fix 1: the first decision also when step 1's page reads no OCR but its click
  follows a located-text mark, whose guard reads it); #463 L2: `record mark` on a step whose
  click follows a located-text mark refuses with it (the click's box comes from the OCR,
  "Following a located text");
- an `observe` action whose target is an OCR target or a value test is not evaluated, as before,
  and the output names it in `ocr.not_evaluated`, also beside a provider that serves NN models
  only;
- `package dry-run` keeps its decision and exit code; `capabilities`, `package dry-run` and that
  `observe` output report the OCR state (`available`, `execution_provider: "cpu"`, `vision_root`,
  and `unavailable` with the outcome).

`package bundle` never loads the provider.

### Drawing a box

#463 S2-5 (0.12.65; [v012-register.md](v012-register.md) §1.427; the design of board #471 and the
owner's answer to it: a box is drawn on one state of one screen, its base images are the frames of
the action that drew it whose similarity reaches 0.95, and a picture with boxes on it is only a
preview, the stored image has no box; and stage two of package making on board #463, in which the
agent sets the recognition region and the press region of each step). A `record mark` request
draws boxes on the step's primary frame, on any step of the recording, as a person marks a
screenshot: a region the step's page is recognized by, or the region its click presses.

```json
{"schema_version":"actingcommand.lab-record-mark.v1","step":2,"page":"title",
 "boxes":[{"use":"recognize","corners":[{"x":1180,"y":664},{"x":1252,"y":688}]},
          {"use":"press","corners":[{"x":1180,"y":664},{"x":1252,"y":688}]}]}
```

- On the command line `--box <recognize|press>=x1,y1:x2,y2`, repeated, is the request form's
  `boxes` in the order given: `--box recognize=1180,664:1252,688 --box press=1180,664:1252,688` is
  the example above. The colon separates the two corners; the four numbers `x,y,w,h` every other
  rectangle flag takes are refused (`validation_failed`, exit 2), as are a use that is neither
  `recognize` nor `press` and a corner that is not `x,y`, so a rectangle is never read as two
  corners. `--box` beside `--request` or `--request-json` is refused as every shortcut flag is. The
  Lab's MCP server's `ac_record_mark` takes it as the row's `box`, an array of those values
  ([lab-operations.json](lab-operations.json)), or the request form in `request_json`.
- `use` is `recognize` or `press`; `corners` exactly two points, any two opposite corners in any
  order, in the pixels of the step's primary frame, the recording's coordinate space (a copy viewed
  at another scale is mapped back first). Both corner pixels are inside the box: `x` is the smaller
  of the two `x`, `width` their distance plus 1, and `y` and `height` alike, so equal corners are a
  box of one pixel. A box takes no other member (`validation_failed`); a mark with an `id`,
  `threshold` or `search` of its own is written with `add`.
- Once the step is known (`step`, the open step, or the step `frame` opens), the boxes stand for
  members the request has. A **recognize box** is a template mark appended to `add`: its id
  `box/<nn>/<x>_<y>_<w>_<h>` (the step's serial number in two digits, more above 99, and the box's
  rectangle; its asset `assets/box_<nn>_<x>_<y>_<w>_<h>.png`), its crop cut from the primary frame
  and searched in the default search area, with no threshold, factors, mask or margin of its own;
  the step's page requires it. A **press box** is `click: {"region": <its rectangle>}`, a declared
  tap, except on a press recorded by its point (below). Everything after that is this command's own
  code: the shape and click rules, the mark-time self-test, the page rule, one call per step,
  marking after stop and `record stop`, so a recording marked with boxes generates the package the
  same `add`, `click` and `--sample` written by hand generate, but for the times. The same box on
  the same step is the same mark: sent again it is `record_mark_id_conflict`, and a one-call step
  sent again with its boxes is a repeat ("One call per step"). `remove`, `reuse`, `forbid`,
  `anchor`, `click.from` and `click_guard` name a box's mark as any mark. A box never anchors or
  forbids by itself.
- **A press box on a press recorded by its point.** A tap or a long press recorded by the command
  that made it ("Recording while playing": `source: "point"`, a box of one pixel at the point) takes
  a press box when the box holds the point that was pressed: the click's `rect` becomes the box, and
  its `source` (`point`), its gesture (a long press keeps `long_press` and its duration), its
  execution (the point, `before_frame`, `after_frame`, `after_capture`, the outcome) and its
  attempts stay as recorded; nothing is pressed again. `record stop` then generates the box as the
  click (`rect`, or `long_press` with the box). This holds on any effective step, on an active
  (reopened) recording and on a stopped one, whose next `record stop` generates the package again.
  - A box that does not hold the recorded point is `record_click_outside_step_rect` (exit 3) with
    `details{reason: "recorded_point_outside_box", step, point, box}`: the press that was recorded
    would not have been inside the region; nothing is written.
  - A second press box on such a step replaces the first, as a second click replaces a declared
    one, only with `--replace-click` (`replace_click`; `record_click_exists` without it), and only
    when it holds the point too. A box of one pixel at the point is no box yet.
  - A recorded swipe keeps its ends: a press box on it is `record_click_rect_conflict` (exit 3,
    `details{step, gesture, box}`), as a press box beside a drag is; nothing is written.
  - A click with an outcome that was declared before it was pressed (`do --capture --record` on a
    declared rectangle, a select's) is today's `record_click_executed`.
  - The click's `source` stays `point`, so a reader can tell a recorded press with a box from a
    declared click; its rectangle is no longer one pixel.
- **Base images are the frames of the action** (the owner's answer on board #471). With a recognize
  box in the request, each frame of the action that drew it is scored, the box's template score on
  that frame alone, as the self-test computes it:
  - the request's own `samples`: one on which every recognize box of the request reaches its
    threshold is admitted as `--sample` admits one, and every mark of the step is tested on it (one
    that fails there refuses the request, as before); one on which a box is below it is another
    state of the screen: not added, which is no refusal, nothing of it stored (no frame of the step,
    no file), and the answer lists it;
  - on a draft, **the captures stage one stored for the step** on the way to its screen and before
    its press: the captures after the previous press or application operation that opened the step
    ("The screen after": the frame its execution names as `after_frame` and the `after_capture.
    captures - 1` frames before it in the step), those of them superseded now. They are frames the
    recording itself took of this step, not frames an agent replaced, so they are frames of the
    action (this replaces the design's "superseded frames are never used"). The step table cannot
    tell a frame an agent replaced by hand (`capture --record` or `record mark --frame` on the open
    step) or the first capture of a press sent twice ("When the frame is gone before the press")
    from a capture before the press, so only the frames the record of an after loop names are
    taken. **A base image is a frame of the same state of the screen** (fix round 2, the
    coordinator's ruling on the owner's words above): a capture is taken only when its whole frame
    has not changed from the step's live primary frame, judged by the very measure and bound stage
    one uses to call two captures unchanged ("The screen after": `frame_change_milli` of the whole
    frame at most `FRAME_CHANGE_MAX_MILLI`, 1500, `contracts/color-digest.md`; the Lab asks the same
    function its after loop asks). Why: a capture of the previous screen, or of the middle of the
    transition to this one, can hold a box whose region happens to look alike there, and pass the
    page too; it is another state of the screen all the same, and taken as a sample it would stay
    one for ever (no operation takes a sample off), so that a later mark that tells the two screens
    apart would be refused on it. One that changed is `not_added` with `because{reason:
    "frame_changed", frame_change_milli}` (the measure's value), whatever its scores, and is no
    refusal. Of the others, each one on which every recognize box reaches its threshold **and** the
    step's whole page, as the request leaves it, holds (every own and reused mark passes, no
    forbidden mark passes, a followed click and a select hold, with the step's live frames: the
    mark-time self-test's own function) becomes a sample of the step: the stored frame itself, the
    same file, sha256 and provenance, with its own frame id, role `sample` and `source:
    "recording_frame"`; nothing new is written to the frame store. Any other is listed in the answer
    with its scores, and is neither taken nor a reason to refuse: another state of the screen, the
    middle of an animation. When several reasons apply, the one given is the first of: the frame
    changed, a box below its threshold, the page's refusal. One whose bytes are those of a live
    frame of the step (or of a capture added before it) is that frame already, and is not added
    again. Should two captures hold one by one and not together (a check whose `any_of` members pass
    on different frames), they are taken one after the other while the page holds;
  - the frame the boxes are drawn on, and every frame the step held before (its primary frame and
    its samples), are the step's own: the box's crop is cut from the first, and a box below its
    threshold on another refuses the request (`record_mark_rejected`, the mark's
    `self_test_failed` with that frame), nothing written;
  - frames of other steps are never samples. Where a recognize box reaches its threshold on a live
    frame of another effective step, the answer lists that frame (`elsewhere`): the box does not
    tell this screen from that one. Nothing is refused for it.
  The work is bounded by the frames the recording holds: one template match per recognize box and
  frame scored, one frame-change comparison per capture, and one page check per capture scored at
  the threshold; nothing waits on a device. The recognize boxes of a step are best given in one
  request: a later box is tested on the samples the earlier ones admitted.
- The answer's `boxes` lists each box as the step took it, `{use, corners, rect, mark?,
  threshold?, metric?, frames?}` (`mark` the id of a recognize box's template mark); it is absent
  without boxes. A recognize box gives the `threshold` and `metric` it is scored at and `frames`,
  one entry per frame scored, in this order: the step's own frames, the request's samples, the
  captures stage one stored, the frames of other steps where it holds: `{frame_id?, sample?,
  superseded?, step?, score, matched_rect?, taken, because?}`. `taken` is `own` (a frame the step
  held before the call; also a capture whose bytes are a live frame's, `frame_id` that frame),
  `added` (admitted as a sample by this call, `frame_id` its new id), `not_added` (no `frame_id`;
  `because{reason, mark?, box?, frame_change_milli?}`: `reason` `frame_changed` for a capture whose
  whole frame changed from the step's live frame, with `frame_change_milli` and no mark; or
  `below_threshold` with the first recognize box below its threshold there, `box` its index in
  `boxes` and `mark` its mark; or the mark reason the step's page meets on that frame, such as
  `self_test_failed` or `forbidden_mark_passes`, with the mark it names) or `elsewhere` (`step` the
  other step). `sample` is the index of a request's sample in `samples`,
  `superseded` the frame id of a capture stage one stored. A press box has no frames. `--dry-run`
  answers the same and writes nothing.
- Refused, nothing written:
  - a recognize box whose crop on the primary frame holds one gray value: `record_mark_rejected`
    with the mark's reason `box_flat`, `box` (its index in `boxes`), `rect` and `instead: "color"`:
    the template score has no shape to compare there (`ccoeff_normed` cannot score it,
    `ccorr_normed` scores every flat window alike); mark such a region with a `color` mark. It is
    checked before the mark is made, so it is the box's one reason;
  - a recognize box outside the frame: its mark's `region_outside_frame`; a press box outside it:
    the click's `validation_failed`;
  - `validation_failed` (exit 2) with `details{argument: "boxes", argument_problem}`: two press
    boxes, or one recognize box given twice (`repeated`, `box` the second one's index); a press box
    beside `click`, or boxes beside `step_action` or `transition` (`conflicting`, `member` naming
    it);
  - a press box beside `application`: `record_application_with_click`; beside `select`:
    `record_select_invalid` with `with_click` (a press box is the step's click for the rule of one
    effect);
  - boxes beside `ending` or `remove_ending`: `record_ending_invalid` with `with_other_change`, and
    beside `optional_after` or `remove_inserted`: `record_optional_after_invalid` with
    `with_other_change`, `members` naming `boxes` (an inserted step takes its marks and click in
    `optional_after`).
- The score is the Runtime's own: the template score the self-test and the run compute
  (`ccoeff_normed` by default: the correlation of the gray values, 0 to 1, not a probability), with
  the recording's metric, at the recording's template threshold (0.95 unless `record start
  --template-threshold` gave another), the default the generated package declares. It sees the
  shape of the gray values only, not their hue or a uniform darkening: use a color mark for those.
- Nothing is drawn on a frame, and nothing proposes a box: the stored frames and crops are the
  pixels as captured.

## Steps, frames and remediation

A frame arrives either from a `--record` command (device frame) or from `record mark
--frame` without `--step` (offline frame):

| open step | device frame | offline frame |
|---|---|---|
| none | a new step is opened with the next serial number | same |
| open, no marks and no click | the frame replaces it; the old frames are marked `superseded` | same |
| open, marks but no click | `record_step_click_missing` (3): a loading or other intermediate screen becomes a transition with `record mark --to-transition n`; a final step is checked with `record stop --dry-run` and then stopped | same |
| open, a declared click that was not executed | `record_step_click_not_executed` (3) | the step is closed (`closed_by:"offline_frame"`) and a new one opened |
| open, a click with an indeterminate outcome | `record_step_click_not_executed` (3): check the screen, then `--reopen-step k` to execute it again or `--close-step` to accept it | same |

An offline frame byte-identical (same sha256) to the open step's live primary frame is not an
arrival: `record mark --frame` without `--step` then targets that open step exactly as
`--step n` would, and no frame is added (`step_opened:false`, `closed_step:null`).

- The open step is the last effective step while it is not closed.
- `record mark --step k` adds marks or samples to any effective step, closed or not; a
  different primary frame is refused (`record_step_frame_conflict`).
- Without an open step and without `--frame`, `record mark` refuses with
  `record_step_frame_missing`.
- Remediation acts on the last effective step only (`record_step_not_last`; #463 S2-7: but for
  `--drop-step` on a step whose stored frames show no change at its press, below) and deletes no
  file:
  - `--drop-step n` marks step n `dropped`; its marks free their ids; the previous step is
    unchanged. A mark of step n reused by another step is refused (`record_mark_in_use`).
  - #463 stage two, train, fix round (0.12.68; [v012-register.md](v012-register.md) §1.440, "Fix
    round of the train"; the coordinator's ruling): a step n that holds a choice, marked as holding
    one or refined by a select ("Marking a choice first", "Selecting in a list"), is not dropped,
    the last effective step too: `record_select_invalid` with `select_problem: drop_of_choice`
    (exit 3, `details.step`), nothing written. It is checked once step n is found effective and
    before anything else of the drop: before the last step is told from the others, the stored
    frames are compared and the marks are found reused. A press that chose the item already
    selected changes nothing on the screen and still matters to a run handed another value, so
    the frames cannot tell it. To drop such a step, withdraw the choice first (`choice: false`
    where the step carries the mark, and `clear_select` where a select refines it), then drop it.
  - #463 S2-7 (0.12.68; [v012-register.md](v012-register.md) §1.440; stage two of package making on
    board #463, "this press did nothing"): `--drop-step n` also takes an effective step n before the
    last one when the frames the recording stored do not contradict that its press changed nothing.
    Whether a press mattered is the agent's judgement; the tool only refuses what the stored frames
    contradict, and proposes nothing. What it compares, all of it from the step table and the
    stored frames: step n's press is on record with the stored frame it was sent on and the stored
    frame after it, as `tap`, `swipe` and `long-tap --record` record a press ("Recording while
    playing": its execution's `before_frame` and `after_frame`, performed, not
    `sent_on_unstored_capture`); the frame after it is the same screen as the frame before it; and
    the frame the next effective step was pressed on (its press's `before_frame`, or, without a
    press on record, its live primary frame) is the same screen as the frame before step n's press.
    Fix round 1 (0.12.68; [v012-register.md](v012-register.md) §1.440, "Fix round 1"): two frames
    are the same screen when two comparisons hold, both by the one measure and bound by which stage
    one calls a screen still ("The screen after"): `frame_change_milli` at most
    `FRAME_CHANGE_MAX_MILLI`, 1500 ([color-digest.md](color-digest.md), its frame-change digest),
    the function the after loop asks. The first compares the whole frame; the second the
    neighbourhood of the press: the press's rectangle as the step table holds it (`click.rect`, a
    rectangle of one pixel for a press by its point; for a swipe the rectangle spanned by its two
    ends, `click.rect` and the drag's `to`), grown on every side by one cell of the whole-frame
    measure's grid at the recording's size (its width / 16 by its height / 9, rounded up: 80 by
    80 pixels at 1280x720) and clamped to the frame, the frame-change digest taken over that
    region. What neither sees is not seen: each averages the colour of 16 by 9 cells of its region
    and sees a change only when it adds up to more than 1.5 of the measure's 93 points a cell on
    average, so a change confined to two cells is never seen; over the whole frame at 1280x720 a
    cell is 80 by 80 pixels, and a small change away from the press (a counter, a badge or a switch
    elsewhere) is not seen; in the neighbourhood of a press by its point at 1280x720 (161 by 161
    pixels) a cell is about 10 by 18 pixels. Every frame is read back with its sha256 checked
    (`record_frame_hash_mismatch`). Then step n is dropped as the last step is: it stays in the file
    with its frames and its press, `dropped: true`; `record stop` leaves it out and numbers the
    effective steps again, so the step before it presses, and the run waits for the page of the
    step after it, which is the screen that press led to. Otherwise `record_drop_unproven` (exit 3,
    `details{step, drop_problem, drop_comparison?, outcome, before_frame, after_frame, next_step,
    next_before_frame, frame_change_milli?}`) and nothing is written: `drop_problem`
    `frames_not_recorded` (no press on record with those two stored frames: a press of `do
    --capture --record`, an application operation, a declared or indeterminate click, a press sent
    on a capture that was not stored; or a frame the comparison needs is not on record),
    `screen_changed` (the stored frames show a change: the frame after the press differs from the
    frame before it) or `next_screen_differs` (the stored frames show a change: the next step was
    pressed on another screen); #463 KR-1 fix round 1: `key_declared` (the step's effect is a
    declared key, `details{step, drop_problem, outcome}`: its stored frames are those of the press
    the key replaced and nothing shows what the key does; take the key back first, "Key steps").
    Beside `screen_changed` and `next_screen_differs`, `drop_comparison` (in the details and the
    outcome's values) names the comparison that showed it, `frame` or `press_region` (the whole
    frame is compared first), and `frame_change_milli` its value. The last effective step is
    dropped as before, without these comparisons.
  - #463 S2-7: the request form's `{"kind":"restore_step","step":n}` undoes a drop: step n, a
    dropped step, is effective again, and, when nothing else changed in between, the step table is
    what it was before the drop but for `updated_at_unix_ms`. Its marks take their ids and template
    asset names back: one another mark took since is refused as a new mark's is, by the same check
    (`record_mark_id_conflict`, `record_asset_name_conflict`). Fix round 1: a mark it reuses (on
    its page or on its page transition) or forbids that is no longer an own mark of an effective
    step is refused as the mark path refuses a missing source: `record_mark_rejected`,
    `details.marks[]` naming each with `reuse_source_missing` or `forbidden_source_missing`. A
    step that is no dropped step is `record_step_not_found`; nothing is written on any refusal.
  - `--reopen-step n` moves the recorded click outcome into `click.attempts[]` and opens
    the step again; the click can be executed again or replaced.
  - `--close-step` closes the open step that has a declared click (not executed, or with an
    indeterminate outcome) as `closed_by:"author"`.
  - `--to-transition n` turns step n (the last effective step: no click, not optional, at
    least one mark) into the page transition of the previous effective step m (which has a
    click and no transition yet). Its frames (roles `transition`/`transition_sample`), marks and reused
    ids move into `steps[m].transition` with `source:"converted_from_step"`,
    `converted_step:n`; step n stays in the file with `converted_to_transition:true`. The
    next frame opens a new step. Any unmet condition is `record_to_transition_invalid`. #463
    stage two, train, fix round (§1.440, "Fix round of the train"): once every one of them is met,
    a step n that holds a choice is not converted, since a page transition holds no choice and the
    mark would be lost: `record_select_invalid` with `select_problem: transition_of_choice` (exit
    3, `details.step`), nothing written (a select step has its click, so it is refused as a step
    with a click before that). Withdraw the choice first, as for a drop.
- Step operations cannot be combined with marks, clicks, samples, frames, pages or
  transitions.
- #463 S2-8' (since 0.12.70): a step of a fold ("Folding swipes into a scrolling search"), a swipe
  folded into a press step or the press step that holds the fold, takes none of the step
  operations above (`record_scan_invalid` with `step_in_fold`, nothing written): undo the fold
  first (`unfold_scan`). A folded swipe is no effective step, so the drop of a press before the
  last compares, for a next step that holds a fold, the screen before its first folded swipe, the
  screen a run meets its scrolling search on.

Typical uses: a swallowed click — `--drop-step` the extra step, `--reopen-step k`,
`do --capture --record`, `capture --record`. A loading screen captured as a step — mark it,
then `--to-transition` it. A transition that cannot be captured or recognized — declare a
window.

### Transitions

A transition belongs to an effective step k with an effect, a click or an application
operation (declared or executed), and describes the screens between that effect and the
next step
(`record_transition_without_click`, exit 3, otherwise; `--step k` is required).

- `--transition none` clears it; its marks free their ids.
- `--transition page`: the frame, samples and marks of the same command belong to the
  transition. Every page declaration, a replacement included, needs `--frame` and at least
  one mark; a transition is changed by declaring it again whole with
  `--replace-transition`, never piecemeal. #463 S2-7 (0.12.68, the request form only): in place
  of `frame`, `frame_id` names a frame the recording already stored (the frames stage one stored
  between a step's press and the next step's frame, or any frame of a step, superseded ones
  included, of a page transition or of an ending), and `sample_frame_ids` more of them beside
  `samples`. A named frame is read as stored, its sha256 checked (`record_frame_hash_mismatch`),
  and then taken by the one function that takes a file's frame, with every check of it (the
  recording's size, "A recording's size"); its entry in the transition is the stored file itself,
  the same path and sha256 (nothing is copied), with a frame id of its own and the stored frame's
  provenance, `source: "recording_frame"`; the frame stays where it was stored. The samples are
  taken in order, the files first. `record stop` generates the transition as from the same image
  given as a file: the same package. `frame` with `frame_id`, or neither, is `validation_failed`
  (exit 2); a `frame_id` or a `sample_frame_ids` entry the recording does not hold is
  `record_frame_unknown` (exit 3, `details{step, frame_id}`); nothing is written. Its marks follow
  the step rules and share the id space, but they are not marks of any step: they cannot
  be a click source or guard. A click in the same command is `record_transition_has_click`
  (exit 2). `--transition-timeout-ms` is 1..1800000.
- `--transition window --min-ms a --max-ms b` needs 0 ≤ a ≤ b and 1 ≤ b ≤ 1800000
  (`record_transition_window_invalid`, exit 2).
- An existing transition is replaced only with `--replace-transition`
  (`record_transition_exists`, exit 3).

## `--record` on device commands

Only `capture`, `observe --capture`, `do --capture` with a point, rectangle or (Workflow #390
LAB-2) swipe input,
`session app` / `session instance app` with `launch`, `restart`, `stop` or `force-stop`
(see "Application steps") and (#463 S1-1) `tap`, `swipe` and `long-tap` (see "Recording while
playing") accept `--record`; every other command or combination is refused before it runs:

| code (exit 2) | when |
|---|---|
| `record_flag_unsupported` | offline commands, `capture diagnose`, element clicks, `observe --capture --dry-run`, `do --dry-run`, `session app --dry-run` (global or after the command, including the instance alias), `session app` without one of its four actions, #463 S1-1: `tap`/`swipe`/`long-tap --record --dry-run` (global or after the command), `key`, `text` and every other command |
| `dry_run_unsupported` | `capture --record --dry-run` and its `session capture` alias, global or after the command |
| `record_flag_takes_no_value` | `--record <value>` |
| `record_state_dir_unsupported` | `--record` with `--state-dir`; `--record` uses `ACTINGLAB_SESSION_STATE_DIR` or the default state root |
| `validation_failed` | `--tap-rect` without `--record`; #463 L1: so are `--mark-request`, `--mark-request-json`, `--next-frame-after-ms` and `--next-frame-out` ("One call per step"); #463 S1-1: and `--after-ms`, `details{argument: "after_ms", reason: "record_only"}` ("Recording while playing"); #463 S1-2: and `--still-ms` and `--still-max-ms`, and on `tap`, `swipe` and `long-tap` `--interval-ms` (other commands take a flag of that name for their own), `argument` `still_ms`, `still_max_ms` or `interval_ms`; the train of stage one (#463 S1-3): on `session app` and `session instance app` `--interval-ms` too, the text naming `session app <launch\|restart\|stop\|force-stop> --record` where it names `tap, swipe or long-tap --record` on every other command |

The record instance (`--instance` or the instance configuration) and the command instance
must be the same (`record_instance_mismatch`, exit 3); a missing or inactive session is
`record_session_not_active`. Every check runs before anything is captured or pressed.
All nine device recording forms (#463 S1-1: `tap`, `swipe` and `long-tap --record` beside the
six before) refuse `--dry-run` before recording locks, Runtime access, frame attachment or
recording persistence. The global parser handles the flag at any position.

- `capture --record` takes the frame through the Runtime as `capture` does; `--out` becomes
  optional. Output adds `record{status:"frame_recorded", record_id, record_started_at_unix_ms,
  step, step_opened, frame, closed_step}`.
  The Lab admits the frame before it creates the output directory or writes `--out`. A refusal
  leaves an existing file untouched. When requested, the file receives the admitted PNG before
  the recording is saved; an output error is a device error and appends no frame or step.
- Workflow #449 REC-ARCH: every action performed with `--record` names in its answer's `record` the
  recording it entered and the step it became: `record_id`, `record_started_at_unix_ms` (when that
  recording started, its session header's `started_at_unix_ms`) and `step`, added beside the
  members each answer had (`capture --record` and `observe --capture --record` above, `do --capture
  --record`'s `record{status, record_id, record_started_at_unix_ms, step, step_closed, click}`,
  `session app … --record`'s `record{status, record_id, record_started_at_unix_ms, step,
  step_opened, step_closed, application}`, also inside the details of their errors). A recording
  belongs to the instance: nothing is refused because another process started it or added its
  steps.
- `observe --capture --record` stores the verified Runtime frame and its reference, and in
  `capture_backend` the backend that captured it, named as `capture --record` names it
  (`adb_screencap`, `droidcast_raw`, `nemu_ipc`, `scrcpy`; Workflow #411 Lab L4).
- `do --capture --record` presses inside the open step's click rectangle: its center, or
  `--tap x,y` when it lies inside (`record_click_outside_step_rect`), or (Workflow #406 T4) with
  `--seed <u64>` the point drawn from that seed with the root configuration's touch keys
  ([resource-declarations.md](resource-declarations.md), "The Lab's draw"; the click is its
  command's first press with the empty label). `--tap-rect x,y,w,h`
  declares the rectangle when the step has none, and must equal the declared one otherwise
  (`record_click_rect_conflict`). Without a rectangle the command refuses
  (`record_step_click_missing`). The click record stores the point, its rule, the carrier
  package reference, the request, correlation, action and lease ids, any failure and the
  before/after frame summaries marked `informational`. The rule names how the Lab pressed:
  `rect_center` when it pressed the center, `explicit` for `--tap` or `--swipe`, and for a drawn
  press the draw's algorithm (`center_hotspot_normal_v1` with the touch keys,
  `xorshift64_uniform_rect_v1` without), with `sampling`, the evidence of the draw (its
  `action_seed`, the boxes, the parameters), beside it. `--seed` with `--tap` or `--swipe`, or
  without `--record`, is `validation_failed`.
  - Performed: recorded; the step is closed.
  - Performed with a failure: recorded, the step closed and marked `needs_review`; exit 4
    `record_click_performed_with_failure`.
  - Not performed: nothing is recorded; the operation's own error is returned.
  - Indeterminate: recorded as the click outcome; the step stays open; exit 4
    `record_click_indeterminate`. Resolve with `--reopen-step` or `--close-step`.
  - A click that was sent but could not be recorded is
    `record_append_failed_after_input` (exit 3) with the operation summary.
  - #463 L1: with a mark request it first marks the open step, and with `--next-frame-after-ms` it
    then takes the next step's frame: "One call per step".
- Workflow #390 LAB-2: on a step that declares a drag or a long press ("Drags and long
  presses"), `do --capture --record` executes it through the same Runtime operation, a drag as
  one swipe and a long press as one long tap. A drag goes from the center of its rectangle to
  the center of its destination over its duration (`rect_center`), or along
  `--swipe x1,y1,x2,y2,ms`, which must start in the one and end in the other
  (`record_click_outside_step_rect`) and last the declared duration
  (`record_click_rect_conflict`), rule `explicit`. A long press is a `LongTap` at the center of
  its click box over its duration (`rect_center`; #411 Lab L3, as the kernel holds the
  `long_press` click the recording generates); `--swipe` on it is
  `record_click_rect_conflict`. `--tap` and `--tap-rect` on such a step are
  `record_click_rect_conflict`; `--swipe` on a tap step is `record_click_rect_conflict`. The
  execution also records `to_point` and `duration_ms`. Without `--record`, `do --capture --swipe`
  is unchanged.
- **Recorded swipes** (Workflow #449 REC-ARCH; before it, `--swipe` on a step without a declared
  click was refused `record_step_click_missing` and nothing entered the step table):
  `do --capture --record --swipe x1,y1,x2,y2,ms` on the open step that declares no effect is that
  step's effect, as `--tap-rect` declares a tap. The step's click is a drag from a box of one pixel
  at the first point to a box of one pixel at the second over the duration: `rect` `{x1, y1, 1,
  1}`, `gesture{kind: "drag", to: {x2, y2, 1, 1}, duration_ms}`, `source: "swipe"`. The input is
  one swipe between the two points (rule `explicit`), recorded as any execution with its point,
  `to_point`, `duration_ms`, request ids and the frames before and after; a Performed swipe closes
  the step as a tap does. Both points lie inside the frame and the duration is 1..=60000 ms, as a
  declared drag's, else `validation_failed` (exit 2) and nothing is pressed; `--swipe` takes no
  `--tap`, `--tap-rect` or `--seed` (`validation_failed`). An archive's manifest gives the step the
  kind `swipe` with its parameters ("Archiving").
- **`record stop` and recorded swipes.** The standard package's task schema expresses such a swipe
  as it is: the `drag` click `{"kind": "drag", "from", "to", "duration_ms"}` with the two boxes of
  one pixel, which the kernel presses as one swipe between their points (a box of one pixel presses
  its point, [resource-declarations.md](resource-declarations.md), "Touch sampling"). `record stop`
  generates a swipe step as it generates a declared drag, counts its duration in the task timeout
  and checks it in its first decision as one; no code is added and the package schema is not
  extended. A recording without swipe steps generates the same bytes as before.
- Workflow #406 T4: with `--seed`, a drag's two ends and a long press's point are drawn in their
  boxes as a run draws them, and the rule names the draw, with `sampling`.
- #411 Lab BD: a brake drag is not pressed by a Lab operation: `do --capture --record` on its
  step is refused with `record_gesture_execution_unsupported` (exit 3, `details{step, gesture}`)
  before any Runtime connection, capture or recording change, whatever `--tap`, `--tap-rect` or
  `--swipe` it gives, and nothing is recorded. Workflow #406 T4: so is a path drag. Reach the screen after the gesture by other
  means, then close its step with an offline frame (`record mark --frame <png>`) or `record mark
  --close-step`; a device frame before that is `record_step_click_not_executed`, as for any
  declared click. The package still declares the gesture.
- observe and do need a carrier package: any admissible package of the same game and
  resolution, including an earlier Lab package.
- #463 S1-7: `record start` pauses the instance's scheduling for the recording and its end
  resumes that pause, so that no scheduled task acts on the instance between two commands ("A
  recording holds its instance"); no separate `pause` and `resume` is needed.

## One call per step

#463 L1 (0.12.60; the owner asked on board #463 that an agent playing through the Lab keeps the
recording on and marks as it goes, and found three calls a step slow; the rules here are the
coordinator's). A step was three calls: its frame arrives (`capture --record`, `observe --capture
--record`), `record mark` declares its marks and its click and self-tests them, `do --capture
--record` presses and closes it. `do --capture --record` now takes the second call and, when asked,
the next step's first in the same call:

```
do --capture --record (--package <p> | --zip <z>) [--instance <i>]
   [--tap x,y | --tap-rect x,y,w,h | --swipe x1,y1,x2,y2,ms | --seed <u64>]
   [--mark-request <file> | --mark-request-json <json>]
   [--next-frame-after-ms <0..60000> [--next-frame-out <png>]]
```

Through MCP it is `ac_lab_do` with `capture`, `record`, `mark` (the request object, passed as
`--mark-request-json`), `next_frame_after_ms` and `next_frame_out`; the Lab's MCP server's `ac_do`
takes the row's parameters (`mark_request`, `mark_request_json`, `next_frame_after_ms`,
`next_frame_out`, [lab-operations.json](lab-operations.json), the row `do`).

- **The mark request.** `--mark-request <file>` or `--mark-request-json <json>`, not both
  (`validation_failed`): one `actingcommand.lab-record-mark.v1` request, the document `record mark
  --request-json` takes (marks, samples, page, the click, its guard and retry, optional, ...), read
  by the same parse, so a member it does not have is `validation_failed`. It is applied by `record
  mark`'s own code: every check `record mark` makes and its mark-time self-test, on the step's live
  frames. A refusal ends the call with `record mark`'s own code and details: nothing is pressed and
  nothing is written.
- **The open step and nothing else** (fix round 1). The request marks the open step, the step the
  press is the click of. A request with `step_action` or `transition`, a request whose `step` is not
  the open step, and a request whose `frame` (an offline file) opens or replaces a step are
  refused, after `record mark`'s checks and the press's plan and before anything is written or
  sent: `validation_failed`, `details{member, open_step}` (`member` is `step_action`,
  `transition`, `step` or `frame`), its message saying to send that request with `record mark`
  (MCP `ac_record_mark`) and then press with `do --capture --record`. A `frame` byte-identical to
  the open step's frame, and `step` equal to the open step, are the open step and pass.
- **The carrier package.** `--package` or `--zip` (MCP `package` or `zip`) is the carrier package
  `do --capture` needs for every Lab operation, as above: any admissible package of the same game
  and resolution, an earlier Lab package included. It carries the Runtime request only; the press
  is the open step's, planned from the recording, never from the package's targets.
- **The press.** Then the press is planned on the open step, by the rules `do --capture --record`
  has (above): its click rectangle's centre, `--tap`, `--seed`, `--tap-rect` (equal to a declared
  click), a declared drag or long press, `--swipe`; the gestures it refuses stay refused
  (`record_gesture_execution_unsupported`), and a step without a click is
  `record_step_click_missing`. Every check of both, and the command's own (with a next frame, its
  device configuration; the package opened and read; the Runtime connection), runs before anything
  is written or pressed. The Runtime's own admission of the operation does not: it answers the
  press, after the marks are written, and a refusal there leaves the recording as a press that was
  not performed leaves it (below).
- **Order.** The marks are written once, as `record mark` writes them, right before the input is
  sent; then the press; then its outcome is recorded as the bullets of "`--record` on device
  commands" say. A press that fails leaves what `record mark` followed by `do --capture --record`
  leaves: not performed, refused by the Runtime, or no answer, the marks recorded with the click
  declared and no outcome, and the operation's own error; performed with a failure,
  `record_click_performed_with_failure`; indeterminate, `record_click_indeterminate`. Every error
  after the marks are written names them in its details (`mark`, the `record mark` output).
- **Repeating a press** (fix rounds 1 and 2, the coordinator's rulings). After a call that wrote
  the marks and recorded no outcome of its press (the press not performed, refused by the Runtime
  or unanswered, `record_append_failed_after_input`, or the call cut off between the press and its
  record), the step holds its marks, and its click when the request declared one (with
  `--tap-rect` or `--swipe` and a request without a click, the click is declared only when the
  press is recorded, so the step holds its marks and no click), and **the recording holds no
  outcome of a press** for it. That can mean the press was not performed, or that it was performed
  and could not be recorded: the earlier call's answer tells (`record_append_failed_after_input`
  means it was performed; a call cut off leaves no answer). The same call sent again is refused by
  `record mark`'s own check, `record_click_exists` for the step's click or
  `record_mark_id_conflict` for its marks, and nothing is pressed a second time. When the request
  is for the open step and every mark it adds is on the step already with the same members
  (`record_mark_id_conflict`), or the step's click exists (`record_click_exists`), the refusal
  keeps its code and its message says all of this: look at the screen first, with `observe
  --capture` without `--record` (MCP: `ac_lab_observe` with `capture` and without `record`, on
  today's server and the Lab's alike), or read `record status` (MCP: `ac_record_status`, on both
  servers); a frame with `--record` on that step is refused (`record_step_click_not_executed` for a
  declared click, `record_step_click_missing` without one). Only while the screen still shows the
  step's own page, send the same call without
  the mark request: the same command line without `--mark-request` and `--mark-request-json`,
  `--next-frame-after-ms` kept and, for a step without a click, its `--tap-rect` or `--swipe` kept
  (MCP: `ac_lab_do` with the same arguments without `mark`; the Lab's MCP server's `ac_do` with the
  same arguments without `mark_request_json` and `mark_request`; `tap_rect` or `swipe` kept for a
  step without a click). If the screen shows the page the press leads to, the press was performed:
  do not send it again. To change the marks or the click first, send a `record mark` request
  (`replace_click` replaces the click), then the call without the request.
- **The next frame.** `--next-frame-after-ms <ms>`, 0 to 60000 as a settle is (`validation_failed`
  otherwise; `--next-frame-out` needs it): after a press performed without a failure the command
  waits that long, takes one frame through the Runtime as `capture --record` takes it (its
  `CaptureSequence`; not the operation's after frame, which is taken as soon as the input is
  acknowledged and stays informational), writes its PNG to `--next-frame-out` when that is given,
  and lets it arrive as `capture --record`'s frame arrives ("Steps, frames and remediation": the
  step just closed, so it opens the next step). A press not performed, performed with a failure or
  indeterminate takes no next frame; without the option nothing is captured after the press. A next
  frame that cannot be taken (its capture, its file or its arrival) answers that error, its own code
  and class: the press and its closed step stand and nothing is rolled back; its details begin with
  `record` (the click as recorded) and `next_frame: {after_ms, taken: false}`, then the capture's
  own members and `mark`. Take the frame with `capture --record` or `observe --capture --record`;
  under an MCP server, with the tool that serves `observe --capture --record`, `ac_lab_observe`
  with `capture` and `record` (today's server and the Lab's alike), not with a command line; do not
  press again. The device configuration that capture uses (the user configuration's entry of the
  instance the recording lock names, with the global backend options) is resolved before the press
  (fix round 1): an error in it ends the call before anything is written or pressed.
- **Telling the two device errors apart.** A press that was not performed and a next frame that was
  not taken can both be `device_error`: the second's details have `record` (its `step_closed`
  true) and `next_frame.taken` false, the first's have neither. actinglab's own line keeps the
  details whole whatever `ACTINGCOMMAND_DETAIL` says, and so does the Lab's MCP server's refusal
  (`{outcome, message?, details?}`).
- **Answer.** `do --capture --record`'s answer, whose `record` gains `mark` (the `record mark`
  output) with a mark request and which, with a next frame, gains `next_frame`: `capture
  --record`'s members (`width`, `height`, `capture_backend_used`, `adb_source`, `adb_warning`,
  `capture_backend_attempts`, `freshness`) with `after_ms`, `out` and its `record{status:
  "frame_recorded", record_id, record_started_at_unix_ms, step, step_opened, frame, closed_step}`.
  `arrival` stays the last member.
- **Lock.** The command reads its flags first, the mark request among them (its file read, or its
  JSON text, and parsed; a request that does not parse is refused before any lock), then takes the
  recording lock as `do --capture --record` takes it ("Recording lock") and holds it across the
  rest of the call: the next frame's device configuration, the request applied to the recording
  and self-tested, the press planned, the marks written, the press and the next frame.
- **The last screen.** A package ends on the screen its last press arrives at: a step of its own
  with its recognition marks, its `page` and no click. The last press's next frame (or a capture)
  opens it, and a `record mark` request with `page` and without a click marks it (the example's
  last `record mark`); its `page` names the package's terminal page, `step_<nn>_<page>` (the
  `terminal_pages` of its task, the page a binding or a following package names; only `step_<nn>`
  without it). `record stop` refuses a last step that has a click (`record_final_step_has_click`)
  and a step without a mark (`record_step_without_recognition`).
- **Dry run.** `--dry-run` stays refused for the device form (`record_flag_unsupported`); `record
  mark --dry-run` with the same request is its preview.
- **One rectangle, declared once.** `"click": {"from": "<a mark of the request>"}` copies that
  mark's region: for a template the crop, not its search area. So one rectangle given once is the
  template's crop and the click (the example below). Nothing was added for it.
- **The recording.** A recording made in this form is the `recording.json` the three calls write for
  the same steps: the same steps, frames, marks, crops, clicks and executions; only the times
  differ, and the request, correlation and action ids the Runtime gives each press. The package
  `record stop` generates from it is the same. Nothing changed in `recording.json`, the request's
  schema, the six mark families, the package generator or the kernel; a recording an older build
  wrote is read as before.
- With `--operation` the four flags are refused as `conflicting`, as every flag of another path of
  `do` is.

A whole recording in the fewest calls: `record start`, the first frame, then one call for each step
with a press (its next frame the next screen), the final screen's marks, `record stop --dry-run`
and `record stop`; for n steps with a press, n + 5 calls where three calls a step took 3n + 5.
`record start` holds the instance and `record stop` releases it (#463 S1-7, "A recording holds its
instance").

In PowerShell 7.3 or later (the shell of [INSTALL.md](../distribution/windows/INSTALL.md), where a
program receives a single-quoted argument's double quotes as typed), with the install root
`C:\ActingCommand`, every path quoted and a backtick continuing a line. The first step's request is
given as JSON text; the next ones as files the agent writes after reading each next frame, UTF-8
without a byte order mark: `step-2.json` the marks of the screen in `step-2.png` and its click,
`final.json` the final screen's marks and its `page`, no click.

```powershell
$lab = 'C:\ActingCommand\tools\actinglab.exe'
& $lab --json --instance emu-a record start --task-id daily_open
& $lab --json --instance emu-a capture --record
& $lab --json --instance emu-a do --capture --record --package 'C:\ActingCommand\carrier' `
  --mark-request-json '{"schema_version":"actingcommand.lab-record-mark.v1","page":"title","add":[{"id":"ui/start","family":"template","region":{"x":1180,"y":664,"width":73,"height":25}}],"click":{"from":"ui/start"}}' `
  --next-frame-after-ms 800 --next-frame-out 'C:\ActingCommand\frames\step-2.png'
& $lab --json --instance emu-a do --capture --record --package 'C:\ActingCommand\carrier' `
  --mark-request 'C:\ActingCommand\requests\step-2.json' `
  --next-frame-after-ms 800 --next-frame-out 'C:\ActingCommand\frames\step-3.png'
& $lab --json --instance emu-a record mark --request 'C:\ActingCommand\requests\final.json'
& $lab --json --instance emu-a record stop --dry-run
& $lab --json --instance emu-a record stop
```

Through MCP the same: `ac_record_start`, `ac_lab_observe` with `capture` and `record`, then for each
step

```json
{"instance": "emu-a", "capture": true, "record": true, "package": "C:\\ActingCommand\\carrier",
 "mark": {"schema_version": "actingcommand.lab-record-mark.v1", "page": "title",
          "add": [{"id": "ui/start", "family": "template",
                   "region": {"x": 1180, "y": 664, "width": 73, "height": 25}}],
          "click": {"from": "ui/start"}},
 "next_frame_after_ms": 800, "next_frame_out": "C:\\ActingCommand\\frames\\step-2.png"}
```

as the arguments of `ac_lab_do` (on the Lab's MCP server `ac_do`, with the request as
`mark_request_json`, its JSON text, or `mark_request`, a file, in place of `mark`), then
`ac_record_mark` of the final screen, `ac_record_stop` with `dry_run` and `ac_record_stop` (the same
names on both servers).

## Recording while playing

#463 S1-1 (0.12.64; the owner approved the three-stage blueprint of package making on board #463:
stage one starts recording, plays the business normally and ends recording, and asks nothing else
of the agent while it plays; the rules here are the coordinator's). A press is recorded by the
command that makes it: no rectangle, no carrier package, nothing marked. Each press is a step of
the instance's recording with the screen before it and the screen after it.

```
tap <x> <y> --record [<after>]
swipe <x1> <y1> <x2> <y2> <ms> --record [<after>]
long-tap <x> <y> <ms> --record [<after>]

<after>: [--after-ms <0..60000>] [--interval-ms <20..1000>] [--still-ms <0..5000>]
         [--still-max-ms <0..60000>]
```

All with the global `--json --instance <i>`. Through the Lab's MCP server (`actinglab-mcp`) they are
`ac_tap`, `ac_swipe` and `ac_long_tap` with `record`, `after_ms`, `interval_ms`, `still_ms` and
`still_max_ms` ([lab-operations.json](lab-operations.json), the rows `tap`, `swipe` and
`long-tap`); the first MCP server (`actingctl mcp-serve`, deleted by Workflow #434 LAB-7) had no
such tool. A whole business is `record
start`, its presses each with `--record`, and `record archive` ("Archiving"), which needs no
device: the last press's screen after it is the business's final screen. `record start` holds the
instance (its scheduling paused with the recording's own reason) and `record archive` releases it;
each press says in `record.warnings` when the instance is not held (#463 S1-7, "A recording holds
its instance").

- **The screen before.** Every recorded press is sent on a frame captured immediately before it.
  The recorded point is a pixel of that frame (fix round 2 of #463 S1-1). The command takes one
  frame through the Runtime as `capture --record` takes it (the `ObserveReadonly` read) right before
  every press, a step open or not, and sends the input with the Runtime's reference of that frame,
  built as the online scene of `do --capture` builds the reference of the frame it plans on
  (`do --capture --record` itself presses inside the Runtime's own operation): the Runtime
  resolves the frame before it presses (`input_frame_unavailable` when it cannot), and an instance
  whose input is the emulator's own presses only on such a frame. The command reaches the device
  only through the Runtime: unlike `capture --record` it reads no local device configuration (no
  ADB path), as `tap` without `--record` reads none (fix round 3). What is kept of the capture:
  when no step is open (a new recording, or the screen after the previous press could not be
  taken), it opens the step the press lands on; on an open step without marks it arrives as
  `capture --record`'s does on that step, its live primary frame, the older frame staying in the
  step, superseded; on an open step with marks (made on its stored frame) it is not stored and the
  stored frame stands, and it must be of the recording's size (`record_frame_size_mismatch`). The
  step's live primary frame is the screen the press is committed on. The owner's direction of
  12-20 (0.12.183): on a display that is a pure scale of the recording's base a capture is stored
  reduced to the base ("A recording's size"), and one not stored must be of the display the
  recording's device frames were taken on.
- **When the frame is gone before the press** (fix round 3). Between the command's capture and
  its input the Runtime may drop the frame the input names (another keyless capture such as a
  monitor probe, a capture by a lease holder, the capture backend reopening). It then denies the
  input `input_frame_unavailable` and nothing is sent. On exactly that refusal (the denied receipt
  whose outcome's code is the frame's being unavailable) the command captures once more, as the
  first capture was taken, and sends the press once more on the new capture, once: a second
  refusal of any kind is answered as "The outcome" says. What is kept: the first capture, if it was
  stored, stays in the step, superseded by the second, which the press is committed on (its
  `before_frame`); on an open step with marks neither is stored. The answer's
  `record.before.captured_twice` is `true`. No other refusal is sent again.
- **The press.** The open step must declare no effect. A tap or a long press declares a box of one
  pixel at its point, `rect {x, y, 1, 1}`, `source: "point"`, rule `explicit` (a long press with
  `gesture{kind: "long_press", duration_ms}`, ending where it began); a swipe is the recorded swipe
  of "`--record` on device commands" (a drag between boxes of one pixel, `source: "swipe"`). The
  input is sent once through the Runtime's input proxy, with the frame reference of the capture
  before it: a tap, one long tap or one swipe, as the kernel presses the click the recording
  generates for it. The proxy's lease is the recorded press's ("The lease of a recorded press").
- **The lease of a recorded press** (#463 S1-9, 0.12.66; the owner asked on board #463 that the
  captures after a recorded press be close together, so that stage two can show the frames of the
  transition; the rules here are the coordinator's). The press's first input takes the instance's
  input lease as `tap` takes it; the one retry ("When the frame is gone before the press") is sent
  through the same proxy under the same lease, so a recorded press takes one lease. The lease is
  held while the screen after the press is captured and released once those captures are done,
  whatever the outcome: after the loop's last capture (still or at its bound), after a capture
  that could not be taken (what was taken is recorded first, "The screen after"), and at once when
  no capture follows the press (an indeterminate press, a refused input, or a refusal of the
  recording after the lease was taken). The answer's `input_outcome.close_stage` (and
  `close_error`) says what the release did, filled once it is done; a release that fails, a
  renewal of the lease that failed while it was held included, is a failure after a performed
  press ("The screen after"); beside any other error it is in that error's `input_outcome`, and in
  its message as well when the error carried no input outcome. When the press was sent and the
  recording then answered an error (an indeterminate press, a capture after the press that could
  not be taken), a release that failed is reported only in that error's details'
  `input_outcome` (`close_stage: "failed"` and `close_error`) and not in its message, which is the
  recording's own. Since 0.12.66 the press's `executed_at_unix_ms` and the moment its `waited_ms`
  counts from ("In `recording.json`") are taken after the input and before the release, so neither
  includes the time the release takes any more (behind the multi-Nemu gate, a close of the device
  session). A press without `--record` and `session app … --record` keep their leases as before.
  - *Why.* While two or more registered instances use Nemu, every lease end closes the instance's
    device session (the multi-Nemu gate, `keeps_device_session`,
    `crates/runtime-host/src/host/resource_close.rs`). When the lease was the press's alone, its
    release closed the session, and the first capture after the press opened it again (about
    1.6 s on production with release 0.12.64), so that capture showed the settled screen. While the
    lease is held the session stays open across the captures after the press.
  - *Why the captures are taken under it.* Each is the keyless read-only observation `capture
    --record` takes (`ObserveReadonly`), which the Runtime takes on an instance whose lease is held
    (a member of a device group of several is refused only while another member holds the device).
    Its frame is an observer's and leaves a lease holder's frame in place, and an input resolves
    the frame it names whichever of the two committed it, so an instance whose input is the
    emulator's own still presses only on a frame the Runtime captured.
  - *What it costs others.* While the lease is held the instance's one queue is held: from the
    press to the end of the captures after it, at most `after_ms + still_max_ms` and one capture
    more (with the one retry, its capture and status read more). On a device that several
    applications share (a member of a device group of several, `contracts/device-group.md`) the
    lease holds the whole device for up to that bound: a keyless read-only observation of another
    member is refused (`device_group_action_refused`), the monitor's probe of another member skips
    its rounds, and a request queued behind the lease may wait out its own time. The recording's
    own hold ("A recording holds its instance") already keeps scheduling away. The command renews
    the lease while it holds it; a command that is killed ends it with its connection, and a lease
    no longer renewed ends at its time to live.
  - *What it does not give.* When the lease is released at the end, the device session of an
    instance behind the multi-Nemu gate is closed again, so the capture before the *next* press
    opens it again; before 0.12.66 that capture found the session the captures after the previous
    press had opened. The reopening moves from after the press, where it hid the transition, to
    before the next press, where it only makes the agent wait. Taking it away needs a change of the
    multi-Nemu gate, which this does not make.
- **Refused before anything is pressed** (exit 2 or 3): what the open step and the point refuse
  comes before anything is captured; on a new recording the frame the command took first stays.
  `validation_failed` with `details{argument, reason}`: a point outside the frame (`point`,
  `outside_frame`; a swipe's either point too), a long press or a swipe outside 1..=60000 ms
  (`duration_ms`, `duration_range`), a wait outside 0..=60000 ms (`after_ms`, `range`),
  `--after-ms` without `--record` (`after_ms`, `record_only`). #463 S1-2:
  `--interval-ms` outside 20..=1000, `--still-ms` outside 0..=5000 and `--still-max-ms` outside
  0..=60000 (`interval_ms`, `still_ms`, `still_max_ms`, `range`), each without `--record`
  (`record_only`), and a bound of more than 120 intervals,
  `still_max_ms` above 120 times `interval_ms`, a value out of the range the interval allows
  (`still_max_ms`, `range`, with `max` 120 × `interval_ms` and `interval_ms` in the details), so
  that a press never takes more than 121 captures after it. The fix round after the train's
  review: one check holds the four, before anything is captured or pressed, and every `range`
  refusal of the four carries `value`, `min` and `max` (`after_ms` too); `range` is a value
  outside its bounds only, and a value of the four flags that is no whole number is `wrong_type`
  with `value`, the word the Lab's other flags answer for it. An open step
  that declares a click without an outcome is `record_click_exists`, one whose click has an outcome
  on record `record_click_executed`, one that declares an application operation
  `record_step_effect_exists`: such a step is pressed with `do --capture --record`. A frame of
  another size than the recording's is `record_frame_size_mismatch`. A capture that fails answers
  its own code, and one whose observation carries no frame id (the client's receipt check already
  refuses such an observation) is `device_error`: nothing is pressed and nothing of it is stored.
  `--dry-run` is `record_flag_unsupported`.
- **The outcome.** A receipt is a performed press: recorded, its step closed. An error after which
  the Runtime's own record of the input may say it is indeterminate is an indeterminate press, as
  `do --capture --record` records every press the Runtime did not record as not performed: every
  error but a refusal the Runtime denied with a usage or safety result class. That covers a device
  failure of the input backend, a Runtime failure, an input its operation check stopped, and an
  answer the client never read (uncertain). Such a press is recorded with the request and
  correlation ids the error carries, its step open, exit 4 `record_click_indeterminate` with
  `details.record` (status `press_indeterminate`) and `details.input_outcome`, and no screen after
  it is taken; check the screen, then `record mark --reopen-step k` or `--close-step`. A denied
  usage or safety refusal (the request, the frame or the foreground refused, a lease, queue or
  preemption rule) proves nothing was sent: no press is recorded, the capture before it stays in
  the step as a `capture --record` frame would (on an open step with marks it was not stored),
  and the command answers as it does without `--record` (`device_error` with `input_outcome`); so
  does a lease or connection that fails before the input. A press that was sent and could not be
  recorded is `record_append_failed_after_input`.
- **The screen after** (#463 S1-2; the owner on board #463: what stage one hands over is, for each
  press, the frame it happened on and the last result frame, and stage two must be able to give an
  agent that asks the several or several dozen frames before and after a press; the screen may
  change quickly after a press, so the captures after it are closer together; the rules here are
  the coordinator's). After a performed press the command captures repeatedly until the screen is
  still, and keeps every capture. Each capture is one frame as `capture --record` takes it.
  - *When.* The first capture starts `--after-ms` after the press (100 without it); then one
    capture every `--interval-ms` (100 without it), counted from the start of one capture to the
    start of the next; when a capture took longer than the interval the next starts at once. No
    wait is shorter than it is asked to be.
  - *Still* means the screen has not changed for at least `--still-ms` (300 without it), however
    long a capture takes (fix round 3, the coordinator's ruling): take the newest capture and the
    unbroken run of captures before it that each differ from the newest by at most the Runtime's
    own frame-change bound (`frame_change_milli` of the whole frame at most
    `FRAME_CHANGE_MAX_MILLI`, the measure the kernel's still waits use, `contracts/color-digest.md`);
    the screen is still when that run holds at least one earlier capture and the newest started at
    least `--still-ms` after the first capture of the run. A capture outside the bound ends the run,
    and a screen that comes back after it starts a new one. So with captures every 100 ms and
    `--still-ms 300` four unchanged captures are needed; with a capture cycle of 400 ms two suffice.
  - *The end.* The loop ends at the first still capture (`still: true`), or when the next capture
    would start more than `--still-max-ms` (5000 without it) after the first, or once it has taken
    `1 + still_max_ms / interval_ms` captures, whatever the caller's clock says: then the last
    capture is the screen after, `still: false`, and the answer's `record.warnings` holds
    `after_not_still` (the press is recorded, exit 0). So a press takes at most that many captures
    after it, 121 at most. With `--still-ms 0` the first capture is the screen after, without a
    stillness test (`still: null`).
  - *What is kept.* Every capture of the loop is a frame of the step the first of them opens, in
    the order taken; all but the last are superseded; the last is that step's live primary frame
    and the press's `after_frame`. A capture whose bytes equal the previous one's is the same file
    (frames are stored by their digest) but still an entry with its own time, so that a reader sees
    how long the screen stood. The frames are written once, when the loop ends.
  - *The next press.* On a step without marks its capture before it (see "The screen before")
    arrives on that step and supersedes the loop's last frame, which stays in the step. So a step's
    frames, in time order, are the frames of the previous press's after loop, then the frame its own
    press happened on: what stage two reads when an agent asks for the frames before and after a
    press. On a step marked before the next press that capture is not stored, and the step's frames
    end with the loop's last.
  - *A first capture that cannot be taken* answers its own code and class, nothing of the loop is
    stored, and the press and its closed step stand: its details begin with `record` (the press as
    recorded) and `after: {after_ms, taken: false}`, then the capture's own members; take the
    screen with `capture --record` (MCP: `ac_lab_observe` with `capture` and `record`), do not press
    again.
  - *A later capture that cannot be taken* (fix round 3; the owner asked that every capture be
    kept) ends the loop there, and what it took is kept: the captures taken are the step's frames
    as above, the last of them the press's `after_frame`, and `after_capture` says how many were
    taken (`captures`) and that the loop did not finish (`unfinished: true`, `still: null`). The
    command answers the capture's own code and class, loud: its details begin with `record` (the
    press as recorded, with that frame after) and `after: {after_ms, taken: true, captures}`, then
    the capture's own members; the press and its closed step stand, do not press again.
  - A failure after a performed and recorded press that does not undo it (the input lease's
    release, the receipt's encoding) is answered after the screen after it, `device_error` with
    `record` and `input_outcome` in its details.
- **In `recording.json`** (every member absent on every other press, so that a recording without
  such a press, one of `do --capture --record` included, is byte-identical to one an earlier build
  wrote): the click's `source` `point`; its execution's `before_frame`, the id of the step's live
  primary frame when the press was committed (what was on the screen); its `after_frame`, written
  once: the last capture of its own after loop, when the loop ends (a later capture that failed
  included), or, when the loop stored nothing (its first capture could not be taken), the first
  frame that opens a step after it (a `capture --record`, a `record mark --frame`, or the capture
  before the next press); a later frame never rewrites it; its `after_capture: {after_ms,
  interval_ms, still_ms, still_max_ms, still, waited_ms, captures, kept}`, how the screen after was
  taken: the four parameters as the press took them, `still` `true`, `false` or `null` (no
  stillness test, or a loop that did not finish), `waited_ms` from the press to the start of the
  last capture, `captures` the captures after the press and `kept` those kept beside the last
  (`captures - 1`), and `unfinished: true` only when a later capture could not be taken (absent
  otherwise); `after_capture` is absent when the loop stored nothing. For example, an animation
  that settles:
  `{"after_ms": 100, "interval_ms": 100, "still_ms": 300, "still_max_ms": 5000, "still": true,
  "waited_ms": 600, "captures": 6, "kept": 5}`. Its `sent_on_unstored_capture: true` when the press
  was sent on a frame the command captured and did not store (an open step with marks), so that
  `before_frame` names the stored frame the marks were made on and not the frame the click
  happened on (fix round 3 of #463 S1-1; absent on every other press). Its `carrier_package`,
  `before` and `after` are `null`: no Runtime Lab operation ran.
- **The answer.** The command's own answer (`status: "sent"`, `action`, `input_outcome`, …) with
  `record: {status: "press_recorded", record_id, record_started_at_unix_ms, step, step_closed, click,
  before: {frame_id, path, sha256, refreshed, sent_on_unstored_capture, captured_twice}, after:
  {step, frame_id, path, sha256, after_ms, interval_ms, still_ms, still_max_ms, still, waited_ms,
  captures, kept} | null, warnings}`, `warnings` holding `after_not_still` when the screen after
  was not found still, then `instance_not_held` or `instance_hold_unread` from the status read
  before the press ("A recording holds its instance"), `[]` when none. `path` is the stored
  frame: the agent reads the next screen there. `refreshed` says the command captured the frame `frame_id`
  names; `sent_on_unstored_capture` says the press was sent on a frame the command captured and did
  not store (an open step with marks), so that `frame_id` names the stored frame the marks were
  made on; `captured_twice` says the frame was captured twice because the Runtime no longer held
  the first ("When the frame is gone before the press"). The owner's direction of 12-20 (0.12.183;
  "Coordinates"): on a display that is a pure scale of the recording, `record` also carries
  `sent_on_device: {space: "recording", frame: {width, height}, point: {x, y}, to_point?}`: the
  point (a swipe's two) was taken in the recording's coordinates and sent to the device frame of
  that size at those device pixels; absent on a display of the recording's size, where the answer is
  byte for byte as before.
- **Coordinates.** The point is in the recording's coordinate space, the pixels of its frames. On
  a frame of that size the press is sent as it is taken. The Runtime hands the input's coordinates
  to the instance's input backend as they are; an input backend that is the emulator's own reads
  them as a pixel of the frame the input names, every other one presses them as they are, the frame
  resolved but not read. Nothing converts between an input backend and a capture backend that see
  the display in different orientations; nothing is refused for it. The owner's direction of 12-20
  (0.12.183; the coordinator's rulings of 12-20 on recording on a scaled display, items 1 and 2):
  with `--record`, on a display that is a pure scale of the recording's base, `tap`, `swipe` and
  `long-tap` take the recording's coordinates, the base's (the pixels of the frames `record.before`
  and `record.after` name), not the device's, which they take without `--record`. The point is
  recorded as given, and the input leaves through the run's own exit under the frame's map with no
  rule ([display-adapter.md](display-adapter.md) section 10, `DisplayMap::send_input`: the box of one
  pixel at each point, the size of the frame captured before the press), so the device receives the
  pixel the run of the package the recording generates sends there: at 3/2 (640, 360) is sent as
  (960, 540) and (1279, 719) as (1919, 1079); at 1334×750 (22, 234) as (23, 244). No inverse is
  taken. Do not mix the two in one recording: a press without `--record` takes device pixels.
- **A recording made with `do --capture --record`** goes on with these commands: a press on its open
  step without a click declares the point click; a step that declares a click is refused
  `record_click_exists`. A stopped or archived recording takes no press (`record_session_not_active`).
- **`record stop`.** Once the steps are marked (`record mark --step k`), a point click is generated
  as the click of its box of one pixel, `{"kind": "rect", "x", "y", "width": 1, "height": 1}` (a
  long press `long_press` with that box), which the kernel admits and presses at its point. #463
  S2-5: a press box that holds the point gives the click its rectangle, the press staying as
  recorded, and the captures of the step before its press are frames a recognize box takes its
  base images from ("Drawing a box").

In PowerShell 7.3 or later, with the install root `C:\ActingCommand`:

```powershell
$lab = 'C:\ActingCommand\tools\actinglab.exe'
& $lab --json --instance emu-a record start --task-id daily_open
& $lab --json --instance emu-a tap 962 658 --record
& $lab --json --instance emu-a swipe 900 400 300 400 300 --record --after-ms 1200
& $lab --json --instance emu-a long-tap 640 360 800 --record
& $lab --json --instance emu-a record archive
```

## A recording holds its instance

#463 S1-7 (0.12.64; the owner approved the three-stage blueprint of package making on board #463,
whose stage one asks nothing of the agent but to start recording, play and end recording; the rules
here are the coordinator's, fix round 2 included). An agent's presses are separate commands with
seconds or minutes of thinking between them, and each holds the instance's input lease only for
its press and the captures after it (#463 S1-9, "The lease of a recorded press"). Before this
slice nothing kept the scheduler from dispatching a scheduled task to the instance between two
presses: the task's screen became a press's screen after it and opened the next step, and nothing
warned. A recording now holds its instance itself: nothing else is asked of the agent.

**Taking the hold (`record start`).** After the start's own refusals (`record_session_active`, the
options), `record start` connects to the Runtime the `--record` commands reach
(`ACTINGCOMMAND_RUNTIME_STATE_ROOT`, else the default state root; the connection's handshake is
`Health`, then `BindChannel`), checks the display ("A recording's size") and reads its status
once. #463 S1-8 (0.12.65): without the variable,
an actinglab that runs from an installation reaches that installation's state root, located as the
CLI module's rows locate it (`lab_ops::locate`), and only one that runs from no installation the
default state root. Nothing is written so far, so nothing
needs undoing when this fails. Then (fix round 2: the session header knows the hold before the
Runtime is asked to pause):

- **The instance's scheduling is not paused:** the session header is written first, naming the
  recording's own hold `{reason, own: true}`, and only then is the instance paused as the Lab's
  `pause` row pauses it (`PauseScheduling` of the instance, `lab_ops::scheduling`), with that row's
  drain (300000 ms) and the recording's own reason `lab-record-<ms>`, `<ms>` the recording's start
  (its session header's `started_at_unix_ms`, which every `--record` answer names as
  `record_started_at_unix_ms`), as the Lab's rescue module names its holds `lab-<word>-<ms>`. The
  pause waits by its own rules ([scheduling-pause.md](scheduling-pause.md), "Instance pause: three
  stages"; a tool's hold, `quiet_or_lift`): a scheduled run in flight is waited for, and an active
  lease too. HOLD-WAIT: the hold asks no run to stop; a run still in flight at the end of the drain
  and the grace fails the pause (`scheduling_pause_drain_incomplete`, `count` the runs), which the
  Runtime lifts, the run going on as if no recording had been started: the status read after the
  failure shows no pause with the hold's reason, so the session header is put back and the start
  fails `device_error`, its message saying that it paused nothing and started nothing and naming
  that code; start it again once the task has ended, or pause the instance first (the recording
  then runs under that pause). **So `record start` waits until the instance's running task has
  ended:** the client waits for the pause's receipt up to the drain (300000 ms), the pause's
  checkpoint grace (`SCHEDULING_PAUSE_CHECKPOINT_GRACE_MS`, 30000 ms) and its IO timeout
  (5000 ms), 335 s in all. A caller with a shorter time limit (a tool call, a shell's command
  timeout) must give it that time.
- **The instance is already paused** (another party's pause, which a pause would meet as
  `scheduling_already_paused`): nothing is sent. The recording runs under that pause, holds nothing
  of its own, remembers its reason as another party's, and never resumes it.
- **The instance is paused with a deadline** (PAUSE-EXPIRY, `runtime-client` 28: another tool's or
  an agent's hold that ends by itself, whose status shows `expires_at_unix_ms`;
  [scheduling-pause.md](scheduling-pause.md), "The Lab's holds and a pause with a deadline"): such
  a pause would end in the middle of the recording, so it is not borrowed and nothing is sent or
  written: the start fails `scheduling_pause_held_until_deadline` (exit 1), its details the pause's
  `pause_reason`, its `due_at_unix_ms` and the `instance`, its message saying it started nothing.
  Start it again once the deadline has passed or the holder handed the instance back, or after a
  person paused it (a person's pause takes the hold's place). A recording the console starts
  through the Lab (`--via ui`) reads the deadline too (fix round 2), so it is refused the same way.
- **The pause of the recording it replaces** (`record start --force` over an active recording, or
  a start after an end that kept its hold, below): when the status shows exactly the replaced
  session header's own reason, that pause is taken over, the new header's own (`taken_over`):
  never paused twice, never lost.
- **Nothing listens** (the state root holds no runtime-info, which a Runtime writes when it
  starts and removes when it stops, or the address the runtime-info names refuses the
  connection: no Runtime is running): an explicit `--display-frame-id` fails the start
  `runtime_not_running`; otherwise nothing can dispatch and the recording starts holding nothing
  (an own pause of the replaced header is carried over: the Runtime restores it at its start),
  exit 0, and the answer says so: `hold.warnings` `["no_runtime_listening"]` with
  `hold.runtime_error`, the connection's failure. A press with `--record` needs the Runtime
  anyway.
- **A state root that cannot be resolved** (the fix round after the train's review; the
  coordinator's ruling: a recording never starts unheld because the Lab could not tell): the
  variable `ACTINGCOMMAND_RUNTIME_STATE_ROOT` empty or white space, or neither `LOCALAPPDATA` nor
  `APPDATA` set. That is the caller's mistake or a broken installation, not "no Runtime":
  `record start` fails and writes nothing, `validation_failed`, as the Lab's other commands
  answer such an installation, its message saying it paused nothing and started nothing. #463
  S1-8: so does an installation whose state root cannot be located, with the located outcome's
  code (`install_state_root_unresolved`, or the selection's install code) and its outcome in the
  details, as the CLI module's rows refuse it; nothing falls back to the default state root.
- **Something listens, but the handshake does not complete** (`Health` or `BindChannel` fails, is
  refused or gets no answer): a Runtime is there and may dispatch, so whether the instance would be
  held cannot be known. `record start` fails and writes nothing, with the failure as the Lab's
  commands that need the Runtime answer it (`runtime_slice_cli::map_runtime_error`:
  `runtime_not_running` when no receipt said otherwise, `device_error` when the Runtime refused
  with a code that is not one of unavailability). The client's connect reads the runtime-info,
  opens the connection and shakes hands in one call and does not say which of the two failed; so
  after a failed connect `record start` opens one plain connection to the address the
  runtime-info names, within the client's IO timeout, and closes it at once without sending
  anything: refused, nothing listens; anything else, something may. The fix round after the
  train's review: a plain connection that times out (something may be there and busy), and a
  runtime-info that cannot be read or names no address, fail the start the same way, with the
  same failure, as a handshake that does not complete. The Runtime takes a connection closed
  before its first frame as an ordinary close.
- **A status the Runtime refuses**, or leaves unanswered once the connection is made: `record
  start` fails with it as above, its message saying it paused nothing and started nothing, and
  writes nothing.
- **A pause the Runtime refuses** (its receipt is `Denied`: the Runtime denies a pause only before
  its gate closes, so no pause was made): the session header is put back as it was before (when
  there was none, the new one does not stay), and `record start` fails with the refusal, its
  message saying it paused nothing and started nothing: no recording.
- **A pause that failed in a stage** (#480 PG-2a, since 0.12.73; its receipt is `Failed`). A failed
  stage lifts the gate it closed, but since 0.12.72 a shutdown that interrupts the hand-back while
  nothing but the Runtime's own work is in the way keeps the pause, and the next start restores it
  (`scheduling_pause_kept_at_shutdown`, [scheduling-pause.md](scheduling-pause.md), "Instance
  pause: three stages"). #480 PG-2c (since 0.12.73): the recording's hold is a tool's hold,
  `pause_mode` `quiet_or_lift` (`lab_ops::scheduling::pause_for_recording`, set in code), which no
  shutdown keeps and which answers `scheduling_pause_kept_at_shutdown` never (a shutdown fails it
  `scheduling_pause_drain_interrupted` or `scheduling_pause_release_interrupted` and lifts it); a
  pause of it can still stand after a `Failed` receipt only where its lift failed, which latches
  the Runtime, so that receipt says the Runtime halted and no status is read after it (PG-2a fix
  round 1, below) ([scheduling-pause.md](scheduling-pause.md), "Two modes"). Fix round 1: the hold
  reads its receipt's outcome, and a pause answered `Completed` with a cause under its success
  code (one of the informing causes only a person's pause is given) did not get a quiet instance:
  the start fails (fix round 2, one code, one cause) `scheduling_hold_not_quiet` (exit 5), its
  details that code's values, what the receipt said (`receipt_cause` the cause's code, `pause_stage`,
  `in_the_way`), after the same status read as below (the details' `pause_found` `hold_shown` when
  it shows the hold's reason). So `record start` reads the status once more, on the same
  connection:
  - it shows no pause of the instance, or another party's (the common case: a drain that did not
    finish within its time): as a refused pause, the header put back and nothing started;
  - it shows the hold's own reason, or the read fails or gets no answer: the header stays as
    written, naming the hold, and the start fails as below, `hold: {reason, own: true}` in its
    details, its message saying which of the two it met. The failure's code is the pause's own
    failure as the Lab answers a Runtime failure (`runtime_not_running` for
    `scheduling_pause_kept_at_shutdown`, whose Runtime error code is `RuntimeUnavailable`).

  PG-2a fix round 1: a `Failed` receipt that is fatal to the connection (it says the Runtime
  halted, `host_halted`) is followed by no status read, since the client sends no request on a
  connection after such a receipt. The header stays, as when the read fails, and the message says
  that the read could not be sent and why; the error it shows is the pause's. The details of a
  start that keeps its header so name the instance (`instance`, as a start that paused nothing
  names it) and say in `pause_found` which of two facts it met: `hold_shown`, the status read
  after the failed pause shows the instance paused with the hold's reason; `pause_unread`, the
  instance's pause could not be read (the read failed, got no answer or could not be sent). A tool
  reads that member, not the message; the code and the exit status do not tell the two apart.
- **Any other end of the pause** (the connection lost, the wait for the receipt ended, the process
  killed or timed out by its caller): the session header stays as written, because a pause with
  that reason may exist. The failure (`runtime_not_running` when the connection was lost) carries
  `hold: {reason, own: true}` in its details (PG-2a fix round 1: with `instance` and `pause_found:
  pause_unread`, as a pause that failed in a stage and whose status was not read, so that the
  three answers that keep the header read alike), and every failure after the header names the
  hold (the Lab recording's start, the state directory's reach) carries `hold` too. `record stop`
  (or `record start --force`) then finds the header and releases by its reason; a release that
  finds no such pause is `already_gone`. (`record archive` of such a header, whose Lab recording
  never started, is refused as `lab_recording_missing`.) A start whose failed pause still stands, or whose status
  could not be read after it (above), leaves the same header, and the same commands release it.
- **`--force` over a session header that cannot be read** (fix round 2): the start goes on, which
  is what `--force` is for, but the hold that header named is not known: a pause the earlier
  recording took, if any, shows as another party's to this recording and is not released by it.
  The answer says so: `hold.warnings` gains `replaced_header_unread`, and `hold.replaced_header:
  {path, error}` names the header's path (as the answer's `path` names it) and why it could not be
  read.

The session header keeps what the recording holds: `hold: {reason, own}`, `own` `true` for its own
pause (set or taken over), `false` for another party's. A header that holds nothing has no `hold`
member, byte for byte as before: every header written before 0.12.64, and one started while
nothing listened. The recording library keeps these facts and says what they mean; the `record`
command asks the Runtime and hands them in. The answer adds `hold: {state, reason?, taken_over?,
paused?, warnings?, runtime_error?, replaced_header?}`: `state` as `record status` shows it,
`paused` the Runtime's `SchedulingPaused` result. Both warning words are warnings: the start goes
on and exits 0.

| `hold.warnings` word | Its one cause | Refuses or warns | Exit |
|---|---|---|---|
| `no_runtime_listening` | no Runtime listens at the installation's state root (it holds no runtime-info, or the address it names refuses the connection), so the recording holds nothing of its own | warns | 0 |
| `replaced_header_unread` | `--force` replaced a session header that could not be read, so a pause the earlier recording took, if any, is not released by this one | warns | 0 |

**While it plays.** Each `tap`, `swipe` and `long-tap --record`, each `do --capture --record` and
each `session app … --record` reads the status once before it, on a connection of its own (fix
round 2: a press's read no longer shares the press's connection, so a read that fails never leaves
that connection dead and the press `not_submitted`; `do --capture --record`, the one form today's
MCP server records a press with, reads it too, by the same function). When the instance's
scheduling shows not paused (neither its own pause nor the global pause), the press or the
operation is still made and recorded, and
`record.warnings` holds `instance_not_held`: the material may be mixed with a scheduled task's
screens. When the read gets no answer, `instance_hold_unread`: whether it is held is not known. A
pause of anyone counts as held. A press under the recording's own pause is an operator request, which
no pause gates ([scheduling-pause.md](scheduling-pause.md), "The dispatch gate": leases, observations
and Lab operations); an instance outside the multi-Nemu gate, whose device session the pause closed
(scheduling-pause.md, stage (c)), opens a new one at its next press, as it does after every lease end
(`keeps_device_session`, `crates/runtime-host/src/host/resource_close.rs`; a closed session is
started again, `crates/execution-kernel/src/kernel.rs`).

**Ending the recording releases its own hold, and only its own.** `record archive`, once its
manifest, the session header (`archived`) and the copy (`--copy-to`) are written, and `record stop`,
once a stop that is no dry run has ended the recording (a refused stop changes nothing: the
recording stays active and keeps the hold):

- The session header is first written with the hold `kept: true` (another party's pause: none).
- Another party's pause: nothing is sent; `hold: {reason, own: false, release: "not_own"}`.
- The own pause: one status read; only the instance's pause that shows exactly the reason is
  resumed, by the pause the status shows now (`ResumeScheduling` expecting the status's owner epoch
  and that pause's revision), as the rescue module's `release_own` finds its own: a Runtime restart
  restores a pause in a new owner epoch at revision 1, so a remembered revision is not enough. The
  header is then written without the hold; `hold: {reason, own: true, release: "resumed", resumed}`.
  A pause with another reason, or none, is left alone: `release: "already_gone"`, `shown` the
  reason the instance showed, or `null`.
- What the release costs: an instance resume reconnects the device and runs its self-check
  (scheduling-pause.md, "Resume"), up to 33 s plus the IO timeout. The archive's or the stop's own
  work is done before it.
- A release that fails, or a Runtime that does not answer, neither undoes nor fails the end's
  work: the manifest or the package, the header and the copy stand, and the header keeps `hold:
  {reason, own: true, kept: true}`. The answer is the one the Lab's rescue module gives for a hold
  it keeps: the release's failure (`runtime_not_running` when no Runtime answered, else the
  Runtime's refusal as the Lab maps it, `device_error`), exit 1 on the command line and the class's
  exit under `--via`; its message names the hold and says the end is done; its details are the
  end's answer (`record`, `path`, `lab`) with `hold: {reason, own: true, kept: true}` and (fix
  round 2) `next.release`, the command that tries the release again and can release only the
  recording's own pause, found by its reason: `["record", "stop", "--instance", "<instance>",
  "--state-dir", "<dir>"]` for a stopped recording, `["record", "archive", "--record-id", "<id>",
  "--instance", "<instance>", "--state-dir", "<dir>"]` for an archived one (an archive without
  `--record-id` finds no active recording and is refused, `record_session_not_active`, retrying
  nothing). `next` never offers an unconditional `resume` of the instance, which could lift a
  pause that is not the recording's (a person's). `record status` shows `kept`, and the next
  `record start` of the instance takes the pause over while the status still shows it.
- A copy that fails answers its failure as before, with `hold: {reason, own: true, kept: true}` in
  its details: the release was not tried; `record archive --record-id <id> --copy-to <dir>` tries
  both again.

`record reopen` (the offline work of stage two) takes no hold; an own pause the session header kept
stays named in the header it writes, so that the reopened recording's end releases it.

**`record status`** adds `hold: {state, reason?}`, read from the session header alone: `own` (an
active recording under its own pause), `foreign` with the other party's reason, `none` (no hold,
or no session header), `kept` (an own pause the recording's end could not release).

**A forgotten recording** keeps its instance's scheduling paused until it ends or a person resumes
it: a pause has no expiry and comes back after a restart; `status` and the overview show it with
its reason `lab-record-<ms>`.

**At a deploy.** The deploy's guard `foreign_pauses` (`guards --for stop`,
`crates/lab-rescue/src/install/guards.rs`) reports a recording's pause as another party's (the
guard fails on it); the rescue module records that report and goes on without touching the pause
(its hold takes only the instances not paused, so it neither pauses that instance again nor resumes
it); and the restarted Runtime restores the pause at its start (in its new owner epoch, at revision
1, stage `released`). The recording's end then releases it by its reason in the new owner epoch.

**The first MCP server** (`actingctl mcp-serve`, until Workflow #434 LAB-7 deleted it) ran
`record start`, `record stop` and `record archive` as actinglab children: its `ac_record_start`,
`ac_record_stop` and `ac_record_archive` held and released as the command line does, and (fix
round 2, texts only) their descriptions said so: the installed Lab they ran holds the instance at
the start and releases it at the stop or the archive. An author-tier session holding and
releasing its own recording's instance is intended (the coordinator's ruling); no behaviour of
that server changed.

## A recording's destination

#463 PRIV-3 (0.12.74; the owner's rulings of 11-18; the rules below are the coordinator's). Where
the package a recording makes goes is chosen by the person who records, in one of two words:

- **`public`**: whatever goes to GitHub (a private repository too) or is handed to anybody else.
  Its privacy is checked and restricted: the scenes of its regression cases hold no pixel of a
  value reading ("Regression cases written with the package"). Quantities of what the account
  holds, shown on a screen, are private: the package may read them at run time (the value goes only
  into the user's own ledger), but their pixels are never stored in a repository.
- **`local`**: used on this machine only. Nothing of privacy is handled: its scenes are built as
  before.

`record start --destination <local|public>` (MCP `destination`, a closed pair; another word is
`validation_failed`, naming the two words and the word given) chooses it; absent means `public`. It
is stored on the recording as the optional member `destination`, which a public recording does not
write: a recording made before this section loads as public and is written byte for byte as it
was. `record start`, `record status` and `record stop` answer it in its word (`destination`;
`record stop` in `lab.destination`).

`record stop --destination <local|public>` changes it, on a recording that is open and on one
already stopped: a word other than the stored one changes the stored destination, and a stopped
recording generates its package and its cases again, exactly as a mark after the stop does
("Marking after stop"); the same word, or none, changes nothing and generates nothing again. A
refused stop writes nothing, the recording keeping its destination. `record ready` and `record
review` read the recording's own.

In the package, `record stop` writes `provenance.destination: "local"` into the entry task of a
local recording, and nothing for a public one: no mark means public, as
[privacy-zones.md](privacy-zones.md) reads a package. Admission asks of `provenance` only that it is
an object or null, so no package revision moves; a local recording's files are byte for byte what a
recording made before this section generates, but for that one member. Refusing a local package in a
public repository, at adoption and in a repository's CI, is built by a later slice.

### What a public recording records of a select

#463 PRIV-SCAN (0.12.76; the owner's rule of 11-18 that whatever goes to GitHub is public, a private
repository too, and that what an account holds, which characters, ships or items and how many, does
not enter a repository; the rules below are the coordinator's rulings of 11-19). The self-check
`selects` ("Self-checks", item 8) answers one entry per select step, in `lab.selects` and in the
cross-check's `selects` (`lab.cross_check.selects`), and the package's entry task records the
cross-check in its provenance (`provenance.cross_check`). Of a scrolling select the answers' entry
says what the scan read: the names each screen showed, in the order of its rows
(`scan.screens[].names`), how many positions it read (`scan.positions`), the content step of each
forward swipe (`scan.steps`) and the pressed name's position in the list
(`scan.pressed.position`). Over a list an account holds, these say what it holds, in what order and
how many.

- **A public recording** records each select entry as a new object, built apart from the answers'
  entry and of these named members only: `step`, `record_index`, `op`, `layout`, `wanted` (`{name,
  default}`; #463 SEL-F: `{name, fixed}` of a select the package fixes; LAB-SELECT-B: `{name,
  given_by}` of one whose variable a rule gives), `pressed`,
  `on_empty_key`, `frames` (the decisions on the step's own live frames,
  each `{frame_id, pressed {result}, default {result}}`, a decision by its kind alone, or
  `{frame_id, result: "undetermined"}` without an OCR model) and, of a scrolling select, `scan`
  with only `coverage`, `pressed` (`{result, name}`, the name only of a `selected` decision) and
  `absent` (`{coverage, decision {result}}`), each when the offline entry gave it. Every other
  member is left out, today's and any a later build gives the answers' entry: nothing copies the
  answers' entry into the record and takes members out of it, and (fix round 1) no value of the
  record is serialized whole from a type: each word of a decision's kind and of a coverage is named
  one by one where the record is built, so a member such a type gains never reaches it.

  | Member of the answers' entry | Public record | Why |
  |---|---|---|
  | `step`, `op`, `layout`, `on_empty_key` | kept | the package's own numbers and names |
  | `record_index` | kept | the recording's serial number of the step, not the package's own number (`step`); its gap to `step` is in the known remainder below |
  | `wanted` (`{name, default}`, or #463 SEL-F `{name, fixed}`), `pressed` | kept | names the package declares |
  | `frames` | `{frame_id, pressed {result}, default {result}}` each, or `{frame_id, result}` | the kind of each decision on the step's own frames; the row a `selected` decision chose (`slot`, the row's index on the pressed screen, which, pressed on a list's first screen, is the pressed name's position in the list) is left out; the frame ids are the recording's serial ids, whose gaps the known remainder names |
  | `scan.coverage` | kept | a closed word: whether the scan covered the list (`complete`, `early_stopped`, …), never a number |
  | `scan.pressed` | `{result, name}` | the kind of the decision and the name pressed, which the package declares; its `position` in the list is left out |
  | `scan.absent` | `{coverage, decision {result}}` | closed words: the scan covered the list and decided empty; its `name` is left out: the first declared name no recorded screen showed, which, over a scan that covered the list, says that every name declared before it is on the account |
  | `scan.screens` | left out | the names each screen showed, in order: what the account holds; its length counts the screens |
  | `scan.positions` | left out | how many positions the scan read: the length of the list |
  | `scan.steps` | left out | one entry per forward swipe: its length counts the screens |

- **The step's own self-test** (fix round 1). A select step's entry in the provenance's steps
  records its mark-time self-test (`steps[].select.self_test`), which holds the same decisions: a
  public recording records it of named members only, `{status, reason?, frames}`, its `frames` as
  the select entry's (no `slot`); a local recording as before. The rest of that entry (the
  declaration as given, the pressed name, the `on_empty` key, when it was marked) is recorded as
  before.
- **A local recording** records the answers' entries and the step's self-test, byte for byte as
  before this section.
- **What is not narrowed.** The answers (`lab.selects`, `lab.cross_check`, `record ready`, `record
  review`) say what the scan read, as before: an agent recording sees it at record time. The
  recording's own state (`recording.json`'s `select.scan`, with its screens and numbers) and every
  refusal's details stay on the machine. The other members of the cross-check and the provenance's
  `warnings` are recorded as before: their details name steps, pages, outcome keys and the frames of
  a step's own, never a screen of a scan, a name read from a list or a count of one.
- **Readers.** No reader of a package reads the cross-check's `selects` or a step's
  `select.self_test`: adoption's review reads of the provenance `source`, `record_id`,
  `cross_check.status`, `warnings[].code` and each step's `click` and `key` `needs_review`
  ([standard-pack-authoring.md](standard-pack-authoring.md), "The
  trial and the two warnings"); admission asks of `provenance` only that it is an object or null;
  `standard-pack check`, a regression case and the Lab's own reads of a package (`lab_run`) read
  nothing of it. A public package passes each as before, and no self-check's verdict changes: what
  it refused it refuses, for a public and a local recording alike.
- **Packages recorded before** keep what they have: nothing refuses a package for the members its
  record holds.
- **What is not changed yet** (a known remainder, which a later slice decides: how a public
  recording gets the bounds of its scan without measuring the account, and what else of the
  recorded list a public package may carry). What still follows the recorded list and lands in a
  public package: the numbers a scan is generated with, which the kernel runs by:
  `select.scan.bounds.max_viewports` (`2V`; `2V + 2` without an end mark, "A scrolling choice:
  straight to the wanted item"), `max_reposition_viewports` (`2V`) and `max_ms` built from them,
  `V` the screens the demonstration showed going forward; the default task timeout (`control.json`
  and the entry task's `timeout_ms`), which adds `max_ms`, and the warning `task_timeout_clamped`'s
  `computed_ms` when it is clamped; the layout's `max_instances`, the most anchors a screen showed
  plus 2, which counts the rows of a list shorter than a screen;
  `select.scan.track.spacing.max_trailing_gap_px`, how far the last forward screen is filled;
  `select.scan.track.spacing.columns`, the most rows across at one place, which, for a grid that
  does not fill a row, is the count held; the pressed row, as the step's own click rectangle and
  executed point give it (`steps[].click.rect`, `steps[].click.executed.point`); the gaps in the
  serial frame ids (`f0001`, …) that `cross_check.self`, `selects`, `warnings` and `endings` and a
  select step's `steps[].select.self_test.frames` name, which follow how many frames the folded
  swipes took; `record_index`, the recording's serial number of a step, not the package's own
  number: its gap to `step` is how many steps were folded before it (in the provenance's steps, its
  select entries and its targets' provenance, and a case's `source.step`); whether `scan.absent` is
  there at all, which says that a declared name was on no recorded screen; and the kind of the
  default's decision on the step's own frames, which, where the default is not the pressed name,
  says whether the default's row is on that screen. The value the Lab measured beside a number
  given in `scan.numbers` (`measured`) stays in the recording and in `record review`'s sheet: the
  declaration carries the given value alone, and no package file holds it.
- **For authors.** Every row a scan reads must read a declared name (`select_name_unread`), so the
  names a select declares are the whole of what a list may show: for a select over a list an
  account holds, the names a public package declares come from the game's public catalogue, never
  from what one account's screen shows.

## A recording's size

Workflow #392 DA-5cd (0.12.67; register §1.437; [display-adapter.md](display-adapter.md) section
12). A recording is made at the base size, the `coordinate_space` every standard package declares
today: 1280×720, whose one home is the contract crate's `STANDARD_PACK_BASE_SIZE` (no package, game
root or `display-layout.json` declares a base of its own the Lab could read). Until this slice a
recording took its first frame's size, so one started on an instance at 3840×2160 silently became
a recording of that size: its presses were sent in device pixels, its boxes cut templates at it,
`record stop` built a package of it, and that package was refused `scale_below_base` on every
smaller instance.

- **`record start`.** On its connection to the Runtime, before the status read and before
  anything is written, the start reads the instance's display as the Runtime last observed it: one
  `InstanceFactSnapshot` of the key `display.frame_extent`
  ([instance-fact-store.md](instance-fact-store.md), "Display facts"), the device frame the first
  frame of the latest contained task run on the instance showed. It is read from the Runtime's
  memory and asks nothing of the device, so it adds no device step; a read the Runtime refuses
  fails the start as a refused status read does, and a fact of another shape than one row `{width,
  height}` fails it `device_error`. A display of another size than the base size (from 0.12.183:
  that is not a pure scale of it either, "On a display that is a pure scale of the base" below) is
  refused `record_display_not_base` (exit 3; actinglab's own line, and `serve --stdio --front mcp`, exit 1
  for every refusal; values `frame_width`, `frame_height` the display's size, `base_width`,
  `base_height` the base size; details `display` and `base`, each `{width, height}`), and nothing
  is asked of the scheduling, so the instance is not held; no session header and no recording are
  written (the session directory holds only the recording lock's own files, which every
  state-writing record command takes first). The answer of a start that goes on names
  `display_last_observed` (fix round 1; `display_extent` before it): `{width, height,
  observed_at_unix_ms}`, the display the Runtime last observed and when (the fact's
  `observed_at_unix_ms`), not the display now; `null` when the Runtime observed none (no contained
  task has run on the device, or the instance has none) or nothing listens. **This check is an
  early warning, not the guard** (fix round 1): the observation is the latest task's, so a display
  changed since is unknown to it, and it is skipped where nothing listens unless a display frame
  was required ("A phone frame for the start"); the guard is the first
  frame's check below. A start refused for a display that was set to the base size since needs a
  task to run on the instance before the Runtime observes it again; an instance whose scheduling is
  paused runs none, so its scheduling is resumed until a task has run, or the recording is started
  on another instance at the base size. The refusal's text says so.
- **The base size in the recording's header** (fix round 1). `record start` writes the base size
  the recording must have in the recording's header, `recording.json`'s `base_size` (`{width,
  height}`; the installed command writes `STANDARD_PACK_BASE_SIZE`, the Lab's
  `RECORDING_BASE_SIZE`). It is a member added with a default and absent when not written, so a
  recording started before fix round 1 reads as before and is byte for byte what it was; the Lab's
  own test fixtures and actinglab's unit tests start recordings without it. A recording the Lab
  re-creates because its session's header exists and `recording.json` does not writes the base size
  in its header as `record start` does (the train's fix round 1).
- **The first frame is checked.** The first frame that enters a recording whose header names a
  base size (any frame while the recording has no size yet: a capture before a press or an
  application operation, `capture --record`, `observe --capture --record`, `record mark --frame`)
  is checked against it before anything of it is kept: another size (another aspect, smaller,
  larger, whether or not the Runtime knew the display) is refused `record_display_not_base`, with
  the frame's size as `frame_width`, `frame_height`, and nothing is written: no frame, no step, the
  header as it was; the recording stays active as it was, and nothing was pressed. A frame of the
  base size enters, and the recording takes its size. A recording whose header names no base size
  takes its first frame's size, as before, but for the paths that press after it (below). From
  0.12.183 a device frame of a pure scale of the base is judged at the base it is stored at (below);
  a frame file (`record mark --frame`, `--sample`, a transition's, `insert_before`'s) is not
  reduced, and one of another size than the base is refused as before.
- **On a display that is a pure scale of the base** (the owner's direction of 12-20, the 16:9 half
  of DA-5, 0.12.183; the coordinator's rulings of 12-20 on recording on a scaled display).
  - *Which displays.* Every display the Lab's map with no rule takes as a pure scale of the base
    the header names: of its ratio exactly or within a pixel ([display-adapter.md](display-adapter.md)
    section 13), not smaller, in its orientation, neither cropped nor turned: 1920×1080, 2560×1440,
    3840×2160, 1600×900, 1536×864, 1334×750, 1366×768 and the like for 1280×720, the set the Lab's
    observation, its stored scenes and an ending's frame already take. A smaller display, another
    ratio and the other orientation stay `record_display_not_base`.
  - *Frames.* Every device frame (`capture --record`, `observe --capture --record`, the frame `do
    --capture --record` takes next, the frames before and after a press of `tap`, `swipe` or
    `long-tap --record` and of `session app --record`) is reduced to the base before anything of it
    is kept, by the frame gate's own map and resample (`lab_scene_on_base`) and encoded RGB8: the
    bytes `observe --capture --with-frame` hands out of the same device frame. Its entry keeps
    `scaled_from`, the device frame's size; the recording's `coordinate_space`, its marks, crops,
    self-tests and package are the base's, the shape of a recording made at 1280×720. A file a
    command writes of such a frame (`capture --record --out`, `do --capture --record
    --next-frame-out`) holds those bytes. The endings, the popup steps and the frames gone through
    again keep their own conversion as before.
  - *The first frame and the start.* A recording on such a display must name its game: without it
    the start (on a display the Runtime last observed at such a size) or the first frame (when none
    was known or nothing listened) is refused `record_game_missing` before any frame is stored.
    The exit code is 1 on actinglab's own line and 2 with `--via`. With a game named, the Lab
    first asks the Runtime how its frame gate maps the instance's frame to the base for that
    game under the display layout rule in effect
    (`DisplayRuleView`, [display-adapter.md](display-adapter.md) section 11, "The rule in effect"):
    the start on its connection, the first frame on a connection of its own. For `capture --record`
    the question names the verified observation's `frame_id` when the Runtime declares
    `runtime-client` 45 or later, otherwise neither frame nor rotation. With `--require-fresh`
    the comparison must pass first: only the second observation supplies both ID and picture.
    A pure scale goes on;
    a translation (a safe area's insets, a factor, a display within a pixel by height) is refused
    `display_map_unresolved` (`translation_unsupported`) at `display_map_build`; the gate's
    refusal with its own outcome; a question that cannot be answered (a Runtime that does not serve
    it, `runtime_operation_unsupported`; a refusal, with its code; an answer that does not read) with
    its own code: such a display is never taken as a pure scale unasked. `do --capture --record`
    asks the same before it writes its marks or presses on such a display, and `observe --capture
    --record` refuses a projection the Runtime made on a translation's scale frame the same way,
    before anything is stored or written. On a display of the base size nothing is asked and a
    recording may name no game, as before.
  - *A change of display.* A device frame of another size than the display the recording's device
    frames were taken on (its first device frame's `scaled_from`, else its size) is
    `record_frame_size_mismatch`, compared by device size: a recording begun on 1920×1080 refuses
    2560×1440 and 1280×720, though every one reduces to the base; `expected` is that display and
    `actual` the frame's, beside the recording's `coordinate_space`. The header gains no member.
  - *Presses.* "Recording while playing", "Coordinates": with `--record` the point is the
    recording's and leaves under the frame's map; the answer's `record.sent_on_device` names the
    device pixels sent.
- **A recording whose frames are not the base size** (`record_size_not_base`, fix round 1; before
  it this was `record_display_not_base`): a recording whose header names a base size and whose
  frames are of any other size, or one whose header names none (started before fix round 1) and
  whose frames show a larger display of the base size's ratio, a pure scale the display adapter
  maps onto the base size (1920×1080, 2560×1440, 3840×2160, …). `record ready` lists it first as
  missing `size_not_base` (an item of the whole recording, `code` `record_size_not_base`) and runs no
  self-check; `record stop` (its dry run, and the regeneration of a stopped recording marked again)
  refuses it with `record_size_not_base` before anything is planned or written, the recording and
  its session staying active and its hold kept; a frame added to it is refused with the same code
  before it is stored; nothing is converted. `record status`, `record frames` and `record archive`
  read it as they read every recording: archive it and record again on a display of the base size.
  A stopped recording whose package was written before and that was not marked again is `packaged`
  and copied as before. A recording whose header names no base size and whose frames are of another
  ratio or smaller than the base size (the Lab's own test recordings) is not refused: it is no
  display of the base size's ratio, and its package keeps the coordinate space of its own frames.
- **Two codes, two causes.** `record_display_not_base`: this instance's display is not the base
  size (from 0.12.183: nor a pure scale of it) (`record start`, the first frame); nothing was
  recorded; record on an instance whose display is the base size or a larger display of its ratio.
  `record_size_not_base`: this recording holds frames that are not the base size
  (`record stop`, `record ready`'s item, a frame added to it); archive it and record again on a
  display of the base size. Both refuse; exit 3 on a `--via` line (the envelope), 1 on actinglab's
  own line and through `serve --stdio --front mcp`.
- **Nothing is sent before the recording is known to take it** (the train of DA-5ab and DA-5cd,
  its rule R4; register §1.436 and §1.437, "Train"). Every path that records asks, before anything
  goes to the device, the one judgement `record stop` makes of the recording (the paragraph above
  this one's), and judges the frame it took as a frame that enters the recording is, whether or not
  that frame is stored:
  - `tap`, `swipe` and `long-tap --record` and `session app --record` judge the recording before
    they capture: one whose frames are not the base size is refused `record_size_not_base` and
    nothing is captured, sent or written, also when the open step is marked and the frame before
    the press would not be stored (the case DA-5cd's fix round left, where the press went first);
    the frame before the press is judged as it enters (stored) or against the recording's size (not
    stored). The train's fix round 1: a frame before the press that would be the recording's first
    is judged, before it is stored, as if the recording already had its size, by the same
    judgement; one it would refuse is refused `record_display_not_base` (its size and the base
    size), nothing stored and nothing sent. So a recording whose header names no base size (begun
    on 0.12.66) no longer takes a first frame of a larger display of the base size's ratio, presses
    on it, and refuses only the frame after the press;
  - `do --capture --record` judges the recording, then captures one frame through the Runtime
    before its press (as `tap --record` captures the frame before its press; it is not stored, the
    Lab operation takes its own; the train's fix round 1: its size is the one the Runtime's
    observation answers, the frame not read back) and judges it, before anything is pressed or
    written; a capture that fails is `device_error`, nothing pressed or written;
  - `observe --capture --record` judges the recording before it captures and the Runtime's device
    frame after it observed, before its frame file or the recording is written.

  Three codes, one cause each: `record_display_not_base`, this instance's display is not the base
  size (from 0.12.183: neither the base size nor a pure scale of it) and the recording has no frame
  yet (`record start`, by the display last observed, and the first frame, on every path);
  `record_size_not_base`, this recording is not at the base size (its
  header's base says so or, without one, `record stop`'s judgement of its frames: `record stop`,
  `record ready`'s item, a frame added to it, every recorded step before it sends anything);
  `record_frame_size_mismatch`, a frame of another size than the recording already has (the display
  changed during the recording; from 0.12.183 compared by the device's size), as before. DA-5ab's
  own checks of a recorded press and a recorded observation against the Lab operation's package
  base (`record_frame_size_mismatch`, [display-adapter.md](display-adapter.md) section 11) are
  replaced by these. Until 0.12.183 a recording on a display that was not the base size stayed
  refused; from it a display that is a pure scale of the base is recorded on, its frames reduced
  (above), and the fourth code, `record_game_missing`, is such a recording that names no game.
- **Still open.** The owner ordered the half of the pure scales (the owner's direction of 12-20,
  above). Recording on a display the rule in effect maps by a translation (a safe area, a factor,
  zones moved apart) stays refused, `display_map_unresolved` (`translation_unsupported`), until the
  owner's word; so does converting a recording made on such a display, or one made before
  0.12.183 on a scaled display (`record_size_not_base`). How far a template cut from a reduced
  frame scores on a native 1280×720 instance is to be measured on real devices.

## Application steps

A step's effect may be an application operation instead of a click (R24): `launch`,
`restart` or `stop` of the application assigned to the instance
(`application-lifecycle.md`); the package never names the application. One step has one
effect.

```
actinglab --json --instance <i> session app <launch|restart|stop|force-stop> --record
actinglab --json --instance <i> session instance app <launch|restart|stop|force-stop> --record
actinglab --json [--instance <i>] record mark [--step <k>] [--frame <png>] [marks…]
          --application <launch|restart|stop|force-stop> [--replace-click]
```

`force-stop` is recorded as `stop`; the verb used stays in `cli_verb`. In the request form
the field is `"application": null | {"action": "restart"}`.

```json
{"index":1,"page":null,"frames":[],"marks":[],"click":null,
 "application":{"action":"restart","cli_verb":"restart","source":"executed",
   "executed":{"request_id":"…","correlation_id":"…","action_id":"…","receipt_state":"completed",
               "application_event_ids":["…","…"]},
   "attempts":[],"needs_review":false},
 "transition":null,"closed":true,"closed_by":"application"}
```

- `source` is `executed` (a completed receipt is on record) or `declared`. `attempts[]`
  holds `{receipt_state, runtime_code, request_id}` of operations without a completed
  receipt (`receipt_state` is the receipt state, or `none` when no receipt arrived) and of
  executions moved aside by `--reopen-step`. `needs_review` stays false: an application
  operation has no "performed with a failure" outcome.
- The application entry step is a step with an application operation and no frame (not a
  separate field; `record status` shows `entry:"any"`). It can only be the first effective
  step; its package operation starts `from:"any"`. `coordinate_space` is set by the first
  frame after it.
- #463 S1-3 (since 0.12.64): on a step with a frame the operation is recorded with the screen
  before it and the screen after it, as a press is ("In the middle of a business" below). The
  entry step has no screen before it and takes none after it: its arrival screen comes from the
  next press's screen before or the next `capture --record`.

### Where the operation lands

| recording | `session app … --record` (device) | `record mark --application` (offline, without `--step` and `--frame`) |
|---|---|---|
| no effective step | Performed: a new application entry step, executed and closed (`closed_by:"application"`). Indeterminate: a new entry step, declared with the attempt, open | a new entry step, declared, open |
| the last effective step is closed and no arrival screen came yet | #463 S1-3: one capture first, as a press takes it, which opens the step the operation lands on (the next row) | `record_application_entry_invalid` (3) |
| open step, no effect (#463 S1-3: with marks or without them) | Performed: the step's effect, executed, the step closed, then the screen after it. Indeterminate: declared with the attempt, open | the step's effect, declared, open |
| open step with a click | `record_step_effect_exists` (3), nothing sent | replaced with `--replace-click`, otherwise `record_step_effect_exists`; a click with an outcome is `record_click_executed` |
| open step with a declared application operation (also one left by an indeterminate result) | the same action is sent (#463 S1-3: no screen is taken before it; the step's frame stands): Performed records the execution and closes the step, Indeterminate adds an attempt. Another action: `record_step_effect_exists` (3), nothing sent | replaced with `--replace-click` (its attempts are kept), otherwise `record_step_effect_exists` |

- With `--frame` (a new offline frame) or `--step k` the operation becomes the effect of
  that step, from its page. A declared effect is replaced only with
  `--replace-click`, which now means "replace the step's effect" (`record_step_effect_exists`);
  an effect with an outcome on record is not replaced (`record_click_executed`).
- `--application` with `--click`, `--click-from`, `--click-guard` or `--click-retry`, and a
  click guard or retry on an application step, are `record_application_with_click` (2); an
  action other than the four is `record_application_action_invalid` (2).
- The entry step has no frame: `--page`, marks, samples and clicks aimed at it are
  `record_step_frame_missing` (3).
- The step rules above read "effect" where they say "click": a device frame on a step whose
  declared application operation has no completed receipt is
  `record_step_click_not_executed`, an offline frame closes such a step
  (`closed_by:"offline_frame"`), `--close-step` accepts it, `--reopen-step` moves the
  execution into `attempts[]`, and a transition (`--transition`, `--to-transition`) follows
  an application step as it follows a click, for example a splash screen captured after a
  restart. `do --capture --record` on a step with an application operation is
  `record_step_effect_exists`.
- Typical use (restart, then the main interface): `record start` (it holds the instance, #463
  S1-7); `session app restart --record` (the entry step, serial 1); `capture --record` of the title
  screen (serial 2), `record mark` of its marks and `do --capture --record` of its click;
  `capture --record` of the main interface (serial 3) and `record mark --page home` of its
  marks; `record stop --dry-run`, then `record stop`. The recorded package is
  `any → restart → title → home`.
- R25: a package with a `launch` or `restart` step must reach the main interface later, a
  step marked `--page home` (its page id is `step_<nn>_home`, which counts as the main
  interface). `record stop` ("Package generation") refuses a recording without it
  (`record_application_without_home`); `record mark` and `session app --record` do not check it. Screens a
  cold start shows only sometimes (a daily notice, an update prompt) are recorded as optional
  steps between the title and the main interface (`any → restart → title → [notice?] →
  home`, see "Optional steps"); the main interface step itself cannot be optional. A failure
  before the main interface is only run again.

### `session app … --record`

- Accepted only with one of the four actions and never with `--dry-run`, global or after
  the command (`record_flag_unsupported`, 2): `session app` does not read `--dry-run`, so the
  recording path offers no dry run. The other gate rules apply (`record_flag_takes_no_value`,
  `record_state_dir_unsupported`). Without `--record`, `session app` is unchanged.
- The record instance and the command instance must agree (`record_instance_mismatch`). The
  recording lock is taken before any Runtime request and held until the result is recorded;
  a busy lock is `record_busy` and nothing is sent.
- Order: #463 S1-3: on an open step the step is planned first (the refusals above capture and
  send nothing), then the screen before, captured immediately before the operation (but on the
  entry step and on a step that already declares the operation); without an open step after a
  closed one the screen before opens the step, which is then planned; the request is the
  `session app` request (`RuntimeClient::control_application`); then the Runtime result
  decides:
  - a completed receipt: recorded, the step closed, then (when it names its `before_frame`: not
    on the entry step) the screen after it; the output is the `session app` output plus `record{status:"application_recorded",
    record_id, step, step_opened, step_closed, application, after, warnings}` ("In the middle
    of a business"; `warnings` as a press's answer holds them);
  - a denied receipt (for example `fixture_execution_scope_forbidden` on a fixture instance,
    or a busy lease): the operation did not run; nothing is recorded and the error is
    returned as `session app` returns it;
  - anything else (a failed receipt such as `application_backend_operation_failed`, or no
    receipt at all): the operation may have run. The attempt is recorded on the planned
    step, which stays open, and the command fails with `record_application_indeterminate`
    (exit 4, `details{runtime_code, receipt_state, request_id, record, runtime_error}`).
    Check the instance, then run the same command again (launch, restart and stop can be
    repeated) or accept the step with `record mark --close-step`;
  - recording fails after the operation was sent: `record_append_failed_after_input` (3)
    with the plan, the effect and the cause.
- **Error codes, not exit codes.** Only `record_application_indeterminate` and
  `record_append_failed_after_input` mean the application operation may have run or did
  run; every other error means it did not run and the recording is unchanged. #463 S1-3: but
  for two things: the screen before, when the command took it, stays recorded; and an error
  whose details carry `after: {after_ms, taken: false}` is a screen after that was not taken
  (the train of stage one: `taken: true` with `captures`, a screen after whose loop a later
  capture stopped, what it took kept and recorded, its `record` the operation as recorded with
  that screen after), the operation having run and been recorded. Several of
  these errors exit with 4 (also the Runtime refusals mapped to `device_error`): tell them
  apart by the error code.
- The v0.9.0 ActingLab ignores `--record` on `session app` and runs the operation without
  recording it: do not use it during a recording. A build without application steps refuses
  the flag with `record_flag_unsupported` before any request.

### In the middle of a business

#463 S1-3 (0.12.64; the owner approved the three-stage blueprint of package making on board #463,
whose stage one plays the business normally, and a business sometimes launches, restarts or stops
the application in its middle; the rules here are the coordinator's). An application operation in
the middle of a business is the open step's effect, as a press is ("Recording while playing"): the
step needs no mark, and the operation is recorded with the screen before it and the screen after
it.

```
session app <launch|restart|stop|force-stop> --record [--after-ms <0..60000>] [--interval-ms <20..1000>]
                                             [--still-ms <0..5000>] [--still-max-ms <0..60000>]
```

All with the global `--json --instance <i>`; `session instance app` the same. Through the Lab's MCP
server (`actinglab-mcp`) they are the tools of the rows `app launch`, `app restart` and `app stop`
with `record`, `after_ms`, `interval_ms`, `still_ms` and `still_max_ms`
([lab-operations.json](lab-operations.json)): these core rows take `record`, the slice's ruling
replacing the coordinator's ruling of 2026-11-11 (L5C-7) that kept it off the core rows, so no flag
of `session app` is an exception to its rows. The Lab's MCP server writes the actinglab command line
from the rows' parameters itself; `lab_ops::apps::App::recorded` (which puts `--record`,
`--after-ms` and `--still-max-ms` on its actinglab child's line) has no caller in the product.
The first MCP server (`actingctl mcp-serve`) stayed unchanged until Workflow #434 LAB-7 deleted
it. The launch of a game is the application launch
only: nothing here presses a launcher icon or reads the home screen but for the frame.

- **The screen before** (round 2 of S1-3, after fix round 2 of S1-1). When the recording has an
  effective step, the screen before is a press's ("Recording while playing"): one frame captured
  as `capture --record` takes it, immediately before the operation, and kept as a press keeps it.
  When no step is open it opens the step the operation lands on. On an open step without marks it
  is the step's live primary frame, the older frame staying in the step, superseded. On an open
  step with marks it is not stored and the stored frame stands (it must be of the recording's
  size, `record_frame_size_mismatch`). The Runtime's reference of the frame, which a press is sent
  with, is not used: an application operation names no frame; a capture whose observation carries
  no frame id is `device_error` all the same, and nothing is sent. On an open step the step is
  planned first, and its refusals ("Where the operation lands") capture and send nothing. A step
  that already declares the operation (an earlier attempt without a completed receipt, or `record
  mark --application`) takes no frame before it: such a step refuses a device frame
  (`record_step_click_not_executed`), and the frame it was declared on stands.
- **The entry step is as before.** On a recording without an effective step the operation opens
  the application entry step, which has no frame: nothing is taken before it or after it, and no
  device is asked for. Its package operation starts `from: "any"`. The next press's screen before
  (or the next `capture --record`) is the business's first screen: it opens the step after the
  entry step and is no screen after it.
- **The screen after.** After a completed receipt that names its `before_frame` (not on the entry
  step, the entry launch run again after an indeterminate one included) the command captures the
  screen until it is still and keeps every capture, as after a press ("Recording while playing",
  "The screen after", the train of stage one): the first capture `--after-ms` after the operation
  (2000 without it), then one every `--interval-ms` (1000 without it), still when the screen has
  not changed for `--still-ms` (2000 without it; 0: the first capture, untested), at most
  `--still-max-ms` after the first (30000 without it), so at most 31 captures by default. Every
  capture is a frame of the step the first opens, the last its live primary frame and the
  operation's `after_frame`; at the bound `still` is `false` and the answer's `record.warnings`
  holds `after_not_still` (the operation recorded, exit 0). A receipt without completion is
  recorded as before (`record_application_indeterminate`, exit 4) and no screen after it is taken;
  a denied one records nothing. A first capture after it that cannot be taken answers its own code
  and class, and the operation and its closed step stand: its details begin with `record` (the
  operation as recorded), `after: {after_ms, taken: false}` and `operation` (the `session app`
  output), then the capture's own members; take the screen with `capture --record`, do not run
  the operation again. A later capture that cannot be taken (the fix round after the train's
  review, as after a press) keeps what the loop took and records it: the captures taken are the
  step's frames, the last of them the operation's `after_frame`, its `after_capture` with
  `unfinished: true` and `still: null`; the command answers the capture's own code and class,
  its message saying that the captures after the operation stopped and how many were kept, its
  details beginning with `record` (the operation as recorded, with that screen after as `after`
  and `warnings`), the loop's `after: {after_ms, taken: true, captures}` and `operation`, then
  the capture's own members; the operation and its closed step stand: do not run it again, and
  take a later screen with `capture --record` only when one is needed. The captures take their
  frames through the Runtime only, as a recorded press does (the fix round after the train's
  review): the command reads no local device configuration (no ADB path) for them.
- **Refused before anything is sent** (exit 2): `validation_failed` with `details{argument,
  reason}`, the same refusals as a press's (the train of stage one: the flags are read and checked
  as a press's are): `--after-ms` outside
  0..=60000, `--interval-ms` outside 20..=1000, `--still-ms` outside 0..=5000 and
  `--still-max-ms` outside 0..=60000 (`after_ms`, `interval_ms`, `still_ms`, `still_max_ms`,
  `range`, with `value`, `min` and `max`), a value of the four that is no whole number
  (`wrong_type`, with `value`: the fix round after the train's review; it was `range`), and a
  bound of more than 120 intervals, `still_max_ms` above 120 times `interval_ms`
  (`still_max_ms`, `range`, with `max` and `interval_ms` in the details), all
  before the recording lock is taken; each of the four without `--record` (`record_only`, by the
  gate of "`--record` on device commands", whose text names `session app`, and by `session app`
  itself). `--dry-run` stays `record_flag_unsupported`.
- **In `recording.json`** (every member absent on the entry step and on every operation an earlier
  build recorded, so that a recording without such an operation is byte-identical to one an earlier
  build wrote): the completed receipt `steps[].application.executed` names `before_frame`, the id of
  the step's live primary frame when it was recorded (what was on the screen); `after_frame`, the
  last capture of its own after loop (when that loop stored nothing, the first frame that opens a
  step after it); and `after_capture: {after_ms, interval_ms, still_ms, still_max_ms, still,
  waited_ms, captures, kept}` (and `unfinished` as a press's), how the screen after was taken, as a
  press's.
- **The answer.** The `session app` output with `record: {status: "application_recorded",
  record_id, record_started_at_unix_ms, step, step_opened, step_closed, application, after: {step,
  frame_id, path, sha256, after_ms, interval_ms, still_ms, still_max_ms, still, waited_ms,
  captures, kept} | null, warnings}` (`after` `null` on the entry step), `warnings` as a press's
  answer holds them: `after_not_still`, then `instance_not_held` or `instance_hold_unread`, `[]`
  when none. `path` is the stored frame: the agent reads the next screen there.
- **`record stop`** still requires a recognition mark on every effective step but the entry step
  (`record_step_without_recognition`, "Pre-checks"): the steps are marked afterwards with `record
  mark --step k`, as a press's are.

In PowerShell 7.3 or later, with the install root `C:\ActingCommand`:

```powershell
$lab = 'C:\ActingCommand\tools\actinglab.exe'
& $lab --json --instance emu-a record start --task-id daily_open
& $lab --json --instance emu-a tap 962 658 --record
& $lab --json --instance emu-a session app restart --record --after-ms 3000
& $lab --json --instance emu-a tap 640 360 --record
& $lab --json --instance emu-a record archive
```

## Key steps

#463 KR-1 (since 0.12.70, [v012-register.md](v012-register.md) §1.449; the owner's ruling on board
#463 that the back key is not recorded while playing and that an agent adds such a step in stage
two or three; the rules here are the coordinator's, in the work order). A step's effect may be a
key in place of a click: the step presses the back key on its page, a key step of
[linear-steps.md](linear-steps.md), "Key steps". The key is declared on the recording after the
fact and never sent while recording: there is no `--record` form of the Lab's `key`, and nothing of
this section sends anything to a device.

```
record mark [--step <k>] [--click-guard <id>] [marks…] --key back [--replace-click]
record mark [--step <k>] --no-key
record mark --optional-after <k> --frame <png> [marks…] --key back [--settle-ms <0..60000>]
```

In the request form `"key": null | {"key": "back"} | false` (absent or `null` changes nothing;
`true` is `validation_failed`, exit 2), and an inserted step's `optional_after.key`
`{"key": "back"}`. Through the Lab's MCP server the row's parameters `key` (`back`) and `no_key`.
Fix round 1: a request's `key` of any other shape (a string, a number, an object with another
member) is `validation_failed` (exit 2) in words that say the three forms and the vocabulary, not
the decoder's.

```json
{"schema_version":"actingcommand.lab-record-mark.v1","step":4,"key":{"key":"back"},
 "click_guard":"ui/title","replace_click":true}
```

- **The word.** The vocabulary is the package's, closed: `back` alone (the kernel's `StepKey`). Any
  other word is refused at the request, before anything is read or written (`record_key_invalid`,
  `word_unknown`, the word in `details.key`).
- **Where it lands**, one effect per step, as an application operation:
  - on a step without an effect the key is its effect, declared;
  - on a step with a click, executed or declared, of any form (a tap, a drag, a long press, a press
    recorded by its point, a click that follows a mark) only with `replace_click`, otherwise the
    refusal of a second effect, `record_step_effect_exists` with `effect: "click"`. Unlike every
    other effect, an executed click is replaced by a key without `--reopen-step`: the click is kept
    whole inside the key as what it replaced (`key.replaced`), and the step's frames (the screen
    before the press, the screens after it) stand; a run presses the key on this page where the
    recording pressed the screen. A key declared again needs `replace_click` (`effect: "key"`) and
    keeps the click the first one replaced;
  - refused, nothing written, `record_key_invalid` (exit 3, `details{step, key_problem,
    outcome}`), one word per cause: the application entry step (`application_entry`), a step whose
    effect is an application operation (`application_step`), a step that holds a choice, a select
    or a choice mark, or a request that gives one beside the key (`holds_choice`), a dropped or
    converted step (`step_not_effective`; a step the recording does not hold stays
    `record_step_not_found`), and a key in one request with a click (a rectangle, a source mark, a
    followed mark, a gesture or a press box: `with_click`), an application operation
    (`with_application`) or a click retry (`with_retry`: a key step declares no retry).
  - Once a step's effect is a key, no other effect lands on it before the key is taken back: a
    click or an application operation that `record mark` declares on it is
    `record_step_effect_exists` with `effect: "key"`, and a select or a choice `record_key_invalid`
    with `holds_choice` (fix round 1: the choice is judged first); on the open step,
    `tap`, `swipe`, `long-tap` and `do --capture --record` and `session app --record` refuse
    with `record_step_effect_exists` (`effect: "key"`) before anything is sent; a device frame
    (`capture --record`) is `record_step_click_not_executed` (`details.effect: "key"`), an offline
    frame closes the step (`closed_by: "offline_frame"`) and `--close-step` accepts it, as a click
    declared and never executed. A transition follows a key step as it follows a click.
- **Beside a fold of swipes** (the train of 0.12.70, [v012-register.md](v012-register.md) §1.449,
  "The train of 0.12.70"; "Folding swipes into a scrolling search"). A key on a swipe folded into
  a press step's scrolling search is the fold's own refusal, `record_scan_invalid` with
  `step_in_fold`, as every mark on a folded swipe: the key's check of a dropped or converted step
  reads the path the recording kept, which a folded swipe is on. A key on the press step that holds
  the fold is `record_key_invalid` with `holds_fold` (its press is the press of a scrolling search:
  undo the fold first), and on one whose scrolling select reads the fold `holds_choice`, the choice
  judged first. The other way round the fold's own rules refuse: a range that holds a key step (a
  step between the two that is no executed swipe) and a press step whose effect is a key (no
  executed tap) are `record_scan_invalid` with `fold_range_invalid`.
- **Which recordings take it.** An active recording, and a stopped one: "Marking after stop"
  refuses a new step, a step operation and an application operation, and a key is none of them,
  so the stopped recording takes it (its `amended_at_unix_ms` is set, and `record stop`
  generates the package again); an executed click is replaced by a key there too, without the
  `--reopen-step` a stopped recording does not take. An archived recording takes no `record mark`
  (`record_session_not_active`): `record reopen` makes it active first.
- **The guard** is the step's click guard, the same member of the request (`click_guard`,
  `--click-guard`), named in the request that declares the key or a later one. Fix round 1 (the
  coordinator's ruling on the independent review; it replaces "the generator picks no guard for
  it"): the generator guards a key step by the one rule it guards a click step and a select step by
  ("Package generation", section 4.3), over the marks the agent drew: the click guard it names
  when that is a mark its page requires and no OCR mark (a template, colour, colour digest, check
  or value-test mark), else its page's first template, else its first colour or colour digest,
  else its first check; the default takes no value-test mark and no text mark. Only "the mark the
  click follows" and "the click's source mark" of a click step's rule have no counterpart, a key
  having no click. It proposes nothing: it is the generator's own rule over the agent's marks. A
  click step whose page gives none of these is pressed as a trusted coordinate; a key has no
  coordinate to trust, so only a key step whose page gives none (a page of text or value-test marks
  alone, with no value-test mark named) is without a guard: then, and only then, `record ready`
  lists it (`key_guard_missing`, its hint `record mark --step k --template <id>=x,y,w,h`) and
  `record stop` refuses it with it among its failed pre-checks (`record_key_invalid`,
  `guard_missing`); the mark that declares the key is not refused for it. The pre-check reads the
  guard the generator will write, so a named guard it passes over (a mark the page does not require,
  such as a member of an `any_of` check) is never met first at admission.
- **Taking it back.** `"key": false` (`--no-key`) removes the key and gives back the click it
  replaced, exactly: `recording.json` is byte for byte what it was before the key was declared, but
  for `updated_at_unix_ms`, which every write sets (on a stopped recording `amended_at_unix_ms` as
  well, "Marking after stop"), and the package generated afterwards is the one generated before, but
  for its generation time. Fix round 1: the click guard is the step's member, not the click's, so
  the key keeps the step's click guard as it was when the key was declared (`key.replaced_guard`,
  before the request that declares it names one) and taking the key back gives it back: a guard
  named with the key or after it goes, the guard the click had comes back, none comes back as none.
  On a step without a key it changes nothing. The train of 0.12.70: while the key stands, the mark
  `key.replaced_guard` names is in use, so `remove` of it is `record_mark_in_use`, as a click
  guard's is, and taking the key back never gives back a guard that names a mark that is gone.
- **An inserted optional step** ("Inserting an optional step after stop") may be closed by the key:
  `optional_after.key` (`--key back` beside `--optional-after`) in place of `click`, exactly one of
  the two: both is `record_key_invalid` with `with_click`, neither `record_optional_after_invalid`
  with `no_effect`, a word outside the vocabulary `word_unknown` (`details.step` the step it is
  inserted after). Its guard is the guard above, by its own marks; another is named afterwards with
  `record mark --step <n> --click-guard <id>`, as a retry or a guard of any inserted step is.
- **In `recording.json`** the step carries `key: {key, declared_at_unix_ms, replaced?,
  replaced_guard?}` only when one is declared, `replaced` the click it replaced, whole, and
  `replaced_guard` the step's click guard when the key was declared (each absent when there was
  none); a recording without a key is byte for byte what it is without this section. A build
  before 0.12.70 refuses a recording that holds one (the step refuses the unknown member,
  `lab_recording_unreadable`); nothing is owed to it.
- **A text mark the replaced click followed** (#463 L2, a click that follows a located-text mark):
  that mark is the click's guard and target and no mark of the click's page (`page_required`).
  While the key stands the step has no click, so it follows nothing, and that mark becomes an
  ordinary mark of the step's page: the page requires its text, so recognising the page, in the
  package and in every self-check, reads that text (an OCR model; without one the page is not
  evaluated), and the default guard above passes over it (no text mark is a guard). A click guard
  that names that mark guards only a click that follows it, so a key replaces such a click only in
  a request that names another guard (`record_guard_family_invalid` otherwise). Taking the key back
  gives the click that follows it back, with its guard, and the mark is the click's again.
- **Generation** (`record stop`, its dry run, its regeneration). The key step's operation is a key
  step of [linear-steps.md](linear-steps.md): `step_<nn>_key`, `from` its page, `to` the page that
  follows it, `key: {"key": "back"}`, the guard above, `expect_after` that page (the next step's;
  the target page when it is the last step with an effect; over a run of optional steps the
  candidates the kernel derives, as after a click), a click's `post_delay_ms`, `optional` when it
  is optional and a page `transition` when it has one; no click, no retry, no input recheck. The
  task's `goal` names its key steps, the answer's `lab.key_steps` lists them (`{step, op, key,
  guard, replaced_click}`, present only then; fix round 1: `guard` the mark the generator guards it
  by) and the step's provenance records `key: {key, replaced_click, needs_review}` (fix round 1:
  `needs_review` that of the press it replaced, `false` without one). The package is admitted by the
  one admission, the source parser and the kernel's rules. A key is an input: after an application
  `stop` it is `record_step_after_stop_invalid`, as a click is.
- **Needing review** (fix round 1, the coordinator's ruling): the frames after a key step come from
  the press it replaced, and replacing that press by a key does not make them trustworthy, so a key
  step whose replaced press is marked `needs_review` needs review still: it is listed in
  `lab.steps_needing_review`, and adoption reads its `key` provenance's `needs_review` as a click's
  ([standard-pack-authoring.md](standard-pack-authoring.md), `review.steps_needing_review`, so its
  recording is not `recording_checked`). `record ready` counts no step needing review, of either
  kind.
- **The readers.**
  - `record status`: the step's `key`, its `click` `null`; `step_state.effect` `key_declared`.
  - `record review`: `kind` `key`; `press` `{key, replaced?, source: "declared", outcome:
    "declared"}`, `replaced` the press the key replaced, answered as a click's press is; `before`
    and `after` the frames of that press; the preview draws the step's marks and no press.
  - `record ready`: no item only a press can have (no `press_point_only`), `key_guard_missing`
    above, and a key is a write of stage two (`material` no longer).
  - `record frames`: `kind` `key`, and `press` the press the key replaced, with its frames.
  - the archive's manifest: the row's `kind` `key`; its frames, outcome and `material.clicks` entry
    those of the press the key replaced, stage one's material.
  - the self-checks: the first decision of a package whose step 1 presses a key is
    `would_press_key` of `step_01_key` with the key `back` on its primary frame; the cross-check
    judges the step's page on its own frames and the arrival after it as after a click; a check of
    a press's place (a click inside its rectangle, inside a followed mark's box) has none to judge.
    Fix round 1 (the coordinator's ruling): the check of optional steps (self-check item 7, c)
    tells two optional steps of a run apart by what closes them, and every pop-up a key closes is
    closed by the same key, so two optional steps closed by the key are one pop-up recorded twice
    (`same_as`) only when they also have one page, the same marks required and forbidden (a copy
    that reuses the first's marks); with two pages, one passing on the other's frames is
    `record_optional_step_ambiguous` (`against: "other_optional"`), as for two clicks of two
    rectangles. A key and a click are never one pop-up.
  - the regression cases ("Regression cases written with the package"): a key step is an effective
    step and has its case, on the frame the press it replaced was sent on while that frame is one of
    the step's live frames (not always its primary frame), or, without one (an inserted step, a key
    declared on a step without a press), on its primary frame.
  - `--drop-step` of a key step before the last is `record_drop_unproven` with (fix round 1, one
    cause, one word) `drop_problem` `key_declared`: the frames stored for it are those of the press
    its key replaced, and nothing on record shows what the key does; take the key back first
    (`--no-key`), and the press it gives back is judged as recorded.

## The frames around a press: `record frames`

#463 S2-13 (0.12.65; the owner on board #463: in stage two the Lab may need to give an agent that
asks the several, or several dozen, frames before and after a press; the rules here are the
coordinator's). `record frames --step <k> [--before <0..100>] [--after <0..100>] [--record-id
<id>]` (MCP `ac_record_frames` with `step`, `before`, `after` and `record_id`) reads the recording
`record status` reads, or the one `--record-id` names (active, archived or stopped), takes no lock,
writes nothing and decodes no frame: it lists what the step table holds. Its sequence is every
frame stored under a step, its page transition's and superseded ones included (an ending's are
not), in the order the frames entered the step table, which their frame ids number: a frame
captured from the device enters when it is captured; a frame attached from a file (a mark's sample,
a page transition's frame, an offline frame, a step inserted after the stop) enters when it is
attached, and its time (`captured_at_unix_ms`, the step table's `recorded_at_unix_ms`) is that
moment, not the moment its screen was captured. `press` is step k's press as its click execution
holds it (`executed_at_unix_ms`, `point`, a swipe's `to_point`) with the frame it was sent on
(`before_frame`), `before` the last `--before` (3 without it) frames before that frame, `after` the
first `--after` (10) frames after it, across step boundaries, `before_total` and `after_total` how
many each side holds, and `offset_ms` a frame's time minus the press's time. A step without an
executed press (an application operation, an entry launch, a step without an effect) has no
`point`: its time and its `frame` are those its application operation's completed receipt names
(`executed_at_unix_ms`, recorded since 0.12.64, and `before_frame`), or `null`, and without a frame
the sides are split at the press's time (a press an earlier build recorded: the frames recorded at
or before it, and after it) or, without a time either, at the step (the frames stored under the
steps numbered below k, and those stored under k and above it), `offset_ms` `null` where there is
no time. Paths are absolute, as the archive's manifest names the files; a frame whose file is not
there is listed with `path: null` and named in the warning `frame_file_missing`, and a press sent
on a capture that was not stored (`sent_on_unstored_capture`) answers the stored frame its step
names and the warning `press_frame_not_stored`, its `after` being the frames after that one
recorded after the press's time (one recorded between them, a mark's sample or a transition's
frame, is `before`); `--before` or `--after` outside 0..=100 (`details{argument, reason:
"range", value, min, max}`), or `--step`, `--before` or `--after` not a whole number
(`details{argument, reason: "wrong_type", value}`, as the waits of a recorded press answer it) is
`validation_failed`; a flag given more than once is its last value, as those waits read theirs;
and a step that does not exist, is dropped or was converted is `record_step_not_found`. A frame a box admits as a step's sample on a draft (#463 S2-5, `source:
recording_frame`, the file and sha256 of the capture it was taken from, which keeps its own place)
is a frame of the step table like any other and enters the sequence when the mark admits it, after
every frame stored before that mark: on a recording marked after its presses it stands among the
`after` of its own step's press, its `captured_at_unix_ms` the moment of the mark. #463 S2-8': a
swipe folded into a press step's scrolling search ("Folding swipes into a scrolling search") is
answered as any step, its `artifact_step` `null`: its frames are the screens of the list.

```json
{"record_id": "…", "step": 3, "artifact_step": 3, "kind": "tap",
 "press": {"at_unix_ms": …, "point": {"x": 962, "y": 658},
           "frame": {"frame_id": "f0006", "path": "…", "sha256": "…",
                     "captured_at_unix_ms": …, "stored_under_step": 3}},
 "before": [{"frame_id": "f0004", "path": "…", "sha256": "…", "captured_at_unix_ms": …,
             "offset_ms": -1830, "stored_under_step": 2}],
 "after": [{"frame_id": "f0007", "path": "…", "sha256": "…", "captured_at_unix_ms": …,
            "offset_ms": 104, "stored_under_step": 4}],
 "before_total": 4, "after_total": 12,
 "warnings": [{"code": "frame_file_missing", "frame_ids": ["f0009"]}]}
```

## Reviewing a recording step by step: `record review`

```
record review [--record-id <id>] [--step <k>] [--no-preview] [--ruler <edges|grid>] [--game <g>]
              [--server <s>] [--locale <l>] [--template-margin-bound <d>] [--state-dir <dir>]
```

#463 S2-2 (0.12.68; the owner approved the three-stage blueprint of package making on board #463:
stage two turns the recorded material into a package offline, the tool hands back the material and
the agent decides; her ruling there: a preview's boxes are rendered onto a copy, and the stored
frames carry no box; the rules here are the coordinator's). Through the Lab's MCP server
(`actinglab-mcp`) it is `ac_record_review` (`record_id`, `step`, `no_preview`, `ruler`, `game`,
`server`, `locale`, `template_margin_bound`, `state_dir`; [lab-operations.json](lab-operations.json),
the row `record review`);
the first MCP server (`actingctl mcp-serve`, deleted by Workflow #434 LAB-7) had no such tool.

- **Which recording, which steps.** The recording `record ready` reads, found by the same function
  (the instance's, or the active, archived or stopped one `--record-id` names; the same refusals),
  read once. Every effective step in the order a run meets them, or with `--step <k>` the step of
  that serial number alone (a step that does not exist, is dropped or was converted is
  `record_step_not_found`, 3, before `record ready`'s checks run; #463 stage two, train: a step
  dropped before the last, #463 S2-7, as the last one, and a step `restore_step` gave back is
  listed again). `steps_total` is how many effective steps the recording has, answered or not.
  With `--step` too the recording's whole readiness is evaluated, its self-checks included, on
  every call, so that the step's `missing` is what `record ready` answers for it: reading a long
  recording step by step runs them once per step.
- **It changes nothing recorded.** It takes no recording lock, reaches no Runtime and writes no
  file of the recording but its previews: the step table, the frames, the crops, the manifests and
  the session header keep their bytes. It does not create the session state directory.
- **Each step**, as the step table holds it; a member the step table does not hold is absent,
  never invented (it holds no note, no frame-change measure of a stored frame and no list of the
  frames of the same screen, so the answer has none of them):
  - `step` (the serial number `record mark --step` takes), `artifact_step` (its number in the
    package), `kind` (as `record frames` and the archive's manifest name it: `tap`, `swipe`,
    `long_press`, `application`, `none`, ...);
  - `before`: the screen the press happened on, the press's `before_frame` as `record ready` names
    it (a click's execution's, else its last attempt's, else the application operation's receipt's),
    else, on a step without a press (the final screen), the step's live primary frame: `frame_id`,
    `path` (the frame's file, absolute, as the manifest names it; `null` when no file is there, see
    `warnings`) and `preview` (the preview's absolute path, or `null`); absent on a step without a
    frame (an entry launch);
  - `press`: what was pressed: a click's `rect` (one pixel for a press recorded by its point, the
    press box once one is drawn), `gesture`, and once performed its `point`, `to_point` (a swipe's
    end; a long press's point again) and `duration_ms`; or an application operation's
    `application` (its action); `source` (the click's, `point`, `swipe`, ..., or the operation's,
    `executed` or `declared`) and `outcome` (`declared`, `executed` or `indeterminate`, as `record
    status` names a click's; an application operation's by the judgement the archive's manifest
    gives its row's `outcome`: `executed` with its completed receipt, `indeterminate` with attempts
    and no completed receipt, since it may have run, and `declared` with neither); absent on a step
    without an effect;
  - `after`: the frame the click's execution or the application operation's receipt names as its
    `after_frame`: `step` (the step it is stored under, the next step; #463 stage two, train: when
    the next step was dropped before the last, #463 S2-7, that dropped step, whose screen the drop
    found the same as the one the next effective step was pressed on; #463 S2-8' fix round 1: on
    the step before a fold, the first folded swipe, under which the list's first screen is stored,
    the screen the press step's sheet lists as that swipe's `before`), `frame_id`, `path`,
    `preview`, and from its `after_capture` `still` (whether the captures after the press found the
    screen still; absent when no stillness test ran) and `waited_ms`; absent where none is named;
  - `between`: the frames stored between the screen before and the screen after, `{frame_id,
    path}`, in the order they entered the step table: those of the step the screen after opened that
    entered after the screen before (the captures of the press's after loop it did not name);
  - `marks`: the step's own marks as stored (a recognize box is the template mark
    `box/<nn>/<x>_<y>_<w>_<h>`; a press box is `press.rect`);
  - `choice` (#463 stage two, train): the step's choice mark as the step table holds it
    (`{marked_at_unix_ms}`, "Marking a choice first"), on a step marked as holding a choice,
    refined or not; absent on every other step. A refined choice's press is `press`, the select's
    click as the step table holds it (`source` `select`; its `rect` the click box the select's
    self-test gave the pressed name on the primary frame, or, without an OCR model, the recorded
    one; the recorded point and its outcome kept);
  - `folded` (#463 S2-8', "Folding swipes into a scrolling search"): on a press step that holds a
    fold, its folded swipes in the fold's order, each `{step, direction, before, press, after}`
    answered as a step's own (`direction` `forward` or `back`; the previews named by the swipe's
    serial number): the first swipe's `before` is the list's first screen, each `after` the screen
    after that swipe. Absent on every other step; a folded swipe is no step of the answer, and
    `--step` naming one is `record_scan_invalid` with `step_in_fold`;
  - `missing`: the step's items of `record ready`, as `record ready` answers them (the same
    function on the same recording, given the game, the server and the locale as `record ready`
    takes them: `--game`, `--server` and `--locale`, read and refused as `record ready` reads and
    refuses them, else the recording's, and for game and server the Lab's instance configuration's
    and the installation's). A part not known is an item of the whole recording, on no step, and
    then no self-check runs: a recording without a locale of its own is reviewed with `--locale`
    for a self-check's refusal to reach the step it names. #463 stage two, train: every item of
    `record ready` that names the step is the step's, a pre-check's (#463 S2-6's
    `select_unrefined` among them) or, once no pre-check fails, each failure of each self-check
    (#463 S2-1c); an item that names no step (a part of the identity, an ending's, a template's
    crop, the package as a whole) is no step's. Since a failed pre-check runs no self-check, a
    step's self-check items appear once the recording fails no pre-check;
  - `warnings` (#463 RM-1, 0.12.72): the warnings `record_template_near_threshold` of `record
    ready` whose `record_index` is the step's ("Self-checks", item 11), as `record ready` answers
    them with the `--template-margin-bound` it is given; absent when there is none, so that every
    other step is answered as before. #463 SC-1 fix round 1: and, at a select step, the warnings
    `record_select_page_passes_after_press` of `record ready` whose `record_index` is the step's
    ("Self-checks", item 8), as `record ready` answers them, in its order.
- **Warnings.** `warnings` is `[]`, or `[{"code": "frame_file_missing", "frame_ids": [...]}]`
  naming once, in the order the answer gives them, each frame whose file is not where the manifest
  names it, as `record frames` answers it; such a frame's `path` is `null`, with `--no-preview`
  as without it. Without `--no-preview` a screen before or after whose file is not there cannot
  be drawn: it is refused as a frame that does not match (below).
- **The previews.** Without `--no-preview`, each screen before and each screen after is written as
  a PNG under the recording's `lab/preview/`, named by the step's serial number and the role:
  `s<nn>-before.png`, `s<nn>-after.png` (two digits, more above 99), never under `frames/` or
  `crops/`. A preview is a copy of the stored frame, decoded from its file once its bytes matched
  their sha256, with drawn on it, by plain pixel writes: on the screen before every box the step
  declares, each mark's region (a recognize box green `#00ff00`, every other mark blue `#00a0ff`)
  and the press box (orange `#ff8000`: the click's region when it is no recorded point, and a
  drag's end region when that is none either), two pixels thick inside the rectangle, then the
  press in magenta `#ff00ff`: a cross and a ring at a tap's point, an arrow from a swipe's start to
  its end, a ring at a long press's point, the ring's radius a fortieth of the frame's shorter side
  and at least six pixels; on the screen after the boxes of the step it is stored under, and no
  press. Every frame a preview is drawn on is read and its sha256 checked before any preview is
  written: one whose bytes do not match is `record_frame_hash_mismatch` (3), as every read of a
  stored frame answers it, and no preview is written. Each is written through a temporary file and
  a rename, so that two reviews at once leave no torn file; every review writes the previews it
  answers anew, over those of an earlier one, and the tool never removes a preview (one of a step
  not answered, or dropped since, stays where it is, and no answer names it). The boxes exist only
  on the previews: no stored frame is written. #463 S1-R (0.12.74): with `--ruler <edges|grid>`
  (MCP `ruler`) every preview carries that ruler under its boxes and its press and is written
  beside the plain previews under a name that says it is ruled,
  `lab/preview/s<nn>-<before|after>-ruled-<edges|grid>.png`, never over
  `s<nn>-<before|after>.png`, so that a ruled preview is never taken for the plain preview of the
  same step and a preview without the ruler keeps its name and its bytes; the answer adds `ruler`
  and nothing else ("A ruler on the pictures a recording hands back"). #463 PRIV-3: a call with
  `--ruler` writes only the ruled previews; the plain previews are written only by a call without
  `ruler`. `--ruler` beside
  `--no-preview`, which draws no copy, is `validation_failed` (`details{argument: "ruler", reason:
  "previews_only"}`) before anything is read.
- **Through MCP and `--dry-run`.** A long recording's answer may outgrow the MCP server's budget:
  it is then written whole to the server's export directory with `answer_exported`; `steps_total`
  says how many steps there are, and `--step` reads them one at a time. Under actinglab's
  `--dry-run`, `--no-preview` writes nothing (`no_effect`) and the form without it is refused
  `dry_run_unsupported` before the recording is read, its alternative `record review --no-preview`.

```json
{"record_id": "…", "session": "active", "steps_total": 4,
 "steps": [{"step": 1, "artifact_step": 1, "kind": "tap",
            "before": {"frame_id": "f0001", "path": "…/lab/frames/<sha256>.png",
                       "preview": "…/lab/preview/s01-before.png"},
            "press": {"point": {"x": 28, "y": 28}, "rect": {"x": 28, "y": 28, "width": 1, "height": 1},
                      "source": "point", "outcome": "executed"},
            "after": {"step": 2, "frame_id": "f0004", "path": "…", "preview": "…/lab/preview/s01-after.png",
                      "still": false, "waited_ms": 300},
            "between": [{"frame_id": "f0002", "path": "…"}, {"frame_id": "f0003", "path": "…"}],
            "marks": [],
            "missing": [{"order": 1, "step": 1, "artifact_step": 1, "frame_id": "f0001",
                         "what": "page_recognition", "code": "record_step_without_recognition",
                         "hint": "record mark --step 1 --template <id>=x,y,w,h"}]}],
 "warnings": []}
```

## A ruler on the pictures a recording hands back

#463 S1-R (0.12.74; the owner's ruling on board #463 that the tool hands back the material and
proposes nothing; the rules here are the coordinator's). An author reads a box's corners off a
picture of a stored frame and writes them into `record mark` (`--box`, every rectangle flag); a
ruler drawn on the picture lets it read them instead of estimating them by eye. It is observation
only: the tool measures nothing for the author and proposes no box.

- **Which pictures, and their space.** The Lab hands an author two kinds of picture of a
  recording's frames: `record review`'s previews, copies of the stored frames written under
  `lab/preview/`, and `record frames`' listed frames, the stored frames themselves, by their paths.
  A preview is the stored frame decoded at its own size, so every picture's pixels are the stored
  frame's own pixels: the space `record mark` takes a box's corners in (the step's primary frame,
  the recording's coordinate space; "Drawing a box") and the step table holds a press's point in.
  The ruler's numbers are in that space; the answer names it `frame_pixels`.
- **`record review` only.** The ruler is drawn on `record review`'s previews, which it writes
  already; a ruled preview is what an author reads coordinates from. `record frames` takes no
  ruler: it reads only, writes and decodes nothing and is listed and gated as reading only
  ("The frames around a press"), exactly as before this section (the coordinator's ruling on the
  review of #463 S1-R). An author who wants a ruled picture of a step's screens asks `record
  review --step <k> --ruler <edges|grid>`.
- **The parameter.** `--ruler <edges|grid>` (MCP `ruler`) of `record review`, a closed list
  ([lab-operations.json](lab-operations.json), `enum:edges|grid`); absent, no ruler. Another word
  is refused: through MCP and `serve --stdio` by the closed list's rule of every such parameter,
  before anything is sent; on actinglab's command line, which hands the flag on as written, by the
  command before anything is read, as `record mark` answers another word of its closed list
  `--transition` on that line (`validation_failed`, its text naming the words and the word given).
- **What is drawn**, on a copy only, before the boxes and the press, so that they stay on top; a
  mark that falls outside the frame is left out, so a frame under 100 pixels, or under 50, takes
  what fits, whatever its bytes a pixel:
  - `edges`: along the top edge a tick down from it at every multiple of 50 pixels of `x`, 6 pixels
    long, and at every multiple of 100 one 12 pixels long; along the left edge the same across from
    it at the multiples of `y`; beside each longer tick its number (`100`, `200`, …): on the top
    edge its first pixel 4 pixels to the right of the tick and 2 below the edge, on the left edge 4
    pixels below the tick and 2 right of the edge. A number that would not lie wholly inside the
    frame is left out, so that no cut number is read. The digits are a built-in bitmap font, three
    cells wide and five high, each cell 2 pixels square, one empty cell between two digits (no
    drawing crate, no font file). Each tick and each digit is drawn dark (`#000000`) over a light
    halo (`#ffffff`, every pixel next to it, diagonals too), so that it reads on a light and on a
    dark frame.
  - `grid`: the same, over a line one pixel thin across the whole frame at every multiple of 100
    pixels, both ways, in dashes of 4 pixels, dark first and light in turn.
- **Copies only.** The stored frames, their hashes, the step table and the archive's manifests are
  never written; what `record stop`, `record ready` and `record mark` read is unchanged, and no
  offline tool reads a ruled picture as a frame of its own accord (a scene, a template's source, a
  case are read from `frames/`, `crops/` or a file the agent names): a ruled picture is for
  reading, and where a frame is given (`--frame`, `--sample`, a scene) the agent gives a stored
  frame's `path`, never a preview. **A ruled preview's name says it is ruled**: it is written in
  the same directory as the plain previews, `lab/preview/`, as
  `s<nn>-<before|after>-ruled-<edges|grid>.png` (`s01-before-ruled-grid.png`), beside and never
  over the plain preview of the same step, `s<nn>-<before|after>.png`, so that it is never taken
  for that preview and a review without the ruler keeps its names and its bytes; it is written as
  every preview is (every frame read and its sha256 checked before any preview is written, atomic
  writes, written anew by every call, removed by none). #463 PRIV-3: a call with `ruler` writes
  only the ruled previews, never a plain one; the plain previews are written only by a call
  without `ruler`. Under actinglab's `--dry-run` a ruled
  review is a review with previews, refused `dry_run_unsupported` as such.
- **What the answer says.** With a ruler, `record review`'s answer adds `ruler`, and its previews'
  paths are the ruled names, and nothing else: `{kind, space, tick_px, long_tick_px, number_px,
  top_numbers, left_numbers, line_px?}`, its word, `frame_pixels`, 50, 100, 100 (the numbers'
  spacing, the first at 100), `x` (what the top edge's numbers are), `y` (the left edge's), and on
  `grid` 100, the lines' spacing (absent on `edges`).
- **Without the parameter** every preview, its name, the answer (no `ruler` member) and every file
  is byte for byte what it was; `record frames` answers and writes exactly as before in every
  case.

```json
"ruler": {"kind": "grid", "space": "frame_pixels", "tick_px": 50, "long_tick_px": 100,
          "number_px": 100, "top_numbers": "x", "left_numbers": "y", "line_px": 100}
```

## Optional steps

A step whose screen a run does not always show (a daily notice, a reward pop-up, an update
prompt) is marked optional (Workflow #339). The package skips an optional step whose page
does not appear: its page is not recognized, its effect is not executed and nothing is
recorded for it. After the page that follows a run of optional steps is first seen, the
package keeps watching for a late optional page for `settle_ms`. `record stop` writes
`"optional":{"settle_ms":S}` on the operation of an optional step and checks the optional
pages against the screens a run may show instead ("Package generation").

```
record mark [--step <k>] [--frame <png>] [marks…] [--click … | --click-from <id>] [--click-retry <n>]
            --optional [--settle-ms <0..60000>]
record mark [--step <k>] --not-optional
```

- `--optional` applies to the step the command targets, as marks do: `--step k`, the step a
  new `--frame` opens, or the open step. Without `--settle-ms`, a step that is not optional
  yet takes 2000 ms and an optional step keeps its value. `--not-optional` clears it;
  clearing a step that is not optional changes nothing.
- They go in one command with the step's marks, samples, page and click. Combined with
  `--transition` or a step operation (`--drop-step`, `--reopen-step`, `--close-step`,
  `--to-transition`) they are `validation_failed` (2), as are `--optional` with
  `--not-optional` and `--settle-ms` without `--optional`.
- Request form: `"optional": null | true | false` and `"optional_settle_ms": null | n`;
  `optional_settle_ms` needs `"optional": true` (`validation_failed`, 2).
- The step is checked after its effect is applied, and a refusal writes nothing:

| code | exit | when |
|---|---|---|
| `record_optional_settle_invalid` | 2 | `--settle-ms` above 60000 (`details{settle_ms, max_settle_ms}`) |
| `record_optional_first_step` | 3 | the step is the first effective step: the package starts from its page; start the recording one screen earlier |
| `record_optional_application` | 3 | the step has an application operation, also one declared in the same command or added to an optional step: there is no conditional restart |
| `record_to_transition_invalid`, reason `optional` | 3 | `--to-transition n` on an optional step: a transition must be seen |

- `session app <verb> --record` and `session instance app <verb> --record` that would land on
  an optional step are refused with `record_optional_application` (3) while the step is
  planned, before any Runtime request; nothing is sent and the recording is unchanged.
- Whether an optional step is the last step, or the main interface after a restart, is
  checked by `record stop` ("Pre-checks"), not by `record mark`; `record stop` also refuses an
  optional page that passes where it is absent and a next page that passes under a pop-up
  ("Self-checks", item 7). Run `record stop --dry-run` before the final stop.
- `recording.json`: the step carries `"optional":{"settle_ms":2000,"marked_at_unix_ms":…}`;
  `marked_at_unix_ms` is set when the step becomes optional or its settle changes. A step
  without it has no `optional` key, so a recording without optional steps is byte-identical
  to one written by a build without them, and older recordings are read unchanged.
  `step_state` and the steps of `record status` show `optional: null | {settle_ms}`; the
  success status stays `marks_recorded`.
- Builds without optional steps (#336 L3 and L3b) refuse the flags (`record mark does not
  accept: --optional`) and a request with `optional` (unknown field), both exit 2 with the
  recording unchanged, and cannot read a recording that has an optional step (unknown
  field). Do not mix builds during a recording.

### Inserting an optional step offline

A pop-up that did not appear while recording is inserted from a whole frame of it with the
recording's size, taken from:

- `capture --out <png>` on a day the pop-up appears, or
- the frame of a failed run kept in the actingd evidence store (a PNG such as
  `artifacts/<nn>/artifact_<id>.png`).

Right after the effect of the step before it was executed:

1. `record mark --frame <popup.png> --template … --click … --optional [--settle-ms n]`: the
   previous step has its effect, so the offline frame opens a new step.
2. `record mark --close-step`: the offline step declares a click that was not executed, and
   `capture --record` would refuse it (`record_step_click_not_executed`).
3. `capture --record` of the next screen.
4. A second copy of the same pop-up from the same PNG also needs `--close-step` first: an
   offline frame byte-identical to the open step's primary frame does not open a new step
   (it targets that step). The copy takes the first copy's marks with `--reuse <id>` and
   the same click rectangle (#463 KR-1 fix round 1: or, closed by the key, the key and only the
   first copy's marks, "Key steps").

An active recording appends its steps with new serial numbers. #463 R4: a pop-up found missing
after the recording is inserted after the stop, from its frame, without recording again
("Inserting an optional step after stop", below). #463 R2: a screen that ends the business another
way after its last press (for example too little balance) is no pop-up: it is added after the stop
as an ending, from its frame, without recording again ("Endings").

### Inserting an optional step after stop

#463 R4 (since 0.12.63, [v012-register.md](v012-register.md) §1.388; the owner's rule two on board
#463: only the main path is recorded, and what a run meets later is added from that run's frame
without recording again). A pop-up that a run meets after the press of step k and after which the
path goes on (a daily notice, a reward) is taken by the stopped recording as an optional step after
step k's effect and before the step that follows it:

```json
{"schema_version":"actingcommand.lab-record-mark.v1",
 "optional_after":{"step":1,"frame":"D:\\frames\\notice.png","samples":[],"page":"notice",
   "add":[{"id":"ui/notice_title","family":"template","region":{"x":480,"y":200,"width":320,"height":40}}],
   "reuse":[],"click":{"region":{"x":600,"y":520,"width":80,"height":40}},"settle_ms":2000}}
```
```json
{"schema_version":"actingcommand.lab-record-mark.v1","remove_inserted":3}
```

- **The members.** `step`, the step k after whose effect the run met the pop-up (its serial number,
  as `record status` shows it). A run that stopped on the pop-up
  (`contained_task_linear_unrecorded_screen`) names that step by `pack_operation_id`,
  `step_<nn>_click` or `step_<nn>_select`, where `nn` is its number inside the package, which
  differs from its serial number once a step was inserted after the stop or dropped (fix round 2).
  The one way from the first to the second: in `record status`, find the row whose
  `artifact_step` is the number `nn` (`02` is 2) and take its `index`. `frame`, the pop-up's screen, a PNG file on the
  caller's machine;
  `samples`, more frames of it; `page`, its page's name (a step's grammar); `add` and `reuse`, its
  marks, as a step's; `click`, the click that closes it, as a step's `click` (declared, never
  executed: it is the click the package presses); `settle_ms`, its settle (0..60000, default 2000).
  #463 KR-1: `key`, `{"key": "back"}`, the back key that closes it, in place of `click`, exactly
  one of the two ("Key steps").
  The command form is `record mark --optional-after <k> --frame <png> …`: `--optional-after` makes
  `--frame`, `--sample`, `--page`, the marks, `--reuse`, the click flags and `--settle-ms` the
  inserted step's. `record mark --remove-inserted <n>` gives the inserted step `n` up. The MCP tool
  `ac_record_mark` hands the request form to this command unchanged.
- **Alone.** The request names nothing else (`with_other_change`, `details.members`): a retry or a
  click guard is added afterwards with `record mark --step <n>`, as on any step after stop.
- **Its frames** are admitted as an ending's ("Endings", "Where the frame comes from"): stored
  content-addressed in the recording, of the recording's size, a pure scale converted with
  `scaled_from` kept, any other size `record_frame_size_mismatch`. Take the frame from the run's
  pinned frame as an ending's: `run evidence <request_id>`, then `material <ref> --out <dir>`.
- **The step.** It takes the next serial number and `inserted_after`, the recorded step it runs
  after: k, or, when k is itself an inserted step, the recorded step k runs after, whose run the new
  step joins (the order inside a run of optional steps is free, [linear-steps.md](linear-steps.md),
  "Optional steps"). Several steps inserted after one step run in the order they were inserted. It is
  closed as `--close-step` closes a step whose click was declared and never executed
  (`closed_by: "author"`), and optional with its settle; its marks, click and page then go through
  the marks flow of `record mark --step <n>`: every mark is self-tested on its frames
  (`record_mark_rejected`), the click and optional rules hold, and nothing is written when one
  fails. Afterwards the step takes marks, samples, a transition, a retry or a guard as any step of a
  stopped recording; `--not-optional` on it is `clears_optional` (a step never recorded on the path
  stays optional).
- **`record stop`** generates it in its place: the package numbers it, its page and operation
  (`"optional": {"settle_ms"}`) come between step k's and the next step's, and every check of an
  optional step applies ("Pre-checks", self-check item 7): a page that passes where the pop-up is
  absent (`record_optional_step_ambiguous`) and a next page that passes under the pop-up
  (`record_optional_skip_target_insensitive`) are refused with their own codes and nothing is
  written. Its step provenance adds `inserted_after`. A run that shows the pop-up after step k's
  press presses its click and goes on; one that does not show it goes on after the settle, as
  before.
- **Giving it up** (`remove_inserted`) drops the step as `--drop-step` drops one: it stays in the
  file with its frames, its marks free their ids, and the next `record stop` generates the package
  it generated before (but for its generation time). A mark of it that another step, a transition or
  an ending reuses, or another page forbids, is `record_mark_in_use`.

`record_optional_after_invalid` (exit 3, `details{step, optional_after_problem, outcome}`) refuses
the command and nothing is written:

| `optional_after_problem` | when |
|---|---|
| `recording_active` | the recording is active: a step is inserted, or given up, after `record stop` |
| `with_other_change` | the request names another member beside `optional_after` or `remove_inserted`, or both of these (`details.members`) |
| `step_unknown` | `step` names no step of the recording, or a dropped or converted one |
| `step_last` | `step` names the last step: nothing is pressed after it (a screen after the last press is an ending) |
| `step_application` | `step` names a step whose effect is an application operation |
| `no_marks` | the inserted step adds and reuses no mark |
| `no_effect` | #463 KR-1 (in place of `no_click`, one cause): the inserted step declares no effect, neither a click nor a key; one that declares both is `record_key_invalid` with `with_click` ("Key steps") |
| `clears_optional` | `optional: false` (`--not-optional`) on an inserted step |
| `not_inserted` | `remove_inserted` names no inserted step that is not given up yet (`details.inserted`, the ones there are) |

A page name off its grammar is `validation_failed` (2) and a settle above 60000
`record_optional_settle_invalid` (2), as for a step.

### Inserting a press before a step after stop

#506 T2 (since 0.12.109). A press of a control that stays on its page (a "+", the maximum of a
quantity, [linear-steps.md](linear-steps.md), "Pressing on one page" and "The maximum") is added to
a stopped recording on the page of its recorded step k, before k's effect: `record mark
--insert-before <k> --frame <png> --template|--color|--reuse … --click x,y,w,h --maximum` (or
`--presses <n>`, 1..1000); the request form's `insert_before` `{step, frame | frame_id, add, reuse,
click, presses}` takes a frame the recording stored by `frame_id` too, `presses` a number or
`{"maximum": true}`. It stands alone; its frame is of the recording's size; its marks (the control)
are self-tested on its frame and on step k's live frames; its click presses once (no gesture). The
step takes the next serial number, `inserted_before` and `presses`, and no page of its own: `record
stop` generates it as `step_<nn>_press`, from and to k's page, guarded by its own marks, between
the operations of the steps before k and of k, its provenance with `inserted_before`, `presses` and
`click.needs_review: true`, and lists it in `lab.steps_needing_review` (its screens after the
presses were never recorded, so adoption does not count the recording as checked). `record mark
--remove-inserted <n>` gives it up as an optional step is given up, and the next `record stop`
generates the package it generated before.

`record_insert_before_invalid` (exit 3, `details{step, insert_before_problem, outcome}`) refuses the
command and nothing is written: `recording_active`; `with_other_change` (`details.members`);
`step_unknown` (k is no step recorded on the path, or, at `record stop`, a press step's step is no
longer the next step on the path); `step_first` (no step before k enters its page); `step_application`;
`no_marks`; `no_effect` (no click). A frame given both ways or neither, a missing `presses` and a
gesture are `validation_failed` (2).

### Declaring a loop after stop

#506 T3 (since 0.12.109). A stopped recording declares a bounded loop ([linear-steps.md](linear-steps.md),
"A bounded loop") over steps of its path: `record mark --loop-first <a> --loop-last <b>
--rounds-at-most <n> --round-ms <ms>` and optionally `--continue <mark>`; the request form's `loop`
`{first, last, rounds_at_most, round_ms, continue}` (1..1000 rounds, 1..1800000 ms, otherwise
`validation_failed`, 2). It stands alone and replaces any loop the recording held; `record mark
--remove-loop` (`remove_loop: true`) gives it up. The recording takes only the member `loop`, absent
on a recording without one. a and b are steps recorded on the path, and the step after b shows a's
screen again and presses on to leave it: `record stop` generates the entry task's `loop` from a's
operation to b's, `continue` present on the mark's target, and that step takes a's page (its name
and the marks it requires and forbids; `record status` shows `loop_page_of: a` on it); its own marks
are not generated, so one that anything else names, or (#482 R1) that declares a reading, is
`record_mark_in_use`. The default task timeout
grows by (`rounds_at_most` − 1) × `round_ms`. At the declaration a's page is self-tested on that
step's live frames (`record_mark_rejected`, reason `loop_page_mismatch`, otherwise), and the
kernel's loop rules the recording decides are refused by their words, `record_loop_invalid` (exit 3,
`details{step, loop_problem, outcome}`), nothing written: `recording_active`, `with_other_change`,
`not_declared`, `loop_bounds`, `loop_page`, `loop_last`, `loop_rounds`, `loop_condition`,
`loop_member`, `loop_optional`, `loop_scan_end_absent` (#482 L1, in place of `loop_select_on_empty`:
a is a select step that scrolls straight to the wanted item without an end mark, which never reads
its list to an end, the kernel's `loop scan_end=absent`), `loop_empty_first` (LAB-SELECT-B:
`empty_ends_run: true` and a is no select step), `loop_first_retry`,
`loop_continue`. `record stop` judges them again; the kernel's other rules are its admission's
(`record_artifact_admission_failed`).

#482 L1 (since 0.12.110): a select step a (fixed slots, or a scan with its end mark) opens each
round, with or without `--continue`: its decision is the round's condition, and an empty one ends
the loop, the step after b deciding on that frame and the run going on to its usual end. `record
stop` generates a's select without `on_empty` and without its `scheduling_outcome` mapping (its
`on_empty_key` in `lab.selects[]` and the provenance is `null`, and no rule of the key holds for it);
an empty first decision at step 1 is `{status: "would_end_loop", operation_label, frame|frames}`,
and `record review`'s `when_absent.run` of such a scan `ends_loop`. A recording without a loop, or
whose loop does not open at a select, generates the bytes it generated before.

LAB-SELECT-B (request form only; no flag): the loop may say that a's empty decision ends the whole
run, `loop.empty_ends_run: true`, the kernel's LOOP-EMPTY ([linear-steps.md](linear-steps.md), "A
bounded loop", item 3 of "A round"). `record stop` then generates a's select as any select that ends
a run: with `on_empty` and its `scheduling_outcome` mapping on a's page, the loop page; its key is
`on_empty_key` or `<task_id>_not_found` and keeps every rule of the key ("Selecting in a list":
`on_empty_key_reserved`, `on_empty_key_taken`, `on_empty_key_of_ending`, refused when the select is
declared on the stopped recording and again at `record stop`); `on_empty_key` in `lab.selects[]` and
the provenance is that key; an empty first decision at step 1 is `would_end_empty` with the key, and
`record review`'s `when_absent.run` of such a scan `ends_normally`. A run whose a decides empty, in
any round, ends there with the key and runs no step after the loop. A package of it needs `package`
40 (LOOP-EMPTY); `record stop` writes no revision. Without the member (or with `false`) a's empty
decision ends the loop as above, and the package is the one generated before, byte for byte; a key
given on a's select is then still read by nothing. `empty_ends_run: true` where a is no select step
is `loop_empty_first`.

#482 R2 (since 0.12.112): the loop may name the readings each round reads for itself
([linear-steps.md](linear-steps.md), "What a round reads"): `--loop-reads <id,…>` beside the four
loop flags, the request form's `loop.reads` (1 to 16 ids, otherwise `validation_failed`, 2;
`reads: null` is none). Each id is a reading's `id` (#482 R1, "Reading a number"), not its mark's.
`record stop` generates them in their order as the entry task's `loop.reads`, the form a package
writes by hand. The kernel's rules of `reads` are refused at the declaration and again at `record
stop`, `record_loop_invalid`, `details.reading_id` naming the entry: `loop_reads_first` (a is no
select step); `loop_reads_duplicate` (an id named twice); `loop_reads_mark` (no reading the package
declares: no mark's reading has the id, or its mark is not generated, a mark of a dropped step or
of the step after b); `loop_reads_page` (the reading's mark recognizes another page than a's: an
own mark of a, or of a press step whose page is a's, recognizes it; `details.step` the mark's step).
The last two are the kernel's `loop_reads_mark`. The kernel's `loop_reads_agreement`,
`loop_select_fact` and `loop_reads_substitute` cannot fail on a recording: its readings ask no frames
to agree and its selects' policies read only the dispatch's values. A loop without `reads`
generates the bytes it generated before.

### Going again after stop

LINEAR-AGAIN (Workflow #482; [linear-steps.md](linear-steps.md), "Going again"). A stopped
recording declares the block of its path that a run goes through again when a round of it comes
back to the page it starts on without taking: `record mark --again-first <a> --again-last <b>
--again-at-most <n> --again-settle-ms <ms>` and optionally `--again-frame <png>`, repeated; the
request form's `again` `{first, last, at_most, settle_ms, frames}` (`at_most` 2..10, `settle_ms`
0..60000, all four required; `frames` PNG files on the caller's machine). It stands alone and
replaces any again the recording held; `record mark --remove-again` (`remove_again: true`) gives it
up, and the next `record stop` generates the package it generated before. The recording takes only
the member `again` `{first, last, at_most, settle_ms, frames?}`, absent on a recording without one,
which is then byte-identical to one an earlier build wrote; its frames are stored as an ending's
are (content-addressed, of the recording's size, a pure scale converted with `scaled_from`, role
`again`), and `record status` shows it.

a and b are serial numbers of steps with an operation on the path, a not after b; a may be a press
step inserted before a step ("Inserting a press before a step after stop"), and the block's page P
is the page a presses on. `record stop` generates the entry task's `again` `{first, last, at_most,
settle_ms}`, a's and b's operations; nothing else of the package changes and no `scheduling_outcome`
mapping is added (a run in which no round took fails `contained_task_again_rounds_exhausted`, which
has no key). Without `--timeout-ms` the default task timeout grows by (`at_most` − 1) × (the
default timeout computed over the block's steps alone + `settle_ms`). The kernel's rules the
recording decides are refused at the declaration and again at `record stop`, `validation_failed`
(exit 2, `details{step, again_problem}`), nothing written: `with_other_change` (`details.members`),
`recording_active`, `not_declared` (`remove_again` without one), then the kernel's words in its
order: `again_bounds` (also b the last step, which has no operation), `again_page` (a the
application entry step, or pressing on the last step's page), `again_last`, `again_member` (an
application step, or a select step generated with `on_empty`, in the block), `again_optional`,
`again_retry`, `again_transition`, `again_loop`, `again_rounds` (also `at_most` outside 2..10),
`again_settle` (also `settle_ms` above 60000). The kernel's other rules, a settle below the task
timeout among them, are its admission's (`record_artifact_admission_failed`).

`record stop`'s cross-check (self-check item 4, after its other judgements) judges P with the
evaluator of item 4. On every frame given with the again P matches, otherwise
`record_step_self_mismatch` with `reason` `again_page_mismatch` (`details{step, record_index,
frame_id, page, failed, forbidden_passed}`): a notice over the screen covers P's mark, and a run
would not see such a round come back. On the frames recorded after each press of the block (a
step's page transition's frames, and the next step's own frames where that step is not on P) P
does not pass, otherwise `record_step_self_mismatch` with `reason` `again_page_passes_after_press`
(`details{step, record_index, frame_step, frame_record_index, frame_transition, frames, page}`):
a run would take that screen for a round that did not take. An undetermined judgement (OCR without
a model) is the warning `again_not_evaluated` and makes the cross-check `partially_evaluated`. The
result is the cross-check's `again{page, first, last, frames[{frame_id, result}], after_press[{step,
frame_step, frame_transition, result}]}`, present only with an again. Check with `record stop
--dry-run` after declaring it. A package with an again needs `package` 45
([component-interfaces.md](component-interfaces.md)); `record stop` writes no revision.

A press on P before each round (a refresh of the list) is a press step inserted before a
(`--insert-before <a> --presses 1`, which needs a step before a that enters a's page), and the
block is declared from that press step.

## Recording lock

Every state-writing command (`record start`, `mark`, `stop` including `--dry-run`,
`step`, `amend`, Workflow #449 REC-ARCH's `archive` and `reopen`, and
`capture`/`observe`/`do --record`)
takes `<state>/record-<instance>.lock` (`session app … --record` too, from before its
Runtime request until the result is recorded) with an exclusive operating-system lock without
waiting, holds it until its output is printed (`do --record` holds it across the device
click; #463 L1, in "One call per step" across the marks, the press and the next frame) and writes
the holder to `.lock.json`. `record status` and `record candidates` do
not lock.

- Held by another process: `record_busy`, exit 3, `blocked_by:["record_lock"]`,
  `details{instance, lock_path, holder}` (holder from `.lock.json`, `null` when unreadable).
  Nothing is queued or retried: wait, run `record status` to see the current step, then
  decide; a `record mark` without `--step` retried blindly may land on a step the other
  process just opened.
- Other lock failures: `record_lock_failed`, exit 5.
- The lock is released with the process handle, so a crashed or killed holder leaves no
  stale lock; there is no unlock command. The lock files are never deleted.
- v0.9.0 ActingLab does not know the lock; do not mix versions during a recording.

## Archiving (`record archive`, `record reopen`)

Workflow #449 REC-ARCH (0.12.59; the owner approved the feature on board issue #449, the rules
here are the coordinator's). People also record only to keep material, the frames and where they
tapped or swiped, while they operate by hand. Such a recording cannot pass `record stop`, which
builds a package and so requires a mark on every step and a last step without an effect; and while
it stays active every later `--record` action on the instance, whoever sends it, adds a step to it.
`record archive` ends exactly such a recording and keeps all of it; `record reopen` makes it active
again, so that it can be marked and stopped later. #506 T1: `record reopen` also names again a
stopped recording whose session header a later recording replaced, which stays stopped ("record
reopen").

```
record archive [--record-id <id>] [--copy-to <dir> [--all-frames]] [--state-dir <dir>]
record reopen [--record-id <id>] [--state-dir <dir>]
```

#463 S1-5 (0.12.64): `record archive` is how stage one of package making ends: it hands over the
recorded material of the business ("The manifest" below), asks nothing of the steps, and needs no
device.

Both are rows of [lab-operations.json](lab-operations.json) (`record archive`, `record reopen`):
commands of actinglab (also as `session record archive|reopen`), calls of `serve --stdio` and the
tools `ac_record_archive` and `ac_record_reopen` of the Lab's MCP server. Neither has a dry run
(`dry_run_unsupported`, alternative `record status`). Each takes the recording lock, so the
holder file names `record archive` or `record reopen`; neither records a client action or any
other trace, as `record stop` records none.

**Naming.** A recording is named by its `record_id`: the id its session header carries
(`record-<instance>.json`, from `record start --record-id` or generated), which also names its
directory `record-artifacts/<record_id>/lab/`. Without `--record-id` both commands name the
recording of the instance's session header. A recording whose header was replaced (by `record
start --force`, or by a later `record start` after it was archived) keeps that id in its step
table and its directory, and is named by it (fix 1, "Left behind by `record start --force`").

### record archive

On the instance's active recording (its session header and its step table `active`), whoever
started it and whoever added its steps:

- It requires nothing of the steps: no mark, any last step, steps of any mix of initiators,
  dropped or converted steps, and a step table written by an earlier release (the format has not
  changed since 0.12.47, Workflow #434 LAB-2; no swipe step is needed or assumed).
- It writes the manifest `archive-manifest-<n>.json` into the recording's directory, beside
  `recording.json` and `frames/`: `n` is one above the highest manifest there, 1 for the first,
  and an existing file is never replaced.
- Then the `record` command sets the session header's `status` to `archived` (and its
  `updated_at_unix_ms`): the session is ended in a state of its own, distinct from `stopped`. The
  instance has no active recording, and `record start` needs no `--force`.
- It never deletes, moves or rewrites a frame or the step table (the step table still says
  `active`); the archive asks the Runtime nothing and reads no frame's pixels: it reads the step
  table and the session header, and hashes files only to check them. #463 S1-7: once its manifest,
  the session header and the copy are written, the recording releases its own hold through the
  Runtime ("A recording holds its instance"); a release that fails keeps the hold and undoes
  nothing of the archive.

**The manifest** (#463 S1-5, since 0.12.64: `actingcommand.lab-recording-archive.v2`, the only
schema written; the rules are the coordinator's, on board #463) holds only what the step table and
the session header hold, and states the material stage one hands over: each press with the frame it
happened on and where it was pressed, and the screen the business ended on. A reader without a
Runtime (stage two, another agent, a person) reconstructs the business from the manifest and the
files alone.

```json
{"schema_version":"actingcommand.lab-recording-archive.v2",
 "record_id":"…","instance":"…","task_id":"…","application":{"game":null,"server":null},
 "locale":null,"coordinate_space":{"width":1280,"height":720},"note":null,"archive_note":null,
 "started_at_unix_ms":0,"archived_at_unix_ms":0,"step_count":2,"written_by":"<commit>",
 "step_table":{"file":"recording.json","sha256":"…"},
 "material":{
   "clicks":[{"step":1,"kind":"tap",
     "frame":{"step":1,"frame_id":"f0001","file":"frames/<sha256>.png","sha256":"…"},
     "derived":false,"sent_on_unstored_capture":false,"entry":false,
     "point":{"x":962,"y":658},"to":null,"duration_ms":null,"action":null,"outcome":"performed"}],
   "final_frame":{"step":2,"frame_id":"f0002","file":"frames/<sha256>.png","sha256":"…"}},
 "copy":null,
 "steps":[{"step":1,"kind":"tap","dropped":false,"converted_to_transition":false,
   "frames":[{"frame_id":"f0001","role":"primary","file":"frames/<sha256>.png","sha256":"…",
              "superseded":false,"recorded_at_unix_ms":0}],
   "before_frame":"f0001","after_frame":{"step":2,"frame_id":"f0002"},
   "after_capture":{"after_ms":800,"still_max_ms":0,"still":null,"waited_ms":800,"captures":1,"kept":0},
   "derived":false,"outcome":"performed",
   "tap":{"rect":null,"point":{"x":962,"y":658},"source":"point"},
   "swipe":null,"long_press":null,"application_op":null,
   "before":null,"after":null,"page":null,"package":null,"note":null,
   "at_unix_ms":0,"request_id":"…"},
  {"step":2,"kind":"none","…":"…"}]}
```

- The header: `record_id`, `instance`, `task_id` and `started_at_unix_ms` as the session header
  names them, read from the step table, which carries the same four (`record start` writes them
  from the header, and every command holds them equal to it; for a recording `record start
  --force` left behind they are what its replaced header held); `application`, the game and server
  the step table names (the session header names
  no application; `null` where the step table has none); `locale` and `coordinate_space` (the size
  of its frames), the step table's; `note` and `archive_note`, `null` without one;
  `archived_at_unix_ms`; `step_count`;
  `written_by`, the commit of the program that wrote the manifest; `step_table`, the step table's
  file and its sha256 when the manifest was written, against which a copy is checked; `copy`,
  `null` in the recording's own directory, which holds every file the manifest lists ("The copy").
- `material`, what stage one hands over; a reader that wants only that reads `material` and
  nothing else:
  - `clicks`: one entry per effective step whose effect is on record (its `outcome` is not
    `null`), in the order of the steps: `step`; `kind`, the row's; `frame`, the frame the press
    happened on (the row's `before_frame`) with the step of the row that lists it, its `file` and
    its `sha256`, `null` when no frame was stored for it (the application entry step, which has no
    frame); `derived`, the row's (the frame was given by the rule below); `sent_on_unstored_capture`,
    whether the press was sent on a capture that was not stored (an open step with marks,
    "Recording while playing"), so that `frame` is the stored frame the step stood on: for a press
    whose execution names its own frame before (`derived: false`), the step table's own member
    (`steps[].click.execution.sent_on_unstored_capture`, left out there when `false`), `true` or
    `false`; `null` ("the step table does not say"; the member is written, never left out) for a
    press whose frame the manifest derives (`derived: true`: a press of `do --capture --record`, a
    press recorded the old way) and for an application operation, whose receipt does not record
    it; the manifest claims nothing the step table does not say; `entry`, the operation opened the
    application entry step (there was no screen before it); where it was pressed: `point` (a tap's
    or a long press's point, where a swipe began), `to` (where a swipe ended), `duration_ms` (a
    swipe's or a long press's), `action` (an application operation's, in place of a point: a force
    stop is `stop`, the row's `application_op.cli_verb` keeping `force-stop`), each `null` where it
    does not apply; and `outcome`, the row's.
  - `final_frame`: the screen the business ended on, the live primary frame of the last effective
    step (with its step, file and sha256) when that step has no effect and the effective step
    before it has its effect on record (the step that effect's screen after opened); `null`
    otherwise: fewer than two effective steps; the effective step before the last has no effect on
    record (as when no effect is on record at all); or the last effective step has an effect (its
    screen after could not be taken, its outcome is indeterminate, or the step after it was dropped
    or became its transition and no frame came after). Then the answer's `lab.warnings` holds
    `final_frame_missing`; the archive stands either way, since ending a recording asks nothing.
- One row per step of the step table, in its order, dropped and converted steps included:
  - `step`, the step's serial number; `kind`: `tap` (a click without a gesture), `swipe` (a drag: a
    recorded swipe or a declared drag), `none` (no input), or the step table's own word for any
    other effect (`long_press`, `single_touch_drag_with_vertical_brake_v1`,
    `single_touch_path_drag_v1`, `application`); `dropped` and `converted_to_transition`, as the
    step table has them.
  - `frames`: the step's frames and its page transition's, in the step table's order (its own as
    they arrived, then its transition's), superseded ones included, each `frame_id`, `role`, `file`
    (`frames/` and the file name of its recorded path), `sha256`, `superseded` and
    `recorded_at_unix_ms` as the step table has them.
  - `before_frame`, `after_frame` (`{step, frame_id}`, `step` the row whose `frames` list it) and
    `after_capture`: the frame the step's effect was on, the frame the screen became and how that
    frame was taken, as the step table names them (`steps[].click.execution`,
    `steps[].application.executed`; "Recording while playing", "In the middle of a business").
    `after_frame` is the last capture of the effect's own captures after it (#463 S1-2, "The screen
    after": the first opens the next step, each later one supersedes the one before it), or, when
    those kept nothing, the first frame that arrived after the effect: it may name a frame that has
    since been superseded (by the capture before the next press, or a later capture), a frame of a
    dropped step, or a frame of the step's own transition after `--to-transition`. An `after_frame`
    with `after_capture` `null` is a frame that arrived after the effect's own screen after could
    not be taken (the capture before the next press, or a `capture --record`).
  - `derived`: for an effect on record whose step table names no such frame (a press of `do
    --capture --record`, an application operation recorded before #463 S1-3, or one without a
    completed receipt) the row gives the rule's and says `derived: true`: `before_frame` is the
    step's live primary frame (a step's primary frame cannot change once its effect is on record,
    `record_step_frame_conflict`); `after_frame` of a click is the first frame of the next
    effective step by serial number when that frame was recorded at or after the click's
    `executed_at_unix_ms`, else `null`; of an application operation `null` (such a receipt or
    attempt carries no time); `after_capture` `null`. No frame id is invented and no stored id is
    called derived. The application entry step names none of them and is not derived.
  - `outcome`: a click's execution's (`performed` or `indeterminate`); an application
    operation's `performed` with its completed receipt (attempts may stand beside it: it was run
    again) and `indeterminate` with attempts and no completed receipt; `null` without an effect on
    record.
  - The effect by its kind, `null` otherwise: `tap` `{rect, point, source}` and `long_press`
    `{point, duration_ms, rect}`, `rect` `null` for a press declared by its point (`source:
    "point"`, "Recording while playing") while its rectangle is the one pixel at its point; #463
    S2-5 fix round 2: once a press box gave it a rectangle ("Drawing a box"), so that the rectangle
    is no longer one pixel, `rect` is that box (`source` still `point`, `point` as recorded), and a
    later archive's manifest carries it; `swipe` `{from_rect, to_rect, from, to, duration_ms}`;
    `application_op` `{action, cli_verb, executed}`, `executed` whether its completed receipt is on
    record.
  - `before` and `after`, the Runtime frames the input's frame summaries name (`frame_id`,
    `sha256`), `null` without them (a press of stage one has none); `page`, the page recognised on
    the frame before the input, and `package`, the carrier package that recognised it, when the
    step table has them; `note`, `null` without one.
  - `at_unix_ms`: when the input was executed, a click's `executed_at_unix_ms` and an application
    operation's completed receipt's (`steps[].application.executed.executed_at_unix_ms`, recorded
    since 0.12.64; `null` for an operation an earlier build recorded and for one without a completed
    receipt: none is derived); for a step without an input, when its first frame was recorded;
    `request_id`, the input's request id (an application step's), `null` without one.
- **What a reader reconstructs.** What was on the screen at each press: `material.clicks[].frame`
  (a row's `before_frame`); where it was pressed: its `point`, `to`, `duration_ms` or `action`;
  what the screen became: a row's `after_frame`; where the business ended: `material.final_frame`.
  Every frame id names an entry of some row's `frames`, whose `file` lies under `frames/` with its
  sha256, and `record archive` hashes every file it lists, superseded frames included.
- **The frames around a press.** The frames before press k are the frames of row k up to and
  including its `before_frame`. The frames after it are the frames of the row `after_frame.step`
  names that were recorded at or after press k's `at_unix_ms` (its captures after it, the last of
  them its `after_frame`, the train of stage one), up to and including the next frame some row
  names as its `before_frame`, or to the end of that row's frames. A row lists its frames in the
  order they were recorded, each with `recorded_at_unix_ms` and `superseded`, and its effect is at
  `at_unix_ms`, so either run can be cut by time as well, however many captures a step holds.

**Manifests written before 0.12.64** (`actingcommand.lab-recording-archive.v1`, Workflow #449
REC-ARCH: the header without `locale`, `coordinate_space`, `note`, `archive_note`, `material` and
`copy`; rows of `step`, `kind`, `frames` of `{frame_id, role, file, sha256}`, `before`, `after`,
`page`, `package`, `tap` `{rect, point}`, `swipe`, `at_unix_ms` and `request_id`) are read and never
rewritten: named again their files are hashed; copied, the copy holds every file the v1 manifest
lists and the manifest byte for byte (it names no material, and the answer warns nothing); `record
reopen` names them; the next `record archive` of their recording writes the next manifest, as v2.
A manifest is read by the schema it names, exactly these two (`record_state_io_failed` for any
other); no flag writes v1.

**The copy** (`--copy-to <dir>`). The exit codes below are those of a `--via` line's envelope
(the class's exit); actinglab's own command line exits 1 on every failure, these included (the
fix round after the train's review, as the refusal of `--all-frames` below says):

- Fix 1: `<dir>` is an absolute path. An empty value, a value of only white space and a relative
  path are refused `validation_failed` (`--via` exit 2, `details{path, reason}`, `empty` or
  `not_absolute`), as the module refuses its other parameters, before the session is read and
  before anything is written: no manifest, no copy, the session as it was. A relative path would
  name a place under the current directory of whichever process serves the command (an empty one
  that directory itself). The same rule holds on the command line and in `serve --stdio`; the
  Lab's MCP server refuses such a path itself before it sends anything (`arguments_invalid`,
  `not_absolute`), as it refuses every path parameter.
- The directory must not exist (it is created, with its parents) or must be empty. Anything else
  is refused `record_archive_target_not_empty` (`--via` exit 3, `details{path, reason}`, `not_empty` or
  `not_a_directory`) before anything is written: no manifest, the session as it was.
- Once the manifest is written and the session archived, `recording.json`, the manifest and (#463
  S1-5) the frame files the manifest's `material` names are copied under the same relative names;
  with `--all-frames` (the Lab's MCP server, `actinglab-mcp`: `all_frames`; the first-generation
  server's `ac_record_archive`, `actingctl mcp-serve` until Workflow #434 LAB-7, had no such
  parameter and copied the material) every frame file the manifest lists, superseded ones included. The copy's manifest is
  the recording's saying which, `copy: {frames: "material" | "all"}`. The step table and the
  frames are copied first and each hashed against the manifest; the copy's manifest is written
  last, once they hold their sha256, and hashed against itself as written (#463 S1-5 fix round
  2): a copy that fails before it leaves no manifest in the directory, so no manifest there names
  a file the copy does not hold. A frame a row lists that the copy does not hold is not missing
  to a reader that reads `copy`: it stays in the recording's own directory, which keeps every
  file; an archive deletes nothing. The copy of a v1 manifest holds every file it lists and the
  manifest byte for byte, with or without `--all-frames`. `--all-frames` without `--copy-to` is
  `validation_failed` (`details{argument: "all_frames", reason: "copy_to_only"}`) before the
  session is read and before anything is written: exit 1 on actinglab's own command line, as every
  failure there and every other refusal of a flag given without the flag it needs; exit 2, the
  usage class, only on a `--via` line (the train of stage one: the code's exit, which its test
  pins).
- A file that cannot be copied is `record_state_io_failed` (`--via` exit 5, `details{file, path,
  target, reason: "copy_failed", copied}`); a copy that cannot be read or does not hold its sha256
  is `record_archive_verify_failed` (`--via` exit 5, `details{file, path, checked: "copy", reason:
  "sha256_mismatch" | "unreadable", failures, copied}`). Both name the file and the reason and add
  `record_id`, `archived: true` and `manifest`: what was copied stays where it is, nothing is
  deleted, and the recording stays archived.

**Named again.** `record archive --record-id <id>` on an archived recording of the instance (the
session header names it `archived`, or its directory holds a manifest while its step table is
`active` and names the instance) writes no second manifest: it reads the latest one, v2 or v1
(`record_state_io_failed` when it does not read as that recording's manifest or names a file
outside the directory) and hashes every file it lists in the recording's directory, superseded
frames included
(`record_archive_verify_failed`, `checked: "recording"`, on a file that does not hold its sha256);
with `--copy-to` it then copies as above. That is the retry after a failed copy.

**Left behind by `record start --force`** (fix 1, the coordinator's ruling on the independent
review). `record start --force` replaces the session header and starts a new directory; the old
recording keeps its directory and its step table (`active`), and the header names another
recording. `record archive --record-id <id>` works on it as on any recording: it writes the
manifest from that directory's step table (`n` as above; `record_id`, `instance`, `task_id` and
`started_at_unix_ms` the step table's, which are what the replaced header held) and copies with
`--copy-to` exactly as above. It writes no session header, since the header belongs to the other
recording: the answer's `record` is `null` and `lab.session_header` is `{record_id, status,
changed: false}`, the recording the header names and its status (`null` without a header). Once it
has a manifest it is an archived recording: named again it gets no second manifest, and `record
reopen --record-id <id>` makes it the active one under the rule of every archived recording
("record reopen"), refused while another recording is active. The same holds for an archived
recording whose header a later `record start` replaced: its answer names that header too.

**After the manifest** (fix 1). Once the manifest is there, written now or before, a session
header that cannot be read or written fails the command with that failure, its `details` adding
`record_id` and `manifest{file, path, sha256, steps, written}`, so that the manifest's path is
known: the manifest stays, the header is as it was, and a later `record archive` of an active
recording writes the next manifest.

**The answer** is `{status: "archived" | "already_archived", record, path, lab}`: `record` the
session header when it names the recording, `null` otherwise; `lab` `{status, record_id,
record_started_at_unix_ms, instance, path (the recording's directory), manifest{file, path, sha256,
steps, written}, copy?{path, files}, session_header?{record_id, status, changed}, warnings}`,
`written` false for a recording named again, `session_header` present only when the session header
does not name the recording. #463 S1-5: `warnings` is `[]`, or `["final_frame_missing"]` when the
manifest it names (written now or named again, v2) has `material.final_frame` `null`: a warning
(exit 0), the archive standing; a v1 manifest warns nothing. #463 S1-7: and `hold{reason, own,
release, resumed?, shown?}` when the session header names the recording and held a pause ("A
recording holds its instance").

**Refused, nothing written:** `--copy-to` empty, blank or relative: `validation_failed` (above);
`--all-frames` without `--copy-to`: `validation_failed` (above); no
`--record-id` and no active recording (no session, or a stopped or archived one):
`record_session_not_active`; a named recording that is neither the instance's active one, nor
archived, nor one whose step table is `active` while the header names another recording:
`record_not_archived` (exit 3, `details{record_id, state}`, `state` `missing` without a step table
of that id, `stopped` for a stopped step table, the session header's status when it names the
recording and is neither `active` nor `archived`, `unarchived` when the header names it `archived`
and its directory holds no manifest); one of another instance: `record_instance_mismatch`; an
active session whose step table is missing or does not read: `record_lab_unavailable` (`reason`
`lab_recording_missing`, `lab_recording_unreadable` or `lab_recording_mismatch`).

### record reopen

Makes an archived recording of the instance its active recording again:

- It changes the session's state only. When the session header names the recording, its `status`
  becomes `active`; otherwise (the header of a later recording, stopped or archived, or none) the
  command writes a header of the recording in place of it, as `record start` replaces one:
  `record_id`, `task_id`, `instance` and `started_at_unix_ms` from the step table, `holder` and
  `lease_id` `null`, no `steps`. The step table needs no change (archiving never rewrote it), and
  every manifest stays as a file: a later `record archive` writes the next one
  (`archive-manifest-2.json`, …).
- Fix 1: a recording `record start --force` left behind is reopened so once `record archive
  --record-id` has written its manifest ("Left behind by `record start --force`"); before that it
  is `unarchived`. What the replaced header held besides those four (its `holder`, `lease_id` and
  the `record step` entries of `steps`, which `record stop` does not read) is not restored: nothing
  is guessed, and the package is built from the step table alone.
- Then `record mark` takes marks on its steps and `record stop` builds the package the same
  recording would have built had it never been archived.
- #506 T1 (0.12.106; board #506, the coordinator's rulings): **a stopped recording** (its step
  table `stopped`) is taken too, named by `--record-id`, or by the session header when that names
  it `stopped`. Everything "Marking after stop" takes, and `record stop`'s regeneration, act on the
  recording the session header names; a stopped recording whose header a later `record start`
  replaced is reached again so. The command writes a header of the recording as for an archived
  one (when the header already names it, only `updated_at_unix_ms` changes), **with the status
  `stopped`**, never `active`: the four values the step table holds are all a header needs, and
  the regeneration reads of a header only those four, its status and its hold, the package being
  regenerated from the step table and its artifact. The step table, the frames and the package
  stay as they are. The hold is as for an archived recording: an own pause the replaced header
  kept stays named, and the next `record stop`, the end of the recording, releases it.
- A stopped recording reopened so takes no new device step and nothing else a stopped recording
  does not take, exactly as before: every command that needs an active recording reads the
  header's status and the step table's, and both say `stopped`. A frame of a `--record` device
  command (`observe --capture --record`, `do --capture --record`), an application operation,
  `record step` and `record amend` stay `record_session_not_active`; a new step or a step
  operation other than `fold_scan` and `unfold_scan` through `record mark` stays
  `record_session_not_active` with `details{reason: "recording_stopped", change}`; `record
  archive --record-id` of it stays `record_not_archived` (`stopped`), and `record archive` without
  it `record_session_not_active`. A stopped recording without a package (stopped with no step) is
  reopened as well, and `record mark` refuses it as it refuses every such recording.
- The recording whose header the reopen replaced keeps its directory and its step table and is
  named again by its id with this same command, `record reopen --record-id <id>`, archived or
  stopped, under the same rules.
- Refused, nothing written: while another recording is active on the instance,
  `record_session_active` (exit 3, `details{instance, active_record_id, record_id}`); on a
  recording that is neither archived nor stopped, `record_not_archived` (`state` `active` for the
  instance's active recording, `missing`, `unarchived`; `stopped` only where the session header and
  the step table disagree: a header that names the recording `stopped` over a step table that is
  missing or not stopped, or `archived` over one that is stopped); on another instance's,
  `record_instance_mismatch`. No code is added.
- The answer is `{status: "reopened", record, path, lab}`: `record` the session header as written;
  `lab` `{status, record_id, task_id, instance, record_started_at_unix_ms, path, manifest (the latest
  manifest's file name), steps, replaced_record_id}`, `replaced_record_id` the recording the
  replaced header named, `null` when the header named this one or there was none. #506 T1: of an
  archived recording byte for byte so; of a stopped one `lab` has no `manifest` (it is reopened from
  its step table alone) and adds `state: "stopped"` after `replaced_record_id`, and `record.status`
  is `stopped`.

### Other commands on an archived recording

| command | on an archived recording (the session header `archived`) |
|---|---|
| `record status` | `record.status` and `lab.status` `archived`: no active recording |
| `record start` | starts the next recording without `--force`, replacing the header as after a stop; the archived recording keeps its directory and can be named by its id |
| `record mark`, `record step`, `record amend`, the `--record` device commands | `record_session_not_active`, as for every session that is not active |
| `record stop` | `record_session_not_active`, `details{reason: "recording_archived", record_id}`, nothing read or written: reopen it first |
| `record candidates` | as before (it reads the session header's own steps) |

## What a recording still lacks: `record ready`

```
record ready [--record-id <id>] [--game <g>] [--server <s>] [--locale <l>]
             [--template-margin-bound <d>] [--state-dir <dir>]
```

#463 S2-1 (0.12.65; the owner approved the three-stage blueprint of package making on board #463:
stage two turns the recorded material into a package offline; the rules here are the
coordinator's). `record stop` refuses at the first pre-check a recording fails ("Pre-checks"), so an
agent would learn what a recording lacks one refusal at a time; `record ready` lists all of it at
once. Through the Lab's MCP server (`actinglab-mcp`) it is `ac_record_ready` (`record_id`, `game`,
`server`, `locale`, `template_margin_bound`, `state_dir`;
[lab-operations.json](lab-operations.json), the row `record ready`); the first MCP server
(`actingctl mcp-serve`, deleted by Workflow #434 LAB-7) had no such tool. #463 stage two, train: its answer
is one function's (`recording_api::ready_of`), which `record review` calls too and of which it
gives each step the items that name it ("Reviewing a recording step by step: `record review`");
neither command has a judgement of its own. #463 S3-17 (0.12.71): `standard-pack adopt --record-id`
judges the recording it adopts by the same function, called on the recording by its id with no
option given, and refuses a status other than `packaged` with this answer in its details
([standard-pack-authoring.md](standard-pack-authoring.md), "One judgement of the recording").

- **Which recording.** The one `record status` reads: the recording the instance's session header
  names, archived or not; or, with `--record-id`, that recording: the header's, or one the header no
  longer names (a later `record start` replaced it), active, archived or stopped. A recording of
  another instance is `record_instance_mismatch` (3). No recording is `record_session_not_active`
  (3); a header whose Lab recording is missing or unreadable, or an id no step table has,
  `record_lab_unavailable` (3) with its `reason`.
- **It only reads.** It takes no recording lock (it answers while another command holds the lock),
  reaches no Runtime (it neither pauses nor releases the instance, "A recording holds its
  instance") and writes no file of the recording: the package of the self-checks is built in
  memory only. As every `record` action it creates the session state directory when there is
  none. `--dry-run` changes nothing (`no_effect`).
- **The options it reads with** are those `record stop` takes given the parameters `record ready`
  is given (#463 S2-1b): the package's game, server and locale from the places the next bullet
  names, decided by the one function both commands use, and the default arrival timeouts; for a
  stopped recording marked again, the given game, server and locale, else those its package was
  generated with, and its package's other options ("Marking after stop"); a packaged recording
  is not checked again (`packaged`, below). Such an option out of its form (an earlier stop's
  `--package-id` or `--requires`) is no pre-check of the recording: it is the command's own
  refusal, as `record stop` answers it, when the recording fails no pre-check the generator makes
  before it; when it fails one, the option is passed over and every pre-check is listed (fix
  round 2).
- **The package's game, server and locale** (#463 S2-1b, 0.12.67; the coordinator's rulings, after
  stage two was walked on an installed instance: there the instance's game and server are in the
  Runtime's configuration, not in the Lab's, so `record ready` never reached `ready`). `record
  ready` takes `--game`, `--server` (actinglab's global options) and `--locale` as `record stop`
  takes them: the same parameters, each canonical, and one out of its form refused as `record
  stop` refuses it (`validation_failed`; exit 1 on actinglab's own line, as every refusal there).
  Each part is taken from the first of the first three places that holds it; the fourth, the
  installation's row, counts only whole (fix round 1, below). It is the order `record stop` builds
  with ("Pre-checks"):

  | place | `sources` word | game | server | locale |
  |---|---|---|---|---|
  | the command line: `--game`, `--server`, `--locale` | `command_line` | yes | yes | yes |
  | what the recording holds: given at `record start`; on a stopped recording marked again, what its package was generated with | `recording` | yes | yes | yes |
  | the Lab's instance configuration (the instance's `game`, `server` in actinglab's own configuration) | `lab_config` | yes | yes | no |
  | the configuration of the installation the program runs from: the instance's row of `policy.facts.instances` (its `game_id`, `server_id`), the instance located as `packs` locates it (alias, `instance_id` or ADB port) | `installation_config` | both or neither | both or neither | no |

  **The installation's row is one thing** (fix round 1, the coordinator's ruling after the
  review): it gives the game and the server both or neither. When the first three places give
  neither, both come from the row. When they give one of the two, the row gives the other only if
  its value of the given one is that same value; otherwise nothing is taken from the row and the
  other part stays missing (`record ready` lists it, `record stop` refuses `record_locale_missing`
  as it did before #463 S2-1b). When they give both, the installation's configuration is not
  opened. The installation is located as the CLI module's rows locate it ("A recording holds its
  instance", #463 S1-8), whatever `ACTINGCOMMAND_RUNTIME_STATE_ROOT` says; on a stopped recording
  marked again only the first two places count, as for `record stop`. Outside an installation,
  and where the installation cannot be located, its configuration cannot be read, names no such
  instance or row, or names a value out of its form, there is no row: the parts it would give stay
  missing, and nothing is refused (`record ready` is an answer about the recording). The rest of
  the configuration is not kept and not printed (nor logged). The locale has no configured place:
  it is missing unless the command line or the recording gives it. **`record ready` writes none
  of them on the recording**: a later `record stop` still needs every part the command line gave
  `record ready` and the recording does not hold. `sources` (`{game, server, locale}`) names, for
  each part, the place it came from, a word of the closed vocabulary `ready_source` of the outcome
  catalog, or `null` when no place holds it (then `missing` lists it). On a packaged recording
  (fix round 1) `sources` names what its package holds, `recording` for each part it holds,
  whatever is given; a `--game`, `--server` or `--locale` given with another value than its
  package's is the warning `record_stop_option_conflict` (`warnings`, below), the refusal `record
  stop` given it answers, and the answer is still `packaged`.

The answer:

```json
{"status": "draft", "record_id": "…", "session": "active",
 "missing": [{"order": 1, "step": null, "artifact_step": null, "frame_id": null, "what": "locale",
              "code": "record_locale_missing",
              "hint": "record ready --locale <l> to check, record stop --locale <l> to build",
              "details": {"missing": ["locale"]}},
             {"order": 2, "step": 3, "artifact_step": 3, "frame_id": "f0006",
              "what": "page_recognition", "code": "record_step_without_recognition",
              "hint": "record mark --step 3 --template <id>=x,y,w,h"}],
 "missing_total": 2,
 "warnings": [{"step": 1, "artifact_step": 1, "frame_id": "f0001", "what": "press_point_only"}],
 "checks": [],
 "checks_after": ["frames", "admission", "first_decision", "cross_check", "endings", "selects",
                  "final_package", "cases"],
 "sources": {"game": "installation_config", "server": "installation_config", "locale": null}}
```

and, once no pre-check fails, with the self-checks' failures (#463 S2-1c):

```json
{"status": "draft", "record_id": "…", "session": "active",
 "missing": [{"order": 1, "step": 2, "artifact_step": 2, "frame_id": "f0003", "what": "cross_check",
              "code": "record_step_self_mismatch",
              "details": {"page": "step_02", "frames": ["f0003"]}},
             {"order": 2, "step": 4, "artifact_step": 4, "frame_id": null, "what": "cross_check",
              "code": "record_step_self_mismatch",
              "details": {"page": "step_04", "frames": ["f0006"]}}],
 "missing_total": 2,
 "warnings": [],
 "checks": [{"check": "frames", "complete": true}, {"check": "admission", "complete": true},
            {"check": "first_decision", "complete": true}, {"check": "cross_check", "complete": true},
            {"check": "endings", "complete": true}, {"check": "selects", "complete": true}],
 "checks_after": ["final_package", "cases"],
 "sources": {"game": "recording", "server": "recording", "locale": "recording"}}
```

- **`missing`**: every pre-check of `record stop` the recording fails, at once: the checks the
  generator makes before it generates anything, each where it fails, the generator going on to
  the next. A check that needs what a failed one did not give waits for it: the package id needs
  the game and the server, the two main-interface rules (`application_without_home`,
  `optional_restart_home`) the game. The checks after the pre-checks (the coordinate space and the
  arrival timeouts) run only once none fails. Each item: `order` (1..n), `step` (the step's serial
  number, as `record mark --step` takes it) and `artifact_step` (its number in the package), both
  `null` for an item of the whole recording; `frame_id`, the frame the step's press happened on as
  stage one recorded it (its click's or its application operation's `before_frame`, "Recording
  while playing", "Application steps"; on a press sent on a capture that was not stored,
  `sent_on_unstored_capture`, the stored frame its marks were made on, as the step table names it),
  `null` when the step has none (no frame is derived for a press recorded without it, unlike the
  archive manifest's `material`); on a step whose press `record mark --reopen-step` moved aside
  (its click has no execution), the frame of its click's last attempt, the press so moved (fix
  round 2; an application operation moved aside keeps no frame, so `null`); `what`, its word;
  `code`, the code `record stop` answers for it; `hint` where one command settles it (#463 S2-1b:
  for `game`, `server` and `locale` both ways, `record ready --game <g> to check, record stop
  --game <g> to build`, and so for `--server <s>` and `--locale <l>`; `record mark --step k --template
  <id>=x,y,w,h` for a step without a mark; `record mark --step k --not-optional` for an optional
  step in a place it cannot be), absent otherwise; and `details` (fix round 2), what the
  refusal's `details` say beside the item's own members, so that two items of one word are told
  apart, absent when they say nothing more: `marks` (`[{id, reason, problem?}]`, the marks of
  `reused_mark_missing`, `forbidden_mark_missing`, `anchor_not_own_template` and
  `ending_mark_missing`), `outcome_key` (the ending words; for `ending_mark_missing`, whose refusal
  names the mark alone, the ending's), `page` (`ending_page_taken`), `next_step`
  (`effect_after_stop`), `later_pages` (`application_without_home`), `missing` (`game`, `server`,
  `locale`: every part not known), `effective_steps` (`too_few_steps`), `effect_steps` and `max`
  (`too_many_effects`). The refusal's `step` and `artifact_step` are the item's, and its
  `select_problem`, `ending_problem`, `transition` and `outcome` say again its word and its code.
  A self-check's item (#463 S2-1c) names in its `details` where its failure is, as the check met
  it, not read from the refusal: `frames` (the frames it failed on: a page that does not match its
  own frame, a page that passes on another screen's frames, a frame that cannot be read back),
  `page` (the page it is about), `target` (the mark a click follows, a template whose crop cannot
  be read back; fix round 1: the target that reads the name of a select's slot,
  `select/step_ii/slot_kk`) and `outcome_key` (an ending's failure, with the ending's `page`), and
  (#463 S2-10) for an item of `cases` `case` (the case's id) and `checks` (the runner's failed
  checks of the case, each `{at, result, problem, page?, target?, mismatch?, detail?}`); its
  `step`, `artifact_step` and `frame_id` are those of the step it is about (an ending's and a
  template's have none); an item of the package as a whole (`admission`, `final_package`), and
  the error a check stopped at (`check_error`), has neither a step nor `details`. No item carries
  a suggestion, a candidate box or a ready-made request: what recognizes the page and where the
  press may land are the agent's to set.
- **Order**: the recording's own items first (in the order the generator checks them), then by the
  step's serial number, each step's in the order the generator checks them. The self-checks' items
  (#463 S2-1c) come in the order the checks run; within a check by the step's serial number (items
  without a step first), then by the first frame they name (`f0009` before `f0010`), items of one
  step and frame in the order the check met them; fix round 1: the failure a check stopped at
  (`complete: false`) is its last item, where it stopped. So the first item of a check is not
  necessarily the failure `record stop` answers, which is the first the check met: `frames` reads
  the steps' frames before an ending's frames and the template crops, so an ending's frame or a
  crop that cannot be read back, which has no step, is listed before a step's frame `record stop`
  refuses first.
- **A dropped or converted step** (#463 S2-7) is no effective step wherever it stands: a step
  before the last that `--drop-step` dropped is read as a dropped last step is, so no item or
  warning names it and the steps after it carry their package numbers (`artifact_step`) counted
  without it. No state or word is added for it; `record status` lists it with `dropped`.
- **The words** (`what`, the closed vocabulary `ready_missing` of the outcome catalog, one word per
  pre-check and one cause per word):

| word | the pre-check the recording fails | code `record stop` answers |
|---|---|---|
| `too_few_steps` | fewer than two effective steps | `record_no_steps` |
| `application_entry_not_first` | an application entry step (no frame) after step 1 | `record_application_entry_not_first` |
| `effect_missing` | a step before the last without an effect | `record_step_click_missing` |
| `final_has_effect` | the last step has an effect | `record_final_step_has_click` |
| `page_recognition` | a step but the application entry step without an own or reused mark | `record_step_without_recognition` |
| `transition_recognition` | a page transition without a mark | `record_step_without_recognition` |
| `too_many_effects` | more than 1000 steps with an effect | `record_too_many_steps` |
| `game`, `server`, `locale` | each part of the package's identity that is not known | `record_locale_missing` |
| `effect_after_stop` | after a `stop` step the next effect is no `launch` or `restart` | `record_step_after_stop_invalid` |
| `reused_mark_missing` | a step's page or transition reuses a mark of no effective step | `record_mark_rejected` |
| `forbidden_mark_missing` | a step forbids a mark of no effective step | `record_mark_rejected` |
| `anchor_not_own_template` | a step's anchor is no own template mark of it | `record_mark_rejected` |
| `application_without_home` | no main interface after the last `launch` or `restart` (R25) | `record_application_without_home` |
| `optional_first_step` | step 1 is optional | `record_optional_first_step` |
| `optional_final_step` | the last step is optional | `record_optional_final_step` |
| `optional_application` | an application step is optional | `record_optional_application` |
| `optional_restart_home` | the main interface after the last `launch` or `restart` is optional | `record_optional_restart_segment_end` |
| `select_optional` | a select step is optional | `record_select_invalid` |
| `select_retry` | a select step's click declares a retry | `record_select_invalid` |
| `select_gesture` | a select step's click declares a gesture | `record_select_invalid` |
| `select_follow` | a select step's click follows a mark | `record_select_invalid` |
| `select_key_reserved` | a select's `on_empty` key is `<task_id>_done` | `record_select_invalid` |
| `select_key_taken` | a select's `on_empty` key is another select's | `record_select_invalid` |
| `select_wanted_taken` | a select's wanted name is another select's | `record_select_invalid` |
| `ending_key_reserved` | an ending's outcome key is `<task_id>_done` | `record_ending_invalid` |
| `ending_key_of_select` | an ending's outcome key is a select's `on_empty` key | `record_ending_invalid` |
| `ending_key_taken` | an ending's outcome key is another ending's | `record_ending_invalid` |
| `ending_page_taken` | an ending's page name is another ending's | `record_ending_invalid` |
| `ending_mark_missing` | an ending's page reuses a mark of no effective step | `record_mark_rejected` |
| `size_not_base` | (Workflow #392 DA-5cd fix round 1, as the train of DA-5 words it) the recording is not at the base size: its header's base size and frames of another size, or, without one, frames that show a larger display of the base size's ratio ("A recording's size"); listed first, and then no self-check runs | `record_size_not_base` |
| `select_unrefined` | #463 S2-6: a step marked as holding a choice that no select refines yet ("Marking a choice first"); listed by its step, after the step's effect and recognition items | `record_select_invalid` (`choice_not_refined`) |
| `scan_without_select` | #463 S2-8': a press step whose recorded swipes are folded into its scrolling search declares no scrolling select yet ("Folding swipes into a scrolling search"); listed by its step, after its select items | `record_scan_invalid` (`scan_not_selected`) |
| `scan_end_not_recorded` | #463 S2-9a: a scrolling select that reads its list to its end declares no end mark: the demonstration never reached the list's end; record again and scroll to the end once ("A scrolling choice: reading the list to its end"); listed by its step, after `scan_without_select` | `record_scan_invalid` (`end_not_recorded`) |
| `key_guard_missing` | #463 KR-1: a step that presses a key gets no guard ("Key steps"; fix round 1: by a click step's rule, so only on a page of text or value-test marks alone with no value-test mark named); listed by its step, after its select items and `scan_end_not_recorded`; its hint `record mark --step k --template <id>=x,y,w,h` | `record_key_invalid` (`guard_missing`) |
| `identity_of_invalid` | LINEAR-IDENTITY: a mark that reads a select step's choice back no longer stands where the kernel admits the reading, after a later change of the recording ("Reading the choice back on the next step"); listed by the mark's step, after the select items; `details.marks` names it with its `problem` | `record_mark_rejected` (`identity_of_invalid`) |

  The select and ending rules are those `record mark` holds when it takes a select or an ending,
  checked again where the package is generated ("Selecting in a list", "Endings"); the refusal's
  own word (`select_problem`, `ending_problem`) is the one `record stop` answers.
- **The self-checks** (`checks`, `checks_after` and the `what` of a self-check's item, the closed
  vocabulary `ready_check`): when the recording fails no pre-check, `record ready` runs the
  self-checks `record stop` runs, in the same order, on the package it would generate, written
  nowhere: `frames` (every live frame and template crop read back with its sha256 and the
  recording's size, the last row of "Pre-checks"), `admission` (item 2, with the evaluator),
  `first_decision` (item 3), `cross_check` (items 4, 5 and 7), `endings` (item 9), `selects` (item
  8), `final_package` (item 1, and items 2 and 3 again on the final package), and (#463 S2-10,
  0.12.70) `cases` (item 10, the last: the regression cases made from the recording, each run on
  the final package; one failing case is one item, with the case's id and the runner's failed
  checks in its `details`, "Regression cases written with the package"). #463 S2-1c (0.12.68):
  **each check lists every failure it meets, not only its first.** It is the one implementation
  `record stop` runs ("Self-checks"): where `record stop` refuses at a check's first failure, as it
  always has, `record ready` notes the failure and the check goes on to the next thing it judges.
  One failure is one item of `missing`: its `what` the check's name, its `code` the code `record
  stop` answers for it, its `step`, `artifact_step`, `frame_id` and `details` as above, without a
  `hint`. What one judgement is, per check: `frames` each frame and each crop; `first_decision`
  each live frame of step 1 that is simulated (a click that follows a mark: every live frame; a
  click that follows nothing, a select and a package with an application step: one frame, so one
  item at most); `cross_check` each page on each of its own frames, each located-text guard on each
  frame, each optional page against each screen (item 7a) and the skip target against each
  optional step (item 7b); `endings` each ending's page on each of its own frames and against each
  screen; `selects` each live frame of each select step (fix round 1: on a frame where slots read
  no known name, each such slot, its item's `target` the target that reads the slot's name, so
  that one read lists them all). An ending's page that passes on the frame of a select step after
  whose press the run awaits the endings is listed by both `endings` (`record_ending_ambiguous`)
  and `selects` (`self_test_error`, the kernel's `select_page_mismatch`): one cause, two items,
  since each check runs. Once the cross-check failed, its arrival gates and entry overlay, which
  only warn, are not evaluated. A check runs after a failed one when it reads nothing the failed
  one gave: `first_decision`, `cross_check`, `endings` and `selects` read only the frames and the
  admitted package, so each runs whatever the others found; nothing runs after a failed `frames`
  or `admission`, and `final_package`, built of what every check before it gave, runs only when
  none failed, and `cases`, which reads the final package, only after it (#463 S2-10; each case is
  one judgement, so it lists every failing case). `checks` names each check that ran, in the order they ran, `{check, complete,
  reason?}`: `complete: true` when the failures `missing` lists of it are all it has (none, or
  every one), `complete: false` with `reason` when it stopped at the last of them (its last item,
  "Order" above), so that an empty rest is not read as "nothing more"; `reason` is a word of the
  closed vocabulary `ready_check_stop`:

  | word | why the check stopped at its listed failure | checks |
  |---|---|---|
  | `whole_package` | the check judges the generated package as one, in stages each built on the one before (admitted by the kernel, its evaluator; encoded, expanded, admitted and decided again): its first refusal leaves no stage after it to judge | `admission`, `final_package` |
  | `check_error` | the check met an error that is none of its verdicts (a target the evaluator cannot evaluate, a frame it cannot take; fix round 1: in `admission` and `final_package`, a package that cannot be rendered, which judges nothing): what it would judge after it would be judged on no basis | `first_decision`, `cross_check`, `endings`, `selects`, `admission`, `final_package` |

  `checks_after` names the checks that did not run, in the order they run: all of them when a
  pre-check fails (`checks` is then empty), those a failed check left unrun (every later one after
  a failed `frames` or `admission`, otherwise `final_package` and `cases`; #463 S2-10: `cases`
  alone after a failed final package), none when every one ran. A failure
  to read the recording's files that is no check's verdict (class `runtime_unavailable`) is the
  command's own error. `record stop` is unchanged: it answers the first failure of the first check
  that meets one, with the code it answered before.
- **`warnings`** never block: `press_point_only` (`{step, artifact_step, frame_id, what}`) for each
  effective step, in the order a run meets them, whose press is a single recorded point: a tap or
  a long press of `tap` or `long-tap --record` (`source: "point"`, a box of one pixel) that follows
  no mark, so that the package would press that exact pixel; it is gone once the step's click
  declares a region (on the last step `record mark --reopen-step k`, then `--click x,y,w,h
  --replace-click`). Then the generator's own warnings as `record stop` prints them: those of its
  pre-checks when they all pass, with the self-checks' when every one ran. On a packaged recording
  (#463 S2-1b fix round 1), for each of `--game`, `--server` and `--locale` given with another
  value than its package was generated with, in that order, `{code: "record_stop_option_conflict",
  field, recorded, given}`: the code and the details `record stop` given it refuses with
  ("Marking after stop"; `recorded` `null` when the package recorded none). It is a warning here
  because `record ready` answers about the recording and refuses nothing the recording holds.
  #463 S2-10: once the self-check `cases` ran, each `record_case_page_ambiguous` (`{code, case,
  page, other_pages, written, forbidden_left_out?, message}`) and (fix round 3) each
  `record_case_ambiguous_not_written` (`{code, case, page, other_pages, written, message}`), as
  `record stop` answers them ("Regression cases written with the package").
- **`status`**, by the recording alone, and `session`, the session's state as `record status` says
  it (`active`, `archived` or `stopped`):

| state | means | entered by | left by |
|---|---|---|---|
| `material` | nothing of stage two is written: no step carries a page name, a mark (own, reused or forbidden, an anchor, a click guard), a press region (a click other than a press `tap`, `swipe` or `long-tap --record` recorded, or one that follows a mark or declares a retry, or a press box: a press recorded by its point whose rectangle is no longer that one pixel, #463 S2-5), a choice (a select, or #463 S2-6 a step marked as holding a choice), an optional flag or a transition, and the recording took no ending | stage one: the presses with `--record`, `record archive` | the first such write (`record mark` on the reopened recording) |
| `draft` | something of stage two is written, and `missing` is not empty | a stage-two write that leaves something missing | the last missing item done (`ready`) |
| `ready` | `missing` is empty: every pre-check passes and every self-check (`checks` names all eight, each complete; #463 S2-10: `cases` the eighth): `record stop` would write the package | the last missing item done | `record stop` (`packaged`), or a write that leaves something missing (`draft`) |
| `packaged` | stopped, its package written (`artifact`), and nothing changed since (no `amended_at_unix_ms`); nothing is checked again, `missing`, `checks` and `checks_after` are empty; `sources` names what its package holds (#463 S2-1b fix round 1) | `record stop` | `record mark` after the stop ("Marking after stop"): then `ready` or `draft` by the rows above, until `record stop` generates the package again |

`record archive` keeps a draft as it is (a manifest n+1); nothing done is lost. A recording made
before this slice is read as it is.

## Package generation (`record stop`)

```
record stop [--lab-dir <dir>] [--package-id <id>] [--requires <package_id>]
            [--game <g>] [--server <s>] [--locale <l>]
            [--timeout-ms <ms>] [--arrival-timeout-ms <ms>] [--application-arrival-timeout-ms <ms>]
            [--template-margin-bound <d>] [--dry-run] [--state-dir <dir>]
```

#463 RM-1 (0.12.72): `--template-margin-bound <d>` (0 to 1, default 0.03; `record ready` and `record
review` take it too) is the bound of the warning `record_template_near_threshold` ("Self-checks",
item 11); it changes nothing that passes or refuses and nothing of the package. A value outside 0
to 1 is `validation_failed` before anything is read. Fix round 2: on a recording whose package is
made and that has not changed since (`record ready`'s and `record review`'s `packaged`, `record
stop`'s `already_generated`) no self-check runs, so the bound is taken, checked as above, and has
no effect: no warning `record_template_near_threshold` is answered there.

`record stop` turns a recording with steps into one `linear_steps` package
(`linear-steps.md`) in a content container (`package-reference.md`, "Containers"), checks it
the way actingd will load it, writes it, and closes both states. Other flags and positional
arguments are refused (`validation_failed`, exit 2), so a mistyped `--lab-dir` never skips
the package directory.

| state | `record stop` |
|---|---|
| no Lab recording, or one without steps | as before: the session file is stopped, `lab: null` (an empty Lab recording is stopped too) |
| an active Lab recording with steps | the package is generated, checked and written (below); `lab.status: "generated"` |
| a stopped Lab recording with a package | nothing is generated; with `--lab-dir` the package is copied there again (steps 1 and 3 of "Writing"); `lab.status: "already_generated"` |
| a stopped Lab recording marked again since its package was generated (Workflow #390 LAB-2, `amended_at_unix_ms`) | the package is generated, checked and written again ("Marking after stop"); `lab.status: "regenerated"` |
| the session file was already stopped (for example by v0.9.0) but the Lab recording is active | generated as above; `lab.session_already_stopped: true` |
| Workflow #449 REC-ARCH: the session is archived (`record archive`, "Archiving") | refused `record_session_not_active` (exit 3, `details{reason: "recording_archived", record_id}`) before anything is read or written; `record reopen` makes it active again |

**`--dry-run`** (also the global `--dry-run`) runs everything: the pre-checks, generation,
admission, the first decision, the cross-check and the `--lab-dir` checks. It writes nothing,
both states stay active, and the output has `status: "validated"`, `lab.status: "validated"`,
`lab.would_write[]`, `lab.lab_dir_status: "to_write" | "to_replace"` and `lab.lab_dir_to_create`.
Its `lab.warnings` are those the final stop prints: run it first, mark what it asks for, then
run `record stop`. The final stop closes the recording; afterwards `record mark` takes marks on
its existing steps only and `record stop` generates the package again ("Marking after stop"); a
missing pop-up is inserted after the stop (#463 R4, "Inserting an optional step after stop"), any
other missing step means recording again.

### Marking after stop

Workflow #390 LAB-2 (compromise L-02). A stopped recording whose package was generated (the
session file stopped too, as `record stop` leaves it) takes `record mark` on its existing
effective steps. All of this section, and the regeneration at `record stop`, acts on the recording
the instance's session header names; #506 T1: a stopped recording whose header a later `record
start` replaced is named again with `record reopen --record-id <id>`, which writes its header
`stopped`, not `active` ("record reopen"), and then takes all of it as before. It takes: marks
(added, reused, removed, forbidden, an anchor), samples, pages, clicks, click guards and retries
(an executed click is still replaced by another click only after `--reopen-step`, which is a step
operation), transitions and optional steps, under the usual rules.
#463 R1 (fix 1): it also takes a select ("Selecting in a list"), declared or declared again: on a
step whose tap has an outcome on record the select turns that tap into its click, without
recording again, when the tap lies in the slot the pressed name selects on the primary frame
(`select_press_mismatch` otherwise; a drag, a long press, a followed or retried click and the last
step are refused, `record_select_invalid`), and the whole select is self-tested again on the
step's kept frames; the tap's own rectangle, source and mark stay beside the select
(`select.click_before`), and `clear_select` gives them back, so that the recording generates the
package it generated before. #463 R2: it also takes an ending ("Endings"), and gives one up. #463
R4: it also takes an optional step after the effect of one of its steps, from a frame, and gives
one up ("Inserting an optional step after stop"). #463 S2-5: it also takes boxes on its steps, and
a press box on a tap or a long press recorded by its point gives that click its rectangle without
`--reopen-step`, the press staying as recorded ("Drawing a box"). #463 S2-6: it also takes a
step's choice mark, and the select that refines it, on every step but its last ("Marking a choice
first"). #463 S2-8' fix round 1: it also takes the two step operations `fold_scan` and
`unfold_scan` ("Folding swipes into a scrolling search"), which change no screen and send nothing:
the swipes recorded before a press folded into its scrolling search, and the fold undone, under
the fold's rules, its refusals of what only a stopped recording holds among them (an inserted
optional step in the range, `inserted_in_range`, or after a swipe of it, `would_lose_inserted`);
while a fold stands, the next `record stop` refuses `scan_not_selected` and keeps the package
generated before. #463 KR-1: it also takes a key, declared on a step or taken back, an executed
click replaced by it without `--reopen-step` ("Key steps"). It takes no other new step (a frame
that is not the targeted step's primary frame; an ending, "Endings", is not a step and is taken),
no other step operation and no application operation: each is
`record_session_not_active` (exit 3) with `details{reason: "recording_stopped", change}`, and
nothing is written; nor does any `--record` device command (`record_session_not_active`).

- A change that is written sets the recording's `amended_at_unix_ms` (the status stays
  `stopped`); the output says `after_stop: true`. `--dry-run` writes nothing.
- The next `record stop` generates the package again through every stage of this section:
  pre-checks, generation, admission, first decision, cross-check and writing, which replaces
  `lab/out/<package_id>.<ext>` and, when `--lab-dir` is given again, `<lab-dir>/<package_id>.<ext>`
  in place. Each generation option `record stop` gives wins; otherwise the package keeps the value
  it was generated with (package id, game, server, locale, `--requires`, arrival timeouts),
  except the task timeout, which without `--timeout-ms` is computed again because the marks may
  change the steps' effects and transitions it is computed from. The recording's artifact is
  replaced and `amended_at_unix_ms` cleared; `lab.status` is `regenerated` (`validated` with
  `--dry-run`). A refusal leaves the recording, its old package and `amended_at_unix_ms` as they
  were.
- Without a change since the package was generated, `record stop` answers `already_generated`
  as before.

A refusal before the writing stage leaves the recording and the session active and writes
nothing; a failure during writing is described under "Writing" (with `written_files`). Fix the
recording and run `record stop` again.

### Pre-checks

Only the effective steps count (neither dropped nor converted to a transition), numbered 1..n in
the order a run meets them (`artifact_step`): the steps recorded on the path by their serial
numbers, each followed by the optional steps inserted after it after the stop, by theirs (#463 R4,
"Inserting an optional step after stop"); a recording without an inserted step is numbered in the
order of its serial numbers. The rows below count steps by these numbers; where a refusal's
`details` name a step, `step` is its serial number and `artifact_step` its number here.

| check | code (exit) |
|---|---|
| at least two steps | `record_no_steps` (3) |
| an application entry step is step 1 only | `record_application_entry_not_first` (3) |
| steps 1..n−1 each have one effect (a click, a select step's demonstrated press, an application operation or, #463 KR-1, a key) | `record_step_click_missing` (3) |
| step n only recognizes | `record_final_step_has_click` (3) |
| every step but the application entry step has a mark; every page transition has a mark | `record_step_without_recognition` (3) |
| at most 1000 steps with an effect | `record_too_many_steps` (3) |
| game, server and locale are known: the stop options, else the recording (`record start`), else (game and server) the instance configuration, else (game and server; #463 S2-1b) the instance's row of `policy.facts.instances` in the configuration of the installation the program runs from, taken whole or not at all (fix round 1: both when the others give neither, the other one when the one they give is the row's, else nothing), as `record ready` reads them ("What a recording still lacks: `record ready`") | `record_locale_missing` (2) |
| `--package-id` (default `<game>.<server>.<task_id>`) is not empty, at most 256 bytes, without control characters | `validation_failed` (2) |
| `--requires`: not empty, at most 256 bytes, without control characters, not this package's id, and not on a package whose step 1 is an application entry (`details.reason`: `prerequisite_id_invalid`, `prerequisite_self`, `application_entry`) | `record_requires_invalid` (2) |
| after a `stop` step the next effect is a `launch` or `restart` | `record_step_after_stop_invalid` (3) |
| R25: after the last `launch` or `restart` a later step is the main interface (the kernel predicate `linear_main_interface`: page anchor `home`, or `step_<nn>_home` from `record mark --page home`) | `record_application_without_home` (3) |
| Workflow #339, in this order: step 1 is not optional (the entry gate checks only step 1); step n is not optional (every run ends on it); an application step is not optional (no conditional restart); the main interface after the last `launch` or `restart` (the first later step `linear_main_interface` recognizes) is not optional (`details{step, artifact_step}`) | `record_optional_first_step`, `record_optional_final_step`, `record_optional_application`, `record_optional_restart_segment_end` (3) |
| `--timeout-ms`, `--arrival-timeout-ms` and `--application-arrival-timeout-ms` given explicitly lie in 1..=1800000 | `validation_failed` (2) |
| every live frame and template crop still has its recorded sha256 and the recording's size | `record_frame_hash_mismatch`, `record_frame_size_mismatch` (3) |
| #463 S2-6: every step marked as holding a choice is refined by its select (checked after the optional steps' positions and before the select steps' rules; "Marking a choice first") | `record_select_invalid`, `choice_not_refined` (3) |
| #463 S2-8': no press step holds a fold that no scrolling select reads (checked after the select steps' rules; a folded swipe is no effective step and is numbered nowhere; "Folding swipes into a scrolling search") | `record_scan_invalid`, `scan_not_selected` (3) |
| #463 S2-9a: every scrolling select that reads its list to its end declares its end mark (checked after the folds; "A scrolling choice: reading the list to its end") | `record_scan_invalid`, `end_not_recorded` (3) |
| #463 KR-1: every step that presses a key gets a guard (fix round 1: by a click step's rule, the guard it names, else its page's first template, colour or colour digest, or check mark; checked after the select steps' rules and the scrolling selects' ends; "Key steps") | `record_key_invalid`, `guard_missing` (3) |

A `--requires` that does not start with `<game>.<server>.` adds the warning
`requires_prefix_mismatch`. Steps whose click or application operation is marked
`needs_review` are not refused; they are listed in `lab.steps_needing_review` (#463 KR-1 fix round
1: a key step by the press it replaced, "Key steps").

#463 S2-1: a recording that fails pre-checks is refused with the first of them the generator meets
(the code and details above, as before), its `details` adding `missing_total`, how many
pre-checks of the recording it fails, and `hint: "record ready"`, the read that lists every one at
once with its word ("What a recording still lacks: `record ready`"). The checks of an option's form
(`--package-id`, `--requires`, the timeouts) answer as before, without these two. Fix round 2: a
check of `--package-id` or `--requires` met after a failed pre-check no longer ends the count: the
generator goes on, and `missing_total` counts every pre-check the recording fails.

### Pages and documents

Numbers in page and operation ids have one width: two digits, or the digits of n above 99.

- Step i's page is `step_ii`, or `step_ii_<name>` with `--page <name>`; the application entry
  step has no page and its operation starts `from: "any"` (`entry_page: "any"`). A page
  transition after step k is the page `transition_kk`. Each page's rule is
  `{"required": [...]}`: the step's (or transition's) own marks and reused marks, without the
  members of its `any_of` checks and (#463 L2 fix 1) without the located-text mark its click
  follows, which is the click's guard only. Workflow #390 LAB-2: a step's page adds `"forbidden": [...]`,
  the marks it forbids ("Forbidden marks and anchors"); its anchor is not listed in `required`
  (the anchor declares the page, which requires the anchor's target `page/<page>`), and a page
  whose rule would be empty then has none. A page transition's rule only requires.
- Every own mark of an effective step and of its page transition is one target:
  `verify_templates[]` (`template: "assets/<name>.png"`, `region` the search area,
  `threshold` when declared), `color_probes[]` (`expected` and `max_distance` when declared, or
  the `color_digest.v1` digest), `ocr_targets[]`, `checks[]`. Templates and color probes carry
  a `provenance` object. Workflow #390 LAB-2: the template that anchors a page is that page's
  `anchors[]` entry instead (its `id` the page id, its provenance naming the mark as `mark_id`),
  whose target is `page/<page>`; every reference to it in the package (a guard's `target_id`, a
  followed click's `target_id`, a check member, another page's required or forbidden marks) names
  `page/<page>`.
- #411 Lab B-9: a value-test mark `<id>` is one `ocr_targets[]` entry per side, `<id>/left`
  and (when the right side reads a value) `<id>/right`, each with the side's region, languages,
  timeout, minimum confidence and model, `match_mode: "contains"`, `expected` the ten ASCII
  digits `"0"` to `"9"` and `case_sensitive: false` (the side's own verdict means "a digit was
  read"; the value test reads its text), and one `checks[]` entry `{"id": "<id>", "value_test":
  {"left": {"target_id": "<id>/left", "trim", "value", "part"?}, "op", "right"?}}` whose
  `right` is `{"const"}` or `{"target_id": "<id>/right", "trim", "value", "part"?, "mul",
  "add"}`. The page rule requires the value test as any own mark (not as a member of an
  `any_of` check); the side targets are never in a page rule.
- `control.json`: `Lab-1y.control.v2`, `execution_mode: "linear_steps"`, the package id, game,
  server, resolution (the recording's frame size), `entry_task_id` (the task id),
  `prerequisite_package_id` with `--requires`, `timeout_ms`, `step_timeout_ms` and `max_steps`
  (the number of steps with an effect). `resources/operations/resources.json` is
  `{"schema_version":"1.0","resources":[],"resource_count":0}`.
- `task.json` (schema `0.9`): `server_scope: [server]`, the locale, the recording defaults,
  `timeout_ms` and `max_steps` equal to the control's, `target_page` the last page, and the
  `scheduling_outcome` mapping `{"outcome_key": "<task_id>_done", "effect":
  "no_designated_effect", "terminal_pages": [<last page>]}`, then (#463 R1) one mapping per select
  step, its `on_empty` key on its page ("Selecting in a list"), then (#463 R2) one per ending, its
  key on its page, in the order the recording took them ("Endings").
- #463 R2: an ending's page is `ending_kk`, or `ending_kk_<name>` with its `page`, `kk` its number
  in the order the recording took the endings, in the width of the steps' numbers; its rule is
  `{"required": [...]}`, its own and reused marks as a step's page; its own marks are targets as a
  step's, their provenance naming the ending by its key (`ending`) and no step. The task's
  provenance adds `endings[{ending, outcome_key, page, frame_sha256, sample_sha256, frame_size,
  marks, marked_at_unix_ms}]`. A recording without an ending generates the same bytes as before.
- A click step's operation is `step_ii_click`: `from` its page, `to` and `expect_after.page_id`
  the next page, `click: {"kind": "rect", …}` with the recorded rectangle (Workflow #396
  REC-4: `{"kind": "target", …}` or `{"kind": "offset", …}` for a click that follows a template,
  see "Following a template"; Workflow #390 LAB-2: `{"kind": "drag", "from", "to",
  "duration_ms"}` with the recorded rectangle and destination for a drag, `{"kind": "long_press",
  "x", "y", "width", "height", "duration_ms"}` with the recorded click box for a long press;
  #411 Lab BD: `{"kind": "single_touch_drag_with_vertical_brake_v1", "from", "corner",
  "horizontal_duration_ms": 200, "corner_hold_ms": 150, "brake_distance_px": 100,
  "brake_duration_ms": 200}` with the recorded rectangle as `from` and the corner box for a
  brake drag; Workflow #406 T4: `{"kind": "single_touch_path_drag_v1", "box", "turns",
  "min_segment_px", "duration_ms", "corner_hold_ms"}` with the recorded rectangle as `box`,
  compiled to `box_rect`, for a path drag, whose first decision `record stop` checks as a path
  of `turns + 2` points inside the box, its segments summing to `duration_ms`, with the declared
  corner hold; see "Drags and long presses"),
  `expect_after.timeout_ms` the arrival timeout T (`--arrival-timeout-ms`, default 15000),
  `interval_ms` 500, `post_delay_ms` 200, and `retryable`, `max_attempts`,
  `retry_interval_ms` only when the step declares a retry. Its guard target is (#463 L2 fix 1)
  the located-text mark a click follows, a mark of the step and of no page rule; otherwise it
  comes from the page's required marks only: the template a click follows, the click guard, the
  click source unless it is OCR, the first template, the first color or color digest, the first
  check. A followed template that is not a required mark of the page, and a followed located-text
  mark that an `any_of` check names or whose page would need it (`page_needs_followed_text`), are
  refused with `record_click_follow_invalid`. The guard's `expected_rect` is
  the template's search area, the color or digest region, or the bounding box of the check's
  members. #411 Lab B-9: a value test named by `--click-guard` guards as a check does,
  `"check": "<id>"`, with `expected_rect` the bounding box of its sides' regions (a value-test
  member of a check counts with that box). A page with only OCR marks gives no guard and
  `unguarded_trusted_coordinate: true`, unless the click follows one of them, a located-text
  mark, which then guards it (`verify_text`). #463 R1: a select step needs a guard: its page needs
  a template, color, color digest or check mark (`record_select_invalid`, `select_problem:
  guard_missing`). #463 KR-1 fix round 1: a key step's guard target by the same rule, the click
  guard, then the first template, color or color digest, check (it has no click, so no followed
  mark and no source); a page that gives none is a failed pre-check, `key_guard_missing` ("Key
  steps").
- #463 R1: a select step's operation is `step_ii_select`, with its `select`, its guard, its
  `expect_after` and its `post_delay_ms` and no click; its layout is in `candidate_layouts[]`, its
  slots' targets in `ocr_targets[]` and its policy document is `policies/step_ii_select.json`
  ("Selecting in a list"). A recording without a select generates the same bytes as before.
- #463 S2-6 (fix round 1: of every select step, marked as holding a choice or not): `control.json`
  adds `variables`, one `ordered` entry per select step, in path order, after `max_steps`, and the
  step's policy document reads it ("Selecting in a list", "The wanted value is a variable of the
  package"). A recording without a select step generates the same bytes as before.
- An application step's operation is `step_ii_app`: `application: {"action"}`,
  `expect_after.timeout_ms` the application arrival timeout A
  (`--application-arrival-timeout-ms`, default 90000), `post_delay_ms` 1000, no guard and no
  retry.
- A transition is `{"kind": "page", "page_id": "transition_kk"}` (with `timeout_ms` when
  declared) or `{"kind": "window", "min_ms", "max_ms"}`.
- An optional step's operation adds `"optional": {"settle_ms": S}` (`linear-steps.md`,
  "Optional steps"); its operation provenance and its entry in the task provenance add
  `"optional": {"settle_ms", "marked_at_unix_ms"}`. A run is a maximal sequence of consecutive
  optional steps; the page after it is its skip target N. A recording without optional steps
  generates the same bytes as before.
- `control.step_timeout_ms` is min(T, 60000); a larger T adds the warning
  `step_timeout_clamped`. Without `--timeout-ms` the task timeout is
  `S·[step 1 is no application entry] + Σ a·(g + w + (b − w)⁺ + p + T) + Σ_app 10000 +
  Σ (a − 1)·(r + S) + Σ_runs max(settle) + 10000` over the steps with an effect, where S is the
  step timeout, a the attempts, g the duration of a drag or long press (Workflow #390 LAB-2; 0
  for a tap and an application operation; #411 Lab BD: 550 for a brake drag), w max(post delay,
  window minimum), b the window maximum (0 without), p the page transition timeout (T without
  its own, 0 without a page transition), T the arrival timeout (A for an application step), r
  the retry interval, and max(settle) the
  largest `settle_ms` of a run of optional steps: the sums before it count every optional step
  as shown, the longest path, and a run settles at most once, only when it is skipped. Above
  1800000 it is clamped and the warning `task_timeout_clamped` added. The default covers the
  usual path only; give `--timeout-ms` for more.
- `provenance` (top level and per operation) records the recording, the generator, every step
  (record index, page, frame and sample sha256, frame size, marks with their mark-time result
  and margin, click, application, transition), the warnings, `arrival_by_time_window` and the
  cross-check. `generated_at_unix_ms` is the recording's `updated_at_unix_ms`, so the same
  recording generates the same bytes again.
- #463 L2: a located-text mark is its `ocr_targets[]` entry with `locate` and, when declared,
  `unique`; a click that follows it is `{"kind": "target", …}` or `{"kind": "offset", …}` on it,
  guarded by it (`verify_text`, `expected_rect` its region) and (fix 1) named by no page rule,
  and its operation adds
  `"input_recheck": {"kind": "fresh_frame"}`: the guard is evaluated again on one fresh frame
  of the step's page and the input drawn from that frame ("Following a located text"). The
  default task timeout does not count that fresh frame (one capture of the step's page, within
  the margins of the usual path). A recording without a located-text mark generates the same
  bytes as before.
- #463 R1: the default task timeout adds `S` for each select step, its confirmation on a fresh
  frame.

### Container and name

With a template mark the package is a ZIP of the content-directory layout, otherwise one
`actingcommand.package.content-json.v1` document; both hold the same files:

```
control.json
resources/operations/resources.json
resources/operations/<task_id>/task.json
resources/operations/<task_id>/assets/<name>.png      (ZIP only)
```

JSON documents are pretty-printed with a final newline. The ZIP has no directory entries,
`/`-separated ASCII names in byte order, deflate and the timestamp 1980-01-01; the JSON
container lists the files in path order. Workflow #336 PKG-S5 (option 丙): the package is
named by its `package_id`, as `<package_id>.zip` or `<package_id>.json`; no digest of it is
computed, recorded or answered. `--package-id` (or the default `<game>.<server>.<task_id>`)
must therefore also be one path segment usable as a file name (`validation_failed`, exit 2).

### Self-checks

Preparation uses `PreparedContainedTask` and the same linear candidate-set and target-consensus
budget rules as Runtime. First-decision simulation uses the same kernel observation and guard
owners. The recorder emits no `target_consensus` declaration: its per-frame cross-checks and
first-decision result describe the generated package only, and do not certify multi-frame
consensus, live OCR/provider execution or prerequisite recovery. Author-supplied declarations
are checked by `package preflight` through that same preparation owner; actual sample and
guard execution still requires the corresponding frames, provider and Runtime evidence.

1. **Container round trip.** The encoded bytes expand (`expand_content_container`) to exactly
   the generated files, compared entry by entry (path and bytes); a difference is
   `record_artifact_admission_failed` with `details{stage: "container_round_trip", paths}`.
2. **Admission.** The kernel admits the files as actingd loads a content directory: source
   compilation, declarations and the `linear_steps` rules, with the Lab's OCR
   provider when it has one (admission never calls it). A refusal is `record_artifact_admission_failed` (3) with
   `details{stage, loader_code, detail, declaration{file, pointer, reason}}`. #463 L2 fix 1: the
   static read budget of OCR targets ([ocr-fields.md](ocr-fields.md)), a guard's reads (a
   located-text guard's among them) and a page's, is checked only here, never when a mark is
   recorded (a mark's self-test evaluates its one target alone): an author learns of an exceeded
   budget at `record stop`, for a guard as `loader_code` `resource_declaration_invalid` with the
   pointer `/operations/<i>/guard`.
3. **First decision.** The offline simulation of the package on recorded frames:
   - a package with an application step, on its first live frame, must be refused with
     `application_effect_requires_assigned_application` before any capture:
     `first_decision{status:"not_evaluated", reason:"lab_application_effect_offline",
     refusal}`; when step 1 is a click, the warning `first_decision_not_evaluated` says its
     click was not simulated;
   - without an OCR model, a step 1 that involves OCR (an OCR or, #411 Lab B-9, value-test
     mark, or a check with such a member, among its required marks, which includes a
     trusted-coordinate step; #463 L2 fix 1: or a click that follows a located-text mark, whose
     guard reads OCR though the page does not) is not
     simulated: `first_decision{status:"not_evaluated", reason:"lab_ocr_unavailable"}` and the
     warning `first_decision_not_evaluated`; with one it is simulated like any other step;
   - otherwise step 1's primary frame must give `would_click` of `step_01_click` with the
     point inside its rectangle. When that click follows a template (Workflow #396 REC-4),
     every live frame of step 1 (the primary frame and the samples) is simulated, and each must
     give the point inside the box the followed template gives on that frame, as the admitted
     evaluator matches it (the match box, or its corner plus the scaled offset); the decision
     shown is the primary frame's. #463 L2: a click that follows a located-text mark is checked
     the same way, against the box the admitted evaluator finds its names in on each frame; as
     its operation rechecks its guard on one fresh frame, each simulation is given the frame
     twice, the second time as that fresh frame. Workflow #390 LAB-2: a drag must be a swipe
     from inside its rectangle to inside its destination over its duration, a long press a long
     tap at its
     point over its duration. #411 Lab BD: a brake drag must be the kernel's
     `SingleTouchDragWithVerticalBrakeV1` with (x1, y1) inside its rectangle, (x2, y2) inside
     its corner box, x3 = x2 and y3 = y2 − 100, and the four constants (200, 150, 100, 200).
     A step 1 that forbids an OCR mark involves OCR as one that requires it does.
   - #463 R1: a select at step 1 involves OCR (its slots' names). With an OCR model the kernel's
     dry run of the select decides on the primary frame with the policy document as packaged (the
     wanted value's default); every slot must read a known name there. An empty decision is the
     run's normal end: `first_decision{status: "would_end_empty", operation_label, outcome_key,
     frame}` (the offline simulation does not report it: an empty end counts its step,
     `offline_simulation_executed_step_invariant`). A selected slot is then simulated as the run
     taps it (with the evaluation instant `generated_at_unix_ms`, the confirmation on the same
     frame): `would_click` of `step_01_select` with its point inside that slot's click box, the
     decision with its `slot`.
   - #463 KR-1: a key at step 1 ("Key steps") is simulated on its primary frame and must give
     `would_press_key` of `step_01_key` with its key, `back`, the decision shown with its `frame`;
     a key has no place on the screen to judge.

   Anything else is `record_artifact_admission_failed` with the decision.
4. **Cross-check.** Every target is evaluated on its own with the admitted evaluator, OCR
   with the Lab's OCR provider; without an OCR model OCR is not called and counts as
   undetermined. #411 Lab B-9: a value test is OCR: without a model it is undetermined, never
   passed, and with one the admitted evaluator evaluates it as the Runtime does. A check is
   derived from its members. A page matches
   when every required target passes and (Workflow #390 LAB-2) no forbidden target passes, does
   not when a required one fails or a forbidden one passes (`record_step_self_mismatch` names it
   in `forbidden_passed`), and is undetermined otherwise.
   - **Self.** Every page on every live frame of its step (the primary frame and the samples,
     never a superseded frame; a page transition on its own frames) matches or is
     undetermined; a page that does not match one of its own frames is
     `record_step_self_mismatch` (3) naming the frame.
   - **Guards on located text** (#463 L2 fix 2). The followed located-text mark is no mark of a
     page, so the pages above do not evaluate it: for every step whose click follows one, its
     guard (the located-text target, by the names the mark now holds) is evaluated on every live
     frame of the step as a page's targets are. Found on each is a pass. Not found on a frame is
     `record_step_self_mismatch` (3, `details{step, record_index, mark_id, frame_id, failure}`,
     `failure` the kernel's typed reason), except on a step whose names were changed after its
     press: its recorded frames show the demonstration, not the new value, so such a frame is
     listed with the step in `names_changed_after_press[].frames_without_names` and does not fail
     the cross-check. Without an OCR model the guard is undetermined, the status is
     `partially_evaluated` and `guards_not_evaluated` lists those steps. The result lists each such
     step in `located_text_guards[{step, record_index, mark_id, frames[{frame_id, result:
     "found" | "not_found" | "undetermined"}]}]`. The first decision (item 3) evaluates step 1's
     guard before, on the same frames, and refuses a frame on which the names are not found.
   - **Choices read back** (LINEAR-IDENTITY, "Reading the choice back on the next step"). The mark
     that reads a select's choice back is no mark of a page either: on every live frame of its
     step its target, evaluated by the admitted evaluator, is mapped by the identity declaration
     the select's layout declares, as the kernel maps it after the select's arrival, and must be
     the name the select pressed. Another name or none on a frame is `record_step_self_mismatch`
     (3, `details{step, record_index, mark_id, frame_id, select_step, select_record_index, reason:
     "identity_mismatch", identity_state, expected_identity, observed_identity?, read}`), which
     `record ready` lists. As in the other items, `step` (the mark's) and `select_step` are steps'
     numbers in the package, `record_index` and `select_record_index` their serial numbers, the
     numbers `record mark` takes (where `select_step` of a refused mark is one). A mark of the
     select that no step of the package holds as its own is `record_artifact_admission_failed`
     (`stage: cross_check`), never skipped. Without an OCR model it is undetermined, the status
     `partially_evaluated` and `identities_not_evaluated` lists those steps. The result lists each
     in `identity_reads[{step, record_index, mark_id, select_step, select_record_index, pressed,
     frames[{frame_id, result: "pressed" | "undetermined"}]}]`.
   - **Arrival gate.** After the effect of step k the run first waits for its gate: the page
     transition, or page k+1; without a page transition, the gate of a step followed by a run
     of optional steps is the run's skip target N, and an optional step's gate is checked in
     item 7. When the gate matches on a live frame of step k, the run cannot
     confirm that the effect took place: without a window transition this is the warning
     `arrival_unconfirmed` (`step`, `gate`, `frames`, `message`); with one, step k is listed in
     `arrival_by_time_window` (its arrival rests on the window's lower bound, which must be
     long enough). An undetermined gate is the same warning with `reason: "not_evaluated"`
     (or the same listing with a window). Templates match with `ccoeff_normed` by default and
     do not see an overall darkening: when a pop-up darkens the background, mark a darkened
     bright area with `--color` or a color digest, or declare a window. The gate of the
     application entry step is `not_applicable`.
   - **Names changed after the press** (#463 L2 fix 1). No check compares a step's recorded
     press with its generated click: a step 1 that follows a located-text mark is judged by the
     box its names give on each frame (item 3). A step whose names were changed after its press
     ("Following a located text") therefore neither fails for the difference nor passes
     silently: it is listed in `names_changed_after_press[{step, record_index, mark_id,
     recorded_point, frames_without_names?}]`, present only when a step is.
   - **Going again** (LINEAR-AGAIN, "Going again after stop"). After the judgements above, the
     again's block page on the frames given with it (it must match) and on the frames recorded
     after each press of its block (it must not pass), `record_step_self_mismatch` otherwise.
   - The result is `cross_check{status: "passed" | "partially_evaluated", self, gates,
     margins, single_sample_steps, names_changed_after_press?, located_text_guards?,
     guards_not_evaluated?, identity_reads?, identities_not_evaluated?, again?}`, also in the package
     provenance; `located_text_guards` is present only when a step's click follows a located-text
     mark, `guards_not_evaluated` only when such a guard was undetermined, `identity_reads` only
     when a select's choice is read back and `identities_not_evaluated` only when such a mark was
     undetermined.
5. **Entry overlay.** Step 1's page is evaluated on its live frames with every channel times
   0.45, rounded down. When it still matches, the warning `entry_overlay_insensitive` asks for
   a `--color` or color digest mark on a fixed bright area: a darkening pop-up over step 1
   would be taken for step 1 and a prerequisite package would not run. Undetermined gives the
   same warning with `reason: "not_evaluated"`. For an application entry step it is
   `entry_overlay{status:"not_applicable", reason:"application_entry"}`.
6. **Stop.** The page after a `stop` step is the desktop or the launcher: the warning
   `application_stop_target_external`.
7. **Optional steps** (Workflow #339). For every run, with the step k before it and its skip
   target N, on live frames with the evaluator of item 4 (#463 R4: an optional step inserted after
   the stop is a member of its run as a recorded one is, and is refused the same way):
   - a. An optional page must not pass on a screen a run may show when it is absent: the
     frames of step k (of its page transition when k has one; nothing for an application
     entry step), the frames of N, and the frames of another optional step of the run.
     Otherwise `record_optional_step_ambiguous` (3, `details{step, record_index, page, against,
     frames}`, `step` the optional step's number in the package, `record_index` its serial number,
     the one `record mark --step` takes (#463 R4 fix round 2: the two differ once a step is
     inserted after the stop or dropped); `against`: `previous`, `skip_target` or
     `other_optional`): the run would click the pop-up
     on that screen. Give the optional page a mark that does not hold there, such as the
     pop-up's title template or a button.
   - b. N must not pass on a frame of an optional step:
     `record_optional_skip_target_insensitive` (3, `details{step, record_index, optional_step,
     optional_record_index, frames}`, `step` and `optional_step` the package's numbers of N and of
     the optional step, `record_index` and `optional_record_index` their serial numbers, the ones
     `record mark --step` takes).
     Under the pop-up the run would take the screen for N, so a close click that did not
     register, a changed pop-up or a pop-up never recorded would pass silently. Templates do
     not see an overall darkening: add a `--color` or color digest mark on a bright area of N
     that the pop-up darkens (or, for a small pop-up that does not darken, a mark in the area it
     covers); the stored frames suffice.
   - c. One pop-up recorded more than once: an optional page that passes on another optional
     step's frames with exactly the same click rectangle (#463 KR-1 fix round 1: or, both closed
     by the key, with the same key and the same marks required and forbidden, "Key steps") is not
     refused. `optional_steps[]`
     names the earlier copy in `same_as`, and each such pair adds one `arrival_unconfirmed`
     warning (`same_as`, `gate`, `frames`) on the step whose old screen passes as the other's
     page: after its click the same position may be clicked again. With a window transition
     on that step it is listed in `arrival_by_time_window` instead.
   - d. The arrival gate of step k is N (item 4); its `arrival_unconfirmed` message adds that a
     run without the pop-up fails after the settle when the screen leaves step k's page, and
     that a detour back to the same page after a confirmation needs a page-graph package or two
     packages.
   - e. An undetermined evaluation (OCR) is the warning `optional_ambiguity_not_evaluated`
     (`check` names the refusal it stands for, with that refusal's details) and makes the
     cross-check `partially_evaluated`; it does not refuse.
   - f. Every pair of frames and page is evaluated once, and the gate of an optional step
     without a page transition is the result of b (`distinct` or `not_evaluated`). Any refusal
     comes before every warning.
8. **Select steps** (#463 R1, "Selecting in a list"). On every live frame of every select step the
   kernel's dry run of the admitted package decides, with the default and with the pressed name: the
   step's page must be the one page of the package that passes on the frame (the page rule and the
   layout share the frame; #463 SC-1, as the kernel's code has it: the run's confirmation frame is
   recognised against every page of the package, two that pass are
   `contained_task_recognition_conflict` and one that is not the step's page, or none,
   `selection_page_changed`), every slot's name reads a known name, and on the primary frame the
   pressed name selects a slot, the one the recorded press hit. A frame that does not hold is
   `record_step_self_mismatch` (3, `details{step, record_index, frame_id, reason, …}`, `reason`
   `self_test_error` with the kernel's `failure`, `select_name_unread`, `select_pressed_absent` or
   `select_press_mismatch`, as at mark time). Fix 1: the page of a step the mark already knew is
   refused at mark time (`select_other_page_passes`); another page that passes here (a step
   recorded after the select) is `self_test_error` with the kernel's `select_page_mismatch`.
   #463 SC-1, the other way round, after the step's own frames, so that a failure there is
   answered first, with the evaluator of item 4: where the select step's page passes on a live
   frame that is not its own, does another page of the package (another step's, a page
   transition's, the select step's own transition's among them, an ending's) pass there too? Fix
   round 1 (the coordinator's ruling after the review): the run's select confirms before its press,
   on a fresh frame of the select step's own screen or, taken on arrival before the screen changed,
   of the screen left after the press of the step before it; it never meets a screen after its own
   press in the same run. A screen after the press may be the select step's own screen as a later
   run finds it, or another screen on which the list's marks stay visible; the recording does not
   say which. So:
   - on the frames of the step before the select step (the nearest step before it that is not
     optional, its page transition's frames when it has one, else its own: the group item 7a
     calls `previous`; the optional steps between are item 7b's), each other page that passes
     beside the select step's page is `record_step_self_mismatch` with `reason`
     `select_page_passes_on_other_frame` (`details{step, record_index, frame_id, reason, page,
     other_page, other_step, other_record_index, other_transition | other_outcome_key,
     frame_step, frame_record_index, frame_transition}`: the select step and its page, the frame
     and whose it is, the other page and whose it is); `record ready` lists each (`what`
     `selects`, the select step, `frames` the frame, `page` the select step's page). On such a
     screen the run's select would see two pages and fail;
   - on every frame after the select step's press (every later step's own frames, its page
     transition's frames, and every ending's frames), each other page that passes beside the
     select step's page is the warning `record_select_page_passes_after_press`: `{code, step,
     record_index, page, frames, frame_step?, frame_record_index?, frame_transition?,
     frame_outcome_key?, other_page, other_step?, other_record_index?, other_transition?,
     other_outcome_key?, after_press}` (`step`, `record_index` and `page` the select step's,
     `frames` the frames and the `frame_` members whose they are, a step's, `frame_transition`
     true for the frames of its page transition, or an ending's; the `other_` members the other
     page and whose it is; `after_press` `true`, the frames come after the select step's press).
     Fix round 2 (the coordinator's ruling): one warning for each select step, owner of the
     frames (a later step's own frames, a later step's page transition's, an ending's) and other
     page, as `arrival_unconfirmed` and `record_optional_step_ambiguous` carry theirs: `frames`
     lists every frame of that owner on which the two pages pass, in the order the owner holds
     them, none left out; the warnings come in the order of the owners (the later steps in path
     order, each step's own frames before its page transition's, then the endings), then of the
     other pages (the steps' pages in path order, each followed by its page transition's, then
     the endings'). It is the fact only: on those frames both pages pass, and a select step's
     confirmation requires that exactly one page of the package is recognised on the screen it
     meets. It refuses nothing
     (exit 0 on actinglab's own line, on the `--via` line and through MCP: a warning changes no
     exit status) and is not the cases' `record_case_page_ambiguous`. `lab.warnings` lists these
     warnings after the warnings the provenance records (and before `record_template_near_threshold`,
     item 11), `record ready` lists them among its warnings when and where it lists those of item
     11 (its readiness unchanged), and `record review` shows each at the select step
     (`steps[].warnings`, the step whose `record_index` it names). The package's provenance does
     not carry them, so the package is byte for byte what it is without them;
   - the frames of the select step's own page transition are judged neither way, nor is any other
     frame before its press (an earlier step's, or the own frames of the step before it when the
     frames of its page transition are the ones judged).

   The result is the cross-check's `selects` (as `lab.selects`, each frame's decisions by their
   kind; #463 PRIV-SCAN: a public recording's provenance records each entry of named members only,
   "What a public recording records of a select"), present only with a select step; without an OCR
   model nothing is called, each frame is
   `undetermined`, the status `partially_evaluated` and `selects_not_evaluated` lists the steps
   (nor is the other way round judged then).
9. **Endings** (#463 R2, "Endings"; checked after the cross-check, items 4 to 7, and before item 8,
   so that an ending page that passes on the frames of a select step before the last press is the
   ending's refusal; fix 1: the order the code has).
   On live frames with the evaluator of item 4, in the order the recording took the endings: every
   ending's page matches its own frames (`record_step_self_mismatch`, `details{outcome_key, page,
   frame_id, failed}`), and passes on no frame of a screen the run may show instead of it, since the
   run evaluates the endings before the usual ending (the coordinator's ruling 4):
   `record_ending_ambiguous` (3, `details{outcome_key, page, against, frames, step |
   other_outcome_key}`) with `against`:
   - `previous`: the frames of a step after whose press the run awaits the endings: the step before
     the last, and, when it is an optional step, the step before its run and the run's members (a
     step's page transition's frames when it has one, the screen left after its press). The run
     would end on the ending before the result of that press showed;
   - `usual`: the frames of the last step, the usual ending: the ending would win wherever the
     usual ending shows;
   - `other_ending`: the frames of another ending: the two could not be told apart.

   Give up such an ending (`--remove-ending`) and take it again with a mark of its own screen, such
   as a template of its message. The usual ending's page passing on an ending's frames is no
   refusal (the ending wins there, as it should), but the warning `ending_usual_insensitive`
   (`outcome_key`, `page`, `usual_page`, `frames`). Fix 1: an ending page that rests on OCR marks
   alone (every mark it requires reads OCR: an OCR mark or a value test, or a check whose members
   all do) cannot be checked against those screens without an OCR model, and an ending that passed
   there would turn a failure into a silent success: `record_ending_invalid` with
   `ocr_alone_unchecked` at the first screen it could not be checked on (`details{page, against,
   frames, step | other_outcome_key}`), nothing written; run `record stop` where the Lab has its OCR
   model, or take the ending again with a mark of another family. Any other undetermined
   evaluation (an ending with a mark of another family beside its OCR marks, or the usual page's
   OCR marks on an ending's frames) is the warning `ending_ambiguity_not_evaluated` (`check`:
   `record_ending_ambiguous` or `ending_usual_insensitive`, with that check's details) and makes
   the cross-check `partially_evaluated`. Every refusal comes before every warning. The result is the
   cross-check's `endings[{ending, outcome_key, page, frames[{frame_id, result}], usual}]` (`usual`:
   `distinct`, `passes` or `not_evaluated`), as `lab.endings`, present only with an ending.
10. **Regression cases** (#463 S2-10, 0.12.70; the self-check `cases`, the last, run once every
    check above and the final package passed, since it reads the final package): the regression
    cases made from the recording, each run on the final package by the one runner of the case
    contract before it is written; a case that misses is `record_case_failed` (3), a page
    recognised beside another page of the package is no miss (`record_case_page_ambiguous`, or
    `record_case_ambiguous_not_written` for a case with no target to pin; warnings). See
    "Regression cases written with the package" below.
11. **Near a threshold** (#463 RM-1, 0.12.72; the coordinator's work order, after a package whose
    template mark passed its recorded frames by 0.013 read 0.947 on the device a moment later).
    Items 4, 7 and 9 already evaluate every template mark with the admitted evaluator, which gives
    its score and its threshold on each frame they judge (`cross_check.margins` lists the smallest
    `score − threshold` of each mark a page requires on its own frames, beside the colour and
    colour digest marks' `limit − distance`). For each judgement they keep, per template mark, the
    frame on which its score came nearest its threshold, on the side the judgement needs it:
    - `passes`: a template mark a page requires (the marks `cross_check.margins` lists: a check
      is no template, a member of an `any_of` check is not required on its own), on the live
      frames of its own step, its page transition's on the transition's, and an ending's on the
      ending's (items 4 and 9, "Self" and the ending's own frames);
    - `misses`: a template mark a page forbids, on the page's own frames (item 4); and on the frames
      of a screen a page must not pass on, the one template mark the page's not passing rests on,
      on each frame where every other mark it requires passes, none is undetermined, no mark it
      forbids passes and that one fails with its score below its threshold: the arrival gate on the
      frames of the step after whose effect it is awaited (item 4), an optional step's page against
      the step before its run, its skip target and another optional step of the run (fix round 2:
      not one closed by the same press, on whose frames item 7c lets the page pass), the skip
      target on an optional step's frames (item 7 a and b), an ending's page against `previous`,
      `usual` and `other_ending`, and the usual ending's page on an ending's frames (item 9). A
      screen on which the page passes is the check's own refusal or warning, as before; the entry
      overlay (item 5), a darkened copy of step 1's frames, is not judged so.

    A mark whose nearest score lies less than the bound from its threshold
    (`--template-margin-bound`, default 0.03; 0 warns of nothing) is the warning
    `record_template_near_threshold`: `{code, side, check, against?, step?, record_index?, page?,
    gate?, optional_step?, outcome_key?, other_outcome_key?, usual_page?, mark_id, frame_id, score,
    threshold, margin, bound}`, `side` a word of `template_threshold_side` (`passes` or `misses`),
    `check` the code the judgement answers when it fails (`record_step_self_mismatch`,
    `arrival_unconfirmed`, `record_optional_step_ambiguous`,
    `record_optional_skip_target_insensitive`, `record_ending_ambiguous`,
    `ending_usual_insensitive`) with the members that check names its place by, `frame_id` the
    frame of the nearest score, `score` and `threshold` the evaluator's there, `margin` how far the
    one lies from the other. It is the fact only: it proposes no mark, region or step, and it
    refuses nothing (exit 0 on actinglab's own line, on the `--via` line and through MCP: a
    warning changes no exit status). Colour, colour digest, OCR, value-test and check marks are
    not judged so. `lab.warnings` lists these warnings after the others, `record ready` lists
    them among its warnings once every self-check passed (its readiness unchanged; fix round 2:
    also when every self-check before `cases` passed and `cases` failed, by a case that misses or
    an error that ends it, its failures listed in `missing` as before), and `record review` shows
    each at the step its `record_index` names (`steps[].warnings`, absent when none; a warning of an
    ending names no step). The package's provenance does not carry them, so the package is byte for
    byte the same whatever the bound. On a recording whose package is made and that has not changed
    since (`packaged`) no self-check runs: the bound is taken, its range is checked (outside 0 to 1
    `validation_failed`) and it has no effect (fix round 2).

Warnings never refuse. The provenance and the output carry the same warnings, but (#463 RM-1)
`record_template_near_threshold` and (#463 SC-1 fix round 1) `record_select_page_passes_after_press`,
which only the output carries.

**Every failure, for `record ready`** (#463 S2-1c, 0.12.68). Each check above is one
implementation with two callers. `record stop` ends at the first failure of the first check that
meets one, which is its refusal, with the code above, as it always has; `record ready` ("What a
recording still lacks") runs the same code on the same package, notes each failure, goes on to the
next thing the check judges and lists them all, each with the step, the frames and the page,
target or ending it is about. Two kinds of failure end a check there too, and it says so
(`checks[].complete: false`): admission (item 2) and the final package (item 1, and items 2 and 3
again) judge the package as one, in stages each built on the one before, so their first refusal
leaves no stage after it to judge (`whole_package`); and any check stops at an error that is none
of its verdicts (`check_error`), since what it would judge after it would be judged on no basis
(fix round 1: in admission and the final package too, where rendering the package judges
nothing; the failure a check stopped at is its last item). A select's frame on which slots read no
known name is one failure per such slot (item 8). The first decision of a click that follows
nothing, of a select and of a package with an application step judges one frame, so it has one
failure at most. Once the cross-check failed, its arrival gates and entry overlay (items 4 and 5,
warnings only) are not evaluated. No check decides otherwise than before, and the package
generated is the same.

### Regression cases written with the package

#463 S2-10 (0.12.70; the coordinator's work order on board #463: the rules below are the
coordinator's). A package of a resource repository comes with regression cases
([resource-regression-case.md](resource-regression-case.md)): scenes on which its pages must be
recognised. The recording already knows them (which screen each step was on, the final screen, the
frame each ending was taken from), so `record stop` writes them with the package and runs each
before it writes it, by the one runner of the case contract: a case written is one that passed on
the package it came with.

- **What is written.** One case per effective step that has a press and a page, on the frame its
  press was sent on: the stored frame its click's or application operation's `before_frame` names
  while it is a live frame of the step, otherwise (a press declared offline, a step whose frame was
  replaced since) the step's primary frame. One for the final screen, the last step's primary
  frame. One per ending, on the frame it was taken from. A dropped or converted step is no
  effective step and has no case; the application entry step, which has no page and no frame, has
  none. A case expects its page (`expect.observe.page`, as the package's page detection names it,
  `<game>/<page>`; not when its page is ambiguous, below) and every recognition target that page
  requires to pass (`expect.recognize`, `{target, passed: true}`, the page's required marks by
  their targets, an anchor as `page/<page>`), and nothing else. Its `id` says where it comes from: `step_<nn>` (the step's
  number in the package, as its page), `final`, or `ending_<outcome_key>`. Its `source` names the
  recording's id and the step and nothing else: `{record_id, step}` (the step's serial number, as
  `record mark --step` takes it), `{record_id, final: true}` or `{record_id, ending}` (the ending's
  key). Fix round 3: a recording id the Lab made by default (`<unix_ms>-<pid>-<task_id>`, for a
  recording started without `--record-id`) holds the time the recording began and a process
  number; `source` never holds a path of the machine, an instance, an account or a device.
- **The scene** is a canvas of the recording's size filled black (`[0, 0, 0]`, as the
  repositories' cases are), on which are pasted, where they are in the frame, the regions the
  recognition targets of the case's own page read (#482 CROP, below), each as the admitted package
  declares it (read from the package's recognition targets, not from an evaluation):

  | target | the region pasted |
  |---|---|
  | template (a verify template, a page's anchor) | its `region`, the search area (`--template`'s search, else the mark's region), and its colour check's `region` when it declares one |
  | colour probe, colour digest, colour share | its `region` |
  | OCR target (an OCR mark, a located-text mark, a value test's side, a select slot's name) | its `region` |
  | NN target | its `region` |
  | check (`all_of`, `any_of`), value test, click-only target | none of its own: a check's members and a value test's sides are targets of the package themselves, and a click-only target reads nothing |

  #482 CROP (0.12.110; the coordinator's ruling: a scene that held the regions of every target of
  the whole package carried into one page's case what other pages read, an account's quantities
  and the cards of a team among them): the targets of the case's own page are every target its
  page requires, holds in an `any_of` group or forbids, as the package's page set declares the
  page, and every target the case expects (its page's required and forbidden marks), with a
  check's members and a value test's sides among them, transitively; no target of another page,
  and no target of a select's slots that the page does not require. A page told apart from the
  case's page only by a target outside those regions (a mark it forbids that the case's page does
  not read, for one) passes beside it on the scene: that is the ambiguity rule below
  (`record_case_page_ambiguous`), and no other word; and a page that the frame shows beside the
  case's page only where the case's page reads nothing does not pass on the scene, so a case proves
  its page on its scene, not that no other page holds on the whole frame. A case's scene is made of
  its frame and its own page's targets alone, so the same recording generated again gives the same
  cases, byte for byte. `scene_construction.rects` lists each pasted rectangle once, its `content`
  the targets of the case's page that read it; `scene_sha256` is the SHA-256 of the PNG's bytes.
  The scene holds exactly the regions its page's targets read and nothing outside them, so the
  runner's scene rule holds without its warning. Fix round 3: where a target of the case's page
  reads the whole frame (its region, or a template's search area, is the whole frame, which `record
  mark` accepts), that rectangle is the whole frame and so is that case's scene; the answer names
  each such case with the warning `record_case_whole_frame` (`{code, case, page, targets,
  message}`, `targets` the targets of its page that read the whole frame; exit 0), so that the
  agent who chose that region sees it. The tool proposes nothing and refuses nothing for it. A target whose region
  is no fixed rectangle inside the frame (relative to a template or between two, or the keyword `full_frame`; no
  recording generates one) cannot be pasted where it is read, and the check stops there with an
  error.
- **A public recording's scenes hold no pixel of a value reading** (#463 PRIV-3, 0.12.74; the
  owner's ruling of 11-18: quantities an account holds, shown on a screen, are private; a package
  may read them at run time, but their pixels are never stored in a repository; the rules below
  are the coordinator's). Of a recording whose destination is `public` ("A recording's
  destination"), the scene builder asks the one list of the package's read regions
  ([privacy-zones.md](privacy-zones.md), "The read regions of a package") with the reading
  declarations of the generated entry task, and each region the list marks a reading is withheld:
  not pasted, and after every other patch is pasted the withheld rectangle is filled with the
  canvas colour, so that no other target's patch that overlaps it leaves its pixels in the scene.
  - a reading whose area is a fixed rectangle, its target's own or a layout's read of it: its
    **reach**, the rectangle that holds it under every shift the package declares for it (what is
    read jitters, so the area alone can leave an edge);
  - a reading with no fixed rectangle that the list confines to a rectangle (a feature a
    `repeated_anchor` layout reads at an offset, confined to its readable band, or to its shared
    read's rectangle): the whole **bound** (a row cut by the band's edge shows its quantity too);
  - a layout's shared read that the list marks a reading: its rectangle **as a whole** (a target the
    shared read serves takes its text from blocks anywhere inside it);
  - a reading nothing confines (the keyword `full_frame`, a region placed relative to a template or between two, a
    `repeated_anchor` layout without a band), or whose bound is the whole coordinate space: no scene
    can be made without its pixels, so the recording cannot be public. The self-check `cases`
    refuses with `record_case_reading_unbounded` (3, `details{target}`), one for each such target,
    before any case is made; the author bounds the reading, or records with `--destination local`.

  `scene_construction` lists only what is pasted, as before, and gains no member: the case contract
  and its readers do not change. A case is made and run on the scene as it is stored.

  **A public recording may read a value in a page or as a guard** (amendment 1, the owner's ruling:
  a package may read a quantity at run time; what it may not do is keep its pixels in a
  repository). A target **needs a withheld reading by declaration** when it is one of the list's
  reading targets, a value test one of whose sides is one, or a check (`all_of`, `any_of`) one of
  whose members needs one, transitively. No scene can evaluate such a target, so a case leaves it
  out of `expect.recognize`, whether its page requires or forbids it, and proves the rest:
  - a page that requires such a target is not recognised on the stored scene without it, so its
    case is made without the page judgement, as for a page recognised beside another: every other
    target the page requires, `passed: true`, and every other target it forbids that a scene can
    evaluate, `passed: false`;
  - a page left with nothing to pin gives no case: the warning `record_case_reading_not_written`
    (`{code, case, page, targets, written: false, message}`, `targets` the targets left out; exit
    0) names it, in `lab.cases.warnings` and among `record ready`'s warnings; the package is
    generated and still reads the value at run time;
  - the answer names, for each written case that leaves a target out, `{case, page, targets,
    page_judged, forbidden_left_out?}` in `lab.readings_left_out` (`record ready`:
    `readings_left_out`): ids only, never a value; `forbidden_left_out` (fix round 1), of a case
    made without the page judgement for it, the targets its page forbids that a scene cannot
    evaluate (a click-only target), as `record_case_page_ambiguous` names them.

  **A target that is no reading reads, or keeps, no pixel inside a withheld rectangle**:
  `record_case_reading_withheld` (3), one cause, a recognition box drawn over a value reading; the
  author separates the boxes (narrows that target's region off the reading, draws the template
  elsewhere, or anchors the page on another part of its screen) or records with `--destination
  local`. Each entry of its `details.withheld` is `{target, withheld: [{x, y, width, height}],
  readings}`, `readings` (fix round 1) the reading targets those rectangles hold (a shared read by
  its layout's id). It is met three ways:
  - a case fails where the target of a failed check needs **no** reading by declaration and its
    own region (or a member's) reads inside a withheld rectangle (`details` as
    `record_case_failed`'s, and `withheld`);
  - (fix round 1) a case whose page is judged fails its page judgement with no such check to
    blame, because a target the page forbids, which needs no reading and reads inside a withheld
    rectangle, passes on the canvas colour there (a colour probe that expects black, for one): each
    such target is run alone on the stored scene, and one that passes is named the same way;
  - (fix round 1, the coordinator's ruling: a template's stored picture holds no pixel of a
    reading) before any case is made, whether or not one would pass, a picture the package keeps
    itself meets a withheld rectangle: a template's crop, the rectangle whose pixels its asset
    holds (a template mark's region, the frame `record mark` cut it from; a scrolling select's
    anchor, start and end marks, cut by `record stop`), or a colour digest's region, whose `cells`
    keep its colours cell by cell (up to 32 by 32 cells at five bits a channel, a picture of the
    region at that grid). The picture goes into the package, and the package into a repository.
    `details{target, withheld}`, the one entry also naming the picture's rectangle (`kept: {x, y,
    width, height}`); no `case`. No other kind of target keeps a pixel of a frame: a colour probe
    and a template's colour check keep one mean colour of their region, an OCR target the texts
    it expects (an OCR mark's `expected`, a select's aliases), an NN target its labels, and a
    check, a value test and a click-only target nothing of a frame.

  Every other failure is `record_case_failed`. A target a page forbids that needs no reading and
  reads inside a withheld rectangle reads the canvas there, so a case that expects it not to pass
  proves only that it does not pass on the scene as stored; the answer names it (`forbidden`,
  below). `record stop` and `record ready`
  answer, of a public recording that withholds a rectangle, `lab.withheld` (`record ready`:
  `withheld`), each `{x, y, width, height, targets, forbidden?}`, `targets` the reading targets it
  holds (a shared read by its layout's id), `forbidden` the targets a page forbids that need no
  reading and read inside it: facts beside the cases, never a value and never a pixel, and no
  warning, since withholding is what a public recording does. `withheld` and `readings_left_out`
  are present only when they hold something: a public recording that reads no value answers as
  before but for `destination`, and its scenes are byte for byte a local recording's; a local
  recording's scenes withhold nothing (each still holds only its own page's regions, #482 CROP),
  and its answer has neither.
- **The run before the write.** Each case is run by `run_regression_case_on_bundle` on the final
  package, admitted in memory from the very files `record stop` writes: no file is read for it and
  nothing is evaluated a second way. Its verdict decides: `failed`, the case is not written and is
  a failure of the self-check `cases`; `passed`, written; `partial` or `not_run`, written and named
  in `not_proven` with the runner's own reasons (`ocr_unavailable`: the Lab has no text-recognition
  model for a page or a target that needs one; `frames_required`: a target that reads several
  frames), so that the case is honest about what it proves when it is run where the model is. The
  bare canvas, the canvas with no patch at all, is run once per package as a case that expects no
  page; a case whose page is also a page the bare canvas answers (its marks pass where nothing was
  pasted, a dark colour for one) proves nothing of its page: it is written and named with the
  warning `record_case_bare_canvas`. Fix round 3: when the Lab has no text-recognition model and
  the package's page detection reads a text target (the runner's own check, `LabOcr::require_pages`,
  refuses), the runner judges no case's page: every case's page check is `not_run` with
  `ocr_unavailable`, so the bare canvas and the ambiguity rule below judge nothing either. The
  answer says so once, first among `lab.cases.warnings`, with the warning
  `record_cases_ocr_unavailable` (`{code, message}`; exit 0): the cases were written without any
  page judgement, because the Lab has no text-recognition model, and are judged where one is.
- **A page recognised beside another page is no miss** (the coordinator's ruling after the slice's
  first round; R2's ruling 4 is its precedent: the usual ending's page passing on an ending's frames
  is no refusal, "Endings"). #463 SC-1, what is so: a press step of a linear run waits for its own
  page and does not ask which page of the whole package a screen is; a select step's confirmation
  does ask, before its press, and refuses a screen on which two pages pass
  (`contained_task_recognition_conflict`), which is why self-check item 8, before this check runs,
  refuses a select step's page that passes beside another page on a recorded frame that
  confirmation can meet (its own, and those of the step before it: `self_test_error`,
  `select_page_passes_on_other_frame`) and (fix round 1) warns of one on a frame after its press
  (`record_select_page_passes_after_press`). That another page of the package also matches a
  recorded screen, where neither is a select step's page, is what the cross-check already calls a
  warning (`arrival_unconfirmed`, `ending_usual_insensitive`); the case's `expect.observe.page`
  asks the stricter question. So:
  1. **A real miss refuses**: the runner does not recognise the case's page on its scene
     (`page_mismatch`, or a `page_conflict` among which its page is not), a target the case expects
     fails (`target_mismatch`), or another check fails: `record_case_failed`, below.
  2. **Ambiguity does not refuse**: when the runner answers `page_conflict` and the case's page is
     among `matched_pages`, the case is made again without `expect.observe`: its `expect.recognize`
     holds every target its page requires, `passed: true`, and (fix round 3, the coordinator's
     ruling) every target its page forbids, `passed: false`; a forbidden target a scene cannot
     evaluate (a click-only target, which no page set admits in `forbidden` today) is left out and
     named in the warning's `forbidden_left_out`. It is run again in that form before it is written
     (it must pass; failing then is a real miss, `record_case_failed`) and written; `record stop`
     and `record ready` name it with the warning `record_case_page_ambiguous` (`{code, case, page,
     other_pages, written: true, forbidden_left_out?, message}`, `other_pages` the other pages
     matched; exit 0). Such a case states exactly that this page holds on this scene.
  3. A case whose page is ambiguous and has no recognition target to pin (none it requires, none
     it forbids that a scene can evaluate) would declare nothing: it is not written. Fix round 3,
     one consequence per word: the warning `record_case_ambiguous_not_written` says so (`{code,
     case, page, other_pages, written: false, message}`; exit 0), in `record stop`'s answer and in
     `record ready`'s; a target marked on that page's screen has the case written. A page set
     refuses a page that requires no target, so no recording made today reaches it.
- **The self-check `cases`** is the last self-check ("Self-checks", item 10): it reads the final
  package, so it runs only when every check before it passed. Under `record stop` its first
  failing case (a real miss) is the refusal `record_case_failed` (3, `details{case, page, frame_id,
  step, artifact_step | outcome_key, verdict, checks}`, `checks` the runner's failed checks; the
  outcome's `regression_problem` the word of the first), and nothing is written, as at any
  self-check's failure. `record ready` lists every failing case, one item each ("What a recording
  still lacks"): `what` `cases`, `code` `record_case_failed`, the step (or none, for an ending) and
  its press frame, and in `details` `case` (the case's id), `page`, `frames` (the case's frame),
  `outcome_key` (an ending's) and `checks`; and among its `warnings` each
  `record_case_page_ambiguous` and `record_case_ambiguous_not_written`, as `record stop` answers
  them. Fix round 3: the failure's `page`, in the refusal and in the item, is the page as the page
  detection names it, `<game>/<page>`, as the case and its warnings name it. A real miss means a target's verdict
  depends on more of the screen than the region the package declares for it (a text-recognition
  model that reads the whole frame, for one): give the page a mark that holds within its own
  region.
- **Where they are written.** At `record stop` and at its regeneration ("Marking after stop"),
  beside the package: `lab/out/<package_id>.cases/<case id>/`, holding `case.json` and
  `scene.png`. The set is written whole: into a new directory beside it,
  `<package_id>.cases.part-<unix_ms>` (a name no entry holds), then an existing directory is set
  aside as `<package_id>.cases.old-<unix_ms>` and kept, never deleted, as "Writing" keeps a replaced
  package, and the new one is renamed into place; a reader finds the old set, the new one or none,
  never part of one. One stop reads the clock once and hands that millisecond to every replacement
  it makes (fix round 2): the package it sets aside, `<package_id>.<ext>.old-<unix_ms>`, and the
  cases it sets aside, `<package_id>.cases.old-<unix_ms>`, carry the same `<unix_ms>`, so that the
  two are recognised as a pair (each name is the first millisecond from that one that no entry
  holds, so a kept entry is never overwritten). A failure is `record_state_io_failed` (5) with
  `details.written_files` (the part directory among them) and `stage`; when the new set cannot be
  renamed into place the old one is renamed back (`restored`). Fix round 3: the set-aside, rename
  and roll-back of a file and of the cases' directory are one implementation (`swap_into_place`).
  Under `--dry-run` nothing is written and the answer lists what would be: `lab.would_write`, after
  the package's files, the cases' directory and each case's directory in it, in the order of
  `lab.cases.ids` (fix round 3), and `lab.cases` with `status` `to_write` or `to_replace`. The
  cases are written beside the package, in the recording's own directory, and nowhere else: taking
  them into a resource repository is another slice's (#463 AC-1), not built by this one; adoption
  does not write them today. #463 AC-1 (0.12.71): `standard-pack adopt --record-id` takes them, each
  run first on the package as it adopts it ([standard-pack-authoring.md](standard-pack-authoring.md),
  "The cases"); it reads them and never writes the recording's files.
- **The answer**: `lab.cases{directory, status, kept?, counts{steps, final, endings}, ids,
  not_proven[{case, verdict, reasons}], warnings, limits, limit_texts}`: `warnings` (fix round 3)
  first, once, `record_cases_ocr_unavailable` (`{code, message}`) when no page was judged, then
  each case's in the order of the cases, `record_case_page_ambiguous` (`{code, case, page,
  other_pages, written, forbidden_left_out?, message}`) or `record_case_ambiguous_not_written`
  (`{code, case, page, other_pages, written, message}`), or (#463 PRIV-3 amendment 1)
  `record_case_reading_not_written` (`{code, case, page, targets, written, message}`), then
  `record_case_bare_canvas` (`{code,
  case, page, message}`), then `record_case_whole_frame` (`{code, case, page, targets, message}`);
  every one warns and refuses nothing (exit 0); `status` is `written` or `replaced` (`to_write` or `to_replace` under `--dry-run`);
  `kept` the directory an earlier set was set aside as; `ids` the cases in the order the recording
  gives them (the steps in path order, the final screen, the endings in the order taken);
  `limits` is `["self_agreement"]` (the closed vocabulary `case_limit`) and
  `limit_texts.self_agreement` its text: these cases were made from the frames the package was
  built from; that they pass shows the package recognises the screens it was recorded on and says
  nothing about screens it did not meet.
- **What does not change.** The package `record stop` writes is byte for byte what it was; the
  other self-checks judge as before, in their order, with their codes; no stored frame changes. No
  region, choice or value is proposed, and no image is reviewed or refused for its content.

### Writing

Everything above is computed in memory first. Then (Workflow #336 PKG-S5, M-PKG v1.1 §3.5 and
D9: an output of the same name is replaced in place, never refused):

1. **`--lab-dir`** (never guessed) is checked before anything is written: a missing directory
   needs an existing parent and only it is created (`lab_dir_created: true`), otherwise
   `record_lab_dir_invalid` (2); an existing `<lab-dir>/<package_id>.<ext>` must be a file (a
   directory or a link there is `record_lab_dir_invalid`, reason `target_not_a_file`), and is
   replaced. #464 P4 (since 0.12.63; the coordinator's ruling 5 on board #464): a directory that is,
   or lies inside, an installed root (a directory holding the file `install\state.json`, the
   installer's state, [install-cli.md](install-cli.md), "Layout"; a folder named `install` alone,
   such as a folder of installers, is none; looked for on the directory made absolute and on its
   nearest existing part with its links resolved) is refused
   `record_lab_dir_invalid` with the reason `inside_installed_root` and `details.installed_root`,
   also under `--dry-run` and when an `already_generated` package is copied again: a recording's
   output never lands where an installation reads its packages, and a file there is no member of a
   standard pack anyway. A package reaches the schedule through `standard-pack adopt`
   (`adoption_example`, "Output").
2. The copy inside the recording, `lab/out/<package_id>.<ext>`, is written, replacing a file of
   that name.
3. `<lab-dir>/<package_id>.<ext>` is written the same way (`lab_dir_status: "written"`, or
   `"replaced"` when a file of that name was there).
4. `recording.json` becomes `stopped` with its `artifact` (`container`, `path`,
   `lab_dir_path`, `byte_count`, `package_id`, `requires`,
   `game`, `server`, `locale`, `timeout_ms`, `arrival_timeout_ms`,
   `application_arrival_timeout_ms` (defaults applied), `generated_at_unix_ms`); then the
   session file is stopped.

#463 S2-10: after step 3 the package's regression cases are written whole beside it,
`lab/out/<package_id>.cases/` ("Regression cases written with the package"); `lab.written_files`
and `lab.kept` name the package's files only, `lab.cases` its cases' directory.

Every replacement (steps 2 and 3) writes `<name>.part` beside the target, sets an existing
target aside as `<name>.old-<unix_ms>` and renames the `.part` file to the target. #464 P4 (since
0.12.63): the set-aside file is kept, the output an earlier stop wrote: it is never deleted, and
never overwritten (a name a file already holds is passed over for the next millisecond); the answer
names it in `lab.kept`. The target's name only ever changes by rename, so a reader opens the old
file, the new one or none (between the two renames), never part of one. A failed step is
`record_state_io_failed` (5) and nothing is skipped: the `.part` file stays and is named; when
the new file cannot be renamed into place the old one is renamed back (`details.restored`).

A failure in steps 2–4 leaves both states active and names the files already written
(`details.written_files`, `.part` files included); nothing else is deleted. A stopped recording
given `--lab-dir` again reads its copy and repeats steps 1 and 3. It is not generated
again, so a generation option that differs from what its package was generated with is refused
before anything is written: a different `--requires` is `record_requires_conflict` (3); a
different `--package-id`, `--game`, `--server`, `--locale`, `--timeout-ms`,
`--arrival-timeout-ms` or `--application-arrival-timeout-ms` is `record_stop_option_conflict`
(3, `details{field, recorded, given}`; a value the artifact did not record conflicts too). An
equal value is accepted.

### Output

`{status: "stopped" | "validated", dry_run, record, path, lab}` where `lab` is `null` or:

```
{status, dry_run, session_already_stopped?, container, package_id, task_id,
 path, lab_dir_path, lab_dir_status, lab_dir_created, written_files | would_write, kept?,
 byte_count, entries, steps, click_steps, application_steps[{step, op, action, source}],
 pages, transitions, optional_steps[{step, op, settle_ms, skip_to, same_as}], selects?, endings?,
 timeouts{timeout_ms, step_timeout_ms, arrival_timeout_ms,
 application_arrival_timeout_ms}, warnings, arrival_by_time_window, marks_not_evaluated,
 steps_needing_review, cross_check, first_decision, entry_overlay, cases,
 requires, prerequisite_entry_example, binding_example, adoption_example, task_run_example,
 catalog_on_failure_example, binding_requires}
```

- #463 S2-10 (0.12.70): `cases` is the package's regression cases, written beside it or (under
  `--dry-run`) to be written: `{directory, status, kept?, counts, ids, not_proven, warnings,
  limits, limit_texts}`, its `warnings` `record_cases_ocr_unavailable`,
  `record_case_page_ambiguous`, `record_case_ambiguous_not_written`, `record_case_bare_canvas` and
  `record_case_whole_frame`; fix round 3: under `--dry-run` `would_write` names the cases'
  directory and each case after the package's files ("Regression cases written with the
  package").

- #464 P4 (since 0.12.63): `kept` lists the files a replacement set aside and kept ("Writing"),
  present only when one was. `adoption_example` is how the package becomes a member of its game's
  standard pack ([standard-pack-authoring.md](standard-pack-authoring.md)): `{command, decision}`,
  `command` the line `actinglab standard-pack adopt --repo <checkout> --record-id <record_id>
  --state-dir "<state>" --decide <decision.json>` with the recording's own id and state directory
  (the checkout and the decision file are placeholders), `decision` the skeleton of the decision it
  takes. Fix round 2 (the owner's rule: a package that has not run through on a real device is
  registered and stays held): `{"schema_version": "actingcommand.pack-decision.v1", "class":
  "held", "held": {"reason": ""}}`, a decision of the class `held` with its reason left blank and
  nothing else (no trigger, no value). Fill in the reason, why the package is held (for example
  that it has not run on a real device yet); adopt refuses a blank reason (`/held/reason`), and
  accepts the decision once it is filled. `already_generated` answers it too. `binding_example`
  stays for `record draft`, which reads the package path from it.

- `status` is `generated`, `validated` (`--dry-run`), `already_generated` or (Workflow #390
  LAB-2) `regenerated`, the package of a stopped recording marked again.
- The package is an ordinary content-directory package and loads as
  `--package <package_id>.<ext>` (`task_run_example`); no answer member names a digest or a
  package reference (Workflow #336 PKG-S5).
- `binding_example` is a complete `policy.procedure_manifest[]` entry: `procedure_ref` (the
  package id), `operation_id: "operation.contained_task"`, `yield_points: []` and
  `scheduled_execution{mode: "device_registry", package_path}` with the absolute path of the
  package `record stop` wrote. It stays for `record draft`, the reader that takes the package path
  from it. #464 P4, fix round 2: the package is not placed under an installed root's packages (a
  `--lab-dir` there is refused, "Writing"); it goes into its game's resource repository through
  adoption (`adoption_example`). Whether it is scheduled still depends on the catalog task and its
  approval.
- `prerequisite_entry_example` says where the package goes so that another package can name
  it with `--requires`: the standard-pack registry of its game (Workflow #373 NAV-3a,
  `package-reference.md`, "Standard package root"), the one place a prerequisite package is
  found. It is `{bundle, pack, directory}`: `bundle` is
  `<standard_packs.root>/<game>/bundle.json`, the file that must list it; `pack` is its
  `packs[]` entry `{package_id, server, entry_task_id, path: "packs/<package_id>"}`, which
  `package bundle` writes with `file_count` and `byte_count` added; `directory` is
  `<standard_packs.root>/<game>/<package_id>`, where the package sits as a content directory.
  `<game>`, the server and the entry task are the package's own; `<standard_packs.root>` is a
  placeholder for the actingd setting (`actingd-check-config.md`, "Standard packs"). The
  retired actingd key `prerequisite_packages` is no such place: a configuration that carries it
  is `config_decode_failed`.
- `catalog_on_failure_example` is `{"action":"pause","retry_limit":1,
  "retry_backoff_ms":0,"escalation_threshold":2}`, the `on_failure` that
  `policy-suspension.md` ("Catalog") recommends; the `binding_requires` item about it says that
  the rerun happens immediately (R22). How failures are rerun, pause the task and are lifted is
  described there.
- `optional_steps` lists every optional step: its package step number, operation id,
  `settle_ms`, `skip_to` (the page of N) and `same_as` (the earlier step recorded for the same
  pop-up, or `null`); `[]` without optional steps.
- #463 R1: `selects` lists every select step with its decisions on every live frame (self-check
  item 8), present only when the package has one; `click_steps` counts a select step, whose effect
  is its tap; `marks_not_evaluated` lists a select whose mark-time self-test was not evaluated as
  `select/<page>`.
- #463 R2: `endings` lists every ending with item 9's result, present only when the recording has
  one; `pages` lists the endings' pages after the steps' and the transitions'; `binding_requires`
  then adds that a run ending on one is a success with its key, its message left on the screen, and
  that such a package is no prerequisite or return-home package and needs a Runtime that admits
  ending pages.
- `binding_requires` lists what a binding also needs: the catalog task and its approval; the
  prerequisite package with `--requires` (listed by its game's installed standard pack,
  Workflow #373 NAV-3a); without it, the return-home fallback (step
  1 should be the return-home package's final screen); the recommended `on_failure`; with
  application steps, that only an instance with an assigned application runs them and that an
  application entry package has no entry recognition (best configured as the instance's
  `startup_package`, unpacked as a directory); and, with optional steps, that they cover only
  screens appearing after the click of the step before them (a pop-up later than its
  `settle_ms`, shown more often than the copies recorded, or never recorded makes the package
  fail loudly). Workflow #463 U1 (since 0.12.60): a screen the recording never met after a
  step's click, which stays still and shows no page of the package, no loading frame and no
  shared interrupt page for the whole closing decision that follows the failed wait (with or
  without `--click-retry`; it never clicks; [linear-steps.md](linear-steps.md), "Retries"), ends
  a run of the package (its own run, outside a restart segment; never a startup package's or a
  ladder rung's) with `contained_task_linear_unrecorded_screen`, whose `artifact_id` is the frame
  of that screen; a slow screen nobody recorded that lasts that long is taken for one too, and is
  declared in the package (a page or a loading page) to tell it apart; a
  scheduled run then pauses its task at once, until the package changes
  ([linear-steps.md](linear-steps.md), "Failure codes";
  [policy-suspension.md](policy-suspension.md), "A failure that pauses at its first occurrence").
  Record the missing ending from that frame: an optional step, or a step and a page; #463 R2: a
  screen that ends the business after the last press is taken as an ending ("Endings"); #463 R4: a
  pop-up after which the path goes on is inserted after the stop as an optional step, from that
  frame ("Inserting an optional step after stop").

## Error codes

| exit | codes |
|---|---|
| 2 | `validation_failed` (Workflow #449 REC-ARCH fix 1: also `record archive --copy-to` empty, blank or relative), `record_flag_unsupported`, `record_flag_takes_no_value`, `record_state_dir_unsupported`, `record_frame_unreadable`, `record_transition_window_invalid`, `record_transition_has_click`, `record_application_action_invalid`, `record_application_with_click`, `record_optional_settle_invalid`, `record_locale_missing`, `record_lab_dir_invalid`, `record_requires_invalid`, `record_game_missing` (0.12.183, "A recording's size"; 2 with `--via`, 1 on actinglab's own line) |
| 3 | `record_session_not_active` (Workflow #390 LAB-2: also, with `details.reason: "recording_stopped"`, a change a stopped recording does not take), `record_lab_unavailable`, `record_instance_mismatch`, `record_step_not_found`, `record_step_not_last`, `record_step_frame_missing`, `record_step_frame_conflict`, `record_frame_size_mismatch`, `record_frame_hash_mismatch`, `record_mark_rejected`, `record_mark_id_conflict`, `record_mark_id_reserved`, `record_mark_in_use`, `record_asset_name_conflict`, `record_click_exists`, `record_click_executed`, `record_click_source_invalid`, `record_click_follow_invalid`, `record_click_rect_conflict`, `record_click_outside_step_rect` (#463 S2-5: also, with `details.reason: "recorded_point_outside_box"`, a press box that does not hold the point a press recorded by its point pressed), `record_step_click_missing`, `record_step_click_not_executed`, `record_gesture_execution_unsupported` (#411 Lab BD), `record_guard_family_invalid`, `record_append_failed_after_input`, `record_transition_without_click`, `record_transition_exists`, `record_to_transition_invalid`, `record_busy`, `record_application_entry_invalid`, `record_step_effect_exists`, `record_optional_first_step`, `record_optional_application`, `record_select_invalid` (#463 R1), `record_ending_invalid` (#463 R2), `record_optional_after_invalid` (#463 R4), `record_insert_before_invalid` (#506 T2), `record_loop_invalid` (#506 T3), `record_frame_unknown`, `record_drop_unproven` (#463 S2-7; the stage-two train named them here), `record_scan_invalid` (#463 S2-8'), `record_key_invalid` (#463 KR-1, "Key steps"); stop: `record_no_steps`, `record_application_entry_not_first`, `record_step_without_recognition`, `record_final_step_has_click`, `record_too_many_steps`, `record_step_after_stop_invalid`, `record_application_without_home`, `record_click_follow_invalid`, `record_optional_first_step`, `record_optional_final_step`, `record_optional_application`, `record_optional_restart_segment_end`, `record_step_self_mismatch`, `record_optional_step_ambiguous`, `record_optional_skip_target_insensitive`, `record_select_invalid` (#463 R1), `record_ending_invalid`, `record_ending_ambiguous` (#463 R2), `record_insert_before_invalid` (#506 T2, `step_unknown`), `record_loop_invalid` (#506 T3), `record_artifact_admission_failed`, `record_case_failed` (#463 S2-10), `record_scan_invalid` (#463 S2-8', `scan_not_selected`), `record_key_invalid` (#463 KR-1, `guard_missing`), `record_requires_conflict`, `record_stop_option_conflict`, and (Workflow #449 REC-ARCH) `record_session_not_active` with `details.reason: "recording_archived"`, and (Workflow #392 DA-5cd fix round 1) `record_size_not_base`; start (Workflow #392 DA-5cd): `record_display_not_base`; every recording path before it sends anything (the train of DA-5): `record_display_not_base`, `record_size_not_base`, `record_frame_size_mismatch`; archive and reopen (Workflow #449 REC-ARCH): `record_session_not_active`, `record_session_active` (reopen), `record_not_archived`, `record_archive_target_not_empty`, `record_instance_mismatch`, `record_lab_unavailable` |
| 4 | `record_click_indeterminate`, `record_click_performed_with_failure`, `record_application_indeterminate` |
| 5 | `record_lock_failed`, `record_state_io_failed` (Lab state files cannot be read or written; Workflow #449 REC-ARCH: also a copy file that cannot be written), the state directory cannot be created, `record_archive_verify_failed` (Workflow #449 REC-ARCH) |
| 6 | `record_stop_generation_not_implemented` (a build without the package generator; the #336 L4 build also for a recording with optional steps, `details.reason: "optional_steps"`) |

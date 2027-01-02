# Contained page observation

`RuntimeDebugSession::observe_contained_page` submits `ObserveContainedPage` with an
instance alias, an absolute package path, an external SHA-256 and up to 64 explicit
target identities. Runtime verifies the external hash before Containment opens the
Lab package. The package supplies `control.json`, `resources/manifest.json`, the
recognition pack, pages, navigation and optional projection metadata. Observation
does not require a task program. Module packages do not supply this observation
pipeline.

Runtime admits a read-only capture capability for each frame, captures one
observation transaction and evaluates the existing page detector over it. Without
target consensus the transaction is one frame. When the pack's target consensus
needs F frames (2–5), Runtime captures F − 1 sample frames and then the current
frame, the declared interval apart, and hands the set to the recognition pack's
aggregation owner as a task's observation does ([linear-steps.md](linear-steps.md),
"Target consensus"). It holds no lock while waiting; an input on the instance
between the first and the last capture fails the observation with
`observation_samples_interrupted`. The last frame is the observation's frame;
every frame is persisted by the capture owner under its own frame ID (#411 Lab L5).
When `observe` recognises one page completely, each candidate layout of that page
that needs more frames, in catalog order, gets its further page observations (each
a transaction as above) the layout's interval apart after the current frame, each
on the same page and frame size (else `candidate_sample_page_or_geometry_changed`,
a partial observation), and is projected over the current frame and each further
observation's current frame as a select step projects it, its row's coverage
`{provided_frames: F_l, required_frames: F_l, aggregation: production_owner}`; at
most 25 frames per observation, each admitted series counted whole (a layout beyond
that is projected over the current frame alone and refused with
`candidate_samples_unavailable`); only `observe` projects them. The input check then
runs from the first capture to the last, and the observation's frame, projection
and every other row stay those of its own transaction (#411 Lab L5b).
Every actual target result retains its page, role, group and target position.
Explicit targets reuse all corresponding results from this observation; an
explicitly requested target with no previous result or failure is evaluated once. An ambiguous set of actual results remains ambiguous.
Navigation geometry is descriptive and does not grant input authority. This
operation acquires no input lease and performs no input.

The receipt state is `observed`, with a `ContainedPageObserved` result whose status
is `recognized`, `no_match`, `conflict` or `partial`. The last two use a native
recognition failure terminal. No match uses `PageUnmatched`. The frame's own
recognition fact remains `FrameDecoded`.

One `DiagnosticJson` artifact binds the request, correlation, instance, expected
and actual package hashes, the current frame's reference (sample frames appear
only as the RGB8 hashes of the sample rows), RGB8 hash, shared
`PageProjection` and actual evaluation facts. Page summary rows and target rows
retain the original evaluation relationships, including results completed before a
failure. Remaining targets after a page failure carry explicit `not_evaluated` rows
with their original role, group and target position; these rows do not count as
actual evaluations. The projection's artifact-kind frame identity uses the PNG
artifact hash; the separately named RGB8 hash covers decoded RGB8 pixels.

The diagnostic artifact is created and verified before the final receipt.
`projection_sequence` and `projection_event_id` identify that artifact's actual
`ArtifactVerified` event. The receipt terminal identifies the later final event.
The projection's `content_sha256` excludes itself and remains separate from the
outer artifact hash and lifecycle sequence.

RuntimeClient checks the requested instance against Runtime's registry, validates
the receipt and package identity, and verifies both artifact hashes against their
native created/verified lifecycle. It checks the exact projection sequence and
terminal, and rejects input authority in the observation request's events. Only
this verified result supplies online Lab page semantics and optional frame bytes.

Each public or controlled raw fact collection has a limit of 256 rows and 64 KiB;
the enclosing diagnostic artifact is at most 256 KiB; an observation stores at
most five frames for its own transaction (#411 Lab L5) and 25 with its candidate
layouts' series (#411 Lab L5b). Counts include omitted rows
and omitted actual target evaluations. The public shared projection retains its
64-item, 32-KiB limits. Min output can omit auxiliary rows and reduce shared
projection entries, with explicit counts and the persisted source reference.

#411 A21: when rows do not all fit a collection, the Runtime keeps first the
evidence a recognition requires (the matched page's candidate samples and
projection, and target-consensus samples), then the rows of explicitly requested
targets (with the page target evaluations they reuse), then the others in their
order; the rest is counted as omitted. Kept rows stay in their order, and both
collections follow this rule, each with its own row sizes. A candidate sample is
kept only while its projection's failure row still fits after it, so candidate
samples that do not fit end that projection as `candidate_sample_record_failed`
(a partial observation). Explicit targets never change the observation's status
or projection. The observation fails only when the required evidence alone
exceeds the budget.

The verified catalog includes operation field declarations with or without a
projection companion. Any personal classification for a target from an operation,
companion or result restricts its raw observation, including `field=None`. Bound
field entries carry their complete `FieldKey`; they describe recognition values
with `parsed=false`, without executing an operation's field parser. Public output
redacts personal raw text, values and details. Original bounded facts remain only
in the controlled `DebugFull`, redaction-pending artifact.

`actinglab observe --capture` keeps the published generation reader alive through
the RPC and output processing, and reports reader-close failures. An artifact or
ledger fatal does not trigger another Lab diagnostic append. Ordinary package,
recognition and capture failures remain visible. Raw `ObserveReadonly` consumers
and offline observation retain their existing entry points.

#411 A21: a failed `observe --capture` answers `device_error` (exit 4) with
`details {error, state, req_id, receipt_state, runtime_outcome, correlation_id,
hint}`: `error` is the Runtime outcome's code, `state` is `failed`, `req_id` and
`receipt_state` are the failed receipt's when one was received (absent
otherwise), `runtime_outcome` is that outcome, `correlation_id` the debug
session's and `hint` `inspect-runtime-ledger`. A failed terminal ledger append
keeps its message and carries the same details.

LAB-OBS-1 (register §1.228, since 0.12.33): an `observe --capture` whose
observation stands closes its debug session's `runtime.debug_observe` with
`completed` (recorded `command.validated`) whatever its status: `no_match`,
`conflict` and `partial` are the answer's `state` and the observation's own
terminal above, never a failed command, as `do`, `ensure` and `wait` close an
answer that stands. Before, every status but `recognized` closed it `failed`,
which the Runtime recorded as `command.rejected` with no reason. A failed
`observe`, `do`, `ensure` or `wait` closes it `failed` and names the code it
failed with (`RuntimeDebugEvent.failure_code`: the Runtime outcome's code, or the
Lab answer's); the Runtime records `command.rejected` whose outcome is
`command_rejected` with that code as `failure_code`. A failed command event that
names no registered code, and any other event that names one, is refused
(`invalid_runtime_debug_event`) and records nothing.

Workflow #410 item 1: every `observe` answer, offline and with `--capture`,
states the frame's coordinate system as `frame_coordinates {device_pixels:
[width, height], orientation, applies_to: ["tap", "tap_rect", "swipe"]}`
(`do`'s coordinates are these frame pixels, from the top-left pixel;
[contained-lab-operation.md](contained-lab-operation.md)). With `--preview` it
also writes a JPEG preview of the frame, long edge at most 1024 pixels, into the
Lab frame directory and answers `preview {path, width, height, scale}`, or
`{failure}` (`lab_frame_export_failed`) when it could not be written; the image
itself is never in the answer. Both members are kept by Min and count toward its
budget. `--preview` under the global `--dry-run` is refused like `--with-frame`
(`dry_run_unsupported`).

Workflow #392 DA-5ab (0.12.67; [display-adapter.md](display-adapter.md) section 11): the Runtime
brings every frame of an online observation (its transaction's frames, and each further
transaction of a candidate layout's series) to the package's base, the coordinate space of its
projection, by the frame gate's own map and resample, and evaluates and projects there; a frame
of the base's size is used as it is, byte for byte. Each frame of a transaction must still have
the device size of its current frame (`recognition_sample_geometry_changed`; for a further
transaction, `candidate_sample_page_or_geometry_changed`). The projection's frame identity is the
device frame's artifact hash at the base's size: a verifier reads the device frame by that hash
from the capture's artifact (the observation's `frame`, whose width and height are the device's),
builds the map from the device size and the base, the projection's width and height (the identity
or a pure scale, no declaration, no producer geometry), and finds that its scale frame is the
projection's size; the RGB8 hash is that of the scale frame (the device frame resampled once under
that map, area average). A frame the map cannot take (another ratio `layout_undeclared`, a frame
smaller than the base `scale_below_base`, the other orientation `orientation_mismatch`) fails the
observation with `display_map_unresolved` at `display_map_build` and the frame's and the base's
sizes, the code a run gives the same frame, never `observation_projection_failed`. With
`--capture`, `frame_coordinates` on such a display is `{space: "base", base_pixels: [width,
height], reduced_from: [device width, device height], orientation, applies_to}`, and the
`--with-frame` file and `--preview` are of the frame brought to the base.

DA-5ab fix round 1. *The client's check.* `ContainedPageObservation::validate` (the receipt's,
and a Lab operation record's for each of its projections) takes a projection frame that is the
observation's frame itself, or of that frame's ratio, no larger and with no side of zero: what a
pure scale of the display adapter brings that frame to. It knows the two sizes and not the
package, so it cannot know the package's base: any base of the frame's ratio no larger than the
frame passes (640×360 on a 1280×720 frame, as a package of that base would project it), and so
does a scale whose double is not whole (5/4: the observation stands; a press, refused at its input
until Workflow #392 DA-NEAREST, is sent from 0.12.111). That the projection is the package's base, and its RGB8 hash, a verifier
establishes from the device frame and the package as above. *A recording.* `observe --capture
--record` is refused on such a display. The train of DA-5ab and DA-5cd (its rule R4;
[lab-recording.md](lab-recording.md), "A recording's size"): before anything is captured, the
recording is judged as `record stop` judges it (`record_size_not_base`), and, after the Runtime
observed, its device frame is judged as a frame that enters the recording, before the frame file
or the recording is written (`record_display_not_base` when the recording has no frame yet,
`record_frame_size_mismatch` with details `{frame, expected: the recording's size, actual: the
device frame}` when the display changed during the recording); the observation's debug terminal
is then `rejected`. (DA-5ab's fix round 1 judged both against the package's base,
`record_frame_size_mismatch`.)

0.12.28 LAB-SMALL (offline `observe`; `observe --capture` where named):
- #411 B47: a candidate layout of the recognised page whose feature needs an OCR
  or NN provider the Tools do not hold (`candidate_feature_provider_missing`)
  is not projected; the page is still answered, as an action's OCR target is
  not evaluated without failing (Workflow #396 LAB-3).
  `candidate_not_projected` lists each such layout in declaration order,
  `{layout_id, item, code, detail}`, and `ocr` gives the OCR state. Min keeps
  it. Any other projection failure still refuses the frame (`package_invalid`).
- #411 A62: each entry of `targets` (`--targets`) carries `target_center
  {x, y}`, the centre of the matched template box on the current frame
  (`x + width / 2`, `y + height / 2`, integer division): where the kernel
  presses a `target_center` click without `offset`. It is not the tap point
  after a tap `offset`: a `target_center` click with `offset` presses the
  centre of its offset box, which this member does not give. `null`
  when the target did not pass or matched no template box. A Min answer over
  its soft limit summarises `targets` as before (`id`, `passed`, `score`), so
  the member is read with `--verbose`.
- #411 A69: the `--with-frame` file (offline and with `--capture`) is written
  only after the answer stands; an answer refused as
  `observe_identity_limit_exceeded` writes no `--with-frame` file and creates
  no directory for it. Writes made before the answer is projected still
  happen: with `--preview` the preview is written into the Lab frame
  directory, and with `--capture --record` the frame is attached to the
  active recording.
- #411 A70: a page not recognised is never `standby`: the projection's
  `standby` (offline and with `--capture`, written by the shared projection
  owner) and the answer's `standby` are `false`; `matched` and `state` say
  whether a page was recognised. `detect-page` and `current-page` keep the
  kernel's sentinel: when no page matched they answer `page: "standby"` with
  `standby: true`, which only means that no page matched and is what
  `session recover` wakes the session on, never that the screen is ready for
  input; observe's `standby` is always `false`, so read `matched` and `state`
  there.

## How many matches a layout left out

Since 0.12.206, for each projected `repeated_anchor` layout that declares
`instance_suppress_iou_milli` ([candidate-projection.md](candidate-projection.md), "Generation"),
`observe` says how many anchor matches that left out of the candidates, 0 among them. Offline it is
`candidate_suppression`, one `{layout_id, suppressed_instances}` a layout in declaration order, which
Min keeps; with `--capture` it is the member `suppressed_instances` of the layout's
`candidate_projection` row in `facts` (Min may leave the rows out, `--verbose` gives them), which the
observation's diagnostic artifact holds too. Without such a layout neither answer has the member. An
author who writes the value looks here whether it left a real object out: nothing else on a single
screen says so.

## The brief

#517 BRIEF: `observe --capture --brief` (MCP `ac_lab_observe` with `brief: true`) answers one short
line in place of the answer above: which page the instance shows, what can be tapped there and what
text was read there.

- **Its shape.** `{instance, page, matched, frame: [device width, device height], tap: [[name, x, y,
  w, h], …], gone: [name, …], text: [[field, value], …], omitted: {tap, gone, text}, truncated,
  projection: [sequence, the first 16 hex digits of content_sha256], warnings}`, from the
  projection the Runtime answered (`projection_sequence` and the projection's `content_sha256`).
  `tap` is every element recognised and actionable whose input is a tap, in the projection's order
  (an element whose input is a drag is no tap and is not in `tap`); `gone` is every entry the
  projection lists as missing; `text` every value entry that read a text (its `raw_text`, else the
  first OCR text an evaluation of it read), `[field, null]` for one redacted. A name is the entry's
  label, else its resource id, a missing target's its target id, a value's its field's id, else its
  target's; never an element's long `id`; cut to at most 40 bytes at a character boundary.
- **Its coordinates.** Every rectangle of `tap` is in the device's pixels, the pixels `tap`,
  `swipe` and `long-tap` take, on any display: the projection's frame (the base under the identity
  and a pure scale, the scale frame on a translation, which has the device frame's shape) is mapped
  onto the device frame by the display adapter's own map of a frame read back from its picture
  (`lab_display_map`, each axis by its own factor), and each rectangle is rounded outward as a
  projection box is (section 5 of [display-adapter.md](display-adapter.md)). On a translation that
  factor is the device size over the scale frame's, which is the rule's `s` to within the rounding
  of the scale frame's size, so a rectangle may differ from the rule's by a pixel.
- **Its bound.** What is measured is the whole line actinglab prints for the answer, its
  `outcome` and `warnings` included, serialised as it is printed (the line of the command line
  and of a `serve` child alike): at most 2048 bytes (`MIN_PROJECTION_HARD_LIMIT_BYTES`). The
  `outcome` counts with the bytes it takes, no constant set aside for it. Over the bound, entries
  go from the end of `text`, then of `gone`, then of `tap`, one at a time until the printed line
  fits; `omitted` counts each list's and `truncated` is true. `instance`, `page`, `matched`,
  `frame`, `projection` and `warnings` are never cut; a line of those alone over the bound is
  refused `observe_identity_limit_exceeded`.
- **Its pins.** Once the observation stands, its debug session's records are read (`QueryEvents`)
  and the Lab pin of every frame the observation took (its target consensus's, its candidate
  layout series' and its current frame) is released (`ReleaseLabPin`), so that those frames take
  the ordinary retention of frames. A pin not released is the warning `observe_frame_pin_kept:
  <why>` (with the number of frames when several kept theirs for one reason), and the line still
  stands. A Runtime projection that itself left entries out adds `observe_projection_truncated`.
  Releasing those pins is all the brief writes: it releases only the Lab pins of the frames this
  observation took, and writes nothing else, so the row `observe` stays `writes: false`. An
  observation that fails releases no pin, as one without `--brief` releases none. Under the global
  `--dry-run` the pins are released all the same.
- **Its switch.** Read with `--capture` only; with `--scene` it is refused `conflicting` by the
  path's read list. With `--fields`, `--verbose` (the verb's or actinglab's global), `--pretty`,
  `--with-frame`, `--preview` or `--record` it is `validation_failed`, `argument_problem`
  `conflicting`, before anything is read or captured. Without it every answer is as before, byte
  for byte.

## A screen no page is recognised on

Since 0.12.186 (the owner's direction of 12-25; the coordinator's rulings of 12-25 and 12-26 on the
unknown screen). A run on its way to the home page may meet a screen no package knows: a notice, a
gift, a greeting. Where the game root's `interrupts.json` writes `unknown_screen`
([package-reference.md](package-reference.md), "Standard package root"), the run deals with it by
itself; without the member every run is as before.

- **When.** A frame of a wait did not show what the running package awaited and no shared interrupt
  page matched ([README.md](README.md), "Shared interrupt pages"). The package is on the way home:
  the bundle registers it as `startup` or `return_home`, whoever started the run; or it is a run
  the Runtime starts itself, a request's own recovery package or a step of the recovery chain. An
  entry looked at again is on the way too in two places: in the gate of a prerequisite chain, right
  after the return-home package, and after a navigation, where a recovery chain step ran in it or a
  return-home or the request's own recovery package before it. A navigation that only located the
  entry or went by its edges leads to a page of business, not home. Not covered is the entry of a
  page-graph main package without a prerequisite chain, looked at again right after its return home:
  a dialog that comes only then is left to the navigation, where the game has one, and to what
  follows a failed entry. Another main package's step, a declared prerequisite, a navigation edge
  and an interrupt handler are not on the way. No page of the running package, loading pages
  included, and none of the feature package is on the frame, it is no transition frame of the wait,
  and the screen stays unchanged for `settle_ms`, by the frame-change measure
  ([color-digest.md](color-digest.md)). The Runtime waits that time out itself, so a step's own
  limit may be shorter; the wait's clock stands still for the time a handling took that hands the
  screen back to it, the task's does not. A frame a page was recognised on is remembered: the later
  frames within 500 milli of it are handed back with no page looked for again, one farther from it is
  looked at anew, and a screen without a page stands from the page's last frame at the earliest. A
  page that is only recognised on two frames or more
  (`target_consensus`) cannot be judged on the one frame looked at here: a package or a feature
  package with such pages always leaves the screen. An offline trial of a stored frame knows
  the feature package's pages alone; a run also knows the running package's own pages, its loading
  pages included, so a frame such a trial takes for an unknown screen may be a page to a run.
- **A frame of one colour alone** (since 0.12.188) is no screen: one no colour channel of which
  spreads by more than 4 of its 256 levels over all its pixels, as a game shows while it starts or
  between two of its screens. A small patch, a line of text or an icon of another colour makes it one.
  No page is looked for on it, nothing of it is read or pressed, it counts toward no time and no
  limit, and it is never kept as a screen that was tried; the wait goes on by its own rules, and the
  screen that follows is first seen when it shows, also where a capture of the wait saw no picture at
  all. Where the screen of a handling goes blank, or a capture sees no picture, the Runtime looks on
  every second for `settle_ms` at most, which counts in `max_ms`. What shows within that time is a change
  as any other, and a new screen: before any press the wait has it back, and after one the handling goes
  on with it, a page only the feature package knows among it. Where it stays blank the handling ends:
  with nothing recorded before any press, and after one the screen is left (`screen_blank`). Either way
  the wait has the time of the handling back, as for a page that came.
- **What.** The whole screen is read by `text_target`. A box is a word only when its whole
  normalized text equals it. One close word and no choice word: it is pressed in the middle of its
  box, where it was seen. None of the words: what the declaration names beside them is tried, each once
  on a screen (since 0.12.188). First the icons: each template target of `icon_targets` is looked for on
  the frame that was read, and those found are pressed in their order, each in the middle of its box
  there. Two of them are no question. Then the `positions` in theirs, each placed
  on the display as an input's box is. Last, where `back_key` is true, the device's back key, unless
  the instance's input sends none by its capability table (`minitouch`, and every iOS handset): it is
  passed over then, with nothing recorded, and so is a key the input answers it does not perform, nothing
  sent. On an emulator's own input (`nemu_ipc`) it goes, since 0.12.190, through the instance's adb, on
  the frame taken last as before: where that frame is no longer the display's, or adb fails, the key fails
  and ends the run as any failed input does. The positions and the key are blind, and wait until the
  screen itself stood unchanged for the
  whole of `settle_ms`, one a press brought as well as the first; its text is read again after that
  wait. Unchanged is told by the frames alone: where that read says something else and the frame did
  not change by more than 500 milli, the time is not counted anew. (One close word and an icon are
  pressed as soon
  as two looks a second apart show the screen unchanged.) Two or more of the words, of either list, the
  same one twice included, or one box whose whole text is two or more of the words in
  a row and nothing else, as two buttons side by side may be read: nothing is pressed and the run
  ends with `contained_task_unknown_screen_choice`, which the ladder takes by its class; where what is
  in front, read once first, is another application, the screen is left instead. One choice word and
  none of the other words (since 0.12.188, on the first screen of a handling and on every one after a
  press): nothing is pressed either, no position, but the run does not end by it, since a download or a
  connection may show the word that breaks it off beside a progress too slow to tell from a still screen.
  The screen is left (`lone_choice`, or `other_application` where the one read of what is in front says
  so) and not tried again, and the wait goes on by its own rules; for `lone_choice` it has the time of
  the handling back, this once, so that a download has the whole of the step's own limit. A word
  pressed in vain is followed by the icons, the positions and the key.
- **A screen that does not stand still** (since 0.12.188). Screens without a page were seen for the whole
  of `settle_ms`, and none of them stood for it: one goes on moving, or others take its place every
  other second, as the cards of a dialog do. That time is of all of them together, in the frames of the
  wait and within a handling alike, and starts with the first screen seen after the run began, a page, a
  blank frame or a capture that saw no picture, a screen that stood, a press, one that was left, or two
  reads as follow. A handling that
  gives the wait back a screen that changed before it stood does not break it. The frames of the wait
  among them are its own time, which no handling pauses: a step whose own limit is shorter than
  `settle_ms` ends before such screens are read, as without the member. Then the words alone
  count: the text of the look that broke the last screen's time is read, and that of one more look a
  second later, which may show another screen. The button is pressed in the middle of its box on the
  second look where both were read whole and show exactly one close word, the same one with its box's
  middle at most 8 pixels away, no choice word is on either, no page is on the second look, and what is
  in front, read once, lets a press be made (below). That the word is there twice stands for the comparison
  with the screen that was read, below; one more look right before the press is made all the same, whose
  text is not read: a page on it, a blank frame or one the run cannot use, or more than a second spent on
  telling whether a page is on it, and nothing is pressed. The run
  ends with `contained_task_unknown_screen_choice` only where both show the same two or
  more declared words at the same places (a box of several counts each): one choice word alone on both
  does not end it, and nothing is recorded of it. In every
  other case nothing is done or recorded, the wait has the time of the two reads back, and the next two
  come no sooner than after `settle_ms`; after two reads without any declared word, no sooner than after
  twice the time before them, up to eight times `settle_ms`, until a word is read or that time starts
  anew for another cause. Their time counts in `max_ms`, and they are made only where they leave the run
  the time a still screen takes after them: `settle_ms`, one read, `after_press_ms` and what a press
  keeps. Else they are passed over, with nothing recorded, and the run goes on with the screens that
  stand. No icon, no position and no key
  is ever pressed so. A screen left as two buttons (`buttons_differ`) is not dealt with so, whichever of
  the looks shows it.
- **Before a press** what is in front of the device is read once: another application, and the screen
  is left; no answer, and the press is asked for, but not on an iOS handset (since 0.12.196): there
  the screen is left with nothing pressed (`press_refused`, its cause `application_foreground_unknown`
  with why in `ios_front_problem`, or `input_ios_press_unsettled` where an earlier press is not known
  to have ended and nothing was asked), and the wait goes on. Then one more frame shows the screen that
  was read and no page: a page that came is never pressed on, and a frame changed by more than 500 milli
  since the read, though not by the 1500 of a change, has its text read once more. A later look that still
  differs by more than 500 milli from the frame read last is compared with the frame of the screen's
  other look read before it too. Within 500 of that one, the screen goes to and fro between two
  looks, and what was read of the one it shows is what is pressed, after one more read of it where it
  was not read right before the last. Where the look it shows has none of the words and the other was
  read with exactly one close word, no position is pressed, however long the screen stood: the other
  look is waited for, and once it is back its text is read again and its button pressed. Where it is
  not back within `settle_ms` of the look that showed the one without a word, what was read of it is
  dropped, and the look without a word is a new screen: it stands for the whole of `settle_ms` from
  there, is read again, and its first position is pressed. Farther than 500 from both, the screen
  moves: it is left (`screen_moving`), nothing pressed and nothing more read. Where both looks were
  read with exactly one close word, not the same word or its box's middle more than 8 pixels away, the
  two reads together show two buttons: the screen is left (`buttons_differ`) with nothing pressed,
  whichever of the two looks the last frame shows. Where telling whether a page is on the last frame
  took more than a second, one more frame is taken. Within 500 milli of the last frame and of the one
  that was read, the press is made on it, or the screen is left where the time a press keeps is gone
  by then; farther from either, the screen is read again. No page is looked for on that one more frame
  before the press: it is compared with those two frames alone. The input is the run's own, on the
  frame taken last, and names no step. On an emulator and an Android handset no input asks what is in front
  ([application-lifecycle.md](application-lifecycle.md), "The foreground gate"), so that one read is
  all that keeps a press out of another application; since 0.12.196 on an iOS handset too, whose
  coordinate input still reads the interface's orientation before it is sent
  ([device-binding.md](device-binding.md), "The orientation before an input"): a press that read
  refuses, also because it got no answer, was not sent, and the screen is left (`press_refused`, the
  refusal its cause).
- **After it** the Runtime waits `after_press_ms` and until the screen is still. A page of the
  running package, or an interrupt page: the wait goes on. Every other screen is read again before
  the next press, whether or not its frame changed, since one dialog in the place of another changes
  a frame too little to tell. An unchanged frame that reads the same: the press did nothing, and the
  next thing is tried. Where another screen or a page showed in between, or screens that did not stand
  were read, it stands unchanged since it is back, not since before the press; after a blank frame it is
  a new screen. It reads the same when the declared words on it are exactly the same ones,
  each as often, and the other texts are the same but for their numbers and the separators of a time
  or a date (`:`, `/`, `.` and `-`, in half or full width; a text of nothing else is not compared, nor
  is one read below the target's `minimum_confidence`), each word and each text with its box's middle
  at most 8 pixels from where it was. So a countdown, a speck read as a text once, or a box a detector
  draws a pixel apart is no new screen, and a button more, less, with another word or farther away is
  one. Anything else: a new screen, from the first thing. A page only the feature package knows is
  pressed by its one close word, or where it shows none of the words by the first icon found on it,
  once, never at a position or by the key; one without either, or that goes on moving, is
  handed back to the wait as a page that came, and one that asks something, cannot be read, whose
  word or icon did nothing or that a limit comes on is left, with that as the reason.
- **When it stops.** Everything was tried; the screen moves, or goes to and fro between two buttons;
  `max_presses` or `max_ms` of the run is used up, after which the run handles no such screen any
  more; the run's own time is too short for the next step, which a run records once (a press keeps, beside
  `after_press_ms`,
  3000 ms for its three looks, and on an iOS handset 23000, with a read of what is in front and one
  of the orientation); the
  screen shows one choice word alone; the
  text could not be read whole (its time ran out, no model, boxes dropped, or a `text_target` the
  tools refuse), or a box below the target's `minimum_confidence` equals a word or is several in a
  row; whether a page is on the screen could not be judged; no position lies on this display. The
  screen is left and not tried again in the run, but where only a read's time ran out, its wait for a
  model another instance holds included, the screen moved, or its two looks showed two buttons: a
  later frame may bring it again, to stand for the whole of `settle_ms` and be read anew, while the
  run has the time for that, within `max_ms`. One that moved, or that was read as two buttons,
  whatever the look after those reads showed, stands from then on only while each look at it, the
  wait's frames included, differs by at most 500 milli from the one before it, not by the 1500 of a
  change: a farther one starts the time anew, with nothing read and nothing pressed. It is the same
  screen as long as no look differs from the one before it by a change, however far it moves from where
  it was left. Over the two reads of a screen that does not stand still (above), which may take long, a
  look after one of such a screen is of the same screen too, whatever it differs by: the second look,
  the one right before the press and the first after them; not so for one read as two buttons, which is
  told by that change alone. So is the first look after a press by those reads, unless a page or a blank
  frame shows first: no position and no key is pressed on what such a press brought before it stood so
  for the whole of `settle_ms`. Its time counts from the frame that starts the handling: what lay between
  the wait's frames before that, which nobody saw, is no part of it. It counts anew after a press on
  such a screen, before anything is read again. (Once it stood and was read, a small change before the
  press is dealt with as on every other screen.) So a dialog that took the place of another is dealt
  with once it stands, by what is read of it then alone; a screen that goes on moving is dealt with by
  its words alone (above), and one that goes on between two buttons is not pressed as far as looks a
  second apart tell. The run goes on as without the member, and the time the handling took counts in
  the wait it interrupted, which may end with it, but for a screen that stayed blank and one with a
  choice word alone (above).
- **A frame the run cannot use** (of the other orientation than its package's, or of a display not
  calibrated yet): before any press nothing is done, and the wait goes on by its own rules. After
  one, whatever is in front, the screen is left and the run ends with `contained_task_page_unknown`,
  the frame's refusal its cause, so that its recovery starts the application again: a store or a
  browser the press opened, a page of the game turned the other way, and a device that does not say
  what is in front end alike. What is in front, read once, tells only why the screen was left:
  `other_application`, or `frame_unusable` for the instance's own and for no answer.
- **Records**, each a `navigation_warning` of `task.entry_preflight`:
  `contained_task_unknown_screen_pressed` for each press, linked to its input's action, with what it
  went by (`close_word`, `icon`, `position` or `back_key`) and its name: the word, the icon's target,
  the position's id or `back_key`; `_cleared` with the page that came; `_left` with why
  (`unknown_screen_stop`). The texts read and the icons looked for stand in the run's diagnostics alone,
  phase `unknown_screen`. None of these codes accumulates toward a pause.

### The offline trial

`actinglab unknown-screen probe` (MCP `ac_unknown_screen_probe`, since 0.12.186) says what a run
would make of one saved frame, by a game root's `unknown_screen` and the feature package of one
server: the page recognised on it, on which a run starts nothing and whose text is not read; or its
verdict, what would be pressed and where on the device, and why, by the Runtime's own judgement,
with every box of text read and what each is by the declaration. Where the screen has one close word
or none of the words, the declared icons found on the frame are listed in their order, each with the
pixel pressed there (since 0.12.188), by the evaluation a run makes. A frame of one colour alone is the
verdict `blank`: a run takes it for no screen, so nothing is looked for or read on it and no place is
given. One box that is several declared
words in a row is of the class `choice_word`, and its screen a choice; where the choice is one choice
word alone, the reading says that a run leaves the screen and goes on. A `text_target` that does not
read the whole frame block by block, or merges the boxes of a line within a `gap_factor` above 2,
reads nothing, as in a run: the verdict is `unread` with that cause. Every other problem of the
member the tools refuse that package for is refused here too (`standard_pack_root_invalid`). It sees
that one frame: whether the screen stands still, what is in front of the device, which keys its input
sends and the limits of a run are not in it, and what a run does by two looks at a screen that does not
stand still is not tried. It looks for the feature package's pages alone, where a run also knows the
pages
and loading pages of the package it runs: on a frame the trial would press, a run may find a page and
press nothing. Since 0.12.188 the frame is mapped as a run maps its frames: by the root's own
`display-layout.json` where it has one, the answer then naming it (`root_display`). A factor or an anchor
area given beside it is refused (`validation_failed`, `conflicting`); where it measures on the safe area
the area's insets are given on the command line. Over a root without that file the frame of an instance
with a display rule is given with that rule; the root's
`display-calibration.json` is not read. Since 0.12.199 a template (of a page, or an icon) short of its
bar on a resampled frame is compared once, as the Runtime ships, and a second time only with
`--smoothed-retry` (MCP `smoothed_retry`), given for a Runtime whose `execution.smoothed_retry.enabled`
is `true`; the answer says which (`smoothed_retry`). It reaches no Runtime and no device and writes nothing. Its
answer holds the screen's whole text, a player's name among it perhaps: it is material of this
machine, answered to the one who asked and never put into a ledger, a record or a file.

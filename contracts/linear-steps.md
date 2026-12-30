# Linear steps

This document is the `linear_steps` execution mode of contained task packages
([Workflow #336](https://github.com/HS7097/ActingCommand-Workflow/issues/336), rulings R12 and
R13). A linear task runs the one path it declares, step by step: each step first recognizes
its own page, then clicks once, and the click leads to the next step. A step may instead
launch, restart or stop the instance's assigned application (rulings R24 and R25, "Application
steps" below). A step whose page does not always appear may be declared optional and is then
skipped when its page does not appear ([Workflow #339](https://github.com/HS7097/ActingCommand-Workflow/issues/339),
"Optional steps" below). A step may instead choose one item of a list by what its frame shows
and tap it once (Workflow #463 K1, "Select steps" below), press the back key on its page
(Workflow #463 KP-1, "Key steps" below), or read a list its page shows, scrolling it to its end,
and stay on that page (Workflow #428 S168-LK, "List reading steps" below), or lend the instance to
an external runner for one process (Workflow #501 S3, "External steps" below). A click step that stays
on its page may press a number of times there, the number a constant or a fact the run is handed,
such as the scheduler's run cap
(Workflow #477 LR-1, "Pressing on one page" below). Besides its target page, a task may name
pages its path ends on after its last press, its ending pages, each a normal end (Workflow #463 K2,
"Endings" below). A block of steps whose round can come back to the block's first page having done
nothing may be gone through again from its start (LINEAR-AGAIN, "Going again" below). Packages
that do not declare the mode keep their page-graph execution unchanged.
No game-specific values are part of this contract.

A Lab recording generates such packages (`record stop`, [Lab recording](lab-recording.md)).
How a scheduled linear task's failures are rerun, pause it and are lifted by a package update
is [Policy suspension](policy-suspension.md); the content containers a package may come in
(directory, ZIP, single JSON) are [Package references](package-reference.md), "Containers".

## Declaration

The mode is declared only in `control.json`:

```json
{"schema_version": "Lab-1y.control.v2", "execution_mode": "linear_steps", "max_steps": 2, "...": "..."}
```

`task.json` has no mode field. Each operation may carry two new fields, `transition` and
`optional`, which are admitted only under `linear_steps`:

```json
"transition": {"kind": "page", "page_id": "transition_01", "timeout_ms": 8000, "interval_ms": 50}
"transition": {"kind": "window", "min_ms": 1000, "max_ms": 3000}
"optional": {"settle_ms": 2000}
```

`control.json` may also name a prerequisite package, `"prerequisite_package_id": "<package id>"`,
admitted under `linear_steps` and (Workflow #373 NAV-3a) `navigable_route` ("Prerequisite
packages" below).

Omitting `transition` (or writing `null`) declares no intermediate state. The resource
declaration check admits the field's shape (`kind` is `page` or `window`; `page_id` a string;
`timeout_ms`, `interval_ms`, `min_ms` and `max_ms` unsigned integers; no other field) and
reports a wrong shape with the existing reasons `UnknownField`, `MissingField`,
`InvalidType` and `InvalidValue`. The values are checked at Runtime admission (below).

Omitting `optional` (or writing `null`) declares a required step. `optional` is an object
with exactly one field, `settle_ms`, a required unsigned integer; `"optional": true` is not
admitted, so that the settle is always chosen. The resource declaration check reports a value
that is not an object or a `settle_ms` that is not an unsigned integer as `InvalidType`, a
missing `settle_ms` as `MissingField` and any other field as `UnknownField`. This operation
field is unrelated to the `optional` targets of a page rule (`page_rules.<page>.optional`).

The source parser takes a `page` transition's `page_id` into the task's page set, like an
operation's destination: the page is built from its `page_rules` entry, kept by a selected
(`package build`) build, and must be declared by an anchor or a page rule.

## Admission

A task whose control declares `linear_steps` is admitted by these rules after the common task
checks (schema, task id, coordinate space, task timeout and `max_steps` pairing). A violation
is `contained_task_linear_invalid` with detail `reason=<reason>`, plus `operation=<id>` when
one operation is at fault; an existing check keeps its existing code.

| Rule | `reason` |
|---|---|
| task schema `0.9` with control `Lab-1y.control.v2` | `schema_version` |
| no `phases` | `phases` |
| 1 to 1000 operations | `operation_count` |
| `max_steps` declared in task and control, both equal to the operation count | `max_steps` |
| no `error_pages`, `recovery`, `stability_termination`, `post_admission_ocr`; `stop_on_confirmation` is not `false` (Workflow #384 D2-S2: `resource_readings`, the reading marks, are admitted); (Workflow #428 S168-LK, since 0.12.78) no `field_lists`, which group OCR fields a step plan does not read | the field name |
| (Workflow #428 S168-LK, since 0.12.78) every `read_list` step's members, checked as on the page graph before the rules below ("List reading steps" below): its refusal is `contained_task_resource_reading_invalid`, detail `<operation id>:<member>` | as [resource-readings.md](resource-readings.md), "List readings", says |
| each operation's effect is `click`, `application`, (Workflow #463 K1, since 0.12.61) `select`, (Workflow #463 KP-1, since 0.12.69) `key`, (Workflow #428 S168-LK, since 0.12.78) `read_list` or (Workflow #501 S3, since 0.12.165) `external`, exactly one of them; no `on_error`; (Workflow #477 LR-1, since 0.12.79) `presses` only beside `click`, which the declaration gate refuses first ("Pressing on one page") | `operation_effect` |
| no operation declares an `observation_window`, a page-graph declaration (Workflow #390 EXEC-2, `resource-declarations.md`); an `input_recheck` of any kind is admitted (Workflow #411 B12) | the field name |
| no operation declares a `when` or an `on_guard_refused`, page-graph candidate operations (Workflow #390 EXEC-1, `resource-declarations.md`) | the field name |
| no operation declares `max_runs` or `on_max_runs`, a page-graph per-run cap (Workflow #411 B16 part 1, `resource-declarations.md`) | `max_runs` |
| no operation is a `wait` step, a page-graph declaration (Workflow #411 B36, B19, `resource-declarations.md`, "Wait steps and wait pages"); checked before the operation's other checks. Workflow #407 LOAD-2 (since 0.12.37): an `expect_after.wait_page` and an `expect_after.loading` are admitted, checked before these rules as a page graph checks them (`contained_task_program_invalid` with `program_problem`, `resource-declarations.md`, "Loading pages"; LOAD-4, since 0.12.38: a step whose loading pages have no limit named anywhere is `loading_max_missing`); LOAD-4 runs them ("Loading pages" below) | `wait` |
| a page the operation's `expect_after.loading.add` names, and its wait page, is none of its own pages: not its `from`, its destination or its `page` transition's page (Workflow #407 LOAD-2, since 0.12.37); nor (LOAD-4b, since 0.12.38) any other page its waits await, an optional page its input may reach or its run's skip target ("Loading pages" below) | `loading_page` |
| no operation declares an `expect_after.target_present` or `target_gone`, judged by the page-graph confirmation (ACT-4, since 0.12.37, `resource-declarations.md`, "Final-state targets"); checked right after `wait` | `expect_targets` |
| each operation's `to` / `expect_after` names exactly one page | `destination` |
| each operation's destination differs from its `from`, but a list reading's, whose `to` is its `from` (Workflow #428 S168-LK), an external step's, which may be its `from` (Workflow #501 S3), (Workflow #463 SELECT-STAY, `package` 50) a select step's, which may be its `from` where the step declares its own `expect_identity` ("Select steps"), and (Workflow #477 LR-1, since 0.12.79) a press step's, whose destination must be its `from`: one that declares `presses` and whose resolved destination is another page is refused too (the declaration gate refuses one written so first, "Pressing on one page") | `to_equals_from` |
| (Workflow #477 LR-1 fix round 1) a step that declares `presses` comes after a step of the plan that leads into its page from another page, so never first (the declaration gate refuses one written so first, "Pressing on one page") | `presses_not_entered` |
| `entry_page` declared and equal to the first operation's `from` (both `"any"` for an application entry) | `entry_page` |
| each operation's destination equals the next operation's `from` | `chain` |
| `target_page` names one page, equal to the last operation's destination | `target_page` |
| a `page` transition names a page other than its operation's `from` and destination | `transition_page` |
| a `page` transition's `timeout_ms` is in `1..=1800000` | `transition_timeout` |
| a `page` transition's `interval_ms` is in `1..=1800000`; a run refuses one above the configured ceiling `execution.capture.max_interval_ms` (default 60000) before its first capture, with the same reason (PERF-B1, [resource-declarations.md](resource-declarations.md), "Capture cadence") | `transition_interval` |
| a `window` has `0 <= min_ms <= max_ms`, `1 <= max_ms <= 1800000`, and `min_ms` below the task timeout | `transition_window` |
| a `scheduling_outcome`, when declared, has no designated operation and no designated effect set (Workflow #390 OUT-2) | `designated_operation` |
| every terminal page of that outcome is the target page, (Workflow #463 K1) the page of a select step that declares `on_empty`, or (Workflow #463 K2, since 0.12.61) a page no operation leaves or reaches, an ending page ("Endings" below) | `terminal_page` |
| (Workflow #463 K2) an ending page is no operation's intermediate page and no page an operation's confirmation adds as a loading page or waits on ("Endings" below) | `ending_page` |
| (Workflow #463 K2) no detector page is a terminal page of two mappings ("Endings" below) | `terminal_page_duplicate` |
| (Workflow #463 K2) a package whose `control.json` declares `store_update` declares no ending page ("Endings" below) | `store_update_endings` |
| the application rules of "Application steps" below | `application_retry`, `any_from`, `any_requires_application`, `input_after_application_stop`, `application_without_home` |
| an application entry declares no `prerequisite_package_id` ("Prerequisite packages" below) | `prerequisite_with_application_entry` |
| the optional-step rules of "Optional steps" below | `optional_first_step`, `optional_application`, `optional_restart_segment_end`, `optional_settle`, `optional_candidates`, `transition_page` |
| the select-step rules of "Select steps" below (Workflow #463 K1; LINEAR-IDENTITY, `package` 43: `expect_identity_optional`, `expect_identity_ending`, checked once the whole plan is known; SELECT-STAY, `package` 50: `select_stay_identity`, checked where `to_equals_from` is) | `select_optional`, `select_retry`, `expect_identity`, `any_requires_application`, `select_on_empty_target`, `select_on_empty_terminal`, `expect_identity_optional`, `expect_identity_ending`, `select_stay_identity` |
| the key-step rules of "Key steps" below (Workflow #463 KP-1, since 0.12.69) | `key_unknown`, `key_retry`, `any_requires_application` |
| the list-reading rules of "List reading steps" below (Workflow #428 S168-LK, since 0.12.78) | `read_list_before_optional`, `read_list_last`, `any_requires_application`, `when` |
| the loop rules of "A bounded loop" below (Workflow #506 S1, since 0.12.106): once every operation and the runs of optional steps are admitted, before the rules that read the whole plan (the loading pages' second check, the scheduling outcome's and the endings'); then (fix round 1) `loop_continue` where the task's targets are checked, and `loop_select_fact` among the select steps' rules; (Workflow #506 S2, since 0.12.108) the rules of `reads` after `loop_first_retry`; (Workflow #482 LOOP-EMPTY, since 0.12.112) `loop_select_on_empty` is no rule any more: a select `first` that declares `on_empty` is held to the select steps' rules | `loop_bounds`, `loop_page`, `loop_last`, `loop_rounds`, `loop_round_ms`, `loop_condition`, `loop_member`, `loop_optional`, `loop_first_retry`, `loop_reads_first`, `loop_reads_duplicate`, `loop_reads_mark`, `loop_reads_agreement`, `loop_continue`, `loop_select_fact` |
| (Workflow #506 S4, since 0.12.108) a press of the maximum is written `{"maximum": true}`, where the step's operation is admitted ("The maximum" below; the declaration gate refuses `false` first) | `presses_maximum` |
| (LINEAR-AGAIN, since 0.12.154) the rules of `again` ("Going again" below): once every operation and the runs of optional steps are admitted and after the loop's rules, before the rules that read the whole plan | `again_bounds`, `again_page`, `again_last`, `again_member`, `again_optional`, `again_retry`, `again_transition`, `again_loading`, `again_spend`, `again_loop`, `again_rounds`, `again_settle` |
| (Workflow #501 S3, since 0.12.165) the external-step rules of "External steps" below, right after the step's effect is known; a loop's body and `again`'s block hold no external step (`loop_member`, `again_member`) | `external_retry`, `external_optional`, `external_transition`, `external_runner`, `external_max_ms`, `external_url`, `external_argument`, `external_variable`, `external_variable_type` (Workflow #501 S4), `external_pack_file`, `any_requires_application`, `any_from` |

Every operation still passes the existing operation checks (guard or trusted coordinate, click
shape, retry fields, `post_delay_ms`); operation ids are unique (`contained_task_program_invalid`).
Every page above except an application entry's `any` is resolved to exactly one detector page
id (`<game>/<page>`, with or without the game prefix in the declaration); a page that resolves
to none or to several is the
existing `contained_task_page_set_invalid`. All comparisons use the resolved ids. A
`transition` on an operation of any other mode is `contained_task_operation_invalid`, and so
is an `optional` (detail `operation=<id> optional requires linear_steps`) and (Workflow #477 LR-1)
a `presses` (`operation=<id> presses requires linear_steps`). The
page-graph checks (scheduling outcome coverage, phases) are not run; the rules above check a linear
task's terminal pages, and a linear task has no
required home entry page, so the host runs no home entry preflight for it; a task with a
prerequisite package runs through the prerequisite gate instead ("Prerequisite packages" below).

## Execution

After `PackageAdmitted` and `RunStarted`, the kernel runs the admitted path; no run state
machine is built and no page is recognized globally, except on a select step's own frames ("Select
steps" below) and a list reading's viewports ("List reading steps" below).

**Observing.** Each capture is recorded as on the page-graph path (the `CapturePage` timing
boundary, `CaptureCompleted`, the committed input frame context when the frame carries an
input reference, `RecognitionStarted`, the page evaluations, `RecognitionCompleted`), but only
the pages the run currently waits for are evaluated, and they are its candidate pages. The
frame's page is the first candidate that passes; several passing candidates are no conflict.
An evaluation error is `contained_task_recognition_failed`, or
`contained_task_vision_provider_failed` when the vision provider failed or answered invalidly
(Workflow #387 D1c-G). A wait captures, returns on a
passing candidate, gives up once its budget is spent, and otherwise sleeps the smaller of its
interval and its remaining budget; the task deadline inside a wait is `contained_task_timeout`.

**Target consensus.** A `target_consensus` declaration uses the target semantics and sample
evidence of [business-identity-consensus.md](business-identity-consensus.md). The kernel's
shared observation transaction captures the required distinct frames (at most five), keeps
their geometry consistent, and supplies them to the same recognition-pack aggregation owner
for current pages, optional candidates, transition pages, terminal pages and input guards.
Candidate order still chooses the first passing page. A guard reuses the observation's sample
frames; its click rectangle and input reference come from the current frame.

Preparation sums the worst provider calls and declared sample waits for each legal candidate
set against its applicable entry, transition, arrival or retry budget, capped by the task budget.
Each guard's provider calls are checked against its step/task budget, as on the page-graph path.
Preparation refuses `recognition_sample_budget_invalid` (`required_ms`, `limit_ms`, and
`pack_operation_id` for an operation's wait) before execution when they do not fit. Each wait establishes its absolute deadline once and passes it
through every observation, sample and backend call. Optional settling retains its declared
extension from the first skip-target observation. Guard evaluation uses the deadline fixed at
the dispatched step's start. Captures, backend evaluations and sample waits consume these
budgets and retain their typed records and timing. Sample exhaustion, expired budgets,
cancellation or changed geometry end the observation before any following input. An observation
whose sampling runs past its window is first made again in a new window, without any input, as
often as the step's pacing allows (Workflow #386 SR-1, "Observe-only retries" in
[business-identity-consensus.md](business-identity-consensus.md)); the guard's sampling deadline
is checked once, before the effect intent. Undeclared paths retain their single-frame
behavior.

**Steps.** The first step waits for its page for `step_timeout_ms` at the control capture
interval; when it does not pass, the task fails with `contained_task_linear_entry_unmatched`.
An application entry waits for nothing ("Application steps" below). Then, for each click
operation dispatched, with `step_index` `d` the number of operations dispatched before it
(counted from 0, as the page-graph path counts its steps):

1. The run progress becomes `d + 1`, and `StepStarted` names the operation and the step's page.
2. The guard is evaluated on the frame on which the step's page passed; a refusal is the
   existing `contained_task_guard_refused`, with no input and no retry. A guard target that
   cannot be evaluated is `contained_task_guard_evaluation_failed`, or, when the vision provider
   failed or answered invalidly, `contained_task_vision_provider_failed` (#469 D4b, since
   0.12.63), with the same detail and no input. Workflow #411 B12: a
   click that declares an `input_recheck` is then checked again on fresh frames as on the
   page-graph path (`resource-declarations.md`, section Task schema `0.9` observation windows and
   input rechecks), each evaluated against the step's page only; a refusal of the recheck
   (`contained_task_guard_refused`, `contained_task_page_unknown`,
   `contained_task_input_stability_unconfirmed` or `contained_task_input_still_unconfirmed`)
   ends the run the same way, and the input is drawn from the recheck's last frame. A select step
   (Workflow #463 K1) replaces items 2 and 3 with its attempt ([selection-graph.md](selection-graph.md),
   "Execution", "Select over a scan"): its confirmation frame binds its one tap; an empty decision
   with `on_empty` ends the run ("Select steps" below). A key step (Workflow #463 KP-1) goes
   through items 2 and 3 as a click does, its input its key ("Key steps" below). A press step
   (Workflow #477 LR-1) goes through items 2 to 5 once per press, awaiting its own page, and none
   for a count of 0 ("Pressing on one page" below). An external step (Workflow #501 S3) replaces
   items 2 and 3 with its runner's process, as an application step replaces them with its effect
   ("External steps" below).
3. The effect intent, the input bound to that frame's input context and the effect completion
   follow, in the order of the page-graph path.
4. The post-input wait is `post_delay_ms`, or the window's `min_ms` when larger.
5. The intermediate state, then the next step's page, are awaited (below).
6. `StepFinished` names the page that passed (the next step's page, or a page of a run of
   optional steps), and that frame is the next dispatched operation's decision frame.

When no operation follows, the run finishes with the page that passed, the target page or
(Workflow #463 K2) an ending page ("Endings" below), and `executed_steps` equal to the number of
operations dispatched; a select step that ends empty finishes it on its own page ("Select steps"
below). A package without optional steps dispatches every
operation in order, so its `step_index` is the operation index and its `executed_steps` the
operation count. The next operation is always the one the passing page selects (below), never
the result of a comparison with the target page: a path that passes the target page before its
end runs on to its last operation.

**Reading marks (Workflow #384 D2-S2).** A linear task may carry reading marks
([resource-readings.md](resource-readings.md)) on its step pages. The entry frame and the frame
each step arrives on are handed to recognition when their page carries a mark the run reads;
the run does not wait, and a successful run joins the readings before `Finalizing`. A path that
starts on a page, ends on it and returns to it on the way, without optional operations, has one
segment per return: each leaves the entry page, reaches its pages and comes back (Workflow #477
LR-1: a press step on the entry page does not leave it and ends no segment; its presses belong to
the segment after it, and after the path's last return to no segment, so they always run; Workflow
#463 SELECT-STAY: so does a select step that stays on the entry page, its choice). A run given a
requested key set (the scheduler's reading dispatch) does not run a segment that reaches no page
marking one of its keys, so it stays on the entry page; every other path, and every run without
a key set, runs whole.

## Intermediate states

The arrival budget `T` of an operation is its `expect_after.timeout_ms`, or the control
`step_timeout_ms`; its interval is `expect_after.interval_ms`, or the control capture interval.

- **None.** The next step's page is awaited for `T`.
- **Page.** The intermediate page must be seen: it is awaited for `timeout_ms` (default `T`)
  at `interval_ms` (default the control capture interval), and then the next step's page is
  awaited for `T`, counted from the frame that showed the intermediate page. A next step's
  page that already passes never skips the intermediate page: the intermediate page proves
  the input took effect before the next step is trusted. An intermediate page shorter than one
  capture interval is missed and the attempt fails; such a state is declared as a window.
- **Window.** Nothing is evaluated before `min_ms`; the next step's page is then awaited for
  `(max_ms - w) + T`, where `w` is the post-input wait, and passes as soon as it is seen.

## Retries

A retry exists only for a swallowed input; the existing `retryable`, `max_attempts` and
`retry_interval_ms` declare it, and an operation without them is not retried. The gate of an
operation is the first page or pages awaited after its input: its intermediate page, or the
next step's page (every candidate of "Optional steps" below, and at the path's end the ending
pages before the target page, "Endings" below).

- Once an attempt has seen its intermediate page, a next step's page that does not follow
  fails the task (`page_confirmation_failed`, `intermediate_seen=true`), with no retry
  decision and no further input. Likewise once an attempt has seen the skip target of a run of
  optional steps (`skip_target_seen=true`, below): the input took effect.
- Any other failed attempt with attempts left waits `retry_interval_ms` and then waits for
  `step_timeout_ms` for either the gate or the step's own page, the gate first:
  - the gate passes: the input took effect late; the attempt continues without another input
    (an intermediate gate then counts as seen; a skip target with a settle is watched from
    that frame on, as below, for its settle plus the arrival budget);
  - the step's own page passes: the input is taken as swallowed; `StepFinished` names the step's page
    and the next attempt starts on that frame with another `StepStarted` of the same
    `step_index` (that it took nothing is not known: a resource booking of such a run is not counted,
    [resource-readings.md](resource-readings.md), "Bookings", *Not confirmed*);
  - neither passes: `StepFinished` names `<unrecognized>` and the task fails (Workflow #463 U1:
    the closing decision below classifies that end first; the retry decision itself names no
    other code).
- With no attempt left, `StepFinished` names `<unrecognized>` and the task fails.
- LINEAR-AGAIN: a step of an `again` block that leaves the block's page declares no retry, and its
  failed arrival is followed by one again decision instead, made as the retry decision is but at
  once ("Going again" below): its own page passing there ends the round, not another attempt.
- Workflow #463 U1 (fix rounds 1 and 2, the coordinator's rulings on board #463): wherever a
  failed wait ends the task with `page_confirmation_failed` (the last attempt's arrival, whether
  the operation declares a retry or not; the next step's page after a seen intermediate page; a
  seen skip target's candidates; the continued wait after a late gate; a retry decision that saw
  neither page), the operation makes one **closing decision** before that `StepFinished`, which
  classifies that end and nothing else ("A screen the package never recorded" under "Failure
  codes"). It observes at once (no `retry_interval_ms` before it) for `step_timeout_ms` at the
  control capture interval, on every page the failed wait awaited, then the step's own page, each
  frame by itself; it never inputs, never goes on with the attempt and never hands a frame to the
  shared interrupt pages, so a page that passes on it (the step's own page, or an awaited page
  that shows only now) leaves the task failed with `page_confirmation_failed` and the detail,
  values and timing of the failed wait (Workflow #469 K1: with the word of what it saw beside
  those values, "What the program saw" under "Failure codes"). Its frames count for the attempt's loading records as a
  retry decision's do. Its time counts against the task's deadline, but a deadline that cuts it,
  and every other error raised by its own capture, recognition or evaluation, whatever its kind
  (a task error, or an operation error of the device or the runtime), leaves the end the failed
  wait gave (the run had failed when the wait ended). The one exception is a failure of the
  Runtime's own bookkeeping, a record it cannot write (what poisons the Runtime anywhere else),
  which ends the run as it ends any run. It is spent on the failing path only: a failing step can
  now take up to `step_timeout_ms` longer than before, once per run (the run ends there), and a step that
  declares a retry and whose retry decision saw neither page takes it after that decision. It is
  not made, and the failed wait's end stands, where it cannot name a screen the package never
  recorded: a run that is not a task's own run (a prerequisite, return-home, navigation or
  interrupt layer's, or one the host starts itself: a startup package, a ladder rung, whatever
  entry it has); a run inside a restart segment (R25-1, below); a wait that missed the
  intermediate page (`contained_task_linear_intermediate_unobserved`, or with attempts left the
  retry decision after it: the page may have flashed past onto one the package knows); a wait
  that ended on the attempt's loading allowance; a package that declares sample consensus (its
  observation gives one verdict for all its sampled frames, none of a frame by itself); and a run
  whose time left before its host deadline or the end of its admitted runtime budget is shorter
  than twice `step_timeout_ms` (the decision lasts its bound, and the capture and recognition of
  its last frame, the evaluation of the package's other pages and the work before the run's
  settlement come after it; so that the decision never ends the run otherwise, nor makes its
  settlement find it over its runtime budget, `policy_runtime_budget_exceeded`), or a scheduled
  run whose budget's end could not be read before it executed (that read is no failure of the
  run: the run goes on as without it, and only its closing decision is not made).

`executed_steps` counts dispatched operations: a retry adds none.

## Optional steps

Workflow #339. An operation declaring `optional` may find its page absent: the whole operation,
its recognition, its click and its intermediate state, is then skipped and writes nothing.

**Runs.** A run is a maximal sequence of consecutive optional operations `O_a .. O_b`; their
pages (the `from` of each) are the optional pages `o_a .. o_b`. The operation before a run is
required. The skip target `N` of the run is the destination of `O_b`: the page of the
required operation after the run, or the target page. The recorded path is still one chain;
optional only changes how an arrival is read.

**Candidates.** The pages an input may reach are its candidates, evaluated in this order:

- after the operation before a run: `o_a .. o_b` in path order, then `N`;
- after an optional operation `O_i` of the run: the optional pages of the run not yet run,
  other than `o_i`, in path order, then `N`;
- after any other operation: the next step's page, as before.

On a frame where several candidates pass, the first one wins, so an optional page wins over
`N` (a dimmed popup over the next page). The page that passes selects the next operation: an
optional page runs its operation next; `N` skips the rest of the run and continues after it,
or finishes the run when the run ends the path. Within a run the order is free and every
optional operation runs at most once per run; a page outside the candidates is never
recognized, no candidate lies past `N`, and nothing before the operation that precedes the run
is awaited again.

**Settle.** The settle `S` of candidates is the largest `settle_ms` of their optional pages
(0 when they have none). An optional page that passes is reached at once. `N` is reached only
on a frame whose capture started at least `S` after the capture on which `N` first passed, so
that an optional page appearing within `S` of `N` is still run; frames on which no candidate
passes are ignored. The wait gives up after the arrival budget `T` (as in "Intermediate
states"), or, once `N` was seen, `S + T` after the capture on which `N` first passed. The
settle only shortens the sleeps while it lasts; after it, captures keep the interval and never
run back to back. With one candidate, the wait is the wait above, unchanged. When the retry
decision's frame shows `N` (below), the settle counts from the moment that frame has been
evaluated rather than from its capture start, so on that path the settle may last longer by
one capture and its recognition; this is conservative and never judges "no popup" early.

**Guard and retries.** An optional operation's guard is evaluated on the frame on which its
page passed; the operation after `N` is guarded on the frame that ended the settle. An optional
operation may declare an intermediate state and a retry, with the rules above; a close-popup
step is best declared with `max_attempts` 2: when its click is swallowed, `N` does not pass,
the attempt fails and the retry decision finds the popup's page again. The retry decision
awaits every candidate, then the operation's own page (with an intermediate page: that page,
then the own page). An attempt that saw `N` and then neither `N` nor an optional page within
`S + T` fails with no retry decision.

**Admission** (`contained_task_linear_invalid`, `operation=<id>`):

| Rule | `reason` |
|---|---|
| the first operation is not optional (the entry gate checks only the first step's page; a step 2 may be optional, also after an application entry) | `optional_first_step` |
| an application operation is not optional (it would be a conditional restart) | `optional_application` |
| after the last `launch` or `restart`, the first page that is the main interface ("Application steps") is not the page of an optional operation | `optional_restart_segment_end` |
| `settle_ms` is in `0..=60000` | `optional_settle` |
| for each run, the optional pages, `N` and the page of the operation before the run (none for an application entry) are distinct, so that no candidate or retry-decision list repeats a page | `optional_candidates` |
| a `page` transition of the operation before a run or of a run member is none of the run's optional pages and `N` | `transition_page` |

The last operation may be optional. `N` is reached on every path, so the static rule after a
launch or restart still guarantees the main interface. Each wait evaluates every candidate on
every frame: the cost of a frame grows with the length of a run, which has no limit of its own
beyond 1000 operations and the 1024 candidate pages of a recognition.

**The skip target must be popup-sensitive.** `N` must not pass on a frame of an optional page:
a hand-written package gives `N`'s page rule a target that fails under the popup (for example
a color in an area the popup dims or covers) or declares the popup as a `forbidden` target of
`N`. Otherwise, when a close click is swallowed, an unrecorded popup appears or a popup is late
beyond its settle, `N` passes under the popup and the run goes on as if no popup had appeared.

## Select steps

Workflow #463 K1 (since 0.12.61, [v012-register.md](v012-register.md) §1.374; the coordinator's
rulings on board #463). An operation's effect may be a select step
([selection-graph.md](selection-graph.md), "Select step"): instead of a click it chooses one item of
a list by what its frame shows, by its selection-policy document, and taps it once. Its
declaration (a guard, an `expect_after`, its layout, its policy document, read by the same reader,
`confirm`, `scan` and `on_empty`) is admitted as on the page graph (that document, "Declaration"),
and then by these rules (`contained_task_linear_invalid`, `operation=<id>`):

| Rule | `reason` |
|---|---|
| a select step is not optional: its page is its list, which it reads whatever it shows | `select_optional` |
| a select step declares no `retryable`, `max_attempts` or `retry_interval_ms`: a retry after a scan would scan again after its moves, and a swallowed tap ends as the tap of a click step without a retry ends ("Retries") | `select_retry` |
| no operation's `expect_after` declares an `expect_identity` whose `choice_of` names a select step, but (LINEAR-IDENTITY, `package` 43) a select step's own, whose `choice_of` names the step itself ("Reading the choice back" below): one on any other step, or one that names another select step, is refused | `expect_identity` |
| (LINEAR-IDENTITY) a select step that declares its own `expect_identity` is not the operation before a run of optional steps, whose tap may reach the run's pages or its skip target | `expect_identity_optional` |
| (LINEAR-IDENTITY) a select step that declares its own `expect_identity` is not the last step where an ending page is a candidate beside its destination ("Endings") | `expect_identity_ending` |
| (SELECT-STAY, `package` 50) a select step whose resolved destination is its own page declares its own `expect_identity` ("Reading the choice back" below), the one evidence of its choice on a page that does not change; checked where `to_equals_from` is | `select_stay_identity` |
| (SELECT-STAY) such a step stands in no loop's body ("A bounded loop"): a round's end goes on to the step after the loop, which would confirm the choices of a round made in part | `loop_member` |
| (SELECT-STAY) nor in `again`'s block, on any page of it ("Going again"): a round that did not take goes through the block again on a page that still shows the round's choices, where the step's tap would take one out or choose another, and `last` would confirm them | `again_member` |
| a select step does not start from `any` ("Application steps") | `any_requires_application` |
| the page of a select step that declares `on_empty` is not the task's target page: that page's one mapping would be the `on_empty` key's, and the host, which keys a run by the page it finished on ("Ledger"), would record a run that reached the target page as one that found nothing. Workflow #482 LOOP-EMPTY (since 0.12.112): this and the next rule hold a loop's select `first` that declares `on_empty` too, its page the loop page ("A bounded loop") | `select_on_empty_target` |
| a select step that declares `on_empty`: exactly one `scheduling_outcome` mapping lists its page, and that mapping's key is its `on_empty` key (the one keyed-terminal rule; the page-graph coverage check that gives a page graph this rule is not run). Workflow #482 K1-S2 (since 0.12.112): the mappings counted are those without `uncertain`; when the step also declares `passed_over_key`, exactly one mapping with `uncertain` lists its page too, and that mapping's key is the second key ([selection-graph.md](selection-graph.md), "A second key for a passed-over end") | `select_on_empty_terminal` |

A step that declares `on_empty` in a task without `scheduling_outcome` is refused as on the page
graph (`contained_task_select_invalid`, `on_empty scheduling_outcome=absent`). An `input_recheck`
beside `select` stays refused by the common operation check (`contained_task_operation_invalid`,
`field=input_recheck`): the select step's confirmation is its recheck. After an application `stop`
a select step is refused as any input is (`input_after_application_stop`). A select step may
stand wherever a click step may: first (it decides on the entry frame), last, before a run of
optional steps (with that run's candidates) or after one (on the frame that ended the settle). A
package with a select step that declares `on_empty` is no prerequisite and no return-home package
(`select_on_empty`; [selection-graph.md](selection-graph.md), "Declaration").

**Choosing on one page** (Workflow #463 SELECT-STAY, `package` revision 50). A select step may stay
on its page: its `to` (and its `expect_after.page_id`) is its `from`, so that several select steps
in a row each choose one item on one page and a later step confirms them. Such a step declares its
own `expect_identity`, read on its page after its tap ("Reading the choice back"), and every other
rule above holds for it; several of them chain as any steps do. Like a press step it ends no
segment of a path on the entry page ("Reading marks"), and it stands in no again block
(`again_member`, "Going again"). Every Runtime before revision 50 refuses it (`to_equals_from`).

**Execution.** The attempt is the page graph's own ([selection-graph.md](selection-graph.md),
"Execution", "Select over a scan"). The step's gap (ACT-2) and a fresh frame of its page come
first; then the layout is projected on the step's frame and decided by the policy, the choice is
confirmed on a fresh frame (the step's page and its guard on it, and its candidate set, its
decision or the tracked choice, as `confirm` declares), and one tap is drawn inside the chosen
candidate's click box and bound to that frame's input context; the effect intent, the input and
the effect completion follow as for a click. The select step's own frames, its confirmation
frame and a sampled layout's frames, are captured and recognized as on the page-graph path,
against the package's whole page set, and the step's page must be the one that passes on the
confirmation frame (`selection_page_changed` otherwise). A select over a scan observes within its
`max_ms`, capped by the task's, in place of the step timeout. An observation of the attempt whose
sampling timed out is made again on a fresh frame of the step's page, as a guard's is, never after
an input; every other failure, and every failure of a select over a scan, whose moves may precede
it, ends the run with its own code before any tap ("Failure codes"). After its tap the step goes
on exactly as a click step goes on: the post-input wait, the intermediate state and the arrival over
its candidates. A select step declares no retry, so its one attempt is its last: where that arrival
ends with `page_confirmation_failed`, the closing decision of "Retries" follows it as it follows a
click step's last attempt, and only a screen that stays still and shows nothing the package
declares for the decision's whole bound ends the run with `contained_task_linear_unrecorded_screen`
("A screen the package never recorded" under "Failure codes"); every other end of that decision
keeps `page_confirmation_failed`.

**Ending empty.** An `empty` decision of a step that declares `on_empty`, with nothing unknown
([selection-graph.md](selection-graph.md), "Ending empty"), taps nothing. After the step's record
its `StepFinished` names the step's page as recognized on its last frame, and the run finishes
Completed on that page, `executed_steps` counting the step and `selected_scheduling_outcome` the
`on_empty` key, as the page graph finishes a keyed end, with no run state machine. The host derives
the scheduling disposition from that `StepFinished` and the one mapping of its page ("Ledger"); for
the policy the run is a success ([policy-suspension.md](policy-suspension.md)). Workflow #482
LOOP-EMPTY (since 0.12.112): so does the step that opens each round of a loop when it declares
`on_empty`, in whichever round it decides so, and no step after the loop runs ("A bounded loop");
without `on_empty` that step's empty decision is the loop's exit. EMPTY-CONFIRM: a single-frame
step confirms each of these ends, a passed-over end too, on a further frame before it ends, as on the
page graph ([selection-graph.md](selection-graph.md), "Confirming a one-frame end"): its last frame
is then that frame, the step writes a record of each (two, or three after a frame it took up), and a
loop's next operation decides on it; a frame that selects instead is tapped after its own
confirmation. With too little of the step's time left for that frame the end stands on the frame
it was decided on, one record, and a loop's exit leaves the loop there all the same. An `empty` decision
without `on_empty` of any other step, an `insufficient` or `ambiguous` one and an evaluator abort
fail `selection_not_selected`; in a step that declares `on_empty` or selects over a scan, an item the
package does not know or cannot read, which could change the decision, fails
`selection_result_blocked` and is never skipped or guessed ([selection-graph.md](selection-graph.md),
"Record per path"); each before any tap.

**Reading the choice back** (LINEAR-IDENTITY, `package` revision 43). A select step whose tap opens
a confirmation dialog may declare its own `expect_after.expect_identity`, `choice_of` naming the
step itself, so that a name the list read wrongly is not confirmed. Once the step's arrival passed
on its one destination page, and before its `StepFinished`, that page is read as on the page graph
([selection-graph.md](selection-graph.md), "Expected identity"): the arrival's frame, then a frame
every `expect_after.interval_ms` until a Known reading or `expect_after.timeout_ms`, each recognized
against that page alone, with no input. It is compared with the business ID the step's own tap
chose in this attempt, in a loop this round's. The chosen ID passes and the next step decides on
the last frame read; any other end is `selection_identity_mismatch` after the step's
`StepFinished`, and no later step sends anything: the dialog stays open, and nothing taps its
cancel. An unknown reading never passes. Its limits: the dialog's name is mapped through the one
identity declaration the list's is (its aliases, distances and confusions); a name the dialog
wraps over two lines mostly reads as unknown, and the run fails without the press; a name it cuts
short reads as unknown or as a shorter known name within the declaration's distance, so a choice
of that shorter name could pass; and where the list and the dialog drop or cut the same part of a
name, this reading does not catch it. A poll whose capture fails (a black picture among them) ends
the run as on the page graph, with no input. It is a second piece of evidence, not a guarantee.
A Lab recording generates it from an OCR mark of the dialog's step that declares `identity_of`
([lab-recording.md](lab-recording.md), "Reading the choice back on the next step").

On a step that stays on its page (SELECT-STAY, "Choosing on one page" above) the target is a name
the page shows for the item chosen last, read the same way. Its first frame is the arrival's, which
the run captures after the step's post-input wait, never a frame taken before the tap; but up to
the moment the page redraws, that name may still be the one an earlier step chose, and a Known name
other than this step's choice fails at once. So the package declares a `post_delay_ms` long enough
for the page to show the new choice: a page read before it has redrawn fails the run with
`selection_identity_mismatch`, and no later step sends anything. A name that reads is the step's
only evidence: it does not show whether the tap selected the item or took it out of the selection,
so the package holds that by its own guards (for example a policy gate that takes only an item not
selected yet).

**A list without its end** (Workflow #463 K-c, since 0.12.70, `package` revision 18; the owner's
ruling on board #463, option A of question 221). A select that knows the item it wants scrolls
straight to it, so its recording never reaches the list's end, and its scan may declare
`early_stop` and no `end` ([selection-graph.md](selection-graph.md), "Declaration", and "Select
over a scan", "A scan without an end"). Found, the item is pressed once the early stop holds, as
above. When the list stops moving before the early stop holds, the run fails
`selection_scan_early_stop_unreached` after the scan's moves and before any tap, with no decision
recorded; a lower preference it read is not pressed. Such a step never ends empty, so it declares
no `on_empty` (the declaration gate refuses it, `InvalidValue` at `…/select/on_empty`), and its
page needs no `scheduling_outcome` mapping of its own. A scan that declares an `end` reads to it
exactly as before.

A task without a select step is admitted, run and recorded as before.

## Endings

Workflow #463 K2 (since 0.12.61, [v012-register.md](v012-register.md) §1.380; the owner's
requirement on board #463 that the business is done with its last press and every declared ending
is a normal end, never a failure, and the coordinator's rulings 4 and 5 on the design of board
#463). A recorded path has one usual ending, its target page. A business may end otherwise after
its last press (too little balance, nothing to collect): the task names each such end as an
**ending page**, with no new member. An ending is a `scheduling_outcome` mapping whose terminal page
is neither the target page nor the page of a select step that declares `on_empty`:

```json
"scheduling_outcome": {"mappings": [
  {"outcome_key": "task_done", "effect": "no_designated_effect", "terminal_pages": ["step_03"]},
  {"outcome_key": "task_short", "effect": "no_designated_effect", "terminal_pages": ["ending_01"]}]}
```

The page is declared as every page of the task is (the source parser takes a terminal page into
the task's page set by itself, as it takes a destination) and resolved to one detector page. An
ending that the target page or an `on_empty` page already is, is none. Admission
(`contained_task_linear_invalid`, no `operation=`):

| Rule | `reason` |
|---|---|
| an ending page is a page no operation leaves or reaches; a terminal page on the path that is neither the target page nor an `on_empty` page is refused as before | `terminal_page` |
| an ending page is no operation's intermediate page (its `page` transition's) and no page an operation's confirmation adds as a loading page or waits on (`expect_after.loading.add`, its wait page): those waits evaluate it apart from the step's candidates | `ending_page` |
| no detector page is a terminal page of two mappings, since the host keys a run by the one mapping of the page it finished on (`contained_task_outcome_mapping_conflict` at the run's end otherwise). Two mappings that write a page alike are refused first by the declaration's own check (`contained_task_outcome_declaration_invalid`); this rule finds one page written two ways, with and without the game prefix. Workflow #482 K1-S2 (since 0.12.112): two mappings of one page are counted only when both or neither declare `uncertain`, since the host keys an uncertain end among the mappings with it and every other end among those without | `terminal_page_duplicate` |
| a package whose `control.json` declares `store_update` ([resource-declarations.md](resource-declarations.md), "Store update packages") declares no ending page: every success of such a package clears the instance's `health.application.update_required` ([instance-fact-store.md](instance-fact-store.md), "Application update facts"), and a run that finished on an ending page is a success | `store_update_endings` |

`terminal_page_duplicate` holds every terminal page, the target page and an `on_empty` page
included; K1's `select_on_empty_terminal` then answers an `on_empty` page that no mapping lists or
whose mapping has another key. A select step's page without `on_empty`, or a select step's
destination, named as a terminal page is a page of the path (`terminal_page`). A package with an
ending page is no prerequisite and no return-home package (`contained_task_prerequisite_incompatible`,
`reason=linear_endings`, "Prerequisite packages" below): its run may end short of its target page.

**Where endings stand** (the coordinator's ruling 5): only at the path's end. Wherever the target
page is a candidate at the end of the path, the ending pages are candidates right before it, in the
order of their mappings: the last operation's candidates, and the candidates of a run of optional
steps that ends the path (the operation before the run and its members, "Optional steps"), whose
skip target is the target page. The target page stays the last candidate, so a run's settle still
counts from its skip target. No other operation awaits an ending page: a rare result after an
earlier press stays a screen the package never recorded.

**Execution.** After the last input: the post-input wait; the intermediate page, when declared;
the arrival, where on each frame the first passing candidate wins: a run's optional pages in path
order, the endings in mapping order, the target page (the coordinator's ruling 4: an ending that
passes on the frame the target page passes on wins); a loading frame counts as LOAD-4 says. An
ending page passes at once, as an optional page does, never after a settle; the endings and the
target page of a last operation outside a run are awaited as one page is. The run finishes
Completed on the page that passed: the last `StepFinished` names it, the terminal's final page is
that page and `executed_steps` counts every operation dispatched. The kernel gives no key of its
own, as for the target page; the host keys the run by the one mapping of that page ("Ledger"). For
the policy the run is a success ([policy-suspension.md](policy-suspension.md)). The run still
waits for one of its ends after the press, so a swallowed press is no success, the run's key
names the end the screen showed, and the next task starts on a screen the run saw.

When nothing passes in the arrival's budget, the retry decision (a declared retry) and the closing
decision of "Retries" await the same list, then the step's own page. An ending that passes late in
the retry decision lets the attempt go on without another input, and the run finishes on it; one
that passes in the closing decision leaves the task failed with `page_confirmation_failed`, never
a success. So `contained_task_linear_unrecorded_screen` never names a frame on which a declared
ending passes, and an ending added from the frame it names makes that screen a normal end of the
next run. A failure's `awaited=` lists the endings before the target page ("Failure codes").

**Resource adjustments** (Workflow #384 D2-S3; the coordinator's ruling on this slice's review):
an operation that arrives on an ending page confirms no adjustment. The rule is the page the
operation arrived on, not its declared destination: after a run of optional steps the operation
before the run may arrive on the target page, which is not its declared destination, and its
effect did happen, so it is confirmed there as before. The frame is still handed to recognition
when the ending page carries a mark the run reads, and its readings are published as on any frame.
A reader of the ledger then sees the run Completed on the ending page with its key, no adjustment
record of that operation, and the adjusted key's earlier record unchanged.

**The scheduler** tells the ends apart by their keys, from the pair's latest completed run alone.
For each task and instance the host projects the outcome of the latest completion in admission
order: when that run succeeded, its key reads `true`, every other key of the task that the catalog
references `false`, and `<key>.duration_ms` and `<key>.completed_at_unix_ms` hold the run's
duration and completion time; when it failed or was stopped, the host projects nothing for the
pair, so its keys read `outcome_missing` until a later success. The catalog's `outcome` predicate
(`task_id`, `outcome_key`) compares such a value, a boolean for a key; a metric reads integers
only, so of a key it reads `<key>.duration_ms` or `<key>.completed_at_unix_ms`, never the key
itself. A rule therefore sees which end the pair's latest run reached when that run succeeded
(bought, or too little balance); nothing counts the ends over several runs.

Known limit: a rule's resource effects (`consumes`, `produces`) have no condition by outcome key.
The policy settles no run's effects into a pool, whose amount is its latest reading: until a
reading of the pool observed after a task's latest dispatch, the reserve gate and a capped pool's
lines count the task's declared consumption as consumption the reading does not show yet, whatever
the run's end ([scheduling/README.md](scheduling/README.md), "Task Reserves"). So a run that
finished on an ending (too little balance) is held as one consumption until the pool's next
reading, which corrects it; `produces` enters only the expectations of later decisions, never a
pool's amount. A task without an ending page has the candidate lists, the details and the records
it had.

## Key steps

Workflow #463 KP-1 (since 0.12.69, [v012-register.md](v012-register.md) §1.448; the owner's ruling
on board #463 that the back key is not recorded while playing and that an agent adds such a step
to a recorded package afterwards; the coordinator's rulings on the study of board #463 and in the
work order). An operation's effect may be a key step: instead of a click it presses one key on its
page.

```json
{"id": "step_04_key", "from": "step_04", "to": "step_05",
 "key": {"key": "back"},
 "guard": {"page_id": "step_04", "target_id": "step_04/mark", "color_probe": "step_04/mark",
           "expected_rect": {"x": 0, "y": 0, "width": 40, "height": 20}},
 "expect_after": {"page_id": "step_05", "timeout_ms": 5000}}
```

The key is a word of a closed vocabulary of one word, `back`, the system back key (the owner's
ruling names the back key; the coordinator's: no other key and no text). `key` is an object whose
one member `key` is a string; the resource declaration check reports another shape with its
existing reasons (`InvalidType`, `MissingField`, `UnknownField`) and leaves the word to admission.
The existing operation checks hold as for a click: a key step declares a `guard`, checked as a
click's guard is (`contained_task_guard_invalid`), and is never an `unguarded_trusted_coordinate`,
having no coordinate to trust (`contained_task_guard_missing` otherwise); an `input_recheck` beside
it is refused (`contained_task_operation_invalid`, `operation=<id> field=input_recheck`). A key
step in a task of any other mode is `contained_task_operation_invalid`, detail
`operation=<id> key requires linear_steps`. Then these rules (`contained_task_linear_invalid`,
`operation=<id>`):

| Rule | `reason` |
|---|---|
| `key` is the operation's one effect: no `click`, `application` or `select` beside it | `operation_effect` |
| the word is in the vocabulary | `key_unknown` |
| a key step declares no `retryable`, `max_attempts` or `retry_interval_ms`: its one press, whose next page does not come, ends the run as a click step's last attempt does ("Retries") | `key_retry` |
| a key step does not start from `any`: its guard is on a page ("Application steps") | `any_requires_application` |

A key step may stand wherever a click step may but at an application entry: first (its guard
judges the entry frame), last, optional, before or after a run of optional steps. After an
application `stop` it is refused as any input is (`input_after_application_stop`).

**Execution.** As a click step's ("Execution", items 1 to 6): with a step gap (ACT-2) a fresh frame
of its page first; its guard on the frame its page passed on, a refusal ending the run with
`contained_task_guard_refused` and no input; then the effect intent, the input and the effect
completion, in a click's order. The input is `Key` with the key's input code, `4` for `back`
(Android's `KEYCODE_BACK`, the code the Lab's `key back` sends), drawn from no box and carrying no
sampling evidence, bound to the input context of the frame its guard passed on; the kernel hands it
to the runtime's input as it hands a tap, and the host sends it on the instance's input backend.
The post-input wait, the intermediate state and the arrival over the step's candidates follow as
after a click. A key step declares no retry, so its one attempt is its last: where its arrival ends
with `page_confirmation_failed`, the closing decision of "Retries" follows as after a click step's
last attempt, and only a still screen that shows nothing the package declares ends the run with
`contained_task_linear_unrecorded_screen` ("A screen the package never recorded" under "Failure
codes").

**On the device** (the key train, [v012-register.md](v012-register.md) §1.447 and §1.448, "Train").
The key keeps its frame down to the device: the kernel's `linear_send_input` hands it with its
frame's context to the runtime's `input`; the host's run (`RuntimeContainedTask::input`) names that
frame in its input (`input_frame`; the input record's `before_frame_id`), and `HostShared::input`
resolves it and sends the input on the instance's session
(`input_prepared_in_frame`). On the emulator's own input (`nemu_ipc`) the session hands the key
with its step's context to the input (`key_in_frame`, through the registry's diagnostic
wrapper), which since 0.12.190 sends it through the instance's adb (`input -d <display> keyevent
KEYCODE_BACK`, `adb_shell_input`'s command with the display the session addresses), once the session
found the step's frame to be still that display's, as for a touch (`frame_fence`); the host refuses
the back key without a frame there (`nemu_input_frame_required`). The key a step sends, `4`, is the device layer's own code of
the back key in decimal digits (`DeviceKey::android_code`, the number 4, whose digits
`DeviceKey::named` takes), so no input that sends the back key refuses a step's key for its
spelling.

**What is in front.** A key is sent as a tap is, nothing in front read
([application-lifecycle.md](application-lifecycle.md), "The foreground gate"; since 0.12.185). A
key step's guard has just recognised its page, a page of the run's own application, so in the
ordinary case that application is in front; when another one came to the front between the guard and
the key, the key goes to it, and the step's arrival wait ends the run with its own code.

**A key the instance's input does not send.** A run of a package with a key step asks the runtime
once, after `RunStarted` and before any capture, input or effect intent, whether the instance's
input sends the key of the package's first key step. The host answers from the capability table the
instance's backends declare, its row `input.key`: where that row says the configured input does not
implement keys, the run ends there with `contained_task_linear_key_unsupported`, detail
`operation=<id>` and value `pack_operation_id`, both naming that first key step. Nothing was sent
and no effect was intended, so the run's record holds no effect intent and calls no effect
indeterminate. The table has one row for every key, so the first key step answers for all of them.
A runtime without a capability table (an instance whose provider declares none, a fixture, the
offline simulation) refuses nothing there, and its input path answers for each key it is sent as
for any input. Every run of a package asks for its own key steps, a layer the host runs before the
task (a prerequisite, return-home or entry recovery package) on the run's instance too. The code's
class is `declaration_error` ([runtime-outcomes.md](runtime-outcomes.md): a package and what the
run uses that do not fit, decided before any frame, the same on every run).

**Which instances such a run starts on** (the key train). The host's capability table
(`capability_profile`, `crates/runtime-host/src/provider.rs`) declares `input.key` for `maatouch`
and `nemu_ipc` (every key), for `adb_shell_input` (the back key alone, the one word of the
vocabulary), and not for `minitouch`. So a run with a key step starts on an instance whose touch
backend is `maatouch`, `nemu_ipc` or `adb_shell_input`, and on `minitouch` it is refused at its
start with `contained_task_linear_key_unsupported`, nothing captured and nothing sent.

**A scheduled task whose package has a key step, on such an instance** (fix round 1; the
coordinator's ruling: this behaviour stays as it is in this slice, since changing what accumulates
toward a pause is no fix-round change). Every evaluation that dispatches the task starts a run that
is refused there: what a person sees is the run's failure with `contained_task_linear_key_unsupported`
and its `pack_operation_id`, at each attempt, with no input sent. The policy retries the task after
its retry backoff, as after any recoverable failure, and nothing else follows: the code is not on
the list that accumulates toward a pause ([policy-suspension.md](policy-suspension.md), "Which
failures accumulate"), and no default trigger of the recovery ladder names it or its class
(`distribution/windows/actingd.defaults.json`). So the task is not paused, `actingd suspended` does
not list it, and it keeps being retried and failing the same way until the instance's input or the
package changes. Only a task whose own failure policy pauses on a first failure (a task marked
sensitive, for one) is paused, as it is for any failure. Because the code does not accumulate, the
failure identity of each such run is new at its dispatch (`failure_accumulates`,
`crates/runtime-host/src/failure_identity.rs`), so the policy counts every one of them as the first
of its kind (`crates/runtime-host/src/policy_control.rs`): while the task's
`on_failure.retry_limit` is at least 1 it is retried after the first back-off step every time
(`on_failure.retry_backoff_ms`, never doubled), its pair is not paused and no recovery ladder
starts.

A task without a key step is admitted, run and recorded as before, and asks nothing.

**The source layout.** Since fix round 1 the source parser
(`crates/pack-containment/src/source/mod.rs`), through which the product loads every package of
the source layout (a pack directory, a source `.zip` or `.json` container, an installed pack under
`packs/<package_id>/`, a package that `record stop` generates; `package check`, `package
preflight`, `package bundle`, `standard-pack check`, `adopt` and `trial`, and every run), takes a
key step: an operation that declares `key` keeps its declared `guard` (its page made canonical, as
every guard's), gets no click and keeps its `key` and every other member as declared, into the task
the kernel admits; the derived navigation and its page operations leave it out, as they leave out a
select step, and its primitive carries its `key`. The parser judges nothing of the step's form:
every rule above (the word, an effect beside it, the guard, a retry, the mode) is admission's
alone, so the two cannot disagree. A step without `key` takes the parser's path it took before,
byte for byte.

## List reading steps

Workflow #428 S168-LK (since 0.12.78, [v012-register.md](v012-register.md) §1.500; the owner's
rule of 11-15 that packages are made by recording, which gives step plans, and the coordinator's
rulings on board #428). An operation's effect may be a list reading, `read_list`: the step reads a
list its page shows, scrolling it to its end, and writes it as one instance fact of value
`record_list`, as on the page graph ([resource-readings.md](resource-readings.md), "List
readings"). It is the one step whose page does not change: its `to` is its `from`. Workflow #503
LIST-C (since 0.12.97, `package` revision 30): for a list whose end check can pass in its middle
too, the scan's `end` writes `"require_stationary": true`, `"end": {"check": "step_03/end",
"require_stationary": true}`, and the reading then ends only where the list has also stopped
moving ([selection-graph.md](selection-graph.md), "Select over a scan", "An end that must also be
stationary"); the recorder writes no such member, so a package gains it by hand.

```json
{"id": "step_03_read", "from": "step_03", "to": "step_03",
 "guard": {"page_id": "step_03", "target_id": "step_03/mark", "color_probe": "step_03/mark",
           "expected_rect": {"x": 0, "y": 0, "width": 40, "height": 20}},
 "read_list": {"layout_id": "layout/items", "key_feature": "item", "key_column": "id",
               "columns": [{"column": "count", "feature": "count"}],
               "fact_key": "inventory.list.items", "valid_for_ms": 86400000,
               "scan": {"identity_feature": "item", "…": "…", "end": {"check": "step_03/end"}}}}
```

**Declaration.** The page graph's, unchanged ([resource-readings.md](resource-readings.md), "List
readings", "Declaration"): a guard, `to` its `from`, no retry, no `expect_after`, no `transition`,
never optional, the scan's `end` and no `early_stop`, at most 16 readings in a task, which declares
`scheduling_outcome`. Admission checks the reading's members first, as the page graph does
(`contained_task_resource_reading_invalid`, `<operation id>:<member>`: an optional reading
`optional`, an intermediate state `transition`, another effect beside it, a `key` or a `select`
included, `read_list`, the 17th reading `operations`), then the plan's rules below
(`contained_task_linear_invalid`, `operation=<id>`), and only then, after the program's own checks,
its references and its scan's static checks with the recognition pack. The plan's rules:

| Rule | `reason` |
|---|---|
| a reading declares no `when` (as no step of a step plan does) | `when` |
| a reading does not start from `any`: its list is on its page ("Application steps") | `any_requires_application` |
| a reading is not the operation right before a run of optional steps: that operation's input reaches the run's pages, and a reading has no input of its own ("Optional steps") | `read_list_before_optional` |
| a reading is not the plan's last step: it ends on its own page and leaves its last viewport to the next step, so no input and no wait would end the run on its target page | `read_list_last` |

`to_equals_from` is not asked of a reading. A task that declares `field_lists` is refused
(`reason=field_lists`, "Admission"); after an application `stop` a reading is refused as any input
is (`input_after_application_stop`). A package with a reading is no prerequisite, return-home or
startup package, as on the page graph (`read_list`; [resource-readings.md](resource-readings.md),
"Declaration"). Since 0.12.78 the declaration gate refuses a `key` beside `read_list` in a task of
either mode (`InvalidValue` at `/operations/<i>/read_list`), as it refuses every other effect
beside it.

**Execution.** When the plan reaches the step, it reads the list from the frame on which its page
passed (the frame the step before it arrived on, or the entry wait's), which is its first viewport:
the scan session of the page graph's reading, with no policy ([resource-readings.md](resource-readings.md),
"Reading"; [selection-graph.md](selection-graph.md), "Select over a scan"), its guard judged on
every viewport, within its scan's `max_ms` in place of the step timeout, as on the page graph. Its
moves are its only inputs, each a `task.effect_intent` of the step followed by its input and by no
`task.effect_completed`. The step has no input of its own, no arrival, no retry and no closing
decision. It ends as "List readings" says for the page graph, with the same records and the same
codes:

- **The list read whole**: `ListReadingFrame` on the frame its end check passed on (Workflow #503
  LIST-C: with `require_stationary`, the frame on which the list had also stopped), then the list
  (`ListReading`); the step's `StepFinished` names its page as recognized on its last viewport, and
  the next step decides on that viewport: its guard is judged on it, with no frame of its own (with
  a step gap, ACT-2, a fresh frame of the page first, as for any step). The last viewport is not
  handed to the reading marks again and confirms no adjustment, as on the page graph.
- **A list the rules give no reading for** (an unread position, a repeated key, a position past
  the list's bound): its warning `contained_task_resource_reading_unresolved` on the step's last
  viewport; then (READ-LOUD, `package` revision 46, the default) the run ends at the step with
  `contained_task_list_reading_unresolved` (the warning's values, `stage` `read_list`), before any
  later step and with no retry and no closing decision. Only a reading that declares
  `"on_unresolved": "warn"` goes on to the run's end after its warning, as every reading did before
  ([resource-readings.md](resource-readings.md), "A list that must be read whole").
- **A failure of the scan itself**: the run ends with the scan's own code at the stage `read_list`,
  with no retry and no closing decision ("A screen the package never recorded" is not judged).

The host publishes a list at the run's successful end as it publishes a page-graph run's: the same
key under `inventory.list.`, the same record and the same refusals of the store; a run that fails
publishes no list. The sampling budget of a plan with a reading counts no arrival for it (its
scan's captures are compared with its `max_ms` in the preparation, as on the page graph). A
requested key set never leaves a reading out: a segment of the plan that holds one (on the entry
page the reading is a segment of its own) is always run.

**Offline.** The kernel's `dry_run_list_reading` runs a reading's scan over saved viewports and
answers what the step's run records ([resource-readings.md](resource-readings.md), "Offline").

A task without a reading is admitted, run and recorded as before.

## Pressing on one page

Workflow #477 LR-1 (since 0.12.79, [v012-register.md](v012-register.md) §1.513; the coordinator's
rulings 1 to 8 in the work order of board #477 and its fix round 1, not the owner's words). A
stamina sweep runs the turns the scheduler allows its run, the schedule value `run_cap` a policy
dispatch hands it ([remedies.md](remedies.md), section 4, SS-6's values), and in every game the
Runtime drives the number is set on one page: a "+" pressed some times, or a multiplier chosen by
name (a select step whose policy reads the value, "Select steps"). A click step whose page after its
press is its page before it may declare `presses`, how often it presses there:

```json
{"id": "step_04_plus", "from": "step_04", "to": "step_04",
 "click": {"kind": "rect", "x": 600, "y": 400, "width": 40, "height": 40},
 "guard": {"page_id": "step_04", "target_id": "step_04/plus", "color_probe": "step_04/plus",
           "expected_rect": {"x": 600, "y": 400, "width": 40, "height": 40}},
 "expect_after": {"page_id": "step_04", "timeout_ms": 3000},
 "presses": {"fact_key": "session.dispatch.schedule.run_cap", "minus": 1}}
```

**The count.** `presses` is a whole number from 1 to 1000, or `{"fact_key": <key>, "minus": <whole
number from 1 to 1000>}` (`minus` optional): the value of the instance fact `<key>` in the run's fact
snapshot, read as a page graph reads a designated effect's fact cap (`max_repeats: {fact_key}`,
[resource-declarations.md](resource-declarations.md), "Fact caps": an unexpired integer from 0 to
1000), less `minus`, never below 0. `<key>` is any key such a fact cap takes, by the one definition
of that check (`validate_fact_cap_key` of the contract crate, which the page graph's declaration
check calls too): an instance fact key of the families `identity.`, `display.`, `session.`,
`resource.`, `inventory.`, `timeline.`, `health.` and `env.`, at most 192 bytes, with no control
character. The count a sweep's screen shows usually starts at 1, so a sweep of N turns presses
N − 1 times (`minus` 1). A step without `presses` is the click step it was, and a package without it
is read, checked, written and run byte for byte as before.

**Where the count comes from** (fix round 1, the coordinator's ruling 3). Two keys give one today:

- `session.dispatch.schedule.run_cap`, the scheduler's run cap: the runs (here the turns) the task's
  allowances pay for, at most 1000, which the host overlays for a policy dispatch that carries it
  ([remedies.md](remedies.md), section 4). A dispatch carries none when the task reserves none of the
  pools it consumes, or a projection or a declaration it needs is unknown or incomplete; and a run
  started without a dispatch (a direct run, a Lab run, a run the host starts itself, a ladder rung)
  reads no `run_cap`: its count cannot be read and the run ends before any press (below).
- `session.dispatch.parameter.<name>` of the package's `integer` variable
  ([package-variables.md](package-variables.md), "The overlay"): the value a person or an agent
  stored on the application, which a dispatch hands its run, a direct run's given value, or the
  variable's default for a run that has neither. The root check holds a variable a count reads to
  an `integer` from 0 to at most 1000, as it holds one a cap reads (`variable_cap_range`). A run
  without a dispatch presses "default − `minus`" times, so a package that must not press there gives
  the variable a default no larger than its `minus`. A remedy parameter is overlaid as a string, so
  a count read from one is `type_mismatch` (below).

**A step that stays on its page** is declared as a list reading stays: its `to` (and its
`expect_after.page_id`, when it declares one) is its `from`. Until this slice a click step so
declared was refused (`to_equals_from`); a package without `presses` still is, so no package read
before is read otherwise now.

**The declaration gate** (the coordinator's ruling 6; `resource_declaration_invalid`, each at its
pointer, in a task of either mode, since the gate reads no mode):

| Rule | Pointer | Reason |
|---|---|---|
| `presses` stands only on a press: a click of the kind `point`, `rect`, `specific_rect`, `offset`, `target` or `target_center` (one press of a control; a drag, a swipe or a long press is none), with no `application`, `select`, `key`, `wait` or `read_list` beside it | `/operations/<i>/presses` | `InvalidValue` |
| it stands only on a step that stays on its page: its `from` a page (not `any`), and every destination it declares (`to`, `expect_after.page_id`) one page written as its `from` is | `/operations/<i>/presses` | `InvalidValue` |
| (fix round 1, the coordinator's ruling 2 on the review) it stands only after a step of the same task that leads into its page from another page: an earlier operation whose declared destination is that page and whose `from` is another, as written; so never on the first step ("Presses add to the screen's number" below) | `/operations/<i>/presses` | `InvalidValue` |
| a press step declares no retry (`retryable` is not `true`): a retry would press again after a press it cannot tell was taken (the coordinator's ruling 4: the presses never exceed the count) | `/operations/<i>/retryable` | `InvalidValue` |
| a whole number from 1 to 1000 | `/operations/<i>/presses` | `InvalidValue`; neither an unsigned integer nor an object `InvalidType` |
| the object holds `fact_key` and at most `minus` | `/operations/<i>/presses/fact_key`, the other member | `MissingField`, `UnknownField` |
| `fact_key` is a key a page graph's fact cap takes (fix round 1: `validate_fact_cap_key`, the one definition; `session.dispatch.schedule.run_cap` and `session.dispatch.parameter.<name>` among them) | `/operations/<i>/presses/fact_key` | `InvalidValue`; no string `InvalidType` |
| `minus` is a whole number from 1 to 1000 | `/operations/<i>/presses/minus` | `InvalidValue`; no unsigned integer `InvalidType` |

The gate compares the pages as written; admission compares the pages it resolves. **Admission:**
`presses` in a task of any other mode is `contained_task_operation_invalid`, detail
`operation=<id> presses requires linear_steps`. Under `linear_steps` a press step is admitted by a
click step's rules but one: it is the one click step whose resolved destination is its `from`, and
one whose resolved destination is another page is `to_equals_from`; `presses` beside another effect
is `operation_effect`; (fix round 1) a press step that no earlier step of the plan leads into from
another page, the resolved pages compared, is `presses_not_entered` (the gate refuses each first). An
optional press step is refused by the existing `optional_candidates` (its page would be its run's
next optional page or its skip target), and so is a press step right before a run of optional steps
(its page is the run's first optional page); from `any` it is refused as a click is
(`any_requires_application`). It may stand last or anywhere else after its page is entered.

**Reading the count** (rulings 1 and 3). Every press step's count is read once per run, after
`RunStarted` and before the run's first capture: a constant is its count; a key's value comes from
the instance's fact snapshot the runtime gives the run, the one a select step reads, where the host
overlays a policy dispatch's schedule values (`run_cap`) and its variables' values, a direct run's given values
or, for a run without either, the variables' defaults ([package-variables.md](package-variables.md),
"The overlay" and "Runs without a dispatch"), by a fact cap's rules. A count that cannot be read ends the run
there with `contained_task_designated_effect_cap_unresolved`, the code a page graph's unresolved cap
ends with: `pack_operation_id` the step, `fact_key`, and `unknown_reason` (`fact_missing`,
`fact_expired`, `fact_not_scalar`, `type_mismatch`) or, for an integer out of range, `count` and
`limit_count`; neither when the runtime gives no snapshot (the offline simulation given no time, a
runtime without one). No step has started then, and nothing is captured, pressed or intended.

**Execution** (ruling 2). The step's `StepStarted` is written once ("Execution", item 1). Then, for
each press, the step goes through items 2 to 5 as a click step's one attempt does: its input on
the frame its page passed on last (with a step gap, ACT-2, a fresh frame of its page first; its
guard and a declared input recheck there; the effect intent, the input and the effect completion),
the post-input wait (`post_delay_ms`, or its window's `min_ms` when larger) and the arrival: its
intermediate state when it declares one, then its own page awaited for its arrival budget `T` (at
the path's end the ending pages before it, "Endings"), each press with an allowance of its own for
its loading pages. The frame its page passed on is the next press's decision frame. After the last
press the step finishes on that frame (`StepFinished` naming its page), the next step's decision
frame. A count of 0 presses nothing: the step starts and finishes on the frame it started on, which
the next step decides on, and it is done (`executed_steps` counts it). On a last step, an ending
page that passes after a press ends the step there and the run finishes on it ("Endings"), the
presses not made left.

**One seed per step.** A press step is one step and starts once, so it has one action seed, which
the runtime hands it once per run ([resource-declarations.md](resource-declarations.md), "One seed
per step"): its first press asks for the seed and the touch keys in effect and draws its points
from that seed itself (a draw made again before that press, after its observation ran past its
sampling deadline, takes the same draw and asks for nothing, as a click step's does); each later
press `k` (from 2) asks for nothing and draws, with the same touch keys, from the seed with `k`
mixed in by the kernel: the SplitMix64 finalizer (`z ^= z >> 30`, `z *= 0xbf58476d1ce4e5b9`,
`z ^= z >> 27`, `z *= 0x94d049bb133111eb`, `z ^= z >> 31`, modulo 2^64) of the seed XOR
`0x7072657373657321` XOR `k · 0x9e3779b97f4a7c15`, a space apart from the one a scan's drags mix
their indexes into. No two presses of a step draw from one seed, each press's sampling evidence
names the seed it drew from, and a replay given the step's seed draws every press again. A step
whose count is 1, the maximum's one press among them, draws as before.

**Endings** (ruling 3; no new code).

| Situation | End |
|---|---|
| the count cannot be read ("Reading the count") | `contained_task_designated_effect_cap_unresolved`, before any capture or press |
| a press whose page does not come | as a click step's last attempt ends ("Retries"): the closing decision, then `page_confirmation_failed` with the click step's detail (`operation=<id> attempts=<k> after_page=<unrecognized> ...`), its postcondition timing and its word, or `contained_task_linear_unrecorded_screen` (its value `attempts` `<k>`) where the decision finds a screen the package never recorded; (fix round 1) `<k>` is the number of presses made, the last of them the one whose page did not come; the closing decision awaits the step's page once; the step's `StepFinished` names `<unrecognized>` |
| (fix round 1) with a step gap (ACT-2), the fresh frame taken before a press shows no page of the step | `contained_task_page_unknown`, as for a click step's fresh frame ("Execution"), before that press, the presses made before it recorded |
| the task's deadline, a guard's refusal, an input recheck's, a capture or recognition error | as for a click step |

A press step has no retry decision.

**Presses add to the screen's number** (ruling 4, as fix round 1 states it). Nothing reads the
number the screen shows. The presses are never more than the count resolved: a press the game did
not take leaves the screen on the step's page, which the arrival passes as it passes after a press
that was taken, so the run goes on with fewer turns than it was allowed. They add to the number the
screen shows when the step begins, so the package opens the page in the same run before the step
(the declaration gate's rule above): a dialog an earlier run left open, showing 1 + k after k
presses whose page was then lost, is never pressed on again, since the run enters the page from
another page first. A game whose dialog remembers its last number is the package author's to
handle, by a step that sets it back first. A package that must know the number reads it on a later
page (a reading mark) or sets it by choosing a multiplier by name (a select step).

**What the records show** (ruling 5; no record, member or value added). Each press is one
`EffectIntent` (`step_index` the step's dispatch index, its operation id, its input, its sampling
and the guard it was decided under) and one `EffectCompleted` (the same `step_index` and operation
id), and after each the arrival's `RecognitionStarted` and `RecognitionCompleted` with the step's
page as their candidate and, on the frame that passed, as their matched page. On success the count
the run resolved shows as the number of those pairs between the step's one `StepStarted` and its
`StepFinished` naming its page; a count of 0 as none. On a failure the presses made show as those
pairs and (fix round 1) as `attempts=<k>` of the failure's detail (and the value `attempts` of
`contained_task_linear_unrecorded_screen`). The count resolved itself is carried by no member of
any record: a run that failed after a press does not show it. What it was read from is on record
elsewhere: the dispatch's `policy_dispatch_parameters` reason carries `run_cap`
([remedies.md](remedies.md), section 4), and the run's admission record's `variables` a variable's
value a dispatch or a direct run handed ([package-variables.md](package-variables.md), "The run's
admission record"), otherwise the package's default, which the record's `content_hash` names; the
package's `minus` is in its content.

**Writing it** (ruling 7). The recording tools do not write `presses` in this slice: `record stop`
generates no such step, and `record amend` takes no such member (its parameters are a step's `from`,
`to` and click, a mark's id, region, colour check and threshold, and drift diagnostics; it edits an
active recording, not a package). A person or an agent writes it by hand into the task file, or with
`actinglab package edit` (`--file resources/operations/<task>/task.json`, `--add
/operations/<i>/presses` with `--value`, and `--replace` of the step's `to` and `expect_after/page_id`
by its `from`), and builds the package again. Since 0.12.109 (#506 T2) `record mark --insert-before
<k>` also adds a press step to a stopped recording, which `record stop` then generates
([lab-recording.md](lab-recording.md), "Inserting a press before a step after stop").

A task without a press step is admitted, run and recorded as before.

## A bounded loop

Workflow #506 S1 (since 0.12.106, [v012-register.md](v012-register.md) §1.564; the coordinator's
rulings 1 to 10 in the work order of board #506, not the owner's words). Some shops sell their
slots one at a time, or have no quantity control at all; a recorded path buys once and ends, and
buying the rest would mean running the whole package again from its first page for every purchase.
A step plan may instead run a block of its steps again within the run, on the page it starts from,
until the screen says nothing more is to be done there or a bound is reached:

```json
"loop": {"first": "step_03_select", "last": "step_06_click",
         "rounds": {"at_most": 30}, "round_ms": 20000,
         "continue": {"present": "step_03/can_buy"}}
```

**The member** (ruling 1). The entry task of a `linear_steps` package may declare one top-level
`loop`. `first` and `last` are operation ids; the body is the operations from `first` to `last` in
plan order. `rounds.at_most` is a whole number from 1 to 1000. `round_ms` is the time one round
takes at the pacing factor 1, a whole number of milliseconds from 1 to the task timeout (as
`cost_commit.after_ms` is declared). `continue` is optional: exactly one of `present` and `absent`,
naming a target, the form of a page-graph operation's `when`. One member per task, so a loop inside
a loop cannot be written. The body's first step's `from` is the loop page; `last`'s destination is
that page, and the operation after `last` is the first step after the loop. The recorded chain is
unchanged: a recording shows one purchase and the chain rules of "Admission" hold as written; the
loop only runs the body again. Since 0.12.109 (#506 T3) a stopped Lab recording declares it with
`record mark --loop-first <a> --loop-last <b>` and `record stop` generates it, since 0.12.112 (#482
R2) with `reads` from `--loop-reads <id,…>` ([lab-recording.md](lab-recording.md), "Declaring a
loop after stop").

**The declaration gate** (`resource_declaration_invalid`, each at its pointer, task schema `0.9`
only, `UnconsumedField` before it; the gate reads no mode, and `loop: null` is no loop):

| Rule | Pointer | Reason |
|---|---|---|
| `loop` is an object of `first`, `last`, `rounds`, `round_ms` and at most `continue` and (Workflow #506 S2, since 0.12.108) `reads`; any other member is refused | `/loop/<member>` | `UnknownField`; a missing one `MissingField`; no object `InvalidType` |
| `first` and `last` are strings | `/loop/first`, `/loop/last` | `InvalidType` |
| `rounds` is an object holding `at_most` alone, a whole number from 1 to 1000 | `/loop/rounds/at_most`, the other member | `InvalidValue`; no unsigned integer `InvalidType`; `MissingField`, `UnknownField` |
| `round_ms` is a whole number from 1 | `/loop/round_ms` | `InvalidValue`; no unsigned integer `InvalidType` |
| `continue` has the form of a `when`: exactly one of `present` and `absent`, a target id | `/loop/continue` | as for a `when` |
| (S2) `reads` is an array of 1 to 16 strings, the ids of reading marks ("What a round reads" below); `reads: null` is none | `/loop/reads`, `/loop/reads/<i>` | no array, an entry that is no string `InvalidType`; no entry or more than 16 `InvalidValue` |

**Admission** (ruling 7; `contained_task_linear_invalid`, `reason=<reason>`, with `operation=<id>`
when one operation is at fault). As the code checks them (fix round 1, the review: an earlier text
of this section put `loop_continue` first): the rows below down to `loop_reads_agreement` in their
order, within the step plan's admission once every operation and the runs of optional steps are
admitted (the step kinds' rules included), before the rules of "Admission" that read the whole plan
(the loading pages' second check, the scheduling outcome's, the endings'); then `loop_continue`,
where the task's `when` targets are checked; then the select step's rules below, `loop_select_fact`
and (S2 fix round 1) `loop_reads_substitute` last of them, where the select steps are admitted:

| Rule | `reason` |
|---|---|
| `first` and `last` name operations of the task, `first` not after `last` | `loop_bounds` |
| `last`'s resolved destination is `first`'s resolved `from`, the loop page (never `any`) | `loop_page` |
| an operation follows `last` | `loop_last` |
| `at_most` from 1, and the operations' count plus (`at_most` − 1) times the body's length at most 1000 ("The step bound" below) | `loop_rounds` |
| `round_ms` from 1 to the task timeout | `loop_round_ms` |
| the loop has a condition: a `continue`, or a select step as `first`, whose decision is one; (fix round 1) a `continue` of `absent` only beside a positive reading of the round's own frame, a select step as `first` or a guard on `first` (below) | `loop_condition` |
| the body holds no application step, no list reading (which runs once per run) and no press step whose count reads a fact (inside a loop the turns are rounds, so a count read from `run_cap` would multiply them); a press step of a constant count may stand in it; (Workflow #463 SELECT-STAY) nor a select step that stays on its page ("Select steps") | `loop_member` |
| `first`, `last` and the operation after `last` are not optional, and a run of optional steps lies wholly inside the body or wholly outside it | `loop_optional` |
| (until 0.12.111) a select step as `first` declares no `on_empty`. Workflow #482 LOOP-EMPTY (since 0.12.112) dropped the rule: such a `first` may declare `on_empty`, and its page, the loop page, is then held to the rules of any step that declares it, where the select steps' rules are checked ("Select steps": exactly one mapping lists the loop page and its key is the `on_empty` key, `select_on_empty_terminal`; the loop page is not the target page, `select_on_empty_target`) | none (was `loop_select_on_empty`) |
| (fix round 1) `first` declares no retry (`retryable`, `max_attempts`, `retry_interval_ms`): the round's condition is judged on its first attempt, and a second attempt would press again on a new frame without it and without counting a round (a select or a key step declares none already, `select_retry`, `key_retry`) | `loop_first_retry` |
| (S2) `reads` stands only where a select step is `first`, which judges it in every round (`operation` `first`) | `loop_reads_first` |
| (S2) each entry of `reads` in its order: named once (S2 fix round 1: each of this row's and the next two rows' refusals names the entry, `reason=<reason> reading_id=<id>`, in place of an operation) | `loop_reads_duplicate` |
| (S2) the entry names a reading mark of the task (`resource_readings`) whose page is the loop page | `loop_reads_mark` |
| (S2) the mark declares no `agreement`: its frames are the ones after the frame its page was reached on, which a round's one frame cannot give | `loop_reads_agreement` |
| `continue`'s target is held to the rule a page graph's `when` target is (one function serves both): a target of the recognition pack, not `click_only`, judged on one frame (a value test without an agreement is admitted, one under target consensus is not); its text reads within the static budget, as a `when`'s (`resource_declaration_invalid` at `/loop/continue`) | `loop_continue` |
| (fix round 1) a select step as `first` reads no stored fact: every fact its policy declares is one of the dispatch's own values, under `session.dispatch.`; (S2) and every select step of the body, beside which a fact a mark of `reads` publishes is admitted too ("What a round reads" below) | `loop_select_fact` |
| (S2 fix round 1, the coordinator's ruling 3) no select step of the body reads a key a mark of `reads` publishes (a `{"source": "fact"}` read of it) through a rule that stands in for it with a pass when it is unknown: a gate whose `on_unknown` is `substitute_verdict` with `passes` true, or a term whose `on_unknown` is `substitute_milli` ([selection-policy.md](selection-policy.md)); the refusal names the rule, `reason=loop_reads_substitute operation=<id> rule=<gate_id or term_id>` | `loop_reads_substitute` |

**Why `absent` alone is not enough** (fix round 1, ruling 4). A condition that holds where its target
is not seen holds too where nothing could be read: a screen still in transition, an overlay, a
region the frame did not show. `present` holds only on a positive reading; `absent` would let a
round press on none. So `absent` stands only where the round has a positive reading of its own
frame beside it: a select step as `first`, whose decision reads the frame's candidates, or a guard
on `first`, which must pass on the frame the input is drawn on. A click `first` without a guard (a
trusted coordinate) and `continue: absent` are refused (`loop_condition`).

A select step as `first` is admitted as one that declares `on_empty` is, for its empty decision is
the loop's exit, or (Workflow #482 LOOP-EMPTY, since 0.12.112) where it declares `on_empty` the
run's end with that key (`contained_task_select_invalid`, detail `operation=<id> loop ...`): its policy's
mode is `none_allowed` (`loop mode=not_none_allowed`), a scan declares its `end`, so that it reads
the whole list (`loop scan_end=absent`), and a single-frame select's layout is `fixed_slots` (`loop
layout=not_fixed_slots`); then (fix round 1; S2, every select step of the body, `first` or not) its
policy declares no fact outside the dispatch's overlay but the keys the marks of `reads` publish
(`contained_task_linear_invalid`, `reason=loop_select_fact operation=<id>`), and (S2 fix round 1)
reads none of the keys of `reads` through a rule that passes or substitutes on unknown
(`reason=loop_reads_substitute`); the upper bound of `first` is checked as for `on_empty`. A `loop` in a task of any
other mode is `contained_task_program_invalid`, detail `loop requires linear_steps`. A package with a
loop is no prerequisite, return-home, entry recovery or startup package, and no recognition package
(the incompatibility word `linear_loop`, as `linear_endings` is one; for a reader the
`reader_problem` `linear_loop`).

**The rounds in effect** (rulings 3 and 4), decided once per run, after `RunStarted` and before the
run's first capture, by one function, from the run's fact snapshot as a press step's count is read
("Pressing on one page", "Reading the count"):

| Run | Rounds in effect | `rounds_source` |
|---|---|---|
| a policy dispatch whose snapshot holds `session.dispatch.schedule.run_cap` r | the lesser of `at_most` and r | `run_cap` |
| a policy dispatch without `run_cap` whose snapshot holds `session.dispatch.schedule.spend_bounded` `false` | `at_most` | `unbounded` |
| any other policy dispatch (no `run_cap`, whatever the reason; `spend_bounded` `true` or absent) | 1 | `one_run` |
| a run without a policy dispatch: a direct run, the Lab's `run start`, a standard pack's trial | `at_most` | `requested` |

An absence is never read as permission: a dispatch that tells nothing gets the one run its
evaluation judged. A `run_cap` of 0 makes no round. `spend_bounded` is a Boolean; this build only
reads it, and nothing in it hands the key yet. A `run_cap` or a `spend_bounded` the snapshot holds
but that cannot be read (expired, of another type, out of 0 to 1000) ends the run there with
`contained_task_designated_effect_cap_unresolved` (`pack_operation_id` `first`, `fact_key`,
`unknown_reason`, or `count` and `limit_count`), before any capture, input or effect intent; so does
a policy dispatch whose runtime gives no snapshot. A run without a dispatch reads no fact.

**A round** (rulings 2 and 9). A round starts where the cursor reaches `first`. Its checks come in
this order:

1. the rounds made against the rounds in effect: all made, the loop ends
   (`contained_task_loop_rounds_reached`);
2. from the second round on, the time left against `round_ms`: (fix round 1, ruling 5) the lesser
   of the task's own time left on its budget clock and, where the run has one, the run's time left
   before its host deadline or the end of its admitted runtime budget (a scheduled run's), taken
   onto the same clock, so that a round does not start where it cannot end. Below `round_ms` the
   loop ends (`contained_task_loop_time_short`, `required_ms` `round_ms` and `remaining_ms` that
   lesser time); the first round is never cut so;
3. the round's condition, on the round's own frame of the loop page: the frame `first` decides on
   (with a step gap, ACT-2, the fresh frame it takes first), so the condition and `first`'s guard
   or selection judge one frame. `continue` first when declared: `present` holds where its target
   passes and does not hold where it fails definitely (a plain miss, or a value test whose
   comparison does not hold); `absent` the other way round; recorded as a `when` evaluation is.
   Then a select `first`'s own decision: `selected` taps and the round goes on; `empty` with nothing
   unknown (every slot of the frame, or every frame of the scan to its end, read, the judgement a
   step that declares `on_empty` makes) does not hold, a single frame's once a further frame
   confirmed it, or on its own frame unconfirmed when too little of the step's time is left for
   that further frame (EMPTY-CONFIRM, "Ending empty" under "Select steps"); every other outcome fails
   the run with the selection's own codes, as today ("Select steps"). Workflow #482 LOOP-EMPTY (since 0.12.112): a
   select `first` that declares `on_empty` ends the run there instead, in any round: its `empty`
   decision with nothing unknown taps nothing and finishes the run Completed on the loop page with
   the `on_empty` key, as "Ending empty" under "Select steps" says, and no step after the loop
   runs. An `empty` decision with something unknown fails the run as before; the other ends of the
   loop below are unchanged.

A condition that holds goes on with the round's inputs. One read and not holding ends the loop
(`contained_task_loop_condition_not_met`), no input of that round sent, the operation counted as
run (its `StepFinished` names the page that frame showed). Any other answer of `continue` (a
recognition that failed, a region that could not be placed, a value that could not be read) fails
the run before the round's first input with `contained_task_loop_condition_unresolved`, naming the
target's reason as `failure_code` where it has one. So an unread balance, an unrecognised page or a
failed reading never means "go on".

**What a round reads** (fix round 1, ruling 1; an earlier text said a condition is judged "on its
round's frame and on no other", which held for `continue` alone). `continue` reads its target on
the round's frame. A select step of the body reads its candidates' features on the frame it decides
on, and the facts its policy declares from the run's fact snapshot: that snapshot is taken of the
store outside the run, and the run's own readings are published only at its end, so from the second
round on a stored fact would still be the value from before the run, a balance before the first
purchase. A purchase decided on it would be decided on weak evidence, so admission refuses a select
of the body whose policy declares a fact outside the dispatch's overlay (`loop_select_fact`) that
no mark of `reads` publishes; the dispatch's own values (`session.dispatch.`, its schedule values
and its variables) are the same for the whole run, and no write of the run reaches them. What the
screen showed for the round before says nothing of what is left now.

Workflow #506 S2 (since 0.12.108, [v012-register.md](v012-register.md) §1.570; the coordinator's
rulings 1 to 7 in the work order of board #506): a loop whose `first` is a select step may name the
numbers a round reads for itself, `reads`, the ids of 1 to 16 reading marks of the task
([resource-readings.md](resource-readings.md)) whose page is the loop page:

```json
"loop": {"first": "step_03_select", "last": "step_06_click",
         "rounds": {"at_most": 30}, "round_ms": 20000, "reads": ["balance"]}
```

- **Judged on the round's frame, by the one judgement** (ruling 2). Each round, `first`'s attempt
  judges each mark `reads` names on the frame its layout is projected on (with a step gap the fresh
  frame after it; an attempt made again on a fresh frame judges them again on that frame), at once
  and before its decision: the mark's OCR target evaluated on that frame, its text trimmed and
  parsed and its confidence held to its floor by the judgement the run's end gives a mark's
  reading, one function. The facts its policy reads in that round hold each key the mark publishes
  (its `fact_key`, and its `capacity_fact_key` where it declares one) as that reading: the value as
  the run's end would publish it (a completion time the frame's capture time plus the countdown),
  observed at the frame's capture, valid for the mark's `valid_for_ms` after it, at the reading's
  confidence; in place of the store's record of the key, whatever that record says. The policy then
  judges it as any fact, its `max_age_ms` and its confidence floor included. (Fix round 1, ruling
  5: one conversion. The value and the expiry are the ones the run's end writes into the reading's
  fact record, by the same function, and the round reads them as a policy reads that record from
  the store, by the same function; a value no record holds is unknown, `fact_missing`, and an
  instant beyond what a policy reads as an integer `type_mismatch`, as a stored record of it would
  be.)
- **No reading is unknown, never old** (ruling 3). A mark that gives no reading on that frame (its
  text empty or not an integer of its format, its region not placed, the provider failed, its
  confidence missing or below its floor) makes each of its keys unknown for the round: `fact_missing`,
  or `fact_low_confidence` where its confidence missed; never the store's older value. What the
  policy's gate does with an unknown is the gate's `on_unknown`, as for any fact; and S1's rule
  stands that a select `first`'s decision other than a selection, or an empty one with nothing
  unknown, fails the run before the round's first input.
- **Every select of the round** (ruling 4) decides with the same readings, the ones `first` judged:
  a later select step of the body reads them, not its own frame and not the store, for its decision
  and its confirmation alike. A round starts with none, so no reading of an earlier round stands in
  a later one.
- **The run's memory, nothing more** (ruling 4). The round's readings are never stored or
  published. The marks' own readings go on as before: each frame the run reaches the loop page on
  is handed off and joined at the run's successful end, the last round's last, so the store holds
  the reading of the last arrival. A mark that `reads` names is therefore recognized twice on a
  round's frame where no step gap separates the arrival from the decision: once at once for the
  round, once for the run's end.
- **On record before the round's first input** (fix round 1, the coordinator's ruling 2). Each
  frame `first` judges the marks on is written at once, before `first` decides, as one row of the
  run's task diagnostic stream, the loop's ends' row (phase `loop`, the recognition error row
  without a target, on the frame the run captured last, which is that frame; no ledger record, no
  new row shape): `contained_task_loop_round_read`, info, class `none`, with `pack_operation_id`
  (`first`), `page_id` (the page that frame showed), `count` (the round's number, the first round
  1), `observed_at_unix_ms` (the frame's capture time) and `round_readings`, one record per key a
  mark of `reads` publishes, in the order of `reads` and of each mark's keys: the mark
  (`reading_id`), the key (`fact_key`), and either the value the round's selects are given
  (`reading_value`, its canonical JSON, `{"type":"integer","value":30}`) with its confidence in
  milli (`score_milli`), or the reason the key is unknown that round (`unknown_reason`, the word
  the policy is given, `fact_missing` or `fact_low_confidence`). No text read, no region, no image.
  So the row stands whether the round then selects, ends the loop or fails the run: the stream
  keeps every row written, and a run that fails seals it with its terminal row as one that
  completes does. An attempt of `first` that judges again on a later frame (an observation made
  again on a fresh frame) writes a row for that frame too; with a step gap the row is the fresh
  frame's, not the arrival's. A later select step of the body judges nothing and writes none.
- **Which record says what was judged** (fix round 1, ruling 2). A select step's own decision
  record names its fact input by the store's snapshot (`fact_snapshot_id`, `input_ledger_position`)
  and lists no key it read (`input_fact_revisions` is not written by a run), so it has no list of
  keys read from the store to leave an overlaid key out of; its `input_sha256` covers the round's
  readings with the rest of its input. Its form is left as it is: for a loop with `reads`, the
  round's row is the record of what was judged, and a decision record's snapshot names the store
  only for the keys no mark of `reads` publishes.
- **What it costs**: one OCR evaluation per mark `reads` names per judged frame (the frame `first`
  decides on, and each frame an attempt of it judges again), on the run's own thread, before its
  projection; no capture and no wait; one row of the diagnostic stream per judged frame.
- **Admission** (ruling 5): `loop_reads_first`, `loop_reads_duplicate`, `loop_reads_mark` and
  `loop_reads_agreement` above, each of the last three naming the entry (fix round 1, ruling 4);
  `loop_select_fact` admits beside the dispatch's values only the keys the marks of `reads`
  publish, for every select step of the body; and (fix round 1, ruling 3) `loop_reads_substitute`
  refuses a select step of the body that reads such a key through a gate that passes on unknown
  (`substitute_verdict` with `passes` true) or a term that takes a stated value on unknown
  (`substitute_milli`). A policy may not turn an unknown reading of the round into a purchase; S1's
  rule beside it stands, that a decision of `first` other than a selection, or an empty one with
  nothing unknown, fails the run before the round's first input.
- **`reads: null`** (fix round 1, ruling 1) is no `reads`: the declaration gate passes it and the
  kernel loads it as a loop without `reads`. The revision table still counts `package` 34 for it,
  as for the member whatever it holds: a Runtime of 0.12.106 refuses the member's name.

A select step outside the body, and every select step of a loop without `reads`, reads the run's
fact snapshot as before; a page graph's select step is unchanged.

**Every end** goes to the operation after `last`, on the frame of the loop page it was decided on,
which that operation decides on; there is no other exit. Workflow #482 LOOP-EMPTY: but the `empty`
decision of a select `first` that declares `on_empty` is no end of the loop: it ends the run on
the loop page with its key (item 3 above), and none of the rows below is written for it; the
rounds reached, the time short and a `continue` that does not hold still go to the operation
after `last` and end where they ended, whether `first` declares `on_empty` or not. That is how a
rule tells "nothing left to do" (the `on_empty` key) from "this run's rounds are spent" (the key
of the page the path ends on). A failure inside a round ends the run
with its own code, as anywhere. When `last` arrives on the loop page the round is made and the
cursor goes back to `first`.

**What the records show** (ruling 6; no record, member or value added to the ledger). Each
operation of each round is dispatched as any operation is: its own `step_index` (the run's dispatch
count, which goes on rising; operation ids repeat, as a page graph's do), its `StepStarted` and
`StepFinished`, its guard, its `EffectIntent` and `EffectCompleted`, a select's selection record per
round, a scan's own moves. Each arrival on a page that carries marks is handed to recognition as
any arrival is, so a mark of the loop page is read once per round and the last round's reading is
published last; an operation's resource adjustment is confirmed on its arrival in each round, in
order. No amount is computed. `executed_steps` counts every operation of every round. The three
ends are written as one row each of the run's task diagnostic stream, the recognition error row
without a target that #503 LIST-A's info is written as ([resource-readings.md](resource-readings.md)),
phase `loop`, on the frame the run captured last: `contained_task_loop_condition_not_met`,
`contained_task_loop_rounds_reached` or `contained_task_loop_time_short`, all of class `none` and
category info, with `pack_operation_id` (`first`), `page_id`, `count` (the rounds made),
`limit_count` (the rounds in effect) and `rounds_source`. No recognition is made for the row; its
phase says what it is. The failure `contained_task_loop_condition_unresolved` (class `none`: it
starts no ladder, and it does not accumulate toward a pause, [policy-suspension.md](policy-suspension.md),
"Which failures accumulate") carries the same values and the run's failure records.

**The step bound** (ruling 6). A completed result with more than 1000 executed steps is refused by
the client contract, so admission holds the most a run can execute, the operations' count and the
body's length again for every round after the first, to 1000 (`loop_rounds`). `max_steps` stays
equal to the operation count, as "Admission" says; the bound the run's step records are planned
under is the loop's. Fix round 1 (the review): the 1000 steps are the whole run's, not the
package's alone. A prerequisite chain, a navigation to the entry, an entry recovery and the handling
of a shared interrupt page each count the package's most executed steps beside their own, and each
refuses to start where the steps so far, the package's most and its own would pass 1000, with its
own step-limit refusal (a prerequisite chain's `contained_task_prerequisite_step_limit`, for one);
such a check stands before its layer begins, so it never refuses a result already reached. So a
loop whose bound comes near 1000 is admitted, and its run fails wherever such a layer would add
steps, an interrupt page in the middle of the run included. An author keeps the bound well below
1000: fewer rounds (`at_most`) or a shorter body, leaving room for the layers the package may meet.

**Nothing persists between rounds** (ruling 9) but the run's own memory: the rounds made, the frame
in hand. A select over a scan starts a new scan in each round, its start check and its first
viewport anew; nothing of the scan before is kept. The task deadline ends the run wherever it falls
(`contained_task_timeout`); `round_ms` only keeps a round from starting late. Shared interrupt pages
are offered in each step's waits as before. A failure in a round fails the run, and the policy's
retry, the closing decision, the pause rules and the ladder apply by its code. A Runtime restart in
a round interrupts the run as any; its settlement and the pools a run told `run_cap` leaves unknown
until they are read are unchanged. So does a person's scheduling pause once its drain timeout
passed (`contained_task_paused`, [scheduling-pause.md](scheduling-pause.md), "Two modes"); a
tool's hold (a placement's, a deploy's, a recording's) interrupts no round since HOLD-WAIT: it waits
for the run to end and gives up, changing nothing, when the run outlasts its time. The next run
starts at round 1 on fresh frames.

**A known limit** (fix round 1). A run that fails publishes none of its readings, as any failed run
today: a run without a dispatch (a direct run, a trial) that bought in some rounds and then failed
leaves the store's balance as it was before the run, so the next evaluation still reads that
balance until a reading after the run. A policy dispatch told `run_cap` leaves the pools it consumes
unknown until they are read again (above); a run without one has no such rule.

**Known limits of `reads`** (S2). A round's reading is one frame's: a mark that asks several frames
to agree is refused there (`loop_reads_agreement`), not read on fewer. `reads` serves the select
steps of the body alone; a `continue` reads its target on the frame as before, and a select step
after the loop reads the store's record, the one from before the run. A round's readings are not
believed after the run: what the evaluation reads afterwards is the store's, which the run's end
writes from its handed-off frames (a policy dispatch told `run_cap` leaves the pools it consumes
unknown until they are read again, unchanged). Not in this slice: the maximum press, words read as
numbers, a list reading inside a loop. Two more (fix round 1, ruling 6): a select step of the body
that comes after a spending input in the same round still reads the round's opening readings, the
balance before that input (ruling 4 has the round's readings serve every select of the round), so
a second purchase in one round is judged by what was left before the first; and arriving on the
loop page is not the balance having been redrawn: a frame on which the page is recognized may
still show the number of before the last purchase. An author holds that off with the select's step
interval, a wait before the frame `first` judges on: `last`'s `post_delay_ms` (or its window's
`min_ms`), after which the arrival on the loop page is taken, and where the installation sets one
the step gap (ACT-2), after which `first` takes a fresh frame and judges on it; a mark that asks
several frames to agree cannot be named in `reads` (`loop_reads_agreement`), so agreement is no way
to hold it off here. And one from the release's other slice (Workflow #506 S5, register §1.571): a
round judges a mark of `reads` by its text, with the words its dictionary declares; a check the
mark declares to stand for its number (`when_seen`) is judged only by the reading the run's end
gives, not in a round. A mark whose number a check can hide is therefore unknown in a round where
the check would have given it, and the run fails before that round's input, never buying; such a
mark is not to be named in `reads` until the two are joined.

A task without a loop is admitted, run and recorded byte for byte as before; so is a loop without
`reads`, but that `loop_select_fact` now holds every select step of its body, not `first` alone, to
the dispatch's values. Workflow #482 LOOP-EMPTY: so is a loop whose `first` declares no `on_empty`;
one that declares it needs `package` revision 40 ([component-interfaces.md](component-interfaces.md)),
since every Runtime before it refuses it at admission (`loop_select_on_empty`).

## Going again

LINEAR-AGAIN (since 0.12.154; the coordinator's rulings A1 to A7, not the owner's words). On some
lists the entry a path chose may have lapsed since the list was drawn: the press that opens it does
nothing and the list stays (a notice that fades by itself may show over it), or the next page opens
and a later press there sends the screen back to the list. Neither spends anything, and the path
could take if it began again from the list. A step plan may declare that block of its steps:

```json
"again": {"first": "step_02_refresh", "last": "step_04_confirm", "at_most": 3, "settle_ms": 3000}
```

**What it is for** (ruling A6). `again` is only for a round in which nothing happened: reaching
the block's page in a round means that no step of that round took effect. A path that comes back to
its first page after it did something (a purchase that returns to the list) is a loop's ("A bounded
loop"), never this. Before adding it, check P against the frames recorded after each press of the
block: P must pass on none of them. A package whose P cannot be told from a page of its block ends
every run with `contained_task_again_rounds_exhausted`, which does not accumulate toward a pause
("No round took"), so the fault would stay hidden.

**The member** (ruling A1). The entry task of a `linear_steps` package may declare one top-level
`again`. `first` and `last` are operation ids, the block the operations from `first` to `last` in
plan order; the block's page P is `first`'s `from`, written nowhere else. `at_most` is a whole number
from 2 to 10, the rounds a run may make of the block; `settle_ms` a whole number of milliseconds
from 0 to 60000. All four are required. The recorded chain is unchanged: a Lab recording shows one
round that took, and a stopped recording declares this member (ruling A7; `record mark
--again-first`, [lab-recording.md](lab-recording.md), "Going again after stop"), which `record stop`
generates with the default timeout grown for it. Whoever adds it to a package by hand raises the
task's `timeout_ms` too, which a recording sets for one round: by about (`at_most` − 1) × (the
arrival budget of the step that leaves P + `settle_ms`), the time each round that does not take may
use.

**The declaration gate** (`resource_declaration_invalid`, each at its pointer, task schema `0.9`
only, `UnconsumedField` before it; `again: null` is none): an object of `first`, `last`, `at_most`
and `settle_ms` (`UnknownField`, `MissingField`, no object `InvalidType`); `first` and `last`
strings (`InvalidType`); `at_most` from 2 to 10 and `settle_ms` from 0 to 60000 (`InvalidValue`;
no unsigned integer `InvalidType`). An `again` in a task of any other mode is
`contained_task_program_invalid`, detail `again requires linear_steps`.

**Admission** (ruling A5; `contained_task_linear_invalid`, `reason=<reason>`, with `operation=<id>`
when one operation is at fault), in this order:

| Rule | `reason` |
|---|---|
| `first` and `last` name operations of the task, `first` not after `last` | `again_bounds` |
| P, `first`'s resolved `from`, is no `any` and not the target page (operation `first`) | `again_page` |
| `last`'s resolved destination is not P (operation `last`) | `again_last` |
| the block holds no application step, no list reading and no select step that declares `on_empty`; (Workflow #463 SELECT-STAY, `package` 50) nor a select step that stays on its page, on any page of the block ("Select steps"): a round that did not take goes through the block again on a page that still shows the round's choices, where its tap would take one out or choose another, and `last` would confirm them | `again_member` |
| no step of the block is optional, and neither is the step right after `last` (this version) | `again_optional` |
| a step of the block that leaves P declares no retry (`retryable`, `max_attempts`, `retry_interval_ms`): P passing after its press has one meaning | `again_retry` |
| a step of the block that leaves another page declares no `page` transition (its wait would await the intermediate page alone and miss P) | `again_transition` |
| nor does it name P among its confirmation's loading pages (`expect_after.loading.add`) | `again_loading` |
| no resource adjustment names a step of the block but `last`: a round that does not take spends nothing only where no step before `last` commits anything | `again_spend` |
| the task declares no `loop` beside it (this version) | `again_loop` |
| the operations' count plus (`at_most` − 1) times the block's length at most 1000, as a loop's step bound | `again_rounds` |
| `settle_ms` at most 60000 (the declaration gate refuses more first), and (fix round 1) below the task's timeout (`timeout_ms`), as a retry's interval is held to it: a settle that long would end the run with `contained_task_timeout` at its first round not taken | `again_settle` |

A package with `again` is no prerequisite, return-home, entry recovery or startup package, and no
recognition package (the incompatibility word `linear_again`; for a reader the `reader_problem`
`linear_again`). Its most executed steps are the operations' count plus the block's length again for
every round after the first.

**A round that did not take** (ruling A2). A round starts where the cursor reaches `first`.

- A step of the block that leaves another page awaits P as one more candidate of its arrival, after
  its own candidates, judged as its arrival is (on its consensus frames where the package declares
  consensus): P passing ends the round.
- A step of the block that leaves P (the screen is on P anyway once it pressed) awaits its own
  candidates alone. Where they do not pass, one again decision follows at once in the place of the
  closing decision: it waits `step_timeout_ms` for its gate (its candidates, or its intermediate
  page where that was not seen) first and P after it, as a retry decision waits for its gate and its
  own page. P passing ends the round; a gate passing goes on as after a late gate; neither passing
  goes on to the closing decision and its end, as after a retry decision that saw neither page. A
  press step on P has P for its own page and makes none.
- Once `last`'s destination passed the round took; the run goes on, and no step after it awaits
  P.

**After a round that did not take** (ruling A3). The step that saw P is counted and finishes on P;
the frame P passed on is handed to recognition as an arrival's frame is, and confirms no resource
adjustment. With rounds left, the run writes one row of its task diagnostic stream (phase `again`,
the recognition error row without a target, on that frame; no ledger record):
`contained_task_again_round_not_taken`, info, class `none`, with `pack_operation_id` (the step after
which P passed), `page_id` (P), `count` (the round's number, from 1) and `limit_count` (`at_most`).
It then waits `settle_ms` (as a retry's interval is waited, the task's deadline included), then
(fix round 1) awaits P within `step_timeout_ms` as the entry page is awaited, with a loading
allowance of its own: frames of other pages and loading frames are waited through and the shared
interrupt pages are handled as there. It goes on at `first`, whose guard judges the frame P passed
on; P not passing within that time ends the run with `contained_task_page_unknown`, detail
`page=<P>`. The settle is not cut short: a person's stop, or a person's pause whose drain timeout
passed, made during it takes effect at the run's next capture (a tool's hold stops no run). A
shared interrupt page's `max_per_run` counts per run and going again does
not reset it, so one that may show in every round needs a `max_per_run` of at least `at_most`. The
rounds are `at_most` for every run, a policy dispatch's too: a loop's rounds in effect do not
apply.

**No round took** (ruling A4). When round `at_most` does not take either, the run fails with
`contained_task_again_rounds_exhausted` (warning, class `none`), detail `operation=<id>`, values
`pack_operation_id`, `page_id`, `count` and `limit_count` (`at_most` both). It is a failure, not an
ending: nothing changed on the screen, so the readings stand as they were and none is published.
Its class starts no recovery ladder; it does not accumulate toward a pause, is paced as every
failure that repeats and is never rerun at once ([policy-suspension.md](policy-suspension.md),
"Which failures accumulate", "Immediate rerun (R22)"); only a task whose own failure policy pauses
at a first failure (`sensitive`, `escalation_threshold` 1, or `retry_limit` 0 with `pause`) is
paused at the first one, as by every failure that is rerun only.

**What the records show.** Each step of each round is dispatched as any step is, with its own
`step_index`; `executed_steps` counts every one. A step of the block that leaves another page and
fails awaited P too, so the detail of its `page_confirmation_failed` ends with `awaited=`, P last.
A task without `again` is admitted, run and recorded byte for byte as before; one with it needs
`package` revision 45 ([component-interfaces.md](component-interfaces.md)), since every Runtime
before it refuses the member at its declaration gate.

## The maximum

Workflow #506 S4 (since 0.12.108, [v012-register.md](v012-register.md) §1.572; the coordinator's
rulings 1 to 9 in the work order of board #506, not the owner's words). Many purchase dialogs have
a control that sets the quantity to the most that can be bought. For a currency nothing else wants,
all of it is spent in one confirmation; where the evaluation holds part of that currency back, the
same press would spend through the bound. So a press step may press that control, and a run presses
it only where the evaluation said that nothing bounds its spending, or where nobody dispatched it.

**The form.** A third form of a press step's `presses` ("Pressing on one page"),
`{"maximum": true}`: one press of the step's control. Every rule of a press step holds for it: a
click of a kind that presses once, on a step that stays on its page, after a step that leads into
that page from another page, with no retry, refused in a page-graph task (`presses requires
linear_steps`). The member is written only to ask for the maximum. The declaration gate refuses, at
their pointers (`resource_declaration_invalid`):

| Rule | Pointer | Reason |
|---|---|---|
| the object that writes `maximum` writes no other member (`fact_key`, `minus` or another) | `/operations/<i>/presses/<the other member>` | `UnknownField` |
| `maximum` is a Boolean | `/operations/<i>/presses/maximum` | `InvalidType` |
| `maximum` is `true` | `/operations/<i>/presses/maximum` | `InvalidValue` |

Admission takes the step into the plan as a press step of one press; a `false` that reached it past
the gate is `contained_task_linear_invalid`, `reason=presses_maximum operation=<id>`. A press of the
maximum may stand inside a loop's body (`loop_member` refuses only a press step whose count reads a
fact).

**Where it is pressed** (rulings 2 and 3). What the run was told of the bound of its spending is
read once, after its start is recorded and before its first capture, by the loop's own reading
("The rounds in effect": `run_cap` and `spend_bounded` from the run's snapshot, for a policy
dispatch only), and judged by the loop's one rule of the rounds' source, with or without a loop: a
package without one has no rounds but the same source. The maximum is pressed where that source is
`unbounded` (a policy dispatch told `spend_bounded` false and no `run_cap`) or `requested` (a run
without a dispatch: the Lab's `run start`, a standard pack's trial, the offline simulation). Every
other run ends there with `contained_task_spend_unbounded_refused` (class `declaration_error`),
detail `operation=<step>`, values `pack_operation_id` (the package's first step that presses the
maximum) and `rounds_source` (the source found):

| Run | `rounds_source` | The maximum |
|---|---|---|
| a policy dispatch told `run_cap` | `run_cap` | refused |
| a policy dispatch told `spend_bounded` true and no `run_cap` | `one_run` | refused |
| a policy dispatch told neither (a task that does not opt in with `dispatch_parameters`) | `one_run` | refused |
| a policy dispatch told `spend_bounded` false and no `run_cap` | `unbounded` | pressed |
| a run without a dispatch | `requested` | pressed |

Nothing of the package runs, the steps before the press included: the Runtime asks before anything
touches the device, once the run's lease is held and its initial configuration recorded, before a
store's foreground check, a handset's start gate, an entry gate's first capture and every
prerequisite, return-home or navigation layer; the kernel asks again before its own first capture,
beside the key steps' refusal, with the same answer (the dispatch's values are the run's overlay,
which does not change). No effect is intended, so no record calls one indeterminate. A
`run_cap` or `spend_bounded` held and unreadable ends the run at the same place with
`contained_task_designated_effect_cap_unresolved`, naming the step that presses the maximum. A
package without such a step asks nothing and reads nothing.

**Not a layer, not a run the host starts** (fix round 1). The refusal above asks the run's own
package. A package that presses the maximum is therefore no prerequisite, return-home or entry
recovery package and no startup package or ladder rung (the incompatibility word `presses_maximum`,
as `linear_loop` is a loop's): a layer and a run the host starts itself spend nothing, and neither
is a policy dispatch that could be told that nothing bounds its spending. A recognition package
that holds one is not refused at its binding: its fact refresh runs are judged by the table above,
as the run of any package is.

**Why a refusal.** A package that would spend through a bound must not look as if it ran: ending it
quietly, or pressing one unit instead, would report a purchase the package was not written to make
and hide that its rule can never do what it is for. The refusal is a failure of the run, rerun only
([policy-suspension.md](policy-suspension.md), "Which failures accumulate"); `actinglab standard-pack
check` and the workbench warn of the one case the files settle ([standard-pack-schedule.md](standard-pack-schedule.md),
"A maximum press and the opt-in").

**In a loop** (ruling 5) a round that holds the maximum is a round as any other: the rounds in
effect are the loop's ("The rounds in effect"), `at_most` under `unbounded` and `requested`, and
the first round's maximum usually leaves the condition unmet for the second. A run whose source is
`run_cap` or `one_run` is refused before its first round.

**Accounting** (ruling 6) is unchanged: no amount is computed from the press; the pools the task
consumes are read after the run as for any run ([scheduling/README.md](scheduling/README.md)). The
quantity the dialog shows is not read.

**Not here** (ruling 9): adding the step to an existing recording (a tool slice that follows), a
quantity typed as a number, a slider, reading the quantity the dialog then shows.

**Older builds.** Every Runtime before 0.12.108 refuses the member at its declaration gate
(`UnknownField` at `/operations/<i>/presses/maximum`) before `PackageAdmitted`; a pack that writes
it takes `package` 36 ([resource-verify.md](resource-verify.md), "The `package` revision"), and an
installer whose range ends below 36 refuses its bundle at the `package` edge.

A task without the form is admitted, run and recorded byte for byte as before.

## Loading pages

Workflow #407 LOAD-4 (since 0.12.38, [v012-register.md](v012-register.md) §1.262; design
`rd-1031/check-speed/model-loading.md` §5). A pack's loading pages, a step's
`expect_after.loading` and its wait page ([resource-declarations.md](resource-declarations.md),
"Loading pages") act on a linear run's waits under `execution.loading.mode`
([runtime-config.md](runtime-config.md), "The `execution` section") as they act on a page graph's
("Waits on loading pages" there):

- `off`, the default, and `shadow`: every decision is the one before LOAD-4; `shadow` evaluates
  each frame of a wait against its loading pages and records them.
- `on`: each frame of a wait is judged by the page graph's one judgement. The wait's loading pages
  are evaluated by id on the frame its candidates are evaluated on, and they come before every
  candidate: a frame on which one holds is a **transition frame**, whatever candidate passed. The
  pages a step's confirmation adds (`loading.add`, its wait page) are evaluated the same way, since
  a linear wait evaluates no page but its candidates.

A transition frame is no candidate: never the next step's page, an optional page or the skip
target, never the intermediate page (so never proof that the input took effect), and never the
step's own page in a retry decision. It is offered to the shared interrupt pages first; otherwise
it spends the allowance and pauses the wait as a handled interrupt does: its arrival budget `T`, a
skip target's settle and the capture the settle counts from, and an extra round's end. The task
deadline holds.

**The allowance** is one per input. The attempt's intermediate wait, its arrival wait and its retry
decision's waits share it, so a loading screen that outlasts it adds no input; the next attempt
takes a new one. Its pages and limit are the confirmation's (`loading.max_ms`, else the wait page's
`max_ms`, else the pack's). The entry wait has one of its own: the pack's loading pages and
`max_ms`. A transition frame after the allowance is spent ends the wait on it, with no further time
and no extra round, and the failure carries `loading_page_id`, `loading_ms` and `loading_limit_ms`:

| The wait | Failure |
|---|---|
| the entry | `contained_task_linear_entry_unmatched` |
| an attempt's (its intermediate page, the next step's page or the candidates of a run) or its retry decision's | `page_confirmation_failed`, its detail as below (`intermediate_seen=true` after a seen intermediate page); the intermediate page's wait too, which otherwise ends `contained_task_linear_intermediate_unobserved` |
| an application step's | `contained_task_linear_application_unconfirmed` |

An attempt whose wait ended so goes to its retry decision as any failed attempt does, and the
decision ends on its first transition frame. The transitions are recorded as in a page graph
(`contained_task_loading_recorded`, the run's diagnostics). The fresh frame of the step's page
before its input (ACT-2's gap, an observe-only retry) is one observation, not a wait, and evaluates
no loading page.

**A page a step adds is no page its waits await** (Workflow #407 LOAD-4b, since 0.12.38,
[v012-register.md](v012-register.md) §1.265). Under `on` a page the step's `loading.add` names, or
its wait page, is a transition frame on every frame it shows, so a wait that awaits it could never
pass on it: it would spend the allowance and fail. Admission therefore refuses such a page when it is
any page the step's waits await: its `from` (the retry decision), its destination and its `page`
transition's page (LOAD-2), and for the operation before a run of optional operations and the run's
members ("Optional steps") every optional page its input may reach and the run's skip target. The
refusal is LOAD-2's, `contained_task_linear_invalid` with `reason=loading_page` and
`operation=<id>`. A page no wait of the step awaits is admitted, even one another step's waits
await.

## Application steps

Workflow #336 R24 and R25. An operation's one effect may be the `application` effect of
[Application lifecycle](application-lifecycle.md) instead of a click,
`"application": {"action": "launch" | "restart" | "stop"}`, acting on the application the
instance is assigned; the package never names an application. Only the first operation may
start from any screen, the application entry:

```json
"entry_page": "any",
"operations": [{"id": "step_01_app", "from": "any", "to": "home",
  "application": {"action": "restart"},
  "expect_after": {"page_id": "home", "timeout_ms": 90000}, "post_delay_ms": 1000}]
```

**Admission** (`contained_task_linear_invalid`, in addition to the rules above; the existing
operation checks already refuse a `guard` or `unguarded_trusted_coordinate` on an application
effect with `contained_task_operation_invalid`):

| Rule | `reason` |
|---|---|
| an application operation declares none of `retryable`, `max_attempts`, `retry_interval_ms` | `application_retry` |
| `from: "any"` appears only on the first operation | `any_from` |
| a first operation `from: "any"` is an application operation | `any_requires_application` |
| after a `stop`, the next operation, if any, is a `launch` or `restart` | `input_after_application_stop` |
| after the last `launch` or `restart`, some step's page is the main interface (below) | `application_without_home` |

**Main interface.** A page of a linear package is the main interface when its canonical anchor
(the page id without its `<game>/` prefix) is `home`, or is `step_<digits>_home` exactly (for
example `step_03_home`, the page Lab records for `--page home`; `step_03_homepage` is not one).
Only `linear_steps` packages use this predicate (Workflow #336 R25, ruling 5961093808); the
page-graph home entry, the scheduler and the other home checks keep the literal `home`.

The application entry is not resolved to a detector page and is not compared with its
destination; a `page` transition after it only has to differ from its destination. An
application operation may declare a `transition`, checked as for a click. Writing
`expect_after.timeout_ms` on an application operation is recommended: a cold start often
outlasts the control `step_timeout_ms`, which is at most 60000.

**Capability.** The existing check `application_effect_requires_assigned_application`
(`invalid_request`, denied) runs after `RunStarted` and before any capture for linear packages
exactly as for page-graph packages: an instance without an assigned application (a fixture
instance) and the offline simulation refuse a package with an application operation before
any frame.

**Execution** of an application operation dispatched as `step_index` `d`:

1. The run progress becomes `d + 1`, and `StepStarted` names the step's page, or
   `<unrecognized>` for the application entry (the literal the page-graph path writes for an
   unrecognized initial frame).
2. No guard, no effect intent. After the task deadline check, the run's
   application lifecycle path records `application.intent`, then `application.completed`,
   followed by `EffectCompleted`. An `application.failed` ends the step and the task, with no
   `EffectCompleted`.
3. The post-input wait, the intermediate state and the next step's page (or the candidates of
   a run of optional steps after it) follow as for a click.
4. A candidate passes: `StepFinished` names it, and that frame is the next dispatched
   operation's decision frame. Otherwise `StepFinished` names `<unrecognized>` and the task
   fails with `contained_task_linear_application_unconfirmed`.

The application entry captures and recognizes nothing before its effect: the ruling puts no
recognition before it, a failing capture must not block a restart that may repair it, and the
effect clears the committed input frames anyway. The run's first capture is the arrival wait
after the effect. An application step is never retried and has no retry decision: the
decision compares the gate with the step's own page, which an application entry does not
have, and a failed cold start (a slow start, a forced update, a crash) is environmental; the
next dispatch runs the package again as its own run. After a `stop` the assigned application
is not running and no page of it can be reached by an input, so only a
`launch` or `restart` may follow it.

**First frame after a restart.** When an application-entry package runs as the task of its
own run (a startup package, a recovery ladder rung), the run's first capture follows the
restart, so the host's first-capture rule (`application-lifecycle.md`, #316-P4) applies to
that frame: a failure of the instance's capture there fails only the run, nonfatal, after one
ADB baseline probe (#411 A7). A page-graph application package takes its initial frame before
the restart, and the frame after it is not the first, except in such a run: there a page-graph
application entry begins with its effect too (Workflow #390 EXEC-3, `application-lifecycle.md`).

**Severity.** An adb failure of the effect is `application_backend_operation_failed` on the
host's `application.failed` chain. The device error is fatal, so the task's terminal severity
is `fatal`, as for an adb failure of a click. The settlement of a scheduled linear task treats
this code and `input_backend_operation_failed` as recoverable when the run was not poisoned:
it is only run again and never pauses the task (R25-2, `policy-suspension.md`, "Which failures
accumulate"); a poisoning failure, such as an unconfirmed resource close, still pauses it at
the first failure. The terminal and its severity are unchanged.

## External steps

Workflow #501 S3 (since 0.12.165; the owner's ruling that the execution interface of external
projects joins the Runtime, and the coordinator's rulings on it). An operation's one effect may be
an external step: the run lends its instance, for one process that runs once and exits, to an
external runner this machine's configuration names, and goes on by its own recognition afterwards.

```json
{"id": "step_03_run", "from": "step_03", "to": "step_04",
 "external": {"runner": "stage_runner", "max_ms": 600000,
              "args": ["{adb_path}", "{device_address}", "{work_dir}", "{var:stage}", "--fast"]},
 "expect_after": {"page_id": "step_04", "timeout_ms": 30000}}
```

The package names the runner by its identifier alone, never a path or a hash. `args` (optional;
absent or `null`, none) follow the runner's own fixed arguments of the configuration, in their
order. Each element is a literal or exactly one placeholder of a closed set, which the runtime
fills; the kernel reads the spelling and resolves no value:

| Placeholder | Value |
|---|---|
| `{adb_path}` | since 0.12.194 the adb guard, which runs the adb of the instance's binding ("The adb guard" below); before, that adb itself |
| `{device_address}` | the address of the instance's device on that adb |
| `{work_dir}` | the runner's working directory, in the state root's private area |
| `{var:<name>}` | the current value of the variable `<name>`, one the package declares ([package-variables.md](package-variables.md)) |

A literal holds no `{` or `}` (a placeholder is a whole element, never a part of one), and no
element holds `://`. `{pack_file:<path>}` is not built: a package carries any data file and seals
it into its content hash, but admission keeps none of its files' bytes and a ZIP or JSON container
has no file on disk, so nothing could hand the runner a path whose bytes are the admitted ones.

The declaration gate holds the shape: `external` an object of `runner` (a string) and `max_ms` (an
unsigned integer), both required, and `args` (an array of strings); `UnknownField`,
`MissingField` and `InvalidType` otherwise. An external step in a task of any other mode is
`contained_task_operation_invalid`, detail `operation=<id> external requires linear_steps`; as
beside an application step, a `guard` or an `unguarded_trusted_coordinate` beside it is
`contained_task_operation_invalid`. Then these rules (`contained_task_linear_invalid`,
`operation=<id>`), in this order:

| Rule | `reason` |
|---|---|
| `external` is the operation's one effect | `operation_effect` |
| no `retryable`, `max_attempts` or `retry_interval_ms`: the step is never retried in a run | `external_retry` |
| not optional | `external_optional` |
| no `transition` | `external_transition` |
| `runner` of 1 to 32 bytes of lowercase ASCII letters, digits and `_` | `external_runner` |
| `max_ms` from 1 to 1800000 and below the task timeout | `external_max_ms` |
| then each element of `args` in its order: no `://` | `external_url` |
| an element written `{...}` is a placeholder of the table, and a literal holds no `{` or `}` | `external_argument` |
| `{var:<name>}` names a variable the package declares | `external_variable` |
| that variable is a `choice` or an `integer` one (Workflow #501 S4): a `switch` or an `ordered` variable has no one text an argument carries | `external_variable_type` |
| no `{pack_file:...}` (not built) | `external_pack_file` |
| its `from` is a page, never `any` | `any_requires_application` (first step), `any_from` |
| no loop's body and no `again` block holds it | `loop_member`, `again_member` |

Its destination may be its own `from` page, as a list reading's.

**The runner.** After `RunStarted` and before any capture, input or effect intent, a run of a
package with external steps asks the runtime once for each runner they name, in path order,
whether this machine's configuration names it (`ContainedTaskRuntime::external_runner_support`),
as an instance without an assigned application refuses an application step there. Where it does
not, the run ends with `external_runner_unknown`, nothing captured, sent or lent. Workflow #501 S4:
the host answers from the configuration's `external_runners` ([runtime-config.md](runtime-config.md),
"External runners"), and a runner whose program or a file of it does not pass the recheck now
(missing, unreadable, another digest) ends the run there with `external_runner_hash_mismatch`
(its file's place and state); Workflow #501 P2 fix round 1: so does a `proxy` runner on an
instance whose entry declares a handset (`device.kind`, bound or not), with
`external_proxy_backend_unsupported`. External runners R2 (since 0.12.194; the owner's direction of
12-27): `runner` is a kind, and the runner a run may use is the one of that kind attached to the
run's own application ("External runners", *One copy, one application*); one attached to another
application, or to none, is not there for it (`external_runner_unknown`), a direct run's too, and one
whose folder is on the disk another runner's now, or is gone, is `external_runner_hash_mismatch`
(`state` `home_shared`, `home_unresolved`). Fix round 1: while the application is fenced over a
process tree of its runner of that kind that was not confirmed empty ("The host", 5), a run that names
the kind (a direct one: the policy dispatches none there meanwhile) ends `instance_resources_fenced`,
caused by that `external_run_tree_unconfirmed`, and starts nothing; the step asks it again before its
program starts. The host asks the same once the run's start is recorded
and before anything of the run touches the device: before the store's foreground, a handset's start gate, an
entry gate's first capture and every prerequisite, navigation or return-home layer, so such a
package is refused before any layer runs (`PreparedContainedTask::refuse_unready_runners`). The
offline simulation and a fixture name no runner.

**Execution** of an external step dispatched as `step_index` `d`, as an application step's:

1. The run progress becomes `d + 1`, and `StepStarted` names the step's page, which passed on the
   frame the step was handed (the entry's, or the step before it arrived on it).
2. No guard, no effect intent and no input of the kernel's. After the task deadline check the
   runtime runs the runner's one process on the instance (`ContainedTaskRuntime::run_external`,
   given the step's id, the runner, the arguments and `max_ms`) and answers how it ended. A
   process that exited by itself, whatever its code, is followed by `EffectCompleted`; then exit
   code 0 goes on, and another code ends the run with `external_run_exit_nonzero`. Every other
   answer ends the run with its own code and no `EffectCompleted`: the runtime runs no external
   step (`contained_task_linear_external_unsupported`); the runner is not configured
   (`external_runner_unknown`); its program or a file the configuration registers for it is
   missing or hashes otherwise (`external_runner_hash_mismatch`); the instance's backend gives no
   adb path or device address an argument names (`external_run_unsupported_backend`); the process
   did not start (`external_run_spawn_failed`); it started and did not answer the Runtime's
   handshake as its rule says within its time (`external_run_handshake_failed`); it did not exit
   within `max_ms`, and the runtime ended it and every process it started
   (`external_run_timed_out`); (Workflow #501 S4) a filled argument holds `://` or a NUL character,
   or the run holds no `choice` or `integer` value of its variable (`external_run_argument_refused`,
   `index` the argument's place among the step's own, from 0); after its handshake its stream
   broke the line protocol (`external_proxy_protocol_invalid`, its detail adding
   `reason=<word>`); the wait for it or the read of its output failed, its tree ended and confirmed
   empty (`external_run_wait_failed`; Workflow #501 P2: or the write of an answer to a `proxy`
   program that had not exited 2 s after it, `external_run_stage` `write`); (Workflow #501 P2) a
   `proxy` runner on a handset
   (`external_proxy_backend_unsupported`), or a `proxy` program's input on another frame than the
   last one handed to it (`external_proxy_input_frame_stale`); a gate of the run that refused one of
   a `proxy` program's requests ends it with that gate's own failure, as the run's own input meets
   it ("The host", 9). A stop of the run (its deadline, a stop request, a person's
   pause whose drain timed out) ends it by the run's existing stop path, with no code of its own;
   the host's shutdown, which asks no stop of the run, ends it as a halted Runtime answers
   (`runtime_halted`). None of these ends writes a `StepFinished`. Workflow #501 S4 fix round 1: a
   blackout stops no run in flight (no stop reason of this build is one). It is kept by
   admission, which sets the run's deadline before the blackout begins; the step's limit takes the
   time the run has left before that deadline (below, "The host", 3), so an external step keeps to
   it too.
3. After an exit with 0, the post-input wait and the next step's page (or the candidates of a run
   of optional steps after it) follow as after a click. A candidate passes: `StepFinished` names
   it, and that frame is the next step's decision frame. Otherwise `StepFinished` names
   `<unrecognized>` and the run fails with `contained_task_linear_external_unconfirmed`, as an
   application step fails with its own code: no retry decision and no closing decision.

Every end of the step names `operation=<id> runner=<id>` in its detail and `pack_operation_id` and
`external_runner` in its values; an exit with another code than 0 adds `exit_code=<code>` to
both, a run to the limit `timeout_ms` to the values, and a file that does not match the file by
its place and its state (`external_runner_file`, `state`, as the configuration's recheck names
them). `external_runner_unknown` and `external_runner_hash_mismatch` are the contract's shared
codes, which that recheck emits too ([runtime-config.md](runtime-config.md), "External
runners"). A scheduled run's failure identity keeps the
runner and the exit code ([policy-suspension.md](policy-suspension.md), "detail′"), so
`external_run_exit_nonzero` accumulates: it is rerun at once, and the same runner and code again
pause the pair until the package's content changes; two codes are two causes. The kernel writes
the records there are (`StepStarted`, `EffectCompleted`, `StepFinished`); lending the device, the
process, its output and the members its records carry are the host's ("The host" below).

**The host** (Workflow #501 S4; the coordinator's rulings E5 to E8, H2, H3, LD2, LD4 and PR3 to
PR5). This build serves the `lent` form of `device_access` (items 1 to 8) and (Workflow #501 P2)
the `proxy` form (item 9):

1. Only a run on an instance with a physical device lends it; any other answers `Unsupported`.
   The runner, the one of the step's kind attached to the run's application (External runners R2),
   is read from the configuration again and rechecked (its program and files opened for
   reading only, sharing them for reading only, and each digest written compared, then its folder
   resolved and compared with the other runners'), its files held so until its program started. The
   check of the application in front comes next (since 0.12.185 no input has one; this step hands the
   device to a program): the
   instance's foreground must be its assigned application (`application_not_foreground`,
   `application_foreground_unknown`, a read whose child is unconfirmed fencing the instance). That
   read is the Runtime's own adb command, made before the program starts and outside its job, so an
   adb server it starts is never in the program's job.
2. The arguments: the configuration's fixed ones, then the step's, filled. `{adb_path}` (since
   0.12.194 through the guard, "The adb guard" below) and
   `{device_address}` are the adb and the target the instance's own application commands use
   (`external_run_unsupported_backend` where there are none: a pending endpoint, an unbound or an
   iOS handset); `{work_dir}` is `<state root>\private\external-runners\<identifier>`, by the
   identifier of the runner's own entry and not by the kind the step names (External runners R2: two
   copies of one kind never share it), made when it is not there; `{var:<name>}` is the run's value
   of the variable, a `choice`'s text or an `integer` in decimal (admission takes no other kind, the
   most cautious filling: a `switch` or an `ordered` value would need a rule of its own). A filled
   value holding `://` or a NUL character refuses the step (`external_run_argument_refused`).
3. The program starts in a process tree of its own (a job that ends every process in it), with no
   window, its standard input and output the line protocol's channel
   ([external-proxy.md](external-proxy.md)), its standard error collected. Its limit is the least
   of the runner's `max_ms`, the step's and (fix round 1) the time the run has left before its
   deadline less 5 s, the bound the end of a tree takes: the program never runs past the package's
   timeout, and an exit with 0 leaves the run time to go on; a run with less left starts no program
   (`external_run_timed_out`). The Runtime greets it (`hello`: the protocol, a nonce of sixteen
   random bytes made for this step, `lent`, the probe's level) and waits for its `ready` at most
   the runner's `handshake_ms` from its start (fix round 1; 30 s when the configuration leaves it
   out), or its limit when that is shorter: the time an adapter takes to start and load its
   engine, with room. No valid `ready` within it ends the tree and lends nothing
   (`external_run_handshake_failed`, its value `external_handshake_failure` saying how: `no_reply`,
   `nonce_mismatch`, `protocol_mismatch`, `output_before_reply`, `output_ended`, `exited` with its
   `exit_code`, `input_refused`; the first bytes it wrote, up to 256, a `report.text` attachment of
   the run in hexadecimal, this machine's ledger only). A start that failed names where
   (`external_run_spawn_failed`, `external_run_stage` and, where known, `os_error`).
4. Once it answered, the device is lent: the instance's own session is closed under its admission
   guard. A close the kernel could not confirm fences the instance alone and the run ends with the
   fence; any other failed close lends nothing and ends the run with it. Fix round 1 (the
   coordinator's seventh item): only once the close is confirmed does the Runtime write the
   handshake's third step, `begin`; **the program touches the device only after it read it**, a
   rule of the program's side. A program that exits before the `begin` was written, or does not
   take it, failed its handshake (`exited`, `input_refused`). From the program's start to the end
   of its tree the instance is marked lent: a keyless read-only observation of it is refused
   `device_lent_external`, and the monitor's probe of it makes no probe and stays due; a backend
   switch, a self-check, the watch's recognition and a person's emulator control wait for the
   run's key, as before. Fix round 1 (the review's first finding): the run's lease is marked lent
   too, so a client's claim of higher priority waits for the end of the tree as it waits for a
   destructive step (its pre-emption comes at the holder's next safe boundary), and the step's
   stop check also reads that the run's key is still its own: a key handed on or lapsed ends the
   tree at once and the run with the scheduler's refusal of it.
5. After the handshake a `lent` stream carries the probe's `event` and `image` messages alone;
   anything else ends the tree (`external_proxy_protocol_invalid`), nothing more read, and up to 256
   bytes of the stream from the refused frame are kept, in hexadecimal, as a `report.text`
   attachment of the run. The program's exit, its limit and the run's stop (checked at least every
   25 ms) end the whole tree; its job is then read until it holds no process, at most 5 s. A tree
   not confirmed empty fences the instance alone (`instance_resources_fenced` caused by
   `external_run_tree_unconfirmed`, `count` the processes the last count found); every other
   instance goes on, and (fix round 1, the review's second finding) the instance stays marked lent
   until that fence is lifted. External runners R2: for a `proxy` program as for a `lent` one, the
   application's copy of the runner stays in use until then too, so it is neither attached to another
   application nor changed nor removed meanwhile ([runtime-interface.md](runtime-interface.md), "The
   external runners"). After an exit the stream is read at most 2 s more for what the
   program wrote last. A wait or a read that failed names which (`external_run_wait_failed`,
   `external_run_stage` `wait` or `read`, and the system's error).
6. The probe: at level `events` (or `frames`, greeted `events` in this build with one warning
   `external_probe_level_lowered`; no image is kept yet, each one counted and dropped) each event is
   one line of one `report.text` attachment of the step (redaction pending), after a header line
   (schema `actingcommand.runtime.external-probe.v1`, the run's identifiers, the step's index and
   action id, its operation and runner): its `seq`, `received_unix_ms`, `received_step_ms`, the
   sender's `sent_ms`, its `topic`, the run's `last_frame_id`, and its bytes as `raw` (a JSON
   string) when they are UTF-8 and the line fits 1 MiB, else `raw_base64`. Past the runner's
   `probe.max_events` or `probe.max_bytes` nothing more is kept, every message still counted, and
   one warning `external_probe_cap_reached` says so; the step goes on. Fix round 1: an event whose
   frame is whole but whose body is over an event's 256 KiB is not kept and counted as dropped, the
   program going on (only a frame over the frame's own bound is a protocol error); a stream that
   ended inside a message leaves the probe incomplete, that message counted as one event received
   and dropped. At level `off` nothing is kept and no summary written.
7. The device comes back: its `application.foreground` and `task.page` facts are dropped
   (`device_closed`), not its `device.connected`; the next capture opens a new session and must show
   a frame newer than the step's end. Since 0.12.194 the run takes that frame's session for its own
   and reads the display's geometry anew, one more `task.geometry_observed` of phase `initial`;
   before, it refused the new session (`contained_task_geometry_producer_binding_mismatch`), so no
   run went on past a `lent` step. Then the kernel's answer: an exit with 0 goes on to the
   step's arrival, another code fails the step with the code in its identity.
8. The records (ledger revision 14, [ledger-store.md](ledger-store.md)): the step's `StepStarted`
   carries its tag `external` (`runner`, `device_access`); only an external step of the run's own
   package does, every other start keeps its revision-13 bytes. A program that exited by itself
   after its handshake (its tree confirmed empty) leaves its result `external_result` on the step's
   `EffectCompleted`: its exit code, its time, its error output's attachment and whether it was
   cut (at most 256 KiB kept; internal, this machine's ledger only), its handshake's names and
   versions, whether its program's digest was checked, its probe's summary. Every other end (it did
   not start, a failed handshake or protocol, its limit, a stop, a tree not confirmed empty, a file
   that did not pass) writes no `EffectCompleted`; the run's failed or cancelled terminal carries
   the result instead, its exit code and handshake only when there was one. A run without an
   external step writes every record as before, byte for byte.
9. **The `proxy` form** (Workflow #501 P2; the coordinator's work order of 12-16, items 1 to 13;
   [external-proxy.md](external-proxy.md), "How the host serves a `proxy` program"). A runner
   whose `device_access` is `proxy` ([runtime-config.md](runtime-config.md), "External runners")
   is served on an emulator alone: on a handset the step's recheck refuses it before anything
   starts (`external_proxy_backend_unsupported`; fix round 1: the run's question before any of
   its layers already refuses it, by the instance's declared device kind, "The runner" above), and
   a step argument `{adb_path}` or `{device_address}` for it is refused
   (`external_run_argument_refused`, its place). Items 1 to 3 and 5 to 8 hold as for `lent`, but
   nothing is lent: no session is closed, no `begin` is written, the instance and the run's lease
   are not marked lent (a keyless observation of it is not refused, and a client's claim of higher
   priority pre-empts the run at its next input as at any input), and the device does not come
   back: its foreground fact stays (it follows the run's own application effects), and (fix round
   1) its page fact is dropped at the step's end once the run sent an input or did an application's
   action for the program, kept after a step of captures alone. The greeting names the device by an
   id made for the run (sixteen random bytes). Once the program's `ready` is checked the run's
   worker thread serves its requests in the step, one at a time, each through the run's own
   capture, input or application effect after the run's stop, deadline and pause, a fence of the
   instance and the run's key are read: a capture is answered with the device's own frame (the
   run's evidence as every frame of the run), at most one every `capture_interval_ms` (one asked
   sooner waits, the stop and the limit read at least every 25 ms; fix round 1: what the program
   writes meanwhile is taken as it comes, and its next request is held, nothing past it read, so
   at most one frame waits); an input must name the last frame handed and lie within it and is
   sent in the device's pixels, no display map applied (fix round 1: an application's action
   leaves no frame handed until the next capture). A gate that refuses a request ends the step with
   its own failure; fix round 1: one that does not stop the run (the fence) is
   answered `refused`, the run's own stop (a stop, the deadline, a pause, its key) ending the tree
   without an answer. Once the run's stop or the step's limit came nothing more is read or served
   and the tree is ended, so no input follows it. Fix round 1: an answer the program does not take
   ends the serving; its exit within 2 s ends the step as its exit does (its code), else
   `external_run_wait_failed` (`external_run_stage` `write`); a `refused` it does not take changes
   nothing. The records: each `capture.requested` and `application.intent` of the step names it
   (`source_step_action_id`, ledger revision 14), each input intent names it as every step's input
   does, the step's tag names `device_access` `proxy`, and its result adds `proxy`
   `{captures, inputs}`; one warning `external_proxy_request_unsupported` a step counts the
   requests answered `unsupported`.

**The adb guard** (since 0.12.194; the owner's ruling of 12-27: an external program does not touch
adb). Every device of a machine is reached through one adb server, so a program that stops or
restarts it drops every instance's connection. The Runtime therefore never hands an external program
an adb: wherever it did, it hands the guard, `<install root>\tools\actingcommand-adb-guard.exe`, a
program of the Tools that takes adb's command line, runs the instance's own adb for the commands of
a closed list on the one device the step lends, and refuses the rest. That is the value of
`{adb_path}`, and an argument, the configuration's fixed ones included, that is the instance's own
adb, by itself or after a `=`. The guard is no member of the configuration and cannot be turned off.

**It is no sandbox.** A program that brings an adb of its own, or speaks to the adb server's port
itself, does not go through it (since 0.12.198 the adb gate, where there is one, holds it to the lent
device then, "The adb gate" below), and its environment names the real adb, which the guard needs. It
stops what such programs do by themselves when they start, lose their device or end; the check of
the server below finds the rest and prevents none of it. Two limits follow. The computer's side of a
`push` or a `pull` is any path: the program runs as the same user as the Runtime and reads and writes
those files without the guard as well. And a program that starts an adb with an environment of its
own making is out of the guard's reach: another adb than the one it was handed runs unseen, with no
record, and the guard itself, without its variables, refuses everything and records nothing.

- **What runs**, each with `-s` naming the lent device: `shell`, `exec-out`, `push`, `pull`,
  `get-state`, `wait-for-device` (one more command of the list may follow it, as adb takes it),
  `reverse`, and `forward` for a local end no other device holds (the guard reads adb's list of
  forwards first), the port of each `tcp:` end written in decimal digits alone; `forward --list`
  shows the lent device's alone, and `forward --remove` takes away only a forward this step's
  program made and the lent device still holds. Without `-s`: `version`;
  `connect` to the lent device's own address, the value of `{device_address}` letter for letter;
  `devices`, in adb's own form with the heading and the lent device's row alone. What a program
  runs through `shell` or `exec-out` is not looked at. An allowed command keeps its words, its
  standard streams and its exit code.
- **What is refused**: every other subcommand, `kill-server`, `start-server`, `reconnect`,
  `disconnect` (the lent device's too: it is the Runtime's own connection), `install` and one the
  guard does not know among them; `--remove-all`; a `forward` or a `reverse` that names the adb
  server's own port on either side, a removal by that name included (adb keeps the server's listener
  among the forwards, so taking it away stops the server for everyone, and its list does not show
  it), and since 0.12.198 one that names 5037 where the server has another port, which is the adb
  gate's; another device's `-s`, none, and an option by which adb would choose one (`-d`, `-e`, `-t`);
  any other global option, `-H`, `-P` and `-L` unless they spell out the server the Runtime uses.
  Nothing is run, the exit code is 1, and standard error holds one line.
- **No server, no command.** adb's client starts a server where it finds none, and one started under
  the guard ends with it, dropping every device that came back through it. So every command of the
  list but `version`, which asks no server, is refused while nothing listens on the server's port,
  looked up right before it as the host looks it up. A server that ends between that look and the
  command is not seen.
- **A refusal fails nothing** by itself. Once the program's tree ended the host tells each in one
  warning `external_adb_command_refused` for each command and class (`subcommand` adb's word for
  it, else `other`; `adb_refusal` `command_not_allowed`, `option_not_allowed`, `form_not_allowed`,
  `device_not_named`, `device_not_lent` or `server_not_found`; `count`), in the ledger and in the
  daemon's log, never an argument. The guard leaves them in a file of the step's own in the runner's
  working directory (`adb-guard-<nonce>.txt`), beside its notes of the forwards it made, which the
  host reads and removes.
- **The variables.** A `lent` program starts with four besides the user's environment, which the
  guard it starts inherits: `ACTINGCOMMAND_ADB_GUARD_ADB`, `ACTINGCOMMAND_ADB_GUARD_DEVICE`,
  `ACTINGCOMMAND_ADB_GUARD_SERVER_PORT` and `ACTINGCOMMAND_ADB_GUARD_REFUSALS`. Without them, as for a
  program that starts its adb with an environment of its own making, the guard refuses everything. A
  `proxy` program reaches no device and gets none. Since 0.12.195 neither is given any of adb's own
  variables that choose a device or a server or keep a server from ending
  ([runtime-config.md](runtime-config.md), "The `adb_gate` section"), not even one the user's
  environment has; the guard starts the real adb as every adb of the Runtime is started.
- **The adb server** is watched over every step: the process that listens on its port
  (`adb_gate.server_port`, 5037 by default; before 0.12.195 `ANDROID_ADB_SERVER_PORT` of the
  Runtime's environment, else 5037), by its id and creation time,
  right before the program starts and once its tree ended, however it ended. Another process, or
  none, in its place is `external_adb_server_changed` (`replaced_pid` the one before, `pid` the one
  there now), an error in the ledger and in the daemon's log, and the failure of a step that ended by
  an answer of its own, whatever that was; a stop or a fence of the run stays its end. The Runtime
  only says so: it starts no server for it. **It cannot tell who did it.** A server somebody else
  restarted meanwhile (another tool, an adb of another version), one that ended by itself, or one
  another external step running beside it stopped looks the same, and the step fails for it: two
  steps at once both fail for what one of them did.
- **A server that cannot be told.** One that is not found before the start starts no program
  (`external_run_spawn_failed`, `external_run_stage` `adb_server`), and one the system does not name
  after it fails the step (`external_run_wait_failed`, the same stage). Each is a line of the
  daemon's log too, `external_adb_server_unknown` (`adb_port`, `os_error`, the step's operation and
  runner), and so is one at the start of a Runtime whose configuration names a runner, once its
  instances are prepared; at the start nothing is refused for it.
- **Held for a person.** A scheduled run that fails by either (the server changed, or it could not be
  told) pauses its task at this first failure, with no rerun
  ([policy-suspension.md](policy-suspension.md), "A failure that pauses at its first occurrence"):
  another run could drop every connection again, or would meet the same server, and nothing is wrong
  with the task's device.
- **No guard, no external step.** A guard that is not there, or not the file the Tools' manifest
  lists by its SHA-256, refuses every run whose package has an external step where an unknown runner
  is refused, before any layer of it: `external_run_spawn_failed`, `external_run_stage` `adb_guard`,
  `state` `missing`, `sha256_mismatch` or `unreadable`. The failure is a line of the daemon's log
  too, and a scheduled run's task is held for a person at it, as above. A start and `check-config`
  say it too ([runtime-config.md](runtime-config.md), "External runners").

**The adb gate** (since 0.12.198). Where the Runtime keeps one ([runtime-config.md](runtime-config.md),
"The adb gate"; none while `adb_gate.server_port` is 5037), a program of an external step that comes to
adb's own port past the guard, with the protected adb or speaking to the port itself, reaches only
the device the step lends. Since 0.12.203 another adb is refused even inside that job, including a
byte-identical copy at another path. Registering a runner directory alone grants no access.

- **Which programs.** The Runtime starts the step's program in a job with a name the gate knows, and the
  system tells the gate which process is in it: the program and whatever it starts, a process whose
  parent is gone too; none leaves it. Every session of the machine sees the name, which has the user's SID
  in it, so the gate may run in another session than the Runtime; that user alone can open the job, and no
  other account can end what is in it. A program the step has another one start for it (a service, a
  scheduled task, a program that runs already) is not in it and is judged as every other program. What
  the gate cannot stop for others it cannot stop here: a program that reaches a device's own debug port
  without an adb server, or looks for the real server's port, does not come to it. The variables of the
  guard name that port, for the guard alone.
- **A job visible across sessions is required** (since 0.12.203). In every mode, if the Runtime
  cannot create the job or gets only a session-local name, it records `adb_gate_step_untold` with
  `adb_gate_trouble` `job_unnamed` and refuses the step **before starting its program**
  (`external_run_spawn_failed`, `external_run_stage` `job`). Both records name the operation and
  runner and carry the same `os_error` when known. With no gate configured (server port 5037),
  the ordinary process tree is unchanged and needs no such name.
- **What passes** is one table for the guard and the gate (`actingcommand_contract::adb_lent`), and a
  refusal has the guard's word (`adb_refusal`): requests for the lent device by its very name or behind a
  choice of it, its shell, files and ports among them; the server's version; `connect:` to the lent
  device; the lists of devices and of port forwards with the lent device's rows alone; a port forward at
  an end no other device holds, and the removal of one the step's program made through the gate. Refused:
  another device, none, one adb would choose (`transport-any`, by USB, by a number), the lent device's
  restarts (`root`, `tcpip`, `reboot`) and disconnection, `track-devices`, whatever touches the whole
  server, and what the gate does not know. The guard's own list is shorter. A `proxy` program is lent no
  device and gets nothing. The loan, including the filtered lists, is enforced also under `observe`
  and `off`, with `adb_gate.check_device_registration` disabled and for a listed client.
- **How long.** The Runtime tells the gate the job and the device right before the program starts, on a
  line it holds until the program's tree has ended, however it ended, one that could not be confirmed
  empty too. The loan ends with that line, so with the Runtime's process as well, and a gate that was
  started anew knows none; the Runtime tells it again within a second. A job without a loan reaches no
  device meanwhile, not its own either (`external_step_untold`). The next request on an existing
  connection is judged again. A service already handed over runs until either side ends it.
- **A loan the gate has not received.** Once the job has a machine-wide name, a gate that does not
  answer within two seconds or cannot open the job (`job_unseen`) does not prevent startup. The
  Runtime records `adb_gate_step_untold` with the reason, operation and runner, also in the daemon's
  log, and keeps trying to register the loan while the step runs. The adb guard still applies.
- **What was refused** the Runtime records as `adb_gate_program_refused`. A request outside a
  known loan has `adb_gate_refusal` `external_step` and the guard's word, once for each program and
  word while the gate runs. A refusal at entry, such as `other_adb`, has its own reason. The refusal
  itself fails no step.

**Only in the run's own package** (fix rounds 1 and 2, the coordinator's rulings). An external
step lends the instance only in a run of the package a catalog task's dispatch or a direct run
names; a run the Runtime starts for its own ends (a startup run, a ladder rung, an idle rest, a
fact refresh's reading run) and a layer run before a package lend it to no runner. A package with
one is therefore no prerequisite, return-home or entry recovery package ("Prerequisite packages",
"Return-home fallback"), no startup package or ladder rung, and no recognition package (the
incompatibility word `external_step`, as `linear_loop` is a loop's; for a reader the
`reader_problem` `external_step`). The bundle's maintenance check refuses each of its uses so
(`bundle_maintenance_invalid`, `reason=external_step`); `check-config` refuses an instance's
`recognition_package` bound to it, and a fact refresh's dispatch refuses it before any input
(`fact_reader_binding_invalid`, `reader_problem` `external_step`); and a run the host starts of it
(a startup run, on its own or on a ladder rung, a ladder's return-home run of a request's own
recovery package, an idle rest) is refused after its admission and before any lease and any input,
as one with readings is (`contained_task_resource_reading_run_kind_unsupported`,
[resource-readings.md](resource-readings.md), "Run kinds"), a configured return-home package by
its layer check first (`contained_task_prerequisite_incompatible`, `reason=external_step
source=return_home`), and a ladder's application restart then stops no game. An instance's
`startup_package` is a locator nothing opens where it is configured, so that run's refusal is the
first a package bound there meets.

## Prerequisite packages

Workflow #336 R14 and R15. A linear package records its path from its first step; a package
that should also run from elsewhere names, in `control.json`, the package that brings the screen
to that first step:

```json
{"schema_version": "Lab-1y.control.v2", "package_id": "neutral.test.stage_select",
 "execution_mode": "linear_steps", "prerequisite_package_id": "neutral.test.stage_page", "...": "..."}
```

**Declaration.** `prerequisite_package_id` is a string, not empty, at most 256 bytes, with no
control character, other than the package's own `package_id`, and only under `linear_steps` or
(Workflow #373 NAV-3a) `navigable_route`, phased or not; `in_page_guard` and `recognize_only`
declare none. A violation is `contained_task_control_invalid` with detail
`reason=prerequisite_id_invalid`, `reason=prerequisite_self` or
`reason=prerequisite_execution_mode`; an application entry that declares one is
`contained_task_linear_invalid`, `reason=prerequisite_with_application_entry` (the entry
recognizes nothing before its effect, so there is no first step to lead to), and a
`navigable_route` package without an entry page to lead to (no `entry_page`, or `any`) is
`contained_task_control_invalid`, `reason=prerequisite_requires_page_entry`. A `navigable_route`
package that declares one always has its entry checked first: its entry page set, or its entry
page whatever page it is (the page-graph home entry otherwise checks a single entry page only
with stages, or for `home` with `any_of`; a direct run that binds a recovery package to a
package whose entry it does not check is refused, see "Resolution" below). Only a
hand-written `control.json` or `record stop --requires` (`lab-recording.md`) carries the field: `package build`
writes a fixed set of control fields, and `lab run` ignores the field and never runs a
prerequisite package.

**Resolution** (Workflow #373 NAV-3a, M-373 §4.3). The package id names a package of the
standard-pack registry of the dependent package's own game: the `packs[]` of
`<standard_packs.root>/<game>/bundle.json` (`package-reference.md`, "Standard package root"),
each package in the game root's directory its `path` names. The registry is read when the run
is prepared and used for the whole run; a standard pack installed or replaced in place is found
by the next run, with no configuration entry and no restart (a registry that changed since it
was last read is recorded once as `standard_pack_registered`). Nothing else scans a package
directory. The chain is resolved and every package admitted when the run is prepared: before
any lease for a direct (`task-run`) run and for a startup package or a recovery ladder rung,
inside the lease the policy already holds for a scheduled run. A prerequisite package of either
mode may name its own prerequisite package: a page-graph layer leads the chain on as a linear
one does. Layer by layer, in this order:

| Check | `failure_code` |
|---|---|
| the registry has the package id | `contained_task_prerequisite_unbound`, value `registry_problem`: `root_unset` (no `standard_packs.root`), `game_root_missing` (no root of the game), `not_listed` (its `bundle.json` does not list it) |
| the package id is not already in the chain (the dependent package included) | `contained_task_prerequisite_cycle` |
| at most three prerequisite packages besides the dependent package | `contained_task_prerequisite_depth_exceeded` |
| the package is admitted by its path (the loader's code is attached as the related failure, a resource declaration rejection travels with it) | `contained_task_prerequisite_admission_failed` |
| the admitted package's `package_id` is the registry's | `contained_task_prerequisite_mismatch` |
| the package declares no `store_update` (STORE-FG-1, since 0.12.29: a store update package is never a layer), is no `recognize_only` package and declares no stability termination, post-admission OCR, OCR fields, resource readings, resource adjustments (Workflow #384 D2-S3), designated scheduling operation, select step with `on_empty` (Workflow #308 SEL-L4b: its early end on its own page would leave the dependent package short of its entry page), ending page of a `linear_steps` task (Workflow #463 K2, since 0.12.61, "Endings": a run that ends on it ends short of its target page), stage `end_pages` (Workflow #411 B5: an end page ends the run short of its target pages too), a keyed `on_max_runs` or a keyed `on_guard_refused` (Workflow #411 B16 part 1, B22: a keyed end stops the run on the operation's page, short of its target pages); its game, server and resolution are those of the package that names it | `contained_task_prerequisite_incompatible`, detail `reason=<store_update\|recognize_only\|stability_termination\|post_admission_ocr\|resource_readings\|resource_adjustments\|select_on_empty\|linear_endings\|phase_end_pages\|max_runs_end\|guard_refused_end\|designated_operation\|game\|server\|resolution>` |
| the maximum steps of the whole chain and the dependent package add up to at most 1000 | `contained_task_prerequisite_step_limit` |

A package whose step plan holds an external step (Workflow #501 S3 fix round 1, "External steps")
is refused where the table checks the other declarations, `contained_task_prerequisite_incompatible`,
`reason=external_step`: a layer runs to its dependent package's entry and lends the instance to no
runner on the way.

Each refusal is denied (`package_invalid`) with detail `layer=<n> package_id=<id>` (plus
`declared_package_id=<id>` for a mismatch and `reason=<reason>` for an incompatible package; the
step limit's detail is `maximum_executed_steps=<n>`), writes no `task.*` record and has no task terminal, so it never starts the stuck-recovery ladder; a
scheduled run's refusal is recorded with the policy's lease released, as any other preparation
refusal. The admission deadline of a prerequisite package is the run's deadline (for a scheduled
run, the one the run derives from its request and lease). A prerequisite package's
`scheduling_outcome` without a designated operation is allowed and ignored. A request's
`--recovery-package` binding plays no part: it acts only in the home entry of a package whose
entry is checked (no prerequisite chain) and on the stuck-recovery ladder's `return_home` rung,
which a direct run starts only under `recovery_ladder.rules.direct_runs = trigger` (Workflow
#387 D1c B1). A direct run that binds a recovery package neither can use is refused before any
lease with `contained_task_recovery_binding_unused` (`package_id`; detail
`reason=entry_not_checked` or `prerequisite_gate`) (Workflow #411 A22). A
game root the run needs that is broken refuses it with the root's own code
(`standard_pack_root_invalid` or `standard_pack_root_unreadable`), as a preparation refusal.

**Gate.** A package whose chain is not empty runs through the entry gate instead of starting
directly; a package whose prerequisite chain is empty starts as above. Layer `i` is a package `X_i`
(`X_0` the dependent package) and its prerequisite package `X_(i+1)`:

1. **First check, one observation.** `X_i`'s first step's page alone is evaluated. Declared
   consensus uses the shared observation transaction with a deadline fixed at check start,
   bounded by the smaller of `step_timeout_ms` and task timeout (origin `entry_recovery`).
   Its samples and page evaluation carry the same typed evidence and timing as in-task
   recognition. A check without consensus retains its one-frame `home_preflight` evaluation.
   A page-graph `X_i` (Workflow #373 NAV-3a) is checked as its home entry is: its whole entry
   (its entry page, or every page of its entry page set) in the bounded wait of "Page-graph home
   entry wait" below. `EntryRecognition { Initial }` names that
   page (or those pages) and the one that passed, followed by `EntryRecoveryDecision`. When the
   entry passes, the layer is done and `X_(i+1)` does not run.
2. **Prerequisite package.** `EntryRecoveryPackageAdmitted { X_(i+1), role }`, `role`
   `prerequisite` for a declared layer and `return_home` for the return-home layer of "Return-home
   fallback" below (Workflow #373 NAV-3a, M-373 §8.3); when `X_(i+1)` has a
   prerequisite package itself, its own layer runs first. Then `EffectiveConfigurationFacts::
   EntryRecovery { X_(i+1) }` (when the run recorded its initial configuration) and the package
   runs inside the same run: same task, run and lease, its step indices following the steps
   already run, its budget origin `entry_recovery`, its `PackageAdmitted`, `RunStarted` and
   `Finalizing` not written. Its own failure code is carried out unchanged (a page-graph
   package's `contained_task_page_unknown` still starts the ladder). It ends with
   `EntryRecoveryCompleted { X_(i+1), final page, its own executed steps, role }`; its final page
   is not compared with `X_i`'s pages, since page ids of different packages are not comparable.
3. **Recheck, bounded wait.** `X_i`'s entry (its first step's page; a page-graph `X_i`'s whole
   entry, any page of which passes) is evaluated one observation at a time,
   every capture interval of `X_i`, for at most `X_i`'s `step_timeout_ms`, since its markers may
   still be fading in when the prerequisite package reached its own end. Each capture is a
   `CapturePage` boundary and each sleep a `PageRecognitionWait` boundary of the gate's own
   budget (origin `task` for `X_0`, `entry_recovery` above). Declared consensus receives this
   original absolute deadline; no sample or repeated observation starts another budget.
   This applies after every prerequisite/return-home layer. Unsampled evaluation keeps the
   `home_preflight` phase; sampled evaluation uses the shared page/sample records.
   `EntryRecognition { PostRecovery }` follows; when the entry did not pass, the run fails with
   `contained_task_prerequisite_entry_unmatched`, detail `layer=<i> package_id=<X_i>
   required_page=<page>` (`required_pages=<page>,<page>...` for an entry page set), timing
   `page_recognition` / `entry_recognition` with `limit_ms` the step timeout. Workflow #411
   B39 (A part): when the prerequisite package's run ended on a page that exactly one of its
   `scheduling_outcome` mappings lists (its condition `no_designated_effect`, the only one a
   prerequisite package can reach), the failure's outcome also carries that mapping's
   `outcome_key` as `layer_outcome_key`. The run still fails with this code; a mapped layer key
   does not end the run.

Each prerequisite package runs at most once per run. On any failure every prerequisite package
opened and not yet closed gets one `EntryRecoveryFailed` with the failure code and its `role`,
innermost first,
and the gate one `EntryTargetDisposition { FailClosed }`; a recognition failure, an unknown page
or an input backend failure is recorded so even when the run spent its last execution budget,
as the home entry recovery does. The one exception is a capture or recognition error of the
outermost first check, before the gate wrote any fact: it is returned directly, as the existing
home entry preflight returns its first check's error; every later failure, the outermost recheck
included, ends with the one `FailClosed`. When every layer passed,
`EntryTargetDisposition { Started }` is written, then the dependent package's `PackageAdmitted`,
and the package runs with its step indices after the prerequisite packages' steps; on success
`executed_steps` adds the prerequisite packages' steps. The run's scheduling outcome is still
judged on the dependent package's own records (Workflow #411 A23): on its own last dispatched
step's `StepFinished` when it dispatched one, and, when it dispatched none (its entry already
showed its terminal page, or a zero-input fields task), on its last recognition, as for a run
without a gate. A page that a prerequisite, return-home, navigation or interrupt-handler layer's
step finished on is never compared with its terminal pages, and (since 0.12.193) no layer's step
completes its designated effect, whatever its operation is named
([resource-declarations.md](resource-declarations.md), "Whose effects count"). Its own first step
(a page-graph package's entry, which then starts the stage of the page that passed) is awaited
again as above and normally passes at once; a page-graph package's own check records its
`EntryRecognition` alone, the gate having recorded the decision. The host deadline still ends the run with `contained_task_deadline_exceeded` (or
cancelled, paused) from any capture of the gate.

**Ledger.** Only the existing `TaskEntryPreflight` facts and effective configuration records
are written; a run has at most seven effective configuration records (initial, one per
prerequisite package, the return-home package of "Return-home fallback" below included,
capture, input), and one more for each distinct package it runs as a shared interrupt layer
(Workflow #373 NAV-6) or a navigation layer (Workflow #373 NAV-5, an edge's package or a
recovery chain step, M-373 §8.3). Each `EntryRecovery*` fact of a layer carries its `role` (Workflow #373 NAV-3a:
`prerequisite` or `return_home`; a request's own recovery binding carries none), so the ledger
tells the return-home layer from a declared one. The facts are told apart by these rules:

- A `TaskEntryPreflight` fact belongs to the innermost prerequisite package that was opened by
  `EntryRecoveryPackageAdmitted` and not yet closed by `EntryRecoveryCompleted` or
  `EntryRecoveryFailed`; with none open it belongs to the dependent package. An
  `EntryRecognition`'s `required_pages` is that package's first step's page alone, or a
  page-graph package's whole entry.
- The packages of one chain have different package ids, and every entry-recovery fact names
  its layer's package by that id (`package_label`, Workflow #336 PKG-S2); each run
  prerequisite package has its own `EntryRecovery { package_label }` record.
- Every package's step indices are a range of their own, as long as its
  `EntryRecoveryCompleted.executed_steps`.

A replayed direct request is answered from its ledger when its gate's
`EntryRecoveryPackageAdmitted` facts (an interrupt handler's are not the gate's) are at most four
(three declared, one return-home), all different, each with a role the `package_id` of a package
of the standard-pack registry of the request's package's game, read at the replay, and each
without one the `package_id` of the request's recovery binding (that package admitted again,
Workflow #336 PKG-S2); otherwise it is
`contained_task_request_recovery_reused`. Its `PackageAdmitted` must name the `package_id` of
the request's package admitted again (it may have changed in place since); another package is
`contained_task_request_package_reused`.

**Failure codes of the gate.**

| Situation | `failure_code` | Starts the ladder |
|---|---|---|
| After the prerequisite package ran, the first step's page did not pass within `step_timeout_ms` | `contained_task_prerequisite_entry_unmatched` | no |
| The prerequisite package ended without a final page (a safeguard) | `contained_task_prerequisite_final_page_missing` | no |
| The steps run would exceed 1000 (a safeguard; preparation already checks) | `contained_task_prerequisite_step_limit` | no |
| The prerequisite package failed | its own code | as that code does |
| A recognition error of the gate | `contained_task_recognition_failed` | no |
| The vision provider failed or answered invalidly at the gate (Workflow #387 D1c-G) | `contained_task_vision_provider_failed` | no |
| A refusal at preparation (table above) | `contained_task_prerequisite_*` | no |

No `contained_task_prerequisite_*` code starts the stuck-recovery ladder: the prerequisite
package already reached its own end, so the game responds, and a first step that still does not
pass points at a stale marker or a wrong declaration, which a restart does not repair.

**What the gate cannot do.** A first step marked only by templates may pass on a frame dimmed by
an overlay (a notice over the main interface), so the prerequisite package would not run: give
the first step a marker that a dimmed frame does not pass, such as a color in a fixed bright
area. A linear chain end does not accept a start that is already on its target page; a
page-graph chain end succeeds with no step on its target page, so it is the better end of a
chain. A flow whose first page appears only sometimes stays a page-graph package.

## Return-home fallback

Workflow #373 NAV-5 (M-373 §4.4): when the run's game root holds navigation data that lists the
package's entry (`package-reference.md`, "Standard package root", "Navigation"), the run's own
package has no return-home fallback: its gate navigates in its place, and a declared
prerequisite chain that ran without bringing the entry is followed by the navigation instead of
`contained_task_prerequisite_entry_unmatched`. A layer of a chain keeps the fallback below.

Workflow #336 R16. A `linear_steps` package that declares no `prerequisite_package_id` and
whose first step is a page (no application entry) falls back to the return-home package of its
game and server: Workflow #373 NAV-3a (M-373 §4.3), the package the standard-pack registry of
its game names for its server, the `maintenance[]` entry of `bundle.json` whose `uses` holds
`return_home` (`package-reference.md`, "Maintenance declarations"). It is a package
of that registry and is resolved through it as a declared one is. A page-graph layer of a chain
with an entry to check (its entry page set, or its entry page with stages, for `home` with
`any_of`, or when it declares a prerequisite package) falls back the same way; a page-graph
package run as the run's own package keeps its home entry instead ("Ladder and page-graph home
entry" below), which takes the same registry package.

**Resolution.** The return-home package is one more layer at the end of the chain, below the
dependent package when it declares nothing, or below the last declared prerequisite package when
that is a `linear_steps` package that declares nothing. It is looked up by the game and server of
that layer's control and passes the same checks as a declared layer (the table of "Prerequisite
packages"); a refusal has the same code, with `source=return_home` at the end of its detail. A
package with an external step (Workflow #501 S3 fix round 1) is so refused, `reason=external_step
source=return_home`, configured or not, and as a request's own recovery package it is refused
`contained_task_home_recovery_package_incompatible` (below). The
return-home layer is not one of the three declared layers, so a chain has at most four; it falls
back no further, and there is none without a `standard_packs.root`, without a root of the game,
when its bundle names no return-home package for the server, or when that package is already in
the chain. An application entry (`from: "any"`) and a page-graph layer whose entry is not
checked never fall back. The maximum steps of the whole chain, the return-home package included,
still add up to at most 1000. The ledger tells the return-home layer by its `role`
`return_home`.

**Gate.** The return-home layer runs through the gate as a declared layer does: first check,
`EntryRecoveryPackageAdmitted`, its run, recheck, close. The one difference: when the first
step's page still does not pass within `step_timeout_ms` after the return-home package ran, the
run fails with `contained_task_return_home_entry_unmatched`, detail `layer=<i>
package_id=<X_i> required_page=<page> return_home=<return-home package id>`, with the timing of
`contained_task_prerequisite_entry_unmatched`. A package with neither a declared prerequisite
package nor a fallback starts directly, as before, and fails with
`contained_task_linear_entry_unmatched` when the run does not start on its first step.

So the first step of a package that relies on the fallback should be the page where the
return-home package ends (the main interface). A package recorded from another screen declares
a prerequisite package that leads to its first step; otherwise every run from elsewhere fails
with `contained_task_return_home_entry_unmatched`.

| Situation | `failure_code` | Starts the ladder |
|---|---|---|
| After the return-home package ran, the first step's page did not pass within `step_timeout_ms` | `contained_task_return_home_entry_unmatched` | no |
| The return-home package failed | its own code (a page-graph package's `contained_task_page_unknown`, for example) | as that code does |
| The return-home package is refused at preparation | the `contained_task_prerequisite_*` code of the refusal, detail ending in `source=return_home` | no |

The code is kept apart from `contained_task_prerequisite_entry_unmatched` so that a stale
return-home package, maintained with the program, is told from a prerequisite package the
author declared; neither starts the stuck-recovery ladder. A request's recovery binding plays
no part in the resolution. A linear package run by the ladder's return-home rung falls back like
any linear run, and so does a linear startup package.

**Ladder and page-graph home entry (Workflow #336 L2d, R23).** A run whose request binds no
recovery package uses the return-home package of its package's game and server (the registry's,
read when it is needed; Workflow #373 NAV-3a) in two more places. The stuck-recovery ladder's `return_home` rung runs it, with the maximum response
deadline (`contracts/emulator-control.md`, "Stuck-recovery ladder"). The page-graph home entry
admits it where it reported `contained_task_home_recovery_binding_missing` before: only after
the first check did not pass, with the existing failure handling and facts, and it runs as a
prerequisite package does (its `scheduling_outcome` without a designated operation allowed and
ignored, except a `busy` end, below). On both paths the package passes, once admitted, the checks a return-home chain layer
passes (the table of "Prerequisite packages": no `recognize_only`, stability termination,
post-admission OCR, OCR fields, resource readings or designated operation; the game, server and
resolution of the failed or entering package), and it declares no `prerequisite_package_id` of
its own, which neither path runs. Otherwise it is refused before it runs with
`contained_task_prerequisite_incompatible`, detail `package_id=<id> reason=<reason>
source=return_home` (the reasons of that table, or `return_home_declares_prerequisite`), which
starts no ladder: on the rung before any lease, recorded as the rung's failure (`runtime.failed`,
category `recovery_ladder`, the detail as native detail); in the home entry with no
`EntryRecoveryPackageAdmitted`, as `EntryTargetDisposition { FailClosed }` and the
task terminal, the detail on a runtime lifecycle failure record after the terminal as under
"Failure detail" below. A request's own recovery package (`--recovery-package`), which the home
entry runs in place of the registry's, is judged by the same rule (#433 RH-1, since 0.12.39,
[v012-register.md](v012-register.md) §1.269): its `scheduling_outcome` is allowed and ignored
exactly when a return-home layer's is, without a designated operation and without the other
declarations admission accepts only with a `scheduling_outcome` that the table refuses (resource
readings or adjustments, a select step with `on_empty`, a `linear_steps` task's ending pages
(Workflow #463 K2, "Endings"), stage `end_pages`, a keyed `on_max_runs` or `on_guard_refused`); its
other checks are unchanged (no stability termination, post-admission
OCR, OCR fields or `prerequisite_package_id`). Otherwise it is refused before it runs, as before,
with `contained_task_home_recovery_package_incompatible`, with no input and no
`EntryRecoveryPackageAdmitted`, as `EntryTargetDisposition { FailClosed }` and the task terminal.
On both paths the recovery package's `scheduling_outcome` is not mapped or recorded: the run's
scheduling disposition is its own package's alone, and only a `busy` end (below) reads it. The package found at the registry's entry must declare that entry's
`package_id` (`contained_task_prerequisite_mismatch` otherwise, before it runs). In the home entry
its `EntryRecovery*` facts carry `role: return_home`. A game root that is broken when the home
entry needs it closes the entry with the root's own code (`standard_pack_root_invalid` or
`standard_pack_root_unreadable`); on the ladder it is recorded (`runtime.lifecycle_observed`,
phase `standard_pack_read`) and the rung has no package (`no_recovery_package`). In the home entry, a page-graph package's final page must still be a
page of the required entry, while a `linear_steps` package's final page (a Lab page id such as
`<game>/step_03_home`) is not compared, and only the recheck decides. Before that comparison
(#411 B37, slice A35-S4, [v012-register.md](v012-register.md) §1.169), a return-home package of
either mode whose run ended on a page that exactly one of its `scheduling_outcome` mappings of
condition `no_designated_effect` lists, a mapping it marks `busy`
([resource-declarations.md](resource-declarations.md), "Busy outcome mappings"), ends the run
with `contained_task_entry_busy` (warning, ladder class `planned_stop`; `package_id` the
return-home package, `page_id` the page it ended on, `outcome_key` the mapping's key), after its
`EntryRecoveryCompleted`, as `EntryTargetDisposition { FailClosed }` and the task terminal: the
instance shows an activity still in progress, so neither the recheck nor a navigation follows,
and no trigger item of the defaults matches the code, so no ladder starts. A request's own
recovery package that declares such a mapping ends the run so too, its `package_id` in the
outcome (#433 RH-1: before, it could declare no `scheduling_outcome`). A page-graph package whose
declared final pages hold no page of the required entry is refused before it runs, with no input
and no `EntryRecoveryPackageAdmitted`, as `contained_task_home_recovery_terminal_outside_entry`
(Workflow #411 A16); the `linear_steps` package is not compared there either. With a request binding both
places behave exactly as before; with neither, the rung is skipped (`no_recovery_package`) and
the home entry fails with `contained_task_home_recovery_binding_missing`. A page-graph package
whose entry is not the page its game's return-home package ends on declares a prerequisite
package that leads to its entry (Alice 2026-10-19): its run goes through the gate above, the
prerequisite package's own entry falling back to the return-home package (R16), and neither the
home entry recovery nor its final-page checks (A1, Workflow #411 A16) apply to it.

**Page-graph home entry wait (Workflow #371-3).** The host's page-graph home entry check
(`EntryRecognition { Initial }`, and `{ PostRecovery }` after the recovery or return-home
package) no longer looks at one frame. Without target consensus it evaluates the required page
one frame at a time, every capture interval of the package, until the page passes or
`min(step_timeout_ms, task timeout)` is spent; each capture is a `CapturePage` boundary and each
sleep a `PageRecognitionWait` boundary of its own `entry_recovery` budget, and the fact is
written once with the result. The kernel's own ordinary home entry check waits the same way
(`contracts/ocr-fields.md`). A pack with target consensus keeps its single consensus verdict,
and offline simulation keeps the single frame. A run that starts away from home reaches entry
recovery up to that window later.

**Failure detail.** When the package a run executes is a `linear_steps` package, the kernel
detail of its task failure is always the native detail of a runtime lifecycle failure record
(the existing `runtime.failed` with its lifecycle part) written right after the task terminal
and naming it, as an outcome with an extra native detail is recorded; at most 1024 bytes. The
record has the terminal's severity (`warning` for a scheduled run, `error` for a direct run), so
the failure is not counted again at a higher severity. The receipt does not carry it. For example `operation=<id> attempts=<n> after_page=<page>
hit_error_page=<bool>` of `page_confirmation_failed`, or the gate's own details above. A
failure without a detail is recorded by the terminal alone, as before. The gate
carries a prerequisite or return-home package's own failure out as its code, with its detail
only for a recognition failure or an unknown page ("Prerequisite packages" above). A page-graph
package's failure is recorded as before, except a failed step confirmation (Workflow #371-2):
`page_confirmation_failed`, and an operation that decides Fail with no recovery left, which is
`contained_task_error_page_reached` when the page seen after it is a declared error page and
`contained_task_step_unconfirmed` otherwise (both were `contained_task_requires_scheduler`). These
three get the same `runtime.failed` record, with the detail `operation=<id> attempts=<n>
after_page=<page|<unrecognized>> hit_error_page=<bool>`; for the two new codes it is followed,
on a confirmation timeout, by ` confirm_elapsed_ms=<e> confirm_limit_ms=<l>`.
`contained_task_step_unconfirmed` also carries `pack_operation_id`, `page_ids`, `attempts`,
`page_id` (the last frame's page, absent when it matched none) and `artifact_id` (the run's
failure pin) as outcome values, on the terminal and the receipt (#411 A15).
A run that uses up its step budget (`max_steps`, the stability step limit included, which equals
it) ends with `contained_task_step_budget_exhausted` (#411 A28; it was
`contained_task_requires_scheduler`). `contained_task_requires_scheduler` remains for a run the
state machine hands to a successor or pauses when its recovery ran out. None of these codes
starts the stuck-recovery ladder.

Workflow #469 K2 (since 0.12.62; register §1.396): each of these page-graph ends says what the
program saw there, as the outcome value `confirmation_problem` (vocabulary
`confirmation_problem`), never in the detail, so the failure identity and the streak stay as they
are. A failed confirmation (`page_confirmation_failed`, `contained_task_step_unconfirmed`,
`contained_task_error_page_reached`, a wait step's included) is judged from how its wait ended
and the page its last frame matched, compared with the step's destinations and the page it was
dispatched from: `error_page` on a declared error page, `loading_limit` when the loading
allowance ended the wait, `screen_still` when the still limit did, otherwise `nothing_recognised`
when the last frame matched no page (the page graph compares no frames, so a moving and a still
screen are one word), `final_state_unmet` when it matched one of the step's destinations (a frame
the final-state judgement found not to be the step's final state,
[resource-declarations.md](resource-declarations.md), "Final-state targets"; a destination that
is the page the step left included), `input_not_taken` when it matched the step's own page,
`returned_to_own_page` when it did so at the end of an observation window (which opens on a frame
of the destination: the screen came back), and `other_page_shown` when it matched another page of
the package. Only a page that exists solely as a loading copy (a page of the package's loading
set) is outside the page set, so a last frame never names one and `loading_page_shown` is not
given here. A page of the page set that a confirmation adds to its loading pages (`loading.add`)
or declares as its wait page is in that set and is judged by the rules above, so as another page
it gives `other_page_shown`, as in a linear step ("What the program saw"); under `on` its frames
are transition frames, and a wait that ends on them ends with `loading_limit`. A run that stands
on an error page no operation leaves gets `error_page_no_exit`. A wait step whose `max_ms` runs
out on its own page gets `wait_max_reached`. `contained_task_requires_scheduler` names the
failure whose decision asked for the recovery, the one its terminal holds, as `failure_code`, and
that failure's `confirmation_problem` when it was a confirmation's. Of these four codes'
page-graph ends, one still carries no `confirmation_problem`: `contained_task_requires_scheduler`
after a refusal before the input (a guard's or an input recheck's) that asked for the recovery,
whose `failure_code` names that refusal; every other end carries a word. A guard's refusal
(`contained_task_guard_refused`, in either execution mode) says why as
`guard_problem` (vocabulary `guard_problem`): `page_mismatch` when the frame's page is not the
guard's page, a later attempt's frame on another page included; `target_not_passed` when the
guard's target was evaluated on its page and did not pass, with `failure_code` the target's
registered reason when it has one (the detail's `cause=` token); `page_moved` when a
trusted-coordinate step's frame after its action gap shows another page than the one it was
dispatched from. A `fresh_frame` recheck's refusal is the guard's own and carries its word.

## Failure codes

| Situation | `failure_code` | Timing (existing values) |
|---|---|---|
| The first step's page does not pass within `step_timeout_ms`, or (LOAD-4) the entry wait ended on its loading allowance, with the loading values ("Loading pages") | `contained_task_linear_entry_unmatched` | `page_recognition` / `entry_recognition` |
| The intermediate page is not seen within its timeout, with no attempt left | `contained_task_linear_intermediate_unobserved` | `postcondition` / `postcondition` |
| The next step's page does not pass in its budget (with no attempt left), the retry decision sees neither page, the next step's page does not follow a seen intermediate page, or no candidate passes within `S + T` after a seen skip target, each after the closing decision ("Retries") except where it finds a screen the package never recorded (the next row); or (LOAD-4) one of these waits, or the intermediate page's, ended on the attempt's loading allowance, with the loading values ("Loading pages") | `page_confirmation_failed`, detail `transition=none\|page\|window ...` (`intermediate_seen=true` after a seen intermediate page); Workflow #469 K1 (since 0.12.62): value `confirmation_problem`, what the program saw ("What the program saw", below) | `postcondition` / `postcondition`, `limit_ms` the spent budget |
| Workflow #463 U1 (since 0.12.60): in a task's own run, outside a restart segment, the closing decision after one of the ends of the row above finds a screen the package never recorded (below); Workflow #463 U1b (since 0.12.63): in a direct run, a Lab run, and a scheduled run whose pair is in the break-in of its package's content | `contained_task_linear_unrecorded_screen`, the detail `page_confirmation_failed` gives that end, values `pack_operation_id`, `page_ids`, `attempts`, (Workflow #469 K1, since 0.12.62) `confirmation_problem` `unrecorded_screen`, always, and (from the host) `artifact_id` | `postcondition` / `postcondition`, the timing `page_confirmation_failed` gives that end (after a retry decision `limit_ms` the step timeout) |
| Workflow #463 U1b (since 0.12.63): the same verdict in a scheduled run whose pair is past that break-in (below) | `page_confirmation_failed` as the first row gives that end, its detail and timing, value `confirmation_problem` `unrecorded_screen` (Workflow #469 K1), and (from the host) `artifact_id` | as the first row |
| After an application step, the intermediate page is not seen, the next step's page does not pass in its budget, or it does not follow a seen intermediate page; or (LOAD-4) its wait ended on its loading allowance, with the loading values | `contained_task_linear_application_unconfirmed`, detail `operation=<id> application=<action> attempts=1 transition=none\|page\|window ... intermediate_seen=<bool>` | `postcondition` / `postcondition`, `limit_ms` the spent budget |
| An instance without an assigned application, including the offline simulation | `application_effect_requires_assigned_application` (`invalid_request`, denied), before any capture | none |
| Workflow #463 KP-1 (since 0.12.69): the instance's input does not send a key step's key, as its capability table declares ("Key steps") | `contained_task_linear_key_unsupported` (class `declaration_error`), detail `operation=<id>`, value `pack_operation_id`, the package's first key step, after `RunStarted` and before any capture, input or effect intent | none |
| Workflow #477 LR-1 (since 0.12.79): a press step's count, a key's value (the run cap or a variable), cannot be read, a run without a dispatch's `run_cap` included ("Pressing on one page") | `contained_task_designated_effect_cap_unresolved` (class `declaration_error`, the page graph's code of an unresolved cap), values `pack_operation_id`, `fact_key` and `unknown_reason`, or `count` and `limit_count`, after `RunStarted` and before any capture, input or effect intent | none |
| Workflow #477 LR-1: a press step's page does not come after one of its presses | as the rows above give a click step's last attempt (`page_confirmation_failed`, or `contained_task_linear_unrecorded_screen`), detail `operation=<id> attempts=<k> ...`, (fix round 1) `<k>` the presses made | as there |
| Workflow #477 LR-1 fix round 1: with a step gap, the fresh frame before a press shows no page of the step | `contained_task_page_unknown`, before that press | none |
| Workflow #506 S1 (since 0.12.106): a loop's `run_cap` or `spend_bounded` held in the snapshot and unreadable ("A bounded loop", "The rounds in effect") | `contained_task_designated_effect_cap_unresolved`, `pack_operation_id` the loop's `first`, after `RunStarted` and before any capture, input or effect intent | none |
| Workflow #506 S1: a round's `continue` that its frame did not decide ("A bounded loop", "A round") | `contained_task_loop_condition_unresolved` (class `none`), detail `operation=<first>`, values `pack_operation_id`, `page_id`, `count`, `limit_count`, `rounds_source` and, where known, `failure_code`, before the round's first input | none |
| Workflow #506 S4 (since 0.12.108): a press of a dialog's maximum in a run whose rounds' source is neither `unbounded` nor `requested` ("The maximum") | `contained_task_spend_unbounded_refused` (class `declaration_error`), detail `operation=<step>`, values `pack_operation_id` (the package's first such step) and `rounds_source` (the source found), after the run's start is recorded and before any capture, input or effect intent | none |
| Workflow #506 S4: a policy dispatch's `run_cap` or `spend_bounded` held in the snapshot and unreadable, in a package with a press of the maximum ("The maximum") | `contained_task_designated_effect_cap_unresolved`, `pack_operation_id` the step that presses the maximum, at the same place | none |
| LINEAR-AGAIN (since 0.12.154): every round of `again`'s block came back to the block's page ("Going again") | `contained_task_again_rounds_exhausted` (warning, class `none`), detail `operation=<id>`, values `pack_operation_id` (the step after which the page passed in the last round), `page_id`, `count` and `limit_count` (`at_most` both) | none |
| LINEAR-AGAIN: after a round that did not take and its settle, the block's page does not pass within `step_timeout_ms` ("Going again"; fix round 1: awaited as the entry page is) | `contained_task_page_unknown`, detail `page=<P>` (with the loading values where the wait ended on its loading allowance), before the block's first step | none |
| Workflow #501 S3 (since 0.12.165): this machine's configuration names no runner a package's external step names, or (External runners R2) none of that kind attached to the run's application ("External steps") | `external_runner_unknown` (class `declaration_error`), detail `operation=<id> runner=<id>`, values `pack_operation_id` and `external_runner`, after `RunStarted` and before any capture, input or effect intent | none |
| Workflow #501 S3: an external step's process exited by itself with another code than 0 | `external_run_exit_nonzero` (class `pack_logic_mismatch`), detail `operation=<id> runner=<id> exit_code=<code>`, values `pack_operation_id`, `external_runner` and `exit_code`, after its `EffectCompleted` | none |
| Workflow #501 S3: an external step ended without its process's own exit: no external step run, the runner unknown, a program or file missing or hashing otherwise, no adb path or address, no start, no handshake, its `max_ms` reached | `contained_task_linear_external_unsupported`, `external_runner_unknown`, `external_runner_hash_mismatch`, `external_run_unsupported_backend` (class `declaration_error`), `external_run_spawn_failed`, `external_run_handshake_failed`, `external_run_timed_out` (class `environment_fault`, the last with `timeout_ms`), detail `operation=<id> runner=<id>`, `external_runner_hash_mismatch` with `external_runner_file` and `state`, no `EffectCompleted` | none |
| Workflow #501 S4: an external step's filled argument refused, its stream broken after the handshake, or the wait for its process failed; a file of its runner that does not pass the recheck now, asked before any layer of the run | `external_run_argument_refused` (class `declaration_error`, with `index`), `external_proxy_protocol_invalid` (class `declaration_error`, detail adding `reason=<word>`), `external_run_wait_failed` (class `environment_fault`), detail `operation=<id> runner=<id>`; `external_runner_hash_mismatch` before the first frame; no `EffectCompleted` | none |
| Workflow #501 S4: an external step's process tree not confirmed empty once ended | `instance_resources_fenced` caused by `external_run_tree_unconfirmed` (class `environment_fault`, values `pack_operation_id`, `external_runner`): the instance alone fenced; no `EffectCompleted` | none |
| Workflow #501 P2: a `proxy` runner on a handset (fix round 1: before the first frame, as "The runner" asks), or a `proxy` program's input on another frame than the last one handed ("External steps", "The host", 9) | `external_proxy_backend_unsupported`, `external_proxy_input_frame_stale` (each class `declaration_error`, values `pack_operation_id`, `external_runner`), detail `operation=<id> runner=<id>`; no `EffectCompleted` | none |
| Since 0.12.194: the adb guard is not ready ("External steps", "The adb guard") | `external_run_spawn_failed`, values `external_run_stage` `adb_guard` and `state` beside the step's, before the first frame, as "The runner" asks; a scheduled run's task is paused at once | none |
| Since 0.12.194: the machine's adb server is not the same process once an external step ended | `external_adb_server_changed` (class `none`, values `pack_operation_id`, `external_runner`, `replaced_pid`, `pid` where there is one); no `EffectCompleted`, the program's result on the run's terminal; a scheduled run's task is paused at once | none |
| Since 0.12.194: the machine's adb server is not found right before an external step's program starts, or the system does not name it before or after ("External steps", "The adb guard") | `external_run_spawn_failed` or `external_run_wait_failed`, values `external_run_stage` `adb_server` and `os_error` where there is one; a scheduled run's task is paused at once | none |
| Workflow #501 S3: after an external step's exit with 0, the next step's page does not pass in its budget | `contained_task_linear_external_unconfirmed` (class `pack_logic_mismatch`), detail `operation=<id> runner=<id> attempts=1 transition=none intermediate_seen=false` (with `awaited=` as below), values `pack_operation_id` and `external_runner`, and the loading values where its wait ended on its allowance | `postcondition` / `postcondition`, `limit_ms` the spent budget |
| The adb command of an application effect fails | `application_backend_operation_failed` | none |
| A guard refusal | `contained_task_guard_refused`, its outcome naming `page_id` (the page of the frame the guard judged on) and `artifact_id` (that frame, the run's `GuardRejection` pin) on the terminal and the receipt (#411 A30), and (Workflow #469 K2) why, `guard_problem` `page_mismatch` or `target_not_passed` with the target's reason as `failure_code` (above) | none |
| A select step's attempt fails (Workflow #463 K1, "Select steps") | the select step's codes ([selection-graph.md](selection-graph.md), "Execution", "Record per path"), with their own ladder classes | as there |
| A declared input recheck that did not hold before the step timeout (Workflow #411 B12) | `contained_task_input_stability_unconfirmed` (`stable_frames`) or `contained_task_input_still_unconfirmed` (`still_frames`), with `pack_operation_id` and `timeout_ms` | none |
| The task deadline | `contained_task_timeout` | `task` / the stage it expired in |
| A recognition error | `contained_task_recognition_failed` | none |
| The vision provider failed or answered invalidly (Workflow #387 D1c-G), at a page evaluation or (#469 D4b, since 0.12.63) at a guard's target | `contained_task_vision_provider_failed` | none |
| A frame the display adapter cannot map: no pure scale of the package without a declaration, a translation or a cropped frame (until Workflow #392 DA-2b), a frame smaller than the package or in its other orientation (`contracts/display-adapter.md` section 8) | `display_map_unresolved` with its `display_problem` | none |
| A package outside the admission rules | `contained_task_linear_invalid` (admission) | none |
| The prerequisite gate ("Prerequisite packages" above) | `contained_task_prerequisite_*` | `page_recognition` / `entry_recognition` for `contained_task_prerequisite_entry_unmatched` |
| The return-home package ran and the first step's page did not pass ("Return-home fallback" above) | `contained_task_return_home_entry_unmatched` | `page_recognition` / `entry_recognition` |

When the operation awaited more than one candidate (a run of optional steps, or (Workflow #463
K2) the ending pages and the target page, "Endings"), the detail of
`page_confirmation_failed` and `contained_task_linear_application_unconfirmed` ends with
` awaited=<the candidates' detector page ids, comma-separated>`, followed by
` skip_target_seen=true` when the skip target had passed; with one candidate the detail is
unchanged. Neither key is part of a detail whitelist. An optional step adds no runtime failure
code; its admission refusals are new `reason` values of `contained_task_linear_invalid`. A
known limit: one cause can fail at the operation before a run on a day without a popup and at
the optional step just run on a day with one, so the last `StepStarted` operation and the
detail's `operation=` differ between such runs, and a rule that keys repeated failures by
operation counts them apart; this favours rerunning and hides no failure.

**A screen the package never recorded** (Workflow #463 U1, since 0.12.60; the owner's ruling on
board #463: the Runtime, not the package, names a screen it does not know, and only that task
stops; fix round 2, the coordinator's rulings on board #463: the code means that the screen
stood still and nothing the package declares was on it). Only the closing decision ("Retries")
names such a screen; a retry decision raises nothing itself. It ends the run with
`contained_task_linear_unrecorded_screen` in place of `page_confirmation_failed` when all of
these hold, and otherwise leaves the end the failed wait gave, code, detail and timing:

- the run is a task's own run (a scheduled run, a direct run or a Lab run of the package; not a
  prerequisite, return-home, navigation or interrupt layer, nor a run the host starts itself, a
  startup package or a ladder rung, even one that goes through an entry check or a prerequisite
  gate as an ordinary run does), it is not in a restart segment (it made no `launch` or
  `restart` step whose segment no step has closed by arriving on the main interface, R25-1), and
  its time left is at least twice the decision's bound, its budget's end read ("Retries");
- the failed wait did not await the intermediate page (a page that flashed past leaves the screen
  on the next page, which the package knows) and did not end on the attempt's loading allowance;
  the package declares no sample consensus (its observation gives one verdict for all its sampled
  frames, none of a frame by itself, so no such package can be judged frame by frame);
- on no frame of the decision, from its first to its bound's end, did one of its pages (the pages
  the failed wait awaited, then the step's own page) pass, by itself; no frame was a transition
  frame (LOAD-4, under `on`); and no frame showed a shared interrupt page the package does not
  declare itself (recognised as an offer recognises it, never handled or pressed). A screen a
  shared interrupt page takes is no screen the package never recorded: in the waits before the
  closing decision such a page is offered and handled, and (Workflow #463 INT-1, since 0.12.73) one
  whose `interrupts.json` entry names no handler ends the run in the waits and in this decision
  alike, nothing pressed, with the code its `result` gives ([package-reference.md](package-reference.md),
  "An entry without handlers": `environment_reset` ends it with `contained_task_environment_reset`,
  rerun only, not with this code). In this decision the Runtime answers the kernel's recognition
  (`ContainedTaskRuntime::shared_interrupt_shown`) on a frame whose one such page is shown with
  that end of the run (`SharedInterruptShown::Ended`, the end an offer of the frame gives, for
  `application_update_required` the instance's fact recorded first), and the kernel's
  `linear_closing_decision` carries it out as it is: the run ends there, with no verdict and never
  as `check_failed`; an error of that recognition stays `check_failed`, and a page whose entry names
  a handler, or two or more pages on one frame, stay `interrupt_shown`;
- the decision's last two captures, in capture order, and its first and its last frame are
  unchanged by the Runtime's one frame-change measure ([color-digest.md](color-digest.md), "Frame
  change": the whole frame at the default threshold, as a wait compares its frames, #411 A43b);
- on its last frame, the frame the run pins, no other page the package declares passes (another
  step's page, an intermediate page, a skip target, a loading page), in one scene evaluation of
  that frame that captures and records nothing; an error of that evaluation counts as such a
  page.

The run makes no further input. Its detail is the one `page_confirmation_failed` gives the same
end (`operation`, `attempts`, `after_page=<unrecognized>`, `hit_error_page=false`,
`transition=`, `intermediate_seen=true` after a seen intermediate page, `awaited=`), so the
failure identity's detail′ keeps its fragments; its values name the operation
(`pack_operation_id`), the pages the closing decision awaited (`page_ids`, the pages the failed
wait awaited first and the step's own page last) and the attempts, and the host adds
`artifact_id`, the frame of the run's `Failure` pin, which is the closing decision's last frame,
on the terminal and the receipt (as #411 A15 does for an unconfirmed page-graph step). That frame
is the error point's frame of the run's failed terminal, so frame retention keeps it in the state
root's `kept` folder of that error, under the code's name, until a person deletes it
([ledger-store.md](ledger-store.md), "Frame classes"). The code's ladder class is
`pack_logic_mismatch` (the owner's ruling on board #463: the ladder starts at once), so it starts
the stuck-recovery ladder through `pack_logic`, as `page_confirmation_failed` does. A scheduled
run that ends with it pauses its pair (catalog task, instance) at once
([policy-suspension.md](policy-suspension.md), "A failure that pauses at its first occurrence"); a
direct run pauses nothing. Page-graph packages are unchanged.

**Only during a package's break-in** (Workflow #463 U1b, since 0.12.63). The runtime tells the run
at its start which code this verdict ends with. A scheduled run whose pair is past the break-in of
the content of its package (`scheduling.suspension.break_in_runs` runs of that content settled as
a success or a failure and `scheduling.suspension.break_in_ms` passed since the first of them;
[policy-suspension.md](policy-suspension.md), "A failure that pauses at its first occurrence")
ends instead with `page_confirmation_failed`, exactly as the failed wait's end gives it (the detail
above, the timing), with the word `confirmation_problem` `unrecorded_screen` ("What the program
saw", below) and without the dedicated code's `pack_operation_id`, `page_ids` and `attempts`, and
the host names the same frame of the run's `Failure` pin as `artifact_id`: the frame is named by
the closing decision's verdict, not by the code. That failure is settled as every
`page_confirmation_failed` is: no pause at its first occurrence. Every other run raises this code as above: a scheduled run in its break-in, a direct
run and a Lab run. The closing decision, its conditions and its observation are the same in every
run; only the code it ends with differs. Every other end keeps its code: an
application step, the entry, a guard refusal, an input recheck and every gate code.

Known limits. A static screen that lasts longer than the failed wait and the closing decision's
bound together and is no page the package declares, a loading page included, is taken for a
screen the package never recorded, though it may be a slow screen nobody declared (a
"connecting" overlay, a loading screen): its cure is to declare it in the package (a page, a
loading page or an optional step). Under `off` and `shadow` no frame is a transition frame, so a
declared loading page counts only on the pinned frame, through the evaluation of the package's
other pages. The kernel sees only the restart segments its own steps open (a `launch` or
`restart` step of the package), not a restart inside a shared interrupt handler, so a screen never
recorded after such a restart can end with this code where R25-1 would count the run in a
restart segment. A screen that changes with a period equal to the decision's capture interval can
look still to it; both results are failures of the run, and they differ only in the code and the
pause.

**What the program saw** (Workflow #469 K1, since 0.12.62; the owner's option A on board #469).
Every end of the two rows `page_confirmation_failed` and `contained_task_linear_unrecorded_screen`
above carries the value `confirmation_problem`, a word of the closed vocabulary of that name: what
the program saw where the step's confirmation ended. It stands in the outcome's values (the run's
terminal, its receipt, a scheduled run's policy record) and never in the detail: the code, the
detail, the timing and every other value of each end are the ones it had, so the failure identity,
the streak and the frame rules are unchanged, and for one code the program does the same next
whichever word it carries. Where the closing decision ("Retries") is made, the word is its verdict:

| The closing decision | `confirmation_problem` |
|---|---|
| the task's deadline cut it | `deadline_reached` |
| the step's own page passed on one of its frames, and the program had seen no other page since the input | `input_not_taken` |
| the step's own page passed on one of its frames, after the program had seen another page since the input | `returned_to_own_page` |
| a page the failed wait awaited passed on one of its frames | `awaited_page_late` |
| one of its frames was a transition frame (LOAD-4, under `on`) | `transition_shown` |
| one of its frames showed a shared interrupt page (Workflow #463 INT-1: one whose entry names a handler, or two or more at once; a frame whose one page is an entry's that names no handler ends the run with that entry's code instead, carrying no word, "A screen the package never recorded" above) | `interrupt_shown` |
| at its bound, its last two captures or its first and last frame differ | `screen_moving` |
| at its bound, on its still last frame, a declared loading page passes, alone or beside another page | `loading_page_shown` |
| at its bound, on its still last frame, another page of the package passes | `other_page_shown` |
| its own capture, recognition or evaluation failed, the evaluation of the package's other pages on its last frame included | `check_failed` |
| every rule above held: a screen the package never recorded | `unrecorded_screen`, the run ending with `contained_task_linear_unrecorded_screen`, which always carries this word (Workflow #463 U1b, since 0.12.63: a scheduled run past its package's break-in ends with `page_confirmation_failed` and the same word, "Only during a package's break-in" above) |

What tells `input_not_taken` and `returned_to_own_page` apart is what the program had already
recorded at that end, never a further look at the screen: the failed wait passed the step's
intermediate page (its detail's `intermediate_seen=true`) or a run's skip target, or the retry
decision passed the late gate before the continued wait. Then the input took and the screen came
back to the page it was sent from (`returned_to_own_page`); without any of them the program had
seen no other page since the input (`input_not_taken`), which is always so after a retry decision
that saw neither page.

Where it is not made, the word is that of the first of these that holds: the failed wait, or the
retry decision, ended on the attempt's loading allowance (`loading_limit`, beside the loading
values, which codes mode drops); a retry decision saw neither page (`neither_page`, whatever else
kept the closing decision from being made, a missed intermediate page included); the run is not a
task's own run (`unjudged_layer_run`); it is inside a restart segment (`unjudged_restart_segment`);
the package declares sample consensus (`unjudged_consensus`); the step is an application entry
(`unjudged_application_entry`, which no run reaches: admission refuses a click or a select step
from any screen, and an application step ends with `contained_task_linear_application_unconfirmed`
before any closing decision); the run has less than twice the step timeout left
(`unjudged_time_short`). An intermediate page missed with no attempt left ends with
`contained_task_linear_intermediate_unobserved`, which carries no word. A layer's failure leaves its
gate as its code alone, as every value of it did before. The value is optional in the catalog.

The new codes are strings; none of them starts the stuck-recovery ladder, except
`contained_task_linear_unrecorded_screen` (class `pack_logic_mismatch`, above). A select step's
codes (Workflow #463 K1) are the page graph's and keep their catalog classes: those of class
`pack_logic_mismatch` (for example `selection_page_changed` and `selection_result_blocked`) start
the ladder as in a page-graph task, the others (for example `selection_not_selected`) do not.

A scheduled linear task records its failure as a failure identity built from these codes, the
step and the detail; which of them can pause the task, the immediate rerun and the lift by a
package update are in `policy-suspension.md`.

## Ledger

A linear run writes only existing records with existing fields and enum values: no event
type, payload field or enum value (`ResourceDeclarationReason`,
`TaskTimingStage`, `TaskTimingScope`, `TaskTimingBoundary`) is added for it. Since Workflow #463
CH-1 (Runtime 0.12.71, ledger revision 9, [v012-register.md](v012-register.md) §1.455) the
admission record of every run, a linear run's included, carries the optional members
`content_hash` and `variables` (the table below), which a build that declares `ledger` [3, 8]
refuses; a ledger written by a linear run is read by every build from that revision on.

| When | Existing record | Values |
|---|---|---|
| Admission | `PackageAdmitted` | the package's `package_id` (`package_label`) and entry task (Workflow #336 PKG-S2: no package digest); since Workflow #463 CH-1 (ledger revision 9) also the content hash its admission measured on the bytes it read (`content_hash`, recorded only, compared with nothing) and the values handed to the run (`variables`, [package-variables.md](package-variables.md), "The run's admission record") |
| Each capture | the capture records and their evidence | unchanged |
| Each recognition | `RecognitionStarted`, `RecognitionCompleted` | `candidate_pages` the detector page ids awaited: one or two, or the candidates of a run of optional steps (its optional pages in path order, the skip target last), at the path's end with the ending pages before the target page (Workflow #463 K2), with the retry decision's own page after them; `matched_page` the passing one, or none (the targets of a frame without a passing page are those of the first candidate, as before) |
| Step start | `StepStarted` | `step_index` the dispatch index `d`, the operation id, `from_page` the step's detector page id (`<unrecognized>` for the application entry), no phase |
| Skipped optional step | none | a skip shows as the preceding `StepFinished` naming the skip target instead of its declared destination, and as no `StepStarted` of that operation in the run |
| Input | `EffectIntent`, `EffectCompleted` | unchanged; (Workflow #477 LR-1) a press step writes one pair per press, all of its one `step_index`, and none for a count of 0 ("Pressing on one page", "What the records show") |
| Select step (Workflow #463 K1) | `task.selection_evaluated`, then its tap's `EffectIntent` and `EffectCompleted`, or none of them after an empty decision | its one decision record, as on the page graph ([selection-graph.md](selection-graph.md), "Record per path"); EMPTY-CONFIRM: a single-frame end confirmed on a further frame, a frame it took up, and the frame that then fails `selection_decision_mismatch`, add one record each, so such a step holds up to three ("Confirming a one-frame end" there); the frames of its wait for still slots are captures only, with no recognition records |
| Key step (Workflow #463 KP-1) | `EffectIntent`, `EffectCompleted` | the intent's action `Key`, its key written `[redacted]` as every key input's is, with no sampling; a run refused `contained_task_linear_key_unsupported` writes no `StepStarted` and none of them ("Key steps") |
| Application effect | `application.intent`, then `application.completed` followed by `EffectCompleted`, or `application.failed`, which ends the step and the task with no `EffectCompleted` (the `application.*` records are written by the host, with the task and run ids and their own action id); no `EffectIntent` | unchanged |
| External step (Workflow #501 S3) | `EffectCompleted` after a process that exited by itself, whatever its code; none after any other end; no `EffectIntent` | Workflow #501 S4: the members ledger revision 14 added for it (Workflow #501 L-1) and no other: `StepStarted.external` (its runner's tag), `EffectCompleted.external_result` after its program's own exit, else the failed or cancelled terminal's `external_result` ("External steps", "The host"); no record or enum value is added, and a run without an external step writes no such member |
| Intermediate page | `RecognitionStarted`, `RecognitionCompleted` | the intermediate page as the only candidate; it is seen when it is the matched page |
| Attempt end | `StepFinished` | the page that passed (the next step's page, a candidate of a run of optional steps, or (Workflow #463 K2) an ending page), the step's own page (a swallowed input, or a select step's empty decision) or `<unrecognized>` |
| Waits | the task timing boundaries `PostInputWait`, `PostconditionWait` (also the sleeps of a settle), `PageRecognitionWait`, `RetryWait`, `CapturePage`; `limit_ms` of a timing failure | existing values only |
| End | `Finalizing`, `TerminalCommitted` | the final page is the page the run finished on: the target page, an ending page (Workflow #463 K2) or the page of a select step that ended empty (Workflow #463 K1); `executed_steps` the operations dispatched, on success and on failure (the operation count when the package has no optional step and no select step ended it) |
| A failure with a kernel detail | a runtime lifecycle failure record (`runtime.failed`) after the terminal, naming it, at the terminal's severity | the detail as its native detail ("Failure detail" above) |
| Scheduling outcome | the host's existing rule on the last attempt's `StepFinished` of the run's own last dispatched operation (never another layer's, Workflow #411 A23), which names that page | unchanged |

Candidate pages are never duplicated, since the admission rules keep an operation's own page,
its intermediate page, its destination and the candidates of a run distinct, and (Workflow #463
K2) an ending page off the path and named by one mapping. Phase evidence is
not used.

The ledger cannot tell that a run was linear, which window it declared, that it declared an
intermediate page or which steps are optional: the `package_label` of `PackageAdmitted` and,
since Workflow #463 CH-1, its `content_hash` name the content that carries them. Operation ids and page names are conventions, not types. No capture precedes an
application entry, so its step has no pre-input frame evidence; the entry itself shows only as
`from_page` `<unrecognized>` and in the package.

## Older builds

A build without this mode refuses a linear package before `PackageAdmitted`: the control's
`execution_mode` is `contained_task_control_invalid`, and an operation's `transition` is
first refused by the resource declaration check (`resource_declaration_invalid`, reason
`UnknownField`). A build without prerequisite packages refuses a control that declares
`prerequisite_package_id` the same way (`resource_declaration_invalid`, `UnknownField` at
`/prerequisite_package_id`), before `PackageAdmitted` and, for a direct run, before any lease.
A build before Workflow #373 NAV-3a refuses a `navigable_route` control that declares one
(`contained_task_control_invalid`) and reads its prerequisite and return-home packages from the
retired `actingd` configuration keys `prerequisite_packages` and `return_home_packages`; from
NAV-3a on a configuration that carries either is refused (`config_decode_failed`, no
compatibility). A build without optional steps
(v0.9.0, v0.9.1, and the earlier `linear_steps` builds) refuses an operation's `optional` the
same way, before `PackageAdmitted`: `resource_declaration_invalid`, `UnknownField` at
`/operations/<k>/optional`; so does its `package build`. A build before Workflow #463 K1 (below
0.12.61) refuses a select step under `linear_steps` before `PackageAdmitted`
(`contained_task_linear_invalid`, `reason=operation_effect`); a bundle whose packs declare one
declares `package` [13, 13], which the `package` edge of an earlier installer refuses before it
places anything ([component-interfaces.md](component-interfaces.md), the `package` row 13). That
13 is written by the resource repository's packaging and, since Workflow #464 P2, by the Lab's own
`standard-pack build` for a bundle it builds (its revision table counts a select step of a
`linear_steps` pack as 13, [resource-verify.md](resource-verify.md), "The `package` revision"), and
checked by nothing when a bundle is placed or a package is admitted, so an earlier installer places
such a bundle that declares less, and an earlier Runtime refuses its package at every run. A build
before Workflow #463 K2 (below 0.12.61) refuses an ending page, a terminal page other than the
target page or an `on_empty` page, before `PackageAdmitted` (`contained_task_linear_invalid`,
`reason=terminal_page`); a bundle whose packs declare one declares `package` [15, 15], which the
`package` edge of an earlier installer (its range ending below 15) refuses before it places
anything ([component-interfaces.md](component-interfaces.md), the `package` row 15). That 15 too is
written by the resource repository's packaging and, since Workflow #464 P2b, computed by
`standard-pack build` for a bundle it builds (its revision table counts an ending page of a
`linear_steps` package as 15, [resource-verify.md](resource-verify.md), "The `package` revision"),
and checked by nothing when a bundle is placed or a package is admitted, so an earlier installer
places such a bundle that declares less, and an earlier Runtime refuses its package at every run.
A build before Workflow #463 KP-1 (below 0.12.69) refuses a key step before `PackageAdmitted`: its
declaration gate does not know the member (`resource_declaration_invalid`, `UnknownField` at
`/operations/<i>/key`). A bundle whose packs declare one declares `package` [17, 17], which the
`package` edge of an earlier installer (its range ending below 17) refuses before it places
anything ([component-interfaces.md](component-interfaces.md), the `package` row 17). That 17 too is
written by the resource repository's packaging and, since KP-1's fix round 1, computed by
`standard-pack build` for a bundle it builds (its revision table counts an operation's `key` in a
`linear_steps` pack as 17, [resource-verify.md](resource-verify.md), "The `package` revision"),
and checked by nothing when a bundle is placed or a package is admitted, so an earlier installer
places such a bundle that declares less, and an earlier Runtime refuses its package at every run.
This build (0.12.69 and later) takes a key step in every form a package comes in, the source
layout included ("Key steps", "The source layout").
A build before Workflow #428 S168-LK (below 0.12.78) refuses a list reading under `linear_steps`
before `PackageAdmitted` (`contained_task_linear_invalid`, `reason=read_list`), its declaration
gate taking the step as it takes a page-graph one. A bundle whose packs declare one declares
`package` [22, 22], which the `package` edge of an earlier installer (its range ending below 22)
refuses before it places anything ([component-interfaces.md](component-interfaces.md), the
`package` row 22). That 22 is written by the resource repository's packaging and computed by
`standard-pack build` for a bundle it builds (its revision table counts an operation's `read_list`
in a `linear_steps` pack as 22, [resource-verify.md](resource-verify.md), "The `package`
revision"), and checked by nothing when a bundle is placed or a package is admitted, so an earlier
installer places such a bundle that declares less, and an earlier Runtime refuses its package at
every run.
A build before Workflow #477 LR-1 (below 0.12.79) refuses a press step's `presses` before
`PackageAdmitted`: its declaration gate does not know the member (`resource_declaration_invalid`,
`UnknownField` at `/operations/<i>/presses`), whatever it holds, in a package of any mode. A bundle
whose packs declare one declares `package` [25, 25], which the `package` edge of an earlier installer
(its range ending below 25) refuses before it places anything
([component-interfaces.md](component-interfaces.md), the `package` row 25). That 25 is written by the
resource repository's packaging and computed by `standard-pack build` for a bundle it builds (its
revision table counts an operation's `presses` in a `linear_steps` pack as 25,
[resource-verify.md](resource-verify.md), "The `package` revision"), and checked by nothing when a
bundle is placed or a package is admitted, so an earlier installer places such a bundle that declares
less, and an earlier Runtime refuses its package at every run.
A build before Workflow #506 S1 (below 0.12.106) refuses a task's `loop` before `PackageAdmitted`:
its declaration gate does not know the member (`resource_declaration_invalid`, `UnknownField` at
`/loop`), whatever it holds, in a package of any mode, at every run, loudly. A bundle whose packs
declare one declares `package` [33, 33], which the `package` edge of an earlier installer (its range
ending below 33) refuses before it places anything ([component-interfaces.md](component-interfaces.md),
the `package` row 33). That 33 is written by the resource repository's packaging and computed by
`standard-pack build` for a bundle it builds (its revision table counts a task's `loop` in a
`linear_steps` pack as 33, [resource-verify.md](resource-verify.md), "The `package` revision"), and
checked by nothing when a bundle is placed or a package is admitted, so an earlier installer places
such a bundle that declares less, and an earlier Runtime refuses its package at every run.
A build before Workflow #506 S2 (below 0.12.108) refuses a loop's `reads` before `PackageAdmitted`:
0.12.106's declaration gate does not know the member (`resource_declaration_invalid`,
`UnknownField` at `/loop/reads`), whatever it holds, at every run, loudly, and every build before it
refuses `/loop` itself. A bundle whose packs declare one declares `package` [34, 34], which the
`package` edge of an earlier installer (its range ending below 34) refuses before it places anything
([component-interfaces.md](component-interfaces.md), the `package` row 34); `standard-pack build`
computes that 34 for a bundle it builds (its revision table counts a loop's `reads` in a
`linear_steps` pack as 34, [resource-verify.md](resource-verify.md), "The `package` revision").
A build before Workflow #506 S4 (below 0.12.108) refuses a press step's `{"maximum": true}` before
`PackageAdmitted`: its declaration gate takes a press count's object of `fact_key` and `minus` alone
(`resource_declaration_invalid`, `UnknownField` at `/operations/<i>/presses/maximum`), whatever it
holds, at every run, loudly. A bundle whose packs declare one declares `package` [36, 36], which the
`package` edge of an earlier installer refuses before it places anything
([component-interfaces.md](component-interfaces.md), the `package` row 36); `standard-pack build`
computes that 36 (its revision table counts `maximum` under a press step's `presses` in a
`linear_steps` pack as 36). Row 35 is another slice's.
A build before Workflow #501 S3 (below 0.12.165) refuses an external step before
`PackageAdmitted`: its declaration gate does not know the member (`resource_declaration_invalid`,
`UnknownField` at `/operations/<i>/external`), whatever it holds, in a package of any mode. A
bundle whose packs declare one declares `package` [47, 47], which the `package` edge of an earlier
installer (its range ending below 47) refuses before it places anything
([component-interfaces.md](component-interfaces.md), the `package` row 47); `standard-pack build`
computes that 47 (its revision table counts an operation's `external` in a `linear_steps` pack as
47).

## Tools

The offline simulation runs the same interpreter: its first decision of a linear package is
the first operation's click or, when the first operation is a select step (Workflow #463 K1), the
first input its attempt makes on the frames given (its tap, or a scan's first move), as on the page
graph, or a refusal; the first operation is never optional. When the first operation is a key step
(Workflow #463 KP-1, since 0.12.69, "Key steps"), the decision is its press, `would_press_key`
(`operation_label`, `key` the word of the vocabulary, `guard` the guard outcome it would press it
under), never a `would_click`; the simulation declares no capability table, so it never refuses the
key. A list reading (Workflow #428 S168-LK, since 0.12.78) is simulated as the page graph's is: its
scan runs on the frames given, its first move is an input like any, and no list is published. The
reading's own dry run over saved viewports is `dry_run_list_reading` ("List reading steps").
A press step (Workflow #477 LR-1, since 0.12.79) is never a package's first step (fix round 1), so
the first decision is never one of its presses; but its count is read before the first decision,
from the simulation's snapshot with every variable at its default and no `run_cap` (none at all
without a time), so a package whose count reads `run_cap`, or any key without a time, is refused
`contained_task_designated_effect_cap_unresolved` before its first decision.
A package with an external step (Workflow #501 S3, since 0.12.165, "External steps") is refused
before its first decision, `external_runner_unknown`: the simulation names no runner, as it
refuses an application operation having no assigned application; `package check` and every other
admission by path hold the step's rules as a run's admission does.
A loop (Workflow #506 S1, since 0.12.106, "A bounded loop") runs in the simulation as in a run
without a dispatch (`requested`, no fact read): where the first operation opens the loop, the
round's condition is judged on the first frame before the first decision, and a condition not met
leaves the loop for the operation after its last; the simulation writes no row of the loop's ends.
A first select step that ends empty (`on_empty`) completes the run with its step counted, so its
offline simulation reports `offline_simulation_executed_step_invariant`, as a page-graph task's
empty end does. A package
with an application operation is always
refused, `application_effect_requires_assigned_application` with no capture, provided the frame
list is not empty (an empty list is `offline_fixture_missing` before the interpreter). `package build --execution-mode linear_steps`,
`lab run` and the Lab capability listing accept the mode; a built package is admitted by the
rules above (Workflow #463 KP-1 fix round 1: the source parser of `package build` takes a key step
as "Key steps", "The source layout" says, and leaves its form to admission). `package validate`
of an assembled archive checks the package's format only (its coverage answers `task_prepare`
`not_run`): its declaration gate takes `key` of the right shape with any word, and the word is
judged where the task is prepared (`package check`, `package preflight`, every run:
`key_unknown`). `lab run` passes `transition` and `optional` through unread, ignores
`prerequisite_package_id` and runs no prerequisite package; the offline simulation runs the
package alone, without the gate. `record stop` (`lab-recording.md`, "Package generation")
generates a linear package from a Lab recording and admits it by these rules, without a vision
provider, before it writes it.

## What a linear task cannot express

Branches and loops without a bound: only the declared path runs, a run of optional steps only
skips steps of it, a select step only chooses what its one tap presses, endings only name the
page the path ends on after its last press (Workflow #463 K2), and a press step (Workflow #477
LR-1) only presses one control a number of times on one page. A block of steps repeated is one
bounded loop of the entry task (Workflow #506 S1, since 0.12.106, "A bounded loop"): one per task,
never nested, on one page it leaves and comes back to, each round decided on its own frame, its
rounds at most `at_most` and the run's steps at most 1000. A run of a package
without a prerequisite package or return-home
fallback that does not start on the first step's page, including one already on the target
page, fails with `contained_task_linear_entry_unmatched`, so a path whose first page does not
always appear is not suited to a fixed-interval schedule; a package with a prerequisite package
runs it first ("Prerequisite packages" above), and one without runs the registry's return-home
package first ("Return-home fallback" above). The first step cannot be optional, with or
without a prerequisite package. An intermediate state that only sometimes appears is declared
as a window, or not at all.

Popups that appear only sometimes after a step's click (a daily sign-in, a notice, an update
prompt after a cold start, a reward card) are declared as optional steps, in a free order and
each at most once per run; a popup that may appear several times is recorded as several
optional steps. They cannot cover:

- a popup that appears later than its settle after the next page, more often than it was
  recorded, or that was never recorded: the next step judges or clicks on it, and, with a
  popup-sensitive skip target, the run fails loudly; a screen never recorded that stays still and
  shows nothing the package declares for the whole closing decision after the failed wait ends
  the run with `contained_task_linear_unrecorded_screen` and pauses its task at once (Workflow
  #463 U1, "A screen the package never recorded" under "Failure codes"; Workflow #463 U1b: in a
  scheduled run during its package's break-in only, after it with `page_confirmation_failed`),
  and the frame it names is where the missing ending is recorded from;
- a popup already on the screen before the preceding step's click: it is cleared by a
  prerequisite package, or the path starts earlier;
- a detour that confirms and returns to the same page (`A -> start -> [prompt?] -> confirm ->
  A' -> start -> B`): on a day without the prompt, `A'` passes on the remaining frame of `A`,
  the screen has moved on after the settle and the run fails; such a path is a page-graph
  package or two packages.

An external step (Workflow #501 S3) knows of its process only its exit code: 0 goes on and the
step's destination confirms it, any other code fails the step. No exit code and no limit reached
maps to a keyed end or a completed run, the step is never retried within a run, and it is no step
of a loop or of `again`; a package that wants to know what the process did reads it in its own
steps after it. It never stands first from any screen, nor in a page-graph package.

An application step always runs: there is no conditional restart, and the package cannot name
an application. A restart package records up to the main interface,
`any -> restart -> title -> [sign-in?] [notice?] -> home`, its optional steps covering the
screens a cold start shows only sometimes; the main interface itself is a required step. A
failure inside such a restart segment is still not counted (R25).

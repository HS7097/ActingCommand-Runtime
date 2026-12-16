# Package variables (`control.json` `variables`)

Workflow #463 L4, slices V1 and V2 (Runtime 0.12.61; [v012-register.md](v012-register.md) §1.378,
§1.382). A
package made by recording, or by hand, leaves named slots that are filled from outside: "which
one", "how many", "in which order". A **variable** is such a slot: a value the package's policies
read at run time and do not choose themselves. The owner's requirement (board #463): the value
may come from a person in the console, from an agent through the Lab, or from the package's own
default, which its author or the model's export writes.

This document is what V1 builds: the declaration, the names a game root shares, the root check,
the place on the goal page, the default's origin, and the interface revision; and what V2 builds
(Runtime 0.12.61, register §1.382): the run, "The run" below.

## What is built now, and what is not

**Built in V1:**

- the member `variables` of a package's `control.json`, read by one reader of the contract crate
  (`parse_package_variables`, `crates/actingcommand-contract/src/package_variables.rs`) that
  kernel admission and the source parser both call, each refusal at its JSON pointer;
- the root check of `actinglab standard-pack check` over the variables of a game root's packages,
  and its provenance listing; from fix round 1 to 0.12.77 it judged irreversibility over the whole
  root with the goal check's rule (`variable_irreversible_by_root`) and the listing marked such a
  variable as not applying, which Workflow #455 G-SLx (Runtime 0.12.78, register
  [v012-register.md](v012-register.md) §1.501) lifted with admission's refusal of variables on a
  package that marks an irreversible capability ("A package that can do something irreversible");
- the `goals.json` entry type `variable`, which places a variable on the page, in version 2 of
  the file (fix round 3: a version 1 file is `goal_version_retired`;
  [standard-pack-goals.md](standard-pack-goals.md));
- `package` interface revision 14, and (fix round 1) the installer's `place` refusing a bundle
  whose packs declare variables and that declares less (`variable_undeclared`); since fix round 3
  the revision also brings `goals.json` version 2, and `place` refuses a bundle that carries the
  file and declares less (`goal_undeclared`).

**Built in V2** (Runtime 0.12.61, register §1.382; "The run" below):

- a policy dispatch hands its run a value for every variable its package declares: the value set
  on the application (its entry row of that name in `session.resource_targets`), judged against the
  declaration when the run is to read it, else the package default; recorded with its source as
  `variable_values` on the dispatch's `policy_dispatch_parameters`, and overlaid as
  `session.dispatch.parameter.<name>` with the kind's type;
- a set value not applied is warned once (`goal_value_not_applied`);
- a run without a dispatch reads the defaults; the Lab's scan replay takes
  `--variable <name>=<json>`.

**Built in V3** (Runtime 0.12.61, register §1.383; "Reading and setting a value by name" below):
the requests `GoalView` and `EditGoal` (`runtime-client` 9), which read an application's goal page
and set or clear one value by its name, the Lab's rows `goals`, `goals get`, `goals set`,
`goals clear` and `package variables` with their MCP tools, and the console's list taking both
kinds.

**Built in S3-8, S3-9** (Runtime 0.12.68, register §1.444; "Runs without a dispatch" below;
[runtime-interface.md](runtime-interface.md), "The variable values of a contained run"): a direct
run's request gives values (`ContainedTaskRequest.variables`, `runtime-client` 11), which the host
judges before the run's admission as a dispatch judges a value and overlays where a dispatch's
values are overlaid; actinglab's `run start` and `standard-pack trial` take
`--variable <name>=<json>` and send them.

**Built in SV-2** (Workflow #500, Runtime 0.12.81, register §1.511; "Carried by the rule" and "A
value set on the application decides which rules run" below;
[standard-pack-schedule.md](standard-pack-schedule.md), "A rule's variable values"): a rule of
`schedule.json` may carry `variables`, values for its package's variables (`requires` names
`rule_variables`), so that one package runs as several rules, each with its own value, costs and
yields; a dispatch of the rule hands its run the rule's value with the source `rule`; a value set
on the application decides which of those rules may run.

**Built in TK-1** (Workflow #455, Runtime 0.12.89, register §1.532; "A variable a rule gives"
below): a declaration may say that only a rule gives the variable's value (`given_by: "rule"`).
Such a variable has no default, is not on the goal page, reads no value stored on the
application, and a run that holds no value of it is refused; `package` revision 26.

**What does not apply is enforced at run time since V2.** "Does not apply" (a name the root check
reports, "Shared names and the root check") is, in `actinglab standard-pack check`, a refusal
since 0.12.145 (D1, the coordinator's ruling of 12-08 on the Lab's gaps): the check fails, a
non-zero exit, wherever it runs; until 0.12.144 it only warned (its exit 0). The installer runs
it: the post check of `place` runs the installation's `<root>\tools\actinglab.exe --json
standard-pack check --root <game root>` after every placement (its row `not_evaluated` when the
installation holds no such file) and reads only its exit code
(`crates/lab-rescue/src/install/place.rs`, `check_step`), so such a root fails the row
`standard_pack_check` and the placement ends `post_check_failed` with its answer kept; since the
same release the plan of `place` refuses before anything is held a zip whose packs declare a name
differently or more than 96 names ("Shared names and the root check"). `resource verify`'s
`bundle` step runs it on its installed root and fails with it. `package bundle` does not run it.
Since V2 the Runtime runs the same check (the contract crate's `check_root_variables`, no second
copy; until 0.12.77 with `IrreversiblePackages`). For a variable that does not apply, a value set
on the application is not handed to the run, which reads its default whatever the application
holds, and a value a direct run's request gives is refused (`run_variable_not_applying`, "A direct
run given values"); the value a dispatched task's rule carries (Workflow #500 SV-2) is still handed
to the run, judged against the package's own declaration only ("Resolution, once per selected
dispatch"). Since its fix round 1 (the coordinator's ruling), with a
composed standard pack the check is the root check over the whole root, as `standard-pack check`
runs it: every package of the registry, a package no rule runs included, against the names the
root's accepted `goals.json` takes, which the Runtime's scheduler workbench reads for this alone.

**Not built; nothing here promises it:**

- **The console's goal page is not drawn.** V3 builds the requests the console's page sends and
  puts both on the console's list; the page itself is slice V5 (the console's repository).
- **No other live run without a dispatch takes a value.** A run the host starts itself and a Lab
  run read the defaults, and so does a direct run whose request gives none; since S3-8, S3-9 only a
  direct run's request (`run start --variable`, `standard-pack trial --variable`, their MCP tools)
  and the offline scan replay take values. actingctl's first-generation MCP server
  (`ac_run_pack`), until Workflow #434 LAB-7 deleted it, gave none. No run's answer lists the values it was given; since Workflow #463
  CH-1 (0.12.71) its admission record does ("The run's admission record").
- **A recording writes a variable for every select a person chooses with.** Since #463 S2-6 (0.12.68, register §1.442;
  fix round 1, the coordinator's ruling R1; [lab-recording.md](lab-recording.md), "Selecting in a
  list" and "The wanted value is a variable of the package") `record stop` declares one `ordered`
  variable per select step, marked first as holding a choice or given whole, its name the select's
  wanted name, its options the select's names and its default the select's default alone, the
  order the recording holds, and that step's policy reads it through `keyed_fact`; a run handed no
  value chooses what the constant of before chose. Editing the options and the texts after `record
  stop` other than by declaring the select again is not built. #463 SEL-F (since 0.12.83, register
  §1.523): the variable form (`wanted.default`) is for a choice of taste a person really makes. A
  variable of the kind "which item to buy" is no such choice: it exists only in packages made before
  this rule, stays there until the model decides that value, and no new package adds one. A select
  that only finds the package's own way is a fixed step: it gives `wanted.fixed`, the item the
  package itself looks for, and `record stop` declares no variable for it
  ([lab-recording.md](lab-recording.md), "A select the package fixes"). A package made with such a
  variable is converted by one of two routes ("Converting a package" there): the package route,
  `package fix-select`, from the package's own files alone, which converts any such package; or,
  while its recording can still be marked, the recording route, the select declared again and
  `record stop`. Once no package of the root declares a name, a value stored under it is one no
  entry shows (the goal view's orphans, "Reading and setting a value by name"), and every check here
  takes the package as one without that variable. Either route leaves the root's own placement of
  the name (`goals.json`, `goal_variable_unknown`: the file applies no entry, `standard-pack check`
  exits 0) and a rule value of it (`schedule.json`, `schedule_invalid`: the composition is refused,
  the check exits 2) to the root, which drops both in the same change ("What a conversion leaves
  the root" there).
- **No table-backed list** (`from_table`), no `table` type and no value-test operand that reads a
  variable: later slices, each with its own revision.

## The declaration

A top-level member of `control.json`, beside `provides`, never under it:

```json
"variables": [
  {"name": "pick", "type": "choice", "title": {"en": "Item"},
   "options": [{"value": "item_a", "title": {"en": "Item A"}},
               {"value": "item_b", "title": {"en": "Item B"}}],
   "default": "item_b", "default_origin": "model"},
  {"name": "floor", "type": "integer", "title": {"en": "Keep at least"},
   "min": 0, "max": 200, "step": 10, "default": 0},
  {"name": "order", "type": "ordered", "title": {"en": "Order"},
   "options": [{"value": "item_a", "title": {"en": "Item A"}},
               {"value": "item_b", "title": {"en": "Item B"}}],
   "min_count": 0, "max_count": 2, "default": ["item_b", "item_a"]},
  {"name": "extra", "type": "switch", "title": {"en": "Also the extra"}, "default": false}
]
```

Each entry has the members of the value types `goals.json` version 1 had (`integer`, `choice`,
`switch`, `ordered`; version 2 has none of them), without `governs` (the governed package is the
declaring one) and without `from_table`, and the optional `default_origin`. The value-type code is
the goal declaration's, moved into this reader: the same texts, blocks, ranges, steps, counts and
defaults are judged by the same code.

| Member | Rule |
|---|---|
| `variables` | optional; 1 to 16 entries |
| `name` | required; `^[a-z][a-z0-9_]{0,63}$` (the parameter grammar, so a name can be a parameter's and a goal entry's); unique across the package's `variables` and every `provides[].parameters[].name` |
| `type` | required; `choice`, `integer`, `switch` or `ordered` |
| `title`, `help` | `title` required, `help` optional; a text per locale, as `goals.json`'s (1 to 16 locales of 1 to 35 bytes; 1 to 128 bytes per locale for `title`, 1 to 1024 for `help`) |
| `block` | optional; the type's base block only: `choice`, `number`, `switch`, `ordered_list` |
| `choice` | `options: [{value, title}]`, 2 to 32; `default` one of them |
| `integer` | `min`, `max`, `step?` (absent: 1), `default`, safe integers, `min` not above `max`, `step` at least 1, `default` in `min..=max` on a step from `min`; `unit?` a text per locale or one of `second`, `minute`, `hour`, `day` (the values are then milliseconds) |
| `switch` | `default`, a boolean |
| `ordered` | `options: [{value, title}]`, 1 to 1024; `min_count`, `max_count` (1 to 32), `min_count` at most `max_count` and the number of options; `default` a list of option values, each once, of `min_count..=max_count` values |
| option values | `^[a-z][a-z0-9_]{0,63}$`, each once in its list, so every option can be a member of an `enum_string` fact and an identity id |
| `default_origin` | optional; only the word `"model"` |
| `given_by` | optional (Workflow #455 TK-1, since 0.12.89); a closed vocabulary of one word, `"rule"` ("A variable a rule gives"); with it the entry writes no `default` and no `default_origin` (each refused at its member), and every other member as its type asks |

Every other member is refused. A **set** (several things on or off) is an `ordered` variable whose
order the package ignores (`min_count` 0); one pick among many is an `ordered` variable with
`min_count` and `max_count` 1.

**A package that can do something irreversible** (Workflow #455 G-SLx, Runtime 0.12.78, register
§1.501, on the owner's decision recorded there) declares variables as any other package: a
package whose own `provides` marks a capability `irreversible: true`, one that provides such a
capability unmarked while another package of the root marks it, and one whose remedies list one.
Its variables are read, shared, judged, placed and handed to its runs exactly as any package's
(this document's every rule); a name of a parameter of its capability is still
`variable_name_taken`, so a variable and a parameter never share a name. What stays: the
capability's parameters are still what scopes the remedy layer's permission
([remedies.md](remedies.md) §2.2, §2.3), and the mark is still what the remedy layer, the Lab's
`packs` and the standard-pack trial read. Until 0.12.77 irreversibility was the line between a
parameter and a variable: admission refused `variables` on a package whose own `provides` marked
such a capability (`variables_on_irreversible`, at `/variables`, whatever the member held), and a
package that counted as irreversible only by the whole root (by the contract crate's
`IrreversiblePackages`) had its variables reported `variable_irreversible_by_root`, kept from
applying and run on their defaults, and their placements refused `goal_governs_irreversible`. A
package that declares variables beside a capability its own `provides` marks irreversible needs
`package` revision 23 ("Interface").

## The refusals

The first rule broken refuses the member, in this order: the list; then entry by entry, the first
problem of the value-type rules; then the entry's name, once the entry reads (Workflow #455
G-SLx: until 0.12.77 the first rule was the irreversible package, `variables_on_irreversible` at
`/variables`).

| Reason | When | JSON pointer |
|---|---|---|
| `variables_invalid` | not a list of 1 to 16 entries; an entry that is no object; a member unknown, missing or not of its type; a name, an option value or a unit word outside its form; a text, a list or a name of a size outside its limit; a type that is none of the four; a block that is not the type's; a range, a step or a count that cannot hold a value; an option written twice; a default that is no value of the declaration; a `default_origin` other than `"model"`; (TK-1) a `given_by` other than `"rule"`, and a `default` or a `default_origin` beside a `given_by` | the member that breaks the rule (`/variables` for the list) |
| `variable_name_taken` | the name of an earlier variable or of any parameter of `provides` | `/variables/<i>/name` |

- **Kernel admission** refuses `contained_task_control_invalid` with the detail
  `reason=<reason> json_pointer=<pointer>` (`crates/execution-kernel/src/contained_task/remedies.rs`,
  `parse_control_variables`), beside the words of `provides`.
- **The source parser**, the declaration gate every admission path runs on `control.json` first
  (`crates/pack-containment/src/source/declarations.rs`), refuses `resource_declaration_invalid`,
  `invalid_value` at the same pointer, its message ending with the reason. Since fix round 1 the
  containment keeps that text when it relays the gate's refusal (`declaration_error`,
  `crates/pack-containment/src/lib.rs`), so the refusal of an admission by path, as
  `standard-pack check` and `package bundle` admit a pack, names the reason too.
- The two reasons are words of the `reason` of `contained_task_control_invalid`, registered in
  this table and in [resource-declarations.md](resource-declarations.md), the `control.json`
  members, as `provides`' are (a third, `variables_on_irreversible`, no build writes since
  Workflow #455 G-SLx).

A `control.json` without `variables` reads, serializes and runs byte for byte as before: no
member is added to anything a run or a record carries.

## Shared names and the root check

A variable's name is a name of the game root, not of the package. Several packages of one root
may declare the same name only with **byte-identical declarations** (the entry as written, member
order included, compared in compact JSON); they then form one variable, with one value per
application (one entry row of its name, which every package declaring it reads, V2).

`actinglab standard-pack check --root <game root>` reads every package of the registry with the
Runtime's metadata reader (`read_remedy_declarations`, which answers a package's `variables` and the
fact keys its designated effects read their caps from, and, Workflow #477 LR-1 since 0.12.79, the
keys its press steps read their counts from, [linear-steps.md](linear-steps.md), "Pressing on one
page") and runs the contract crate's root check
(`check_root_variables`). Name by name, in the order the root first declares it (registry order,
then declaration order), the first of these holds:

| `standard_pack_problem` | When | `json_pointer`, in each declaring package's `control.json` |
|---|---|---|
| `variable_out_of_limits` | the name is the root's 97th or later (96 names: the entry rows an application's goal record keeps, as `goals.json` holds at most 96 entries) | `/variables/<i>/name` of each declaration |
| `variable_conflict` | the declarations of the name are not byte-identical | `/variables/<i>` of each declaration |
| `variable_conflict` | an entry of an accepted `goals.json` uses the name for anything but its placement | `/variables/<i>/name` of each declaration |
| `variable_cap_range` | a package that declares it reads a designated effect's cap from `session.dispatch.parameter.<name>` (`max_repeats: {fact_key}`, which takes a whole number from 0 to 1000), or (Workflow #477 LR-1, since 0.12.79) a press step's count from it (`presses: {fact_key}`, read as such a cap is), and the variable is of another type than `integer` (fix round 1: a cap is read from an `integer` variable only), or an `integer` whose `min` is below 0 (fix round 1) or whose `max` is above 1000, the first of these | `/variables/<i>/type`, `/variables/<i>/min` or `/variables/<i>/max` of each such package's declaration |

Each problem is one `standard_pack_root_invalid` with `game`, `path` (the package's
`control.json`), `standard_pack_problem`, `json_pointer` and `package_id` (the declaring package;
since D1's fix round 1), and no variable of that name applies (as a refused `goals.json` applies
no entry). Since 0.12.145 (D1, the coordinator's ruling of 12-08 on the Lab's gaps)
**`standard-pack check` refuses the root** with them, after the composition's checks and before
`goals.json`'s: the check fails (a non-zero exit), its outcome the first problem,
`details.issues` every one and its message naming each; until 0.12.144 each was a warning and the
root was checked. So `standard-pack adopt` (its `root_check`), `resource verify`'s `bundle` step
and `standard-pack build` (their failure caused by the first problem), `standard-pack ready` (S7:
each declaring package `check_refused` with its own problem, every other package `root_refused`
with `blocking_package_id` the first declaring package), the post check of the installer's
`place`, and the rescue module's `vision check` fail on them too: `vision check` runs the check on
every game root under `standard_packs.root`, and one root that fails refuses the whole command
(`pack_invalid` naming that game and root), every game's check included. `standard-pack adopt`
takes one package at a time and checks it beside the repository's root as it stands, so to change
the declaration of a name two packages of the repository share, first write the new declaration
by hand into the `control.json` of the package not being adopted, in the repository, then adopt
the package being adopted with the same declaration: adopting either while the other keeps the
old declaration is refused (`variable_conflict`). The plan of `place` (D2) holds the variables its
zip's packs declare (each
`control.json`'s `variables` read by `parse_package_variables` against its `provides`; a
declaration that does not read counts none, its admission being the post check's) to each other
and to the zip's `goals.json` by the same `judge_root_variables`: the first `variable_conflict` or
`variable_out_of_limits` is `pack_invalid` caused by `standard_pack_root_invalid` at the pack's
`control.json` below the zip with `package_id`, before anything is held or written;
`variable_cap_range` needs the execution kernel's reading of caps, which the rescue module does
not link, and is the post check's alone. `package bundle` does not run it. Since V2 the Runtime
enforces it: it runs the same check; a variable that does not apply reads its default whatever
value the application holds, and a value a direct run's request gives is refused
(`run_variable_not_applying`), while the value a dispatched task's rule carries is still handed to
the run, judged against the package's own declaration only ("The run"); since V2's fix round 1,
with a composed standard pack, over the whole root as this check runs it, `goals.json` included.
A `goals.json` the reader refuses applies no entry, so it takes no name. The root
check's words, like V1's three others (`goal_variable_unknown` of the placement, fix round 1's
`variable_undeclared` of the installer and fix round 3's `goal_version_retired` of a version 1
`goals.json`), are words of the existing vocabulary `standard_pack_problem` under the existing
code `standard_pack_root_invalid`. Its fourth, fix round 1's `variable_irreversible_by_root` (a
package that declares the name counted as irreversible by the whole root), no build gives since
Workflow #455 G-SLx (0.12.78): the word stays registered for what earlier releases printed.

**The provenance listing.** The answer of `standard-pack check` gains, after `models`,
`variable_provenance` `{pack: [names], model: [names]}` when a package of the root declares
variables: each variable that applies, once, in the root's order, by who wrote its default
(`pack` without `default_origin`, `model` with it), as the schedule's provenance lists its fixed
values ([standard-pack-schedule.md](standard-pack-schedule.md), "Provenance"). A root with a
problem is refused (above) and answers no listing (until 0.12.144 a name a problem kept from
applying was in neither list, its warning saying why). A root whose packages declare none
answers without the member, byte for byte as before. `package bundle` runs no root check of
variables. (From fix round 1 to 0.12.77 the listing also had `not_applying`
`[{name, standard_pack_problem: "variable_irreversible_by_root"}]`, absent when empty; since
Workflow #455 G-SLx no variable is listed so and the member is gone, so no answer changes for a
root that never had it.)

## The default's origin

`"default_origin": "model"` says that the model's export wrote the default; without it the
package's own hand wrote it. Only `"model"` is a value. It decides nothing: only the provenance
listing reads it. A hand edit that leaves `model` in place stays the writer's responsibility, as
`fixed_value_origin` does. A changed default is a package change: the package's content hash
covers `control.json`.

## A variable a rule gives

Workflow #455 TK-1 (Runtime 0.12.89, register §1.532). A package's parameter is a person's to set,
the package's own (then it is no variable: the package fixes it), or a rule's: which value a run
reads is decided by the rule of `schedule.json` that dispatches it, one rule for each value, and
the evaluation picks among the rules by their own costs, yields and pools. A variable of the third
kind writes `"given_by": "rule"` in its declaration, and no `default` and no `default_origin`.

- **One source.** Its value is the dispatched task's rule's (the source `rule`, "Carried by the
  rule" below) and nothing else: it has no default, no value stored on the application is read for
  it (the resolution, `resolve_variable`, answers no value for it, so the one order of sources stays
  in one function), and "a value set on the application decides which rules run" does not apply to
  it: a stored value under its name holds no rule back. Fix round 1: this holds at the run too. A
  dispatch planned while the package declared the variable a person's carries its default or its
  stored value (the record's `variable_source` `default` or `set`); when the package is changed
  before that run, the host hands the run, of a variable the prepared package says only a rule
  gives, only a dispatched value whose record's source is `rule`
  (`DispatchedParameters::for_run_of`, once, for the admission record and the run's parameters
  alike), so the run holds no value of it and is refused at its entry (below), never run on the
  default or on the stored value.
- **Offline.** A rule whose package declares such a variable and that carries no value for it is
  refused where the root is composed: `schedule_invalid` at `/rules/<i>/variables`, the text naming
  the variable, by the composer the Runtime, `standard-pack check` (exit 2) and `package bundle
  --schedule` all call. A `goals.json` placement of such a variable is `goal_variable_rule_given`
  at the entry's `name` ([standard-pack-goals.md](standard-pack-goals.md), "The checks"); as for
  every problem of that file, the file applies no entry and the root still runs.
- **At every evaluation.** A candidate whose task's rule carries no value for such a variable of
  its package's declaration in force (a package changed since the generation in force was
  composed, whose composition is then refused) is held back at position 5a, first there
  ([scheduling-blackout.md](scheduling-blackout.md), "Order of the deferrals"):
  `goal_value_rule_missing` (warning, ladder class `none`; `instance_id`, `task_id`, `package_id`,
  `variable_name`, the first such variable in declaration order). Nothing is dispatched, nothing
  fails, no budget is taken, it has no wake of its own, and the idle plan counts it held back with
  no time by the mark that position gives (no wake). It ends when the scheduler workbench next reads
  a package that declares no such variable, or a generation is composed whose rule carries the
  value. Only the resource side can mend it; the warning is the record that says so.
- **At the run's entry.** A run that reaches the kernel without a value of such a variable (a
  package changed between its dispatch and its run, a run the host starts itself, an offline run
  without the value) is refused before any capture or input of the package:
  `contained_task_variable_value_missing` (error, ladder class `declaration_error`; `package_id`,
  `variable_name`, the detail `variable_name=<name>`), by the kernel's one check
  (`refuse_missing_variable`), which the host's runs, the offline simulation, the whole offline
  replay and the scan replay all call before their first capture. Fix round 1, said as it is: in
  the Runtime the run has started by then (its lease is held, its initial configuration is
  recorded, and a handset's start gate has passed), so the refusal is a failure of the run, not a
  refused request, and moving it before that gate is left to a later slice; and one code
  names the one thing the kernel knows, that the run holds no value of the variable, whether its
  dispatch carried none, carried one the declaration in force does not take, or carried one no rule
  gave ("One source"). It settles as any failure of its class does
  ([policy-suspension.md](policy-suspension.md)): it never accumulates, and it is rerun after its
  backoff ("Immediate rerun (R22)"), each rerun spending what a dispatch spends, its retry round's
  counts included. The reruns meet the same refusal only until the workbench's next check (at most
  `standard_packs.check_interval_ms` after the package changed) reads the changed package, after
  which position 5a holds the pair with no wake, so the refusal is never rerun for ever. A rule
  that pauses its pair when its retries are used up (`on_failure.action` `pause`; at the first
  failure when it allows no retry) pauses it on this failure as on any other
  (`retries_exhausted`), and that pause lifts as every pause does ("Lifting (R19)").
- **A run nobody dispatched.** A direct run gives the value as it gives any variable
  (`ContainedTaskRequest.variables`, "A direct run given values"); without it the request is Denied
  `run_variable_missing` (`package_id`, `variable_name`) in the run's preparation, before any
  record, claim or lease. A given value is judged whole by the contract crate's one check
  (`PackageVariable::takes_whole`). Every way a package is run offline takes the value with the same
  `--variable <name>=<json>` (one parser, `lab_ops::core_ops::parse_variables`, and one judgement of
  the value, the kernel's `given_variable_values`, which takes a value only whole): the scan replay,
  the whole replay (`actinglab replay --package --frames`, whose `--variable` is no longer
  `conflicting`) and `package dry-run`; without it the run is refused with the kernel's code above,
  and without `--variable` each reads what it read before. `standard-pack trial` takes it with its
  `--variable` and refuses, in its plan, a variable only a rule gives that is not given
  (`validation_failed` naming `--variable`, `argument_problem` `value_missing`). A regression case
  of `resource regression` (and of `standard-pack adopt`) runs only the recognition engine and reads
  no variable; `standard-pack check` and `package bundle` run no package. The Lab's recording trial
  runs (the mark-time self-test, the self-checks of `record stop` and the offline simulation of the
  package it generates in memory) take no `--variable`: that package writes `given_by` for a paged
  choice (Workflow #500 SEEK-REC) and for a select whose wanted says so (LAB-SELECT-B,
  [lab-recording.md](lab-recording.md), "A variable a rule gives"), and the Lab hands each such
  variable the name its demonstration pressed as the rule's value.
- **A package the fact refresh runs.** A package bound as an instance's recognition maintenance
  package (`instances[].recognition_package`), which the fact refresh runs with no rule, must not
  declare such a variable: its qualification as a reader refuses it with the `reader_problem` word
  `rule_given_variable` (`check-config` refuses the binding, `fact_reader_binding_invalid`). A
  configuration already in place whose package gains one later: a Runtime start reads the bound
  package's marks only and keeps the binding; each refresh run checks the qualification before any
  input and fails `fact_reader_binding_invalid` with that word, one of the refresh's failures, so
  its backoff and its rest ([scheduling/README.md](scheduling/README.md), "Dispatch") space the
  next ones: a refusal that names its cause, never a loop.
- **What a person and an agent see.** The goal page and `GoalView` do not list the variable (the
  test is the declaration's member). `goals set` of its name is refused `goal_value_invalid` with
  `goal_problem` `rule_given`; `goals clear` removes a value the application still stores under the
  name (a value stored before the variable became this kind, an orphan of the view: untouched until
  cleared, shown as one, blocking no rule) and otherwise answers `rule_given`. The Lab's `package
  variables` lists it with its declaration as written, `given_by` in it, and no `default_json`.
  Nothing is added to `GoalView`: what each rule passes is a later slice, with the client's
  revision.
- **The provenance listing** of `standard-pack check` names such a variable in neither list: it has
  no default to attribute.

The member is in the package's own `control.json`; no `requires` name is added (a rule that carries
values already names `rule_variables`). A reader before `package` revision 26 refuses it at the
declaration ("Interface"). **A reader outside this repository that expects a default for every
variable** (the Lab's `package variables` answer gave one for each until 0.12.88) reads none for
such a variable since 0.12.89.

## The place on the page

`goals.json`'s entry type `variable` (`{name, type: "variable", block?}`) places on the goal page
the variable of that name that some package of the root declares
([standard-pack-goals.md](standard-pack-goals.md), "The five types of version 2"). It writes no
text and no value: the variable carries its own. Its `block`, when written, is the placed
variable's base block (`goal_block_mismatch` otherwise). A name no package of the root declares is
`goal_variable_unknown`; a placement is held to every package that declares the variable being a
package of the root (`goal_package_unknown`; until Workflow #455 G-SLx, 0.12.77, also
`goal_governs_irreversible` when one could do something irreversible). The type replaces the
four types that governed packages. Release 0.12.60 shipped version 1 with those four, and a
released format does not change its shape in place, so the file of the five types is version 2
(`actingcommand.goals.v2`, fix round 3, the coordinator's ruling 2 on the design's questions): a
version 1 file is `goal_version_retired` at `/schema_version`; no pack carries either.

## The run

Workflow #463 V2 (Runtime 0.12.61; register §1.382). The owner's requirement (board #463, 11-14):
the number in a variable may come from a mathematical model, from a person or an agent, or from
elsewhere. The Runtime hands a run the value it is given and computes none: there are three
sources (Workflow #500 SV-2, since 0.12.81: until 0.12.80 the first two), the value set on the
application, the package default, and the value the dispatched task's rule carries.

**Resolution, once per selected dispatch.** For every variable of the dispatched package, in
declaration order:

0. **Carried by the rule** (Workflow #500 SV-2, since 0.12.81, register §1.511): when the
   dispatched task carries a value for the variable (the `variables` of its rule of
   `schedule.json`, which the composer passes through to the composed task and holds to the
   package's declaration; [standard-pack-schedule.md](standard-pack-schedule.md), "A rule's
   variable values"), that value, source `rule`. A task whose value the application holds another
   value set for is not dispatched ("A value set on the application decides which rules run"
   below), so a rule's value is handed only where the application holds no value for the variable
   or holds that same one. The root's judgement ("A variable that does not apply") and a set
   value's own judgement are not read for it. **Judged at the dispatch** (fix round 1): the
   composer judged the value against the declaration it read, and the package may have been
   replaced since the generation in force was composed: the workbench reads a package replaced in
   place again at its next check and builds the table from what it read before it composes ("A
   variable that does not apply"), and a check whose composition is refused as a whole, or makes
   no progress, keeps the generation in force (when the other games compose, the game whose
   `schedule.json` the composer now refuses goes by its own fallback instead: its last good
   fragment, else no rules). So each evaluation judges every value a task carries again, by the
   composer's own judgement (`judge_rule_variable_value`: `PackageVariable::judge` taking the
   value whole, and the goal store keeping its text), under the declaration in force, the table
   the dispatch reads. A value it refuses holds the task's
   candidate on the application back at position 5a
   ([scheduling-blackout.md](scheduling-blackout.md), "Order of the deferrals"), before a set
   value's exclusion: its decision and its not-run explanation carry `goal_value_rule_refused`
   (warning, ladder class `none`; `instance_id`, `task_id`, `package_id`, `variable_name`, the
   first such variable in declaration order, and `variable_problem`, the judgement's word, absent
   only when the store alone would not keep the text, which no compiled task carries); it has no
   wake of its own, nothing is dispatched, nothing fails, no budget is taken and no run reads the
   default in the rule's place; for the idle plan it is held back with no time, as the exclusion
   below. It ends when the declaration in force takes the value again: the package repaired (read
   again at the next check of the workbench), or a generation composed whose rule carries a value
   it takes. The run's admission judges the value once more under the package it prepares ("The
   overlay").
1. **Set on the application**, for a variable the task carries no value for: the entry row of the
   variable's name in the application's `session.resource_targets` v3 record
   ([resource-targets.md](resource-targets.md), "Document `actingcommand.resource-targets.v3`"),
   with its `set_unix_ms` and `channel`, as the evaluation's facts hold it (the Runtime's memory
   store, projected for the evaluation: no ledger read is added to a dispatch); a record of another
   version, or one the v3 reader refuses, holds no entry.
2. **The package default**, otherwise.

A variable the task carries no value for resolves exactly as before SV-2, in this order. The
Runtime never computes a value and never rewrites a stored one. An option such as `auto` hands the
choice to the package's own policy, which reads facts and tables. Resolution does not read
`scheduling.remedy.enabled`: it runs with remedies on or off. A run without a dispatch (a direct
run, a run the host starts itself, a Lab run) reads no rule's value ("Runs without a dispatch").

**A value set on the application decides which rules run** (Workflow #500 SV-2, since 0.12.81,
register §1.511; [scheduling-blackout.md](scheduling-blackout.md), "Order of the deferrals",
position 5a). While the application holds a value set for a variable (an entry row of its name,
whatever its judgement says of it) and a task's rule carries a **different** value for it, that
task's candidate on the application is held back: no error, no failure, no budget taken; its
decision and its not-run explanation carry `goal_value_excludes_rule` (info; `instance_id`,
`task_id`, `variable_name`, the first such variable in declaration order); it has no wake of its
own: it ends when the set value is cleared or changed, a change of facts. A rule that carries the
**same** value (compared as JSON), or does not carry the variable, is not affected. With no set
value every rule is a candidate and the evaluation picks among them as among any tasks, by their
own costs, yields and order. So "designate this one" is setting the value and "let the scheduler
choose" is clearing it; the application's record gains no member. For the idle plan such a
candidate is held back with no time, as a closed pack schedule's row with no end holds one.

**A set value that no rule carries** (fix round 1). A set value the declaration takes but that no
rule of the generation in force carries (say `item_c`, while the rules carry `item_a` and `item_b`)
holds back every rule that carries the variable: each of their candidates on the application waits
with `goal_value_excludes_rule` (position 5a, no wake of its own), the goal view shows the set value
as the application's value, and none of those rules runs until the value is changed to one a rule
carries or cleared. Nothing else follows from it and no code of its own is written: it is the
exclusion above, met by every carrying rule at once. A task that carries no value for the variable
is not affected.

**A set value that no longer fits its declaration** is judged when a run is to read it
(`PackageVariable::judge`, the contract crate's one copy, which the kernel and the Lab read too);
the run reads the default, and the record and the warning name the word of the vocabulary
`variable_problem`:

| Kind | The set value | The run reads | `variable_problem` |
|---|---|---|---|
| `choice` | no string | the default | `type_changed` |
| `choice` | a string that is no option | the default | `not_an_option` |
| `integer` | no whole number in the safe range | the default | `type_changed` |
| `integer` | below `min` or above `max` | the default | `out_of_range` |
| `integer` | in the range, on no step from `min` | the default | `off_step` |
| `switch` | no boolean | the default | `type_changed` |
| `ordered` | no list of strings | the default | `type_changed` |
| `ordered` | a list that names a key twice | the default | `key_repeated` |
| `ordered` | keys the declaration no longer offers, the rest at least `min_count` | the rest, in its order (source `set`; fix round 1: no warning, since it was applied) | `keys_left_out` (fix round 1) |
| `ordered` | keys no longer offered, the rest fewer than `min_count` | the default | `keys_removed` |
| `ordered` | offered keys only, fewer than `min_count` or more than `max_count` | the default | `count_out_of_range` |
| any | (fix round 1) a stored entry row whose `set_unix_ms` or `channel` cannot be read (the v3 reader holds both to their form, and, fix round 2, both read the one table of the channels a row may name, so no record it accepts gives one: the word stays for the case it would not hold) | the default, the record naming no setter | `entry_unreadable` |

Fix round 1: no value is refused for its length. The goal store keeps a value of up to 1024 bytes
of canonical text ([resource-targets.md](resource-targets.md), `entries[i].value`), and the record
carries it in a `json` key of the same bound, so every value a run is to read of a set value fits
(`value_too_long` is gone).

**A variable that does not apply** takes no value set on the application and no value given by
hand: the run reads its default, whatever the application holds, and a direct run that gives it a
value is refused (`run_variable_not_applying`, "A direct run given values" below). A value the
dispatched task's rule carries is not affected: it is handed to the run as item 0 of the
resolution above says, judged against the package's own declaration only, never by the root's
judgement. The Runtime runs the root check (`check_root_variables`; until
Workflow #455 G-SLx, 0.12.77, with `IrreversiblePackages`; the rules stay the contract crate's,
`variables_not_applying` gives each name its word) where it can judge the root. Fix round 2: the rules of "does not apply" have one
copy, the contract crate's `judge_root_variables`, which the workbench, the table without a
composed standard pack and `standard-pack check` all call. It takes the goal document as its
reader read it (`RootGoalDocument`): absent, accepted with its entries (each takes the name it
uses for anything but a placement), refused (it applies no entry and takes no name) or unreadable
(no name of the root applies that no other rule already keeps: `goals_unreadable`); and it
answers, per name, the packages that declare it, its first declaration, and why it does not apply
with the detail of the cause (`RootVariableVerdict`; "What the next slice reads" below).
`standard-pack check` never passes an unreadable file: a `goals.json` it cannot read is its usage
error naming the file, and it checks nothing further, so it answers no root of which the Runtime
would judge otherwise; for every file it can read, absent, accepted or refused, its problems
(since 0.12.145 its refusal) and its provenance listing come from the same judgement as the
Runtime's.

- **With a composed standard pack** (fix round 1, the coordinator's ruling: the judgement is the
  root check's, over the whole root). The scheduler workbench runs it where it already reads the
  whole root, at each read of a game root (`read_declarations` of
  `crates/runtime-host/src/host/standard_pack_schedule.rs`): over every package of the registry, a
  package no rule runs included, read with the Runtime's metadata reader (until Workflow #455
  G-SLx, 0.12.77, with the rule of irreversibility built from what every package provides and what
  its remedies list), against the names the root's `goals.json` takes for anything but a placement, read with the contract crate's
  reader (`parse_standard_pack_goals`): an accepted file's names, none for a refused or absent file,
  and, for a file that cannot be read, every name of the root does not apply (`goals_unreadable`).
  Fix round 2: a refused file and one that cannot be read are each `standard_pack_goals_not_applied`
  (warning, ladder class `none`; `game`, `path` and the required `goals_failure`, `refused` with
  the reader's first problem as its cause, a `standard_pack_root_invalid` naming the file, or
  `unreadable` with the operating system's failure as its cause), recorded once per sha256 of a
  refused file and once until an unreadable one reads again: the root runs, and only its goal
  document is not applied, which `standard_pack_root_invalid` and `standard_pack_root_unreadable`
  do not say (for every other root file they mean the root is not composed). The parsed document,
  or why it is not applied, is kept with the root's declarations and, from one check to the next,
  in the workbench's state. The workbench reads a root again at a check (at most once per
  `standard_packs.check_interval_ms`) when `schedule.json`, `bundle.json`, `goals.json` or the
  declaration files of a package it registered changed, so a package replaced in place is judged
  with its new declaration after the next read; it keeps each game's judgement in memory and
  builds the table a dispatch reads from memory (no file and no ledger read at a dispatch). A game
  whose root fails at a check keeps its last judgement; its instances have no goals in effect
  meanwhile, so each of its variables reads its default. Fix round 2 (the coordinator's ruling:
  this text is right, and the code follows it): while a game's root fails its check, or its
  composition is refused or not activated (the games the workbench notes as uncomposed, whose
  instances' target records the cycle leaves out), nothing says whether a variable applies: each
  check builds the table with those games unjudged, so every variable of their instances reads its
  default with `root_unchecked`, the record says so and `goal_value_not_applied` is written once,
  as for any value not applied. The first composition of every game that succeeds judges them
  again. What the workbench notes is what the code does (`note_uncomposed`): a check adds to the
  note the games whose root failed and, when the composition is refused, every game in use whose
  files the generation in force does not hold as they are now; the next check does not clear the
  note by itself, only a check whose composition of every game succeeds. Two states follow from it,
  which the coordinator confirms as they are:
  - *A sound root, judged, in a game whose generation in force does not hold its present files*
    (another game's root is broken, or the whole composition was refused, as for its size): the
    values set on its applications read their defaults, the record says `root_unchecked`, and
    `goal_value_not_applied` is written once per value; they apply again when a composition
    succeeds.
  - *A game whose `schedule.json` is refused and that falls back to its earlier fragment* counts as
    composed: it is not noted, and the values set on its applications apply.
- **Without a composed standard pack** (a configured catalog), as V2 built it: once per remedy
  table, over the packages the table reads, grouped by the game of the instances each catalog task
  covers: each package once in catalog order, no `goals.json` (so `goal_name_conflict` and
  `goals_unreadable` do not arise there); a task whose package could not be read adds nothing to
  its game's judgement (until Workflow #455 G-SLx, 0.12.77, it counted as an unreadable package of
  its game, the safe side of the rule of irreversibility). The table is built at the first
  evaluation under a catalog, again when the procedure manifest in place changes, and at the remedy
  table's interval while a round is open, a stop recorded or an instance waits for its client
  update; it is memory only and dropped with the table. A package no catalog task binds is not
  read there.

Each name the check reports takes the word of its problem (one word, one cause):

| The root check's problem | `variable_problem` |
|---|---|
| `variable_conflict` at a declaration | `declaration_conflict` |
| `variable_conflict` at the name (a `goals.json` entry) | `goal_name_conflict` |
| `variable_out_of_limits` | `name_out_of_limits` |
| `variable_cap_range` | `cap_range` |
| (fix round 1) the root's `goals.json` could not be read | `goals_unreadable` |
| no check judges the instance's game now: with a composed standard pack (fix round 2), the workbench notes the game uncomposed (its root failed a check, or a composition was refused while the generation in force did not hold the game with its present files), until a check whose composition of every game succeeds; without one, the table was built before an instance of it was known | `root_unchecked` |

Two words of the vocabulary no build gives since Workflow #455 G-SLx (0.12.78): `irreversible_by_root`
(until 0.12.77 the word of `variable_irreversible_by_root` when a declaring package provided or
listed a capability a package of the root marks irreversible) and `package_unreadable` (fix round
1, its word when only a package of the root that could not be read made the rule count every
package). They stay in the vocabulary for the records earlier builds wrote; a package of the root
that cannot be read keeps no other package's variable from applying since.

**A dispatched package whose variables cannot be read** (fix round 2). With a composed standard
pack, a dispatch whose package the workbench could not read (a declaration file's metadata, the
reader's refusal, a package without a registry entry, or a game root it has not read since the
start) has no variable in the table: the dispatch carries no `variable_values` and its run reads
the package's defaults, whatever is set. Nothing is skipped silently: the cycle writes
`goal_value_package_unreadable` (warning, ladder class `none`; `instance_id`, `task_id`,
`package_id`, all required), once per (application, package, state of the package's files: its
declaration files' marks and the reader's refusal) after a start, in memory only, as a Warning
`runtime.failed` record of the policy driver; the package's own `standard_pack_package_unreadable`
says why it cannot be read. Workflow #500 SV-2: such a dispatch hands no value its task's rule
carries either, and no set value holds its candidate back, since which variables the package
declares is not known. Without a composed standard pack the remedy table names such a package
on its developer line (`actingd remedy_table unreadable`), as before.

**The overlay.** Each variable is overlaid as `session.dispatch.parameter.<name>`, the key remedy
parameters use, with its kind's type (`PackageVariable::fact_value`): a `choice` a string, a
`switch` a boolean, an `integer` an integer, an `ordered` variable a record list of one row
`{key, rank}` per key in its order, `rank` from 1. It is observed at the dispatch's admission, in
instance scope, with confidence 1000 and no expiry, after the parameters and before the schedule
values, in every instance fact snapshot the host takes for the run (the select steps' and the
designated effects' cap read, and, Workflow #477 LR-1 since 0.12.79, a linear plan's press counts'
read, one read before the run's first capture), and the select step's `input_sha256` covers it. A
policy reads a `choice` as an `enum_string` fact, a `switch` as `boolean`, an `integer` as `integer`
(an `integer_compare` threshold, or `max_repeats: {fact_key}`, whose cap of 0 to 1000 the root check
holds the variable to, or, Workflow #477 LR-1, a press step's `presses: {fact_key, minus?}`, read as
such a cap is and held by the root check alike, [linear-steps.md](linear-steps.md), "Pressing on one
page"), and an `ordered` variable through `keyed_fact` (key column `key`, column `rank`). So what
reads a dispatch parameter is a select step's policy, a page graph's designated effect cap and a
linear press step's count. Within one package a variable and a parameter never share a name (`variable_name_taken`),
so one overlay holds each key once; a name shared across packages is overlaid only for the run of
a package that declares it. The kernel reads the dispatched value (`value_json`) under the
prepared package's own declaration, so a package changed since its dispatch reads the default for
a value it no longer takes; the dispatch's record still says what was dispatched.

**A limit, now recorded** (fix round 1; Workflow #463 CH-1, 0.12.71): a package replaced between
a dispatch and its run's start may read the default while the dispatch's record says `set`: the
dispatch judged the value under the declaration the workbench last read, the run under the one it
prepares. The record names the declaration's `declaration_sha256` only in the warning. Since CH-1
the run's admission record says what the run read ("The run's admission record"): it lists only
the values of its dispatch the run read, so such a run's record names no value for that variable
(it read its default), and its `content_hash` is the content it was prepared with.

**The record.** The dispatch's `policy_dispatch_parameters` reason (an existing info outcome)
gains `variable_values`, one record per variable of the package in declaration order:
`{variable_name, variable_source, value_json?, set_unix_ms?, set_channel?, variable_problem?}`,
and (fix round 2, in the ledger record only) `value_sha256?, value_bytes?, value_json_left_out?`.
`variable_source` is `set` or `default`, or (Workflow #500 SV-2, since 0.12.81) `rule` for the
value the dispatched task's rule carries, with `set_unix_ms` and `set_channel` when the
application holds a value (then the same one) and never a `variable_problem`; `value_json` is the
value the run reads, as compact JSON,
a key of the type `json` (fix round 1: up to 1024 bytes, the goal store's bound; absent for a
default longer than that, which the run reads from its package, and, fix round 2, in a ledger
record whose text did not fit, "The record's size" below); `set_unix_ms` and `set_channel`
are the entry row's whenever the application holds a value, applied or not, and both can be read;
`variable_problem` says why a set value was not applied, or (fix round 1) `keys_left_out` that an
`ordered` value was applied in part, its source `set`. A pair whose remedy plan
gives it no such reason gets one of these values alone. A package without `variables` gets no
record: its reason chain is byte for byte as before.

**The record's size** (fix round 2). The dispatch's reasons are recorded in its policy dispatch
intent event, at most 128 reasons, each an outcome in its record form, whose bound is an
envelope's 32 KiB less the envelope's own room (`ENVELOPE_BODY_BUDGET`, 32 640 bytes; the emitter
cuts only `raw_text` and links to keep it, never a value); the event sets no byte bound of its own
beyond its reasons' (a query page holds 768 KiB, a frame 1 MiB). Sixteen values of 1024 bytes (the
most a package declares, each the most the goal store keeps, an `ordered` list of 32 keys with
64-byte names) take about 20 KB and fit; beside the most the same reason carries otherwise (64 run
parameters of 64-byte names and values, the schedule and spend values) they do not, by about
600 bytes. So the ledger records such a reason in its recorded form
(`recorded_dispatch_parameters`): for a value whose text does not fit, the longest first until the
reason fits, the record carries `value_sha256` (the text's sha256) and `value_bytes` (its length)
in place of `value_json`, and `value_json_left_out: true`. The dispatch is never dropped and the
run reads every value whole from the reason chain it was admitted with, in memory; the intent
event and a replay's comparison are built from the same recorded form. A reason that fits, and
every other reason, is recorded as it is. No persisted shape changes: SS-6 added values
to the same reason the same way, and every 0.12 reader keeps an outcome's values as a map without
a key check, so the ledger, the console and the Lab of 0.12.60 read such a reason as before and
show the values they know.

**The warning.** `goal_value_not_applied` (warning; runtime-host) is written when a new dispatch
does not hand its run a value set on the application, once per (application, variable name,
declaration sha256, and, fix round 1, the stored value's sha256) after a start, so a person who
replaces one value not applied by another is warned again, as a Warning `runtime.failed` record of
the policy driver (`policy_fact_rows_exceeded`'s form): `instance_id`, `task_id`, `package_id`,
`variable_name`, `declaration_sha256` and the required `variable_problem`. "Once" is kept in memory
only: after a restart it may be written once more; no state file and no record keeps it. Nothing
is refused and the run goes on with the default. A value applied in part (`keys_left_out`) is not
warned.

**Runs without a dispatch.** A direct run whose request gives no value (since S3-8 a direct run
may be given values, below), a run the host starts itself, a Lab run and the offline replay read
every variable at its default and record nothing, as parameters do (`default_run_values`). The
Lab's scan replay (`actinglab replay --select <operation> --scan
<file>`) takes `--variable <name>=<json>`, the counterpart of `--parameter`: the value replaces the
variable's default when the declaration takes it exactly as given; a name the package does not
declare, a value it does not take, or a right side that is no JSON is `validation_failed` naming
`--variable` with `argument_problem` `not_recognised`, a name given twice `repeated`, and (until
0.12.88) `--variable` without `--select` `conflicting`. Workflow #455 TK-1 (since 0.12.89): the
whole replay and `package dry-run` take the same `--variable` by the same parser and judgement,
and a variable only a rule gives, which has no default, is read only when given ("A variable a rule
gives").

**A direct run given values** (Workflow #463 S3-8, S3-9, Runtime 0.12.68, register §1.444;
`runtime-client` 11; [runtime-interface.md](runtime-interface.md), "The variable values of a
contained run"). A direct run's request may carry `variables` (`{name: json}`, at most 16, each
under a name of a variable's form). The host judges them in the run's preparation, before any
record, claim or lease, each in the order of its name, with the dispatch's own pieces and no
second judgement: a name the package does not declare is `run_variable_undeclared`; a variable
that does not apply on the instance now, as the variable table a dispatch reads says it
(`VariableTable::root_word` for the instance's game, "A variable that does not apply" above), is
`run_variable_not_applying` with that word; a value is judged by `resolve_variable` as the
application's stored entry set through the request's channel, and anything but the value taken
whole (`set` and no word) is `run_variable_value_refused` with the judgement's word, an `ordered`
value a dispatch would take in part (`keys_left_out`) included, as `EditGoal` refuses it; a
judgement that gives neither the value nor a word, which cannot happen, is
`run_variable_unjudged` (the 0.12.68 train's fix round). Each is Denied with `package_id` and
`variable_name` (and `variable_problem`), and nothing runs. The
values pass into the run's parameters by the line a dispatch's values pass through
(`dispatched_variable_values`, `with_variables`), so the package reads each as
`session.dispatch.parameter.<name>` with its kind's type, and a variable not given reads its
default; a request without values reads every default, as before. S3-8 recorded nothing of a
direct run's values, as nothing of its parameters: its command record carries no parameters, and
recording them needed a new ledger member, which Workflow #463 CH-1 adds (0.12.71, ledger
revision 9, "The run's admission record"); the parameters are still not recorded. actinglab's `run
start --variable <name>=<json>` (repeatable) reads the values with the scan replay's own parser
(`lab_ops::core_ops::parse_variables`, one function for the three commands) before anything is
sent (fix round 1: more than 16 of them are `--variable` `out_of_range`, the word of a count out
of its range), and without `--variable` sends the request of revision 10 byte for byte;
`standard-pack trial` sends the values its plan shows
([standard-pack-trial.md](standard-pack-trial.md), "The run"). A Runtime below revision 11 cannot
decode a request that carries values: it ends the connection, nothing runs, and the client reports
the connection ended.

**The run's admission record** (Workflow #463 CH-1, Runtime 0.12.71, ledger revision 9; register
[v012-register.md](v012-register.md) §1.455; the owner's ruling of 11-16 on board #463, option A
of question 220). The run's `task.requested` (`PackageAdmitted`) carries the optional member
`variables`: the values handed to the run from outside, sorted by name, each
`{variable_name, value_json}` with the value's compact JSON text when that text is at most 1024
bytes (`MAX_VARIABLE_VALUE_JSON_BYTES`), else `{variable_name, value_sha256, value_bytes}`, the
text's SHA-256 (64 lowercase hexadecimal digits) and length only (`AdmittedVariable`):

- a direct run, the trial's run included: the values its request gave (judged before its
  admission, "A direct run given values", so each is the value the run reads); a variable left
  to its default is not in it, since its request handed it none;
- a policy run: the values of its dispatch's `variable_values` that the run read, each as it read
  it, judged under the declaration of the package it prepared by the rule of its overlay
  (`dispatched_variables_read`, beside `dispatched_variable_values`): a variable the dispatch
  names no value for, or whose value that declaration no longer takes, reads its default and is
  not listed; an `ordered` value taken in part is listed as the run read it. So it holds every
  value its dispatch carried and the run read, defaults included (a dispatch hands down a default
  of at most 1024 bytes as it hands down a set value, "The record" above), and does not say which
  were set and which were defaults (CH-1 fix round 1, the coordinator's ruling: the code stays as
  it is): the member is what was handed to the run from outside, and the dispatch's own reason
  says where each value came from (`variable_source`; Workflow #500 SV-2: a rule's value is listed
  as any other, its reason saying `rule`);
- a run handed no value (none given, a package without variables, a run the host starts itself)
  writes no `variables` member: its record is byte for byte the record without it.

Beside it, `content_hash` is the content hash the admission measured on the bytes it read
([policy-suspension.md](policy-suspension.md), "Content hash"). Both are only recorded: nothing
reads them to decide, the record's validation refuses a malformed member
(`invalid_task_semantic_payload`), and the public projection a client reads carries neither (the
coordinator's ruling: no data value leaves through it). The Lab's own reading of the record and
the ledger tools read them; `run show` answering them is a later slice. Which tiers of the
projection and which exports carry them (an exported evidence package does, so a person who hands
one on hands the values too): [ledger-observer.md](ledger-observer.md), "Later rulings applied",
item 1.

**The admission record's size** (CH-1 fix round 1). With a value's text recorded whole only up to
1024 bytes and at most sixteen values (a package declares at most 16 variables, a direct run's
request carries at most 16 values), the record is about 20 KB at most: an entry of a 1024-byte
text, escaped once inside the record (about 1.09 KB for a list of 32 keys), with its name takes
about 1.2 KB, sixteen of them about 19 KB, and the content hash and the rest of the fact well
under 1 KB. A longer text is recorded by its SHA-256 and length and can come only from a direct
run (a dispatch hands down no text above 1024 bytes). Nothing refuses, cuts or fails on it:
neither the ledger nor this fact's validation sets a byte bound on the record, and the bounds a
record meets on its way out,
a query page's 768 KiB (`MAX_RUNTIME_EVENT_QUERY_RESPONSE_BYTES`) and a frame's 1 MiB, are far
above it; the 32 640 bytes of an outcome's record form ("The record's size" above) bound outcomes,
not this fact.

**What the next slice reads** (fix round 2, for V3's view; no request, Lab row or view is added
here). From memory, never from a file:

- `RuntimeHost::standard_pack_goal_roots` (`None` without a composed standard pack): per game root
  the workbench read, a `StandardPackGoalRoot` kept from one check to the next, with the variable
  table its last check built (`StandardPackGoalRoots.table`, the one a dispatch reads):
  `goals` (`RootGoals`: absent, accepted with the parsed document, refused with its problems and
  sha256, or unreadable with the operating system's failure) and `variables`
  (`RootVariableJudgement`).
- `RootVariableJudgement::verdicts`: per name of the root, in the order the root first declares
  it, a `RootVariableVerdict`: the packages that declare it, its first declaration, and when it
  does not apply a `NotApplyingCause`, the word and its detail (`VariableCause`: the packages whose
  declaration conflicts, the type of the `goals.json` entry that takes the name, the name's place,
  or the packages that read it as a cap and the member at fault; until Workflow #455 G-SLx,
  0.12.77, also the packages that cannot be read and, per declaring package, the capabilities that
  made it irreversible);
  `RootVariableJudgement::unreadable_packages`: the packages of the root that could not be read.
- `VariableTable::root_word(game, name)`, the word that keeps a name from applying on an instance
  of the game now (`root_unchecked` while no check judges its root), and the policy crate's
  `resolve_variable(declaration, stored entry, word)`, the one function that judges a stored value
  against a declaration: the dispatch calls it, so a view that calls it with the instance's entry
  (`stored_v3_entries`) reads what a dispatch would read, the value or the default with the word.

## Reading and setting a value by name

Workflow #463 V3 (Runtime 0.12.61, register §1.383; [runtime-interface.md](runtime-interface.md),
"Goal request kinds"). A person in the console and an agent through the Lab set a variable's value
on one application by its name; the store is the application's `session.resource_targets` v3
record ([resource-targets.md](resource-targets.md), "One value by name").

- **`GoalView`** reads memory only (the owner's ruling): what the scheduler workbench keeps of the
  game root from one check to the next ("What the next slice reads" above) and the remedy table the
  last evaluation built for the active catalog and procedure manifest; it reads no package and no
  file. Until both are there (after a start, before the first check) it answers the declaration
  `not_checked_yet` and lists nothing; fix round 2 of #1731: one word per cause, `root_failing`
  when the workbench checks the root and no check since the start could read it (with the file
  and why, the root to be repaired), `no_schedule` when the game has no standard pack root with
  `schedule.json` (nothing to check). Then it lists the entries of the root's accepted
  `goals.json` in their order and each variable of the packages the active catalog binds on the
  application once (a variable two packages declare once, with both), at its place when
  `goals.json` places it, else after the entries in the order the packages declare them: its
  declaration as `control.json` writes it (`default_origin` `model` when it says so), its default,
  the stored value with who set it and when, and what the next dispatch hands its run, as "The
  run" resolves it over the same projection and the variable table a dispatch reads
  (`effective_json`, `source`, the `variable_problem` word): a value not applied, or a variable
  that does not apply, is `not_applied` with its word and, when the word is the root's judgement's,
  its detail (`variable_cause`: the packages that declare it otherwise, the `goals.json` entry's
  type, the name's place, or the cap's readers and member; its members
  `irreversible_capabilities` and `unreadable_packages` stay in the shape, which Workflow #455
  G-SLx does not change, and no Runtime of 0.12.78 or later answers them); a value applied in part is `in_effect` with `keys_left_out` and the keys
  left out. Workflow #500 SV-2 (since 0.12.81, register §1.511): with rules that carry values the
  next dispatch's value is no longer one per variable. The view resolves each variable from the
  value set on the application and the default alone (`VariablePlan::resolutions`); a stored value
  that is applied is shown as before (`source` `set`, its value), since every dispatch then hands
  it (a rule that carries another value is held back); without one, a variable that a catalog task
  bound on the application carries a value for (its rule's `variables`) names no `effective_json`,
  `source` or `display`: the rule of the task that runs decides. Its state and word are as before
  (`not_applied` with the word of a stored value not applied). The rules' values are not listed
  (a new member would move `runtime-client`); the composed catalog holds them. Beside the bound packages that declare a variable (`packages`), the root's other
  packages that declare it are named `unbound_packages`. A placement whose variable no bound
  package declares is `not_offered`. The view judges no stored value itself. A stored value no
  entry shows (no tier, no placement, no listed variable: a value under a heading's name
  included) is an orphan. The bound packages' remedy parameters are listed beside them,
  read-only.
- **`EditGoal`** sets or clears one value. Its checks read the record they are about to change,
  so they run under the fact write gate, after the version comparison: a request of another
  version is `fact_observation_version_conflict` whatever its value. A page not in memory yet is
  `not_checked_yet` (send it again after the next check), a root no check since the start could
  read `root_failing`, a game without `schedule.json` `no_schedule` (asking again does not help;
  every name, a resource goal that needs no declaration included); a variable that does not apply is refused
  `variable_not_applying` with its `variable_problem`; a name the root declares that no bound
  package declares (a placement, or a variable of an unbound package) is `not_offered`; a value is
  judged by the dispatch's own function (`resolve_variable`), so `set` takes exactly what a
  dispatch applies whole, and a refusal says the judgement's word as a write (`goal_problem`
  `wrong_type`, `not_an_option` (a key a dispatch would leave out included), `out_of_range`,
  `off_step`, `key_repeated`, `count_out_of_range`), and the value is held to the store's 1024
  bytes (`value_too_large`); a remedy parameter's name is `remedy_parameter` and is never written.
  `clear` removes what is stored under the name whatever its entry is (a value nobody can remove
  must not exist): the next run reads the default.
- **The Lab**: `actinglab goals <inst> [--package <id>]`, `goals get <inst> <name>`, `goals set
  <inst> <name> <json> [--expected-version <n>]`, `goals clear <inst> <name>
  [--expected-version <n>]`, and `package variables --package <dir>`, which reads one package
  directory's declaration through the Runtime's metadata reader without a Runtime; their MCP tools
  `ac_goals`, `ac_goals_get`, `ac_goals_set`, `ac_goals_clear` and `ac_package_variables` answer the
  same lines.

## Interface

`package` revision 14 ([component-interfaces.md](component-interfaces.md)); revision 13 is
Workflow #463 K1's, a `linear_steps` task with a select step. A bundle whose packages declare
variables declares `package` [14, 14] (the contract crate's `VARIABLES_PACKAGE_REVISION`); a
bundle without them keeps its revision, and the Runtime declares [3, 14] ([3, 15] from Workflow
#463 K2 on, the same release: the `package` row 15, a `linear_steps` task's ending pages).

- **An older Runtime** refuses a pack that declares `variables`: every admission path runs the
  declaration gate on `control.json`, which closes its members, so the pack is refused
  `resource_declaration_invalid`, `UnknownField` at `/variables`, before the kernel's own reader
  (which would ignore an unknown member) is reached. Nothing ignores the member silently.
- **An older installer** (its `package` range ending below 14) refuses a bundle that declares
  [14, 14] through its `package` edge (`interface_edge`), in the plan, before the hold and any
  write. **This build's installer** (fix round 1, as `goal_undeclared` holds a bundle that carries
  `goals.json`) refuses a bundle whose packs declare variables (a pack's `control.json` with the
  top-level member `variables`) and that declares a `package` maximum below 14: `pack_invalid`
  caused by `standard_pack_root_invalid` with `variable_undeclared` at `<zip>\interfaces.json`, the
  pointer empty, `package_id` the first such pack, in the plan, before the hold and any write.
  `place` reads only the member's presence; what the variables declare is admission's.
- **`goals.json` version 2** (fix round 3): the revision also brings version 2 of the goal
  declaration, whose placements name these variables; a bundle that carries the file declares
  `package` [14, 14] (`GOALS_PACKAGE_REVISION`), and this build's `place` refuses one that
  declares a maximum below 14 (`goal_undeclared`, by the mechanism of revision 12). The programs
  of 0.12.60 read version 1 only: their Runtime opens no `goals.json` and runs the root as without
  it; their installer (range [3, 12]) refuses a bundle that declares [14, 14] at its `package`
  edge (`interface_edge`); their Lab's goal check reads a version 2 file as `malformed` at
  `/schema_version`, each placement `goal_type_unknown`, so `standard-pack check` warns and
  checks the root as without it, and `package bundle --goals` refuses the bundle
  ([standard-pack-goals.md](standard-pack-goals.md), "Interface").
- **A rollback** below 14 stays open while no root holds a pack that declares variables; a root
  that holds a version 2 `goals.json` runs on 0.12.60 as without the file.
- `ledger`, `runtime-client`, `actingd-config` and `runtime-outcomes` do not move: nothing persisted
  carries a variable in V1, and no request or answer of the workbench changes.
- **A build that declares 14 hands the values to a run** (Workflow #463 V2, the same release,
  register §1.382): the coordinator ships no 0.12.61 without it, so no installation holds a
  Runtime that admits a pack's `variables` and runs it on its defaults alone. V2 moves no
  revision: `variable_values` is an optional value of the existing `policy_dispatch_parameters`,
  `goal_value_not_applied` a new warning in an existing record form, and no request or answer
  changes. Fix round 2 adds no revision either: two warnings in existing record forms
  (`goal_value_package_unreadable`, `standard_pack_goals_not_applied`, with the vocabulary
  `goals_failure`), three optional fields of a `variable_values` record, and an in-process read of
  the workbench's state (`RuntimeHost::standard_pack_goal_roots`), no request. A build of 0.12.60
  reads the new codes as unknown spellings and the new fields as values it keeps in its map.
- **`runtime-client` 11** (Workflow #463 S3-8, S3-9, Runtime 0.12.68,
  [component-interfaces.md](component-interfaces.md), row 11): the request member
  `ContainedTaskRequest.variables`. `min` stays 3: a request without it is the request of revision
  10, and no answer changes. `package`, `ledger`, `actingd-config` and `runtime-outcomes` do not
  move.
- **`ledger` 9** (Workflow #463 CH-1, Runtime 0.12.71, [component-interfaces.md](component-interfaces.md),
  the `ledger` row 9): the admission record's optional `content_hash` and `variables` ("The run's
  admission record"). One way; a build that declares [3, 8] cannot read a ledger that holds one.
  `runtime-client`, `package`, `actingd-config` and `runtime-outcomes` do not move.
- **`package` 23** (Workflow #455 G-SLx, Runtime 0.12.78, register §1.501,
  [component-interfaces.md](component-interfaces.md), the `package` row 23; 22 is another slice's
  of the same release): a pack whose `control.json` declares `variables` beside a `provides` entry
  that marks its capability `irreversible: true`. Every Runtime before it refuses such a package
  at admission (`contained_task_control_invalid`, `reason=variables_on_irreversible
  json_pointer=/variables`, before `PackageAdmitted`, at every run), and its metadata reader
  refuses it too, so its workbench counts it a package that cannot be read; that is why it takes
  a revision, by the `package` row 13's reasoning ("What a range means": a bundle's maximum is the
  revision its packs need). A pack without such a pair keeps its revision (variables beside a
  reversible capability stay 14), so the Runtime declares [3, 23]; a bundle whose packs hold the
  pair declares `package` [23, 23], which `standard-pack build` counts for such a pack and for no
  other ([resource-verify.md](resource-verify.md), "The `package` revision"). The installer of
  0.12.77 (its range [3, 21]) refuses such a bundle through its `package` edge
  (`interface_edge`), in the plan, before the hold and any write; this build's `place` asks
  nothing of 23, as of revisions 13 and 15 to 21, so a bundle that declares less is placed as it
  declares, and an earlier Runtime then refuses that package at every run. A rollback below 23
  stays open while no root holds such a pack. `ledger`, `runtime-client`, `actingd-config` and
  `runtime-outcomes` do not move.
- **Workflow #500 SV-2** (Runtime 0.12.81, register §1.511) moves no declared range. A rule's
  values are a feature of `schedule.json`, which goes by `requires` (`rule_variables`, a new row of
  the configuration manifest's subsystems), not by `package`; the composed task's new V2 member
  `variables` is read only by a build that names the subsystem, and a build that does not refuses
  the file at `requires` first; `variable_source` gains the word `rule` and the catalog the info
  code `goal_value_excludes_rule` and (fix round 1) the warning code `goal_value_rule_refused`
  (`runtime-outcomes` stays 1: a word and codes in the catalog);
  `variable_values` and `task.requested.variables` keep their shapes (`ledger` stays); `GoalView`
  leaves out two optional members it had always answered (`runtime-client` stays); no
  configuration key (`actingd-config` stays).
- **`package` 26** (Workflow #455 TK-1, Runtime 0.12.89, register §1.532,
  [component-interfaces.md](component-interfaces.md), the `package` row 26): a variable's
  `given_by`. Every Runtime before it refuses such a package at its declaration gate and at
  admission (`variables_invalid` at `/variables/<i>/given_by`: the member is unknown to its
  reader, which closes an entry's members), so it takes a revision, by the `package` row 13's
  reasoning. A pack without the member
  keeps its revision, so the Runtime declares [3, 26]; a bundle whose packs hold it declares
  `package` [26, 26], which `standard-pack build`'s revision table counts for such a pack and for no
  other. The installer of 0.12.88 (its range [3, 25]) refuses such a bundle through its `package`
  edge (`interface_edge`), in the plan, before the hold and any write. `ledger`, `runtime-client`,
  `actingd-config` and `runtime-outcomes` do not move: three codes and three words enter the
  catalog, no request, answer or persisted shape changes, and a root without such a variable
  composes, hashes, dispatches and records byte for byte as before.

## What arrives later

- **V3** (the Lab and the view), built in 0.12.61 ("Reading and setting a value by name",
  `runtime-client` 9): reading, setting and clearing a value per application through the Lab's
  command line and MCP, and the view. Not in it: the values a live run without a dispatch is
  given, which S3-8 and S3-9 add for a direct run in 0.12.68 ("A direct run given values"); no
  run's answer lists them.
- **V4** (the recording): built by #463 S2-6 and its fix round 1 (0.12.68, register §1.442, "What
  is built now, and what is not" above): every select of a recording generates its variable and the
  gate that reads it, and its default is changed after `record stop` by declaring the select again.
  Still to come: editing the options and the texts after `record stop`.
- **V5** (the console) shows and sets the variables on the goal page; **V6** moves the resource
  repositories' numbers and lists out of capability parameters into variables.

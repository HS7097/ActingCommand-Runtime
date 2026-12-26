# Declared remedies: "needs further processing" (Workflow #411 B15)

A run whose business result is not the result the business expects, for a reason the package
recognises and can explain, ends on a **mapped named outcome key whose mapping declares a
remedy**. The run is still a successful run with that key. The remedy is static package data: the
blocked mapping names an opaque `need` and the opaque `capabilities` that can serve it; a provider
package declares what it `provides`, optionally with named parameters whose options and default it
declares. Which capability runs, and with which parameter values, comes from the instance's target
record (written by a person or an agent), else the configuration, else the package defaults; with
none, the task stops and waits for a person. The scheduler holds the blocked task, dispatches an
allowed provider with priority, retries the blocked task once, follows a chain of at most three
layers, and stops for a person when a round is used up.

**Status.** Written ahead of its code (B15 R0); slices R1–R7 implement it: R1 the package members
and the bundle check (section 2, section 10), R2 the evaluator's plan (sections 3.3, 4, 5, 6, 7.2),
R3 the configuration keys (section 3.2), R4 the host (sections 5, 7.1, 8), R5 the run parameters
(section 4), R6 the choice writers (section 3.1), R7 the reports and the check-config notes
(sections 5.5, 10). Until R1, a package that declares `remedy` or `provides` is refused as an
unknown member, as today; until R4, nothing reads the declarations, the record or the keys, and a
run that ends on any mapped key is handled as today.

Everything here is game-neutral. Needs, capabilities, parameter names and option names are tokens
the packages declare; the examples use neutral placeholders (`need_a`, `cap_x`, `param_p`,
`opt_1`; pages `home`, `page_b`, `result`). No contract, default, code or test of the Runtime
names a game, a need, a capability, a remedy or an order of remedies.

## 1 Semantics

1. **What it is.** A mapping's `remedy` says: when the run ends on this key, the business result
   was not the expected one, and serving `need` may make it reachable. The run is a success with
   that key; its effect condition is whatever happened (`no_designated_effect`, or
   `designated_effect_completed` when part of the work was done before the block). The key
   travels, as every mapped key does, in the terminal's `scheduling_disposition`.
2. **What it is not.** An unrecognised screen, an unconfirmed step, a refused guard, a device or
   backend error, a timeout: these stay failures (the failure identity of
   [policy-suspension.md](policy-suspension.md), the immediate rerun, the recovery ladder). The
   Runtime never turns a failure into a remedy key. Only the package, by mapping a recognised page
   to a key, says "this is a known, explainable block".
3. **Opaque names.** `need`, capability, parameter and option names are tokens the packages
   declare. The Runtime compares them for equality and never interprets them. It has no built-in
   pairing of needs with capabilities and no order between capabilities, and it never chooses on
   its own between remedies (sections 3.3 and 6).
4. **Scope.** Policy runs only. A direct run (the Lab's `run start`, on the command line or through MCP) or a Lab run
   that ends on a remedy key ends as today: nothing is held or requested.
5. **Switch.** With `scheduling.remedy.enabled` `false` every remedy key is a plain named outcome
   again (no hold, no request); the package checks still run.

### 1.1 One general mechanism, never a fixed one

1. Nothing in the Runtime knows a need, a capability, a remedy or an order of remedies.
2. There is no built-in pairing and no fixed preference. The pairing need to capabilities is the
   blocked package's declaration; which capabilities may run comes only from the instance's target
   record, the configuration or the package default, in that order (section 3.3); with none, the
   task stops for a person (section 5.5). Between several allowed remedies the general ranking
   decides (section 6); no code, default or table orders them.
3. The same declarations serve every kind of block the packages can recognise: a resource at its
   cap that blocks a claim (one sink), a full storage that blocks an action (two alternatives, one
   irreversible, chosen by the target record), a currency that overflows unless spent, a stamina
   that is full. The worked examples belong to the resource repositories, never to the Runtime.
4. A remedy that nothing provides is a finding, never a silent no-op: a bundle and standard-pack
   check entry, a check-config note, and a visible stop at run time (section 10).

### 1.2 Parameters and package defaults

1. The package default is a declaration: with no target record and no configuration, it runs,
   irreversible remedies included, within the defaults the provider declares.
2. A provider declares named parameters with enumerated options and a default (section 2.2), the
   scope of its capability; a package that provides no irreversible capability may also declare
   variables outside `provides` ([package-variables.md](package-variables.md), Workflow #463 L4);
   the target record or the configuration selects values per instance (sections 3.1, 3.2); an unknown
   parameter or value is refused at write and stops the remedy at use (sections 3.1, 5.5), never
   ignored.
3. The chosen values reach the run as read-only facts (section 4); the package's own selection
   policy (filters, gates, ordering) applies them; the game's own protections stay the game's.
4. They are recorded in the dispatch's reason chain (`policy_dispatch_parameters`), so the ledger
   holds them without a new shape (section 8).

## 2 Package declarations (package interface revision 4)

### 2.1 The blocked side: `remedy` on a mapping (`task.json`)

```json
"scheduling_outcome": {
  "mappings": [
    {"outcome_key": "done", "effect": "designated_effect_completed", "terminal_pages": ["result"]},
    {"outcome_key": "blocked_k", "effect": "no_designated_effect", "terminal_pages": ["page_b"],
     "remedy": {"need": "need_a", "capabilities": ["cap_x", "cap_y"], "default": ["cap_x"]}}
  ]
}
```

| Member | Rule | Refusal |
|---|---|---|
| `remedy` | optional, at most one per mapping | `invalid_scheduling_outcome_declaration`, field `remedy` |
| `need` | a token `^[a-z][a-z0-9_]{0,63}$` | the same, field `remedy.need` |
| `capabilities` | 1 to 8 unique tokens of the same charset; never `none` | the same, field `remedy.capabilities` |
| `default` | optional; unique tokens, a subset of `capabilities`; absent or `[]` means no package default | the same, field `remedy.default` |

A package may declare remedies on any number of its mappings; two mappings may share a need. A
mapping without `remedy` serializes byte for byte as before. Unknown members stay refused.

### 2.2 The provider side: `provides` (`control.json`)

```json
"provides": [
  {"capability": "cap_x"},
  {"capability": "cap_y", "irreversible": true,
   "parameters": [
     {"name": "param_p", "options": ["opt_1", "opt_2"], "default": "opt_1"},
     {"name": "param_q", "options": ["opt_3", "opt_4", "opt_5"], "default": "opt_3"}]}
]
```

| Member | Rule | Refusal (`contained_task_control_invalid`) |
|---|---|---|
| `provides` | optional, 1 to 8 entries, capabilities unique | `reason=provides_invalid` |
| `capability` | the capability charset; never `none` | `reason=provides_invalid` |
| `irreversible` | optional boolean, default `false` | `reason=provides_invalid` |
| `parameters` | optional, 0 to 8 entries; **at least one when `irreversible`**: the declared consumption scope | `reason=provides_parameters_invalid` |
| `parameters[].name` | a token `^[a-z][a-z0-9_]{0,63}$`, unique across the package's whole `provides` | `reason=provides_parameters_invalid` |
| `parameters[].options` | 1 to 16 unique tokens | `reason=provides_parameters_invalid` |
| `parameters[].default` | one of `options` (required) | `reason=provides_parameters_invalid` |

Any execution mode that can be a policy task may provide capabilities. A package may both provide
capabilities and declare remedies; that is how chains form. A `control.json` without `provides`
serializes byte for byte as before.

### 2.3 Irreversibility and scope

- A capability is irreversible on an instance when any provider bound there declares it so.
- Its scope is its parameters: the package declares the options and the default (for example a
  default that consumes only a narrow class of items), and the package's own selection policy
  applies the values it is handed. The game's own protections stay the game's. The Runtime only
  guarantees that the run receives exactly the values chosen by the source order, each one an
  option the package declared.
- The package default counts as a declaration: with no target record and no configuration, an
  irreversible remedy runs with its declared defaults. The marker makes the package check require
  declared parameters, and it is recorded on every request (`irreversible` of
  `policy_remedy_requested`).
- There is no host-wide switch for irreversible remedies; `scheduling.remedy.enabled` and a
  provider package variant that stops at its confirmation page for a person's look (a resource-side
  choice) cover the first deployments.

### 2.4 Static rules (package check, kernel admission and the source parser alike)

1. The members parse with the rules above; unknown members stay refused. The source parser refuses
   the same violations as `resource_declaration_invalid` with the JSON pointer.
2. A package does not provide a capability one of its own remedies names (a one-package cycle):
   `contained_task_control_invalid` `reason=provides_own_remedy`.
3. Parameter names are unique across the package's `provides` and its `variables` (Workflow #463
   L4), so a name belongs to one capability or one variable and a run's overlay (section 4) is
   unambiguous.
4. No other rule is local; the rules across packages are in section 10.

## 3 Choices: target record, configuration, package default

### 3.1 The target record `session.remedy.choices`

An instance fact of the `session.` family, one record per scope (`instance` or `game`; never
`server`, whose id is not game-qualified), written by a person or an agent
([instance-fact-store.md](instance-fact-store.md), "Remedy choice facts", owns the key, its write
rule, its writers and its capacity). Its value is a `record_list` of rows whose fields are
strings:

```text
{row: "allow", need, capability}                  this source allows capability for need
{row: "none",  need}                              this source decides: no remedy for need
{row: "parameter", capability, parameter, value}  this source sets a parameter's value
```

The most specific record that applies to an instance applies as a whole (instance over game), as
for the pack schedule. A write that breaks the shape (a server scope included), or names a need,
capability, parameter or option that the packages bound to an instance the scope covers do not
declare, is refused as `session_remedy_choices_invalid` (`fact_key`, `field`, and `instance_id` for a meaning
error). Unknown names are refused, never ignored. It is a separate record from
`session.resource_targets`: a remedy choice gates (no choice stops the task) and carries
permissions with parameter values, while resource targets only score.

### 3.2 The configuration default

| Key | Default | Meaning |
|---|---|---|
| `scheduling.remedy.enabled` | `true` | the switch of section 1 item 5 |
| `scheduling.remedy.max_per_round` | `2` (1 to 8) | remedy requests per blocked layer and round (section 5.4) |
| `scheduling.remedy.choices` | `[]` | rows of the section 3.1 shape (a JSON list of objects), host-wide |
| `instance.<instance id>.scheduling.remedy.choices` | the section's list | an instance's rows; when set, it replaces the section's list as a whole |

All four are settable (`ConfigureSettings`, `ac_config_set`); their defaults live only in
`actingd.defaults.json` ([runtime-config.md](runtime-config.md)). A row that breaks the shape
refuses the configuration as `config_value_invalid` (with its `config_key`) at load, in
`actingd check-config` and in `ConfigureSettings`. A row whose names the packages do not declare
(an unknown need, capability, parameter or option) is a check-config note
`policy_remedy_declaration_unusable` (`remedy_problem` `choice_invalid` or `parameter_invalid`)
and, at use, a stop (section 5.5): loud, never ignored. The chain depth is fixed at 3 and is not a
key.

### 3.3 Resolution (per instance; the Runtime never fills a gap itself)

For a blocked pair whose key K declares `need` N and `capabilities` C:

1. **Allowed set.** The first source that names N decides it entirely:
   1. the target record that applies to the instance (instance over game, as a
      whole): its `allow` rows of N, or its `none` row of N;
   2. the configuration list in effect for the instance: its rows of N;
   3. the mapping's `default`;
   4. nothing: the pair stops, `policy_remedy_unchosen` with `remedy_problem` `no_choice`.

   A `none` row gives the empty set: the pair stops, `choice_none`. The allowed set is the decided
   set intersected with C; a decided capability outside C, or an empty intersection, stops the pair
   with `choice_invalid`. The deciding source is recorded as `remedy_source` (`target`,
   `configuration`, `package`).
2. **Parameter values**, per parameter of the provider's capability, independently: the target
   record's `parameter` row, else the configuration's, else the provider's declared `default`. A
   value that is not one of the provider's options is `parameter_invalid`: that provider is not
   requestable; with no requestable provider left, the pair stops. #503 PLACE-R fix round 1 (since
   0.12.107, [v012-register.md](v012-register.md) §1.569): where that value is a stored one (the
   target record's or a configuration row's; the option is not declared, or the capability does
   not declare the parameter of the row), the provider is not dispatched by its own rule either:
   it is deferred at position 8a with `policy_remedy_parameter_invalid` (`task_id`,
   `remedy_source`, `capability`, `parameter_name`), with no wake, unless a round already holds
   or stopped it. The one judgement of "this stored value does not resolve" is the one the
   round's requests read. Nothing is recorded: the reason stands on the instance's not-running
   row (`ac_overview`, `ac_schedule`) for as long as the value does not resolve, and it ends by
   itself at the first evaluation where the value resolves (chosen again, cleared, or the option
   declared again). A provider with no stored value reads its declared default and runs as
   before; the other parameter problems (an unreadable source, two values in one source) are not
   this code's and change nothing for the provider's own dispatch.
3. **Several allowed capabilities, or several providers of one:** all are requested; the existing
   ranking orders them (section 6). No fixed preference exists anywhere.

## 4 Run parameters (the channel shared with Workflow #411 B8)

- **Carrier.** Every policy dispatch of a task whose bound package declares parameters carries one
  info reason `policy_dispatch_parameters` with `run_parameters`: one record
  `{parameter_name, parameter_value, remedy_source}` per declared parameter of the package, its
  value resolved by section 3.3 item 2, and the source that gave it. A remedy request resolves the
  requested capability's parameters this way, and a normal policy run of a provider task resolves
  them the same way: a person's choice holds for every policy run of the package on that instance.
  The chain is persisted in the dispatch events, so the chosen values are in the ledger and survive
  a restart with no new member.
- **Overlay.** The host takes the values from the run's own reason chain, as the fact refresh's run
  reads its requested keys from its own chain ([scheduling/README.md](scheduling/README.md), "Fact
  Refresh"), and adds the record `session.dispatch.parameter.<parameter_name>` =
  `<parameter_value>` (string; instance scope; confidence 1000; observed at the dispatch's
  admission; no expiry) to every instance fact snapshot it takes for that run: the select steps'
  snapshots and any other in-run read of instance facts. The package's selection policy declares
  the key as an `enum_string` field with the declared options and should use
  `on_unknown: abort_evaluation` ([selection-policy.md](selection-policy.md), "In-task consumer").
  A package's variables (Workflow #463 L4, slice V2, 0.12.61) are overlaid under the same prefix
  with their kind's type, and their values and sources travel on the same reason as
  `variable_values` ([package-variables.md](package-variables.md), "The run"), whether remedies
  are on or off.
- **Runs without a dispatch** (direct runs, Lab online and offline runs): the overlay holds every
  declared parameter and variable with its declared default. Nothing is recorded for them; the
  defaults are package data, so the run is reproducible from the package. Workflow #463 V2: no
  request gives a live run without a dispatch a variable's value; that member is slice V3's.
- **Lab single-step evaluations** (#411 Lab RP): the kernel's `dry_run_select` and the scan replay
  (`actinglab replay --select <operation> --scan <file>`) evaluate one select step with the same
  overlay on the snapshot they evaluate, the declared defaults, observed at the evaluation's
  instant. The scan replay takes `--parameter <name>=<value>` and (Workflow #463 L4, slice V2)
  `--variable <name>=<json>`, each repeatable with one flag per
  distinct name: the value replaces that parameter's default, as a dispatch's chosen value does.
  A name the package does not declare (any name, on a package that declares none) or a value that
  is not one of the parameter's declared options is refused (`validation_failed` naming
  `--parameter`, `argument_problem` `not_recognised`), and a name given twice is `repeated`;
  neither is ever ignored. A package that declares no parameter evaluates exactly as before.
  `--variable` is refused the same way, naming `--variable`: a name the package declares no
  variable of, a value its declaration does not take exactly as given, or a right side that is no
  JSON is `not_recognised`, a name given twice `repeated`, and `--variable` without `--select`
  `conflicting`.
- **Never stored.** The overlay appends no record, takes no fact identity, and is not visible to
  `InstanceFactSnapshot` or `ac_facts`.
- **Reserved prefix.** `PublishFact` / `PublishFacts` of any key under `session.dispatch.` is
  refused as `session_dispatch_key_reserved` (non-fatal request error, before the fact write gate,
  from every origin, nothing appended).
- **Selection record.** The select step's `task.selection_evaluated` keeps its `input_sha256` over
  the snapshot, overlay included, so two runs that differ only in a value differ in that hash.
- **Schedule values (Workflow #411 B8).** A V2 catalog task may opt in with
  `dispatch_parameters: true` ([scheduling/v2/README.md](scheduling/v2/README.md)); absent, the
  catalog's bytes and hash are unchanged and nothing below applies. Every selected policy dispatch
  of such a task carries, with or without remedies, typed values on the same
  `policy_dispatch_parameters` reason (a reason of these values alone when the dispatch carries
  no `run_parameters`; such a reason leaves the package's parameters at their declared defaults),
  each only when it is known:

  | Key | Type | Value |
  |---|---|---|
  | `next_occurrence_unix_ms` | `unix_ms` | the least next occurrence after the evaluation of the clocks the task's trigger counts for its clock slots (every `clock` through `all` and `any`, none under `not`); absent without such a clock (or with an interval shorter than one hour) and when none occurs again |
  | `window_end_unix_ms` | `unix_ms` | the end of the instance's activity window at the evaluation (the profile the dispatch is admitted under) |
  | `last_in_window` | boolean | "the last round of the window": no such clock occurs again before `window_end_unix_ms`; absent when either is unknown |
  | `daily_remaining` | integer | "how many runs remain today": the runs the task's daily budget (`loop_budget.daily_limit`, its accounting group) and its activity profile's `daily_budget` still allow in the activity day after this dispatch, the fewer of the two, as the Runtime's admission preview counts them; SS-3 (since 0.12.30): only the written ones count, and with neither written it is absent |
  | `last_daily_slot` | boolean | "the last of today's budget": `daily_remaining` is 0; absent when `daily_remaining` is |
  | `spend_bounded` | boolean | #506 S3 (since 0.12.106; register §1.565): "does anything of the evaluation bound what this dispatch may spend". True when the dispatch carries spend values by the condition of "Spend values" below (a pool it consumes that it reserves, a pool it consumes whose lines take part, a pool it produces whose goal's gap is known), when a pool it consumes on net writes `spend_line` and has a line in effect on its instance, judged or not ([scheduling/README.md](scheduling/README.md), "A pool whose spending a line governs"), and in doubt: a reserve on a pool it does not consume, a reserve any task of the catalog declares on a pool it consumes, a pool it consumes that declares a valuation or its pending marker whose lines do not take part (the default lines, a candidate the lines do not constrain), a goal in force on a pool it consumes whatever the goal covers (under v1, a target whose pool it consumes), a goal in force that covers a pool it produces whose gap is not known, a goal record of the instance that cannot be read, and goals of the candidate left out because its game's root cannot be composed. False only when none of these holds. Always present: one function of the evaluation answers it and whether the dispatch carries spend values, so a dispatch that carries a spend value is never told false; what only `spend_bounded` reads is read for a task that opts in alone. Run counts, windows, cooldowns, budgets and the no-progress guard bound how often a run starts, not what one run spends, and do not make it true. #506 S4 (since 0.12.108; register §1.572): a press of a dialog's maximum is pressed in a dispatch's run only where this is `false` and no `run_cap` is carried, and refused before the run touches the device otherwise ([linear-steps.md](linear-steps.md), "The maximum") |

  The host overlays each as the record `session.dispatch.schedule.<key>` with its type
  (`timestamp_ms`, `boolean` or `integer`; instance scope; confidence 1000; observed at the
  dispatch's admission; no expiry) on every instance fact snapshot it takes for that run, beside
  the parameters, never stored. A run without a dispatch (direct, Lab online or offline, the
  Lab's single-step evaluations) and a dispatch of a task that does not opt in hold none: a
  package policy that reads one meets an unknown fact and its `on_unknown` decides. No package
  format changes; a package declares nothing to read them.
- **Spend values (SS-6, since 0.12.31; register §1.218).** Alice's ruling 100 (#386 comment
  6490879952: dispatch follows live account state, there is no "run task X N times") and ruling
  106 (do the highest-weight consuming task; until time joins the model the reserve line is the
  backstop). The Runtime knows how much may be spent and how much is still missing; the package
  reads the unit price and the dialog's cap on its screen. So every selected policy dispatch of a
  V2 task that reserves a pool it consumes, that (#477 LF-1, since 0.12.80; register §1.509), as a
  judged candidate, consumes a pool with a declared valuation whose lines in effect on its
  instance are written, or that produces a pool an active resource goal
  covers, carries these values on the same `policy_dispatch_parameters` reason, **with no
  opt-in** (`dispatch_parameters` is not needed; a reason of these values alone when the dispatch
  carries nothing else, which leaves the package's parameters at their declared defaults), each
  only when it is known:

  | Key the run reads | Recorded as | Value |
  |---|---|---|
  | `spend_allowance.<i>` | `spend_allowances` records `{effect_index: i, spend_allowance}` | for the entry `i` (from 0) of the task's own `consumes` whose pool the task also lists in `reserves`: the reserve gate's own available amount less that reserve's `at_least`, at least 0. The available amount is the pool's projected amount at the evaluation less the declared consumption of every other task of the instance whose latest dispatch the pool's latest reading does not show yet (the gate's step 3, [scheduling/README.md](scheduling/README.md), "Task Reserves"), read from the same entries at the same evaluation instant: the package is never told it may spend below the reserve line. So the gate holds every candidate whose allowance is below its declared consumption of the pool, 0 included, and a dispatched candidate's allowance always pays for at least one run. Absent for a consumed pool without a reserve, for a reserve on a pool the task does not consume, and while the projection is unknown (the gate holds the candidate then). A task without `reserves` has none. #477 LF-1 (since 0.12.80; register §1.509): also for the entry `i` whose pool's lines take part (a judged candidate; the pool has a declared valuation and its lines in effect on the instance are written, the instance's own set or the catalog's, [scheduling/README.md](scheduling/README.md), "Pool lines"), whether or not the task reserves it: the same available amount less the pool's hard line, or less the larger of the hard line and `at_least` where the task reserves it, at least 0; the lines' gate holds a candidate whose run would cross the hard line, so a dispatched one's allowance pays for at least one run. Absent while the pool's reading or one of its lines gives no value (the lines' gate holds the candidate then). A pool without lines, or without a valuation, and a candidate that is not judged (a manual request, a chain rider, an unmarked task) are as above. #477 LF-1, after the two reviews of #1872 (since 0.12.80; register §1.509): for a pool whose lines take part the available amount is the lines' gate's own reading `r` (every task's consumption its reading does not show yet taken off, the task's own included), so the allowance and that gate read one number; a reserved pool without lines is as above. After a run that was handed a `run_cap`, every pool its task consumes reads unknown until it is read after that run's end ([scheduling/README.md](scheduling/README.md), "Pool lines", "At each evaluation"), so no allowance is computed from a reading the run's turns made stale (the gates hold the candidate then). #455 SL3 (since 0.12.104; register §1.559, as the fix round after its review rules): a line gives no entry of its own; the entry `i` of a pool the task reserves that writes `spend_line`, has a line `L` in effect on the instance and is consumed on net (a judged candidate; [scheduling/README.md](scheduling/README.md), "A pool whose spending a line governs", "The turns"), when `run_cap` has a term (below; without one, nothing of the line), is the less of the reserve's allowance and `max(r − L, c)`, `r` the pool's amount as its lines read it and `c` the task's net consumption of it for one run in whole units: what the pool holds above the line, or the one run the benefit gate judged and pressed when that is less. A pool the task does not reserve has no entry, line or not. |
  | `gap_remaining.<j>` | `gaps_remaining` records `{effect_index: j, gap_remaining}` | for the entry `j` (from 0) of the task's own `produces`: the gap of the active resource goal on its pool that covers the task, in the pool's real units ([resource-targets.md](resource-targets.md): under a v2 policy the target on the pool that covers the task as its shortfall weight does; under v1 the target that names the task, on its pool); 0 when the goal is met. #455 RR3b (since 0.12.98, register §1.542): on a pool that writes `goal_tiers` ([scheduling/README.md](scheduling/README.md), "A goal's gap in two parts"), the part of the gap the recorded characters need while it is above 0, else the part a stored goal asks beyond it, the number the goal term of `run_cap` below divides too. Absent without an active goal (no record, a withdrawn, expired or unreadable one) and while the goal's gap is unknown (its inventory pending, its weight unresolved): absent means unknown. #455 RR3c (since 0.12.98, register §1.543): what follows a dispatch handed a `gap_remaining` it could close, its `run_cap` (1 without one) times the task's production of the pool per run in thousandths (as the goal term of `run_cap` below reads it) at least the gap times 1000: the pool is unknown (`fact_stale`) until a reading observed at or after that run's end ([scheduling/README.md](scheduling/README.md), "Pool lines", "At each evaluation"), and the goal's gap with it, so a later dispatch is handed no `gap_remaining` and no goal term of `run_cap` from the reading that run made stale. #455 RR3d (since 0.12.101, register §1.548): the turns told add up over the dispatches since the pool's reading, of any task, in the order of their admission, each compared with the gap it was itself told, so dispatches told fewer turns than their gap needs leave the pool read only while their sum stays below it; a later dispatch that carries no `gap_remaining` for the pool takes nothing away, and a run that failed at its entry counts for nothing. |
  | `run_cap` | `run_cap` | the runs the allowances pay for, the spend term: over the pools of the task's `consumes` that it also reserves, the least ⌊allowance / the task's declared consumption of the pool per run⌋ (the sum of its `consumes` `amount`s for the pool, as the gate reads it). #477 LF-1 (since 0.12.80; register §1.509): over the pools whose lines take part as well (the row above), each by its allowance the same way; and on the head of a pool's capped episode (a candidate of its block) that pool pays for at most ⌈(the available amount − `s`) / the consumption per run⌉, enough runs to bring the pool to where the episode is spent (`r ≤ S` and `r < T`; `s` the stop line, or one below the trigger line when the stop line is the trigger line), never below its floor ([scheduling/README.md](scheduling/README.md), "Capped spending order", "What the head's run is handed"); `r` is the lines' gate's own reading. Then the goal term, only when no pool of the task's `produces` carries a base weight (every produced pool is goal-driven: no `valuation`, or a `base_weight_milli` of 0): the **largest**, over its produced pools whose `gap_remaining` is above 0, of ⌈gap / the task's declared production of the pool per run⌉ (the sum of its `produces` `amount`s for the pool; #455 B1 ruling 10, since 0.12.82, register §1.518: for a pool some `produces` entry declares by `expected_amount_milli`, ⌈gap·1000 / the expected yield per run in thousandths⌉, at least 1, and a pool that yields nothing per run, its amount pending, adds nothing), so the task stays useful until its largest remaining need is met; `run_cap` is the smaller of the two terms. A produced pool with a base weight removes the goal term; a pool whose gap is 0 (a met goal) or unknown adds nothing, and when nothing is left (every goal met) there is no goal term: ruling 102, a met goal only stops adding score. Finally `run_cap` is at most 1,000, the ceiling of a `max_repeats` fact cap ([resource-declarations.md](resource-declarations.md), "Fact caps"; `MAX_DESIGNATED_EFFECT_REPEATS`): a computed cap above it is written as 1000, so a package that reads it as `max_repeats` never ends on that cap's range check. Absent when the task reserves none of the pools it consumes and none of their lines take part, when one such pool's projection (LF-1: or one of its lines) is unknown (LF-1: as every pool of the task's `consumes` is after a run handed a `run_cap`, until it is read after that run's end), and when a declaration it needs is incomplete: (SS-2g, since 0.12.34, register §1.232) a reserved pool (LF-1: or one whose lines take part) that some `consumes` entry declares by `expected_amount_milli`: one run may spend more than the expectation, so the package stops on `spend_allowance` alone. #455 SL3 (since 0.12.104; register §1.559, as corrected on 11-29 and by the fix round after its review): the line adds a term and nothing else, only among other terms. Where the spend term above has at least one term, each pool whose spending a line in effect governs and that the task consumes on net adds one more, the line's turns ⌊`max(r − L, c)` / `c`⌋: `⌊(r − L) ÷ c⌋` when that is at least 1, so the last turn told still leaves the pool at or above the line, else 1, the one turn the benefit gate judged with its pressing; the least is taken, then the goal term and the ceiling as above. Such a pool that some `consumes` entry declares by `expected_amount_milli` takes `run_cap` away, as a reserved pool declared so does (SS-2g above). Where the spend term has none (no pool takes part, or one gives none), the line adds nothing: no `run_cap`, no `spend_allowance`; such a dispatch runs once, and its one consumption is counted by the amount's reading. Without a line in effect, or with a net of 0, nothing of this. |

  Workflow #455 G-R2s (0.12.60 to 0.12.76) gave a task that carried the irreversible mark the
  `gap_remaining` and `run_cap` of an instance without a target record; Workflow #455 G-R2x
  (0.12.77, register §1.499) withdrew it: such a task takes the values above as every task does
  ([resource-targets.md](resource-targets.md), "A task that can do something irreversible"). A
  candidate of a game whose root cannot be composed still takes the values of an instance without
  a record ([resource-targets.md](resource-targets.md), "A game whose root cannot be composed").
  Integer arithmetic only, saturating, never a panic: an allowance or a gap above the key table's
  integer range is recorded as `i64::MAX`, and `run_cap` never exceeds 1000. The values come from the pools' state and the task's own
  declarations alone (one-way: the resource layer reads no task enablement, override, priority,
  offset or run state). The host overlays each as the record `session.dispatch.schedule.<key>`
  (`integer`; instance scope; confidence 1000; observed at the dispatch's admission; no expiry), after
  Workflow #411 B8's values, never stored. The longest key, `session.dispatch.schedule.spend_allowance.127`
  (a task lists at most 128 `consumes` and 128 `produces`), is 45 bytes; the binding limit is the
  128 bytes a selection-policy document and an outcome key allow
  ([selection-policy.md](selection-policy.md), "Limits"; the instance fact store itself allows
  192). Indices, not pool ids, keep the keys within it. A record list keeps at most 64 records
  (the outcome list limit); a task with more than 64 such entries hands the first 64 and records
  `spend_allowances_total` or `gaps_remaining_total`, and its later keys are absent.

  Workflow #522 BOOK-B4b-3: where a resource book's row is marked as covering the runs before it, a
  run handed a `run_cap` or a `gap_remaining` that it covers leaves its pools read, and the values
  are computed from the lower of the record's reading and the row's spendable value
  ([scheduling/README.md](scheduling/README.md), "Pool lines", *A run its row covers*).

  A package reads them as it reads B8's values: `designated_effects[].max_repeats: {"fact_key":
  "session.dispatch.schedule.run_cap"}` ([resource-declarations.md](resource-declarations.md),
  "Fact caps": an unexpired integer from 0 to 1,000, which `run_cap` always is; a missing key
  ends the run before any input with `contained_task_designated_effect_cap_unresolved`, as
  today), or as an integer fact of a selection strategy. A run without a dispatch, and a dispatch
  of a task with none of these declarations, holds none of them: its reason chain is the one of
  before, byte for byte. No package format change, no catalog member, no configuration key and
  no outcome code is added.

## 5 Scheduler flow

### 5.1 Words

- **Blocked run B:** a policy run of task T on instance I that succeeded with a key K whose mapping
  declares a remedy, while `scheduling.remedy.enabled` is on. The host reads K from B's terminal
  `scheduling_disposition`, whether or not the active catalog references K.
- **Round:** opened by a root blocked run (a blocked run that was not itself a remedy request),
  owned by the pair (T, I) and identified by B's `decision_id`. It holds a **chain** of layers 1 to
  3; layer 1 is (T, K). A round ends **resolved**, **stopped** or **expired**.
- **Provider:** a catalog task on I whose bound package `provides` a capability of the layer's
  allowed set; its pair is not the layer's blocked pair and is not already in the chain.

### 5.2 Hold

While a round is open, its root pair and every blocked pair of its chain are deferred with
`policy_remedy_waiting` (info; no wake of their own: the round's events wake the evaluation). The
deferral takes position **8a** of the order of deferrals
([scheduling-blackout.md](scheduling-blackout.md), "Order of the deferrals"): after positions 1 to
7, before availability. A stopped pair is deferred at the same position with its stop code
(section 5.5).

### 5.3 Request

For each open layer whose last blocked run has no settled remedy since:

- every requestable provider of the allowed set is treated as triggered and past its cooldown, as
  the immediate rerun (R22, `failure_retry_immediate`) and an owed rerun (`policy_rerun_owed`) are,
  and is **promoted** ahead of the instance's other candidates, with one reason
  `policy_remedy_requested` per blocked pair it would serve;
- everything else still applies to it: placement, the feedback stop, positions 1 to 8 of the
  deferrals, budgets, activity windows, one winner per instance and the shared run limits;
- one provider dispatch may serve several blocked pairs of the instance (several tasks blocked on
  the same need); a dispatch carries at most 16 `policy_remedy_requested` reasons;
- **not requestable**, a persistent condition: no provider task on I (`capability_unbound`); every
  provider is refused by the table's cycle check or is already in the chain (`cycle`); the
  providers' parameter declarations disagree (`parameters_mismatch`); every provider pair is
  paused, its package suspended, or it is disabled for I by an override or a placement refusal
  (`provider_unavailable`). When nothing else is requestable, the layer stops with
  `policy_remedy_unavailable`. The persistent gates are the clock-slot table's persistent codes
  (`policy_task_paused`, `pack_admission_suspended`, `instance_override_disabled`,
  `capability_missing`, `activity_profile_missing`);
- **only transiently held** (a budget, an activity window, an interval, a backoff, a blackout,
  pacing, a held instance, a dispatch in flight): the layer waits, and T keeps
  `policy_remedy_waiting` with `gate_code` and, when known, `next_eligible_unix_ms`.

### 5.4 Settle and retry

A layer's remedy is **served** by the first successful run, admitted after the layer's last
blocked run, of any provider of the allowed set on I whose key carries no remedy, requested or not
(a provider that ran on its own trigger serves too). Then:

- the layer's blocked pair is **retried once**: treated as triggered and past its cooldown,
  promoted, with the reason `policy_remedy_retry`;
- the retry ends on a key without a remedy, or on any other success: the layer is **resolved**; for
  a layer k > 1 the remedy of layer k − 1 is then served (its blocked pair is retried next);
  resolving layer 1 resolves the round;
- the retry ends blocked again (on any remedy key): a new cycle of the same layer, unless the layer
  used `scheduling.remedy.max_per_round` requests: then the round stops with
  `policy_remedy_exhausted` (`round_limit`);
- the retry **fails** (a real failure): the round closes; the pair's failure is handled as every
  failure is (the immediate rerun, the failure identity); no remedy code;
- a requested provider **fails**: that request is used; the layer may request again (the
  provider's own immediate rerun is the same dispatch and carries both reasons) until
  `max_per_round`, then `policy_remedy_exhausted` (`round_limit`);
- a requested provider ends **blocked** on a key with a remedy: it becomes layer k + 1 when k < 3;
  at k = 3 the round stops with `policy_remedy_exhausted` (`depth_limit`).

### 5.5 Stop for a person

A round stops with one of three codes, each with `remedy_problem`:

| Code | `remedy_problem` | Meaning |
|---|---|---|
| `policy_remedy_unchosen` (warning) | `no_choice`, `choice_none`, `choice_invalid`, `parameter_invalid` | no source allows a usable remedy |
| `policy_remedy_unavailable` (error) | `capability_unbound`, `cycle`, `parameters_mismatch`, `provider_unavailable` | allowed, but nothing can serve it |
| `policy_remedy_exhausted` (warning) | `round_limit`, `depth_limit` | remedies ran and the block stayed |

- The **root** pair stays deferred with the code (position 8a, no wake) across windows and
  restarts until the stop is lifted (section 5.6); the chain's other pairs return to their own
  triggers.
- The stop is written once as a `policy.planning_signal_observed` of kind `goal_missed` whose
  `signal_id` is `signal:remedy:stopped:<hex>`, `<hex>` being the lowercase SHA-256 of the UTF-8
  bytes `task \0 instance \0 decision_id` of the round; its `instance_id` is the instance alias, its
  `task_id` the root task, and its outcome the stop code with its values, among them
  `remedy_inputs_digest`. It is checked against the planning-signal projection before it is
  written (the clock-slot rule), so it is written once per round, across restarts too.
- Since 0.12.145 the stop is also **told** where that record is new, so once per round as well:
  its outcome (the code with its values) goes to the daemon's log and into one `runtime.failed`
  record under the instance's links, as the host tells its other waits for a person
  (`instance_entry_blocked_awaiting_person`, `instance_unavailable_awaiting_person`). The record
  is asked at warning severity and stored, as every record, at its code's category, so
  `policy_remedy_unavailable` is an error record. A lift and an expiry are not told.
- It is visible in `actingd suspended` (the list `remedies`,
  [policy-suspension.md](policy-suspension.md)), in MCP `ac_diagnose` (the instance's `remedies`
  rows), in the not-running row of `ac_overview` and `ac_schedule` (MCP-19; the instance status
  keeps no such member), and in the clock-slot records: a stop code is a
  persistent gate (`clock_slot_refused`), `policy_remedy_waiting` a waiting gate
  ([scheduling-blackout.md](scheduling-blackout.md)). It never starts the recovery ladder.

### 5.6 Lift

A stopped root pair returns to its own trigger rules (an owed clock occurrence then runs at once)
when:

1. **its inputs change:** each evaluation recomputes `remedy_inputs_digest`, the SHA-256 over the
   versions of the target records that apply to I, the configuration rows in effect for I, the
   remedy table entries of (T, K) and of every provider of K's capabilities (their declarations
   and the provider task set), and the active catalog hash. A digest different from the stop's
   lifts it. Writing a choice, changing the configuration, loading a package whose declarations
   changed or activating another catalog therefore lifts it at the next evaluation, without a
   restart. The digest hashes declarations and versions, never a package's content;
2. **a person lifts it:** the Lab's `remedy lift <selector>` or `remedy set` with
   `lift: true` republishes the instance's record (the same rows, or an empty list when there is
   none, with a new observation), which changes the digest. A person who fixed the game by hand
   lifts and the task runs once.

No timer lifts a stop. A lift is written once as a `goal_missed` planning signal
`signal:remedy:lifted:<hex>` (the round's `<hex>`), outcome `policy_remedy_lifted`.

### 5.7 Expiry

A round that is neither resolved nor stopped when the activity window of its root blocked run ends
**expires**: `policy_remedy_expired` (warning), written once as a `goal_missed` planning signal
`signal:remedy:expired:<hex>`; the pairs return to their trigger rules. A transient wait therefore
lasts at most one window; the next window's run opens a new round if the block is still there.

### 5.8 State without new persistence

The host derives every round from records the ledger already holds, live and at start:

- the pair's latest settled policy run and, when it succeeded, its terminal's
  `scheduling_disposition.outcome_key` (one terminal read per settlement, the read the settlement
  already makes for referenced keys, now made whatever the catalog references);
- the dispatches after it whose chains carry `policy_remedy_requested` or `policy_remedy_retry`
  naming the round (`task_id`, `decision_id`), their admissions and their settlements; each
  admission carries the end of the activity window its run was admitted in (since 0.12.86,
  `window_until_unix_ms` of its activity sample; #503 CYC-3, [v012-register.md](v012-register.md)
  §1.529), which is the end the journal gives the run and the expiry of 5.7 reads, so no catalog
  generation is read for it, at start or after; a run admitted before carries none, and its end is
  read once from its own catalog generation and kept in memory (#503 CYC-2, §1.528);
- the round's stop, lift and expiry signals (`signal:remedy:`).

The open rounds are held in memory only, per pair at most 64 runs since the pair's latest root
blocked run, and rebuilt in ledger order at start (as the immediate rerun's retry rounds are).

### 5.9 Admission

An intent whose chain carries `policy_remedy_requested` or `policy_remedy_retry` is admitted only
while the round and the layer it names are still open and not yet served (the state may change
between evaluation and admission). Otherwise it is refused as the existing refused admission
(`policy.dispatch_rejected`) with `policy_remedy_round_closed` (info): no lease, no run. The
target record and the configuration are inputs of the evaluation, so a write between evaluation
and admission already refuses the intent as `policy_facts_stale` (the record is an overlaid
instance fact, like `session.resource_targets`).

## 6 Ranking between allowed remedies

The source order and the requestability rules of section 5.3 are the gate; every requestable
provider is a promoted candidate, and the **existing ranking** orders them: the total from
priority, aging, strategic weight, urgency, contention and the score stage's effective value
(selection document, manual offsets, resource targets) ([scheduling/README.md](scheduling/README.md),
"Score-Assisted Priority"). The winner's `rank_breakdown` and the others'
`decision_candidate_not_selected` record why the others were not chosen. A cost term for declared
`consumes` comes only with Workflow #411 B16 part 2; until then nothing else orders remedies. A
person who wants one remedy over another allows only that one in the target record, or sets a
priority offset on its task.

## 7 Host pieces

### 7.1 The remedy table

Built at start and when a catalog is activated; rebuilt at once when the procedure manifest in
place is not the one the table was built from (the table keeps that manifest's digest, or that
there was none); rebuilt, while a round is open, a stop is recorded or an instance waits for its
client update, when `scheduling.suspension.lift_check_min_interval_ms` has passed since the build
or the last comparison and the packages' files differ from those it was built from (the files of
each package location, by path, length and modification time, listed before the build read them),
or a location's files cannot be listed, or the table holds a package it could not read; and,
once Workflow #389 U-3 implements them, at `LoadPack` and `UnloadPack`. So a package fixed in place
is seen without a restart, by the length or the modification time the fix changes: a change that
keeps both is not seen until the table is rebuilt for another reason, and while the program that
wrote a file still holds it open its directory may give the length and time from before, so the fix
is seen only once the file is closed. #503 PLACE-R (since
0.12.107, [v012-register.md](v012-register.md) §1.569): in composer mode also at the first
evaluation after a check of the scheduler workbench that found the files of a game in use's
packages changed, the check that releases that game's entry pairs
([policy-suspension.md](policy-suspension.md), "A failure at the entry"; [standard-pack-schedule.md](standard-pack-schedule.md), "The workbench
reads the declarations again"), whether or not that check activates a catalog. So a
placement that changes a package's declaration (a parameter's options, its default, a remedy,
`provides`, `store_update`) and not the catalog's hash is read after the workbench's next check,
not at the next start: the check runs once per `standard_packs.check_interval_ms`, and the table
is built again in the first evaluation after it that is not deferred. Until that
evaluation the table in effect is still the one the runs in flight were admitted with, and their
settlements read it; the goal page takes it for no table in force (`not_checked_yet`), and the
pack schedule's view reads the packages itself. A run in flight keeps the parameters its dispatch
carries. A value a person stored for a parameter (`session.remedy.choices`, or a configuration
row) is never rewritten: when the new declaration no longer has the option it names, the provider
resolves no parameters, so a round that needs it stops for a person, `policy_remedy_unchosen`
with `remedy_problem` `parameter_invalid`, `remedy_source` where the value is stored and the
`capability` (section 5.5), and the goal page lists the parameter's new options and default with
no value in effect; fix round 1: the provider is not dispatched by its own rule either, and its
decision says `policy_remedy_parameter_invalid` until the value resolves (section 3.3 item 2), so
no run of it reads the package's default in place of the stored value. A package the new table
cannot read contributes nothing and is named, as at any build
(below); the workbench's read of the same root records it, `standard_pack_package_unreadable`. In
configured mode (no workbench) there is no such check, only the comparison at the interval above.
In composer mode the
procedure manifest is the active composed generation's: the start puts its bindings in place
before it builds the table, as the scheduler workbench's first check would, and that check does
not adopt the generation again; a start without a composed generation builds from a manifest
that binds no procedure (#442 REM-1, [v012-register.md](v012-register.md) §1.326). For each
catalog task, its bound package (the procedure manifest's location) is read metadata-only, as the
fact refresh reads its marks: its mappings' remedies and its `provides`. The table maps (task,
outcome key) to its remedy and each capability to its provider tasks (with their scope,
irreversibility and parameters). Then:

- **cycles:** the task graph "blocked task to the providers of its remedies' capabilities" is
  checked; every edge on a cycle is refused (`cycle`); the rest stays usable;
- **unbound capabilities:** a capability named by a bound remedy with no provider task in the
  catalog for an instance its task covers (`capability_unbound`);
- **parameter disagreement:** providers of one capability on one instance with different parameter
  declarations (`parameters_mismatch`).

A package that cannot be read contributes nothing and is named in the finding; building the table
never fails a start or an activation. Each finding is a check-config note
`policy_remedy_declaration_unusable` (warning) and, at use, the stop of section 5.5. The table is
memory only.

Every table the Runtime takes into effect says in the log what it found, in one developer line:

    actingd remedy_table built catalog_hash=<hash> manifest=<sha256:…|none> tasks=<n> located=<n> remedy_tasks=<n> providers=<n> unbound=<n>

the catalog it was built for, the manifest's digest (`none` when it was built without one), the
catalog's tasks, those whose procedure has a package location, those that declare a remedy, the
provider tasks and the tasks without a package location. When some task has none, a second line
names the first ten in catalog order and counts the rest (`actingd remedy_table unbound
tasks=<id>,<id> more=<n>`): such a task declares no remedy, so its blocked results open no round.
A finding and an unreadable package the previous table did not have are each one more line
(`actingd remedy_table finding …`, `actingd remedy_table unreadable …`). A package location whose
files cannot be listed (an error, or the 60 seconds one pass over all the locations may take have
passed) has the line `actingd remedy_table unlisted error_kind=… os_error=… path=…`. The comparison
at the interval stops at the first location whose files differ or cannot be listed, so it writes
this line at most once, for the location it stopped at, and the table is built again; every table
taken into effect writes it once for each location its build could not list. These lines are not
records: nothing in the ledger changes.

### 7.2 Inputs to the evaluator

The pure policy crate plans remedies from the table, the pairs' recent runs (section 5.8), the
recorded stops and the signal ids already written, the configuration rows per instance,
`scheduling.remedy.enabled` and `max_per_round`, and reads the target record from the
evaluation's facts. The plan gives, per pair, a trigger override (a request or a retry, with its
reasons and promotion) or a deferral (a hold or a stop, for position 8a; since 0.12.107 also a
provider withheld by a stored value that does not resolve, section 3.3), the run parameters per
pair, and the stop, lift and expiry signals. The evaluation's output keeps its shape; the host
appends the signals (deduplicated by `signal_id`) and places the deferrals in its eligibility
callback at position 8a. With the switch off or an empty table the plan is empty and every
evaluation is byte-identical to one without remedies.

## 8 Records (where every choice is)

| What | Record (existing) | Content |
|---|---|---|
| the blocked result | the `task.completed` terminal's `scheduling_disposition` | `outcome_key`, effect (unchanged) |
| the remedy request and its source | the provider's dispatch chain: `policy_remedy_requested` | `task_id` (the blocked task), `decision_id` (the round), `outcome_key`, `need`, `capability`, `capabilities_allowed`, `capabilities_declared`, `remedy_source`, `remedy_depth`, `count`, `limit_count`, `irreversible` |
| the chosen parameter values | the same chain: `policy_dispatch_parameters` | `run_parameters` records (name, value, source) |
| why the other providers lost | the same chain: `rank_breakdown`, `decision_record`, `decision_candidate_not_selected` | as today |
| the retry | the blocked task's chain: `policy_remedy_retry` | `task_id`, `decision_id`, `outcome_key`, `capability` (served), `count`, `limit_count`, `remedy_depth` |
| a hold | the blocked task's decision: `policy_remedy_waiting` | not persisted (a deferral), as every deferral |
| stop, lift, expiry | `policy.planning_signal_observed`, kind `goal_missed`, `signal:remedy:*` | the code with its values |
| the person's or agent's choice | `fact.published` of `session.remedy.choices` | rows, the writer's origin |
| the configuration | `config.parameters.scheduling` and `config.parameters.instance.<instance id>` rows | as every key |
| a refused admission | `policy.dispatch_rejected` | `policy_remedy_round_closed` |

**No persisted ledger shape changes**: every record above exists; the new codes, keys and
vocabulary tokens are catalog entries, and the new package members ride the shared `package`
interface revision 4 ([v012-register.md](v012-register.md) §1.110).

## 9 Failures and EXEC-3

- A run that ends on a remedy key is a success: no failure identity, no streak, no rerun, no pause;
  it clears the pair's failure streak and its immediate-rerun round
  ([policy-suspension.md](policy-suspension.md), "Which failures accumulate").
- So a task blocked again and again never pauses by repeating; the remedy round bounds it instead
  (`max_per_round`, the depth, the stop).
- A provider's or a retry's real failure is an ordinary failure with its own identity.

## 10 Validation (loud at every layer)

| Where | What |
|---|---|
| `actinglab package check`, kernel admission, the source parser | sections 2.1, 2.2, 2.4 |
| `package bundle`, `actinglab standard-pack check` (the game root) | across the packages of the game root: every capability a remedy names is provided by a package of the root; no cycle over packages; providers of one capability declare identical parameters; one warning `package_bundle_remedy_invalid` per finding (`remedy_problem` `capability_unprovided`, `cycle` (one entry per package on the cycle) or `parameters_mismatch`) ([package-reference.md](package-reference.md)) |
| `actingd check-config` (catalog and packages) | the table findings of section 7.1 and the meaning of the configuration rows, as notes `policy_remedy_declaration_unusable`; the outcome stays `check_config_passed`, nothing is written |
| writing choices | `session_remedy_choices_invalid` |
| run time | the stops of section 5.5 |

A remedy whose capability nothing provides is therefore a bundle-check entry, a check-config note
and a visible stop at run time: never a silent no-op.

## 11 Interplay

- **Budgets, activity windows, sampled intervals, backoff:** apply to providers and retries; they
  make a layer wait, never stop; a wait ends with the window (section 5.7).
- **Operator pause, held instance, package suspension, blackouts, the pack registry, the pack
  schedule, pacing** (positions 1 to 7): come first; a held round simply waits.
- **Performance pacing:** stretches or pauses a provider or a retry like any run.
- **Recovery ladder:** no remedy code starts it; a blocked result is a success.
- **Fact refresh:** unchanged; a provider candidate may raise demand like any candidate.
- **Feedback stop:** applies to a retry, as to the immediate rerun; a catalog must not let a remedy
  key satisfy the task's feedback stop (a resource-side rule).
- **Clock slots:** a stop is a persistent gate (`clock_slot_refused`), a wait a waiting gate; a
  remedy dispatch of a provider after one of its occurrences serves that occurrence.
- **Catalog routines** that already order "blocked, then a sink" with outcome predicates must be
  removed when the packages declare remedies, or both will run.
- **Workflow #411 B16 part 1** (`on_max_runs` to a named key) and **B18** (refusal markers): such a
  key may carry a remedy like any key.

The effect condition says what happened to the designated effect; whether the business result is
the expected one is the key's remedy declaration. No third effect value is needed.

## 12 Codes

| Code | Owner | Category | Values (optional in parentheses) | Emitted by |
|---|---|---|---|---|
| `policy_remedy_waiting` | policy | info | `task_id`, `instance_id`, `outcome_key`, `need`, `decision_id` (`gate_code`, `next_eligible_unix_ms`) | R2 |
| `policy_remedy_requested` | policy | info | `task_id`, `instance_id`, `decision_id`, `outcome_key`, `need`, `capability`, `capabilities_allowed`, `capabilities_declared`, `remedy_source`, `remedy_depth`, `count`, `limit_count`, `irreversible` | R2 |
| `policy_remedy_retry` | policy | info | `task_id`, `instance_id`, `decision_id`, `outcome_key`, `capability`, `remedy_depth`, `count`, `limit_count` | R2 |
| `policy_remedy_unchosen` | policy | warning | `task_id`, `instance_id`, `decision_id`, `outcome_key`, `need`, `remedy_problem`, `remedy_inputs_digest` (`remedy_source`, `capability`) | R2, R4 |
| `policy_remedy_unavailable` | policy | error | as `policy_remedy_unchosen` | R2, R4 |
| `policy_remedy_exhausted` | policy | warning | as `policy_remedy_unchosen`, and `count`, `limit_count`, `remedy_depth` | R2, R4 |
| `policy_remedy_lifted` | policy | info | `task_id`, `instance_id`, `decision_id`, `remedy_inputs_digest` | R2, R4 |
| `policy_remedy_expired` | policy | warning | `task_id`, `instance_id`, `decision_id`, `outcome_key`, `need`, `window_end_unix_ms` (`gate_code`) | R2, R4 |
| `policy_dispatch_parameters` | policy | info | (`run_parameters`, and Workflow #411 B8's `next_occurrence_unix_ms`, `window_end_unix_ms`, `last_in_window`, `last_daily_slot`, `daily_remaining`, and SS-6's `spend_allowances`, `gaps_remaining`, `run_cap`, and #506 S3's `spend_bounded`) | R2, B8, SS-6, #506 S3 |
| `policy_remedy_parameter_invalid` | policy | warning | `task_id`, `remedy_source`, `capability`, `parameter_name` | #503 PLACE-R fix round 1 (section 3.3 item 2) |
| `policy_remedy_round_closed` | runtime-host | info | `task_id`, `instance_id`, `decision_id` | R4 |
| `policy_remedy_declaration_unusable` | runtime-host | warning | `remedy_problem` (`task_id`, `outcome_key`, `need`, `capability`, `instance_id`, `package_id`: a finding on a blocked mapping names all of `task_id`, `outcome_key` and `need`; a configuration row with an unknown need names `need` only of the three; a `parameter` row names none of them, and the developer detail names the row) | R7 |
| `session_remedy_choices_invalid` | runtime-host | error | `fact_key`, `field` (`instance_id`) | R6 |
| `session_dispatch_key_reserved` | runtime-host | error | `fact_key` | R5 |
| `package_bundle_remedy_invalid` | resource-tooling | warning | `package_id`, `remedy_problem` (`need`, `capability`, `outcome_key`) | R1 |

New keys: `need`, `capability`, `parameter_name`, `parameter_value` (tokens),
`capabilities_allowed`, `capabilities_declared` (lists of tokens), `remedy_source` (vocabulary
`remedy_source`: `target`, `configuration`, `package`), `remedy_problem` (vocabulary
`remedy_problem`: the tokens of sections 3.3, 5.3, 5.5, 7.1 and 10), `remedy_depth` (integer),
`decision_id` (id), `irreversible` (boolean), `remedy_inputs_digest` (hash), `run_parameters`
(records of `parameter_name`, `parameter_value`, `remedy_source`). Every entry is `review:
pending`, `ladder_class` `none`, since 0.12.3. None of them triggers the recovery ladder; the
package format's refusals reuse `invalid_scheduling_outcome_declaration` (with the field) and
`contained_task_control_invalid` (with `reason`), as their siblings do.

Workflow #411 B8 adds the keys `last_in_window`, `last_daily_slot` (booleans) and
`daily_remaining` (integer), and makes `run_parameters` optional on `policy_dispatch_parameters`
(a pending entry); its other two values reuse `next_occurrence_unix_ms` and `window_end_unix_ms`.

SS-6 (since 0.12.31) adds the keys `run_cap`, `effect_index`, `spend_allowance`, `gap_remaining`
(integers), `spend_allowances` (records of `effect_index`, `spend_allowance`) and
`gaps_remaining` (records of `effect_index`, `gap_remaining`), the last two and `run_cap` as
optional values of the pending entry `policy_dispatch_parameters`; no new code.

#506 S3 (since 0.12.106; register §1.565) adds the key `spend_bounded` (boolean), an optional value
of `policy_dispatch_parameters` that every selected dispatch of a task opted in to
`dispatch_parameters` carries; no new code.

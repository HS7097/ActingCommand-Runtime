# Scheduling Catalog V2

All four documents declare `actingcommand.scheduling.v2` and one identical catalog
descriptor. The same `compile_catalog` entrypoint applies the declared version's
field and reference rules and produces the existing `CompiledCatalog`. Unknown
versions, mixed versions, unknown fields, duplicate keys, dangling event IDs and
invalid ranges reject the complete catalog. The schemas in this directory define
V2; the sibling V1 schemas retain their own contract and serialized identity.

Instance scope and override `instance_id` fields use the exact registered alias,
as in V1: 1–256 UTF-8 bytes without Unicode control characters. Case, permitted
whitespace and Unicode are preserved. JSON Schema bounds character length and
the shared contract/compiler enforces the UTF-8 byte bound. Other identifiers,
references and the Runtime's typed `InstanceId` retain their existing rules.

Every V2 timeline event requires `validity` with `from_unix_ms` and
`until_unix_ms`. Both timestamps use Unix milliseconds; the lower bound is
inclusive and the upper bound exclusive. An explicit null upper bound means
unbounded. A finite upper bound must exceed the lower bound. All declaration
integers remain within the existing canonical safe-integer limits.

A V2 timeline event may carry `excludes_fact_prefixes` (Workflow #411 P19,
since 0.12.25; `../README.md`, "Reset exclusions and the task's own last
result"): the key prefixes it does not invalidate. A key that starts with one of
its `invalidates_fact_prefixes` and with none of these is invalidated as
before; an excluded key keeps its observation and expires by itself. At most
128 entries, each an identifier (`type_mismatch` at the entry) below one of the
event's `invalidates_fact_prefixes` (`dangling_reference` at the entry
otherwise). A V1 document that writes it is refused as an unknown field at the
member. An event without it serializes, and hashes, exactly as before.

The task predicate `{"kind":"timeline_active","event_id":"neutral.window"}`
references an event in the same catalog. The existing schedule evaluator resolves
the latest occurrence using its declared `ClockSource`. A positive duration gives
the occurrence interval `[occurrence, occurrence + duration_ms)`, intersected
with the event validity. The predicate is true only inside that intersection and
when the event scope matches the current Runtime instance. Overlapping recurring
occurrences use the latest occurrence. A local interval still uses the pinned
monotonic clock, projected to Unix time by the existing clock owner.

An applicable closed or expired interval is false. A zero-duration event or an
inapplicable scope is unknown and cannot become permission through `not`.
Missing references fail compilation; unrepresentable occurrence/end arithmetic
returns an explicit evaluation error. No partial evaluation grants dispatch.
The existing `all`, `any` and `not` combinators retain their Boolean semantics.
Instance windows must be authored only from effective instance facts; the
evaluator does not infer missing instances or create windows from unknown facts.

Future validity starts, scheduled starts, occurrence ends and validity ends
contribute to `next_wake_unix_ms`. Wakes may be conservative, including events
outside a particular task's scope. This also covers events beneath short-circuit
Boolean branches. V2 dispatch freshness is capped before the earliest timeline
boundary, using the existing inclusive admission freshness ceiling. Reevaluate
at the boundary; an intent evaluated before it cannot be admitted at it.

The canonical catalog hash includes the version, predicate references and full
event validity. Source documents retain their immutable generation identities;
`reveal_source` supplies the existing evidence reference. The compiler never
dereferences a URL. Evaluated timeline predicates add event ID, evaluation time,
active interval and next boundary to the existing decision reason chain.

Consumption remains `compile_catalog` -> Runtime catalog activation ->
`PolicyHost` -> `policy::evaluate` -> manifest binding and admission. A weekly
event at minute 240 with offset +480 and duration 86400000 expresses a 04:00 to
04:00 window. Date and scope values belong to the catalog. This contract covers
availability; daily activity budgets continue to follow their existing owner.

A `clock` predicate may carry `missed` (Workflow #361 R7), V2 only:
`{"kind":"skip_after","grace_ms":N}` with N from 60000 (one minute) to
604800000 (seven days). An unserved occurrence O of that clock is due only
before `O + grace_ms`; after it the occurrence is skipped and the clock waits
for its next occurrence (`../README.md`, "Clock Sources"). #477 CK-2 (since
0.12.81): an occurrence of any clock is served by the latest dispatch of the
task admitted at or after it, unless, for a task that is not sensitive, that
dispatch settled as interrupted (its run started or not) or its failure paused
the pair, whatever the failure's class; then it stays owed (with `missed`
inside its grace only, its expiry recorded once) while the evaluation is in the
activity day of that dispatch's admission, until a dispatch serves it or a
later occurrence replaces it (`../README.md`, "Clock Sources"). `missed` under a
`not` is refused (`predicate_uncomputable`), an unknown `kind` is a
`type_mismatch`, and a V1 document that names it is refused as an unknown
member. A clock without `missed` serializes, and hashes, exactly as before.

ROUT-L RL-1a ([../../standard-pack-schedule.md](../../standard-pack-schedule.md)): a V2 catalog
may carry an empty `approval_refs` and an empty task list (the standard-pack composition, which
has no approval, and a composition without rules); V1 keeps its rules. A V2 task, pool, activity
profile or timeline event id, and a reference to one, may also be the id `<identifier>@<alias>` of
an instance copy the composer makes (schema `itemId`: an identifier, `@`, and an instance alias
without whitespace or a control character, at most 128 bytes in all). One continued id may be
claimed by several tasks when each is scoped to a different instance (the copies of one rule);
any other second claim stays a split.

A task may carry `continues_from` (Workflow #372 K5), V2 only: 1 to 8 task
ids of an earlier catalog that this task continues, each by the rule of a task
id. Under the active catalog the task accounts as itself and these ids
(`../README.md`, the paragraph after "Task ids are global"), so a rename that
activates during a day keeps that day's budgets, slot, outcome and failure
state. A listed id that is a task of the same catalog, one listed twice in one
task, and one that two tasks claim (a split) are each `duplicate_id` at the
item; an empty list or more than 8 ids is `limit_exceeded` at the member; a V1
document that names it is refused as an unknown member. Nothing is checked
against the ledger, so an id that never ran adds nothing. A task without
`continues_from` serializes, and hashes, exactly as before.

A task may carry `dispatch_parameters` (Workflow #411 B8), V2 only: a boolean.
With `true`, every selected policy dispatch of the task, with or without
remedies, carries its schedule values on `policy_dispatch_parameters`
(`next_occurrence_unix_ms`, `window_end_unix_ms`, `last_in_window`,
`last_daily_slot`, `daily_remaining`, each when known), and its run reads them
as the read-only facts `session.dispatch.schedule.<key>`
(`../../remedies.md`, section 4). #506 S3 (since 0.12.106; register §1.565):
always also `spend_bounded`, a boolean, false only when nothing of the
evaluation bounds what the dispatch may spend: the task reserves nothing; no
task of the catalog reserves a pool it consumes; no pool it consumes declares a
valuation or its pending marker; no pool it consumes on net has a line in
effect; no goal in force is on a pool it consumes, whatever the goal covers; no
goal in force on a pool it produces covers it; its instance's goal record can be
read; and its goals were not left out because its game's root cannot be
composed. It is read as `session.dispatch.schedule.spend_bounded`. #506 S4
(since 0.12.108; register §1.572): a press of a dialog's maximum reads it as a
loop reads its rounds' source, and is pressed in a dispatch's run only where it
is `false` and no `run_cap` is carried (`../../linear-steps.md`, "The maximum"),
so a task whose package presses the maximum and that does not opt in never runs
under the scheduler. With `dispatch_parameters` `false` the task carries none,
as without the member. A V1 document that names it is refused as an unknown
member. A task without `dispatch_parameters` serializes, and hashes, exactly as
before.

A task may carry `reserves` (Workflow #411 B16 part 2), V2 only: 1 to 128
entries `{"pool_id": …, "at_least": N}`, the least amount, in the pool's real
units, that each named pool must still hold after a run of the task. The
evaluator does not admit a candidate that would leave a pool below it
(`resource_reserve_insufficient`, `../README.md`, "Task Reserves"). A pool the
catalog does not declare is `dangling_reference` and a pool named twice is
`duplicate_id`, each at the entry's `pool_id`; N above the pool's `capacity` (a
constant; #386 CF-5) is `limit_exceeded` at `at_least`; an empty list or more than 128 entries is
`limit_exceeded` at the member; a V1 document that names it is refused as an
unknown member. A task without `reserves` serializes, and hashes, exactly as
before.

SS-6 (since 0.12.31; register §1.218; `../../remedies.md`, section 4, "Spend
values"): a selected dispatch of a task whose `reserves` names a pool its
`consumes` lists, or whose `produces` lists a pool an active resource goal
covers, hands its run, without `dispatch_parameters`, per such `consumes` entry
`i` the allowance `session.dispatch.schedule.spend_allowance.<i>` (the reserve
gate's available amount, the pool's projection less the other tasks' consumption
its reading does not show yet, less the reserve, at least 0), per such
`produces` entry `j` the goal's gap `session.dispatch.schedule.gap_remaining.<j>`,
and `session.dispatch.schedule.run_cap` (at most 1000), which reads each
consumed pool's per-run `consumes[].amount` and, when no produced pool carries a
base weight, each produced pool's per-run `produces[].amount` (an
`expected_amount_milli` production with an open gap there gives no run cap, and
so, SS-2g since 0.12.34, does an `expected_amount_milli` consumption of a
reserved pool; the allowance is unchanged). `<i>` and `<j>` are positions in the
task's own lists, from 0. No member is added: a catalog serializes, and hashes,
exactly as before.

A predicate may be `{"kind":"fact_time_reached","scope":…,"fact_key":…,"offset_ms":N,"max_age_ms":M}`
(Workflow #405), V2 only: true once the `timestamp_ms` value of the fact plus N
has come, false with its reason before that or when the fact gives no time
(`../README.md`, "Fact-time wake"). All five members are required. `scope` and
`fact_key` follow `fact`'s rules; N is a signed integer from -86400000 to
86400000 and M is null or from 1 to 31536000000, otherwise `limit_exceeded` at
the member. A V1 document that names the kind is refused as an unknown field at
the predicate's `kind`. A catalog without it serializes, and hashes, exactly as
before.

Two edge members (SCH-M CF-1), V2 only, each an optional boolean
(`../README.md`, "Condition edges"):
- `dependency_completed` may carry `since_own_run`. With `true` the predicate
  is an edge: true once per new accepted terminal of the predecessor, until
  this task has run successfully since the predecessor's latest dispatch
  (`dependency_already_served` while it has). With `false`, or without the
  member, it reads the predecessor's latest terminal state as before.
- `fact_time_reached` may carry `once_per_reading`. With `true` a reached time
  is served once: after this task's latest run succeeded and was dispatched at
  or after `T + N` and the reading's observation, the predicate is false
  (`fact_time_served`) until a newer reading. With `false`, or without the
  member, it is true from `T + N` on as before.

A V1 document that writes `since_own_run`, with either value, is refused as an
unknown field at the member; `fact_time_reached` is V2 only as a whole. A
catalog without either member serializes, and hashes, exactly as before.

A `fact` predicate's `value` may be a fact reference (#386 CF-4), V2 only:
`{"type": "fact", "fact_key": B, "offset": N}` (`../README.md`, "Fact
references"; schema `factReference`). The predicate then compares the integer
its fact holds with the integer the fact B of its own scope holds plus N; both
facts obey its `max_age_ms`, and a B that gives no integer makes it false with
`fact_reference_unavailable`. All three members are required. N is a signed
integer within the canonical integers, otherwise `limit_exceeded` at
`value/offset`; B follows `fact_key`'s rules (`type_mismatch` at
`value/fact_key`); `contains` is `predicate_uncomputable` at `comparison`; a
reference that names a `scope` is refused as an unknown field at `value/scope`
(it always reads the predicate's scope). A V1 document that writes one is
refused as an unknown field at `value/type`. A catalog whose `fact` predicates
hold typed values serializes, and hashes, exactly as before.

SS-5 (since 0.12.32; register §1.223; `../README.md`, "Self-read fact probe"):
a `fact` predicate may carry `on_unknown`, V2 only, whose one value is `probe`
(schema: `{"enum": ["probe"]}`). It names a fact only the task's own package
reads: while the fact is unknown the predicate is true once per unknown period
(`fact_probe`), so the task runs and its run reads the fact, and no fact refresh
is asked for the key; after a successful run of the task dispatched in that
period it is false (`fact_probe` with `served_by_dispatch_unix_ms`) until a
reading, a reset or an expiry. Its scope must be an instance (the only scope a
reading writes) and its `fact_key` must start with `resource.` or `inventory.`
(a reading mark's key), and it must stand in the `trigger`, reached through
`all` and `any`, never under `not` and never in the `feedback_stop`; otherwise
`predicate_uncomputable` at `on_unknown`. A V1 document that writes it is
refused as an unknown field at the member. A catalog without it serializes, and
hashes, exactly as before.

A pool's `capacity` and a `resource_projection`'s `value` may each be a fact
reference too (#386 CF-5), V2 only: `{"type": "fact", "fact_key": B, "offset":
N}` (`../README.md`, "Pool fact references"; schema `factReference`). Both read
B in the pool's own scope. A capacity is then, at each evaluation, the integer B
holds plus N (at least 1, or the pool has no value and its projection is Unknown
with B's reason); a reading above it stays as read and regeneration stops at
it. A comparand compares the projected amount with B plus N, and a B that gives
no integer makes the predicate false with `fact_reference_unavailable`. The
members follow the rules above, at `capacity/…` or `value/…`: N within the
canonical integers (`limit_exceeded` at `…/offset`), B by `fact_key`'s rules
(`type_mismatch` at `…/fact_key`), no `scope` (an unknown field at
`…/scope`); a V1 document that writes one is refused as an unknown field at
`capacity/type` or `value/type`. Against a capacity read from a fact, a
reserve's `at_least` and an effect's quantity are not checked at compilation.
A catalog whose capacities and projection values are numbers serializes, and
hashes, exactly as before.

SS-3 (since 0.12.30; register §1.212; `../README.md`, "Optional run-count
bounds"): a V2 task may leave out `loop_budget`, and each of its items
`daily_limit`, `window_iteration_limit` and `max_runtime_ms` on its own; a V2
activity profile may leave out each of `daily_budget`, `max_window_iterations`
and `session_max_ms`. A bound that is not written is no dimension: admission
reserves nothing for it, the retry round does not judge it, the budget receipt
carries none of its members, Workflow #411 B8 hands no `daily_remaining` or
`last_daily_slot` from it and the strategy estimate uses the bounds that
remain. A written bound must still be above 0 (`loop_budget_missing`) and
applies exactly as before; an explicit `null` is refused (`type_mismatch`), as
these schemas declare, and is never read as not written; a V1 document still
requires all six
(`missing_required_field` at the member). An absent bound serializes, and
hashes, as nothing at all, so a catalog that writes every bound serializes, and
hashes, exactly as before.

SS-2 (since 0.12.32; register §1.222; `../README.md`, "Ties and chain heads"):
no member is added; the order of `tasks` and the shape of a trigger now matter
to ranking, in V1 as in V2. A task whose trigger requires another task's success
(`dependency_completed` accepting `succeeded`, reached only through `all`)
ranks with that chain's head's `priority` and `strategic_weight_milli` while it
continues the head's latest successful run, and with its own otherwise. Of
candidates the ranking leaves equal, the one closer to losing its eligibility
(a required `timeline_active` or `missed` clock closing sooner, or fewer runs of
its declared `consumes` left above a required threshold or a `reserves` line)
goes first, then the one with more required conditions, then the one earlier in
`tasks`. A catalog serializes, and hashes, exactly as before.

SS-2b (since 0.12.32; register §1.225; `../README.md`, "Net benefit within a tier"), V2 only:
- A task may carry `benefit_judged`, a boolean. With `true` it is a business task: its
  candidate (unless it continues a business chain, a link walked up to its chain head being
  marked too, SS-2e since 0.12.33, register §1.229; or is a manual request) is judged by its net
  benefit within its tier and is not dispatched while that benefit is unknown or not positive.
  With `false` it is as without the member. The standard-pack composer writes `true` on every
  rule whose package is not maintenance-role and that does not declare itself maintenance
  (SS-2c, since 0.12.32: the `schedule.json` rule member `"maintenance": true`, which is no V2
  task member and is `unknown_field` here), and refuses a rule that writes it itself. A V1
  document that names it is refused as an unknown field at the member.
- A pool's `valuation` may be the string `"pending"`, and an effect's `amount` (either
  direction, as the effect's one quantity) may be `"pending"`: the explicit marker that the
  value is not known yet (Alice's ruling 116: 「无害占位符或者空值」). A marker changes nothing but a
  judged task's net benefit, which it makes unknown. Any other string is `type_mismatch`; a V1
  document that writes a marker is refused as `type_mismatch` at the member; an `amount` marker
  beside `expected_amount_milli` is `limit_exceeded` at the entry.

A catalog without these serializes, and hashes, exactly as before.

SS-2d (since 0.12.35; register §1.235; `../README.md`, "Net benefit within a tier", "Within
tolerance"), V2 only: a task may carry `benefit_realization`, a boolean. With `true` it is the
model's verdict that the task is a realization or conversion with a real downstream use, one
more run wasting nothing: its candidate within its rounding error may be released into the last
place of its tier. The standard-pack composer writes it from the `schedule.json` rule member
`"realization": true` (which only `acmodel bindings apply` writes, and which is no V2 task
member), and refuses a rule that writes `benefit_realization` itself. With `true` the compiler
requires, each refused at its member:
- `benefit_judged: true` (`missing_required_field` at `benefit_judged`);
- at least one `consumes` and one `produces` entry (`missing_required_field` at the empty list);
- a `reserves` entry for every pool it consumes (`missing_required_field` at `reserves`);
- a fact observation (`observation.kind` `fact`) of every pool it consumes (`effect_incompatible`
  at the entry);
- no cycle among the marked tasks through their pools, each linking every pool it consumes to
  every pool it produces, over the whole catalog, a task that produces a pool it consumes
  included (`realization_cycle` at each marked task's `benefit_realization` on such a cycle).

With `false` it is as without the member. A V1 document that names it is refused as an unknown
field at the member. A catalog without it serializes, and hashes, exactly as before.

SS-2h (since 0.12.46; register §1.289; `../README.md`, "Pool lines", "Capped spending order";
Alice's ruling 138 and her answers of 11-09), V2 only:
- A pool may carry `stop_line` and `hard_line`, both or neither, its two water lines: each CF-5's
  fact reference `{"type": "fact", "fact_key": B, "offset": N}`, B read in the pool's own scope
  (meant as its capacity fact, N negative: the read cap less a margin), or an integer in
  `0..=9007199254740991`, the line itself. A reference follows the capacity reference's rules at
  `stop_line/…` or `hard_line/…`; a constant above 9007199254740991 is `limit_exceeded` at the
  member; one written without the other, a line above the capacity (a constant above a constant
  capacity, a reference to the capacity's fact with a larger offset) and a stop line not above the
  hard line (two constants, two references to one fact) are `pool_lines_invalid` at the member
  (at `hard_line` for the last); the rest is checked at each evaluation (`0 ≤ H < S ≤ cap`). A
  pool that writes both but declares no valuation compiles with the warning `pool_lines_unvalued`
  at `stop_line`: its lines change nothing (SS-2h fix 1). A
  V1 document that names either is refused as an unknown field at the member. Without them the
  stop line is the capacity and the hard line 0. A `schedule.json` whose pool writes them names
  `pool_lines` in `requires`.
- A task may carry `benefit_limited`, a boolean. With `true` its runs are counted by a limit (its
  own, or an income cap that counts it): from an episode's second round the capped spending order
  does not list it. The compiler requires `benefit_judged: true` beside it
  (`missing_required_field` at `benefit_judged`). The standard-pack composer writes it from the
  `schedule.json` rule member `"limited": true` (which only `acmodel bindings apply` writes, and
  which is no V2 task member), and refuses a rule that writes `benefit_limited` itself. With
  `false` it is as without the member. A V1 document that names it is refused as an unknown field
  at the member.

A catalog without these serializes, and hashes, exactly as before.

SCHED-C1a (since 0.12.52; register §1.299; `../README.md`, "Fixed values written in the pack"), V2
only: a task may carry `benefit_fixed_value_milli`, an integer, `V`: the value of one run of a
judged task without the cost of the pools it consumes, in milli of the value unit its instance's
valuations weigh in. Its net benefit is then `V` without a consumption and `V` less the cost of
what it consumes otherwise, plus its goal terms; its `produces` are read by that benefit only for
the gap weight a goal in force gives each pool (they keep their other readers), and a consumed
pool still needs its valuation. It is not `value_milli`, which keeps its meaning and its reader,
the score stage. The standard-pack composer writes it from the `schedule.json` rule member
`fixed_value_milli` (which is no V2 task member), and refuses a rule that writes
`benefit_fixed_value_milli` itself. #503 FIXV (since 0.12.101; register §1.550): `V` is of either
sign, 0 included (0: worth nothing by itself; below 0: costs more than its priced consumption; a
rule that must not run is still held or not written, and an unknown value is still the pending
marker), and a `produces` entry on a pool whose `valuation` is a declared block or the pending
marker stands beside it: the task's base value is `V` alone, the pool's base valuation is not read
by the benefit, and its productions feed only its goal terms, the turns a run is told under a goal
and the pools a run leaves unread (`../README.md`, "Beside priced productions", "What 0 and below
mean"). Refused, each at its member:
- in a V1 document, `unknown_field`; a value that is no integer (an explicit `null` included)
  `type_mismatch`; one outside `-9007199254740991..=9007199254740991` `limit_exceeded` (before
  0.12.101, `1..=9007199254740991`);
- without `benefit_judged: true`, `missing_required_field` at `benefit_judged`;
- `fixed_value_conflict` (error) at `benefit_fixed_value_milli`, beside `benefit_realization:
  true`: the zero tier reads a modelled value's rounding, which a fixed value does not have.
  Before 0.12.101 it was given beside a priced or pending product too.

A task without the member serializes, hashes and decides exactly as before, and so does one whose
value is 1 or more beside no priced or pending product.

SCHED-C1c (since 0.12.53; register §1.299; `../README.md`, "Pool lines", "The trigger line", "A
pool its lines cannot spend"), V2 only: a pool that writes `stop_line` and `hard_line` may also
carry `trigger_line`, in the same two forms, the reading at which a capped episode begins (absent,
the capacity). A reference follows the capacity reference's rules at `trigger_line/…`; a constant
above 9007199254740991 is `limit_exceeded` at the member; `pool_lines_invalid` at `trigger_line`
when it is written without both other lines, above the capacity (a constant above a constant
capacity, a reference to the capacity's fact with a larger offset) or below the stop line (two
constants, two references to one fact); the rest is checked at each evaluation
(`0 ≤ H < S ≤ T ≤ cap`). A V1 document that names it is refused as an unknown field at the member.
A `schedule.json` whose pool writes it names `pool_trigger_line` in `requires`. A valued pool whose
valid lines no judged consumer's run fits under from the capacity (every consumer's consumption
above the capacity less the hard line, where the compiler can tell: a constant hard line against a
constant capacity, or a hard line referencing the capacity's own fact) compiles with the warning
`pool_lines_unspendable` at `hard_line`. A pool without the member serializes, hashes and decides
exactly as before.

Workflow #437 ORD-1a (since 0.12.60; register §1.352; `../README.md`, "Order within one device"),
V2 only: a task may carry `max_queue_wait_ms`, an integer in `60000..=86400000`: the longest time,
in milliseconds, a candidate of the task may wait in its device's queue while another application
of the device is in front. Only the order within a device group of several
([../../device-group.md](../../device-group.md)) reads it; a task without it takes that order's
default, and a task of an instance alone on its device decides exactly as without it. A
`schedule.json` rule writes it as any V2 member and it passes through to the composed task; the
file then names `queue_wait` in `requires`. Refused, at the member: in a V1 document,
`unknown_field`; a value that is no unsigned integer (an explicit `null` included)
`type_mismatch`; one outside the range `limit_exceeded`. A task without the member serializes,
hashes and decides exactly as before.

Workflow #455 G-R2s (since 0.12.60; register §1.369), withdrawn by Workflow #455 G-R2x (0.12.77;
register §1.499; [../../resource-targets.md](../../resource-targets.md), "A task that can do
something irreversible"), V2 only: a task may carry `irreversible_reach`, a boolean. The
standard-pack composer of 0.12.60 to 0.12.76 wrote it, `true`, on a task whose package could do
something irreversible, and a resource target then never weighed its candidate. **Since 0.12.77
the member has no effect**: it stays readable because a catalog generation those releases composed
carries it, and the Runtime compiles at its start every generation its dispatches and decision
memories name; it is read, kept as read and part of the catalog hash as before, and nothing reads
its value, so a candidate of a task that carries it is weighed as every candidate. No composer
writes it ([../../standard-pack-schedule.md](../../standard-pack-schedule.md), "The irreversible
mark"), which still refuses a rule that writes it itself; a catalog written by hand may carry it.
A V1 document that names it is refused as an unknown field at the member. A task without the
member serializes, hashes and decides exactly as before.

Workflow #500 SV-2 (since 0.12.81; register §1.511;
[../../package-variables.md](../../package-variables.md), "The run"), V2 only: a task may carry
`variables`, an object from the name of a variable its package declares to the value a dispatch of
the task hands its run for it (`variable_values`, source `rule`); while the application holds
another value set for one of them, the task's candidate there is held back
(`goal_value_excludes_rule`, [../../scheduling-blackout.md](../../scheduling-blackout.md), "Order of
the deferrals", position 5a), and (fix round 1) so is it while its package's declaration in force
no longer takes one of them (`goal_value_rule_refused`, at the same position, first). A
`schedule.json` rule writes it as any V2 member and it passes
through to the composed task; the file then names `rule_variables` in `requires`, and the composer
holds each name and value to the package's declaration
([../../standard-pack-schedule.md](../../standard-pack-schedule.md), "A rule's variable values").
Refused by the compiler, at the member: in a V1 document, `unknown_field`; no object (an explicit
`null` included) `type_mismatch`; none or more than 16 values `limit_exceeded`; at a value, a name
outside `^[a-z][a-z0-9_]{0,63}$` or a value of no variable's kind (a string, a whole number of the
safe range, a boolean, a list of strings) `type_mismatch`, and one whose compact text is longer than
1024 bytes `limit_exceeded`. A task without the member serializes, hashes and decides exactly as
before.

SS-2g (since 0.12.34; register §1.232; `../README.md`, "Expected quantities (v2)"): a `consumes`
entry may declare `expected_amount_milli` instead of `amount`, as a `produces` entry may: an
integer in `0..=9007199254740991` thousandths of a unit per run, at most a constant capacity ×
1000 (`effect_incompatible` above it), exclusive with `amount` and with the pending marker
(`limit_exceeded` at the entry). The `resourceEffect` schema no longer limits its second branch
to `direction: produce`. A V1 consumption still requires `amount`. The net benefit reads the
consumption in thousandths exactly; the reserve gate, the tie-break and the selection fields
read it rounded up to whole units. No member is added: a catalog without an expected consumption
serializes, and hashes, exactly as before.

SCHED-C1f1 (since 0.12.54; register §1.303; `../README.md`, "A run's consumption read from a
fact"), V2 only: a `consumes` entry's `amount` may be `{"type": "fact", "fact_key": B,
"fallback": F}` (schema `consumptionFact`), one run's amount read at each evaluation from the fact
B in the scope of the instance the evaluation decides for, F while B gives no usable reading. All
three members are required. Refused, each at its pointer: in a V1 document `unknown_field` at
`amount/type`; a `type` other than `fact`, a `fact_key` that is no identifier and a `fallback` that
is no integer (`null` included) `type_mismatch` at the member; a `fallback` outside
`1..=9007199254740991` `limit_exceeded` at `amount/fallback`, and one above a constant capacity
`effect_incompatible` at the entry; a missing member `missing_required_field` at `amount`; `offset`,
`scope` or any other member `unknown_field` at it; the form beside `expected_amount_milli`
`limit_exceeded` at the entry; on a `produces` entry `effect_incompatible` at its `amount`; a second
entry of one task on one pool with the form `effect_incompatible` at its `amount` (constant entries
beside it add to it). The form is hashed as written; a catalog without it serializes, hashes and
decides exactly as before. A `schedule.json` whose rule writes it names `consumption_fact` in
`requires`.

#455 P1 (since 0.12.78; register §1.504; `../README.md`, "A pool read from rows of a list"), V2
only: a pool's `observation` may be `{"kind": "list_rows", "fact_key": L, "key_column": K,
"value_column": V, "rows": [{"key": k, "factor": f}, …]}` beside a `ledger_fact` value source (its
`minimum_confidence_milli` as for a fact observation): the pool's inventory is the sum over `rows`
of the integer the column V holds in the row of the list reading L whose column K holds k, times
f. #455 P2 (since 0.12.79; register §1.505): the host computes that sum before each evaluation
from the instance's list and gives it to the evaluation, which reads no list; a key the list does
not hold counts 0, and a missing, low-confidence or expired list, a value that is no non-negative
integer, a sum beyond 2^53 − 1 or (fix round 1) a list not keyed by K and V (a row without a text
under K, or no row with V) leaves the pool unknown, never 0 (`../README.md`). In 0.12.78 no
host computed it and the pool had no reading. Refused, each at its pointer: in a V1 document `unknown_field` at `observation/kind`; beside
`static_snapshot` `limit_exceeded` at the pool, as a `ledger_fact` pool without a fact observation
is; a pool whose scope is not an instance `type_mismatch` at `observation/kind`; an L that is no
identifier or not under `inventory.list.` `type_mismatch` at `observation/fact_key`; a K or V that
is no list column's name (`^[a-z][a-z0-9_]{0,31}$`, the rule of a list reading's columns)
`type_mismatch` at the column, and V equal to K `type_mismatch` at `observation/value_column`; no
row, or more than 64, `limit_exceeded` at `observation/rows`; a key that is empty or holds a
control character `type_mismatch`, one of more than 1024 bytes `limit_exceeded`, and the key of an
earlier row `duplicate_id`, at `observation/rows/<j>/key`; an f outside `1..=1000000`
`limit_exceeded` at `observation/rows/<j>/factor`; a missing member `missing_required_field`, any
other member `unknown_field`, a member of another type `type_mismatch` (the reader). The rows are
kept and hashed in the order written. A `benefit_realization` task still needs a fact observation
of each pool it consumes. A `schedule.json` whose pool writes the kind names `pool_list_rows` in
`requires`, which a Runtime names from 0.12.79 on (#455 P2) and no Runtime of 0.12.78 names. A
pool without it serializes, hashes and decides exactly as before.

#455 B3-P (since 0.12.82; register §1.522; `../README.md`, "A goal's step and importance on a pool
without a valuation"), V2 only: a pool that writes no `valuation` may write `target_defaults`,
`{"scale": S, "importance_milli": I}`, both required, `S` in `1..=9007199254740991` and `I` in
`1..=1000000`: the step and the importance a resource target on the pool takes when it carries none
of its own. Refused, each at its pointer: in a V1 document `unknown_field` at the member; beside a
`valuation` block or the pending marker `type_mismatch` at the member; a number out of its range
`limit_exceeded` at it; a missing member `missing_required_field`, any other member
`unknown_field`, a member of another type `type_mismatch` (the reader). It makes nothing else of the
pool valued. A `schedule.json` whose pool writes it names `pool_target_defaults` in `requires`,
which a Runtime names from 0.12.82 on. A pool without it serializes, hashes and decides exactly as
before.

#455 SL1 (since 0.12.97; register §1.540; `../README.md`, "A pool whose spending a line governs"),
V2 only: a pool that writes neither a `valuation` nor `target_defaults` may write `spend_line`,
`{"price_milli": P, "scale": S, "income_floor_milli_per_day": F}`, all three required, `P` and `S`
in `1..=9007199254740991` and `F` in `0..=9007199254740991`: a line a person may set governs the
pool's spending, and while none is set a judged task's consumption of the pool costs nothing (no
term of its net benefit, no share of its rounding bound, the item `<pool>:-0`). Nothing computes
with the three numbers yet. Refused, each at its pointer: in a V1 document `unknown_field` at the
member; beside a `valuation` block, the pending marker or `target_defaults` `type_mismatch` at the
member; a number out of its range `limit_exceeded` at it; a missing member
`missing_required_field`, any other member `unknown_field`, a member of another type
`type_mismatch` (the reader). A `schedule.json` whose pool writes it names `pool_spend_line` in
`requires`, which a Runtime names from 0.12.97 on. A pool without it serializes, hashes and decides
exactly as before. #455 SL2 (since 0.12.101; register §1.547; `../../resource-targets.md`, "A
pool's line"): the line can now be given: a stored target on such a pool is its line, set by
`{at_least}` alone; it never weighs the pool's producers and has no date of its own. The pressing of
the spenders below it is still to come.

#455 RR3b (since 0.12.98; register §1.542; `../README.md`, "A goal's gap in two parts"), V2 only: a
pool may write `goal_tiers`, `{"need_importance_milli": I_n, "stock_cap_milli": C}`, both required,
`I_n` in `1..=1000000` and `C` in `0..=1000000`: a goal's gap on the pool is weighed in two parts
over the goal's one step `S`, what the recorded characters need (`g_n`, the holding going to them
first) by `I_n` and what a stored goal asks beyond that (`g_s`) by the goal's importance `I`, at most
`C`: `Γ = min(min(⌊I_n·g_n/S⌋, 1000000) + min(⌊I·g_s/S⌋, C), 1000000)`; a run is told `g_n` while
it is open, else `g_s`. It may stand beside a valuation, beside `target_defaults` or alone. Refused,
each at its pointer: in a V1 document `unknown_field` at the member; beside `spend_line`
`type_mismatch` at the member; a number out of its range `limit_exceeded` at it; a missing member
`missing_required_field`, any other member `unknown_field`, a member of another type
`type_mismatch` (the reader). A `schedule.json` whose pool writes it names `pool_goal_tiers` in
`requires`, which a Runtime names from 0.12.98 on. A pool without it serializes, hashes and decides
exactly as before.

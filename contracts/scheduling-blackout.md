# Scheduling blackouts and complete silence

Workflow #386 (scheduling rules, frozen model v1.4.2, sections 5 and 3.2). Scheduling time is a
blacklist: an instance may run whenever no blackout applies to it and its budgets allow. A
blackout is complete silence: inside it the Runtime starts nothing on its own for the instances
it covers, and it does not react to a lost connection either. A person's, an agent's or Lab's
own run is let through. Before a blackout starts, the instance goes quiet gradually, because a
run is admitted only if it is certain to end before the start.

**Status.** This document is written ahead of its code (documentation slice SR-0). Slice SR-4a
implements the blackout and quiet checks of the policy, the recovery ladder, the startup
package, the instance monitor and the emulator autostart; slice SR-4b implements the safety
net that stops runs at a blackout start. SR-1 parses every `scheduling.blackout.*` key from
v0.12.0 on ([v0.12.0 register](v012-register.md) §5), so check-config lists them before
anything reads them; they take effect only from SR-4a. Before SR-4a2, timeline `maintenance`
events and blackout entries had no Runtime consumer: a catalog generator must not rely on
blackouts before check-config reports the `scheduling_blackout` subsystem that SR-4a2 adds
("Configuration"). Until SR-4a3 the ladder, the startup package, the emulator autostart and
the monitor probe do not yet keep the silence of "Complete silence".

**SR-4a in three parts** (SCH-M frozen model v1.0 §3.2 and §6, Workflow #386, 10-24). SR-4a1
(built) adds the per-instance list, the `once` entries, the pure judgements of "Pure judgement"
and "Day-boundary fit", and their configuration keys. SR-4a2 (built) closes the policy over
them: positions 4 and 7 of "Order of the deferrals", the day boundary, the admission re-check,
the random-delay cut and the `scheduling_blackout` subsystem; with no entry in either list and
no catalog `maintenance` event no blackout defers, cuts or refuses anything (the day boundary
is its own per-instance switch, "Day-boundary fit"). SR-4a3 (built) brings
complete silence to the ladder, the startup package, the emulator autostart and the monitor
probe ("Complete silence", "Gradual quiet" rule 3). With both lists empty and no catalog
`maintenance` event, none of SR-4a3's entries reads a blackout and nothing behaves differently.

## Blackouts

### Catalog blackouts

A catalog blackout is a V2 timeline event with `event_kind` `maintenance`
(`scheduling/v2/timeline.schema.json`; the schema needs no change). It must have
`duration_ms > 0` and the V2 `validity` interval, with the same rules as a `timeline_active`
window (`scheduling/v2/README.md`). Its scope (`instance`, `server` or `game`) decides which
instances it covers; an occurrence covers `[occurrence, occurrence + duration_ms)` intersected
with the validity. `invalidates_fact_prefixes` keeps its meaning (facts observed before the
occurrence are unknown until observed again). Game rules such as reset times and maintenance
periods exist only in the catalog data that a generator writes from the resource side; the
Runtime contains none of them.

A neutral example, one hour every day from 03:30 UTC for one instance:

```json
{"id":"neutral.reset-guard","scope":{"kind":"instance","instance_id":"instance-a"},
 "event_kind":"maintenance",
 "schedule":{"kind":"daily","clock_source":{"kind":"server","timezone_id":"etc/utc",
   "utc_offset_minutes":0,"dst_offset_minutes":0,"maintenance_drift_ms":0},"minutes_of_day":[210]},
 "duration_ms":3600000,"invalidates_fact_prefixes":[],
 "validity":{"from_unix_ms":1790780400000,"until_unix_ms":null}}
```

`reset` events (zero duration, invalidation only) stay as they are; they are not blackouts.

### Configuration blackouts

Two lists of the actingd configuration hold blackout entries:

- **Host blackouts.** `scheduling.blackout.host` covers every instance of the host: planned
  machine restarts, deploys, a person's quiet period. Default empty.
- **Instance blackouts** (Workflow #386 SR-4a1). Each `instances[]` entry's
  `scheduling.blackout` (key `instance.<instance id>.scheduling.blackout`) covers that instance
  only. Any instance may have one, for any application: it is configuration data, never a rule
  in code (Alice 10-24: 「任何应用都可以通过修改文件来达到黑名单效果」). An instance whose entry names
  no list has no entries of its own; nothing in the Runtime, the defaults file or the contracts
  names a game.

Both lists are settable while the Runtime runs (`ConfigureSettings`; an instance's list whether
or not its entry names one: since 0.12.31, Workflow #429 R-1, an instruction sets the list of an
instance whose entry names none, and clearing it leaves the instance with no entries of its own;
before, only once its entry named one, even `[]`) and accept two kinds of entry:

- `weekly` (an entry without `kind` is one):
  `{kind?: "weekly", id, weekdays, utc_offset_minutes, start_minute_of_day, end_minute_of_day}`,
  the time fields having the shape and bounds of an activity window
  (`scheduling/v2/activity.schema.json`, `window`): `weekdays` 1–7 (unique, at least one) are the
  days it starts on, `utc_offset_minutes` within ±840, both minutes within 0–1439, an `end` at or
  before `start` crossing midnight (an `end` equal to `start` lasts one day).
- `once`: `{kind: "once", id, from_unix_ms, until_unix_ms}`, the interval
  `[from_unix_ms, until_unix_ms)`, non-empty (`until_unix_ms` after `from_unix_ms`).

A list holds at most 64 entries (a range, not a threshold), and `id` is unique within its list.
An entry that breaks a rule fails check-config and startup with `blackout_config_invalid`:
`field` points at the member (a JSON pointer into the configuration file:
`/scheduling/blackout/host/<n>/…` or `/instances/<i>/scheduling/blackout/<n>/…`),
`blackout_id` names the entry when it has a usable id, and `blackout_source` (`host` |
`instance`) names the list. Through an instruction the same entries are `config_value_invalid`
(`section_check`) and the configuration in effect stays. Entries have no `applies_to`: every
blackout is complete silence.

### Activity profiles become bookkeeping days

With blackouts in place, an activity profile no longer says when an instance may run. Each
instance has one daily window `[reset, reset − 1 min)`, so that its day is the game's day
(an overnight window's `local_day` is the day it opens). A window with `start == end` is not
used for this, because it always starts at local midnight. Without a blackout, an instance may
run at any time its budgets allow. The generator change that rewrites the activity profiles is
data-side (slice SR-8), not Runtime code.

## Pure judgement

The policy crate holds two pure functions next to `activity_window_at` (Workflow #386 SR-4a1,
`crates/policy/src/evaluator/blackout.rs`). They read exactly three sources, vocabulary
`blackout_source`:

| Source | What | Covers |
|---|---|---|
| `host` | `scheduling.blackout.host` | every instance |
| `instance` | the instance's own `scheduling.blackout` | that instance |
| `catalog` | the active catalog's timeline `maintenance` events (explicit V2 validity; a zero duration covers nothing) | the instances their scope matches |

- `blackout_at(sources, instance, t)` returns the blackout covering the instance at `t`
  (`{id, source, start, end}`) or none. It is the maximal union of the overlapping or adjacent
  intervals of the three sources that contains `t`. Its `end` is the union's end, so a wake at
  that end never lands inside the next interval; `start` is the union's start. `id` and
  `source` belong to the entry that covers `t` and ends last (of equal ends: `host`, then
  `instance`, then `catalog`, then the least id).
- `next_blackout_start(sources, instance, t, bound)` returns the next blackout that begins after
  `t` and at or before `bound`, or none: its start, the union's end, and the entry that covers
  its start and ends last. When a blackout covers `t`, the next one begins after its end.
- A union is followed through at most 1 024 intervals each way (a computation bound): only a
  table that covers whole weeks without a gap builds a longer one, and the evaluation at the end
  reached finds the rest.

### Day-boundary fit

`day_boundary_fit(profile, now, required_ms)` (SCH-M D-6, pure, same file) admits a
Runtime-started policy run only if `now + required_ms` is at or before the end of the activity
window it is admitted in. Otherwise it returns `{window_end_unix_ms, required_ms,
next_eligible_unix_ms}`, the wake being the start of the profile's next window; outside every
window it returns nothing (the activity window's own gate decides). `required_ms` is the run's
expected duration E (SCH-M §3.4), the intent's `expected_duration_ms`. SR-4a2 wires it as
`policy_day_boundary_approaching` (info) at position 7, after `blackout_approaching`, on
instances whose `scheduling.day_boundary.quiet` is true in effect, for every policy dispatch
(fact refresh reads included), and admission refuses an intent that no longer fits with the
same code. Shorter work still runs up to the window's end (Alice's ruling 50, 10-24: the
day-boundary rule as recommended, per-instance switch, default on). The rule needs no blackout
entry: it holds on every instance whose switch is on, also with empty lists.

## Complete silence

Inside a blackout the Runtime starts nothing that it starts on its own for a covered instance.
The rule is decided by the requester kind of the instance's one queue (`ClaimKind`,
`crates/scheduler/src/lib.rs`), never by which client asked:

| Requester | Inside a blackout | After it ends |
|---|---|---|
| Policy dispatch (including owed condition reruns, recognition readings of Workflow #384 and owed clock occurrences) | Deferred with `blackout_active`, wake at the blackout's end; admission refuses an intent that crossed into the blackout with the same code | The first evaluation dispatches as usual |
| Recovery ladder, for each trigger stage (task, startup preparation, connection preparation, recovery preparation) | Dropped, never queued: one ladder suppression with reason `blackout` and `until_unix_ms` the blackout's end. The stability-warning count of Workflow #387 counts no record made inside a blackout | Not raised again; a fault that persists triggers anew |
| A ladder claim that waits for the key when a blackout starts (including one raised by performance pacing, Workflow #385) | Dropped the same way; the condition rerun of the run it followed stays owed | As above |
| Startup package | Stays queued; it is taken out only after the blackout (a bounded wait, wake at the end) | Runs first |
| Emulator autostart (`autostart` claim: the daemon start's, also after a watchdog start; the emulator watch's restart of a configured emulator it found stopped; IDLE-1's wake after `stop_emulator`) | Held: no key, no emulator start; it stays queued with a bounded wait. The watch's polls go on (a status read starts nothing) and it requests no second claim while one waits, so its restart counts once | Starts the emulator; the startup package follows |
| IDLE-1's idle action and wake | No action starts (as under a scheduling pause); a wake due inside the blackout queues its claims, which wait as above | The wake's claims are granted; the action is planned again |
| A #403 fence's periodic recheck (a self-check the Runtime queues) | Not queued | Due again at once |
| The start preparation a member of a device group of several owes once another member's hold of the device has ended (Workflow #437 G1, [device-group.md](device-group.md) "A failure stays where it belongs": a self-check claim the lease sweep queues) | Not queued; the member stays owed | Queued at the first lease sweep tick after it on an idle device |
| Instance monitor probe | Takes no frame; a failed take is not recorded | Probes again when due |

A lost connection is not handled: a failed startup or connection preparation inside a blackout
is observed and recorded by the probes as usual, and raises no ladder, no reconnect and no
emulator restart. The ladder rule is code, not a ladder configuration switch (Workflow #387,
rule A7): to let a ladder climb at some time, change the blackout table.

**Client runs are let through.** Runs and operations a client asks for are instructions and are
not held by blackouts or by quieting, and the safety net does not stop them: requester kinds
`direct_task_run` and `lab_operation`. Today these are the Lab's `run start` (on the command line and through MCP)
and actinglab `lab run` with the Lab observe and do operations; after Workflow #389 they are the
Lab channel's option two (actinglab `run start`, `lab run`, and MCP `ac_run_pack` forwarded to
it; `contracts/runtime-interface.md`). The probes record them as usual. A ladder that such a run's
failure would raise is the Runtime's own work and is dropped inside a blackout like any other.
A person's reconnect self-check of an instance (`SelfCheckInstance`; after #389 a Lab option-two
operation) is carried out; a ladder its failure would raise is dropped.

A ladder that is climbing when a blackout approaches does not start its next rung when that
rung's time limit plus `quiet_margin_ms` reaches the blackout's start: the ladder ends with the
suppression reason `blackout` and releases the key. It is not continued after the blackout.

**How the Runtime holds them (SR-4a3).** The host reads an instance's blackout from the three
sources with the pure judgement of "Pure judgement" on the Runtime clock: the two lists in effect
now, and a copy of the active catalog's `maintenance` events that the start and every lease sweep
tick take (a `maintenance` event with a duration and no V2 validity cannot be judged: it is left
out and recorded once per catalog generation as `blackout_config_invalid` with `field` its
`validity`, its `blackout_id` and `blackout_source` `catalog`).

- The instance's routine gate (`crates/scheduler`, `ClaimGate::Silenced`) holds the startup claim
  while a blackout covers the instance or the next one starts within the package's response
  deadline plus `quiet_margin_ms` (rule 3), and the `autostart` claim while a blackout covers it.
  A held claim is never granted at once, a hand-off to it finds no candidate, it refuses no
  dedicated lease and counts as no waiting work for a shutdown (as a paused routine entry). The
  lease sweep's pump grants it at the first tick after the gate opens. An `autostart` claim
  granted before the blackout holds its key without its Start until the end.
- A ladder's admission, and a granted ladder claim's climb, drop it with
  `recovery_ladder_suppressed` `blackout` (Info, `until_unix_ms` the blackout's end). Every lease
  sweep tick drops the ladder claims queued on a covered instance the same way. A rung's time
  limit is what its configuration bounds: the return-home package's deadline
  (`configured_package_deadline_ms` for the configured package, the default response deadline
  for a bound one); `entry_hold_ms` plus the startup package's deadline; `stop_bound_ms`,
  `start_bound_ms`, `readiness_window_ms` plus the startup package's deadline. A busy or screen
  hold's rerun of the return-home rung is checked the same way. A person's drill is a ladder's
  claim and is refused `recovery_admission_denied` inside a blackout.
- Direction ① (Workflow #387) counts no record whose time lies in a blackout the lease sweep found
  covering its instance.

## Gradual quiet

1. Every policy admission requires `now + horizon + quiet_margin_ms ≤ next blackout start`,
   checked in the evaluation and again at admission. `horizon` is the run's response deadline,
   the wall-clock hard limit that also sets its lease time. It is not multiplied by the
   performance pacing factor, because pacing never lengthens the wall-clock limit (Workflow
   #385). The next start is searched only up to `now + horizon + quiet_margin_ms`. The key
   `scheduling.blackout.quiet_horizon` (Workflow #386 SR-4a1) chooses the horizon: `deadline`
   (the default, the response deadline) or `expected` (the run's expected duration E, the
   intent's `expected_duration_ms`); slice SR-4b changes its default to `expected` with the
   safety net. The response deadline (SR-4a2) is that of the request the dispatch runs under:
   admission reads the request it is admitted with; the evaluation, before any request exists,
   reads the one it will be: a fact refresh read runs its instance's recognition maintenance
   package under the request's default deadline (60 s), and every other scheduled run, of a
   configured procedure or of a composed standard pack, under the bound every such request
   carries (30 min, `ContainedTaskRequest::MAX_RESPONSE_DEADLINE_MS`). Under `deadline` a policy
   run therefore starts no later than 31 min before a blackout with the default margin.
2. A candidate that fails it is deferred with `blackout_approaching` and wakes at the end of
   that blackout; `required_ms` is its horizon. Shorter candidates still run, so the closer the
   start, the shorter the work that is admitted: there is no fixed quiet start. Admission
   refuses an intent that no longer fits with the same code, at Info (no lease, no run).
3. A startup package is taken out of its queue, and a ladder starts each rung, only under the
   same condition with its own time limit; otherwise it waits (startup package) or ends
   (ladder) as above.
4. From `start − hard_quiet_ms` (default 0, off) no new policy dispatch, ladder rung or startup
   package starts. For a policy dispatch (SR-4a2) this is part of rule 1: a candidate is
   deferred `blackout_approaching` when `now + horizon + quiet_margin_ms` passes the start or
   `now + hard_quiet_ms` reaches it.
5. A policy run admitted under rule 1 ends before the start, because its deadline is hard
   (the lease deadline is the earlier of the request deadline and the lease expiry).

## Safety net at the start

With `stop_in_flight_at_start` (default true), a run the Runtime started itself that is still
active when a blackout starts stops at its next checkpoint with `blackout_run_stopped`. Two
cases are realistic: a ladder rung or a startup package that outlasted its estimate, and a
policy run held by performance pacing at stage S4, whose wall clock keeps running while it is
held, after the blackout table changed following its admission (a newly activated catalog
event or a changed host entry). A stopped ladder ends and does not continue; a stopped startup
package goes back to its queue and runs after the blackout; a stopped policy run settles as a
condition termination and is rerun after the blackout (`policy-suspension.md`, "Condition
termination and owed reruns"). Client runs are never stopped.

The stop uses the checkpoint mechanism of the operator pause drain (`scheduling-pause.md`) with
its own reason; it is not an operator pause. The run's cancellation reason is the new
`ContainedTaskCancellationReason::BlackoutStop`, and `from_failure_code` maps
`blackout_run_stopped` to it (together with Workflow #385's `PerformanceYield` for
`perf_run_yielded` and `perf_hold_expired`). Both values are one revision of the interface
between the Runtime and its clients, so the Runtime and the UI ship it as a pair. Until SR-4b,
rules 1 and 5 of "Gradual quiet" still keep policy runs out of blackouts.

## Order of the deferrals

A pair the evaluator settles on its own before it is a candidate never reaches this list: its
trigger and feedback stop, its task cooldown and (SS-4, since 0.12.34) the no-progress guard
(`policy_no_progress`, [scheduling/README.md](scheduling/README.md), "No-progress guard"), in that
order. The policy evaluation decides a candidate's deferral by the first of these that applies;
its code is the decision's reason:

1. a control gate, in the one order of [player-hold.md](player-hold.md), "The one order of the
   control gates" (R-7a §2.6; Workflow #429 R-7a2, register §1.234, since 0.12.35; before it,
   the global pause came first and a fence was refused only at admission). The first in effect
   is the reason, with no wake:
   - **1a.** the instance's player hold (`dispatch_player_held`; R-7b fills it);
   - **1b.** the instance's own operator scheduling pause, any stage (`dispatch_paused_instance`);
   - **1c.** the global operator scheduling pause (`dispatch_paused_global`);
   - **1d.** the instance's #403 resource fence, any state (`dispatch_resource_fenced`, value
     `instance_id`); the admission refuses with it too, for an intent evaluated before the fence.
   Readers of not-run reasons take the four codes as one class (vocabulary `instance_gate`);
2. the instance is held or in takeover cooldown (`dispatch_instance_held`,
   `dispatch_instance_cooldown`);
   - **2a.** (since 0.12.198) the disk capacity gate is closed (`capacity_admission_refused`, value
     `operation` `evaluate_policy_cycle`; [capacity-admission.md](capacity-admission.md), "While the
     gate is closed"). It holds every instance alike, with no wake: the sample that opens the gate
     wakes the evaluation. It is a hold of the instance in all this contract says of positions 1 and
     2 (no fact refresh demand, no turn taken in a capped order), and a waiting gate for the
     clock-slot records;
3. the task package is suspended (`pack_admission_suspended`, `policy-suspension.md`);
4. a blackout is active (`blackout_active`; SR-4a2: judged once per instance as the cycle
   starts, wake at the blackout's end);

**The person's wait** (#479 PERSON, since 0.12.116; before 4a): the instance waits for a person
(`person_required_pending`, values `instance_id`, `fact_key`, `page_id` and `observed_at_unix_ms`,
the page and since when): its `health.application.person_required` names a page in the
evaluation's facts ([instance-fact-store.md](instance-fact-store.md), "Person required facts").
Every candidate of the instance waits, a store update task, an owed rerun, an immediate rerun, a
remedy request and a chain's successor included, with no wake of its own, whatever its rank (the
evaluator's `InstanceHolds`, which replaces 4a's and 4b's hold of the instance); the fact
refresh's deferral names the code as its `gate_code`. Other instances are not held; the other
members of the instance's device wait with `device_group_waiting` (`device_group_wait`
`person_required`, [device-group.md](device-group.md)). Nothing ends it by time or count: a
person's resume of the instance with the word that the page is dealt with does (fix round 1:
`person_dealt_with`, [scheduling-pause.md](scheduling-pause.md), "Resume"; a resume without it, a
tool's release of its own hold included, ends none). Admission does not judge it again (an intent
evaluated before the fact changed is `policy_facts_stale`). Fix round 1 (the coordinator's rulings
3 and 4): beside the evaluation the Runtime treats the wait as a scheduling pause of the instance
and of every other member of its device: the routine gate holds their routine entries (a
dispatch, a ladder's claim, a startup package after an emulator start, an idle wake or a ladder's
hand-off); no ladder is admitted or climbs on (A6, `recovery_admission_denied`; a recovery the
cool-down kept, or an unavailable instance's probe held, is let go with its record; an entry
block's held recovery waits; [emulator-control.md](emulator-control.md), "A page for a person");
no automatic emulator start starts its emulator (`emulator_autostart_skipped` `person_required`);
the idle check takes no action and no rest on it. The idle plan counts a decision the wait holds
neither due nor a wake, as 4a's, so no wake runs a startup package for it; relief alone may stop a
waiting instance's emulator ([emulator-control.md](emulator-control.md), "Relief below the start
gate"), which then stays stopped until a person's word. The look ahead behind a hold does not read
it. For the clock-slot records it is a waiting gate;

**The maintenance deferral** (MAINT-HOLD, since 0.12.153; after the person's wait, before 4a):
runs on the instance met a maintenance page lately (`maintenance_pending`, values `instance_id`,
`fact_key`, `count`, `observed_at_unix_ms` and `next_eligible_unix_ms`): its
`health.application.maintenance` holds a count *n* above 0 in the evaluation's facts
([instance-fact-store.md](instance-fact-store.md), "Maintenance facts") and the evaluation's time is
before its observation plus `scheduling.unavailable_probe`'s interval for *n* (the AVAIL-1
intervals, [runtime-config.md](runtime-config.md)). Every candidate of the instance waits until
that time, its wake: a store update task, an owed rerun, an immediate rerun, a remedy request and a
chain's successor included (the evaluator's `InstanceHolds` too, which replaces 4a's and 4b's hold
of the instance; such a candidate's reason names the time, its decision none); the fact refresh's
deferral names the code as its `gate_code`. The time is computed from the fact at each
evaluation, so a restart keeps it and a changed interval takes effect at once; nothing else ends
it, and nothing acts when it ends: the next candidate dispatched starts the game cold (the
instance's application was stopped at the page) and is the try. An instance that declares no
startup package keeps its application at the page (nothing would start it again), so the candidate
dispatched then sees what was left on screen and is the try all the same
([package-reference.md](package-reference.md), `interrupts.json` `result`). Other instances, the
other members of its device among them, are not held. The look ahead behind a hold lets a
candidate through at that time; the idle plan counts a decision it holds due at that time, as one a
blackout or a closed activity window holds back, so the idle check may act meanwhile and a wake
comes at that time less the action's lead. For the clock-slot records it is a waiting gate; it is
no held record's code (it ends by itself);

**4a.** the instance waits for its game's client update (`application_update_pending`, values
`instance_id` and `fact_key`; UPD-1, since 0.12.30, design `rd-1029/design-upd1.md` §4): its
`health.application.update_required` is `true` (confidence above zero) in the evaluation's facts
([instance-fact-store.md](instance-fact-store.md), "Application update facts"), and the
candidate's task is not a store update task (one whose procedure's bound package declares
`store_update` in `control.json`, as the remedy table's metadata-only scan reads it; a package
the scan cannot read is not one, and the table names it). Every other candidate of the instance
waits, an owed rerun (before position 6), an immediate rerun (R22), a remedy request or retry
and a chain's successor included, with no wake of its own: the fact's change wakes the
evaluation. The fact refresh's deferral names this code as its `gate_code`
(`fact_refresh_pending`), as a blackout's does. A store update task still passes positions 1 to
4 and 5 onward. Other instances are not held (#419). While an instance waits, the packages' files
are compared at most once per `scheduling.suspension.lift_check_min_interval_ms` with those the
table was built from, and it is rebuilt when they differ ([remedies.md](remedies.md) section 7.1),
so a store update package placed in place is known from the next rebuild. Admission does not judge
it again: the fact is an evaluation input, so an intent evaluated before it turned true is
`policy_facts_stale`. The idle plan counts such a decision neither due nor as a wake, nor
(fix round 1) any other decision of a waiting instance but a store update task's: a task the
position never saw (its cooldown, its clock trigger not come) names its own wake, and would only
be held here once it became a candidate. **Whatever the ranking** (fix round 3, CI run
40858239951): the round settles some candidates before it asks the closure (one behind its
instance's selected candidate, one behind the shared run limits, one a chain handover holds); on
a waiting instance such a candidate that is not a store update task is held here all the same,
`application_update_pending` with no wake in place of `instance_already_selected`,
`heavy_scene_budget_deferred`, `policy_concurrent_runs_deferred` or
`policy_chain_handover_waiting` (the policy crate's `InstanceHolds`,
`evaluate_with_instance_holds`; the fact refresh's names it as its gate). A placement block
(`Blocked`, such as `heavy_scene_budget_exhausted`) keeps its own code: such a candidate never
enters the round, and it is not eligible. So a
store update task that ranks first never leaves the instance's other candidates eligible and
unselected. A candidate the closure is asked about is answered by positions 1 to 4 first, as
above;

**4b.** the instance is entry-blocked (`instance_entry_blocked`, values `instance_id`, `task_id`,
`decision_id`, `failure_code` and `observed_at_unix_ms`; Workflow #490 ENTRY-A, since 0.12.77,
register §1.494; [policy-suspension.md](policy-suspension.md), "A failure at the entry"): a
scheduled run there failed at its entry (`task_id`, `decision_id`, its failure `failure_code`, a
code of class `pack_logic_mismatch`, since `observed_at_unix_ms`) and blocked it (since 0.12.144,
the owner's ruling of 12-08: only when another task failed at its entry there within
`scheduling.unavailable_probe.attention_after_ms` before it and no run was let in since that
failure, when its own recovery did not recover, or while it was blocked already; "One failure
holds its pair, not the instance"), and no recovery or run of the
instance has succeeded since, no resume lifted a pause of it, no blackout covered it at the lease
sweep's tick and no fence took it, and the Runtime did not restart. Every candidate of the instance waits, an owed rerun, an immediate rerun, a remedy
request or retry and a chain's successor included, with no wake of its own: the block's end is
followed by a lease end (the ladder's, the run's, the resume's reconnect), which wakes the
evaluation. A store update package's task passes, as it passes 4a (fix round 1: an instance whose
game asks for an update fails every entry, and only that task can end it; its success ends the
block as any run's does). The fact refresh's deferral names this code as its `gate_code`. Other
instances are not held. As for 4a, the round's candidates settled before it asks the closure wait
with this reason too (`InstanceHolds`, the store update tasks let through); an instance 4a holds
keeps 4a's hold. The evaluation reads the blocks under
the policy outcome gate a settlement blocks under, so no evaluation sees the run's settlement
without its block; admission does not judge it again. The idle plan counts such a decision due
(eligible, no wake): an idle action never closes a blocked instance, whose recovery is coming. For
the rest of another member of its device (`return_home`) it counts no more since 0.12.188 (the
coordinator's ruling of 12-26): while the block holds the whole instance (nothing selected on it, no
store update task due), the member in front rests without the blocked member's plan being read
([runtime-config.md](runtime-config.md), "The `idle` section"), and the block's recovery waits for
the device as behind any claim of it; a member in front that is blocked itself does not rest. The
look ahead does not read the block (it reads the pairs' waits below: #486 ASLEEP-1 fix
round 2, "The idle plan behind a hold"). The not-running row of the schedule explanation
names it, since the first evaluation that deferred the instance so. Then (fix round 4, rulings 2
and 3; [policy-suspension.md](policy-suspension.md), "A pair that keeps failing at its entry"), on
an instance not blocked or for a store update task that passes the block, a candidate whose pair
(instance, catalog task) failed at its entry n times in a row waits `instance_entry_task_waiting`
(`count`, `next_eligible_unix_ms`) until `scheduling.unavailable_probe`'s interval for n has passed
since the end of the block that failure set and of any later block of the instance (since its
settlement until a block ends; after a failure that blocked nothing, at least until the end of the
cool-down window it met the ladder in, read again at each evaluation as #503 LADDER-HOLD reads its
pair below, which the activity window's end does not cut), and one set aside for its window waits
`instance_entry_task_set_aside` (`count`, `limit_count`, `window_end_unix_ms`) until the window's
end; each wakes at its end and neither holds past the window's end (but for that wait for the
ladder); a fact refresh names the code as its `gate_code`. Only that task waits: the instance's other candidates are not held, and no rule
that orders tasks changes. Right after it (#503 PACE, since 0.12.100, register §1.545;
[policy-suspension.md](policy-suspension.md), "A pair whose runs keep failing"), on an instance
not blocked, a candidate ENTRY-A's pair gate does not hold whose pair (instance, catalog task) has
failed n times in a row in its window, n of 2 or more (failures no condition settled that left it
unpaused), waits `instance_task_failure_waiting` (`instance_id`, `task_id`, `decision_id`,
`failure_code`, `observed_at_unix_ms`, `count`, `next_eligible_unix_ms`) until
`scheduling.unavailable_probe`'s interval for n − 1 has passed since that failure's settlement, and
one set aside for its window (its failures whose wait is the longest interval that came although
another scheduled run succeeded on the instance reached its rule's `escalation_threshold`) waits
`instance_task_failure_set_aside` (`count`, `limit_count`, `window_end_unix_ms`) until the
window's end; each wakes at its end,
neither holds past the window's end, and a fact refresh names the code as its `gate_code`. Every
candidate of the pair waits, whatever makes it one; only that pair; a store update task never has
such a pair. Admission does not judge it again, and a wait writes no record at an evaluation (the
settlement that sets it writes its one record);

5. the task package is not loaded (`pack_registry_not_loaded`, Workflow #389), then the pack
   schedule closes it (`pack_schedule_closed`, `instance-fact-store.md`, "Pack schedule facts";
   built by Workflow #429 R-8, since 0.12.55: every candidate of the closed package, an owed
   rerun, an immediate rerun and a chain's successor included, with the covering row's end as
   its wake, none for an open-ended row);

**5a.** a value set on the application excludes the task's rule (`goal_value_excludes_rule`, info,
values `instance_id`, `task_id` and `variable_name`; Workflow #500 SV-2, since 0.12.81, register
§1.511; [package-variables.md](package-variables.md), "A value set on the application decides which
rules run"): the candidate's task carries a value for a variable of its package (its rule's
`variables`) while the application holds another value set for it, the first such variable in
declaration order. Every candidate of the pair waits, an owed rerun, an immediate rerun, a remedy
request or retry and a chain's successor included, with no wake of its own: clearing or changing
the set value is a change of facts, which wakes the evaluation. Nothing fails and no budget is
taken. The fact refresh's candidate carries no rule value and never waits here. The look ahead
behind a hold reads it after position 5, and the idle plan counts such a candidate held back with
no time (#486 ASLEEP-3, "A later position that names no time": `hold_back_untimed`), as it counts
one a closed pack schedule's row with no end holds. A rule that carries the set value, or does not
carry the variable, is not held. Fix round 1 (register §1.511; package-variables.md, "Carried by
the rule"), first at this position: the declaration in force of the candidate's package no longer
takes a value its task's rule carries (a package replaced since the generation in force was
composed; the composer's judgement, `judge_rule_variable_value`, run again at each evaluation):
`goal_value_rule_refused` (warning, values `instance_id`, `task_id`, `package_id`,
`variable_name` and `variable_problem`, the first such variable in declaration order), held as
above, every candidate of the pair, with no wake of its own and no time for the idle plan;
nothing is dispatched; repairing the package (read again at the workbench's next check) ends it.
Workflow #455 TK-1 (since 0.12.89, register §1.532; package-variables.md, "A variable a rule
gives"), first of all at this position: the declaration in force of the candidate's package
declares a variable only a rule gives (`given_by: "rule"`) and the task's rule carries no value for
it (a package changed since the generation in force was composed, whose composition is then
refused): `goal_value_rule_missing` (warning, values `instance_id`, `task_id`, `package_id` and
`variable_name`, the first such variable in declaration order), held as above, every candidate of
the pair, with no wake of its own and no time for the idle plan; nothing is dispatched; the
workbench's next check that reads a package without such a variable, or a generation whose rule
carries the value, ends it. A stored value never excludes a rule by such a variable (no stored
value is read for it). None of the three codes is a gate the clock-slot planning records of
Workflow #372 K2 name (below), so a due clock slot any of them holds writes no clock-slot record;

**5b.** the task's package needs an external runner that is not attached to the application
(`external_runner_not_attached`, info, values `instance_id`, `task_id`, `package_id` and
`external_runner`, the kind the package names; External runners R3, since 0.12.194, the owner's
direction of 12-27; [runtime-config.md](runtime-config.md), "External runners", *One copy, one
application*): an external step of the package names a kind (`external.runner`, as the remedy
table's metadata-only scan reads it, the first one missing in the order of its steps) and no runner
of that kind has the application as its `instance` in the configuration in effect. One attached to
another application, or to none, is not there for it. Every candidate of the pair waits, an owed
rerun, an immediate rerun, a remedy request or retry and a chain's successor included, with no wake
of its own; nothing is dispatched, so nothing fails, no budget is taken and no rule's failure count
moves. A chain whose head needs none runs up to the step that does, and that step waits. The
instance's other tasks are not held. Attaching one ends it: that change of the configuration is
applied without a restart and wakes the evaluation
([runtime-interface.md](runtime-interface.md), "The external runners"). A package the scan could not
read is not held here: its run asks for its runners itself before it reaches the device
([linear-steps.md](linear-steps.md), "External steps"). Both looks ahead of the idle plan read this
position after 5a, and such a candidate is held back with no time for it, as at 5a. The code is no
gate the clock-slot planning records name;

6. performance pacing pauses the instance or its run interval has not passed
   (`perf_scheduling_paused`, `perf_pacing_gap`, Workflow #385), an owed rerun waits for the
   pacing stage (`policy_rerun_waiting`), or an entry-cost task waits for it
   (`policy_cost_commit_waiting`, `cost-commit.md`);
7. a blackout is approaching (`blackout_approaching`, "Gradual quiet"), then, on an instance
   whose `scheduling.day_boundary.quiet` is true in effect, the run does not fit its activity
   window by its expected duration (`policy_day_boundary_approaching`, "Day-boundary fit");

**8a.** a remedy round holds the task (`policy_remedy_waiting`) or stopped it for a person
(`policy_remedy_unchosen`, `policy_remedy_unavailable`, `policy_remedy_exhausted`; Workflow #411
B15, [remedies.md](remedies.md); written ahead of slice R4); #503 PLACE-R fix round 1 (since
0.12.107): or a value stored for one of the task's parameters names no option its package
declares, which withholds its dispatch by its own rule (`policy_remedy_parameter_invalid`,
[remedies.md](remedies.md) section 3.3 item 2, no wake); this code is none of the clock-slot
gates below, so a clock slot it holds is not recorded as refused or deferred;

8. availability: budgets, activity window, interval, backoff, task pause (as today);
9. the random delay (`dispatch_random_delay_waiting`; Workflow #405 D1): on an instance whose
   `scheduling.random_delay.enabled` is true in effect (its own
   `instance.<id>.scheduling.random_delay.enabled` or the section's), a (task, instance) pair that
   passed positions 1 to 8 and has no draw draws one: `due_at` is the evaluation time, the delay
   is `min_ms` plus a value uniform in `0..=max_ms - min_ms` from a SHA-256 seed over the cycle's
   seed, the task, the instance alias and `due_at`, cut to the earliest of the intent's
   `facts_fresh_until_unix_ms`, the last millisecond of its activity window and (SR-4a2) the
   quiet point, the latest start that still passes position 7: the next blackout start minus the
   horizon and `quiet_margin_ms` (or `hard_quiet_ms` + 1 ms, the longer) and, where the
   day-boundary fit applies, the window's end minus the expected duration E (0 when nothing is
   left), and the planned start is `due_at` plus the delay. The pair is deferred with a wake at
   its planned start until then, and is dispatched at the first evaluation at or after it that
   lets it through; its `policy.dispatch_intent` carries `random_delay` (register X14). Every
   due pair of the instance draws its own delay, and a waiting pair does not take the instance,
   so another pair whose delay ended runs meanwhile. The draw is kept while an earlier position
   defers the pair and through a refused admission; it ends when the pair's latest admitted
   dispatch is at or after its `due_at`, when an evaluation leaves the pair not eligible (trigger
   false or unknown, feedback stop, placement block), when an evaluation passes the end of its
   cut, when the instance's delay is off (its waiting pairs are released at the next evaluation)
   and when the active catalog generation changes. Draws live in memory only: after a restart a
   pair draws again. Every policy dispatch waits, dependency follow-ups, remedy requests and
   their retries, immediate failure retries and fact refresh reads included; direct runs, Lab
   operations, ladders, startup packages and emulator autostart do not pass through this
   evaluation.

**The idle plan behind a hold** (#484 IDLE-W2, since 0.12.75; register §1.488). Positions 1 and 2
defer a candidate with no wake of its own (but a cooldown's), and the decision names only them. The
idle check's plan ([runtime-config.md](runtime-config.md), "What wakes an idle instance") counts a
candidate due only when it can be dispatched now, so for a candidate positions 1 or 2 defer the
policy host reads positions 3 to 8 as well, in this order and each by its own reading, read only
(positions 3 and 8 without their lift checks, so a suspended package and a paused task count as
standing; nothing copied, drawn or noted for a clock slot; position 9 not read): the first that would hold the candidate back makes it not due for the idle plan, with that
position's release as its wake (a candidate a cooldown defers is not due before the cooldown's end
in any case: its wake is the later of the cooldown's end and that release, none when either names
none). A reading that fails leaves the candidate due, as before, and is said: a failure that stops
the Runtime ends the evaluation, any other goes to the daemon's log as a skipped background step
([runtime-config.md](runtime-config.md)). This look ahead serves the idle plan alone: the order above, the
reason and wake each deferral answers, the not-run explanation, the clock-slot records of Workflow
#372 K2 and the budgets' accounting are what they were. A position added to the order is added to
the look ahead (`PolicyHost::evaluate`, `look_ahead`). While position 2a holds (since 0.12.198), a
candidate of an asleep instance is held back with no time, due now or later, since its wake's
startup package would be refused; on an awake instance it stays due, as behind any hold, so a gate
that closes for a moment puts nothing to sleep. Of position 4b (Workflow #490 ENTRY-A) the
look ahead reads, after 4a, a pair's wait and its being set aside, on an instance not blocked or
for a store update task that passes the block, with its end as the release (#486 ASLEEP-1 fix
round 2: otherwise a plan made while the idle action's own claim held the key counted the waiting
task due, and the instance, its emulator just stopped, was woken at once for a task that could
not be dispatched until the wait's end); not the block itself, whose candidate counts due. Right
after them it reads #503 PACE's pairs the same way (since 0.12.100, register §1.545): a pair's wait
after its failures in a row and its being set aside for its window, with the wait's end and the
window's end as the release. A
candidate that the evaluation blocks
before this order because its instance is unavailable (`instance_unavailable`: a start withholds
the availability until its self-check, and a pause a start restored keeps it withheld until the
resume's reconnect) reaches no position, so on an instance the idle action closed, while positions
1 or 2 hold the instance as well, the idle plan counts it as held back with no time: not due and
no wake (fix round 2), and no task wakes such an instance before that hold ends (fix round 3, the
coordinator's ruling; which holds withdraw the availability: [runtime-config.md](runtime-config.md),
"What wakes an idle instance"). Once no hold of positions 1 or 2 stands, the plan reads the
candidate as before fix round 2, whether or not the instance is available again: an instance the
idle action closed that is unavailable and under no hold is still woken for a task that cannot be
dispatched, a spent budget included, as the look ahead never reads a candidate the placement
blocks (what this slice leaves, an issue of its own).

**An asleep instance** (#486 ASLEEP-1, since 0.12.77; register §1.497;
[scheduling/README.md](scheduling/README.md), "An asleep instance"). An instance whose emulator its
idle action stops or holds stopped, and whose availability nothing but that stop withdrew, is not
blocked at placement: its candidates go through the rest of placement and through this order as an
available instance's do, positions 1 to 9 included (the closure is asked; a pause, a held key, a
blackout, a budget, a backoff or the activity interval defers them with its own code and wake, and
the look ahead above reads positions 3 to 8 behind a hold as for any instance). Only the
candidate the round would then select is not selected: it waits with `instance_asleep_wake_due`
and no wake of its own (#486 ASLEEP-5, since 0.12.83, register §1.524; before, the evaluation's
time, so the evaluation's own wake was now), and takes the instance (and its device) for the round,
so a candidate behind it waits as behind a selected one; no intent is made for it, so nothing of
admission runs. When the driver looks again for it is the host's to say after the cycle's idle
check ([scheduling/README.md](scheduling/README.md), "An asleep instance"). Every position of
this order that defers a candidate with a time keeps its wake as before; one that names no time
holds no candidate of an asleep instance that this pick could be, since the pick is a candidate
every position let through. The clock-slot trace writes no record for it either (fix round 1, ruling 8): its
deferral is the allocation's, after the closure let it through, so no closure deferral is captured
for it, it is no placement block, and it has no intent to be owed. An instance unavailable for any
other cause is blocked at placement as before.

**Admission** (SR-4a2) judges positions 4 and 7 again, at its own time, under the admission
lock, after the intent's own checks (catalog, shape, ledger position, reason chain, approvals,
fencing, budget) and before the ceiling of its facts' freshness (`policy_facts_stale`) and the
remedy check of position 8a: an intent that crossed into a blackout, into the quiet before one
or past its day boundary since its evaluation is refused with the code the evaluation would
have deferred it with (`blackout_active`, `blackout_approaching`,
`policy_day_boundary_approaching`). The freshness ceiling comes after it because a catalog
`maintenance` event is a timeline boundary: in a V2 catalog it bounds the
`facts_fresh_until_unix_ms` of every intent evaluated before it, so an intent that crossed into
the event would otherwise always read `policy_facts_stale`, and the table of "Complete silence"
(the same code for every source) would not hold for catalog blackouts. The refusal is at Info: the
`policy.dispatch_rejected` record carries the code's outcome (its `instance_id` the instance's
opaque identifier) and the wake as `next_eligible_unix_ms`; no lease is taken and nothing runs.

Ladders and startup packages do not pass through this evaluation; their own entry points apply
the table of "Complete silence". Recognition-reading demands (Workflow #384) are collected only
from candidates that passed positions 1 to 7: an instance a blackout covers as the cycle starts
is held for the fact refresh as positions 1-2 hold one (SR-4a2), so its candidates carry
`blackout_active` and raise no reading demand. The Lab's `schedule` (MCP `ac_schedule`)
(ScheduleExplanation) show `blackout_active`, `blackout_approaching` and
`policy_day_boundary_approaching` as a candidate's `why`, with their values, and the wake as its
`next_wake_unix_ms`. For the clock-slot planning records of Workflow
#372 K2, `blackout_active`, `blackout_approaching`, `policy_day_boundary_approaching`,
`pack_schedule_closed`,
`perf_scheduling_paused`, `perf_pacing_gap`, `policy_rerun_waiting`,
`policy_cost_commit_waiting`, `policy_remedy_waiting`, `dispatch_random_delay_waiting` and (UPD-1)
`application_update_pending` are waiting gates (a slot is recorded as `clock_slot_deferred` only once its window has passed); `pack_admission_suspended`,
`feature_locked`, `policy_remedy_unchosen`, `policy_remedy_unavailable` and
`policy_remedy_exhausted` are persistent gates (`clock_slot_refused`). Position 8a's deferrals
carry no wake of their own: a remedy round's events, a changed choice or a lift wake the
evaluation.

## Owed occurrences and the bookkeeping day

A clock occurrence that falls inside a blackout stays owed (`scheduling/README.md`, "Clock
Sources") and is dispatched once at the first admissible evaluation after the blackout, against
the same bookkeeping day's budget. A condition rerun expires at the end of its bookkeeping
window (`policy-suspension.md`). Blackouts around a reset keep any run from crossing the reset.

## Configuration

| Key | Default | Meaning |
|---|---|---|
| `scheduling.blackout.host` | `[]` | Host blackout entries ("Configuration blackouts") |
| `instance.<instance id>.scheduling.blackout` (SR-4a1) | none (no entries of its own) | The instance's own entries ("Configuration blackouts") |
| `scheduling.blackout.quiet_margin_ms` | 60,000 | Margin of rule 1 and of each rung and startup package |
| `scheduling.blackout.hard_quiet_ms` | 0 | Rule 4 |
| `scheduling.blackout.stop_in_flight_at_start` | true | The safety net |
| `scheduling.blackout.quiet_horizon` (SR-4a1) | `deadline` | Rule 1's horizon: `deadline` or `expected` |
| `scheduling.day_boundary.quiet` (SR-4a1) | true | The day-boundary fit ("Day-boundary fit"); also per instance, `instance.<instance id>.scheduling.day_boundary.quiet`, default the section's |

The defaults live in the defaults file `distribution/windows/actingd.defaults.json` of the
configuration mechanism (Workflow #387) and arrive with the code that parses the keys (slice
SR-1 parses every `scheduling.blackout.*` key in v0.12.0). check-config lists each key with its
effective value and source in `config_manifest.parameters` from SR-1 on, but the keys take effect
only from SR-4a, so their presence says nothing about blackout support. SR-4a2 adds the
subsystem `scheduling_blackout` to `config_manifest.subsystems` (`enabled` true; the reason
`config_subsystem_always_on` carries as `count` the number of host blackout entries) in the same
PR as the policy's checks. A catalog generator detects
blackout support by that subsystem entry and refuses to emit maintenance blackouts without it,
because an older Runtime would ignore them silently. A key the key table marks settable can
also be changed while the Runtime runs (Workflow #387,
`ConfigureSettings`); the others are read-only there and change through the configuration file
and a restart.

## Ledger

The ledger is written only by the probes on the paths above; this document adds no direct
write. A dropped ladder is the existing `runtime.lifecycle_observed` suppression record
(`recovery_ladder_suppressed`) with the new reason `blackout`; `RecoveryLadderSuppression` gains
that persisted value, and builds from v0.12.0 on read it (registered by Workflow #383 AO-0 with
the other v0.12.0 shapes). The evaluation's deferrals are not ledger records, apart from the
clock-slot records of #372 K2; a startup package's wait shows only in the status. A stopped run
keeps its failure terminal with `blackout_run_stopped`.

## Codes

| Code | Category | Values | Slice |
|---|---|---|---|
| `blackout_active` | info | `instance_id`, `blackout_id`, `blackout_source`, `next_eligible_unix_ms` | SR-4a2 |
| `blackout_approaching` | info | `instance_id`, `blackout_id`, `blackout_source`, `blackout_start_unix_ms`, `required_ms` | SR-4a2 |
| `policy_day_boundary_approaching` | info | `instance_id`, `window_end_unix_ms`, `required_ms`, `next_eligible_unix_ms` | SR-4a2 (new; SCH-M D-6) |
| `blackout_run_stopped` | error | `blackout_id`, `blackout_start_unix_ms` | SR-4b |
| `blackout_config_invalid` | error | `field`, `blackout_source`; `blackout_id` when known | SR-1, SR-4a1; SR-4a3 (a catalog `maintenance` event without V2 validity, `blackout_source` `catalog`) |

`blackout_source` (vocabulary `blackout_source`: `host`, `instance`, `catalog`; SR-4a1) names
the list a refused entry is in, or the source of the entry a judgement reports.

None of them triggers the recovery ladder; the default ladder configuration contains none of
them (Workflow #387).

# ActingCommand Runtime Contracts

These files are versioned data and protocol contracts between the runtime decision/data core, UI, and execution layer.

## Files

- `runtime-api.openapi.yaml` — local HTTP API reserved for the UI.
- `runtime-events.schema.json` — WebSocket event envelope and payload schema.
- `global-ledger-query.md` — shared query predicates, indexes, bounded watch and read-only event pages.
- `task-flow.schema.json` — declarative task-flow schema.
- `ocr-fields.md` — operation 0.8 typed post-admission fields and task-run projection.
- `resource-readings.md` — the `task.json` family `resource_readings` (reading marks): declaration and version gate, the kernel reading on the frames a run reaches the marked pages on, joined before `Finalizing`, its failure codes and the recognition maintenance package (Workflow #384 D2-S2); the family `resource_adjustments`, an operation's resource changes read live after it is confirmed (Workflow #384 D2-S3).
- `task-diagnostic-stream.md` — task-owned raw evaluation records, verified streaming and bounded read-only export.
- `device-diagnostic-budget.md` — owner-epoch Shadow diagnostics, source references and bounded close summaries.
- `nemu-owned-resource-close.md` — fenced connection retirement and bounded completion of Runtime-owned Nemu resources.
- `read-session-resource-close.md` — Scheduler-authorized retirement of retained observation sessions.
- `sqlite/schema.sql` — authoritative versioned Runtime state, migration, and release-set schema.
- `runtime-project-interface.md` — versioned read-only project projection and compatibility matrix.
- `ledger-performance-export.md` — read-only, raw-event-paginated stutter and clock-jump export.
- `performance-timing-signals.md` — microsecond `touch_response_us` / `capture_acquire_us` payload fields, the summary of the parts of an acquisition (`capture_timing_summarized`), their context maxima and the host-level summary fold.
- `performance-control.md` — the per-instance performance-control directive and how policy dispatch admission and new Business leases consume it.
- `page-projection.md` — package annotations and the shared bounded single-frame page projection.
- `runtime-fact-store.md` — the Runtime's own fact records (disjoint from instance facts), the memory-only store, and ledger-only persistence.
- `selection-policy.md` — the declared selection document, its canonical identity, and the pure evaluator's semantics.
- `candidate-projection.md` — `actingcommand.candidate-projection.v1`: one layout's candidate set on one frame, its IDs, hash, budgets and public/controlled forms.
- `color-digest.md` — `color_digest.v1`: the integer color-layout digest of one declared rectangle, its golden values and error codes, and its package declaration (task source entry, derived recognition pack `0.7` `color_digest` target, admission pointers).
- `recognition-preprocess.md` — recognition preprocessing (Workflow #411 A58, #428 CFL-1, since 0.12.29): the fixed chain of at most four steps (`keep_colors`, `keep_range`, `gray`, `contrast`, `threshold`, `invert`) that turns a region's RGB pixels into a gray or binary region before a recognition reads it, its two legal shapes, the arithmetic of every step (HSV on the 0–179 hue scale, the scene's gray, Otsu in integers, quotient first and remainder second) with its version `preprocess.v1`, the region domain of at most 2^24 pixels and Otsu's 108-bit bound within it, the evidence `kept_milli` (before `invert`), `inverted` and `threshold_value`, the refusals with their pointers, golden values and author examples; section Hand-over (CFL-2): the package member `preprocess` on OCR targets and shared reads, the processed region handed to the OCR reads with its blocks moved back, the deadline rechecks, the read-only evidence and the `package_bundle_preprocess_divergent` warning.
- `display-adapter.md` — the display adapter (Workflow #392): the base, scale and device spaces, the map M (orientation, layout, scale factor, scale space, anchor and frame areas, kinds), nine-grid anchors corner by corner, region classes, the rounding table, cropped and turned frames, and the codes `display_map_unresolved` and `display_map_stale`; the capture side for the identity and a pure scale (Workflow #392 DA-2a, section 8: the frame gate, the run's declaration, rebuilds, the input prerequisite); the declared safe area (Workflow #392 DA-4b-D, section 9: the declaration file `actingcommand.display-safe-area.v1`, an instance's device model, the live change, the refusals); later slices add translations and the input side.
- `live-view-surface.md` — the console's live view surface (since 0.12.181, slice S1; `crates/live-view-surface`, Windows only): one local named shared memory section per view, its name and its read-only security descriptor, layout v1 (`actingcommand.live-view.v1`: the header and three slots, every member's offset, size and meaning), the closed words, the seqlock the writer and a reader keep, the end of a view, and the size arithmetic; frames in memory only, the paging file and crash dumps outside the guarantee.
- `selection-graph.md` — the #308 selection graph; section Checks: named composite checks (recognition pack `0.7` `composite` targets), their evaluation and where they may be used; section Candidate layouts: recognition pack `0.7` `candidate_layouts`, their rules and feature values; section Records: the `task.selection_evaluated` ledger record and its evaluator mirror.
- `resource-targets.md` — the instance resource target policy: the frozen v1 and the valuation-aware v2 documents, their rejection reasons, the `ApplyResourceTargets` entry and receipts, and their storage as the instance fact `session.resource_targets` (the evaluation is specified in `resource-targets.md`, section "Evaluation", with "Resource weights (v2)").
- `server-keys.md` — persisted server variant key policy.
- `actinglab-dry-run.md` — the global actinglab `--dry-run`: each command's declared mode (preview, refused, no_effect, mixed), the `dry_run_unsupported` refusal, the preview shapes and the registered bootstrap and transient writes.
- `primitive-service.md` — language-neutral execution-layer boundary for Rust or other worker implementations.
- `external-runner-declaration.md` — the declaration file of an external runner (External runners E3): which files of the program matter, named below folders the caller gives, and how the Lab makes of it the entry of the configuration's `external_runners`; its second version (External runners L2), by which the program's own folder is enough; and the attachment a host is placed in the root from (External runners L3).
- `external-proxy.md` — the line protocol between the Runtime and an external runner over its standard streams (Workflow #501 P1, interface `external-proxy`): frames, the handshake both forms share, the closed set of requests and their answers, the device's raw frame and its coordinates, the one-way probe messages and the refusals.
- `actingd-check-config.md` — side-effect-free `actingd check-config` configuration validation and its result schema.
- `agent-wake.md` — the Runtime's messages to registered channels (Workflow #432): the optional `agent_wake` section and its refusals, the first triggers, rules and guards, the fixed message and its limit, the body file, the channel registry and the delivery states.
- `agent-forward.md` — how the Runtime reaches each client's session (Workflow #432): the Lab's `agent` rows, Claude Code's hook, live record, token and one send, the restore of a stopped Claude Code session through Claude Desktop with its per-channel switch, Codex's one send through the desktop's IPC with its one fallback and the accepted race, DSH's embedded helper and its one send, and what depending on a client's private protocol costs, the one silent case included. The only contract with client words.
- `runtime-config.md` — the shared configuration mechanism (Workflow #387 D1b): the crate `runtime-config`, the file and instruction layers, the defaults file `actingd.defaults.json`, the key table, the facts `config.parameters.<section>`, `config.selection` and `host.config_overrides`, the `ConfigureSettings` instruction with its checks and records, the restore of instruction values at start (the later change wins), and its codes.
- `component-interfaces.md` — the `interfaces` declaration in the Runtime, Tools and UI build manifests and in resource bundles: the interface vocabulary and revisions with their code anchors, what a range means, the containment and negotiation checks, the bump rule, the known table for undeclared v0.11.0–v0.11.2 releases, what Runtime v0.11.3 moved, the checks acsetup makes per operation and why a Runtime rollback from v0.11.3 to v0.11.2 is refused (Workflow #364).
- `live-view.md` — the console's live view (since 0.12.181, slice S0; `runtime-client` 34; served since 0.12.182, slice S2): the four reads (open, renew, close, status) and their answers, read-only video windows (`runtime-client` 47), explicit window control (`runtime-client` 48), where the frames come from, the stream shared by a device's views, the refusals, the closed words of a view's state, the lease and the heartbeat, and the two records of a view, its open and its end (since 0.12.194, slice S5; `ledger` 20); the surface's layout is `live-view-surface.md`'s.
- `actingd-unlock-owner.md` — offline `actingd unlock-owner`: the operator's confirmation appended as the retained owner epoch's close evidence, the `owner.unlock` fact and its result schema.
- `owner-journal.md` — the `owner.lock` owner journal: records, the reader's derived state, the in-epoch checkpoint fold, its side-file crash recovery and error codes.
- `state-root-installation.md` — the state root remembers its installation (Workflow #453 S11): the installation's identity `install\identity.json`, the state root's record `installation.json` and its tagged fact, which root is the installation root, the start's check before anything is written and its claim under the owner lock, the writers that only check, check-config's `state_root_installation`, the installer, what a person does when a start is refused, and the codes.
- `runtime-watchdog.md` — the watchdog's `status` / `run-once` / `install` / `uninstall` (`tools\actingwatch.exe`, the Lab's `alive`, `watchdog install`, `watchdog uninstall`): the per-minute tick that starts a single-location root's Runtime again after an end without a formal close, its decision table, start methods, budget, gap grace, the launcher, the per-user scheduled task, `<root>\watchdog\` files and exit codes.
- `install-cli.md` — the Lab's rescue module, the command-line installer of a single-location root (Workflow #421, Workflow #434 LAB-3 and LAB-7): the `install\` layout and its kept files, release verify and stage, adopt, update and rollback with plan ids, the interface checks, the rollback gate, the writer lock and watchdog row 7a″, the guards, the stop, start, configuration, instance, pack and fresh-root commands of later slices, the state and journal documents with their steps, and its outcome codes.
- `device-binding.md` — an instance's device kind (`emulator`, `handset`), the private binding file `<state root>\private\device-bindings.json` that alone holds a handset's serial, the handset's label and fingerprint in the records, and the unbound handset (Workflow #398 RD-1b).
- `emulator-control.md` — explicit emulator instance start/stop/restart: origin gate, per-instance fence, close-before-stop, tool timeouts and wait criteria, event shape, the `device.connected` program fact and the Lab's `emu` rows.
- `device-group.md` — several applications on one device (Workflow #437 MAPP, not built yet): the words device, instance and device group, the entry member `device_group` and its checks, the refusal of two undeclared entries on one device, a group of one as today, the group derived and never stored, one queue, worker and lease per device, one pick per device per round with its waiting reason, the switch before a run, the device-level actions of the first slice, failures, pause and hold, and the interfaces.
- `scheduling-pause.md` — operator scheduling pause / resume: origin gate, the dispatch gate and its `Deferred` presentation, the instance drain with `contained_task_paused`, status fields, persistence across a restart (the runtime fact `host.scheduling_pause`, restored at the next start; Workflow #361 B1) with no expiry, and the Lab's `pause` / `resume`.
- `linear-steps.md` — the `linear_steps` execution mode: its control declaration and the operation `transition` and `optional` fields, admission rules, step-by-step execution with intermediate states, optional steps with their settle and retries for a swallowed input, failure codes and the mapping onto existing ledger records.
- `policy-suspension.md` — the failure identity a scheduled `linear_steps` or (Workflow #390 EXEC-3) page-graph task's settlement records as its `failure_identity` (beside the failure's `outcome`), which failures accumulate toward a pause, the immediate rerun, lifting a pause by a package update, and the read-only `actingd suspended` report; and, specified ahead of their code (Workflow #386), the suspension of a task package that admission refuses, condition terminations with their owed reruns, and the `scheduling.rerun.*` / `pack_admission.*` keys.
- `scheduling-blackout.md` — scheduling blackouts (catalog `maintenance` events and host entries) and complete silence: which requesters wait, which are dropped and which pass, gradual quiet before a blackout, the safety net at its start, the order of the scheduling deferrals, the `scheduling.blackout.*` keys and codes (Workflow #386, ahead of slices SR-4a and SR-4b).
- `cost-commit.md` — the `task.json` member `cost_commit` (entry-cost tasks): declaration, the task-to-entry-step table, ranking, the pacing-stage gate, the time check before the entry step and the `scheduling.cost_commit.*` keys (Workflow #386, ahead of slice SR-10).
- `remedies.md` — "needs further processing": a mapped outcome key whose mapping declares a `remedy` (an opaque need and the capabilities that can serve it), the capabilities a package `provides` with their parameters, the instance's choices (`session.remedy.choices`, the configuration, the package default), the run parameters, the scheduler's hold, request, retry, chain, stop, lift and expiry, and their codes (Workflow #411 B15, ahead of slices R1–R7).
- `lab-recording.md` — the Lab recording (`actinglab record start` / `mark` / `status` / `stop` and `--record` on the device commands): marks and their self-test, steps, intermediate states, application and optional steps, the recording lock, and the `linear_steps` package `record stop` generates, checks and writes as a content container (`package-reference.md`, "Containers") with its binding snippets.
- `application-lifecycle.md` — the `application` effect of task packages (launch / restart / stop of the instance's assigned application), what reads the application in front and the `application.foreground` program fact (since 0.12.185 no input of an emulator or an Android handset), and the startup package the host schedules after emulator `start` / `restart`.
- `ledger-observer.md` — the ledger as an observer (Workflow #383, target of slices AO-1 to AO-9): the two memory stores, the capture interface and the four host calls with their architecture guard, the silent gates G1–G16, the direct-write exception table (W1, W2), the capture queue with three watermark tiers and spilling, flush order and revisioned sources, write failure (retry, dump, fatal, import) and the dump file, gap records, tags and the `ledger_index` table, start and shutdown order, probes and status blocks, the `ledger_observer.*` keys, the observer's outcome codes and the call-site inventory.
- `v012-register.md` — the v0.12.0 register (Workflow #383 AO-0): every new persisted shape of ledger revision 3 with its code and writer slices, the removals of task-package digests (option 丙) and failure identity v2, the wire shapes handed to AO-0, the new fact keys and their tag class, every key of `actingd-config` revision 5 with its parsing slice, and the row capacity of `config.parameters`.
- `runtime-interface.md` — the unified interface (Workflow #389): one door, the three counters (`cli`, `mcp`, `ui`) of the general interface and the Lab channel; channel binding (`BindChannel`, `via`, the transition until U-6); the block of every request kind and the instance fact key families; the two Lab options (`lab_module_authoring`, `lab_module_debugging`) and the gate's decision; G14's `channel` and `via`; the clean mapping of actingctl and its MCP server (a record since Workflow #434 LAB-7), the console and actinglab; the upgrade state; pack load and unload; the outcome codes; the shapes handed to #383 AO-0, the wording handed to #386 SR-0 and the installer page handed to the UI.
- `runtime-outcomes.md` — the `actingcommand.outcome.v1` envelope (one code and category per result, typed values, cause links, codes mode), the surfaces and the slices that adopt it, the outcome catalog (`outcome-codes/catalog.json`, the owner fragments, the merged catalog the build generates and never commits, the compact release files) and the drift guard `tools/outcome-guard` (Workflow #378).
- `scheduling/` — frozen four-document scheduling catalog, diagnostics, canonical hash contract, and neutral examples.
- `standard-pack-schedule.md` — a game root's schedule rules `schedule.json` (`actingcommand.schedule.v1`, ROUT-L RL-1a): the file and its refusals, the classification of the registry's packages (maintenance-role, scheduled, held, unclassified), the one composer `compose_standard_pack_rules` (one copy per bound instance, `<id>@<alias>` ids with two or more, the `standard-packs` catalog without approval), and the Tools `package bundle --schedule`, `standard-pack check` and `standard-pack compose`.
- `standard-pack-authoring.md` — `actinglab standard-pack adopt` (Workflow #464 P1, since 0.12.61): a recorded package made a member of its game's standard pack in a resource repository's checkout; the decision document `actingcommand.pack-decision.v1`, the value's origin (never `model` from a caller), the checks before the first write and their problem words, the derived members and their defaults, what it writes and keeps, repeating with `--replace`, `--dry-run`, and what it leaves to other slices.
- `standard-pack-trial.md` — `actinglab standard-pack trial` (Workflow #463 S3-10, since 0.12.64): a trial of one package directory on a real application, the half that shows and refuses and keeps the record, and (Workflow #463 S3-11) its one run: the run's own refusals, the one request `run start` sends, its business end read as `run show` reads it and recorded once, and `--collect` for an end not read within the wait; the plan a plan-only line answers from one reading of the package (its content hash prefix, its declared ends by kind, its variables judged offline, the irreversible mark over `--root`, the authorization reference and what the run will still require), its refusals, the state directory's place (never inside an installed root, by `install\state.json`, or a repository), the record `actingcommand.pack-trial.v1` with its writer that never replaces one and its reader, and the three sentences every text of the tool keeps true.
- `standard-pack-goals.md` — a game root's goal declaration `goals.json` (Workflow #455 G-R1, since 0.12.60; `actingcommand.goals.v2` since Workflow #463 V1 fix round 3, 0.12.61, version 1 `goal_version_retired`): the file and an entry's members (stable name, type, block, texts, what it governs), the five types of version 2 (Workflow #463 V1 replaced the four that governed packages by the placement `variable`), the seven blocks and the fallback rule, defaults, texts and limits, the reader and the references' check with every refusal at its pointer, who reads it (`standard-pack check`, `package bundle --goals`, the installer's `place`; the Runtime's scheduler workbench since Workflow #463 V2, 0.12.61, for the variables' judgement alone, while the Runtime of 0.12.60 opens none), `package` revision 12 and, for version 2, 14, what the programs of 0.12.60 do with a version 2 file, and the safety lines it keeps out. Workflow #455 RR1 (0.12.92): version 3 (`actingcommand.goals.v3`), version 2's types and `records`, the records of whom to raise named against a table of `goal-tables.json`; version 2 `goal_version_retired`; `package` revision 28.
- `standard-pack-goal-tables.md` — a game root's tables of goals `goal-tables.json` (`actingcommand.goal-tables.v1`, Workflow #455 RR1, since 0.12.92): the game's rules for raising, its items (each with its pool and its recipe) and its tables (the lists their progress is read from, their columns with their prerequisites, their classes with their ladders, their keys with their own items and their overrides), the limits, the reader's and the references' every refusal at its pointer, the two examples, who reads it (`standard-pack check`, `package bundle --goal-tables`, `resource verify`, `standard-pack build`, the installer's `place`, the Runtime's scheduler workbench, once per content), what a refused file does (it applies no records entry; the root runs), `package` revision 28, and what the later slices compute from it.
- `pack-catalog.md` — a game root's one declaration per package `pack-catalog.json` (`actingcommand.pack-catalog.v1`, Workflow #477 PC-1, since 0.12.68), which replaced `ui.json` (Workflow #429 R-11): its display part (groups, per package its title, summary, group and risk words, the game's display) and its business part (per package the pools of `schedule.json` it consumes and produces, with an optional quantity, no value yet), what is an error and what a warning, coverage, the index both ways the Lab computes, the differences from the rules of `schedule.json`, who reads it (`packs`, `standard-pack check`, `standard-pack build`, the installer's `place`; never the Runtime), its writer `standard-pack catalog` and its merge rule, and what the later slices add.
- `package-variables.md` — a package's declared variables, the optional `control.json` member `variables` (Workflow #463 L4 slice V1, since 0.12.61): the four kinds (`choice`, `integer`, `switch`, `ordered`) and their members, the line irreversibility draws between a parameter and a variable, every refusal of kernel admission and the source parser at its pointer, the names a game root shares and the root check of `standard-pack check` with its provenance listing, the default's origin, the `goals.json` placement, `package` revision 14, the run (Workflow #463 V2: the value a dispatch hands its run, set or default, judged over the whole game root), and what arrives with V3 to V6.
- `resource-verify.md` — `actinglab resource verify` (Workflow #411 RV-1): one resource repository commit checked as its CI checks it, in one process: the clean-checkout precondition, the declarations, the pin check, the admission and format of every pack, and the bundle with its zip, read-back and installed root; the report `actinglab.resource-verify.v1`, its codes, and what stays in the repository wrapper.
- `privacy-zones.md` — a resource repository root's sensitive-zone declaration `privacy-zones.json` (`actingcommand.privacy-zones.v1`, #463 PRIV-1, since 0.12.74): public, local or absent; zones by base size, each `identity` or `value`, holding on every page; the transition list; the one list of a package's read regions (`RecognitionPack::reads`, the reading mark); the comparison and its findings; what a rectangle cannot see; the `privacy_` codes, declared ahead of their first answer.
- `problem-report.md` — `actinglab report export` (Workflow #467 RPT-1, since 0.12.61): one archive of a view of the ledger, written into a directory the caller names; the view `errors` (the newest failed and unfinished runs of a window and each instance's errors view) or, since RPT-2, the view `run` (one run by its id, a success too): the row and its refusal of an output inside the installation or state root, what is read and how each read is bounded, the failing step's scores from the diagnostic stream or its recognition record, the frames and the display line, the archive's entries, the summary page and the manifest, `no_frames`, what is never in it and the masks, the size bound's order, the answer and its codes.
- `test-gates/` — the gate map (test plan v2.2 §2.1): exactly six fragments, one per test inventory, `contract.toml`, `ledger.toml`, `host.toml`, `policy.toml`, `exec.toml` and `apps.toml`; each `[[gate]]` row has `coverage` (`"Y"`, or `"P"` only for "tested only on the cfg(test) Segment backend", never for "partial"), `tests` (a non-empty list of `<package>::<target>::<libtest path>`, target `lib`, `bin:<name>` or the integration test, each a live test without `#[ignore]`) and `incident` (a list of strings, `[]` when none). A row that predates Workflow #420 S6 also keeps its `key`, its inventory's own id as a string (`K1`…, `R1`…, `O1`…, `A1`… in `contract.toml`, plain numbers such as `"31"` in the other five; once per fragment), as history. A new row carries no `key`: its tests name it, so no number is assigned by hand and parallel pull requests never collide; `ci/gate_check.py` refuses, on a pull request, a key its base does not hold. A test goes into the fragment of the inventory whose requirement it covers. A slice appends its tests to the existing row of that requirement and leaves its coverage unchanged; it creates a row only for a requirement without one, with `"Y"` when its tests cover the whole requirement, and otherwise lists the requirement in its report. Every row a slice creates or appends to gets that slice's own incident label once (lists are append-only, no duplicates). A test name or a key leaves the map only when its feature retires, with an entry in `ci/retired-gates.toml` (its ruling, its reason and what covers its risk; Alice 10-09: a retirement needs its mapping table): on a pull request `ci/gate_check.py` refuses any other name or key its merge base holds and the head does not. `gate_map_names_live_tests` and `gate_tests_are_deterministic` (`tools/actinglab-architecture/tests/gate_map.rs`) and `ci/gate_check.py` (check `rust`) enforce it.

## Rust mainline boundary

ArtifactStore supports a task-owned `begin_stream` / `seal_stream` lifecycle.
The stream implements standard `Write` and accepts successive byte chunks;
neither opening nor appending publishes an artifact or a ledger event. The
store tracks the actual bytes written. Sealing synchronizes the staging file,
recomputes its material with a fixed 64 KiB read buffer, and compares length and
SHA-256 against the write calculation. `ArtifactStoreIssuer::issue` accepts
actual bytes or calculated opaque material through `ArtifactIssueInput`, and
remains the sole store attachment issuance entry. Material is calculated from
bytes, never a caller-declared final hash. The store then issues the
ordinary artifact identity, derives its object key, and performs its existing
no-overwrite atomic rename and `ArtifactCreated` → verification →
`ArtifactVerified` publication under the same writer mutex. Both required event
failures retain their existing published-file cleanup and fatal return.

The staging stream carries no verified reference. Its owner must consume it
with `seal_stream` or `abort` before normal task termination, including a
normally terminable failure or cancellation. Write and seal errors clean up
the staging file and propagate the original failure with any cleanup error;
an errored stream cannot seal successfully. #503 SEAL-KEEP (since 0.12.123):
a seal whose read-back length or SHA-256 differs from the write calculation
(`artifact_hash_mismatch`) keeps the staging file instead, moved to the
store's `seal-quarantine` folder as
`<sequence>.quarantined.<staging name>.<extension of its kind>`;
the folder keeps at most 8 such files (a constant of the build), the oldest
removed first, and lies outside the object folder, so no verification,
retention, cleanup or capacity decision of published artifacts reads it. The
failure carries the kept file's size and SHA-256 (`actual_bytes`,
`actual_sha256`), never its bytes; a file the store could not keep is removed
as before, with `artifact_quarantine_failed` as the failure's non-fatal
secondary cause. Explicit abort also reports cleanup
failure. Abrupt process termination can leave an unpublished partial file;
that file has no diagnostic authority or recovery mechanism. Publication facts
remain owned by GlobalLedger. Memory for store IO is bounded independently of
total artifact length, and byte-count overflow and IO failure are explicit.
Record encoding and record limits belong to the producer's schema; the byte
stream does not sample, truncate, or interpret records.

`open_projected_stream` opens an existing ledger-referenced artifact for
bounded sequential reads without a writer lock or filesystem mutation. Bytes
read before `finish` are provisional. `finish` reads any remaining bytes and
returns a verified reference only after EOF, actual length, and the complete
SHA-256 match the published reference. Reading a prefix or a record page alone
does not establish integrity. Consumers enforce the reference's privacy policy
and must complete verification before presenting the page as verified. Recovery
and read-only reference verification also use bounded material calculation;
existing byte-vector read interfaces retain their behavior.

Each formal contained task records its effective configuration before entry
preflight as `actingcommand.runtime.effective-task-configuration.v1` in a
GlobalLedger-linked DiagnosticJson artifact. Registered device configurations
retain their requested backends, configured ADB, the configured serial's label,
resolved target, timeouts and explicit MuMu path inputs. Providers without a
registered device configuration carry an explicit absent device observation;
task timing remains recorded. The production registry supplies its parsed
configuration directly.

Device serials (Workflow #398 RD-1a): a target is named by its label, never by a
device serial. A target addressed by `HOST:PORT` keeps `HOST:PORT`; a target
addressed by an adb serial is `handset:<alias>`. The serial members of the
effective configuration (`configured_serial`, `resolved_serial`,
`selected_serial`, the input selection's `serial`) and the capture geometry's ADB
source carry the label.

The task interpreter and the record share the same effective timing view:
task/control timeout declarations, control/default task and step budgets,
capture interval, and each operation's explicit expect-after, timeout, interval
and postdelay source. Request response timeout and the Host's existing absolute
deadline are separate; Host remaining time is measured at the stated monotonic
observation time. Recording does not move any timer's start or polling boundary.

The first successful capture adds the same Frame producer's selected backend,
resolved ADB and target label and resolved MuMu installation root, ADB path,
capture DLL path and installation source. Ordinary Frame constructors leave the
selection unobserved. The first InputCommitted adds the successful input
backend's name and selected target label through the existing session and
critical-action return.
Configured values do not substitute for these actual observations. A bound
entry recovery records its own timing and package identity when used. The task
emits at most four configuration artifacts, each at most 1 MiB; encoding, size
and persistence failures propagate explicitly. No successful context is stored
in a separate cache. Close, failure cleanup, error escalation, lease/fencing
and preemption ordering retain their existing owners and boundaries.

Plain `actingledger --state-root <root> export` expands verified configuration
artifacts in its existing bounded event page. Rows include the source sequence,
artifact reference/hash and typed values, with request/task/run/frame/action
links checked against the ledger. Capture observations also require the prior
verified frame artifact; input observations require the actual InputCommitted.
The leaf reads through `artifact-store::read_projected_verified`; corrupt,
missing, pending-redaction or mismatched evidence fails visibly. Configuration
artifacts retain the existing Internal sensitivity and controlled artifact
references; shared projections retain their existing redaction rules. The
records have no credential, secret, token or salt fields.

Each physical `input.intent` includes optional typed `provenance` with
`input_action`, `source_step_action_id` and `before_frame_id`. The input action
uses the same persistence sanitization as the task effect declaration: Key and
Text values become `[redacted]`; coordinates, durations and the existing input
execution plan remain exact. The backend receives the original action. The
Host issues the physical action ID in the intent's event links before executing
the action, so provenance survives input failure or a later cleanup failure.

Contained Lab operations supply the FrameId from their verified before frame
to this same input context. They retain existing optional task/run links and
omit a task-step reference when none exists.

Contained task effect intents link their actual preceding frame and supply
their step identity to that physical intent. The first attempted capture after
a successful input links its requested/completed or failed events, and any
CaptureStore frame artifacts, to the returned physical action ID. A failed or
unperformed capture never supplies a successful PNG. These references reuse
existing events and IDs; they do not change input/capture counts, task/run
identity, cleanup, fencing or preemption.

`actingledger --state-root <path> export --task-evidence [--after N]
[--through N] [--limit N]` emits a structured read-only task evidence report.
It uses the existing event-page limit of 1024 and starts after sequence zero by
default. `page.events` preserves native step/index/operation declarations,
physical outcomes, terminal self-reported counts, and CaptureSummary pins and
completeness. `steps` and `inputs` add explicit ID relations with source
sequences, safe original input parameters, before/after FrameIds and verified
PNG references/hashes. Associations require matching request, correlation,
instance, lease, task and run identity and valid lifecycle order. Multiple
competing single-source records remain ambiguous; no nearest-event selection
fills an absent edge.

Since 0.12.206 a frame stored for a press on a window's live video is `linked` although it is
recorded behind the press's intent, and for every press of the same lease on that frame, which is
stored once: under the request of one of them, and again under a later one's when the first time
failed. It is told by its own records: written under the request of such a press, which is the one that
has a `live_view_press_mapped` record, while the lease of the press held the same instance. Any other
input has none, and a picture recorded behind its intent is no picture of it. On a bounded page that holds only its failure it is
`outside_window_or_missing`, for a later press may have stored it. The file's time
(`created_at_unix_ms`) is that of the press, or of the moment the picture after it was taken, never
the time the video's picture was made, which can be much older. When the intent names a frame of which
the ledger has neither a picture nor a failure, the Runtime was killed meanwhile: whether the picture
was stored is then not known. A press that has no picture after it says why in a record of its own
(`live_view_after_picture_absent`); `after_capture` is then `not_produced`, with that record as its
source, and no gap.

Relations outside a bounded page are `outside_window_or_missing`, and the
window remains incomplete without declaring those sources absent. Legacy
intents without provenance remain readable as `not_recorded`. Missing sources
in a complete window, identity conflicts, inconsistent links, a corrupt tail
or failed artifact verification are returned as structured gaps; the CLI prints
that partial report and exits nonzero. Pagination alone preserves a successful
exit and an incomplete window. Bare export and performance/stability modes
retain their behavior, including effective-configuration expansion. This mode
writes neither ledger state nor artifacts and does not infer successful input
or capture from the task terminal's outcome or step count.

Explicit operation `expect_after.timeout_ms` is a polling budget in
`1..=1800000` milliseconds. Package build, Runtime admission and Lab validation
share this bound. Omission retains the existing step-timeout fallback. The
Runtime control step timeout remains at most 60000 ms; the post-input delay remains at most
5000 ms. PERF-B1 ([resource-declarations.md](resource-declarations.md), "Capture cadence"): the
control capture interval and the postcondition interval (`expect_after.interval_ms`) are admitted
up to 1800000 ms, and a run refuses one above the configured ceiling
`execution.capture.max_interval_ms` (default 60000 ms) before its first capture.

After the declared input, postcondition polling only captures and recognizes.
Each iteration includes capture/recognition cost and a bounded interval. A
matching page may complete the local polling budget, but every poll is also
bounded by the original task deadline. The deadline is checked before and after
capture/recognition and immediately before input; sleeps are clipped to its
remaining time. Existing request/lease cancellation and fatal boundaries remain.
The wait does not reset those budgets or change retry, recovery, input, lease,
heartbeat or resource-close behavior.

Operation `0.9` declares its task budgets directly: optional `timeout_ms`
defaults to 60000 and accepts `1..=1800000`; optional `max_steps` retains the
existing 100-step default and 1000-step maximum. Its package control is
`Lab-1y.control.v2`. The task RPC response ceiling is 1800000 ms and the official
task-run client and scheduled procedure binding select that bounded ceiling. Resources explicitly choose a
long budget; all phases share the original monotonic task timer. An in-flight
capture/provider call retains its existing bounded completion and cancellation
checks; elapsed time never permits a further input.

An optional `phases` array defines 1–32 linear stages, for example:

```json
[
  {"id":"depart","operations":["open_panel"],"target_pages":["panel"]},
  {"id":"business","operations":["submit"],"target_pages":["result"]},
  {"id":"return","operations":["back_to_panel","back_home"],"target_pages":["home"]}
]
```

Each stage selects only its listed existing protected operations, in the task's
operation order. Its cursor advances only after a successful operation confirms
a declared stage target; observing the same page at stage entry does not advance
or finish the task. A run on a page that no operation of its stage leaves, and that
is no target and no error page, ends with `contained_task_state_invalid` naming
`state_problem` `no_move_from_page`, the page (`page_id`) and the stage (`phase_id`)
(Workflow #428 DIAG-SI, since 0.12.55; [v012-register.md](v012-register.md) §1.320).
The final stage targets equal the task targets. A phased
task declares its entry page and scheduling outcome; it uses `navigable_route`
with confirmation enabled and has no internal recovery or stability termination.
Static reachability follows `(phase, page, designated effect)` through finite
postconditions. The designated operation is nonretryable and cannot be reachable
again after its effect. The members of a designated effect set (Workflow #390
OUT-2, [resource-declarations.md](resource-declarations.md)) are nonretryable too;
a member may be reached again up to its cap, and where it may have reached its cap
the stage's next operation from the page is followed as well. So is the next
candidate after one that declares `when` or `on_guard_refused` (Workflow #390
EXEC-1, [resource-declarations.md](resource-declarations.md), "Task schema `0.9`
candidate operations"); a stage page left without a candidate after such
candidates only ends that path. A select step that declares `on_empty` (Workflow
#308 SEL-L4b, [selection-graph.md](selection-graph.md), "Ending empty") may end
the run mid-stage on its own page, so the check treats the state at that step as
a terminal as well: exactly one mapping with that state's effect condition lists
the step's page, and its key is the step's `on_empty` key; otherwise the task is
refused with `task_phases_outcome_incomplete`. The walk still goes on past the
step, because the select may also succeed. An `on_empty` step reachable under
both effect conditions would need two mappings with one key, which unique keys
forbid, so it is refused. Source parsing,
build and Runtime admission share this check; a refusal of the stage
declarations (`task_phases_invalid`) or of the walk (`task_phases_unreachable`)
names the refused member as `json_pointer` (`/phases/<index>…` or
`/entry_page`) and, where it concerns one, the page (`page_id`, without the
game prefix) and the operation (`pack_operation_id`; for the walk, the
operation that led to the page the stage cannot leave); the detail adds the
stage id, the rule and the start. The operation and control phase
declarations must match exactly. A mapping may also declare a `remedy` and a package
the capabilities it `provides` (Workflow #411 B15, [remedies.md](remedies.md)); the
static walk is unchanged by either.

Stage end pages and entry pages (Workflow #411 B5, B14, B20, B24). A stage may list
`end_pages`, 1–16 pages of the package, none of them a target page of the stage, `any`
or an error page (`task_phases_invalid` at the end page). A page an operation of the
stage confirms that is one of them ends the run Completed on that page: no further
operation runs, the stage does not complete, and the run's scheduling outcome is the
one mapping of that page under the run's effect condition. The static walk treats such
a state as a terminal that needs exactly one mapping for its effect condition and page
(`task_phases_outcome_incomplete` otherwise), and the path ends there. A stage entered
by advancing does not test its own end pages on the frame it advanced on, and no page
ends a run only because it is mapped: only a listed end page does. A stage may also
list `entry_pages`, 1–16 pages of the task's entry page set that start it where no
operation's `from` infers the stage; each must be a page of the task's entry that
starts that stage (`task_phases_invalid` otherwise; a single entry page starts the
first stage). A page of the entry page set that a stage lists in its `end_pages`
starts that stage and ends the run before any step: Completed on that page with 0
steps and no designated effect, which the host judges on the run's last recognition
(#411 A23); the walk checks its one mapping under `no_designated_effect`. A package
with end pages is no prerequisite or return-home layer
(`contained_task_prerequisite_incompatible`, `reason=phase_end_pages`). Both members
join `package` revision 6, which the B train's closing slice declares.

Per-run operation caps and keyed guard refusals (Workflow #411 B16 part 1, B22;
[resource-declarations.md](resource-declarations.md), "Per-run operation caps and keyed
guard refusals"). An operation may declare `max_runs` with `on_max_runs`: once a run
dispatched it that often, `next_candidate` passes it over like a capped member of a
designated effect set, and `{"outcome_key": K}` ends the run Completed on the current page
with K, recorded as `task.operation_capped`. A click's `on_guard_refused` may be keyed,
`{"outcome_key": K, "failed"?: <target>}`: a definite fail of the named target on the
step's first frame ends the step without an input and the run Completed there with K. A
select step's `on_empty`, a keyed `on_max_runs` and a keyed `on_guard_refused` follow one
keyed-terminal rule in this walk and in the page-graph coverage check: the operation's
state is a terminal that needs exactly one mapping with its effect condition listing the
page, and that mapping's key is K (`task_phases_outcome_incomplete` otherwise); the walk
goes on past the operation. An operation capped with `next_candidate` is followed like a
capped designated member; `max_runs` on a designated operation or a set member is refused
`task_phases_designated_effect_invalid`. A package with a keyed cap or a keyed guard refusal
is no prerequisite or return-home layer (`reason=max_runs_end`, `reason=guard_refused_end`).
The members join `package` revision 6.

Wait steps and wait pages (Workflow #411 B36, B19; [resource-declarations.md](resource-declarations.md),
"Wait steps and wait pages"). An operation of a task schema `0.9` page-graph task may be a wait
step, `wait: {"max_ms", "on_timeout"?}`, a fourth effect beside `click`, `application` and
`select`: it makes no input and waits on its `from` page for one of its destinations, up to
`max_ms` on the run's budget clock. A step's `expect_after` may declare a wait page,
`wait_page: {"page_id", "max_ms"}`, whose frames pause the confirmation clock. The static walk
takes a wait step as an edge from its `from` page to its destinations; its `on_timeout` is a
keyed end under the one keyed-terminal rule above whose mapping also declares `busy` (#411 B37;
`task_phases_outcome_incomplete` otherwise). Unlike the other keyed ends it keeps the package a
prerequisite or return-home layer: a return-home package waits in its activity page and ends
busy only when the activity outlasts `max_ms`. A `linear_steps` task refuses both
(`contained_task_linear_invalid`, `reason=wait`). The members join `package` revision 6.

Shared interrupt pages (Workflow #373 NAV-6). The game root of an installed
standard package may name shared interrupt pages (`interrupts.json`, see
[package-reference.md](package-reference.md), "Standard package root"). A run looks
at them only on a frame its own package did not accept: the verdict of its entry
check (the frame on which the entry's window ended unmatched), and each frame of a
wait that did not show what the package awaited (a page-graph frame no page of the
package matched; a linear step's entry, transition, arrival or retry-decision page;
a page-graph operation's destination). The hooked kernel loops are
`recognize_required_entry`, `recognize_linear_entry`, `await_linear_entry`,
`await_ordinary_home_entry` (entry verdicts) and `capture_until_page`,
`await_postcondition`, `linear_wait`, `linear_wait_set` (waits, per frame). The
initial frame of a page-graph application entry (`entry_page` `"any"` and a first
`from: "any"` application effect, as start-up and return-home packages declare) is
neither: in an ordinary run it is taken once, without a wait, and when it shows no page
of the package the application effect runs without offering the frame to the shared
interrupt pages (Workflow #411 A31). A `linear_steps` application entry, and a
page-graph one in a run the host starts itself, take no frame before the effect. An
interrupt page the running package declares itself is the package's own
(`package bundle` and `actinglab standard-pack check` warn of each such page, Workflow #411
B35: `package_bundle_interrupt_page_shadowed`). One
matched page is handled by its handler package as a layer of the run, and the wait
resumes with its budget paused for the handling; an entry check starts again.
Workflow #463 INT-1 (since 0.12.73; [v012-register.md](v012-register.md) §1.473): a matched page
whose entry names no handler (`handlers: []`, only beside `then: end_run`) is not handled: nothing
is pressed, no layer runs, nothing is counted and no `interrupt_handled` is recorded, and the run
ends on that frame with the code the entry's `result` gives (`environment_reset`:
`contained_task_environment_reset`, rerun only; `application_update_required`: that code;
`person_required` (#479 PERSON, 0.12.116): `contained_task_person_required`, the instance waiting
for a person's resume; none: `contained_task_interrupt_escalated`). A `linear_steps` step's closing decision recognises the
pages without handling them ([linear-steps.md](linear-steps.md), "A screen the package never
recorded"): where the one page it recognises on a frame is such an entry's, the Runtime answers
the kernel's question (`ContainedTaskRuntime::shared_interrupt_shown`) with that same end of the
run (`SharedInterruptShown::Ended`: the same code; for `application_update_required` the
instance's fact recorded first), and the kernel's `linear_closing_decision` ends the decision and
the run with it as it is, as an offer in a wait ends them, never as the verdict `interrupt_shown`
and never as `check_failed`; an error of that check stays `check_failed`, and a page whose entry
names a handler, or two pages at once, stay `interrupt_shown` (#463 U1). Such an entry acts for
the runs of every server ([package-reference.md](package-reference.md), "An entry without
handlers").
Without `interrupts.json` for the game nothing is read and nothing changes. A frame of
a wait on which none of these pages matches, on a run's way to the home page, goes on to
the file's `unknown_screen` where it is written
([contained-page-observation.md](contained-page-observation.md), "A screen no page is
recognised on").

Entry page sets (Workflow #373 NAV-3b). In operation `0.9` a page-graph task
(`navigable_route`, `in_page_guard`, `recognize_only`) may declare `entry_page` as
an array of 1–16 distinct pages instead of one page; `any` is never a member and
each member must resolve to exactly one page of the package. A `linear_steps` task
keeps one entry page, and `"any"` keeps its meaning (no entry check; never with
phases). A set is always checked before the run: one frame evaluates only the set's
pages; exactly one match starts the run, none goes to entry recovery, and more than
one fails with `contained_task_recognition_conflict` before any input. An entry
recovery package must end on a page of the set (the home entry's recovery package: a
package that declares a prerequisite package reaches its entry through that chain
instead, whose recheck alone decides; `contracts/linear-steps.md`, "Prerequisite
packages"); otherwise the run fails with
`contained_task_home_recovery_terminal_non_home` naming the set's pages (`page_ids`),
the page the recovery package ended on (`page_id`) and that package (`package_id`).
A return-home package that ended on a mapping it marks `busy` ends the run with
`contained_task_entry_busy` instead (#411 B37; `contracts/linear-steps.md`, "Ladder
and page-graph home entry"), and so does a request's own recovery package, whose
`scheduling_outcome` is judged as the return-home package's is (#433 RH-1).
A recovery package whose declared final pages hold no page of the set is refused
before it runs, with no input and no `EntryRecoveryPackageAdmitted`, as
`contained_task_home_recovery_terminal_outside_entry` with the same values (`page_id`
its declared final page when it declares one; Workflow #411 A16); the registry's
`linear_steps` return-home package is not compared.
The recheck accepts any page of the set. In a phased task each page of the set
starts the one stage that lists an operation whose `from` is that page or (Workflow
#411 B14) lists the page in its `entry_pages`; a stage that lists the page in its
`end_pages` (B20) is a start of its own, on which the run ends at once. The run
enters at the stage of the page it
matched; static reachability is checked from every such start. Workflow #428 NAV-L1
(since 0.12.55; [v012-register.md](v012-register.md) §1.319): so does a layer the
host runs for another package's entry (a prerequisite package, a navigation edge, a
shared interrupt's handler, a return-home or entry recovery package, a step of a
navigation recovery chain), when the first page it observes is a page of its set; a
layer whose first page is no page of its set starts at the first stage. Where that
stage has no operation from the page, the layer ends with `contained_task_state_invalid`,
`state_problem` `no_move_from_page`, `page_id` and `phase_id`, which its
`entry_recovery_failed` record, its gate's fail-closed record and the run's terminal carry
(Workflow #428 DIAG-SI, since 0.12.55). Which first
page a layer accepts and how long it waits for it are unchanged. A single entry page
still starts the first stage. Admission refuses a set with
`contained_task_entry_pages_invalid` and its `entry_problem` (`empty`, `too_many`,
`duplicate`, `any_in_set`, `unresolved`, `phase_start_missing`,
`phase_start_ambiguous`); for a stage start (`phase_start_missing`,
`phase_start_ambiguous`) the refusal also names the entry page (`page_id`). The
`EntryRecognition` record carries `required_pages`
and, when one matched, `matched_page`.

Phases retain one Task/Run/lease, cumulative steps and the original deadline.
Existing StepStarted/StepFinished ledger facts carry optional `phase` evidence
(`index`, `id`, `completed`); a completed StepFinished is committed before the
cursor advances. Ledger failure remains fatal. Cancellation/failure preserves
the actual effect and does not restart a phase or submit another task. Ordinary
declarations without phases retain their page-driven semantics. Consumers that
cannot interpret 0.9/control.v2 reject them explicitly; Lab deep validation uses
Runtime admission for this contract.

A `Lab-1y.control.v2` control may instead declare `execution_mode` `linear_steps`
([Linear steps](linear-steps.md)): the task's operations form one chain from its
entry page to its target page, run step by step without phases, without page-graph
operation selection and without global page recognition. Each wait evaluates only
the page it waits for; an operation may declare a `transition` (a recognizable
intermediate page or a time window), and an operation after the first may be
`optional` (Workflow #339): its page may not appear, and the run then skips it, with
a settle that watches the next page for a late one. The run writes only existing
ledger records; builds without the mode refuse such packages before
`PackageAdmitted`, and builds without optional steps refuse an `optional` field.
A Lab recording generates such packages ([Lab recording](lab-recording.md)); a
scheduled linear task's failure is rerun at once, the same problem again pauses it,
and a package update lifts the pause ([Policy suspension](policy-suspension.md)).

The Rust mainline contract crate lives in:

- `crates/actingcommand-contract`

The Rust device-layer crate lives in:

- `crates/device`

The Rust scheduling policy contract lives in:

- `crates/policy`

The sole mutable-state owner and executable SQLite schema live in:

- `crates/runtime-state`

Runtime reports, ledgers, mutable state, and release pointers live under the Runtime state root;
they are never written into resource repositories. Release sets pair Runtime, UI, and external
resource versions as immutable generations before one atomic pointer transition.
A `release_id` is the SHA-256 of the frozen release-set v2 identity encoding, computed the same
way on write and on read (Workflow #191 B1-S1): an additive field never changes a stored id, and
a field that must join the identity needs a new release-set schema version.

Runtime-domain crates (`crates/*`, `providers/*`) do not write to stderr: diagnostics go to the
ledger as facts and artifacts, and failures return as explicit error values. The process shells
under `apps/*` are the only exception; they may print a FATAL or usage line before a non-zero
exit. The architecture guard `runtime_domain_never_writes_stderr` enforces this with an explicit
allow-list that a new site must join in the same change that introduces it.

## Historical Go boundary

The historical Go interfaces were moved to:

- https://github.com/HS7097/ActingCommand-Legacy-Runtime

The UI must use the runtime API and must not own the runtime lifecycle. The execution layer must return structured observations and image references, not raw frame buffers.

Provider construction and read-only checker semantics are defined in
[Provider startup facts](provider-startup.md).

Status provenance and monitor recovery are defined in
[Runtime state observations](runtime-state-observation.md).

// SPDX-License-Identifier: AGPL-3.0-only

use super::*;
use crate::ipc::{DEFAULT_RUNTIME_MAX_FRAME_BYTES, FrameRead, read_frame, write_frame};
use crate::monitor::MONITOR_FILE_NAME;
use crate::time::unix_ms_now;
use actingcommand_artifact_store::{ArtifactStore, read_projected_verified};
use actingcommand_contract::ArtifactProducer;
use actingcommand_contract::{
    ApplicationLifecycleAction, ApprovalDecisionRecord, ApprovalDisposition, ApprovalTarget,
    ArtifactKind, AuthoritativeSchedulingOutcome, CapturePayload, CaptureSequenceSpec,
    CatalogDeclarationPatch, CatalogPayload, CatalogProposal, ClientActionKind, ClientActionRecord,
    ClientActionValue, ContainedTaskRecoveryBinding, ContainedTaskRequest, CorrelationId,
    EffectDisposition, EventActor, EventPayload, EventQuery, EventSeverity, EventSource, EventType,
    FactContent, FactRecord, FactScope, FactTtlPolicy, FactTtlSource,
    FactValue as ContractFactValue, INPUT_EXECUTION_PLAN_PROFILE_MAA_2_0,
    INPUT_EXECUTION_PLAN_VERSION, IdentifierIssuer, InputAction, InputExecutionPlanEvent,
    InputPayload, InputSamplingAlgorithm, InstanceFactContext, InstanceId, IssuedCorrelationId,
    LeaseId, LeasePriority, LeaseQueuePolicy, LeaseQueueStatus, LeaseToken,
    MAX_RUNTIME_PLANNING_DOCUMENT_BYTES, MonitorDiagnosis, MonitorDisposition, MonitorObservation,
    MonitorPayload, MonitorRecoveryCoordinationReason, MonitorRecoveryKind, OriginModule,
    PerformanceControlLevel, PerformanceMonitorHealth, PinnedFrameReason, PolicyExecutionOutcome,
    PolicyFailureClass, PolicyFailureDisposition, PolicyPayload, PolicyPlanningSignalEventData,
    PolicyPlanningSignalKind, ProjectDecisionPageRequest, ProjectDecisionState,
    ProjectInterfaceRequest, ProjectLedgerSnapshot, ProjectedArtifactReference, ProjectedEvent,
    ProjectionPayload, ProjectionProfile, ProposalClass, ProposalDisposition, ProposalDocument,
    ProposalKind, ProposalPatchOperation, PublicEventPayload, RUNTIME_INFO_FILE, ReleasePayload,
    ReleaseResourceVersion, ReleaseTransitionKind, ResourceAuthoringEvent, ResourceAuthoringPhase,
    RunId, RuntimeCaptureBackend, RuntimeErrorCode, RuntimeEventQueryCursor,
    RuntimeEventQueryPageRequest, RuntimeForwardProjectionRequest, RuntimeMonitorPolicy,
    RuntimeOperation, RuntimePlanningDocument, RuntimePlanningDocumentKind, RuntimeReceipt,
    RuntimeReceiptState, RuntimeReleaseSet, RuntimeRequest, RuntimeResult,
    RuntimeStrategicReportRequest, SchedulingDisposition, SchedulingEffectEvidence,
    SchedulingOutcomeDeclaration, SchedulingOutcomeIdentity, Sensitivity, StatePayload,
    StateRecoveryAction, StateValidationResult, TaskEntryRecognitionPhase,
    TaskEntryTargetDisposition, TaskId, TaskOutcome, TaskPayload, TaskSemanticFact,
    TaskTemplateInstantiation, TerminalEvent,
};
use actingcommand_device::{
    CaptureBackend, CaptureBackendName, DeviceError, DeviceErrorCategory, DeviceErrorSensitivity,
    DeviceResult, Frame, InputBackend, PixelFormat, PreparedSegmentedSwipePlan,
    SegmentedSwipeEvent,
};
use actingcommand_execution_kernel::{
    ContainedTaskRunError, ContainedTaskRuntime, ContainedTaskTrace, ExecutionBackendProvenance,
    ExecutionKernel, InputFrameContext, ObservedFrame, PreparedContainedTask,
};
use actingcommand_ledger::{GlobalLedger, PersistedEvent};
use actingcommand_policy::{
    ActivityDocument, CatalogDocumentSource, CatalogSources, CohortBudgets, Comparison,
    DecisionReasonChain, DispatchIntent, EvaluationFacts, EvaluationResources, EvaluationTime,
    FactValue, ForwardProjectionConfig, HostResourceSnapshot, InstanceSnapshot, LoadProfile,
    MaintenanceDisposition, MaintenanceTrendPolicy, MetricRef, ObservedFact, ObservedOutcome,
    OutlierMetric, OutlierPolicy, PoolValueSnapshot, PredicateSpec, ScopeSelector, StrategicBand,
    StrategicEvidencePointer, StrategicGoal, StrategicInstanceAssessment, StrategicReport,
    StrategicTemplate, TasksDocument, compile_catalog,
};
use actingcommand_recognition_pack::{
    NnProviderRequest, NnProviderResult, OcrProviderRequest, OcrProviderResult, VisionProvider,
    VisionProviderError, VisionProviderErrorCode,
};
use actingcommand_runtime_state::{
    RUNTIME_STATE_DATABASE_FILE, ReleaseArtifactSources, RuntimeStateStore,
};
use actingcommand_scheduler::{
    ConnectionId, DEFAULT_LEASE_TTL_MS, DEFAULT_MAX_CLIENT_HEARTBEAT_INTERVAL_MS, SchedulerConfig,
};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::fs::{self, OpenOptions};
use std::io::{Cursor, Write};
use std::net::TcpStream;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Barrier, mpsc};
use std::thread;
use std::time::{Duration, Instant};
use tempfile::TempDir;
use zip::{ZipWriter, write::FileOptions};

// Workflow #381 B (HOST-I1): the scripted emulator controller shared with execution-kernel and
// actingctl's gate binary.
#[allow(dead_code)]
#[path = "../../../tests/support/emulator_controller.rs"]
mod emulator_controller;

// Shared fixture fragments retain one private test scope.
include!("tests/support/backend.rs");
include!("tests/support/startup.rs");
include!("tests/support/mapped_runs.rs");
include!("tests/support/packages.rs");
include!("tests/support/planning.rs");
include!("tests/support/policy.rs");
include!("tests/support/runtime.rs");
include!("tests/support/vision.rs");

mod approvals;
mod capture_failure;
mod capture_floor;
mod capture_sequence;
mod client_events;
mod clock_slot_report;
mod contained_tasks;
mod crash_recovery;
mod detection;
mod facts;
mod forward_projection;
// #411 A52 (FLK-07's cause; host keys 171, 172), register §1.175: a close lease the instance's
// queue refuses fails only the capture's work; since Workflow #456 (register §1.364) a close
// under a lapsed lease fences only its instance.
mod gate_411_a52;
// Workflow #411 A3 (R-1, v0.12.1): a routine entry the pause gate holds does not refuse a
// shutdown.
mod gate_0121_a3;
// #411 A7 (v0.12.1), register §1.98: a failed capture open in a preparation reaches the ladder.
mod gate_0121_a7;
// #411 A7 task path (v0.12.2, host key 108), register §1.106: a contained task's capture failure
// on one instance fails only that run and goes to the ladder; the Runtime goes on.
mod gate_0122_a7t;
// #385 P-k1b (v0.12.x, host key 110), register §1.107: the host hands each step its instance's
// pacing factor, keeps its own deadline on the wall clock and settles on budget time.
mod gate_0122_pk1b;
// A scheduled success its settlement rewrites as over its runtime budget leaves its pair no
// outcome while the Runtime runs, as a restart does, so the next policy cycle is not fatal.
mod gate_budget_rewrite;
// LAT-A: a completed run is confirmed from the ledger once, with its outcome; no projection reads
// the ledger for it again until the pair's run or its outcome in memory changes, or a restart.
mod gate_lat_a;
// ACT-1, ACT-2 (Workflow #407, register §1.250): the settled path and the gap a step is handed.
mod gate_act1;
// LOAD-3 (Workflow #407, register §1.260): a run's loading page rows under
// `execution.loading.mode` `on`.
mod gate_load3;
// #402 HS-1 (register §1.267): the backends each kind of device has, as the host fills them into
// the configuration's check.
mod gate_hs1;
// #402 HS-2 (register §1.270): an instance's touch and capture backends switched while the
// Runtime runs, and restored at start.
mod gate_hs2;
// #402 HS-5c (register §1.278): a backend switch passes a fence its instance's own backend open
// caused, and the candidate's passing self-check lifts it.
mod gate_hs5c;
// #402 HS-3 (register §1.271): a paired Nemu open without `nemu_app_index` resolves it from
// MuMuManager's read of the application's state (a fake read), named when it cannot.
mod gate_hs3;
// #402 HS-5b (register §1.277): a Nemu-touch instance whose application does not run behaves as
// an adb-touch one (the paired open, its index read and the host's flows, on a fake device).
mod gate_hs5;
// #407 PF-2 (0.12.37), register §1.252: `RecognitionStarted`'s two commits are observed stage by
// stage.
mod gate_407_pf2;
// #411 A15 (v0.12.1-rc.2, host key 106): an unconfirmed step's terminal and receipt name the
// page of its last frame and that frame.
mod gate_rc2_a15;
// #411 A22 (v0.12.3, host key 117), register §1.124: a direct run refuses a recovery binding that
// no path of it can use.
mod gate_411_a22;
// #411 A36b (0.12.x): a run whose diagnostic stream's seal finds its staged bytes changed fails
// only itself; the host keeps serving.
mod gate_411_a36b;
// #411 A36c (0.12.9): a PP-OCR diagnostic archive whose seal finds its staged report changed
// fails only the work that owns it, which records its terminal; the host keeps serving.
mod gate_411_a36c;
// #411 A44 writer (host key 174), register §1.173: the stored `task.recognition_completed` carries
// each candidate page's best score and verdict (ledger revision 4 row LR-8).
mod gate_411_a44;
// Workflow #308 SEL-L3b, register §1.58: the drag with a pause and a brake through the host.
mod gate_308_l3b;
// Workflow #308 SEL-L4b, gate key host 77: a scan select ends its run on_empty through the host.
mod gate_308_l4b;
// Workflow #428 S168-4: a list reading published whole through the host, the named tests' host
// halves.
mod gate_336_pkgs2;
mod gate_428_s168_4;
// Workflow #428 S168-LB1a: lists of up to 1024 rows, the scheduler's projection without lists and
// long record lists, the instance fact read by key prefix, and the revisions.
mod gate_428_s168_lb1a;
// Workflow #428 S168-LK (register §1.500): a step plan's list is published and refused as a page
// graph's.
mod gate_428_s168_lk;
// Workflow #450 FL-2: a field list's list is published, kept, refused and read through the host
// as a `read_list` step's.
mod gate_450_fl2;
// Workflow #428 DIAG-SI (register §1.320): a layer's `contained_task_state_invalid` names what was
// invalid in its gate's records and the run's terminal.
mod gate_428_diag_si;
// Workflow #336 PKG-S3: bindings without a package digest, failure identity v2 and the lift of
// a pause by a package's content hash.
mod gate_336_pkgs3;
// Workflow #336 PKG-S4: a configured prerequisite package is the package its `package_id` names.
mod gate_336_pkgs4;
mod gate_369s5;
// Workflow #369 S6c: the configured emulator start at daemon start, one claim per instance.
mod gate_369_s6c;
// Workflow #369 S6c review low (b): a failed resume or self-check preparation with no ladder
// releases the queued startup claim.
mod gate_369_s6clow;
// emu-watch (Alice's ruling 35): a pause never holds the emulator start; the Runtime polls its
// emulators and starts a configured one it finds stopped, within a bound.
mod gate_372k2;
mod gate_emu_watch;
// EMU-BIND (0.12.28): the watch recognizes a running emulator whose endpoint the Runtime holds
// pending or bound to another port, and binds it without starting anything.
mod gate_emu_bind;
// Since 0.12.205: a launch that passed the vendor tool's own bound and came up, whose status then denies
// Android for good: ADB decides, once the emulator is known by its name.
mod gate_emu_start_timeout;
// WATCH-P (0.12.32, Alice's ruling 112): the watch neither restarts nor recognizes an instance its
// own scheduling pause holds, in any stage.
mod gate_watch_p;
// PAUSE-AUTO (0.12.34, Alice's ruling 117 A): neither the daemon start's configured emulator start
// nor IDLE-1's wake starts an instance its own scheduling pause holds, also on the start's key.
mod gate_pause_auto;
// #480 PG-1 (0.12.72; register §1.468): the global pause holds every automatic emulator start, and
// an instance pause stands while an automatic start holds its instance.
mod gate_480_pg1;
// #480 PG-2b (0.12.73; register §1.471): a recovery rung starts nothing after a pause, an instance
// pause's hand-back waits for the Runtime's own ladder, and its close lease passes what the pause
// itself holds back.
mod gate_480_pg2b;
// #480 PG-2c (0.12.73; register §1.472): a person's pause stands (`stand`), a tool's hold is quiet
// or nothing (`quiet_or_lift`); the receipt says what is in the way; the commit mark.
mod gate_480_pg2c;
// #480 PG-2d (0.12.74; register §1.481): a pause's life in the ledger, one record per moment; a
// continuation's panic is latched where it runs.
mod gate_480_pg2d;
// #480 PG-2e (0.12.75; register §1.485): the status answers an instance pause's mode and what its
// own latest check found in its way, running no check; the continuation's records are decided
// under the persist gate.
mod gate_480_pg2e;
// HOLD-WAIT (`runtime-client` 24): a tool's hold asks no run to stop; it waits for the run in flight
// and, when the run outlasts its time, fails and is lifted while the run goes on.
mod gate_hold_wait;
// Workflow #429 R-3 (register §1.272): `start_emulator` set while the Runtime runs, on a
// discovery-bound instance, and read in effect by every automatic emulator start.
mod gate_r3;
// IDLE-1 (Alice's ruling 41): the idle planner on a manual clock.
mod gate_idle1;
// IDLE-1 (#419): a failed idle stop is contained to its instance and the Runtime goes on.
mod gate_idle1_host;
// #405 IDLE-1P: the closed instances and their wakes survive a restart, and a reading alone never
// wakes a closed game.
mod gate_idle1p;
// IDLE-WG (0.12.27): an idle instance is woken only for a task that could be dispatched now.
mod gate_idle_wg;
// IDLE-2 (0.12.54): `idle.action` `auto`, the tier by the gap, in the planner.
mod gate_idle2_auto;
// IDLE-2 (0.12.54): `auto` through the host: the rest, its failure, no declared package, a
// restart.
mod gate_idle2_auto_host;
// IDLE-3 (#447): an idle action is decided only on a plan that counts the end of the instance's
// last run, and the plan is read again on the action's key.
mod gate_idle3;
// IDLE-3 (#447) on a real policy host: whether the latest plan counts the end of every run the
// policy dispatched on the instance, across a chain's dispatches and evaluated cycles.
mod gate_idle3_host;
// #484 IDLE-W2 (0.12.75; register §1.488): an idle wake only for a task that can be dispatched
// now, also while a pause or a held key hides the later gates that hold it back.
mod gate_484_idle_w2;
// #486 ASLEEP-1 (0.12.77; register §1.497): an instance whose emulator the idle action stopped is
// asleep, not unavailable; it is woken only for a task that would be dispatched, and a wake that
// started the emulator must be answered by a scheduled run admitted on the instance before the
// emulator is stopped again.
mod gate_486_asleep;
// #455 P2 (0.12.79; register §1.505): the host computes the reading of a pool read from rows of a
// list before each evaluation and gives it to the evaluator.
mod gate_455_p2;
// Workflow #503 LIST-A (0.12.90; register §1.533): a pool read from rows of a list that holds the
// wanted keys only counts a wanted key the list does not hold 0.
mod gate_503_list_a;
// Workflow #503 LIST-B (0.12.93; register §1.536): a pool read from the rows of a list of cards
// identified by pictures sums the rows the list holds and counts the keys no card showed 0.
mod gate_503_list_b;
// #477 CV-2 (0.12.80; register §1.508): the scheduler workbench composes a game root whose
// `schedule.json` names `catalog_business` with its `pack-catalog.json`, watches that file, and
// keeps the game's last good rules when it is refused or gone.
mod gate_477_cv2;
// #477 LF-1 (0.12.80; register §1.509): after a run handed a `run_cap` its pool is unknown to the
// evaluation until it is read after that run's end, through the host and across a restart.
mod gate_477_lf1;
// #500 SV-2 (0.12.81; register §1.511): a rule's values for its package's variables reach its
// dispatch's run, a value set on the application holds back the rules that carry another, and the
// goal page names the set value or leaves the choice to the rules.
mod gate_500_sv2;
// #455 TK-1 (0.12.89; register §1.532): a package variable only a rule gives: no stored value is
// read for it, a rule without it is held back, a run without it is refused.
mod gate_455_tk1;
// #455 RR1 (0.12.92; register §1.535): the workbench reads a root's `goal-tables.json` once per
// content, a refused one applies no records entry and the root runs, and the goal page lists no
// records entry.
mod gate_455_rr1;
// #455 RR2 (0.12.94; register §1.537): a records entry's records are stored in the instance fact
// `session.goal_records`, which only the goal edit writes and a fact reader reads back, under the
// page's one version; nothing is computed from them.
mod gate_455_rr2;
// #455 RR3 (0.12.95; register §1.538): what the stored records still need is computed before every
// evaluation, stacked on the stored goals in memory, and part of the decision and the instance view.
mod gate_455_rr3;
// #503 SD-1 (0.12.83; register §1.525): a shutdown request that finds only lifecycle work in flight
// opens a settling window and is answered `runtime_shutdown_settling` with `retry_after_ms`;
// every other refusal is answered at once and opens none.
mod gate_503_sd1;
// An accepted shutdown request is one report line, `runtime_shutdown_accepted`: who asked and
// when, in closed words, after the request's record; a refused one makes none.
mod gate_sd_line;
// #503 CYC-1 (0.12.84; register §1.526): every stretch of a policy cycle is timed, and the
// detection preview asks the store nothing the host already knows the answer to.
mod gate_503_cyc1;
// #503 CYC-2 (0.12.85; register §1.528): the evaluation's setup is timed call by call, the remedy
// journal reads a run's generation once, and a record of the performance thread that changes no
// input of the evaluation wakes no cycle.
mod gate_503_cyc2;
// #503 CYC-3 (0.12.86; register §1.529): the admission record carries the end of the activity
// window its run was admitted in, so the remedy journal reads no catalog generation for it after a
// start; a run admitted before is read once, as in CYC-2.
mod gate_503_cyc3;
// LATENCY-B: a catalog's outcome keys are read out of it once, and a cycle asks the store nothing
// about a clock-slot record the last cycle found or wrote; one not found is asked about each time.
mod gate_latency_b;
// #503 GOAL-1 (0.12.88; register §1.531): on a game with two instances a goal names its pool as
// the game root's files write it, and no value of a request stops the Runtime.
mod gate_503_goal1;
// #503 ISO-A (0.12.102; register §1.554): an instance worker contains its payloads' failures and
// panics against their instance, and the Runtime's own availability record of an instance is never
// refused as not newer.
mod gate_503_iso_a;

// #503 MEM (0.12.102; register §1.556): an automatic emulator start waits for commit headroom and
// keeps a distance from the previous Start; a person's control and a stop are never held.
mod gate_503_mem;
// #503 MEM-3 (0.12.108; register §1.573): the ladder's emulator-restart rung asks the start gate;
// held after its Stop the instance sleeps until its idle wake, held before it the rung is skipped.
mod gate_503_mem3;
// #503 MEM-4 (0.12.120): the start gate's reserve adds a share for each emulator of another
// instance than the asker's whose Start returned within the ramp and that no Stop has returned
// stopped since.
mod gate_503_mem4;
// #503 MEM-5 (0.12.191): an automatic emulator start also waits, at most so long, for physical
// memory; the ladder's rung and a person's control are never held for it.
mod gate_503_mem5;
// #503 EMU-UNSTOP (0.12.128): a restart whose old emulator still runs at its bound ends the
// instance's one own emulator process and launches once the status reads stopped; every Stop
// reads the instance's processes first.
mod gate_503_emu_unstop;
// EMU-HANG (0.12.139; the coordinator's rulings of 12-06): an idle Stop that cannot stop its
// emulator ends the instance's own emulator process as a restart does, a failed one holds the
// idle actions back, and the fenced ladder's emulator restart counts the commit its own Stop frees.
mod gate_emu_hang;
// #513 B1-0 (0.12.130): two starts of one state root with one configuration leave the same
// instance state summary, the instance table's records included.
mod gate_513_b1_0;
// #513 B1-1a (0.12.131): the dry run of `ApplyInstanceChange` answers the one instance's change or
// refuses, and records and changes nothing.
mod gate_513_b1_1a;
// #513 B1-1b (0.12.132): the apply of `ApplyInstanceChange` adds one instance without a restart,
// paused by its first-start rule, and a restart of the applied file leaves the same state.
mod gate_513_b1_1b;
// #513 hot 2 (0.12.197): the capacity thresholds, the sampling period and the frame classes' dedup
// switches change without a restart: every admission after the answer is decided by the new
// thresholds, and no sample is stale or fresh by a period it was not taken in.
mod gate_513_hot2;
// The closed disk capacity gate (0.12.198): a due task waits with its reason and no dispatch intent,
// no round writes a record, and the sample that opens the gate wakes the round that dispatches it.
mod gate_capacity_closed;
// #285 S12 (since 0.12.205): how much is stored and how long the disk lasts, the two lines the Runtime
// warns at, once a day and over a restart, and the wake they make.
mod gate_285_s12;
// #503 MEM-R (0.12.105; register §1.561): below the start gate's reserve, the Runtime stops an
// emulator that runs nothing, one at a time, by the idle plan's stop, and says so.
mod gate_503_memr;
// #503 NOISE-A (0.12.102; register §1.552): an application step's completion, which has no intent,
// writes no degraded or recovered monitor record.
mod gate_503_noise_a;
// #503 PERF-GATE (0.12.133; the coordinator's rulings of 12-05): a key held at the start gate keeps
// the level up only beside a recent pipeline sample, and never past a fresh sample without a score.
mod gate_503_perf_gate;
// PERF-TICK-ORDER (the coordinator's ruling): a performance tick whose clock was read before
// another thread's record was taken in ends no Runtime; it takes the record's time.
mod gate_perf_tick_order;
// #503 SPC-1 (0.12.106; register §1.567): the scheduler workbench records a rule whose outcome a
// member names by a key its package does not declare once per rule, and activates as without it.
mod gate_503_spc1;
// STOP-LINT (0.12.168): the scheduler workbench records a rule bounded by nothing of its own that
// does not stop on an end of its package on which a run did nothing once per rule and end, and
// activates as without it.
mod gate_end_not_stopped;
// TIME-LINT and PROFILE-LINT (0.12.181): the scheduler workbench records a rule whose trigger waits
// on a clock that fixes a time no reset gives once per rule, and a server of the rules without an
// activity profile once per server, and activates as without them.
mod gate_time_lint;
// #503 PLACE-R (0.12.107; register §1.569): a placement that changes a package and not the
// catalogue is read at the workbench's next check: the remedy table and the recognition
// maintenance packages' marks are read again.
mod gate_503_placer;
// #503 OPEN-CAUSE (0.12.110): a paired open that fails before the session's own report names the
// step that failed and how long it took.
mod gate_503_open_cause;
// #503 NEMU-VER (0.12.123): a paired open reads the Nemu input's `MuMuManager version` once per
// binding, and reads it again, three reads in all, when its answer cannot be used.
mod gate_503_nemu_ver;
// #503 REFRESH-MISS (0.12.136): a key a successful reading left unknown waits longer after each
// such run before the reading is requested for it again; a check that finds the package files
// changed starts the count again.
mod gate_503_refresh_miss;

// #503 PACE (0.12.100; register §1.545): a pair whose scheduled runs keep failing waits a growing
// interval between its dispatches from its second failure in a row on, and is set aside for its
// window when it keeps failing while its instance lets other runs succeed.
mod gate_503_pace;

// #477 CK-2 (0.12.81; register §1.516): the task snapshot names the dispatch that served a clock
// occurrence when the latest one never ran or its failure paused the pair.
mod gate_477_ck2;
// #455 B3-P (0.12.82; register §1.522): the goal page sets a goal by `{at_least}` alone on a pool
// that writes `target_defaults` instead of a valuation.
mod gate_455_b3p;
// #455 SL1 (0.12.97; register §1.540): the goal page offers no goal by `{at_least}` on a pool whose
// spending a line governs, and refuses one by its pool id as on any pool without a valuation.
mod gate_455_sl1;
// #455 RR3c (0.12.98; register §1.543): a run told enough turns to close a goal's gap leaves the
// pool it produced unread, the needs' holding of it included, until a reading after its end; a
// start rebuilds the same from the ledger.
mod gate_455_rr3c;
// #455 RR4a (0.12.100; register §1.546): a tables file that writes the names a person reads gives
// the needs of the same file without them, its sha256 aside.
mod gate_455_rr4a;
// #455 RR3d (0.12.101; register §1.548): the host notes every admitted dispatch in the order of
// their admission, a run that failed at its entry passed over, so the production told under a
// pool's gap adds up since its reading; a start rebuilds the same from the ledger.
mod gate_455_rr3d;

// #455 RR3e (0.12.104; register §1.560): a list a scheduled run published is bound to the run's
// task beside its reading, from the host's note in memory; a start forgets the note.
mod gate_455_rr3e;

// #455 SL2 (0.12.101; register §1.547): the goal page sets a pool's line by `{at_least}` alone on
// a pool that writes `spend_line` and shows it as any goal; an older page refuses it and clears it.
mod gate_455_sl2;

// #503 WAKE (0.12.101; register §1.549): an asleep instance is not woken for a consumer below its
// pool's trigger line before the line; the idle plan keeps that release, and three answers only a
// change lets through are held.
mod gate_503_wake;

// #503 IDLE-AWAKE (0.12.113): an instance asleep after `stop_emulator` whose stopped emulator runs
// again (a person's start through the Runtime) is awake: its wake queues no startup package.
mod gate_503_idle_awake;

// #455 RR4b-1 (0.12.104; register §1.557): the goal page's records with their positions, a table's
// options and a ladder's positions, read in pages from the walk the needs take.
mod gate_455_rr4b1;

// #455 MAKE (0.12.104; register §1.558): the pool of an item with a recipe asks the part its items
// in hand make now, as the needs take it apart, and nothing else changes.
mod gate_455_make;

// #455 SL3 (0.12.104; register §1.559): a line stored through the stored document presses its
// pool's spender until a higher reading, and an instance that can sleep is not woken for a pressed
// spender.
mod gate_455_sl3;

// #503 FACT-P (0.12.105; register §1.563): an instance's facts read in pages, a subscription batch
// cut by its bytes, and a read past the frame refused with its code instead of a dropped
// connection.
mod gate_503_factp;
// FACT-PREFIX (`runtime-client` 27): the Runtime's own facts read by key prefixes, kept under the
// write gate before the frame is measured, with the whole read's header and settings' version.
mod gate_fact_prefix;
// Workflow #515 INSTANCE-FACTS: each instance's parameter rows are a fact of their own, the old one
// fact recorded empty at the first start; an instruction records only the facts it changes; a
// record list past its bound is refused naming the record and its rows.
mod gate_515_instance_facts;
// Workflow #515 CONFIG-PREFLIGHT: every record a change of the configuration writes is checked
// before the first is written: an instruction past `host.config_overrides`' bound is refused and
// records nothing; a dry run whose records a start could not write is refused.
mod gate_515_preflight;

// #506 S3 (0.12.106; register §1.565): a run reads its dispatch's `spend_bounded` as the boolean
// fact `session.dispatch.schedule.spend_bounded`; a task that does not opt in has none.
mod gate_506_s3;
// SS-2d (0.12.35, register §1.235): a decision within its rounding error is neither due nor a
// wake of the idle plan.
mod gate_ss2d;
// Workflow #372 K4: the occurrences lost to a `missed` grace or to a later occurrence.
mod gate_372k4;
// Workflow #438 HELD-1 (register §1.322, §1.327): a task held too long leaves one record, and its
// end one more; the start ends the holds left open; `actingd suspended` lists them.
mod gate_438_held;
// Workflow #437 MAPP-1c (0.12.60; register §1.350): a member's keyless session closed before
// another member's lease begins, whatever waits in the queue and in the takeover cooldown, and
// the lock walk's pins.
mod gate_mapp1c;
// Workflow #437 MAPP-1d (0.12.60; register §1.359): a member's monitor probe made only on a free
// device and its session closed before it lets the device go, a lapsed run lease of a member
// handed on only after the member's session is closed, and each queued claim judged by its own
// member's gate.
mod gate_mapp1d;
// Workflows #456 and #458 (0.12.60; register §1.364): a close of one instance's session refused
// before it began, at a lease's expiry or after a keyless observation's capture failure, fences
// that instance only; the Runtime runs on. Workflow #461 (0.12.66; register §1.431): so at a
// client's disconnect and after a failed input, whose lease lapsed before the sweep met it.
// Workflow #475 (0.12.67; register §1.432): so at five more closes under a lapsed key.
mod gate_458_close_isolates;
// Workflow #437 G1 (0.12.67; register §1.433): an unconfirmed close of one member holds the
// device for it until its fence is lifted, and a member's own performance wait leaves the
// device's queue to the other members.
mod gate_437_g1;
// RESUME-DEFER (0.12.164): a member of a device group of several resumed while another member
// holds the device has its pause lifted and its reconnect made by a claim of the Runtime's own once
// the device is free, before its startup package and any other lease of it; a fenced member and an
// instance alone on its device are refused as before.
mod gate_resume_defer;
// PAUSE-EXPIRY: a tool's instance hold with a deadline is lifted by the lease sweep at it and its
// instance reconnected; a start drops one whose deadline came; a person's pause displaces it and a
// tool's is refused; one instance's failed lift stops nothing, nor does a hold whose pause two
// other ends followed.
mod gate_pause_expiry;
// Workflow #437 AG-1 (0.12.135; the coordinator's rulings of 12-05): the members of one device group
// bound to one Android device share one device-state read and its holds, one reconnect per link
// drop, and see each other's application in front as their own.
mod gate_437_ag1;
// Workflow #437 GROUP-PROBE (0.12.136; the coordinator's rulings of 12-05): the probe of a member
// of a device group of several that its self-check made unavailable counts only that member's own
// claims: another member's trip neither puts it off nor starts its interval again.
mod gate_437_group_probe;
// Workflow #437 LADDER-FRONT (0.12.205): on a member of a device group of several the recovery
// ladder's return-home package runs only with the member's own application in front; otherwise the
// rung is skipped and the application restart, which switches, recovers the member.
mod gate_ladder_front;
// Workflow #463 U1 (0.12.60; register §1.372): a linear step on a screen its package never
// recorded ends with its own code, names its frame and pauses only its own pair, at once.
mod gate_463_u1;
// Workflow #463 U1b (0.12.63; register §1.389): the unrecorded-screen code only during a pair's
// break-in of its package's content; after it `page_confirmation_failed`, its frame still named.
mod gate_463_u1b;
// Workflow #469 K1 (0.12.62; register §1.395): the word a linear step's end carries reaches the
// policy record and leaves the failure identity and the streak as they are.
mod gate_469_k1;
// Workflow #463 K1 (0.12.61; register §1.374): a linear select step that ends empty gets its
// `on_empty` key from the host's scheduling disposition.
mod gate_463_k1;
// Workflow #463 K2 (0.12.61; register §1.380): a linear run that ends on an ending page gets that
// page's mapping's key from the host's scheduling disposition.
mod gate_463_k2;
// Workflow #463 KP-1 (0.12.69; register §1.448, fix round 1): a linear run with a key step on an
// instance whose input sends no key is refused with its own code, with no input and no intent.
mod gate_463_kp1;
// Workflow #463 V2 (0.12.61; register §1.382): a dispatch hands its run the value set on the
// application for its package's variable, a start reads it again, and a value not applied is
// warned once.
mod gate_463_v2;
// Workflow #463 V3 (0.12.61; register §1.383): an application's goals read and set by name
// (`GoalView`, `EditGoal`).
mod gate_463_v3;
// Workflow #463 S3-8 (0.12.68; register §1.444): a direct run's request gives values for its
// package's variables, judged before its admission as a dispatch judges one, overlaid as a
// dispatch's are.
mod gate_463_s38;
// Workflow #463 KB-1 (0.12.69; register §1.447): the capability table's key rows, the back key
// sent on a frame of a Nemu input and every other key refused.
mod gate_463_kb1;
// Workflow #463, the key train (0.12.69; register §1.447 and §1.448, "Train"): a source package's
// key step through the host to the device on its frame, or refused at its start.
mod gate_463_train_key;
// Workflow #463 CH-1 (0.12.71; register §1.455): the run's admission record carries the content
// hash its admission measured and the values handed to the run; the public projection neither.
mod gate_463_ch1;
// Workflow #469 H2 (0.12.62; register §1.398): a paused pair's `policy_task_paused` says why it
// was paused (`pause_cause`) and with which failure (`failure_code`), live, after a restart and in
// `actingd suspended`; a backoff names the failure it follows.
mod gate_469_h2;
// PAUSE-LOUD (0.12.163): a pair a settlement holds paused is written once as a planning signal and
// told (the daemon's log, a Warning `runtime.failed` of the instance); a start tells a pause it
// restores whose record is missing, a lift tells nothing.
mod gate_pause_loud;
// A pause lifted by hand (0.12.183): `LiftTaskPause` records a person's lift of a pair's pause once
// and the pair is admitted again; both starts and `actingd suspended` take it as lifted, the same
// failure after it pauses again under a new dispatch, and a pair not held, the fact refresh and
// another dispatch are refused.
mod gate_task_lift;
// Workflow #469 H1 (0.12.62; register §1.397): an unavailable application's `instance_unavailable`
// reason says who withdrew its availability.
mod gate_469_h1;
// Workflow #437 MAPP-1b (0.12.57; register §1.328, §1.330): the host's half of a device group:
// one worker per device, the group's occupancy, pause, gates, session rule and refusals.
mod gate_mapp1b;
// Workflow #437 MAPP-2a (0.12.59; register §1.342): the parts of the switch before a member's run:
// another member's stop under the device's key, the startup run on a borrowed key, the stopped
// member's page forgotten, and their one entry.
mod gate_mapp2a;
// Workflow #437 MAPP-2b (0.12.60; register §1.353): the switch's callers, the run's clock that
// leaves the switch out, the member's lease, a failed switch and the member's switch cooldown.
mod gate_mapp2b;
// Workflow #469 H3 (0.12.62; register §1.399): an emulator control failure says where it failed
// (`stage`, `device_category`).
mod gate_469_h3;
// Workflow #469 D4b (0.12.63; register §1.401): a scheduled run whose guard or `when` meets a vision
// provider failure starts no ladder at once and is counted toward the burst; a real evaluation
// error there still starts the ladder.
mod gate_469_d4b;
// 0.12.147 (the coordinator's ruling of 12-09): a scheduled run whose failure carries no task
// failure evidence (a handset's start gate, among others) commits its terminal,
// settles as before and hands no ladder a trigger.
mod gate_sched_terminal;
// A press step of four presses runs to its end on one seed of the host's, and a seed asked for
// again fails only its own run.
mod gate_press_seed;
// RUN-SCOPE (0.12.149; the coordinator's ruling of 12-09): a breach of one run's own account fails
// only that run, which reaches the device and the ledger no more; the poisons left on its path are
// the Runtime's.
mod gate_run_scope;
// LEASE-GONE and CTX (the coordinator's ruling of 12-10): the sweep leaves a running run's lapsed
// lease to it until its deadline plus the end grace, every end of a held lease enters its end
// phase, a run whose lease is gone at its end writes no terminal; a scheduling context that does
// not match its run refuses only that run.
mod gate_lease_gone;
// Workflow #437 ORD-1c (0.12.60; register §1.373): the host passes the order within one device: the
// member in front, the queue waits and the configured default limit.
mod gate_ord1c;
// Workflow #453 S2 (0.12.60; register §1.362): an entry that declares `start_paused` is held by the
// first start that sees it with `instance.added`, recorded after its pause, and never again.
mod gate_453_s2;
// Workflow #372 K5: accounting follows the active catalog's task identity (`continues_from`).
mod gate_372k5;
// Workflow #373 NAV-3a: page-graph prerequisite packages and the standard-pack registry.
mod gate_373_nav3a;
// Workflow #373 NAV-3b, test rows N3b-3, N3b-4, N3b-5, N3b-7 and N3b-8.
mod gate_373_nav3b;
// Workflow #373 NAV-5: the entry gate's full-match routing (host key 97).
mod gate_373_nav5;
// #411 B37 (A35-S4, host keys 162 and 163), register §1.169: a home entry's return-home layer or
// a navigation recovery chain step that ends busy ends the run with `contained_task_entry_busy`.
mod gate_411_b37_entry;
// #433 RH-1, register §1.269: a request's own entry recovery package is judged as the configured
// return-home package is (its `scheduling_outcome` without a designated operation ignored).
mod gate_433_rh1;
// Workflow #373 NAV-6: shared interrupt pages and the standard-pack root reader.
mod gate_373_nav6;
// Workflow #463 INT-1 (0.12.73; register §1.473): a shared interrupt page whose entry names no
// handler ends the run with nothing pressed, as its `result` says (`environment_reset`: rerun
// only).
mod gate_463_int1;
// The owner's direction of 12-25 (0.12.185): a game root whose `interrupts.json` writes the member
// `unknown_screen` is read as the same root without it, and a run on no way home runs as over it.
mod gate_unknown_screen_s1;
// The owner's direction of 12-25 (0.12.186): what a run on its way to the home page does by itself
// on a screen no page is recognised on.
mod gate_unknown_screen_s2;
// Workflow #357 DB-1: the shared tables of a standard-pack game root at startup and in
// check-config's report.
mod gate_357_db1;
// Workflow #357 DB-2 (#430 S4a-1): a selection document that reads a shared table, through the
// host's run preparation.
mod gate_357_db2;
// Workflow #432 AGT-1a: the client words stay in the forwarding crate.
mod gate_375_r3;
mod gate_381b;
mod gate_agt_1a;
mod gate_preview_reread;
// Workflow #432 AGT-1b: the worker of the Runtime's messages, over a real ledger and a fake clock.
mod gate_agt_1b;
// Workflow #432 AGT-2: the tap, the first triggers, the rules and the guards of the wakes.
mod gate_agt_2;
// Workflow #432 AGT-2b: the daily summary, a timer rule's wake.
mod gate_agt_2b;
// Since 0.12.205: the kinds of what went wrong and of the Runtime's own start, one wake a matter.
mod gate_agt_3;
// CAP-IDX (since 0.12.27): capture takes the MuMu index from the discovery binding; a shifted
// port is checked against MuMu's report before capture opens.
mod gate_cap_idx;
// Workflow #382 H-4 (test plan v2.2 §3.6): the recovery ladder's G8 and G9 rows.
mod gate_382_h4;
// Workflow #382 H-5 (test plan v2.2 §3.6): host wave B.
mod gate_382_h5;
// Workflow #378 A6a: the latch rule, `ledger_opened` and `owner_released`.
mod gate_378_a6a;
// A start that meets stored release or state records at odds with each other refuses fatally.
mod gate_stored_state_fatal;
// Workflow #383 AO-7, test row AO7-b.
mod gate_383;
// Workflow #383 AO-1, the acceptance row of additions §8.3: a forced write failure's dump is
// imported once by the restart and deleted.
mod gate_383_ao1;
// #411 A51 (host key 130): a ledger read the writer does not answer in time latches nothing,
// and the first latched fatal reaches the daemon's log at once.
mod gate_411_a51;
// P0-LO: the start's ledger open runs under its configured deadline, and an open slower than
// its warning line gives `ledger_open_slow`.
mod gate_p0_lo;
// Workflow #383 AO-4q, test row AO4-c: status reads append no ledger record.
mod gate_383_ao4q;
// Workflow #383 SH-1, register §1.18: the reserved single-touch path drag was refused; its test
// retired with Workflow #406 T3 (its replacements are in gate_406_t3).
mod gate_383_sh1;
// Workflow #384 D2-S2: reading marks, recognition package bindings and the reader warnings.
mod gate_384_d2s2;
// Workflow #384 D2-S3: resource adjustments.
mod gate_384_d2s3;
// Workflow #411 B1 (slice BT-B1): frames that do not agree give no value, end to end.
mod gate_411_bt_b1;
// Workflow #384 D2-CHAIN and D2-S4: the fact refresh end to end, and the dispatch's reader check.
mod gate_384_d2s4;
// Workflow #384 D2-S5 and D2-S4's T31, T32: the transition recorder, its read, the stale intent
// and the ledger the fact refresh leaves alone.
mod gate_384_d2s5;
// Workflow #385 P-m: the shadow measurement and its status read.
mod gate_385_pm;
// Workflow #385 PM-CFG: the monitor, its sampler and the controller read the monitor's row.
mod gate_385_pmcfg;
// Since 0.12.179: the shadow measurement's slow judgment of an emulator instance's touch and frame
// signals, its three records and the status read's warnings.
mod gate_signal_slow_s1;
// Since 0.12.179 (`actingd-config` 60): a signal judged slow on an emulator instance scores no
// host responsiveness for the controller until it recovers.
mod gate_signal_slow_s2;
// Since 0.12.181: a run that ends on a step it did not confirm names the span of the last input
// that step committed (`touch_response_us`).
mod gate_signal_slow_s3;
// Workflow #427-B: the shared run limits bind in every pacing mode through the policy cycle, and
// the schedule explanation read answers their numbers.
mod gate_427b;
// Workflow #386 SR-2a, test row T6d: a start reads the condition endings and blackout
// suppressions a later build wrote.
mod gate_386_sr2a;
// Workflow #386 SR-2b-1, the design's tests ① to ⑥: a load-caused failure settles as a condition
// termination, at the live settlement and at the start's reconciliation from a run's terminal.
mod gate_386_sr2b1;
// Workflow #386 SR-2b-2, the design's tests ② to ⑤ and the coordinator's decision on review M1:
// owed reruns are promoted, gated by the pacing stage, expire, hide their terminal and are listed
// by `actingd suspended`.
mod gate_386_sr2b2;
// SS-3 (register §1.212): run-count quotas are optional; an item that is not written is no
// dimension, and a written one applies as before.
mod gate_ss3;
// Workflow #386 SR-3, test rows T10, T11, T13 and T31: the suspension of a task package that
// admission refuses with a suspend code.
mod gate_386_sr3;
// Workflow #386 SR-4a2 (SCH-M §3.2, §6 row SR-4a2): the policy's blackout positions 4 and 7, the
// day boundary, the admission re-check and the random delay's cut.
mod gate_386_sr4a2;
// Workflow #386 SR-4a3, test rows T17, T17b, T17c and T46: complete silence at the ladder, the
// startup package, the emulator autostart and the monitor probe; client runs pass.
mod gate_386_sr4a3;
// Workflow #387 D1b: D1-M3 to D1-M7.
mod gate_387_d1b;
// Workflow #387 D1c: the ladder's host rows (H-4 G6, G7; D1-L2, D1-L3, D1-L4).
mod gate_387_d1c;
// Workflow #387 D1c-F: a direct input's invalid segmented swipe is refused by its contract.
mod gate_387_d1cf;
// Workflow #387 D1c-G: a ladder's unconfirmed ADB cleanup fences its instance, a frame without
// an extent ends only its run, a vision provider failure starts no ladder at once.
mod gate_387_d1cg;
// #411 B37 (A35-S1, host keys 133 to 136), register §1.152: a return-home run that ends on a
// `busy` mapping is not recovered; the ladder holds and runs it again, or `on_exhausted` decides.
mod gate_411_b37;
// Workflow #389 MCP-4, register W2: the instance fact read records nothing.
mod gate_389_mcp4;
// Workflow #389 MCP-9a, register A5: `config.catalog` names the active policy catalog
// generation, its record, its latest approval decision and its predecessor.
mod gate_389_mcp9a;
// Workflow #389 U-2: the door binds each connection to its channel and marks, never refuses.
mod gate_389_u2;
// Workflow #434 LAB-6S1a: the door also takes `lab` with an initiator; every binding without one
// answers byte for byte as before.
mod gate_434_lab6s1a;
// Workflow #434 LAB-6S1b: `validate()` judges no request by its origin; a Lab connection's pause
// and resume are a CLI connection's (the host's own checks of the governance and install kinds
// went with those kinds in LAB-6S4a).
mod gate_434_lab6s1b;
// Workflow #434 LAB-6S3: the UI list on the `ui` channel; every other connection as before.
mod gate_434_lab6s3;
// Workflow #434 LAB-6S2-M: on `lab` with a word the host records, and answers a request not from
// the Lab with, the channel that program's binding had on 0.12.58.
mod gate_434_lab6s2m;
// Workflow #434 LAB-6S4a: a request of a deleted kind carries an unknown operation tag and is
// refused undecoded, its connection's failure recorded, and the Runtime goes on.
mod gate_434_lab6s4a;
// Workflow #429 R-0: the workbench's kinds have their shapes and answer `not_implemented`.
mod gate_429_r0;
// Workflow #429 R-0b: the Status member `activity` while each activity runs and after it ends.
mod gate_429_r0b;
// Workflow #429 R-12: the routine summary, counted as runs settle and read from memory only.
mod gate_429_r12;
// Workflow #429 R-6: `StopInstanceRun` stops a direct run and the Runtime resets the device.
mod gate_429_r6;
// Workflow #429 R-8: a task package switched on or off for one instance.
mod gate_429_r8;
// Workflow #455 T1-R: the `ui` channel takes `ApplyResourceTargets`, and its `expected_version` is
// compared with the version of the instance's record.
mod gate_455_t1r;
// Workflow #455 G-R2a: the goal document's value store, a v3 record written through the host.
mod gate_455_gr2a;
// Workflow #429 R-6b1: the readers of a stopped run's record (its projections, the remedy
// journal and `actingd suspended`).
mod gate_429_r6b1;
// Workflow #429 R-6b2: a scheduled run is stopped as a direct run is and settles as a stop.
mod gate_429_r6b2;
// Workflow #429 R-7a: the player hold's two kinds answer `not_implemented` on every channel.
mod gate_429_r7a;
// Workflow #429 R-7a2: every dispatch site takes its code from the one order of the control gates.
mod gate_429_r7a2;
// Workflow #390 OUT-1 (forced compromises O-03, O-04, O-05): outcome subsets, unproduced
// outcomes and zero-input packages with several outcomes.
mod gate_390_out1;
// Workflow #390 EXEC-1 (forced compromise E-04): a guard refusal falls to the page's next
// candidate operation.
mod gate_390_exec1;
// Workflow #390 EXEC-3 (forced compromise E-02): a page-graph task is rerun at once by its
// failure identity.
mod gate_390_exec3;
// Workflow #390 OUT-2 (forced compromises O-01, O-02, S-01): designated effect sets, their
// counts and caps.
mod gate_390_out2;
// Workflow #390 POOL-1 (forced compromise S-04): a `ledger_fact` pool takes its data from
// readings, its base reset by a reading and projected by the pool's regeneration rule.
mod gate_390_pool1;
// Workflow #390 READ-1 (forced compromise O-08): a fraction reading's denominator is published
// under its second reading key.
mod gate_390_read1;
// Workflow #390 DRILL-1 (forced compromise T-08): a person's drill of an instance's ladder is
// recorded like a real one, tagged `drill`, and acts on the device only when it says so.
mod gate_390_drill1;
// Workflow #390 九处-1 (corrected ruling 4 of wave 18): the status shows each emulator as the
// Runtime last read it, with the reading's time.
mod gate_390_nine1;
mod gate_392_daa;
// Workflow #392 DA-4: a game root's display declaration at startup and in a run's preparation.
mod gate_392_da4;
// Workflow #392 DA-5a: the identity test of the ordered task schema check.
mod gate_392_da5a;
// Workflow #392 DA-2a: the run's display map, its rebuild on a changed frame and the input
// prerequisite under a pure scale.
mod gate_392_da2a;
// Workflow #392 DA-4b-D (Alice's ruling 69): the declared safe area, its live changes and its
// refusals.
mod gate_392_da4bd;
// Workflow #392 DA-3: the input side: every input of a run mapped at its one exit to the device.
mod gate_392_da3;
// Workflow #392 DA-3b: a vertical-brake drag under a scale, sent as a drag with a pause and a
// brake.
mod gate_392_da3b;
// Workflow #392 DA-5ab: the Lab's presses in the package's base on a display that maps to it.
mod gate_392_da5ab;
// Workflow #392 DA-2b-B: a translated run's taps and drags under an instance's display layout rule.
mod gate_392_da2b_b;
// Workflow #522 C3: calibrated runs and the instance record.
mod gate_522_c3;
// Workflow #522, since 0.12.198: the factor the places of a calibration's marks give, taken,
// stored and recorded by a run.
mod gate_522_refine;
// Workflow #522, since 0.12.198: the target that kept a calibration's page from being recognised.
mod gate_522_unmet;
// Workflow #522: a Lab request, a ladder's comparison and `DisplayRuleView` on a calibrated
// instance map by the row stored for their frame's shape, and store none.
mod gate_522_stored;
// Workflow #522, since 0.12.205: a dispatched run whose first frame gives no factor is recovered as
// one on a page no package knows: measured on the way home, else after the application's restart.
mod gate_522_self_recover;
// Workflow #392 DA-2b-R: a reading off the base keeps its OCR observation bound to its frame.
mod gate_392_da2b_r;
// Workflow #392 DA-2b-C1: the Lab's observation and presses under the rule a run of the instance
// takes, in the scale frame on a translation.
mod gate_392_da2b_c1;
// Workflow #392 (`runtime-client` 22): `DisplayRuleView` answers as the frame gate judges a frame
// of that size in the same fixture.
mod gate_392_rev22;
// Workflow #522 S4c fix round 1: through the host's entries, a run whose click follows an anchored
// target and does not fit ends naming it, and the Lab projects and presses with each target's anchor.
mod gate_522_s4c;
// Workflow #522 S4d: through the host's entries, a run sends each input in the anchor its own click
// declares and the task evidence pairs it, a box that does not fit ends the run naming its
// operation, and the Lab projects and presses declared boxes and a target's click with their own.
mod gate_522_s4d;
// Since 0.12.200 (contracts/display-adapter.md section 5, "The far edges"): a run with a target and a
// tap at the far edge of a display whose side, divided by the factor, is rounded up completes.
mod gate_far_edges;
// Workflow #522 S5: on an instance that declares a device model, the Lab's requests the Runtime
// serves take the insets a run's frame takes, frame by frame.
mod gate_522_s5;
// Workflow #522 S5b: a frame whose source records no rotation takes its model's one form of the
// frame's display size, never one of two; a run, the Lab and the client forms' question alike.
mod gate_522_s5b;
// POOL-VIEW (`runtime-client` 23): `PoolView` reads each pool of an application now, with its
// names, and records nothing; its refusals carry no reading.
mod gate_pool_view;
// Workflow #392 DA-V: the same package reads each instance's own template variants, and an
// instruction takes effect at the next preparation.
mod gate_392_da_v;
// Workflow #392 RM-1: a run on a resampled frame follows the switch of the second comparison, and
// an instruction takes effect at the next preparation.
mod gate_392_rm1;
mod gate_398_rd1a;
mod gate_398_rd1b;
// Workflow #398 RD-2: a handset's wired device link through the host.
mod gate_398_rd2;
// Workflow #398 RD-4: ladder profiles, a handset's held rung entry and a start beyond a profile.
mod gate_398_rd4;
// Workflow #398 RD-5b: a handset's device state, its holds and the start gate through the host.
mod gate_398_rd5b;
// Workflow #479 F-2 (register §1.482): an iOS handset is an instance the Runtime knows, recorded by
// its key, never available to policy, and refused every capture, input and application operation
// before anything opens.
mod gate_479_f2;
// Workflow #479 F-3a (0.12.75): a bound iOS handset's read-only observations take its frames from
// a scripted `acib`; its inputs, self-check, drill and monitor stay refused.
mod gate_479_f3a;
// Workflow #479 IOS-APP (0.12.111): a bound iOS handset's application commands run through a
// scripted `acib`; the handset stays unscheduled, and an Android handset's take the adb path.
mod gate_479_ios_app;
// Workflow #479 IOS-RUN (0.12.116): a bound iOS handset is prepared, self-checked and scheduled; its
// coordinate inputs pass `acib front` and press on their frame through a scripted `acib`.
mod gate_479_ios_run;
// Workflow #515 ACIPB-WIRE: an ACIPB failure lands on the existing code its cause names (another
// writer's seat `device_in_use`, never a code that climbs the ladder); a handset whose touch is
// ACIPB is awake and unlocked by convention, its power and its keyguard never read.
mod gate_515_acipb_wire;
// Workflow #515 FOCUS-READ: `ForegroundView` answers the resumed activity and each display's window
// focus through the host's own entry; an iOS handset is refused before anything is asked, and a
// failed query fails its request alone, writing and invalidating no fact.
mod gate_515_focus_read;
// 0.12.185 (the coordinator's rulings of 12-25 on the foreground gate): an emulator and an Android
// handset send every input whatever is in front, neither the front nor the focus read, and a store
// update package's run too; an iOS handset's switch records no `application.foreground`.
mod gate_fg_gate_removed;
// Workflow #526 A1: `idle.action` `return_home`, `auto`'s rest alone: it rests once from its
// threshold on however far the next task is, never closes or stops, sleeps as `none` for the
// scheduler, is never relief's, and the console sets each instance's threshold.
mod gate_526_a1;
// Workflow #526 A2: `return_home` on a handset alone on its device: it rests when it may (bound,
// no link or device-state hold, its self-check passing, no fence, an Android screen read awake and
// fresh), and gives the idle stretch up when it may not; `close_app` and `auto` leave it as it was.
mod gate_526_a2;
// Workflow #526 A3a: a device group of several rests by its member in front alone, on every
// member's plan read as one; none known in front, the member in front paused or under `none`, or a
// member fenced or held by a player: nothing; another member's pause does not hold it.
mod gate_526_a3a;
// Workflow #526 rest plan (0.12.180): a device group of several under `return_home`, driven by the
// policy's dispatches and its own cycles, rests its member in front once past a regenerating pool's
// steps; a task due within the threshold keeps it from resting; a rest whose payload is lost on its
// worker leaves the member free to rest in its next stretch.
mod gate_526_rest;
// Workflow #526 rest withheld (0.12.181): an instance whose idle action rests it, free long enough
// and not rested, is told once per idle stretch and word with what held it; one record per device
// of several; every rest decided as before.
mod gate_526_rest_withheld;
// Workflow #526 rest undispatchable (0.12.188): the rest of a device group of several does not read
// the plan of another member on which the latest evaluation could dispatch nothing whatever the task
// (unavailable, blocked at its entry); a member that can run something, and the member in front held
// itself, keep the device from resting; the record of a withheld rest names the code the work waits
// with.
mod gate_526_rest_undispatchable;
// Workflow #526 rest quiet (0.12.189): a device of several whose front the Runtime left down (a
// failed switch, a failed application restart of the ladder, a maintenance page's stop) rests
// nothing and says nothing, while one whose front is not known since a start still says so; a task
// that comes due as the device is taken adds no record of a withheld rest, one that cannot be
// dispatched does.
mod gate_526_rest_quiet;
// Workflow #526 standby: an idle instance rests by the package its configuration names and stays on
// its last screen: judged as it is named and before each run, run again only once the device was
// acted on, set aside when it does not complete.
mod gate_526_standby;
// Workflow #526 rest here (0.12.193): an idle device of several is moved to the member it is told to
// rest on, the member in front stopped and this one's startup package run without waking the
// handset; an application of none of its members in front, or one somebody opened, is left alone; a
// failed move is set aside, and the member it had stopped is started again once.
mod gate_526_standby_here;
// Workflow #531: what a backend measured of its captures' parts is in the ledger as one summary a run
// and one a minute for the captures of no run, by purpose, and on no capture's own record.
mod gate_531_capture_timing;
// The line of the requests' times (0.12.189): by request kind, how many a minute, how long, and of
// the reads that wait behind a policy cycle how much was waiting for a lock.
mod gate_request_timing;
// Idle plan first slice (0.12.181, the coordinator's ruling of 12-20): on an instance that can sleep
// or rest, a decision its cooldown defers wakes the plan at the cooldown's end; elsewhere as before.
mod gate_idle_cool_plan;
// Workflow #468 S4b: `QueryRuns` through runtime-client on a real host answers the ledger's page,
// its rows the run list's field by field, its coverage, `next` and refusals as the ledger gives
// them; the console's connection is refused, and a window past the bound refused whole.
mod gate_468_s4b;
// Workflow #468 S5: the Lab's run readers (`runs`, `diagnose`, `report export`) on a real host read
// a question by the run index where it covers the window and run by run with a warning where it
// does not, answering the same; a cursor goes on its own way, and the Runtime's refusals pass.
mod gate_468_s5;

// Realtime S2 (`runtime-client` 33): `RealtimeControl` under a takeover's hold: a realtime
// declaration read from the game root and written to `host.realtime_holds`, a normal one dropping
// the row; each refusal (absent, invalid by its word, a missing hold, no identity) writes nothing; a
// row counts only under its hold, also after a restart; after a press under a normal takeover
// nothing is captured, leased or recorded.
mod gate_realtime_s2;
// Realtime S3: what a realtime takeover judges and presses under its own lease after a press, at
// its declaration, on a resume and on a step; nothing pressed without safe evidence, a press not
// confirmed in time failing the request, the lease let go on every path.
mod gate_realtime_s3;
// The press in one action (`runtime-client` 42): a paused battle resumed, the agent's own input sent
// only once the battle was seen running, and the battle paused again, all under one lease; what
// became of the input on every path that falls short.
mod gate_realtime_press;
// A realtime takeover handed over (`runtime-client` 44): a paused battle resumed and the takeover's
// holds replaced by the Runtime's own pause, never without one in between; the looks that end it, its
// deadline, a restart and the rounds that press the resume.
mod gate_realtime_hand_over;
// A realtime takeover's deadline: its battle looked at on the claim of its lift and handed over as by a
// request, two looks outside it before the hold ends, and no other pause of the device ended first; an
// agent's new takeover in the place of the Runtime's pause, and that pause back where the takeover fails;
// the pauses kept beside a battle let go with it; what keeps the looks away, and for how long.
mod gate_realtime_deadline;

// The console's live view, S0 (`runtime-client` 34): an open past a bound of the contract is
// `invalid_live_view_request`, recording nothing (S2 serves the four requests; its gate below).
mod gate_live_view_s0;
// The console's live view, S2: the hub and the frame tap on a fake device, read through the
// surface's reader (Windows only, as the surface): a run's frames reach the view, the whole ledger
// is the same with a view open or without, and each end, pause and refusal of a view.
#[cfg(windows)]
mod gate_live_view_s2;
// The console's live view, S3: a device's stream on a fake device, read through the surface's
// reader (Windows only): a view follows the stream off the tap, the whole ledger is the same with a
// streaming view open or without, the stream withdrawn or ended hands the view back to the tap,
// and the cap, the still screen, the pauses and the original tier's size.
#[cfg(windows)]
mod gate_live_view_s3;
// The console's live view, S5 (`ledger` 20): the two records of a view on a fake device (Windows
// only, as the surface): each way a view ends recorded once after its open, the end's counts, a
// refused open recording nothing, a ledger that answers nothing holding up no view, an open whose
// Runtime ended before its end, and the next start closing no scope that holds a view's records
// alone.
#[cfg(windows)]
mod gate_live_view_s5;
// The console's live view, S6: the stream the Runtime manages for a device's views, on a fake
// emulator whose streams the gate scripts, read through the surface's reader (Windows only): one
// stream for a device's views, its linger, its next try after a failure, a session's stream before
// it, a close that is not clean, the whole ledger the same, the shutdown and the five keys.
#[cfg(windows)]
mod gate_live_view_s6;
// Since 0.12.206: the two pictures of a press made on a window's live video, two frames of the video
// stored as evidence: their records and files, one picture for every press on its frame, each way one
// is not stored, the frame cleaner and the ledger reader (Windows only, as the fake stream's gate).
#[cfg(windows)]
mod gate_live_press_pictures;
// An iPhone's window (0.12.205; `runtime-client` 54): opened without video on a phone seen to
// stream to nobody, controlled by refreshed pictures and `acib`'s own presses, the phone looked for
// before each action (Windows only, as the surface).
#[cfg(windows)]
mod gate_535_ios_window;
// The console's live view (0.12.198; `runtime-client` 45): a view that follows a run says the run's
// host deadline, and a slot names the run and the frame the ledger holds (Windows only, as the
// surface).
#[cfg(windows)]
mod gate_live_view_run;
// The console's live view (0.12.190): a view opened before any session took a frame of its device
// shows the first one (Windows only, as the surface).
#[cfg(windows)]
mod gate_live_first_frame;
// Since 0.12.205 (contracts/device-binding.md, "Unbound handset"): every way in, asked of a handset the
// private binding file binds no device to, against a fake phone that counts: no command and no
// connection (Windows only, as its adb is a batch file and the live views' surface is Windows').
#[cfg(windows)]
mod gate_513_unbound_entries;
// Workflow #479 APP-SYS (0.12.116): `close_app` takes the application the game's table declares
// for the instance's device system, and refuses one that is not the instance's as before.
mod gate_479_app_sys;
// Workflow #479 G3 (0.12.116): the members of a device group on one iOS handset switch by `acib
// front`: the member in front switches nothing, any other answer stops every other member.
mod gate_479_g3;
// Workflow #479 IOS-ENTRY (0.12.119): an iOS handset alone on its device is brought to the front by
// its own startup package before a run, a portrait first frame ends its run as a page the package
// does not know, and a refused input probe records why.
mod gate_479_ios_entry;
// Workflow #479 IOS-BLACK (since 0.12.135): a startup run's wait goes on across black pictures an
// iOS handset's capture refuses; a window of them fails it with the wait's own code, their cause.
mod gate_479_ios_black;
// SWITCH-ALERT (since 0.12.147): an instance's failed switches before a run in a row tell a person
// once they have lasted `scheduling.unavailable_probe.attention_after_ms`, once per series.
mod gate_switch_alert;
// FG-LOST (the coordinator's ruling of 12-11): a switch before a run whose foreground read fails
// records the read's own `application_foreground_unknown`, which the shipped trigger item
// `foreground_lost` counts toward a ladder from its application restart rung.
mod gate_fg_lost;
// STORE-FG-2 (0.12.29): a store update package's run starts only while its store is allowed; its
// store tap is decided by its page and proof (since 0.12.185 nothing in front is read).
mod gate_store_fg2;
// UPD-1 (0.12.30), register §1.215: `health.application.update_required`, its seed, its reserved
// key and the scheduling gate it holds (position 4a).
mod gate_upd1;
// #503 UPD-START (0.12.122): a success of the instance's own startup package clears
// `health.application.update_required` as a store update package's does.
mod gate_503_upd_start;
// #479 PERSON (0.12.116): a shared interrupt page for a person ends its run with its own code, the
// instance and the other members of its device wait, a restart keeps the wait, the ladder stops at
// the page, and only a person's resume ends it.
mod gate_479_person;
// MAINT-HOLD (0.12.153): a maintenance page ends its run with its own code, counts the instance's
// fact one higher and stops its application; the instance waits for the count's interval, a try
// costs its task nothing, and a run of its tasks that succeeds sets the count back to 0.
mod gate_maint_hold;
// Workflow #403: an unconfirmed close of one instance's resources fences only that instance.
mod gate_403;
// #411 A38: a fence that waits for a person re-checks itself; an emulator control command that
// times out reads the status first; the wait is visible in status.
mod gate_411_a38;
// #411 A35-S5 (host key 410), register §1.170: the status shows a recovery ladder that holds
// instead of climbing: what it waits for, how long it has held and its limit.
mod gate_411_a35_s5;
// Workflow #405 D1 (host key 122), register §1.135: once an instance has its random delay
// enabled, every task the scheduler dispatches there first waits a random time.
mod gate_405_d1;
// SCH-M CF-2: a countdown mark publishes its frame time plus the countdown as a timestamp_ms
// fact, and fact_time_reached turns true at that instant.
mod gate_405_cf2;
// #411 A23 (host key 118), register §1.125: a run whose own package dispatched no step after its
// prerequisite layer is judged on its own recognition.
mod gate_411_a23;
// Since 0.12.193: a run's designated effect is completed by the steps of the package that declares
// it alone; a same-named step of a prerequisite, return-home or interrupt layer counts for nothing.
mod gate_designated_own_steps;
// #411 A24 (host key 125), register §1.139: `actingd suspended` judges clock slots against the
// ledger's latest time, the maximum timestamp.
mod gate_411_a24;
// #411 A34: a late capacity sample is re-sampled before an admission refuses on it; a run whose
// capture evidence meets a capacity refusal still commits its terminal.
mod gate_411_a34;
// #411 A45: an application entry return-home layer that meets its declared error page ends with
// `contained_task_error_page_reached`, never `contained_task_state_invalid`.
mod gate_411_a45;
// #411 A46: one instance's application-backend failure fences that instance; the host, its
// policy monitor's setup and closeout, and the other instances go on.
mod gate_411_a46;
// #411 A47: a ladder whose application stop fails keeps its key and climbs to its next rung.
mod gate_411_a47;
// #411 A64: a run's resource close that meets its lapsed lease fences only its instance; the
// Runtime, the run's own terminal and the other instances go on.
mod gate_411_a64;
// ISO-1 (#419, ISO-M): the failure scope core: the scope classification, `contain_failure` at a
// boundary (fence, fail, latch, a failed fence latches) and the receipt's `host_halted` (A54).
mod gate_419_iso1;
// ISO-2 (#419, ISO-M): a device or kernel failure of one instance stays with that instance: the
// scheduled and host package run boundaries, the session, geometry and frame failures, the
// widened A46 fence and the retained-session closes of the emulator rung, the autostart, an
// operator's restart, a pause, a handset and a lease end.
mod gate_419_iso2;
// ISO-2b (#419, ISO-M R1): a device session that dies twice in a row holds only its instance;
// a Nemu input that the run's deadline, its cancel or its lease stopped fails with that work's
// own code, not as a device failure.
mod gate_419_iso2b;
// W2-E (#419, ISO-M R1, rows E13, A05): an input that meets its session closing, its endpoint
// changed or its frame no longer committed fails only the input and does not pause its task.
mod gate_419_w2e;
// ISO-5a (#419, ISO-M rows A08, A11, B02; C-43 point 3): no step of a run's end, or of a lease
// holder's end, stops the Runtime: every run end enters the end phase, a success whose lease ended
// settles as a success, and an expiry waits for a write in flight.
mod gate_419_iso5a;
// ISO-PE (#419; production 10-29 11:19): a policy evaluation whose failure is not global is
// skipped with its detail and evaluated again after `scheduling.evaluation.retry_ms`; skips in a
// row escalate to a person once; a global failure is still returned; and the evaluation's time is
// sampled under the gates its inputs are read under.
mod gate_419_iso_pe;
// ISO-START-1 (#419, register §1.301): one pair's refused settlement fact no longer stops the
// start: a stale pair is recorded and skipped, a pair refused for its own reason holds only its
// instance, and a store that cannot be written still fails the start.
mod gate_419_iso_start1;
// #428 SCHED-C1d (register §1.299 SC1-11): the capped episodes are the tagged program fact
// `host.capped_episodes`, kept across a start by the anchor rule; what a start cannot keep and a
// record the store refuses are warnings, and a Runtime without an episode records none.
mod gate_sched_c1d;
// #428 SCHED-C1e (register §1.299 SC1-12): one instance's pool lines through `ConfigureSettings`,
// named only by the active generation's valued pools of the instance, and restored at start.
mod gate_sched_c1e;
// #411 A35 (A35-S2, host keys 156 to 161), register §1.168: after a listed return-home failure
// the ladder probes the screen; while it still changes, the ladder holds instead of restarting.
mod gate_411_a35;
// LADDER-RENEW: a renewal of a ladder's key is never shorter than the scheduler takes, and one it
// refuses ends at most that climb: the Runtime does not latch and every other instance goes on.
mod gate_ladder_renewal;
// #411 A48: a self-check reads the emulator status first: a running emulator the Runtime holds
// stopped is recognized again, a stopped one is `instance_not_running`, an unrecognized device
// says why.
mod gate_411_a48;
// #411 A49: a read-only observe between a run's recognition and its input does not displace the
// run's frame; the observe still captures a frame of its own.
mod gate_411_a49;
// #411 A50 (host keys 144-147), register §1.158: a capture open that cannot open says why; an
// operator start or restart queues the startup package unless a pause holds the instance; a
// restart launches only after the old VM has exited; the recovery preparation reads the
// emulator status first.
mod gate_411_a50;
// Workflow #411 B15 R4 (host key 113), register §1.114: the host runs declared remedies (table,
// journal, plan, admission check, stop, lift and expiry signals).
mod gate_411_b15h;
// Workflow #411 B15 R1 (host key 119): kernel admission by path and the metadata reader of the
// remedy declarations take a package that provides capabilities with parameters.
mod gate_411_b15p_host;
// Workflow #411 B15 R5 (host key 114), register §1.115: a run reads its parameters as read-only
// facts, never stored; `session.dispatch.` is refused to publishers.
mod gate_411_b15r;
// Workflow #411 B8 (host key 129), register §1.150: a policy run reads its dispatch's schedule
// values as `session.dispatch.schedule.*`; a direct run has none.
mod gate_411_b8;
// SS-6 (0.12.31; register §1.218): a policy run reads its dispatch's run cap, spend allowances and
// remaining gaps as `session.dispatch.schedule.*` integers.
mod gate_ss6;
// Workflow #411 B15 R6 (host key 115), register §1.116: an instance's remedy choices, their
// family, their write rule and their identity.
mod gate_411_b15w;
// Workflow #411 B15 R7 (host key 116), register §1.117: `actingd suspended` lists the stopped
// remedy rounds; check-config notes the remedies that cannot be used.
mod gate_411_b15w2;
// #411 E2 (0.12.9): a guard refusal names the page and the frame it judged on (T2, A30); a Lab
// operation naming a recognition target id fails with the type mismatch (T3, A37).
mod gate_411_e2;
// #411 Lab L5a (host key 120), register §1.130: every online Lab observation takes the frames its
// package's target consensus needs, as one transaction.
mod gate_411_lab_l5;
// #411 Lab L5b (host key 121), register §1.130: `observe --capture` projects a multi-frame
// candidate layout over its own series.
mod gate_411_lab_l5b;
// #411 A18 option ④ (host key 128), register §1.147: online `do`'s arrival samples start every
// 500 ms, start to start.
mod gate_411_bt_l18;
// Workflow #406 T12 (host key 123), register §1.136: the touch keys in effect and the landing
// history of single-region presses.
mod gate_406_t12;
// Workflow #406 T3 (host key 124), register §1.137: a run performs the path drag the kernel
// generates, on a segmented backend and on the Nemu input.
mod gate_406_t3;
// HS-4 (#402), register §1.268: the reset a cancelled run's client owes passes the Nemu input.
mod gate_hs4;

// #412 Lab B-3 S2 (host keys 152 to 155), register §1.162: the host runs one declared operation
// over the Lab lease and writes its LR-10 records.
mod gate_412_b3_s2;
// LN-2 (Workflow #422, LEAN-L model §3.2 step 5): the instance fact store loads from the tagged
// `state` rows, equal to the whole-ledger replay; a doctored row stops the load.
mod gate_422_ln2;
// LN-3 (Workflow #422, LEAN-L model §3.6): each change of the decision memory and each wake
// obligation writes one value record with the complete state, and its `state` row names it.
mod gate_422_ln3;
// LN-4 (Workflow #422, LEAN-L model §3.2, §3.6): the decision memory, the agent dispatcher and the
// monitor registry load from their tagged records; a start without the marker seeds them once.
mod gate_422_ln4;
// LN-8c (Workflow #422, LEAN-L model §7.1 A3): the start's runtime-fact recovery reads its record
// events in bounded pages and rebuilds the store one read of them rebuilds.
mod gate_422_ln8c;
// Workflow #427-A fix 1 (review M1): a handed-off run whose worker panicked is settled online by
// the start's rule once its lease lapsed, once, and its instance is free again.
mod gate_427a_m1;
// #422 LN-TUNE: a second start reads no planning history before the planning checkpoint.
mod gate_ln_tune;
// #422 LN-9: a finding of the ledger's scrub stops the Runtime as a Global failure.
mod gate_ln9;
// #422 LN-7c O: a start's first owner record is its capacity sample, the first record it captured,
// so the open after a start that failed before its start record is bounded.
mod gate_ln7c_o;
// The production stop of 2026-12-27 (register §1.574): the host's ledger copies its write-ahead log
// in the background by `ledger_observer.wal_*`, and what the copy says is a daemon line.
mod gate_wal_1227;
// Since 0.12.196: the host's scrub goes on over a restart by `ledger_observer.scrub_progress_*`, says
// where it stands in the daemon's log, and `PerformanceStatus` shows it to a request that asks.
mod gate_scrub_1227;
// #422 LN-VERIFY: `ledger-maintenance verify` without flags is the start's bounded check; the
// complete read moved behind `--full`.
mod gate_ln_verify;
// `ledger-maintenance verify --structure`: the whole-file structure check on a stopped Runtime, to its
// end or said to be interrupted.
mod gate_ledger_structure;
// #285 R1 (since 0.12.206): `ledger-maintenance reclaim-plan` of a stopped root and of a marked copy:
// the same three files every time, no file of the root changed, and what it refuses.
mod gate_285_reclaim_plan;
// #285 S1 (since 0.12.205): the Runtime's whole fact store is sealed into the ledger at most once per
// `ledger_observer.fact_snapshot_interval_ms`, and a start between two seals rebuilds it as it was.
mod gate_285_s1;
// #285 S2: the owner unlock, `verify --full` and a signature match never read a large ledger whole
// by themselves.
mod gate_285_s2;
// #285 R2 (since 0.12.206): the OCR of a saved frame finds its records in a source ledger without
// reclaimed ones, and refuses one without lost ones.
mod gate_285_r2;
// #285 R9a (since 0.12.206): what was reclaimed of a run's records is in every answer the run is shown
// by, `runs`, `run show`, `run evidence` and the console's `QueryRuns`, and in no other's.
mod gate_285_r9a;
// #285 (since 0.12.206): `report export` says of what it did not find of a run that it was reclaimed, or
// that this is not known, and `run evidence` gives no step an earlier step's recognition for its own.
mod gate_285_said;

// #285 R3 (since 0.12.206): the facts at an earlier position are told from the fact records, the
// inputs and the types the facts list, the same without the reclaimed ones, or the position is refused.
mod gate_285_r3;
// Since 0.12.206: a start's load of the facts goes on past the ledger's read budget, with the facts of
// one within it, and says so; no later read does, and a missing record stops it as before.
mod gate_fact_load_budget;
// Since 0.12.206: nor does that budget stop a start at its decision memory, however many pairs it
// holds, or at a long page of the history.
mod gate_index_read_budget;

// #285, ledger holds (since 0.12.206): what a person marked to be left is made, listed, let go and
// taken in by two requests, kept over a restart, and in the frame cleaner's hands by its next round.
mod gate_285_r6;
// #422 LN-WS: the incident's reads answer while an append commits behind them, and an append behind
// a writer held past the reply limit waits and commits (incident 12-27).
mod gate_ln_ws;
// The production stop of 2026-12-27: a commit held 30 s stops nothing, and one start settles every
// open scheduled dispatch, however long the ledger's writer is busy and the policy history is; the
// running Runtime's reads it cannot go on without wait for that writer too, on their thread alone.
mod gate_incident_1227;
// #419 DIAG-RUN: a task diagnostic's read the writer does not answer in time fails only its run;
// a fatal ledger failure of that read still stops the Runtime.
mod gate_diag_run;
// Viewed diagnostics: `evidence mark-seen` of a run is recorded from the command line as from the
// MCP server, and the run's diagnostic no longer waits for its age.
mod gate_viewed_diag;
// #419 LN-WS-F: the reconciliation's and the proposals' recurring ledger reads stay bounded, and
// one the writer does not answer in time fails only its own settlement step or request; a live
// settlement's reads wait for the writer instead (incident 12-27).
mod gate_ln_ws_f;
// #419 SUB-LAG-1: a subscriber that falls behind ends only its subscription and its request,
// `failed` with the cursor to subscribe again from; nothing latches.
mod gate_sub_lag_1;
// #422 IDLE-OV: a QueryEvents page whose read its budget stopped answers `ledger_read_failure`
// (`runtime_unavailable`, failed), not `protocol_invalid`.
mod gate_422_idle_ov;
// #422 W1-8: Status, MonitorStatus and RuntimeFactSnapshot read the published ledger head and
// answer while the writer is held (P30); PerformanceStatus shows the reader pool's pages (P29).
mod gate_w1_8;
// #407 PERF-READ: PerformanceStatus shows the memory parts from their owners and the vision
// times; a failed process sample is absent with its warning; the parts stay within the private
// bytes.
mod gate_407_perf_read;
// #421 S2-IF: `StartReport` names an instruction kept over a changed default base-changed and
// restored, never dropped; a key gone or superseded is dropped.
mod gate_421_s2if;

mod gate_epoch_close;
// Workflow #453 S11 (0.12.60): the state root remembers its installation: the start's check
// before anything is written, the claim under the owner lock, and the writers that only check.
mod gate_453_s11;
// Workflow #453 S12 (0.12.60): `actingd claim-state-root` hands a state root over, and the next
// start records the new claim once.
mod gate_453_s12;
// #411 A65: the start settles the open direct runs of a previous epoch larger than one unpaged
// read, and of the epochs before a start that failed after appending its start event.
mod gate_411_a65;
// Workflow #485 START-1 (0.12.75, register §1.489): the start's settlement of earlier epochs'
// direct runs reads the finished runs by type alone, and the start log times every stage.
mod gate_485_start1;
// Workflow #489 AVAIL-1 (0.12.76, register §1.493): an instance its device self-check made
// unavailable is probed again, and a recovery its ladder's cool-down held back is taken up when the
// cool-down ends.
mod gate_489_avail1;
// Workflow #490 ENTRY-A (0.12.77, register §1.494): a scheduled run that failed at its entry is a
// condition of its instance, which it blocks until a recovery or a run succeeds.
mod gate_490_entry_a;
// Workflow #490 FR-1 (0.12.81, register §1.517): a fact refresh is never held by a pause, and its
// severe failure counts once in its failures in a row.
mod gate_490_fr1;
// #411 P51: the next start closes no scope of an epoch's client actions (MCP's `client.action`
// after each Lab observation), so its closes do not grow with them.
mod gate_411_p51;
// #411 A67-R: a start whose memory sample leaves no frame budget after the OS reserve goes on, and
// records the floor warning once in the daemon's log and once in the ledger.
mod gate_411_a67r;
// #71 FLK-07, slice HARNESS-DIAG (host key 168): a receipt the test client cannot read names the
// fatal the Runtime under test latched and its shutdown flag.
mod gate_411_harness_diag;
// Test plan v2.2 E-4 G4b (exec key 12): bundle v3's offline verdict and the Runtime's admission.
mod gate_e4;
// SCH-M ED-2 (frozen model v1.0 §3.4, §6 row ED-2): the run-duration samples of the instance store
// record `health.run_duration` and the expected duration E in the evaluation and its admission.
mod gate_ed2;
// Workflow #522 BOOK-B1: an instance's resource book `session.book`, the record only the Runtime
// writes: its write, a record it cannot read, the reserved key, the projection and a restart.
mod gate_522_book_b1;
// Workflow #522 BOOK-B2: what a run's end books on its instance's book and what stops the book:
// the plan of each end, a run that books, only booked and never used, a restart, a takeover.
mod gate_522_book_b2;
// Workflow #522 BOOK-B3: a real reading compared with the row in force on the record it replaced:
// a key read exactly or within a regenerating range, a drift, what is not compared, and a rule
// that cannot be read.
mod gate_522_book_b3;
// Workflow #522 BOOK-B4a-1: a stopped row goes with an adjustment's write of its key, and a key a
// timeline reset cleared since its row's base is not compared.
mod gate_522_book_b4a;
// Workflow #522 BOOK-B4a-3: the switch, off by default, and what the host gives an evaluation and an
// admission of an instance's book where it is on: what a row says of its key, a write that failed, a
// book it cannot read, the switch turned off, the views and a restart.
mod gate_522_book_b4a3;
// Workflow #522 BOOK-B4b-1: turns a booking does not count are never booked as one, a catalog changed
// under a run hides none of its task's keys, and which packages a real reading has proved.
mod gate_522_book_b4b1;
// Workflow #522 BOOK-B4b-2: a key that regenerates is booked with what came back, never above what it
// holds, and a match in a range wider than a change does not prove it.
mod gate_522_book_b4b2;
// Workflow #515: a reading that is what the book expected is told too, with the switch off as on, in a
// record that holds no number; a drift is told as before.
mod gate_515_book_match;
// RR-1 (register §1.221): an immediate rerun is offered only by the admission's own predicate,
// and one the admission refuses with `policy_retry_round_ended` ends its round at once.
mod gate_rr1;
// Workflow #386 SR-6b, MCP-19a (host keys 126 and 127), register §1.143: the latest evaluation's
// not-run explanation in the policy host's memory and its read.
mod gate_mcp19a;
mod gate_p0;
// ROUT-L RL-1b (frozen model v1.0 §6.1 row RL-1b, §7.1 A2-A6, A8, A9): the scheduler workbench.
mod gate_rl1b;
// ROUT-L RL-1c (#411; work order `rd-1027/brief-rl1c.md` C-2, C-5): the admission after start and
// the suspended report in composer mode.
mod gate_rl1c;
// ROUT-L RL-1c fix round 1 (#411; work order `rd-1027/brief-rl1c-fix1.md`, review H1 and M1): the
// suspended report's bounded ledger read and the composition's problems as its warnings.
mod gate_rl1c_fix1;
// ROUT-L RL-1c fix round 2 (#411; work order `rd-1027/brief-rl1c-fix2.md`, re-review M2 and L3):
// the suspended report's smaller selection, its deadline path and a run it leaves unread.
mod gate_rl1c_fix2;
// ROUT-L RL-1c follow-up (#411 L1; 0.12 wave 1 slice W1-9): a run's read within the deadline.
mod gate_rl1c_follow;
// Since 0.12.205: the suspended report ends in time on a long ledger with hundreds of pairs: the
// generation in use, work that follows the pairs, and what a deadline leaves unread named.
mod gate_diag_s2;
// Workflow #442 REM-1 (register §1.326): in composer mode the remedy table the start builds reads
// the composed packages, and every table says what it found.
mod gate_442_rem1;
// Workflow #455 G-R2s (register §1.369): the workbench marks the tasks of irreversible packages and
// reads a package's declaration again when one of its declaration files changes.
mod gate_455_gr2s;
// Workflow #498 FACT-CAP (register §1.496): the instance fact store's bound follows its scopes, an
// instance near its bound is said so, and a reading the store refuses fails its run with its cause.
mod gate_498_factcap;
// #503 FACT-R (0.12.103; register §1.555): a scope at its bound takes a publication's new keys in
// the room of its facts expired for more than seven days, each removed by its own record.
mod gate_503_factr;
// #506 S1 (0.12.106; register §1.564): a linear package's loop buys round after round through the
// host, each round confirmed and read, and its end is a row of the run's diagnostic.
mod gate_506_loop;
// LINEAR-AGAIN: a scheduled run whose block of `again` never takes fails with its own code, starts
// no ladder, never pauses its pair, is never rerun at once and is paced as every failure that
// repeats; each round that did not take is a row of the run's diagnostic.
mod gate_linear_again;
// #506 S5 fix round 1 (0.12.108; register §1.571): a run writes a reading mark's check as a
// target row of the post-admission phase and publishes the number the check stands for.
mod gate_506_s5;
// Workflow #482 T (0.12.110): a direct run reads a declared prerequisite layer at the path its
// request gives; a scheduled run never does.
mod gate_482_t;
// Workflow #482 K1-L and 6b (0.12.112): a list reading publishes how many positions it passed
// over beside its list read whole, and a list that must be read whole fails its run when it
// cannot be written.
mod gate_482_k1l;
// READ-LOUD: a scheduled run whose list gives no reading fails, no outcome of it says it recorded
// its list and the rule that stops on that outcome is not stopped; one read whole without a row
// succeeds and its pool reads that row 0.
mod gate_read_loud;
// Workflow #501 S3 (contracts/policy-suspension.md, "detail′"): an external step's process that
// exited with another code than 0 fails with an identity that keeps the runner and the code, and
// accumulates toward a pause.
mod gate_501_s3;
// Workflow #501 S4 (contracts/linear-steps.md, "External steps", "The host"): an external step's
// program run, greeted and lent the device once it answered, its tree ended at every end, its
// probe's events kept within their bounds, its result where the ledger takes it; a lent instance's
// observation refused; a run without an external step writes no external member.
mod gate_501_s4;
// Workflow #501 P2 (contracts/external-proxy.md; contracts/linear-steps.md, "External steps", "The
// host"): an external step's `proxy` program, its requests served one at a time by the run's own
// capture and input, a capture sooner than the interval waiting for it; a gate's refusal, an input
// on another frame, the run's stop and the step's limit ending its tree with nothing more read or
// sent; bytes out of the protocol ending the step; a `proxy` runner refused on a handset. Fix
// round 1: what comes while a capture waits taken at once, one request held; an answer not taken;
// an application's action leaving no frame handed; a step that moved the device.
mod gate_501_p2;
// Since 0.12.194 (contracts/linear-steps.md, "External steps", "The adb guard"): every adb an
// external program is handed is the guard, a `proxy` one none; what the guard refused is told and
// counted; another adb server after the step fails it; no guard, no external step.
mod gate_external_adb;
// Since 0.12.197 (contracts/runtime-config.md, "What the Runtime records of the gate"): the adb gate the
// Runtime keeps is told the rules in effect; what it did, whom it refused and that it does not answer are
// records, how it stands a fact; without a gate nothing is done.
mod gate_adb_gate_watch;
// Since 0.12.200 (contracts/provider-startup.md, "An entry the discovery does not resolve"): an
// instance registered without an emulator is unavailable alone and says why; every request on it is
// refused with that cause; a start that resolves its entry gives it back.
mod gate_unresolved_emulator;
// Since 0.12.200 (contracts/provider-startup.md, "The emulator under a number"): an instance under whose
// number another emulator is, by its name, is held alone until the name is back, its entry names another
// emulator or a person takes the name.
mod gate_emulator_name;
// Workflow #511 HOSTDESK-1 (0.12.114): `Status` carries where the emulator host program runs, read
// for the answer, where the provider has an emulator host and the connection is not bound to `ui`
// (FGBG-1: a `ui` connection is answered the kept read, reading nothing).
mod gate_511_hostdesk1;
// Workflow #511 HOSTDESK-2 (0.12.114): a danger state of where the emulator host program runs holds
// an automatic start until it is gone and refuses a person's; a read that cannot tell and a setting
// not met hold and refuse nothing.
mod gate_511_hostdesk2;
// Workflow #511 HOSTDESK-3 (0.12.115): a start decision that nothing holds or refuses places the
// emulator host program first and goes on whatever the placement did; attempts are spaced by time.
mod gate_511_hostdesk3;
// Workflow #511 HOSTDESK-4 (0.12.116): a placement whose host program took no commands and was
// withdrawn holds no start and is spaced like any attempt.
mod gate_511_hostdesk4;
// Workflow #511 HOSTDESK-HELD: a held placement is one warning per word within the spacing, and the
// emulator watch reads every instance before a restart it requests places the host program.
mod gate_511_hostdesk_held;
// FGBG-1 (`runtime-client` [18, 25]): the move `emulator_host.next_start` asks for is shown with
// what holds each running application; the console is answered the kept read, reading nothing.
mod gate_fgbg_b1;
mod home_entry;
mod input;
mod input_failure;
mod instance_workers;
// LN-1 (Workflow #422, LEAN-L model §7.2): the scale harness on the synthetic ledger; from LN-8 on
// it gates the model's targets (§7.1 A1 to A3).
mod lean_scale;
mod lease_fencing;
mod lease_queue;
mod lifecycle;
mod maintenance;
mod mapped_outcomes;
mod mapped_recovery;
mod mapped_validation;
mod monitor;
mod ocr_diagnostics;
mod ocr_fields;
mod online_observation;
mod package_pins;
mod planning;
mod policy_admission;
mod policy_budget;
mod policy_completion;
mod project_interface;
mod proposals;
// Workflow #378 A4: receipt v2 outcomes and the class detail.
mod receipt_outcome;
mod releases;
mod sampling;
mod scheduled_execution;
mod scheduled_retry;
mod signatures;
mod stability;
// Workflow #513 A3: the start's recovery reads, moved from `agent_sessions` (retired).
mod startup_recovery;
mod strategy;
mod task_deadlines;
mod task_replay;
mod teardown;
mod vision;

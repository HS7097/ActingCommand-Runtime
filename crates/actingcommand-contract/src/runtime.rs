// SPDX-License-Identifier: AGPL-3.0-only

//! Typed local Runtime IPC contract shared by resident hosts and disposable clients.
//!
//! Read-only capture authority can only be issued by `IdentifierIssuer`:
//!
//! ```compile_fail
//! use actingcommand_contract::{InstanceId, OwnerEpoch, ReadOnlyCaptureCapability};
//!
//! fn forge(epoch: OwnerEpoch, instance: InstanceId) {
//!     let _ = ReadOnlyCaptureCapability::new(epoch, instance);
//! }
//! ```

use crate::codes::{ReceiptCode, RuntimeContractCode, SharedCode};
use crate::outcome::{Category, Code, Detail, Location, Outcome, OutcomeEnvelope};
use crate::{
    ActionId, ArtifactKind, ArtifactLinksDraft, ArtifactMediaType, ArtifactRedactionState,
    CatalogProposal, CausationId, ClientActionRecord, CorrelationId, EffectDisposition, EventActor,
    EventId, EventLinksDraft, EventQuery, EventSource, EventType, EvidenceCompleteness, FactRecord,
    FactScope, FrameId, HolderId, IdentifierIssuanceError, IdentifierIssuer, InstanceId,
    IssuedCausationId, IssuedCorrelationId, IssuedFrameId, IssuedHolderId, IssuedRecognitionId,
    IssuedRequestId, IssuedRunId, IssuedTaskId, LeaseId, OwnerEpoch, ProjectInterfaceRequest,
    ProjectInterfaceResponse, ProjectedArtifactReference, ProjectedEvent, ProjectionProfile,
    ProposalPreview, ProposalPromotion, RecognitionId, RecognitionVerdict, RequestId,
    ResourceAuthoringPhase, RunId, RuntimeMonitorInstanceStatus, RuntimeMonitorPolicy,
    RuntimeMonitorRegistryStatus, SubscriptionCursor, TaskOutcome,
};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use std::error::Error;
use std::fmt;

mod online_observation;
pub use online_observation::*;
mod lab_operation;
pub use lab_operation::*;
mod lab_operation_evidence;
pub use lab_operation_evidence::*;
mod saved_artifact_ocr;
pub use saved_artifact_ocr::*;
mod material_read;
pub use material_read::*;
// Workflow #389 U-1: the request table and the package load/unload shapes.
mod interface;
pub use interface::*;
mod pack_registry;
pub use pack_registry::*;
// Workflow #385 P-m: the shadow measurement's status read (register §1.61 W15).
mod performance_status;
pub use performance_status::*;
// Workflow #384 D2-S5: the fact refresh's transition recorder read (register §1.68).
mod fact_refresh_status;
pub use fact_refresh_status::*;
// Workflow #386 SR-6b, MCP-19a: the latest evaluation's not-run explanation (register §1.143).
mod schedule_explanation;
pub use schedule_explanation::*;
// Workflow #421 INST-2 (#421 deploy design §4): the Runtime's report of its own start.
mod start_report;
pub use start_report::*;
// #422 P32 B-1 (since 0.12.27): the request and the result of `QueryRuns`, served from B-3.
mod query_runs;
pub use query_runs::*;
// Workflow #285 (since 0.12.206; `runtime-client` 58): what the ledger says of the reclaiming of a
// run's records, in a `QueryRuns` row that is asked for it and as the answer of `ReclaimedRuns`.
mod reclaimed_runs;
pub use reclaimed_runs::*;
// Workflow #429 R-0 (register §1.213, since 0.12.30): the player workbench's wire shapes.
mod workbench;
use std::net::{IpAddr, SocketAddr};
pub use workbench::*;
// Workflow #429 R-7a (register §1.233, since 0.12.35): the player hold's frozen contract.
mod player_hold;
pub use player_hold::*;
// Workflow #432 AGT-1b (register §1.246, since 0.12.37; `runtime-client` 5): the Runtime's messages
// to registered channels: the status member, the test command's answer, the record vocabularies.
mod agent_wake;
pub use agent_wake::*;
// Workflow 114-A (register §1.236, since 0.12.36): the frozen vocabularies of `ScheduleHistory`.
mod schedule_history;
pub use schedule_history::*;
// Workflow #463 V3 (Workflow #455 G-R2b; register §1.383, since 0.12.61; `runtime-client` 9): the
// two requests that read and set one application's goals by name.
mod goals;
pub use goals::*;
// Workflow #511 HOSTDESK-1 (since 0.12.114; `runtime-client` 18): where the emulator host program
// runs, the status member `emulator_host`.
mod emulator_host;
pub use emulator_host::*;
// Workflow #513 B1-1a (since 0.12.131; `runtime-client` 21): a change of one instance's entry while
// the Runtime runs, the answer of `ApplyInstanceChange`.
mod instance_change;
pub use instance_change::*;
mod handset_binding;
pub use handset_binding::*;
// Workflow #392 (since 0.12.137; `runtime-client` 22): how the Runtime's own frame gate judges a
// frame of a size on an instance, the answer of `DisplayRuleView`.
mod display_rule;
pub use display_rule::*;
// POOL-VIEW (`runtime-client` 23): one application's pools read now, the answer of `PoolView`.
mod pool_view;
pub use pool_view::*;
// Workflow #515 FOCUS-READ (`runtime-client` 31): what is in front of one instance's device now,
// the answer of `ForegroundView`.
mod foreground_view;
pub use foreground_view::*;
// Realtime S2 (`runtime-client` 33): a takeover's realtime state, the request `RealtimeControl` and
// its answer.
mod realtime;
pub use realtime::*;
// The console's live view, S0 (`runtime-client` 34): the four requests of a view (open, renew,
// close, status), their answers and the words of a view's state.
mod live_view;
pub use live_view::*;
mod live_view_control;
pub use live_view_control::*;
// A pause lifted by hand (`runtime-client` 36, since 0.12.183): the request `LiftTaskPause`'s word
// of why and its answer.
mod task_pause_lift;
pub use task_pause_lift::*;
// Workflow #526 standby read (`runtime-client` 53): how an instance's standby stands, the status
// member `standby`.
mod standby;
pub use standby::*;

// Interface anchor `runtime-client` (contracts/component-interfaces.md): raise its revision in
// distribution/windows/component-interfaces.json when older peers can no longer use these two.
// Revision 2 (Workflow #378 A4 with #389 U-1): request v4 adds the optional `detail`, receipt v2
// carries `outcome` on every receipt instead of the error projection, and the request kinds of
// #389 section 2.3 (`BindChannel`, `UpgradeState`, `UpgradeStateStatus`, `LoadPack`,
// `UnloadPack`) belong to it. Declared once for v0.12.0 as [2, 2] (#378 A8). Revision 3
// (Workflow #429 R-0, register §1.213, since 0.12.30): the workbench's request kinds and members
// (`workbench.rs`), declared [2, 3]. Revision 4 (Workflow #429 R-7a, register §1.233, since
// 0.12.35): the player hold's two request kinds, their results, three status members and three
// start report members (`player_hold.rs`), declared [2, 4]; R-7b, which first fills a status
// member, raises `min` to 4. Revision 8 (Workflow #434 LAB-6S1a, since 0.12.58): the optional
// `initiator` of `BindChannel`, `ChannelBound` and the receipt, declared [3, 8]. Revision 9
// (Workflow #463 V3, since 0.12.61): the request kinds `GoalView` and `EditGoal` with their results
// (`goals.rs`), declared [3, 9]. Revision 10 (Workflow #437 G1 fix round 2, since 0.12.67): the
// status member `RuntimeInstanceStatus.device_held` (`InstanceDeviceHeld`), declared [3, 10].
// Revision 11 (Workflow #463 S3-8, since 0.12.68): the request member
// `ContainedTaskRequest.variables`, declared [3, 11]. Revision 12 (#480 PG-2c, since 0.12.73): the
// request member `PauseScheduling.pause_mode` (`SchedulingPauseMode`) and the status members
// `InstancePauseState.pause_mode` and `.in_the_way` (`PauseObstacle`), which no Runtime of 0.12.73
// answers, declared [3, 12]. #480 PG-2e (since 0.12.75): the Runtime answers both status members,
// which a reader below 12 refuses, so `min` is 12: declared [12, 12]. Revision 13 (since 0.12.75;
// opened by #479 F-3b, a projection frame reduced from a display within a pixel of its base's
// shape, joined by Workflow #479 F-3a): the value `acib_screen_capture` of
// `RuntimeCaptureBackend`, which only a configured iOS handset's observation carries and a reader
// of 12 or lower refuses; `min` stays 12, declared [12, 13]. Revision 15 (Workflow #455 RR4b-1,
// since 0.12.104): the request kind `GoalPageView` with its result (`goals.rs`), which no client of
// 14 sends; every earlier request is answered as before, `GoalView` byte for byte, declared
// [12, 15]. Revision 16 (since 0.12.105; two slices share it): Workflow #455 RR4b-2 with RR4b-L,
// the parts `needs`, `items` and `lines` of `GoalPageView` with their rows, the cursor's
// `set_sha256` and the page's `evaluated_at_unix_ms` and `kept_state`, which no client of 15
// sends or is answered; and Workflow #503 FACT-P, the request member `InstanceFactSnapshot.page`
// (`InstanceFactPage`) and the answer member `page` (`InstanceFactPageAnswer`), which only a
// request with the member gets. Every part and every request of 15 is answered byte for byte as
// before, declared [12, 16]. Revision 17 (Workflow #482 T, since 0.12.110): the request member
// `ContainedTaskRequest.prerequisite_paths` (`ContainedTaskPrerequisitePath`), which only a direct
// run given paths sends; a request without it is byte for byte that of 16, declared [12, 17].
// Revision 18 (Workflow #511 HOSTDESK-1, since 0.12.114): the status member `emulator_host`
// (`emulator_host.rs`), which a reader of 17 or lower refuses; until FGBG-1 the Runtime answered
// it on no connection bound to `ui` (nor one that came `via` the UI), so the console got every
// answer as before, and `min` stayed 12: declared [12, 18]. HOSTDESK-2 (the same release, before
// the revision was first released) changes the member's shape in place: `placement` is where the
// host program runs, each desktop's emulators, a service running twice and the Runtime's own
// desktop, beside the setting `next_start`, `background_desktop` and `mismatch`. Revision 19 (#479
// PERSON fix round 1, since 0.12.116): the request member `ResumeScheduling.person_dealt_with`, a
// person's word that ends an instance's wait for a person, which only a resume with the word
// sends; a request without it is byte for byte that of 18, declared [12, 19]. Revision 20
// (Workflow #512, since 0.12.130): the query member `EventQuery.policy_task_prefix`, which only a
// read by a task prefix sends; a query without it is byte for byte that of 19, declared [12, 20].
// Revision 21 (Workflow #513 B1-1a, since 0.12.131): the request kind `ApplyInstanceChange` with
// its result `InstanceChangeApplied` (`instance_change.rs`), which no client of 20 sends; every
// earlier request is answered as before, declared [12, 21]. Revision 22 (since 0.12.137): Workflow
// #513 A3 removes the agent dispatcher's request kinds `StartAgentSession`, `ResumeAgentSession`,
// `AgentSessionStatus` and `RecordAgentResponse` with their results `AgentSessionOpened`,
// `AgentSessionObserved` and `AgentResponseRecorded`, which no client sends; Workflow #392 adds
// the page request member `RuntimeEventQueryPageRequest.with_sampling`, which only a page that
// asks for its effect intents' sampling evidence sends (a page without it is byte for byte that
// of 21, its answer too), and the request kind `DisplayRuleView` with its result
// `DisplayRuleViewed` (`display_rule.rs`), which no client of 21 sends; every other request is
// answered as before, declared [12, 22]. Revision 23 (POOL-VIEW): the request kind `PoolView` with
// its result `PoolViewed` (`pool_view.rs`), which no client of 22 sends; every earlier request is
// answered as before, declared [12, 23]. Revision 25 (FGBG-1): the request member
// `Status.with_pending_move` and the status member `emulator_host.pending_move`
// (`EmulatorHostPendingMove`), answered only to a `Status` that asks it, on any channel, so a
// request without it is answered as under revision 24 but for the console; the same release
// answers `emulator_host` on a connection bound to `ui` (or `via` the UI) too, in revision 18's
// shape from the Runtime's latest read, which a reader of 17 or lower refuses, so `min` is 18:
// declared [18, 25]. Revision 26 (LIFECYCLE-PHASE): the page request member
// `RuntimeEventQueryPageRequest.with_lifecycle_phase` and the answer member
// `PublicPayload.lifecycle_phase` (`PublicLifecyclePhase`, its words open `LifecycleWord`s), which
// only a page that asks for its lifecycle records' phases sends and gets (a page without it is
// byte for byte that of 25, its answer too); `min` stays 18, declared [18, 26]. Revision 27
// (FACT-PREFIX): the request member `RuntimeFactSnapshot.key_prefixes` and the answer member
// `records_total`, which only a read by key prefixes sends and gets (a read without it is byte for
// byte that of 26, its answer too); `min` stays 18, declared [18, 27]. Revision 28 (PAUSE-EXPIRY):
// the request member `PauseScheduling.expires_at_unix_ms`, which only a tool's instance hold with
// a deadline sends (a request without it is byte for byte that of 27), and the status member
// `InstancePauseState.expires_at_unix_ms`, withheld on a connection bound to `ui` (but not on the
// Lab's connection `via` the UI), so the console gets every answer as before; `min` stays 18, declared
// [18, 28]. Revision 29 (Workflow #515 INSTANCE-FACTS): each instance's parameter rows are the
// runtime fact `config.parameters.instance.<instance id>` of their own (`runtime_fact.rs`), in
// place of the one `config.parameters.instance`, which a reader of 28 or lower reads and finds
// empty; the rows and every request and answer shape are as before; `min` stays 18, declared
// [18, 29]. Revision 30 (Workflow #515 ACIPB-WIRE): the value `acipb` of `RuntimeCaptureBackend`,
// which only an observation of an instance whose capture is `acipb` carries and a reader of 29 or
// lower refuses; no request changes; `min` stays 18, declared [18, 30]. Revision 31 (Workflow #515
// FOCUS-READ): the request kind `ForegroundView` with its result `ForegroundViewed`
// (`foreground_view.rs`), which no client of 30 sends; every earlier request is answered as
// before; `min` stays 18, declared [18, 31]. Workflow #515 NAMED-TAP shares revision 31 (no
// release between them): the optional request member `Input.named_application_id`, which only a
// plain tap that names the package of the window it is for sends (an `Input` without it is byte
// for byte that of 30). Revision 32 (Workflow #468 S4b): the request kind `QueryRuns` with its
// result `RunsQueried` (`query_runs.rs`), which no client of 31 sends; every earlier request is
// answered as before; `min` stays 18, declared [18, 32]. Revision 33 (Realtime S2): the request
// kind `RealtimeControl` with its result `RealtimeControlled` (`realtime.rs`), which no client of
// 32 sends; every earlier request is answered as before; `min` stays 18, declared [18, 33].
// Revision 34 (the console's live view, S0): the request kinds `OpenLiveView`, `RenewLiveView`,
// `CloseLiveView` and `LiveViewStatus` with their results `LiveViewOpened`, `LiveViewRenewed`,
// `LiveViewClosed` and `LiveViewStatusRead` (`live_view.rs`), which no client of 33 sends; every
// earlier request is answered as before; `min` stays 18, declared [18, 34]. Revision 35 (Realtime
// S3, since 0.12.182): a realtime takeover's judgement, the answer members
// `RealtimeControlAnswer.judgement`, `resumed` and `ran_ms` (`realtime.rs`) and a failed
// `RealtimeControl` receipt that carries its answer, which only the kind of 33 gets and no client
// of 33 or 34 sends (no Lab operation sends it); `min` stays 18, declared [18, 35]. Revision 36
// (since 0.12.183; the coordinator's rulings of 12-20 on lifting a pause by hand): the request kind
// `LiftTaskPause` with its result `TaskPauseLifted` (`task_pause_lift.rs`), which no client of 35
// sends; every earlier request is answered as before; `min` stays 18, declared [18, 36]. Revision 37
// (since 0.12.185; the owner's decision of 12-24 and the coordinator's rulings of 12-25 on the
// foreground gate): revision 31's request member `Input.named_application_id` is removed; an `Input`
// without it is byte for byte as before, one that carries it does not decode, and every other
// request is answered as before; `min` stays 18, declared [18, 37]. Revision 38 (Workflow #501 E1,
// since 0.12.190): `ApplyInstanceChange` answers `InstanceChangeKind::ExternalRunners` for a file
// that differs in its section `external_runners` alone, which was refused `not_single_instance`
// before; no client of 37 sends such a file, and every other request is answered as before; `min`
// stays 18, declared [18, 38]. Revision 39 (Workflow #522 BOOK-B5-1, since 0.12.192): the request
// member `PoolView.with_book` and the answer members `PoolView.book_in_use` and `PoolViewRow.book`
// (`pool_view.rs`), which only a view that asks for the book sends and gets (a view without it is
// byte for byte that of 38, its answer too); `min` stays 18, declared [18, 39]. Revision 40 (External
// runners E4, since 0.12.192): the request member `ApplyInstanceChange.with_paused_tasks` and the
// answer member `InstanceChange.paused_tasks` (`instance_change.rs`), which only an apply that asks
// for the tasks a pause still holds sends and gets (a request without it is byte for byte that of 39,
// its answer too); `min` stays 18, declared [18, 40]. Revision 41 (Workflow #522 BOOK-B5-3, since
// 0.12.193): the request member `GoalPageView.with_book` and the member `booked_pools` of the row
// `set` of its part `needs` (`goals.rs`), which only a page that asks for the book sends and gets (a
// page without it is byte for byte that of 40, its answer too); `min` stays 18, declared [18, 41].
// Revision 42 (the press in one action, since 0.12.195): the action `press` of `RealtimeControl` with
// the answer member `RealtimeControlAnswer.agent_press` (`realtime.rs`), which no client of 41 sends or
// gets (every other action and its answer are byte for byte those of 41); `min` stays 18, declared
// [18, 42].
// Revision 43 (how far the ledger's background check is, since 0.12.196): the request member
// `PerformanceStatus.with_ledger_check` and the answer member `ledger_check`
// (`performance_status.rs`), which only a request that asks for the ledger's background check sends
// and gets (a request without it is byte for byte that of 41, its answer too); `min` stays 18,
// declared [18, 43].
// Revision 44 (a realtime takeover handed over, since 0.12.196): the action `hand_over` of
// `RealtimeControl` with the answer member `RealtimeControlAnswer.run_out` (`realtime.rs`), which no
// client of 43 sends or gets (every other action and its answer are byte for byte those of 43); `min`
// stays 18, declared [18, 44].
// Revision 45 (four reads of a client, since 0.12.198): the request member `DisplayRuleView.frame_id`
// with the answer member `frame_rotation` (`display_rule.rs`), and the request member
// `ScheduleExplanation.with_paused_tasks` with the answer member `paused_tasks`
// (`schedule_explanation.rs`), which only a request that asks sends and gets (one without them is byte
// for byte that of 44, its answer too); the member `until_unix_ms` of a live view's status, there since
// 34, has a value under `following_work` too; and a live view's slot names its run and its frame in
// bytes that were zero (`contracts/live-view-surface.md`); `min` stays 18, declared [18, 45].
// Revision 46 (Workflow #513, an emulator renumbered, since 0.12.200): the request member
// `ApplyInstanceChange.with_device` and the answer member `InstanceChange.device`
// (`instance_change.rs`), which only an apply that asks for the device sends and gets (a request without
// it is byte for byte that of 45, its answer too); `min` stays 18, declared [18, 46].
// Revision 47 (a read-only device window): `OpenLiveView.request.window_for` asks for video of
// the named instance's device on demand. Without it the request and answer are byte for byte
// those of 46; `min` stays 18, declared [18, 47].
// Revision 48: LiveViewControl, an explicit instruction for a device window, and its result
// LiveViewControlled (InputCommitted for a gesture). All earlier exchanges stay as in revision
// 47, so `min` stays 18, declared [18, 48].
// Revision 49: a console can ask for instance pause deadlines with `Status.with_pause_expiry`.
// Without it the request and answer stay as in revision 48; `min` stays 18, declared [18, 49].
// Revision 50: only a Status with `with_handset_bindings` gets the registered phones. Earlier
// requests and their answers retain their bytes; `min` stays 18, declared [18, 50].
// Revision 51: `ApplyInstanceChange.expected_binding` guards a single handset change. Earlier
// requests and their answers retain their bytes; `min` stays 18, declared [18, 51].
// Revision 52: only `ApplyInstanceChange.expected_group_binding` selects an entire named
// group and answers `HandsetGroupBindingApplied`. Earlier requests keep their bytes: [18, 52].
// Revision 53 (Workflow #526 standby read): only a Status with `with_standby` gets the instances'
// `standby`, or the status' `standby_unread` in their place (`standby.rs`). Earlier requests and
// their answers keep their bytes: [18, 53].
// Revision 54 (53 is another slice's): only an `OpenLiveView` with `request.ios_window` opens the
// window of an iPhone, answered without video. Earlier requests keep their bytes: [18, 54].
// Revision 55 (53 and 54 are other slices'): the request member `StartReport.with_timings` and the
// answer member `timings` (`start_report.rs`), which only a request that asks for the start's
// timings sends and gets. Earlier requests and their answers keep their bytes: [18, 55].
// Revision 56 (Workflow #285, since 0.12.206): the request kinds `LedgerHold` and `LedgerHoldView` with
// their results `LedgerHoldChanged` and `LedgerHoldsRead` (`ledger_hold.rs`), which no client of 55
// sends. Earlier requests and their answers keep their bytes: [18, 56].
// Revision 57 (since 0.12.206): the actions `take_over_video`, `press` and `presence` of a
// LiveViewControl and the answers `pressed` and `present` (`live_view_control.rs`), which only a
// console that asks to act on a window's live video sends and gets. Earlier requests and their
// answers keep their bytes: [18, 57].
// Revision 58 (Workflow #285, since 0.12.206): the request kind `ReclaimedRuns` with its result
// `ReclaimedRunsRead`, and the request member `QueryRuns.with_reclaimed` with the row member
// `reclaimed` (`reclaimed_runs.rs`), which only a page that asks for it gets. Earlier requests and
// their answers keep their bytes: [18, 58].
pub const RUNTIME_REQUEST_SCHEMA_VERSION: &str = "actingcommand.runtime.request.v4";
pub const RUNTIME_RECEIPT_SCHEMA_VERSION: &str = "actingcommand.runtime.receipt.v2";
pub const RUNTIME_INFO_SCHEMA_VERSION: &str = "actingcommand.runtime.info.v1";
pub const RUNTIME_INFO_FILE: &str = "runtime-info.json";
pub const MAX_INSTANCE_ALIAS_BYTES: usize = 256;
pub const MAX_INPUT_TEXT_BYTES: usize = 4096;
pub const MAX_INPUT_KEY_BYTES: usize = 64;
pub const MAX_INPUT_DURATION_MS: u64 = 60_000;
pub const SEGMENTED_SWIPE_HORIZONTAL_DURATION_MS: u64 = 200;
pub const SEGMENTED_SWIPE_CORNER_HOLD_MS: u64 = 150;
pub const SEGMENTED_SWIPE_BRAKE_DISTANCE_PX: i32 = 100;
pub const SEGMENTED_SWIPE_BRAKE_DURATION_MS: u64 = 200;
pub const SEGMENTED_SWIPE_SLOPE_IN: u8 = 2;
pub const SEGMENTED_SWIPE_SLOPE_OUT: u8 = 0;
/// The most points one single-touch path drag passes through (Workflow #406, register §1.18).
pub const MAX_PATH_DRAG_POINTS: usize = 32;
pub const MAX_LEASE_QUEUE_TIMEOUT_MS: u64 = 3_600_000;
pub const MAX_READONLY_OBSERVATION_ARTIFACT_BYTES: u64 = 64 * 1024 * 1024;
pub const MAX_RUNTIME_CAPTURE_SEQUENCE_FRAMES: u16 = 60;
pub const MAX_RUNTIME_CAPTURE_SEQUENCE_INTERVAL_MS: u64 = 5_000;
pub const MAX_RUNTIME_CAPTURE_SEQUENCE_WAIT_MS: u64 = 60_000;
pub const MAX_DEBUG_PACKAGE_PATH_BYTES: usize = 32 * 1024;
pub const MAX_CONTAINED_TASK_PATH_BYTES: usize = 32 * 1024;
pub const MAX_EVIDENCE_OUTPUT_PATH_BYTES: usize = 32 * 1024;
pub const MAX_RUNTIME_SUBSCRIPTION_WAIT_MS: u64 = 30_000;
pub const MAX_RUNTIME_SUBSCRIPTION_EVENTS: u16 = 256;
pub const DEFAULT_RUNTIME_EVENT_QUERY_EVENTS: u16 = 128;
pub const MAX_RUNTIME_EVENT_QUERY_EVENTS: u16 = 256;
pub const MAX_RUNTIME_EVENT_QUERY_RESPONSE_BYTES: usize = 768 * 1024;
pub const MAX_GOVERNANCE_CLIENT_BYTES: usize = 64;
pub const MAX_GOVERNANCE_CLIENT_VERSION_BYTES: usize = 32;
/// Closed bounds of `PauseScheduling.drain_timeout_ms` (Workflow #191 ps1). HOLD-WAIT
/// (`runtime-client` 24; contracts/component-interfaces.md): the upper bound is the one the
/// configuration key `install.stop.drain_timeout_ms` allows, so every drain a tool's hold is
/// configured with is one the Runtime takes.
pub const MIN_SCHEDULING_PAUSE_DRAIN_TIMEOUT_MS: u64 = 1_000;
pub const MAX_SCHEDULING_PAUSE_DRAIN_TIMEOUT_MS: u64 = 3_600_000;
/// PAUSE-EXPIRY (`runtime-client` 28; `contracts/scheduling-pause.md`, "Persistence and expiry"):
/// the closed bounds of how far ahead of the Runtime's clock, when the request is taken, an
/// instance pause's deadline `PauseScheduling.expires_at_unix_ms` may lie: at least a minute, at
/// most a day. A declaration, as the drain's bounds are; no configuration key moves them.
pub const MIN_SCHEDULING_PAUSE_EXPIRY_AHEAD_MS: u64 = 60_000;
pub const MAX_SCHEDULING_PAUSE_EXPIRY_AHEAD_MS: u64 = 86_400_000;
/// Bound of a scheduling pause reason `pause_reason` (`[a-z0-9_.-]`).
pub const MAX_SCHEDULING_PAUSE_REASON_BYTES: usize = 64;
/// How long an instance pause's request waits past its drain timeout: a person's pause for the
/// runs it asked to stop to reach their next checkpoint, a tool's hold (HOLD-WAIT: it asks no run
/// to stop) for the runs still in flight to end on their own. Past it a tool's hold fails and its
/// gate is lifted; a person's pause answers and stands.
pub const SCHEDULING_PAUSE_CHECKPOINT_GRACE_MS: u64 = 30_000;
/// The bound of a device reconnect's backend opens (the touch handshake, 8 s by default, and the
/// capture prime): a client waits this long plus its IO timeout for the receipt of an instance
/// `ResumeScheduling` or a `SelfCheckInstance` (Workflow #191 h2).
pub const CONNECTION_PREPARATION_WAIT_MS: u64 = 30_000;
/// Workflow #369 Q-2: how long the reconnect of an instance `ResumeScheduling`, and a
/// `SelfCheckInstance`, wait for their turn in the instance's queue before the request is
/// refused `lease_queue_expired`. A client adds it to `CONNECTION_PREPARATION_WAIT_MS` and its
/// IO timeout for the receipt of either (W-3).
pub const CONNECTION_PREPARATION_CLAIM_WAIT_MS: u64 = 3_000;
/// #402 HS-2b (register §1.274): how long a client allows for one reply of the Runtime's ledger
/// writer, the default of `ledger_observer.writer_reply_timeout_ms` (10 s,
/// contracts/ledger-observer.md §15). The ledger's own default (`GlobalLedger::REPLY_TIMEOUT`) is
/// this value. A Runtime configured above it can answer later than a wait built on it, and so can,
/// since 0.12.193, any Runtime whose append waits behind a slow write: an append waits until it is
/// written (§9.1). Such a client's result is unconfirmed, never "not applied".
pub const LEDGER_WRITER_REPLY_WAIT_MS: u64 = 10_000;
/// #402 HS-2 (design HS-M §2.2, §8 item 10; register §1.270), made the switch's worst case by
/// HS-2b (register §1.274): the longest the Runtime takes to answer a `ConfigureSettings` that
/// switches an instance's backends, the sum of its steps' bounds in their order:
/// - `CONNECTION_PREPARATION_CLAIM_WAIT_MS` (3 s): the switch claim's wait in the queue;
/// - `PLAYER_HOLD_CLOSE_ALLOWANCE_MS` (30 s): the kept session's close before the candidate. No
///   source bounds a session close (the kernel waits for the session's worker without a
///   deadline); this is the contract's existing allowance for one (R-7a §3.1);
/// - `CONNECTION_PREPARATION_WAIT_MS` (30 s): the candidate backends' connection preparation;
/// - `LEDGER_WRITER_REPLY_WAIT_MS` (10 s): the commit's ledger write, its `host.config_overrides`
///   record at the writer's reply bound, whose refusal the restore follows. A commit whose record
///   is written writes three more records, each within the same bound (30 s), and restores
///   nothing: the two restore terms below (60 s) exceed them;
/// - `PLAYER_HOLD_CLOSE_ALLOWANCE_MS` (30 s): the candidate's close before the restore;
/// - `CONNECTION_PREPARATION_WAIT_MS` (30 s): the preparation that restores the previous backends.
///
/// 133 s in all. A client adds its IO timeout, the margin of every receipt wait (the request's
/// own `command.received` and terminal record are not counted, as for every request). A client
/// whose wait runs out holds an unconfirmed result and re-reads before it sends again
/// (contracts/runtime-config.md, "Switching an instance's backends", "The wait").
pub const BACKEND_SWITCH_WAIT_MS: u64 = CONNECTION_PREPARATION_CLAIM_WAIT_MS
    + PLAYER_HOLD_CLOSE_ALLOWANCE_MS
    + CONNECTION_PREPARATION_WAIT_MS
    + LEDGER_WRITER_REPLY_WAIT_MS
    + PLAYER_HOLD_CLOSE_ALLOWANCE_MS
    + CONNECTION_PREPARATION_WAIT_MS;

/// #402 HS-2 (register §1.270): whether `key` is one of an instance's two backend keys,
/// `instance.<instance id>.touch_backend` or `instance.<instance id>.capture_backend`, the keys a
/// `ConfigureSettings` switches an instance's device backends with. The configuration's key table
/// (`actingcommand-runtime-config`) names them; a client that does not pin that crate reads them
/// here.
pub fn is_instance_backend_key(key: &str) -> bool {
    key.strip_prefix("instance.")
        .and_then(|rest| rest.split_once('.'))
        .is_some_and(|(instance, member)| {
            !instance.is_empty() && matches!(member, "touch_backend" | "capture_backend")
        })
}
/// Workflow #369 Q-2: how long a `SafeReset` or an `ApplicationLifecycle` command waits for its
/// turn in the instance's queue before it is refused `lease_queue_expired`. A client adds it to
/// the receipt wait of either (W-3).
pub const INPUT_LIFECYCLE_CLAIM_WAIT_MS: u64 = 3_000;
/// Workflow #369 Q-2: the longest a direct task run (CLI, console, MCP `ac_run_pack`) waits in
/// its instance's queue before it is refused `lease_queue_expired`; one with less of its deadline
/// left waits less (W-3). The Runtime counts it from once the two records of the run's queueing
/// are written, so on a slow ledger the run is in the queue somewhat longer. The rescue module's
/// `place` takes from it how long a queue behind its own pause must be quiet
/// (contracts/install-cli.md, "What waits behind the placement's own pause").
pub const DIRECT_TASK_RUN_CLAIM_WAIT_MS: u64 = 60_000;
pub const RUNTIME_PLANNING_DOCUMENT_SCHEMA_VERSION: &str =
    "actingcommand.runtime.planning-document.v1";
pub const MAX_RUNTIME_PLANNING_DOCUMENT_BYTES: usize = 512 * 1024;
pub const MAX_RUNTIME_PLANNING_REQUEST_BYTES: usize = 768 * 1024;
pub const MAX_RUNTIME_PLANNING_RESPONSE_BYTES: usize = 768 * 1024;
pub const MAX_RUNTIME_STRATEGIC_EVIDENCE: usize = 64;

pub type RuntimeContractResult<T> = Result<T, RuntimeContractError>;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RuntimeContractError {
    code: Code,
}

impl RuntimeContractError {
    pub(crate) fn new(code: impl Into<Code>) -> Self {
        Self { code: code.into() }
    }

    pub const fn code(self) -> Code {
        self.code
    }
}

impl fmt::Display for RuntimeContractError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            formatter,
            "runtime contract validation failed with {}",
            self.code
        )
    }
}

impl Error for RuntimeContractError {}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RuntimePlanningDocumentKind {
    StrategicReport,
    StrategicProjection,
    EvaluationFacts,
    EvaluationResources,
    EvaluationTime,
    ForwardProjectionConfig,
    ForwardProjection,
    MaintenanceTrendPolicy,
    MaintenanceAssessment,
    MaintenanceAssessmentV2,
}

/// Content-addressed transport envelope for policy types owned by the policy crate.
///
/// The IPC contract intentionally does not depend on the policy implementation crate. Both the
/// Runtime host and typed client decode this bounded document at their explicit domain boundary.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RuntimePlanningDocument {
    schema_version: String,
    kind: RuntimePlanningDocumentKind,
    sha256: String,
    document: serde_json::Value,
}

impl RuntimePlanningDocument {
    pub fn encode<T>(kind: RuntimePlanningDocumentKind, value: &T) -> RuntimeContractResult<Self>
    where
        T: Serialize,
    {
        let document = serde_json::to_value(value).map_err(|_| {
            RuntimeContractError::new(RuntimeContractCode::PlanningDocumentEncodeFailed)
        })?;
        let bytes = planning_document_bytes(&document)?;
        let envelope = Self {
            schema_version: RUNTIME_PLANNING_DOCUMENT_SCHEMA_VERSION.to_owned(),
            kind,
            sha256: format!("sha256:{:x}", Sha256::digest(bytes)),
            document,
        };
        envelope.validate()?;
        Ok(envelope)
    }

    pub fn decode<T>(&self, expected: RuntimePlanningDocumentKind) -> RuntimeContractResult<T>
    where
        T: DeserializeOwned,
    {
        self.validate_kind(expected)?;
        serde_json::from_value(self.document.clone()).map_err(|_| {
            RuntimeContractError::new(RuntimeContractCode::PlanningDocumentDecodeFailed)
        })
    }

    pub fn validate(&self) -> RuntimeContractResult<()> {
        if self.schema_version != RUNTIME_PLANNING_DOCUMENT_SCHEMA_VERSION {
            return Err(RuntimeContractError::new(
                RuntimeContractCode::UnsupportedPlanningDocumentSchema,
            ));
        }
        let bytes = planning_document_bytes(&self.document)?;
        let expected = format!("sha256:{:x}", Sha256::digest(bytes));
        if self.sha256 != expected {
            return Err(RuntimeContractError::new(
                RuntimeContractCode::PlanningDocumentHashMismatch,
            ));
        }
        Ok(())
    }

    pub fn validate_kind(
        &self,
        expected: RuntimePlanningDocumentKind,
    ) -> RuntimeContractResult<()> {
        self.validate()?;
        if self.kind != expected {
            return Err(RuntimeContractError::new(
                RuntimeContractCode::PlanningDocumentKindMismatch,
            ));
        }
        Ok(())
    }

    pub const fn kind(&self) -> RuntimePlanningDocumentKind {
        self.kind
    }

    pub fn sha256(&self) -> &str {
        &self.sha256
    }

    fn byte_count(&self) -> RuntimeContractResult<usize> {
        planning_document_bytes(&self.document).map(|bytes| bytes.len())
    }
}

impl fmt::Debug for RuntimePlanningDocument {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("RuntimePlanningDocument")
            .field("kind", &self.kind)
            .field("sha256", &self.sha256)
            .field("document", &"<redacted-policy-document>")
            .finish()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RuntimeStrategicReportRequest {
    report: RuntimePlanningDocument,
    evidence: Vec<ProjectedArtifactReference>,
}

impl RuntimeStrategicReportRequest {
    pub fn new(
        report: RuntimePlanningDocument,
        evidence: Vec<ProjectedArtifactReference>,
    ) -> RuntimeContractResult<Self> {
        let request = Self { report, evidence };
        request.validate()?;
        Ok(request)
    }

    pub fn validate(&self) -> RuntimeContractResult<()> {
        self.report
            .validate_kind(RuntimePlanningDocumentKind::StrategicReport)?;
        if self.evidence.is_empty() || self.evidence.len() > MAX_RUNTIME_STRATEGIC_EVIDENCE {
            return Err(RuntimeContractError::new(
                RuntimeContractCode::InvalidStrategicEvidence,
            ));
        }
        for reference in &self.evidence {
            reference.validate().map_err(|_| {
                RuntimeContractError::new(RuntimeContractCode::InvalidStrategicEvidence)
            })?;
        }
        Ok(())
    }

    pub const fn report(&self) -> &RuntimePlanningDocument {
        &self.report
    }

    pub fn evidence(&self) -> &[ProjectedArtifactReference] {
        &self.evidence
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RuntimePolicyInputIdentity {
    ledger_position: u64,
    fact_snapshot_id: String,
}

impl RuntimePolicyInputIdentity {
    pub fn new(
        ledger_position: u64,
        fact_snapshot_id: impl Into<String>,
    ) -> RuntimeContractResult<Self> {
        let identity = Self {
            ledger_position,
            fact_snapshot_id: fact_snapshot_id.into(),
        };
        identity.validate()?;
        Ok(identity)
    }

    pub fn validate(&self) -> RuntimeContractResult<()> {
        let valid_snapshot_id = self
            .fact_snapshot_id
            .strip_prefix("snapshot:policy-fact:")
            .is_some_and(|digest| {
                digest.len() == 64
                    && digest
                        .bytes()
                        .all(|byte| byte.is_ascii_hexdigit() && !byte.is_ascii_uppercase())
            });
        if self.ledger_position == 0 || !valid_snapshot_id {
            return Err(RuntimeContractError::new(
                RuntimeContractCode::InvalidPolicyInputIdentity,
            ));
        }
        Ok(())
    }

    pub const fn ledger_position(&self) -> u64 {
        self.ledger_position
    }

    pub fn fact_snapshot_id(&self) -> &str {
        &self.fact_snapshot_id
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RuntimeForwardProjectionRequest {
    facts: RuntimePlanningDocument,
    resources: RuntimePlanningDocument,
    time: RuntimePlanningDocument,
    seed: u64,
    config: RuntimePlanningDocument,
}

impl RuntimeForwardProjectionRequest {
    pub fn new(
        facts: RuntimePlanningDocument,
        resources: RuntimePlanningDocument,
        time: RuntimePlanningDocument,
        seed: u64,
        config: RuntimePlanningDocument,
    ) -> RuntimeContractResult<Self> {
        let request = Self {
            facts,
            resources,
            time,
            seed,
            config,
        };
        request.validate()?;
        Ok(request)
    }

    pub fn validate(&self) -> RuntimeContractResult<()> {
        validate_planning_documents(&[
            (&self.facts, RuntimePlanningDocumentKind::EvaluationFacts),
            (
                &self.resources,
                RuntimePlanningDocumentKind::EvaluationResources,
            ),
            (&self.time, RuntimePlanningDocumentKind::EvaluationTime),
            (
                &self.config,
                RuntimePlanningDocumentKind::ForwardProjectionConfig,
            ),
        ])
    }

    pub const fn facts(&self) -> &RuntimePlanningDocument {
        &self.facts
    }

    pub const fn resources(&self) -> &RuntimePlanningDocument {
        &self.resources
    }

    pub const fn time(&self) -> &RuntimePlanningDocument {
        &self.time
    }

    pub const fn seed(&self) -> u64 {
        self.seed
    }

    pub const fn config(&self) -> &RuntimePlanningDocument {
        &self.config
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RuntimeMaintenanceQuery {
    instance_id: String,
    task_id: String,
    fact_scope: FactScope,
    fact_key: String,
    as_of_ledger_position: u64,
    as_of_unix_ms: u64,
    trend_policy: RuntimePlanningDocument,
}

impl RuntimeMaintenanceQuery {
    pub fn new(
        instance_id: impl Into<String>,
        task_id: impl Into<String>,
        fact_scope: FactScope,
        fact_key: impl Into<String>,
        as_of_ledger_position: u64,
        as_of_unix_ms: u64,
        trend_policy: RuntimePlanningDocument,
    ) -> RuntimeContractResult<Self> {
        let query = Self {
            instance_id: instance_id.into(),
            task_id: task_id.into(),
            fact_scope,
            fact_key: fact_key.into(),
            as_of_ledger_position,
            as_of_unix_ms,
            trend_policy,
        };
        query.validate()?;
        Ok(query)
    }

    pub fn validate(&self) -> RuntimeContractResult<()> {
        for value in [&self.instance_id, &self.task_id, &self.fact_key] {
            validate_bounded_text(value, 512, RuntimeContractCode::InvalidMaintenanceQuery)?;
        }
        if self.as_of_ledger_position == 0
            || self.as_of_unix_ms == 0
            || self.fact_scope.validate().is_err()
            || matches!(
                &self.fact_scope,
                FactScope::Instance { instance_id } if instance_id != &self.instance_id
            )
        {
            return Err(RuntimeContractError::new(
                RuntimeContractCode::InvalidMaintenanceQuery,
            ));
        }
        self.trend_policy
            .validate_kind(RuntimePlanningDocumentKind::MaintenanceTrendPolicy)
    }

    pub fn instance_id(&self) -> &str {
        &self.instance_id
    }

    pub fn task_id(&self) -> &str {
        &self.task_id
    }

    pub const fn fact_scope(&self) -> &FactScope {
        &self.fact_scope
    }

    pub fn fact_key(&self) -> &str {
        &self.fact_key
    }

    pub const fn as_of_ledger_position(&self) -> u64 {
        self.as_of_ledger_position
    }

    pub const fn as_of_unix_ms(&self) -> u64 {
        self.as_of_unix_ms
    }

    pub const fn trend_policy(&self) -> &RuntimePlanningDocument {
        &self.trend_policy
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RuntimeStrategicPlanResult {
    report: ProjectedArtifactReference,
    projection: RuntimePlanningDocument,
    #[serde(skip_serializing_if = "Option::is_none")]
    proposal: Option<Box<CatalogProposal>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    preview: Option<ProposalPreview>,
}

impl RuntimeStrategicPlanResult {
    pub fn new(
        report: ProjectedArtifactReference,
        projection: RuntimePlanningDocument,
        proposal: Option<CatalogProposal>,
        preview: Option<ProposalPreview>,
    ) -> RuntimeContractResult<Self> {
        let plan = Self {
            report,
            projection,
            proposal: proposal.map(Box::new),
            preview,
        };
        plan.validate()?;
        Ok(plan)
    }

    pub fn validate(&self) -> RuntimeContractResult<()> {
        self.report.validate().map_err(|_| {
            RuntimeContractError::new(RuntimeContractCode::InvalidStrategicPlanResult)
        })?;
        if self.report.kind() != ArtifactKind::StrategyReport
            || self.report.object_key().is_none()
            || self.report.redaction_state() == ArtifactRedactionState::Pending
            || self.proposal.is_some() != self.preview.is_some()
        {
            return Err(RuntimeContractError::new(
                RuntimeContractCode::InvalidStrategicPlanResult,
            ));
        }
        self.projection
            .validate_kind(RuntimePlanningDocumentKind::StrategicProjection)?;
        if let Some(proposal) = &self.proposal {
            proposal.validate().map_err(|_| {
                RuntimeContractError::new(RuntimeContractCode::InvalidStrategicPlanResult)
            })?;
        }
        if let Some(preview) = &self.preview {
            preview.validate().map_err(|_| {
                RuntimeContractError::new(RuntimeContractCode::InvalidStrategicPlanResult)
            })?;
        }
        if let (Some(proposal), Some(preview)) = (&self.proposal, &self.preview)
            && proposal.proposal_id() != preview.proposal_id()
        {
            return Err(RuntimeContractError::new(
                RuntimeContractCode::InvalidStrategicPlanResult,
            ));
        }
        let mut byte_count = self.projection.byte_count()?;
        if let Some(proposal) = &self.proposal {
            byte_count = byte_count
                .checked_add(planning_result_bytes(proposal.as_ref())?)
                .ok_or_else(|| {
                    RuntimeContractError::new(RuntimeContractCode::PlanningResponseSizeInvalid)
                })?;
        }
        if let Some(preview) = &self.preview {
            byte_count = byte_count
                .checked_add(planning_result_bytes(preview)?)
                .ok_or_else(|| {
                    RuntimeContractError::new(RuntimeContractCode::PlanningResponseSizeInvalid)
                })?;
        }
        if byte_count > MAX_RUNTIME_PLANNING_RESPONSE_BYTES {
            return Err(RuntimeContractError::new(
                RuntimeContractCode::PlanningResponseSizeInvalid,
            ));
        }
        Ok(())
    }

    pub fn into_parts(
        self,
    ) -> (
        ProjectedArtifactReference,
        RuntimePlanningDocument,
        Option<CatalogProposal>,
        Option<ProposalPreview>,
    ) {
        (
            self.report,
            self.projection,
            self.proposal.map(|value| *value),
            self.preview,
        )
    }
}

fn planning_document_bytes(document: &serde_json::Value) -> RuntimeContractResult<Vec<u8>> {
    if !document.is_object() {
        return Err(RuntimeContractError::new(
            RuntimeContractCode::PlanningDocumentNotObject,
        ));
    }
    let bytes = serde_json::to_vec(document).map_err(|_| {
        RuntimeContractError::new(RuntimeContractCode::PlanningDocumentEncodeFailed)
    })?;
    if bytes.is_empty() || bytes.len() > MAX_RUNTIME_PLANNING_DOCUMENT_BYTES {
        return Err(RuntimeContractError::new(
            RuntimeContractCode::PlanningDocumentSizeInvalid,
        ));
    }
    Ok(bytes)
}

fn planning_result_bytes(value: &impl Serialize) -> RuntimeContractResult<usize> {
    serde_json::to_vec(value)
        .map(|bytes| bytes.len())
        .map_err(|_| RuntimeContractError::new(SharedCode::PlanningResultEncodeFailed))
}

fn validate_planning_documents(
    documents: &[(&RuntimePlanningDocument, RuntimePlanningDocumentKind)],
) -> RuntimeContractResult<()> {
    let mut total = 0_usize;
    for (document, kind) in documents {
        document.validate_kind(*kind)?;
        total = total.checked_add(document.byte_count()?).ok_or_else(|| {
            RuntimeContractError::new(RuntimeContractCode::PlanningRequestSizeInvalid)
        })?;
    }
    if total > MAX_RUNTIME_PLANNING_REQUEST_BYTES {
        return Err(RuntimeContractError::new(
            RuntimeContractCode::PlanningRequestSizeInvalid,
        ));
    }
    Ok(())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
/// Request data identifying the actual source frame; the Runtime resolves its committed binding.
pub struct InputFrameReference {
    pub frame_id: FrameId,
    pub width: u32,
    pub height: u32,
}

impl InputFrameReference {
    pub fn validate(&self) -> RuntimeContractResult<()> {
        if self.width == 0
            || self.height == 0
            || self.width > i32::MAX as u32
            || self.height > i32::MAX as u32
        {
            return Err(RuntimeContractError::new(
                RuntimeContractCode::InputFrameDimensionsInvalid,
            ));
        }
        Ok(())
    }
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum InputAction {
    Tap {
        x: i32,
        y: i32,
    },
    LongTap {
        x: i32,
        y: i32,
        duration_ms: u64,
    },
    Swipe {
        x1: i32,
        y1: i32,
        x2: i32,
        y2: i32,
        duration_ms: u64,
    },
    SingleTouchDragWithVerticalBrakeV1 {
        x1: i32,
        y1: i32,
        x2: i32,
        y2: i32,
        x3: i32,
        y3: i32,
        horizontal_duration_ms: u64,
        corner_hold_ms: u64,
        brake_distance_px: i32,
        brake_duration_ms: u64,
        slope_in: u8,
        slope_out: u8,
    },
    /// Workflow #406 (register §1.18): one press that passes through `points` in order and lifts
    /// at the last, inside the box `box_x`, `box_y`, `box_width`, `box_height`; segment `i` (from
    /// point `i` to point `i + 1`) takes `segment_duration_ms[i]`, and the touch holds
    /// `corner_hold_ms` at every inner point. Decodable since v0.12.0; since #406 T-3 (register
    /// §1.137) the kernel generates it from a `single_touch_path_drag_v1` click and every backend
    /// that performs segmented swipes performs it.
    SingleTouchPathDragV1 {
        box_x: i32,
        box_y: i32,
        box_width: i32,
        box_height: i32,
        points: Vec<InputPathPoint>,
        segment_duration_ms: Vec<u64>,
        corner_hold_ms: u64,
    },
    /// Workflow #308 SEL-L3b (register §1.58): one press at (`x1`, `y1`) dragged to (`x2`, `y2`)
    /// over `drag_duration_ms`, held still there for `pause_ms`, then moved to (`x3`, `y3`) over
    /// `brake_duration_ms` (the brake), and released. A drag without a brake has
    /// `brake_duration_ms` 0 and (`x3`, `y3`) equal to (`x2`, `y2`); one without a pause has
    /// `pause_ms` 0; it has at least one of the two, which end the drag without fling. Every
    /// point lies on the screen, `drag_duration_ms` is 1 to 60 000 and the other two durations are
    /// at most 60 000.
    SingleTouchDragWithPauseAndBrakeV1 {
        x1: i32,
        y1: i32,
        x2: i32,
        y2: i32,
        drag_duration_ms: u64,
        pause_ms: u64,
        x3: i32,
        y3: i32,
        brake_duration_ms: u64,
    },
    Key {
        key: String,
    },
    Text {
        text: String,
    },
    Reset,
}

/// One point of a single-touch path drag (Workflow #406).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct InputPathPoint {
    pub x: i32,
    pub y: i32,
}

/// A single-touch path drag (Workflow #406, register §1.18): the box lies on the screen and is
/// not empty; two to [`MAX_PATH_DRAG_POINTS`] points, each on the screen and inside the box;
/// one duration per segment, each within the input duration bound, and a corner hold within the
/// same bound.
fn validate_path_drag(
    (box_x, box_y, box_width, box_height): (i32, i32, i32, i32),
    points: &[InputPathPoint],
    segment_duration_ms: &[u64],
    corner_hold_ms: u64,
) -> RuntimeContractResult<()> {
    let (Some(box_end_x), Some(box_end_y)) =
        (box_x.checked_add(box_width), box_y.checked_add(box_height))
    else {
        return Err(RuntimeContractError::new(
            RuntimeContractCode::InvalidSegmentedSwipeContract,
        ));
    };
    if box_x < 0
        || box_y < 0
        || box_width <= 0
        || box_height <= 0
        || !(2..=MAX_PATH_DRAG_POINTS).contains(&points.len())
        || segment_duration_ms.len() + 1 != points.len()
    {
        return Err(RuntimeContractError::new(
            RuntimeContractCode::InvalidSegmentedSwipeContract,
        ));
    }
    for point in points {
        validate_point(point.x, point.y)?;
        if !(box_x..box_end_x).contains(&point.x) || !(box_y..box_end_y).contains(&point.y) {
            return Err(RuntimeContractError::new(
                RuntimeContractCode::InvalidInputCoordinate,
            ));
        }
    }
    for duration_ms in segment_duration_ms {
        validate_duration(*duration_ms)?;
    }
    if corner_hold_ms > MAX_INPUT_DURATION_MS {
        return Err(RuntimeContractError::new(
            RuntimeContractCode::InvalidInputDuration,
        ));
    }
    Ok(())
}

impl InputAction {
    pub fn validate(&self) -> RuntimeContractResult<()> {
        match self {
            Self::Tap { x, y } => validate_point(*x, *y),
            Self::LongTap { x, y, duration_ms } => {
                validate_point(*x, *y)?;
                validate_duration(*duration_ms)
            }
            Self::Swipe {
                x1,
                y1,
                x2,
                y2,
                duration_ms,
            } => {
                validate_point(*x1, *y1)?;
                validate_point(*x2, *y2)?;
                validate_duration(*duration_ms)
            }
            Self::SingleTouchDragWithVerticalBrakeV1 {
                x1,
                y1,
                x2,
                y2,
                x3,
                y3,
                horizontal_duration_ms,
                corner_hold_ms,
                brake_distance_px,
                brake_duration_ms,
                slope_in,
                slope_out,
            } => {
                validate_point(*x1, *y1)?;
                validate_point(*x2, *y2)?;
                validate_point(*x3, *y3)?;
                if *horizontal_duration_ms != SEGMENTED_SWIPE_HORIZONTAL_DURATION_MS
                    || *corner_hold_ms != SEGMENTED_SWIPE_CORNER_HOLD_MS
                    || *brake_distance_px != SEGMENTED_SWIPE_BRAKE_DISTANCE_PX
                    || *brake_duration_ms != SEGMENTED_SWIPE_BRAKE_DURATION_MS
                    || *slope_in != SEGMENTED_SWIPE_SLOPE_IN
                    || *slope_out != SEGMENTED_SWIPE_SLOPE_OUT
                    || *x3 != *x2
                    || y2.checked_sub(*brake_distance_px) != Some(*y3)
                {
                    return Err(RuntimeContractError::new(
                        RuntimeContractCode::InvalidSegmentedSwipeContract,
                    ));
                }
                Ok(())
            }
            Self::SingleTouchPathDragV1 {
                box_x,
                box_y,
                box_width,
                box_height,
                points,
                segment_duration_ms,
                corner_hold_ms,
            } => validate_path_drag(
                (*box_x, *box_y, *box_width, *box_height),
                points,
                segment_duration_ms,
                *corner_hold_ms,
            ),
            Self::SingleTouchDragWithPauseAndBrakeV1 {
                x1,
                y1,
                x2,
                y2,
                drag_duration_ms,
                pause_ms,
                x3,
                y3,
                brake_duration_ms,
            } => {
                validate_point(*x1, *y1)?;
                validate_point(*x2, *y2)?;
                validate_point(*x3, *y3)?;
                validate_duration(*drag_duration_ms)?;
                if *pause_ms > MAX_INPUT_DURATION_MS || *brake_duration_ms > MAX_INPUT_DURATION_MS {
                    return Err(RuntimeContractError::new(
                        RuntimeContractCode::InvalidInputDuration,
                    ));
                }
                // A brake moves the touch and takes time, or there is none; a drag with neither
                // a pause nor a brake is a plain swipe.
                let braked = *brake_duration_ms > 0;
                let brake_moves = (*x3, *y3) != (*x2, *y2);
                if braked != brake_moves || (*pause_ms == 0 && !braked) {
                    return Err(RuntimeContractError::new(
                        RuntimeContractCode::InvalidSegmentedSwipeContract,
                    ));
                }
                Ok(())
            }
            Self::Key { key } => {
                validate_bounded_text(key, MAX_INPUT_KEY_BYTES, RuntimeContractCode::InvalidKey)
            }
            Self::Text { text } => validate_bounded_text(
                text,
                MAX_INPUT_TEXT_BYTES,
                RuntimeContractCode::InvalidInputText,
            ),
            Self::Reset => Ok(()),
        }
    }

    pub const fn effect(&self) -> EffectDisposition {
        EffectDisposition::Performed
    }

    pub const fn event_action(&self) -> crate::EventAction {
        match self {
            Self::Tap { .. } => crate::EventAction::InputTap,
            Self::LongTap { .. } => crate::EventAction::InputLongTap,
            Self::Swipe { .. } => crate::EventAction::InputSwipe,
            Self::SingleTouchDragWithVerticalBrakeV1 { .. } => crate::EventAction::InputSwipe,
            Self::SingleTouchPathDragV1 { .. } => crate::EventAction::InputSwipe,
            Self::SingleTouchDragWithPauseAndBrakeV1 { .. } => crate::EventAction::InputSwipe,
            Self::Key { .. } => crate::EventAction::InputKey,
            Self::Text { .. } => crate::EventAction::InputText,
            Self::Reset => crate::EventAction::InputReset,
        }
    }
}

impl fmt::Debug for InputAction {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(match self {
            Self::Tap { .. } => "InputAction::Tap(<redacted-coordinates>)",
            Self::LongTap { .. } => "InputAction::LongTap(<redacted-coordinates>)",
            Self::Swipe { .. } => "InputAction::Swipe(<redacted-coordinates>)",
            Self::SingleTouchDragWithVerticalBrakeV1 { .. } => {
                "InputAction::SingleTouchDragWithVerticalBrakeV1(<redacted-coordinates>)"
            }
            Self::SingleTouchPathDragV1 { .. } => {
                "InputAction::SingleTouchPathDragV1(<redacted-coordinates>)"
            }
            Self::SingleTouchDragWithPauseAndBrakeV1 { .. } => {
                "InputAction::SingleTouchDragWithPauseAndBrakeV1(<redacted-coordinates>)"
            }
            Self::Key { .. } => "InputAction::Key(<redacted-key>)",
            Self::Text { .. } => "InputAction::Text(<redacted-text>)",
            Self::Reset => "InputAction::Reset",
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ApplicationLifecycleAction {
    Launch,
    Stop,
    Restart,
}

impl ApplicationLifecycleAction {
    pub const fn event_action(self) -> crate::EventAction {
        match self {
            Self::Launch => crate::EventAction::ApplicationLaunch,
            Self::Stop => crate::EventAction::ApplicationStop,
            Self::Restart => crate::EventAction::ApplicationRestart,
        }
    }
}

/// What emulator instance control did with the instance's configured startup package
/// (slice #316-B3): `none` when no package is configured for the instance or the action was
/// `stop`, `scheduled` when the host queued it for its own scheduling point (#411 A71: also
/// while a scheduling pause holds the instance; the package then runs after the resume).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StartupPackageDisposition {
    #[default]
    None,
    Scheduled,
}

/// #411 A50, A71: the scheduling pause that holds the startup package an operator's emulator
/// `start` or `restart` queued: the package's claim waits queued behind it as a gated entry and
/// runs after the resume (from A50 to A71 the package was not queued at all). The control's
/// answer carries it beside `startup_package: scheduled`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StartupPackageWithheld {
    /// The instance's own scheduling pause holds it.
    InstancePaused,
    /// The global scheduling pause holds every instance.
    SchedulingPaused,
}

/// One lifecycle action on the emulator instance itself (the provider's `control` surface),
/// distinct from the application lifecycle inside a running instance.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EmulatorInstanceAction {
    Start,
    Stop,
    Restart,
}

impl EmulatorInstanceAction {
    pub const fn event_action(self) -> crate::EventAction {
        match self {
            Self::Start => crate::EventAction::EmulatorInstanceStart,
            Self::Stop => crate::EventAction::EmulatorInstanceStop,
            Self::Restart => crate::EventAction::EmulatorInstanceRestart,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LeaseToken {
    owner_epoch: OwnerEpoch,
    lease_id: LeaseId,
    instance_id: InstanceId,
    holder_id: HolderId,
    expires_at_monotonic_ms: u64,
}

impl LeaseToken {
    pub fn new(
        owner_epoch: OwnerEpoch,
        lease_id: LeaseId,
        instance_id: InstanceId,
        holder_id: HolderId,
        expires_at_monotonic_ms: u64,
    ) -> RuntimeContractResult<Self> {
        let token = Self {
            owner_epoch,
            lease_id,
            instance_id,
            holder_id,
            expires_at_monotonic_ms,
        };
        token.validate()?;
        Ok(token)
    }

    pub fn validate(&self) -> RuntimeContractResult<()> {
        if self.expires_at_monotonic_ms == 0 {
            return Err(RuntimeContractError::new(
                RuntimeContractCode::InvalidLeaseExpiry,
            ));
        }
        Ok(())
    }

    pub const fn owner_epoch(&self) -> OwnerEpoch {
        self.owner_epoch
    }

    pub const fn lease_id(&self) -> LeaseId {
        self.lease_id
    }

    pub const fn instance_id(&self) -> InstanceId {
        self.instance_id
    }

    pub const fn holder_id(&self) -> HolderId {
        self.holder_id
    }

    pub const fn expires_at_monotonic_ms(&self) -> u64 {
        self.expires_at_monotonic_ms
    }
}

/// The original scheduler admission carried through one in-flight execution step.
/// The issuing bridge is constrained by the workspace issuer guard; Rust privacy
/// prevents field construction, but does not make an external crate a friend.
#[derive(Debug, PartialEq, Eq)]
pub struct FencedWrite {
    token: LeaseToken,
    connection_id: u64,
    step_id: std::num::NonZeroU64,
    purpose: FencedWritePurpose,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FencedWritePurpose {
    Business,
    ResourceClose,
}

impl FencedWrite {
    pub fn token(&self) -> &LeaseToken {
        &self.token
    }

    pub const fn connection_id(&self) -> u64 {
        self.connection_id
    }

    pub const fn step_id(&self) -> std::num::NonZeroU64 {
        self.step_id
    }

    pub const fn purpose(&self) -> FencedWritePurpose {
        self.purpose
    }
}

/// Cross-crate issuance bridge. Only the scheduler's two admission methods may
/// call this on the production graph; this is enforced by the issuer guard.
pub fn issue_fenced_write(
    token: LeaseToken,
    connection_id: u64,
    step_id: std::num::NonZeroU64,
    purpose: FencedWritePurpose,
) -> FencedWrite {
    FencedWrite {
        token,
        connection_id,
        step_id,
        purpose,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LeasePriority {
    Normal,
    High,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LeaseQueuePolicy {
    priority: LeasePriority,
    timeout_ms: u64,
}

impl LeaseQueuePolicy {
    pub fn new(priority: LeasePriority, timeout_ms: u64) -> RuntimeContractResult<Self> {
        let policy = Self {
            priority,
            timeout_ms,
        };
        policy.validate()?;
        Ok(policy)
    }

    pub fn validate(&self) -> RuntimeContractResult<()> {
        if self.timeout_ms == 0 || self.timeout_ms > MAX_LEASE_QUEUE_TIMEOUT_MS {
            return Err(RuntimeContractError::new(
                RuntimeContractCode::InvalidLeaseQueueTimeout,
            ));
        }
        Ok(())
    }

    pub const fn priority(self) -> LeasePriority {
        self.priority
    }

    pub const fn timeout_ms(self) -> u64 {
        self.timeout_ms
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LeaseQueueStatus {
    request_id: RequestId,
    instance_id: InstanceId,
    priority: LeasePriority,
    position: u32,
    deadline_monotonic_ms: u64,
    preempt_requested: bool,
}

impl LeaseQueueStatus {
    pub fn new(
        request_id: RequestId,
        instance_id: InstanceId,
        priority: LeasePriority,
        position: u32,
        deadline_monotonic_ms: u64,
        preempt_requested: bool,
    ) -> RuntimeContractResult<Self> {
        let status = Self {
            request_id,
            instance_id,
            priority,
            position,
            deadline_monotonic_ms,
            preempt_requested,
        };
        status.validate()?;
        Ok(status)
    }

    pub fn validate(&self) -> RuntimeContractResult<()> {
        if self.position == 0 || self.deadline_monotonic_ms == 0 {
            return Err(RuntimeContractError::new(
                RuntimeContractCode::InvalidLeaseQueueStatus,
            ));
        }
        Ok(())
    }

    pub const fn request_id(&self) -> RequestId {
        self.request_id
    }

    pub const fn instance_id(&self) -> InstanceId {
        self.instance_id
    }

    pub const fn priority(&self) -> LeasePriority {
        self.priority
    }

    pub const fn position(&self) -> u32 {
        self.position
    }

    pub const fn deadline_monotonic_ms(&self) -> u64 {
        self.deadline_monotonic_ms
    }

    pub const fn preempt_requested(&self) -> bool {
        self.preempt_requested
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RuntimeCaptureBackend {
    AdbScreencap,
    AdbScreencapEncode,
    AdbScreencapRawGzip,
    DroidcastRaw,
    NemuIpc,
    /// #402 RD-3: the scrcpy continuous stream (a handset's or, since #402 SCRCPY-EMU, an
    /// emulator's explicit choice).
    Scrcpy,
    /// Workflow #479 F-3a (`runtime-client` 13): an iOS handset's frame, one `acib screenshot`
    /// child per frame. Only a configured iOS handset's observation carries it; a reader whose
    /// `runtime-client` revision is below 13 refuses a receipt or a status that carries it.
    AcibScreenCapture,
    /// Workflow #515 ACIPB-WIRE (`runtime-client` 30): an Android handset's frame through ACIPB,
    /// one of its stream of frames since 0.12.195. Only the observation of an instance whose
    /// capture is `acipb` carries it; a reader whose `runtime-client` revision is below 30 refuses
    /// a receipt or a status that carries it.
    Acipb,
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ReadonlyObservation {
    width: u32,
    height: u32,
    verdict: RecognitionVerdict,
    capture_backend: RuntimeCaptureBackend,
    artifact: ProjectedArtifactReference,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ReadonlyFrame {
    width: u32,
    height: u32,
}

impl ReadonlyFrame {
    pub fn new(width: u32, height: u32) -> RuntimeContractResult<Self> {
        let frame = Self { width, height };
        frame.validate()?;
        Ok(frame)
    }

    pub fn validate(&self) -> RuntimeContractResult<()> {
        if self.width == 0 || self.height == 0 {
            return Err(RuntimeContractError::new(
                RuntimeContractCode::InvalidFrameDimensions,
            ));
        }
        Ok(())
    }

    pub const fn width(&self) -> u32 {
        self.width
    }

    pub const fn height(&self) -> u32 {
        self.height
    }
}

impl ReadonlyObservation {
    pub fn new(
        width: u32,
        height: u32,
        verdict: RecognitionVerdict,
        capture_backend: RuntimeCaptureBackend,
        artifact: ProjectedArtifactReference,
    ) -> RuntimeContractResult<Self> {
        let observation = Self {
            width,
            height,
            verdict,
            capture_backend,
            artifact,
        };
        observation.validate()?;
        Ok(observation)
    }

    pub fn validate(&self) -> RuntimeContractResult<()> {
        if self.width == 0 || self.height == 0 {
            return Err(RuntimeContractError::new(
                RuntimeContractCode::InvalidObservationDimensions,
            ));
        }
        if self.artifact.validate().is_err()
            || self.artifact.object_key().is_none()
            || self.artifact.kind() != ArtifactKind::CaptureFrame
            || self.artifact.media_type() != ArtifactMediaType::ImagePng
            || self.artifact.frame_id().is_none()
            || self.artifact.redaction_state() == ArtifactRedactionState::Pending
            || self.artifact.byte_count() > MAX_READONLY_OBSERVATION_ARTIFACT_BYTES
        {
            return Err(RuntimeContractError::new(
                RuntimeContractCode::InvalidObservationArtifact,
            ));
        }
        Ok(())
    }

    pub const fn width(&self) -> u32 {
        self.width
    }

    pub const fn height(&self) -> u32 {
        self.height
    }

    pub const fn verdict(&self) -> RecognitionVerdict {
        self.verdict
    }

    pub const fn capture_backend(&self) -> RuntimeCaptureBackend {
        self.capture_backend
    }

    pub const fn artifact(&self) -> &ProjectedArtifactReference {
        &self.artifact
    }
}

impl fmt::Debug for ReadonlyObservation {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("ReadonlyObservation")
            .field("width", &self.width)
            .field("height", &self.height)
            .field("verdict", &self.verdict)
            .field("capture_backend", &self.capture_backend)
            .field("artifact", &"<redacted-artifact-reference>")
            .finish()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CaptureSequenceSpec {
    frame_count: u16,
    interval_ms: u64,
}

impl CaptureSequenceSpec {
    pub fn new(frame_count: u16, interval_ms: u64) -> RuntimeContractResult<Self> {
        let spec = Self {
            frame_count,
            interval_ms,
        };
        spec.validate()?;
        Ok(spec)
    }

    pub fn validate(&self) -> RuntimeContractResult<()> {
        if self.frame_count == 0
            || self.frame_count > MAX_RUNTIME_CAPTURE_SEQUENCE_FRAMES
            || self.interval_ms > MAX_RUNTIME_CAPTURE_SEQUENCE_INTERVAL_MS
            || self.planned_wait_ms()? > MAX_RUNTIME_CAPTURE_SEQUENCE_WAIT_MS
        {
            return Err(RuntimeContractError::new(
                RuntimeContractCode::InvalidCaptureSequenceSpec,
            ));
        }
        Ok(())
    }

    pub const fn frame_count(&self) -> u16 {
        self.frame_count
    }

    pub const fn interval_ms(&self) -> u64 {
        self.interval_ms
    }

    pub fn planned_wait_ms(&self) -> RuntimeContractResult<u64> {
        u64::from(self.frame_count.saturating_sub(1))
            .checked_mul(self.interval_ms)
            .ok_or_else(|| {
                RuntimeContractError::new(RuntimeContractCode::CaptureSequenceWaitOverflow)
            })
    }
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CaptureSequence {
    spec: CaptureSequenceSpec,
    observations: Vec<ReadonlyObservation>,
}

impl CaptureSequence {
    pub fn new(
        spec: CaptureSequenceSpec,
        observations: Vec<ReadonlyObservation>,
    ) -> RuntimeContractResult<Self> {
        let sequence = Self { spec, observations };
        sequence.validate()?;
        Ok(sequence)
    }

    pub fn validate(&self) -> RuntimeContractResult<()> {
        self.spec.validate()?;
        if self.observations.len() != usize::from(self.spec.frame_count()) {
            return Err(RuntimeContractError::new(
                RuntimeContractCode::InvalidCaptureSequenceObservationCount,
            ));
        }
        let mut artifact_ids = BTreeSet::new();
        let mut frame_ids = BTreeSet::new();
        for observation in &self.observations {
            observation.validate()?;
            let artifact = observation.artifact();
            let frame_id = artifact.frame_id().ok_or_else(|| {
                RuntimeContractError::new(
                    RuntimeContractCode::InvalidCaptureSequenceArtifactIdentity,
                )
            })?;
            if !artifact_ids.insert(artifact.artifact_id) || !frame_ids.insert(*frame_id) {
                return Err(RuntimeContractError::new(
                    RuntimeContractCode::DuplicateCaptureSequenceArtifactIdentity,
                ));
            }
        }
        Ok(())
    }

    pub const fn spec(&self) -> CaptureSequenceSpec {
        self.spec
    }

    pub fn observations(&self) -> &[ReadonlyObservation] {
        &self.observations
    }
}

impl fmt::Debug for CaptureSequence {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("CaptureSequence")
            .field("spec", &self.spec)
            .field("observation_count", &self.observations.len())
            .finish()
    }
}

/// Whether an instance's default resource package is a package file or a package directory.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum InstanceResourcePackageKind {
    File,
    Directory,
}

/// The default resource package configured for an instance (slice #324-r1): the local path the
/// daemon admitted at startup. No digest is carried.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct InstanceResourcePackage {
    pub path: String,
    pub kind: InstanceResourcePackageKind,
}

/// The stuck-recovery ladder settings of an instance (slice #316-B4): `enabled` is its
/// `stuck_recovery`, `cooldown_secs` its `stuck_recovery_cooldown_secs` (`1..=86400`): at most
/// one ladder per instance per cool-down window. Workflow #387 D1c (M387 §2.1 row 18b): there is
/// no code default; an instance that names neither takes the `recovery_ladder` section's
/// `enabled` and `cooldown_secs` in effect.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct InstanceStuckRecovery {
    pub enabled: bool,
    pub cooldown_secs: u32,
}

impl InstanceStuckRecovery {
    pub const MAX_COOLDOWN_SECS: u32 = 86_400;

    pub fn validate(&self) -> RuntimeContractResult<()> {
        if !(1..=Self::MAX_COOLDOWN_SECS).contains(&self.cooldown_secs) {
            return Err(RuntimeContractError::new(
                RuntimeContractCode::InvalidStuckRecoveryCooldown,
            ));
        }
        Ok(())
    }
}

/// Workflow #390 九处-1 (board #390 comment 6095942731, item 1; coordinator's corrected ruling
/// 4, 2026-10-16): whether an instance's emulator runs, as the Runtime last read it, with the
/// time of that reading. The Runtime reads it from `MuMuManager info` at instance discovery (the
/// daemon's start and an on-demand `DiscoverInstances`) and from an emulator control (a
/// confirmed start or stop, and the state read after a failed control); it never polls for it.
/// `unknown` while it holds no reading: an instance that is not discovery-bound, or one whose
/// failed control left the state unsettled. It never defaults to `off`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "state", rename_all = "snake_case", deny_unknown_fields)]
pub enum EmulatorRunningState {
    On {
        observed_at_unix_ms: u64,
    },
    Off {
        observed_at_unix_ms: u64,
    },
    #[default]
    Unknown,
}

impl EmulatorRunningState {
    /// A reading taken at `observed_at_unix_ms`: `on` when the emulator runs, else `off`.
    pub const fn observed(running: bool, observed_at_unix_ms: u64) -> Self {
        if running {
            Self::On {
                observed_at_unix_ms,
            }
        } else {
            Self::Off {
                observed_at_unix_ms,
            }
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RuntimeInstanceStatus {
    instance_alias: String,
    instance_id: InstanceId,
    lease_active: bool,
    queued_request_count: u32,
    takeover_cooldown_active: bool,
    destructive_step_active: bool,
    preempt_requested: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    backend_provenance: Option<crate::ExecutionBackendProvenance>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    capabilities: Option<crate::EmulatorCapabilityProfile>,
    /// The configured ADB port that identifies the emulator instance in the ledger;
    /// absent for a serial-configured instance or one without an ADB target.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    adb_port: Option<u16>,
    /// The instance's configured default resource package; absent when none is configured.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    resource_package: Option<InstanceResourcePackage>,
    /// The game of the instance's configured policy identity (Workflow #308 slice 4a-2);
    /// absent when the host runs without policy inputs.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    game_id: Option<String>,
    /// The operator's scheduling pause of this instance (Workflow #191 ps1); absent when
    /// the instance is not paused. Persisted since Workflow #361 B1 and restored at the next
    /// start at revision 1 in the new owner epoch, at stage `released`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pause: Option<InstancePauseState>,
    /// Workflow #403: the instance's resource fence; absent when it is not fenced. An
    /// unconfirmed close of the instance's own resources fences it until a preparation's
    /// self-check proves the close.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    resource_fence: Option<InstanceResourceFence>,
    /// Workflow #437 G1 fix rounds 1 and 2 (register §1.433, `runtime-client` 10): the instance
    /// is a member of a device group of several whose device is held for another member's
    /// unconfirmed close; absent otherwise.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    device_held: Option<InstanceDeviceHeld>,
    /// Workflow #390 九处-1: the emulator's running state as the Runtime last read it; always
    /// answered, `{"state": "unknown"}` without a reading.
    #[serde(default)]
    emulator_state: EmulatorRunningState,
    /// #411 A35-S5: the instance's recovery ladder while it holds instead of climbing; absent
    /// otherwise.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    ladder_busy_hold: Option<InstanceLadderBusyHold>,
    /// Workflow #429 R-0 (register §1.213, `runtime-client` 3): what the instance does now,
    /// from memory; absent while it does nothing the vocabulary names. R-0b (§1.238, 0.12.36)
    /// fills every kind.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    activity: Option<InstanceActivity>,
    /// Workflow #429 R-7a (register §1.233, `runtime-client` 4): the instance's player hold;
    /// absent without one. R-7b fills it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    player_hold: Option<PlayerHoldState>,
    /// Workflow #429 R-7a: the instance's last accepted player hold operation of this owner
    /// epoch, from memory; it stays after the hold is gone. R-7b fills it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    player_hold_operation: Option<PlayerHoldOperation>,
    /// Workflow #429 R-7a (§2.6 O-7): the instance's control gates, filled only by
    /// `RuntimeControlPlaneStatus::with_derived_control` from this status's members; absent with
    /// no control gate. No method sets it. R-7b's host is the first to derive it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    control: Option<InstanceControl>,
    /// Workflow #489 AVAIL-1 (`runtime-client` 14): the instance is unavailable by its device
    /// self-check, and how it is probed again; absent otherwise. A reader whose `max` is below 14
    /// refuses a status that carries it, so Runtime 0.12.76 fills it for no instance (fix round 1,
    /// the coordinator's ruling): every reader built from 0.12.76 on decodes it, and the release
    /// whose Runtime first answers it raises `runtime-client`'s `min` to 14.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    unavailable: Option<InstanceUnavailable>,
    /// Workflow #526 standby read (`runtime-client` 53): how the instance's standby stands, from
    /// memory; absent unless the `Status` asked for it, and then there for every instance, or for none
    /// when `RuntimeControlPlaneStatus::standby_unread` says why.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    standby: Option<InstanceStandby>,
}

/// Workflow #403: why and since when an instance is fenced, and whether it waits for a person.
/// The fenced instance gets no new dispatch; the recovery ladder, or a person's resume,
/// emulator restart or self-check, lifts the fence only through a preparation whose self-check
/// passes. `awaiting_person` is set once the ladder ended without that proof, or when none
/// could start; `person_wait` then says since when and how its periodic self-check stands.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct InstanceResourceFence {
    /// The code of the unconfirmed failure that fenced the instance.
    pub cause: crate::outcome::CodeStr,
    pub since_unix_ms: u64,
    pub awaiting_person: bool,
    /// #411 A38: present exactly while the instance waits for a person: since when, and its
    /// periodic self-check (the recheck).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub person_wait: Option<InstanceFencePersonWait>,
}

/// #411 A38: a fenced instance's wait for a person. While it waits, the Runtime runs the
/// instance's self-check every `recovery_ladder.fence_recheck.interval_ms`, at most
/// `recovery_ladder.fence_recheck.max_attempts` times; a passing one lifts the fence as a
/// person's self-check does.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct InstanceFencePersonWait {
    /// When the instance began to wait for a person.
    pub since_unix_ms: u64,
    /// The rechecks started in this wait, a running one included.
    pub recheck_attempts: u32,
    /// The most rechecks of one wait, `max_attempts` in effect (0: the recheck is off).
    pub recheck_max_attempts: u32,
    /// When the next recheck is due; absent while one runs, once the last one has run, and
    /// while the recheck is off.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub next_recheck_unix_ms: Option<u64>,
}

/// Workflow #489 AVAIL-1 (`contracts/scheduling/README.md`, "An unavailable instance is probed
/// again"; `runtime-client` revision 14): an instance its device self-check made unavailable to
/// the scheduler (a self-check that did not pass, or one not made again since its facts were
/// dropped), while no fence, device link or device state holds it: since when, why, and how the
/// Runtime probes it again (its device self-check only, at growing intervals). Memory only: a
/// restart starts it again from the instance's next entry. Absent for every available instance.
/// Declared, not answered: Runtime 0.12.76 sends it for no instance (fix round 1).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct InstanceUnavailable {
    /// When the instance entered the probes' set (UNAVAIL-SINCE: its first failing step, not an
    /// earlier withdrawal of the gate).
    pub since_unix_ms: u64,
    /// The code of the failed self-check that made it unavailable, when one named a code
    /// (`paired_backend_open_failed`, …); absent for a self-check not made yet.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cause: Option<crate::outcome::CodeStr>,
    /// The probes started since it became unavailable, a running one included.
    pub probes: u32,
    /// When the latest probe ended; absent before the first.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_probe_unix_ms: Option<u64>,
    /// When the next probe is due: the next interval's end, or the end of the cool-down that
    /// holds a recovery back when that comes first; absent while a probe is queued or runs.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub next_probe_unix_ms: Option<u64>,
    /// The unavailability lasted `scheduling.unavailable_probe.attention_after_ms`: it was brought
    /// to a person's attention (`instance_unavailable_awaiting_person`).
    pub awaiting_person: bool,
}

/// #411 A35-S5 (design `a35-design.md` §5.1 S5, Q7): a recovery ladder of the instance that
/// holds instead of climbing, while its hold waits: what it waits for, how long it has held and
/// its limit. Memory only: the ladder's own state, read at the status read.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct InstanceLadderBusyHold {
    pub kind: LadderBusyHoldKind,
    /// The time held at the read: since the climb's first hold of this kind began, on the
    /// Runtime clock, the reruns between holds included.
    pub held_ms: u64,
    /// The configured limit of the kind's holds in one climb (`max_wait_ms`).
    pub limit_ms: u64,
}

/// #411 A35-S5: what a holding ladder waits for, a closed vocabulary. `busy_outcome`: a rung
/// run ended on a mapping its package marks `busy` (`recovery_ladder.busy.outcome.*`);
/// `screen_changing`: the screen still changed after a return-home failure
/// (`recovery_ladder.busy.screen.*`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LadderBusyHoldKind {
    BusyOutcome,
    ScreenChanging,
}

/// Workflow #437 G1 fix round 1 (register §1.433; `contracts/device-group.md`, "A failure stays
/// where it belongs"): why a member of a device group of several is given no device while another
/// member's fence holds it. `device_group_wait` is the word the member's dispatch waits with
/// (`device_group_waiting`), `alias` the member the device is held for. Memory only: read from the
/// fences at the status read. Interface anchor `runtime-client` revision 10
/// (contracts/component-interfaces.md): a reader of 9 or lower refuses a status that carries it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct InstanceDeviceHeld {
    pub device_group_wait: DeviceHeldWait,
    pub alias: String,
}

/// The cause of an [`InstanceDeviceHeld`], spelled as the word of the vocabulary
/// `device_group_wait` that the dispatch gives for it. `close_unconfirmed`: the other member's
/// fence met an unconfirmed close of its own resources, and the device is held for it until that
/// fence is lifted.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DeviceHeldWait {
    CloseUnconfirmed,
}

impl RuntimeInstanceStatus {
    pub fn new(
        instance_alias: impl Into<String>,
        instance_id: InstanceId,
        lease_active: bool,
        queued_request_count: u32,
        takeover_cooldown_active: bool,
        destructive_step_active: bool,
        preempt_requested: bool,
    ) -> RuntimeContractResult<Self> {
        let status = Self {
            instance_alias: instance_alias.into(),
            instance_id,
            lease_active,
            queued_request_count,
            takeover_cooldown_active,
            destructive_step_active,
            preempt_requested,
            backend_provenance: None,
            capabilities: None,
            adb_port: None,
            resource_package: None,
            game_id: None,
            pause: None,
            resource_fence: None,
            device_held: None,
            emulator_state: EmulatorRunningState::Unknown,
            ladder_busy_hold: None,
            activity: None,
            player_hold: None,
            player_hold_operation: None,
            control: None,
            unavailable: None,
            standby: None,
        };
        status.validate()?;
        Ok(status)
    }

    pub fn validate(&self) -> RuntimeContractResult<()> {
        validate_instance_alias(&self.instance_alias)?;
        if let Some(game_id) = &self.game_id {
            validate_bounded_text(
                game_id,
                MAX_STATUS_GAME_ID_BYTES,
                RuntimeContractCode::InvalidRuntimeStatusGame,
            )?;
        }
        if let Some(pause) = &self.pause {
            pause.validate()?;
        }
        if self.capabilities.is_some() && self.backend_provenance.is_none() {
            return Err(RuntimeContractError::new(
                RuntimeContractCode::RuntimeCapabilitiesProvenanceMissing,
            ));
        }
        if (self.destructive_step_active || self.preempt_requested) && !self.lease_active {
            return Err(RuntimeContractError::new(
                RuntimeContractCode::InvalidRuntimeInstanceStatus,
            ));
        }
        if self.lease_active && self.takeover_cooldown_active {
            return Err(RuntimeContractError::new(
                RuntimeContractCode::InvalidRuntimeInstanceStatus,
            ));
        }
        // Workflow #429 R-7a: the player hold and its record keep their own shapes.
        self.validate_player_hold()?;
        Ok(())
    }

    pub fn instance_alias(&self) -> &str {
        &self.instance_alias
    }

    pub const fn instance_id(&self) -> InstanceId {
        self.instance_id
    }

    pub const fn lease_active(&self) -> bool {
        self.lease_active
    }

    pub const fn queued_request_count(&self) -> u32 {
        self.queued_request_count
    }

    pub const fn takeover_cooldown_active(&self) -> bool {
        self.takeover_cooldown_active
    }

    pub const fn destructive_step_active(&self) -> bool {
        self.destructive_step_active
    }

    pub const fn preempt_requested(&self) -> bool {
        self.preempt_requested
    }

    pub fn with_backend_metadata(
        mut self,
        provenance: crate::ExecutionBackendProvenance,
        capabilities: Option<crate::EmulatorCapabilityProfile>,
    ) -> Self {
        self.backend_provenance = Some(provenance);
        self.capabilities = capabilities;
        self
    }

    pub const fn backend_provenance(&self) -> Option<crate::ExecutionBackendProvenance> {
        self.backend_provenance
    }

    pub fn capabilities(&self) -> Option<&crate::EmulatorCapabilityProfile> {
        self.capabilities.as_ref()
    }

    pub const fn with_adb_port(mut self, adb_port: Option<u16>) -> Self {
        self.adb_port = adb_port;
        self
    }

    pub const fn adb_port(&self) -> Option<u16> {
        self.adb_port
    }

    pub fn with_resource_package(
        mut self,
        resource_package: Option<InstanceResourcePackage>,
    ) -> Self {
        self.resource_package = resource_package;
        self
    }

    pub const fn resource_package(&self) -> Option<&InstanceResourcePackage> {
        self.resource_package.as_ref()
    }

    pub fn with_game_id(mut self, game_id: Option<String>) -> RuntimeContractResult<Self> {
        self.game_id = game_id;
        self.validate()?;
        Ok(self)
    }

    pub fn game_id(&self) -> Option<&str> {
        self.game_id.as_deref()
    }

    pub fn with_pause(mut self, pause: Option<InstancePauseState>) -> RuntimeContractResult<Self> {
        self.pause = pause;
        self.validate()?;
        Ok(self)
    }

    pub const fn pause(&self) -> Option<&InstancePauseState> {
        self.pause.as_ref()
    }

    /// Workflow #403: this status with the instance's resource fence.
    pub fn with_resource_fence(mut self, resource_fence: Option<InstanceResourceFence>) -> Self {
        self.resource_fence = resource_fence;
        self
    }

    pub const fn resource_fence(&self) -> Option<&InstanceResourceFence> {
        self.resource_fence.as_ref()
    }

    /// Workflow #437 G1 fix round 1: this status with the member its device is held for.
    pub fn with_device_held(mut self, device_held: Option<InstanceDeviceHeld>) -> Self {
        self.device_held = device_held;
        self
    }

    pub const fn device_held(&self) -> Option<&InstanceDeviceHeld> {
        self.device_held.as_ref()
    }

    /// Workflow #390 九处-1: this status with the emulator's running state as the Runtime last
    /// read it.
    pub const fn with_emulator_state(mut self, emulator_state: EmulatorRunningState) -> Self {
        self.emulator_state = emulator_state;
        self
    }

    pub const fn emulator_state(&self) -> EmulatorRunningState {
        self.emulator_state
    }

    /// #411 A35-S5: this status with the instance's holding recovery ladder.
    pub const fn with_ladder_busy_hold(
        mut self,
        ladder_busy_hold: Option<InstanceLadderBusyHold>,
    ) -> Self {
        self.ladder_busy_hold = ladder_busy_hold;
        self
    }

    pub const fn ladder_busy_hold(&self) -> Option<&InstanceLadderBusyHold> {
        self.ladder_busy_hold.as_ref()
    }

    /// Workflow #429 R-0: this status with what the instance does now.
    pub fn with_activity(mut self, activity: Option<InstanceActivity>) -> Self {
        self.activity = activity;
        self
    }

    pub const fn activity(&self) -> Option<&InstanceActivity> {
        self.activity.as_ref()
    }

    /// Workflow #489 AVAIL-1: this status with the instance's unavailability by its device
    /// self-check.
    pub fn with_unavailable(mut self, unavailable: Option<InstanceUnavailable>) -> Self {
        self.unavailable = unavailable;
        self
    }

    pub const fn unavailable(&self) -> Option<&InstanceUnavailable> {
        self.unavailable.as_ref()
    }

    /// Workflow #526 standby read: this status with how the instance's standby stands.
    pub fn with_standby(mut self, standby: Option<InstanceStandby>) -> Self {
        self.standby = standby;
        self
    }

    pub const fn standby(&self) -> Option<&InstanceStandby> {
        self.standby.as_ref()
    }
}

/// One registered handset instance, including an unbound one. The key is the installation's
/// fingerprint, never a serial. Both nullable fields must be present: a missing field is not
/// evidence that an instance has no group or no binding.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RuntimeHandsetBinding {
    pub instance_id: InstanceId,
    pub instance_alias: String,
    pub system: crate::DeviceSystem,
    #[serde(deserialize_with = "Deserialize::deserialize")]
    pub device_group: Option<String>,
    #[serde(deserialize_with = "Deserialize::deserialize")]
    pub device_key: Option<String>,
}

impl fmt::Debug for RuntimeHandsetBinding {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("RuntimeHandsetBinding")
            .field("instance_id", &self.instance_id)
            .field("instance_alias", &self.instance_alias)
            .field("system", &self.system)
            .field("device_group", &self.device_group)
            .field("bound", &self.device_key.is_some())
            .finish()
    }
}

/// The member can be absent, but if present it must be an array, never null.
fn read_handset_bindings<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<Box<[RuntimeHandsetBinding]>>, D::Error> {
    Box::<[RuntimeHandsetBinding]>::deserialize(deserializer).map(Some)
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RuntimeControlPlaneStatus {
    owner_epoch: OwnerEpoch,
    instances: Vec<RuntimeInstanceStatus>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    source: Option<crate::RuntimeStateSource>,
    /// The operator's global scheduling pause (Workflow #191 ps1); absent when scheduling is
    /// not globally paused. Persisted since Workflow #361 B1 and restored at the next start at
    /// revision 1 in the new owner epoch.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    scheduling_pause: Option<SchedulingPauseState>,
    /// Workflow #432 AGT-1b (`contracts/agent-wake.md`, `runtime-client` 5): the delivery of the
    /// Runtime's messages, from memory; absent with no `agent_wake` section.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    agent_wake: Option<AgentWakeStatus>,
    /// Workflow #511 HOSTDESK-1 (since 0.12.114, `runtime-client` 18): where the emulator host
    /// program runs, one bounded read made for this answer; absent where the provider has no
    /// emulator host to read. FGBG-1 (`runtime-client` [18, 25]): on a connection bound to `ui`
    /// (or `via` the UI) the Runtime's latest read, absent until it made one; on any other bound
    /// connection a read made for this answer; `pending_move` only when the `Status` asked it. Boxed
    /// (HOSTDESK-2): the member grew with the read's sides and the setting, and inline it would
    /// make this status, and so the observed-state fact that carries it, far larger than that
    /// fact's other variants; the wire is the same.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    emulator_host: Option<Box<EmulatorHostStatus>>,
    /// Revision 50: absent unless asked; an empty array means there are no registered handsets.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "read_handset_bindings"
    )]
    handset_bindings: Option<Box<[RuntimeHandsetBinding]>>,
    /// Workflow #526 standby read (`runtime-client` 53): why no instance has its `standby` though the
    /// `Status` asked for it; absent when they have it, and when the `Status` did not ask.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    standby_unread: Option<StandbyUnread>,
    /// Workflow #429 R-7a (§2.6 O-7 2): `with_derived_control` was called, so a later change of a
    /// member derives `control` again. Not on the wire and not part of equality: a status read
    /// back equals the one written.
    #[serde(skip)]
    control_derived: bool,
}

/// Equality of the wire members only (`control_derived` says how the value was built).
impl PartialEq for RuntimeControlPlaneStatus {
    fn eq(&self, other: &Self) -> bool {
        self.owner_epoch == other.owner_epoch
            && self.instances == other.instances
            && self.source == other.source
            && self.scheduling_pause == other.scheduling_pause
            && self.agent_wake == other.agent_wake
            && self.emulator_host == other.emulator_host
            && self.handset_bindings == other.handset_bindings
            && self.standby_unread == other.standby_unread
    }
}

impl Eq for RuntimeControlPlaneStatus {}

impl RuntimeControlPlaneStatus {
    pub fn with_source(mut self, source: crate::RuntimeStateSource) -> RuntimeContractResult<Self> {
        source.validate().map_err(|_| {
            RuntimeContractError::new(RuntimeContractCode::InvalidRuntimeStateSource)
        })?;
        self.source = Some(source);
        Ok(self)
    }

    pub fn source(&self) -> Option<&crate::RuntimeStateSource> {
        self.source.as_ref()
    }
    pub fn new(
        owner_epoch: OwnerEpoch,
        mut instances: Vec<RuntimeInstanceStatus>,
    ) -> RuntimeContractResult<Self> {
        instances.sort_by(|left, right| left.instance_alias.cmp(&right.instance_alias));
        let status = Self {
            owner_epoch,
            instances,
            source: None,
            scheduling_pause: None,
            agent_wake: None,
            emulator_host: None,
            handset_bindings: None,
            standby_unread: None,
            control_derived: false,
        };
        status.validate()?;
        Ok(status)
    }

    /// Workflow #432 AGT-1b: the delivery of the Runtime's messages.
    #[must_use]
    pub fn with_agent_wake(mut self, agent_wake: Option<AgentWakeStatus>) -> Self {
        self.agent_wake = agent_wake;
        self
    }

    pub const fn agent_wake(&self) -> Option<&AgentWakeStatus> {
        self.agent_wake.as_ref()
    }

    /// Workflow #511 HOSTDESK-1: where the emulator host program runs, as one read found it.
    #[must_use]
    pub fn with_emulator_host(mut self, emulator_host: Option<EmulatorHostStatus>) -> Self {
        self.emulator_host = emulator_host.map(Box::new);
        self
    }

    pub fn emulator_host(&self) -> Option<&EmulatorHostStatus> {
        self.emulator_host.as_deref()
    }

    /// Workflow #526 standby read (revision 53): this status with the standby of each of its
    /// instances, by instance id.
    #[must_use]
    pub fn with_standby(mut self, mut standbys: BTreeMap<InstanceId, InstanceStandby>) -> Self {
        for instance in &mut self.instances {
            instance.standby = standbys.remove(&instance.instance_id);
        }
        self.standby_unread = None;
        self
    }

    /// Workflow #526 standby read (revision 53): this status with no instance's standby, though it
    /// was asked for, and why.
    #[must_use]
    pub fn with_standby_unread(mut self, unread: StandbyUnread) -> Self {
        for instance in &mut self.instances {
            instance.standby = None;
        }
        self.standby_unread = Some(unread);
        self
    }

    pub const fn standby_unread(&self) -> Option<StandbyUnread> {
        self.standby_unread
    }

    /// The handset subset of this same registry read, ordered by instance alias.
    pub fn with_handset_bindings(
        mut self,
        mut rows: Vec<RuntimeHandsetBinding>,
    ) -> RuntimeContractResult<Self> {
        rows.sort_by(|left, right| left.instance_alias.cmp(&right.instance_alias));
        self.validate_handset_bindings(&rows)?;
        self.handset_bindings = Some(rows.into_boxed_slice());
        Ok(self)
    }

    pub fn handset_bindings(&self) -> Option<&[RuntimeHandsetBinding]> {
        self.handset_bindings.as_deref()
    }

    fn validate_handset_bindings(
        &self,
        rows: &[RuntimeHandsetBinding],
    ) -> RuntimeContractResult<()> {
        let invalid =
            || RuntimeContractError::new(RuntimeContractCode::InvalidRuntimeStatusRegistry);
        let mut instances = self.instances.iter();
        let mut groups = BTreeMap::new();
        let mut devices = BTreeMap::new();
        for row in rows {
            // The registry is sorted and unique. Walking it once also rejects duplicate and
            // out-of-order rows, including an alias paired with another instance's id.
            let instance = instances
                .find(|instance| instance.instance_alias == row.instance_alias)
                .ok_or_else(invalid)?;
            if instance.instance_id != row.instance_id
                || instance.backend_provenance
                    != Some(crate::ExecutionBackendProvenance::PhysicalDevice)
            {
                return Err(invalid());
            }
            // As at assembly, a group of several shares one bound phone; two groups never do.
            let group = row.device_group.as_deref();
            let key = row.device_key.as_deref();
            if let Some(name) = group {
                if name.len() > 64 || validate_instance_alias(name).is_err() {
                    return Err(invalid());
                }
                if let Some(previous) = groups.insert(name, (row.system, key))
                    && (key.is_none() || previous != (row.system, key))
                {
                    return Err(invalid());
                }
            }
            if let Some(key) = key {
                if !crate::device_key_valid(key) {
                    return Err(invalid());
                }
                if let Some(previous) = devices.insert((row.system.as_str(), key), group)
                    && (group.is_none() || previous != group)
                {
                    return Err(invalid());
                }
            }
        }
        Ok(())
    }

    /// Workflow #429 R-7a (§2.6 O-7 2): a status whose `control` was derived derives it again,
    /// so calling this after `with_derived_control` cannot leave a stale `control`.
    pub fn with_scheduling_pause(
        mut self,
        scheduling_pause: Option<SchedulingPauseState>,
    ) -> RuntimeContractResult<Self> {
        self.scheduling_pause = scheduling_pause;
        self.derive_control_again();
        self.validate()?;
        Ok(self)
    }

    pub const fn scheduling_pause(&self) -> Option<&SchedulingPauseState> {
        self.scheduling_pause.as_ref()
    }

    pub fn validate(&self) -> RuntimeContractResult<()> {
        if let Some(source) = &self.source {
            source.validate().map_err(|_| {
                RuntimeContractError::new(RuntimeContractCode::InvalidRuntimeStateSource)
            })?;
        }
        if let Some(pause) = &self.scheduling_pause {
            pause.validate()?;
        }
        let mut aliases = BTreeSet::new();
        let mut instance_ids = BTreeSet::new();
        let mut previous_alias = None;
        for instance in &self.instances {
            instance.validate()?;
            if !aliases.insert(instance.instance_alias.as_str())
                || !instance_ids.insert(instance.instance_id)
                || previous_alias.is_some_and(|previous| previous >= instance.instance_alias())
            {
                return Err(RuntimeContractError::new(
                    RuntimeContractCode::InvalidRuntimeStatusRegistry,
                ));
            }
            previous_alias = Some(instance.instance_alias());
        }
        if let Some(rows) = self.handset_bindings() {
            self.validate_handset_bindings(rows)?;
        }
        // Workflow #429 R-7a (§2.6 O-7 5): a `control` read in agrees with the members; the
        // check sits here because the global pause is a top-level member.
        self.validate_control()?;
        Ok(())
    }

    pub const fn owner_epoch(&self) -> OwnerEpoch {
        self.owner_epoch
    }

    pub fn instances(&self) -> &[RuntimeInstanceStatus] {
        &self.instances
    }
}

/// What an operator scheduling pause covers (Workflow #191 ps1): every policy dispatch, or the
/// policy dispatches of one registered physical instance. The two scopes hold their own state
/// and revision and never imply each other.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum SchedulingPauseScope {
    Global,
    Instance { instance_alias: String },
}

impl SchedulingPauseScope {
    pub fn validate(&self) -> RuntimeContractResult<()> {
        match self {
            Self::Global => Ok(()),
            Self::Instance { instance_alias } => validate_instance_alias(instance_alias),
        }
    }

    pub fn instance_alias(&self) -> Option<&str> {
        match self {
            Self::Global => None,
            Self::Instance { instance_alias } => Some(instance_alias),
        }
    }
}

/// The pause a conditional `ResumeScheduling` may lift (Workflow #338 R4): the owner epoch the
/// caller saw it in and the revision of its scope then. The host compares both with its own
/// under the pause table's lock and refuses a resume of any other pause.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SchedulingPauseExpectation {
    pub owner_epoch: OwnerEpoch,
    pub revision: u64,
}

impl SchedulingPauseExpectation {
    pub fn validate(&self) -> RuntimeContractResult<()> {
        if self.revision == 0 {
            return Err(RuntimeContractError::new(
                RuntimeContractCode::InvalidSchedulingPauseExpectation,
            ));
        }
        Ok(())
    }
}

/// The in-flight contained runs an instance pause drained: `finished` ended on their own,
/// `cancelled` were asked to stop after the drain timeout (`contained_task_paused`). HOLD-WAIT: only
/// a person's pause (`stand`) asks a run to stop, so a tool's hold's `cancelled` is always 0.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SchedulingDrainSummary {
    pub finished: u32,
    pub cancelled: u32,
}

/// The connection self-check an instance resume reports (Workflow #191 ps2), projected from the
/// backend open reports of the resume's own reconnect. A side is `ok` only when that open
/// verified it: its open status and its check (`capture_check`, `input_check`) passed. A side
/// without a report of this reconnect (the preparation lease was refused, the close of a
/// session the instance still held failed, or an open failed before reaching that side)
/// reports `ok: false` with no values.
/// `failure_code` is the device code of a failed reconnect verbatim (for example
/// `capture_backend_open_failed`); a failed self-check never rolls the resume back. Since
/// Workflow #317 sc3 the reconnect is the host's preparation phase, which also answers
/// `SelfCheckInstance` with this shape; a preparation that could not take its lease reports
/// the scheduler code (for example `lease_transfer_not_safe`) with both sides `ok: false`.
/// #480 PG-2c: a person's resume of a pause in `draining` or `paused` runs no reconnect (the
/// session was never closed) and reports both sides `ok: false` with no values (no report of a
/// reconnect) and no `failure_code`, which names only a reconnect that failed; that no reconnect
/// ran is said by the receipt's outcome (`scheduling_resume_without_reconnect` as the success
/// code's cause), not by this shape alone.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SchedulingResumeSelfCheck {
    pub capture: SchedulingResumeCaptureCheck,
    pub touch: SchedulingResumeTouchCheck,
    pub failure_code: Option<String>,
}

/// The capture side of [`SchedulingResumeSelfCheck`]: the opened frame size and the capture
/// backend the open selected.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SchedulingResumeCaptureCheck {
    pub ok: bool,
    pub width: Option<u32>,
    pub height: Option<u32>,
    pub capture_backend: Option<String>,
}

/// The touch side of [`SchedulingResumeSelfCheck`]: the touch backend the open selected and the
/// bounds its connection reported (the input geometry, else the handshake limits). The check is
/// read back from the connection; it sends no touch, so `invasive` is always `false`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SchedulingResumeTouchCheck {
    pub ok: bool,
    pub backend: Option<String>,
    pub max_x: Option<i32>,
    pub max_y: Option<i32>,
    pub invasive: bool,
}

impl SchedulingResumeSelfCheck {
    pub fn validate(&self) -> RuntimeContractResult<()> {
        let backend_name = |value: &str| {
            !value.is_empty()
                && value.len() <= 64
                && value
                    .bytes()
                    .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'-'))
        };
        let (capture, touch) = (&self.capture, &self.touch);
        if capture.width.is_some() != capture.height.is_some()
            || capture.width == Some(0)
            || capture.height == Some(0)
            || capture
                .capture_backend
                .as_deref()
                .is_some_and(|value| !backend_name(value))
            || touch.max_x.is_some() != touch.max_y.is_some()
            || touch.max_x.is_some_and(|value| value <= 0)
            || touch.max_y.is_some_and(|value| value <= 0)
            || touch
                .backend
                .as_deref()
                .is_some_and(|value| !backend_name(value))
            || touch.invasive
            || self
                .failure_code
                .as_deref()
                .is_some_and(|code| validate_scheduling_pause_reason(code).is_err())
        {
            return Err(RuntimeContractError::new(
                RuntimeContractCode::InvalidSchedulingResumeSelfcheck,
            ));
        }
        Ok(())
    }
}

/// Where a per-instance pause stands: its in-flight runs are still draining (a), none is left
/// (b), or its device session is closed and the device handed back (c, Workflow #191 ps2).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum InstancePauseStage {
    Draining,
    Paused,
    Released,
}

/// #480 PG-2c (register §1.472): the stage is also the vocabulary `instance_pause_stage`, the
/// value `pause_stage` of `scheduling_pause_standing`, `scheduling_pause_kept_at_shutdown` and
/// `scheduling_pause_lifted_by_resume`.
impl crate::outcome::VocabularyToken for InstancePauseStage {
    const VOCABULARY: &'static str = "instance_pause_stage";

    fn token(self) -> &'static str {
        match self {
            Self::Draining => "draining",
            Self::Paused => "paused",
            Self::Released => "released",
        }
    }
}

/// #480 PG-2c (register §1.472; `runtime-client` 12; `contracts/scheduling-pause.md`, "Two
/// modes"): what an instance pause does when something is still in the way at the end of its
/// caller's time. A person's pause stands: it is never lifted by the Runtime, its request answers
/// at the end of the caller's time with what is in the way, and the host carries the rest of its
/// stages on by itself. A tool's hold (the rescue module's, the recording's) is quiet or nothing: as
/// before 0.12.72, anything still in the way past the grace fails it and lifts it, and a shutdown
/// lifts it. HOLD-WAIT (`runtime-client` 24): a tool's hold asks no run to stop; it waits for the
/// runs in flight to end on their own, and one still in flight at the end of its caller's time fails
/// it (`scheduling_pause_drain_incomplete`) and lifts it, the run going on. The two words are those
/// of revision 12. Absent from a request, the member is `stand`. A global pause has no stages, so
/// the mode changes nothing for it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SchedulingPauseMode {
    /// A person's or an agent's pause (the console, the Lab's `pause` and MCP).
    #[default]
    Stand,
    /// A tool's hold: the rescue module's holds and the recording's hold.
    QuietOrLift,
}

impl SchedulingPauseMode {
    /// The mode's spelling on the wire.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Stand => "stand",
            Self::QuietOrLift => "quiet_or_lift",
        }
    }
}

/// #480 PG-2c (register §1.472; `runtime-client` 12): what is still in the way of an instance
/// pause's stages, a closed list (vocabulary `pause_obstacle`, the value `in_the_way` of
/// `scheduling_pause_standing`; the status member `InstancePauseState::in_the_way`). One word per
/// thing a reader can tell apart; each is read from the host's own state at that moment.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PauseObstacle {
    /// A contained run of the instance is still in flight (a client's, a policy dispatch's or a
    /// package the host started itself); past the drain a person's pause asked it to stop at its
    /// next checkpoint (HOLD-WAIT: a tool's hold asks it nothing and waits for its end).
    ContainedRun,
    /// A policy run the instance's worker still holds, from its hand-off to its settlement.
    PolicyRun,
    /// A lease of another party holds the instance (a client's lease, a direct run, an operator's
    /// control, a Lab operation, a self-check).
    Lease,
    /// The Runtime's own automatic emulator start: its claim holds the instance's key, or its Start
    /// was committed before the pause was recorded.
    AutomaticStart,
    /// The Runtime's own stuck-recovery ladder holds the instance's key.
    RecoveryLadder,
    /// An entry queued for the instance that the pause does not hold back (a client's or an
    /// operator's claim).
    QueuedEntry,
    /// A client owes the instance its reset after a run of its ended cancelled.
    ClientReset,
    /// Outside the multi-Nemu gate, the dedicated lease of the session close was refused (another
    /// member's entry ahead, a takeover cooldown, a holder); the close is tried again.
    CloseRefused,
    /// Outside the multi-Nemu gate, the session close could not be confirmed and fenced the
    /// instance; it is not tried again: a person's resume reconnects the instance.
    CloseUnconfirmed,
    /// #480 PG-2c fix round 1: the last check of the pause's stages failed with a failure that is
    /// not fatal; it is tried again.
    CheckFailed,
}

impl PauseObstacle {
    /// The word's spelling on the wire.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::ContainedRun => "contained_run",
            Self::PolicyRun => "policy_run",
            Self::Lease => "lease",
            Self::AutomaticStart => "automatic_start",
            Self::RecoveryLadder => "recovery_ladder",
            Self::QueuedEntry => "queued_entry",
            Self::ClientReset => "client_reset",
            Self::CloseRefused => "close_refused",
            Self::CloseUnconfirmed => "close_unconfirmed",
            Self::CheckFailed => "check_failed",
        }
    }
}

impl crate::outcome::VocabularyToken for PauseObstacle {
    const VOCABULARY: &'static str = "pause_obstacle";

    fn token(self) -> &'static str {
        self.as_str()
    }
}

/// The global scheduling pause as `Status` reports it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SchedulingPauseState {
    pub revision: u64,
    pub pause_reason: SchedulingPauseReason,
    pub since_unix_ms: u64,
}

impl SchedulingPauseState {
    pub fn validate(&self) -> RuntimeContractResult<()> {
        validate_scheduling_pause_reason(self.pause_reason.as_str())?;
        if self.revision == 0 || self.since_unix_ms == 0 {
            return Err(RuntimeContractError::new(
                RuntimeContractCode::InvalidSchedulingPauseState,
            ));
        }
        Ok(())
    }
}

/// One instance's scheduling pause as `Status` reports it.
///
/// #480 PG-2c (register §1.472; `runtime-client` 12; `contracts/scheduling-pause.md`, "Status"):
/// `pause_mode` and `in_the_way` are declared with revision 12, absent when unset or empty. A
/// reader of revision 11 or lower refuses a status that carries either (this type denies unknown
/// members), and the Runtime cannot tell a client's revision, so, as Workflow #437 G1 did for
/// `device_held` (register §1.433), no Runtime of 0.12.73 answers them: they are filled from the
/// release that raises `runtime-client`'s `min` to 12, which the console must have pinned before.
/// #480 PG-2e (register §1.485): that release is 0.12.75, which answers `pause_mode` for every
/// instance pause and `in_the_way` before stage `released`, and declares `min` 12 ([12, 13] with
/// revision 13 of the same release).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct InstancePauseState {
    pub revision: u64,
    pub pause_reason: SchedulingPauseReason,
    pub since_unix_ms: u64,
    pub stage: InstancePauseStage,
    /// The mode the pause was asked with; absent when not answered.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pause_mode: Option<SchedulingPauseMode>,
    /// What is still in the way of the pause's stages, each word once; absent when nothing is (and
    /// always in stage `released`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub in_the_way: Vec<PauseObstacle>,
    /// PAUSE-EXPIRY (`runtime-client` 28; `contracts/scheduling-pause.md`, "Status"): when the
    /// Runtime lifts the pause by itself, the deadline its request set; absent for a pause without
    /// one. A connection bound to `ui` gets it only on a Status that asks for it (revision 49).
    /// The Lab's connection, including one `via` the UI, gets it without asking.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expires_at_unix_ms: Option<u64>,
}

impl InstancePauseState {
    pub fn validate(&self) -> RuntimeContractResult<()> {
        validate_scheduling_pause_reason(self.pause_reason.as_str())?;
        if self.revision == 0 || self.since_unix_ms == 0 {
            return Err(RuntimeContractError::new(
                RuntimeContractCode::InvalidSchedulingPauseState,
            ));
        }
        // #480 PG-2c: each word once, and nothing in the way of a pause that has handed its device
        // back.
        let words = self.in_the_way.iter().collect::<BTreeSet<_>>();
        if words.len() != self.in_the_way.len()
            || (self.stage == InstancePauseStage::Released && !self.in_the_way.is_empty())
        {
            return Err(RuntimeContractError::new(
                RuntimeContractCode::InvalidSchedulingPauseState,
            ));
        }
        Ok(())
    }
}

/// A scheduling pause reason is a name the operator or the Runtime chose (the `pause_reason`
/// key, type `name`; Workflow #378 A-9): `1..=64` bytes of `[a-z0-9_.-]`.
pub fn validate_scheduling_pause_reason(value: &str) -> RuntimeContractResult<()> {
    if value.is_empty()
        || value.len() > MAX_SCHEDULING_PAUSE_REASON_BYTES
        || !value.bytes().all(|byte| {
            byte.is_ascii_lowercase() || byte.is_ascii_digit() || b"_.-".contains(&byte)
        })
    {
        return Err(RuntimeContractError::new(
            RuntimeContractCode::InvalidSchedulingPauseReason,
        ));
    }
    Ok(())
}

/// Workflow #453 (`contracts/scheduling-pause.md`, "Pauses held at a first start"): the reason name
/// of the pause that holds a new instance until a person has looked at it. The installer's pause of
/// an added instance on a running Runtime (INST-5) and the Runtime's own pause of an entry that
/// declares `start_paused` at the first start that sees it (S2) both use it: one meaning for the
/// person, "a new instance waits for you".
pub const INSTANCE_ADDED_PAUSE_REASON: &str = "instance.added";

/// The reason of a scheduling pause (`pause_reason`, Workflow #378 A-9): a validated name, never
/// a free string. It is built only through [`SchedulingPauseReason::new`] or by decoding, and
/// both apply [`validate_scheduling_pause_reason`].
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize)]
#[serde(transparent)]
pub struct SchedulingPauseReason(String);

impl SchedulingPauseReason {
    pub fn new(value: impl Into<String>) -> RuntimeContractResult<Self> {
        let value = value.into();
        validate_scheduling_pause_reason(&value)?;
        Ok(Self(value))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for SchedulingPauseReason {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.0)
    }
}

impl<'de> Deserialize<'de> for SchedulingPauseReason {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        let value = String::deserialize(deserializer)?;
        Self::new(value).map_err(|error| serde::de::Error::custom(error.code()))
    }
}

/// One instance an instance discovery query reported. `bound_alias` is the registered
/// instance bound to it: the discovery binding with this index, else the explicit HOST:PORT
/// instance with this ADB port.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RuntimeDiscoveredInstance {
    pub instance_index: u16,
    pub instance_name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub adb_host: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub adb_port: Option<u16>,
    pub running: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bound_alias: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub android_version: Option<String>,
}

/// The answer of `RuntimeOperation::DiscoverInstances`: the provider version and every
/// instance it reported, ordered by index, with the state source of the discovery as `source`
/// (Workflow #383 AO-4q: no ledger record). Tool paths, install roots and the resolution source
/// are not part of it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RuntimeInstanceDiscovery {
    provider_version: String,
    source: crate::RuntimeStateSource,
    instances: Vec<RuntimeDiscoveredInstance>,
}

impl RuntimeInstanceDiscovery {
    pub fn new(
        provider_version: impl Into<String>,
        source: crate::RuntimeStateSource,
        instances: Vec<RuntimeDiscoveredInstance>,
    ) -> RuntimeContractResult<Self> {
        let discovery = Self {
            provider_version: provider_version.into(),
            source,
            instances,
        };
        discovery.validate()?;
        Ok(discovery)
    }

    pub fn validate(&self) -> RuntimeContractResult<()> {
        self.source.validate().map_err(|_| {
            RuntimeContractError::new(RuntimeContractCode::InvalidRuntimeStateSource)
        })?;
        Self::validate_instances(&self.instances)
    }

    /// Names are non-empty and at most `MAX_DISCOVERED_INSTANCE_NAME_BYTES` (the startup
    /// binding's bound), indexes strictly ascending, and a present `bound_alias` is a valid
    /// instance alias.
    pub fn validate_instances(
        instances: &[RuntimeDiscoveredInstance],
    ) -> RuntimeContractResult<()> {
        let mut previous = None;
        for instance in instances {
            if instance.instance_name.is_empty()
                || instance.instance_name.len() > crate::MAX_DISCOVERED_INSTANCE_NAME_BYTES
                || previous.is_some_and(|index| index >= instance.instance_index)
            {
                return Err(RuntimeContractError::new(
                    RuntimeContractCode::InvalidInstanceDiscovery,
                ));
            }
            if let Some(alias) = &instance.bound_alias {
                validate_instance_alias(alias)?;
            }
            previous = Some(instance.instance_index);
        }
        Ok(())
    }

    pub fn provider_version(&self) -> &str {
        &self.provider_version
    }

    pub const fn source(&self) -> &crate::RuntimeStateSource {
        &self.source
    }

    pub fn instances(&self) -> &[RuntimeDiscoveredInstance] {
        &self.instances
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReadonlyObservationStage {
    Capture,
    Recognition,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "status", rename_all = "snake_case", deny_unknown_fields)]
pub enum ReadonlyObservationOutcome {
    Completed {
        observation: ReadonlyObservation,
    },
    Failed {
        stage: ReadonlyObservationStage,
        #[serde(skip_serializing_if = "Option::is_none")]
        captured_frame: Option<ReadonlyFrame>,
    },
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ResourceAuthoringEvent {
    phase: ResourceAuthoringPhase,
    draft_id: String,
    target_label: String,
    target_fingerprint: String,
    changed_paths: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    failure_code: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RuntimeDebugOperation {
    LabRun,
    Observe,
    Do,
    Ensure,
    Wait,
}

impl RuntimeDebugOperation {
    pub const fn event_action(self) -> crate::EventAction {
        match self {
            Self::LabRun => crate::EventAction::RuntimeDebugLabRun,
            Self::Observe => crate::EventAction::RuntimeDebugObserve,
            Self::Do => crate::EventAction::RuntimeDebugDo,
            Self::Ensure => crate::EventAction::RuntimeDebugEnsure,
            Self::Wait => crate::EventAction::RuntimeDebugWait,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RuntimeDebugPhase {
    Requested,
    Progress,
    Completed,
    Failed,
}

/// LAB-OBS-1 (register §1.228, since 0.12.33): a failed `observe`, `do`, `ensure` or `wait`
/// names its reason, `failure_code`: the registered code the Lab failed with. The Runtime records
/// it on that operation's `command.rejected` ([`Self::outcome`]). No other event carries it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RuntimeDebugEvent {
    operation: RuntimeDebugOperation,
    phase: RuntimeDebugPhase,
    effect_disposition: EffectDisposition,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    failure_code: Option<crate::outcome::CodeStr>,
}

impl RuntimeDebugEvent {
    pub fn requested(operation: RuntimeDebugOperation) -> Self {
        Self {
            operation,
            phase: RuntimeDebugPhase::Requested,
            effect_disposition: EffectDisposition::NotPerformed,
            failure_code: None,
        }
    }

    pub fn progress(operation: RuntimeDebugOperation) -> Self {
        Self {
            operation,
            phase: RuntimeDebugPhase::Progress,
            effect_disposition: EffectDisposition::NotPerformed,
            failure_code: None,
        }
    }

    pub fn completed(
        operation: RuntimeDebugOperation,
        effect_disposition: EffectDisposition,
    ) -> Self {
        Self {
            operation,
            phase: RuntimeDebugPhase::Completed,
            effect_disposition,
            failure_code: None,
        }
    }

    /// A failed Lab run (`lab_run`), recorded as `task.failed`. A failed `observe`, `do`,
    /// `ensure` or `wait` names its reason instead ([`Self::rejected`]).
    pub fn failed(operation: RuntimeDebugOperation, effect_disposition: EffectDisposition) -> Self {
        Self {
            operation,
            phase: RuntimeDebugPhase::Failed,
            effect_disposition,
            failure_code: None,
        }
    }

    /// LAB-OBS-1 (register §1.228): a failed `observe`, `do`, `ensure` or `wait` with its
    /// reason, the code the Lab failed with; the Runtime records it as `command.rejected`.
    pub fn rejected(
        operation: RuntimeDebugOperation,
        effect_disposition: EffectDisposition,
        failure_code: crate::outcome::CodeStr,
    ) -> Self {
        Self {
            operation,
            phase: RuntimeDebugPhase::Failed,
            effect_disposition,
            failure_code: Some(failure_code),
        }
    }

    pub fn validate(&self) -> RuntimeContractResult<()> {
        if matches!(
            self.phase,
            RuntimeDebugPhase::Requested | RuntimeDebugPhase::Progress
        ) && self.effect_disposition != EffectDisposition::NotPerformed
        {
            return Err(RuntimeContractError::new(
                RuntimeContractCode::InvalidRuntimeDebugEvent,
            ));
        }
        if self.phase == RuntimeDebugPhase::Progress
            && self.operation != RuntimeDebugOperation::LabRun
        {
            return Err(RuntimeContractError::new(
                RuntimeContractCode::InvalidRuntimeDebugEvent,
            ));
        }
        // LAB-OBS-1: a failed command names a registered reason, and nothing else names one.
        let names_reason = self.phase == RuntimeDebugPhase::Failed
            && self.operation != RuntimeDebugOperation::LabRun;
        let valid = match &self.failure_code {
            Some(code) => names_reason && code.registered().is_some(),
            None => !names_reason,
        };
        if !valid {
            return Err(RuntimeContractError::new(
                RuntimeContractCode::InvalidRuntimeDebugEvent,
            ));
        }
        Ok(())
    }

    /// LAB-OBS-1 (register §1.228): the outcome a failed command's `command.rejected` carries,
    /// `command_rejected` with the Lab's code as `failure_code`. `None` for an event that names
    /// no reason.
    pub fn outcome(&self) -> Option<Outcome> {
        let code = self.failure_code.as_ref()?.registered()?;
        Some(Outcome::new(crate::codes::DiagnosticEventCode::CommandRejected).failure_code(code))
    }

    pub const fn operation(&self) -> RuntimeDebugOperation {
        self.operation
    }

    pub const fn phase(&self) -> RuntimeDebugPhase {
        self.phase
    }

    pub const fn effect_disposition(&self) -> EffectDisposition {
        self.effect_disposition
    }
}

impl ResourceAuthoringEvent {
    pub fn new(
        phase: ResourceAuthoringPhase,
        draft_id: impl Into<String>,
        target_label: impl Into<String>,
        target_fingerprint: impl Into<String>,
        changed_paths: Vec<String>,
        failure_code: Option<String>,
    ) -> RuntimeContractResult<Self> {
        let event = Self {
            phase,
            draft_id: draft_id.into(),
            target_label: target_label.into(),
            target_fingerprint: target_fingerprint.into(),
            changed_paths,
            failure_code,
        };
        event.validate()?;
        Ok(event)
    }

    pub fn validate(&self) -> RuntimeContractResult<()> {
        if let Some(code) = &self.failure_code {
            crate::event::validate_resource_authoring_failure_token(code).map_err(|_| {
                RuntimeContractError::new(RuntimeContractCode::InvalidResourceAuthoringEvent)
            })?;
        }
        let outcome = self.outcome();
        crate::validate_resource_authoring_fields(
            self.phase,
            &self.draft_id,
            &self.target_label,
            &self.target_fingerprint,
            &self.changed_paths,
            outcome.as_ref(),
        )
        .map_err(|_| RuntimeContractError::new(RuntimeContractCode::InvalidResourceAuthoringEvent))
    }

    /// The failure of a failed promotion as the ledger records it (ledger revision 3).
    pub fn outcome(&self) -> Option<crate::outcome::Outcome> {
        self.failure_code
            .as_deref()
            .map(crate::outcome::Outcome::relayed)
    }

    pub const fn phase(&self) -> ResourceAuthoringPhase {
        self.phase
    }

    pub fn draft_id(&self) -> &str {
        &self.draft_id
    }

    pub fn target_label(&self) -> &str {
        &self.target_label
    }

    pub fn target_fingerprint(&self) -> &str {
        &self.target_fingerprint
    }

    pub fn changed_paths(&self) -> &[String] {
        &self.changed_paths
    }

    pub fn failure_code(&self) -> Option<&str> {
        self.failure_code.as_deref()
    }
}

impl ReadonlyObservationOutcome {
    pub fn validate(&self) -> RuntimeContractResult<()> {
        match self {
            Self::Completed { observation } => observation.validate(),
            Self::Failed {
                stage: ReadonlyObservationStage::Capture,
                captured_frame: None,
            } => Ok(()),
            Self::Failed {
                stage: ReadonlyObservationStage::Recognition,
                captured_frame: Some(frame),
            } => frame.validate(),
            Self::Failed { .. } => Err(RuntimeContractError::new(
                RuntimeContractCode::InvalidObservationFailureContext,
            )),
        }
    }
}

/// Workflow #336 PKG-S4 (option 丙): a package is named by its path only; the request carries
/// no digest, and a request that still names `expected_sha256` does not decode.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PackageDebugRequest {
    package_path: String,
}

impl PackageDebugRequest {
    pub fn new(package_path: impl Into<String>) -> RuntimeContractResult<Self> {
        let request = Self {
            package_path: package_path.into(),
        };
        request.validate()?;
        Ok(request)
    }

    pub fn validate(&self) -> RuntimeContractResult<()> {
        if self.package_path.trim().is_empty()
            || self.package_path.len() > MAX_DEBUG_PACKAGE_PATH_BYTES
            || self.package_path.contains('\0')
        {
            return Err(RuntimeContractError::new(
                RuntimeContractCode::InvalidDebugPackagePath,
            ));
        }
        Ok(())
    }

    pub fn package_path(&self) -> &str {
        &self.package_path
    }
}

impl fmt::Debug for PackageDebugRequest {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("PackageDebugRequest")
            .field("package_path", &"<redacted-path>")
            .finish()
    }
}

/// Workflow #336 PKG-S4: the recovery package by its path only, as `ContainedTaskRequest`.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ContainedTaskRecoveryBinding {
    package_path: String,
}

impl ContainedTaskRecoveryBinding {
    pub fn new(package_path: impl Into<String>) -> RuntimeContractResult<Self> {
        let binding = Self {
            package_path: package_path.into(),
        };
        binding.validate()?;
        Ok(binding)
    }

    pub fn validate(&self) -> RuntimeContractResult<()> {
        if self.package_path.trim().is_empty()
            || self.package_path.len() > MAX_CONTAINED_TASK_PATH_BYTES
            || self.package_path.contains('\0')
        {
            return Err(RuntimeContractError::new(
                RuntimeContractCode::InvalidContainedTaskRecoveryPath,
            ));
        }
        Ok(())
    }

    pub fn package_path(&self) -> &str {
        &self.package_path
    }
}

impl fmt::Debug for ContainedTaskRecoveryBinding {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("ContainedTaskRecoveryBinding")
            .field("package_path", &"<redacted-path>")
            .finish()
    }
}

/// Workflow #336 PKG-S4 (option 丙): the package of a contained task is found by its path; the
/// path chooses how it is read and its admission is structural only. The request carries no
/// digest: a request that still names `expected_sha256` does not decode
/// (`deny_unknown_fields`).
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ContainedTaskRequest {
    package_path: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    recovery: Option<ContainedTaskRecoveryBinding>,
    #[serde(default = "default_contained_task_response_deadline_ms")]
    response_deadline_ms: u64,
    /// Workflow #463 S3-8 (register §1.444, since 0.12.68; `runtime-client` 11;
    /// `contracts/runtime-interface.md`, "The variable values of a contained run"): the values a
    /// direct run reads for variables its package declares, by name (`{name: json}`), each judged
    /// by the host before the run's admission as a dispatch judges a value; a variable not named
    /// reads its default. Absent when empty, so a request without values serializes, and is
    /// answered, as before.
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    variables: std::collections::BTreeMap<String, serde_json::Value>,
    /// Workflow #482 T (since 0.12.110; `runtime-client` 17; `contracts/runtime-interface.md`, "The
    /// prerequisite paths of a contained run"): where a direct run reads a prerequisite package its
    /// chain declares, by that package's id, in place of the standard-pack registry's entry; the
    /// host's scheduled path never reads it. Absent when empty, so a request without paths
    /// serializes, and is answered, as before.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    prerequisite_paths: Vec<ContainedTaskPrerequisitePath>,
}

/// Workflow #482 T (since 0.12.110; `runtime-client` 17): one prerequisite package of a direct run
/// by its id and the path it is read at. The path is held to a contained task's package path
/// (`invalid_contained_task_path`); whether a layer of the run's chain takes the id is the host's
/// to judge.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ContainedTaskPrerequisitePath {
    package_id: String,
    package_path: String,
}

impl ContainedTaskPrerequisitePath {
    pub fn new(
        package_id: impl Into<String>,
        package_path: impl Into<String>,
    ) -> RuntimeContractResult<Self> {
        let path = Self {
            package_id: package_id.into(),
            package_path: package_path.into(),
        };
        path.validate()?;
        Ok(path)
    }

    pub fn validate(&self) -> RuntimeContractResult<()> {
        if self.package_path.trim().is_empty()
            || self.package_path.len() > MAX_CONTAINED_TASK_PATH_BYTES
            || self.package_path.contains('\0')
        {
            return Err(RuntimeContractError::new(
                RuntimeContractCode::InvalidContainedTaskPath,
            ));
        }
        Ok(())
    }

    pub fn package_id(&self) -> &str {
        &self.package_id
    }

    pub fn package_path(&self) -> &str {
        &self.package_path
    }
}

impl fmt::Debug for ContainedTaskPrerequisitePath {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("ContainedTaskPrerequisitePath")
            .field("package_id", &self.package_id)
            .field("package_path", &"<redacted-path>")
            .finish()
    }
}

const fn default_contained_task_response_deadline_ms() -> u64 {
    ContainedTaskRequest::DEFAULT_RESPONSE_DEADLINE_MS
}

impl ContainedTaskRequest {
    pub const DEFAULT_RESPONSE_DEADLINE_MS: u64 = 60_000;
    pub const MAX_RESPONSE_DEADLINE_MS: u64 = crate::MAX_CONTAINED_TASK_TIMEOUT_MS;

    pub fn new(package_path: impl Into<String>) -> RuntimeContractResult<Self> {
        let request = Self {
            package_path: package_path.into(),
            recovery: None,
            response_deadline_ms: Self::DEFAULT_RESPONSE_DEADLINE_MS,
            variables: std::collections::BTreeMap::new(),
            prerequisite_paths: Vec::new(),
        };
        request.validate()?;
        Ok(request)
    }

    pub fn validate(&self) -> RuntimeContractResult<()> {
        if self.package_path.trim().is_empty()
            || self.package_path.len() > MAX_CONTAINED_TASK_PATH_BYTES
            || self.package_path.contains('\0')
        {
            return Err(RuntimeContractError::new(
                RuntimeContractCode::InvalidContainedTaskPath,
            ));
        }
        if let Some(recovery) = &self.recovery {
            recovery.validate()?;
        }
        if !(1..=Self::MAX_RESPONSE_DEADLINE_MS).contains(&self.response_deadline_ms) {
            return Err(RuntimeContractError::new(
                RuntimeContractCode::InvalidContainedTaskResponseDeadline,
            ));
        }
        // Workflow #463 S3-8: at most as many values as a package can declare variables, each
        // under a name of a variable's form (1 to 64 bytes of `[a-z][a-z0-9_]*`); the host judges
        // the rest against the package.
        if self.variables.len() > crate::MAX_PACKAGE_VARIABLES {
            return Err(RuntimeContractError::new(
                RuntimeContractCode::InvalidContainedTaskVariableCount,
            ));
        }
        if !self
            .variables
            .keys()
            .all(|name| crate::remedy_token_valid(name))
        {
            return Err(RuntimeContractError::new(
                RuntimeContractCode::InvalidContainedTaskVariableName,
            ));
        }
        for path in &self.prerequisite_paths {
            path.validate()?;
        }
        Ok(())
    }

    pub fn package_path(&self) -> &str {
        &self.package_path
    }

    pub const fn recovery(&self) -> Option<&ContainedTaskRecoveryBinding> {
        self.recovery.as_ref()
    }

    pub const fn response_deadline_ms(&self) -> u64 {
        self.response_deadline_ms
    }

    pub fn with_response_deadline_ms(
        mut self,
        response_deadline_ms: u64,
    ) -> RuntimeContractResult<Self> {
        self.response_deadline_ms = response_deadline_ms;
        self.validate()?;
        Ok(self)
    }

    pub fn with_recovery(
        mut self,
        recovery: ContainedTaskRecoveryBinding,
    ) -> RuntimeContractResult<Self> {
        self.recovery = Some(recovery);
        self.validate()?;
        Ok(self)
    }

    /// Workflow #463 S3-8: the values the run is to read for variables of its package, by name;
    /// empty for a run that reads every default.
    pub const fn variables(&self) -> &std::collections::BTreeMap<String, serde_json::Value> {
        &self.variables
    }

    /// Workflow #463 S3-8: this request with the values `variables`, by name; more than
    /// [`crate::MAX_PACKAGE_VARIABLES`] of them are `invalid_contained_task_variable_count`, a
    /// name outside a variable's form `invalid_contained_task_variable_name`.
    pub fn with_variables(
        mut self,
        variables: std::collections::BTreeMap<String, serde_json::Value>,
    ) -> RuntimeContractResult<Self> {
        self.variables = variables;
        self.validate()?;
        Ok(self)
    }

    /// Workflow #482 T: the prerequisite packages the run is to read at the paths given, by id;
    /// empty for a run whose every layer is the registry's.
    pub fn prerequisite_paths(&self) -> &[ContainedTaskPrerequisitePath] {
        &self.prerequisite_paths
    }

    /// Workflow #482 T: this request with the prerequisite paths `paths`, each checked by
    /// [`ContainedTaskPrerequisitePath::validate`].
    pub fn with_prerequisite_paths(
        mut self,
        paths: Vec<ContainedTaskPrerequisitePath>,
    ) -> RuntimeContractResult<Self> {
        self.prerequisite_paths = paths;
        self.validate()?;
        Ok(self)
    }
}

impl fmt::Debug for ContainedTaskRequest {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("ContainedTaskRequest")
            .field("package_path", &"<redacted-path>")
            .field("recovery", &self.recovery)
            .field("response_deadline_ms", &self.response_deadline_ms)
            .field("variables", &self.variables)
            .field("prerequisite_paths", &self.prerequisite_paths)
            .finish()
    }
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RuntimeEvidenceExportRequest {
    output_path: String,
    task_outcome: TaskOutcome,
}

impl RuntimeEvidenceExportRequest {
    pub fn new(
        output_path: impl Into<String>,
        task_outcome: TaskOutcome,
    ) -> RuntimeContractResult<Self> {
        let request = Self {
            output_path: output_path.into(),
            task_outcome,
        };
        request.validate()?;
        Ok(request)
    }

    pub fn validate(&self) -> RuntimeContractResult<()> {
        if self.output_path.trim().is_empty()
            || self.output_path.len() > MAX_EVIDENCE_OUTPUT_PATH_BYTES
            || self.output_path.contains('\0')
        {
            return Err(RuntimeContractError::new(
                RuntimeContractCode::InvalidEvidenceOutputPath,
            ));
        }
        Ok(())
    }

    pub fn output_path(&self) -> &str {
        &self.output_path
    }

    pub const fn task_outcome(&self) -> TaskOutcome {
        self.task_outcome
    }
}

impl fmt::Debug for RuntimeEvidenceExportRequest {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("RuntimeEvidenceExportRequest")
            .field("output_path", &"<redacted-path>")
            .field("task_outcome", &self.task_outcome)
            .finish()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RuntimeEvidenceScreenshotCounts {
    pub captured: u64,
    pub deduplicated: u64,
    pub dropped: u64,
    pub persisted: u64,
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RuntimeEvidenceExportSummary {
    correlation_id: CorrelationId,
    run_id: RunId,
    task_outcome: TaskOutcome,
    evidence_completeness: EvidenceCompleteness,
    normalized_output_path: String,
    zip_byte_count: u64,
    zip_sha256: String,
    manifest_sha256: String,
    archive: ProjectedArtifactReference,
    screenshot_counts: RuntimeEvidenceScreenshotCounts,
    terminal_receipt: ProjectedEvent,
}

impl RuntimeEvidenceExportSummary {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        correlation_id: CorrelationId,
        run_id: RunId,
        task_outcome: TaskOutcome,
        evidence_completeness: EvidenceCompleteness,
        normalized_output_path: impl Into<String>,
        zip_byte_count: u64,
        zip_sha256: impl Into<String>,
        manifest_sha256: impl Into<String>,
        archive: ProjectedArtifactReference,
        screenshot_counts: RuntimeEvidenceScreenshotCounts,
        terminal_receipt: ProjectedEvent,
    ) -> RuntimeContractResult<Self> {
        let summary = Self {
            correlation_id,
            run_id,
            task_outcome,
            evidence_completeness,
            normalized_output_path: normalized_output_path.into(),
            zip_byte_count,
            zip_sha256: zip_sha256.into(),
            manifest_sha256: manifest_sha256.into(),
            archive,
            screenshot_counts,
            terminal_receipt,
        };
        summary.validate()?;
        Ok(summary)
    }

    pub fn validate(&self) -> RuntimeContractResult<()> {
        if self.normalized_output_path.trim().is_empty()
            || self.normalized_output_path.len() > MAX_EVIDENCE_OUTPUT_PATH_BYTES
            || self.normalized_output_path.contains('\0')
        {
            return Err(RuntimeContractError::new(
                RuntimeContractCode::InvalidEvidenceOutputPath,
            ));
        }
        if self.zip_byte_count == 0 {
            return Err(RuntimeContractError::new(
                RuntimeContractCode::InvalidEvidenceZipCount,
            ));
        }
        let accounted = self
            .screenshot_counts
            .deduplicated
            .checked_add(self.screenshot_counts.dropped)
            .and_then(|count| count.checked_add(self.screenshot_counts.persisted));
        if accounted.is_none_or(|count| count > self.screenshot_counts.captured) {
            return Err(RuntimeContractError::new(
                RuntimeContractCode::InvalidEvidenceScreenshotCounts,
            ));
        }
        if self.archive.kind() != ArtifactKind::EvidenceArchive
            || self.archive.byte_count() != self.zip_byte_count
            || self.archive.sha256() != self.zip_sha256
            || self.archive.run_id != Some(self.run_id)
            || self.archive.correlation_id != Some(self.correlation_id)
        {
            return Err(RuntimeContractError::new(
                RuntimeContractCode::InvalidEvidenceArchiveReference,
            ));
        }
        if self.terminal_receipt.sequence == 0
            || self.terminal_receipt.links.run_id() != Some(&self.run_id)
            || self.terminal_receipt.links.correlation_id() != Some(&self.correlation_id)
            || self.terminal_receipt.event_type != terminal_event_type(self.task_outcome)
        {
            return Err(RuntimeContractError::new(
                RuntimeContractCode::InvalidEvidenceTerminalReceipt,
            ));
        }
        validate_canonical_sha256(&self.zip_sha256)
            .map_err(|_| RuntimeContractError::new(RuntimeContractCode::InvalidEvidenceZipHash))?;
        validate_canonical_sha256(&self.manifest_sha256).map_err(|_| {
            RuntimeContractError::new(RuntimeContractCode::InvalidEvidenceManifestHash)
        })?;
        self.archive.validate().map_err(|_| {
            RuntimeContractError::new(RuntimeContractCode::InvalidEvidenceArchiveReference)
        })
    }

    pub const fn correlation_id(&self) -> CorrelationId {
        self.correlation_id
    }

    pub const fn run_id(&self) -> RunId {
        self.run_id
    }

    pub const fn task_outcome(&self) -> TaskOutcome {
        self.task_outcome
    }

    pub const fn evidence_completeness(&self) -> EvidenceCompleteness {
        self.evidence_completeness
    }

    pub fn normalized_output_path(&self) -> &str {
        &self.normalized_output_path
    }

    pub const fn zip_byte_count(&self) -> u64 {
        self.zip_byte_count
    }

    pub fn zip_sha256(&self) -> &str {
        &self.zip_sha256
    }

    pub fn manifest_sha256(&self) -> &str {
        &self.manifest_sha256
    }

    pub const fn archive(&self) -> &ProjectedArtifactReference {
        &self.archive
    }

    pub const fn screenshot_counts(&self) -> RuntimeEvidenceScreenshotCounts {
        self.screenshot_counts
    }

    pub const fn terminal_receipt(&self) -> &ProjectedEvent {
        &self.terminal_receipt
    }
}

impl fmt::Debug for RuntimeEvidenceExportSummary {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("RuntimeEvidenceExportSummary")
            .field("correlation_id", &self.correlation_id)
            .field("run_id", &self.run_id)
            .field("task_outcome", &self.task_outcome)
            .field("evidence_completeness", &self.evidence_completeness)
            .field("normalized_output_path", &"<redacted-path>")
            .field("zip_byte_count", &self.zip_byte_count)
            .field("zip_sha256", &"<redacted-hash>")
            .field("manifest_sha256", &"<redacted-hash>")
            .field("archive", &self.archive)
            .field("screenshot_counts", &self.screenshot_counts)
            .field("terminal_receipt", &self.terminal_receipt)
            .finish()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PackageDebugLayout {
    Lab,
    Module,
}

/// Workflow #336 PKG-S4: the summary of an admitted package names no digest.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PackageDebugSummary {
    task_id: String,
    layout: PackageDebugLayout,
    entry_count: u32,
    resident_bytes: u64,
    task_count: u32,
    has_recognition_pack: bool,
    has_pages: bool,
    has_navigation: bool,
}

impl PackageDebugSummary {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        task_id: impl Into<String>,
        layout: PackageDebugLayout,
        entry_count: u32,
        resident_bytes: u64,
        task_count: u32,
        has_recognition_pack: bool,
        has_pages: bool,
        has_navigation: bool,
    ) -> RuntimeContractResult<Self> {
        let summary = Self {
            task_id: task_id.into(),
            layout,
            entry_count,
            resident_bytes,
            task_count,
            has_recognition_pack,
            has_pages,
            has_navigation,
        };
        summary.validate()?;
        Ok(summary)
    }

    pub fn validate(&self) -> RuntimeContractResult<()> {
        if self.task_id.trim().is_empty()
            || self.task_id.len() > MAX_INSTANCE_ALIAS_BYTES
            || self.entry_count == 0
            || self.resident_bytes == 0
            || self.task_count == 0
        {
            return Err(RuntimeContractError::new(
                RuntimeContractCode::InvalidDebugPackageSummary,
            ));
        }
        Ok(())
    }

    pub fn task_id(&self) -> &str {
        &self.task_id
    }

    pub const fn layout(&self) -> PackageDebugLayout {
        self.layout
    }

    pub const fn entry_count(&self) -> u32 {
        self.entry_count
    }

    pub const fn resident_bytes(&self) -> u64 {
        self.resident_bytes
    }

    pub const fn task_count(&self) -> u32 {
        self.task_count
    }

    pub const fn has_recognition_pack(&self) -> bool {
        self.has_recognition_pack
    }

    pub const fn has_pages(&self) -> bool {
        self.has_pages
    }

    pub const fn has_navigation(&self) -> bool {
        self.has_navigation
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RuntimeSubscriptionRequest {
    query: EventQuery,
    profile: ProjectionProfile,
    cursor: SubscriptionCursor,
    wait_ms: u64,
    max_events: u16,
}

impl RuntimeSubscriptionRequest {
    pub fn new(
        query: EventQuery,
        profile: ProjectionProfile,
        cursor: SubscriptionCursor,
        wait_ms: u64,
        max_events: u16,
    ) -> RuntimeContractResult<Self> {
        let request = Self {
            query,
            profile,
            cursor,
            wait_ms,
            max_events,
        };
        request.validate()?;
        Ok(request)
    }

    pub fn validate(&self) -> RuntimeContractResult<()> {
        // Workflow #512: a subscription matches each record alone, so it takes no policy task
        // prefix, which reads the record's run (a view page evaluates it).
        if self.query.policy_task_prefix.is_some() {
            return Err(RuntimeContractError::new(
                RuntimeContractCode::InvalidRuntimeSubscriptionRequest,
            ));
        }
        self.query
            .validate()
            .map_err(|_| RuntimeContractError::new(RuntimeContractCode::InvalidEventQueryBounds))?;
        if self.wait_ms > MAX_RUNTIME_SUBSCRIPTION_WAIT_MS
            || self.max_events == 0
            || self.max_events > MAX_RUNTIME_SUBSCRIPTION_EVENTS
        {
            return Err(RuntimeContractError::new(
                RuntimeContractCode::InvalidRuntimeSubscriptionRequest,
            ));
        }
        Ok(())
    }

    pub const fn query(&self) -> &EventQuery {
        &self.query
    }

    pub const fn profile(&self) -> ProjectionProfile {
        self.profile
    }

    pub const fn cursor(&self) -> SubscriptionCursor {
        self.cursor
    }

    pub const fn wait_ms(&self) -> u64 {
        self.wait_ms
    }

    pub const fn max_events(&self) -> u16 {
        self.max_events
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RuntimeEventBatch {
    events: Vec<ProjectedEvent>,
    next_cursor: SubscriptionCursor,
    timed_out: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RuntimeEventQueryCursor {
    snapshot_ledger_position: u64,
    after_sequence: u64,
    query_fingerprint: String,
}

impl RuntimeEventQueryCursor {
    pub fn new(
        snapshot_ledger_position: u64,
        after_sequence: u64,
        query: &EventQuery,
        profile: ProjectionProfile,
    ) -> RuntimeContractResult<Self> {
        let cursor = Self {
            snapshot_ledger_position,
            after_sequence,
            query_fingerprint: event_query_fingerprint(query, profile)?,
        };
        cursor.validate()?;
        Ok(cursor)
    }

    pub fn validate(&self) -> RuntimeContractResult<()> {
        if self.snapshot_ledger_position == 0
            || self.after_sequence == 0
            || self.after_sequence > self.snapshot_ledger_position
        {
            return Err(RuntimeContractError::new(
                RuntimeContractCode::InvalidRuntimeEventQueryCursor,
            ));
        }
        validate_canonical_sha256(&self.query_fingerprint).map_err(|_| {
            RuntimeContractError::new(RuntimeContractCode::InvalidRuntimeEventQueryCursor)
        })
    }

    pub fn matches(
        &self,
        query: &EventQuery,
        profile: ProjectionProfile,
    ) -> RuntimeContractResult<bool> {
        Ok(self.query_fingerprint == event_query_fingerprint(query, profile)?)
    }

    pub const fn snapshot_ledger_position(&self) -> u64 {
        self.snapshot_ledger_position
    }

    pub const fn after_sequence(&self) -> u64 {
        self.after_sequence
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RuntimeEventQueryPageRequest {
    limit: u16,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    cursor: Option<RuntimeEventQueryCursor>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    snapshot_position: Option<u64>,
    /// #422 QR-2 (since 0.12.23): the page derives no `run_recovery` groups and reads no run's
    /// context for them; its selection, rows, views, cursor and read scope are the page's own.
    /// Absent (false), the request serializes, and the page answers, as before.
    ///
    /// A Runtime before 0.12.23 (v0.12.21, v0.12.22) cannot decode a request that names it (this
    /// struct denies unknown members there too): it drops the connection
    /// (`runtime_request_decode_failed`), the client's receipt read fails and the client latches
    /// the connection, so every later read of that call fails as well. A newer client meets an
    /// older Runtime in the seconds of a deploy switch (the MCP front end changes its child about
    /// 10 s after `actingctl.exe` changes) or after a rollback while an MCP front end still runs
    /// the newer client. No compatibility code (test phase, Alice 10-11).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    without_run_recovery: bool,
    /// Workflow #392 (since 0.12.137; `runtime-client` 22): each effect intent's public payload on
    /// the page carries the input sampling evidence its record keeps (`PublicPayload::sampling`,
    /// as recorded); a full payload carries it already and no other record has any. Absent
    /// (false), the request serializes, and the page answers, byte for byte as before. A Runtime
    /// of 21 or lower cannot decode a request that names it: a client sends it only to a Runtime
    /// whose manifest declares `runtime-client` 22 or later.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    with_sampling: bool,
    /// LIFECYCLE-PHASE (`runtime-client` 26): each runtime lifecycle record's public payload on
    /// the page carries its phase (`PublicPayload::lifecycle_phase`, `{kind, decision?, drill?}`):
    /// the phase's word, a shutdown request's decision and the drill tag, no identity. Absent
    /// (false), the request serializes, and the page answers, byte for byte as before. A Runtime
    /// of 25 or lower cannot decode a request that names it: a client sends it only to a Runtime
    /// whose manifest declares `runtime-client` 26 or later.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    with_lifecycle_phase: bool,
}

impl RuntimeEventQueryPageRequest {
    pub fn new(limit: u16, cursor: Option<RuntimeEventQueryCursor>) -> RuntimeContractResult<Self> {
        let request = Self {
            limit,
            cursor,
            snapshot_position: None,
            without_run_recovery: false,
            with_sampling: false,
            with_lifecycle_phase: false,
        };
        request.validate()?;
        Ok(request)
    }

    pub fn validate(&self) -> RuntimeContractResult<()> {
        if self.limit == 0 || self.limit > MAX_RUNTIME_EVENT_QUERY_EVENTS {
            return Err(RuntimeContractError::new(
                RuntimeContractCode::InvalidRuntimeEventQueryPage,
            ));
        }
        if let Some(cursor) = &self.cursor {
            cursor.validate()?;
            if self
                .snapshot_position
                .is_some_and(|position| position != cursor.snapshot_ledger_position())
            {
                return Err(RuntimeContractError::new(
                    SharedCode::InvalidRuntimeEventQuerySnapshot,
                ));
            }
        }
        Ok(())
    }

    pub const fn limit(&self) -> u16 {
        self.limit
    }

    pub const fn cursor(&self) -> Option<&RuntimeEventQueryCursor> {
        self.cursor.as_ref()
    }

    pub fn at_snapshot(mut self, position: u64) -> RuntimeContractResult<Self> {
        self.snapshot_position = Some(position);
        self.validate()?;
        Ok(self)
    }

    pub const fn snapshot_position(&self) -> Option<u64> {
        self.snapshot_position
    }

    /// #422 QR-2: the same page without its `run_recovery` groups: the Runtime reads no run's
    /// context for them (a reader that never reads the groups, the run listing and the run
    /// status reads among them, asks for its pages so).
    #[must_use]
    pub fn without_run_recovery(mut self) -> Self {
        self.without_run_recovery = true;
        self
    }

    /// #422 QR-2: whether the page derives its `run_recovery` groups (the default).
    pub const fn derives_run_recovery(&self) -> bool {
        !self.without_run_recovery
    }

    /// Workflow #392 (`runtime-client` 22): the same page with each effect intent's public payload
    /// carrying the input sampling evidence its record keeps.
    #[must_use]
    pub fn with_sampling(mut self) -> Self {
        self.with_sampling = true;
        self
    }

    /// Workflow #392: whether the page's public payloads carry their effect intents' sampling
    /// evidence (not by default).
    pub const fn carries_sampling(&self) -> bool {
        self.with_sampling
    }

    /// LIFECYCLE-PHASE (`runtime-client` 26): the same page with each runtime lifecycle record's
    /// public payload carrying its phase.
    #[must_use]
    pub fn with_lifecycle_phase(mut self) -> Self {
        self.with_lifecycle_phase = true;
        self
    }

    /// LIFECYCLE-PHASE: whether the page's public payloads carry their lifecycle records' phases
    /// (not by default).
    pub const fn carries_lifecycle_phase(&self) -> bool {
        self.with_lifecycle_phase
    }
}

impl Default for RuntimeEventQueryPageRequest {
    fn default() -> Self {
        Self {
            limit: DEFAULT_RUNTIME_EVENT_QUERY_EVENTS,
            cursor: None,
            snapshot_position: None,
            without_run_recovery: false,
            with_sampling: false,
            with_lifecycle_phase: false,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RuntimeEventQueryPage {
    events: Vec<ProjectedEvent>,
    snapshot_ledger_position: u64,
    requested_limit: u16,
    returned_count: u16,
    has_more: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    next_cursor: Option<RuntimeEventQueryCursor>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    read_scope: Option<crate::LedgerReadScope>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    run_recovery: Vec<crate::LedgerRunRecovery>,
}

impl RuntimeEventQueryPage {
    pub fn new(
        events: Vec<ProjectedEvent>,
        snapshot_ledger_position: u64,
        requested_limit: u16,
        has_more: bool,
        next_cursor: Option<RuntimeEventQueryCursor>,
    ) -> RuntimeContractResult<Self> {
        let returned_count = u16::try_from(events.len()).map_err(|_| {
            RuntimeContractError::new(RuntimeContractCode::InvalidRuntimeEventQueryPage)
        })?;
        let page = Self {
            events,
            snapshot_ledger_position,
            requested_limit,
            returned_count,
            has_more,
            next_cursor,
            read_scope: None,
            run_recovery: Vec::new(),
        };
        page.validate()?;
        Ok(page)
    }

    /// #411 A51: a projected page with its read scope and run recovery, checked once as a whole.
    /// A page whose read stopped at the Runtime's work budget (`LedgerPageLimit::ReadBudget`)
    /// may hold no event and still have more, and its cursor goes on from the scope's
    /// `scanned_through_position`, which [`Self::new`] (without the scope) refuses.
    pub fn projected(
        events: Vec<ProjectedEvent>,
        snapshot_ledger_position: u64,
        requested_limit: u16,
        has_more: bool,
        next_cursor: Option<RuntimeEventQueryCursor>,
        scope: crate::LedgerReadScope,
        run_recovery: Vec<crate::LedgerRunRecovery>,
    ) -> RuntimeContractResult<Self> {
        let returned_count = u16::try_from(events.len()).map_err(|_| {
            RuntimeContractError::new(RuntimeContractCode::InvalidRuntimeEventQueryPage)
        })?;
        let page = Self {
            events,
            snapshot_ledger_position,
            requested_limit,
            returned_count,
            has_more,
            next_cursor,
            read_scope: Some(scope),
            run_recovery,
        };
        page.validate()?;
        Ok(page)
    }

    /// #411 A51: whether the read stopped at the Runtime's work budget before the snapshot's end
    /// (`LedgerPageLimit::ReadBudget`); the page is then not complete and its cursor goes on from
    /// `scanned_through_position`.
    pub fn read_budget_stopped(&self) -> bool {
        self.read_scope
            .as_ref()
            .is_some_and(|scope| scope.limits.contains(&crate::LedgerPageLimit::ReadBudget))
    }

    pub fn validate(&self) -> RuntimeContractResult<()> {
        let budget_stopped = self.read_budget_stopped();
        if self.requested_limit == 0
            || self.requested_limit > MAX_RUNTIME_EVENT_QUERY_EVENTS
            || self.returned_count as usize != self.events.len()
            || self.returned_count > self.requested_limit
            || self.has_more != self.next_cursor.is_some()
            || (self.events.is_empty() && self.has_more && !budget_stopped)
        {
            return Err(RuntimeContractError::new(
                RuntimeContractCode::InvalidRuntimeEventQueryPage,
            ));
        }
        let mut previous = 0;
        for event in &self.events {
            if event.sequence <= previous || event.sequence > self.snapshot_ledger_position {
                return Err(RuntimeContractError::new(
                    RuntimeContractCode::InvalidRuntimeEventQueryPage,
                ));
            }
            previous = event.sequence;
            let mut artifacts = std::collections::BTreeSet::new();
            for observation in &event.artifact_evictions {
                observation.validate().map_err(|_| {
                    RuntimeContractError::new(
                        RuntimeContractCode::InvalidRuntimeArtifactEvictionObservation,
                    )
                })?;
                if observation.through_sequence > self.snapshot_ledger_position
                    || !artifacts.insert(observation.artifact_id)
                {
                    return Err(RuntimeContractError::new(
                        RuntimeContractCode::InvalidRuntimeArtifactEvictionObservation,
                    ));
                }
            }
        }
        if let Some(cursor) = &self.next_cursor {
            cursor.validate()?;
            // #411 A51: a page cut by its count or its bytes goes on after its last row, so byte
            // trimming skips nothing; one cut only by the work budget goes on after the position
            // its read reached, every row before which it decided.
            let continues_after = match &self.read_scope {
                Some(scope)
                    if budget_stopped
                        && !scope.limits.contains(&crate::LedgerPageLimit::EventCount)
                        && !scope
                            .limits
                            .contains(&crate::LedgerPageLimit::ResponseBytes) =>
                {
                    Some(scope.scanned_through_position)
                }
                _ => self.events.last().map(|event| event.sequence),
            };
            if cursor.snapshot_ledger_position != self.snapshot_ledger_position
                || continues_after != Some(cursor.after_sequence)
            {
                return Err(RuntimeContractError::new(
                    RuntimeContractCode::InvalidRuntimeEventQueryPage,
                ));
            }
        }
        if let Some(scope) = &self.read_scope {
            let incomplete = scope
                .limits
                .contains(&crate::LedgerPageLimit::SourceIncomplete)
                || budget_stopped;
            if scope.scanned_through_position > self.snapshot_ledger_position
                || self
                    .events
                    .last()
                    .is_some_and(|event| event.sequence > scope.scanned_through_position)
                || scope.read_complete == incomplete
                || (self.has_more
                    != (scope.limits.contains(&crate::LedgerPageLimit::EventCount)
                        || scope
                            .limits
                            .contains(&crate::LedgerPageLimit::ResponseBytes)
                        || budget_stopped))
            {
                return Err(RuntimeContractError::new(
                    RuntimeContractCode::InvalidRuntimeEventReadScope,
                ));
            }
        } else if !self.run_recovery.is_empty() {
            return Err(RuntimeContractError::new(
                RuntimeContractCode::InvalidRuntimeEventReadScope,
            ));
        }
        let mut runs = std::collections::BTreeSet::new();
        for group in &self.run_recovery {
            if !runs.insert(group.run_id)
                || !self
                    .events
                    .iter()
                    .any(|event| event.links.run_id() == Some(&group.run_id))
                || (group.state == crate::LedgerRecoveryState::Unknown) == group.gaps.is_empty()
                || (group.state == crate::LedgerRecoveryState::Recovered
                    && (group.evidence.is_empty()
                        || group.evidence.iter().any(|item| item.success.is_none())))
            {
                return Err(RuntimeContractError::new(
                    RuntimeContractCode::InvalidRuntimeEventRecovery,
                ));
            }
            let mut previous_failure = 0;
            for item in &group.evidence {
                if item.failure.sequence <= previous_failure
                    || item.failure.sequence > self.snapshot_ledger_position
                    || item.success.is_some_and(|success| {
                        success.sequence <= item.failure.sequence
                            || success.sequence > self.snapshot_ledger_position
                            || success.event_id == item.failure.event_id
                    })
                {
                    return Err(RuntimeContractError::new(
                        RuntimeContractCode::InvalidRuntimeEventRecovery,
                    ));
                }
                previous_failure = item.failure.sequence;
            }
        }
        let encoded = serde_json::to_vec(self).map_err(|_| {
            RuntimeContractError::new(RuntimeContractCode::RuntimeEventQueryPageEncodeFailed)
        })?;
        if encoded.len() > MAX_RUNTIME_EVENT_QUERY_RESPONSE_BYTES {
            return Err(RuntimeContractError::new(
                SharedCode::RuntimeEventQueryResponseTooLarge,
            ));
        }
        Ok(())
    }

    pub fn events(&self) -> &[ProjectedEvent] {
        &self.events
    }

    pub const fn snapshot_ledger_position(&self) -> u64 {
        self.snapshot_ledger_position
    }

    pub const fn requested_limit(&self) -> u16 {
        self.requested_limit
    }

    pub const fn returned_count(&self) -> u16 {
        self.returned_count
    }

    pub const fn has_more(&self) -> bool {
        self.has_more
    }

    pub const fn next_cursor(&self) -> Option<&RuntimeEventQueryCursor> {
        self.next_cursor.as_ref()
    }

    pub fn with_projection_context(
        mut self,
        scope: crate::LedgerReadScope,
        run_recovery: Vec<crate::LedgerRunRecovery>,
    ) -> RuntimeContractResult<Self> {
        self.read_scope = Some(scope);
        self.run_recovery = run_recovery;
        self.validate()?;
        Ok(self)
    }

    pub const fn read_scope(&self) -> Option<&crate::LedgerReadScope> {
        self.read_scope.as_ref()
    }

    pub fn run_recovery(&self) -> &[crate::LedgerRunRecovery] {
        &self.run_recovery
    }
}

fn event_query_fingerprint(
    query: &EventQuery,
    profile: ProjectionProfile,
) -> RuntimeContractResult<String> {
    query
        .validate()
        .map_err(|error| RuntimeContractError::new(error.code()))?;
    let bytes = serde_json::to_vec(&(query, profile)).map_err(|_| {
        RuntimeContractError::new(RuntimeContractCode::RuntimeEventQueryFingerprintFailed)
    })?;
    Ok(format!("sha256:{:x}", Sha256::digest(bytes)))
}

impl RuntimeEventBatch {
    pub fn new(
        events: Vec<ProjectedEvent>,
        next_cursor: SubscriptionCursor,
        timed_out: bool,
    ) -> RuntimeContractResult<Self> {
        let batch = Self {
            events,
            next_cursor,
            timed_out,
        };
        batch.validate()?;
        Ok(batch)
    }

    pub fn validate(&self) -> RuntimeContractResult<()> {
        if self.events.len() > usize::from(MAX_RUNTIME_SUBSCRIPTION_EVENTS)
            || self.events.is_empty() != self.timed_out
        {
            return Err(RuntimeContractError::new(
                RuntimeContractCode::InvalidRuntimeEventBatch,
            ));
        }
        let mut previous = 0;
        for event in &self.events {
            if event.sequence <= previous || event.sequence > self.next_cursor.after_sequence {
                return Err(RuntimeContractError::new(
                    RuntimeContractCode::InvalidRuntimeEventBatch,
                ));
            }
            previous = event.sequence;
        }
        Ok(())
    }

    pub fn events(&self) -> &[ProjectedEvent] {
        &self.events
    }

    pub const fn next_cursor(&self) -> SubscriptionCursor {
        self.next_cursor
    }

    pub const fn timed_out(&self) -> bool {
        self.timed_out
    }
}

/// Upper bound on the changes of one `ConfigureSettings` (Workflow #387 D1b).
pub const MAX_CONFIG_SETTING_CHANGES: usize = 64;
/// Upper bound on one changed value, serialized.
pub const MAX_CONFIG_SETTING_VALUE_BYTES: usize = 8 * 1024;

/// One change of a `ConfigureSettings` request (Workflow #387 D1b, model v1.2 §5.6): `key` as
/// `config.parameters` names it, and its new value; without a value the key returns to its
/// configuration-file value.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ConfigSettingChange {
    pub key: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub value: Option<serde_json::Value>,
}

/// One setting a `ConfigureSettings` changed, as it is in effect afterwards (the receipt,
/// Workflow #387 model v1.2 §5.6): its value and where the value comes from.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ConfiguredSetting {
    pub key: String,
    pub value: crate::FactScalar,
    pub source: crate::ConfigParameterSource,
}

/// `ConfigureSettings`'s shape: 1 to [`MAX_CONFIG_SETTING_CHANGES`] changes, each key named once,
/// at most [`crate::MAX_CONFIG_MANIFEST_NAME_BYTES`] bytes of `a-z`, `0-9`, `_`, `.`, `:` and `-`
/// (every configuration key's spelling, and the outcome key `config_key`'s), each value at most
/// [`MAX_CONFIG_SETTING_VALUE_BYTES`] serialized. Whether a key exists, may change and takes the
/// value is the Runtime's answer.
fn validate_config_setting_changes(changes: &[ConfigSettingChange]) -> RuntimeContractResult<()> {
    let invalid = || RuntimeContractError::new(RuntimeContractCode::InvalidConfigureSettings);
    if changes.is_empty() || changes.len() > MAX_CONFIG_SETTING_CHANGES {
        return Err(invalid());
    }
    let mut keys = BTreeSet::new();
    for change in changes {
        if change.key.is_empty()
            || change.key.len() > crate::MAX_CONFIG_MANIFEST_NAME_BYTES
            || !change.key.bytes().all(|byte| {
                byte.is_ascii_lowercase()
                    || byte.is_ascii_digit()
                    || matches!(byte, b'_' | b'.' | b':' | b'-')
            })
            || !keys.insert(change.key.as_str())
        {
            return Err(invalid());
        }
        if let Some(value) = &change.value
            && !serde_json::to_vec(value)
                .is_ok_and(|bytes| bytes.len() <= MAX_CONFIG_SETTING_VALUE_BYTES)
        {
            return Err(invalid());
        }
    }
    Ok(())
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "operation", rename_all = "snake_case", deny_unknown_fields)]
pub enum RuntimeOperation {
    Health,
    RequestShutdown {
        target: RuntimeShutdownTarget,
    },
    /// The control plane's status. FGBG-1 (`runtime-client` 25): `with_pending_move` asks
    /// `emulator_host.pending_move` too ([`EmulatorHostStatus::pending_move`]), on any channel.
    /// Revision 49: `with_pause_expiry` asks for [`InstancePauseState::expires_at_unix_ms`] on
    /// a console connection. Revision 50: `with_handset_bindings` asks for the effective handset
    /// bindings. Revision 53: `with_standby` asks for [`RuntimeInstanceStatus::standby`] on any
    /// channel. The flags are independent and omitted when false. Send each only to a Runtime
    /// whose manifest includes its revision.
    Status {
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        with_pending_move: bool,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        with_pause_expiry: bool,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        with_handset_bindings: bool,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        with_standby: bool,
    },
    ProjectInterface {
        request: ProjectInterfaceRequest,
    },
    ProjectPolicyInputIdentity {
        as_of_ledger_position: u64,
    },
    MonitorStatus,
    /// Reads the Runtime's own fact store (a general read that records nothing).
    RuntimeFactSnapshot {
        /// FACT-PREFIX (`runtime-client` 27; `contracts/runtime-fact-store.md`, "Read operation"):
        /// the Runtime keeps only the records whose key starts with one of these, then builds and
        /// measures the answer, which then carries `records_total`. 1 to
        /// [`crate::MAX_RUNTIME_FACT_KEY_PREFIXES`] prefixes, each a valid start of a runtime fact
        /// key ([`crate::validate_runtime_fact_key_prefixes`]). Absent, the request serializes,
        /// and is answered, byte for byte as under revision 26. A Runtime of 26 or lower does not
        /// know the member and answers the whole store as if it were absent (an internally tagged
        /// unit variant passes over the members it does not name): a client sends it only to a
        /// Runtime whose manifest declares `runtime-client` 27 or later.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        key_prefixes: Option<Vec<String>>,
    },
    /// Reads one instance's facts (Workflow #389 MCP-4, register W2): a general read from memory
    /// that records nothing, like `Status`. `instance` is the registered instance alias; the
    /// answer is `RuntimeResult::InstanceFactSnapshot`.
    InstanceFactSnapshot {
        instance: String,
        /// Workflow #428 S168-LB1a (since 0.12.55, `runtime-client` 7;
        /// `contracts/instance-fact-store.md`, "The frame bound with long lists"): the Runtime
        /// keeps only the records whose key starts with it, then builds and measures the view.
        /// Absent, the request serializes and is answered as before.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        key_prefix: Option<String>,
        /// Workflow #503 FACT-P (since 0.12.105, `runtime-client` 16;
        /// `contracts/instance-fact-store.md`, "The frame bound with long lists"): one page of the
        /// view, the records after `page.after` in the view's order, cut by bytes, and the answer's
        /// `page`. Absent, the request serializes and is answered as before, its refusal past the
        /// frame included; a Runtime before 0.12.105 cannot decode it.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        page: Option<crate::InstanceFactPage>,
    },
    /// Reads the shadow measurement's state (Workflow #385 P-m, PERF §4.6; register §1.61 W15):
    /// a general read from memory that reads and records nothing in the ledger. The answer is
    /// `RuntimeResult::PerformanceStatus`.
    ///
    /// Since 0.12.196 (`runtime-client` 43): `with_ledger_check` asks how far the ledger's background
    /// check is too ([`LedgerCheckStatus`], the answer's `ledger_check`). Absent (false), the request
    /// serializes, and is answered, byte for byte as under revision 41. A Runtime of 41 or lower does
    /// not know the member and answers as if it were absent (an internally tagged unit variant
    /// passes over the members it does not name), so a client may send it to any Runtime.
    PerformanceStatus {
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        with_ledger_check: bool,
    },
    /// Reads what the scheduler's fact refresh waits for now (Workflow #384 D2-S5, D2 model
    /// §6 S5; register §1.68): a general read from memory that reads and records nothing in the
    /// ledger. The answer is `RuntimeResult::FactRefreshStatus`.
    FactRefreshStatus,
    /// Reads why each candidate of the latest policy evaluation did not run (Workflow #386 SR-6b,
    /// MCP-19a; register §1.143, §3 W5): a general read from the policy host's memory that reads
    /// and records nothing in the ledger. `instance` is a registered instance alias (every
    /// instance without it); `candidates: false` leaves out the candidate rows. The answer is
    /// `RuntimeResult::ScheduleExplanation`.
    ///
    /// Since 0.12.198 (`runtime-client` 45): `with_paused_tasks` asks for every task a pause holds
    /// too, on `instance` or on every one ([`SchedulePausedTasks`], the answer's `paused_tasks`),
    /// whatever the evaluation said of it. Absent (false), the request serializes, and is answered,
    /// byte for byte as under revision 44. A Runtime of 44 or lower cannot decode a request with it: a
    /// client sends it only to a Runtime whose manifest declares `runtime-client` 45 or later.
    ScheduleExplanation {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        instance: Option<String>,
        candidates: bool,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        with_paused_tasks: bool,
    },
    /// Reads what the Runtime knows about its own start (Workflow #421 INST-2; #421 deploy
    /// design §4): a general read from memory that reads and records nothing in the ledger. The
    /// answer is `RuntimeResult::StartReport`.
    ///
    /// Since 0.12.205 (`runtime-client` 55): `with_timings` asks how long each stage of the start
    /// and each instance's self-check took too ([`StartReportTimings`], the answer's `timings`).
    /// Absent (false), the request serializes, and is answered, byte for byte as before. A Runtime
    /// below 55 passes over the member (an internally tagged unit variant) and answers as if it
    /// were absent, so a client may send it to any Runtime that knows the operation.
    StartReport {
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        with_timings: bool,
    },
    ConfigureMonitor {
        instance_alias: String,
        policy: RuntimeMonitorPolicy,
    },
    ClearMonitor {
        instance_alias: String,
    },
    AcquireLease {
        instance_alias: String,
        holder_id: HolderId,
    },
    QueueLease {
        instance_alias: String,
        holder_id: HolderId,
        policy: LeaseQueuePolicy,
    },
    PollQueuedLease {
        queued_request_id: RequestId,
    },
    CancelQueuedLease {
        queued_request_id: RequestId,
    },
    CancelContainedTask {
        task_request_id: RequestId,
    },
    RenewLease {
        token: LeaseToken,
    },
    ReleaseLease {
        token: LeaseToken,
    },
    ObserveReadonly {
        instance_alias: String,
    },
    RecognizeArtifact {
        request: Box<SavedArtifactOcrRequest>,
    },
    ObserveContainedPage {
        instance_alias: String,
        request: ContainedObservationRequest,
    },
    RunContainedLabOperation {
        instance_alias: String,
        holder_id: HolderId,
        request: ContainedLabOperationRequest,
    },
    CaptureSequence {
        instance_alias: String,
        spec: CaptureSequenceSpec,
    },
    SafeReset {
        instance_alias: String,
        holder_id: HolderId,
    },
    ApplicationLifecycle {
        instance_alias: String,
        holder_id: HolderId,
        action: ApplicationLifecycleAction,
    },
    /// Start, stop or restart the emulator instance through its discovered provider. No lease
    /// is held, the per-instance fence is checked and the device session is closed before the
    /// provider is driven. Until Workflow #434 LAB-6S1b only a User+Ui or Cli+Cli request could
    /// issue it (the emulator control origin gate); since then any client envelope may.
    ControlEmulatorInstance {
        instance_alias: String,
        action: EmulatorInstanceAction,
    },
    /// Re-runs the provider's instance discovery on demand and reports every instance with
    /// its bound alias. Spawns the vendor tool (until Workflow #434 LAB-6S1b behind the emulator
    /// control origin gate); binds, leases and opens nothing and records one `command.validated`
    /// observation.
    DiscoverInstances,
    /// Pauses policy dispatch (Workflow #191 ps1). Until Workflow #434 LAB-6S1b only a User+Ui
    /// or Cli+Cli request could issue it; since then any client envelope may, the Lab's
    /// included. `Global` closes the dispatch gate for every instance; `Instance` closes it
    /// for one physical instance and then drains that instance's in-flight contained runs:
    /// they finish on their own within `drain_timeout_ms` (`1_000..=3_600_000` since HOLD-WAIT,
    /// `runtime-client` 24, before it `1_000..=600_000`; validated for both scopes, used only by
    /// `Instance`) or, under a person's pause, are asked to stop at their next checkpoint; a tool's
    /// hold asks none and fails when one is still in flight at the end of its caller's time.
    /// #480 PG-2c (register §1.472, `runtime-client` 12): `pause_mode` says what an instance pause
    /// does when something is still in the way at the end of its caller's time
    /// ([`SchedulingPauseMode`]); absent, it is `stand`. A Runtime of revision 11 or lower cannot
    /// decode a request that carries it (the operation denies unknown members).
    /// PAUSE-EXPIRY (`runtime-client` 28; `contracts/scheduling-pause.md`, "Persistence and
    /// expiry"): `expires_at_unix_ms`, the moment (the Runtime's clock) at which the Runtime lifts
    /// the pause by itself; only an instance pause of a tool's hold (`quiet_or_lift`) may carry it
    /// (`invalid_scheduling_pause_expiry_scope`, `invalid_scheduling_pause_expiry_mode`), within
    /// [`MIN_SCHEDULING_PAUSE_EXPIRY_AHEAD_MS`] and [`MAX_SCHEDULING_PAUSE_EXPIRY_AHEAD_MS`] of
    /// the Runtime's clock (`invalid_scheduling_pause_expiry`, judged by the Runtime). Absent, the
    /// request serializes byte for byte as revision 27's; a Runtime of revision 27 or lower cannot
    /// decode a request that carries it.
    PauseScheduling {
        scope: SchedulingPauseScope,
        pause_reason: SchedulingPauseReason,
        drain_timeout_ms: u64,
        #[serde(default)]
        pause_mode: SchedulingPauseMode,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        expires_at_unix_ms: Option<u64>,
    },
    /// Lifts the matching scheduling pause; any client envelope may send it, as
    /// `PauseScheduling` (Workflow #434 LAB-6S1b deleted their origin gate). With
    /// `expected` (Workflow #338 R4) only the pause of that owner epoch and scope revision is
    /// lifted; without it the resume is unconditional, as before. #479 PERSON fix round 1
    /// (`runtime-client` 19; `contracts/scheduling-pause.md`, "Resume"): `person_dealt_with`, a
    /// person's word that the page the named instance waits on (`health.application.person_required`)
    /// is dealt with: the resume also ends that wait. Absent when `false`, so a request without it
    /// serializes, and is answered, as revision 18's; a Runtime of revision 18 or lower cannot
    /// decode a request that carries it (the operation denies unknown members).
    ResumeScheduling {
        scope: SchedulingPauseScope,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        expected: Option<SchedulingPauseExpectation>,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        person_dealt_with: bool,
    },
    /// Reconnects one physical instance and self-checks it now (Workflow #317 sc3): the
    /// host's controlled preparation phase, under a dedicated preparation lease, closes a
    /// session the instance still holds (Workflow #191 h3), opens its input and capture
    /// backends and records the opens. The new session then stays open for the instance's
    /// next leases until an external command disconnects it (Workflow #191 H); a failed open,
    /// or an instance outside the multi-Nemu gate, closes it again. Until Workflow #434
    /// LAB-6S1b only a User+Ui or Cli+Cli request could issue it (the emulator control origin
    /// gate); since then any client envelope may. Since 0.12.200 (`runtime-client` 46;
    /// `contracts/provider-startup.md`, "The emulator under a number"): `accept_name`, a person's word
    /// that the emulator under the instance's number is the instance's own under this name, which the
    /// Runtime takes before the check when the emulator has it now, to the letter, and refuses the check
    /// otherwise (`emulator_name_not_accepted`). Absent, the request serializes as revision 45's; a
    /// Runtime of revision 45 or lower cannot decode one that carries it.
    SelfCheckInstance {
        instance_alias: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        accept_name: Option<String>,
    },
    /// Workflow #390 DRILL-1 (forced compromise T-08): a person's drill of one physical
    /// instance's stuck-recovery ladder, an option-two operation. The drill is admitted, climbs
    /// and is recorded like a ladder a trigger started, its own records tagged `drill`; with
    /// `mode` `plan` it never acts on the device, with `device` it climbs its rungs on the
    /// instance under the same key, admission and fences as a real ladder. A direct task run
    /// still starts no ladder. Until Workflow #434 LAB-6S1b only a User+Ui or Cli+Cli request
    /// could issue it (the emulator control origin gate: a drill may restart the emulator);
    /// since then any client envelope may.
    DrillRecoveryLadder {
        instance_alias: String,
        mode: crate::RecoveryDrillMode,
    },
    /// Workflow #432 AGT-1b (`contracts/agent-wake.md`, `runtime-client` 5): a person's test of the
    /// delivery to the registered channel `to`, through the real worker, body file, row and
    /// transport. Until Workflow #434 LAB-6S1b only a User+Ui or Cli+Cli request could issue it;
    /// since then any client envelope may, the Lab's `wake-test` included, and no tool of today's
    /// MCP server sends it. `instance_alias` only names an
    /// instance in the message; a test touches no instance, so it is not an instance's request.
    AgentWakeTest {
        to: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        instance_alias: Option<String>,
    },
    RunContainedTask {
        instance_alias: String,
        holder_id: HolderId,
        request: ContainedTaskRequest,
    },
    Input {
        token: LeaseToken,
        action: InputAction,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        frame: Option<InputFrameReference>,
    },
    PublishFact {
        record: FactRecord,
    },
    PublishFacts {
        observation: crate::FactObservation,
    },
    QueryEvents {
        query: EventQuery,
        profile: ProjectionProfile,
        page: RuntimeEventQueryPageRequest,
    },
    ReadMaterial {
        request: Box<RuntimeMaterialReadRequest>,
    },
    SubscribeEvents {
        request: RuntimeSubscriptionRequest,
    },
    RegisterDiagnosticSignature {
        definition: Box<crate::DiagnosticSignatureDefinition>,
    },
    MatchDiagnosticSignatures {
        request: Box<crate::RuntimeSignatureMatchRequest>,
    },
    RetireDiagnosticSignature {
        registration: crate::SignatureRegistrationRef,
    },
    DebugPackage {
        request: PackageDebugRequest,
    },
    ExportEvidence {
        request: RuntimeEvidenceExportRequest,
    },
    RecordAuthoringEvent {
        event: ResourceAuthoringEvent,
    },
    RecordDebugEvent {
        event: RuntimeDebugEvent,
    },
    ReleaseLabPin {
        target: crate::LabPinReleaseTarget,
    },
    RecordClientAction {
        action: ClientActionRecord,
    },
    // Workflow #513 A3 (0.12.137, `runtime-client` 22): `StartAgentSession`,
    // `ResumeAgentSession`, `AgentSessionStatus` and `RecordAgentResponse` are retired with the
    // agent dispatcher.
    PrepareStrategicReport {
        request: Box<RuntimeStrategicReportRequest>,
    },
    ProjectPolicyForward {
        request: Box<RuntimeForwardProjectionRequest>,
    },
    AssessPredictiveMaintenance {
        query: Box<RuntimeMaintenanceQuery>,
    },
    CompileProposal {
        proposal: Box<CatalogProposal>,
    },
    PromoteProposal {
        proposal: Box<CatalogProposal>,
    },
    /// Applies one instance resource target policy (Workflow #308 RT-S1a): the raw
    /// `actingcommand.resource-targets.v1` document (`1..=64 KiB`), parsed, checked and
    /// stored as the instance fact `session.resource_targets` by the Runtime, the only formal
    /// entry of that fact. Agent/Adapter only until Workflow #434 LAB-6S1b; since then any
    /// client envelope. Workflow #429 R-0 (register §1.213): with
    /// `expected_version` the table is replaced only while its version is that one (R-13c),
    /// `0` while the instance has no table (`ResourceTargetView` answers no `active`); the
    /// version is an opaque token compared only for equality. Since Workflow #455 T1-R
    /// (0.12.60), which builds R-13c's check of this member, another version is refused
    /// `fact_observation_version_conflict` (`fact_key` `session.resource_targets`,
    /// `current_version`) and nothing is written, and the `ui` channel takes the kind; before
    /// it a request that named the member was refused `not_implemented`.
    ApplyResourceTargets {
        document_json: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        expected_version: Option<u64>,
    },
    /// Reads what one instance can target and its stored resource target policy (Workflow #338
    /// R5). Read-only: records nothing and has no origin gate, like `Status`.
    ResourceTargetView {
        instance_alias: String,
    },
    /// Changes settings the Runtime may change while it runs (Workflow #387 D1b, model v1.2
    /// §5.6), all of them or none: a general instruction the three counters send, recorded as
    /// a command with the new `host.config_overrides` and `config.parameters.<section>` facts.
    /// A change without a value returns its key to the configuration-file value. Workflow #429
    /// R-0 (register §1.213): with `expected_version` the changes apply only while the
    /// settings' version is that one (R-4): the `config_version` that `SettingsConfigured` and
    /// `RuntimeFactSnapshot` answer, an opaque token compared only for equality. Since R-4
    /// (register §1.239, 0.12.36) another version is refused `fact_observation_version_conflict`
    /// (`fact_key` `host.config_overrides`, `current_version`) and nothing changes; before it a
    /// request that named it was refused `not_implemented`.
    ConfigureSettings {
        changes: Vec<ConfigSettingChange>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        expected_version: Option<u64>,
    },
    // Workflow #389 U-1: the shapes of the unified interface's new request kinds. Each slice
    // named below adds the behaviour; until then the host refuses the kind `not_implemented`.
    /// Binds this connection to its channel, once, right after `Health` (section 3.2; U-2).
    /// `via` names the counter that handed a Lab request over, on the Lab channel only.
    /// Workflow #434 LAB-6S1a (`runtime-client` 8): `initiator` is the word a Lab connection
    /// declares, one of the five Lab words, on the Lab channel only and never with `via`; absent,
    /// the request is the one of revision 7.
    BindChannel {
        channel: RuntimeChannel,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        via: Option<ChannelVia>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        initiator: Option<DeclaredInitiator>,
    },
    /// Puts one package into the loaded-package table, in memory only (section 6; U-3).
    LoadPack {
        entry: PackLoadEntry,
    },
    /// Takes one entry out of the loaded-package table, stopping first the runs that use it,
    /// and answers once they ended and reset or after `wait_ms` (section 6.4; U-3).
    UnloadPack {
        key: PackRegistryKey,
        wait_ms: u64,
    },
    // Workflow #429 R-0 (register §1.213, since 0.12.30; `runtime-client` 3): the player
    // workbench's request kinds (`workbench.rs`). Each slice named below adds the behaviour and
    // its shape checks; until then the host refuses the kind `not_implemented`.
    /// Runs now, as a direct run, the package `package_id` that a task bound to the instance
    /// references; the Runtime resolves the path (R-5). Answers as `RunContainedTask` does.
    RunInstanceTask {
        instance_alias: String,
        package_id: String,
        holder_id: HolderId,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        response_deadline_ms: Option<u64>,
    },
    /// Stops the instance's run `request_id`, a scheduled or a client-started one, and the
    /// Runtime resets the device itself; answers once it ended or after `wait_ms` (R-6).
    StopInstanceRun {
        instance_alias: String,
        request_id: RequestId,
        wait_ms: u64,
    },
    /// Replaces the rows of one package in one scope's `session.pack.schedule` list (R-8, built
    /// since 0.12.55); with `expected_version`, only while the list's version is that one (`0`:
    /// while the scope has no list). The host checks the rows (`session_pack_schedule_invalid`).
    EditPackSchedule {
        scope: crate::FactScope,
        package_id: String,
        rows: Vec<PackScheduleEditRow>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        expected_version: Option<u64>,
    },
    /// One change of one instance's resource target table, only while the table's version is
    /// `expected_version` (R-13c): `ResourceTargetView`'s `active.version`, or `0` while the
    /// view answers no `active` (the instance has no table in effect). Answers as
    /// `ApplyResourceTargets` does.
    EditResourceTarget {
        instance_alias: String,
        expected_version: u64,
        op: ResourceTargetEdit,
    },
    /// Reads the routine summary's health statistics from the host's memory, for one instance
    /// or every instance, by hour or by calendar day of the host's local clock; with
    /// `since_revision` only the buckets changed after it (R-12), a cursor good only within the
    /// `owner_epoch` the page that gave it answered. Reads and records nothing in the ledger.
    RoutineSummary {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        instance: Option<String>,
        granularity: RoutineSummaryGranularity,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        since_revision: Option<u64>,
    },
    /// Workflow #429 R-0c (register §1.216, since 0.12.30; `runtime-client` 3): reads, for one
    /// instance, each scope's pack schedule list version and, per package, whether it is
    /// schedulable now and which layer decided (R-8; `workbench.rs`, `PackScheduleView`). A
    /// general read that records nothing; before 0.12.55 (R-8) the host refused it
    /// `not_implemented`.
    PackScheduleView {
        instance_alias: String,
    },
    // Workflow #429 R-7a (register §1.233, since 0.12.35; `runtime-client` 4): the player hold's
    // two request kinds (`player_hold.rs`, contracts/player-hold.md). Until R-7b the host refuses
    // both `not_implemented` on every channel and records nothing.
    /// Takes the instance away from the Runtime for a person (R-7a §3.1): closes its gate, drains
    /// its in-flight runs within `drain_timeout_ms` (`1_000..=600_000`), hands the device back
    /// and closes its session, and answers once the hold is `held`. Until Workflow #434
    /// LAB-6S1b a source gate took `(User, Ui)`, `(Cli, Cli)` and `(Lab, Lab)` only; since then
    /// any client envelope.
    AcquirePlayerHold {
        instance_alias: String,
        drain_timeout_ms: u64,
    },
    /// Gives the instance back to the Runtime (R-7a §3.2), only while its hold is the one
    /// `expected` names; reconnects it when no pause holds it, else touches nothing. Until
    /// Workflow #434 LAB-6S1b deleted it, the source
    /// gate is the acquire's; every channel may end any hold (Alice's ruling 135). Without
    /// `startup_package` the release runs the startup package (`run`).
    ReleasePlayerHold {
        instance_alias: String,
        expected: PlayerHoldExpectation,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        startup_package: Option<PlayerHoldStartupChoice>,
    },
    // Workflow #463 V3 (Workflow #455 G-R2b; register §1.383, since 0.12.61; `runtime-client` 9;
    // `goals.rs`): one application's goals, read and set by name.
    /// Reads one application's goal page (`GoalView`): every entry of its game's `goals.json`,
    /// every variable a package the active catalog binds on it declares, each with its default,
    /// its stored value, who set it and whether it is in effect, and the stored values no entry
    /// offers any more. A general read that records nothing.
    GoalView {
        instance_alias: String,
    },
    /// Sets or clears one value of one application's goal page by its name (`EditGoal`), with
    /// `expected_version` only while the goal record's version is that one (`0`: no record). Under
    /// the fact write gate the Runtime compares the version, then checks the name and the value
    /// against the record it is about to change (`goal_value_invalid`), then replaces or removes
    /// the one row of the record.
    EditGoal {
        instance_alias: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        expected_version: Option<u64>,
        op: GoalEdit,
    },
    // Workflow #455 RR4b-1 (register §1.557, since 0.12.104; `runtime-client` 15; `goals.rs`): the
    // goal page in pages, a read no client of revision 14 sends.
    /// Reads one page of one part of an application's goal page (`GoalPageView`): its records with
    /// their positions, a table's options or one ladder's positions, after `cursor` (the page
    /// before's `next`), at most `limit` rows (1 to 512; without it the part's default). A general
    /// read that records nothing. Workflow #522 BOOK-B5-3 (`runtime-client` 41): `with_book` also
    /// asks the part `needs` which holdings its numbers took from the application's resource book
    /// (`booked_pools` of its row `set`); of every other part it asks nothing. Absent (false), the
    /// request serializes, and the page answers, byte for byte as under revision 40. A client sends
    /// it only to a Runtime whose manifest declares `runtime-client` 41 or later.
    GoalPageView {
        instance_alias: String,
        part: GoalPagePart,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        cursor: Option<GoalPageCursor>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        limit: Option<u32>,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        with_book: bool,
    },
    // Workflow #513 B1-1a (since 0.12.131; `runtime-client` 21; `instance_change.rs`): a change of
    // one instance's entry while the Runtime runs, a request no client of revision 20 sends.
    /// Compares a configuration file with the configuration in use and answers the one instance
    /// whose entry differs (`ApplyInstanceChange`): with `dry_run` the file is the candidate
    /// `part` names (a file name beside the configuration file, of the form the Lab writes its
    /// candidates in; never a path), whose sha256 must be `config_sha256` (`sha256:` and 64
    /// lowercase hexadecimal digits); nothing is recorded and nothing changes. Without `dry_run`
    /// the change is applied, which a Runtime that applies no change refuses. External runners E4
    /// (`runtime-client` 40): `with_paused_tasks` also asks an apply of the external runners for the
    /// tasks a pause of their own rule still holds over a runner it registered
    /// ([`RunnerPausedTask`]); of a dry run and of any other change it asks nothing. Absent (false),
    /// the request serializes, and the change answers, byte for byte as under revision 39. A client
    /// sends it only to a Runtime whose manifest declares `runtime-client` 40 or later.
    ///
    /// Since 0.12.200 (`runtime-client` 46): `with_device` also asks an apply that registers the
    /// instance anew on its device for the one it had and the one it has now
    /// ([`InstanceDeviceChange`]); of a dry run and of any other change it asks nothing. Absent
    /// (false), the request serializes, and the change answers, byte for byte as under revision 45. A
    /// client sends it only to a Runtime whose manifest declares `runtime-client` 46 or later.
    ApplyInstanceChange {
        config_sha256: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        part: Option<String>,
        dry_run: bool,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        with_paused_tasks: bool,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        with_device: bool,
        /// Revision 51: a binding-only change against an exact earlier selection. Never
        /// combine with a configuration candidate or either of the other extensions.
        #[serde(
            default,
            skip_serializing_if = "Option::is_none",
            deserialize_with = "handset_binding::present_member"
        )]
        expected_binding: Option<Box<HandsetBindingExpectation>>,
        /// Revision 52: the complete named group, instead of a single ungrouped instance.
        #[serde(
            default,
            skip_serializing_if = "Option::is_none",
            deserialize_with = "handset_binding::present_member"
        )]
        expected_group_binding: Option<Box<HandsetGroupBindingExpectation>>,
    },
    // Workflow #392 (since 0.12.137; `runtime-client` 22; `display_rule.rs`): the rule a frame of a
    // size is judged under on an instance, a read no client of revision 21 sends.
    /// Answers how the Runtime's own frame gate judges a frame of `frame_width` x
    /// `frame_height` device pixels on the instance `instance_alias` for a package of `game` whose
    /// base is `base_width` x `base_height` (`DisplayRuleView`): the display layout rule a Lab
    /// request of such a package takes there (the game root's declaration, else the instance's
    /// rule, else none), and the kind of the frame's map or the gate's refusal. The frame shows
    /// itself, with the insets a Lab request's frame of the instance takes. The caller names the
    /// game and, when it knows it, the base of the package it asks about (both sides or neither);
    /// without a base the Runtime takes the one coordinate space of the game's packages it holds
    /// as admitted. The coordinator's rulings of 12-05 (item 19): `rotation` is the display's
    /// rotation as a frame's capture geometry records it (`CaptureGeometry::rotation`), which
    /// only an instance that declares a device model needs under a rule on the safe area, to
    /// find the insets its declaration gives such a frame; absent, or
    /// `not_provided_by_source`, it is unknown. A general read that records nothing and touches
    /// no device.
    ///
    /// Since 0.12.198 (`runtime-client` 45): `frame_id`, in place of `rotation`, the frame the size
    /// is of, by the identity the Runtime answered an observation of the instance with
    /// (`ReadonlyObservation`'s artifact). The Runtime takes the rotation that frame's producer
    /// recorded with it, which no answer to a client carries, and the answer says it
    /// (`DisplayRuleView.frame_rotation`). It holds the latest frames of each instance in memory; of
    /// one it does not hold, or of another size, the rotation stays unknown, as without the member.
    /// With `rotation` too the request is refused. Absent, the request serializes, and is answered,
    /// byte for byte as under revision 44. A Runtime of 44 or lower cannot decode a request with it: a
    /// client sends it only to a Runtime whose manifest declares `runtime-client` 45 or later.
    DisplayRuleView {
        instance_alias: String,
        game: String,
        frame_width: u32,
        frame_height: u32,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        base_width: Option<u32>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        base_height: Option<u32>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        rotation: Option<crate::CaptureRotationObservation>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        frame_id: Option<FrameId>,
    },
    // POOL-VIEW (`runtime-client` 23; `pool_view.rs`): one application's pools read now, a read no
    // client of revision 22 sends.
    /// Reads the pools of the application `instance_alias` uses (`PoolView`): for each pool of the
    /// active catalog that covers it, its reading as it stands now, where it comes from, its
    /// capacity, its regeneration rule and the names the game root's files give it. A general read
    /// that records nothing and stores nothing. Workflow #522 BOOK-B5-1 (`runtime-client` 39):
    /// `with_book` also asks what the application's resource book says beside the readings
    /// ([`PoolViewBook`]). Absent (false), the request serializes, and the view answers, byte for byte
    /// as under revision 38. A client sends it only to a Runtime whose manifest declares
    /// `runtime-client` 39 or later.
    PoolView {
        instance_alias: String,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        with_book: bool,
    },
    // Workflow #515 FOCUS-READ (`runtime-client` 31; `foreground_view.rs`): what is in front of
    // one instance's device now, a read no client of revision 30 sends.
    /// Reads what is in front of the device of `instance_alias` now (`ForegroundView`): the
    /// activity Android reports as resumed, as the switch before a run reads it, and the window
    /// that holds the focus of each display. A general read through the instance's ADB endpoint
    /// that records nothing and writes and invalidates no fact.
    ForegroundView {
        instance_alias: String,
    },
    // Workflow #468 S4b (`runtime-client` 32; `query_runs.rs`): one page of a window's runs, a read
    // no client of revision 31 sends.
    /// Reads one page of the runs of a window (`QueryRuns`): the ledger's run index chooses the
    /// runs and each run's own records give its row, at one snapshot, under the coverage the index
    /// answers it with (`contracts/global-ledger-query.md`, "QueryRuns by the run index"). A
    /// general read that records nothing.
    QueryRuns {
        request: Box<QueryRunsRequest>,
    },
    // Realtime S2 (`runtime-client` 33; `realtime.rs`; the coordinator's rulings of 12-20): a
    // takeover's realtime state, a request no client of revision 32 sends.
    /// Declares the takeover of the application `instance_alias` realtime or normal, or asks what
    /// a realtime takeover does after a press, to resume, to step or, since revision 42, to press
    /// under a paused battle in one action, or, since revision 44, hands it over with its battle on
    /// (`RealtimeControl`), under the hold whose pause reason is `hold_reason`: the application's own
    /// pause, that reason and a deadline, or the request is refused before anything is read or
    /// written. `holder_id` is the holder the request's own lease takes where an action judges and
    /// presses (Realtime S3). A debugging operation; not on the UI list.
    RealtimeControl {
        instance_alias: String,
        holder_id: HolderId,
        hold_reason: SchedulingPauseReason,
        action: RealtimeAction,
    },
    // The console's live view, S0 (since 0.12.181; `runtime-client` 34; `live_view.rs`; the
    // coordinator's rulings of 12-20): the four requests of a view, which no client of revision 33
    // sends. Each is a general read on the UI list; S2 (0.12.182) serves them, and since S5
    // (0.12.194, `ledger` 20) the open is recorded, the other three record nothing of their own.
    /// Opens a live view of the device of the application `instance_alias` (`OpenLiveView`): any
    /// application on the device may name it, and the view shows that device whichever
    /// application's session takes a frame. `request` is the size of the pictures, the most frames
    /// a second and the lease. With `window_for` (`runtime-client` 47) the view is a scaled video
    /// window on that instance's device, never a feed of frames taken for work.
    OpenLiveView {
        instance_alias: String,
        request: LiveViewRequest,
    },
    /// Renews the lease of the view `view_id` by its length again (`RenewLiveView`).
    RenewLiveView {
        view_id: u64,
    },
    /// Closes the view `view_id` (`CloseLiveView`).
    CloseLiveView {
        view_id: u64,
    },
    /// Reads the view `view_id`, or without it every view the request's connection opened
    /// (`LiveViewStatus`).
    LiveViewStatus {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        view_id: Option<u64>,
    },
    /// `runtime-client` 48: request or poll exclusive control, refresh the authoritative frame,
    /// perform one gesture or hand control back. Since 57 also exclusive control on the window's
    /// live video: a press on a frame of it, and the word that somebody is there. Only on the
    /// window's own connection.
    LiveViewControl {
        instance_alias: String,
        view_id: u64,
        action: LiveViewControlAction,
    },
    // A pause lifted by hand (since 0.12.183; `runtime-client` 36; `task_pause_lift.rs`; the
    // coordinator's rulings of 12-20 on lifting a pause by hand): a request no client of revision
    // 35 sends.
    /// Lifts the pause that holds the pair (`task_id`, the application `instance_alias`)
    /// (`LiftTaskPause`): with `decision_id`, only while the pause is that dispatch's; `reason` is
    /// the closed word of why. The Runtime records the lift once, and the pair is admitted again at
    /// its next due evaluation. A general instruction; on the UI list.
    LiftTaskPause {
        instance_alias: String,
        task_id: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        decision_id: Option<String>,
        reason: TaskPauseLiftReason,
    },
    // Workflow #285 (since 0.12.206; `runtime-client` 56; `ledger_hold.rs`): two requests no client of
    // revision 55 sends.
    /// Makes one ledger hold, lets one go, or takes in exported ones (`LedgerHold`): what a hold
    /// covers is left where it is by everything that removes by age. A general instruction; on the UI
    /// list.
    LedgerHold {
        action: crate::LedgerHoldAction,
    },
    /// Reads every ledger hold (`LedgerHoldView`): a general read from memory that records nothing;
    /// on the UI list.
    LedgerHoldView,
    // Workflow #285 (since 0.12.206; `runtime-client` 58; `reclaimed_runs.rs`): a request no client of
    // revision 57 sends.
    /// Reads what the ledger says of the reclaiming of the records of `runs`, 1 to
    /// [`MAX_RECLAIMED_RUNS`] of them, each once (`ReclaimedRuns`): which class of them was taken out
    /// because its look-back is over, how many and when. A reader that has read a run asks it
    /// afterwards, and so knows what is missing by plan from what was never recorded. A general read
    /// that records nothing; on the UI list.
    ReclaimedRuns {
        runs: Vec<RunId>,
    },
}

impl RuntimeOperation {
    /// The status read, as every revision sends it (no optional members).
    pub const fn status() -> Self {
        Self::Status {
            with_pending_move: false,
            with_pause_expiry: false,
            with_handset_bindings: false,
            with_standby: false,
        }
    }

    /// FGBG-1 (`runtime-client` 25): the status read that asks `emulator_host.pending_move` too.
    pub const fn status_with_pending_move() -> Self {
        Self::Status {
            with_pending_move: true,
            with_pause_expiry: false,
            with_handset_bindings: false,
            with_standby: false,
        }
    }

    /// Revision 49: the console asks for instance pause deadlines, optionally alongside a move.
    pub const fn status_with_pause_expiry(with_pending_move: bool) -> Self {
        Self::Status {
            with_pending_move,
            with_pause_expiry: true,
            with_handset_bindings: false,
            with_standby: false,
        }
    }

    /// Revision 50: ask for the effective handset bindings alongside the instance registry.
    pub const fn status_with_handset_bindings() -> Self {
        Self::Status {
            with_pending_move: false,
            with_pause_expiry: false,
            with_handset_bindings: true,
            with_standby: false,
        }
    }

    /// Revision 53: ask how each instance's standby stands, in the same read as the pending move
    /// (25) and the pause deadlines (49) where a client shows those too.
    pub const fn status_with_standby(with_pending_move: bool, with_pause_expiry: bool) -> Self {
        Self::Status {
            with_pending_move,
            with_pause_expiry,
            with_handset_bindings: false,
            with_standby: true,
        }
    }

    /// The performance status, as every revision sends it (`PerformanceStatus` without
    /// `with_ledger_check`).
    pub const fn performance_status() -> Self {
        Self::PerformanceStatus {
            with_ledger_check: false,
        }
    }

    /// Since 0.12.196 (`runtime-client` 43): the performance status with how far the ledger's
    /// background check is.
    pub const fn performance_status_with_ledger_check() -> Self {
        Self::PerformanceStatus {
            with_ledger_check: true,
        }
    }

    /// The start report, as every revision sends it (`StartReport` without `with_timings`).
    pub const fn start_report() -> Self {
        Self::StartReport {
            with_timings: false,
        }
    }

    /// Since 0.12.205 (`runtime-client` 55): the start report with how long each stage of the start
    /// and each instance's self-check took.
    pub const fn start_report_with_timings() -> Self {
        Self::StartReport { with_timings: true }
    }

    /// The whole read of the Runtime's own facts, as every revision sends it
    /// (`RuntimeFactSnapshot` without `key_prefixes`).
    pub const fn runtime_fact_snapshot() -> Self {
        Self::RuntimeFactSnapshot { key_prefixes: None }
    }

    /// FACT-PREFIX (`runtime-client` 27): the read of the Runtime's own facts whose key starts with
    /// one of `key_prefixes`.
    pub fn runtime_fact_snapshot_by_prefixes<S: AsRef<str>>(key_prefixes: &[S]) -> Self {
        Self::RuntimeFactSnapshot {
            key_prefixes: Some(
                key_prefixes
                    .iter()
                    .map(|prefix| prefix.as_ref().to_owned())
                    .collect(),
            ),
        }
    }

    pub fn acquire_lease(instance_alias: impl Into<String>, holder_id: IssuedHolderId) -> Self {
        Self::AcquireLease {
            instance_alias: instance_alias.into(),
            holder_id: *holder_id.transport(),
        }
    }

    pub fn queue_lease(
        instance_alias: impl Into<String>,
        holder_id: IssuedHolderId,
        policy: LeaseQueuePolicy,
    ) -> Self {
        Self::QueueLease {
            instance_alias: instance_alias.into(),
            holder_id: *holder_id.transport(),
            policy,
        }
    }

    pub fn safe_reset(instance_alias: impl Into<String>, holder_id: IssuedHolderId) -> Self {
        Self::SafeReset {
            instance_alias: instance_alias.into(),
            holder_id: *holder_id.transport(),
        }
    }

    pub fn application_lifecycle(
        instance_alias: impl Into<String>,
        holder_id: IssuedHolderId,
        action: ApplicationLifecycleAction,
    ) -> Self {
        Self::ApplicationLifecycle {
            instance_alias: instance_alias.into(),
            holder_id: *holder_id.transport(),
            action,
        }
    }

    pub fn run_contained_task(
        instance_alias: impl Into<String>,
        holder_id: IssuedHolderId,
        request: ContainedTaskRequest,
    ) -> Self {
        Self::RunContainedTask {
            instance_alias: instance_alias.into(),
            holder_id: *holder_id.transport(),
            request,
        }
    }

    pub fn validate(&self) -> RuntimeContractResult<()> {
        match self {
            Self::RequestShutdown { target } => target.validate(),
            Self::Health
            | Self::Status { .. }
            | Self::MonitorStatus
            | Self::RuntimeFactSnapshot { key_prefixes: None }
            | Self::PerformanceStatus { .. }
            | Self::FactRefreshStatus
            | Self::StartReport { .. }
            | Self::DiscoverInstances
            | Self::PollQueuedLease { .. }
            | Self::CancelQueuedLease { .. }
            | Self::CancelContainedTask { .. }
            | Self::LedgerHoldView => Ok(()),
            // Workflow #285: the alias a new range names and the action's own shape (names, the two
            // times, an import's holds; `invalid_arguments`). The names in use, the run and the clock
            // only the Runtime knows.
            Self::LedgerHold { action } => {
                if let Some(instance_alias) = action.instance_alias() {
                    validate_instance_alias(instance_alias)?;
                }
                action.validate()
            }
            Self::QueryEvents { query, page, .. } => {
                query.validate().map_err(|_| {
                    RuntimeContractError::new(RuntimeContractCode::InvalidEventQueryBounds)
                })?;
                page.validate()
            }
            // Workflow #468 S4b: the request as its contract type checks it, a refusal
            // `invalid_query_runs`.
            Self::QueryRuns { request } => request.validate().map_err(RuntimeContractError::from),
            // Workflow #285: 1 to `MAX_RECLAIMED_RUNS` runs, each once, else `invalid_arguments`. A run
            // the ledger has no record of is one nothing is said of.
            Self::ReclaimedRuns { runs } => {
                if reclaimed_runs::reclaimed_runs_valid(runs) {
                    Ok(())
                } else {
                    Err(RuntimeContractError::new(SharedCode::InvalidArguments))
                }
            }
            // Realtime S2: the alias, the hold's reason and the action's own shape (a step's
            // `run_ms`, a press's input and `run_ms`, `invalid_realtime_control`); what only the
            // Runtime knows (the hold, the declaration) is the host's.
            Self::RealtimeControl {
                instance_alias,
                hold_reason,
                action,
                ..
            } => {
                validate_instance_alias(instance_alias)?;
                validate_scheduling_pause_reason(hold_reason.as_str())?;
                action.validate()
            }
            // The console's live view, S0: the alias and the request's bounds
            // (`invalid_live_view_request`); a view id is any number, and which views exist only
            // the Runtime knows.
            Self::OpenLiveView {
                instance_alias,
                request,
            } => {
                validate_instance_alias(instance_alias)?;
                request.validate().map_err(RuntimeContractError::from)
            }
            Self::RenewLiveView { .. } | Self::CloseLiveView { .. } | Self::LiveViewStatus { .. } => {
                Ok(())
            }
            Self::LiveViewControl {
                instance_alias,
                view_id,
                action,
            } => {
                validate_instance_alias(instance_alias)?;
                if *view_id == 0 || !action.is_well_formed() {
                    return Err(RuntimeContractError::new(
                        RuntimeContractCode::InvalidLiveViewControl,
                    ));
                }
                Ok(())
            }
            // A pause lifted by hand: the alias, the task and the dispatch when given (each 1 to
            // `MAX_TASK_PAUSE_LIFT_ID_BYTES` bytes without a control character, else
            // `invalid_arguments`); the word is one of its closed list by its type. Which pause
            // holds the pair only the Runtime knows.
            Self::LiftTaskPause {
                instance_alias,
                task_id,
                decision_id,
                ..
            } => {
                validate_instance_alias(instance_alias)?;
                if task_pause_lift_id_valid(task_id)
                    && decision_id
                        .as_deref()
                        .is_none_or(task_pause_lift_id_valid)
                {
                    Ok(())
                } else {
                    Err(RuntimeContractError::new(SharedCode::InvalidArguments))
                }
            }
            Self::ReadMaterial { request } => request.validate(),
            Self::ProjectInterface { request } => request.validate().map_err(|_| {
                RuntimeContractError::new(RuntimeContractCode::InvalidProjectInterfaceRequest)
            }),
            Self::ProjectPolicyInputIdentity {
                as_of_ledger_position,
            } => {
                if *as_of_ledger_position == 0 {
                    return Err(RuntimeContractError::new(
                        RuntimeContractCode::InvalidPolicyInputPosition,
                    ));
                }
                Ok(())
            }
            Self::SubscribeEvents { request } => request.validate(),
            Self::RegisterDiagnosticSignature { definition } => {
                definition.validate().map_err(|_| {
                    RuntimeContractError::new(RuntimeContractCode::InvalidSignatureDefinition)
                })
            }
            Self::MatchDiagnosticSignatures { request } => request.validate().map_err(|_| {
                RuntimeContractError::new(RuntimeContractCode::InvalidSignatureMatchRequest)
            }),
            Self::RetireDiagnosticSignature { registration } => {
                registration.validate().map_err(|_| {
                    RuntimeContractError::new(RuntimeContractCode::InvalidSignatureRegistration)
                })
            }
            Self::DebugPackage { request } => request.validate(),
            Self::ExportEvidence { request } => request.validate(),
            Self::RecordAuthoringEvent { event } => event.validate(),
            Self::RecordDebugEvent { event } => event.validate(),
            Self::ReleaseLabPin { target } => target
                .validate()
                .map_err(|_| RuntimeContractError::new(SharedCode::InvalidLabPinReleaseTarget)),
            Self::RecordClientAction { action } => action
                .validate()
                .map_err(|_| RuntimeContractError::new(RuntimeContractCode::InvalidClientAction)),
            Self::PublishFact { record } => record
                .validate()
                .map_err(|error| RuntimeContractError::new(error.code())),
            Self::PublishFacts { observation } => observation
                .validate()
                .map_err(|error| RuntimeContractError::new(error.code())),
            Self::PrepareStrategicReport { request } => request.validate(),
            Self::ProjectPolicyForward { request } => request.validate(),
            Self::AssessPredictiveMaintenance { query } => query.validate(),
            Self::CompileProposal { proposal } | Self::PromoteProposal { proposal } => {
                proposal.validate().map_err(|_| {
                    RuntimeContractError::new(RuntimeContractCode::InvalidCatalogProposal)
                })
            }
            Self::ApplyResourceTargets { document_json, .. } => {
                if document_json.is_empty()
                    || document_json.len() > crate::MAX_RESOURCE_TARGETS_DOCUMENT_BYTES
                {
                    return Err(RuntimeContractError::new(
                        SharedCode::ResourceTargetsDocumentInvalid,
                    ));
                }
                Ok(())
            }
            Self::ConfigureSettings { changes, .. } => validate_config_setting_changes(changes),
            // Workflow #429 R-0: the workbench kinds' shape checks come with the slices that add
            // their behaviour; until then only the instance alias is checked, as for every
            // request that names one.
            Self::RunInstanceTask { instance_alias, .. }
            | Self::StopInstanceRun { instance_alias, .. }
            | Self::EditResourceTarget { instance_alias, .. } => {
                validate_instance_alias(instance_alias)
            }
            Self::RoutineSummary { instance, .. } => {
                instance.as_deref().map_or(Ok(()), validate_instance_alias)
            }
            // Workflow #429 R-8: the host checks the rows and the package (the runtime-host code
            // `session_pack_schedule_invalid`), as it checks a published list of the key.
            Self::EditPackSchedule { scope, .. } => match scope {
                crate::FactScope::Instance { instance_id } => validate_instance_alias(instance_id),
                crate::FactScope::Server { .. } | crate::FactScope::Game { .. } => Ok(()),
            },
            // Workflow #429 R-7a (§3.1 step 1, §3.2 step 1): the shapes (the source gate after
            // them went with Workflow #434 LAB-6S1b).
            Self::AcquirePlayerHold {
                instance_alias,
                drain_timeout_ms,
            } => {
                validate_instance_alias(instance_alias)?;
                if !(MIN_PLAYER_HOLD_DRAIN_TIMEOUT_MS..=MAX_PLAYER_HOLD_DRAIN_TIMEOUT_MS)
                    .contains(drain_timeout_ms)
                {
                    return Err(RuntimeContractError::new(
                        RuntimeContractCode::InvalidPlayerHoldDrainTimeout,
                    ));
                }
                Ok(())
            }
            Self::ReleasePlayerHold {
                instance_alias,
                expected,
                ..
            } => {
                validate_instance_alias(instance_alias)?;
                expected.validate()
            }
            Self::AcquireLease { instance_alias, .. }
            | Self::ObserveReadonly { instance_alias }
            | Self::SafeReset { instance_alias, .. }
            | Self::ApplicationLifecycle { instance_alias, .. }
            | Self::ControlEmulatorInstance { instance_alias, .. }
            | Self::ClearMonitor { instance_alias }
            | Self::ResourceTargetView { instance_alias }
            // Workflow #429 R-0c: only the alias until R-8, as for R-0's kinds.
            | Self::PackScheduleView { instance_alias }
            // Workflow #463 V3: the alias; the Runtime judges the name and the value
            // (`goal_value_invalid`).
            | Self::GoalView { instance_alias }
            | Self::EditGoal { instance_alias, .. }
            // POOL-VIEW: the alias alone.
            | Self::PoolView { instance_alias, .. }
            // Workflow #515 FOCUS-READ: the alias alone.
            | Self::ForegroundView { instance_alias } => validate_instance_alias(instance_alias),
            // Workflow #455 RR4b-1: the alias, then the part's names, the limit and the cursor's
            // form and part; what only the Runtime knows (a moved source, a name the root does
            // not have) is the host's.
            Self::GoalPageView {
                instance_alias,
                part,
                cursor,
                limit,
                ..
            } => {
                validate_instance_alias(instance_alias)?;
                if goals::goal_page_view_well_formed(part, cursor.as_ref(), *limit) {
                    Ok(())
                } else {
                    Err(RuntimeContractError::new(
                        RuntimeContractCode::InvalidGoalPageView,
                    ))
                }
            }
            // FACT-PREFIX: 1 to MAX_RUNTIME_FACT_KEY_PREFIXES starts of a runtime fact key.
            Self::RuntimeFactSnapshot {
                key_prefixes: Some(prefixes),
            } => crate::validate_runtime_fact_key_prefixes(prefixes)
                .map_err(|error| RuntimeContractError::new(error.code())),
            // Workflow #428 S168-LB1a: a key prefix is a non-empty start of an instance fact key.
            // Workflow #503 FACT-P: a page's cursor names a record's place, a key and a scope.
            Self::InstanceFactSnapshot {
                instance,
                key_prefix,
                page,
            } => {
                validate_instance_alias(instance)?;
                key_prefix.as_deref().map_or(Ok(()), |prefix| {
                    crate::fact::validate_fact_key_prefix(prefix)
                        .map_err(|error| RuntimeContractError::new(error.code()))
                })?;
                page.as_ref()
                    .and_then(|page| page.after.as_ref())
                    .map_or(Ok(()), |after| {
                        after
                            .validate()
                            .map_err(|error| RuntimeContractError::new(error.code()))
                    })
            }
            Self::ScheduleExplanation { instance, .. } => {
                instance.as_deref().map_or(Ok(()), validate_instance_alias)
            }
            Self::ConfigureMonitor {
                instance_alias,
                policy,
            } => {
                validate_instance_alias(instance_alias)?;
                policy.validate().map_err(|_| {
                    RuntimeContractError::new(RuntimeContractCode::InvalidRuntimeMonitorPolicy)
                })
            }
            Self::QueueLease {
                instance_alias,
                policy,
                ..
            } => {
                validate_instance_alias(instance_alias)?;
                policy.validate()
            }
            Self::PauseScheduling {
                scope,
                pause_reason,
                drain_timeout_ms,
                pause_mode,
                expires_at_unix_ms,
            } => {
                scope.validate()?;
                validate_scheduling_pause_reason(pause_reason.as_str())?;
                if !(MIN_SCHEDULING_PAUSE_DRAIN_TIMEOUT_MS..=MAX_SCHEDULING_PAUSE_DRAIN_TIMEOUT_MS)
                    .contains(drain_timeout_ms)
                {
                    return Err(RuntimeContractError::new(
                        RuntimeContractCode::InvalidSchedulingPauseDrainTimeout,
                    ));
                }
                // PAUSE-EXPIRY: a deadline only on an instance pause of a tool's hold; its bounds
                // are the Runtime's clock's, judged by the Runtime.
                if expires_at_unix_ms.is_some() {
                    if scope.instance_alias().is_none() {
                        return Err(RuntimeContractError::new(
                            RuntimeContractCode::InvalidSchedulingPauseExpiryScope,
                        ));
                    }
                    if *pause_mode != SchedulingPauseMode::QuietOrLift {
                        return Err(RuntimeContractError::new(
                            RuntimeContractCode::InvalidSchedulingPauseExpiryMode,
                        ));
                    }
                }
                Ok(())
            }
            Self::ResumeScheduling {
                scope, expected, ..
            } => {
                scope.validate()?;
                if let Some(expected) = expected {
                    expected.validate()?;
                }
                Ok(())
            }
            // Since 0.12.200: a name as a discovery binding records one; whether the emulator has it
            // is the host's to read.
            Self::SelfCheckInstance {
                instance_alias,
                accept_name,
            } => {
                validate_instance_alias(instance_alias)?;
                if accept_name.as_deref().is_none_or(|name| {
                    !name.is_empty()
                        && name.len() <= crate::MAX_DISCOVERED_INSTANCE_NAME_BYTES
                        && !name.chars().any(char::is_control)
                }) {
                    Ok(())
                } else {
                    Err(RuntimeContractError::new(
                        RuntimeContractCode::InvalidAcceptedEmulatorName,
                    ))
                }
            }
            Self::DrillRecoveryLadder { instance_alias, .. } => {
                validate_instance_alias(instance_alias)
            }
            // Workflow #432 AGT-1b: `to` is opaque here; the host answers a name that is no
            // registered channel's `agent_wake_channel_unknown`.
            Self::AgentWakeTest { instance_alias, .. } => match instance_alias {
                Some(instance_alias) => validate_instance_alias(instance_alias),
                None => Ok(()),
            },
            Self::RecognizeArtifact { request } => request.validate(),
            Self::RenewLease { token } | Self::ReleaseLease { token } => token.validate(),
            Self::CaptureSequence {
                instance_alias,
                spec,
            } => {
                validate_instance_alias(instance_alias)?;
                spec.validate()
            }
            Self::Input {
                token,
                action,
                frame,
            } => {
                if let Some(frame) = frame {
                    frame.validate()?;
                }
                token.validate()?;
                action.validate()
            }
            Self::RunContainedTask {
                instance_alias,
                request,
                ..
            } => {
                validate_instance_alias(instance_alias)?;
                request.validate()
            }
            Self::ObserveContainedPage {
                instance_alias,
                request,
            } => {
                validate_instance_alias(instance_alias)?;
                request.validate()
            }
            Self::RunContainedLabOperation {
                instance_alias,
                request,
                ..
            } => {
                validate_instance_alias(instance_alias)?;
                request.validate()
            }
            // Workflow #389 U-2: `via` exists only on the Lab channel (section 3.2 rule 7), a
            // shape check. No channel judgement here (section 3.1): one binding per connection
            // is the host's (`channel_binding_exists`). Workflow #434 LAB-6S1a: an initiator only
            // on the Lab channel, without `via`, and only one of the five Lab words.
            Self::BindChannel {
                channel,
                via,
                initiator,
            } => {
                if ChannelBinding::requested(*channel, *via, initiator.as_ref()).is_some() {
                    Ok(())
                } else {
                    Err(RuntimeContractError::new(
                        RuntimeContractCode::InvalidBindChannel,
                    ))
                }
            }
            // Workflow #389 U-1: the package entries' checks come with U-3's `pack_registry_`
            // codes.
            Self::LoadPack { .. } | Self::UnloadPack { .. } => Ok(()),
            // Workflow #513 B1-1a: the part's name and the file's sha256 are judged against the
            // configuration file the Runtime reads, which only the Runtime knows
            // (`instance_change_refused`).
            Self::ApplyInstanceChange {
                expected_binding: None,
                expected_group_binding: None,
                ..
            } => Ok(()),
            Self::ApplyInstanceChange {
                config_sha256,
                part,
                dry_run,
                with_paused_tasks,
                with_device,
                expected_binding,
                expected_group_binding,
            } => {
                validate_canonical_sha256(config_sha256)?;
                let valid = match (expected_binding, expected_group_binding) {
                    (Some(one), None) => one.is_well_formed(*dry_run),
                    (None, Some(group)) => group.is_well_formed(*dry_run),
                    _ => false,
                };
                if part.is_some() || *with_paused_tasks || *with_device || !valid {
                    return Err(RuntimeContractError::new(RuntimeErrorCode::InvalidRequest));
                }
                Ok(())
            }
            // Workflow #392: the alias, a game a root's directory may be named (one path segment),
            // a frame of at least one pixel a side and a base of both sides, each at least one
            // pixel, or none (the coordinator's rulings of 12-05: one side alone is refused). Any
            // `rotation` of the closed form is taken (item 19: an unknown one is no refusal). Since
            // 0.12.198: a rotation stated beside the frame it would be read from is refused, so the
            // two never disagree.
            Self::DisplayRuleView {
                instance_alias,
                game,
                frame_width,
                frame_height,
                base_width,
                base_height,
                rotation,
                frame_id,
            } => {
                validate_instance_alias(instance_alias)?;
                if !crate::package::bundle_identifier(game)
                    || (rotation.is_some() && frame_id.is_some())
                {
                    return Err(RuntimeContractError::new(SharedCode::InvalidArguments));
                }
                let base_well_formed = match (base_width, base_height) {
                    (Some(width), Some(height)) => *width > 0 && *height > 0,
                    (None, None) => true,
                    _ => false,
                };
                if *frame_width == 0 || *frame_height == 0 || !base_well_formed {
                    return Err(RuntimeContractError::new(
                        RuntimeContractCode::InvalidFrameDimensions,
                    ));
                }
                Ok(())
            }
        }
    }

    pub fn instance_alias(&self) -> Option<&str> {
        match self {
            Self::AcquireLease { instance_alias, .. }
            | Self::QueueLease { instance_alias, .. }
            | Self::ObserveReadonly { instance_alias }
            | Self::CaptureSequence { instance_alias, .. }
            | Self::ObserveContainedPage { instance_alias, .. }
            | Self::RunContainedLabOperation { instance_alias, .. }
            | Self::SafeReset { instance_alias, .. }
            | Self::ApplicationLifecycle { instance_alias, .. }
            | Self::ControlEmulatorInstance { instance_alias, .. }
            | Self::RunContainedTask { instance_alias, .. }
            | Self::ConfigureMonitor { instance_alias, .. }
            | Self::ClearMonitor { instance_alias }
            // Workflow #429 R-0 (review L4): the workbench's instance-bound kinds, so that the
            // request door contains their failures against their instance (#419 ISO-M).
            | Self::RunInstanceTask { instance_alias, .. }
            | Self::StopInstanceRun { instance_alias, .. }
            | Self::EditResourceTarget { instance_alias, .. }
            // Workflow #463 V3: the goal edit, bound to one instance as R-0's edit.
            | Self::EditGoal { instance_alias, .. }
            // Workflow #429 R-7a: the player hold's two kinds, bound to one instance as R-0's.
            | Self::AcquirePlayerHold { instance_alias, .. }
            | Self::ReleasePlayerHold { instance_alias, .. }
            // Workflow #515 FOCUS-READ: the read of one instance's device, whose failure the
            // request door contains against that instance as a read-only observation's.
            | Self::ForegroundView { instance_alias }
            // Realtime S2: a takeover's realtime state of one application, whose failure the
            // request door contains against that instance.
            | Self::RealtimeControl { instance_alias, .. }
            // The console's live view, S0: the view of the device of the application it names,
            // whose failure the request door contains against that instance.
            | Self::OpenLiveView { instance_alias, .. }
            | Self::LiveViewControl { instance_alias, .. } => Some(instance_alias),
            Self::RecordClientAction { action } => action.instance_alias(),
            _ => None,
        }
    }

    pub const fn lease_token(&self) -> Option<&LeaseToken> {
        match self {
            Self::RenewLease { token }
            | Self::ReleaseLease { token }
            | Self::Input { token, .. } => Some(token),
            _ => None,
        }
    }
}

impl fmt::Debug for RuntimeOperation {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(match self {
            Self::Health => "RuntimeOperation::Health",
            Self::RequestShutdown { .. } => "RuntimeOperation::RequestShutdown",
            Self::Status { .. } => "RuntimeOperation::Status",
            Self::ProjectInterface { .. } => {
                "RuntimeOperation::ProjectInterface(<version-negotiation>)"
            }
            Self::ProjectPolicyInputIdentity { .. } => {
                "RuntimeOperation::ProjectPolicyInputIdentity(<ledger-position>)"
            }
            Self::MonitorStatus => "RuntimeOperation::MonitorStatus",
            Self::RuntimeFactSnapshot { .. } => "RuntimeOperation::RuntimeFactSnapshot",
            Self::InstanceFactSnapshot { .. } => {
                "RuntimeOperation::InstanceFactSnapshot(<redacted>)"
            }
            Self::PerformanceStatus { .. } => "RuntimeOperation::PerformanceStatus",
            Self::FactRefreshStatus => "RuntimeOperation::FactRefreshStatus",
            Self::ScheduleExplanation { .. } => "RuntimeOperation::ScheduleExplanation(<redacted>)",
            Self::StartReport { .. } => "RuntimeOperation::StartReport",
            Self::ConfigureMonitor { .. } => "RuntimeOperation::ConfigureMonitor(<redacted>)",
            Self::ClearMonitor { .. } => "RuntimeOperation::ClearMonitor(<redacted>)",
            Self::AcquireLease { .. } => "RuntimeOperation::AcquireLease(<redacted>)",
            Self::QueueLease { .. } => "RuntimeOperation::QueueLease(<redacted>)",
            Self::PollQueuedLease { .. } => "RuntimeOperation::PollQueuedLease(<opaque-request>)",
            Self::CancelQueuedLease { .. } => {
                "RuntimeOperation::CancelQueuedLease(<opaque-request>)"
            }
            Self::CancelContainedTask { .. } => {
                "RuntimeOperation::CancelContainedTask(<opaque-request>)"
            }
            Self::RenewLease { .. } => "RuntimeOperation::RenewLease(<opaque-token>)",
            Self::ReleaseLease { .. } => "RuntimeOperation::ReleaseLease(<opaque-token>)",
            Self::ObserveReadonly { .. } => "RuntimeOperation::ObserveReadonly(<redacted>)",
            Self::RecognizeArtifact { .. } => "RuntimeOperation::RecognizeArtifact(<redacted>)",
            Self::ObserveContainedPage { .. } => {
                "RuntimeOperation::ObserveContainedPage(<contained-resource>)"
            }
            Self::RunContainedLabOperation { .. } => {
                "RuntimeOperation::RunContainedLabOperation(<contained-resource>)"
            }
            Self::CaptureSequence { .. } => "RuntimeOperation::CaptureSequence(<redacted>)",
            Self::SafeReset { .. } => "RuntimeOperation::SafeReset(<redacted>)",
            Self::ApplicationLifecycle { .. } => {
                "RuntimeOperation::ApplicationLifecycle(<redacted>)"
            }
            Self::ControlEmulatorInstance { .. } => {
                "RuntimeOperation::ControlEmulatorInstance(<redacted>)"
            }
            Self::DiscoverInstances => "RuntimeOperation::DiscoverInstances",
            Self::PauseScheduling { .. } => "RuntimeOperation::PauseScheduling(<redacted>)",
            Self::ResumeScheduling { .. } => "RuntimeOperation::ResumeScheduling(<redacted>)",
            Self::SelfCheckInstance { .. } => "RuntimeOperation::SelfCheckInstance(<redacted>)",
            Self::DrillRecoveryLadder { .. } => "RuntimeOperation::DrillRecoveryLadder(<redacted>)",
            Self::AgentWakeTest { .. } => "RuntimeOperation::AgentWakeTest(<redacted>)",
            Self::RunContainedTask { .. } => "RuntimeOperation::RunContainedTask(<redacted>)",
            Self::Input { .. } => "RuntimeOperation::Input(<redacted>)",
            Self::PublishFact { .. } => "RuntimeOperation::PublishFact(<typed-fact>)",
            Self::PublishFacts { .. } => "RuntimeOperation::PublishFacts(<typed-observation>)",
            Self::QueryEvents { .. } => "RuntimeOperation::QueryEvents(<typed-query>)",
            Self::ReadMaterial { .. } => "RuntimeOperation::ReadMaterial(<committed-reference>)",
            Self::SubscribeEvents { .. } => "RuntimeOperation::SubscribeEvents(<typed-query>)",
            Self::RegisterDiagnosticSignature { .. } => {
                "RuntimeOperation::RegisterDiagnosticSignature(<typed-definition>)"
            }
            Self::MatchDiagnosticSignatures { .. } => {
                "RuntimeOperation::MatchDiagnosticSignatures(<frozen-input>)"
            }
            Self::RetireDiagnosticSignature { .. } => {
                "RuntimeOperation::RetireDiagnosticSignature(<registration>)"
            }
            Self::DebugPackage { .. } => "RuntimeOperation::DebugPackage(<redacted>)",
            Self::ExportEvidence { .. } => "RuntimeOperation::ExportEvidence(<redacted>)",
            Self::RecordAuthoringEvent { .. } => {
                "RuntimeOperation::RecordAuthoringEvent(<redacted>)"
            }
            Self::RecordDebugEvent { .. } => {
                "RuntimeOperation::RecordDebugEvent(<typed-debug-event>)"
            }
            Self::ReleaseLabPin { .. } => "RuntimeOperation::ReleaseLabPin(<typed-target>)",
            Self::RecordClientAction { .. } => {
                "RuntimeOperation::RecordClientAction(<typed-redacted-action>)"
            }
            Self::PrepareStrategicReport { .. } => {
                "RuntimeOperation::PrepareStrategicReport(<typed-planning-document>)"
            }
            Self::ProjectPolicyForward { .. } => {
                "RuntimeOperation::ProjectPolicyForward(<typed-planning-documents>)"
            }
            Self::AssessPredictiveMaintenance { .. } => {
                "RuntimeOperation::AssessPredictiveMaintenance(<typed-ledger-query>)"
            }
            Self::CompileProposal { .. } => "RuntimeOperation::CompileProposal(<typed-proposal>)",
            Self::PromoteProposal { .. } => "RuntimeOperation::PromoteProposal(<typed-proposal>)",
            Self::ApplyResourceTargets { .. } => {
                "RuntimeOperation::ApplyResourceTargets(<document>)"
            }
            Self::ResourceTargetView { .. } => "RuntimeOperation::ResourceTargetView(<redacted>)",
            Self::ConfigureSettings { .. } => "RuntimeOperation::ConfigureSettings(<redacted>)",
            Self::BindChannel { .. } => "RuntimeOperation::BindChannel(<channel>)",
            Self::LoadPack { .. } => "RuntimeOperation::LoadPack(<redacted>)",
            Self::UnloadPack { .. } => "RuntimeOperation::UnloadPack(<redacted>)",
            Self::RunInstanceTask { .. } => "RuntimeOperation::RunInstanceTask(<redacted>)",
            Self::StopInstanceRun { .. } => "RuntimeOperation::StopInstanceRun(<redacted>)",
            Self::EditPackSchedule { .. } => "RuntimeOperation::EditPackSchedule(<redacted>)",
            Self::EditResourceTarget { .. } => "RuntimeOperation::EditResourceTarget(<redacted>)",
            Self::RoutineSummary { .. } => "RuntimeOperation::RoutineSummary(<redacted>)",
            Self::PackScheduleView { .. } => "RuntimeOperation::PackScheduleView(<redacted>)",
            Self::AcquirePlayerHold { .. } => "RuntimeOperation::AcquirePlayerHold(<redacted>)",
            Self::ReleasePlayerHold { .. } => "RuntimeOperation::ReleasePlayerHold(<redacted>)",
            Self::GoalView { .. } => "RuntimeOperation::GoalView(<redacted>)",
            Self::EditGoal { .. } => "RuntimeOperation::EditGoal(<redacted>)",
            Self::GoalPageView { .. } => "RuntimeOperation::GoalPageView(<redacted>)",
            Self::ApplyInstanceChange { .. } => "RuntimeOperation::ApplyInstanceChange(<redacted>)",
            Self::DisplayRuleView { .. } => "RuntimeOperation::DisplayRuleView(<redacted>)",
            Self::PoolView { .. } => "RuntimeOperation::PoolView(<redacted>)",
            Self::ForegroundView { .. } => "RuntimeOperation::ForegroundView(<redacted>)",
            Self::QueryRuns { .. } => "RuntimeOperation::QueryRuns(<typed-query>)",
            Self::RealtimeControl { .. } => "RuntimeOperation::RealtimeControl(<redacted>)",
            Self::OpenLiveView { .. } => "RuntimeOperation::OpenLiveView(<redacted>)",
            Self::RenewLiveView { .. } => "RuntimeOperation::RenewLiveView(<view>)",
            Self::CloseLiveView { .. } => "RuntimeOperation::CloseLiveView(<view>)",
            Self::LiveViewStatus { .. } => "RuntimeOperation::LiveViewStatus(<view>)",
            Self::LiveViewControl { .. } => "RuntimeOperation::LiveViewControl(<redacted>)",
            Self::LiftTaskPause { .. } => "RuntimeOperation::LiftTaskPause(<redacted>)",
            Self::LedgerHold { .. } => "RuntimeOperation::LedgerHold(<redacted>)",
            Self::LedgerHoldView => "RuntimeOperation::LedgerHoldView",
            Self::ReclaimedRuns { .. } => "RuntimeOperation::ReclaimedRuns(<runs>)",
        })
    }
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RuntimeRequest {
    schema_version: String,
    request_id: RequestId,
    correlation_id: CorrelationId,
    #[serde(skip_serializing_if = "Option::is_none")]
    causation_id: Option<CausationId>,
    actor: EventActor,
    source: EventSource,
    submitted_at_unix_ms: u64,
    operation: RuntimeOperation,
    /// Workflow #378 A4 (request v4, model section 7.1): how much of the receipt's outcome the
    /// client wants, `codes` or `full`; absent, the class default of its source applies
    /// ([`Self::receipt_detail`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    detail: Option<Detail>,
}

impl RuntimeRequest {
    pub fn new(
        request_id: IssuedRequestId,
        correlation_id: IssuedCorrelationId,
        causation_id: Option<IssuedCausationId>,
        actor: EventActor,
        source: EventSource,
        submitted_at_unix_ms: u64,
        operation: RuntimeOperation,
    ) -> RuntimeContractResult<Self> {
        let request = Self {
            schema_version: RUNTIME_REQUEST_SCHEMA_VERSION.to_string(),
            request_id: *request_id.transport(),
            correlation_id: *correlation_id.transport(),
            causation_id: causation_id.map(|value| *value.transport()),
            actor,
            source,
            submitted_at_unix_ms,
            operation,
            detail: None,
        };
        request.validate()?;
        Ok(request)
    }

    /// This request asking for the given receipt detail (Workflow #378 A4): it overrides the
    /// class default of the request's source.
    #[must_use]
    pub const fn with_detail(mut self, detail: Detail) -> Self {
        self.detail = Some(detail);
        self
    }

    /// The receipt detail this request asks for, if it names one.
    pub const fn detail(&self) -> Option<Detail> {
        self.detail
    }

    /// The detail its receipt is written with (model section 7.1): the request's own, else the
    /// class default of its source, codes only for the console (`source: ui`) and the full
    /// outcome for every other client.
    pub fn receipt_detail(&self) -> Detail {
        let class_default = if self.source == EventSource::Ui {
            Detail::Codes
        } else {
            Detail::Full
        };
        self.detail.unwrap_or(class_default)
    }

    pub fn validate(&self) -> RuntimeContractResult<ValidatedRuntimeRequest<'_>> {
        if self.schema_version != RUNTIME_REQUEST_SCHEMA_VERSION {
            return Err(RuntimeContractError::new(
                RuntimeContractCode::UnsupportedRequestSchema,
            ));
        }
        if self.submitted_at_unix_ms == 0 {
            return Err(RuntimeContractError::new(
                RuntimeContractCode::InvalidRequestTimestamp,
            ));
        }
        // Workflow #434 LAB-6S1b (contracts/lab-two-entries.md §2.4): no request is judged here
        // by its origin. The envelope is checked only against the client set, a shape rule of
        // the envelope. The origin gates this function held before 0.12.58 (shutdown, install
        // transition, authoring, signatures, debugging, governance, emulator control, scheduling
        // pause, the agent wake test, fact publication by family, the agent dispatcher's kinds,
        // the player hold) are gone; the host's own checks of the governance and installation
        // kinds went with those kinds (Workflow #434 LAB-6S4a, 0.12.63).
        if !valid_client_origin(self.actor, self.source) {
            return Err(RuntimeContractError::new(
                RuntimeContractCode::InvalidClientOrigin,
            ));
        }
        // Fact publication (Workflow #308 slice 4a-2; Workflow #411 B15 R6), a content rule: no
        // observation mixes two key families.
        let fact_keys = match &self.operation {
            RuntimeOperation::PublishFact { record } => Some(vec![record.key.as_str()]),
            RuntimeOperation::PublishFacts { observation } => Some(
                observation
                    .records
                    .iter()
                    .map(|record| record.key.as_str())
                    .collect::<Vec<_>>(),
            ),
            _ => None,
        };
        if let Some(keys) = fact_keys {
            let families = keys
                .iter()
                .map(|key| crate::fact_key_family(key))
                .collect::<std::collections::BTreeSet<_>>();
            if families.len() > 1 {
                return Err(RuntimeContractError::new(
                    RuntimeContractCode::FactOriginMixed,
                ));
            }
        }
        self.operation.validate()?;
        Ok(ValidatedRuntimeRequest {
            request: self,
            channel: None,
        })
    }

    pub const fn request_id(&self) -> RequestId {
        self.request_id
    }

    pub const fn correlation_id(&self) -> CorrelationId {
        self.correlation_id
    }

    pub const fn actor(&self) -> EventActor {
        self.actor
    }

    pub const fn source(&self) -> EventSource {
        self.source
    }

    pub const fn submitted_at_unix_ms(&self) -> u64 {
        self.submitted_at_unix_ms
    }

    pub const fn operation(&self) -> &RuntimeOperation {
        &self.operation
    }
}

impl fmt::Debug for RuntimeRequest {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("RuntimeRequest")
            .field("schema_version", &self.schema_version)
            .field("request_id", &self.request_id)
            .field("correlation_id", &self.correlation_id)
            .field("actor", &self.actor)
            .field("source", &self.source)
            .field("submitted_at_unix_ms", &self.submitted_at_unix_ms)
            .field("operation", &self.operation)
            .field("detail", &self.detail)
            .finish()
    }
}

#[derive(Debug)]
pub struct ValidatedRuntimeRequest<'a> {
    request: &'a RuntimeRequest,
    /// Workflow #389 U-2: the channel the door tagged the request with (section 3.1 duty 3);
    /// `None` for a request that never passed the door (the host's own requests) and for the
    /// handshake of a connection not bound yet.
    channel: Option<ChannelBinding>,
}

impl ValidatedRuntimeRequest<'_> {
    pub const fn request_id(&self) -> RequestId {
        self.request.request_id
    }

    /// The request tagged with the channel of the connection it came on (Workflow #389 U-2).
    #[must_use]
    pub fn with_channel(mut self, channel: Option<ChannelBinding>) -> Self {
        self.channel = channel;
        self
    }

    /// The channel the door tagged the request with (Workflow #389 U-2).
    pub const fn channel(&self) -> Option<ChannelBinding> {
        self.channel
    }

    pub fn event_links(
        &self,
        instance_id: Option<InstanceId>,
        lease_id: Option<LeaseId>,
        action_id: Option<ActionId>,
    ) -> EventLinksDraft {
        EventLinksDraft::from_verified_runtime(
            instance_id,
            self.request.request_id,
            self.request.correlation_id,
            self.request.causation_id,
            lease_id,
            action_id,
        )
    }

    pub fn task_event_links(&self, task_id: IssuedTaskId, run_id: IssuedRunId) -> EventLinksDraft {
        self.event_links(None, None, None)
            .with_task_id(task_id)
            .with_run_id(run_id)
    }

    /// Rebinds task/run identities already validated from this request's durable contained-task
    /// chain. This is only for recovery of an interrupted request replay with the same request and
    /// correlation identities.
    pub fn contained_task_recovery_event_links(
        &self,
        instance_id: InstanceId,
        lease_id: Option<LeaseId>,
        task_id: crate::TaskId,
        run_id: RunId,
        action_id: Option<ActionId>,
    ) -> EventLinksDraft {
        EventLinksDraft::from_verified_runtime(
            Some(instance_id),
            self.request.request_id,
            self.request.correlation_id,
            self.request.causation_id,
            lease_id,
            action_id,
        )
        .with_task_id(IssuedTaskId::from_verified_transport(task_id))
        .with_run_id(IssuedRunId::from_verified_transport(run_id))
    }

    pub fn task_artifact_links(&self, run_id: IssuedRunId) -> ArtifactLinksDraft {
        self.artifact_links().with_run_id(run_id)
    }

    pub fn artifact_links(&self) -> ArtifactLinksDraft {
        ArtifactLinksDraft::default().with_correlation_id(
            IssuedCorrelationId::from_verified_transport(self.request.correlation_id),
        )
    }

    pub const fn correlation_id(&self) -> CorrelationId {
        self.request.correlation_id
    }

    pub const fn actor(&self) -> EventActor {
        self.request.actor
    }

    pub const fn source(&self) -> EventSource {
        self.request.source
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RuntimeReceiptState {
    Admitted,
    Observed,
    Queued,
    Denied,
    Completed,
    Failed,
    Cancelled,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TerminalEvent {
    pub sequence: u64,
    pub event_id: EventId,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ContainedTaskCancellationReason {
    DeadlineExceeded,
    ClientRequested,
    RecoveredAfterRestart,
    /// An instance scheduling pause asked the run to stop after its drain timeout
    /// (`contained_task_paused`, Workflow #191 ps1).
    PausedByOperator,
    /// Workflow #386 (register S2, runtime-client revision 2): a run the Runtime started itself
    /// was still active when a blackout started (`blackout_run_stopped`). SR-4b writes it.
    BlackoutStop,
    /// Workflow #385 (register P7, runtime-client revision 2): performance pacing ended a policy
    /// run to be rerun (`perf_run_yielded`, `perf_hold_expired`). P-k and P-h write it.
    PerformanceYield,
}

impl ContainedTaskCancellationReason {
    /// The reason of a cancelled terminal from the code of its committed outcome (Workflow #338
    /// R1, ledger revision 3): the three cancellation codes map to their reason, the runtime
    /// host's blackout stop to `BlackoutStop` and its two pacing endings to `PerformanceYield`
    /// (Workflow #383 SH-1, register S2, P7), any other code or none to `RecoveredAfterRestart`.
    pub fn from_failure_code(failure_code: Option<&crate::outcome::CodeStr>) -> Self {
        match failure_code {
            Some(code) if *code == RuntimeErrorCode::ContainedTaskDeadlineExceeded.code() => {
                Self::DeadlineExceeded
            }
            Some(code) if *code == RuntimeErrorCode::ContainedTaskCancelled.code() => {
                Self::ClientRequested
            }
            Some(code) if *code == RuntimeErrorCode::ContainedTaskPaused.code() => {
                Self::PausedByOperator
            }
            // The runtime host's codes (its registry `SchedulingRuleHostCode`,
            // `ShapeHostCode`): the contract names them by spelling.
            Some(code) if code.as_str() == "blackout_run_stopped" => Self::BlackoutStop,
            Some(code) if matches!(code.as_str(), "perf_run_yielded" | "perf_hold_expired") => {
                Self::PerformanceYield
            }
            _ => Self::RecoveredAfterRestart,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ContainedTaskLeaseTerminal {
    Released,
    Expired,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "state", rename_all = "snake_case", deny_unknown_fields)]
pub enum ContainedTaskCancellationStatus {
    Pending {
        deadline_monotonic_ms: u64,
    },
    RecoveryRequired {
        #[serde(skip_serializing_if = "Option::is_none")]
        deadline_monotonic_ms: Option<u64>,
    },
    Terminal {
        #[serde(skip_serializing_if = "Option::is_none")]
        deadline_monotonic_ms: Option<u64>,
        /// How the cancelled run ended (Workflow #378 A4: receipt v2 reserves `outcome` for the
        /// envelope, model section 8.1).
        task_result: TaskOutcome,
        #[serde(skip_serializing_if = "Option::is_none")]
        reason: Option<ContainedTaskCancellationReason>,
        task_terminal: TerminalEvent,
        lease_terminal: TerminalEvent,
        lease_disposition: ContainedTaskLeaseTerminal,
    },
}

impl ContainedTaskCancellationStatus {
    fn validate(&self) -> RuntimeContractResult<()> {
        match self {
            Self::Pending {
                deadline_monotonic_ms,
            } if *deadline_monotonic_ms == 0 => Err(RuntimeContractError::new(
                RuntimeContractCode::InvalidContainedTaskCancellationStatus,
            )),
            Self::RecoveryRequired {
                deadline_monotonic_ms: Some(0),
            } => Err(RuntimeContractError::new(
                RuntimeContractCode::InvalidContainedTaskCancellationStatus,
            )),
            Self::Terminal {
                deadline_monotonic_ms,
                task_result,
                reason,
                task_terminal,
                lease_terminal,
                ..
            } if deadline_monotonic_ms.is_some_and(|deadline| deadline == 0)
                || task_terminal.sequence == 0
                || lease_terminal.sequence == 0
                || task_terminal == lease_terminal
                || (*task_result == TaskOutcome::Cancelled) != reason.is_some() =>
            {
                Err(RuntimeContractError::new(
                    RuntimeContractCode::InvalidContainedTaskCancellationStatus,
                ))
            }
            _ => Ok(()),
        }
    }
}

/// The Runtime's wire error codes are a registry of their own (Workflow #378 A2a,
/// `crate::codes`); this path keeps naming them.
pub use crate::codes::RuntimeErrorCode;

/// The Runtime's typed view of a refusal or failure: its closed error code, whether the host is
/// halted (`fatal`), the current holder of a busy instance and when to retry. Receipt v2
/// (Workflow #378 A4) carries it inside its `outcome` ([`Self::receipt_outcome`],
/// [`Self::from_receipt_outcome`]); the lab operation and material read failure records keep it
/// as their own member.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RuntimeErrorProjection {
    pub code: RuntimeErrorCode,
    pub fatal: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub current_holder_id: Option<HolderId>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub current_lease_id: Option<LeaseId>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub retry_after_ms: Option<u64>,
}

/// The outcome keys of a receipt's projection values (Workflow #378 model section 7.2).
const RUNTIME_CODE_KEY: &str = "runtime_code";
const HOST_HALTED_KEY: &str = "host_halted";
const HOLDER_ID_KEY: &str = "holder_id";
const LEASE_ID_KEY: &str = "lease_id";
const RETRY_AFTER_MS_KEY: &str = "retry_after_ms";
/// Workflow #429 R-4: the edit-version token now, in a `fact_observation_version_conflict`.
const CURRENT_VERSION_KEY: &str = "current_version";
/// #419 SUB-LAG-1: the cursor to subscribe again from, in a `subscription_lagged`.
const RESUME_AFTER_SEQUENCE_KEY: &str = "resume_after_sequence";

impl RuntimeErrorProjection {
    pub const fn new(code: RuntimeErrorCode, fatal: bool) -> Self {
        Self {
            code,
            fatal,
            current_holder_id: None,
            current_lease_id: None,
            retry_after_ms: None,
        }
    }

    pub const fn with_holder(mut self, holder_id: HolderId, lease_id: LeaseId) -> Self {
        self.current_holder_id = Some(holder_id);
        self.current_lease_id = Some(lease_id);
        self
    }

    pub const fn with_retry_after(mut self, retry_after_ms: u64) -> Self {
        self.retry_after_ms = Some(retry_after_ms);
        self
    }

    /// This projection as the outcome of a denied or failed receipt (Workflow #378 A4, model
    /// section 7.2). The Runtime's specific code `top` is the top code, and the projection's
    /// Runtime error code its `runtime_code` value; without a specific code (or when it is the
    /// Runtime error code itself) the Runtime error code is the top. `operation` says where the
    /// request failed, `fatal` travels as `host_halted`, the current holder as `holder_id` and
    /// `lease_id`, and `retry_after_ms` stays.
    pub fn receipt_outcome(&self, top: Option<Code>, operation: Option<Location>) -> Outcome {
        let runtime_code = self.code.code();
        let mut outcome = match top {
            Some(top) if top != runtime_code => Outcome::new(top).runtime_code(runtime_code),
            _ => Outcome::new(runtime_code),
        };
        if let Some(operation) = operation {
            outcome = outcome.operation(operation);
        }
        self.receipt_state_values(outcome)
    }

    /// The receipt values of this projection on `outcome`, which its producer built with the
    /// values its code declares (Workflow #378 A4): a code whose catalog entry requires values
    /// tops a denied or failed receipt only with them. The projection's Runtime error code is
    /// the `runtime_code` value unless it is the outcome's own code; `host_halted`, the holder
    /// and `retry_after_ms` follow as in [`Self::receipt_outcome`].
    pub fn with_receipt_values(&self, outcome: Outcome) -> Outcome {
        let runtime_code = self.code.code();
        let outcome = if outcome.code().as_str() == runtime_code.as_str() {
            outcome
        } else {
            outcome.runtime_code(runtime_code)
        };
        self.receipt_state_values(outcome)
    }

    /// `fatal` as `host_halted`, the current holder as `holder_id` and `lease_id`, and
    /// `retry_after_ms`.
    fn receipt_state_values(&self, outcome: Outcome) -> Outcome {
        let mut outcome = outcome.host_halted(self.fatal);
        if let Some(holder_id) = self.current_holder_id.as_ref().and_then(id_text) {
            outcome = outcome.holder_id(holder_id);
        }
        if let Some(lease_id) = self.current_lease_id.as_ref().and_then(id_text) {
            outcome = outcome.lease_id(lease_id);
        }
        if let Some(retry_after_ms) = self.retry_after_ms {
            outcome = outcome.retry_after_ms(retry_after_ms);
        }
        outcome
    }

    /// The projection a denied or failed receipt's outcome carries (Workflow #378 A4): its
    /// Runtime error code is the `runtime_code` value, or the top code when that is a Runtime
    /// error code itself; `None` when neither names one. `fatal` is `host_halted` as sent, which
    /// every denied or failed receipt carries in every detail mode (coordinator ruling A-M1). A
    /// receipt written in codes mode withholds the other data values, so the holder and
    /// `retry_after_ms` read as absent.
    pub fn from_receipt_outcome(outcome: &Outcome) -> Option<Self> {
        let code = match outcome.value(RUNTIME_CODE_KEY) {
            Some(value) => runtime_error_code(value.as_str()?)?,
            None => runtime_error_code(outcome.code().as_str())?,
        };
        let fatal = outcome
            .value(HOST_HALTED_KEY)
            .and_then(serde_json::Value::as_bool)
            .unwrap_or(false);
        let mut projection = Self::new(code, fatal);
        let holder_id = outcome
            .value(HOLDER_ID_KEY)
            .and_then(|value| HolderId::deserialize(value).ok());
        let lease_id = outcome
            .value(LEASE_ID_KEY)
            .and_then(|value| LeaseId::deserialize(value).ok());
        if let (Some(holder_id), Some(lease_id)) = (holder_id, lease_id) {
            projection = projection.with_holder(holder_id, lease_id);
        }
        if let Some(retry_after_ms) = outcome
            .value(RETRY_AFTER_MS_KEY)
            .and_then(serde_json::Value::as_u64)
        {
            projection = projection.with_retry_after(retry_after_ms);
        }
        Some(projection)
    }
}

/// A receipt's outcome envelope for `detail`. Codes mode withholds the data values (model section
/// 4.3) except a denied or failed receipt's `host_halted`, which travels in every detail mode
/// (Workflow #378 A4, coordinator ruling A-M1): the client's own fatal handling runs on it.
/// Workflow #429 R-4 (register §1.216 R0C-4, §1.239; since 0.12.36): so does the top's
/// `current_version`, which only `fact_observation_version_conflict` carries: the console reads
/// the current edit-version token from the refusal itself. #419 SUB-LAG-1 (register §1.261;
/// since 0.12.37): so does the top's `resume_after_sequence`, which only `subscription_lagged`
/// carries: the console subscribes again from it.
fn receipt_envelope(outcome: &Outcome, detail: Detail) -> OutcomeEnvelope {
    OutcomeEnvelope::keeping_top_values(
        outcome,
        detail,
        &[
            HOST_HALTED_KEY,
            CURRENT_VERSION_KEY,
            RESUME_AFTER_SEQUENCE_KEY,
        ],
    )
}

/// The registered Runtime error code a received spelling names, if any.
fn runtime_error_code(spelling: &str) -> Option<RuntimeErrorCode> {
    RuntimeErrorCode::ALL
        .iter()
        .copied()
        .find(|code| code.as_str() == spelling)
}

/// The canonical text of a typed identifier, as it travels on the wire.
fn id_text<T: Serialize>(id: &T) -> Option<String> {
    match serde_json::to_value(id) {
        Ok(serde_json::Value::String(text)) => Some(text),
        _ => None,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ReadOnlyCaptureCapability {
    owner_epoch: OwnerEpoch,
    instance_id: InstanceId,
    frame_id: FrameId,
    recognition_id: RecognitionId,
}

impl ReadOnlyCaptureCapability {
    pub const fn instance_id(&self) -> InstanceId {
        self.instance_id
    }

    pub const fn recognition_id(&self) -> RecognitionId {
        self.recognition_id
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct IssuedReadOnlyCaptureCapability {
    transport: ReadOnlyCaptureCapability,
    frame_id: IssuedFrameId,
    recognition_id: IssuedRecognitionId,
}

impl IssuedReadOnlyCaptureCapability {
    pub const fn transport(&self) -> &ReadOnlyCaptureCapability {
        &self.transport
    }

    pub fn event_links(&self, request: &ValidatedRuntimeRequest<'_>) -> EventLinksDraft {
        request
            .event_links(Some(self.transport.instance_id), None, None)
            .with_frame_id(self.frame_id)
            .with_recognition_id(self.recognition_id)
    }

    pub fn artifact_links(
        &self,
        request: &ValidatedRuntimeRequest<'_>,
    ) -> crate::ArtifactLinksDraft {
        crate::ArtifactLinksDraft::default()
            .with_frame_id(self.frame_id)
            .with_correlation_id(IssuedCorrelationId::from_verified_transport(
                request.request.correlation_id,
            ))
    }
}

impl IdentifierIssuer {
    pub fn issue_readonly_capture_capability(
        &self,
        owner_epoch: OwnerEpoch,
        instance_id: InstanceId,
    ) -> Result<IssuedReadOnlyCaptureCapability, IdentifierIssuanceError> {
        let frame_id = self.mint_frame_id()?;
        let recognition_id = self.mint_recognition_id()?;
        Ok(IssuedReadOnlyCaptureCapability {
            transport: ReadOnlyCaptureCapability {
                owner_epoch,
                instance_id,
                frame_id: *frame_id.transport(),
                recognition_id: *recognition_id.transport(),
            },
            frame_id,
            recognition_id,
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum RuntimeResult {
    ShutdownAccepted {
        target: RuntimeShutdownTarget,
    },
    Health {
        owner_epoch: OwnerEpoch,
    },
    Status {
        status: RuntimeControlPlaneStatus,
    },
    ProjectInterface {
        response: Box<ProjectInterfaceResponse>,
    },
    PolicyInputIdentityProjected {
        identity: RuntimePolicyInputIdentity,
    },
    MonitorStatus {
        status: RuntimeMonitorRegistryStatus,
    },
    RuntimeFactSnapshot {
        snapshot: crate::RuntimeFactSnapshot,
        /// Workflow #429 R-0 (register §1.213, `runtime-client` 3): the settings' version now,
        /// the `expected_version` of the next `ConfigureSettings`; an opaque token compared only
        /// for equality. Beside the snapshot, never in it (the persisted snapshot keeps its
        /// shape). R-4 fills it from 0.12.36 (register §1.239); absent in every answer before.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        config_version: Option<u64>,
        /// FACT-PREFIX (`runtime-client` 27): the store's records before the request's
        /// `key_prefixes` kept some of them; absent for a request without them, so a whole read's
        /// answer is byte for byte that of 26.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        records_total: Option<u32>,
    },
    /// `InstanceFactSnapshot` (Workflow #389 MCP-4, register W2): the instance's facts and the
    /// read's state source (register W1), never a ledger position of the snapshot.
    InstanceFactSnapshot {
        snapshot: Box<crate::InstanceFactView>,
        source: crate::RuntimeStateSource,
        /// Workflow #428 S168-LB1a (since 0.12.55, `runtime-client` 7): the instance's records
        /// before the request's `key_prefix` kept some of them; absent for a request without one.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        records_total: Option<u32>,
        /// Workflow #503 FACT-P (since 0.12.105, `runtime-client` 16): the page's view count and
        /// next cursor; present exactly when the request asked for a page.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        page: Option<Box<crate::InstanceFactPageAnswer>>,
    },
    /// `PerformanceStatus` (Workflow #385 P-m, register §1.61 W15): the shadow measurement's
    /// host row and one row per registered instance, from memory.
    PerformanceStatus {
        status: Box<RuntimePerformanceStatus>,
    },
    /// `FactRefreshStatus` (Workflow #384 D2-S5, register §1.68): the keys each instance's
    /// candidates wait for, from the transition recorder's memory.
    FactRefreshStatus {
        status: Box<RuntimeFactRefreshStatus>,
    },
    /// `ScheduleExplanation` (Workflow #386 SR-6b, MCP-19a; register §1.143, §3 W5): the latest
    /// evaluation's not-running rows and the candidates that did not run, from the policy host's
    /// memory.
    ScheduleExplanation {
        explanation: Box<RuntimeScheduleExplanation>,
    },
    /// `StartReport` (Workflow #421 INST-2; #421 deploy design §4): this Runtime's start, from
    /// memory.
    StartReport {
        report: Box<RuntimeStartReport>,
    },
    MonitorConfigured {
        status: RuntimeMonitorInstanceStatus,
    },
    MonitorCleared {
        status: RuntimeMonitorInstanceStatus,
    },
    LeaseGranted {
        token: LeaseToken,
    },
    LeaseRenewed {
        token: LeaseToken,
    },
    LeaseReleased {
        instance_id: InstanceId,
        lease_id: LeaseId,
    },
    LeaseQueued {
        status: LeaseQueueStatus,
    },
    LeasePending {
        status: LeaseQueueStatus,
    },
    LeaseQueueCancelled {
        request_id: RequestId,
        instance_id: InstanceId,
    },
    ReadonlyObservationCompleted {
        observation: ReadonlyObservation,
    },
    ArtifactRecognized {
        result: Box<SavedArtifactOcrResult>,
    },
    ContainedPageObserved {
        observation: Box<ContainedPageObservation>,
    },
    ContainedLabOperation {
        operation: Box<ContainedLabOperationResult>,
    },
    CaptureSequenceCompleted {
        sequence: CaptureSequence,
    },
    SafeResetCompleted {
        action_id: ActionId,
    },
    ApplicationLifecycleCompleted {
        action_id: ActionId,
        action: ApplicationLifecycleAction,
    },
    /// The provider `control` dispatch completed and the readiness wait met its criterion.
    EmulatorInstanceControlled {
        instance_alias: String,
        action: EmulatorInstanceAction,
        instance_index: u16,
        running: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        adb_port: Option<u16>,
        elapsed_ms: u64,
        /// Whether the instance's configured startup package was handed to the host's own
        /// scheduling point after this action (slice #316-B3). The package runs later as a
        /// contained task with its own `task.*` events; nothing runs inside this request.
        #[serde(default)]
        startup_package: StartupPackageDisposition,
        /// #411 A50, A71: the scheduling pause that holds the queued startup package until the
        /// resume; absent when no pause holds it or no package was queued.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        startup_package_withheld: Option<StartupPackageWithheld>,
    },
    /// The provider's on-demand instance discovery answer (`DiscoverInstances`).
    InstancesDiscovered {
        discovery: RuntimeInstanceDiscovery,
    },
    /// The scheduling pause is in effect (`PauseScheduling`); an instance pause answers once
    /// its in-flight runs drained and its device session was closed, and carries what the runs
    /// did.
    SchedulingPaused {
        scope: SchedulingPauseScope,
        revision: u64,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        drained: Option<SchedulingDrainSummary>,
    },
    /// The scheduling pause is lifted (`ResumeScheduling`); an instance resume reconnects the
    /// device at once and carries its self-check. #480 PG-2c: an instance resume that runs no
    /// reconnect (a person's pause lifted in `draining` or `paused` on an instance that is not
    /// fenced) carries one too, both sides `ok: false` with no values and no `failure_code`, and
    /// its receipt's outcome says why (`scheduling_resume_without_reconnect`, informing, the
    /// success code's cause: [`RuntimeReceipt::scheduling_resumed`]).
    SchedulingResumed {
        scope: SchedulingPauseScope,
        revision: u64,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        selfcheck: Option<SchedulingResumeSelfCheck>,
    },
    /// The preparation phase of `SelfCheckInstance` ran (Workflow #317 sc3); `selfcheck` has
    /// the shape of an instance resume's and is projected from the opens it made.
    InstanceSelfChecked {
        instance_alias: String,
        selfcheck: SchedulingResumeSelfCheck,
    },
    /// `DrillRecoveryLadder` (Workflow #390 DRILL-1): the drill was admitted and its claim
    /// waits for the instance's key; its ladder records follow under `drill.ladder_request_id`.
    RecoveryLadderDrillQueued {
        drill: crate::RecoveryLadderDrill,
    },
    /// `AgentWakeTest` (Workflow #432 AGT-1b): the test wake waits for the worker; its row in
    /// `host.agent_wake` follows under `queued.wake_id`.
    AgentWakeTestQueued {
        queued: AgentWakeTestQueued,
    },
    ContainedTaskCompleted {
        run_id: RunId,
        task_id: crate::TaskId,
        task_request_id: RequestId,
        #[serde(skip_serializing_if = "Option::is_none")]
        response_deadline_monotonic_ms: Option<u64>,
        /// How the run ended (Workflow #378 A4: receipt v2 reserves `outcome` for the envelope,
        /// model section 8.1).
        task_result: TaskOutcome,
        #[serde(skip_serializing_if = "Option::is_none")]
        final_page: Option<String>,
        executed_steps: u32,
    },
    ContainedTaskCancelled {
        run_id: RunId,
        task_id: crate::TaskId,
        task_request_id: RequestId,
        #[serde(skip_serializing_if = "Option::is_none")]
        response_deadline_monotonic_ms: Option<u64>,
        reason: ContainedTaskCancellationReason,
        #[serde(skip_serializing_if = "Option::is_none")]
        lease_terminal: Option<ContainedTaskLeaseTerminal>,
    },
    ContainedTaskCancellation {
        task_request_id: RequestId,
        status: ContainedTaskCancellationStatus,
    },
    InputCommitted {
        action_id: ActionId,
    },
    FactPublished {
        event_id: EventId,
    },
    EventPage {
        page: RuntimeEventQueryPage,
    },
    MaterialRead {
        result: Box<RuntimeMaterialReadResult>,
    },
    EventBatch {
        batch: RuntimeEventBatch,
    },
    SignatureRegistered {
        registration: crate::SignatureRegistrationRef,
    },
    SignaturesMatched {
        page: Box<crate::SignatureReplayPage>,
    },
    SignatureRetired {
        registration: crate::SignatureRegistrationRef,
    },
    PackageDebugCompleted {
        summary: PackageDebugSummary,
    },
    EvidenceExportCompleted {
        summary: Box<RuntimeEvidenceExportSummary>,
    },
    AuthoringEventRecorded {
        phase: ResourceAuthoringPhase,
    },
    DebugEventRecorded {
        phase: RuntimeDebugPhase,
    },
    LabPinReleased {
        release: Box<crate::LabPinReleaseResult>,
    },
    ClientActionRecorded,
    // Workflow #513 A3 (0.12.137, `runtime-client` 22): `AgentSessionOpened`,
    // `AgentSessionObserved` and `AgentResponseRecorded` are retired with their requests.
    StrategicPlanPrepared {
        plan: Box<RuntimeStrategicPlanResult>,
    },
    PolicyForwardProjected {
        projection: Box<RuntimePlanningDocument>,
    },
    PredictiveMaintenanceAssessed {
        assessment: Box<RuntimePlanningDocument>,
    },
    ProposalEvaluated {
        preview: ProposalPreview,
    },
    ProposalPromoted {
        promotion: ProposalPromotion,
    },
    /// `ApplyResourceTargets` stored (or replayed) the instance's policy; the receipt's
    /// terminal is the `fact.published` event that holds it.
    ResourceTargetsApplied {
        applied: Box<crate::ResourceTargetsApplied>,
    },
    /// The read-only view of one instance's resource targets (`ResourceTargetView`).
    ResourceTargetView {
        view: Box<crate::ResourceTargetView>,
    },
    /// `ConfigureSettings` changed every key it named (Workflow #387 D1b): each key as it is in
    /// effect afterwards, in request order.
    SettingsConfigured {
        settings: Vec<ConfiguredSetting>,
        /// Workflow #429 R-0 (register §1.213, `runtime-client` 3): the settings' version after
        /// the change, the `expected_version` of the next `ConfigureSettings`; an opaque token
        /// compared only for equality. R-4 fills it from 0.12.36 (register §1.239); absent in
        /// every answer before.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        config_version: Option<u64>,
    },
    // Workflow #389 U-1: the results of the new request kinds; the slices that add their
    // behaviour answer with them.
    /// `BindChannel`: the connection's channel, as bound (U-2), and (Workflow #434 LAB-6S1a) the
    /// initiator the connection declared; absent on every binding without one.
    ChannelBound {
        channel: RuntimeChannel,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        via: Option<ChannelVia>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        initiator: Option<Initiator>,
    },
    /// `LoadPack`: the entry now in the table (U-3). For a procedure binding,
    /// `named_by_catalog` says whether a task of the catalog names it: a binding no task names
    /// loads, but nothing uses it.
    PackLoaded {
        key: PackRegistryKey,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        named_by_catalog: Option<bool>,
    },
    /// `UnloadPack`: the entry left the table (U-3); the runs it stopped, and how many
    /// admitted dispatches of it were withdrawn.
    PackUnloaded {
        key: PackRegistryKey,
        stopped_runs: Vec<PackUnloadStoppedRun>,
        withdrawn_dispatches: u32,
    },
    // Workflow #429 R-0 (register §1.213): the results of the workbench kinds; the slices that
    // add their behaviour answer with them. `RunInstanceTask` answers with the direct run's
    // results and `EditResourceTarget` with `ResourceTargetsApplied`.
    /// `StopInstanceRun` (R-6).
    InstanceRunStopped {
        stopped: InstanceRunStop,
    },
    /// `EditPackSchedule` (R-8).
    PackScheduleEdited {
        edited: PackScheduleEdited,
    },
    /// `RoutineSummary` (R-12).
    RoutineSummary {
        summary: Box<RoutineSummaryPage>,
    },
    /// `PackScheduleView` (Workflow #429 R-0c, register §1.216; R-8).
    PackScheduleViewed {
        view: Box<PackScheduleView>,
    },
    // Workflow #429 R-7a (register §1.233; R-7b answers with them): the player hold's results,
    // their members inline beside `kind`.
    /// `AcquirePlayerHold`: the hold is `held`.
    PlayerHoldAcquired(Box<PlayerHoldAcquired>),
    /// `ReleasePlayerHold`: the hold is lifted.
    PlayerHoldReleased(Box<PlayerHoldReleased>),
    // Workflow #463 V3 (register §1.383; `runtime-client` 9): the goal page's two results.
    /// `GoalView`: one application's goal page.
    GoalViewed {
        view: Box<GoalView>,
    },
    /// `EditGoal`: the goal record's version after the edit and the event that holds it.
    GoalEdited {
        edited: GoalEdited,
    },
    /// Workflow #455 RR4b-1 (`runtime-client` 15): `GoalPageView`: one page of one part of an
    /// application's goal page.
    GoalPageViewed {
        page: Box<GoalPageView>,
    },
    /// Workflow #513 B1-1a (`runtime-client` 21): `ApplyInstanceChange`: the one instance whose
    /// entry the named configuration changes, and how.
    InstanceChangeApplied {
        change: InstanceChange,
    },
    /// One verified change of the whole named group. No member alone can answer this request.
    HandsetGroupBindingApplied {
        dry_run: bool,
        config_sha256: String,
        device_group: String,
        members: Vec<HandsetGroupMember>,
        candidate_sha256: String,
    },
    /// Workflow #392 (`runtime-client` 22): `DisplayRuleView`: where the rule the frame is judged
    /// under comes from, and the kind of the frame's map or the gate's refusal.
    DisplayRuleViewed {
        view: DisplayRuleView,
    },
    /// POOL-VIEW (`runtime-client` 23): `PoolView`: the application's pools read now.
    PoolViewed {
        view: Box<PoolView>,
    },
    /// Workflow #515 FOCUS-READ (`runtime-client` 31): `ForegroundView`: the resumed activity and
    /// each display's window focus, read now.
    ForegroundViewed {
        view: ForegroundView,
    },
    /// Workflow #468 S4b (`runtime-client` 32): `QueryRuns`: one page of the window's runs, its
    /// snapshot, where the next page starts and the coverage it was answered under, as the ledger
    /// read it.
    RunsQueried {
        page: Box<QueryRunsPage>,
    },
    /// Realtime S2 (`runtime-client` 33): `RealtimeControl`: the application's mode under the
    /// request's hold and, for a realtime declaration, what it declares.
    RealtimeControlled {
        answer: Box<RealtimeControlAnswer>,
    },
    // The console's live view, S0 (`runtime-client` 34): the answers of the four requests of a
    // view, which the slices that serve them answer with.
    /// `OpenLiveView`: the view, its surface, its source, cap and lease.
    LiveViewOpened {
        opened: Box<LiveViewOpened>,
    },
    /// `RenewLiveView`: the view and when its lease ends now.
    LiveViewRenewed {
        renewed: LiveViewRenewed,
    },
    /// `CloseLiveView`: the view and its counts.
    LiveViewClosed {
        closed: LiveViewClosed,
    },
    /// `LiveViewStatus`: the views read.
    LiveViewStatusRead {
        status: LiveViewStatusRead,
    },
    /// `LiveViewControl` except input, which returns `InputCommitted` with its terminal.
    LiveViewControlled {
        answer: LiveViewControlAnswer,
    },
    /// A pause lifted by hand (`runtime-client` 36): `LiftTaskPause`: the pause lifted.
    TaskPauseLifted {
        lifted: TaskPauseLift,
    },
    /// Workflow #285 (`runtime-client` 56): `LedgerHold`: the holds made, let go or taken in.
    LedgerHoldChanged {
        change: crate::LedgerHoldChange,
    },
    /// Workflow #285 (`runtime-client` 56): `LedgerHoldView`: every ledger hold.
    LedgerHoldsRead {
        view: crate::LedgerHoldView,
    },
    /// Workflow #285 (`runtime-client` 58): `ReclaimedRuns`: of the runs named, those of whose records
    /// some were reclaimed.
    ReclaimedRunsRead {
        view: ReclaimedRunsView,
    },
}

/// A Runtime's answer to one request (receipt v2, Workflow #378 A4). Every receipt carries
/// `outcome`: the info code of its state when admitted, observed, queued or cancelled; the
/// success code of its request kind when completed ([`RuntimeOperationKind::success_code`]); its
/// refusal or failure when denied or failed, with the Runtime error code as the `runtime_code`
/// value ([`RuntimeErrorProjection::receipt_outcome`]). The Runtime writes it with the detail the
/// request asks for ([`RuntimeRequest::receipt_detail`]).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RuntimeReceipt {
    schema_version: String,
    request_id: RequestId,
    correlation_id: CorrelationId,
    state: RuntimeReceiptState,
    #[serde(skip_serializing_if = "Option::is_none")]
    terminal: Option<TerminalEvent>,
    #[serde(skip_serializing_if = "Option::is_none")]
    result: Option<RuntimeResult>,
    outcome: OutcomeEnvelope,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    resource_declaration: Option<Box<crate::ResourceDeclarationRejection>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    resource_declaration_event: Option<TerminalEvent>,
    /// The field-positioned rejection of an `ApplyResourceTargets` document (Denied, no
    /// terminal, nothing recorded).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    resource_targets_rejection: Option<Box<crate::ResourceTargetsRejection>>,
    /// Workflow #389 U-2 (model section 5.1): the channel of the connection the request came
    /// on, as the door tagged it; absent on the handshake of a connection not bound yet.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    channel: Option<RuntimeChannel>,
    /// Workflow #389 U-2: the counter that handed the request over to the Lab channel.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    via: Option<ChannelVia>,
    /// Workflow #434 LAB-6S1a (`runtime-client` 8): the initiator the connection declared, beside
    /// `channel`; absent on a connection that declared none (the `ui` entry's `UI` is implied by
    /// its channel and never written).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    initiator: Option<Initiator>,
}

/// The outcome of a receipt whose request did not fail (Workflow #378 A4): the info code of its
/// state, or the success code of the request's kind when completed. A denied or failed state, or
/// a completed kind without a success code, has none.
fn receipt_state_outcome(
    request: &RuntimeRequest,
    state: RuntimeReceiptState,
) -> RuntimeContractResult<Outcome> {
    let code = match state {
        RuntimeReceiptState::Admitted => ReceiptCode::RequestAdmitted.code(),
        RuntimeReceiptState::Observed => ReceiptCode::RequestObserved.code(),
        RuntimeReceiptState::Queued => ReceiptCode::RequestQueued.code(),
        RuntimeReceiptState::Cancelled => ReceiptCode::RequestCancelled.code(),
        RuntimeReceiptState::Completed => {
            request.operation().kind().success_code().ok_or_else(|| {
                RuntimeContractError::new(RuntimeContractCode::InvalidReceiptOutcome)
            })?
        }
        RuntimeReceiptState::Denied | RuntimeReceiptState::Failed => {
            return Err(RuntimeContractError::new(
                RuntimeContractCode::InvalidReceiptOutcome,
            ));
        }
    };
    Ok(Outcome::new(code))
}

impl RuntimeReceipt {
    /// Turns a material read's receipt into a failure after its reply was measured: `outcome` is
    /// the host's failure as the receipt outcome (Workflow #378 A4, coordinator ruling A-M2), and
    /// tops the receipt as [`Self::failure`]'s does.
    pub fn fail_material_read(
        &mut self,
        state: RuntimeMaterialReadState,
        limit: Option<RuntimeMaterialReadLimit>,
        failure: RuntimeMaterialReadFailure,
        outcome: Outcome,
    ) -> RuntimeContractResult<()> {
        let Some(RuntimeResult::MaterialRead { result }) = &mut self.result else {
            return Err(RuntimeContractError::new(
                RuntimeContractCode::MaterialReadResultMissing,
            ));
        };
        if result.failure.is_some() {
            return Err(RuntimeContractError::new(
                RuntimeContractCode::MaterialReadFailureAlreadyRecorded,
            ));
        }
        result.chunk = None;
        result.state = state;
        result.limit = limit;
        result.failure = Some(failure);
        self.state = result.receipt_state();
        self.outcome = receipt_envelope(&outcome, self.outcome.detail());
        self.validate()
    }

    /// A material read's receipt. A read that failed carries `failure_outcome`, the host's
    /// failure as the receipt outcome, on top (Workflow #378 A4, coordinator ruling A-M2); one
    /// that did not fail carries none.
    pub fn material_read(
        request: &RuntimeRequest,
        terminal: Option<TerminalEvent>,
        result: Box<RuntimeMaterialReadResult>,
        failure_outcome: Option<Outcome>,
    ) -> RuntimeContractResult<Self> {
        if !matches!(request.operation(), RuntimeOperation::ReadMaterial { request } if request.as_ref() == &result.request)
        {
            return Err(RuntimeContractError::new(
                RuntimeContractCode::MaterialReadRequestMismatch,
            ));
        }
        let state = result.receipt_state();
        let outcome = match (&result.failure, failure_outcome) {
            (Some(_), Some(outcome)) => outcome,
            (None, None) => receipt_state_outcome(request, state)?,
            _ => {
                return Err(RuntimeContractError::new(
                    RuntimeContractCode::InvalidReceiptOutcome,
                ));
            }
        };
        let receipt = Self {
            schema_version: RUNTIME_RECEIPT_SCHEMA_VERSION.to_string(),
            request_id: request.request_id,
            correlation_id: request.correlation_id,
            state,
            terminal,
            result: Some(RuntimeResult::MaterialRead { result }),
            outcome: OutcomeEnvelope::new(&outcome, Detail::Full),
            resource_declaration: None,
            resource_declaration_event: None,
            resource_targets_rejection: None,
            channel: None,
            via: None,
            initiator: None,
        };
        receipt.validate()?;
        Ok(receipt)
    }

    /// A contained Lab operation's receipt. An operation that failed carries `failure_outcome`,
    /// the host's failure as the receipt outcome, on top (Workflow #378 A4, coordinator ruling
    /// A-M2); one that did not fail carries none.
    pub fn contained_lab_operation(
        request: &RuntimeRequest,
        terminal: TerminalEvent,
        operation: Box<ContainedLabOperationResult>,
        failure_outcome: Option<Outcome>,
    ) -> RuntimeContractResult<Self> {
        let (state, outcome) = match (&operation.record.failure, failure_outcome) {
            (Some(_), Some(outcome)) => (RuntimeReceiptState::Failed, outcome),
            (None, None) => (
                RuntimeReceiptState::Completed,
                receipt_state_outcome(request, RuntimeReceiptState::Completed)?,
            ),
            _ => {
                return Err(RuntimeContractError::new(
                    RuntimeContractCode::InvalidReceiptOutcome,
                ));
            }
        };
        let receipt = Self {
            schema_version: RUNTIME_RECEIPT_SCHEMA_VERSION.to_string(),
            request_id: request.request_id,
            correlation_id: request.correlation_id,
            state,
            terminal: Some(terminal),
            result: Some(RuntimeResult::ContainedLabOperation { operation }),
            outcome: OutcomeEnvelope::new(&outcome, Detail::Full),
            resource_declaration: None,
            resource_declaration_event: None,
            resource_targets_rejection: None,
            channel: None,
            via: None,
            initiator: None,
        };
        receipt.validate()?;
        Ok(receipt)
    }

    /// Realtime S3 (the coordinator's rulings of 12-20, item 1): a `RealtimeControl` receipt. An
    /// answer whose judgement fell short ([`RealtimeControlAnswer::fell_short`]) is the request's
    /// failure: it carries `failure_outcome`, the host's failure as the receipt outcome, on top,
    /// and the answer beside it, as a contained Lab operation's failed receipt carries its record;
    /// any other answer is completed and carries none. Since 0.12.195 the answer of a press whose
    /// own input fell short is such a failure too, and a hand-over that replaced the takeover's holds
    /// is completed whatever fell short of it: it may carry `failure_outcome`, the host's warning, as
    /// the success code's cause, as [`Self::scheduling_paused`] carries its causes, and carries one
    /// where its answer says that its resume fell short
    /// ([`RealtimeControlAnswer::handed_over_unresumed`]) or that nothing looks at the battle
    /// ([`RealtimeControlAnswer::handed_over_unwatched`]). A terminal record that could not be written
    /// is in the receipt alone.
    pub fn realtime_controlled(
        request: &RuntimeRequest,
        terminal: Option<TerminalEvent>,
        answer: Box<RealtimeControlAnswer>,
        failure_outcome: Option<Outcome>,
    ) -> RuntimeContractResult<Self> {
        let (state, outcome) = match (answer.fell_short(), failure_outcome) {
            (true, Some(outcome)) => (RuntimeReceiptState::Failed, outcome),
            (false, Some(warning)) if answer.run_out.is_some() => (
                RuntimeReceiptState::Completed,
                receipt_state_outcome(request, RuntimeReceiptState::Completed)?.caused_by(warning),
            ),
            (false, None) if !answer.handed_over_unresumed() && !answer.handed_over_unwatched() => {
                (
                    RuntimeReceiptState::Completed,
                    receipt_state_outcome(request, RuntimeReceiptState::Completed)?,
                )
            }
            _ => {
                return Err(RuntimeContractError::new(
                    RuntimeContractCode::InvalidReceiptOutcome,
                ));
            }
        };
        let receipt = Self {
            schema_version: RUNTIME_RECEIPT_SCHEMA_VERSION.to_string(),
            request_id: request.request_id,
            correlation_id: request.correlation_id,
            state,
            terminal,
            result: Some(RuntimeResult::RealtimeControlled { answer }),
            outcome: OutcomeEnvelope::new(&outcome, Detail::Full),
            resource_declaration: None,
            resource_declaration_event: None,
            resource_targets_rejection: None,
            channel: None,
            via: None,
            initiator: None,
        };
        receipt.validate()?;
        Ok(receipt)
    }

    /// A receipt whose request did not fail: admitted, observed, queued, completed or cancelled,
    /// with its result and the outcome of its state.
    pub fn success(
        request: &RuntimeRequest,
        state: RuntimeReceiptState,
        terminal: Option<TerminalEvent>,
        result: RuntimeResult,
    ) -> RuntimeContractResult<Self> {
        let outcome = receipt_state_outcome(request, state)?;
        let receipt = Self {
            schema_version: RUNTIME_RECEIPT_SCHEMA_VERSION.to_string(),
            request_id: request.request_id,
            correlation_id: request.correlation_id,
            state,
            terminal,
            result: Some(result),
            outcome: OutcomeEnvelope::new(&outcome, Detail::Full),
            resource_declaration: None,
            resource_declaration_event: None,
            resource_targets_rejection: None,
            channel: None,
            via: None,
            initiator: None,
        };
        receipt.validate()?;
        if !receipt.matches_handset_bindings(request.operation())
            || !receipt.matches_handset_binding_change(request.operation())
        {
            return Err(RuntimeContractError::new(
                RuntimeContractCode::InvalidReceiptOutcome,
            ));
        }
        if let RuntimeOperation::LiveViewControl {
            view_id, action, ..
        } = request.operation()
            && !receipt.matches_live_view_control(*view_id, action)
        {
            return Err(RuntimeContractError::new(
                RuntimeContractCode::InvalidReceiptOutcome,
            ));
        }
        Ok(receipt)
    }

    /// A successful reply includes the handset registry exactly when this request asked for it.
    /// Checked when the Runtime builds the receipt and when a client reads it off the wire.
    pub fn matches_handset_bindings(&self, operation: &RuntimeOperation) -> bool {
        let asked = matches!(
            operation,
            RuntimeOperation::Status {
                with_handset_bindings: true,
                ..
            }
        );
        let answered = matches!(self.result(), Some(RuntimeResult::Status { status }) if status.handset_bindings().is_some());
        match self.state {
            RuntimeReceiptState::Failed | RuntimeReceiptState::Denied => !answered,
            RuntimeReceiptState::Completed => asked == answered,
            _ => !asked && !answered,
        }
    }

    /// Workflow #429 R-6: a completed `StopInstanceRun` receipt. Its outcome is the kind's
    /// success code; when the Runtime's own reset after the stop failed (`reset: failed`), that
    /// failure is the success code's cause (`caused_by`), so the caller reads why from the receipt
    /// alone, in every detail mode (codes mode keeps every link's code). No member is added.
    pub fn instance_run_stopped(
        request: &RuntimeRequest,
        terminal: Option<TerminalEvent>,
        stopped: InstanceRunStop,
        reset_failure: Option<Outcome>,
    ) -> RuntimeContractResult<Self> {
        let mut receipt = Self::success(
            request,
            RuntimeReceiptState::Completed,
            terminal,
            RuntimeResult::InstanceRunStopped { stopped },
        )?;
        if let Some(failure) = reset_failure {
            let outcome =
                receipt_state_outcome(request, RuntimeReceiptState::Completed)?.caused_by(failure);
            receipt.outcome = receipt_envelope(&outcome, receipt.outcome.detail());
            receipt.validate()?;
        }
        Ok(receipt)
    }

    /// #480 PG-2c (register §1.472): a completed `PauseScheduling` receipt. Its outcome is the
    /// kind's success code; an instance pause that answers before its instance is quiet, or whose
    /// stages a shutdown or a person's resume ended, carries why as that code's cause (`caused_by`:
    /// `scheduling_pause_standing`, `scheduling_pause_kept_at_shutdown`,
    /// `scheduling_pause_lifted_by_resume`, each informing), so the caller reads it from the
    /// receipt alone, as [`Self::instance_run_stopped`] carries a failed reset.
    pub fn scheduling_paused(
        request: &RuntimeRequest,
        result: RuntimeResult,
        cause: Option<Outcome>,
    ) -> RuntimeContractResult<Self> {
        if !matches!(result, RuntimeResult::SchedulingPaused { .. }) {
            return Err(RuntimeContractError::new(
                RuntimeContractCode::InvalidReceiptOutcome,
            ));
        }
        let mut receipt = Self::success(request, RuntimeReceiptState::Completed, None, result)?;
        if let Some(cause) = cause {
            let outcome =
                receipt_state_outcome(request, RuntimeReceiptState::Completed)?.caused_by(cause);
            receipt.outcome = receipt_envelope(&outcome, receipt.outcome.detail());
            receipt.validate()?;
        }
        Ok(receipt)
    }

    /// #480 PG-2c fix round 3 (register §1.472): a completed `ResumeScheduling` receipt. Its
    /// outcome is the kind's success code; an instance resume that ran no reconnect carries one
    /// informing cause of two as that code's cause, as [`Self::scheduling_paused`] carries its
    /// causes, while its self-check has both sides `ok: false` with no values and no
    /// `failure_code`: `scheduling_resume_without_reconnect`, a person's pause lifted in `draining`
    /// or `paused`; or (Workflow #479 F-2) `scheduling_resume_without_backend`, an instance whose
    /// device system has no backend in this build (an iOS handset).
    pub fn scheduling_resumed(
        request: &RuntimeRequest,
        result: RuntimeResult,
        cause: Option<Outcome>,
    ) -> RuntimeContractResult<Self> {
        if !matches!(result, RuntimeResult::SchedulingResumed { .. }) {
            return Err(RuntimeContractError::new(
                RuntimeContractCode::InvalidReceiptOutcome,
            ));
        }
        let mut receipt = Self::success(request, RuntimeReceiptState::Completed, None, result)?;
        if let Some(cause) = cause {
            let outcome =
                receipt_state_outcome(request, RuntimeReceiptState::Completed)?.caused_by(cause);
            receipt.outcome = receipt_envelope(&outcome, receipt.outcome.detail());
            receipt.validate()?;
        }
        Ok(receipt)
    }

    /// A denied or failed receipt whose outcome is the Runtime error code itself with the
    /// projection's values: a refusal that names no more specific code.
    pub fn error(
        request: &RuntimeRequest,
        state: RuntimeReceiptState,
        terminal: Option<TerminalEvent>,
        error: RuntimeErrorProjection,
    ) -> RuntimeContractResult<Self> {
        Self::failure(request, state, terminal, error.receipt_outcome(None, None))
    }

    /// A denied or failed receipt carrying its refusal or failure as `outcome` (Workflow #378
    /// A4): the Runtime's specific code on top with the Runtime error code as its `runtime_code`
    /// value ([`RuntimeErrorProjection::receipt_outcome`]).
    pub fn failure(
        request: &RuntimeRequest,
        state: RuntimeReceiptState,
        terminal: Option<TerminalEvent>,
        outcome: Outcome,
    ) -> RuntimeContractResult<Self> {
        let receipt = Self {
            schema_version: RUNTIME_RECEIPT_SCHEMA_VERSION.to_string(),
            request_id: request.request_id,
            correlation_id: request.correlation_id,
            state,
            terminal,
            result: None,
            outcome: OutcomeEnvelope::new(&outcome, Detail::Full),
            resource_declaration: None,
            resource_declaration_event: None,
            resource_targets_rejection: None,
            channel: None,
            via: None,
            initiator: None,
        };
        receipt.validate()?;
        Ok(receipt)
    }

    /// This receipt as the Runtime writes it for its request (model section 7.1): the outcome is
    /// filtered once, here, to the detail the request asks for.
    #[must_use]
    pub fn for_request_detail(mut self, request: &RuntimeRequest) -> Self {
        let detail = request.receipt_detail();
        if detail != self.outcome.detail() {
            self.outcome = receipt_envelope(self.outcome.outcome(), detail);
        }
        self
    }

    /// This receipt tagged with the channel of its connection (Workflow #389 U-2): the door
    /// marks, it never refuses. Workflow #434 LAB-6S1a: with the initiator the connection
    /// declared, when it declared one.
    #[must_use]
    pub fn with_channel(mut self, channel: Option<ChannelBinding>) -> Self {
        self.channel = channel.map(|binding| binding.channel);
        self.via = channel.and_then(|binding| binding.via);
        self.initiator = channel.and_then(|binding| binding.initiator);
        self
    }

    /// The channel of the connection the request came on (Workflow #389 U-2).
    pub const fn channel(&self) -> Option<RuntimeChannel> {
        self.channel
    }

    /// The counter that handed the request over to the Lab channel (Workflow #389 U-2).
    pub const fn via(&self) -> Option<ChannelVia> {
        self.via
    }

    /// The initiator the request's connection declared (Workflow #434 LAB-6S1a).
    pub const fn initiator(&self) -> Option<Initiator> {
        self.initiator
    }

    pub fn with_resource_declaration(
        mut self,
        rejection: crate::ResourceDeclarationRejection,
        event: TerminalEvent,
    ) -> RuntimeContractResult<Self> {
        self.resource_declaration = Some(Box::new(rejection));
        self.resource_declaration_event = Some(event);
        self.validate()?;
        Ok(self)
    }

    pub fn resource_declaration(&self) -> Option<&crate::ResourceDeclarationRejection> {
        self.resource_declaration.as_deref()
    }

    pub const fn resource_declaration_event(&self) -> Option<TerminalEvent> {
        self.resource_declaration_event
    }

    /// Attaches the field-positioned rejection of an `ApplyResourceTargets` document to a
    /// Denied `InvalidRequest` receipt without a terminal.
    pub fn with_resource_targets_rejection(
        mut self,
        rejection: crate::ResourceTargetsRejection,
    ) -> RuntimeContractResult<Self> {
        self.resource_targets_rejection = Some(Box::new(rejection));
        self.validate()?;
        Ok(self)
    }

    pub fn resource_targets_rejection(&self) -> Option<&crate::ResourceTargetsRejection> {
        self.resource_targets_rejection.as_deref()
    }

    pub fn validate(&self) -> RuntimeContractResult<()> {
        if self.schema_version != RUNTIME_RECEIPT_SCHEMA_VERSION {
            return Err(RuntimeContractError::new(
                RuntimeContractCode::UnsupportedReceiptSchema,
            ));
        }
        // Workflow #378 A4: the outcome matches the state. A denied or failed receipt names its
        // Runtime error code (the `runtime_code` value, or the top code itself), so it reads the
        // same in codes mode; every other state carries its own info code, or a success code when
        // completed.
        let runtime_code = self.runtime_code();
        let outcome = self.outcome.outcome();
        let failure_state = matches!(
            self.state,
            RuntimeReceiptState::Denied | RuntimeReceiptState::Failed
        );
        let outcome_matches_state = match self.state {
            RuntimeReceiptState::Admitted => outcome.is(ReceiptCode::RequestAdmitted),
            RuntimeReceiptState::Observed => outcome.is(ReceiptCode::RequestObserved),
            RuntimeReceiptState::Queued => outcome.is(ReceiptCode::RequestQueued),
            RuntimeReceiptState::Cancelled => outcome.is(ReceiptCode::RequestCancelled),
            RuntimeReceiptState::Completed => outcome.category() == Category::Success,
            RuntimeReceiptState::Denied | RuntimeReceiptState::Failed => runtime_code.is_some(),
        };
        if !outcome_matches_state {
            return Err(RuntimeContractError::new(
                RuntimeContractCode::InvalidReceiptOutcome,
            ));
        }
        let recorded_lab_failure = matches!(&self.result,
            Some(RuntimeResult::ContainedLabOperation { operation })
                if self.state == RuntimeReceiptState::Failed
                    && operation.record.failure.as_ref().is_some_and(|failure| Some(failure.error.code) == runtime_code));
        let recorded_material_failure = matches!(&self.result,
            Some(RuntimeResult::MaterialRead { result })
                if failure_state
                    && self.state == result.receipt_state()
                    && result.failure.as_ref().is_some_and(|failure| Some(failure.error.code) == runtime_code));
        // Realtime S3 (the coordinator's rulings of 12-20, item 1): a realtime judgement that fell
        // short fails its request and its answer rides on the failed receipt. Fix round 1 (the
        // coordinator's rulings of 12-20 on S3, item 9): as the Lab operation's precedent compares
        // its record's code with the top one, the top names the judgement's Runtime error code,
        // `recognition_failed`, that both shortfalls carry, the one of a press's own input too.
        let recorded_realtime_failure = matches!(&self.result,
            Some(RuntimeResult::RealtimeControlled { answer })
                if self.state == RuntimeReceiptState::Failed
                    && answer.fell_short()
                    && runtime_code == Some(RuntimeErrorCode::RecognitionFailed));
        // A request that did not fail answers with its result; a refusal or failure with none,
        // except the lab operation, the material read and a realtime judgement, whose results
        // record their failure.
        if !recorded_lab_failure
            && !recorded_material_failure
            && !recorded_realtime_failure
            && failure_state == self.result.is_some()
        {
            return Err(RuntimeContractError::new(
                RuntimeContractCode::InvalidReceiptOutcome,
            ));
        }
        if self.state == RuntimeReceiptState::Observed
            && !matches!(
                self.result,
                Some(RuntimeResult::ContainedPageObserved { .. })
            )
        {
            return Err(RuntimeContractError::new(
                RuntimeContractCode::InvalidObservationReceipt,
            ));
        }
        if self.terminal.is_some_and(|terminal| terminal.sequence == 0) {
            return Err(RuntimeContractError::new(
                RuntimeContractCode::InvalidTerminalEvent,
            ));
        }
        if let Some(rejection) = &self.resource_declaration {
            if !matches!(
                self.state,
                RuntimeReceiptState::Denied | RuntimeReceiptState::Failed
            ) || self.terminal.is_none()
                || self.resource_declaration_event.is_none_or(|event| {
                    event.sequence == 0
                        || self
                            .terminal
                            .is_none_or(|terminal| terminal.sequence < event.sequence)
                })
                || runtime_code != Some(RuntimeErrorCode::PackageInvalid)
                || self.result.is_some()
            {
                return Err(RuntimeContractError::new(
                    RuntimeContractCode::InvalidResourceDeclarationReceipt,
                ));
            }
            rejection.validate().map_err(RuntimeContractError::new)?;
        }
        if self.resource_declaration.is_none() && self.resource_declaration_event.is_some() {
            return Err(RuntimeContractError::new(
                RuntimeContractCode::InvalidResourceDeclarationReceipt,
            ));
        }
        if let Some(rejection) = &self.resource_targets_rejection {
            if self.state != RuntimeReceiptState::Denied
                || self.terminal.is_some()
                || self.result.is_some()
                || runtime_code != Some(RuntimeErrorCode::InvalidRequest)
                || self.resource_declaration.is_some()
            {
                return Err(RuntimeContractError::new(
                    RuntimeContractCode::InvalidResourceTargetsReceipt,
                ));
            }
            rejection.validate()?;
        }
        if let Some(RuntimeResult::LeaseGranted { token } | RuntimeResult::LeaseRenewed { token }) =
            &self.result
        {
            token.validate()?;
        }
        match &self.result {
            Some(RuntimeResult::MaterialRead { result }) => {
                result.validate()?;
                if self.state != result.receipt_state()
                    || result.failure.as_ref().map(|failure| failure.error.code) != runtime_code
                {
                    return Err(RuntimeContractError::new(
                        RuntimeContractCode::InvalidMaterialReadReceipt,
                    ));
                }
            }
            Some(
                RuntimeResult::SignatureRegistered { registration }
                | RuntimeResult::SignatureRetired { registration },
            ) => {
                registration.validate().map_err(|_| {
                    RuntimeContractError::new(RuntimeContractCode::InvalidSignatureReceipt)
                })?;
                let terminal = self
                    .terminal
                    .filter(|_| self.state == RuntimeReceiptState::Completed)
                    .ok_or_else(|| {
                        RuntimeContractError::new(RuntimeContractCode::InvalidSignatureReceipt)
                    })?;
                if matches!(
                    &self.result,
                    Some(RuntimeResult::SignatureRegistered { .. })
                ) {
                    if terminal.event_id != registration.event_id
                        || terminal.sequence != registration.sequence
                    {
                        return Err(RuntimeContractError::new(
                            RuntimeContractCode::InvalidSignatureReceipt,
                        ));
                    }
                } else if terminal.sequence <= registration.sequence {
                    return Err(RuntimeContractError::new(
                        RuntimeContractCode::InvalidSignatureReceipt,
                    ));
                }
            }
            Some(RuntimeResult::SignaturesMatched { page }) => {
                page.validate().map_err(|_| {
                    RuntimeContractError::new(RuntimeContractCode::InvalidSignatureReceipt)
                })?;
                if self.state != RuntimeReceiptState::Completed
                    || self.terminal.is_none_or(|terminal| {
                        terminal.sequence <= page.catalog.observed_through_sequence
                    })
                {
                    return Err(RuntimeContractError::new(
                        RuntimeContractCode::InvalidSignatureReceipt,
                    ));
                }
            }
            Some(RuntimeResult::ShutdownAccepted { target }) => {
                target.validate()?;
                if self.state != RuntimeReceiptState::Admitted || self.terminal.is_none() {
                    return Err(RuntimeContractError::new(
                        RuntimeContractCode::InvalidShutdownReceipt,
                    ));
                }
            }
            Some(RuntimeResult::Status { status }) => status.validate()?,
            Some(RuntimeResult::LiveViewControlled { answer })
                if self.state != RuntimeReceiptState::Completed || !answer.is_well_formed() =>
            {
                return Err(RuntimeContractError::new(
                    RuntimeContractCode::InvalidReceiptOutcome,
                ));
            }
            // Realtime S3: an answer whose judgement fell short is a failed receipt, and only it.
            Some(RuntimeResult::RealtimeControlled { answer }) => {
                answer.validate()?;
                if answer.fell_short() != (self.state == RuntimeReceiptState::Failed) {
                    return Err(RuntimeContractError::new(
                        RuntimeContractCode::InvalidReceiptOutcome,
                    ));
                }
            }
            // Workflow #429 R-7a: a completed receipt whose result keeps its own shape.
            Some(RuntimeResult::PlayerHoldAcquired(acquired)) => {
                acquired.validate()?;
                if self.state != RuntimeReceiptState::Completed {
                    return Err(RuntimeContractError::new(
                        RuntimeContractCode::InvalidPlayerHoldReceipt,
                    ));
                }
            }
            Some(RuntimeResult::PlayerHoldReleased(released)) => {
                released.validate()?;
                if self.state != RuntimeReceiptState::Completed {
                    return Err(RuntimeContractError::new(
                        RuntimeContractCode::InvalidPlayerHoldReceipt,
                    ));
                }
            }
            Some(RuntimeResult::InstancesDiscovered { discovery }) => discovery.validate()?,
            Some(RuntimeResult::SchedulingPaused {
                scope,
                revision,
                drained,
            }) => {
                scope.validate()?;
                if self.state != RuntimeReceiptState::Completed
                    || *revision == 0
                    || drained.is_some() != matches!(scope, SchedulingPauseScope::Instance { .. })
                {
                    return Err(RuntimeContractError::new(
                        RuntimeContractCode::InvalidSchedulingPauseReceipt,
                    ));
                }
            }
            Some(RuntimeResult::SchedulingResumed {
                scope,
                revision,
                selfcheck,
            }) => {
                scope.validate()?;
                if self.state != RuntimeReceiptState::Completed
                    || *revision == 0
                    || selfcheck.is_some() != matches!(scope, SchedulingPauseScope::Instance { .. })
                {
                    return Err(RuntimeContractError::new(
                        RuntimeContractCode::InvalidSchedulingPauseReceipt,
                    ));
                }
                if let Some(selfcheck) = selfcheck {
                    selfcheck.validate()?;
                }
            }
            Some(RuntimeResult::InstanceSelfChecked {
                instance_alias,
                selfcheck,
            }) => {
                validate_instance_alias(instance_alias)?;
                if self.state != RuntimeReceiptState::Completed {
                    return Err(RuntimeContractError::new(
                        RuntimeContractCode::InvalidInstanceSelfcheckReceipt,
                    ));
                }
                selfcheck.validate()?;
            }
            // Workflow #390 DRILL-1: an admitted drill names a registered instance alias.
            Some(RuntimeResult::RecoveryLadderDrillQueued { drill }) => {
                validate_instance_alias(&drill.instance_alias)?;
            }
            Some(RuntimeResult::ProjectInterface { response }) => {
                response.validate().map_err(|_| {
                    RuntimeContractError::new(RuntimeContractCode::InvalidProjectInterfaceResponse)
                })?
            }
            Some(RuntimeResult::PolicyInputIdentityProjected { identity }) => {
                identity.validate()?
            }
            Some(RuntimeResult::MonitorStatus { status }) => status.validate().map_err(|_| {
                RuntimeContractError::new(RuntimeContractCode::InvalidRuntimeMonitorStatus)
            })?,
            Some(RuntimeResult::InstanceFactSnapshot {
                snapshot,
                source,
                records_total,
                page,
            }) => {
                snapshot
                    .validate()
                    .map_err(|error| RuntimeContractError::new(error.code()))?;
                source.validate().map_err(|_| {
                    RuntimeContractError::new(RuntimeContractCode::InvalidRuntimeStateSource)
                })?;
                // Workflow #428 S168-LB1a: the records before the prefix hold those answered.
                if records_total.is_some_and(|total| {
                    usize::try_from(total).is_ok_and(|total| total < snapshot.records.len())
                }) {
                    return Err(RuntimeContractError::new(
                        crate::codes::SanitizationCode::InvalidFactSnapshot,
                    ));
                }
                // Workflow #503 FACT-P: a page's view holds the records it answers and no more
                // than the records before the prefix, and its next page starts after its last
                // record.
                if let Some(page) = page {
                    let answered = snapshot.records.len();
                    let next_after_last = page.next.as_ref().is_none_or(|next| {
                        snapshot
                            .records
                            .last()
                            .is_some_and(|last| next == &crate::InstanceFactCursor::of(last))
                    });
                    if usize::try_from(page.view_records).is_ok_and(|view| view < answered)
                        || records_total.is_some_and(|total| total < page.view_records)
                        || !next_after_last
                    {
                        return Err(RuntimeContractError::new(
                            crate::codes::SanitizationCode::InvalidFactSnapshot,
                        ));
                    }
                }
            }
            Some(RuntimeResult::PerformanceStatus { status }) => {
                if self.state != RuntimeReceiptState::Completed || self.terminal.is_some() {
                    return Err(RuntimeContractError::new(
                        RuntimeContractCode::InvalidPerformanceStatus,
                    ));
                }
                status.validate()?;
            }
            Some(RuntimeResult::FactRefreshStatus { status }) => {
                if self.state != RuntimeReceiptState::Completed || self.terminal.is_some() {
                    return Err(RuntimeContractError::new(
                        RuntimeContractCode::InvalidFactRefreshStatus,
                    ));
                }
                status.validate()?;
            }
            Some(RuntimeResult::ScheduleExplanation { explanation }) => {
                if self.state != RuntimeReceiptState::Completed || self.terminal.is_some() {
                    return Err(RuntimeContractError::new(
                        RuntimeContractCode::InvalidScheduleExplanation,
                    ));
                }
                explanation.validate()?;
            }
            Some(RuntimeResult::StartReport { report }) => {
                if self.state != RuntimeReceiptState::Completed || self.terminal.is_some() {
                    return Err(RuntimeContractError::new(
                        RuntimeContractCode::InvalidStartReport,
                    ));
                }
                report.validate()?;
            }
            Some(
                RuntimeResult::MonitorConfigured { status }
                | RuntimeResult::MonitorCleared { status },
            ) => status.validate().map_err(|_| {
                RuntimeContractError::new(RuntimeContractCode::InvalidRuntimeMonitorStatus)
            })?,
            Some(
                RuntimeResult::LeaseQueued { status } | RuntimeResult::LeasePending { status },
            ) => status.validate()?,
            Some(RuntimeResult::ArtifactRecognized { result }) => {
                result.validate()?;
                if self.state != RuntimeReceiptState::Completed
                    || self.terminal.is_none()
                    || result.artifact.correlation_id != Some(self.correlation_id)
                    || self
                        .terminal
                        .is_some_and(|end| end.sequence <= result.verified.sequence)
                {
                    return Err(RuntimeContractError::new(
                        RuntimeContractCode::InvalidArtifactOcrReceipt,
                    ));
                }
            }
            Some(RuntimeResult::ReadonlyObservationCompleted { observation }) => {
                observation.validate()?
            }
            Some(RuntimeResult::ContainedPageObserved { observation }) => {
                if self.state != RuntimeReceiptState::Observed || self.terminal.is_none() {
                    return Err(RuntimeContractError::new(
                        RuntimeContractCode::InvalidPageObservationReceipt,
                    ));
                }
                observation.validate()?;
            }
            Some(RuntimeResult::ContainedLabOperation { operation }) => {
                operation.validate()?;
                if self.request_id != operation.record.prepared.request_id
                    || self.correlation_id != operation.record.prepared.correlation_id
                    || self.terminal.is_none_or(|terminal| {
                        terminal.sequence <= operation.terminal_artifact.verified.sequence
                    })
                    || (operation.record.failure.is_none()
                        && self.state != RuntimeReceiptState::Completed)
                    || (operation.record.failure.is_some() && !recorded_lab_failure)
                {
                    return Err(RuntimeContractError::new(
                        RuntimeContractCode::InvalidLabOperationReceipt,
                    ));
                }
            }
            Some(RuntimeResult::CaptureSequenceCompleted { sequence }) => sequence.validate()?,
            Some(RuntimeResult::EventPage { page }) => page.validate()?,
            Some(RuntimeResult::EventBatch { batch }) => batch.validate()?,
            Some(RuntimeResult::PackageDebugCompleted { summary }) => summary.validate()?,
            Some(RuntimeResult::EvidenceExportCompleted { summary }) => summary.validate()?,
            Some(RuntimeResult::ContainedTaskCompleted {
                response_deadline_monotonic_ms,
                task_result,
                final_page,
                executed_steps,
                ..
            }) if response_deadline_monotonic_ms.is_some_and(|deadline| deadline == 0)
                || *task_result != TaskOutcome::Success
                || *executed_steps > 1_000
                || final_page
                    .as_deref()
                    .is_some_and(|value| value.is_empty() || value.len() > 256) =>
            {
                return Err(RuntimeContractError::new(
                    RuntimeContractCode::InvalidContainedTaskResult,
                ));
            }
            Some(RuntimeResult::ContainedTaskCancelled {
                response_deadline_monotonic_ms,
                ..
            }) if self.state != RuntimeReceiptState::Cancelled
                || response_deadline_monotonic_ms.is_some_and(|deadline| deadline == 0) =>
            {
                return Err(RuntimeContractError::new(
                    RuntimeContractCode::InvalidContainedTaskResult,
                ));
            }
            Some(RuntimeResult::ContainedTaskCancellation { status, .. }) => status.validate()?,
            Some(RuntimeResult::LabPinReleased { release }) => {
                release.validate().map_err(|_| {
                    RuntimeContractError::new(RuntimeContractCode::InvalidLabPinReleaseReceipt)
                })?;
                if self.state != RuntimeReceiptState::Completed
                    || self.terminal != Some(release.released)
                {
                    return Err(RuntimeContractError::new(
                        RuntimeContractCode::InvalidLabPinReleaseReceipt,
                    ));
                }
            }
            Some(RuntimeResult::StrategicPlanPrepared { plan }) => plan.validate()?,
            Some(RuntimeResult::PolicyForwardProjected { projection }) => {
                projection.validate_kind(RuntimePlanningDocumentKind::ForwardProjection)?
            }
            Some(RuntimeResult::PredictiveMaintenanceAssessed { assessment }) => {
                assessment.validate_kind(RuntimePlanningDocumentKind::MaintenanceAssessmentV2)?
            }
            Some(RuntimeResult::ProposalEvaluated { preview }) => {
                preview.validate().map_err(|_| {
                    RuntimeContractError::new(RuntimeContractCode::InvalidProposalPreview)
                })?
            }
            Some(RuntimeResult::ProposalPromoted { promotion }) => {
                promotion.validate().map_err(|_| {
                    RuntimeContractError::new(RuntimeContractCode::InvalidProposalPromotion)
                })?
            }
            Some(RuntimeResult::ResourceTargetsApplied { applied }) => {
                if self.state != RuntimeReceiptState::Completed
                    || self.terminal
                        != Some(TerminalEvent {
                            sequence: applied.version,
                            event_id: applied.event_id,
                        })
                {
                    return Err(RuntimeContractError::new(
                        RuntimeContractCode::InvalidResourceTargetsReceipt,
                    ));
                }
                applied.validate()?;
            }
            Some(RuntimeResult::ResourceTargetView { view }) => {
                if self.state != RuntimeReceiptState::Completed || self.terminal.is_some() {
                    return Err(RuntimeContractError::new(
                        RuntimeContractCode::InvalidResourceTargetViewReceipt,
                    ));
                }
                view.validate()?;
            }
            Some(RuntimeResult::HandsetGroupBindingApplied {
                dry_run,
                config_sha256,
                device_group,
                members,
                candidate_sha256,
            }) => {
                validate_canonical_sha256(config_sha256)?;
                validate_sha256_hex(candidate_sha256)?;
                if self.state != RuntimeReceiptState::Completed
                    || self.terminal.is_some() == *dry_run
                    || !outcome.is(ReceiptCode::ApplyInstanceChangeCompleted)
                    || !handset_binding::valid_group_identities(
                        device_group,
                        members
                            .iter()
                            .map(|row| (row.instance_alias.as_str(), row.instance_id)),
                    )
                {
                    return Err(RuntimeContractError::new(
                        RuntimeContractCode::InvalidReceiptOutcome,
                    ));
                }
            }
            Some(RuntimeResult::SettingsConfigured { settings, .. })
                if self.state != RuntimeReceiptState::Completed
                    || self.terminal.is_none()
                    || settings.is_empty()
                    || settings.len() > MAX_CONFIG_SETTING_CHANGES =>
            {
                return Err(RuntimeContractError::new(
                    RuntimeContractCode::InvalidConfigureSettings,
                ));
            }
            _ => {}
        }
        Ok(())
    }

    pub const fn request_id(&self) -> RequestId {
        self.request_id
    }

    pub const fn correlation_id(&self) -> CorrelationId {
        self.correlation_id
    }

    pub const fn state(&self) -> RuntimeReceiptState {
        self.state
    }

    pub const fn terminal(&self) -> Option<TerminalEvent> {
        self.terminal
    }

    pub const fn result(&self) -> Option<&RuntimeResult> {
        self.result.as_ref()
    }

    /// The receipt's outcome (Workflow #378 A4): the state's info code, the request kind's
    /// success code, or the refusal or failure.
    pub fn outcome(&self) -> &Outcome {
        self.outcome.outcome()
    }

    /// The receipt's outcome in its interface form, with the detail it was written with.
    pub const fn outcome_envelope(&self) -> &OutcomeEnvelope {
        &self.outcome
    }

    /// The projection a denied or failed receipt's outcome carries
    /// ([`RuntimeErrorProjection::from_receipt_outcome`]); `None` for every other state.
    pub fn error_projection(&self) -> Option<RuntimeErrorProjection> {
        if matches!(
            self.state,
            RuntimeReceiptState::Denied | RuntimeReceiptState::Failed
        ) {
            RuntimeErrorProjection::from_receipt_outcome(self.outcome.outcome())
        } else {
            None
        }
    }

    /// The Runtime error code of a denied or failed receipt.
    fn runtime_code(&self) -> Option<RuntimeErrorCode> {
        self.error_projection().map(|projection| projection.code)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RuntimeInfo {
    schema_version: String,
    pid: u32,
    host: String,
    port: u16,
    owner_epoch: OwnerEpoch,
    started_at_unix_ms: u64,
}

/// Exact process selected by local Runtime discovery; this is not an authentication credential.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RuntimeShutdownTarget {
    pub owner_epoch: OwnerEpoch,
    pub pid: u32,
    pub started_at_unix_ms: u64,
}

impl RuntimeShutdownTarget {
    pub fn validate(&self) -> RuntimeContractResult<()> {
        if self.pid == 0 || self.started_at_unix_ms == 0 {
            return Err(RuntimeContractError::new(
                RuntimeContractCode::InvalidShutdownTarget,
            ));
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RuntimeShutdownDecision {
    Accepted,
    Busy,
    OwnerMismatch,
    AlreadyStopping,
}

impl RuntimeShutdownDecision {
    /// LIFECYCLE-PHASE (`runtime-client` 26): the word the decision serializes as, the
    /// `decision` of a shutdown request's public phase (`PublicLifecyclePhase`). The match names
    /// every decision, so a decision added without its word does not compile.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Accepted => "accepted",
            Self::Busy => "busy",
            Self::OwnerMismatch => "owner_mismatch",
            Self::AlreadyStopping => "already_stopping",
        }
    }
}

impl RuntimeInfo {
    pub const fn shutdown_target(&self) -> RuntimeShutdownTarget {
        RuntimeShutdownTarget {
            owner_epoch: self.owner_epoch,
            pid: self.pid,
            started_at_unix_ms: self.started_at_unix_ms,
        }
    }
    pub fn new(
        pid: u32,
        host: impl Into<String>,
        port: u16,
        owner_epoch: OwnerEpoch,
        started_at_unix_ms: u64,
    ) -> RuntimeContractResult<Self> {
        let info = Self {
            schema_version: RUNTIME_INFO_SCHEMA_VERSION.to_string(),
            pid,
            host: host.into(),
            port,
            owner_epoch,
            started_at_unix_ms,
        };
        info.validate()?;
        Ok(info)
    }

    pub fn validate(&self) -> RuntimeContractResult<()> {
        if self.schema_version != RUNTIME_INFO_SCHEMA_VERSION {
            return Err(RuntimeContractError::new(
                RuntimeContractCode::UnsupportedRuntimeInfoSchema,
            ));
        }
        let host = self
            .host
            .parse::<IpAddr>()
            .map_err(|_| RuntimeContractError::new(RuntimeContractCode::InvalidRuntimeHost))?;
        if self.pid == 0 || self.port == 0 || self.started_at_unix_ms == 0 || !host.is_loopback() {
            return Err(RuntimeContractError::new(
                RuntimeContractCode::InvalidRuntimeInfo,
            ));
        }
        Ok(())
    }

    pub fn socket_addr(&self) -> RuntimeContractResult<SocketAddr> {
        self.validate()?;
        let host = self
            .host
            .parse::<IpAddr>()
            .map_err(|_| RuntimeContractError::new(RuntimeContractCode::InvalidRuntimeHost))?;
        Ok(SocketAddr::new(host, self.port))
    }

    pub const fn pid(&self) -> u32 {
        self.pid
    }

    pub fn host(&self) -> &str {
        &self.host
    }

    pub const fn port(&self) -> u16 {
        self.port
    }

    pub const fn owner_epoch(&self) -> OwnerEpoch {
        self.owner_epoch
    }

    pub const fn started_at_unix_ms(&self) -> u64 {
        self.started_at_unix_ms
    }
}

fn validate_point(x: i32, y: i32) -> RuntimeContractResult<()> {
    if x < 0 || y < 0 {
        return Err(RuntimeContractError::new(
            RuntimeContractCode::InvalidInputCoordinate,
        ));
    }
    Ok(())
}

fn validate_duration(duration_ms: u64) -> RuntimeContractResult<()> {
    if !(1..=MAX_INPUT_DURATION_MS).contains(&duration_ms) {
        return Err(RuntimeContractError::new(
            RuntimeContractCode::InvalidInputDuration,
        ));
    }
    Ok(())
}

/// Workflow #336 PKG-S2 (option 丙): a package named by its `package_id` in Lab and observation
/// evidence (`package_label`), bounded as a task label: 1 to 256 bytes, no control character.
fn is_package_label(value: &str) -> bool {
    !value.is_empty() && value.len() <= 256 && !value.chars().any(char::is_control)
}

fn validate_sha256_hex(value: &str) -> RuntimeContractResult<()> {
    if value.len() != 64
        || !value
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
    {
        return Err(RuntimeContractError::new(
            RuntimeContractCode::InvalidSha256,
        ));
    }
    Ok(())
}

fn validate_canonical_sha256(value: &str) -> RuntimeContractResult<()> {
    value
        .strip_prefix("sha256:")
        .ok_or_else(|| RuntimeContractError::new(RuntimeContractCode::InvalidSha256))
        .and_then(validate_sha256_hex)
}

const fn terminal_event_type(outcome: TaskOutcome) -> EventType {
    match outcome {
        TaskOutcome::Success => EventType::TaskCompleted,
        TaskOutcome::Failure => EventType::TaskFailed,
        TaskOutcome::Cancelled => EventType::TaskCancelled,
    }
}

/// Validates a registered instance alias without changing its UTF-8 bytes.
pub fn validate_instance_alias(value: &str) -> RuntimeContractResult<()> {
    if value.is_empty()
        || value.len() > MAX_INSTANCE_ALIAS_BYTES
        || value.chars().any(char::is_control)
    {
        return Err(RuntimeContractError::new(SharedCode::InvalidInstanceAlias));
    }
    Ok(())
}

/// A governance connection's declarative identity card (Workflow #318 cfg4): the connecting
/// client said who it was instead of presenting a shared secret. The Runtime verified the card
/// against its governance policy and recorded every declaration, accepted or refused, as a
/// `governance.identity_declared` event. Actor and source are the request envelope's and are
/// never repeated here. Workflow #434 LAB-6S4a (0.12.63): the request that declared it is gone;
/// the card stays as the shape of the records a ledger already holds.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GovernanceIdentityCard {
    /// The client name: `1..=64` bytes of `[A-Za-z0-9._-]` (`validate_governance_client`).
    pub client: String,
    /// The client's own version text: `1..=32` bytes without control characters.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub client_version: Option<String>,
    /// The instance alias the client acts for; the Runtime requires it to be registered.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub instance: Option<String>,
}

impl GovernanceIdentityCard {
    pub fn validate(&self) -> RuntimeContractResult<()> {
        validate_governance_client(&self.client)?;
        if let Some(version) = &self.client_version
            && (version.is_empty()
                || version.len() > MAX_GOVERNANCE_CLIENT_VERSION_BYTES
                || version.chars().any(char::is_control))
        {
            return Err(RuntimeContractError::new(
                RuntimeContractCode::InvalidGovernanceClientVersion,
            ));
        }
        if let Some(instance) = &self.instance {
            validate_instance_alias(instance).map_err(|_| {
                RuntimeContractError::new(RuntimeContractCode::InvalidGovernanceInstance)
            })?;
        }
        Ok(())
    }
}

/// The card's client-name rule.
pub fn validate_governance_client(client: &str) -> RuntimeContractResult<()> {
    if client.is_empty()
        || client.len() > MAX_GOVERNANCE_CLIENT_BYTES
        || !client
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'_' | b'-'))
    {
        return Err(RuntimeContractError::new(
            RuntimeContractCode::InvalidGovernanceClient,
        ));
    }
    Ok(())
}

/// Bound of the configured game identifier a status instance carries (the scheduling
/// identifier bound).
const MAX_STATUS_GAME_ID_BYTES: usize = 128;

fn validate_bounded_text(
    value: &str,
    max_bytes: usize,
    code: impl Into<Code>,
) -> RuntimeContractResult<()> {
    if value.is_empty()
        || value.len() > max_bytes
        || value.chars().any(|character| character == '\0')
    {
        return Err(RuntimeContractError::new(code));
    }
    Ok(())
}

fn valid_client_origin(actor: EventActor, source: EventSource) -> bool {
    matches!(
        source,
        EventSource::Cli | EventSource::Ui | EventSource::Lab | EventSource::Adapter
    ) && matches!(
        actor,
        EventActor::User | EventActor::Cli | EventActor::Ui | EventActor::Lab | EventActor::Agent
    )
}

#[cfg(test)]
#[path = "runtime/tests.rs"]
mod tests;

// Workflow #434 LAB-6S1a: the initiator on `BindChannel`, `ChannelBound` and the receipt.
#[cfg(test)]
mod gate_434_lab6s1a;

// Workflow #434 LAB-6S1b: `validate()` judges no request by its origin.
#[cfg(test)]
mod gate_434_lab6s1b;

// Workflow #392 DA-5ab fix round 1: the check of an observation's projection frame.
#[cfg(test)]
mod gate_392_da5ab;

// Workflow #463 S3-8: the request member `ContainedTaskRequest.variables` (`runtime-client` 11).
#[cfg(test)]
mod gate_463_s38;

// Workflow #482 T: the request member `ContainedTaskRequest.prerequisite_paths` (`runtime-client`
// 17).
#[cfg(test)]
mod gate_482_t;

// #479 PERSON fix round 1: the request member `ResumeScheduling.person_dealt_with`
// (`runtime-client` 19).
#[cfg(test)]
mod gate_479_person;

// POOL-VIEW: the request `PoolView`, its answer's shape and the cut of its rows (`runtime-client`
// 23).
#[cfg(test)]
mod gate_pool_view;

// Workflow #522 BOOK-B5-3: the request member `GoalPageView.with_book` and the member
// `booked_pools` of the row `set` (`runtime-client` 41).
#[cfg(test)]
mod gate_goal_page_book;

// The press in one action: the action `press` of `RealtimeControl` and its answer's member
// `agent_press` (`runtime-client` 42).
#[cfg(test)]
mod gate_realtime_press;

// A realtime takeover handed over: the action `hand_over` of `RealtimeControl` and its answer's
// member `run_out` (`runtime-client` 44).
#[cfg(test)]
mod gate_realtime_hand_over;

// FACT-PREFIX: the request member `RuntimeFactSnapshot.key_prefixes` and the answer member
// `records_total` (`runtime-client` 27).
#[cfg(test)]
mod gate_fact_prefix;

// Since 0.12.196: the request member `PerformanceStatus.with_ledger_check` and the answer member
// `ledger_check` (`runtime-client` 43).
#[cfg(test)]
mod gate_ledger_check;

// Since 0.12.205: the request member `StartReport.with_timings` and the answer member `timings`
// (`runtime-client` 55).
#[cfg(test)]
mod gate_start_timings;

// Since 0.12.198: the request members `DisplayRuleView.frame_id` and
// `ScheduleExplanation.with_paused_tasks` and their answers' members (`runtime-client` 45).
#[cfg(test)]
mod gate_client_reads_45;

// Since 0.12.200: the request member `ApplyInstanceChange.with_device` and the answer member
// `InstanceChange.device` (`runtime-client` 46).
#[cfg(test)]
mod gate_instance_device_46;

// PAUSE-EXPIRY: the request member `PauseScheduling.expires_at_unix_ms` and the status member
// `InstancePauseState.expires_at_unix_ms` (`runtime-client` 28).
#[cfg(test)]
mod gate_pause_expiry;

// Workflow #526 standby read: the request member `Status.with_standby` and the status members
// `RuntimeInstanceStatus.standby` and `RuntimeControlPlaneStatus.standby_unread` (`runtime-client`
// 53).
#[cfg(test)]
mod gate_526_standby_read;

// Workflow #515 FOCUS-READ: the request `ForegroundView`, its answer's shape, and the status read
// byte for byte as under revision 30 (`runtime-client` 31).
#[cfg(test)]
mod gate_515_focus_read;

// The request member `Input.named_application_id` of Workflow #515 NAMED-TAP, removed
// (`runtime-client` 37): an `Input` that carries it does not decode.
#[cfg(test)]
mod gate_515_named_tap;

// The console's live view, S0: the four requests of a view and their answers, the words of a
// view's state, their classification and the UI list (`runtime-client` 34).
#[cfg(test)]
mod gate_live_view_s0;

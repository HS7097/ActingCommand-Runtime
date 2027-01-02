// SPDX-License-Identifier: AGPL-3.0-only

//! Runtime-owned admission and execution for contained semantic task packages.

use crate::codes::{
    ConfirmationProblem, ExecutionKernelCode, ExecutionKernelLocation, GuardProblem, ProgramProblem,
};
use crate::{
    ExecutionBundleError, ExternallyVerifiedBundle, InputFrameContext, ObservedFrame,
    RunDecisionError, RunDecisionKind, RunDirective, RunFailureObservation, RunFailureStage,
    RunOperationCandidate, RunOperationFailureDecision, RunOperationPolicy, RunPause,
    RunPauseReason, RunStateConfig, RunStateMachine, RunTerminal, decide_run_operation_failure,
    select_run_operation,
};
use actingcommand_contract::codes::SharedCode;
use actingcommand_contract::outcome::{Code, Outcome, StateProblem};
use actingcommand_contract::{
    ApplicationLifecycleAction, DesignatedEffectReach, EffectiveOperationTiming,
    EffectiveTaskTiming, EffectiveTimingSource, EffectiveTimingValue, InputAction,
    InputSamplingEvidence, InputSamplingRegion, OCR_FIELDS_REPORT_SCHEMA, OcrFieldDictionary,
    OcrFieldReason, OcrFieldRecord, OcrFieldResult, OcrFieldType, OcrFieldValue,
    OcrFieldsDeclaration, OcrFieldsReport, PHASED_CONTROL_SCHEMA, RecognizedTarget,
    RecognizedTargetRole, ResourceAdjustmentAmount, ResourceAdjustmentDeclaration,
    ResourceReadingDeclaration, SEGMENTED_SWIPE_BRAKE_DISTANCE_PX,
    SEGMENTED_SWIPE_BRAKE_DURATION_MS, SEGMENTED_SWIPE_CORNER_HOLD_MS,
    SEGMENTED_SWIPE_HORIZONTAL_DURATION_MS, SEGMENTED_SWIPE_SLOPE_IN, SEGMENTED_SWIPE_SLOPE_OUT,
    SchedulingOutcomeDeclaration, TASK_RECOGNITION_TARGET_LIMIT, TaskOutcome, TaskPhase,
    TaskPhaseEvidence, TaskSchema, TaskTimingCheckPosition, TaskTimingFailure, TaskTimingScope,
    TaskTimingStage, validate_resource_adjustments, validate_resource_readings,
};
// #411 A20: a phased route's refusal names the refused member.
use actingcommand_contract::{TaskPhaseRefusal, validate_task_phases_located};
// Workflow #392 DA-2a: the run's display declaration, the frame gate's scale frame.
use actingcommand_contract::StandardPackDisplayLayout;
// Workflow #522 S4c: the anchor a recognition target declares, which the input that follows it takes.
use actingcommand_contract::DisplayAnchor;
// Realtime S3 fix round 1: the box a recognition target gives a realtime click.
use actingcommand_contract::RealtimeTargetBox;
use display_gate::{FramePixels, ScaleFrame};
// Workflow #392 DA-5ab: the Lab's frames and inputs take the frame gate's own map and resample.
pub use display_gate::{LabBaseScene, lab_display_map, lab_scene_on_base};
// Workflow #392 DA-2b-C1: and, in the Runtime, under the rule a run of their instance takes.
pub use display_gate::{
    lab_display_map_under, lab_found_box_on_base, lab_found_box_on_base_anchored, lab_scene_under,
};
// #411 A44: each candidate page's verdict (ledger revision 4, register §1.153 LR-8).
use actingcommand_contract::{
    RecognitionCandidateScore, RecognitionCandidateScores, TASK_RECOGNITION_CANDIDATE_SCORE_LIMIT,
};
use capture_cadence::{CaptureBackoff, MAX_DECLARED_INTERVAL_MS, StillLimitReached};
use loading::{Charge, FrameRow, LoadingAllowance, LoadingFrame, LoadingLimit};
use observation_window::{InputRecheck, RecheckedInput};
use sample_retry::{
    ExtraRounds, FirstCapture, ObservationFailure, SampleRetries, is_geometry_change,
    is_turned_frame, is_uncalibrated_capture,
};
use still_wait::StillUnrecognised;
use timing::PaceClock;
use wait_step::{HeldFrame, HeldPage};
// Workflow #373 NAV-3b: entry page sets.
use actingcommand_contract::{
    EntryProblem, TaskPhaseEntry, TaskPhaseOperation, phase_entry_start, phase_entry_starts,
    validate_entry_page_set,
};
use actingcommand_device::{Frame, PixelFormat};
use actingcommand_pack_containment::{ContainmentError, LoadedBundle};
use actingcommand_page_detector::{
    PageBatchResult, PageDetector, PageEvaluation, PageOutcome, PageSet, PageTargetEvaluation,
    PageTargetRole, require_all_page_evaluations,
};
// Workflow #373 NAV-5: the runtime keeps the scene of an entry check's last frame for its
// first locate (M-373 §5.2 item 1).
pub use actingcommand_recognition::{Scene, ScenePixelFormat};
// Workflow #411 B12: the Runtime's one frame-change measure (`contracts/color-digest.md`, section
// Frame change), for the kernel and the host alike.
pub use actingcommand_recognition::color_digest::{
    ColorDigest, FRAME_CHANGE_MAX_MILLI, frame_change_digest, frame_change_digest_from_pixels,
    frame_change_milli,
};
use actingcommand_recognition_pack::{
    OcrProviderExecutionEvidence, OcrTextEvidence, PackRect, PackRegion, RecognitionEvaluator,
    RecognitionPackErrorCode, RecognitionTarget, TargetEvaluation, TargetKind, TemplateAllowance,
    VisionProvider,
};
use serde::{Deserialize, Deserializer, Serialize};
use std::collections::{BTreeMap, BTreeSet, HashSet, VecDeque};
use std::error::Error;
use std::fmt;
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant, SystemTime};

// Workflow #390 EXEC-1: ordered candidate operations on one page.
mod candidates;
// PERF-B1 (Workflow #407 B1): a wait's capture cadence.
mod capture_cadence;
// ACT-1 (Workflow #407): the settled path of a step after its input.
mod settled_path;
// ACT-4 (Workflow #407): the final state of a step, `target_present` and `target_gone`.
mod final_state;
// LOAD-3 (Workflow #407): the one frame judgement of a wait and its loading pages' allowance.
mod loading;
// Workflow #390 OUT-2: the caps of a designated effect set.
mod designated_effects;
// Workflow #526 standby: whether a package may be an instance's standby package.
mod standby;
pub use standby::{StandbyJudged, StandbyRefusal, StandbyRoot, standby_registration_refusal};
// Workflow #526 standby: the kernel's gates of the standby package's rules.
#[cfg(test)]
mod gate_526_standby;
// #412 Lab B-3 S1: one declared operation run as the kernel runs it.
mod declared_operation;
mod linear;
// Workflow #506 S1: a bounded loop of a linear step plan, each round decided on its own frame.
mod linear_loop;
// LINEAR-AGAIN: a block of a linear step plan gone through again from its start when it comes
// back to its first page, at most a declared number of rounds.
mod linear_again;
// LINEAR-AGAIN: the kernel's gates of `again`.
#[cfg(test)]
mod gate_linear_again;
// Workflow #501 S3: a step of a linear plan lends the instance to an external runner's one process.
mod external_step;
// Workflow #501 S3: the kernel's gates of the external step.
#[cfg(test)]
mod gate_501_s3;
// Workflow #428 S168-4: a list read from a page, written whole as a record-list fact.
mod list_reading;
// Workflow #428 S168-4: the list reading's named tests, the kernel's halves.
#[cfg(test)]
mod gate_428_s168_4;
// Workflow #428 S168-LK: a step of a linear plan reads a list.
#[cfg(test)]
mod gate_428_s168_lk;
// Workflow #503 LIST-A: a list reading that wants only the keys it declares passes over the rest.
#[cfg(test)]
mod gate_503_list_a;
// Workflow #503 LIST-A3: the dry run of a list reading answers every position it read.
#[cfg(test)]
mod gate_503_list_a3;
// Workflow #503 LIST-B: a list reading over cards identified by pictures.
#[cfg(test)]
mod gate_503_list_b;
// Workflow #503 LIST-C: a scan's end may require that the list has stopped moving.
#[cfg(test)]
mod gate_503_list_c;
// Workflow #503 LIST-D: a list reading over a layout that declares its own evaluation budget.
#[cfg(test)]
mod gate_503_list_d;
// PASSED-CONF: a list whose column is a template's `passed` feature that did not pass.
#[cfg(test)]
mod gate_passed_conf;
// Workflow #500 SEEK: a select step's paged scan seeks its page by a variable.
#[cfg(test)]
mod gate_500_seek;
// Workflow #482 SC: the one window of a scan's step, from its declaration alone.
#[cfg(test)]
mod gate_482_sc;
// Workflow #482 K1-S1: a select step passes over names outside its dictionary.
#[cfg(test)]
mod gate_482_k1s;
// Workflow #482 K1-L and 6b: a list reading names where it passed over and the key its count is
// written under, and may fail its run when its list gives no reading.
#[cfg(test)]
mod gate_482_k1l;
// Workflow #450 FL-1a and FL-1b: a list grouped from fields read one position per frame.
mod field_list;
// Workflow #450 FL-1a and FL-1b: the field list's named tests, the kernel's halves.
#[cfg(test)]
mod gate_450_fl1;
// Workflow #453 S8: the models a package's recognition pack names, its OCR and NN targets'.
#[cfg(test)]
mod gate_453_s8;
// Workflow #463 U1: a linear step's closing decision on a screen its package never recorded.
#[cfg(test)]
mod gate_463_u1;
// Workflow #463 K1: a linear task runs a select step and ends empty normally.
#[cfg(test)]
mod gate_463_k1;
// Workflow #463 K2: a linear task ends normally on a declared ending page.
#[cfg(test)]
mod gate_463_k2;
// Workflow #463 KP-1: a linear step presses the back key.
#[cfg(test)]
mod gate_463_kp1;
// Workflow #477 LR-1: a press step of a linear plan presses its count on its page.
#[cfg(test)]
mod gate_477_lr1;
// A press step asks for its action seed once; each later press draws from it with its number.
#[cfg(test)]
mod gate_press_seed;
// Workflow #506 S1: a bounded loop of a linear plan, each round decided on its own frame.
#[cfg(test)]
mod gate_506_loop;
// Workflow #463 V1: a package's declared variables at kernel admission.
#[cfg(test)]
mod gate_463_v1;
// Workflow #463 V2: a run reads its package's variables with their kinds' types.
#[cfg(test)]
mod gate_463_v2;
// Workflow #455 TK-1: a run without a value of a variable only a rule gives is refused before
// any input.
#[cfg(test)]
mod gate_455_tk1;
// Workflow #469 K2: a page-graph step's end and a guard's refusal say why.
#[cfg(test)]
mod gate_469_k2;
// Workflow #469 D4b: a vision provider failure at a guard, a `when` or an identity is reported as
// one.
#[cfg(test)]
mod gate_469_d4b;
// Workflow #463 K-R3a: a scan select dry-run offline as far as its decision.
#[cfg(test)]
mod gate_463_r3a;
// Workflow #463 K-b and K-c: a scan select run over screens with its moves; a scan without an end.
#[cfg(test)]
mod gate_463_kbc;
// Workflow #390 EXEC-2.
mod observation_window;
// Workflow #384 D2-S2.
mod readings;
// Workflow #411 B15 R1: declared remedies and provided capabilities.
mod remedies;
// Workflow #522 C2a, C3 and C4: a game root's marks and the first-frame measurement.
mod calibration_marks;
pub use calibration_marks::{
    CalibrationDecision, CalibrationFirstFrame, CalibrationImage, CalibrationProbe,
    CalibrationRefinedPage, CalibrationRefusal, CalibrationVerification,
};
// What the tools read of a feature package's targets that a game root's `unknown_screen` names.
mod unknown_screen_targets;
// The owner's direction of 12-25 (0.12.186): what one frame no page is recognised on shows, judged
// by the game root's `unknown_screen`; pure, for the Runtime's own handling and an offline trial.
mod unknown_screen;
pub use unknown_screen::{
    UnknownScreenButton, UnknownScreenIconReading, UnknownScreenMovingVerdict,
    UnknownScreenReading, UnknownScreenSight, UnknownScreenUnread, UnknownScreenVerdict,
    blank_screen, judged_screen_moved, unknown_screen_moving_verdict, unknown_screen_reads_same,
    unknown_screen_same_button, unknown_screen_verdict, unknown_screen_word_is_joined,
    whole_screen_digest, whole_screen_moved,
};
// The coordinator's rulings of 12-25 on the unknown screen, items 3, 12, 14 and 15: the judgement.
#[cfg(test)]
mod gate_unknown_screen_s2;
// Workflow #386 SR-1.
mod sample_retry;
// #411 A43b: a wait on a still screen it cannot recognise is counted unpaced.
mod still_wait;
// STORE-FG-1: the admission cross-checks of a control declaration's `store_update`.
mod store_steps;
// Workflow #308 SEL-L3: the scan session engine.
mod run_tables;
mod scan;
mod selection;
// Workflow #396 REC-1.
#[cfg(test)]
mod text_locate_tests;
// Workflow #396 REC-2.
mod timing;
// Workflow #522 BOOK-B4b-1: how a package makes the turns its run is told to make.
mod turns;
pub use turns::{CountedTurns, PackageTurns, TurnUse};
// #411 B36/B19 (A35-S3): a wait step without input, and a confirmation's wait page.
#[cfg(test)]
mod unique_tests;
mod wait_step;
// Workflow #396 REC-5.
#[cfg(test)]
mod scales_tests;
// Workflow #428 OCR-SCALE-1.
#[cfg(test)]
mod ocr_scale_tests;
// An OCR field whose region lies between two templates.
#[cfg(test)]
mod gate_ocr_between;
// Workflow #386 SR-1.
#[cfg(test)]
mod gate_386_sr1;
// #385 P-k1a (exec key 91): waits × the step's factor, limits on the budget clock.
#[cfg(test)]
mod gate_385_pk1;
// Workflow #308 SEL-L6a.
#[cfg(test)]
mod gate_308_l6a;
// Workflow #308 SEL-L6b.
#[cfg(test)]
mod gate_308_l6b;
// Workflow #308 SEL-L3.
#[cfg(test)]
mod gate_308_l3;
// Workflow #308 SEL-L3b: the horizontal axis, the held drag and the page flip of a scan.
#[cfg(test)]
mod gate_308_l3b;
// Workflow #308 SEL-L4b: a select over a scan, its decision, return and confirmation.
#[cfg(test)]
mod gate_308_l4b;
// Workflow #308 SEL-L4b: on_empty ends and expect_identity in a run.
#[cfg(test)]
mod l4b_run_tests;
// Workflow #308 SEL-L4b: admission of scan, on_empty and expect_identity.
#[cfg(test)]
mod gate_308_l4b_admission;
// Workflow #308 SEL-L4b-T (exec key 82): expect_identity through a pool of template targets.
#[cfg(test)]
mod gate_308_l4bt;

// #412 Lab B-3 S1 (exec keys 136 to 143 and 180): the kernel runs one declared operation as a
// run would, and returns after that one step.
#[cfg(test)]
mod gate_412_b3_s1;

// Workflow #387 D1c-F: the pack's segmented swipe and the stability sample's two causes.
#[cfg(test)]
mod gate_387_d1cf;
// Workflow #390 EXEC-1.
#[cfg(test)]
mod gate_390_exec1;
// #411 B16 part 1 and B22, slice BT-KEY (exec keys 152 to 157): a per-run operation cap and a
// keyed guard refusal.
#[cfg(test)]
mod gate_411_bt_key;
// Workflow #390 EXEC-2.
#[cfg(test)]
mod gate_390_exec2;
// Workflow #411 B12 (exec key 126): the input recheck `still_frames` and input rechecks under
// `linear_steps`.
#[cfg(test)]
mod gate_411_b12;
// Workflow #390 EXEC-3.
#[cfg(test)]
mod gate_390_exec3;
// Workflow #390 OUT-2.
#[cfg(test)]
mod gate_390_out2;
// #411 B5/B14/B20/B24, slice BT-B5 (exec keys 120 to 124): stage end pages and entry pages.
#[cfg(test)]
mod gate_411_bt_b5;
// Workflow #428 NAV-L1 (register §1.319): a phased layer enters at its entry page's stage.
#[cfg(test)]
mod gate_428_nav_l1;
// Workflow #428 DIAG-SI (register §1.320): `contained_task_state_invalid` says what was invalid.
#[cfg(test)]
mod gate_428_diag_si;
// Workflow #448 SBUD-1 (register §1.333): admission compares a select step's and a list
// reading's candidate provider need with the step's limit, by the run's own rule.
#[cfg(test)]
mod gate_448_sbud1;
// SCAN-MEASURED: a select's scan checks its later viewports against the need it measured, and the
// recognition pack's own time check before a recognition is reported by the sampling's codes.
#[cfg(test)]
mod gate_scan_measured;
// Workflow #396 REC-6.
#[cfg(test)]
mod value_test_tests;
// Workflow #384 D2-S2.
#[cfg(test)]
mod gate_384_d2s2;
// Workflow #384 D2-S3.
#[cfg(test)]
mod gate_384_d2s3;
// Workflow #390 READ-1: a fraction reading's denominator as a second reading key.
#[cfg(test)]
mod gate_390_read1;
// Workflow #390 R-10.
#[cfg(test)]
mod gate_390_r10;

// #411 B36 + B19, slice A35-S3 (exec keys 175 to 179): a wait step without input, and a
// confirmation's wait page.
#[cfg(test)]
mod gate_411_b36;
// STORE-FG-1: the `store_update` declaration, its admission and the routing of a store step's tap.
#[cfg(test)]
mod gate_store_fg1;

// Workflow #387 D1c-G: a vision provider failure during a run is reported by its cause.
#[cfg(test)]
mod gate_387_d1cg;
// Workflow #373 NAV-3a, test row N3a-1 (exec key 67): a page-graph package declares a
// prerequisite package; the NAV-3a follow-up (exec key 71): it needs a page entry.
#[cfg(test)]
mod gate_373_nav3a;
// Test plan v2.2 E-5 G5 (exec key 3): linear_steps.
#[cfg(test)]
mod gate_e5_linear;
// Test plan v2.2 E-5 G7 (exec key 4): a single-frame select step.
#[cfg(test)]
mod gate_e5_select;
// #411 B4, slice BT-B4 (exec key 165): a single-frame select step confirms by its decision.
#[cfg(test)]
mod gate_411_bt_b4;
// Workflow #404 FS-3 (register §1.284): a single-frame select step confirms by tracking its
// choice within `track_px` and taps it where the confirmation frame shows it.
#[cfg(test)]
mod gate_404_fs3;
// Workflow #390 lpbox (exec key 76): a long press takes a click box.
#[cfg(test)]
mod gate_390_lpbox;
// Test plan v2.2 §3.10 E-3, EXEC-I4: shared test support (the scripted-frame runtime).
#[cfg(test)]
mod tests;
// Test plan v2.2 E-3 G3 (exec keys 5 and 21): the screen disagrees with the pack.
#[cfg(test)]
mod gate_382_e3;
// #411 A15 (exec key 88): an unconfirmed step names the page of its last frame.
#[cfg(test)]
mod gate_rc2_a15;
// #411 A45 T2: an entry check of a package without entry pages names the missing declaration.
#[cfg(test)]
mod gate_411_a45;
// #411 A44 writer (exec keys 171 and 172; ledger revision 4 row LR-8): a page recognition hands
// the host each candidate page's best score and verdict, the first 16 of them.
#[cfg(test)]
mod gate_411_a44;
// #411 E2 T1 (A28): a run that exhausts its step budget ends with the step budget's own code.
#[cfg(test)]
mod gate_411_e2;
// #411 A43b (exec keys 133 to 135): a wait on a still screen it cannot recognise is not
// stretched by the pacing factor.
#[cfg(test)]
mod gate_411_a43b;
// Workflow #411 B15 R1 (exec key 95): `provides` with parameters, the metadata reader of the
// remedy declarations and the declared parameter defaults.
#[cfg(test)]
mod gate_411_b15p;
// #411 Lab L6 (exec key 99): the whole-package replay reports the readings and fields its run
// took.
#[cfg(test)]
mod gate_lab_l6;
// Workflow #406 T12 (exec key 110): centre-hotspot draws and the least-recent landing point.
#[cfg(test)]
mod gate_406_t12;
// Workflow #406 T3 (exec key 111): the path drag the kernel generates in a box.
#[cfg(test)]
mod gate_406_t3;
// HS-4 (#402, register §1.268): every input of a package's run names its step's frame.
#[cfg(test)]
mod gate_hs4;
// #411 Lab RP (exec key 115): the Lab's single-step select evaluations read the run parameters.
#[cfg(test)]
mod gate_411_lab_rp;
// PERF-B1 (Workflow #407 B1): a wait's own capture interval, the configured
// ceiling of a declared interval, and the back-off on unchanged frames.
#[cfg(test)]
mod gate_407_b1;
// STILL-1 (Workflow #407, register §1.249): a wait on a still screen ends at its limit.
#[cfg(test)]
mod gate_still1;

// ACT-1 (Workflow #407, register §1.250): the settled path of a step after its input.
#[cfg(test)]
mod gate_act1;
// ACT-4 (Workflow #407, register §1.254): final-state targets, flip evidence and a step without
// `post_delay_ms` on the settled path.
#[cfg(test)]
mod gate_act4;
// The share of an area's pixels near a few colors, on the frame gate, in every place a page graph
// takes it and in the offline readers.
#[cfg(test)]
mod gate_color_share;
// LOAD-2 (Workflow #407, register §1.258): the admission of `expect_after.loading` and of a step
// plan's wait page and loading.
#[cfg(test)]
mod gate_load2;
// LOAD-3 (Workflow #407, register §1.260): the page-graph run's waits on the package's loading
// pages, under `execution.loading.mode`.
#[cfg(test)]
mod gate_load3;
// LOAD-4 (Workflow #407, register §1.262): a step plan's waits on loading pages, and a loading set
// with no limit refused at admission.
#[cfg(test)]
mod gate_load4;
// MARK-LOUD ML8: the public checks of a task declaration against its control name their rule.
#[cfg(test)]
mod gate_mark_loud_ml8;
// Workflow #392 DA-2a: the display adapter's frame gate.
mod display_gate;
// Workflow #392 DA-2a (model 392 v1.2 §13 rows DA2-T1 to T3, T6, T12, T14, T15, the identity
// test): the gate at the six capture entries.
#[cfg(test)]
mod gate_392_da2a;
// Workflow #392 DA-2b-A: a translated frame recognised at its placed regions (its scans were
// refused before they started until DA-2b-S). Workflow #392 DA-2b-B: its inputs drawn in base
// pixels, a found box's first brought back to its base box.
#[cfg(test)]
mod gate_392_da2b_a;
// Workflow #522 S3a: under a rule by `factor` a template drawn where another zone than its search
// box's corners' moves it is still found.
#[cfg(test)]
mod gate_522_s3a;
// Workflow #522 S4b: a recognition target's box placed with the anchor its package declares; such a
// box that does not fit fails its own target alone, one without the member the whole pack as before.
#[cfg(test)]
mod gate_522_s4b;
// Workflow #522 S4c: the input that follows a target that declares its anchor goes back to the base
// and leaves in that anchor's zones, its sampling regions carrying it.
#[cfg(test)]
mod gate_522_s4c;
// Workflow #522 S4d: an operation's own boxes and points take the anchor their click declares,
// placed strictly and carried on their sampling regions.
#[cfg(test)]
mod gate_522_s4d;
// Workflow #392 DA-2b-S: a select step's scan and a list reading on a translated frame, their
// tracking area and readable band placed by the dispatched frame's map.
#[cfg(test)]
mod gate_392_da2b_s;
// Workflow #392 RM-1: on a resampled frame a template short of its bar is compared once more, both
// sides smoothed; every other frame and comparison is judged as before.
#[cfg(test)]
mod gate_392_rm1;
// #402 HS-5d (register §1.279): the arrival wait goes on across a display's change.
#[cfg(test)]
mod gate_hs5d;
// Workflow #479 IOS-ENTRY (0.12.119): the arrival wait after a `launch` or a `restart` goes on
// across frames of the other orientation; after an input such a frame still ends the run.
#[cfg(test)]
mod gate_479_turned_arrival;
// Workflow #479 IOS-BLACK (since 0.12.135): the arrival wait after a start goes on across captures
// that see no picture; a window of them ends the wait with its own code.
#[cfg(test)]
mod gate_479_ios_black;
// #479 TPL-ALLOW: a task's guards and its pages judge under the one template allowance it was
// prepared with.
#[cfg(test)]
mod gate_479_tpl_allow;
// Workflow #392 DA-2b-R: an OCR observation's region evidence in device-frame pixels.
mod ocr_region_device;
pub use actingcommand_selection_policy::LoadedTable;
use actingcommand_selection_policy::SelectionPolicy;
pub use capture_cadence::CaptureCadence;
pub use declared_operation::{DeclaredOperation, DeclaredOperationOutcome};
pub use external_step::{
    ExternalArgument, ExternalRunnerSupport, ExternalStepAnswer, ExternalStepRequest,
};
pub use linear::linear_main_interface;
pub use list_reading::{
    ListDryRunPosition, ListDryRunSummary, ListDryRunUnknown, ListPassedOverPosition,
    ListPositionAnswer, ListPositionRead, ListReadingDeclaration, ListReadingDryRun,
    ListReadingMiss, ListReadingRows, ListUnreadCause,
};
pub use loading::{LoadingEvent, LoadingMode, LoadingRecord};
pub use readings::{
    ReadingMarks, ResourceAdjustmentAmountValue, ResourceAdjustmentResult, ResourceReadingMiss,
    ResourceReadingProblem, judge_resource_adjustment_amount, judge_resource_reading,
};
pub use remedies::{
    GivenParameterProblem, GivenParameterRefusal, GivenVariableProblem, GivenVariableRefusal,
    RUN_PARAMETERS_KEY_PREFIX, RemedyDeclarations, RunParameters,
};
pub use run_tables::{RunTableFailure, RunTableRead, RunTables};
pub use scan::{
    ScanDeclaration, ScanDryRun, ScanDryRunDecided, ScanDryRunMember, ScanDryRunUnknown,
    ScanDryRunViewport, ScanOverlapGeometry, ScanOverlapWindow, dry_run_list_reading, dry_run_scan,
    dry_run_scan_decide, dry_run_scan_with_tables, overlap_window, replay_scan,
    replay_scan_with_tables,
};
pub use selection::{SelectionDryRun, SelectionState, SelectionStateRequest, dry_run_select};
pub use settled_path::{SettledHolds, SettledPath};
pub use timing::{
    ContainedTaskBoundaryIdentity, ContainedTaskBoundaryTiming, ContainedTaskEvaluationTiming,
    ContainedTaskTimingContext, observe_instant_span,
};

const CONTROL_SCHEMA: &str = "Lab-1y.control.v1";
const DEFAULT_CAPTURE_INTERVAL_MS: u64 = 50;
const DEFAULT_TASK_TIMEOUT_MS: u64 = 60_000;
const DEFAULT_STEP_TIMEOUT_MS: u64 = 5_000;
const DEFAULT_MAX_STEPS: u32 = 100;
const MAX_TASK_TIMEOUT_MS: u64 = actingcommand_contract::MAX_CONTAINED_TASK_TIMEOUT_MS;
const MAX_STEP_TIMEOUT_MS: u64 = 60_000;
/// The longest post-input delay an operation may declare. PERF-B1 moved the capture interval's
/// bound, which this one shared, to the configuration (`execution.capture`); this one is unchanged.
const MAX_POST_DELAY_MS: u64 = 5_000;
const MAX_STEPS: u32 = 1_000;
const MAX_PREREQUISITE_PACKAGE_ID_BYTES: usize = 256;
const PREREQUISITE_ENTRY_UNMATCHED: Code =
    ExecutionKernelCode::ContainedTaskPrerequisiteEntryUnmatched.code();
/// Workflow #371-2: a page-graph step whose operation decided Fail after its postcondition was
/// not confirmed, without a declared error page.
const STEP_UNCONFIRMED: Code = ExecutionKernelCode::ContainedTaskStepUnconfirmed.code();
/// Workflow #371-2: a page-graph step whose operation decided Fail on a declared error page.
const ERROR_PAGE_REACHED: Code = ExecutionKernelCode::ContainedTaskErrorPageReached.code();
const RETURN_HOME_ENTRY_UNMATCHED: Code =
    ExecutionKernelCode::ContainedTaskReturnHomeEntryUnmatched.code();
const MAX_STABILITY_PIXEL_BYTES: usize = 4;
const MAX_POST_ADMISSION_OCR_FRAMES: u32 = 256;
const MAX_POST_ADMISSION_OCR_ITEMS: u32 = 4_096;
const MAX_POST_ADMISSION_OCR_STRING_BYTES: u32 = 4_096;
const MAX_POST_ADMISSION_OCR_TOTAL_BYTES: u64 = 4 * 1024 * 1024;
const MAX_POST_ADMISSION_OCR_TRUTH_ENTRIES: u32 = 4_096;
const MAX_POST_ADMISSION_OCR_TARGETS: usize = 32;
const POST_ADMISSION_OCR_TRUTH_SCHEMA_V1: &str = "actingcommand.ocr-truth-set.v1";
const POST_ADMISSION_OCR_TRUTH_SCHEMA_V2: &str = "actingcommand.ocr-truth-set.v2";
const POST_ADMISSION_OCR_COMPARISON_SCHEMA_V1: &str =
    "actingcommand.runtime.post-admission-ocr-comparison.v1";
const POST_ADMISSION_OCR_COMPARISON_SCHEMA_V2: &str =
    "actingcommand.runtime.post-admission-ocr-comparison.v2";
const MAX_POST_ADMISSION_OCR_ALIASES: usize = 1_024;
const POST_ADMISSION_OCR_TOLERANT_PREDICATE: &str = "exactly_one_unicode_scalar_substitution_v1";
const POST_ADMISSION_OCR_TOLERANT_MAX_SUBSTITUTIONS: u8 = 1;
const POST_ADMISSION_OCR_MAX_RETRY_INDEX: u32 = 1;
const MAX_POST_ADMISSION_OCR_TOLERANT_CANDIDATE_CHECKS: u64 = 4 * 1024 * 1024;
const MAX_POST_ADMISSION_OCR_TOLERANT_SCALAR_COMPARISONS: u64 = 16 * 1024 * 1024;
const MAX_POST_ADMISSION_OCR_CANDIDATE_WITNESSES: usize = 2;

fn deserialize_non_null_option<'de, D, T>(deserializer: D) -> Result<Option<T>, D::Error>
where
    D: Deserializer<'de>,
    T: Deserialize<'de>,
{
    T::deserialize(deserializer).map(Some)
}

/// A contained task failure's code: a registered code, or a code of the runtime host that the
/// host relays through [`ContainedTaskRunError::task`] and that A2b registers (Workflow #378).
/// Either way the failure is reported by its spelling ([`ContainedTaskCode::as_str`]).
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum ContainedTaskCode {
    Registered(Code),
    Host { host_code: &'static str },
}

impl ContainedTaskCode {
    /// The code's spelling.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Registered(code) => code.as_str(),
            Self::Host { host_code } => host_code,
        }
    }

    /// The code as a record's outcome (ledger revision 3): a registered code as it is, a
    /// relayed host code through the embedded catalog ([`Outcome::relayed`]).
    pub fn outcome(self) -> actingcommand_contract::outcome::Outcome {
        match self {
            Self::Registered(code) => actingcommand_contract::outcome::Outcome::new(code),
            Self::Host { host_code } => {
                actingcommand_contract::outcome::Outcome::relayed(host_code)
            }
        }
    }
}

impl From<Code> for ContainedTaskCode {
    fn from(code: Code) -> Self {
        Self::Registered(code)
    }
}

/// Prints the spelling as the former `&'static str` code did, so a derived `Debug` of a type
/// that holds the code is unchanged.
impl fmt::Debug for ContainedTaskCode {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Debug::fmt(self.as_str(), formatter)
    }
}

impl fmt::Display for ContainedTaskCode {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.as_str())
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ContainedTaskError {
    code: ContainedTaskCode,
    detail: Option<String>,
    /// Boxed: only timed failures carry it, and inline it would put the error at 128 bytes now
    /// that the code is a 24-byte `ContainedTaskCode` (clippy `result_large_err`).
    timing: Option<Box<TaskTimingFailure>>,
    timing_check_position: Option<TaskTimingCheckPosition>,
    declaration_issue: Option<Box<actingcommand_contract::ResourceDeclarationIssue>>,
    /// Workflow #336 PKG-S2 (option 丙): the `package_id` the package's control declares, when
    /// preparation read one; a refused declaration's record names it. Workflow #386 SR-3: every
    /// refusal after the control was read carries it, so a refusal names the package it
    /// suspends.
    declaration_package: Option<Box<str>>,
    ppocr_diagnostics: actingcommand_contract::PpocrDiagnostics,
    /// Workflow #386 SR-1: the failure's outcome with the values its code declares, when the
    /// kernel attached them (a sampling timeout's `attempts`, `timeout_ms` and `stage`; a
    /// sampling budget's `required_ms` with `remaining_ms` or `limit_ms`).
    values: Option<Box<Outcome>>,
    /// Workflow #411 B1 (follow-up BT-B1-FIX): a sampling timeout that cut its observation's
    /// recognition short, so that recognition has no result; the observation's retry decision
    /// closes it as abandoned ([`SampleRetries::retry`]).
    recognition_abandoned: bool,
    /// Workflow #463 U1b: a linear step's closing decision found a screen the package never
    /// recorded, whichever code the run ends with; the runtime names the frame of the run's
    /// `Failure` pin by this verdict, not by the code.
    closing_unrecorded: bool,
    /// Since 0.12.186: a page evaluation whose every failed page ran out of the vision provider's
    /// time ([`Self::provider_timed_out`]).
    provider_timed_out: bool,
}

impl ContainedTaskError {
    fn new(code: impl Into<Code>) -> Self {
        Self::from_code(ContainedTaskCode::Registered(code.into()))
    }

    fn from_code(code: ContainedTaskCode) -> Self {
        Self {
            code,
            detail: None,
            timing: None,
            timing_check_position: None,
            declaration_issue: None,
            declaration_package: None,
            ppocr_diagnostics: Vec::new(),
            values: None,
            recognition_abandoned: false,
            closing_unrecorded: false,
            provider_timed_out: false,
        }
    }

    pub fn with_detail(code: impl Into<Code>, detail: impl Into<String>) -> Self {
        Self {
            code: ContainedTaskCode::Registered(code.into()),
            detail: Some(detail.into()),
            timing: None,
            timing_check_position: None,
            declaration_issue: None,
            declaration_package: None,
            ppocr_diagnostics: Vec::new(),
            values: None,
            recognition_abandoned: false,
            closing_unrecorded: false,
            provider_timed_out: false,
        }
    }

    /// Workflow #463 U1b: the failure ends a run whose closing decision found a screen the
    /// package never recorded.
    fn with_closing_unrecorded(mut self) -> Self {
        self.closing_unrecorded = true;
        self
    }

    /// Workflow #463 U1b: whether a linear step's closing decision found a screen the package
    /// never recorded and ended the run with this failure, whichever its code
    /// ([`UnrecordedScreenEnd`]): the frame of the run's `Failure` pin is that decision's last.
    pub fn closing_found_unrecorded(&self) -> bool {
        self.closing_unrecorded
    }

    /// Since 0.12.186 (the coordinator's rulings of 12-26 on the review of the unknown screen's
    /// loop, item 4 of those that do not block): whether a page evaluation failed for the vision
    /// provider's time alone, its wait for a model another request held included
    /// (`RecognitionPackError::provider_timed_out`): another moment may judge the same pages.
    pub fn provider_timed_out(&self) -> bool {
        self.provider_timed_out
    }

    /// Workflow #386 SR-1: a failure of `code` whose outcome carries the values `values` adds to
    /// it.
    fn valued(code: Code, values: impl FnOnce(Outcome) -> Outcome) -> Self {
        Self::new(code).with_values(values(Outcome::new(code)))
    }

    /// Workflow #386 SR-1: the failure with `outcome` (its own code with the values it declares)
    /// as its outcome.
    fn with_values(mut self, outcome: Outcome) -> Self {
        self.values = Some(Box::new(outcome));
        self
    }

    /// Workflow #411 B28: a `resource_declaration_invalid` refusal whose issue names a member of
    /// the wrong type, where the grammar names the shape the member must have, carries that
    /// shape (`expected_shape`); any other failure is returned unchanged.
    fn with_expected_shape(self) -> Self {
        let shape = self
            .declaration_issue
            .as_deref()
            .and_then(actingcommand_pack_containment::source::declaration_expected_shape);
        match shape {
            Some(shape) => {
                let outcome =
                    Outcome::new(SharedCode::ResourceDeclarationInvalid).expected_shape(shape);
                self.with_values(outcome)
            }
            None => self,
        }
    }

    /// Workflow #411 B39 (A part): a gate entry failure whose outcome also names the outcome key
    /// of the scheduling outcome mapping the prerequisite layer before it ended on
    /// (`layer_outcome_key`); the failure's code, timing and detail are unchanged.
    pub fn with_layer_outcome_key(self, key: &str) -> Self {
        let outcome = self.outcome().layer_outcome_key(key);
        self.with_values(outcome)
    }

    /// Workflow #522 S4c fix round 1: the failure whose outcome also names the recognition target
    /// `target_id` (`target_id`), when the key table takes the name as an id; its code, detail and
    /// every other mark and value unchanged.
    fn naming_target(self, target_id: &str) -> Self {
        if !actingcommand_contract::outcome::key_text_fits(
            actingcommand_contract::outcome::KeyKind::Id,
            target_id,
        ) {
            return self;
        }
        let outcome = self.outcome().target_id(target_id);
        self.with_values(outcome)
    }

    /// Workflow #522 S4d: the failure whose outcome also names the package's operation
    /// `operation_id` (`pack_operation_id`), when the key table takes the name as an id; its code,
    /// detail and every other mark and value unchanged.
    fn naming_operation(self, operation_id: &str) -> Self {
        if !actingcommand_contract::outcome::key_text_fits(
            actingcommand_contract::outcome::KeyKind::Id,
            operation_id,
        ) {
            return self;
        }
        let outcome = self.outcome().pack_operation_id(operation_id);
        self.with_values(outcome)
    }

    /// Workflow #386 SR-1: whether the kernel attached the values the code declares.
    pub fn has_values(&self) -> bool {
        self.values.is_some()
    }

    /// Workflow #479 IOS-ENTRY (0.12.119; `contracts/device-binding.md`, "An iOS handset", "A
    /// portrait frame at the entry"): this failure ends its run as `code` instead, its own
    /// outcome (its code and every value it carries) kept whole as the cause (`caused_by`). Its
    /// detail, timing and every other mark stay as they are.
    pub fn end_as(&mut self, code: impl Into<Code>) {
        let code = code.into();
        let cause = self.outcome();
        self.code = ContainedTaskCode::Registered(code);
        self.values = Some(Box::new(Outcome::new(code).caused_by(cause)));
    }

    /// Workflow #479 IOS-BLACK (since 0.12.135; `contracts/device-binding.md`, "The black
    /// picture"): `cause` becomes a further cause of this failure (`caused_by`); its code, every
    /// value and cause it carries, its detail, its timing and every other mark stay as they are.
    /// The runtime names so the capture that saw no picture last, when the run's wait ended while
    /// its captures saw none.
    pub fn add_caused_by(&mut self, cause: Outcome) {
        let outcome = self.outcome().caused_by(cause);
        self.values = Some(Box::new(outcome));
    }

    /// Workflow #411 B1 (follow-up BT-B1-FIX): the sampling timeout `self` cut its observation's
    /// recognition short; that recognition has no result to record.
    fn abandoning_recognition(mut self) -> Self {
        self.recognition_abandoned = true;
        self
    }

    /// Workflow #411 B1 (follow-up BT-B1-FIX): whether the failure left its observation's
    /// recognition without a result ([`Self::abandoning_recognition`]).
    fn abandons_recognition(&self) -> bool {
        self.recognition_abandoned
    }

    /// The failure as an outcome: its code with the values the kernel attached (Workflow #386
    /// SR-1), otherwise its code alone.
    pub fn outcome(&self) -> Outcome {
        match &self.values {
            Some(outcome) => outcome.as_ref().clone(),
            None => self.code.outcome(),
        }
    }

    fn with_timing(mut self, timing: Option<TaskTimingFailure>) -> Self {
        self.timing = timing.map(Box::new);
        self
    }

    fn timed(
        code: impl Into<Code>,
        scope: TaskTimingScope,
        stage: TaskTimingStage,
        elapsed: Duration,
        limit: Duration,
        required_delay: Option<Duration>,
    ) -> Self {
        Self::new(code).with_timing(Some(TaskTimingFailure {
            scope,
            stage,
            elapsed_ms: elapsed.as_millis() as u64,
            limit_ms: limit.as_millis() as u64,
            required_delay_ms: required_delay.map(|delay| delay.as_millis() as u64),
        }))
    }

    /// STILL-1: the failure of a wait that ended on its still limit carries `held_ms` and
    /// `limit_ms` beside the values it already has; any other failure is returned unchanged.
    fn with_still_limit(self, reached: Option<StillLimitReached>) -> Self {
        match reached {
            Some(reached) => {
                let outcome = reached.values(self.outcome());
                self.with_values(outcome)
            }
            None => self,
        }
    }

    /// LOAD-3: the failure of a wait that ended on its loading allowance carries
    /// `loading_page_id`, `loading_ms` and `loading_limit_ms` beside the values it already has;
    /// any other failure is returned unchanged.
    fn with_loading_limit(self, reached: Option<LoadingLimit>) -> Self {
        match reached {
            Some(reached) => {
                let outcome = reached.values(self.outcome());
                self.with_values(outcome)
            }
            None => self,
        }
    }

    pub fn timing(&self) -> Option<&TaskTimingFailure> {
        self.timing.as_deref()
    }

    fn with_timing_check_position(mut self, position: TaskTimingCheckPosition) -> Self {
        self.timing_check_position = Some(position);
        self
    }

    pub fn timing_check_position(&self) -> Option<TaskTimingCheckPosition> {
        self.timing_check_position
    }

    pub const fn code(&self) -> ContainedTaskCode {
        self.code
    }

    pub fn detail(&self) -> Option<&str> {
        self.detail.as_deref()
    }

    pub fn ppocr_diagnostics(&self) -> &actingcommand_contract::PpocrDiagnostics {
        &self.ppocr_diagnostics
    }

    pub fn with_ppocr_diagnostics(
        mut self,
        diagnostics: actingcommand_contract::PpocrDiagnostics,
    ) -> Self {
        self.ppocr_diagnostics.extend(diagnostics);
        self
    }

    pub fn declaration_issue(&self) -> Option<&actingcommand_contract::ResourceDeclarationIssue> {
        self.declaration_issue.as_deref()
    }

    /// Workflow #336 PKG-S2 (option 丙): the `package_id` of the package whose declaration was
    /// refused, when preparation read it from the package's control; the refusal record's
    /// `package_label`.
    pub fn declaration_package(&self) -> Option<&str> {
        self.declaration_issue
            .as_ref()
            .and(self.declaration_package.as_deref())
    }

    /// Workflow #386 SR-3: the `package_id` the refused package's control declares, when
    /// preparation read one, whatever the refusal: the task package a suspend code suspends.
    pub fn package_id(&self) -> Option<&str> {
        self.declaration_package.as_deref()
    }
}

/// Workflow #386 SR-1 (scheduling model §2.3): a running observation with less time left
/// (`remaining`) than its recognition needs (`required_ms`); `code` is
/// `recognition_sample_budget_insufficient` or `candidate_sample_budget_insufficient`.
fn sample_budget_insufficient(
    code: ExecutionKernelCode,
    required_ms: u64,
    remaining: Duration,
) -> ContainedTaskError {
    ContainedTaskError::valued(code.code(), |outcome| {
        outcome.required_ms(required_ms).remaining_ms(remaining)
    })
}

/// Workflow #386 SR-1 (scheduling model §2.4 item 1): admission refuses a task whose declared
/// sampling (`required_ms`) exceeds the smaller of its step and task timeouts (`limit_ms`);
/// `pack_operation_id` is the package's id of the operation when one operation exceeds it (the
/// outcome key of that name, an id, not a code or a location). `error` is the refusal of
/// `recognition_sample_budget_invalid` with its developer detail.
fn sample_budget_invalid(
    error: ContainedTaskError,
    required_ms: u64,
    limit_ms: u64,
    pack_operation_id: Option<&str>,
) -> ContainedTaskError {
    let outcome = Outcome::new(ExecutionKernelCode::RecognitionSampleBudgetInvalid)
        .required_ms(required_ms)
        .limit_ms(limit_ms);
    error.with_values(match pack_operation_id {
        Some(pack_operation_id) => outcome.pack_operation_id(pack_operation_id),
        None => outcome,
    })
}

/// Workflow #428 DIAG-SI (register §1.320): `contained_task_state_invalid` naming its kind,
/// `problem` (`state_problem`), with the locating values `values` adds where the place knows them
/// (`page_id`, `pack_operation_id`, `phase_id`). The code, its category and how the run ends are
/// unchanged; only the values are new.
fn state_invalid(
    problem: StateProblem,
    values: impl FnOnce(Outcome) -> Outcome,
) -> ContainedTaskError {
    ContainedTaskError::valued(SharedCode::ContainedTaskStateInvalid.code(), |outcome| {
        values(outcome.state_problem(problem))
    })
}

/// Workflow #428 DIAG-SI: a Runtime-internal invariant broke, with the values `values` adds.
fn invariant_broken(values: impl FnOnce(Outcome) -> Outcome) -> ContainedTaskError {
    state_invalid(StateProblem::RuntimeInvariant, values)
}

/// Workflow #428 DIAG-SI: [`invariant_broken`] with its developer detail `detail`, as the place
/// wrote it before.
fn invariant_detailed(detail: &str, values: impl FnOnce(Outcome) -> Outcome) -> ContainedTaskError {
    let code = SharedCode::ContainedTaskStateInvalid.code();
    ContainedTaskError::with_detail(code, detail).with_values(values(
        Outcome::new(code).state_problem(StateProblem::RuntimeInvariant),
    ))
}

/// Workflow #428 DIAG-SI: the kind of invalid state a refusal of the run's state machine is, by
/// the kind the machine gives it ([`RunDecisionKind`]), never by its message.
fn decision_problem(error: &RunDecisionError) -> StateProblem {
    match error.kind() {
        RunDecisionKind::NoOperationFromPage => StateProblem::NoMoveFromPage,
        RunDecisionKind::TransitionRefused => StateProblem::TransitionRefused,
        RunDecisionKind::Invalid | RunDecisionKind::CandidatesExhausted => {
            StateProblem::RuntimeInvariant
        }
    }
}

/// Workflow #428 DIAG-SI: the run's state machine refused `error`: `contained_task_state_invalid`
/// with the kind of the refusal, the operation the kernel named (`pack_operation_id`, when it
/// named one) and the page (`page_id`) and the stage (`phase_id`, a phased route's) the machine
/// is on.
fn machine_refusal(
    error: &RunDecisionError,
    machine: &RunStateMachine,
    operation_id: Option<&str>,
) -> ContainedTaskError {
    state_invalid(decision_problem(error), |outcome| {
        let outcome = match operation_id {
            Some(operation_id) => outcome.pack_operation_id(operation_id),
            None => outcome,
        };
        let outcome = match machine.current_page() {
            Some(page) => outcome.page_id(page),
            None => outcome,
        };
        match machine.phase_evidence(None) {
            Some(phase) => outcome.phase_id(phase.id),
            None => outcome,
        }
    })
}

impl fmt::Display for ContainedTaskError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "contained task error {}", self.code)?;
        if let Some(detail) = &self.detail {
            write!(formatter, ": {detail}")?;
        }
        Ok(())
    }
}

impl Error for ContainedTaskError {}

#[derive(Debug)]
pub enum ContainedTaskRunError<E> {
    /// A record failure, or an operation failure without a nonfatal classification.
    Boundary(E),
    /// The operation callback's original error, classified by its owner as nonfatal.
    NonfatalOperation(E),
    Task(ContainedTaskError),
}

type OcrEvaluationObserver<'a> = dyn FnMut(
        &str,
        &actingcommand_recognition_pack::RecognitionPackResult<
            actingcommand_recognition_pack::OcrObservationEvaluation,
        >,
    ) -> Result<(), ContainedTaskError>
    + 'a;

/// A fresh frame's scene (its passed page, or the scene of a frame on which no page passed) and
/// the timing it was taken under (Workflow #390 EXEC-2).
type FreshFrameObservation = (Result<PageObservation, Scene>, ContainedTaskTimingContext);

impl<E> ContainedTaskRunError<E> {
    /// A task failure with a code of the runtime host, which the host still holds as its
    /// spelling (A2b registers the host's codes and retypes this constructor).
    pub fn task(host_code: &'static str) -> Self {
        Self::Task(ContainedTaskError::from_code(ContainedTaskCode::Host {
            host_code,
        }))
    }

    /// Workflow #411 A1: a task failure of the registered `code` whose failure carries
    /// `outcome`, the outcome of `code` with the values that code declares.
    pub fn task_with_outcome(code: impl Into<Code>, outcome: Outcome) -> Self {
        Self::Task(ContainedTaskError::new(code).with_values(outcome))
    }

    fn operation<R: ContainedTaskRuntime<Error = E>>(error: E) -> Self {
        match R::classify_error(&error) {
            ContainedTaskRuntimeErrorClass::Nonfatal => Self::NonfatalOperation(error),
            ContainedTaskRuntimeErrorClass::Fatal | ContainedTaskRuntimeErrorClass::Unknown => {
                Self::Boundary(error)
            }
        }
    }
}

impl<E> From<ContainedTaskError> for ContainedTaskRunError<E> {
    fn from(error: ContainedTaskError) -> Self {
        Self::Task(error)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StabilityRegion {
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StabilityComparisonMode {
    ExactPixelsV1,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct StabilityComparisonParameters {}

impl<'de> Deserialize<'de> for StabilityComparisonParameters {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        struct EmptyObjectVisitor;

        impl<'de> serde::de::Visitor<'de> for EmptyObjectVisitor {
            type Value = StabilityComparisonParameters;

            fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
                formatter.write_str("an empty exact_pixels_v1 parameters object")
            }

            fn visit_map<M>(self, mut map: M) -> Result<Self::Value, M::Error>
            where
                M: serde::de::MapAccess<'de>,
            {
                if let Some(key) = map.next_key::<String>()? {
                    let _: serde::de::IgnoredAny = map.next_value()?;
                    return Err(serde::de::Error::unknown_field(&key, &[]));
                }
                Ok(StabilityComparisonParameters {})
            }
        }

        deserializer.deserialize_map(EmptyObjectVisitor)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StabilityComparisonDeclaration {
    pub mode: StabilityComparisonMode,
    pub parameters: StabilityComparisonParameters,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StabilityTerminationDeclaration {
    pub region: StabilityRegion,
    pub comparison: StabilityComparisonDeclaration,
    pub consecutive_unchanged_threshold: u32,
    pub max_steps: u32,
}

impl StabilityTerminationDeclaration {
    fn validate(
        &self,
        resolution: &Resolution,
        root_max_steps: Option<u32>,
    ) -> Result<(), ContainedTaskError> {
        if root_max_steps != Some(self.max_steps)
            || self.consecutive_unchanged_threshold == 0
            || self.consecutive_unchanged_threshold >= self.max_steps
            || self.max_steps > MAX_STEPS
        {
            return Err(ContainedTaskError::new(
                ExecutionKernelCode::ContainedTaskControlInvalid.code(),
            ));
        }
        self.region.validate(resolution)
    }
}

impl StabilityRegion {
    fn validate(&self, resolution: &Resolution) -> Result<(), ContainedTaskError> {
        let Some(end_x) = self.x.checked_add(self.width) else {
            return Err(ContainedTaskError::new(
                ExecutionKernelCode::ContainedTaskControlInvalid.code(),
            ));
        };
        let Some(end_y) = self.y.checked_add(self.height) else {
            return Err(ContainedTaskError::new(
                ExecutionKernelCode::ContainedTaskControlInvalid.code(),
            ));
        };
        if self.width == 0
            || self.height == 0
            || end_x > resolution.width
            || end_y > resolution.height
        {
            return Err(ContainedTaskError::new(
                ExecutionKernelCode::ContainedTaskControlInvalid.code(),
            ));
        }
        validate_stability_crop_byte_layout(*self, resolution)
    }
}

fn validate_stability_crop_byte_layout(
    region: StabilityRegion,
    resolution: &Resolution,
) -> Result<(), ContainedTaskError> {
    let invalid =
        || ContainedTaskError::new(ExecutionKernelCode::ContainedTaskControlInvalid.code());
    let frame_width = usize::try_from(resolution.width).map_err(|_| invalid())?;
    let frame_height = usize::try_from(resolution.height).map_err(|_| invalid())?;
    let x = usize::try_from(region.x).map_err(|_| invalid())?;
    let y = usize::try_from(region.y).map_err(|_| invalid())?;
    let width = usize::try_from(region.width).map_err(|_| invalid())?;
    let height = usize::try_from(region.height).map_err(|_| invalid())?;
    let frame_stride = frame_width
        .checked_mul(MAX_STABILITY_PIXEL_BYTES)
        .ok_or_else(invalid)?;
    let frame_bytes = frame_stride.checked_mul(frame_height).ok_or_else(invalid)?;
    let row_bytes = width
        .checked_mul(MAX_STABILITY_PIXEL_BYTES)
        .ok_or_else(invalid)?;
    let last_row = y.checked_add(height - 1).ok_or_else(invalid)?;
    let last_row_start = last_row
        .checked_mul(frame_stride)
        .and_then(|offset| {
            x.checked_mul(MAX_STABILITY_PIXEL_BYTES)
                .and_then(|x_offset| offset.checked_add(x_offset))
        })
        .ok_or_else(invalid)?;
    let crop_end = last_row_start.checked_add(row_bytes).ok_or_else(invalid)?;
    if crop_end > frame_bytes {
        return Err(invalid());
    }
    Ok(())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StabilityComparisonResult {
    Changed,
    Unchanged,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StabilityTerminalReason {
    ConsecutiveUnchangedThresholdReached,
    MaxStepsReached,
}

impl StabilityTerminalReason {
    /// The registered code whose spelling the reason serializes as (Workflow #378: shared with
    /// ledger-forensics, which reads the reason back).
    pub const fn code(self) -> Code {
        match self {
            Self::ConsecutiveUnchangedThresholdReached => {
                SharedCode::ConsecutiveUnchangedThresholdReached.code()
            }
            Self::MaxStepsReached => SharedCode::MaxStepsReached.code(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PostAdmissionOcrNormalization {
    TrimLowercaseV1,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PostAdmissionOcrComparisonMode {
    ExactSetV1,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct PostAdmissionOcrObservation {
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    regions: BTreeMap<String, actingcommand_contract::OcrRegionEvidence>,
    #[serde(skip_serializing_if = "Option::is_none")]
    page_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    personal: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    target_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    text: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    confidence: Option<Option<f32>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    blocks: Option<Vec<OcrTextEvidence>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    execution: Option<OcrProviderExecutionEvidence>,
    #[serde(skip_serializing_if = "Option::is_none")]
    targets: Option<Vec<PostAdmissionOcrTargetObservation>>,
}

// Observation confidences come only from the recognition owner's finite-score validation.
impl Eq for PostAdmissionOcrObservation {}

impl PostAdmissionOcrObservation {
    pub fn contains_personal_fields(&self) -> bool {
        self.personal == Some(true)
    }
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct PostAdmissionOcrTargetObservation {
    target_id: String,
    text: String,
    confidence: Option<f32>,
    blocks: Vec<OcrTextEvidence>,
    execution: OcrProviderExecutionEvidence,
}

// Target confidences come only from the recognition owner's finite-score validation.
impl Eq for PostAdmissionOcrTargetObservation {}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct PostAdmissionOcrObservedValue {
    value: String,
    occurrences: u32,
    confidences: Vec<Option<f32>>,
}

// Collected confidences inherit the same finite-score invariant as each observation.
impl Eq for PostAdmissionOcrObservedValue {}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum PostAdmissionOcrMappingDisposition {
    CanonicalExact,
    AliasExact,
    TolerantUnique,
    RetryRequiredAbsent,
    RetryRequiredAmbiguous,
    UnmatchedAfterRetry,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct PostAdmissionOcrCandidateEvidence {
    canonical: String,
    differing_scalars: u8,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct PostAdmissionOcrMappingEvidence {
    frame_index: u32,
    retry_index: u32,
    target_id: String,
    raw_text: String,
    normalized_text: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    canonical: Option<String>,
    confidence: Option<f32>,
    candidate_count: u32,
    candidates: Vec<PostAdmissionOcrCandidateEvidence>,
    disposition: PostAdmissionOcrMappingDisposition,
}

// Mapping confidences inherit the recognition owner's finite-score invariant.
impl Eq for PostAdmissionOcrMappingEvidence {}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct PostAdmissionOcrClassificationContract {
    predicate: &'static str,
    max_substitutions: u8,
    max_retry_index: u32,
    max_candidate_checks: u64,
    candidate_checks: u64,
    max_scalar_comparisons: u64,
    scalar_comparisons: u64,
    max_candidate_witnesses: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct PostAdmissionOcrDuplicateEvidence {
    pub value: String,
    pub occurrences: u32,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct PostAdmissionOcrComparisonReport {
    schema_version: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    target_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    target_ids: Option<Vec<String>>,
    truth_set_path: String,
    normalization: PostAdmissionOcrNormalization,
    comparison: PostAdmissionOcrComparisonMode,
    outcome_key: String,
    frames_collected: u32,
    items_collected: u32,
    discarded_empty_items: u32,
    total_observed_utf8_bytes: u64,
    exact_match: bool,
    truth: Vec<String>,
    observed: Vec<PostAdmissionOcrObservedValue>,
    #[serde(skip_serializing_if = "Option::is_none")]
    classification_contract: Option<PostAdmissionOcrClassificationContract>,
    #[serde(skip_serializing_if = "Option::is_none")]
    mapping_evidence: Option<Vec<PostAdmissionOcrMappingEvidence>>,
    missed: Vec<String>,
    unexpected: Vec<String>,
    duplicates: Vec<PostAdmissionOcrDuplicateEvidence>,
}

impl Eq for PostAdmissionOcrComparisonReport {}

impl PostAdmissionOcrComparisonReport {
    pub fn outcome_key(&self) -> &str {
        &self.outcome_key
    }

    pub const fn frames_collected(&self) -> u32 {
        self.frames_collected
    }
}

/// The truth set a post-admission comparison reads, by its task-local path. Workflow #336
/// PKG-S2 (option 丙, D5): a `sha256` it may still declare is an `IgnoredPin`.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
struct PostAdmissionOcrTruthReference {
    path: String,
    #[serde(default, rename = "sha256")]
    _ignored_sha256: actingcommand_contract::IgnoredPin,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
struct PostAdmissionOcrLimits {
    max_frames: u32,
    max_items: u32,
    max_string_bytes: u32,
    max_total_bytes: u64,
    max_truth_entries: u32,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
struct PostAdmissionOcrDeclaration {
    #[serde(default, deserialize_with = "deserialize_non_null_option")]
    page_id: Option<String>,
    #[serde(default, deserialize_with = "deserialize_non_null_option")]
    page_ids: Option<Vec<String>>,
    #[serde(default, deserialize_with = "deserialize_non_null_option")]
    target_id: Option<String>,
    #[serde(default, deserialize_with = "deserialize_non_null_option")]
    target_ids: Option<Vec<String>>,
    truth_set: PostAdmissionOcrTruthReference,
    normalization: PostAdmissionOcrNormalization,
    comparison: PostAdmissionOcrComparisonMode,
    limits: PostAdmissionOcrLimits,
    outcome_key: String,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct PostAdmissionOcrTruthSet {
    schema_version: String,
    items: Vec<String>,
    #[serde(default)]
    aliases: Option<Vec<PostAdmissionOcrTruthAlias>>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct PostAdmissionOcrTruthAlias {
    observed: String,
    canonical: String,
}

#[derive(Debug, Clone)]
struct PreparedPostAdmissionOcr {
    declaration: PostAdmissionOcrDeclaration,
    page_ids: Vec<String>,
    target_ids: Vec<String>,
    truth: Vec<String>,
    truth_scalar_lengths: Vec<usize>,
    aliases: BTreeMap<String, String>,
    truth_schema_v2: bool,
}

#[derive(Debug, Clone)]
struct PreparedOcrFields {
    declaration: OcrFieldsDeclaration,
    dictionaries: BTreeMap<String, OcrFieldDictionary>,
}

/// Workflow #396 REC-6, REC-8: the OCR targets a run collects or reads (fields, the collection
/// mode's targets, readings), whose observation by a page gate is kept for the same frame and
/// counts in the page recognition's text read budget.
fn kept_ocr_targets(
    fields: Option<&PreparedOcrFields>,
    prepared: Option<&PreparedPostAdmissionOcr>,
    readings: Option<&[ResourceReadingDeclaration]>,
) -> HashSet<String> {
    let fields = fields
        .into_iter()
        .flat_map(|fields| fields.declaration.fields.iter())
        .map(|field| field.target_id.clone());
    let collected = prepared
        .into_iter()
        .flat_map(|prepared| prepared.target_ids.iter().cloned());
    let readings = readings
        .into_iter()
        .flatten()
        .map(|reading| reading.target_id.clone());
    fields.chain(collected).chain(readings).collect()
}

#[derive(Debug, Clone, Default)]
struct PostAdmissionOcrObservedAggregate {
    occurrences: u32,
    confidences: Vec<Option<f32>>,
}

#[derive(Debug, Default)]
struct PostAdmissionOcrCollector<'a> {
    fields: Option<&'a PreparedOcrFields>,
    field_records: Vec<OcrFieldRecord>,
    field_failure: Option<OcrFieldReason>,
    prepared: Option<&'a PreparedPostAdmissionOcr>,
    frames_collected: u32,
    items_collected: u32,
    discarded_empty_items: u32,
    total_observed_utf8_bytes: u64,
    values: BTreeMap<String, PostAdmissionOcrObservedAggregate>,
    mapping_evidence: Vec<PostAdmissionOcrMappingEvidence>,
    tolerant_candidate_checks: u64,
    tolerant_scalar_comparisons: u64,
    invocation_ids: BTreeSet<String>,
    /// Workflow #360: each target keeps one provider stream (one model) for the whole read;
    /// different targets may use different models.
    stream_bindings: BTreeMap<String, OcrProviderExecutionEvidence>,
    /// Workflow #384 D2-S2: the reading marks and the frames handed to recognition; `None` when
    /// the run does not read them (offline simulation, bound recovery entry, prerequisite).
    reading_relay: Option<readings::ReadingRelay<'a>>,
    /// Workflow #450 FL-1b: the run's field lists and the frames each collected; `None` when the
    /// run reads none (no list declared, offline simulation, bound recovery entry,
    /// `recognize_only`), and while the frame before an input under an action gap is captured,
    /// which is no list frame.
    field_lists: Option<field_list::FieldListRelay<'a>>,
    /// The fields report was recorded by a successful completion; a reading that then fails
    /// must not record it a second time.
    fields_report_recorded: bool,
}

impl<'a> PostAdmissionOcrCollector<'a> {
    fn new(prepared: Option<&'a PreparedPostAdmissionOcr>) -> Self {
        Self {
            prepared,
            ..Self::default()
        }
    }

    /// Workflow #396 REC-6: the OCR targets this run collects or reads (fields, the collection
    /// mode's targets, readings), whose observation by a page gate is kept for the same frame.
    /// Workflow #384 D2-S2: the readings are the reading marks of the run's relay; a frame handed
    /// to recognition takes the gate's observations of their targets.
    fn remembered_ocr_targets(&self) -> HashSet<String> {
        kept_ocr_targets(
            self.fields,
            self.prepared,
            self.reading_relay
                .as_ref()
                .map(readings::ReadingRelay::declarations),
        )
    }

    #[cfg(test)]
    fn observe(
        &mut self,
        game: &str,
        evaluator: &RecognitionEvaluator,
        page_label: &str,
        scene: &Scene,
    ) -> Result<Option<(u32, PostAdmissionOcrObservation)>, ContainedTaskError> {
        self.observe_in_context(game, &evaluator.scene_context(scene), page_label)
    }

    #[cfg(test)]
    fn observe_in_context(
        &mut self,
        game: &str,
        context: &actingcommand_recognition_pack::SceneEvaluation<'_>,
        page_label: &str,
    ) -> Result<Option<(u32, PostAdmissionOcrObservation)>, ContainedTaskError> {
        let scene = context.scene();
        let identity = display_gate::identity_for_test(scene.width(), scene.height());
        self.observe_in_context_recorded(game, context, page_label, &identity, &mut |_, _| Ok(()))
    }

    /// The OCR observation of one frame. Workflow #392 DA-2b-R: `map` is the frame's map, whose
    /// device frame the observation's and its field records' region evidence names
    /// ([`ocr_region_device::device_ocr_region`]); the observer sees each evaluation as
    /// recognition made it on the scale frame.
    fn observe_in_context_recorded(
        &mut self,
        game: &str,
        context: &actingcommand_recognition_pack::SceneEvaluation<'_>,
        page_label: &str,
        map: &actingcommand_display_adapter::DisplayMap,
        observer: &mut OcrEvaluationObserver<'_>,
    ) -> Result<Option<(u32, PostAdmissionOcrObservation)>, ContainedTaskError> {
        if self.fields.is_some() {
            return self.observe_fields(game, context, page_label, map, observer);
        }
        let Some(prepared) = self.prepared else {
            return Ok(None);
        };
        let declaration = &prepared.declaration;
        if !prepared
            .page_ids
            .iter()
            .any(|page_id| crate::page_anchor_matches(game, page_label, page_id))
            || self.frames_collected >= declaration.limits.max_frames
        {
            return Ok(None);
        }
        let mut invocation_ids = self.invocation_ids.clone();
        let mut stream_bindings = self.stream_bindings.clone();
        let mut values = self.values.clone();
        let mut mapping_evidence = self.mapping_evidence.clone();
        let mut tolerant_candidate_checks = self.tolerant_candidate_checks;
        let mut tolerant_scalar_comparisons = self.tolerant_scalar_comparisons;
        let mut discarded_empty_items = self.discarded_empty_items;
        let mut new_item_count = self.items_collected;
        let mut added_bytes = 0_u64;
        let frame_index = self.frames_collected;
        let max_string_bytes =
            usize::try_from(declaration.limits.max_string_bytes).map_err(|_| {
                ContainedTaskError::new(
                    ExecutionKernelCode::ContainedTaskPostAdmissionOcrInvalid.code(),
                )
            })?;
        let mut target_observations = Vec::with_capacity(prepared.target_ids.len());
        let mut regions = BTreeMap::new();
        for target_id in &prepared.target_ids {
            let max_retry_index = if prepared.truth_schema_v2 {
                POST_ADMISSION_OCR_MAX_RETRY_INDEX
            } else {
                0
            };
            let mut accepted_observation = None;
            for retry_index in 0..=max_retry_index {
                let result = context.evaluate_ocr_observation(target_id);
                observer(target_id, &result)?;
                let evaluated = result.map_err(|error| {
                    ContainedTaskError::with_detail(
                        SharedCode::ContainedTaskPostAdmissionOcrFailed.code(),
                        error.to_string(),
                    )
                })?;
                if evaluated.target_id != *target_id
                    || !invocation_ids.insert(evaluated.execution.invocation_id.clone())
                    || stream_bindings.get(target_id).is_some_and(|binding| {
                        !same_ocr_stream_binding(binding, &evaluated.execution)
                    })
                {
                    return Err(ContainedTaskError::new(
                        ExecutionKernelCode::ContainedTaskPostAdmissionOcrEvidenceMismatch.code(),
                    ));
                }
                stream_bindings
                    .entry(target_id.clone())
                    .or_insert_with(|| evaluated.execution.clone());
                let block_count = u32::try_from(evaluated.blocks.len()).map_err(|_| {
                    ContainedTaskError::new(
                        ExecutionKernelCode::ContainedTaskPostAdmissionOcrLimitExceeded.code(),
                    )
                })?;
                let evidence_item_count = if prepared.truth_schema_v2 && block_count == 0 {
                    1
                } else {
                    block_count
                };
                new_item_count =
                    new_item_count
                        .checked_add(evidence_item_count)
                        .ok_or_else(|| {
                            ContainedTaskError::new(
                                ExecutionKernelCode::ContainedTaskPostAdmissionOcrLimitExceeded
                                    .code(),
                            )
                        })?;
                if new_item_count > declaration.limits.max_items {
                    return Err(ContainedTaskError::new(
                        ExecutionKernelCode::ContainedTaskPostAdmissionOcrLimitExceeded.code(),
                    ));
                }
                added_bytes = added_bytes
                    .checked_add(u64::try_from(evaluated.text.len()).map_err(|_| {
                        ContainedTaskError::new(
                            ExecutionKernelCode::ContainedTaskPostAdmissionOcrLimitExceeded.code(),
                        )
                    })?)
                    .ok_or_else(|| {
                        ContainedTaskError::new(
                            ExecutionKernelCode::ContainedTaskPostAdmissionOcrLimitExceeded.code(),
                        )
                    })?;
                let mut retry_required = prepared.truth_schema_v2 && evaluated.blocks.is_empty();
                let mut attempt_values = Vec::with_capacity(evaluated.blocks.len());
                if prepared.truth_schema_v2 && evaluated.blocks.is_empty() {
                    mapping_evidence.push(PostAdmissionOcrMappingEvidence {
                        frame_index,
                        retry_index,
                        target_id: evaluated.target_id.clone(),
                        raw_text: evaluated.text.clone(),
                        normalized_text: normalize_post_admission_ocr(
                            &evaluated.text,
                            declaration.normalization,
                        ),
                        canonical: None,
                        confidence: evaluated.confidence,
                        candidate_count: 0,
                        candidates: Vec::new(),
                        disposition: unresolved_mapping_disposition(retry_index, 0),
                    });
                }
                for block in &evaluated.blocks {
                    if block.text.len() > max_string_bytes {
                        return Err(ContainedTaskError::new(
                            ExecutionKernelCode::ContainedTaskPostAdmissionOcrLimitExceeded.code(),
                        ));
                    }
                    added_bytes = added_bytes
                        .checked_add(u64::try_from(block.text.len()).map_err(|_| {
                            ContainedTaskError::new(
                                ExecutionKernelCode::ContainedTaskPostAdmissionOcrLimitExceeded
                                    .code(),
                            )
                        })?)
                        .ok_or_else(|| {
                            ContainedTaskError::new(
                                ExecutionKernelCode::ContainedTaskPostAdmissionOcrLimitExceeded
                                    .code(),
                            )
                        })?;
                    let value =
                        normalize_post_admission_ocr(&block.text, declaration.normalization);
                    if value.len() > max_string_bytes {
                        return Err(ContainedTaskError::new(
                            ExecutionKernelCode::ContainedTaskPostAdmissionOcrLimitExceeded.code(),
                        ));
                    }
                    if value.is_empty() {
                        discarded_empty_items =
                            discarded_empty_items.checked_add(1).ok_or_else(|| {
                                ContainedTaskError::new(
                                    ExecutionKernelCode::ContainedTaskPostAdmissionOcrLimitExceeded
                                        .code(),
                                )
                            })?;
                        if prepared.truth_schema_v2 {
                            retry_required = true;
                            mapping_evidence.push(PostAdmissionOcrMappingEvidence {
                                frame_index,
                                retry_index,
                                target_id: evaluated.target_id.clone(),
                                raw_text: block.text.clone(),
                                normalized_text: value,
                                canonical: None,
                                confidence: block.confidence,
                                candidate_count: 0,
                                candidates: Vec::new(),
                                disposition: unresolved_mapping_disposition(retry_index, 0),
                            });
                        }
                        continue;
                    }
                    if !prepared.truth_schema_v2 {
                        attempt_values.push((value, block.confidence));
                        continue;
                    }
                    let (canonical, disposition, candidate_count, candidates) =
                        if prepared.truth.binary_search(&value).is_ok() {
                            (
                                Some(value.clone()),
                                PostAdmissionOcrMappingDisposition::CanonicalExact,
                                0,
                                Vec::new(),
                            )
                        } else if let Some(canonical) = prepared.aliases.get(&value) {
                            (
                                Some(canonical.clone()),
                                PostAdmissionOcrMappingDisposition::AliasExact,
                                0,
                                Vec::new(),
                            )
                        } else {
                            let tolerant = tolerant_post_admission_ocr_candidates(
                                &value,
                                prepared,
                                &mut tolerant_candidate_checks,
                                &mut tolerant_scalar_comparisons,
                            )?;
                            if let Some(canonical) = tolerant.unique.clone() {
                                (
                                    Some(canonical),
                                    PostAdmissionOcrMappingDisposition::TolerantUnique,
                                    tolerant.count,
                                    tolerant.witnesses,
                                )
                            } else {
                                retry_required = true;
                                (
                                    None,
                                    unresolved_mapping_disposition(retry_index, tolerant.count),
                                    tolerant.count,
                                    tolerant.witnesses,
                                )
                            }
                        };
                    mapping_evidence.push(PostAdmissionOcrMappingEvidence {
                        frame_index,
                        retry_index,
                        target_id: evaluated.target_id.clone(),
                        raw_text: block.text.clone(),
                        normalized_text: value,
                        canonical: canonical.clone(),
                        confidence: block.confidence,
                        candidate_count,
                        candidates,
                        disposition,
                    });
                    if let Some(canonical) = canonical {
                        attempt_values.push((canonical, block.confidence));
                    }
                }
                let retry_exhausted = retry_index == max_retry_index;
                if !retry_required || retry_exhausted {
                    if !retry_required {
                        for (aggregate_key, confidence) in attempt_values {
                            let aggregate = values.entry(aggregate_key).or_default();
                            aggregate.occurrences =
                                aggregate.occurrences.checked_add(1).ok_or_else(|| {
                                    ContainedTaskError::new(
                                        ExecutionKernelCode::ContainedTaskPostAdmissionOcrLimitExceeded.code(),
                                    )
                                })?;
                            aggregate.confidences.push(confidence);
                        }
                    }
                    accepted_observation = Some(evaluated);
                    break;
                }
            }
            let evaluated = accepted_observation.ok_or_else(|| {
                ContainedTaskError::new(
                    ExecutionKernelCode::ContainedTaskPostAdmissionOcrEvidenceMismatch.code(),
                )
            })?;
            regions.insert(
                evaluated.target_id.clone(),
                ocr_region_device::device_ocr_region(map, &evaluated.region),
            );
            target_observations.push(PostAdmissionOcrTargetObservation {
                target_id: evaluated.target_id,
                text: evaluated.text,
                confidence: evaluated.confidence,
                blocks: evaluated.blocks,
                execution: evaluated.execution,
            });
        }
        let new_total_bytes = self
            .total_observed_utf8_bytes
            .checked_add(added_bytes)
            .ok_or_else(|| {
                ContainedTaskError::new(
                    ExecutionKernelCode::ContainedTaskPostAdmissionOcrLimitExceeded.code(),
                )
            })?;
        if new_total_bytes > declaration.limits.max_total_bytes {
            return Err(ContainedTaskError::new(
                ExecutionKernelCode::ContainedTaskPostAdmissionOcrLimitExceeded.code(),
            ));
        }
        let frames_collected = self.frames_collected.checked_add(1).ok_or_else(|| {
            ContainedTaskError::new(
                ExecutionKernelCode::ContainedTaskPostAdmissionOcrLimitExceeded.code(),
            )
        })?;
        self.invocation_ids = invocation_ids;
        self.stream_bindings = stream_bindings;
        self.values = values;
        self.mapping_evidence = mapping_evidence;
        self.tolerant_candidate_checks = tolerant_candidate_checks;
        self.tolerant_scalar_comparisons = tolerant_scalar_comparisons;
        self.discarded_empty_items = discarded_empty_items;
        self.frames_collected = frames_collected;
        self.items_collected = new_item_count;
        self.total_observed_utf8_bytes = new_total_bytes;
        let observation = if declaration.target_id.is_some() {
            let [observation] = target_observations.as_slice() else {
                return Err(ContainedTaskError::new(
                    ExecutionKernelCode::ContainedTaskPostAdmissionOcrEvidenceMismatch.code(),
                ));
            };
            PostAdmissionOcrObservation {
                regions,
                page_id: None,
                personal: None,
                target_id: Some(observation.target_id.clone()),
                text: Some(observation.text.clone()),
                confidence: Some(observation.confidence),
                blocks: Some(observation.blocks.clone()),
                execution: Some(observation.execution.clone()),
                targets: None,
            }
        } else {
            PostAdmissionOcrObservation {
                regions,
                page_id: None,
                personal: None,
                target_id: None,
                text: None,
                confidence: None,
                blocks: None,
                execution: None,
                targets: Some(target_observations),
            }
        };
        Ok(Some((frame_index, observation)))
    }

    fn observe_fields(
        &mut self,
        game: &str,
        context: &actingcommand_recognition_pack::SceneEvaluation<'_>,
        page_label: &str,
        map: &actingcommand_display_adapter::DisplayMap,
        observer: &mut OcrEvaluationObserver<'_>,
    ) -> Result<Option<(u32, PostAdmissionOcrObservation)>, ContainedTaskError> {
        let prepared = self
            .fields
            .ok_or_else(|| ContainedTaskError::new(ExecutionKernelCode::OcrFieldsMissing.code()))?;
        // Workflow #392 DA-2b-R: the region evidence the observation and the records keep.
        let device = |region: &actingcommand_contract::OcrRegionEvidence| {
            ocr_region_device::device_ocr_region(map, region)
        };
        let declaration = &prepared.declaration;
        if !declaration
            .page_ids
            .iter()
            .any(|p| crate::page_anchor_matches(game, page_label, p))
            || self.frames_collected >= declaration.limits.max_frames
        {
            return Ok(None);
        }
        let frame_index = self.frames_collected;
        let mut targets = Vec::new();
        let mut regions = BTreeMap::new();
        let mut records: Vec<OcrFieldRecord> = Vec::new();
        // Workflow #450 FL-1b: each field's observation confidence, which a field list reads;
        // kept only while the run reads a field list.
        let lists_read = self.field_lists.is_some();
        let mut confidences: BTreeMap<&str, Option<f32>> = BTreeMap::new();
        for field in &declaration.fields {
            let mut result = OcrFieldResult {
                field_id: field.id.clone(),
                target_id: field.target_id.clone(),
                raw_text: None,
                normalized_text: None,
                value: None,
                reason: OcrFieldReason::NotCollected,
                detail: None,
                region: None,
                extraction: None,
                redacted: false,
            };
            if self.field_failure.is_none() {
                if self.items_collected >= declaration.limits.max_items {
                    self.field_failure = Some(OcrFieldReason::LimitExceeded);
                    result.reason = OcrFieldReason::LimitExceeded;
                } else {
                    let evaluation = context.evaluate_ocr_observation(&field.target_id);
                    observer(&field.target_id, &evaluation)?;
                    match evaluation {
                        Ok(mut evaluated) => {
                            let region = device(&evaluated.region);
                            result.region = Some(region.clone());
                            regions.insert(field.target_id.clone(), region);
                            if lists_read {
                                confidences.insert(field.id.as_str(), evaluated.confidence);
                            }
                            if evaluated.target_id != field.target_id
                                || !self
                                    .invocation_ids
                                    .insert(evaluated.execution.invocation_id.clone())
                                || self.stream_bindings.get(&field.target_id).is_some_and(
                                    |binding| {
                                        !same_ocr_stream_binding(binding, &evaluated.execution)
                                    },
                                )
                            {
                                return Err(ContainedTaskError::new(
                                    ExecutionKernelCode::ContainedTaskPostAdmissionOcrEvidenceMismatch.code(),
                                ));
                            }
                            self.stream_bindings
                                .entry(field.target_id.clone())
                                .or_insert_with(|| evaluated.execution.clone());
                            self.items_collected += 1;
                            let remaining = declaration
                                .limits
                                .max_total_bytes
                                .saturating_sub(self.total_observed_utf8_bytes);
                            let text_limit = (declaration.limits.max_string_bytes as usize)
                                .min(remaining as usize);
                            let bytes = evaluated
                                .blocks
                                .iter()
                                .try_fold(evaluated.text.len(), |n, b| n.checked_add(b.text.len()));
                            let exceeds = evaluated.text.len() > text_limit
                                || evaluated.blocks.iter().any(|b| {
                                    b.text.len() > declaration.limits.max_string_bytes as usize
                                })
                                || bytes.is_none_or(|n| n as u64 > remaining);
                            if exceeds {
                                let mut end = evaluated.text.len().min(text_limit);
                                while !evaluated.text.is_char_boundary(end) {
                                    end -= 1;
                                }
                                evaluated.text.truncate(end);
                                evaluated.blocks.clear();
                                self.field_failure = Some(OcrFieldReason::LimitExceeded);
                                result.reason = OcrFieldReason::LimitExceeded;
                            }
                            self.total_observed_utf8_bytes += evaluated.text.len() as u64
                                + evaluated
                                    .blocks
                                    .iter()
                                    .map(|b| b.text.len() as u64)
                                    .sum::<u64>();
                            result.raw_text = Some(evaluated.text.clone());
                            if !exceeds {
                                let normalized = evaluated.text.trim().to_string();
                                let (mut value, mut reason) = parse_ocr_field(
                                    &field.value,
                                    &normalized,
                                    prepared.dictionaries.get(&field.id),
                                );
                                if reason == OcrFieldReason::UnknownEntry
                                    && let Some(rule) = &field.text_extraction
                                    && let Some(extraction) = rule.extract(&normalized)
                                        .map_err(ContainedTaskError::new)?
                                {
                                    (value, reason) = parse_ocr_field(
                                        &field.value,
                                        &extraction.extracted_text,
                                        prepared.dictionaries.get(&field.id),
                                    );
                                    result.extraction = Some(extraction);
                                }
                                // Workflow R-11 (OCR-CONF): a resolved value is accepted only
                                // when the observation meets its OCR target's declared minimum.
                                if reason == OcrFieldReason::Resolved {
                                    let minimum = ocr_target_minimum_confidence(
                                        context.evaluator(),
                                        &field.target_id,
                                    )?;
                                    if !evaluated
                                        .confidence
                                        .is_some_and(|confidence| confidence >= minimum)
                                    {
                                        value = None;
                                        reason = OcrFieldReason::LowConfidence;
                                    }
                                }
                                result.normalized_text = Some(normalized);
                                result.value = value;
                                result.reason = reason;
                            }
                            targets.push(PostAdmissionOcrTargetObservation {
                                target_id: evaluated.target_id,
                                text: evaluated.text,
                                confidence: evaluated.confidence,
                                blocks: evaluated.blocks,
                                execution: evaluated.execution,
                            });
                        }
                        Err(error) if error.code() == actingcommand_recognition_pack::RecognitionPackErrorCode::RegionUnresolved => {
                            result.reason = OcrFieldReason::RegionUnresolved;
                            let region = device(error.region().ok_or_else(|| ContainedTaskError::new(ExecutionKernelCode::ContainedTaskPostAdmissionOcrEvidenceMismatch.code()))?);
                            result.region = Some(region.clone());
                            regions.insert(field.target_id.clone(), region);
                        }
                        Err(error) => {
                            if let Some(region) = error.region() {
                                let region = device(region);
                                result.region = Some(region.clone());
                                regions.insert(field.target_id.clone(),region);
                            }
                            result.reason = OcrFieldReason::ProviderFailed;
                            let mut detail = error.to_string();
                            let limit = (declaration.limits.max_string_bytes as usize).min(
                                declaration
                                    .limits
                                    .max_total_bytes
                                    .saturating_sub(self.total_observed_utf8_bytes)
                                    as usize,
                            );
                            let mut end = detail.len().min(limit);
                            while !detail.is_char_boundary(end) {
                                end -= 1;
                            }
                            detail.truncate(end);
                            self.total_observed_utf8_bytes += detail.len() as u64;
                            result.detail = Some(detail);
                            self.field_failure = Some(OcrFieldReason::ProviderFailed);
                        }
                    }
                }
            }
            // Parse failures do not repeat OCR or omit the other fields of this frame.
            if let Some(record) = records.iter_mut().find(|r| r.group == field.group) {
                record.fields.push(result);
            } else {
                records.push(OcrFieldRecord {
                    frame_index,
                    page_id: page_label.to_string(),
                    group: field.group.clone(),
                    fields: vec![result],
                });
            }
        }
        for result in records.iter().flat_map(|r| &r.fields) {
            if declaration
                .fields
                .iter()
                .any(|f| f.id == result.field_id && f.required)
                && result.reason != OcrFieldReason::Resolved
            {
                self.field_failure.get_or_insert(result.reason);
            }
        }
        // Workflow #450 FL-1b: each field list keeps the frame's readings of its fields.
        if let Some(lists) = self.field_lists.as_mut() {
            lists.collect(frame_index, &records, &confidences);
        }
        self.frames_collected += 1;
        self.field_records.extend(records);
        Ok(Some((
            frame_index,
            PostAdmissionOcrObservation {
                regions,
                page_id: Some(page_label.to_string()),
                target_id: None,
                text: None,
                personal: Some(
                    declaration
                        .fields
                        .iter()
                        .any(|f| f.privacy == actingcommand_contract::OcrFieldPrivacy::Personal),
                ),
                confidence: None,
                blocks: None,
                execution: None,
                targets: Some(targets),
            },
        )))
    }

    fn fields_report(&self) -> Option<OcrFieldsReport> {
        self.fields.map(|prepared| OcrFieldsReport {
            schema_version: OCR_FIELDS_REPORT_SCHEMA.to_string(),
            declaration: prepared.declaration.clone(),
            frames_collected: self.frames_collected,
            items_collected: self.items_collected,
            total_observed_utf8_bytes: self.total_observed_utf8_bytes,
            records: self.field_records.clone(),
            failure: self.field_failure,
        })
    }

    /// The task failure of a failed field collection: `ocr_field_low_confidence` when the
    /// recorded failure is a field below its target's declared minimum confidence (Workflow
    /// R-11), `contained_task_ocr_fields_unresolved` for every other field failure.
    fn field_failure_error(&self) -> Option<ContainedTaskError> {
        self.field_failure.map(|reason| {
            ContainedTaskError::new(match reason {
                OcrFieldReason::LowConfidence => SharedCode::OcrFieldLowConfidence.code(),
                _ => SharedCode::ContainedTaskOcrFieldsUnresolved.code(),
            })
        })
    }

    fn finish(self) -> Result<Option<PostAdmissionOcrComparisonReport>, ContainedTaskError> {
        let Some(prepared) = self.prepared else {
            return Ok(None);
        };
        if self.frames_collected == 0 || self.stream_bindings.is_empty() {
            return Err(ContainedTaskError::new(
                ExecutionKernelCode::ContainedTaskPostAdmissionOcrObservationMissing.code(),
            ));
        }
        let observed_set = self.values.keys().cloned().collect::<BTreeSet<_>>();
        let truth_set = prepared.truth.iter().cloned().collect::<BTreeSet<_>>();
        let missed = truth_set
            .difference(&observed_set)
            .cloned()
            .collect::<Vec<_>>();
        let unexpected = observed_set
            .difference(&truth_set)
            .cloned()
            .collect::<Vec<_>>();
        let observed = self
            .values
            .iter()
            .map(|(value, aggregate)| PostAdmissionOcrObservedValue {
                value: value.clone(),
                occurrences: aggregate.occurrences,
                confidences: aggregate.confidences.clone(),
            })
            .collect::<Vec<_>>();
        let duplicates = self
            .values
            .iter()
            .filter(|(_, aggregate)| aggregate.occurrences > 1)
            .map(|(value, aggregate)| PostAdmissionOcrDuplicateEvidence {
                value: value.clone(),
                occurrences: aggregate.occurrences,
            })
            .collect::<Vec<_>>();
        Ok(Some(PostAdmissionOcrComparisonReport {
            schema_version: if prepared.truth_schema_v2 {
                POST_ADMISSION_OCR_COMPARISON_SCHEMA_V2
            } else {
                POST_ADMISSION_OCR_COMPARISON_SCHEMA_V1
            },
            target_id: prepared.declaration.target_id.clone(),
            target_ids: prepared.declaration.target_ids.clone(),
            truth_set_path: prepared.declaration.truth_set.path.clone(),
            normalization: prepared.declaration.normalization,
            comparison: prepared.declaration.comparison,
            outcome_key: prepared.declaration.outcome_key.clone(),
            frames_collected: self.frames_collected,
            items_collected: self.items_collected,
            discarded_empty_items: self.discarded_empty_items,
            total_observed_utf8_bytes: self.total_observed_utf8_bytes,
            exact_match: missed.is_empty() && unexpected.is_empty(),
            truth: prepared.truth.clone(),
            observed,
            classification_contract: prepared.truth_schema_v2.then_some(
                PostAdmissionOcrClassificationContract {
                    predicate: POST_ADMISSION_OCR_TOLERANT_PREDICATE,
                    max_substitutions: POST_ADMISSION_OCR_TOLERANT_MAX_SUBSTITUTIONS,
                    max_retry_index: POST_ADMISSION_OCR_MAX_RETRY_INDEX,
                    max_candidate_checks: MAX_POST_ADMISSION_OCR_TOLERANT_CANDIDATE_CHECKS,
                    candidate_checks: self.tolerant_candidate_checks,
                    max_scalar_comparisons: MAX_POST_ADMISSION_OCR_TOLERANT_SCALAR_COMPARISONS,
                    scalar_comparisons: self.tolerant_scalar_comparisons,
                    max_candidate_witnesses: MAX_POST_ADMISSION_OCR_CANDIDATE_WITNESSES,
                },
            ),
            mapping_evidence: prepared.truth_schema_v2.then_some(self.mapping_evidence),
            missed,
            unexpected,
            duplicates,
        }))
    }
}

/// The `minimum_confidence` the OCR target `target_id` declares (Workflow R-11). Admission bound
/// every field to exactly one OCR target, so a miss is a broken invariant.
fn ocr_target_minimum_confidence(
    evaluator: &RecognitionEvaluator,
    target_id: &str,
) -> Result<f32, ContainedTaskError> {
    match evaluator
        .pack()
        .targets
        .iter()
        .find(|target| recognition_target_id(target) == target_id)
    {
        Some(RecognitionTarget::Ocr(target)) => Ok(target.minimum_confidence),
        _ => Err(ContainedTaskError::new(
            ExecutionKernelCode::ContainedTaskPostAdmissionOcrTargetInvalid.code(),
        )),
    }
}

fn parse_ocr_field(
    value_type: &OcrFieldType,
    text: &str,
    dictionary: Option<&OcrFieldDictionary>,
) -> (Option<OcrFieldValue>, OcrFieldReason) {
    if text.is_empty() {
        return (None, OcrFieldReason::Empty);
    }
    match value_type {
        OcrFieldType::UnsignedInteger { min, max, format } => {
            match format.parse(text, *min, *max) {
                Ok(value) => (
                    Some(OcrFieldValue::UnsignedInteger(value)),
                    OcrFieldReason::Resolved,
                ),
                Err(reason) => (None, reason),
            }
        }
        OcrFieldType::DictionaryEntry { .. } => {
            let Some(dictionary) = dictionary else {
                return (None, OcrFieldReason::UnknownEntry);
            };
            let normalized = text.to_lowercase();
            let mut candidates = BTreeSet::new();
            for item in &dictionary.items {
                if item.trim().to_lowercase() == normalized {
                    candidates.insert(item.clone());
                }
            }
            for alias in dictionary.aliases.iter().flatten() {
                if alias.observed.trim().to_lowercase() == normalized {
                    candidates.insert(alias.canonical.clone());
                }
            }
            match candidates.len() {
                0 => (None, OcrFieldReason::UnknownEntry),
                1 => (
                    candidates
                        .into_iter()
                        .next()
                        .map(OcrFieldValue::DictionaryEntry),
                    OcrFieldReason::Resolved,
                ),
                _ => (None, OcrFieldReason::AmbiguousEntry),
            }
        }
    }
}

#[derive(Debug)]
struct PostAdmissionOcrTolerantCandidates {
    count: u32,
    witnesses: Vec<PostAdmissionOcrCandidateEvidence>,
    unique: Option<String>,
}

fn tolerant_post_admission_ocr_candidates(
    observed: &str,
    prepared: &PreparedPostAdmissionOcr,
    candidate_checks: &mut u64,
    scalar_comparisons: &mut u64,
) -> Result<PostAdmissionOcrTolerantCandidates, ContainedTaskError> {
    if prepared.truth.len() != prepared.truth_scalar_lengths.len() {
        return Err(ContainedTaskError::new(
            ExecutionKernelCode::ContainedTaskPostAdmissionOcrTruthInvalid.code(),
        ));
    }
    let observed_scalars = observed.chars().collect::<Vec<_>>();
    let mut count = 0_u32;
    let mut witnesses = Vec::with_capacity(MAX_POST_ADMISSION_OCR_CANDIDATE_WITNESSES);
    let mut unique = None;
    for (canonical, canonical_scalar_length) in prepared
        .truth
        .iter()
        .zip(prepared.truth_scalar_lengths.iter())
    {
        *candidate_checks = candidate_checks.checked_add(1).ok_or_else(|| {
            ContainedTaskError::new(
                ExecutionKernelCode::ContainedTaskPostAdmissionOcrCandidateWorkExceeded.code(),
            )
        })?;
        if *candidate_checks > MAX_POST_ADMISSION_OCR_TOLERANT_CANDIDATE_CHECKS {
            return Err(ContainedTaskError::new(
                ExecutionKernelCode::ContainedTaskPostAdmissionOcrCandidateWorkExceeded.code(),
            ));
        }
        if *canonical_scalar_length != observed_scalars.len() {
            continue;
        }
        let mut differing_scalars = 0_u8;
        for (observed_scalar, canonical_scalar) in observed_scalars.iter().zip(canonical.chars()) {
            *scalar_comparisons = scalar_comparisons.checked_add(1).ok_or_else(|| {
                ContainedTaskError::new(
                    ExecutionKernelCode::ContainedTaskPostAdmissionOcrCandidateWorkExceeded.code(),
                )
            })?;
            if *scalar_comparisons > MAX_POST_ADMISSION_OCR_TOLERANT_SCALAR_COMPARISONS {
                return Err(ContainedTaskError::new(
                    ExecutionKernelCode::ContainedTaskPostAdmissionOcrCandidateWorkExceeded.code(),
                ));
            }
            if *observed_scalar != canonical_scalar {
                differing_scalars = differing_scalars.saturating_add(1);
                if differing_scalars > POST_ADMISSION_OCR_TOLERANT_MAX_SUBSTITUTIONS {
                    break;
                }
            }
        }
        if differing_scalars != POST_ADMISSION_OCR_TOLERANT_MAX_SUBSTITUTIONS {
            continue;
        }
        count = count.checked_add(1).ok_or_else(|| {
            ContainedTaskError::new(
                ExecutionKernelCode::ContainedTaskPostAdmissionOcrCandidateWorkExceeded.code(),
            )
        })?;
        if count == 1 {
            unique = Some(canonical.clone());
        } else {
            unique = None;
        }
        if witnesses.len() < MAX_POST_ADMISSION_OCR_CANDIDATE_WITNESSES {
            witnesses.push(PostAdmissionOcrCandidateEvidence {
                canonical: canonical.clone(),
                differing_scalars,
            });
        }
    }
    Ok(PostAdmissionOcrTolerantCandidates {
        count,
        witnesses,
        unique,
    })
}

fn unresolved_mapping_disposition(
    retry_index: u32,
    candidate_count: u32,
) -> PostAdmissionOcrMappingDisposition {
    if retry_index == POST_ADMISSION_OCR_MAX_RETRY_INDEX {
        PostAdmissionOcrMappingDisposition::UnmatchedAfterRetry
    } else if candidate_count == 0 {
        PostAdmissionOcrMappingDisposition::RetryRequiredAbsent
    } else {
        PostAdmissionOcrMappingDisposition::RetryRequiredAmbiguous
    }
}

fn normalize_post_admission_ocr(
    value: &str,
    normalization: PostAdmissionOcrNormalization,
) -> String {
    match normalization {
        PostAdmissionOcrNormalization::TrimLowercaseV1 => value.trim().to_lowercase(),
    }
}

/// Workflow #360: a target's reads keep one provider binding for the run. Workflow #407 GPU-1 C
/// fix 1 (PR #1535): the binding is what stays the same for the target (the provider and its
/// device, the session, the runtime, the model and the execution flags). `fallback_observed` is
/// per call (under DirectML it says whether a role that ran in that read had a node on the CPU,
/// and a detection read that keeps no box runs only the detector), so it stays in each read's
/// evidence and is not compared here.
fn same_ocr_stream_binding(
    left: &OcrProviderExecutionEvidence,
    right: &OcrProviderExecutionEvidence,
) -> bool {
    left.session_id == right.session_id
        && left.session_generation == right.session_generation
        && left.requested_provider == right.requested_provider
        && left.resolved_provider == right.resolved_provider
        && left.requested_cuda_ordinal == right.requested_cuda_ordinal
        && left.requested_cuda_identity == right.requested_cuda_identity
        && left.resolved_cuda_ordinal == right.resolved_cuda_ordinal
        && left.resolved_cuda_identity == right.resolved_cuda_identity
        && left.provider_implementation == right.provider_implementation
        && left.provider_binary_sha256 == right.provider_binary_sha256
        && left.runtime_version == right.runtime_version
        && left.model_ref == right.model_ref
        && left.model_sha256 == right.model_sha256
        && left.cpu_ep_registered == right.cpu_ep_registered
        && left.cpu_fallback_disabled == right.cpu_fallback_disabled
        && left.fallback_forbidden == right.fallback_forbidden
        && left.complete == right.complete
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ContainedTaskTrace {
    PackageAdmitted {
        task_label: String,
        package_label: String,
    },
    RunStarted,
    /// Workflow #373 NAV-3b: the entry page set the run required and the one page of it the
    /// frame matched, `None` when it matched none.
    EntryRecognition {
        required_pages: Vec<String>,
        matched_page: Option<String>,
    },
    CaptureCompleted {
        width: u32,
        height: u32,
    },
    RecognitionCompleted {
        candidate_pages: Vec<String>,
        page_label: Option<String>,
        width: u32,
        height: u32,
        targets: Vec<RecognizedTarget>,
        /// #411 A44 (ledger revision 4, register §1.153 LR-8, §1.173): each candidate page's
        /// verdict, from the evaluations this recognition made; the host writes it into
        /// `task.recognition_completed` unchanged.
        candidate_scores: Box<RecognitionCandidateScores>,
    },
    RecognitionStarted {
        candidate_pages: Vec<String>,
        width: u32,
        height: u32,
    },
    /// Workflow #411 B1 (follow-up BT-B1-FIX, coordinator ruling 2026-10-22): the recognition
    /// started last ended without a result, its observation's sampling timeout having cut its
    /// evaluation short. `outcome` is that timeout (`recognition_sample_deadline_exceeded` with
    /// the observation's `attempts`, `timeout_ms` and `stage`); the runtime closes the
    /// recognition as failed, and the observation is then made again or the run ends with it.
    RecognitionAbandoned {
        outcome: Outcome,
    },
    StepStarted {
        step_index: u32,
        operation_label: String,
        from_page: String,
        phase: Option<TaskPhaseEvidence>,
    },
    /// Workflow #308: one select step attempt's decision, recorded once before any input and
    /// before any failure return (`contracts/selection-graph.md`, section Select step).
    SelectionEvaluated {
        step_index: u32,
        operation_label: String,
        selection: Box<actingcommand_contract::TaskSelectionRecord>,
        /// The attempt already ended the run with the runtime's own fatal capture error, which
        /// the interpreter returns unchanged whether or not this record is written: a runtime
        /// reports a failure to write it itself.
        run_ending: bool,
    },
    EffectIntent {
        step_index: u32,
        operation_label: String,
        action: InputAction,
        sampling: Option<InputSamplingEvidence>,
        guard: ContainedTaskGuardOutcome,
    },
    EffectCompleted {
        step_index: u32,
        operation_label: String,
    },
    /// #411 B16 part 1 (ledger revision 4, register §1.153 LR-7): the operation the page would
    /// dispatch as the run's step `step_index` reached its per-run cap after `count` dispatches
    /// of at most `limit_count`, and its keyed `on_max_runs` ends the run; `outcome` is
    /// `contained_task_operation_runs_capped`. A run records at most one, as
    /// `task.operation_capped`.
    OperationCapped {
        step_index: u32,
        operation_label: String,
        count: u32,
        limit_count: u32,
        outcome: Outcome,
    },
    StepFinished {
        step_index: u32,
        operation_label: String,
        page_label: String,
        phase: Option<TaskPhaseEvidence>,
    },
    StabilityBaseline {
        step_index: u32,
        operation_label: String,
        declaration: StabilityTerminationDeclaration,
    },
    StabilityComparison {
        step_index: u32,
        operation_label: String,
        declaration: StabilityTerminationDeclaration,
        result: StabilityComparisonResult,
        prior_consecutive_unchanged: u32,
        new_consecutive_unchanged: u32,
        terminal_reason: Option<StabilityTerminalReason>,
    },
    StabilityTerminal {
        step_index: u32,
        operation_label: String,
        reason: StabilityTerminalReason,
    },
    PostAdmissionOcrObservation {
        frame_index: u32,
        observation: PostAdmissionOcrObservation,
    },
    PostAdmissionOcrComparison {
        report: PostAdmissionOcrComparisonReport,
    },
    PostAdmissionOcrFields {
        report: OcrFieldsReport,
    },
    /// Workflow #384 D2-S2: the run reached a page it reads marks on, on the frame it captured
    /// last, and handed that frame to recognition; `captured_at` is the frame's device capture
    /// time. In memory only.
    ResourceReadingFrame {
        captured_at: SystemTime,
    },
    /// The readings of one handed-off frame, joined before `Finalizing` in hand-off order: the
    /// marks that held and those that gave no reading (model §3.5). In memory only;
    /// `captured_at` is that frame's device capture time. Workflow #390 READ-1: a mark that held
    /// and declares `capacity_fact_key` gives two readings, in mark order, its value then its
    /// capacity; a mark that gave no reading is one miss.
    ResourceReadings {
        captured_at: SystemTime,
        readings: Vec<ResourceReadingValue>,
        unresolved: Vec<ResourceReadingMiss>,
    },
    /// Workflow #384 D2-S3: the run confirmed the operation `operation_label`, which declares
    /// resource adjustments, on the frame its step arrived on (`captured_at`, that frame's device
    /// capture time), right after its `StepFinished`. An adjustment that reads its amount
    /// handed that frame to recognition. In memory only. Workflow #522 BOOK-RB: that is the frame
    /// captured last but where a mark of the page it arrived on declares an `agreement`, whose other
    /// frames were captured, and each told as a `ResourceReadingFrame`, since.
    ResourceAdjustmentConfirmed {
        captured_at: SystemTime,
        operation_label: String,
    },
    /// Workflow #522 BOOK-B2 (`contracts/resource-readings.md`, "Bookings"): the run confirmed the
    /// operation `operation_label`, which a booking of the task counts (`per.operation_id`), on
    /// the frame its step arrived on (`captured_at`, that frame's device capture time), right after
    /// its `StepFinished`, by the confirmation an adjustment reads
    /// (`ResourceAdjustmentConfirmed` says which frame that is). Nothing is handed to
    /// recognition and nothing is read; the host counts it for the run's book. In memory only.
    ResourceBookingConfirmed {
        captured_at: SystemTime,
        operation_label: String,
    },
    /// The adjustments of one confirmation, joined before `Finalizing` in confirmation order,
    /// after every handed-off frame's readings (D2 model §3.6). In memory only; `captured_at` is
    /// the confirmation frame's device capture time.
    ResourceAdjustments {
        captured_at: SystemTime,
        adjustments: Vec<ResourceAdjustmentResult>,
    },
    /// Workflow #428 S168-4: a `read_list` step's end check passed on the frame the run captured
    /// last; `captured_at` is that frame's device capture time. The list, when it holds, is
    /// observed on it. In memory only.
    ListReadingFrame {
        captured_at: SystemTime,
    },
    /// Workflow #428 S168-4: what one `read_list` step read, recorded once when its scan ended
    /// without a failure: the list whole (`Ok`), observed on the frame of its
    /// `ListReadingFrame` (`captured_at`), which the run publishes at its successful end; or its
    /// miss (`Err`) on the step's last viewport, the frame captured last (`captured_at`), which
    /// is the warning `contained_task_resource_reading_unresolved` at once. In memory only.
    ListReading {
        declaration: ListReadingDeclaration,
        captured_at: SystemTime,
        list: Result<ListReadingRows, ListReadingMiss>,
    },
    Finalizing {
        outcome: TaskOutcome,
    },
}

/// One resolved resource reading (Workflow #335 S5a). In memory only; never serialized.
/// Workflow #390 READ-1: `fact_key` is the key the reading writes, the mark's `fact_key`, or
/// for the capacity of a `current_capacity` mark its `capacity_fact_key`; such a mark gives
/// both readings from one evaluation, with one confidence.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResourceReadingValue {
    pub declaration: ResourceReadingDeclaration,
    pub fact_key: String,
    pub value: u64,
    pub confidence_milli: u16,
}

impl ResourceReadingValue {
    /// Workflow #506 S2, fix round 1 (ruling 5): the value and the expiry the fact record of this
    /// reading holds when it is observed at `observed_at_unix_ms`: for a completion-time mark
    /// (`timestamp_ms`, SCH-M CF-2) the capture time plus the countdown, in Unix ms, a
    /// `timestamp_ms` value; for any other the integer itself; valid for the mark's `valid_for_ms`
    /// after the capture. `None` for a value or a lifetime no fact record holds (an instant or an
    /// expiry beyond `u64`, an integer beyond `i64`). The one conversion of a reading into a fact:
    /// the runtime's record of it at the run's end and a loop round's entry for it both take it.
    pub fn fact_value(
        &self,
        observed_at_unix_ms: u64,
    ) -> Option<(actingcommand_contract::FactValue, u64)> {
        use actingcommand_contract::FactValue;
        let value = if self.declaration.value.is_timestamp() {
            FactValue::TimestampMs(observed_at_unix_ms.checked_add(self.value.checked_mul(1_000)?)?)
        } else {
            FactValue::Integer(i64::try_from(self.value).ok()?)
        };
        Some((
            value,
            observed_at_unix_ms.checked_add(self.declaration.valid_for_ms)?,
        ))
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum ContainedTaskGuardOutcome {
    TrustedCoordinate,
    Passed {
        page_label: String,
        target_id: String,
        target_kind: String,
    },
}

/// Which guard evaluation a runtime records (Workflow #378 A2-P; was a string reason). It is
/// not serialised: a runtime records its [`Self::phase`] and, for a guard target that was not
/// evaluated, the outcome of its [`Self::unexecuted_code`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ContainedTaskGuardEvaluation {
    /// One sample of a sampled target evaluation.
    CandidateSample,
    /// The operation's guard target was evaluated.
    Evaluated,
    /// The operation declares `unguarded_trusted_coordinate`, so no guard target is evaluated.
    TrustedCoordinate,
    /// The observed page is not the guard's page, so the guard target is not evaluated.
    PageMismatch,
    /// Workflow #390 EXEC-1: the target of a candidate operation's `when` was evaluated.
    When,
    /// Workflow #411 B1 (register §1.153 LR-6): one frame of a value test whose side declares
    /// an agreement was evaluated.
    AgreementSample,
    /// ACT-4 (Workflow #407, register §1.254): a target of an operation's `expect_after`
    /// (`target_present`, `target_gone`) was evaluated on a frame of its step.
    ExpectAfter,
    /// The owner's direction of 12-25 (0.12.186): the whole-screen OCR target a game root's
    /// `unknown_screen` names was evaluated by the host on a screen no page is recognised on. The
    /// kernel records none.
    UnknownScreen,
}

impl ContainedTaskGuardEvaluation {
    /// The diagnostic phase the evaluation is recorded under.
    pub const fn phase(self) -> &'static str {
        match self {
            Self::CandidateSample => "candidate_sample",
            Self::Evaluated | Self::TrustedCoordinate | Self::PageMismatch => "guard",
            Self::When => "when",
            Self::AgreementSample => actingcommand_contract::TASK_DIAGNOSTIC_PHASE_AGREEMENT_SAMPLE,
            Self::ExpectAfter => "expect_after",
            Self::UnknownScreen => "unknown_screen",
        }
    }

    /// Workflow #411 B1 (register §1.153 LR-6): how one sample of a sampled evaluation is
    /// recorded: a value test's evaluation on one frame of its agreement as an
    /// [`Self::AgreementSample`], every other sample (target consensus, candidate layouts) as a
    /// [`Self::CandidateSample`].
    pub fn of_sample(
        result: &actingcommand_recognition_pack::RecognitionPackResult<TargetEvaluation>,
    ) -> Self {
        match result {
            Ok(evaluation) if evaluation.kind == TargetKind::ValueTest => Self::AgreementSample,
            _ => Self::CandidateSample,
        }
    }

    /// Why the guard target was not evaluated: a code for the two evaluations that evaluate no
    /// target, `None` for those that evaluate one.
    pub const fn unexecuted_code(self) -> Option<Code> {
        match self {
            Self::CandidateSample
            | Self::Evaluated
            | Self::When
            | Self::AgreementSample
            | Self::ExpectAfter
            | Self::UnknownScreen => None,
            Self::TrustedCoordinate => Some(ExecutionKernelCode::ContainedTaskGuardSkipped.code()),
            Self::PageMismatch => Some(ExecutionKernelCode::ContainedTaskGuardPageMismatch.code()),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ContainedTaskRuntimeErrorClass {
    Nonfatal,
    Fatal,
    Unknown,
}

/// Whether a runtime boundary performed an `application` effect (slice #316-B3).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ApplicationEffectSupport {
    /// The assigned application was driven through the runtime's application lifecycle path.
    Performed,
    /// The runtime has no assigned application to drive.
    Unsupported,
}

/// Workflow #463 KP-1 (`contracts/linear-steps.md`, "Key steps"): the key a `linear_steps` key
/// step presses, the package's closed vocabulary of one word. The owner's ruling on board #463
/// names the back key; the coordinator's: no other key and no text.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum StepKey {
    /// `back`: the system back key.
    Back,
}

impl StepKey {
    /// Every key of the vocabulary.
    pub const ALL: [Self; 1] = [Self::Back];

    /// The word a package writes (`"key": {"key": "back"}`).
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Back => "back",
        }
    }

    /// The key of the input request that presses it: Android's key code in decimal digits, the
    /// form the Lab's `key back` sends (`KEYCODE_BACK`, 4) and MaaTouch's key command reads.
    /// Workflow #463, the key train: the device layer's vocabulary decides the spelling, made here
    /// from its one answer, the number [`actingcommand_device::DeviceKey::android_code`], so the
    /// key a step sends is one its `DeviceKey::named` takes.
    pub fn input_key(self) -> String {
        self.device_key().android_code().to_string()
    }

    /// Workflow #463, the key train: the device layer's key this key is
    /// ([`actingcommand_device::DeviceKey`]).
    pub const fn device_key(self) -> actingcommand_device::DeviceKey {
        match self {
            Self::Back => actingcommand_device::DeviceKey::Back,
        }
    }

    /// The key `word` names, when the vocabulary has it.
    pub fn from_word(word: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|key| key.as_str() == word)
    }

    /// The key `action` presses, when it presses one of the vocabulary's.
    pub fn of_action(action: &InputAction) -> Option<Self> {
        match action {
            InputAction::Key { key } => Self::ALL.into_iter().find(|step| step.input_key() == *key),
            _ => None,
        }
    }

    /// The input action that presses it.
    pub fn action(self) -> InputAction {
        InputAction::Key {
            key: self.input_key(),
        }
    }
}

/// Workflow #463 KP-1 (`contracts/linear-steps.md`, "Key steps"): whether the input of a run's
/// instance sends a key step's key, as the instance's backends declare it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeyInputSupport {
    /// The input sends the key, or nothing the runtime knows says that it does not.
    Supported,
    /// The instance's capability table says its input does not implement keys (`input.key`).
    Unsupported,
}

/// Workflow #373 NAV-6 (model M-373 v1.1 §6): what a runtime did with a frame that did not give
/// the running package what it awaited.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SharedInterruptVerdict {
    /// No shared interrupt page was handled: the package goes on as it would without them.
    NotHandled,
    /// A shared interrupt page was handled and the run resumes: the package looks at a fresh
    /// frame, its wait budget paused for the time the handling took.
    Handled,
}

/// Workflow #463 U1, fix round 2 (rule 3), and Workflow #463 INT-1, fix round 1: what a runtime's
/// shared interrupt pages say of a frame they only recognise, handling none
/// ([`ContainedTaskRuntime::shared_interrupt_shown`]): a linear step's closing decision asks it.
#[derive(Debug)]
pub enum SharedInterruptShown<E> {
    /// No shared interrupt page the running package does not declare itself is on the frame.
    NotShown,
    /// One or more are, none of them a page whose recognition alone ends the run: the decision's
    /// verdict is `interrupt_shown`.
    Shown,
    /// The one page on the frame is a page whose recognition alone ends the run, with nothing
    /// pressed and no layer run (Workflow #463 INT-1: an `end_run` entry that names no handler),
    /// and this is that end, the one an offer of the frame ends the run with: the decision carries
    /// it out as it is, never as a verdict and never as `check_failed`.
    Ended(ContainedTaskRunError<E>),
}

/// Workflow #373 NAV-6: the frame a shared interrupt check looks at, and the package whose
/// expectation it did not meet. A shared interrupt page that package declares itself (its page
/// id without the game prefix) is the package's own to handle (§6.1).
pub struct SharedInterruptFrame<'a> {
    pub scene: &'a Scene,
    pub game: &'a str,
    pub own_pages: &'a [&'a str],
    /// Since 0.12.186 (the coordinator's rulings of 12-25 on the unknown screen): the package
    /// itself, a run's or a layer's, whose every page a runtime may look for on the frame: a wait
    /// awaits a page or two, and the screen may show another page of the same package.
    pub package: &'a PreparedContainedTask,
    /// Since 0.12.186: the frame is a transition frame of the wait (its loading pages held under
    /// `execution.loading.mode` `on`), offered before the wait goes on over it.
    pub transition: bool,
}

/// Workflow #386 SR-1 (scheduling model v1.4.2 §2.1 item 4; performance model §5.6): what the
/// runtime hands the kernel at the start of each step, the `step_pacing()` seam. The kernel reads
/// no configuration.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub struct StepPacing {
    /// How often an observation whose sampling timed out is observed again, never repeating an
    /// input: the configured base (`scheduling.recognition.sample_timeout_retries`) plus the
    /// pacing curve's extra retries of the step's stage (#385 P-k, performance model v1.4.2 §5.4
    /// item 2; [`Self::with_extra_wait_rounds`]).
    pub sample_timeout_retries: u32,
    /// #385 P-k (performance model v1.4.2 §5.1–§5.3, §5.6): the step's pacing factor, in
    /// thousandths. It holds from the `step_pacing()` call that answered it until the next one:
    /// every wait of the kernel lasts its declared duration × factor / 1000, and every limit is
    /// compared on the run's budget clock, which runs 1000 / factor as fast as the runtime's
    /// clock. 1000 (the default) is the unpaced step; a factor below 1000 is never used, and the
    /// kernel ends the run with `contained_task_state_invalid`.
    pub factor_milli: u32,
    /// #385 P-k (performance model v1.4.2 §4.1, §5.4 item 1): the extra rounds of the step's
    /// stage. A wait of the step that has no input (a page wait, the confirmation after its
    /// input before the failure decision, an entry wait, an observation window, a `linear_steps`
    /// transition or arrival wait) and reached its limit without a declared failure or a
    /// terminal page having ended it starts one more full round, captures only, at most this
    /// many times; no input, attempt or clicking retry is ever added. 0 (the default) adds none.
    pub extra_wait_rounds: u32,
    /// #385 P-k (performance model v1.4.2 §5.2): the pause between a step's recognition and its
    /// effect intent, as the runtime gives it (the configured base × (factor − 1000) / 1000); the
    /// kernel waits exactly this long, on the budget clock like any wait, and recognizes nothing
    /// again after it. Zero (the default) is no pause.
    pub pre_input_wait: Duration,
    /// PERF-B1 (Workflow #407 B1): the `execution.capture` keys in effect for the step
    /// ([`Self::with_capture_cadence`]); [`CaptureCadence::UNCONFIGURED`] by default.
    pub capture_cadence: CaptureCadence,
    /// ACT-1 (Workflow #407, register §1.250): the step reads frames after its input instead of
    /// waiting its `post_delay_ms` blind, where nothing keeps it from it ([`SettledPath`]); `None`
    /// (the default) is the order before the path.
    pub settled_path: Option<SettledPath>,
    /// LOAD-3 (Workflow #407, register §1.260): `execution.loading.mode` in effect for the step's
    /// instance; [`LoadingMode::Off`] (the default) evaluates no loading page.
    pub loading: LoadingMode,
    /// SCAN-MEASURED (`contracts/business-identity-consensus.md`, the select step's budget):
    /// `execution.scan.measured_margin_milli` in effect, in thousandths. A select's scan checks
    /// each viewport it reads after its first against the longest projection it has measured
    /// times this margin, where that is less than the layout's declared worst need
    /// ([`Self::with_scan_margin_milli`]). `None` (the default, a runtime without the
    /// configuration) checks every viewport against the declared worst need, as before.
    pub scan_margin_milli: Option<u32>,
}

impl Default for StepPacing {
    /// No observe-only retry, factor 1000, no extra round, no pre-input wait and the unconfigured
    /// capture cadence.
    fn default() -> Self {
        Self::new(0)
    }
}

impl StepPacing {
    /// `sample_timeout_retries` observe-only retries at the factor 1000, without an extra round
    /// or a pre-input wait, at the unconfigured capture cadence.
    pub const fn new(sample_timeout_retries: u32) -> Self {
        Self {
            sample_timeout_retries,
            factor_milli: actingcommand_contract::MIN_PACING_FACTOR_MILLI,
            extra_wait_rounds: 0,
            pre_input_wait: Duration::ZERO,
            capture_cadence: CaptureCadence::UNCONFIGURED,
            settled_path: None,
            loading: LoadingMode::Off,
            scan_margin_milli: None,
        }
    }

    /// LOAD-3: the same pacing under the loading mode `loading`.
    pub const fn with_loading(self, loading: LoadingMode) -> Self {
        Self { loading, ..self }
    }

    /// SCAN-MEASURED: the same pacing with the scan margin `margin_milli`, in thousandths.
    pub const fn with_scan_margin_milli(self, margin_milli: u32) -> Self {
        Self {
            scan_margin_milli: Some(margin_milli),
            ..self
        }
    }

    /// ACT-1: the same pacing with the settled path `settled_path`.
    pub const fn with_settled_path(self, settled_path: Option<SettledPath>) -> Self {
        Self {
            settled_path,
            ..self
        }
    }

    /// PERF-B1: the same pacing with the capture cadence `capture_cadence`.
    pub const fn with_capture_cadence(self, capture_cadence: CaptureCadence) -> Self {
        Self {
            capture_cadence,
            ..self
        }
    }

    /// #385 P-k: the same pacing at the factor `factor_milli`, in thousandths.
    pub const fn with_factor_milli(self, factor_milli: u32) -> Self {
        Self {
            factor_milli,
            ..self
        }
    }

    /// #385 P-k (performance model v1.4.2 §5.4): the same pacing with the stage's
    /// `extra_wait_rounds` extra wait rounds; the observe-only retries grow by as many (§5.4
    /// item 2): `sample_timeout_retries` becomes the base [`Self::new`] took plus
    /// `extra_wait_rounds`.
    pub const fn with_extra_wait_rounds(self, extra_wait_rounds: u32) -> Self {
        let base = self
            .sample_timeout_retries
            .saturating_sub(self.extra_wait_rounds);
        Self {
            sample_timeout_retries: base.saturating_add(extra_wait_rounds),
            extra_wait_rounds,
            ..self
        }
    }

    /// #385 P-k (performance model v1.4.2 §5.2): the same pacing with the pre-input wait
    /// `pre_input_wait`.
    pub const fn with_pre_input_wait(self, pre_input_wait: Duration) -> Self {
        Self {
            pre_input_wait,
            ..self
        }
    }

    /// The same pacing without extra wait rounds and with the same observe-only retries: the
    /// waits of a clicking retry (a failure decision's confirmation, a `linear_steps` retry
    /// decision) take no extra round, so that a round never leads to another input.
    const fn without_extra_wait_rounds(self) -> Self {
        Self {
            extra_wait_rounds: 0,
            ..self
        }
    }
}

/// Workflow #406 T12 (`contracts/resource-declarations.md`, "Touch sampling"; plan Q13): the
/// touch keys in effect for one step, the `touch.sampling` keys of the Runtime's configuration,
/// handed by the runtime ([`ContainedTaskRuntime::touch_sampling`]). The kernel reads no
/// configuration.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TouchSampling {
    /// The spread of a centre-hotspot draw, in thousandths of the box's width and of its height.
    pub sigma_ratio_milli: u32,
    /// How often a draw outside the box is drawn again before the box's centre is taken.
    pub max_redraws: u32,
    /// How many candidates a single-region press draws; 1 draws one point and asks no choice.
    pub candidate_count: u32,
}

/// Runtime boundary used by the semantic engine for device effects and durable facts.
pub trait ContainedTaskRuntime {
    type Error;

    /// Copies the run owner's logical-step count, including a dispatched step that fails.
    /// This is a same-run snapshot, not a count of inputs or successful confirmations.
    fn update_run_progress(&mut self, _executed_steps: u32) {}

    /// Supplies the kernel's existing budget only for observation; it changes no execution limit.
    fn observe_task_timing(&mut self, _context: ContainedTaskTimingContext) {}

    fn task_boundary_identity(
        &self,
        _boundary: actingcommand_contract::TaskTimingBoundary,
    ) -> ContainedTaskBoundaryIdentity {
        ContainedTaskBoundaryIdentity::default()
    }

    fn observe_task_boundary(&mut self, _timing: ContainedTaskBoundaryTiming) {}

    /// Classification comes from the error owner. Unknown errors forbid further reporting.
    fn classify_error(_error: &Self::Error) -> ContainedTaskRuntimeErrorClass {
        ContainedTaskRuntimeErrorClass::Unknown
    }

    /// Workflow #479 IOS-BLACK (since 0.12.135; `contracts/device-binding.md`, "The black
    /// picture"): whether `error`, a failed [`Self::capture`], is a capture that saw no picture
    /// this time: its backend refused the picture it took as no frame (an all-black picture),
    /// nothing of it is unconfirmed and its session is kept. A wait for a page counts such a
    /// capture, when the runtime also classifies it as nonfatal and it is its observation's first
    /// (fix round 1, ruling 6), as a frame on which no awaited page passed and goes on in its own
    /// window; every other capture failure, and every capture outside such a wait, ends the run as
    /// before. A runtime whose captures never answer so
    /// (offline simulation, fixtures) answers `false`.
    fn capture_saw_no_picture(_error: &Self::Error) -> bool {
        false
    }

    /// A transient calibration miss on a capture. Only a launch or restart arrival wait
    /// may take it as an unconfirmed frame, within that wait's own deadline.
    fn capture_uncalibrated(_error: &Self::Error) -> bool {
        false
    }

    fn capture(&mut self) -> Result<ObservedFrame, Self::Error>;

    /// Workflow #392 DA-2a (model 392 v1.2 §4.1, §12.1 row DA-2a): the display declaration of the
    /// run's game (`display-layout.json`), read once in the run's preparation and fixed for the
    /// whole run. Every frame of the run, its layers' frames included, passes the display
    /// adapter's frame gate under it. A runtime without a standard-pack root answers `None`; only
    /// the identity and a pure scale then map.
    fn display_layout(&self) -> Option<&StandardPackDisplayLayout> {
        None
    }

    /// Workflow #392 DA-2b-C1 fix round 1 (`contracts/display-adapter.md` section 11): the safe
    /// area's insets the frame gate reads, under [`Self::display_layout`], for a frame whose
    /// producer recorded no geometry (a frame read back from its picture). A Lab operation's
    /// runtime answers the insets a run's frames of its instance take (an emulator that declares no
    /// device model: 0). `None` by default: such a frame has none, and a declaration that measures
    /// on the safe area refuses it (`safe_area_unavailable`).
    fn read_back_safe_insets(&self) -> Option<actingcommand_contract::CaptureInsets> {
        None
    }

    fn committed_input_frame(
        &mut self,
        _reference: actingcommand_contract::InputFrameReference,
    ) -> Result<Option<InputFrameContext>, Self::Error> {
        Ok(None)
    }

    fn action_seed(
        &mut self,
        _step_index: u32,
        _operation_label: &str,
    ) -> Result<Option<u64>, Self::Error> {
        Ok(None)
    }

    /// Workflow #406 T12 (plan Q13, Q14): the touch keys in effect for the step whose box points
    /// the kernel draws now (`touch.sampling.*`), asked at each step as [`Self::step_pacing`]
    /// is. A runtime without the touch configuration answers `None`, and the kernel draws every
    /// seeded box point uniformly, as before (`xorshift64_uniform_rect_v1`).
    fn touch_sampling(&mut self) -> Result<Option<TouchSampling>, Self::Error> {
        Ok(None)
    }

    /// Workflow #406 T12 (plan Q15, Q16): the candidate a single-region press in the box
    /// `region` lands on, among its `candidates` (at least two, in draw order): the runtime's
    /// landing history chooses by [`least_recent_candidate`] and records the chosen point as the
    /// box's newest use. The answer is the chosen index. A runtime without a landing history
    /// answers the first candidate.
    fn choose_touch_candidate(
        &mut self,
        _region: &InputSamplingRegion,
        _candidates: &[(i32, i32)],
    ) -> Result<usize, Self::Error> {
        Ok(0)
    }

    fn input(
        &mut self,
        action: InputAction,
        frame: Option<InputFrameContext>,
    ) -> Result<(), Self::Error>;

    /// STORE-FG-1 (design-store-fg §2.7): asked once, before any capture or input, at the start
    /// of the own run of a package that declares `store_update` (never for a layer, a recovery
    /// entry or a declared operation's run): whether this run may tap in the store application
    /// `store_application_id`. A refusal ends the run with the runtime's error. A runtime without
    /// a list of allowed stores (offline simulation, fixtures) admits every store. Since 0.12.185
    /// a declared store step's tap is an input as any other ([`Self::input`]).
    fn admit_store_foreground(&mut self, _store_application_id: &str) -> Result<(), Self::Error> {
        Ok(())
    }

    /// Slice #316-B3: launches, restarts or stops the application the instance is assigned,
    /// through the runtime's own application lifecycle path. A runtime without that surface
    /// (fixtures, offline runs, recovery entries) reports `Unsupported` and the interpreter
    /// fails the task with `application_effect_requires_assigned_application`.
    fn supports_application_effect(&self) -> bool {
        false
    }

    fn control_application(
        &mut self,
        _action: ApplicationLifecycleAction,
    ) -> Result<ApplicationEffectSupport, Self::Error> {
        Ok(ApplicationEffectSupport::Unsupported)
    }

    /// Workflow #463 KP-1 (`contracts/linear-steps.md`, "Key steps"): whether this runtime's
    /// instance sends `key`, asked once by a run of a package with a key step, after `RunStarted`
    /// and before any capture, input or effect intent; `Unsupported` refuses the run there. The
    /// host answers from the capability table the instance's backends declare (`input.key`); a
    /// runtime without one (offline simulation, fixtures) answers `Supported`.
    fn key_input_support(&mut self, _key: StepKey) -> Result<KeyInputSupport, Self::Error> {
        Ok(KeyInputSupport::Supported)
    }

    /// Workflow #501 S3 (`contracts/linear-steps.md`, "External steps", K4): whether this
    /// runtime's configuration names the external runner `runner`, asked once for each runner a
    /// package's external steps name, in path order, after `RunStarted` and before any capture,
    /// input or effect intent; `Unknown` refuses the run there (`external_runner_unknown`), as an
    /// instance without an assigned application refuses an application step. A runtime without
    /// external runners (the offline simulation, fixtures) names none.
    fn external_runner_support(
        &mut self,
        _runner: &str,
    ) -> Result<ExternalRunnerSupport, Self::Error> {
        Ok(ExternalRunnerSupport::Unknown)
    }

    /// Workflow #501 S3 (`contracts/linear-steps.md`, "External steps"): runs an external step's
    /// one process on this runtime's instance, lent to it for that time, and answers how it ended,
    /// as [`Self::control_application`] performs an application step: the runtime fills the
    /// request's placeholders, checks that the assigned application is in front, starts the
    /// process and ends it, and every process it started, at the request's `max` or at the run's
    /// own stop (an error of the runtime then, by the run's stop path). The kernel only orders the
    /// step. A runtime without that surface answers `Unsupported`.
    fn run_external(
        &mut self,
        _request: &ExternalStepRequest,
    ) -> Result<ExternalStepAnswer, Self::Error> {
        Ok(ExternalStepAnswer::Unsupported)
    }

    /// Workflow #308: the instance fact snapshot and the evaluation instant of one select step.
    /// A runtime without them reports `Unavailable`, and the interpreter fails the step with
    /// `selection_state_unavailable` before any input.
    fn selection_state(
        &mut self,
        _request: SelectionStateRequest,
    ) -> Result<SelectionState, Self::Error> {
        Ok(SelectionState::Unavailable)
    }

    /// Transports the already computed results; implementations must not evaluate them again.
    fn record_page_evaluations(
        &mut self,
        _phase: &'static str,
        _results: &PageBatchResult,
        _timing: Option<ContainedTaskEvaluationTiming>,
    ) -> Result<(), Self::Error> {
        Ok(())
    }

    fn record_guard_evaluation(
        &mut self,
        _target_id: Option<&str>,
        _result: Option<&actingcommand_recognition_pack::RecognitionPackResult<TargetEvaluation>>,
        _evaluation: ContainedTaskGuardEvaluation,
    ) -> Result<(), Self::Error> {
        Ok(())
    }

    /// LOAD-3 (Workflow #407, register §1.260): a record of a wait's loading pages under
    /// `execution.loading.mode` `shadow` or `on`: one frame's evaluation of them (the phase
    /// `loading`, on the frame just captured, with its time), or a transition (`entered`, `left`,
    /// `limit_reached`) on that frame. A runtime writes them to the run's diagnostics; the frame's
    /// page recognition is not changed by them. The default records nothing.
    fn record_loading(&mut self, _record: LoadingRecord<'_>) -> Result<(), Self::Error> {
        Ok(())
    }

    /// Workflow #386 SR-1 (scheduling model §2.2): whether this runtime takes the multi-frame
    /// samples of target consensus and candidate layouts. A runtime that does not (offline
    /// simulation, fixtures) keeps single-frame waits and refuses sampled execution with
    /// `recognition_sampling_runtime_unsupported` / `candidate_sampling_runtime_unsupported`.
    fn sampling_supported(&self) -> bool {
        false
    }

    /// The production cancellation checkpoint between samples and waits: an error when the run
    /// was cancelled (its deadline, the client, an operator pause), under the runtime's own
    /// code. Workflow #386 SR-1: it no longer says whether sampling may go on
    /// ([`Self::sampling_supported`] does), so a lost permission cannot be written at all.
    fn candidate_sampling_checkpoint(&mut self) -> Result<(), Self::Error> {
        Ok(())
    }

    /// Workflow #386 SR-1 (scheduling model §2.1 item 4): the pacing of the step that starts
    /// now. A runtime without the scheduling configuration gives no observe-only retry and the
    /// factor 1000. #385 P-k: the answer holds until the next call (one factor per step).
    fn step_pacing(&mut self) -> Result<StepPacing, Self::Error> {
        Ok(StepPacing::default())
    }

    /// #385 P-k (performance model v1.4.2 §5.4 item 1; register P5 `extra_wait_rounds`): a wait
    /// reached its limit and started one more round ([`StepPacing::extra_wait_rounds`]), captures
    /// only. A runtime counts it for the step in progress; the default does nothing.
    fn observe_extra_wait_round(&mut self) {}

    /// ACT-2 (Workflow #407, register §1.250): the gap of the step that decides its input now,
    /// `execution.action_gap`'s `fixed` or `random`, asked once per step and only by a step that
    /// sends an input. The kernel waits it as it is, then decides on a frame taken after it. Zero
    /// (the default) waits nothing and takes no frame.
    fn step_action_gap(&mut self) -> Result<Duration, Self::Error> {
        Ok(Duration::ZERO)
    }

    /// ACT-1 (Workflow #407, register §1.250): whether `operation_label` of `package_id` failed on
    /// the settled path and is still held on its `post_delay_ms` ([`SettledHolds`]). A runtime
    /// that hands no settled path is never asked.
    fn settled_path_held(
        &mut self,
        _package_id: &str,
        _operation_label: &str,
    ) -> Result<bool, Self::Error> {
        Ok(false)
    }

    /// ACT-1: a step of `operation_label` of `package_id` failed while the settled path was
    /// handed: its confirmation failed, or the next step refused the frame it arrived on. The run's
    /// later steps keep their `post_delay_ms`; the runtime holds the operation and records it.
    fn settled_path_fell_back(
        &mut self,
        _package_id: &str,
        _operation_label: &str,
    ) -> Result<(), Self::Error> {
        Ok(())
    }

    /// Test plan E-3 (EXEC-I3, test plan §3.10): the monotonic instant every timer of the
    /// contained-task kernel reads: task and step deadlines, waits, observation windows and the
    /// spans of its timing boundaries. The default reads the process's monotonic clock, as the
    /// kernel did before the seam; a runtime with a clock of its own answers from that clock, so
    /// one run never compares instants of two clocks.
    ///
    /// #385 P-k (performance model v1.4.2 §5.3): this is the run's wall clock. The kernel
    /// compares every limit on its budget clock, derived from these readings and the factor of
    /// each step ([`StepPacing::factor_milli`]); the readings themselves stay the evidence of
    /// timing boundaries and observations. While every factor is 1000 the two clocks are one.
    fn monotonic_now(&mut self) -> Instant {
        Instant::now()
    }

    /// Test plan E-3 (EXEC-I3): every wait of the contained-task kernel (capture intervals,
    /// post-input and retry delays, sampling intervals). The default sleeps the thread for
    /// `duration`; a runtime with a clock of its own waits on that clock.
    ///
    /// #385 P-k (performance model v1.4.2 §5.1–§5.2): `duration` is the wall time of the wait,
    /// the declared one already multiplied by the step's factor / 1000.
    fn pause(&mut self, duration: Duration) {
        thread::sleep(duration);
    }

    /// Workflow #386 SR-1 (scheduling model §2.1 items 2–3): the monotonic instant an
    /// observation's window is opened at and its sampling deadline is compared with. By default
    /// it is [`Self::monotonic_now`] (test plan E-3); a test runtime may script it alone.
    /// #385 P-k: like [`Self::monotonic_now`], a wall reading the kernel takes onto its budget
    /// clock before it compares a limit.
    fn observation_now(&mut self) -> Instant {
        self.monotonic_now()
    }

    fn record_candidate_evaluation(
        &mut self,
        target_id: &str,
        result: &actingcommand_recognition_pack::RecognitionPackResult<TargetEvaluation>,
        _timing: ContainedTaskEvaluationTiming,
    ) -> Result<(), Self::Error> {
        // Workflow #411 B1: a value test's agreement frame is an `agreement_sample`.
        self.record_guard_evaluation(
            Some(target_id),
            Some(result),
            ContainedTaskGuardEvaluation::of_sample(result),
        )
    }

    /// Workflow #503 LIST-B (`contracts/business-identity-consensus.md`, "A layout's pool"): the
    /// template evaluations of the picture pool of the layout feature `feature` on one projection,
    /// in aggregate: their time together, one evaluation of the run's timing. No row is written
    /// for the templates that were evaluated (a failed one comes through
    /// [`Self::record_candidate_evaluation`]). The default records nothing: a runtime without the
    /// run's timing has nothing to add it to.
    fn record_candidate_pool(
        &mut self,
        _feature: &str,
        _timing: ContainedTaskEvaluationTiming,
    ) -> Result<(), Self::Error> {
        Ok(())
    }

    /// Since 0.12.206 (`contracts/candidate-projection.md`, "Generation"): how many anchor matches
    /// the layout's `instance_suppress_iou_milli` left out of the frame the single-frame select
    /// step `step_index` decided on, 0 among them, right after that decision's record, which has no
    /// place for it; never for a layout that does not declare the member. Only a replay of saved
    /// frames keeps it, beside the step's record in its answer; the default keeps nothing, and the
    /// host's ledger and diagnostics hold no such count.
    fn record_suppressed_instances(
        &mut self,
        _step_index: u32,
        _suppressed: usize,
    ) -> Result<(), Self::Error> {
        Ok(())
    }

    /// ACT-4 (Workflow #407, register §1.254): one evaluation of a target an operation's
    /// `expect_after` lists, on the frame it judges and with the time it took: the decision frame
    /// of the step's input before any frame after it is taken, or a frame right after its capture.
    /// A runtime records it as a guard evaluation of the phase `expect_after` on that frame, and
    /// its time as one of the frame's evaluations; the default records the evaluation only.
    fn record_expected_target(
        &mut self,
        target_id: &str,
        result: &actingcommand_recognition_pack::RecognitionPackResult<TargetEvaluation>,
        _timing: ContainedTaskEvaluationTiming,
    ) -> Result<(), Self::Error> {
        self.record_guard_evaluation(
            Some(target_id),
            Some(result),
            ContainedTaskGuardEvaluation::ExpectAfter,
        )
    }

    fn record_ocr_evaluation(
        &mut self,
        _target_id: &str,
        _result: &actingcommand_recognition_pack::RecognitionPackResult<
            actingcommand_recognition_pack::OcrObservationEvaluation,
        >,
    ) -> Result<(), Self::Error> {
        Ok(())
    }

    /// Workflow #384 D2-S2 (model §3.5): how long a successful run waits before `Finalizing`
    /// for the readings of the frames it handed to recognition
    /// (`scheduling.fact_refresh.recognition_join_timeout_ms`). A runtime without the
    /// configuration answers `None` and waits until each recognition returns.
    fn reading_join_timeout(&mut self) -> Result<Option<Duration>, Self::Error> {
        Ok(None)
    }

    /// Workflow #384 D2-S2: one reading mark's OCR evaluation, recorded at the join, on the frame
    /// handed to recognition at `captured_at`. A runtime that keeps the run's frames records it
    /// against that frame.
    fn record_reading_evaluation(
        &mut self,
        _captured_at: SystemTime,
        target_id: &str,
        result: &actingcommand_recognition_pack::RecognitionPackResult<
            actingcommand_recognition_pack::OcrObservationEvaluation,
        >,
    ) -> Result<(), Self::Error> {
        self.record_ocr_evaluation(target_id, result)
    }

    /// Workflow #506 S5 (`contracts/resource-readings.md`, "A check that stands for the number"):
    /// one evaluation of a check of a reading mark's `when_seen`, recorded at the join, on the
    /// frame handed to recognition at `captured_at`, before the mark's text's evaluation when the
    /// mark read its text. A runtime that keeps the run's frames records it against that frame; a
    /// package without the member records none.
    fn record_reading_check(
        &mut self,
        _captured_at: SystemTime,
        _target_id: &str,
        _result: &actingcommand_recognition_pack::RecognitionPackResult<TargetEvaluation>,
    ) -> Result<(), Self::Error> {
        Ok(())
    }

    /// Workflow #384 D2-S3: one adjustment amount's OCR evaluation, recorded at the join, on the
    /// frame its operation was confirmed on at `captured_at`. A runtime that keeps the run's
    /// frames records it against that frame.
    fn record_adjustment_evaluation(
        &mut self,
        _captured_at: SystemTime,
        target_id: &str,
        result: &actingcommand_recognition_pack::RecognitionPackResult<
            actingcommand_recognition_pack::OcrObservationEvaluation,
        >,
    ) -> Result<(), Self::Error> {
        self.record_ocr_evaluation(target_id, result)
    }

    fn record(&mut self, trace: ContainedTaskTrace) -> Result<(), Self::Error>;

    /// Workflow #373 NAV-6 (model M-373 v1.1 §6.1): `frame` did not give the running package
    /// what it awaited (its entry's verdict, a page-graph frame no page of the package matched,
    /// a frame of a wait for a step's, a transition's or an `expect_after` page). A runtime with
    /// shared interrupt pages evaluates them on the frame and, when exactly one matched, handles
    /// it; a failure of the handling ends the run with its own code. A runtime without them
    /// answers `NotHandled` and does nothing else.
    fn shared_interrupt(
        &mut self,
        _frame: SharedInterruptFrame<'_>,
    ) -> Result<SharedInterruptVerdict, ContainedTaskRunError<Self::Error>> {
        Ok(SharedInterruptVerdict::NotHandled)
    }

    /// Workflow #463 U1, fix round 2 (rule 3): whether `frame` shows one of the runtime's shared
    /// interrupt pages that the running package does not declare itself, recognised as
    /// [`Self::shared_interrupt`] recognises them, one or more, with nothing handled, pressed or
    /// counted: a linear step's closing decision asks it and never presses. Workflow #463 INT-1,
    /// fix round 1: where the one page shown is a page whose recognition alone ends the run (no
    /// package handles it), the answer is that end ([`SharedInterruptShown::Ended`]), the one an
    /// offer of the frame would end the run with, and the decision carries it out; an error of the
    /// check itself stays an error. A runtime without shared interrupt pages answers
    /// [`SharedInterruptShown::NotShown`].
    fn shared_interrupt_shown(
        &mut self,
        _frame: SharedInterruptFrame<'_>,
    ) -> Result<SharedInterruptShown<Self::Error>, ContainedTaskRunError<Self::Error>> {
        Ok(SharedInterruptShown::NotShown)
    }

    /// Workflow #463 U1, fix round 2 (rule 5): whether the run is one the runtime started itself
    /// (a startup package, a ladder rung's package), whose end never names a screen its package
    /// never recorded. A runtime that starts no run of its own answers `false`.
    fn host_started_run(&self) -> bool {
        false
    }

    /// Workflow #463 U1b (`contracts/linear-steps.md`, "A screen the package never recorded"):
    /// the code a linear step's closing decision ends the run with when it finds a screen the
    /// package never recorded, read once at the run's start as [`Self::host_started_run`] is. The
    /// runtime decides it (a scheduled run past its package's break-in ends with
    /// `page_confirmation_failed`); the decision itself does not change. A runtime that keeps no
    /// break-in answers [`UnrecordedScreenEnd::Dedicated`].
    fn unrecorded_screen_end(&self) -> UnrecordedScreenEnd {
        UnrecordedScreenEnd::Dedicated
    }

    /// Workflow #463 U1, fix round 2 (rule 6): the runtime-clock time the run has left before the
    /// runtime would end it otherwise or find it over its budget: its own deadline, or the end of
    /// its admitted runtime budget, whichever comes first. `None` for a run with neither; a linear
    /// step's closing decision is not made when less than twice its bound is left (fix round 3).
    fn run_time_left(&mut self) -> Option<Duration> {
        None
    }

    /// Workflow #463 U1, fix round 3: whether `error`, a failure of this runtime's boundary, is a
    /// failure of its own bookkeeping (a record it could not write), the failure that ends the
    /// runtime's work wherever it meets it. A linear step's closing decision passes only such a
    /// failure on; any other error of its capture, recognition or evaluation ends it with no
    /// classification (Workflow #463 INT-1, fix round 1: the end of the run the shared interrupt
    /// pages answer, [`SharedInterruptShown::Ended`], is no error of the decision and passes as
    /// it is). A runtime that does not tell its failures apart answers `true`.
    fn is_bookkeeping_failure(_error: &Self::Error) -> bool {
        true
    }

    /// Workflow #357 DB-2 (M-357a v1.1 §2.4; register §1.65 TB7): the shared table at `path`
    /// (`tables/<table_id>.json`) as the run's preparation bound it. A runtime reads no file here
    /// and answers the same table for the whole run. A runtime without tables answers `None`,
    /// and a select step whose document declares that table fails `selection_evaluation_failed`.
    fn standard_pack_table(&mut self, _path: &str) -> Option<Arc<LoadedTable>> {
        None
    }

    /// Workflow #506 S1 (`contracts/linear-steps.md`, "A bounded loop"): whether the run is a
    /// policy dispatch's, read once by a run of a package with a loop, before its first capture,
    /// to choose its rounds in effect. A policy dispatch's rounds come from what the dispatch
    /// carries; a run without one (a direct run, a Lab run, a trial) makes the rounds its package
    /// asks for. A runtime that dispatches nothing (offline simulation, fixtures) answers `false`.
    fn policy_dispatch(&self) -> bool {
        false
    }

    /// Workflow #506 S1: a linear loop ended (`contained_task_loop_condition_not_met`,
    /// `contained_task_loop_rounds_reached` or `contained_task_loop_time_short`, `outcome`), on the
    /// frame the run captured last, the one the end was decided on. A runtime writes it into the
    /// run's diagnostics; the default records nothing.
    fn record_loop_exit(&mut self, _outcome: Outcome) -> Result<(), Self::Error> {
        Ok(())
    }

    /// Workflow #506 S2, fix round 1 (ruling 2; `contracts/linear-steps.md`, "What a round
    /// reads"): the readings a round of a linear loop that declares `reads` judged on the frame the
    /// run captured last, the one its opening select's layout is projected on
    /// (`contained_task_loop_round_read`, `outcome`), before that select decides and so before the
    /// round's first input. A runtime writes it into the run's diagnostics as it writes a loop's
    /// end ([`Self::record_loop_exit`]); the default records nothing.
    fn record_loop_round(&mut self, _outcome: Outcome) -> Result<(), Self::Error> {
        Ok(())
    }

    /// LINEAR-AGAIN (`contracts/linear-steps.md`, "Going again"): a round of a step plan's
    /// `again` came back to its page (`contained_task_again_round_not_taken`, `outcome`), on the
    /// frame the run captured last, the one that page passed on, and the run goes through the
    /// block again. A runtime writes it into the run's diagnostics as it writes a loop's end
    /// ([`Self::record_loop_exit`]); the default records nothing.
    fn record_again_round(&mut self, _outcome: Outcome) -> Result<(), Self::Error> {
        Ok(())
    }

    /// Workflow #482 K1-S1 (`contracts/selection-graph.md`, "Passing over a name out of the
    /// dictionary"): what a select step that declares `others: pass_over` passed over
    /// (`selection_passed_over`, `outcome`), once its decision is recorded, on the frame the run
    /// captured last. A runtime writes it into the run's diagnostics as it writes a loop's round
    /// ([`Self::record_loop_round`]); the default records nothing.
    fn record_select_passed_over(&mut self, _outcome: Outcome) -> Result<(), Self::Error> {
        Ok(())
    }

    /// Workflow #482 6b (`contracts/resource-readings.md`, "List readings", "A list that must be
    /// read whole"): asked once a `read_list` step's `ListReading` record carried its list whole (and,
    /// READ-LOUD, a field list's), the miss this runtime found of that list itself and for which
    /// it keeps nothing for the run's end (`list_bytes_exceeded`: only the runtime that writes the
    /// list's record measures it), `None` when it keeps the list. The default keeps every list.
    fn list_reading_unkept(&mut self) -> Option<ListReadingMiss> {
        None
    }
}

/// Workflow #463 U1b: which code a linear step's closing decision ends the run with when it finds
/// a screen the package never recorded ([`ContainedTaskRuntime::unrecorded_screen_end`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UnrecordedScreenEnd {
    /// `contained_task_linear_unrecorded_screen` (Workflow #463 U1).
    Dedicated,
    /// `page_confirmation_failed`, with the detail, the values and the timing that code has for
    /// the same end.
    PageConfirmation,
}

/// Test plan E-3 (EXEC-I3): the time since `started` on the runtime's clock
/// ([`ContainedTaskRuntime::monotonic_now`]), zero when `started` is later.
fn elapsed_since<R: ContainedTaskRuntime>(runtime: &mut R, started: Instant) -> Duration {
    runtime.monotonic_now().saturating_duration_since(started)
}

/// #385 P-k (performance model v1.4.2 §5.3): the budget instant now on the run's budget clock
/// `pace`, from one reading of [`ContainedTaskRuntime::monotonic_now`].
fn budget_now<R: ContainedTaskRuntime>(runtime: &mut R, pace: PaceClock) -> Instant {
    pace.budget(runtime.monotonic_now())
}

/// #385 P-k: [`budget_now`] from one reading of [`ContainedTaskRuntime::observation_now`].
fn budget_observation_now<R: ContainedTaskRuntime>(runtime: &mut R, pace: PaceClock) -> Instant {
    pace.budget(runtime.observation_now())
}

/// #385 P-k: the budget time since the budget instant `started`, zero when `started` is later.
fn budget_elapsed_since<R: ContainedTaskRuntime>(
    runtime: &mut R,
    pace: PaceClock,
    started: Instant,
) -> Duration {
    budget_now(runtime, pace).saturating_duration_since(started)
}

/// #385 P-k (§5.1–§5.2): a wait whose declared (and budget-capped) length is `duration`; it
/// lasts `duration × f / 1000` of the runtime's clock at the factor of `pace`.
fn pace_pause<R: ContainedTaskRuntime>(runtime: &mut R, pace: PaceClock, duration: Duration) {
    runtime.pause(pace.wall_span(duration));
}

/// #385 P-k: the budget instant `deadline` handed to code that compares it with the wall clock
/// (the recognition pack's sample deadline), as the instant of the runtime's clock it falls on.
/// The runtime's clock is read for it only while the run is paced.
fn wall_deadline_now<R: ContainedTaskRuntime>(
    runtime: &mut R,
    pace: PaceClock,
    deadline: Instant,
) -> Instant {
    if pace.is_unpaced() {
        deadline
    } else {
        pace.wall_deadline(runtime.observation_now(), deadline)
    }
}

/// #385 P-k (§5.6 item 2): the run's budget clock from a `step_pacing()` answer `pacing` on. A
/// factor below 1000 is never used: the run ends with `contained_task_state_invalid`
/// (Workflow #428 DIAG-SI: `runtime_invariant`, an answer the Runtime never gives).
fn paced_step<R: ContainedTaskRuntime>(
    runtime: &mut R,
    pace: PaceClock,
    pacing: StepPacing,
) -> Result<PaceClock, ContainedTaskError> {
    pace.at_step(pacing.factor_milli, || runtime.monotonic_now())
        .ok_or_else(|| invariant_broken(|outcome| outcome))
}

/// Workflow #373 NAV-6: a frame of an entry check, the page of the entry it matched or the scene
/// of a frame that matched none.
enum EntryFrame {
    Matched(String),
    Unmatched(Scene),
}

/// LADDER-ANY (the coordinator's ruling of 12-10): what a run of a package that the host starts
/// itself ([`PreparedContainedTask::run_host_package`]) recognises its entry by, as
/// [`PreparedContainedTask::entry_pages_on_frame`] compares one frame with it.
enum EntryRecognition {
    /// The pages its entry lists ([`PreparedContainedTask::navigation_entry_pages`]): a frame
    /// shows those of them it matches.
    Listed(Vec<String>),
    /// Every page of a page-graph package whose `entry_page` is `any` and whose run looks before it
    /// acts: its first wait for any page of the package (`capture_until_page`) evaluates them all
    /// in one scene evaluation, and a frame shows the one page it matches; more than one matched
    /// page is that wait's `contained_task_recognition_conflict`.
    AnyPage,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ContainedTaskOutcome {
    pub outcome: TaskOutcome,
    pub final_page: Option<String>,
    pub executed_steps: u32,
    /// A comparison-selected key for Host's consistency check. Field reports keep their
    /// report key while Host derives the business disposition from effects and terminal page.
    pub selected_scheduling_outcome: Option<String>,
    /// Workflow #390 OUT-2: the members of the task's designated effect set with the caps the run
    /// held them to (a fact cap as read before the first step); empty without a set.
    pub designated_effect_caps: Vec<crate::DesignatedEffectCap>,
}

/// Workflow #336 L2b: the bounded wait for a package's gate entry after its prerequisite package
/// ran (`PreparedContainedTask::await_gate_entry`): a `linear_steps` package's first step, or
/// (Workflow #373 NAV-3a) a page-graph package's entry page or entry page set.
#[derive(Debug)]
pub struct GateEntryAwait {
    /// The wait's own timing context; the run's task timing is not started by the wait.
    pub timing: ContainedTaskTimingContext,
    /// The entry page that passed; `None` when none did.
    pub matched: Option<String>,
    /// `None` when the entry passed, otherwise the timed
    /// `contained_task_prerequisite_entry_unmatched` (or, after a return-home package,
    /// `contained_task_return_home_entry_unmatched`) failure of the spent budget.
    pub unmatched: Option<ContainedTaskError>,
}

/// Workflow #411 B34: an operation's click whose declared box is one point
/// ([`PreparedContainedTask::single_point_clicks`]): the operation and the box, in the coordinate
/// space of its task (a point click's box is 1×1 at its point).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SinglePointClick {
    pub operation_id: String,
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
}

/// Workflow #482 SC: an operation's scan (a select step's or a list reading's) whose advance
/// declares a largest step beyond the window of its step ([`overlap_window`];
/// [`PreparedContainedTask::scan_steps_beyond_overlap`]): the operation and by how many pixels.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScanStepBeyondOverlap {
    pub operation_id: String,
    pub beyond_px: i64,
}

/// What `package check` reads of an admitted package
/// ([`PreparedContainedTask::describe_path_with_single_point_clicks`]): its description, the clicks
/// of one point, the loading set, (Workflow #482 SC) the scans whose step exceeds its window and
/// (Workflow #392 V5b) how far its template variants cover its templates, `None` for a package
/// without variants.
pub type PackageCheckReading = (
    crate::TaskPackageDescriptor,
    Vec<SinglePointClick>,
    Option<crate::PackageLoadingSet>,
    Vec<ScanStepBeyondOverlap>,
    Option<actingcommand_pack_containment::TemplateVariantCoverage>,
);

pub struct PreparedContainedTask {
    control: TaskControl,
    program: TaskProgram,
    evaluator: RecognitionEvaluator,
    detector: PageDetector,
    entry_page: Option<RequiredEntryPages>,
    scheduling_outcome: Option<SchedulingOutcomeDeclaration>,
    post_admission_ocr: Option<PreparedPostAdmissionOcr>,
    post_admission_fields: Option<PreparedOcrFields>,
    entry_count: usize,
    task_count: usize,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct ContainedTaskRunOptions {
    post_admission_ocr: PostAdmissionOcrExecution,
    entry: ContainedTaskEntry,
    application_entry: ApplicationEntryRun,
    /// #412 Lab B-3 (design §2.1): the index of the one operation a declared operation's run
    /// executes ([`PreparedContainedTask::run_declared_operation`]); `None` for every other run.
    declared: Option<usize>,
}

/// Workflow #390 EXEC-3 (FCM E-02): how a page-graph package's application entry (its
/// `entry_page` `"any"` and its first operation a `from: "any"` application effect) begins.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
enum ApplicationEntryRun {
    /// Slice #316-B3: the run takes its initial frame first; the effect runs only when that
    /// frame shows no page of the package.
    #[default]
    AfterInitialFrame,
    /// R24, in a run the host starts itself (a startup package, a recovery ladder rung): the
    /// effect runs first, before any capture, as a `linear_steps` application entry's does.
    First,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
enum ContainedTaskEntry {
    #[default]
    Ordinary,
    BoundRecovery,
}

impl ContainedTaskRunOptions {
    pub(crate) const fn offline_simulation() -> Self {
        Self {
            post_admission_ocr: PostAdmissionOcrExecution::DisabledForOfflineSimulation,
            entry: ContainedTaskEntry::Ordinary,
            application_entry: ApplicationEntryRun::AfterInitialFrame,
            declared: None,
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
enum PostAdmissionOcrExecution {
    #[default]
    Enabled,
    DisabledForOfflineSimulation,
}

impl PreparedContainedTask {
    /// Fully prepares the package `locator` names with the existing metadata-only vision
    /// capability, then returns only its read-only description. No executable task or provider
    /// escapes. Workflow #336 PKG-S5: the package is named by its path alone.
    pub fn describe_path(
        instance_label: &str,
        locator: &std::path::Path,
        deadline: std::time::Instant,
    ) -> Result<crate::TaskPackageDescriptor, ContainedTaskError> {
        let bundle =
            ExternallyVerifiedBundle::load_metadata_path(instance_label, locator, deadline)
                .map_err(contained_task_admission_error)?;
        Ok(Self::from_bundle(bundle)?.package_descriptor())
    }

    /// Workflow #411 B34: [`Self::describe_path`]'s admission, returning also the clicks whose
    /// declared box is one point ([`Self::single_point_clicks`]), which `package check` warns
    /// on, (Workflow #407 LOAD-2) the loading set it answers ([`Self::loading_set`]) and
    /// (Workflow #482 SC) the scans whose step exceeds its window
    /// ([`Self::scan_steps_beyond_overlap`]), which it warns on too. Workflow #392 V5b: and how far
    /// the package's template variants cover its templates
    /// (`LoadedBundle::template_variant_coverage`), which it answers. The verdict is
    /// `describe_path`'s.
    pub fn describe_path_with_single_point_clicks(
        instance_label: &str,
        locator: &std::path::Path,
        deadline: std::time::Instant,
    ) -> Result<PackageCheckReading, ContainedTaskError> {
        let bundle =
            ExternallyVerifiedBundle::load_metadata_path(instance_label, locator, deadline)
                .map_err(contained_task_admission_error)?;
        let template_variants = bundle.loaded_bundle().template_variant_coverage();
        let prepared = Self::from_bundle(bundle)?;
        Ok((
            prepared.package_descriptor(),
            prepared.single_point_clicks(),
            prepared.loading_set(),
            prepared.scan_steps_beyond_overlap(),
            template_variants,
        ))
    }

    /// Workflow #373 NAV-T (M-373 v1.1 §3.9): [`Self::describe_path`]'s admission, returning
    /// also what the standard-pack cross-check reads of the package (its pages, entry, terminal
    /// and application entry), as the Runtime's own checks of a standard-pack package read them.
    pub fn describe_navigation_path(
        instance_label: &str,
        locator: &std::path::Path,
        deadline: std::time::Instant,
    ) -> Result<crate::NavigationPackageDescriptor, ContainedTaskError> {
        let bundle =
            ExternallyVerifiedBundle::load_metadata_path(instance_label, locator, deadline)
                .map_err(contained_task_admission_error)?;
        Ok(Self::from_bundle(bundle)?.navigation_package_descriptor())
    }

    /// Workflow #336 PKG-S1: admits the package `locator` names, the loader chosen by the path
    /// (since PKG-S5 no reference is taken).
    pub fn load_path(
        instance_label: &str,
        locator: &std::path::Path,
        vision_provider: Option<Arc<dyn VisionProvider>>,
        deadline: std::time::Instant,
    ) -> Result<Self, ContainedTaskError> {
        let bundle = ExternallyVerifiedBundle::load_path(
            instance_label,
            locator,
            false,
            vision_provider,
            deadline,
        )
        .map_err(contained_task_admission_error)?;
        Self::from_bundle(bundle)
    }

    /// Workflow #385 MEM-1 (ADD §1.6, register P8): `load_path`, with the bytes the admitted
    /// package holds in memory (its entries as they were read). Workflow #463 CH-1 (register
    /// §1.455): and the content hash its admission measured once on the bytes it read, by
    /// containment's one measure (`Containment::load_path_measured`), which the run's admission
    /// record carries; it is compared with nothing. The Runtime's runs admit their package so.
    pub fn load_path_with_resident_bytes(
        instance_label: &str,
        locator: &std::path::Path,
        vision_provider: Option<Arc<dyn VisionProvider>>,
        deadline: std::time::Instant,
    ) -> Result<(Self, u64, Option<String>), ContainedTaskError> {
        let bundle = ExternallyVerifiedBundle::load_path_measured(
            instance_label,
            locator,
            vision_provider,
            deadline,
        )
        .map_err(contained_task_admission_error)?;
        let resident_bytes = bundle.loaded_bundle().resident_bytes();
        let content_hash = bundle.loaded_bundle().content_hash().map(str::to_owned);
        Ok((Self::from_bundle(bundle)?, resident_bytes, content_hash))
    }

    /// Workflow #336: `load_path` for a content table already in memory.
    pub fn load_content_entries(
        instance_label: &str,
        entries: std::collections::BTreeMap<String, Vec<u8>>,
        vision_provider: Option<Arc<dyn VisionProvider>>,
        deadline: std::time::Instant,
    ) -> Result<Self, ContainedTaskError> {
        let bundle = ExternallyVerifiedBundle::load_content_entries(
            instance_label,
            entries,
            false,
            vision_provider,
            deadline,
        )
        .map_err(contained_task_admission_error)?;
        Self::from_bundle(bundle)
    }

    /// Admits the bytes of an assembled package ZIP structurally (Workflow #336 PKG-S1).
    pub fn load(instance_label: &str, zip_bytes: &[u8]) -> Result<Self, ContainedTaskError> {
        Self::load_with_optional_vision_provider(instance_label, zip_bytes, None)
    }

    pub fn load_with_vision_provider(
        instance_label: &str,
        zip_bytes: &[u8],
        vision_provider: Arc<dyn VisionProvider>,
    ) -> Result<Self, ContainedTaskError> {
        Self::load_with_optional_vision_provider(instance_label, zip_bytes, Some(vision_provider))
    }

    fn load_with_optional_vision_provider(
        instance_label: &str,
        zip_bytes: &[u8],
        vision_provider: Option<Arc<dyn VisionProvider>>,
    ) -> Result<Self, ContainedTaskError> {
        let bundle = match vision_provider {
            Some(provider) => ExternallyVerifiedBundle::load_with_vision_provider(
                instance_label,
                zip_bytes,
                provider,
            ),
            None => ExternallyVerifiedBundle::load(instance_label, zip_bytes),
        }
        .map_err(contained_task_admission_error)?;
        Self::from_bundle(bundle)
    }

    /// Preparation over the already contained, externally verified package. Lab authoring
    /// preflight shares this exact owner with Runtime and never executes the prepared task.
    pub fn from_bundle(bundle: ExternallyVerifiedBundle) -> Result<Self, ContainedTaskError> {
        // Workflow #336 PKG-S2 (option 丙): a refused declaration names its package by the
        // `package_id` the package's control declares, when that is a label a record can carry.
        // Workflow #386 SR-3: every refusal carries it, so a suspend code names its package.
        let package_label = bundle
            .loaded_bundle()
            .control()
            .and_then(|control| control.get("package_id"))
            .and_then(serde_json::Value::as_str)
            .filter(|label| {
                !label.is_empty() && label.len() <= 256 && !label.chars().any(char::is_control)
            })
            .map(Box::<str>::from);
        Self::prepare_bundle(bundle).map_err(|mut error| {
            error.declaration_package = package_label;
            error
        })
    }

    fn prepare_bundle(bundle: ExternallyVerifiedBundle) -> Result<Self, ContainedTaskError> {
        let entry_count = bundle.loaded_bundle().entry_count();
        let task_count = bundle.loaded_bundle().task_count();
        let bundle = bundle.into_loaded_bundle();
        actingcommand_pack_containment::source::validate_contained_declarations(&bundle)
            .map_err(contained_task_declaration_error)?;
        let control = bundle.control().cloned().ok_or_else(|| {
            ContainedTaskError::new(ExecutionKernelCode::ContainedTaskControlMissing.code())
        })?;
        let control = parse_task_control_declaration(control)?;
        let mut program: TaskProgram =
            serde_json::from_value(bundle.operation().clone()).map_err(|_| {
                ContainedTaskError::new(ExecutionKernelCode::ContainedTaskProgramInvalid.code())
            })?;
        // Workflow #411 B15 (contracts/remedies.md section 2.4 rule 2).
        remedies::validate_own_remedies(&control, program.scheduling_outcome.as_ref())?;
        let evaluator = bundle.evaluator().cloned().ok_or_else(|| {
            ContainedTaskError::new(ExecutionKernelCode::ContainedTaskRecognitionPackMissing.code())
        })?;
        let detector = bundle.detector().cloned().ok_or_else(|| {
            ContainedTaskError::new(ExecutionKernelCode::ContainedTaskPageSetMissing.code())
        })?;
        detector
            .validate(&evaluator)
            .map_err(|error| page_set_refusal(&error, &bundle))?;
        evaluator
            .pack()
            .validate_candidate_layout_pages(|page_id| detector.contains_page(page_id))
            .map_err(|error| {
                ContainedTaskError::with_detail(
                    ExecutionKernelCode::ContainedTaskRecognitionInvalid.code(),
                    error.message(),
                )
            })?;
        program.validate(&control, &bundle, &detector)?;
        program.validate_text_reads(bundle.operation_path(), &evaluator)?;
        program.validate_when_targets(bundle.operation_path(), &evaluator)?;
        // ACT-4: the targets of each `expect_after`'s `target_present` and `target_gone`.
        program.validate_expected_targets(
            &control,
            &detector,
            &evaluator,
            bundle.operation_path(),
        )?;
        // #411 B16 part 1 and B22: keyed `on_max_runs` and `on_guard_refused`.
        program.validate_keyed_ends(&evaluator)?;
        // STORE-FG-1: the store steps, their listing proof and the way back.
        program.validate_store_operations(&control, &detector, &evaluator)?;
        selection::prepare_select_steps(&mut program, &control, &bundle, &evaluator)?;
        // Workflow #428 S168-4: every `read_list` step's references and scan.
        list_reading::prepare_list_readings(&mut program, &control, &evaluator)?;
        let admission_limit = control
            .step_timeout()
            .milliseconds
            .min(control.task_timeout().milliseconds);
        if control.execution_mode == linear::LINEAR_STEPS {
            program
                .validate_linear(&control, &detector)?
                .validate_sampling_budget(&program, &control, &evaluator, &detector)?;
        } else if !evaluator.pack().target_consensus.is_empty() {
            let required_ms = selection::page_recognition_budget_ms(&evaluator, &detector, None)?;
            if required_ms > admission_limit {
                return Err(sample_budget_invalid(
                    ContainedTaskError::new(
                        ExecutionKernelCode::RecognitionSampleBudgetInvalid.code(),
                    ),
                    required_ms,
                    admission_limit,
                    None,
                ));
            }
        }
        for operation in &program.operations {
            // Workflow #308 SEL-L4b (S0 §1.7): a scan's preparation runs against its `max_ms`.
            let admission_limit = operation.scan_max_ms().map_or(admission_limit, |max_ms| {
                max_ms.min(control.task_timeout().milliseconds)
            });
            let refuse = |required_ms: u64, calls: &str| {
                sample_budget_invalid(
                    ContainedTaskError::with_detail(
                        ExecutionKernelCode::RecognitionSampleBudgetInvalid.code(),
                        format!(
                            "operation={} requires {required_ms}ms across {calls}; limit={admission_limit}ms",
                            operation.id
                        ),
                    ),
                    required_ms,
                    admission_limit,
                    Some(operation.id.as_str()),
                )
            };
            if let Some(required_ms) =
                selection::sampling_budget_ms(operation, &evaluator, &detector)?
                && required_ms > admission_limit
            {
                return Err(refuse(required_ms, "page/candidate/guard calls and waits"));
            }
            // Workflow #448 SBUD-1 (register §1.333): a list reading's every capture recognizes
            // its page against the scan's deadline, sampled when the pack declares target
            // consensus, as `capture_frame_gated` checks it in a run.
            if operation.prepared_list.is_some() && !evaluator.pack().target_consensus.is_empty() {
                let required_ms =
                    selection::page_recognition_budget_ms(&evaluator, &detector, None)?;
                if required_ms > admission_limit {
                    return Err(refuse(required_ms, "page calls and waits"));
                }
            }
            // Workflow #448 SBUD-1: the candidate projection's provider check of a select step,
            // single-frame or over a scan, and of a list reading, whose need and layouts are the
            // run's own rule (`selection::candidate_provider_need_ms`). A need at the limit fits.
            if let Some(required_ms) = selection::step_provider_need_ms(operation, &evaluator)?
                && required_ms > admission_limit
            {
                return Err(refuse(required_ms, "candidate provider calls and waits"));
            }
        }
        let entry_page = program.required_entry(&control, &detector)?;
        let post_admission_ocr =
            program.prepare_post_admission_ocr(&control, &bundle, &detector, &evaluator)?;
        let post_admission_fields =
            program.prepare_ocr_fields(&control, &bundle, &detector, &evaluator)?;
        program.validate_on_empty_post_admission(
            &control,
            post_admission_ocr.is_some(),
            post_admission_fields.as_ref(),
        )?;
        // Workflow #450 FL-1b: the task's field lists, against its fields, its other keys and
        // the recognition pack.
        field_list::prepare_field_lists(
            &mut program,
            &control.game,
            &evaluator,
            post_admission_fields.as_ref(),
        )?;
        program.validate_resource_reading_targets(&bundle, &detector, &evaluator)?;
        // Workflow #396 REC-8: a page that names a field, reading or collection target reads
        // it in the page recognition, one more text read of that consumer's budget.
        let kept = kept_ocr_targets(
            post_admission_fields.as_ref(),
            post_admission_ocr.as_ref(),
            program.resource_readings.as_deref(),
        );
        if !kept.is_empty() {
            detector
                .validate_keeping(&evaluator, kept)
                .map_err(|error| page_set_refusal(&error, &bundle))?;
        }
        let scheduling_outcome = program.scheduling_outcome.clone();
        Ok(Self {
            control,
            program,
            evaluator,
            detector,
            entry_page,
            scheduling_outcome,
            post_admission_ocr,
            post_admission_fields,
            entry_count,
            task_count,
        })
    }

    pub fn task_label(&self) -> &str {
        &self.control.entry_task_id
    }

    pub fn package_label(&self) -> &str {
        &self.control.package_id
    }

    pub fn execution_mode(&self) -> &str {
        &self.control.execution_mode
    }

    pub fn game(&self) -> &str {
        &self.control.game
    }

    pub fn server(&self) -> &str {
        &self.control.server
    }

    pub fn scheduling_outcome(&self) -> Option<&SchedulingOutcomeDeclaration> {
        self.scheduling_outcome.as_ref()
    }

    pub fn stability_termination(&self) -> Option<&StabilityTerminationDeclaration> {
        self.control.stability_termination.as_ref()
    }

    pub const fn has_post_admission_ocr(&self) -> bool {
        self.post_admission_ocr.is_some() || self.post_admission_fields.is_some()
    }

    /// Workflow #390 OUT-1 (FCM O-05): whether the task collects OCR fields. A successful run
    /// of it that passes no field page has no OCR observation and no fields report.
    pub const fn has_ocr_fields(&self) -> bool {
        self.post_admission_fields.is_some()
    }

    /// Whether the task declares `resource_readings`; offline simulation does not read them.
    pub const fn has_resource_readings(&self) -> bool {
        self.program.resource_readings.is_some()
    }

    /// Workflow #384 D2-S3: whether the task declares `resource_adjustments`; offline simulation
    /// confirms and reads none of them.
    pub const fn has_resource_adjustments(&self) -> bool {
        self.program.resource_adjustments.is_some()
    }

    /// Workflow #522 BOOK-B2: whether the task declares `resource_bookings`; offline simulation
    /// books none of them.
    pub const fn has_resource_bookings(&self) -> bool {
        self.program.resource_bookings.is_some()
    }

    /// Workflow #522 BOOK-B2 (`contracts/resource-readings.md`, "Bookings"): the task's bookings,
    /// in declaration order, as admission checked them; none without the member. The host books
    /// a run's end by them and never stores them.
    pub fn resource_bookings(&self) -> &[actingcommand_contract::ResourceBookingDeclaration] {
        self.program
            .resource_bookings
            .as_deref()
            .unwrap_or_default()
    }

    /// Workflow #522 BOOK-B2: the keys the task's adjustments change, in declaration order: a run
    /// of the task may change them beside what it books.
    pub fn adjustment_keys(&self) -> Vec<String> {
        self.program
            .resource_adjustments
            .iter()
            .flatten()
            .map(|adjustment| adjustment.fact_key.clone())
            .collect()
    }

    /// Workflow #522 BOOK-RB (`contracts/resource-readings.md`, "Bookings", *Read back*): the task's
    /// adjustments, in declaration order, as admission checked them; none without the member.
    pub fn resource_adjustments(&self) -> &[ResourceAdjustmentDeclaration] {
        self.program
            .resource_adjustments
            .as_deref()
            .unwrap_or_default()
    }

    /// Workflow #522 BOOK-RB: the task's operations that make no input and change no application (a
    /// `wait` and a `read_list` step), whose run records no `ContainedTaskTrace::EffectCompleted`: a
    /// change they stand for came at some moment since their step started.
    pub fn operations_without_effect(&self) -> Vec<String> {
        self.program
            .operations
            .iter()
            .filter(|operation| operation.wait.is_some() || operation.read_list.is_some())
            .map(|operation| operation.id.clone())
            .collect()
    }

    /// Workflow #384 D2-S2: the instance fact keys the task's reading marks write, in
    /// declaration order (Workflow #390 READ-1: a mark's capacity key after its key).
    pub fn reading_keys(&self) -> Vec<String> {
        self.program
            .resource_readings
            .iter()
            .flatten()
            .flat_map(|reading| reading.fact_keys())
            .map(str::to_owned)
            .collect()
    }

    /// Workflow #384 D2-S2 (model §3.2, qualifications 1-3): the first declaration that keeps
    /// the package from being a recognition maintenance package, or `None`. A reader only
    /// navigates and reads: it is no `recognize_only` package, declares no stability
    /// termination and no designated operation, and carries at least one reading mark. Workflow
    /// #455 TK-1 (register §1.532): last, it declares no variable only a rule gives
    /// (`rule_given_variable`): a fact refresh runs it with no rule, so such a variable could never
    /// be given its value, and it has no default.
    pub fn recognition_incompatibility(&self) -> Option<actingcommand_contract::ReaderProblem> {
        use actingcommand_contract::ReaderProblem;
        if self.control.execution_mode == "recognize_only" {
            Some(ReaderProblem::RecognizeOnly)
        } else if self.control.stability_termination.is_some()
            || self.program.stability_termination.is_some()
        {
            Some(ReaderProblem::StabilityTermination)
        } else if self
            .scheduling_outcome
            .as_ref()
            .is_some_and(SchedulingOutcomeDeclaration::has_designated_effect)
        {
            Some(ReaderProblem::DesignatedOperation)
        } else if self.program.resource_readings.is_none() {
            Some(ReaderProblem::NoMarks)
        } else if self
            .control
            .variables
            .iter()
            .any(actingcommand_contract::PackageVariable::rule_given)
        {
            Some(ReaderProblem::RuleGivenVariable)
        } else if self.program.linear_loop.is_some() {
            // Workflow #506 S1: a reader only navigates and reads; a loop buys round after round.
            Some(ReaderProblem::LinearLoop)
        } else if self.program.again.is_some() {
            // LINEAR-AGAIN: nor does it go through a block of its steps again.
            Some(ReaderProblem::LinearAgain)
        } else if self.declares_external_steps() {
            // Workflow #501 S3, fix round 2 (`contracts/linear-steps.md`, "External steps"): nor
            // does it lend the instance to an external runner; only a run of its own package does.
            Some(ReaderProblem::ExternalStep)
        } else if self.has_resource_bookings() {
            // Workflow #522 BOOK-B2 (`contracts/resource-readings.md`, "Bookings"): nor does it
            // book anything; a reading run never spends.
            Some(ReaderProblem::Bookings)
        } else {
            None
        }
    }

    /// A host-scheduled startup package publishes no instance resource facts. STORE-FG-1
    /// (design §2.3): a store update package is no startup package and no ladder rung.
    pub fn startup_incompatibility(&self) -> Option<&'static str> {
        if self.control.store_update.is_some() {
            Some(STORE_UPDATE)
        } else if self.has_resource_readings() {
            Some("resource_readings")
        } else if self.has_resource_adjustments() {
            Some("resource_adjustments")
        } else if self.has_resource_bookings() {
            // Workflow #522 BOOK-B2: a host-scheduled run books nothing, as it publishes nothing.
            Some("resource_bookings")
        } else if self.program.declares_list_readings() {
            // Workflow #428 S168-4: a list reading is refused as readings are.
            Some(list_reading::READ_LIST_MEMBER)
        } else if self.program.linear_loop.is_some() {
            // Workflow #506 S1: a host-scheduled run buys nothing.
            Some(linear_loop::LINEAR_LOOP)
        } else if self.program.again.is_some() {
            // LINEAR-AGAIN: nor does it go through a block of its steps again.
            Some(linear_again::LINEAR_AGAIN)
        } else if self.presses_maximum() {
            // Workflow #506 S4, fix round 1: nor does it press a dialog's maximum. It is no policy
            // dispatch, so its rounds' source would read `requested` and the press would be made.
            Some(linear::PRESSES_MAXIMUM)
        } else if self.declares_external_steps() {
            // Workflow #501 S3, fix round 2 (`contracts/linear-steps.md`, "External steps"): nor
            // does it lend the instance to an external runner; only a run of its own package does.
            Some(external_step::EXTERNAL_STEP)
        } else {
            // Workflow #450 FL-1b: so is a field list.
            self.program
                .declares_field_lists()
                .then_some(field_list::FIELD_LISTS_MEMBER)
        }
    }

    /// UPD-1 (design-upd1 §3.3): whether the package declares `store_update`; the host clears
    /// its instance's `health.application.update_required` before such a run's successful
    /// terminal.
    pub fn declares_store_update(&self) -> bool {
        self.control.store_update.is_some()
    }

    /// Workflow #411 B34: the clicks of the task's operations whose declared box is one point,
    /// in declaration order: a `point` click and a long press without a box (each a box of 1×1
    /// at its point), and a `rect`, `specific_rect` or long-press box of 1×1. A click located on
    /// the frame (`target`, `target_center`, `offset`) and a drag are not judged.
    pub fn single_point_clicks(&self) -> Vec<SinglePointClick> {
        self.program
            .operations
            .iter()
            .filter_map(|operation| {
                let click = operation.click.as_ref()?;
                let (width, height) = match click.kind.as_str() {
                    "point" => (1, 1),
                    "rect" | "specific_rect" | "long_press" | "long_tap" => {
                        (click.width.unwrap_or(1), click.height.unwrap_or(1))
                    }
                    _ => return None,
                };
                if width != 1 || height != 1 {
                    return None;
                }
                Some(SinglePointClick {
                    operation_id: operation.id.clone(),
                    x: click.x?,
                    y: click.y?,
                    width,
                    height,
                })
            })
            .collect()
    }

    /// Workflow #482 SC: the operations whose scan (a select step's or a list reading's) declares
    /// an advance whose largest step exceeds the window of its step ([`overlap_window`]), from the
    /// declaration alone, in declaration order. Admission does not judge it; `package check` warns
    /// on each.
    pub fn scan_steps_beyond_overlap(&self) -> Vec<ScanStepBeyondOverlap> {
        self.program
            .operations
            .iter()
            .filter_map(|operation| {
                let (layout_id, scan) = match (
                    operation.prepared_select.as_deref(),
                    operation.prepared_list.as_deref(),
                ) {
                    (Some(select), _) => (select.layout_id(), select.scan()?),
                    (None, Some(list)) => (list.layout_id(), list.scan()),
                    (None, None) => return None,
                };
                let instance = self.evaluator.candidate_layout(layout_id)?.instance_rect?;
                let card = actingcommand_contract::CandidateRect {
                    x: instance.x,
                    y: instance.y,
                    width: instance.width,
                    height: instance.height,
                };
                let beyond_px = scan.step_beyond_overlap(card)?;
                Some(ScanStepBeyondOverlap {
                    operation_id: operation.id.clone(),
                    beyond_px,
                })
            })
            .collect()
    }

    /// Whether the task has a select step (Workflow #308).
    pub fn has_select_steps(&self) -> bool {
        self.program
            .operations
            .iter()
            .any(|operation| operation.select.is_some())
    }

    /// Workflow #357 DB-2: the sealed documents of the package's select steps.
    pub fn selection_policies(&self) -> impl Iterator<Item = &SelectionPolicy> {
        self.program
            .operations
            .iter()
            .filter_map(|operation| operation.prepared_select.as_deref())
            .map(selection::PreparedSelect::policy)
    }

    /// Workflow #357 DB-2: whether a select step's document declares a shared table, so a run of
    /// the package binds tables in its preparation.
    pub fn declares_tables(&self) -> bool {
        self.selection_policies().any(SelectionPolicy::uses_tables)
    }

    /// Workflow #308 SEL-L6a (FCM T-03): the pages operation `operation_label` declares it
    /// reaches, as the run waits for them: its `to` page set (more than one page for a
    /// multi-destination operation), else its `expect_after` page; empty when it declares
    /// neither. A label the task does not declare is `contained_task_operation_missing`.
    pub fn operation_destinations(
        &self,
        operation_label: &str,
    ) -> Result<Vec<String>, ContainedTaskError> {
        self.program
            .operations
            .iter()
            .find(|operation| operation.id == operation_label)
            .ok_or_else(|| {
                ContainedTaskError::with_detail(
                    ExecutionKernelCode::ContainedTaskOperationMissing.code(),
                    operation_label,
                )
            })?
            .destination_pages()
    }

    /// The entry the run must see first, as detector page ids: one page, or the pages of an entry
    /// page set (Workflow #373 NAV-3b); `None` when the run has no entry check.
    pub fn required_entry_pages(&self) -> Option<&[String]> {
        self.entry_page.as_ref().map(|entry| entry.pages.as_slice())
    }

    /// Workflow #373 NAV-3b: whether an entry recovery package's final page is a page of the
    /// required entry (one page, or any page of the set).
    pub fn terminal_in_required_entry(&self, page: &str) -> bool {
        self.required_entry_pages().is_some_and(|required| {
            required
                .iter()
                .any(|required| crate::page_anchor_matches(&self.control.game, page, required))
        })
    }

    /// Whether the package may run as a request's own entry recovery package. A package that
    /// declares a prerequisite package is never one: the home entry recovery path would ignore
    /// the declaration (Workflow #336 L2b). #433 RH-1: its `scheduling_outcome` is judged by the
    /// rule of the configured return-home package's, allowed and ignored without a designated
    /// operation (`scheduling_outcome_incompatibility`).
    pub fn is_entry_recovery_compatible(&self) -> bool {
        self.scheduling_outcome_incompatibility().is_none()
            // Workflow #506 S1: nor is a package with a loop.
            && self.program.linear_loop.is_none()
            // LINEAR-AGAIN: nor one with `again`.
            && self.program.again.is_none()
            // Workflow #506 S4, fix round 1: nor one that presses a dialog's maximum.
            && !self.presses_maximum()
            // Workflow #501 S3, fix round 1: nor one with an external step.
            && !self.declares_external_steps()
            && self.control.stability_termination.is_none()
            && self.post_admission_ocr.is_none()
            && self.post_admission_fields.is_none()
            && self.control.prerequisite_package_id.is_none()
    }

    /// Workflow #336 L2b: the `prerequisite_package_id` of a `linear_steps` package (Workflow
    /// #373 NAV-3a: or of a `navigable_route` package).
    pub fn prerequisite_package_id(&self) -> Option<&str> {
        self.control.prerequisite_package_id.as_deref()
    }

    /// The control resolution, `(width, height)`.
    pub const fn resolution(&self) -> (u32, u32) {
        (
            self.control.resolution.width,
            self.control.resolution.height,
        )
    }

    /// Workflow #336 L2b: the detector page id of a `linear_steps` package's first step, as
    /// admission resolved it; `None` for an application entry (`from: "any"`, R24) and for
    /// every other execution mode.
    pub fn linear_entry_page(&self) -> Option<&str> {
        if self.control.execution_mode != linear::LINEAR_STEPS {
            return None;
        }
        let entry = self
            .program
            .single_entry_page()
            .filter(|page| *page != linear::ANY_PAGE)?;
        let mut pages = self
            .detector
            .page_ids()
            .filter(|page| crate::page_anchor_matches(&self.control.game, page, entry));
        let page = pages.next()?;
        pages.next().is_none().then_some(page)
    }

    /// Workflow #373 NAV-3a (M-373 §4.2): the entry a prerequisite gate checks, as detector page
    /// ids: a `linear_steps` package's first step page; a `navigable_route` package's required
    /// entry (its entry page set, or its entry page when it has stages, is `home` with `any_of`,
    /// or the package declares a prerequisite package). `None` for an application entry, for a
    /// page-graph package whose entry the host does not check, and for every other mode.
    pub fn gate_entry_pages(&self) -> Option<Vec<String>> {
        match self.control.execution_mode.as_str() {
            linear::LINEAR_STEPS => self.linear_entry_page().map(|page| vec![page.to_owned()]),
            "navigable_route" => self.required_entry_pages().map(<[String]>::to_vec),
            _ => None,
        }
    }

    /// Workflow #373 NAV-5 (M-373 §4.4): the entry the host checks when the run's game has
    /// navigation data, as detector page ids: a `linear_steps` package's first step page; a
    /// `navigable_route` package's declared `entry_page`, one page or an entry page set, whether
    /// or not the host checks it without navigation data. `None` for an application entry
    /// (`any`, R24), an entry page that does not resolve to one page, and every other mode.
    pub fn navigation_entry_pages(&self) -> Option<Vec<String>> {
        match self.control.execution_mode.as_str() {
            linear::LINEAR_STEPS => self.linear_entry_page().map(|page| vec![page.to_owned()]),
            "navigable_route" => match self.required_entry_pages() {
                Some(required) => Some(required.to_vec()),
                None => {
                    let entry = self
                        .program
                        .single_entry_page()
                        .filter(|page| *page != linear::ANY_PAGE)?;
                    resolve_page_reference(&self.control.game, entry, &self.detector)
                        .ok()
                        .map(|page| vec![page])
                }
            },
            _ => None,
        }
    }

    /// Workflow #373 NAV-5 (M-373 §5.3): whether the package's entry is `any` (an application
    /// entry package, R24): a `linear_steps` package whose first step starts from `any`, or a
    /// page-graph package whose `entry_page` is `any`.
    pub fn has_application_entry(&self) -> bool {
        match self.control.execution_mode.as_str() {
            linear::LINEAR_STEPS => self
                .program
                .operations
                .first()
                .is_some_and(|operation| operation.from == linear::ANY_PAGE),
            _ => self.program.single_entry_page() == Some(linear::ANY_PAGE),
        }
    }

    /// Workflow #373 NAV-5 (M-373 §5.3): whether the package ends on `page` (a page id without
    /// the game prefix): its `target_page`, or a page of its target page set.
    pub fn terminal_holds_page(&self, page: &str) -> bool {
        self.terminal_page_anchors()
            .iter()
            .any(|target| target == page)
    }

    /// Workflow #373 NAV-T: the pages [`Self::terminal_holds_page`] holds, ids without the game
    /// prefix.
    pub(crate) fn terminal_page_anchors(&self) -> Vec<String> {
        self.program
            .target_pages()
            .map(|targets| {
                targets
                    .iter()
                    .map(|target| crate::canonical_page_anchor(&self.control.game, target))
                    .collect()
            })
            .unwrap_or_default()
    }

    /// Channels needed before an application effect can repair the connection, for a run the
    /// host starts itself (a recovery ladder rung). This reads only the hash-admitted program.
    /// An `any` linear application entry performs no capture or input first, and neither does
    /// a page-graph application entry there (Workflow #390 EXEC-3, R24); a page entry must
    /// still observe its page/prerequisite gate.
    pub fn recovery_entry_channels(&self) -> (bool, bool) {
        let first = self.program.operations.first();
        let application_entry = self.control.execution_mode != "recognize_only"
            && first.is_some_and(|operation| {
                operation.from == "any" && operation.application.is_some()
            });
        let capture = !(application_entry
            && (self.control.execution_mode == linear::LINEAR_STEPS
                || self.has_graph_application_entry()));
        let input = self.control.execution_mode != "recognize_only"
            && !application_entry
            && self
                .program
                .operations
                .iter()
                .take_while(|operation| {
                    self.control.execution_mode != linear::LINEAR_STEPS
                        || operation.application.is_none()
                })
                // Workflow #463 KP-1: a key step sends an input too.
                .any(|operation| {
                    operation.click.is_some()
                        || operation.select.is_some()
                        || operation.key.is_some()
                });
        (capture, input)
    }

    /// Workflow #390 EXEC-3 (FCM E-02): whether this is a page-graph application entry
    /// package: its `entry_page` is `"any"` and its first operation is a `from: "any"`
    /// application effect, the shape of a `linear_steps` application entry (R24).
    fn has_graph_application_entry(&self) -> bool {
        self.control.execution_mode != linear::LINEAR_STEPS
            && self.control.execution_mode != "recognize_only"
            && self.program.single_entry_page() == Some(linear::ANY_PAGE)
            && self.program.operations.first().is_some_and(|operation| {
                operation.from == linear::ANY_PAGE && operation.application.is_some()
            })
    }

    pub fn has_application_effect(&self) -> bool {
        self.control.execution_mode != "recognize_only"
            && self
                .program
                .operations
                .iter()
                .any(|operation| operation.application.is_some())
    }

    /// Workflow #336 L2b: whether the package may run as a prerequisite package. Its
    /// `scheduling_outcome`, when declared without a designated operation, is ignored there.
    pub fn is_prerequisite_compatible(&self) -> bool {
        self.prerequisite_incompatibility().is_none()
    }

    /// Workflow #336 L2b: the first declaration that keeps the package from running as a
    /// prerequisite package, or `None`.
    pub fn prerequisite_incompatibility(&self) -> Option<&'static str> {
        if self.control.store_update.is_some() {
            // STORE-FG-1 (design §2.3): a store update package is never a layer: no
            // prerequisite, return-home, navigation edge, recovery chain, interrupt handler or
            // `then.run` package, so no layer ever taps in the store.
            Some(STORE_UPDATE)
        } else if self.control.execution_mode == "recognize_only" {
            Some("recognize_only")
        } else if self.control.stability_termination.is_some()
            || self.program.stability_termination.is_some()
        {
            Some("stability_termination")
        } else if self.post_admission_ocr.is_some() || self.post_admission_fields.is_some() {
            Some("post_admission_ocr")
        } else if self.program.linear_loop.is_some() {
            // Workflow #506 S1 (`contracts/linear-steps.md`, "A bounded loop"): a loop buys round
            // after round; a layer runs to its dependent package's entry and nothing more.
            Some(linear_loop::LINEAR_LOOP)
        } else if self.program.again.is_some() {
            // LINEAR-AGAIN: nor does a layer go through a block of its steps again.
            Some(linear_again::LINEAR_AGAIN)
        } else if self.presses_maximum() {
            // Workflow #506 S4, fix round 1 (`contracts/linear-steps.md`, "The maximum"): a layer
            // runs to its dependent package's entry and spends nothing; the refusal before the
            // run's first capture asks the run's own package only.
            Some(linear::PRESSES_MAXIMUM)
        } else if self.declares_external_steps() {
            // Workflow #501 S3, fix round 1 (`contracts/linear-steps.md`, "Prerequisite packages",
            // "Return-home fallback"): nor does a layer lend the instance to an external runner.
            Some(external_step::EXTERNAL_STEP)
        } else {
            self.scheduling_outcome_incompatibility()
        }
    }

    /// Workflow #506 S4, fix round 1: whether the task's step plan holds a press of a dialog's
    /// maximum (`"presses": {"maximum": true}`).
    fn presses_maximum(&self) -> bool {
        self.program.operations.iter().any(|operation| {
            operation
                .presses
                .as_ref()
                .is_some_and(linear::TaskPresses::asks_maximum)
        })
    }

    /// Workflow #501 S3, fix round 1: whether the task's step plan holds an external step.
    fn declares_external_steps(&self) -> bool {
        self.program
            .operations
            .iter()
            .any(|operation| operation.external.is_some())
    }

    /// #433 RH-1 (board #433 A2, register §1.269): the one rule an entry layer's
    /// `scheduling_outcome` is judged by, for a prerequisite or return-home layer (the configured
    /// return-home package too) and a request's own entry recovery package alike: the first
    /// declaration that admission accepts only together with a `scheduling_outcome` and that
    /// keeps the package from running as a layer (resource readings, adjustments and, Workflow
    /// #522 BOOK-B2, bookings, a select step with `on_empty`, Workflow #463 K2's ending pages of a
    /// `linear_steps` package, stage `end_pages`, a keyed `on_max_runs` or `on_guard_refused`, a
    /// designated scheduling operation), or `None`. A `scheduling_outcome` without any of them is
    /// allowed there and ignored: the run's scheduling disposition maps its own package's only.
    fn scheduling_outcome_incompatibility(&self) -> Option<&'static str> {
        if self.program.resource_readings.is_some() {
            Some("resource_readings")
        } else if self.program.resource_adjustments.is_some() {
            Some("resource_adjustments")
        } else if self.program.resource_bookings.is_some() {
            // Workflow #522 BOOK-B2 (the coordinator's rulings of 12-20, ruling 7): a layer that
            // books is refused as readings are, never admitted with its bookings left unbooked.
            Some("resource_bookings")
        } else if self.program.declares_list_readings() {
            // Workflow #428 S168-4: a list reading is refused as readings are.
            Some(list_reading::READ_LIST_MEMBER)
        } else if self.program.declares_field_lists() {
            // Workflow #450 FL-1b: so is a field list.
            Some(field_list::FIELD_LISTS_MEMBER)
        } else if self
            .program
            .operations
            .iter()
            .any(|operation| operation.on_empty_key().is_some())
        {
            // Workflow #308 SEL-L4b (S0 §1.4 (g)): an early end on the step's own page would
            // leave the dependent package short of its entry page.
            Some("select_on_empty")
        } else if self.declares_linear_endings() {
            // Workflow #463 K2 (`contracts/linear-steps.md`, "Endings"): a run that ends on an
            // ending page ends short of the package's target page, so short of a dependent
            // package's entry page and of the home page.
            Some("linear_endings")
        } else if self
            .program
            .phases
            .iter()
            .flatten()
            .any(|phase| phase.end_pages.is_some())
        {
            // #411 B5: a stage's end page ends the run short of the package's target pages, so
            // short of a dependent package's entry page and of the home page.
            Some("phase_end_pages")
        } else if self
            .program
            .operations
            .iter()
            .any(|operation| operation.on_max_runs_key().is_some())
        {
            // #411 B16 part 1 (B-train plan §2.11 item 4): a keyed cap ends the run on the
            // operation's page, short of the target pages.
            Some("max_runs_end")
        } else if self
            .program
            .operations
            .iter()
            .any(|operation| operation.on_guard_refused_key().is_some())
        {
            // #411 B22 (B-train plan §2.11 item 4): a keyed guard refusal ends the run on the
            // operation's page, short of the target pages.
            Some("guard_refused_end")
        } else if self
            .scheduling_outcome
            .as_ref()
            .is_some_and(SchedulingOutcomeDeclaration::has_designated_effect)
        {
            Some("designated_operation")
        } else {
            None
        }
    }

    pub fn maximum_executed_steps(&self) -> u32 {
        if self.control.execution_mode == "recognize_only" || self.program.operations.is_empty() {
            0
        } else {
            // Workflow #506 S1 (`contracts/linear-steps.md`, "A bounded loop"): a step plan with a
            // loop dispatches its body again in each round after the first, at most the bound its
            // admission held to 1000; every other package its declared `max_steps`.
            // LINEAR-AGAIN: and a step plan with `again` its block again in each round after the
            // first, at most the bound its admission held to 1000 too (admission refuses a plan
            // that declares both).
            let declared = self.control.max_steps.unwrap_or(DEFAULT_MAX_STEPS);
            self.program
                .linear_loop
                .as_ref()
                .and_then(|linear_loop| linear_loop.step_bound(&self.program.operations))
                .or_else(|| {
                    self.program
                        .again
                        .as_ref()
                        .and_then(|again| again.step_bound(&self.program.operations))
                })
                .and_then(|bound| u32::try_from(bound).ok())
                .unwrap_or(declared)
        }
    }

    pub fn effective_timing(&self) -> EffectiveTaskTiming {
        EffectiveTaskTiming {
            task_timeout_ms: self.program.timeout_ms,
            control_timeout_ms: self.control.timeout_ms,
            task_timeout: self.control.task_timeout(),
            step_timeout: self.control.step_timeout(),
            capture_interval: self.control.capture_interval(),
            operations: self
                .program
                .operations
                .iter()
                .map(|operation| operation.effective_timing(&self.control))
                .collect(),
        }
    }

    /// The host's home entry check. Workflow #371-3: without target consensus it looks at
    /// frames of the required page, one every capture interval, until the page matches or
    /// `min(step_timeout, task_timeout)` is spent (each frame at the `CapturePage` boundary, each
    /// sleep at `PageRecognitionWait`); a runtime without the production checkpoint keeps the
    /// single frame. A pack with target consensus keeps its single consensus verdict.
    ///
    /// Workflow #373 NAV-3b: each frame evaluates only the pages of the required entry; it returns
    /// the one page that matched, `None` when none matched within the window, and fails with
    /// `contained_task_recognition_conflict` when one frame matched more than one of them.
    ///
    /// Workflow #373 NAV-6 (§4.4, §6.1): when the window ends unmatched, its last frame is offered
    /// to the runtime's shared interrupt pages; after a handled one the check starts again.
    pub fn recognize_required_entry<R: ContainedTaskRuntime>(
        &self,
        runtime: &mut R,
    ) -> Result<Option<String>, ContainedTaskRunError<R::Error>> {
        let pages = self
            .required_entry_pages()
            .ok_or_else(|| {
                ContainedTaskError::new(
                    ExecutionKernelCode::ContainedTaskHomeEntryNotRequired.code(),
                )
            })?
            .iter()
            .map(String::as_str)
            .collect::<Vec<_>>();
        self.recognize_entry_window(runtime, &pages)
    }

    /// The entry check of [`Self::recognize_required_entry`] over `pages`.
    fn recognize_entry_window<R: ContainedTaskRuntime>(
        &self,
        runtime: &mut R,
        pages: &[&str],
    ) -> Result<Option<String>, ContainedTaskRunError<R::Error>> {
        // #385 P-k (performance model v1.4.2 §5.3, §5.4 item 1): the check takes its own
        // `step_pacing()` answer; its limits are compared on its budget clock, and its wait that
        // reached its limit starts the answer's extra rounds.
        let pacing = runtime
            .step_pacing()
            .map_err(ContainedTaskRunError::operation::<R>)?;
        // PERF-B1 (R2): no capture of a package that declares an interval above the ceiling.
        self.check_declared_intervals(pacing)?;
        let pace = paced_step(runtime, PaceClock::UNPACED, pacing)?;
        let mut started = budget_now(runtime, pace);
        let budget = Duration::from_millis(
            self.control
                .step_timeout()
                .milliseconds
                .min(self.control.task_timeout().milliseconds),
        );
        let window = |started: Instant, pace: PaceClock| {
            ContainedTaskTimingContext::new(
                started,
                started + budget,
                actingcommand_contract::TaskTimingBudgetOrigin::EntryRecovery,
            )
            .with_pace(pace)
        };
        let mut timing = window(started, pace);
        if !self.evaluator.pack().target_consensus.is_empty() {
            // Workflow #386 SR-1 (scheduling model §2.1): a consensus verdict whose sampling
            // timed out is observed again in a new window.
            let mut retries = SampleRetries::new(pacing, ExecutionKernelLocation::ObservationEntry);
            timing = window(budget_observation_now(runtime, pace), pace);
            loop {
                let scene = match self.capture_frame_scene(
                    runtime,
                    None,
                    None,
                    timing,
                    Some(PageCandidates::Exclusive(pages)),
                    Some(timing.deadline()),
                ) {
                    Ok(Ok(observation)) => return Ok(Some(observation.page_label)),
                    Ok(Err(scene)) => scene,
                    Err(failure) => {
                        retries.retry(runtime, failure, budget)?;
                        timing = window(budget_observation_now(runtime, pace), pace);
                        continue;
                    }
                };
                if self.offer_shared_interrupt(runtime, &scene)?.is_none() {
                    return Ok(None);
                }
                timing = window(budget_observation_now(runtime, pace), pace);
            }
        }
        let interval = Duration::from_millis(self.control.capture_interval().milliseconds);
        let mut rounds = ExtraRounds::of(pacing);
        loop {
            let boundary = actingcommand_contract::TaskTimingBoundary::CapturePage;
            let identity = runtime.task_boundary_identity(boundary);
            let capture_started = runtime.monotonic_now();
            let matched = self.recognize_entry_pages_frame(runtime, pages, timing);
            let capture_ended = runtime.monotonic_now();
            runtime.observe_task_boundary(ContainedTaskBoundaryTiming {
                boundary,
                identity,
                context: timing,
                started: capture_started,
                ended: capture_ended,
                succeeded: matched.is_ok(),
            });
            // Workflow #479 IOS-BLACK (since 0.12.135; `contracts/device-binding.md`, "The black
            // picture"): a capture that saw no picture (an all-black picture its backend refused
            // as no frame) is a frame on which no page of the entry matched, with no scene to
            // offer. Fix round 1 (ruling 6): the entry frame's own capture only.
            let scene = match matched {
                Ok(EntryFrame::Matched(page)) => return Ok(Some(page)),
                Ok(EntryFrame::Unmatched(scene)) => Some(scene),
                Err(observation) if observation.no_picture => None,
                Err(observation) => return Err(observation.into()),
            };
            let mut elapsed = budget_elapsed_since(runtime, pace, started);
            if elapsed >= budget {
                if let Some(scene) = &scene
                    && self.offer_shared_interrupt(runtime, scene)?.is_some()
                {
                    started = budget_now(runtime, pace);
                    timing = window(started, pace);
                    continue;
                }
                // #385 P-k (§5.4 item 1): another round of the same length, captures only.
                if !runtime.sampling_supported() || !rounds.another(runtime, None) {
                    return Ok(None);
                }
                started = budget_now(runtime, pace);
                timing = window(started, pace);
                elapsed = Duration::ZERO;
            }
            // Workflow #386 SR-1 (scheduling model §2.2): a runtime without sampling keeps the
            // single frame; the checkpoint itself only answers cancellation.
            if !runtime.sampling_supported() {
                return Ok(None);
            }
            runtime
                .candidate_sampling_checkpoint()
                .map_err(ContainedTaskRunError::operation::<R>)?;
            let boundary = actingcommand_contract::TaskTimingBoundary::PageRecognitionWait;
            let identity = runtime.task_boundary_identity(boundary);
            let wait_started = runtime.monotonic_now();
            pace_pause(runtime, pace, interval.min(budget.saturating_sub(elapsed)));
            let wait_ended = runtime.monotonic_now();
            runtime.observe_task_boundary(ContainedTaskBoundaryTiming {
                boundary,
                identity,
                context: timing,
                started: wait_started,
                ended: wait_ended,
                succeeded: true,
            });
        }
    }

    /// Workflow #336 L2b: the first check of a prerequisite gate (§5.3): the entry page that
    /// passed, or `None`. A `linear_steps` package's first step page is observed once; declared
    /// target samples use the shared capture transaction and a single bounded entry deadline.
    /// Workflow #373 NAV-3a (M-373 §4.2): a page-graph package's entry ([`Self::gate_entry_pages`])
    /// is checked as its home entry is (Workflow #371-3, [`Self::recognize_required_entry`]).
    ///
    /// Workflow #373 NAV-6 (§4.4, §6.1): an unmatched frame is offered to the runtime's shared
    /// interrupt pages; after a handled one the check is made again on a fresh frame.
    pub fn recognize_gate_entry<R: ContainedTaskRuntime>(
        &self,
        runtime: &mut R,
    ) -> Result<Option<String>, ContainedTaskRunError<R::Error>> {
        if self.control.execution_mode != linear::LINEAR_STEPS {
            let pages = self.gate_entry_pages().ok_or_else(entry_pages_missing)?;
            let pages = pages.iter().map(String::as_str).collect::<Vec<_>>();
            return self.recognize_entry_window(runtime, &pages);
        }
        let page = self.linear_entry_page().ok_or_else(entry_pages_missing)?;
        let window = Duration::from_millis(
            self.control
                .step_timeout()
                .milliseconds
                .min(self.control.task_timeout().milliseconds),
        );
        // Workflow #386 SR-1 (scheduling model §2.1): an observation whose sampling timed out is
        // made again in a new window.
        let pacing = runtime
            .step_pacing()
            .map_err(ContainedTaskRunError::operation::<R>)?;
        // PERF-B1 (R2): no capture of a package that declares an interval above the ceiling.
        self.check_declared_intervals(pacing)?;
        // #385 P-k (performance model v1.4.2 §5.3): the check's window is budget time.
        let pace = paced_step(runtime, PaceClock::UNPACED, pacing)?;
        let mut retries = SampleRetries::new(pacing, ExecutionKernelLocation::ObservationEntry);
        loop {
            let started = budget_observation_now(runtime, pace);
            let timing = ContainedTaskTimingContext::new(
                started,
                started + window,
                actingcommand_contract::TaskTimingBudgetOrigin::EntryRecovery,
            )
            .with_pace(pace);
            match self.recognize_entry_frame(runtime, page, timing) {
                Ok(EntryFrame::Matched(_)) => return Ok(Some(page.to_owned())),
                Ok(EntryFrame::Unmatched(scene)) => {
                    if self.offer_shared_interrupt(runtime, &scene)?.is_none() {
                        return Ok(None);
                    }
                }
                Err(failure) => retries.retry(runtime, failure, window)?,
            }
        }
    }

    /// Workflow #373 NAV-5 (M-373 §4.4): the first check of the entry gate of a run whose game
    /// has navigation data ([`Self::navigation_entry_pages`]): a `linear_steps` package's first
    /// step page as [`Self::recognize_gate_entry`] checks it, a page-graph package's declared
    /// entry as its home entry is checked ([`Self::recognize_required_entry`]); its unmatched
    /// frame is offered to the runtime's shared interrupt pages.
    pub fn recognize_navigation_entry<R: ContainedTaskRuntime>(
        &self,
        runtime: &mut R,
    ) -> Result<Option<String>, ContainedTaskRunError<R::Error>> {
        if self.control.execution_mode == linear::LINEAR_STEPS {
            return self.recognize_gate_entry(runtime);
        }
        let pages = self
            .navigation_entry_pages()
            .ok_or_else(entry_pages_missing)?;
        let pages = pages.iter().map(String::as_str).collect::<Vec<_>>();
        self.recognize_entry_window(runtime, &pages)
    }

    /// Workflow #336 L2b: after a prerequisite package ran, frames of the gate entry
    /// ([`Self::gate_entry_pages`]: the first step's page; Workflow #373 NAV-3a, a page-graph
    /// package's whole entry) are recognized one at a time, every capture interval of this
    /// package, until a page passes or `budget` is spent. The wait keeps its own timing context
    /// of `origin` (each capture at the `CapturePage` boundary, each sleep at
    /// `PageRecognitionWait`); the run's `observe_task_timing` is not called. `layer` names the
    /// gate layer in the failure detail. `return_home` names the return-home package that ran
    /// (Workflow #336 L2c): the failure is then `contained_task_return_home_entry_unmatched` and
    /// its detail names that package.
    pub fn await_gate_entry<R: ContainedTaskRuntime>(
        &self,
        runtime: &mut R,
        budget: Duration,
        origin: actingcommand_contract::TaskTimingBudgetOrigin,
        layer: usize,
        return_home: Option<&str>,
    ) -> Result<GateEntryAwait, ContainedTaskRunError<R::Error>> {
        let entry = self.gate_entry_pages().ok_or_else(entry_pages_missing)?;
        self.await_entry_pages(runtime, &entry, budget, origin, layer, return_home)
    }

    /// Workflow #373 NAV-5 (M-373 §5.3, "到了入口"): once the navigation reached the run's entry,
    /// the package's own recheck of [`Self::navigation_entry_pages`], awaited as
    /// [`Self::await_gate_entry`] awaits a gate entry for `budget` (the package's step timeout).
    /// The caller decides the code of an unmatched entry; the wait's own failure carries the
    /// spent budget.
    pub fn await_navigation_entry<R: ContainedTaskRuntime>(
        &self,
        runtime: &mut R,
        budget: Duration,
        origin: actingcommand_contract::TaskTimingBudgetOrigin,
    ) -> Result<GateEntryAwait, ContainedTaskRunError<R::Error>> {
        let entry = self
            .navigation_entry_pages()
            .ok_or_else(entry_pages_missing)?;
        self.await_entry_pages(runtime, &entry, budget, origin, 0, None)
    }

    /// The wait of [`Self::await_gate_entry`] over the entry `entry`.
    fn await_entry_pages<R: ContainedTaskRuntime>(
        &self,
        runtime: &mut R,
        entry: &[String],
        budget: Duration,
        origin: actingcommand_contract::TaskTimingBudgetOrigin,
        layer: usize,
        return_home: Option<&str>,
    ) -> Result<GateEntryAwait, ContainedTaskRunError<R::Error>> {
        let pages = entry.iter().map(String::as_str).collect::<Vec<_>>();
        // The detail names the one page, or (Workflow #373 NAV-3a) every page of an entry set.
        let required = match pages.as_slice() {
            [page] => format!("required_page={page}"),
            _ => format!("required_pages={}", pages.join(",")),
        };
        let interval = Duration::from_millis(self.control.capture_interval().milliseconds);
        // #385 P-k (performance model v1.4.2 §5.3): the wait's limits are budget time; it
        // starts before the `step_pacing()` answer, at the factor 1000.
        let mut started = budget_now(runtime, PaceClock::UNPACED);
        // Workflow #386 SR-1 (scheduling model §2.1): the observation window opens on the
        // observation clock; a sampling timeout is observed again in a new window.
        let pacing = runtime
            .step_pacing()
            .map_err(ContainedTaskRunError::operation::<R>)?;
        // PERF-B1 (R2): no capture of a package that declares an interval above the ceiling.
        self.check_declared_intervals(pacing)?;
        let pace = paced_step(runtime, PaceClock::UNPACED, pacing)?;
        let mut retries = SampleRetries::new(pacing, ExecutionKernelLocation::ObservationEntry);
        let mut rounds = ExtraRounds::of(pacing);
        let mut window_started = budget_observation_now(runtime, pace);
        let mut timing =
            ContainedTaskTimingContext::new(window_started, window_started + budget, origin)
                .with_pace(pace);
        loop {
            let boundary = actingcommand_contract::TaskTimingBoundary::CapturePage;
            let identity = runtime.task_boundary_identity(boundary);
            let capture_started = runtime.monotonic_now();
            let matched = self.recognize_entry_pages_frame(runtime, &pages, timing);
            let capture_ended = runtime.monotonic_now();
            if self.evaluator.pack().target_consensus.is_empty() {
                runtime.observe_task_boundary(ContainedTaskBoundaryTiming {
                    boundary,
                    identity,
                    context: timing,
                    started: capture_started,
                    ended: capture_ended,
                    succeeded: matched.is_ok(),
                });
            }
            let scene = match matched {
                Ok(EntryFrame::Matched(page)) => {
                    return Ok(GateEntryAwait {
                        timing,
                        matched: Some(page),
                        unmatched: None,
                    });
                }
                Ok(EntryFrame::Unmatched(scene)) => Some(scene),
                // Workflow #479 IOS-BLACK (since 0.12.135; `contracts/device-binding.md`, "The
                // black picture"): a capture that saw no picture (an all-black picture its backend
                // refused as no frame) is a frame on which no page of the entry matched, with no
                // scene to offer. Fix round 1 (ruling 6): the observation's first capture only.
                Err(observation) if observation.no_picture => None,
                Err(observation) => {
                    retries.retry(runtime, observation.into(), budget)?;
                    started = budget_now(runtime, pace);
                    window_started = budget_observation_now(runtime, pace);
                    timing = ContainedTaskTimingContext::new(
                        window_started,
                        window_started + budget,
                        origin,
                    )
                    .with_pace(pace);
                    continue;
                }
            };
            // Workflow #373 NAV-6 (§6.2): the wait's budget is paused while a shared interrupt
            // page is handled.
            let paused = match &scene {
                Some(scene) => self.offer_shared_interrupt(runtime, scene)?,
                None => None,
            };
            if let Some(paused) = paused {
                let paused = pace.budget_span(paused);
                started += paused;
                window_started += paused;
                timing = ContainedTaskTimingContext::new(
                    window_started,
                    window_started + budget,
                    origin,
                )
                .with_pace(pace);
                continue;
            }
            let mut elapsed = budget_elapsed_since(runtime, pace, started);
            // #385 P-k (§5.4 item 1): another round of the same length, captures only.
            if elapsed >= budget && rounds.another(runtime, None) {
                started = budget_now(runtime, pace);
                window_started = budget_observation_now(runtime, pace);
                timing = ContainedTaskTimingContext::new(
                    window_started,
                    window_started + budget,
                    origin,
                )
                .with_pace(pace);
                elapsed = Duration::ZERO;
            }
            if elapsed >= budget {
                let (code, return_home) = match return_home {
                    Some(package_id) => (
                        RETURN_HOME_ENTRY_UNMATCHED,
                        format!(" return_home={package_id}"),
                    ),
                    None => (PREREQUISITE_ENTRY_UNMATCHED, String::new()),
                };
                return Ok(GateEntryAwait {
                    timing,
                    matched: None,
                    unmatched: Some(
                        ContainedTaskError::with_detail(
                            code,
                            format!(
                                "layer={layer} package_id={} {required}{return_home}",
                                self.package_label()
                            ),
                        )
                        .with_timing(Some(TaskTimingFailure {
                            scope: TaskTimingScope::PageRecognition,
                            stage: TaskTimingStage::EntryRecognition,
                            elapsed_ms: elapsed.as_millis() as u64,
                            limit_ms: budget.as_millis() as u64,
                            required_delay_ms: None,
                        })),
                    ),
                });
            }
            let boundary = actingcommand_contract::TaskTimingBoundary::PageRecognitionWait;
            let identity = runtime.task_boundary_identity(boundary);
            let wait_started = runtime.monotonic_now();
            pace_pause(runtime, pace, interval.min(budget.saturating_sub(elapsed)));
            let wait_ended = runtime.monotonic_now();
            runtime.observe_task_boundary(ContainedTaskBoundaryTiming {
                boundary,
                identity,
                context: timing,
                started: wait_started,
                ended: wait_ended,
                succeeded: true,
            });
        }
    }

    /// Entry checks retain one caller-owned deadline across all samples and wait iterations.
    fn recognize_entry_frame<R: ContainedTaskRuntime>(
        &self,
        runtime: &mut R,
        page: &str,
        timing: ContainedTaskTimingContext,
    ) -> Result<EntryFrame, ContainedTaskRunError<R::Error>> {
        self.recognize_entry_pages_frame(runtime, &[page], timing)
            .map_err(ContainedTaskRunError::from)
    }

    /// One entry frame evaluated against the required entry pages only (Workflow #373 NAV-3b):
    /// the one page that matched, the frame's scene when none did (Workflow #373 NAV-6), and
    /// `contained_task_recognition_conflict` when more than one did. A single page keeps the
    /// single-page evaluation. Workflow #479 IOS-BLACK fix round 1 (the coordinator's ruling 6 of
    /// 12-05): one observation, its failure marked when its first capture saw no picture
    /// ([`FirstCapture`]).
    fn recognize_entry_pages_frame<R: ContainedTaskRuntime>(
        &self,
        runtime: &mut R,
        pages: &[&str],
        timing: ContainedTaskTimingContext,
    ) -> Result<EntryFrame, ObservationFailure<R::Error>> {
        if !self.evaluator.pack().target_consensus.is_empty() {
            return self
                .capture_frame_gated(
                    runtime,
                    None,
                    None,
                    timing,
                    Some(PageCandidates::Exclusive(pages)),
                    Some(timing.deadline()),
                    None,
                    None,
                )
                .map(|observation| match observation {
                    Ok(observation) => EntryFrame::Matched(observation.page_label),
                    Err(scene) => EntryFrame::Unmatched(scene),
                });
        }
        let mut first = FirstCapture::default();
        let recognized = self.recognize_entry_single_frame(runtime, pages, &mut first);
        recognized.map_err(|failure| first.failed(failure))
    }

    /// [`Self::recognize_entry_pages_frame`] of a pack without target consensus: one frame, its
    /// capture made through `first`.
    fn recognize_entry_single_frame<R: ContainedTaskRuntime>(
        &self,
        runtime: &mut R,
        pages: &[&str],
        first: &mut FirstCapture,
    ) -> Result<EntryFrame, ContainedTaskRunError<R::Error>> {
        let frame = first.capture(runtime)?;
        self.note_capture(frame.captured_at);
        let scale = self.control.resolution.validate_frame_with(
            &frame,
            runtime.display_layout(),
            runtime.read_back_safe_insets(),
        )?;
        runtime
            .record(ContainedTaskTrace::CaptureCompleted {
                width: frame.width,
                height: frame.height,
            })
            .map_err(ContainedTaskRunError::Boundary)?;
        let candidate_pages = pages
            .iter()
            .map(|page| (*page).to_owned())
            .collect::<Vec<_>>();
        runtime
            .record(ContainedTaskTrace::RecognitionStarted {
                candidate_pages: candidate_pages.clone(),
                width: frame.width,
                height: frame.height,
            })
            .map_err(ContainedTaskRunError::Boundary)?;
        let scene = scale.scene()?;
        let [page] = pages else {
            return self.recognize_entry_set_frame(
                runtime,
                &frame,
                &scale,
                scene,
                pages,
                candidate_pages,
            );
        };
        let page = *page;
        let result = self.detector.evaluate_page(&self.evaluator, &scene, page);
        let results = Ok(vec![PageOutcome {
            index: 0,
            page_id: page.to_owned(),
            result,
        }]);
        runtime
            .record_page_evaluations("home_preflight", &results, None)
            .map_err(ContainedTaskRunError::Boundary)?;
        let evaluation = results
            .into_iter()
            .flatten()
            .next()
            .expect("single page")
            .result
            .map_err(|error| {
                // Workflow #522 S4b: a page that depends on a target its placed copy leaves unread.
                page_recognition_failure(
                    page_unresolved(&error),
                    page_evaluation_failure_code(page_failed_by_provider(&error)),
                    error.to_string(),
                )
                .with_ppocr_diagnostics(error.ppocr_diagnostics())
            })?;
        let matched = evaluation.matched;
        // Workflow #392 DA-2b-A: a declared region of the evidence is the one the scene was read
        // at, placed by its layout under a translation.
        let placed = display_gate::placed_evaluator(&self.evaluator, &scene)?;
        let targets = scale.device_targets(recognized_targets(&placed, &evaluation)?)?;
        let candidate_scores =
            recognition_candidate_scores(std::slice::from_ref(&evaluation), &candidate_pages);
        runtime
            .record(ContainedTaskTrace::RecognitionCompleted {
                candidate_pages,
                page_label: matched.then(|| page.to_owned()),
                width: frame.width,
                height: frame.height,
                targets,
                candidate_scores,
            })
            .map_err(ContainedTaskRunError::Boundary)?;
        Ok(if matched {
            EntryFrame::Matched(page.to_owned())
        } else {
            EntryFrame::Unmatched(scene)
        })
    }

    /// Workflow #373 NAV-3b: one entry frame evaluated against the pages of an entry page set
    /// only, in one scene evaluation; more than one matched page is a recognition conflict.
    fn recognize_entry_set_frame<R: ContainedTaskRuntime>(
        &self,
        runtime: &mut R,
        frame: &Frame,
        scale: &ScaleFrame<'_>,
        scene: Scene,
        pages: &[&str],
        candidate_pages: Vec<String>,
    ) -> Result<EntryFrame, ContainedTaskRunError<R::Error>> {
        let results = {
            let context = self.evaluator.scene_context(&scene);
            self.detector
                .evaluate_pages_outcomes_in_context(&context, pages)
        };
        runtime
            .record_page_evaluations("home_preflight", &results, None)
            .map_err(ContainedTaskRunError::Boundary)?;
        let ppocr_diagnostics = match &results {
            Ok(outcomes) => outcomes
                .iter()
                .flat_map(|outcome| match &outcome.result {
                    Ok(page) => page.ppocr_diagnostics(),
                    Err(error) => error.ppocr_diagnostics(),
                })
                .collect(),
            Err(error) => error.ppocr_diagnostics(),
        };
        let failure_code = page_batch_failure_code(&results);
        // Workflow #522 S4b: a page that depends on a target its placed copy leaves unread.
        let unresolved = page_batch_unresolved(&results);
        let evaluations = results
            .map_err(|error| {
                actingcommand_page_detector::PageDetectorError::fatal(error.to_string())
                    .with_ppocr_diagnostics(error.ppocr_diagnostics())
            })
            .and_then(require_all_page_evaluations)
            .map_err(|error| {
                page_recognition_failure(unresolved, failure_code, error.to_string())
                    .with_ppocr_diagnostics(error.ppocr_diagnostics())
            })?;
        let matched_pages = evaluations
            .iter()
            .filter(|evaluation| evaluation.matched)
            .map(|evaluation| evaluation.page_id.clone())
            .collect::<Vec<_>>();
        if matched_pages.len() > 1 {
            return Err(ContainedTaskError::with_detail(
                ExecutionKernelCode::ContainedTaskRecognitionConflict.code(),
                matched_pages.join(","),
            )
            .with_ppocr_diagnostics(ppocr_diagnostics)
            .into());
        }
        let page = matched_pages.into_iter().next();
        // Workflow #392 DA-2b-A: declared regions as the scene was read at them.
        let placed = display_gate::placed_evaluator(&self.evaluator, &scene)?;
        let targets = scale.device_targets(recognized_page_targets(
            &placed,
            &evaluations,
            page.as_deref(),
            &candidate_pages,
        )?)?;
        let candidate_scores = recognition_candidate_scores(&evaluations, &candidate_pages);
        runtime
            .record(ContainedTaskTrace::RecognitionCompleted {
                candidate_pages,
                page_label: page.clone(),
                width: frame.width,
                height: frame.height,
                targets,
                candidate_scores,
            })
            .map_err(ContainedTaskRunError::Boundary)?;
        Ok(match page {
            Some(page) => EntryFrame::Matched(page),
            None => EntryFrame::Unmatched(scene),
        })
    }

    /// Workflow #373 NAV-6 (model M-373 v1.1 §6.1): offers `scene`, a frame that did not give
    /// this package what it awaited, to the runtime's shared interrupt pages, with this
    /// package's own page ids. `Some` with the time the handling took once one was handled.
    fn offer_shared_interrupt<R: ContainedTaskRuntime>(
        &self,
        runtime: &mut R,
        scene: &Scene,
    ) -> Result<Option<Duration>, ContainedTaskRunError<R::Error>> {
        self.offer_interrupt_frame(runtime, scene, false)
    }

    /// [`Self::offer_shared_interrupt`] of a transition frame of a wait (its loading pages held
    /// under `on`), which says so ([`SharedInterruptFrame::transition`]).
    fn offer_transition_interrupt<R: ContainedTaskRuntime>(
        &self,
        runtime: &mut R,
        scene: &Scene,
    ) -> Result<Option<Duration>, ContainedTaskRunError<R::Error>> {
        self.offer_interrupt_frame(runtime, scene, true)
    }

    fn offer_interrupt_frame<R: ContainedTaskRuntime>(
        &self,
        runtime: &mut R,
        scene: &Scene,
        transition: bool,
    ) -> Result<Option<Duration>, ContainedTaskRunError<R::Error>> {
        let own_pages = self.detector.page_ids().collect::<Vec<_>>();
        let started = runtime.monotonic_now();
        match runtime.shared_interrupt(SharedInterruptFrame {
            scene,
            game: &self.control.game,
            own_pages: &own_pages,
            package: self,
            transition,
        })? {
            SharedInterruptVerdict::NotHandled => Ok(None),
            SharedInterruptVerdict::Handled => Ok(Some(elapsed_since(runtime, started))),
        }
    }

    /// Workflow #463 U1, fix round 2 (rule 3): whether `scene` shows one of the runtime's shared
    /// interrupt pages that this package does not declare itself, offered as
    /// [`Self::offer_shared_interrupt`] offers it, but only recognised
    /// ([`ContainedTaskRuntime::shared_interrupt_shown`]): nothing is handled or pressed.
    /// Workflow #463 INT-1, fix round 1: or the end of the run the one page shown gives by its
    /// recognition alone ([`SharedInterruptShown::Ended`]).
    fn shown_shared_interrupt<R: ContainedTaskRuntime>(
        &self,
        runtime: &mut R,
        scene: &Scene,
    ) -> Result<SharedInterruptShown<R::Error>, ContainedTaskRunError<R::Error>> {
        let own_pages = self.detector.page_ids().collect::<Vec<_>>();
        runtime.shared_interrupt_shown(SharedInterruptFrame {
            scene,
            game: &self.control.game,
            own_pages: &own_pages,
            package: self,
            transition: false,
        })
    }

    /// Workflow #373 NAV-6: this package's pages `pages` evaluated on `scene` in one scene
    /// evaluation (one read per distinct request, REC-1), as a shared interrupt check evaluates
    /// its feature package: the ids of the pages that matched, in `pages` order. An evaluation
    /// error is `contained_task_recognition_failed`, or `contained_task_vision_provider_failed`
    /// when the vision provider failed (Workflow #387 D1c-G). Workflow #522 S4b: a page that could
    /// match but depends on a target the scene's placed copy leaves unread is
    /// `display_map_unresolved` with that target's values, when no page failed otherwise.
    pub fn matching_pages_on_scene(
        &self,
        scene: &Scene,
        pages: &[&str],
    ) -> Result<Vec<String>, ContainedTaskError> {
        Ok(self
            .page_evaluations_on_scene(scene, pages)?
            .into_iter()
            .filter(|evaluation| evaluation.matched)
            .map(|evaluation| evaluation.page_id)
            .collect())
    }

    /// The evaluations [`Self::matching_pages_on_scene`] takes the matched pages from, matched or
    /// not, in `pages` order, or its error.
    fn page_evaluations_on_scene(
        &self,
        scene: &Scene,
        pages: &[&str],
    ) -> Result<Vec<PageEvaluation>, ContainedTaskError> {
        let results = {
            let context = self.evaluator.scene_context(scene);
            self.detector
                .evaluate_pages_outcomes_in_context(&context, pages)
        };
        let failure_code = page_batch_failure_code(&results);
        let unresolved = page_batch_unresolved(&results);
        let timed_out = page_batch_timed_out(&results);
        results
            .map_err(|error| {
                actingcommand_page_detector::PageDetectorError::fatal(error.to_string())
                    .with_ppocr_diagnostics(error.ppocr_diagnostics())
            })
            .and_then(require_all_page_evaluations)
            .map_err(|error| {
                let mut failure =
                    page_recognition_failure(unresolved, failure_code, error.to_string())
                        .with_ppocr_diagnostics(error.ppocr_diagnostics());
                failure.provider_timed_out = timed_out;
                failure
            })
    }

    /// #411 A56 (P10): the pages a run of this package that the host starts itself recognises at
    /// its entry that `frame` shows: the pages of its entry ([`Self::navigation_entry_pages`]: its
    /// declared `entry_page`, one page or an entry page set, or a `linear_steps` package's first
    /// step page) it matches; LADDER-ANY (the coordinator's ruling of 12-10): for a page-graph
    /// package whose `entry_page` is `any` and whose run looks before it acts, the one page of the
    /// package it matches, as that run's first wait for any page of the package recognises it
    /// (every page of the package, in one scene evaluation; more than one matched page is that
    /// wait's `contained_task_recognition_conflict`). The frame goes through the display adapter's
    /// frame gate under the game's declaration `layout` (`None` without one), as every frame the
    /// kernel recognises, and the pages are evaluated on its scale frame in one scene evaluation
    /// ([`Self::matching_pages_on_scene`]). Empty, the frame untouched, for a package whose run
    /// recognises no page before it acts or has no entry to recognise
    /// ([`Self::recognises_entry_on_frame`]). A frame the gate refuses, or an evaluation error, is
    /// its refusal.
    pub fn entry_pages_on_frame(
        &self,
        frame: &Frame,
        layout: Option<&StandardPackDisplayLayout>,
    ) -> Result<Vec<String>, ContainedTaskError> {
        let Some(entry) = self.entry_recognition() else {
            return Ok(Vec::new());
        };
        let scale = self.control.resolution.validate_frame(frame, layout)?;
        let scene = scale.scene()?;
        match entry {
            EntryRecognition::Listed(pages) => {
                let pages = pages.iter().map(String::as_str).collect::<Vec<_>>();
                self.matching_pages_on_scene(&scene, &pages)
            }
            EntryRecognition::AnyPage => {
                let matched = self.matching_pages_on_scene(&scene, &self.page_ids())?;
                if matched.len() > 1 {
                    return Err(ContainedTaskError::with_detail(
                        ExecutionKernelCode::ContainedTaskRecognitionConflict.code(),
                        matched.join(","),
                    ));
                }
                Ok(matched)
            }
        }
    }

    /// LADDER-ANY (the coordinator's ruling of 12-10): whether [`Self::entry_pages_on_frame`]
    /// compares a frame with this package at all: its entry lists a page, or it is a page-graph
    /// package whose `entry_page` is `any` and whose run, started by the host, looks before it
    /// acts. `false` for a package whose run acts before it looks (a `linear_steps` package whose
    /// first step starts from `any`, a page-graph application entry, R24) and for a page-graph
    /// package without `entry_page`.
    pub fn recognises_entry_on_frame(&self) -> bool {
        self.entry_recognition().is_some()
    }

    /// LADDER-ANY: what a run of this package that the host starts itself
    /// ([`Self::run_host_package`]) recognises its entry by. A page-graph package whose
    /// `entry_page` is `any` first waits for any page of the package (`capture_until_page`), unless
    /// its first operation is a `from: "any"` application effect, which such a run takes before
    /// any capture ([`Self::has_graph_application_entry`]).
    fn entry_recognition(&self) -> Option<EntryRecognition> {
        if let Some(pages) = self.navigation_entry_pages() {
            return Some(EntryRecognition::Listed(pages));
        }
        (self.control.execution_mode != linear::LINEAR_STEPS
            && self.has_application_entry()
            && !self.has_graph_application_entry())
        .then_some(EntryRecognition::AnyPage)
    }

    /// Workflow #373 NAV-5 (M-373 §5.2 item 1, §5.3 item 4): one new frame for a locate or a
    /// hop's check, of this package's resolution (the feature package's, which is the run's):
    /// captured at the `CapturePage` boundary of the window that started at `window_started`
    /// with `budget` of `origin`, its `CaptureCompleted` recorded, its scene returned for
    /// [`Self::matching_pages_on_scene`].
    pub fn capture_scene<R: ContainedTaskRuntime>(
        &self,
        runtime: &mut R,
        window_started: Instant,
        budget: Duration,
        origin: actingcommand_contract::TaskTimingBudgetOrigin,
    ) -> Result<Scene, ContainedTaskRunError<R::Error>> {
        let timing =
            ContainedTaskTimingContext::new(window_started, window_started + budget, origin);
        let boundary = actingcommand_contract::TaskTimingBoundary::CapturePage;
        let identity = runtime.task_boundary_identity(boundary);
        let started = runtime.monotonic_now();
        let captured = self.capture_scene_frame(runtime);
        let ended = runtime.monotonic_now();
        runtime.observe_task_boundary(ContainedTaskBoundaryTiming {
            boundary,
            identity,
            context: timing,
            started,
            ended,
            succeeded: captured.is_ok(),
        });
        captured
    }

    fn capture_scene_frame<R: ContainedTaskRuntime>(
        &self,
        runtime: &mut R,
    ) -> Result<Scene, ContainedTaskRunError<R::Error>> {
        let frame = runtime
            .capture()
            .map_err(ContainedTaskRunError::operation::<R>)?;
        let scale = self.control.resolution.validate_frame_with(
            &frame,
            runtime.display_layout(),
            runtime.read_back_safe_insets(),
        )?;
        runtime
            .record(ContainedTaskTrace::CaptureCompleted {
                width: frame.width,
                height: frame.height,
            })
            .map_err(ContainedTaskRunError::Boundary)?;
        Ok(scale.scene()?)
    }

    /// Workflow #373 NAV-6: this package's page ids.
    pub fn page_ids(&self) -> Vec<&str> {
        self.detector.page_ids().collect()
    }

    /// Workflow #428 CFL-2: each OCR target of this package's recognition pack that reads on its
    /// own, beside a layout's shared read it would take its text from, because its chain differs
    /// from the read's: the target and the shared read's pointer in the recognition pack.
    pub fn preprocess_divergences(&self) -> Vec<(String, String)> {
        self.evaluator
            .pack()
            .preprocess_divergences()
            .into_iter()
            .map(|(layout, target_id)| {
                (target_id, format!("/candidate_layouts/{layout}/shared_ocr"))
            })
            .collect()
    }

    /// Workflow #453 S8: the models this package's recognition pack names, the `(model_ref,
    /// model_sha256)` of each OCR and NN target once, in byte order of the reference, then of the
    /// identity. A layout's shared OCR read names no other model: the pack's own check holds that
    /// it serves at least one OCR target of its model.
    pub fn recognition_models(&self) -> Vec<(String, String)> {
        self.evaluator
            .pack()
            .targets
            .iter()
            .filter_map(|target| match target {
                RecognitionTarget::Ocr(target) => Some((&target.model_ref, &target.model_sha256)),
                RecognitionTarget::Nn(target) => Some((&target.model_ref, &target.model_sha256)),
                _ => None,
            })
            .map(|(model_ref, model_sha256)| (model_ref.clone(), model_sha256.clone()))
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect()
    }

    /// Realtime S1 (the tools' check of the package a server of a game root's `realtime.json`
    /// names): each recognition target of this package's recognition pack by id, with the box it
    /// gives a realtime click to press ([`realtime_target_box`]; Realtime S3 fix round 1, the one
    /// judgement the Runtime's judgement of a frame reads too).
    pub fn recognition_target_boxes(&self) -> BTreeMap<String, RealtimeTargetBox> {
        self.evaluator
            .pack()
            .targets
            .iter()
            .map(|target| {
                (
                    recognition_target_id(target).to_owned(),
                    realtime_target_box(target),
                )
            })
            .collect()
    }

    /// Realtime S1: the frames one recognition of this package takes, its target consensus's
    /// largest count; 1 without a target consensus.
    pub fn target_sample_frames(&self) -> usize {
        self.evaluator.target_sample_frames()
    }

    /// Workflow #373 NAV-6: whether this package's declared `entry_page` holds `page` (a page id
    /// without the game prefix): the page itself or a page of its entry page set; `any` holds
    /// none.
    pub fn entry_holds_page(&self, page: &str) -> bool {
        self.declared_entry_page_anchors()
            .iter()
            .any(|entry| entry == page)
    }

    /// Workflow #373 NAV-T: the pages [`Self::entry_holds_page`] holds, ids without the game
    /// prefix: the declared `entry_page`, or the pages of its set; `any` none.
    pub(crate) fn declared_entry_page_anchors(&self) -> Vec<String> {
        let entries = match &self.program.entry_page {
            Some(EntryPageDeclaration::Page(entry)) => std::slice::from_ref(entry),
            Some(EntryPageDeclaration::Set(entries)) => entries.as_slice(),
            None => &[],
        };
        entries
            .iter()
            .filter(|entry| entry.as_str() != linear::ANY_PAGE)
            .map(|entry| crate::canonical_page_anchor(&self.control.game, entry))
            .collect()
    }

    pub const fn entry_count(&self) -> usize {
        self.entry_count
    }

    pub const fn task_count(&self) -> usize {
        self.task_count
    }

    /// #479 TPL-ALLOW (`contracts/runtime-config.md`, "Template allowance"): the same task judging
    /// every template comparison of its runs and its page reads under `allowance`, the template
    /// allowance of the instance it is prepared for: its pages' targets (required and forbidden
    /// alike), its checks, its guards, its waits and its scans' layouts, through its one
    /// evaluator. The runtime that prepares the task for an instance sets it once, before the
    /// task runs; [`TemplateAllowance::NONE`] judges as before, bit for bit.
    pub fn with_template_allowance(mut self, allowance: TemplateAllowance) -> Self {
        self.evaluator = self.evaluator.with_template_allowance(allowance);
        self
    }

    /// #479 TPL-ALLOW: the template allowance this task judges under.
    pub fn template_allowance(&self) -> TemplateAllowance {
        self.evaluator.template_allowance()
    }

    /// Workflow #392 DA-V (`contracts/runtime-config.md`, "Template variants"): the same task
    /// reading its templates for the instance it is prepared for, which names `variants` in order:
    /// each template from the first variant of the package that holds an image of it, else from
    /// its own path, through its one evaluator (its pages, checks, guards, waits and scans'
    /// layouts alike). The runtime that prepares the task for an instance sets them once, before the
    /// task runs; with none it reads as before, byte for byte.
    pub fn with_template_variants(mut self, variants: &[String]) -> Self {
        self.evaluator = self.evaluator.with_template_variants(variants);
        self
    }

    /// Workflow #392 DA-V: the variant the template target `target_id` of this task's package is
    /// read from; `None` for one read at its own path.
    pub fn template_variant(&self, target_id: &str) -> Option<&str> {
        self.evaluator.template_variant(target_id)
    }

    /// Workflow #392 RM-1 (`contracts/runtime-config.md`, "A second comparison on a resampled
    /// frame"): the same task with the second comparison on a frame the gate resampled on
    /// (`true`, the evaluator's default) or off, through its one evaluator
    /// (`RecognitionEvaluator::with_smoothed_retry`). The runtime that prepares the task sets it
    /// from the configuration in effect, before the task runs; off, it judges as before, byte for
    /// byte.
    pub fn with_smoothed_retry(mut self, enabled: bool) -> Self {
        self.evaluator = self.evaluator.with_smoothed_retry(enabled);
        self
    }

    /// Workflow #392 RM-1: whether this task compares a second time on a resampled frame.
    pub fn smoothed_retry(&self) -> bool {
        self.evaluator.smoothed_retry()
    }

    pub fn run<R: ContainedTaskRuntime>(
        &self,
        runtime: &mut R,
    ) -> Result<ContainedTaskOutcome, ContainedTaskRunError<R::Error>> {
        self.run_with_options(runtime, ContainedTaskRunOptions::default())
    }

    /// Workflow #384 D2-S2 (model §3.4): runs the package for the requested key set `keys`. The
    /// run reads only the marks of those keys, and a linear package whose path returns to its
    /// entry page runs only the segments that reach a page marking one of them. A run without a
    /// key set ([`Self::run`]) reads every mark and runs every segment.
    pub fn run_for_reading_keys<R: ContainedTaskRuntime>(
        &self,
        runtime: &mut R,
        keys: &BTreeSet<String>,
    ) -> Result<ContainedTaskOutcome, ContainedTaskRunError<R::Error>> {
        self.run_with_reading_keys(
            runtime,
            ContainedTaskRunOptions::default(),
            Some(keys),
            &mut None,
        )
    }

    pub(crate) fn run_with_options<R: ContainedTaskRuntime>(
        &self,
        runtime: &mut R,
        options: ContainedTaskRunOptions,
    ) -> Result<ContainedTaskOutcome, ContainedTaskRunError<R::Error>> {
        self.run_with_reading_keys(runtime, options, None, &mut None)
    }

    /// #412 Lab B-3: `declared_end` receives how a declared operation's run ended after its one
    /// step ([`Self::run_declared_operation`]); every other run leaves it `None`.
    fn run_with_reading_keys<R: ContainedTaskRuntime>(
        &self,
        runtime: &mut R,
        options: ContainedTaskRunOptions,
        reading_keys: Option<&BTreeSet<String>>,
        declared_end: &mut Option<DeclaredOperationOutcome>,
    ) -> Result<ContainedTaskOutcome, ContainedTaskRunError<R::Error>> {
        runtime.update_run_progress(0);
        runtime
            .record(ContainedTaskTrace::PackageAdmitted {
                task_label: self.task_label().to_string(),
                package_label: self.package_label().to_string(),
            })
            .map_err(ContainedTaskRunError::Boundary)?;
        runtime
            .record(ContainedTaskTrace::RunStarted)
            .map_err(ContainedTaskRunError::Boundary)?;

        let step_timeout = Duration::from_millis(self.control.step_timeout().milliseconds);
        let task_timeout = Duration::from_millis(self.control.task_timeout().milliseconds);
        let started = runtime.monotonic_now();
        let post_admission_ocr = match options.post_admission_ocr {
            PostAdmissionOcrExecution::Enabled => self.post_admission_ocr.as_ref(),
            PostAdmissionOcrExecution::DisabledForOfflineSimulation => None,
        };
        let mut ocr_collector = PostAdmissionOcrCollector::new(post_admission_ocr);
        // Workflow #450 FL-1b: no frame of this run captured yet.
        self.program.field_lists.run_started();
        if matches!(
            options.post_admission_ocr,
            PostAdmissionOcrExecution::Enabled
        ) {
            ocr_collector.fields = self.post_admission_fields.as_ref();
            // Workflow #450 FL-1b: the package's own run reads its field lists; a bound recovery
            // entry, `recognize_only` and a declared operation's one step (#412 Lab B-3) take
            // none.
            let lists = self.program.field_lists.prepared();
            if options.entry == ContainedTaskEntry::Ordinary
                && options.declared.is_none()
                && self.control.execution_mode != "recognize_only"
                && !lists.is_empty()
            {
                ocr_collector.field_lists = Some(field_list::FieldListRelay::new(lists));
            }
            // Workflow #384 D2-S3: the relay also confirms the task's adjustments.
            if options.entry == ContainedTaskEntry::Ordinary
                && (self.program.resource_readings.is_some()
                    || self.program.resource_adjustments.is_some())
            {
                ocr_collector.reading_relay = Some(readings::ReadingRelay::new(
                    self.program
                        .resource_readings
                        .as_deref()
                        .unwrap_or_default(),
                    self.program
                        .resource_adjustments
                        .as_deref()
                        .unwrap_or_default(),
                    reading_keys,
                ));
            }
        }
        let result = self.run_with_collector(
            runtime,
            &mut ocr_collector,
            step_timeout,
            task_timeout,
            started,
            options,
            declared_end,
        );
        // Task and owner-classified nonfatal operation failures retain parsed facts.
        // Record failures and fatal/unknown operation failures forbid another write.
        if matches!(
            &result,
            Err(ContainedTaskRunError::Task(_) | ContainedTaskRunError::NonfatalOperation(_))
        ) && ocr_collector.frames_collected > 0
            && !ocr_collector.fields_report_recorded
            && let Some(report) = ocr_collector.fields_report()
        {
            runtime
                .record(ContainedTaskTrace::PostAdmissionOcrFields { report })
                .map_err(ContainedTaskRunError::Boundary)?;
        }
        result
    }

    /// Workflow #390 EXEC-3 (FCM E-02): runs the package as a run the host starts itself (a
    /// startup package, a recovery ladder rung). A page-graph application entry package (its
    /// `entry_page` `"any"`, its first operation a `from: "any"` application effect) begins
    /// with that effect, before any capture, as a `linear_steps` application entry does (R24):
    /// a page already shown does not skip it. Every other package runs as [`Self::run`] runs it.
    pub fn run_host_package<R: ContainedTaskRuntime>(
        &self,
        runtime: &mut R,
    ) -> Result<ContainedTaskOutcome, ContainedTaskRunError<R::Error>> {
        self.run_with_options(
            runtime,
            ContainedTaskRunOptions {
                application_entry: ApplicationEntryRun::First,
                ..ContainedTaskRunOptions::default()
            },
        )
    }

    /// Executes a compatible, already hash-admitted entry recovery package.
    pub fn run_entry_recovery<R: ContainedTaskRuntime>(
        &self,
        runtime: &mut R,
    ) -> Result<ContainedTaskOutcome, ContainedTaskRunError<R::Error>> {
        if !self.is_entry_recovery_compatible() {
            return Err(ContainedTaskError::new(
                SharedCode::ContainedTaskHomeRecoveryPackageIncompatible.code(),
            )
            .into());
        }
        self.run_with_options(
            runtime,
            ContainedTaskRunOptions {
                entry: ContainedTaskEntry::BoundRecovery,
                ..ContainedTaskRunOptions::default()
            },
        )
    }

    /// Workflow #336 L2b: executes an already admitted prerequisite package of a `linear_steps`
    /// package, entered as a bound recovery package is (`EntryRecovery` budget origin, no home
    /// entry check, no resource readings).
    pub fn run_as_prerequisite<R: ContainedTaskRuntime>(
        &self,
        runtime: &mut R,
    ) -> Result<ContainedTaskOutcome, ContainedTaskRunError<R::Error>> {
        if !self.is_prerequisite_compatible() {
            return Err(ContainedTaskError::new(
                SharedCode::ContainedTaskPrerequisiteIncompatible.code(),
            )
            .into());
        }
        self.run_with_options(
            runtime,
            ContainedTaskRunOptions {
                entry: ContainedTaskEntry::BoundRecovery,
                ..ContainedTaskRunOptions::default()
            },
        )
    }

    /// Workflow #373 NAV-5 (wave-17 ruling 1, the open point of Workflow #390 EXEC-3 ruling 2):
    /// a step of a navigation recovery chain is a run the host starts itself, entered as
    /// [`Self::run_as_prerequisite`] enters a layer, with the option of a startup package and a
    /// ladder rung ([`Self::run_host_package`]): a page-graph application entry (its
    /// `entry_page` `"any"`, its first operation a `from: "any"` application effect) begins with
    /// that effect, before any capture.
    pub fn run_as_host_layer<R: ContainedTaskRuntime>(
        &self,
        runtime: &mut R,
    ) -> Result<ContainedTaskOutcome, ContainedTaskRunError<R::Error>> {
        if !self.is_prerequisite_compatible() {
            return Err(ContainedTaskError::new(
                SharedCode::ContainedTaskPrerequisiteIncompatible.code(),
            )
            .into());
        }
        self.run_with_options(
            runtime,
            ContainedTaskRunOptions {
                entry: ContainedTaskEntry::BoundRecovery,
                application_entry: ApplicationEntryRun::First,
                ..ContainedTaskRunOptions::default()
            },
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn run_with_collector<R: ContainedTaskRuntime>(
        &self,
        runtime: &mut R,
        ocr_collector: &mut PostAdmissionOcrCollector<'_>,
        step_timeout: Duration,
        task_timeout: Duration,
        started: Instant,
        options: ContainedTaskRunOptions,
        declared_end: &mut Option<DeclaredOperationOutcome>,
    ) -> Result<ContainedTaskOutcome, ContainedTaskRunError<R::Error>> {
        let entry = options.entry;
        // #412 Lab B-3 (design §2.1): a declared operation's run executes that operation alone.
        let declared = options.declared;
        let capture_interval = Duration::from_millis(self.control.capture_interval().milliseconds);
        let task_deadline = started + task_timeout;
        // #385 P-k (performance model v1.4.2 §5.3): the run's budget clock rides on its timing
        // context; `started` precedes the first `step_pacing()` answer, so it and the task
        // deadline are budget instants at the factor 1000.
        let mut observation_timing = ContainedTaskTimingContext::new(
            started,
            task_deadline,
            match entry {
                ContainedTaskEntry::Ordinary => {
                    actingcommand_contract::TaskTimingBudgetOrigin::Task
                }
                ContainedTaskEntry::BoundRecovery => {
                    actingcommand_contract::TaskTimingBudgetOrigin::EntryRecovery
                }
            },
        );
        runtime.observe_task_timing(observation_timing);
        // #412 Lab B-3: a declared operation's run dispatches no other operation, and admission
        // refuses an application effect as the declared one.
        if declared.is_none()
            && self
                .program
                .operations
                .iter()
                .any(|operation| operation.application.is_some())
            && self.control.execution_mode != "recognize_only"
            && !runtime.supports_application_effect()
        {
            return Err(ContainedTaskError::new(
                SharedCode::ApplicationEffectRequiresAssignedApplication.code(),
            )
            .into());
        }
        // STORE-FG-1 (design §2.3, §2.7): only the package's own run asks for its store, never a
        // layer or a recovery entry (entry `BoundRecovery`) and never a declared operation's run (a
        // Lab operation); it asks the runtime once, here, before any capture or input.
        if entry == ContainedTaskEntry::Ordinary
            && declared.is_none()
            && let Some(store_update) = &self.control.store_update
        {
            runtime
                .admit_store_foreground(&store_update.store_application_id)
                .map_err(ContainedTaskRunError::operation::<R>)?;
        }
        // Workflow #386 SR-1 (scheduling model §2.1 item 4): the pacing of the run's first
        // observations; every step takes its own at its start.
        let mut pacing = runtime
            .step_pacing()
            .map_err(ContainedTaskRunError::operation::<R>)?;
        // PERF-B1 (R2): the run captures nothing of a package that declares a capture interval
        // above the ceiling in effect at its start.
        self.check_declared_intervals(pacing)?;
        observation_timing = observation_timing
            .with_pace(paced_step(runtime, observation_timing.pace(), pacing)?)
            .with_scan_margin(pacing.scan_margin_milli);
        if self.control.execution_mode == linear::LINEAR_STEPS {
            // Workflow #336: the admitted step plan, resolved again from the admitted program.
            let plan = self
                .program
                .validate_linear(&self.control, &self.detector)?;
            // Workflow #463 KP-1 (`contracts/linear-steps.md`, "Key steps"): a key the instance's
            // input cannot send refuses the run here, before any capture, input or effect intent.
            self.refuse_unsendable_key(runtime, &plan)?;
            // Workflow #501 S3 (`contracts/linear-steps.md`, "External steps", K4): so does a
            // runner the runtime's configuration does not name.
            self.refuse_unknown_runner(runtime, &plan)?;
            // Workflow #506 S4 (`contracts/linear-steps.md`, "The maximum"): a press of a dialog's
            // maximum in a run whose spending something may bound refuses the run here, before any
            // capture, input or effect intent.
            self.refuse_maximum_press(runtime)?;
            return self.run_linear_steps(
                runtime,
                ocr_collector,
                &plan,
                linear::LinearRun {
                    step_timeout,
                    capture_interval,
                    timing: observation_timing,
                    pacing,
                    // Workflow #463 U1: a task's own run, not a layer's, a recovery entry's or a
                    // run the host starts itself (a startup package, a ladder rung). Fix round 2
                    // (rule 5): a run the host starts itself also enters here as an ordinary run
                    // when its package has an entry page or a prerequisite, so the runtime says.
                    own_task_run: entry == ContainedTaskEntry::Ordinary
                        && options.application_entry == ApplicationEntryRun::AfterInitialFrame
                        && !runtime.host_started_run(),
                    // Workflow #463 U1b: the code an unrecorded verdict ends with, as the
                    // runtime tells it.
                    unrecorded_end: runtime.unrecorded_screen_end(),
                    restart_segment: false,
                    after_application: false,
                },
            );
        }
        // #412 Lab B-3 (design §2.1 point 2): a declared operation's run has no application entry
        // and no required entry: it always waits for a page of the package first.
        let initial_application = self.program.operations.first().filter(|operation| {
            declared.is_none()
                && operation.from == "any"
                && operation.application.is_some()
                && self.control.execution_mode != "recognize_only"
        });
        // Workflow #390 EXEC-3 (FCM E-02, R24): in a run the host starts itself, a page-graph
        // application entry runs its effect before any capture; the arrival wait after the
        // effect takes the run's first frame.
        let application_first = options.application_entry == ApplicationEntryRun::First
            && initial_application.is_some()
            && self.has_graph_application_entry();
        let consensus = !self.evaluator.pack().target_consensus.is_empty();
        let entry_timing = |now: Instant| {
            if consensus {
                observation_timing.with_deadline(now + step_timeout)
            } else {
                observation_timing
            }
        };
        let required_entry = self
            .entry_page
            .as_ref()
            .filter(|_| entry == ContainedTaskEntry::Ordinary && declared.is_none());
        let mut observation = if application_first {
            None
        } else if let Some(required_entry) = required_entry {
            Some(self.await_ordinary_home_entry(
                runtime,
                ocr_collector,
                &required_entry.pages,
                step_timeout.min(task_timeout),
                capture_interval,
                observation_timing,
                pacing,
            )?)
        } else if initial_application.is_some() {
            // Workflow #386 SR-1: an entry observation whose sampling timed out is made again
            // in a new window.
            let mut retries = SampleRetries::new(pacing, ExecutionKernelLocation::ObservationEntry);
            loop {
                let timing =
                    entry_timing(budget_observation_now(runtime, observation_timing.pace()));
                match self.capture_page(runtime, ocr_collector, None, timing) {
                    Ok(observed) => break observed,
                    Err(failure) => retries.retry(runtime, failure, step_timeout)?,
                }
            }
        } else {
            Some(self.capture_until_page(
                runtime,
                ocr_collector,
                step_timeout,
                capture_interval,
                observation_timing,
                (pacing, ExecutionKernelLocation::ObservationPageWait),
            )?)
        };
        if budget_now(runtime, observation_timing.pace()) >= task_deadline {
            return Err(self
                .task_timeout_error(
                    runtime,
                    TaskTimingStage::EntryRecognition,
                    task_deadline,
                    None,
                    observation_timing.pace(),
                )
                .into());
        }
        // #412 Lab B-3 (design §2.1 point 2): a declared operation runs only from its own page.
        if let Some(declared) = declared {
            self.declared_operation_entry(declared, observation.as_ref())?;
        }
        if self.control.execution_mode == "recognize_only" {
            runtime
                .record(ContainedTaskTrace::Finalizing {
                    outcome: TaskOutcome::Success,
                })
                .map_err(ContainedTaskRunError::Boundary)?;
            return Ok(ContainedTaskOutcome {
                outcome: TaskOutcome::Success,
                final_page: observation.map(|observed| observed.page_label),
                executed_steps: 0,
                selected_scheduling_outcome: None,
                designated_effect_caps: Vec::new(),
            });
        }

        // #412 Lab B-3 (design §2.1 point 3): a declared operation's run has that operation as
        // its only candidate, no target page, stage, designated cap (no fact is read) or per-run
        // cap, and one step.
        let candidates = self
            .program
            .operations
            .iter()
            .enumerate()
            .filter(|(index, _)| declared.is_none_or(|declared| declared == *index))
            .map(|(_, operation)| RunOperationCandidate::new(&operation.id, &operation.from))
            .collect::<Result<Vec<_>, _>>()
            .map_err(|_| {
                ContainedTaskError::new(ExecutionKernelCode::ContainedTaskProgramInvalid.code())
            })?;
        let mut config = RunStateConfig::new_with_target_pages(
            &self.control.game,
            if declared.is_some() {
                Vec::new()
            } else {
                self.program.target_pages()?
            },
            self.control.stop_on_confirmation.unwrap_or(true),
            1,
            if declared.is_some() {
                1
            } else {
                self.control.max_steps.unwrap_or(DEFAULT_MAX_STEPS)
            },
        )
        .map_err(|_| {
            ContainedTaskError::new(ExecutionKernelCode::ContainedTaskProgramInvalid.code())
        })?;
        if let Some(phases) = self.program.phases.as_ref().filter(|_| declared.is_none()) {
            config = config.with_phases(
                phases.clone(),
                self.program
                    .scheduling_outcome
                    .as_ref()
                    .and_then(|outcome| outcome.designated_operation())
                    .map(str::to_owned),
            );
        }
        if declared.is_none() {
            // Workflow #390 OUT-2: the caps of a designated effect set, its fact caps read now,
            // before the run's first step.
            config = config.with_designated_effect_caps(self.designated_effect_caps(runtime)?);
            // #411 B16 part 1: the operations' per-run caps.
            config = config.with_operation_run_caps(
                self.program
                    .operations
                    .iter()
                    .filter_map(TaskOperation::run_cap)
                    .collect(),
            );
        }
        // Workflow #428 DIAG-SI: each refusal of the run's state machine below names its kind.
        let mut machine = RunStateMachine::new(config, 0)
            .map_err(|error| state_invalid(decision_problem(&error), |outcome| outcome))?;
        // Workflow #373 NAV-3b: a phased route enters at the stage its matched entry page starts.
        // Workflow #428 NAV-L1: so does a layer the host runs for another package's entry (entry
        // `BoundRecovery`) whose first observed page is one of the package's entry pages; on any
        // other page it starts at the first stage. It waits for its first page as before.
        let stage_entry = self.entry_page.as_ref().filter(|_| declared.is_none());
        if self.program.phases.is_some()
            && let Some(phase) = stage_entry
                .zip(observation.as_ref())
                .and_then(|(entry_pages, observed)| entry_pages.phase_of(&observed.page_label))
        {
            machine
                .start_at_phase(phase)
                .map_err(|error| machine_refusal(&error, &machine, None))?;
        }
        machine
            .observe_page(
                observation
                    .as_ref()
                    .map(|observed| observed.page_label.clone()),
            )
            .map_err(|error| machine_refusal(&error, &machine, None))?;
        // #411 B20: an entry page that the stage the run starts at lists in its `end_pages` ends
        // the run there before any step; `next_directive` then answers the Completed end.
        if self.program.phases.is_some() && required_entry.is_some() {
            machine
                .end_on_entry_page()
                .map_err(|error| machine_refusal(&error, &machine, None))?;
        }
        // #412 Lab B-3 (design §2.1 point 5): a declared operation's run compares no steps.
        let mut stability_tracker = StabilityTracker {
            off: declared.is_some(),
            ..StabilityTracker::default()
        };
        let mut recovery_timing = None;
        // Workflow #469 K2: what the confirmation failure whose decision asked for recovery saw,
        // for the run's `contained_task_requires_scheduler`; none for a guard's refusal.
        let mut recovery_word = None;
        // Workflow #308 SEL-L4b (S0 §1.3): the business ID each select step chose in this run,
        // which an `expect_identity` reads back.
        let mut chosen_identities: BTreeMap<String, String> = BTreeMap::new();
        // #412 Lab B-3 (design §2.1 point 4): the guard refusal a declared operation was passed
        // over on.
        let mut passed_over_refusal = None;
        // ACT-1 (§1.6): whether a failure keeps the run's later steps on their `post_delay_ms`, and
        // the operation that arrived on the settled path, until the next step sends its input.
        let mut settled_off = false;
        let mut arrived_settled: Option<String> = None;

        loop {
            // #412 Lab B-3 (design §2.1 point 4): a declared operation's run returns once its one
            // step ended. Its end goes to `declared_end`; the outcome returned with it, the run so
            // far, is not read.
            if declared.is_some() && machine.completed_steps() == 1 {
                *declared_end = Some(declared_operation::step_end(
                    &machine,
                    passed_over_refusal.take(),
                )?);
                return Ok(ContainedTaskOutcome {
                    outcome: TaskOutcome::Success,
                    final_page: machine.current_page().map(str::to_owned),
                    executed_steps: machine.completed_steps(),
                    selected_scheduling_outcome: None,
                    designated_effect_caps: Vec::new(),
                });
            }
            if budget_elapsed_since(runtime, observation_timing.pace(), started) >= task_timeout {
                return Err(self
                    .task_timeout_error(
                        runtime,
                        TaskTimingStage::Dispatch,
                        task_deadline,
                        None,
                        observation_timing.pace(),
                    )
                    .into());
            }
            let directive = if observation.is_none()
                && machine.completed_steps() == 0
                && let Some(application) = initial_application
            {
                let candidate = candidates
                    .iter()
                    .find(|candidate| candidate.id() == application.id)
                    .ok_or_else(|| {
                        ContainedTaskError::new(
                            ExecutionKernelCode::ContainedTaskOperationMissing.code(),
                        )
                    })?;
                machine
                    .initial_application_directive(candidate)
                    .map_err(|error| machine_refusal(&error, &machine, Some(candidate.id())))?
            } else {
                // Workflow #390 EXEC-1: the execution-owned transition dispatches the page's
                // candidates in order; one whose `when` does not hold on the frame is withdrawn
                // before its step starts, and the transition dispatches the next.
                loop {
                    let decision = machine.next_directive(&candidates);
                    if let Some(directive) = self.candidate_directive(
                        runtime,
                        &mut machine,
                        decision,
                        observation.as_ref(),
                    )? {
                        break directive;
                    }
                }
            };
            match directive {
                RunDirective::AwaitPage => {
                    observation = Some(self.capture_until_page(
                        runtime,
                        ocr_collector,
                        step_timeout,
                        capture_interval,
                        observation_timing,
                        (pacing, ExecutionKernelLocation::ObservationPageWait),
                    )?);
                    machine
                        .observe_page(
                            observation
                                .as_ref()
                                .map(|observed| observed.page_label.clone()),
                        )
                        .map_err(|error| machine_refusal(&error, &machine, None))?;
                }
                RunDirective::ExecuteOperation {
                    operation_id,
                    current_page: from_page,
                    step_index,
                } => {
                    runtime.update_run_progress(machine.completed_steps());
                    let operation = self
                        .program
                        .operations
                        .iter()
                        .find(|candidate| candidate.id == operation_id)
                        .ok_or_else(|| {
                            ContainedTaskError::new(
                                ExecutionKernelCode::ContainedTaskOperationMissing.code(),
                            )
                        })?;
                    let retry_policy = operation.retry_policy(
                        self.program.defaults,
                        self.control.timeout_ms.unwrap_or(DEFAULT_TASK_TIMEOUT_MS),
                    )?;
                    // Workflow #386 SR-1 (scheduling model §2.1 item 4): the step's pacing, taken
                    // once at its start.
                    pacing = runtime
                        .step_pacing()
                        .map_err(ContainedTaskRunError::operation::<R>)?;
                    // #385 P-k (performance model v1.4.2 §5.6 item 2): the step's factor holds
                    // from here until the next step's answer, whatever the runtime would answer
                    // during this step. SCAN-MEASURED: and so does its scan margin.
                    observation_timing = observation_timing
                        .with_pace(paced_step(runtime, observation_timing.pace(), pacing)?)
                        .with_scan_margin(pacing.scan_margin_milli);
                    let pace = observation_timing.pace();
                    let mut attempt = 1;
                    // ACT-2: the step's gap is asked and waited once, whatever is verified again.
                    let mut gap_taken = false;
                    'attempt: loop {
                        if budget_elapsed_since(runtime, pace, started) >= task_timeout {
                            return Err(self
                                .task_timeout_error(
                                    runtime,
                                    TaskTimingStage::Dispatch,
                                    task_deadline,
                                    None,
                                    pace,
                                )
                                .into());
                        }
                        // Workflow #308 SEL-L4b (S0 §1.7): a scan select's deadline is its
                        // `max_ms`, capped by the task's; the step timeout does not apply to it.
                        let step_window = operation
                            .scan_max_ms()
                            .map_or(step_timeout, Duration::from_millis);
                        let mut step_timing = observation_timing
                            .with_deadline(budget_observation_now(runtime, pace) + step_window);
                        let sampling_budget = selection::sampling_budget_ms(
                            operation,
                            &self.evaluator,
                            &self.detector,
                        )?;
                        runtime
                            .record(ContainedTaskTrace::StepStarted {
                                step_index,
                                operation_label: operation_id.clone(),
                                from_page: from_page.clone(),
                                phase: machine.phase_evidence(None),
                            })
                            .map_err(ContainedTaskRunError::Boundary)?;
                        // Workflow #428 S168-4: a list reading scans its page from the step's
                        // frame and records what it read; no tap and no effect record. Its moves
                        // are inputs, so it is never retried. It finishes on its page as
                        // recognized on its last viewport, completing no stage, and the run goes
                        // on there; the page's operations are chosen without it from now on.
                        if let Some(prepared) = operation.prepared_list.as_deref() {
                            // ACT-1 (§1.6): the frame the last step arrived on is not judged by a
                            // tap of this step, which settles its own first viewport.
                            arrived_settled = None;
                            let observed = observation.as_ref().ok_or_else(|| {
                                ContainedTaskError::new(SharedCode::ContainedTaskPageUnknown.code())
                            })?;
                            let last = self.read_list_step(
                                runtime,
                                operation,
                                prepared,
                                observed,
                                (step_index, step_timing),
                            )?;
                            runtime
                                .record(ContainedTaskTrace::StepFinished {
                                    step_index,
                                    operation_label: operation_id.clone(),
                                    page_label: last.page_label.clone(),
                                    phase: machine.phase_evidence(None),
                                })
                                .map_err(ContainedTaskRunError::Boundary)?;
                            machine
                                .operation_read_in_place(&operation_id, last.page_label.clone())
                                .map_err(|error| {
                                    machine_refusal(&error, &machine, Some(operation_id.as_str()))
                                })?;
                            observation = Some(last);
                            break;
                        }
                        // #411 B36/B19 (A35-S3): a wait step makes no input: no guard, no
                        // effect intent, no input and no effect record. It waits on its own page
                        // for one of its destinations in the confirmation's wait.
                        if operation.wait.is_some() {
                            match self.wait_step(
                                runtime,
                                ocr_collector,
                                operation,
                                step_index,
                                (observation_timing, pacing),
                            )? {
                                wait_step::WaitStepEnd::Keyed {
                                    page_label,
                                    outcome_key,
                                } => {
                                    return self.finish_keyed_end(
                                        runtime,
                                        ocr_collector,
                                        &mut machine,
                                        (step_index, &operation_id),
                                        page_label,
                                        outcome_key,
                                        pace,
                                    );
                                }
                                wait_step::WaitStepEnd::Reached(reached) => {
                                    observation = Some(*reached);
                                    self.expect_identity(
                                        runtime,
                                        operation,
                                        (step_index, &operation_id),
                                        &mut observation,
                                        &chosen_identities,
                                        observation_timing,
                                    )?;
                                    let reached = observation.as_ref().ok_or_else(|| {
                                        ContainedTaskError::new(
                                            SharedCode::ContainedTaskPageUnknown.code(),
                                        )
                                    })?;
                                    if let Some(reason) = self.complete_successful_step(
                                        runtime,
                                        ocr_collector,
                                        &mut machine,
                                        &mut stability_tracker,
                                        step_index,
                                        &operation_id,
                                        reached,
                                    )? {
                                        return self.finish_stability_termination(
                                            runtime,
                                            ocr_collector,
                                            &machine,
                                            reached,
                                            reason,
                                            pace,
                                        );
                                    }
                                    break;
                                }
                            }
                        }
                        // ACT-1 (§1.6): only a plain tap may take the settled path.
                        let mut tapped = false;
                        if let Some(effect) = operation.application {
                            // Slice #316-B3: no guard, no coordinate, no `task.effect_intent`;
                            // the runtime boundary records the `application.*` chain itself.
                            if budget_elapsed_since(runtime, pace, started) >= task_timeout {
                                return Err(self
                                    .task_timeout_error(
                                        runtime,
                                        TaskTimingStage::BeforeInput,
                                        task_deadline,
                                        None,
                                        pace,
                                    )
                                    .into());
                            }
                            match runtime
                                .control_application(effect.action)
                                .map_err(ContainedTaskRunError::operation::<R>)?
                            {
                                ApplicationEffectSupport::Performed => {}
                                ApplicationEffectSupport::Unsupported => {
                                    return Err(ContainedTaskError::with_detail(
                                        SharedCode::ApplicationEffectRequiresAssignedApplication
                                            .code(),
                                        format!("operation={}", operation.id),
                                    )
                                    .into());
                                }
                            }
                        } else {
                            // Workflow #386 SR-1 (scheduling model §2.1 items 1-3): an observation
                            // before the input (the guard's frame, a selection's frames) whose
                            // sampling timed out is made again in a new window: the step's frame
                            // is captured, sampled and recognized again, then guarded or selected
                            // again. No input is repeated, `StepStarted` is not written again, the
                            // pack's attempt count stays, and the retry comes before the pack's
                            // own failure decision. The one sampling deadline check before the
                            // input precedes the effect intent.
                            //
                            // ACT-2 (design addendum 1): a `fixed` or `random` gap comes before the
                            // frame that decides the input: nothing is judged on a frame older than
                            // the gap. The frame is a page wait's, so a loading screen or a shared
                            // interrupt during the gap is handled as on any page wait. A guard then
                            // judges the page and the target on it; a step with no guard refuses a
                            // page it was not dispatched from.
                            if !gap_taken {
                                gap_taken = true;
                                let gap = runtime
                                    .step_action_gap()
                                    .map_err(ContainedTaskRunError::operation::<R>)?;
                                if !gap.is_zero() {
                                    self.wait_pre_input(runtime, gap, pace, task_deadline)?;
                                    // Workflow #450 FL-1b: this frame is no list frame. No input
                                    // came between it and the step's frame, which the field lists
                                    // hold already, so it shows the same item. The lists are out
                                    // of the collector for its capture and back after it: the
                                    // fields report takes the frame as before, the lists do not.
                                    let lists = ocr_collector.field_lists.take();
                                    let frame = self.capture_until_page(
                                        runtime,
                                        ocr_collector,
                                        step_timeout,
                                        capture_interval,
                                        observation_timing,
                                        (pacing, ExecutionKernelLocation::ObservationBeforeInput),
                                    );
                                    ocr_collector.field_lists = lists;
                                    let frame = frame?;
                                    step_timing = observation_timing.with_deadline(
                                        budget_observation_now(runtime, pace) + step_window,
                                    );
                                    // The frame the last step arrived on is no longer judged.
                                    arrived_settled = None;
                                    let game = self.control.game.as_str();
                                    if operation.unguarded_trusted_coordinate
                                        && !crate::page_anchor_matches(
                                            game,
                                            &frame.page_label,
                                            &from_page,
                                        )
                                        && !crate::page_anchor_matches(
                                            game,
                                            &frame.page_label,
                                            &operation.from,
                                        )
                                    {
                                        let refused = ContainedTaskError::with_detail(
                                            ExecutionKernelCode::ContainedTaskGuardRefused.code(),
                                            format!(
                                                "operation={} expected_page={from_page} observed_page={}",
                                                operation.id, frame.page_label
                                            ),
                                        )
                                        .with_values(guard_refusal_values(
                                            &frame,
                                            GuardProblem::PageMoved,
                                        ));
                                        let after_page = frame.page_label.clone();
                                        observation = Some(frame);
                                        Self::refuse_before_input::<R::Error>(
                                            operation,
                                            retry_policy.as_ref(),
                                            attempt,
                                            refused,
                                            Some(after_page),
                                            &mut machine,
                                        )?;
                                        break 'attempt;
                                    }
                                    observation = Some(frame);
                                }
                            }
                            let mut retries = SampleRetries::new(
                                pacing,
                                ExecutionKernelLocation::ObservationBeforeInput,
                            );
                            // One seed per step start: the attempt's first draw asks for it, a
                            // draw made again after a sampling timeout below takes that draw.
                            let mut step_draw = StepDraw::default();
                            let (guard, action, sampling, input_context, rechecked) = loop {
                                let observed = observation.as_ref().ok_or_else(|| {
                                    ContainedTaskError::new(
                                        SharedCode::ContainedTaskPageUnknown.code(),
                                    )
                                })?;
                                // #411 B22: the guard target's evaluation when the guard refused
                                // on this frame, for a keyed `on_guard_refused`.
                                let mut refused_evaluation = None;
                                // A select step (Workflow #308) chooses its candidate and
                                // confirms it on a fresh frame, whose input context then binds
                                // the tap; a click is guarded on the step's own frame.
                                let pre_input = if operation.select.is_some() {
                                    // Workflow #506 S2: a page graph has no loop, so no round's
                                    // readings.
                                    match self.select_attempt(
                                        runtime,
                                        operation,
                                        observed,
                                        (step_index, step_timing),
                                        (&retries, step_timeout),
                                        None,
                                    ) {
                                        Ok(selection::SelectAttempt::Selected(selected)) => {
                                            Ok((selected.guard.clone(), None, Some(*selected)))
                                        }
                                        // Workflow #308 SEL-L4b (S0 §1.4): nobody listed is
                                        // present and nothing is unknown; the run ends here.
                                        Ok(selection::SelectAttempt::Empty {
                                            outcome_key,
                                            page_label,
                                            ..
                                        }) => {
                                            return self.finish_keyed_end(
                                                runtime,
                                                ocr_collector,
                                                &mut machine,
                                                (step_index, &operation_id),
                                                page_label,
                                                outcome_key,
                                                pace,
                                            );
                                        }
                                        // A scan's failure may follow its own drags: no retry and
                                        // no in-task recovery (S0 §1.3).
                                        Err(failure) if operation.scan_max_ms().is_some() => {
                                            return Err(failure);
                                        }
                                        Err(failure) => Err(failure),
                                    }
                                } else {
                                    operation
                                        .judged_guard_outcome(
                                            &self.control,
                                            observed,
                                            &self.evaluator,
                                            runtime,
                                            Some(step_timing),
                                            &mut refused_evaluation,
                                        )
                                        .map(|(guard, target)| (guard, target, None))
                                };
                                let (guard, target, selected) = match pre_input {
                                    Ok(outcome) => outcome,
                                    Err(failure) => {
                                        // ACT-1 (§1.6): the frame the last step went on did not
                                        // hold for this step: that arrival was too early.
                                        if let Some(arrived) = arrived_settled.take() {
                                            settled_off = true;
                                            runtime
                                                .settled_path_fell_back(
                                                    &self.control.package_id,
                                                    &arrived,
                                                )
                                                .map_err(ContainedTaskRunError::operation::<R>)?;
                                        }
                                        let timed_out = sample_retry::is_timeout(&failure);
                                        // #411 B22 (B-train plan §2.11 item 2): the key of a keyed
                                        // `on_guard_refused` whose named target failed definitely
                                        // on this frame.
                                        let refusal_key =
                                            refused_evaluation.as_ref().and_then(|evaluation| {
                                                candidates::guard_refusal_key(operation, evaluation)
                                                    .map(str::to_owned)
                                            });
                                        match retries.retry(runtime, failure, step_timeout) {
                                            Ok(()) => {
                                                let (again, timing) = self.observe_before_input(
                                                    runtime,
                                                    observation_timing,
                                                    step_timeout,
                                                    &mut retries,
                                                )?;
                                                observation = Some(again);
                                                step_timing = timing;
                                                continue;
                                            }
                                            // Spent retries end the run with the timeout (§2.1
                                            // item 6), not through the pack's failure decision.
                                            Err(failure) if timed_out => return Err(failure),
                                            // #411 B22 (B-train plan §2.11 item 2): a guard that
                                            // refused on the step's frame at attempt 1, before
                                            // any input, with a definite fail of the named target
                                            // ends the step without an input on the frame's page,
                                            // and the run Completed there with the declared key.
                                            Err(ContainedTaskRunError::Task(error))
                                                if attempt == 1
                                                    && refusal_key.is_some()
                                                    && error.code().as_str()
                                                        == ExecutionKernelCode::ContainedTaskGuardRefused
                                                            .as_str() =>
                                            {
                                                return self.finish_keyed_end(
                                                    runtime,
                                                    ocr_collector,
                                                    &mut machine,
                                                    (step_index, &operation_id),
                                                    observed.page_label.clone(),
                                                    refusal_key.unwrap_or_default(),
                                                    pace,
                                                );
                                            }
                                            // Workflow #390 EXEC-1: a guard that refused on
                                            // the step's frame before any input of the step
                                            // passes over to the page's next candidate when the
                                            // operation declares it.
                                            Err(ContainedTaskRunError::Task(error))
                                                if attempt == 1
                                                    && matches!(
                                                        operation.on_guard_refused,
                                                        Some(
                                                            candidates::TaskGuardRefusal::NextCandidate(
                                                                _
                                                            )
                                                        )
                                                    )
                                                    && error.code().as_str()
                                                        == ExecutionKernelCode::ContainedTaskGuardRefused
                                                            .as_str() =>
                                            {
                                                Self::pass_over(
                                                    runtime,
                                                    &mut machine,
                                                    step_index,
                                                    &operation_id,
                                                    &observed.page_label,
                                                )?;
                                                if declared.is_some() {
                                                    passed_over_refusal = Some(error);
                                                }
                                                break 'attempt;
                                            }
                                            Err(ContainedTaskRunError::Task(error)) => {
                                                Self::refuse_before_input::<R::Error>(
                                                    operation,
                                                    retry_policy.as_ref(),
                                                    attempt,
                                                    error,
                                                    Some(observed.page_label.clone()),
                                                    &mut machine,
                                                )?;
                                                break 'attempt;
                                            }
                                            Err(error) => return Err(error),
                                        }
                                    }
                                };
                                // Workflow #390 EXEC-2 (FCM E-06): a click that declares a
                                // recheck is checked again on fresh frames here, before the one
                                // sampling deadline check and the effect intent; its input is
                                // drawn from and bound to the last of them.
                                let (guard, target, rechecked) =
                                    match operation.input_recheck.filter(|_| selected.is_none()) {
                                        None => (guard, target, None),
                                        Some(recheck) => match self.recheck_before_input(
                                            runtime,
                                            operation,
                                            recheck,
                                            observed,
                                            false,
                                            (observation_timing, step_timeout),
                                            &mut retries,
                                        )? {
                                            InputRecheck::Held(held) => {
                                                let RecheckedInput {
                                                    observation: fresh,
                                                    timing,
                                                    guard,
                                                    target,
                                                } = *held;
                                                step_timing = timing;
                                                (guard, target, Some(fresh))
                                            }
                                            InputRecheck::Refused { error, after_page } => {
                                                Self::refuse_before_input::<R::Error>(
                                                    operation,
                                                    retry_policy.as_ref(),
                                                    attempt,
                                                    error,
                                                    after_page,
                                                    &mut machine,
                                                )?;
                                                break 'attempt;
                                            }
                                        },
                                    };
                                // Workflow #308 SEL-L4b: a scan select drew the step's seed for
                                // its moves; its tap reuses it. Workflow #406 T12: with the touch
                                // keys the scan was handed. Every other tap draws this start's
                                // one draw.
                                let draw = match selected
                                    .as_ref()
                                    .and_then(|selected| selected.draw)
                                {
                                    Some(draw) => draw,
                                    None => step_draw.draw(runtime, step_index, &operation_id)?,
                                };
                                let (action, sampling, input_context) = match selected {
                                    Some(selected) => {
                                        if let Some(identity) = &selected.identity {
                                            chosen_identities
                                                .insert(operation_id.clone(), identity.clone());
                                        }
                                        let (action, sampling) = selected.draw_input::<R::Error>(
                                            &self.control.resolution,
                                            draw,
                                            &mut runtime_touch_choice(runtime),
                                        )?;
                                        (action, sampling, selected.frame.input_context)
                                    }
                                    None => {
                                        let click = operation.click.as_ref().ok_or_else(|| {
                                            ContainedTaskError::new(
                                                ExecutionKernelCode::ContainedTaskOperationInvalid
                                                    .code(),
                                            )
                                        })?;
                                        let frame = rechecked.as_ref().unwrap_or(observed);
                                        // Workflow #392 DA-2b-B: a target found on a translated
                                        // frame goes back to its base box first. Workflow #522
                                        // S4c: in its declared anchor's zones when it names one.
                                        // Workflow #522 S4d: a click's own boxes with its own
                                        // anchor, a refusal of one naming the operation.
                                        let (action, sampling) = click
                                            .draw_input_anchored::<R::Error>(
                                                &self.control.resolution,
                                                Some(&frame.display_map),
                                                target.as_ref(),
                                                target_display_anchor(
                                                    &self.evaluator,
                                                    target.as_ref(),
                                                ),
                                                draw,
                                                &mut runtime_touch_choice(runtime),
                                            )
                                            .map_err(|error| {
                                                own_anchor_refusal(error, click, &operation_id)
                                            })?;
                                        (action, sampling, frame.input_context.clone())
                                    }
                                };
                                // The one sampling deadline check before the input (§2.1 item
                                // 3): a timeout here is the observation's, and is retried.
                                if sampling_budget.is_some()
                                    && operation.scan_max_ms().is_none()
                                    && budget_observation_now(runtime, step_timing.pace())
                                        >= step_timing.deadline()
                                {
                                    let timeout = ContainedTaskError::new(
                                        ExecutionKernelCode::RecognitionSampleDeadlineExceeded
                                            .code(),
                                    );
                                    retries.retry(
                                        runtime,
                                        ContainedTaskRunError::<R::Error>::Task(timeout),
                                        step_timeout,
                                    )?;
                                    let (again, timing) = self.observe_before_input(
                                        runtime,
                                        observation_timing,
                                        step_timeout,
                                        &mut retries,
                                    )?;
                                    observation = Some(again);
                                    step_timing = timing;
                                    continue;
                                }
                                break (guard, action, sampling, input_context, rechecked);
                            };
                            if let Some(fresh) = rechecked {
                                observation = Some(fresh);
                            }
                            tapped = matches!(action, InputAction::Tap { .. });
                            arrived_settled = None;
                            // #385 P-k (performance model v1.4.2 §5.2): the action is generated
                            // and its sampling check passed; the step's pre-input wait comes
                            // before the effect intent, and nothing is recognized again after it.
                            self.wait_pre_input(
                                runtime,
                                pacing.pre_input_wait,
                                pace,
                                task_deadline,
                            )?;
                            runtime
                                .record(ContainedTaskTrace::EffectIntent {
                                    step_index,
                                    operation_label: operation_id.clone(),
                                    action: action.clone(),
                                    sampling,
                                    guard,
                                })
                                .map_err(ContainedTaskRunError::Boundary)?;
                            if budget_elapsed_since(runtime, pace, started) >= task_timeout {
                                return Err(self
                                    .task_timeout_error(
                                        runtime,
                                        TaskTimingStage::BeforeInput,
                                        task_deadline,
                                        None,
                                        pace,
                                    )
                                    .into());
                            }
                            runtime
                                .input(action, input_context)
                                .map_err(ContainedTaskRunError::operation::<R>)?;
                        }
                        let boundary =
                            actingcommand_contract::TaskTimingBoundary::EffectCompletedRecord;
                        let identity = runtime.task_boundary_identity(boundary);
                        let effect_started = runtime.monotonic_now();
                        let effected = runtime.record(ContainedTaskTrace::EffectCompleted {
                            step_index,
                            operation_label: operation_id.clone(),
                        });
                        let effect_ended = runtime.monotonic_now();
                        runtime.observe_task_boundary(ContainedTaskBoundaryTiming {
                            boundary,
                            identity,
                            context: observation_timing,
                            started: effect_started,
                            ended: effect_ended,
                            succeeded: effected.is_ok(),
                        });
                        effected.map_err(ContainedTaskRunError::Boundary)?;
                        machine
                            .operation_effect_completed(&operation_id)
                            .map_err(|error| {
                                machine_refusal(&error, &machine, Some(operation_id.as_str()))
                            })?;
                        // ACT-1 (§1.6): the settled path reads frames in place of the blind
                        // wait, and the wait's boundary stays, empty. ACT-4: the frame that
                        // decided the input is still the step's observation here.
                        let settled = if settled_off {
                            None
                        } else {
                            self.settled_window(
                                runtime,
                                operation,
                                &from_page,
                                pacing,
                                (tapped, observation.as_ref()),
                                observation_timing,
                            )?
                        };
                        let boundary = actingcommand_contract::TaskTimingBoundary::PostInputWait;
                        let identity = runtime.task_boundary_identity(boundary);
                        let wait_started = runtime.monotonic_now();
                        let waited = if settled.is_some() {
                            Ok(())
                        } else {
                            Self::wait_paced_post_input_delay(
                                runtime,
                                operation,
                                started,
                                task_timeout,
                                pace,
                            )
                        };
                        let wait_ended = runtime.monotonic_now();
                        runtime.observe_task_boundary(ContainedTaskBoundaryTiming {
                            boundary,
                            identity,
                            context: observation_timing,
                            started: wait_started,
                            ended: wait_ended,
                            succeeded: waited.is_ok(),
                        });
                        waited?;
                        let destination_pages = operation.destination_pages()?;
                        if destination_pages.is_empty() {
                            observation = Some(self.capture_until_page(
                                runtime,
                                ocr_collector,
                                step_timeout,
                                capture_interval,
                                observation_timing,
                                (pacing, ExecutionKernelLocation::ObservationAfterInput),
                            )?);
                            if let Some(reason) = self.complete_successful_step(
                                runtime,
                                ocr_collector,
                                &mut machine,
                                &mut stability_tracker,
                                step_index,
                                &operation_id,
                                observation.as_ref().ok_or_else(|| {
                                    ContainedTaskError::new(
                                        SharedCode::ContainedTaskPageUnknown.code(),
                                    )
                                })?,
                            )? {
                                return self.finish_stability_termination(
                                    runtime,
                                    ocr_collector,
                                    &machine,
                                    observation.as_ref().ok_or_else(|| {
                                        ContainedTaskError::new(
                                            SharedCode::ContainedTaskPageUnknown.code(),
                                        )
                                    })?,
                                    reason,
                                    pace,
                                );
                            }
                            break;
                        }
                        let timing = operation.effective_timing(&self.control);
                        let confirmation_timeout =
                            Duration::from_millis(timing.timeout.milliseconds);
                        let confirmation_interval =
                            Duration::from_millis(timing.interval.milliseconds);
                        // LOAD-3 (§3.2): the input's one allowance for its loading pages, shared
                        // by the settled path, the confirmation and the failure decision's
                        // confirmation; the next input takes a new one.
                        let mut loading = LoadingAllowance::for_input(self, operation, pacing);
                        // #385 P-k (performance model v1.4.2 §5.4 item 1): the confirmation's
                        // extra rounds come before the failure decision below, so a destination
                        // that arrives in one needs no second input. ACT-1 (§1.6): the settled
                        // path's reading comes first, and without a destination frame the
                        // confirmation starts where the blind wait would have ended. ACT-4: for a
                        // step without `post_delay_ms` it goes on from what the reading spent.
                        let arrived = match settled {
                            Some(window) => self.settled_confirmation(
                                runtime,
                                ocr_collector,
                                operation,
                                window,
                                confirmation_timeout,
                                observation_timing,
                                (pacing, &mut loading),
                            )?,
                            None => settled_path::SettledReading::Confirm {
                                spent: Duration::ZERO,
                            },
                        };
                        let resolution = match arrived {
                            settled_path::SettledReading::Arrived(reached) => {
                                arrived_settled = Some(operation_id.clone());
                                PostconditionResolution::Reached(*reached)
                            }
                            settled_path::SettledReading::Confirm { spent } => self
                                .await_postcondition_after(
                                    runtime,
                                    ocr_collector,
                                    operation,
                                    (confirmation_timeout, spent),
                                    confirmation_interval,
                                    observation_timing,
                                    (pacing, &mut loading),
                                )?,
                        };
                        let (
                            failed_observation,
                            last_frame_page,
                            hit_error_page,
                            timing_failure,
                            (still_limit, loading_limit),
                            destination_reached,
                        ) = match resolution {
                            PostconditionResolution::Reached(reached) => {
                                observation = Some(reached);
                                // Workflow #308 SEL-L4b (S0 §1.3): the destination reads the
                                // business ID its `choice_of` step chose.
                                self.expect_identity(
                                    runtime,
                                    operation,
                                    (step_index, &operation_id),
                                    &mut observation,
                                    &chosen_identities,
                                    observation_timing,
                                )?;
                                if let Some(reason) = self.complete_successful_step(
                                    runtime,
                                    ocr_collector,
                                    &mut machine,
                                    &mut stability_tracker,
                                    step_index,
                                    &operation_id,
                                    observation.as_ref().ok_or_else(|| {
                                        ContainedTaskError::new(
                                            SharedCode::ContainedTaskPageUnknown.code(),
                                        )
                                    })?,
                                )? {
                                    return self.finish_stability_termination(
                                        runtime,
                                        ocr_collector,
                                        &machine,
                                        observation.as_ref().ok_or_else(|| {
                                            ContainedTaskError::new(
                                                SharedCode::ContainedTaskPageUnknown.code(),
                                            )
                                        })?,
                                        reason,
                                        pace,
                                    );
                                }
                                break;
                            }
                            PostconditionResolution::Failed {
                                observation,
                                last_frame_page,
                                hit_error_page,
                                timing_failure,
                                still_limit,
                                loading_limit,
                                destination_reached,
                            } => (
                                observation,
                                last_frame_page,
                                hit_error_page,
                                timing_failure,
                                (still_limit, loading_limit),
                                destination_reached,
                            ),
                            // #411 B36/B19 (A35-S3): only a wait step holds on its own page.
                            PostconditionResolution::Held { .. } => {
                                return Err(invariant_broken(|outcome| {
                                    outcome.pack_operation_id(operation_id.as_str())
                                })
                                .into());
                            }
                        };
                        // ACT-1 (§1.6): a failed confirmation while the settled path is handed.
                        if pacing.settled_path.is_some() {
                            settled_off = true;
                            runtime
                                .settled_path_fell_back(&self.control.package_id, &operation_id)
                                .map_err(ContainedTaskRunError::operation::<R>)?;
                        }
                        let after_page = failed_observation
                            .as_ref()
                            .map(|observation| observation.page_label.clone());
                        // Workflow #469 K2: what the failed wait saw where it ended.
                        let word = confirmation_word(
                            &self.control.game,
                            (from_page.as_str(), destination_pages.as_slice()),
                            last_frame_page.as_deref(),
                            hit_error_page,
                            (still_limit.is_some(), loading_limit.is_some()),
                            destination_reached,
                        );
                        let Some(policy) = retry_policy.as_ref() else {
                            Self::finish_effect_attempt(
                                runtime,
                                step_index,
                                &operation_id,
                                failed_observation.as_ref(),
                            )?;
                            return Err(with_confirmation_word(
                                ContainedTaskError::with_detail(
                                    ExecutionKernelCode::PageConfirmationFailed.code(),
                                    format!(
                                        "operation={operation_id} attempts={attempt} after_page={} hit_error_page={hit_error_page}",
                                        after_page.as_deref().unwrap_or("<unrecognized>")
                                    ),
                                )
                                .with_timing(timing_failure)
                                .with_still_limit(still_limit)
                                .with_loading_limit(loading_limit),
                                word,
                            )
                            .into());
                        };
                        match operation.failure_decision(
                            policy,
                            attempt,
                            ExecutionKernelCode::PageConfirmationFailed.code(),
                            after_page,
                            RunFailureStage::PostExecution { hit_error_page },
                        )? {
                            RunOperationFailureDecision::Retry {
                                next_attempt,
                                delay_ms,
                            } => {
                                let delay = Duration::from_millis(delay_ms);
                                if task_timeout
                                    .checked_sub(budget_elapsed_since(runtime, pace, started))
                                    .is_none_or(|remaining| delay > remaining)
                                {
                                    return Err(self
                                        .task_timeout_error(
                                            runtime,
                                            TaskTimingStage::RetryDelay,
                                            task_deadline,
                                            Some(delay),
                                            pace,
                                        )
                                        .into());
                                }
                                let boundary =
                                    actingcommand_contract::TaskTimingBoundary::RetryWait;
                                let identity = runtime.task_boundary_identity(boundary);
                                let wait_started = runtime.monotonic_now();
                                pace_pause(runtime, pace, delay);
                                let wait_ended = runtime.monotonic_now();
                                runtime.observe_task_boundary(ContainedTaskBoundaryTiming {
                                    boundary,
                                    identity,
                                    context: observation_timing,
                                    started: wait_started,
                                    ended: wait_ended,
                                    succeeded: true,
                                });
                                // #385 P-k (§5.4): the failure decision's confirmation decides
                                // whether the step clicks again, so it takes no extra round.
                                // LOAD-3 (§3.2): it shares the attempt's allowance, so a loading
                                // screen that outlasted it adds no input.
                                match self.await_postcondition(
                                    runtime,
                                    ocr_collector,
                                    operation,
                                    confirmation_timeout,
                                    confirmation_interval,
                                    observation_timing,
                                    (pacing.without_extra_wait_rounds(), &mut loading),
                                )? {
                                    PostconditionResolution::Reached(reached) => {
                                        observation = Some(reached);
                                        if let Some(reason) = self.complete_successful_step(
                                            runtime,
                                            ocr_collector,
                                            &mut machine,
                                            &mut stability_tracker,
                                            step_index,
                                            &operation_id,
                                            observation.as_ref().ok_or_else(|| {
                                                ContainedTaskError::new(
                                                    SharedCode::ContainedTaskPageUnknown.code(),
                                                )
                                            })?,
                                        )? {
                                            return self.finish_stability_termination(
                                                runtime,
                                                ocr_collector,
                                                &machine,
                                                observation.as_ref().ok_or_else(|| {
                                                    ContainedTaskError::new(
                                                        SharedCode::ContainedTaskPageUnknown.code(),
                                                    )
                                                })?,
                                                reason,
                                                pace,
                                            );
                                        }
                                        break;
                                    }
                                    PostconditionResolution::Failed {
                                        observation: fresh,
                                        hit_error_page: true,
                                        ..
                                    } => {
                                        let after_page = fresh
                                            .as_ref()
                                            .map(|observation| observation.page_label.clone());
                                        Self::finish_effect_attempt(
                                            runtime,
                                            step_index,
                                            &operation_id,
                                            fresh.as_ref(),
                                        )?;
                                        match operation.failure_decision(
                                            policy,
                                            attempt,
                                            ExecutionKernelCode::PageConfirmationFailed.code(),
                                            after_page,
                                            RunFailureStage::PostExecution {
                                                hit_error_page: true,
                                            },
                                        )? {
                                            RunOperationFailureDecision::RequestRecovery(
                                                trigger,
                                            ) => {
                                                // Workflow #469 K2: the word of a declared error
                                                // page, the helper's first rule.
                                                recovery_word =
                                                    Some(ConfirmationProblem::ErrorPage);
                                                machine.operation_needs_recovery(trigger).map_err(
                                                    |error| {
                                                        machine_refusal(
                                                            &error,
                                                            &machine,
                                                            Some(operation_id.as_str()),
                                                        )
                                                    },
                                                )?;
                                                break;
                                            }
                                            RunOperationFailureDecision::Fail(_) => {
                                                return Err(with_confirmation_word(
                                                    ContainedTaskError::with_detail(
                                                        ERROR_PAGE_REACHED,
                                                        confirmation_failure_detail(
                                                            &operation_id,
                                                            attempt,
                                                            fresh.as_ref(),
                                                            true,
                                                            None,
                                                        ),
                                                    ),
                                                    ConfirmationProblem::ErrorPage,
                                                )
                                                .into());
                                            }
                                            RunOperationFailureDecision::Retry { .. } => {
                                                return Err(invariant_broken(|outcome| {
                                                    outcome.pack_operation_id(operation_id.as_str())
                                                })
                                                .into());
                                            }
                                        }
                                    }
                                    PostconditionResolution::Failed {
                                        observation: Some(fresh),
                                        hit_error_page: false,
                                        ..
                                    } => {
                                        Self::finish_effect_attempt(
                                            runtime,
                                            step_index,
                                            &operation_id,
                                            Some(&fresh),
                                        )?;
                                        observation = Some(fresh);
                                    }
                                    PostconditionResolution::Failed {
                                        observation: None,
                                        last_frame_page,
                                        hit_error_page: false,
                                        timing_failure,
                                        still_limit,
                                        loading_limit,
                                        destination_reached,
                                    } => {
                                        Self::finish_effect_attempt(
                                            runtime,
                                            step_index,
                                            &operation_id,
                                            None,
                                        )?;
                                        // Workflow #469 K2: what the retry's wait saw where it
                                        // ended.
                                        let retry_word = confirmation_word(
                                            &self.control.game,
                                            (from_page.as_str(), destination_pages.as_slice()),
                                            last_frame_page.as_deref(),
                                            false,
                                            (still_limit.is_some(), loading_limit.is_some()),
                                            destination_reached,
                                        );
                                        return Err(with_confirmation_word(
                                            ContainedTaskError::with_detail(
                                                ExecutionKernelCode::PageConfirmationFailed.code(),
                                                format!(
                                                    "operation={operation_id} attempts={attempt} after_page=<unrecognized> hit_error_page=false"
                                                ),
                                            )
                                            .with_timing(timing_failure)
                                            .with_still_limit(still_limit)
                                            .with_loading_limit(loading_limit),
                                            retry_word,
                                        )
                                        .into());
                                    }
                                    // #411 B36/B19 (A35-S3): only a wait step holds on its own
                                    // page.
                                    PostconditionResolution::Held { .. } => {
                                        return Err(invariant_broken(|outcome| {
                                            outcome.pack_operation_id(operation_id.as_str())
                                        })
                                        .into());
                                    }
                                }
                                attempt = next_attempt;
                            }
                            RunOperationFailureDecision::RequestRecovery(trigger) => {
                                Self::finish_effect_attempt(
                                    runtime,
                                    step_index,
                                    &operation_id,
                                    failed_observation.as_ref(),
                                )?;
                                recovery_timing = timing_failure;
                                // Workflow #469 K2: the run's `contained_task_requires_scheduler`
                                // carries it.
                                recovery_word = Some(word);
                                machine.operation_needs_recovery(trigger).map_err(|error| {
                                    machine_refusal(&error, &machine, Some(operation_id.as_str()))
                                })?;
                                break;
                            }
                            RunOperationFailureDecision::Fail(_) => {
                                Self::finish_effect_attempt(
                                    runtime,
                                    step_index,
                                    &operation_id,
                                    failed_observation.as_ref(),
                                )?;
                                // Workflow #371-2: the code says which confirmation failed.
                                let detail = confirmation_failure_detail(
                                    &operation_id,
                                    attempt,
                                    failed_observation.as_ref(),
                                    hit_error_page,
                                    timing_failure.as_ref(),
                                );
                                if hit_error_page {
                                    return Err(with_confirmation_word(
                                        ContainedTaskError::with_detail(ERROR_PAGE_REACHED, detail)
                                            .with_timing(timing_failure)
                                            .with_still_limit(still_limit),
                                        word,
                                    )
                                    .into());
                                }
                                // #411 A15: an unconfirmed step names its operation, its
                                // destination pages, its attempts and the page the last frame of
                                // its wait matched (none when that frame matched no page); the
                                // detail keeps `after_page`, which the failure identity reads.
                                // Workflow #469 K2: and what the wait saw where it ended.
                                let mut values = Outcome::new(STEP_UNCONFIRMED)
                                    .pack_operation_id(operation_id.as_str())
                                    .page_ids(destination_pages.iter().cloned())
                                    .attempts(attempt)
                                    .confirmation_problem(word);
                                if let Some(page) = last_frame_page {
                                    values = values.page_id(page);
                                }
                                return Err(ContainedTaskError::with_detail(
                                    STEP_UNCONFIRMED,
                                    detail,
                                )
                                .with_values(values)
                                .with_timing(timing_failure)
                                .with_still_limit(still_limit)
                                .with_loading_limit(loading_limit)
                                .into());
                            }
                        }
                    }
                }
                // Workflow #428 DIAG-SI: the transition answers `Continue` only to a confirmed
                // step, never as a next directive.
                RunDirective::Continue { current_page } => {
                    return Err(
                        invariant_broken(|outcome| outcome.page_id(current_page.as_str())).into(),
                    );
                }
                RunDirective::Terminal(RunTerminal::Completed { current_page }) => {
                    // #411 B16 part 1: an operation's keyed cap ended the run on its page.
                    if let Some(capped) = machine.operation_capped().cloned() {
                        return self.finish_run_capped(
                            runtime,
                            ocr_collector,
                            &machine,
                            capped,
                            observation_timing.pace(),
                        );
                    }
                    return self.finish_success(
                        runtime,
                        ocr_collector,
                        current_page,
                        (machine.completed_steps(), machine.designated_effect_caps()),
                        observation_timing.pace(),
                    );
                }
                // #411 A28: a run that used up its step budget ends with the step budget's own
                // code.
                RunDirective::Terminal(RunTerminal::PausedNeedsHuman {
                    pause:
                        RunPause {
                            reason: RunPauseReason::MaxStepsExhausted,
                            ..
                        },
                }) => {
                    return Err(ContainedTaskError::new(
                        ExecutionKernelCode::ContainedTaskStepBudgetExhausted.code(),
                    )
                    .with_timing(recovery_timing)
                    .into());
                }
                RunDirective::Terminal(
                    terminal @ (RunTerminal::SuccessorSuggested { .. }
                    | RunTerminal::PausedNeedsHuman { .. }),
                ) => {
                    return Err(requires_scheduler(&terminal, recovery_word)
                        .with_timing(recovery_timing)
                        .into());
                }
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn complete_successful_step<R: ContainedTaskRuntime>(
        &self,
        runtime: &mut R,
        ocr_collector: &mut PostAdmissionOcrCollector<'_>,
        machine: &mut RunStateMachine,
        stability_tracker: &mut StabilityTracker,
        step_index: u32,
        operation_label: &str,
        observation: &PageObservation,
    ) -> Result<Option<StabilityTerminalReason>, ContainedTaskRunError<R::Error>> {
        let terminal_reason = if let Some(declaration) = self
            .control
            .stability_termination
            .as_ref()
            .filter(|_| !stability_tracker.off)
        {
            // Every observation a step completes on carries its sample while a declaration is
            // in force; one without it is a Runtime-internal invariant (Workflow #387 D1c-F).
            let sample = observation.stability_sample.clone().ok_or_else(|| {
                invariant_broken(|outcome| {
                    outcome
                        .pack_operation_id(operation_label)
                        .page_id(observation.page_label.as_str())
                })
            })?;
            let transition = stability_tracker.propose(sample, declaration, step_index)?;
            let (trace, terminal_reason) = match &transition {
                StabilityTransition::Baseline { .. } => (
                    ContainedTaskTrace::StabilityBaseline {
                        step_index,
                        operation_label: operation_label.to_string(),
                        declaration: declaration.clone(),
                    },
                    None,
                ),
                StabilityTransition::Comparison {
                    result,
                    prior_consecutive_unchanged,
                    new_consecutive_unchanged,
                    terminal_reason,
                    ..
                } => (
                    ContainedTaskTrace::StabilityComparison {
                        step_index,
                        operation_label: operation_label.to_string(),
                        declaration: declaration.clone(),
                        result: *result,
                        prior_consecutive_unchanged: *prior_consecutive_unchanged,
                        new_consecutive_unchanged: *new_consecutive_unchanged,
                        terminal_reason: *terminal_reason,
                    },
                    *terminal_reason,
                ),
            };
            runtime
                .record(trace)
                .map_err(ContainedTaskRunError::Boundary)?;
            stability_tracker.commit(transition);
            terminal_reason
        } else {
            None
        };

        runtime
            .record(ContainedTaskTrace::StepFinished {
                step_index,
                operation_label: operation_label.to_string(),
                page_label: observation.page_label.clone(),
                phase: machine.phase_evidence(Some(&observation.page_label)),
            })
            .map_err(ContainedTaskRunError::Boundary)?;
        machine
            .operation_succeeded(operation_label, Some(observation.page_label.clone()))
            .map_err(|error| machine_refusal(&error, machine, Some(operation_label)))?;
        if let Some(reason) = terminal_reason {
            runtime
                .record(ContainedTaskTrace::StabilityTerminal {
                    step_index,
                    operation_label: operation_label.to_string(),
                    reason,
                })
                .map_err(ContainedTaskRunError::Boundary)?;
        }
        // Workflow #384 D2-S3 (model §3.6): the step's operation is confirmed on this frame.
        self.confirm_resource_adjustments(runtime, ocr_collector, operation_label, observation)?;
        Ok(terminal_reason)
    }

    /// #385 P-k: `pace` is the run's budget clock at its end, for the readings join.
    fn finish_stability_termination<R: ContainedTaskRuntime>(
        &self,
        runtime: &mut R,
        ocr_collector: &mut PostAdmissionOcrCollector<'_>,
        machine: &RunStateMachine,
        observation: &PageObservation,
        reason: StabilityTerminalReason,
        pace: PaceClock,
    ) -> Result<ContainedTaskOutcome, ContainedTaskRunError<R::Error>> {
        match reason {
            StabilityTerminalReason::ConsecutiveUnchangedThresholdReached => self.finish_success(
                runtime,
                ocr_collector,
                Some(observation.page_label.clone()),
                (machine.completed_steps(), machine.designated_effect_caps()),
                pace,
            ),
            // #411 A28: the stability step limit is the run's step budget (`max_steps`).
            StabilityTerminalReason::MaxStepsReached => Err(ContainedTaskError::new(
                ExecutionKernelCode::ContainedTaskStepBudgetExhausted.code(),
            )
            .into()),
        }
    }

    /// #385 P-k: `pace` is the run's budget clock at its end, for the readings join.
    fn finish_success<R: ContainedTaskRuntime>(
        &self,
        runtime: &mut R,
        ocr_collector: &mut PostAdmissionOcrCollector<'_>,
        final_page: Option<String>,
        // The executed steps, and Workflow #390 OUT-2's designated effect caps.
        steps: (u32, &[crate::DesignatedEffectCap]),
        pace: PaceClock,
    ) -> Result<ContainedTaskOutcome, ContainedTaskRunError<R::Error>> {
        self.finish_success_with_key(runtime, ocr_collector, final_page, steps, None, pace)
    }

    /// A keyed end of a step: Workflow #308 SEL-L4b (S0 §1.4), a select step that declares
    /// `on_empty` found nobody listed and nothing unknown; #411 B22 (B-train plan §2.11 item 2),
    /// a click's guard refused on the step's frame at attempt 1 with a definite fail of its named
    /// target, and the operation declares a keyed `on_guard_refused`. No further operation runs
    /// and no input follows: the step finishes on its page as recognized on its last frame,
    /// without completing its phase, and the run is Completed there with the declared key as its
    /// scheduling outcome.
    #[allow(clippy::too_many_arguments)]
    fn finish_keyed_end<R: ContainedTaskRuntime>(
        &self,
        runtime: &mut R,
        ocr_collector: &mut PostAdmissionOcrCollector<'_>,
        machine: &mut RunStateMachine,
        (step_index, operation_label): (u32, &str),
        page_label: String,
        outcome_key: String,
        pace: PaceClock,
    ) -> Result<ContainedTaskOutcome, ContainedTaskRunError<R::Error>> {
        runtime
            .record(ContainedTaskTrace::StepFinished {
                step_index,
                operation_label: operation_label.to_owned(),
                page_label: page_label.clone(),
                phase: machine.phase_evidence(None),
            })
            .map_err(ContainedTaskRunError::Boundary)?;
        machine
            .operation_ended_keyed(operation_label, page_label.clone())
            .map_err(|error| machine_refusal(&error, machine, Some(operation_label)))?;
        self.finish_success_with_key(
            runtime,
            ocr_collector,
            Some(page_label),
            (machine.completed_steps(), machine.designated_effect_caps()),
            Some(outcome_key),
            pace,
        )
    }

    /// #411 B16 part 1 (B-train plan §2.11 items 1 and 5): the operation the page would dispatch
    /// reached its per-run cap and declares `on_max_runs: {"outcome_key": K}`. No step starts;
    /// the run records `task.operation_capped` with `contained_task_operation_runs_capped` and is
    /// Completed on the current page with K as its scheduling outcome.
    fn finish_run_capped<R: ContainedTaskRuntime>(
        &self,
        runtime: &mut R,
        ocr_collector: &mut PostAdmissionOcrCollector<'_>,
        machine: &RunStateMachine,
        capped: crate::RunOperationCapped,
        pace: PaceClock,
    ) -> Result<ContainedTaskOutcome, ContainedTaskRunError<R::Error>> {
        let outcome = Outcome::new(ExecutionKernelCode::ContainedTaskOperationRunsCapped.code())
            .pack_operation_id(capped.operation_id.as_str())
            .count(capped.count)
            .limit_count(capped.limit_count)
            .page_id(capped.page.as_str())
            .outcome_key(capped.outcome_key.as_str());
        runtime
            .record(ContainedTaskTrace::OperationCapped {
                step_index: capped.step_index,
                operation_label: capped.operation_id,
                count: capped.count,
                limit_count: capped.limit_count,
                outcome,
            })
            .map_err(ContainedTaskRunError::Boundary)?;
        self.finish_success_with_key(
            runtime,
            ocr_collector,
            Some(capped.page),
            (machine.completed_steps(), machine.designated_effect_caps()),
            Some(capped.outcome_key),
            pace,
        )
    }

    /// Workflow #308 SEL-L4b (S0 §1.3): an `expect_identity` of the operation's `expect_after`.
    /// The destination frame, and then every poll at `expect_after.interval_ms` until a Known
    /// reading or `expect_after.timeout_ms`, is read ([`Self::read_expected_identity`]): the
    /// text path maps `target_id`'s text through the identity of the `choice_of` step, and the
    /// template path (SEL-L4b-T) reads which business IDs of its pool pass. The business ID that
    /// step chose in this run passes; another Known one fails at once, readings without a Known
    /// one until the timeout fail with the state of the last one read (`unknown`, or for the
    /// template path `absent` when no entry passed), and a step that has not chosen in this run
    /// fails: all `selection_identity_mismatch`, after the step's `StepFinished`. No input
    /// occurs; only a poll of a destination page is read, and the last one becomes the step's
    /// frame. A poll's frame is recognized against the whole page graph
    /// ([`Self::expect_identity_on`] with no destination pages).
    fn expect_identity<R: ContainedTaskRuntime>(
        &self,
        runtime: &mut R,
        operation: &TaskOperation,
        (step_index, operation_label): (u32, &str),
        observation: &mut Option<PageObservation>,
        chosen: &BTreeMap<String, String>,
        timing: ContainedTaskTimingContext,
    ) -> Result<(), ContainedTaskRunError<R::Error>> {
        self.expect_identity_on(
            runtime,
            operation,
            (step_index, operation_label),
            observation,
            chosen,
            (timing, None),
        )
    }

    /// [`Self::expect_identity`], each poll's frame recognized against `candidates`, the
    /// ordered candidates a linear wait evaluates, where they are given (LINEAR-IDENTITY,
    /// `contracts/linear-steps.md`, "Select steps": a select step's own `expect_identity` after
    /// its arrival, `candidates` its one destination page), and against the whole page graph
    /// where they are not. The reading, the comparison, the code, the states and the order are
    /// the same either way.
    fn expect_identity_on<R: ContainedTaskRuntime>(
        &self,
        runtime: &mut R,
        operation: &TaskOperation,
        (step_index, operation_label): (u32, &str),
        observation: &mut Option<PageObservation>,
        chosen: &BTreeMap<String, String>,
        (timing, candidates): (ContainedTaskTimingContext, Option<&[&str]>),
    ) -> Result<(), ContainedTaskRunError<R::Error>> {
        let Some(expect) = operation
            .expect_after
            .as_ref()
            .and_then(|expectation| expectation.expect_identity.as_ref())
        else {
            return Ok(());
        };
        let Some(expected) = chosen.get(&expect.choice_of) else {
            Self::finish_effect_attempt(
                runtime,
                step_index,
                operation_label,
                observation.as_ref(),
            )?;
            return Err(identity_mismatch(None, scan::IdentityState::NoChoice, None).into());
        };
        let identity = self
            .program
            .operations
            .iter()
            .find(|candidate| candidate.id == expect.choice_of)
            .and_then(|choice| choice.prepared_select.as_deref())
            .and_then(|prepared| {
                let layout = self.evaluator.candidate_layout(prepared.layout_id())?;
                let name = prepared.identity_feature()?;
                layout
                    .features
                    .iter()
                    .find(|feature| feature.name == name)?
                    .identity
                    .as_ref()
            })
            .ok_or_else(|| {
                ContainedTaskError::new(ExecutionKernelCode::ContainedTaskSelectInvalid.code())
            })?;
        let effective = operation.effective_timing(&self.control);
        let timeout = Duration::from_millis(effective.timeout.milliseconds);
        let interval = Duration::from_millis(effective.interval.milliseconds);
        // #385 P-k: the expectation's timeout is budget time, its polls last interval × f.
        let pace = timing.pace();
        let started = budget_now(runtime, pace);
        // The state of the last destination frame read; the text path's empty reading is
        // Unknown, so it never reports `absent`.
        let mut state = scan::IdentityState::Unknown;
        loop {
            let destination = observation.as_ref().filter(|frame| {
                operation
                    .matching_destination_count(&self.control, frame)
                    .is_ok_and(|count| count > 0)
            });
            if let Some(frame) = destination {
                match self.read_expected_identity(&frame.scene, expect, identity)? {
                    ExpectedIdentityReading::Known(value) if value == *expected => {
                        return Ok(());
                    }
                    ExpectedIdentityReading::Known(value) => {
                        Self::finish_effect_attempt(
                            runtime,
                            step_index,
                            operation_label,
                            Some(frame),
                        )?;
                        return Err(identity_mismatch(
                            Some(expected.as_str()),
                            scan::IdentityState::Different,
                            Some(value),
                        )
                        .into());
                    }
                    ExpectedIdentityReading::Unread(unread) => state = unread,
                }
            }
            if budget_elapsed_since(runtime, pace, started) >= timeout {
                Self::finish_effect_attempt(
                    runtime,
                    step_index,
                    operation_label,
                    observation.as_ref(),
                )?;
                return Err(identity_mismatch(Some(expected.as_str()), state, None).into());
            }
            let boundary = actingcommand_contract::TaskTimingBoundary::PageRecognitionWait;
            let identity_boundary = runtime.task_boundary_identity(boundary);
            let wait_started = runtime.monotonic_now();
            pace_pause(runtime, pace, interval);
            let wait_ended = runtime.monotonic_now();
            runtime.observe_task_boundary(ContainedTaskBoundaryTiming {
                boundary,
                identity: identity_boundary,
                context: timing,
                started: wait_started,
                ended: wait_ended,
                succeeded: true,
            });
            *observation = self.capture_frame(
                runtime,
                None,
                None,
                timing,
                candidates.map(PageCandidates::Ordered),
                None,
            )?;
        }
    }

    /// What one destination frame shows of an `expect_identity` (Workflow #308 SEL-L4b and
    /// SEL-L4b-T). The text path reads `target_id` and maps its text through `identity`: a Known
    /// identity, or Unknown. The template path evaluates every pool entry's template target,
    /// each by its own declaration (threshold, metric, mask, colour check and scales, as
    /// admitted with REC-7), and collects the business IDs of the entries that pass: none is
    /// `absent`, exactly one is that Known ID (several entries of one ID still read it), and two
    /// or more are `unknown`.
    fn read_expected_identity(
        &self,
        scene: &Scene,
        expect: &TaskExpectIdentity,
        identity: &actingcommand_recognition_pack::CandidateIdentityDeclaration,
    ) -> Result<ExpectedIdentityReading, ContainedTaskError> {
        // Workflow #469 D4b: a failure of the vision provider is
        // `contained_task_vision_provider_failed`, with the same detail.
        let evaluate = |target_id: &str| {
            self.evaluator
                .evaluate_target(scene, target_id)
                .map_err(|error| {
                    ContainedTaskError::with_detail(
                        target_evaluation_failure_code(
                            &error,
                            SharedCode::ContainedTaskRecognitionFailed.code(),
                        ),
                        error.to_string(),
                    )
                })
        };
        match (&expect.target_id, &expect.templates) {
            (Some(target_id), None) => {
                let reading = evaluate(target_id.as_str())?;
                let read = reading.ocr.as_deref().map(|ocr| {
                    identity.map_ocr(
                        &ocr.text,
                        actingcommand_contract::ocr_confidence_milli(ocr.confidence),
                    )
                });
                Ok(match read {
                    Some(actingcommand_contract::CandidateFeature::Identity { value, .. }) => {
                        ExpectedIdentityReading::Known(value)
                    }
                    _ => ExpectedIdentityReading::Unread(scan::IdentityState::Unknown),
                })
            }
            (None, Some(pool)) => {
                let mut passing = BTreeSet::new();
                for entry in pool {
                    if evaluate(entry.target_id.as_str())?.passed {
                        passing.insert(entry.id.as_str());
                    }
                }
                let mut passing = passing.into_iter();
                Ok(match (passing.next(), passing.next()) {
                    (None, _) => ExpectedIdentityReading::Unread(scan::IdentityState::Absent),
                    (Some(id), None) => ExpectedIdentityReading::Known(id.to_owned()),
                    (Some(_), Some(_)) => {
                        ExpectedIdentityReading::Unread(scan::IdentityState::Unknown)
                    }
                })
            }
            // Admission admits exactly one of the two paths.
            _ => Err(ContainedTaskError::new(
                ExecutionKernelCode::ContainedTaskSelectInvalid.code(),
            )),
        }
    }

    fn finish_success_with_key<R: ContainedTaskRuntime>(
        &self,
        runtime: &mut R,
        ocr_collector: &mut PostAdmissionOcrCollector<'_>,
        final_page: Option<String>,
        // The executed steps, and Workflow #390 OUT-2's designated effect caps.
        (executed_steps, designated_effect_caps): (u32, &[crate::DesignatedEffectCap]),
        // Workflow #308 SEL-L4b: the `on_empty` key of a run that ended empty.
        on_empty_key: Option<String>,
        // #385 P-k: the run's budget clock at its end; the readings join is budget time.
        pace: PaceClock,
    ) -> Result<ContainedTaskOutcome, ContainedTaskRunError<R::Error>> {
        // Workflow #450 FL-1b: a field list that collected frames and met no `end` gives its miss
        // on the frame captured last, before the readings join.
        self.record_field_lists_end_unseen(runtime, ocr_collector.field_lists.as_mut())?;
        let reading_relay = ocr_collector.reading_relay.take();
        let selected_scheduling_outcome = if let Some(report) = ocr_collector.fields_report() {
            // Workflow #390 OUT-1 (FCM O-05): the collector reads a frame of every field page
            // the run recognizes, so a run without one never passed a field page. Only a path
            // through a field page needs fields; this one ends with no fields report.
            if report.frames_collected != 0 {
                runtime
                    .record(ContainedTaskTrace::PostAdmissionOcrFields { report })
                    .map_err(ContainedTaskRunError::Boundary)?;
                ocr_collector.fields_report_recorded = true;
            }
            None
        } else {
            match std::mem::take(ocr_collector).finish()? {
                Some(report) => {
                    let outcome_key = report.outcome_key.clone();
                    runtime
                        .record(ContainedTaskTrace::PostAdmissionOcrComparison { report })
                        .map_err(ContainedTaskRunError::Boundary)?;
                    Some(outcome_key)
                }
                None => None,
            }
        };
        // Workflow #308 SEL-L4b (S0 §1.4 (e)): an empty end supplies the run's key, and
        // admission keeps an OCR comparison, the other source, away from such a task.
        let selected_scheduling_outcome = match (on_empty_key, selected_scheduling_outcome) {
            (Some(key), None) => Some(key),
            (None, key) => key,
            (Some(_), Some(_)) => {
                return Err(invariant_broken(|outcome| match final_page.as_deref() {
                    Some(page) => outcome.page_id(page),
                    None => outcome,
                })
                .into());
            }
        };
        // Workflow #384 D2-S2 (model §3.5): the readings of every handed-off frame are joined
        // before `Finalizing`.
        if let Some(relay) = reading_relay {
            self.join_resource_readings(runtime, relay, pace)?;
        }
        runtime
            .record(ContainedTaskTrace::Finalizing {
                outcome: TaskOutcome::Success,
            })
            .map_err(ContainedTaskRunError::Boundary)?;
        Ok(ContainedTaskOutcome {
            outcome: TaskOutcome::Success,
            final_page,
            executed_steps,
            selected_scheduling_outcome,
            designated_effect_caps: designated_effect_caps.to_vec(),
        })
    }

    fn finish_effect_attempt<R: ContainedTaskRuntime>(
        runtime: &mut R,
        step_index: u32,
        operation_label: &str,
        observation: Option<&PageObservation>,
    ) -> Result<(), ContainedTaskRunError<R::Error>> {
        runtime
            .record(ContainedTaskTrace::StepFinished {
                step_index,
                operation_label: operation_label.to_string(),
                page_label: match observation {
                    Some(observation) => observation.page_label.clone(),
                    None => "<unrecognized>".to_string(),
                },
                phase: None,
            })
            .map_err(ContainedTaskRunError::Boundary)
    }

    /// `contained_task_timeout` at `stage`, its elapsed time read on the runtime's clock (test
    /// plan E-3). #385 P-k: the elapsed time is the run's budget time on `pace`, the time the
    /// task timeout was compared with.
    fn task_timeout_error<R: ContainedTaskRuntime>(
        &self,
        runtime: &mut R,
        stage: TaskTimingStage,
        deadline: Instant,
        required_delay: Option<Duration>,
        pace: PaceClock,
    ) -> ContainedTaskError {
        let limit = Duration::from_millis(self.control.task_timeout().milliseconds);
        ContainedTaskError::timed(
            ExecutionKernelCode::ContainedTaskTimeout.code(),
            TaskTimingScope::Task,
            stage,
            budget_now(runtime, pace).duration_since(deadline - limit),
            limit,
            required_delay,
        )
    }

    /// The post-input delay of a run unpaced (#385 P-k: every factor 1000).
    #[cfg(test)]
    fn wait_post_input_delay<R: ContainedTaskRuntime>(
        runtime: &mut R,
        operation: &TaskOperation,
        started: Instant,
        task_timeout: Duration,
    ) -> Result<(), ContainedTaskError> {
        Self::wait_paced_post_input_delay(
            runtime,
            operation,
            started,
            task_timeout,
            PaceClock::UNPACED,
        )
    }

    /// The operation's `post_delay_ms` after its input, within the task's timeout from the run's
    /// start `started`. #385 P-k: the remaining time is budget time on `pace`, and the delay
    /// lasts `post_delay_ms × f / 1000`.
    fn wait_paced_post_input_delay<R: ContainedTaskRuntime>(
        runtime: &mut R,
        operation: &TaskOperation,
        started: Instant,
        task_timeout: Duration,
        pace: PaceClock,
    ) -> Result<(), ContainedTaskError> {
        let Some(delay_ms) = operation.post_delay_ms else {
            return Ok(());
        };
        let delay = Duration::from_millis(delay_ms);
        let elapsed = budget_elapsed_since(runtime, pace, started);
        if task_timeout
            .checked_sub(elapsed)
            .is_none_or(|remaining| delay >= remaining)
        {
            return Err(ContainedTaskError::timed(
                ExecutionKernelCode::ContainedTaskTimeout.code(),
                TaskTimingScope::Task,
                TaskTimingStage::PostInputDelay,
                elapsed,
                task_timeout,
                Some(delay),
            ));
        }
        pace_pause(runtime, pace, delay);
        let elapsed = budget_elapsed_since(runtime, pace, started);
        if elapsed >= task_timeout {
            Err(ContainedTaskError::timed(
                ExecutionKernelCode::ContainedTaskTimeout.code(),
                TaskTimingScope::Task,
                TaskTimingStage::PostInputDelay,
                elapsed,
                task_timeout,
                None,
            ))
        } else {
            Ok(())
        }
    }

    /// #385 P-k (performance model v1.4.2 §5.2): the step's pre-input wait `wait`, after its
    /// action is generated and its sampling check passed, before its effect intent, on the page
    /// graph and `linear_steps` paths alike. It lasts `wait` of the runtime's clock as the runtime
    /// gave it (never multiplied by the factor again) and runs on the budget clock `pace` like any
    /// wait, cut at the task deadline `task_deadline`; a task budget it spends ends the run with
    /// `contained_task_timeout` before the effect intent. Nothing is recognized again after it.
    /// A zero wait (every step at the factor 1000) is no pause and reads no clock.
    fn wait_pre_input<R: ContainedTaskRuntime>(
        &self,
        runtime: &mut R,
        wait: Duration,
        pace: PaceClock,
        task_deadline: Instant,
    ) -> Result<(), ContainedTaskError> {
        if wait.is_zero() {
            return Ok(());
        }
        let left = task_deadline.saturating_duration_since(budget_now(runtime, pace));
        runtime.pause(wait.min(pace.wall_span(left)));
        if budget_now(runtime, pace) >= task_deadline {
            return Err(self.task_timeout_error(
                runtime,
                TaskTimingStage::BeforeInput,
                task_deadline,
                None,
                pace,
            ));
        }
        Ok(())
    }

    /// A wait for any page of the package, up to `timeout`. Workflow #386 SR-1 (scheduling model
    /// §2.1): an observation whose sampling timed out is made again in a new window of
    /// `timeout`, as `retries` (the step's pacing and which observation this is) allows. #411
    /// A43b: while its latest two frames are still and gave no page, the rest of the wait is
    /// counted unpaced ([`StillUnrecognised`]). STILL-1: frames that stay unchanged and give no
    /// page for the still limit end the wait as its limit does, with `held_ms` and `limit_ms`.
    /// LOAD-3 (§3.1, §3.2): each frame is judged by the one judgement ([`Self::judge_frame`])
    /// against the package's loading pages, with an allowance of its own (the package's); under
    /// `on` a transition frame is never the page the wait returns: it pauses the wait, and one
    /// after the allowance is spent ends it with `contained_task_page_unknown` and the loading
    /// values.
    fn capture_until_page<R: ContainedTaskRuntime>(
        &self,
        runtime: &mut R,
        ocr_collector: &mut PostAdmissionOcrCollector<'_>,
        timeout: Duration,
        interval: Duration,
        timing: ContainedTaskTimingContext,
        retries: (StepPacing, ExecutionKernelLocation),
    ) -> Result<PageObservation, ContainedTaskRunError<R::Error>> {
        let task_deadline = timing.deadline();
        let base_timing = timing;
        // #385 P-k (performance model v1.4.2 §5.3): the wait's limits are budget time.
        let pace = timing.pace();
        // #385 P-k (§5.4 item 1): a wait that ran out of its window starts the step's extra
        // rounds, one window each, before it fails.
        let mut rounds = ExtraRounds::of(retries.0);
        // PERF-B1 (R3): the pause before the wait's next frame, lengthened over unchanged frames.
        // STILL-1: and the still clock, with what it ended on.
        let mut backoff = CaptureBackoff::still_limited(interval, retries.0);
        let mut still_limit = None;
        // LOAD-3: the page wait's own allowance, and whether the wait ended on it.
        let mut loading = LoadingAllowance::for_page_wait(self, retries.0);
        let mut loading_limit = None;
        let mut retries = SampleRetries::new(retries.0, retries.1);
        let mut started = budget_now(runtime, pace);
        let mut window_started = budget_observation_now(runtime, pace);
        let mut last_frame_at = started;
        // Whether the window has seen a frame that gave no page of the package.
        let mut missed = false;
        // #411 A43b: whether the latest two frames are still and gave no page, and the part of
        // the window counted unpaced.
        let mut still = StillUnrecognised::new(pace);
        loop {
            let window_end = still.window_end(runtime, window_started, timeout);
            let timing = if self.evaluator.pack().target_consensus.is_empty() {
                base_timing
            } else {
                base_timing.with_deadline(window_end)
            };
            if budget_now(runtime, pace) >= task_deadline {
                return Err(self
                    .task_timeout_error(
                        runtime,
                        TaskTimingStage::PageRecognition,
                        task_deadline,
                        None,
                        pace,
                    )
                    .into());
            }
            // Test plan E-3 G3 (exec key 21): after frames that gave no page, a window too short
            // for the next sampled frame is spent, as an elapsed one is.
            if missed
                && self.consensus_window_spent(runtime, None, window_end, task_deadline, pace)?
            {
                if !rounds.another(runtime, Some((pace, task_deadline))) {
                    break;
                }
                started = budget_now(runtime, pace);
                window_started = budget_observation_now(runtime, pace);
                missed = false;
                still.new_window(runtime);
                continue;
            }
            let observation =
                match self.capture_page_loading(runtime, ocr_collector, timing, &mut loading) {
                    Ok(observation) => observation,
                    // Workflow #479 IOS-BLACK (since 0.12.135; `contracts/device-binding.md`,
                    // "The black picture"): a capture that saw no picture (an all-black picture
                    // its backend refused as no frame) is a frame that gave no page of the
                    // package, of which nothing is compared, offered or kept: the wait goes on in
                    // its window after its pause, and a window it spends ends the wait as such
                    // frames do. Fix round 1 (ruling 6): the observation's first capture only.
                    Err(observation) if observation.no_picture => {
                        missed = true;
                        still.observation_ended(runtime);
                        backoff.reset();
                        let now = budget_now(runtime, pace);
                        if now.saturating_duration_since(started) >= still.limit(runtime, timeout) {
                            if !rounds.another(runtime, Some((pace, task_deadline))) {
                                break;
                            }
                            started = now;
                            window_started = budget_observation_now(runtime, pace);
                            missed = false;
                            still.new_window(runtime);
                        }
                        let limit = still.limit(runtime, timeout);
                        let boundary =
                            actingcommand_contract::TaskTimingBoundary::PageRecognitionWait;
                        let identity = runtime.task_boundary_identity(boundary);
                        let wait_started = runtime.monotonic_now();
                        let now = pace.budget(wait_started);
                        still.pause(
                            runtime,
                            backoff
                                .interval()
                                .min(limit.saturating_sub(now.saturating_duration_since(started))),
                            task_deadline.saturating_duration_since(now),
                        );
                        let wait_ended = runtime.monotonic_now();
                        runtime.observe_task_boundary(ContainedTaskBoundaryTiming {
                            boundary,
                            identity,
                            context: timing,
                            started: wait_started,
                            ended: wait_ended,
                            succeeded: true,
                        });
                        continue;
                    }
                    Err(observation) => {
                        retries.retry(runtime, observation.into(), timeout)?;
                        started = budget_now(runtime, pace);
                        window_started = budget_observation_now(runtime, pace);
                        missed = false;
                        still.observation_failed();
                        backoff.reset();
                        continue;
                    }
                };
            if budget_now(runtime, pace) >= task_deadline {
                return Err(self
                    .task_timeout_error(
                        runtime,
                        TaskTimingStage::PageRecognition,
                        task_deadline,
                        None,
                        pace,
                    )
                    .into());
            }
            // LOAD-3 (§3.1): the one judgement, without an operation: any page is what the wait
            // waits for, an error page included.
            let frame_at = budget_now(runtime, pace);
            let previous_frame_at = std::mem::replace(&mut last_frame_at, frame_at);
            let judged = self.judge_frame(
                runtime,
                None,
                observation.as_ref().ok(),
                &loading,
                base_timing,
            )?;
            let page = observation
                .as_ref()
                .ok()
                .map(|observation| observation.page_label.clone());
            let frame = LoadingFrame {
                transition: judged.transition,
                page: page.as_deref(),
                now: frame_at,
                previous: previous_frame_at,
            };
            let scene = match observation {
                Ok(observation) if judged.row != FrameRow::Transition => {
                    loading.frame(runtime, &self.control.game, frame)?;
                    return Ok(observation);
                }
                Ok(observation) => observation.scene,
                Err(scene) => scene,
            };
            missed = true;
            if judged.row == FrameRow::Transition {
                // LOAD-3 (§3.1 row 3, `on`): offered to the shared interrupt pages first; a handled
                // one pauses the wait and spends nothing. Otherwise the frame spends the
                // allowance and pauses the wait, or ends it once the allowance is spent; it is
                // never still.
                match self.offer_transition_interrupt(runtime, &scene)? {
                    Some(paused) => {
                        let paused = pace.budget_span(paused);
                        started += paused;
                        window_started += paused;
                        still.interrupted();
                        backoff.reset();
                        last_frame_at += paused;
                        continue;
                    }
                    None => match loading.frame(runtime, &self.control.game, frame)? {
                        Charge::Spent(limit) => {
                            loading_limit = Some(limit);
                            break;
                        }
                        Charge::Paused(span) => {
                            started += span;
                            window_started += span;
                        }
                        Charge::None => {}
                    },
                }
                still.held(runtime);
                backoff.held_frame(&scene)?;
            } else {
                loading.frame(runtime, &self.control.game, frame)?;
                // #411 A43b: the frame gave no page of the package.
                still.frame(runtime, &scene)?;
                // PERF-B1 (R3): compared with the wait's frame before it. STILL-1: and it counts.
                backoff.still_frame(runtime, &scene)?;
                // Workflow #373 NAV-6 (§6.1 point 2): no page of the package matched; the frame
                // is offered to the shared interrupt pages before the wait goes on, its budget
                // paused while one is handled.
                if let Some(paused) = self.offer_shared_interrupt(runtime, &scene)? {
                    let paused = pace.budget_span(paused);
                    started += paused;
                    window_started += paused;
                    still.interrupted();
                    backoff.reset();
                    last_frame_at += paused;
                    continue;
                }
            }
            // STILL-1: no later round of the wait would see more than this screen.
            still_limit = backoff.still_limit_reached(runtime);
            if still_limit.is_some() {
                break;
            }
            let now = budget_now(runtime, pace);
            if now.saturating_duration_since(started) >= still.limit(runtime, timeout) {
                // The next round keeps the interval: its first frame comes one interval on.
                if !rounds.another(runtime, Some((pace, task_deadline))) {
                    break;
                }
                started = now;
                window_started = budget_observation_now(runtime, pace);
                missed = false;
                still.new_window(runtime);
            }
            let limit = still.limit(runtime, timeout);
            let boundary = actingcommand_contract::TaskTimingBoundary::PageRecognitionWait;
            let identity = runtime.task_boundary_identity(boundary);
            let wait_started = runtime.monotonic_now();
            let now = pace.budget(wait_started);
            // PERF-B1 (R3): the back-off's pause, cut at the wait's and the task's time left.
            still.pause(
                runtime,
                backoff
                    .interval()
                    .min(limit.saturating_sub(now.saturating_duration_since(started))),
                task_deadline.saturating_duration_since(now),
            );
            let wait_ended = runtime.monotonic_now();
            runtime.observe_task_boundary(ContainedTaskBoundaryTiming {
                boundary,
                identity,
                context: timing,
                started: wait_started,
                ended: wait_ended,
                succeeded: true,
            });
        }
        // #411 A43b: the elapsed time as the wait counted it.
        let elapsed = budget_elapsed_since(runtime, pace, started) + still.credit(runtime);
        Err(ContainedTaskError::timed(
            SharedCode::ContainedTaskPageUnknown.code(),
            TaskTimingScope::PageRecognition,
            TaskTimingStage::PageRecognition,
            elapsed,
            timeout,
            None,
        )
        .with_still_limit(still_limit)
        .with_loading_limit(loading_limit)
        .into())
    }

    /// Test plan E-3 G3 (exec key 21; inventory-exec item 5): whether the window of a page wait
    /// or of a step's postcondition, ending at `window_end`, is spent under target consensus.
    /// Each observation of the wait samples inside that window (Workflow #386 SR-1, scheduling
    /// model §2.1 item 2), so once the window's rest can no longer hold the next page
    /// recognition while the task's remaining time still can, the wait has run out on frames
    /// that did not give what it waits for, and it ends as without consensus. A task whose
    /// remaining time cannot hold the recognition is left to the observation's own budget
    /// check, `recognition_sample_budget_insufficient` (§2.1 item 5, §2.3). Without consensus
    /// the wait's elapsed time alone decides. `pages` are the pages the wait's observation
    /// evaluates, as its own check counts them: every page for the page-graph waits, the
    /// awaited pages for a `linear_steps` wait (wave-17 acceptance ruling 2). #385 P-k: the
    /// window's end and the task deadline are budget instants on `pace`.
    fn consensus_window_spent<R: ContainedTaskRuntime>(
        &self,
        runtime: &mut R,
        pages: Option<&[&str]>,
        window_end: Instant,
        task_deadline: Instant,
        pace: PaceClock,
    ) -> Result<bool, ContainedTaskError> {
        if self.evaluator.pack().target_consensus.is_empty() {
            return Ok(false);
        }
        let required_ms =
            selection::page_recognition_budget_ms(&self.evaluator, &self.detector, pages)?;
        let required = Duration::from_millis(required_ms);
        let now = budget_observation_now(runtime, pace);
        // The observation's own check: `capture_frame_scene` before its first capture.
        let holds = |end: Instant| {
            let remaining = end.saturating_duration_since(now);
            !remaining.is_zero() && required <= remaining
        };
        Ok(!holds(window_end) && holds(task_deadline))
    }

    /// Workflow #371-3: the ordinary run's home entry looks at frames, one every capture
    /// interval, until the required page matches or `budget` (`min(step_timeout,
    /// task_timeout)`) is spent, and records the entry once: matched, or unmatched with the last
    /// frame. A pack with target consensus keeps its single consensus verdict, and a runtime
    /// without sampling (offline simulation, fixtures) keeps the single-frame check; the
    /// cancellation checkpoint is asked before every further frame.
    ///
    /// Workflow #386 SR-1 (scheduling model §2.1, §2.2): `waits` is "no consensus and the runtime
    /// samples"; a consensus verdict whose sampling timed out is observed again in a new window
    /// of `budget` (within the task's `timing`), as the run's `pacing` allows.
    #[allow(clippy::too_many_arguments)]
    fn await_ordinary_home_entry<R: ContainedTaskRuntime>(
        &self,
        runtime: &mut R,
        ocr_collector: &mut PostAdmissionOcrCollector<'_>,
        pages: &[String],
        budget: Duration,
        interval: Duration,
        timing: ContainedTaskTimingContext,
        pacing: StepPacing,
    ) -> Result<PageObservation, ContainedTaskRunError<R::Error>> {
        let unmatched =
            || ContainedTaskError::new(SharedCode::ContainedTaskHomeEntryNotMatched.code());
        let consensus = !self.evaluator.pack().target_consensus.is_empty();
        let waits = !consensus && runtime.sampling_supported();
        let entry_window = |now: Instant| {
            if consensus {
                timing.with_deadline(now + budget)
            } else {
                timing
            }
        };
        let mut retries = SampleRetries::new(pacing, ExecutionKernelLocation::ObservationEntry);
        let mut rounds = ExtraRounds::of(pacing);
        // #385 P-k (performance model v1.4.2 §5.3): the entry's budget is budget time.
        let pace = timing.pace();
        let mut window = entry_window(budget_observation_now(runtime, pace));
        let mut deadline = (budget_now(runtime, pace) + budget).min(window.deadline());
        loop {
            let scene = match self.capture_page_scene(
                runtime,
                ocr_collector,
                Some(RequiredEntry { pages, waits }),
                window,
            ) {
                Ok(Ok(observation)) => return Ok(observation),
                Ok(Err(scene)) => Some(scene),
                // Workflow #479 IOS-BLACK (since 0.12.135; `contracts/device-binding.md`, "The
                // black picture"): in the bounded wait, a capture that saw no picture (an
                // all-black picture its backend refused as no frame) is a frame on which the entry
                // did not match, with no scene to offer. Fix round 1 (ruling 6): the observation's
                // first capture only.
                Err(observation) if waits && observation.no_picture => None,
                Err(observation) => {
                    retries.retry(runtime, observation.into(), budget)?;
                    window = entry_window(budget_observation_now(runtime, pace));
                    continue;
                }
            };
            if !waits {
                return Err(unmatched().into());
            }
            let now = budget_now(runtime, pace);
            if now >= deadline {
                // Workflow #373 NAV-6 (§4.4, §6.1 point 1): the entry's verdict is unmatched; its
                // last frame is offered to the shared interrupt pages, and after a handled one
                // the entry check starts again.
                if let Some(scene) = &scene
                    && self.offer_shared_interrupt(runtime, scene)?.is_some()
                {
                    deadline = (budget_now(runtime, pace) + budget).min(timing.deadline());
                    continue;
                }
                // #385 P-k (§5.4 item 1): another round of the same length within the task's
                // budget, captures only.
                if !rounds.another(runtime, Some((pace, timing.deadline()))) {
                    runtime
                        .record(ContainedTaskTrace::EntryRecognition {
                            required_pages: pages.to_vec(),
                            matched_page: None,
                        })
                        .map_err(ContainedTaskRunError::Boundary)?;
                    return Err(unmatched().into());
                }
                deadline = (now + budget).min(timing.deadline());
            }
            runtime
                .candidate_sampling_checkpoint()
                .map_err(ContainedTaskRunError::operation::<R>)?;
            let boundary = actingcommand_contract::TaskTimingBoundary::PageRecognitionWait;
            let identity = runtime.task_boundary_identity(boundary);
            let wait_started = runtime.monotonic_now();
            pace_pause(
                runtime,
                pace,
                interval.min(deadline.saturating_duration_since(now)),
            );
            let wait_ended = runtime.monotonic_now();
            runtime.observe_task_boundary(ContainedTaskBoundaryTiming {
                boundary,
                identity,
                context: window,
                started: wait_started,
                ended: wait_ended,
                succeeded: true,
            });
        }
    }

    /// Workflow #386 SR-1 (scheduling model §2.1 items 1-2): the observation before a step's
    /// input made again in a new window of `window` within the task's `timing`: a fresh frame,
    /// its samples and its recognition, feeding no collector. A frame without a page of the
    /// package is `contained_task_page_unknown`, as a step without an observation is; a
    /// sampling timeout uses up another of `retries`.
    fn observe_before_input<R: ContainedTaskRuntime>(
        &self,
        runtime: &mut R,
        timing: ContainedTaskTimingContext,
        window: Duration,
        retries: &mut SampleRetries,
    ) -> Result<(PageObservation, ContainedTaskTimingContext), ContainedTaskRunError<R::Error>>
    {
        match self.observe_fresh_frame(runtime, timing, window, retries)? {
            (Ok(observation), step_timing) => Ok((observation, step_timing)),
            (Err(_), _) => {
                Err(ContainedTaskError::new(SharedCode::ContainedTaskPageUnknown.code()).into())
            }
        }
    }

    /// [`Self::observe_before_input`] that keeps the scene of a fresh frame on which no page of
    /// the package passed (Workflow #390 EXEC-2: a stability wait before an input counts such a
    /// frame as one that did not hold).
    fn observe_fresh_frame<R: ContainedTaskRuntime>(
        &self,
        runtime: &mut R,
        timing: ContainedTaskTimingContext,
        window: Duration,
        retries: &mut SampleRetries,
    ) -> Result<FreshFrameObservation, ContainedTaskRunError<R::Error>> {
        loop {
            let step_timing =
                timing.with_deadline(budget_observation_now(runtime, timing.pace()) + window);
            match self.capture_frame_scene(runtime, None, None, step_timing, None, None) {
                Ok(observed) => return Ok((observed, step_timing)),
                Err(failure) => retries.retry(runtime, failure, window)?,
            }
        }
    }

    fn capture_page<R: ContainedTaskRuntime>(
        &self,
        runtime: &mut R,
        ocr_collector: &mut PostAdmissionOcrCollector<'_>,
        required_entry: Option<RequiredEntry<'_>>,
        timing: ContainedTaskTimingContext,
    ) -> Result<Option<PageObservation>, ContainedTaskRunError<R::Error>> {
        self.capture_page_scene(runtime, ocr_collector, required_entry, timing)
            .map(Result::ok)
            .map_err(ContainedTaskRunError::from)
    }

    /// `capture_page` that keeps the scene of a frame that gave no page (Workflow #373 NAV-6).
    /// Workflow #479 IOS-BLACK fix round 1 (ruling 6): its failure marked as the observation's
    /// ([`Self::capture_frame_gated`]).
    fn capture_page_scene<R: ContainedTaskRuntime>(
        &self,
        runtime: &mut R,
        ocr_collector: &mut PostAdmissionOcrCollector<'_>,
        required_entry: Option<RequiredEntry<'_>>,
        timing: ContainedTaskTimingContext,
    ) -> Result<Result<PageObservation, Scene>, ObservationFailure<R::Error>> {
        self.capture_frame_gated(
            runtime,
            Some(ocr_collector),
            required_entry,
            timing,
            None,
            None,
            None,
            None,
        )
    }

    fn capture_frame<R: ContainedTaskRuntime>(
        &self,
        runtime: &mut R,
        ocr_collector: Option<&mut PostAdmissionOcrCollector<'_>>,
        required_entry: Option<RequiredEntry<'_>>,
        timing: ContainedTaskTimingContext,
        candidates: Option<PageCandidates<'_>>,
        sampling_deadline: Option<Instant>,
    ) -> Result<Option<PageObservation>, ContainedTaskRunError<R::Error>> {
        self.capture_frame_scene(
            runtime,
            ocr_collector,
            required_entry,
            timing,
            candidates,
            sampling_deadline,
        )
        .map(Result::ok)
    }

    /// One observation and its page recognition, recorded as every capture is, at the
    /// `CapturePage` timing boundary. Without `ocr_collector` it is a select step's
    /// confirmation frame (Workflow #308): it feeds neither the stability sampling nor the
    /// post-admission OCR collector. Ordered candidates retain their order and select the
    /// first passing page; the global page graph and exclusive candidates (an entry page set,
    /// Workflow #373 NAV-3b) require a unique match. A frame that gave no page returns its
    /// scene (Workflow #373 NAV-6), for the shared interrupt pages.
    fn capture_frame_scene<R: ContainedTaskRuntime>(
        &self,
        runtime: &mut R,
        ocr_collector: Option<&mut PostAdmissionOcrCollector<'_>>,
        required_entry: Option<RequiredEntry<'_>>,
        timing: ContainedTaskTimingContext,
        candidates: Option<PageCandidates<'_>>,
        sampling_deadline: Option<Instant>,
    ) -> Result<Result<PageObservation, Scene>, ContainedTaskRunError<R::Error>> {
        self.capture_frame_gated(
            runtime,
            ocr_collector,
            required_entry,
            timing,
            candidates,
            sampling_deadline,
            None,
            None,
        )
        .map_err(ContainedTaskRunError::from)
    }

    /// LOAD-3: [`Self::capture_page_scene`] whose frame is also evaluated against `loading`'s
    /// pages ([`Self::probe_loading`]). Workflow #479 IOS-BLACK fix round 1 (ruling 6): its
    /// failure marked as the observation's ([`Self::capture_frame_gated`]).
    fn capture_page_loading<R: ContainedTaskRuntime>(
        &self,
        runtime: &mut R,
        ocr_collector: &mut PostAdmissionOcrCollector<'_>,
        timing: ContainedTaskTimingContext,
        loading: &mut LoadingAllowance,
    ) -> Result<Result<PageObservation, Scene>, ObservationFailure<R::Error>> {
        self.capture_frame_gated(
            runtime,
            Some(ocr_collector),
            None,
            timing,
            None,
            None,
            None,
            Some(loading),
        )
    }

    /// [`Self::capture_frame_scene`]; ACT-1 (§1.6): `feed_gate` decides, once the frame has its
    /// page, whether it feeds `ocr_collector`, so that of a settled path's frames only the one the
    /// step goes on does. Everything else about the frame is as for any other. LOAD-3: with
    /// `loading`, the frame is evaluated against its pages once its page recognition is recorded
    /// ([`Self::probe_loading`]), and under `on` a transition frame feeds nothing.
    ///
    /// Workflow #479 IOS-BLACK fix round 1 (the coordinator's ruling 6 of 12-05;
    /// `contracts/device-binding.md`, "The black picture"): one observation, its captures made
    /// through its own [`FirstCapture`]: the first sample when it samples, else its frame. Its
    /// failure is marked only when that first capture saw no picture; a sample after it, its frame
    /// after the samples and a reading's agreement frames ([`Self::hand_off_reading_frame`]) that
    /// see none fail it unmarked, as every other failure does.
    #[allow(clippy::too_many_arguments)]
    fn capture_frame_gated<R: ContainedTaskRuntime>(
        &self,
        runtime: &mut R,
        ocr_collector: Option<&mut PostAdmissionOcrCollector<'_>>,
        required_entry: Option<RequiredEntry<'_>>,
        timing: ContainedTaskTimingContext,
        candidates: Option<PageCandidates<'_>>,
        sampling_deadline: Option<Instant>,
        feed_gate: Option<&mut settled_path::FeedGate<'_>>,
        loading: Option<&mut LoadingAllowance>,
    ) -> Result<Result<PageObservation, Scene>, ObservationFailure<R::Error>> {
        self.capture_frame_from(
            runtime,
            FirstCapture::default(),
            ocr_collector,
            required_entry,
            timing,
            candidates,
            sampling_deadline,
            feed_gate,
            loading,
        )
    }

    /// [`Self::capture_frame_gated`], its captures made through `first`. EMPTY-CONFIRM
    /// (`contracts/selection-graph.md`, "Confirming a one-frame end"): a `first` that holds a frame
    /// captured before ([`FirstCapture::holding`]) makes that frame the observation's first
    /// capture, its first sample when it samples, else its frame, recorded and recognized here as
    /// if captured here; its `CapturePage` timing boundary, and the frame's own start when it is
    /// the frame, run from that capture's start.
    #[allow(clippy::too_many_arguments)]
    fn capture_frame_from<R: ContainedTaskRuntime>(
        &self,
        runtime: &mut R,
        mut first: FirstCapture,
        ocr_collector: Option<&mut PostAdmissionOcrCollector<'_>>,
        required_entry: Option<RequiredEntry<'_>>,
        timing: ContainedTaskTimingContext,
        candidates: Option<PageCandidates<'_>>,
        sampling_deadline: Option<Instant>,
        mut feed_gate: Option<&mut settled_path::FeedGate<'_>>,
        mut loading: Option<&mut LoadingAllowance>,
    ) -> Result<Result<PageObservation, Scene>, ObservationFailure<R::Error>> {
        let (candidates, exclusive) = match candidates {
            None => (None, true),
            Some(PageCandidates::Ordered(pages)) => (Some(pages), false),
            Some(PageCandidates::Exclusive(pages)) => (Some(pages), true),
        };
        let feeds_collectors = ocr_collector.is_some();
        let mut unfed = PostAdmissionOcrCollector::default();
        let ocr_collector = ocr_collector.unwrap_or(&mut unfed);
        let boundary = actingcommand_contract::TaskTimingBoundary::CapturePage;
        let identity = runtime.task_boundary_identity(boundary);
        // EMPTY-CONFIRM: from the held frame's capture, when the observation holds one.
        let capture_started = first
            .held_since()
            .unwrap_or_else(|| runtime.monotonic_now());
        // #385 P-k (performance model v1.4.2 §5.2–§5.3): the sample deadline is a budget instant,
        // the pauses between samples last their interval × f.
        let pace = timing.pace();
        let result = (|| {
            let sampled =
                !self.evaluator.pack().target_consensus.is_empty() || sampling_deadline.is_some();
            let sample_deadline = sampling_deadline
                .unwrap_or(timing.deadline())
                .min(timing.deadline());
            let mut sample_scenes = Vec::new();
            let mut sample_geometry: Option<Option<InputFrameContext>> = None;
            // Workflow #392 DA-2a (model 392 v1.2 §5.1, C11): the map of the observation's first
            // frame, which every later frame of it must keep.
            let mut sample_map: Option<actingcommand_display_adapter::DisplayMap> = None;
            if sampled {
                // Workflow #386 SR-1 (scheduling model §2.2): whether the runtime samples is its
                // own answer; the checkpoint only answers cancellation.
                if !runtime.sampling_supported() {
                    return Err(ContainedTaskError::new(
                        ExecutionKernelCode::RecognitionSamplingRuntimeUnsupported.code(),
                    )
                    .into());
                }
                runtime
                    .candidate_sampling_checkpoint()
                    .map_err(ContainedTaskRunError::operation::<R>)?;
                // Workflow #386 SR-1 (§2.3): too little time left for this recognition ends the
                // run before any capture, with what it needs and what is left.
                let required_ms = selection::page_recognition_budget_ms(
                    &self.evaluator,
                    &self.detector,
                    candidates,
                )?;
                let remaining = sample_deadline
                    .saturating_duration_since(budget_observation_now(runtime, pace));
                if remaining.is_zero() || Duration::from_millis(required_ms) > remaining {
                    return Err(sample_budget_insufficient(
                        ExecutionKernelCode::RecognitionSampleBudgetInsufficient,
                        required_ms,
                        remaining,
                    )
                    .into());
                }
                for _ in 1..self.evaluator.target_sample_frames() {
                    if budget_observation_now(runtime, pace) >= sample_deadline {
                        return Err(ContainedTaskError::new(
                            ExecutionKernelCode::RecognitionSampleDeadlineExceeded.code(),
                        )
                        .into());
                    }
                    let sample = first.capture(runtime)?;
                    self.note_capture(sample.captured_at);
                    let sample_scale = self.control.resolution.validate_frame_with(
                        &sample,
                        runtime.display_layout(),
                        runtime.read_back_safe_insets(),
                    )?;
                    runtime
                        .record(ContainedTaskTrace::CaptureCompleted {
                            width: sample.width,
                            height: sample.height,
                        })
                        .map_err(ContainedTaskRunError::Boundary)?;
                    let geometry = match sample.input_reference {
                        Some(reference) => runtime
                            .committed_input_frame(reference)
                            .map_err(ContainedTaskRunError::Boundary)?,
                        None => None,
                    };
                    if let Some(prior) = &sample_geometry {
                        if !sample_geometry_matches(prior, &geometry) {
                            return Err(ContainedTaskError::new(
                                ExecutionKernelCode::RecognitionSampleGeometryChanged.code(),
                            )
                            .into());
                        }
                    } else {
                        sample_geometry = Some(geometry);
                    }
                    match sample_map {
                        Some(first) if first != *sample_scale.map() => {
                            return Err(ContainedTaskError::new(
                                ExecutionKernelCode::RecognitionSampleGeometryChanged.code(),
                            )
                            .into());
                        }
                        Some(_) => {}
                        None => sample_map = Some(*sample_scale.map()),
                    }
                    sample_scenes.push(sample_scale.scene()?);
                    let interval =
                        Duration::from_millis(self.evaluator.target_sample_interval_ms());
                    if interval
                        >= sample_deadline
                            .saturating_duration_since(budget_observation_now(runtime, pace))
                    {
                        return Err(ContainedTaskError::new(
                            ExecutionKernelCode::RecognitionSampleDeadlineExceeded.code(),
                        )
                        .into());
                    }
                    let boundary = actingcommand_contract::TaskTimingBoundary::PageRecognitionWait;
                    let identity = runtime.task_boundary_identity(boundary);
                    let started = runtime.monotonic_now();
                    pace_pause(runtime, pace, interval);
                    let ended = runtime.monotonic_now();
                    runtime.observe_task_boundary(ContainedTaskBoundaryTiming {
                        boundary,
                        identity,
                        context: timing,
                        started,
                        ended,
                        succeeded: true,
                    });
                    // Workflow #386 SR-1 (§2.2): a cancellation ends the run under its own code;
                    // only the deadline is compared here.
                    runtime
                        .candidate_sampling_checkpoint()
                        .map_err(ContainedTaskRunError::operation::<R>)?;
                    if budget_observation_now(runtime, pace) >= sample_deadline {
                        return Err(ContainedTaskError::new(
                            ExecutionKernelCode::RecognitionSampleDeadlineExceeded.code(),
                        )
                        .into());
                    }
                }
            }
            if sampled && budget_observation_now(runtime, pace) >= sample_deadline {
                return Err(ContainedTaskError::new(
                    ExecutionKernelCode::RecognitionSampleDeadlineExceeded.code(),
                )
                .into());
            }
            // EMPTY-CONFIRM: a held frame no sample took is the frame, started at its capture.
            let frame_started = first
                .held_since()
                .unwrap_or_else(|| runtime.monotonic_now());
            let frame = first.capture(runtime)?;
            // Workflow #450 FL-1b: the frame captured last, until the next capture.
            self.note_capture(frame.captured_at);
            let scale = self.control.resolution.validate_frame_with(
                &frame,
                runtime.display_layout(),
                runtime.read_back_safe_insets(),
            )?;
            // Workflow #392 DA-2a: the stability region is cut from the scale frame, in base
            // pixels; Workflow #392 DA-2b-A: placed there as a positional box under a translation.
            let stability_sample = self
                .control
                .stability_termination
                .as_ref()
                .filter(|_| feeds_collectors)
                .map(|declaration| placed_stability_sample(&scale, declaration))
                .transpose()?;
            runtime
                .record(ContainedTaskTrace::CaptureCompleted {
                    width: frame.width,
                    height: frame.height,
                })
                .map_err(ContainedTaskRunError::Boundary)?;
            let scene = scale.scene()?;
            let input_context = match frame.input_reference {
                Some(reference) => runtime
                    .committed_input_frame(reference)
                    .map_err(ContainedTaskRunError::Boundary)?,
                None => None,
            };
            if sample_geometry
                .as_ref()
                .is_some_and(|prior| !sample_geometry_matches(prior, &input_context))
                || sample_map.is_some_and(|first| first != *scale.map())
            {
                return Err(ContainedTaskError::new(
                    ExecutionKernelCode::RecognitionSampleGeometryChanged.code(),
                )
                .into());
            }
            let candidate_pages = match candidates {
                Some(pages) => pages.iter().map(|page| (*page).to_owned()).collect(),
                None => self
                    .detector
                    .page_ids()
                    .map(str::to_string)
                    .collect::<Vec<_>>(),
            };
            // Workflow #411 B1 (follow-up BT-B1-FIX): the deadline after the frame's capture is
            // checked before its recognition starts, so this timeout leaves no recognition open.
            if sampled && budget_observation_now(runtime, pace) >= sample_deadline {
                return Err(ContainedTaskError::new(
                    ExecutionKernelCode::RecognitionSampleDeadlineExceeded.code(),
                )
                .into());
            }
            runtime
                .record(ContainedTaskTrace::RecognitionStarted {
                    candidate_pages: candidate_pages.clone(),
                    width: frame.width,
                    height: frame.height,
                })
                .map_err(ContainedTaskRunError::Boundary)?;
            let evaluation_started = runtime.monotonic_now();
            let budget_before = timing.budget_at(evaluation_started);
            let mut recording_error = None;
            // Workflow #386 SR-1 (§2.1): a sample recognition that ran past the deadline is the
            // observation's sampling timeout, not a recognition failure.
            let mut deadline_passed = false;
            let mut sampled_duration = Duration::ZERO;
            // Workflow #396 REC-6: a page gate's observation of a target this frame collects or
            // reads is kept for that collection.
            let remembered_targets = ocr_collector.remembered_ocr_targets();
            // #385 P-k: the recognition pack compares its sample deadline with the wall clock,
            // so it is handed the wall instant the budget deadline falls on.
            let pack_deadline = sampled.then(|| wall_deadline_now(runtime, pace, sample_deadline));
            let (results, remembered) = {
                let mut recorder =
                    |target: &str,
                     result: &actingcommand_recognition_pack::RecognitionPackResult<
                        TargetEvaluation,
                    >,
                     started: Instant,
                     ended: Instant| {
                        let measured = ContainedTaskEvaluationTiming {
                            elapsed_us: observe_instant_span(started, ended),
                            budget_before: timing.budget_at(started),
                            result: if result.is_ok() {
                                actingcommand_contract::TaskTimingResult::Ok
                            } else {
                                actingcommand_contract::TaskTimingResult::Err
                            },
                        };
                        if let Err(error) =
                            runtime.record_candidate_evaluation(target, result, measured)
                        {
                            recording_error = Some(error);
                            return Err(
                                actingcommand_recognition_pack::RecognitionPackError::fatal(
                                    "recognition sample recording failed",
                                ),
                            );
                        }
                        sampled_duration += elapsed_since(runtime, started);
                        if budget_observation_now(runtime, pace) >= sample_deadline {
                            deadline_passed = true;
                            return Err(
                                actingcommand_recognition_pack::RecognitionPackError::fatal(
                                    "recognition sample deadline exceeded",
                                ),
                            );
                        }
                        Ok(())
                    };
                let scenes = sample_scenes
                    .iter()
                    .chain(std::iter::once(&scene))
                    .collect::<Vec<_>>();
                let mut context =
                    self.evaluator
                        .scene_context_with_samples(&scenes)
                        .map_err(|error| {
                            ContainedTaskError::with_detail(
                                ExecutionKernelCode::RecognitionSamplesUnavailable.code(),
                                error.to_string(),
                            )
                        })?;
                if let Some(pack_deadline) = pack_deadline {
                    context = context.with_sample_deadline(pack_deadline);
                }
                let context = context
                    .with_sample_recorder(&mut recorder)
                    .with_remembered_targets(&remembered_targets);
                let results = if let Some(pages) = candidates {
                    self.detector
                        .evaluate_pages_outcomes_in_context(&context, pages)
                } else {
                    self.detector.evaluate_all_outcomes_in_context(&context)
                };
                (results, context.take_remembered_observations())
            };
            if let Some(error) = recording_error {
                return Err(ContainedTaskRunError::Boundary(error));
            }
            let evaluation_ended = runtime.monotonic_now();
            let evaluation_timing = ContainedTaskEvaluationTiming {
                elapsed_us: observe_instant_span(
                    evaluation_started + sampled_duration,
                    evaluation_ended,
                ),
                budget_before,
                result: if results.is_ok() {
                    actingcommand_contract::TaskTimingResult::Ok
                } else {
                    actingcommand_contract::TaskTimingResult::Err
                },
            };
            runtime
                .record_page_evaluations("page", &results, Some(evaluation_timing))
                .map_err(ContainedTaskRunError::Boundary)?;
            if deadline_passed {
                // Workflow #411 B1 (follow-up BT-B1-FIX): the timeout cut the frame's evaluation
                // short, so its recognition has no result; the retry decision closes it.
                return Err(ContainedTaskError::new(
                    ExecutionKernelCode::RecognitionSampleDeadlineExceeded.code(),
                )
                .abandoning_recognition()
                .into());
            }
            let ppocr_diagnostics = match &results {
                Ok(outcomes) => outcomes
                    .iter()
                    .flat_map(|outcome| match &outcome.result {
                        Ok(page) => page.ppocr_diagnostics(),
                        Err(error) => error.ppocr_diagnostics(),
                    })
                    .collect(),
                Err(error) => error.ppocr_diagnostics(),
            };
            let failure_code = page_batch_failure_code(&results);
            // Workflow #522 S4b: a page that depends on a target its placed copy leaves unread.
            let unresolved = page_batch_unresolved(&results);
            let evaluations = results
                .map_err(|error| {
                    actingcommand_page_detector::PageDetectorError::fatal(error.to_string())
                        .with_ppocr_diagnostics(error.ppocr_diagnostics())
                })
                .and_then(require_all_page_evaluations)
                .map_err(|error| {
                    page_recognition_failure(unresolved, failure_code, error.to_string())
                        .with_ppocr_diagnostics(error.ppocr_diagnostics())
                })?;
            // Workflow #386 SR-1 (§2.2): a cancellation ends the run under its own code; past the
            // deadline the observation's sampling timed out. Workflow #411 B1 (follow-up
            // BT-B1-FIX): a timed-out recognition that has its result records it first.
            let timed_out = if sampled {
                runtime
                    .candidate_sampling_checkpoint()
                    .map_err(ContainedTaskRunError::operation::<R>)?;
                budget_observation_now(runtime, pace) >= sample_deadline
            } else {
                false
            };
            let matched_pages = evaluations
                .iter()
                .filter(|evaluation| evaluation.matched)
                .map(|evaluation| evaluation.page_id.clone())
                .collect::<Vec<_>>();
            if exclusive && matched_pages.len() > 1 {
                // Workflow #411 B1 (follow-up BT-B1-FIX): a timed-out recognition that matched
                // more than one page has no one result to record.
                if timed_out {
                    return Err(ContainedTaskError::new(
                        ExecutionKernelCode::RecognitionSampleDeadlineExceeded.code(),
                    )
                    .abandoning_recognition()
                    .into());
                }
                return Err(ContainedTaskError::with_detail(
                    ExecutionKernelCode::ContainedTaskRecognitionConflict.code(),
                    matched_pages.join(","),
                )
                .with_ppocr_diagnostics(ppocr_diagnostics)
                .into());
            }
            let page = matched_pages.into_iter().next();
            // Workflow #392 DA-2b-A: declared regions as the scene was read at them.
            let placed = display_gate::placed_evaluator(&self.evaluator, &scene)?;
            let targets = scale.device_targets(recognized_page_targets(
                &placed,
                &evaluations,
                page.as_deref(),
                &candidate_pages,
            )?)?;
            let candidate_scores = recognition_candidate_scores(&evaluations, &candidate_pages);
            runtime
                .record(ContainedTaskTrace::RecognitionCompleted {
                    candidate_pages,
                    page_label: page.clone(),
                    width: frame.width,
                    height: frame.height,
                    targets,
                    candidate_scores,
                })
                .map_err(ContainedTaskRunError::Boundary)?;
            if timed_out {
                return Err(ContainedTaskError::new(
                    ExecutionKernelCode::RecognitionSampleDeadlineExceeded.code(),
                )
                .into());
            }
            // LOAD-3 (§6): the frame's loading pages, once its page recognition is recorded.
            if let Some(loading) = loading.as_deref_mut() {
                self.probe_loading(runtime, &scene, timing, loading)?;
            }
            if let Some(required) = required_entry {
                // Workflow #373 NAV-3b: the frame's one page is any page of the required entry.
                let matched = page
                    .as_deref()
                    .is_some_and(|page| required.pages.iter().any(|required| required == page));
                // Workflow #371-3: inside a bounded entry wait an unmatched frame is no verdict;
                // the wait records the entry once, matched or at its end.
                if !matched && required.waits {
                    return Ok(Err(scene));
                }
                runtime
                    .record(ContainedTaskTrace::EntryRecognition {
                        required_pages: required.pages.to_vec(),
                        matched_page: page.clone().filter(|_| matched),
                    })
                    .map_err(ContainedTaskRunError::Boundary)?;
                if !matched {
                    return Err(ContainedTaskError::new(
                        SharedCode::ContainedTaskHomeEntryNotMatched.code(),
                    )
                    .into());
                }
            }
            let Some(page_label) = page else {
                return Ok(Err(scene));
            };
            // ACT-1 (§1.6): a frame the gate does not take feeds nothing, as if the run read no
            // field, collected nothing and read no mark.
            let feeds = match feed_gate.take() {
                Some(gate) => gate(page_label.as_str(), &scene)?,
                None => true,
            };
            // LOAD-3 (§3.1 row 3): under `on` a transition frame is no frame the step goes on.
            let feeds = feeds
                && !loading.as_deref().is_some_and(|loading| {
                    loading.suppresses(&self.control.game, Some(page_label.as_str()))
                });
            let mut unfed_frame = PostAdmissionOcrCollector::default();
            let ocr_collector = if feeds {
                &mut *ocr_collector
            } else {
                &mut unfed_frame
            };
            // Preserve a recorder failure's original boundary type across the collector's task error API.
            let mut recording_failure = None;
            let context = self
                .evaluator
                .scene_context(&scene)
                .with_remembered_observations(remembered);
            let observation = ocr_collector.observe_in_context_recorded(
                &self.control.game,
                &context,
                &page_label,
                scale.map(),
                &mut |target, result| {
                    runtime
                        .record_ocr_evaluation(target, result)
                        .map_err(|error| {
                            recording_failure = Some(error);
                            ContainedTaskError::new(
                                ExecutionKernelCode::ContainedTaskRecordBoundary.code(),
                            )
                        })
                },
            );
            if let Some(error) = recording_failure {
                return Err(ContainedTaskRunError::Boundary(error));
            }
            let remembered_ocr = context.take_remembered_observations();
            if let Some((frame_index, observation)) = observation? {
                runtime
                    .record(ContainedTaskTrace::PostAdmissionOcrObservation {
                        frame_index,
                        observation,
                    })
                    .map_err(ContainedTaskRunError::Boundary)?;
            }
            if let Some(error) = ocr_collector.field_failure_error() {
                return Err(error.into());
            }
            // Workflow #450 FL-1b: the run's field lists judge the frame they collected, the frame
            // captured last, before any reading hand-off captures another.
            self.judge_field_list_frame(
                runtime,
                ocr_collector.field_lists.as_mut(),
                (page_label.as_str(), &scene),
                frame.captured_at,
            )?;
            // Workflow #384 D2-S2 (model §3.5): a frame on which the run reaches a page it reads
            // marks on goes to recognition; the run does not wait for it. Workflow #396 REC-6:
            // the page gate's observations of its marks' targets on this frame go with it.
            // Workflow #411 B1: the frames its marks' agreements read follow it at `pace`.
            self.hand_off_reading_frame(
                runtime,
                ocr_collector,
                &page_label,
                &scene,
                frame.captured_at,
                remembered_ocr,
                pace,
            )?;
            Ok(Ok(PageObservation {
                page_label,
                scene,
                stability_sample,
                input_context,
                captured_at: frame.captured_at,
                frame_started,
                sample_scenes,
                sampling: sampled.then_some((timing, sample_deadline)),
                display_map: *scale.map(),
            }))
        })();
        let capture_ended = runtime.monotonic_now();
        runtime.observe_task_boundary(ContainedTaskBoundaryTiming {
            boundary,
            identity,
            context: timing,
            started: capture_started,
            ended: capture_ended,
            succeeded: result.is_ok(),
        });
        result.map_err(|failure: ContainedTaskRunError<R::Error>| first.failed(failure))
    }

    /// The wait for the step's destination after its input. Workflow #386 SR-1 (scheduling model
    /// §2.1 item 1): an observation whose sampling timed out is made again in a new window of
    /// `timeout`, as the step's `pacing` allows; the input is never repeated. #385 P-k (§5.4
    /// item 1): a wait that ran out of its window without an error page starts the extra rounds
    /// of `pacing`, one window each, before it fails; its observation window takes its own. #411
    /// A43b: while its latest two frames are still and neither is a destination, the rest of the
    /// wait is counted unpaced ([`StillUnrecognised`]). #411 B36/B19 (A35-S3): the one kernel
    /// wait of a wait step and of a confirmation with a wait page ([`HeldPage`]): a wait step's
    /// own page keeps the wait going up to its `max_ms` and restarts the timeout, which then runs
    /// only on frames of neither page; the wait page pauses the confirmation's timeout up to its
    /// `max_ms`. STILL-1: frames that stay unchanged, none a destination and none on that page,
    /// for the still limit end the wait as its limit does, with the limit named on the failure.
    /// ACT-4: a frame is a destination's only as the step's final state ([`Self::final_state`]).
    /// LOAD-3: each frame is judged by the one judgement ([`Self::judge_frame`]) and spends
    /// `loading`, the input's allowance; under `on` a transition frame pauses the wait (the wait
    /// page is one of its loading pages, so it holds no wait page of its own), never becomes the
    /// failure's frame, and one after the allowance is spent ends the wait on it.
    #[allow(clippy::too_many_arguments)]
    fn await_postcondition<R: ContainedTaskRuntime>(
        &self,
        runtime: &mut R,
        ocr_collector: &mut PostAdmissionOcrCollector<'_>,
        operation: &TaskOperation,
        timeout: Duration,
        interval: Duration,
        timing: ContainedTaskTimingContext,
        (pacing, loading): (StepPacing, &mut LoadingAllowance),
    ) -> Result<PostconditionResolution, ContainedTaskRunError<R::Error>> {
        self.await_postcondition_after(
            runtime,
            ocr_collector,
            operation,
            (timeout, Duration::ZERO),
            interval,
            timing,
            (pacing, loading),
        )
    }

    /// [`Self::await_postcondition`] with `spent` of `timeout` already behind it: ACT-4 (boundary
    /// A), the settled reading of a step without `post_delay_ms` handed it over. It adds no wait
    /// before its first frame and starts no new timeout; a wait page's time counts from its own
    /// first frame.
    #[allow(clippy::too_many_arguments)]
    fn await_postcondition_after<R: ContainedTaskRuntime>(
        &self,
        runtime: &mut R,
        ocr_collector: &mut PostAdmissionOcrCollector<'_>,
        operation: &TaskOperation,
        (timeout, spent): (Duration, Duration),
        interval: Duration,
        timing: ContainedTaskTimingContext,
        (pacing, loading): (StepPacing, &mut LoadingAllowance),
    ) -> Result<PostconditionResolution, ContainedTaskRunError<R::Error>> {
        let task_deadline = timing.deadline();
        let base_timing = timing;
        // #385 P-k (performance model v1.4.2 §5.3): the confirmation's limits are budget time.
        let pace = timing.pace();
        let mut retries =
            SampleRetries::new(pacing, ExecutionKernelLocation::ObservationAfterInput);
        let mut rounds = ExtraRounds::of(pacing);
        let handed_over = budget_now(runtime, pace);
        let earlier = |instant: Instant| {
            instant.checked_sub(spent).ok_or_else(|| {
                invariant_broken(|outcome| outcome.pack_operation_id(operation.id.as_str()))
            })
        };
        let mut started = earlier(handed_over)?;
        let mut window_started = earlier(budget_observation_now(runtime, pace))?;
        let mut last_observation = None;
        // #411 A15: the page the last frame of the wait matched, none when it matched no page
        // (`last_observation` keeps the last frame that matched one).
        let mut last_frame_page = None;
        // Whether the window has seen a frame that did not confirm the step.
        let mut missed = false;
        // #411 A43b: whether the latest two frames are still and neither is a destination, and
        // the part of the window counted unpaced.
        let mut still = StillUnrecognised::new(pace);
        // PERF-B1 (R3): the pause before the wait's next frame, lengthened over unchanged frames.
        // STILL-1: and the still clock, with what it ended on.
        let mut backoff = CaptureBackoff::still_limited(interval, pacing);
        let mut still_limit = None;
        // #411 B36/B19 (A35-S3): the page the wait holds on, when the operation declares one (a
        // wait step's own page, the confirmation's wait page), and the budget instant of the
        // wait's latest frame.
        // LOAD-3: under `on` the wait page is one of the input's loading pages, not a page held.
        let mut held = HeldPage::of(operation, started, loading.decides());
        let mut last_frame_at = handed_over;
        // LOAD-3: the wait ended on a transition frame after its allowance was spent.
        let mut loading_limit = None;
        loop {
            let window_end = still.window_end(runtime, window_started, timeout);
            let timing = if self.evaluator.pack().target_consensus.is_empty() {
                base_timing
            } else {
                base_timing.with_deadline(window_end)
            };
            if budget_now(runtime, pace) >= task_deadline {
                return Err(self
                    .task_timeout_error(
                        runtime,
                        TaskTimingStage::Postcondition,
                        task_deadline,
                        None,
                        pace,
                    )
                    .with_timing_check_position(TaskTimingCheckPosition::PostconditionBeforeCapture)
                    .into());
            }
            // Test plan E-3 G3 (exec key 21): after frames that did not confirm the step, a window
            // too short for the next sampled frame is spent, as an elapsed one is.
            if missed
                && self.consensus_window_spent(runtime, None, window_end, task_deadline, pace)?
            {
                if !rounds.another(runtime, Some((pace, task_deadline))) {
                    break;
                }
                started = budget_now(runtime, pace);
                window_started = budget_observation_now(runtime, pace);
                missed = false;
                still.new_window(runtime);
                continue;
            }
            let observation =
                match self.capture_page_loading(runtime, ocr_collector, timing, loading) {
                    Ok(observation) => observation,
                    // #402 HS-5d (register §1.279): an observation whose frames did not keep one
                    // geometry (a paired Nemu session's display that moved from the main display
                    // to the application's between them, HS-5a D3) ends as a frame that did not
                    // confirm the step, and the wait goes on in its window: the window's check
                    // and the pause before the next observation, as after any such frame.
                    // Workflow #479 IOS-ENTRY (0.12.119): so does, after a `launch` or a
                    // `restart`, a frame the frame gate refused for its other orientation (a
                    // phone's upright home screen while the application has not turned it yet).
                    // Workflow #479 IOS-BLACK (since 0.12.135): and, after any effect, a capture
                    // that saw no picture (an all-black picture its backend refused as no frame);
                    // fix round 1 (ruling 6): the observation's first capture only.
                    Err(observation)
                        if is_geometry_change(&observation.failure)
                            || (operation.starts_application()
                                && (is_turned_frame(&observation.failure)
                                    || is_uncalibrated_capture::<R>(&observation.failure)))
                            || observation.no_picture =>
                    {
                        last_frame_page = None;
                        missed = true;
                        still.observation_ended(runtime);
                        backoff.reset();
                        let now = budget_now(runtime, pace);
                        if now.saturating_duration_since(started) >= still.limit(runtime, timeout) {
                            if !rounds.another(runtime, Some((pace, task_deadline))) {
                                break;
                            }
                            started = now;
                            window_started = budget_observation_now(runtime, pace);
                            missed = false;
                            still.new_window(runtime);
                        }
                        let remaining = still
                            .limit(runtime, timeout)
                            .saturating_sub(budget_elapsed_since(runtime, pace, started));
                        let boundary =
                            actingcommand_contract::TaskTimingBoundary::PostconditionWait;
                        let identity = runtime.task_boundary_identity(boundary);
                        let wait_started = runtime.monotonic_now();
                        let now = pace.budget(wait_started);
                        still.pause(
                            runtime,
                            backoff.interval().min(remaining),
                            task_deadline.saturating_duration_since(now),
                        );
                        let wait_ended = runtime.monotonic_now();
                        runtime.observe_task_boundary(ContainedTaskBoundaryTiming {
                            boundary,
                            identity,
                            context: timing,
                            started: wait_started,
                            ended: wait_ended,
                            succeeded: true,
                        });
                        continue;
                    }
                    Err(observation) => {
                        retries.retry(runtime, observation.into(), timeout)?;
                        started = budget_now(runtime, pace);
                        window_started = budget_observation_now(runtime, pace);
                        missed = false;
                        still.observation_failed();
                        backoff.reset();
                        continue;
                    }
                };
            if budget_now(runtime, pace) >= task_deadline {
                return Err(self
                    .task_timeout_error(
                        runtime,
                        TaskTimingStage::Postcondition,
                        task_deadline,
                        None,
                        pace,
                    )
                    .with_timing_check_position(TaskTimingCheckPosition::PostconditionAfterCapture)
                    .into());
            }
            // #411 B36/B19 (A35-S3): the budget instant of this frame, and of the one before it.
            let frame_at = budget_now(runtime, pace);
            let previous_frame_at = std::mem::replace(&mut last_frame_at, frame_at);
            // LOAD-3 (§3.1): the one judgement. ACT-4: a destination page that is not the step's
            // final state is a frame of no destination.
            let page = observation
                .as_ref()
                .ok()
                .map(|observation| observation.page_label.clone());
            let judged = self.judge_frame(
                runtime,
                Some(operation),
                observation.as_ref().ok(),
                loading,
                base_timing,
            )?;
            if judged.row == FrameRow::Conflict {
                return Err(ContainedTaskError::with_detail(
                    ExecutionKernelCode::ContainedTaskRecognitionConflict.code(),
                    page.unwrap_or_default(),
                )
                .into());
            }
            let game = self.control.game.as_str();
            let at = |transition| LoadingFrame {
                transition,
                page: page.as_deref(),
                now: frame_at,
                previous: previous_frame_at,
            };
            // Workflow #373 NAV-6 (§6.1 point 3): a frame that is no destination (and no error
            // page) is offered to the shared interrupt pages; the confirmation budget is paused
            // while one is handled. #411 B36/B19 (A35-S3): a frame of the page the wait holds on
            // is not offered; it keeps the wait going, and only a wait page past its `max_ms`
            // counts as a frame that did not confirm the step.
            let (paused, unconfirmed) = match observation {
                // LOAD-3 (§3.1 row 3, `on`): a transition frame is offered to the shared interrupt
                // pages first; a handled one pauses the wait and spends nothing. Otherwise it
                // spends the allowance and pauses the wait, or ends it once the allowance is
                // spent. It is never the failure's frame nor still, and `page_id` still names the
                // page it suppresses.
                observation if judged.row == FrameRow::Transition => {
                    let scene = match &observation {
                        Ok(observation) => &observation.scene,
                        Err(scene) => scene,
                    };
                    let paused = match self.offer_transition_interrupt(runtime, scene)? {
                        Some(paused) => Some(paused),
                        None => match loading.frame(runtime, game, at(true))? {
                            Charge::Spent(limit) => {
                                last_frame_page = page;
                                last_observation = None;
                                loading_limit = Some(limit);
                                break;
                            }
                            Charge::Paused(span) => {
                                started += span;
                                window_started += span;
                                None
                            }
                            Charge::None => None,
                        },
                    };
                    if paused.is_none() {
                        still.held(runtime);
                        backoff.held_frame(scene)?;
                    }
                    last_frame_page = page;
                    last_observation = None;
                    (paused, true)
                }
                // LOAD-3: every other frame spends nothing; under `shadow` the allowance is
                // counted and recorded as `on` would spend it, and no decision changes.
                Ok(observation) => {
                    loading.frame(runtime, game, at(judged.transition))?;
                    let hit_error_page = judged.row == FrameRow::ErrorPage;
                    if judged.row == FrameRow::Reached {
                        // Workflow #390 EXEC-2 (FCM E-05): a declared observation window watches
                        // the screen before the step finishes.
                        return match operation.observation_window {
                            Some(window) => self.observe_window(
                                runtime,
                                ocr_collector,
                                operation,
                                window,
                                observation,
                                (interval, timeout),
                                base_timing,
                                (&mut retries, ExtraRounds::of(pacing), loading),
                            ),
                            None => Ok(PostconditionResolution::Reached(observation)),
                        };
                    }
                    if hit_error_page {
                        return Ok(PostconditionResolution::Failed {
                            last_frame_page: Some(observation.page_label.clone()),
                            observation: Some(observation),
                            hit_error_page: true,
                            timing_failure: None,
                            still_limit: None,
                            loading_limit: None,
                            destination_reached: false,
                        });
                    }
                    let on_held = match held.as_mut() {
                        Some(held) => held.frame(
                            &self.control.game,
                            &observation.page_label,
                            frame_at,
                            previous_frame_at,
                        ),
                        None => HeldFrame::Away,
                    };
                    // STILL-1: a frame of the page the wait holds on never counts as still.
                    let still_counts = matches!(on_held, HeldFrame::Away);
                    let (paused, unconfirmed) = match on_held {
                        // A wait step's page after its `max_ms`: the wait ends there.
                        HeldFrame::Ended(timing_failure) => {
                            return Ok(PostconditionResolution::Held {
                                observation,
                                timing_failure,
                            });
                        }
                        // A wait step's page: the away clock restarts from zero.
                        HeldFrame::Restart => {
                            started = frame_at;
                            window_started = budget_observation_now(runtime, pace);
                            missed = false;
                            still.held(runtime);
                            still.new_window(runtime);
                            (None, false)
                        }
                        // The wait page: the confirmation clock pauses for the time on it.
                        HeldFrame::Pause(span) => {
                            started += span;
                            window_started += span;
                            still.held(runtime);
                            (None, true)
                        }
                        HeldFrame::Away => {
                            // #411 A43b: the frame is no destination.
                            still.frame(runtime, &observation.scene)?;
                            (
                                self.offer_shared_interrupt(runtime, &observation.scene)?,
                                true,
                            )
                        }
                    };
                    // PERF-B1 (R3): every frame that does not end the wait, the page it holds on
                    // included, is compared with the wait's frame before it.
                    if still_counts {
                        backoff.still_frame(runtime, &observation.scene)?;
                    } else {
                        backoff.held_frame(&observation.scene)?;
                    }
                    last_frame_page = Some(observation.page_label.clone());
                    last_observation = Some(observation);
                    (paused, unconfirmed)
                }
                Err(scene) => {
                    loading.frame(runtime, game, at(judged.transition))?;
                    last_frame_page = None;
                    // #411 A43b: the frame gave no page.
                    still.frame(runtime, &scene)?;
                    // PERF-B1 (R3). STILL-1: and it counts.
                    backoff.still_frame(runtime, &scene)?;
                    (self.offer_shared_interrupt(runtime, &scene)?, true)
                }
            };
            if unconfirmed {
                missed = true;
            }
            if let Some(paused) = paused {
                let paused = pace.budget_span(paused);
                started += paused;
                window_started += paused;
                still.interrupted();
                backoff.reset();
                // #411 B36/B19 (A35-S3): a handled interrupt pauses a wait step's clock too.
                if let Some(held) = held.as_mut() {
                    held.interrupted(paused);
                }
                last_frame_at += paused;
                continue;
            }
            // STILL-1: no later round of the wait would see more than this screen.
            still_limit = backoff.still_limit_reached(runtime);
            if still_limit.is_some() {
                break;
            }
            let now = budget_now(runtime, pace);
            if now.saturating_duration_since(started) >= still.limit(runtime, timeout) {
                // The next round keeps the interval: its first frame comes one interval on.
                if !rounds.another(runtime, Some((pace, task_deadline))) {
                    break;
                }
                started = now;
                window_started = budget_observation_now(runtime, pace);
                missed = false;
                still.new_window(runtime);
            }
            let remaining = still
                .limit(runtime, timeout)
                .saturating_sub(budget_elapsed_since(runtime, pace, started));
            let boundary = actingcommand_contract::TaskTimingBoundary::PostconditionWait;
            let identity = runtime.task_boundary_identity(boundary);
            let wait_started = runtime.monotonic_now();
            let now = pace.budget(wait_started);
            // PERF-B1 (R3): the back-off's pause, cut at the wait's and the task's time left.
            still.pause(
                runtime,
                backoff.interval().min(remaining),
                task_deadline.saturating_duration_since(now),
            );
            let wait_ended = runtime.monotonic_now();
            runtime.observe_task_boundary(ContainedTaskBoundaryTiming {
                boundary,
                identity,
                context: timing,
                started: wait_started,
                ended: wait_ended,
                succeeded: true,
            });
        }
        // #411 A43b: the elapsed time as the wait counted it.
        let elapsed = budget_elapsed_since(runtime, pace, started) + still.credit(runtime);
        Ok(PostconditionResolution::Failed {
            observation: last_observation,
            last_frame_page,
            hit_error_page: false,
            timing_failure: Some(TaskTimingFailure {
                scope: TaskTimingScope::Postcondition,
                stage: TaskTimingStage::Postcondition,
                elapsed_ms: elapsed.as_millis() as u64,
                limit_ms: timeout.as_millis() as u64,
                required_delay_ms: None,
            }),
            still_limit,
            loading_limit,
            destination_reached: false,
        })
    }
}

/// The entry page an ordinary run requires on its first frame. `waits`: the frame is one of a
/// bounded entry wait (Workflow #371-3), so an unmatched frame records no entry verdict.
#[derive(Clone, Copy)]
struct RequiredEntry<'a> {
    /// Workflow #373 NAV-3b: one page, or the pages of an entry page set.
    pages: &'a [String],
    waits: bool,
}

/// The pages one frame is evaluated against (Workflow #373 NAV-3b): `Ordered` candidates select
/// the first passing page (a linear wait); `Exclusive` candidates (an entry page set) allow at
/// most one.
#[derive(Clone, Copy)]
enum PageCandidates<'a> {
    Ordered(&'a [&'a str]),
    Exclusive(&'a [&'a str]),
}

/// The entry a run must see first (Workflow #373 NAV-3b): its detector pages and, for each, the
/// stage of a phased route it starts (0 for a route without stages and for a single entry page).
#[derive(Debug, Clone)]
struct RequiredEntryPages {
    pages: Vec<String>,
    phases: Vec<usize>,
}

impl RequiredEntryPages {
    fn single(page: String) -> Self {
        Self {
            pages: vec![page],
            phases: vec![0],
        }
    }

    /// The stage a phased route starts at when the run entered on `page`.
    fn phase_of(&self, page: &str) -> Option<usize> {
        self.pages
            .iter()
            .position(|required| required == page)
            .map(|index| self.phases[index])
    }
}

struct PageObservation {
    page_label: String,
    scene: Scene,
    stability_sample: Option<StabilityFrameSample>,
    input_context: Option<InputFrameContext>,
    /// The device capture time of this observation's frame (in memory only).
    captured_at: SystemTime,
    /// Monotonic start of the current capture, for the linear optional-page settle.
    frame_started: Instant,
    sample_scenes: Vec<Scene>,
    sampling: Option<(ContainedTaskTimingContext, Instant)>,
    /// Workflow #392 DA-2a: the display map of this observation's frame (its scene is that map's
    /// scale frame).
    display_map: actingcommand_display_adapter::DisplayMap,
}

fn sample_geometry_matches(
    first: &Option<InputFrameContext>,
    current: &Option<InputFrameContext>,
) -> bool {
    match (first, current) {
        (Some(first), Some(current)) => first.same_geometry(current),
        (None, None) => true,
        _ => false,
    }
}

/// Workflow #371-2: the detail of a failed step confirmation: the operation, its attempts, the
/// page seen after it, whether that was a declared error page and, on a confirmation timeout,
/// the elapsed time and the limit. No recognized text and no coordinates.
fn confirmation_failure_detail(
    operation_id: &str,
    attempts: u32,
    after: Option<&PageObservation>,
    hit_error_page: bool,
    timing: Option<&TaskTimingFailure>,
) -> String {
    let after_page = after.map_or("<unrecognized>", |observation| {
        observation.page_label.as_str()
    });
    let timing = timing.map_or_else(String::new, |timing| {
        format!(
            " confirm_elapsed_ms={} confirm_limit_ms={}",
            timing.elapsed_ms, timing.limit_ms
        )
    });
    format!(
        "operation={operation_id} attempts={attempts} after_page={after_page} hit_error_page={hit_error_page}{timing}"
    )
}

/// Workflow #469 K2 (register §1.396; the design's place 1, "Page graph"): what a page-graph
/// wait that did not confirm its step saw where it ended, from its `Failed` resolution, the page
/// the step started from and its destinations (`from_page`, `destination_pages`, compared as the
/// step's own frame and its final-state judgement compare them): a declared error page
/// (`hit_error_page`); the still limit or the loading allowance that ended the wait (`ended_on`:
/// whether `still_limit`, whether `loading_limit`); otherwise the page its last frame matched
/// (`last_frame_page`): none; one of the step's destinations, a frame the final-state judgement
/// found not to be the step's final state (fix round 2); the step's own page, which after a
/// destination that had passed (`destination_reached`) is the screen come back to it (fix round
/// 2); or another page of the package. The page graph compares no frames, so an unrecognised
/// screen is one word whether it moved or not; and a frame names no page that exists only as a
/// loading copy, which the page set leaves out.
fn confirmation_word(
    game: &str,
    (from_page, destination_pages): (&str, &[String]),
    last_frame_page: Option<&str>,
    hit_error_page: bool,
    ended_on: (bool, bool),
    destination_reached: bool,
) -> ConfirmationProblem {
    match (hit_error_page, ended_on, last_frame_page) {
        (true, _, _) => ConfirmationProblem::ErrorPage,
        (false, (_, true), _) => ConfirmationProblem::LoadingLimit,
        (false, (true, false), _) => ConfirmationProblem::ScreenStill,
        (false, (false, false), None) => ConfirmationProblem::NothingRecognised,
        (false, (false, false), Some(page))
            if destination_pages
                .iter()
                .any(|destination| crate::page_anchor_matches(game, page, destination)) =>
        {
            ConfirmationProblem::FinalStateUnmet
        }
        (false, (false, false), Some(page))
            if crate::page_anchor_matches(game, page, from_page) =>
        {
            if destination_reached {
                ConfirmationProblem::ReturnedToOwnPage
            } else {
                ConfirmationProblem::InputNotTaken
            }
        }
        (false, (false, false), Some(_)) => ConfirmationProblem::OtherPageShown,
    }
}

/// Workflow #469 K2: `error` with `word` as its `confirmation_problem`, beside the values it
/// already has. The word goes into the outcome's values only: the detail, whose fragments the
/// failure identity reads, stays as it is.
fn with_confirmation_word(
    error: ContainedTaskError,
    word: ConfirmationProblem,
) -> ContainedTaskError {
    let outcome = error.outcome().confirmation_problem(word);
    error.with_values(outcome)
}

/// The failure of a run that only a scheduler can go on with, ended by `terminal` (a successor
/// suggested, or a pause that needs a person). Workflow #469 K2 (the design's place 2): it names
/// the failure whose decision asked for the recovery, the one the terminal holds, as
/// `failure_code`, and `word` when that failure was a confirmation failure.
fn requires_scheduler(
    terminal: &RunTerminal,
    word: Option<ConfirmationProblem>,
) -> ContainedTaskError {
    let code = ExecutionKernelCode::ContainedTaskRequiresScheduler.code();
    let reason = match terminal {
        RunTerminal::SuccessorSuggested { suggestion } => Some(suggestion.failure_reason),
        RunTerminal::PausedNeedsHuman { pause } => pause.failure_reason,
        RunTerminal::Completed { .. } => None,
    };
    let failed = reason.and_then(|reason| reason.outcome().code().registered());
    if failed.is_none() && word.is_none() {
        return ContainedTaskError::new(code);
    }
    let mut values = Outcome::new(code);
    if let Some(failed) = failed {
        values = values.failure_code(failed);
    }
    if let Some(word) = word {
        values = values.confirmation_problem(word);
    }
    ContainedTaskError::new(code).with_values(values)
}

enum PostconditionResolution {
    Reached(PageObservation),
    /// #411 B36/B19 (A35-S3): a wait step's `max_ms` was reached on its own page, the frame
    /// `observation`; `timing_failure` is the step's wait and its `max_ms`.
    Held {
        observation: PageObservation,
        timing_failure: TaskTimingFailure,
    },
    Failed {
        observation: Option<PageObservation>,
        /// #411 A15: the page the last frame of the wait matched; none when that frame matched no
        /// page of the package (`observation` is the last frame that matched one).
        last_frame_page: Option<String>,
        hit_error_page: bool,
        timing_failure: Option<TaskTimingFailure>,
        /// STILL-1: the wait ended on its still limit.
        still_limit: Option<StillLimitReached>,
        /// LOAD-3: the wait ended on a transition frame after its loading allowance was spent.
        loading_limit: Option<LoadingLimit>,
        /// Workflow #469 K2 fix round 2: the step's destination had passed before the wait
        /// failed. Set only where an observation window, which opens on a frame of the
        /// destination, ran out without it; a last frame on the step's own page is then the
        /// screen come back to it, not an input that did not take.
        destination_reached: bool,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct StabilityFrameSample {
    width: u32,
    height: u32,
    pixel_format: PixelFormat,
    pixels: Vec<u8>,
}

/// Workflow #387 D1c-F: the declared crop of `frame` for stability termination. Two causes are
/// told apart. Frame data that does not add up (its pixel length against width x height x
/// bytes per pixel, or a size that overflows) is the capture's failure:
/// `contained_task_frame_invalid`. A region that is empty, overflows or does not lie inside the
/// frame is the control declaration's: the frame passed the task resolution check before this
/// call, and admission refuses the same region against that resolution with
/// `contained_task_control_invalid`. Workflow #392 DA-2a: a run cuts it from the frame's scale
/// frame (the display adapter's frame gate), whose pixels are base pixels, so the frame here is
/// that scale frame or, in a test, a delivered frame of the package's size.
fn stability_sample<'a>(
    frame: impl Into<FramePixels<'a>>,
    declaration: &StabilityTerminationDeclaration,
) -> Result<StabilityFrameSample, ContainedTaskError> {
    let frame = frame.into();
    let frame_invalid =
        || ContainedTaskError::new(ExecutionKernelCode::ContainedTaskFrameInvalid.code());
    let region_invalid =
        || ContainedTaskError::new(ExecutionKernelCode::ContainedTaskControlInvalid.code());
    let bytes_per_pixel = match frame.pixel_format {
        PixelFormat::Rgb8 => 3usize,
        PixelFormat::Rgba8 => 4usize,
    };
    let frame_width = usize::try_from(frame.width).map_err(|_| frame_invalid())?;
    let frame_height = usize::try_from(frame.height).map_err(|_| frame_invalid())?;
    let expected_frame_len = frame_width
        .checked_mul(frame_height)
        .and_then(|pixels| pixels.checked_mul(bytes_per_pixel))
        .ok_or_else(frame_invalid)?;
    if frame.pixels.len() != expected_frame_len {
        return Err(frame_invalid());
    }

    let region = declaration.region;
    let end_x = region
        .x
        .checked_add(region.width)
        .ok_or_else(region_invalid)?;
    let end_y = region
        .y
        .checked_add(region.height)
        .ok_or_else(region_invalid)?;
    if region.width == 0 || region.height == 0 || end_x > frame.width || end_y > frame.height {
        return Err(region_invalid());
    }

    let x = usize::try_from(region.x).map_err(|_| region_invalid())?;
    let y = usize::try_from(region.y).map_err(|_| region_invalid())?;
    let width = usize::try_from(region.width).map_err(|_| region_invalid())?;
    let height = usize::try_from(region.height).map_err(|_| region_invalid())?;
    let row_bytes = width
        .checked_mul(bytes_per_pixel)
        .ok_or_else(region_invalid)?;
    let capacity = row_bytes.checked_mul(height).ok_or_else(region_invalid)?;
    let mut pixels = Vec::with_capacity(capacity);
    for row in y..y + height {
        let start = row
            .checked_mul(frame_width)
            .and_then(|offset| offset.checked_add(x))
            .and_then(|offset| offset.checked_mul(bytes_per_pixel))
            .ok_or_else(region_invalid)?;
        let end = start.checked_add(row_bytes).ok_or_else(region_invalid)?;
        pixels.extend_from_slice(frame.pixels.get(start..end).ok_or_else(region_invalid)?);
    }

    Ok(StabilityFrameSample {
        width: region.width,
        height: region.height,
        pixel_format: frame.pixel_format,
        pixels,
    })
}

/// Workflow #392 DA-2b-A (`contracts/display-adapter.md` section 4): the stability sample of a
/// frame through the gate. Under a translation the declared region is a positional box of the
/// scale frame, moved whole with the zone of its centre by the frame's map, its size kept; under
/// the identity and a pure scale it is cut where it is declared, as before.
fn placed_stability_sample(
    scale: &ScaleFrame<'_>,
    declaration: &StabilityTerminationDeclaration,
) -> Result<StabilityFrameSample, ContainedTaskError> {
    if scale.map().kind() != actingcommand_contract::DisplayMapKind::Translate {
        return stability_sample(scale, declaration);
    }
    let region = declaration.region;
    let placed = display_gate::positional_region(
        scale.map(),
        actingcommand_display_adapter::Rect::new(
            i64::from(region.x),
            i64::from(region.y),
            i64::from(region.width),
            i64::from(region.height),
        ),
    )?;
    let narrow = |value: i64| {
        u32::try_from(value).map_err(|_| {
            ContainedTaskError::new(ExecutionKernelCode::ContainedTaskFrameInvalid.code())
        })
    };
    let mut placed_declaration = declaration.clone();
    placed_declaration.region = StabilityRegion {
        x: narrow(placed.x)?,
        y: narrow(placed.y)?,
        width: narrow(placed.width)?,
        height: narrow(placed.height)?,
    };
    stability_sample(scale, &placed_declaration)
}

fn compare_stability_samples(
    previous: &StabilityFrameSample,
    current: &StabilityFrameSample,
    comparison: &StabilityComparisonDeclaration,
) -> Result<StabilityComparisonResult, ContainedTaskError> {
    if previous.width != current.width
        || previous.height != current.height
        || previous.pixel_format != current.pixel_format
    {
        return Err(ContainedTaskError::new(
            ExecutionKernelCode::ContainedTaskStabilityComparisonFailed.code(),
        ));
    }
    match comparison.mode {
        StabilityComparisonMode::ExactPixelsV1 => {
            if previous.pixels == current.pixels {
                Ok(StabilityComparisonResult::Unchanged)
            } else {
                Ok(StabilityComparisonResult::Changed)
            }
        }
    }
}

#[derive(Debug, Default)]
struct StabilityTracker {
    previous: Option<StabilityFrameSample>,
    consecutive_unchanged: u32,
    /// #412 Lab B-3 (design §2.1 point 5): the run of one declared operation compares no steps:
    /// it records no stability trace and no step ends it by stability.
    off: bool,
}

enum StabilityTransition {
    Baseline {
        sample: StabilityFrameSample,
    },
    Comparison {
        sample: StabilityFrameSample,
        result: StabilityComparisonResult,
        prior_consecutive_unchanged: u32,
        new_consecutive_unchanged: u32,
        terminal_reason: Option<StabilityTerminalReason>,
    },
}

impl StabilityTracker {
    fn propose(
        &self,
        sample: StabilityFrameSample,
        declaration: &StabilityTerminationDeclaration,
        step_index: u32,
    ) -> Result<StabilityTransition, ContainedTaskError> {
        let Some(previous) = self.previous.as_ref() else {
            return Ok(StabilityTransition::Baseline { sample });
        };
        let result = compare_stability_samples(previous, &sample, &declaration.comparison)?;
        let prior_consecutive_unchanged = self.consecutive_unchanged;
        let new_consecutive_unchanged = match result {
            StabilityComparisonResult::Changed => 0,
            StabilityComparisonResult::Unchanged => {
                prior_consecutive_unchanged.checked_add(1).ok_or_else(|| {
                    ContainedTaskError::new(
                        ExecutionKernelCode::ContainedTaskStabilityCounterOverflow.code(),
                    )
                })?
            }
        };
        if new_consecutive_unchanged > declaration.consecutive_unchanged_threshold {
            return Err(ContainedTaskError::new(
                ExecutionKernelCode::ContainedTaskStabilityCounterInvalid.code(),
            ));
        }
        let completed_steps = step_index.checked_add(1).ok_or_else(|| {
            ContainedTaskError::new(
                ExecutionKernelCode::ContainedTaskStabilityCounterOverflow.code(),
            )
        })?;
        if completed_steps > declaration.max_steps {
            return Err(ContainedTaskError::new(
                ExecutionKernelCode::ContainedTaskStabilityCounterInvalid.code(),
            ));
        }
        let terminal_reason =
            if new_consecutive_unchanged == declaration.consecutive_unchanged_threshold {
                Some(StabilityTerminalReason::ConsecutiveUnchangedThresholdReached)
            } else if completed_steps == declaration.max_steps {
                Some(StabilityTerminalReason::MaxStepsReached)
            } else {
                None
            };
        Ok(StabilityTransition::Comparison {
            sample,
            result,
            prior_consecutive_unchanged,
            new_consecutive_unchanged,
            terminal_reason,
        })
    }

    fn commit(&mut self, transition: StabilityTransition) {
        match transition {
            StabilityTransition::Baseline { sample } => {
                self.previous = Some(sample);
                self.consecutive_unchanged = 0;
            }
            StabilityTransition::Comparison {
                sample,
                new_consecutive_unchanged,
                ..
            } => {
                self.previous = Some(sample);
                self.consecutive_unchanged = new_consecutive_unchanged;
            }
        }
    }
}

/// Validate the control wire declaration without preparing a task or opening assets.
pub fn validate_control_declaration(value: serde_json::Value) -> Result<(), ContainedTaskError> {
    parse_task_control_declaration(value).map(|_| ())
}

fn parse_task_control_declaration(
    value: serde_json::Value,
) -> Result<TaskControl, ContainedTaskError> {
    // Workflow #411 B15: `provides` is read apart, so its refusal names its rule.
    let provides = value.get("provides").map(remedies::parse_control_provides);
    // STORE-FG-1: so is `store_update`.
    let store_update = value.get("store_update").map(parse_store_update);
    // Workflow #463 V1: and `variables`, judged against what the package provides.
    let variables = value.get("variables").cloned();
    let mut control: TaskControl = serde_json::from_value(value).map_err(|_| {
        ContainedTaskError::new(ExecutionKernelCode::ContainedTaskControlInvalid.code())
    })?;
    if let Some(provides) = provides {
        control.provides = provides?;
    }
    if let Some(store_update) = store_update {
        control.store_update = Some(store_update?);
    }
    if let Some(variables) = variables {
        control.variables = remedies::parse_control_variables(&variables, &control.provides)?;
    }
    control.validate()?;
    Ok(control)
}

/// STORE-FG-1 (design §3): the reason of every `contained_task_control_invalid` refusal of the
/// `store_update` member.
const STORE_UPDATE_INVALID: &str = "store_update_invalid";
/// STORE-FG-1 (design §2.3, §3): the token of a store update package's prerequisite and startup
/// incompatibility (`reason=store_update` of the layer and startup refusals).
const STORE_UPDATE: &str = "store_update";

fn store_update_refusal() -> ContainedTaskError {
    ContainedTaskError::with_detail(
        ExecutionKernelCode::ContainedTaskControlInvalid.code(),
        format!("reason={STORE_UPDATE_INVALID}"),
    )
}

/// STORE-FG-1: the `store_update` member of a control declaration, read and checked by the
/// member's own rules ([`actingcommand_contract::validate_store_update`]); a refusal is
/// `contained_task_control_invalid` with `reason=store_update_invalid`.
fn parse_store_update(
    value: &serde_json::Value,
) -> Result<actingcommand_contract::StoreUpdateDeclaration, ContainedTaskError> {
    let declaration: actingcommand_contract::StoreUpdateDeclaration =
        serde_json::from_value(value.clone()).map_err(|_| store_update_refusal())?;
    actingcommand_contract::validate_store_update(&declaration)
        .map_err(|_| store_update_refusal())?;
    Ok(declaration)
}

#[derive(Debug, Clone, Deserialize)]
struct TaskControl {
    schema_version: String,
    package_id: String,
    execution_mode: String,
    game: String,
    server: String,
    resolution: Resolution,
    entry_task_id: String,
    #[serde(default, deserialize_with = "deserialize_non_null_option")]
    phases: Option<Vec<TaskPhase>>,
    #[serde(default)]
    capture_interval_ms: Option<u64>,
    #[serde(default)]
    timeout_ms: Option<u64>,
    #[serde(default)]
    step_timeout_ms: Option<u64>,
    #[serde(default)]
    max_steps: Option<u32>,
    #[serde(default)]
    stop_on_confirmation: Option<bool>,
    #[serde(default, deserialize_with = "deserialize_non_null_option")]
    stability_termination: Option<StabilityTerminationDeclaration>,
    /// Workflow #336 L2b: the package a `linear_steps` or (Workflow #373 NAV-3a)
    /// `navigable_route` package runs first when its entry does not pass, by package id
    /// (`contracts/linear-steps.md`, "Prerequisite packages").
    #[serde(default)]
    prerequisite_package_id: Option<String>,
    /// Workflow #411 B15 (contracts/remedies.md section 2.2): the capabilities the package
    /// provides, in declaration order; empty when it declares none. Read and checked apart from
    /// the other members ([`parse_task_control_declaration`]).
    #[serde(skip)]
    provides: Vec<actingcommand_contract::ProvidedCapability>,
    /// STORE-FG-1 (design §2): the store application the package's declared store steps tap in,
    /// and those steps; `None` for every other package. Read and checked apart from the other
    /// members ([`parse_task_control_declaration`]).
    #[serde(skip)]
    store_update: Option<actingcommand_contract::StoreUpdateDeclaration>,
    /// Workflow #463 V1 (contracts/package-variables.md): the variables the package declares, in
    /// declaration order; empty when it declares none. Read and checked apart from the other
    /// members ([`parse_task_control_declaration`]). Workflow #463 V2: a run reads each as
    /// `session.dispatch.parameter.<name>` ([`RunParameters`]).
    #[serde(skip)]
    variables: Vec<actingcommand_contract::PackageVariable>,
}

/// Workflow #336 L2b: a `prerequisite_package_id` is not empty, at most 256 bytes and has no
/// control character.
pub fn prerequisite_package_id_valid(package_id: &str) -> bool {
    !package_id.trim().is_empty()
        && package_id.len() <= MAX_PREREQUISITE_PACKAGE_ID_BYTES
        && !package_id.chars().any(char::is_control)
}

impl TaskControl {
    fn task_timeout(&self) -> EffectiveTimingValue {
        EffectiveTimingValue {
            milliseconds: self.timeout_ms.unwrap_or(DEFAULT_TASK_TIMEOUT_MS),
            source: if self.timeout_ms.is_some() {
                EffectiveTimingSource::Control
            } else {
                EffectiveTimingSource::Default
            },
        }
    }

    fn step_timeout(&self) -> EffectiveTimingValue {
        EffectiveTimingValue {
            milliseconds: self.step_timeout_ms.unwrap_or(DEFAULT_STEP_TIMEOUT_MS),
            source: if self.step_timeout_ms.is_some() {
                EffectiveTimingSource::Control
            } else {
                EffectiveTimingSource::Default
            },
        }
    }

    fn capture_interval(&self) -> EffectiveTimingValue {
        EffectiveTimingValue {
            milliseconds: self
                .capture_interval_ms
                .unwrap_or(DEFAULT_CAPTURE_INTERVAL_MS),
            source: if self.capture_interval_ms.is_some() {
                EffectiveTimingSource::Control
            } else {
                EffectiveTimingSource::Default
            },
        }
    }

    fn validate(&self) -> Result<(), ContainedTaskError> {
        if !matches!(
            self.schema_version.as_str(),
            CONTROL_SCHEMA | PHASED_CONTROL_SCHEMA
        ) || (self.phases.is_some() && self.schema_version != PHASED_CONTROL_SCHEMA)
            || self.package_id.trim().is_empty()
            || self.game.trim().is_empty()
            || self.server.trim().is_empty()
            || self.entry_task_id.trim().is_empty()
            || !matches!(
                self.execution_mode.as_str(),
                "recognize_only" | "navigable_route" | "in_page_guard" | "linear_steps"
            )
        {
            return Err(ContainedTaskError::new(
                ExecutionKernelCode::ContainedTaskControlInvalid.code(),
            ));
        }
        self.resolution.validate()?;
        // PERF-B1 (R2): admission bounds the interval by the largest ceiling the configuration
        // may set; the run checks the ceiling in effect (`check_declared_intervals`).
        validate_bounded(self.capture_interval_ms, MAX_DECLARED_INTERVAL_MS)?;
        validate_bounded(self.timeout_ms, MAX_TASK_TIMEOUT_MS)?;
        validate_bounded(self.step_timeout_ms, MAX_STEP_TIMEOUT_MS)?;
        if self
            .max_steps
            .is_some_and(|value| value == 0 || value > MAX_STEPS)
        {
            return Err(ContainedTaskError::new(
                ExecutionKernelCode::ContainedTaskControlInvalid.code(),
            ));
        }
        match (
            self.execution_mode.as_str(),
            self.stability_termination.as_ref(),
        ) {
            ("in_page_guard", Some(declaration)) => {
                declaration.validate(&self.resolution, self.max_steps)?;
            }
            (_, Some(_)) => {
                return Err(ContainedTaskError::new(
                    ExecutionKernelCode::ContainedTaskControlInvalid.code(),
                ));
            }
            (_, None) => {}
        }
        if let Some(prerequisite) = self.prerequisite_package_id.as_deref() {
            let invalid = |reason: &str| {
                ContainedTaskError::with_detail(
                    ExecutionKernelCode::ContainedTaskControlInvalid.code(),
                    format!("reason={reason}"),
                )
            };
            // Workflow #373 NAV-3a (M-373 §4.2): a `navigable_route` package (phased or not) may
            // declare one too; `in_page_guard` and `recognize_only` may not.
            if !matches!(
                self.execution_mode.as_str(),
                linear::LINEAR_STEPS | "navigable_route"
            ) {
                return Err(invalid("prerequisite_execution_mode"));
            }
            if !prerequisite_package_id_valid(prerequisite) {
                return Err(invalid(SharedCode::PrerequisiteIdInvalid.as_str()));
            }
            if prerequisite == self.package_id {
                return Err(invalid(SharedCode::PrerequisiteSelf.as_str()));
            }
        }
        // STORE-FG-1 (design §2.3): a store update package is a page graph or a step plan.
        if self.store_update.is_some()
            && !matches!(
                self.execution_mode.as_str(),
                linear::LINEAR_STEPS | "navigable_route"
            )
        {
            return Err(store_update_refusal());
        }
        Ok(())
    }
}

fn validate_bounded(value: Option<u64>, maximum: u64) -> Result<(), ContainedTaskError> {
    if value.is_some_and(|value| value == 0 || value > maximum) {
        Err(ContainedTaskError::new(
            ExecutionKernelCode::ContainedTaskControlInvalid.code(),
        ))
    } else {
        Ok(())
    }
}

#[derive(Debug, Clone, Copy, Deserialize)]
struct Resolution {
    width: u32,
    height: u32,
}

impl Resolution {
    fn validate(&self) -> Result<(), ContainedTaskError> {
        if self.width == 0 || self.height == 0 {
            Err(ContainedTaskError::new(
                ExecutionKernelCode::ContainedTaskResolutionInvalid.code(),
            ))
        } else {
            Ok(())
        }
    }

    // Workflow #392 DA-2a: `validate_frame`, the display adapter's frame gate, is in
    // `contained_task/display_gate.rs`.

    fn validate_point(&self, x: i32, y: i32) -> Result<(), ContainedTaskError> {
        if x < 0 || y < 0 || x >= self.width as i32 || y >= self.height as i32 {
            Err(ContainedTaskError::new(
                ExecutionKernelCode::ContainedTaskInputOutOfBounds.code(),
            ))
        } else {
            Ok(())
        }
    }
}

#[derive(Debug, Deserialize)]
struct TaskProgram {
    schema_version: String,
    task_id: String,
    game: String,
    #[serde(default)]
    server_scope: Vec<String>,
    coordinate_space: Resolution,
    #[serde(default)]
    entry_page: Option<EntryPageDeclaration>,
    #[serde(default, deserialize_with = "deserialize_non_null_option")]
    phases: Option<Vec<TaskPhase>>,
    #[serde(default, deserialize_with = "deserialize_non_null_option")]
    timeout_ms: Option<u64>,
    #[serde(default, deserialize_with = "deserialize_non_null_option")]
    max_steps: Option<u32>,
    #[serde(default)]
    target_page: Option<PageDeclaration>,
    #[serde(default)]
    error_pages: Vec<String>,
    #[serde(default)]
    scheduling_outcome: Option<SchedulingOutcomeDeclaration>,
    #[serde(default, deserialize_with = "deserialize_non_null_option")]
    post_admission_ocr: Option<serde_json::Value>,
    #[serde(default, deserialize_with = "deserialize_non_null_option")]
    resource_readings: Option<Vec<ResourceReadingDeclaration>>,
    /// Workflow #384 D2-S3.
    #[serde(default, deserialize_with = "deserialize_non_null_option")]
    resource_adjustments: Option<Vec<ResourceAdjustmentDeclaration>>,
    /// Workflow #522 BOOK-B2 (`contracts/resource-readings.md`, "Bookings"): what a run that
    /// succeeded books on the instance's book; admission checks it with the gate's one rule
    /// ([`TaskProgram::validate_bookings`]) and the run tells each confirmation it counts
    /// (`ContainedTaskTrace::ResourceBookingConfirmed`).
    #[serde(default, deserialize_with = "deserialize_non_null_option")]
    resource_bookings: Option<Vec<actingcommand_contract::ResourceBookingDeclaration>>,
    /// Workflow #450 FL-1b: the task's field lists, as the package writes them; admission reads
    /// them (`field_list::prepare_field_lists`).
    #[serde(default)]
    field_lists: field_list::TaskFieldLists,
    #[serde(default, deserialize_with = "deserialize_non_null_option")]
    stability_termination: Option<StabilityTerminationDeclaration>,
    #[serde(default)]
    recovery: Option<TaskRecovery>,
    #[serde(default)]
    defaults: TaskOperationDefaults,
    operations: Vec<TaskOperation>,
    /// Workflow #506 S1 (`contracts/linear-steps.md`, "A bounded loop"): a bounded loop of a
    /// `linear_steps` task's operations; linear admission reads it (`TaskProgram::validate_linear`).
    #[serde(default, rename = "loop")]
    linear_loop: Option<linear_loop::TaskLoop>,
    /// LINEAR-AGAIN (`contracts/linear-steps.md`, "Going again"): a block of a `linear_steps`
    /// task's operations gone through again from its start when the screen comes back to the
    /// block's first page; linear admission reads it (`TaskProgram::validate_linear`).
    #[serde(default)]
    again: Option<linear_again::TaskAgain>,
}

impl TaskProgram {
    /// Workflow #392 DA-5a: the task schema the program's `schema_version` names, if any.
    fn schema(&self) -> Option<TaskSchema> {
        TaskSchema::of(self.schema_version.as_str())
    }

    /// Workflow #392 DA-5a: whether the program's `schema_version` names `minimum` or a later
    /// task schema.
    fn schema_at_least(&self, minimum: TaskSchema) -> bool {
        TaskSchema::at_least(self.schema_version.as_str(), minimum)
    }

    /// The declaration rules of the reading marks (Workflow #335 S5b), refused with
    /// `contained_task_resource_reading_invalid`: a task schema before `0.8`
    /// (`schema_version_unsupported`), a task without `scheduling_outcome`
    /// (`scheduling_outcome_missing`), then each mark's own rule with the detail `<id>:<reason>`
    /// (Workflow #428 S168-4: a key under `inventory.list.` is
    /// `resource_reading_fact_key_invalid` or `resource_reading_capacity_fact_key_invalid`), then
    /// the rules of the marks together (their count, a repeated id or key).
    fn validate_reading_marks(&self) -> Result<(), ContainedTaskError> {
        let Some(readings) = &self.resource_readings else {
            return Ok(());
        };
        let invalid = |detail: String| {
            ContainedTaskError::with_detail(
                ExecutionKernelCode::ContainedTaskResourceReadingInvalid.code(),
                detail,
            )
        };
        if !self.schema_at_least(TaskSchema::V0_8) {
            return Err(invalid("schema_version_unsupported".to_owned()));
        }
        if self.scheduling_outcome.is_none() {
            return Err(invalid("scheduling_outcome_missing".to_owned()));
        }
        for reading in readings {
            reading
                .validate()
                .map_err(|code| invalid(format!("{}:{}", reading.id, code.as_str())))?;
        }
        validate_resource_readings(readings).map_err(|code| invalid(code.as_str().to_owned()))
    }

    /// Workflow #522 BOOK-B2 (`contracts/resource-readings.md`, "Bookings", "Declaration"): the
    /// task's bookings follow the declaration gate's one rule
    /// ([`actingcommand_contract::validate_resource_bookings`]), against the same task: its
    /// schema, its scheduling outcome, its operations (a `read_list` or `wait` step counts no
    /// confirmation), the ids of its marks, adjustments and lists, its completion-time marks' keys
    /// and its adjustments. A refusal is `contained_task_resource_reading_invalid` with the detail
    /// `<id>:<member>`, `<id>:<rule>` or the task's member.
    fn validate_bookings(&self) -> Result<(), ContainedTaskError> {
        let Some(bookings) = &self.resource_bookings else {
            return Ok(());
        };
        let readings = self.resource_readings.as_deref().unwrap_or_default();
        let adjustments = self.resource_adjustments.as_deref().unwrap_or_default();
        let operations = self
            .operations
            .iter()
            .map(|operation| {
                (
                    operation.id.as_str(),
                    operation.read_list.is_none() && operation.wait.is_none(),
                )
            })
            .collect::<Vec<_>>();
        let taken_ids = readings
            .iter()
            .map(|reading| reading.id.clone())
            .chain(adjustments.iter().map(|adjustment| adjustment.id.clone()))
            .chain(self.field_lists.declared_ids())
            .chain(
                self.operations
                    .iter()
                    .filter(|operation| operation.read_list.is_some())
                    .map(|operation| operation.id.clone()),
            )
            .collect::<BTreeSet<_>>();
        let completion_keys = readings
            .iter()
            .filter(|reading| reading.value.is_timestamp())
            .flat_map(|reading| reading.fact_keys().map(str::to_owned))
            .collect::<BTreeSet<_>>();
        let adjusted = adjustments
            .iter()
            .map(|adjustment| (adjustment.operation_id.clone(), adjustment.fact_key.clone()))
            .collect::<BTreeSet<_>>();
        actingcommand_contract::validate_resource_bookings(
            bookings,
            actingcommand_contract::ResourceBookingTask {
                schema_version: &self.schema_version,
                scheduling: self.scheduling_outcome.as_ref(),
                operations: &operations,
                taken_ids: &taken_ids,
                completion_keys: &completion_keys,
                adjusted: &adjusted,
            },
        )
        .map_err(|refusal| {
            ContainedTaskError::with_detail(
                ExecutionKernelCode::ContainedTaskResourceReadingInvalid.code(),
                refusal.detail(),
            )
        })
    }

    fn validate(
        &self,
        control: &TaskControl,
        bundle: &LoadedBundle,
        detector: &PageDetector,
    ) -> Result<(), ContainedTaskError> {
        // MARK-LOUD ML8 (Workflow #411 A39's form): each public check of the task declaration
        // against its schema and its control declaration refuses with
        // `contained_task_program_invalid` naming its rule (`program_problem`), the task
        // declaration's path and the refused member, in this order; what is refused is as before.
        let path = bundle.operation_path();
        let post_admission_ocr_valid = match self.schema() {
            Some(TaskSchema::V0_3 | TaskSchema::V0_4 | TaskSchema::V0_5 | TaskSchema::V0_6) => {
                self.post_admission_ocr.is_none()
            }
            Some(TaskSchema::V0_7) => self.post_admission_ocr.as_ref().is_some_and(|value| {
                serde_json::from_value::<PostAdmissionOcrDeclaration>(value.clone()).is_ok()
            }),
            Some(TaskSchema::V0_8) => self.post_admission_ocr.as_ref().is_some_and(|value| {
                serde_json::from_value::<OcrFieldsDeclaration>(value.clone()).is_ok()
            }),
            // Workflow #428 OCR-SCALE-1: schema 0.9 may declare fields, the schema 0.8 form. The
            // schema 0.7 comparison stays out: it selects the run's scheduling key, and the keyed
            // ends only schema 0.9 has would be a second source (`finish_success_with_key`).
            Some(TaskSchema::V0_9) => self.post_admission_ocr.as_ref().is_none_or(|value| {
                serde_json::from_value::<OcrFieldsDeclaration>(value.clone()).is_ok()
            }),
            None => {
                return Err(program_refusal(
                    ProgramProblem::SchemaVersionUnknown,
                    path,
                    "/schema_version",
                ));
            }
        };
        if !post_admission_ocr_valid {
            return Err(program_refusal(
                ProgramProblem::PostAdmissionOcrInvalid,
                path,
                "/post_admission_ocr",
            ));
        }
        if !self.schema_at_least(TaskSchema::V0_9)
            && matches!(self.entry_page, Some(EntryPageDeclaration::Set(_)))
        {
            return Err(program_refusal(
                ProgramProblem::EntryPageSetUnsupported,
                path,
                "/entry_page",
            ));
        }
        if self.task_id != control.entry_task_id {
            return Err(program_refusal(
                ProgramProblem::TaskIdMismatch,
                path,
                "/task_id",
            ));
        }
        if self.game != control.game {
            return Err(program_refusal(ProgramProblem::GameMismatch, path, "/game"));
        }
        if !self.server_scope.is_empty()
            && !self
                .server_scope
                .iter()
                .any(|value| value == &control.server)
        {
            return Err(program_refusal(
                ProgramProblem::ServerOutOfScope,
                path,
                "/server_scope",
            ));
        }
        if self.coordinate_space.width != control.resolution.width {
            return Err(program_refusal(
                ProgramProblem::CoordinateSpaceMismatch,
                path,
                "/coordinate_space/width",
            ));
        }
        if self.coordinate_space.height != control.resolution.height {
            return Err(program_refusal(
                ProgramProblem::CoordinateSpaceMismatch,
                path,
                "/coordinate_space/height",
            ));
        }
        if let Some(index) = self
            .error_pages
            .iter()
            .position(|value| value.trim().is_empty())
        {
            return Err(program_refusal(
                ProgramProblem::ErrorPageBlank,
                path,
                &format!("/error_pages/{index}"),
            ));
        }
        self.validate_task_timeout(control, path)?;
        self.validate_task_max_steps(control, path)?;
        self.validate_reading_marks()?;
        // Workflow #384 D2-S3: the adjustments follow the marks' declaration rules, each names
        // one of the task's operations, and one read after its operation has a mark of its key.
        if let Some(adjustments) = &self.resource_adjustments {
            let invalid = |reason: &str| {
                ContainedTaskError::with_detail(
                    ExecutionKernelCode::ContainedTaskResourceReadingInvalid.code(),
                    reason,
                )
            };
            if !self.schema_at_least(TaskSchema::V0_8) {
                return Err(invalid("schema_version_unsupported"));
            }
            if self.scheduling_outcome.is_none() {
                return Err(invalid("scheduling_outcome_missing"));
            }
            let operation_ids = self
                .operations
                .iter()
                .map(|operation| operation.id.as_str())
                .collect::<Vec<_>>();
            validate_resource_adjustments(
                adjustments,
                self.resource_readings.as_deref(),
                &operation_ids,
            )
            .map_err(|code| invalid(code.as_str()))?;
        }
        self.validate_bookings()?;
        if self.schema_at_least(TaskSchema::V0_9)
            != (control.schema_version == PHASED_CONTROL_SCHEMA)
            || self.phases != control.phases
            || (self.phases.is_some() && !self.schema_at_least(TaskSchema::V0_9))
        {
            return Err(ContainedTaskError::new(
                ExecutionKernelCode::ContainedTaskPhasesInvalid.code(),
            ));
        }
        // Workflow #336: a step plan replaces the page-graph checks below. Workflow #407 LOAD-2:
        // its `expect_after.loading` and wait pages first.
        if control.execution_mode == linear::LINEAR_STEPS {
            self.validate_loading(control, detector, bundle.operation_path())?;
            return self.validate_linear(control, detector).map(|_| ());
        }
        // Workflow #506 S1: a loop is a `linear_steps` declaration.
        if self.linear_loop.is_some() {
            return Err(ContainedTaskError::with_detail(
                ExecutionKernelCode::ContainedTaskProgramInvalid.code(),
                format!(
                    "{} requires {}",
                    linear_loop::LOOP_MEMBER,
                    linear::LINEAR_STEPS
                ),
            ));
        }
        // LINEAR-AGAIN: so is `again`.
        if self.again.is_some() {
            return Err(ContainedTaskError::with_detail(
                ExecutionKernelCode::ContainedTaskProgramInvalid.code(),
                format!(
                    "{} requires {}",
                    linear_again::AGAIN_MEMBER,
                    linear::LINEAR_STEPS
                ),
            ));
        }
        validate_stability_contract(control, self)?;
        // Workflow #373 NAV-3b: an entry page set is checked and resolved first.
        self.entry_page_set(control, detector)?;
        let target_pages = self.target_pages()?;
        if self.operations.is_empty() {
            // Workflow #428 OCR-SCALE-1: a fields task of schema 0.8 or 0.9 reads without input.
            if !self.schema_at_least(TaskSchema::V0_8)
                || self.post_admission_ocr.is_none()
                || self.recovery.is_some()
            {
                // Workflow #411 A39: the refusal names its rule and the refused member.
                return Err(program_refusal(
                    ProgramProblem::OperationsEmpty,
                    bundle.operation_path(),
                    "/operations",
                ));
            }
            let fields: OcrFieldsDeclaration =
                serde_json::from_value(self.post_admission_ocr.clone().unwrap_or_default())
                    .map_err(|_| {
                        ContainedTaskError::new(SharedCode::OcrFieldsDeclarationInvalid.code())
                    })?;
            let scheduling = self.scheduling_outcome.as_ref().ok_or_else(|| {
                ContainedTaskError::new(SharedCode::OcrFieldsOutcomeInvalid.code())
            })?;
            fields
                .validate_zero_input_task(
                    &self.game,
                    &control.execution_mode,
                    control.stop_on_confirmation.unwrap_or(true),
                    &target_pages,
                    scheduling,
                )
                .map_err(ContainedTaskError::new)?;
        }
        validate_page_references(&control.game, &target_pages, detector)?;
        validate_page_references(&control.game, &self.error_pages, detector)?;
        validate_page_set_overlap(&control.game, &target_pages, &self.error_pages, detector)?;
        if let Some(declaration) = &self.scheduling_outcome {
            validate_scheduling_outcome_execution_mode(control)?;
            declaration.validate().map_err(|_| {
                ContainedTaskError::new(
                    ExecutionKernelCode::ContainedTaskOutcomeDeclarationInvalid.code(),
                )
            })?;
            // Workflow #390 OUT-2: each designated operation of either form names one operation
            // of the task; a designated effect set is a task schema `0.9` declaration.
            if declaration
                .designated_operations()
                .into_iter()
                .any(|designated| {
                    self.operations
                        .iter()
                        .filter(|operation| operation.id == designated)
                        .count()
                        != 1
                })
                || (declaration.designated_effects().is_some()
                    && !self.schema_at_least(TaskSchema::V0_9))
            {
                return Err(ContainedTaskError::new(
                    ExecutionKernelCode::ContainedTaskOutcomeDeclarationInvalid.code(),
                ));
            }
            let terminal_pages = declaration
                .mappings()
                .iter()
                .flat_map(|mapping| mapping.terminal_pages().iter().cloned())
                .collect::<BTreeSet<_>>()
                .into_iter()
                .collect::<Vec<_>>();
            validate_page_references(&control.game, &terminal_pages, detector)?;
            validate_page_set_overlap(&control.game, &terminal_pages, &self.error_pages, detector)?;
        }
        // Workflow #428 S168-4: the members of every `read_list` step, before the common
        // operation checks; its references with the recognition pack (`prepare_list_readings`).
        self.validate_list_reading_members()?;
        // #411 B36/B19 (A35-S3): wait steps and wait pages, before the common operation checks;
        // Workflow #407 LOAD-2: then each confirmation's `loading`.
        self.validate_wait_steps(control, detector, bundle.operation_path())?;
        self.validate_loading(control, detector, bundle.operation_path())?;
        let mut operation_ids = BTreeSet::new();
        for operation in &self.operations {
            operation.validate(control, self.defaults, &self.schema_version)?;
            if operation.transition.is_some() {
                return Err(ContainedTaskError::with_detail(
                    ExecutionKernelCode::ContainedTaskOperationInvalid.code(),
                    format!(
                        "operation={} transition requires {}",
                        operation.id,
                        linear::LINEAR_STEPS
                    ),
                ));
            }
            if operation.optional.is_some() {
                return Err(ContainedTaskError::with_detail(
                    ExecutionKernelCode::ContainedTaskOperationInvalid.code(),
                    format!(
                        "operation={} optional requires {}",
                        operation.id,
                        linear::LINEAR_STEPS
                    ),
                ));
            }
            // Workflow #463 KP-1: a key step is a `linear_steps` declaration.
            if operation.key.is_some() {
                return Err(ContainedTaskError::with_detail(
                    ExecutionKernelCode::ContainedTaskOperationInvalid.code(),
                    format!(
                        "operation={} key requires {}",
                        operation.id,
                        linear::LINEAR_STEPS
                    ),
                ));
            }
            // Workflow #501 S3 (E2): so is an external step.
            if operation.external.is_some() {
                return Err(ContainedTaskError::with_detail(
                    ExecutionKernelCode::ContainedTaskOperationInvalid.code(),
                    format!(
                        "operation={} {} requires {}",
                        operation.id,
                        external_step::EXTERNAL_MEMBER,
                        linear::LINEAR_STEPS
                    ),
                ));
            }
            // Workflow #477 LR-1: so is a press count.
            if operation.presses.is_some() {
                return Err(ContainedTaskError::with_detail(
                    ExecutionKernelCode::ContainedTaskOperationInvalid.code(),
                    format!(
                        "operation={} presses requires {}",
                        operation.id,
                        linear::LINEAR_STEPS
                    ),
                ));
            }
            let destination_pages = operation.destination_pages()?;
            validate_page_references(&control.game, &destination_pages, detector)?;
            validate_page_set_overlap(
                &control.game,
                &destination_pages,
                &self.error_pages,
                detector,
            )?;
            if !operation_ids.insert(&operation.id) {
                return Err(ContainedTaskError::new(
                    ExecutionKernelCode::ContainedTaskProgramInvalid.code(),
                ));
            }
        }
        if let Some(phases) = &self.phases {
            validate_task_phases_located(
                &control.game,
                phases,
                &self
                    .operations
                    .iter()
                    .map(|operation| operation.id.as_str())
                    .collect::<Vec<_>>(),
            )
            .map_err(phase_refusal)?;
            if control.execution_mode != "navigable_route"
                || !control.stop_on_confirmation.unwrap_or(true)
                || self.entry_page.is_none()
                || self.scheduling_outcome.is_none()
                || self.recovery.is_some()
                || self.stability_termination.is_some()
            {
                return Err(ContainedTaskError::new(
                    ExecutionKernelCode::ContainedTaskPhasesInvalid.code(),
                ));
            }
            if let Some(page) = self.single_entry_page() {
                validate_page_references(&control.game, &[page.to_owned()], detector)?;
            }
            for phase in phases {
                validate_page_references(&control.game, &phase.target_pages, detector)?;
                validate_page_set_overlap(
                    &control.game,
                    &phase.target_pages,
                    &self.error_pages,
                    detector,
                )?;
                // #411 B5/B14: a stage's end pages and entry pages are pages of the package.
                for pages in [&phase.end_pages, &phase.entry_pages].into_iter().flatten() {
                    validate_page_references(&control.game, pages, detector)?;
                }
            }
            // #411 B5: no stage's end page is an error page.
            actingcommand_contract::validate_phase_end_pages_located(
                &control.game,
                phases,
                &self.error_pages,
            )
            .map_err(phase_refusal)?;
            let canonical = |pages: &[String]| {
                pages
                    .iter()
                    .map(|page| crate::canonical_page_anchor(&control.game, page))
                    .collect::<BTreeSet<_>>()
            };
            if canonical(&phases.last().unwrap().target_pages) != canonical(&target_pages) {
                return Err(ContainedTaskError::new(
                    ExecutionKernelCode::ContainedTaskPhasesInvalid.code(),
                ));
            }
            for operation in &self.operations {
                if phases
                    .iter()
                    .any(|phase| phase.operations.contains(&operation.id))
                    && operation.destination_pages()?.is_empty()
                {
                    return Err(ContainedTaskError::new(
                        ExecutionKernelCode::ContainedTaskPhasesInvalid.code(),
                    ));
                }
                if self.scheduling_outcome.as_ref().is_some_and(|outcome| {
                    outcome
                        .designated_operations()
                        .contains(&operation.id.as_str())
                }) && operation
                    .retry_policy(self.defaults, control.task_timeout().milliseconds)?
                    .is_some_and(|policy| policy.retryable())
                {
                    return Err(ContainedTaskError::new(
                        ExecutionKernelCode::ContainedTaskPhasesInvalid.code(),
                    ));
                }
            }
        }
        if let Some(declaration) = &self.scheduling_outcome
            && self.phases.is_none()
        {
            let observable_pages = detector.page_ids().map(str::to_owned).collect::<Vec<_>>();
            // Workflow #373 NAV-3b: coverage starts at every page of an entry page set.
            match self.required_entry(control, detector)? {
                Some(required) => {
                    for page in &required.pages {
                        validate_scheduling_outcome_coverage(
                            Some(page),
                            &control.game,
                            &target_pages,
                            &observable_pages,
                            &self.operations,
                            declaration,
                        )?;
                    }
                }
                None => validate_scheduling_outcome_coverage(
                    None,
                    &control.game,
                    &target_pages,
                    &observable_pages,
                    &self.operations,
                    declaration,
                )?,
            }
        }
        if let Some(phases) = &self.phases {
            let operations = self.phase_operations()?;
            // Workflow #373 NAV-3b: a single entry page starts the first stage; each page of an
            // entry page set starts the one stage it is mapped to.
            let required = self.required_entry(control, detector)?;
            let entries = match (&self.entry_page, &required) {
                (Some(EntryPageDeclaration::Set(_)), Some(required)) => required
                    .pages
                    .iter()
                    .zip(&required.phases)
                    .map(|(page, phase)| TaskPhaseEntry {
                        phase: *phase,
                        page: page.as_str(),
                    })
                    .collect::<Vec<_>>(),
                _ => vec![TaskPhaseEntry {
                    phase: 0,
                    page: self.single_entry_page().unwrap_or_default(),
                }],
            };
            actingcommand_contract::validate_phased_route_located(
                &control.game,
                &entries,
                phases,
                &target_pages,
                &operations,
                self.scheduling_outcome.as_ref().unwrap(),
            )
            .map_err(phase_refusal)?;
        }
        self.validate_recovery(bundle)?;
        Ok(())
    }

    /// Workflow #308 SEL-L4b (S0 §1.4 (e)): a task whose post-admission OCR comparison supplies
    /// the scheduling outcome declares no `on_empty`, because one run would have two sources for
    /// its key; a task with post-admission fields declares one only when the fields' pages
    /// include the `from` page of every `on_empty` step, so the collector saw its frame. Both
    /// refusals are `contained_task_select_invalid`.
    fn validate_on_empty_post_admission(
        &self,
        control: &TaskControl,
        comparison: bool,
        fields: Option<&PreparedOcrFields>,
    ) -> Result<(), ContainedTaskError> {
        for operation in &self.operations {
            if operation.on_empty_key().is_none() {
                continue;
            }
            let refuse = |detail: &str| {
                ContainedTaskError::with_detail(
                    ExecutionKernelCode::ContainedTaskSelectInvalid.code(),
                    format!("operation={} on_empty {detail}", operation.id),
                )
            };
            if comparison {
                return Err(refuse("post_admission_ocr=comparison"));
            }
            if fields.is_some_and(|fields| {
                !fields
                    .declaration
                    .page_ids
                    .iter()
                    .any(|page| crate::page_anchor_matches(&control.game, &operation.from, page))
            }) {
                return Err(refuse("post_admission_fields=from_page_absent"));
            }
        }
        Ok(())
    }

    /// Workflow #396 REC-1: a `verify_text` guard names a locate OCR target, and the text
    /// reads of every guard, one consumer each, stay within the static budget of
    /// `contracts/ocr-fields.md`; an exceeded budget is a refused declaration at the guard.
    fn validate_text_reads(
        &self,
        operation_path: &str,
        evaluator: &RecognitionEvaluator,
    ) -> Result<(), ContainedTaskError> {
        for (index, operation) in self.operations.iter().enumerate() {
            let Some(guard) = &operation.guard else {
                continue;
            };
            if guard
                .verify_text
                .as_deref()
                .is_some_and(|text| !evaluator.locates_text(text))
            {
                return Err(ContainedTaskError::with_detail(
                    ExecutionKernelCode::ContainedTaskGuardInvalid.code(),
                    format!("operation={} verify_text={}", operation.id, guard.target_id),
                ));
            }
            let mut count = actingcommand_recognition_pack::TextReadCount::default();
            if let Err(overrun) = evaluator.count_text_reads(&mut count, &guard.target_id) {
                let mut refused = ContainedTaskError::with_detail(
                    SharedCode::ResourceDeclarationInvalid.code(),
                    format!(
                        "operation={} text_read_budget={} used={} limit={}",
                        operation.id, overrun.budget, overrun.used, overrun.limit
                    ),
                );
                refused.declaration_issue =
                    Some(Box::new(actingcommand_contract::ResourceDeclarationIssue {
                        declaration_file: operation_path.to_owned(),
                        field_path: format!("/operations/{index}/guard"),
                        schema_version: Some(self.schema_version.clone()),
                        reason: actingcommand_contract::ResourceDeclarationReason::InvalidValue,
                    }));
                return Err(refused);
            }
        }
        Ok(())
    }

    fn required_home_entry_page(
        &self,
        control: &TaskControl,
        detector: &PageDetector,
    ) -> Result<Option<String>, ContainedTaskError> {
        // Workflow #336: a step plan waits for its first step itself; no host entry preflight.
        if control.execution_mode == linear::LINEAR_STEPS {
            return Ok(None);
        }
        // Workflow #373 NAV-3a (M-373 §4.2): a page-graph package that declares a prerequisite
        // package has its entry checked first, whatever page it is; without a page to check
        // (no `entry_page`, or `any`) there is nothing the prerequisite package could lead to.
        if control.prerequisite_package_id.is_some() {
            return match self.single_entry_page() {
                Some(page) if page != linear::ANY_PAGE => {
                    resolve_page_reference(&control.game, page, detector).map(Some)
                }
                _ => Err(ContainedTaskError::with_detail(
                    ExecutionKernelCode::ContainedTaskControlInvalid.code(),
                    "reason=prerequisite_requires_page_entry",
                )),
            };
        }
        Ok(self
            .single_entry_page()
            .filter(|page| {
                self.phases.is_some() || crate::canonical_page_anchor(&control.game, page) == "home"
            })
            .map(|page| resolve_page_reference(&control.game, page, detector))
            .transpose()?
            .filter(|page| self.phases.is_some() || detector.page_uses_any_of(page)))
    }

    /// The `entry_page` string; `None` without one and for an entry page set (Workflow #373
    /// NAV-3b).
    fn single_entry_page(&self) -> Option<&str> {
        match &self.entry_page {
            Some(EntryPageDeclaration::Page(page)) => Some(page.as_str()),
            Some(EntryPageDeclaration::Set(_)) | None => None,
        }
    }

    /// Workflow #373 NAV-3b: the detector pages of an entry page set, in declared order, or
    /// `None` when `entry_page` is no set. A refused set is `contained_task_entry_pages_invalid`
    /// with its `entry_problem`.
    fn entry_page_set(
        &self,
        control: &TaskControl,
        detector: &PageDetector,
    ) -> Result<Option<Vec<String>>, ContainedTaskError> {
        let Some(EntryPageDeclaration::Set(pages)) = &self.entry_page else {
            return Ok(None);
        };
        validate_entry_page_set(&control.game, pages).map_err(entry_pages_invalid)?;
        let mut resolved = Vec::with_capacity(pages.len());
        for page in pages {
            let page = resolve_page_reference(&control.game, page, detector)
                .map_err(|_| entry_pages_invalid(EntryProblem::Unresolved))?;
            if resolved.contains(&page) {
                return Err(entry_pages_invalid(EntryProblem::Duplicate));
            }
            resolved.push(page);
        }
        Ok(Some(resolved))
    }

    /// The entry a run must see first (Workflow #373 NAV-3b). An entry page set is always
    /// required, each page with the stage it starts; a single entry page keeps the rule of
    /// `required_home_entry_page` and starts the first stage.
    fn required_entry(
        &self,
        control: &TaskControl,
        detector: &PageDetector,
    ) -> Result<Option<RequiredEntryPages>, ContainedTaskError> {
        if control.execution_mode == linear::LINEAR_STEPS {
            return Ok(None);
        }
        let Some(pages) = self.entry_page_set(control, detector)? else {
            return Ok(self
                .required_home_entry_page(control, detector)?
                .map(RequiredEntryPages::single));
        };
        let phases = match &self.phases {
            Some(phases) => {
                let operations = self.phase_operations()?;
                pages
                    .iter()
                    .map(|page| {
                        phase_entry_start(&control.game, page, phases, &operations).map_err(
                            |problem| {
                                let starts =
                                    phase_entry_starts(&control.game, page, phases, &operations);
                                phase_start_invalid(problem, page, phases, &starts)
                            },
                        )
                    })
                    .collect::<Result<Vec<_>, _>>()?
            }
            None => vec![0; pages.len()],
        };
        Ok(Some(RequiredEntryPages { pages, phases }))
    }

    /// The operations as the shared phase checks read them.
    fn phase_operations(&self) -> Result<Vec<TaskPhaseOperation<'_>>, ContainedTaskError> {
        self.operations
            .iter()
            .map(|operation| {
                Ok(TaskPhaseOperation {
                    id: &operation.id,
                    from: &operation.from,
                    destinations: operation.destination_pages()?,
                    retryable: operation.retryable.unwrap_or(false),
                    may_be_passed_over: operation.may_be_passed_over(),
                    on_empty_key: operation.on_empty_key(),
                    on_empty_passed_over_key: operation.on_empty_passed_over_key(),
                    max_runs: operation.phase_run_cap(),
                    on_guard_refused_key: operation.on_guard_refused_key(),
                    on_timeout_key: operation.wait_on_timeout_key(),
                })
            })
            .collect::<Result<Vec<_>, ContainedTaskError>>()
    }

    /// The task's `timeout_ms` against its control's: none before task schema 0.7, from 0.7 on
    /// none or the control's own. MARK-LOUD ML8: a refusal names its rule (`timeout_mismatch`),
    /// the task declaration's `path` and the member `/timeout_ms`.
    fn validate_task_timeout(
        &self,
        control: &TaskControl,
        path: &str,
    ) -> Result<(), ContainedTaskError> {
        let valid = match self.schema() {
            Some(TaskSchema::V0_3 | TaskSchema::V0_4 | TaskSchema::V0_5 | TaskSchema::V0_6) => {
                self.timeout_ms.is_none()
            }
            Some(TaskSchema::V0_7 | TaskSchema::V0_8 | TaskSchema::V0_9) => self
                .timeout_ms
                .is_none_or(|timeout_ms| control.timeout_ms == Some(timeout_ms)),
            None => {
                return Err(program_refusal(
                    ProgramProblem::SchemaVersionUnknown,
                    path,
                    "/schema_version",
                ));
            }
        };
        if valid {
            Ok(())
        } else {
            Err(program_refusal(
                ProgramProblem::TimeoutMismatch,
                path,
                "/timeout_ms",
            ))
        }
    }

    /// The task's `max_steps` against its control's: none before task schema 0.7, from 0.7 on
    /// none or one within 1..=1000 that is the control's own. MARK-LOUD ML8: a refusal names its
    /// rule (`max_steps_mismatch`), the task declaration's `path` and the member `/max_steps`.
    fn validate_task_max_steps(
        &self,
        control: &TaskControl,
        path: &str,
    ) -> Result<(), ContainedTaskError> {
        let valid = match self.schema() {
            Some(TaskSchema::V0_3 | TaskSchema::V0_4 | TaskSchema::V0_5 | TaskSchema::V0_6) => {
                self.max_steps.is_none()
            }
            Some(TaskSchema::V0_7 | TaskSchema::V0_8 | TaskSchema::V0_9) => {
                self.max_steps.is_none_or(|max_steps| {
                    (1..=MAX_STEPS).contains(&max_steps) && control.max_steps == Some(max_steps)
                })
            }
            None => {
                return Err(program_refusal(
                    ProgramProblem::SchemaVersionUnknown,
                    path,
                    "/schema_version",
                ));
            }
        };
        if valid {
            Ok(())
        } else {
            Err(program_refusal(
                ProgramProblem::MaxStepsMismatch,
                path,
                "/max_steps",
            ))
        }
    }

    fn prepare_post_admission_ocr(
        &self,
        control: &TaskControl,
        bundle: &LoadedBundle,
        detector: &PageDetector,
        evaluator: &RecognitionEvaluator,
    ) -> Result<Option<PreparedPostAdmissionOcr>, ContainedTaskError> {
        if self.schema_version != "0.7" {
            return Ok(None);
        }
        let Some(declaration) = &self.post_admission_ocr else {
            return Ok(None);
        };
        let declaration: PostAdmissionOcrDeclaration = serde_json::from_value(declaration.clone())
            .map_err(|_| {
                ContainedTaskError::new(
                    ExecutionKernelCode::ContainedTaskPostAdmissionOcrInvalid.code(),
                )
            })?;
        declaration.validate()?;
        let page_ids = declaration
            .page_ids()?
            .into_iter()
            .map(str::to_owned)
            .collect::<Vec<_>>();
        let target_ids = declaration
            .target_ids()?
            .into_iter()
            .map(str::to_owned)
            .collect::<Vec<_>>();
        validate_page_references(&control.game, &page_ids, detector)?;
        validate_post_admission_ocr_page_gate(control, bundle, &page_ids)?;
        for target_id in &target_ids {
            validate_post_admission_ocr_target(control, evaluator, target_id)?;
        }
        let scheduling = self.scheduling_outcome.as_ref().ok_or_else(|| {
            ContainedTaskError::new(
                ExecutionKernelCode::ContainedTaskPostAdmissionOcrOutcomeMissing.code(),
            )
        })?;
        if scheduling
            .mappings()
            .iter()
            .filter(|mapping| mapping.outcome_key() == declaration.outcome_key)
            .count()
            != 1
        {
            return Err(ContainedTaskError::new(
                ExecutionKernelCode::ContainedTaskPostAdmissionOcrOutcomeInvalid.code(),
            ));
        }
        let relative_path = format!("operations/{}/{}", self.task_id, declaration.truth_set.path);
        let bytes = bundle.resource_entry(&relative_path).map_err(|_| {
            ContainedTaskError::with_detail(
                ExecutionKernelCode::ContainedTaskPostAdmissionOcrTruthMissing.code(),
                relative_path.clone(),
            )
        })?;
        // Workflow #336 PKG-S2: a declared `sha256` is ignored; only the size bound applies to the
        // bytes.
        if u64::try_from(bytes.len()).map_or(true, |size| size > declaration.limits.max_total_bytes)
        {
            return Err(ContainedTaskError::with_detail(
                ExecutionKernelCode::ContainedTaskPostAdmissionOcrTruthMismatch.code(),
                relative_path,
            ));
        }
        let truth: PostAdmissionOcrTruthSet = serde_json::from_slice(bytes).map_err(|_| {
            ContainedTaskError::new(
                ExecutionKernelCode::ContainedTaskPostAdmissionOcrTruthInvalid.code(),
            )
        })?;
        let truth_schema_v2 = match truth.schema_version.as_str() {
            POST_ADMISSION_OCR_TRUTH_SCHEMA_V1 if truth.aliases.is_none() => false,
            POST_ADMISSION_OCR_TRUTH_SCHEMA_V2 => true,
            _ => {
                return Err(ContainedTaskError::new(
                    ExecutionKernelCode::ContainedTaskPostAdmissionOcrTruthInvalid.code(),
                ));
            }
        };
        if truth.items.is_empty()
            || u32::try_from(truth.items.len())
                .map_or(true, |count| count > declaration.limits.max_truth_entries)
        {
            return Err(ContainedTaskError::new(
                ExecutionKernelCode::ContainedTaskPostAdmissionOcrTruthInvalid.code(),
            ));
        }
        let max_string_bytes =
            usize::try_from(declaration.limits.max_string_bytes).map_err(|_| {
                ContainedTaskError::new(
                    ExecutionKernelCode::ContainedTaskPostAdmissionOcrInvalid.code(),
                )
            })?;
        let mut normalized = BTreeSet::new();
        for item in truth.items {
            if item.len() > max_string_bytes {
                return Err(ContainedTaskError::new(
                    ExecutionKernelCode::ContainedTaskPostAdmissionOcrTruthInvalid.code(),
                ));
            }
            let item = normalize_post_admission_ocr(&item, declaration.normalization);
            if item.is_empty() || item.len() > max_string_bytes || !normalized.insert(item) {
                return Err(ContainedTaskError::new(
                    ExecutionKernelCode::ContainedTaskPostAdmissionOcrTruthInvalid.code(),
                ));
            }
        }
        let mut aliases = BTreeMap::new();
        if let Some(truth_aliases) = truth.aliases {
            if truth_aliases.len() > MAX_POST_ADMISSION_OCR_ALIASES {
                return Err(ContainedTaskError::new(
                    ExecutionKernelCode::ContainedTaskPostAdmissionOcrTruthInvalid.code(),
                ));
            }
            for alias in truth_aliases {
                if alias.observed.len() > max_string_bytes
                    || alias.canonical.len() > max_string_bytes
                {
                    return Err(ContainedTaskError::new(
                        ExecutionKernelCode::ContainedTaskPostAdmissionOcrTruthInvalid.code(),
                    ));
                }
                let observed =
                    normalize_post_admission_ocr(&alias.observed, declaration.normalization);
                let canonical =
                    normalize_post_admission_ocr(&alias.canonical, declaration.normalization);
                if observed.is_empty()
                    || canonical.is_empty()
                    || observed.len() > max_string_bytes
                    || canonical.len() > max_string_bytes
                    || normalized.contains(&observed)
                    || !normalized.contains(&canonical)
                    || aliases.insert(observed, canonical).is_some()
                {
                    return Err(ContainedTaskError::new(
                        ExecutionKernelCode::ContainedTaskPostAdmissionOcrTruthInvalid.code(),
                    ));
                }
            }
        }
        let truth = normalized.into_iter().collect::<Vec<_>>();
        let truth_scalar_lengths = truth.iter().map(|item| item.chars().count()).collect();
        Ok(Some(PreparedPostAdmissionOcr {
            declaration: declaration.clone(),
            page_ids,
            target_ids,
            truth,
            truth_scalar_lengths,
            aliases,
            truth_schema_v2,
        }))
    }

    fn prepare_ocr_fields(
        &self,
        control: &TaskControl,
        bundle: &LoadedBundle,
        detector: &PageDetector,
        evaluator: &RecognitionEvaluator,
    ) -> Result<Option<PreparedOcrFields>, ContainedTaskError> {
        // Workflow #428 OCR-SCALE-1: schema 0.8 requires the declaration, schema 0.9 may make it.
        let declared = match self.schema() {
            Some(TaskSchema::V0_8) => Some(self.post_admission_ocr.clone().ok_or_else(|| {
                ContainedTaskError::new(SharedCode::OcrFieldsDeclarationMissing.code())
            })?),
            Some(TaskSchema::V0_9) => self.post_admission_ocr.clone(),
            _ => None,
        };
        let Some(declared) = declared else {
            return Ok(None);
        };
        let mut declaration: OcrFieldsDeclaration = serde_json::from_value(declared)
            .map_err(|_| ContainedTaskError::new(SharedCode::OcrFieldsDeclarationInvalid.code()))?;
        declaration.validate().map_err(ContainedTaskError::new)?;
        if let Some(metadata) = bundle.projection_metadata() {
            for field in &mut declaration.fields {
                if metadata.target_privacy(&field.target_id)
                    == Some(actingcommand_contract::page_projection::Privacy::Personal)
                {
                    field.privacy = actingcommand_contract::OcrFieldPrivacy::Personal;
                }
            }
        }
        let target_ids = declaration
            .fields
            .iter()
            .map(|f| f.target_id.clone())
            .collect::<Vec<_>>();
        validate_page_references(&control.game, &declaration.page_ids, detector)?;
        validate_post_admission_ocr_page_gate(control, bundle, &declaration.page_ids)?;
        for target in &target_ids {
            validate_post_admission_ocr_target(control, evaluator, target)?;
        }
        if !self.scheduling_outcome.as_ref().is_some_and(|s| {
            s.mappings()
                .iter()
                .filter(|m| m.outcome_key() == declaration.outcome_key)
                .count()
                == 1
        }) {
            return Err(ContainedTaskError::new(
                ExecutionKernelCode::ContainedTaskPostAdmissionOcrOutcomeInvalid.code(),
            ));
        }
        let mut dictionaries = BTreeMap::new();
        let mut dictionary_bytes = 0_u64;
        for field in &declaration.fields {
            if let OcrFieldType::DictionaryEntry { dictionary } = &field.value {
                let path = format!("operations/{}/{}", self.task_id, dictionary.path);
                // Workflow #336 PKG-S2: a declared `sha256` is ignored; only the total size bound
                // applies to the bytes.
                let bytes = bundle.resource_entry(&path).map_err(|_| {
                    ContainedTaskError::new(ExecutionKernelCode::OcrFieldsDictionaryMissing.code())
                })?;
                dictionary_bytes = dictionary_bytes
                    .checked_add(bytes.len() as u64)
                    .ok_or_else(|| {
                        ContainedTaskError::new(SharedCode::OcrFieldsDictionaryLimitExceeded.code())
                    })?;
                if dictionary_bytes > declaration.limits.max_total_bytes {
                    return Err(ContainedTaskError::new(
                        SharedCode::OcrFieldsDictionaryLimitExceeded.code(),
                    ));
                }
                let parsed: OcrFieldDictionary = serde_json::from_slice(bytes).map_err(|_| {
                    ContainedTaskError::new(ExecutionKernelCode::OcrFieldsDictionaryInvalid.code())
                })?;
                parsed
                    .validate(&declaration.limits)
                    .map_err(ContainedTaskError::new)?;
                dictionaries.insert(field.id.clone(), parsed);
            }
        }
        Ok(Some(PreparedOcrFields {
            declaration,
            dictionaries,
        }))
    }

    /// Before any input: each reading's target is one OCR target that does not locate text and is
    /// not marked personal by the projection metadata, and its page is one the task declares.
    /// Workflow #396 REC-6: a page gate may name it, and the gate's observation of the frame
    /// handed to recognition (Workflow #384 D2-S2) is the reading's.
    fn validate_resource_reading_targets(
        &self,
        bundle: &LoadedBundle,
        detector: &PageDetector,
        evaluator: &RecognitionEvaluator,
    ) -> Result<(), ContainedTaskError> {
        for (index, reading) in self.resource_readings.iter().flatten().enumerate() {
            let invalid = |reason: &str| {
                let mut error = ContainedTaskError::with_detail(
                    ExecutionKernelCode::ContainedTaskResourceReadingInvalid.code(),
                    format!("{}:{reason}", reading.id),
                );
                error.declaration_issue =
                    Some(Box::new(actingcommand_contract::ResourceDeclarationIssue {
                        declaration_file: bundle.operation_path().to_owned(),
                        field_path: format!("/resource_readings/{index}/target_id"),
                        schema_version: Some(self.schema_version.clone()),
                        reason: actingcommand_contract::ResourceDeclarationReason::InvalidValue,
                    }));
                error
            };
            if let Some(refusal) = reading_target_refusal(evaluator, &reading.target_id) {
                return Err(invalid(refusal));
            }
            if bundle.projection_metadata().is_some_and(|metadata| {
                metadata.target_privacy(&reading.target_id)
                    == Some(actingcommand_contract::page_projection::Privacy::Personal)
            }) {
                return Err(invalid("target_personal"));
            }
            // Workflow #384 D2-S2 (model §3.2): a mark may stand on any page of the task, and
            // only there; a page the task does not declare is never reached.
            if !detector
                .page_ids()
                .any(|page| crate::page_anchor_matches(&self.game, page, &reading.page_id))
            {
                let mut error = invalid("page_undeclared");
                if let Some(issue) = error.declaration_issue.as_mut() {
                    issue.field_path = format!("/resource_readings/{index}/page_id");
                }
                return Err(error);
            }
            // Workflow #506 S5 (`contracts/resource-readings.md`, "A check that stands for the
            // number"): each check of `when_seen` is a target the declaration of the mark's page
            // names, so it is judged on the very frame the mark reads, and one whose evaluation
            // gives a confidence, which the reading then carries; (fix round 1) and one whose
            // verdict can change the reading.
            for entry in 0..reading.when_seen.as_ref().map_or(0, Vec::len) {
                let refusal =
                    seen_target_refusal(detector, evaluator, self.game.as_str(), reading, entry);
                if let Some(refusal) = refusal {
                    let mut error = invalid(refusal);
                    if let Some(issue) = error.declaration_issue.as_mut() {
                        issue.field_path =
                            format!("/resource_readings/{index}/when_seen/{entry}/target_id");
                    }
                    return Err(error);
                }
            }
        }
        // Workflow #384 D2-S3: an adjustment's amount is read from its own target as a mark is.
        for (index, adjustment) in self.resource_adjustments.iter().flatten().enumerate() {
            let Some(amount) = &adjustment.amount else {
                continue;
            };
            let refusal = reading_target_refusal(evaluator, &amount.target_id).or_else(|| {
                bundle
                    .projection_metadata()
                    .is_some_and(|metadata| {
                        metadata.target_privacy(&amount.target_id)
                            == Some(actingcommand_contract::page_projection::Privacy::Personal)
                    })
                    .then_some("target_personal")
            });
            if let Some(refusal) = refusal {
                let mut error = ContainedTaskError::with_detail(
                    ExecutionKernelCode::ContainedTaskResourceReadingInvalid.code(),
                    format!("{}:{refusal}", adjustment.id),
                );
                error.declaration_issue =
                    Some(Box::new(actingcommand_contract::ResourceDeclarationIssue {
                        declaration_file: bundle.operation_path().to_owned(),
                        field_path: format!("/resource_adjustments/{index}/amount/target_id"),
                        schema_version: Some(self.schema_version.clone()),
                        reason: actingcommand_contract::ResourceDeclarationReason::InvalidValue,
                    }));
                return Err(error);
            }
        }
        Ok(())
    }

    fn target_pages(&self) -> Result<Vec<String>, ContainedTaskError> {
        self.target_page
            .as_ref()
            .map(PageDeclaration::normalized)
            .transpose()
            .map(Option::unwrap_or_default)
    }

    fn is_error_page(&self, control: &TaskControl, page_label: &str) -> bool {
        self.error_pages
            .iter()
            .any(|expected| crate::page_anchor_matches(&control.game, page_label, expected))
    }

    fn validate_recovery(&self, bundle: &LoadedBundle) -> Result<(), ContainedTaskError> {
        let mut recovery_tasks = BTreeSet::new();
        if let Some(recovery) = &self.recovery {
            recovery.validate()?;
            recovery_tasks.insert(recovery.task_id());
        }
        if self
            .operations
            .iter()
            .any(|operation| operation.on_error.is_some())
        {
            recovery_tasks.insert("return_home");
        }
        for task_id in recovery_tasks {
            let relative_path = format!("operations/{task_id}/task.json");
            let bytes = bundle.resource_entry(&relative_path).map_err(|_| {
                ContainedTaskError::with_detail(
                    ExecutionKernelCode::ContainedTaskRecoveryMissing.code(),
                    relative_path.clone(),
                )
            })?;
            let recovery: TaskProgram = serde_json::from_slice(bytes).map_err(|_| {
                ContainedTaskError::with_detail(
                    ExecutionKernelCode::ContainedTaskRecoveryInvalid.code(),
                    relative_path.clone(),
                )
            })?;
            if recovery.task_id != task_id || recovery.game != self.game {
                return Err(ContainedTaskError::with_detail(
                    ExecutionKernelCode::ContainedTaskRecoveryInvalid.code(),
                    relative_path,
                ));
            }
        }
        Ok(())
    }
}

fn validate_post_admission_ocr_page_gate(
    control: &TaskControl,
    bundle: &LoadedBundle,
    page_ids: &[String],
) -> Result<(), ContainedTaskError> {
    let pages_path = bundle.pages_path().ok_or_else(|| {
        ContainedTaskError::new(
            ExecutionKernelCode::ContainedTaskPostAdmissionOcrPageGateMissing.code(),
        )
    })?;
    let pages: PageSet = serde_json::from_slice(bundle.entry(pages_path).ok_or_else(|| {
        ContainedTaskError::new(
            ExecutionKernelCode::ContainedTaskPostAdmissionOcrPageGateMissing.code(),
        )
    })?)
    .map_err(|_| {
        ContainedTaskError::new(
            ExecutionKernelCode::ContainedTaskPostAdmissionOcrPageGateInvalid.code(),
        )
    })?;
    validate_post_admission_ocr_page_set(control, &pages, page_ids)
}

/// Each page that collects OCR resolves to exactly one page definition with a positive gate
/// (`required` or `any_of`). Workflow #396 REC-6: the gate may use any recognition backend, and
/// name the collected targets themselves; its text reads stay within the page recognition's
/// budget, which the page detector's validation checks for the whole page set.
fn validate_post_admission_ocr_page_set(
    control: &TaskControl,
    pages: &PageSet,
    page_ids: &[String],
) -> Result<(), ContainedTaskError> {
    for page_id in page_ids {
        let matching = pages
            .pages
            .iter()
            .filter(|page| crate::page_anchor_matches(&control.game, &page.id, page_id))
            .collect::<Vec<_>>();
        let [page] = matching.as_slice() else {
            return Err(ContainedTaskError::new(
                ExecutionKernelCode::ContainedTaskPostAdmissionOcrPageGateInvalid.code(),
            ));
        };
        let positive_count = page.required.len() + page.any_of.iter().map(Vec::len).sum::<usize>();
        if positive_count == 0 {
            return Err(ContainedTaskError::new(
                ExecutionKernelCode::ContainedTaskPostAdmissionOcrPageGateInvalid.code(),
            ));
        }
    }
    Ok(())
}

/// Targets of the matched page, or of the first candidate page when no page matched.
fn recognized_page_targets(
    evaluator: &RecognitionEvaluator,
    evaluations: &[PageEvaluation],
    matched_page: Option<&str>,
    candidate_pages: &[String],
) -> Result<Vec<RecognizedTarget>, ContainedTaskError> {
    let Some(page_id) = matched_page.or_else(|| candidate_pages.first().map(String::as_str)) else {
        return Ok(Vec::new());
    };
    let evaluation = evaluations
        .iter()
        .find(|evaluation| evaluation.page_id == page_id)
        .ok_or_else(|| {
            ContainedTaskError::with_detail(
                ExecutionKernelCode::ContainedTaskRecognitionTargetsUnavailable.code(),
                page_id.to_owned(),
            )
        })?;
    recognized_targets(evaluator, evaluation)
}

/// One entry per evaluated page target, in evaluation order, truncated to the contract limit.
fn recognized_targets(
    evaluator: &RecognitionEvaluator,
    evaluation: &PageEvaluation,
) -> Result<Vec<RecognizedTarget>, ContainedTaskError> {
    evaluation
        .target_results
        .iter()
        .take(TASK_RECOGNITION_TARGET_LIMIT)
        .map(|target| {
            Ok(RecognizedTarget {
                target_id: target.target_id.clone(),
                role: match target.role {
                    PageTargetRole::Required => RecognizedTargetRole::Required,
                    PageTargetRole::AnyOf => RecognizedTargetRole::AnyOf,
                    PageTargetRole::Optional => RecognizedTargetRole::Optional,
                    PageTargetRole::Forbidden => RecognizedTargetRole::Forbidden,
                },
                passed: target.passed,
                region: recognized_target_region(evaluator, &target.evaluation)?,
            })
        })
        .collect()
}

/// #411 A44 (ledger revision 4, register §1.153 LR-8, §1.173): each candidate page's verdict from
/// `evaluations`, the page evaluations of one recognition: one entry per candidate page in
/// candidate order, the first [`TASK_RECOGNITION_CANDIDATE_SCORE_LIMIT`] of them, and `omitted`
/// the candidate pages after them. Only what the recognition evaluated is reported: a candidate
/// page without an evaluation has neither a score nor a failed target.
fn recognition_candidate_scores(
    evaluations: &[PageEvaluation],
    candidate_pages: &[String],
) -> Box<RecognitionCandidateScores> {
    let pages = candidate_pages
        .iter()
        .take(TASK_RECOGNITION_CANDIDATE_SCORE_LIMIT)
        .map(|page_id| {
            let evaluation = evaluations
                .iter()
                .find(|evaluation| evaluation.page_id == *page_id);
            let passed = evaluation.is_some_and(|evaluation| evaluation.matched);
            RecognitionCandidateScore {
                page_id: page_id.clone(),
                passed,
                best_score_milli: evaluation.and_then(best_target_score_milli),
                first_failed_target_id: evaluation
                    .filter(|_| !passed)
                    .and_then(first_failed_target_id),
            }
        })
        .collect();
    let omitted = candidate_pages
        .len()
        .saturating_sub(TASK_RECOGNITION_CANDIDATE_SCORE_LIMIT);
    Box::new(RecognitionCandidateScores {
        pages,
        // A recognition's candidate pages stay far below `u32::MAX` (the fact admits 1..=1024);
        // a count past it would be refused by the fact's own validation when the host writes it.
        omitted: u32::try_from(omitted).unwrap_or(u32::MAX),
    })
}

/// The highest score among the page's evaluated targets, in milli: a template's normalised score,
/// an OCR read's confidence and an NN target's selected score, each converted as elsewhere in the
/// Runtime. A colour, colour digest, colour share, composite or value test target has no score, nor
/// has a target the page recognition skipped (Workflow #396 REC-6).
fn best_target_score_milli(evaluation: &PageEvaluation) -> Option<u32> {
    evaluation
        .target_results
        .iter()
        .filter(|target| target.skipped.is_none())
        .filter_map(|target| target_score_milli(&target.evaluation))
        .max()
}

fn target_score_milli(evaluation: &TargetEvaluation) -> Option<u32> {
    match evaluation.kind {
        TargetKind::Template => evaluation
            .template
            .as_ref()
            .map(|template| actingcommand_recognition::score_milli(template.score)),
        TargetKind::Ocr => evaluation
            .ocr
            .as_deref()
            .and_then(|ocr| actingcommand_contract::ocr_confidence_milli(ocr.confidence))
            .map(u32::from),
        TargetKind::Nn => evaluation
            .nn
            .as_ref()
            .and_then(|nn| nn.selected_score)
            .map(actingcommand_recognition::score_milli),
        TargetKind::Color
        | TargetKind::ColorDigest
        | TargetKind::ColorShare
        | TargetKind::Composite
        | TargetKind::ValueTest
        | TargetKind::ClickOnly => None,
    }
}

/// Why the page did not match: its first target, in the page's declared order (`required`, the
/// `any_of` groups, `forbidden`), that ruled it out: a `required` target that did not pass, the
/// first target of an `any_of` group none of whose targets passed, or a `forbidden` target that
/// passed. A target the page recognition skipped rules nothing out, nor does a group holding one.
fn first_failed_target(evaluation: &PageEvaluation) -> Option<&PageTargetEvaluation> {
    let of_role = |role: PageTargetRole| {
        evaluation
            .target_results
            .iter()
            .filter(move |target| target.role == role)
    };
    let required =
        of_role(PageTargetRole::Required).find(|target| target.skipped.is_none() && !target.passed);
    let any_of = of_role(PageTargetRole::AnyOf).collect::<Vec<_>>();
    let any_of_group = any_of
        .chunk_by(|left, right| left.group_index == right.group_index)
        .find(|group| {
            group
                .iter()
                .all(|target| target.skipped.is_none() && !target.passed)
        })
        .and_then(|group| group.first().copied());
    let forbidden =
        of_role(PageTargetRole::Forbidden).find(|target| target.skipped.is_none() && target.passed);
    required.or(any_of_group).or(forbidden)
}

/// The id of [`first_failed_target`].
fn first_failed_target_id(evaluation: &PageEvaluation) -> Option<String> {
    first_failed_target(evaluation).map(|target| target.target_id.clone())
}

/// The rectangle the evaluator actually used, in frame pixels; `None` when it used no fixed one.
fn recognized_target_region(
    evaluator: &RecognitionEvaluator,
    evaluation: &TargetEvaluation,
) -> Result<Option<actingcommand_contract::page_projection::Rect>, ContainedTaskError> {
    let rect = match evaluation.kind {
        TargetKind::Template => match evaluation.template {
            Some(matched) if evaluation.passed => Some(PackRect {
                x: matched.x,
                y: matched.y,
                width: matched.width,
                height: matched.height,
            }),
            _ => declared_target_rect(evaluator, &evaluation.id)?,
        },
        TargetKind::Color | TargetKind::ColorDigest | TargetKind::ColorShare => {
            declared_target_rect(evaluator, &evaluation.id)?
        }
        TargetKind::Ocr => evaluation
            .ocr
            .as_ref()
            .and_then(|ocr| ocr.region.roi)
            .map(|roi| PackRect {
                x: roi.x,
                y: roi.y,
                width: roi.width,
                height: roi.height,
            }),
        TargetKind::Nn => evaluation.nn.as_ref().map(|nn| nn.requested_region),
        TargetKind::ClickOnly | TargetKind::Composite | TargetKind::ValueTest => None,
    };
    rect.map(|rect| {
        match (
            u32::try_from(rect.x),
            u32::try_from(rect.y),
            u32::try_from(rect.width),
            u32::try_from(rect.height),
        ) {
            (Ok(x), Ok(y), Ok(width), Ok(height)) => {
                Ok(actingcommand_contract::page_projection::Rect {
                    x,
                    y,
                    width,
                    height,
                })
            }
            _ => Err(ContainedTaskError::with_detail(
                ExecutionKernelCode::ContainedTaskRecognitionTargetRegionInvalid.code(),
                evaluation.id.clone(),
            )),
        }
    })
    .transpose()
}

/// A template's static search rectangle, or the rectangle a color, color digest or color share
/// target samples.
fn declared_target_rect(
    evaluator: &RecognitionEvaluator,
    target_id: &str,
) -> Result<Option<PackRect>, ContainedTaskError> {
    let target = evaluator
        .pack()
        .targets
        .iter()
        .find(|target| recognition_target_id(target) == target_id)
        .ok_or_else(|| {
            ContainedTaskError::with_detail(
                ExecutionKernelCode::ContainedTaskRecognitionTargetRegionInvalid.code(),
                target_id.to_owned(),
            )
        })?;
    Ok(match target {
        RecognitionTarget::Template(target) => match &target.region {
            PackRegion::Rect(rect) => Some(*rect),
            PackRegion::TemplateRelative(_) | PackRegion::Keyword(_) => None,
        },
        RecognitionTarget::Color(target) => Some(target.region),
        RecognitionTarget::ColorDigest(target) => Some(target.region),
        RecognitionTarget::ColorShare(target) => Some(target.region),
        RecognitionTarget::ClickOnly(_)
        | RecognitionTarget::Ocr(_)
        | RecognitionTarget::Nn(_)
        | RecognitionTarget::Composite(_)
        | RecognitionTarget::ValueTest(_) => None,
    })
}

/// Workflow #522 S4c (`contracts/resource-declarations.md`, "A box's display anchor"): the anchor
/// the recognition target `target` (a click's guard target, as evaluated) declares for its box
/// (`display_anchor`), which a click that follows what it found takes; `None` without a target, for
/// a target that declares none and for a kind that takes none.
pub(crate) fn target_display_anchor(
    evaluator: &RecognitionEvaluator,
    target: Option<&TargetEvaluation>,
) -> Option<DisplayAnchor> {
    declared_display_anchor(evaluator, &target?.id)
}

/// Workflow #522 S4d (`contracts/display-adapter.md` section 10, "An operation's own anchor"): the
/// failure `error` of drawing the input of `click`, the click of the package's operation
/// `operation_id`: a `display_map_unresolved` of a click that declares its own anchor (a box of its
/// own that anchor does not place wholly inside the scale frame) names the operation
/// (`pack_operation_id`); every other failure as it is.
fn own_anchor_refusal<E>(
    error: ContainedTaskRunError<E>,
    click: &TaskClick,
    operation_id: &str,
) -> ContainedTaskRunError<E> {
    match error {
        ContainedTaskRunError::Task(error)
            if click.display_anchor.is_some()
                && error
                    .outcome()
                    .is(actingcommand_display_adapter::DisplayCode::MapUnresolved) =>
        {
            ContainedTaskRunError::Task(error.naming_operation(operation_id))
        }
        other => other,
    }
}

/// Workflow #522 S4d (`contracts/display-adapter.md` sections 10 and 11): the anchor the Lab places
/// and presses the box of an element that follows the recognition target `target_id` of
/// `evaluator`'s pack with: a template's own anchor (`display_anchor`), its element pressing the box
/// its template found; any other target's `click` anchor (`click_display_anchor`), else its own, its
/// element pressing its declared `click`; `None` for a target that declares neither or is not in the
/// pack.
pub(crate) fn declared_click_anchor(
    evaluator: &RecognitionEvaluator,
    target_id: &str,
) -> Option<DisplayAnchor> {
    evaluator
        .pack()
        .targets
        .iter()
        .find(|declared| recognition_target_id(declared) == target_id)
        .and_then(|declared| match declared {
            RecognitionTarget::Template(declared) => declared.display_anchor,
            RecognitionTarget::Color(declared) => {
                declared.click_display_anchor.or(declared.display_anchor)
            }
            RecognitionTarget::Ocr(declared) => {
                declared.click_display_anchor.or(declared.display_anchor)
            }
            RecognitionTarget::Nn(declared) => {
                declared.click_display_anchor.or(declared.display_anchor)
            }
            RecognitionTarget::ColorDigest(declared) => declared.display_anchor,
            RecognitionTarget::ColorShare(declared) => declared.display_anchor,
            RecognitionTarget::ClickOnly(_)
            | RecognitionTarget::Composite(_)
            | RecognitionTarget::ValueTest(_) => None,
        })
}

/// Workflow #522 S4c: the anchor the recognition target `target_id` of `evaluator`'s pack declares
/// for its box (`display_anchor`); `None` for a target that declares none or is not in the pack.
pub(crate) fn declared_display_anchor(
    evaluator: &RecognitionEvaluator,
    target_id: &str,
) -> Option<DisplayAnchor> {
    evaluator
        .pack()
        .targets
        .iter()
        .find(|declared| recognition_target_id(declared) == target_id)
        .and_then(|declared| match declared {
            RecognitionTarget::Template(declared) => declared.display_anchor,
            RecognitionTarget::Color(declared) => declared.display_anchor,
            RecognitionTarget::ColorDigest(declared) => declared.display_anchor,
            RecognitionTarget::ColorShare(declared) => declared.display_anchor,
            RecognitionTarget::Ocr(declared) => declared.display_anchor,
            RecognitionTarget::Nn(declared) => declared.display_anchor,
            RecognitionTarget::ClickOnly(_)
            | RecognitionTarget::Composite(_)
            | RecognitionTarget::ValueTest(_) => None,
        })
}

fn recognition_target_id(target: &RecognitionTarget) -> &str {
    match target {
        RecognitionTarget::Template(target) => &target.id,
        RecognitionTarget::Color(target) => &target.id,
        RecognitionTarget::ClickOnly(target) => &target.id,
        RecognitionTarget::Ocr(target) => &target.id,
        RecognitionTarget::Nn(target) => &target.id,
        RecognitionTarget::ColorDigest(target) => &target.id,
        RecognitionTarget::ColorShare(target) => &target.id,
        RecognitionTarget::Composite(target) => &target.id,
        RecognitionTarget::ValueTest(target) => &target.id,
    }
}

/// Realtime S3 fix round 1 (since 0.12.182; the coordinator's rulings of 12-20 on S3, item 7): the
/// box `target` gives a realtime click when it passed on a frame, as a projection's element of the
/// same click resolves it: a template target the box its template matched; a colour, OCR or NN
/// target that declares its `click` that box; every other target (one of those that declares none,
/// a colour digest or share, which verifies a place, a click-only target, which reads nothing, a
/// composite and a value test, which are checks) none. With
/// `actingcommand_contract::RealtimeClick::presses_on` it is the one judgement of a click's box,
/// which the tools' check of a `realtime.json` (through
/// [`PreparedContainedTask::recognition_target_boxes`]) and the Runtime's judgement of a frame
/// both read.
pub fn realtime_target_box(target: &RecognitionTarget) -> RealtimeTargetBox {
    let declared = match target {
        RecognitionTarget::Template(_) => return RealtimeTargetBox::Matched,
        RecognitionTarget::Color(target) => target.click.is_some(),
        RecognitionTarget::Ocr(target) => target.click.is_some(),
        RecognitionTarget::Nn(target) => target.click.is_some(),
        RecognitionTarget::ClickOnly(_)
        | RecognitionTarget::ColorDigest(_)
        | RecognitionTarget::ColorShare(_)
        | RecognitionTarget::Composite(_)
        | RecognitionTarget::ValueTest(_) => false,
    };
    if declared {
        RealtimeTargetBox::Declared
    } else {
        RealtimeTargetBox::Boxless
    }
}

/// [`realtime_target_box`] of the target `target_id` of `evaluator`'s pack; `None` for an id the
/// pack has no target of.
pub(crate) fn realtime_target_box_of(
    evaluator: &RecognitionEvaluator,
    target_id: &str,
) -> Option<RealtimeTargetBox> {
    evaluator
        .pack()
        .targets
        .iter()
        .find(|target| recognition_target_id(target) == target_id)
        .map(realtime_target_box)
}

/// A reading's target is exactly one OCR target that reads its text without locating it
/// (Workflow #396 REC-1); otherwise the refusal's detail token.
fn reading_target_refusal(
    evaluator: &RecognitionEvaluator,
    target_id: &str,
) -> Option<&'static str> {
    let matching = evaluator
        .pack()
        .targets
        .iter()
        .filter(|target| recognition_target_id(target) == target_id)
        .collect::<Vec<_>>();
    match matching.as_slice() {
        [RecognitionTarget::Ocr(target)] if target.locate.is_some() => Some("target_locates_text"),
        [RecognitionTarget::Ocr(_)] => None,
        _ => Some("target_not_ocr"),
    }
}

/// Workflow #506 S5 (`contracts/resource-readings.md`, "A check that stands for the number"): why
/// admission refuses the check at `entry` of `reading`'s `when_seen`, in this order, or `None`.
/// Fix round 1, a reading that a check would make constant, or that no check would judge: a
/// check an earlier entry names (`seen_target_repeated`); the mark's own target, whose read the
/// check would stand beside (`seen_target_mark_target`). Then a target that the declaration of the
/// mark's page names (as a required, an `any_of`, an optional or a forbidden target), else
/// `seen_target_not_of_page`; fix round 1: one that every declaration of the page requires (in
/// `required`, or alone in an `any_of` group), which passes on every frame of the page, so that
/// the text would never be read (`seen_target_required`), and one that each forbids, which never
/// passes (`seen_target_forbidden`); and exactly one template, OCR or NN target, the kinds whose
/// evaluation gives a confidence, else `seen_target_no_confidence`.
fn seen_target_refusal(
    detector: &PageDetector,
    evaluator: &RecognitionEvaluator,
    game: &str,
    reading: &ResourceReadingDeclaration,
    entry: usize,
) -> Option<&'static str> {
    let seen = reading.when_seen.as_deref().unwrap_or_default();
    let target_id = seen.get(entry)?.target_id.as_str();
    if seen[..entry]
        .iter()
        .any(|earlier| earlier.target_id == target_id)
    {
        return Some("seen_target_repeated");
    }
    if target_id == reading.target_id {
        return Some("seen_target_mark_target");
    }
    let pages = detector
        .page_definitions()
        .iter()
        .filter(|page| crate::page_anchor_matches(game, &page.id, &reading.page_id))
        .collect::<Vec<_>>();
    let of_page = pages.iter().any(|page| {
        page.required
            .iter()
            .chain(page.any_of.iter().flatten())
            .chain(&page.optional)
            .chain(&page.forbidden)
            .any(|named| named == target_id)
    });
    if !of_page {
        return Some("seen_target_not_of_page");
    }
    if pages.iter().all(|page| {
        page.required.iter().any(|named| named == target_id)
            || page
                .any_of
                .iter()
                .any(|group| matches!(group.as_slice(), [only] if only == target_id))
    }) {
        return Some("seen_target_required");
    }
    if pages
        .iter()
        .all(|page| page.forbidden.iter().any(|named| named == target_id))
    {
        return Some("seen_target_forbidden");
    }
    let matching = evaluator
        .pack()
        .targets
        .iter()
        .filter(|target| recognition_target_id(target) == target_id)
        .collect::<Vec<_>>();
    match matching.as_slice() {
        [RecognitionTarget::Template(_) | RecognitionTarget::Ocr(_) | RecognitionTarget::Nn(_)] => {
            None
        }
        _ => Some("seen_target_no_confidence"),
    }
}

fn validate_post_admission_ocr_target(
    control: &TaskControl,
    evaluator: &RecognitionEvaluator,
    target_id: &str,
) -> Result<(), ContainedTaskError> {
    let matching = evaluator
        .pack()
        .targets
        .iter()
        .filter(|target| recognition_target_id(target) == target_id)
        .collect::<Vec<_>>();
    let [RecognitionTarget::Ocr(target)] = matching.as_slice() else {
        return Err(ContainedTaskError::new(
            ExecutionKernelCode::ContainedTaskPostAdmissionOcrTargetInvalid.code(),
        ));
    };
    // Workflow #396 REC-1: a field reads text; it never locates it.
    if target.locate.is_some() {
        return Err(ContainedTaskError::new(
            ExecutionKernelCode::ContainedTaskPostAdmissionOcrTargetInvalid.code(),
        ));
    }
    match &target.region {
        // A `template_relative` region, or one between two templates: its anchors are named.
        PackRegion::TemplateRelative(_) => {
            let anchors = evaluator
                .ocr_anchor_target_ids(target_id)
                .map_err(|error| {
                    ContainedTaskError::with_detail(
                        ExecutionKernelCode::ContainedTaskPostAdmissionOcrTargetInvalid.code(),
                        error.to_string(),
                    )
                })?;
            if anchors.is_empty() {
                return Err(ContainedTaskError::new(
                    ExecutionKernelCode::ContainedTaskPostAdmissionOcrTargetInvalid.code(),
                ));
            }
            Ok(())
        }
        PackRegion::Keyword(value) if value == "full_frame" => Ok(()),
        PackRegion::Rect(rect) => {
            let x = i64::from(rect.x);
            let y = i64::from(rect.y);
            let width = i64::from(rect.width);
            let height = i64::from(rect.height);
            if x < 0
                || y < 0
                || width <= 0
                || height <= 0
                || x.checked_add(width)
                    .is_none_or(|end| end > i64::from(control.resolution.width))
                || y.checked_add(height)
                    .is_none_or(|end| end > i64::from(control.resolution.height))
            {
                return Err(ContainedTaskError::new(
                    ExecutionKernelCode::ContainedTaskPostAdmissionOcrTargetOutOfBounds.code(),
                ));
            }
            Ok(())
        }
        PackRegion::Keyword(_) => Err(ContainedTaskError::new(
            ExecutionKernelCode::ContainedTaskPostAdmissionOcrTargetInvalid.code(),
        )),
    }
}

impl PostAdmissionOcrDeclaration {
    fn page_ids(&self) -> Result<Vec<&str>, ContainedTaskError> {
        match (&self.page_id, &self.page_ids) {
            (Some(page_id), None) if !page_id.trim().is_empty() => Ok(vec![page_id.as_str()]),
            (None, Some(page_ids)) if page_ids.len() == 2 => {
                let mut unique = BTreeSet::new();
                let mut ordered = Vec::with_capacity(page_ids.len());
                for page_id in page_ids {
                    if page_id.trim().is_empty() || !unique.insert(page_id.as_str()) {
                        return Err(ContainedTaskError::new(
                            ExecutionKernelCode::ContainedTaskPostAdmissionOcrInvalid.code(),
                        ));
                    }
                    ordered.push(page_id.as_str());
                }
                Ok(ordered)
            }
            _ => Err(ContainedTaskError::new(
                ExecutionKernelCode::ContainedTaskPostAdmissionOcrInvalid.code(),
            )),
        }
    }

    fn target_ids(&self) -> Result<Vec<&str>, ContainedTaskError> {
        match (&self.target_id, &self.target_ids) {
            (Some(target_id), None) if !target_id.trim().is_empty() => Ok(vec![target_id.as_str()]),
            (None, Some(target_ids))
                if !target_ids.is_empty() && target_ids.len() <= MAX_POST_ADMISSION_OCR_TARGETS =>
            {
                let mut unique = BTreeSet::new();
                let mut ordered = Vec::with_capacity(target_ids.len());
                for target_id in target_ids {
                    if target_id.trim().is_empty() || !unique.insert(target_id.as_str()) {
                        return Err(ContainedTaskError::new(
                            ExecutionKernelCode::ContainedTaskPostAdmissionOcrInvalid.code(),
                        ));
                    }
                    ordered.push(target_id.as_str());
                }
                Ok(ordered)
            }
            _ => Err(ContainedTaskError::new(
                ExecutionKernelCode::ContainedTaskPostAdmissionOcrInvalid.code(),
            )),
        }
    }

    fn validate(&self) -> Result<(), ContainedTaskError> {
        let limits = &self.limits;
        self.page_ids()?;
        self.target_ids()?;
        if self.outcome_key.trim().is_empty()
            || !safe_task_local_path(&self.truth_set.path)
            || limits.max_frames == 0
            || limits.max_frames > MAX_POST_ADMISSION_OCR_FRAMES
            || limits.max_items == 0
            || limits.max_items > MAX_POST_ADMISSION_OCR_ITEMS
            || limits.max_string_bytes == 0
            || limits.max_string_bytes > MAX_POST_ADMISSION_OCR_STRING_BYTES
            || limits.max_total_bytes == 0
            || limits.max_total_bytes > MAX_POST_ADMISSION_OCR_TOTAL_BYTES
            || limits.max_truth_entries == 0
            || limits.max_truth_entries > MAX_POST_ADMISSION_OCR_TRUTH_ENTRIES
        {
            return Err(ContainedTaskError::new(
                ExecutionKernelCode::ContainedTaskPostAdmissionOcrInvalid.code(),
            ));
        }
        Ok(())
    }
}

fn safe_task_local_path(path: &str) -> bool {
    !path.is_empty()
        && !path.starts_with(['/', '\\'])
        && !path.contains(['\\', ':'])
        && path
            .split('/')
            .all(|segment| !segment.is_empty() && segment != "." && segment != "..")
}

fn validate_stability_contract(
    control: &TaskControl,
    program: &TaskProgram,
) -> Result<(), ContainedTaskError> {
    match (
        control.stability_termination.as_ref(),
        program.stability_termination.as_ref(),
    ) {
        (Some(control_declaration), Some(program_declaration))
            if control.execution_mode == "in_page_guard"
                && control_declaration == program_declaration
                && program.target_page.is_none()
                && match (
                    program.scheduling_outcome.as_ref(),
                    program.post_admission_ocr.as_ref(),
                ) {
                    (None, None) => true,
                    (Some(scheduling), Some(post_admission_ocr)) => {
                        scheduling
                            .mappings()
                            .iter()
                            .filter(|mapping| {
                                Some(mapping.outcome_key())
                                    == post_admission_ocr
                                        .get("outcome_key")
                                        .and_then(serde_json::Value::as_str)
                            })
                            .count()
                            == 1
                    }
                    _ => false,
                } =>
        {
            Ok(())
        }
        (None, None) => Ok(()),
        _ => Err(ContainedTaskError::new(
            ExecutionKernelCode::ContainedTaskProgramInvalid.code(),
        )),
    }
}

fn validate_scheduling_outcome_execution_mode(
    control: &TaskControl,
) -> Result<(), ContainedTaskError> {
    if control.execution_mode == "recognize_only" {
        Err(ContainedTaskError::new(
            ExecutionKernelCode::ContainedTaskOutcomeDeclarationInvalid.code(),
        ))
    } else {
        Ok(())
    }
}

fn validate_scheduling_outcome_coverage(
    required_home: Option<&str>,
    game: &str,
    target_pages: &[String],
    observable_pages: &[String],
    operations: &[TaskOperation],
    declaration: &SchedulingOutcomeDeclaration,
) -> Result<(), ContainedTaskError> {
    // Workflow #390 OUT-2: a path's state is its page and the designated effects that completed
    // on the way (a bit mask); its mapping condition is whether any did.
    let reach = declaration.designated_effect_reach();
    // #411 B16 part 1 (B-train plan §2.11 item 1): a designated operation and the members of a
    // designated effect set have their own cap (`max_repeats`), so none declares `max_runs`.
    let designated = declaration.designated_operations();
    if let Some(operation) = operations.iter().find(|operation| {
        operation.max_runs.is_some() && designated.contains(&operation.id.as_str())
    }) {
        return Err(ContainedTaskError::with_detail(
            ExecutionKernelCode::ContainedTaskOutcomeDeclarationInvalid.code(),
            format!("designated_operation={} max_runs", operation.id),
        ));
    }
    let candidates = operations
        .iter()
        .map(|operation| RunOperationCandidate::new(&operation.id, &operation.from))
        .collect::<Result<Vec<_>, _>>()
        .map_err(|_| {
            ContainedTaskError::new(ExecutionKernelCode::ContainedTaskOperationInvalid.code())
        })?;
    let mut pending = observable_pages
        .iter()
        .filter(|page| required_home.is_none_or(|home| page.as_str() == home))
        .map(|page| (page.clone(), 0_u16))
        .collect::<VecDeque<_>>();
    let mut visited = BTreeSet::new();
    let mut reachable_terminals = BTreeSet::new();

    while let Some((page, completed)) = pending.pop_front() {
        if !visited.insert((page.clone(), completed)) {
            continue;
        }
        if target_pages
            .iter()
            .any(|target| crate::page_anchor_matches(game, &page, target))
        {
            reachable_terminals.insert((DesignatedEffectReach::condition(completed), page));
            continue;
        }
        // Workflow #390 OUT-2: a member of a designated effect set that may have reached its
        // cap is passed over at run time, so the page's next operation is followed too; a page
        // left without one is refused. Workflow #390 EXEC-1: so is a candidate that declares
        // `when` or `on_guard_refused`; a page left without one after such candidates only ends
        // the run with `contained_task_operation_candidates_exhausted`, and the path ends there.
        let mut passed_over: Vec<&str> = Vec::new();
        let mut capped = false;
        loop {
            let eligible = candidates
                .iter()
                .filter(|candidate| !passed_over.contains(&candidate.id()))
                .cloned()
                .collect::<Vec<_>>();
            let Some(selected) = select_run_operation(game, &page, &eligible) else {
                if !capped {
                    break;
                }
                return Err(ContainedTaskError::with_detail(
                    ExecutionKernelCode::ContainedTaskOutcomeDeclarationIncomplete.code(),
                    format!(
                        "page={page} has no operation once designated_effects {} reached their cap",
                        passed_over.join(",")
                    ),
                ));
            };
            let operation = operations
                .iter()
                .find(|operation| operation.id == selected.id())
                .ok_or_else(|| {
                    ContainedTaskError::new(
                        ExecutionKernelCode::ContainedTaskOperationInvalid.code(),
                    )
                })?;
            let member = reach.index_of(&operation.id);
            if let Some(member) = member
                && reach.is_single(member)
                && completed & DesignatedEffectReach::bit(member) != 0
            {
                return Err(ContainedTaskError::with_detail(
                    ExecutionKernelCode::ContainedTaskOutcomeDeclarationIncomplete.code(),
                    format!(
                        "designated_operation={} is reachable after its effect completed",
                        operation.id
                    ),
                ));
            }
            // Workflow #308 SEL-L4b (S0 §1.4 (d)): a select step that declares `on_empty` may end
            // the run here, on its own page, so this state is a terminal as well. #411 B16/B22
            // (B-train plan §2.11 item 3): so may a keyed `on_max_runs` and a keyed
            // `on_guard_refused`, under the one keyed-terminal rule. Workflow #482 K1-S2: so may a
            // select step's `passed_over_key`, an uncertain end, among the uncertain mappings.
            for (member, key, uncertain) in operation.keyed_ends() {
                keyed_end_coverage(
                    game,
                    declaration,
                    completed,
                    &page,
                    (operation.id.as_str(), member, key, uncertain),
                )?;
            }
            let next_completed = member.map_or(completed, |member| {
                completed | DesignatedEffectReach::bit(member)
            });
            let destinations = operation.destination_pages()?;
            if destinations.is_empty() {
                return Err(ContainedTaskError::with_detail(
                    ExecutionKernelCode::ContainedTaskOutcomeDeclarationIncomplete.code(),
                    format!("operation={} has no finite postcondition", operation.id),
                ));
            }
            for destination in destinations {
                let matching_pages = observable_pages
                    .iter()
                    .filter(|page| crate::page_anchor_matches(game, page, &destination))
                    .collect::<Vec<_>>();
                let [concrete_page] = matching_pages.as_slice() else {
                    return Err(ContainedTaskError::with_detail(
                        ExecutionKernelCode::ContainedTaskOutcomeDeclarationIncomplete.code(),
                        format!(
                            "operation={} destination={} detector_matches={}",
                            operation.id,
                            destination,
                            matching_pages.len()
                        ),
                    ));
                };
                pending.push_back(((*concrete_page).clone(), next_completed));
            }
            // #411 B16 part 1: an operation capped with `on_max_runs: next_candidate` is passed
            // over like a capped designated member.
            let may_be_capped = member.is_some_and(|member| reach.may_be_capped(member, completed))
                || operation.may_be_run_capped();
            if !may_be_capped && !operation.may_be_passed_over() {
                break;
            }
            capped |= may_be_capped;
            passed_over.push(operation.id.as_str());
        }
    }

    // Workflow #482 K1-S2: a target page is an ordinary end, mapped among the mappings that do not
    // declare `uncertain`.
    for (condition, terminal_page) in reachable_terminals {
        let mapping_count = declaration
            .mappings()
            .iter()
            .filter(|mapping| {
                mapping.effect() == condition
                    && !mapping.uncertain()
                    && mapping.terminal_pages().iter().any(|mapped_page| {
                        crate::page_anchor_matches(game, &terminal_page, mapped_page)
                    })
            })
            .count();
        if mapping_count != 1 {
            return Err(ContainedTaskError::with_detail(
                ExecutionKernelCode::ContainedTaskOutcomeDeclarationIncomplete.code(),
                format!(
                    "effect={condition:?} terminal_page={terminal_page} mappings={mapping_count}"
                ),
            ));
        }
    }
    Ok(())
}

/// Workflow #308 SEL-L4b (S0 §1.4 (d)), #411 B16/B22 (B-train plan §2.11 item 3): the terminal
/// a keyed end (`on_empty`, a keyed `on_max_runs` or `on_guard_refused`) adds at its state
/// (`page`, the designated effects `completed` on the way), under the one keyed-terminal rule
/// `actingcommand_contract::keyed_terminal_holds`: exactly one mapping has that state's effect
/// condition and lists the page, and its outcome key is the key `member` declares. Workflow #482
/// K1-S2: among the mappings whose `uncertain` is the end's own, `uncertain`.
fn keyed_end_coverage(
    game: &str,
    declaration: &SchedulingOutcomeDeclaration,
    completed: u16,
    page: &str,
    (operation_id, member, key, uncertain): (&str, &str, &str, bool),
) -> Result<(), ContainedTaskError> {
    let condition = DesignatedEffectReach::condition(completed);
    if actingcommand_contract::keyed_terminal_holds(
        declaration,
        condition,
        key,
        uncertain,
        &|mapped: &str| crate::page_anchor_matches(game, page, mapped),
    ) {
        Ok(())
    } else {
        Err(ContainedTaskError::with_detail(
            ExecutionKernelCode::ContainedTaskOutcomeDeclarationIncomplete.code(),
            format!(
                "operation={operation_id} {member} page={page} effect={condition:?} outcome_key={key}"
            ),
        ))
    }
}

/// What one destination frame of an `expect_identity` read (Workflow #308 SEL-L4b, SEL-L4b-T).
enum ExpectedIdentityReading {
    /// One Known business ID.
    Known(String),
    /// No Known business ID, with the `identity_state` a timeout on this frame reports.
    Unread(scan::IdentityState),
}

/// `selection_identity_mismatch` (Workflow #308 SEL-L4b, S0 §2.7) of an `expect_identity`.
fn identity_mismatch(
    expected: Option<&str>,
    state: scan::IdentityState,
    observed: Option<String>,
) -> ContainedTaskError {
    let expected = expected.map(str::to_owned);
    ContainedTaskError::valued(
        ExecutionKernelCode::SelectionIdentityMismatch.code(),
        |outcome| {
            let outcome = outcome
                .stage(ExecutionKernelLocation::SelectExpectIdentity)
                .identity_state(state);
            let outcome = match expected {
                Some(expected) => outcome.expected_identity(expected),
                None => outcome,
            };
            match observed {
                Some(observed) => outcome.observed_identity(observed),
                None => outcome,
            }
        },
    )
}

#[derive(Debug, Clone, Deserialize)]
#[serde(untagged)]
enum PageDeclaration {
    Singleton(String),
    Set(Vec<String>),
}

/// A task's `entry_page` (Workflow #373 NAV-3b): one page, `any`, or from task schema `0.9` on
/// a set of 1..=16 pages.
#[derive(Debug, Clone, Deserialize)]
#[serde(untagged)]
enum EntryPageDeclaration {
    Page(String),
    Set(Vec<String>),
}

/// #411 A45: an entry check (a prerequisite gate's, or the navigated entry gate's) of a package
/// that declares no entry page it can check: an application entry (`any`, R24), or a page-graph
/// entry page that resolves to no one page of the package. Nothing is captured.
fn entry_pages_missing() -> ContainedTaskError {
    ContainedTaskError::new(SharedCode::ContainedTaskEntryPagesMissing.code())
}

/// Workflow #373 NAV-3b: the admission refusal of an entry page set, with its `entry_problem`
/// as the `key=value` detail token and, #411 A17, as its value.
fn entry_pages_invalid(problem: EntryProblem) -> ContainedTaskError {
    let code = ExecutionKernelCode::ContainedTaskEntryPagesInvalid;
    ContainedTaskError::with_detail(code.code(), format!("entry_problem={problem}"))
        .with_values(Outcome::new(code).entry_problem(problem))
}

/// #411 A17: the refusal of a phased route's stage start at `page`, the resolved entry page, with
/// `entry_problem` and `page_id` as values. The detail names the page too and, when more than
/// one stage starts it, those stages' ids in declaration order (`starts`, developer text only).
fn phase_start_invalid(
    problem: EntryProblem,
    page: &str,
    phases: &[TaskPhase],
    starts: &[usize],
) -> ContainedTaskError {
    let code = ExecutionKernelCode::ContainedTaskEntryPagesInvalid;
    let detail = match problem {
        EntryProblem::PhaseStartAmbiguous => format!(
            "entry_problem={problem} page_id={page} phase_ids={}",
            starts
                .iter()
                .map(|index| phases[*index].id.as_str())
                .collect::<Vec<_>>()
                .join(",")
        ),
        _ => format!("entry_problem={problem} page_id={page}"),
    };
    ContainedTaskError::with_detail(code.code(), detail)
        .with_values(Outcome::new(code).entry_problem(problem).page_id(page))
}

/// #411 A20: a refusal of a phased route's checks. A located refusal (`task_phases_invalid`,
/// `task_phases_unreachable`) carries the refused member as `json_pointer` and, where it
/// concerns one, the page (`page_id`) and the operation (`pack_operation_id`) as values, with the
/// contract's detail; any other refusal stays its bare code.
fn phase_refusal(refusal: TaskPhaseRefusal) -> ContainedTaskError {
    let TaskPhaseRefusal { code, location } = refusal;
    let Some(location) = location else {
        return ContainedTaskError::new(code);
    };
    let mut outcome = Outcome::new(code).json_pointer(location.json_pointer.as_str());
    if let Some(page) = &location.page_id {
        outcome = outcome.page_id(page.as_str());
    }
    if let Some(id) = &location.pack_operation_id {
        outcome = outcome.pack_operation_id(id.as_str());
    }
    ContainedTaskError::with_detail(code, location.detail()).with_values(outcome)
}

/// Workflow #411 A39: a `contained_task_program_invalid` refusal that names the rule it applies
/// (`program_problem`) and where: the task declaration's path inside the package (`path`) and the
/// refused member (`json_pointer`), as values and in the developer detail.
fn program_refusal(problem: ProgramProblem, path: &str, json_pointer: &str) -> ContainedTaskError {
    let code = ExecutionKernelCode::ContainedTaskProgramInvalid;
    ContainedTaskError::with_detail(
        code.code(),
        format!("program_problem={problem} path={path} json_pointer={json_pointer}"),
    )
    .with_values(
        Outcome::new(code)
            .program_problem(problem)
            .path(path)
            .json_pointer(json_pointer),
    )
}

impl PageDeclaration {
    fn normalized(&self) -> Result<Vec<String>, ContainedTaskError> {
        let pages = match self {
            Self::Singleton(page) => vec![page.clone()],
            Self::Set(pages) => pages.clone(),
        };
        if pages.is_empty() || pages.iter().any(|page| page.trim().is_empty()) {
            return Err(ContainedTaskError::new(
                ExecutionKernelCode::ContainedTaskPageSetInvalid.code(),
            ));
        }
        let unique = pages.iter().collect::<BTreeSet<_>>();
        if unique.len() != pages.len() {
            return Err(ContainedTaskError::new(
                ExecutionKernelCode::ContainedTaskPageSetInvalid.code(),
            ));
        }
        let mut pages = pages;
        pages.sort();
        Ok(pages)
    }
}

fn validate_page_references(
    game: &str,
    pages: &[String],
    detector: &PageDetector,
) -> Result<(), ContainedTaskError> {
    for page in pages {
        let matches = detector
            .page_ids()
            .filter(|candidate| crate::page_anchor_matches(game, candidate, page))
            .count();
        if matches != 1 {
            return Err(ContainedTaskError::with_detail(
                ExecutionKernelCode::ContainedTaskPageSetInvalid.code(),
                format!("page={page} detector_matches={matches}"),
            ));
        }
    }
    for candidate in detector.page_ids() {
        let matches = pages
            .iter()
            .filter(|page| crate::page_anchor_matches(game, candidate, page))
            .count();
        if matches > 1 {
            return Err(ContainedTaskError::with_detail(
                ExecutionKernelCode::ContainedTaskPageSetInvalid.code(),
                format!("detector_page={candidate} declaration_matches={matches}"),
            ));
        }
    }
    Ok(())
}

fn resolve_page_reference(
    game: &str,
    page: &str,
    detector: &PageDetector,
) -> Result<String, ContainedTaskError> {
    if page.trim().is_empty() {
        return Err(ContainedTaskError::new(
            ExecutionKernelCode::ContainedTaskPageSetInvalid.code(),
        ));
    }
    let matches = detector
        .page_ids()
        .filter(|candidate| crate::page_anchor_matches(game, candidate, page))
        .map(str::to_owned)
        .collect::<Vec<_>>();
    match matches.as_slice() {
        [resolved] => Ok(resolved.clone()),
        _ => Err(ContainedTaskError::with_detail(
            ExecutionKernelCode::ContainedTaskPageSetInvalid.code(),
            format!("page={page} detector_matches={}", matches.len()),
        )),
    }
}

fn validate_page_set_overlap(
    game: &str,
    destinations: &[String],
    error_pages: &[String],
    detector: &PageDetector,
) -> Result<(), ContainedTaskError> {
    for candidate in detector.page_ids() {
        let destination = destinations
            .iter()
            .any(|page| crate::page_anchor_matches(game, candidate, page));
        let error = error_pages
            .iter()
            .any(|page| crate::page_anchor_matches(game, candidate, page));
        if destination && error {
            return Err(ContainedTaskError::with_detail(
                ExecutionKernelCode::ContainedTaskPageSetInvalid.code(),
                format!("detector_page={candidate} is both destination and error"),
            ));
        }
    }
    Ok(())
}

#[derive(Debug, Clone, Copy, Default, Deserialize)]
struct TaskOperationDefaults {
    #[serde(default)]
    max_attempts: Option<u32>,
    #[serde(default)]
    retry_interval_ms: Option<u64>,
}

#[derive(Debug, Deserialize)]
struct TaskOperationExpectation {
    page_id: PageDeclaration,
    #[serde(default)]
    timeout_ms: Option<u64>,
    #[serde(default)]
    interval_ms: Option<u64>,
    /// Workflow #308 SEL-L4b (S0 §1.3): once the page matched, `target_id` (or, SEL-L4b-T, the
    /// template pool `templates`) must read the business ID the select step `choice_of` chose
    /// in this run.
    #[serde(default)]
    expect_identity: Option<TaskExpectIdentity>,
    /// #411 B36/B19 (A35-S3): frames on this page pause the confirmation clock, up to its
    /// `max_ms` of time on it; task schema `0.9`, page-graph tasks only.
    #[serde(default)]
    wait_page: Option<wait_step::TaskWaitPage>,
    /// ACT-4 (Workflow #407): targets that pass on the step's final frame; task schema `0.9`,
    /// page-graph tasks only ([`final_state`]).
    #[serde(default)]
    target_present: Vec<String>,
    /// ACT-4: targets that definitely do not pass on it.
    #[serde(default)]
    target_gone: Vec<String>,
    /// Workflow #407 LOAD-2: the confirmation's loading pages against the package's own: `off`,
    /// or pages taken out, pages added and its own allowance; task schema `0.9`, admitted only
    /// ([`wait_step::TaskLoading`]); LOAD-3 runs it.
    #[serde(default)]
    loading: Option<wait_step::TaskLoading>,
}

/// An `expect_after`'s `expect_identity` (Workflow #308 SEL-L4b, S0 §1.3): the select step whose
/// choice it must read, and how the destination page shows it: an OCR target (`target_id`, the
/// text path) or, from SEL-L4b-T, a pool of template targets (`templates`, the template path).
/// Admission requires exactly one of the two.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct TaskExpectIdentity {
    #[serde(default)]
    target_id: Option<String>,
    choice_of: String,
    #[serde(default)]
    templates: Option<Vec<TaskIdentityTemplate>>,
}

/// One entry of an `expect_identity` template pool (Workflow #308 SEL-L4b-T): a business ID of
/// the `choice_of` step's identity domain and a template target of the pack that shows it.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct TaskIdentityTemplate {
    id: String,
    target_id: String,
}

impl TaskOperationExpectation {
    fn validate(&self) -> Result<(), ContainedTaskError> {
        self.page_id.normalized()?;
        if !actingcommand_contract::postcondition_timeout_is_valid(self.timeout_ms) {
            return Err(ContainedTaskError::new(
                ExecutionKernelCode::ContainedTaskControlInvalid.code(),
            ));
        }
        // PERF-B1 (R1, R2): the step's own wait interval, bounded as the control's is.
        validate_bounded(self.interval_ms, MAX_DECLARED_INTERVAL_MS)
    }
}

#[derive(Debug, Deserialize)]
#[serde(untagged)]
enum TaskRecovery {
    Kind(String),
    Config {
        kind: String,
        #[serde(default)]
        task_id: Option<String>,
    },
}

impl TaskRecovery {
    fn validate(&self) -> Result<(), ContainedTaskError> {
        if self.kind() != "return_home" || self.task_id().trim().is_empty() {
            Err(ContainedTaskError::new(
                ExecutionKernelCode::ContainedTaskRecoveryInvalid.code(),
            ))
        } else {
            Ok(())
        }
    }

    fn kind(&self) -> &str {
        match self {
            Self::Kind(kind) | Self::Config { kind, .. } => kind,
        }
    }

    fn task_id(&self) -> &str {
        match self {
            Self::Kind(_) => "return_home",
            Self::Config { task_id, .. } => task_id.as_deref().unwrap_or("return_home"),
        }
    }
}

/// The `application` effect of an operation (slice #316-B3): launch, restart or stop the
/// application the instance is assigned. No coordinate and no package name: the pointer is the
/// instance's `application_id`, resolved by the runtime boundary.
#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(deny_unknown_fields)]
struct TaskApplicationEffect {
    action: ApplicationLifecycleAction,
}

/// Workflow #463 KP-1 (`contracts/linear-steps.md`, "Key steps"): the `key` effect of a
/// `linear_steps` operation as the package writes it, `{"key": "back"}`. Its word is held to the
/// vocabulary ([`StepKey`]) when the step plan is admitted (`key_unknown`).
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct TaskKeyEffect {
    key: String,
}

#[derive(Debug, Deserialize)]
struct TaskOperation {
    id: String,
    from: String,
    #[serde(default)]
    to: Option<PageDeclaration>,
    #[serde(default)]
    expect_after: Option<TaskOperationExpectation>,
    /// Exactly one of `click`, `application`, `select`, (#411 B36/B19) `wait` and (Workflow #463
    /// KP-1, `linear_steps` only) `key` carries the effect.
    #[serde(default)]
    click: Option<TaskClick>,
    #[serde(default)]
    application: Option<TaskApplicationEffect>,
    /// Workflow #463 KP-1: a key step presses one key of the vocabulary on its page.
    #[serde(default)]
    key: Option<TaskKeyEffect>,
    /// Workflow #501 S3: an external step lends the instance to an external runner's one
    /// process; admitted only under `linear_steps`.
    #[serde(default)]
    external: Option<external_step::TaskExternalEffect>,
    /// A select step (Workflow #308): a candidate of a layout chosen by a policy document.
    #[serde(default)]
    select: Option<selection::TaskSelect>,
    /// The admitted select step, set by contained task admission and never read from the
    /// package.
    #[serde(skip)]
    prepared_select: Option<Box<selection::PreparedSelect>>,
    #[serde(default)]
    on_error: Option<String>,
    #[serde(default)]
    retryable: Option<bool>,
    #[serde(default)]
    max_attempts: Option<u32>,
    #[serde(default)]
    retry_interval_ms: Option<u64>,
    #[serde(default)]
    post_delay_ms: Option<u64>,
    #[serde(default)]
    guard: Option<OperationGuard>,
    #[serde(default)]
    unguarded_trusted_coordinate: bool,
    /// Workflow #336: the declared intermediate state after this operation's input; admitted
    /// only under `linear_steps`.
    #[serde(default)]
    transition: Option<linear::TaskTransition>,
    /// Workflow #339: the operation's page may not appear, and the operation is then skipped;
    /// admitted only under `linear_steps`.
    #[serde(default)]
    optional: Option<linear::TaskOptional>,
    /// Workflow #477 LR-1: how often a click step whose page after its press is its page before
    /// it presses there (a whole number, or the value of a fact cap's key less `minus`); admitted
    /// only under `linear_steps`.
    #[serde(default)]
    presses: Option<linear::TaskPresses>,
    /// Workflow #390 EXEC-2: the screen is watched for a while after the operation's destination
    /// passed; task schema `0.9`, page-graph tasks only.
    #[serde(default)]
    observation_window: Option<observation_window::TaskObservationWindow>,
    /// Workflow #390 EXEC-2: the click is checked again on fresh frames before its input; task
    /// schema `0.9`, page-graph tasks only.
    #[serde(default)]
    input_recheck: Option<observation_window::TaskInputRecheck>,
    /// Workflow #390 EXEC-1: the operation is a candidate only while a target passes or does
    /// not pass on its step's frame; task schema `0.9`, page-graph tasks only.
    #[serde(default)]
    when: Option<candidates::TaskWhen>,
    /// Workflow #390 EXEC-1: a guard refusal on the step's frame passes over to the page's next
    /// candidate; task schema `0.9`, page-graph clicks with a declared guard only. #411 B22: or,
    /// keyed, ends the run with its key on a definite fail.
    #[serde(default)]
    on_guard_refused: Option<candidates::TaskGuardRefusal>,
    /// #411 B16 part 1: the most dispatches of the operation per run (1..=1000); task schema
    /// `0.9`, page-graph tasks only, never on a designated operation or set member.
    #[serde(default)]
    max_runs: Option<u32>,
    /// #411 B16 part 1: what the run does once it dispatched the operation `max_runs` times;
    /// declared exactly with `max_runs`.
    #[serde(default)]
    on_max_runs: Option<candidates::TaskOnMaxRuns>,
    /// #411 B36/B19 (A35-S3): a wait step, an operation without input that waits on its `from`
    /// page for one of its destinations; task schema `0.9`, page-graph tasks only.
    #[serde(default)]
    wait: Option<wait_step::TaskWait>,
    /// Workflow #428 S168-4: a list reading, as the package writes it; admission reads it into
    /// `prepared_list` and refuses it with `contained_task_resource_reading_invalid`.
    #[serde(default)]
    read_list: Option<serde_json::Value>,
    /// The admitted list reading, set by contained task admission and never read from the
    /// package.
    #[serde(skip)]
    prepared_list: Option<Box<list_reading::PreparedListReading>>,
}

impl TaskOperation {
    /// Workflow #479 IOS-ENTRY (0.12.119): whether the step's effect starts the application, a
    /// `launch` or a `restart`: its arrival wait takes a frame of the other orientation as a frame
    /// that did not confirm it ([`sample_retry::is_turned_frame`]).
    fn starts_application(&self) -> bool {
        self.application.as_ref().is_some_and(|effect| {
            matches!(
                effect.action,
                ApplicationLifecycleAction::Launch | ApplicationLifecycleAction::Restart
            )
        })
    }

    /// Workflow #308 SEL-L4b: the outcome key of the step's `on_empty`, when it declares one.
    fn on_empty_key(&self) -> Option<&str> {
        self.select
            .as_ref()
            .and_then(selection::TaskSelect::on_empty_key)
    }

    /// Workflow #482 K1-S2: the second key of the step's `on_empty`, `passed_over_key`, when it
    /// declares one.
    fn on_empty_passed_over_key(&self) -> Option<&str> {
        self.select
            .as_ref()
            .and_then(selection::TaskSelect::passed_over_key)
    }

    /// Workflow #308 SEL-L4b (S0 §1.7): a scan select's own time limit, which replaces the step
    /// timeout.
    fn scan_max_ms(&self) -> Option<u64> {
        self.select
            .as_ref()
            .and_then(selection::TaskSelect::scan)
            .map(|scan| scan.max_ms())
            // Workflow #428 S168-4: so is an admitted list reading's.
            .or_else(|| {
                self.prepared_list
                    .as_deref()
                    .map(list_reading::PreparedListReading::max_ms)
            })
    }

    fn effective_timing(&self, control: &TaskControl) -> EffectiveOperationTiming {
        let timeout = self
            .expect_after
            .as_ref()
            .and_then(|expectation| expectation.timeout_ms);
        let interval = self
            .expect_after
            .as_ref()
            .and_then(|expectation| expectation.interval_ms);
        EffectiveOperationTiming {
            operation_id: self.id.clone(),
            expect_after: self.expect_after.is_some(),
            timeout: timeout.map_or_else(
                || control.step_timeout(),
                |milliseconds| EffectiveTimingValue {
                    milliseconds,
                    source: EffectiveTimingSource::ExpectAfter,
                },
            ),
            interval: interval.map_or_else(
                || control.capture_interval(),
                |milliseconds| EffectiveTimingValue {
                    milliseconds,
                    source: EffectiveTimingSource::ExpectAfter,
                },
            ),
            postdelay: EffectiveTimingValue {
                milliseconds: self.post_delay_ms.unwrap_or(0),
                source: if self.post_delay_ms.is_some() {
                    EffectiveTimingSource::Operation
                } else {
                    EffectiveTimingSource::NotSpecified
                },
            },
        }
    }

    fn validate(
        &self,
        control: &TaskControl,
        defaults: TaskOperationDefaults,
        schema_version: &str,
    ) -> Result<(), ContainedTaskError> {
        if self.id.trim().is_empty() || self.from.trim().is_empty() {
            return Err(ContainedTaskError::new(
                ExecutionKernelCode::ContainedTaskOperationInvalid.code(),
            ));
        }
        self.destination_pages()?;
        if let Some(expectation) = &self.expect_after {
            expectation.validate()?;
        }
        if self
            .on_error
            .as_deref()
            .is_some_and(|value| value != "return_home")
        {
            return Err(ContainedTaskError::new(
                ExecutionKernelCode::ContainedTaskOperationInvalid.code(),
            ));
        }
        self.retry_policy(
            defaults,
            control.timeout_ms.unwrap_or(DEFAULT_TASK_TIMEOUT_MS),
        )?;
        if self
            .post_delay_ms
            .is_some_and(|value| value == 0 || value > MAX_POST_DELAY_MS)
        {
            return Err(ContainedTaskError::new(
                ExecutionKernelCode::ContainedTaskOperationInvalid.code(),
            ));
        }
        observation_window::validate_operation(self, control, schema_version)?;
        candidates::validate_operation(self, schema_version)?;
        match (&self.click, &self.application, &self.select) {
            (Some(click), None, None) => {
                match (&self.guard, self.unguarded_trusted_coordinate) {
                    (Some(_), true) | (None, false) => {
                        return Err(ContainedTaskError::new(
                            ExecutionKernelCode::ContainedTaskGuardMissing.code(),
                        ));
                    }
                    (Some(guard), false) => guard.validate(self, control)?,
                    (None, true) => {}
                }
                click.validate(&control.resolution, self.guard.as_ref(), schema_version)
            }
            // An application effect has no coordinate: nothing to guard, nothing to trust.
            (None, Some(_), None) if self.guard.is_none() && !self.unguarded_trusted_coordinate => {
                Ok(())
            }
            // A select step declares a guard of any admitted kind and its postcondition, and is
            // never a trusted coordinate; its layout and policy are admitted with the pack.
            (None, None, Some(select)) => {
                let guard = match (&self.guard, self.unguarded_trusted_coordinate) {
                    (Some(guard), false) if self.expect_after.is_some() => guard,
                    _ => {
                        return Err(ContainedTaskError::with_detail(
                            ExecutionKernelCode::ContainedTaskSelectInvalid.code(),
                            format!(
                                "operation={} requires a declared guard, an expect_after and no unguarded trusted coordinate",
                                self.id
                            ),
                        ));
                    }
                };
                guard.validate(self, control)?;
                select.validate(&self.id)
            }
            // #411 B36/B19 (A35-S3): a wait step makes no input: nothing to guard, nothing to
            // trust; the page-graph admission checked its members first
            // (`TaskProgram::validate_wait_steps`).
            (None, None, None)
                if self.wait.is_some()
                    && self.guard.is_none()
                    && !self.unguarded_trusted_coordinate =>
            {
                Ok(())
            }
            // Workflow #428 S168-4: a list reading declares any guard a select step takes and is
            // never a trusted coordinate; its members were admitted first
            // (`TaskProgram::validate_list_reading_members`).
            (None, None, None)
                if self.read_list.is_some()
                    && self.wait.is_none()
                    && !self.unguarded_trusted_coordinate =>
            {
                match &self.guard {
                    Some(guard) => guard.validate(self, control),
                    None => Err(ContainedTaskError::new(
                        ExecutionKernelCode::ContainedTaskGuardMissing.code(),
                    )),
                }
            }
            // Workflow #463 KP-1: a key step's page is recognised by its declared guard before the
            // key is sent, as a click's is; it has no coordinate, so it is never a trusted one. Its
            // word and its mode are the step plan's (`validate_linear`, the page-graph refusal).
            (None, None, None) if self.key.is_some() => {
                match (&self.guard, self.unguarded_trusted_coordinate) {
                    (Some(guard), false) => guard.validate(self, control),
                    _ => Err(ContainedTaskError::new(
                        ExecutionKernelCode::ContainedTaskGuardMissing.code(),
                    )),
                }
            }
            // Workflow #501 S3: an external step makes no input of the kernel's, as an application
            // effect: nothing to guard, nothing to trust. Its values and its mode are the step
            // plan's (`validate_linear`, the page-graph refusal).
            (None, None, None)
                if self.external.is_some()
                    && self.guard.is_none()
                    && !self.unguarded_trusted_coordinate =>
            {
                Ok(())
            }
            _ => Err(ContainedTaskError::new(
                ExecutionKernelCode::ContainedTaskOperationInvalid.code(),
            )),
        }
    }

    fn retry_policy(
        &self,
        defaults: TaskOperationDefaults,
        task_timeout_ms: u64,
    ) -> Result<Option<RunOperationPolicy>, ContainedTaskError> {
        let (retryable, max_attempts, retry_interval_ms) =
            match (self.retryable, self.max_attempts, self.retry_interval_ms) {
                (None, None, None) => return Ok(None),
                (Some(false), max_attempts, retry_interval_ms) => (
                    false,
                    max_attempts.or(defaults.max_attempts).unwrap_or(1),
                    retry_interval_ms
                        .or(defaults.retry_interval_ms)
                        .unwrap_or(1),
                ),
                (Some(true), max_attempts, retry_interval_ms) => (
                    true,
                    max_attempts.or(defaults.max_attempts).ok_or_else(|| {
                        ContainedTaskError::new(
                            ExecutionKernelCode::ContainedTaskOperationInvalid.code(),
                        )
                    })?,
                    retry_interval_ms
                        .or(defaults.retry_interval_ms)
                        .ok_or_else(|| {
                            ContainedTaskError::new(
                                ExecutionKernelCode::ContainedTaskOperationInvalid.code(),
                            )
                        })?,
                ),
                _ => {
                    return Err(ContainedTaskError::new(
                        ExecutionKernelCode::ContainedTaskOperationInvalid.code(),
                    ));
                }
            };
        if retryable
            && (self.destination_pages()?.is_empty() || retry_interval_ms > task_timeout_ms)
        {
            return Err(ContainedTaskError::new(
                ExecutionKernelCode::ContainedTaskOperationInvalid.code(),
            ));
        }
        RunOperationPolicy::new(
            retryable,
            max_attempts,
            retry_interval_ms,
            self.on_error.clone(),
        )
        .map(Some)
        .map_err(|_| {
            ContainedTaskError::new(ExecutionKernelCode::ContainedTaskOperationInvalid.code())
        })
    }

    fn failure_decision(
        &self,
        policy: &RunOperationPolicy,
        attempt: u32,
        reason: impl Into<ContainedTaskCode>,
        after_page: Option<String>,
        stage: RunFailureStage,
    ) -> Result<RunOperationFailureDecision, ContainedTaskError> {
        // Workflow #428 DIAG-SI: a refused failure observation or decision names its kind and the
        // operation.
        let refused = |error: RunDecisionError| {
            state_invalid(decision_problem(&error), |outcome| {
                outcome.pack_operation_id(self.id.as_str())
            })
        };
        let observation = RunFailureObservation::new(&self.id, attempt, reason, after_page, stage)
            .map_err(refused)?;
        decide_run_operation_failure(policy, observation).map_err(refused)
    }

    fn destination_pages(&self) -> Result<Vec<String>, ContainedTaskError> {
        let to = self
            .to
            .as_ref()
            .map(PageDeclaration::normalized)
            .transpose()?;
        let expected = self
            .expect_after
            .as_ref()
            .map(|expectation| expectation.page_id.normalized())
            .transpose()?;
        match (to, expected) {
            (Some(to), Some(expected)) if to != expected => Err(ContainedTaskError::new(
                ExecutionKernelCode::ContainedTaskDestinationConflict.code(),
            )),
            (Some(to), _) => Ok(to),
            (None, Some(expected)) => Ok(expected),
            (None, None) => Ok(Vec::new()),
        }
    }

    fn matching_destination_count(
        &self,
        control: &TaskControl,
        observation: &PageObservation,
    ) -> Result<usize, ContainedTaskError> {
        Ok(self
            .destination_pages()?
            .iter()
            .filter(|expected| {
                crate::page_anchor_matches(&control.game, &observation.page_label, expected)
            })
            .count())
    }

    fn guard_outcome<R: ContainedTaskRuntime>(
        &self,
        control: &TaskControl,
        observation: &PageObservation,
        evaluator: &RecognitionEvaluator,
        runtime: &mut R,
        step_timing: Option<ContainedTaskTimingContext>,
    ) -> Result<
        (ContainedTaskGuardOutcome, Option<TargetEvaluation>),
        ContainedTaskRunError<R::Error>,
    > {
        self.judged_guard_outcome(
            control,
            observation,
            evaluator,
            runtime,
            step_timing,
            &mut None,
        )
    }

    /// [`Self::guard_outcome`]; #411 B22 (B-train plan §2.11 item 2): when the guard target was
    /// evaluated and did not pass, its evaluation is handed out in `refused_on` with the
    /// `contained_task_guard_refused` refusal, so that a keyed `on_guard_refused` reads the
    /// failing member typed. A page mismatch evaluates no target and hands out none.
    fn judged_guard_outcome<R: ContainedTaskRuntime>(
        &self,
        control: &TaskControl,
        observation: &PageObservation,
        evaluator: &RecognitionEvaluator,
        runtime: &mut R,
        step_timing: Option<ContainedTaskTimingContext>,
        refused_on: &mut Option<TargetEvaluation>,
    ) -> Result<
        (ContainedTaskGuardOutcome, Option<TargetEvaluation>),
        ContainedTaskRunError<R::Error>,
    > {
        if self.unguarded_trusted_coordinate {
            runtime
                .record_guard_evaluation(
                    None,
                    None,
                    ContainedTaskGuardEvaluation::TrustedCoordinate,
                )
                .map_err(ContainedTaskRunError::Boundary)?;
            return Ok((ContainedTaskGuardOutcome::TrustedCoordinate, None));
        }
        let guard = self.guard.as_ref().ok_or_else(|| {
            ContainedTaskError::new(ExecutionKernelCode::ContainedTaskGuardMissing.code())
        })?;
        if !crate::page_anchor_matches(&control.game, &observation.page_label, &guard.page_id) {
            runtime
                .record_guard_evaluation(
                    Some(&guard.target_id),
                    None,
                    ContainedTaskGuardEvaluation::PageMismatch,
                )
                .map_err(ContainedTaskRunError::Boundary)?;
            return Err(ContainedTaskError::with_detail(
                ExecutionKernelCode::ContainedTaskGuardRefused.code(),
                format!(
                    "operation={} expected_page={} observed_page={}",
                    self.id, guard.page_id, observation.page_label
                ),
            )
            .with_values(guard_refusal_values(
                observation,
                GuardProblem::PageMismatch,
            ))
            .into());
        }
        let sampling = observation.sampling.map(|original| {
            step_timing
                .map(|timing| (timing, timing.deadline()))
                .unwrap_or(original)
        });
        let mut recording_error = None;
        // Workflow #386 SR-1 (scheduling model §2.1): a sample recognition that ran past the
        // deadline is the observation's sampling timeout, not a guard evaluation failure.
        let mut deadline_passed = false;
        let result = {
            // Workflow #386 SR-1 (§2.2): a cancellation ends the run under its own code; past
            // the deadline the observation's sampling timed out.
            if let Some((timing, deadline)) = sampling {
                runtime
                    .candidate_sampling_checkpoint()
                    .map_err(ContainedTaskRunError::operation::<R>)?;
                if budget_observation_now(runtime, timing.pace()) >= deadline {
                    return Err(ContainedTaskError::new(
                        ExecutionKernelCode::RecognitionSampleDeadlineExceeded.code(),
                    )
                    .into());
                }
            }
            // #385 P-k: the recognition pack compares its sample deadline with the wall clock,
            // so it is handed the wall instant the budget deadline falls on.
            let pack_deadline = sampling
                .map(|(timing, deadline)| wall_deadline_now(runtime, timing.pace(), deadline));
            let mut recorder = |target: &str,
                                result: &actingcommand_recognition_pack::RecognitionPackResult<
                TargetEvaluation,
            >,
                                started: Instant,
                                ended: Instant| {
                let Some((timing, deadline)) = sampling else {
                    return Err(actingcommand_recognition_pack::RecognitionPackError::fatal(
                        "recognition sampling context unavailable",
                    ));
                };
                let measured = ContainedTaskEvaluationTiming {
                    elapsed_us: observe_instant_span(started, ended),
                    budget_before: timing.budget_at(started),
                    result: if result.is_ok() {
                        actingcommand_contract::TaskTimingResult::Ok
                    } else {
                        actingcommand_contract::TaskTimingResult::Err
                    },
                };
                if let Err(error) = runtime.record_candidate_evaluation(target, result, measured) {
                    recording_error = Some(error);
                    return Err(actingcommand_recognition_pack::RecognitionPackError::fatal(
                        "recognition sample recording failed",
                    ));
                }
                if budget_observation_now(runtime, timing.pace()) >= deadline {
                    deadline_passed = true;
                    return Err(actingcommand_recognition_pack::RecognitionPackError::fatal(
                        "recognition sample deadline exceeded",
                    ));
                }
                Ok(())
            };
            let scenes = observation
                .sample_scenes
                .iter()
                .chain(std::iter::once(&observation.scene))
                .collect::<Vec<_>>();
            let mut context = evaluator
                .scene_context_with_samples(&scenes)
                .map_err(|error| {
                    ContainedTaskError::with_detail(
                        ExecutionKernelCode::RecognitionSamplesUnavailable.code(),
                        error.to_string(),
                    )
                })?;
            if let Some(pack_deadline) = pack_deadline {
                context = context.with_sample_deadline(pack_deadline);
            }
            let context = context.with_sample_recorder(&mut recorder);
            context.evaluate_target(&guard.target_id)
        };
        if let Some(error) = recording_error {
            return Err(ContainedTaskRunError::Boundary(error));
        }
        runtime
            .record_guard_evaluation(
                Some(&guard.target_id),
                Some(&result),
                ContainedTaskGuardEvaluation::Evaluated,
            )
            .map_err(ContainedTaskRunError::Boundary)?;
        if deadline_passed {
            return Err(ContainedTaskError::new(
                ExecutionKernelCode::RecognitionSampleDeadlineExceeded.code(),
            )
            .into());
        }
        let target = result.map_err(|error| {
            // Workflow #396 REC-1: a text read that refused to conclude names its code as
            // the `cause=` token until the kernel's errors carry `caused_by` links.
            let detail = match error.outcome() {
                Some(outcome) => format!("{error} cause={}", outcome.code().as_str()),
                None => error.to_string(),
            };
            // Workflow #469 D4b: a failure of the vision provider is
            // `contained_task_vision_provider_failed`, with the same detail.
            ContainedTaskError::with_detail(
                target_evaluation_failure_code(
                    &error,
                    SharedCode::ContainedTaskGuardEvaluationFailed.code(),
                ),
                detail,
            )
        })?;
        if !target.passed {
            let detail = match &target.failure {
                Some(failure) => format!(
                    "operation={} target={} cause={}",
                    self.id,
                    guard.target_id,
                    failure.code().as_str()
                ),
                None => format!("operation={} target={}", self.id, guard.target_id),
            };
            // Workflow #469 K2: the target's own registered reason, when it has one, is the
            // refusal's `failure_code`.
            let mut values = guard_refusal_values(observation, GuardProblem::TargetNotPassed);
            if let Some(reason) = target
                .failure
                .as_ref()
                .and_then(|failure| failure.code().registered())
            {
                values = values.failure_code(reason);
            }
            *refused_on = Some(target);
            return Err(ContainedTaskError::with_detail(
                ExecutionKernelCode::ContainedTaskGuardRefused.code(),
                detail,
            )
            .with_values(values)
            .into());
        }
        let outcome = ContainedTaskGuardOutcome::Passed {
            page_label: observation.page_label.clone(),
            target_id: target.id.clone(),
            target_kind: target_kind_name(target.kind).to_string(),
        };
        Ok((outcome, Some(target)))
    }
}

/// #411 A30: a guard refusal's outcome names the page of the frame the guard judged on
/// (`page_id`); the host adds that frame (`artifact_id`, the run's `GuardRejection` pin).
/// Workflow #469 K2 (register §1.396): and why the guard refused (`guard_problem`), the branch
/// that refused: the frame's page is not the guard's, the guard's target did not pass on its page,
/// or a trusted-coordinate step's gap frame left the page the step was dispatched from.
fn guard_refusal_values(observation: &PageObservation, problem: GuardProblem) -> Outcome {
    Outcome::new(ExecutionKernelCode::ContainedTaskGuardRefused.code())
        .page_id(observation.page_label.as_str())
        .guard_problem(problem)
}

#[derive(Debug, Deserialize)]
struct OperationGuard {
    page_id: String,
    target_id: String,
    expected_rect: ClickRect,
    #[serde(default)]
    verify_template: Option<String>,
    #[serde(default)]
    color_probe: Option<String>,
    /// A named check (a `composite` target) guards the input (`selection-graph.md`).
    #[serde(default)]
    check: Option<String>,
    /// Workflow #396 REC-1: a locate OCR target, the guard's own target, guards the input and
    /// gives a `target` or `offset` click its box.
    #[serde(default)]
    verify_text: Option<String>,
}

impl OperationGuard {
    fn validate(
        &self,
        operation: &TaskOperation,
        control: &TaskControl,
    ) -> Result<(), ContainedTaskError> {
        if self.page_id.trim().is_empty()
            || self.target_id.trim().is_empty()
            || !crate::page_anchor_matches(&control.game, &self.page_id, &operation.from)
            || (self.verify_template.is_none()
                && self.color_probe.is_none()
                && self.check.is_none()
                && self.verify_text.is_none())
            || self
                .verify_text
                .as_deref()
                .is_some_and(|text| text != self.target_id)
        {
            return Err(ContainedTaskError::new(
                ExecutionKernelCode::ContainedTaskGuardInvalid.code(),
            ));
        }
        self.expected_rect.validate(&control.resolution)?;
        Ok(())
    }
}

#[derive(Debug, Deserialize)]
struct TaskClick {
    kind: String,
    #[serde(default)]
    x: Option<i32>,
    #[serde(default)]
    y: Option<i32>,
    #[serde(default)]
    width: Option<i32>,
    #[serde(default)]
    height: Option<i32>,
    #[serde(default)]
    duration_ms: Option<u64>,
    #[serde(default)]
    target_id: Option<String>,
    #[serde(default)]
    offset: Option<ClickRect>,
    #[serde(default)]
    from_rect: Option<ClickRect>,
    #[serde(default)]
    to_rect: Option<ClickRect>,
    #[serde(default)]
    corner_rect: Option<ClickRect>,
    #[serde(default)]
    horizontal_duration_ms: Option<u64>,
    #[serde(default)]
    corner_hold_ms: Option<u64>,
    #[serde(default)]
    brake_distance_px: Option<i32>,
    #[serde(default)]
    brake_duration_ms: Option<u64>,
    /// Workflow #406 T3: a path drag's box, the number of its turns and its shortest segment.
    #[serde(default)]
    box_rect: Option<ClickRect>,
    #[serde(default)]
    turns: Option<u64>,
    #[serde(default)]
    min_segment_px: Option<u64>,
    /// Workflow #522 S4d (`package` 51; `contracts/display-adapter.md` section 10, "An operation's
    /// own anchor"): the one anchor every box and point of the click's own moves with on a
    /// translated display (a point, a box, a long press, a drag's two ends, a vertical-brake drag's
    /// press and corner); absent means each is placed as before. A click that follows a found box
    /// and a path drag take none (admission refuses it).
    #[serde(default)]
    display_anchor: Option<DisplayAnchor>,
    #[serde(flatten)]
    extra: BTreeMap<String, serde_json::Value>,
}

impl TaskClick {
    fn validate(
        &self,
        resolution: &Resolution,
        guard: Option<&OperationGuard>,
        schema_version: &str,
    ) -> Result<(), ContainedTaskError> {
        match self.kind.as_str() {
            "point" => {
                resolution.validate_point(required(self.x)?, required(self.y)?)?;
            }
            "rect" | "specific_rect" => ClickRect {
                x: required(self.x)?,
                y: required(self.y)?,
                width: required(self.width)?,
                height: required(self.height)?,
            }
            .validate(resolution)?,
            "long_press" | "long_tap" => {
                match self.long_press_box()? {
                    Some(rect) => rect.validate(resolution)?,
                    None => resolution.validate_point(required(self.x)?, required(self.y)?)?,
                }
                if self.duration_ms == Some(0) || self.duration_ms.is_none() {
                    return Err(ContainedTaskError::new(
                        ExecutionKernelCode::ContainedTaskOperationInvalid.code(),
                    ));
                }
            }
            "drag" => {
                self.from_rect
                    .ok_or_else(|| {
                        ContainedTaskError::new(
                            ExecutionKernelCode::ContainedTaskOperationInvalid.code(),
                        )
                    })?
                    .validate(resolution)?;
                self.to_rect
                    .ok_or_else(|| {
                        ContainedTaskError::new(
                            ExecutionKernelCode::ContainedTaskOperationInvalid.code(),
                        )
                    })?
                    .validate(resolution)?;
                if self.duration_ms == Some(0) || self.duration_ms.is_none() {
                    return Err(ContainedTaskError::new(
                        ExecutionKernelCode::ContainedTaskOperationInvalid.code(),
                    ));
                }
            }
            "single_touch_drag_with_vertical_brake_v1" => {
                if !TaskSchema::at_least(schema_version, TaskSchema::V0_7)
                    || self.x.is_some()
                    || self.y.is_some()
                    || self.width.is_some()
                    || self.height.is_some()
                    || self.duration_ms.is_some()
                    || self.target_id.is_some()
                    || self.offset.is_some()
                    || self.to_rect.is_some()
                    || self.has_path_drag_members()
                    || !self.extra.is_empty()
                    || self.horizontal_duration_ms != Some(SEGMENTED_SWIPE_HORIZONTAL_DURATION_MS)
                    || self.corner_hold_ms != Some(SEGMENTED_SWIPE_CORNER_HOLD_MS)
                    || self.brake_distance_px != Some(SEGMENTED_SWIPE_BRAKE_DISTANCE_PX)
                    || self.brake_duration_ms != Some(SEGMENTED_SWIPE_BRAKE_DURATION_MS)
                {
                    return Err(ContainedTaskError::new(
                        ExecutionKernelCode::ContainedTaskOperationInvalid.code(),
                    ));
                }
                self.from_rect
                    .ok_or_else(|| {
                        ContainedTaskError::new(
                            ExecutionKernelCode::ContainedTaskOperationInvalid.code(),
                        )
                    })?
                    .validate(resolution)?;
                let corner = self.corner_rect.ok_or_else(|| {
                    ContainedTaskError::new(
                        ExecutionKernelCode::ContainedTaskOperationInvalid.code(),
                    )
                })?;
                corner.validate(resolution)?;
                let brake_distance = self.brake_distance_px.ok_or_else(|| {
                    ContainedTaskError::new(
                        ExecutionKernelCode::ContainedTaskOperationInvalid.code(),
                    )
                })?;
                if !(1..=256).contains(&brake_distance) || corner.y < brake_distance {
                    return Err(ContainedTaskError::new(
                        ExecutionKernelCode::ContainedTaskOperationInvalid.code(),
                    ));
                }
            }
            // Workflow #406 T3 (plan Q17): exactly the box, the turns, the shortest segment, the
            // duration and the corner hold, within their bounds and the box inside the task's
            // resolution.
            "single_touch_path_drag_v1" => {
                self.path_drag()?.validate(resolution)?;
            }
            "target" | "target_center" | "offset" => {
                let guard = guard.ok_or_else(|| {
                    ContainedTaskError::new(ExecutionKernelCode::ContainedTaskGuardMissing.code())
                })?;
                // Workflow #396 REC-1: a located text gives a `target` or `offset` box; a text
                // target never takes `target_center`, a fixed point. Workflow #522 S4d: such a
                // click takes the anchor of the target it follows, never one of its own.
                if (guard.verify_template.is_none() && guard.verify_text.is_none())
                    || self.display_anchor.is_some()
                    || (self.kind == "target_center" && guard.verify_text.is_some())
                    || self
                        .target_id
                        .as_deref()
                        .is_some_and(|target_id| target_id != guard.target_id)
                {
                    return Err(ContainedTaskError::new(
                        ExecutionKernelCode::ContainedTaskOperationInvalid.code(),
                    ));
                }
                if self.kind == "offset" {
                    self.offset
                        .ok_or_else(|| {
                            ContainedTaskError::new(
                                ExecutionKernelCode::ContainedTaskOperationInvalid.code(),
                            )
                        })?
                        .validate_shape()?;
                } else if let Some(offset) = self.offset {
                    offset.validate_shape()?;
                }
            }
            _ => {
                return Err(ContainedTaskError::new(
                    ExecutionKernelCode::ContainedTaskPrimitiveUnsupported.code(),
                ));
            }
        }
        Ok(())
    }

    /// Tests only: the input of a runtime without the touch configuration (plan Q14), its boxes
    /// drawn uniformly with `action_seed` ([`Self::draw_input`]).
    #[cfg(test)]
    fn input_action(
        &self,
        resolution: &Resolution,
        target: Option<&TargetEvaluation>,
        action_seed: Option<u64>,
    ) -> Result<(InputAction, Option<InputSamplingEvidence>), ContainedTaskError> {
        self.draw_input::<std::convert::Infallible>(
            resolution,
            target,
            PointDraw::uniform(action_seed),
            &mut no_touch_choice,
        )
        .map_err(uniform_draw_error)
    }

    /// Tests only: [`Self::draw_input_on`] on a frame of the base (no map: a target's box is
    /// taken as it was found).
    #[cfg(test)]
    fn draw_input<E>(
        &self,
        resolution: &Resolution,
        target: Option<&TargetEvaluation>,
        draw: PointDraw,
        choose: &mut TouchChoice<'_, E>,
    ) -> Result<(InputAction, Option<InputSamplingEvidence>), ContainedTaskRunError<E>> {
        self.draw_input_on(resolution, None, target, draw, choose)
    }

    /// The click's input and its sampling evidence. Workflow #406 T12: its box points are drawn
    /// by `draw`; a single-region press with several candidates lands where `choose` (the
    /// runtime's landing history) chooses. Workflow #392 DA-2b-B: `map` is the map of the frame
    /// the target was recognised on; under a translation the target's box, found on the scale
    /// frame, goes back to the base box the map places there (`display_gate::base_click_box`), and
    /// a `target_center` tap is the base point placed at the centre of its box
    /// (`display_gate::base_centre_tap`); under every other map, and without one, both are as
    /// before. Fix round 1 (review item 2): the click's own offset is added to the box as found,
    /// in the scale frame, before it goes back to the base. Tests only since Workflow #522 S4c:
    /// [`Self::draw_input_anchored`] with no anchor.
    #[cfg(test)]
    fn draw_input_on<E>(
        &self,
        resolution: &Resolution,
        map: Option<&actingcommand_display_adapter::DisplayMap>,
        target: Option<&TargetEvaluation>,
        draw: PointDraw,
        choose: &mut TouchChoice<'_, E>,
    ) -> Result<(InputAction, Option<InputSamplingEvidence>), ContainedTaskRunError<E>> {
        self.draw_input_anchored(resolution, map, target, None, draw, choose)
    }

    /// Workflow #522 S4c (`contracts/display-adapter.md` section 10, "Found boxes"): the click's
    /// input and its sampling evidence as [`Self::draw_input_on`] draws them, `anchor` the
    /// `display_anchor` of the recognition target the click follows. Under a translation a box
    /// found of such a target goes back to the base in the anchor's zones alone
    /// (`display_gate::base_click_box_anchored`: never `between_zones`, `outside_frame` at
    /// `display_input_map` unless it lies wholly inside the scale frame where the anchor places
    /// it; fix round 1: that refusal names the target, `target_id`), and every sampling region of
    /// the input carries the anchor (`display_anchor`, ledger revision 17), so that the host sends
    /// it and the task evidence pairs it in those zones; a
    /// `target_center` tap is the base box's centre, drawn as the one-pixel box there so that its
    /// region carries the anchor (a seedless draw records no evidence and sends it by its own
    /// zone). Without an anchor, and under every map but a translation, as before, byte for byte.
    fn draw_input_anchored<E>(
        &self,
        resolution: &Resolution,
        map: Option<&actingcommand_display_adapter::DisplayMap>,
        target: Option<&TargetEvaluation>,
        anchor: Option<DisplayAnchor>,
        draw: PointDraw,
        choose: &mut TouchChoice<'_, E>,
    ) -> Result<(InputAction, Option<InputSamplingEvidence>), ContainedTaskRunError<E>> {
        // Workflow #522 S4c: an anchor moves anything only on a translation.
        let anchor = anchor.filter(|_| {
            map.is_some_and(|map| map.kind() == actingcommand_contract::DisplayMapKind::Translate)
        });
        // Workflow #522 S4d (`contracts/display-adapter.md` section 10, "An operation's own
        // anchor"): the anchor the click declares for its own boxes and points, likewise only on a
        // translation. Each of its boxes (a point as the one-pixel box there) must lie wholly inside
        // the scale frame where that anchor places it, else `display_map_unresolved`
        // (`outside_frame`) at `display_input_map` before anything is drawn, and every sampling
        // region of the input carries it, so that the host sends it and the task evidence pairs it
        // in its zones. Without one, and under every map but a translation, as before, byte for
        // byte.
        let own = self.display_anchor.filter(|_| {
            map.is_some_and(|map| map.kind() == actingcommand_contract::DisplayMapKind::Translate)
        });
        let fits = |rect: ClickRect| -> Result<(), ContainedTaskError> {
            match map {
                Some(map) => display_gate::own_box_fits(map, rect, own),
                None => Ok(()),
            }
        };
        let carried = |sampling: Option<InputSamplingEvidence>| {
            sampling.map(|sampling| sampling.with_display_anchor(own))
        };
        let (action, sampling) = match self.kind.as_str() {
            "point" => {
                let (x, y) = (required(self.x)?, required(self.y)?);
                match own {
                    // Workflow #522 S4d: drawn as the one-pixel box there, so that its region
                    // carries the anchor.
                    Some(_) => {
                        let pixel = one_pixel_box(x, y);
                        pixel.validate(resolution)?;
                        fits(pixel)?;
                        let (action, sampling) = drawn_tap(pixel, draw, choose)?;
                        (action, carried(sampling))
                    }
                    None => (InputAction::Tap { x, y }, None),
                }
            }
            "rect" | "specific_rect" => {
                let rect = ClickRect {
                    x: required(self.x)?,
                    y: required(self.y)?,
                    width: required(self.width)?,
                    height: required(self.height)?,
                };
                rect.validate(resolution)?;
                fits(rect)?;
                let (action, sampling) = drawn_tap(rect, draw, choose)?;
                (action, carried(sampling))
            }
            "long_press" | "long_tap" => {
                let duration_ms = self.duration_ms.ok_or_else(|| {
                    ContainedTaskError::new(
                        ExecutionKernelCode::ContainedTaskOperationInvalid.code(),
                    )
                })?;
                match (self.long_press_box()?, own) {
                    (Some(rect), _) => {
                        rect.validate(resolution)?;
                        fits(rect)?;
                        let (action, sampling) = drawn_long_tap(rect, duration_ms, draw, choose)?;
                        (action, carried(sampling))
                    }
                    // Workflow #522 S4d: a long press without a box held as the one-pixel box at
                    // its point, so that its region carries the anchor.
                    (None, Some(_)) => {
                        let pixel = one_pixel_box(required(self.x)?, required(self.y)?);
                        pixel.validate(resolution)?;
                        fits(pixel)?;
                        let (action, sampling) = drawn_long_tap(pixel, duration_ms, draw, choose)?;
                        (action, carried(sampling))
                    }
                    (None, None) => (
                        InputAction::LongTap {
                            x: required(self.x)?,
                            y: required(self.y)?,
                            duration_ms,
                        },
                        None,
                    ),
                }
            }
            "drag" => {
                let from = self.from_rect.ok_or_else(|| {
                    ContainedTaskError::new(
                        ExecutionKernelCode::ContainedTaskOperationInvalid.code(),
                    )
                })?;
                let to = self.to_rect.ok_or_else(|| {
                    ContainedTaskError::new(
                        ExecutionKernelCode::ContainedTaskOperationInvalid.code(),
                    )
                })?;
                from.validate(resolution)?;
                to.validate(resolution)?;
                fits(from)?;
                fits(to)?;
                let (action, sampling) = sampled_swipe(
                    from,
                    to,
                    self.duration_ms.ok_or_else(|| {
                        ContainedTaskError::new(
                            ExecutionKernelCode::ContainedTaskOperationInvalid.code(),
                        )
                    })?,
                    draw,
                )?;
                (action, carried(sampling))
            }
            "single_touch_drag_with_vertical_brake_v1" => {
                let from = self.from_rect.ok_or_else(|| {
                    ContainedTaskError::new(
                        ExecutionKernelCode::ContainedTaskOperationInvalid.code(),
                    )
                })?;
                let corner = self.corner_rect.ok_or_else(|| {
                    ContainedTaskError::new(
                        ExecutionKernelCode::ContainedTaskOperationInvalid.code(),
                    )
                })?;
                fits(from)?;
                fits(corner)?;
                let (action, sampling) = sampled_segmented_swipe(
                    from,
                    corner,
                    self.horizontal_duration_ms.ok_or_else(|| {
                        ContainedTaskError::new(
                            ExecutionKernelCode::ContainedTaskOperationInvalid.code(),
                        )
                    })?,
                    self.corner_hold_ms.ok_or_else(|| {
                        ContainedTaskError::new(
                            ExecutionKernelCode::ContainedTaskOperationInvalid.code(),
                        )
                    })?,
                    self.brake_distance_px.ok_or_else(|| {
                        ContainedTaskError::new(
                            ExecutionKernelCode::ContainedTaskOperationInvalid.code(),
                        )
                    })?,
                    self.brake_duration_ms.ok_or_else(|| {
                        ContainedTaskError::new(
                            ExecutionKernelCode::ContainedTaskOperationInvalid.code(),
                        )
                    })?,
                    draw,
                )?;
                (action, carried(sampling))
            }
            "single_touch_path_drag_v1" => {
                let path = self.path_drag()?;
                path.validate(resolution)?;
                (path.generate(draw)?, None)
            }
            "target" | "target_center" | "offset" => {
                let target = target.ok_or_else(|| {
                    ContainedTaskError::new(
                        ExecutionKernelCode::ContainedTaskGuardTargetMissing.code(),
                    )
                })?;
                // Workflow #392 DA-2b-B fix round 1 (review item 2): the click's offset is added
                // where the box was found (an offset is a length, the same in the scale frame as
                // in the base), and only then does the box go back to the base, so the click lands
                // at the found position plus the offset whatever zone either lies in.
                let (mut rect, located_text) = target_click_box(target)?;
                if located_text && self.kind == "target_center" {
                    return Err(ContainedTaskError::new(
                        ExecutionKernelCode::ContainedTaskOperationInvalid.code(),
                    )
                    .into());
                }
                if self.kind == "offset" {
                    let offset = self.offset.ok_or_else(|| {
                        ContainedTaskError::new(
                            ExecutionKernelCode::ContainedTaskOperationInvalid.code(),
                        )
                    })?;
                    let offset = scaled_click_offset(offset, target)?;
                    rect = ClickRect {
                        x: rect.x + offset.x,
                        y: rect.y + offset.y,
                        width: offset.width,
                        height: offset.height,
                    };
                } else if let Some(offset) = self.offset {
                    let offset = scaled_click_offset(offset, target)?;
                    rect = ClickRect {
                        x: rect.x + offset.x,
                        y: rect.y + offset.y,
                        width: offset.width,
                        height: offset.height,
                    };
                }
                if let Some(map) = map {
                    // Workflow #522 S4c: in the anchor's zones alone when the target declares one.
                    // Fix round 1: a refusal of such a box names the target (`target_id`).
                    rect = display_gate::base_click_box_anchored(map, rect, anchor).map_err(
                        |refused| {
                            if anchor.is_some() {
                                refused.naming_target(&target.id)
                            } else {
                                refused
                            }
                        },
                    )?;
                }
                rect.validate(resolution)?;
                match (self.kind == "target_center", map, anchor) {
                    // Workflow #522 S4c: the base box's centre, which the anchor's zones place at
                    // the centre of the box as found, drawn as the one-pixel box there.
                    (true, Some(_), Some(anchor)) => {
                        let centre = ClickRect {
                            x: rect.x + rect.width / 2,
                            y: rect.y + rect.height / 2,
                            width: 1,
                            height: 1,
                        };
                        let (action, sampling) = drawn_tap(centre, draw, choose)?;
                        (
                            action,
                            sampling.map(|sampling| sampling.with_display_anchor(Some(anchor))),
                        )
                    }
                    (true, _, _) => {
                        let (x, y) = match map {
                            Some(map) => display_gate::base_centre_tap(map, rect)?,
                            None => (rect.x + rect.width / 2, rect.y + rect.height / 2),
                        };
                        (InputAction::Tap { x, y }, None)
                    }
                    (false, _, _) => {
                        let (action, sampling) = drawn_tap(rect, draw, choose)?;
                        (
                            action,
                            sampling.map(|sampling| sampling.with_display_anchor(anchor)),
                        )
                    }
                }
            }
            _ => {
                return Err(ContainedTaskError::new(
                    ExecutionKernelCode::ContainedTaskPrimitiveUnsupported.code(),
                )
                .into());
            }
        };
        action.validate().map_err(|_| {
            ContainedTaskError::new(ExecutionKernelCode::ContainedTaskOperationInvalid.code())
        })?;
        match &action {
            InputAction::Tap { x, y } | InputAction::LongTap { x, y, .. } => {
                resolution.validate_point(*x, *y)?;
            }
            InputAction::Swipe { x1, y1, x2, y2, .. } => {
                resolution.validate_point(*x1, *y1)?;
                resolution.validate_point(*x2, *y2)?;
            }
            InputAction::SingleTouchDragWithVerticalBrakeV1 {
                x1,
                y1,
                x2,
                y2,
                x3,
                y3,
                ..
            } => {
                resolution.validate_point(*x1, *y1)?;
                resolution.validate_point(*x2, *y2)?;
                resolution.validate_point(*x3, *y3)?;
            }
            InputAction::SingleTouchPathDragV1 { points, .. } => {
                for point in points {
                    resolution.validate_point(point.x, point.y)?;
                }
            }
            _ => {
                return Err(ContainedTaskError::new(
                    ExecutionKernelCode::ContainedTaskPrimitiveUnsupported.code(),
                )
                .into());
            }
        }
        Ok((action, sampling))
    }

    /// Workflow #406 T3: whether the click names a member only a path drag takes.
    const fn has_path_drag_members(&self) -> bool {
        self.box_rect.is_some() || self.turns.is_some() || self.min_segment_px.is_some()
    }

    /// Workflow #406 T3 (plan Q17): a `single_touch_path_drag_v1` click's members, exactly
    /// `box_rect`, `turns`, `min_segment_px`, `duration_ms` and `corner_hold_ms`. Workflow #522
    /// S4d: never a `display_anchor`, which no record of a path drag could carry.
    fn path_drag(&self) -> Result<PathDragClick, ContainedTaskError> {
        if self.display_anchor.is_some()
            || self.x.is_some()
            || self.y.is_some()
            || self.width.is_some()
            || self.height.is_some()
            || self.target_id.is_some()
            || self.offset.is_some()
            || self.from_rect.is_some()
            || self.to_rect.is_some()
            || self.corner_rect.is_some()
            || self.horizontal_duration_ms.is_some()
            || self.brake_distance_px.is_some()
            || self.brake_duration_ms.is_some()
            || !self.extra.is_empty()
        {
            return Err(ContainedTaskError::new(
                ExecutionKernelCode::ContainedTaskOperationInvalid.code(),
            ));
        }
        Ok(PathDragClick {
            box_rect: required(self.box_rect)?,
            turns: required(self.turns)?,
            min_segment_px: required(self.min_segment_px)?,
            duration_ms: required(self.duration_ms)?,
            corner_hold_ms: required(self.corner_hold_ms)?,
        })
    }

    /// Workflow #390 lpbox (Alice 10-09: pack taps use click boxes): a `long_press` click with
    /// `width` and `height` holds a point of its box `x, y, width, height`; one without them
    /// holds the point `x, y`; one with only one of them is invalid.
    fn long_press_box(&self) -> Result<Option<ClickRect>, ContainedTaskError> {
        match (self.width, self.height) {
            (None, None) => Ok(None),
            (Some(width), Some(height)) => Ok(Some(ClickRect {
                x: required(self.x)?,
                y: required(self.y)?,
                width,
                height,
            })),
            _ => Err(ContainedTaskError::new(
                ExecutionKernelCode::ContainedTaskOperationInvalid.code(),
            )),
        }
    }
}

/// The box a `target`, `target_center` or `offset` click starts from: the matched template
/// rectangle, or (Workflow #396 REC-1) the declared cell holding a located text, else its
/// block. The flag tells a located text.
fn target_click_box(target: &TargetEvaluation) -> Result<(ClickRect, bool), ContainedTaskError> {
    if let Some(template) = target.template {
        return Ok((
            ClickRect {
                x: template.x,
                y: template.y,
                width: template.width,
                height: template.height,
            },
            false,
        ));
    }
    let rect = located_text_box(target).ok_or_else(|| {
        ContainedTaskError::new(ExecutionKernelCode::ContainedTaskGuardTargetInvalid.code())
    })?;
    Ok((
        ClickRect {
            x: rect.x,
            y: rect.y,
            width: rect.width,
            height: rect.height,
        },
        true,
    ))
}

/// Workflow #396 REC-1: the box of the text a locate OCR target found, where a `target` or
/// `offset` click that follows the text starts: the declared cell holding the found block, else
/// the block; `None` when the evaluation located no text. #463 RG-1: the one computation of that
/// box; `recognize` answers it as the target's `matched_rect` from here
/// ([`crate::target_evaluation_response`]), and the Lab's recording takes the box of a click that
/// follows a located-text mark from here.
pub fn located_text_box(target: &TargetEvaluation) -> Option<PackRect> {
    target
        .ocr
        .as_ref()
        .and_then(|ocr| ocr.located)
        .map(|located| located.cell_rect.unwrap_or(located.rect))
}

/// Workflow #396 REC-5: a click `offset` from a template that matched at a declared factor,
/// scaled by it: each of the four numbers `(v * factor + 500) div 1000` with the sign of `v`, a
/// width or height at least 1. A template without `scales`, or a located text, keeps the offset.
fn scaled_click_offset(
    offset: ClickRect,
    target: &TargetEvaluation,
) -> Result<ClickRect, ContainedTaskError> {
    let Some(factor) = target.template.and_then(|template| template.scale_milli) else {
        return Ok(offset);
    };
    let scale = |value: i32| {
        actingcommand_recognition::resample::scale_signed(value, factor).ok_or_else(|| {
            ContainedTaskError::new(ExecutionKernelCode::ContainedTaskOperationInvalid.code())
        })
    };
    Ok(ClickRect {
        x: scale(offset.x)?,
        y: scale(offset.y)?,
        width: scale(offset.width)?.max(1),
        height: scale(offset.height)?.max(1),
    })
}

fn target_kind_name(kind: TargetKind) -> &'static str {
    match kind {
        TargetKind::Template => "template",
        TargetKind::Color => "color",
        TargetKind::ClickOnly => "click_only",
        TargetKind::Ocr => "ocr",
        TargetKind::Nn => "nn",
        TargetKind::ColorDigest => "color_digest",
        TargetKind::ColorShare => "color_share",
        TargetKind::Composite => "composite",
        TargetKind::ValueTest => "value_test",
    }
}

/// A page set the recognition pack refuses. Workflow #396 REC-1: a page set whose text reads
/// exceed one consumer's budget is a refused declaration, pointing at the page that exceeds it.
fn page_set_refusal(
    error: &actingcommand_page_detector::PageDetectorError,
    bundle: &LoadedBundle,
) -> ContainedTaskError {
    match error.declaration_issue() {
        Some(issue) => {
            let mut refused = ContainedTaskError::with_detail(
                SharedCode::ResourceDeclarationInvalid.code(),
                error.to_string(),
            );
            let mut issue = issue.clone();
            if let Some(path) = bundle.pages_path() {
                issue.declaration_file = path.to_owned();
            }
            refused.declaration_issue = Some(Box::new(issue));
            refused
        }
        None => {
            ContainedTaskError::new(ExecutionKernelCode::ContainedTaskRecognitionInvalid.code())
        }
    }
}

fn contained_task_declaration_error(error: actingcommand_contract::LabError) -> ContainedTaskError {
    let mut failure = ContainedTaskError::with_detail(
        SharedCode::ResourceDeclarationInvalid.code(),
        error.to_string(),
    );
    if let Some(details) = error.details {
        match serde_json::from_value(details) {
            Ok(issue) => failure.declaration_issue = Some(Box::new(issue)),
            Err(error) => {
                return ContainedTaskError::with_detail(
                    ExecutionKernelCode::ResourceDeclarationDiagnosticInvalid.code(),
                    error.to_string(),
                );
            }
        }
    }
    // Workflow #411 B28: a member of the wrong shape names the shape it must have.
    failure.with_expected_shape()
}

/// Workflow #387 D1c-G: whether a recognition evaluation failed because the vision provider
/// failed or answered invalidly, the causes admission reports as
/// `contained_task_vision_provider_failed` (`contained_task_admission_error`). Workflow #469 D4b
/// (register §1.401): a page evaluation, a guard, a `when` and an expected identity all tell a
/// provider failure from a real evaluation error by this one reading of the error's cause.
fn failed_by_provider(error: &actingcommand_recognition_pack::RecognitionPackError) -> bool {
    matches!(
        error.code(),
        RecognitionPackErrorCode::VisionProviderFailure
            | RecognitionPackErrorCode::VisionProviderInvalidResponse
    )
}

/// Workflow #387 D1c-G: whether a page evaluation failed because the vision provider failed or
/// answered invalidly (`failed_by_provider`, of the failed target's cause).
fn page_failed_by_provider(error: &actingcommand_page_detector::PageDetectorError) -> bool {
    error
        .failed_target
        .as_ref()
        .is_some_and(|failed| failed_by_provider(&failed.cause))
}

/// Workflow #469 D4b (register §1.401; the owner's approval on board #469): the code a target
/// evaluation that failed ends with at a step's guard, an operation's `when` or an expected
/// identity: `contained_task_vision_provider_failed` when the vision provider failed or answered
/// invalidly, as a page evaluation's (Workflow #387 D1c-G), and otherwise `evaluation_code`, the
/// place's own code for a real evaluation error (`contained_task_guard_evaluation_failed` at the
/// guard, `contained_task_recognition_failed` at the `when` and the identity). The host's record
/// of the same failed guard or `when` evaluation takes its code from here too.
pub fn target_evaluation_failure_code(
    error: &actingcommand_recognition_pack::RecognitionPackError,
    evaluation_code: Code,
) -> Code {
    if failed_by_provider(error) {
        ExecutionKernelCode::ContainedTaskVisionProviderFailed.code()
    } else {
        evaluation_code
    }
}

/// Workflow #387 D1c-G: whether a page of a batch evaluation failed because the vision provider
/// failed (`page_failed_by_provider`).
fn pages_failed_by_provider(results: &PageBatchResult) -> bool {
    let outcomes = match results {
        Ok(outcomes) => outcomes.as_slice(),
        Err(error) if page_failed_by_provider(&error.cause) => return true,
        Err(error) => error.completed.as_slice(),
    };
    outcomes
        .iter()
        .any(|outcome| outcome.result.as_ref().is_err_and(page_failed_by_provider))
}

/// Since 0.12.186: whether a batch evaluation failed and every page of it that failed ran out of the
/// vision provider's time ([`ContainedTaskError::provider_timed_out`]); a page that failed for any
/// other cause fails so at any moment.
fn page_batch_timed_out(results: &PageBatchResult) -> bool {
    let timed_out = |error: &actingcommand_page_detector::PageDetectorError| {
        error
            .failed_target
            .as_ref()
            .is_some_and(|failed| failed.cause.provider_timed_out())
    };
    match results {
        Ok(outcomes) => {
            let mut failures = outcomes
                .iter()
                .filter_map(|outcome| outcome.result.as_ref().err())
                .peekable();
            failures.peek().is_some() && failures.all(timed_out)
        }
        Err(error) => timed_out(&error.cause),
    }
}

/// Workflow #387 D1c-G (Alice 10-14: a code's class follows its real cause): a run's page
/// evaluation that failed because the vision provider failed is the class-5
/// `contained_task_vision_provider_failed`; one that failed for any other cause stays the class-4
/// `contained_task_recognition_failed`.
fn page_evaluation_failure_code(provider_failed: bool) -> Code {
    if provider_failed {
        ExecutionKernelCode::ContainedTaskVisionProviderFailed.code()
    } else {
        SharedCode::ContainedTaskRecognitionFailed.code()
    }
}

/// Workflow #387 D1c-G: the code of a page evaluation batch that failed
/// (`page_evaluation_failure_code`), for the run and for the host's records of the same batch.
/// Workflow #522 S4b: `display_map_unresolved` for a batch whose every failed page could match
/// but depends on a target the scene's placed copy leaves unread (`page_batch_unresolved`).
pub fn page_batch_failure_code(results: &PageBatchResult) -> Code {
    if page_batch_unresolved(results).is_some() {
        return actingcommand_display_adapter::DisplayCode::MapUnresolved.code();
    }
    page_evaluation_failure_code(pages_failed_by_provider(results))
}

/// Workflow #522 S4b (`contracts/display-adapter.md` section 8, "A declared anchor"): the outcome
/// of the target the first failed page of `results` could match by but cannot be judged without,
/// one whose box, placed with the anchor its package declares, does not fit the scene
/// (`display_map_unresolved` with `outside_frame` and its `target_id`), when every page that
/// failed failed so ([`page_unresolved`]); `None` for a batch that did not fail, failed as a
/// batch, or has a page that failed for any other cause, which keeps its code as before.
fn page_batch_unresolved(results: &PageBatchResult) -> Option<Outcome> {
    let Ok(outcomes) = results else {
        return None;
    };
    let mut failures = outcomes
        .iter()
        .filter_map(|outcome| outcome.result.as_ref().err())
        .map(page_unresolved);
    let first = failures.next()??;
    failures.all(|failure| failure.is_some()).then_some(first)
}

/// Workflow #522 S4b: the outcome of the target a page that failed with `error` could match by
/// but cannot be judged without (`PageDetectorError::unplaced_target`, its refusal's outcome);
/// `None` for every other failure.
fn page_unresolved(error: &actingcommand_page_detector::PageDetectorError) -> Option<Outcome> {
    error.unplaced_target()?.cause.outcome().cloned()
}

/// Workflow #522 S4b: the failure, with `detail`, of a run's page recognition that failed: with
/// `unresolved`, the outcome of a target a page could match by but cannot be judged without
/// ([`page_batch_unresolved`], [`page_unresolved`]), `display_map_unresolved` with its values;
/// otherwise `code`, as before.
fn page_recognition_failure(
    unresolved: Option<Outcome>,
    code: Code,
    detail: String,
) -> ContainedTaskError {
    match unresolved {
        Some(values) => ContainedTaskError::with_detail(
            actingcommand_display_adapter::DisplayCode::MapUnresolved.code(),
            detail,
        )
        .with_values(values),
        None => ContainedTaskError::with_detail(code, detail),
    }
}

fn contained_task_admission_error(error: ExecutionBundleError) -> ContainedTaskError {
    if let ExecutionBundleError::Containment(ContainmentError::ResourceDeclaration {
        issue, ..
    }) = &error
    {
        let mut rejected = ContainedTaskError::with_detail(
            SharedCode::ResourceDeclarationInvalid.code(),
            error.to_string(),
        );
        rejected.declaration_issue = Some(Box::new(issue.clone()));
        // Workflow #411 B28: a member of the wrong shape names the shape it must have.
        return rejected.with_expected_shape();
    }
    // Workflow #411 A41: a refusal located in one file of the package keeps its code and carries
    // the file's path inside the package and the parser's position as values.
    if let ExecutionBundleError::Containment(ContainmentError::LocatedSourceTree {
        code,
        outcome,
    }) = &error
    {
        return ContainedTaskError::with_detail(*code, error.to_string())
            .with_values(outcome.clone());
    }
    let code = match &error {
        ExecutionBundleError::Containment(ContainmentError::SourceTree { code }) => *code,
        ExecutionBundleError::Containment(ContainmentError::RecognitionPack {
            code: RecognitionPackErrorCode::VisionProviderMissing,
            ..
        }) => ExecutionKernelCode::ContainedTaskVisionProviderMissing.code(),
        ExecutionBundleError::Containment(ContainmentError::RecognitionPack {
            code:
                RecognitionPackErrorCode::VisionProviderFailure
                | RecognitionPackErrorCode::VisionProviderInvalidResponse,
            ..
        }) => ExecutionKernelCode::ContainedTaskVisionProviderFailed.code(),
        _ => ExecutionKernelCode::ContainedTaskAdmissionFailed.code(),
    };
    ContainedTaskError::with_detail(code, error.to_string())
}

fn required<T: Copy>(value: Option<T>) -> Result<T, ContainedTaskError> {
    value.ok_or_else(|| {
        ContainedTaskError::new(ExecutionKernelCode::ContainedTaskOperationInvalid.code())
    })
}

/// Workflow #406 T12: how one step draws the points of its boxes: the step's action seed (none:
/// each box's centre) and the touch keys in effect (none: `xorshift64_uniform_rect_v1`, as a
/// runtime without the touch configuration drew before, plan Q14).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct PointDraw {
    action_seed: Option<u64>,
    touch: Option<TouchSampling>,
}

impl PointDraw {
    /// The draw of a runtime without the touch configuration: uniform with `action_seed`.
    const fn uniform(action_seed: Option<u64>) -> Self {
        Self {
            action_seed,
            touch: None,
        }
    }

    /// The same draw from another seed (a scan's drag mixes its index into the step's seed).
    const fn with_seed(self, action_seed: Option<u64>) -> Self {
        Self {
            action_seed,
            touch: self.touch,
        }
    }
}

/// Workflow #406 T12: the index of the candidate a runtime's landing history chooses.
type TouchChoiceResult<E> = Result<usize, ContainedTaskRunError<E>>;

/// Workflow #406 T12: the runtime's choice among a single-region press's candidates
/// ([`ContainedTaskRuntime::choose_touch_candidate`]), as a draw asks for it.
type TouchChoice<'a, E> =
    dyn FnMut(&InputSamplingRegion, &[(i32, i32)]) -> TouchChoiceResult<E> + 'a;

/// Workflow #406 T12: the point a single-region press lands on and its sampling evidence.
type DrawnPress<E> = Result<((i32, i32), Option<InputSamplingEvidence>), ContainedTaskRunError<E>>;

/// Workflow #406 T12: `runtime`'s landing history as the chooser of a press's candidate.
fn runtime_touch_choice<R: ContainedTaskRuntime>(
    runtime: &mut R,
) -> impl FnMut(&InputSamplingRegion, &[(i32, i32)]) -> TouchChoiceResult<R::Error> + '_ {
    move |region: &InputSamplingRegion, candidates: &[(i32, i32)]| {
        runtime
            .choose_touch_candidate(region, candidates)
            .map_err(ContainedTaskRunError::operation::<R>)
    }
}

/// Workflow #406 T12: the draw of a step's box points: the step's action seed
/// ([`ContainedTaskRuntime::action_seed`]) and the touch keys in effect for the step
/// ([`ContainedTaskRuntime::touch_sampling`]).
fn step_point_draw<R: ContainedTaskRuntime>(
    runtime: &mut R,
    step_index: u32,
    operation_label: &str,
) -> Result<PointDraw, ContainedTaskRunError<R::Error>> {
    let action_seed = runtime
        .action_seed(step_index, operation_label)
        .map_err(ContainedTaskRunError::operation::<R>)?;
    let touch = runtime
        .touch_sampling()
        .map_err(ContainedTaskRunError::operation::<R>)?;
    Ok(PointDraw { action_seed, touch })
}

/// The draw of one start of a step (`contracts/resource-declarations.md`, "One seed per step"):
/// its first draw asks the runtime for the step's action seed and touch keys
/// ([`step_point_draw`]); a draw made again in the same start, after the observation before its
/// input ran past its sampling deadline, takes that draw again and asks for nothing. That first
/// draw was never sent. A package's retry and a page graph's new attempt record a new start, with
/// a new holder, and ask again.
#[derive(Debug, Default)]
struct StepDraw(Option<PointDraw>);

impl StepDraw {
    /// The draw of this start of the step, asked of the runtime the first time only.
    fn draw<R: ContainedTaskRuntime>(
        &mut self,
        runtime: &mut R,
        step_index: u32,
        operation_label: &str,
    ) -> Result<PointDraw, ContainedTaskRunError<R::Error>> {
        if let Some(draw) = self.0 {
            return Ok(draw);
        }
        let draw = step_point_draw(runtime, step_index, operation_label)?;
        self.0 = Some(draw);
        Ok(draw)
    }
}

/// Workflow #406 T12 (`center_hotspot_least_recent_v1`; Alice 2026-10-14: 「我们选择距离上一次
/// 被选择的点击点最久的一个就行」): which of a press's `candidates` lands, given when each point
/// of the box was last used (`last_use`, `None` for a point the box's landing history does not
/// hold): the first candidate whose point is unused, else the one whose point's last use is
/// oldest, ties to the lowest index. A runtime keeping a landing history chooses by this rule.
pub fn least_recent_candidate(
    candidates: &[(i32, i32)],
    last_use: impl Fn((i32, i32)) -> Option<u64>,
) -> usize {
    let mut oldest: Option<(usize, u64)> = None;
    for (index, &point) in candidates.iter().enumerate() {
        let Some(used) = last_use(point) else {
            return index;
        };
        match oldest {
            Some((_, seen)) if seen <= used => {}
            _ => oldest = Some((index, used)),
        }
    }
    oldest.map_or(0, |(index, _)| index)
}

fn sampling_invalid() -> ContainedTaskError {
    ContainedTaskError::new(ExecutionKernelCode::ContainedTaskSamplingInvalid.code())
}

/// Workflow #406 T12 ("The draw", `contracts/resource-declarations.md`, "Touch sampling"): the
/// point a single-region press lands on in `rect`, and its sampling evidence. Without a seed the
/// box's centre, without evidence. Without touch keys (plan Q14) one uniform point
/// (`xorshift64_uniform_rect_v1`). With `candidate_count` 1, one centre-hotspot point
/// (`center_hotspot_normal_v1`). Otherwise `candidate_count` centre-hotspot points in draw
/// order, of which `choose` (the runtime's landing history) takes one
/// (`center_hotspot_least_recent_v1`); a box whose candidates are one point presses it.
fn drawn_press<E>(
    rect: ClickRect,
    draw: PointDraw,
    choose: &mut TouchChoice<'_, E>,
) -> DrawnPress<E> {
    let Some(action_seed) = draw.action_seed else {
        return Ok(((rect.x + rect.width / 2, rect.y + rect.height / 2), None));
    };
    let mut state = normalized_xorshift64_state(action_seed);
    let Some(touch) = draw.touch else {
        let point = rect.sample(&mut state)?;
        let sampling = InputSamplingEvidence::new(action_seed, vec![rect.sampling_region()?])
            .map_err(|_| sampling_invalid())?;
        return Ok((point, Some(sampling)));
    };
    if touch.candidate_count <= 1 {
        let point = rect.hotspot_point(&mut state, touch)?;
        let sampling = InputSamplingEvidence::center_hotspot(
            action_seed,
            vec![rect.sampling_region()?],
            touch.sigma_ratio_milli,
            touch.max_redraws,
        )
        .map_err(|_| sampling_invalid())?;
        return Ok((point, Some(sampling)));
    }
    let candidates = (0..touch.candidate_count)
        .map(|_| rect.hotspot_point(&mut state, touch))
        .collect::<Result<Vec<_>, ContainedTaskError>>()?;
    let region = rect.sampling_region()?;
    let chosen = choose(&region, candidates.as_slice())?;
    let point = candidates
        .get(chosen)
        .copied()
        .ok_or_else(sampling_invalid)?;
    let sampling = InputSamplingEvidence::center_hotspot_least_recent(
        action_seed,
        region,
        touch.sigma_ratio_milli,
        touch.max_redraws,
        touch.candidate_count,
        u32::try_from(chosen).map_err(|_| sampling_invalid())?,
    )
    .map_err(|_| sampling_invalid())?;
    Ok((point, Some(sampling)))
}

/// Workflow #522 S4d (`contracts/display-adapter.md` section 10, "An operation's own anchor"): the
/// one-pixel box at `(x, y)`, which a point or a long press without a box whose click declares its
/// own anchor is drawn in, as S4c draws an anchored `target_center` tap, so that its sampling region
/// carries the anchor; every draw in it gives the point itself.
const fn one_pixel_box(x: i32, y: i32) -> ClickRect {
    ClickRect {
        x,
        y,
        width: 1,
        height: 1,
    }
}

/// A tap at the point [`drawn_press`] draws in `rect`.
fn drawn_tap<E>(
    rect: ClickRect,
    draw: PointDraw,
    choose: &mut TouchChoice<'_, E>,
) -> Result<(InputAction, Option<InputSamplingEvidence>), ContainedTaskRunError<E>> {
    let ((x, y), sampling) = drawn_press(rect, draw, choose)?;
    Ok((InputAction::Tap { x, y }, sampling))
}

/// Tests only: the tap of a runtime without the touch configuration (plan Q14), uniform with
/// `action_seed` and its box's centre without one.
#[cfg(test)]
fn sampled_tap(
    rect: ClickRect,
    action_seed: Option<u64>,
) -> Result<(InputAction, Option<InputSamplingEvidence>), ContainedTaskError> {
    drawn_tap::<std::convert::Infallible>(
        rect,
        PointDraw::uniform(action_seed),
        &mut no_touch_choice,
    )
    .map_err(uniform_draw_error)
}

/// The chooser of a draw that asks no runtime: a uniform draw asks none, and (Workflow #406 T4)
/// neither does the Lab's draw, which has no landing history.
fn no_touch_choice(
    _region: &InputSamplingRegion,
    _candidates: &[(i32, i32)],
) -> Result<usize, ContainedTaskRunError<std::convert::Infallible>> {
    Ok(0)
}

/// The failure of a draw that asks no runtime.
fn uniform_draw_error(
    error: ContainedTaskRunError<std::convert::Infallible>,
) -> ContainedTaskError {
    match error {
        ContainedTaskRunError::Task(error) => error,
        ContainedTaskRunError::Boundary(never)
        | ContainedTaskRunError::NonfatalOperation(never) => match never {},
    }
}

/// Workflow #406 T4 (plan Q20; `contracts/resource-declarations.md`, "The Lab's draw"): the
/// point the Lab presses in the box `(x, y, width, height)` and its sampling evidence, drawn
/// from `action_seed` as a run draws a single-region press without a landing history: one
/// centre-hotspot point with the touch keys `touch` (`center_hotspot_normal_v1`, whatever their
/// `candidate_count`), one uniform point without them (`xorshift64_uniform_rect_v1`, plan Q14).
pub(crate) fn lab_box_point(
    (x, y, width, height): (i32, i32, i32, i32),
    action_seed: u64,
    touch: Option<TouchSampling>,
) -> Result<((i32, i32), InputSamplingEvidence), ContainedTaskError> {
    let draw = PointDraw {
        action_seed: Some(action_seed),
        touch: touch.map(|touch| TouchSampling {
            candidate_count: 1,
            ..touch
        }),
    };
    let rect = ClickRect {
        x,
        y,
        width,
        height,
    };
    let (point, sampling) =
        drawn_press::<std::convert::Infallible>(rect, draw, &mut no_touch_choice)
            .map_err(uniform_draw_error)?;
    Ok((point, sampling.ok_or_else(sampling_invalid)?))
}

/// The two points of a Lab drag and their sampling evidence.
pub(crate) type LabDragPoints = ((i32, i32), (i32, i32), InputSamplingEvidence);

/// Workflow #406 T4: the two points the Lab drags between in the boxes `from` and `to` and their
/// sampling evidence, drawn from `action_seed` as a run draws a drag's two regions: one
/// centre-hotspot point each with `touch` (`center_hotspot_normal_v1`), one uniform point each
/// without it.
pub(crate) fn lab_drag_points(
    from: (i32, i32, i32, i32),
    to: (i32, i32, i32, i32),
    action_seed: u64,
    touch: Option<TouchSampling>,
) -> Result<LabDragPoints, ContainedTaskError> {
    let rect = |(x, y, width, height): (i32, i32, i32, i32)| ClickRect {
        x,
        y,
        width,
        height,
    };
    let draw = PointDraw {
        action_seed: Some(action_seed),
        touch,
    };
    let (start, end, sampling) = drawn_regions(rect(from), rect(to), draw)?;
    Ok((start, end, sampling.ok_or_else(sampling_invalid)?))
}

/// Workflow #390 lpbox: a long press held at a point of `rect` for `duration_ms`, drawn as a
/// `rect` tap's point is (one sampling region, [`drawn_press`]); without a seed, the
/// rectangle's centre.
fn drawn_long_tap<E>(
    rect: ClickRect,
    duration_ms: u64,
    draw: PointDraw,
    choose: &mut TouchChoice<'_, E>,
) -> Result<(InputAction, Option<InputSamplingEvidence>), ContainedTaskRunError<E>> {
    let ((x, y), sampling) = drawn_press(rect, draw, choose)?;
    Ok((InputAction::LongTap { x, y, duration_ms }, sampling))
}

/// A drag's two drawn points and their sampling evidence.
type DrawnRegions = ((i32, i32), (i32, i32), Option<InputSamplingEvidence>);

/// Workflow #406 T12 (plan Q15): the points of a drag's two regions `from` and `to`, in that
/// order, and their sampling evidence. Without a seed their centres, without evidence; without
/// touch keys (plan Q14) one uniform point each (`xorshift64_uniform_rect_v1`); otherwise one
/// centre-hotspot point each from the same state (`center_hotspot_normal_v1`): a drag has no
/// least-recent choice.
fn drawn_regions(
    from: ClickRect,
    to: ClickRect,
    draw: PointDraw,
) -> Result<DrawnRegions, ContainedTaskError> {
    let Some(action_seed) = draw.action_seed else {
        return Ok((
            (from.x + from.width / 2, from.y + from.height / 2),
            (to.x + to.width / 2, to.y + to.height / 2),
            None,
        ));
    };
    let mut state = normalized_xorshift64_state(action_seed);
    let (start, end) = match draw.touch {
        None => (from.sample(&mut state)?, to.sample(&mut state)?),
        Some(touch) => (
            from.hotspot_point(&mut state, touch)?,
            to.hotspot_point(&mut state, touch)?,
        ),
    };
    let regions = vec![from.sampling_region()?, to.sampling_region()?];
    let sampling = match draw.touch {
        None => InputSamplingEvidence::new(action_seed, regions),
        Some(touch) => InputSamplingEvidence::center_hotspot(
            action_seed,
            regions,
            touch.sigma_ratio_milli,
            touch.max_redraws,
        ),
    }
    .map_err(|_| sampling_invalid())?;
    Ok((start, end, Some(sampling)))
}

fn sampled_swipe(
    from: ClickRect,
    to: ClickRect,
    duration_ms: u64,
    draw: PointDraw,
) -> Result<(InputAction, Option<InputSamplingEvidence>), ContainedTaskError> {
    let ((x1, y1), (x2, y2), sampling) = drawn_regions(from, to, draw)?;
    Ok((
        InputAction::Swipe {
            x1,
            y1,
            x2,
            y2,
            duration_ms,
        },
        sampling,
    ))
}

fn sampled_segmented_swipe(
    from: ClickRect,
    corner: ClickRect,
    horizontal_duration_ms: u64,
    corner_hold_ms: u64,
    brake_distance_px: i32,
    brake_duration_ms: u64,
    draw: PointDraw,
) -> Result<(InputAction, Option<InputSamplingEvidence>), ContainedTaskError> {
    let ((x1, y1), (x2, y2), sampling) = drawn_regions(from, corner, draw)?;
    let y3 = y2.checked_sub(brake_distance_px).ok_or_else(|| {
        ContainedTaskError::new(ExecutionKernelCode::ContainedTaskOperationInvalid.code())
    })?;
    Ok((
        InputAction::SingleTouchDragWithVerticalBrakeV1 {
            x1,
            y1,
            x2,
            y2,
            x3: x2,
            y3,
            horizontal_duration_ms,
            corner_hold_ms,
            brake_distance_px,
            brake_duration_ms,
            slope_in: SEGMENTED_SWIPE_SLOPE_IN,
            slope_out: SEGMENTED_SWIPE_SLOPE_OUT,
        },
        sampling,
    ))
}

/// Workflow #308 SEL-L3b (register §1.58): a drag between random points of `from` and `to` that
/// holds still `pause_ms` at its end and then, with a brake, moves by `brake` (its displacement
/// and duration) before the release: `single_touch_drag_with_pause_and_brake_v1`. The press and
/// the drag's end are sampled as a swipe's are, with the same two sampling regions
/// ([`drawn_regions`]); the brake's end follows from the drag's end. Without a seed both points
/// are their rectangles' centres.
fn sampled_drag_with_pause_and_brake(
    (from, to, drag_duration_ms): (ClickRect, ClickRect, u64),
    pause_ms: u64,
    brake: Option<((i32, i32), u64)>,
    draw: PointDraw,
) -> Result<(InputAction, Option<InputSamplingEvidence>), ContainedTaskError> {
    let ((x1, y1), (x2, y2), sampling) = drawn_regions(from, to, draw)?;
    let ((x3, y3), brake_duration_ms) = match brake {
        Some(((dx, dy), duration_ms)) => (
            (
                x2.checked_add(dx).ok_or_else(|| {
                    ContainedTaskError::new(
                        ExecutionKernelCode::ContainedTaskOperationInvalid.code(),
                    )
                })?,
                y2.checked_add(dy).ok_or_else(|| {
                    ContainedTaskError::new(
                        ExecutionKernelCode::ContainedTaskOperationInvalid.code(),
                    )
                })?,
            ),
            duration_ms,
        ),
        None => ((x2, y2), 0),
    };
    Ok((
        InputAction::SingleTouchDragWithPauseAndBrakeV1 {
            x1,
            y1,
            x2,
            y2,
            drag_duration_ms,
            pause_ms,
            x3,
            y3,
            brake_duration_ms,
        },
        sampling,
    ))
}

/// Workflow #406 T3 (plan Q17): the most turns a path drag takes, so that its points
/// (`turns + 2`) stay within the contract's `MAX_PATH_DRAG_POINTS`.
pub(crate) const MAX_PATH_DRAG_TURNS: u64 = actingcommand_contract::MAX_PATH_DRAG_POINTS as u64 - 2;

/// Workflow #406 T3 (plan Q17; `contracts/resource-declarations.md`, "The path drag"): whether
/// a path drag's numbers keep their bounds: a box of positive width and height, `turns`
/// 1..=30, `min_segment_px` 1..=⌊(max(width, height) − 1) / 2⌋, `duration_ms`
/// `turns + 1 ..= (turns + 1) × 60 000` and `corner_hold_ms` 0..=60 000. Where the box lies is the
/// caller's check. Workflow #406 T4: public, so the Lab's readers check a path drag as the
/// kernel does.
pub fn path_drag_bounds_hold(
    (width, height): (i32, i32),
    turns: u64,
    min_segment_px: u64,
    duration_ms: u64,
    corner_hold_ms: u64,
) -> bool {
    let Ok(longest) = u64::try_from(width.max(height)) else {
        return false;
    };
    let segments = turns.saturating_add(1);
    width >= 1
        && height >= 1
        && (1..=MAX_PATH_DRAG_TURNS).contains(&turns)
        && (1..=longest.saturating_sub(1) / 2).contains(&min_segment_px)
        && (segments..=segments.saturating_mul(actingcommand_contract::MAX_INPUT_DURATION_MS))
            .contains(&duration_ms)
        && corner_hold_ms <= actingcommand_contract::MAX_INPUT_DURATION_MS
}

/// Workflow #406 T3 (Alice 2026-10-13: 「…同时支持在特定方框里在一个拖动下拐很多弯的拖动方法」, the
/// path generated by the kernel): a `single_touch_path_drag_v1` click as declared.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct PathDragClick {
    box_rect: ClickRect,
    turns: u64,
    min_segment_px: u64,
    duration_ms: u64,
    corner_hold_ms: u64,
}

impl PathDragClick {
    /// The bounds of [`path_drag_bounds_hold`], with the box inside the task's resolution; any
    /// other click is `contained_task_operation_invalid` (plan Q17).
    fn validate(&self, resolution: &Resolution) -> Result<(), ContainedTaskError> {
        if self.box_rect.validate(resolution).is_err()
            || !path_drag_bounds_hold(
                (self.box_rect.width, self.box_rect.height),
                self.turns,
                self.min_segment_px,
                self.duration_ms,
                self.corner_hold_ms,
            )
        {
            return Err(ContainedTaskError::new(
                ExecutionKernelCode::ContainedTaskOperationInvalid.code(),
            ));
        }
        Ok(())
    }

    /// Workflow #406 T3 (`contracts/resource-declarations.md`, "The path drag"; the steps a
    /// replay from the seed repeats): the drag's `turns + 2` points and its segment durations.
    /// The state is `xorshift64_uniform_rect_v1`'s from the step's action seed (seed 0's without
    /// one). The first point is one draw in the box: a centre-hotspot point
    /// ([`ClickRect::hotspot_point`]) with the touch keys, a uniform one ([`ClickRect::sample`])
    /// without them. Each next point is the first of up to `max_redraws + 1` such draws (one
    /// without the touch keys) whose Euclidean distance from the previous point is at least
    /// `min_segment_px`, else the box's corner farthest from the previous point (the first in
    /// the order top left, top right, bottom left, bottom right among equals). The durations
    /// follow [`path_segment_durations`]. The drag carries no sampling evidence (plan Q19): its
    /// action holds every point.
    fn generate(&self, draw: PointDraw) -> Result<InputAction, ContainedTaskError> {
        let rect = self.box_rect;
        let mut state = normalized_xorshift64_state(draw.action_seed.unwrap_or(0));
        let draw_point = |state: &mut u64| match draw.touch {
            Some(touch) => rect.hotspot_point(state, touch),
            None => rect.sample(state),
        };
        let attempts = draw
            .touch
            .map_or(1, |touch| u64::from(touch.max_redraws) + 1);
        let min_squared = i128::from(self.min_segment_px) * i128::from(self.min_segment_px);
        let mut previous = draw_point(&mut state)?;
        let mut points = vec![previous];
        for _ in 0..=self.turns {
            // The farthest corner stands unless a draw is spaced.
            let mut next = rect.farthest_corner(previous);
            for _ in 0..attempts {
                let candidate = draw_point(&mut state)?;
                if squared_distance(previous, candidate) >= min_squared {
                    next = candidate;
                    break;
                }
            }
            previous = next;
            points.push(previous);
        }
        let segment_duration_ms = path_segment_durations(self.duration_ms, &points)?;
        Ok(InputAction::SingleTouchPathDragV1 {
            box_x: rect.x,
            box_y: rect.y,
            box_width: rect.width,
            box_height: rect.height,
            points: points
                .into_iter()
                .map(|(x, y)| actingcommand_contract::InputPathPoint { x, y })
                .collect(),
            segment_duration_ms,
            corner_hold_ms: self.corner_hold_ms,
        })
    }
}

/// The squared Euclidean distance of two pixels.
fn squared_distance(from: (i32, i32), to: (i32, i32)) -> i128 {
    let dx = i128::from(to.0) - i128::from(from.0);
    let dy = i128::from(to.1) - i128::from(from.1);
    dx * dx + dy * dy
}

/// Workflow #406 T3: `duration_ms` split over the segments between `points` in proportion to
/// their lengths in whole pixels (the integer square root of the squared Euclidean length). In
/// order, each segment but the last takes `⌊duration_ms · length / total length⌋`, held within
/// 1..=60 000 ms and within what leaves every later segment 1..=60 000 ms; the last takes the
/// remainder. The durations sum to `duration_ms`.
fn path_segment_durations(
    duration_ms: u64,
    points: &[(i32, i32)],
) -> Result<Vec<u64>, ContainedTaskError> {
    let lengths = points
        .windows(2)
        .map(|segment| {
            u64::try_from(squared_distance(segment[0], segment[1]))
                .map(u64::isqrt)
                .map_err(|_| sampling_invalid())
        })
        .collect::<Result<Vec<_>, _>>()?;
    let total = lengths
        .iter()
        .map(|length| u128::from(*length))
        .sum::<u128>();
    let segments = u64::try_from(lengths.len()).map_err(|_| sampling_invalid())?;
    if total == 0 || segments == 0 {
        return Err(sampling_invalid());
    }
    let mut remaining = duration_ms;
    let mut durations = Vec::with_capacity(lengths.len());
    for (index, length) in (0_u64..).zip(&lengths) {
        let later = segments - index - 1;
        if later == 0 {
            durations.push(remaining);
            break;
        }
        let share = u128::from(duration_ms) * u128::from(*length) / total;
        let share = u64::try_from(share).unwrap_or(u64::MAX);
        let low = remaining
            .saturating_sub(later.saturating_mul(actingcommand_contract::MAX_INPUT_DURATION_MS))
            .max(1);
        let high = remaining
            .saturating_sub(later)
            .min(actingcommand_contract::MAX_INPUT_DURATION_MS);
        let duration = share.max(low).min(high);
        durations.push(duration);
        remaining = remaining.saturating_sub(duration);
    }
    Ok(durations)
}

fn normalized_xorshift64_state(seed: u64) -> u64 {
    if seed == 0 {
        0x9e37_79b9_7f4a_7c15
    } else {
        seed
    }
}

fn next_xorshift64(state: &mut u64) -> u64 {
    let mut value = *state;
    value ^= value << 13;
    value ^= value >> 7;
    value ^= value << 17;
    *state = value;
    value
}

/// Workflow #406 T12 ("The draw"; the `_v1` of `center_hotspot_*_v1` means exactly these steps,
/// so a replay from the seed repeats them): about N(0, 1) × 1000, within ±6000. The sum `s` of
/// twelve 24-bit uniforms (`next_xorshift64(state) >> 40`), then
/// `((2·s − 12·(2^24 − 1)) · 1000) / (2·2^24)` in `i128`, the division truncating toward zero.
fn gaussian_milli(state: &mut u64) -> i128 {
    const UNIFORM_SPAN: i128 = 1 << 24;
    let sum = (0..12)
        .map(|_| i128::from(next_xorshift64(state) >> 40))
        .sum::<i128>();
    ((2 * sum - 12 * (UNIFORM_SPAN - 1)) * 1000) / (2 * UNIFORM_SPAN)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
struct ClickRect {
    x: i32,
    y: i32,
    width: i32,
    height: i32,
}

impl ClickRect {
    fn validate_shape(&self) -> Result<(), ContainedTaskError> {
        if self.width <= 0 || self.height <= 0 {
            Err(ContainedTaskError::new(
                ExecutionKernelCode::ContainedTaskOperationInvalid.code(),
            ))
        } else {
            Ok(())
        }
    }

    fn validate(&self, resolution: &Resolution) -> Result<(), ContainedTaskError> {
        self.validate_shape()?;
        let end_x = self.x.checked_add(self.width - 1).ok_or_else(|| {
            ContainedTaskError::new(ExecutionKernelCode::ContainedTaskOperationInvalid.code())
        })?;
        let end_y = self.y.checked_add(self.height - 1).ok_or_else(|| {
            ContainedTaskError::new(ExecutionKernelCode::ContainedTaskOperationInvalid.code())
        })?;
        resolution.validate_point(self.x, self.y)?;
        resolution.validate_point(end_x, end_y)
    }

    fn sampling_region(&self) -> Result<InputSamplingRegion, ContainedTaskError> {
        InputSamplingRegion::new(self.x, self.y, self.width, self.height).map_err(|_| {
            ContainedTaskError::new(ExecutionKernelCode::ContainedTaskSamplingInvalid.code())
        })
    }

    fn sample(&self, state: &mut u64) -> Result<(i32, i32), ContainedTaskError> {
        self.validate_shape()?;
        let x_offset = next_xorshift64(state) % self.width as u64;
        let y_offset = next_xorshift64(state) % self.height as u64;
        let x = i64::from(self.x) + x_offset as i64;
        let y = i64::from(self.y) + y_offset as i64;
        Ok((
            i32::try_from(x).map_err(|_| {
                ContainedTaskError::new(ExecutionKernelCode::ContainedTaskSamplingInvalid.code())
            })?,
            i32::try_from(y).map_err(|_| {
                ContainedTaskError::new(ExecutionKernelCode::ContainedTaskSamplingInvalid.code())
            })?,
        ))
    }

    /// Workflow #406 T12 ("The draw", `hotspot_point`; Alice 2026-10-13: 「默认都是中心热点」):
    /// one centre-hotspot point of the box. Its centre is `(x + width / 2, y + height / 2)`,
    /// today's unseeded press. At most `max_redraws + 1` times: two [`gaussian_milli`] draws
    /// `zx`, `zy` give `px = cx + zx · sigma_ratio_milli · width / 1 000 000` and
    /// `py = cy + zy · sigma_ratio_milli · height / 1 000 000` (in `i128`, truncating toward
    /// zero), returned once it lies in the box (`x ≤ px < x + width`, `y ≤ py < y + height`).
    /// After the last attempt, the centre.
    fn hotspot_point(
        &self,
        state: &mut u64,
        touch: TouchSampling,
    ) -> Result<(i32, i32), ContainedTaskError> {
        self.validate_shape()?;
        let (x, y) = (i128::from(self.x), i128::from(self.y));
        let (width, height) = (i128::from(self.width), i128::from(self.height));
        let (cx, cy) = (x + width / 2, y + height / 2);
        let sigma = i128::from(touch.sigma_ratio_milli);
        let mut point = (cx, cy);
        for _ in 0..=touch.max_redraws {
            let zx = gaussian_milli(state);
            let zy = gaussian_milli(state);
            let px = cx + zx * sigma * width / 1_000_000;
            let py = cy + zy * sigma * height / 1_000_000;
            if (x..x + width).contains(&px) && (y..y + height).contains(&py) {
                point = (px, py);
                break;
            }
        }
        Ok((
            i32::try_from(point.0).map_err(|_| sampling_invalid())?,
            i32::try_from(point.1).map_err(|_| sampling_invalid())?,
        ))
    }

    /// Workflow #406 T3 (plan Q17): the box's corner pixel farthest from `from`, the first in
    /// the order top left, top right, bottom left, bottom right among equally far ones. Its
    /// distance is at least ⌊(max(width, height) − 1) / 2⌋, a path drag's bound on
    /// `min_segment_px`, so it always keeps the shortest segment.
    fn farthest_corner(&self, from: (i32, i32)) -> (i32, i32) {
        let right = self.x.saturating_add(self.width - 1);
        let bottom = self.y.saturating_add(self.height - 1);
        let mut farthest = (self.x, self.y);
        for corner in [(right, self.y), (self.x, bottom), (right, bottom)] {
            if squared_distance(from, corner) > squared_distance(from, farthest) {
                farthest = corner;
            }
        }
        farthest
    }
}

/// Workflow #392 DA-5ab: the frame gate takes a frame's pixels ([`display_gate`]), so only the
/// tests build a scene from a whole frame.
#[cfg(test)]
fn scene_from_frame(frame: &Frame) -> Result<Scene, ContainedTaskError> {
    scene_from_pixels(frame.width, frame.height, &frame.pixels, frame.pixel_format)
}

/// Workflow #392 DA-2a: the scene of `width` x `height` pixels of `format`, a delivered frame's
/// or a scale frame's.
fn scene_from_pixels(
    width: u32,
    height: u32,
    pixels: &[u8],
    format: PixelFormat,
) -> Result<Scene, ContainedTaskError> {
    let format = match format {
        PixelFormat::Rgb8 => ScenePixelFormat::Rgb8,
        PixelFormat::Rgba8 => ScenePixelFormat::Rgba8,
    };
    Scene::from_pixels(width, height, pixels, format)
        .map_err(|_| ContainedTaskError::new(ExecutionKernelCode::ContainedTaskFrameInvalid.code()))
}

#[cfg(test)]
mod post_admission_ocr_tests {
    use super::*;
    use actingcommand_recognition_pack::{
        FsAssetResolver, NnProviderRequest, NnProviderResult, OcrExecutionProviderKind,
        OcrProviderObservation, OcrProviderRequest, OcrProviderResult, OcrProviderTextBlock,
        PackRect, RecognitionPack, VisionProviderError,
    };
    use serde_json::{Value, json};
    use std::collections::VecDeque;
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicU32, Ordering};
    use std::sync::{Arc, Mutex};

    #[derive(Debug)]
    struct EvidenceProvider {
        observations: Mutex<VecDeque<OcrProviderObservation>>,
        requests: Mutex<Vec<PackRect>>,
        calls: AtomicU32,
    }

    impl VisionProvider for EvidenceProvider {
        fn require_ocr_model(
            &self,
            model_ref: &str,
            model_sha256: &str,
        ) -> Result<(), VisionProviderError> {
            assert_eq!(model_ref, "PP-OCRv6_medium");
            assert_eq!(model_sha256, "a".repeat(64));
            Ok(())
        }

        fn require_nn_model(
            &self,
            _model_ref: &str,
            _model_sha256: &str,
        ) -> Result<(), VisionProviderError> {
            unreachable!("fixture exposes OCR only")
        }

        fn read_text(
            &self,
            _request: OcrProviderRequest<'_>,
        ) -> Result<OcrProviderResult, VisionProviderError> {
            unreachable!("post-admission path must request execution evidence")
        }

        fn read_text_with_execution_evidence(
            &self,
            request: OcrProviderRequest<'_>,
        ) -> Result<OcrProviderObservation, VisionProviderError> {
            self.calls.fetch_add(1, Ordering::SeqCst);
            self.requests
                .lock()
                .expect("fixture request lock")
                .push(request.region);
            let mut observation = self
                .observations
                .lock()
                .expect("fixture provider lock")
                .pop_front()
                .ok_or_else(|| {
                    VisionProviderError::new(
                        actingcommand_recognition_pack::VisionProviderErrorCode::Internal,
                        "fixture observation missing",
                    )
                })?;
            for block in &mut observation.result.blocks {
                block.rect = request.region;
            }
            Ok(observation)
        }

        fn classify(
            &self,
            _request: NnProviderRequest<'_>,
        ) -> Result<NnProviderResult, VisionProviderError> {
            unreachable!("fixture exposes OCR only")
        }
    }

    fn execution(invocation_id: &str) -> OcrProviderExecutionEvidence {
        OcrProviderExecutionEvidence {
            invocation_id: invocation_id.to_string(),
            session_id: "session-1".to_string(),
            session_generation: 1,
            requested_provider: OcrExecutionProviderKind::Cpu,
            resolved_provider: OcrExecutionProviderKind::Cpu,
            requested_cuda_ordinal: None,
            requested_cuda_identity: None,
            resolved_cuda_ordinal: None,
            resolved_cuda_identity: None,
            provider_implementation: "fixture-ocr".to_string(),
            provider_binary_sha256: "b".repeat(64),
            runtime_version: "fixture-runtime".to_string(),
            model_ref: "PP-OCRv6_medium".to_string(),
            model_sha256: "a".repeat(64),
            cpu_ep_registered: true,
            cpu_fallback_disabled: false,
            fallback_forbidden: true,
            fallback_observed: None,
            complete: true,
        }
    }

    fn provider_observation(invocation_id: &str, values: &[String]) -> OcrProviderObservation {
        OcrProviderObservation {
            result: OcrProviderResult {
                ppocr_diagnostics: Vec::new(),
                text: values.join("\n"),
                blocks: values
                    .iter()
                    .map(|value| OcrProviderTextBlock {
                        text: value.clone(),
                        rect: PackRect {
                            x: 0,
                            y: 0,
                            width: 1,
                            height: 1,
                        },
                        confidence: Some(0.9),
                    })
                    .collect(),
                confidence: Some(0.9),
                detection: None,
            },
            execution: Some(execution(invocation_id)),
        }
    }

    fn evaluator(provider: Arc<EvidenceProvider>) -> RecognitionEvaluator {
        let pack: RecognitionPack = serde_json::from_value(serde_json::json!({
            "schema_version": "0.6",
            "game": "neutral",
            "server": "test",
            "coordinate_space": {"width": 1, "height": 1},
            "defaults": {"color_max_distance": 0.0},
            "targets": [{
                "type": "ocr",
                "id": "fixture/ocr",
                "region": {"x": 0, "y": 0, "width": 1, "height": 1},
                "languages": ["en"],
                "timeout_ms": 1000,
                "match_mode": "exact",
                "expected": ["unused"],
                "case_sensitive": true,
                "minimum_confidence": 0.0,
                "model_ref": "PP-OCRv6_medium",
                "model_sha256": "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"
            }]
        }))
        .expect("fixture recognition pack");
        RecognitionEvaluator::with_vision_provider(
            pack,
            Arc::new(FsAssetResolver::new(PathBuf::new())),
            provider,
        )
        .expect("fixture evaluator")
    }

    fn fixture_scene() -> Scene {
        scene_from_frame(
            &Frame::from_pixels(
                1,
                1,
                vec![0, 0, 0],
                PixelFormat::Rgb8,
                actingcommand_device::CaptureBackendName::FixtureSimulation,
            )
            .expect("fixture frame"),
        )
        .expect("fixture scene")
    }

    fn ordered_target_ids() -> Vec<String> {
        (0..16)
            .map(|index| format!("fixture/ocr-{index:02}"))
            .collect()
    }

    fn ordered_ocr_pack(target_ids: &[String], coordinate_width: u32) -> RecognitionPack {
        let mut targets = vec![
            serde_json::json!({
                "type": "color",
                "id": "page/operator",
                "region": {"x": 0, "y": 0, "width": 1, "height": 1},
                "expected": [1, 1, 1]
            }),
            serde_json::json!({
                "type": "color",
                "id": "page/operator_end",
                "region": {"x": 1, "y": 0, "width": 1, "height": 1},
                "expected": [2, 2, 2]
            }),
        ];
        targets.extend(target_ids.iter().enumerate().map(|(index, target_id)| {
            serde_json::json!({
                "type": "ocr",
                "id": target_id,
                "region": {"x": index, "y": 0, "width": 1, "height": 1},
                "languages": ["en"],
                "timeout_ms": 1000,
                "match_mode": "exact",
                "expected": ["unused"],
                "case_sensitive": true,
                "minimum_confidence": 0.0,
                "model_ref": "PP-OCRv6_medium",
                "model_sha256": "a".repeat(64)
            })
        }));
        serde_json::from_value(serde_json::json!({
            "schema_version": "0.6",
            "game": "neutral",
            "server": "test",
            "coordinate_space": {"width": coordinate_width, "height": 1},
            "defaults": {"color_max_distance": 0.0},
            "targets": targets
        }))
        .expect("ordered OCR recognition pack")
    }

    fn prepared_ordered(target_ids: Vec<String>, truth: Vec<String>) -> PreparedPostAdmissionOcr {
        PreparedPostAdmissionOcr {
            declaration: PostAdmissionOcrDeclaration {
                page_id: None,
                page_ids: Some(vec!["operator".to_string(), "operator_end".to_string()]),
                target_id: None,
                target_ids: Some(target_ids.clone()),
                truth_set: PostAdmissionOcrTruthReference {
                    path: "truth.json".to_string(),
                    _ignored_sha256: actingcommand_contract::IgnoredPin,
                },
                normalization: PostAdmissionOcrNormalization::TrimLowercaseV1,
                comparison: PostAdmissionOcrComparisonMode::ExactSetV1,
                limits: PostAdmissionOcrLimits {
                    max_frames: 2,
                    max_items: 64,
                    max_string_bytes: 64,
                    max_total_bytes: 16_384,
                    max_truth_entries: 64,
                },
                outcome_key: "comparison_recorded".to_string(),
            },
            page_ids: vec!["operator".to_string(), "operator_end".to_string()],
            target_ids,
            truth_scalar_lengths: truth.iter().map(|item| item.chars().count()).collect(),
            truth,
            aliases: BTreeMap::new(),
            truth_schema_v2: false,
        }
    }

    fn prepared(truth: Vec<String>) -> PreparedPostAdmissionOcr {
        PreparedPostAdmissionOcr {
            declaration: PostAdmissionOcrDeclaration {
                page_id: Some("target".to_string()),
                page_ids: None,
                target_id: Some("fixture/ocr".to_string()),
                target_ids: None,
                truth_set: PostAdmissionOcrTruthReference {
                    path: "truth.json".to_string(),
                    _ignored_sha256: actingcommand_contract::IgnoredPin,
                },
                normalization: PostAdmissionOcrNormalization::TrimLowercaseV1,
                comparison: PostAdmissionOcrComparisonMode::ExactSetV1,
                limits: PostAdmissionOcrLimits {
                    max_frames: 2,
                    max_items: 500,
                    max_string_bytes: 64,
                    max_total_bytes: 1_000_000,
                    max_truth_entries: 500,
                },
                outcome_key: "comparison_recorded".to_string(),
            },
            page_ids: vec!["target".to_string()],
            target_ids: vec!["fixture/ocr".to_string()],
            truth_scalar_lengths: truth.iter().map(|item| item.chars().count()).collect(),
            truth,
            aliases: BTreeMap::new(),
            truth_schema_v2: false,
        }
    }

    fn prepared_v2(truth: &[&str], aliases: &[(&str, &str)]) -> PreparedPostAdmissionOcr {
        let mut truth = truth
            .iter()
            .map(|item| (*item).to_string())
            .collect::<Vec<_>>();
        truth.sort();
        let mut prepared = prepared(truth);
        prepared.aliases = aliases
            .iter()
            .map(|(observed, canonical)| ((*observed).to_string(), (*canonical).to_string()))
            .collect();
        prepared.truth_schema_v2 = true;
        prepared
    }

    // Specification 2: https://github.com/HS7097/ActingCommand-Workflow/issues/269#issuecomment-5551203604
    #[test]
    fn fields_v1_dynamic_integer_snapshots_keep_raw_values() {
        let fields = PreparedOcrFields { declaration: serde_json::from_value(json!({
            "mode":"fields_v1","page_ids":["target"],"fields":[{"id":"count","group":"snapshot",
                "target_id":"fixture/ocr","required":true,"privacy":"public","trim":"whitespace_v1",
                "value":{"type":"unsigned_integer","min":0,"max":u64::MAX}}],
            "limits":{"max_frames":3,"max_items":8,"max_string_bytes":64,"max_total_bytes":4096,"max_truth_entries":8},
            "outcome_key":"fields_recorded"})).unwrap(), dictionaries:BTreeMap::new() };
        fields.declaration.validate().unwrap();
        let raw = ["000", "17", " 24 "];
        let provider = Arc::new(EvidenceProvider {
            observations: Mutex::new(
                raw.iter()
                    .enumerate()
                    .map(|(i, s)| provider_observation(&format!("call-{i}"), &[s.to_string()]))
                    .collect(),
            ),
            requests: Mutex::new(Vec::new()),
            calls: AtomicU32::new(0),
        });
        let evaluator = evaluator(provider.clone());
        let mut collector = PostAdmissionOcrCollector::new(None);
        collector.fields = Some(&fields);
        for (i, _) in raw.iter().enumerate() {
            let (index, observation) = collector
                .observe("neutral", &evaluator, "neutral/target", &fixture_scene())
                .unwrap()
                .unwrap();
            assert_eq!(index, i as u32);
            assert_eq!(observation.page_id.as_deref(), Some("neutral/target"));
        }
        let report = collector.fields_report().unwrap();
        assert_eq!(report.records.len(), 3);
        assert_eq!(
            report
                .records
                .iter()
                .map(|r| r.fields[0].value.clone())
                .collect::<Vec<_>>(),
            vec![
                Some(OcrFieldValue::UnsignedInteger(0)),
                Some(OcrFieldValue::UnsignedInteger(17)),
                Some(OcrFieldValue::UnsignedInteger(24))
            ]
        );
        assert_eq!(
            report
                .records
                .iter()
                .map(|r| r.fields[0].raw_text.as_deref().unwrap())
                .collect::<Vec<_>>(),
            raw
        );
        assert_eq!(report.failure, None);
        assert_eq!(provider.calls.load(Ordering::SeqCst), 3);
    }

    // Specification 3: https://github.com/HS7097/ActingCommand-Workflow/issues/269#issuecomment-5551203604
    #[test]
    fn fields_v1_required_integer_failures_are_explicit_without_retry() {
        for (text, reason) in [
            ("1.2万", OcrFieldReason::InvalidInteger),
            ("-2", OcrFieldReason::InvalidInteger),
            ("3x", OcrFieldReason::InvalidInteger),
            ("", OcrFieldReason::Empty),
            ("18446744073709551616", OcrFieldReason::Overflow),
            ("51", OcrFieldReason::OutOfRange),
        ] {
            let fields = PreparedOcrFields { declaration:serde_json::from_value(json!({"mode":"fields_v1","page_ids":["target"],
                "fields":[{"id":"count","group":"snapshot","target_id":"fixture/ocr","required":true,
                    "privacy":"public","trim":"whitespace_v1","value":{"type":"unsigned_integer","min":0,"max":50}}],
                "limits":{"max_frames":2,"max_items":8,"max_string_bytes":64,"max_total_bytes":4096,"max_truth_entries":8},
                "outcome_key":"fields_recorded"})).unwrap(), dictionaries:BTreeMap::new() };
            let provider = Arc::new(EvidenceProvider {
                observations: Mutex::new(VecDeque::from([provider_observation(
                    "call-0",
                    &[text.to_string()],
                )])),
                requests: Mutex::new(Vec::new()),
                calls: AtomicU32::new(0),
            });
            let evaluator = evaluator(provider.clone());
            let mut collector = PostAdmissionOcrCollector::new(None);
            collector.fields = Some(&fields);
            collector
                .observe("neutral", &evaluator, "neutral/target", &fixture_scene())
                .unwrap()
                .unwrap();
            let report = collector.fields_report().unwrap();
            assert_eq!(report.failure, Some(reason));
            assert_eq!(report.records[0].fields[0].raw_text.as_deref(), Some(text));
            assert_eq!(report.records[0].fields[0].value, None);
            assert_eq!(provider.calls.load(Ordering::SeqCst), 1);
        }
    }

    // Workflow R-11 (OCR-CONF): a legal value read below the minimum_confidence its OCR target
    // declares is refused; the field stays unresolved under a registered code.
    #[test]
    fn fields_v1_legal_value_below_declared_minimum_confidence_is_refused() {
        let fields = PreparedOcrFields { declaration:serde_json::from_value(json!({"mode":"fields_v1","page_ids":["target"],
            "fields":[{"id":"count","group":"snapshot","target_id":"fixture/ocr","required":true,
                "privacy":"public","trim":"whitespace_v1","value":{"type":"unsigned_integer","min":0,"max":50}}],
            "limits":{"max_frames":2,"max_items":8,"max_string_bytes":64,"max_total_bytes":4096,"max_truth_entries":8},
            "outcome_key":"fields_recorded"})).unwrap(), dictionaries:BTreeMap::new() };
        // The observation reports confidence 0.9; its target declares 0.95.
        let provider = Arc::new(EvidenceProvider {
            observations: Mutex::new(VecDeque::from([provider_observation(
                "call-0",
                &["42".to_string()],
            )])),
            requests: Mutex::new(Vec::new()),
            calls: AtomicU32::new(0),
        });
        let mut pack = evaluator(provider.clone()).pack().clone();
        let RecognitionTarget::Ocr(target) = &mut pack.targets[0] else {
            unreachable!("the fixture pack's only target is OCR")
        };
        target.minimum_confidence = 0.95;
        let evaluator = RecognitionEvaluator::with_vision_provider(
            pack,
            Arc::new(FsAssetResolver::new(PathBuf::new())),
            provider,
        )
        .unwrap();
        let mut collector = PostAdmissionOcrCollector::new(None);
        collector.fields = Some(&fields);
        collector
            .observe("neutral", &evaluator, "neutral/target", &fixture_scene())
            .unwrap()
            .unwrap();
        let report = collector.fields_report().unwrap();
        let field = &report.records[0].fields[0];
        assert_eq!(field.raw_text.as_deref(), Some("42"));
        assert_eq!(field.value, None);
        assert_eq!(field.reason, OcrFieldReason::LowConfidence);
        assert_eq!(report.failure, Some(OcrFieldReason::LowConfidence));
        assert_eq!(
            collector
                .field_failure_error()
                .map(|error| error.code().as_str()),
            Some(SharedCode::OcrFieldLowConfidence.as_str())
        );
    }

    // Specification 4: https://github.com/HS7097/ActingCommand-Workflow/issues/269#issuecomment-5551203604
    #[test]
    fn fields_v1_dictionary_alias_preserves_canonical_and_rejects_ambiguity() {
        let dictionary: OcrFieldDictionary =
            serde_json::from_value(json!({"schema_version":"actingcommand.ocr-truth-set.v2",
            "items":["TokenA","TokenB"],"aliases":[{"observed":"short","canonical":"TokenA"}]}))
            .unwrap();
        let limits = actingcommand_contract::OcrFieldsLimits {
            max_frames: 1,
            max_items: 8,
            max_string_bytes: 64,
            max_total_bytes: 4096,
            max_truth_entries: 8,
        };
        dictionary.validate(&limits).unwrap();
        let value_type: OcrFieldType = serde_json::from_value(json!({"type":"dictionary_entry","dictionary":{"path":"words.json","sha256":"c".repeat(64)}})).unwrap();
        for text in ["tokena", "SHORT"] {
            assert_eq!(
                parse_ocr_field(&value_type, text, Some(&dictionary)),
                (
                    Some(OcrFieldValue::DictionaryEntry("TokenA".to_string())),
                    OcrFieldReason::Resolved
                )
            );
        }
        assert_eq!(
            parse_ocr_field(&value_type, "unknown", Some(&dictionary)),
            (None, OcrFieldReason::UnknownEntry)
        );
        let mut ambiguous = dictionary.clone();
        ambiguous
            .aliases
            .as_mut()
            .unwrap()
            .push(actingcommand_contract::OcrFieldDictionaryAlias {
                observed: "short".into(),
                canonical: "TokenB".into(),
            });
        assert_eq!(
            ambiguous.validate(&limits).map_err(|code| code.as_str()),
            Err("ocr_fields_dictionary_ambiguous")
        );
        assert_eq!(
            parse_ocr_field(&value_type, "short", Some(&ambiguous)),
            (None, OcrFieldReason::AmbiguousEntry)
        );
    }

    // Authorized D01 regression: https://github.com/HS7097/ActingCommand-Runtime/pull/301#discussion_r3940629853
    // Callback closure: https://github.com/HS7097/ActingCommand-Runtime/pull/301#pullrequestreview-5121633182
    // Wait specification: https://github.com/HS7097/ActingCommand-Workflow/issues/269#issuecomment-5554462313
    #[test]
    fn fields_v1_same_frame_pair_reaches_task_success_or_saved_failure() {
        #[derive(Debug, Clone, Copy, PartialEq, Eq)]
        enum Callback {
            Capture,
            ActionSeed,
            Input,
            Record,
            Report,
            Finalizing,
        }
        struct CallbackRuntime {
            inner: super::retry_wiring_tests::ScriptedRuntime,
            failure: Option<(ContainedTaskRuntimeErrorClass, Callback)>,
            report_attempts: usize,
        }
        impl ContainedTaskRuntime for CallbackRuntime {
            type Error = (ContainedTaskRuntimeErrorClass, Callback);
            fn classify_error(error: &Self::Error) -> ContainedTaskRuntimeErrorClass {
                error.0
            }
            fn capture(&mut self) -> Result<ObservedFrame, Self::Error> {
                if self.inner.captures > 0
                    && let Some(error @ (_, Callback::Capture)) = self.failure
                {
                    return Err(error);
                }
                Ok(self.inner.capture().expect("scripted capture"))
            }
            fn action_seed(
                &mut self,
                _step: u32,
                _operation: &str,
            ) -> Result<Option<u64>, Self::Error> {
                if let Some(error @ (_, Callback::ActionSeed)) = self.failure {
                    return Err(error);
                }
                Ok(None)
            }
            fn input(
                &mut self,
                action: InputAction,
                _frame: Option<InputFrameContext>,
            ) -> Result<(), Self::Error> {
                if let Some(error @ (_, Callback::Input)) = self.failure {
                    return Err(error);
                }
                self.inner.input(action, _frame).expect("scripted input");
                Ok(())
            }
            fn record(&mut self, trace: ContainedTaskTrace) -> Result<(), Self::Error> {
                if matches!(&trace, ContainedTaskTrace::PostAdmissionOcrFields { .. }) {
                    self.report_attempts += 1;
                }
                if let Some(error @ (_, callback)) = self.failure
                    && matches!(
                        (callback, &trace),
                        (Callback::Record, ContainedTaskTrace::StepStarted { .. })
                            | (
                                Callback::Report,
                                ContainedTaskTrace::PostAdmissionOcrFields { .. }
                            )
                            | (Callback::Finalizing, ContainedTaskTrace::Finalizing { .. })
                    )
                {
                    return Err(error);
                }
                self.inner.record(trace).expect("scripted record");
                Ok(())
            }
        }
        let mut cases = vec![
            ("success", "0042", None),
            ("unresolved", "invalid", None),
            ("guard", "0042", None),
            ("timeout", "0042", None),
            ("provider", "0042", None),
            ("wait_success", "0042", None),
            ("wait_timeout", "0042", None),
            ("wait_conflict", "0042", None),
            ("wait_error", "0042", None),
            (
                "wait_boundary",
                "0042",
                Some((ContainedTaskRuntimeErrorClass::Nonfatal, Callback::Capture)),
            ),
        ];
        for callback in [
            Callback::Capture,
            Callback::ActionSeed,
            Callback::Input,
            Callback::Record,
            Callback::Report,
            Callback::Finalizing,
        ] {
            for class in [
                ContainedTaskRuntimeErrorClass::Nonfatal,
                ContainedTaskRuntimeErrorClass::Fatal,
                ContainedTaskRuntimeErrorClass::Unknown,
            ] {
                cases.push(("callback", "0042", Some((class, callback))));
            }
        }
        for (case, quantity, failure) in cases {
            let waiting = case.starts_with("wait_");
            let ids = vec!["fixture/ocr-00".to_string(), "fixture/ocr-01".to_string()];
            let provider = Arc::new(EvidenceProvider {
                observations: Mutex::new(VecDeque::from([
                    provider_observation("name", &["alias".into()]),
                    provider_observation("quantity", &[quantity.into()]),
                ])),
                requests: Mutex::new(Vec::new()),
                calls: AtomicU32::new(0),
            });
            let declaration = json!({"mode":"fields_v1","page_ids":["operator"],"fields":[
                {"id":"name","group":"item","target_id":ids[0],"required":true,"privacy":"public","trim":"whitespace_v1",
                    "value":{"type":"dictionary_entry","dictionary":{"path":"words.json","sha256":"c".repeat(64)}}},
                {"id":"quantity","group":"item","target_id":ids[1],"required":true,"privacy":"public","trim":"whitespace_v1",
                    "value":{"type":"unsigned_integer","min":0,"max":100}}],
                "limits":{"max_frames":2,"max_items":8,"max_string_bytes":64,"max_total_bytes":4096,"max_truth_entries":8},"outcome_key":"fields_recorded"});
            let terminal_page = if matches!(case, "success" | "unresolved")
                || matches!(failure, Some((_, Callback::Report | Callback::Finalizing)))
            {
                "operator"
            } else {
                "operator_end"
            };
            let mut operation = json!({"id":"collect","from":"operator","click":{"kind":"point","x":0,"y":0},"unguarded_trusted_coordinate":true});
            if case == "guard" {
                operation["unguarded_trusted_coordinate"] = json!(false);
                operation["guard"] = json!({"page_id":"operator","target_id":"page/operator_end",
                    "expected_rect":{"x":1,"y":0,"width":1,"height":1},"color_probe":"page/operator_end"});
            }
            if case == "timeout" {
                operation["post_delay_ms"] = json!(1_001);
            }
            if waiting {
                operation["expect_after"] = json!({
                    "page_id": if case == "wait_error" { "operator" } else { "operator_end" },
                    "timeout_ms": if case == "wait_timeout" { 1 } else { 480_000 },
                    "interval_ms": 5
                });
            }
            let mut program: TaskProgram = serde_json::from_value(json!({"schema_version":"0.8","task_id":"task","game":"neutral","server_scope":["test"],
                "coordinate_space":{"width":2,"height":1},"target_page":terminal_page,"timeout_ms":1_000,
                "post_admission_ocr":declaration,
                "scheduling_outcome":{"mappings":[{"outcome_key":"fields_recorded","effect":"no_designated_effect","terminal_pages":[terminal_page]}]},
                "operations":[operation]})).unwrap();
            if case == "wait_error" {
                program.error_pages = vec!["operator_end".into()];
            }
            let fields = PreparedOcrFields {
                declaration: serde_json::from_value(declaration).unwrap(),
                dictionaries: BTreeMap::from([(
                    "name".to_string(),
                    serde_json::from_value(
                        json!({"schema_version":"actingcommand.ocr-truth-set.v2",
                    "items":["TokenA"],"aliases":[{"observed":"alias","canonical":"TokenA"}]}),
                    )
                    .unwrap(),
                )]),
            };
            fields.declaration.validate().unwrap();
            let mut control: TaskControl = serde_json::from_value(json!({"schema_version":CONTROL_SCHEMA,"package_id":"neutral.test.task",
                "execution_mode":"navigable_route","game":"neutral","server":"test","resolution":{"width":2,"height":1},"entry_task_id":"task","timeout_ms":1_000})).unwrap();
            if waiting {
                control.step_timeout_ms = Some(1);
            }
            control.validate().unwrap();
            program
                .validate_task_timeout(&control, "task.json")
                .unwrap();
            program.operations[0]
                .validate(&control, program.defaults, &program.schema_version)
                .unwrap();
            let evaluator = RecognitionEvaluator::with_vision_provider(
                ordered_ocr_pack(&ids, 2),
                Arc::new(FsAssetResolver::new(PathBuf::new())),
                provider.clone(),
            )
            .unwrap();
            let detector = PageDetector::new(
                serde_json::from_value(json!({"schema_version":"0.3","pages":[
                {"id":"neutral/operator","required":["page/operator"]},
                {"id":"neutral/operator_end","required":["page/operator_end"]}]}))
                .unwrap(),
            )
            .unwrap();
            validate_page_references(&control.game, &program.target_pages().unwrap(), &detector)
                .unwrap();
            let mut task = PreparedContainedTask {
                control,
                scheduling_outcome: program.scheduling_outcome.clone(),
                program,
                evaluator,
                detector,
                entry_page: None,
                post_admission_ocr: None,
                post_admission_fields: Some(fields),
                entry_count: 1,
                task_count: 1,
            };
            let frame = Frame::from_pixels(
                2,
                1,
                vec![1, 1, 1, 0, 0, 0],
                PixelFormat::Rgb8,
                actingcommand_device::CaptureBackendName::FixtureSimulation,
            )
            .unwrap();
            let mut runtime = CallbackRuntime {
                inner: super::retry_wiring_tests::ScriptedRuntime {
                    frames: VecDeque::from([frame.try_clone().expect("copy fixture frame")]),
                    last_frame: frame,
                    captures: 0,
                    inputs: 0,
                    progress: Vec::new(),
                    traces: Vec::new(),
                },
                failure,
                report_attempts: 0,
            };
            if waiting {
                let unknown = Frame::from_pixels(
                    2,
                    1,
                    vec![0; 6],
                    PixelFormat::Rgb8,
                    actingcommand_device::CaptureBackendName::FixtureSimulation,
                )
                .unwrap();
                let last = Frame::from_pixels(
                    2,
                    1,
                    if case == "wait_conflict" {
                        vec![1, 1, 1, 2, 2, 2]
                    } else {
                        vec![0, 0, 0, 2, 2, 2]
                    },
                    PixelFormat::Rgb8,
                    actingcommand_device::CaptureBackendName::FixtureSimulation,
                )
                .unwrap();
                runtime.inner.frames.extend([
                    unknown.try_clone().expect("copy fixture frame"),
                    unknown.try_clone().expect("copy fixture frame"),
                ]);
                runtime.inner.last_frame = if case == "wait_timeout" {
                    unknown
                } else {
                    last
                };
            }
            let outcome = task.run(&mut runtime);
            if let Some(error @ (class, callback)) = failure {
                let ordinary = class == ContainedTaskRuntimeErrorClass::Nonfatal
                    && matches!(
                        callback,
                        Callback::Capture | Callback::ActionSeed | Callback::Input
                    );
                if ordinary {
                    assert!(
                        matches!(outcome, Err(ContainedTaskRunError::NonfatalOperation(actual)) if actual == error)
                    );
                } else {
                    assert!(
                        matches!(outcome, Err(ContainedTaskRunError::Boundary(actual)) if actual == error)
                    );
                }
                assert_eq!(
                    runtime.report_attempts,
                    usize::from(
                        ordinary || matches!(callback, Callback::Report | Callback::Finalizing)
                    ),
                    "{failure:?}"
                );
            } else if matches!(case, "success" | "wait_success") {
                assert_eq!(outcome.unwrap().outcome, TaskOutcome::Success);
            } else {
                let expected = match case {
                    "guard" => "contained_task_guard_refused",
                    "timeout" => "contained_task_timeout",
                    "wait_timeout" | "wait_error" => "page_confirmation_failed",
                    "wait_conflict" => "contained_task_recognition_conflict",
                    _ => "contained_task_ocr_fields_unresolved",
                };
                assert!(
                    matches!(outcome,Err(ContainedTaskRunError::Task(error)) if error.code().as_str() == expected),
                    "{case} keeps its original task failure"
                );
            }
            if case == "timeout" {
                assert!(runtime.inner.inputs <= 1);
            } else {
                assert_eq!(
                    runtime.inner.inputs,
                    usize::from(
                        waiting
                            || case == "provider"
                            || matches!(failure, Some((_, Callback::Capture)))
                    )
                );
            }
            assert_eq!(
                provider.calls.load(Ordering::SeqCst),
                if case == "provider" { 3 } else { 2 }
            );
            let reports = runtime
                .inner
                .traces
                .iter()
                .filter_map(|t| match t {
                    ContainedTaskTrace::PostAdmissionOcrFields { report } => Some(report),
                    _ => None,
                })
                .collect::<Vec<_>>();
            let report_saved = failure.is_none()
                || matches!(
                    failure,
                    Some((
                        ContainedTaskRuntimeErrorClass::Nonfatal,
                        Callback::Capture | Callback::ActionSeed | Callback::Input
                    )) | Some((_, Callback::Finalizing))
                );
            assert_eq!(reports.len(), usize::from(report_saved), "{failure:?}");
            if !report_saved {
                assert!(runtime.inner.traces.iter().any(|trace| matches!(
                    trace,
                    ContainedTaskTrace::PostAdmissionOcrObservation { .. }
                )));
                assert!(
                    !runtime
                        .inner
                        .traces
                        .iter()
                        .any(|trace| matches!(trace, ContainedTaskTrace::Finalizing { .. }))
                );
                continue;
            }
            assert_eq!(
                reports[0].declaration,
                task.post_admission_fields.as_ref().unwrap().declaration
            );
            assert_eq!(
                reports[0].frames_collected,
                if case == "provider" { 2 } else { 1 }
            );
            assert_eq!(
                reports[0].records.len(),
                reports[0].frames_collected as usize
            );
            if matches!(case, "guard" | "timeout" | "success" | "callback") {
                assert_eq!(reports[0].failure, None);
            }
            if case == "provider" {
                assert_eq!(reports[0].failure, Some(OcrFieldReason::ProviderFailed));
                assert_eq!(
                    reports[0].records[1].fields[0].reason,
                    OcrFieldReason::ProviderFailed
                );
                assert!(reports[0].records[1].fields[0].detail.is_some());
            }
            let record = &reports[0].records[0];
            assert_eq!(record.frame_index, 0);
            assert_eq!(record.page_id, "neutral/operator");
            assert_eq!(record.group, "item");
            assert_eq!(record.fields.len(), 2);
            assert_eq!(record.fields[0].raw_text.as_deref(), Some("alias"));
            assert_eq!(record.fields[0].normalized_text.as_deref(), Some("alias"));
            assert_eq!(record.fields[0].reason, OcrFieldReason::Resolved);
            assert_eq!(
                record.fields[0].value,
                Some(OcrFieldValue::DictionaryEntry("TokenA".into()))
            );
            assert_eq!(record.fields[1].raw_text.as_deref(), Some(quantity));
            if quantity == "0042" {
                assert_eq!(
                    record.fields[1].value,
                    Some(OcrFieldValue::UnsignedInteger(42))
                );
            }
            assert_eq!(
                runtime
                    .inner
                    .traces
                    .iter()
                    .any(|trace| matches!(trace, ContainedTaskTrace::Finalizing { .. })),
                matches!(case, "success" | "wait_success")
            );
            let raw_position = runtime
                .inner
                .traces
                .iter()
                .position(|t| matches!(t, ContainedTaskTrace::PostAdmissionOcrObservation { .. }))
                .unwrap();
            let report_position = runtime
                .inner
                .traces
                .iter()
                .position(|t| matches!(t, ContainedTaskTrace::PostAdmissionOcrFields { .. }))
                .unwrap();
            assert!(raw_position < report_position);
            if case == "wait_success" {
                assert_eq!(
                    runtime.inner.captures, 4,
                    "long explicit wait survives the 1 ms fallback"
                );
                assert_eq!(runtime.inner.inputs, 1);
                let mut collector = PostAdmissionOcrCollector::new(None);
                let deadline = Instant::now() + Duration::from_secs(1);
                assert!(
                    matches!(
                        task.await_postcondition(
                            &mut runtime,
                            &mut collector,
                            &task.program.operations[0],
                            Duration::ZERO,
                            Duration::from_millis(5),
                            ContainedTaskTimingContext::new(
                                deadline - Duration::from_secs(1),
                                deadline,
                                actingcommand_contract::TaskTimingBudgetOrigin::Task,
                            ),
                            (StepPacing::default(), &mut LoadingAllowance::off()),
                        )
                        .unwrap(),
                        PostconditionResolution::Reached(_)
                    ),
                    "matching remains before expiry"
                );
                // Existing task budget uses its original start, including time before the wait.
                task.program.operations[0].post_delay_ms = Some(1);
                assert_eq!(
                    PreparedContainedTask::wait_post_input_delay(
                        &mut runtime,
                        &task.program.operations[0],
                        Instant::now() - Duration::from_secs(2),
                        Duration::from_secs(1)
                    )
                    .unwrap_err()
                    .code()
                    .as_str(),
                    "contained_task_timeout"
                );
                assert_eq!(runtime.inner.inputs, 1);
            }
        }
        #[derive(Debug)]
        struct IconAssets(Vec<u8>);
        impl actingcommand_recognition_pack::AssetResolver for IconAssets {
            fn read_asset(
                &self,
                path: &str,
            ) -> actingcommand_recognition_pack::RecognitionPackResult<Vec<u8>> {
                assert_eq!(path, "icon.png");
                Ok(self.0.clone())
            }
        }
        let icon = Frame::from_pixels(
            1,
            1,
            vec![255, 0, 0],
            PixelFormat::Rgb8,
            actingcommand_device::CaptureBackendName::FixtureSimulation,
        )
        .unwrap()
        .png_for_artifact()
        .unwrap();
        let provider = Arc::new(EvidenceProvider {
            observations: Mutex::new(VecDeque::from([
                provider_observation("relative-1", &["7".into()]),
                provider_observation("relative-2", &["8".into()]),
            ])),
            requests: Mutex::new(vec![]),
            calls: AtomicU32::new(0),
        });
        let mut pack = ordered_ocr_pack(&["quantity".into()], 4);
        for target in &mut pack.targets {
            if let RecognitionTarget::Ocr(target) = target {
                target.region = serde_json::from_value(json!({"mode":"template_relative","anchor_target_id":"icon","offset":{"x":1,"y":0},"width":1,"height":1})).unwrap();
            }
        }
        pack.targets.push(serde_json::from_value(json!({"type":"template","id":"icon","template_path":"icon.png","region":{"x":1,"y":0,"width":3,"height":1},"threshold":0.99})).unwrap());
        let evaluator = RecognitionEvaluator::with_vision_provider(
            pack,
            Arc::new(IconAssets(icon)),
            provider.clone(),
        )
        .unwrap();
        let detector = PageDetector::new(serde_json::from_value(json!({"schema_version":"0.6","pages":[{"id":"neutral/operator","required":["page/operator"],"optional":["icon"]}]})).unwrap()).unwrap();
        let declaration: OcrFieldsDeclaration = serde_json::from_value(json!({"mode":"fields_v1","page_ids":["operator"],"fields":[
            {"id":"quantity","group":"item","target_id":"quantity","required":true,"privacy":"public","trim":"whitespace_v1","value":{"type":"unsigned_integer","min":0,"max":100}}],
            "limits":{"max_frames":2,"max_items":8,"max_string_bytes":64,"max_total_bytes":4096,"max_truth_entries":8},"outcome_key":"fields_recorded"})).unwrap();
        let fields = PreparedOcrFields {
            declaration: declaration.clone(),
            dictionaries: BTreeMap::new(),
        };
        let mut collector = PostAdmissionOcrCollector {
            fields: Some(&fields),
            ..Default::default()
        };
        for (index, pixels) in [
            vec![1, 1, 1, 255, 0, 0, 0, 0, 0, 0, 0, 0],
            vec![1, 1, 1, 0, 0, 0, 255, 0, 0, 0, 0, 0],
        ]
        .into_iter()
        .enumerate()
        {
            let scene = Scene::from_rgb8(4, 1, &pixels).unwrap();
            let context = evaluator.scene_context(&scene);
            assert!(detector.evaluate_all_in_context(&context).unwrap()[0].matched);
            let (_, observation) = collector
                .observe_in_context("neutral", &context, "neutral/operator")
                .unwrap()
                .unwrap();
            assert_eq!(
                observation.regions["quantity"].roi.unwrap().x,
                index as i32 + 2
            );
            assert_eq!(
                observation.regions["quantity"]
                    .anchor_match
                    .as_ref()
                    .unwrap()
                    .rect
                    .x,
                index as i32 + 1
            );
        }
        assert_eq!(provider.calls.load(Ordering::SeqCst), 2);
        let report = collector.fields_report().unwrap();
        assert_eq!(
            report.records[0].fields[0].field_id,
            report.records[1].fields[0].field_id
        );
        assert_eq!(
            report.records[0].fields[0].value,
            Some(OcrFieldValue::UnsignedInteger(7))
        );
        assert_eq!(
            report.records[1].fields[0].value,
            Some(OcrFieldValue::UnsignedInteger(8))
        );
        for required in [true, false] {
            for pixels in [
                vec![1, 1, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0],
                vec![1, 1, 1, 0, 0, 0, 0, 0, 0, 255, 0, 0],
            ] {
                let mut fields = PreparedOcrFields {
                    declaration: declaration.clone(),
                    dictionaries: BTreeMap::new(),
                };
                fields.declaration.fields[0].required = required;
                let mut collector = PostAdmissionOcrCollector {
                    fields: Some(&fields),
                    ..Default::default()
                };
                let scene = Scene::from_rgb8(4, 1, &pixels).unwrap();
                let context = evaluator.scene_context(&scene);
                assert!(detector.evaluate_all_in_context(&context).unwrap()[0].matched);
                collector
                    .observe_in_context("neutral", &context, "neutral/operator")
                    .unwrap()
                    .unwrap();
                assert_eq!(
                    provider.calls.load(Ordering::SeqCst),
                    2,
                    "unresolved region must not invoke OCR"
                );
                let report = collector.fields_report().unwrap();
                assert_eq!(
                    report.failure,
                    required.then_some(OcrFieldReason::RegionUnresolved)
                );
                assert_eq!(
                    report.records[0].fields[0].reason,
                    OcrFieldReason::RegionUnresolved
                );
                assert!(report.records[0].fields[0].value.is_none());
            }
        }
        for result_first in [false, true] {
            let ids = vec!["fixture/name".to_owned(), "fixture/quantity".to_owned()];
            let provider = Arc::new(EvidenceProvider {
                observations: Mutex::new(VecDeque::from([
                    provider_observation("completion-name", &["alias".into()]),
                    provider_observation("completion-quantity", &["7".into()]),
                ])),
                requests: Mutex::new(Vec::new()),
                calls: AtomicU32::new(0),
            });
            let declaration = json!({"mode":"fields_v1","page_ids":["result"],"fields":[
                {"id":"name","group":"item","target_id":ids[0],"required":false,"privacy":"public","trim":"whitespace_v1",
                    "value":{"type":"dictionary_entry","dictionary":{"path":"words.json","sha256":"c".repeat(64)}}},
                {"id":"quantity","group":"item","target_id":ids[1],"required":false,
                    "privacy":"public","trim":"whitespace_v1","value":{"type":"unsigned_integer","min":0,"max":100}}
            ],"limits":{"max_frames":2,"max_items":8,"max_string_bytes":64,"max_total_bytes":4096,"max_truth_entries":8},"outcome_key":"fields_recorded"});
            let program: TaskProgram = serde_json::from_value(json!({"schema_version":"0.8","task_id":"task","game":"neutral",
                "server_scope":["test"],"coordinate_space":{"width":2,"height":1},"entry_page":"home","target_page":"result",
                "operations":[{"id":"collect","from":"home","to":"result","click":{"kind":"point","x":0,"y":0},"unguarded_trusted_coordinate":true}],
                "post_admission_ocr":declaration,"scheduling_outcome":{"designated_operation":"collect","mappings":[
                    {"outcome_key":"fields_recorded","effect":"designated_effect_completed","terminal_pages":["result"]}]}
            })).unwrap();
            let fields = PreparedOcrFields {
                declaration: serde_json::from_value(declaration).unwrap(),
                dictionaries: BTreeMap::from([(
                    "name".to_owned(),
                    serde_json::from_value(json!({
                        "schema_version":"actingcommand.ocr-truth-set.v2","items":["TokenA"],
                        "aliases":[{"observed":"alias","canonical":"TokenA"}]
                    }))
                    .unwrap(),
                )]),
            };
            fields.declaration.validate().unwrap();
            let control: TaskControl = serde_json::from_value(json!({"schema_version":CONTROL_SCHEMA,"package_id":"neutral.test.task",
                "execution_mode":"navigable_route","game":"neutral","server":"test","resolution":{"width":2,"height":1},
                "entry_task_id":"task","capture_interval_ms":1,"step_timeout_ms":50,"timeout_ms":1000})).unwrap();
            let evaluator = RecognitionEvaluator::with_vision_provider(
                ordered_ocr_pack(&ids, 2),
                Arc::new(FsAssetResolver::new(PathBuf::new())),
                provider.clone(),
            )
            .unwrap();
            let detector = PageDetector::new(
                serde_json::from_value(json!({"schema_version":"0.6","pages":[
                    {"id":"neutral/home","required":[],"any_of":[["page/operator"]]},
                    {"id":"neutral/result","required":["page/operator_end"]}
                ]}))
                .unwrap(),
            )
            .unwrap();
            detector.validate(&evaluator).unwrap();
            let entry_page = program
                .required_home_entry_page(&control, &detector)
                .unwrap()
                .map(RequiredEntryPages::single);
            let task = PreparedContainedTask {
                control,
                entry_page,
                scheduling_outcome: program.scheduling_outcome.clone(),
                program,
                evaluator,
                detector,
                post_admission_ocr: None,
                post_admission_fields: Some(fields),
                entry_count: 1,
                task_count: 1,
            };
            let home = Frame::from_pixels(
                2,
                1,
                vec![1, 1, 1, 0, 0, 0],
                PixelFormat::Rgb8,
                actingcommand_device::CaptureBackendName::FixtureSimulation,
            )
            .unwrap();
            let result = Frame::from_pixels(
                2,
                1,
                vec![0, 0, 0, 2, 2, 2],
                PixelFormat::Rgb8,
                actingcommand_device::CaptureBackendName::FixtureSimulation,
            )
            .unwrap();
            let mut runtime = super::retry_wiring_tests::ScriptedRuntime {
                frames: if result_first {
                    VecDeque::from([result.try_clone().expect("copy fixture frame")])
                } else {
                    VecDeque::from([home, result.try_clone().expect("copy fixture frame")])
                },
                last_frame: result,
                captures: 0,
                inputs: 0,
                progress: Vec::new(),
                traces: Vec::new(),
            };
            let outcome = task.run(&mut runtime);
            if result_first {
                assert!(
                    matches!(outcome, Err(ContainedTaskRunError::Task(error)) if error.code().as_str() == "contained_task_home_entry_not_matched")
                );
                assert_eq!(runtime.captures, 1);
                assert_eq!(runtime.inputs, 0);
                assert_eq!(provider.calls.load(Ordering::SeqCst), 0);
                assert!(!runtime.traces.iter().any(|trace| matches!(
                    trace,
                    ContainedTaskTrace::PostAdmissionOcrFields { .. }
                        | ContainedTaskTrace::PostAdmissionOcrObservation { .. }
                )));
                continue;
            }
            assert_eq!(runtime.captures, 2);
            assert_eq!(runtime.inputs, 1);
            assert_eq!(provider.calls.load(Ordering::SeqCst), 2);
            let (report_index, report) = runtime
                .traces
                .iter()
                .enumerate()
                .find_map(|(index, trace)| match trace {
                    ContainedTaskTrace::PostAdmissionOcrFields { report } => Some((index, report)),
                    _ => None,
                })
                .unwrap();
            assert_eq!(report.records.len(), 1);
            assert_eq!(report.records[0].page_id, "neutral/result");
            assert_eq!(
                report.records[0].fields[0].value,
                Some(OcrFieldValue::DictionaryEntry("TokenA".into()))
            );
            assert_eq!(report.failure, None);
            assert_eq!(
                report.records[0].fields[1].value,
                Some(OcrFieldValue::UnsignedInteger(7))
            );
            let outcome = outcome.unwrap();
            assert_eq!(
                (
                    report.declaration.outcome_key.as_str(),
                    outcome.selected_scheduling_outcome.as_deref(),
                ),
                ("fields_recorded", None)
            );
            assert_eq!(outcome.executed_steps, 1);
            assert_eq!(outcome.outcome, TaskOutcome::Success);
            let finalizing = runtime
                .traces
                .iter()
                .position(|trace| matches!(trace, ContainedTaskTrace::Finalizing { .. }))
                .unwrap();
            assert!(report_index < finalizing);
            assert_eq!(
                runtime
                    .traces
                    .iter()
                    .filter(|trace| matches!(trace, ContainedTaskTrace::EffectCompleted { .. }))
                    .count(),
                1
            );
            assert_eq!(
                runtime
                    .traces
                    .iter()
                    .filter(|trace| matches!(trace, ContainedTaskTrace::StepFinished { .. }))
                    .count(),
                1
            );
        }
    }

    // Specification 6: https://github.com/HS7097/ActingCommand-Workflow/issues/269#issuecomment-5551203604
    #[test]
    fn fields_v1_limits_preserve_partial_facts_and_stop_calls() {
        for (max_items, max_string_bytes, max_total_bytes) in
            [(1, 64, 4096), (8, 2, 4096), (8, 64, 3)]
        {
            let ids = vec!["fixture/ocr-00".to_string(), "fixture/ocr-01".to_string()];
            let fields = PreparedOcrFields { declaration:serde_json::from_value(json!({"mode":"fields_v1","page_ids":["operator"],
                "fields":ids.iter().enumerate().map(|(i,id)| json!({"id":format!("f{i}"),"group":"pair","target_id":id,
                    "required":true,"privacy":"public","trim":"whitespace_v1","value":{"type":"unsigned_integer","min":0,"max":9999}})).collect::<Vec<_>>(),
                "limits":{"max_frames":1,"max_items":max_items,"max_string_bytes":max_string_bytes,"max_total_bytes":max_total_bytes,"max_truth_entries":8},
                "outcome_key":"fields_recorded"})).unwrap(), dictionaries:BTreeMap::new() };
            let provider = Arc::new(EvidenceProvider {
                observations: Mutex::new(VecDeque::from([
                    provider_observation("first", &["123".into()]),
                    provider_observation("second", &["456".into()]),
                ])),
                requests: Mutex::new(Vec::new()),
                calls: AtomicU32::new(0),
            });
            let evaluator = RecognitionEvaluator::with_vision_provider(
                ordered_ocr_pack(&ids, 2),
                Arc::new(FsAssetResolver::new(PathBuf::new())),
                provider.clone(),
            )
            .unwrap();
            let scene =
                Scene::from_pixels(2, 1, &[1, 1, 1, 0, 0, 0], ScenePixelFormat::Rgb8).unwrap();
            let mut collector = PostAdmissionOcrCollector::new(None);
            collector.fields = Some(&fields);
            let (_, raw) = collector
                .observe("neutral", &evaluator, "neutral/operator", &scene)
                .unwrap()
                .unwrap();
            let report = collector.fields_report().unwrap();
            assert_eq!(report.failure, Some(OcrFieldReason::LimitExceeded));
            assert_eq!(report.records[0].fields.len(), 2);
            assert!(report.records[0].fields[0].raw_text.is_some());
            assert_eq!(raw.targets.unwrap().len(), 1);
            assert!(report.total_observed_utf8_bytes <= max_total_bytes);
            assert_eq!(provider.calls.load(Ordering::SeqCst), 1);
            assert!(
                collector
                    .observe("neutral", &evaluator, "neutral/operator", &scene)
                    .unwrap()
                    .is_none()
            );
            assert_eq!(provider.calls.load(Ordering::SeqCst), 1);
        }
    }

    // Workflow #336 PKG-S2, model M-PKG v1.1 §4.3 S2-T7: a truth set declared without a
    // `sha256` is compared as before, and the comparison report names it by its path only.
    #[test]
    fn s2_t7_a_truth_set_without_a_pin_is_compared_and_its_report_names_no_pin() {
        let provider = Arc::new(EvidenceProvider {
            observations: Mutex::new(VecDeque::from([provider_observation(
                "pinless-1",
                &["alpha".to_string()],
            )])),
            requests: Mutex::new(Vec::new()),
            calls: AtomicU32::new(0),
        });
        let evaluator = evaluator(Arc::clone(&provider));
        let mut prepared = prepared_v2(&["alpha"], &[]);
        prepared.declaration = serde_json::from_value(json!({
            "page_id": "target",
            "target_id": "fixture/ocr",
            "truth_set": {"path": "truth.json"},
            "normalization": "trim_lowercase_v1",
            "comparison": "exact_set_v1",
            "limits": {
                "max_frames": 2,
                "max_items": 500,
                "max_string_bytes": 64,
                "max_total_bytes": 1_000_000,
                "max_truth_entries": 500
            },
            "outcome_key": "comparison_recorded"
        }))
        .expect("a truth set reference without a pin");
        let mut collector = PostAdmissionOcrCollector::new(Some(&prepared));

        collector
            .observe("neutral", &evaluator, "neutral/target", &fixture_scene())
            .expect("observation")
            .expect("admitted frame");
        let report = collector.finish().expect("comparison").expect("report");

        assert!(report.exact_match);
        let encoded = serde_json::to_value(&report).expect("report JSON");
        assert_eq!(encoded["truth_set_path"], "truth.json");
        assert!(encoded.get("truth_set_sha256").is_none());
    }

    #[test]
    fn truth_schema_v2_classifies_canonical_alias_and_unique_tolerant_values() {
        let provider = Arc::new(EvidenceProvider {
            observations: Mutex::new(VecDeque::from([provider_observation(
                "v2-positive-1",
                &[
                    "alpha".to_string(),
                    "a1pha".to_string(),
                    "臧默德克萨斯".to_string(),
                ],
            )])),
            requests: Mutex::new(Vec::new()),
            calls: AtomicU32::new(0),
        });
        let evaluator = evaluator(Arc::clone(&provider));
        let prepared = prepared_v2(&["alpha", "缄默德克萨斯"], &[("a1pha", "alpha")]);
        let mut collector = PostAdmissionOcrCollector::new(Some(&prepared));

        collector
            .observe("neutral", &evaluator, "neutral/target", &fixture_scene())
            .expect("v2 positive observation")
            .expect("admitted v2 frame");
        let report = collector.finish().expect("comparison").expect("report");

        assert_eq!(provider.calls.load(Ordering::SeqCst), 1);
        assert_eq!(
            report.schema_version,
            POST_ADMISSION_OCR_COMPARISON_SCHEMA_V2
        );
        assert!(report.exact_match);
        assert_eq!(
            report
                .observed
                .iter()
                .map(|observed| observed.value.as_str())
                .collect::<Vec<_>>(),
            vec!["alpha", "缄默德克萨斯"]
        );
        let mapping = report.mapping_evidence.as_ref().expect("v2 mapping facts");
        assert_eq!(mapping.len(), 3);
        let evidence = |raw_text: &str| {
            mapping
                .iter()
                .find(|evidence| evidence.raw_text == raw_text)
                .expect("mapping evidence for raw text")
        };
        assert_eq!(
            evidence("alpha").disposition,
            PostAdmissionOcrMappingDisposition::CanonicalExact
        );
        assert_eq!(
            evidence("a1pha").disposition,
            PostAdmissionOcrMappingDisposition::AliasExact
        );
        let tolerant = evidence("臧默德克萨斯");
        assert_eq!(
            tolerant.disposition,
            PostAdmissionOcrMappingDisposition::TolerantUnique
        );
        assert_eq!(tolerant.canonical.as_deref(), Some("缄默德克萨斯"));
        assert_eq!(tolerant.candidate_count, 1);
        assert_eq!(
            tolerant.candidates,
            vec![PostAdmissionOcrCandidateEvidence {
                canonical: "缄默德克萨斯".to_string(),
                differing_scalars: 1,
            }]
        );
        let contract = report
            .classification_contract
            .as_ref()
            .expect("v2 classification contract");
        assert_eq!(contract.predicate, POST_ADMISSION_OCR_TOLERANT_PREDICATE);
        assert_eq!(contract.max_retry_index, 1);
        assert!(contract.candidate_checks <= contract.max_candidate_checks);
        assert!(contract.scalar_comparisons <= contract.max_scalar_comparisons);
    }

    #[test]
    fn truth_schema_v2_retries_absent_result_on_the_same_roi_and_accepts_unique_retry() {
        let provider = Arc::new(EvidenceProvider {
            observations: Mutex::new(VecDeque::from([
                provider_observation("v2-retry-1", &["zzzz".to_string()]),
                provider_observation("v2-retry-2", &["abb".to_string()]),
            ])),
            requests: Mutex::new(Vec::new()),
            calls: AtomicU32::new(0),
        });
        let evaluator = evaluator(Arc::clone(&provider));
        let prepared = prepared_v2(&["abc"], &[]);
        let mut collector = PostAdmissionOcrCollector::new(Some(&prepared));

        collector
            .observe("neutral", &evaluator, "neutral/target", &fixture_scene())
            .expect("bounded retry observation")
            .expect("admitted v2 frame");
        let report = collector.finish().expect("comparison").expect("report");

        assert_eq!(provider.calls.load(Ordering::SeqCst), 2);
        assert_eq!(
            *provider.requests.lock().expect("request evidence"),
            vec![
                PackRect {
                    x: 0,
                    y: 0,
                    width: 1,
                    height: 1,
                },
                PackRect {
                    x: 0,
                    y: 0,
                    width: 1,
                    height: 1,
                },
            ]
        );
        assert!(report.exact_match);
        assert_eq!(report.observed[0].value, "abc");
        let mapping = report
            .mapping_evidence
            .as_ref()
            .expect("retry mapping facts");
        assert_eq!(mapping.len(), 2);
        assert_eq!(mapping[0].retry_index, 0);
        assert_eq!(
            mapping[0].disposition,
            PostAdmissionOcrMappingDisposition::RetryRequiredAbsent
        );
        assert_eq!(mapping[1].retry_index, 1);
        assert_eq!(
            mapping[1].disposition,
            PostAdmissionOcrMappingDisposition::TolerantUnique
        );
        assert_eq!(mapping[1].canonical.as_deref(), Some("abc"));
    }

    #[test]
    fn truth_schema_v2_keeps_ambiguous_candidates_unmatched_after_one_retry() {
        let provider = Arc::new(EvidenceProvider {
            observations: Mutex::new(VecDeque::from([
                provider_observation("v2-ambiguous-1", &["abx".to_string()]),
                provider_observation("v2-ambiguous-2", &["aby".to_string()]),
            ])),
            requests: Mutex::new(Vec::new()),
            calls: AtomicU32::new(0),
        });
        let evaluator = evaluator(Arc::clone(&provider));
        let prepared = prepared_v2(&["abc", "abd"], &[]);
        let mut collector = PostAdmissionOcrCollector::new(Some(&prepared));

        collector
            .observe("neutral", &evaluator, "neutral/target", &fixture_scene())
            .expect("bounded ambiguous observation")
            .expect("admitted v2 frame");
        let report = collector.finish().expect("comparison").expect("report");

        assert_eq!(provider.calls.load(Ordering::SeqCst), 2);
        assert!(report.observed.is_empty());
        assert_eq!(report.missed, vec!["abc", "abd"]);
        let mapping = report
            .mapping_evidence
            .as_ref()
            .expect("retry mapping facts");
        assert_eq!(mapping.len(), 2);
        assert_eq!(mapping[0].candidate_count, 2);
        assert_eq!(mapping[0].candidates.len(), 2);
        assert_eq!(
            mapping[0].disposition,
            PostAdmissionOcrMappingDisposition::RetryRequiredAmbiguous
        );
        assert_eq!(mapping[1].retry_index, 1);
        assert_eq!(mapping[1].candidate_count, 2);
        assert!(mapping[1].canonical.is_none());
        assert_eq!(
            mapping[1].disposition,
            PostAdmissionOcrMappingDisposition::UnmatchedAfterRetry
        );
    }

    fn collect_422_name_report() -> (PostAdmissionOcrComparisonReport, u32) {
        let truth = (0..422)
            .map(|index| format!("name-{index:03}"))
            .collect::<Vec<_>>();
        let mut first = truth[..211].to_vec();
        first[0] = format!("  {}  ", first[0].to_uppercase());
        let mut second = truth[211..].to_vec();
        second.push("NAME-000".to_string());
        let provider = Arc::new(EvidenceProvider {
            observations: Mutex::new(VecDeque::from([
                provider_observation("invocation-1", &first),
                provider_observation("invocation-2", &second),
            ])),
            requests: Mutex::new(Vec::new()),
            calls: AtomicU32::new(0),
        });
        let evaluator = evaluator(Arc::clone(&provider));
        let prepared = prepared(truth);
        let scene = scene_from_frame(
            &Frame::from_pixels(
                1,
                1,
                vec![0, 0, 0],
                PixelFormat::Rgb8,
                actingcommand_device::CaptureBackendName::FixtureSimulation,
            )
            .expect("fixture frame"),
        )
        .expect("fixture scene");
        let mut collector = PostAdmissionOcrCollector::new(Some(&prepared));
        assert!(
            collector
                .observe("neutral", &evaluator, "neutral/other", &scene)
                .expect("non-admitted page")
                .is_none()
        );
        for frame_index in 0..2 {
            let (observed_index, observation) = collector
                .observe("neutral", &evaluator, "neutral/target", &scene)
                .expect("admitted OCR observation")
                .expect("bounded observation");
            assert_eq!(observed_index, frame_index);
            assert_eq!(observation.target_id.as_deref(), Some("fixture/ocr"));
            assert!(observation.targets.is_none());
            assert!(
                serde_json::to_value(&observation)
                    .expect("legacy observation evidence")
                    .get("targets")
                    .is_none()
            );
        }
        let report = collector.finish().expect("comparison").expect("report");
        (report, provider.calls.load(Ordering::SeqCst))
    }

    #[test]
    fn post_admission_ocr_collects_one_bounded_stream_and_compares_422_names() {
        let (first, calls) = collect_422_name_report();
        let (second, repeated_calls) = collect_422_name_report();

        assert_eq!(calls, 2, "non-admitted page must not invoke OCR");
        assert_eq!(repeated_calls, 2);
        assert_eq!(first.target_id.as_deref(), Some("fixture/ocr"));
        assert!(first.target_ids.is_none());
        assert!(
            serde_json::to_value(&first)
                .expect("legacy singleton evidence")
                .get("target_ids")
                .is_none(),
            "legacy singleton serialization must not gain target_ids"
        );
        assert_eq!(first.frames_collected, 2);
        assert_eq!(first.items_collected, 423);
        assert_eq!(
            first.schema_version,
            POST_ADMISSION_OCR_COMPARISON_SCHEMA_V1
        );
        assert_eq!(first.truth.len(), 422);
        assert_eq!(first.observed.len(), 422);
        assert!(first.classification_contract.is_none());
        assert!(first.mapping_evidence.is_none());
        assert!(first.exact_match);
        assert!(first.missed.is_empty());
        assert!(first.unexpected.is_empty());
        assert_eq!(
            first.duplicates,
            vec![PostAdmissionOcrDuplicateEvidence {
                value: "name-000".to_string(),
                occurrences: 2,
            }]
        );
        assert_eq!(
            serde_json::to_vec(&first).expect("first report bytes"),
            serde_json::to_vec(&second).expect("second report bytes")
        );
    }

    /// Workflow #407 GPU-1 C fix 1 (PR #1535; design `rd-1031/perf-407/design-gpu1.md` §2.2,
    /// §2.4): under DirectML `fallback_observed` is per call. A frame that keeps no box runs only
    /// the detector (no CPU node, `false`); a frame with a box runs the recognizer too (its CPU
    /// nodes, `true`). The same target read on both frames is admitted both times, keeps one
    /// binding, records each read's own observation and the run does not fail.
    #[test]
    fn a_directml_target_with_and_without_boxes_keeps_one_binding() {
        let on_directml = |invocation_id: &str, values: &[String], observed: bool| {
            let mut observation = provider_observation(invocation_id, values);
            let execution = observation.execution.as_mut().expect("fixture evidence");
            execution.requested_provider = OcrExecutionProviderKind::Directml;
            execution.resolved_provider = OcrExecutionProviderKind::Directml;
            execution.cpu_ep_registered = false;
            execution.cpu_fallback_disabled = false;
            execution.fallback_forbidden = false;
            execution.fallback_observed = Some(observed);
            observation
        };
        let names = vec!["name-000".to_string()];
        let provider = Arc::new(EvidenceProvider {
            observations: Mutex::new(VecDeque::from([
                on_directml("invocation-detector-only", &[], false),
                on_directml("invocation-with-recognizer", &names, true),
            ])),
            requests: Mutex::new(Vec::new()),
            calls: AtomicU32::new(0),
        });
        let evaluator = evaluator(Arc::clone(&provider));
        let prepared = prepared(names);
        let scene = fixture_scene();
        let mut collector = PostAdmissionOcrCollector::new(Some(&prepared));

        let mut observed = Vec::new();
        for frame_index in 0..2 {
            let (observed_index, observation) = collector
                .observe("neutral", &evaluator, "neutral/target", &scene)
                .expect("the DirectML read is admitted")
                .expect("admitted frame");
            assert_eq!(observed_index, frame_index);
            let execution = observation.execution.expect("the read's own evidence");
            assert_eq!(
                execution.resolved_provider,
                OcrExecutionProviderKind::Directml
            );
            observed.push(execution.fallback_observed);
        }
        assert_eq!(observed, [Some(false), Some(true)]);
        assert_eq!(provider.calls.load(Ordering::SeqCst), 2);
        assert_eq!(
            collector.stream_bindings.keys().collect::<Vec<_>>(),
            ["fixture/ocr"],
            "one binding for the target"
        );

        let report = collector
            .finish()
            .expect("the run does not fail")
            .expect("report");
        assert_eq!(report.frames_collected, 2);
        assert_eq!(report.items_collected, 1);
        assert!(report.exact_match);
    }

    #[test]
    fn post_admission_ocr_evaluates_sixteen_targets_on_each_declared_page_in_order() {
        let target_ids = ordered_target_ids();
        let values = target_ids
            .iter()
            .enumerate()
            .map(|(index, _)| format!("operator-{index:02}"))
            .collect::<Vec<_>>();
        let mut provider_observations = Vec::new();
        for page_index in 0..2 {
            for (target_index, value) in values.iter().enumerate() {
                provider_observations.push(provider_observation(
                    &format!("ordered-invocation-{page_index}-{target_index:02}"),
                    std::slice::from_ref(value),
                ));
            }
        }
        let provider = Arc::new(EvidenceProvider {
            observations: Mutex::new(VecDeque::from(provider_observations)),
            requests: Mutex::new(Vec::new()),
            calls: AtomicU32::new(0),
        });
        let evaluator = RecognitionEvaluator::with_vision_provider(
            ordered_ocr_pack(&target_ids, 16),
            Arc::new(FsAssetResolver::new(PathBuf::new())),
            provider.clone(),
        )
        .expect("ordered evaluator");
        let prepared = prepared_ordered(target_ids.clone(), values.clone());
        let scene = scene_from_frame(
            &Frame::from_pixels(
                16,
                1,
                vec![0; 16 * 3],
                PixelFormat::Rgb8,
                actingcommand_device::CaptureBackendName::FixtureSimulation,
            )
            .expect("ordered fixture frame"),
        )
        .expect("ordered fixture scene");
        let mut collector = PostAdmissionOcrCollector::new(Some(&prepared));

        assert!(
            collector
                .observe("neutral", &evaluator, "neutral/other", &scene)
                .expect("non-admitted page")
                .is_none()
        );
        assert_eq!(provider.calls.load(Ordering::SeqCst), 0);
        for (frame_index, page_label) in ["neutral/operator", "neutral/operator_end"]
            .into_iter()
            .enumerate()
        {
            let (observed_frame_index, observation) = collector
                .observe("neutral", &evaluator, page_label, &scene)
                .expect("ordered observation")
                .expect("admitted frame");
            assert_eq!(observed_frame_index, frame_index as u32);
            assert!(observation.target_id.is_none());
            let observations = observation
                .targets
                .as_ref()
                .expect("ordered target evidence");
            assert_eq!(
                observations
                    .iter()
                    .map(|observation| observation.target_id.as_str())
                    .collect::<Vec<_>>(),
                target_ids.iter().map(String::as_str).collect::<Vec<_>>()
            );
        }
        assert_eq!(provider.calls.load(Ordering::SeqCst), 32);
        assert_eq!(
            provider
                .requests
                .lock()
                .expect("ordered requests")
                .iter()
                .map(|region| region.x)
                .collect::<Vec<_>>(),
            (0..16).chain(0..16).collect::<Vec<_>>()
        );
        let report = collector.finish().expect("comparison").expect("report");
        assert_eq!(report.frames_collected, 2);
        assert_eq!(report.items_collected, 32);
        assert!(report.exact_match);
        assert!(report.target_id.is_none());
        assert_eq!(report.target_ids.as_ref(), Some(&target_ids));
        let serialized = serde_json::to_value(&report).expect("ordered report evidence");
        assert!(serialized.get("target_id").is_none());
        assert_eq!(serialized["target_ids"], json!(target_ids));
    }

    #[test]
    fn production_post_admission_ocr_without_provider_still_fails_loud() {
        let target_ids = vec!["fixture/ocr-00".to_string()];
        let evaluator = RecognitionEvaluator::with_asset_resolver(
            ordered_ocr_pack(&target_ids, 2),
            Arc::new(FsAssetResolver::new(PathBuf::new())),
        )
        .expect("provider-free evaluator");
        let prepared = prepared_ordered(target_ids, vec!["operator-00".to_string()]);
        let scene = scene_from_frame(
            &Frame::from_pixels(
                2,
                1,
                vec![0; 6],
                PixelFormat::Rgb8,
                actingcommand_device::CaptureBackendName::FixtureSimulation,
            )
            .expect("provider-free fixture frame"),
        )
        .expect("provider-free fixture scene");
        let mut collector = PostAdmissionOcrCollector::new(Some(&prepared));

        let error = collector
            .observe("neutral", &evaluator, "neutral/operator", &scene)
            .expect_err("production OCR must require its provider");

        assert_eq!(
            error.code().as_str(),
            "contained_task_post_admission_ocr_failed"
        );
        assert!(
            error
                .detail()
                .is_some_and(|detail| detail.contains("has no injected vision provider"))
        );
    }

    #[test]
    fn post_admission_ocr_page_and_target_forms_fail_closed_before_provider_access() {
        let target_ids = ordered_target_ids();
        let base = serde_json::json!({
            "page_id": "target",
            "truth_set": {"path": "truth.json", "sha256": "c".repeat(64)},
            "normalization": "trim_lowercase_v1",
            "comparison": "exact_set_v1",
            "limits": {
                "max_frames": 2,
                "max_items": 64,
                "max_string_bytes": 64,
                "max_total_bytes": 16_384,
                "max_truth_entries": 64
            },
            "outcome_key": "comparison_recorded"
        });
        let declaration = |target_fields: Value| {
            let mut value = base.clone();
            value
                .as_object_mut()
                .expect("declaration object")
                .extend(target_fields.as_object().expect("target fields").clone());
            serde_json::from_value::<PostAdmissionOcrDeclaration>(value)
        };

        declaration(json!({"target_id": "fixture/ocr"}))
            .expect("legacy target form")
            .validate()
            .expect("legacy target validation");
        declaration(json!({"target_ids": target_ids.clone()}))
            .expect("ordered target form")
            .validate()
            .expect("ordered target validation");
        for invalid in [
            json!({}),
            json!({"target_id": "fixture/ocr", "target_ids": ["fixture/ocr"]}),
            json!({"target_ids": []}),
            json!({"target_ids": ["fixture/ocr", "fixture/ocr"]}),
            json!({"target_ids": (0..33).map(|index| format!("ocr/{index}"))
                .collect::<Vec<_>>() }),
        ] {
            let declaration = declaration(invalid).expect("target form parses");
            assert_eq!(
                declaration
                    .validate()
                    .expect_err("invalid target form must fail closed")
                    .code()
                    .as_str(),
                "contained_task_post_admission_ocr_invalid"
            );
        }
        assert!(declaration(json!({"target_ids": null})).is_err());

        let page_declaration = |page_fields: Value| {
            let mut value = base.clone();
            value
                .as_object_mut()
                .expect("declaration object")
                .remove("page_id");
            value
                .as_object_mut()
                .expect("declaration object")
                .extend(page_fields.as_object().expect("page fields").clone());
            value["target_id"] = json!("fixture/ocr");
            serde_json::from_value::<PostAdmissionOcrDeclaration>(value)
        };
        page_declaration(json!({"page_id": "target"}))
            .expect("legacy page form")
            .validate()
            .expect("legacy page validation");
        page_declaration(json!({"page_ids": ["operator", "operator_end"]}))
            .expect("exact two-page form")
            .validate()
            .expect("exact two-page validation");
        for invalid in [
            json!({}),
            json!({"page_id": "operator", "page_ids": ["operator", "operator_end"]}),
            json!({"page_ids": []}),
            json!({"page_ids": ["operator"]}),
            json!({"page_ids": ["operator", "operator"]}),
            json!({"page_ids": ["operator", "operator_end", "other"]}),
            json!({"page_ids": ["operator", ""]}),
        ] {
            let declaration = page_declaration(invalid).expect("page form parses");
            assert_eq!(
                declaration
                    .validate()
                    .expect_err("invalid page form must fail closed")
                    .code()
                    .as_str(),
                "contained_task_post_admission_ocr_invalid"
            );
        }
        assert!(page_declaration(json!({"page_ids": null})).is_err());

        let control: TaskControl = serde_json::from_value(json!({
            "schema_version": CONTROL_SCHEMA,
            "package_id": "neutral.test.task",
            "execution_mode": "navigable_route",
            "game": "neutral",
            "server": "test",
            "resolution": {"width": 16, "height": 1},
            "entry_task_id": "task"
        }))
        .expect("target validation control");
        let evaluator = RecognitionEvaluator::with_asset_resolver(
            ordered_ocr_pack(&target_ids, 16),
            Arc::new(FsAssetResolver::new(PathBuf::new())),
        )
        .expect("provider-free ordered evaluator");
        for target_id in &target_ids {
            validate_post_admission_ocr_target(&control, &evaluator, target_id)
                .expect("in-bounds OCR target");
        }
        assert_eq!(
            validate_post_admission_ocr_target(&control, &evaluator, "missing")
                .expect_err("unknown target must fail closed")
                .code()
                .as_str(),
            "contained_task_post_admission_ocr_target_invalid"
        );

        let mut off_page_ids = (0..17)
            .map(|index| format!("fixture/off-page-{index:02}"))
            .collect::<Vec<_>>();
        off_page_ids[16] = "fixture/off-page".to_string();
        let off_page = RecognitionEvaluator::with_asset_resolver(
            ordered_ocr_pack(&off_page_ids, 17),
            Arc::new(FsAssetResolver::new(PathBuf::new())),
        )
        .expect("off-page evaluator remains valid in its own coordinate space");
        assert_eq!(
            validate_post_admission_ocr_target(&control, &off_page, "fixture/off-page")
                .expect_err("target outside admitted page bounds must fail closed")
                .code()
                .as_str(),
            "contained_task_post_admission_ocr_target_out_of_bounds"
        );

        let non_ocr_pack: RecognitionPack = serde_json::from_value(json!({
            "schema_version": "0.6",
            "game": "neutral",
            "server": "test",
            "coordinate_space": {"width": 16, "height": 1},
            "targets": [{
                "type": "color",
                "id": "fixture/not-ocr",
                "region": {"x": 0, "y": 0, "width": 1, "height": 1},
                "expected": [0, 0, 0]
            }]
        }))
        .expect("non-OCR pack");
        let non_ocr = RecognitionEvaluator::with_asset_resolver(
            non_ocr_pack,
            Arc::new(FsAssetResolver::new(PathBuf::new())),
        )
        .expect("non-OCR evaluator");
        assert_eq!(
            validate_post_admission_ocr_target(&control, &non_ocr, "fixture/not-ocr")
                .expect_err("non-OCR target must fail closed")
                .code()
                .as_str(),
            "contained_task_post_admission_ocr_target_invalid"
        );
    }

    #[test]
    fn post_admission_ocr_two_page_gates_are_unique_positive_and_non_ocr() {
        let target_ids = ordered_target_ids();
        let control: TaskControl = serde_json::from_value(json!({
            "schema_version": CONTROL_SCHEMA,
            "package_id": "neutral.test.task",
            "execution_mode": "navigable_route",
            "game": "neutral",
            "server": "test",
            "resolution": {"width": 16, "height": 1},
            "entry_task_id": "task"
        }))
        .expect("page-gate control");
        let pages = |entries: Value| {
            serde_json::from_value::<PageSet>(json!({
                "schema_version": "0.3",
                "pages": entries
            }))
            .expect("page set")
        };
        let good = pages(json!([
            {"id": "neutral/operator", "required": ["page/operator"]},
            {"id": "neutral/operator_end", "required": ["page/operator_end"]}
        ]));
        let page_ids = vec!["operator".to_string(), "operator_end".to_string()];
        validate_page_references(
            &control.game,
            &page_ids,
            &PageDetector::new(good.clone()).unwrap(),
        )
        .expect("each page resolves exactly once");
        validate_post_admission_ocr_page_set(&control, &good, &page_ids)
            .expect("two positive color-only page gates");

        assert_eq!(
            validate_post_admission_ocr_page_set(
                &control,
                &good,
                &["operator".to_string(), "missing".to_string()],
            )
            .expect_err("unknown page must fail closed")
            .code()
            .as_str(),
            "contained_task_post_admission_ocr_page_gate_invalid"
        );
        let duplicate = pages(json!([
            {"id": "neutral/operator", "required": ["page/operator"]},
            {"id": "neutral/operator", "required": ["page/operator"]},
            {"id": "neutral/operator_end", "required": ["page/operator_end"]}
        ]));
        assert_eq!(
            validate_post_admission_ocr_page_set(&control, &duplicate, &page_ids)
                .expect_err("duplicate page resolution must fail closed")
                .code()
                .as_str(),
            "contained_task_post_admission_ocr_page_gate_invalid"
        );
        let empty_positive = pages(json!([
            {"id": "neutral/operator", "required": []},
            {"id": "neutral/operator_end", "required": ["page/operator_end"]}
        ]));
        assert_eq!(
            validate_post_admission_ocr_page_set(&control, &empty_positive, &page_ids)
                .expect_err("each page requires a positive gate")
                .code()
                .as_str(),
            "contained_task_post_admission_ocr_page_gate_invalid"
        );
        // Workflow #396 REC-6: a page gate may use any recognition backend and name the
        // collected OCR target itself.
        let ocr_gate = pages(json!([
            {"id": "neutral/operator", "required": ["fixture/ocr-00"]},
            {"id": "neutral/operator_end", "required": ["page/operator_end"]}
        ]));
        validate_post_admission_ocr_page_set(&control, &ocr_gate, &page_ids)
            .expect("an OCR page gate naming a collected target is admitted");
        #[derive(Debug)]
        struct GateIcon(Vec<u8>);
        impl actingcommand_recognition_pack::AssetResolver for GateIcon {
            fn read_asset(
                &self,
                path: &str,
            ) -> actingcommand_recognition_pack::RecognitionPackResult<Vec<u8>> {
                assert_eq!(path, "icon.png");
                Ok(self.0.clone())
            }
        }
        let icon = Frame::from_pixels(
            1,
            1,
            vec![255, 0, 0],
            PixelFormat::Rgb8,
            actingcommand_device::CaptureBackendName::FixtureSimulation,
        )
        .unwrap()
        .png_for_artifact()
        .unwrap();
        let mut pack = ordered_ocr_pack(&target_ids, 16);
        for target in &mut pack.targets {
            if let RecognitionTarget::Ocr(target) = target {
                target.region = serde_json::from_value(json!({"mode":"template_relative","anchor_target_id":"icon","offset":{"x":0,"y":0},"width":1,"height":1})).unwrap();
            }
        }
        pack.targets.push(serde_json::from_value(json!({"type":"template","id":"icon","template_path":"icon.png","region":"full_frame","threshold":0.99})).unwrap());
        let relative =
            RecognitionEvaluator::with_asset_resolver(pack, Arc::new(GateIcon(icon))).unwrap();
        validate_post_admission_ocr_page_set(&control, &good, &page_ids).unwrap();
        for id in &target_ids {
            validate_post_admission_ocr_target(&control, &relative, id).unwrap();
        }
        let prepared = prepared_ordered(target_ids.clone(), vec!["unused".into()]);
        let mut collector = PostAdmissionOcrCollector::new(Some(&prepared));
        let scene = Scene::from_rgb8(16, 1, &[0; 48]).unwrap();
        assert!(
            collector
                .observe("neutral", &relative, "neutral/outside", &scene)
                .unwrap()
                .is_none()
        );
        assert_eq!(collector.frames_collected, 0);
    }

    #[test]
    fn schema_0_7_task_timeout_exactly_matches_the_validated_control() {
        let control = |timeout_ms: Option<u64>| {
            let mut value = json!({
                "schema_version": CONTROL_SCHEMA,
                "package_id": "neutral.test.task",
                "execution_mode": "navigable_route",
                "game": "neutral",
                "server": "test",
                "resolution": {"width": 1, "height": 1},
                "entry_task_id": "task"
            });
            if let Some(timeout_ms) = timeout_ms {
                value["timeout_ms"] = json!(timeout_ms);
            }
            serde_json::from_value::<TaskControl>(value).expect("task timeout control")
        };
        let program = |schema_version: &str, timeout_ms: Option<Value>| {
            let mut value = json!({
                "schema_version": schema_version,
                "task_id": "task",
                "game": "neutral",
                "coordinate_space": {"width": 1, "height": 1},
                "operations": []
            });
            if schema_version == "0.7" {
                value["post_admission_ocr"] = json!({
                    "page_id": "target",
                    "target_id": "fixture/ocr",
                    "truth_set": {"path": "truth.json", "sha256": "c".repeat(64)},
                    "normalization": "trim_lowercase_v1",
                    "comparison": "exact_set_v1",
                    "limits": {
                        "max_frames": 1,
                        "max_items": 1,
                        "max_string_bytes": 64,
                        "max_total_bytes": 4096,
                        "max_truth_entries": 1
                    },
                    "outcome_key": "comparison_recorded"
                });
            }
            if let Some(timeout_ms) = timeout_ms {
                value["timeout_ms"] = timeout_ms;
            }
            serde_json::from_value::<TaskProgram>(value)
        };

        let absent = program("0.7", None).expect("absent timeout program");
        absent
            .validate_task_timeout(&control(Some(5_000)), "task.json")
            .expect("absence preserves the existing control timeout");
        let bounded = program("0.7", Some(json!(300_000))).expect("bounded timeout program");
        bounded
            .validate_task_timeout(&control(Some(300_000)), "task.json")
            .expect("matching bounded timeout");
        assert_eq!(
            bounded
                .validate_task_timeout(&control(Some(299_999)), "task.json")
                .expect_err("timeout mismatch must fail closed")
                .code()
                .as_str(),
            "contained_task_program_invalid"
        );
        assert!(program("0.7", Some(Value::Null)).is_err());
        assert_eq!(
            program("0.6", Some(json!(300_000)))
                .expect("legacy timeout parses for explicit validation")
                .validate_task_timeout(&control(None), "task.json")
                .expect_err("legacy schema cannot declare task timeout")
                .code()
                .as_str(),
            "contained_task_program_invalid"
        );
        for invalid in [0, 1_800_001] {
            assert_eq!(
                control(Some(invalid))
                    .validate()
                    .expect_err("control timeout must remain bounded")
                    .code()
                    .as_str(),
                "contained_task_control_invalid"
            );
        }
    }

    #[test]
    fn schema_0_7_max_steps_exactly_matches_the_validated_control() {
        let control = |max_steps: Option<u32>| {
            let mut value = json!({
                "schema_version": CONTROL_SCHEMA,
                "package_id": "neutral.test.task",
                "execution_mode": "navigable_route",
                "game": "neutral",
                "server": "test",
                "resolution": {"width": 1, "height": 1},
                "entry_task_id": "task"
            });
            if let Some(max_steps) = max_steps {
                value["max_steps"] = json!(max_steps);
            }
            serde_json::from_value::<TaskControl>(value).expect("max-steps control")
        };
        let program = |schema_version: &str, max_steps: Option<Value>| {
            let mut value = json!({
                "schema_version": schema_version,
                "task_id": "task",
                "game": "neutral",
                "coordinate_space": {"width": 1, "height": 1},
                "operations": []
            });
            if schema_version == "0.7" {
                value["post_admission_ocr"] = json!({
                    "page_id": "target",
                    "target_id": "fixture/ocr",
                    "truth_set": {"path": "truth.json", "sha256": "c".repeat(64)},
                    "normalization": "trim_lowercase_v1",
                    "comparison": "exact_set_v1",
                    "limits": {
                        "max_frames": 1,
                        "max_items": 1,
                        "max_string_bytes": 64,
                        "max_total_bytes": 4096,
                        "max_truth_entries": 1
                    },
                    "outcome_key": "comparison_recorded"
                });
            }
            if let Some(max_steps) = max_steps {
                value["max_steps"] = max_steps;
            }
            serde_json::from_value::<TaskProgram>(value)
        };

        program("0.7", None)
            .expect("absent max steps")
            .validate_task_max_steps(&control(None), "task.json")
            .expect("absence preserves default behavior");
        for max_steps in [1_u32, 61, 1_000] {
            program("0.7", Some(json!(max_steps)))
                .expect("bounded max steps")
                .validate_task_max_steps(&control(Some(max_steps)), "task.json")
                .expect("matching bounded max steps");
        }
        assert_eq!(
            program("0.7", Some(json!(61)))
                .expect("mismatch program")
                .validate_task_max_steps(&control(Some(62)), "task.json")
                .expect_err("max-steps mismatch must fail closed")
                .code()
                .as_str(),
            "contained_task_program_invalid"
        );
        for invalid in [json!(-1), json!(1.5), json!("61"), Value::Null] {
            assert!(program("0.7", Some(invalid)).is_err());
        }
        for invalid in [0, 1_001] {
            assert_eq!(
                program("0.7", Some(json!(invalid)))
                    .expect("integer max steps")
                    .validate_task_max_steps(&control(Some(invalid)), "task.json")
                    .expect_err("out-of-range max steps must fail closed")
                    .code()
                    .as_str(),
                "contained_task_program_invalid"
            );
        }
        assert_eq!(
            program("0.6", Some(json!(61)))
                .expect("legacy max steps parses for explicit validation")
                .validate_task_max_steps(&control(Some(61)), "task.json")
                .expect_err("legacy schema cannot declare max steps")
                .code()
                .as_str(),
            "contained_task_program_invalid"
        );
    }

    #[test]
    fn stability_success_finishes_one_ocr_comparison_and_selects_the_owned_outcome() {
        struct StabilityOcrRuntime {
            frames: VecDeque<Frame>,
            last_frame: Frame,
            inputs: usize,
            traces: Vec<ContainedTaskTrace>,
        }

        impl ContainedTaskRuntime for StabilityOcrRuntime {
            type Error = &'static str;

            fn capture(&mut self) -> Result<ObservedFrame, Self::Error> {
                Ok(match self.frames.pop_front() {
                    Some(frame) => frame.into(),
                    None => self
                        .last_frame
                        .try_clone()
                        .expect("copy fixture frame")
                        .into(),
                })
            }

            fn input(
                &mut self,
                _action: InputAction,
                _frame: Option<InputFrameContext>,
            ) -> Result<(), Self::Error> {
                self.inputs += 1;
                Ok(())
            }

            fn record(&mut self, trace: ContainedTaskTrace) -> Result<(), Self::Error> {
                self.traces.push(trace);
                Ok(())
            }
        }

        let stability = serde_json::json!({
            "region": {"x": 1, "y": 0, "width": 1, "height": 1},
            "comparison": {"mode": "exact_pixels_v1", "parameters": {}},
            "consecutive_unchanged_threshold": 2,
            "max_steps": 4
        });
        let control: TaskControl = serde_json::from_value(serde_json::json!({
            "schema_version": CONTROL_SCHEMA,
            "package_id": "neutral.test.task",
            "execution_mode": "in_page_guard",
            "game": "neutral",
            "server": "test",
            "resolution": {"width": 2, "height": 1},
            "entry_task_id": "task",
            "max_steps": 4,
            "stability_termination": stability.clone()
        }))
        .expect("stability control");
        control.validate().expect("valid stability control");
        let program: TaskProgram = serde_json::from_value(serde_json::json!({
            "schema_version": "0.7",
            "task_id": "task",
            "game": "neutral",
            "server_scope": ["test"],
            "coordinate_space": {"width": 2, "height": 1},
            "scheduling_outcome": {
                "mappings": [{
                    "outcome_key": "comparison_recorded",
                    "effect": "no_designated_effect",
                    "terminal_pages": ["home"]
                }]
            },
            "post_admission_ocr": {
                "page_id": "home",
                "target_id": "fixture/ocr",
                "truth_set": {"path": "truth.json", "sha256": "c".repeat(64)},
                "normalization": "trim_lowercase_v1",
                "comparison": "exact_set_v1",
                "limits": {
                    "max_frames": 2,
                    "max_items": 500,
                    "max_string_bytes": 64,
                    "max_total_bytes": 1_000_000,
                    "max_truth_entries": 500
                },
                "outcome_key": "comparison_recorded"
            },
            "stability_termination": stability,
            "operations": [{
                "id": "swipe_once",
                "from": "home",
                "to": "home",
                "click": {"kind": "point", "x": 1, "y": 0},
                "unguarded_trusted_coordinate": true
            }]
        }))
        .expect("stability OCR program");
        validate_stability_contract(&control, &program)
            .expect("the OCR declaration owns its selected outcome");

        let provider = Arc::new(EvidenceProvider {
            observations: Mutex::new(VecDeque::from([
                provider_observation("stability-invocation-1", &["synthetic truth".to_string()]),
                provider_observation("stability-invocation-2", &["synthetic truth".to_string()]),
            ])),
            requests: Mutex::new(Vec::new()),
            calls: AtomicU32::new(0),
        });
        let pack: RecognitionPack = serde_json::from_value(serde_json::json!({
            "schema_version": "0.6",
            "game": "neutral",
            "server": "test",
            "coordinate_space": {"width": 2, "height": 1},
            "defaults": {"color_max_distance": 0.0},
            "targets": [
                {
                    "type": "color",
                    "id": "page/home",
                    "region": {"x": 0, "y": 0, "width": 1, "height": 1},
                    "expected": [255, 0, 0]
                },
                {
                    "type": "ocr",
                    "id": "fixture/ocr",
                    "region": {"x": 0, "y": 0, "width": 1, "height": 1},
                    "languages": ["en"],
                    "timeout_ms": 1000,
                    "match_mode": "exact",
                    "expected": ["unused"],
                    "case_sensitive": true,
                    "minimum_confidence": 0.0,
                    "model_ref": "PP-OCRv6_medium",
                    "model_sha256": "a".repeat(64)
                }
            ]
        }))
        .expect("stability recognition pack");
        let evaluator = RecognitionEvaluator::with_vision_provider(
            pack,
            Arc::new(FsAssetResolver::new(PathBuf::new())),
            provider.clone(),
        )
        .expect("stability evaluator");
        let page_set: PageSet = serde_json::from_value(serde_json::json!({
            "schema_version": "0.3",
            "pages": [{
                "id": "neutral/home",
                "required": ["page/home"],
                "optional": [],
                "forbidden": []
            }]
        }))
        .expect("stability page set");
        let detector = PageDetector::new(page_set).expect("stability page detector");
        detector
            .validate(&evaluator)
            .expect("stability page detector targets");
        let scheduling_outcome = program.scheduling_outcome.clone();
        let mut post_admission_ocr = prepared(vec!["synthetic truth".to_string()]);
        post_admission_ocr.declaration.page_id = Some("home".to_string());
        post_admission_ocr.page_ids = vec!["home".to_string()];
        let task = PreparedContainedTask {
            control,
            program,
            evaluator,
            detector,
            entry_page: None,
            scheduling_outcome,
            post_admission_ocr: Some(post_admission_ocr),
            post_admission_fields: None,
            entry_count: 6,
            task_count: 1,
        };
        let frame = |sample: [u8; 3]| {
            Frame::from_pixels(
                2,
                1,
                [[255, 0, 0], sample].concat(),
                PixelFormat::Rgb8,
                actingcommand_device::CaptureBackendName::FixtureSimulation,
            )
            .expect("stability frame")
        };
        let final_frame = frame([10, 10, 10]);
        let mut runtime = StabilityOcrRuntime {
            frames: VecDeque::from([
                frame([1, 1, 1]),
                final_frame.try_clone().expect("copy fixture frame"),
                final_frame.try_clone().expect("copy fixture frame"),
                final_frame.try_clone().expect("copy fixture frame"),
            ]),
            last_frame: final_frame,
            inputs: 0,
            traces: Vec::new(),
        };

        let outcome = task
            .run(&mut runtime)
            .expect("stability success with OCR selection");

        assert_eq!(outcome.outcome, TaskOutcome::Success);
        assert_eq!(outcome.executed_steps, 3);
        assert_eq!(outcome.final_page.as_deref(), Some("neutral/home"));
        assert_eq!(
            outcome.selected_scheduling_outcome.as_deref(),
            Some("comparison_recorded")
        );
        assert_eq!(runtime.inputs, 3);
        assert_eq!(provider.calls.load(Ordering::SeqCst), 2);
        assert_eq!(
            runtime
                .traces
                .iter()
                .filter(|trace| matches!(
                    trace,
                    ContainedTaskTrace::PostAdmissionOcrObservation { .. }
                ))
                .count(),
            2
        );
        assert_eq!(
            runtime
                .traces
                .iter()
                .filter(|trace| matches!(
                    trace,
                    ContainedTaskTrace::PostAdmissionOcrComparison { .. }
                ))
                .count(),
            1
        );
        assert_eq!(
            runtime
                .traces
                .iter()
                .filter(|trace| matches!(trace, ContainedTaskTrace::StabilityTerminal { .. }))
                .count(),
            1
        );
        assert_eq!(
            runtime
                .traces
                .iter()
                .filter(|trace| matches!(trace, ContainedTaskTrace::Finalizing { .. }))
                .count(),
            1
        );
    }
}

#[cfg(test)]
mod retry_wiring_tests {
    use super::*;
    use actingcommand_device::CaptureBackendName;
    use actingcommand_page_detector::PageSet;
    use actingcommand_recognition_pack::RecognitionPack;
    use serde_json::{Value, json};
    use std::collections::VecDeque;
    use std::path::PathBuf;
    use std::time::Instant;

    fn control() -> TaskControl {
        serde_json::from_value(json!({
            "schema_version": "Lab-1y.control.v1",
            "package_id": "neutral.semantic.task",
            "execution_mode": "navigable_route",
            "game": "neutral",
            "server": "test",
            "resolution": {"width": 2, "height": 1},
            "entry_task_id": "task",
            "capture_interval_ms": 1,
            "step_timeout_ms": 2
        }))
        .expect("task control")
    }

    fn operation(retry: Value, on_error: Option<&str>) -> TaskOperation {
        let mut value = json!({
            "id": "open_terminal",
            "from": "home",
            "to": "terminal",
            "click": {"kind": "point", "x": 1, "y": 0},
            "unguarded_trusted_coordinate": true
        });
        if let Value::Object(fields) = retry {
            value
                .as_object_mut()
                .expect("operation object")
                .extend(fields);
        }
        if let Some(on_error) = on_error {
            value["on_error"] = Value::String(on_error.to_string());
        }
        serde_json::from_value(value).expect("task operation")
    }

    fn scheduling_declaration(value: Value) -> SchedulingOutcomeDeclaration {
        serde_json::from_value(value).expect("scheduling outcome declaration")
    }

    #[test]
    fn scheduling_outcome_coverage_requires_only_reachable_terminal_conditions() {
        let operations = vec![operation(json!({}), None)];
        let declaration = scheduling_declaration(json!({
            "designated_operation": "open_terminal",
            "mappings": [
                {
                    "outcome_key": "effect-terminal",
                    "effect": "designated_effect_completed",
                    "terminal_pages": ["terminal"]
                },
                {
                    "outcome_key": "no-effect-terminal",
                    "effect": "no_designated_effect",
                    "terminal_pages": ["terminal"]
                }
            ]
        }));

        validate_scheduling_outcome_coverage(
            None,
            "neutral",
            &["terminal".to_owned(), "alternate".to_owned()],
            &[
                "neutral/home".to_owned(),
                "neutral/terminal".to_owned(),
                "neutral/alternate".to_owned(),
            ],
            &operations,
            &declaration,
        )
        .expect_err("every initial target is a reachable no-effect terminal");

        let incomplete = scheduling_declaration(json!({
            "designated_operation": "open_terminal",
            "mappings": [
                {
                    "outcome_key": "wrong-page",
                    "effect": "designated_effect_completed",
                    "terminal_pages": ["home"]
                },
                {
                    "outcome_key": "no-effect-terminal",
                    "effect": "no_designated_effect",
                    "terminal_pages": ["terminal"]
                }
            ]
        }));
        let error = validate_scheduling_outcome_coverage(
            None,
            "neutral",
            &["terminal".to_owned()],
            &["neutral/home".to_owned(), "neutral/terminal".to_owned()],
            &operations,
            &incomplete,
        )
        .expect_err("reachable effect terminal must be covered");
        assert_eq!(
            error.code().as_str(),
            "contained_task_outcome_declaration_incomplete"
        );

        let complete = scheduling_declaration(json!({
            "designated_operation": "open_terminal",
            "mappings": [
                {
                    "outcome_key": "effect-terminal",
                    "effect": "designated_effect_completed",
                    "terminal_pages": ["terminal"]
                },
                {
                    "outcome_key": "no-effect-terminals",
                    "effect": "no_designated_effect",
                    "terminal_pages": ["terminal", "alternate"]
                }
            ]
        }));
        validate_scheduling_outcome_coverage(
            None,
            "neutral",
            &["terminal".to_owned(), "alternate".to_owned()],
            &[
                "neutral/home".to_owned(),
                "neutral/terminal".to_owned(),
                "neutral/alternate".to_owned(),
            ],
            &operations,
            &complete,
        )
        .expect("unreachable designated-effect alternate terminal is not required");
        let detector = PageDetector::new(
            serde_json::from_value(json!({
                "schema_version":"0.6","pages":[
                    {"id":"neutral/home","required":[],"any_of":[["page/home"]]},
                    {"id":"neutral/terminal","required":["page/terminal"]}
                ]
            }))
            .unwrap(),
        )
        .unwrap();
        let mut program: TaskProgram = serde_json::from_value(json!({
            "schema_version":"0.6","task_id":"task","game":"neutral","server_scope":["test"],
            "coordinate_space":{"width":2,"height":1},"entry_page":"home","target_page":"terminal","operations":[]
        })).unwrap();
        let only_designated = scheduling_declaration(
            json!({"designated_operation":"open_terminal",
            "mappings":[{"outcome_key":"effect-terminal","effect":"designated_effect_completed","terminal_pages":["terminal"]}]}),
        );
        let required = program
            .required_home_entry_page(&control(), &detector)
            .unwrap()
            .unwrap();
        assert_eq!(required, "neutral/home");
        validate_scheduling_outcome_coverage(
            Some(&required),
            "neutral",
            &["terminal".into()],
            &detector.page_ids().map(str::to_owned).collect::<Vec<_>>(),
            &operations,
            &only_designated,
        )
        .unwrap();
        program.entry_page = Some(EntryPageDeclaration::Page("any".into()));
        assert!(
            program
                .required_home_entry_page(&control(), &detector)
                .unwrap()
                .is_none()
        );
        assert!(
            validate_scheduling_outcome_coverage(
                None,
                "neutral",
                &["terminal".into()],
                &detector.page_ids().map(str::to_owned).collect::<Vec<_>>(),
                &operations,
                &only_designated
            )
            .is_err()
        );
        program.entry_page = Some(EntryPageDeclaration::Page("neutral/home".into()));
        let no_any_of = PageDetector::new(
            serde_json::from_value(json!({
                "schema_version":"0.6","pages":[{"id":"neutral/home","required":["page/home"]}]
            }))
            .unwrap(),
        )
        .unwrap();
        assert!(
            program
                .required_home_entry_page(&control(), &no_any_of)
                .unwrap()
                .is_none()
        );
    }

    #[test]
    fn scheduling_outcome_coverage_accepts_unique_effect_and_no_effect_paths() {
        let designated = operation(json!({}), None);
        let ordinary: TaskOperation = serde_json::from_value(json!({
            "id": "ordinary_terminal",
            "from": "alternate",
            "to": "terminal",
            "click": {"kind": "point", "x": 1, "y": 0},
            "unguarded_trusted_coordinate": true
        }))
        .expect("ordinary operation");
        let declaration = scheduling_declaration(json!({
            "designated_operation": "open_terminal",
            "mappings": [
                {
                    "outcome_key": "effect-terminal",
                    "effect": "designated_effect_completed",
                    "terminal_pages": ["terminal"]
                },
                {
                    "outcome_key": "no-effect-terminal",
                    "effect": "no_designated_effect",
                    "terminal_pages": ["terminal"]
                }
            ]
        }));

        validate_scheduling_outcome_coverage(
            None,
            "neutral",
            &["terminal".to_owned()],
            &[
                "neutral/home".to_owned(),
                "neutral/alternate".to_owned(),
                "neutral/terminal".to_owned(),
            ],
            &[designated, ordinary],
            &declaration,
        )
        .expect("each mechanically reachable terminal condition has one mapping");
    }

    #[test]
    fn scheduling_outcome_coverage_uses_formal_operation_precedence() {
        let ordinary: TaskOperation = serde_json::from_value(json!({
            "id": "ordinary_terminal",
            "from": "home",
            "to": "terminal",
            "click": {"kind": "point", "x": 1, "y": 0},
            "unguarded_trusted_coordinate": true
        }))
        .expect("ordinary operation");
        let mut shadowed_designated = operation(json!({}), None);
        shadowed_designated.to = None;
        let declaration = scheduling_declaration(json!({
            "designated_operation": "open_terminal",
            "mappings": [
                {
                    "outcome_key": "effect-terminal",
                    "effect": "designated_effect_completed",
                    "terminal_pages": ["terminal"]
                },
                {
                    "outcome_key": "no-effect-terminal",
                    "effect": "no_designated_effect",
                    "terminal_pages": ["terminal"]
                }
            ]
        }));

        validate_scheduling_outcome_coverage(
            None,
            "neutral",
            &["terminal".to_owned()],
            &["neutral/home".to_owned(), "neutral/terminal".to_owned()],
            &[ordinary, shadowed_designated],
            &declaration,
        )
        .expect("a later same-page operation is unreachable under first-specific selection");
    }

    #[test]
    fn scheduling_outcome_coverage_does_not_treat_any_as_an_observable_page() {
        let designated = operation(json!({}), None);
        let fallback: TaskOperation = serde_json::from_value(json!({
            "id": "unreachable_fallback",
            "from": "any",
            "to": null,
            "click": {"kind": "point", "x": 1, "y": 0},
            "unguarded_trusted_coordinate": true
        }))
        .expect("fallback operation");
        let declaration = scheduling_declaration(json!({
            "designated_operation": "open_terminal",
            "mappings": [
                {
                    "outcome_key": "effect-terminal",
                    "effect": "designated_effect_completed",
                    "terminal_pages": ["terminal"]
                },
                {
                    "outcome_key": "no-effect-terminal",
                    "effect": "no_designated_effect",
                    "terminal_pages": ["terminal"]
                }
            ]
        }));

        validate_scheduling_outcome_coverage(
            None,
            "neutral",
            &["terminal".to_owned()],
            &["neutral/home".to_owned(), "neutral/terminal".to_owned()],
            &[designated, fallback],
            &declaration,
        )
        .expect("the fallback is shadowed across the complete observable page domain");
    }

    #[test]
    fn scheduling_outcome_coverage_canonicalizes_destination_anchors() {
        let first: TaskOperation = serde_json::from_value(json!({
            "id": "open_home",
            "from": "neutral/start",
            "to": "home",
            "click": {"kind": "point", "x": 1, "y": 0},
            "unguarded_trusted_coordinate": true
        }))
        .expect("first operation");
        let second: TaskOperation = serde_json::from_value(json!({
            "id": "open_terminal",
            "from": "neutral/home",
            "to": "terminal",
            "click": {"kind": "point", "x": 1, "y": 0},
            "unguarded_trusted_coordinate": true
        }))
        .expect("second operation");
        let complete = scheduling_declaration(json!({
            "designated_operation": "open_home",
            "mappings": [
                {
                    "outcome_key": "effect-terminal",
                    "effect": "designated_effect_completed",
                    "terminal_pages": ["neutral/terminal"]
                },
                {
                    "outcome_key": "no-effect-terminal",
                    "effect": "no_designated_effect",
                    "terminal_pages": ["neutral/terminal"]
                }
            ]
        }));
        let observable_pages = [
            "neutral/start".to_owned(),
            "neutral/home".to_owned(),
            "neutral/terminal".to_owned(),
        ];

        validate_scheduling_outcome_coverage(
            None,
            "neutral",
            &["neutral/terminal".to_owned()],
            &observable_pages,
            &[first, second],
            &complete,
        )
        .expect("short destinations resolve to the unique concrete detector page");

        let missing_reachable_terminal = scheduling_declaration(json!({
            "designated_operation": "open_home",
            "mappings": [
                {
                    "outcome_key": "wrong-effect-page",
                    "effect": "designated_effect_completed",
                    "terminal_pages": ["neutral/home"]
                },
                {
                    "outcome_key": "no-effect-terminal",
                    "effect": "no_designated_effect",
                    "terminal_pages": ["neutral/terminal"]
                }
            ]
        }));
        let error = validate_scheduling_outcome_coverage(
            None,
            "neutral",
            &["neutral/terminal".to_owned()],
            &observable_pages,
            &[
                serde_json::from_value(json!({
                    "id": "open_home",
                    "from": "neutral/start",
                    "to": "home",
                    "click": {"kind": "point", "x": 1, "y": 0},
                    "unguarded_trusted_coordinate": true
                }))
                .expect("first operation"),
                serde_json::from_value(json!({
                    "id": "open_terminal",
                    "from": "neutral/home",
                    "to": "terminal",
                    "click": {"kind": "point", "x": 1, "y": 0},
                    "unguarded_trusted_coordinate": true
                }))
                .expect("second operation"),
            ],
            &missing_reachable_terminal,
        )
        .expect_err("the concrete intermediate page must expose the reachable terminal");
        assert_eq!(
            error.code().as_str(),
            "contained_task_outcome_declaration_incomplete"
        );
    }

    #[test]
    fn scheduling_outcome_coverage_rejects_unknown_and_repeated_effect_paths() {
        let mut unknown = operation(json!({}), None);
        unknown.to = None;
        let declaration = scheduling_declaration(json!({
            "designated_operation": "open_terminal",
            "mappings": [
                {
                    "outcome_key": "effect-terminal",
                    "effect": "designated_effect_completed",
                    "terminal_pages": ["terminal"]
                },
                {
                    "outcome_key": "no-effect-terminal",
                    "effect": "no_designated_effect",
                    "terminal_pages": ["terminal"]
                }
            ]
        }));
        let error = validate_scheduling_outcome_coverage(
            None,
            "neutral",
            &["terminal".to_owned()],
            &["neutral/home".to_owned(), "neutral/terminal".to_owned()],
            &[unknown],
            &declaration,
        )
        .expect_err("mapped operation without a finite postcondition must fail admission");
        assert_eq!(
            error.code().as_str(),
            "contained_task_outcome_declaration_incomplete"
        );

        let mut cycle = operation(json!({}), None);
        cycle.to = Some(PageDeclaration::Singleton("home".to_owned()));
        let error = validate_scheduling_outcome_coverage(
            None,
            "neutral",
            &["terminal".to_owned()],
            &["neutral/home".to_owned(), "neutral/terminal".to_owned()],
            &[cycle],
            &declaration,
        )
        .expect_err("a reachable second designated effect must fail admission");
        assert_eq!(
            error.code().as_str(),
            "contained_task_outcome_declaration_incomplete"
        );
    }

    #[test]
    fn recognize_only_rejects_scheduling_outcome_at_admission() {
        let mut recognize_only = control();
        recognize_only.execution_mode = "recognize_only".to_owned();

        let error = validate_scheduling_outcome_execution_mode(&recognize_only)
            .expect_err("recognize-only has no finite declared terminal-page closure");

        assert_eq!(
            error.code().as_str(),
            "contained_task_outcome_declaration_invalid"
        );
    }

    fn omitted_policy_task(with_destination: bool, with_error_page: bool) -> PreparedContainedTask {
        let control = control();
        let mut task_operation = operation(json!({}), None);
        if !with_destination {
            task_operation.to = None;
        }
        task_operation.unguarded_trusted_coordinate = false;
        task_operation.guard = Some(
            serde_json::from_value(json!({
                "page_id": "home",
                "target_id": "guard/ready",
                "expected_rect": {"x": 1, "y": 0, "width": 1, "height": 1},
                "color_probe": "guard/ready"
            }))
            .expect("operation guard"),
        );
        task_operation
            .validate(&control, TaskOperationDefaults::default(), "0.6")
            .expect("valid omitted-policy operation");
        let program = TaskProgram {
            schema_version: "0.6".to_string(),
            task_id: "task".to_string(),
            game: "neutral".to_string(),
            server_scope: vec!["test".to_string()],
            coordinate_space: control.resolution,
            entry_page: None,
            phases: None,
            timeout_ms: None,
            max_steps: None,
            target_page: Some(PageDeclaration::Singleton("terminal".to_string())),
            error_pages: if with_error_page {
                vec!["error".to_string()]
            } else {
                Vec::new()
            },
            scheduling_outcome: None,
            post_admission_ocr: None,
            resource_readings: None,
            resource_adjustments: None,
            resource_bookings: None,
            field_lists: Default::default(),
            stability_termination: None,
            recovery: None,
            defaults: TaskOperationDefaults::default(),
            operations: vec![task_operation],
            linear_loop: None,
            again: None,
        };
        let pack: RecognitionPack = serde_json::from_value(json!({
            "schema_version": "0.3",
            "game": "neutral",
            "server": "test",
            "coordinate_space": {"width": 2, "height": 1},
            "defaults": {"color_max_distance": 0.0},
            "targets": [
                {
                    "type": "color",
                    "id": "page/home",
                    "region": {"x": 0, "y": 0, "width": 1, "height": 1},
                    "expected": [255, 0, 0]
                },
                {
                    "type": "color",
                    "id": "page/terminal",
                    "region": {"x": 0, "y": 0, "width": 1, "height": 1},
                    "expected": [0, 0, 255]
                },
                {
                    "type": "color",
                    "id": "page/alternate",
                    "region": {"x": 0, "y": 0, "width": 1, "height": 1},
                    "expected": [255, 0, 255]
                },
                {
                    "type": "color",
                    "id": "page/error",
                    "region": {"x": 0, "y": 0, "width": 1, "height": 1},
                    "expected": [255, 255, 0]
                },
                {
                    "type": "color",
                    "id": "guard/ready",
                    "region": {"x": 1, "y": 0, "width": 1, "height": 1},
                    "expected": [0, 255, 0]
                }
            ]
        }))
        .expect("recognition pack");
        let evaluator =
            RecognitionEvaluator::new(PathBuf::new(), pack).expect("recognition evaluator");
        let page_set: PageSet = serde_json::from_value(json!({
            "schema_version": "0.3",
            "pages": [
                {"id": "neutral/home", "required": ["page/home"]},
                {"id": "neutral/terminal", "required": ["page/terminal"]},
                {"id": "neutral/alternate", "required": ["page/alternate"]},
                {"id": "neutral/error", "required": ["page/error"]}
            ]
        }))
        .expect("page set");
        let detector = PageDetector::new(page_set).expect("page detector");
        detector
            .validate(&evaluator)
            .expect("page detector targets");
        PreparedContainedTask {
            control,
            program,
            evaluator,
            detector,
            entry_page: None,
            scheduling_outcome: None,
            post_admission_ocr: None,
            post_admission_fields: None,
            entry_count: 5,
            task_count: 1,
        }
    }

    // Workflow #336 PKG-S1, model M-PKG v1.1 §4.2 S1-T4: a select step whose `policy.sha256`
    // is well formed but is not the SHA-256 of the document is admitted, its document read and
    // prepared for evaluation; the pin is compared with nothing (it stays required until S2).
    #[test]
    fn s1_t4_select_policy_pin_is_not_compared_at_admission() {
        use sha2::{Digest, Sha256};
        use std::io::Write;
        let mut task = omitted_policy_task(false, false);
        let mut pack = task.evaluator.pack().clone();
        pack.schema_version = "0.7".into();
        pack.candidate_layouts = vec![
            serde_json::from_value(json!({
                "id": "choices",
                "page_id": "neutral/home",
                "kind": "fixed_slots",
                "features": [{"name": "ready", "value": "passed"}],
                "slots": [{
                    "rect": {"x": 0, "y": 0, "width": 2, "height": 1},
                    "click": {"x": 0, "y": 0, "width": 2, "height": 1},
                    "targets": {"ready": "guard/ready"}
                }]
            }))
            .expect("candidate layout"),
        ];
        task.evaluator =
            RecognitionEvaluator::new(PathBuf::new(), pack).expect("recognition evaluator");
        task.program.operations[0].select = Some(
            serde_json::from_value(json!({
                "layout_id": "choices",
                "policy": {"path": "policies/choices.json", "sha256": "b".repeat(64)}
            }))
            .expect("select declaration"),
        );
        task.program.operations[0].click = None;
        let policy = serde_json::to_vec(&json!({
            "schema_version": actingcommand_selection_policy::SELECTION_POLICY_SCHEMA_VERSION,
            "policy_id": "policy.choices",
            "applies_to": {
                "candidate_layout_id": "choices",
                "outcome_keys": {
                    "selected": "outcome.selected",
                    "empty": "outcome.empty",
                    "insufficient": "outcome.insufficient",
                    "ambiguous": "outcome.ambiguous",
                    "unknown": "outcome.unknown"
                }
            },
            "fields": [{"name": "ready", "value_type": {"type": "boolean"}}],
            "facts": [],
            "gates": [],
            "scoring": [],
            "selection": {"mode": "exactly_one", "required_count": 1},
            "tie_break": []
        }))
        .expect("policy document");
        assert_ne!(format!("{:x}", Sha256::digest(&policy)), "b".repeat(64));
        let mut zip = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
        for (path, bytes) in [
            (
                "control.json",
                br#"{"game":"neutral","server":"test","entry_task_id":"task"}"#.to_vec(),
            ),
            (
                "resources/manifest.json",
                br#"{"entry_task_id":"task"}"#.to_vec(),
            ),
            (
                "resources/operations/task/task.json",
                br#"{"task_id":"task"}"#.to_vec(),
            ),
            ("resources/operations/task/policies/choices.json", policy),
        ] {
            zip.start_file(path, zip::write::FileOptions::default())
                .expect("zip entry");
            zip.write_all(&bytes).expect("zip bytes");
        }
        let bytes = zip.finish().expect("zip").into_inner();
        let mut containment = actingcommand_pack_containment::Containment::new();
        let bundle = containment
            .load(
                &actingcommand_pack_containment::InstanceId::new("neutral-select")
                    .expect("instance"),
                &bytes,
            )
            .expect("the package is admitted");
        selection::prepare_select_steps(&mut task.program, &task.control, bundle, &task.evaluator)
            .expect("the select step is admitted with its declared pin unchecked");
        assert!(task.program.operations[0].prepared_select.is_some());
    }

    // Workflow #336 PKG-S2, model M-PKG v1.1 §4.3 S2-T7: a select step whose policy declares
    // no `sha256` is admitted, its document read and prepared for evaluation.
    #[test]
    fn s2_t7_a_select_step_without_a_policy_pin_is_admitted() {
        use std::io::Write;
        let mut task = omitted_policy_task(false, false);
        let mut pack = task.evaluator.pack().clone();
        pack.schema_version = "0.7".into();
        pack.candidate_layouts = vec![
            serde_json::from_value(json!({
                "id": "choices",
                "page_id": "neutral/home",
                "kind": "fixed_slots",
                "features": [{"name": "ready", "value": "passed"}],
                "slots": [{
                    "rect": {"x": 0, "y": 0, "width": 2, "height": 1},
                    "click": {"x": 0, "y": 0, "width": 2, "height": 1},
                    "targets": {"ready": "guard/ready"}
                }]
            }))
            .expect("candidate layout"),
        ];
        task.evaluator =
            RecognitionEvaluator::new(PathBuf::new(), pack).expect("recognition evaluator");
        task.program.operations[0].select = Some(
            serde_json::from_value(json!({
                "layout_id": "choices",
                "policy": {"path": "policies/choices.json"}
            }))
            .expect("a select declaration without a pin"),
        );
        task.program.operations[0].click = None;
        let policy = serde_json::to_vec(&json!({
            "schema_version": actingcommand_selection_policy::SELECTION_POLICY_SCHEMA_VERSION,
            "policy_id": "policy.choices",
            "applies_to": {
                "candidate_layout_id": "choices",
                "outcome_keys": {
                    "selected": "outcome.selected",
                    "empty": "outcome.empty",
                    "insufficient": "outcome.insufficient",
                    "ambiguous": "outcome.ambiguous",
                    "unknown": "outcome.unknown"
                }
            },
            "fields": [{"name": "ready", "value_type": {"type": "boolean"}}],
            "facts": [],
            "gates": [],
            "scoring": [],
            "selection": {"mode": "exactly_one", "required_count": 1},
            "tie_break": []
        }))
        .expect("policy document");
        let mut zip = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
        for (path, bytes) in [
            (
                "control.json",
                br#"{"game":"neutral","server":"test","entry_task_id":"task"}"#.to_vec(),
            ),
            (
                "resources/manifest.json",
                br#"{"entry_task_id":"task"}"#.to_vec(),
            ),
            (
                "resources/operations/task/task.json",
                br#"{"task_id":"task"}"#.to_vec(),
            ),
            ("resources/operations/task/policies/choices.json", policy),
        ] {
            zip.start_file(path, zip::write::FileOptions::default())
                .expect("zip entry");
            zip.write_all(&bytes).expect("zip bytes");
        }
        let bytes = zip.finish().expect("zip").into_inner();
        let mut containment = actingcommand_pack_containment::Containment::new();
        let bundle = containment
            .load(
                &actingcommand_pack_containment::InstanceId::new("neutral-select")
                    .expect("instance"),
                &bytes,
            )
            .expect("the package is admitted");
        selection::prepare_select_steps(&mut task.program, &task.control, bundle, &task.evaluator)
            .expect("the select step is admitted without a pin");
        assert!(task.program.operations[0].prepared_select.is_some());
    }

    #[test]
    fn pre_execution_guard_passes_when_page_and_target_match() {
        let mut task = omitted_policy_task(false, false);
        let observation = PageObservation {
            sample_scenes: Vec::new(),
            sampling: None,
            input_context: None,
            page_label: "neutral/home".to_owned(),
            scene: scene_from_frame(&page_frame("home")).expect("scene"),
            stability_sample: None,
            captured_at: SystemTime::UNIX_EPOCH,
            frame_started: Instant::now(),
            display_map: display_gate::identity_for_test(2, 1),
        };
        let mut runtime = ScriptedRuntime::new("home");
        let (outcome, target) = task.program.operations[0]
            .guard_outcome(
                &task.control,
                &observation,
                &task.evaluator,
                &mut runtime,
                None,
            )
            .expect("guard evaluation");
        assert_eq!(
            outcome,
            ContainedTaskGuardOutcome::Passed {
                page_label: "neutral/home".to_owned(),
                target_id: "guard/ready".to_owned(),
                target_kind: "color".to_owned(),
            }
        );
        let target = target.expect("guard target");
        assert!(target.passed);
        assert_eq!(target.id, "guard/ready");
        // The same pre-input specification covers the complete sampled select budget.
        let mut pack = task.evaluator.pack().clone();
        pack.schema_version = "0.7".into();
        pack.targets[0] = serde_json::from_value(json!({
            "type":"ocr","id":"page/home","region":{"x":0,"y":0,"width":1,"height":1},
            "languages":["en"],"timeout_ms":2000,"match_mode":"exact","expected":["ready"],
            "case_sensitive":true,"minimum_confidence":0.8,"model_ref":"PP-OCRv6_medium","model_sha256":"a".repeat(64)
        })).unwrap();
        let RecognitionTarget::Ocr(mut candidate) = pack.targets[0].clone() else {
            unreachable!()
        };
        candidate.id = "candidate/name".into();
        pack.targets.push(RecognitionTarget::Ocr(candidate));
        pack.target_consensus.insert(
            "page/home".into(),
            serde_json::from_value(json!({"samples":[{}, {"dx":1}],"k":2})).unwrap(),
        );
        pack.candidate_layouts = vec![serde_json::from_value(json!({
            "id":"choices","page_id":"neutral/home","kind":"fixed_slots",
            "features":[{"name":"business_id","value":"identity","identity":{"entries":[{"id":"known","aliases":["ready"]}],"recognition":{"kind":"ocr_aliases","max_distance":1,"minimum_margin":1,"minimum_confidence_milli":800}},"consensus":{"samples":[{}, {"dx":1}],"aggregate":{"kind":"majority","k":2}}}],
            "slots":[{"rect":{"x":0,"y":0,"width":2,"height":1},"click":{"x":0,"y":0,"width":2,"height":1},"targets":{"business_id":"candidate/name"}}]
        })).unwrap()];
        task.program.operations[0].select = Some(serde_json::from_value(json!({"layout_id":"choices","policy":{"path":"policies/choices.json","sha256":"b".repeat(64)}})).unwrap());
        task.program.operations[0].click = None;
        task.control.step_timeout_ms = Some(10_000);
        task.evaluator = RecognitionEvaluator::new(PathBuf::new(), pack.clone()).unwrap();
        let required = selection::sampling_budget_ms(
            &task.program.operations[0],
            &task.evaluator,
            &task.detector,
        )
        .unwrap()
        .unwrap();
        assert_eq!(
            required, 12_000,
            "two candidate projections plus the fresh page predicate"
        );
        assert!(required > task.control.step_timeout().milliseconds);
        pack.candidate_layouts[0].sample_interval_ms = 10;
        pack.candidate_layouts[0].features[0]
            .consensus
            .as_mut()
            .unwrap()
            .samples[1] = actingcommand_recognition_pack::CandidateSampleVariant {
            frame: 1,
            ..Default::default()
        };
        task.evaluator = RecognitionEvaluator::new(PathBuf::new(), pack).unwrap();
        assert_eq!(
            selection::sampling_budget_ms(
                &task.program.operations[0],
                &task.evaluator,
                &task.detector
            )
            .unwrap(),
            Some(20_020),
            "each H1/H2 added frame recognizes pages and retains its declared wait"
        );
    }

    #[test]
    fn pre_execution_guard_rejects_changed_execution_page() {
        let task = omitted_policy_task(false, false);
        let observation = PageObservation {
            sample_scenes: Vec::new(),
            sampling: None,
            input_context: None,
            page_label: "neutral/terminal".to_owned(),
            scene: scene_from_frame(&page_frame("terminal")).expect("scene"),
            stability_sample: None,
            captured_at: SystemTime::UNIX_EPOCH,
            frame_started: Instant::now(),
            display_map: display_gate::identity_for_test(2, 1),
        };
        assert!(
            task.evaluator
                .evaluate_target(&observation.scene, "guard/ready")
                .expect("target")
                .passed
        );
        let mut runtime = ScriptedRuntime::new("terminal");
        let Err(ContainedTaskRunError::Task(error)) = task.program.operations[0].guard_outcome(
            &task.control,
            &observation,
            &task.evaluator,
            &mut runtime,
            None,
        ) else {
            panic!("changed page must fail");
        };
        assert_eq!(error.code().as_str(), "contained_task_guard_refused");
        assert_eq!(
            error.detail(),
            Some("operation=open_terminal expected_page=home observed_page=neutral/terminal")
        );
    }

    #[test]
    fn pre_execution_guard_allows_any_page_guard_when_target_matches() {
        let mut task = omitted_policy_task(false, false);
        task.program.operations[0].from = "any".to_owned();
        task.program.operations[0]
            .guard
            .as_mut()
            .expect("guard")
            .page_id = "any".to_owned();
        let observation = PageObservation {
            sample_scenes: Vec::new(),
            sampling: None,
            input_context: None,
            page_label: "neutral/terminal".to_owned(),
            scene: scene_from_frame(&page_frame("terminal")).expect("scene"),
            stability_sample: None,
            captured_at: SystemTime::UNIX_EPOCH,
            frame_started: Instant::now(),
            display_map: display_gate::identity_for_test(2, 1),
        };
        let mut runtime = ScriptedRuntime::new("terminal");
        let (outcome, target) = task.program.operations[0]
            .guard_outcome(
                &task.control,
                &observation,
                &task.evaluator,
                &mut runtime,
                None,
            )
            .expect("guard evaluation");
        assert_eq!(
            outcome,
            ContainedTaskGuardOutcome::Passed {
                page_label: "neutral/terminal".to_owned(),
                target_id: "guard/ready".to_owned(),
                target_kind: "color".to_owned(),
            }
        );
        let target = target.expect("guard target");
        assert!(target.passed);
        assert_eq!(target.id, "guard/ready");
    }

    #[test]
    fn pre_execution_guard_rejects_target_mismatch_on_same_page() {
        let task = omitted_policy_task(false, false);
        let mut frame = page_frame("home");
        frame.pixels[3..6].fill(0);
        let observation = PageObservation {
            sample_scenes: Vec::new(),
            sampling: None,
            input_context: None,
            page_label: "neutral/home".to_owned(),
            scene: scene_from_frame(&frame).expect("scene"),
            stability_sample: None,
            captured_at: SystemTime::UNIX_EPOCH,
            frame_started: Instant::now(),
            display_map: display_gate::identity_for_test(2, 1),
        };
        let mut runtime = ScriptedRuntime::new("home");
        let Err(ContainedTaskRunError::Task(error)) = task.program.operations[0].guard_outcome(
            &task.control,
            &observation,
            &task.evaluator,
            &mut runtime,
            None,
        ) else {
            panic!("target mismatch must fail");
        };
        assert_eq!(error.code().as_str(), "contained_task_guard_refused");
        assert_eq!(
            error.detail(),
            Some("operation=open_terminal target=guard/ready")
        );
    }
    fn page_frame(page: &str) -> Frame {
        let page_color = match page {
            "home" => [255, 0, 0],
            "terminal" => [0, 0, 255],
            "alternate" => [255, 0, 255],
            "error" => [255, 255, 0],
            _ => panic!("unknown fixture page"),
        };
        Frame::from_pixels(
            2,
            1,
            [page_color, [0, 255, 0]].concat(),
            PixelFormat::Rgb8,
            CaptureBackendName::FixtureSimulation,
        )
        .expect("fixture frame")
    }

    fn unrecognized_frame() -> Frame {
        Frame::from_pixels(
            2,
            1,
            [0, 0, 0, 0, 255, 0].to_vec(),
            PixelFormat::Rgb8,
            CaptureBackendName::FixtureSimulation,
        )
        .expect("unrecognized fixture frame")
    }

    pub(super) struct ScriptedRuntime {
        pub(super) frames: VecDeque<Frame>,
        pub(super) last_frame: Frame,
        pub(super) captures: usize,
        pub(super) inputs: usize,
        pub(super) progress: Vec<u32>,
        pub(super) traces: Vec<ContainedTaskTrace>,
    }

    impl ScriptedRuntime {
        fn new(after_effect_page: &str) -> Self {
            Self::from_pages("home", after_effect_page)
        }

        fn from_pages(initial_page: &str, after_effect_page: &str) -> Self {
            let last_frame = page_frame(after_effect_page);
            Self {
                frames: [
                    page_frame(initial_page),
                    last_frame.try_clone().expect("copy fixture frame"),
                ]
                .into(),
                last_frame,
                captures: 0,
                inputs: 0,
                progress: Vec::new(),
                traces: Vec::new(),
            }
        }
    }

    impl ContainedTaskRuntime for ScriptedRuntime {
        type Error = &'static str;

        fn update_run_progress(&mut self, executed_steps: u32) {
            self.progress.push(executed_steps);
        }

        fn capture(&mut self) -> Result<ObservedFrame, Self::Error> {
            self.captures += 1;
            Ok(match self.frames.pop_front() {
                Some(frame) => frame.into(),
                None => self
                    .last_frame
                    .try_clone()
                    .expect("copy fixture frame")
                    .into(),
            })
        }

        fn input(
            &mut self,
            _action: InputAction,
            _frame: Option<InputFrameContext>,
        ) -> Result<(), Self::Error> {
            self.inputs += 1;
            Ok(())
        }

        fn record(&mut self, trace: ContainedTaskTrace) -> Result<(), Self::Error> {
            self.traces.push(trace);
            Ok(())
        }
    }

    #[test]
    fn independent_max_steps_stops_the_no_end_path_at_61_instead_of_default_100() {
        let run_to_scheduler =
            |task: &PreparedContainedTask, runtime: &mut ScriptedRuntime| match task
                .run(runtime)
                .expect_err("no-end path must pause")
            {
                ContainedTaskRunError::Task(error) => error,
                ContainedTaskRunError::Boundary(error)
                | ContainedTaskRunError::NonfatalOperation(error) => {
                    panic!("unexpected fixture boundary error: {error}")
                }
            };

        let mut bounded = omitted_policy_task(false, false);
        bounded.program.schema_version = "0.7".to_string();
        bounded.program.max_steps = Some(61);
        bounded.control.max_steps = Some(61);
        bounded
            .program
            .validate_task_max_steps(&bounded.control, "task.json")
            .expect("exact source/control max-steps binding");
        let mut bounded_runtime = ScriptedRuntime::new("home");
        assert_eq!(
            run_to_scheduler(&bounded, &mut bounded_runtime)
                .code()
                .as_str(),
            "contained_task_step_budget_exhausted"
        );
        assert_eq!(bounded_runtime.inputs, 61);
        assert_eq!(
            bounded_runtime
                .traces
                .iter()
                .filter(|trace| matches!(trace, ContainedTaskTrace::StepFinished { .. }))
                .count(),
            61
        );

        let default = omitted_policy_task(false, false);
        let mut default_runtime = ScriptedRuntime::new("home");
        assert_eq!(
            run_to_scheduler(&default, &mut default_runtime)
                .code()
                .as_str(),
            "contained_task_step_budget_exhausted"
        );
        assert_eq!(default_runtime.inputs, DEFAULT_MAX_STEPS as usize);
    }

    // PHASED-ROUTE-v1 specification: same-page return, one effect and shared step budget.
    #[test]
    fn phased_home_route_isolates_operations_and_keeps_one_run_budget() {
        let mut task = omitted_policy_task(true, false);
        let phases: Vec<TaskPhase> = serde_json::from_value(json!([
            {"id":"depart","operations":["depart"],"target_pages":["terminal"]},
            {"id":"business","operations":["submit","observe_result"],"target_pages":["terminal"]},
            {"id":"return","operations":["return"],"target_pages":["home"]}
        ]))
        .unwrap();
        task.control.schema_version = PHASED_CONTROL_SCHEMA.to_owned();
        task.control.phases = Some(phases.clone());
        task.control.max_steps = Some(4);
        task.program.schema_version = "0.9".to_owned();
        task.program.phases = Some(phases.clone());
        task.program.target_page = Some(PageDeclaration::Singleton("home".to_owned()));
        task.program.operations = [
            ("depart", "home", "terminal"),
            ("submit", "terminal", "alternate"),
            ("observe_result", "alternate", "terminal"),
            ("return", "terminal", "home"),
        ]
        .into_iter()
        .map(|(id, from, to)| {
            let mut operation = operation(json!({"retryable":false}), None);
            operation.id = id.to_owned();
            operation.from = from.to_owned();
            operation.to = Some(PageDeclaration::Singleton(to.to_owned()));
            operation
        })
        .collect();
        let declaration = scheduling_declaration(
            json!({"designated_operation":"submit","mappings":[
            {"outcome_key":"returned","effect":"designated_effect_completed","terminal_pages":["home"]}]}),
        );
        task.program.scheduling_outcome = Some(declaration.clone());
        let graph = task
            .program
            .operations
            .iter()
            .map(|operation| actingcommand_contract::TaskPhaseOperation {
                id: &operation.id,
                from: &operation.from,
                destinations: operation.destination_pages().unwrap(),
                retryable: false,
                may_be_passed_over: false,
                on_empty_key: None,
                on_empty_passed_over_key: None,
                max_runs: None,
                on_guard_refused_key: None,
                on_timeout_key: None,
            })
            .collect::<Vec<_>>();
        actingcommand_contract::validate_phased_route(
            "neutral",
            &[TaskPhaseEntry {
                phase: 0,
                page: "home",
            }],
            &phases,
            &["home".to_owned()],
            &graph,
            &declaration,
        )
        .unwrap();
        let mut repeated = phases.clone();
        repeated[2].operations.insert(0, "submit".to_owned());
        assert_eq!(
            actingcommand_contract::validate_phased_route(
                "neutral",
                &[TaskPhaseEntry {
                    phase: 0,
                    page: "home",
                }],
                &repeated,
                &["home".to_owned()],
                &graph,
                &declaration
            )
            .map_err(|code| code.as_str()),
            Err("task_phases_designated_effect_repeated")
        );
        let mut runtime = ScriptedRuntime::new("home");
        runtime.frames = ["home", "terminal", "alternate", "terminal", "home"]
            .map(page_frame)
            .into();
        let result = task.run(&mut runtime).unwrap();
        assert_eq!(result.final_page.as_deref(), Some("neutral/home"));
        assert_eq!(result.executed_steps, 4);
        assert_eq!(runtime.progress, [0, 1, 2, 3, 4]);
        assert_eq!(runtime.inputs, 4);
        let starts = runtime
            .traces
            .iter()
            .filter_map(|trace| match trace {
                ContainedTaskTrace::StepStarted {
                    operation_label,
                    phase: Some(phase),
                    ..
                } => Some((operation_label.as_str(), phase.index)),
                _ => None,
            })
            .collect::<Vec<_>>();
        assert_eq!(
            starts,
            [
                ("depart", 0),
                ("submit", 1),
                ("observe_result", 1),
                ("return", 2)
            ]
        );
        assert_eq!(
            runtime
                .traces
                .iter()
                .filter(|trace| matches!(
                    trace,
                    ContainedTaskTrace::StepFinished {
                        phase: Some(TaskPhaseEvidence {
                            completed: true,
                            ..
                        }),
                        ..
                    }
                ))
                .count(),
            3
        );
        assert_eq!(runtime.traces.iter().filter(|trace| matches!(trace, ContainedTaskTrace::EffectCompleted { operation_label, .. } if operation_label == "submit")).count(), 1);
        task.control.max_steps = Some(3);
        let mut limited = ScriptedRuntime::new("home");
        limited.frames = ["home", "terminal", "alternate", "terminal", "home"]
            .map(page_frame)
            .into();
        assert!(
            matches!(task.run(&mut limited), Err(ContainedTaskRunError::Task(error)) if error.code().as_str() == "contained_task_step_budget_exhausted")
        );
        assert_eq!(limited.inputs, 3);
        assert_eq!(limited.progress, [0, 1, 2, 3]);
    }

    // PHASED-ROUTE-v1 specification: the existing total timer bounds inner polling.
    #[test]
    fn postcondition_wait_expires_at_total_deadline_without_another_input() {
        let mut task = omitted_policy_task(true, false);
        task.control.timeout_ms = Some(50);
        task.program.operations[0].expect_after = Some(
            serde_json::from_value(json!({"page_id":"terminal","timeout_ms":500,"interval_ms":1}))
                .unwrap(),
        );
        let mut runtime = ScriptedRuntime::new("home");
        let started = Instant::now();
        let Err(ContainedTaskRunError::Task(error)) = task.run(&mut runtime) else {
            panic!("expected task deadline failure")
        };
        assert_eq!(error.code().as_str(), "contained_task_timeout");
        let timing = error.timing().expect("owner timing decision");
        assert_eq!(timing.scope, TaskTimingScope::Task);
        assert_eq!(timing.stage, TaskTimingStage::Postcondition);
        assert_eq!(timing.limit_ms, 50);
        assert!(timing.elapsed_ms >= timing.limit_ms);
        assert_eq!(timing.required_delay_ms, None);
        assert!(started.elapsed() < Duration::from_millis(400));
        assert_eq!(runtime.inputs, 1);
        assert_eq!(runtime.progress, [0, 1]);
        assert_eq!(
            runtime
                .traces
                .iter()
                .filter(|trace| matches!(trace, ContainedTaskTrace::EffectCompleted { .. }))
                .count(),
            1
        );
        assert!(
            !runtime
                .traces
                .iter()
                .any(|trace| matches!(trace, ContainedTaskTrace::StepFinished { .. }))
        );
    }

    struct TimingRuntime {
        inner: ScriptedRuntime,
        captures_at: Vec<Instant>,
        effects_completed_at: Vec<Instant>,
    }

    impl TimingRuntime {
        fn new(inner: ScriptedRuntime) -> Self {
            Self {
                inner,
                captures_at: Vec::new(),
                effects_completed_at: Vec::new(),
            }
        }
    }

    impl ContainedTaskRuntime for TimingRuntime {
        type Error = &'static str;

        fn capture(&mut self) -> Result<ObservedFrame, Self::Error> {
            self.captures_at.push(Instant::now());
            self.inner.capture()
        }

        fn input(
            &mut self,
            action: InputAction,
            _frame: Option<InputFrameContext>,
        ) -> Result<(), Self::Error> {
            self.inner.input(action, _frame)
        }

        fn record(&mut self, trace: ContainedTaskTrace) -> Result<(), Self::Error> {
            let effect_completed = matches!(&trace, ContainedTaskTrace::EffectCompleted { .. });
            self.inner.record(trace)?;
            if effect_completed {
                self.effects_completed_at.push(Instant::now());
            }
            Ok(())
        }
    }

    fn run_omitted_policy(
        with_destination: bool,
        with_error_page: bool,
        after_effect_page: &str,
    ) -> (
        Result<ContainedTaskOutcome, ContainedTaskRunError<&'static str>>,
        ScriptedRuntime,
    ) {
        let task = omitted_policy_task(with_destination, with_error_page);
        let mut runtime = ScriptedRuntime::new(after_effect_page);
        let result = task.run(&mut runtime);
        (result, runtime)
    }

    fn assert_single_effect(runtime: &ScriptedRuntime) {
        assert_eq!(runtime.inputs, 1);
        assert_eq!(
            runtime
                .traces
                .iter()
                .filter(|trace| matches!(trace, ContainedTaskTrace::EffectIntent { .. }))
                .count(),
            1
        );
        assert_eq!(
            runtime
                .traces
                .iter()
                .filter(|trace| matches!(trace, ContainedTaskTrace::EffectCompleted { .. }))
                .count(),
            1
        );
    }

    fn assert_closed_effect_attempts(runtime: &ScriptedRuntime, attempts: usize) {
        let sequence = runtime
            .traces
            .iter()
            .filter_map(|trace| match trace {
                ContainedTaskTrace::StepStarted { .. } => Some("step_started"),
                ContainedTaskTrace::EffectIntent { .. } => Some("effect_intent"),
                ContainedTaskTrace::EffectCompleted { .. } => Some("effect_completed"),
                ContainedTaskTrace::StepFinished { .. } => Some("step_finished"),
                _ => None,
            })
            .collect::<Vec<_>>();
        assert_eq!(
            sequence,
            [
                "step_started",
                "effect_intent",
                "effect_completed",
                "step_finished",
            ]
            .repeat(attempts)
        );
    }

    fn assert_page_confirmation_failed(
        result: Result<ContainedTaskOutcome, ContainedTaskRunError<&'static str>>,
        after_page: &str,
    ) {
        let error = match result.expect_err("destination confirmation must fail") {
            ContainedTaskRunError::Task(error) => error,
            ContainedTaskRunError::Boundary(error)
            | ContainedTaskRunError::NonfatalOperation(error) => {
                panic!("unexpected fixture boundary error: {error}")
            }
        };
        assert_eq!(error.code().as_str(), "page_confirmation_failed");
        if after_page == "error" {
            assert_eq!(error.timing(), None, "an error page is not a timeout");
        } else {
            let timing = error.timing().expect("postcondition wait expired");
            assert_eq!(timing.scope, TaskTimingScope::Postcondition);
            assert_eq!(timing.stage, TaskTimingStage::Postcondition);
            assert!(timing.elapsed_ms >= timing.limit_ms);
            assert_eq!(timing.required_delay_ms, None);
        }
        assert!(
            error
                .detail()
                .is_some_and(|detail| detail.contains(&format!("after_page=neutral/{after_page}")))
        );
    }

    #[test]
    fn omitted_policy_destination_reached_succeeds_after_fresh_observation() {
        let (result, runtime) = run_omitted_policy(true, false, "terminal");
        let outcome = result.expect("reached destination");

        assert_eq!(outcome.outcome, TaskOutcome::Success);
        assert_eq!(outcome.final_page.as_deref(), Some("neutral/terminal"));
        assert_single_effect(&runtime);
        assert_closed_effect_attempts(&runtime, 1);
    }

    #[test]
    fn post_delay_is_bounded_and_parse_overflow_fails_closed() {
        let task_control = control();
        let omitted = operation(json!({}), None);
        assert_eq!(omitted.post_delay_ms, None);
        omitted
            .validate(&task_control, TaskOperationDefaults::default(), "0.6")
            .expect("omitted post delay preserves existing admission");

        for invalid in [0, MAX_POST_DELAY_MS + 1, u64::MAX] {
            let mut operation = operation(json!({}), None);
            operation.post_delay_ms = Some(invalid);
            assert_eq!(
                operation
                    .validate(&task_control, TaskOperationDefaults::default(), "0.6")
                    .expect_err("invalid post delay must fail admission")
                    .code()
                    .as_str(),
                "contained_task_operation_invalid"
            );
        }

        assert!(
            serde_json::from_str::<TaskOperation>(
                r#"{
                    "id":"open_terminal",
                    "from":"home",
                    "to":"terminal",
                    "click":{"kind":"point","x":1,"y":0},
                    "post_delay_ms":18446744073709551616,
                    "unguarded_trusted_coordinate":true
                }"#,
            )
            .is_err(),
            "a value outside u64 must fail during admission parsing"
        );
    }

    #[test]
    fn post_delay_precedes_each_same_page_postcondition_capture() {
        const DELAY_MS: u64 = 20;
        let mut task = stability_task(1, 2);
        task.control.timeout_ms = Some(500);
        task.program.operations[0].to = Some(PageDeclaration::Singleton("home".to_string()));
        task.program.operations[0].post_delay_ms = Some(DELAY_MS);
        let inner = stability_runtime(vec![
            stability_frame([10, 10, 10]),
            stability_frame([10, 10, 10]),
            stability_frame([10, 10, 10]),
        ]);
        let mut runtime = TimingRuntime::new(inner);

        let outcome = task.run(&mut runtime).expect("same-page stability success");

        assert_eq!(outcome.outcome, TaskOutcome::Success);
        assert_eq!(runtime.inner.inputs, 2);
        assert_eq!(runtime.effects_completed_at.len(), 2);
        assert_eq!(runtime.captures_at.len(), 3);
        for (effect_completed_at, capture_at) in runtime
            .effects_completed_at
            .iter()
            .zip(runtime.captures_at.iter().skip(1))
        {
            assert!(
                capture_at.duration_since(*effect_completed_at) >= Duration::from_millis(DELAY_MS),
                "same-page capture occurred before its post-input delay"
            );
        }
    }

    #[test]
    fn post_delay_applies_once_before_a_polling_postcondition() {
        const DELAY_MS: u64 = 200;
        let mut task = omitted_policy_task(true, false);
        task.control.timeout_ms = Some(350);
        task.control.step_timeout_ms = Some(40);
        task.program.operations[0].post_delay_ms = Some(DELAY_MS);
        let terminal = page_frame("terminal");
        let inner = ScriptedRuntime {
            frames: [
                page_frame("home"),
                unrecognized_frame(),
                terminal.try_clone().expect("copy fixture frame"),
            ]
            .into(),
            last_frame: terminal,
            captures: 0,
            inputs: 0,
            progress: Vec::new(),
            traces: Vec::new(),
        };
        let mut runtime = TimingRuntime::new(inner);

        let outcome = task
            .run(&mut runtime)
            .expect("one post-input delay must leave time for bounded polling");

        assert_eq!(outcome.final_page.as_deref(), Some("neutral/terminal"));
        assert_eq!(runtime.inner.inputs, 1);
        assert_eq!(runtime.effects_completed_at.len(), 1);
        assert_eq!(runtime.captures_at.len(), 3);
        assert!(
            runtime.captures_at[1].duration_since(runtime.effects_completed_at[0])
                >= Duration::from_millis(DELAY_MS)
        );
    }

    #[test]
    fn post_delay_timeout_and_failed_input_stop_before_post_capture() {
        let mut timed_out = omitted_policy_task(true, false);
        timed_out.control.timeout_ms = Some(20);
        timed_out.program.operations[0].post_delay_ms = Some(50);
        let mut timeout_runtime = ScriptedRuntime::new("terminal");
        let timeout = match timed_out
            .run(&mut timeout_runtime)
            .expect_err("insufficient delay budget must fail")
        {
            ContainedTaskRunError::Task(error) => error,
            ContainedTaskRunError::Boundary(error)
            | ContainedTaskRunError::NonfatalOperation(error) => {
                panic!("unexpected fixture boundary error: {error}")
            }
        };
        assert_eq!(timeout.code().as_str(), "contained_task_timeout");
        let timing = timeout.timing().expect("insufficient delay facts");
        assert_eq!(timing.scope, TaskTimingScope::Task);
        assert_eq!(timing.stage, TaskTimingStage::PostInputDelay);
        assert_eq!(timing.limit_ms, 20);
        assert_eq!(timing.required_delay_ms, Some(50));
        assert!(
            timing.required_delay_ms.unwrap() >= timing.limit_ms.saturating_sub(timing.elapsed_ms)
        );
        assert_eq!(timeout_runtime.inputs, 1);
        assert_eq!(timeout_runtime.captures, 1);
        assert_eq!(
            timeout_runtime
                .traces
                .iter()
                .filter(|trace| matches!(trace, ContainedTaskTrace::EffectCompleted { .. }))
                .count(),
            1
        );

        struct FailingInputRuntime {
            inner: ScriptedRuntime,
            input_attempts: usize,
        }

        impl ContainedTaskRuntime for FailingInputRuntime {
            type Error = &'static str;

            fn capture(&mut self) -> Result<ObservedFrame, Self::Error> {
                self.inner.capture()
            }

            fn input(
                &mut self,
                _action: InputAction,
                _frame: Option<InputFrameContext>,
            ) -> Result<(), Self::Error> {
                self.input_attempts += 1;
                Err("injected input failure")
            }

            fn record(&mut self, trace: ContainedTaskTrace) -> Result<(), Self::Error> {
                self.inner.record(trace)
            }
        }

        let mut failed = omitted_policy_task(true, false);
        failed.program.operations[0].post_delay_ms = Some(50);
        let mut failed_runtime = FailingInputRuntime {
            inner: ScriptedRuntime::new("terminal"),
            input_attempts: 0,
        };
        assert!(matches!(
            failed.run(&mut failed_runtime),
            Err(ContainedTaskRunError::Boundary("injected input failure"))
        ));
        assert_eq!(failed_runtime.input_attempts, 1);
        assert_eq!(failed_runtime.inner.captures, 1);
        assert!(
            !failed_runtime
                .inner
                .traces
                .iter()
                .any(|trace| matches!(trace, ContainedTaskTrace::EffectCompleted { .. }))
        );
    }

    #[test]
    fn destination_without_expect_after_uses_the_configured_bounded_wait() {
        let mut task = omitted_policy_task(true, false);
        task.control.step_timeout_ms = Some(50);
        assert!(task.program.operations[0].expect_after.is_none());
        let terminal = page_frame("terminal");
        let mut runtime = ScriptedRuntime {
            frames: [
                page_frame("home"),
                page_frame("home"),
                terminal.try_clone().expect("copy fixture frame"),
            ]
            .into(),
            last_frame: terminal,
            captures: 0,
            inputs: 0,
            progress: Vec::new(),
            traces: Vec::new(),
        };

        let outcome = task
            .run(&mut runtime)
            .expect("bounded wait must observe the later destination");

        assert_eq!(outcome.final_page.as_deref(), Some("neutral/terminal"));
        assert_eq!(runtime.captures, 3);
        assert_single_effect(&runtime);
        assert_closed_effect_attempts(&runtime, 1);
    }

    #[test]
    fn omitted_policy_unchanged_page_fails_once_without_retry() {
        let (result, runtime) = run_omitted_policy(true, false, "home");

        assert_page_confirmation_failed(result, "home");
        assert_single_effect(&runtime);
        assert_closed_effect_attempts(&runtime, 1);
    }

    #[test]
    fn omitted_policy_declared_error_page_fails_once_without_recovery() {
        let (result, runtime) = run_omitted_policy(true, true, "error");

        assert_page_confirmation_failed(result, "error");
        assert_single_effect(&runtime);
        assert_closed_effect_attempts(&runtime, 1);
    }

    #[test]
    fn omitted_policy_without_destination_preserves_direct_success() {
        let (result, runtime) = run_omitted_policy(false, false, "terminal");
        let outcome = result.expect("operation without destination");

        assert_eq!(outcome.outcome, TaskOutcome::Success);
        assert_eq!(outcome.final_page.as_deref(), Some("neutral/terminal"));
        assert_single_effect(&runtime);
        assert_closed_effect_attempts(&runtime, 1);
    }

    #[test]
    fn destination_set_accepts_each_declared_fresh_page() {
        for destination in ["terminal", "alternate"] {
            let mut task = omitted_policy_task(true, false);
            task.program.operations[0].to = Some(PageDeclaration::Set(vec![
                "terminal".to_string(),
                "alternate".to_string(),
            ]));
            task.program.target_page = Some(PageDeclaration::Set(vec![
                "terminal".to_string(),
                "alternate".to_string(),
            ]));
            let mut runtime = ScriptedRuntime::new(destination);
            let outcome = task.run(&mut runtime).expect("declared destination");

            assert_eq!(
                outcome.final_page.as_deref(),
                Some(format!("neutral/{destination}").as_str())
            );
            assert_single_effect(&runtime);
        }
    }

    #[test]
    fn expect_after_is_the_canonical_postcondition_when_to_is_null() {
        let mut task = omitted_policy_task(true, false);
        let operation = &mut task.program.operations[0];
        operation.to = None;
        operation.expect_after = Some(
            serde_json::from_value(json!({
                "page_id": ["terminal", "alternate"],
                "timeout_ms": 2,
                "interval_ms": 1
            }))
            .expect("expect_after"),
        );
        task.program.target_page = Some(PageDeclaration::Set(vec![
            "terminal".to_string(),
            "alternate".to_string(),
        ]));
        let mut runtime = ScriptedRuntime::new("alternate");
        let outcome = task.run(&mut runtime).expect("expect_after destination");

        assert_eq!(outcome.final_page.as_deref(), Some("neutral/alternate"));
        assert_single_effect(&runtime);
    }

    #[test]
    fn every_declared_terminal_page_completes_through_run_state() {
        for terminal in ["terminal", "alternate"] {
            let mut task = omitted_policy_task(true, false);
            task.program.target_page = Some(PageDeclaration::Set(vec![
                "terminal".to_string(),
                "alternate".to_string(),
            ]));
            let mut runtime = ScriptedRuntime::from_pages(terminal, terminal);
            let outcome = task.run(&mut runtime).expect("terminal page");

            assert_eq!(
                outcome.final_page.as_deref(),
                Some(format!("neutral/{terminal}").as_str())
            );
            assert_eq!(runtime.inputs, 0);
            assert_eq!(runtime.captures, 1);
        }
    }

    #[test]
    fn page_set_declarations_fail_closed_at_admission() {
        for invalid in [
            PageDeclaration::Set(Vec::new()),
            PageDeclaration::Set(vec!["terminal".to_string(), "terminal".to_string()]),
            PageDeclaration::Set(vec!["".to_string()]),
        ] {
            assert_eq!(
                invalid
                    .normalized()
                    .expect_err("invalid page set")
                    .code()
                    .as_str(),
                "contained_task_page_set_invalid"
            );
        }

        let task = omitted_policy_task(true, false);
        let missing = vec!["missing".to_string()];
        assert_eq!(
            validate_page_references(&task.control.game, &missing, &task.detector)
                .expect_err("missing page reference")
                .code()
                .as_str(),
            "contained_task_page_set_invalid"
        );
    }

    #[test]
    fn conflicting_destination_declarations_fail_admission() {
        let mut operation = operation(json!({}), None);
        operation.expect_after =
            Some(serde_json::from_value(json!({"page_id": "alternate"})).expect("expect_after"));
        assert_eq!(
            operation
                .destination_pages()
                .expect_err("conflicting destinations")
                .code()
                .as_str(),
            "contained_task_destination_conflict"
        );
    }

    #[test]
    fn destination_error_overlap_fails_before_execution() {
        let task = omitted_policy_task(true, true);
        assert_eq!(
            validate_page_set_overlap(
                &task.control.game,
                &["error".to_string()],
                &task.program.error_pages,
                &task.detector,
            )
            .expect_err("destination/error overlap")
            .code()
            .as_str(),
            "contained_task_page_set_invalid"
        );
    }

    #[test]
    fn alias_overlap_within_destination_set_fails_admission() {
        let task = omitted_policy_task(true, false);
        assert_eq!(
            validate_page_references(
                &task.control.game,
                &["terminal".to_string(), "neutral/terminal".to_string()],
                &task.detector,
            )
            .expect_err("ambiguous aliases")
            .code()
            .as_str(),
            "contained_task_page_set_invalid"
        );
    }

    #[test]
    fn operation_without_explicit_retry_policy_preserves_non_retry_behavior() {
        assert!(
            operation(json!({}), None)
                .retry_policy(TaskOperationDefaults::default(), 100)
                .expect("absent retry policy")
                .is_none()
        );
    }

    #[test]
    fn explicit_retry_policy_uses_existing_bounded_decision_owner() {
        let operation = operation(
            json!({
                "retryable": true,
                "max_attempts": 6,
                "retry_interval_ms": 1
            }),
            None,
        );
        let policy = operation
            .retry_policy(TaskOperationDefaults::default(), 100)
            .expect("retry policy")
            .expect("explicit retry policy");
        for attempt in 1..=5 {
            assert_eq!(
                operation
                    .failure_decision(
                        &policy,
                        attempt,
                        ExecutionKernelCode::PageConfirmationFailed.code(),
                        Some("home".to_string()),
                        RunFailureStage::PostExecution {
                            hit_error_page: false,
                        },
                    )
                    .expect("retry decision"),
                RunOperationFailureDecision::Retry {
                    next_attempt: attempt + 1,
                    delay_ms: 1,
                }
            );
        }
        assert!(matches!(
            operation
                .failure_decision(
                    &policy,
                    6,
                    ExecutionKernelCode::PageConfirmationFailed.code(),
                    Some("home".to_string()),
                    RunFailureStage::PostExecution {
                        hit_error_page: false,
                    },
                )
                .expect("final decision"),
            RunOperationFailureDecision::Fail(_)
        ));
    }

    #[test]
    fn every_failed_retry_attempt_finishes_before_the_next_attempt_starts() {
        let mut task = omitted_policy_task(true, false);
        let operation = &mut task.program.operations[0];
        operation.retryable = Some(true);
        operation.max_attempts = Some(6);
        operation.retry_interval_ms = Some(1);
        let mut runtime = ScriptedRuntime::new("home");

        let error = match task
            .run(&mut runtime)
            .expect_err("sixth failed attempt must stop")
        {
            ContainedTaskRunError::Task(error) => error,
            ContainedTaskRunError::Boundary(error)
            | ContainedTaskRunError::NonfatalOperation(error) => {
                panic!("unexpected fixture boundary error: {error}")
            }
        };

        assert_eq!(error.code().as_str(), "contained_task_step_unconfirmed");
        assert_eq!(runtime.inputs, 6);
        assert_closed_effect_attempts(&runtime, 6);
    }

    #[test]
    fn unrecognized_fresh_retry_observation_closes_without_second_effect() {
        let mut task = omitted_policy_task(true, false);
        let operation = &mut task.program.operations[0];
        operation.retryable = Some(true);
        operation.max_attempts = Some(6);
        operation.retry_interval_ms = Some(1);
        let unknown = unrecognized_frame();
        let mut runtime = ScriptedRuntime {
            frames: [
                page_frame("home"),
                page_frame("home"),
                unknown.try_clone().expect("copy fixture frame"),
            ]
            .into(),
            last_frame: unknown,
            captures: 0,
            inputs: 0,
            progress: Vec::new(),
            traces: Vec::new(),
        };

        let error = match task
            .run(&mut runtime)
            .expect_err("unrecognized fresh observation must stop")
        {
            ContainedTaskRunError::Task(error) => error,
            ContainedTaskRunError::Boundary(error)
            | ContainedTaskRunError::NonfatalOperation(error) => {
                panic!("unexpected fixture boundary error: {error}")
            }
        };

        assert_eq!(error.code().as_str(), "page_confirmation_failed");
        assert_single_effect(&runtime);
        assert_closed_effect_attempts(&runtime, 1);
    }

    #[test]
    fn explicit_retry_policy_consumes_existing_task_defaults() {
        let operation = operation(json!({"retryable": true}), None);
        let policy = operation
            .retry_policy(
                TaskOperationDefaults {
                    max_attempts: Some(3),
                    retry_interval_ms: Some(1),
                },
                100,
            )
            .expect("retry policy from task defaults")
            .expect("explicit retry policy");

        assert!(policy.retryable());
        assert_eq!(policy.max_attempts(), 3);
        assert_eq!(policy.retry_interval_ms(), 1);
    }

    #[test]
    fn non_retryable_and_invalid_policies_fail_closed() {
        let non_retryable = operation(json!({"retryable": false}), None);
        let policy = non_retryable
            .retry_policy(TaskOperationDefaults::default(), 100)
            .expect("non-retryable policy")
            .expect("explicit non-retryable policy");
        assert!(matches!(
            non_retryable
                .failure_decision(
                    &policy,
                    1,
                    ExecutionKernelCode::PageConfirmationFailed.code(),
                    Some("home".to_string()),
                    RunFailureStage::PostExecution {
                        hit_error_page: false,
                    },
                )
                .expect("non-retryable decision"),
            RunOperationFailureDecision::Fail(_)
        ));

        for invalid in [
            json!({"retryable": true}),
            json!({"retryable": true, "max_attempts": 0, "retry_interval_ms": 1}),
            json!({"retryable": true, "max_attempts": 2, "retry_interval_ms": 101}),
            json!({"max_attempts": 2, "retry_interval_ms": 1}),
        ] {
            assert_eq!(
                operation(invalid, None)
                    .retry_policy(TaskOperationDefaults::default(), 100)
                    .expect_err("invalid retry policy")
                    .code()
                    .as_str(),
                "contained_task_operation_invalid"
            );
        }
    }

    #[test]
    fn explicit_non_retryable_operation_without_destination_remains_valid() {
        let operation: TaskOperation = serde_json::from_value(json!({
            "id": "record_observation",
            "from": "home",
            "click": {"kind": "point", "x": 1, "y": 0},
            "unguarded_trusted_coordinate": true,
            "retryable": false
        }))
        .expect("non-retryable operation");

        operation
            .validate(&control(), TaskOperationDefaults::default(), "0.6")
            .expect("explicitly non-retryable operation without to");
        let policy = operation
            .retry_policy(TaskOperationDefaults::default(), 100)
            .expect("non-retryable policy")
            .expect("explicit policy");
        assert!(!policy.retryable());
        assert_eq!(policy.max_attempts(), 1);
    }

    #[test]
    fn xorshift64_uniform_rect_v1_matches_fixed_vectors() {
        for (seed, expected) in [
            (
                0,
                [
                    0xdc1b_77ae_0bf3_4dad,
                    0x64f0_eeb9_026e_6076,
                    0x7b07_ce91_e590_6136,
                    0x305f_050c_368d_cc74,
                ],
            ),
            (
                1,
                [
                    0x0000_0000_4082_2041,
                    0x1000_4106_0c01_1441,
                    0x9b1e_842f_6e86_2629,
                    0xf554_f503_555d_8025,
                ],
            ),
            (
                77,
                [
                    0x0000_0013_6613_b30d,
                    0xd013_0cad_5c04_f72b,
                    0xe422_98ab_316e_5405,
                    0x94ae_7d49_a5c3_29ed,
                ],
            ),
        ] {
            let mut state = normalized_xorshift64_state(seed);
            let actual = std::array::from_fn(|_| next_xorshift64(&mut state));
            assert_eq!(actual, expected, "seed {seed}");
        }
    }

    #[test]
    fn region_bearing_clicks_sample_inside_their_half_open_regions() {
        let resolution = Resolution {
            width: 100,
            height: 100,
        };
        for kind in ["rect", "specific_rect"] {
            let click: TaskClick = serde_json::from_value(json!({
                "kind": kind,
                "x": 10,
                "y": 20,
                "width": 8,
                "height": 6
            }))
            .expect("region click");
            let (action, sampling) = click
                .input_action(&resolution, None, Some(77))
                .expect("sampled region click");
            let InputAction::Tap { x, y } = action else {
                panic!("expected sampled tap")
            };
            assert!((10..18).contains(&x));
            assert!((20..26).contains(&y));
            let sampling = sampling.expect("sampling evidence");
            assert_eq!(sampling.action_seed(), 77);
            assert_eq!(sampling.source_regions().len(), 1);
        }

        let target = TargetEvaluation {
            id: "button".to_string(),
            kind: TargetKind::Template,
            passed: true,
            template: Some(actingcommand_recognition_pack::TemplateEvaluation {
                x: 30,
                y: 40,
                width: 10,
                height: 8,
                raw_score: 1.0,
                score: 1.0,
                threshold: 0.9,
                scale_milli: None,
                luma: None,
                allowance: None,
                smoothed: None,
            }),
            color: None,
            ocr: None,
            nn: None,
            color_digest: None,
            color_share: None,
            composite: None,
            sample_evaluations: Vec::new(),
            sampling: None,
            message: "matched".to_string(),
            failure: None,
            value_test: None,
            uniqueness: None,
        };
        for click in [
            serde_json::from_value::<TaskClick>(json!({
                "kind": "target",
                "target_id": "button"
            }))
            .expect("target click"),
            serde_json::from_value::<TaskClick>(json!({
                "kind": "offset",
                "target_id": "button",
                "offset": {"x": 2, "y": 1, "width": 4, "height": 3}
            }))
            .expect("offset click"),
        ] {
            let (action, sampling) = click
                .input_action(&resolution, Some(&target), Some(1))
                .expect("sampled target click");
            let InputAction::Tap { x, y } = action else {
                panic!("expected sampled target tap")
            };
            let region = sampling.expect("sampling evidence").source_regions()[0];
            assert!((region.x()..region.x() + region.width()).contains(&x));
            assert!((region.y()..region.y() + region.height()).contains(&y));
        }
    }

    #[test]
    fn drag_endpoints_use_one_seed_and_independent_region_samples() {
        let resolution = Resolution {
            width: 100,
            height: 100,
        };
        let click: TaskClick = serde_json::from_value(json!({
            "kind": "drag",
            "from_rect": {"x": 1, "y": 2, "width": 10, "height": 11},
            "to_rect": {"x": 50, "y": 60, "width": 12, "height": 13},
            "duration_ms": 250
        }))
        .expect("drag click");
        let (action, sampling) = click
            .input_action(&resolution, None, Some(1))
            .expect("sampled drag");
        let InputAction::Swipe {
            x1,
            y1,
            x2,
            y2,
            duration_ms,
        } = action
        else {
            panic!("expected sampled swipe")
        };
        assert!((1..11).contains(&x1));
        assert!((2..13).contains(&y1));
        assert!((50..62).contains(&x2));
        assert!((60..73).contains(&y2));
        assert_eq!(duration_ms, 250);
        let sampling = sampling.expect("sampling evidence");
        assert_eq!(sampling.source_regions().len(), 2);
        assert_ne!((x1 - 1, y1 - 2), (x2 - 50, y2 - 60));
    }

    #[test]
    fn non_degenerate_regions_vary_while_explicit_semantics_stay_exact() {
        let resolution = Resolution {
            width: 100,
            height: 100,
        };
        let rect: TaskClick = serde_json::from_value(json!({
            "kind": "rect",
            "x": 10,
            "y": 20,
            "width": 8,
            "height": 6
        }))
        .expect("rect click");
        let mut points = BTreeSet::new();
        for seed in 1..=16 {
            let (InputAction::Tap { x, y }, Some(_)) = rect
                .input_action(&resolution, None, Some(seed))
                .expect("sampled point")
            else {
                panic!("expected sampled tap")
            };
            assert!((10..18).contains(&x));
            assert!((20..26).contains(&y));
            points.insert((x, y));
        }
        assert!(points.len() > 1);

        let point: TaskClick = serde_json::from_value(json!({
            "kind": "point",
            "x": 7,
            "y": 9
        }))
        .expect("point click");
        assert_eq!(
            point
                .input_action(&resolution, None, Some(77))
                .expect("explicit point"),
            (InputAction::Tap { x: 7, y: 9 }, None)
        );
        let long_tap: TaskClick = serde_json::from_value(json!({
            "kind": "long_tap",
            "x": 8,
            "y": 10,
            "duration_ms": 500
        }))
        .expect("long tap");
        assert_eq!(
            long_tap
                .input_action(&resolution, None, Some(78))
                .expect("explicit long tap"),
            (
                InputAction::LongTap {
                    x: 8,
                    y: 10,
                    duration_ms: 500
                },
                None
            )
        );

        let target = TargetEvaluation {
            id: "button".to_string(),
            kind: TargetKind::Template,
            passed: true,
            template: Some(actingcommand_recognition_pack::TemplateEvaluation {
                x: 30,
                y: 40,
                width: 10,
                height: 8,
                raw_score: 1.0,
                score: 1.0,
                threshold: 0.9,
                scale_milli: None,
                luma: None,
                allowance: None,
                smoothed: None,
            }),
            color: None,
            ocr: None,
            nn: None,
            color_digest: None,
            color_share: None,
            composite: None,
            sample_evaluations: Vec::new(),
            sampling: None,
            message: "matched".to_string(),
            failure: None,
            value_test: None,
            uniqueness: None,
        };
        let target_center: TaskClick = serde_json::from_value(json!({
            "kind": "target_center",
            "target_id": "button"
        }))
        .expect("target center");
        assert_eq!(
            target_center
                .input_action(&resolution, Some(&target), Some(79))
                .expect("explicit target center"),
            (InputAction::Tap { x: 35, y: 44 }, None)
        );
    }

    #[test]
    fn effect_intent_persistence_failure_stops_before_sampled_input() {
        struct FailingRuntime {
            inner: ScriptedRuntime,
        }

        impl ContainedTaskRuntime for FailingRuntime {
            type Error = &'static str;

            fn capture(&mut self) -> Result<ObservedFrame, Self::Error> {
                self.inner.capture()
            }

            fn action_seed(
                &mut self,
                _step_index: u32,
                _operation_label: &str,
            ) -> Result<Option<u64>, Self::Error> {
                Ok(Some(77))
            }

            fn input(
                &mut self,
                action: InputAction,
                _frame: Option<InputFrameContext>,
            ) -> Result<(), Self::Error> {
                self.inner.input(action, _frame)
            }

            fn record(&mut self, trace: ContainedTaskTrace) -> Result<(), Self::Error> {
                if matches!(trace, ContainedTaskTrace::EffectIntent { .. }) {
                    Err("injected effect-intent persistence failure")
                } else {
                    self.inner.record(trace)
                }
            }
        }

        let mut task = omitted_policy_task(false, false);
        task.program.operations[0].click = serde_json::from_value(json!({
            "kind": "rect",
            "x": 0,
            "y": 0,
            "width": 2,
            "height": 1
        }))
        .expect("region click");
        let mut runtime = FailingRuntime {
            inner: ScriptedRuntime::new("terminal"),
        };
        let error = task.run(&mut runtime).expect_err("persistence must fail");
        assert!(matches!(
            error,
            ContainedTaskRunError::Boundary("injected effect-intent persistence failure")
        ));
        assert_eq!(runtime.inner.inputs, 0);
    }

    #[test]
    fn invalid_sampling_region_fails_before_an_action_exists() {
        let error = sampled_tap(
            ClickRect {
                x: 0,
                y: 0,
                width: 0,
                height: 1,
            },
            Some(77),
        )
        .expect_err("invalid sampling region");
        assert_eq!(error.code().as_str(), "contained_task_operation_invalid");
    }

    #[test]
    fn declared_error_page_requests_recovery_without_ordinary_retry() {
        let program: TaskProgram = serde_json::from_value(json!({
            "schema_version": "0.6",
            "task_id": "task",
            "game": "neutral",
            "coordinate_space": {"width": 2, "height": 1},
            "error_pages": ["error"],
            "operations": [{
                "id": "open_terminal",
                "from": "home",
                "to": "terminal",
                "click": {"kind": "point", "x": 1, "y": 0},
                "unguarded_trusted_coordinate": true
            }]
        }))
        .expect("task program");
        let operation = operation(
            json!({
                "retryable": true,
                "max_attempts": 6,
                "retry_interval_ms": 1
            }),
            Some("return_home"),
        );
        let policy = operation
            .retry_policy(TaskOperationDefaults::default(), 100)
            .expect("retry policy")
            .expect("explicit retry policy");
        let hit_error_page = program.is_error_page(&control(), "neutral/error");

        assert!(hit_error_page);
        assert!(matches!(
            operation
                .failure_decision(
                    &policy,
                    1,
                    ExecutionKernelCode::PageConfirmationFailed.code(),
                    Some("neutral/error".to_string()),
                    RunFailureStage::PostExecution { hit_error_page },
                )
                .expect("error-page decision"),
            RunOperationFailureDecision::RequestRecovery(trigger)
                if trigger.operation_id == "open_terminal"
                    && trigger.attempts == 1
                    && trigger.after_page.as_deref() == Some("neutral/error")
                    && trigger.recovery_task_id == "return_home"
        ));
    }

    #[test]
    fn final_retry_decision_preserves_existing_recovery_path() {
        let operation = operation(
            json!({
                "retryable": true,
                "max_attempts": 2,
                "retry_interval_ms": 1
            }),
            Some("return_home"),
        );
        let policy = operation
            .retry_policy(TaskOperationDefaults::default(), 100)
            .expect("recovery policy")
            .expect("explicit recovery policy");
        assert!(matches!(
            operation
                .failure_decision(
                    &policy,
                    2,
                    ExecutionKernelCode::PageConfirmationFailed.code(),
                    Some("home".to_string()),
                    RunFailureStage::PostExecution {
                        hit_error_page: false,
                    },
                )
                .expect("recovery decision"),
            RunOperationFailureDecision::RequestRecovery(trigger)
                if trigger.operation_id == "open_terminal"
                    && trigger.attempts == 2
                    && trigger.recovery_task_id == "return_home"
        ));
    }

    fn stability_declaration(
        region: StabilityRegion,
        consecutive_unchanged_threshold: u32,
        max_steps: u32,
    ) -> StabilityTerminationDeclaration {
        serde_json::from_value(json!({
            "region": {
                "x": region.x,
                "y": region.y,
                "width": region.width,
                "height": region.height
            },
            "comparison": {
                "mode": "exact_pixels_v1",
                "parameters": {}
            },
            "consecutive_unchanged_threshold": consecutive_unchanged_threshold,
            "max_steps": max_steps
        }))
        .expect("stability termination declaration")
    }

    fn stability_task(
        consecutive_unchanged_threshold: u32,
        max_steps: u32,
    ) -> PreparedContainedTask {
        let mut task = omitted_policy_task(false, false);
        let declaration = stability_declaration(
            StabilityRegion {
                x: 1,
                y: 0,
                width: 1,
                height: 1,
            },
            consecutive_unchanged_threshold,
            max_steps,
        );
        task.control.execution_mode = "in_page_guard".to_string();
        task.control.max_steps = Some(max_steps);
        task.control.stability_termination = Some(declaration.clone());
        task.program.target_page = None;
        task.program.scheduling_outcome = None;
        task.program.stability_termination = Some(declaration);
        task.program.operations[0].to = None;
        task.program.operations[0].guard = None;
        task.program.operations[0].unguarded_trusted_coordinate = true;
        task
    }

    fn stability_frame(sample: [u8; 3]) -> Frame {
        Frame::from_pixels(
            2,
            1,
            [[255, 0, 0], sample].concat(),
            PixelFormat::Rgb8,
            CaptureBackendName::FixtureSimulation,
        )
        .expect("stability fixture frame")
    }

    fn stability_runtime(frames: Vec<Frame>) -> ScriptedRuntime {
        let last_frame = frames
            .last()
            .expect("at least one frame")
            .try_clone()
            .expect("copy fixture frame");
        ScriptedRuntime {
            frames: frames.into(),
            last_frame,
            captures: 0,
            inputs: 0,
            progress: Vec::new(),
            traces: Vec::new(),
        }
    }

    #[test]
    fn stability_declaration_admission_is_exact_and_fail_closed() {
        let mut control_json = json!({
            "schema_version": CONTROL_SCHEMA,
            "package_id": "neutral.test.task",
            "execution_mode": "in_page_guard",
            "game": "neutral",
            "server": "test",
            "resolution": {"width": 2, "height": 1},
            "entry_task_id": "task"
        });
        assert!(
            serde_json::from_value::<TaskControl>(control_json.clone()).is_ok(),
            "an omitted control declaration must preserve legacy absence"
        );
        control_json["stability_termination"] = Value::Null;
        assert!(
            serde_json::from_value::<TaskControl>(control_json).is_err(),
            "explicit null control declaration must fail closed"
        );

        let mut program_json = json!({
            "schema_version": "0.6",
            "task_id": "task",
            "game": "neutral",
            "coordinate_space": {"width": 2, "height": 1},
            "operations": []
        });
        assert!(
            serde_json::from_value::<TaskProgram>(program_json.clone()).is_ok(),
            "an omitted task declaration must preserve legacy absence"
        );
        program_json["stability_termination"] = Value::Null;
        assert!(
            serde_json::from_value::<TaskProgram>(program_json).is_err(),
            "explicit null task declaration must fail closed"
        );

        let declaration = stability_declaration(
            StabilityRegion {
                x: 1,
                y: 0,
                width: 1,
                height: 1,
            },
            2,
            4,
        );
        let mut active = control();
        active.execution_mode = "in_page_guard".to_string();
        active.max_steps = Some(4);
        active.stability_termination = Some(declaration.clone());
        active.validate().expect("valid stability control");

        let mut task = stability_task(2, 4);
        validate_stability_contract(&task.control, &task.program)
            .expect("matching control and task declarations");

        task.program
            .stability_termination
            .as_mut()
            .expect("task declaration")
            .max_steps = 5;
        assert_eq!(
            validate_stability_contract(&task.control, &task.program)
                .expect_err("task declaration must exactly match control")
                .code()
                .as_str(),
            "contained_task_program_invalid"
        );

        let mut missing = control();
        missing.execution_mode = "in_page_guard".to_string();
        missing.max_steps = Some(4);
        missing
            .validate()
            .expect("feature absence preserves legacy in-page guard behavior");
        let mut legacy_program = stability_task(2, 4);
        legacy_program.control.stability_termination = None;
        legacy_program.program.stability_termination = None;
        legacy_program.program.target_page = Some(PageDeclaration::Singleton("home".to_string()));
        validate_stability_contract(&legacy_program.control, &legacy_program.program)
            .expect("matching absence preserves the legacy task contract");

        for mode in ["recognize_only", "navigable_route"] {
            let mut rejected = active.clone();
            rejected.execution_mode = mode.to_string();
            assert_eq!(
                rejected
                    .validate()
                    .expect_err("other modes reject stability termination")
                    .code()
                    .as_str(),
                "contained_task_control_invalid"
            );
        }

        for (threshold, nested_max, root_max) in
            [(0, 4, 4), (4, 4, 4), (2, 1_001, 1_001), (2, 4, 5)]
        {
            let mut rejected = active.clone();
            rejected.max_steps = Some(root_max);
            let stability = rejected
                .stability_termination
                .as_mut()
                .expect("stability declaration");
            stability.consecutive_unchanged_threshold = threshold;
            stability.max_steps = nested_max;
            assert_eq!(
                rejected
                    .validate()
                    .expect_err("invalid threshold or max-step relation")
                    .code()
                    .as_str(),
                "contained_task_control_invalid"
            );
        }

        for region in [
            StabilityRegion {
                x: 0,
                y: 0,
                width: 0,
                height: 1,
            },
            StabilityRegion {
                x: u32::MAX,
                y: 0,
                width: 2,
                height: 1,
            },
            StabilityRegion {
                x: 1,
                y: 0,
                width: 2,
                height: 1,
            },
        ] {
            let mut rejected = active.clone();
            rejected
                .stability_termination
                .as_mut()
                .expect("stability declaration")
                .region = region;
            assert_eq!(
                rejected
                    .validate()
                    .expect_err("invalid or unbounded crop")
                    .code()
                    .as_str(),
                "contained_task_control_invalid"
            );
        }

        let mut byte_layout_overflow = active.clone();
        byte_layout_overflow.resolution = Resolution {
            width: u32::MAX,
            height: u32::MAX,
        };
        let overflow_declaration = byte_layout_overflow
            .stability_termination
            .as_mut()
            .expect("stability declaration");
        overflow_declaration.region = StabilityRegion {
            x: 0,
            y: 0,
            width: u32::MAX,
            height: u32::MAX,
        };
        assert_eq!(
            byte_layout_overflow
                .validate()
                .expect_err("checked four-byte frame layout must fit the platform")
                .code()
                .as_str(),
            "contained_task_control_invalid"
        );

        let mut target_conflict = stability_task(2, 4);
        target_conflict.program.target_page = Some(PageDeclaration::Singleton("home".to_string()));
        assert_eq!(
            validate_stability_contract(&target_conflict.control, &target_conflict.program)
                .expect_err("stability rejects target-page terminal ownership")
                .code()
                .as_str(),
            "contained_task_program_invalid"
        );
        let mut outcome_conflict = stability_task(2, 4);
        outcome_conflict.program.scheduling_outcome = Some(scheduling_declaration(json!({
            "mappings": [{
                "outcome_key": "comparison_recorded",
                "effect": "no_designated_effect",
                "terminal_pages": ["home"]
            }]
        })));
        assert_eq!(
            validate_stability_contract(&outcome_conflict.control, &outcome_conflict.program)
                .expect_err("stability rejects scheduling terminal ownership")
                .code()
                .as_str(),
            "contained_task_program_invalid"
        );

        let post_admission_ocr = |outcome_key: &str| {
            serde_json::from_value(serde_json::json!({
                "page_id": "home",
                "target_id": "fixture/ocr",
                "truth_set": {"path": "truth.json", "sha256": "c".repeat(64)},
                "normalization": "trim_lowercase_v1",
                "comparison": "exact_set_v1",
                "limits": {
                    "max_frames": 2,
                    "max_items": 16,
                    "max_string_bytes": 64,
                    "max_total_bytes": 4096,
                    "max_truth_entries": 16
                },
                "outcome_key": outcome_key
            }))
            .expect("post-admission OCR declaration")
        };
        let scheduling_outcome = |outcome_keys: &[&str]| {
            scheduling_declaration(serde_json::json!({
                "mappings": outcome_keys
                    .iter()
                    .map(|outcome_key| serde_json::json!({
                        "outcome_key": outcome_key,
                        "effect": "no_designated_effect",
                        "terminal_pages": ["home"]
                    }))
                    .collect::<Vec<_>>()
            }))
        };
        let mut owned_outcome = stability_task(2, 4);
        owned_outcome.program.schema_version = "0.7".to_string();
        owned_outcome.program.scheduling_outcome =
            Some(scheduling_outcome(&["comparison_recorded"]));
        owned_outcome.program.post_admission_ocr = Some(post_admission_ocr("comparison_recorded"));
        owned_outcome.program.operations[0].to =
            Some(PageDeclaration::Singleton("home".to_string()));
        validate_stability_contract(&owned_outcome.control, &owned_outcome.program)
            .expect("one matching OCR-selected outcome owns stability completion");

        for (case, mappings) in [
            ("missing", Vec::new()),
            (
                "duplicate",
                vec!["comparison_recorded", "comparison_recorded"],
            ),
            ("mismatch", vec!["other_result"]),
        ] {
            let mut rejected = stability_task(2, 4);
            rejected.program.schema_version = "0.7".to_string();
            rejected.program.scheduling_outcome = Some(scheduling_outcome(&mappings));
            rejected.program.post_admission_ocr = Some(post_admission_ocr("comparison_recorded"));
            rejected.program.operations[0].to =
                Some(PageDeclaration::Singleton("home".to_string()));
            assert_eq!(
                validate_stability_contract(&rejected.control, &rejected.program)
                    .expect_err("missing, duplicate, or mismatched ownership must fail closed")
                    .code()
                    .as_str(),
                "contained_task_program_invalid",
                "case={case}"
            );
        }

        assert!(
            serde_json::from_value::<StabilityTerminationDeclaration>(json!({
                "region": {"x": 1, "y": 0, "width": 1, "height": 1},
                "comparison": {"mode": "exact_pixels_v1", "parameters": {"extra": true}},
                "consecutive_unchanged_threshold": 2,
                "max_steps": 4
            }))
            .is_err()
        );
        assert!(
            serde_json::from_value::<StabilityTerminationDeclaration>(json!({
                "region": {"x": 1, "y": 0, "width": 1, "height": 1, "extra": true},
                "comparison": {"mode": "exact_pixels_v1", "parameters": {}},
                "consecutive_unchanged_threshold": 2,
                "max_steps": 4
            }))
            .is_err()
        );
        assert!(serde_json::from_value::<StabilityComparisonParameters>(json!({})).is_ok());
        for invalid_parameters in [json!(null), json!([]), json!({"extra": true})] {
            assert!(
                serde_json::from_value::<StabilityComparisonParameters>(invalid_parameters)
                    .is_err(),
                "exact_pixels_v1 parameters must be exactly an empty object"
            );
        }
    }

    #[test]
    fn exact_pixels_v1_compares_only_the_checked_declared_crop() {
        let declaration = stability_declaration(
            StabilityRegion {
                x: 1,
                y: 0,
                width: 1,
                height: 1,
            },
            2,
            4,
        );
        let frame = |left: [u8; 3], center: [u8; 3], right: [u8; 3], format| {
            Frame::from_pixels(
                3,
                1,
                [left, center, right].concat(),
                format,
                CaptureBackendName::FixtureSimulation,
            )
            .expect("raw crop fixture")
        };
        let baseline = stability_sample(
            &frame([1, 2, 3], [10, 11, 12], [4, 5, 6], PixelFormat::Rgb8),
            &declaration,
        )
        .expect("baseline sample");
        let outside_only = stability_sample(
            &frame([8, 9, 10], [10, 11, 12], [11, 12, 13], PixelFormat::Rgb8),
            &declaration,
        )
        .expect("outside-only change sample");
        assert_eq!(
            compare_stability_samples(&baseline, &outside_only, &declaration.comparison)
                .expect("comparable crop"),
            StabilityComparisonResult::Unchanged
        );

        let inside = stability_sample(
            &frame([1, 2, 3], [10, 11, 13], [4, 5, 6], PixelFormat::Rgb8),
            &declaration,
        )
        .expect("inside change sample");
        assert_eq!(
            compare_stability_samples(&baseline, &inside, &declaration.comparison)
                .expect("comparable crop"),
            StabilityComparisonResult::Changed
        );

        let other_format_frame = Frame::from_pixels(
            3,
            1,
            [[1, 2, 3, 255], [10, 11, 12, 255], [4, 5, 6, 255]].concat(),
            PixelFormat::Rgba8,
            CaptureBackendName::FixtureSimulation,
        )
        .expect("other-format frame");
        let other_format =
            stability_sample(&other_format_frame, &declaration).expect("other-format sample");
        assert_eq!(
            compare_stability_samples(&baseline, &other_format, &declaration.comparison)
                .expect_err("pixel-format drift fails closed")
                .code()
                .as_str(),
            "contained_task_stability_comparison_failed"
        );
    }

    #[test]
    fn stability_resets_then_increments_and_stops_exactly_at_threshold() {
        let task = stability_task(2, 6);
        let mut runtime = stability_runtime(vec![
            stability_frame([1, 1, 1]),
            stability_frame([10, 10, 10]),
            stability_frame([10, 10, 10]),
            stability_frame([20, 20, 20]),
            stability_frame([20, 20, 20]),
            stability_frame([20, 20, 20]),
        ]);

        let outcome = task.run(&mut runtime).expect("stability terminal success");
        assert_eq!(outcome.outcome, TaskOutcome::Success);
        assert_eq!(outcome.executed_steps, 5);
        assert_eq!(
            runtime.inputs, 5,
            "no input occurs after stability terminal"
        );

        let comparisons = runtime
            .traces
            .iter()
            .filter_map(|trace| match trace {
                ContainedTaskTrace::StabilityComparison {
                    step_index,
                    result,
                    prior_consecutive_unchanged,
                    new_consecutive_unchanged,
                    terminal_reason,
                    ..
                } => Some((
                    *step_index,
                    *result,
                    *prior_consecutive_unchanged,
                    *new_consecutive_unchanged,
                    *terminal_reason,
                )),
                _ => None,
            })
            .collect::<Vec<_>>();
        assert_eq!(
            comparisons,
            vec![
                (1, StabilityComparisonResult::Unchanged, 0, 1, None),
                (2, StabilityComparisonResult::Changed, 1, 0, None),
                (3, StabilityComparisonResult::Unchanged, 0, 1, None),
                (
                    4,
                    StabilityComparisonResult::Unchanged,
                    1,
                    2,
                    Some(StabilityTerminalReason::ConsecutiveUnchangedThresholdReached)
                ),
            ]
        );
        assert!(runtime.traces.iter().any(|trace| matches!(
            trace,
            ContainedTaskTrace::StabilityBaseline { step_index: 0, .. }
        )));

        let terminal = runtime
            .traces
            .iter()
            .position(|trace| {
                matches!(
                    trace,
                    ContainedTaskTrace::StabilityTerminal {
                        step_index: 4,
                        reason: StabilityTerminalReason::ConsecutiveUnchangedThresholdReached,
                        ..
                    }
                )
            })
            .expect("typed threshold terminal");
        let final_step = runtime
            .traces
            .iter()
            .position(|trace| {
                matches!(
                    trace,
                    ContainedTaskTrace::StepFinished { step_index: 4, .. }
                )
            })
            .expect("final step closure");
        let finalizing = runtime
            .traces
            .iter()
            .position(|trace| {
                matches!(
                    trace,
                    ContainedTaskTrace::Finalizing {
                        outcome: TaskOutcome::Success
                    }
                )
            })
            .expect("existing success finalization");
        assert!(final_step < terminal && terminal < finalizing);
    }

    #[test]
    fn stability_max_steps_emits_typed_terminal_and_existing_scheduler_error() {
        let task = stability_task(2, 4);
        let mut runtime = stability_runtime(vec![
            stability_frame([1, 1, 1]),
            stability_frame([10, 10, 10]),
            stability_frame([20, 20, 20]),
            stability_frame([30, 30, 30]),
            stability_frame([40, 40, 40]),
        ]);

        let error = match task.run(&mut runtime).expect_err("hard max must stop") {
            ContainedTaskRunError::Task(error) => error,
            ContainedTaskRunError::Boundary(error)
            | ContainedTaskRunError::NonfatalOperation(error) => {
                panic!("unexpected fixture boundary error: {error}")
            }
        };
        assert_eq!(
            error.code().as_str(),
            "contained_task_step_budget_exhausted"
        );
        assert_eq!(error.timing(), None, "stability failure is not a timeout");
        assert_eq!(runtime.progress, [0, 1, 2, 3, 4]);
        assert_eq!(runtime.inputs, 4);
        assert!(matches!(
            runtime.traces.last(),
            Some(ContainedTaskTrace::StabilityTerminal {
                step_index: 3,
                reason: StabilityTerminalReason::MaxStepsReached,
                ..
            })
        ));
        assert!(
            !runtime
                .traces
                .iter()
                .any(|trace| matches!(trace, ContainedTaskTrace::Finalizing { .. }))
        );
    }

    #[test]
    fn stability_trace_failure_stops_before_step_commit_or_later_input() {
        struct FailingComparisonRuntime {
            inner: ScriptedRuntime,
        }

        impl ContainedTaskRuntime for FailingComparisonRuntime {
            type Error = &'static str;

            fn capture(&mut self) -> Result<ObservedFrame, Self::Error> {
                self.inner.capture()
            }

            fn input(
                &mut self,
                action: InputAction,
                _frame: Option<InputFrameContext>,
            ) -> Result<(), Self::Error> {
                self.inner.input(action, _frame)
            }

            fn record(&mut self, trace: ContainedTaskTrace) -> Result<(), Self::Error> {
                if matches!(trace, ContainedTaskTrace::StabilityComparison { .. }) {
                    Err("injected stability comparison persistence failure")
                } else {
                    self.inner.record(trace)
                }
            }
        }

        let task = stability_task(2, 5);
        let inner = stability_runtime(vec![
            stability_frame([1, 1, 1]),
            stability_frame([10, 10, 10]),
            stability_frame([10, 10, 10]),
            stability_frame([10, 10, 10]),
        ]);
        let mut runtime = FailingComparisonRuntime { inner };
        assert!(matches!(
            task.run(&mut runtime),
            Err(ContainedTaskRunError::Boundary(
                "injected stability comparison persistence failure"
            ))
        ));
        assert_eq!(runtime.inner.inputs, 2);
        assert_eq!(
            runtime
                .inner
                .traces
                .iter()
                .filter(|trace| matches!(trace, ContainedTaskTrace::StepFinished { .. }))
                .count(),
            1,
            "failed comparison evidence does not commit the second step"
        );
        assert!(
            !runtime
                .inner
                .traces
                .iter()
                .any(|trace| matches!(trace, ContainedTaskTrace::StabilityTerminal { .. }))
        );
    }
}

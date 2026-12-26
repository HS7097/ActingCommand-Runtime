// SPDX-License-Identifier: AGPL-3.0-only

//! ActingCommand Lab authoring and debug adapter, a required workspace member.
//!
//! Production Runtime, scheduler, device, and ledger ownership live outside this
//! crate. Lab consumes stable contracts and injected ports so production remains
//! buildable and runnable when this crate is excluded.
//!
//! Package inspection uses `Lab::lab_validate`, `validate_lab_package_bytes` or
//! `validate_lab_package_path`.
//! Execution clients submit contained tasks through the Runtime client; the
//! `actinglab lab run` command uses that same Runtime-owned execution path.

#![forbid(unsafe_code)]
#![allow(clippy::result_large_err)]

mod codes;
// The colors of a rectangle on saved frames, measured offline to set a threshold by.
mod color_probe;
mod context;
// Workflow #392 DA-5cd: an offline scene that is a pure scale of its package, and a recording made
// on a display that is not the base size.
mod display_base;
mod drive;
mod drive_api;
mod env_api;
mod env_detection;
// Workflow #396 REC-4 (exec key 65): a Lab recording's click follows a template mark.
#[cfg(test)]
mod gate_396_rec4;
// Workflow #336 PKG-S5 (exec key 66): record stop writes `<package_id>.<ext>`, replaced in place.
#[cfg(test)]
mod gate_336_pkgs5;
// Workflow #373 NAV-3a follow-up (exec key 71): record stop prints its package's registry entry.
#[cfg(test)]
mod gate_373_nav3afu;
// Workflow #390 LAB-2 (exec key 72): forbidden and anchored pages, gestures, marks after stop.
#[cfg(test)]
mod gate_390_lab2;
// Test plan v2.2 E-5 G6 (exec key 35): record stop over a synthetic recording.
#[cfg(test)]
mod gate_e5_record_stop;
// #411 A10 (exec key 85): an undecodable Lab recording makes only the Lab part unavailable.
#[cfg(test)]
mod gate_rc2_a10;
// #411 Lab B-9 (exec key 108): a Lab recording marks a value test.
#[cfg(test)]
mod gate_lab_b9;
// #411 Lab BD (exec key 109): a Lab recording declares a brake drag and generates it.
#[cfg(test)]
mod gate_lab_bd;
// Workflow #406 T4 (exec key 112): offline runs draw as the kernel; a recording declares a path
// drag and names how the Lab pressed.
#[cfg(test)]
mod gate_406_t4;
// Workflow #449 REC-ARCH: a recording ended as material only; a recorded swipe is a step.
#[cfg(test)]
mod gate_449_rec_arch;
// #463 L1: `do --capture --record` records a whole step in one call.
#[cfg(test)]
mod gate_463_l1;
// #463 L2: a recorded step presses what it finds by its name (a located-text mark it follows).
#[cfg(test)]
mod gate_463_l2;
// #463 R1: a recorded step chooses in a list of fixed slots by the name read in each slot.
#[cfg(test)]
mod gate_463_r1;
// #463 R2: a stopped recording takes an ending from a frame, and record stop generates it.
#[cfg(test)]
mod gate_463_r2;
// #463 R4 and #464 P4: a stopped recording takes an optional step after one of its steps from a
// frame; record stop keeps its earlier output, refuses an installed root and answers the adoption.
#[cfg(test)]
mod gate_463_r4;
// #506 T2: a stopped recording takes a press step on the page of one of its steps, before that
// step's effect, and record stop generates it as a press step that stays on that page.
#[cfg(test)]
mod gate_506_t2;
// #506 T3: a stopped recording declares a bounded loop over steps of its path, and record stop
// generates it, the step after the loop's last taking the loop page.
#[cfg(test)]
mod gate_506_t3;
// #482 L1: a select step opens each round of a recorded loop, generated without its `on_empty`.
#[cfg(test)]
mod gate_482_l1;
// #482 S1: a select's checks on each card and `--name-contains`.
#[cfg(test)]
mod gate_482_s1;
// #482 R1: an OCR mark declares a reading, which `record stop` writes as `resource_readings`.
#[cfg(test)]
mod gate_482_r1;
// #482 R2: a recorded loop names the readings each round reads (`reads`, `--loop-reads`).
#[cfg(test)]
mod gate_482_r2;
// LINEAR-AGAIN: a stopped recording declares a block of its path gone through again when a round
// of it did not take, and record stop generates the entry task's `again` and judges its page.
#[cfg(test)]
mod gate_482_again;
// #463 S1-1: a press is recorded by the command that makes it (`tap`, `swipe`, `long-tap
// --record`), with the screen before it and the screen after it.
#[cfg(test)]
mod gate_463_s11;
// #463 S1-2: a press is recorded with a fresh screen before it and a still screen after it.
#[cfg(test)]
mod gate_463_s12;
// #463 S1-7: a recording holds its instance; the session header keeps the hold's facts and
// `record status` shows them.
#[cfg(test)]
mod gate_463_s17;
// #463 S2-1: one read lists everything a recording still lacks before `record stop`.
#[cfg(test)]
mod gate_463_s21;
// #463 S2-1c: `record ready` lists every failure of each self-check, and whether its list is all.
#[cfg(test)]
mod gate_463_s21c;
// #463 stage two, train (S2-2, S2-7, S2-6, S2-1c): each step's `record review` lists exactly its
// items of the one readiness judgement `record ready` answers with.
#[cfg(test)]
mod gate_463_s2_train;
// #463 S2-13: `record frames` lists the stored frames just before and just after one step's press.
#[cfg(test)]
mod gate_463_s213;
// #463 S2-2: `record review` answers each step as the screen before, the press and the screen
// after, and writes its previews.
#[cfg(test)]
mod gate_463_s22;
// #463 S2-5: boxes drawn on a recording step, a region to recognize by and a region to press.
#[cfg(test)]
mod gate_463_s25_boxes;
// #463 S2-5: boxes on a draft stage one recorded, its captures before a press as base images.
#[cfg(test)]
mod gate_463_s25_draft;
// #463 S2-7: a page transition named by frames the recording stored; a press before the last that
// changed nothing dropped, and given back.
#[cfg(test)]
mod gate_463_s27;
// Workflow #392 DA-5ab fix round 1: a recording takes from a Lab operation only what it can take;
// the train of DA-5ab and DA-5cd (R4): every recording path judges the recording and the frame it
// took before it sends or writes anything.
#[cfg(test)]
mod gate_392_da5ab;
// The owner's direction of 12-20: a recording on a display that is a pure scale of its base, its
// frames reduced to the base as they arrive and its presses sent in the device's pixels.
#[cfg(test)]
mod gate_392_record_scaled;
// #463 S2-6: a step marked first as holding a choice and refined later by its select; `record
// ready` lists one not refined (`select_unrefined`).
#[cfg(test)]
mod gate_463_s26;
// #463 S2-10: `record stop` writes the package's regression cases, each run first by the one
// runner of the case contract.
#[cfg(test)]
mod gate_463_s210;
// #463 S2-8': the swipes recorded before a press folded into one scrolling search, and unfolded.
#[cfg(test)]
mod gate_463_s28;
// #463 S2-9a: a scrolling choice that reads the list to its end, over the swipes folded into it.
#[cfg(test)]
mod gate_463_s29a;
// #463 S2-9b: a scrolling choice straight to the wanted item, its end mark optional.
#[cfg(test)]
mod gate_463_s29b;
// LINEAR-IDENTITY: a mark of the step after a select step reads the select's choice back, and the
// package confirms the dialog only on the chosen name.
#[cfg(test)]
mod gate_linear_identity_lab;
// #500 SEEK-REC: a paged choice straight to the wanted page, over the taps on its two page
// controls folded into it.
#[cfg(test)]
mod gate_500_seek_rec;
// #463 KR-1: a recording's step may press the back key, declared after the fact and never sent
// while recording.
#[cfg(test)]
mod gate_463_kr1;
// The 0.12.70 train: where the key step of a recording meets the fold of swipes into a scrolling
// search and the scrolling choice.
#[cfg(test)]
mod gate_463_t70;
// #463 RM-1: a recording's self-checks warn of a template mark whose score lies nearer its
// threshold than a bound, on the side a self-check needs it on.
#[cfg(test)]
mod gate_463_rm1;
// #463 SC-1: a select step's page is checked for uniqueness on every frame of the recording.
#[cfg(test)]
mod gate_463_sc1;
// #463 S1-R: a ruler on the previews `record review` writes, never on a stored frame; `record
// frames` as before.
#[cfg(test)]
mod gate_463_s1r;
// #463 PRIV-1: a root's sensitive-zone declaration, the one list of a package's read regions,
// which the scene pastes, and the comparison of the two.
#[cfg(test)]
mod gate_463_priv1;
// #463 PRIV-3: a recording has a destination; a public recording's scenes hold no pixel of a value
// reading.
#[cfg(test)]
mod gate_463_priv3;

// #463 SEL-2L-a: a select of fixed slots may read its names by detecting their blocks, and the
// refusal of a mark counts marks.
#[cfg(test)]
mod gate_463_sel2l_a;

// #463 SEL-2L-rows: a scrolling select may read its names by detecting their blocks: its layout
// gains the shared read over its band.
#[cfg(test)]
mod gate_463_sel2l_rows;

// Workflow #463 SEL-GRID G2: a select's read may declare the lines of its name boxes; the refusal
// of a name lists what its read saw.
#[cfg(test)]
mod gate_463_g2;

// #463 PRIV-SCAN: a public recording's provenance records a select's entry of named members only;
// a local one's as before.
#[cfg(test)]
mod gate_463_priv_scan;

// #463 SEL-F: a recording's select whose wanted item the package fixes declares no variable; a
// package with such a variable is converted without recording again.
#[cfg(test)]
mod gate_463_self;
#[cfg(test)]
mod gate_463_self_scan;

// Workflow #479 F-3b: a frame within a pixel of the base's shape is brought to the base by the
// frame gate; a stored scene of it answers on the base; a recording on it is refused as before;
// fix round 1: the two recording paths that ask the map count such a size as the map does.
#[cfg(test)]
mod gate_479_f3b;
// Workflow #392 DA-NEAREST: a press planned in the base on a stored 1334x750 frame leaves for the
// device, each point inside the device box of its box.
#[cfg(test)]
mod gate_392_nearest;
// #517 LOOK: a plain press's screen after it, taken until still by the recording's own loop, with
// no recording.
#[cfg(test)]
mod gate_517_look;
// Workflow #522 S2: the layout probe's sweep of the factor: its candidates, its early stop, its
// best and its time limit, on scores given by hand.
#[cfg(test)]
mod gate_522_s2;
// Workflow #522 C: the layout boxes, each placed by the display adapter's own functions on a
// translation, a pure scale and the identity, and those of a page's candidate layouts and scans.
#[cfg(test)]
mod gate_522_c;
// Workflow #522 C: a candidate layout's anchor also places its boxes and its scans' tracking areas.
#[cfg(test)]
mod gate_522_c_anchor;
// The coordinator's rulings of 12-25 on the unknown screen: the offline trial of a saved frame
// judges as the Runtime does, says where a press lands and lists every text it read.
#[cfg(test)]
mod gate_unknown_screen_s4;
// What the color probe answers of saved frames, of two groups of them, and what it refuses.
#[cfg(test)]
mod gate_color_probe;
mod lab_run;
mod lab_run_api;
// Workflow #522 C: the layout boxes, where every box of a page lands on a display under a rule,
// offline.
mod layout_boxes;
// Workflow #522 C4: the layout probe's explicit first-frame calibration mode.
mod layout_calibration;
// Workflow #392 DA-L0: the layout probe, where each template mark of a page went on a saved frame
// of the base's ratio or wider.
mod layout_probe;
mod ledger_port;
mod look;
mod maa_task_graph;
mod ocr;
mod package_api;
mod package_build;
mod package_validate;
mod ports;
mod projection;
mod readonly;
mod readonly_api;
mod recording;
mod recording_api;
// #463 RC-1: a resource repository's regression case, its reader and its runner.
mod regression_case;
mod scheduling;
// #463 SEL-F: `package fix-select`, a package's select converted to the fixed form from the
// package's own files.
mod select_fix;
// #463 R2 fix 1: the scripted clock of a gate test that runs the kernel's interpreter on a device
// of its own; no gate file reads a clock.
#[cfg(test)]
mod scripted_clock;
mod state;
// Workflow #406 T4: the touch keys of the Lab's root configuration.
mod touch;
// The coordinator's rulings of 12-25 on the unknown screen: the offline trial of a saved frame by a
// game root's `unknown_screen`.
mod unknown_screen_probe;

// #463 RC-1: and the words of a regression case's verdict.
pub use codes::{
    LabCode, RegressionNotRun, RegressionProblem, RegressionResult, RegressionVerdict,
};
// The color probe: its request, its answer and its default tolerance.
pub use color_probe::{
    COLOR_PROBE_DEFAULT_TOLERANCE, ColorCompare, ColorCompareMoved, ColorFrame, ColorGroups,
    ColorGroupsAnswer, ColorMain, ColorOnePixel, ColorProbeRequest, ColorProbeResponse, ColorRange,
    ColorShare, ColorShareAt, ColorShareInset, ColorShareMoved, ColorSpan, SuggestedLuma,
    SuggestedRgb, SuggestedShare, probe_colors,
};
pub use context::*;
pub use display_base::{
    RECORDING_BASE_SIZE, client_frame_under_rule, client_translation_refused, frames_in_base,
    is_base_size, package_base, record_display_not_base, scene_in_base, scene_png,
};
// The owner's direction of 12-20 (the coordinator's rulings of 12-20 on recording on a scaled
// display): the displays a recording may be made on, and the refusal of one that names no game.
pub use display_base::{record_game_missing, recordable_display};
// Workflow #522 S2: a display rule an offline reading of a saved frame is given, and the frames
// brought under it by the kernel's frame gate.
pub use display_base::{OfflineDisplayRule, frames_in_base_under, scene_under_rule};
pub use drive::*;
pub use drive_api::*;
pub use env_api::*;
pub use env_detection::*;
pub use lab_run::{
    target_evaluations_stable_for_wait, validate_lab_package_bytes, validate_lab_package_path,
};
pub use lab_run_api::*;
// Workflow #522 C: the layout boxes' request, their answer and the bounds of a frame given by its
// size alone.
pub use layout_boxes::{
    AnchorBy, BoxAnchor, BoxCounts, BoxKind, BoxOwner, BoxStatus, BoxesMap, DerivedRule,
    LAYOUT_BOXES_FRAME_SIDE_RANGE_PX, LayoutBox, LayoutBoxesRequest, LayoutBoxesResponse,
    OwnerKind,
};
pub use layout_calibration::{LayoutCalibration, LayoutCalibrationCandidate};
// Workflow #392 DA-L0: the layout probe's request, its answer and its default tolerance.
pub use layout_probe::{
    AxisPlace, BasePlaceBy, ClassCounts, DxCount, LAYOUT_PROBE_DEFAULT_TOLERANCE_PX,
    LayoutProbeRequest, LayoutProbeResponse, MarkClass, MarkProbe, MarkRule, NotProbedMark,
    PageProbe, PageShare, ProbeBase, ProbeFactor, ProbePlaces, ProbeRect, ProbeSize, ProbeSummary,
};
// Workflow #522 S2: the probe under a given rule and its sweep of the factor: how it scales, the
// sweep's request and answer, its defaults and its constants.
pub use layout_probe::{
    AxisReading, LAYOUT_PROBE_SWEEP_COARSE_STEP_MILLI, LAYOUT_PROBE_SWEEP_DROP_MILLI,
    LAYOUT_PROBE_SWEEP_DROP_STEPS, LAYOUT_PROBE_SWEEP_FINE_STEP_MILLI,
    LAYOUT_PROBE_SWEEP_HIGH_MILLI, LAYOUT_PROBE_SWEEP_LIMIT_S, LayoutSweep, ProbePlace, ProbeScale,
    SweepAnswer, SweepPoint,
};
pub use ledger_port::*;
// #517 LOOK: the look's loop and what it took.
pub use look::{LookTaken, look_after, look_warnings};
pub use maa_task_graph::{
    MaaFact, MaaFactOrigin, MaaFactSource, MaaFactValue, MaaTaskFacts, MaaTaskGraph,
    MaaTaskGraphStats, compile_maa_task_graph,
};
// Workflow #428 LAB-OCR-DL: the provider of an offline evaluation of a saved scene whose switch
// raises the OCR inference deadline, and the deadline it raises it to.
pub use ocr::{LabOcr, OCR_DEADLINE_MAX_MS, with_ocr_deadline_max};
pub use package_api::*;
pub use ports::*;
pub use projection::*;
pub use readonly_api::*;
pub use recording::*;
pub use recording_api::*;
// #463 RC-1: the regression case's reader and runner.
pub use regression_case::*;
pub use scheduling::*;
// #463 SEL-F: the package route's request, its answer and the words its provenance note carries.
pub use select_fix::{
    SELECT_FIX_OPERATION, SELECT_FIX_PROVENANCE, SelectFix, SelectFixFile, SelectFixRequest,
    fix_package_select,
};
pub use state::*;
pub use touch::LabTouch;
// The coordinator's rulings of 12-25 on the unknown screen: the offline trial, its request and its
// answer.
pub use unknown_screen_probe::{
    DisplayRuleParts, RootDisplay, ScreenChoice, ScreenIcon, ScreenPoint, ScreenPosition,
    ScreenPress, ScreenRead, ScreenText, ScreenUnread, ScreenVerdict, TextClass,
    UnknownScreenProbeRequest, UnknownScreenProbeResponse, UnreadWhy, probe_unknown_screen,
};

pub use actingcommand_artifact_store::{FrameStoreControl, MemorySample, MemorySampleSource};
pub use actingcommand_contract::{LabError, LabResult};
pub use actingcommand_execution_kernel::{
    DetectKind, OfflineDecision, OfflinePostAdmissionOcrStatus, OfflineSimulationError,
    OfflineSimulationResult, PreparedContainedTask, RecoveryAction, RecoveryExecError,
    RecoveryExecutionReport, RecoveryGraph, RecoveryNode, RecoveryResult, RecoveryRuntime,
    RecoverySignal, RecoveryStatus, execute_recovery_graph, simulate_contained_task,
    simulate_contained_task_at,
};
// #412 Lab B-3 S1: a declared operation as admission states it, and how its one step ended, for
// `actinglab do --operation` (S2).
pub use actingcommand_execution_kernel::{DeclaredOperation, DeclaredOperationOutcome};
// Workflow #407 LOAD-2: the loading set `actinglab package check` answers.
pub use actingcommand_execution_kernel::PackageLoadingSet;
// Workflow #308 SEL-L6a: the whole-package replay of `actinglab replay --frames`; the coordinator's
// rulings of 12-08, A1: the ledger position of the snapshot `--facts` is read into.
pub use actingcommand_execution_kernel::{
    OFFLINE_SNAPSHOT_POSITION, OfflineReplayEnd, OfflineReplayError, OfflineReplayFacts,
    OfflineReplayResult, replay_contained_task,
};
// Workflow #308 SEL-L6b: the scan replay of `actinglab replay --frames --select --scan`.
pub use actingcommand_execution_kernel::{ScanDeclaration, ScanDryRun, replay_scan};
// Workflow #503 LIST-A3: the dry run of a list reading, for `actinglab package list-check`.
pub use actingcommand_execution_kernel::{ListReadingDryRun, dry_run_list_reading};
// #411 Lab RP: the run parameters a Lab evaluation reads, given with `--parameter`.
pub use actingcommand_execution_kernel::GivenParameterProblem;
// Workflow #463 V2: the variable values the scan replay reads, given with `--variable`; fix round
// 1: with the parameters they join, which the scan replay hands its scan.
pub use actingcommand_execution_kernel::{GivenVariableProblem, RunParameters};

pub use actingcommand_execution_kernel::{
    DriveNavigationGraph, parse_environment_catalog_value, validate_control_declaration,
};
// Workflow #390 LAB-2 item 7: the box an `offset` navigation click presses, for actinglab.
pub use actingcommand_execution_kernel::drive_offset_rect;
// #411 Lab L6: the online observation's value entries, for offline `observe`, and the online
// observation itself, which actinglab's parity test compares offline `observe` with.
pub use actingcommand_execution_kernel::{PreparedPageObservation, observation_fields};
// #411 Lab L7: the kernel's page check of an operation's guard, for actinglab's offline `do`.
pub use actingcommand_execution_kernel::page_anchor_matches;
// Workflow #406 T4: the offline runs' and the Lab's draws, the seed derivation, the touch keys,
// and the path drag's bounds for the Lab's readers.
pub use actingcommand_execution_kernel::{
    DriveDraw, OfflineDraw, TouchSampling, offline_action_seed, path_drag_bounds_hold,
    replay_contained_task_drawn, sampling_algorithm_name, simulate_contained_task_drawn,
};
// Workflow #357 DB-2: the dry runs' shared tables, bound from the root they are given.
pub use actingcommand_execution_kernel::{
    RunTableFailure, RunTables, replay_contained_task_with_tables, replay_scan_with_tables,
    simulate_contained_task_with_tables,
};
// Workflow #392 DA-5ab: a Runtime frame the Lab's client observes, on its package's base by the
// frame gate's own map and resample, and the map its input leaves under (`DisplayMap::send_input`,
// with the adapter's box and refusal), for actinglab's `--capture` forms and its frame files.
pub use actingcommand_display_adapter::{DisplayMap, InputSendError, Rect as DisplayRect};
pub use actingcommand_execution_kernel::{LabBaseScene, lab_display_map, lab_scene_on_base};
// Workflow #392 DA-2b-C1b: an instance's own display layout rule, which actinglab's client forms
// read from the Runtime's facts (`instance_display_rule`) and judge their frames under
// (`client_frame_under_rule`).
pub use actingcommand_runtime_config::InstanceDisplayRule;

pub struct Lab<P: LabPorts> {
    ports: P,
    state: LabState,
}

impl<P: LabPorts> Lab<P> {
    pub fn new(ports: P, state: LabState) -> LabResult<Self> {
        Ok(Self { ports, state })
    }

    pub fn ports(&self) -> &P {
        &self.ports
    }

    pub fn state(&self) -> &LabState {
        &self.state
    }
}

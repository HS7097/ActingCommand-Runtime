// SPDX-License-Identifier: AGPL-3.0-only

//! The Lab recording state (`actingcommand.lab-recording.v1`), the mark request
//! (`actingcommand.lab-record-mark.v1`) and the outcome views the CLI prints.

use actingcommand_contract::{
    InputFrameReference, InputSamplingEvidence, LabError, LabResult, OcrUnsignedIntegerFormat,
    OcrValueTrim, ResourceReadingType, SEGMENTED_SWIPE_BRAKE_DURATION_MS,
    SEGMENTED_SWIPE_CORNER_HOLD_MS, SEGMENTED_SWIPE_HORIZONTAL_DURATION_MS, ScanCoverageState,
    ValueTestOp,
};
use actingcommand_execution_kernel::DriveDraw;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fmt;
use std::path::PathBuf;
use std::sync::Arc;

pub const LAB_RECORDING_SCHEMA: &str = "actingcommand.lab-recording.v1";
pub const LAB_RECORD_MARK_SCHEMA: &str = "actingcommand.lab-record-mark.v1";
pub const LAB_RECORDING_DEFAULT_TEMPLATE_THRESHOLD: f64 = 0.95;
pub const LAB_RECORDING_DEFAULT_COLOR_MAX_DISTANCE: u32 = 20;
pub const LAB_RECORDING_DEFAULT_MATCH_METRIC: &str = "ccoeff_normed";
/// The settle of `record mark --optional` without `--settle-ms` on a step not optional yet.
pub const LAB_RECORDING_DEFAULT_SETTLE_MS: u64 = 2_000;
/// The largest settle of an optional step (the package's largest step timeout).
pub const LAB_RECORDING_MAX_SETTLE_MS: u64 = 60_000;
/// #463 L1: the longest wait between a one-call step's performed press and its next frame, the
/// bound a settle has.
pub const LAB_RECORDING_MAX_NEXT_FRAME_MS: u64 = LAB_RECORDING_MAX_SETTLE_MS;
/// Workflow #390 LAB-2: the largest duration of a recorded drag or long press (the Runtime's
/// largest input duration).
pub const LAB_RECORDING_MAX_GESTURE_MS: u64 = 60_000;
/// Workflow #390 LAB-2: a template mark without a declared search area searches its crop grown by
/// this many pixels on each side, clamped to the frame. A search area equal to the crop fails as
/// soon as the control moves at all (a game update once shifted a menu bar by about 40 px).
pub const LAB_RECORDING_DEFAULT_SEARCH_MARGIN: i32 = 48;

/// Opaque JSON carried through the recording as recorded (Runtime references, freshness,
/// operation evidence). The recording never interprets it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct OpaqueJson(serde_json::Value);

impl OpaqueJson {
    pub fn from_serializable<T: Serialize>(value: &T) -> LabResult<Self> {
        serde_json::to_value(value)
            .map(Self)
            .map_err(|error| LabError::usage(format!("failed to encode recording value: {error}")))
    }

    /// Workflow #449 REC-ARCH: the value as recorded, which an archive's manifest copies
    /// member by member where the step table has it.
    pub(crate) fn value(&self) -> &serde_json::Value {
        &self.0
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RecordRect {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RecordSize {
    pub width: u32,
    pub height: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RecordPoint {
    pub x: i32,
    pub y: i32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RecordingDefaults {
    pub template_threshold: f64,
    pub color_max_distance: u32,
    pub match_metric: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LabRecording {
    pub schema_version: String,
    pub record_id: String,
    pub record_started_at_unix_ms: u64,
    pub task_id: String,
    pub instance: String,
    pub status: String,
    pub game: Option<String>,
    pub server: Option<String>,
    pub locale: Option<String>,
    pub defaults: RecordingDefaults,
    pub coordinate_space: Option<RecordSize>,
    pub created_at_unix_ms: u64,
    pub updated_at_unix_ms: u64,
    pub steps: Vec<RecordingStep>,
    pub artifact: Option<RecordingArtifact>,
    /// Workflow #390 LAB-2: when a stopped recording was last marked again after its package was
    /// generated; the next `record stop` generates the package again and clears it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub amended_at_unix_ms: Option<u64>,
    /// #463 R2: the endings a stopped recording took after its last press, each from a frame, in
    /// the order they were taken; absent on a recording without one, so that it is byte-identical
    /// to one an earlier build wrote.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub endings: Vec<RecordingEnding>,
    /// Workflow #392 DA-5cd fix round 1 (`contracts/lab-recording.md`, "A recording's size"): the
    /// base size the recording must have, written by `record start` (the installed command writes
    /// the contract crate's `STANDARD_PACK_BASE_SIZE`); the first frame that enters the recording
    /// is checked against it before it is stored. Absent on a recording started without one (made
    /// before fix round 1, and the tests' fixtures), which is judged as before and is
    /// byte-identical to one an earlier build wrote.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub base_size: Option<RecordSize>,
    /// #463 PRIV-3 (`contracts/lab-recording.md`, "A recording's destination"): where the package
    /// the recording makes goes, as the person who records chooses it at `record start` (and may
    /// change at `record stop`). A public recording does not write it, so a recording made before
    /// it loads as public and is written byte for byte as it was.
    #[serde(default, skip_serializing_if = "RecordDestination::is_public")]
    pub destination: RecordDestination,
    /// #506 T3 (`contracts/lab-recording.md`, "Declaring a loop after stop"): the loop the stopped
    /// recording declared (`record mark --loop-first`), which `record stop` generates as the entry
    /// task's `loop`. Absent on a recording without one, so that it is byte-identical to one an
    /// earlier build wrote; an earlier build refuses one that holds it.
    #[serde(default, rename = "loop", skip_serializing_if = "Option::is_none")]
    pub step_loop: Option<RecordingLoop>,
    /// LINEAR-AGAIN (`contracts/lab-recording.md`, "Going again after stop"): the block the stopped
    /// recording declared to go through again when a round of it did not take (`record mark
    /// --again-first`), which `record stop` generates as the entry task's `again`. Absent on a
    /// recording without one, so that it is byte-identical to one an earlier build wrote; an
    /// earlier build refuses one that holds it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub again: Option<RecordingAgain>,
}

/// #463 PRIV-3 (`contracts/lab-recording.md`, "A recording's destination"; the owner's ruling of
/// 11-18): the destination of the package a recording makes, a closed pair of words. `public` is
/// whatever goes to GitHub (a private repository too) or is handed to anybody else: its privacy is
/// checked and restricted, and the scenes of its regression cases hold no pixel of a value reading;
/// `local` is used on this machine only, and nothing of privacy is handled. Absent means public.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RecordDestination {
    /// Submitted to a public place, or handed to anybody else.
    #[default]
    Public,
    /// Used on this machine only.
    Local,
}

impl RecordDestination {
    /// The words the parameter `destination` takes, as the operation table lists them.
    pub const WORDS: [&'static str; 2] = ["local", "public"];

    /// The destination `word` names; `None` for every other word.
    pub fn from_word(word: &str) -> Option<Self> {
        match word {
            "local" => Some(Self::Local),
            "public" => Some(Self::Public),
            _ => None,
        }
    }

    /// Its word.
    pub fn word(self) -> &'static str {
        match self {
            Self::Public => "public",
            Self::Local => "local",
        }
    }

    /// Whether it is public, the destination a recording does not write.
    pub fn is_public(&self) -> bool {
        *self == Self::Public
    }
}

/// #463 PRIV-3 (`contracts/lab-recording.md`, "Regression cases written with the package"): a
/// rectangle of the recording's frame withheld from every scene of a public recording's regression
/// cases (filled with the canvas colour after every patch is pasted), and the reading targets it
/// belongs to; `record stop` and `record ready` answer it as a fact, never a value and never a
/// pixel.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct RecordWithheld {
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
    /// The reading targets whose region it holds (by its reach, or by its bound), in the order the
    /// package's read regions list them; a layout's shared read is named by its layout's id.
    pub targets: Vec<String>,
    /// The targets a page of the package forbids whose region meets it, when there is one: on a
    /// scene they read the canvas colour there.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub forbidden: Vec<String>,
}

/// #463 R2 (`contracts/lab-recording.md`, "Endings"): a screen that ends the business another way
/// after the last press, taken by a stopped recording from a frame. It is no step: `record stop`
/// generates its page (`ending_kk` or `ending_kk_<page>`), whose rule requires its marks, and its
/// `scheduling_outcome` mapping (`outcome_key` on that page). Its marks carry `step` 0, the number
/// of no step.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RecordingEnding {
    /// The key of the run's end on this screen.
    pub outcome_key: String,
    /// The name its page takes, `ending_kk_<page>`; `None` names it `ending_kk`.
    pub page: Option<String>,
    /// Its primary frame and samples, stored in the recording as a step's are.
    pub frames: Vec<RecordedFrame>,
    /// Its own marks, self-tested on its frames.
    pub marks: Vec<RecordedMark>,
    /// The marks of steps its page requires too, self-tested on its frames.
    pub reused: Vec<String>,
    pub marked_at_unix_ms: u64,
    /// Workflow #434 LAB-2: the initiator word of the process that took it.
    pub initiator: String,
}

impl RecordingEnding {
    /// Its live frames: the primary frame and the samples.
    pub fn live_frames(&self) -> Vec<&RecordedFrame> {
        self.frames
            .iter()
            .filter(|frame| !frame.superseded)
            .collect()
    }
}

/// #463 R2: the `ending` of a `record mark` request on a stopped recording: its frame and samples
/// (files on the caller's machine, copied into the recording), its page's name, its outcome key and
/// its marks.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EndingSpec {
    pub frame: String,
    #[serde(default)]
    pub samples: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub page: Option<String>,
    pub outcome_key: String,
    #[serde(default)]
    pub add: Vec<MarkSpec>,
    #[serde(default)]
    pub reuse: Vec<String>,
}

/// #463 R4: the `optional_after` of a `record mark` request on a stopped recording: an optional
/// step inserted after the effect of the step `step`, a pop-up a run of the package met there. Its
/// frame and samples (files on the caller's machine, copied into the recording), its page's name,
/// its marks, its click (declared, never executed) and its settle.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OptionalAfterSpec {
    pub step: u32,
    pub frame: String,
    #[serde(default)]
    pub samples: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub page: Option<String>,
    #[serde(default)]
    pub add: Vec<MarkSpec>,
    #[serde(default)]
    pub reuse: Vec<String>,
    #[serde(default)]
    pub click: Option<ClickSpec>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub settle_ms: Option<u64>,
    /// #463 KR-1 (`contracts/lab-recording.md`, "Key steps"): the key that closes the pop-up, in
    /// place of `click` (exactly one of the two); absent on a request without it, which is then
    /// byte for byte what it was.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub key: Option<KeySpec>,
}

/// #506 T2 (`contracts/lab-recording.md`, "Inserting a press before a step after stop"): the
/// `insert_before` of a `record mark` request on a stopped recording: a press step on the page of
/// the recorded step `step`, before its effect. Its frame (a PNG of the recording's size on the
/// caller's machine, `frame`, or a frame the recording stored, `frame_id`; exactly one), its marks,
/// its click (declared, never executed) and how often it presses (`presses`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct InsertBeforeSpec {
    pub step: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub frame: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub frame_id: Option<String>,
    #[serde(default)]
    pub add: Vec<MarkSpec>,
    #[serde(default)]
    pub reuse: Vec<String>,
    #[serde(default)]
    pub click: Option<ClickSpec>,
    #[serde(default)]
    pub presses: Option<StepPresses>,
}

/// #506 T3 (`contracts/lab-recording.md`, "Declaring a loop after stop"): a bounded loop a stopped
/// recording declares over steps of its path, the `loop` of a `record mark` request and of the
/// recording: the recorded steps `first` and `last` (serial numbers) whose operations open and
/// close each round, the rounds at most (`rounds_at_most`, 1 to 1000), the time one round takes
/// (`round_ms`, 1 to 1800000) and, optionally, the mark whose presence on a round's frame lets the
/// round go on (`continue`). `record stop` generates it as the entry task's `loop`
/// (`contracts/linear-steps.md`, "A bounded loop"), and the step after `last` takes the loop page,
/// `first`'s. #482 R2: and, optionally, the ids of the recording's readings a round reads for
/// itself (`reads`, `contracts/linear-steps.md`, "What a round reads"), generated as the loop's
/// `reads`; absent on a loop without them (`reads: null` is none), so that it is byte for byte what
/// it was. LAB-SELECT-B (request form only): and, optionally, whether the empty decision of the
/// select step `first` ends the whole run with that select's `on_empty` key (`empty_ends_run:
/// true`; `contracts/linear-steps.md`, "A bounded loop", LOOP-EMPTY) in place of ending the loop;
/// absent (or `false`) it ends the loop, as before, and nothing is written.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RecordingLoop {
    pub first: u32,
    pub last: u32,
    pub rounds_at_most: u32,
    pub round_ms: u64,
    #[serde(default, rename = "continue", skip_serializing_if = "Option::is_none")]
    pub continue_mark: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reads: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub empty_ends_run: Option<bool>,
}

impl RecordingLoop {
    /// LAB-SELECT-B: whether the empty decision of the select step that opens each round ends the
    /// whole run (`empty_ends_run: true`); otherwise it ends the loop.
    pub fn empty_ends_run(&self) -> bool {
        self.empty_ends_run == Some(true)
    }
}

/// LINEAR-AGAIN (`contracts/lab-recording.md`, "Going again after stop"; `contracts/linear-steps.md`,
/// "Going again"): the block of a stopped recording's path that a run goes through again from its
/// start when a round of it came back to the block's first page without taking, the `again` of the
/// recording: the steps `first` and `last` (serial numbers, `first` a recorded step or a press step
/// inserted before one) whose operations open and close the block, the rounds a run may make of it
/// (`at_most`, 2 to 10), the wait after a round that did not take (`settle_ms`, 0 to 60000) and,
/// optionally, the frames of the screen such a round comes back to, stored in the recording
/// (`frames`; absent without one). `record stop` generates it as the entry task's `again` and judges
/// its page on those frames and on the frames recorded after each press of the block.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RecordingAgain {
    pub first: u32,
    pub last: u32,
    pub at_most: u32,
    pub settle_ms: u64,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub frames: Vec<RecordedFrame>,
}

/// LINEAR-AGAIN: the `again` of a `record mark` request on a stopped recording: the members of
/// [`RecordingAgain`] but its frames, which are PNG files on the caller's machine here (`frames`,
/// `--again-frame`), copied into the recording.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AgainSpec {
    pub first: u32,
    pub last: u32,
    pub at_most: u32,
    pub settle_ms: u64,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub frames: Vec<String>,
}

/// LINEAR-AGAIN: the fewest rounds an `again` may declare (the declaration gate's,
/// `contracts/linear-steps.md`, "Going again").
pub const LAB_RECORDING_MIN_AGAIN_ROUNDS: u32 = 2;
/// LINEAR-AGAIN: the most rounds an `again` may declare (the declaration gate's).
pub const LAB_RECORDING_MAX_AGAIN_ROUNDS: u32 = 10;
/// LINEAR-AGAIN: the longest settle an `again` may declare (the declaration gate's).
pub const LAB_RECORDING_MAX_AGAIN_SETTLE_MS: u64 = 60_000;

/// #506 T3: the most rounds a loop may declare (`contracts/linear-steps.md`, "A bounded loop").
pub const LAB_RECORDING_MAX_LOOP_ROUNDS: u32 = 1_000;

/// #482 R2: the most readings a loop's `reads` may name, the declaration gate's
/// (`contracts/linear-steps.md`, "A bounded loop").
pub const LAB_RECORDING_MAX_LOOP_READS: usize = 16;

/// #506 T3: the longest round a loop may declare, the largest task timeout.
pub const LAB_RECORDING_MAX_ROUND_MS: u64 = 1_800_000;

/// #506 T2: the most presses a press step may declare (`contracts/linear-steps.md`, "Pressing on
/// one page").
pub const LAB_RECORDING_MAX_PRESSES: u32 = 1_000;

/// #506 T2: the forms `presses` takes, said where a value is none of them (`validation_failed`).
pub(crate) const PRESSES_FORMS: &str =
    "presses takes a whole number from 1 to 1000, or {\"maximum\": true}";

/// #506 T2: how often a press step a stopped recording inserted presses, in the package's own form
/// (`contracts/linear-steps.md`, "Pressing on one page" and "The maximum"): a whole number from 1
/// to 1000, or `{"maximum": true}`, one press of the control that sets the quantity to the most.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StepPresses {
    Count(u32),
    Maximum,
}

impl StepPresses {
    /// The presses a run makes at most: the count, or one for the maximum.
    pub fn most(self) -> u32 {
        match self {
            Self::Count(count) => count,
            Self::Maximum => 1,
        }
    }
}

impl Serialize for StepPresses {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: serde::Serializer,
    {
        match self {
            Self::Count(count) => serializer.serialize_u32(*count),
            Self::Maximum => {
                use serde::ser::SerializeMap;
                let mut map = serializer.serialize_map(Some(1))?;
                map.serialize_entry("maximum", &true)?;
                map.end()
            }
        }
    }
}

impl<'de> Deserialize<'de> for StepPresses {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        #[derive(Deserialize)]
        #[serde(deny_unknown_fields)]
        struct Maximum {
            maximum: bool,
        }

        #[derive(Deserialize)]
        #[serde(untagged)]
        enum Given {
            Count(u32),
            Maximum(Maximum),
        }

        match Given::deserialize(deserializer) {
            Ok(Given::Count(count)) if (1..=LAB_RECORDING_MAX_PRESSES).contains(&count) => {
                Ok(Self::Count(count))
            }
            Ok(Given::Maximum(Maximum { maximum: true })) => Ok(Self::Maximum),
            _ => Err(<D::Error as serde::de::Error>::custom(PRESSES_FORMS)),
        }
    }
}

/// #463 KR-1 (`contracts/lab-recording.md`, "Key steps"): a key a step presses, `{"key": "back"}`,
/// a word of the package's closed vocabulary of one word (the kernel's `StepKey`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct KeySpec {
    pub key: String,
}

/// #463 KR-1: a request's `key`: `{"key": "back"}` declares the step's effect that key (`--key
/// back`), `false` takes the step's key back (`--no-key`; `true` is refused); absent or `null`
/// changes nothing. Fix round 1 (the independent review, its answer 7): a `key` of any other shape
/// is refused in the words of [`KEY_REQUEST_FORMS`], not in the decoder's.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(untagged)]
pub enum KeyRequest {
    Declare(KeySpec),
    TakeBack(bool),
}

/// #463 KR-1 fix round 1: the forms a request's `key` takes, and the vocabulary, said where a
/// `key` is none of them (`validation_failed`).
pub(crate) const KEY_REQUEST_FORMS: &str = "key takes {\"key\": \"back\"}, which declares the back \
                                            key (the vocabulary is back alone), false, which takes \
                                            the key back, or null, which changes nothing";

impl<'de> Deserialize<'de> for KeyRequest {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        #[derive(Deserialize)]
        #[serde(untagged)]
        enum Given {
            Declare(KeySpec),
            TakeBack(bool),
        }

        Given::deserialize(deserializer)
            .map(|given| match given {
                Given::Declare(spec) => Self::Declare(spec),
                Given::TakeBack(take_back) => Self::TakeBack(take_back),
            })
            .map_err(|_| <D::Error as serde::de::Error>::custom(KEY_REQUEST_FORMS))
    }
}

/// #463 KR-1 (`contracts/lab-recording.md`, "Key steps"): the key a step presses in place of a
/// click, declared after the fact and never sent while recording: its word, when it was declared,
/// and the click it replaced, kept whole (absent when the step had none), which taking the key back
/// gives back as it was. Fix round 1 (the coordinator's ruling on the review's first point): with
/// the step's click guard as it was when the key was declared (absent when it had none), which
/// taking the key back gives back too, a guard named for the key going with it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RecordedKey {
    pub key: String,
    pub declared_at_unix_ms: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub replaced: Option<StepClick>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub replaced_guard: Option<String>,
}

/// Written by `record stop` (#336 L4): the package generated from the recording. Workflow #336
/// PKG-S5 (option 丙): the package is named by its `package_id`; no digest of it is kept.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RecordingArtifact {
    /// `zip` or `json`.
    pub container: String,
    /// The copy inside the recording, `lab/out/<package_id>.<container>`.
    pub path: String,
    pub lab_dir_path: Option<String>,
    pub byte_count: u64,
    pub package_id: String,
    /// The prerequisite package id written into control.json (`--requires`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub requires: Option<String>,
    /// The game, server and locale the package was generated with.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub game: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub server: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub locale: Option<String>,
    /// The task timeout, arrival timeout and application arrival timeout the package was
    /// generated with (defaults applied).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub timeout_ms: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub arrival_timeout_ms: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub application_arrival_timeout_ms: Option<u64>,
    pub generated_at_unix_ms: u64,
}

/// #463 S2-1b fix round 1: the game and server the instance's row of the configuration of the
/// installation the program runs from binds it to, both canonical.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InstalledIdentity {
    pub game: String,
    pub server: String,
}

/// #463 S2-1b fix round 1: what reads the installation's row: the row, or `None` when it cannot be
/// read or gives no usable row.
pub type ReadInstalled = dyn Fn() -> Option<InstalledIdentity> + Send + Sync;

/// #463 S2-1b fix round 1: the instance's row of the configuration of the installation the program
/// runs from, read only when it is needed: `record stop` and `record ready` call its reader only
/// when the flags, the recording and the Lab's instance configuration do not give both the game
/// and the server. The default has no reader and reads nothing (outside an installation).
#[derive(Clone, Default)]
pub struct InstalledRow(Option<Arc<ReadInstalled>>);

impl InstalledRow {
    /// A row that `read` reads when it is needed.
    pub fn new(read: impl Fn() -> Option<InstalledIdentity> + Send + Sync + 'static) -> Self {
        let read: Arc<ReadInstalled> = Arc::new(read);
        Self(Some(read))
    }

    /// The row, read now; `None` without a reader or when the reader gives none.
    pub(crate) fn read(&self) -> Option<InstalledIdentity> {
        self.0.as_ref().and_then(|read| read())
    }
}

impl fmt::Debug for InstalledRow {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(match self.0 {
            Some(_) => "InstalledRow(reader)",
            None => "InstalledRow(none)",
        })
    }
}

impl PartialEq for InstalledRow {
    /// Equal when neither has a reader, or both have the same one.
    fn eq(&self, other: &Self) -> bool {
        match (&self.0, &other.0) {
            (None, None) => true,
            (Some(mine), Some(theirs)) => Arc::ptr_eq(mine, theirs),
            _ => false,
        }
    }
}

/// `record stop` options (Workflow #336 L4). Game, server and locale are canonical; the
/// explicit ones win over the recording's, which win over the `default_*` ones (the Lab's
/// instance configuration); then (#463 S2-1b, fix round 1) the instance's row of the configuration
/// of the installation the program runs from (`installed`), taken whole or not at all. `record
/// ready` reads with the same options.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct RecordStopOptions {
    pub lab_dir: Option<String>,
    pub package_id: Option<String>,
    pub requires: Option<String>,
    pub game: Option<String>,
    pub server: Option<String>,
    pub locale: Option<String>,
    pub default_game: Option<String>,
    pub default_server: Option<String>,
    /// #463 S2-1b: the instance's row of the configuration of the installation the program runs
    /// from (its row of `policy.facts.instances`), last of all; fix round 1: read only when needed.
    pub installed: InstalledRow,
    pub timeout_ms: Option<u64>,
    pub arrival_timeout_ms: Option<u64>,
    pub application_arrival_timeout_ms: Option<u64>,
    pub dry_run: bool,
    /// #463 RM-1 (`--template-margin-bound`): the bound below which a template mark's distance to
    /// its threshold, on the side a self-check needs it on, is the warning
    /// `record_template_near_threshold`; `None`: 0.03. `record ready` and `record review` read it
    /// too; it changes nothing that passes or refuses, and nothing of the package.
    pub template_margin_bound: Option<f64>,
    /// #463 PRIV-3 (`--destination`): the destination of the recording's package; a word other
    /// than the one the recording holds changes it and generates the package again, as a mark
    /// after the stop does; `None`, or the word it holds, changes nothing. `record ready` and
    /// `record review` read the recording's own.
    pub destination: Option<RecordDestination>,
}

/// The Lab part of `record stop`.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct RecordStopOutcome {
    /// `generated`, `validated` or `already_generated`; `None` when the session has no Lab
    /// steps and `record stop` behaves as before.
    pub lab_status: Option<String>,
    /// The `lab` output field; `None` prints `null`.
    pub lab: Option<OpaqueJson>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RecordingStep {
    pub index: u32,
    pub page: Option<String>,
    pub dropped: bool,
    pub converted_to_transition: bool,
    pub frames: Vec<RecordedFrame>,
    pub marks: Vec<RecordedMark>,
    pub reused: Vec<String>,
    pub click: Option<StepClick>,
    pub click_guard: Option<String>,
    /// The application operation of the step (R24); a step has a click or this, not both.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub application: Option<StepApplication>,
    /// #463 KR-1: the key the step presses in place of a click, with the click it replaced. Absent
    /// on every step without one, so that a recording without a key is byte-identical to one an
    /// earlier build wrote; an earlier build refuses one that holds it (unknown member).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub key: Option<RecordedKey>,
    /// The step's page may not appear; the package then skips the step (Workflow #339).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub optional: Option<StepOptional>,
    /// Workflow #390 LAB-2: marks of other steps that must not pass on this step's page.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub forbidden: Vec<String>,
    /// Workflow #390 LAB-2: the own template mark that anchors this step's page.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub anchor: Option<String>,
    /// #463 R1: the step chooses in a list of fixed slots; its click (`source: "select"`) is the
    /// slot the decision selects for the pressed name on the primary frame. Absent on every other
    /// step.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub select: Option<StepSelect>,
    /// #463 S2-6 (`contracts/lab-recording.md`, "Marking a choice first"): the step is marked as
    /// holding a choice, marked first and refined later by its `select`; the mark stays beside the
    /// select and means only that the choice is not refined yet while the step has none (fix round
    /// 1: the wanted value of every select is the package's `ordered` variable, marked or not).
    /// Absent on every step not marked so, so that a recording without one is byte-identical to
    /// one an earlier build wrote.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub choice: Option<StepChoice>,
    /// #463 R4: the recorded step after whose effect a stopped recording inserted this optional
    /// step (`record mark --optional-after`): it runs after that step and after the steps inserted
    /// there before it. Absent on every other step, so that a recording without one is
    /// byte-identical to one an earlier build wrote; an earlier build refuses one that holds it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub inserted_after: Option<u32>,
    /// #506 T2: the recorded step before whose effect a stopped recording inserted this press step
    /// (`record mark --insert-before`): it presses on that step's page, after the steps inserted
    /// there before it, and has no page of its own. Absent on every other step, so that a recording
    /// without one is byte-identical to one an earlier build wrote; an earlier build refuses one
    /// that holds it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub inserted_before: Option<u32>,
    /// #506 T2: on such a press step, how often it presses; absent on every other step.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub presses: Option<StepPresses>,
    /// #463 S2-8' (`contracts/lab-recording.md`, "Folding swipes into a scrolling search"): on a
    /// recorded swipe folded into the scrolling search of a press step (`fold_scan`), that press
    /// step's serial number; such a step is no effective step. Absent on every other step, so that
    /// a recording without a fold is byte-identical to one an earlier build wrote; an earlier build
    /// refuses one that holds it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub folded_into: Option<u32>,
    /// #463 S2-8': on a press step, the swipes recorded before it that are folded into its
    /// scrolling search. Absent on every other step, as `folded_into` is.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scan_fold: Option<StepScanFold>,
    pub transition: Option<StepTransition>,
    pub closed: bool,
    pub closed_by: Option<String>,
    /// Workflow #434 LAB-2 (`contracts/lab-two-entries.md` §4.2, §4.3 "Recordings"): the initiator
    /// word of the process that added the step (`Lab-CLI`, `Lab-制包` or `Lab-救急`).
    pub initiator: String,
}

/// An optional step (Workflow #339): after the page that follows its run of optional steps
/// is first seen, the package keeps watching for a late optional page for `settle_ms`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StepOptional {
    pub settle_ms: u64,
    pub marked_at_unix_ms: u64,
}

/// #463 S2-6 (`contracts/lab-recording.md`, "Marking a choice first"): the mark of a step that
/// holds a choice, kept in the recording from the moment it is marked; a mark given again keeps
/// its time.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StepChoice {
    pub marked_at_unix_ms: u64,
}

/// #463 S2-8' (`contracts/lab-recording.md`, "Folding swipes into a scrolling search"): the swipes
/// recorded before a press step, folded into its scrolling search: the first folded step (the
/// steps from it to the press step's serial number - 1 are folded), the axis they run along, each
/// folded step in order with its direction, and when they were folded. It records no kind of
/// scrolling choice: the request of the next slice's scrolling select states it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StepScanFold {
    pub first: u32,
    pub axis: FoldAxis,
    pub moves: Vec<FoldedMove>,
    pub folded_at_unix_ms: u64,
    /// #500 SEEK-REC (`contracts/lab-recording.md`, "A paged choice: straight to the wanted
    /// page"): on a fold of taps on a paged list's two page controls, in place of swipes, the box
    /// of each control; `axis` is then the axis the list's rows run along on each page, as the
    /// request states it. Absent on a fold of swipes, so that it is byte for byte what an earlier
    /// build wrote; an earlier build refuses a fold that holds it (unknown member).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pages: Option<FoldPages>,
}

/// #500 SEEK-REC: the two page controls a fold of taps names, each a box of the frame: a tap in
/// `forward` shows the next page, a tap in `back` the page before.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FoldPages {
    pub forward: RecordRect,
    pub back: RecordRect,
}

/// #463 S2-8': one folded swipe: its step and whether it runs in the first swipe's direction
/// (`forward`) or against it (`back`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FoldedMove {
    pub step: u32,
    pub direction: FoldDirection,
}

/// #463 S2-8': the axis the folded swipes run along.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FoldAxis {
    Vertical,
    Horizontal,
}

/// #463 S2-8': a folded swipe's direction against the first swipe's.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FoldDirection {
    Forward,
    Back,
}

impl RecordingStep {
    /// Neither dropped nor converted into the transition of the previous step, nor (#463 S2-8')
    /// folded into the scrolling search of a press step.
    pub fn is_effective(&self) -> bool {
        self.kept_on_path() && self.folded_into.is_none()
    }

    /// #463 S2-8': neither dropped nor converted into the transition of the previous step: a step
    /// of the path as it was recorded and kept, a folded swipe among them (the archive's material
    /// reads its steps so).
    pub fn kept_on_path(&self) -> bool {
        !self.dropped && !self.converted_to_transition
    }

    /// The application entry step: an application operation and no frame (`from:"any"`).
    pub fn is_application_entry(&self) -> bool {
        self.application.is_some() && self.frames.is_empty()
    }

    /// #463 KR-1: whether the step has an effect: a click, an application operation or a key.
    pub fn has_effect(&self) -> bool {
        self.click.is_some() || self.application.is_some() || self.key.is_some()
    }

    /// #463 KR-1: the click the step table holds of the step's press: its click, or the click its
    /// key replaced, whose frames (the screen before, the screens after) stand.
    pub fn recorded_click(&self) -> Option<&StepClick> {
        self.click
            .as_ref()
            .or_else(|| self.key.as_ref().and_then(|key| key.replaced.as_ref()))
    }
}

/// The application operation of a step (Workflow #336 R24): `launch`, `restart` or `stop` of
/// the instance's assigned application, executed by `session app … --record` or declared by
/// `record mark --application`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StepApplication {
    /// `launch`, `restart` or `stop` (`force-stop` is recorded as `stop`).
    pub action: String,
    /// The verb the command used (`force-stop` stays `force-stop` here).
    pub cli_verb: String,
    /// `executed` (a completed receipt is on record) or `declared`.
    pub source: String,
    pub executed: Option<ApplicationExecution>,
    pub attempts: Vec<ApplicationAttempt>,
    pub needs_review: bool,
}

/// The completed receipt of the application operation.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ApplicationExecution {
    pub request_id: String,
    pub correlation_id: String,
    pub action_id: String,
    pub receipt_state: String,
    pub application_event_ids: Vec<String>,
    /// #463 S1-3 (`contracts/lab-recording.md`, "Application steps"): the id of the step's live
    /// primary frame when the operation's completed receipt was recorded, the screen it was run on.
    /// Absent on the application entry step, which has no frame, and on every operation an earlier
    /// build recorded, as are the two members below.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub before_frame: Option<String>,
    /// #463 S1-3: the id of the frame after the operation: what the screen became. The train of
    /// stage one (with #463 S1-2): the last capture of the operation's own after loop, written once
    /// when the loop ends; the first frame that opens a step after it only when the loop kept
    /// nothing.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub after_frame: Option<String>,
    /// #463 S1-3: how the frame after the operation was taken (#463 S1-2's record of the loop).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub after_capture: Option<AfterCaptureRecord>,
    /// #463 S1-5: when the completed receipt was recorded, on the Lab's clock as a click's
    /// `executed_at_unix_ms` is; absent on every operation an earlier build recorded.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub executed_at_unix_ms: Option<u64>,
}

/// An application operation without a completed receipt (it may have run), or a completed
/// one moved aside by `--reopen-step`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ApplicationAttempt {
    /// The receipt state (`failed`, `completed`, …) or `none` without a receipt.
    pub receipt_state: String,
    pub runtime_code: Option<String>,
    pub request_id: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RecordedFrame {
    pub frame_id: String,
    pub role: String,
    pub path: String,
    pub sha256: String,
    pub width: u32,
    pub height: u32,
    pub byte_count: u64,
    pub source: String,
    pub runtime_artifact: Option<OpaqueJson>,
    pub capture_backend: Option<String>,
    pub freshness: Option<OpaqueJson>,
    pub recorded_at_unix_ms: u64,
    pub superseded: bool,
    /// #463 R2 fix 1: the size a frame was given at, when the Lab converted it to the recording's
    /// size as the Runtime converts a frame of a pure scale: an ending's frame (`frames.rs`,
    /// `scaled_to_recording`) and, from the owner's direction of 12-20 (the coordinator's rulings of
    /// 12-20 on recording on a scaled display, item 13), any device frame of a display that is a
    /// pure scale of the recording's base (`display_base::recorded_png`), the device frame's size;
    /// absent on every frame the Lab did not convert, so that a recording without one is
    /// byte-identical to one an earlier build wrote.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scaled_from: Option<RecordSize>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MarkFamily {
    Template,
    Color,
    ColorDigest,
    Ocr,
    Check,
    /// #411 Lab B-9: a value test whose sides are inline OCR reads (`value_test`).
    ValueTest,
}

impl MarkFamily {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Template => "template",
            Self::Color => "color",
            Self::ColorDigest => "color_digest",
            Self::Ocr => "ocr",
            Self::Check => "check",
            Self::ValueTest => "value_test",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SelfTestStatus {
    Passed,
    Failed,
    NotEvaluated,
}

impl SelfTestStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Passed => "passed",
            Self::Failed => "failed",
            Self::NotEvaluated => "not_evaluated",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum SelfTestMargin {
    Digest {
        mean_milli: i64,
        max_cell: Option<i64>,
    },
    Value(f64),
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SelfTest {
    pub status: SelfTestStatus,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    pub frames: u32,
    pub single_sample: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub min_score: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub margin: Option<SelfTestMargin>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub matched_rect: Option<RecordRect>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub location_ambiguous: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_observed_distance: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mean_milli: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_cell: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub members: Option<BTreeMap<String, SelfTestStatus>>,
    /// Workflow #396 REC-4: the declared factors of a template mark with `scales`, in their
    /// declared order, that its template passed at on at least one frame.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub matched_scales_milli: Option<Vec<u32>>,
}

/// Workflow #396 REC-4 (REC-5): the factors a template mark is resampled by and searched at, as
/// the task's `verify_templates[].scales` declares them.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TemplateScalesSpec {
    pub factors_milli: Vec<u32>,
}

/// Workflow #396 REC-4 (REC-7): the gray range of the template pixels a template mark scores,
/// as the task's `verify_templates[].mask` declares it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub enum TemplateMaskSpec {
    Range { lower: u8, upper: u8 },
}

/// Workflow #396 REC-4 (REC-2): a second place within this margin of the best match fails a
/// template mark, as the task's `verify_templates[].unique` declares it; #463 L2: and a second
/// matching block fails a located-text mark, as the task's `ocr_targets[].unique` declares it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TemplateUniqueSpec {
    pub margin_milli: u32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MarkCrop {
    pub path: String,
    pub sha256: String,
    pub width: u32,
    pub height: u32,
    pub asset: String,
}

/// The OCR declaration fields of a task 0.9 `ocr_targets[]` entry; all are required, `locate`
/// is the one optional member.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OcrSpec {
    pub languages: Vec<String>,
    pub timeout_ms: u64,
    pub match_mode: String,
    pub expected: Vec<String>,
    pub case_sensitive: bool,
    pub minimum_confidence: f64,
    pub model_ref: String,
    pub model_sha256: String,
    /// #463 L2: a located-text mark finds one of its `expected` names block by block, as the
    /// task's `ocr_targets[].locate` declares it (`contracts/ocr-fields.md`, "Located text"); a
    /// click may follow the box it finds. Absent on every other OCR mark.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub locate: Option<OcrLocateSpec>,
}

/// #463 L2: the `locate` of a located-text mark, member for member as the task's
/// `ocr_targets[].locate` declares it; every member is the author's, with no Lab default. The
/// Runtime's declaration rules (a `line_merge` exactly with `detect`, the cell grid inside the
/// region, 1 to 64 cells) are applied when the mark is recorded.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OcrLocateSpec {
    pub normalize: OcrLocateNormalizeSpec,
    pub blocks: OcrLocateBlocksSpec,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub line_merge: Option<OcrLocateLineMergeSpec>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cells: Option<OcrLocateCellsSpec>,
}

/// #463 L2: the normalization of blocks and `expected` names (`identity_v1`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum OcrLocateNormalizeSpec {
    #[serde(rename = "identity_v1")]
    IdentityV1,
}

/// #463 L2: how the provider cuts the region into blocks (`detect` or `region`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OcrLocateBlocksSpec {
    Detect,
    Region,
}

/// #463 L2: `"none"` or `{"gap_factor": n}`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum OcrLocateLineMergeSpec {
    Keyword(OcrLocateLineMergeKeywordSpec),
    Factor(OcrLocateGapFactorSpec),
}

/// #463 L2: the line merge keyword `none`, which merges no boxes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum OcrLocateLineMergeKeywordSpec {
    #[serde(rename = "none")]
    NoMerge,
}

/// #463 L2: the folder's line merge with this factor in place of its own.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OcrLocateGapFactorSpec {
    pub gap_factor: u32,
}

/// #463 L2: a grid of cells relative to the region's top-left corner, cell
/// `k = row * columns + column`; the click box of a following click is the cell holding the found
/// name.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OcrLocateCellsSpec {
    pub x: i64,
    pub y: i64,
    pub width: i64,
    pub height: i64,
    pub pitch_x: i64,
    pub pitch_y: i64,
    pub columns: i64,
    pub rows: i64,
}

/// #411 Lab B-9: one side of a value-test mark, an inline OCR read. The package declares it as
/// the OCR target `<mark id>/left` or `<mark id>/right` with the region, languages, timeout,
/// minimum confidence and model, and the value test reads that target's text with `trim`,
/// `value` and `part`. `mul` and `add` are declared on the right side only, and there both.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ValueTestSide {
    pub region: RecordRect,
    pub languages: Vec<String>,
    pub timeout_ms: u64,
    pub minimum_confidence: f64,
    pub model_ref: String,
    pub model_sha256: String,
    pub trim: OcrValueTrim,
    pub value: ValueTestValue,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub part: Option<ValueTestPart>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mul: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub add: Option<i64>,
}

/// #411 Lab B-9: the value a side reads; without `format` the Runtime parses `ascii_decimal`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub enum ValueTestValue {
    UnsignedInteger {
        min: u64,
        max: u64,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        format: Option<OcrUnsignedIntegerFormat>,
    },
}

/// #411 Lab B-9: which part of a `current_capacity` text a side reads.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ValueTestPart {
    Current,
    Capacity,
}

/// #411 Lab B-9: the right side `{"const": n}`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ValueTestConst {
    #[serde(rename = "const")]
    pub constant: u64,
}

/// #411 Lab B-9: the right side of a comparison: a constant, or another side with `mul` and
/// `add`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum ValueTestRight {
    Const(ValueTestConst),
    Side(Box<ValueTestSide>),
}

/// #411 Lab B-9: a value-test mark as declared (`recording.json` `value_test`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ValueTestSpec {
    pub left: ValueTestSide,
    pub op: ValueTestOp,
    /// Absent exactly for `parses`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub right: Option<ValueTestRight>,
}

impl ValueTestSpec {
    /// The OCR targets the package declares for the sides of the value test `id`, as
    /// `(target id, side)`: `<id>/left`, and `<id>/right` when the right side is read.
    pub fn sides(&self, id: &str) -> Vec<(String, &ValueTestSide)> {
        let mut sides = vec![(value_test_side_id(id, "left"), &self.left)];
        if let Some(ValueTestRight::Side(right)) = &self.right {
            sides.push((value_test_side_id(id, "right"), right.as_ref()));
        }
        sides
    }
}

/// #411 Lab B-9: the id of a value test's side target, `<id>/left` or `<id>/right`.
pub(crate) fn value_test_side_id(id: &str, side: &str) -> String {
    format!("{id}/{side}")
}

/// #482 R1 (`contracts/lab-recording.md`, "Reading a number"): the reading an OCR mark declares,
/// the members of the entry task's `resource_readings` entry `record stop` writes for it
/// (`contracts/resource-readings.md`): its `id`, the instance fact `fact_key` it writes, the
/// `value` its text is parsed as, its confidence floor and how long the fact stays valid. The
/// entry's page is the mark's, its target the mark's own OCR target and its `trim`
/// `whitespace_v1`; the contract crate's rules of a declaration and of a task's readings judge it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ReadingSpec {
    pub id: String,
    pub fact_key: String,
    pub value: ResourceReadingType,
    pub minimum_confidence_milli: u16,
    pub valid_for_ms: u64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RecordedMark {
    pub id: String,
    pub family: MarkFamily,
    pub step: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub transition_of: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub region: Option<RecordRect>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub search: Option<RecordRect>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub threshold: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub metric: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub crop: Option<MarkCrop>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expected: Option<[u8; 3]>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_distance: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub columns: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rows: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cells: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub exclude_cells: Option<Vec<u32>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_mean_milli: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_cell: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ocr: Option<OcrSpec>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub all_of: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub any_of: Option<Vec<String>>,
    /// Workflow #396 REC-4: a template mark's factors (REC-5), mask (REC-7) and margin of
    /// uniqueness (REC-2), as declared; #463 L2: a located-text mark's margin of uniqueness.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scales: Option<TemplateScalesSpec>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mask: Option<TemplateMaskSpec>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unique: Option<TemplateUniqueSpec>,
    /// #411 Lab B-9: a value-test mark's declaration; such a mark has no `region`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub value_test: Option<ValueTestSpec>,
    /// #482 R1: the reading an OCR mark declares; absent on every other mark, so that a recording
    /// without one is byte-identical to one an earlier build wrote.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reading: Option<ReadingSpec>,
    /// LINEAR-IDENTITY (`contracts/lab-recording.md`, "Reading the choice back on the next step"):
    /// on an OCR mark of the step right after a select step, that select step's serial number: the
    /// mark reads, once the select's tap arrived, the name the select chose. Absent on every other
    /// mark, so that a recording without one is byte-identical to one an earlier build wrote.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub identity_of: Option<u32>,
    pub self_test: SelfTest,
    pub created_at_unix_ms: u64,
    /// Workflow #434 LAB-2 (`contracts/lab-two-entries.md` §4.2, §4.3 "Recordings"): the initiator
    /// word of the process that added the mark.
    pub initiator: String,
}

impl RecordedMark {
    pub fn check_members(&self) -> &[String] {
        self.all_of
            .as_deref()
            .or(self.any_of.as_deref())
            .unwrap_or(&[])
    }

    /// #411 Lab B-9: every target id the package declares for the mark: its own id and, for a
    /// value test, the ids of its side targets.
    pub fn target_ids(&self) -> Vec<String> {
        let mut ids = vec![self.id.clone()];
        if let Some(test) = &self.value_test {
            ids.extend(test.sides(&self.id).into_iter().map(|(id, _)| id));
        }
        ids
    }

    /// Workflow #396 REC-4: a template mark that declares factors, a mask or uniqueness. Its
    /// self-test evaluates it as the Runtime evaluates the target the package declares for it.
    pub fn declares_exact_template(&self) -> bool {
        self.scales.is_some() || self.mask.is_some() || self.unique.is_some()
    }

    /// #463 L2: an OCR mark that declares `locate`, which a click may follow.
    pub fn locates_text(&self) -> bool {
        self.family == MarkFamily::Ocr && self.ocr.as_ref().is_some_and(|ocr| ocr.locate.is_some())
    }

    /// LINEAR-IDENTITY: an OCR mark that reads a select step's choice back (`identity_of`), which
    /// is no mark of its step's page.
    pub fn reads_choice_back(&self) -> bool {
        self.identity_of.is_some()
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ClickRetry {
    pub max_attempts: u32,
    pub interval_ms: u64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ClickExecution {
    pub point: RecordPoint,
    pub point_rule: String,
    pub effect: String,
    pub carrier_package: Option<OpaqueJson>,
    pub req_id: Option<OpaqueJson>,
    pub correlation_id: Option<OpaqueJson>,
    pub action_id: Option<OpaqueJson>,
    pub lease_id: Option<OpaqueJson>,
    pub failure: Option<OpaqueJson>,
    pub before: Option<OpaqueJson>,
    pub after: Option<OpaqueJson>,
    pub executed_at_unix_ms: u64,
    /// Workflow #390 LAB-2: where an executed drag or long press ended (a long press ends where
    /// it began) and how long it took.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub to_point: Option<RecordPoint>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub duration_ms: Option<u64>,
    /// Workflow #406 T4: how the Lab drew the pressed points when it was given a seed (the
    /// evidence of `point_rule`'s draw: its algorithm, action seed, boxes and parameters).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sampling: Option<InputSamplingEvidence>,
    /// #463 S1-1 (`contracts/lab-recording.md`, "Recording while playing"): on a press recorded by
    /// the command that makes it (`tap`, `swipe` or `long-tap --record`), the id of the step's live
    /// primary frame when the press was committed: what was on the screen. Absent on every other
    /// press, as are the two members below, so that a recording without such a press is
    /// byte-identical to one an earlier build wrote.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub before_frame: Option<String>,
    /// #463 S1-1: on such a press, the id of the first frame that arrived after it: what the
    /// screen became. #463 S1-2: the last capture of the press's own after loop, written once when
    /// the loop ends (fix round 3: also when a later capture failed); the first frame that opens a
    /// step after it only when the loop kept nothing (its first capture could not be taken).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub after_frame: Option<String>,
    /// #463 S1-1: on such a press, how the frame after it was taken.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub after_capture: Option<AfterCaptureRecord>,
    /// #463 S1-1 fix round 3: on such a press, `true` when it was sent on a frame its command
    /// captured and did not store (the open step carries marks, made on its stored frame), so
    /// that `before_frame` names the stored frame and not the frame the press was sent on. Absent
    /// (false) on every other press, so that every recording without one is byte-identical to
    /// one an earlier build wrote.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub sent_on_unstored_capture: bool,
}

/// #463 S1-1 (`contracts/lab-recording.md`, "Recording while playing"): how the frame after a
/// press recorded by the command that makes it was taken. #463 S1-2: the screen is captured until
/// it is still, and these are the parameters as the press took them and what the loop did: the
/// wait before the first capture (`after_ms`), the time from the start of one capture to the start
/// of the next (`interval_ms`), how long the screen must not change to be still (`still_ms`; 0: no
/// stillness test), the bound after the first capture (`still_max_ms`), whether the screen was
/// found still (`still`: `true`, `false` at the bound, `None` when no test ran or the loop did not
/// finish), the time from the press to the start of the last capture (`waited_ms`), how many
/// captures it took (`captures`) and how many of them it kept beside the last, the frame after
/// (`kept`, `captures - 1`). Fix round 3: `unfinished` when a capture after the first could not be
/// taken, so that the loop ended there and kept what it had taken (absent otherwise). A record
/// without `interval_ms` and `still_ms` (S1-1's build wrote one capture after the wait) reads as
/// one whose screen after was not tested.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AfterCaptureRecord {
    pub after_ms: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub interval_ms: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub still_ms: Option<u64>,
    pub still_max_ms: u64,
    pub still: Option<bool>,
    pub waited_ms: u64,
    pub captures: u32,
    pub kept: u32,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub unfinished: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StepClick {
    /// The click rectangle on the primary frame; a click that follows a template is executed
    /// and shown with it while recording.
    pub rect: RecordRect,
    pub source: String,
    pub from: Option<String>,
    /// Workflow #396 REC-4: the template mark the package's click follows.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub follow: Option<ClickFollow>,
    /// Workflow #390 LAB-2: a drag from `rect` or a long press at `rect`'s one point instead of a
    /// tap.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gesture: Option<ClickGesture>,
    pub retry: Option<ClickRetry>,
    pub declared_at_unix_ms: u64,
    pub execution: Option<ClickExecution>,
    pub attempts: Vec<ClickExecution>,
    pub needs_review: bool,
}

/// Workflow #396 REC-4: how the package's click follows a template mark. `target` clicks the
/// match box; `offset` clicks the match box's top-left corner plus `offset`, which is the
/// declared rectangle minus the crop's top-left corner (scaled by the factor the template
/// matched at, for a template with `scales`). #463 L2: or a located-text mark: its box is the
/// found block, or the declared cell holding it, and `offset` is the declared rectangle minus that
/// box's top-left corner on the primary frame, fixed when the click is declared.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ClickFollow {
    pub mark_id: String,
    pub form: ClickFollowForm,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub offset: Option<RecordRect>,
    /// #463 L2 fix 1: the `expected` names of the followed located-text mark were changed after
    /// the step's click was executed, so the recorded press is not what the package presses: the
    /// package presses where the new names are found. Absent (false) on every other click.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub names_changed_after_press: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ClickFollowForm {
    Target,
    Offset,
}

/// Workflow #390 LAB-2: the gesture of a step whose effect is not a tap. A `drag` presses a
/// point of the step's click rectangle, moves to a point of `to` and lifts there after
/// `duration_ms` (a fast drag is a swipe); the package declares it as a `drag` click, whose two
/// rectangles the kernel samples like a tap's. A `long_press` holds a point of the step's click
/// rectangle for `duration_ms`; the package declares it as a `long_press` click with that box
/// (Workflow #390 lpbox), in which the kernel picks the point it holds. #411 Lab BD: a
/// `single_touch_drag_with_vertical_brake_v1` presses a point of the step's click rectangle,
/// moves to a point of the box `corner`, holds there and brakes 100 px up before it lifts, with
/// the Runtime's fixed timings; the package declares it as that click, and a Lab operation does
/// not press it. Workflow #406 T4: a `single_touch_path_drag_v1` turns `turns` times inside the
/// step's click rectangle (its box) in one touch, each segment at least `min_segment_px` long,
/// over `duration_ms` with `corner_hold_ms` at each inner corner; the package declares it as
/// that click, the kernel generates its path, and a Lab operation does not press it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum ClickGesture {
    Drag {
        to: RecordRect,
        duration_ms: u64,
    },
    LongPress {
        duration_ms: u64,
    },
    #[serde(rename = "single_touch_drag_with_vertical_brake_v1")]
    SingleTouchDragWithVerticalBrakeV1 {
        corner: RecordRect,
    },
    #[serde(rename = "single_touch_path_drag_v1")]
    SingleTouchPathDragV1 {
        turns: u64,
        min_segment_px: u64,
        duration_ms: u64,
        corner_hold_ms: u64,
    },
}

impl ClickGesture {
    pub fn duration_ms(self) -> u64 {
        match self {
            Self::Drag { duration_ms, .. } | Self::LongPress { duration_ms } => duration_ms,
            // #411 Lab BD: the horizontal move, the hold at the corner and the brake.
            Self::SingleTouchDragWithVerticalBrakeV1 { .. } => {
                SEGMENTED_SWIPE_HORIZONTAL_DURATION_MS
                    + SEGMENTED_SWIPE_CORNER_HOLD_MS
                    + SEGMENTED_SWIPE_BRAKE_DURATION_MS
            }
            // Workflow #406 T4: its segments and a hold at each of its `turns` inner corners.
            Self::SingleTouchPathDragV1 {
                turns,
                duration_ms,
                corner_hold_ms,
                ..
            } => duration_ms.saturating_add(turns.saturating_mul(corner_hold_ms)),
        }
    }

    pub fn kind(self) -> &'static str {
        match self {
            Self::Drag { .. } => "drag",
            Self::LongPress { .. } => "long_press",
            Self::SingleTouchDragWithVerticalBrakeV1 { .. } => {
                "single_touch_drag_with_vertical_brake_v1"
            }
            Self::SingleTouchPathDragV1 { .. } => "single_touch_path_drag_v1",
        }
    }
}

impl StepClick {
    /// A Performed execution is on record.
    pub fn executed(&self) -> bool {
        self.execution
            .as_ref()
            .is_some_and(|execution| execution.effect == "performed")
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum StepTransition {
    Page {
        frames: Vec<RecordedFrame>,
        marks: Vec<RecordedMark>,
        reused: Vec<String>,
        timeout_ms: Option<u64>,
        source: String,
        converted_step: Option<u32>,
    },
    Window {
        min_ms: u64,
        max_ms: u64,
    },
}

impl StepTransition {
    pub fn kind(&self) -> &'static str {
        match self {
            Self::Page { .. } => "page",
            Self::Window { .. } => "window",
        }
    }
}

/// `record mark` input; the flag form is converted into this request.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MarkRequest {
    pub schema_version: String,
    #[serde(default)]
    pub step: Option<u32>,
    #[serde(default)]
    pub frame: Option<String>,
    #[serde(default)]
    pub samples: Vec<String>,
    #[serde(default)]
    pub page: Option<String>,
    #[serde(default)]
    pub add: Vec<MarkSpec>,
    #[serde(default)]
    pub reuse: Vec<String>,
    #[serde(default)]
    pub remove: Vec<String>,
    #[serde(default)]
    pub click: Option<ClickSpec>,
    #[serde(default)]
    pub click_guard: Option<String>,
    #[serde(default)]
    pub retry: Option<ClickRetry>,
    /// Replaces the step's declared effect (a click or an application operation).
    #[serde(default)]
    pub replace_click: bool,
    #[serde(default)]
    pub transition: Option<TransitionSpec>,
    #[serde(default)]
    pub replace_transition: bool,
    #[serde(default)]
    pub step_action: Option<StepAction>,
    /// `{"action": "launch|restart|stop|force-stop"}`: the step's effect is that application
    /// operation (R24).
    #[serde(default)]
    pub application: Option<ApplicationSpec>,
    /// `true` marks the step optional, `false` clears it (Workflow #339).
    #[serde(default)]
    pub optional: Option<bool>,
    /// The settle of `optional: true` (0..=60000); only with it.
    #[serde(default)]
    pub optional_settle_ms: Option<u64>,
    /// Workflow #390 LAB-2: marks of other steps that must not pass on the step's page; `remove`
    /// takes one off again.
    #[serde(default)]
    pub forbid: Vec<String>,
    /// Workflow #390 LAB-2: the own template mark that anchors the step's page.
    #[serde(default)]
    pub anchor: Option<String>,
    /// Workflow #390 LAB-2: the step's page has no anchor any more.
    #[serde(default)]
    pub clear_anchor: bool,
    /// #463 R1 (request form only): the step chooses in a list of fixed slots by the name read in
    /// each slot; its click is the slot the decision selects for `pressed` on the primary frame.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub select: Option<SelectSpec>,
    /// #463 R1 fix 1 (request form only): the step's select is taken off; an executed click the
    /// select took over gets back its own rectangle, source and mark (`select.click_before`).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub clear_select: bool,
    /// #463 R2: an ending the stopped recording takes after its last press (`record mark
    /// --ending`); alone in the request.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ending: Option<EndingSpec>,
    /// #463 R2: the outcome key of the ending the stopped recording gives up (`record mark
    /// --remove-ending <k>`); alone in the request.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub remove_ending: Option<String>,
    /// #463 R4: an optional step the stopped recording inserts after the effect of one of its
    /// steps (`record mark --optional-after <k>`); alone in the request.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub optional_after: Option<OptionalAfterSpec>,
    /// #463 R4: the serial number of an inserted optional step the stopped recording gives up
    /// (`record mark --remove-inserted <n>`); alone in the request.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub remove_inserted: Option<u32>,
    /// #506 T2: a press step the stopped recording inserts on the page of one of its steps, before
    /// that step's effect (`record mark --insert-before <k>`); alone in the request, and given up
    /// with `remove_inserted`. Absent on a request without it, which is then byte for byte what it
    /// was.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub insert_before: Option<InsertBeforeSpec>,
    /// #506 T3: the loop the stopped recording declares over steps of its path (`record mark
    /// --loop-first <a> --loop-last <b> --rounds-at-most <n> --round-ms <ms>`, `--continue
    /// <mark>`), in place of any it held; alone in the request. Absent on a request without it,
    /// which is then byte for byte what it was.
    #[serde(default, rename = "loop", skip_serializing_if = "Option::is_none")]
    pub step_loop: Option<RecordingLoop>,
    /// #506 T3: the stopped recording gives up its loop (`record mark --remove-loop`); alone in the
    /// request.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub remove_loop: bool,
    /// LINEAR-AGAIN: the block the stopped recording declares to go through again (`record mark
    /// --again-first <a> --again-last <b> --again-at-most <n> --again-settle-ms <ms>`,
    /// `--again-frame <png>`), in place of any it held; alone in the request. Absent on a request
    /// without it, which is then byte for byte what it was.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub again: Option<AgainSpec>,
    /// LINEAR-AGAIN: the stopped recording gives up its `again` (`record mark --remove-again`);
    /// alone in the request.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub remove_again: bool,
    /// #463 S2-5 (`contracts/lab-recording.md`, "Drawing a box"): boxes drawn on the step's primary
    /// frame, each a region the step's page is recognized by or the region its click presses;
    /// absent on a request without one, which is then byte for byte what it was.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub boxes: Vec<BoxSpec>,
    /// #463 S2-6 (request form only, as `select`; `contracts/lab-recording.md`, "Marking a choice
    /// first"): `true` marks the step as holding a choice, refined later by its `select`; `false`
    /// takes the mark off (fix round 1: on a step without it `record_select_invalid`,
    /// `no_choice`); absent leaves it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub choice: Option<bool>,
    /// #463 KR-1 (`contracts/lab-recording.md`, "Key steps"): `{"key": "back"}` declares the step's
    /// effect the back key (`--key back`), `false` takes it back (`--no-key`); absent or `null`
    /// changes nothing, and a request without it is byte for byte what it was.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub key: Option<KeyRequest>,
}

/// #463 S2-5: what a box drawn on the step's primary frame is for: a region the step's page is
/// recognized by (a template mark), or the region its click presses.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BoxUse {
    Recognize,
    Press,
}

/// #463 S2-5: a box drawn as a person draws one on a screenshot: two opposite corners, in any
/// order, in the pixels of the step's primary frame, both inside the box.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BoxSpec {
    #[serde(rename = "use")]
    pub usage: BoxUse,
    pub corners: [RecordPoint; 2],
}

/// #463 R1 (`contracts/lab-recording.md`, "Selecting in a list"): a select over fixed slots, the
/// step's effect in place of a click. `record stop` generates its layout (`fixed_slots`, the one
/// identity feature `name` over `names`), an OCR target per slot, the select operation with its
/// `on_empty` end, the package's `ordered` variable `wanted.name` whose default is `[default]`
/// (#463 S2-6, fix round 1: of every select, marked as a choice or not), and the policy document
/// whose one gate `wanted.<name>` reads it; #463 SEL-F: of a select whose `wanted.fixed` gives the
/// item the package itself looks for, no variable, and a policy document that compares the name
/// with those literals.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SelectSpec {
    /// 1 to [`LAB_RECORDING_MAX_SELECT_SLOTS`] slots, slot `k` the candidate with instance index
    /// `k`. #463 S2-9a: none beside `rows`, which excludes them (absent then, so that a select
    /// over fixed slots is byte for byte what an earlier build wrote).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub slots: Vec<SelectSlotSpec>,
    /// #463 S2-9a (`contracts/lab-recording.md`, "A scrolling choice: reading the list to its
    /// end"): the rows of a list read across its screens, in place of `slots`, with `scan`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rows: Option<SelectRowsSpec>,
    /// #463 S2-9a: the list the rows scroll in, its two ends and the kind of the scrolling choice,
    /// with `rows`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scan: Option<SelectScanSpec>,
    /// The OCR members every slot's name is read with.
    pub read: SelectReadSpec,
    /// The identity domain: every name the list may show.
    pub names: Vec<SelectNameSpec>,
    /// How a read text is mapped to a name (`ocr_aliases`).
    #[serde(rename = "match")]
    pub matching: SelectMatchSpec,
    /// The wanted value: its name (the parameter grammar) and its value, one of `names`; #463
    /// SEL-F: or the names the package itself looks for, fixed.
    pub wanted: SelectWantedSpec,
    /// The name the agent presses now, as a demonstration; absent means the first name the wanted
    /// value looks for (`wanted.default`, or #463 SEL-F the first of `wanted.fixed`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pressed: Option<String>,
    /// The key of the run's normal end when the wanted name is on no slot; absent means
    /// `<task_id>_not_found`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub on_empty_key: Option<String>,
    /// How the choice is confirmed on a fresh frame; absent is the kernel's default
    /// (`candidate_set`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub confirm: Option<SelectConfirmSpec>,
    /// #482 S1 (`contracts/lab-recording.md`, "Checks on a card"): up to
    /// [`LAB_RECORDING_MAX_SELECT_CHECKS`] checks each slot or row must pass to be chosen, each a
    /// `passed` feature of the layout and a `boolean_equals` gate of the policy. Absent, nothing is
    /// written, so a select without checks is byte for byte what an earlier build wrote.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub checks: Vec<SelectCheckSpec>,
}

/// #482 S1: the most checks one select declares: a layout holds at most 8 features, one of them
/// the name.
pub const LAB_RECORDING_MAX_SELECT_CHECKS: usize = 7;

/// #482 S1 (`contracts/lab-recording.md`, "Checks on a card"): one check of a select: its name
/// (the layout's feature and the policy's field, `^[a-z][a-z0-9_]{0,31}$`, not `name`), the region
/// it reads, relative to the top-left corner of each slot's rectangle or of the row, how it reads
/// it (`read`), and whether the card is chosen only where it holds (`want: true`) or only where it
/// does not (`want: false`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SelectCheckSpec {
    pub name: String,
    pub region: RecordRect,
    pub want: bool,
    pub read: SelectCheckRead,
}

/// #482 S1: how a check reads its region, by its `kind`. `template`, `color` and `color_digest`
/// are measured on the step's own frame (a select of fixed slots: its primary frame; a scrolling
/// select: the list's first screen) at `from`, a rectangle of the region's size: the template's
/// picture is cut there, the colour's mean and the digest's cells are measured there.
/// `ocr_contains` reads the region with the select's OCR members and holds where the read text
/// contains `text` (case-insensitive).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum SelectCheckRead {
    Template {
        from: RecordRect,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        threshold_milli: Option<u16>,
    },
    Color {
        from: RecordRect,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        max_distance: Option<u16>,
    },
    ColorDigest {
        from: RecordRect,
        columns: u32,
        rows: u32,
        max_mean_milli: u32,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        max_cell: Option<u32>,
    },
    OcrContains {
        text: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        minimum_confidence_milli: Option<u16>,
    },
}

impl SelectCheckRead {
    /// The rectangle of the step's own frame the check is measured or cut at; `None` for a text.
    pub fn from_rect(&self) -> Option<RecordRect> {
        match self {
            Self::Template { from, .. }
            | Self::Color { from, .. }
            | Self::ColorDigest { from, .. } => Some(*from),
            Self::OcrContains { .. } => None,
        }
    }
}

/// #482 S1: what the self-test measured of a `color` or `color_digest` check at its `from` on the
/// step's own frame: the colour's mean (`expected`) or the digest's cells (`cells`), which `record
/// stop` writes into the check's targets.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SelectCheckMeasure {
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expected: Option<[u8; 3]>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cells: Option<String>,
}

/// #482 S1: the checks of one slot or row on one frame, each by its name: `passed` where it holds
/// as the check wants it, `failed` where it does not, `unknown` where it read nothing the policy can
/// compare.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SelectSlotChecks {
    pub slot: u32,
    pub checks: BTreeMap<String, SelectCheckVerdict>,
}

/// #482 S1: one check's verdict on one slot or row.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SelectCheckVerdict {
    Passed,
    Failed,
    Unknown,
}

impl SelectSpec {
    /// The name the demonstration presses: `pressed`, else the first name the wanted value looks
    /// for (its default, or #463 SEL-F the first of `fixed`).
    pub fn pressed_name(&self) -> &str {
        self.pressed
            .as_deref()
            .unwrap_or_else(|| self.wanted.first())
    }

    /// #463 SEL-F: whether the package's own policy document, read as a run handed no value reads
    /// it, keeps the pressed name alone (the variable's default is the pressed name, or `fixed` is
    /// that one name), so that the pressed name's decision is the default's. Otherwise the
    /// self-test and the self-checks decide the pressed name with R1's document holding it alone.
    pub(crate) fn keeps_pressed_alone(&self) -> bool {
        self.wanted.looked_for() == [self.pressed_name()]
    }
}

/// #463 R1: the most slots one select declares, the projection's OCR budget of one frame.
pub const LAB_RECORDING_MAX_SELECT_SLOTS: usize = 16;

/// #463 R1: one slot: its rectangle, the box a tap is drawn in (absent: the rectangle) and the
/// region its name is read in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SelectSlotSpec {
    pub rect: RecordRect,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub click: Option<RecordRect>,
    pub name: RecordRect,
}

impl SelectSlotSpec {
    /// The box a tap on the slot is drawn in.
    pub fn click_rect(&self) -> RecordRect {
        self.click.unwrap_or(self.rect)
    }
}

/// #463 R1: the OCR members of the slots' name reads. #463 SEL-2L-a (`contracts/lab-recording.md`,
/// "Reading names by detecting blocks"): `blocks` and `line_merge`, together or neither, in the
/// words of a layout's shared read: a select of fixed slots reads its names by detecting their
/// blocks, in one read of its slots' name boxes per frame. Absent, they are not written, so a
/// select without them is byte for byte what an earlier build wrote.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SelectReadSpec {
    pub languages: Vec<String>,
    pub timeout_ms: u64,
    pub minimum_confidence_milli: u16,
    pub model_ref: String,
    pub model_sha256: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub blocks: Option<SelectReadBlocks>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub line_merge: Option<SelectLineMerge>,
    /// #463 SEL-GRID G2 (`contracts/lab-recording.md`, "Reading names by detecting blocks"): the
    /// lines a name box holds, the words of a layout's `shared_ocr.lines`; only with `blocks`.
    /// Absent, it is not written, so a select without it is byte for byte what it was.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lines: Option<SelectReadLines>,
}

/// #463 SEL-GRID G2: a name box holds at most `max` lines of `line_height` pixels of the
/// package's base. Their bounds (1 to 3 lines, at least 8 pixels) are the kernel's, which the Lab
/// does not copy: another value is refused by the kernel's admission of the probe at the
/// self-test (`record_select_invalid`, `kernel_refused`). OCR-BAND (`package` revision 42): an
/// optional `band_height`, the words of `shared_ocr.lines.band_height`, held to its bounds (8 to
/// `line_height`) by the same admission; absent, it is not written.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SelectReadLines {
    pub max: u8,
    pub line_height: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub band_height: Option<u32>,
}

/// #463 SEL-2L-a: how a select's names are cut into blocks, the word of a layout's
/// `shared_ocr.blocks`: `detect`, the text detector over the slots' name boxes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SelectReadBlocks {
    Detect,
}

/// #463 SEL-2L-a: how the detected boxes of a select's names are merged into lines, the words of
/// a layout's `shared_ocr.line_merge`: `"none"` or `{"gap_factor": n}`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum SelectLineMerge {
    Keyword(SelectLineMergeKeyword),
    Factor(SelectGapFactor),
}

/// #463 SEL-2L-a: `"none"`: no two boxes merge.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum SelectLineMergeKeyword {
    #[serde(rename = "none")]
    Never,
}

/// #463 SEL-2L-a: the model folder's line merge with this factor in place of its own (its bound is
/// the kernel's, which refuses another at the probe's admission).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SelectGapFactor {
    pub gap_factor: u32,
}

/// #463 R1: one name of the identity domain: its id and the texts it is read as.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SelectNameSpec {
    pub id: String,
    pub aliases: Vec<String>,
}

/// #463 R1: the `ocr_aliases` mapping's distance and margin.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SelectMatchSpec {
    pub max_distance: u16,
    pub minimum_margin: u16,
}

/// #463 R1: the wanted value: its name and its default; #463 S2-6 fix round 1: in the package the
/// `ordered` variable of that name, its default the one name `default`. #463 SEL-F
/// (`contracts/lab-recording.md`, "A select the package fixes"): exactly one of `default` and
/// `fixed`; `fixed`, 1 to `min(32, names)` names each once in an order of preference, is the item
/// the package itself looks for: no variable, the policy document comparing the name with those
/// literals. A select without `fixed` is written byte for byte as before. LAB-SELECT-B
/// (`contracts/lab-recording.md`, "A variable a rule gives"): or neither, `given_by: "rule"` in
/// their place: a rule gives the variable's value, which has no default, and `pressed` names the
/// demonstrated name; a select without it is written byte for byte as before.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SelectWantedSpec {
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fixed: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub given_by: Option<SelectGivenBy>,
}

/// LAB-SELECT-B: who gives the value of a select's variable in place of a default: `"rule"`, the
/// rule that dispatches the run (`contracts/package-variables.md`, "A variable a rule gives").
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SelectGivenBy {
    Rule,
}

impl SelectWantedSpec {
    /// LAB-SELECT-B: whether the request says that a rule gives the variable's value
    /// (`given_by: "rule"`), so that the package declares it with `given_by` and no default.
    pub fn rule_given(&self) -> bool {
        self.given_by.is_some()
    }

    /// #463 SEL-F: the names a run handed no value looks for, in their order: `fixed`, else the
    /// default alone.
    pub fn looked_for(&self) -> Vec<&str> {
        match &self.fixed {
            Some(fixed) => fixed.iter().map(String::as_str).collect(),
            None => self.default.as_deref().into_iter().collect(),
        }
    }

    /// #463 SEL-F: the first of [`Self::looked_for`]; empty only for a declaration the shape's
    /// check refuses (neither `default` nor `fixed`, or an empty `fixed`).
    pub fn first(&self) -> &str {
        match &self.fixed {
            Some(fixed) => fixed.first().map_or("", String::as_str),
            None => self.default.as_deref().unwrap_or_default(),
        }
    }

    /// #463 SEL-F: whether the package fixes the wanted item (`fixed`), so that it declares no
    /// variable for it.
    pub fn is_fixed(&self) -> bool {
        self.fixed.is_some()
    }
}

/// #463 R1: how a single-frame select over fixed slots confirms its choice (`track` needs a
/// `repeated_anchor` layout and is not offered).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SelectConfirmSpec {
    CandidateSet,
    Decision,
}

/// #463 S2-9a (`contracts/lab-recording.md`, "A scrolling choice: reading the list to its end"):
/// the rows of a list a scrolling select reads, each a rectangle of the list's first screen, the
/// agent's: one row (`row`), the anchor that repeats in every row (`anchor`), the region its name
/// is read in (`name`) and the box a tap is drawn in (`click`, absent: the row). LAB-SCAN-GEOM
/// (request form only): the part of the row its signature is taken from (`signature`, inside the
/// row; absent: the row), so that a select without it is byte for byte what it was.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SelectRowsSpec {
    pub row: RecordRect,
    pub anchor: RecordRect,
    pub name: RecordRect,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub click: Option<RecordRect>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub signature: Option<RecordRect>,
}

impl SelectRowsSpec {
    /// The box a tap on a row is drawn in, on the first screen.
    pub fn click_rect(&self) -> RecordRect {
        self.click.unwrap_or(self.row)
    }

    /// LAB-SCAN-GEOM: the part of a row its signature is taken from, on the first screen.
    pub fn signature_rect(&self) -> RecordRect {
        self.signature.unwrap_or(self.row)
    }
}

/// #463 S2-9a: the list a scrolling select reads and its two ends, the agent's rectangles: the
/// list's area (`list`), the start mark on the first screen (`start`) and the end mark on the
/// last screen after a forward swipe (`end`; absent while the demonstration never reached the
/// end, which `record ready` lists as `scan_end_not_recorded` for the kind `end`; #463 S2-9b: the
/// kind `wanted` may leave it out); the kind of the choice (`stop`, required: `end`, the list read
/// to its end, or `wanted`, straight to the wanted item); and the numbers given in place of the
/// ones the Lab measures (`numbers`, by name; absent: every one measured). LAB-SCAN-GEOM (request
/// form only): the area the scan tracks its rows in (`track`, around the list and inside the
/// frame; absent: the list), so that a select without it is byte for byte what it was.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SelectScanSpec {
    pub list: RecordRect,
    pub start: RecordRect,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub end: Option<RecordRect>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stop: Option<ScanStop>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub numbers: BTreeMap<String, u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub track: Option<RecordRect>,
}

impl SelectScanSpec {
    /// LAB-SCAN-GEOM: the area the scan tracks its rows in, on every screen.
    pub fn track_area(&self) -> RecordRect {
        self.track.unwrap_or(self.list)
    }
}

/// #463 S2-9a: the kind of a scrolling choice the agent states. `end`: what the list holds is not
/// known, so it is read to its end and then chosen. #463 S2-9b (`contracts/lab-recording.md`, "A
/// scrolling choice: straight to the wanted item"): `wanted`: the wanted item is known, so the
/// list is scrolled straight to it, and the scan stops early where it shows (`early_stop`); its
/// end mark may be left out.
/// #500 SEEK-REC (`contracts/lab-recording.md`, "A paged choice: straight to the wanted page"):
/// `seek`: a list of pages turned by two page controls, whose demonstration taps forward from the
/// first page to the last and back to the wanted one: the scan turns straight to the page that
/// shows the value a rule gives the package's variable, and reads that page alone.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ScanStop {
    End,
    Wanted,
    Seek,
}

/// #463 S2-9a: one number of a scrolling select's scan or layout that the Lab measures from the
/// agent's regions and the demonstration, or that the request gives in its place (`numbers`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ScanNumber {
    AdvanceMinContentStepPx,
    AdvanceMaxContentStepPx,
    AdvanceDurationMs,
    RepositionMaxContentStepPx,
    SettleIntervalMs,
    SettleTimeoutMs,
    PositionTolerancePx,
    EdgeMarginPx,
    SignatureColumns,
    SignatureRows,
    SignatureMaxDistanceMilli,
    MinOverlapInstances,
    SpacingColumns,
    SpacingMaxAxisGapPx,
    SpacingMaxTrailingGapPx,
    SpacingMaxCrossLeadPx,
    SpacingMaxCrossGapPx,
    MaxInstances,
    MaxViewports,
    MaxRepositionViewports,
    MaxMs,
    /// #500 SEEK-REC: a paged choice's alone: the page step of its page order, the threshold of
    /// the row's anchor and the threshold of every page's mark, each in thousandths.
    PageStepPx,
    AnchorThresholdMilli,
    PageMarkThresholdMilli,
}

/// #463 S2-9a: whether a number was measured by the Lab or given in the request. #463 S2-9b (the
/// coordinator's ruling after S2-9a's review): a number is labelled by what it is: `measured`, read
/// off the agent's regions or the demonstration; `default`, a constant of the generator the
/// contract names; `derived`, a stated formula over measured numbers; `given`, the request's.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ScanNumberOrigin {
    Measured,
    Given,
    Default,
    Derived,
}

/// #463 S2-9a: what a number is measured from: the list's and the row's extents along the axis
/// (`list_and_row`), the row's own extents (`row`), the first forward swipe as recorded
/// (`first_forward_swipe`), the fold's swipes and their after loops (`fold_swipes`), the rows the
/// demonstration's screens show (`screens`), the Runtime's frame-change bound
/// (`frame_change_bound`), the names read, by which every pair of rows matches (`names_read`), and
/// the moves, their settle and one screen's reads (`scan_moves`). #463 S2-9a fix round 1: a
/// constant of the generator, which the contract names (`generator`). #482 SC: the kernel's window
/// of the step over the list, the row and the numbers it reads (`overlap_window`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ScanNumberSource {
    OverlapWindow,
    ListAndRow,
    Row,
    FirstForwardSwipe,
    FoldSwipes,
    Screens,
    FrameChangeBound,
    NamesRead,
    ScanMoves,
    Generator,
    /// #500 SEEK-REC: a paged choice's: the first forward tap as recorded (`first_forward_tap`),
    /// the fold's taps and their after loops (`fold_taps`), the pages the demonstration showed
    /// (`pages`), the marks of those pages compared on every screen (`page_marks`), and the
    /// recording's own default template threshold (`recording_defaults`).
    FirstForwardTap,
    FoldTaps,
    Pages,
    PageMarks,
    RecordingDefaults,
}

/// #463 S2-9a: one number as the select's scan holds it: its value, whether it was measured or
/// given, what it is measured from, and, when given, the value the Lab measured (absent when it
/// could not measure it). Fix round 1: `origin` says what the number is (`measured`, `default`,
/// `derived` or `given`), and `measured`, beside a given one, is the value the Lab would have
/// written.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ScanNumberValue {
    pub name: ScanNumber,
    pub value: u64,
    pub origin: ScanNumberOrigin,
    pub from: ScanNumberSource,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub measured: Option<u64>,
}

/// #463 S2-9a: how a screen of the demonstration is met: the list's first screen (before the first
/// swipe), the screen after a forward swipe, the screen after a swipe back.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ScanScreenRole {
    First,
    Forward,
    Back,
}

/// #463 S2-9a: a region of a scrolling select, by the screen its image is taken from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ScanRegion {
    List,
    Row,
    Anchor,
    Name,
    Click,
    Start,
    End,
    /// #500 SEEK-REC: a page's mark, cut from that page's screen at the request's `start`.
    PageMark,
}

/// #463 S2-9a: one screen of the demonstration a scrolling select reads: the stored frame, the
/// folded swipe whose screen before (the first screen) or after it is, how it is met, the regions
/// whose images are taken from it, the names read on it in the order of its rows, and, on the
/// first screen and those after a forward swipe, the content offset the kernel's offline entry
/// aligned it at.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ScanScreen {
    pub frame: RecordedFrame,
    pub step: u32,
    pub role: ScanScreenRole,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub regions: Vec<ScanRegion>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub names: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub content_offset_px: Option<i64>,
    /// #500 SEEK-REC: of a paged choice, the page the screen shows, 0 the first; absent on every
    /// other screen, so that a scrolling select is byte for byte what an earlier build wrote.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub page: Option<u32>,
}

/// #463 S2-9a: a decision of the kernel's offline entry over the demonstration, by its kind:
/// `selected` with the name chosen and its position, `empty`, or the kind of a decision a run
/// fails on (`blocked`: an empty or insufficient decision beside an unknown position).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "result", rename_all = "snake_case")]
pub enum ScanDecision {
    Selected { name: String, position: u32 },
    Empty,
    Ambiguous,
    Insufficient,
    Blocked,
    Unknown,
}

/// #463 S2-9a: the content step one forward swipe of the demonstration gave, as the offline entry
/// aligned the screens around it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ScanMeasuredStep {
    pub step: u32,
    pub content_step_px: i64,
}

/// #463 S2-9a: the offline entry run once more for a name that no screen shows.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ScanAbsentRun {
    pub name: String,
    pub coverage: ScanCoverageState,
    pub decision: ScanDecision,
}

/// #463 S2-9a: what the kernel's offline entry decided over the demonstration's forward screens at
/// mark time: its coverage, the positions it read, its decision for the pressed name, the content
/// step of each forward swipe, and the run for a name no screen shows (absent when every name of
/// the select is on a screen).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ScanSelfTestOutcome {
    pub coverage: ScanCoverageState,
    pub positions: u32,
    pub pressed: ScanDecision,
    pub steps: Vec<ScanMeasuredStep>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub absent: Option<ScanAbsentRun>,
}

/// #463 S2-9a: a scrolling select's scan as `recording.json` keeps it once its self-test passed:
/// the axis, the first forward swipe's two points (the package's advance), the screens of the
/// demonstration in order, every number with its origin, and the offline entry's outcome (absent
/// while the end of the list was not recorded).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SelectScanState {
    pub axis: FoldAxis,
    pub advance_from: RecordPoint,
    pub advance_to: RecordPoint,
    pub screens: Vec<ScanScreen>,
    pub numbers: Vec<ScanNumberValue>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub outcome: Option<ScanSelfTestOutcome>,
    /// #500 SEEK-REC: of a paged choice, its page controls, the names each page showed, how its
    /// pages' marks compared and the offline entry's run to each page; absent on every other
    /// select, so that a scrolling select is byte for byte what an earlier build wrote.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pages: Option<ScanPages>,
}

/// #500 SEEK-REC (`contracts/lab-recording.md`, "A paged choice: straight to the wanted page"):
/// what a paged choice keeps besides a scrolling select's scan: the fold's two page controls
/// (`forward`, `back`), the names the demonstration read on each page, page 0 first (`members`,
/// the page order's `seek.members`; empty until the screens are read), how the pages' marks
/// compared on the screens (`marks`), and the kernel's offline entry turning to each page with
/// one of its names as the rule's value (`runs`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ScanPages {
    pub forward: RecordRect,
    pub back: RecordRect,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub members: Vec<Vec<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub marks: Option<ScanPageMarks>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub runs: Vec<ScanSeekRun>,
}

/// #500 SEEK-REC: how the pages' marks compared on the demonstration's screens: the highest
/// score a page's mark reached on a screen of another page (`closest`) and the lowest it reached
/// on a screen of its own page (`own`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ScanPageMarks {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub closest: Option<ScanMarkScore>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub own: Option<ScanMarkScore>,
}

/// #500 SEEK-REC: one score of a page's mark (`mark`, its page) on a screen of the page `screen`
/// (`frame_id`), in thousandths.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ScanMarkScore {
    pub mark: u32,
    pub screen: u32,
    pub frame_id: String,
    pub score_milli: i64,
}

/// #500 SEEK-REC: the kernel's offline entry turning to the page `page` from the first page with
/// `name` as the rule's value: the flips it made, its coverage and its decision.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ScanSeekRun {
    pub page: u32,
    pub name: String,
    pub flips: u32,
    pub coverage: ScanCoverageState,
    pub decision: ScanDecision,
}

impl SelectScanState {
    /// The value of the number `name` (0 when the scan holds none, which no scan of this build
    /// is).
    pub fn number(&self, name: ScanNumber) -> u64 {
        self.numbers
            .iter()
            .find(|number| number.name == name)
            .map_or(0, |number| number.value)
    }
}

/// #463 R1: a step's select as `recording.json` keeps it: the declaration as given, when it was
/// marked, and its last self-test. Fix 1: when the select took over a click with an outcome on
/// record (a tap recorded before the select, also after `record stop`), that click's own
/// rectangle, source and mark (`click_before`), which `clear_select` gives back; absent otherwise.
/// #463 S2-9a: a scrolling select's scan (`scan`), absent on every other select.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StepSelect {
    pub declaration: SelectSpec,
    pub marked_at_unix_ms: u64,
    pub self_test: SelectSelfTest,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub click_before: Option<SelectClickBefore>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scan: Option<SelectScanState>,
    /// #482 S1: what the self-test measured of the select's `color` and `color_digest` checks;
    /// absent on a select without one.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub measured: Vec<SelectCheckMeasure>,
}

/// #463 R1 fix 1: the rectangle, source and mark of an executed click before a select took it
/// over.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SelectClickBefore {
    pub rect: RecordRect,
    pub source: String,
    pub from: Option<String>,
}

/// #463 R1: the mark-time self-test of a select, by the kernel's dry run of the step as `record
/// stop` generates it: `passed` with each live frame's decisions, or `not_evaluated`
/// (`lab_ocr_unavailable`) without an OCR model, never passed.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SelectSelfTest {
    pub status: SelfTestStatus,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    pub frames: Vec<SelectFrameDecision>,
}

/// #463 R1: the decisions of one live frame: the kernel's decision for the pressed name and for
/// the wanted value's default, each by its kind (fix 1: a decision that is not `selected` is
/// `empty` only when the run would end normally with the `on_empty` key).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SelectFrameDecision {
    pub frame_id: String,
    pub pressed: SelectDecision,
    pub default: SelectDecision,
    /// #482 S1: each slot's or actionable row's checks on the frame; absent for a select without
    /// checks.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub checks: Vec<SelectSlotChecks>,
}

/// #463 R1 fix 1: one decision of the kernel's dry run of a select on a frame, by its kind:
/// `selected` with its slot; `empty`, the run's normal end with the `on_empty` key; `ambiguous`,
/// `insufficient` and `unknown`, the evaluator's kinds of a decision the run fails on; `blocked`,
/// an empty or insufficient decision while a slot reads no known name, which the run refuses
/// since that slot may hold the wanted name.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "result", rename_all = "snake_case")]
pub enum SelectDecision {
    Selected { slot: u32 },
    Empty,
    Ambiguous,
    Insufficient,
    Blocked,
    Unknown,
}

impl SelectDecision {
    /// The slot a `selected` decision chose; `None` for every other kind.
    pub fn slot(self) -> Option<u32> {
        match self {
            Self::Selected { slot } => Some(slot),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ApplicationSpec {
    pub action: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MarkSpec {
    pub id: String,
    pub family: MarkFamily,
    #[serde(default)]
    pub region: Option<RecordRect>,
    #[serde(default)]
    pub search: Option<RecordRect>,
    #[serde(default)]
    pub threshold: Option<f64>,
    #[serde(default)]
    pub max_distance: Option<f64>,
    #[serde(default)]
    pub columns: Option<u32>,
    #[serde(default)]
    pub rows: Option<u32>,
    #[serde(default)]
    pub max_mean_milli: Option<u32>,
    #[serde(default)]
    pub max_cell: Option<u32>,
    #[serde(default)]
    pub exclude_cells: Option<Vec<u32>>,
    #[serde(default)]
    pub languages: Option<Vec<String>>,
    #[serde(default)]
    pub timeout_ms: Option<u64>,
    #[serde(default)]
    pub match_mode: Option<String>,
    #[serde(default)]
    pub expected: Option<Vec<String>>,
    #[serde(default)]
    pub case_sensitive: Option<bool>,
    #[serde(default)]
    pub minimum_confidence: Option<f64>,
    #[serde(default)]
    pub model_ref: Option<String>,
    #[serde(default)]
    pub model_sha256: Option<String>,
    /// #463 L2: an OCR mark's `locate`, which makes it a located-text mark.
    #[serde(default)]
    pub locate: Option<OcrLocateSpec>,
    #[serde(default)]
    pub all_of: Option<Vec<String>>,
    #[serde(default)]
    pub any_of: Option<Vec<String>>,
    /// Workflow #396 REC-4: a template mark's factors (REC-5), mask (REC-7) and margin of
    /// uniqueness (REC-2); #463 L2: a located-text mark's margin of uniqueness.
    #[serde(default)]
    pub scales: Option<TemplateScalesSpec>,
    #[serde(default)]
    pub mask: Option<TemplateMaskSpec>,
    #[serde(default)]
    pub unique: Option<TemplateUniqueSpec>,
    /// #411 Lab B-9: a value-test mark's left side, comparison and right side.
    #[serde(default)]
    pub left: Option<ValueTestSide>,
    #[serde(default)]
    pub op: Option<ValueTestOp>,
    #[serde(default)]
    pub right: Option<ValueTestRight>,
    /// #482 R1: an OCR mark's reading (`contracts/lab-recording.md`, "Reading a number").
    #[serde(default)]
    pub reading: Option<ReadingSpec>,
    /// LINEAR-IDENTITY: an OCR mark of the step right after a select step names that select step's
    /// serial number, the mark then reading its choice back (`contracts/lab-recording.md`,
    /// "Reading the choice back on the next step"). Request form only.
    #[serde(default)]
    pub identity_of: Option<u32>,
}

impl MarkSpec {
    /// A region-only mark of `family` (the flag form `--template`/`--color`).
    pub fn region_only(id: String, family: MarkFamily, region: RecordRect) -> Self {
        Self {
            id,
            family,
            region: Some(region),
            search: None,
            threshold: None,
            max_distance: None,
            columns: None,
            rows: None,
            max_mean_milli: None,
            max_cell: None,
            exclude_cells: None,
            languages: None,
            timeout_ms: None,
            match_mode: None,
            expected: None,
            case_sensitive: None,
            minimum_confidence: None,
            model_ref: None,
            model_sha256: None,
            locate: None,
            all_of: None,
            any_of: None,
            scales: None,
            mask: None,
            unique: None,
            left: None,
            op: None,
            right: None,
            reading: None,
            identity_of: None,
        }
    }
}

/// A click declaration: a rectangle (`region`), a mark's region (`from`), or (Workflow #396
/// REC-4) a template mark it follows (`follow`), alone or with a rectangle. Workflow #390 LAB-2:
/// a drag from `region` to `drag_to`, or (Workflow #390 lpbox) a long press in the click box
/// `long_press`, each over `duration_ms`. #411 Lab BD: a single-touch drag with a vertical brake
/// from `region` to the corner box `brake_corner`, with the Runtime's fixed timings. Workflow #406
/// T4: a path drag in the box `region` (`path_drag`).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ClickSpec {
    #[serde(default)]
    pub region: Option<RecordRect>,
    #[serde(default)]
    pub from: Option<String>,
    #[serde(default)]
    pub follow: Option<String>,
    #[serde(default)]
    pub drag_to: Option<RecordRect>,
    #[serde(default)]
    pub long_press: Option<RecordRect>,
    #[serde(default)]
    pub duration_ms: Option<u64>,
    #[serde(default)]
    pub brake_corner: Option<RecordRect>,
    #[serde(default)]
    pub path_drag: Option<PathDragSpec>,
}

/// Workflow #406 T4 (plan Q17; `contracts/resource-declarations.md`, "The path drag"): the numbers
/// of a path drag in the click's box: how often it turns (1..=30), its shortest segment in pixels
/// (1..=(max(width, height) - 1) / 2), its whole duration (`turns + 1 ..= (turns + 1) * 60000`
/// ms) and the hold at each inner corner (0..=60000 ms).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PathDragSpec {
    pub turns: u64,
    pub min_segment_px: u64,
    pub duration_ms: u64,
    pub corner_hold_ms: u64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum TransitionSpec {
    #[serde(rename = "none")]
    Clear,
    Page {
        #[serde(default)]
        frame: Option<String>,
        #[serde(default)]
        samples: Vec<String>,
        #[serde(default)]
        add: Vec<MarkSpec>,
        #[serde(default)]
        reuse: Vec<String>,
        #[serde(default)]
        timeout_ms: Option<u64>,
        /// #463 S2-7 (`contracts/lab-recording.md`, "Transitions"; request form only): the
        /// transition's frame named by the id of a frame this recording stored, in place of
        /// `frame`; absent on a request without it, which is then byte for byte what it was.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        frame_id: Option<String>,
        /// #463 S2-7: further frames of the transition this recording stored, by their ids, beside
        /// `samples`.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        sample_frame_ids: Vec<String>,
    },
    Window {
        min_ms: u64,
        max_ms: u64,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StepActionKind {
    DropStep,
    ReopenStep,
    CloseStep,
    ToTransition,
    /// #463 S2-7 (`contracts/lab-recording.md`, "Steps, frames and remediation"; request form
    /// only): a step `drop_step` dropped is effective again, as it was before the drop.
    RestoreStep,
    /// #463 S2-8' (`contracts/lab-recording.md`, "Folding swipes into a scrolling search"): the
    /// swipes recorded from `first` to `step` - 1 are folded into the scrolling search of the
    /// press `step`.
    FoldScan,
    /// #463 S2-8': the fold of the press `step` is undone, the recording as it was before it.
    UnfoldScan,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StepAction {
    pub kind: StepActionKind,
    #[serde(default)]
    pub step: Option<u32>,
    /// #463 S2-8': the first swipe `fold_scan` folds; with no other kind. Absent on a request
    /// without it, which is then byte for byte what it was.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub first: Option<u32>,
    /// #500 SEEK-REC (`contracts/lab-recording.md`, "A paged choice: straight to the wanted
    /// page"): `fold_scan` folds taps on a paged list's two page controls in place of swipes; with
    /// no other kind. Absent on a request without it, which is then byte for byte what it was.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pages: Option<FoldPagesSpec>,
}

/// #500 SEEK-REC: the page controls of a fold of taps as a request gives them: the box of the
/// control that shows the next page (`forward`), the box of the one that shows the page before
/// (`back`), and the axis the list's rows run along on each page (`axis`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FoldPagesSpec {
    pub forward: RecordRect,
    pub back: RecordRect,
    pub axis: FoldAxis,
}

/// `record start` options; game, server and locale are already canonical.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct RecordStartOptions {
    pub game: Option<String>,
    pub server: Option<String>,
    pub locale: Option<String>,
    pub match_metric: Option<String>,
    pub template_threshold: Option<f64>,
    /// Workflow #392 DA-5cd fix round 1: the base size written in the new recording's header
    /// (`LabRecording::base_size`); `None` writes none.
    pub base_size: Option<RecordSize>,
    /// #463 PRIV-3 (`--destination`): the destination of the recording's package; public by
    /// default.
    pub destination: RecordDestination,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct LabRecordingStart {
    pub status: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    pub path: String,
    pub record_id: String,
    pub defaults: RecordingDefaults,
    /// #463 PRIV-3: the destination of the recording's package, in its word.
    pub destination: RecordDestination,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct StepStateView {
    pub marks: usize,
    pub frames: usize,
    /// `none`, `click_declared`, `click_executed`, `click_indeterminate`,
    /// `application_declared`, `application_executed` or (#463 KR-1) `key_declared`.
    pub effect: String,
    pub transition: Option<String>,
    pub closed: bool,
    pub optional: Option<StepOptionalView>,
    /// Workflow #390 LAB-2: the marks the page forbids and its anchor, when it has them.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub forbidden: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub anchor: Option<String>,
    /// #463 R4: the recorded step an inserted optional step runs after, on such a step only.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub inserted_after: Option<u32>,
    /// #506 T2: the recorded step a press step was inserted before, and how often it presses, on
    /// such a step only.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub inserted_before: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub presses: Option<StepPresses>,
}

/// `optional` of `step_state` and `record status` steps: `null` or `{settle_ms}`.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct StepOptionalView {
    pub settle_ms: u64,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct TransitionView {
    pub kind: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub frames: Option<Vec<FrameView>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub marks: Option<Vec<RecordedMark>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub timeout_ms: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub source: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub min_ms: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub max_ms: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct MarkOutcome {
    pub status: String,
    pub record_id: String,
    pub step: Option<u32>,
    pub step_opened: bool,
    pub frame: Option<RecordedFrame>,
    pub samples: Vec<RecordedFrame>,
    pub marks: Vec<RecordedMark>,
    pub reused: Vec<RecordedMark>,
    pub removed: Vec<String>,
    pub click: Option<StepClick>,
    pub application: Option<StepApplication>,
    pub transition: Option<TransitionView>,
    pub step_state: Option<StepStateView>,
    pub closed_step: Option<u32>,
    pub dry_run: bool,
    /// Workflow #390 LAB-2: every mark the step's page forbids, tested on its live frames.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub forbidden: Vec<ForbiddenMarkView>,
    /// Workflow #390 LAB-2: the recording is stopped; the next `record stop` generates its
    /// package again.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub after_stop: bool,
    /// #463 R1: the step's select with its self-test, on a step that has one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub select: Option<StepSelect>,
    /// #463 R2: the ending the command took, with its marks' self-tests.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ending: Option<RecordingEnding>,
    /// #463 R2: the ending the command gave up, as the recording held it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub removed_ending: Option<RecordingEnding>,
    /// #463 S2-5: each box of the request, as the step took it; absent without one.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub boxes: Vec<BoxView>,
    /// #463 S2-6: the step's choice mark, on a step marked as holding a choice.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub choice: Option<StepChoice>,
    /// #463 S2-8': the swipes folded into the step's scrolling search, on a step that holds a
    /// fold.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub scan_fold: Option<StepScanFold>,
    /// #463 KR-1: the step's key with the click it replaced, on a step that presses a key.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub key: Option<RecordedKey>,
    /// #506 T3: the loop the recording holds after a command that declared one.
    #[serde(rename = "loop", skip_serializing_if = "Option::is_none")]
    pub step_loop: Option<RecordingLoop>,
    /// #506 T3: the loop the command gave up, as the recording held it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub removed_loop: Option<RecordingLoop>,
    /// LINEAR-AGAIN: the `again` the recording holds after a command that declared one, its frames
    /// as stored.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub again: Option<RecordingAgain>,
    /// LINEAR-AGAIN: the `again` the command gave up, as the recording held it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub removed_again: Option<RecordingAgain>,
}

/// #463 S2-5: a box of the request as the step took it: its rectangle and, for a recognize box,
/// the template mark it became, with the threshold and metric it is scored at and its score on
/// each frame of the action that drew it and on each live frame of another step where it holds.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct BoxView {
    #[serde(rename = "use")]
    pub usage: BoxUse,
    pub corners: [RecordPoint; 2],
    pub rect: RecordRect,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mark: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub threshold: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub metric: Option<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub frames: Vec<BoxFrameView>,
}

/// #463 S2-5: what a frame is to the recognize boxes of a request: a live frame of the step
/// (`own`; also a capture of the step whose bytes are those of a live frame); a frame of the
/// action that drew the boxes admitted as a sample of the step (`added`); one that was not
/// (`not_added`, with `because`); a live frame of another step on which the box reaches its
/// threshold (`elsewhere`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum BoxFrameTaken {
    Own,
    Added,
    NotAdded,
    Elsewhere,
}

/// #463 S2-5: a recognize box's template score on one frame, computed as the self-test computes
/// it on that frame alone. `frame_id` names the frame as the recording holds it (none for a frame
/// not added); `sample` is a sample of the request by its index in `samples`; `superseded` is a
/// capture stage one stored for the step before its press, by its frame id; `step` is the other
/// step of a frame `elsewhere`.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct BoxFrameView {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub frame_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sample: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub superseded: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub step: Option<u32>,
    pub score: f64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub matched_rect: Option<RecordRect>,
    pub taken: BoxFrameTaken,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub because: Option<BoxBecause>,
}

/// #463 S2-5: why a frame of the action was not added: `below_threshold` with the first recognize
/// box below its threshold there (`box`, its index in `boxes`, and its `mark`), or the refusal the
/// step's page meets on it (its mark's own reason and the mark it names). Fix round 2: or, first of
/// all, a capture of the step whose whole frame changed from the step's live frame
/// (`frame_changed`, with the measure's value `frame_change_milli` and no mark).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct BoxBecause {
    pub reason: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mark: Option<String>,
    #[serde(rename = "box", skip_serializing_if = "Option::is_none")]
    pub index: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub frame_change_milli: Option<u32>,
}

/// Workflow #390 LAB-2: a mark the step's page forbids, tested on every live frame of the step:
/// `absent` when it passes on none, `not_evaluated` when it could not be evaluated there (an OCR
/// mark without an OCR model).
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ForbiddenMarkView {
    pub id: String,
    pub family: MarkFamily,
    pub status: String,
    pub frames: u32,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct FrameView {
    pub frame_id: String,
    pub role: String,
    pub sha256: String,
    pub w: u32,
    pub h: u32,
    pub superseded: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct MarkStatusView {
    pub status: SelfTestStatus,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct MarkView {
    pub id: String,
    pub family: MarkFamily,
    pub self_test: MarkStatusView,
    pub margin: Option<SelfTestMargin>,
    /// #411 Lab B-9: a value-test mark's declaration.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub value_test: Option<ValueTestSpec>,
    /// #463 L2 fix 2: a located-text mark as the recording holds it, every member that a request
    /// changing only its names gives again (`region`, `unique`, the OCR fields with `locate`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub located_text: Option<RecordedMark>,
    /// LINEAR-IDENTITY: on a mark that reads a select step's choice back, that step's serial
    /// number; absent on every other mark.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub identity_of: Option<u32>,
}

/// LINEAR-IDENTITY (`contracts/lab-recording.md`, "Reading the choice back on the next step"): on a
/// select step, the mark that reads its choice back once its tap arrived (`mark_id`) and the step
/// whose own mark it is (`step`, its serial number), as `record status` and `record review` show it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct IdentityReadView {
    pub mark_id: String,
    pub step: u32,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ClickView {
    pub rect: RecordRect,
    pub source: String,
    pub executed: bool,
    pub outcome: String,
    pub attempts: usize,
    pub needs_review: bool,
    /// Workflow #390 LAB-2: a drag or a long press.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub gesture: Option<ClickGesture>,
    /// #463 L2 fix 1: the names of the located-text mark the click follows were changed after its
    /// press, so the recorded press is not what the package presses.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub names_changed_after_press: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct StepView {
    pub index: u32,
    pub artifact_step: Option<u32>,
    /// `any` for the application entry step (no frame), `page` otherwise.
    pub entry: String,
    pub page: Option<String>,
    pub dropped: bool,
    pub converted_to_transition: bool,
    pub frames: Vec<FrameView>,
    pub marks: Vec<MarkView>,
    pub reused: Vec<String>,
    pub click: Option<ClickView>,
    pub application: Option<StepApplication>,
    pub optional: Option<StepOptionalView>,
    pub transition: Option<TransitionView>,
    pub closed: bool,
    pub closed_by: Option<String>,
    /// Workflow #390 LAB-2: the marks the page forbids and its anchor, when it has them.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub forbidden: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub anchor: Option<String>,
    /// #463 R1: the step's select as the recording holds it, on a step that has one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub select: Option<StepSelect>,
    /// LINEAR-IDENTITY: on a select step whose choice a mark of the next step reads back, that mark
    /// and its step; absent on every other step.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub identity_read: Option<IdentityReadView>,
    /// #463 S2-6: the step's choice mark, on a step marked as holding a choice (refined when the
    /// step has a select too; `record ready` lists one that is not, `select_unrefined`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub choice: Option<StepChoice>,
    /// #463 R4: the recorded step an inserted optional step runs after, on such a step only.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub inserted_after: Option<u32>,
    /// #506 T2: the recorded step a press step was inserted before, and how often it presses, on
    /// such a step only.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub inserted_before: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub presses: Option<StepPresses>,
    /// #463 S2-8': on a folded swipe, the press step it is folded into.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub folded_into: Option<u32>,
    /// #463 S2-8': on a press step, the swipes folded into its scrolling search.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub scan_fold: Option<StepScanFold>,
    /// #463 KR-1: the step's key with the click it replaced, as the recording holds it, on a step
    /// that presses a key.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub key: Option<RecordedKey>,
    /// #506 T3: on the step after the last step of the recording's loop, the step whose page it
    /// takes, the loop's first: `record stop` generates it on the loop page, and its own marks are
    /// not generated.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub loop_page_of: Option<u32>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct LabStatusView {
    pub record_id: String,
    pub status: String,
    pub coordinate_space: Option<RecordSize>,
    pub defaults: RecordingDefaults,
    pub open_step: Option<u32>,
    pub steps: Vec<StepView>,
    pub artifact: Option<RecordingArtifact>,
    /// #463 PRIV-3: the destination of the recording's package, in its word.
    pub destination: RecordDestination,
    /// Workflow #390 LAB-2: a stopped recording marked again since its package was generated.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub amended_at_unix_ms: Option<u64>,
    /// #463 R2: the recording's endings as it holds them, when it has any.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub endings: Vec<RecordingEnding>,
    /// #506 T3: the recording's loop, when it declared one.
    #[serde(rename = "loop", skip_serializing_if = "Option::is_none")]
    pub step_loop: Option<RecordingLoop>,
    /// LINEAR-AGAIN: the recording's `again`, when it declared one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub again: Option<RecordingAgain>,
}

/// `record status` lab field: unavailable with a reason, or the recording view.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(untagged)]
pub enum LabStatus {
    Unavailable { status: String, reason: String },
    Recording(Box<LabStatusView>),
}

/// Frame bytes from a `--record` command (`capture`, `observe --capture`).
#[derive(Debug, Clone, PartialEq)]
pub struct AttachFrameRequest {
    pub png: Vec<u8>,
    pub source: String,
    pub runtime_artifact: Option<OpaqueJson>,
    pub capture_backend: Option<String>,
    pub freshness: Option<OpaqueJson>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct AttachFrameOutcome {
    pub status: String,
    pub record_id: String,
    /// Workflow #449 REC-ARCH: when the recording the frame entered started (its session header's
    /// `started_at_unix_ms`); with `record_id` and `step` the answer names where the action went.
    pub record_started_at_unix_ms: u64,
    pub step: u32,
    pub step_opened: bool,
    pub frame: RecordedFrame,
    pub closed_step: Option<u32>,
}

/// `do --capture --record` point choice.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct PlanClickRequest {
    pub tap: Option<RecordPoint>,
    pub tap_rect: Option<RecordRect>,
    /// Workflow #390 LAB-2: `--swipe x1,y1,x2,y2,ms` on a step that declares a drag.
    pub swipe: Option<PlannedSwipe>,
    /// Workflow #406 T4: how the planned point is drawn in the step's click rectangle when the
    /// Lab is given a seed (`--seed`); `None` plans the rectangle's centre.
    pub draw: Option<DriveDraw>,
}

/// Workflow #390 LAB-2: the points and duration `do --capture --record --swipe` gives.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PlannedSwipe {
    pub from: RecordPoint,
    pub to: RecordPoint,
    pub duration_ms: u64,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ClickPlan {
    pub record_id: String,
    pub step: u32,
    pub rect: RecordRect,
    pub point: RecordPoint,
    pub point_rule: String,
    pub source: String,
    pub declares_click: bool,
    /// Workflow #390 LAB-2: the step's drag or long press, and the point it ends at (a long press
    /// ends where it began). The Runtime executes a drag as one swipe from `point` to `to_point`
    /// over its duration and (#411 Lab L3) a long press as one long tap at `point` over its
    /// duration, as the kernel presses the `drag` and `long_press` clicks the recording generates.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub gesture: Option<ClickGesture>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub to_point: Option<RecordPoint>,
    /// Workflow #406 T4: how the planned points were drawn, when the Lab was given a seed.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sampling: Option<InputSamplingEvidence>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ClickEffect {
    Performed,
    Indeterminate,
}

/// The Runtime result of the planned click, as the CLI projected it.
#[derive(Debug, Clone, PartialEq)]
pub struct CommitClickRequest {
    pub effect: ClickEffect,
    pub has_failure: bool,
    pub carrier_package: Option<OpaqueJson>,
    pub req_id: Option<OpaqueJson>,
    pub correlation_id: Option<OpaqueJson>,
    pub action_id: Option<OpaqueJson>,
    pub lease_id: Option<OpaqueJson>,
    pub failure: Option<OpaqueJson>,
    pub before: Option<OpaqueJson>,
    pub after: Option<OpaqueJson>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct CommitClickOutcome {
    pub status: String,
    pub record_id: String,
    /// Workflow #449 REC-ARCH: when the recording the click entered started.
    pub record_started_at_unix_ms: u64,
    pub step: u32,
    pub step_closed: bool,
    pub click: StepClick,
}

/// #463 L1 (`contracts/lab-recording.md`, "One call per step"): `do --capture --record` that
/// records a whole step: the `record mark` request of the open step, the press, and the next
/// frame after it.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct RecordStepRequest {
    /// The `actingcommand.lab-record-mark.v1` request `record mark --request-json` takes, applied
    /// first, as `record mark` applies it; `None` is today's `do --capture --record`.
    pub mark: Option<MarkRequest>,
    /// How the press is planned on the open step, as `do --capture --record` plans it.
    pub click: PlanClickRequest,
    /// After a performed press without a failure, wait this many milliseconds (0 to
    /// [`LAB_RECORDING_MAX_NEXT_FRAME_MS`]) and take the next frame as `capture --record` takes
    /// it; `None` takes none.
    pub next_frame_after_ms: Option<u64>,
    /// The file the next frame's PNG is written to, as `capture --record --out` writes it.
    pub next_frame_out: Option<PathBuf>,
}

/// #463 L1: the next frame a one-call step took after its press.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct NextFrameOutcome {
    /// The wait before it, in milliseconds.
    pub after_ms: u64,
    /// The file its PNG was written to.
    pub out: Option<String>,
    /// The frame as the recording took it, `capture --record`'s `record`.
    pub record: AttachFrameOutcome,
}

/// #463 L1: what a one-call step recorded.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct RecordStepOutcome {
    /// The `record mark` output of the request, when one was given.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mark: Option<MarkOutcome>,
    /// The press as `do --capture --record` records it.
    pub click: CommitClickOutcome,
    /// The next frame, when one was asked for.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub next_frame: Option<NextFrameOutcome>,
}

/// #463 S1-1: the wait before the frame after a press (`--after-ms`) when none is given; #463 S1-2:
/// 100, the first of the captures that repeat until the screen is still.
pub const LAB_RECORDING_PRESS_AFTER_MS: u64 = 100;
/// #463 S1-1: the bound of the stillness test after a press (`--still-max-ms`, slice S1-2) when
/// none is given.
pub const LAB_RECORDING_PRESS_STILL_MAX_MS: u64 = 5_000;
/// #463 S1-1: the wait before the frame after an application operation (slice S1-3) when none is
/// given.
pub const LAB_RECORDING_APPLICATION_AFTER_MS: u64 = 2_000;
/// #463 S1-1: the bound of the stillness test after an application operation (slice S1-3) when
/// none is given.
pub const LAB_RECORDING_APPLICATION_STILL_MAX_MS: u64 = 30_000;
/// #463 S1-2 fix round 3: after an application operation, the time from the start of one capture
/// to the start of the next, so that a loading screen of half a minute takes at most 31 captures.
pub const LAB_RECORDING_APPLICATION_INTERVAL_MS: u64 = 1_000;
/// #463 S1-2 fix round 3: after an application operation, how long the screen must not change to
/// be still.
pub const LAB_RECORDING_APPLICATION_STILL_MS: u64 = 2_000;

/// #463 S1-1 (`contracts/lab-recording.md`, "Recording while playing"): a tap or a long press that
/// `tap --record` or `long-tap --record` declares by its point.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PointPress {
    Tap {
        point: RecordPoint,
    },
    LongPress {
        point: RecordPoint,
        duration_ms: u64,
    },
}

/// #463 S1-1: how the frame after an effect is taken: the wait before it, in milliseconds (0 to
/// [`LAB_RECORDING_MAX_NEXT_FRAME_MS`]), and the bound of the stillness test after it. #463 S1-2
/// runs the test: `interval_ms`, the time from the start of one capture to the start of the next,
/// and `still_ms`, how long the screen must not change to be still (0: no test), each `None` for
/// the recording API's default (`record_after_frame`: 100 and 300).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AfterCapture {
    pub after_ms: u64,
    pub interval_ms: Option<u64>,
    pub still_ms: Option<u64>,
    pub still_max_ms: u64,
}

impl AfterCapture {
    /// After a press: `after_ms`, else [`LAB_RECORDING_PRESS_AFTER_MS`]; the bound
    /// [`LAB_RECORDING_PRESS_STILL_MAX_MS`]; #463 S1-2: the recording API's interval and stillness
    /// (100, 100, 300, 5000).
    pub fn for_press(after_ms: Option<u64>) -> Self {
        Self {
            after_ms: after_ms.unwrap_or(LAB_RECORDING_PRESS_AFTER_MS),
            interval_ms: None,
            still_ms: None,
            still_max_ms: LAB_RECORDING_PRESS_STILL_MAX_MS,
        }
    }

    /// After an application operation (slice S1-3): `after_ms`, else
    /// [`LAB_RECORDING_APPLICATION_AFTER_MS`]; the bound
    /// [`LAB_RECORDING_APPLICATION_STILL_MAX_MS`]. #463 S1-2 fix round 3: one capture every
    /// [`LAB_RECORDING_APPLICATION_INTERVAL_MS`], still after
    /// [`LAB_RECORDING_APPLICATION_STILL_MS`] unchanged (2000, 1000, 2000, 30000: at most 31
    /// captures, inside the bound of 120 intervals).
    pub fn for_application(after_ms: Option<u64>) -> Self {
        Self {
            after_ms: after_ms.unwrap_or(LAB_RECORDING_APPLICATION_AFTER_MS),
            interval_ms: Some(LAB_RECORDING_APPLICATION_INTERVAL_MS),
            still_ms: Some(LAB_RECORDING_APPLICATION_STILL_MS),
            still_max_ms: LAB_RECORDING_APPLICATION_STILL_MAX_MS,
        }
    }
}

/// #463 S1-1 (`contracts/lab-recording.md`, "Recording while playing"): a press `tap`, `swipe` or
/// `long-tap --record` sends and records: a tap or a long press by its point (`point_press`), or a
/// swipe as `do --capture --record --swipe` plans it (`click.swipe`); and how the frame after it is
/// taken.
#[derive(Debug, Clone, PartialEq)]
pub struct RecordPressRequest {
    pub click: PlanClickRequest,
    pub point_press: Option<PointPress>,
    pub after: AfterCapture,
}

/// #463 S1-1: the frame on the screen when the press was committed, the open step's live primary
/// frame; `refreshed` when the press's command took it itself. Fix round 2: every such press is
/// sent on a frame its command captured immediately before it; `sent_on_unstored_capture` when
/// that capture was not stored (the open step carries marks, made on its stored frame), so that
/// `frame_id` names the stored frame and not the one the press was sent on. Fix round 3:
/// `captured_twice` when the Runtime no longer held the frame of the first capture when the press
/// was sent on it (`input_frame_unavailable`, nothing sent), so the command captured once more and
/// sent the press again on the second capture, which `frame_id` names when it was stored.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct BeforeFrame {
    pub frame_id: String,
    pub path: String,
    pub sha256: String,
    pub refreshed: bool,
    pub sent_on_unstored_capture: bool,
    pub captured_twice: bool,
}

/// #463 S1-1 fix round 2 (`contracts/lab-recording.md`, "Recording while playing"): one frame
/// taken through the Runtime for a press recorded by the command that makes it: the frame as
/// `capture --record` hands it to the recording, and the reference of the frame the Runtime
/// committed for that observation, which an input planned on it names (fix round 3: built as
/// `do --capture`'s online scene builds the reference of its frame). An observation without a
/// frame id has none (`None`) and no press is sent on it.
#[derive(Debug, Clone, PartialEq)]
pub struct CapturedFrame {
    pub frame: AttachFrameRequest,
    pub input_frame: Option<InputFrameReference>,
}

/// #463 S1-1 fix round 2: the frame a press recorded by the command that makes it is sent on, the
/// capture taken immediately before it: the Runtime's reference of it (`input_frame`, handed to
/// the press) and its arrival in the recording (`arrived`), `None` when it was not stored (the
/// open step carries marks).
#[derive(Debug, Clone, PartialEq)]
pub struct BeforeCapture {
    pub input_frame: InputFrameReference,
    pub arrived: Option<AttachFrameOutcome>,
}

/// #463 S1-1: the frame after the press and how it was taken. #463 S1-2: the last capture of the
/// press's after loop, the live primary frame of the step the loop's first capture opened (`step`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct AfterFrame {
    pub step: u32,
    pub frame_id: String,
    pub path: String,
    pub sha256: String,
    #[serde(flatten)]
    pub record: AfterCaptureRecord,
}

/// #463 S1-1: what a press recorded by the command that makes it recorded, as the command's answer
/// carries it in `record`: the press (`status` `press_recorded`, the recording, the step and its
/// click), the frame before it and the frame after it, and the warnings (none in slice S1-1).
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct RecordPressOutcome {
    #[serde(flatten)]
    pub click: CommitClickOutcome,
    pub before: BeforeFrame,
    pub after: Option<AfterFrame>,
    pub warnings: Vec<String>,
    /// The owner's direction of 12-20 (the coordinator's rulings of 12-20 on recording on a scaled
    /// display, items 1 and 2): on a display that is a pure scale of the recording, its points were
    /// taken in the recording's coordinates and this names the device pixels sent; absent on a
    /// display of the recording's size, where nothing is converted, so that such an answer is
    /// byte for byte what it was.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sent_on_device: Option<SentOnDevice>,
}

/// The owner's direction of 12-20 (the coordinator's rulings of 12-20 on recording on a scaled
/// display, items 1 and 2; `contracts/lab-recording.md`, "Recording while playing",
/// "Coordinates"): a press of `tap`, `swipe` or `long-tap --record` on a display that is a pure
/// scale of the recording took its points in the recording's coordinates (`space`, always
/// `recording`), the pixels of its stored frames, and sent them to the device frame of `frame`'s
/// size at `point` and, for a swipe, `to_point`, the device pixels the run of the package the
/// recording generates sends there (`DisplayMap::send_input`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SentOnDevice {
    pub space: String,
    pub frame: RecordSize,
    pub point: RecordPoint,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub to_point: Option<RecordPoint>,
}

/// The owner's direction of 12-20 (the coordinator's rulings of 12-20 on recording on a scaled
/// display, items 3 to 6; `contracts/lab-recording.md`, "A recording's size"): what a recording asks
/// the Runtime before the first frame of a display that is a pure scale of its base enters it, and
/// what `do --capture --record` asks before it presses on such a display: how the Runtime's own
/// frame gate maps a frame of `frame` size (width, height, device pixels) on the recording's
/// instance `instance` for a package of the recording's game `game` whose base is `base`, under the
/// display layout rule in effect (`DisplayRuleView`). A pure scale (or the identity) is taken; a
/// translation, a refusal of the gate and a question that cannot be answered are refused.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DisplayQuestion {
    pub instance: String,
    pub game: String,
    pub base: (u32, u32),
    pub frame: (u32, u32),
}

/// `session app <verb> --record`: the verb as given (`launch`, `restart`, `stop`,
/// `force-stop`).
#[derive(Debug, Clone, PartialEq)]
pub struct PlanApplicationRequest {
    pub verb: String,
}

/// The step an application operation lands on, planned before anything is sent.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ApplicationPlan {
    pub record_id: String,
    pub step: u32,
    /// The operation opens the application entry step (the recording has no effective step).
    pub opens_entry_step: bool,
    pub action: String,
    pub cli_verb: String,
}

/// The Runtime result of the planned application operation: a completed receipt, or none
/// that proves it did not run (it may have run).
#[derive(Debug, Clone, PartialEq)]
pub enum CommitApplicationRequest {
    Performed(ApplicationExecution),
    Indeterminate(ApplicationAttempt),
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct CommitApplicationOutcome {
    pub status: String,
    pub record_id: String,
    /// Workflow #449 REC-ARCH: when the recording the operation entered started.
    pub record_started_at_unix_ms: u64,
    pub step: u32,
    pub step_opened: bool,
    pub step_closed: bool,
    pub application: StepApplication,
}

/// Workflow #449 REC-ARCH: the schema of the manifest (`archive-manifest-<n>.json`) the builds
/// before #463 S1-5 wrote into the recording's own directory, v1. Since #463 S1-5 it is only read
/// (named again, verified, copied as it is, reopened) and never written: `record archive` writes
/// v2 (`recording/archive.rs`).
pub const LAB_RECORDING_ARCHIVE_SCHEMA: &str = "actingcommand.lab-recording-archive.v1";

/// Workflow #449 REC-ARCH: `record archive` options.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct RecordArchiveOptions {
    /// The recording named by its id, the id its session header carries (`--record-id`); `None`
    /// names the instance's active recording.
    pub record_id: Option<String>,
    /// The directory the frames, the step table and the manifest are copied to (`--copy-to`): an
    /// absolute path (fix 1: an empty, blank or relative one is refused `validation_failed`) of a
    /// directory that does not exist or is empty.
    pub copy_to: Option<String>,
    /// The build that writes the manifest (the commit of the program that runs the command).
    pub written_by: String,
}

/// Workflow #449 REC-ARCH: a manifest of a recording, its file in the recording's directory.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ArchiveManifestRef {
    /// Its file name in the recording's directory.
    pub file: String,
    pub path: String,
    pub sha256: String,
    /// The number of steps (rows) it lists.
    pub steps: usize,
    /// Whether this command wrote it (`false`: an archived recording named again).
    pub written: bool,
}

/// Workflow #449 REC-ARCH: the checked copy of an archived recording.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ArchiveCopyOutcome {
    /// The directory copied to.
    pub path: String,
    /// The files copied, relative to it, each checked against the manifest.
    pub files: Vec<String>,
}

/// Workflow #449 REC-ARCH, fix 1: the instance's session header when it does not name the recording
/// `record archive` acted on (one `record start --force` left behind, or an archived one whose
/// header a later `record start` replaced): it belongs to another recording, and the command
/// leaves it as it is.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ArchiveSessionHeader {
    /// The recording the header names; `None` without a header.
    pub record_id: Option<String>,
    /// Its status; `None` without a header.
    pub status: Option<String>,
    /// Always `false`: the command did not write it.
    pub changed: bool,
}

/// Workflow #449 REC-ARCH: what `record archive` did. `ends_session` says that the instance's
/// active recording was archived now: the `record` command then marks its session header
/// `archived`, before any copy.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct RecordArchiveOutcome {
    /// `archived`, or `already_archived` for an archived recording named again.
    pub status: String,
    pub record_id: String,
    pub record_started_at_unix_ms: u64,
    pub instance: String,
    /// The recording's own directory.
    pub path: String,
    pub manifest: ArchiveManifestRef,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub copy: Option<ArchiveCopyOutcome>,
    /// Fix 1: present when the session header does not name the recording, which it leaves as it
    /// is.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub session_header: Option<ArchiveSessionHeader>,
    #[serde(skip)]
    pub ends_session: bool,
}

/// Workflow #449 REC-ARCH: `record reopen` options.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct RecordReopenOptions {
    /// The archived recording named by its id (`--record-id`), #506 T1 or a stopped one; `None`
    /// names the one the session header names.
    pub record_id: Option<String>,
}

/// Workflow #449 REC-ARCH: the archived recording `record reopen` makes active again. The Lab
/// writes nothing: the `record` command writes the session header, `names_it` saying whether the
/// header already names the recording (its status alone changes) or a new header replaces it.
/// #506 T1: or the stopped recording whose header it writes `stopped` again (`state`).
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct RecordReopenOutcome {
    /// `reopened`.
    pub status: String,
    pub record_id: String,
    pub task_id: String,
    pub instance: String,
    pub record_started_at_unix_ms: u64,
    /// The recording's own directory.
    pub path: String,
    /// The latest manifest of the recording, which stays as a file. #506 T1: empty, and left out
    /// of the answer, for a stopped recording, which is reopened from its step table alone.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub manifest: String,
    pub steps: usize,
    /// The recording the session header named before, when the new header replaces it.
    pub replaced_record_id: Option<String>,
    /// #506 T1: `stopped` for a stopped recording, whose session header stays `stopped`; `None`,
    /// and left out of the answer, for an archived one, whose answer is as before.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub state: Option<String>,
    #[serde(skip)]
    pub names_it: bool,
}

impl RecordReopenOutcome {
    /// #506 T1: the status the `record` command writes into the session header it writes: the
    /// recording's `state` for a stopped one (`stopped`: it never becomes active), `active` for an
    /// archived one.
    pub fn header_status(&self) -> &str {
        self.state.as_deref().unwrap_or("active")
    }
}

// SPDX-License-Identifier: AGPL-3.0-only

//! Realtime S2 (`runtime-client` 33; the owner's direction that a takeover is normal or realtime,
//! the agent declaring which; the coordinator's rulings of 12-20): the request `RealtimeControl`
//! and its answer `RealtimeControlled`.
//!
//! Whoever holds an application under a takeover (a tool's instance pause with a deadline) names
//! the application, the reason of that pause (`hold_reason`, compared by the Runtime as a string)
//! and one action ([`RealtimeAction`]): declare the takeover realtime or normal, or ask what a
//! realtime takeover does after a press, to resume, or to run `run_ms` milliseconds and pause
//! again. The answer ([`RealtimeControlAnswer`]) names the application's mode and, for a realtime
//! declaration, what the agent is told of it ([`RealtimeDeclarationView`]). The state is the
//! runtime fact [`REALTIME_HOLDS_FACT_KEY`], one row per application, which the Runtime alone
//! writes (`contracts/runtime-fact-store.md`). Why a declaration or its package does not serve is
//! the value `realtime_problem` of `realtime_declaration_invalid` ([`RealtimeProblem`]).
//!
//! S2 builds the shapes, the hold check, the declaration and the fact. Realtime S3 (since
//! 0.12.182, `runtime-client` 35) adds what the Runtime saw and pressed: a realtime takeover's
//! after-press, its declaration (the coordinator's rulings of 12-20, item 2: judged once at once),
//! a resume and a step answer their judgements ([`RealtimeJudgement`]), the frames they read with
//! the pages each showed, and a step the time the battle ran. A judgement that pressed nothing for
//! want of safe evidence (`realtime_not_pressed`) or pressed without seeing its page in time
//! (`realtime_unconfirmed`) fails its request, its answer carried on the failed receipt, as a
//! contained Lab operation's record is (item 1); a declaration that ends so still stands (the
//! coordinator's rulings of 12-20 on S3, item 5). The longest a request judges is a bound of the
//! format ([`RealtimeAction::judging_bound_ms`]), which a client's receipt wait reads
//! ([`realtime_control_receipt_wait`], item 3). Ids are opaque strings; no game is named here.
//!
//! The press in one action (since 0.12.195, `runtime-client` 42; the owner's direction that
//! resuming a paused battle, the agent's press and pausing again are one action; the coordinator's
//! rulings of 12-27 on it): [`RealtimeAction::Press`] carries the agent's own input. Its answer says
//! what became of that input ([`RealtimeAgentPress`]) beside the judgements of the resume before it
//! and of the pause after it; one that was not sent though the battle was seen running, or whose
//! sending or pause is not known, fails the request as a judgement that fell short does.
//!
//! The hand-over (since 0.12.196, `runtime-client` 44; the owner's direction of 12-27 that an
//! application handed back while its battle still runs is resumed and marked as being operated;
//! the coordinator's rulings of 12-27 on it): [`RealtimeAction::HandOver`], sent before a realtime
//! takeover's holds are released, resumes a paused battle and replaces those holds by the Runtime's
//! own pause until a deadline ([`TAKEOVER_RUNNING_OUT_PAUSE_REASON`], [`RealtimeRunOut`]), under
//! which the battle runs out. A resume that fell short does not fail that request, nor does a row or a
//! terminal record that could not be written once the holds were replaced: it is completed, a warning
//! saying so. Where no battle is on, nothing is replaced and the holds are released as before.

use super::{
    InputAction, LabOperationFrame, RuntimeContractError, RuntimeContractResult,
    SchedulingPauseReason, validate_instance_alias,
};
use crate::codes::RuntimeContractCode;
use crate::standard_pack::MAX_STANDARD_PACK_PAGE_ID_BYTES;
use crate::{
    InstanceId, MAX_REALTIME_PRESSES, MAX_REALTIME_REFERENCE_BYTES, MAX_REALTIME_RESUME_LEAD_MS,
    MAX_REALTIME_SERVER_BYTES, MAX_REALTIME_SETS, MAX_REALTIME_WINDOW_MS, RequestId,
};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
use std::time::Duration;

/// The runtime fact of the realtime takeovers (scope Runtime, a record list, source `runtime`):
/// one row per application whose takeover was declared realtime, which counts only while the
/// application's pause is the one the row was written under.
pub const REALTIME_HOLDS_FACT_KEY: &str = "host.realtime_holds";

/// Since 0.12.196 (`runtime-client` 44): the reason of the Runtime's own pause of an application whose
/// realtime takeover was handed over with its battle on ([`RealtimeAction::HandOver`]), until the
/// battle is seen over or a deadline: nobody holds that takeover any more, so no `RealtimeControl`
/// names it as its hold.
pub const TAKEOVER_RUNNING_OUT_PAUSE_REASON: &str = "takeover.running_out";

/// The longest `run_ms` of a `step` (the coordinator's rulings of 12-20, item 13: a contract
/// constant); the shortest is 1. Since 0.12.195 the longest `run_ms` of a `press` too, whose
/// shortest is 0.
pub const MAX_REALTIME_STEP_MS: u64 = 10_000;

/// Realtime S3: the most frames one judgement's answer lists ([`RealtimeJudgement::frames`]), so
/// that it fits one frame of the Runtime's connection. A bound of the answer's shape alone (the
/// coordinator's rulings of 12-20 on S3, item 4): a judgement reads frames until its declared time,
/// however many, and its answer keeps the last ones, those nearest its end, counting every frame
/// it read in [`RealtimeJudgement::captures`].
pub const MAX_REALTIME_JUDGEMENT_FRAMES: usize = 64;

/// Realtime S3 fix round 1 (since 0.12.182; the coordinator's rulings of 12-20 on S3, item 3): the
/// longest one judgement that looks for its page and confirms its press takes under the format's
/// bounds: `settle_within_ms` at its bound, then `max_presses` windows of `confirm_within_ms` at
/// theirs (10 000 + 3 × 10 000 milliseconds).
pub const REALTIME_JUDGEMENT_BOUND_MS: u64 =
    MAX_REALTIME_WINDOW_MS + MAX_REALTIME_PRESSES * MAX_REALTIME_WINDOW_MS;

/// Realtime S3: the schema of the terminal record of a `RealtimeControl` that judged
/// ([`RealtimeControlRecord`]), an artifact of the request.
pub const REALTIME_CONTROL_RECORD_SCHEMA: &str = "actingcommand.realtime-control.v1";

/// A takeover's mode: `normal` (the default, nothing after a press) or `realtime`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RealtimeMode {
    Normal,
    Realtime,
}

impl RealtimeMode {
    /// The mode's spelling on the wire and in the fact's rows.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Normal => "normal",
            Self::Realtime => "realtime",
        }
    }
}

/// What a `RealtimeControl` asks (`kind`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum RealtimeAction {
    /// Declares the takeover `realtime` (the game root's `realtime.json` read and held to the
    /// package it names, the fact's row written) or `normal` (the row dropped).
    Declare { mode: RealtimeMode },
    /// Asks what follows a press the agent just sent: under a normal takeover nothing (answered at
    /// once, no frame and no lease).
    AfterPress,
    /// Asks the Runtime to resume the paused battle.
    Resume,
    /// Asks the Runtime to resume the battle for `run_ms` milliseconds (1 to
    /// [`MAX_REALTIME_STEP_MS`]) and pause it again.
    Step { run_ms: u64 },
    /// Since 0.12.195 (`runtime-client` 42): asks the Runtime to resume the battle and see it run,
    /// to send the agent's own `input` (a tap, a long tap, a swipe or a key, its coordinates the
    /// device's pixels as an `Input`'s are), to let the battle run `run_ms` milliseconds more (0,
    /// the default, to [`MAX_REALTIME_STEP_MS`]) and to pause it again, all under one lease.
    Press {
        input: InputAction,
        #[serde(default)]
        run_ms: u64,
    },
    /// Since 0.12.196 (`runtime-client` 44): hands a realtime takeover over with its battle on: the
    /// Runtime resumes a paused battle (one that runs is not pressed) and replaces the takeover's
    /// holds on the device by its own pause until a deadline ([`RealtimeRunOut`]). Where no battle
    /// is on, and under a normal takeover, nothing is replaced: the caller releases its holds as
    /// before.
    HandOver,
}

impl RealtimeAction {
    /// The action's own shape: a step's `run_ms` within 1 to [`MAX_REALTIME_STEP_MS`], a press's
    /// within that bound and its input a tap, a long tap, a swipe or a key;
    /// `invalid_realtime_control` otherwise. A press's input keeps the rules of every input, each
    /// under its own code ([`InputAction::validate`]).
    pub fn validate(&self) -> RuntimeContractResult<()> {
        match self {
            Self::Step { run_ms } if !(1..=MAX_REALTIME_STEP_MS).contains(run_ms) => {
                Err(invalid_realtime_control())
            }
            Self::Press { input, run_ms } => {
                let taken = matches!(
                    input,
                    InputAction::Tap { .. }
                        | InputAction::LongTap { .. }
                        | InputAction::Swipe { .. }
                        | InputAction::Key { .. }
                );
                if !taken || *run_ms > MAX_REALTIME_STEP_MS {
                    return Err(invalid_realtime_control());
                }
                input.validate()
            }
            _ => Ok(()),
        }
    }

    /// Realtime S3 fix round 1 (since 0.12.182; the coordinator's rulings of 12-20 on S3, item 3):
    /// the longest the Runtime judges for this action under the format's bounds, in milliseconds,
    /// from its judging's start: none for a normal declaration; one judgement
    /// ([`REALTIME_JUDGEMENT_BOUND_MS`], 40 000) for a realtime declaration, an after-press, a
    /// resume and a hand-over (its resume's); for a step its resume's look (`settle_within_ms` at
    /// its bound, 10 000), the countdown (`resume_lead_ms` at its bound, 5 000), its `run_ms` and
    /// its pause's judgement (40 000); for a press its resume's judgement (40 000), the countdown
    /// (5 000), the time its input itself takes, its `run_ms` and its pause's judgement (40 000).
    /// The Runtime ends a judgement that reaches it where it is (`realtime_limit` `total`).
    pub const fn judging_bound_ms(&self) -> u64 {
        match self {
            Self::Declare {
                mode: RealtimeMode::Normal,
            } => 0,
            Self::Declare {
                mode: RealtimeMode::Realtime,
            }
            | Self::AfterPress
            | Self::Resume
            | Self::HandOver => REALTIME_JUDGEMENT_BOUND_MS,
            Self::Step { run_ms } => MAX_REALTIME_WINDOW_MS
                .saturating_add(MAX_REALTIME_RESUME_LEAD_MS)
                .saturating_add(*run_ms)
                .saturating_add(REALTIME_JUDGEMENT_BOUND_MS),
            Self::Press { input, run_ms } => REALTIME_JUDGEMENT_BOUND_MS
                .saturating_add(MAX_REALTIME_RESUME_LEAD_MS)
                .saturating_add(press_duration_ms(input))
                .saturating_add(*run_ms)
                .saturating_add(REALTIME_JUDGEMENT_BOUND_MS),
        }
    }
}

/// How long the input of a press itself holds the touch: a long tap's and a swipe's own time; 0 for
/// a tap, a key and every input a press does not take.
const fn press_duration_ms(input: &InputAction) -> u64 {
    match input {
        InputAction::LongTap { duration_ms, .. } | InputAction::Swipe { duration_ms, .. } => {
            *duration_ms
        }
        _ => 0,
    }
}

/// Realtime S3 fix round 1 (since 0.12.182; the coordinator's rulings of 12-20 on S3, item 3): how
/// long a client waits for the receipt of a `RealtimeControl` of `action`, the official client and
/// the Lab alike: [`RealtimeAction::judging_bound_ms`] plus the client's IO allowance
/// `io_timeout`. A receipt that does not come in time is `runtime_receipt_timeout`, a result not
/// known (the Runtime may have judged and pressed), never "not done". `None` on overflow.
pub fn realtime_control_receipt_wait(
    action: &RealtimeAction,
    io_timeout: Duration,
) -> Option<Duration> {
    Duration::from_millis(action.judging_bound_ms()).checked_add(io_timeout)
}

/// One set of battle of a realtime declaration, as the agent is told of it: its id, whether the
/// battle takes presses while it is paused (only told, never enforced; the coordinator's rulings
/// of 12-20, item 4) and the countdown after a resume before the battle moves.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RealtimeSetView {
    pub id: String,
    pub operable_while_paused: bool,
    pub resume_lead_ms: u64,
}

/// What a realtime declaration declares for the application: its game and server (its policy
/// identity's), the package of the server's entry and the entry's sets, in file order.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RealtimeDeclarationView {
    pub game: String,
    pub server: String,
    pub package_id: String,
    pub sets: Vec<RealtimeSetView>,
}

impl RealtimeDeclarationView {
    /// Whether the view holds together: a game and a package id of 1 to
    /// [`MAX_REALTIME_REFERENCE_BYTES`] bytes and a server of 1 to [`MAX_REALTIME_SERVER_BYTES`],
    /// none with a control character; 1 to [`MAX_REALTIME_SETS`] sets, each id of 1 to the page
    /// id's bound and written once, each `resume_lead_ms` within [`MAX_REALTIME_RESUME_LEAD_MS`].
    pub fn is_well_formed(&self) -> bool {
        let mut ids = BTreeSet::new();
        realtime_text(&self.game, MAX_REALTIME_REFERENCE_BYTES)
            && realtime_text(&self.server, MAX_REALTIME_SERVER_BYTES)
            && realtime_text(&self.package_id, MAX_REALTIME_REFERENCE_BYTES)
            && (1..=MAX_REALTIME_SETS).contains(&self.sets.len())
            && self.sets.iter().all(|set| {
                realtime_text(&set.id, MAX_STANDARD_PACK_PAGE_ID_BYTES)
                    && set.resume_lead_ms <= MAX_REALTIME_RESUME_LEAD_MS
                    && ids.insert(set.id.as_str())
            })
    }
}

/// `RealtimeControl`'s answer (`RuntimeResult::RealtimeControlled`): the application, its mode
/// under the request's hold and, for a realtime declaration, its declaration. Realtime S3: under a
/// realtime takeover also what the Runtime saw and pressed: the judgement of the action and, for a
/// step, the judgement of its resume and how long the battle ran.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RealtimeControlAnswer {
    pub instance_alias: String,
    pub mode: RealtimeMode,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub declaration: Option<RealtimeDeclarationView>,
    /// Realtime S3: the judgement of a realtime takeover's after-press, of its declaration (made
    /// at once; one that falls short fails the request and the declaration stands), of a resume,
    /// or of a step's pause at its end.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub judgement: Option<Box<RealtimeJudgement>>,
    /// Realtime S3: a step's start, the judgement of its resume, which is not confirmed on its own:
    /// the frames of its pause tell. Since 0.12.195 a press's start too, whose resume is confirmed
    /// before the agent's input is sent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub resumed: Option<Box<RealtimeJudgement>>,
    /// Realtime S3: how long a step let the battle run, in milliseconds on the Runtime's clock:
    /// from its resume's input with the set's `resume_lead_ms` after it (or the frame that found
    /// the battle running) to its pause's first input (or the frame that ended the step); present
    /// whenever the step's pause was judged. Since 0.12.195 a press's too, from its resume's last
    /// input.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ran_ms: Option<u64>,
    /// Since 0.12.195 (`runtime-client` 42): what became of the agent's own input, in the answer of
    /// a press alone and in every one of them.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent_press: Option<RealtimeAgentPress>,
    /// Since 0.12.196 (`runtime-client` 44): the pause that replaced the takeover's holds, in the
    /// answer of a hand-over alone and only where they were replaced; `judgement` is then its
    /// resume's. Without it every hold stands as it was.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub run_out: Option<RealtimeRunOut>,
}

/// Since 0.12.196 (`runtime-client` 44): the Runtime's own pause under which a battle handed over runs
/// out ([`RealtimeAction::HandOver`]), one of the same reason and deadline on every application of the
/// device the takeover held, put in the place of its holds in one step.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RealtimeRunOut {
    /// [`TAKEOVER_RUNNING_OUT_PAUSE_REASON`].
    pub pause_reason: SchedulingPauseReason,
    /// When the pause ends by itself at the latest, on the Runtime's clock.
    pub expires_at_unix_ms: u64,
    /// The applications it holds, the one of the battle first.
    pub instance_aliases: Vec<String>,
    /// Whether the Runtime looks at the battle until then, so that the pause ends sooner once the
    /// battle is seen over. `false` where the row those looks go by could not be written: the pause
    /// then ends at that time and no sooner ([`RealtimeControlAnswer::handed_over_unwatched`]).
    pub watched: bool,
}

impl RealtimeRunOut {
    /// Whether it holds together for the battle of `instance_alias`: the reason, a deadline, that
    /// application first and each one once.
    fn is_well_formed(&self, instance_alias: &str) -> bool {
        let mut aliases = BTreeSet::new();
        self.pause_reason.as_str() == TAKEOVER_RUNNING_OUT_PAUSE_REASON
            && self.expires_at_unix_ms > 0
            && self
                .instance_aliases
                .first()
                .is_some_and(|first| first == instance_alias)
            && self
                .instance_aliases
                .iter()
                .all(|alias| validate_instance_alias(alias).is_ok() && aliases.insert(alias))
    }
}

/// Since 0.12.195 (`runtime-client` 42): what became of the agent's own input of a press
/// ([`RealtimeAction::Press`]), as its answer says it. A receipt without an answer says it by its
/// state: Denied, the request was refused and nothing of its input was sent; Failed, it is not
/// known, as for [`Self::Uncertain`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RealtimeAgentPress {
    /// It was sent, once: never send it again.
    Sent,
    /// Nothing of it was sent: the battle was not seen running, or the input was refused before
    /// anything was sent.
    NotSent,
    /// Its sending failed at or after the device: it may have been sent; look before sending it
    /// again.
    Uncertain,
}

impl RealtimeAgentPress {
    /// Whether a press that ended so fell short, `resumed` the judgement of its resume and `paused`
    /// whether its pause was judged: an input that was not sent though the battle was seen
    /// running, one that may have been sent, or one that was sent with no judgement of the pause
    /// after it. An input held back because the battle was not seen running is none: `resumed`
    /// says why, and falls short itself where it does.
    pub const fn fell_short(self, resumed: &RealtimeJudgement, paused: bool) -> bool {
        match self {
            Self::Sent => !paused,
            Self::NotSent => resumed.saw_battle_run(),
            Self::Uncertain => true,
        }
    }
}

impl RealtimeControlAnswer {
    /// The answer's own shape: a valid alias; with the mode `normal` nothing more; with
    /// `realtime` a declaration or a judgement, each that holds together, a step's resume a
    /// judgement of the resume beside the judgement of a pause, and `ran_ms` exactly when both
    /// are there; `agent_press` only beside a judgement of the resume that allows it
    /// (`agent_press_holds`), `run_out` only beside a hand-over's (`run_out_holds`);
    /// `invalid_realtime_control` otherwise.
    pub fn validate(&self) -> RuntimeContractResult<()> {
        validate_instance_alias(&self.instance_alias)?;
        let holds = match (self.mode, &self.declaration) {
            (RealtimeMode::Normal, None) => {
                self.judgement.is_none()
                    && self.resumed.is_none()
                    && self.ran_ms.is_none()
                    && self.agent_press.is_none()
                    && self.run_out.is_none()
            }
            (RealtimeMode::Realtime, declaration) => {
                declaration
                    .as_ref()
                    .is_none_or(RealtimeDeclarationView::is_well_formed)
                    && (declaration.is_some() || self.judgement.is_some() || self.resumed.is_some())
                    && [&self.judgement, &self.resumed]
                        .into_iter()
                        .flatten()
                        .all(|judged| judged.is_well_formed())
                    && self.resumed.as_ref().is_none_or(|resumed| {
                        declaration.is_none() && resumed.press == RealtimePress::Resume
                    })
                    && (self.resumed.is_none()
                        || self
                            .judgement
                            .as_ref()
                            .is_none_or(|judged| judged.press == RealtimePress::Pause))
                    && self.ran_ms.is_some() == (self.resumed.is_some() && self.judgement.is_some())
                    && self.agent_press_holds()
                    && self.run_out_holds()
            }
            _ => false,
        };
        if holds {
            Ok(())
        } else {
            Err(invalid_realtime_control())
        }
    }

    /// Whether `agent_press`, where it is there, agrees with the judgements beside it: an input was
    /// sent, or may have been, only after a resume that saw the battle run; none was judged a pause
    /// after an input whose sending failed; and a pause is judged after an input that was not sent
    /// only where the battle may run (it was seen running, or its resume was pressed and not
    /// confirmed, or led to a page that is no set's).
    fn agent_press_holds(&self) -> bool {
        let Some(press) = self.agent_press else {
            return true;
        };
        let Some(resumed) = self.resumed.as_deref() else {
            return false;
        };
        match press {
            RealtimeAgentPress::Sent => resumed.saw_battle_run(),
            RealtimeAgentPress::Uncertain => resumed.saw_battle_run() && self.judgement.is_none(),
            RealtimeAgentPress::NotSent => {
                self.judgement.is_none()
                    || resumed.saw_battle_run()
                    || resumed.pressed_out_of_battle()
                    || matches!(
                        resumed.shortfall,
                        Some(RealtimeShortfall::Unconfirmed { .. })
                    )
            }
        }
    }

    /// Whether `run_out`, where it is there, agrees with the answer beside it: a hand-over's, whose one
    /// judgement is of a resume that did not find the battle over before it pressed.
    fn run_out_holds(&self) -> bool {
        let Some(run_out) = &self.run_out else {
            return true;
        };
        self.declaration.is_none()
            && self.resumed.is_none()
            && self.agent_press.is_none()
            && run_out.is_well_formed(&self.instance_alias)
            && self.judgement.as_deref().is_some_and(|judged| {
                judged.press == RealtimePress::Resume && !judged.found_no_battle()
            })
    }

    /// Since 0.12.196 (`runtime-client` 44): whether a hand-over replaced the takeover's holds though its
    /// resume fell short: the request is completed all the same, its receipt carrying why as the
    /// success code's cause.
    pub fn handed_over_unresumed(&self) -> bool {
        self.run_out.is_some()
            && self
                .judgement
                .as_deref()
                .is_some_and(RealtimeJudgement::fell_short)
    }

    /// Since 0.12.196 (`runtime-client` 44): whether a hand-over replaced the takeover's holds and
    /// nothing looks at the battle ([`RealtimeRunOut::watched`]): the request is completed all the
    /// same, its receipt carrying why as the success code's cause.
    pub fn handed_over_unwatched(&self) -> bool {
        self.run_out
            .as_ref()
            .is_some_and(|run_out| !run_out.watched)
    }

    /// Since 0.12.195: whether the agent's own input of a press fell short
    /// ([`RealtimeAgentPress::fell_short`]).
    pub fn agent_press_fell_short(&self) -> bool {
        match (self.agent_press, self.resumed.as_deref()) {
            (Some(press), Some(resumed)) => press.fell_short(resumed, self.judgement.is_some()),
            _ => false,
        }
    }

    /// Realtime S3 (the coordinator's rulings of 12-20, item 1): whether a judgement of the action
    /// fell short (`realtime_not_pressed`, `realtime_unconfirmed`), which fails the request, its
    /// answer carried on its failed receipt. A declaration's judgement too (the coordinator's
    /// rulings of 12-20 on S3, item 5): its request fails so, and its row stands, as the answer's
    /// declaration and mode say. Since 0.12.195 the agent's own input of a press too
    /// ([`Self::agent_press_fell_short`]), and a hand-over that replaced the holds never
    /// ([`Self::handed_over_unresumed`]).
    pub fn fell_short(&self) -> bool {
        self.run_out.is_none()
            && (self.agent_press_fell_short()
                || [&self.judgement, &self.resumed]
                    .into_iter()
                    .flatten()
                    .any(|judged| judged.fell_short()))
    }
}

crate::outcome_vocabulary! {
    /// Realtime S3 (vocabulary `realtime_press`): the click of a set a judgement is about: its
    /// pause (after a press, at a realtime declaration, at a step's end) or its resume (a resume, a
    /// step's start). The value `realtime_press` of `realtime_not_pressed` and
    /// `realtime_unconfirmed`, and a judgement's [`RealtimeJudgement::press`]. Since 0.12.195 the
    /// value also names the agent's own input of a press, which is no set's click: no judgement is
    /// about it.
    #[derive(Serialize, Deserialize)]
    #[serde(rename_all = "snake_case")]
    pub enum RealtimePress: "realtime_press" {
        /// The set's `pause` click.
        Pause => "pause",
        /// The set's `resume` click.
        Resume => "resume",
        /// Since 0.12.195: the agent's own input of a press ([`RealtimeAction::Press`]).
        Agent => "agent",
    }
}

crate::outcome_vocabulary! {
    /// Realtime S3 (vocabulary `realtime_evidence`; the coordinator's rulings of 12-20, items 1, 7
    /// and 9): what the screen lacked for a press a judgement could make safely, the value
    /// `realtime_evidence` of `realtime_not_pressed`; nothing was pressed.
    #[derive(Serialize, Deserialize)]
    #[serde(rename_all = "snake_case")]
    pub enum RealtimeEvidence: "realtime_evidence" {
        /// No frame within the judgement's time showed a page of the declaration's package that
        /// decides it (none matched, or the evaluation was not complete); never read as "not in
        /// battle" (item 7).
        Unrecognized => "unrecognized",
        /// The last frame showed the page of a set to press on, and the click's target did not
        /// resolve on it.
        TargetMissing => "target_missing",
        /// A frame showed pages of two sets, or a set's page beside another page of the package.
        Ambiguous => "ambiguous",
        /// Realtime S3 fix round 1 (since 0.12.182; the coordinator's rulings of 12-20 on S3, item
        /// 2): the last frame showed the page of a set to press on, its capture begun before the
        /// set's `repress_after_ms` had passed since the application's last press of the same click
        /// (in this request or an earlier one), so it was not pressed again yet.
        PressedRecently => "pressed_recently",
        /// Since 0.12.195, of the agent's own input of a press alone (`realtime_press` `agent`): the
        /// screen lacked nothing, the battle was seen running, and the input was refused before
        /// anything was sent; the code's `caused_by` says why.
        InputRefused => "input_refused",
    }
}

crate::outcome_vocabulary! {
    /// Realtime S3 fix round 1 (vocabulary `realtime_limit`, since 0.12.182; the coordinator's
    /// rulings of 12-20 on S3, items 3 and 4): the bound that ended a judgement without its verdict,
    /// the value `realtime_limit` of `realtime_not_pressed` and `realtime_unconfirmed` and a
    /// shortfall's `limit` in the answer; absent where a frame ended it (pages of two sets) or a
    /// failure after a press did.
    #[derive(Serialize, Deserialize)]
    #[serde(rename_all = "snake_case")]
    pub enum RealtimeLimit: "realtime_limit" {
        /// The entry's `settle_within_ms` passed while the judgement looked for a page to decide.
        Settle => "settle",
        /// The set's `confirm_within_ms` passed after its last press.
        Confirm => "confirm",
        /// The request's own bound passed ([`RealtimeAction::judging_bound_ms`]): the frames took
        /// longer than the format's times allow.
        Total => "total",
    }
}

/// Realtime S3: what a judgement decided ([`RealtimeJudgement::verdict`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RealtimeVerdict {
    /// The set's pause was pressed and its paused page seen.
    Paused,
    /// A paused page of one set was seen before anything was pressed: nothing was.
    AlreadyPaused,
    /// A page of the package that is no set's was seen: the battle is over or was never on, and
    /// nothing more was pressed (`presses` says whether a press came before it).
    NotInBattle,
    /// The set's resume was pressed and its battle page seen without a paused page; for a step's
    /// start, pressed (its pause's frames tell whether it took).
    Resumed,
    /// A battle page of one set without a paused page was seen before anything was pressed:
    /// nothing was.
    AlreadyRunning,
}

impl RealtimeVerdict {
    /// Whether the verdict answers a judgement of `press`.
    const fn answers(self, press: RealtimePress) -> bool {
        matches!(
            (self, press),
            (Self::NotInBattle, _)
                | (Self::Paused | Self::AlreadyPaused, RealtimePress::Pause)
                | (Self::Resumed | Self::AlreadyRunning, RealtimePress::Resume)
        )
    }
}

/// Realtime S3: why a judgement ended without its verdict ([`RealtimeJudgement::shortfall`]).
/// Realtime S3 fix round 1 (since 0.12.182): `limit` is the bound that ended it, absent where a
/// frame or a failure did.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum RealtimeShortfall {
    /// Nothing was pressed: the screen did not give the evidence a safe press needs
    /// (`realtime_not_pressed`); the game may still be running.
    NotPressed {
        evidence: RealtimeEvidence,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        limit: Option<RealtimeLimit>,
    },
    /// The click was pressed and the page it leads to was not seen in time, or a failure came after
    /// the press (the coordinator's rulings of 12-20 on S3, item 1: its code the receipt's
    /// `caused_by`) (`realtime_unconfirmed`): the press was sent, the game's state is not known.
    Unconfirmed {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        limit: Option<RealtimeLimit>,
    },
}

impl RealtimeShortfall {
    /// The bound that ended the judgement, if one did.
    pub const fn limit(self) -> Option<RealtimeLimit> {
        match self {
            Self::NotPressed { limit, .. } | Self::Unconfirmed { limit } => limit,
        }
    }
}

/// Realtime S3: one frame a judgement read ([`RealtimeJudgement::frames`]).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RealtimeFrame {
    /// The frame, captured and committed under the request's lease; its picture stays on this
    /// machine, as every captured frame's.
    pub frame: LabOperationFrame,
    /// Whether the declaration's package was evaluated whole on it; a frame that was not decides
    /// nothing.
    pub complete: bool,
    /// The pages of the package that matched it, ids without the game prefix, in the package's
    /// order.
    pub pages: Vec<String>,
    /// When its capture began: milliseconds after the judgement began, on the Runtime's clock.
    pub at_ms: u64,
}

/// Realtime S3: what one judgement of a realtime takeover saw and did. It reads frames one after
/// another, the first at once, until a page decides it or its declared time (or the request's
/// bound) passed; it ends with a verdict or a shortfall, exactly one. Its answer lists the last
/// [`MAX_REALTIME_JUDGEMENT_FRAMES`] frames it read and counts them all (`captures`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RealtimeJudgement {
    pub press: RealtimePress,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub verdict: Option<RealtimeVerdict>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shortfall: Option<RealtimeShortfall>,
    /// The set whose page decided it, or whose page it pressed on or found without its target.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub set_id: Option<String>,
    /// That set's `operable_while_paused`: only told, never enforced (the coordinator's rulings of
    /// 12-20, item 4).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub operable_while_paused: Option<bool>,
    /// How many times the click was pressed: 0 to the set's `max_presses`.
    pub presses: u64,
    /// The milliseconds from its start to its end, on the Runtime's clock.
    pub waited_ms: u64,
    /// Realtime S3 fix round 1 (the coordinator's rulings of 12-20 on S3, item 4): every frame it
    /// read, at least those `frames` lists.
    pub captures: u64,
    /// The last frames it read, at most [`MAX_REALTIME_JUDGEMENT_FRAMES`], oldest first.
    pub frames: Vec<RealtimeFrame>,
}

impl RealtimeJudgement {
    /// Whether it ended without its verdict.
    pub const fn fell_short(&self) -> bool {
        self.shortfall.is_some()
    }

    /// Since 0.12.195: whether it is of a resume that ended with the battle seen running, resumed by
    /// it or running before.
    pub const fn saw_battle_run(&self) -> bool {
        matches!(
            self.verdict,
            Some(RealtimeVerdict::Resumed | RealtimeVerdict::AlreadyRunning)
        )
    }

    /// Since 0.12.195: whether its click was pressed and a page that is no set's came after it: the
    /// battle may be over, or that page may only stand between the click and the battle.
    pub fn pressed_out_of_battle(&self) -> bool {
        self.verdict == Some(RealtimeVerdict::NotInBattle) && self.presses > 0
    }

    /// Since 0.12.196: whether it saw a page that is no set's before anything was pressed: no battle
    /// is on.
    pub fn found_no_battle(&self) -> bool {
        self.verdict == Some(RealtimeVerdict::NotInBattle) && self.presses == 0
    }

    /// Whether it holds together: of a set's own click, never of the agent's input; a verdict of
    /// its click or a shortfall, never both; no press
    /// before `already_paused`, `already_running` or `not_pressed`, at least one before `paused`,
    /// `resumed` and `unconfirmed`, never more than [`MAX_REALTIME_PRESSES`]; a set, with its flag,
    /// for every verdict and shortfall but `not_in_battle` and an `unrecognized` or `ambiguous`
    /// screen; 1 to [`MAX_REALTIME_JUDGEMENT_FRAMES`] frames, no more than `captures`, each read
    /// within `waited_ms`, each page id of the page id's bound.
    pub fn is_well_formed(&self) -> bool {
        let (presses_fit, needs_set) = match (self.verdict, self.shortfall) {
            (Some(verdict), None) if verdict.answers(self.press) => match verdict {
                RealtimeVerdict::AlreadyPaused | RealtimeVerdict::AlreadyRunning => {
                    (self.presses == 0, true)
                }
                RealtimeVerdict::Paused | RealtimeVerdict::Resumed => (self.presses >= 1, true),
                RealtimeVerdict::NotInBattle => (true, false),
            },
            (None, Some(RealtimeShortfall::NotPressed { evidence, .. })) => (
                self.presses == 0 && evidence != RealtimeEvidence::InputRefused,
                matches!(
                    evidence,
                    RealtimeEvidence::TargetMissing | RealtimeEvidence::PressedRecently
                ),
            ),
            (None, Some(RealtimeShortfall::Unconfirmed { .. })) => (self.presses >= 1, true),
            _ => (false, false),
        };
        presses_fit
            && self.press != RealtimePress::Agent
            && self.presses <= MAX_REALTIME_PRESSES
            && self.set_id.is_some() == self.operable_while_paused.is_some()
            && (!needs_set || self.set_id.is_some())
            && self
                .set_id
                .as_deref()
                .is_none_or(|set_id| realtime_text(set_id, MAX_STANDARD_PACK_PAGE_ID_BYTES))
            && (1..=MAX_REALTIME_JUDGEMENT_FRAMES).contains(&self.frames.len())
            && u64::try_from(self.frames.len()).is_ok_and(|listed| listed <= self.captures)
            && self.frames.iter().all(|frame| {
                frame.at_ms <= self.waited_ms
                    && frame
                        .pages
                        .iter()
                        .all(|page| realtime_text(page, MAX_STANDARD_PACK_PAGE_ID_BYTES))
            })
    }
}

/// Realtime S3: the terminal record of a `RealtimeControl` that judged
/// ([`REALTIME_CONTROL_RECORD_SCHEMA`]), an artifact of the request written once its lease was let
/// go: the request, the application, the action, the package it judged by (`package_id`, the
/// coordinator's rulings of 12-20 on S3, item 6) and the answer, as the receipt carries it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RealtimeControlRecord {
    pub schema_version: String,
    pub request_id: RequestId,
    pub instance_id: InstanceId,
    pub action: RealtimeAction,
    pub package_id: String,
    pub answer: RealtimeControlAnswer,
}

crate::outcome_vocabulary! {
    /// Realtime S2 (vocabulary `realtime_problem`; the coordinator's rulings of 12-20, item 9: one
    /// code, its causes told apart by a value): why a game root's `realtime.json`, or the package
    /// its entry of the application's server names, does not serve a realtime declaration
    /// (`realtime_declaration_invalid`). `json_pointer` names the place in the file; where the
    /// contract crate's reader or its check of the references named the problem,
    /// `standard_pack_problem` gives its own word too.
    pub enum RealtimeProblem: "realtime_problem" {
        /// The contract crate's reader refuses the file (its first problem).
        FileInvalid => "file_invalid",
        /// The entry's package is no package of the game root's `bundle.json`.
        PackageNotListed => "package_not_listed",
        /// The entry's package cannot be read as a package (the kernel's reader refused it).
        PackageUnreadable => "package_unreadable",
        /// `bundle.json` lists the package under another server, or its control declaration names
        /// another game or server.
        IdentityMismatch => "identity_mismatch",
        /// The package is not `recognize_only`.
        PackageIneligible => "package_ineligible",
        /// A page of a set is no page of the package.
        PageUnknown => "page_unknown",
        /// A click follows a target that is no recognition target of the package.
        TargetUnknown => "target_unknown",
        /// A click follows a target of the package that gives it no box to press.
        TargetBoxless => "target_boxless",
        /// A click's box does not fit the package's base.
        ClickOutside => "click_outside",
        /// Realtime S3 fix round 1 (since 0.12.182; the coordinator's rulings of 12-20 on S3, item
        /// 6): the row a realtime takeover counts under names one package, and the declaration of
        /// its server now names another, or the package read under that name declares another id
        /// (the root was placed again since the declaration): declare the takeover again.
        PackageChanged => "package_changed",
    }
}

/// A text of the answer: 1 to `most` bytes without a control character.
fn realtime_text(text: &str, most: usize) -> bool {
    !text.is_empty() && text.len() <= most && !text.chars().any(char::is_control)
}

/// The refusal of a `RealtimeControl` request or answer of the wrong shape.
fn invalid_realtime_control() -> RuntimeContractError {
    RuntimeContractError::new(RuntimeContractCode::InvalidRealtimeControl)
}

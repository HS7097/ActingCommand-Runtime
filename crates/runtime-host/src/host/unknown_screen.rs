// SPDX-License-Identifier: AGPL-3.0-only

//! The owner's direction of 12-25 and the coordinator's rulings of 12-25 and 12-26 on the unknown
//! screen (since 0.12.186; `contracts/contained-page-observation.md`, "A screen no page is recognised
//! on"): what a run on its way to the home page does by itself on such a screen, by its game root's
//! `unknown_screen` ([`StandardPackUnknownScreen`]). A root without the member hands nothing here,
//! and its runs are what they were.
//!
//! - **Where.** The kernel offers each frame that did not give the running package what it awaited
//!   to the shared interrupt pages (`host/standard_pack.rs`); one on which none of them matches
//!   comes here. `Handled` pauses the wait for the time this took and has it look again;
//!   `NotHandled` lets it go on, and end, as without the declaration.
//! - **When.** The package is on its way to the home page
//!   ([`RuntimeContainedTask::on_the_way_home`]), the frame is no transition frame of the wait, no
//!   page of the package and none of the feature package is on it, and the screen stayed unchanged
//!   for `settle_ms`, which this waits out itself: a step's own limit may be shorter. A screen that
//!   changes, or shows a page, goes back to the wait with nothing done, but for one that goes on
//!   changing (below). A frame a page was recognised on is remembered, and no page is looked for on
//!   the later ones that still show it (item 29 of the rulings of 12-26 on the unknown screen, as
//!   every item below). A frame of one colour alone (since 0.12.188, item 47; [`blank_screen`]) is no
//!   screen: nothing is read of it, looked for on it or pressed, and it counts for nothing; the screen
//!   after it is first seen when it shows, a capture that saw no picture breaking its time as well. A
//!   screen that goes blank within a handling is waited for, `settle_ms` at most (item 51): what shows
//!   then is a change, and the handling goes on with it; where it stays blank the handling ends.
//! - **What.** The whole screen is read. One button with a close word is pressed; a second button, one
//!   with a choice word beside it, or one box of several declared words in a row, ends the run with
//!   nothing of it pressed; one choice word alone, as a download shows beside its progress, leaves the
//!   screen, nothing of it pressed (item 49), and the wait has the time of the handling back (item 53);
//!   a text that could not be read whole leaves the screen as it is. Without any declared word, and
//!   after a word that did nothing, come (since 0.12.188, item 33), each once on a screen: the
//!   declaration's icons found on the frame that was read, in their order, each in the middle of its
//!   box (item 34); its positions in their order; and, where it says so and the device's input sends
//!   it, the back key (item 36). A word and an icon are on the screen: they are pressed as soon as it
//!   is still. A position and the key are blind: they wait until the screen itself stood for the whole
//!   of `settle_ms`, the first screen and every later one alike (item 28), its text read again after
//!   that wait. Nothing is pressed on a look without a word while the screen's other look, read before,
//!   has a button: that look is waited for, and its button pressed; where it is not back within
//!   `settle_ms`, the look without a word is a new screen (item 44).
//! - **Each press** follows one read of what is in front (another application: the screen is left; no
//!   answer: it is pressed, but on an iOS handset, since 0.12.196, where the screen is left with
//!   nothing pressed) and, after it, a frame that shows the screen that was read and no
//!   page: a page that came is never pressed on, and a frame that changed a little since the read
//!   has the text read once more. Where a later look still differs so much from the frame read last,
//!   it is told from the screen's other look, read before that, as well (item 27). It shows that
//!   one: the screen goes to and fro between the two, and what was read of the one it shows is what
//!   is pressed, after one more read of it where it was not read right before the last. Or it shows
//!   neither: the screen moves, and it is left with nothing pressed. Where both looks were read with
//!   one button each, not the same one at the same place, the screen is left whichever of them it
//!   shows (item 42). Where telling whether a page is on that frame took more than
//!   [`LAST_LOOK_MAX`], one more frame is compared with it and with the frame that was read (item
//!   31), and the limits are asked again.
//!   No input asks what is in front (of an emulator or an Android handset since 0.12.185, of an iOS
//!   handset since 0.12.196), so this read is the only one before the press. The press is the run's
//!   own input: its stop, its deadline, its instance's fence, its key and its display map hold for it,
//!   and an iOS handset's own read of its orientation before a coordinate input. A press that read
//!   refuses leaves the screen.
//! - **Afterwards** the screen is waited for until it is still again. A page: the wait goes on.
//!   Every other screen is read again before anything else is pressed on it, whether its frame
//!   changed or not, since a dialog in the place of another changes a frame too little to tell. An
//!   unchanged frame that reads the same ([`unknown_screen_reads_same`]: the very same declared
//!   words, the other texts read well enough but for their numbers, each within a few pixels of its
//!   place): the press did nothing, and the next thing is tried. Where something else showed in between,
//!   another screen, a page or reads of one that moved, it stands since it is back; after a blank frame
//!   it is a new screen.
//!   Anything else: a new screen, from the first. A page only the feature package knows is pressed by
//!   its one close word, or without any declared word by the first icon found on it, once (item 35),
//!   never at a position or by the key; without either, or while it moves, the wait has it back, and
//!   where its press did nothing or a limit came it is left as any screen is.
//! - **A screen that does not stand still** (since 0.12.188, items 37, 46, 48, 50 and 52;
//!   [`RuntimeContainedTask::press_moving`]): where screens without a page were seen for `settle_ms`
//!   and none stood for it, their words alone are gone by, whether one screen goes on moving or others
//!   take its place, as the cards of a dialog that turn every other second. The time is of them all,
//!   and goes on where a handling gave the wait a screen back that changed before it stood. Two looks a
//!   second apart are read. The same one close word at the same place on both, both read whole and with
//!   no choice word, no page on the second and no other application in front: it is pressed where the
//!   second read found it, unless one more look right before the press shows a page or a blank frame,
//!   or telling whether a page is on it took more than [`LAST_LOOK_MAX`]. The same two or more declared
//!   words on both end the run: a dialog of several buttons. One choice word alone on both does not.
//!   Anything else: nothing is done, and the next two reads wait for `settle_ms`, or where neither had
//!   any declared word for twice the time before these, up to [`MOVING_GAP_MAX_SETTLES`] times
//!   `settle_ms`. Two reads are made only where they leave the run the time to deal with a still screen
//!   after them. A screen read as two buttons (item 42) is not dealt with so.
//! - **The end.** Nothing left to try, a screen that moves, or a limit: the screen is left and not
//!   tried again in this run, but for a read that only ran out of its time, a screen that moved and
//!   one read as two buttons (items 40 and 42), which a later frame may bring again while the run has
//!   the time for it. Either of the last two is unsteady from then on (item 43): it stands only while
//!   each look is as near to the one before it as a press asks for, its time starts with the frame that
//!   starts the handling, not with the wait's before it, and starts again after a press on it. It is
//!   the same screen as it moves on, also over the reads of two looks at it, however long they took
//!   (item 54), and over a press by its words (item 56). So a dialog that took the place of another
//!   passes, a screen that goes on moving is dealt with by its words alone, and one that goes on
//!   between two buttons is not read again. The time a press keeps is the device's (item 30): an iOS
//!   handset's two reads, of what is in front and of its orientation, may take longer.
//!   A frame the run cannot use after a press ends the run, whatever is in front. Every press and every
//!   end is a `navigation_warning` of the run; the texts of the screen go to its diagnostics alone.

use super::contained_task::{
    RuntimeContainedTask, ScreenMoment, ScreenPlace, input_not_performed, orientation_refusal,
    saw_no_picture,
};
use super::display_calibration::may_retry_at_arrival;
use super::foreground::refused_by_gate;
use super::navigation::operation_failure;
use super::standard_pack::{RunInterrupts, interrupt_failure};
use super::*;
use crate::codes::{UnknownScreenCode, UnknownScreenGesture, UnknownScreenStop};
use actingcommand_contract::outcome::CauseRelation;
use actingcommand_contract::{
    DeviceSystem, StandardPackUnknownScreen, TaskTimingBudgetOrigin,
    UNKNOWN_SCREEN_LOOK_INTERVAL_MS, UNKNOWN_SCREEN_LOOKS_RESERVE_MS,
    UNKNOWN_SCREEN_PRESS_RESERVE_MS, UnknownScreenPosition, unknown_screen_moving_ms,
};
use actingcommand_device::{DeviceResourceQuiescence, IosFront, IosFrontMismatch};
use actingcommand_display_adapter::{Anchor, Rect};
use actingcommand_execution_kernel::{
    ColorDigest, ContainedTaskError, ContainedTaskGuardEvaluation, KeyInputSupport, Scene,
    SharedInterruptFrame, SharedInterruptVerdict, StepKey, UnknownScreenButton,
    UnknownScreenMovingVerdict, UnknownScreenReading, UnknownScreenSight, UnknownScreenUnread,
    UnknownScreenVerdict, blank_screen, canonical_page_anchor, judged_screen_moved,
    unknown_screen_moving_verdict, unknown_screen_reads_same, unknown_screen_same_button,
    unknown_screen_verdict, whole_screen_digest, whole_screen_moved,
};
use actingcommand_recognition_pack::{OcrTextEvidence, PackRect};

/// How often a screen is looked at while it is waited for.
const LOOK_INTERVAL: Duration = Duration::from_millis(UNKNOWN_SCREEN_LOOK_INTERVAL_MS as u64);

/// How long after the last look at a screen a press may still go by it (the coordinator's rulings of
/// 12-26 on the unknown screen, item 31): where telling whether a page is on it took longer, the
/// screen is looked at once more, or where it moves nothing is pressed by the two reads before it.
const LAST_LOOK_MAX: Duration = Duration::from_secs(1);

/// How many times `settle_ms` screens that do not stand still are seen at most before the next two
/// reads of them (item 52): two reads that found none of the declared words double that time.
const MOVING_GAP_MAX_SETTLES: u32 = 8;

type Answer<T> = Result<T, ContainedTaskRunError<RequestFailure>>;

/// A run's `unknown_screen`, fixed at its preparation, and what the run did by it.
pub(super) struct RunUnknownScreen {
    declared: Arc<StandardPackUnknownScreen>,
    /// The packages of the run's server the bundle registers as `startup` or `return_home`.
    way_home_packages: BTreeSet<String>,
    /// The frame offered last, while the run was on its way to the home page.
    watched: Option<Watched>,
    /// The frame a page was recognised on last, handed back to the wait with nothing done.
    recognised: Option<Recognised>,
    /// The screens the run left, each tried once in a run (but for a read that only ran out of its
    /// time, a screen that moved and one read as two buttons,
    /// [`RuntimeContainedTask::leave_for_now`]).
    tried: Vec<ColorDigest>,
    /// The looks of the unsteady screens: those the run left as one that moves, and those it read as
    /// two buttons (items 42 and 43), with what they went on to ([`Self::changed`]).
    unsteady: Vec<ColorDigest>,
    /// Those of them that were read as two buttons: two more reads that show one of them say nothing
    /// of the other, so such a screen is never pressed while it does not stand (items 37 and 42).
    two_buttons: Vec<ColorDigest>,
    /// The screens without a page seen up to now, while none of them stood for `settle_ms` (items 37
    /// and 46): none before the first, once a page or a blank frame showed, one stood, one was pressed
    /// or left. After two reads of one that moves they are seen anew, by the interval those reads left.
    restless: Option<Restless>,
    /// How often a screen the run dealt with went blank and another came after it (item 51).
    blanks: u32,
    /// The presses of the run, those that changed nothing counted.
    presses: u32,
    /// The time the run's handlings took so far, their waits and reads included.
    spent: Duration,
    /// A limit of the declaration is used up: the run handles no such screen any more.
    over: bool,
    /// The run recorded that its own time is too short for a next step, which it says once (item 52).
    told_short: bool,
    /// The instance's input answered the back key as one it does not send, though the table of its
    /// backends says that it does: no handling of the run presses it again.
    key_refused: bool,
}

impl RunUnknownScreen {
    pub(super) fn new(
        declared: StandardPackUnknownScreen,
        way_home_packages: BTreeSet<String>,
    ) -> Self {
        Self {
            declared: Arc::new(declared),
            way_home_packages,
            watched: None,
            recognised: None,
            tried: Vec::new(),
            unsteady: Vec::new(),
            two_buttons: Vec::new(),
            restless: None,
            blanks: 0,
            presses: 0,
            spent: Duration::ZERO,
            over: false,
            told_short: false,
            key_refused: false,
        }
    }

    /// The time a screen stands before anything is done on it.
    fn settle(&self) -> Duration {
        milliseconds(self.declared.settle_ms)
    }

    /// Whether the run left the screen of `digest` before.
    fn left_before(&self, digest: &ColorDigest) -> Answer<bool> {
        shows_one_of(&self.tried, digest)
    }

    /// Whether the frame of `digest` shows an unsteady screen.
    fn is_unsteady(&self, digest: &ColorDigest) -> Answer<bool> {
        shows_one_of(&self.unsteady, digest)
    }

    /// Whether the frame of `digest` breaks the time a screen stands that showed `earlier` right
    /// before it, though it is no change: an unsteady screen stands by the bound a press asks for
    /// alone (items 42 and 43). Every other stands by the change.
    fn starts_anew(&self, earlier: &ColorDigest, digest: &ColorDigest) -> Answer<bool> {
        Ok(self.is_unsteady(digest)? && judged_moved(earlier, digest)?)
    }

    /// Whether `later`, the frame looked at after `earlier`, shows another screen. Where it shows the
    /// same one and that is unsteady, it stays so however far it moves on, a little at a time.
    fn changed(&mut self, earlier: &ColorDigest, later: &ColorDigest) -> Answer<bool> {
        if moved(earlier, later)? {
            return Ok(true);
        }
        for looks in [&mut self.unsteady, &mut self.two_buttons] {
            if shows_one_of(looks, earlier)? && !shows_one_of(looks, later)? {
                looks.push(later.clone());
            }
        }
        Ok(false)
    }

    /// [`Self::changed`] for a look the wait's next frame may come after, which that frame is not
    /// compared with: where it shows an unsteady screen it is kept itself, so that the next frame, no
    /// change from it, shows the same one still, and starts no handling as a screen that stands. A read
    /// of the text may lie between the two looks: after one of an unsteady screen the later one is of
    /// the same, however far it moved on meanwhile (item 54), and so is the look after it
    /// ([`Restless::unsteady`]). One of two buttons is told by the change alone.
    fn moved_on(&mut self, earlier: &ColorDigest, later: &ColorDigest) -> Answer<()> {
        let unsteady = self.is_unsteady(earlier)?;
        if !self.changed(earlier, later)? {
            for looks in [&mut self.unsteady, &mut self.two_buttons] {
                if shows_one_of(looks, later)? {
                    looks.push(later.clone());
                }
            }
        } else if unsteady {
            self.unsteady.push(later.clone());
        }
        let unsteady = self.is_unsteady(later)?;
        if let Some(restless) = &mut self.restless {
            restless.unsteady = unsteady;
        }
        Ok(())
    }

    /// Keeps the looks `reads` were made of, and `now` beside them, as an unsteady screen's, read as
    /// two buttons where the reads are of two.
    fn keep_looks(&mut self, reads: &Reads<'_>, now: Option<&ColorDigest>) {
        let looks = std::iter::once(&reads.last)
            .chain(&reads.before)
            .map(|read| &read.frame)
            .chain(now)
            .cloned()
            .collect::<Vec<_>>();
        if reads.buttons_differ() {
            self.two_buttons.extend(looks.iter().cloned());
        }
        self.unsteady.extend(looks);
    }

    /// The wait offered `scene`, of `digest` and seen at `seen`, on which no page is known: it goes on
    /// with the screens seen before where it came right after the frame the run looked at last
    /// (`moment`, [`ScreenMoment::follows`]), and is the first of them otherwise.
    fn goes_on(
        &mut self,
        scene: &Scene,
        digest: &ColorDigest,
        seen: Instant,
        moment: ScreenMoment,
        observation: u32,
    ) {
        if !self
            .restless
            .as_ref()
            .is_some_and(|restless| moment.follows(restless.moment, observation))
        {
            self.restless = None;
        }
        self.seen_on(Some(scene), digest, seen, moment);
    }

    /// A look of `digest` at `seen` on which no page is known goes on with the screens seen before, or
    /// is the first of them; `scene` is that look where no page was looked for on it yet. The first after
    /// two reads whose last look was of an unsteady screen is of the same one (item 54), and so is the
    /// first after a press by such reads (item 56).
    fn seen_on(
        &mut self,
        scene: Option<&Scene>,
        digest: &ColorDigest,
        seen: Instant,
        moment: ScreenMoment,
    ) {
        let gap = self.gap();
        match &mut self.restless {
            Some(Restless {
                since: Some(_),
                moment: last,
                ..
            }) => *last = moment,
            restless => {
                if restless.as_ref().is_some_and(|reads| reads.unsteady) {
                    self.unsteady.push(digest.clone());
                }
                *restless = Some(Restless {
                    since: Some(seen),
                    first: scene.cloned(),
                    moment,
                    gap,
                    unsteady: false,
                });
            }
        }
    }

    /// How long those screens are seen before two of them are read (item 52): `settle_ms`, but for what
    /// two reads left ([`Self::read_after`]).
    fn gap(&self) -> Duration {
        self.restless
            .as_ref()
            .map_or_else(|| self.settle(), |restless| restless.gap)
    }

    /// Two of those screens were read, or are not for want of time: the ones after them are seen anew,
    /// for `gap` before the next two.
    fn read_after(&mut self, gap: Duration, moment: ScreenMoment) {
        self.restless = Some(Restless {
            since: None,
            first: None,
            moment,
            gap,
            unsteady: self.restless.as_ref().is_some_and(|reads| reads.unsteady),
        });
    }

    /// Whether, at `seen`, the first of those screens was seen for as long as they are before two of
    /// them are read.
    fn long_restless(&self, seen: Instant) -> bool {
        self.restless.as_ref().is_some_and(|restless| {
            restless
                .since
                .is_some_and(|since| seen.saturating_duration_since(since) >= restless.gap)
        })
    }

    /// Whether a page was recognised on a frame that the one of `digest`, offered by a wait of the
    /// package `package`, still shows, by the bound a press asks for ([`judged_moved`]); a frame that
    /// shows another screen forgets it.
    fn recognised_before(&mut self, package: &str, digest: &ColorDigest) -> Answer<bool> {
        if let Some(known) = &self.recognised
            && known.package == package
            && !judged_moved(&known.digest, digest)?
        {
            return Ok(true);
        }
        self.recognised = None;
        Ok(false)
    }

    /// The frame offered last, at `seen`, showed a page: a screen without one is first seen after it,
    /// and stands since then at the earliest, whether or not the frames differ enough to tell it from
    /// the page.
    fn page_seen(&mut self, seen: Instant) {
        if let Some(watched) = &mut self.watched {
            watched.since = seen;
        }
        self.restless = None;
    }

    /// The time of a press on a screen already read, with the looks around it and the reads of what
    /// is in front before it.
    fn press_time(&self, handling: &Handling<'_>) -> Duration {
        milliseconds(self.declared.after_press_ms) + milliseconds(handling.press_reserve_ms)
    }

    /// The time of one read of the whole screen, at most its target's own limit, in milliseconds.
    fn text_ms(&self, handling: &Handling<'_>) -> u64 {
        handling
            .features
            .text_target_timeout_ms(&self.declared.text_target)
            .unwrap_or(0)
    }

    /// The time of one read of the whole screen and of a press by it.
    fn read_time(&self, handling: &Handling<'_>) -> Duration {
        Duration::from_millis(self.text_ms(handling)).saturating_add(self.press_time(handling))
    }

    /// The time of two reads of a screen that moves, one look after the other (item 37), and of the
    /// handling of a still screen after them (item 52), as the tools count it too
    /// ([`unknown_screen_moving_ms`]).
    fn moving_time(&self, handling: &Handling<'_>) -> Duration {
        Duration::from_millis(unknown_screen_moving_ms(
            &self.declared,
            self.text_ms(handling),
            handling.press_reserve_ms,
        ))
    }
}

/// Screens without a page, one after the other, none of which stood for `settle_ms`: one that goes on
/// changing a little, or others in its place every other second (items 37 and 46).
struct Restless {
    /// When the first of them was seen; none from two reads of them, or a press by those on an unsteady
    /// one, to the next one.
    since: Option<Instant>,
    /// The first of them, while no page was looked for on it: a wait's frame that differs from the one
    /// before it is only looked at once the run would go on with it.
    first: Option<Scene>,
    /// Where the run stood at the last of them.
    moment: ScreenMoment,
    /// How long they are seen before two of them are read (item 52).
    gap: Duration,
    /// Whether the last look of two reads before them, or the one a press by those went by, was of an
    /// unsteady screen ([`RunUnknownScreen::moved_on`]).
    unsteady: bool,
}

/// A frame a page was recognised on, and the package whose wait saw it: another package has pages of
/// its own.
struct Recognised {
    package: String,
    digest: ColorDigest,
}

/// An offered frame, as the next one is compared with it.
struct Watched {
    digest: ColorDigest,
    /// Since when the screen is unchanged.
    since: Instant,
    moment: ScreenMoment,
}

/// One look at the screen.
struct Screen {
    scene: Scene,
    digest: ColorDigest,
    /// When the run took it.
    seen: Instant,
}

impl Screen {
    fn of(scene: Scene, seen: Instant) -> Answer<Self> {
        let digest = whole_screen_digest(&scene).map_err(ContainedTaskRunError::Task)?;
        Ok(Self {
            scene,
            digest,
            seen,
        })
    }
}

/// A screen that stands still.
struct Shown {
    screen: Screen,
    /// The page of it only the feature package knows, if any.
    page: Option<String>,
    /// Since when it is unchanged.
    since: Instant,
}

/// What one look at the screen gave.
enum Look {
    Screen(Screen),
    /// It shows no screen (item 47): a frame of one colour alone ([`blank_screen`]), as a game shows
    /// between two of its screens, or no picture at all (an all-black one its backend refused as no
    /// frame).
    Blank,
    /// A frame the run cannot use, with its refusal: one of the other orientation than its
    /// package's, or one of a display that is not calibrated yet.
    Unusable(Box<ContainedTaskRunError<RequestFailure>>),
}

/// One read of a screen: what it said, and how much of that was tried since.
struct Read<'a> {
    /// Which read of the handling it is, from 1.
    number: u32,
    /// The frame that was read.
    frame: ColorDigest,
    texts: Vec<OcrTextEvidence>,
    /// What to try by it, in order; not empty.
    gestures: Vec<Gesture<'a>>,
    /// What was tried on the screen and changed nothing, each by what it goes by and its name: an icon
    /// may be found on one frame of the screen and not on the next.
    tried: Vec<(UnknownScreenGesture, String)>,
    /// Whether the press before it changed the screen, as far as this read tells.
    last_press_changed: Option<bool>,
}

impl Read<'_> {
    /// The screen's one button, pressed already or not; none where no declared word was on it.
    fn button(&self) -> Option<&UnknownScreenButton> {
        match self.gestures.first() {
            Some(Gesture::CloseWord(button)) => Some(button),
            _ => None,
        }
    }

    /// Whether `gesture` was tried on the screen already.
    fn was_tried(&self, gesture: &Gesture<'_>) -> bool {
        self.tried
            .iter()
            .any(|(by, label)| *by == gesture.by() && label == gesture.label())
    }

    /// Why the screen is left when none of its gestures is left to try.
    fn nothing_left(&self) -> UnknownScreenStop {
        if self.tried.is_empty() {
            UnknownScreenStop::PositionUnplaced
        } else {
            UnknownScreenStop::NoGestureLeft
        }
    }

    /// Its gestures before the one of index `end` are tried, those that lie nowhere on this display
    /// passed over.
    fn tried_before(&mut self, end: usize) {
        for gesture in &self.gestures[..end] {
            let name = (gesture.by(), gesture.label().to_owned());
            if !self.tried.contains(&name) {
                self.tried.push(name);
            }
        }
    }
}

/// The reads of the screen that stands now.
struct Reads<'a> {
    last: Read<'a>,
    /// The last one of another look of the screen, its frame farther from the last read's than a press
    /// allows; reads of the last one's own look may have come since. None from before the last press.
    before: Option<Read<'a>>,
    /// Whether the last read was made before the last press.
    pressed: bool,
    /// Whether a frame that changed a little since a read had the text read again; once for each
    /// press.
    again: bool,
    /// Since when the screen stands if its next read says that it is another one: a press or a small
    /// change lies between that read and the last. None where only a wait for the same screen does.
    stands: Option<Instant>,
}

impl Reads<'_> {
    /// `now`, a frame of the screen that changed a little, is read before anything is pressed on it.
    fn read_again(&mut self, shown: &mut Shown, now: Screen) -> Step {
        self.again = true;
        self.stands = Some(now.seen);
        shown.screen = now;
        Step::Read
    }

    /// Whether both looks of the screen were read with one button each, not the same one at the same
    /// place (item 42): together two buttons, either of which may have been read without the other.
    fn buttons_differ(&self) -> bool {
        let before = self.before.as_ref().and_then(Read::button);
        self.last
            .button()
            .zip(before)
            .is_some_and(|(last, before)| !unknown_screen_same_button(last, before))
    }

    /// Whether the look read last has no declared word and the other one has a button (item 44): no
    /// position is pressed on the look without it, the button is waited for.
    fn button_elsewhere(&self) -> bool {
        self.last.button().is_none() && self.before.as_ref().and_then(Read::button).is_some()
    }

    /// The other look did not come back: what was read of it is dropped, and the look read last is a
    /// new screen, from its first gesture.
    fn drop_other_look(&mut self) {
        self.before = None;
        self.again = false;
        self.last.tried.clear();
    }

    /// The screen shows its other look again: the read of that look and the last one change places.
    /// Answers whether the one it shows was read right before the other: an older read may say what
    /// is no longer there.
    fn turn(&mut self) -> bool {
        let Some(before) = &mut self.before else {
            return false;
        };
        let right_before = before.number.saturating_add(1) == self.last.number;
        std::mem::swap(&mut self.last, before);
        right_before
    }
}

/// The page on a look at a screen beside the one the screen was found with.
enum Found {
    Same,
    Other,
    /// It could not be judged: that ends the handling.
    Done(SharedInterruptVerdict),
}

/// What a look at the screen says beside its reads.
enum Told {
    /// It ends the handling.
    Done(SharedInterruptVerdict),
    /// Another screen, or a page.
    Changed,
    /// The frame read last.
    Last(Screen),
    /// Not that one, but the frame of the other look read before it ([`Reads::before`]): the screen
    /// goes to and fro between the two.
    Before(Screen),
    /// The same screen, a little changed since it was read, and not read again for that yet.
    Little(Screen),
}

/// What comes after a read.
enum Step {
    Done(SharedInterruptVerdict),
    /// The screen is another one, or shows a page.
    Changed,
    /// The screen is read again first.
    Read,
    /// The last read's gesture of this index is pressed.
    Press(usize, Press),
}

/// A press that every look and read before it allows.
struct Press {
    /// What is sent, a tap in the device's own pixels.
    action: InputAction,
    /// The outcome of the read of what is in front where it said nothing.
    unread: Option<Outcome>,
}

/// What came of waiting for a screen to stand for `settle_ms`.
enum Stood {
    Done(SharedInterruptVerdict),
    /// It did.
    Whole,
    /// It is another one, or shows a page.
    Changed,
    /// It goes on moving, now as this look shows it (item 37).
    Moving(Box<Screen>),
}

/// What a look that broke the time a screen stands is to the run (item 37).
enum Onward {
    /// The run waits on for a screen that stands, also where it has no time for reads (item 52).
    Stays,
    /// The screens were seen for `settle_ms` and none stood: their words alone are gone by.
    Moves,
    /// It could not be judged: that ends the handling.
    Done(SharedInterruptVerdict),
}

/// One more look at a screen that moves, no page on it.
enum Further {
    Screen(Screen),
    /// Nothing is pressed by the reads: the handling's answer, or none where the run goes on.
    Ends(Option<SharedInterruptVerdict>),
}

/// What came of a gesture that was sent.
enum Sent {
    Pressed,
    /// The device's input does not perform it, and nothing was sent.
    NotPerformed,
    /// It ends the handling.
    Done(SharedInterruptVerdict),
}

/// One handling: from the frame that starts it to its answer.
struct Handling<'a> {
    /// The package whose wait saw the frame.
    package: &'a PreparedContainedTask,
    features: Arc<PreparedContainedTask>,
    /// The package's own pages as ids of `pages.json`.
    own: BTreeSet<String>,
    started: Instant,
    /// The time a press keeps on the run's device beside `after_press_ms`, in milliseconds.
    press_reserve_ms: u32,
    /// Whether the back key may be pressed: the declaration says so and the device's input sends it
    /// (item 36).
    back_key: bool,
    /// How often it read the screen's text.
    reads: u32,
    presses: u32,
    /// Whether the handling's last press changed the screen; none before its first, and after one on
    /// a screen that moved, which changes by itself.
    last_press_changed: Option<bool>,
}

/// A page on the screen, as an id of `pages.json`.
struct KnownPage {
    page: String,
    /// Only the feature package knows it: no page of the running package, and no interrupt page the
    /// run handles.
    features_only: bool,
}

impl Handling<'_> {
    /// The page on `scene`: one of the running package's, else one of the feature package's; none
    /// on a screen no page is recognised on.
    fn page_on(
        &self,
        interrupts: &RunInterrupts,
        scene: &Scene,
    ) -> Result<Option<KnownPage>, ContainedTaskError> {
        if let Some(page) = self.package.known_pages_on_scene(scene)?.first() {
            return Ok(Some(KnownPage {
                page: canonical_page_anchor(self.package.game(), page),
                features_only: false,
            }));
        }
        let listed = self
            .features
            .matching_pages_on_scene(scene, &self.features.page_ids())?
            .iter()
            .map(|page| canonical_page_anchor(self.features.game(), page))
            .collect::<Vec<_>>();
        let handled = listed
            .iter()
            .find(|page| interrupts.takes_page(page, &self.own));
        Ok(match handled {
            Some(page) => Some(KnownPage {
                page: page.clone(),
                features_only: false,
            }),
            None => listed.into_iter().next().map(|page| KnownPage {
                page,
                features_only: true,
            }),
        })
    }
}

/// One thing to try on a screen, in the order they are tried in (item 33).
enum Gesture<'a> {
    CloseWord(UnknownScreenButton),
    /// An icon of the declaration, found on the frame that was read (item 34).
    Icon(FoundIcon),
    Position(&'a UnknownScreenPosition),
    /// The device's back key (item 36).
    BackKey,
}

/// An icon found on a frame: its target's id and its box there.
struct FoundIcon {
    target: String,
    rect: PackRect,
}

impl Gesture<'_> {
    /// Whether it is pressed only once the screen stood for the whole of `settle_ms` (items 28, 34 and
    /// 36): a button's own word and an icon say that the screen is there, a place and a key say
    /// nothing.
    const fn waits(&self) -> bool {
        matches!(self, Self::Position(_) | Self::BackKey)
    }

    const fn by(&self) -> UnknownScreenGesture {
        match self {
            Self::CloseWord(_) => UnknownScreenGesture::CloseWord,
            Self::Icon(_) => UnknownScreenGesture::Icon,
            Self::Position(_) => UnknownScreenGesture::Position,
            Self::BackKey => UnknownScreenGesture::BackKey,
        }
    }

    /// The declaration's own name of it.
    fn label(&self) -> &str {
        match self {
            Self::CloseWord(button) => &button.word,
            Self::Icon(icon) => &icon.target,
            Self::Position(position) => &position.id,
            Self::BackKey => "back_key",
        }
    }

    /// Where it is pressed; none for a key.
    fn place(&self) -> Option<ScreenPlace> {
        let rect = |x: i32, y: i32, width: i32, height: i32| {
            Rect::new(
                i64::from(x),
                i64::from(y),
                i64::from(width),
                i64::from(height),
            )
        };
        match self {
            Self::CloseWord(UnknownScreenButton { rect: seen, .. })
            | Self::Icon(FoundIcon { rect: seen, .. }) => Some(ScreenPlace::Seen(rect(
                seen.x,
                seen.y,
                seen.width,
                seen.height,
            ))),
            Self::Position(declared) => Some(ScreenPlace::Declared(
                rect(declared.x, declared.y, declared.width, declared.height),
                declared.display_anchor.map(Anchor::from),
            )),
            Self::BackKey => None,
        }
    }
}

/// What came after a screen that was pressed or changed.
enum Next {
    /// The handling's answer.
    Done(SharedInterruptVerdict),
    /// A screen that is still again.
    Screen {
        shown: Box<Shown>,
        /// Whether something else came between it and the screen that was pressed: a look at another
        /// screen or page, a blank frame, or reads of screens that moved.
        broken: bool,
    },
}

/// What the looks for a screen that is still again found.
enum Sought {
    /// The handling's answer.
    Done(SharedInterruptVerdict),
    Still(Box<Shown>),
    /// None was for `settle_ms` (item 37): the last look.
    Moving(Box<Screen>),
}

/// What one read of the instance's device says is in front (the coordinator's rulings of 12-25 on
/// the unknown screen, item 5).
enum Front {
    /// The instance's application.
    Assigned,
    /// Another application, or the instance's is not running or not in front.
    Other,
    /// The device did not say, with the read's outcome; a press is asked for all the same. Of an iOS
    /// handset only where its application is there and the frame is of its other orientation, which
    /// the input's own read refuses.
    Unread(Outcome),
    /// Since 0.12.196: an iOS handset did not say, with why. No press is asked for: its input does
    /// not ask what is in front any more, and nobody else would.
    Untold(Outcome),
}

/// Whether what is in front of the device lets a press be asked for
/// ([`RuntimeContainedTask::press_allowed`]).
enum Allowed {
    /// It does, with the outcome of a read that said nothing.
    Press(Option<Outcome>),
    /// It does not, and the screen was left: the handling's answer.
    Done(SharedInterruptVerdict),
}

fn milliseconds(value: u32) -> Duration {
    Duration::from_millis(u64::from(value))
}

fn moved(earlier: &ColorDigest, later: &ColorDigest) -> Answer<bool> {
    whole_screen_moved(earlier, later).map_err(ContainedTaskRunError::Task)
}

/// Whether the frame of `digest` shows one of the screens of `frames`.
fn shows_one_of(frames: &[ColorDigest], digest: &ColorDigest) -> Answer<bool> {
    for frame in frames {
        if !moved(frame, digest)? {
            return Ok(true);
        }
    }
    Ok(false)
}

/// Whether `later` changed since `earlier` by the tighter bound a press asks for
/// ([`judged_screen_moved`]).
fn judged_moved(earlier: &ColorDigest, later: &ColorDigest) -> Answer<bool> {
    judged_screen_moved(earlier, later).map_err(ContainedTaskRunError::Task)
}

/// Whether a capture failed by a frame the run cannot use ([`Look::Unusable`]): the failures a
/// wait after a started application goes on over by its own rules.
fn unusable(refused: &ContainedTaskRunError<RequestFailure>) -> bool {
    match refused {
        ContainedTaskRunError::Task(error) => orientation_refusal(error),
        ContainedTaskRunError::NonfatalOperation(failure) => may_retry_at_arrival(failure),
        ContainedTaskRunError::Boundary(_) => false,
    }
}

impl HostShared {
    /// Ruling 5: what is in front of the instance `instance_alias`, by one read-only query of its
    /// device: `ForegroundView`'s, or for an iOS handset one `acib front` for the frame `frame`
    /// (which no input asks since 0.12.196), with nothing recorded or invalidated. A query that fails
    /// says nothing: no gate to a press on any other device, but of an iOS handset
    /// ([`Front::Untold`]). A child of it left unconfirmed is settled as every adb check of an
    /// instance's own is, the instance fenced and the run failing with the fence.
    fn front_application(
        &self,
        request: &ValidatedRuntimeRequest<'_>,
        instance_alias: &str,
        frame: Option<actingcommand_contract::InputFrameReference>,
    ) -> Result<Front, RequestFailure> {
        let resolved = self.resolve_instance(instance_alias)?;
        let unread = || {
            Outcome::new(HostCode::ApplicationForegroundUnknown)
                .operation(HostLocation::InterruptHandle)
        };
        let ios = resolved.handset_system() == Some(DeviceSystem::Ios);
        let observed = if ios {
            let Some(frame) = frame else {
                return Ok(Front::Untold(unread()));
            };
            self.execution()?
                .observe_ios_front(instance_alias, frame.width, frame.height)
                .map(|front| match front {
                    IosFront::InFront(_) => Front::Assigned,
                    // The application is there; the frame is of its other orientation.
                    IosFront::NotInFront(IosFrontMismatch::IosOrientationDiffers) => {
                        Front::Unread(unread())
                    }
                    IosFront::NotInFront(_) => Front::Other,
                    IosFront::Unknown(unknown) => {
                        Front::Untold(unread().ios_front_problem(unknown.problem))
                    }
                    // Nothing was asked, for the cause an input is refused with then.
                    IosFront::PressUnsettled => Front::Untold(
                        Outcome::new(HostCode::InputIosPressUnsettled)
                            .operation(HostLocation::InterruptHandle),
                    ),
                })
        } else {
            self.execution()?
                .observe_foreground_application(instance_alias)
                .map(|observed| {
                    if observed.foreground.is_none() {
                        Front::Unread(unread())
                    } else if observed.assigned_in_front() {
                        Front::Assigned
                    } else {
                        Front::Other
                    }
                })
        };
        match observed {
            Ok(front) => Ok(front),
            Err(error)
                if error.resource_quiescence() == Some(DeviceResourceQuiescence::Unconfirmed) =>
            {
                Err(self.foreground_read_failed(
                    request,
                    resolved.instance_id(),
                    instance_alias,
                    &error,
                ))
            }
            Err(_) if ios => Ok(Front::Untold(unread())),
            Err(_) => Ok(Front::Unread(unread())),
        }
    }
}

impl RuntimeContainedTask<'_> {
    /// An offered frame on which no shared interrupt page matched.
    pub(super) fn offered_unknown_screen(
        &mut self,
        interrupts: &mut RunInterrupts,
        frame: &SharedInterruptFrame<'_>,
    ) -> Answer<SharedInterruptVerdict> {
        let Some(mut run) = interrupts.unknown_screen.take() else {
            return Ok(SharedInterruptVerdict::NotHandled);
        };
        let verdict = self.watch_screen(interrupts, &mut run, frame);
        interrupts.unknown_screen = Some(run);
        verdict
    }

    /// Whether the frame starts a handling, and the handling: it does when it shows the same screen
    /// as the frame offered right before it, which the run did not leave already, and no page is on
    /// it. A page is looked for once on the frames that show one screen (item 29); while one is on
    /// the frames, a screen without a page does not stand yet (item 28). A frame that differs from the
    /// one before starts one too where screens without a page were seen for `settle_ms` and none stood
    /// for it (item 37); until then nothing is looked for on such a frame.
    fn watch_screen(
        &mut self,
        interrupts: &mut RunInterrupts,
        run: &mut RunUnknownScreen,
        frame: &SharedInterruptFrame<'_>,
    ) -> Answer<SharedInterruptVerdict> {
        if run.over
            || frame.transition
            || !self.on_the_way_home(frame.package, &run.way_home_packages)
        {
            run.watched = None;
            return Ok(SharedInterruptVerdict::NotHandled);
        }
        // Item 47: such a frame is no screen, and the one after it is first seen when it shows.
        if blank_screen(frame.scene) {
            run.watched = None;
            run.restless = None;
            return Ok(SharedInterruptVerdict::NotHandled);
        }
        let started = self.monotonic_now();
        let digest = whole_screen_digest(frame.scene).map_err(ContainedTaskRunError::Task)?;
        let moment = self.screen_moment();
        let observation = u32::try_from(frame.package.target_sample_frames()).unwrap_or(u32::MAX);
        let mut since = None;
        if let Some(watched) = run.watched.take()
            && moment.follows(watched.moment, observation)
            && !run.changed(&watched.digest, &digest)?
            && !run.starts_anew(&watched.digest, &digest)?
        {
            since = Some(watched.since);
        }
        run.watched = Some(Watched {
            digest: digest.clone(),
            since: since.unwrap_or(started),
            moment,
        });
        let package = frame.package.package_label();
        if run.recognised_before(package, &digest)? {
            run.page_seen(started);
            return Ok(SharedInterruptVerdict::NotHandled);
        }
        run.goes_on(frame.scene, &digest, started, moment, observation);
        // One of them stood, whether or not the run left it before: those after it are seen anew.
        if since.is_some_and(|since| started.saturating_duration_since(since) >= run.settle()) {
            run.restless = None;
        }
        if since.is_none()
            && (!run.long_restless(started) || shows_one_of(&run.two_buttons, &digest)?)
        {
            return Ok(SharedInterruptVerdict::NotHandled);
        }
        if run.left_before(&digest)? {
            return Ok(SharedInterruptVerdict::NotHandled);
        }
        let mut handling = Handling {
            package: frame.package,
            features: self.features_of(interrupts)?,
            own: frame
                .own_pages
                .iter()
                .map(|page| canonical_page_anchor(frame.game, page))
                .collect(),
            started,
            press_reserve_ms: self.press_reserve_ms()?,
            back_key: run.declared.back_key && !run.key_refused && self.sends_back_key()?,
            reads: 0,
            presses: 0,
            last_press_changed: None,
        };
        // The least a handling counts as spent: one that ends before the screen was waited for may
        // come again on the next frames, as often as `max_ms` has room for a whole one.
        let mut least = Duration::ZERO;
        let verdict = match handling.page_on(interrupts, frame.scene) {
            Ok(Some(_)) => {
                run.recognised = Some(Recognised {
                    package: package.to_owned(),
                    digest,
                });
                run.page_seen(started);
                return Ok(SharedInterruptVerdict::NotHandled);
            }
            Ok(None) => {
                let screen = Screen {
                    scene: frame.scene.clone(),
                    digest,
                    seen: started,
                };
                let next = match since {
                    Some(since) => Next::Screen {
                        shown: Box::new(Shown {
                            screen,
                            page: None,
                            since,
                        }),
                        broken: false,
                    },
                    None => match self.moves_on(interrupts, run, &handling, &screen)? {
                        Onward::Stays => return Ok(SharedInterruptVerdict::NotHandled),
                        Onward::Done(verdict) => Next::Done(verdict),
                        Onward::Moves => {
                            self.after_moving(interrupts, run, &mut handling, screen)?
                        }
                    },
                };
                match next {
                    Next::Done(verdict) => verdict,
                    Next::Screen { shown, .. } => {
                        self.handle_screen(interrupts, run, &mut handling, *shown)?
                    }
                }
            }
            Err(refused) => {
                least = milliseconds(run.declared.settle_ms);
                self.leave_unjudged(run, &handling, &digest, &refused)?
            }
        };
        let spent = self.monotonic_now().saturating_duration_since(started);
        run.spent = run.spent.saturating_add(spent.max(least));
        run.watched = None;
        // Handed back because the screen changed before it stood: the wait's next frame comes right
        // after the last one the handling took, and goes on with the screens before it (item 46).
        let moment = self.screen_moment();
        if let Some(restless) = &mut run.restless {
            restless.moment = moment;
        }
        Ok(verdict)
    }

    /// The handling of the screen `shown`, on which no page is recognised, or after a press one only
    /// the feature package knows.
    fn handle_screen(
        &mut self,
        interrupts: &RunInterrupts,
        run: &mut RunUnknownScreen,
        handling: &mut Handling<'_>,
        mut shown: Shown,
    ) -> Answer<SharedInterruptVerdict> {
        let declared = Arc::clone(&run.declared);
        let read_time = run.read_time(handling);
        let mut reads: Option<Reads<'_>> = None;
        loop {
            // The screen that starts the handling stands for the whole of `settle_ms` before anything
            // is done. So does an unsteady one, whether it was not read yet or only before the last
            // press, and its time starts with the frame it shows here: nobody looked at it between
            // the frames of the wait before (item 43).
            let unsteady = run.is_unsteady(&shown.screen.digest)?;
            if reads.as_ref().is_none_or(|reads| reads.pressed)
                && (unsteady || handling.presses == 0)
            {
                if unsteady {
                    shown.since = shown.screen.seen;
                }
                let next = match self.stand(interrupts, run, handling, &mut shown)? {
                    Stood::Whole => None,
                    Stood::Done(verdict) => return Ok(verdict),
                    Stood::Changed => Some(self.after_change(interrupts, run, handling)?),
                    Stood::Moving(screen) => {
                        Some(self.after_moving(interrupts, run, handling, *screen)?)
                    }
                };
                match next {
                    None => {}
                    Some(Next::Done(verdict)) => return Ok(verdict),
                    Some(Next::Screen { shown: next, .. }) => {
                        shown = *next;
                        // What was read before the press is of the screen that went.
                        reads = None;
                        continue;
                    }
                }
            }
            if let Some(stop) = self.limit_reached(run, handling, read_time) {
                return self.leave_screen(run, handling, Some(&shown.screen.digest), stop, None);
            }
            let reading = self.read_screen(handling, &declared, &shown.screen.scene)?;
            let sight = reading.sight();
            let verdict = unknown_screen_verdict(&declared, &sight);
            let icons = match (&verdict, &shown.page) {
                (UnknownScreenVerdict::Press(_), None) | (UnknownScreenVerdict::NoWord, _) => {
                    self.icons_on(handling, &declared, &shown.screen.scene)?
                }
                _ => Vec::new(),
            };
            let mut icons = icons.into_iter().map(Gesture::Icon);
            let blind = declared
                .positions
                .iter()
                .map(Gesture::Position)
                .chain(handling.back_key.then_some(Gesture::BackKey));
            let gestures: Vec<Gesture<'_>> = match (verdict, &shown.page) {
                (UnknownScreenVerdict::Press(button), None) => {
                    std::iter::once(Gesture::CloseWord(button))
                        .chain(icons)
                        .chain(blind)
                        .collect()
                }
                (UnknownScreenVerdict::NoWord, None) => icons.chain(blind).collect(),
                // Item 35: a page the feature package knows is pressed by its word, or without one by
                // the first icon found on it, and the wait has it back without either.
                (UnknownScreenVerdict::Press(button), Some(_)) => vec![Gesture::CloseWord(button)],
                (UnknownScreenVerdict::NoWord, Some(page)) => match icons.next() {
                    Some(icon) => vec![icon],
                    None => return self.cleared(handling, page.clone()),
                },
                // What such a page asks, the page's own package answers.
                (UnknownScreenVerdict::Choice { .. }, Some(_)) => {
                    let stop = UnknownScreenStop::ChoiceShown;
                    return self.leave_screen(
                        run,
                        handling,
                        Some(&shown.screen.digest),
                        stop,
                        None,
                    );
                }
                (
                    UnknownScreenVerdict::Choice {
                        close_words,
                        choice_words,
                    },
                    None,
                ) => {
                    let digest = &shown.screen.digest;
                    return self.asked(run, handling, digest, (close_words, choice_words));
                }
                (UnknownScreenVerdict::Unread(why), _) => {
                    let stop = match why {
                        UnknownScreenUnread::Failed | UnknownScreenUnread::Incomplete => {
                            UnknownScreenStop::TextUnread
                        }
                        UnknownScreenUnread::Uncertain => UnknownScreenStop::WordUncertain,
                    };
                    let cause = reading.cause();
                    let digest = &shown.screen.digest;
                    if reading.timed_out() {
                        return self.leave_for_now(run, handling, digest, stop, cause);
                    }
                    return self.leave_screen(run, handling, Some(digest), stop, cause);
                }
                (UnknownScreenVerdict::Recognised, _) => {
                    return Ok(SharedInterruptVerdict::Handled);
                }
            };
            let (texts, minimum_confidence) = match sight {
                UnknownScreenSight::Text {
                    blocks,
                    minimum_confidence,
                } => (blocks, minimum_confidence),
                // Neither has a gesture.
                UnknownScreenSight::Page(_) | UnknownScreenSight::Unread(_) => (Vec::new(), 0.0),
            };
            let mut last = Read {
                number: handling.reads,
                frame: shown.screen.digest.clone(),
                texts,
                gestures,
                tried: Vec::new(),
                last_press_changed: handling.last_press_changed,
            };
            let mut read = match reads.take() {
                None => Reads {
                    last,
                    before: None,
                    pressed: false,
                    again: false,
                    stands: None,
                },
                Some(earlier) => {
                    if unknown_screen_reads_same(
                        &declared,
                        minimum_confidence,
                        &earlier.last.texts,
                        &last.texts,
                    ) {
                        last.tried.clone_from(&earlier.last.tried);
                        // A page has one press, whichever of its icons is found on it next.
                        if shown.page.is_some() && !last.tried.is_empty() {
                            last.tried_before(last.gestures.len());
                        }
                    } else {
                        // A frame too little changed to tell, and another text on it: another
                        // screen, tried from its first gesture. The press before it, if it was read
                        // before that press, did change the screen; one on a screen that moved
                        // since then says nothing of it.
                        if !earlier.last.tried.is_empty() && handling.last_press_changed.is_some() {
                            handling.last_press_changed = Some(true);
                            last.last_press_changed = Some(true);
                        }
                        if let Some(stands) = earlier.stands {
                            shown.since = stands;
                        }
                    }
                    // Another read of the look read last leaves what was read of the other one.
                    let before = if judged_moved(&earlier.last.frame, &last.frame)? {
                        (!earlier.pressed).then_some(earlier.last)
                    } else {
                        earlier.before
                    };
                    Reads {
                        last,
                        before,
                        pressed: false,
                        again: earlier.again,
                        stands: None,
                    }
                }
            };
            // Two buttons from here on, whatever the next look shows (item 42).
            if read.buttons_differ() {
                run.keep_looks(&read, None);
            }

            let step = self.next_step(interrupts, run, handling, &mut shown, &mut read)?;
            let (index, press) = match step {
                Step::Done(verdict) => return Ok(verdict),
                Step::Read => {
                    reads = Some(read);
                    continue;
                }
                Step::Changed => match self.after_change(interrupts, run, handling)? {
                    Next::Done(verdict) => return Ok(verdict),
                    Next::Screen { shown: next, .. } => {
                        shown = *next;
                        continue;
                    }
                },
                Step::Press(index, press) => (index, press),
            };
            let gesture = &read.last.gestures[index];
            let digest = &shown.screen.digest;
            match self.press_gesture(run, handling, gesture, press, digest)? {
                Sent::Pressed => {}
                Sent::Done(verdict) => return Ok(verdict),
                // The back key, the last of all: the screen is left as where no key may be pressed.
                Sent::NotPerformed => {
                    let stop = read.last.nothing_left();
                    return self.leave_screen(run, handling, Some(digest), stop, None);
                }
            }
            let (presses, blanks) = (handling.presses, run.blanks);
            match self.next_screen(interrupts, run, handling, Some(&shown))? {
                Next::Done(verdict) => return Ok(verdict),
                Next::Screen {
                    shown: next,
                    broken,
                } => {
                    let next = *next;
                    // What shows after a blank frame is a new screen, whatever it is (item 51).
                    let another = run.blanks != blanks
                        || run.changed(&shown.screen.digest, &next.screen.digest)?
                        || next.page != shown.page;
                    // A press on a screen that moved in between has its own answer.
                    if handling.presses == presses {
                        handling.last_press_changed = Some(another);
                    }
                    if another {
                        shown = next;
                    } else {
                        // The press did not break the time the screen stands, unless its next read
                        // says that it is another one. Something else that showed in between did, and
                        // the screen stands since it is back (item 28).
                        read.last.tried_before(index + 1);
                        reads = Some(Reads {
                            last: read.last,
                            before: None,
                            pressed: true,
                            again: false,
                            stands: Some(next.since),
                        });
                        let since = if broken { next.since } else { shown.since };
                        shown = Shown { since, ..next };
                    }
                }
            }
        }
    }

    /// The screen's whole text read on `scene`, a frame of the handling, the read put into the run's
    /// diagnostics.
    fn read_screen(
        &mut self,
        handling: &mut Handling<'_>,
        declared: &StandardPackUnknownScreen,
        scene: &Scene,
    ) -> Answer<UnknownScreenReading> {
        let reading = handling
            .features
            .read_unknown_screen(scene, &declared.text_target);
        handling.reads = handling.reads.saturating_add(1);
        self.diagnostic_guard(
            Some(declared.text_target.as_str()),
            Some(&reading.evaluation),
            ContainedTaskGuardEvaluation::UnknownScreen,
        )
        .map_err(ContainedTaskRunError::Boundary)?;
        Ok(reading)
    }

    /// Item 34: the declaration's icons found on `scene`, the frame whose text was read, in their
    /// order, by the evaluation an offline trial calls too. Each evaluation goes into the run's
    /// diagnostics; one that failed found nothing.
    fn icons_on(
        &mut self,
        handling: &Handling<'_>,
        declared: &StandardPackUnknownScreen,
        scene: &Scene,
    ) -> Answer<Vec<FoundIcon>> {
        let mut icons = Vec::new();
        for icon in handling
            .features
            .read_unknown_screen_icons(scene, &declared.icon_targets)
        {
            self.diagnostic_guard(
                Some(icon.target.as_str()),
                Some(&icon.evaluation),
                ContainedTaskGuardEvaluation::UnknownScreen,
            )
            .map_err(ContainedTaskRunError::Boundary)?;
            if let Some(rect) = icon.found() {
                icons.push(FoundIcon {
                    target: icon.target,
                    rect,
                });
            }
        }
        Ok(icons)
    }

    /// The screen of `digest` asks something, with so many close and choice words (`words`): the run
    /// ends with nothing of it pressed. What another application asks is no question of the game's: the
    /// screen is left. So is one with a choice word alone (item 49), which may break off a download that
    /// goes on so slowly that two looks at it are alike: that it stays ends no run, and the wait, which
    /// is for the download now, has the time of this handling back, as for a screen that stayed blank
    /// (item 53). The screen is not tried again, so only this once.
    fn asked(
        &mut self,
        run: &mut RunUnknownScreen,
        handling: &Handling<'_>,
        digest: &ColorDigest,
        words: (u32, u32),
    ) -> Answer<SharedInterruptVerdict> {
        if matches!(self.front()?, Front::Other) {
            let stop = UnknownScreenStop::OtherApplication;
            return self.leave_screen(run, handling, Some(digest), stop, None);
        }
        let (close_words, choice_words) = words;
        if close_words.saturating_add(choice_words) < 2 {
            let stop = UnknownScreenStop::LoneChoice;
            self.leave_screen(run, handling, Some(digest), stop, None)?;
            return Ok(SharedInterruptVerdict::Handled);
        }
        Err(interrupt_failure(
            RuntimeHostError::request(
                UnknownScreenCode::Choice,
                HostLocation::InterruptHandle,
                RuntimeErrorCode::BackendOperationFailed,
            )
            .with_outcome_values(|outcome| {
                outcome
                    .close_words_shown(close_words)
                    .choice_words_shown(choice_words)
                    .presses(handling.presses)
            }),
        ))
    }

    /// The one place anything is sent: `press`, by `gesture`, on the frame taken last, of a screen of
    /// `digest`. It is recorded, and `after_press_ms` waited out; or the handling's answer where the
    /// device's own gate refused it and nothing was sent; or a back key the instance's input answered
    /// it does not perform (whatever its table says), nothing sent and nothing recorded here, as
    /// where the table of its backends says so (item 36). The screens that follow are seen anew.
    fn press_gesture(
        &mut self,
        run: &mut RunUnknownScreen,
        handling: &mut Handling<'_>,
        gesture: &Gesture<'_>,
        press: Press,
        digest: &ColorDigest,
    ) -> Answer<Sent> {
        let input = match self.send_screen_input(press.action) {
            Ok(input) => input,
            Err(refused)
                if matches!(gesture, Gesture::BackKey) && input_not_performed(&refused) =>
            {
                run.key_refused = true;
                return Ok(Sent::NotPerformed);
            }
            Err(refused) if refused_by_gate(&refused) => {
                let (stop, cause) = (
                    UnknownScreenStop::PressRefused,
                    Some(refused.error.outcome()),
                );
                return self
                    .leave_screen(run, handling, Some(digest), stop, cause)
                    .map(Sent::Done);
            }
            Err(failure) => return Err(operation_failure(failure)),
        };
        run.presses = run.presses.saturating_add(1);
        run.restless = None;
        handling.presses = handling.presses.saturating_add(1);
        self.record_press(run, handling, gesture, press.unread, input)?;
        self.wait_on_screen(milliseconds(run.declared.after_press_ms))?;
        Ok(Sent::Pressed)
    }

    /// Items 37 and 46, whether the run goes on with `now` by its words alone: a look that differs from
    /// the one before it and on which no page was recognised, where screens without a page were seen
    /// for the whole of `settle_ms`, or for longer after reads without a word ([`Restless::gap`]), and
    /// none of them stood for it, whether one moved or others came in its place. Not where `now` shows a
    /// screen read as two buttons (item 42), which is dealt with only once it stands (item 43). Nor where
    /// the two reads would leave no time to deal with a screen that stands after them (item 52): they
    /// are passed over, nothing is recorded, and the run goes on with the screens that stand.
    fn moves_on(
        &mut self,
        interrupts: &RunInterrupts,
        run: &mut RunUnknownScreen,
        handling: &Handling<'_>,
        now: &Screen,
    ) -> Answer<Onward> {
        if !run.long_restless(now.seen) || shows_one_of(&run.two_buttons, &now.digest)? {
            return Ok(Onward::Stays);
        }
        if self
            .time_limit(run, handling, run.moving_time(handling))
            .is_some()
        {
            run.read_after(run.gap(), self.screen_moment());
            return Ok(Onward::Stays);
        }
        let first = run
            .restless
            .as_mut()
            .and_then(|restless| restless.first.take());
        let page = match &first {
            Some(first) => handling.page_on(interrupts, first),
            None => Ok(None),
        };
        match page {
            Ok(None) => Ok(Onward::Moves),
            // The first of them showed a page: `now` is the first without one.
            Ok(Some(_)) => {
                run.restless = None;
                run.seen_on(None, &now.digest, now.seen, self.screen_moment());
                Ok(Onward::Stays)
            }
            Err(refused) => self
                .leave_unjudged(run, handling, &now.digest, &refused)
                .map(Onward::Done),
        }
    }

    /// Item 37: `screen`, a look at a screen that moves and shows no page, is dealt with by its words
    /// ([`Self::press_moving`]). Where nothing was pressed yet, the wait has the screen back; after a
    /// press the next screen is this handling's.
    fn after_moving(
        &mut self,
        interrupts: &RunInterrupts,
        run: &mut RunUnknownScreen,
        handling: &mut Handling<'_>,
        screen: Screen,
    ) -> Answer<Next> {
        match self.press_moving(interrupts, run, handling, screen)? {
            Some(verdict) => Ok(Next::Done(verdict)),
            None => self.after_change(interrupts, run, handling),
        }
    }

    /// Item 37: the text of `first`, a look at a screen that moves and shows no page, is read, and that
    /// of one more look [`LOOK_INTERVAL`] later, which may show another screen in its place. Both read
    /// whole, with one close word each, the same one at the same place, no choice word on either, no
    /// page on the second look and no other application in front: the button is pressed where the second
    /// read found it. That both found it there stands for the comparison with the screen that was read;
    /// the reads and the question may have taken long, so one more look comes right before the press
    /// (item 50), and a page, a blank frame, one the run cannot use or one that took longer than
    /// [`LAST_LOOK_MAX`] to tell a page on keeps it from being made. No icon, position or key is ever
    /// pressed here.
    /// The same two or more declared words on both: the screen asks something (item 48). Anything else,
    /// one choice word alone on both included: nothing is done, and the next two reads come no sooner
    /// than after `settle_ms`; where neither read found a declared word, after twice the time before
    /// these, up to [`MOVING_GAP_MAX_SETTLES`] times `settle_ms` (item 52). The handling's answer, or none
    /// where the run goes on.
    fn press_moving(
        &mut self,
        interrupts: &RunInterrupts,
        run: &mut RunUnknownScreen,
        handling: &mut Handling<'_>,
        first: Screen,
    ) -> Answer<Option<SharedInterruptVerdict>> {
        let declared = Arc::clone(&run.declared);
        // Whatever comes of it, the next screens are seen anew, the time of these reads not counted.
        let gap = run.gap();
        run.read_after(gap, self.screen_moment());
        // For the time of the reads itself, see `moves_on`.
        if let Some(stop) = self.limit_reached(run, handling, Duration::ZERO) {
            return self.leave_screen(run, handling, None, stop, None).map(Some);
        }
        let earlier = self.read_screen(handling, &declared, &first.scene)?.sight();
        self.wait_on_screen(LOOK_INTERVAL)?;
        let now = match self.look_further(interrupts, run, handling, &first)? {
            Further::Screen(now) => now,
            Further::Ends(answer) => return Ok(answer),
        };
        let later = self.read_screen(handling, &declared, &now.scene)?.sight();
        let verdict = unknown_screen_moving_verdict(&declared, &earlier, &later);
        let gap = if matches!(
            verdict,
            UnknownScreenMovingVerdict::Nothing { words: false }
        ) {
            let longest = run.settle().saturating_mul(MOVING_GAP_MAX_SETTLES);
            gap.saturating_mul(2).min(longest)
        } else {
            run.settle()
        };
        run.read_after(gap, self.screen_moment());
        let gesture = match verdict {
            UnknownScreenMovingVerdict::Press(button) => Gesture::CloseWord(button),
            UnknownScreenMovingVerdict::Choice {
                close_words,
                choice_words,
            } => {
                return self
                    .asked(run, handling, &now.digest, (close_words, choice_words))
                    .map(Some);
            }
            UnknownScreenMovingVerdict::Nothing { .. } => return Ok(None),
        };
        // The reads may have taken the time the press needs.
        if let Some(stop) = self.limit_reached(run, handling, run.press_time(handling)) {
            return self.leave_screen(run, handling, None, stop, None).map(Some);
        }
        let unread = match self.press_allowed(run, handling, &now.digest)? {
            Allowed::Press(unread) => unread,
            Allowed::Done(verdict) => return Ok(Some(verdict)),
        };
        let now = match self.look_further(interrupts, run, handling, &now)? {
            Further::Screen(now) => now,
            Further::Ends(answer) => return Ok(answer),
        };
        // Telling whether a page is on that look took too long: a page may be there by now (item 31).
        if self.monotonic_now().saturating_duration_since(now.seen) > LAST_LOOK_MAX {
            return Ok(None);
        }
        let Some(action) = self.gesture_input(&gesture) else {
            return Ok(None);
        };
        let press = Press { action, unread };
        let sent = self.press_gesture(run, handling, &gesture, press, &now.digest)?;
        // It changes by itself: whether the press changed it is not known.
        handling.last_press_changed = None;
        // Item 56: the first look after a press on an unsteady screen is of the same one, however far it
        // moved on meanwhile ([`RunUnknownScreen::seen_on`]).
        if matches!(sent, Sent::Pressed) && run.is_unsteady(&now.digest)? {
            run.restless = Some(Restless {
                since: None,
                first: None,
                moment: self.screen_moment(),
                gap: run.settle(),
                unsteady: true,
            });
        }
        Ok(match sent {
            Sent::Done(verdict) => Some(verdict),
            Sent::Pressed | Sent::NotPerformed => None,
        })
    }

    /// One more look at a screen that moves, `before` the look before it (items 37 and 50): what it
    /// shows, or why nothing is pressed by the reads around it. A page came; a blank frame did, which is
    /// waited out (item 51); the run cannot use the frame; or it shows a screen read as two buttons
    /// (item 42), dealt with only once it stands. Any other screen may have taken the place of the
    /// first: it moves by itself.
    fn look_further(
        &mut self,
        interrupts: &RunInterrupts,
        run: &mut RunUnknownScreen,
        handling: &Handling<'_>,
        before: &Screen,
    ) -> Answer<Further> {
        let declared = Arc::clone(&run.declared);
        let now = match self.look(handling, &declared)? {
            Look::Screen(now) => now,
            Look::Blank => return self.wait_out_blank(run, handling).map(Further::Ends),
            Look::Unusable(refused) => {
                let answer = self.turned_away(run, handling, &refused)?;
                return Ok(Further::Ends(Some(answer)));
            }
        };
        match handling.page_on(interrupts, &now.scene) {
            Ok(None) => {}
            Ok(Some(_)) => {
                run.restless = None;
                return Ok(Further::Ends(None));
            }
            Err(refused) => {
                let answer = self.leave_unjudged(run, handling, &now.digest, &refused)?;
                return Ok(Further::Ends(Some(answer)));
            }
        }
        // An unsteady screen stays so as it moves on from look to look (item 43).
        run.moved_on(&before.digest, &now.digest)?;
        Ok(if shows_one_of(&run.two_buttons, &now.digest)? {
            Further::Ends(None)
        } else {
            Further::Screen(now)
        })
    }

    /// The screen changed, or shows a page: before any press the wait has it back; after one the next
    /// screen is this handling's.
    fn after_change(
        &mut self,
        interrupts: &RunInterrupts,
        run: &mut RunUnknownScreen,
        handling: &mut Handling<'_>,
    ) -> Answer<Next> {
        if handling.presses == 0 {
            return Ok(Next::Done(SharedInterruptVerdict::Handled));
        }
        self.next_screen(interrupts, run, handling, None)
    }

    /// The screen went blank (item 47) while the run dealt with it, as a game does between two of its
    /// screens: it is looked at every [`LOOK_INTERVAL`] for `settle_ms` at most, from the blank frame on
    /// (item 51). None where it shows something again: the handling goes on with that as with every
    /// change ([`Self::after_change`]), and it is a new screen, whatever was tried on the one before the
    /// blank frame. Else the handling's answer: it stayed blank, a limit came, or the run cannot use what
    /// came.
    fn wait_out_blank(
        &mut self,
        run: &mut RunUnknownScreen,
        handling: &Handling<'_>,
    ) -> Answer<Option<SharedInterruptVerdict>> {
        let declared = Arc::clone(&run.declared);
        let since = self.monotonic_now();
        run.restless = None;
        loop {
            let left = self.settle_left(run, since);
            if left.is_zero() {
                return self.stayed_blank(run, handling).map(Some);
            }
            if let Some(stop) = self.time_limit(run, handling, LOOK_INTERVAL) {
                return self.leave_screen(run, handling, None, stop, None).map(Some);
            }
            self.wait_on_screen(left.min(LOOK_INTERVAL))?;
            match self.look(handling, &declared)? {
                Look::Blank => {}
                Look::Screen(_) => {
                    run.blanks = run.blanks.saturating_add(1);
                    return Ok(None);
                }
                Look::Unusable(refused) => {
                    return self.turned_away(run, handling, &refused).map(Some);
                }
            }
        }
    }

    /// The screen stayed blank for `settle_ms`, and the handling ends. Before any press nothing is
    /// recorded; after one the run left it for that reason. Either way the screen it was is gone: the
    /// wait looks again and has the time back, as for a page that came, and a screen that follows is a
    /// new one, first seen when it shows.
    fn stayed_blank(
        &mut self,
        run: &mut RunUnknownScreen,
        handling: &Handling<'_>,
    ) -> Answer<SharedInterruptVerdict> {
        if handling.presses > 0 {
            let stop = UnknownScreenStop::ScreenBlank;
            self.leave_screen(run, handling, None, stop, None)?;
        }
        Ok(SharedInterruptVerdict::Handled)
    }

    /// Waits until the screen `shown`, not read since it came or was pressed, stood for the whole of
    /// `settle_ms`, looked at every [`LOOK_INTERVAL`]: [`Stood::Whole`], or what a look asks for
    /// before. A look that shows a change, a page but the one it was found with, or a blank frame ends
    /// it; one that only starts the time anew ([`RunUnknownScreen::starts_anew`]) does not, and `max_ms`
    /// bounds how often one may. A change or such a look says that the screen moves where the run saw it
    /// for `settle_ms` already ([`Self::moves_on`]).
    fn stand(
        &mut self,
        interrupts: &RunInterrupts,
        run: &mut RunUnknownScreen,
        handling: &Handling<'_>,
        shown: &mut Shown,
    ) -> Answer<Stood> {
        let declared = Arc::clone(&run.declared);
        let read_time = run.read_time(handling);
        loop {
            let left = self.settle_left(run, shown.since);
            if left.is_zero() {
                run.restless = None;
                return Ok(Stood::Whole);
            }
            if let Some(stop) = self.limit_reached(run, handling, left.saturating_add(read_time)) {
                return self
                    .leave_screen(run, handling, Some(&shown.screen.digest), stop, None)
                    .map(Stood::Done);
            }
            self.wait_on_screen(left.min(LOOK_INTERVAL))?;
            let next = match self.look(handling, &declared)? {
                Look::Screen(next) => next,
                Look::Blank => {
                    let answer = self.wait_out_blank(run, handling)?;
                    return Ok(answer.map_or(Stood::Changed, Stood::Done));
                }
                Look::Unusable(refused) => {
                    return self.turned_away(run, handling, &refused).map(Stood::Done);
                }
            };
            let changed = run.changed(&shown.screen.digest, &next.digest)?;
            if changed && !run.long_restless(next.seen) {
                return Ok(Stood::Changed);
            }
            match self.as_found(interrupts, run, handling, shown, &next)? {
                Found::Same => {}
                Found::Other => return Ok(Stood::Changed),
                Found::Done(verdict) => return Ok(Stood::Done(verdict)),
            }
            if changed || run.starts_anew(&shown.screen.digest, &next.digest)? {
                match self.moves_on(interrupts, run, handling, &next)? {
                    Onward::Moves => return Ok(Stood::Moving(Box::new(next))),
                    Onward::Done(verdict) => return Ok(Stood::Done(verdict)),
                    Onward::Stays if changed => return Ok(Stood::Changed),
                    Onward::Stays => shown.since = next.seen,
                }
            }
            shown.screen = next;
        }
    }

    /// Whether the page on `now` is the one the screen `shown` was found with, none included; or the
    /// handling's answer where that cannot be judged.
    fn as_found(
        &mut self,
        interrupts: &RunInterrupts,
        run: &mut RunUnknownScreen,
        handling: &Handling<'_>,
        shown: &Shown,
        now: &Screen,
    ) -> Answer<Found> {
        let same = match handling.page_on(interrupts, &now.scene) {
            Ok(None) => shown.page.is_none(),
            Ok(Some(known)) => {
                run.restless = None;
                known.features_only && shown.page.as_ref() == Some(&known.page)
            }
            Err(refused) => {
                return self
                    .leave_unjudged(run, handling, &now.digest, &refused)
                    .map(Found::Done);
            }
        };
        Ok(if same { Found::Same } else { Found::Other })
    }

    /// What comes after the last of `reads`: the next of its gestures that lies on this display is
    /// pressed once the screen stood long enough for it, another application is not in front, and a
    /// last look shows the screen that was read; else what that look asks for.
    fn next_step(
        &mut self,
        interrupts: &RunInterrupts,
        run: &mut RunUnknownScreen,
        handling: &mut Handling<'_>,
        shown: &mut Shown,
        reads: &mut Reads<'_>,
    ) -> Answer<Step> {
        if reads.button_elsewhere() {
            return self.settle_screen(interrupts, run, handling, shown, reads);
        }
        let Some(mut index) = self.next_gesture(&reads.last) else {
            let stop = reads.last.nothing_left();
            return self
                .leave_screen(run, handling, Some(&shown.screen.digest), stop, None)
                .map(Step::Done);
        };
        if reads.last.gestures[index].waits() && !self.settle_left(run, shown.since).is_zero() {
            return self.settle_screen(interrupts, run, handling, shown, reads);
        }
        if let Some(stop) = self.limit_reached(run, handling, run.press_time(handling)) {
            return self
                .leave_screen(run, handling, Some(&shown.screen.digest), stop, None)
                .map(Step::Done);
        }
        let unread = match self.press_allowed(run, handling, &shown.screen.digest)? {
            Allowed::Press(unread) => unread,
            Allowed::Done(verdict) => return Ok(Step::Done(verdict)),
        };
        // The frame the press is decided on, taken last: the screen that was read, and no page on it
        // but the one it was read with.
        let declared = Arc::clone(&run.declared);
        let look = self.look(handling, &declared)?;
        let told = self.tell(interrupts, run, handling, shown, reads, look)?;
        // Whichever of the two looks it shows, the reads of both together are of two buttons.
        if let Told::Last(now) | Told::Before(now) = &told
            && reads.buttons_differ()
        {
            let stop = UnknownScreenStop::ButtonsDiffer;
            return self
                .leave_for_now(run, handling, &now.digest, stop, None)
                .map(Step::Done);
        }
        let mut now = match told {
            Told::Done(verdict) => return Ok(Step::Done(verdict)),
            Told::Changed => return Ok(Step::Changed),
            // What a small change brought is read before anything is pressed on it.
            Told::Little(now) => return Ok(reads.read_again(shown, now)),
            Told::Last(now) => now,
            Told::Before(now) => {
                // What was read of the frame it shows now is what stands on it; read once more
                // first where that read is not the one right before the last. Where it has no word
                // and the look that went has a button, that one is waited for again.
                let right_before = reads.turn();
                handling.last_press_changed = reads.last.last_press_changed;
                if reads.button_elsewhere() {
                    shown.screen = now;
                    return self.settle_screen(interrupts, run, handling, shown, reads);
                }
                let stood = self.settle_left(run, shown.since).is_zero();
                let own = self
                    .next_gesture(&reads.last)
                    .filter(|own| right_before && (stood || !reads.last.gestures[*own].waits()));
                let Some(own) = own else {
                    shown.screen = now;
                    return Ok(Step::Read);
                };
                index = own;
                now
            }
        };
        if self.monotonic_now().saturating_duration_since(now.seen) > LAST_LOOK_MAX {
            now = match self.look(handling, &declared)? {
                // As near to the frame that was read: two small changes may make a greater one.
                Look::Screen(later)
                    if !judged_moved(&now.digest, &later.digest)?
                        && !judged_moved(&reads.last.frame, &later.digest)? =>
                {
                    later
                }
                look => {
                    return Ok(
                        match self.tell(interrupts, run, handling, shown, reads, look)? {
                            Told::Done(verdict) => Step::Done(verdict),
                            Told::Changed => Step::Changed,
                            Told::Last(later) | Told::Before(later) | Told::Little(later) => {
                                reads.read_again(shown, later)
                            }
                        },
                    );
                }
            };
            // That look may have taken the time the press needs.
            if let Some(stop) = self.limit_reached(run, handling, run.press_time(handling)) {
                return self
                    .leave_screen(run, handling, Some(&now.digest), stop, None)
                    .map(Step::Done);
            }
        }
        shown.screen = now;
        let Some(action) = self.gesture_input(&reads.last.gestures[index]) else {
            // The display's map changed with the last frame.
            reads.last.tried_before(index + 1);
            return Ok(Step::Read);
        };
        Ok(Step::Press(index, Press { action, unread }))
    }

    /// The first gesture of `read` not tried yet that lies on this display.
    fn next_gesture(&self, read: &Read<'_>) -> Option<usize> {
        read.gestures
            .iter()
            .position(|gesture| !read.was_tried(gesture) && self.gesture_input(gesture).is_some())
    }

    /// What `gesture` sends: the tap in the middle of its place, none where that lies nowhere on this
    /// display, or the back key.
    fn gesture_input(&self, gesture: &Gesture<'_>) -> Option<InputAction> {
        match gesture.place() {
            Some(place) => self.screen_tap(place),
            None => Some(StepKey::Back.action()),
        }
    }

    /// Whether the input of the run's instance sends the back key, by the capability table its backends
    /// declare ([`RuntimeContainedTask::key_support`]).
    fn sends_back_key(&mut self) -> Answer<bool> {
        self.key_support(StepKey::Back)
            .map(|support| support == KeyInputSupport::Supported)
            .map_err(operation_failure)
    }

    /// What is left of `settle_ms` for a screen unchanged since `since`.
    fn settle_left(&mut self, run: &RunUnknownScreen, since: Instant) -> Duration {
        let still = self.monotonic_now().saturating_duration_since(since);
        milliseconds(run.declared.settle_ms).saturating_sub(still)
    }

    /// Waits until the screen stood for the whole of `settle_ms`, looked at every [`LOOK_INTERVAL`],
    /// and has it read again; or what a look asks for before. Where its button is on the other look
    /// ([`Reads::button_elsewhere`]), it waits for that look first, however long the screen stood,
    /// and has it read as soon as it is back. Where it is not back within `settle_ms` of the look
    /// `shown`, the one without a word is a new screen, which stands from the last look on.
    fn settle_screen(
        &mut self,
        interrupts: &RunInterrupts,
        run: &mut RunUnknownScreen,
        handling: &Handling<'_>,
        shown: &mut Shown,
        reads: &mut Reads<'_>,
    ) -> Answer<Step> {
        let declared = Arc::clone(&run.declared);
        // Since when the look with the button is waited for, where it is.
        let mut missed = reads.button_elsewhere().then_some(shown.screen.seen);
        loop {
            let left = self.settle_left(run, missed.unwrap_or(shown.since));
            if left.is_zero() {
                if missed.take().is_none() {
                    run.restless = None;
                    return Ok(Step::Read);
                }
                reads.drop_other_look();
                shown.since = shown.screen.seen;
                continue;
            }
            // The look with the button may be back at the next look.
            let least = if missed.is_some() {
                left.min(LOOK_INTERVAL)
            } else {
                left
            };
            let need = least.saturating_add(run.read_time(handling));
            if let Some(stop) = self.limit_reached(run, handling, need) {
                return self
                    .leave_screen(run, handling, Some(&shown.screen.digest), stop, None)
                    .map(Step::Done);
            }
            self.wait_on_screen(left.min(LOOK_INTERVAL))?;
            let look = self.look(handling, &declared)?;
            match self.tell(interrupts, run, handling, shown, reads, look)? {
                Told::Done(verdict) => return Ok(Step::Done(verdict)),
                Told::Changed => return Ok(Step::Changed),
                Told::Little(now) => return Ok(reads.read_again(shown, now)),
                Told::Before(now) if missed.is_some() => {
                    shown.screen = now;
                    return Ok(Step::Read);
                }
                Told::Last(now) | Told::Before(now) => shown.screen = now,
            }
        }
    }

    /// What `look` shows beside the screen `shown` and its `reads`: the same screen while no page is
    /// on it but the one it was read with and its frame did not change since the look before; then,
    /// by the tighter bound a press asks for, which of the frames read it still shows. One that shows
    /// none of them after a second read for a small change is of a screen that moves (item 27): it is
    /// left, with nothing pressed and nothing more read, and may come again once it stands still (item
    /// 40), as an unsteady one does (item 43), or goes on moving for `settle_ms` (item 37); a page only
    /// the feature package knows is handed back as one that came, as [`Self::next_screen`] does.
    fn tell(
        &mut self,
        interrupts: &RunInterrupts,
        run: &mut RunUnknownScreen,
        handling: &Handling<'_>,
        shown: &Shown,
        reads: &Reads<'_>,
        look: Look,
    ) -> Answer<Told> {
        let now = match look {
            Look::Screen(now) => now,
            Look::Blank => {
                let answer = self.wait_out_blank(run, handling)?;
                return Ok(answer.map_or(Told::Changed, Told::Done));
            }
            Look::Unusable(refused) => {
                return self.turned_away(run, handling, &refused).map(Told::Done);
            }
        };
        match self.as_found(interrupts, run, handling, shown, &now)? {
            Found::Same => {}
            Found::Other => return Ok(Told::Changed),
            Found::Done(verdict) => return Ok(Told::Done(verdict)),
        }
        if run.changed(&shown.screen.digest, &now.digest)? {
            return Ok(Told::Changed);
        }
        if !judged_moved(&reads.last.frame, &now.digest)? {
            return Ok(Told::Last(now));
        }
        if !reads.again {
            return Ok(Told::Little(now));
        }
        if let Some(before) = &reads.before
            && !judged_moved(&before.frame, &now.digest)?
        {
            return Ok(Told::Before(now));
        }
        if let Some(page) = &shown.page {
            return self.cleared(handling, page.clone()).map(Told::Done);
        }
        run.keep_looks(reads, Some(&now.digest));
        // Item 46: neither it nor any screen before it stood for `settle_ms`, and they were seen for as
        // long: it is dealt with as the ones that change are.
        if run.long_restless(now.seen)
            && !self.settle_left(run, shown.since).is_zero()
            && !reads.buttons_differ()
        {
            return Ok(Told::Changed);
        }
        let stop = UnknownScreenStop::ScreenMoving;
        self.leave_for_now(run, handling, &now.digest, stop, None)
            .map(Told::Done)
    }

    /// The next screen that is still, looked for after a press on the screen `pressed`, or without it
    /// after a change that broke the time another one stood; or the handling's answer. While none
    /// stands, the screens that move are dealt with by their words alone (item 37).
    fn next_screen(
        &mut self,
        interrupts: &RunInterrupts,
        run: &mut RunUnknownScreen,
        handling: &mut Handling<'_>,
        pressed: Option<&Shown>,
    ) -> Answer<Next> {
        let mut broken = false;
        loop {
            let sought = self.still_screen(interrupts, run, handling, pressed, &mut broken)?;
            let screen = match sought {
                Sought::Done(verdict) => return Ok(Next::Done(verdict)),
                Sought::Still(shown) => return Ok(Next::Screen { shown, broken }),
                Sought::Moving(screen) => *screen,
            };
            broken = true;
            if let Some(verdict) = self.press_moving(interrupts, run, handling, screen)? {
                return Ok(Next::Done(verdict));
            }
        }
    }

    /// A screen that is still, looked for every [`LOOK_INTERVAL`]; the first look that shows none, once
    /// none stood for `settle_ms` ([`Self::moves_on`]); or the handling's answer: a page came, which
    /// ends it, the screen stayed blank, or a limit came. A page only the feature package knows that goes
    /// on moving is handed back as one: nothing is pressed on a page that moves. `broken` is set where a
    /// look shows another screen or page than the look before it, the first than `pressed`, or a blank
    /// frame.
    fn still_screen(
        &mut self,
        interrupts: &RunInterrupts,
        run: &mut RunUnknownScreen,
        handling: &Handling<'_>,
        pressed: Option<&Shown>,
        broken: &mut bool,
    ) -> Answer<Sought> {
        let declared = Arc::clone(&run.declared);
        let mut earlier: Option<Shown> = None;
        loop {
            if let Some(stop) = self.time_limit(run, handling, LOOK_INTERVAL) {
                let digest = earlier.as_ref().map(|earlier| &earlier.screen.digest);
                return self
                    .leave_screen(run, handling, digest, stop, None)
                    .map(Sought::Done);
            }
            let screen = match self.look(handling, &declared)? {
                Look::Screen(screen) => screen,
                Look::Blank => {
                    if let Some(verdict) = self.wait_out_blank(run, handling)? {
                        return Ok(Sought::Done(verdict));
                    }
                    earlier = None;
                    *broken = true;
                    continue;
                }
                Look::Unusable(refused) => {
                    return self.turned_away(run, handling, &refused).map(Sought::Done);
                }
            };
            let page = match handling.page_on(interrupts, &screen.scene) {
                Ok(Some(known)) if !known.features_only => {
                    run.restless = None;
                    return self.cleared(handling, known.page).map(Sought::Done);
                }
                Ok(known) => known.map(|known| known.page),
                Err(refused) => {
                    return self
                        .leave_unjudged(run, handling, &screen.digest, &refused)
                        .map(Sought::Done);
                }
            };
            if page.is_some() {
                run.restless = None;
            } else {
                run.seen_on(None, &screen.digest, screen.seen, self.screen_moment());
            }
            if let Some(before) = earlier.as_ref().or(pressed) {
                *broken |= page != before.page || moved(&before.screen.digest, &screen.digest)?;
            }
            if let Some(earlier) = &earlier {
                if !run.changed(&earlier.screen.digest, &screen.digest)? {
                    // It stands since the first look, unless a page came or went.
                    let since = if page == earlier.page {
                        earlier.since
                    } else {
                        screen.seen
                    };
                    return Ok(Sought::Still(Box::new(Shown {
                        screen,
                        page,
                        since,
                    })));
                }
                if page.is_some() && page == earlier.page {
                    return self
                        .cleared(handling, page.unwrap_or_default())
                        .map(Sought::Done);
                }
            }
            // On the first look after a press or two reads this says to stay: the screens are seen anew.
            match self.moves_on(interrupts, run, handling, &screen)? {
                Onward::Stays => {}
                Onward::Moves => return Ok(Sought::Moving(Box::new(screen))),
                Onward::Done(verdict) => return Ok(Sought::Done(verdict)),
            }
            earlier = Some(Shown {
                since: screen.seen,
                screen,
                page,
            });
            self.wait_on_screen(LOOK_INTERVAL)?;
        }
    }

    /// The time a press keeps on the run's device beside `after_press_ms` (item 30), in milliseconds.
    fn press_reserve_ms(&self) -> Answer<u32> {
        let resolved = self
            .host
            .resolve_instance(self.instance_alias)
            .map_err(operation_failure)?;
        Ok(if resolved.handset_system() == Some(DeviceSystem::Ios) {
            UNKNOWN_SCREEN_PRESS_RESERVE_MS
        } else {
            UNKNOWN_SCREEN_LOOKS_RESERVE_MS
        })
    }

    /// What is in front of the run's device now, asked for the frame the run took last.
    fn front(&self) -> Answer<Front> {
        self.host
            .front_application(
                self.request,
                self.instance_alias,
                self.last_frame_reference(),
            )
            .map_err(operation_failure)
    }

    /// Whether a press on the screen of `digest` may be asked for, by one read of what is in front
    /// ([`Self::front`]). With another application there the screen is left. So it is, since 0.12.196
    /// (the coordinator's ruling of 12-27), where an iOS handset does not say what is in front, that
    /// read's outcome the cause: nobody knows the screen, and no check after this one would find that
    /// it is another application's.
    fn press_allowed(
        &self,
        run: &mut RunUnknownScreen,
        handling: &Handling<'_>,
        digest: &ColorDigest,
    ) -> Answer<Allowed> {
        let (stop, cause) = match self.front()? {
            Front::Assigned => return Ok(Allowed::Press(None)),
            Front::Unread(outcome) => return Ok(Allowed::Press(Some(outcome))),
            Front::Other => (UnknownScreenStop::OtherApplication, None),
            Front::Untold(outcome) => (UnknownScreenStop::PressRefused, Some(outcome)),
        };
        self.leave_screen(run, handling, Some(digest), stop, cause)
            .map(Allowed::Done)
    }

    /// A look gave a frame the run cannot use (`refused`). Before a press nothing is done and the
    /// wait goes on by its own rules, which go on over such a frame after a started application. After
    /// one (the coordinator's rulings of 12-26 on the unknown screen, item 24) the press may have
    /// opened a store or a browser in its own orientation, or a turned page of the application's own:
    /// whatever is in front, the screen is left and the run ends as on a page its package does not
    /// know, the refusal its cause, so that its recovery starts the application again. What is in
    /// front, read once, says only why the screen was left.
    fn turned_away(
        &mut self,
        run: &mut RunUnknownScreen,
        handling: &Handling<'_>,
        refused: &ContainedTaskRunError<RequestFailure>,
    ) -> Answer<SharedInterruptVerdict> {
        if handling.presses == 0 {
            return Ok(SharedInterruptVerdict::NotHandled);
        }
        let refusal = match refused {
            ContainedTaskRunError::Task(error) => error.outcome(),
            ContainedTaskRunError::NonfatalOperation(failure)
            | ContainedTaskRunError::Boundary(failure) => failure.error.outcome(),
        };
        let (stop, cause) = match self.front()? {
            Front::Other => (UnknownScreenStop::OtherApplication, None),
            Front::Assigned => (UnknownScreenStop::FrameUnusable, Some(refusal.clone())),
            Front::Unread(unread) | Front::Untold(unread) => (
                UnknownScreenStop::FrameUnusable,
                Some(refusal.clone().joined(CauseRelation::Related, unread)),
            ),
        };
        self.leave_screen(run, handling, None, stop, cause)?;
        Err(ContainedTaskRunError::task_with_outcome(
            SharedCode::ContainedTaskPageUnknown,
            Outcome::new(SharedCode::ContainedTaskPageUnknown).caused_by(refusal),
        ))
    }

    /// One look at the screen, a frame of the run as its waits take theirs ([`Look`]).
    fn look(
        &mut self,
        handling: &Handling<'_>,
        declared: &StandardPackUnknownScreen,
    ) -> Answer<Look> {
        self.exit_gates().map_err(operation_failure)?;
        let looked = handling.package.capture_scene(
            self,
            handling.started,
            milliseconds(declared.max_ms),
            TaskTimingBudgetOrigin::EntryRecovery,
        );
        let scene = match looked {
            Ok(scene) => scene,
            Err(ContainedTaskRunError::NonfatalOperation(failure)) if saw_no_picture(&failure) => {
                return Ok(Look::Blank);
            }
            Err(refused) if unusable(&refused) => return Ok(Look::Unusable(Box::new(refused))),
            Err(error) => return Err(error),
        };
        let seen = self.monotonic_now();
        // An entry check's last frame is the navigation's first locate's (M-373 §5.2 item 1), and
        // this one is later than the frame the check offered.
        if self.retain_entry_scene {
            self.entry_scene = Some(scene.clone());
        }
        if blank_screen(&scene) {
            return Ok(Look::Blank);
        }
        Screen::of(scene, seen).map(Look::Screen)
    }

    /// A wait of `wait` on the Runtime's clock, the run's stop, deadline and pause checked at least
    /// every [`LOOK_INTERVAL`]; it ends no later than the run's deadline.
    fn wait_on_screen(&mut self, wait: Duration) -> Answer<()> {
        let mut left = wait;
        while !left.is_zero() {
            self.candidate_sampling_checkpoint()
                .map_err(operation_failure)?;
            let part = self.wait_within_host_deadline(left.min(LOOK_INTERVAL));
            if part.is_zero() {
                break;
            }
            self.host.kernel_pause(part);
            left = left.saturating_sub(part);
        }
        self.candidate_sampling_checkpoint()
            .map_err(operation_failure)
    }

    /// The limit that keeps the run from a next step that takes up to `need`: its presses, its time
    /// on such screens or its own time.
    fn limit_reached(
        &mut self,
        run: &RunUnknownScreen,
        handling: &Handling<'_>,
        need: Duration,
    ) -> Option<UnknownScreenStop> {
        if run.presses >= run.declared.max_presses {
            return Some(UnknownScreenStop::PressesUsed);
        }
        self.time_limit(run, handling, need)
    }

    /// [`Self::limit_reached`] of the two times alone.
    fn time_limit(
        &mut self,
        run: &RunUnknownScreen,
        handling: &Handling<'_>,
        need: Duration,
    ) -> Option<UnknownScreenStop> {
        let spent = self
            .monotonic_now()
            .saturating_duration_since(handling.started)
            .saturating_add(run.spent);
        if milliseconds(run.declared.max_ms).saturating_sub(spent) < need {
            return Some(UnknownScreenStop::TimeUsed);
        }
        self.time_left()
            .is_some_and(|left| left < need)
            .then_some(UnknownScreenStop::RunTimeShort)
    }

    /// Records the press by `gesture`, committed as the action `input`; `unread` where what was in
    /// front could not be read before it.
    fn record_press(
        &self,
        run: &RunUnknownScreen,
        handling: &Handling<'_>,
        gesture: &Gesture<'_>,
        unread: Option<Outcome>,
        input: Option<ActionId>,
    ) -> Answer<()> {
        let mut outcome = Outcome::new(UnknownScreenCode::Pressed)
            .operation(HostLocation::InterruptHandle)
            .count(run.presses)
            .limit_count(run.declared.max_presses)
            .unknown_screen_gesture(gesture.by())
            .label(gesture.label());
        if let Some(changed) = handling.last_press_changed {
            outcome = outcome.last_press_changed(changed);
        }
        if let Some(unread) = unread {
            outcome = outcome.joined(CauseRelation::Related, unread);
        }
        self.record_screen_note(outcome, input)
            .map_err(ContainedTaskRunError::Boundary)
    }

    /// `page` is on the screen after the handling's presses: the wait looks again.
    fn cleared(&self, handling: &Handling<'_>, page: String) -> Answer<SharedInterruptVerdict> {
        self.record_screen_note(
            Outcome::new(UnknownScreenCode::Cleared)
                .operation(HostLocation::InterruptHandle)
                .page_id(page.as_str())
                .presses(handling.presses),
            None,
        )
        .map_err(ContainedTaskRunError::Boundary)?;
        Ok(SharedInterruptVerdict::Handled)
    }

    /// The run leaves the screen of `digest`, on which `refused` kept it from telling whether a page
    /// is there.
    fn leave_unjudged(
        &mut self,
        run: &mut RunUnknownScreen,
        handling: &Handling<'_>,
        digest: &ColorDigest,
        refused: &ContainedTaskError,
    ) -> Answer<SharedInterruptVerdict> {
        let (stop, cause) = (UnknownScreenStop::PagesUnjudged, Some(refused.outcome()));
        if refused.provider_timed_out() {
            return self.leave_for_now(run, handling, digest, stop, cause);
        }
        self.leave_screen(run, handling, Some(digest), stop, cause)
    }

    /// [`Self::leave_screen`] for a cause of the moment, a read that ran out of its time, a screen that
    /// moved or one whose two looks were read with a button each, as a dialog in the place of another
    /// is: the wait's later frames may bring the screen here again, to stand for `settle_ms` and be
    /// read anew, while the run has the time of another handling; without it the screen is not tried
    /// again.
    fn leave_for_now(
        &mut self,
        run: &mut RunUnknownScreen,
        handling: &Handling<'_>,
        digest: &ColorDigest,
        stop: UnknownScreenStop,
        cause: Option<Outcome>,
    ) -> Answer<SharedInterruptVerdict> {
        let another = milliseconds(run.declared.settle_ms).saturating_add(run.read_time(handling));
        let last = self.limit_reached(run, handling, another).is_some();
        self.leave_screen(run, handling, last.then_some(digest), stop, cause)
    }

    /// The run leaves the screen of `digest` as it is, for `stop` and with the failure behind it
    /// (`cause`), and does not try it again (without a `digest` it may); a limit of the declaration
    /// ends all its handling. That its own time is too short holds for the rest of the run, which
    /// records it once (item 52).
    fn leave_screen(
        &self,
        run: &mut RunUnknownScreen,
        handling: &Handling<'_>,
        digest: Option<&ColorDigest>,
        stop: UnknownScreenStop,
        cause: Option<Outcome>,
    ) -> Answer<SharedInterruptVerdict> {
        run.over |= matches!(
            stop,
            UnknownScreenStop::PressesUsed | UnknownScreenStop::TimeUsed
        );
        run.tried.extend(digest.cloned());
        run.restless = None;
        if matches!(stop, UnknownScreenStop::RunTimeShort)
            && std::mem::replace(&mut run.told_short, true)
        {
            return Ok(SharedInterruptVerdict::NotHandled);
        }
        let mut outcome = Outcome::new(UnknownScreenCode::Left)
            .operation(HostLocation::InterruptHandle)
            .unknown_screen_stop(stop)
            .presses(handling.presses);
        if let Some(cause) = cause {
            outcome = outcome.joined(CauseRelation::CausedBy, cause);
        }
        self.record_screen_note(outcome, None)
            .map_err(ContainedTaskRunError::Boundary)?;
        Ok(SharedInterruptVerdict::NotHandled)
    }
}

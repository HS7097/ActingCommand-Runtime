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
//!   changes, or shows a page, goes back to the wait with nothing done. A frame a page was
//!   recognised on is remembered, and no page is looked for on the later ones that still show it
//!   (item 29 of the rulings of 12-26 on the unknown screen, as every item below).
//! - **What.** The whole screen is read. One button with a close word is pressed; one with a choice
//!   word, a second button, or one box of several declared words in a row, ends the run with nothing
//!   of it pressed; a text that could not be read whole leaves the screen as it is; without any
//!   declared word the declared positions are tried in their order, each only once the screen itself
//!   stood for the whole of `settle_ms`, the first screen and every later one alike (item 28), its
//!   text read again after that wait, and none while its other look, read before, has a button: that
//!   look is waited for, and its button pressed; where it is not back within `settle_ms`, the look
//!   without a word is a new screen (item 44). The declaration's icons and its back key are not used
//!   in this revision.
//! - **Each press** follows one read of what is in front (another application: the screen is left;
//!   no answer: it is pressed) and, after it, a frame that shows the screen that was read and no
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
//!   No input of an emulator or an Android handset asks what is in front (since 0.12.185), so there
//!   this read is the only one before the press. The press is the run's own input: its stop, its
//!   deadline, its instance's fence, its key and its display map hold for it, and an iOS handset's
//!   own read before a coordinate input. A press that read refuses leaves the screen.
//! - **Afterwards** the screen is waited for until it is still again. A page: the wait goes on.
//!   Every other screen is read again before anything else is pressed on it, whether its frame
//!   changed or not, since a dialog in the place of another changes a frame too little to tell. An
//!   unchanged frame that reads the same ([`unknown_screen_reads_same`]: the very same declared
//!   words, the other texts read well enough but for their numbers, each within a few pixels of its
//!   place): the press did nothing, and the next thing is tried.
//!   Anything else: a new screen, from the first. A page only the feature package knows is pressed by
//!   its one close word alone, never at a position; without one, or while it moves, the wait has it
//!   back, and where its word did nothing or a limit came it is left as any screen is.
//! - **The end.** Nothing left to try, a screen that moves, or a limit: the screen is left and not
//!   tried again in this run, but for a read that only ran out of its time, a screen that moved and
//!   one read as two buttons (items 40 and 42), which a later frame may bring again while the run has
//!   the time for it. Either of the last two is unsteady from then on (item 43): it stands only while
//!   each look is as near to the one before it as a press asks for, its time starts with the frame that
//!   starts the handling, not with the wait's before it, and starts again after a press on it. So a
//!   dialog that took the place of another passes, and a screen that goes on moving, or between two
//!   looks, is not read again. The time a press keeps is the device's (item 30): an iOS handset's two
//!   reads of what is in front take longer. A frame the run cannot use after a press ends the run,
//!   whatever is in front. Every press and every end is a `navigation_warning` of the run; the texts of
//!   the screen go to its diagnostics alone.

use super::contained_task::{
    RuntimeContainedTask, ScreenMoment, ScreenPlace, orientation_refusal, saw_no_picture,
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
    UNKNOWN_SCREEN_LOOKS_RESERVE_MS, UNKNOWN_SCREEN_PRESS_RESERVE_MS, UnknownScreenPosition,
};
use actingcommand_device::{DeviceResourceQuiescence, IosFront, IosFrontMismatch};
use actingcommand_display_adapter::{Anchor, Rect};
use actingcommand_execution_kernel::{
    ColorDigest, ContainedTaskError, ContainedTaskGuardEvaluation, Scene, SharedInterruptFrame,
    SharedInterruptVerdict, UnknownScreenButton, UnknownScreenSight, UnknownScreenUnread,
    UnknownScreenVerdict, canonical_page_anchor, judged_screen_moved, unknown_screen_reads_same,
    unknown_screen_same_button, unknown_screen_verdict, whole_screen_digest, whole_screen_moved,
};
use actingcommand_recognition_pack::OcrTextEvidence;

/// How often a screen is looked at while it is waited for.
const LOOK_INTERVAL: Duration = Duration::from_secs(1);

/// How long after the last look at a screen a press may still go by it (the coordinator's rulings of
/// 12-26 on the unknown screen, item 31): where telling whether a page is on it took longer, the
/// screen is looked at once more.
const LAST_LOOK_MAX: Duration = Duration::from_secs(1);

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
    /// The presses of the run, those that changed nothing counted.
    presses: u32,
    /// The time the run's handlings took so far, their waits and reads included.
    spent: Duration,
    /// A limit of the declaration is used up: the run handles no such screen any more.
    over: bool,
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
            presses: 0,
            spent: Duration::ZERO,
            over: false,
        }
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
        if self.is_unsteady(earlier)? && !self.is_unsteady(later)? {
            self.unsteady.push(later.clone());
        }
        Ok(false)
    }

    /// Keeps the looks `reads` were made of as an unsteady screen's.
    fn keep_looks(&mut self, reads: &Reads<'_>) {
        let looks = std::iter::once(&reads.last).chain(&reads.before);
        self.unsteady.extend(looks.map(|read| read.frame.clone()));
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

    /// The frame offered last showed a page: a screen without one stands since then at the earliest,
    /// whether or not the frames differ enough to tell it from the page.
    fn stands_from(&mut self, since: Instant) {
        if let Some(watched) = &mut self.watched {
            watched.since = since;
        }
    }

    /// The time of a press on a screen already read, with the looks around it and the reads of what
    /// is in front before it.
    fn press_time(&self, handling: &Handling<'_>) -> Duration {
        milliseconds(self.declared.after_press_ms) + handling.press_reserve
    }

    /// The time of one read of the whole screen, at most its target's own limit, and of a press by
    /// it.
    fn read_time(&self, handling: &Handling<'_>) -> Duration {
        let read = handling
            .features
            .text_target_timeout_ms(&self.declared.text_target)
            .unwrap_or(0);
        Duration::from_millis(read).saturating_add(self.press_time(handling))
    }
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
    /// The capture saw no picture (an all-black one its backend refused as no frame), as a screen
    /// between two others shows.
    NoPicture,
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
    /// How many of its gestures, from the first, changed nothing.
    tried: usize,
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
        self.last.tried = 0;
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
    Press(Press),
}

/// A press that every look and read before it allows.
struct Press {
    /// Its gesture, of the last read's.
    index: usize,
    tap: InputAction,
    /// The outcome of the read of what is in front where it said nothing.
    unread: Option<Outcome>,
}

/// One handling: from the frame that starts it to its answer.
struct Handling<'a> {
    /// The package whose wait saw the frame.
    package: &'a PreparedContainedTask,
    features: Arc<PreparedContainedTask>,
    /// The package's own pages as ids of `pages.json`.
    own: BTreeSet<String>,
    started: Instant,
    /// The time a press keeps on the run's device beside `after_press_ms`.
    press_reserve: Duration,
    /// How often it read the screen's text.
    reads: u32,
    presses: u32,
    /// Whether the handling's last press changed the screen; none before its first.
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

/// One thing to try on a screen.
enum Gesture<'a> {
    CloseWord(UnknownScreenButton),
    Position(&'a UnknownScreenPosition),
}

impl Gesture<'_> {
    /// Whether it is pressed only once the screen stood for the whole of `settle_ms` (item 28): a
    /// button's own word says that the screen is there, a place says nothing.
    const fn waits(&self) -> bool {
        matches!(self, Self::Position(_))
    }

    const fn by(&self) -> UnknownScreenGesture {
        match self {
            Self::CloseWord(_) => UnknownScreenGesture::CloseWord,
            Self::Position(_) => UnknownScreenGesture::Position,
        }
    }

    /// The declaration's own name of it.
    fn label(&self) -> &str {
        match self {
            Self::CloseWord(button) => &button.word,
            Self::Position(position) => &position.id,
        }
    }

    fn place(&self) -> ScreenPlace {
        let rect = |x: i32, y: i32, width: i32, height: i32| {
            Rect::new(
                i64::from(x),
                i64::from(y),
                i64::from(width),
                i64::from(height),
            )
        };
        match self {
            Self::CloseWord(UnknownScreenButton { rect: seen, .. }) => {
                ScreenPlace::Seen(rect(seen.x, seen.y, seen.width, seen.height))
            }
            Self::Position(declared) => ScreenPlace::Declared(
                rect(declared.x, declared.y, declared.width, declared.height),
                declared.display_anchor.map(Anchor::from),
            ),
        }
    }
}

/// What came after a screen that was pressed or changed.
enum Next {
    /// The handling's answer.
    Done(SharedInterruptVerdict),
    /// A screen that is still again.
    Screen(Box<Shown>),
}

/// What one read of the instance's device says is in front (the coordinator's rulings of 12-25 on
/// the unknown screen, item 5).
enum Front {
    /// The instance's application.
    Assigned,
    /// Another application, or the instance's is not running or not in front.
    Other,
    /// The device did not say, with the read's outcome.
    Unread(Outcome),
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
    /// device: `ForegroundView`'s, or for an iOS handset the one its coordinate input makes, for the
    /// frame `frame`, with nothing recorded or invalidated. It is no gate: a query that fails says
    /// nothing. A child of it left unconfirmed is settled as every adb check of an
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
        let observed =
            if resolved.handset_system() == Some(actingcommand_contract::DeviceSystem::Ios) {
                let Some(frame) = frame else {
                    return Ok(Front::Unread(unread()));
                };
                self.execution()?
                    .observe_ios_front(instance_alias, frame.width, frame.height)
                    .map(|front| match front {
                        IosFront::InFront(_) => Front::Assigned,
                        // The application is there; the frame is of its other orientation.
                        IosFront::NotInFront(IosFrontMismatch::IosOrientationDiffers)
                        | IosFront::PressUnsettled => Front::Unread(unread()),
                        IosFront::NotInFront(_) => Front::Other,
                        IosFront::Unknown(unknown) => {
                            Front::Unread(unread().ios_front_problem(unknown.problem))
                        }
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
    /// the frames, a screen without a page does not stand yet (item 28).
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
            run.stands_from(started);
            return Ok(SharedInterruptVerdict::NotHandled);
        }
        let Some(since) = since else {
            return Ok(SharedInterruptVerdict::NotHandled);
        };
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
            press_reserve: self.press_reserve()?,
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
                run.stands_from(started);
                return Ok(SharedInterruptVerdict::NotHandled);
            }
            Ok(None) => {
                let screen = Screen {
                    scene: frame.scene.clone(),
                    digest,
                    seen: started,
                };
                self.handle_screen(interrupts, run, &mut handling, screen, since)?
            }
            Err(refused) => {
                least = milliseconds(run.declared.settle_ms);
                self.leave_unjudged(run, &handling, &digest, &refused)?
            }
        };
        let spent = self.monotonic_now().saturating_duration_since(started);
        run.spent = run.spent.saturating_add(spent.max(least));
        run.watched = None;
        Ok(verdict)
    }

    /// The handling of `screen`, unchanged since `since`, on which no page is recognised.
    fn handle_screen(
        &mut self,
        interrupts: &RunInterrupts,
        run: &mut RunUnknownScreen,
        handling: &mut Handling<'_>,
        screen: Screen,
        since: Instant,
    ) -> Answer<SharedInterruptVerdict> {
        let declared = Arc::clone(&run.declared);
        let read_time = run.read_time(handling);
        let mut shown = Shown {
            screen,
            page: None,
            since,
        };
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
                match self.stand(interrupts, run, handling, &mut shown)? {
                    Step::Done(verdict) => return Ok(verdict),
                    Step::Changed => match self.after_change(interrupts, run, handling)? {
                        Next::Done(verdict) => return Ok(verdict),
                        Next::Screen(next) => {
                            shown = *next;
                            // What was read before the press is of the screen that went.
                            reads = None;
                            continue;
                        }
                    },
                    // It stood.
                    Step::Read | Step::Press(_) => {}
                }
            }
            if let Some(stop) = self.limit_reached(run, handling, read_time) {
                return self.leave_screen(run, handling, Some(&shown.screen.digest), stop, None);
            }
            let reading = handling
                .features
                .read_unknown_screen(&shown.screen.scene, &declared.text_target);
            self.diagnostic_guard(
                Some(declared.text_target.as_str()),
                Some(&reading.evaluation),
                ContainedTaskGuardEvaluation::UnknownScreen,
            )
            .map_err(ContainedTaskRunError::Boundary)?;
            let sight = reading.sight();
            let verdict = unknown_screen_verdict(&declared, &sight);
            let positions = declared.positions.iter().map(Gesture::Position);
            let gestures: Vec<Gesture<'_>> = match (verdict, &shown.page) {
                (UnknownScreenVerdict::Press(button), None) => {
                    std::iter::once(Gesture::CloseWord(button))
                        .chain(positions)
                        .collect()
                }
                (UnknownScreenVerdict::NoWord, None) => positions.collect(),
                // Ruling 12: a page the feature package knows is pressed by its word alone, and the
                // wait has it back without one.
                (UnknownScreenVerdict::Press(button), Some(_)) => vec![Gesture::CloseWord(button)],
                (UnknownScreenVerdict::NoWord, Some(page)) => {
                    return self.cleared(handling, page.clone());
                }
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
                    // What another application asks is no question of the game's.
                    if matches!(self.front()?, Front::Other) {
                        let stop = UnknownScreenStop::OtherApplication;
                        return self.leave_screen(
                            run,
                            handling,
                            Some(&shown.screen.digest),
                            stop,
                            None,
                        );
                    }
                    return Err(interrupt_failure(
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
                    ));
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
            handling.reads = handling.reads.saturating_add(1);
            let mut last = Read {
                number: handling.reads,
                frame: shown.screen.digest.clone(),
                texts,
                gestures,
                tried: 0,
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
                        last.tried = earlier.last.tried;
                    } else {
                        // A frame too little changed to tell, and another text on it: another
                        // screen, tried from its first gesture. The press before it, if it was read
                        // before that press, did change the screen.
                        if earlier.last.tried > 0 {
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
                run.keep_looks(&read);
            }

            let press = match self.next_step(interrupts, run, handling, &mut shown, &mut read)? {
                Step::Done(verdict) => return Ok(verdict),
                Step::Read => {
                    reads = Some(read);
                    continue;
                }
                Step::Changed => match self.after_change(interrupts, run, handling)? {
                    Next::Done(verdict) => return Ok(verdict),
                    Next::Screen(next) => {
                        shown = *next;
                        continue;
                    }
                },
                Step::Press(press) => press,
            };
            let input = match self.send_screen_tap(press.tap) {
                Ok(input) => input,
                Err(refused) if refused_by_gate(&refused) => {
                    let (stop, cause) = (
                        UnknownScreenStop::PressRefused,
                        Some(refused.error.outcome()),
                    );
                    let digest = Some(&shown.screen.digest);
                    return self.leave_screen(run, handling, digest, stop, cause);
                }
                Err(failure) => return Err(operation_failure(failure)),
            };
            run.presses = run.presses.saturating_add(1);
            handling.presses = handling.presses.saturating_add(1);
            let gesture = &read.last.gestures[press.index];
            self.record_press(run, handling, gesture, press.unread, input)?;
            self.wait_on_screen(milliseconds(declared.after_press_ms))?;
            match self.next_screen(interrupts, run, handling)? {
                Next::Done(verdict) => return Ok(verdict),
                Next::Screen(next) => {
                    let next = *next;
                    let another = run.changed(&shown.screen.digest, &next.screen.digest)?
                        || next.page != shown.page;
                    handling.last_press_changed = Some(another);
                    if another {
                        shown = next;
                    } else {
                        // The press did not break the time the screen stands, unless its next read
                        // says that it is another one.
                        reads = Some(Reads {
                            last: Read {
                                tried: press.index + 1,
                                ..read.last
                            },
                            before: None,
                            pressed: true,
                            again: false,
                            stands: Some(next.since),
                        });
                        shown = Shown {
                            since: shown.since,
                            ..next
                        };
                    }
                }
            }
        }
    }

    /// The screen changed, or shows a page: before any press the wait has it back; after one the next
    /// screen is this handling's.
    fn after_change(
        &mut self,
        interrupts: &RunInterrupts,
        run: &mut RunUnknownScreen,
        handling: &Handling<'_>,
    ) -> Answer<Next> {
        if handling.presses == 0 {
            return Ok(Next::Done(SharedInterruptVerdict::Handled));
        }
        self.next_screen(interrupts, run, handling)
    }

    /// Waits until the screen `shown`, not read since it came or was pressed, stood for the whole of
    /// `settle_ms`, looked at every [`LOOK_INTERVAL`]: [`Step::Read`], or what a look asks for before.
    /// A look that shows a change, or a page but the one it was found with, ends it; one that only
    /// starts the time anew ([`RunUnknownScreen::starts_anew`]) does not, and `max_ms` bounds how often
    /// one may.
    fn stand(
        &mut self,
        interrupts: &RunInterrupts,
        run: &mut RunUnknownScreen,
        handling: &Handling<'_>,
        shown: &mut Shown,
    ) -> Answer<Step> {
        let declared = Arc::clone(&run.declared);
        let read_time = run.read_time(handling);
        loop {
            let left = self.settle_left(run, shown.since);
            if left.is_zero() {
                return Ok(Step::Read);
            }
            if let Some(stop) = self.limit_reached(run, handling, left.saturating_add(read_time)) {
                return self
                    .leave_screen(run, handling, Some(&shown.screen.digest), stop, None)
                    .map(Step::Done);
            }
            self.wait_on_screen(left.min(LOOK_INTERVAL))?;
            let next = match self.look(handling, &declared)? {
                Look::Screen(next) => next,
                Look::NoPicture => return Ok(Step::Changed),
                Look::Unusable(refused) => {
                    return self.turned_away(run, handling, &refused).map(Step::Done);
                }
            };
            if run.changed(&shown.screen.digest, &next.digest)? {
                return Ok(Step::Changed);
            }
            match self.as_found(interrupts, run, handling, shown, &next)? {
                Found::Same => {}
                Found::Other => return Ok(Step::Changed),
                Found::Done(verdict) => return Ok(Step::Done(verdict)),
            }
            if run.starts_anew(&shown.screen.digest, &next.digest)? {
                shown.since = next.seen;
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
            Ok(Some(known)) => known.features_only && shown.page.as_ref() == Some(&known.page),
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
            let stop = if reads.last.tried > 0 {
                UnknownScreenStop::NoGestureLeft
            } else {
                UnknownScreenStop::PositionUnplaced
            };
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
        let unread = match self.front()? {
            Front::Assigned => None,
            Front::Unread(outcome) => Some(outcome),
            Front::Other => {
                let stop = UnknownScreenStop::OtherApplication;
                return self
                    .leave_screen(run, handling, Some(&shown.screen.digest), stop, None)
                    .map(Step::Done);
            }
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
        let Some(tap) = self.screen_tap(reads.last.gestures[index].place()) else {
            // The display's map changed with the last frame.
            reads.last.tried = index + 1;
            return Ok(Step::Read);
        };
        Ok(Step::Press(Press { index, tap, unread }))
    }

    /// The first gesture of `read` not tried yet that lies on this display.
    fn next_gesture(&self, read: &Read<'_>) -> Option<usize> {
        (read.tried..read.gestures.len())
            .find(|index| self.screen_tap(read.gestures[*index].place()).is_some())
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
    /// 40), as an unsteady one does (item 43); a page only the feature package knows is handed back as
    /// one that came, as [`Self::next_screen`] does.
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
            Look::NoPicture => return Ok(Told::Changed),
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
        run.keep_looks(reads);
        run.unsteady.push(now.digest.clone());
        let stop = UnknownScreenStop::ScreenMoving;
        self.leave_for_now(run, handling, &now.digest, stop, None)
            .map(Told::Done)
    }

    /// The next screen that is still, looked for every [`LOOK_INTERVAL`] after a press or a change;
    /// or the handling's answer: a page came, which ends it, or a limit did. A page only the feature
    /// package knows that goes on moving is handed back as one: nothing is pressed on a screen that
    /// moves.
    fn next_screen(
        &mut self,
        interrupts: &RunInterrupts,
        run: &mut RunUnknownScreen,
        handling: &Handling<'_>,
    ) -> Answer<Next> {
        let declared = Arc::clone(&run.declared);
        let mut earlier: Option<Shown> = None;
        loop {
            if let Some(stop) = self.time_limit(run, handling, LOOK_INTERVAL) {
                let digest = earlier.as_ref().map(|earlier| &earlier.screen.digest);
                return self
                    .leave_screen(run, handling, digest, stop, None)
                    .map(Next::Done);
            }
            match self.look(handling, &declared)? {
                Look::NoPicture => earlier = None,
                Look::Unusable(refused) => {
                    return self.turned_away(run, handling, &refused).map(Next::Done);
                }
                Look::Screen(screen) => {
                    let page = match handling.page_on(interrupts, &screen.scene) {
                        Ok(Some(known)) if !known.features_only => {
                            return self.cleared(handling, known.page).map(Next::Done);
                        }
                        Ok(known) => known.map(|known| known.page),
                        Err(refused) => {
                            return self
                                .leave_unjudged(run, handling, &screen.digest, &refused)
                                .map(Next::Done);
                        }
                    };
                    if let Some(earlier) = &earlier {
                        if !run.changed(&earlier.screen.digest, &screen.digest)? {
                            // It stands since the first look, unless a page came or went.
                            let since = if page == earlier.page {
                                earlier.since
                            } else {
                                screen.seen
                            };
                            return Ok(Next::Screen(Box::new(Shown {
                                screen,
                                page,
                                since,
                            })));
                        }
                        if page.is_some() && page == earlier.page {
                            return self
                                .cleared(handling, page.unwrap_or_default())
                                .map(Next::Done);
                        }
                    }
                    earlier = Some(Shown {
                        since: screen.seen,
                        screen,
                        page,
                    });
                }
            }
            self.wait_on_screen(LOOK_INTERVAL)?;
        }
    }

    /// The time a press keeps on the run's device beside `after_press_ms` (item 30).
    fn press_reserve(&self) -> Answer<Duration> {
        let resolved = self
            .host
            .resolve_instance(self.instance_alias)
            .map_err(operation_failure)?;
        let reserve = if resolved.handset_system() == Some(DeviceSystem::Ios) {
            UNKNOWN_SCREEN_PRESS_RESERVE_MS
        } else {
            UNKNOWN_SCREEN_LOOKS_RESERVE_MS
        };
        Ok(milliseconds(reserve))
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
            Front::Unread(unread) => (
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
                return Ok(Look::NoPicture);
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
    /// ends all its handling.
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

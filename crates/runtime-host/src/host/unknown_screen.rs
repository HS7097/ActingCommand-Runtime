// SPDX-License-Identifier: AGPL-3.0-only

//! The owner's direction of 12-25 and the coordinator's rulings of 12-25 on the unknown screen
//! (since 0.12.185; `contracts/contained-page-observation.md`, "A screen no page is recognised
//! on"): what a run on its way to the home page does by itself on such a screen, by its game
//! root's `unknown_screen` ([`StandardPackUnknownScreen`]). A root without the member hands nothing
//! here, and its runs are what they were.
//!
//! - **Where.** The kernel offers each frame that did not give the running package what it awaited
//!   to the shared interrupt pages (`host/standard_pack.rs`); one on which none of them matches
//!   comes here. `Handled` pauses the wait for the time this took and has it look again;
//!   `NotHandled` lets it go on, and end, as without the declaration.
//! - **When.** The package is on its way to the home page
//!   ([`RuntimeContainedTask::on_the_way_home`]), the frame is no transition frame of the wait, no
//!   page of the package and none of the feature package is on it, and the screen stayed unchanged
//!   for `settle_ms`, which this waits out itself: a step's own limit may be shorter. A screen that
//!   changes, or shows a page, goes back to the wait with nothing done.
//! - **What.** The whole screen is read once. One button with a close word is pressed; one with a
//!   choice word, or a second button, ends the run with nothing of it pressed; a text that could not
//!   be read whole leaves the screen as it is; without any declared word the declared positions are
//!   tried in their order. The declaration's icons, its back key and a moving screen are not used in
//!   this revision.
//! - **Each press** follows a frame that shows the same screen and one read of what is in front
//!   (another application: the screen is left), and is the run's own input: its stop, its deadline,
//!   its instance's fence, its key and its display map hold for it.
//! - **Afterwards** the screen is waited for until it is still again. A page: the wait goes on. The
//!   same screen: the next thing to try. Another screen: read anew. A page only the feature package
//!   knows is pressed by its one close word alone, never at a position, and handed back without one.
//! - **The end.** Nothing left to try, or a limit: the screen is left and not tried again in this
//!   run. Every press and every end is a `navigation_warning` of the run; the texts of the screen
//!   go to its diagnostics alone.

use super::contained_task::{RuntimeContainedTask, ScreenMoment, ScreenPlace, saw_no_picture};
use super::navigation::operation_failure;
use super::standard_pack::{RunInterrupts, interrupt_failure};
use super::*;
use crate::codes::{UnknownScreenCode, UnknownScreenGesture, UnknownScreenStop};
use actingcommand_contract::outcome::CauseRelation;
use actingcommand_contract::{
    StandardPackUnknownScreen, TaskTimingBudgetOrigin, UnknownScreenPosition,
};
use actingcommand_device::{DeviceResourceQuiescence, IosFront, IosFrontMismatch};
use actingcommand_display_adapter::{Anchor, Rect};
use actingcommand_execution_kernel::{
    ColorDigest, ContainedTaskError, ContainedTaskGuardEvaluation, Scene, SharedInterruptFrame,
    SharedInterruptVerdict, UnknownScreenButton, UnknownScreenUnread, UnknownScreenVerdict,
    canonical_page_anchor, unknown_screen_verdict, whole_screen_digest, whole_screen_moved,
};

/// How often a screen is looked at while it is waited for.
const LOOK_INTERVAL: Duration = Duration::from_secs(1);

/// The looks a press takes beside the wait after it: the one before it, and the two that tell
/// whether the screen is still again.
const LOOKS_OF_A_PRESS: Duration = Duration::from_secs(3);

type Answer<T> = Result<T, ContainedTaskRunError<RequestFailure>>;

/// A run's `unknown_screen`, fixed at its preparation, and what the run did by it.
pub(super) struct RunUnknownScreen {
    declared: Arc<StandardPackUnknownScreen>,
    /// The packages of the run's server the bundle registers as `startup` or `return_home`.
    way_home_packages: BTreeSet<String>,
    /// The frame offered last, while the run was on its way to the home page.
    watched: Option<Watched>,
    /// The screens the run left, each tried once in a run.
    tried: Vec<ColorDigest>,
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
            tried: Vec::new(),
            presses: 0,
            spent: Duration::ZERO,
            over: false,
        }
    }

    /// Whether the run left the screen of `digest` before.
    fn left_before(&self, digest: &ColorDigest) -> Answer<bool> {
        for tried in &self.tried {
            if !moved(tried, digest)? {
                return Ok(true);
            }
        }
        Ok(false)
    }

    /// The time of a press on a screen already read, with the looks around it.
    fn press_time(&self) -> Duration {
        milliseconds(self.declared.after_press_ms) + LOOKS_OF_A_PRESS
    }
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
}

impl Screen {
    fn of(scene: Scene) -> Answer<Self> {
        let digest = whole_screen_digest(&scene).map_err(ContainedTaskRunError::Task)?;
        Ok(Self { scene, digest })
    }

    fn changed_from(&self, earlier: &Self) -> Answer<bool> {
        moved(&earlier.digest, &self.digest)
    }
}

/// One handling: from the frame that starts it to its answer.
struct Handling<'a> {
    /// The package whose wait saw the frame.
    package: &'a PreparedContainedTask,
    features: Arc<PreparedContainedTask>,
    /// The package's own pages as ids of `pages.json`.
    own: BTreeSet<String>,
    started: Instant,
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
    /// A screen that is still again, and the page of it only the feature package knows, if any.
    Screen(Screen, Option<String>),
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

impl HostShared {
    /// Ruling 5: what is in front of the instance `instance_alias`, by one read-only query of its
    /// device (an iOS handset's asks for the frame `frame`), the reads the foreground gate and
    /// `ForegroundView` make, with nothing recorded or invalidated. It is no gate: a query that
    /// fails says nothing. A child of it left unconfirmed is settled as every adb check of an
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
    /// it.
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
        if let Some(watched) = &run.watched
            && moment.follows(watched.moment, observation)
            && !moved(&watched.digest, &digest)?
        {
            since = Some(watched.since);
        }
        run.watched = Some(Watched {
            digest: digest.clone(),
            since: since.unwrap_or(started),
            moment,
        });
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
            presses: 0,
            last_press_changed: None,
        };
        match handling.page_on(interrupts, frame.scene) {
            Ok(None) => {}
            Ok(Some(_)) => return Ok(SharedInterruptVerdict::NotHandled),
            Err(refused) => {
                return self.leave_screen(
                    run,
                    &handling,
                    Some(&digest),
                    UnknownScreenStop::PagesUnjudged,
                    Some(refused.outcome()),
                );
            }
        }
        let screen = Screen {
            scene: frame.scene.clone(),
            digest,
        };
        let verdict = self.handle_screen(interrupts, run, &mut handling, screen, since)?;
        let spent = self.monotonic_now().saturating_duration_since(started);
        run.spent = run.spent.saturating_add(spent);
        run.watched = None;
        Ok(verdict)
    }

    /// The handling of `screen`, unchanged since `since`, on which no page is recognised.
    fn handle_screen(
        &mut self,
        interrupts: &RunInterrupts,
        run: &mut RunUnknownScreen,
        handling: &mut Handling<'_>,
        mut screen: Screen,
        since: Instant,
    ) -> Answer<SharedInterruptVerdict> {
        let declared = Arc::clone(&run.declared);
        let press_time = run.press_time();
        // The read of the whole screen lasts at most its target's own limit.
        let read_time = Duration::from_millis(
            handling
                .features
                .text_target_timeout_ms(&declared.text_target)
                .unwrap_or(0),
        )
        .saturating_add(press_time);

        // The screen stays unchanged for the whole of `settle_ms` before anything is done.
        let settle = milliseconds(declared.settle_ms);
        loop {
            let still = self.monotonic_now().saturating_duration_since(since);
            let left = settle.saturating_sub(still);
            if left.is_zero() {
                break;
            }
            if let Some(stop) = self.limit_reached(run, handling, left.saturating_add(read_time)) {
                return self.leave_screen(run, handling, Some(&screen.digest), stop, None);
            }
            self.wait_on_screen(left.min(LOOK_INTERVAL))?;
            let Some(next) = self.look(handling, &declared)? else {
                return Ok(SharedInterruptVerdict::Handled);
            };
            if next.changed_from(&screen)? {
                return Ok(SharedInterruptVerdict::Handled);
            }
            match handling.page_on(interrupts, &next.scene) {
                Ok(None) => screen = next,
                Ok(Some(_)) => return Ok(SharedInterruptVerdict::Handled),
                Err(refused) => {
                    return self.leave_screen(
                        run,
                        handling,
                        Some(&next.digest),
                        UnknownScreenStop::PagesUnjudged,
                        Some(refused.outcome()),
                    );
                }
            }
        }

        // The page on the screen that only the feature package knows, after a press.
        let mut listed: Option<String> = None;
        'screen: loop {
            if let Some(stop) = self.limit_reached(run, handling, read_time) {
                return self.hand_back(run, handling, listed, &screen, stop);
            }
            let reading = handling
                .features
                .read_unknown_screen(&screen.scene, &declared.text_target);
            self.diagnostic_guard(
                Some(declared.text_target.as_str()),
                Some(&reading.evaluation),
                ContainedTaskGuardEvaluation::UnknownScreen,
            )
            .map_err(ContainedTaskRunError::Boundary)?;
            let verdict = unknown_screen_verdict(&declared, &reading.sight());
            let positions = declared.positions.iter().map(Gesture::Position);
            let gestures: Vec<Gesture<'_>> = match (verdict, &listed) {
                (UnknownScreenVerdict::Press(button), None) => {
                    std::iter::once(Gesture::CloseWord(button))
                        .chain(positions)
                        .collect()
                }
                (UnknownScreenVerdict::NoWord, None) => positions.collect(),
                // Ruling 12: a page the feature package knows is pressed by its word alone.
                (UnknownScreenVerdict::Press(button), Some(_)) => vec![Gesture::CloseWord(button)],
                (_, Some(_)) => Vec::new(),
                (
                    UnknownScreenVerdict::Choice {
                        close_words,
                        choice_words,
                    },
                    None,
                ) => {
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
                (UnknownScreenVerdict::Unread(why), None) => {
                    let stop = match why {
                        UnknownScreenUnread::Failed | UnknownScreenUnread::Incomplete => {
                            UnknownScreenStop::TextUnread
                        }
                        UnknownScreenUnread::Uncertain => UnknownScreenStop::WordUncertain,
                    };
                    return self.leave_screen(
                        run,
                        handling,
                        Some(&screen.digest),
                        stop,
                        reading.cause(),
                    );
                }
                (UnknownScreenVerdict::Recognised, None) => {
                    return Ok(SharedInterruptVerdict::Handled);
                }
            };

            let mut placed = false;
            for gesture in &gestures {
                if self.screen_tap(gesture.place()).is_none() {
                    continue;
                }
                placed = true;
                if let Some(stop) = self.limit_reached(run, handling, press_time) {
                    return self.hand_back(run, handling, listed, &screen, stop);
                }
                // The frame the press is decided on shows the screen that was judged.
                let same = match self.look(handling, &declared)? {
                    Some(now) if !now.changed_from(&screen)? => Some(now),
                    _ => None,
                };
                let Some(now) = same else {
                    if handling.presses == 0 {
                        return Ok(SharedInterruptVerdict::Handled);
                    }
                    match self.next_screen(interrupts, run, handling)? {
                        Next::Done(verdict) => return Ok(verdict),
                        Next::Screen(next, page) => {
                            screen = next;
                            listed = page;
                            continue 'screen;
                        }
                    }
                };
                screen = now;
                let unread = match self
                    .host
                    .front_application(
                        self.request,
                        self.instance_alias,
                        self.last_frame_reference(),
                    )
                    .map_err(operation_failure)?
                {
                    Front::Assigned => None,
                    Front::Unread(outcome) => Some(outcome),
                    Front::Other => {
                        return self.leave_screen(
                            run,
                            handling,
                            Some(&screen.digest),
                            UnknownScreenStop::OtherApplication,
                            None,
                        );
                    }
                };
                let Some(tap) = self.screen_tap(gesture.place()) else {
                    continue;
                };
                let input = self.send_screen_tap(tap).map_err(operation_failure)?;
                run.presses = run.presses.saturating_add(1);
                handling.presses = handling.presses.saturating_add(1);
                self.record_press(run, handling, gesture, unread, input)?;
                self.wait_on_screen(milliseconds(declared.after_press_ms))?;
                match self.next_screen(interrupts, run, handling)? {
                    Next::Done(verdict) => return Ok(verdict),
                    Next::Screen(next, page) => {
                        let changed = next.changed_from(&screen)?;
                        handling.last_press_changed = Some(changed);
                        let another = changed || page != listed;
                        screen = next;
                        listed = page;
                        if another {
                            continue 'screen;
                        }
                    }
                }
            }
            let stop = if placed || listed.is_some() {
                UnknownScreenStop::NoGestureLeft
            } else {
                UnknownScreenStop::PositionUnplaced
            };
            return self.hand_back(run, handling, listed, &screen, stop);
        }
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
        let mut earlier: Option<(Screen, Option<String>)> = None;
        loop {
            if let Some(stop) = self.time_limit(run, handling, LOOK_INTERVAL) {
                return match earlier {
                    Some((screen, page)) => self.hand_back(run, handling, page, &screen, stop),
                    None => self.leave_screen(run, handling, None, stop, None),
                }
                .map(Next::Done);
            }
            match self.look(handling, &declared)? {
                None => earlier = None,
                Some(screen) => {
                    let page = match handling.page_on(interrupts, &screen.scene) {
                        Ok(Some(known)) if !known.features_only => {
                            return self.cleared(handling, known.page).map(Next::Done);
                        }
                        Ok(known) => known.map(|known| known.page),
                        Err(refused) => {
                            return self
                                .leave_screen(
                                    run,
                                    handling,
                                    Some(&screen.digest),
                                    UnknownScreenStop::PagesUnjudged,
                                    Some(refused.outcome()),
                                )
                                .map(Next::Done);
                        }
                    };
                    if let Some((earlier, earlier_page)) = &earlier {
                        if !screen.changed_from(earlier)? {
                            return Ok(Next::Screen(screen, page));
                        }
                        if page.is_some() && page == *earlier_page {
                            return self
                                .cleared(handling, page.unwrap_or_default())
                                .map(Next::Done);
                        }
                    }
                    earlier = Some((screen, page));
                }
            }
            self.wait_on_screen(LOOK_INTERVAL)?;
        }
    }

    /// One look at the screen, a frame of the run as its waits take theirs; none where the capture
    /// saw no picture (an all-black one its backend refused as no frame), as a screen between two
    /// others shows.
    fn look(
        &mut self,
        handling: &Handling<'_>,
        declared: &StandardPackUnknownScreen,
    ) -> Answer<Option<Screen>> {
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
                return Ok(None);
            }
            Err(error) => return Err(error),
        };
        // An entry check's last frame is the navigation's first locate's (M-373 §5.2 item 1), and
        // this one is later than the frame the check offered.
        if self.retain_entry_scene {
            self.entry_scene = Some(scene.clone());
        }
        Screen::of(scene).map(Some)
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

    /// The end of a handling that has nothing more to do on `screen`: handed back as the page
    /// `listed` only the feature package knows, where it shows one, else left for `stop`.
    fn hand_back(
        &self,
        run: &mut RunUnknownScreen,
        handling: &Handling<'_>,
        listed: Option<String>,
        screen: &Screen,
        stop: UnknownScreenStop,
    ) -> Answer<SharedInterruptVerdict> {
        match listed {
            Some(page) => self.cleared(handling, page),
            None => self.leave_screen(run, handling, Some(&screen.digest), stop, None),
        }
    }

    /// The run leaves the screen of `digest` as it is, for `stop` and with the failure behind it
    /// (`cause`), and does not try it again; a limit of the declaration ends all its handling.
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

// SPDX-License-Identifier: AGPL-3.0-only

//! The console's live view, the Lab's probe (since 0.12.183; the coordinator's rulings of 12-20 on
//! the probe, items 10 to 12; `contracts/lab-two-entries.md` §9.3, "A live view probe";
//! `contracts/live-view.md`, `contracts/live-view-surface.md`). The debugging row
//! `live-view probe <instance> [--seconds <n>] [--max-fps <n>] [--edge <edge>]`
//! (`ac_live_view_probe`), which the CLI module serves itself (`core_ops`), opens one view of the
//! device of an application, maps the view's surface read-only, reads it for some seconds, closes
//! the view and answers numbers and words only: whether the device's live view has frames, how
//! many a second, of what size, in which states. A coordinator or an agent checks a device's live
//! view with it where no console runs.
//!
//! - **What it sends**, on one connection: one `Status` read that resolves the instance, one
//!   `OpenLiveView` (the rate and the edge asked, the request's own default for each not asked,
//!   the default lease), one `RenewLiveView` each third of that lease, and at the end one
//!   `LiveViewStatus` of the view and one `CloseLiveView`. Since 0.12.194 the Runtime records that
//!   the view opened and that it ended, as of any view, and nothing of the other requests; the
//!   row's own record is its line, as every Lab row's.
//! - **What it reads**: the surface's header and the latest frame's members
//!   (`SurfaceReader::read_latest_meta`), each under its seqlock, as the reader of the surface
//!   crate reads them; a read the writer was in is counted (`torn_reads`), never used. Not a byte
//!   of a picture is copied: nothing here stores, encodes, prints or answers an image, and nothing
//!   writes a file.
//! - **The pace** ([`ProbeClock`]): between two reads it pauses a quarter of a frame's interval at
//!   the cap the header shows, at most [`MAX_BEAT_MS`] (a fifth of the heartbeat's 250 ms, also
//!   while the cap is 0), so it never keeps a core busy; it is a tool, not a gate. Its clock is the
//!   caller's: the row's reads the monotonic clock and sleeps ([`MonotonicClock`]), a test gives
//!   its own.
//! - **Failures**: an open the Runtime refuses fails the row with the Runtime's code, nothing
//!   mapped and nothing closed. Every failure after the open (the surface, a renewal, the status
//!   read) fails the row with its own outcome, the view closed first: the line carries `view_id`
//!   and `closed` (the close's counts) or `close_failed` (its outcome). A surface that cannot be
//!   mapped or read is `lab_live_view_surface_unreadable` with the step and the system's code
//!   (item 12). A view the header shows `ended` is answered as it is, its end word in `end`, and
//!   neither renewed nor closed.
//! - **A device window** (`--window`, since 0.12.205; `contracts/live-view.md`, "Read-only video
//!   windows"): the same read of the view a console's separate window opens, its `OpenLiveView` with
//!   `window_for` the application's id, on a connection of its own. It asks the device for a video
//!   stream and waits in `paused` until the first picture. Only asked of a Runtime whose install
//!   root's manifest declares `runtime-client` [`WINDOW_REVISION`] or later ([`window_served`]).
//!   Without `--window` every request and the answer are what they were.
//!
//! The row beside it, `live-view control`, takes control of such a window and taps once ([`control`]).

pub mod control;

use crate::cli_line::{self, Exit};
use crate::codes::{ActingctlCode, LiveViewProbeStep};
use crate::instance_selector::{self, SelectorMiss};
use crate::runtime_facts;
use actingcommand_contract::codes::ContractLocation;
use actingcommand_contract::outcome::{Detail, Outcome};
use actingcommand_contract::{
    DEFAULT_LIVE_VIEW_TTL_MS, FrameId, InstanceId, LiveViewEdge, LiveViewEnd, LiveViewFpsCapReason,
    LiveViewOpened, LiveViewPause, LiveViewRequest, LiveViewSource, LiveViewState,
    LiveViewStatusEntry,
};
use actingcommand_runtime_client::{ClientCode, RuntimeClient, RuntimeClientError};
use serde::Serialize;
use serde_json::{Map, Value, json};
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::time::{Duration, Instant};
use surface::Surface;

/// The row.
pub const ROW: &str = "live-view probe";
/// The `runtime-client` revision from which a Runtime opens a device window (`window_for`).
pub const WINDOW_REVISION: u64 = 47;
/// `seconds`: the fewest, the most and the default (the coordinator's rulings of 12-20 on the
/// probe, item 11).
pub const MIN_SECONDS: u64 = 1;
pub const MAX_SECONDS: u64 = 30;
pub const DEFAULT_SECONDS: u64 = 5;
/// `edge`'s word for the device's own size; any other value is a scaled view's longest edge.
pub const ORIGINAL_EDGE: &str = "original";
/// The reads in a frame's interval at the cap.
const READS_PER_FRAME: u64 = 4;
/// The longest pause between two reads, in milliseconds: a fifth of the heartbeat's 250 ms
/// (`contracts/live-view.md`, "Lease and heartbeat"), so a still picture's heartbeat is seen to
/// move, and a cap of 0 frames a second is read at this pace.
pub const MAX_BEAT_MS: u64 = 50;
/// How often the probe renews its view: a third of the lease it asks for, as the console does.
pub const RENEW_EVERY_MS: u64 = DEFAULT_LIVE_VIEW_TTL_MS / 3;
const MS_PER_SECOND: u64 = 1_000;

/// What the row was asked: the seconds it reads, and the rate and the edge of its view (`None`: the
/// request's own default); `window`: a device window instead of an ordinary preview.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Asked {
    pub seconds: u64,
    pub max_fps: Option<u32>,
    pub edge: Option<LiveViewEdge>,
    pub window: bool,
}

impl Asked {
    /// The request `OpenLiveView` carries for the application `instance`: the rate and the edge
    /// asked, the request's own default for each not asked, and the default lease, which the probe
    /// renews each third of the way; for a window, `instance` too.
    pub fn request(self, instance: InstanceId) -> LiveViewRequest {
        let default = LiveViewRequest::default();
        LiveViewRequest {
            edge: self.edge.unwrap_or(default.edge),
            max_fps: self.max_fps.unwrap_or(default.max_fps),
            ttl_ms: DEFAULT_LIVE_VIEW_TTL_MS,
            window_for: self.window.then_some(instance),
            ios_window: false,
        }
    }
}

/// Whether the Runtime of the install root `root` opens a device window ([`served_from`],
/// [`WINDOW_REVISION`]).
pub fn window_served(root: Option<&Path>) -> Result<(), Failure> {
    served_from(
        root,
        WINDOW_REVISION,
        ContractLocation::LiveViewOpen,
        "the install root's Runtime does not declare runtime-client 47 or later, which opens a \
         device window: update the Runtime, or probe an ordinary preview without --window",
    )
}

/// Whether the `runtime\BUILD-MANIFEST.json` of the install root `root` declares `runtime-client`
/// `revision` or later (`runtime_facts::runtime_client_max`; the Runtime itself carries no revision
/// a client could read, and an earlier one ends the connection at the request). Any other root is
/// refused before anything is sent, as `task_lift::lift_served` refuses it:
/// `runtime_operation_unsupported` with the operation `asked`, caused by `install_root_unresolved`
/// without a root and by `install_build_manifest_unreadable` when the manifest cannot be read.
fn served_from(
    root: Option<&Path>,
    revision: u64,
    asked: ContractLocation,
    text: &str,
) -> Result<(), Failure> {
    let unsupported =
        || Outcome::new(ClientCode::RuntimeOperationUnsupported).operation(asked.location());
    let refused = |outcome: Outcome| Failure {
        outcome,
        text: Some(text.to_owned()),
        answer: None,
    };
    let Some(root) = root else {
        return Err(refused(
            unsupported().caused_by(Outcome::new(ActingctlCode::InstallRootUnresolved)),
        ));
    };
    match runtime_facts::runtime_client_max(root) {
        Ok(Some(max)) if max >= revision => Ok(()),
        Ok(_) => Err(refused(unsupported())),
        Err(cause) => Err(refused(
            unsupported().caused_by(
                Outcome::new(ActingctlCode::InstallBuildManifestUnreadable)
                    .path(runtime_facts::manifest_of(root))
                    .caused_by(cause),
            ),
        )),
    }
}

/// The probe's clock: how long it has read, and its pause between two reads.
pub trait ProbeClock {
    /// Milliseconds since a moment before the first read; never less than before.
    fn now_ms(&self) -> u64;
    /// Waits `ms` milliseconds before the next read.
    fn pause(&self, ms: u64);
}

/// The row's clock: the monotonic clock from its making, and a sleep between two reads.
#[derive(Debug)]
pub struct MonotonicClock {
    started: Instant,
}

impl Default for MonotonicClock {
    fn default() -> Self {
        Self {
            started: Instant::now(),
        }
    }
}

impl ProbeClock for MonotonicClock {
    fn now_ms(&self) -> u64 {
        u64::try_from(self.started.elapsed().as_millis()).unwrap_or(u64::MAX)
    }

    fn pause(&self, ms: u64) {
        std::thread::sleep(Duration::from_millis(ms));
    }
}

/// Why the row answered no success: its line's outcome, the developer text, and the members beside
/// the outcome once a view was opened (`instance`, `view_id`, and `closed` or `close_failed`; a
/// close that failed after a whole read carries the whole answer).
#[derive(Debug)]
pub struct Failure {
    pub outcome: Outcome,
    pub text: Option<String>,
    pub answer: Option<Map<String, Value>>,
}

impl Failure {
    /// The failure as the row's line: non-zero, with its members beside the outcome.
    pub fn into_exit(self) -> Exit {
        cli_line::finish(self.answer, &self.outcome, true, self.text.as_deref())
    }

    fn runtime(error: &RuntimeClientError) -> Self {
        Self {
            outcome: error.outcome(),
            text: Some(error.to_string()),
            answer: None,
        }
    }
}

/// `live-view probe` on `client`: the application `selector` names (an alias, an `instance_id` or
/// an ADB port), one view of its device opened as `asked` says, its surface read for
/// `asked.seconds` by `clock`, the view closed. The answer: `{instance, view_id, read_ms,
/// frames_seen, fps_milli, sizes, session_aliases, states, fps_cap, fps_cap_reason, source,
/// capture_backend, frames_delivered, frames_dropped, heartbeat_max_gap_ms, torn_reads,
/// surface_bytes, renewals, end?, view?}`: numbers and words, never a pixel; of a device window also
/// `window: true`. A window needs `client` to be a connection of its own: a receipt it loses ends
/// every further use of it.
pub fn probe(
    client: &RuntimeClient,
    selector: &str,
    asked: Asked,
    clock: &dyn ProbeClock,
) -> Result<Map<String, Value>, Failure> {
    let (alias, instance) = resolved(client, selector)?;
    let opened = client
        .open_live_view(&alias, asked.request(instance))
        .map_err(|error| Failure::runtime(&error))?;
    // The surface is given up (unmapped) once the read ends, before anything else is sent.
    let watched = Surface::open(&opened.surface.name)
        .map_err(|failed| unreadable(&alias, failed))
        .and_then(|surface| {
            let watch = Watch {
                client,
                alias: &alias,
                opened: &opened,
                surface: &surface,
            };
            watch.read(asked.seconds, clock)
        });
    let mut tally = match watched {
        Ok(tally) => tally,
        Err(mut failure) => {
            failure.answer = Some(closed_after(client, &alias, opened.view_id));
            return Err(failure);
        }
    };
    let answer_of = |tally: &Tally, view| answered(&alias, &opened, asked.window, tally, view);
    // A view that ended by itself is neither renewed nor closed: its end is the answer's.
    if tally.end.is_some() {
        return answer_of(&tally, None);
    }
    let view = match client.live_view_status(Some(opened.view_id)) {
        Ok(read) => read
            .views
            .into_iter()
            .find(|view| view.view_id == opened.view_id),
        Err(error) => {
            let mut failure = Failure::runtime(&error);
            failure.answer = Some(closed_after(client, &alias, opened.view_id));
            return Err(failure);
        }
    };
    match client.close_live_view(opened.view_id) {
        Ok(closed) => {
            tally.frames_delivered = closed.frames_delivered;
            tally.frames_dropped = closed.frames_dropped;
            answer_of(&tally, view)
        }
        Err(error) => {
            let answer = answer_of(&tally, view)?;
            Err(Failure {
                answer: Some(answer),
                ..Failure::runtime(&error)
            })
        }
    }
}

/// One view being read: the connection, the application named, the Runtime's answer to the open
/// and the surface mapped.
struct Watch<'a> {
    client: &'a RuntimeClient,
    alias: &'a str,
    opened: &'a LiveViewOpened,
    surface: &'a Surface,
}

impl Watch<'_> {
    /// Reads the header at each beat, and the latest frame's members whenever the header names a
    /// frame not read yet, for `seconds` by `clock`; renews the view each [`RENEW_EVERY_MS`]. Ends
    /// at once on a header that shows the view `ended`.
    fn read(&self, seconds: u64, clock: &dyn ProbeClock) -> Result<Tally, Failure> {
        let start = clock.now_ms();
        let deadline = start.saturating_add(seconds.saturating_mul(MS_PER_SECOND));
        let mut renew_at = start.saturating_add(RENEW_EVERY_MS);
        let mut tally = Tally::new(start, self.opened.fps_cap);
        loop {
            let now = clock.now_ms();
            match self
                .surface
                .header()
                .map_err(|failed| self.unreadable(failed))?
            {
                HeaderBeat::Torn => tally.torn_reads += 1,
                HeaderBeat::Read(seen) => {
                    tally.header(now, &seen);
                    if let Some(end) = seen.shown.end {
                        tally.end = Some(end);
                        tally.finish(now);
                        return Ok(tally);
                    }
                    if seen.latest_frame_seq.is_some()
                        && seen.latest_frame_seq != tally.last_frame_seq
                    {
                        match self
                            .surface
                            .latest()
                            .map_err(|failed| self.unreadable(failed))?
                        {
                            FrameBeat::Read(frame) => tally.frame(frame),
                            FrameBeat::NoFrameYet => {}
                            FrameBeat::Torn => tally.torn_reads += 1,
                        }
                    }
                }
            }
            if now >= deadline {
                tally.finish(now);
                return Ok(tally);
            }
            if now >= renew_at {
                self.client
                    .renew_live_view(self.opened.view_id)
                    .map_err(|error| Failure::runtime(&error))?;
                tally.renewals += 1;
                renew_at = now.saturating_add(RENEW_EVERY_MS);
            }
            clock.pause(beat_ms(tally.fps_cap));
        }
    }

    fn unreadable(&self, failed: Unreadable) -> Failure {
        unreadable(self.alias, failed)
    }
}

/// The pause between two reads at a cap of `fps_cap` frames a second: a quarter of a frame's
/// interval, from 1 to [`MAX_BEAT_MS`] milliseconds; [`MAX_BEAT_MS`] at a cap of 0.
pub fn beat_ms(fps_cap: u32) -> u64 {
    match u64::from(fps_cap) {
        0 => MAX_BEAT_MS,
        fps => (MS_PER_SECOND / (fps * READS_PER_FRAME)).clamp(1, MAX_BEAT_MS),
    }
}

/// A view's state as the header shows it, in the contract's words.
#[cfg_attr(not(windows), allow(dead_code))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Shown {
    state: LiveViewState,
    pause: Option<LiveViewPause>,
    end: Option<LiveViewEnd>,
}

/// One whole read of the header.
#[cfg_attr(not(windows), allow(dead_code))]
#[derive(Debug)]
struct HeaderSeen {
    shown: Shown,
    fps_cap: u32,
    heartbeat_unix_ms: u64,
    frames_delivered: u64,
    frames_dropped: u64,
    latest_frame_seq: Option<u64>,
}

/// One read of the header: whole, or not read this beat because the writer was changing it.
#[cfg_attr(not(windows), allow(dead_code))]
#[derive(Debug)]
enum HeaderBeat {
    Read(HeaderSeen),
    Torn,
}

/// The members of one frame the probe counts: its number, its picture's size and the device's,
/// and the application whose session took it. Its geometry's number and the capture's id tell the
/// frame a refresh answered ([`control`]), and where it lies on the screen where a tap on it would land
/// ([`control::video`]).
#[cfg_attr(not(windows), allow(dead_code))]
#[derive(Debug)]
struct FrameSeen {
    frame_id: Option<FrameId>,
    frame_seq: u64,
    geometry_seq: u64,
    width: u32,
    height: u32,
    device_width: u32,
    device_height: u32,
    /// `None` where the frame does not say it.
    placed: Option<Placed>,
    session_alias: Option<String>,
}

/// Where the picture a frame was made from, of its `device_width` and `device_height`, lies on the
/// device's screen, as the frame says it.
#[cfg_attr(not(windows), allow(dead_code))]
#[derive(Debug, Clone, Copy)]
struct Placed {
    /// The screen's width and height, the way it was turned then.
    screen: (u32, u32),
    /// The screen's column and row that picture's first ones show.
    from: (u32, u32),
}

/// One read of the latest frame's members: whole, none written yet, or not read this beat.
#[cfg_attr(not(windows), allow(dead_code))]
#[derive(Debug)]
enum FrameBeat {
    Read(FrameSeen),
    NoFrameYet,
    Torn,
}

/// Why the surface could not be mapped or read: the step, the system's code where a call refused,
/// and the surface crate's own words for the developer line.
#[derive(Debug)]
struct Unreadable {
    step: LiveViewProbeStep,
    os_error: Option<u32>,
    detail: String,
}

/// `lab_live_view_surface_unreadable` for the application `alias` (item 12 of the rulings on the
/// probe: which step, and the system's code).
fn unreadable(alias: &str, failed: Unreadable) -> Failure {
    let outcome = Outcome::new(ActingctlCode::LabLiveViewSurfaceUnreadable)
        .live_view_probe_step(failed.step)
        .alias(alias);
    let outcome = match failed.os_error {
        Some(os_error) => outcome.os_error(os_error),
        None => outcome,
    };
    Failure {
        outcome,
        text: Some(format!(
            "the view's surface could not be mapped or read in this process: {}",
            failed.detail
        )),
        answer: None,
    }
}

/// The alias and the id of the application `selector` names, after one `Status` read.
fn resolved(client: &RuntimeClient, selector: &str) -> Result<(String, InstanceId), Failure> {
    let status = client.status().map_err(|error| Failure::runtime(&error))?;
    instance_selector::select(status.instances(), selector)
        .map(|instance| (instance.instance_alias().to_owned(), instance.instance_id()))
        .map_err(|miss| missed(miss, selector))
}

/// An instance selector that names no instance, or more than one.
fn missed(miss: SelectorMiss, selector: &str) -> Failure {
    let text = match miss {
        SelectorMiss::Unknown => "the runtime status lists no instance with that alias",
        SelectorMiss::Ambiguous => {
            "more than one instance of the runtime status matches that selector"
        }
    };
    Failure {
        outcome: miss.outcome(selector),
        text: Some(text.to_owned()),
        answer: None,
    }
}

/// The view `view_id` of `alias` closed after a failure: the members beside the failure's outcome,
/// `instance`, `view_id` and `closed` (the close's counts) or `close_failed` (its outcome).
fn closed_after(client: &RuntimeClient, alias: &str, view_id: u64) -> Map<String, Value> {
    let mut members = Map::new();
    members.insert("instance".to_owned(), Value::from(alias));
    members.insert("view_id".to_owned(), Value::from(view_id));
    match client.close_live_view(view_id) {
        Ok(closed) => {
            members.insert(
                "closed".to_owned(),
                json!({
                    "frames_delivered": closed.frames_delivered,
                    "frames_dropped": closed.frames_dropped,
                }),
            );
        }
        Err(error) => {
            members.insert(
                "close_failed".to_owned(),
                cli_line::outcome_value(
                    &error.outcome(),
                    cli_line::detail().unwrap_or(Detail::Full),
                ),
            );
        }
    }
    members
}

/// What one probe counted, as it read.
#[derive(Debug)]
struct Tally {
    /// The probe's clock at its first read and at its last.
    first_ms: u64,
    last_ms: u64,
    /// The state shown last, and since when.
    shown: Option<(Shown, u64)>,
    /// The milliseconds of each state, in the order first shown.
    spans: Vec<(Shown, u64)>,
    /// The heartbeat read last, and since when it stood; the longest it stood.
    heartbeat: Option<(u64, u64)>,
    heartbeat_max_gap_ms: u64,
    /// The number of the frame read last.
    last_frame_seq: Option<u64>,
    frames_seen: u64,
    /// The frames of each picture and device size: width, height, device width, device height.
    sizes: BTreeMap<(u32, u32, u32, u32), u64>,
    session_aliases: BTreeSet<String>,
    torn_reads: u64,
    /// The header's counts as read last; the close's once it answers.
    frames_delivered: u64,
    frames_dropped: u64,
    /// The cap the header showed last, which paces the reads.
    fps_cap: u32,
    end: Option<LiveViewEnd>,
    renewals: u64,
}

impl Tally {
    fn new(now_ms: u64, fps_cap: u32) -> Self {
        Self {
            first_ms: now_ms,
            last_ms: now_ms,
            shown: None,
            spans: Vec::new(),
            heartbeat: None,
            heartbeat_max_gap_ms: 0,
            last_frame_seq: None,
            frames_seen: 0,
            sizes: BTreeMap::new(),
            session_aliases: BTreeSet::new(),
            torn_reads: 0,
            frames_delivered: 0,
            frames_dropped: 0,
            fps_cap,
            end: None,
            renewals: 0,
        }
    }

    /// A whole read of the header at `now_ms`.
    fn header(&mut self, now_ms: u64, seen: &HeaderSeen) {
        self.show(now_ms, seen.shown);
        self.heartbeat_at(now_ms, seen.heartbeat_unix_ms);
        self.frames_delivered = seen.frames_delivered;
        self.frames_dropped = seen.frames_dropped;
        self.fps_cap = seen.fps_cap;
    }

    /// The state `shown` at `now_ms`: the one shown before is counted up to now when it differs.
    fn show(&mut self, now_ms: u64, shown: Shown) {
        match self.shown {
            Some((before, _)) if before == shown => {}
            Some((before, since)) => {
                self.spend(before, now_ms.saturating_sub(since));
                self.shown = Some((shown, now_ms));
            }
            None => self.shown = Some((shown, now_ms)),
        }
    }

    /// `ms` more milliseconds of the state `shown`.
    fn spend(&mut self, shown: Shown, ms: u64) {
        match self.spans.iter_mut().find(|(spent, _)| *spent == shown) {
            Some((_, total)) => *total = total.saturating_add(ms),
            None => self.spans.push((shown, ms)),
        }
    }

    /// The heartbeat `heartbeat_unix_ms` read at `now_ms`: a value that moved ends the stretch the
    /// one before stood.
    fn heartbeat_at(&mut self, now_ms: u64, heartbeat_unix_ms: u64) {
        match self.heartbeat {
            Some((seen, _)) if seen == heartbeat_unix_ms => {}
            Some((_, since)) => {
                self.heartbeat_max_gap_ms =
                    self.heartbeat_max_gap_ms.max(now_ms.saturating_sub(since));
                self.heartbeat = Some((heartbeat_unix_ms, now_ms));
            }
            None => self.heartbeat = Some((heartbeat_unix_ms, now_ms)),
        }
    }

    /// A frame's members: counted once by its number.
    fn frame(&mut self, frame: FrameSeen) {
        if self.last_frame_seq == Some(frame.frame_seq) {
            return;
        }
        self.last_frame_seq = Some(frame.frame_seq);
        self.frames_seen += 1;
        *self
            .sizes
            .entry((
                frame.width,
                frame.height,
                frame.device_width,
                frame.device_height,
            ))
            .or_default() += 1;
        if let Some(alias) = frame.session_alias {
            self.session_aliases.insert(alias);
        }
    }

    /// The read's end at `now_ms`: the state shown and the heartbeat's stretch counted up to it.
    fn finish(&mut self, now_ms: u64) {
        self.last_ms = now_ms;
        if let Some((shown, since)) = self.shown.take() {
            self.spend(shown, now_ms.saturating_sub(since));
        }
        if let Some((_, since)) = self.heartbeat {
            self.heartbeat_max_gap_ms = self.heartbeat_max_gap_ms.max(now_ms.saturating_sub(since));
        }
    }

    fn read_ms(&self) -> u64 {
        self.last_ms.saturating_sub(self.first_ms)
    }

    /// The frames seen a second over the read, in thousandths; 0 for a read of no time.
    fn fps_milli(&self) -> u64 {
        let read_ms = u128::from(self.read_ms());
        if read_ms == 0 {
            return 0;
        }
        let milli =
            u128::from(self.frames_seen) * u128::from(MS_PER_SECOND * MS_PER_SECOND) / read_ms;
        u64::try_from(milli).unwrap_or(u64::MAX)
    }
}

/// The frames of one picture size and device size.
#[derive(Debug, Serialize)]
struct SizeSeen {
    width: u32,
    height: u32,
    device_width: u32,
    device_height: u32,
    frames: u64,
}

/// The milliseconds of one state, with its pause or end word.
#[derive(Debug, Serialize)]
struct StateSpan {
    state: LiveViewState,
    #[serde(skip_serializing_if = "Option::is_none")]
    pause: Option<LiveViewPause>,
    #[serde(skip_serializing_if = "Option::is_none")]
    end: Option<LiveViewEnd>,
    ms: u64,
}

/// The row's answer: numbers and words only. `fps_cap`, `fps_cap_reason`, `source` and
/// `capture_backend` are the open's; `frames_delivered` and `frames_dropped` the close's (the
/// header's as read last when the view ended by itself and was not closed); `view` the Runtime's
/// own read of the view before the close (`LiveViewStatus`); `end` only when the view ended during
/// the read. The open's capture backend is carried as the open gave it (`Backend`), its word
/// encoded by the contract's own type: this crate names no backend type.
#[derive(Debug, Serialize)]
struct Answer<Backend> {
    instance: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    window: Option<bool>,
    view_id: u64,
    read_ms: u64,
    frames_seen: u64,
    fps_milli: u64,
    sizes: Vec<SizeSeen>,
    session_aliases: Vec<String>,
    states: Vec<StateSpan>,
    fps_cap: u32,
    fps_cap_reason: LiveViewFpsCapReason,
    source: LiveViewSource,
    capture_backend: Backend,
    frames_delivered: u64,
    frames_dropped: u64,
    heartbeat_max_gap_ms: u64,
    torn_reads: u64,
    surface_bytes: u64,
    renewals: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    end: Option<LiveViewEnd>,
    #[serde(skip_serializing_if = "Option::is_none")]
    view: Option<LiveViewStatusEntry>,
}

/// The answer's members for `alias`'s view `opened`, as `tally` counted it, with the Runtime's own
/// read of it (`view`) when there is one; `window` whether the view is a device window, which the
/// answer then says.
fn answered(
    alias: &str,
    opened: &LiveViewOpened,
    window: bool,
    tally: &Tally,
    view: Option<LiveViewStatusEntry>,
) -> Result<Map<String, Value>, Failure> {
    let answer = Answer {
        instance: alias.to_owned(),
        window: window.then_some(true),
        view_id: opened.view_id,
        read_ms: tally.read_ms(),
        frames_seen: tally.frames_seen,
        fps_milli: tally.fps_milli(),
        sizes: tally
            .sizes
            .iter()
            .map(
                |(&(width, height, device_width, device_height), &frames)| SizeSeen {
                    width,
                    height,
                    device_width,
                    device_height,
                    frames,
                },
            )
            .collect(),
        session_aliases: tally.session_aliases.iter().cloned().collect(),
        states: tally
            .spans
            .iter()
            .map(|&(shown, ms)| StateSpan {
                state: shown.state,
                pause: shown.pause,
                end: shown.end,
                ms,
            })
            .collect(),
        fps_cap: opened.fps_cap,
        fps_cap_reason: opened.fps_cap_reason,
        source: opened.source,
        capture_backend: opened.capture_backend,
        frames_delivered: tally.frames_delivered,
        frames_dropped: tally.frames_dropped,
        heartbeat_max_gap_ms: tally.heartbeat_max_gap_ms,
        torn_reads: tally.torn_reads,
        surface_bytes: opened.surface.bytes,
        renewals: tally.renewals,
        end: tally.end,
        view,
    };
    encoded(&answer)
}

/// The members of a row's `answer`.
fn encoded(answer: &impl Serialize) -> Result<Map<String, Value>, Failure> {
    match serde_json::to_value(answer) {
        Ok(Value::Object(members)) => Ok(members),
        _ => Err(Failure {
            outcome: Outcome::new(ActingctlCode::ActingctlOutputFailed),
            text: Some("the probe's answer could not be encoded".to_owned()),
            answer: None,
        }),
    }
}

/// The surface of the view the probe opened, through `actingcommand-live-view-surface` (Windows
/// only): mapped read-only, its header and its latest frame's members read under their seqlocks.
#[cfg(windows)]
mod surface {
    use super::{FrameBeat, FrameSeen, HeaderBeat, HeaderSeen, Placed, Shown, Unreadable};
    use crate::codes::LiveViewProbeStep;
    use actingcommand_contract::{
        CaptureFrameTransform, LiveViewEnd, LiveViewPause, LiveViewState,
    };
    use actingcommand_live_view_surface::{
        EndWord, FrameMeta, HeaderRead, MetaRead, PauseWord, SurfaceError, SurfaceName,
        SurfaceReader, SystemCall, ViewState,
    };
    use std::fmt::Debug;

    /// The view's surface, mapped read-only.
    pub(super) struct Surface {
        reader: SurfaceReader,
    }

    impl Surface {
        /// The surface the Runtime named `name`, opened by its name and mapped read-only.
        pub(super) fn open(name: &str) -> Result<Self, Unreadable> {
            let name = SurfaceName::parse(name).map_err(opened)?;
            let reader = SurfaceReader::open(&name).map_err(opened)?;
            Ok(Self { reader })
        }

        /// One read of the header.
        pub(super) fn header(&self) -> Result<HeaderBeat, Unreadable> {
            match self.reader.read_header() {
                Ok(HeaderRead::Read(snapshot)) => Ok(HeaderBeat::Read(HeaderSeen {
                    shown: shown(snapshot.status.state),
                    fps_cap: snapshot.status.fps_cap,
                    heartbeat_unix_ms: snapshot.heartbeat_unix_ms,
                    frames_delivered: snapshot.frames_delivered,
                    frames_dropped: snapshot.frames_dropped,
                    latest_frame_seq: snapshot.latest_frame_seq,
                })),
                Ok(HeaderRead::NotRead) => Ok(HeaderBeat::Torn),
                Err(error) => Err(read_failed(LiveViewProbeStep::Header, error)),
            }
        }

        /// One read of the latest frame's members, never of its picture.
        pub(super) fn latest(&self) -> Result<FrameBeat, Unreadable> {
            match self.reader.read_latest_meta() {
                Ok(MetaRead::Frame(read)) => {
                    let read = *read;
                    Ok(FrameBeat::Read(FrameSeen {
                        frame_id: read.meta.frame_id,
                        frame_seq: read.frame_seq,
                        geometry_seq: read.geometry_seq,
                        width: read.meta.image.width(),
                        height: read.meta.image.height(),
                        device_width: read.meta.device.width(),
                        device_height: read.meta.device.height(),
                        placed: placed(&read.meta),
                        session_alias: read.meta.session_alias,
                    }))
                }
                Ok(MetaRead::NoFrameYet) => Ok(FrameBeat::NoFrameYet),
                Ok(MetaRead::NotRead(_)) => Ok(FrameBeat::Torn),
                Err(error) => Err(read_failed(LiveViewProbeStep::Frame, error)),
            }
        }
    }

    /// Where the frame of `meta` lies on the device's screen: it shows the whole of it, or the part it
    /// names, as a stream does that leaves some of the screen out. `None` where it says neither, or what
    /// is not true of a picture of its size; on such a frame the Runtime presses nothing either.
    fn placed(meta: &FrameMeta) -> Option<Placed> {
        let geometry = meta.geometry?;
        let size = (meta.device.width(), meta.device.height());
        let screen = (
            geometry.logical_display.width(),
            geometry.logical_display.height(),
        );
        let from = match geometry.transform? {
            CaptureFrameTransform::Identity if screen == size => (0, 0),
            CaptureFrameTransform::Crop(region) if (region.width, region.height) == size => {
                (region.x, region.y)
            }
            _ => return None,
        };
        Some(Placed { screen, from })
    }

    /// A read the surface crate refused at `step`.
    fn read_failed(step: LiveViewProbeStep, error: impl Debug) -> Unreadable {
        Unreadable {
            step,
            os_error: None,
            detail: format!("{error:?}"),
        }
    }

    /// The step of a failure of the name's parse or of the reader's open: the reader's three
    /// system calls word for word, with the system's code. The writer's own failures cannot reach a
    /// reader; one that did would be a defect of the crate (`writer_error`).
    fn opened(error: SurfaceError) -> Unreadable {
        let (step, os_error) = match error {
            SurfaceError::System {
                call: SystemCall::OpenFileMapping,
                os_error,
            } => (LiveViewProbeStep::OpenFileMapping, Some(os_error)),
            SurfaceError::System {
                call: SystemCall::MapViewOfFile,
                os_error,
            } => (LiveViewProbeStep::MapViewOfFile, Some(os_error)),
            SurfaceError::System {
                call: SystemCall::VirtualQuery,
                os_error,
            } => (LiveViewProbeStep::VirtualQuery, Some(os_error)),
            SurfaceError::NotSurfaceName => (LiveViewProbeStep::Name, None),
            SurfaceError::NotLiveView(_) => (LiveViewProbeStep::Layout, None),
            SurfaceError::System { os_error, .. } => {
                (LiveViewProbeStep::WriterError, Some(os_error))
            }
            SurfaceError::Size(_)
            | SurfaceError::RandomSource(_)
            | SurfaceError::NameTaken
            | SurfaceError::InitialStatusEnded => (LiveViewProbeStep::WriterError, None),
        };
        Unreadable {
            step,
            os_error,
            detail: format!("{error:?}"),
        }
    }

    /// A state of the surface in the contract's words.
    fn shown(state: ViewState) -> Shown {
        match state {
            ViewState::Live => Shown {
                state: LiveViewState::Live,
                pause: None,
                end: None,
            },
            ViewState::FollowingWork { .. } => Shown {
                state: LiveViewState::FollowingWork,
                pause: None,
                end: None,
            },
            ViewState::Paused { pause, .. } => Shown {
                state: LiveViewState::Paused,
                pause: Some(pause_word(pause)),
                end: None,
            },
            ViewState::Ended { end } => Shown {
                state: LiveViewState::Ended,
                pause: None,
                end: Some(end_word(end)),
            },
        }
    }

    const fn pause_word(pause: PauseWord) -> LiveViewPause {
        match pause {
            PauseWord::HostBusy => LiveViewPause::HostBusy,
            PauseWord::InstanceFenced => LiveViewPause::InstanceFenced,
            PauseWord::DeviceLent => LiveViewPause::DeviceLent,
            PauseWord::SessionClosed => LiveViewPause::SessionClosed,
            PauseWord::BackendNotStreaming => LiveViewPause::BackendNotStreaming,
            PauseWord::CaptureFailed => LiveViewPause::CaptureFailed,
        }
    }

    const fn end_word(end: EndWord) -> LiveViewEnd {
        match end {
            EndWord::Closed => LiveViewEnd::Closed,
            EndWord::Expired => LiveViewEnd::Expired,
            EndWord::ConnectionClosed => LiveViewEnd::ConnectionClosed,
            EndWord::InstanceRemoved => LiveViewEnd::InstanceRemoved,
            EndWord::RuntimeStopping => LiveViewEnd::RuntimeStopping,
            EndWord::StreamFailed => LiveViewEnd::StreamFailed,
            EndWord::GeometryOutgrew => LiveViewEnd::GeometryOutgrew,
            EndWord::InternalFailure => LiveViewEnd::InternalFailure,
        }
    }
}

/// The surface on a platform without one: none can be mapped.
#[cfg(not(windows))]
mod surface {
    use super::{FrameBeat, HeaderBeat, Unreadable};
    use crate::codes::LiveViewProbeStep;

    /// No surface exists here.
    pub(super) enum Surface {}

    impl Surface {
        pub(super) fn open(_name: &str) -> Result<Self, Unreadable> {
            Err(Unreadable {
                step: LiveViewProbeStep::Platform,
                os_error: None,
                detail: "the live view's surface exists on Windows only".to_owned(),
            })
        }

        pub(super) fn header(&self) -> Result<HeaderBeat, Unreadable> {
            match *self {}
        }

        pub(super) fn latest(&self) -> Result<FrameBeat, Unreadable> {
            match *self {}
        }
    }
}

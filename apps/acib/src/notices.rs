// SPDX-License-Identifier: AGPL-3.0-only

//! (ACIB-FRONT) `app-state-probe` (board #479), read-only: what the instruments server's
//! application state notifications give, to tell whether they could say which application is in
//! front (the design's way C). After the steps of `running` (`front.rs`, [`front::looked`]), on
//! the same connection to the instruments server, the channel of application notifications
//! (`com.apple.instruments.server.services.mobilenotifications`, as the library's
//! `NotificationsClient::new` opens it: idevice 0.1.68, `services/dvt/notifications.rs` 40-48)
//! and on it one request that turns the application state notifications on
//! (`setApplicationStateNotificationsEnabled:` with the archived `true`, no answer asked for, as the
//! library's `start_notifications` sends it, 51-59; the memory notifications the library turns on
//! beside it are not asked for). Then every notification is read as it comes, by the library's
//! own reader (`get_notification`, 72-143), until the wait ends; then the same request with
//! `false` turns them off.
//!
//! A notification names an application (`appName`), its executable (`execName`), its pid and a
//! description of its state (`state_description`), of every application on the phone. They stay
//! in memory: of each, the bundle's own application's ([`Wanted::matched`]) is kept with its time,
//! pid, state and the notification's own word, each text cut as a service's name is (`redact.rs`);
//! of every other only a count, and the count of distinct pids, leave this module ([`Tally`]). The
//! library traces a member of a notification it does not know at warning level (its text and its
//! value), which no subscriber shows (`main.rs`).
//!
//! (ACIB-FRONT2) `front` listens the same way ([`listen`], which the two share), on the connection
//! its list was read on, for at most [`STATE_WAIT`], and stops at the bundle's own application's
//! first notification ([`Heard`]); of it only its state, pid, time and how it was told leave this
//! module ([`stated`]), and of every other notification only the count.

use crate::answer::{
    AppState, AppStateProbe, CommandName, ErrorKind, Failure, Line, MatchedBy, Notices, OnOpen,
    Problem, Stage, StateReader, TargetNotice, whole_milliseconds,
};
use crate::args::Target;
use crate::bridge::{self, Context, Instruments};
use crate::front::{self, Listed, Looked, Seen, Stated};
use crate::matching::{self, Process};
use crate::redact;
use idevice::IdeviceError;
use idevice::services::dvt::message::AuxValue;
use idevice::services::dvt::notifications::{NotificationInfo, NotificationsClient};
use std::collections::BTreeSet;
use std::time::Duration;
use tokio::time::Instant;

/// The request that turns the application state notifications on and off (idevice 0.1.68,
/// `services/dvt/notifications.rs` 52 and 147).
const STATE_NOTIFICATIONS: &str = "setApplicationStateNotificationsEnabled:";
/// (ACIB-FRONT2) The most `front` waits for the application's own notification, from the request
/// that turns them on: on a phone, turning them on brought one notification of every process
/// within the first milliseconds (README, "Is it in front").
const STATE_WAIT: Duration = Duration::from_millis(500);
/// (ACIB-FRONT2) The state's text of the application in front, as a phone wrote it (README).
const RUNNING: &str = "Running";
/// (ACIB-FRONT2) The state's text of an application left in the background, as a phone wrote it.
const SUSPENDED: &str = "Suspended";
/// The first part of the wait (`on_open`): on a phone where nothing is launched or switched while
/// the probe listens, what comes in it comes of the notifications being turned on.
const OPEN_WINDOW: Duration = Duration::from_millis(1_000);
/// The most of the bundle's own notifications a line names (`target_count` counts them all).
const MOST_TARGET_NOTICES: usize = 64;
/// The time kept before the command's deadline for turning the notifications off and the line.
const OFF_MARGIN: Duration = Duration::from_millis(500);
/// The time kept before the command's deadline for the line, after the request that turns them
/// off.
const LINE_MARGIN: Duration = Duration::from_millis(100);
/// How far a command whose deadline the clock cannot reach reads its deadline to be.
const FAR: Duration = Duration::from_secs(86_400);

/// What a notification is held against: the bundle asked for, its directories, and the pids of
/// its own application the look before the notifications listed.
pub struct Wanted<'a> {
    pub bundle: &'a str,
    pub directories: &'a [String],
    pub pids: &'a [u32],
}

impl Wanted<'_> {
    /// How `info` was told to be the bundle's own application's, empty when it is not: its pid one
    /// of the look's; its `execName`, read as a place, the application itself by `running`'s rule
    /// (directly in the bundle's directory, or the directory itself; an extension's is not); its
    /// `appName` the bundle identifier, without regard to ASCII case.
    pub fn matched(&self, info: &NotificationInfo) -> Vec<MatchedBy> {
        let mut by = Vec::new();
        if self.pids.contains(&info.pid) {
            by.push(MatchedBy::Pid);
        }
        let process = Process {
            pid: info.pid,
            executable: Some(info.exec_name.as_str()),
        };
        let inside = matching::pids_inside(self.directories, [process]);
        if inside.pids.application.contains(&info.pid) {
            by.push(MatchedBy::Path);
        }
        if info.app_name.eq_ignore_ascii_case(self.bundle) {
            by.push(MatchedBy::Name);
        }
        by
    }
}

/// What the probe read, as it reads it. The pids of every process are kept in memory, to be
/// counted; only counts of them leave it ([`Self::notices`]).
#[derive(Debug, Default)]
pub struct Tally {
    received: usize,
    processes: BTreeSet<u32>,
    unreadable: usize,
    first: Option<Duration>,
    in_window: usize,
    window_processes: BTreeSet<u32>,
    target_count: usize,
    target: Vec<TargetNotice>,
}

impl Tally {
    /// The notification `info`, come `at` after the notifications were turned on: counted, and
    /// kept when it is the bundle's own application's ([`Wanted::matched`]), the first
    /// [`MOST_TARGET_NOTICES`] of those.
    pub fn take(&mut self, at: Duration, info: &NotificationInfo, wanted: &Wanted<'_>) {
        self.received += 1;
        self.processes.insert(info.pid);
        self.first.get_or_insert(at);
        if at <= OPEN_WINDOW {
            self.in_window += 1;
            self.window_processes.insert(info.pid);
        }
        let by = wanted.matched(info);
        if by.is_empty() {
            return;
        }
        self.target_count += 1;
        if self.target.len() < MOST_TARGET_NOTICES {
            self.target.push(TargetNotice {
                ms: whole_milliseconds(at),
                pid: info.pid,
                state: (!info.state_description.is_empty())
                    .then(|| redact::shown_name(&info.state_description)),
                notification: redact::shown_name(&info.notification_type),
                by,
            });
        }
    }

    /// A message of the channel the library's reader could not read as a notification.
    pub fn unreadable(&mut self) {
        self.unreadable += 1;
    }

    /// What was read, the probe having listened `waited`: counts, the first's time, the first
    /// part of the wait ([`OPEN_WINDOW`], or the whole wait when shorter) and its word, and the
    /// bundle's own notifications.
    pub fn notices(self, waited: Duration) -> Notices {
        Notices {
            waited_ms: whole_milliseconds(waited),
            received: self.received,
            processes: self.processes.len(),
            unreadable: self.unreadable,
            first_ms: self.first.map(whole_milliseconds),
            window_ms: whole_milliseconds(waited.min(OPEN_WINDOW)),
            in_window: self.in_window,
            on_open: match self.window_processes.len() {
                0 => OnOpen::Nothing,
                1 => OnOpen::OneProcess,
                _ => OnOpen::SeveralProcesses,
            },
            target_count: self.target_count,
            target: self.target,
        }
    }
}

/// (ACIB-FRONT2) What a listen ([`listen`]) gives what it reads to: `app-state-probe`'s [`Tally`],
/// `front`'s [`Heard`].
pub trait Listener {
    /// The notification `info`, come `at` after the request that turned the notifications on, held
    /// against `wanted`: `true` when the listener has heard what it listens for, which ends the
    /// wait.
    fn notified(&mut self, at: Duration, info: &NotificationInfo, wanted: &Wanted<'_>) -> bool;

    /// A message of the channel the library's reader read whole but not as a notification.
    fn not_a_notification(&mut self) {}
}

impl Listener for Tally {
    /// Each notification is taken ([`Tally::take`]); the probe listens to the end of its wait.
    fn notified(&mut self, at: Duration, info: &NotificationInfo, wanted: &Wanted<'_>) -> bool {
        self.take(at, info, wanted);
        false
    }

    fn not_a_notification(&mut self) {
        self.unreadable();
    }
}

/// (ACIB-FRONT2) Why a listen's wait ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ended {
    /// The listener heard what it listens for.
    Heard,
    /// The wait asked for passed.
    WaitPassed,
    /// The command's deadline, less [`OFF_MARGIN`], came before the wait asked for passed.
    DeadlineNear,
    /// A read of the channel failed, of this kind (what came before is kept by the listener).
    ReadFailed(ErrorKind),
}

/// (ACIB-FRONT2) A listen whose notifications were turned on: why its wait ended, how long it
/// listened from the request that turned them on, and whether the request that turns them off was
/// written (`turned_off`; the kind of its error when it failed).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Listened {
    pub ended: Ended,
    pub waited: Duration,
    pub turned_off: bool,
    pub off_error_kind: Option<ErrorKind>,
}

/// (ACIB-FRONT2) The listen `app-state-probe` and `front` share, on `client`, the instruments
/// server's connection the look read its list on: the channel of application notifications
/// (`notifications_on`; `channel_refused` when the server does not open it) and on it the request
/// that turns them on (`notifications_enable_failed` when it cannot be written), each refused with
/// the error's kind and nothing listened to; the wait (`notifications_wait`), `wait` from the
/// request on and no later than the command's deadline less [`OFF_MARGIN`], each notification given
/// to `listener` as it comes (a message the library reads whole but not as one, too; a read that
/// fails ends the wait), until the listener has heard what it listens for; then the request that
/// turns them off (`notifications_off`), by the deadline less [`LINE_MARGIN`].
pub async fn listen<L: Listener>(
    client: &mut Instruments,
    wait: Duration,
    wanted: &Wanted<'_>,
    listener: &mut L,
    context: &Context,
) -> Result<Listened, (Problem, ErrorKind)> {
    context.enter(Stage::NotificationsOn);
    let mut notices = NotificationsClient::new(client)
        .await
        .map_err(|error| (Problem::ChannelRefused, bridge::service_error_kind(&error)))?;
    let on = vec![AuxValue::archived_value(true)];
    notices
        .channel
        .call_method(Some(STATE_NOTIFICATIONS), Some(on), false)
        .await
        .map_err(|error| {
            (
                Problem::NotificationsEnableFailed,
                bridge::service_error_kind(&error),
            )
        })?;
    let opened = Instant::now();
    context.enter(Stage::NotificationsWait);
    let end = context.deadline.unwrap_or(opened + FAR);
    let before = |margin: Duration| end.checked_sub(margin).unwrap_or(opened);
    let asked = opened + wait;
    let until = asked.min(before(OFF_MARGIN));
    let passed = if asked <= until {
        Ended::WaitPassed
    } else {
        Ended::DeadlineNear
    };
    let ended = loop {
        match tokio::time::timeout_at(until, notices.get_notification()).await {
            Err(_) => break passed,
            Ok(Ok(info)) => {
                if listener.notified(opened.elapsed(), &info, wanted) {
                    break Ended::Heard;
                }
            }
            // A message the library read whole but could not read as a notification (it holds
            // no notification's word): given as such, and the reading goes on.
            Ok(Err(IdeviceError::UnexpectedResponse(_))) => listener.not_a_notification(),
            Ok(Err(error)) => break Ended::ReadFailed(bridge::service_error_kind(&error)),
        }
    };
    let waited = opened.elapsed();
    context.enter(Stage::NotificationsOff);
    let off = vec![AuxValue::archived_value(false)];
    let turned = notices
        .channel
        .call_method(Some(STATE_NOTIFICATIONS), Some(off), false);
    let turned = tokio::time::timeout_at(before(LINE_MARGIN), turned).await;
    Ok(Listened {
        ended,
        waited,
        turned_off: matches!(turned, Ok(Ok(()))),
        off_error_kind: match &turned {
            Ok(Err(error)) => Some(bridge::service_error_kind(error)),
            Ok(Ok(())) | Err(_) => None,
        },
    })
}

/// (ACIB-FRONT2) What `front` keeps of its listen: how many notifications came, and of the
/// bundle's own application's ([`Wanted::matched`]) the last one given, its time, pid, state's text
/// and how it was told; of every other notification nothing but the count. The bundle's own ends
/// the wait, so a listen gives it one at most.
#[derive(Debug, Default)]
pub struct Heard {
    received: usize,
    own: Option<Own>,
}

/// (ACIB-FRONT2) One notification of the bundle's own application, as [`Heard`] keeps it: its
/// state's text as the phone wrote it, never shown but cut ([`stated`]).
#[derive(Debug)]
struct Own {
    at: Duration,
    pid: u32,
    state: String,
    by: Vec<MatchedBy>,
}

impl Listener for Heard {
    /// Counted; the bundle's own application's kept, in place of one before it, and the wait
    /// ended.
    fn notified(&mut self, at: Duration, info: &NotificationInfo, wanted: &Wanted<'_>) -> bool {
        self.received += 1;
        let by = wanted.matched(info);
        if by.is_empty() {
            return false;
        }
        self.own = Some(Own {
            at,
            pid: info.pid,
            state: info.state_description.clone(),
            by,
        });
        true
    }
}

/// (ACIB-FRONT2) What `front` reads of its listen ([`listen`] with [`Heard`]), and the line's
/// `app_state`. The bundle's own application's notification heard: of the state's text `Running`
/// (exactly) [`Stated::Running`], of `Suspended` [`Stated::Suspended`], of any other, an empty one
/// too, `state_unrecognized`; its text is shown cut as a service's name is. None heard: a read that
/// failed `notifications_read_failed` with its kind, the command's deadline `deadline_passed`, the
/// wait passed `state_not_heard`. The channel not opened or the request not written: its word with
/// its kind, nothing listened to (no `received`, no `turned_off`).
pub fn stated(
    heard: Heard,
    listened: Result<Listened, (Problem, ErrorKind)>,
) -> (Stated, AppState) {
    let mut line = AppState {
        via: StateReader::Notifications,
        state: None,
        problem: None,
        error_kind: None,
        pid: None,
        ms: None,
        by: Vec::new(),
        received: None,
        turned_off: None,
    };
    let listened = match listened {
        Ok(listened) => listened,
        Err((problem, kind)) => {
            line.problem = Some(problem);
            line.error_kind = Some(kind);
            return (Stated::Unread(problem), line);
        }
    };
    line.received = Some(heard.received);
    line.turned_off = Some(listened.turned_off);
    let stated = match (heard.own, listened.ended) {
        (Some(own), _) => {
            line.state = (!own.state.is_empty()).then(|| redact::shown_name(&own.state));
            line.pid = Some(own.pid);
            line.ms = Some(whole_milliseconds(own.at));
            line.by = own.by;
            match own.state.as_str() {
                RUNNING => Stated::Running,
                SUSPENDED => Stated::Suspended,
                _ => Stated::Unread(Problem::StateUnrecognized),
            }
        }
        (None, Ended::ReadFailed(kind)) => {
            line.error_kind = Some(kind);
            Stated::Unread(Problem::NotificationsReadFailed)
        }
        (None, Ended::DeadlineNear) => Stated::Unread(Problem::DeadlinePassed),
        (None, Ended::WaitPassed | Ended::Heard) => Stated::Unread(Problem::StateNotHeard),
    };
    if let Stated::Unread(problem) = stated {
        line.problem = Some(problem);
    }
    (stated, line)
}

/// (ACIB-FRONT2) `front`'s listen on `client` ([`listen`]), at most [`STATE_WAIT`], ended by the
/// bundle's own application's first notification ([`Heard`]), and what it tells ([`stated`]).
pub async fn state_of(
    client: &mut Instruments,
    wanted: &Wanted<'_>,
    context: &Context,
) -> (Stated, AppState) {
    let mut heard = Heard::default();
    let listened = listen(client, STATE_WAIT, wanted, &mut heard, context).await;
    stated(heard, listened)
}

/// `line` stopped by `problem`, of the error's kind `kind`.
fn stopped(mut line: AppStateProbe, problem: Problem, kind: ErrorKind) -> Line {
    line.problem = Some(problem);
    line.error_kind = Some(kind);
    Line::AppStateProbe(line)
}

/// `app-state-probe`, read-only: the steps of `running` ([`front::looked`]); a bundle the lookup
/// does not hold answers `not_installed`, and a step that told nothing its word, nothing listened
/// to. Then, on the connection the list was read on, the listen ([`listen`]): the channel of
/// application notifications (`notifications_on`, `channel_refused` when the server does not open
/// it) and the request that turns them on (`notifications_enable_failed` when it cannot be
/// written); the wait (`notifications_wait`), `wait_ms` from the request on and no later than the
/// command's deadline less [`OFF_MARGIN`], each notification read as it comes ([`Tally`]; a read
/// that fails ends it, `notifications_read_failed`, what came before kept); then the request that
/// turns them off (`notifications_off`, `turned_off`), by the deadline less [`LINE_MARGIN`].
pub async fn probe(
    target: &Target,
    bundle: &str,
    wait_ms: u64,
    context: &Context,
) -> Result<Line, Failure> {
    let Looked {
        device,
        record: _,
        running,
        seen,
    } = front::looked(target, bundle, context).await?;
    let mut line = AppStateProbe {
        command: CommandName::AppStateProbe,
        device: device.device_id,
        bundle: bundle.to_owned(),
        wait_ms,
        installed: running.installed,
        running: running.running,
        pids: running.pids.clone(),
        notifications: None,
        turned_off: None,
        off_error_kind: None,
        problem: None,
        error_kind: None,
        stage_ms: None,
    };
    let Listed {
        tunnel: _tunnel,
        mut client,
        directories,
        runs: _,
    } = match seen {
        Seen::NotInstalled => {
            line.problem = Some(Problem::NotInstalled);
            return Ok(Line::AppStateProbe(line));
        }
        Seen::Unread(problem) => {
            line.problem = Some(problem);
            line.error_kind = running.error_kind;
            return Ok(Line::AppStateProbe(line));
        }
        Seen::Listed(listed) => listed,
    };
    let pids = running.pids.unwrap_or_default();
    let wanted = Wanted {
        bundle,
        directories: &directories,
        pids: &pids,
    };
    let mut tally = Tally::default();
    let wait = Duration::from_millis(wait_ms);
    let listened = match listen(&mut client, wait, &wanted, &mut tally, context).await {
        Ok(listened) => listened,
        Err((problem, kind)) => return Ok(stopped(line, problem, kind)),
    };
    line.turned_off = Some(listened.turned_off);
    line.off_error_kind = listened.off_error_kind;
    line.notifications = Some(tally.notices(listened.waited));
    if let Ended::ReadFailed(kind) = listened.ended {
        line.problem = Some(Problem::NotificationsReadFailed);
        line.error_kind = Some(kind);
    }
    Ok(Line::AppStateProbe(line))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The bundle the tests ask about, its directory and its application's pid at the look.
    const BUNDLE: &str = "com.example.app";
    const DIRECTORY: &str = "/var/containers/Bundle/Application/TESTUUID-0001/Example.app";
    const APPLICATION_PID: u32 = 412;

    fn ms(milliseconds: u64) -> Duration {
        Duration::from_millis(milliseconds)
    }

    /// A notification of the state `state` of the process `pid`, its executable `exec` and its
    /// application's name `app`, as the library's reader gives one.
    fn notification(pid: u32, exec: &str, app: &str, state: &str) -> NotificationInfo {
        NotificationInfo {
            notification_type: "applicationStateNotification".to_owned(),
            mach_absolute_time: 1,
            exec_name: exec.to_owned(),
            app_name: app.to_owned(),
            pid,
            state_description: state.to_owned(),
        }
    }

    /// (ACIB-FRONT) `app-state-probe` keeps the bundle's own application's notifications alone.
    /// Its command line takes a device, `--bundle` and `--wait-ms` (default 4000). Of five
    /// notifications, another application's (by path and by a bare name), the bundle's extension's
    /// and two of the application itself (one by the pid the look listed, its executable a bare
    /// name; one of a pid the look did not list, by its executable's path, `/private/var` read as
    /// `/var`, and its application's name, the bundle identifier), the line names the two of the
    /// application, each with its time, pid, state's text as the phone gave it, the notification's
    /// word and how it was told; of the others only counts: no name, path, state or pid of another
    /// process is in the line. A message that is no notification is counted apart. Three
    /// processes within the first second are `several_processes`; none within it `nothing`, one
    /// `one_process`.
    #[test]
    fn app_state_probe_keeps_the_bundles_own_notifications_alone() {
        fn request(line: &[&str]) -> Option<crate::args::Request> {
            let arguments: Vec<String> =
                line.iter().map(|argument| (*argument).to_owned()).collect();
            crate::args::parse(&arguments).map(|invocation| invocation.request)
        }
        assert_eq!(
            request(&[
                "app-state-probe",
                "--wait-ms",
                "3000",
                "--device",
                "4",
                "--bundle",
                BUNDLE
            ]),
            Some(crate::args::Request::AppStateProbe {
                device: Target::Number(4),
                bundle: BUNDLE.to_owned(),
                wait_ms: 3_000,
            })
        );
        assert_eq!(
            request(&["app-state-probe", "--device", "4", "--bundle", BUNDLE]),
            Some(crate::args::Request::AppStateProbe {
                device: Target::Number(4),
                bundle: BUNDLE.to_owned(),
                wait_ms: crate::args::DEFAULT_WAIT_MS,
            })
        );
        let refused: Vec<Vec<&str>> = vec![
            vec!["app-state-probe", "--device", "4"],
            vec![
                "app-state-probe",
                "--device",
                "4",
                "--bundle",
                BUNDLE,
                "--wait-ms",
                "0",
            ],
            vec![
                "app-state-probe",
                "--device",
                "4",
                "--bundle",
                BUNDLE,
                "--expect",
                "portrait",
            ],
        ];
        for line in refused {
            assert_eq!(request(&line), None, "{line:?}");
        }

        let directories = [DIRECTORY.to_owned()];
        let pids = [APPLICATION_PID];
        let wanted = Wanted {
            bundle: BUNDLE,
            directories: &directories,
            pids: &pids,
        };
        let mut tally = Tally::default();
        let other = notification(
            7_771,
            "/private/var/containers/Bundle/Application/TESTUUID-0002/Elsewhere.app/Elsewhere",
            "Elsewhere",
            "Background Task Suspended",
        );
        tally.take(ms(8), &other, &wanted);
        let by_pid = notification(APPLICATION_PID, "Example", "Example", "Foreground Running");
        tally.take(ms(9), &by_pid, &wanted);
        let extension = notification(
            5_301,
            &format!("{DIRECTORY}/PlugIns/Gadget.appex/Gadget"),
            "Gadget",
            "Background Running",
        );
        tally.take(ms(15), &extension, &wanted);
        tally.unreadable();
        let by_path = notification(
            415,
            &format!("/private{DIRECTORY}/Example"),
            "COM.example.app",
            "Foreground Running",
        );
        tally.take(ms(1_500), &by_path, &wanted);
        let bare = notification(7_772, "Hidden", "Hidden", "Suspended");
        tally.take(ms(2_500), &bare, &wanted);
        let line = Line::AppStateProbe(AppStateProbe {
            command: CommandName::AppStateProbe,
            device: 4,
            bundle: BUNDLE.to_owned(),
            wait_ms: 3_000,
            installed: Some(true),
            running: Some(true),
            pids: Some(pids.to_vec()),
            notifications: Some(tally.notices(ms(3_000))),
            turned_off: Some(true),
            off_error_kind: None,
            problem: None,
            error_kind: None,
            stage_ms: None,
        });
        let text = serde_json::to_string(&line).expect("a line serializes");
        assert_eq!(
            text,
            r#"{"command":"app_state_probe","device":4,"bundle":"com.example.app","wait_ms":3000,"installed":true,"running":true,"pids":[412],"notifications":{"waited_ms":3000,"received":5,"processes":5,"unreadable":1,"first_ms":8,"window_ms":1000,"in_window":3,"on_open":"several_processes","target_count":2,"target":[{"ms":9,"pid":412,"state":"Foreground Running","notification":"applicationStateNotification","by":["pid"]},{"ms":1500,"pid":415,"state":"Foreground Running","notification":"applicationStateNotification","by":["path","name"]}]},"turned_off":true}"#
        );
        assert!(line.answered());
        for absent in [
            "7771",
            "7772",
            "5301",
            "Elsewhere",
            "Gadget",
            "Hidden",
            "Background",
            "Suspended",
            "TESTUUID",
        ] {
            assert!(!text.contains(absent), "{absent} in {text}");
        }

        // The first second: nothing in it, or one process.
        let mut quiet = Tally::default();
        quiet.take(ms(1_200), &other, &wanted);
        let quiet = quiet.notices(ms(2_000));
        assert_eq!((quiet.in_window, quiet.on_open), (0, OnOpen::Nothing));
        assert_eq!(quiet.target_count, 0);
        let mut one = Tally::default();
        one.take(ms(20), &by_pid, &wanted);
        one.take(ms(30), &by_pid, &wanted);
        let one = one.notices(ms(500));
        assert_eq!(
            (one.in_window, one.on_open, one.window_ms),
            (2, OnOpen::OneProcess, 500)
        );
        assert_eq!(one.target_count, 2);
    }
}

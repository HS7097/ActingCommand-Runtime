// SPDX-License-Identifier: AGPL-3.0-only

//! (ACIB-FRONT) `front` (board #479): whether one application is in front, as far as the reads of
//! one run tell (the design's way B). The application's own process runs, as `running` reads it
//! (the installation proxy's lookup of the one bundle, then the instruments server's list of
//! running processes, `matching.rs`); (ACIB-FRONT2) its own application state notification, on
//! the same connection, says `Running` (`notices.rs`, [`notices::state_of`]); and the interface
//! orientation the phone reports (the reader `springboard` of `orientation`: a lockdown service, no
//! tunnel) is of the shape of the frame asked about (`--expect`). A read that disagrees answers
//! `not_in_front`; when nothing read tells either way, `unknown`; else `in_front`, which is no
//! proof: a view of the same shape over the application in front (a system sheet or alert) reads
//! the same (README). The pure part is [`judge`], [`answer`] and [`notices::stated`]; the run is
//! [`front`]. `app-state-probe` (`notices.rs`) takes the same steps up to the look ([`looked`]).
//!
//! Nothing here changes the phone: the lookup, the list and the orientation are reads, and the
//! notifications are listened to and turned off again. Of the phone's lists and notifications
//! nothing leaves this module and `notices.rs` but what `running` answers of the one bundle and
//! what the bundle's own notification says of it.

use crate::answer::{
    AppState, Candidate, CommandName, ErrorKind, Expected, Failure, Front, FrontAnswer, Line,
    Mismatch, Orientation, Presence, Problem, Reader, Running, Stage,
};
use crate::args::Target;
use crate::bridge::{self, Context, Instruments, LookedUp};
use crate::matching::Installation;
use crate::notices::{self, Wanted};
use idevice::pairing_file::PairingFile;
use idevice::tcp::handle::AdapterHandle;
use idevice::usbmuxd::UsbmuxdDevice;

/// (ACIB-FRONT2) What the application's own state notification told ([`notices::stated`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stated {
    /// `Running`: judged on, by the orientation.
    Running,
    /// `Suspended`: not in front.
    Suspended,
    /// Not told, for the reason of this word.
    Unread(Problem),
}

/// What `front` read of the application itself before the orientation, by this program's own
/// reading: the look of [`looked`] and (ACIB-FRONT2) the state notifications.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Told {
    /// The installation proxy's lookup does not hold the bundle.
    NotInstalled,
    /// The list locates processes and none of the application itself.
    NotRunning,
    /// The list locates the application's own process, and its state notification told this.
    Runs(Stated),
    /// A step failed, or the list locates no process: not told, for the reason of this word.
    Unread(Problem),
}

/// What [`looked`] read of the application, and, when the list was read, the connection it was
/// read on.
pub enum Seen {
    NotInstalled,
    Unread(Problem),
    Listed(Listed),
}

/// The list read and locating processes: whether the application itself runs, the tunnel and the
/// instruments server's connection the list was read on (the tunnel stays open while it is held),
/// and the bundle's directories.
pub struct Listed {
    pub runs: bool,
    pub tunnel: AdapterHandle,
    pub client: Instruments,
    pub directories: Vec<String>,
}

/// What the steps of `running` read of the one bundle: the device, this host's pairing record for
/// it (kept in memory for the command, never shown), the answer `running` would give
/// (`running`), and what it tells ([`Seen`]).
pub struct Looked {
    pub device: UsbmuxdDevice,
    pub record: PairingFile,
    pub running: Running,
    pub seen: Seen,
}

/// The steps of `running` (`usbmuxd`, `application_lookup`, `proxy_tunnel`,
/// `discovery_handshake`, `service_connection`, `server_first_message`, `process_list`), as
/// `running` takes them: a bundle the lookup does not hold builds no tunnel; a lookup that fails,
/// a path read as no place, the server's first message failing, the list failing or locating no
/// process each stop the steps with `running`'s own word (its line's `problem`, and [`Seen`]'s);
/// a step before the lookup, or of the tunnel, fails the command as every command's does.
pub async fn looked(target: &Target, bundle: &str, context: &Context) -> Result<Looked, Failure> {
    let LookedUp {
        device,
        record,
        installation,
    } = bridge::looked_up(target, bundle, context).await?;
    let asked = Running::asked(device.device_id, bundle);
    let (running, seen) = match installation {
        Err(kind) => stopped(asked, Problem::ApplicationLookupFailed, Some(kind)),
        Ok(Installation::NotInstalled) => (asked.not_installed(), Seen::NotInstalled),
        Ok(Installation::PathUnreadable) => {
            stopped(asked.installed(), Problem::BundlePathUnreadable, None)
        }
        Ok(Installation::Installed(directories)) => {
            listed(&device, &record, asked.installed(), directories, context).await?
        }
    };
    Ok(Looked {
        device,
        record,
        running,
        seen,
    })
}

/// `asked` stopped by `problem`, of `kind` where the service gave an error: the line and the word
/// together.
fn stopped(asked: Running, problem: Problem, kind: Option<ErrorKind>) -> (Running, Seen) {
    (asked.failed(problem, kind), Seen::Unread(problem))
}

/// The steps from the tunnel on, of an installed bundle whose directories are `directories`: the
/// instruments server ([`bridge::instruments_server`]) and one look at its list
/// ([`bridge::look`]), read as `running` reads it ([`Running::found`]).
async fn listed(
    device: &UsbmuxdDevice,
    record: &PairingFile,
    asked: Running,
    directories: Vec<String>,
    context: &Context,
) -> Result<(Running, Seen), Failure> {
    let (tunnel, _, server) = bridge::instruments_server(device, record, context).await?;
    let mut client = match server {
        Ok(client) => client,
        Err(kind) => return Ok(stopped(asked, Problem::ServiceHandshakeFailed, Some(kind))),
    };
    context.enter(Stage::ProcessList);
    let read = bridge::look(&mut client, &directories).await;
    Ok(match read {
        Err(kind) => stopped(asked, Problem::ProcessListFailed, Some(kind)),
        // `found` answers a list that locates no process `process_paths_unreadable` itself.
        Ok(look) if look.located == 0 => (
            asked.found(look),
            Seen::Unread(Problem::ProcessPathsUnreadable),
        ),
        Ok(look) => {
            let runs = !look.pids.application.is_empty();
            let listed = Listed {
                runs,
                tunnel,
                client,
                directories,
            };
            (asked.found(look), Seen::Listed(listed))
        }
    })
}

/// What `front` answers ([`judge`]): its word, the read that disagrees beside `not_in_front`, the
/// cause beside `unknown`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Judged {
    pub front: FrontAnswer,
    pub mismatch: Option<Mismatch>,
    pub problem: Option<Problem>,
}

impl Judged {
    /// `not_in_front`, `mismatch` disagreeing.
    const fn not_in_front(mismatch: Mismatch) -> Self {
        Self {
            front: FrontAnswer::NotInFront,
            mismatch: Some(mismatch),
            problem: None,
        }
    }

    /// `unknown`, for the cause `problem`.
    const fn unknown(problem: Problem) -> Self {
        Self {
            front: FrontAnswer::Unknown,
            mismatch: None,
            problem: Some(problem),
        }
    }
}

/// The answer of `front` asked about a frame of the shape `expect`, from what was read of the
/// application (`told`) and the orientation the phone reported, or the word of its read's failure
/// (`interface`). A read that disagrees decides, the first in this order: the bundle not
/// installed, the list locating processes and none of the application itself (`not_running`),
/// (ACIB-FRONT2) its own state notification saying `Suspended` (`suspended`), the orientation of
/// the other shape (`orientation_differs`; a read of the list or of the state that failed does not
/// stop it deciding). Every read agreeing (the application runs, its state is `Running`, the
/// orientation is of the shape) is `in_front`. Else `unknown`, for the word of the look that told
/// nothing, or, the application running, of its state's read that told nothing, or, its state
/// `Running`, of the orientation's read that failed, or `orientation_unknown` when the phone
/// reported the orientation unknown.
pub fn judge(expect: Expected, told: Told, interface: Result<Orientation, Problem>) -> Judged {
    let fits = interface
        .ok()
        .and_then(|orientation| expect.fits(orientation));
    match (told, fits) {
        (Told::NotInstalled, _) => Judged::not_in_front(Mismatch::NotInstalled),
        (Told::NotRunning, _) => Judged::not_in_front(Mismatch::NotRunning),
        (Told::Runs(Stated::Suspended), _) => Judged::not_in_front(Mismatch::Suspended),
        (_, Some(false)) => Judged::not_in_front(Mismatch::OrientationDiffers),
        (Told::Runs(Stated::Running), Some(true)) => Judged {
            front: FrontAnswer::InFront,
            mismatch: None,
            problem: None,
        },
        (Told::Unread(problem) | Told::Runs(Stated::Unread(problem)), _) => {
            Judged::unknown(problem)
        }
        (Told::Runs(Stated::Running), None) => Judged::unknown(match interface {
            Err(problem) => problem,
            Ok(_) => Problem::OrientationUnknown,
        }),
    }
}

/// The line of `front` on `device` for `bundle` and `expect`: what the look read (`running`, as
/// `running` answers it), (ACIB-FRONT2) what the state notifications told (`app_state`, none when
/// they were not turned on), the reader's answer (`interface`, none when the orientation was not
/// read) and the answer `judged`.
pub fn answer(
    device: u32,
    bundle: &str,
    expect: Expected,
    running: Running,
    app_state: Option<AppState>,
    interface: Option<Candidate>,
    judged: Judged,
) -> Line {
    Line::Front(Front {
        command: CommandName::Front,
        device,
        bundle: bundle.to_owned(),
        expect,
        process: Presence::of(running),
        app_state,
        interface,
        front: judged.front,
        mismatch: judged.mismatch,
        problem: judged.problem,
        stage_ms: None,
    })
}

/// `front`, read-only: the steps of `running` ([`looked`]); then, unless the bundle is not
/// installed (which decides, and nothing else is read), (ACIB-FRONT2) when the list locates the
/// application's own process, on the connection it was read on, its state notifications
/// ([`notices::state_of`]: `notifications_on`, `notifications_wait`, `notifications_off`); then
/// the interface orientation (`interface_orientation`), read by the reader `springboard` within the
/// command's deadline (one the deadline cuts is that reader's `deadline_passed`, as `orientation`
/// answers it, and the look is kept); then the answer ([`judge`]). The connection the list was
/// read on is held, unused after the notifications, until the command ends.
pub async fn front(
    target: &Target,
    bundle: &str,
    expect: Expected,
    context: &Context,
) -> Result<Line, Failure> {
    let Looked {
        device,
        record,
        running,
        seen,
    } = looked(target, bundle, context).await?;
    let (told, app_state, _held) = match seen {
        Seen::NotInstalled => (Told::NotInstalled, None, None),
        Seen::Unread(problem) => (Told::Unread(problem), None, None),
        Seen::Listed(listed) if !listed.runs => (Told::NotRunning, None, Some(listed)),
        Seen::Listed(mut listed) => {
            let wanted = Wanted {
                bundle,
                directories: &listed.directories,
                pids: running.pids.as_deref().unwrap_or_default(),
            };
            let (stated, app_state) = notices::state_of(&mut listed.client, &wanted, context).await;
            (Told::Runs(stated), Some(app_state), Some(listed))
        }
    };
    if told == Told::NotInstalled {
        // Decided at the lookup: no tunnel was built and no orientation is read.
        let judged = Judged::not_in_front(Mismatch::NotInstalled);
        return Ok(answer(
            device.device_id,
            bundle,
            expect,
            running,
            None,
            None,
            judged,
        ));
    }
    context.enter(Stage::InterfaceOrientation);
    let reading = bridge::read_orientation(&device, &record, Reader::Springboard);
    let deadline_passed = || Err(Failure::own(Problem::DeadlinePassed));
    let read = match context.deadline {
        Some(deadline) if tokio::time::Instant::now() >= deadline => deadline_passed(),
        Some(deadline) => tokio::time::timeout_at(deadline, reading)
            .await
            .unwrap_or_else(|_| deadline_passed()),
        None => reading.await,
    };
    let judged = judge(
        expect,
        told,
        read.as_ref().copied().map_err(|failure| failure.problem),
    );
    let interface = match read {
        Ok(orientation) => Candidate::answered(Reader::Springboard, orientation),
        Err(failure) => Candidate::failed(Reader::Springboard, failure),
    };
    Ok(answer(
        device.device_id,
        bundle,
        expect,
        running,
        app_state,
        Some(interface),
        judged,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::answer::ApplicationLocated;
    use crate::args::{self, Request};
    use crate::matching::{Look, Pids};
    use crate::notices::{Ended, Heard, Listened, Listener};
    use idevice::services::dvt::notifications::NotificationInfo;
    use std::time::Duration;

    /// The bundle the tests ask about.
    const BUNDLE: &str = "com.example.app";
    /// (ACIB-FRONT2) The bundle's directory, as the installation proxy's record names it, and its
    /// application's pid at the look.
    const DIRECTORY: &str = "/var/containers/Bundle/Application/TESTUUID-0001/Example.app";
    const APPLICATION_PID: u32 = 412;

    /// (ACIB-FRONT2) A notification of the state `state` of the process `pid`, its executable
    /// `exec` and its application's name `app`, as the library's reader gives one.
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

    /// (ACIB-FRONT2) The application's own notification of the state `state`: its pid the look's,
    /// its executable directly in the bundle's directory.
    fn own(state: &str) -> NotificationInfo {
        let exec = format!("{DIRECTORY}/Example");
        notification(APPLICATION_PID, &exec, "Example", state)
    }

    /// (ACIB-FRONT2) Another application's notification, its state `Suspended`.
    fn elsewhere() -> NotificationInfo {
        notification(
            7_771,
            "/private/var/containers/Bundle/Application/TESTUUID-0002/Elsewhere.app/Elsewhere",
            "Elsewhere",
            "Suspended",
        )
    }

    /// (ACIB-FRONT2) What `front` reads of a listen that was given `notifications` in turn, each
    /// `(ms, notification)`, and ended as `ended`, the notifications turned off: whether each
    /// ended the wait, the state and the line's `app_state`.
    fn listen_to(
        notifications: &[(u64, NotificationInfo)],
        ended: Ended,
    ) -> (Vec<bool>, Stated, AppState) {
        let directories = [DIRECTORY.to_owned()];
        let pids = [APPLICATION_PID];
        let wanted = Wanted {
            bundle: BUNDLE,
            directories: &directories,
            pids: &pids,
        };
        let mut heard = Heard::default();
        let ends: Vec<bool> = notifications
            .iter()
            .map(|(at, info)| heard.notified(Duration::from_millis(*at), info, &wanted))
            .collect();
        let listened = Listened {
            ended,
            waited: Duration::from_millis(500),
            turned_off: true,
            off_error_kind: None,
        };
        let (stated, app_state) = notices::stated(heard, Ok(listened));
        (ends, stated, app_state)
    }

    /// The request of `line`, when it parses.
    fn request(line: &[&str]) -> Option<Request> {
        let arguments: Vec<String> = line.iter().map(|argument| (*argument).to_owned()).collect();
        args::parse(&arguments).map(|invocation| invocation.request)
    }

    /// A look that locates 180 processes, of which `application` are the application's own (located
    /// directly in its bundle's directory) and `extensions` its extensions'.
    fn look(application: &[u32], extensions: &[u32]) -> Look {
        Look {
            pids: Pids {
                application: application.to_vec(),
                extensions: extensions.to_vec(),
            },
            located: 180,
            application_located: (!application.is_empty())
                .then_some(ApplicationLocated::DirectlyInside),
        }
    }

    /// (ACIB-FRONT) `front`'s three answers, each with its own word, and its command line. Its
    /// command line takes a device, `--bundle` and `--expect` (`portrait` or `landscape`), and
    /// nothing else; no other command takes `--expect`. `in_front` (status 0): the application's
    /// own process is listed, (ACIB-FRONT2) its own state notification says `Running` (the line's
    /// `app_state`, none where the list does not locate its process), and the phone reports an
    /// orientation of the shape asked about (`landscape_right` and `landscape_left` are
    /// `landscape`, `portrait_upside_down` is `portrait`). `not_in_front` (status 0), with the
    /// read that disagrees: the bundle not installed (no orientation read), the list locating
    /// processes and none of the application itself, the orientation of the other shape (a list
    /// that could not be read does not stop that deciding). `unknown` (status 1), with the cause
    /// and nothing disagreeing: the phone
    /// reporting the orientation unknown (`orientation_unknown`), its read failing (that reader's
    /// word), the list failing or locating no process (`running`'s word).
    #[test]
    fn front_answers_in_front_not_in_front_or_unknown() {
        for (word, expect) in [
            ("landscape", Expected::Landscape),
            ("portrait", Expected::Portrait),
        ] {
            assert_eq!(
                request(&[
                    "front", "--expect", word, "--device", "4", "--bundle", BUNDLE
                ]),
                Some(Request::Front {
                    device: Target::Number(4),
                    bundle: BUNDLE.to_owned(),
                    expect,
                }),
                "{word}"
            );
        }
        let refused: Vec<Vec<&str>> = vec![
            vec!["front", "--device", "4", "--bundle", BUNDLE],
            vec!["front", "--device", "4", "--expect", "landscape"],
            vec![
                "front",
                "--device",
                "4",
                "--bundle",
                BUNDLE,
                "--expect",
                "landscape_left",
            ],
            vec![
                "front",
                "--device",
                "4",
                "--bundle",
                BUNDLE,
                "--expect",
                "LANDSCAPE",
            ],
            vec![
                "front",
                "--device",
                "4",
                "--bundle",
                BUNDLE,
                "--expect",
                "landscape",
                "--expect",
                "landscape",
            ],
            vec![
                "front",
                "--device",
                "4",
                "--bundle",
                BUNDLE,
                "--expect",
                "landscape",
                "--wait-ms",
                "10",
            ],
            vec![
                "running",
                "--device",
                "4",
                "--bundle",
                BUNDLE,
                "--expect",
                "landscape",
            ],
        ];
        for line in refused {
            assert_eq!(request(&line), None, "{line:?}");
        }

        let landscape = Expected::Landscape;
        let asked = || Running::asked(3, BUNDLE);
        let read = |orientation| Some(Candidate::answered(Reader::Springboard, orientation));
        let unread_orientation = Failure {
            problem: Problem::OrientationFailed,
            error: Some(
                "unexpected response from device: missing interfaceOrientation in response"
                    .to_owned(),
            ),
        };
        let list_failed = asked().installed().failed(
            Problem::ProcessListFailed,
            Some(ErrorKind::ConnectionFailed),
        );
        // (ACIB-FRONT2) Where the list locates the application's own process, its own
        // notification said `Running`, 3 ms after the notifications were turned on.
        let (_, state, app_state) = listen_to(&[(3, own("Running"))], Ended::Heard);
        assert_eq!(state, Stated::Running);
        let runs = || (Told::Runs(Stated::Running), Some(app_state.clone()));
        // Each case: what the look read, what it and the notifications told, the orientation's
        // read, the line, its status.
        let cases = [
            // in_front
            (
                asked().installed().found(look(&[412], &[])),
                runs(),
                Ok(Orientation::LandscapeRight),
                r#"{"command":"front","device":3,"bundle":"com.example.app","expect":"landscape","process":{"installed":true,"running":true,"pids":[412],"extension_pids":[],"located":180,"application_located":"directly_inside"},"app_state":{"via":"notifications","state":"Running","pid":412,"ms":3,"by":["pid","path"],"received":1,"turned_off":true},"interface":{"via":"springboard","orientation":"landscape_right"},"front":"in_front"}"#,
                true,
            ),
            (
                asked().installed().found(look(&[412], &[530])),
                runs(),
                Ok(Orientation::LandscapeLeft),
                r#"{"command":"front","device":3,"bundle":"com.example.app","expect":"landscape","process":{"installed":true,"running":true,"pids":[412],"extension_pids":[530],"located":180,"application_located":"directly_inside"},"app_state":{"via":"notifications","state":"Running","pid":412,"ms":3,"by":["pid","path"],"received":1,"turned_off":true},"interface":{"via":"springboard","orientation":"landscape_left"},"front":"in_front"}"#,
                true,
            ),
            // not_in_front
            (
                asked().installed().found(look(&[], &[530])),
                (Told::NotRunning, None),
                Ok(Orientation::LandscapeRight),
                r#"{"command":"front","device":3,"bundle":"com.example.app","expect":"landscape","process":{"installed":true,"running":false,"pids":[],"extension_pids":[530],"located":180},"interface":{"via":"springboard","orientation":"landscape_right"},"front":"not_in_front","mismatch":"not_running"}"#,
                true,
            ),
            (
                asked().installed().found(look(&[412], &[])),
                runs(),
                Ok(Orientation::Portrait),
                r#"{"command":"front","device":3,"bundle":"com.example.app","expect":"landscape","process":{"installed":true,"running":true,"pids":[412],"extension_pids":[],"located":180,"application_located":"directly_inside"},"app_state":{"via":"notifications","state":"Running","pid":412,"ms":3,"by":["pid","path"],"received":1,"turned_off":true},"interface":{"via":"springboard","orientation":"portrait"},"front":"not_in_front","mismatch":"orientation_differs"}"#,
                true,
            ),
            (
                list_failed.clone(),
                (Told::Unread(Problem::ProcessListFailed), None),
                Ok(Orientation::PortraitUpsideDown),
                r#"{"command":"front","device":3,"bundle":"com.example.app","expect":"landscape","process":{"installed":true,"problem":"process_list_failed","error_kind":"connection_failed"},"interface":{"via":"springboard","orientation":"portrait_upside_down"},"front":"not_in_front","mismatch":"orientation_differs"}"#,
                true,
            ),
            // unknown
            (
                asked().installed().found(look(&[412], &[])),
                runs(),
                Ok(Orientation::Unknown),
                r#"{"command":"front","device":3,"bundle":"com.example.app","expect":"landscape","process":{"installed":true,"running":true,"pids":[412],"extension_pids":[],"located":180,"application_located":"directly_inside"},"app_state":{"via":"notifications","state":"Running","pid":412,"ms":3,"by":["pid","path"],"received":1,"turned_off":true},"interface":{"via":"springboard","orientation":"unknown"},"front":"unknown","problem":"orientation_unknown"}"#,
                false,
            ),
            (
                asked().installed().found(look(&[412], &[])),
                runs(),
                Err(unread_orientation),
                r#"{"command":"front","device":3,"bundle":"com.example.app","expect":"landscape","process":{"installed":true,"running":true,"pids":[412],"extension_pids":[],"located":180,"application_located":"directly_inside"},"app_state":{"via":"notifications","state":"Running","pid":412,"ms":3,"by":["pid","path"],"received":1,"turned_off":true},"interface":{"via":"springboard","problem":"orientation_failed","error":"unexpected response from device: missing interfaceOrientation in response"},"front":"unknown","problem":"orientation_failed"}"#,
                false,
            ),
            (
                list_failed,
                (Told::Unread(Problem::ProcessListFailed), None),
                Ok(Orientation::LandscapeRight),
                r#"{"command":"front","device":3,"bundle":"com.example.app","expect":"landscape","process":{"installed":true,"problem":"process_list_failed","error_kind":"connection_failed"},"interface":{"via":"springboard","orientation":"landscape_right"},"front":"unknown","problem":"process_list_failed"}"#,
                false,
            ),
            (
                asked().installed().found(Look::default()),
                (Told::Unread(Problem::ProcessPathsUnreadable), None),
                Ok(Orientation::LandscapeRight),
                r#"{"command":"front","device":3,"bundle":"com.example.app","expect":"landscape","process":{"installed":true,"problem":"process_paths_unreadable"},"interface":{"via":"springboard","orientation":"landscape_right"},"front":"unknown","problem":"process_paths_unreadable"}"#,
                false,
            ),
        ];
        for (running, (told, app_state), orientation, text, answered) in cases {
            let judged = judge(
                landscape,
                told,
                orientation
                    .as_ref()
                    .copied()
                    .map_err(|failure| failure.problem),
            );
            let interface = match orientation {
                Ok(orientation) => read(orientation),
                Err(failure) => Some(Candidate::failed(Reader::Springboard, failure)),
            };
            let line = answer(3, BUNDLE, landscape, running, app_state, interface, judged);
            assert_eq!(
                serde_json::to_string(&line).expect("a line serializes"),
                text
            );
            assert_eq!(line.answered(), answered, "{text}");
        }

        // Not installed: decided at the lookup, no orientation read; whatever an orientation
        // would have said.
        let not_installed = Judged::not_in_front(Mismatch::NotInstalled);
        for orientation in [
            Ok(Orientation::LandscapeRight),
            Ok(Orientation::Unknown),
            Err(Problem::OrientationFailed),
        ] {
            assert_eq!(
                judge(landscape, Told::NotInstalled, orientation),
                not_installed
            );
        }
        let line = answer(
            3,
            BUNDLE,
            landscape,
            asked().not_installed(),
            None,
            None,
            not_installed,
        );
        assert_eq!(
            serde_json::to_string(&line).expect("a line serializes"),
            r#"{"command":"front","device":3,"bundle":"com.example.app","expect":"landscape","process":{"installed":false,"running":false,"pids":[],"extension_pids":[]},"front":"not_in_front","mismatch":"not_installed"}"#
        );
        assert!(line.answered());

        // Portrait: an upright and an upside-down interface fit it, a landscape one does not.
        let portrait = Expected::Portrait;
        for (orientation, front) in [
            (Orientation::Portrait, FrontAnswer::InFront),
            (Orientation::PortraitUpsideDown, FrontAnswer::InFront),
            (Orientation::LandscapeLeft, FrontAnswer::NotInFront),
        ] {
            assert_eq!(
                judge(portrait, Told::Runs(Stated::Running), Ok(orientation)).front,
                front,
                "{orientation:?}"
            );
        }
    }

    /// (ACIB-FRONT2) `front` reads the application's own state notification before its
    /// orientation, on made-up notifications (no phone, no clock read). Its own notification ends
    /// the wait, another application's does not. `Running` and an orientation of the shape asked
    /// about: `in_front`. `Suspended`: `not_in_front` with `suspended`, the orientation of the
    /// shape all the same. No notification of its own before the wait passed: `unknown`,
    /// `state_not_heard` (`deadline_passed` when the command's deadline ended the wait first). A
    /// state's text other than `Running` and `Suspended`: `unknown`, `state_unrecognized`, the text
    /// beside it as the phone wrote it (`withheld` when it could carry an identifier; none when it
    /// is empty). The channel refused: `unknown`, `channel_refused` with the error's kind, nothing
    /// counted; so the request not written (`notifications_enable_failed`) and a read that failed
    /// (`notifications_read_failed`). Of two notifications of its own given in turn, the later
    /// tells. Of another application's notification nothing but the count is in the line: no pid,
    /// path, name or state of it. A state not read leaves an orientation of the other shape to
    /// decide (`orientation_differs`); `suspended` comes before it.
    #[test]
    fn front_reads_the_applications_own_state_notification_before_its_orientation() {
        let landscape = Expected::Landscape;
        let running = || {
            Running::asked(3, BUNDLE)
                .installed()
                .found(look(&[412], &[]))
        };
        let interface = |orientation| Some(Candidate::answered(Reader::Springboard, orientation));
        let line = |stated, app_state, orientation| {
            let judged = judge(landscape, Told::Runs(stated), Ok(orientation));
            let line = answer(
                3,
                BUNDLE,
                landscape,
                running(),
                Some(app_state),
                interface(orientation),
                judged,
            );
            let text = serde_json::to_string(&line).expect("a line serializes");
            (text, line.answered())
        };
        let others_absent = |text: &str| {
            for absent in ["7771", "Elsewhere", "TESTUUID", "Suspended"] {
                assert!(!text.contains(absent), "{absent} in {text}");
            }
        };

        // Running: another application's notification first, then its own, which ends the wait.
        let (ends, stated, app_state) =
            listen_to(&[(1, elsewhere()), (3, own("Running"))], Ended::Heard);
        assert_eq!(ends, [false, true]);
        assert_eq!(stated, Stated::Running);
        let (text, answered) = line(stated, app_state, Orientation::LandscapeRight);
        assert_eq!(
            text,
            r#"{"command":"front","device":3,"bundle":"com.example.app","expect":"landscape","process":{"installed":true,"running":true,"pids":[412],"extension_pids":[],"located":180,"application_located":"directly_inside"},"app_state":{"via":"notifications","state":"Running","pid":412,"ms":3,"by":["pid","path"],"received":2,"turned_off":true},"interface":{"via":"springboard","orientation":"landscape_right"},"front":"in_front"}"#
        );
        assert!(answered);
        others_absent(&text);

        // Suspended: not in front, whatever the orientation.
        let (ends, stated, app_state) = listen_to(&[(2, own("Suspended"))], Ended::Heard);
        assert_eq!((ends, stated), (vec![true], Stated::Suspended));
        let (text, answered) = line(stated, app_state, Orientation::LandscapeRight);
        assert_eq!(
            text,
            r#"{"command":"front","device":3,"bundle":"com.example.app","expect":"landscape","process":{"installed":true,"running":true,"pids":[412],"extension_pids":[],"located":180,"application_located":"directly_inside"},"app_state":{"via":"notifications","state":"Suspended","pid":412,"ms":2,"by":["pid","path"],"received":1,"turned_off":true},"interface":{"via":"springboard","orientation":"landscape_right"},"front":"not_in_front","mismatch":"suspended"}"#
        );
        assert!(answered);
        assert_eq!(
            judge(landscape, Told::Runs(stated), Ok(Orientation::Portrait)),
            Judged::not_in_front(Mismatch::Suspended)
        );

        // None of its own before the wait passed: another application's alone was heard.
        let (ends, stated, app_state) = listen_to(&[(1, elsewhere())], Ended::WaitPassed);
        assert_eq!(
            (ends, stated),
            (vec![false], Stated::Unread(Problem::StateNotHeard))
        );
        let (text, answered) = line(stated, app_state, Orientation::LandscapeRight);
        assert_eq!(
            text,
            r#"{"command":"front","device":3,"bundle":"com.example.app","expect":"landscape","process":{"installed":true,"running":true,"pids":[412],"extension_pids":[],"located":180,"application_located":"directly_inside"},"app_state":{"via":"notifications","problem":"state_not_heard","received":1,"turned_off":true},"interface":{"via":"springboard","orientation":"landscape_right"},"front":"unknown","problem":"state_not_heard"}"#
        );
        assert!(!answered);
        others_absent(&text);
        let (_, stated, app_state) = listen_to(&[], Ended::DeadlineNear);
        assert_eq!(stated, Stated::Unread(Problem::DeadlinePassed));
        assert_eq!(
            serde_json::to_string(&app_state).expect("a member serializes"),
            r#"{"via":"notifications","problem":"deadline_passed","received":0,"turned_off":true}"#
        );

        // A state's text of no word read here: its text beside `state_unrecognized`.
        let (ends, stated, app_state) = listen_to(&[(5, own("Foreground Running"))], Ended::Heard);
        assert_eq!(
            (ends, stated),
            (vec![true], Stated::Unread(Problem::StateUnrecognized))
        );
        let (text, answered) = line(stated, app_state, Orientation::LandscapeRight);
        assert_eq!(
            text,
            r#"{"command":"front","device":3,"bundle":"com.example.app","expect":"landscape","process":{"installed":true,"running":true,"pids":[412],"extension_pids":[],"located":180,"application_located":"directly_inside"},"app_state":{"via":"notifications","state":"Foreground Running","problem":"state_unrecognized","pid":412,"ms":5,"by":["pid","path"],"received":1,"turned_off":true},"interface":{"via":"springboard","orientation":"landscape_right"},"front":"unknown","problem":"state_unrecognized"}"#
        );
        assert!(!answered);
        for (state, shown) in [
            ("running", r#""state":"running","#),
            (
                "0123456789abcdef0123456789abcdef01234567",
                r#""state":"withheld","#,
            ),
            (
                "",
                r#"{"via":"notifications","problem":"state_unrecognized","pid""#,
            ),
        ] {
            let (_, stated, app_state) = listen_to(&[(5, own(state))], Ended::Heard);
            assert_eq!(
                stated,
                Stated::Unread(Problem::StateUnrecognized),
                "{state}"
            );
            let text = serde_json::to_string(&app_state).expect("a member serializes");
            assert!(text.contains(shown), "{state}: {text}");
        }

        // The channel refused, the request not written, a read that failed.
        for (listened, problem, member) in [
            (
                Err((Problem::ChannelRefused, ErrorKind::Other)),
                Problem::ChannelRefused,
                r#"{"via":"notifications","problem":"channel_refused","error_kind":"other"}"#,
            ),
            (
                Err((
                    Problem::NotificationsEnableFailed,
                    ErrorKind::ConnectionFailed,
                )),
                Problem::NotificationsEnableFailed,
                r#"{"via":"notifications","problem":"notifications_enable_failed","error_kind":"connection_failed"}"#,
            ),
            (
                Ok(Listened {
                    ended: Ended::ReadFailed(ErrorKind::ConnectionFailed),
                    waited: Duration::from_millis(40),
                    turned_off: false,
                    off_error_kind: Some(ErrorKind::ConnectionFailed),
                }),
                Problem::NotificationsReadFailed,
                r#"{"via":"notifications","problem":"notifications_read_failed","error_kind":"connection_failed","received":0,"turned_off":false}"#,
            ),
        ] {
            let (stated, app_state) = notices::stated(Heard::default(), listened);
            assert_eq!(stated, Stated::Unread(problem));
            assert_eq!(
                serde_json::to_string(&app_state).expect("a member serializes"),
                member
            );
            let (text, answered) = line(stated, app_state, Orientation::LandscapeRight);
            assert!(text.ends_with(&format!(
                r#""front":"unknown","problem":"{}"}}"#,
                serde_json::to_value(problem)
                    .expect("a word serializes")
                    .as_str()
                    .expect("a word")
            )));
            assert!(!answered, "{text}");
            // An orientation of the other shape decides all the same.
            assert_eq!(
                judge(landscape, Told::Runs(stated), Ok(Orientation::Portrait)),
                Judged::not_in_front(Mismatch::OrientationDiffers)
            );
        }

        // Two of its own given in turn: the later tells.
        let (ends, stated, app_state) = listen_to(
            &[(3, own("Suspended")), (5, elsewhere()), (9, own("Running"))],
            Ended::Heard,
        );
        assert_eq!((ends, stated), (vec![true, false, true], Stated::Running));
        let text = serde_json::to_string(&app_state).expect("a member serializes");
        assert_eq!(
            text,
            r#"{"via":"notifications","state":"Running","pid":412,"ms":9,"by":["pid","path"],"received":3,"turned_off":true}"#
        );
        others_absent(&text);
    }
}

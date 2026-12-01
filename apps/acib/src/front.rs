// SPDX-License-Identifier: AGPL-3.0-only

//! (ACIB-FRONT) `front` (board #479): whether one application is in front, as far as two reads of
//! one run tell (the design's way B). The application's own process runs, as `running` reads it
//! (the installation proxy's lookup of the one bundle, then the instruments server's list of
//! running processes, `matching.rs`); and the interface orientation the phone reports (the reader
//! `springboard` of `orientation`: a lockdown service, no tunnel) is of the shape of the frame
//! asked about (`--expect`). A read that disagrees answers `not_in_front`; when nothing read tells
//! either way, `unknown`; else `in_front`, which is no proof: another view of the same shape over
//! a running application (a system sheet, another application) reads the same (README). The pure
//! part is [`judge`] and [`answer`]; the run is [`front`]. `app-state-probe` (`notices.rs`) takes
//! the same steps up to the look ([`looked`]).
//!
//! Nothing here changes the phone: the lookup, the list and the orientation are reads. Of the
//! phone's lists nothing leaves this module but what `running` answers of the one bundle.

use crate::answer::{
    Candidate, CommandName, ErrorKind, Expected, Failure, Front, FrontAnswer, Line, Mismatch,
    Orientation, Presence, Problem, Reader, Running, Stage,
};
use crate::args::Target;
use crate::bridge::{self, Context, Instruments, LookedUp};
use crate::matching::Installation;
use idevice::pairing_file::PairingFile;
use idevice::tcp::handle::AdapterHandle;
use idevice::usbmuxd::UsbmuxdDevice;

/// What the look of [`looked`] tells of the application itself, by this program's own reading.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Told {
    /// The installation proxy's lookup does not hold the bundle.
    NotInstalled,
    /// The list locates processes: whether the application itself has one.
    Runs(bool),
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

impl Seen {
    /// What it tells of the application itself.
    pub fn told(&self) -> Told {
        match self {
            Self::NotInstalled => Told::NotInstalled,
            Self::Unread(problem) => Told::Unread(*problem),
            Self::Listed(listed) => Told::Runs(listed.runs),
        }
    }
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

/// The answer of `front` asked about a frame of the shape `expect`, from what the look told
/// (`told`) and the orientation the phone reported, or the word of its read's failure
/// (`interface`). A read that disagrees decides, the first in this order: the bundle not
/// installed, the list locating processes and none of the application itself (`not_running`), the
/// orientation of the other shape (`orientation_differs`; a read of the list that failed does not
/// stop it deciding). Both reads agreeing (the application runs, the orientation is of the shape)
/// is `in_front`. Else `unknown`, for the word of the look that told nothing, or, the application
/// running, of the orientation's read that failed, or `orientation_unknown` when the phone
/// reported the orientation unknown.
pub fn judge(expect: Expected, told: Told, interface: Result<Orientation, Problem>) -> Judged {
    let fits = interface
        .ok()
        .and_then(|orientation| expect.fits(orientation));
    match (told, fits) {
        (Told::NotInstalled, _) => Judged::not_in_front(Mismatch::NotInstalled),
        (Told::Runs(false), _) => Judged::not_in_front(Mismatch::NotRunning),
        (_, Some(false)) => Judged::not_in_front(Mismatch::OrientationDiffers),
        (Told::Runs(true), Some(true)) => Judged {
            front: FrontAnswer::InFront,
            mismatch: None,
            problem: None,
        },
        (Told::Unread(problem), _) => Judged::unknown(problem),
        (Told::Runs(true), None) => Judged::unknown(match interface {
            Err(problem) => problem,
            Ok(_) => Problem::OrientationUnknown,
        }),
    }
}

/// The line of `front` on `device` for `bundle` and `expect`: what the look read (`running`, as
/// `running` answers it), the reader's answer (`interface`, none when the orientation was not
/// read) and the answer `judged`.
pub fn answer(
    device: u32,
    bundle: &str,
    expect: Expected,
    running: Running,
    interface: Option<Candidate>,
    judged: Judged,
) -> Line {
    Line::Front(Front {
        command: CommandName::Front,
        device,
        bundle: bundle.to_owned(),
        expect,
        process: Presence::of(running),
        interface,
        front: judged.front,
        mismatch: judged.mismatch,
        problem: judged.problem,
        stage_ms: None,
    })
}

/// `front`, read-only: the steps of `running` ([`looked`]); then, unless the bundle is not
/// installed (which decides, and no orientation is read), the interface orientation
/// (`interface_orientation`), read by the reader `springboard` within the command's deadline (one
/// the deadline cuts is that reader's `deadline_passed`, as `orientation` answers it, and the
/// look is kept); then the answer ([`judge`]). The connection the list was read on is held, unused,
/// until the command ends.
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
    let told = seen.told();
    if told == Told::NotInstalled {
        let judged = Judged::not_in_front(Mismatch::NotInstalled);
        return Ok(answer(
            device.device_id,
            bundle,
            expect,
            running,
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

    /// The bundle the tests ask about.
    const BUNDLE: &str = "com.example.app";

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
    /// own process is listed and the phone reports an orientation of the shape asked about
    /// (`landscape_right` and `landscape_left` are `landscape`, `portrait_upside_down` is
    /// `portrait`). `not_in_front` (status 0), with the read that disagrees: the bundle not
    /// installed (no orientation read), the list locating processes and none of the application
    /// itself, the orientation of the other shape (a list that could not be read does not stop
    /// that deciding). `unknown` (status 1), with the cause and nothing disagreeing: the phone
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
        // Each case: what the look read and told, the orientation's read, the line, its status.
        let cases = [
            // in_front
            (
                asked().installed().found(look(&[412], &[])),
                Told::Runs(true),
                Ok(Orientation::LandscapeRight),
                r#"{"command":"front","device":3,"bundle":"com.example.app","expect":"landscape","process":{"installed":true,"running":true,"pids":[412],"extension_pids":[],"located":180,"application_located":"directly_inside"},"interface":{"via":"springboard","orientation":"landscape_right"},"front":"in_front"}"#,
                true,
            ),
            (
                asked().installed().found(look(&[412], &[530])),
                Told::Runs(true),
                Ok(Orientation::LandscapeLeft),
                r#"{"command":"front","device":3,"bundle":"com.example.app","expect":"landscape","process":{"installed":true,"running":true,"pids":[412],"extension_pids":[530],"located":180,"application_located":"directly_inside"},"interface":{"via":"springboard","orientation":"landscape_left"},"front":"in_front"}"#,
                true,
            ),
            // not_in_front
            (
                asked().installed().found(look(&[], &[530])),
                Told::Runs(false),
                Ok(Orientation::LandscapeRight),
                r#"{"command":"front","device":3,"bundle":"com.example.app","expect":"landscape","process":{"installed":true,"running":false,"pids":[],"extension_pids":[530],"located":180},"interface":{"via":"springboard","orientation":"landscape_right"},"front":"not_in_front","mismatch":"not_running"}"#,
                true,
            ),
            (
                asked().installed().found(look(&[412], &[])),
                Told::Runs(true),
                Ok(Orientation::Portrait),
                r#"{"command":"front","device":3,"bundle":"com.example.app","expect":"landscape","process":{"installed":true,"running":true,"pids":[412],"extension_pids":[],"located":180,"application_located":"directly_inside"},"interface":{"via":"springboard","orientation":"portrait"},"front":"not_in_front","mismatch":"orientation_differs"}"#,
                true,
            ),
            (
                list_failed.clone(),
                Told::Unread(Problem::ProcessListFailed),
                Ok(Orientation::PortraitUpsideDown),
                r#"{"command":"front","device":3,"bundle":"com.example.app","expect":"landscape","process":{"installed":true,"problem":"process_list_failed","error_kind":"connection_failed"},"interface":{"via":"springboard","orientation":"portrait_upside_down"},"front":"not_in_front","mismatch":"orientation_differs"}"#,
                true,
            ),
            // unknown
            (
                asked().installed().found(look(&[412], &[])),
                Told::Runs(true),
                Ok(Orientation::Unknown),
                r#"{"command":"front","device":3,"bundle":"com.example.app","expect":"landscape","process":{"installed":true,"running":true,"pids":[412],"extension_pids":[],"located":180,"application_located":"directly_inside"},"interface":{"via":"springboard","orientation":"unknown"},"front":"unknown","problem":"orientation_unknown"}"#,
                false,
            ),
            (
                asked().installed().found(look(&[412], &[])),
                Told::Runs(true),
                Err(unread_orientation),
                r#"{"command":"front","device":3,"bundle":"com.example.app","expect":"landscape","process":{"installed":true,"running":true,"pids":[412],"extension_pids":[],"located":180,"application_located":"directly_inside"},"interface":{"via":"springboard","problem":"orientation_failed","error":"unexpected response from device: missing interfaceOrientation in response"},"front":"unknown","problem":"orientation_failed"}"#,
                false,
            ),
            (
                list_failed,
                Told::Unread(Problem::ProcessListFailed),
                Ok(Orientation::LandscapeRight),
                r#"{"command":"front","device":3,"bundle":"com.example.app","expect":"landscape","process":{"installed":true,"problem":"process_list_failed","error_kind":"connection_failed"},"interface":{"via":"springboard","orientation":"landscape_right"},"front":"unknown","problem":"process_list_failed"}"#,
                false,
            ),
            (
                asked().installed().found(Look::default()),
                Told::Unread(Problem::ProcessPathsUnreadable),
                Ok(Orientation::LandscapeRight),
                r#"{"command":"front","device":3,"bundle":"com.example.app","expect":"landscape","process":{"installed":true,"problem":"process_paths_unreadable"},"interface":{"via":"springboard","orientation":"landscape_right"},"front":"unknown","problem":"process_paths_unreadable"}"#,
                false,
            ),
        ];
        for (running, told, orientation, text, answered) in cases {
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
            let line = answer(3, BUNDLE, landscape, running, interface, judged);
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
                judge(portrait, Told::Runs(true), Ok(orientation)).front,
                front,
                "{orientation:?}"
            );
        }
    }
}

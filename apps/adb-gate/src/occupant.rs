// SPDX-License-Identifier: AGPL-3.0-only

//! Who stands on a port, and the case in which the gate ends another program's process to have its own.
//! The only other one is `elsewhere.rs`'s: another program's adb server on another port.
//!
//! This one (the owner's ruling of 12-27: another program's adb server may not push the shared one
//! out) is an adb server on adb's own port that is not the real one. Two servers would take the phones
//! on USB from each other, so one the protected adb started there is no exception: whoever uses that
//! adb reaches the real server through the gate. It is narrow on purpose, since a process that was
//! ended cannot be brought back. A gate whose mode is `off`, which is a person's word that it be switched
//! off, ends nothing at all. Otherwise all of it has to be known:
//!
//! - exactly one process listens where a client of adb's own port arrives, and the file it runs is the
//!   protected adb or named as adb's is;
//! - it is not the real server. That is told by who listens on the server's port, never by the file:
//!   another process that runs the protected adb, or nobody, so that there is no real server. One
//!   process on both ports is the real server, with a forward of adb's own port. Where nobody can say
//!   who listens there, or another program does, the server on adb's own port may be in use;
//! - its adb is not the one another installation of this software has: `tools\platform-tools\adb.exe`
//!   below a folder with a build's manifests, with the bytes they list for it, and not below the
//!   gate's own installation. Every other adb is another program's, with the protected one's bytes too;
//! - the same program's server was not ended [`OFTEN`] times within [`WITHIN`] already.
//!
//! All but the last, the mode too, is looked at again while the process is held (`Machine::end`). Where
//! any of it is missing nothing is ended, and it is said who stands there.

use crate::judge::Mode;
use crate::peer::{Known, Machine, NotEnded, RunningProcess, is_adb};
use actingcommand_adb_gate_link::{AdbGateTrouble, Trouble, installation_by_place};
use actingcommand_host_metrics::LoopbackListener;
use std::path::{Path, PathBuf};
use std::time::Duration;

/// How often one program's server is ended within [`WITHIN`]. One that comes back more often is
/// started again by something, which ending it does not stop: it is left and said, and the gate tries
/// again once the first of these is longer ago.
const OFTEN: usize = 3;
const WITHIN: Duration = Duration::from_secs(10 * 60);

/// Who listens where a connection to one port of 127.0.0.1 arrives.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Occupant {
    Nobody,
    /// The process runs the protected adb.
    ProtectedAdb(u32, RunningProcess),
    /// It runs another adb.
    OtherAdb(u32, RunningProcess),
    /// It runs a program that is no adb.
    NoAdb(u32, RunningProcess),
    /// Nobody can say: which process as far as it is known, and the system's number.
    Untold(Option<u32>, Option<u32>),
}

/// Looks at `port`. The process is read between two looks at who listens, so that its id was no
/// other's meanwhile.
pub(crate) fn occupant(machine: &dyn Machine, known: &Known, port: u16) -> Occupant {
    let id = match machine.listener(port) {
        Ok(LoopbackListener::Nobody) => return Occupant::Nobody,
        Ok(LoopbackListener::Several) => return Occupant::Untold(None, None),
        Ok(LoopbackListener::Process(id)) => id,
        Err(error) => return Occupant::Untold(None, Some(error)),
    };
    let untold = Occupant::Untold(Some(id), None);
    let Some(process) = machine.process(id) else {
        return untold;
    };
    if machine.listener(port) != Ok(LoopbackListener::Process(id)) {
        return untold;
    }
    // Without both files nobody can say that the one is not the other.
    let (Some(file), Some(protected)) = (
        machine.resolved(&process.image),
        machine.resolved(&known.protected.path),
    ) else {
        return untold;
    };
    if file == protected {
        Occupant::ProtectedAdb(id, process)
    } else if is_adb(&file) {
        Occupant::OtherAdb(id, process)
    } else {
        Occupant::NoAdb(id, process)
    }
}

/// The servers this gate ended within the last [`WITHIN`]: the program each ran, and when, on a clock
/// that only goes on.
#[derive(Debug, Default)]
pub(crate) struct Closes(Vec<(PathBuf, Duration)>);

impl Closes {
    fn too_many(&mut self, program: &Path, now: Duration) -> bool {
        self.0.retain(|(_, at)| now.saturating_sub(*at) < WITHIN);
        self.0
            .iter()
            .filter(|(closed, _)| closed == program)
            .count()
            >= OFTEN
    }
}

/// What became of whoever stood on adb's own port.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Cleared {
    /// Nobody listens there.
    Free,
    /// An adb server that was not the real one did and was ended.
    Ended(u32, RunningProcess),
    /// It stands there still.
    Left(Trouble),
}

/// Clears `port`, adb's own, of an adb server that is not the real one, whose port is `server_port`,
/// and of nothing else; under the `mode` `off` of nothing. `now` is the time of `closes`.
pub(crate) fn clear(
    machine: &dyn Machine,
    known: &Known,
    (port, server_port): (u16, u16),
    mode: &dyn Fn() -> Mode,
    closes: &mut Closes,
    now: Duration,
) -> Cleared {
    let (id, process) = match beside_the_server(machine, known, (port, server_port)) {
        Ok(beside) => beside,
        Err(None) => return Cleared::Free,
        Err(Some(trouble)) => return Cleared::Left(trouble),
    };
    if mode() == Mode::Off {
        return Cleared::Left(about(AdbGateTrouble::PortModeOff, id, &process));
    }
    if closes.too_many(&process.image, now) {
        return Cleared::Left(about(AdbGateTrouble::PortKeepsComing, id, &process));
    }
    let still = || {
        mode() != Mode::Off
            && beside_the_server(machine, known, (port, server_port))
                .is_ok_and(|(again, same)| again == id && same == process)
    };
    match machine.end(id, &still) {
        Ok(()) => {
            closes.0.push((process.image.clone(), now));
            Cleared::Ended(id, process)
        }
        // It ended by itself, and its port is free with it.
        Err(NotEnded::Gone) => Cleared::Free,
        Err(NotEnded::Changed) => Cleared::Left(about(AdbGateTrouble::PortUntold, id, &process)),
        Err(NotEnded::Refused(error)) => Cleared::Left(
            about(AdbGateTrouble::PortCloseRefused, id, &process).with_os_error(Some(error)),
        ),
    }
}

/// The process on `port`, adb's own, when it is an adb server that is not the real one and may be ended;
/// otherwise what stands there, `None` when nobody.
fn beside_the_server(
    machine: &dyn Machine,
    known: &Known,
    (port, server_port): (u16, u16),
) -> Result<(u32, RunningProcess), Option<Trouble>> {
    let (id, process, protected) = match occupant(machine, known, port) {
        Occupant::Nobody => return Err(None),
        Occupant::ProtectedAdb(id, process) => (id, process, true),
        Occupant::OtherAdb(id, process) => (id, process, false),
        Occupant::NoAdb(id, process) => {
            return Err(Some(about(AdbGateTrouble::PortOtherProgram, id, &process)));
        }
        Occupant::Untold(id, error) => {
            return Err(Some(untold(AdbGateTrouble::PortUntold, id, error)));
        }
    };
    let left = |kind| Err(Some(about(kind, id, &process)));
    match occupant(machine, known, server_port) {
        Occupant::ProtectedAdb(server, _)
        | Occupant::OtherAdb(server, _)
        | Occupant::NoAdb(server, _)
        | Occupant::Untold(Some(server), _)
            if server == id =>
        {
            return left(AdbGateTrouble::PortTheServer);
        }
        Occupant::Nobody | Occupant::ProtectedAdb(..) => {}
        Occupant::OtherAdb(..) | Occupant::NoAdb(..) | Occupant::Untold(..) => {
            return left(AdbGateTrouble::PortServerUntold);
        }
    }
    if !protected {
        match of_another_installation(machine, known, &process.image) {
            Some(false) => {}
            Some(true) => return left(AdbGateTrouble::PortOtherInstallation),
            None => return left(AdbGateTrouble::PortUntold),
        }
    }
    Ok((id, process))
}

/// Whether the adb at `image`, which is not the protected one, is the very one another installation of
/// this software has: at the place of an installation's adb, with the bytes that installation lists for
/// it. The protected one's bytes at any other place, an adb put elsewhere in an installation, the
/// gate's own among them, and one whose installation lists other bytes or none that can be read are no
/// installation's. `None` when the file at an installation's place cannot be read.
pub(crate) fn of_another_installation(
    machine: &dyn Machine,
    known: &Known,
    image: &Path,
) -> Option<bool> {
    let adb = machine.resolved(image)?;
    let protected = machine.resolved(&known.protected.path)?;
    let Some(root) = installation_by_place(&adb) else {
        return Some(false);
    };
    if installation_by_place(&protected).is_some_and(|own| root.starts_with(own)) {
        return Some(false);
    }
    match machine.listed_adb(root) {
        Some(listed) => Some(machine.digest(&adb)? == listed),
        None => Some(false),
    }
}

pub(crate) fn about(kind: AdbGateTrouble, id: u32, process: &RunningProcess) -> Trouble {
    Trouble::of(kind)
        .with_process(id)
        .with_program(&process.image)
}

/// Who keeps a second server from being started while the gate does not have `port`, adb's own: an adb
/// server there, or whoever nobody can tell, which may be one.
pub(crate) fn withholds_a_server(
    machine: &dyn Machine,
    known: &Known,
    port: u16,
) -> Option<Trouble> {
    match occupant(machine, known, port) {
        Occupant::Nobody | Occupant::NoAdb(..) => None,
        Occupant::ProtectedAdb(id, process) | Occupant::OtherAdb(id, process) => {
            Some(about(AdbGateTrouble::ServerWithheld, id, &process))
        }
        Occupant::Untold(id, error) => Some(untold(AdbGateTrouble::ServerWithheld, id, error)),
    }
}

/// What nobody can say of a port: `kind`, with the process and the system's number as far as known.
pub(crate) fn untold(kind: AdbGateTrouble, id: Option<u32>, error: Option<u32>) -> Trouble {
    let trouble = Trouble::of(kind).with_os_error(error);
    match id {
        Some(id) => trouble.with_process(id),
        None => trouble,
    }
}

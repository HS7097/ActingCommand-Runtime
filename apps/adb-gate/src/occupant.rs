// SPDX-License-Identifier: AGPL-3.0-only

//! Who stands on a port, and the one case in which the gate ends another program's process.
//!
//! That case (the owner's ruling of 12-27: another program's adb server may not push the shared one
//! out) is narrow on purpose, since a process that was ended cannot be brought back. All of it has to
//! be known: exactly one process listens where a client of adb's own port arrives; the file it runs is
//! named as adb's is; and that file is not the protected adb. What it is, is looked at again while
//! the process is held (`Machine::end`). Where anything of it is missing, and where the program is
//! no adb or is the protected one, nothing is ended and it is said who stands there.

use crate::peer::{Known, Machine, NotEnded, RunningProcess, is_adb};
use actingcommand_adb_gate_link::{AdbGateTrouble, Trouble};
use actingcommand_host_metrics::LoopbackListener;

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

/// What became of whoever stood on adb's own port.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Cleared {
    /// Nobody listens there.
    Free,
    /// Another adb's server did and was ended.
    Ended(u32, RunningProcess),
    /// It stands there still.
    Left(Trouble),
}

/// Clears `port`, adb's own, of another adb's server, and of nothing else.
pub(crate) fn clear(machine: &dyn Machine, known: &Known, port: u16) -> Cleared {
    let about = |kind, id, process: &RunningProcess| {
        Trouble::of(kind)
            .with_process(id)
            .with_program(&process.image)
    };
    Cleared::Left(match occupant(machine, known, port) {
        Occupant::Nobody => return Cleared::Free,
        Occupant::OtherAdb(id, process) => match machine.end(id, &process, port) {
            Ok(()) => return Cleared::Ended(id, process),
            Err(NotEnded::Changed) => about(AdbGateTrouble::PortUntold, id, &process),
            Err(NotEnded::Refused(error)) => {
                about(AdbGateTrouble::PortCloseRefused, id, &process).with_os_error(Some(error))
            }
        },
        Occupant::ProtectedAdb(id, process) => {
            about(AdbGateTrouble::PortProtectedAdb, id, &process)
        }
        Occupant::NoAdb(id, process) => about(AdbGateTrouble::PortOtherProgram, id, &process),
        Occupant::Untold(id, error) => untold(AdbGateTrouble::PortUntold, id, error),
    })
}

/// What nobody can say of a port: `kind`, with the process and the system's number as far as known.
pub(crate) fn untold(kind: AdbGateTrouble, id: Option<u32>, error: Option<u32>) -> Trouble {
    let trouble = Trouble::of(kind).with_os_error(error);
    match id {
        Some(id) => trouble.with_process(id),
        None => trouble,
    }
}

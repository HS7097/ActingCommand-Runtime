// SPDX-License-Identifier: AGPL-3.0-only

//! What the external steps that run now lend their programs (since 0.12.198;
//! `contracts/linear-steps.md`, "External steps", "The adb gate"). The Runtime tells each loan before the
//! step's program starts, on a line of the control channel of its own (`control.rs`), and the loan lasts
//! as long as that line: it ends with the step, with the Runtime however that ends, and with the gate.
//!
//! Which program is a step's is told by the job it runs in (`peer.rs`), whether or not there is a loan:
//! one of a step without a loan reaches no device at all, rather than another one than it was lent.
//! Whether a request is within the loan is the table's to say that the adb guard goes by too
//! (`actingcommand_contract::adb_lent`).

use crate::peer::Machine;
use actingcommand_contract::adb_lent::{LentDevice, LentRequest, held, plain_end};
use actingcommand_contract::external_adb::AdbRefusal;
use std::collections::{BTreeMap, BTreeSet};
use std::io::{self, Read, Write};
use std::net::{Ipv4Addr, TcpStream};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, Weak};
use std::time::Duration;

/// How long the adb server has to give a list.
const LIST: Duration = Duration::from_secs(5);
/// The longest answer of the server's that is read whole: a list, or what became of a port forward.
pub(crate) const LONGEST_ANSWER: u64 = 1024 * 1024;

/// What one step lends its program.
#[derive(Debug)]
pub(crate) struct Loan {
    /// The one device; none where the program is to reach none by adb.
    device: Option<String>,
    /// The local ends of the port forwards the step's program made through the gate.
    made: Mutex<BTreeSet<String>>,
}

/// What is done with the server's answer to a request that a loan let through.
#[derive(Debug)]
pub(crate) enum Narrowed {
    /// Of a list the rows of `device` alone are handed on.
    Rows { device: String },
    /// The port forward it made with the local end `local` is noted as the step's.
    Forward { loan: Weak<Loan>, local: String },
}

impl Loan {
    fn made(&self) -> MutexGuard<'_, BTreeSet<String>> {
        self.made.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The step's program made the port forward with the local end `local`.
    pub(crate) fn note(&self, local: String) {
        self.made().insert(local);
    }

    /// Whether `request` is within the loan, where the server is reached by `server_ports`, its own
    /// first; `chosen` where the connection chose the lent device before it. What is done with its
    /// answer, where it does not go back as it is.
    pub(crate) fn judge(
        self: &Arc<Self>,
        machine: &dyn Machine,
        server_ports: [u16; 2],
        request: &[u8],
        chosen: bool,
    ) -> Result<Option<Narrowed>, AdbRefusal> {
        let device = self.device.as_ref().ok_or(AdbRefusal::DeviceNotLent)?;
        let lent = LentDevice {
            name: device,
            server_ports: &server_ports,
        };
        match lent.judge(request, chosen)? {
            LentRequest::Passes => Ok(None),
            LentRequest::OwnRows => Ok(Some(Narrowed::Rows {
                device: device.clone(),
            })),
            LentRequest::ForwardMade(local) => {
                if !may_forward(machine, server_ports[0], device, &local, false) {
                    return Err(AdbRefusal::DeviceNotLent);
                }
                let loan = Arc::downgrade(self);
                Ok(Some(Narrowed::Forward { loan, local }))
            }
            LentRequest::ForwardRemoved(local) => {
                if !self.made().contains(&local)
                    || !may_forward(machine, server_ports[0], device, &local, true)
                {
                    return Err(AdbRefusal::DeviceNotLent);
                }
                Ok(None)
            }
        }
    }
}

/// A direct client's forward can affect an existing binding even when the request names a different
/// device. Use the loan table's parser for the local end and check its actual owner as well.
pub(crate) fn forward_for(
    machine: &dyn Machine,
    server_ports: [u16; 2],
    request: &[u8],
    device: &str,
    chosen: bool,
) -> bool {
    let target = LentDevice {
        name: device,
        server_ports: &server_ports,
    };
    match target.judge(request, chosen) {
        Ok(LentRequest::ForwardMade(local)) => {
            may_forward(machine, server_ports[0], device, &local, false)
        }
        Ok(LentRequest::ForwardRemoved(local)) => {
            may_forward(machine, server_ports[0], device, &local, true)
        }
        _ => false,
    }
}

/// Making a forward needs a free end or the same holder. Removing one needs that holder.
/// Neither an unreadable list nor a malformed row proves an end is free.
fn may_forward(machine: &dyn Machine, port: u16, device: &str, local: &str, remove: bool) -> bool {
    let Some(rows) = machine.forwards(port) else {
        return false;
    };
    let Ok(list) = std::str::from_utf8(&rows) else {
        return false;
    };
    list.lines().all(|row| {
        let mut parts = row.split_ascii_whitespace();
        (0..3).all(|_| parts.next().is_some_and(plain_end)) && parts.next().is_none()
    }) && !held(&rows, local, |holder| holder != device)
        && (!remove || held(&rows, local, |holder| holder == device))
}

/// The loans there are, by the number of the step's job. A line of the control channel holds each; here
/// they are only known.
#[derive(Default)]
pub(crate) struct Loans(Mutex<BTreeMap<u32, Vec<Weak<Loan>>>>);

impl Loans {
    fn known(&self) -> MutexGuard<'_, BTreeMap<u32, Vec<Weak<Loan>>>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The step in the job `job` lends `device`, or nothing, for as long as what is given is held.
    pub(crate) fn lend(&self, job: u32, device: Option<String>) -> Arc<Loan> {
        let loan = Arc::new(Loan {
            device,
            made: Mutex::default(),
        });
        let mut known = self.known();
        let of_the_job = known.entry(job).or_default();
        of_the_job.retain(|loan| loan.strong_count() > 0);
        of_the_job.push(Arc::downgrade(&loan));
        loan
    }

    /// What the step in the job `job` lends; one that is gone where nobody says, and where two are
    /// said, the one of a step that has just ended beside that of the next, until it is one again.
    pub(crate) fn of(&self, job: u32) -> Weak<Loan> {
        let known = self.known();
        let mut alive = known
            .get(&job)
            .into_iter()
            .flatten()
            .filter(|loan| loan.strong_count() > 0);
        match (alive.next(), alive.next()) {
            (Some(loan), None) => Weak::clone(loan),
            _ => Weak::new(),
        }
    }
}

/// The requests for two of adb's lists: of port forwards, and of devices.
pub(crate) const FORWARDS: &str = "host:list-forward";
pub(crate) const DEVICES: &str = "host:devices";

/// The rows of the list `request` asks for, asked of the server on `server_port` of this machine now;
/// `None` where it answers something else.
pub(crate) fn list(server_port: u16, request: &str) -> io::Result<Option<Vec<u8>>> {
    let mut server = TcpStream::connect_timeout(&(Ipv4Addr::LOCALHOST, server_port).into(), LIST)?;
    server.set_read_timeout(Some(LIST))?;
    server.set_write_timeout(Some(LIST))?;
    server.write_all(format!("{:04x}{request}", request.len()).as_bytes())?;
    let mut answer = Vec::new();
    read_list(&mut server, &mut answer)?;
    Ok(listed(&answer).map(<[u8]>::to_vec))
}

/// Reads an answer of the server's that is a list, `OKAY`, its length and its rows, from its beginning to
/// its end and not further; of any other what there is.
pub(crate) fn read_list(server: &mut impl Read, answer: &mut Vec<u8>) -> io::Result<()> {
    answer.resize(ROWS, 0);
    server.read_exact(answer)?;
    let rest = match length(answer) {
        Some(length) if answer.starts_with(b"OKAY") => length as u64,
        _ => LONGEST_ANSWER,
    };
    server.take(rest).read_to_end(answer).map(|_| ())
}

/// Where the rows of a list begin: behind `OKAY` and their length.
const ROWS: usize = 8;

/// The length a list says its rows have.
fn length(answer: &[u8]) -> Option<usize> {
    let digits = std::str::from_utf8(answer.get(4..ROWS)?).ok()?;
    usize::from_str_radix(digits, 16).ok()
}

/// The rows of `answer`, a list read whole; `None` for any other answer.
pub(crate) fn listed(answer: &[u8]) -> Option<&[u8]> {
    let rows = answer
        .strip_prefix(b"OKAY")
        .and_then(|_| answer.get(ROWS..))?;
    (length(answer) == Some(rows.len())).then_some(rows)
}

// SPDX-License-Identifier: AGPL-3.0-only

//! Taking the place of the gate that stands: an earlier build's after an update, or one with another
//! server behind it. The earlier gate stops listening and ends every connection it has, since the
//! system gives the port to nobody while one of them lasts; this gate then takes the port and says so,
//! and the earlier one ends. When it cannot take the port in time it goes away without a word, and the
//! earlier one stands again. The adb server is not touched: this gate takes it on as it is.
//!
//! And telling the gate that stands to leave without one in its place ([`dismiss`]), for a person who
//! moves the server's port, changes the adb or removes the installation: with the gate gone nothing
//! starts the server again that they end next.

use crate::listen::alone_on;
use actingcommand_adb_gate_link::{Answer, Ask, GateStart, Line, Mode, Status, Unanswered};
use std::fmt;
use std::io;
use std::net::TcpListener;
use std::thread;
use std::time::{Duration, Instant};

const ANSWER: Duration = Duration::from_secs(2);
/// How long the earlier gate has to leave the port.
const LEAVING: Duration = Duration::from_secs(5);
/// How long this gate tries to take it then.
const TAKING: Duration = Duration::from_secs(2);
/// How long the earlier gate has to end.
const ENDING: Duration = Duration::from_secs(5);
/// How long a gate that is told to leave has to say so: it waits for a start of the adb server that is
/// under way, which has 30 s.
const LAST_START: Duration = Duration::from_secs(40);
const LOOK: Duration = Duration::from_millis(10);

/// What became of the gate that stood.
pub(crate) enum Relieved {
    /// It is this very gate, started before; there is nothing to do.
    TheSame,
    /// It ended. The port, when it had it, the mode it judged by, and which process it was, where it
    /// could say so.
    Ended {
        listener: Option<TcpListener>,
        mode: Mode,
        process_id: Option<u32>,
    },
}

/// Why its place could not be taken; it stands.
#[derive(Debug)]
pub(crate) enum Unrelieved {
    /// It does not answer, or what it says is nothing this gate knows.
    Unanswered(Unanswered),
    /// Another gate is taking its place.
    Busy,
    /// The system did not give the port in time.
    Port(io::Error),
    /// It said that it leaves and still runs.
    Stays,
}

impl fmt::Display for Unrelieved {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unanswered(Unanswered::Refused(error)) => write!(
                formatter,
                "the channel of the gate that stands is not opened to this user, os error {error}"
            ),
            Self::Unanswered(_) => formatter.write_str("the gate that stands does not answer"),
            Self::Busy => formatter.write_str("another gate is taking the place of the one there"),
            Self::Port(error) => write!(
                formatter,
                "the gate that stood left the port and the system did not give it: {error}"
            ),
            Self::Stays => formatter.write_str("the gate said that it leaves and still runs"),
        }
    }
}

/// Takes the place of the gate on the port of `own`, the start of this one.
pub(crate) fn relieve(own: &GateStart) -> Result<Relieved, Unrelieved> {
    let within = |time: Duration| Instant::now() + time;
    let mut line = Line::open(own.port, within(ANSWER)).map_err(Unrelieved::Unanswered)?;
    // An earlier build may say more or less of itself than this one knows; it leaves all the same.
    let process_id = match line.ask(Ask::Status, within(ANSWER)) {
        Ok(Answer::Status(status)) if own.is(&status) => return Ok(Relieved::TheSame),
        Ok(Answer::Status(status)) => Some(status.process_id),
        Ok(_) | Err(Unanswered::Garbled) => None,
        Err(unanswered) => return Err(Unrelieved::Unanswered(unanswered)),
    };
    let (mode, stood) = match line.ask(Ask::HandOver, within(LEAVING)) {
        Ok(Answer::HandedOver { mode, stood }) => (mode, stood),
        Ok(Answer::Busy) => return Err(Unrelieved::Busy),
        Ok(_) => return Err(Unrelieved::Unanswered(Unanswered::Garbled)),
        Err(unanswered) => return Err(Unrelieved::Unanswered(unanswered)),
    };
    // A gate that did not have the port leaves it to whoever has; this one looks after that itself.
    let listener = if stood {
        Some(take(own.port, within(TAKING)).map_err(Unrelieved::Port)?)
    } else {
        None
    };
    line.say(&Ask::Taken)
        .map_err(|_| Unrelieved::Unanswered(Unanswered::Silent))?;
    line.ends(Some(within(ENDING)));
    Ok(Relieved::Ended {
        listener,
        mode,
        process_id,
    })
}

/// Has the gate on `port` leave; what it said of itself last, once it is gone. `None` when none stands
/// there.
pub(crate) fn dismiss(port: u16) -> Result<Option<Status>, Unrelieved> {
    let within = |time: Duration| Instant::now() + time;
    let mut line = match Line::open(port, within(ANSWER)) {
        Ok(line) => line,
        Err(Unanswered::Nobody) => return Ok(None),
        Err(unanswered) => return Err(Unrelieved::Unanswered(unanswered)),
    };
    let last = match line.ask(Ask::Leave, within(LAST_START)) {
        Ok(Answer::Leaving(last)) => *last,
        Ok(Answer::Busy) => return Err(Unrelieved::Busy),
        Ok(_) => return Err(Unrelieved::Unanswered(Unanswered::Garbled)),
        Err(unanswered) => return Err(Unrelieved::Unanswered(unanswered)),
    };
    if line.ends(Some(within(ENDING))) {
        Ok(Some(last))
    } else {
        Err(Unrelieved::Stays)
    }
}

fn take(port: u16, until: Instant) -> io::Result<TcpListener> {
    loop {
        match alone_on(port) {
            Err(_) if Instant::now() < until => thread::sleep(LOOK),
            taken => return taken,
        }
    }
}

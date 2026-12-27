// SPDX-License-Identifier: AGPL-3.0-only

//! The gate's judgment of one request: who asks (`peer.rs`) and what is asked
//! (`actingcommand_contract::adb_request`, the classification the adb guard judges by too).
//!
//! What touches the whole server is refused to everyone, in every mode, the protected adb's own
//! request among them; so is what is no request of adb's protocol. Of the rest, a program that
//! passes may ask everything, and any other nothing: refused under `enforce`, let through and
//! counted as one that would be refused under `observe`, let through without a look under `off`.

use crate::arguments::Settings;
use crate::peer::{Connection, Known, Machine, Peer, Standing, Untold, Unusable, tell, unusable};
use crate::record::{FirstRefusal, Judged, Records, Said, Times};
use actingcommand_contract::adb_request::{AdbRequestClass, request_class};
use std::fmt;
use std::net::{Ipv4Addr, SocketAddrV4};
use std::sync::{Mutex, MutexGuard, PoisonError};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Mode {
    /// Refuses who does not pass.
    Enforce,
    /// Lets everyone through and counts who would be refused.
    Observe,
    /// Lets everyone through.
    Off,
}

impl Mode {
    const ALL: [Self; 3] = [Self::Enforce, Self::Observe, Self::Off];

    const fn word(self) -> &'static str {
        match self {
            Self::Enforce => "enforce",
            Self::Observe => "observe",
            Self::Off => "off",
        }
    }

    pub(crate) fn named(word: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|mode| mode.word() == word)
    }
}

impl fmt::Display for Mode {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.word())
    }
}

/// Why a request is refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Refusal {
    /// It touches the server every device is reached through.
    WholeServer,
    /// It is no request of adb's protocol, so nobody can say what it asks.
    NoRequest,
    /// An adb that is not the protected one asks, and the protected one is there to be used.
    OtherAdb,
    /// An adb asks while none passes as the protected one, for what is wrong with that one's file.
    NoProtectedAdb(Unusable),
    /// The adb server itself asks.
    TheServer,
    /// A program that is not on the list asks.
    NotListed,
    /// Nobody can say who asks.
    Untold(Untold),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Judgment {
    Allowed,
    /// Let through, since the mode only observes.
    WouldRefuse(Refusal),
    Refused(Refusal),
}

/// One connection to the gate, as its judgments need it: who is on the other end, told when the gate
/// takes the connection and the same for every judgment, and whether a device was chosen. Under `off`
/// nobody is looked at then; who is on the other end is told at the first judgment that asks for it.
pub(crate) struct Caller {
    connection: Connection,
    peer: Option<Peer>,
    chose_a_device: bool,
}

impl Caller {
    /// The server took this connection's choice of a device.
    pub(crate) fn chose(&mut self) {
        self.chose_a_device = true;
    }
}

/// The time of a record, in milliseconds of the Unix time.
pub(crate) type Clock = Box<dyn Fn() -> u64 + Send + Sync>;

/// Where the gate says what it says of its judgments at once.
pub(crate) type Notice = Box<dyn Fn(&Said) + Send + Sync>;

pub(crate) struct Gate {
    known: Known,
    /// The port the gate stands on.
    port: u16,
    server_port: u16,
    mode: Mutex<Mode>,
    machine: Box<dyn Machine>,
    clock: Clock,
    notice: Notice,
    records: Mutex<Records>,
}

impl Gate {
    /// The gate `settings` names, standing on `port`.
    pub(crate) fn new(
        settings: Settings,
        port: u16,
        machine: Box<dyn Machine>,
        clock: Clock,
        notice: Notice,
    ) -> Self {
        Self {
            known: settings.known,
            port,
            server_port: settings.server_port,
            mode: Mutex::new(settings.mode),
            machine,
            clock,
            notice,
            records: Mutex::default(),
        }
    }

    pub(crate) fn server_port(&self) -> u16 {
        self.server_port
    }

    pub(crate) fn mode(&self) -> Mode {
        *self.mode.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// From now on every request is judged by `mode`, those of the connections there are already
    /// too. The next slice's control channel calls it; nothing does yet.
    #[cfg_attr(not(test), allow(dead_code))]
    pub(crate) fn set_mode(&self, mode: Mode) {
        *self.mode.lock().unwrap_or_else(PoisonError::into_inner) = mode;
    }

    /// What was judged so far, a row for each program, class, device or none, and judgment, but for
    /// [`Self::rest`]. The next slice hands it on; nothing reads it yet.
    #[cfg_attr(not(test), allow(dead_code))]
    pub(crate) fn rows(&self) -> Vec<(Judged, Times)> {
        self.records().rows()
    }

    /// What was judged once the rows were full and has none of its own, for the next slice as
    /// [`Self::rows`].
    #[cfg_attr(not(test), allow(dead_code))]
    pub(crate) fn rest(&self) -> Option<Times> {
        self.records().rest()
    }

    /// The first refusal of every program for every reason so far, for the next slice as
    /// [`Self::rows`].
    #[cfg_attr(not(test), allow(dead_code))]
    pub(crate) fn refused(&self) -> Vec<FirstRefusal> {
        self.records().refused()
    }

    fn records(&self) -> MutexGuard<'_, Records> {
        self.records.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Why nobody passes as the protected adb now; `None` when it is there as expected.
    pub(crate) fn no_protected_adb(&self) -> Option<Refusal> {
        unusable(self.machine.as_ref(), &self.known.protected).map(Refusal::NoProtectedAdb)
    }

    /// The connection the gate took from `client` at `accepted_at`, a moment ago: a client that only
    /// says something and ends may be gone by the time its request is read.
    pub(crate) fn caller(&self, client: SocketAddrV4, accepted_at: u64) -> Caller {
        let connection = Connection {
            client,
            gate: SocketAddrV4::new(Ipv4Addr::LOCALHOST, self.port),
            accepted_at,
        };
        Caller {
            connection,
            peer: (self.mode() != Mode::Off).then(|| self.tell(&connection)),
            chose_a_device: false,
        }
    }

    fn tell(&self, connection: &Connection) -> Peer {
        tell(
            self.machine.as_ref(),
            &self.known,
            self.server_port,
            connection,
        )
    }

    /// Judges `request`, the next one of `caller` without its length; `None` for bytes that are no
    /// request. Every request of a connection comes here, the one behind a choice of a device as
    /// the first.
    pub(crate) fn judge(
        &self,
        caller: &mut Caller,
        request: Option<&[u8]>,
    ) -> (AdbRequestClass, Judgment) {
        // The gate's own port leads to the server too.
        let class = request.map_or(AdbRequestClass::Unrecognised, |request| {
            request_class(request, &[self.server_port, self.port])
        });
        let to_everyone = match (request, class) {
            (None, _) => Some(Refusal::NoRequest),
            (_, AdbRequestClass::WholeServer) => Some(Refusal::WholeServer),
            _ => None,
        };
        let mode = self.mode();
        if mode == Mode::Off && to_everyone.is_none() {
            return (class, Judgment::Allowed);
        }
        let peer = caller
            .peer
            .get_or_insert_with(|| self.tell(&caller.connection));
        let judgment = match (to_everyone, refusal_of(peer.standing), mode) {
            (Some(refusal), _, _) | (None, Some(refusal), Mode::Enforce) => {
                Judgment::Refused(refusal)
            }
            (None, Some(refusal), _) => Judgment::WouldRefuse(refusal),
            (None, None, _) => Judgment::Allowed,
        };
        let judged = Judged {
            program: peer.program.clone(),
            class,
            for_a_device: caller.chose_a_device
                || request.is_some_and(|request| names_a_device(request, class)),
            judgment,
        };
        self.record(judged);
        (class, judgment)
    }

    fn record(&self, judged: Judged) {
        let at_ms = (self.clock)();
        let refused = match judged.judgment {
            Judgment::Refused(refusal) => Some(FirstRefusal {
                program: judged.program.clone(),
                class: judged.class,
                refusal,
                at_ms,
                advice: self.advice(refusal),
            }),
            Judgment::Allowed | Judgment::WouldRefuse(_) => None,
        };
        let news = {
            let mut records = self.records();
            let full = records.count(judged, at_ms);
            [refused.and_then(|refused| records.first(refused)), full]
        };
        for said in news.iter().flatten() {
            (self.notice)(said);
        }
    }

    /// One line for a person: why, and what lets the program through where something does. It is the
    /// refused program's answer too.
    pub(crate) fn advice(&self, refusal: Refusal) -> String {
        let protected = self.known.protected.path.display();
        match refusal {
            Refusal::WholeServer => {
                "it would stop, empty or take over the adb server every program of this machine \
                 shares, which nobody may"
                    .to_owned()
            }
            Refusal::NoRequest => "it is no request of adb's protocol".to_owned(),
            Refusal::OtherAdb => {
                format!("this machine's adb server takes one adb alone; use {protected}")
            }
            Refusal::NoProtectedAdb(Unusable::Missing) => format!(
                "this machine's adb server takes one adb alone, {protected}, and that file is not \
                 there or cannot be read; no adb passes until it is back"
            ),
            Refusal::NoProtectedAdb(Unusable::OtherBytes) => format!(
                "this machine's adb server takes one adb alone, {protected}, and the file there is \
                 not the expected one, of SHA-256 {}; no adb passes until the file or what the gate \
                 expects is put right",
                self.known.protected.digest
            ),
            Refusal::TheServer => "the adb server itself asks, which it does for a device with a \
                                   way back to this port; a device does not reach the adb server"
                .to_owned(),
            Refusal::NotListed => format!(
                "a program that speaks to the adb server itself has to be on the gate's list, by \
                 its path and SHA-256; or let it use {protected}"
            ),
            Refusal::Untold(untold) => {
                format!("the program that asks could not be told: {untold}")
            }
        }
    }
}

/// Why who is on the other end does not pass; `None` for one that does.
fn refusal_of(standing: Standing) -> Option<Refusal> {
    match standing {
        Standing::Protected | Standing::Listed => None,
        Standing::OtherAdb => Some(Refusal::OtherAdb),
        Standing::NoProtectedAdb(unusable) => Some(Refusal::NoProtectedAdb(unusable)),
        Standing::TheServer => Some(Refusal::TheServer),
        Standing::NotListed => Some(Refusal::NotListed),
        Standing::Untold(untold) => Some(Refusal::Untold(untold)),
    }
}

/// Whether `request`, of the class `class`, is for a device though the connection chose none.
fn names_a_device(request: &[u8], class: AdbRequestClass) -> bool {
    !request.starts_with(b"host:")
        || matches!(
            class,
            AdbRequestClass::Choice | AdbRequestClass::Connection | AdbRequestClass::Forward
        )
}

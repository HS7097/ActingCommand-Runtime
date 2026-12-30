// SPDX-License-Identifier: AGPL-3.0-only

//! One connection to the gate, from its first request to its end, on a thread of its own.
//!
//! Who is on the other end is told first, before anything is read. A request is four hexadecimal
//! digits, its length, and the text. Each one is read whole and judged before a byte of it goes to
//! the real server. One that chooses a device is answered by the server and followed by the next
//! request on the same connection, which is judged as the first was. Any other is the connection's
//! last: behind a service of a device the bytes go both ways as they come, each side's end passed on
//! to the other; behind a request to the server itself only the server speaks, so what a client
//! sends there is taken and goes nowhere, and no request can follow unjudged. Of two answers to the
//! program of an external step more is made (since 0.12.198): a list has the rows of the lent device
//! alone, and a port forward it made is noted as the step's ([`narrow`]).

use crate::connections::{Connections, Held};
use crate::judge::{Gate, Judgment};
use crate::loans::{LONGEST_ANSWER, Narrowed, listed, read_list};
use crate::say;
use actingcommand_contract::adb_lent::{made_end, own_rows};
use actingcommand_contract::adb_request::{AdbRequestClass, transport_id_follows};
use std::fmt;
use std::io::{self, ErrorKind, Read, Write};
use std::net::{Ipv4Addr, Shutdown, SocketAddr, TcpStream};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

/// How long a refused client may take to read its answer and end the connection.
const PARTING: Duration = Duration::from_secs(2);

/// How much of a stream is passed on at once.
const CHUNK: usize = 64 * 1024;

/// What the server's answers begin with when it takes a request.
const OKAY: &[u8; 4] = b"OKAY";

/// How many bytes the number of a transport has.
const TRANSPORT_ID: usize = 8;

/// What went wrong on the gate's own side of a connection. A client that ends is none.
struct Trouble {
    doing: &'static str,
    error: io::Error,
}

impl fmt::Display for Trouble {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "could not {}: {}", self.doing, self.error)
    }
}

/// Serves `client`, which the gate took from `address` at `accepted_at`; its connection to the server
/// is one of `connections` too.
pub(crate) fn serve(
    gate: &Gate,
    connections: &Arc<Connections>,
    client: &TcpStream,
    address: SocketAddr,
    accepted_at: u64,
) {
    if let Err(trouble) = converse(gate, connections, client, address, accepted_at) {
        say(&trouble.to_string());
    }
}

fn converse(
    gate: &Gate,
    connections: &Arc<Connections>,
    client: &TcpStream,
    address: SocketAddr,
    accepted_at: u64,
) -> Result<(), Trouble> {
    let SocketAddr::V4(address) = address else {
        // The gate listens on an IPv4 address alone.
        return Ok(());
    };
    let mut caller = gate.caller(address, accepted_at);
    // adb's messages are small and each waits for the other side's.
    client.set_nodelay(true).map_err(|error| Trouble {
        doing: "set up a connection",
        error,
    })?;
    let mut chosen: Option<Held> = None;
    loop {
        let frame = match read_frame(client) {
            Frame::Whole(frame) => Some(frame),
            Frame::NoRequest => None,
            Frame::Ended => return Ok(()),
        };
        let request = frame.as_deref().map(|frame| &frame[LENGTH..]);
        let (class, judgment) = gate.judge(&mut caller, request);
        let frame = match (judgment, frame) {
            (Judgment::Refused(refusal), _) => {
                drop(chosen);
                fail(client, &format!("refused: {}", gate.advice(refusal)));
                return Ok(());
            }
            (Judgment::Allowed | Judgment::WouldRefuse(_), Some(frame)) => frame,
            // What is no request is refused in every mode.
            (Judgment::Allowed | Judgment::WouldRefuse(_), None) => return Ok(()),
        };
        let server = match chosen.take() {
            Some(server) => server,
            None => match connections.hold(reach_server(gate, client)?) {
                Some(server) => server,
                // The gate leaves its port to another one and ended this connection too.
                None => return Ok(()),
            },
        };
        if let Err(error) = (&*server).write_all(&frame) {
            fail(client, "the adb server ended the connection");
            return Err(Trouble {
                doing: "hand a request to the adb server",
                error,
            });
        }
        if let Some(narrowed) = caller.narrowed() {
            return narrow(client, &server, narrowed);
        }
        if class != AdbRequestClass::Choice {
            let both_ways = matches!(
                class,
                AdbRequestClass::DeviceService | AdbRequestClass::DeviceMode
            );
            return relay(client, &server, both_ways);
        }
        if !choice_taken(client, &server, transport_id_follows(&frame[LENGTH..])) {
            return relay(client, &server, false);
        }
        caller.chose(&frame[LENGTH..]);
        chosen = Some(server);
    }
}

/// How many bytes say the length of a request.
const LENGTH: usize = 4;

enum Frame {
    /// A request with its length before it, as it came.
    Whole(Vec<u8>),
    /// Bytes that are no request.
    NoRequest,
    /// The client ended before a whole request came.
    Ended,
}

fn read_frame(mut client: &TcpStream) -> Frame {
    let mut length = [0; LENGTH];
    if client.read_exact(&mut length).is_err() {
        return Frame::Ended;
    }
    let digits = length.iter().try_fold(0_usize, |value, byte| {
        let digit = char::from(*byte).to_digit(16)?;
        Some(value * 16 + digit as usize)
    });
    let Some(size) = digits.filter(|size| *size > 0) else {
        return Frame::NoRequest;
    };
    let mut frame = length.to_vec();
    frame.resize(LENGTH + size, 0);
    if client.read_exact(&mut frame[LENGTH..]).is_err() {
        return Frame::Ended;
    }
    Frame::Whole(frame)
}

/// A connection to the real server; without one the client is told so, which keeps an adb from
/// starting a server of its own.
fn reach_server(gate: &Gate, client: &TcpStream) -> Result<TcpStream, Trouble> {
    let port = gate.server_port();
    TcpStream::connect((Ipv4Addr::LOCALHOST, port))
        .and_then(|server| server.set_nodelay(true).map(|()| server))
        .map_err(|error| {
            fail(
                client,
                &format!("the adb server on port {port} of this machine cannot be reached"),
            );
            Trouble {
                doing: "reach the adb server",
                error,
            }
        })
}

/// Passes on the server's answer to a choice of a device; whether it took the choice, so that the
/// next request may come. Whatever else it answers is only begun here.
fn choice_taken(mut client: &TcpStream, mut server: &TcpStream, id_follows: bool) -> bool {
    let mut answer = vec![0; OKAY.len()];
    if server.read_exact(&mut answer).is_err() {
        return false;
    }
    let taken = answer == OKAY;
    if taken && id_follows {
        answer.resize(OKAY.len() + TRANSPORT_ID, 0);
        if server.read_exact(&mut answer[OKAY.len()..]).is_err() {
            return false;
        }
    }
    // A client that is gone is found at its next request.
    client.write_all(&answer).is_ok() && taken
}

/// Reads the server's whole answer to a request of an external step's program and hands on what of it is
/// the step's; it is the connection's last. A list that does not read as one is not handed on, since it
/// may name any device.
fn narrow(
    mut client: &TcpStream,
    mut server: &TcpStream,
    narrowed: Narrowed,
) -> Result<(), Trouble> {
    let mut answer = Vec::new();
    let read = match &narrowed {
        Narrowed::Rows { .. } => read_list(&mut server, &mut answer),
        Narrowed::Forward { .. } => server
            .take(LONGEST_ANSWER)
            .read_to_end(&mut answer)
            .map(|_| ()),
    };
    if let Err(error) = read {
        fail(client, "the adb server ended the connection");
        return Err(Trouble {
            doing: "read an answer of the adb server",
            error,
        });
    }
    match narrowed {
        Narrowed::Rows { device } => {
            if let Some(rows) = listed(&answer) {
                let own = own_rows(rows, &device);
                answer = format!("OKAY{:04x}", own.len()).into_bytes();
                answer.extend_from_slice(&own);
            } else if answer.starts_with(OKAY) {
                fail(client, "the adb server's list cannot be read");
                return Ok(());
            }
        }
        Narrowed::Forward { loan, local } => {
            // The server took the request and made the forward, and says the port it bound where it did.
            if let Some(told) = answer.strip_prefix(b"OKAYOKAY")
                && let Some(loan) = loan.upgrade()
            {
                loan.note(made_end(&local, told.get(LENGTH..).unwrap_or_default()));
            }
        }
    }
    // A client that is gone takes nothing; the relay finds that too.
    let _ = client.write_all(&answer);
    relay(client, server, false)
}

/// Passes on what the server says to the client and, `both_ways`, what the client says to the
/// server, until both ended.
fn relay(client: &TcpStream, server: &TcpStream, both_ways: bool) -> Result<(), Trouble> {
    thread::scope(|scope| {
        thread::Builder::new()
            .name("adb-gate-relay".to_owned())
            .spawn_scoped(scope, || pass_on(client, server, both_ways))
            .map_err(|error| Trouble {
                doing: "start a thread for a connection",
                error,
            })?;
        pass_on(server, client, true);
        Ok(())
    })
}

/// Reads `from` to its end and, while `passing`, writes what it says to `to`; then ends `to` as
/// `from` ended. Once `to` takes nothing any more the rest is read all the same: ending `from` here
/// would cut off what is still on its way back to it.
///
/// An end that cannot be passed on is of a side that is gone, which the other direction finds too.
fn pass_on(mut from: &TcpStream, mut to: &TcpStream, mut passing: bool) {
    let mut chunk = vec![0; CHUNK];
    loop {
        match from.read(&mut chunk) {
            Ok(0) => {
                let _ = to.shutdown(Shutdown::Write);
                return;
            }
            Ok(read) => passing = passing && to.write_all(&chunk[..read]).is_ok(),
            Err(error) if error.kind() == ErrorKind::Interrupted => {}
            Err(_) => {
                let _ = to.shutdown(Shutdown::Both);
                return;
            }
        }
    }
}

/// Answers `client` in adb's own form of a failure, which its adb prints, and ends the connection.
/// What the client still sends is read for a moment first: a socket closed over unread bytes takes
/// the answer back. A client that is gone gets none; its refusal is counted all the same.
fn fail(mut client: &TcpStream, why: &str) {
    let text = format!("ActingCommand adb gate: {why}");
    // The length has four digits; no text here comes near it but by a path.
    let text = &text.as_bytes()[..text.len().min(0xffff)];
    let mut answer = format!("FAIL{:04x}", text.len()).into_bytes();
    answer.extend_from_slice(text);
    let told = client
        .write_all(&answer)
        .and_then(|()| client.shutdown(Shutdown::Write))
        .and_then(|()| client.set_read_timeout(Some(PARTING)));
    if told.is_err() {
        return;
    }
    let until = Instant::now() + PARTING;
    let mut rest = [0; 4096];
    while Instant::now() < until && client.read(&mut rest).is_ok_and(|read| read > 0) {}
}

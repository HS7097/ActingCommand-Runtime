// SPDX-License-Identifier: AGPL-3.0-only

//! Since 0.12.195 (`contracts/runtime-config.md`, "The adb gate"): the gate itself, started on a port
//! the system chose, between this test and a socket of the test's own that stands for the real adb
//! server. The test speaks adb's protocol itself, and the gate tells who asks as it always does, by
//! the system: this very test program, which a test makes the protected adb, a program on the list
//! or neither. Each gate looks for other programs' adb servers below an empty folder of its own
//! (`support/mod.rs`). No adb runs, and no device and no adb server is reached.

#![cfg(windows)]

mod support;

use sha2::{Digest, Sha256};
use std::fs;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{Shutdown, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Child, Stdio};
use std::sync::mpsc::{self, Receiver};
use std::thread;
use std::time::Duration;
use support::{gate_command, gate_program};
use tempfile::TempDir;

/// How long a test waits at most for what has to come.
const WAIT: Duration = Duration::from_secs(60);

/// This program, whose connections the gate judges.
fn this_program() -> PathBuf {
    std::env::current_exe().expect("this test program")
}

fn sha256(path: &Path) -> String {
    Sha256::digest(fs::read(path).expect("a program's file"))
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

/// What stands for the real adb server: each connection the gate makes, in order.
struct Server {
    port: u16,
    connections: Receiver<TcpStream>,
    /// The process that listens on `port` where it is not this one.
    _process: Option<RunningGate>,
}

impl Server {
    /// A server in a process of its own, as adb's is: the gate refuses the process that listens on
    /// the server's port, and this program is the client. That process is a second gate, with the
    /// gate under test as its protected program, which hands on to this program what that gate sends.
    fn new() -> Self {
        let here = Self::in_this_process();
        let process = RunningGate::new(
            &here,
            gate_program(),
            &["--mode".to_owned(), "off".to_owned()],
        );
        Self {
            port: process.port,
            connections: here.connections,
            _process: Some(process),
        }
    }

    /// A server whose port this very program listens on.
    fn in_this_process() -> Self {
        let listener = TcpListener::bind(("127.0.0.1", 0)).expect("a local listener");
        let port = listener.local_addr().expect("its address").port();
        let (sender, connections) = mpsc::channel();
        thread::spawn(move || {
            while let Ok((connection, _)) = listener.accept() {
                if sender.send(connection).is_err() {
                    return;
                }
            }
        });
        Self {
            port,
            connections,
            _process: None,
        }
    }

    /// The next connection the gate made.
    fn reached(&self) -> TcpStream {
        bounded(
            self.connections
                .recv_timeout(WAIT)
                .expect("the gate reaches the server"),
        )
    }
}

/// `stream`, whose reads and writes fail rather than wait for ever.
fn bounded(stream: TcpStream) -> TcpStream {
    stream
        .set_read_timeout(Some(WAIT))
        .and_then(|()| stream.set_write_timeout(Some(WAIT)))
        .expect("a bound for its waits");
    stream
}

struct RunningGate {
    child: Child,
    port: u16,
    /// The folder it looks below, which nobody puts anything in; it goes after the gate.
    _folder: TempDir,
}

impl RunningGate {
    /// A gate before `server` that enforces unless `more` says otherwise; its protected adb is the
    /// program at `protected`.
    fn new(server: &Server, protected: &Path, more: &[String]) -> Self {
        let folder = tempfile::tempdir().expect("a folder");
        let mut child = gate_command(gate_program(), (0, server.port), &folder)
            .arg("--protected-adb")
            .arg(protected)
            .args(["--protected-sha256", &sha256(protected)])
            .args(more)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .expect("the gate starts");
        let mut line = String::new();
        BufReader::new(child.stdout.take().expect("its standard output"))
            .read_line(&mut line)
            .expect("the gate's first line");
        let port = line
            .split_once("listening on 127.0.0.1:")
            .and_then(|(_, rest)| rest.split_once(','))
            .and_then(|(port, _)| port.parse().ok());
        let Some(port) = port else {
            let _ = child.kill();
            panic!("no port in {line:?}; {}", said(child));
        };
        Self {
            child,
            port,
            _folder: folder,
        }
    }

    fn connect(&self) -> TcpStream {
        bounded(TcpStream::connect(("127.0.0.1", self.port)).expect("the gate listens"))
    }
}

impl Drop for RunningGate {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// What a gate that is being ended said on standard error.
fn said(mut child: Child) -> String {
    let mut text = String::new();
    child
        .stderr
        .take()
        .expect("its standard error")
        .read_to_string(&mut text)
        .expect("text");
    child.wait().expect("the gate ends");
    text
}

/// `request` as adb sends it: its length in four hexadecimal digits before it.
fn framed(request: &str) -> Vec<u8> {
    format!("{:04x}{request}", request.len()).into_bytes()
}

fn send(mut stream: &TcpStream, bytes: &[u8]) {
    stream.write_all(bytes).expect("the other side takes it");
}

/// The next bytes of `stream`, as many as `expected` has, are `expected`.
#[track_caller]
fn receives(mut stream: &TcpStream, expected: &[u8]) {
    let mut bytes = vec![0; expected.len()];
    stream.read_exact(&mut bytes).expect("the bytes come");
    assert_eq!(bytes, expected);
}

/// Everything `stream` still says until it ends.
fn rest(mut stream: &TcpStream) -> Vec<u8> {
    let mut bytes = Vec::new();
    stream.read_to_end(&mut bytes).expect("the stream ends");
    bytes
}

/// What a refusal says, from adb's own form of a failure.
fn failure(stream: &TcpStream) -> String {
    let answer = String::from_utf8(rest(stream)).expect("text");
    let text = answer.strip_prefix("FAIL").expect("a failure");
    let (length, text) = text.split_at(4);
    assert_eq!(usize::from_str_radix(length, 16), Ok(text.len()));
    text.to_owned()
}

// What passes reaches the server byte for byte, and so does its answer: a request to the server
// itself; a choice of a device with the number that follows its answer, and behind it a service of
// that device, whose bytes go both ways, each side's end told to the other. The second request of
// a connection is judged as the first: the end of the server asked for behind a choice never
// reaches it. This program is the protected adb here, told by its file and SHA-256.
#[test]
fn what_passes_reaches_the_server_and_comes_back_byte_for_byte() {
    let server = Server::new();
    let gate = RunningGate::new(&server, &this_program(), &[]);

    let client = gate.connect();
    send(&client, &framed("host:devices"));
    let connection = server.reached();
    receives(&connection, &framed("host:devices"));
    let answer = b"OKAY000fSERIAL01\tdevice";
    send(&connection, answer);
    drop(connection);
    assert_eq!(rest(&client), answer);

    let client = gate.connect();
    let choice = framed("host:tport:serial:127.0.0.1:16384");
    let chosen = b"OKAY\x07\0\0\0\0\0\0\0";
    send(&client, &choice);
    let connection = server.reached();
    receives(&connection, &choice);
    send(&connection, chosen);
    receives(&client, chosen);
    let service = framed("shell,v2,raw:cat");
    send(&client, &service);
    receives(&connection, &service);
    send(&connection, b"OKAY");
    receives(&client, b"OKAY");
    // More than the sockets hold at once, every byte among them.
    let bytes = (0..=u8::MAX).cycle().take(3_000_000).collect::<Vec<_>>();
    thread::scope(|scope| {
        scope.spawn(|| {
            send(&client, &bytes);
            client.shutdown(Shutdown::Write).expect("the client's end");
        });
        assert!(rest(&connection) == bytes, "the client's bytes, to its end");
    });
    thread::scope(|scope| {
        scope.spawn(|| {
            send(&connection, &bytes);
            connection
                .shutdown(Shutdown::Write)
                .expect("the server's end");
        });
        assert!(rest(&client) == bytes, "the server's bytes, to its end");
    });

    let client = gate.connect();
    send(&client, &framed("host:transport-any"));
    let connection = server.reached();
    receives(&connection, &framed("host:transport-any"));
    send(&connection, b"OKAY");
    receives(&client, b"OKAY");
    send(&client, &framed("host:kill"));
    let text = failure(&client);
    assert!(text.contains("nobody may"), "{text}");
    assert_eq!(rest(&connection), b"", "nothing of it reaches the server");
}

// Connections do not hold each other up: while one waits for a server that does not answer, one
// client has not said anything yet, and one has a server that ended its half and still listens, a
// fourth is answered. The half that is open still carries what the client says, and the slow answer
// arrives once it comes. This program is on the gate's list here.
#[test]
fn a_slow_a_silent_and_a_half_closed_connection_hold_up_no_other() {
    let server = Server::new();
    let listed = format!(
        "{}={}",
        sha256(&this_program()),
        this_program().to_str().expect("a path in text")
    );
    let gate = RunningGate::new(&server, gate_program(), &["--allow".to_owned(), listed]);

    let slow = gate.connect();
    send(&slow, &framed("host:version"));
    let slow_server = server.reached();
    receives(&slow_server, &framed("host:version"));

    let silent = gate.connect();

    let half = gate.connect();
    send(&half, &framed("host:transport:SERIAL01"));
    let half_server = server.reached();
    receives(&half_server, &framed("host:transport:SERIAL01"));
    send(&half_server, b"OKAY");
    receives(&half, b"OKAY");
    send(&half, &framed("exec:made-up"));
    receives(&half_server, &framed("exec:made-up"));
    send(&half_server, b"OKAYdone");
    half_server
        .shutdown(Shutdown::Write)
        .expect("the server's half ends");
    assert_eq!(rest(&half), b"OKAYdone");

    let quick = gate.connect();
    send(&quick, &framed("host:host-features"));
    let quick_server = server.reached();
    receives(&quick_server, &framed("host:host-features"));
    send(&quick_server, b"OKAY0000");
    drop(quick_server);
    assert_eq!(rest(&quick), b"OKAY0000");

    send(&half, b"still said");
    drop(half);
    assert_eq!(rest(&half_server), b"still said");

    send(&slow_server, b"OKAY00040029");
    drop(slow_server);
    assert_eq!(rest(&slow), b"OKAY00040029");
    drop(silent);
}

// No Runtime answers for this device. A program that is neither the protected adb nor on the list
// is refused in adb's own form of a failure; nothing reaches the server. The first refusal, and
// only that, is one line on the gate's standard error, naming the program but not the device.
#[test]
fn a_program_on_no_list_is_refused_at_its_first_question() {
    let server = Server::new();
    let protected = gate_program();
    let mut gate = RunningGate::new(&server, protected, &[]);
    for _ in 0..2 {
        let client = gate.connect();
        send(&client, &framed("host:transport:SERIAL01"));
        let text = failure(&client);
        assert!(text.contains("refused"), "{text}");
        assert!(text.contains("managed by ActingCommand"), "{text}");
        assert!(!text.contains("SERIAL01"), "{text}");
    }
    assert!(server.connections.try_recv().is_err());

    gate.child.kill().expect("the gate ends");
    let mut text = String::new();
    gate.child
        .stderr
        .take()
        .expect("its standard error")
        .read_to_string(&mut text)
        .expect("text");
    let program = this_program();
    let name = program.file_name().expect("its name").to_string_lossy();
    assert_eq!(text.lines().count(), 1, "{text}");
    assert!(text.contains("refused") && text.contains(&*name), "{text}");
    assert!(!text.contains("SERIAL01"), "{text}");
}

// The adb server is no client of its own gate: the process that listens on the server's port is
// refused though it runs the protected adb, as a device's way back to the gate's port would have it
// ask. This program is both here, told by the system's own tables, and nothing of it reaches the
// server.
#[test]
fn the_process_that_listens_on_the_servers_port_is_refused_as_the_protected_adb_too() {
    let server = Server::in_this_process();
    let gate = RunningGate::new(&server, &this_program(), &[]);
    let client = gate.connect();
    send(&client, &framed("host:version"));
    let text = failure(&client);
    assert!(text.contains("the adb server itself asks"), "{text}");
    assert!(server.connections.try_recv().is_err());
}

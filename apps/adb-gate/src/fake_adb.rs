// SPDX-License-Identifier: AGPL-3.0-only

//! Test helper of `tests/post.rs`: stands for an adb, whose file a test copies under adb's own name.
//! Its `start-server` starts itself as a server and ends once that listens, as adb's does; its server
//! listens on the port `-L tcp:localhost:<port>` names, answers every request with `OKAY`, a question
//! for its version with a version too, and keeps each connection until the client ends it. Each start
//! of it is one line in the file `FAKE_ADB_NOTES` names: its words, then, after ` | `, the port and the
//! switch of adb's own variables. A server that starts while another of the same notes runs notes that
//! too, and one that is given the port `FAKE_ADB_ALSO` listens there beside its own, as adb's does for a
//! forward. A server ends when the listener on the port `FAKE_ADB_LEASH`, the test's, is gone, so that
//! none outlives the test. It is no adb: it reaches no device. Never shipped.

use std::fs::OpenOptions;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::os::windows::fs::OpenOptionsExt;
use std::os::windows::process::CommandExt;
use std::path::Path;
use std::process::{Command, ExitCode, Stdio};
use std::thread;
use std::time::Duration;

const DETACHED_PROCESS: u32 = 0x0000_0008;

fn variable(name: &str) -> String {
    std::env::var(name).unwrap_or_default()
}

fn note(line: &str) {
    OpenOptions::new()
        .append(true)
        .create(true)
        .open(variable("FAKE_ADB_NOTES"))
        .and_then(|mut notes| notes.write_all(format!("{line}\n").as_bytes()))
        .expect("a note");
}

fn main() -> ExitCode {
    let words = std::env::args().skip(1).collect::<Vec<_>>();
    note(&format!(
        "{} | {} {}",
        words.join(" "),
        variable("ANDROID_ADB_SERVER_PORT"),
        variable("ADB_REJECT_KILL_SERVER")
    ));
    let port = words
        .iter()
        .find_map(|word| word.strip_prefix("tcp:localhost:"))
        .and_then(|port| port.parse::<u16>().ok())
        .expect("a port to listen on");
    if words.last().is_some_and(|word| word == "start-server") {
        start_server(port)
    } else {
        serve(port)
    }
}

fn start_server(port: u16) -> ExitCode {
    Command::new(std::env::current_exe().expect("this program"))
        .args([
            "-L",
            &format!("tcp:localhost:{port}"),
            "fork-server",
            "server",
        ])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .creation_flags(DETACHED_PROCESS)
        .spawn()
        .map(drop)
        .expect("start the server");
    for _ in 0..3_000 {
        if TcpStream::connect(("127.0.0.1", port)).is_ok() {
            return ExitCode::SUCCESS;
        }
        thread::sleep(Duration::from_millis(10));
    }
    ExitCode::FAILURE
}

fn serve(port: u16) -> ExitCode {
    let leash = variable("FAKE_ADB_LEASH").parse::<u16>().expect("a leash");
    let mut leash = TcpStream::connect(("127.0.0.1", leash)).expect("the test is there");
    thread::spawn(move || {
        // Nothing is ever said on it.
        let _ = leash.read(&mut [0]);
        std::process::exit(0);
    });
    // The system lets the file go with the process that holds it, however that ends.
    let alone = OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(false)
        .share_mode(0)
        .open(Path::new(&variable("FAKE_ADB_NOTES")).with_extension("server"));
    if alone.is_err() {
        note("a server beside another");
    }
    if let Ok(also) = variable("FAKE_ADB_ALSO").parse::<u16>() {
        let also = TcpListener::bind(("127.0.0.1", also)).expect("the other port");
        thread::spawn(move || take_from(&also));
    }
    take_from(&TcpListener::bind(("127.0.0.1", port)).expect("the server's port"));
    drop(alone);
    ExitCode::SUCCESS
}

fn take_from(listener: &TcpListener) {
    for client in listener.incoming().flatten() {
        thread::spawn(move || answer(client));
    }
}

fn answer(mut client: TcpStream) {
    loop {
        let mut length = [0; 4];
        if client.read_exact(&mut length).is_err() {
            return;
        }
        let length = std::str::from_utf8(&length)
            .ok()
            .and_then(|digits| usize::from_str_radix(digits, 16).ok())
            .expect("a length");
        let mut request = vec![0; length];
        client.read_exact(&mut request).expect("a request");
        if request == b"host:version" {
            // The client reads to the end of the answer.
            let _ = client.write_all(b"OKAY00040029");
            return;
        }
        if client.write_all(b"OKAY").is_err() {
            return;
        }
    }
}

// SPDX-License-Identifier: AGPL-3.0-only

//! Test helper of `tests/post.rs`: stands for an adb, whose file a test copies under adb's own name.
//! Its `start-server` starts itself as a server and ends once that listens, as adb's does; its server
//! listens on the port `-L tcp:localhost:<port>` names, answers every request with `OKAY`, a question
//! for its version, a list or a port forward made with what adb's says of it too (`whole_answer`), and
//! keeps each other connection until the client ends it. As a client, `ask <port> <request>...`, it asks
//! each request on a connection of its own and prints a line with what it is answered, from a job of its
//! own below the one it was started in, as programs have that end their children with them. As whoever keeps
//! a gate, `start-a-gate <kept|let-go> ...`, it starts the gate itself by `GateStart::start` from a job of
//! its own that lets no process leave it, or does, prints whether the system refused one that was to leave
//! and the gate's process, and ends that whole job, itself in it. Each other start of it is one line in the
//! file `FAKE_ADB_NOTES` names: its words, then, after ` | `, the port and the switch of adb's own
//! variables. A server that starts while another of the same notes runs notes that too, and one that is
//! given the port `FAKE_ADB_ALSO` listens there beside its own, as adb's does for a forward. A server ends
//! when the listener on the port `FAKE_ADB_LEASH`, the test's, is gone, so that none outlives the test. It
//! is no adb: it reaches no device. Never shipped.

use actingcommand_adb_gate_link::{AllowedProgram, GateStart, Mode, Rules};
use actingcommand_contract::adb_child::DEFAULT_ADB_SERVER_PORT;
use std::fs::OpenOptions;
use std::io::{self, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::os::windows::fs::OpenOptionsExt;
use std::os::windows::process::CommandExt;
use std::path::Path;
use std::process::{Command, ExitCode, Stdio};
use std::thread;
use std::time::Duration;
use windows_sys::Win32::Foundation::HANDLE;

const DETACHED_PROCESS: u32 = 0x0000_0008;
const CREATE_BREAKAWAY_FROM_JOB: u32 = 0x0100_0000;

/// The word this program does nothing for.
const NOTHING: &str = "nothing";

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
    if let [ask, port, requests @ ..] = words.as_slice()
        && ask == "ask"
    {
        let port = port.parse().expect("a port to ask on");
        enter_a_job(false);
        for request in requests {
            println!("{}", asked(port, request));
        }
        return ExitCode::SUCCESS;
    }
    if let [start, job, install_root, gate @ ..] = words.as_slice()
        && start == "start-a-gate"
    {
        return start_a_gate(job == "let-go", Path::new(install_root), gate);
    }
    if words == [NOTHING] {
        return ExitCode::SUCCESS;
    }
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

/// Puts this process into a new job, which the system nests in the one it runs in, if any. It `lets_go` of a
/// process that is started to leave it, or has the system refuse that one, whatever the jobs around it say.
fn enter_a_job(lets_go: bool) -> HANDLE {
    use std::ptr::null;
    use windows_sys::Win32::System::JobObjects::{
        AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_BREAKAWAY_OK,
        JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JobObjectExtendedLimitInformation,
        SetInformationJobObject,
    };
    use windows_sys::Win32::System::Threading::GetCurrentProcess;
    // SAFETY: no security attributes and no name: a new, unnamed job, kept to the end of the process.
    let job = unsafe { CreateJobObjectW(null(), null()) };
    assert!(!job.is_null(), "a job");
    if lets_go {
        let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
        limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_BREAKAWAY_OK;
        // SAFETY: a live job handle and a structure of the size given.
        let set = unsafe {
            SetInformationJobObject(
                job,
                JobObjectExtendedLimitInformation,
                (&raw const limits).cast(),
                size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
            )
        };
        assert_ne!(set, 0, "it lets processes go");
    }
    // SAFETY: a live job handle and this process's pseudo handle.
    let entered = unsafe { AssignProcessToJobObject(job, GetCurrentProcess()) };
    assert_ne!(entered, 0, "this process is in it");
    job
}

/// Starts the gate of the installation at `install_root` as whoever keeps one does, from a job that
/// `lets_go` of processes or not. `gate` is its program, its port, the server's port, the protected adb and
/// that one's SHA-256; it is to observe and to let one more program of the installation pass. Prints the
/// system's number for a process that was to leave the job, 0 for one that did, and the gate's process, and
/// ends the job, which is this program's end too.
fn start_a_gate(lets_go: bool, install_root: &Path, gate: &[String]) -> ExitCode {
    use windows_sys::Win32::System::JobObjects::TerminateJobObject;
    let [program, port, server_port, adb, sha256] = gate else {
        panic!("which gate: {gate:?}");
    };
    // Adb's own port is somebody's on the machine a test runs on.
    let [port, server_port] = [port, server_port].map(|port| {
        let port = port.parse::<u16>().expect("a port");
        assert_ne!(port, DEFAULT_ADB_SERVER_PORT, "a gate of a test's");
        port
    });
    let gate = GateStart {
        program: program.into(),
        // The gate reads its own file; this is for whoever compares the two.
        program_sha256: String::new(),
        port,
        server_port,
        protected_adb: adb.into(),
        protected_sha256: sha256.clone(),
    };
    let rules = Rules {
        mode: Mode::Observe,
        check_device_registration: false,
        allow: vec![AllowedProgram {
            program: install_root.join("speaker.exe"),
            sha256: sha256.clone(),
        }],
    };
    // The gate outlives this program and is to hold nothing of it, as those that keep one see to.
    let kept = actingcommand_host_metrics::standard_handles::clear_all_own_inheritance();
    assert!(kept.is_empty(), "{kept:?}");
    let job = enter_a_job(lets_go);
    let refused = leave_the_job().map_or_else(
        |error| error.raw_os_error().expect("the system's number"),
        |()| 0,
    );
    let process_id = gate
        .start(install_root, &rules)
        .unwrap_or_else(|not_started| panic!("{not_started}"));
    println!("{refused} {process_id}");
    // SAFETY: a live job handle, which its maker may do everything with.
    let ended = unsafe { TerminateJobObject(job, 0) };
    assert_ne!(ended, 0, "the job is ended");
    thread::sleep(Duration::from_secs(60));
    ExitCode::FAILURE
}

/// Starts this program to do nothing, outside the job this process is in.
fn leave_the_job() -> io::Result<()> {
    Command::new(std::env::current_exe().expect("this program"))
        .arg(NOTHING)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .creation_flags(CREATE_BREAKAWAY_FROM_JOB)
        .status()
        .map(drop)
}

/// What is answered to `request` on `port`, on one line: all of it, but `OKAY` alone where the connection
/// goes on behind that.
fn asked(port: u16, request: &str) -> String {
    let mut stream = TcpStream::connect(("127.0.0.1", port)).expect("somebody listens");
    stream
        .set_read_timeout(Some(Duration::from_secs(60)))
        .expect("a bound for its reads");
    stream
        .write_all(format!("{:04x}{request}", request.len()).as_bytes())
        .expect("it is taken");
    let mut answer = vec![0; 4];
    stream.read_exact(&mut answer).expect("an answer");
    if answer != b"OKAY" || whole_answer(request).is_some() {
        stream.read_to_end(&mut answer).expect("the answer ends");
    }
    String::from_utf8_lossy(&answer).replace('\n', "|")
}

/// The answer to `request` where the server ends the connection behind it, as adb's does; `None` where the
/// connection goes on.
fn whole_answer(request: &str) -> Option<String> {
    let list = |rows: &str| format!("OKAY{:04x}{rows}", rows.len());
    match request {
        "host:version" => Some("OKAY00040029".to_owned()),
        "host:devices" => Some(list(
            "127.0.0.1:16384\tdevice\n127.0.0.1:16416\tdevice\nworkstation:16384\tdevice\n",
        )),
        "host:list-forward" => Some(list("127.0.0.1:16384 tcp:41234 localabstract:tool\n")),
        // The port it bound, behind its length.
        _ if request.contains(":forward:") => Some("OKAYOKAY000541234".to_owned()),
        _ => None,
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
        if let Some(whole) = whole_answer(&String::from_utf8_lossy(&request)) {
            // The client reads to the end of the answer.
            let _ = client.write_all(whole.as_bytes());
            return;
        }
        if client.write_all(b"OKAY").is_err() {
            return;
        }
    }
}

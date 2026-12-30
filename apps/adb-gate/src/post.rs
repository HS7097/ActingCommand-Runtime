// SPDX-License-Identifier: AGPL-3.0-only

//! The gate's post: its own port, which it takes, keeps and can hand over, and the real adb server's,
//! where it takes on the server that is there and starts one where none is. Both are looked after for
//! as long as the gate runs; what is in the way is said once and asked for over the control channel
//! (`control.rs`), and stops nothing else.
//!
//! Its own port comes first: an adb server there that is not the real one is ended, unless the mode is
//! `off`, the port taken, and only then a server started. While one stands there that is not ended, none
//! is started: two would take the phones on USB from each other. Last, while the gate stands, come the adb
//! servers other programs have on other ports (`elsewhere.rs`), which are ended at every look that finds
//! one and said once for each program (`record.rs`).

use crate::connection;
use crate::connections::Connections;
use crate::elsewhere::{Elsewhere, Found, Sight};
use crate::judge::{Gate, Judgment, Refusal};
use crate::occupant::{Cleared, Closes, Occupant, clear, occupant, untold, withholds_a_server};
use crate::peer::{self, Program, RunningProcess};
use crate::record::Times;
use crate::{listen, note, say, server};
use actingcommand_adb_gate_link::{
    AdbGateTrouble, Closed, ClosedServer, Counted, Counts, GateStart, LeftServer, News, Place,
    ProtectedServer, Status, Trouble,
};
use std::io;
use std::net::TcpListener;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

/// How long passes between two looks at the two ports, and at the machine's others.
const UPKEEP: Duration = Duration::from_secs(5);
/// How long passes at least between two starts of the adb server.
const SERVER_START_PAUSE: Duration = Duration::from_secs(60);
/// How often a port that was just cleared is asked for, and how long it rests between.
const TRIES: u32 = 100;
const TRY_PAUSE: Duration = Duration::from_millis(20);
/// How long the gate waits for a connection before it looks whether it still stands.
const TURN: Duration = Duration::from_millis(250);
/// How long it waits after the system gave it no connection, before it asks again.
const ACCEPT_PAUSE: Duration = Duration::from_millis(100);

pub(crate) struct Post {
    gate: Arc<Gate>,
    connections: Arc<Connections>,
    /// What this gate is.
    start: GateStart,
    /// Since when it runs, the beginning of the time of the servers it ended, and that moment as it is
    /// told.
    began: Instant,
    began_ms: u64,
    /// Held while the port is taken or left, one of it at a time, with the servers ended to take it.
    turn: Mutex<Closes>,
    /// Whether an adb server is started where none is, held while one is started.
    starts: Mutex<bool>,
    /// Held for one look at the other ports.
    elsewhere: Mutex<Elsewhere>,
    /// Held for a moment alone, so that how the gate stands can always be asked.
    now: Mutex<Now>,
}

struct Now {
    listening: Option<Listening>,
    /// Another gate is taking the port: this one leaves it alone.
    handed_over: bool,
    stand: Place,
    server: Place,
    closed: Closed,
    /// What the last look at the other ports left, and which of the protected adb's servers it found there.
    left: Vec<LeftServer>,
    protected_elsewhere: Vec<ProtectedServer>,
    server_started: Option<Instant>,
    /// The process that had the server's port last as it should, and whether this gate started it.
    held: Option<(u32, bool)>,
}

/// The thread that takes connections, which holds the listening socket.
struct Listening {
    stop: Arc<AtomicBool>,
    thread: JoinHandle<()>,
}

impl Now {
    /// Whether the gate has its port. The thread that takes connections ends when it is told to alone;
    /// one that is gone without that failed, and the port with it.
    fn listens(&mut self) -> bool {
        let failed = self
            .listening
            .take_if(|listening| listening.thread.is_finished());
        if let Some(failed) = failed {
            // What it failed with it said on standard error itself.
            let _ = failed.thread.join();
            say("the thread that took connections is gone; the port is taken anew");
            self.stand = Place::Pending;
        }
        self.listening.is_some()
    }
}

fn lock<T>(held: &Mutex<T>) -> MutexGuard<'_, T> {
    held.lock().unwrap_or_else(PoisonError::into_inner)
}

fn os_number(error: &io::Error) -> Option<u32> {
    error
        .raw_os_error()
        .and_then(|number| u32::try_from(number).ok())
}

impl Post {
    pub(crate) fn new(gate: Arc<Gate>, start: GateStart, elsewhere: Elsewhere) -> Self {
        Self {
            began_ms: gate.now(),
            gate,
            connections: Arc::default(),
            start,
            began: Instant::now(),
            turn: Mutex::default(),
            starts: Mutex::new(true),
            elsewhere: Mutex::new(elsewhere),
            now: Mutex::new(Now {
                listening: None,
                handed_over: false,
                stand: Place::Pending,
                server: Place::Pending,
                closed: Closed::default(),
                left: Vec::new(),
                protected_elsewhere: Vec::new(),
                server_started: None,
                held: None,
            }),
        }
    }

    pub(crate) fn gate(&self) -> &Gate {
        &self.gate
    }

    /// Looks after both ports, and at the others, for as long as the process runs.
    pub(crate) fn keep(&self) -> ! {
        loop {
            self.take_port();
            self.look_after_server();
            self.look_elsewhere();
            thread::sleep(UPKEEP);
        }
    }

    // --- the gate's own port ---

    /// Stands on the port `listener` already has.
    pub(crate) fn stand_on(&self, listener: TcpListener) {
        let _turn = lock(&self.turn);
        self.stand(Ok(listener));
    }

    /// Takes the port unless the gate has it or leaves it to another one. An adb server on it that is not
    /// the real one is ended first, unless the mode is `off`; whoever else stands there is left and said,
    /// and the next look tries again.
    pub(crate) fn take_port(&self) {
        let mut closes = lock(&self.turn);
        {
            let mut now = lock(&self.now);
            if now.handed_over || now.listens() {
                return;
            }
        }
        self.stand(self.free_port(&mut closes));
    }

    fn free_port(&self, closes: &mut Closes) -> Result<TcpListener, Trouble> {
        let port = self.gate.port();
        let ports = (port, self.gate.server_port());
        let refused = |error: &io::Error| {
            Trouble::of(AdbGateTrouble::PortRefused).with_os_error(os_number(error))
        };
        let mut error = match listen::alone_on(port) {
            Ok(listener) => return Ok(listener),
            Err(error) => error,
        };
        let (machine, known) = (self.gate.machine(), self.gate.known());
        let mode = || self.gate.mode();
        match clear(machine, known, ports, &mode, closes, self.began.elapsed()) {
            Cleared::Free => return Err(refused(&error)),
            Cleared::Left(trouble) => return Err(trouble),
            Cleared::Ended(process_id, process) => self.closed(port, process_id, &process),
        }
        for _ in 0..TRIES {
            // Taken only from nobody: a program that came in between is judged at the next look.
            if occupant(machine, known, port) == Occupant::Nobody {
                match listen::alone_on(port) {
                    Ok(listener) => return Ok(listener),
                    Err(again) => error = again,
                }
            }
            thread::sleep(TRY_PAUSE);
        }
        Err(refused(&error))
    }

    /// A server on the gate's own port was ended, which is said each time.
    fn closed(&self, port: u16, process_id: u32, process: &RunningProcess) {
        say(&format!(
            "ended an adb server that is not the real one on port {port}: process {process_id}, {}",
            process.image.display()
        ));
        let server = ClosedServer {
            process_id,
            program: process.image.clone(),
            sha256: None,
            port,
            at_ms: self.gate.now(),
        };
        let count = {
            let mut now = lock(&self.now);
            now.closed.count += 1;
            now.closed.last = Some(server.clone());
            now.closed.count
        };
        self.gate.note(News::Closed { server, count });
    }

    fn stand(&self, listener: Result<TcpListener, Trouble>) {
        let listening = listener.and_then(|listener| {
            self.listen(listener).map_err(|error| {
                Trouble::of(AdbGateTrouble::PortRefused).with_os_error(os_number(&error))
            })
        });
        let mut now = lock(&self.now);
        let stand = match listening {
            Ok(listening) => {
                now.listening = Some(listening);
                Place::Held {
                    process_id: std::process::id(),
                }
            }
            Err(trouble) => Place::Trouble(trouble),
        };
        if stand == now.stand {
            return;
        }
        match &stand {
            Place::Trouble(trouble) => say(&format!(
                "does not stand on 127.0.0.1:{} and tries again: {trouble}",
                self.gate.port()
            )),
            Place::Held { .. } | Place::Pending => note(&format!(
                "listening on 127.0.0.1:{}, the adb server on 127.0.0.1:{}, mode {}",
                self.gate.port(),
                self.gate.server_port(),
                self.gate.mode()
            )),
        }
        now.stand = stand;
    }

    fn listen(&self, listener: TcpListener) -> io::Result<Listening> {
        let stop = Arc::new(AtomicBool::new(false));
        let gate = Arc::clone(&self.gate);
        let connections = Arc::clone(&self.connections);
        let stopped = Arc::clone(&stop);
        let thread = thread::Builder::new()
            .name("adb-gate-listener".to_owned())
            .spawn(move || serve(&listener, &gate, &connections, &stopped))?;
        Ok(Listening { stop, thread })
    }

    /// Leaves the port to another gate: listens no more and ends every connection. Whether this one had
    /// the port; `None` when it is left to another one already.
    pub(crate) fn hand_over(&self) -> Option<bool> {
        let _turn = lock(&self.turn);
        let listening = {
            let mut now = lock(&self.now);
            if now.handed_over {
                return None;
            }
            now.handed_over = true;
            now.stand = Place::Pending;
            now.listening.take()
        };
        let stood = listening.is_some();
        if let Some(listening) = listening {
            listening.stop.store(true, Ordering::Release);
            if listening.thread.join().is_err() {
                say("the thread that took connections had failed");
            }
        }
        self.connections.end();
        Some(stood)
    }

    /// Takes the port again after the gate it was left to did not come.
    pub(crate) fn take_back(&self) {
        say("the gate that asked for the port did not take it; this one goes on");
        self.connections.begin();
        lock(&self.now).handed_over = false;
        for _ in 0..TRIES {
            self.take_port();
            if lock(&self.now).listening.is_some() {
                return;
            }
            thread::sleep(TRY_PAUSE);
        }
    }

    // --- the adb server's port ---

    /// Takes on the protected adb's server on the server's port, whoever started it, and has one
    /// started where nobody listens; never a second one, one on the gate's own port counted, and none
    /// where another program listens.
    fn look_after_server(&self) {
        let mut started = false;
        let place = match self.server() {
            Some(place) => place,
            None => {
                // Held to the end of a start, which a gate that is told to leave waits for.
                let starts = lock(&self.starts);
                if !*starts {
                    return;
                }
                if let Some(other) = self.other_server() {
                    Place::Trouble(other)
                } else {
                    {
                        let mut now = lock(&self.now);
                        if now
                            .server_started
                            .is_some_and(|started| started.elapsed() < SERVER_START_PAUSE)
                        {
                            // One that was there is gone again so soon; what else was said still holds.
                            if let Place::Held { process_id } = now.server {
                                say(&format!("the adb server, process {process_id}, is gone"));
                                now.server = Place::Pending;
                            }
                            return;
                        }
                        now.server_started = Some(Instant::now());
                    }
                    started = true;
                    self.start_server()
                }
            }
        };
        let mut now = lock(&self.now);
        if now.server == place {
            return;
        }
        // One that listens only after its start was given up is this gate's too.
        started |= matches!(
            &now.server,
            Place::Trouble(trouble) if trouble.kind == AdbGateTrouble::ServerNotStarted
        );
        if let Place::Held { process_id } = place
            && now.held.is_none_or(|(held, _)| held != process_id)
        {
            now.held = Some((process_id, started));
            self.gate.note(News::Server {
                process_id,
                started,
                at_ms: self.gate.now(),
            });
        }
        let port = self.gate.server_port();
        match &place {
            Place::Trouble(trouble) => {
                say(&format!(
                    "no adb server of its own on port {port}: {trouble}"
                ));
            }
            Place::Held { process_id } => {
                note(&format!(
                    "the adb server on port {port} is process {process_id}"
                ));
            }
            Place::Pending => {}
        }
        now.server = place;
    }

    /// Who keeps a server from being started, though nobody listens on its port: another one on the port
    /// the gate does not have.
    fn other_server(&self) -> Option<Trouble> {
        if lock(&self.now).listens() {
            return None;
        }
        withholds_a_server(self.gate.machine(), self.gate.known(), self.gate.port())
    }

    /// Who has the server's port; `None` when nobody listens there.
    fn server(&self) -> Option<Place> {
        let known = self.gate.known();
        Some(
            match occupant(self.gate.machine(), known, self.gate.server_port()) {
                Occupant::Nobody => return None,
                Occupant::ProtectedAdb(process_id, _) => {
                    match peer::unusable(self.gate.machine(), &known.protected) {
                        None => Place::Held { process_id },
                        Some(_) => Place::Trouble(self.adb_unready().with_process(process_id)),
                    }
                }
                Occupant::OtherAdb(process_id, process) | Occupant::NoAdb(process_id, process) => {
                    Place::Trouble(
                        Trouble::of(AdbGateTrouble::ServerOtherProgram)
                            .with_process(process_id)
                            .with_program(&process.image),
                    )
                }
                Occupant::Untold(process_id, error) => {
                    Place::Trouble(untold(AdbGateTrouble::ServerUntold, process_id, error))
                }
            },
        )
    }

    fn adb_unready(&self) -> Trouble {
        Trouble::of(AdbGateTrouble::AdbUnready).with_program(&self.gate.known().protected.path)
    }

    fn start_server(&self) -> Place {
        let protected = &self.gate.known().protected;
        if peer::unusable(self.gate.machine(), protected).is_some() {
            return Place::Trouble(self.adb_unready());
        }
        let started = server::start(&protected.path, self.gate.server_port());
        // Another adb of this workspace may have started it meanwhile: who listens now is what counts.
        self.server().unwrap_or_else(|| {
            Place::Trouble(
                Trouble::of(AdbGateTrouble::ServerNotStarted)
                    .with_program(&protected.path)
                    .with_os_error(started.err().as_ref().and_then(os_number)),
            )
        })
    }

    // --- the other ports ---

    /// Ends other programs' adb servers on other ports, while the gate has its own and unless the mode is
    /// `off`; what is left is kept for whoever asks and said once a day at most.
    fn look_elsewhere(&self) {
        let (mut left, mut protected) = (Vec::new(), Vec::new());
        if lock(&self.now).listens() {
            let mode = || self.gate.mode();
            let sight = Sight {
                machine: self.gate.machine(),
                known: self.gate.known(),
                server_port: self.gate.server_port(),
                mode: &mode,
            };
            let mut found = |found: Found| match found {
                Found::Ended {
                    process_id,
                    process,
                    port,
                } => self.closed_elsewhere(port, process_id, &process),
                Found::Left { server, new } => {
                    if new {
                        self.tell_left(&server);
                    }
                    left.push(server);
                }
            };
            protected = lock(&self.elsewhere).look(&sight, self.began.elapsed(), &mut found);
        }
        let mut now = lock(&self.now);
        now.left = left;
        now.protected_elsewhere = protected;
    }

    /// Another program's server on another port was ended. Something may start it again each time, so the
    /// first of each program is said and the further ones are counted.
    fn closed_elsewhere(&self, port: u16, process_id: u32, process: &RunningProcess) {
        let machine = self.gate.machine();
        let digest = machine
            .resolved(&process.image)
            .and_then(|file| machine.digest(&file));
        let server = ClosedServer {
            process_id,
            program: process.image.clone(),
            sha256: digest.map(|digest| digest.to_string()),
            port,
            at_ms: self.gate.now(),
        };
        let mut now = lock(&self.now);
        now.closed.count += 1;
        if self.gate.closed_elsewhere(server.clone(), now.closed.count) {
            now.closed.last = Some(server);
        }
    }

    fn tell_left(&self, server: &LeftServer) {
        let place = match server.port {
            Some(port) => format!("on port {port}"),
            None => "on whatever port".to_owned(),
        };
        say(&format!(
            "left what is or may be another program's adb server {place}: {}",
            server.trouble
        ));
        self.gate.note(News::Left {
            server: server.clone(),
            at_ms: self.gate.now(),
        });
    }

    // --- what is asked over the control channel ---

    /// Starts no adb server from here on and waits for a start that is under way, so that none comes
    /// once the gate is gone. How the gate stands then, with who has the server's port now; `None` while
    /// it leaves its own port to another gate, which is the one to tell then.
    pub(crate) fn leave(&self) -> Option<Status> {
        if lock(&self.now).handed_over {
            return None;
        }
        *lock(&self.starts) = false;
        Some(Status {
            server: self.server().unwrap_or(Place::Pending),
            ..self.status()
        })
    }

    pub(crate) fn status(&self) -> Status {
        let rules = self.gate.rules();
        let mut now = lock(&self.now);
        now.listens();
        Status {
            program: self.start.program.clone(),
            program_sha256: self.start.program_sha256.clone(),
            process_id: std::process::id(),
            port: self.start.port,
            server_port: self.start.server_port,
            protected_adb: self.start.protected_adb.clone(),
            protected_sha256: self.start.protected_sha256.clone(),
            began_ms: self.began_ms,
            mode: rules.mode,
            allow: rules.allow,
            check_device_registration: rules.check_device_registration,
            stand: now.stand.clone(),
            server: now.server.clone(),
            server_started: matches!(
                (&now.server, now.held),
                (Place::Held { process_id }, Some((held, true))) if *process_id == held
            ),
            closed: now.closed.clone(),
            left_servers: now.left.clone(),
            protected_elsewhere: now.protected_elsewhere.clone(),
        }
    }

    pub(crate) fn counts(&self) -> Counts {
        let counted = |program: Program, times: Times| Counted {
            program: program.path,
            sha256: program.digest.map(|digest| digest.to_string()),
            count: times.count,
            first_ms: times.first_ms,
            last_ms: times.last_ms,
            ..Counted::default()
        };
        let (news, news_lost) = self.gate.news();
        Counts {
            rows: self
                .gate
                .rows()
                .into_iter()
                .map(|(judged, times)| {
                    let (passed, refusal) = match judged.judgment {
                        Judgment::Allowed => (true, None),
                        Judgment::WouldRefuse(refusal) => (true, Some(refusal)),
                        Judgment::Refused(refusal) => (false, Some(refusal)),
                    };
                    Counted {
                        class: Some(judged.class),
                        for_a_device: judged.for_a_device,
                        passed,
                        refusal: refusal.map(Refusal::word),
                        adb_refusal: refusal.and_then(Refusal::not_lent),
                        ..counted(judged.program, times)
                    }
                })
                .collect(),
            rest: self
                .gate
                .rest()
                .map(|times| counted(Program::default(), times)),
            news,
            news_lost,
            closed: self.gate.closed_programs(),
        }
    }
}

/// Takes one connection after the other until `stop`, each on a thread of its own, so that a slow or
/// silent one holds up no other.
fn serve(
    listener: &TcpListener,
    gate: &Arc<Gate>,
    connections: &Arc<Connections>,
    stop: &AtomicBool,
) {
    let mut failing = false;
    while !stop.load(Ordering::Acquire) {
        match listen::next(listener, TURN) {
            Ok(None) => failing = false,
            Ok(Some((client, address))) => {
                failing = false;
                let accepted_at = peer::now();
                let Some(client) = connections.hold(client) else {
                    continue;
                };
                let gate = Arc::clone(gate);
                let connections = Arc::clone(connections);
                let started = thread::Builder::new()
                    .name("adb-gate-client".to_owned())
                    .spawn(move || {
                        connection::serve(&gate, &connections, &client, address, accepted_at);
                    });
                if let Err(error) = started {
                    say(&format!("closed a connection, no thread for it: {error}"));
                }
            }
            Err(error) => {
                // Once for a row of them; a connection that ended before it was taken is one too.
                if !failing {
                    say(&format!("the system gave no connection: {error}"));
                }
                failing = true;
                thread::sleep(ACCEPT_PAUSE);
            }
        }
    }
}

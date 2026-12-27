// SPDX-License-Identifier: AGPL-3.0-only

//! The connections the gate has: those it took from its clients and those it made to the adb server.
//! A gate that leaves its port ends them all, and takes and makes none until it stands again.

use crate::listen::cut;
use std::collections::BTreeMap;
use std::net::TcpStream;
use std::ops::Deref;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

/// How long the threads of connections that were cut have to let them go.
const LETTING_GO: Duration = Duration::from_secs(1);
const LOOK: Duration = Duration::from_millis(5);

#[derive(Default)]
pub(crate) struct Connections(Mutex<Live>);

#[derive(Default)]
struct Live {
    ended: bool,
    next: u64,
    streams: BTreeMap<u64, Arc<TcpStream>>,
}

/// One connection, in the list while it is held.
pub(crate) struct Held {
    stream: Arc<TcpStream>,
    number: u64,
    connections: Arc<Connections>,
}

impl Deref for Held {
    type Target = TcpStream;

    fn deref(&self) -> &TcpStream {
        &self.stream
    }
}

impl Drop for Held {
    fn drop(&mut self) {
        self.connections.live().streams.remove(&self.number);
    }
}

impl Connections {
    fn live(&self) -> MutexGuard<'_, Live> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Takes `stream` in; `None`, and the stream is cut, while the gate leaves its port.
    pub(crate) fn hold(self: &Arc<Self>, stream: TcpStream) -> Option<Held> {
        let mut live = self.live();
        if live.ended {
            drop(live);
            cut(&stream);
            return None;
        }
        let stream = Arc::new(stream);
        let number = live.next;
        live.next += 1;
        live.streams.insert(number, Arc::clone(&stream));
        Some(Held {
            stream,
            number,
            connections: Arc::clone(self),
        })
    }

    /// Cuts every connection and takes no other until [`Self::begin`]; returns once all are let go, or
    /// when the time for it is over.
    pub(crate) fn end(&self) {
        let until = Instant::now() + LETTING_GO;
        loop {
            {
                let mut live = self.live();
                live.ended = true;
                if live.streams.is_empty() {
                    return;
                }
                // Again each time: a thread may have begun to wait after the last one.
                for stream in live.streams.values() {
                    cut(stream);
                }
            }
            if Instant::now() >= until {
                return;
            }
            thread::sleep(LOOK);
        }
    }

    pub(crate) fn begin(&self) {
        self.live().ended = false;
    }
}

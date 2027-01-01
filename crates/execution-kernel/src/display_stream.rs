// SPDX-License-Identifier: AGPL-3.0-only

//! The console's live view, slice S6 (since 0.12.185; the coordinator's rulings of 12-20 on S6 and
//! of 12-25 on the S6 review; `contracts/live-view.md`, "The managed stream"): the streams the
//! kernel keeps for the live views alone, at most one an application, opened through the backend
//! provider.
//!
//! - **Apart from every session.** A stream here is no session's: opening, keeping and closing one
//!   takes no session, no lease and no lock a session or the kernel's state takes, and writes no
//!   record. Its owner gives no frame, so nothing of the work can read it (item 2).
//! - **A close that is not clean** (item 6) leaves its owner here, and the next open of that
//!   application has it try again first: while something of the last stream is still not confirmed
//!   closed, no other is opened, so at most one stream's rest ever waits. It is no failure of
//!   the application: no close is retained for it, no session refused. An application that was
//!   removed opens no stream again, so what its last one left is tried again on its own
//!   ([`DisplayStreams::retry_left`]).
//! - **The end.** [`DisplayStreams::close_all`] closes every stream and tries what earlier closes
//!   left a last time, every application's at once, and none opens after it. The host does it at
//!   its shutdown; the kernel's own close does it only when the host did not.
//!
//! **Locks.** The table's lock is held only to find an application's place; a place's own lock is
//! held through an open and a close, which may block for as long as the device does. Only what
//! opens and closes streams (the live view hub's own threads and the shutdown) waits for a place's
//! lock: no request, no session's worker and nothing under another lock.

use crate::codes::ExecutionKernelCode;
use crate::{ExecutionBackendProvider, ResolvedAdbEndpoint};
use actingcommand_contract::outcome::{Code, Location};
use actingcommand_device::{DisplayStream, DisplayStreamFault, DisplayStreamSettings, LiveStream};
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, TryLockError};
use std::thread;

/// Why no stream was opened for the views, or why one stopped: the code, the step it failed at when
/// one is known, and how many resources of it are not confirmed closed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DisplayStreamFailure {
    pub cause: Code,
    pub step: Option<Location>,
    pub unconfirmed: u16,
}

impl DisplayStreamFailure {
    fn of(fault: DisplayStreamFault, unconfirmed: u16) -> Self {
        Self {
            cause: fault.code.code(),
            step: fault.step,
            unconfirmed,
        }
    }

    fn kernel(cause: ExecutionKernelCode, unconfirmed: u16) -> Self {
        Self {
            cause: cause.code(),
            step: None,
            unconfirmed,
        }
    }
}

/// What the close of an application's last stream left: its owner, and how many resources of it
/// are not confirmed closed.
struct LeftStream {
    owner: Box<dyn DisplayStream>,
    unconfirmed: u16,
}

/// One application's place: its open stream, and what the close of its last one left.
#[derive(Default)]
struct DisplayPlace {
    open: Option<Box<dyn DisplayStream>>,
    left: Option<LeftStream>,
}

impl DisplayPlace {
    /// Closes the open stream, if any, and has whatever an earlier close left try again; how many
    /// resources are not confirmed closed. What is left stays here.
    fn close(&mut self) -> u16 {
        // An open goes on only once nothing is left, so only one of the two is ever here.
        match self.open.take() {
            Some(owner) => self.close_owner(owner),
            None => self.retry_left(),
        }
    }

    /// Has whatever an earlier close left try again, an open stream untouched; how many resources
    /// are not confirmed closed.
    fn retry_left(&mut self) -> u16 {
        self.left
            .take()
            .map_or(0, |left| self.close_owner(left.owner))
    }

    fn close_owner(&mut self, mut owner: Box<dyn DisplayStream>) -> u16 {
        let unconfirmed = owner.close();
        if unconfirmed > 0 {
            self.left = Some(LeftStream { owner, unconfirmed });
        }
        unconfirmed
    }
}

/// Every application's place, by its alias.
#[derive(Default)]
pub(crate) struct DisplayStreams {
    closed: AtomicBool,
    places: Mutex<BTreeMap<String, Arc<Mutex<DisplayPlace>>>>,
}

impl DisplayStreams {
    fn place(&self, instance_alias: &str) -> Arc<Mutex<DisplayPlace>> {
        let mut places = self.places.lock().unwrap_or_else(PoisonError::into_inner);
        Arc::clone(places.entry(instance_alias.to_owned()).or_default())
    }

    /// The place of an application that had a stream before; none is made.
    fn known(&self, instance_alias: &str) -> Option<Arc<Mutex<DisplayPlace>>> {
        self.places
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get(instance_alias)
            .cloned()
    }

    /// `ExecutionKernel::open_display_stream` through `provider`.
    pub(crate) fn open(
        &self,
        provider: &dyn ExecutionBackendProvider,
        instance_alias: &str,
        expected: Option<&ResolvedAdbEndpoint>,
        settings: &DisplayStreamSettings,
        stopped: &dyn Fn() -> bool,
    ) -> Result<Option<LiveStream>, DisplayStreamFailure> {
        let place = self.place(instance_alias);
        let mut place = locked(&place);
        // Given up before what was left is tried again: the shutdown tries that itself.
        if stopped() || self.closed.load(Ordering::Acquire) {
            return Err(DisplayStreamFailure::kernel(
                ExecutionKernelCode::ExecutionKernelClosed,
                0,
            ));
        }
        let unconfirmed = place.close();
        if unconfirmed > 0 {
            return Err(DisplayStreamFailure::kernel(
                ExecutionKernelCode::ExecutionResourceCloseIncomplete,
                unconfirmed,
            ));
        }
        match provider.open_display_stream(instance_alias, expected, settings, stopped) {
            Ok(None) => Ok(None),
            Ok(Some(opened)) => {
                place.open = Some(opened.owner);
                Ok(Some(opened.stream))
            }
            Err(failure) => {
                let unconfirmed = failure.remaining;
                place.left = failure.left.map(|owner| LeftStream { owner, unconfirmed });
                Err(DisplayStreamFailure::of(failure.fault, unconfirmed))
            }
        }
    }

    /// `ExecutionKernel::display_stream_fault`.
    pub(crate) fn fault(&self, instance_alias: &str) -> Option<DisplayStreamFailure> {
        let place = self.place(instance_alias);
        let mut place = locked(&place);
        place
            .open
            .as_mut()?
            .fault()
            .map(|fault| DisplayStreamFailure::of(fault, 0))
    }

    /// `ExecutionKernel::close_display_stream`.
    pub(crate) fn close(&self, instance_alias: &str) -> u16 {
        let place = self.place(instance_alias);
        let mut place = locked(&place);
        place.close()
    }

    /// `ExecutionKernel::display_stream_left`: never waits for a place's lock.
    pub(crate) fn left(&self, instance_alias: &str) -> u16 {
        let Some(place) = self.known(instance_alias) else {
            return 0;
        };
        let place = match place.try_lock() {
            Ok(place) => place,
            Err(TryLockError::Poisoned(poisoned)) => poisoned.into_inner(),
            Err(TryLockError::WouldBlock) => return 0,
        };
        place.left.as_ref().map_or(0, |left| left.unconfirmed)
    }

    /// `ExecutionKernel::retry_display_stream`.
    pub(crate) fn retry_left(&self, instance_alias: &str) -> u16 {
        self.known(instance_alias)
            .map_or(0, |place| locked(&place).retry_left())
    }

    /// `ExecutionKernel::close_display_streams`: each application's on a thread of its own, so the
    /// whole takes no longer than the slowest one.
    pub(crate) fn close_all(&self) -> Vec<(String, u16)> {
        self.closed.store(true, Ordering::Release);
        let places = self
            .places
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .iter()
            .map(|(alias, place)| (alias.clone(), Arc::clone(place)))
            .collect::<Vec<_>>();
        thread::scope(|scope| {
            let closing = places
                .iter()
                .map(|(alias, place)| {
                    let started = thread::Builder::new()
                        .name("display-stream-close".to_owned())
                        .spawn_scoped(scope, move || locked(place).close());
                    (alias, place, started)
                })
                .collect::<Vec<_>>();
            closing
                .into_iter()
                .filter_map(|(alias, place, started)| {
                    let unconfirmed = match started {
                        // An owner that panicked says nothing of its stream: not confirmed.
                        Ok(closing) => closing.join().unwrap_or(1),
                        Err(_) => locked(place).close(),
                    };
                    (unconfirmed > 0).then(|| (alias.clone(), unconfirmed))
                })
                .collect()
        })
    }

    /// The kernel's own close: [`Self::close_all`] unless it was done already, so that what a
    /// close left is tried once at the shutdown and not twice.
    pub(crate) fn close_unless_closed(&self) {
        if !self.closed.load(Ordering::Acquire) {
            self.close_all();
        }
    }
}

/// A place under its lock. A panic of an owner leaves the place as it is: its stream is closed by
/// the next close.
fn locked(place: &Mutex<DisplayPlace>) -> MutexGuard<'_, DisplayPlace> {
    place.lock().unwrap_or_else(PoisonError::into_inner)
}

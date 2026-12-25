// SPDX-License-Identifier: AGPL-3.0-only

//! The console's live view, slice S6 (since 0.12.185; the coordinator's rulings of 12-20 on S6;
//! `contracts/live-view.md`, "The managed stream"): the streams the kernel keeps for the live views
//! alone, at most one an application, opened through the backend provider.
//!
//! - **Apart from every session.** A stream here is no session's: opening, keeping and closing one
//!   takes no session, no lease and no lock a session or the kernel's state takes, and writes no
//!   record. Its owner gives no frame, so nothing of the work can read it (item 2).
//! - **A close that is not clean** (item 6) leaves its owner here, and the next open of that
//!   application has it try again first: while something of the last stream is still not confirmed
//!   closed, no other is opened, so at most one stream's rest ever waits. It is no failure of
//!   the application: no close is retained for it, no session refused.
//! - **The end.** The kernel's close closes every stream first and opens none after.
//!
//! **Locks.** The table's lock is held only to find an application's place; a place's own lock is
//! held through an open and a close, which may block for as long as the device does. Only what
//! opens and closes streams (the live view hub's own threads) takes a place's lock: no request, no
//! session's worker and nothing under another lock.

use crate::ExecutionBackendProvider;
use crate::codes::ExecutionKernelCode;
use actingcommand_contract::outcome::{Code, Location};
use actingcommand_device::{DisplayStream, DisplayStreamFault, DisplayStreamSettings, LiveStream};
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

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

/// One application's place: its open stream, and what the close of its last one left.
#[derive(Default)]
struct DisplayPlace {
    open: Option<Box<dyn DisplayStream>>,
    left: Option<Box<dyn DisplayStream>>,
}

impl DisplayPlace {
    /// Closes the open stream, if any, and has whatever an earlier close left try again; how many
    /// resources are not confirmed closed. What is left stays here.
    fn close(&mut self) -> u16 {
        // An open goes on only once nothing is left, so only one of the two is ever here.
        let owner = self.open.take().or_else(|| self.left.take());
        let Some(mut owner) = owner else {
            return 0;
        };
        let unconfirmed = owner.close();
        if unconfirmed > 0 {
            self.left = Some(owner);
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

    /// `ExecutionKernel::open_display_stream` through `provider`.
    pub(crate) fn open(
        &self,
        provider: &dyn ExecutionBackendProvider,
        instance_alias: &str,
        settings: &DisplayStreamSettings,
        stopped: &dyn Fn() -> bool,
    ) -> Result<Option<LiveStream>, DisplayStreamFailure> {
        let place = self.place(instance_alias);
        let mut place = locked(&place);
        if self.closed.load(Ordering::Acquire) {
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
        match provider.open_display_stream(instance_alias, settings, stopped) {
            Ok(None) => Ok(None),
            Ok(Some(opened)) => {
                place.open = Some(opened.owner);
                Ok(Some(opened.stream))
            }
            Err(failure) => {
                place.left = failure.left;
                Err(DisplayStreamFailure::of(failure.fault, failure.remaining))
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

    /// `ExecutionKernel::close_display_streams`.
    pub(crate) fn close_all(&self) -> Vec<(String, u16)> {
        self.closed.store(true, Ordering::Release);
        let places = self
            .places
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .iter()
            .map(|(alias, place)| (alias.clone(), Arc::clone(place)))
            .collect::<Vec<_>>();
        places
            .into_iter()
            .filter_map(|(alias, place)| {
                let unconfirmed = locked(&place).close();
                (unconfirmed > 0).then_some((alias, unconfirmed))
            })
            .collect()
    }
}

/// A place under its lock. A panic of an owner leaves the place as it is: its stream is closed by
/// the next close.
fn locked(place: &Mutex<DisplayPlace>) -> MutexGuard<'_, DisplayPlace> {
    place.lock().unwrap_or_else(PoisonError::into_inner)
}

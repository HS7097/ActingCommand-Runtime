// SPDX-License-Identifier: AGPL-3.0-only

//! FOREIGN-WRITE (FW2, FW3): the order in which a vendor library's load points the process's two
//! Win32 standard slots at the vendor sink and back, the only time the process changes its
//! standard streams. The native load (`load.rs`) reads both slots, points both at the sink, loads
//! the library and gives each slot back the value it held, each time in [`LOAD_SLOTS`] order; FD1
//! and FD2 are never touched. The in-memory process of test T1 (`gate_411_a36a.rs`) runs the same
//! order.

/// One of the two standard streams.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum StdStream {
    Stdout,
    Stderr,
}

impl StdStream {
    /// The stream's position in the per-stream arrays of a load.
    pub(crate) const fn index(self) -> usize {
        match self {
            Self::Stdout => 0,
            Self::Stderr => 1,
        }
    }

    /// The stream's CRT standard descriptor, which a load observes and never changes.
    pub(crate) const fn fd(self) -> i32 {
        match self {
            Self::Stdout => 1,
            Self::Stderr => 2,
        }
    }
}

/// The order in which a load reads, points and gives back the two Win32 standard slots.
pub(crate) const LOAD_SLOTS: [StdStream; 2] = [StdStream::Stdout, StdStream::Stderr];

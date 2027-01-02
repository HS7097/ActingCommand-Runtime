// SPDX-License-Identifier: AGPL-3.0-only

//! The parts of a frame's acquisition (since 0.12.205; `contracts/performance-timing-signals.md`,
//! "The parts of an acquisition"), beside the frame's `capture_acquire_us`. Everything here is read
//! while the frame is taken anyway: no frame, no command and no process is made for it. The host
//! sums it up; no record of one frame carries it.

/// What one acquisition measured of its own parts. Each number is absent where its backend has no
/// such part or could not measure it, never 0 in its place; 0 is a measured 0.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct CaptureTiming {
    /// How old the picture was when the backend gave the frame, by the earliest time it can have
    /// been taken at: never less than its real age, and too great by up to the time its stream took
    /// to start. A backend that keeps a stream and tells its frames' times so (`acipb`) has it.
    pub frame_age_us: Option<u64>,
    /// From the start of the stream's adb to the stream's first whole frame, on the first frame
    /// given of each stream alone.
    pub stream_first_frame_us: Option<u64>,
    /// Making the frame's pixels of the picture as it came.
    pub decode_us: Option<u64>,
    /// The device's picture request alone, as the `acib` that gave the picture says
    /// (`elapsed_ms.request`), in whole milliseconds.
    pub acib_request_ms: Option<u64>,
    /// That `acib`'s whole command up to its answer, as it says (`elapsed_ms.command`).
    pub acib_command_ms: Option<u64>,
    /// The CPU time, kernel and user, of every child process this acquisition started and saw end,
    /// together; absent when that of one of them could not be read. A process the system starts
    /// beside a child (a console's host) is not in it.
    pub child_cpu_us: Option<u64>,
}

impl CaptureTiming {
    /// Whether nothing was measured: such a timing is kept as none.
    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }
}

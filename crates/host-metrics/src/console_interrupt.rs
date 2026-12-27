// SPDX-License-Identifier: AGPL-3.0-only

//! Ctrl+C and Ctrl+Break of this process's own console, taken as a request to stop instead of the
//! process's end. Windows ends a console process at its Ctrl+C, so a long offline check would end
//! without an answer and leave what it holds behind. A command that can stop its work and say so
//! (`actingd ledger-maintenance verify --structure`) calls [`catch`] once and asks [`requested`]
//! while it works.
//!
//! On an operating system other than Windows nothing is changed: Ctrl+C ends the process.

use actingcommand_contract::outcome::Outcome;
use std::sync::atomic::{AtomicBool, Ordering};

/// The first Ctrl+C or Ctrl+Break after [`catch`] came.
static REQUESTED: AtomicBool = AtomicBool::new(false);

/// From here on this process's first Ctrl+C or Ctrl+Break only answers [`requested`]; the second one
/// ends the process at once, and so do a closed console, a logoff and a shutdown, as before. A
/// refused call is `foreign_os_error` with the operation `process_console_interrupt_catch`, and
/// Ctrl+C goes on ending the process.
pub fn catch() -> Result<(), Outcome> {
    #[cfg(windows)]
    {
        os::catch()
    }
    #[cfg(not(windows))]
    {
        Ok(())
    }
}

/// Whether Ctrl+C or Ctrl+Break came since [`catch`].
pub fn requested() -> bool {
    REQUESTED.load(Ordering::SeqCst)
}

#[cfg(windows)]
mod os {
    use super::REQUESTED;
    use crate::codes::HostMetricsLocation;
    use actingcommand_contract::codes::ContractCode;
    use actingcommand_contract::outcome::{Outcome, RawSource};
    use std::sync::atomic::Ordering;
    use windows_sys::Win32::Foundation::GetLastError;
    use windows_sys::Win32::System::Console::{
        CTRL_BREAK_EVENT, CTRL_C_EVENT, SetConsoleCtrlHandler,
    };
    use windows_sys::core::BOOL;

    pub(super) fn catch() -> Result<(), Outcome> {
        // SAFETY: registers a function of this program, which lives as long as the process; no
        // memory is passed.
        let added = unsafe { SetConsoleCtrlHandler(Some(handler), 1) };
        if added == 0 {
            // SAFETY: reads the calling thread's last error code.
            let os_error = unsafe { GetLastError() };
            return Err(Outcome::new(ContractCode::ForeignOsError)
                .raw_source(RawSource::Os)
                .os_error(os_error)
                .raw_text(std::io::Error::from_raw_os_error(os_error as i32).to_string())
                .operation(HostMetricsLocation::ProcessConsoleInterruptCatch));
        }
        Ok(())
    }

    /// Windows calls it on a thread of its own, and ends the process when it answers 0.
    unsafe extern "system" fn handler(event: u32) -> BOOL {
        i32::from(taken(event))
    }

    /// Whether `event` is taken as the request to stop: the first Ctrl+C or Ctrl+Break is.
    fn taken(event: u32) -> bool {
        matches!(event, CTRL_C_EVENT | CTRL_BREAK_EVENT) && !REQUESTED.swap(true, Ordering::SeqCst)
    }

    #[cfg(test)]
    mod tests {
        use super::super::requested;
        use super::taken;
        use windows_sys::Win32::System::Console::{
            CTRL_BREAK_EVENT, CTRL_C_EVENT, CTRL_CLOSE_EVENT,
        };

        #[test]
        fn the_first_interrupt_asks_to_stop_and_the_next_one_ends_the_process() {
            assert!(
                !taken(CTRL_CLOSE_EVENT),
                "a closed console ends the process"
            );
            assert!(!requested());
            assert!(taken(CTRL_C_EVENT));
            assert!(requested());
            assert!(!taken(CTRL_BREAK_EVENT), "the second one ends the process");
            assert!(requested());
        }
    }
}

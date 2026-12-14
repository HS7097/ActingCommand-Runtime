// SPDX-License-Identifier: AGPL-3.0-only

//! Workflow #501 S4 fix round 1 (the review's fifth finding): the one lock of a process under which
//! it starts a child process.
//!
//! On Windows a child that is started with the standard library inherits every handle of this
//! process that is inheritable at that moment. The process-tree runner of the device crate makes the
//! three pipe ends it gives its program inheritable from just before that program's start until
//! just after it; a child another thread starts in that window would inherit them too, and one that
//! lives on would hold a pipe of the tree open, so the reader of its output would wait for an end
//! that never comes. Every start of a child in a Runtime's process therefore takes this lock: the
//! process-tree runner from the moment its ends are inheritable until it closed its copies, every
//! other start for the call that starts the child only. The standard library's own lock of its
//! starts is private to it, so it cannot serve here.
//!
//! The lock guards no data: a holder that panicked leaves nothing half done, and the next holder
//! takes it as it is.

use std::sync::{Mutex, MutexGuard, PoisonError};

static PROCESS_START: Mutex<()> = Mutex::new(());

/// Holds this process's start lock until the guard is dropped; waits while another thread holds
/// it.
pub fn process_start_lock() -> MutexGuard<'static, ()> {
    PROCESS_START.lock().unwrap_or_else(PoisonError::into_inner)
}

#[cfg(test)]
mod tests {
    use super::process_start_lock;
    use std::sync::mpsc;

    // Workflow #501 S4 fix round 1: the lock is one for the whole process: a start on another
    // thread waits while it is held, and takes it once it is let go.
    #[test]
    fn s4_a_start_on_another_thread_waits_for_the_one_start_lock() {
        let held = process_start_lock();
        let (taken, received) = mpsc::channel();
        let waiter = std::thread::spawn(move || {
            let _guard = process_start_lock();
            taken.send(()).expect("the test waits for the signal");
        });
        // Whatever the other thread has done so far, it has not taken the lock.
        assert!(received.try_recv().is_err(), "taken while held");
        drop(held);
        received.recv().expect("the lock is taken once it is free");
        waiter.join().expect("the other thread ends");
    }
}

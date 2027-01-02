// SPDX-License-Identifier: AGPL-3.0-only

//! #285 S2, test only: what one thread did with state databases, for the gates that prove that a
//! refused read opened nothing and that a bounded open ran no check of the whole file. Every open
//! of this crate counts, and so does every run of SQLite's `quick_check` over a whole file (the
//! check of one table does not). Counting changes nothing a caller reads.
//!
//! The counts are per thread, so a Runtime's own threads and other tests never add to them; the
//! commands these gates look at open and check on the thread that calls them.

use std::cell::Cell;
use std::marker::PhantomData;

/// What a thread did since its counter started.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct DatabaseOpens {
    /// Connections opened to a state database.
    pub opened: u64,
    /// Runs of `quick_check` over a whole file.
    pub whole_file_checks: u64,
}

thread_local! {
    static TOTAL: Cell<DatabaseOpens> = const {
        Cell::new(DatabaseOpens {
            opened: 0,
            whole_file_checks: 0,
        })
    };
}

/// Counts from its start what the current thread does.
pub struct DatabaseOpenCounter {
    from: DatabaseOpens,
    // Bound to the thread that started it.
    _thread: PhantomData<*const ()>,
}

impl DatabaseOpenCounter {
    pub fn start() -> Self {
        Self {
            from: TOTAL.get(),
            _thread: PhantomData,
        }
    }

    /// What this thread did since the counter started.
    pub fn counts(&self) -> DatabaseOpens {
        let now = TOTAL.get();
        DatabaseOpens {
            opened: now.opened - self.from.opened,
            whole_file_checks: now.whole_file_checks - self.from.whole_file_checks,
        }
    }
}

/// Called before a connection is opened.
pub(crate) fn opened() {
    let mut total = TOTAL.get();
    total.opened += 1;
    TOTAL.set(total);
}

/// Called before SQLite checks a whole file.
pub(crate) fn whole_file_check() {
    let mut total = TOTAL.get();
    total.whole_file_checks += 1;
    TOTAL.set(total);
}

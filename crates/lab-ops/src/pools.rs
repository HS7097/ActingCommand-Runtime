// SPDX-License-Identifier: AGPL-3.0-only

//! POOL-VIEW (`runtime-client` 23; `contracts/lab-operations.json`, the row `pools`): one
//! application's pools as the Runtime reads them now (`PoolView`), the Lab's answer the view
//! itself. Within a caller's budget (MCP's) the answer is cut, its last pools first, and marked
//! `pools_truncated: true`, `pools_total` still counting every pool. It is never written to a file,
//! as the reads that export write theirs (`budget::exported`): the answer holds an account's
//! numbers, which go nowhere but into the answer (the coordinator's ruling P7).
//!
//! Workflow #522 BOOK-B5-1 (`runtime-client` 39; the coordinator's rulings of 12-26 on B5): the view is
//! asked for what the application's resource book says beside the readings (`PoolView.with_book`) of a
//! Runtime whose manifest in the program root declares `runtime-client` [`BOOK_REVISION`] or later
//! ([`asks_book`]); of any other the view is the one every revision answers, without `book_in_use`.
//! When the Runtime's revisions could not be learnt the answer says why as its warning
//! ([`PoolsRead::unlearnt`]).
//!
//! BOOK-B5-2 (the same rulings): `goals`, `goals get` and `targets` name pools and show their
//! readings, never the book. After such an answer the view is read once more, with the book, and
//! what it says of the pools the answer names is put beside the answer ([`books_beside`]).

use crate::budget::Budget;
use crate::cli_line;
use crate::codes::ActingctlCode;
use crate::runtime_facts;
use actingcommand_contract::PoolView;
use actingcommand_contract::outcome::Outcome;
use actingcommand_runtime_client::{RuntimeClient, RuntimeClientError};
use serde_json::{Map, Value, json};
use std::collections::BTreeSet;
use std::path::PathBuf;

/// The member that marks an answer cut to the caller's budget.
pub const TRUNCATED: &str = "pools_truncated";
/// The `runtime-client` revision from which a Runtime answers `PoolView.with_book`.
pub const BOOK_REVISION: u64 = 39;
/// BOOK-B5-2: the member beside an answer that names pools: by pool, what the application's resource
/// book says of it (`PoolViewBook`) with the reading it stands beside (`reading`).
pub const BOOKS: &str = "pool_books";
/// BOOK-B5-2: the member that says the Runtime's view left out a pool the answer names.
pub const BOOKS_TRUNCATED: &str = "pool_books_truncated";
/// The member that holds the pools.
const POOLS: &str = "pools";
/// The member that holds a line's warnings.
const WARNINGS: &str = "warnings";

/// One read of `pools`: the view, and, when it was read without the book because the Runtime's
/// revisions could not be learnt, why ([`asks_book`]).
#[derive(Debug)]
pub struct PoolsRead {
    pub view: PoolView,
    pub unlearnt: Option<Outcome>,
}

/// `pools`: the view of the instance `alias`, with the book of a Runtime that answers it, `root` the
/// program root as it was located.
pub fn read(
    client: &RuntimeClient,
    alias: &str,
    root: Result<PathBuf, Outcome>,
) -> Result<PoolsRead, RuntimeClientError> {
    let (asks, unlearnt) = match asks_book(root) {
        Ok(asks) => (asks, None),
        Err(why) => (false, Some(why)),
    };
    let view = if asks {
        client.pool_view_with_book(alias)
    } else {
        client.pool_view(alias)
    }?;
    Ok(PoolsRead { view, unlearnt })
}

/// Whether the Runtime of the program root `root` is asked for the book: its
/// `runtime\BUILD-MANIFEST.json` declares `runtime-client` [`BOOK_REVISION`] or later
/// (`runtime_facts::runtime_client_max`; the Runtime itself carries no revision a client could read).
/// A manifest that declares less or none, or no manifest there, is one that is not. When that cannot
/// be learnt, why: the failure that located no root (`install_root_unresolved`), or
/// `install_build_manifest_unreadable` with the manifest as `path`, caused by the read's failure.
pub fn asks_book(root: Result<PathBuf, Outcome>) -> Result<bool, Outcome> {
    let root = root?;
    runtime_facts::runtime_client_max(&root)
        .map(|max| max.is_some_and(|max| max >= BOOK_REVISION))
        .map_err(|cause| {
            Outcome::new(ActingctlCode::InstallBuildManifestUnreadable)
                .path(runtime_facts::manifest_of(&root))
                .caused_by(cause)
        })
}

/// The answer of `pools`: the view as JSON, with why the book was not asked for as its warning when
/// that was not learnt; whole without a budget; with one, cut to it ([`cut_to_fit`]). Nothing is
/// written anywhere; a view that does not encode is the encoder's error.
pub fn within_budget(
    read: &PoolsRead,
    budget: Option<&Budget<'_>>,
) -> Result<Value, serde_json::Error> {
    let mut answer = serde_json::to_value(&read.view)?;
    if let (Some(why), Some(members)) = (&read.unlearnt, answer.as_object_mut()) {
        members.insert(WARNINGS.to_owned(), json!([cli_line::warning(why)]));
    }
    if let Some(budget) = budget {
        cut_to_fit(&mut answer, budget.fits);
    }
    Ok(answer)
}

/// BOOK-B5-2: puts beside `members`, the answer of a row about the instance `alias`, what the
/// application's resource book says of the pools the answer names (`named`), as `PoolView` with the
/// book answers it now: [`BOOKS`], only the pools that have a book, and no member when none has. The
/// two reads are apart in time, so each keeps its own: `reading` is the view's (`current`,
/// `observed_at_unix_ms`) with when the view was read (`read_at_unix_ms`), and a difference from the
/// answer's own is no fault.
///
/// Nothing is read for an answer that names no pool, nor of a Runtime that does not answer the book
/// ([`asks_book`]). When that cannot be learnt, or the read fails, the answer stays as it is and its
/// warning is why: no book beside it then means nothing. While the scheduler reads the book, a named
/// pool the view left out past its bound (`pools_total`) is said too ([`BOOKS_TRUNCATED`]).
pub fn books_beside(
    client: &RuntimeClient,
    alias: &str,
    root: Result<PathBuf, Outcome>,
    named: &BTreeSet<&str>,
    members: &mut Map<String, Value>,
) -> Result<(), serde_json::Error> {
    if named.is_empty() {
        return Ok(());
    }
    let read = match asks_book(root) {
        Ok(false) => return Ok(()),
        Ok(true) => client
            .pool_view_with_book(alias)
            .map_err(|error| error.outcome()),
        Err(why) => Err(why),
    };
    let view = match read {
        Ok(view) => view,
        Err(why) => {
            members.insert(WARNINGS.to_owned(), json!([cli_line::warning(&why)]));
            return Ok(());
        }
    };
    let mut books = Map::new();
    for row in view
        .pools
        .iter()
        .filter(|row| named.contains(row.pool.as_str()))
    {
        let Some(book) = row.book else { continue };
        let mut said = cli_line::members(serde_json::to_value(book)?, "book");
        said.insert(
            "reading".to_owned(),
            json!({
                "current": row.current,
                "observed_at_unix_ms": row.observed_at_unix_ms,
                "read_at_unix_ms": view.read_at_unix_ms,
            }),
        );
        books.insert(row.pool.clone(), Value::Object(said));
    }
    if !books.is_empty() {
        members.insert(BOOKS.to_owned(), Value::Object(books));
    }
    let cut = usize::try_from(view.pools_total).is_ok_and(|total| total > view.pools.len());
    if cut
        && view.book_in_use == Some(true)
        && named
            .iter()
            .any(|pool| view.pools.iter().all(|row| row.pool != *pool))
    {
        members.insert(BOOKS_TRUNCATED.to_owned(), json!(true));
    }
    Ok(())
}

/// Cuts the fewest pools, from the last backwards, after which `fits` takes `answer`, and marks a
/// cut answer `pools_truncated: true`; `pools_total` is left as the Runtime answered it. Nothing
/// else is cut: when `fits` takes no answer, every pool is cut and the answer left so, for the
/// caller to refuse. Cutting a pool more never makes the answer larger (a pool is larger than the
/// mark), so the search halves the range.
pub fn cut_to_fit(answer: &mut Value, fits: impl Fn(&Value) -> bool) {
    if fits(answer) {
        return;
    }
    let rows = answer
        .get(POOLS)
        .and_then(Value::as_array)
        .map_or(0, Vec::len);
    if rows == 0 {
        return;
    }
    let all_cut = cut(answer, rows);
    if !fits(&all_cut) {
        *answer = all_cut;
        return;
    }
    // Cutting `low - 1` pools does not fit, cutting `high` does.
    let (mut low, mut high) = (1, rows);
    while low < high {
        let middle = usize::midpoint(low, high);
        if fits(&cut(answer, middle)) {
            high = middle;
        } else {
            low = middle + 1;
        }
    }
    *answer = cut(answer, high);
}

/// `answer` without its last `rows` pools, marked `pools_truncated: true`.
fn cut(answer: &Value, rows: usize) -> Value {
    let mut shortened = answer.clone();
    if let Some(pools) = shortened.get_mut(POOLS).and_then(Value::as_array_mut) {
        let kept = pools.len().saturating_sub(rows);
        pools.truncate(kept);
    }
    if let Some(members) = shortened.as_object_mut() {
        members.insert(TRUNCATED.to_owned(), json!(true));
    }
    shortened
}

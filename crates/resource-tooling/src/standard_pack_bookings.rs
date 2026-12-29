// SPDX-License-Identifier: AGPL-3.0-only

//! Workflow #522 BOOK-B6 (the coordinator's rulings of 12-20; contracts/resource-readings.md,
//! "Bookings"): what `actinglab standard-pack check` and `package bundle --schedule` say of the
//! bookings (`resource_bookings`) the packages of a game root declare, read from the packages the
//! cross-check admitted; nothing is admitted or read again.
//!
//! - [`declared_bookings`]: every booking with its turn count, and one
//!   `standard_pack_booking_turns_uncounted` warning per declaration that cannot count the turns;
//! - [`unread_booking_keys`]: one `standard_pack_booking_key_unread` warning per package and booked
//!   key that no reading mark reads, neither one of the package itself nor one of the recognition
//!   maintenance package the bundle declares for the package's server, the two whose runs read the
//!   key again once its book stopped;
//! - [`differing_booking_amounts`]: one `standard_pack_booking_amount_differs` warning per rule of
//!   `schedule.json`, held or not, side and pool whose whole amount is not the one the rule's package
//!   books of the pool's key once per run.
//!
//! Nothing is refused: a booking is held to its own rules at admission, before this runs.

use crate::package_directory::recognition_entries;
use crate::standard_pack_check::{Admitted, root_invalid};
use crate::standard_pack_schedule::{issue_path, switched_catalog};
use crate::{BookingTurnCounting, StandardPackBooking};
use actingcommand_contract::codes::SharedCode;
use actingcommand_contract::outcome::Outcome;
use actingcommand_contract::{
    BundleMaintenance, LabError, LabResult, ResourceAdjustmentDirection,
    ResourceBookingDeclaration, STANDARD_PACK_CATALOG_FILE, ScheduleItem, ScheduleRule,
    StandardPackRoot, parse_standard_pack_schedule, take_catalog_business,
};
use actingcommand_execution_kernel::{CountedTurns, NavigationPackageDescriptor};
use actingcommand_policy::standard_pack_schedule_takes_catalog;
use serde_json::Value;
use std::collections::BTreeSet;
use std::path::Path;

/// The two sides of a rule's business part, each with the direction of the bookings on it.
const SIDES: [(&str, ResourceAdjustmentDirection); 2] = [
    ("consumes", ResourceAdjustmentDirection::Consume),
    ("produces", ResourceAdjustmentDirection::Gain),
];

/// Every booking in registry and declaration order. No dispatch is known here, so judge both
/// limits with the host's rule. A deferred bundle leaves warnings to its caller's root check.
pub(crate) fn declared_bookings(
    root: &StandardPackRoot,
    admitted: &Admitted,
    mut warnings: Option<&mut Vec<Outcome>>,
) -> LabResult<Vec<StandardPackBooking>> {
    let mut listed = Vec::new();
    for (package_id, package) in packages(root, admitted)? {
        let Some((bookings, turns)) = package.bookings_with_turns() else {
            continue;
        };
        let unrestricted = CountedTurns::of(turns, false);
        let one_turn = CountedTurns::of(turns, true);
        for (index, booking) in bookings.iter().enumerate() {
            let turn_counting = if unrestricted.counts(booking) {
                BookingTurnCounting::Countable
            } else if one_turn.counts(booking) {
                BookingTurnCounting::PolicyOneTurnOnly
            } else {
                if let Some(warnings) = warnings.as_deref_mut() {
                    warnings.push(
                        Outcome::new(SharedCode::StandardPackBookingTurnsUncounted)
                            .game(package.descriptor().game())
                            .package_id(package_id)
                            .server(package.descriptor().server())
                            .fact_key(booking.fact_key.as_str())
                            .json_pointer(format!("/resource_bookings/{index}/per")),
                    );
                }
                BookingTurnCounting::Uncountable
            };
            listed.push(StandardPackBooking {
                package_id: package_id.to_owned(),
                booking: booking.clone(),
                turn_counting,
            });
        }
    }
    Ok(listed)
}

/// One `standard_pack_booking_key_unread` per package of `root` and key it books that neither its
/// own reading marks nor those of a recognition maintenance package `maintenance` declares for its
/// server read, in the registry's order, then the package's: `game`, `package_id`, `server`,
/// `fact_key` and `json_pointer`, the key of its first booking in the package's entry task.
pub(crate) fn unread_booking_keys(
    game: &str,
    root: &StandardPackRoot,
    maintenance: &[BundleMaintenance],
    admitted: &Admitted,
) -> LabResult<Vec<Outcome>> {
    let mut warnings = Vec::new();
    for (package_id, package) in packages(root, admitted)? {
        let server = package.descriptor().server();
        let readers = recognition_entries(maintenance)
            .filter(|entry| entry.server == server)
            .filter_map(|entry| admitted.get(&entry.package_id))
            .chain([package])
            .collect::<Vec<_>>();
        let mut judged = BTreeSet::new();
        for (index, booking) in package.resource_bookings().iter().enumerate() {
            let fact_key = booking.fact_key.as_str();
            if judged.insert(fact_key) && !readers.iter().any(|reader| marks(reader, fact_key)) {
                warnings.push(
                    Outcome::new(SharedCode::StandardPackBookingKeyUnread)
                        .game(game)
                        .package_id(package_id)
                        .server(server)
                        .fact_key(fact_key)
                        .json_pointer(format!("/resource_bookings/{index}/fact_key")),
                );
            }
        }
    }
    Ok(warnings)
}

/// One `standard_pack_booking_amount_differs` per rule of `schedule` (the bytes of `schedule.json`
/// at `path`, already composed by `report_schedule`), side and pool whose amount is not the one the
/// rule's package books, in file order, `consumes` before `produces`: `game`, `path`,
/// `json_pointer` the amount, `task_id` the rule, `package_id`, `pool_id`, `fact_key`,
/// `booked_amount` and `effect_amount`. A rule of a file that names `catalog_business` is read with
/// the business part it takes from the `pack-catalog.json` beside it, as the composer takes it, and
/// `path` and `json_pointer` then name the amount there. Compared are:
///
/// - of the package, a booking `per` `"run"`, unless the package also books the key on that side per
///   confirmation of an operation: what a run changes is then not declared;
/// - of the rule, the whole amounts of the pool on that side, added up; an amount pending, read from
///   a fact or in thousandths gives none, and a pool the rule does not name there is not judged.
pub(crate) fn differing_booking_amounts(
    game: &str,
    root: &StandardPackRoot,
    schedule: &[u8],
    path: &Path,
    admitted: &Admitted,
) -> LabResult<Vec<Outcome>> {
    let mut rules =
        parse_standard_pack_schedule(schedule).map_err(|issue| root_invalid(game, path, &issue))?;
    let places = if standard_pack_schedule_takes_catalog(schedule) {
        let catalog = switched_catalog(schedule, path)?;
        Some(
            take_catalog_business(&mut rules, catalog.as_deref(), game, &root.registry)
                .map_err(|issue| root_invalid(game, &issue_path(path, &issue), &issue))?,
        )
    } else {
        None
    };
    let mut warnings = Vec::new();
    for (index, rule) in rules.rules.iter().enumerate() {
        // A rule of a package the registry does not list is the composer's to refuse.
        let Some(package) = admitted.get(&rule.package_id) else {
            continue;
        };
        for (side, direction) in SIDES {
            for booking in run_bookings(package.resource_bookings(), direction) {
                for pool in rules
                    .pools
                    .iter()
                    .filter(|pool| reads_key(pool, &booking.fact_key))
                {
                    let Some((entry, amount)) = whole_amount(rule, side, &pool.id) else {
                        continue;
                    };
                    if amount == booking.amount {
                        continue;
                    }
                    let written = format!("/rules/{index}/{side}/{entry}/amount");
                    let placed = places.as_ref().and_then(|places| places.place(&written));
                    let (file, pointer) = match placed {
                        Some(placed) => (path.with_file_name(STANDARD_PACK_CATALOG_FILE), placed),
                        None => (path.to_owned(), written),
                    };
                    warnings.push(
                        Outcome::new(SharedCode::StandardPackBookingAmountDiffers)
                            .game(game)
                            .path(file)
                            .json_pointer(pointer)
                            .task_id(rule.id.as_str())
                            .package_id(rule.package_id.as_str())
                            .pool_id(pool.id.as_str())
                            .fact_key(booking.fact_key.as_str())
                            .booked_amount(booking.amount)
                            .effect_amount(amount),
                    );
                }
            }
        }
    }
    Ok(warnings)
}

/// Every package of the registry of `root` with what the cross-check admitted of it, in the
/// registry's order. Every one is admitted before this runs; one that is not is `package_invalid`.
fn packages<'a>(
    root: &'a StandardPackRoot,
    admitted: &'a Admitted,
) -> LabResult<Vec<(&'a str, &'a NavigationPackageDescriptor)>> {
    root.registry
        .package_ids()
        .map(|package_id| {
            admitted
                .get(package_id)
                .map(|package| (package_id, package))
                .ok_or_else(|| LabError::package_invalid(format!("{package_id} was not admitted")))
        })
        .collect()
}

/// Whether a reading mark of `package` writes `fact_key`, as its key or as its capacity's.
fn marks(package: &NavigationPackageDescriptor, fact_key: &str) -> bool {
    package
        .descriptor()
        .reading_keys()
        .iter()
        .any(|read| read == fact_key)
}

/// The bookings of `bookings` in `direction` that say what one run changes: those `per` `"run"`
/// whose key is booked in that direction per confirmation of no operation beside them.
fn run_bookings(
    bookings: &[ResourceBookingDeclaration],
    direction: ResourceAdjustmentDirection,
) -> impl Iterator<Item = &ResourceBookingDeclaration> {
    bookings.iter().filter(move |booking| {
        booking.direction == direction
            && booking.operation_id().is_none()
            && !bookings.iter().any(|other| {
                other.direction == direction
                    && other.fact_key == booking.fact_key
                    && other.operation_id().is_some()
            })
    })
}

/// Whether `pool`, a pool of `schedule.json`, is the key `fact_key`'s: a `ledger_fact` pool whose
/// observation is that fact, as the Runtime's book reads a catalog's pools.
fn reads_key(pool: &ScheduleItem, fact_key: &str) -> bool {
    let text = |member: &str, field: &str| pool.body.get(member)?.get(field)?.as_str();
    text("value_source", "kind") == Some("ledger_fact")
        && text("observation", "kind") == Some("fact")
        && text("observation", "fact_key") == Some(fact_key)
}

/// What `rule` writes one run changes the pool `pool_id` by on `side`: the whole amounts of its
/// entries of the pool there, added up, with the first entry's index; `None` without an entry or
/// when one of them writes no whole amount.
fn whole_amount(rule: &ScheduleRule, side: &str, pool_id: &str) -> Option<(usize, u64)> {
    let mut found = None;
    for (index, entry) in rule.body.get(side)?.as_array()?.iter().enumerate() {
        if entry.get("pool_id").and_then(Value::as_str) != Some(pool_id) {
            continue;
        }
        let amount = entry.get("amount")?.as_u64()?;
        let (first, sum) = found.unwrap_or((index, 0_u64));
        found = Some((first, sum.checked_add(amount)?));
    }
    found
}

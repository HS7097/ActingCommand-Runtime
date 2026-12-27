// SPDX-License-Identifier: AGPL-3.0-only

// Since 0.12.195 (contracts/runtime-config.md, "The adb gate"): when the Runtime looks after the adb
// gate, on a machine of the test's own: no gate, no pipe and no adb is touched, and nothing is waited
// for.

use crate::adb_gate::{Upkeep, kept_for, look_after_with};
use actingcommand_adb_gate_link::{AdbGateTrouble, Closed, Kept, Mode, Place, Status, Trouble};
use actingcommand_contract::outcome::Outcome;
use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::time::Duration;

// The default: with the adb server on adb's own port the Runtime keeps no gate, and one that runs from
// no installation keeps none on any port.
#[test]
fn on_adbs_own_port_the_runtime_keeps_no_gate() {
    let root = Path::new("neutral-root");
    assert_eq!(kept_for(5037, Some(root)), None);
    assert_eq!(kept_for(25_037, None), None);
    assert_eq!(kept_for(25_037, Some(root)), Some(root));
}

/// What happened, in order.
#[derive(Debug, PartialEq, Eq)]
enum Did {
    Kept,
    Said(AdbGateTrouble),
    Rested(u64),
}

/// The looks to come, last first: how long the gate then stands in seconds, `None` for none that does,
/// and what is in its way.
struct Script {
    looks: RefCell<Vec<(Option<u64>, Option<AdbGateTrouble>)>>,
    stands: RefCell<Option<u64>>,
    did: RefCell<Vec<Did>>,
}

impl Upkeep for Script {
    fn keep(&self) -> Kept {
        self.did.borrow_mut().push(Did::Kept);
        let (stands, trouble) = self.looks.borrow_mut().pop().expect("a look");
        *self.stands.borrow_mut() = stands;
        Kept {
            status: stands.map(|_| status()),
            said: trouble
                .map(|kind| Trouble::of(kind).not_standing())
                .into_iter()
                .collect(),
        }
    }

    fn stands(&self) -> Duration {
        Duration::from_secs(self.stands.borrow().expect("a gate that stands"))
    }

    fn rest(&self, time: Duration) {
        self.did.borrow_mut().push(Did::Rested(time.as_secs()));
    }

    fn say(&self, outcome: &Outcome) {
        let kind = AdbGateTrouble::ALL
            .iter()
            .copied()
            .find(|kind| {
                outcome
                    .value("adb_gate_trouble")
                    .and_then(|word| word.as_str())
                    == Some(kind.as_str())
            })
            .expect("a trouble");
        self.did.borrow_mut().push(Did::Said(kind));
    }

    fn goes_on(&self) -> bool {
        !self.looks.borrow().is_empty()
    }
}

fn status() -> Status {
    Status {
        program: PathBuf::from("gate.exe"),
        program_sha256: String::new(),
        process_id: 7,
        port: 5037,
        server_port: 25_037,
        protected_adb: PathBuf::from("adb.exe"),
        protected_sha256: String::new(),
        mode: Mode::Enforce,
        stand: Place::Pending,
        server: Place::Pending,
        closed: Closed::default(),
    }
}

// The gate is looked after at the start and again the moment one that stood ends, without a rest. One
// that ends soon, or cannot be had, is tried again with growing rests, which begin anew once one
// stood. What keeps it from standing is said when it begins and not again while it lasts.
#[test]
fn a_gate_that_ends_is_started_again_at_once_and_one_that_keeps_ending_with_rests() {
    let silent = Some(AdbGateTrouble::Silent);
    let mut looks = vec![
        (Some(3_600), None),
        (Some(1), None),
        (None, silent),
        (None, silent),
        (None, silent),
        (None, silent),
        (Some(60), None),
        (None, silent),
    ];
    looks.reverse();
    let script = Script {
        looks: RefCell::new(looks),
        stands: RefCell::new(None),
        did: RefCell::new(Vec::new()),
    };
    look_after_with(&script);
    assert_eq!(
        script.did.into_inner(),
        [
            Did::Kept,
            Did::Rested(0),
            Did::Kept,
            Did::Rested(1),
            Did::Kept,
            Did::Said(AdbGateTrouble::Silent),
            Did::Rested(5),
            Did::Kept,
            Did::Rested(30),
            Did::Kept,
            Did::Rested(60),
            Did::Kept,
            Did::Rested(60),
            Did::Kept,
            Did::Rested(0),
            Did::Kept,
            Did::Said(AdbGateTrouble::Silent),
            Did::Rested(1),
        ]
    );
}

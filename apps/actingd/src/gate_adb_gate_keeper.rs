// SPDX-License-Identifier: AGPL-3.0-only

// Since 0.12.196 (contracts/runtime-config.md, "The adb gate"): when the Runtime looks after the adb
// gate, on a machine of the test's own or, for the owner lock, by a real host without instances: no
// gate, no pipe and no adb is touched, and nothing is waited for.

use crate::adb_gate::{Upkeep, kept_for, look_after_with, start_host};
use actingcommand_adb_gate_link::{AdbGateTrouble, Closed, Kept, Mode, Place, Status, Trouble};
use actingcommand_contract::outcome::Outcome;
use actingcommand_runtime_host::{ExecutionBackendRegistry, ProviderAssembly, RuntimeHostConfig};
use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;
use tempfile::TempDir;

// The default: with the adb server on adb's own port the Runtime keeps no gate, and one that runs from
// no installation keeps none on any port.
#[test]
fn on_adbs_own_port_the_runtime_keeps_no_gate() {
    let root = Path::new("neutral-root");
    assert_eq!(kept_for(5037, Some(root)), None);
    assert_eq!(kept_for(25_037, None), None);
    assert_eq!(kept_for(25_037, Some(root)), Some(root));
}

// The gate is looked after under the owner lock alone, and before a device opens. A process that finds
// the lock held by another Runtime ends with that, and has neither looked after a gate, which would end
// the adb server that Runtime uses, nor opened a device, which would speak to one.
#[test]
fn a_process_that_does_not_get_the_owner_lock_looks_after_no_gate() {
    let root = TempDir::new().expect("a state root");
    let did = RefCell::new(Vec::new());
    let start = || {
        start_host(
            RuntimeHostConfig::new(root.path(), b"gate-keeper-test-salt")
                .with_frame_cleaner_held_for_test(),
            || did.borrow_mut().push("the gate"),
            |_| {
                did.borrow_mut().push("the devices");
                let none = ExecutionBackendRegistry::from_assembly(ProviderAssembly {
                    instances: Vec::new(),
                    vision: None,
                    discovery: None,
                })?;
                Ok(Arc::new(none))
            },
        )
    };
    let runs = start().expect("a Runtime");
    assert_eq!(did.take(), ["the gate", "the devices"]);

    let refused = start().err().expect("the lock is held");
    assert_eq!(refused.code(), "owner_conflict");
    assert_eq!(did.take(), Vec::<&str>::new());
    runs.close().expect("it ends");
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
        began_ms: 1,
        mode: Mode::Enforce,
        allow: Vec::new(),
        check_device_registration: true,
        stand: Place::Pending,
        server: Place::Pending,
        server_started: false,
        closed: Closed::default(),
        left_servers: Vec::new(),
        protected_elsewhere: Vec::new(),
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

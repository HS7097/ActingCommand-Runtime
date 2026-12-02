// SPDX-License-Identifier: AGPL-3.0-only

// #503 UPD-START (0.12.122; contracts/instance-fact-store.md, "Application update facts"): a
// successful run of the instance's own startup package, the one its configuration registers,
// records `health.application.update_required` false before its terminal, as a store update
// package's own run does: at the same place (after the run's readings), from the same source
// (`application_update:run:<run_id>`). The run's package is the startup package when both paths
// resolve to one location.
//
// - 1: the fact true, a direct run of the registered startup package that succeeds records it
//   false from the run, before the run's terminal, and position 4a holds the instance no more; so
//   does a run that names the same file by its resolved path, as a client that resolves its path
//   (`run start`, `task-run`) sends it.
// - 2: a run of the startup package that fails leaves the fact true.
// - 3: a successful run of a package that is neither the startup package nor a store update
//   package leaves the fact true.
// - 4: so does a successful run of a copy of the startup package, byte for byte, at another
//   location.
// - 5: with the fact false (the start's seed), the startup package's success appends nothing.
// - 6: on an instance that registers no startup package, a run of the same package leaves the fact
//   true.
//
// The store update branch's own gates (`gate_store_fg2::upd1_a5_…`, `upd1_a6_…`) run unchanged.
//
// The policy fixture's instance, physical, on the manual Runtime clock; the neutral package (entry
// `home`, one tap to `terminal`) is its startup package. The device shows `home` until the run's
// tap and `terminal` after it, or `home` whatever the run taps for a run that fails. Position 4a
// holds exactly the instances whose fact is true in the evaluation's facts
// (`application_update::pending_instances`), read here from the authoritative projection.

use super::*;

const ALIAS: &str = POLICY_INSTANCE_ALIAS;
const KEY: &str = "health.application.update_required";
/// The source of the test's own write of `true` (`record_application_update_for_test`).
const TEST_TRUE: &str = "application_update:test";
const HOME: [u8; 3] = [255, 0, 0];
const TERMINAL: [u8; 3] = [0, 0, 255];

struct Bench {
    _root: TempDir,
    host: RuntimeHost,
    state: Arc<FakeState>,
    /// The manual Runtime clock. A record of the fact is observed at max(now, the previous
    /// record's observation + 1), and one observed after now is refused
    /// (`fact_observation_in_future`), so the bench moves the clock a millisecond around each
    /// write of its own (`Bench::set_true`), as time passes between a dialog and a later run.
    clock: Arc<ManualRuntimeClock>,
    /// The startup package, at the location the configuration registers.
    startup: PathBuf,
    /// The same bytes at another location.
    copy: PathBuf,
    /// Another package, neither the startup package nor a store update package.
    other: PathBuf,
}

impl Bench {
    /// A host whose instance [`ALIAS`] registers [`Bench::startup`] as its startup package when
    /// `registered`, the three packages written under its root.
    fn new(registered: bool) -> Self {
        let root = TempDir::new().expect("tempdir");
        let startup = root.path().join("startup.zip");
        fs::write(&startup, neutral_contained_task_package(true))
            .expect("write the startup package");
        let copies = root.path().join("copies");
        fs::create_dir(&copies).expect("a directory for the copy");
        let copy = copies.join("startup.zip");
        fs::copy(&startup, &copy).expect("copy the startup package");
        let other = root.path().join("other.zip");
        fs::write(&other, neutral_contained_task_package_paced(true, 2))
            .expect("write another package");
        let state = Arc::new(FakeState::default());
        state.physical_task_geometry.store(true, Ordering::Release);
        let mut startup_packages = BTreeMap::new();
        if registered {
            startup_packages.insert(
                ALIAS.to_owned(),
                ContainedTaskRequest::new(startup.to_string_lossy().into_owned())
                    .expect("the startup package request"),
            );
        }
        let clock = Arc::new(ManualRuntimeClock::new(POLICY_NOW_UNIX_MS, 0));
        let host = RuntimeHost::start(
            config(&root)
                .with_runtime_clock(clock.clone())
                .with_startup_packages(startup_packages),
            Arc::new(FakeProvider::one(ALIAS, instance_id(), Arc::clone(&state))),
        )
        .expect("runtime host");
        Self {
            _root: root,
            host,
            state,
            clock,
            startup,
            copy,
            other,
        }
    }

    /// The device shows `home` until the next run's tap, then `terminal`: the run succeeds.
    fn reaches_terminal(&self) {
        self.scene(true);
    }

    /// The device shows `home` whatever the run taps: the run never reaches `terminal`.
    fn stays_home(&self) {
        self.scene(false);
    }

    fn scene(&self, moves: bool) {
        let base = self.state.input_count.load(Ordering::Acquire);
        *self.state.pixel_script.lock().expect("pixel script") =
            Some(Arc::new(move |_capture: usize, inputs: usize| {
                let page = if moves && inputs > base {
                    TERMINAL
                } else {
                    HOME
                };
                vec![(0, page)]
            }));
    }

    /// The instance meets the update dialog: its fact true. The clock moves a millisecond before
    /// the write (past an earlier record of the bench) and a millisecond after it (a later run's
    /// record is observed past this one, and not after now).
    fn set_true(&self) {
        self.clock.advance(1);
        self.host
            .record_application_update_for_test(ALIAS, true)
            .expect("the dialog's fact");
        self.clock.advance(1);
    }

    /// A direct run of the package at `path` on [`ALIAS`].
    fn run(&self, path: &Path) -> RuntimeReceipt {
        let ids = IdentifierIssuer::new().expect("identifier issuer");
        self.host
            .process_request_for_test(
                &runtime_request(
                    &ids,
                    RuntimeOperation::run_contained_task(
                        ALIAS,
                        ids.mint_holder_id().expect("holder"),
                        ContainedTaskRequest::new(path.display().to_string())
                            .expect("task request"),
                    ),
                ),
                ConnectionId::new(1503).expect("connection"),
            )
            .expect("the run's receipt")
    }

    /// The fact as the store holds it now: its value and its source.
    fn fact(&self) -> Option<(bool, String)> {
        self.host
            .application_update_for_test(ALIAS)
            .expect("the instance fact")
    }

    /// Whether position 4a holds the instance: its fact is true in the evaluation's facts.
    fn held(&self) -> bool {
        crate::application_update::pending_instances(
            &self
                .host
                .projected_policy_facts_for_test()
                .expect("the projected facts"),
        )
        .contains(ALIAS)
    }

    /// Every publication of the key for [`ALIAS`], in ledger order: its sequence, its value and
    /// its `source_snapshot_id`.
    fn publications(&self) -> Vec<(u64, bool, String)> {
        let scope = FactScope::Instance {
            instance_id: ALIAS.to_owned(),
        };
        self.host
            .query_persisted_events_for_test(EventQuery {
                event_type: Some(EventType::FactPublished),
                ..EventQuery::default()
            })
            .expect("the fact publications")
            .iter()
            .filter_map(|event| match event.payload() {
                EventPayload::Fact(actingcommand_contract::FactPayload::Published(payload)) => {
                    let record = payload.record();
                    match &record.content {
                        FactContent::Inline {
                            value: ContractFactValue::Boolean(value),
                        } if record.key == KEY && record.scope == scope => {
                            Some((event.sequence(), *value, record.source_snapshot_id.clone()))
                        }
                        _ => None,
                    }
                }
                _ => None,
            })
            .collect()
    }

    /// Whether any run wrote the key for [`ALIAS`].
    fn any_run_write(&self) -> bool {
        self.publications()
            .iter()
            .any(|(_, _, source)| source.starts_with("application_update:run:"))
    }

    /// The sequence of the `task.completed` of the run `run_id`.
    fn completed_at(&self, run_id: RunId) -> u64 {
        self.host
            .query_persisted_events_for_test(EventQuery {
                event_type: Some(EventType::TaskCompleted),
                ..EventQuery::default()
            })
            .expect("the terminals")
            .iter()
            .find(|event| event.links().run_id() == Some(&run_id))
            .map(PersistedEvent::sequence)
            .expect("the run's task.completed")
    }

    fn close(self) {
        assert!(self.host.fatal_error().expect("runtime health").is_none());
        self.host.close().expect("close the host");
    }
}

/// The run id of a run that completed on `terminal`.
fn completed(receipt: &RuntimeReceipt) -> RunId {
    match receipt.result() {
        Some(RuntimeResult::ContainedTaskCompleted {
            task_result: TaskOutcome::Success,
            final_page: Some(page),
            run_id,
            ..
        }) if page == "neutral/terminal" => *run_id,
        _ => panic!("the run completes on terminal: {receipt:?}"),
    }
}

/// The source of the run `run_id`'s write (`application_update:run:<run_id>`).
fn run_source(run_id: RunId) -> String {
    format!(
        "application_update:run:{}",
        crate::failure_identity::identifier_text(&run_id)
    )
}

/// 1: the fact true, the registered startup package's direct run succeeds. Before its terminal
/// the run records the fact false from itself, once, and position 4a holds the instance no more.
/// The second time the run names the same file by its resolved path, as `run start` and
/// `task-run` send a package path, and it clears the fact all the same.
#[test]
fn upd_start_1_the_startup_package_s_success_clears_the_fact_from_its_run() {
    let bench = Bench::new(true);
    let resolved = fs::canonicalize(&bench.startup).expect("the resolved path");
    for path in [bench.startup.clone(), resolved] {
        bench.set_true();
        assert!(bench.held(), "{path:?}: position 4a holds the instance");
        bench.reaches_terminal();
        let run_id = completed(&bench.run(&path));
        let source = run_source(run_id);
        assert_eq!(bench.fact(), Some((false, source.clone())), "{path:?}");
        let cleared = bench
            .publications()
            .into_iter()
            .filter(|(_, value, from)| !value && *from == source)
            .map(|(sequence, ..)| sequence)
            .collect::<Vec<_>>();
        let [cleared] = cleared.as_slice() else {
            panic!("{path:?}: one clear from the run: {cleared:?}");
        };
        assert!(
            *cleared < bench.completed_at(run_id),
            "{path:?}: the fact before the terminal"
        );
        assert!(
            !bench.held(),
            "{path:?}: position 4a holds the instance no more"
        );
    }
    bench.close();
}

/// 2: the registered startup package's run fails (the device never leaves `home`): the fact stays
/// as the dialog left it and position 4a still holds the instance.
#[test]
fn upd_start_2_a_failed_startup_run_keeps_the_fact() {
    let bench = Bench::new(true);
    bench.set_true();
    bench.stays_home();
    let receipt = bench.run(&bench.startup);
    assert_ne!(
        receipt.state(),
        RuntimeReceiptState::Completed,
        "{receipt:?}"
    );
    assert_eq!(bench.fact(), Some((true, TEST_TRUE.to_owned())));
    assert!(!bench.any_run_write(), "{:?}", bench.publications());
    assert!(bench.held());
    bench.close();
}

/// 3: a package that is neither the startup package nor a store update package succeeds: the
/// fact stays true.
#[test]
fn upd_start_3_another_package_s_success_keeps_the_fact() {
    let bench = Bench::new(true);
    bench.set_true();
    bench.reaches_terminal();
    completed(&bench.run(&bench.other));
    assert_eq!(bench.fact(), Some((true, TEST_TRUE.to_owned())));
    assert!(!bench.any_run_write(), "{:?}", bench.publications());
    assert!(bench.held());
    bench.close();
}

/// 4: the startup package's bytes at another location succeed: no copy is the startup package,
/// and the fact stays true.
#[test]
fn upd_start_4_a_copy_elsewhere_keeps_the_fact() {
    let bench = Bench::new(true);
    assert_eq!(
        fs::read(&bench.copy).expect("the copy"),
        fs::read(&bench.startup).expect("the startup package"),
        "the same content"
    );
    bench.set_true();
    bench.reaches_terminal();
    completed(&bench.run(&bench.copy));
    assert_eq!(bench.fact(), Some((true, TEST_TRUE.to_owned())));
    assert!(!bench.any_run_write(), "{:?}", bench.publications());
    assert!(bench.held());
    bench.close();
}

/// 5: the fact false (the start's seed), the startup package succeeds: an ordinary start leaves no
/// record of the key.
#[test]
fn upd_start_5_with_the_fact_false_the_startup_success_appends_nothing() {
    let bench = Bench::new(true);
    let before = bench.publications();
    assert_eq!(bench.fact().map(|(value, _)| value), Some(false));
    bench.reaches_terminal();
    completed(&bench.run(&bench.startup));
    assert_eq!(bench.publications(), before, "nothing is appended");
    assert_eq!(bench.fact().map(|(value, _)| value), Some(false));
    bench.close();
}

/// 6: an instance that registers no startup package: a run of the same package at the same
/// location succeeds and the fact stays true.
#[test]
fn upd_start_6_an_instance_without_a_startup_package_keeps_the_fact() {
    let bench = Bench::new(false);
    bench.set_true();
    bench.reaches_terminal();
    completed(&bench.run(&bench.startup));
    assert_eq!(bench.fact(), Some((true, TEST_TRUE.to_owned())));
    assert!(!bench.any_run_write(), "{:?}", bench.publications());
    assert!(bench.held());
    bench.close();
}

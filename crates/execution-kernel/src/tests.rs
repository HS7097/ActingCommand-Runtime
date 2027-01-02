// SPDX-License-Identifier: AGPL-3.0-only

use super::*;
use actingcommand_contract::{
    ApplicationLifecycleAction, IdentifierIssuer, InputAction, InstanceId,
};
use actingcommand_device::{
    CaptureBackend, CaptureBackendName, DeviceError, DeviceResult, Frame, InputBackend, PixelFormat,
};
use std::collections::BTreeMap;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::{Arc, Mutex};

// Workflow #381 B (EXEC-I2): the scripted emulator controller shared with runtime-host
// (HOST-I1) and actingctl's gate binary.
#[allow(dead_code)]
#[path = "../../../tests/support/emulator_controller.rs"]
mod emulator_controller;

// Workflow #381 B, test plan E-2 G2.
mod gate_381b;

// Workflow #373 NAV-3b, test rows N3b-1 and N3b-2.
mod gate_373_nav3b;

// Workflow #387 D1c-F: a plan that fails to prepare is a Runtime-internal error.
mod gate_387_d1cf;

// Workflow #390 LAB-2 item 7 (exec key 77): navigation readers accept a REC-4 `offset` click.
mod gate_390_navoffset;

// #411 A21 (exec key 101): an online observation keeps its required evidence first; explicit
// targets never decide its outcome.
mod gate_411_a21;

// #411 Lab L5a (host key 120): an observation transaction's frames of different sizes fail it.
mod gate_411_lab_l5;

// Workflow #392 DA-5ab: the Lab's observation brings its frames to the package's base.
mod gate_392_da5ab;

// #411 Lab L2 (exec key 90): the drive reader and the online observation take a segmented drag.
mod gate_lab_l2;

// #411 Lab L3 (exec key 97): the drive reader's long press is pressed as a long tap.
mod gate_lab_l3;

// Test plan v2.2 E-1 G8 (exec key 13): the failure-frame comparison.
mod gate_e1_failure_frames;

// #463 RG-1: `recognize` answers the box of a text it located.
mod gate_463_rg1;

// Workflow #463 SEL-GRID G1: a shared read's name boxes through the vision boundary.
mod gate_463_g1;

// Workflow #463 SEL-GRID G2: a shared read's lines through the vision boundary.
mod gate_463_g2;

// Workflow #522 C1: the kernel's sweep of a display's factor, on scores a function gives and on a
// frame drawn here.
mod gate_522_c1;

// Workflow #522, since 0.12.198: the factor the places of a calibration's marks give, on frames
// drawn here.
mod gate_522_refine;

/// One instant for the crate's gates to count their own clocks' times from: an `Instant` has no
/// other source than the system's, so it is taken here once; nothing is measured against it.
pub(crate) fn counted_from() -> std::time::Instant {
    static ORIGIN: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new();
    *ORIGIN.get_or_init(std::time::Instant::now)
}

/// A scheduler-shaped step witness for driving the kernel's write entries directly.
#[cfg(test)]
fn step_witness() -> Arc<actingcommand_contract::FencedWrite> {
    let issuer = IdentifierIssuer::new().expect("ids");
    Arc::new(actingcommand_contract::issue_fenced_write(
        actingcommand_contract::LeaseToken::new(
            *issuer.mint_owner_epoch().expect("epoch").transport(),
            *issuer.mint_lease_id().expect("lease").transport(),
            *issuer.mint_instance_id().expect("instance").transport(),
            *issuer.mint_holder_id().expect("holder").transport(),
            100,
        )
        .expect("test step token"),
        1,
        std::num::NonZeroU64::new(1).expect("step"),
        actingcommand_contract::FencedWritePurpose::Business,
    ))
}

#[derive(Default)]
struct FakeState {
    input_selection: Option<actingcommand_device::InputSelectionContext>,
    capture_selection: Option<actingcommand_device::CaptureSelectionContext>,
    input_opens: usize,
    capture_opens: usize,
    input_calls: usize,
    capture_calls: usize,
    capture_closes: usize,
    input_closes: usize,
    application_calls: usize,
    application_observed_input_closes: usize,
    application_observed_capture_closes: usize,
    fail_input_open: bool,
    fail_capture_open: bool,
    fail_input: bool,
    fail_capture: bool,
    fail_application: bool,
    fail_close: bool,
    panic_input: bool,
    panic_capture: bool,
    /// Workflow #479 F-3a fix round 2: the capture refuses its picture as no frame
    /// (`FrameRefusal::AllBlack`) and holds nothing.
    refuse_capture: bool,
}

#[test]
fn kernel_close_preserves_each_failed_instance() {
    let state = Arc::new(Mutex::new(FakeState {
        fail_close: true,
        ..FakeState::default()
    }));
    let first = instance();
    let second = instance();
    let kernel = kernel(
        Arc::clone(&state),
        &[
            ("node.a", first, "private-a"),
            ("node.b", second, "private-b"),
        ],
    );
    kernel
        .input("node.a", InputAction::Reset, step_witness())
        .expect("first input");
    kernel
        .input("node.b", InputAction::Reset, step_witness())
        .expect("second input");
    let mut error = kernel.close().expect_err("two close failures");
    assert_eq!(error.code().as_str(), "input_backend_close_failed");
    assert!(error.is_fatal());
    assert_eq!(error.secondary_code(), None);
    let outcomes = error.take_closed_sessions();
    assert_eq!(outcomes.len(), 2);
    assert!(outcomes.iter().any(|(id, _)| *id == first));
    assert!(outcomes.iter().any(|(id, _)| *id == second));
    assert!(
        outcomes
            .iter()
            .all(|(_, result)| result.code() == error.code())
    );
    assert!(!Arc::ptr_eq(
        outcomes[0].1.recorded_event(),
        outcomes[1].1.recorded_event()
    ));
    assert!(error.take_closed_sessions().is_empty());
    let mut repeated = kernel.close().expect_err("cached terminal failure");
    assert_eq!(repeated.take_closed_sessions().len(), 2);
    drop(kernel);
    let state = state.lock().expect("state");
    assert_eq!(state.input_calls, 2);
    assert_eq!(state.input_closes, 2);
}

struct FakeProvider {
    state: Arc<Mutex<FakeState>>,
    instances: BTreeMap<String, ResolvedExecutionInstance>,
    /// Workflow #381 B (EXEC-I2): the one discovery-bound instance whose emulator the scripted
    /// controller drives (control, state read, rebind, discovery), if any.
    emulator: Option<(String, Arc<emulator_controller::FakeEmulatorController>)>,
}

// Defect regressions D02/D08/D09/D14: PR298 review 5120590779, Workflow #257 C1B9 v16.
#[test]
fn c1b9_d02_readonly_close_authority() {
    let issuer = actingcommand_contract::IdentifierIssuer::new().expect("ids");
    let close_witness = std::sync::Arc::new(actingcommand_contract::issue_fenced_write(
        actingcommand_contract::LeaseToken::new(
            *issuer.mint_owner_epoch().expect("epoch").transport(),
            *issuer.mint_lease_id().expect("lease").transport(),
            *issuer.mint_instance_id().expect("instance").transport(),
            *issuer.mint_holder_id().expect("holder").transport(),
            100,
        )
        .expect("test close token"),
        1,
        std::num::NonZeroU64::new(1).expect("step"),
        actingcommand_contract::FencedWritePurpose::ResourceClose,
    ));
    let state = Arc::new(Mutex::new(FakeState {
        fail_capture: true,
        ..FakeState::default()
    }));
    let id = instance();
    let kernel = kernel(Arc::clone(&state), &[("node.a", id, "private-a")]);
    let failure = kernel
        .capture_retained("node.a")
        .expect_err("capture failure returned to owner");
    assert_eq!(state.lock().expect("state").capture_closes, 0);
    assert!(kernel.has_session(id).expect("owned session"));
    assert_eq!(kernel.owned_instance_ids().expect("owned instances"), [id]);
    assert!(
        kernel
            .has_owned_resources(id)
            .expect("retained capture resources")
    );
    let error = kernel.finish_failed_capture(
        failure,
        actingcommand_device::DeviceCloseAuthority::LocalOnly,
    );
    assert_eq!(error.code().as_str(), "capture_backend_operation_failed");
    assert_eq!(state.lock().expect("state").capture_closes, 1);
    assert!(
        kernel
            .owned_instance_ids()
            .expect("retired instances")
            .is_empty()
    );
    kernel
        .close_after_resource_retirement()
        .expect("local final close");

    // Workflow #269 INPUT-FAILURE-CLOSE-v1: retained input regressions.
    // First red: https://github.com/HS7097/ActingCommand-Workflow/issues/269#issuecomment-5575761897
    for open_failure in [false, true] {
        let state = Arc::new(Mutex::new(FakeState {
            fail_input_open: open_failure,
            fail_input: !open_failure,
            ..FakeState::default()
        }));
        let id = instance();
        let retained = self::kernel(Arc::clone(&state), &[("node.a", id, "private-a")]);
        retained.capture("node.a").expect("capture already open");
        let error = retained
            .input_prepared_retained_with_registration_guard(
                "node.a",
                retained
                    .prepare_input(InputAction::Reset)
                    .expect("input plan"),
                step_witness(),
                (),
            )
            .expect_err("input failure returned to close owner");
        assert_eq!(
            error.code().as_str(),
            if open_failure {
                "input_backend_open_failed"
            } else {
                "input_backend_operation_failed"
            }
        );
        assert!(error.cleanup_cause().is_none());
        assert_eq!(state.lock().expect("state").capture_closes, 0);
        assert_eq!(state.lock().expect("state").input_closes, 0);
        let observation = retained
            .capture_retained("node.a")
            .expect_err("observer cannot consume close handoff");
        assert_eq!(
            observation.code().as_str(),
            "execution_session_close_pending"
        );
        assert!(!observation.is_fatal());
        assert_eq!(state.lock().expect("state").capture_closes, 0);
        assert!(
            retained
                .has_owned_resources(id)
                .expect("actual retained session")
        );
        let closed = retained
            .close_instance(
                id,
                actingcommand_device::DeviceCloseAuthority::FencedDeviceWrite(
                    std::sync::Arc::clone(&close_witness),
                ),
            )
            .expect("owner supplied close authority");
        assert_eq!(closed.resource_count(), if open_failure { 1 } else { 2 });
        assert_eq!(state.lock().expect("state").capture_closes, 1);
        assert_eq!(
            state.lock().expect("state").input_closes,
            usize::from(!open_failure)
        );
        assert!(!retained.has_owned_resources(id).expect("retired session"));
        retained
            .close_after_resource_retirement()
            .expect("retired kernel");
    }
}

#[test]
fn c1b9_d08_panic_owner() {
    let state = Arc::new(Mutex::new(FakeState {
        panic_capture: true,
        ..FakeState::default()
    }));
    let id = instance();
    let kernel = kernel(Arc::clone(&state), &[("node.a", id, "private-a")]);
    let error = kernel
        .capture("node.a")
        .expect_err("panic must remain a typed failure");
    assert_eq!(
        error.secondary_code().map(|code| code.as_str()),
        Some("execution_session_panicked")
    );
    assert_eq!(
        error.resource_quiescence(),
        Some(actingcommand_contract::ResourceQuiescence::Unconfirmed)
    );
    assert!(!error.lifecycle_causes().is_empty());
    assert!(kernel.close().is_err());
}

#[test]
fn c1b9_d09_close_terminal_cache() {
    // Also retain the same terminal close result when application preparation consumed
    // the backends. First red: Workflow #314 issuecomment-5952556777.
    for (fail_close, prepare_application) in
        [(false, false), (true, false), (false, true), (true, true)]
    {
        let state = Arc::new(Mutex::new(FakeState {
            fail_close,
            ..FakeState::default()
        }));
        let id = instance();
        let kernel = kernel(Arc::clone(&state), &[("node.a", id, "private-a")]);
        kernel
            .input("node.a", InputAction::Reset, step_witness())
            .expect("input");
        let session = kernel.session_for_test("node.a").expect("session");
        let preparation = prepare_application.then(|| {
            session.prepare_application_resources(
                actingcommand_device::DeviceCloseAuthority::LocalOnly,
                None,
            )
        });
        let first =
            session.close_with_authority(actingcommand_device::DeviceCloseAuthority::LocalOnly);
        let second =
            session.close_with_authority(actingcommand_device::DeviceCloseAuthority::LocalOnly);
        assert_eq!(first, second);
        if let Some(Err(prepared)) = preparation.as_ref() {
            assert_eq!(
                first.as_ref().expect_err("cached preparation failure"),
                prepared
            );
            assert_eq!(
                prepared.resource_quiescence(),
                Some(actingcommand_contract::ResourceQuiescence::Unconfirmed)
            );
        }
        if let (Err(first), Err(second)) = (&first, &second) {
            assert_eq!(first.resource_count(), 1);
            assert_eq!(first.resource_count(), second.resource_count());
            assert_eq!(
                first.failure_context().resource_dispositions(),
                second.failure_context().resource_dispositions()
            );
            assert!(Arc::ptr_eq(first.recorded_event(), second.recorded_event()));
            assert!(Arc::ptr_eq(
                &first.lifecycle_causes()[0].recorded_event,
                &second.lifecycle_causes()[0].recorded_event
            ));
        }
        assert_eq!(state.lock().expect("state").input_closes, 1);
        let _ = kernel.close();
    }
}

#[test]
fn c1b9_d14_occurrence_folding() {
    use actingcommand_device::{
        DeviceResourceClosePhase, DeviceResourceKind, DeviceResourceQuiescence,
    };
    let device = DeviceError::fatal("same native detail").with_resource_close_cause(
        DeviceResourceKind::VendorStdio,
        DeviceResourceClosePhase::RestoreCrt,
        "nemu_ipc",
        None,
        None,
        DeviceResourceQuiescence::Unconfirmed,
        1,
    );
    let cloned = device.clone();
    let first =
        ExecutionKernelError::device(ExecutionKernelCode::ApplicationAdbBaselineFailed, &device);
    let second = ExecutionKernelError::device(ExecutionKernelCode::NemuSessionCloseFailed, &cloned);
    assert!(Arc::ptr_eq(
        &first.lifecycle_causes()[0].recorded_event,
        &second.lifecycle_causes()[0].recorded_event
    ));
    let combined = ExecutionKernelError::merge(first, second);
    assert_eq!(combined.lifecycle_causes().len(), 1);
    assert_eq!(combined.resource_count(), 1);
    let distinct = DeviceError::fatal("same native detail").with_resource_close_cause(
        DeviceResourceKind::VendorStdio,
        DeviceResourceClosePhase::RestoreCrt,
        "nemu_ipc",
        None,
        None,
        DeviceResourceQuiescence::Unconfirmed,
        1,
    );
    assert_eq!(
        ExecutionKernelError::merge(
            combined,
            ExecutionKernelError::device(ExecutionKernelCode::NemuSessionCloseFailed, &distinct)
        )
        .lifecycle_causes()
        .len(),
        2
    );

    // Workflow #342 D1 first red: issuecomment-5974667337. Partial overlap includes
    // summary-only failures and successful close contributions, which have no causes.
    let a = DeviceError::transient("operation A")
        .with_resource_summary(DeviceResourceQuiescence::Unconfirmed, 3);
    let b = DeviceError::transient("operation B")
        .with_resource_summary(DeviceResourceQuiescence::Confirmed, 2);
    let c = DeviceError::transient("operation C")
        .with_resource_summary(DeviceResourceQuiescence::Confirmed, 4);
    let left = a.clone().merge_resource_cleanup(b.clone());
    let right = b.clone().merge_resource_cleanup(c.clone());
    let union = left.clone().merge_resource_cleanup(right.clone());
    assert_eq!(union.resource_count(), 9);
    let closed = ExecutionResourceCloseOutcome::confirmed(2);
    let left = ExecutionKernelError::device(
        actingcommand_contract::codes::SharedCode::InputBackendOperationFailed,
        &left,
    )
    .with_close_outcome(&closed);
    let right = ExecutionKernelError::device(
        actingcommand_contract::codes::SharedCode::InputBackendOperationFailed,
        &right,
    )
    .with_close_outcome(&closed);
    let combined = ExecutionKernelError::merge(left, right);
    assert_eq!(combined.resource_count(), 11);
    assert_eq!(
        combined.resource_quiescence(),
        Some(actingcommand_contract::ResourceQuiescence::Unconfirmed)
    );
    assert_eq!(
        combined.failure_context().resource_dispositions(),
        Some(vec![
            actingcommand_contract::ResourceDisposition {
                scope: actingcommand_contract::ResourceDispositionScope::OperationResources,
                resource_count: 9,
                quiescence: actingcommand_contract::ResourceQuiescence::Unconfirmed,
            },
            actingcommand_contract::ResourceDisposition {
                scope: actingcommand_contract::ResourceDispositionScope::SessionBackends,
                resource_count: 2,
                quiescence: actingcommand_contract::ResourceQuiescence::Confirmed,
            },
        ])
    );
    let repeated = ExecutionKernelError::merge(combined.clone(), combined);
    assert_eq!(repeated.resource_count(), 11);
    let a = actingcommand_device::DeviceResourceCloseOutcome::confirmed(1);
    let b = actingcommand_device::DeviceResourceCloseOutcome::confirmed(2);
    let c = actingcommand_device::DeviceResourceCloseOutcome::confirmed(3);
    let left = a.combine(b.clone());
    let right = b.combine(c);
    let closed = left.combine(right);
    assert_eq!(closed.resource_count(), 6);
    assert_eq!(closed.clone().combine(closed).resource_count(), 6);
}

impl FakeProvider {
    fn new(state: Arc<Mutex<FakeState>>, instances: &[(&str, InstanceId, &str)]) -> Self {
        Self {
            state,
            instances: instances
                .iter()
                .map(|(alias, instance_id, endpoint)| {
                    (
                        (*alias).to_string(),
                        ResolvedExecutionInstance::new(*instance_id, *endpoint),
                    )
                })
                .collect(),
            emulator: None,
        }
    }

    /// Workflow #381 B (EXEC-I2): `instance_alias` becomes discovery-bound, its emulator driven
    /// by `controller`.
    fn with_emulator(
        mut self,
        instance_alias: &str,
        controller: Arc<emulator_controller::FakeEmulatorController>,
    ) -> Self {
        self.emulator = Some((instance_alias.to_owned(), controller));
        self
    }

    fn emulator_of(
        &self,
        instance_alias: &str,
    ) -> Option<&emulator_controller::FakeEmulatorController> {
        self.emulator
            .as_ref()
            .filter(|(alias, _)| alias == instance_alias)
            .map(|(_, controller)| controller.as_ref())
    }
}

/// Workflow #381 B (EXEC-I2): the discovery binding of the fake emulator instance.
fn fake_emulator_binding() -> DiscoveredInstanceBinding {
    DiscoveredInstanceBinding::new(0, "fixture", "1.0.0", "C:/fixture/MuMuManager.exe")
}

impl ExecutionBackendProvider for FakeProvider {
    fn instance_aliases(&self) -> Vec<String> {
        self.instances.keys().cloned().collect()
    }

    fn resolve(&self, instance_alias: &str) -> Option<ResolvedExecutionInstance> {
        let resolved = self.instances.get(instance_alias).cloned()?;
        let Some(controller) = self.emulator_of(instance_alias) else {
            return Some(resolved);
        };
        Some(match controller.bound_port() {
            Some(port) => resolved.with_adb_endpoint(
                ResolvedAdbEndpoint::new("127.0.0.1", port, false)
                    .with_discovered_binding(fake_emulator_binding()),
            ),
            None => resolved.with_pending_endpoint(PendingAdbEndpoint::new(
                "127.0.0.1",
                fake_emulator_binding(),
            )),
        })
    }

    fn control_instance(
        &self,
        instance_alias: &str,
        action: actingcommand_contract::EmulatorInstanceAction,
    ) -> EmulatorControlResult<EmulatorControlOutcome> {
        match self.emulator_of(instance_alias) {
            Some(controller) => controller.control(0, action),
            None => Err(EmulatorControlFailure::without_output(
                DeviceError::fatal("emulator control unsupported by this provider")
                    .with_diagnostic(
                        actingcommand_device::DeviceErrorCategory::Protocol,
                        crate::ExecutionKernelLocation::EmulatorControlSupport.location(),
                    ),
                0,
            )),
        }
    }

    fn read_instance_state(&self, instance_alias: &str) -> DeviceResult<InstanceState> {
        match self.emulator_of(instance_alias) {
            Some(controller) => controller.read_state(),
            None => Err(DeviceError::fatal("emulator state read unsupported")),
        }
    }

    fn rebind_discovered_endpoint(
        &self,
        instance_alias: &str,
        adb_port: Option<u16>,
    ) -> DeviceResult<()> {
        let controller = self
            .emulator_of(instance_alias)
            .ok_or_else(|| DeviceError::fatal("endpoint rebinding unsupported"))?;
        controller.rebind(adb_port);
        Ok(())
    }

    fn discover_instances(
        &self,
    ) -> Result<ProviderInstanceDiscovery, Box<InstanceDiscoveryFailure>> {
        let Some((_, controller)) = &self.emulator else {
            return Err(Box::new(InstanceDiscoveryFailure {
                code: "instance_discovery_unavailable",
                error: DeviceError::fatal("instance discovery unsupported"),
            }));
        };
        controller.note(emulator_controller::EmulatorCall::Discover);
        let adb_port = controller.bound_port();
        Ok(ProviderInstanceDiscovery {
            provider_version: "1.0.0".to_owned(),
            instances: vec![ProviderDiscoveredInstance {
                instance_index: 0,
                instance_name: "fixture".to_owned(),
                adb_host: adb_port.map(|_| "127.0.0.1".to_owned()),
                adb_port,
                running: adb_port.is_some(),
                denied_although_started: false,
                android_version: None,
            }],
        })
    }

    fn open_input(
        &self,
        _instance_alias: &str,
    ) -> DeviceResult<actingcommand_device::OpenedBackend<Box<dyn InputBackend>>> {
        let open = || -> DeviceResult<Box<dyn InputBackend>> {
            let mut state = self.state.lock().expect("state");
            state.input_opens += 1;
            if state.fail_input_open {
                return Err(DeviceError::fatal("private input open detail"));
            }
            drop(state);
            Ok(Box::new(FakeInput {
                state: Arc::clone(&self.state),
            }))
        };
        let result: DeviceResult<Box<dyn InputBackend>> = open();
        result.map(|backend| {
            actingcommand_device::OpenedBackend::unobserved(
                backend,
                actingcommand_contract::BackendOpenEntry::Input,
            )
        })
    }

    fn open_capture(
        &self,
        _instance_alias: &str,
        _memory: Option<&actingcommand_device::FrameMemoryBudget>,
    ) -> DeviceResult<actingcommand_device::OpenedBackend<Box<dyn CaptureBackend>>> {
        let open = || -> DeviceResult<Box<dyn CaptureBackend>> {
            let mut state = self.state.lock().expect("state");
            state.capture_opens += 1;
            if state.fail_capture_open {
                return Err(DeviceError::fatal("private capture open detail"));
            }
            drop(state);
            Ok(Box::new(FakeCapture {
                state: Arc::clone(&self.state),
                closed: false,
            }))
        };
        let result: DeviceResult<Box<dyn CaptureBackend>> = open();
        result.map(|backend| {
            actingcommand_device::OpenedBackend::unobserved(
                backend,
                actingcommand_contract::BackendOpenEntry::Capture,
            )
        })
    }

    fn control_application(
        &self,
        _witness: &actingcommand_contract::FencedWrite,
        _instance_alias: &str,
        _action: ApplicationLifecycleAction,
    ) -> DeviceResult<()> {
        let mut state = self.state.lock().expect("state");
        state.application_calls += 1;
        state.application_observed_input_closes = state.input_closes;
        state.application_observed_capture_closes = state.capture_closes;
        if state.fail_application {
            Err(DeviceError::fatal("private application failure"))
        } else {
            Ok(())
        }
    }
}

struct FakeInput {
    state: Arc<Mutex<FakeState>>,
}

impl FakeInput {
    fn execute(&mut self) -> DeviceResult<()> {
        let mut state = self.state.lock().expect("state");
        state.input_calls += 1;
        if state.panic_input {
            drop(state);
            panic!("private input panic detail");
        }
        if state.fail_input {
            Err(DeviceError::transient("private input failure detail"))
        } else {
            Ok(())
        }
    }
}

impl InputBackend for FakeInput {
    fn selection_context(&self) -> Option<actingcommand_device::InputSelectionContext> {
        self.state.lock().expect("state").input_selection.clone()
    }

    fn tap(
        &mut self,
        _witness: &actingcommand_contract::FencedWrite,
        _x: i32,
        _y: i32,
    ) -> DeviceResult<()> {
        self.execute()
    }

    fn long_tap(
        &mut self,
        _witness: &actingcommand_contract::FencedWrite,
        _x: i32,
        _y: i32,
        _duration_ms: u64,
    ) -> DeviceResult<()> {
        self.execute()
    }

    fn swipe(
        &mut self,
        _witness: &actingcommand_contract::FencedWrite,
        _x1: i32,
        _y1: i32,
        _x2: i32,
        _y2: i32,
        _duration_ms: u64,
    ) -> DeviceResult<()> {
        self.execute()
    }

    fn key(
        &mut self,
        _witness: &actingcommand_contract::FencedWrite,
        _key: &str,
    ) -> DeviceResult<()> {
        self.execute()
    }

    fn text(
        &mut self,
        _witness: &actingcommand_contract::FencedWrite,
        _text: &str,
    ) -> DeviceResult<()> {
        self.execute()
    }

    fn reset(&mut self, _witness: &actingcommand_contract::FencedWrite) -> DeviceResult<()> {
        self.execute()
    }

    fn close_once(
        &mut self,
        _authority: actingcommand_device::DeviceCloseAuthority,
    ) -> DeviceResult<actingcommand_device::DeviceResourceCloseOutcome> {
        let mut state = self.state.lock().expect("state");
        state.input_closes += 1;
        if state.fail_close {
            Err(DeviceError::fatal("private close failure detail"))
        } else {
            Ok(actingcommand_device::DeviceResourceCloseOutcome::confirmed(
                1,
            ))
        }
    }
}

struct FakeCapture {
    state: Arc<Mutex<FakeState>>,
    closed: bool,
}

impl CaptureBackend for FakeCapture {
    fn capture(&mut self) -> DeviceResult<Frame> {
        let mut state = self.state.lock().expect("state");
        state.capture_calls += 1;
        assert!(!state.panic_capture, "private capture panic detail");
        if state.fail_capture {
            return Err(DeviceError::transient("private capture failure detail"));
        }
        if state.refuse_capture {
            return Err(DeviceError::transient("private refused picture detail")
                .with_frame_refused(actingcommand_device::FrameRefusal::AllBlack));
        }
        let selection = state.capture_selection.clone();
        drop(state);
        let mut frame = Frame::from_pixels(
            2,
            1,
            vec![1, 2, 3, 4, 5, 6],
            PixelFormat::Rgb8,
            CaptureBackendName::AdbScreencap,
        )?;
        frame.selection = selection.map(Arc::new);
        Ok(frame)
    }

    fn close_once(
        &mut self,
        _authority: actingcommand_device::DeviceCloseAuthority,
    ) -> DeviceResult<actingcommand_device::DeviceResourceCloseOutcome> {
        if !self.closed {
            self.closed = true;
            self.state.lock().expect("state").capture_closes += 1;
        }
        Ok(actingcommand_device::DeviceResourceCloseOutcome::confirmed(
            1,
        ))
    }
}

impl Drop for FakeCapture {
    fn drop(&mut self) {
        if !self.closed {
            self.state.lock().expect("state").capture_closes += 1;
        }
    }
}

fn instance() -> InstanceId {
    *IdentifierIssuer::new()
        .expect("issuer")
        .mint_instance_id()
        .expect("instance")
        .transport()
}

fn kernel(state: Arc<Mutex<FakeState>>, instances: &[(&str, InstanceId, &str)]) -> ExecutionKernel {
    ExecutionKernel::new(Arc::new(FakeProvider::new(state, instances)))
}

#[test]
fn input_and_capture_open_lazily_once_and_share_one_daemon_session() {
    let state = Arc::new(Mutex::new(FakeState::default()));
    let input_selection = actingcommand_device::InputSelectionContext {
        backend: actingcommand_device::TouchBackendName::AdbShellInput,
        serial: "neutral-input-selected".to_owned(),
    };
    let capture_selection = actingcommand_device::CaptureSelectionContext {
        nemu_frame: None,
        requested: actingcommand_device::CaptureBackendChoice::Adb,
        configured_adb: "configured-adb".to_owned(),
        configured_serial: None,
        resolved_adb: "resolved-adb".to_owned(),
        selected_serial: "neutral-capture-selected".to_owned(),
        mumu: None,
    };
    state.lock().unwrap().input_selection = Some(input_selection.clone());
    state.lock().unwrap().capture_selection = Some(capture_selection.clone());
    let instance_id = instance();
    let kernel = kernel(Arc::clone(&state), &[("node.a", instance_id, "private-a")]);
    assert_eq!(
        kernel.resolve("node.a").expect("resolve").instance_id(),
        instance_id
    );
    assert_eq!(state.lock().expect("state").input_opens, 0);

    let selected = kernel
        .input_prepared(
            "node.a",
            kernel.prepare_input(InputAction::Reset).unwrap(),
            step_witness(),
        )
        .expect("first input");
    assert_eq!(selected.selection, Some(input_selection));
    kernel
        .input("node.a", InputAction::Tap { x: 1, y: 2 }, step_witness())
        .expect("second input");
    let first = kernel.capture("node.a").expect("first capture");
    let second = kernel.capture("node.a").expect("second capture");
    assert_eq!((first.width, first.height), (2, 1));
    assert_eq!((second.width, second.height), (2, 1));
    assert_eq!(first.selection.as_deref(), Some(&capture_selection));
    assert_eq!(second.selection.as_deref(), Some(&capture_selection));

    let snapshot = state.lock().expect("state");
    assert_eq!(snapshot.input_opens, 1);
    assert_eq!(snapshot.capture_opens, 1);
    assert_eq!(snapshot.input_calls, 2);
    assert_eq!(snapshot.capture_calls, 2);
    drop(snapshot);
    kernel.close().expect("close");
    kernel.close().expect("idempotent close");
    assert_eq!(state.lock().expect("state").input_closes, 1);
}

#[test]
fn application_lifecycle_is_serialized_by_the_daemon_session_and_invalidates_backends() {
    let state = Arc::new(Mutex::new(FakeState::default()));
    let kernel = kernel(
        Arc::clone(&state),
        &[("neutral.instance", instance(), "private-endpoint")],
    );
    kernel
        .input("neutral.instance", InputAction::Reset, step_witness())
        .expect("open input");
    kernel.capture("neutral.instance").expect("open capture");

    let session = kernel
        .session_for_test("neutral.instance")
        .expect("original session");
    kernel
        .prepare_application_resources(
            session.resolved().instance_id(),
            actingcommand_device::DeviceCloseAuthority::LocalOnly,
            None,
        )
        .expect("local fixture backends prepared by owner");

    kernel
        .control_application(
            "neutral.instance",
            ApplicationLifecycleAction::Restart,
            step_witness(),
        )
        .expect("application restart");

    assert!(Arc::ptr_eq(
        &session,
        &kernel
            .session_for_test("neutral.instance")
            .expect("same session")
    ));

    let snapshot = state.lock().expect("state");
    assert_eq!(snapshot.application_calls, 1);
    assert_eq!(snapshot.application_observed_input_closes, 1);
    assert_eq!(snapshot.application_observed_capture_closes, 1);
    drop(snapshot);
    kernel.close().expect("close");
}

#[test]
fn instance_sessions_are_partitioned_and_identity_mismatch_is_fatal() {
    let state = Arc::new(Mutex::new(FakeState::default()));
    let first = instance();
    let second = instance();
    let kernel = kernel(
        Arc::clone(&state),
        &[
            ("node.a", first, "private-a"),
            ("node.b", second, "private-b"),
            ("node.a.shadow", first, "different-private-endpoint"),
        ],
    );
    kernel
        .input("node.a", InputAction::Reset, step_witness())
        .expect("first instance");
    kernel
        .input("node.b", InputAction::Reset, step_witness())
        .expect("second instance");
    assert_eq!(state.lock().expect("state").input_opens, 2);
    assert_eq!(
        kernel
            .capture("node.a.shadow")
            .expect_err("identity mismatch")
            .code()
            .as_str(),
        "execution_instance_identity_mismatch"
    );
    assert_eq!(
        kernel
            .capture("missing")
            .expect_err("unknown")
            .code()
            .as_str(),
        "execution_instance_unknown"
    );
    kernel.close().expect("close");
}

#[test]
fn input_failure_returns_original_error_then_later_input_uses_fresh_session() {
    let state = Arc::new(Mutex::new(FakeState {
        fail_input: true,
        ..FakeState::default()
    }));
    let kernel = kernel(Arc::clone(&state), &[("node.a", instance(), "private-a")]);
    let error = kernel
        .input("node.a", InputAction::Reset, step_witness())
        .expect_err("input failure");
    assert_eq!(error.code().as_str(), "input_backend_operation_failed");
    assert!(!error.is_fatal());
    assert!(!format!("{error:?} {error}").contains("private input failure detail"));
    {
        let mut snapshot = state.lock().expect("state");
        snapshot.fail_input = false;
        assert_eq!(snapshot.input_opens, 1);
        assert_eq!(snapshot.input_calls, 1);
        assert_eq!(snapshot.input_closes, 1);
    }
    kernel
        .input("node.a", InputAction::Reset, step_witness())
        .expect("separate input uses a fresh session");
    let snapshot = state.lock().expect("state");
    assert_eq!(snapshot.input_opens, 2);
    assert_eq!(snapshot.input_calls, 2);
    assert_eq!(snapshot.input_closes, 1);
    drop(snapshot);
    kernel.close().expect("close replacement session");
    assert_eq!(state.lock().expect("state").input_closes, 2);
}

#[test]
fn segmented_swipe_capability_failure_preserves_device_detail() {
    let state = Arc::new(Mutex::new(FakeState::default()));
    let kernel = kernel(Arc::clone(&state), &[("node.a", instance(), "private-a")]);
    let error = kernel
        .input(
            "node.a",
            InputAction::SingleTouchDragWithVerticalBrakeV1 {
                x1: 10,
                y1: 200,
                x2: 100,
                y2: 200,
                x3: 100,
                y3: 100,
                horizontal_duration_ms: 200,
                corner_hold_ms: 150,
                brake_distance_px: 100,
                brake_duration_ms: 200,
                slope_in: 2,
                slope_out: 0,
            },
            step_witness(),
        )
        .expect_err("segmented swipe capability rejection");

    assert_eq!(error.code().as_str(), "input_backend_operation_failed");
    let detail = error.diagnostic_detail().expect("capability detail");
    assert_eq!(detail.category(), "protocol");
    assert_eq!(detail.stage().as_str(), "input_segmented_swipe_capability");
    assert_eq!(detail.backend(), "input_backend");
    assert_eq!(detail.operation(), "segmented_swipe");
    // Ledger revision 3: the fixed summary is Runtime text and is not persisted, so this
    // failure carries no native text.
    assert!(error.native_detail().is_none());
    let snapshot = state.lock().expect("state");
    assert_eq!(snapshot.input_calls, 0);
    assert_eq!(snapshot.input_closes, 1);
}

#[test]
fn failed_input_open_is_retired_before_separate_capture() {
    let state = Arc::new(Mutex::new(FakeState {
        fail_input_open: true,
        ..FakeState::default()
    }));
    let kernel = kernel(Arc::clone(&state), &[("node.a", instance(), "private-a")]);

    let error = kernel
        .input("node.a", InputAction::Reset, step_witness())
        .expect_err("input open failure");
    assert_eq!(error.code().as_str(), "input_backend_open_failed");
    assert!(error.is_fatal());
    assert!(!format!("{error:?} {error}").contains("private input open detail"));
    {
        let mut snapshot = state.lock().expect("state");
        assert_eq!(snapshot.input_opens, 1);
        assert_eq!(snapshot.input_calls, 0);
        assert_eq!(snapshot.capture_opens, 0);
        snapshot.fail_input_open = false;
    }

    let frame = kernel
        .capture("node.a")
        .expect("separate capture uses a fresh session");
    assert_eq!((frame.width, frame.height), (2, 1));
    let snapshot = state.lock().expect("state");
    assert_eq!(snapshot.input_opens, 1);
    assert_eq!(snapshot.input_calls, 0);
    assert_eq!(snapshot.capture_opens, 1);
    assert_eq!(snapshot.capture_calls, 1);
    drop(snapshot);
    kernel.close().expect("close replacement session");
}

#[test]
fn capture_failure_returns_original_error_then_later_capture_uses_fresh_session() {
    let state = Arc::new(Mutex::new(FakeState {
        fail_capture: true,
        ..FakeState::default()
    }));
    let kernel = kernel(Arc::clone(&state), &[("node.a", instance(), "private-a")]);
    kernel
        .input("node.a", InputAction::Reset, step_witness())
        .expect("open input");
    let error = kernel.capture("node.a").expect_err("capture failure");
    assert_eq!(error.code().as_str(), "capture_backend_operation_failed");
    assert!(!error.is_fatal());
    {
        let mut snapshot = state.lock().expect("state");
        assert_eq!(snapshot.input_closes, 1);
        assert_eq!(snapshot.capture_opens, 1);
        assert_eq!(snapshot.capture_calls, 1);
        snapshot.fail_capture = false;
    }
    let frame = kernel
        .capture("node.a")
        .expect("separate capture uses a fresh session");
    assert_eq!((frame.width, frame.height), (2, 1));
    let snapshot = state.lock().expect("state");
    assert_eq!(snapshot.input_opens, 1);
    assert_eq!(snapshot.input_closes, 1);
    assert_eq!(snapshot.capture_opens, 2);
    assert_eq!(snapshot.capture_calls, 2);
    drop(snapshot);
    kernel.close().expect("close replacement session");
    assert_eq!(state.lock().expect("state").capture_closes, 2);
}

// Workflow #479 F-3a fix round 2 (register §1.486): a picture its backend refused as no frame,
// holding nothing (`FrameRefusal`), keeps its session through `ExecutionSession::capture` (which
// closes nothing) and the kernel's `finish_session_operation` (which retires nothing): the capture
// fails with the mark, no backend is closed, and the next capture takes its frame from the same
// capture backend of the same session.
#[test]
fn f3a_fix2_a_refused_picture_keeps_its_session_and_its_backends() {
    let state = Arc::new(Mutex::new(FakeState {
        refuse_capture: true,
        ..FakeState::default()
    }));
    let id = instance();
    let kernel = kernel(Arc::clone(&state), &[("node.a", id, "private-a")]);
    kernel
        .input("node.a", InputAction::Reset, step_witness())
        .expect("open input");
    let error = kernel.capture("node.a").expect_err("a refused picture");
    assert_eq!(error.code().as_str(), "capture_backend_operation_failed");
    assert_eq!(
        error.failure_context().frame_refused(),
        Some(actingcommand_device::FrameRefusal::AllBlack)
    );
    assert!(kernel.has_session(id).expect("the session"));
    {
        let mut snapshot = state.lock().expect("state");
        assert_eq!((snapshot.input_closes, snapshot.capture_closes), (0, 0));
        snapshot.refuse_capture = false;
    }
    let frame = kernel
        .capture("node.a")
        .expect("the next capture on the same backend");
    assert_eq!((frame.width, frame.height), (2, 1));
    let snapshot = state.lock().expect("state");
    assert_eq!((snapshot.input_opens, snapshot.input_closes), (1, 0));
    assert_eq!(
        (
            snapshot.capture_opens,
            snapshot.capture_calls,
            snapshot.capture_closes
        ),
        (1, 2, 0)
    );
    drop(snapshot);
    kernel.close().expect("close the kept session");
    assert_eq!(state.lock().expect("state").capture_closes, 1);
}

#[test]
fn application_failure_returns_original_error_then_later_input_uses_fresh_session() {
    let state = Arc::new(Mutex::new(FakeState {
        fail_application: true,
        ..FakeState::default()
    }));
    let kernel = kernel(Arc::clone(&state), &[("node.a", instance(), "private-a")]);
    kernel
        .input("node.a", InputAction::Reset, step_witness())
        .expect("open input");
    kernel.capture("node.a").expect("open capture");

    kernel
        .prepare_application_resources(
            kernel
                .resolve("node.a")
                .expect("resolved instance")
                .instance_id(),
            actingcommand_device::DeviceCloseAuthority::LocalOnly,
            None,
        )
        .expect("local fixture backends prepared by owner");

    let error = kernel
        .control_application(
            "node.a",
            ApplicationLifecycleAction::Restart,
            step_witness(),
        )
        .expect_err("application failure");
    assert_eq!(
        error.code().as_str(),
        "application_backend_operation_failed"
    );
    assert!(error.is_fatal());
    {
        let mut snapshot = state.lock().expect("state");
        assert_eq!(snapshot.application_calls, 1);
        assert_eq!(snapshot.application_observed_input_closes, 1);
        assert_eq!(snapshot.application_observed_capture_closes, 1);
        snapshot.fail_application = false;
    }

    kernel
        .input("node.a", InputAction::Reset, step_witness())
        .expect("separate input uses a fresh session");
    let snapshot = state.lock().expect("state");
    assert_eq!(snapshot.application_calls, 1);
    assert_eq!(snapshot.input_opens, 2);
    assert_eq!(snapshot.input_calls, 2);
    drop(snapshot);
    kernel.close().expect("close replacement session");
}

#[test]
fn backend_open_and_close_failures_surface_without_private_details() {
    let input_state = Arc::new(Mutex::new(FakeState {
        fail_input_open: true,
        ..FakeState::default()
    }));
    let input_kernel = kernel(
        Arc::clone(&input_state),
        &[("node.a", instance(), "private-a")],
    );
    let error = input_kernel
        .input("node.a", InputAction::Reset, step_witness())
        .expect_err("input open");
    assert_eq!(error.code().as_str(), "input_backend_open_failed");
    assert!(error.is_fatal());
    assert!(!format!("{error:?} {error}").contains("private input open detail"));
    input_kernel.close().expect("close failed-open kernel");

    let capture_state = Arc::new(Mutex::new(FakeState {
        fail_capture_open: true,
        ..FakeState::default()
    }));
    let capture_kernel = kernel(
        Arc::clone(&capture_state),
        &[("node.a", instance(), "private-a")],
    );
    assert_eq!(
        capture_kernel
            .capture("node.a")
            .expect_err("capture open")
            .code()
            .as_str(),
        "capture_backend_open_failed"
    );
    capture_kernel.close().expect("close failed-open kernel");

    let close_state = Arc::new(Mutex::new(FakeState {
        fail_close: true,
        ..FakeState::default()
    }));
    let close_kernel = kernel(
        Arc::clone(&close_state),
        &[("node.a", instance(), "private-a")],
    );
    close_kernel
        .input("node.a", InputAction::Reset, step_witness())
        .expect("open input");
    let error = close_kernel.close().expect_err("close failure");
    assert_eq!(error.code().as_str(), "input_backend_close_failed");
    assert!(!format!("{error:?} {error}").contains("private close failure detail"));
}

// Task Contract: Workflow #257 / C1B7. Test class: specification criterion.
// D09 Defect regression alignment: PR298 review 5120590779, Workflow #257 C1B9 v16.
#[test]
fn execution_error_preserves_secondary_cleanup_detail() {
    use actingcommand_contract::CleanupCauseSeverity;
    use actingcommand_device::{DeviceErrorCategory, DeviceErrorSensitivity, DeviceErrorSeverity};

    let primary = ExecutionKernelError::device(
        actingcommand_contract::codes::SharedCode::InputBackendOperationFailed,
        &DeviceError::transient("primary bounded context")
            .with_diagnostic(
                DeviceErrorCategory::Protocol,
                actingcommand_device::codes::DeviceStage::AdbInputBoundsValidate.location(),
            )
            .with_diagnostic_context(
                "adb_shell_input",
                actingcommand_device::codes::DeviceLocation::InputReset,
                DeviceErrorSensitivity::Internal,
            ),
    );
    // Ledger revision 3: the diagnostic detail carries no text; the device's own text is the
    // native detail.
    assert_eq!(
        primary.native_detail().map(|native| native.text()),
        Some("primary bounded context")
    );
    let native_text = "雪".repeat(1_024);
    let bounded = ExecutionKernelError::device(
        actingcommand_contract::codes::SharedCode::InputBackendOperationFailed,
        &DeviceError::transient(&native_text)
            .with_diagnostic(
                DeviceErrorCategory::Native,
                actingcommand_device::codes::DeviceStage::MaatouchStdinWrite.location(),
            )
            .with_diagnostic_context("maatouch", actingcommand_device::codes::DeviceLocation::InputSwipe, DeviceErrorSensitivity::Secret)
            .with_diagnostic_message(
                actingcommand_device::DeviceErrorDiagnosticMessage::DeviceRegistryInputOperationFailed,
            ),
    );
    let native = bounded
        .native_detail()
        .expect("original cause accompanies the safe summary");
    assert_eq!(native.text(), "雪".repeat(341));
    assert!(native.truncated());
    assert!(native.text().len() <= 1_024);
    let summary = bounded
        .diagnostic_detail()
        .expect("where the failure arose");
    assert_eq!(
        (summary.backend(), summary.operation()),
        ("maatouch", "input_swipe")
    );
    assert!(!format!("{bounded:?} {bounded}").contains('雪'));
    let merged_native = ExecutionKernelError::merge(bounded.clone(), primary.clone());
    assert_eq!(merged_native.native_detail(), bounded.native_detail());
    let cleanup = ExecutionKernelError::device(
        ExecutionKernelCode::InputBackendCloseFailed,
        &DeviceError::fatal("exit_status=1 stderr=cleanup_failed")
            .with_diagnostic(
                DeviceErrorCategory::CommandFlush,
                actingcommand_device::codes::DeviceStage::MaatouchStdinFlush.location(),
            )
            .with_diagnostic_context(
                "maatouch",
                actingcommand_device::codes::DeviceLocation::InputClose,
                DeviceErrorSensitivity::Secret,
            ),
    );
    let merged = ExecutionKernelError::merge_cleanup(primary.clone(), cleanup.clone());
    assert_eq!(merged.code(), primary.code());
    assert_eq!(merged.secondary_code(), Some(cleanup.code()));
    assert_eq!(merged.device_severity(), Some(DeviceErrorSeverity::Fatal));
    assert_eq!(merged.diagnostic_detail(), primary.diagnostic_detail());
    let cause = merged.cleanup_cause().expect("real cleanup cause");
    assert_eq!(cause.code(), cleanup.code());
    assert_eq!(cause.severity(), CleanupCauseSeverity::Fatal);
    assert_eq!(cause.detail(), cleanup.diagnostic_detail());
    let detail = cause.detail().expect("cleanup producer detail");
    assert_eq!(detail.stage().as_str(), "maatouch_stdin_flush");
    assert_eq!(detail.backend(), "maatouch");
    assert_eq!(detail.operation(), "input_close");
    // Ledger revision 3: the cleanup's device text is its native detail, not a detail message.
    assert_eq!(
        cleanup.native_detail().map(|native| native.text()),
        Some("exit_status=1 stderr=cleanup_failed")
    );
    let repeated = ExecutionKernelError::merge(merged.clone(), merged.clone());
    assert_eq!(repeated, merged);
    let retired = ExecutionKernelError::merge(
        repeated,
        ExecutionKernelError::fatal(ExecutionKernelCode::ExecutionKernelStatePoisoned),
    );
    assert_eq!(retired.code(), primary.code());
    assert_eq!(
        retired.secondary_code().map(|code| code.as_str()),
        Some("execution_kernel_state_poisoned")
    );
    assert_eq!(retired.cleanup_cause(), merged.cleanup_cause());
    assert_eq!(retired.diagnostic_detail(), primary.diagnostic_detail());
    let returned = ExecutionKernelError::merge(primary.clone(), merged.clone());
    assert_eq!(returned.cleanup_cause(), merged.cleanup_cause());
    assert_eq!(returned.diagnostic_detail(), primary.diagnostic_detail());
    for error in [&merged, &retired, &returned] {
        let text = format!("{error:?} {error}");
        assert!(!text.contains("primary bounded context"));
        assert!(!text.contains("cleanup_failed"));
    }

    for capture in [false, true] {
        let state = Arc::new(Mutex::new(FakeState {
            fail_input: !capture,
            fail_capture: capture,
            fail_close: true,
            ..FakeState::default()
        }));
        let kernel = kernel(Arc::clone(&state), &[("node.a", instance(), "private-a")]);
        let error = if capture {
            kernel
                .input("node.a", InputAction::Reset, step_witness())
                .expect("open input session");
            kernel
                .capture("node.a")
                .expect_err("capture then close failure")
        } else {
            kernel
                .input("node.a", InputAction::Reset, step_witness())
                .expect_err("input then close failure")
        };
        assert_eq!(
            error.code().as_str(),
            if capture {
                "capture_backend_operation_failed"
            } else {
                "input_backend_operation_failed"
            }
        );
        let cause = error.cleanup_cause().expect("session cleanup cause");
        assert_eq!(cause.code().as_str(), "input_backend_close_failed");
        assert_eq!(cause.severity(), CleanupCauseSeverity::Fatal);
        assert!(
            cause.detail().is_none(),
            "missing context remains unavailable"
        );
        let repeated = kernel
            .close()
            .expect_err("unconfirmed close is retained after retirement");
        assert_eq!(
            repeated.resource_quiescence(),
            Some(actingcommand_contract::ResourceQuiescence::Unconfirmed)
        );
        let snapshot = state.lock().expect("state");
        assert_eq!(snapshot.input_opens, 1);
        assert_eq!(snapshot.input_calls, 1);
        assert_eq!(snapshot.input_closes, 1);
        assert_eq!(snapshot.capture_calls, usize::from(capture));
        assert_eq!(snapshot.capture_closes, usize::from(capture));
    }
    let state = Arc::new(Mutex::new(FakeState {
        fail_capture: true,
        fail_close: true,
        ..FakeState::default()
    }));
    let kernel = kernel(Arc::clone(&state), &[("node.a", instance(), "private-a")]);
    let error = kernel
        .capture("node.a")
        .expect_err("capture without input session");
    assert!(error.cleanup_cause().is_none());
    assert_eq!(state.lock().expect("state").input_closes, 0);
    kernel.close().expect("close capture-only kernel");
}

#[test]
fn backend_panic_is_caught_then_later_input_uses_fresh_session() {
    let state = Arc::new(Mutex::new(FakeState {
        panic_input: true,
        ..FakeState::default()
    }));
    let kernel = kernel(Arc::clone(&state), &[("node.a", instance(), "private-a")]);
    let error = kernel
        .input("node.a", InputAction::Reset, step_witness())
        .expect_err("panic must surface");
    assert_eq!(error.code().as_str(), "execution_session_response_lost");
    assert_eq!(
        error.secondary_code().map(|code| code.as_str()),
        Some("execution_session_panicked")
    );
    assert!(error.is_fatal());
    assert!(!format!("{error:?} {error}").contains("private input panic detail"));
    {
        let mut snapshot = state.lock().expect("state");
        assert_eq!(snapshot.input_opens, 1);
        assert_eq!(snapshot.input_calls, 1);
        snapshot.panic_input = false;
    }
    kernel
        .input("node.a", InputAction::Reset, step_witness())
        .expect("separate input uses a fresh session");
    let snapshot = state.lock().expect("state");
    assert_eq!(snapshot.input_opens, 2);
    assert_eq!(snapshot.input_calls, 2);
    drop(snapshot);
    kernel.close().expect("close replacement session");
}

#[test]
fn stale_failed_session_cannot_evict_same_instance_replacement() {
    let state = Arc::new(Mutex::new(FakeState {
        fail_input: true,
        ..FakeState::default()
    }));
    let kernel = kernel(Arc::clone(&state), &[("node.a", instance(), "private-a")]);
    let failed = kernel.session_for_test("node.a").expect("failed session");

    let error = kernel
        .input("node.a", InputAction::Reset, step_witness())
        .expect_err("input failure");
    assert_eq!(error.code().as_str(), "input_backend_operation_failed");
    state.lock().expect("state").fail_input = false;

    let replacement = kernel
        .session_for_test("node.a")
        .expect("replacement session");
    assert!(!Arc::ptr_eq(&failed, &replacement));
    kernel
        .retire_failed_session_for_test(&failed)
        .expect("stale retirement is a no-op");
    let current = kernel.session_for_test("node.a").expect("current session");
    assert!(Arc::ptr_eq(&replacement, &current));

    kernel
        .input("node.a", InputAction::Reset, step_witness())
        .expect("replacement remains usable");
    let snapshot = state.lock().expect("state");
    assert_eq!(snapshot.input_opens, 2);
    assert_eq!(snapshot.input_calls, 2);
    drop(snapshot);
    kernel.close().expect("close replacement session");
}

#[test]
fn kernel_retirement_failure_keeps_the_operation_error_primary_and_visible() {
    let state = Arc::new(Mutex::new(FakeState {
        fail_input: true,
        ..FakeState::default()
    }));
    let kernel = kernel(Arc::clone(&state), &[("node.a", instance(), "private-a")]);
    let failed = kernel.session_for_test("node.a").expect("failed session");
    let primary = failed
        .input(InputAction::Reset, step_witness())
        .expect_err("direct session failure");
    assert_eq!(primary.code().as_str(), "input_backend_operation_failed");
    assert_eq!(primary.secondary_code(), None);
    let snapshot = state.lock().expect("state");
    assert_eq!(snapshot.input_opens, 1);
    assert_eq!(snapshot.input_calls, 1);
    assert_eq!(snapshot.input_closes, 1);
    drop(snapshot);

    let poison = catch_unwind(AssertUnwindSafe(|| kernel.poison_state_for_test()));
    assert!(poison.is_err());
    let error = kernel
        .finish_failed_session_for_test(&failed, primary)
        .expect_err("retirement lock failure");
    assert_eq!(error.code().as_str(), "input_backend_operation_failed");
    assert_eq!(
        error.secondary_code().map(|code| code.as_str()),
        Some("execution_kernel_state_poisoned")
    );

    kernel.clear_state_poison_for_test();
    // D09: PR298 review 5120590779 / C1B9 v16; the consumed terminal remains visible.
    let repeated = kernel.close().expect_err("cached terminal session failure");
    assert_eq!(repeated.code().as_str(), "input_backend_operation_failed");
}

#[test]
fn drop_closes_daemon_owned_input_session() {
    let state = Arc::new(Mutex::new(FakeState::default()));
    {
        let kernel = kernel(Arc::clone(&state), &[("node.a", instance(), "private-a")]);
        kernel
            .input("node.a", InputAction::Reset, step_witness())
            .expect("open input");
    }
    assert_eq!(state.lock().expect("state").input_closes, 1);
}

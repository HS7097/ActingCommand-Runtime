// SPDX-License-Identifier: AGPL-3.0-only

use actingcommand_artifact_store::read_projected_verified;
use actingcommand_contract::{
    ArtifactKind, CaptureSequenceSpec, EventQuery, EventType, FrameId, InputFrameReference,
    LabPinReleaseTarget, ProjectedEvent, ProjectionProfile, ReadonlyObservation, RequestId,
    RuntimeCaptureBackend, RuntimeResult, TerminalEvent,
};
use actingcommand_device::{
    CaptureBackend, CaptureBackendAttempt, CaptureBackendChoice, CaptureBackendName, DeviceError,
    DeviceResult, Frame,
};
use actingcommand_lab::{
    CaptureBackendObservation, CaptureBackendReport, CaptureBackendRequest, LabError,
};
use actingcommand_runtime_client::{RuntimeClient, RuntimeClientError, RuntimeClientErrorClass};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

#[derive(Clone)]
pub(super) struct RuntimeCaptureEndpoint {
    instance_alias: String,
    state_root: PathBuf,
}

impl RuntimeCaptureEndpoint {
    pub(super) fn new(instance_alias: String, state_root: PathBuf) -> Self {
        Self {
            instance_alias,
            state_root,
        }
    }
}

/// A verified frame and the reference from that same observation.
pub(super) type ReferencedFrame = (Frame, Option<InputFrameReference>);

/// Captures a bounded frame sequence through the resident Runtime without opening a client-side
/// device backend. Keep the reference with each picture until the freshness check picks one.
pub(super) fn capture_runtime_sequence(
    endpoint: &RuntimeCaptureEndpoint,
    frame_count: u16,
    interval: Duration,
) -> DeviceResult<Vec<ReferencedFrame>> {
    let interval_ms = u64::try_from(interval.as_millis())
        .map_err(|_| DeviceError::fatal("Runtime capture interval exceeds u64 milliseconds"))?;
    let client = RuntimeClient::connect(crate::lab_client_config(&endpoint.state_root))
        .map_err(|error| DeviceError::fatal(error.to_string()))?;
    let observations = if frame_count == 1 {
        vec![readonly_observation(&client, &endpoint.instance_alias)?]
    } else {
        let spec = CaptureSequenceSpec::new(frame_count, interval_ms)
            .map_err(|error| DeviceError::fatal(error.to_string()))?;
        let output = client
            .capture_sequence(&endpoint.instance_alias, spec)
            .map_err(|error| DeviceError::fatal(error.to_string()))?;
        match output.receipt().result() {
            Some(RuntimeResult::CaptureSequenceCompleted { sequence }) => {
                sequence.observations().to_vec()
            }
            _ => {
                return Err(DeviceError::fatal(
                    "Runtime returned an invalid capture sequence receipt",
                ));
            }
        }
    };
    observations
        .iter()
        .map(|observation| referenced_frame(endpoint, observation))
        .collect()
}

/// #463 S1-1 fix round 2: one read-only observation through the resident Runtime, the request
/// [`capture_runtime_sequence`] sends for one frame (`ObserveReadonly`): its verified frame, and
/// the reference of the frame the Runtime committed for it ([`input_frame_reference`]), which an
/// input planned on that frame names.
pub(super) fn capture_runtime_observation(
    endpoint: &RuntimeCaptureEndpoint,
) -> DeviceResult<ReferencedFrame> {
    let client = RuntimeClient::connect(crate::lab_client_config(&endpoint.state_root))
        .map_err(|error| DeviceError::fatal(error.to_string()))?;
    let observation = readonly_observation(&client, &endpoint.instance_alias)?;
    referenced_frame(endpoint, &observation)
}

fn referenced_frame(
    endpoint: &RuntimeCaptureEndpoint,
    observation: &ReadonlyObservation,
) -> DeviceResult<ReferencedFrame> {
    let frame = frame_from_observation(&endpoint.state_root, observation)?;
    Ok((frame, input_frame_reference(observation)))
}

/// #517 LOOK: one capture of a look (`crate::look`): its verified frame and the reference of the
/// frame the Runtime committed for it.
pub(super) struct LookedFrame {
    pub(super) frame: Frame,
    pub(super) input_frame: Option<InputFrameReference>,
}

/// #517 LOOK: what one capture of a look did: its frame, or the device's error; and what became of
/// the Lab pin of the frame it committed: `None` when it committed none (nothing was pinned), else
/// released (`Ok`) or kept, and why.
pub(super) struct LookCapture {
    pub(super) taken: DeviceResult<LookedFrame>,
    pub(super) pin: Option<Result<(), String>>,
}

/// #517 LOOK: the Lab pin of a frame a look's call took, as `ReleaseLabPin` names it
/// ([`lab_pin_target`]), or why it is not known.
pub(super) type LabPinTarget = Result<LabPinReleaseTarget, String>;

/// #517 LOOK: one read-only observation through the resident Runtime, as
/// [`capture_runtime_observation`] takes it (`ObserveReadonly`); its frame's Lab pin released on
/// the same connection first ([`release_lab_pin`]), and then the frame read back verified, so
/// that a look's frames take the ordinary retention of frames instead of staying kept for a person
/// to delete, a frame that cannot be read back too. Fix round 1 (G1): an observation that failed
/// after the Runtime committed it has its pin found and released all the same
/// ([`committed_lab_pin`]). A capture that fails is the device's error; a pin that could not be
/// released is said beside it ([`LookCapture::pin`]).
pub(super) fn capture_runtime_look(endpoint: &RuntimeCaptureEndpoint) -> LookCapture {
    let client = match RuntimeClient::connect(crate::lab_client_config(&endpoint.state_root)) {
        Ok(client) => client,
        Err(error) => {
            return LookCapture {
                taken: Err(DeviceError::fatal(error.to_string())),
                pin: None,
            };
        }
    };
    let flow = match client.observe_readonly(&endpoint.instance_alias) {
        Ok(flow) => flow,
        Err(error) => {
            return LookCapture {
                pin: committed_lab_pin(endpoint, &error)
                    .map(|target| release_lab_pin_on(&endpoint.state_root, target)),
                taken: Err(DeviceError::fatal(error.to_string())),
            };
        }
    };
    let Some(RuntimeResult::ReadonlyObservationCompleted { observation }) = flow.receipt().result()
    else {
        return LookCapture {
            taken: Err(DeviceError::fatal(
                "Runtime returned an invalid read-only observation receipt",
            )),
            pin: None,
        };
    };
    let pin = lab_pin_target(observation, flow.events())
        .and_then(|target| release_lab_pin(&client, target));
    LookCapture {
        taken: frame_from_observation(&endpoint.state_root, observation).map(|frame| LookedFrame {
            frame,
            input_frame: input_frame_reference(observation),
        }),
        pin: Some(pin),
    }
}

/// #517 LOOK fix round 1 (G2): what [`observe_runtime_frame_reference`] answers, for a plain press
/// with `--look`, and the Lab pin of the frame its capture committed, to be released once the press
/// answered ([`release_lab_pin_on`]): `None` when it committed none.
pub(super) struct PressFrame {
    pub(super) reference: DeviceResult<Option<InputFrameReference>>,
    pub(super) pin: Option<LabPinTarget>,
}

/// #517 LOOK fix round 1 (G2): [`observe_runtime_frame_reference`] for a plain press with
/// `--look`: the same one capture (`ObserveReadonly`, on a connection of its own) and the same
/// answer, and beside it the Lab pin of its frame ([`lab_pin_target`]; [`committed_lab_pin`] for
/// an observation that failed after the Runtime committed it). A plain press without `--look`
/// takes [`observe_runtime_frame_reference`], as before.
pub(super) fn observe_runtime_frame_reference_pinned(
    endpoint: &RuntimeCaptureEndpoint,
) -> PressFrame {
    let client = match RuntimeClient::connect(crate::lab_client_config(&endpoint.state_root)) {
        Ok(client) => client,
        Err(error) => {
            return PressFrame {
                reference: Err(DeviceError::fatal(error.to_string())),
                pin: None,
            };
        }
    };
    match client.observe_readonly(&endpoint.instance_alias) {
        Ok(flow) => match flow.receipt().result() {
            Some(RuntimeResult::ReadonlyObservationCompleted { observation }) => PressFrame {
                reference: Ok(input_frame_reference(observation)),
                pin: Some(lab_pin_target(observation, flow.events())),
            },
            _ => PressFrame {
                reference: Err(DeviceError::fatal(
                    "Runtime returned an invalid read-only observation receipt",
                )),
                pin: None,
            },
        },
        Err(error) => PressFrame {
            pin: committed_lab_pin(endpoint, &error),
            reference: Err(DeviceError::fatal(error.to_string())),
        },
    }
}

/// #517 LOOK: the Lab pin of the frame `observation` carries, as `ReleaseLabPin` names it (`lab
/// unpin` sends the same): the record `events` (the observation's records, which its correlation
/// names) holds as `artifact.pin_recorded` of that frame, one exactly, and the observation's
/// artifact. Why it is not known, else: no frame, or no such record or more than one.
pub(super) fn lab_pin_target(
    observation: &ReadonlyObservation,
    events: &[ProjectedEvent],
) -> LabPinTarget {
    let artifact = observation.artifact();
    let Some(frame_id) = artifact.frame_id() else {
        return Err("the observation names no frame, so no pin of it is known".to_owned());
    };
    let pins = events
        .iter()
        .filter(|event| {
            event.event_type == EventType::ArtifactPinRecorded
                && event.links.frame_id() == Some(frame_id)
        })
        .collect::<Vec<_>>();
    let [pin] = pins.as_slice() else {
        return Err(format!(
            "the observation's records hold {} pins of its frame, not one",
            pins.len()
        ));
    };
    Ok(LabPinReleaseTarget {
        artifact_id: artifact.artifact_id,
        pin: TerminalEvent {
            sequence: pin.sequence,
            event_id: pin.event_id,
        },
    })
}

/// #517 BRIEF: the Lab pins of every frame the request `request_id` took (an `observe --capture`'s
/// `ObserveContainedPage`: the frames of its target consensus, of its candidate layout series and
/// its current frame), each as `ReleaseLabPin` names it, in the form of [`lab_pin_target`].
/// `events` hold the request's records (`QueryEvents` of its correlation or of the request): each
/// `artifact.pin_recorded` of the request is one frame's pin, its artifact the frame's own as the
/// request's `artifact.verified` of that frame names it, one exactly; why it is not known, else.
/// `current` is the frame the request answered: when no pin of the request is of it, why is
/// answered in its place too.
pub(super) fn request_lab_pins(
    request_id: RequestId,
    current: Option<FrameId>,
    events: &[ProjectedEvent],
) -> Vec<LabPinTarget> {
    let of_request = |event: &&ProjectedEvent| event.links.request_id() == Some(&request_id);
    let mut targets = Vec::new();
    let mut current_pinned = current.is_none();
    for pin in events
        .iter()
        .filter(of_request)
        .filter(|event| event.event_type == EventType::ArtifactPinRecorded)
    {
        let Some(frame_id) = pin.links.frame_id() else {
            targets.push(Err("a pin of the observation names no frame".to_owned()));
            continue;
        };
        current_pinned |= current.as_ref() == Some(frame_id);
        let mut artifacts = Vec::new();
        for verified in events
            .iter()
            .filter(of_request)
            .filter(|event| event.event_type == EventType::ArtifactVerified)
        {
            for artifact in &verified.artifacts {
                let frame = artifact
                    .frame_id
                    .as_ref()
                    .or_else(|| verified.links.frame_id());
                if artifact.kind == ArtifactKind::CaptureFrame
                    && frame == Some(frame_id)
                    && !artifacts.contains(&artifact.artifact_id)
                {
                    artifacts.push(artifact.artifact_id);
                }
            }
        }
        targets.push(match artifacts.as_slice() {
            [artifact_id] => Ok(LabPinReleaseTarget {
                artifact_id: *artifact_id,
                pin: TerminalEvent {
                    sequence: pin.sequence,
                    event_id: pin.event_id,
                },
            }),
            other => Err(format!(
                "the observation's records name {} artifacts of a pinned frame, not one",
                other.len()
            )),
        });
    }
    if !current_pinned {
        targets.push(Err(
            "the observation's records hold no pin of its frame".to_owned()
        ));
    }
    targets
}

/// #517 LOOK: releases the Lab pin `target` names through a debug session of `client`
/// (`ReleaseLabPin`, as `lab unpin` sends it); the Runtime's refusal, else.
fn release_lab_pin(client: &RuntimeClient, target: LabPinReleaseTarget) -> Result<(), String> {
    client
        .begin_debug_session()
        .and_then(|session| session.release_lab_pin(target))
        .map(|_| ())
        .map_err(|error| error.to_string())
}

/// #517 LOOK fix round 1 (G1, G2): the Lab pin `target` names released on a connection of its own
/// to the Runtime of `state_root` ([`release_lab_pin`]); why not, else: the pin is not known, the
/// connection failed, or the Runtime refused.
pub(super) fn release_lab_pin_on(state_root: &Path, target: LabPinTarget) -> Result<(), String> {
    let target = target?;
    let client = RuntimeClient::connect(crate::lab_client_config(state_root))
        .map_err(|error| format!("no connection to release it: {error}"))?;
    release_lab_pin(&client, target)
}

/// #517 LOOK fix round 1 (G1): the Lab pin of the frame of an `ObserveReadonly` that failed after
/// it was sent. Committed (`error.committed_receipt()`, as when its records could not be read,
/// `runtime_projection_failed_after_terminal`): its frame was published and pinned, so its records
/// are read again by the receipt's correlation (`QueryEvents`, on a connection of its own) for the
/// pin ([`lab_pin_target`]). Of an unknown effect (`uncertain`): a frame it may have committed
/// keeps a pin no record this call holds names, which is said as kept. `None` for every other
/// failure, which committed no frame.
fn committed_lab_pin(
    endpoint: &RuntimeCaptureEndpoint,
    error: &RuntimeClientError,
) -> Option<LabPinTarget> {
    if let Some(receipt) = error.committed_receipt() {
        let Some(RuntimeResult::ReadonlyObservationCompleted { observation }) = receipt.result()
        else {
            return None;
        };
        let events = RuntimeClient::connect(crate::lab_client_config(&endpoint.state_root))
            .and_then(|client| {
                client.query_events(
                    EventQuery {
                        correlation_id: Some(receipt.correlation_id()),
                        ..EventQuery::default()
                    },
                    ProjectionProfile::Forensic,
                )
            })
            .map_err(|read| {
                format!(
                    "the observation was committed but its records could not be read again \
                     ({read}), so its frame's pin is not known"
                )
            });
        return Some(events.and_then(|events| lab_pin_target(observation, &events)));
    }
    (error.disposition() == RuntimeClientErrorClass::Uncertain).then(|| {
        Err(format!(
            "the observation was sent and its effect is unknown ({error}): a frame it committed \
             keeps its pin"
        ))
    })
}

/// Workflow #434 LW-1 fix round 1 (register §1.435): the request [`capture_runtime_observation`]
/// sends (`ObserveReadonly`, one read-only observation through the resident Runtime), answered with
/// the reference of the frame the Runtime committed for it alone ([`input_frame_reference`]): the
/// frame is neither read back nor verified. A plain `tap`, `swipe` or `long-tap` names it and plans
/// nothing on its pixels.
pub(super) fn observe_runtime_frame_reference(
    endpoint: &RuntimeCaptureEndpoint,
) -> DeviceResult<Option<InputFrameReference>> {
    let client = RuntimeClient::connect(crate::lab_client_config(&endpoint.state_root))
        .map_err(|error| DeviceError::fatal(error.to_string()))?;
    let observation = readonly_observation(&client, &endpoint.instance_alias)?;
    Ok(input_frame_reference(&observation))
}

/// One read-only observation of `instance_alias` through `client`.
fn readonly_observation(
    client: &RuntimeClient,
    instance_alias: &str,
) -> DeviceResult<ReadonlyObservation> {
    let output = client
        .observe_readonly(instance_alias)
        .map_err(|error| DeviceError::fatal(error.to_string()))?;
    match output.receipt().result() {
        Some(RuntimeResult::ReadonlyObservationCompleted { observation }) => {
            Ok(observation.clone())
        }
        _ => Err(DeviceError::fatal(
            "Runtime returned an invalid read-only observation receipt",
        )),
    }
}

/// #411 Lab L3: the frame reference the Runtime committed for `observation`, as the host names an
/// online `do`'s before frame: an input that names it is resolved against that frame before it is
/// pressed, and an instance whose input is the emulator's own presses only on such a frame.
/// `None` when the observation carries no frame id (the client's receipt check refuses such an
/// observation, `ReadonlyObservation::validate`). #463 S1-1 fix round 2: one function for `do`'s
/// scene and the device commands' `--record`.
pub(super) fn input_frame_reference(
    observation: &ReadonlyObservation,
) -> Option<InputFrameReference> {
    observation
        .artifact()
        .frame_id()
        .copied()
        .map(|frame_id| InputFrameReference {
            frame_id,
            width: observation.width(),
            height: observation.height(),
        })
}

pub(super) fn open_runtime_capture(
    endpoint: RuntimeCaptureEndpoint,
    request: CaptureBackendRequest,
) -> Result<Box<dyn CaptureBackend>, LabError> {
    let client = RuntimeClient::connect(crate::lab_client_config(&endpoint.state_root))
        .map_err(|error| LabError::device(error.to_string()))?;
    let mut backend = RuntimeObservationCaptureBackend {
        client: Some(client),
        endpoint,
        requested: request.config.requested,
        observation: request.observation,
        pending_frame: None,
        close_result: None,
    };
    // The Lab port requires truthful backend diagnostics at open time, so acquire the first
    // Runtime-owned observation once and return that same frame on the first capture call.
    let started = Instant::now();
    let frame = backend
        .capture_runtime_frame()
        .map_err(|error| LabError::device(error.to_string()))?;
    backend
        .publish_report(frame.backend_name, started.elapsed().as_millis())
        .map_err(|error| LabError::device(error.to_string()))?;
    backend.pending_frame = Some(frame);
    Ok(Box::new(backend))
}

struct RuntimeObservationCaptureBackend {
    client: Option<RuntimeClient>,
    endpoint: RuntimeCaptureEndpoint,
    requested: CaptureBackendChoice,
    observation: Option<CaptureBackendObservation>,
    pending_frame: Option<Frame>,
    close_result: Option<DeviceResult<actingcommand_device::DeviceResourceCloseOutcome>>,
}

impl CaptureBackend for RuntimeObservationCaptureBackend {
    fn capture(&mut self) -> DeviceResult<Frame> {
        if let Some(frame) = self.pending_frame.take() {
            return Ok(frame);
        }
        let started = Instant::now();
        let frame = self.capture_runtime_frame()?;
        self.publish_report(frame.backend_name, started.elapsed().as_millis())?;
        Ok(frame)
    }

    fn close_once(
        &mut self,
        _authority: actingcommand_device::DeviceCloseAuthority,
    ) -> DeviceResult<actingcommand_device::DeviceResourceCloseOutcome> {
        if let Some(result) = &self.close_result {
            return result.clone();
        }
        let resource_count = u16::from(self.client.take().is_some())
            .saturating_add(u16::from(self.pending_frame.take().is_some()));
        let result = Ok(actingcommand_device::DeviceResourceCloseOutcome::confirmed(
            resource_count,
        ));
        self.close_result = Some(result.clone());
        result
    }
}

impl RuntimeObservationCaptureBackend {
    fn capture_runtime_frame(&self) -> DeviceResult<Frame> {
        let output = self
            .client
            .as_ref()
            .ok_or_else(|| DeviceError::fatal("Runtime capture proxy is closed"))?
            .observe_readonly(&self.endpoint.instance_alias)
            .map_err(|error| DeviceError::fatal(error.to_string()))?;
        let observation = match output.receipt().result() {
            Some(RuntimeResult::ReadonlyObservationCompleted { observation }) => observation,
            _ => {
                return Err(DeviceError::fatal(
                    "Runtime returned an invalid read-only observation receipt",
                ));
            }
        };
        frame_from_observation(&self.endpoint.state_root, observation)
    }

    fn publish_report(&self, used: CaptureBackendName, elapsed_ms: u128) -> DeviceResult<()> {
        let Some(observation) = &self.observation else {
            return Ok(());
        };
        observation
            .record(CaptureBackendReport {
                requested: self.requested,
                used,
                attempts: vec![CaptureBackendAttempt {
                    backend: used,
                    ok: true,
                    message: "Runtime observation completed".to_string(),
                    elapsed_ms: Some(elapsed_ms),
                    cached: false,
                    channel_order_contract: channel_order_contract(used),
                    vendor_stdio: Vec::new(),
                }],
            })
            .map_err(|error| DeviceError::fatal(error.to_string()))
    }
}

pub(super) fn frame_from_observation(
    state_root: &std::path::Path,
    observation: &ReadonlyObservation,
) -> DeviceResult<Frame> {
    let backend_name = device_backend_name(observation.capture_backend());
    let png = read_projected_verified(state_root, observation.artifact())
        .map_err(|error| DeviceError::fatal(error.to_string()))?;
    let frame = Frame::from_png(png, backend_name)?;
    if (frame.width, frame.height) != (observation.width(), observation.height()) {
        return Err(DeviceError::fatal(
            "Runtime observation dimensions do not match the verified artifact",
        ));
    }
    Ok(frame)
}

pub(super) const fn device_backend_name(backend: RuntimeCaptureBackend) -> CaptureBackendName {
    match backend {
        RuntimeCaptureBackend::AdbScreencap => CaptureBackendName::AdbScreencap,
        RuntimeCaptureBackend::AdbScreencapEncode => CaptureBackendName::AdbScreencapEncode,
        RuntimeCaptureBackend::AdbScreencapRawGzip => CaptureBackendName::AdbScreencapRawGzip,
        RuntimeCaptureBackend::DroidcastRaw => CaptureBackendName::DroidcastRaw,
        RuntimeCaptureBackend::NemuIpc => CaptureBackendName::NemuIpc,
        RuntimeCaptureBackend::Scrcpy => CaptureBackendName::Scrcpy,
        // Workflow #479 F-3a: an iOS handset's frame.
        RuntimeCaptureBackend::AcibScreenCapture => CaptureBackendName::AcibScreenCapture,
        // Workflow #515 ACIPB-WIRE: an Android handset's frame through ACIPB.
        RuntimeCaptureBackend::Acipb => CaptureBackendName::Acipb,
    }
}

const fn channel_order_contract(backend: CaptureBackendName) -> &'static str {
    match backend {
        CaptureBackendName::NemuIpc => "mumu_nemu_verified",
        _ => "verified",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::look::{LOOK_READS, LookRequest, RuntimeLook, look_once};
    use actingcommand_contract::{IdentifierIssuer, InstanceId};
    use actingcommand_device::{
        AdbConfig, CaptureBackendConfig, DeviceTarget, InputBackend, PixelFormat,
    };
    use actingcommand_runtime_host::{
        ExecutionBackendProvider, ResolvedExecutionInstance, RuntimeHost, RuntimeHostConfig,
    };
    use std::collections::BTreeSet;
    use std::sync::Arc;
    use tempfile::TempDir;

    struct SealedProvider {
        instance_id: InstanceId,
    }

    struct SealedCapture;

    impl CaptureBackend for SealedCapture {
        fn capture(&mut self) -> DeviceResult<Frame> {
            Frame::from_pixels(
                2,
                1,
                vec![255, 0, 0, 0, 255, 0],
                PixelFormat::Rgb8,
                CaptureBackendName::NemuIpc,
            )
        }

        fn close_once(
            &mut self,
            _authority: actingcommand_device::DeviceCloseAuthority,
        ) -> DeviceResult<actingcommand_device::DeviceResourceCloseOutcome> {
            Ok(actingcommand_device::DeviceResourceCloseOutcome::confirmed(
                0,
            ))
        }
    }

    impl ExecutionBackendProvider for SealedProvider {
        fn instance_aliases(&self) -> Vec<String> {
            vec!["fixture-game-a.s1".to_string()]
        }

        fn resolve(&self, instance_alias: &str) -> Option<ResolvedExecutionInstance> {
            (instance_alias == "fixture-game-a.s1")
                .then(|| ResolvedExecutionInstance::new(self.instance_id, "sealed-device"))
        }

        fn open_input(
            &self,
            _instance_alias: &str,
        ) -> DeviceResult<actingcommand_device::OpenedBackend<Box<dyn InputBackend>>> {
            let open = || -> DeviceResult<Box<dyn InputBackend>> {
                Err(DeviceError::fatal(
                    "read-only adapter test must not open input",
                ))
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
            instance_alias: &str,
            _memory: Option<&actingcommand_device::FrameMemoryBudget>,
        ) -> DeviceResult<actingcommand_device::OpenedBackend<Box<dyn CaptureBackend>>> {
            let open = || -> DeviceResult<Box<dyn CaptureBackend>> {
                if instance_alias != "fixture-game-a.s1" {
                    return Err(DeviceError::fatal("unexpected sealed instance"));
                }
                Ok(Box::new(SealedCapture))
            };
            let result: DeviceResult<Box<dyn CaptureBackend>> = open();
            result.map(|backend| {
                actingcommand_device::OpenedBackend::unobserved(
                    backend,
                    actingcommand_contract::BackendOpenEntry::Capture,
                )
            })
        }

        // Slice #316-B3: the fake device always reports its assigned application in the
        // foreground.
        fn observe_foreground_application(
            &self,
            _instance_alias: &str,
        ) -> DeviceResult<actingcommand_runtime_host::ForegroundApplicationObservation> {
            Ok(
                actingcommand_runtime_host::ForegroundApplicationObservation {
                    foreground: Some("neutral.application".to_owned()),
                    foreground_user: None,
                    assigned: "neutral.application".to_owned(),
                    assigned_user: None,
                },
            )
        }

        fn control_application(
            &self,
            _witness: &actingcommand_contract::FencedWrite,
            _instance_alias: &str,
            _action: actingcommand_contract::ApplicationLifecycleAction,
        ) -> DeviceResult<()> {
            Err(DeviceError::fatal(
                "read-only adapter test must not control applications",
            ))
        }
    }

    #[test]
    fn runtime_backend_mapping_is_closed_and_lossless() {
        let mappings = [
            (
                RuntimeCaptureBackend::AdbScreencap,
                CaptureBackendName::AdbScreencap,
            ),
            (
                RuntimeCaptureBackend::AdbScreencapEncode,
                CaptureBackendName::AdbScreencapEncode,
            ),
            (
                RuntimeCaptureBackend::AdbScreencapRawGzip,
                CaptureBackendName::AdbScreencapRawGzip,
            ),
            (
                RuntimeCaptureBackend::DroidcastRaw,
                CaptureBackendName::DroidcastRaw,
            ),
            (RuntimeCaptureBackend::NemuIpc, CaptureBackendName::NemuIpc),
            (RuntimeCaptureBackend::Scrcpy, CaptureBackendName::Scrcpy),
            (
                RuntimeCaptureBackend::AcibScreenCapture,
                CaptureBackendName::AcibScreenCapture,
            ),
            (RuntimeCaptureBackend::Acipb, CaptureBackendName::Acipb),
        ];
        for (runtime, device) in mappings {
            assert_eq!(device_backend_name(runtime), device);
        }
    }

    #[test]
    fn runtime_adapter_reads_verified_daemon_artifact_over_ipc() {
        let root = TempDir::new().expect("tempdir");
        let instance_id = *IdentifierIssuer::new()
            .expect("identifier issuer")
            .mint_instance_id()
            .expect("instance id")
            .transport();
        let host = RuntimeHost::start(
            RuntimeHostConfig::new(root.path(), b"actinglab-runtime-capture-test"),
            Arc::new(SealedProvider { instance_id }),
        )
        .expect("Runtime host");
        let endpoint =
            RuntimeCaptureEndpoint::new("fixture-game-a.s1".to_string(), root.path().to_path_buf());
        let report = CaptureBackendObservation::default();
        let mut backend = open_runtime_capture(
            endpoint,
            CaptureBackendRequest {
                instance_alias: None,
                config: CaptureBackendConfig::new(AdbConfig::default(), DeviceTarget::default()),
                observation: Some(report.clone()),
            },
        )
        .expect("Runtime capture adapter");

        let frame = backend.capture().expect("verified Runtime frame");

        assert_eq!((frame.width, frame.height), (2, 1));
        assert_eq!(frame.backend_name, CaptureBackendName::NemuIpc);
        assert_eq!(
            report.snapshot().expect("capture report").used,
            CaptureBackendName::NemuIpc
        );
        drop(backend);
        host.close().expect("close Runtime host");
    }

    #[test]
    fn runtime_sequence_returns_verified_frames_without_client_backend_authority() {
        let root = TempDir::new().expect("tempdir");
        let instance_id = *IdentifierIssuer::new()
            .expect("identifier issuer")
            .mint_instance_id()
            .expect("instance id")
            .transport();
        let host = RuntimeHost::start(
            RuntimeHostConfig::new(root.path(), b"actinglab-runtime-sequence-test"),
            Arc::new(SealedProvider { instance_id }),
        )
        .expect("Runtime host");
        let endpoint =
            RuntimeCaptureEndpoint::new("fixture-game-a.s1".to_string(), root.path().to_path_buf());

        let frames = capture_runtime_sequence(&endpoint, 2, Duration::from_millis(1))
            .expect("Runtime-owned sequence");

        assert_eq!(frames.len(), 2);
        for (frame, reference) in &frames {
            assert_eq!(frame.backend_name, CaptureBackendName::NemuIpc);
            let reference = reference.expect("the verified frame's reference");
            assert_eq!(
                (reference.width, reference.height),
                (frame.width, frame.height)
            );
        }
        assert_ne!(frames[0].1, frames[1].1);
        host.close().expect("close Runtime host");
    }

    /// #517 LOOK (test 8 of the ruling): every capture a look takes releases its frame's Lab pin
    /// through the Runtime: three captures through `capture_runtime_look` on a sealed Runtime host
    /// each answer their frame and their pin released, and (fix round 1, G2) the capture a plain
    /// press with `--look` takes before it (`observe_runtime_frame_reference_pinned`) answers its
    /// frame's reference and its pin, which `release_lab_pin_on` releases afterwards; the ledger
    /// holds, for each of the four, one `artifact.pin_recorded` (the Lab's capture is pinned, as
    /// every Lab capture is) and one `artifact.pin_released` (the client's own check holds each
    /// release to the artifact and the pin it named).
    #[test]
    fn look_517_every_capture_of_a_look_releases_its_lab_pin() {
        let root = TempDir::new().expect("tempdir");
        let instance_id = *IdentifierIssuer::new()
            .expect("identifier issuer")
            .mint_instance_id()
            .expect("instance id")
            .transport();
        let host = RuntimeHost::start(
            RuntimeHostConfig::new(root.path(), b"actinglab-runtime-look-test"),
            Arc::new(SealedProvider { instance_id }),
        )
        .expect("Runtime host");
        let endpoint =
            RuntimeCaptureEndpoint::new("fixture-game-a.s1".to_string(), root.path().to_path_buf());

        for capture in 0..3 {
            let looked = capture_runtime_look(&endpoint);
            assert_eq!(
                looked.pin,
                Some(Ok(())),
                "capture {capture}: its pin released"
            );
            let looked = looked.taken.expect("a look's capture");
            assert_eq!((looked.frame.width, looked.frame.height), (2, 1));
            assert!(
                looked.input_frame.is_some(),
                "capture {capture}: its frame id"
            );
        }

        let pressed_on = observe_runtime_frame_reference_pinned(&endpoint);
        assert!(
            matches!(pressed_on.reference, Ok(Some(_))),
            "the press's frame reference"
        );
        let pin = pressed_on.pin.expect("the press's frame was pinned");
        assert!(pin.is_ok(), "its pin is known: {pin:?}");
        assert_eq!(
            release_lab_pin_on(root.path(), pin),
            Ok(()),
            "the press's frame's pin released"
        );

        let reader =
            RuntimeClient::connect(crate::lab_client_config(root.path())).expect("connect reader");
        let records = |event_type: EventType| {
            reader
                .query_events(
                    EventQuery {
                        event_type: Some(event_type),
                        ..EventQuery::default()
                    },
                    ProjectionProfile::Forensic,
                )
                .expect("ledger records")
        };
        let pinned = records(EventType::ArtifactPinRecorded);
        let released = records(EventType::ArtifactPinReleased);
        assert_eq!(pinned.len(), 4, "one Lab pin per capture: {pinned:?}");
        assert_eq!(released.len(), 4, "every pin released: {released:?}");
        drop(reader);
        host.close().expect("close Runtime host");
    }

    /// #517 BRIEF (the work order's test "as many pins released as frames taken"): the Lab pins of
    /// every frame one request took are found in the request's records and each is released
    /// through the Runtime. A sealed Runtime host takes three frames in one request
    /// (`CaptureSequence`, as an observation takes the frames of its target consensus in one
    /// request): `request_lab_pins`, given its last frame, answers three pins, each known and each
    /// released; given another request's frame, the same three and why that frame has no pin of
    /// the request beside them. The ledger holds three `artifact.pin_recorded` of the request and
    /// three `artifact.pin_released`.
    #[test]
    fn brief_517_every_frame_one_request_took_has_its_lab_pin_released() {
        let root = TempDir::new().expect("tempdir");
        let instance_id = *IdentifierIssuer::new()
            .expect("identifier issuer")
            .mint_instance_id()
            .expect("instance id")
            .transport();
        let host = RuntimeHost::start(
            RuntimeHostConfig::new(root.path(), b"actinglab-runtime-brief-test"),
            Arc::new(SealedProvider { instance_id }),
        )
        .expect("Runtime host");
        let client =
            RuntimeClient::connect(crate::lab_client_config(root.path())).expect("connect client");
        let other = client
            .observe_readonly("fixture-game-a.s1")
            .expect("another request's frame");
        let Some(RuntimeResult::ReadonlyObservationCompleted { observation }) =
            other.receipt().result()
        else {
            panic!("a read-only observation");
        };
        let other_frame = observation.artifact().frame_id().copied();
        let taken = client
            .capture_sequence(
                "fixture-game-a.s1",
                CaptureSequenceSpec::new(3, 0).expect("three frames at once"),
            )
            .expect("three frames in one request");
        let receipt = taken.receipt();
        let Some(RuntimeResult::CaptureSequenceCompleted { sequence }) = receipt.result() else {
            panic!("a capture sequence");
        };
        assert_eq!(sequence.observations().len(), 3);
        let last = sequence
            .observations()
            .last()
            .and_then(|frame| frame.artifact().frame_id().copied());
        let records = client
            .query_events(
                EventQuery {
                    request_id: Some(receipt.request_id()),
                    ..EventQuery::default()
                },
                ProjectionProfile::Forensic,
            )
            .expect("the request's records");

        let pins = request_lab_pins(receipt.request_id(), last, &records);
        assert_eq!(pins.len(), 3, "one pin per frame: {pins:?}");
        assert!(pins.iter().all(Result::is_ok), "each pin known: {pins:?}");
        let beside = request_lab_pins(receipt.request_id(), other_frame, &records);
        assert_eq!(beside.len(), 4, "{beside:?}");
        assert!(
            matches!(&beside[3], Err(why) if why == "the observation's records hold no pin of its frame"),
            "{beside:?}"
        );
        for pin in pins {
            assert_eq!(release_lab_pin_on(root.path(), pin), Ok(()), "released");
        }

        let records = |event_type: EventType| {
            client
                .query_events(
                    EventQuery {
                        event_type: Some(event_type),
                        ..EventQuery::default()
                    },
                    ProjectionProfile::Forensic,
                )
                .expect("ledger records")
        };
        let pinned = records(EventType::ArtifactPinRecorded);
        assert_eq!(
            pinned
                .iter()
                .filter(|event| event.links.request_id() == Some(&receipt.request_id()))
                .count(),
            3,
            "the request's three pins: {pinned:?}"
        );
        let released = records(EventType::ArtifactPinReleased);
        assert_eq!(released.len(), 3, "each released: {released:?}");
        drop(client);
        host.close().expect("close Runtime host");
    }

    /// #517 LOOK-2 (test 1 of its ruling): `look` without `--still-ms`, through a sealed Runtime
    /// host: one capture at once (`RuntimeLook`, `look_once`), answered as the look's block of a
    /// press without `after_ms`: the image (2x1, the frame's size), `still` null and `still_ms` 0
    /// (untested), one capture, `frames_released` 1, no warning and nothing kept; its JPEG in the
    /// look folder given, the folder's one file; and in the ledger one `artifact.pin_recorded` and
    /// one `artifact.pin_released`.
    #[test]
    fn look2_517_one_frame_at_once_is_answered_and_its_pin_released() {
        let root = TempDir::new().expect("tempdir");
        let instance_id = *IdentifierIssuer::new()
            .expect("identifier issuer")
            .mint_instance_id()
            .expect("instance id")
            .transport();
        let host = RuntimeHost::start(
            RuntimeHostConfig::new(root.path(), b"actinglab-runtime-look2-test"),
            Arc::new(SealedProvider { instance_id }),
        )
        .expect("Runtime host");
        let endpoint =
            RuntimeCaptureEndpoint::new("fixture-game-a.s1".to_string(), root.path().to_path_buf());
        let flags = crate::FlagArgs::parse_reading(&[], &LOOK_READS).expect("no flag");
        let request = LookRequest::of_look(&flags).expect("the defaults of look");
        let folder = TempDir::new().expect("tempdir");
        let directory = folder.path().join("look");

        let mut source = RuntimeLook::new(&endpoint);
        let look = look_once(&mut source, &request, || Ok(directory.clone())).expect("the look");

        let members = look
            .as_object()
            .expect("the look's block")
            .keys()
            .map(String::as_str)
            .collect::<BTreeSet<_>>();
        assert_eq!(
            members,
            BTreeSet::from([
                "path",
                "bytes",
                "width",
                "height",
                "device_width",
                "device_height",
                "scale",
                "halved",
                "still",
                "waited_ms",
                "captures",
                "interval_ms",
                "still_ms",
                "still_max_ms",
                "frames_released",
                "warnings",
            ]),
            "{look}"
        );
        assert!(look["still"].is_null(), "untested: {look}");
        assert_eq!(look["still_ms"], 0, "{look}");
        assert_eq!(look["captures"], 1, "{look}");
        assert_eq!(look["frames_released"], 1, "its pin released: {look}");
        assert_eq!(look["warnings"], serde_json::json!([]), "{look}");
        assert_eq!(look["width"], 2, "the frame's size: {look}");
        assert_eq!(look["height"], 1, "{look}");
        assert_eq!(look["device_width"], 2, "{look}");
        assert_eq!(look["device_height"], 1, "{look}");
        assert_eq!(look["scale"], 1.0, "{look}");
        assert_eq!(look["halved"], false, "{look}");
        let path = PathBuf::from(look["path"].as_str().expect("the image's path"));
        assert_eq!(path.parent(), Some(directory.as_path()), "{look}");
        let name = path
            .file_name()
            .and_then(|name| name.to_str())
            .expect("its name");
        assert!(
            name.starts_with("look-") && name.ends_with(".jpg"),
            "the look's name: {name}"
        );
        let image = std::fs::read(path).expect("the image");
        assert!(image.starts_with(&[0xff, 0xd8]), "a JPEG");
        assert_eq!(look["bytes"], image.len(), "{look}");
        assert_eq!(
            std::fs::read_dir(directory)
                .expect("the look folder")
                .count(),
            1,
            "the folder's one file"
        );

        let reader =
            RuntimeClient::connect(crate::lab_client_config(root.path())).expect("connect reader");
        let records = |event_type: EventType| {
            reader
                .query_events(
                    EventQuery {
                        event_type: Some(event_type),
                        ..EventQuery::default()
                    },
                    ProjectionProfile::Forensic,
                )
                .expect("ledger records")
        };
        let pinned = records(EventType::ArtifactPinRecorded);
        let released = records(EventType::ArtifactPinReleased);
        assert_eq!(pinned.len(), 1, "the capture's Lab pin: {pinned:?}");
        assert_eq!(released.len(), 1, "released: {released:?}");
        drop(reader);
        host.close().expect("close Runtime host");
    }
}

// SPDX-License-Identifier: AGPL-3.0-only

// Test plan v2.2 §3.10, E-3 seam EXEC-I4 (inventory-exec §6 I4): the kernel's scripted-frame
// `ContainedTaskRuntime`, for tests only. The device plays a script: `screens[n]` is what it shows
// after `n` inputs, one frame per capture, the segment's last frame repeating (after more inputs
// than segments the last segment goes on). The runtime keeps every input and every trace the
// kernel hands it, samples as the host runtimes do and answers no cancellation.
//
// It has a clock of its own (EXEC-I3): `monotonic_now` is a base instant plus a scripted offset,
// `pause` moves the offset on by its duration and returns at once, and a frame the device takes
// time to deliver moves the offset by that time. No run reads the wall clock through the seam, so
// a window or a budget runs out exactly where a script says, however loaded the machine is.
//
// #385 P-k1a (exec key 91): it answers successive `step_pacing()` calls with a scripted list of
// pacing factors (after the list, its last value; without one, the factor 1000), and it keeps
// every pause the kernel asks for.
//
// #385 P-k2 (exec key 92): every answer may also carry scripted extra wait rounds and a pre-input
// wait (`with_step_extras`; without them none); it counts the extra rounds the kernel starts and
// keeps, in order, the frames' recognitions, the pauses, the effect intents and the inputs.
//
// PERF-B1: every answer may also carry a capture cadence
// (`with_capture_cadence`; without one the kernel's unconfigured cadence), and it counts the
// frames it showed after each number of inputs.
//
// ACT-1: every answer may also carry a settled path (`with_settled_path`; without one none), and
// the runtime holds what falls back from it as the host does, for its scripted clock. ACT-2: it
// answers a step's gap (`with_action_gap`; without one none) and counts how often it was asked.
//
// Workflow #392 DA-2a: a frame may carry the geometry its producer recorded (`with_geometry`;
// without one a fixture's), and the runtime may answer a game's display declaration
// (`with_display_layout`; without one none).
//
// STORE-FG-1: it may perform the application effect (`with_application_effect`; without it the
// effect is unsupported), each effect then counting as an input does for the script, and it keeps
// the stores the kernel asked it to admit and the taps the kernel routed to a store, which count
// as inputs too (a store it refuses, `refusing_store`, ends the run with that error).
//
// LOAD-3: every answer may also carry a loading mode (`with_loading_mode`; without one `off`); it
// keeps each loading record with the number of frames captured when it came, and it may answer
// the shared interrupt check (`with_shared_interrupts`: the n-th offer is handled when the list
// says so, the handling taking its scripted time; without one none is handled) and counts the
// offers.
//
// Workflow #463 U1, fix round 2: from a given frame on it may show a shared interrupt page
// (`with_shared_popup_from`): the recognising check finds it, and an offer of such a frame is
// handled by pressing it, one more input; or its recognising check may fail with
// `contained_task_recognition_failed` (`with_failing_popup_check_from`). It counts the
// recognising checks. It may answer that it started the run itself (`host_started`) and how much
// time the run has left (`with_time_left`). Fix round 3: its capture may fail from a given capture
// on (`with_failing_capture_from`), an operation error of the device; no error it gives is a
// failure of its bookkeeping (it records every trace it is handed).
//
// Workflow #463 KP-1: it answers that its input sends every key (`without_key_input`: that it sends
// none, as a capability table that says `input.key` unsupported) and keeps each key it was asked
// about.
//
// Workflow #501 S3: its configuration names the external runners it is given
// (`with_external_runners`; without them none) and keeps each runner it was asked about; it answers
// the `n`-th external step with the `n`-th scripted answer (`with_external_answers`; after the list,
// or without one, `Unsupported`) and keeps each request, which moves the script on as an input
// does. Workflow #501 P2 fix round 1: the runners it names may be `proxy` ones on a handset
// (`with_proxy_runners_on_a_handset`), whose support answers that their form is not served.
//
// Workflow #479 IOS-BLACK: a frame of a script may be a capture that sees no picture
// (`ScriptedFrame::no_picture`): the capture fails with `NO_PICTURE`, which the runtime classifies
// as nonfatal. Workflow #522 C3 adds a separate nonfatal calibration miss for the arrival.

use super::super::*;
use actingcommand_device::CaptureBackendName;

// #385 P-k2: what the device saw happen, in order.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ScriptedEvent {
    // A frame's recognition completed (`RecognitionCompleted`).
    Recognized,
    // A pause of this length.
    Paused(Duration),
    // An effect intent (`EffectIntent`).
    EffectIntent,
    // An input.
    Input,
}

// The scripted clock starts this far ahead of the wall clock. The recognition pack still compares
// a sampled target's deadline with the wall clock (outside the seam; ledger "E-3 done": mixed
// clocks in recognition-pack are out of E-3's scope). Starting an hour ahead keeps that comparison
// from ever deciding a scripted run, so only the scripted clock does. SCAN-MEASURED: a gate that
// tests the pack's own comparison takes a scripted runtime's start, less this lead, as the wall
// clock's reading, so that no gate file reads the wall clock itself.
pub(crate) const CLOCK_LEAD: Duration = Duration::from_secs(3_600);

// One frame of a script: its RGB8 pixels and how long the device takes to deliver it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ScriptedFrame {
    width: u32,
    height: u32,
    pixels: Vec<u8>,
    latency: Duration,
    geometry: Option<actingcommand_contract::CaptureGeometryObservation>,
    capture_error: Option<&'static str>,
}

impl ScriptedFrame {
    // A `width` x `height` frame of `pixels`, row by row, delivered at once.
    pub(crate) fn rgb(width: u32, height: u32, pixels: &[[u8; 3]]) -> Self {
        assert_eq!(
            pixels.len() as u64,
            u64::from(width) * u64::from(height),
            "one colour per pixel"
        );
        Self {
            width,
            height,
            pixels: pixels.concat(),
            latency: Duration::ZERO,
            geometry: None,
            capture_error: None,
        }
    }

    // Workflow #479 IOS-BLACK: a capture that sees no picture: it fails with `NO_PICTURE` at once
    // and shows no frame.
    pub(crate) fn no_picture() -> Self {
        Self {
            width: 0,
            height: 0,
            pixels: Vec::new(),
            latency: Duration::ZERO,
            geometry: None,
            capture_error: Some(NO_PICTURE),
        }
    }

    pub(crate) fn uncalibrated() -> Self {
        Self {
            capture_error: Some(UNCALIBRATED),
            ..Self::no_picture()
        }
    }

    // The same frame, its producer having recorded `geometry` with it (Workflow #392 DA-2a).
    pub(crate) fn with_geometry(
        self,
        geometry: actingcommand_contract::CaptureGeometryObservation,
    ) -> Self {
        Self {
            geometry: Some(geometry),
            ..self
        }
    }

    // The same frame, delivered `latency` after its capture starts.
    pub(crate) fn delivered_after(self, latency: Duration) -> Self {
        Self { latency, ..self }
    }

    fn frame(&self) -> Frame {
        let mut frame = Frame::from_pixels(
            self.width,
            self.height,
            self.pixels.clone(),
            PixelFormat::Rgb8,
            CaptureBackendName::FixtureSimulation,
        )
        .expect("scripted frame");
        if let Some(geometry) = &self.geometry {
            frame.geometry = geometry.clone();
        }
        frame
    }
}

// The Runtime as the kernel sees it, playing a script (see the header).
pub(crate) struct ScriptedRuntime {
    screens: Vec<Vec<ScriptedFrame>>,
    shown: Vec<usize>,
    sample_timeout_retries: u32,
    step_factors: Vec<u32>,
    step_pacings: usize,
    pauses: Vec<Duration>,
    extra_wait_rounds: u32,
    pre_input_wait: Duration,
    capture_cadence: Option<CaptureCadence>,
    settled_path: Option<SettledPath>,
    settled_hold: Duration,
    settled_holds: SettledHolds,
    settled_fallbacks: Vec<String>,
    action_gap: Duration,
    action_gap_draws: u32,
    extra_rounds_started: u32,
    events: Vec<ScriptedEvent>,
    base: Instant,
    offset: Duration,
    captures: usize,
    inputs: Vec<InputAction>,
    traces: Vec<ContainedTaskTrace>,
    display_layout: Option<StandardPackDisplayLayout>,
    // STORE-FG-1.
    applications: Option<Vec<ApplicationLifecycleAction>>,
    store_admissions: Vec<String>,
    store_refusal: Option<&'static str>,
    // LOAD-3.
    loading: LoadingMode,
    loading_events: Vec<(usize, LoadingEvent)>,
    loading_evaluations: Vec<usize>,
    interrupts: Vec<bool>,
    interrupt_handling: Duration,
    interrupt_offers: usize,
    // Workflow #463 U1, fix round 2.
    popup_from: Option<usize>,
    failing_popup_check_from: Option<usize>,
    popup_checks: usize,
    host_started: bool,
    time_left: Option<Duration>,
    // Workflow #463 U1, fix round 3.
    failing_capture_from: Option<usize>,
    // Workflow #463 KP-1.
    key_input: KeyInputSupport,
    key_input_asks: Vec<StepKey>,
    // Workflow #501 S3.
    external_runners: Vec<&'static str>,
    external_runner_asks: Vec<String>,
    external_answers: Vec<ExternalStepAnswer>,
    external_requests: Vec<ExternalStepRequest>,
    // Workflow #501 P2 fix round 1.
    proxy_runners_on_a_handset: bool,
    // Since 0.12.194: the state of the adb guard when it is not ready.
    adb_guard_unready: Option<actingcommand_contract::outcome::FileState>,
}

// Workflow #463 U1, fix round 3: the operation error of a capture that `with_failing_capture_from`
// makes fail.
pub(crate) const INJECTED_CAPTURE_FAILURE: &str = "injected capture failure";

// Workflow #479 IOS-BLACK: the error of a capture that sees no picture
// (`ScriptedFrame::no_picture`).
pub(crate) const NO_PICTURE: &str = "capture saw no picture";
const UNCALIBRATED: &str = "frame did not calibrate";

impl ScriptedRuntime {
    // A device that shows `screens[n]` after `n` inputs; its steps get no observe-only retry.
    pub(crate) fn new(screens: Vec<Vec<ScriptedFrame>>) -> Self {
        assert!(
            !screens.is_empty() && screens.iter().all(|frames| !frames.is_empty()),
            "every segment of a script shows a frame"
        );
        Self {
            shown: vec![0; screens.len()],
            screens,
            sample_timeout_retries: 0,
            step_factors: Vec::new(),
            step_pacings: 0,
            pauses: Vec::new(),
            extra_wait_rounds: 0,
            pre_input_wait: Duration::ZERO,
            capture_cadence: None,
            settled_path: None,
            settled_hold: Duration::ZERO,
            settled_holds: SettledHolds::default(),
            settled_fallbacks: Vec::new(),
            action_gap: Duration::ZERO,
            action_gap_draws: 0,
            extra_rounds_started: 0,
            events: Vec::new(),
            base: Instant::now() + CLOCK_LEAD,
            offset: Duration::ZERO,
            captures: 0,
            inputs: Vec::new(),
            traces: Vec::new(),
            display_layout: None,
            applications: None,
            store_admissions: Vec::new(),
            store_refusal: None,
            loading: LoadingMode::Off,
            loading_events: Vec::new(),
            loading_evaluations: Vec::new(),
            interrupts: Vec::new(),
            interrupt_handling: Duration::ZERO,
            interrupt_offers: 0,
            popup_from: None,
            failing_popup_check_from: None,
            popup_checks: 0,
            host_started: false,
            time_left: None,
            failing_capture_from: None,
            key_input: KeyInputSupport::Supported,
            key_input_asks: Vec::new(),
            external_runners: Vec::new(),
            external_runner_asks: Vec::new(),
            external_answers: Vec::new(),
            external_requests: Vec::new(),
            proxy_runners_on_a_handset: false,
            adb_guard_unready: None,
        }
    }

    // Workflow #501 S3: the same device, whose configuration names the external runners `runners`.
    pub(crate) fn with_external_runners(self, runners: &[&'static str]) -> Self {
        Self {
            external_runners: runners.to_vec(),
            ..self
        }
    }

    // Workflow #501 S3: the same device, answering the `n`-th external step with `answers[n]`, and
    // every later one with `Unsupported`.
    pub(crate) fn with_external_answers(self, answers: Vec<ExternalStepAnswer>) -> Self {
        Self {
            external_answers: answers,
            ..self
        }
    }

    // Workflow #501 P2 fix round 1: the same device, a handset whose configuration's runners are
    // `proxy` ones: each runner it names is answered `ProxyBackendUnsupported`.
    pub(crate) fn with_proxy_runners_on_a_handset(self) -> Self {
        Self {
            proxy_runners_on_a_handset: true,
            ..self
        }
    }

    // Since 0.12.194: the same device, whose adb guard is `state`: each runner its configuration
    // names is answered `AdbGuardUnready`.
    pub(crate) fn with_adb_guard_unready(
        self,
        state: actingcommand_contract::outcome::FileState,
    ) -> Self {
        Self {
            adb_guard_unready: Some(state),
            ..self
        }
    }

    // Workflow #501 S3: the runners the kernel asked whether the configuration names, in order.
    pub(crate) fn external_runner_asks(&self) -> &[String] {
        &self.external_runner_asks
    }

    // Workflow #501 S3: the external steps the kernel asked the device to run, in order.
    pub(crate) fn external_requests(&self) -> &[ExternalStepRequest] {
        &self.external_requests
    }

    // Workflow #463 KP-1: the same device, whose input sends no key: it answers every
    // `key_input_support` with `Unsupported`.
    pub(crate) fn without_key_input(self) -> Self {
        Self {
            key_input: KeyInputSupport::Unsupported,
            ..self
        }
    }

    // Workflow #463 KP-1: the keys the kernel asked whether the input sends, in order.
    pub(crate) fn key_input_asks(&self) -> &[StepKey] {
        &self.key_input_asks
    }

    // Workflow #463 U1, fix round 2: the same device, showing a shared interrupt page on every
    // frame from its `from`-th capture on (captures counted from 1): the recognising check finds
    // it, and an offer of such a frame presses it, one more input, and is handled.
    pub(crate) fn with_shared_popup_from(self, from: usize) -> Self {
        Self {
            popup_from: Some(from),
            ..self
        }
    }

    // Workflow #463 U1, fix round 2: the same device, whose recognising check of the shared
    // interrupt pages fails with `contained_task_recognition_failed` from its `from`-th capture on.
    pub(crate) fn with_failing_popup_check_from(self, from: usize) -> Self {
        Self {
            failing_popup_check_from: Some(from),
            ..self
        }
    }

    // Workflow #463 U1, fix round 2: how often the kernel asked whether a shared interrupt page is
    // shown without handling it.
    pub(crate) fn popup_checks(&self) -> usize {
        self.popup_checks
    }

    // Workflow #463 U1, fix round 2: the same device, answering that it started the run itself.
    pub(crate) fn host_started(self) -> Self {
        Self {
            host_started: true,
            ..self
        }
    }

    // Workflow #463 U1, fix round 3: the same device, whose capture fails with
    // `INJECTED_CAPTURE_FAILURE` from its `from`-th capture on (captures counted from 1, a failed
    // one included); a failed capture shows no frame.
    pub(crate) fn with_failing_capture_from(self, from: usize) -> Self {
        Self {
            failing_capture_from: Some(from),
            ..self
        }
    }

    // Workflow #463 U1, fix round 2: the same device, answering that the run has `left` before
    // its deadline or the end of its budget, whenever asked.
    pub(crate) fn with_time_left(self, left: Duration) -> Self {
        Self {
            time_left: Some(left),
            ..self
        }
    }

    // Whether the frame captured last shows the shared interrupt page.
    fn popup_shown(&self) -> bool {
        self.popup_from.is_some_and(|from| self.captures >= from)
    }

    // The same device, whose every `step_pacing()` answer also hands the loading mode `mode`
    // (LOAD-3).
    pub(crate) fn with_loading_mode(self, mode: LoadingMode) -> Self {
        Self {
            loading: mode,
            ..self
        }
    }

    // The same device, answering the `n`-th shared interrupt check as handled when `handled[n]`
    // says so (and not after the list), each handling taking `handling` of its clock (LOAD-3).
    pub(crate) fn with_shared_interrupts(self, handled: Vec<bool>, handling: Duration) -> Self {
        Self {
            interrupts: handled,
            interrupt_handling: handling,
            ..self
        }
    }

    // The transitions of the loading pages the kernel recorded, each with the number of frames
    // captured when it came (the frame it names is that one), in order (LOAD-3).
    pub(crate) fn loading_events(&self) -> &[(usize, LoadingEvent)] {
        &self.loading_events
    }

    // The frames on which the kernel evaluated loading pages, by their number (LOAD-3).
    pub(crate) fn loading_evaluations(&self) -> &[usize] {
        &self.loading_evaluations
    }

    // How often the kernel offered a frame to the shared interrupt pages (LOAD-3).
    pub(crate) fn interrupt_offers(&self) -> usize {
        self.interrupt_offers
    }

    // The same device, performing the application effect; each effect moves the script on as an
    // input does (STORE-FG-1).
    pub(crate) fn with_application_effect(self) -> Self {
        Self {
            applications: Some(Vec::new()),
            ..self
        }
    }

    // The same device, refusing every store the kernel asks it to admit with `error`
    // (STORE-FG-1).
    pub(crate) fn refusing_store(self, error: &'static str) -> Self {
        Self {
            store_refusal: Some(error),
            ..self
        }
    }

    // The application effects the kernel asked for, in order (STORE-FG-1).
    pub(crate) fn applications(&self) -> &[ApplicationLifecycleAction] {
        self.applications.as_deref().unwrap_or_default()
    }

    // The stores the kernel asked the runtime to admit, in order (STORE-FG-1).
    pub(crate) fn store_admissions(&self) -> &[String] {
        &self.store_admissions
    }

    // How many effects (inputs, application effects and, Workflow #501 S3, external steps) moved
    // the script on.
    fn effects(&self) -> usize {
        self.inputs.len() + self.applications().len() + self.external_requests.len()
    }

    // The same device, its run under the game's display declaration `layout` (Workflow #392
    // DA-2a).
    pub(crate) fn with_display_layout(self, layout: StandardPackDisplayLayout) -> Self {
        Self {
            display_layout: Some(layout),
            ..self
        }
    }

    // The same device, giving each step `retries` observe-only retries of a sampling that ran
    // past its window (`step_pacing`, Workflow #386 SR-1).
    pub(crate) fn with_sample_timeout_retries(self, retries: u32) -> Self {
        Self {
            sample_timeout_retries: retries,
            ..self
        }
    }

    // The same device, answering the `n`-th `step_pacing()` call with the pacing factor
    // `factors[n]` (in thousandths), and every later call with the list's last value (#385 P-k).
    pub(crate) fn with_step_factors(self, factors: Vec<u32>) -> Self {
        Self {
            step_factors: factors,
            ..self
        }
    }

    // The same device, whose every `step_pacing()` answer also gives `extra_wait_rounds` extra
    // wait rounds (the observe-only retries growing by as many, as `StepPacing` composes them)
    // and the pre-input wait `pre_input_wait` (#385 P-k2).
    pub(crate) fn with_step_extras(self, extra_wait_rounds: u32, pre_input_wait: Duration) -> Self {
        Self {
            extra_wait_rounds,
            pre_input_wait,
            ..self
        }
    }

    // The same device, whose every `step_pacing()` answer also hands the capture cadence
    // `cadence` (PERF-B1).
    pub(crate) fn with_capture_cadence(self, cadence: CaptureCadence) -> Self {
        Self {
            capture_cadence: Some(cadence),
            ..self
        }
    }

    // The same device, whose every `step_pacing()` answer also hands the settled path `path`, an
    // operation that falls back from it being held for `hold` (ACT-1).
    pub(crate) fn with_settled_path(self, path: SettledPath, hold: Duration) -> Self {
        Self {
            settled_path: Some(path),
            settled_hold: hold,
            ..self
        }
    }

    // The same device, answering every step's gap with `gap` (ACT-2).
    pub(crate) fn with_action_gap(self, gap: Duration) -> Self {
        Self {
            action_gap: gap,
            ..self
        }
    }

    // How often the kernel asked for a step's gap (ACT-2).
    pub(crate) fn action_gap_draws(&self) -> u32 {
        self.action_gap_draws
    }

    // The operations that fell back from the settled path, in order (ACT-1).
    pub(crate) fn settled_fallbacks(&self) -> &[String] {
        &self.settled_fallbacks
    }

    // Every pause the kernel asked for, in order.
    pub(crate) fn pauses(&self) -> &[Duration] {
        &self.pauses
    }

    // How many frames the device showed after `inputs` inputs (PERF-B1).
    pub(crate) fn captures_after(&self, inputs: usize) -> usize {
        self.shown[inputs]
    }

    // How many extra wait rounds the kernel started (#385 P-k2).
    pub(crate) fn extra_rounds_started(&self) -> u32 {
        self.extra_rounds_started
    }

    // The recognitions, pauses, effect intents and inputs, in order (#385 P-k2).
    pub(crate) fn events(&self) -> &[ScriptedEvent] {
        &self.events
    }

    // How many frames the kernel captured.
    pub(crate) fn captures(&self) -> usize {
        self.captures
    }

    // The inputs the kernel made, in order.
    pub(crate) fn inputs(&self) -> &[InputAction] {
        &self.inputs
    }

    // The traces the kernel recorded, in order.
    pub(crate) fn traces(&self) -> &[ContainedTaskTrace] {
        &self.traces
    }
}

impl ContainedTaskRuntime for ScriptedRuntime {
    type Error = &'static str;

    fn capture(&mut self) -> Result<ObservedFrame, Self::Error> {
        if self
            .failing_capture_from
            .is_some_and(|from| self.captures + 1 >= from)
        {
            self.captures += 1;
            return Err(INJECTED_CAPTURE_FAILURE);
        }
        let segment = self.effects().min(self.screens.len() - 1);
        let frames = &self.screens[segment];
        let shown = &mut self.shown[segment];
        let scripted = &frames[(*shown).min(frames.len() - 1)];
        *shown += 1;
        self.captures += 1;
        self.offset += scripted.latency;
        if let Some(error) = scripted.capture_error {
            return Err(error);
        }
        Ok(scripted.frame().into())
    }

    fn classify_error(error: &Self::Error) -> ContainedTaskRuntimeErrorClass {
        if matches!(*error, NO_PICTURE | UNCALIBRATED) {
            ContainedTaskRuntimeErrorClass::Nonfatal
        } else {
            ContainedTaskRuntimeErrorClass::Unknown
        }
    }

    fn capture_saw_no_picture(error: &Self::Error) -> bool {
        *error == NO_PICTURE
    }

    fn capture_uncalibrated(error: &Self::Error) -> bool {
        *error == UNCALIBRATED
    }

    fn display_layout(&self) -> Option<&StandardPackDisplayLayout> {
        self.display_layout.as_ref()
    }

    fn input(
        &mut self,
        action: InputAction,
        _frame: Option<InputFrameContext>,
    ) -> Result<(), Self::Error> {
        self.inputs.push(action);
        self.events.push(ScriptedEvent::Input);
        Ok(())
    }

    fn admit_store_foreground(&mut self, store_application_id: &str) -> Result<(), Self::Error> {
        self.store_admissions.push(store_application_id.to_owned());
        match self.store_refusal {
            Some(error) => Err(error),
            None => Ok(()),
        }
    }

    fn supports_application_effect(&self) -> bool {
        self.applications.is_some()
    }

    fn control_application(
        &mut self,
        action: ApplicationLifecycleAction,
    ) -> Result<ApplicationEffectSupport, Self::Error> {
        match self.applications.as_mut() {
            Some(applications) => {
                applications.push(action);
                Ok(ApplicationEffectSupport::Performed)
            }
            None => Ok(ApplicationEffectSupport::Unsupported),
        }
    }

    fn key_input_support(&mut self, key: StepKey) -> Result<KeyInputSupport, Self::Error> {
        self.key_input_asks.push(key);
        Ok(self.key_input)
    }

    fn external_runner_support(
        &mut self,
        runner: &str,
    ) -> Result<ExternalRunnerSupport, Self::Error> {
        self.external_runner_asks.push(runner.to_owned());
        Ok(if !self.external_runners.contains(&runner) {
            ExternalRunnerSupport::Unknown
        } else if self.proxy_runners_on_a_handset {
            ExternalRunnerSupport::ProxyBackendUnsupported
        } else if let Some(state) = self.adb_guard_unready {
            ExternalRunnerSupport::AdbGuardUnready { state }
        } else {
            ExternalRunnerSupport::Configured
        })
    }

    fn run_external(
        &mut self,
        request: &ExternalStepRequest,
    ) -> Result<ExternalStepAnswer, Self::Error> {
        let answer = self
            .external_answers
            .get(self.external_requests.len())
            .copied()
            .unwrap_or(ExternalStepAnswer::Unsupported);
        self.external_requests.push(request.clone());
        Ok(answer)
    }

    fn record(&mut self, trace: ContainedTaskTrace) -> Result<(), Self::Error> {
        match &trace {
            ContainedTaskTrace::RecognitionCompleted { .. } => {
                self.events.push(ScriptedEvent::Recognized);
            }
            ContainedTaskTrace::EffectIntent { .. } => {
                self.events.push(ScriptedEvent::EffectIntent);
            }
            _ => {}
        }
        self.traces.push(trace);
        Ok(())
    }

    fn sampling_supported(&self) -> bool {
        true
    }

    fn step_pacing(&mut self) -> Result<StepPacing, Self::Error> {
        let pacing = StepPacing::new(self.sample_timeout_retries);
        let factor = self
            .step_factors
            .get(self.step_pacings)
            .or_else(|| self.step_factors.last())
            .copied();
        self.step_pacings += 1;
        let pacing = match factor {
            Some(factor_milli) => pacing.with_factor_milli(factor_milli),
            None => pacing,
        };
        let pacing = match self.capture_cadence {
            Some(cadence) => pacing.with_capture_cadence(cadence),
            None => pacing,
        };
        Ok(pacing
            .with_extra_wait_rounds(self.extra_wait_rounds)
            .with_pre_input_wait(self.pre_input_wait)
            .with_settled_path(self.settled_path)
            .with_loading(self.loading))
    }

    fn record_loading(&mut self, record: LoadingRecord<'_>) -> Result<(), Self::Error> {
        match record {
            LoadingRecord::Evaluated { .. } => self.loading_evaluations.push(self.captures),
            LoadingRecord::Event(event) => {
                self.loading_events.push((self.captures, event.clone()));
            }
        }
        Ok(())
    }

    fn shared_interrupt(
        &mut self,
        _frame: SharedInterruptFrame<'_>,
    ) -> Result<SharedInterruptVerdict, ContainedTaskRunError<Self::Error>> {
        let handled = self
            .interrupts
            .get(self.interrupt_offers)
            .copied()
            .unwrap_or(false);
        self.interrupt_offers += 1;
        if self.popup_shown() {
            // Workflow #463 U1, fix round 2: the shared interrupt page is pressed.
            if let Some(press) = self.inputs.last().cloned() {
                self.inputs.push(press);
                self.events.push(ScriptedEvent::Input);
            }
            return Ok(SharedInterruptVerdict::Handled);
        }
        if handled {
            self.offset += self.interrupt_handling;
            Ok(SharedInterruptVerdict::Handled)
        } else {
            Ok(SharedInterruptVerdict::NotHandled)
        }
    }

    fn shared_interrupt_shown(
        &mut self,
        _frame: SharedInterruptFrame<'_>,
    ) -> Result<SharedInterruptShown<Self::Error>, ContainedTaskRunError<Self::Error>> {
        self.popup_checks += 1;
        if self
            .failing_popup_check_from
            .is_some_and(|from| self.captures >= from)
        {
            return Err(ContainedTaskRunError::Task(ContainedTaskError::new(
                actingcommand_contract::codes::SharedCode::ContainedTaskRecognitionFailed.code(),
            )));
        }
        Ok(if self.popup_shown() {
            SharedInterruptShown::Shown
        } else {
            SharedInterruptShown::NotShown
        })
    }

    fn host_started_run(&self) -> bool {
        self.host_started
    }

    fn run_time_left(&mut self) -> Option<Duration> {
        self.time_left
    }

    fn is_bookkeeping_failure(_error: &Self::Error) -> bool {
        false
    }

    fn observe_extra_wait_round(&mut self) {
        self.extra_rounds_started += 1;
    }

    fn step_action_gap(&mut self) -> Result<Duration, Self::Error> {
        self.action_gap_draws += 1;
        Ok(self.action_gap)
    }

    fn settled_path_held(
        &mut self,
        package_id: &str,
        operation_label: &str,
    ) -> Result<bool, Self::Error> {
        let now = self.monotonic_now();
        Ok(self.settled_holds.held(package_id, operation_label, now))
    }

    fn settled_path_fell_back(
        &mut self,
        package_id: &str,
        operation_label: &str,
    ) -> Result<(), Self::Error> {
        let now = self.monotonic_now();
        self.settled_holds
            .hold(package_id, operation_label, now, self.settled_hold);
        self.settled_fallbacks.push(operation_label.to_owned());
        Ok(())
    }

    fn monotonic_now(&mut self) -> Instant {
        self.base + self.offset
    }

    fn pause(&mut self, duration: Duration) {
        self.pauses.push(duration);
        self.events.push(ScriptedEvent::Paused(duration));
        self.offset += duration;
    }
}

// SPDX-License-Identifier: AGPL-3.0-only

pub(super) fn host_with_state(root: &TempDir, alias: &str, state: Arc<FakeState>) -> RuntimeHost {
    RuntimeHost::start(
        config(root),
        Arc::new(FakeProvider::one(alias, instance_id(), state)),
    )
    .expect("runtime host")
}

#[derive(Default)]
pub(super) struct FakeState {
    physical_task_geometry: AtomicBool,
    // Workflow #392 DA-A: the frame and display extent of `physical_task_geometry`, 16x9 when
    // not set.
    physical_task_extent: std::sync::Mutex<Option<(u32, u32)>>,
    // Workflow #392 DA-2a: the frame and display extent once the device took an input, when set
    // (a display that changes its size during a run).
    physical_task_extent_after_input: std::sync::Mutex<Option<(u32, u32)>>,
    // Workflow #392 (`runtime-client` 22, item 19): the display's rotation the capture geometry of
    // `physical_task_geometry` records, `r0` when not set.
    physical_task_rotation: std::sync::Mutex<Option<actingcommand_contract::CaptureRotation>>,
    // Workflow #522 S5b: while set, the frames of `physical_task_geometry` come from an emulator's
    // screenshot source, whose capture geometry records no rotation (`not_provided_by_source`):
    // the frames and the geometry name that source's backend and display; unset, `adb_screencap`
    // at `physical_task_rotation` as before.
    physical_task_rotation_unrecorded: AtomicBool,
    // REC-CONTENT (the coordinator's ruling of 12-10, test 4): the safe insets the capture geometry
    // of `physical_task_geometry` reports, none when not set.
    physical_task_safe_insets: std::sync::Mutex<Option<actingcommand_contract::CaptureInsets>>,
    // Workflow #522 BOOK-B2 (the coordinator's rulings of 12-20, ruling 19): while set, each frame
    // is stamped at this manual Runtime clock's instant instead of the wall clock, so a reading a
    // run publishes and the Runtime clock it is judged at tell one time.
    capture_clock: std::sync::Mutex<Option<Arc<ManualRuntimeClock>>>,
    // Since 0.12.194: the adb and the device the program of an external step would be handed, none
    // when not set.
    external_runner_device:
        std::sync::Mutex<Option<actingcommand_execution_kernel::ExternalRunnerDevice>>,
    adb_recovery: std::sync::Mutex<Option<actingcommand_device::AdbTargetRecovery>>,
    input_selection: std::sync::Mutex<Option<actingcommand_device::InputSelectionContext>>,
    capture_selection: std::sync::Mutex<Option<actingcommand_device::CaptureSelectionContext>>,
    open_count: AtomicUsize,
    input_open_error: std::sync::Mutex<Option<DeviceError>>,
    input_count: AtomicUsize,
    close_count: AtomicUsize,
    close_error: std::sync::Mutex<Option<DeviceError>>,
    // W2-E (#419): runs inside the next close of the instance's input backend (taken once),
    // while the kernel still marks the instance's session closing, as another owner's
    // operation meets that close.
    input_close_hook: std::sync::Mutex<Option<Box<dyn FnOnce() + Send>>>,
    // ISO-5a (#419, ISO-M row B02): runs inside the next input write (taken once), while the
    // write is in flight on its lease, as the lease sweep's tick meets it.
    input_hook: std::sync::Mutex<Option<Box<dyn FnOnce() + Send>>>,
    fail_input: AtomicBool,
    input_error: std::sync::Mutex<Option<DeviceError>>,
    // Workflow #403: the error the next input returns, taken once, so one input can end with an
    // unconfirmed close while later ones succeed.
    input_error_once: std::sync::Mutex<Option<DeviceError>>,
    block_input: AtomicBool,
    input_started: AtomicBool,
    capture_open_count: AtomicUsize,
    capture_open_error: std::sync::Mutex<Option<DeviceError>>,
    capture_count: AtomicUsize,
    // Workflow #437 MAPP-1b: runs inside the next capture (taken once), while the capture is in
    // flight under its device's admission guard, as another member's admission meets it.
    capture_hook: std::sync::Mutex<Option<Box<dyn FnOnce() + Send>>>,
    capture_delay_ms: AtomicU64,
    // Workflow #369 E6 (#670 final review M-3): when not 0, a capture waits while at least this
    // many captures are done (raising it lets more through).
    capture_hold_after: AtomicUsize,
    capture_close_count: AtomicUsize,
    require_fenced_capture_close: AtomicBool,
    unfenced_capture_close_count: AtomicUsize,
    capture_close_error: std::sync::Mutex<Option<DeviceError>>,
    fail_capture: AtomicBool,
    transient_capture_failure: AtomicBool,
    fail_capture_on: AtomicUsize,
    unknown_capture: AtomicBool,
    refuse_guard_capture: AtomicBool,
    transition_capture_after_input: AtomicBool,
    transition_capture_after_inputs: AtomicUsize,
    stability_region_transition_after_inputs: AtomicUsize,
    transition_capture_after_capture: AtomicUsize,
    error_capture_after_input: AtomicBool,
    error_capture_after_capture: AtomicUsize,
    monitor_observation_count: AtomicUsize,
    monitor_mode: AtomicUsize,
    application_count: AtomicUsize,
    fail_application: AtomicBool,
    // Workflow #403: the error the next application command returns, taken once, so one
    // command can end with an unconfirmed close while later ones succeed.
    application_error: std::sync::Mutex<Option<DeviceError>>,
    // Workflow #526 rest quiet, fix round 1: the application command of this number (from 1, as
    // `application_count` counts them) fails, every other one succeeds; 0, none.
    fail_application_on: AtomicUsize,
    // Workflow #387 D1c-G: the error every ADB baseline probe of the instance returns while it
    // is set (`probe_adb_baseline`); unset, adbd answers.
    adb_probe_error: std::sync::Mutex<Option<DeviceError>>,
    // Includes the initial baseline query that may try to connect a pending endpoint.
    adb_probe_count: AtomicUsize,
    // Workflow #387 D1c-G: the error the next foreground query returns, taken once.
    foreground_error_once: std::sync::Mutex<Option<DeviceError>>,
    // 0.12.185: how many foreground queries of the instance were asked, whatever each answered.
    foreground_reads: AtomicUsize,
    // Workflow #515 FOCUS-READ: what every window focus query of the instance answers while it is
    // set (each display's focus, or the query's error). Workflow #515 FREE-TOUCH: unset, the
    // window of the application the foreground query reports resumed holds the focus of the
    // default display (no focus there when none is resumed).
    window_focus:
        std::sync::Mutex<Option<DeviceResult<Vec<actingcommand_contract::DisplayFocusView>>>>,
    // Workflow #515 NAMED-TAP: how many window focus queries of the instance were asked.
    window_focus_reads: AtomicUsize,
    // 0.12.196: how many reads of an iOS handset's orientation before an input were asked.
    ios_orientation_reads: AtomicUsize,
    // 0.12.196: what every such read answers, and what every `acib front` answers that a run asks
    // before it presses a screen no page is recognised on; unset, each fails, as of a provider that
    // reaches no iOS handset.
    ios_orientation: std::sync::Mutex<Option<actingcommand_device::IosFrameOrientation>>,
    ios_front: std::sync::Mutex<Option<actingcommand_device::IosFront>>,
    // FG-LOST (the coordinator's ruling of 12-11): while set, the guest answers ADB no more: every
    // foreground query and every ADB baseline probe of the instance returns this error, until
    // the instance's next emulator Stop clears it (the restart brings the guest back).
    adb_lost_until_emulator_stop: std::sync::Mutex<Option<DeviceError>>,
    input_actions: std::sync::Mutex<Vec<InputAction>>,
    segmented_swipe_plans: std::sync::Mutex<Vec<PreparedSegmentedSwipePlan>>,
    // Workflow #369 review C-2: a discovery-bound instance with emulator control
    // (`bind_fake_emulator`): its Stop and Start are recorded, Stop returns the binding to
    // pending, and Start binds it again. With `hold_android_boot`, Android reports no foreground
    // activity after a Start (not booted) until the flag is cleared. A Start notes
    // `emulator_start_entered`, waits while `block_emulator_start` is set, and with
    // `fail_emulator_start` ends as the vendor's readiness wait timing out. A Stop, once in
    // `emulator_actions`, waits while `block_emulator_stop` is set, and a Stop held so sends once
    // on `emulator_stop_held` when a test listens there (#382 H-4 G8). Workflow #381 B: every
    // other result, the state reads and the binding come from the scripted controller
    // (HOST-I1).
    emulator_control: AtomicBool,
    // The configured backend pair's real profile when the scripted emulator serves a window.
    emulator_profile: Option<actingcommand_contract::EmulatorCapabilityProfile>,
    emulator_stopped: AtomicBool,
    hold_android_boot: AtomicBool,
    android_down: AtomicBool,
    emulator_start_entered: AtomicBool,
    block_emulator_start: AtomicBool,
    block_emulator_stop: AtomicBool,
    emulator_stop_held: std::sync::Mutex<Option<mpsc::Sender<()>>>,
    fail_emulator_start: AtomicBool,
    emulator_actions: std::sync::Mutex<Vec<actingcommand_contract::EmulatorInstanceAction>>,
    emulator: emulator_controller::FakeEmulatorController,
    // Since 0.12.205: the next read of the scripted emulator's state (taken once) sends on the
    // first, then waits for the second, as the vendor's tool takes its time.
    state_read_hold: std::sync::Mutex<Option<(mpsc::Sender<()>, mpsc::Receiver<()>)>>,
    // #503 EMU-UNSTOP: the process table the provider's read and end of the instance's processes
    // go through (`FakeInstanceProcesses`); without it the provider has no processes to read, as
    // a provider without emulators.
    instance_processes: std::sync::Mutex<Option<Arc<FakeInstanceProcesses>>>,
    // Workflow #369 (verify-666 L6): opens report a passed native open, so a preparation's
    // self-check passes (`fake_opened_backend`).
    observed_open: AtomicBool,
    // Workflow #515 ACIPB-WIRE fix round 1: the idle time, in milliseconds, the hello of the
    // instance's last ACIPB touch open gave, as the provider keeps it; none while 0.
    acipb_idle_ms: AtomicU64,
    // #411 A48: with `refuse_pending_opens`, an emulator-controlled fake whose binding is pending
    // (its emulator stopped as far as the Runtime knows) refuses every input and capture open
    // before any attempt, as the device registry does (`require_bound`: no adb runs against a
    // pending endpoint); once the Runtime binds a port, its opens are answered as before.
    refuse_pending_opens: AtomicBool,
    // #398 R1 RD-3i: with `stream_capture` every frame carries a stream stamp whose sequence is
    // its capture number; each capture records the floor it was given, and each completed input
    // records when it completed and how many captures came before it. A capture after an input
    // fails with `capture_error_after_input` when one is set.
    stream_capture: AtomicBool,
    capture_floors: std::sync::Mutex<Vec<Option<actingcommand_device::CaptureFloor>>>,
    inputs_completed: std::sync::Mutex<Vec<(Instant, usize)>>,
    capture_error_after_input: std::sync::Mutex<Option<DeviceError>>,
    // Workflow #515 S2d: the opens the next capture's frame carries (taken once), as those of a
    // stream its backend started again inside that capture.
    opened_in_capture: std::sync::Mutex<Vec<actingcommand_device::BackendOpenObservation>>,
    // Workflow #531: what the next captures say they measured of their own parts, one each; a
    // capture past them says nothing.
    capture_timings: std::sync::Mutex<VecDeque<actingcommand_device::CaptureTiming>>,
    // ISO-2 (#419): the next capture panics inside the instance's session thread, as a backend
    // that panics on a dead emulator does (taken once).
    panic_capture_once: AtomicBool,
    // ISO-2 (#419): the geometry reads of the instance's captures so far; the read whose number
    // is `geometry_error_on_read` returns `geometry_error` (taken once), as `wm size` does after
    // the emulator died between a run's capture and its geometry read.
    geometry_reads: AtomicUsize,
    geometry_error_on_read: AtomicUsize,
    geometry_error: std::sync::Mutex<Option<DeviceError>>,
    // Workflow #373 NAV-6: given a capture's number and the inputs so far, the pixels (index,
    // RGB) the capture shows over the frame the flags above give, such as an overlay.
    pixel_script: std::sync::Mutex<Option<PixelScript>>,
    // STORE-FG-2 (design-store-fg §5): given the inputs and the application commands so far, the
    // package Android reports in the foreground (`None`: no resumed activity); unset, the
    // assigned application as before.
    foreground_script: std::sync::Mutex<Option<ForegroundScript>>,
    // #402 HS-2: the instance's registered backends (touch, capture) once set, which `resolve`
    // names in its configuration; each switch replaces them and is recorded with the number of
    // input opens before it.
    backends: std::sync::Mutex<Option<(String, String)>>,
    switches: std::sync::Mutex<Vec<(String, String, usize)>>,
    // #402 HS-2: while the touch backend in effect is one of these, an input open fails as an
    // input backend that does not open.
    failing_touch: std::sync::Mutex<BTreeSet<String>>,
    // #402 HS-2: the next input open (taken once) sends on the first, then waits for the second.
    open_hold: std::sync::Mutex<Option<(mpsc::Sender<()>, mpsc::Receiver<()>)>>,
    // #402 HS-3: while set, a paired Nemu open fails with this error, as the device registry's
    // refusal of a paired open does; unset, the instance has no paired session, as before.
    nemu_open_error: std::sync::Mutex<Option<DeviceError>>,
    // #402 HS-5: while set, the instance's paired session and its application as `paired`
    // answers them (`FakePairedDevice`); the fake's own backends serve a paired session it opens.
    paired: std::sync::Mutex<Option<Arc<dyn FakePairedDevice>>>,
    // Workflow #437 MAPP-2a: the application (package) the instance is assigned, when set; unset,
    // `neutral.application` as before. The foreground query reports it as `assigned` and, with no
    // foreground script, in front.
    application_id: std::sync::Mutex<Option<String>>,
    // Workflow #437 MAPP-2a: every application command that reached the instance, in order.
    application_actions: std::sync::Mutex<Vec<ApplicationLifecycleAction>>,
    // Workflow #437 MAPP-1c: when set, the label the instance goes by on its device and the log
    // of that device's sessions, which the other members' states share: each capture or input
    // backend the instance opens or closes is written to it, in order.
    session_log: std::sync::Mutex<Option<(String, DeviceSessionLog)>>,
    // Workflow #479 IOS-ENTRY: after each application command, how many captures show the frame
    // and the display of the other orientation (`physical_task_extent` turned), as a phone's
    // upright home screen before the application turns it; 0, none.
    turned_after_application: AtomicUsize,
    // Workflow #479 IOS-ENTRY: the captures made when the last application command came.
    captures_at_application: AtomicUsize,
    // Workflow #479 IOS-BLACK: after each application command, how many captures answer a picture
    // their backend refuses as all black (`FrameRefusal::AllBlack`, holding nothing), as an iOS
    // handset's capture does while a started application shows a black screen; 0, none.
    black_after_application: AtomicUsize,
    // Workflow #479 IOS-BLACK: after each application command, the capture of this number (from
    // 1) fails for another cause than a black picture; 0, none.
    fail_after_application_on: AtomicUsize,
    // Workflow #479 IOS-BLACK fix round 1: after the instance's first input, the captures of
    // `count` places from this one (from 1) answer a black picture as above; 0, none.
    black_after_first_input_from: AtomicUsize,
    black_after_first_input_count: AtomicUsize,
    // Workflow #479 IOS-BLACK fix round 1: how many of the next captures answer a black picture as
    // above, each one taking one; 0, none.
    black_next: AtomicUsize,
    // The console's live view, S3: while set, the live stream the instance's capture backend hands
    // (`CaptureBackend::live_stream`); unset, it keeps none, as a snapshot backend.
    live_stream: std::sync::Mutex<Option<actingcommand_device::LiveStream>>,
    // The console's live view, S6: while set, what answers an open of a stream of the instance's
    // device for the live views alone; unset, the provider opens none.
    display_streams: std::sync::Mutex<Option<Arc<dyn FakeDisplayStreams>>>,
    // Since 0.12.206: the screen the instance's touch says its presses land on; unset, the main one of
    // `physical_task_extent`, upright on a phone and without a rotation on an emulator.
    input_screen: std::sync::Mutex<Option<actingcommand_device::InputScreenState>>,
    // Since 0.12.206: how often the touch was asked for its screen and for nothing else, and the error
    // every such read returns while it is set.
    screen_reads: AtomicUsize,
    screen_read_error: std::sync::Mutex<Option<DeviceError>>,
    // Since 0.12.206: runs inside the next press on a named screen (taken once), before the touch looks
    // at the screen for it and asks the window's check for the last time.
    screen_press_hook: std::sync::Mutex<Option<Box<dyn FnOnce() + Send>>>,
    // Since 0.12.206: what the instance's Nemu input keeps of its command's time for the final lift, in
    // milliseconds; none while 0.
    lift_reserve_ms: AtomicU64,
}

/// The console's live view, S6: the streams a fake device opens for the live views alone, as a
/// test models them (`gate_live_view_s6`).
pub(super) trait FakeDisplayStreams: Send + Sync {
    fn open(
        &self,
        settings: &actingcommand_device::DisplayStreamSettings,
        stopped: &dyn Fn() -> bool,
    ) -> Result<
        Option<actingcommand_device::OpenedDisplayStream>,
        actingcommand_device::DisplayStreamOpenFailure,
    >;
}

/// Workflow #437 MAPP-1c: one device's session log, shared by its members' fake states: each
/// capture or input backend a member opened (`true`) or closed (`false`), by the member's label,
/// in the order the device saw them.
pub(super) type DeviceSessionLog = Arc<std::sync::Mutex<Vec<(String, bool)>>>;

/// #402 HS-5 (design `rd-1031/backend-switch/model-hs5.md` §5.2): the paired Nemu session of a
/// fake instance and the application it runs, as a test models them (`gate_hs5`). The fake
/// provider asks it for the instance's paired open, its backend switch, its resolved
/// application index and each capture, and tells it each application command.
pub(super) trait FakePairedDevice: Send + Sync {
    /// The paired open of `instance_alias`: `Ok` when it opened or the instance has no paired
    /// session (the fake's own backends serve the session either way), else its failure.
    fn open(
        &self,
        instance_alias: &str,
        memory: Option<&actingcommand_device::FrameMemoryBudget>,
    ) -> DeviceResult<()>;
    /// The registration takes these backends; the application index the configuration names.
    fn switch(
        &self,
        instance_alias: &str,
        touch: actingcommand_device::TouchBackendChoice,
        capture: actingcommand_device::CaptureBackendChoice,
    ) -> DeviceResult<Option<u32>>;
    /// The application index the last paired open resolved (`resolved_nemu_app_index`).
    fn resolved_index(&self, instance_alias: &str) -> Option<u32>;
    /// An application command reached the device.
    fn application(&self, action: ApplicationLifecycleAction);
    /// A capture of the session: fails as the paired session's capture fails.
    fn capture(&self) -> DeviceResult<()>;
}

/// Workflow #479 IOS-BLACK: a picture whose every byte is zero, which its backend refuses as no
/// frame and holds nothing for (`FrameRefusal::AllBlack`), as an iOS handset's capture answers it.
fn black_picture() -> DeviceError {
    DeviceError::transient("injected picture whose every byte is zero; it is no frame")
        .with_frame_refused(actingcommand_device::FrameRefusal::AllBlack)
}

/// The paired device of `state`, when a test set one.
fn paired_device(state: &FakeState) -> Option<Arc<dyn FakePairedDevice>> {
    state.paired.lock().expect("fake paired device").clone()
}

/// Workflow #373 NAV-6: a frame script of [`FakeState`].
type PixelScript = Arc<dyn Fn(usize, usize) -> Vec<(usize, [u8; 3])> + Send + Sync>;
/// STORE-FG-2: a foreground script of [`FakeState`] (inputs, application commands).
type ForegroundScript = Arc<dyn Fn(usize, usize) -> Option<String> + Send + Sync>;

impl FakeState {
    /// Workflow #437 MAPP-1c: the instance writes its backends' opens and closes to `log` as
    /// `label`.
    fn share_session_log(&self, label: &str, log: &DeviceSessionLog) {
        *self.session_log.lock().expect("fake session log") =
            Some((label.to_owned(), Arc::clone(log)));
    }

    /// Workflow #437 MAPP-1c: one open (`true`) or close (`false`) of a backend of the instance,
    /// in its device's session log when it shares one.
    fn log_session(&self, opened: bool) {
        let shared = self.session_log.lock().expect("fake session log").clone();
        if let Some((label, log)) = shared {
            log.lock()
                .expect("fake device session log")
                .push((label, opened));
        }
    }

    /// Workflow #437 MAPP-2a: the application the instance is assigned (`application_id`, else
    /// `neutral.application`).
    fn assigned_application(&self) -> String {
        self.application_id
            .lock()
            .expect("fake application id")
            .clone()
            .unwrap_or_else(|| "neutral.application".to_owned())
    }

    /// A window on an ACIPB phone uses the frame header of that capture session.
    fn acipb_capture(&self) -> bool {
        self.capture_selection
            .lock()
            .expect("capture selection")
            .as_ref()
            .is_some_and(|selection| {
                selection.requested == actingcommand_device::CaptureBackendChoice::Acipb
            })
    }

    /// Since 0.12.206: whether the instance's touch is a phone's, which has an idle time of its own.
    fn acipb_touch(&self) -> bool {
        self.acipb_idle_ms.load(Ordering::Acquire) > 0
    }

    /// Since 0.12.206: the screen the instance's touch lands on now (`input_screen`).
    fn touch_screen(&self) -> actingcommand_device::InputScreenState {
        if let Some(screen) = *self.input_screen.lock().expect("fake input screen") {
            return screen;
        }
        let (width, height) = self.physical_task_extent();
        actingcommand_device::InputScreenState {
            width,
            height,
            rotation: self
                .acipb_touch()
                .then_some(actingcommand_contract::CaptureRotation::R0),
            display_id: Some(0),
            main_display: true,
        }
    }

    /// The frame and display extent of `physical_task_geometry` (Workflow #392 DA-A); after an
    /// input, the extent `physical_task_extent_after_input` gives, when set (Workflow #392 DA-2a).
    /// Workflow #479 IOS-ENTRY: within the first `turned_after_application` captures after an
    /// application command, that extent turned (width and height swapped).
    fn physical_task_extent(&self) -> (u32, u32) {
        let changed = *self
            .physical_task_extent_after_input
            .lock()
            .expect("fake physical task extent after input");
        let (width, height) = match changed {
            Some(extent) if self.input_count.load(Ordering::Acquire) > 0 => extent,
            _ => self
                .physical_task_extent
                .lock()
                .expect("fake physical task extent")
                .unwrap_or((16, 9)),
        };
        let turned = self.turned_after_application.load(Ordering::Acquire);
        let since = self
            .capture_count
            .load(Ordering::Acquire)
            .saturating_sub(self.captures_at_application.load(Ordering::Acquire));
        if turned > 0 && self.application_count.load(Ordering::Acquire) > 0 && since <= turned {
            (height, width)
        } else {
            (width, height)
        }
    }

    /// Workflow #479 IOS-ENTRY: after each application command, the first `captures` captures
    /// show the frame and the display of the other orientation.
    fn turn_after_application(&self, captures: usize) {
        self.turned_after_application
            .store(captures, Ordering::Release);
    }

    /// Workflow #479 IOS-BLACK: after each application command, the first `captures` captures
    /// answer an all-black picture their backend refuses as no frame, holding nothing.
    fn black_pictures_after_application(&self, captures: usize) {
        self.black_after_application
            .store(captures, Ordering::Release);
    }

    /// Workflow #479 IOS-BLACK: after each application command, its `capture`-th capture (from 1)
    /// fails for another cause than a black picture.
    fn fail_capture_after_application(&self, capture: usize) {
        self.fail_after_application_on
            .store(capture, Ordering::Release);
    }

    /// Workflow #479 IOS-BLACK: the place, from 1, of the capture numbered `capture_number` among
    /// the captures after the last application command; 0 before any.
    fn capture_after_application(&self, capture_number: usize) -> usize {
        if self.application_count.load(Ordering::Acquire) == 0 {
            return 0;
        }
        capture_number.saturating_sub(self.captures_at_application.load(Ordering::Acquire))
    }
}

struct FakeBackend {
    state: Arc<FakeState>,
    close_outcome: Option<DeviceResult<actingcommand_device::DeviceResourceCloseOutcome>>,
}

struct FakeCapture {
    state: Arc<FakeState>,
    provenance: ExecutionBackendProvenance,
    audit_endpoint: String,
    close_outcome: Option<DeviceResult<actingcommand_device::DeviceResourceCloseOutcome>>,
}

impl FakeBackend {
    fn input(&self, action: InputAction) -> DeviceResult<()> {
        self.state
            .input_actions
            .lock()
            .expect("fake input actions lock")
            .push(action);
        self.complete_input()
    }

    fn complete_input(&self) -> DeviceResult<()> {
        self.state.input_started.store(true, Ordering::Release);
        // ISO-5a (#419): runs inside the next input write (taken once), while the write is in
        // flight on its lease.
        let hook = self.state.input_hook.lock().expect("input hook").take();
        if let Some(hook) = hook {
            hook();
        }
        while self.state.block_input.load(Ordering::Acquire) {
            thread::sleep(Duration::from_millis(5));
        }
        if let Some(error) = self.state.input_error.lock().expect("input error").as_ref() {
            return Err(error.clone());
        }
        if let Some(error) = self
            .state
            .input_error_once
            .lock()
            .expect("one-shot input error")
            .take()
        {
            return Err(error);
        }
        if self.state.fail_input.load(Ordering::Acquire) {
            return Err(DeviceError::fatal("injected backend failure")
                .with_diagnostic(
                    DeviceErrorCategory::Native,
                    crate::codes::HostLocation::DeviceRegistryInputOperation.location(),
                )
                .with_diagnostic_context(
                    "adb_shell_input",
                    actingcommand_device::codes::DeviceLocation::InputReset,
                    DeviceErrorSensitivity::Sensitive,
                ));
        }
        self.state.input_count.fetch_add(1, Ordering::AcqRel);
        self.state
            .inputs_completed
            .lock()
            .expect("completed inputs")
            .push((
                Instant::now(),
                self.state.capture_count.load(Ordering::Acquire),
            ));
        Ok(())
    }
}

impl InputBackend for FakeBackend {
    fn take_adb_recovery(&mut self) -> Option<actingcommand_device::AdbTargetRecovery> {
        self.state
            .adb_recovery
            .lock()
            .expect("input recovery")
            .take()
    }
    fn selection_context(&self) -> Option<actingcommand_device::InputSelectionContext> {
        self.state
            .input_selection
            .lock()
            .expect("input selection")
            .clone()
    }

    fn read_screen(&mut self) -> DeviceResult<actingcommand_device::InputScreenState> {
        self.state.screen_reads.fetch_add(1, Ordering::AcqRel);
        let error = self
            .state
            .screen_read_error
            .lock()
            .expect("fake screen read error")
            .clone();
        match error {
            Some(error) => Err(error),
            None => Ok(self.state.touch_screen()),
        }
    }

    // As the two touches that read a screen press on one: the screen looked at once more, then the
    // window's check with the gesture's length, then the finger.
    fn press_on_screen(
        &mut self,
        _witness: &actingcommand_contract::FencedWrite,
        action: &InputAction,
        screen: actingcommand_device::InputScreen,
        context: &actingcommand_device::InputExecutionContext,
    ) -> DeviceResult<()> {
        let hook = self
            .state
            .screen_press_hook
            .lock()
            .expect("fake screen press hook")
            .take();
        if let Some(hook) = hook {
            hook();
        }
        if let Some(change) = screen.changed(self.state.touch_screen()) {
            return Err(DeviceError::transient("the fake's screen is another one")
                .with_input_screen_change(change));
        }
        let planned = match action {
            InputAction::Tap { x, y } if self.state.acipb_touch() => {
                let tap = actingcommand_device::InputBridgeGesture::Tap { at: (*x, *y) };
                tap.planned().0
            }
            InputAction::Tap { .. } => Duration::from_millis(100),
            InputAction::LongTap { duration_ms, .. } | InputAction::Swipe { duration_ms, .. } => {
                Duration::from_millis(*duration_ms)
            }
            _ => return Err(actingcommand_device::screen_press_unsupported()),
        };
        context.check.before_press(Some(planned))?;
        self.input(action.clone())
    }

    fn tap(&mut self, _witness: &actingcommand_contract::FencedWrite, x: i32, y: i32) -> DeviceResult<()> {
        self.input(InputAction::Tap { x, y })
    }

    fn tap_in_frame(
        &mut self,
        witness: &actingcommand_contract::FencedWrite,
        x: i32,
        y: i32,
        context: &actingcommand_device::InputExecutionContext,
    ) -> DeviceResult<()> {
        if self.state.acipb_capture() {
            let tap = actingcommand_device::InputBridgeGesture::Tap { at: (x, y) };
            context.check.before_press(Some(tap.planned().0))?;
        }
        self.tap(witness, x, y)
    }

    fn long_tap(
        &mut self,
        _witness: &actingcommand_contract::FencedWrite,
        x: i32,
        y: i32,
        duration_ms: u64,
    ) -> DeviceResult<()> {
        self.input(InputAction::LongTap { x, y, duration_ms })
    }

    fn swipe(
        &mut self,
        _witness: &actingcommand_contract::FencedWrite,
        x1: i32,
        y1: i32,
        x2: i32,
        y2: i32,
        duration_ms: u64,
    ) -> DeviceResult<()> {
        self.input(InputAction::Swipe {
            x1,
            y1,
            x2,
            y2,
            duration_ms,
        })
    }

    fn supports_segmented_swipe(&self) -> bool {
        true
    }

    fn segmented_swipe_prepared(
        &mut self,
        _witness: &actingcommand_contract::FencedWrite,
        plan: &PreparedSegmentedSwipePlan,
    ) -> DeviceResult<()> {
        self.state
            .segmented_swipe_plans
            .lock()
            .expect("fake segmented swipe plans lock")
            .push(plan.clone());
        self.complete_input()
    }

    fn key(&mut self, _witness: &actingcommand_contract::FencedWrite, key: &str) -> DeviceResult<()> {
        self.input(InputAction::Key {
            key: key.to_string(),
        })
    }

    fn text(&mut self, _witness: &actingcommand_contract::FencedWrite, text: &str) -> DeviceResult<()> {
        self.input(InputAction::Text {
            text: text.to_string(),
        })
    }

    fn reset(&mut self, _witness: &actingcommand_contract::FencedWrite) -> DeviceResult<()> {
        self.input(InputAction::Reset)
    }

    fn close_once(
        &mut self,
        _authority: actingcommand_device::DeviceCloseAuthority,
    ) -> DeviceResult<actingcommand_device::DeviceResourceCloseOutcome> {
        if let Some(outcome) = &self.close_outcome {
            return outcome.clone();
        }
        let hook = self
            .state
            .input_close_hook
            .lock()
            .expect("input close hook")
            .take();
        if let Some(hook) = hook {
            hook();
        }
        self.state.close_count.fetch_add(1, Ordering::AcqRel);
        self.state.log_session(false);
        let outcome = match self.state.close_error.lock().expect("close error").clone() {
            Some(error) => Err(error),
            None => Ok(actingcommand_device::DeviceResourceCloseOutcome::confirmed(
                1,
            )),
        };
        self.close_outcome = Some(outcome.clone());
        outcome
    }
}

impl CaptureBackend for FakeCapture {
    fn capture(&mut self) -> DeviceResult<Frame> {
        if self.state.panic_capture_once.swap(false, Ordering::AcqRel) {
            panic!("injected capture panic inside the session thread");
        }
        let hook = self.state.capture_hook.lock().expect("capture hook").take();
        if let Some(hook) = hook {
            hook();
        }
        loop {
            let hold_after = self.state.capture_hold_after.load(Ordering::Acquire);
            if hold_after == 0 || self.state.capture_count.load(Ordering::Acquire) < hold_after {
                break;
            }
            thread::sleep(Duration::from_millis(5));
        }
        let capture_delay_ms = self.state.capture_delay_ms.load(Ordering::Acquire);
        if capture_delay_ms != 0 {
            thread::sleep(Duration::from_millis(capture_delay_ms));
        }
        let capture_number = self.state.capture_count.fetch_add(1, Ordering::AcqRel) + 1;
        // #402 HS-5: a paired session's capture looks its application's display up first.
        if let Some(paired) = paired_device(&self.state) {
            paired.capture()?;
        }
        // Workflow #479 IOS-BLACK: a capture after an application command as the test scripts it:
        // a failure for another cause at its place, an all-black picture refused as no frame
        // within the first places.
        let after_application = self.state.capture_after_application(capture_number);
        if after_application > 0 {
            if after_application == self.state.fail_after_application_on.load(Ordering::Acquire) {
                return Err(DeviceError::transient(
                    "injected capture failure after an application command",
                )
                .with_diagnostic(
                    DeviceErrorCategory::Native,
                    actingcommand_device::codes::DeviceStage::CaptureFrameLayout.location(),
                ));
            }
            if after_application <= self.state.black_after_application.load(Ordering::Acquire) {
                return Err(black_picture());
            }
        }
        // Workflow #479 IOS-BLACK fix round 1: a black picture at its places after the first
        // input, or one of the next ones the test asked for.
        let from = self
            .state
            .black_after_first_input_from
            .load(Ordering::Acquire);
        let count = self
            .state
            .black_after_first_input_count
            .load(Ordering::Acquire);
        if from > 0
            && let Some((_, before)) = self
                .state
                .inputs_completed
                .lock()
                .expect("completed inputs")
                .first()
                .copied()
            && capture_number > before
            && (capture_number - before)
                .checked_sub(from)
                .is_some_and(|past| past < count)
        {
            return Err(black_picture());
        }
        if self
            .state
            .black_next
            .try_update(Ordering::AcqRel, Ordering::Acquire, |left| {
                left.checked_sub(1)
            })
            .is_ok()
        {
            return Err(black_picture());
        }
        if self.state.fail_capture.load(Ordering::Acquire)
            || self.state.fail_capture_on.load(Ordering::Acquire) == capture_number
        {
            let error = if self.state.transient_capture_failure.load(Ordering::Acquire) {
                DeviceError::transient("injected capture failure")
            } else {
                DeviceError::fatal("injected capture failure")
            };
            return Err(error
                .with_diagnostic(
                    DeviceErrorCategory::Native,
                    actingcommand_device::codes::DeviceStage::CaptureFrameLayout.location(),
                )
                .with_diagnostic_context(
                    "nemu_ipc",
                    actingcommand_contract::codes::ContractLocation::CaptureSequence,
                    DeviceErrorSensitivity::Sensitive,
                ));
        }
        let input_count = self.state.input_count.load(Ordering::Acquire);
        let transition_after = self
            .state
            .transition_capture_after_inputs
            .load(Ordering::Acquire);
        let transition_after_capture = self
            .state
            .transition_capture_after_capture
            .load(Ordering::Acquire);
        let error_after_capture = self
            .state
            .error_capture_after_capture
            .load(Ordering::Acquire);
        let first = if self.state.unknown_capture.load(Ordering::Acquire) {
            [1, 2, 3]
        } else if (self.state.error_capture_after_input.load(Ordering::Acquire) && input_count > 0)
            || (error_after_capture > 0 && capture_number >= error_after_capture)
        {
            [255, 255, 0]
        } else if (self
            .state
            .transition_capture_after_input
            .load(Ordering::Acquire)
            && input_count > 0)
            || (transition_after > 0 && input_count >= transition_after)
            || (transition_after_capture > 0 && capture_number >= transition_after_capture)
        {
            [0, 0, 255]
        } else {
            [255, 0, 0]
        };
        let stability_region_transition_after_inputs = self
            .state
            .stability_region_transition_after_inputs
            .load(Ordering::Acquire);
        let guard = if self.state.refuse_guard_capture.load(Ordering::Acquire) {
            [1, 2, 3]
        } else if stability_region_transition_after_inputs > 0
            && input_count >= stability_region_transition_after_inputs
        {
            [0, 0, 255]
        } else {
            [0, 255, 0]
        };
        let physical_task_geometry = self.provenance == ExecutionBackendProvenance::PhysicalDevice
            && self.state.physical_task_geometry.load(Ordering::Acquire);
        let (width, height) = if physical_task_geometry {
            self.state.physical_task_extent()
        } else {
            (2, 1)
        };
        let mut pixels = [first.as_slice(), guard.as_slice()].concat();
        if physical_task_geometry {
            pixels.resize(width as usize * height as usize * 3, 0);
        }
        let script = self
            .state
            .pixel_script
            .lock()
            .expect("pixel script")
            .clone();
        if let Some(script) = script {
            for (index, rgb) in script(capture_number, input_count) {
                if let Some(pixel) = pixels.get_mut(index * 3..index * 3 + 3) {
                    pixel.copy_from_slice(&rgb);
                }
            }
        }
        let mut frame = Frame::from_pixels(
            width,
            height,
            pixels,
            PixelFormat::Rgb8,
            match self.provenance {
                ExecutionBackendProvenance::PhysicalDevice
                    if physical_task_geometry && self.state.acipb_capture() =>
                {
                    CaptureBackendName::Acipb
                }
                // Workflow #522 S5b: an emulator's screenshot source names its own backend.
                ExecutionBackendProvenance::PhysicalDevice
                    if physical_task_geometry
                        && self
                            .state
                            .physical_task_rotation_unrecorded
                            .load(Ordering::Acquire) =>
                {
                    CaptureBackendName::NemuIpc
                }
                ExecutionBackendProvenance::PhysicalDevice => CaptureBackendName::AdbScreencap,
                ExecutionBackendProvenance::FixtureSimulation => {
                    CaptureBackendName::FixtureSimulation
                }
            },
        )?;
        let capture_clock = self
            .state
            .capture_clock
            .lock()
            .expect("capture clock")
            .clone();
        if let Some(clock) = capture_clock {
            frame.captured_at = std::time::UNIX_EPOCH
                + Duration::from_millis(clock.sample().expect("the capture clock").unix_ms);
        }
        if physical_task_geometry {
            frame.geometry = self.observe_geometry(std::time::Instant::now())?;
            if let actingcommand_contract::CaptureGeometryObservation::Observed(geometry) =
                &mut frame.geometry
            {
                geometry.frame_transform =
                    Some(actingcommand_contract::CaptureFrameTransform::Identity);
            }
        }
        frame.selection = self
            .state
            .capture_selection
            .lock()
            .expect("capture selection")
            .clone()
            .map(Arc::new);
        Ok(frame)
    }

    fn capture_fresh(
        &mut self,
        floor: Option<actingcommand_device::CaptureFloor>,
    ) -> DeviceResult<Frame> {
        self.state
            .capture_floors
            .lock()
            .expect("capture floors")
            .push(floor);
        if self.state.input_count.load(Ordering::Acquire) > 0
            && let Some(error) = self
                .state
                .capture_error_after_input
                .lock()
                .expect("capture error after input")
                .clone()
        {
            return Err(error);
        }
        let mut frame = self.capture_timed()?;
        frame.backend_open_observations.append(
            &mut self
                .state
                .opened_in_capture
                .lock()
                .expect("opens in a capture"),
        );
        let timing = self
            .state
            .capture_timings
            .lock()
            .expect("capture timings")
            .pop_front();
        if let Some(timing) = timing {
            frame.set_capture_timing(timing);
        }
        if self.state.stream_capture.load(Ordering::Acquire) {
            frame.stream = Some(actingcommand_device::FrameStreamStamp {
                sequence: self.state.capture_count.load(Ordering::Acquire) as u64,
                device_pts_us: 0,
                received_at: Instant::now(),
            });
        }
        Ok(frame)
    }

    fn live_stream(&self) -> Option<actingcommand_device::LiveStream> {
        self.state
            .live_stream
            .lock()
            .expect("fake live stream")
            .clone()
    }

    fn observe_geometry(
        &mut self,
        _deadline: std::time::Instant,
    ) -> DeviceResult<actingcommand_contract::CaptureGeometryObservation> {
        use actingcommand_contract::{
            CaptureAdbDisplayMapping, CaptureExtent, CaptureGeometry, CaptureGeometryNotApplicable,
            CaptureGeometryObservation, CaptureGeometrySource, CaptureGeometryUnknownReason,
            CaptureRotation, CaptureRotationObservation, CaptureRotationSource, CaptureWmSizeKind,
        };
        let read = self.state.geometry_reads.fetch_add(1, Ordering::AcqRel) + 1;
        if read == self.state.geometry_error_on_read.load(Ordering::Acquire)
            && let Some(error) = self
                .state
                .geometry_error
                .lock()
                .expect("geometry error")
                .take()
        {
            return Err(error);
        }
        if self.provenance == ExecutionBackendProvenance::FixtureSimulation {
            return Ok(CaptureGeometryObservation::NotApplicable(
                CaptureGeometryNotApplicable::FixtureSimulation,
            ));
        }
        if !self.state.physical_task_geometry.load(Ordering::Acquire) {
            return Ok(CaptureGeometryObservation::Unknown(
                CaptureGeometryUnknownReason::BackendUnsupported,
            ));
        }
        // The existing fake supplies these dimensions and binding; no device is queried.
        let (width, height) = self.state.physical_task_extent();
        let extent = CaptureExtent::new(width, height).expect("positive fake Task extent");
        if self.state.acipb_capture() {
            return Ok(CaptureGeometryObservation::Observed(
                actingcommand_device::acipb_frame_geometry(extent, 0, std::time::SystemTime::now()),
            ));
        }
        let safe_insets = *self
            .state
            .physical_task_safe_insets
            .lock()
            .expect("fake physical task safe insets");
        // Workflow #522 S5b: an emulator's screenshot source records its display and no rotation.
        if self
            .state
            .physical_task_rotation_unrecorded
            .load(Ordering::Acquire)
        {
            return Ok(CaptureGeometryObservation::Observed(CaptureGeometry {
                backend: CaptureBackendName::NemuIpc,
                source: CaptureGeometrySource::NemuSdkDisplay {
                    sdk_instance_id: 0,
                    sdk_display_id: 0,
                    adb_display_mapping: CaptureAdbDisplayMapping::Unproven,
                },
                logical_display_extent: extent,
                rotation: CaptureRotationObservation::NotProvidedBySource,
                sampled_at: std::time::SystemTime::now(),
                frame_transform: None,
                safe_insets,
            }));
        }
        Ok(CaptureGeometryObservation::Observed(CaptureGeometry {
            backend: CaptureBackendName::AdbScreencap,
            source: CaptureGeometrySource::AdbDefaultDisplay {
                serial: self.audit_endpoint.clone(),
                wm_extent: extent,
                wm_size_kind: CaptureWmSizeKind::Unlabelled,
            },
            logical_display_extent: extent,
            rotation: CaptureRotationObservation::Observed {
                rotation: self
                    .state
                    .physical_task_rotation
                    .lock()
                    .expect("fake physical task rotation")
                    .unwrap_or(CaptureRotation::R0),
                source: CaptureRotationSource::DumpsysDisplayOrientation,
            },
            sampled_at: std::time::SystemTime::now(),
            frame_transform: None,
            safe_insets,
        }))
    }

    fn close_once(
        &mut self,
        authority: actingcommand_device::DeviceCloseAuthority,
    ) -> DeviceResult<actingcommand_device::DeviceResourceCloseOutcome> {
        if let Some(outcome) = &self.close_outcome {
            return outcome.clone();
        }
        self.state
            .capture_close_count
            .fetch_add(1, Ordering::AcqRel);
        self.state.log_session(false);
        if self
            .state
            .require_fenced_capture_close
            .load(Ordering::Acquire)
            && authority.resource_close_witness().is_none()
        {
            self.state
                .unfenced_capture_close_count
                .fetch_add(1, Ordering::AcqRel);
            let outcome = Err(DeviceError::fatal(
                "capture close requires current fenced authority",
            )
            .with_resource_close_cause(
                actingcommand_device::DeviceResourceKind::ProviderConnection,
                actingcommand_device::DeviceResourceClosePhase::DisconnectCall,
                "fake_capture",
                None,
                None,
                actingcommand_device::DeviceResourceQuiescence::Unconfirmed,
                1,
            ));
            self.close_outcome = Some(outcome.clone());
            return outcome;
        }
        let outcome = match self
            .state
            .capture_close_error
            .lock()
            .expect("capture close error")
            .clone()
        {
            Some(error) => Err(error),
            None => Ok(actingcommand_device::DeviceResourceCloseOutcome::confirmed(
                1,
            )),
        };
        self.close_outcome = Some(outcome.clone());
        outcome
    }
}

impl Drop for FakeCapture {
    fn drop(&mut self) {
        if self.close_outcome.is_none() {
            self.close_outcome = Some(Ok(
                actingcommand_device::DeviceResourceCloseOutcome::confirmed(1),
            ));
            self.state
                .capture_close_count
                .fetch_add(1, Ordering::AcqRel);
            self.state.log_session(false);
        }
    }
}

struct FakeEntry {
    instance_id: InstanceId,
    state: Arc<FakeState>,
}

const FAKE_EMULATOR_INDEX: u16 = 0;
const FAKE_EMULATOR_ADB_PORT: u16 = 16384;
/// INST-1 (Workflow #390): the first neutral port of `FakeProvider::with_device_endpoints`.
const FAKE_DEVICE_ADB_PORT_BASE: u16 = 15000;

/// Workflow #369 review C-2: the discovery-bound fake instance, bound to `adb_port` while
/// running and pending while stopped (`None`).
fn fake_discovered_instance(
    instance_id: InstanceId,
    adb_port: Option<u16>,
) -> ResolvedExecutionInstance {
    fake_placed_instance(
        instance_id,
        (FAKE_EMULATOR_INDEX, emulator_controller::FAKE_EMULATOR_NAME),
        adb_port,
    )
}

/// Since 0.12.200: [`fake_discovered_instance`] bound to the emulator of this number and name.
fn fake_placed_instance(
    instance_id: InstanceId,
    (index, name): (u16, &str),
    adb_port: Option<u16>,
) -> ResolvedExecutionInstance {
    let binding = actingcommand_execution_kernel::DiscoveredInstanceBinding::new(
        index,
        name,
        "1.0.0",
        "C:/fixture/MuMuManager.exe",
    );
    let resolved = ResolvedExecutionInstance::new(instance_id, "127.0.0.1:16384");
    match adb_port {
        None => resolved.with_pending_endpoint(
            actingcommand_execution_kernel::PendingAdbEndpoint::new("127.0.0.1", binding),
        ),
        Some(adb_port) => resolved.with_adb_endpoint(
            actingcommand_execution_kernel::ResolvedAdbEndpoint::new("127.0.0.1", adb_port, false)
                .with_discovered_binding(binding),
        ),
    }
}

/// Workflow #369 review C-2: gives a started host's fake instance emulator control and its
/// discovery binding, so a ladder's rung 3 runs on it.
fn bind_fake_emulator(
    host: &RuntimeHost,
    instance_alias: &str,
    instance_id: InstanceId,
    state: &FakeState,
) {
    state.emulator_control.store(true, Ordering::Release);
    host.replace_instance_endpoint_for_test(
        instance_alias,
        fake_discovered_instance(instance_id, Some(FAKE_EMULATOR_ADB_PORT))
            .adb_endpoint()
            .cloned(),
    )
    .expect("bind the fake emulator's discovered endpoint");
}

/// Workflow #511 HOSTDESK-2: the reads a fake provider answers of where the emulator host program
/// runs, in order, the last one kept (`FakeProvider::with_emulator_host_script`).
pub(super) type FakeEmulatorHostScript =
    Arc<std::sync::Mutex<VecDeque<actingcommand_contract::EmulatorHostPlacement>>>;

/// Workflow #511 HOSTDESK-3: the placements a fake provider answers, in order (HOSTDESK-HELD:
/// `in_place` once they are used up), and every request it was asked
/// (`FakeProvider::with_host_placements`). HOSTDESK-4 fix round 2: the rule of the withdrawal
/// reads where the host program runs (the provider's next read) and, where the device crate's
/// `withdrawal_desktop` lets it act, answers the next of `withdrawals` (once they are used up: the
/// host program `FAKE_HOST_PROGRAM` ended on the read's desktop, nothing left); every answer that
/// is not `untouched` is kept in `withdrawn`. HOSTDESK-HELD: how many of the provider's emulator
/// status reads are under way (`reads_in_flight`), and how many were at each placement, in order
/// (`in_flight_at_placement`).
#[derive(Default)]
pub(super) struct FakeHostPlacements {
    pub(super) reports: VecDeque<actingcommand_device::HostPlacementReport>,
    pub(super) requests: Vec<actingcommand_device::HostPlacementRequest>,
    pub(super) withdrawals: VecDeque<actingcommand_device::HostWithdrawal>,
    pub(super) withdrawn: Vec<actingcommand_device::HostWithdrawal>,
    pub(super) reads_in_flight: usize,
    pub(super) in_flight_at_placement: Vec<usize>,
}

/// Workflow #511 HOSTDESK-4 fix round 2: the process id of the host program a fake provider's
/// withdrawal ends unless its script says otherwise.
pub(super) const FAKE_HOST_PROGRAM: u32 = 10;

/// Workflow #511 HOSTDESK-3: a fake provider's placements, shared with the test.
pub(super) type FakeHostPlacementScript = Arc<std::sync::Mutex<FakeHostPlacements>>;

/// #503 EMU-UNSTOP: one process of a fake process table, as the system's process table and its
/// reads give it (`None`: what cannot be read).
#[derive(Debug, Clone)]
pub(super) struct FakeProcess {
    pub(super) process_id: u32,
    pub(super) parent_process_id: u32,
    pub(super) image_name: &'static str,
    pub(super) image_path: Option<String>,
    pub(super) command_line: Option<String>,
    pub(super) created: Option<u64>,
}

/// #503 EMU-UNSTOP: the process table behind a fake provider's read and end of an instance's
/// processes (`FakeState::instance_processes`), which go through the device crate's own MuMu read
/// and end (`read_mumu_instance_processes`, `end_mumu_instance_process`) over it: the vendor
/// command line `manager` of the installation, the instance's number `instance_index`, the
/// processes, the ids ended (an end removes the process), how many reads the provider made, and
/// whether an end stops the emulator (the scripted controller's next status read answers stopped).
pub(super) struct FakeInstanceProcesses {
    pub(super) manager: PathBuf,
    pub(super) instance_index: u16,
    pub(super) processes: std::sync::Mutex<Vec<FakeProcess>>,
    pub(super) ended: std::sync::Mutex<Vec<u32>>,
    pub(super) reads: AtomicUsize,
    pub(super) end_stops_emulator: bool,
}

impl FakeInstanceProcesses {
    fn process(&self, process_id: u32) -> Option<FakeProcess> {
        self.processes
            .lock()
            .expect("the fake process table")
            .iter()
            .find(|process| process.process_id == process_id)
            .cloned()
    }

    /// The ids ended so far, in order.
    pub(super) fn ended(&self) -> Vec<u32> {
        self.ended.lock().expect("the fake ends").clone()
    }

    /// The ids still in the table, in order.
    pub(super) fn left(&self) -> Vec<u32> {
        self.processes
            .lock()
            .expect("the fake process table")
            .iter()
            .map(|process| process.process_id)
            .collect()
    }
}

impl actingcommand_device::DesktopSystem for FakeInstanceProcesses {
    fn window_station_name(&self) -> Result<String, actingcommand_device::DesktopSystemError> {
        Ok(actingcommand_device::INTERACTIVE_WINDOW_STATION.to_owned())
    }

    fn thread_desktop_name(&self) -> Result<String, actingcommand_device::DesktopSystemError> {
        Ok(actingcommand_device::DEFAULT_DESKTOP.to_owned())
    }

    fn desktop_names(&self) -> Result<Vec<String>, actingcommand_device::DesktopSystemError> {
        Ok(vec![actingcommand_device::DEFAULT_DESKTOP.to_owned()])
    }

    fn desktop_window_processes(
        &self,
        _desktop: &str,
        _time_left: Duration,
    ) -> Result<Vec<u32>, actingcommand_device::DesktopSystemError> {
        Ok(Vec::new())
    }

    fn processes_named(
        &self,
        image_names: &[&str],
    ) -> Result<
        Vec<actingcommand_device::ProcessSnapshotEntry>,
        actingcommand_device::DesktopSystemError,
    > {
        Ok(self
            .processes
            .lock()
            .expect("the fake process table")
            .iter()
            .filter(|process| {
                image_names
                    .iter()
                    .any(|name| name.eq_ignore_ascii_case(process.image_name))
            })
            .map(|process| actingcommand_device::ProcessSnapshotEntry {
                process_id: process.process_id,
                parent_process_id: process.parent_process_id,
                image_name: process.image_name.to_owned(),
                created: process.created,
            })
            .collect())
    }

    fn process_created(&self, process_id: u32) -> Option<u64> {
        self.process(process_id)?.created
    }

    fn process_command_line(&self, process_id: u32) -> Option<String> {
        self.process(process_id)?.command_line
    }

    fn process_image_path(&self, process_id: u32) -> Option<String> {
        self.process(process_id)?.image_path
    }

    fn now(&self) -> Duration {
        Duration::ZERO
    }
}

impl actingcommand_device::DesktopControl for FakeInstanceProcesses {
    fn executable_exists(&self, _path: &Path) -> bool {
        false
    }

    fn open_desktop(&self, _name: &str) -> Result<(), actingcommand_device::DesktopSystemError> {
        Err(actingcommand_device::DesktopSystemError::Unsupported)
    }

    fn breakaway_allowed(&self) -> Result<bool, actingcommand_device::DesktopSystemError> {
        Ok(false)
    }

    fn start_process(
        &self,
        _start: &actingcommand_device::ProcessStart<'_>,
    ) -> Result<actingcommand_device::StartedProcess, actingcommand_device::StartError> {
        Err(actingcommand_device::StartError::Unsupported)
    }

    /// Ends the process only while its id names the process of `created`: it leaves the table
    /// and its id is kept in `ended`.
    fn end_process(
        &self,
        process_id: u32,
        created: u64,
        _wait: Duration,
    ) -> Result<actingcommand_device::ProcessEnd, actingcommand_device::DesktopSystemError> {
        let mut processes = self.processes.lock().expect("the fake process table");
        let Some(position) = processes.iter().position(|process| {
            process.process_id == process_id && process.created == Some(created)
        }) else {
            return Ok(actingcommand_device::ProcessEnd::IdentityChanged);
        };
        processes.remove(position);
        self.ended.lock().expect("the fake ends").push(process_id);
        Ok(actingcommand_device::ProcessEnd::Exited)
    }

    fn pause(&self, _duration: Duration) {}
}

pub(super) struct FakeProvider {
    entries: BTreeMap<String, FakeEntry>,
    advertised_aliases: Option<Vec<String>>,
    provenance: ExecutionBackendProvenance,
    vision_provider: Option<Arc<dyn VisionProvider>>,
    resolved_override: Option<Arc<std::sync::Mutex<ResolvedExecutionInstance>>>,
    // Workflow #398 RD-1b: one entry's own resolution (`with_resolved_for`), ahead of the
    // others.
    resolved_for: BTreeMap<String, ResolvedExecutionInstance>,
    // Workflow #513 hot slice 6: the resolution of an entry replaced while the host runs
    // (`replace_resolution`), ahead of every other.
    replaced: std::sync::Mutex<BTreeMap<String, ResolvedExecutionInstance>>,
    // INST-1 (Workflow #390): every physical entry resolves with a bound ADB endpoint of its
    // own (`with_device_endpoints`).
    device_endpoints: bool,
    // Workflow #383 AO-4q: the scripted answer of an on-demand instance discovery
    // (`with_discovery`); without one the provider refuses discovery as a provider without a
    // discovery surface does.
    discovery: Option<ProviderInstanceDiscovery>,
    // Workflow #398 RD-2: the device-link watches a provider with handsets opens and the
    // reconnects it was asked for (`with_link_watch`); without it the provider has none.
    link_watches: Option<Arc<FakeLinkWatches>>,
    // Workflow #398 RD-5b: the scripted device state of a bound handset (`with_handset`); a bound
    // handset without one answers as a healthy one (awake, no keyguard, on a charger, cool).
    handsets: BTreeMap<String, Arc<FakeHandset>>,
    // Workflow #511 HOSTDESK-1: where the emulator host program runs and how many times it was
    // read (`with_emulator_host`); without it the provider has no emulator host, as the default.
    // HOSTDESK-2: the reads to answer in order, the last one every read after it
    // (`with_emulator_host_script`).
    emulator_host: Option<(FakeEmulatorHostScript, Arc<AtomicUsize>)>,
    // Workflow #511 HOSTDESK-3: the placements of the emulator host program to answer, and the
    // requests asked (`with_host_placements`); without them the provider places nothing, as the
    // default.
    host_placements: Option<FakeHostPlacementScript>,
}

// Workflow #398 RD-5b: the device state of a fake handset, answered in the shapes RD-5a's
// parsers read. Each read answers the state as it stands; the wake key lights the screen unless
// `wake_fails`, the keyguard dismissal clears a keyguard without a credential unless
// `dismiss_fails`. Every command that reaches the handset is recorded in order, and a settle wait
// is recorded, never slept; `consulted` counts every time the host asked the provider for the
// alias's device state, bound handset or not.
#[derive(Default)]
pub(super) struct FakeHandset {
    state: std::sync::Mutex<FakeHandsetState>,
    commands: std::sync::Mutex<Vec<FakeHandsetCommand>>,
    consulted: AtomicUsize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum FakeHandsetCommand {
    Read(actingcommand_device::DeviceStateRead),
    Act(actingcommand_device::DeviceStateAction),
    Settle(Duration),
}

#[derive(Debug, Clone)]
pub(super) struct FakeHandsetState {
    pub(super) screen: &'static str,
    pub(super) keyguard_showing: bool,
    pub(super) keyguard_secure: bool,
    pub(super) ac_powered: bool,
    pub(super) usb_powered: bool,
    pub(super) battery_status: u8,
    pub(super) battery_level: u8,
    pub(super) thermal_status: u8,
    pub(super) foreground: Option<&'static str>,
    pub(super) home: &'static str,
    pub(super) screen_off_timeout_ms: u64,
    pub(super) wake_fails: bool,
    pub(super) dismiss_fails: bool,
    // Workflow #398 RD-4: the next this many keyguard reads find a keyguard that waits for a
    // person (shown and secure), whatever the state says; each read takes one.
    pub(super) locked_keyguard_reads: u32,
    // Workflow #515 NO-WAKE: the next this many power reads find the screen awake, whatever the
    // state says; each read takes one.
    pub(super) awake_power_reads: u32,
}

impl Default for FakeHandsetState {
    fn default() -> Self {
        Self {
            screen: "Awake",
            keyguard_showing: false,
            keyguard_secure: false,
            ac_powered: true,
            usb_powered: false,
            battery_status: 2,
            battery_level: 80,
            thermal_status: 0,
            foreground: None,
            home: "com.example.launcher",
            screen_off_timeout_ms: 600_000,
            wake_fails: false,
            dismiss_fails: false,
            locked_keyguard_reads: 0,
            awake_power_reads: 0,
        }
    }
}

impl FakeHandset {
    /// Changes the handset's state as `change` says.
    fn script(&self, change: impl FnOnce(&mut FakeHandsetState)) {
        change(&mut self.state.lock().expect("fake handset state"));
    }

    /// How often the host asked the provider for this alias's device state.
    fn consulted(&self) -> usize {
        self.consulted.load(Ordering::Acquire)
    }

    /// Every command that reached the handset, in order.
    fn commands(&self) -> Vec<FakeHandsetCommand> {
        self.commands.lock().expect("fake handset commands").clone()
    }

    /// The device-effect commands that reached the handset, in order.
    fn actions(&self) -> Vec<actingcommand_device::DeviceStateAction> {
        self.commands()
            .into_iter()
            .filter_map(|command| match command {
                FakeHandsetCommand::Act(action) => Some(action),
                FakeHandsetCommand::Read(_) | FakeHandsetCommand::Settle(_) => None,
            })
            .collect()
    }

    fn answer(&self, command: actingcommand_device::DeviceStateRead) -> String {
        use actingcommand_device::DeviceStateRead as Read;
        let state = {
            let mut state = self.state.lock().expect("fake handset state");
            if command == Read::Keyguard && state.locked_keyguard_reads > 0 {
                state.locked_keyguard_reads -= 1;
                let mut locked = state.clone();
                locked.keyguard_showing = true;
                locked.keyguard_secure = true;
                locked
            } else if command == Read::Power && state.awake_power_reads > 0 {
                state.awake_power_reads -= 1;
                let mut awake = state.clone();
                awake.screen = "Awake";
                awake
            } else {
                state.clone()
            }
        };
        match command {
            Read::Power => format!(
                "Power Manager State:\n  mDirty=0x0\n  mWakefulness={}\n  mWakefulnessChanging=false\n",
                state.screen
            ),
            Read::Keyguard => format!(
                "WINDOW MANAGER POLICY STATE (dumpsys window policy)\n    KeyguardServiceDelegate\n      showing={}\n      secure={}\n",
                state.keyguard_showing, state.keyguard_secure
            ),
            Read::Battery => format!(
                "Current Battery Service state:\n  AC powered: {}\n  USB powered: {}\n  Wireless powered: false\n  Dock powered: false\n  status: {}\n  level: {}\n  temperature: 305\n",
                state.ac_powered, state.usb_powered, state.battery_status, state.battery_level
            ),
            Read::Thermal => format!("Thermal Status: {}\n", state.thermal_status),
            Read::Foreground => match state.foreground {
                Some(package) => format!(
                    "  topResumedActivity=ActivityRecord{{4c1d07 u0 {package}/.MainActivity t42}}\nac_dumpsys_rc=0\n"
                ),
                None => "ac_dumpsys_rc=0\n".to_owned(),
            },
            Read::Home => format!(
                "priority=0 preferredOrder=0 match=0x108000 specificIndex=-1 isDefault=true\n{}/.LauncherActivity\n",
                state.home
            ),
            Read::ScreenOffTimeout => format!("{}\n", state.screen_off_timeout_ms),
            Read::StayOnWhilePluggedIn => "0\n".to_owned(),
        }
    }
}

/// The fake handset as the device-state checks reach it.
struct FakeHandsetShell<'a> {
    handset: &'a FakeHandset,
    alias: &'a str,
}

fn fake_command_output(stdout: String) -> actingcommand_device::CommandOutput {
    actingcommand_device::CommandOutput {
        stdout,
        stderr: String::new(),
        stdout_lossy_decode: false,
        stderr_lossy_decode: false,
    }
}

impl actingcommand_device::DeviceStateShell for FakeHandsetShell<'_> {
    fn read(
        &mut self,
        command: actingcommand_device::DeviceStateRead,
    ) -> DeviceResult<actingcommand_device::CommandOutput> {
        self.handset
            .commands
            .lock()
            .expect("fake handset commands")
            .push(FakeHandsetCommand::Read(command));
        Ok(fake_command_output(self.handset.answer(command)))
    }

    fn act(
        &mut self,
        _witness: &actingcommand_contract::FencedWrite,
        command: actingcommand_device::DeviceStateAction,
    ) -> DeviceResult<actingcommand_device::CommandOutput> {
        use actingcommand_device::DeviceStateAction as Action;
        self.handset
            .commands
            .lock()
            .expect("fake handset commands")
            .push(FakeHandsetCommand::Act(command));
        self.handset.script(|state| match command {
            Action::Wake if !state.wake_fails => state.screen = "Awake",
            Action::DismissKeyguard if !state.dismiss_fails && !state.keyguard_secure => {
                state.keyguard_showing = false;
            }
            Action::Wake | Action::DismissKeyguard => {}
        });
        Ok(fake_command_output(String::new()))
    }

    fn settle(&mut self, wait: Duration) {
        self.handset
            .commands
            .lock()
            .expect("fake handset commands")
            .push(FakeHandsetCommand::Settle(wait));
    }

    fn device_label(&self) -> String {
        actingcommand_device::handset_label(self.alias)
    }
}

// Workflow #398 RD-2: what a fake provider's device-link watches saw. A watch reports nothing by
// itself (a test hands the host its events, `device_link_event_for_test`); it blocks its reader
// until it is stopped. The fake records each reconnect by alias; the provider surface has no
// other command, so no `kill-server` can reach a device through it.
// Workflow #513 B1-H1: while `fail_opens` is set, a watch does not start (as a process that
// cannot be spawned) and is not counted as opened. Fix round 1: every open and stop is logged in
// order, each watch by its number (its place among the opened ones); while the opens are held
// (`hold_opens`), an open waits in the provider, as a process slow to start, until they are let
// go (`release_opens`), each waiting open counted (`held`); while `no_watch` is set, the provider
// opens no watch (as one that has no bound handset); with `fail_next_stop` set, the next stop of a
// running watch answers a failure, its reader let go all the same. Since 0.12.198: a watch's first
// list is overdue after `first_list_within`, a day when a test sets none.
#[derive(Default)]
pub(super) struct FakeLinkWatches {
    opened: AtomicUsize,
    stopped: AtomicUsize,
    reconnects: std::sync::Mutex<Vec<String>>,
    fail_opens: AtomicBool,
    log: std::sync::Mutex<Vec<FakeWatchStep>>,
    hold: (std::sync::Mutex<bool>, std::sync::Condvar),
    held: AtomicUsize,
    no_watch: AtomicBool,
    fail_next_stop: AtomicBool,
    first_list_within: std::sync::Mutex<Option<Duration>>,
}

// Workflow #513 B1-H1 fix round 1: one step of a fake provider's watches, the watch by its number.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum FakeWatchStep {
    Opened(usize),
    Stopped(usize),
    /// A stop that answered a failure (`fail_next_stop`).
    StopFailed(usize),
}

impl FakeLinkWatches {
    fn opened(&self) -> usize {
        self.opened.load(Ordering::Acquire)
    }

    fn stopped(&self) -> usize {
        self.stopped.load(Ordering::Acquire)
    }

    fn reconnects(&self) -> Vec<String> {
        self.reconnects.lock().expect("fake reconnects").clone()
    }

    /// Workflow #513 B1-H1 fix round 1: every open and stop so far, in order.
    fn log(&self) -> Vec<FakeWatchStep> {
        self.log.lock().expect("fake link watch log").clone()
    }

    fn push(&self, step: FakeWatchStep) {
        self.log.lock().expect("fake link watch log").push(step);
    }

    /// Workflow #513 B1-H1 fix round 1: every open from now on waits until the opens are let go.
    fn hold_opens(&self) {
        *self.hold.0.lock().expect("fake link watch hold") = true;
    }

    /// Lets every waiting open go on; the next ones open at once. A poisoned hold is let go too,
    /// so a test that fails while an open waits does not leave it waiting.
    fn release_opens(&self) {
        let (holding, released) = &self.hold;
        *holding
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = false;
        released.notify_all();
    }

    /// How many opens waited.
    fn held(&self) -> usize {
        self.held.load(Ordering::Acquire)
    }

    /// An open waits here while the opens are held.
    fn wait_while_held(&self) {
        let (holding, released) = &self.hold;
        let mut held = holding.lock().expect("fake link watch hold");
        if *held {
            self.held.fetch_add(1, Ordering::AcqRel);
        }
        while *held {
            held = released.wait(held).expect("fake link watch hold");
        }
    }
}

type FakeLinkWatchStopped = Arc<(std::sync::Mutex<bool>, std::sync::Condvar)>;

struct FakeLinkWatch {
    watches: Arc<FakeLinkWatches>,
    stopped: FakeLinkWatchStopped,
    number: usize,
}

impl actingcommand_execution_kernel::DeviceLinkWatch for FakeLinkWatch {
    fn next_event(&mut self) -> actingcommand_execution_kernel::DeviceLinkWatchEvent {
        let (stopped, changed) = &*self.stopped;
        let mut guard = stopped.lock().expect("fake link watch");
        while !*guard {
            guard = changed.wait(guard).expect("fake link watch");
        }
        actingcommand_execution_kernel::DeviceLinkWatchEvent::Ended
    }

    fn first_list_within(&self) -> Duration {
        self.watches
            .first_list_within
            .lock()
            .expect("fake first list")
            .unwrap_or(Duration::from_secs(86_400))
    }

    fn stopper(&self) -> Arc<dyn actingcommand_execution_kernel::DeviceLinkWatchStop> {
        Arc::new(FakeLinkWatchStop {
            watches: Arc::clone(&self.watches),
            stopped: Arc::clone(&self.stopped),
            number: self.number,
        })
    }
}

struct FakeLinkWatchStop {
    watches: Arc<FakeLinkWatches>,
    stopped: FakeLinkWatchStopped,
    number: usize,
}

impl actingcommand_execution_kernel::DeviceLinkWatchStop for FakeLinkWatchStop {
    fn stop(&self) -> DeviceResult<()> {
        let (stopped, changed) = &*self.stopped;
        let mut guard = stopped.lock().expect("fake link watch");
        let mut failed = false;
        if !*guard {
            *guard = true;
            failed = self.watches.fail_next_stop.swap(false, Ordering::AcqRel);
            if failed {
                self.watches.push(FakeWatchStep::StopFailed(self.number));
            } else {
                self.watches.stopped.fetch_add(1, Ordering::AcqRel);
                self.watches.push(FakeWatchStep::Stopped(self.number));
            }
        }
        changed.notify_all();
        if failed {
            return Err(DeviceError::fatal(
                "fake link watch: the stop is not confirmed",
            ));
        }
        Ok(())
    }
}

impl FakeProvider {
    pub(super) fn one(alias: &str, instance_id: InstanceId, state: Arc<FakeState>) -> Self {
        Self::from_entries([(alias.to_string(), instance_id, state)])
    }

    fn from_entries(
        entries: impl IntoIterator<Item = (String, InstanceId, Arc<FakeState>)>,
    ) -> Self {
        Self {
            entries: entries
                .into_iter()
                .map(|(alias, instance_id, state)| (alias, FakeEntry { instance_id, state }))
                .collect(),
            advertised_aliases: None,
            provenance: ExecutionBackendProvenance::PhysicalDevice,
            vision_provider: None,
            resolved_override: None,
            resolved_for: BTreeMap::new(),
            replaced: std::sync::Mutex::default(),
            device_endpoints: false,
            discovery: None,
            link_watches: None,
            handsets: BTreeMap::new(),
            emulator_host: None,
            host_placements: None,
        }
    }

    /// Workflow #511 HOSTDESK-3: every placement of the emulator host program answers the next
    /// report of `script` (`untouched` once they are used up) and is recorded there.
    fn with_host_placements(mut self, script: FakeHostPlacementScript) -> Self {
        self.host_placements = Some(script);
        self
    }

    /// Workflow #511 HOSTDESK-HELD: an emulator status read begins (`began`) or ends, counted in
    /// the placement script's reads under way when the provider has one.
    fn count_state_read(&self, began: bool) {
        let Some(script) = self.host_placements.as_ref() else {
            return;
        };
        let mut script = script.lock().expect("the placement script");
        script.reads_in_flight = if began {
            script.reads_in_flight.saturating_add(1)
        } else {
            script.reads_in_flight.saturating_sub(1)
        };
    }

    /// Workflow #511 HOSTDESK-1: every read of the emulator host answers `placement` and counts
    /// itself in `reads`.
    fn with_emulator_host(
        self,
        placement: actingcommand_contract::EmulatorHostPlacement,
        reads: Arc<AtomicUsize>,
    ) -> Self {
        self.with_emulator_host_script(
            Arc::new(std::sync::Mutex::new(VecDeque::from([placement]))),
            reads,
        )
    }

    /// Workflow #511 HOSTDESK-2: the reads of the emulator host answer `script` in order, its
    /// last entry every read after it (a test may replace the entries meanwhile), each read
    /// counted in `reads`.
    fn with_emulator_host_script(
        mut self,
        script: FakeEmulatorHostScript,
        reads: Arc<AtomicUsize>,
    ) -> Self {
        self.emulator_host = Some((script, reads));
        self
    }

    /// Workflow #398 RD-5b: the bound handset `instance_alias` answers its device-state checks
    /// from `handset`.
    fn with_handset(mut self, instance_alias: &str, handset: Arc<FakeHandset>) -> Self {
        self.handsets.insert(instance_alias.to_owned(), handset);
        self
    }

    /// Workflow #398 RD-2: the provider opens device-link watches into `watches` and records the
    /// reconnects it is asked for there.
    fn with_link_watch(mut self, watches: Arc<FakeLinkWatches>) -> Self {
        self.link_watches = Some(watches);
        self
    }

    /// Workflow #383 AO-4q: answers an on-demand instance discovery with `discovery`.
    fn with_discovery(mut self, discovery: ProviderInstanceDiscovery) -> Self {
        self.discovery = Some(discovery);
        self
    }

    /// Workflow #398 RD-1b: `instance_alias` resolves as `resolved`; the other entries as before.
    fn with_resolved_for(mut self, instance_alias: &str, resolved: ResolvedExecutionInstance) -> Self {
        self.resolved_for.insert(instance_alias.to_owned(), resolved);
        self
    }

    /// Workflow #513 hot slice 6: `instance_alias` resolves as `resolved` from now on, as an entry a
    /// registry replaced while the host runs does.
    fn replace_resolution(&self, instance_alias: &str, resolved: ResolvedExecutionInstance) {
        self.replaced
            .lock()
            .expect("the replaced entries")
            .insert(instance_alias.to_owned(), resolved);
    }

    /// INST-1 (Workflow #390): every physical entry resolves with a bound ADB endpoint of its
    /// own (one neutral port per entry, in alias order), as configured instances do, so a
    /// start prepares and self-checks each of them (`device_self_checked`).
    fn with_device_endpoints(mut self) -> Self {
        self.device_endpoints = true;
        self
    }

    fn fixture_simulation(mut self) -> Self {
        self.provenance = ExecutionBackendProvenance::FixtureSimulation;
        self
    }

    fn with_inventory(mut self, aliases: impl IntoIterator<Item = String>) -> Self {
        self.advertised_aliases = Some(aliases.into_iter().collect());
        self
    }

    fn with_vision_provider(mut self, vision_provider: Arc<dyn VisionProvider>) -> Self {
        self.vision_provider = Some(vision_provider);
        self
    }

    fn with_resolved_override(
        mut self,
        resolved: Arc<std::sync::Mutex<ResolvedExecutionInstance>>,
    ) -> Self {
        self.resolved_override = Some(resolved);
        self
    }

    /// Whether the instance's opens report a passed native open (`FakeState::observed_open`).
    fn observed_open(&self, instance_alias: &str) -> bool {
        self.entries
            .get(instance_alias)
            .is_some_and(|entry| entry.state.observed_open.load(Ordering::Acquire))
    }

    /// Whether the instance resolves with a pending endpoint: its emulator's binding is pending, or
    /// (since 0.12.200) a test resolves it so.
    fn resolves_pending(&self, instance_alias: &str) -> bool {
        self.resolve_registered(instance_alias)
            .is_some_and(|resolved| {
                resolved
                    .adb_endpoint()
                    .is_some_and(actingcommand_execution_kernel::ResolvedInstanceEndpoint::is_pending)
            })
    }
}

/// #411 A48: the device registry's refusal of an open on a pending endpoint (`require_bound`),
/// for a fake with `refuse_pending_opens` that resolves with one (`pending`).
fn refuse_pending_open(state: &FakeState, pending: bool) -> DeviceResult<()> {
    if state.refuse_pending_opens.load(Ordering::Acquire) && pending {
        return Err(DeviceError::fatal(
            "adb endpoint pending: the discovered instance was stopped and has reported no ADB port",
        )
        .with_diagnostic(
            DeviceErrorCategory::Protocol,
            crate::codes::HostLocation::AdbEndpointPending,
        ));
    }
    Ok(())
}

/// Workflow #369 (verify-666 L6): an opened fake backend with an unobserved report, or with a
/// passed native one (capture `adb_screencap` 1280x720; input `adb_shell_input` with its
/// geometry), so a preparation's self-check passes.
fn fake_opened_backend<T>(
    backend: T,
    entry: actingcommand_contract::BackendOpenEntry,
    observed: bool,
) -> actingcommand_device::OpenedBackend<T> {
    use actingcommand_contract::{BackendObservationStatus, BackendOpenReport, BackendOpenSource};
    if !observed {
        return actingcommand_device::OpenedBackend::unobserved(backend, entry);
    }
    let mut report = BackendOpenReport::unobserved(entry);
    report.source = BackendOpenSource::Native;
    report.status = BackendObservationStatus::Passed;
    report.connection = BackendObservationStatus::Passed;
    if entry == actingcommand_contract::BackendOpenEntry::Capture {
        report.requested = "adb_screencap".to_owned();
        report.selected = Some("adb_screencap".to_owned());
        report.capture_check = BackendObservationStatus::Passed;
        report.frame_width = Some(1280);
        report.frame_height = Some(720);
    } else {
        report.requested = "adb_shell_input".to_owned();
        report.selected = Some("adb_shell_input".to_owned());
        report.input_check = BackendObservationStatus::Passed;
        report.input_geometry = Some(actingcommand_contract::BackendInputGeometryObservation {
            natural_max_x: 1280,
            natural_max_y: 720,
            rotation_degrees: 0,
        });
    }
    actingcommand_device::OpenedBackend::new(backend, report)
}

/// #402 HS-2: the configuration a fake registration with these backends reports (neutral test
/// values).
fn fake_device_configuration(
    touch: &str,
    capture: &str,
) -> actingcommand_contract::EffectiveDeviceConfiguration {
    actingcommand_contract::EffectiveDeviceConfiguration {
        input_backend: touch.to_owned(),
        capture_backend: capture.to_owned(),
        input_adb: "<sealed-test>".to_owned(),
        capture_adb: "<sealed-test>".to_owned(),
        configured_serial: None,
        resolved_serial: "TESTSERIAL0001".to_owned(),
        input_command_timeout_ms: 5_000,
        capture_command_timeout_ms: 5_000,
        capture_timeout_ms: 5_000,
        configured_mumu_root: None,
        configured_capture_dll: None,
    }
}

impl FakeProvider {
    /// The package the fake device reports as the resumed activity of `instance_alias`, whose
    /// assigned application is `assigned`: the scripted foreground (STORE-FG-2), else `assigned`
    /// unless its Android is down. Workflow #515 FREE-TOUCH: the foreground query and the window
    /// focus query with no scripted focus read it alike.
    fn resumed_application(&self, instance_alias: &str, assigned: &str) -> Option<String> {
        let android_down = self
            .entries
            .get(instance_alias)
            .is_some_and(|entry| entry.state.android_down.load(Ordering::Acquire));
        // STORE-FG-2: a scripted foreground, from the inputs and application commands so far.
        let scripted = self.entries.get(instance_alias).and_then(|entry| {
            let script = entry
                .state
                .foreground_script
                .lock()
                .expect("foreground script")
                .clone()?;
            Some(script(
                entry.state.input_count.load(Ordering::Acquire),
                entry.state.application_count.load(Ordering::Acquire),
            ))
        });
        match scripted {
            Some(foreground) => foreground,
            None => (!android_down).then(|| assigned.to_owned()),
        }
    }

    /// The instance as the fake registers it, before #402 HS-2's backends.
    fn resolve_registered(&self, instance_alias: &str) -> Option<ResolvedExecutionInstance> {
        let entry = self.entries.get(instance_alias)?;
        if entry.state.emulator_control.load(Ordering::Acquire) {
            let mut resolved = fake_placed_instance(
                entry.instance_id,
                entry.state.emulator.placed(),
                entry.state.emulator.bound_port(),
            );
            if let Some(profile) = &entry.state.emulator_profile {
                resolved = resolved.with_capabilities(profile.clone());
            }
            return Some(resolved);
        }
        let replaced = self.replaced.lock().expect("the replaced entries");
        if let Some(resolved) = replaced
            .get(instance_alias)
            .or_else(|| self.resolved_for.get(instance_alias))
        {
            return Some(resolved.clone());
        }
        drop(replaced);
        if let Some(resolved) = &self.resolved_override {
            return Some(
                resolved
                    .lock()
                    .expect("resolved instance override poisoned")
                    .clone(),
            );
        }
        Some(match self.provenance {
            ExecutionBackendProvenance::PhysicalDevice if self.device_endpoints => {
                let index = self
                    .entries
                    .keys()
                    .position(|alias| alias == instance_alias)
                    .and_then(|index| u16::try_from(index).ok())
                    .expect("a registered fake entry");
                let adb_port = FAKE_DEVICE_ADB_PORT_BASE + index;
                ResolvedExecutionInstance::new(entry.instance_id, format!("127.0.0.1:{adb_port}"))
                    .with_adb_endpoint(actingcommand_execution_kernel::ResolvedAdbEndpoint::new(
                        "127.0.0.1",
                        adb_port,
                        false,
                    ))
            }
            ExecutionBackendProvenance::PhysicalDevice => {
                ResolvedExecutionInstance::new(entry.instance_id, "127.0.0.1:16384")
            }
            ExecutionBackendProvenance::FixtureSimulation => {
                ResolvedExecutionInstance::fixture_simulation(entry.instance_id)
            }
        })
    }
}

impl ExecutionBackendProvider for FakeProvider {
    fn instance_aliases(&self) -> Vec<String> {
        self.advertised_aliases
            .clone()
            .unwrap_or_else(|| self.entries.keys().cloned().collect())
    }

    // #402 HS-2: an instance whose backends are set resolves with them in its configuration.
    fn resolve(&self, instance_alias: &str) -> Option<ResolvedExecutionInstance> {
        let resolved = self.resolve_registered(instance_alias)?;
        let backends = self
            .entries
            .get(instance_alias)?
            .state
            .backends
            .lock()
            .expect("fake backends")
            .clone();
        Some(match backends {
            Some((touch, capture)) => resolved.with_configuration(fake_device_configuration(
                &touch, &capture,
            )),
            None => resolved,
        })
    }

    // #402 HS-2: the registration takes these backends (recorded with the input opens before
    // the switch), as the device registry's entry does; nothing is opened.
    fn switch_instance_backends(
        &self,
        instance_alias: &str,
        touch: actingcommand_device::TouchBackendChoice,
        capture: actingcommand_device::CaptureBackendChoice,
    ) -> DeviceResult<Option<u32>> {
        let entry = self
            .entries
            .get(instance_alias)
            .ok_or_else(|| DeviceError::fatal("fake instance is not registered"))?;
        // #402 HS-5: a paired device's registration takes them too, with its own checks.
        let index = match paired_device(&entry.state) {
            Some(paired) => paired.switch(instance_alias, touch, capture)?,
            None => None,
        };
        let (touch, capture) = (touch.as_str().to_owned(), capture.as_str().to_owned());
        entry.state.switches.lock().expect("fake switches").push((
            touch.clone(),
            capture.clone(),
            entry.state.open_count.load(Ordering::Acquire),
        ));
        *entry.state.backends.lock().expect("fake backends") = Some((touch, capture));
        Ok(index)
    }

    // #402 HS-5: a paired device's resolution; otherwise none, as before.
    fn resolved_nemu_app_index(&self, instance_alias: &str) -> Option<u32> {
        let entry = self.entries.get(instance_alias)?;
        paired_device(&entry.state)?.resolved_index(instance_alias)
    }

    // Workflow #515 ACIPB-WIRE fix round 1: the idle time set for the instance's ACIPB touch.
    fn acipb_idle_timeout(&self, instance_alias: &str) -> Option<std::time::Duration> {
        let millis = self
            .entries
            .get(instance_alias)?
            .state
            .acipb_idle_ms
            .load(Ordering::Acquire);
        (millis > 0).then_some(std::time::Duration::from_millis(millis))
    }

    // Since 0.12.206: what was set for the instance's Nemu input (`lift_reserve_ms`).
    fn nemu_lift_reserve(&self, instance_alias: &str) -> Option<std::time::Duration> {
        let millis = self
            .entries
            .get(instance_alias)?
            .state
            .lift_reserve_ms
            .load(Ordering::Acquire);
        (millis > 0).then_some(std::time::Duration::from_millis(millis))
    }

    fn vision_provider(&self) -> Option<Arc<dyn VisionProvider>> {
        self.vision_provider.as_ref().map(Arc::clone)
    }

    // The console's live view, S6: the instance's scripted streams answer the open; without any
    // the provider opens none, as the default.
    fn open_display_stream(
        &self,
        instance_alias: &str,
        _expected: Option<&actingcommand_execution_kernel::ResolvedAdbEndpoint>,
        settings: &actingcommand_device::DisplayStreamSettings,
        stopped: &dyn Fn() -> bool,
    ) -> Result<
        Option<actingcommand_device::OpenedDisplayStream>,
        actingcommand_device::DisplayStreamOpenFailure,
    > {
        let streams = self.entries.get(instance_alias).and_then(|entry| {
            entry
                .state
                .display_streams
                .lock()
                .expect("fake display streams")
                .clone()
        });
        match streams {
            Some(streams) => streams.open(settings, stopped),
            None => Ok(None),
        }
    }

    // #402 HS-3: a paired open fails with the error set for it; otherwise there is none.
    // #402 HS-5: a paired device answers the open; the fake's own backends serve a session it
    // opened.
    fn open_nemu_session(
        &self,
        instance_alias: &str,
        memory: Option<&actingcommand_device::FrameMemoryBudget>,
    ) -> DeviceResult<
        Option<actingcommand_device::OpenedBackend<actingcommand_device::NemuSessionBackends>>,
    > {
        if let Some(paired) = self
            .entries
            .get(instance_alias)
            .and_then(|entry| paired_device(&entry.state))
        {
            return paired.open(instance_alias, memory).map(|()| None);
        }
        let error = self.entries.get(instance_alias).and_then(|entry| {
            entry
                .state
                .nemu_open_error
                .lock()
                .expect("nemu open error")
                .clone()
        });
        match error {
            Some(error) => Err(error),
            None => Ok(None),
        }
    }

    fn open_input(
        &self,
        instance_alias: &str,
    ) -> DeviceResult<actingcommand_device::OpenedBackend<Box<dyn InputBackend>>> {
        let open = || -> DeviceResult<Box<dyn InputBackend>> {
            let entry = self
                .entries
                .get(instance_alias)
                .ok_or_else(|| DeviceError::fatal("fake instance is not registered"))?;
            refuse_pending_open(&entry.state, self.resolves_pending(instance_alias))?;
            entry.state.open_count.fetch_add(1, Ordering::AcqRel);
            // #402 HS-2: a held open tells the test it started and waits for its release.
            let hold = entry.state.open_hold.lock().expect("fake open hold").take();
            if let Some((entered, release)) = hold {
                entered.send(()).expect("the test listens for the held open");
                release.recv().expect("the test releases the held open");
            }
            let touch = entry
                .state
                .backends
                .lock()
                .expect("fake backends")
                .as_ref()
                .map(|(touch, _)| touch.clone());
            if touch.is_some_and(|touch| {
                entry
                    .state
                    .failing_touch
                    .lock()
                    .expect("fake failing touch")
                    .contains(&touch)
            }) {
                return Err(DeviceError::fatal("fake touch backend does not open"));
            }
            if let Some(error) = entry
                .state
                .input_open_error
                .lock()
                .expect("input open error")
                .clone()
            {
                return Err(error);
            }
            entry.state.log_session(true);
            Ok(Box::new(FakeBackend {
                state: Arc::clone(&entry.state),
                close_outcome: None,
            }))
        };
        let result: DeviceResult<Box<dyn InputBackend>> = open();
        let observed = self.observed_open(instance_alias);
        result.map(|backend| {
            fake_opened_backend(
                backend,
                actingcommand_contract::BackendOpenEntry::Input,
                observed,
            )
        })
    }

    fn open_capture(
        &self,
        instance_alias: &str,
        _memory: Option<&actingcommand_device::FrameMemoryBudget>,
    ) -> DeviceResult<actingcommand_device::OpenedBackend<Box<dyn CaptureBackend>>> {
        let open = || -> DeviceResult<Box<dyn CaptureBackend>> {
            let entry = self
                .entries
                .get(instance_alias)
                .ok_or_else(|| DeviceError::fatal("fake instance is not registered"))?;
            refuse_pending_open(&entry.state, self.resolves_pending(instance_alias))?;
            entry
                .state
                .capture_open_count
                .fetch_add(1, Ordering::AcqRel);
            if let Some(error) = entry
                .state
                .capture_open_error
                .lock()
                .expect("capture open error")
                .as_ref()
            {
                return Err(error.clone());
            }
            entry.state.log_session(true);
            Ok(Box::new(FakeCapture {
                state: Arc::clone(&entry.state),
                provenance: self.provenance,
                audit_endpoint: self
                    .resolve(instance_alias)
                    .expect("resolved fake capture instance")
                    .audit_endpoint()
                    .to_owned(),
                close_outcome: None,
            }))
        };
        let result: DeviceResult<Box<dyn CaptureBackend>> = open();
        let observed = self.observed_open(instance_alias);
        result.map(|backend| {
            fake_opened_backend(
                backend,
                actingcommand_contract::BackendOpenEntry::Capture,
                observed,
            )
        })
    }

    fn observe_monitor(
        &self,
        instance_alias: &str,
        expected_page: &str,
        _frame: &Frame,
    ) -> actingcommand_execution_kernel::ExecutionKernelResult<MonitorObservation> {
        let entry = self
            .entries
            .get(instance_alias)
            .expect("resolved fake monitor instance");
        entry
            .state
            .monitor_observation_count
            .fetch_add(1, Ordering::AcqRel);
        let observation = match entry.state.monitor_mode.load(Ordering::Acquire) {
            0 => MonitorObservation::new(
                MonitorDiagnosis::Healthy,
                expected_page,
                Some(expected_page.to_string()),
            ),
            1 => MonitorObservation::new(MonitorDiagnosis::Standby, expected_page, None),
            2 => MonitorObservation::new(
                MonitorDiagnosis::UnexpectedPage,
                expected_page,
                Some("unexpected".to_string()),
            ),
            3 => MonitorObservation::new(
                MonitorDiagnosis::CaptureStaleSuspected,
                expected_page,
                None,
            ),
            _ => MonitorObservation::new(
                MonitorDiagnosis::Healthy,
                "wrong-policy-page",
                Some("wrong-policy-page".to_string()),
            ),
        }
        .expect("fake monitor observation must be valid");
        Ok(observation)
    }

    // Workflow #398 RD-2: a provider with handsets opens a watch that reports nothing by itself.
    fn open_device_link_watch(
        &self,
    ) -> DeviceResult<Option<Box<dyn actingcommand_execution_kernel::DeviceLinkWatch>>> {
        let Some(watches) = &self.link_watches else {
            return Ok(None);
        };
        watches.wait_while_held();
        if watches.fail_opens.load(Ordering::Acquire) {
            return Err(DeviceError::fatal("fake link watch does not start"));
        }
        if watches.no_watch.load(Ordering::Acquire) {
            return Ok(None);
        }
        let number = watches.opened.fetch_add(1, Ordering::AcqRel) + 1;
        watches.push(FakeWatchStep::Opened(number));
        Ok(Some(Box::new(FakeLinkWatch {
            watches: Arc::clone(watches),
            stopped: Arc::new((std::sync::Mutex::new(false), std::sync::Condvar::new())),
            number,
        })))
    }

    // Workflow #398 RD-5b: a bound handset answers from its scripted state (or a healthy one);
    // every other instance gets no command.
    fn with_handset_state(
        &self,
        instance_alias: &str,
        work: &mut dyn FnMut(&mut dyn actingcommand_device::DeviceStateShell, &str),
    ) -> DeviceResult<bool> {
        if let Some(handset) = self.handsets.get(instance_alias) {
            handset.consulted.fetch_add(1, Ordering::AcqRel);
        }
        let bound = self.resolve(instance_alias).is_some_and(|resolved| {
            resolved
                .adb_endpoint()
                .and_then(actingcommand_execution_kernel::ResolvedInstanceEndpoint::bound)
                .and_then(actingcommand_execution_kernel::ResolvedAdbEndpoint::handset)
                .and_then(actingcommand_execution_kernel::HandsetEndpoint::binding)
                .is_some()
        });
        if !bound {
            return Ok(false);
        }
        let healthy = FakeHandset::default();
        let handset = self
            .handsets
            .get(instance_alias)
            .map_or(&healthy, |handset| handset.as_ref());
        // Workflow #437 AG-1: the instance's own assigned application (`neutral.application` unless
        // a test names another), as the provider's registration gives it.
        let application = self.entries.get(instance_alias).map_or_else(
            || "neutral.application".to_owned(),
            |entry| entry.state.assigned_application(),
        );
        work(
            &mut FakeHandsetShell {
                handset,
                alias: instance_alias,
            },
            &application,
        );
        Ok(true)
    }

    fn reconnect_handset(&self, instance_alias: &str) -> DeviceResult<()> {
        let Some(watches) = &self.link_watches else {
            return Err(DeviceError::fatal("the fake provider has no handset"));
        };
        watches
            .reconnects
            .lock()
            .expect("fake reconnects")
            .push(instance_alias.to_owned());
        Ok(())
    }

    // Workflow #387 D1c-G: adbd answers every probe unless the instance's `adb_probe_error` is
    // set. FG-LOST: nor while its guest is lost (`adb_lost_until_emulator_stop`).
    fn probe_adb_baseline(&self, instance_alias: &str) -> DeviceResult<()> {
        let error = self.entries.get(instance_alias).and_then(|entry| {
            entry.state.adb_probe_count.fetch_add(1, Ordering::AcqRel);
            let lost = entry
                .state
                .adb_lost_until_emulator_stop
                .lock()
                .expect("lost adb transport")
                .clone();
            lost.or_else(|| {
                entry
                    .state
                    .adb_probe_error
                    .lock()
                    .expect("adb probe error")
                    .clone()
            })
        });
        error.map_or(Ok(()), Err)
    }

    // Slice #316-B3: the fake device reports its assigned application in the foreground unless a
    // test scripts another. Each query is counted first (`foreground_reads`).
    // Workflow #369 review C-2: an emulator-controlled fake held "not booted" after its Start
    // reports no foreground activity. Workflow #387 D1c-G: a set `foreground_error_once` is the
    // next query's answer. FG-LOST: a lost guest's error is every query's answer until the
    // instance's next emulator Stop (`adb_lost_until_emulator_stop`).
    fn observe_foreground_application(
        &self,
        instance_alias: &str,
    ) -> DeviceResult<crate::ForegroundApplicationObservation> {
        if let Some(entry) = self.entries.get(instance_alias) {
            entry.state.foreground_reads.fetch_add(1, Ordering::AcqRel);
        }
        if let Some(error) = self.entries.get(instance_alias).and_then(|entry| {
            entry
                .state
                .foreground_error_once
                .lock()
                .expect("one-shot foreground error")
                .take()
        }) {
            return Err(error);
        }
        if let Some(error) = self.entries.get(instance_alias).and_then(|entry| {
            entry
                .state
                .adb_lost_until_emulator_stop
                .lock()
                .expect("lost adb transport")
                .clone()
        }) {
            return Err(error);
        }
        if let Some(entry) = self
            .entries
            .get(instance_alias)
            .filter(|entry| entry.state.emulator_control.load(Ordering::Acquire))
        {
            entry
                .state
                .emulator
                .note(emulator_controller::EmulatorCall::ObserveForeground);
        }
        // Workflow #437 MAPP-2a: the instance's own assigned application (`neutral.application`
        // unless a test names another).
        let assigned = self.entries.get(instance_alias).map_or_else(
            || "neutral.application".to_owned(),
            |entry| entry.state.assigned_application(),
        );
        let foreground = self.resumed_application(instance_alias, &assigned);
        // Workflow #515 T3: the fake reaches no Android handset, so neither side carries a user.
        Ok(crate::ForegroundApplicationObservation {
            foreground,
            foreground_user: None,
            assigned,
            assigned_user: None,
        })
    }

    // 0.12.196: each read of an iOS handset's orientation is counted (`ios_orientation_reads`) and
    // answers what a test set (`ios_orientation`); unset, the fake reaches no iOS handset, so it
    // fails, as a provider without one fails it.
    fn observe_ios_orientation(
        &self,
        instance_alias: &str,
        _width: u32,
        _height: u32,
        _usb_only: bool,
    ) -> DeviceResult<actingcommand_device::IosFrameOrientation> {
        let scripted = self.entries.get(instance_alias).and_then(|entry| {
            entry
                .state
                .ios_orientation_reads
                .fetch_add(1, Ordering::AcqRel);
            *entry
                .state
                .ios_orientation
                .lock()
                .expect("fake iOS orientation")
        });
        scripted.ok_or_else(|| DeviceError::transient("the fake provider reaches no iOS handset"))
    }

    // 0.12.196: what is in front of an iOS handset for a frame, as a test set it (`ios_front`);
    // unset, it fails as the orientation does.
    fn observe_ios_front(
        &self,
        instance_alias: &str,
        _width: u32,
        _height: u32,
    ) -> DeviceResult<actingcommand_device::IosFront> {
        let scripted = self
            .entries
            .get(instance_alias)
            .and_then(|entry| *entry.state.ios_front.lock().expect("fake iOS front"));
        scripted.ok_or_else(|| DeviceError::transient("the fake provider reaches no iOS handset"))
    }

    // Workflow #437 LADDER-FRONT: the foreground query's answer, counted and failed as it is, as an
    // iOS handset gives it: its own application in front; another one scripted there, its own
    // suspended; none, no answer.
    fn observe_ios_application_front(
        &self,
        instance_alias: &str,
    ) -> DeviceResult<actingcommand_device::IosFront> {
        use actingcommand_device::{
            IosFront, IosFrontMismatch, IosFrontProblem, IosFrontUnknown, IosOrientation,
        };
        let observed = self.observe_foreground_application(instance_alias)?;
        Ok(if observed.assigned_in_front() {
            IosFront::InFront(IosOrientation::LandscapeRight)
        } else if observed.foreground.is_some() {
            IosFront::NotInFront(IosFrontMismatch::IosSuspended)
        } else {
            IosFront::Unknown(IosFrontUnknown::of(IosFrontProblem::IosStateUnheard))
        })
    }

    // Workflow #515 FOCUS-READ: the scripted window focus (`window_focus`), every query's answer
    // while it is set. Workflow #515 NAMED-TAP: each query is counted (`window_focus_reads`).
    // Workflow #515 FREE-TOUCH: unset, the window of the application the foreground query reports
    // resumed (`resumed_application`, user 0) holds the focus of the default display, and no window
    // does when none is resumed.
    fn observe_window_focus(
        &self,
        instance_alias: &str,
    ) -> DeviceResult<Vec<actingcommand_contract::DisplayFocusView>> {
        if let Some(entry) = self.entries.get(instance_alias) {
            entry
                .state
                .window_focus_reads
                .fetch_add(1, Ordering::AcqRel);
        }
        let scripted = self.entries.get(instance_alias).and_then(|entry| {
            entry
                .state
                .window_focus
                .lock()
                .expect("scripted window focus")
                .clone()
        });
        if let Some(answer) = scripted {
            return answer;
        }
        let assigned = self.entries.get(instance_alias).map_or_else(
            || "neutral.application".to_owned(),
            |entry| entry.state.assigned_application(),
        );
        let resumed = self.resumed_application(instance_alias, &assigned);
        let (focus, user) = match resumed {
            Some(_) => (
                actingcommand_contract::WindowFocusKind::Application,
                Some(0),
            ),
            None => (actingcommand_contract::WindowFocusKind::NoFocus, None),
        };
        Ok(vec![actingcommand_contract::DisplayFocusView {
            display_id: actingcommand_device::adb::ANDROID_DEFAULT_DISPLAY,
            focus,
            package: resumed,
            window: None,
            user,
        }])
    }

    // Since 0.12.194: as a test set them (`FakeState::external_runner_device`).
    fn external_runner_device(
        &self,
        instance_alias: &str,
    ) -> Option<actingcommand_execution_kernel::ExternalRunnerDevice> {
        self.entries
            .get(instance_alias)?
            .state
            .external_runner_device
            .lock()
            .expect("fake external runner device")
            .clone()
    }

    // Workflow #437 MAPP-2a: the instance's assigned application, from memory.
    fn assigned_application_id(&self, instance_alias: &str) -> Option<String> {
        self.entries
            .get(instance_alias)
            .map(|entry| entry.state.assigned_application())
    }

    /// Workflow #369 review C-2: Stop and Start of a fake bound with `bind_fake_emulator`; any
    /// other instance keeps the provider's typed refusal. Workflow #381 B: the result comes from
    /// the scripted controller (HOST-I1) unless `fail_emulator_start` fails the Start.
    fn control_instance(
        &self,
        instance_alias: &str,
        action: actingcommand_contract::EmulatorInstanceAction,
    ) -> actingcommand_device::EmulatorControlResult<actingcommand_device::EmulatorControlOutcome>
    {
        let Some(entry) = self
            .entries
            .get(instance_alias)
            .filter(|entry| entry.state.emulator_control.load(Ordering::Acquire))
        else {
            return Err(
                actingcommand_device::EmulatorControlFailure::without_output(
                    DeviceError::fatal("emulator control unsupported by this provider")
                        .with_diagnostic(
                            DeviceErrorCategory::Protocol,
                            actingcommand_execution_kernel::ExecutionKernelLocation::EmulatorControlSupport.location(),
                        ),
                    0,
                ),
            );
        };
        entry
            .state
            .emulator_actions
            .lock()
            .expect("fake emulator actions lock")
            .push(action);
        let running = action != actingcommand_contract::EmulatorInstanceAction::Stop;
        if running {
            entry
                .state
                .emulator_start_entered
                .store(true, Ordering::Release);
            while entry.state.block_emulator_start.load(Ordering::Acquire) {
                thread::sleep(Duration::from_millis(5));
            }
            if entry.state.fail_emulator_start.load(Ordering::Acquire) {
                entry
                    .state
                    .emulator
                    .note(emulator_controller::EmulatorCall::Control(action));
                return Err(
                    actingcommand_device::EmulatorControlFailure::without_output(
                        DeviceError::fatal("fixture emulator readiness wait timed out")
                            .with_diagnostic(
                                DeviceErrorCategory::ChildExit,
                                actingcommand_device::codes::DeviceStage::MumuManagerWaitTimeout.location(),
                            ),
                        0,
                    ),
                );
            }
        } else if entry.state.block_emulator_stop.load(Ordering::Acquire) {
            let held = entry
                .state
                .emulator_stop_held
                .lock()
                .expect("fake emulator stop held lock")
                .take();
            if let Some(held) = held {
                held.send(()).expect("the test listens for the held Stop");
            }
            while entry.state.block_emulator_stop.load(Ordering::Acquire) {
                thread::sleep(Duration::from_millis(5));
            }
        }
        let number = entry.state.emulator.placed().0;
        let outcome = entry.state.emulator.control(number, action)?;
        entry.state.android_down.store(
            !outcome.running || entry.state.hold_android_boot.load(Ordering::Acquire),
            Ordering::Release,
        );
        // FG-LOST: a Stop that returned ends the lost guest; the Start brings a new one.
        if action == actingcommand_contract::EmulatorInstanceAction::Stop {
            *entry
                .state
                .adb_lost_until_emulator_stop
                .lock()
                .expect("lost adb transport") = None;
        }
        Ok(outcome)
    }

    /// Workflow #381 B (review M3): the state read of a fake bound with `bind_fake_emulator`
    /// comes from the scripted controller; any other instance keeps the typed refusal.
    /// Workflow #511 HOSTDESK-HELD: counted as under way while it runs, where the provider has a
    /// placement script (`FakeHostPlacements::reads_in_flight`).
    fn read_instance_state(&self, instance_alias: &str) -> DeviceResult<crate::InstanceState> {
        self.count_state_read(true);
        let read = self
            .entries
            .get(instance_alias)
            .filter(|entry| entry.state.emulator_control.load(Ordering::Acquire))
            .ok_or_else(|| {
                DeviceError::fatal("emulator state read unsupported by this provider")
                    .with_diagnostic(
                        DeviceErrorCategory::Protocol,
                        actingcommand_execution_kernel::ExecutionKernelLocation::EmulatorControlSupport.location(),
                    )
            })
            .and_then(|entry| {
                let hold = entry
                    .state
                    .state_read_hold
                    .lock()
                    .expect("fake state read hold")
                    .take();
                if let Some((entered, release)) = hold {
                    entered.send(()).expect("the test listens for the held read");
                    release.recv().expect("the test releases the held read");
                }
                entry.state.emulator.read_state()
            });
        self.count_state_read(false);
        read
    }

    /// Since 0.12.200: the name the test scripted under the instance's number; for a fake the
    /// controller does not place, the name its registration's binding has. Since 0.12.205 in a whole
    /// answer, a stopped emulator's unless the test scripted another.
    fn read_instance_identity(&self, instance_alias: &str) -> DeviceResult<crate::InstanceState> {
        let Some(entry) = self.entries.get(instance_alias) else {
            return Err(DeviceError::fatal("fake instance is not registered"));
        };
        if entry.state.emulator_control.load(Ordering::Acquire) {
            return entry.state.emulator.read_identity();
        }
        let instance_name = self
            .resolve_registered(instance_alias)
            .and_then(|resolved| {
                resolved
                    .adb_endpoint()?
                    .discovered_binding()
                    .map(|binding| binding.instance_name().to_owned())
            });
        Ok(crate::InstanceState {
            instance_name,
            ..emulator_controller::stopped_state()
        })
    }

    /// Since 0.12.205: adbd answers at the port a status reports as it answers the baseline's probe,
    /// bound or not; the port is noted.
    fn probe_reported_adb_until(
        &self,
        instance_alias: &str,
        adb_port: u16,
        _deadline: std::time::Instant,
        _stopped: &dyn Fn() -> bool,
    ) -> DeviceResult<()> {
        if let Some(entry) = self.entries.get(instance_alias) {
            entry.state.emulator.note_reported_probe(adb_port);
        }
        self.probe_adb_baseline(instance_alias)
    }

    /// Workflow #383 AO-4q: the scripted discovery answer, else the typed refusal of a provider
    /// without a discovery surface.
    fn discover_instances(
        &self,
    ) -> Result<ProviderInstanceDiscovery, Box<InstanceDiscoveryFailure>> {
        self.discovery.clone().ok_or_else(|| {
            Box::new(InstanceDiscoveryFailure {
                code: actingcommand_contract::codes::SharedCode::InstanceDiscoveryUnavailable
                    .as_str(),
                error: DeviceError::fatal("instance discovery unsupported by this provider")
                    .with_diagnostic(
                        DeviceErrorCategory::Protocol,
                        actingcommand_contract::codes::ContractLocation::InstanceDiscoveryUnsupported,
                    ),
            })
        })
    }

    /// Workflow #511 HOSTDESK-1: the scripted placement, each read counted; `None` without one.
    /// HOSTDESK-2: the script's next entry, its last one kept for every later read.
    fn read_emulator_host(&self) -> Option<actingcommand_contract::EmulatorHostPlacement> {
        let (script, reads) = self.emulator_host.as_ref()?;
        reads.fetch_add(1, Ordering::AcqRel);
        let mut script = script.lock().expect("the emulator host script");
        if script.len() > 1 {
            script.pop_front()
        } else {
            script.front().cloned()
        }
    }

    /// Workflow #511 HOSTDESK-3: the script's next placement report, the request recorded;
    /// `None` without a script. HOSTDESK-HELD: `in_place` once the reports are used up, and the
    /// status reads under way at the placement recorded.
    fn place_emulator_host(
        &self,
        request: &actingcommand_device::HostPlacementRequest,
    ) -> Option<actingcommand_device::HostPlacementReport> {
        let script = self.host_placements.as_ref()?;
        let mut script = script.lock().expect("the placement script");
        script.requests.push(request.clone());
        let in_flight = script.reads_in_flight;
        script.in_flight_at_placement.push(in_flight);
        Some(
            script
                .reports
                .pop_front()
                .unwrap_or(actingcommand_device::HostPlacementReport::InPlace),
        )
    }

    /// Workflow #511 HOSTDESK-4 fix round 2: the rule of the withdrawal on the provider's next
    /// read of where the host program runs (`FakeHostPlacements`); `None` without a placement
    /// script or a read script.
    fn withdraw_emulator_host(&self) -> Option<actingcommand_device::HostWithdrawal> {
        let script = self.host_placements.as_ref()?;
        let placement = self.read_emulator_host()?;
        let mut script = script.lock().expect("the placement script");
        let Some(desktop) = actingcommand_device::withdrawal_desktop(&placement) else {
            return Some(actingcommand_device::HostWithdrawal::Untouched);
        };
        let answer = script.withdrawals.pop_front().unwrap_or_else(|| {
            actingcommand_device::HostWithdrawal::Ended {
                process_id: FAKE_HOST_PROGRAM,
                desktop: desktop.to_owned(),
                left: 0,
            }
        });
        if answer != actingcommand_device::HostWithdrawal::Untouched {
            script.withdrawn.push(answer.clone());
        }
        Some(answer)
    }

    /// #503 EMU-UNSTOP: the device crate's MuMu read of the instance's processes over the fake's
    /// process table (`FakeState::instance_processes`), each read counted; `None` without one.
    fn read_instance_processes(
        &self,
        instance_alias: &str,
        stop_sent_unix_ms: Option<u64>,
    ) -> Option<actingcommand_device::InstanceProcessRead> {
        let table = self
            .entries
            .get(instance_alias)?
            .state
            .instance_processes
            .lock()
            .expect("the fake process table slot")
            .clone()?;
        table.reads.fetch_add(1, Ordering::AcqRel);
        actingcommand_device::read_mumu_instance_processes(
            &*table,
            &table.manager,
            table.instance_index,
            stop_sent_unix_ms,
        )
    }

    /// #503 EMU-UNSTOP: the device crate's MuMu end of the instance's own emulator process over
    /// the fake's process table; an end that ended it stops the scripted emulator when the table
    /// says so (its next status read answers stopped). `None` without a table.
    fn end_instance_process(
        &self,
        instance_alias: &str,
        stop_sent_unix_ms: u64,
    ) -> Option<actingcommand_device::InstanceProcessEnd> {
        let entry = self.entries.get(instance_alias)?;
        let table = entry
            .state
            .instance_processes
            .lock()
            .expect("the fake process table slot")
            .clone()?;
        let end = actingcommand_device::end_mumu_instance_process(
            &*table,
            &*table,
            &table.manager,
            table.instance_index,
            stop_sent_unix_ms,
        )?;
        if table.end_stops_emulator
            && matches!(end, actingcommand_device::InstanceProcessEnd::Ended { .. })
        {
            entry
                .state
                .emulator
                .script_read(emulator_controller::stopped_state());
        }
        Some(end)
    }

    /// Workflow #369 review C-2: `Some(port)` binds the fake's discovered endpoint again,
    /// `None` returns it to pending.
    fn rebind_discovered_endpoint(
        &self,
        instance_alias: &str,
        adb_port: Option<u16>,
    ) -> DeviceResult<()> {
        let entry = self
            .entries
            .get(instance_alias)
            .filter(|entry| entry.state.emulator_control.load(Ordering::Acquire))
            .ok_or_else(|| {
                DeviceError::fatal("emulator control unsupported by this provider").with_diagnostic(
                    DeviceErrorCategory::Protocol,
                    actingcommand_execution_kernel::ExecutionKernelLocation::EmulatorControlSupport.location(),
                )
            })?;
        entry
            .state
            .emulator_stopped
            .store(adb_port.is_none(), Ordering::Release);
        entry.state.emulator.rebind(adb_port);
        Ok(())
    }

    fn control_application(
        &self,
        _witness: &actingcommand_contract::FencedWrite,
        instance_alias: &str,
        action: ApplicationLifecycleAction,
    ) -> DeviceResult<()> {
        let entry = self
            .entries
            .get(instance_alias)
            .expect("resolved fake application instance");
        let number = entry.state.application_count.fetch_add(1, Ordering::AcqRel) + 1;
        // Workflow #479 IOS-ENTRY: the captures the turned frames after this command count from.
        entry.state.captures_at_application.store(
            entry.state.capture_count.load(Ordering::Acquire),
            Ordering::Release,
        );
        entry
            .state
            .application_actions
            .lock()
            .expect("fake application actions")
            .push(action);
        if let Some(error) = entry
            .state
            .application_error
            .lock()
            .expect("application error")
            .take()
        {
            return Err(error);
        }
        if entry.state.fail_application_on.load(Ordering::Acquire) == number {
            return Err(DeviceError::transient("fixture application command failed"));
        }
        if entry.state.fail_application.load(Ordering::Acquire) {
            Err(DeviceError::fatal("private application failure"))
        } else {
            // #402 HS-5: the paired device's application starts or stops.
            if let Some(paired) = paired_device(&entry.state) {
                paired.application(action);
            }
            Ok(())
        }
    }
}

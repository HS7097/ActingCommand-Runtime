// SPDX-License-Identifier: AGPL-3.0-only

//! The device crate's outcome codes and locations (Workflow #378 A2e). Every entry is listed in
//! the fragment `contracts/outcome-codes/device.json`; the outcome guard (G1) checks both
//! directions. A2e is mechanical: it registers the spellings the crate emits that already follow
//! the naming form and changes no emitted string. A2-P registers the device stages
//! (`DeviceStage`, the former dotted tokens) and the input operations; the device error's other
//! text channels stay strings behind bridge entries (B5 settles the device layer). Codes and
//! locations several owners share are the contract's (`SharedCode`, `ContractLocation`). Every
//! entry is pending.

actingcommand_contract::outcome_codes! {
    /// Why resolving MuMu's external renderer (Nemu) for capture or input failed. A Nemu
    /// resolution context carries one, and the device error's diagnostic text names it.
    pub enum NemuResolutionReason {
        InstallationAbsent => "installation_absent": error / environment_fault,
        InstallationAmbiguous => "installation_ambiguous": error / environment_fault,
        SharedAdbMultipleDllVersions => "shared_adb_multiple_dll_versions": error / environment_fault,
        ConfiguredAdbIdentityUnrecognized => "configured_adb_identity_unrecognized": error / none,
        RootMismatch => "root_mismatch": error / none,
        DllOutsideRoot => "dll_outside_root": error / environment_fault,
        DllVersionMissing => "dll_version_missing": error / environment_fault,
        VersionMismatch => "version_mismatch": error / environment_fault,
        CandidateAbsent => "candidate_absent": error / environment_fault,
        CandidateOutsideRoot => "candidate_outside_root": error / environment_fault,
        RunningExecutableTopologyInvalid => "running_executable_topology_invalid": error / environment_fault,
        RunningVersionMissing => "running_version_missing": error / environment_fault,
        TargetIdentityUnavailable => "target_identity_unavailable": error / environment_fault,
        TargetIdentityInvalid => "target_identity_invalid": error / environment_fault,
        TargetIdentityMismatch => "target_identity_mismatch": error / environment_fault,
        TargetProcessAbsent => "target_process_absent": error / environment_fault,
        TargetProcessAmbiguous => "target_process_ambiguous": error / environment_fault,
        TargetExecutableMissing => "target_executable_missing": error / environment_fault,
        CaptureIdentityUncoordinated => "capture_identity_uncoordinated": error / environment_fault,
        /// `MuMuManager version` is below `MUMU_MANAGER_MINIMUM_VERSION` (a Runtime policy floor).
        ProviderVersionBelowMinimum => "provider_version_below_minimum": error / environment_fault,
        /// `MuMuManager version` did not produce a four-part numeric version.
        ProviderVersionUnparseable => "provider_version_unparseable": error / environment_fault,
        /// The Windows uninstall registry source cannot be read on this platform.
        RegistrySourceUnavailable => "registry_source_unavailable": error / environment_fault,
        /// A `MuMuPlayer*` uninstall entry carries no usable install location or an unsupported value type.
        RegistryEntryInvalid => "registry_entry_invalid": error / environment_fault,
    }
}

// Workflow #398 RD-5a: the device-state checks of a handset (begin).
actingcommand_contract::outcome_codes! {
    /// Workflow #398 RD-5a (model-398 v1.1 §7, §10.1): the read-only device-state checks of a
    /// handset and its screen check (`crate::device_state`). Every entry is pending.
    pub enum DeviceStateCode {
        /// A device-state read failed or answered a shape the parser does not know (value
        /// `device_state_probe`; link `foreign_adb_error` when adb answered).
        DeviceStateUnreadable => "device_state_unreadable": error / environment_fault,
        /// The screen was still not awake after one wake key and the settle time (value
        /// `device_label`).
        DeviceWakeFailed => "device_wake_failed": error / environment_fault,
        /// A keyguard without a credential still showed after one dismissal and the settle time
        /// (value `device_label`).
        DeviceKeyguardDismissFailed => "device_keyguard_dismiss_failed": error / environment_fault,
        /// A keyguard waits for a person: it asks for a credential, or the policy is `wait` (value
        /// `device_label`). Workflow #469 D4a (since 0.12.62): of the ladder class
        /// `planned_stop`, as the host's three other holds of a handset's start gate are.
        DeviceLocked => "device_locked": warning / planned_stop,
        /// Workflow #515 NO-WAKE: the screen was not awake and `device_state.screen_asleep` is
        /// `wait`: nothing is sent and a person wakes the handset (value `device_label`). Of the
        /// ladder class `planned_stop`, as `device_locked`.
        DeviceAsleep => "device_asleep": warning / planned_stop,
    }
}
// Workflow #398 RD-5a (end).

actingcommand_contract::outcome_codes! {
    /// #402 RD-3: the scrcpy stream capture backend's results, and the stream freshness result
    /// of the capture interface (#398 RD-3i). Until B5 types the device layer, a device error
    /// carries the spelling as its message, as the frame memory codes do.
    pub enum StreamCaptureCode {
        /// The scrcpy server the executable carries does not match its pinned SHA-256 (or the
        /// build embedded none). Only that instance's scrcpy capture backend is unavailable;
        /// the Runtime goes on (coordinator ruling 10-13, board #403 direction).
        ScrcpyServerDigestMismatch => "scrcpy_server_digest_mismatch": error / none,
        /// Pushing, forwarding or starting the scrcpy server, or its first frame, failed. Only
        /// that instance's run fails and the ladder handles it; the Runtime goes on
        /// (coordinator ruling 10-13, the instance-level rule of board #403).
        ScrcpyServerStartFailed => "scrcpy_server_start_failed": error / environment_fault,
        /// The stream stopped: the server exited, the socket closed, a packet was malformed or
        /// decoding failed. Only that instance's run fails and the ladder handles it; the
        /// Runtime goes on (coordinator ruling 10-13, the instance-level rule of board #403).
        ScrcpyStreamEnded => "scrcpy_stream_ended": error / environment_fault,
        /// The encoder produced another video size than the unscaled crop requested, so a frame
        /// would be scaled; it is refused instead. Only that instance's run fails and the ladder
        /// handles it; the Runtime goes on (coordinator ruling 10-13 09:2x: every scrcpy code is
        /// instance-level).
        ScrcpyVideoSizeMismatch => "scrcpy_video_size_mismatch": error / environment_fault,
        /// No frame encoded after the capture floor arrived within the configured wait. In an
        /// outcome: an input whose frame is no longer the screen, an ACIPB touch's or (since
        /// 0.12.196) an iOS handset's, whose interface is of the other shape than the frame.
        CaptureFrameStale => "capture_frame_stale": error / environment_fault,
    }
}

// Workflow #479 F-3a: an iOS handset's frame through `acib` (begin).
actingcommand_contract::outcome_vocabulary! {
    /// Workflow #479 F-3a (vocabulary `ios_capture_problem`; `contracts/device-binding.md`, "An
    /// iOS handset"): why an iOS handset's capture through `acib screenshot` took no frame, the one
    /// cause beside `capture_ios_failed`. A word of `acib`'s maps to the cause its step names;
    /// the Runtime's own words say what it saw of the child.
    pub enum IosCaptureProblem: "ios_capture_problem" {
        /// No phone usbmuxd lists has the handset's key (`device_key_unknown`,
        /// `device_not_listed`): it is not plugged in, or not seen.
        IosDeviceNotListed => "ios_device_not_listed",
        /// Apple's device service (usbmuxd) gave no usable answer: no connection, or its device
        /// list or the phone's pairing record unreadable (`usbmuxd_unreachable`,
        /// `usbmuxd_list_failed`, `pair_record_unreadable`).
        IosDeviceServiceUnreachable => "ios_device_service_unreachable",
        /// This host holds no pairing record of the phone (`not_paired`).
        IosNotPaired => "ios_not_paired",
        /// The lockdown session, the service that starts the tunnel, the tunnel or its remote
        /// service discovery failed (`lockdown_unreachable`, `lockdown_read_failed`,
        /// `lockdown_value_unexpected`, `session_refused`, `service_refused`, `tunnel_failed`,
        /// `rsd_unreachable`, `rsd_handshake_failed`).
        IosTunnelFailed => "ios_tunnel_failed",
        /// The screen capture service or its picture request failed (`service_not_listed`,
        /// `service_unreachable`, `service_handshake_failed`, `channel_refused`,
        /// `screenshot_failed`). Fix round 1: `service_unreachable` is, by `apps/acib/README.md`,
        /// a word of the screenshot's own service, so it is this cause's.
        IosScreenCaptureFailed => "ios_screen_capture_failed",
        /// `acib`'s own deadline passed (`deadline_passed`, with the stage it was waiting in).
        AcibDeadlinePassed => "acib_deadline_passed",
        /// The Runtime's wait passed before `acib` ended with its answer; the Runtime ended it and
        /// its end is confirmed.
        AcibNoAnswerInTime => "acib_no_answer_in_time",
        /// The answer was cut short: `acib` ended without its whole answer (ended by another
        /// party), or fewer bytes followed its line than it announced.
        AcibAnswerIncomplete => "acib_answer_incomplete",
        /// The answer line is not one of `acib screenshot`'s answers: no JSON of its shape, no
        /// picture announced on the standard output, a word of none of its answers, or an output
        /// that could not be read.
        AcibAnswerUnreadable => "acib_answer_unreadable",
        /// Fix round 1: the Runtime could not read the child's standard error to its end (a read
        /// of its pipe failed). Not its answer's fault: the answer is not taken and the child is
        /// ended.
        AcibErrorsUnreadable => "acib_errors_unreadable",
        /// The answer is over the Runtime's caps: a line of more than 4 KiB, a picture announced
        /// or sent over 64 MiB, or more bytes than its line announced; the child ended.
        AcibAnswerTooLong => "acib_answer_too_long",
        /// The Runtime could not read whether `acib` had ended, so it ended it, and its end is
        /// confirmed: what it answered is not known.
        AcibStateUnreadable => "acib_state_unreadable",
        /// The Runtime asked `acib` to end and could not confirm its end: it may still run, and
        /// the instance's resources are unconfirmed (the instance is fenced).
        AcibNotEnded => "acib_not_ended",
        /// `acib` refused the call itself before it asked the phone: its command line, the salt of
        /// the key or its own asynchronous runtime (`command_line_invalid`, `key_salt_unusable`,
        /// `async_runtime_failed`).
        AcibCallRefused => "acib_call_refused",
        /// The picture cannot be decoded, or is of a form the conversion to 8-bit sRGB does not
        /// cover (not RGB of 8 or 16 bits per sample), or `acib` could not read its header
        /// (`picture_header_truncated`, `picture_header_unknown`).
        IosPictureUnreadable => "ios_picture_unreadable",
        /// The picture names no colour space this build converts: neither a `cICP` chunk nor an
        /// `sRGB` chunk, or a `cICP` chunk of other numbers than primaries 1 or 12, transfer 13,
        /// matrix 0 and full range.
        IosPictureColorSpaceUnsupported => "ios_picture_color_space_unsupported",
        /// No `acib` where the Runtime runs it from: no `tools\acib.exe` under the install root,
        /// or the Runtime runs from no install root.
        AcibMissing => "acib_missing",
        /// The file is there but the system could not start it.
        AcibNotStarted => "acib_not_started",
        /// Fix round 1: the child started but the system did not start the Runtime's readers of
        /// its output and errors: the child is ended and nothing of it is read.
        AcibReadersNotStarted => "acib_readers_not_started",
    }
}

actingcommand_contract::outcome_vocabulary! {
    /// Workflow #479 F-3a (vocabulary `acib_problem`): `acib`'s own word for a refused or failed
    /// `screenshot`, kept beside the cause it maps to (`apps/acib/README.md`, "The commands"). A
    /// word of none of these is an answer the Runtime does not read (`acib_answer_unreadable`).
    pub enum AcibProblem: "acib_problem" {
        CommandLineInvalid => "command_line_invalid",
        AsyncRuntimeFailed => "async_runtime_failed",
        DeadlinePassed => "deadline_passed",
        KeySaltUnusable => "key_salt_unusable",
        DeviceKeyUnknown => "device_key_unknown",
        UsbmuxdUnreachable => "usbmuxd_unreachable",
        UsbmuxdListFailed => "usbmuxd_list_failed",
        DeviceNotListed => "device_not_listed",
        LockdownUnreachable => "lockdown_unreachable",
        LockdownReadFailed => "lockdown_read_failed",
        LockdownValueUnexpected => "lockdown_value_unexpected",
        PairRecordUnreadable => "pair_record_unreadable",
        NotPaired => "not_paired",
        SessionRefused => "session_refused",
        ServiceRefused => "service_refused",
        ServiceUnreachable => "service_unreachable",
        TunnelFailed => "tunnel_failed",
        RsdUnreachable => "rsd_unreachable",
        RsdHandshakeFailed => "rsd_handshake_failed",
        ServiceNotListed => "service_not_listed",
        ServiceHandshakeFailed => "service_handshake_failed",
        ChannelRefused => "channel_refused",
        ScreenshotFailed => "screenshot_failed",
        PictureHeaderTruncated => "picture_header_truncated",
        PictureHeaderUnknown => "picture_header_unknown",
    }
}

actingcommand_contract::outcome_vocabulary! {
    /// Workflow #479 F-3a (vocabulary `acib_stage`): the step `acib screenshot` was waiting in
    /// when its own deadline passed, its `stage` beside `deadline_passed`.
    pub enum AcibStage: "acib_stage" {
        Session => "session",
        Tunnel => "tunnel",
        ServiceHandshake => "service_handshake",
        ServerFirstMessage => "server_first_message",
        PictureRequest => "picture_request",
    }
}
// Workflow #479 F-3a (end).

// Workflow #479 IOS-APP: an iOS handset's application commands through `acib` (begin).
actingcommand_contract::outcome_vocabulary! {
    /// Workflow #479 IOS-APP (vocabulary `ios_application_problem`; `contracts/device-binding.md`,
    /// "An iOS handset", "The application commands"): why an iOS handset's application command
    /// through `acib launch` or `acib stop` failed (Workflow #479 IOS-APPSVC-RT, 0.12.131: both
    /// `--via appservice`, a stop `--signal kill`), the one cause beside `application_ios_failed`.
    /// A word of `acib`'s of the device, the tunnel or a service inside it maps to the cause its
    /// step names (the word kept beside it in `acib_problem`); a word of the application's own
    /// steps is a cause of its own; the Runtime's own words say what it saw of the child, as a
    /// capture's do.
    pub enum IosApplicationProblem: "ios_application_problem" {
        /// No phone usbmuxd lists has the handset's key (`device_key_unknown`,
        /// `device_not_listed`).
        IosDeviceNotListed => "ios_device_not_listed",
        /// Apple's device service (usbmuxd) gave no usable answer (`usbmuxd_unreachable`,
        /// `usbmuxd_list_failed`, `pair_record_unreadable`).
        IosDeviceServiceUnreachable => "ios_device_service_unreachable",
        /// This host holds no pairing record of the phone (`not_paired`).
        IosNotPaired => "ios_not_paired",
        /// A lockdown session, a service it starts, the tunnel or its remote service discovery
        /// failed (`lockdown_unreachable`, `lockdown_read_failed`, `lockdown_value_unexpected`,
        /// `session_refused`, `service_refused`, `tunnel_failed`, `rsd_unreachable`,
        /// `rsd_handshake_failed`).
        IosTunnelFailed => "ios_tunnel_failed",
        /// The instruments server, whose list a stop looks at, is not listed, could not be reached
        /// or its first message failed (`service_not_listed`, `service_unreachable`,
        /// `service_handshake_failed` of a stop).
        IosInstrumentsServerFailed => "ios_instruments_server_failed",
        /// Workflow #479 IOS-APPSVC-RT: the application service, which a launch asks, is not
        /// listed, could not be reached or its handshake failed (`service_not_listed`,
        /// `service_unreachable`, `service_handshake_failed` of a launch).
        IosApplicationServiceFailed => "ios_application_service_failed",
        /// The installation proxy's lookup of the bundle failed (`application_lookup_failed`).
        IosApplicationLookupFailed => "ios_application_lookup_failed",
        /// A launch of a bundle the installation proxy's lookup does not hold (`not_installed`).
        IosApplicationNotInstalled => "ios_application_not_installed",
        /// A stop found the bundle's record without a path (`bundle_path_unreadable`).
        IosBundlePathUnreadable => "ios_bundle_path_unreadable",
        /// A stop's look at the running processes failed (`process_list_failed`).
        IosProcessListFailed => "ios_process_list_failed",
        /// A stop's look located no process: whether the application runs is not told
        /// (`process_paths_unreadable`).
        IosProcessPathsUnreadable => "ios_process_paths_unreadable",
        /// A stop's first look did not tell which entry is the application itself, and nothing
        /// was sent (`application_entry_ambiguous`).
        IosApplicationEntryAmbiguous => "ios_application_entry_ambiguous",
        /// The application service's launch failed; it may still have started it
        /// (`launch_failed`).
        IosApplicationLaunchFailed => "ios_application_launch_failed",
        /// After a stop the application still runs: `acib`'s `still_running`, or a stop whose
        /// answer says it runs.
        IosApplicationStillRunning => "ios_application_still_running",
        /// `acib`'s own deadline passed (`deadline_passed`, with the stage it was waiting in).
        AcibDeadlinePassed => "acib_deadline_passed",
        /// `acib` refused the call itself (`command_line_invalid`, `key_salt_unusable`,
        /// `async_runtime_failed`).
        AcibCallRefused => "acib_call_refused",
        /// The Runtime's wait passed before `acib` ended with its answer; it was ended.
        AcibNoAnswerInTime => "acib_no_answer_in_time",
        /// `acib` ended without its whole answer.
        AcibAnswerIncomplete => "acib_answer_incomplete",
        /// The output is not one of the command's answers.
        AcibAnswerUnreadable => "acib_answer_unreadable",
        /// The child's standard error could not be read to its end.
        AcibErrorsUnreadable => "acib_errors_unreadable",
        /// The answer is over the Runtime's cap of one line.
        AcibAnswerTooLong => "acib_answer_too_long",
        /// Whether `acib` ended could not be read; it was ended.
        AcibStateUnreadable => "acib_state_unreadable",
        /// `acib` was asked to end and its end could not be confirmed (the instance is fenced).
        AcibNotEnded => "acib_not_ended",
        /// No `acib` where the Runtime runs it from.
        AcibMissing => "acib_missing",
        /// The file is there but the system could not start it.
        AcibNotStarted => "acib_not_started",
        /// The system did not start the Runtime's readers of the child's output and errors.
        AcibReadersNotStarted => "acib_readers_not_started",
    }
}

actingcommand_contract::outcome_vocabulary! {
    /// Workflow #479 IOS-APP (vocabulary `acib_application_stage`): the step `acib launch` or
    /// `acib stop` was waiting in when its own deadline passed, its `stage` beside
    /// `deadline_passed` (`apps/acib/README.md`, "Where a command waits").
    pub enum AcibApplicationStage: "acib_application_stage" {
        Usbmuxd => "usbmuxd",
        ApplicationLookup => "application_lookup",
        ProxyTunnel => "proxy_tunnel",
        DiscoveryHandshake => "discovery_handshake",
        ServiceConnection => "service_connection",
        ServerFirstMessage => "server_first_message",
        ProcessList => "process_list",
        LaunchRequest => "launch_request",
        KillRequests => "kill_requests",
        KillReplies => "kill_replies",
        LookConnection => "look_connection",
        LooksAfterKills => "looks_after_kills",
    }
}
// Workflow #479 IOS-APP (end).

// Workflow #479 IOS-RUN: an iOS handset's input and its foreground check through `acib` (begin).
actingcommand_contract::outcome_vocabulary! {
    /// Workflow #479 IOS-RUN (vocabulary `ios_input_problem`; `contracts/device-binding.md`, "An
    /// iOS handset", "The input"): why an iOS handset's input through `acib` failed or was refused
    /// before anything was sent, the one cause beside `input_ios_failed`. A word of `acib`'s of the
    /// device or the tunnel maps to the cause its step names (the word kept beside it in
    /// `acib_problem`); a word of the touch's own steps is a cause of its own; the Runtime's own
    /// words say what it saw of the child, as a capture's do.
    pub enum IosInputProblem: "ios_input_problem" {
        /// No phone usbmuxd lists has the handset's key (`device_key_unknown`,
        /// `device_not_listed`).
        IosDeviceNotListed => "ios_device_not_listed",
        /// Apple's device service (usbmuxd) gave no usable answer (`usbmuxd_unreachable`,
        /// `usbmuxd_list_failed`, `pair_record_unreadable`).
        IosDeviceServiceUnreachable => "ios_device_service_unreachable",
        /// This host holds no pairing record of the phone (`not_paired`).
        IosNotPaired => "ios_not_paired",
        /// A lockdown session, a service it starts, the tunnel or its remote service discovery
        /// failed (`lockdown_unreachable`, `lockdown_read_failed`, `lockdown_value_unexpected`,
        /// `session_refused`, `service_refused`, `tunnel_failed`, `rsd_unreachable`,
        /// `rsd_handshake_failed`).
        IosTunnelFailed => "ios_tunnel_failed",
        /// The display service or the HID service is not listed, could not be reached or its own
        /// handshake failed (`service_not_listed`, `service_unreachable`,
        /// `service_handshake_failed`); a probe that did not answer all its parts.
        IosTouchServiceFailed => "ios_touch_service_failed",
        /// The HID service lists no main touchscreen (`touchscreen_not_listed`, or a probe's
        /// `touchscreen` false).
        IosTouchscreenNotListed => "ios_touchscreen_not_listed",
        /// The screen's media stream did not start (`stream_start_failed`,
        /// `stream_start_unanswered`); nothing was pressed.
        IosStreamStartFailed => "ios_stream_start_failed",
        /// The HID service's list of surfaces could not be read (`hid_surfaces_failed`); nothing
        /// was pressed.
        IosHidSurfacesFailed => "ios_hid_surfaces_failed",
        /// The clearing before the press was not sent (`release_all_failed`).
        IosClearingFailed => "ios_clearing_failed",
        /// Less time was left than the gesture takes, so nothing was pressed (`no_time_left`).
        IosNoTimeLeft => "ios_no_time_left",
        /// A touch of the gesture was not sent, or the gesture's deadline came first; the lift was
        /// sent after it (`touch_send_failed`, `gesture_deadline_reached`).
        IosGestureCut => "ios_gesture_cut",
        /// The lift was not sent: the phone may still hold the press (`release_failed`).
        IosReleaseFailed => "ios_release_failed",
        /// The gesture ended with its lift, but the stream was not stopped after it
        /// (`stream_stop_failed`, `stream_stop_unanswered`).
        IosStreamStopFailed => "ios_stream_stop_failed",
        /// An earlier gesture of this handset ended without an answer that says its press was
        /// lifted: nothing is sent to it until its application was stopped and launched again.
        IosPressUnsettled => "ios_press_unsettled",
        /// The interface's orientation was not read for this input's frame before it (since
        /// 0.12.196 the host reads it with `acib orientation` before every coordinate input, and
        /// denies the input with this word when it cannot, `ios_front_problem` beside it saying
        /// why; until then `acib front` read it); nothing was sent.
        IosFrontUnread => "ios_front_unread",
        /// The gesture is longer than `acib` takes in all (60 s); nothing was sent.
        IosGestureTooLong => "ios_gesture_too_long",
        /// A point of the gesture lies outside its frame; nothing was sent.
        IosPointOutsideFrame => "ios_point_outside_frame",
        /// `acib`'s own deadline passed (`deadline_passed`).
        AcibDeadlinePassed => "acib_deadline_passed",
        /// `acib` refused the call itself (`command_line_invalid`, `key_salt_unusable`,
        /// `async_runtime_failed`).
        AcibCallRefused => "acib_call_refused",
        /// The Runtime's wait, longer than `acib`'s own deadline, passed before `acib` ended with
        /// its answer; the Runtime ended it, past its gesture's own deadline.
        AcibNoAnswerInTime => "acib_no_answer_in_time",
        /// `acib` ended without its whole answer (ended by another party, or no line end).
        AcibAnswerIncomplete => "acib_answer_incomplete",
        /// The output is not one of the command's answers.
        AcibAnswerUnreadable => "acib_answer_unreadable",
        /// The child's standard error could not be read to its end.
        AcibErrorsUnreadable => "acib_errors_unreadable",
        /// The answer is over the Runtime's cap of one line.
        AcibAnswerTooLong => "acib_answer_too_long",
        /// Whether `acib` ended could not be read until the Runtime's wait passed; it was ended.
        AcibStateUnreadable => "acib_state_unreadable",
        /// `acib` was asked to end and its end could not be confirmed (the instance is fenced).
        AcibNotEnded => "acib_not_ended",
        /// No `acib` where the Runtime runs it from.
        AcibMissing => "acib_missing",
        /// The file is there but the system could not start it.
        AcibNotStarted => "acib_not_started",
        /// The system did not start the Runtime's readers of the child's output and errors.
        AcibReadersNotStarted => "acib_readers_not_started",
    }
}

actingcommand_contract::outcome_vocabulary! {
    /// Workflow #479 IOS-RUN (vocabulary `ios_front_mismatch`): what `acib front` read that
    /// disagrees with the configured application in front of an iOS handset, beside
    /// `application_not_foreground` until 0.12.196; since then `ios_orientation_differs` alone is
    /// given, beside the `capture_frame_stale` of an input whose frame is of the other shape than
    /// the interface.
    pub enum IosFrontMismatch: "ios_front_mismatch" {
        /// The bundle is not installed (`not_installed`).
        IosNotInstalled => "ios_not_installed",
        /// The application does not run (`not_running`).
        IosNotRunning => "ios_not_running",
        /// The phone says it suspended the application: another is in front (`suspended`).
        IosSuspended => "ios_suspended",
        /// The interface's orientation is of the other shape than the frame's
        /// (`orientation_differs`, or the orientation `acib orientation` read).
        IosOrientationDiffers => "ios_orientation_differs",
    }
}

actingcommand_contract::outcome_vocabulary! {
    /// Workflow #479 IOS-RUN (vocabulary `ios_front_problem`): why `acib front` could not tell
    /// whether the configured application is in front of an iOS handset, beside
    /// `application_foreground_unknown`; since 0.12.196 also why `acib orientation` gave no
    /// orientation before an input, beside the `input_ios_failed` whose `ios_input_problem` is
    /// `ios_front_unread`. A word of `acib`'s of the device or the tunnel maps to the
    /// cause its step names (the word kept beside it in `acib_problem`); the Runtime's own words
    /// say what it saw of the child.
    pub enum IosFrontProblem: "ios_front_problem" {
        /// No phone usbmuxd lists has the handset's key.
        IosDeviceNotListed => "ios_device_not_listed",
        /// Apple's device service (usbmuxd) gave no usable answer.
        IosDeviceServiceUnreachable => "ios_device_service_unreachable",
        /// This host holds no pairing record of the phone.
        IosNotPaired => "ios_not_paired",
        /// A lockdown session, a service it starts, the tunnel or its remote service discovery
        /// failed.
        IosTunnelFailed => "ios_tunnel_failed",
        /// The instruments server is not listed, could not be reached or its first message failed
        /// (`service_not_listed`, `service_unreachable`, `service_handshake_failed`).
        IosInstrumentsServerFailed => "ios_instruments_server_failed",
        /// The installation proxy's lookup of the bundle failed (`application_lookup_failed`,
        /// `bundle_path_unreadable`).
        IosApplicationLookupFailed => "ios_application_lookup_failed",
        /// The list of running processes could not be read or located nothing
        /// (`process_list_failed`, `process_paths_unreadable`).
        IosProcessListFailed => "ios_process_list_failed",
        /// The application's own state was not heard from the phone's notifications
        /// (`state_not_heard`, `state_unrecognized`, `channel_refused`,
        /// `notifications_enable_failed`, `notifications_read_failed`).
        IosStateUnheard => "ios_state_unheard",
        /// The interface's orientation could not be read or was reported unknown
        /// (`orientation_failed`, `orientation_unknown`; of `acib orientation` also its service not
        /// reached, `service_unreachable`).
        IosOrientationUnread => "ios_orientation_unread",
        /// The interface is upside down, an orientation `acib`'s touch does not take; nothing is
        /// pressed on it.
        IosOrientationUnsupported => "ios_orientation_unsupported",
        /// `acib`'s own deadline passed (`deadline_passed`).
        AcibDeadlinePassed => "acib_deadline_passed",
        /// `acib` refused the call itself.
        AcibCallRefused => "acib_call_refused",
        /// The Runtime's wait passed before `acib` ended with its answer; it was ended.
        AcibNoAnswerInTime => "acib_no_answer_in_time",
        /// `acib` ended without its whole answer.
        AcibAnswerIncomplete => "acib_answer_incomplete",
        /// The output is not one of the command's answers.
        AcibAnswerUnreadable => "acib_answer_unreadable",
        /// The child's standard error could not be read to its end.
        AcibErrorsUnreadable => "acib_errors_unreadable",
        /// The answer is over the Runtime's cap of one line.
        AcibAnswerTooLong => "acib_answer_too_long",
        /// Whether `acib` ended could not be read; it was ended.
        AcibStateUnreadable => "acib_state_unreadable",
        /// No `acib` where the Runtime runs it from.
        AcibMissing => "acib_missing",
        /// The file is there but the system could not start it.
        AcibNotStarted => "acib_not_started",
        /// The system did not start the Runtime's readers of the child's output and errors.
        AcibReadersNotStarted => "acib_readers_not_started",
    }
}
// Workflow #479 IOS-RUN (end).

// Workflow #515 ACIPB-WIRE: an Android handset's touch and frames through ACIPB (begin).
actingcommand_contract::outcome_vocabulary! {
    /// Workflow #515 ACIPB-WIRE (vocabulary `acipb_problem`; `contracts/device-binding.md`, "The
    /// ACIPB backends"): why an Android handset's touch open, input or frame through ACIPB failed
    /// or was refused, the one cause beside the code it lands on ([`AcipbProblem::landing`]). Each
    /// is a word of the Runtime's own: no text the phone answered is ever kept.
    pub enum AcipbProblem: "acipb_problem" {
        /// The open's self-check read the policy quarantined (`FAILED_QUARANTINED`).
        PolicyQuarantined => "policy_quarantined",
        /// The open's self-check read the kernel's injector quarantined (`l4_quarantined`).
        KernelQuarantined => "kernel_quarantined",
        /// The open's self-check read the broker quarantined (`broker_quarantined`).
        BrokerQuarantined => "broker_quarantined",
        /// A child of the open's self-check could not be confirmed ended.
        SelfCheckUnconfirmed => "self_check_unconfirmed",
        /// adb could not be started as the session needs it; nothing was sent.
        AdbNotStarted => "adb_not_started",
        /// No hello came within its wait.
        NoHello => "no_hello",
        /// The session's first line is not a hello the Runtime reads.
        NotHello => "not_hello",
        /// The hello does not list protocol version 2.
        VersionUnsupported => "version_unsupported",
        /// The session ended before its hello.
        EndedBeforeHello => "ended_before_hello",
        /// The hello says input is not available: the phone sleeps, and nothing wakes it.
        InputUnavailable => "input_unavailable",
        /// Another writer holds the phone's one writer seat: refused, not waited for, not taken.
        WriterBusy => "writer_busy",
        /// The handshake was not done otherwise.
        HandshakeRefused => "handshake_refused",
        /// The open's `capabilities` gave no screen the Runtime reads. Workflow #515 FREE-TOUCH:
        /// nor a gesture's session's, which read its screen in a bind's place.
        CapabilitiesUnanswered => "capabilities_unanswered",
        /// The instance's application does not own the focused window, or lost it. No longer
        /// given since Workflow #515 FREE-TOUCH: no gesture binds.
        NotInFront => "not_in_front",
        /// The bind was refused with another word. No longer given since Workflow #515
        /// FREE-TOUCH: no gesture binds.
        BindRefused => "bind_refused",
        /// The bind answered another package than the instance's. No longer given since Workflow
        /// #515 FREE-TOUCH: no gesture binds.
        BoundOtherPackage => "bound_other_package",
        /// The bind answered the package under another Android user than the instance's. No
        /// longer given since Workflow #515 FREE-TOUCH: no gesture binds.
        BoundOtherUser => "bound_other_user",
        /// The width, height or rotation of the screen the session answered (Workflow #515
        /// FREE-TOUCH: its `capabilities`; a bind's before) is not the frame's the input rests on.
        FrameStale => "frame_stale",
        /// The screen's layout or its touch device changed at the press (Workflow #515 FREE-TOUCH;
        /// a binding's generation before).
        LayoutChanged => "layout_changed",
        /// The input names no frame the Runtime committed, so nothing is pressed.
        FrameMissing => "frame_missing",
        /// A point of the gesture lies outside its frame.
        PointOutside => "point_outside",
        /// The gesture's plan is no plan the session takes: not one press, its moves and holds and
        /// one lift, or a gap between two of its frames not under the session's idle time less one
        /// second.
        PlanUnusable => "plan_unusable",
        /// Fix round 1: a key other than the back key, which this touch does not send.
        KeyUnsupported => "key_unsupported",
        /// Fix round 1: a text, which this touch does not send.
        TextUnsupported => "text_unsupported",
        /// A frame of the gesture was refused, not executed.
        TouchRejected => "touch_rejected",
        /// The gesture was cancelled and the phone lifted its contact.
        GestureCancelled => "gesture_cancelled",
        /// Whether the gesture pressed is not known: never asked again.
        OutcomeUnknown => "outcome_unknown",
        /// The lift was answered with a contact still down.
        StillPressed => "still_pressed",
        /// An answer the Runtime cannot read.
        AnswerUnreadable => "answer_unreadable",
        /// An answer did not come within its wait, or no frame of the capture's stream within its
        /// own.
        NoAnswer => "no_answer",
        /// The session ended before its answer, or the capture's stream before the frame waited for.
        SessionEnded => "session_ended",
        /// A child was ended and its end could not be confirmed.
        NotEnded => "not_ended",
        /// The frame's bytes are no frame of the module's header and PNG picture.
        FrameUnreadable => "frame_unreadable",
        /// The PNG picture's size is not the one its header names.
        PictureSizeMismatch => "picture_size_mismatch",
    }
}

/// Workflow #515 ACIPB-WIRE: the existing code an ACIPB failure lands on, by its cause.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AcipbLanding {
    /// `device_in_use`: another writer holds the seat. Never a code that climbs the ladder.
    InUse,
    /// `device_asleep`: the phone sleeps; nothing is sent and a person wakes it.
    Asleep,
    /// `application_not_foreground`: the instance's application (its package and Android user)
    /// is not the one in front.
    NotInFront,
    /// `capture_frame_stale`: the frame the input rests on is no longer the screen.
    FrameStale,
    /// Fix round 1: `input_acipb_frame_required`: a coordinate input that rests on no frame the
    /// Runtime committed; nothing is sent. No ladder class.
    FrameRequired,
    /// Fix round 1: `input_acipb_unsupported`: an input this touch does not perform (a point
    /// outside its frame, a plan the session does not take, another key, a text); nothing is
    /// sent. No ladder class.
    Unsupported,
    /// The code the operation fails with as before (`input_backend_open_failed`,
    /// `input_backend_operation_failed`, a capture's own).
    Kept,
}

impl AcipbProblem {
    /// Workflow #515 ACIPB-WIRE: the existing code this cause lands on.
    pub const fn landing(self) -> AcipbLanding {
        match self {
            Self::WriterBusy => AcipbLanding::InUse,
            Self::InputUnavailable => AcipbLanding::Asleep,
            Self::NotInFront | Self::BoundOtherPackage | Self::BoundOtherUser => {
                AcipbLanding::NotInFront
            }
            Self::FrameStale | Self::LayoutChanged => AcipbLanding::FrameStale,
            Self::FrameMissing => AcipbLanding::FrameRequired,
            Self::PointOutside
            | Self::PlanUnusable
            | Self::KeyUnsupported
            | Self::TextUnsupported => AcipbLanding::Unsupported,
            Self::PolicyQuarantined
            | Self::KernelQuarantined
            | Self::BrokerQuarantined
            | Self::SelfCheckUnconfirmed
            | Self::AdbNotStarted
            | Self::NoHello
            | Self::NotHello
            | Self::VersionUnsupported
            | Self::EndedBeforeHello
            | Self::HandshakeRefused
            | Self::CapabilitiesUnanswered
            | Self::BindRefused
            | Self::TouchRejected
            | Self::GestureCancelled
            | Self::OutcomeUnknown
            | Self::StillPressed
            | Self::AnswerUnreadable
            | Self::NoAnswer
            | Self::SessionEnded
            | Self::NotEnded
            | Self::FrameUnreadable
            | Self::PictureSizeMismatch => AcipbLanding::Kept,
        }
    }
}
// Workflow #515 ACIPB-WIRE (end).

// Workflow #411 A36a: the vendor stdio redirect's process-wide gate (begin).
actingcommand_contract::outcome_codes! {
    /// Workflow #411 A36a: the process-wide gate around the stdio redirect of a vendor library
    /// call (`crate::vendor_stdio`). Until B5 types the device layer, a device error carries the
    /// spelling as its message, as the stream capture codes do. Every entry is pending.
    pub enum VendorStdioCode {
        /// Another vendor library call held the process's stdio redirect for longer than the
        /// bounded wait; this call redirects nothing and is not made.
        VendorStdioRedirectBusy => "vendor_stdio_redirect_busy": error / environment_fault,
    }
}
// Workflow #411 A36a (end).

// FOREIGN-WRITE fix round 1: the vendor output's warnings (begin).
actingcommand_contract::outcome_codes! {
    /// FOREIGN-WRITE fix round 1 (the coordinator's ruling of 2026-12-13, X1, X3, X4, X5;
    /// `contracts/nemu-owned-resource-close.md`, "Vendor output"): the warnings about the vendor
    /// sink and the vendor library (`crate::vendor_stdio`). They wait in the process until the
    /// host takes them, which writes each as its daemon lines and a Warning `runtime.failed`
    /// record; nothing failed. Every entry is pending.
    pub enum VendorOutputCode {
        /// X1: a cut back of the vendor sink past its bound failed (value `count`, the refusals
        /// since the last such warning, at most one per 10 minutes, and `os_error` when the
        /// system gave one); no call or load failed, and the next end of one tries again.
        VendorOutputCutRefused => "vendor_output_cut_refused": warning / none,
        /// X3: a vendor library taken again for its path finds the file there no longer the one
        /// it loaded (its file identity, length or last write time); the loaded copy stays in
        /// use until the Runtime restarts. Once for each state of the file.
        VendorLibraryChanged => "vendor_library_changed": warning / none,
        /// X4: the daemon's start could not open its vendor sink in the state root (value
        /// `os_error` when the system gave one); a library loaded later opens one in the
        /// system's temporary directory.
        VendorOutputSinkInTemp => "vendor_output_sink_in_temp": warning / none,
        /// X5: a session's close found the handle a library's load put into the standard slots
        /// no longer the vendor sink (FW6). Once per process.
        VendorOutputSinkMoved => "vendor_output_sink_moved": warning / none,
    }
}
// FOREIGN-WRITE fix round 1 (end).

// Workflow #503 IOS-SHOT-RETRY: an iOS handset's refused picture request asked again (begin).
actingcommand_contract::outcome_codes! {
    /// Workflow #503 IOS-SHOT-RETRY (`contracts/device-binding.md`, "An iOS handset", "The
    /// causes"): the warning of an iOS handset's capture that asks `acib screenshot` again. Every
    /// entry is pending.
    pub enum IosCaptureCode {
        /// A child of the capture ended with its answer `screenshot_failed` and the capture asks
        /// a new one (values `attempts`, the number of the ask it starts, 2 or 3, and
        /// `acib_problem`, the word). A warning given where the source's warnings go (the
        /// daemon's log); nothing is recorded and nothing failed.
        CaptureIosRetried => "capture_ios_retried": warning / none,
    }
}
// Workflow #503 IOS-SHOT-RETRY (end).

// Workflow #479 IOS-INPUT: an iOS handset's input that pressed nothing asked again (begin).
actingcommand_contract::outcome_codes! {
    /// Workflow #479 IOS-INPUT (`contracts/device-binding.md`, "An iOS handset", "The input" and
    /// "The preparation"; the coordinator's rulings of 12-05): the warning of an iOS handset's
    /// input, or of its open's probe, that asks `acib` again. Every entry is pending.
    pub enum IosInputCode {
        /// An ask of the input failed before anything was pressed (of the probe: its tunnel built,
        /// a service in it not answering) and the input asks a new child (values `attempts`, the
        /// number of the ask it starts, 2 or 3, and the failed ask's `ios_input_problem`, with its
        /// `acib_problem` and `acib_probe_part` where it had them). A warning given where the
        /// source's warnings go (the daemon's log); nothing is recorded and nothing failed.
        InputIosRetried => "input_ios_retried": warning / none,
    }
}
// Workflow #479 IOS-INPUT (end).

actingcommand_contract::outcome_locations! {
    /// The device layer's own operations and steps that a device error's diagnostic context or
    /// developer text names: the adb shell input backend's connect steps, the Nemu capture
    /// resolution operations, the segmented swipe capability check and the input backends'
    /// operations (`input_*`, Workflow #378 A2-P; they were one-word tokens).
    pub enum DeviceLocation {
        EnsureDevice => "ensure_device",
        ScreenSize => "screen_size",
        BoundsConversion => "bounds_conversion",
        DeviceRotation => "device_rotation",
        BoundsValidate => "bounds_validate",
        InstallationResolve => "installation_resolve",
        CaptureIdentity => "capture_identity",
        TargetResolve => "target_resolve",
        SegmentedSwipe => "segmented_swipe",
        RotationResolve => "rotation_resolve",
        InputTap => "input_tap",
        InputSwipe => "input_swipe",
        InputLongTap => "input_long_tap",
        InputKey => "input_key",
        InputText => "input_text",
        InputReset => "input_reset",
        InputClose => "input_close",
        /// Since 0.12.206: reading, through an input backend, the screen its presses land on.
        InputScreen => "input_screen",
    }
}

actingcommand_contract::outcome_locations! {
    /// Workflow #378 A2-P: the device layer's diagnostic stages, the step where a device error
    /// arose (`DeviceErrorDiagnostic::stage`). They were dotted tokens (`adb.*`, `capture.*`,
    /// `input.*`, `maatouch.*`, `minitouch.*`, `mumu_manager.*`, `nemu.*`); each is the former
    /// spelling with every `.` replaced by `_`.
    pub enum DeviceStage {
        AdbEnsureDeviceGetState => "adb_ensure_device_get_state",
        AdbInputBoundsValidate => "adb_input_bounds_validate",
        AdbInputRotationResolve => "adb_input_rotation_resolve",
        /// Workflow #515 T3: an Android handset's launch found no launcher activity of the
        /// package under the instance's Android user (`cmd package resolve-activity`).
        AdbLaunchActivityResolve => "adb_launch_activity_resolve",
        /// Workflow #515 T3: an Android handset's `am start` of the launcher activity reported an
        /// error on its output.
        AdbLaunchActivityStart => "adb_launch_activity_start",
        /// Workflow #515 S2d: the whole of what one capture of an Android handset's stream of
        /// frames through ACIPB waits for, over every stream it started.
        CaptureAcipbStreamCaptureWait => "capture_acipb_stream_capture_wait",
        /// Workflow #515 S2c: an Android handset's stream of frames through ACIPB: ending its adb.
        CaptureAcipbStreamClose => "capture_acipb_stream_close",
        /// Workflow #515 S2c: the wait for a stream's first frame.
        CaptureAcipbStreamFirstFrame => "capture_acipb_stream_first_frame",
        /// Workflow #515 S2c: the wait for a frame new enough on a stream that gives frames.
        CaptureAcipbStreamFreshWait => "capture_acipb_stream_fresh_wait",
        /// Workflow #515 S2c: the reading of a running stream's frames.
        CaptureAcipbStreamRead => "capture_acipb_stream_read",
        /// Workflow #515 S2c: starting a stream's adb and its threads.
        CaptureAcipbStreamStart => "capture_acipb_stream_start",
        CaptureFrameLayout => "capture_frame_layout",
        CaptureScrcpyConfig => "capture_scrcpy_config",
        CaptureScrcpyConnect => "capture_scrcpy_connect",
        CaptureScrcpyCrop => "capture_scrcpy_crop",
        CaptureScrcpyFirstFrame => "capture_scrcpy_first_frame",
        CaptureScrcpyForward => "capture_scrcpy_forward",
        CaptureScrcpyFreshWait => "capture_scrcpy_fresh_wait",
        CaptureScrcpyHeader => "capture_scrcpy_header",
        CaptureScrcpyServerDigest => "capture_scrcpy_server_digest",
        CaptureScrcpyServerExited => "capture_scrcpy_server_exited",
        CaptureScrcpyServerLocalCopy => "capture_scrcpy_server_local_copy",
        CaptureScrcpyServerPush => "capture_scrcpy_server_push",
        CaptureScrcpyServerSpawn => "capture_scrcpy_server_spawn",
        CaptureScrcpySocket => "capture_scrcpy_socket",
        CaptureScrcpyStreamDecode => "capture_scrcpy_stream_decode",
        CaptureScrcpyStreamDecoderOpen => "capture_scrcpy_stream_decoder_open",
        CaptureScrcpyStreamProtocol => "capture_scrcpy_stream_protocol",
        CaptureScrcpyStreamServerExited => "capture_scrcpy_stream_server_exited",
        CaptureScrcpyStreamSocketClosed => "capture_scrcpy_stream_socket_closed",
        CaptureScrcpyStreamSpawn => "capture_scrcpy_stream_spawn",
        CaptureScrcpyStreamState => "capture_scrcpy_stream_state",
        CaptureScrcpyStreamVideoSize => "capture_scrcpy_stream_video_size",
        InputNemuCapability => "input_nemu_capability",
        /// Workflow #406 T3: the adb shell input backend's connect step reading the device's
        /// Android SDK level, which decides whether segmented plans go as `input motionevent`.
        InputSdkLevel => "input_sdk_level",
        InputSegmentedSwipeCapability => "input_segmented_swipe_capability",
        MaatouchHandshakeAborted => "maatouch_handshake_aborted",
        MaatouchHandshakeChannelReceive => "maatouch_handshake_channel_receive",
        MaatouchHandshakePidParse => "maatouch_handshake_pid_parse",
        MaatouchHandshakePidRead => "maatouch_handshake_pid_read",
        MaatouchHandshakePressureValidate => "maatouch_handshake_pressure_validate",
        MaatouchHandshakeStdoutEof => "maatouch_handshake_stdout_eof",
        MaatouchHandshakeTimeout => "maatouch_handshake_timeout",
        MaatouchHandshakeVersionParse => "maatouch_handshake_version_parse",
        MaatouchHandshakeVersionRead => "maatouch_handshake_version_read",
        MaatouchHandshakeVersionShape => "maatouch_handshake_version_shape",
        MaatouchHandshakeVersionValueValidate => "maatouch_handshake_version_value_validate",
        MaatouchInstallChmod => "maatouch_install_chmod",
        MaatouchInstallLocalFileMetadata => "maatouch_install_local_file_metadata",
        MaatouchInstallLocalFileValidate => "maatouch_install_local_file_validate",
        MaatouchInstallPush => "maatouch_install_push",
        MaatouchOperationInactive => "maatouch_operation_inactive",
        MaatouchProcessExited => "maatouch_process_exited",
        MaatouchProcessMissing => "maatouch_process_missing",
        MaatouchProcessPoll => "maatouch_process_poll",
        MaatouchProcessSpawn => "maatouch_process_spawn",
        MaatouchStdinFlush => "maatouch_stdin_flush",
        MaatouchStdinMissing => "maatouch_stdin_missing",
        MaatouchStdinWrite => "maatouch_stdin_write",
        MinitouchHandshakeChannelReceive => "minitouch_handshake_channel_receive",
        MinitouchHandshakeMaxParse => "minitouch_handshake_max_parse",
        MinitouchHandshakeMaxRead => "minitouch_handshake_max_read",
        MinitouchHandshakeMaxShape => "minitouch_handshake_max_shape",
        MinitouchHandshakeMaxValueParse => "minitouch_handshake_max_value_parse",
        MinitouchHandshakeMaxValueValidate => "minitouch_handshake_max_value_validate",
        MinitouchHandshakePidParse => "minitouch_handshake_pid_parse",
        MinitouchHandshakePidRead => "minitouch_handshake_pid_read",
        MinitouchHandshakePidValidate => "minitouch_handshake_pid_validate",
        MinitouchHandshakePressureValidate => "minitouch_handshake_pressure_validate",
        MinitouchHandshakeTimeout => "minitouch_handshake_timeout",
        MinitouchHandshakeVersionParse => "minitouch_handshake_version_parse",
        MinitouchHandshakeVersionRead => "minitouch_handshake_version_read",
        MinitouchInstallChmod => "minitouch_install_chmod",
        MinitouchInstallLocalFileMetadata => "minitouch_install_local_file_metadata",
        MinitouchInstallLocalFileValidate => "minitouch_install_local_file_validate",
        MinitouchInstallPush => "minitouch_install_push",
        MinitouchOperationInactive => "minitouch_operation_inactive",
        MinitouchProcessExited => "minitouch_process_exited",
        MinitouchProcessMissing => "minitouch_process_missing",
        MinitouchProcessPoll => "minitouch_process_poll",
        MinitouchProcessSpawn => "minitouch_process_spawn",
        MinitouchStdinFlush => "minitouch_stdin_flush",
        MinitouchStdinMissing => "minitouch_stdin_missing",
        MinitouchStdinWrite => "minitouch_stdin_write",
        MumuManagerControlErrcode => "mumu_manager_control_errcode",
        MumuManagerControlExit => "mumu_manager_control_exit",
        MumuManagerDecode => "mumu_manager_decode",
        MumuManagerDiscover => "mumu_manager_discover",
        MumuManagerEntry => "mumu_manager_entry",
        MumuManagerErrcode => "mumu_manager_errcode",
        MumuManagerExit => "mumu_manager_exit",
        MumuManagerJson => "mumu_manager_json",
        MumuManagerLaunchError => "mumu_manager_launch_error",
        MumuManagerOutputBound => "mumu_manager_output_bound",
        MumuManagerPath => "mumu_manager_path",
        MumuManagerRegistry => "mumu_manager_registry",
        MumuManagerRestartRefused => "mumu_manager_restart_refused",
        MumuManagerRun => "mumu_manager_run",
        MumuManagerShape => "mumu_manager_shape",
        MumuManagerTimeout => "mumu_manager_timeout",
        MumuManagerVersion => "mumu_manager_version",
        MumuManagerVersionFloor => "mumu_manager_version_floor",
        MumuManagerWaitTimeout => "mumu_manager_wait_timeout",
        NemuCaptureIdentity => "nemu_capture_identity",
        NemuInstallationResolve => "nemu_installation_resolve",
        NemuTargetResolve => "nemu_target_resolve",
    }
}

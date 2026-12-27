// SPDX-License-Identifier: AGPL-3.0-only

//! The configuration mechanism's outcome codes (Workflow #387 model v1.2 §6.4; Workflow #378).
//! Every entry is listed in the fragment `contracts/outcome-codes/runtime-config.json`; the
//! outcome guard (G1) checks both directions. Every entry is pending.

actingcommand_contract::outcome_codes! {
    /// The codes of the shared configuration mechanism and of the sections it parses.
    pub enum ConfigCode {
        /// Error. A `ConfigureSettings` change names a key the key table does not have, or a
        /// per-instance key of an instance that is not configured (key `config_key`; D1b).
        ConfigKeyUnknown => "config_key_unknown": error / none,
        /// Error. A `ConfigureSettings` change names a key the Runtime cannot change while it
        /// runs (key `config_key`; D1b).
        ConfigKeyNotSettable => "config_key_not_settable": error / none,
        /// Error. A `ConfigureSettings` change carries a value of the wrong type or outside the
        /// key's range, or the section it belongs to fails its whole-section check (keys
        /// `config_key`, and `range_min` / `range_max` for a bounded key; D1b).
        ConfigValueInvalid => "config_value_invalid": error / none,
        /// Info. At start an instruction value was dropped because the configuration file
        /// changed the key since the value was set (key `config_key`; D1b, §12 question 3).
        ConfigOverrideSuperseded => "config_override_superseded": info / none,
        /// Warning. At start an instruction value was kept although the default it overrode
        /// changed (key `config_key`; D1b, §12 question 3).
        ConfigOverrideBaseChanged => "config_override_base_changed": warning / none,
        /// Warning. At start an instruction value was dropped because its key no longer exists,
        /// can no longer be changed while running, or its value is no longer valid (key
        /// `config_key`; D1b).
        ConfigOverrideDropped => "config_override_dropped": warning / none,
        /// Error. The `recovery_ladder` section breaks a rule at start or in `check-config`
        /// (keys `config_key`, and `config_value_problem` saying which rule; D1c). The same
        /// values sent by an instruction are refused as `config_value_invalid`.
        RecoveryLadderConfigInvalid => "recovery_ladder_config_invalid": error / none,
        /// Warning. The recovery ladder met a code the embedded catalog does not list and read
        /// it as class `none`; once per process and code (key `raw_code`, the spelling; D1c).
        RecoveryLadderCodeUnclassified => "recovery_ladder_code_unclassified": warning / none,
        /// Error. A host blackout entry of the configuration breaks a rule (keys `field`, and
        /// `blackout_id` when the entry has one; registered by SR-0). Workflow #386 SR-1 parses
        /// the entries in this crate and refuses a start and check-config with it; through an
        /// instruction the same entries are `config_value_invalid`.
        BlackoutConfigInvalid => "blackout_config_invalid": error / none,
        /// Error. The `performance` section breaks a rule at start or in `check-config` (keys
        /// `config_key`, and `config_value_problem` saying which rule; Workflow #385 P-c, PERF
        /// §11). The same values sent by an instruction are refused as `config_value_invalid`.
        PerfConfigInvalid => "perf_config_invalid": error / none,
        /// Error. The `agent_wake` section breaks a rule at start or in `check-config` (keys
        /// `config_key`, and `config_value_problem` saying which rule; Workflow #432 AGT-1a). The
        /// same values sent by an instruction are refused as `config_value_invalid`.
        AgentWakeConfigInvalid => "agent_wake_config_invalid": error / none,
        // Workflow #501 S2: the host's recheck before a start of an external runner's program
        // refuses with the contract's shared `external_runner_unknown` and
        // `external_runner_hash_mismatch` (`SharedCode`), which a run's external step emits too.
        /// Warning (Workflow #501 S2 fix round 2, since 0.12.165). A start or check-config found
        /// an external runner's program or one of its files missing, unreadable or of another
        /// SHA-256 than the one the section writes for it, and set the runner aside as
        /// unavailable (keys `external_runner`, `external_runner_file`, `state`); the Runtime
        /// starts all the same. External runners R1: or found the folder of the program no folder,
        /// or the same copy as another runner's on the disk (`keys`), `external_runner_file` 0.
        ExternalRunnerUnavailable => "external_runner_unavailable": warning / none,
        /// Info (External runners R1, since 0.12.194). A start or check-config read an external
        /// runner whose entry names no application (key `external_runner`): it is attached to none.
        /// Nothing is refused. External runners R3: with `instance_id`, `task_id` and `package_id`
        /// too, `external_runner` the kind the package names, the host's reason of a task it does
        /// not dispatch because none of that kind is attached to the application.
        ExternalRunnerNotAttached => "external_runner_not_attached": info / none,
        /// Warning (the console's live view, S6, since 0.12.190). An entry (`alias`) of the list
        /// `config_key` (`live_view.display_stream.instances`) does nothing: no application has
        /// that alias, or its application is on no emulator (`config_value_problem`). Nothing is
        /// refused; a `note` of `check-config` and a daemon line.
        ConfigLiveViewStreamInstanceUnusable => "config_live_view_stream_instance_unusable": warning / none,
    }
}

actingcommand_contract::outcome_vocabulary! {
    /// Why a configuration value is refused (vocabulary `config_value_problem`, the reason
    /// `config_value_invalid` carries; Workflow #387 model v1.2 §5.6).
    pub enum ConfigValueProblem: "config_value_problem" {
        WrongType => "wrong_type",
        OutOfRange => "out_of_range",
        SectionCheck => "section_check",
        RepeatedKey => "repeated_key",
        /// Workflow #387 D1c: two trigger items share an id.
        DuplicateId => "duplicate_id",
        /// A trigger item names no stage, a stage twice, or a stage no trigger item may name.
        StageNotAllowed => "stage_not_allowed",
        /// A trigger item names neither classes nor codes.
        MatchMissing => "match_missing",
        /// A code, a code prefix or a class the catalog does not list.
        CodeUnknown => "code_unknown",
        /// A code the catalog lists as retired (its `replaced_by` names the successor).
        CodeRetired => "code_retired",
        /// `count` and `window_ms` missing or zero on a stability-warnings item, or present on
        /// any other.
        BurstInvalid => "burst_invalid",
        /// A start rung beyond the configured rungs.
        StartRungOutOfRange => "start_rung_out_of_range",
        /// No rung or more than three, an action twice or unknown, or a member of another
        /// action.
        RungsInvalid => "rungs_invalid",
        /// A rung's bound below the device layer's own bound or outside its allowed range.
        BoundOutOfRange => "bound_out_of_range",
        /// A rung's bound with the hold margin beyond the longest renewal a claim is granted.
        RenewalCapExceeded => "renewal_cap_exceeded",
        /// A ladder claim's TTL not above the heartbeat bound, beyond the longest renewal, or
        /// below the hold margin.
        ClaimTtlOutOfRange => "claim_ttl_out_of_range",
        /// Workflow #432 AGT-1a: the `agent_wake` section leaves out one of its keys; it is whole
        /// or absent. Workflow #501 S2: an external runner, or an entry of its `files`, leaves out
        /// a member it requires. External runners R1: one that names an `instance` has no `home`, or
        /// its program does not lie in it and no argument names it (`{home}`).
        RequiredMissing => "required_missing",
        /// A rule's kind outside the section's closed list.
        KindUnknown => "kind_unknown",
        /// A rule's `instances` that is neither `*` nor a list of configured aliases. A note,
        /// never a refusal: an entry of `live_view.display_stream.instances` no application has.
        /// External runners R1: an external runner's `instance` no application of the configuration
        /// has.
        InstanceUnknown => "instance_unknown",
        /// A daily cap above the budget, or the budget above the rows `host.agent_wake` keeps.
        CapsExceed => "caps_exceed",
        /// `agent_wake.body.dir` inside a folder the Runtime keeps its own material in.
        DirReserved => "dir_reserved",
        /// A registered channel whose shortest message does not fit `agent_wake.summary.max_chars`.
        MessageFloor => "message_floor",
        /// Workflow #432 AGT-2b: a `daily_summary` rule that names another kind or codes, leaves
        /// out its minute or offset or names one out of range, or whose day cap is not 1; or a
        /// rule of another kind that names a minute or an offset.
        DailySummaryShape => "daily_summary_shape",
        /// HS-1 (#402 HS-M §2.1): a touch or capture backend the instance's kind of device does
        /// not have; a fixture has none.
        BackendKindUnsupported => "backend_kind_unsupported",
        /// HS-1: touch `nemu_ipc` beside a capture backend other than `nemu_ipc`.
        BackendPairRequired => "backend_pair_required",
        /// HS-1: a request that names a backend key names another key too, or the backend keys
        /// of two instances.
        BackendSwitchNotAlone => "backend_switch_not_alone",
        /// #429 R-3: `start_emulator` true on an instance whose emulator the Runtime cannot
        /// start, one not bound by discovery (a fixture, a handset, an instance bound by its
        /// port).
        DiscoveryBindingRequired => "discovery_binding_required",
        /// A note, never a refusal: the channel registry is missing or cannot be read.
        RegistryUnreadable => "registry_unreadable",
        /// A note, never a refusal: a rule's `to` that the channel registry does not list.
        ChannelUnknown => "channel_unknown",
        /// A note, never a refusal: a program a registered channel names is not there.
        ChannelProgramMissing => "channel_program_missing",
        /// Workflow #501 S2: an `external_runners` identifier that is not 1 to 32 bytes of `a-z`,
        /// `0-9` and `_`; External runners R1: or an external runner's `kind` that is not.
        RunnerIdInvalid => "runner_id_invalid",
        /// An external runner's `program`, a `path` of its `files` or (External runners E3) its
        /// `describe.file`, that is not absolute; External runners R1: or its `home`, that is not an
        /// absolute path on a drive of this machine without `..`.
        PathNotAbsolute => "path_not_absolute",
        /// An external runner's or one of its files' `sha256`, written, that is not 64 lowercase
        /// hexadecimal digits (one left out is no mistake).
        Sha256Invalid => "sha256_invalid",
        /// An external runner's `device_access` that is not a word the section takes (`lent`;
        /// Workflow #501 P2: and `proxy`).
        DeviceAccessUnknown => "device_access_unknown",
        /// A member an external runner, an entry of its `files`, its `probe` or (External runners
        /// E3) its `describe` does not take
        /// (`work_dir` among them: the Runtime fixes the working directory).
        MemberUnknown => "member_unknown",
        /// An external runner's `probe.level` that is not `off`, `events` or `frames`.
        ProbeLevelUnknown => "probe_level_unknown",
        /// External runners E3: an external runner's `label` that is not one line of 1 to 128
        /// bytes.
        LabelInvalid => "label_invalid",
        /// External runners E3: an external runner's `describe.name` or `describe.version` that is
        /// not a JSON pointer to a member.
        PointerInvalid => "pointer_invalid",
        /// External runners E3: an external runner's `describe.file` that is neither its `program`
        /// nor one of its `files`.
        DescribeFileUnregistered => "describe_file_unregistered",
        /// External runners R1 (since 0.12.194): two external runners are one copy of a program: the
        /// `home` of one is the other's or lies in it, or the program or a file of one lies in the
        /// other's `home`.
        RunnerHomeShared => "runner_home_shared",
        /// External runners R1 (since 0.12.194): two external runners of one `kind` name one
        /// application.
        RunnerKindRepeated => "runner_kind_repeated",
        /// Workflow #526 standby (since 0.12.192): the package an instruction names in
        /// `idle.standby_package` may not be that instance's standby package; the host's refusal
        /// names the rule (`standby_problem`).
        StandbyPackageUnfit => "standby_package_unfit",
        /// A note, never a refusal: an entry of `live_view.display_stream.instances` whose
        /// application is on a handset or is a simulation, which has no emulator.
        EmulatorRequired => "emulator_required",
    }
}

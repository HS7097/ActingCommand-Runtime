// SPDX-License-Identifier: AGPL-3.0-only

//! The Runtime host's outcome codes and locations (Workflow #378). Every entry is listed in
//! the fragment `contracts/outcome-codes/runtime-host.json`; the outcome guard (G1) checks
//! both directions. A2b registers every code and location the host emits that no other
//! registry holds: spellings several owners share are the contract's (`SharedCode`,
//! `ContractLocation`, decision D3), the scheduler's and the host counters' are their own
//! crates'. Every entry added by A2b is pending (B2 settles them).

actingcommand_contract::outcome_codes! {
    /// The Runtime host's codes. The documented entries at the top were registered ahead of
    /// the A2 sweep (Workflow #375, #369, #381, #372), the marked block at the end ahead of
    /// the slices that emit them (Workflow #389 U-0); the rest are A2b's.
    pub enum HostCode {
        /// Error. `ledger-maintenance` refuses a root whose artifact retention is not
        /// settled: on a formal root an eviction intent without its outcome, which only the
        /// next actingd start completes (keys `pending_evictions`; the catalog's `handling`
        /// says to start actingd once); on a Segment root any recorded eviction.
        MaintenanceArtifactMaterialUnavailable => "maintenance_artifact_material_unavailable": error / none,
        /// Warning. A material read found no file for an artifact without an eviction proof
        /// (a frame deleted by hand); the read reports `missing` and nothing is recorded
        /// (keys `artifact_id`, `event_id`, carried by the read request).
        MaterialReadMissing => "material_read_missing": warning / none,
        /// Error. A proposal's report artifact could not be read; the request is refused
        /// and the Runtime keeps running (keys `artifact_id`).
        ProposalReportUnavailable => "proposal_report_unavailable": error / none,
        /// Error. A strategic report's evidence artifact could not be read; the request is
        /// refused and the Runtime keeps running (keys `artifact_id`).
        StrategicEvidenceUnavailable => "strategic_evidence_unavailable": error / none,
        /// Warning. The frame cleaner could not delete a frame for another reason than a
        /// held or absent file; the frame stays and is tried again after a restart (keys
        /// `artifact_id`, `io_kind`, `os_error`).
        FrameRetentionRemoveFailed => "frame_retention_remove_failed": warning / none,
        /// Warning. The frame cleaner could not move a frame into its kept folder for another
        /// reason than a held or absent file, and the frame stays where it is (keys
        /// `artifact_id`, `entry`, `io_kind`, `os_error`).
        FrameRetentionMoveFailed => "frame_retention_move_failed": warning / none,
        /// Warning. A frame moved into its kept folder, but the move counter `kept/.moves`
        /// could not be written, so other processes may find moved frames only at their next
        /// walk of the kept folders, within 60 s; once per process (keys `entry`, `io_kind`,
        /// `os_error`).
        FrameRetentionCounterFailed => "frame_retention_counter_failed": warning / none,
        /// Warning (Workflow #411 A29). The frame cleaner removed or moved a frame but could not
        /// delete its use lock `artifact-use-locks/<name>.lock`; the frame counts as removed or
        /// moved and the lock stays; once per object per process (keys `artifact_id`,
        /// `io_kind`, `os_error`).
        FrameRetentionLockRemoveFailed => "frame_retention_lock_remove_failed": warning / none,
        /// Info. A policy candidate, or its admission, met an instance that a claim holds or
        /// that an eligible claim waits for: the candidate is deferred, or its intent is
        /// rejected at Info, and the driver wakes when a key returns (keys `instance_id`,
        /// `holder_kind`, `count`).
        DispatchInstanceHeld => "dispatch_instance_held": info / none,
        /// Info. A policy admission found the instance's admission guard taken by a keyless
        /// observe or probe for its whole short retry; the intent is rejected at Info and may
        /// run again from `next_eligible_unix_ms` (keys `instance_id`,
        /// `next_eligible_unix_ms`).
        DispatchInstanceContended => "dispatch_instance_contended": info / none,
        /// Info (Workflow #405 D1). The instance has `scheduling.random_delay` enabled, so a
        /// policy candidate that passed every other gate waits its drawn random delay before it
        /// is dispatched: position 9 of the order of deferrals, a waiting gate for the
        /// clock-slot records (keys `instance_id`, `task_id`, `due_at_unix_ms`,
        /// `random_delay_ms`, `next_eligible_unix_ms`).
        DispatchRandomDelayWaiting => "dispatch_random_delay_waiting": info / none,
        /// Info. A policy candidate met an instance in takeover cooldown after an unclean
        /// previous owner; it is deferred with a wake at the cooldown's end (keys
        /// `instance_id`, `next_eligible_unix_ms`).
        DispatchInstanceCooldown => "dispatch_instance_cooldown": info / none,
        /// Warning. A stuck-recovery ladder no longer holds its instance's key at a holding
        /// check: it cancels its continuation, fails the current rung with this reason and
        /// finishes exhausted at warning (keys `instance_id`, `lease_id`).
        RecoveryLadderKeyLost => "recovery_ladder_key_lost": warning / none,
        /// Error. A held or released start stopped before it finished preparing because the
        /// Runtime latched a failure meanwhile. Operation `install_transition`. The latched
        /// failure is the outcome's `caused_by` link in the ledger (ledger revision 3), and the
        /// tokens `cause=<code> cause_operation=<operation>` on the developer line and in the
        /// status fact (Workflow #381 A R3′). A restart may succeed: the watchdog considers a
        /// start (R5′).
        InstallStartupStopped => "install_startup_stopped": error / none,
        // Workflow #434 LAB-6S4a: `held_timeout` and `release_timeout` are retired in 0.12.63 with
        // the five request kinds of LAB-6S4a, which were their only emitters, and so is
        // `install_startup_shut_down`: a shutdown request is answered busy while a start prepares,
        // so the accepted shutdown of a held start was its only cause.
        /// Info. A start found a scheduled run whose dispatch has no outcome and whose lease
        /// has no run-linked `lease.released` (cut between its task terminal and its release,
        /// mid-run, or before its first task event; its lease not transferred, expired or
        /// released without run links), wrote the missing release (effect
        /// `not_performed`) and settles the run once: from its terminal when it has one,
        /// otherwise as interrupted
        /// (`policy_settlement_interrupted`); recorded once, under the run's links (keys
        /// `instance_id`, `lease_id`, `task_id`; the run id is on the record's links).
        PolicySettlementReleaseRecovered => "policy_settlement_release_recovered": info / none,
        /// Warning. After a start's reconciliation, a scheduled dispatch is still without an
        /// outcome (its run's instance is no longer registered, or its lease ended in more than
        /// one way); recorded once per start, under the run's links (keys `instance_id`,
        /// `task_id`, and `lease_id` when the dispatch has one grant; the run id is on the
        /// record's links).
        PolicySettlementDispatchLeftOpen => "policy_settlement_dispatch_left_open": warning / none,
        /// Error. A start could not settle a scheduled run: the host's recovery or the ledger
        /// refused its settlement (keys `failure_code`, the refusal's code when registered, else
        /// its `caused_by` link, and `instance_id`,
        /// `task_id`, `lease_id` when the dispatch has one grant; the run id is on the record's
        /// links). The start carries on: the dispatch stays open, out of the active workloads,
        /// and the run's instance is paused with this code as its reason.
        PolicySettlementDispatchUnsettled => "policy_settlement_dispatch_unsettled": error / none,
        /// Info (UNSET-2, 0.12.51). A start settled a scheduled run whose settlement an earlier
        /// start refused and recorded as `policy_settlement_dispatch_unsettled`: the dispatch is
        /// closed by this start's settlement records. Recorded once, by the start that completed
        /// the settlement (the settling start, or the next one when a stop cut the settling start
        /// between its execution record and its completion), under the run's links (keys
        /// `failure_code`, the earlier refusal's code when registered, else that earlier record
        /// as a `note` link; `operation`, the start's settlement `reconcile_policy_outcomes`;
        /// `instance_id`, `task_id`, and `lease_id` when the dispatch has one grant; the run id
        /// is on the record's links). A stop between the completion and this record leaves it
        /// unwritten; the settlement and the completion are the lasting records.
        PolicySettlementDispatchClosed => "policy_settlement_dispatch_closed": info / none,
        /// Warning (ISO-START-1, 0.12.52; #419). A start did not write one (task, instance)
        /// pair's settlement facts: the store refused one of them for that pair alone, and the
        /// start went on. Recorded once per pair and start, under the instance's links (keys
        /// `task_id`, the catalog task; `instance_id`, the instance alias; `fact_key` and
        /// `observed_at_unix_ms`, the refused record's key and observation; `failure_code`, the
        /// refusal's code, and the refusal as the `caused_by` link, which for
        /// `runtime_fact_stale` carries the stored record's `observed_at_unix_ms`). Any other
        /// refusal than a stale record pauses the instance with this code as its reason.
        PolicySettlementFactsSkipped => "policy_settlement_facts_skipped": warning / none,
        /// Error. An operator emulator restart whose Stop phase was not confirmed; after a
        /// Stop whose readiness wait expired its Start still ran (Workflow #381 B F3). The
        /// request's one failure record (keys `restart_phase`, `stop_result`,
        /// `stop_elapsed_ms`, `start_dispatched`, `device_process_present`, and
        /// `start_elapsed_ms`, `process_started`, `android_started`, `adb_port_present` when
        /// known; `stop_result` only for a token of its vocabulary). The Stop's control
        /// failure (`emulator_control_wait_timeout` or `emulator_control_failed`) is the
        /// outcome's `caused_by` link (ledger revision 3).
        EmulatorRestartStopFailed => "emulator_restart_stop_failed": error / environment_fault,
        /// Error. An operator emulator restart whose Stop phase was confirmed and whose Start
        /// phase failed (Workflow #381 B F4); same keys, `start_elapsed_ms` always present, and
        /// the Start's control failure as the outcome's `caused_by` link.
        EmulatorRestartStartFailed => "emulator_restart_start_failed": error / environment_fault,
        /// Warning. A Stop confirmed by `info` alone because its process listing failed
        /// (Workflow #381 B F2, D6): once per Stop under the request's links, before
        /// `command.validated` (keys `instance_id`, `device_process_present`, and
        /// `stop_elapsed_ms`).
        EmulatorStopProcessUnverified => "emulator_stop_process_unverified": warning / none,
        /// Warning (#411 A38). An emulator control command (`stop` or `start`, an operator's,
        /// a restart's phase or a ladder rung's) passed its bound, and the one status read after
        /// it showed the requested state, so the step counts as done. Recorded once under the
        /// request's links before `command.validated` (keys `instance_id`, `elapsed_ms`, and the
        /// status read's `process_started`, `android_started`, `adb_port_present`); the
        /// command's timeout is its `caused_by` link.
        EmulatorControlTimeoutSettled => "emulator_control_timeout_settled": warning / stability_warning,
        /// Error. A configured emulator start names an alias that is not a registered instance;
        /// the start fails (Workflow #369 S6c; keys `alias`).
        EmulatorAutostartInstanceUnknown => "emulator_autostart_instance_unknown": error / none,
        /// Error. A configured emulator start names a fixture instance, which has no emulator to
        /// start; the start fails (Workflow #369 S6c; keys `alias`).
        EmulatorAutostartRequiresPhysicalInstance => "emulator_autostart_requires_physical_instance": error / none,
        /// Info. The daemon enqueued the autostart claims of the configured instances whose
        /// emulator is stopped (Workflow #369 S6c; keys `count`). A report line. emu-watch: the
        /// emulator watch enqueued one for a configured instance it found stopped (`count` 1,
        /// `alias`, `attempts` this restart's place in the window, `limit_count`), also a
        /// `device_state_observed` record under the instance.
        EmulatorAutostartQueued => "emulator_autostart_queued": info / none,
        /// Info. An autostart claim read internet access from the operating system's
        /// connectivity status (Workflow #369 S6c, P3; keys `alias`, `elapsed_ms`, the wait). A
        /// report line.
        EmulatorAutostartNetworkReady => "emulator_autostart_network_ready": info / none,
        /// Warning. The operating system's connectivity status is unknown; the autostart claim
        /// goes on without waiting (Workflow #369 S6c, P3; keys `alias`, `connectivity_reason`,
        /// and `os_error` when the system gave one). A report line.
        EmulatorAutostartNetworkStatusUnknown => "emulator_autostart_network_status_unknown": warning / none,
        /// Error. No internet access was reported within 600 s: the configured start is refused
        /// with the failure pair under the claim and the claim releases its key (Workflow #369
        /// S6c, P3; keys `alias`, `elapsed_ms`). Also its report line.
        EmulatorAutostartNetworkUnready => "emulator_autostart_network_unready": error / environment_fault,
        // #503 MEM begin: the start gate of the automatic emulator starts (register §1.556).
        /// Warning (#503 MEM). Automatic emulator starts are held: the host's available commit is
        /// below `emulator_control.start_commit_reserve_bytes`. Once per short episode, host-wide,
        /// for the instance first in line (keys `alias`, `commit_available_bytes`,
        /// `commit_limit_bytes`, `commit_reserve_bytes`, `idle_action` for an idle wake; #503
        /// MEM-4: `commit_ramp_reserve_bytes` and `commit_ramp_count`, the share of the emulators
        /// just started, while it is not 0). A `runtime.failed` record under the instance's links
        /// and its report line.
        EmulatorAutostartCommitShort => "emulator_autostart_commit_short": warning / none,
        /// Info (#503 MEM). The host's available commit is back at or above the reserve and the
        /// held automatic start goes on (keys `alias`, `elapsed_ms` since the episode began,
        /// `commit_available_bytes`, `commit_limit_bytes`, `commit_reserve_bytes`; #503 MEM-4: the
        /// share as on the short line). A `runtime.failed` record under the instance's links and
        /// its report line.
        EmulatorAutostartCommitReady => "emulator_autostart_commit_ready": info / none,
        /// Warning (#503 MEM). The host's commit could not be read; the automatic start goes on
        /// without the headroom check. Once per failing streak (keys `alias`, `failure_code` the
        /// read's code, `commit_reserve_bytes`). A `runtime.failed` record under the instance's
        /// links and its report line.
        EmulatorAutostartCommitUnknown => "emulator_autostart_commit_unknown": warning / none,
        // #503 MEM end
        // #503 MEM-5 begin: the physical memory an automatic emulator start waits for
        // (`contracts/emulator-control.md`, "Physical memory").
        /// Warning (#503 MEM-5). Automatic emulator starts are put off: the host's available
        /// physical memory is below `emulator_control.start_memory_reserve_bytes`, for at most
        /// `emulator_control.start_memory_wait_ms` for each start. Once per short episode,
        /// host-wide, for the instance first in line (keys `alias`, `memory_available_bytes`,
        /// `memory_total_bytes`, `memory_reserve_bytes`, `idle_action` for an idle wake). A
        /// `runtime.failed` record under the instance's links and its report line.
        EmulatorAutostartMemoryShort => "emulator_autostart_memory_short": warning / none,
        /// Info (#503 MEM-5). The host's available physical memory is back at or above the reserve
        /// and the automatic start put off goes on (keys `alias`, `elapsed_ms` since the episode
        /// began, `memory_available_bytes`, `memory_total_bytes`, `memory_reserve_bytes`). A
        /// `runtime.failed` record under the instance's links and its report line.
        EmulatorAutostartMemoryReady => "emulator_autostart_memory_ready": info / none,
        /// Warning (#503 MEM-5). The host's available physical memory stayed below the reserve for
        /// `emulator_control.start_memory_wait_ms` and the automatic start put off goes on all the
        /// same (keys `alias`, `elapsed_ms` since the memory first held this start,
        /// `memory_available_bytes`, `memory_total_bytes`, `memory_reserve_bytes`). A
        /// `runtime.failed` record under the instance's links and its report line.
        EmulatorAutostartMemoryWaitedOut => "emulator_autostart_memory_waited_out": warning / none,
        // #503 MEM-5 end
        // #503 MEM-R begin: relief below the start gate (register §1.561).
        /// Warning (#503 MEM-R). The host's available commit stayed below the relief line in
        /// effect for the confirm time, and the Runtime stopped the emulator of an instance that
        /// ran nothing, by the idle plan's stop (keys `alias`, `commit_available_bytes`,
        /// `commit_limit_bytes`, `commit_relief_bytes`, `relief_cause`; since 0.12.195 `always_on`
        /// there says that the instance's idle action keeps its emulator on and that relief stopped it
        /// as its last resort). A `runtime.failed` record under the instance's links and its report
        /// line, after the stop.
        EmulatorStoppedCommitShort => "emulator_stopped_commit_short": warning / none,
        /// Warning (#503 MEM-R). The host's available commit stayed below the relief line in
        /// effect for the confirm time and no emulator could be stopped: each one on runs or is
        /// held (keys `commit_available_bytes`, `commit_limit_bytes`, `commit_relief_bytes`).
        /// Once per episode, a `runtime.failed` record under the system links and its report line.
        EmulatorReliefUnavailable => "emulator_relief_unavailable": warning / none,
        /// Info (#503 MEM-R). The available commit is back at or above the relief line: the
        /// episode that told a person ends (keys `elapsed_ms` since the episode began,
        /// `commit_available_bytes`, `commit_limit_bytes`, `commit_relief_bytes`). Once per
        /// episode, a `runtime.failed` record under the system links and its report line.
        EmulatorReliefEnded => "emulator_relief_ended": info / none,
        // #503 MEM-R end
        // #503 MEM-3 begin: the ladder's emulator-restart rung asks the start gate (register
        // §1.573).
        /// Warning (#503 MEM-3). The start gate held the Start of the recovery ladder's
        /// emulator-restart rung: the host's available commit is below
        /// `emulator_control.start_commit_reserve_bytes` (keys `commit_available_bytes`,
        /// `commit_limit_bytes`, `commit_reserve_bytes`; #503 MEM-4: plus the share of the
        /// emulators just started, `commit_ramp_reserve_bytes` and `commit_ramp_count`, while it is
        /// not 0). The cause of the rung's
        /// `recovery_ladder_interrupted` (the instance sleeps until its idle wake), or of its
        /// `recovery_rung_skipped_start_held` (it stopped nothing).
        RecoveryEmulatorStartCommitShort => "recovery_emulator_start_commit_short": warning / none,
        /// Info (#503 MEM-3). The start gate held the Start of the recovery ladder's
        /// emulator-restart rung: another automatic emulator start holds the start turn, or
        /// `emulator_control.start_spacing_ms` has not passed since the latest emulator Start
        /// (`retry_after_ms`, what is left of it, when the spacing held it). The cause of the rung's
        /// `recovery_ladder_interrupted`, or of its `recovery_rung_skipped_start_held`.
        RecoveryEmulatorStartBehindAnother => "recovery_emulator_start_behind_another": info / none,
        /// Info (#503 MEM-3). The recovery ladder's emulator-restart rung, on an instance its idle
        /// wake could not bring back, was skipped before its Stop: the start gate would hold its
        /// Start (`caused_by` what held it); nothing was stopped (the rung's
        /// `recovery_rung_finished` outcome, `skipped`).
        RecoveryRungSkippedStartHeld => "recovery_rung_skipped_start_held": info / none,
        /// Warning (#503 MEM-3 fix round 1). The start gate held the Start of the recovery
        /// ladder's emulator-restart rung after its Stop, and the idle planner would not take
        /// the stopped instance, so the rung starts the emulator all the same (keys `alias`;
        /// `caused_by` what held the Start). A `runtime.failed` record under the instance.
        RecoveryEmulatorStartHandOffRefused => "recovery_emulator_start_hand_off_refused": warning / none,
        /// Info (EMU-HANG H3, since 0.12.139; the coordinator's rulings of 12-06). The start gate
        /// let the recovery ladder's emulator-restart rung of an instance its idle wake cannot
        /// bring back go on before its Stop only because it counted the commit that Stop frees:
        /// the emulator read running, and the available commit plus
        /// `emulator_control.start_ramp_reserve_bytes` reached the reserve (keys `alias`,
        /// `commit_available_bytes`, `commit_limit_bytes`, `commit_reserve_bytes`,
        /// `commit_stop_credit_bytes`; the share of the emulators just started,
        /// `commit_ramp_reserve_bytes` and `commit_ramp_count`, while it is not 0). A
        /// `runtime.failed` record under the instance and its report line.
        RecoveryEmulatorStartStopCredited => "recovery_emulator_start_stop_credited": info / none,
        // #503 MEM-3 end
        // Workflow #511 HOSTDESK-2 begin: where the emulator host program runs, read at a start
        // decision (`contracts/emulator-control.md`, "Where the emulator host runs").
        /// Warning (Workflow #511 HOSTDESK-2). Automatic emulator starts are held: the emulators'
        /// windows are on two desktops or more, or a service of the emulators runs twice (keys
        /// `alias` of the start first in line, `emulators` one record per running emulator with
        /// its `desktop` and its `instance_index`, `service_duplicated`). Once per episode and
        /// danger state, host-wide; a `runtime.failed` record under the instance and its report
        /// line. The cause of the recovery rung's skip when the rung asked.
        EmulatorAutostartHostSplit => "emulator_autostart_host_split": warning / none,
        /// Warning (Workflow #511 HOSTDESK-2). Automatic emulator starts are held: every running
        /// emulator's window is on one desktop and an emulator started now would land on another
        /// (`landing_desktop`; keys `alias`, `emulators`, `landing_desktop`). Once per episode and
        /// danger state, host-wide; a `runtime.failed` record under the instance and its report
        /// line. The cause of the recovery rung's skip when the rung asked.
        EmulatorAutostartHostMisplaced => "emulator_autostart_host_misplaced": warning / none,
        /// Info (Workflow #511 HOSTDESK-2). The danger state is gone and a held automatic start
        /// goes on (keys `alias`, `elapsed_ms` since the episode began). A `runtime.failed` record
        /// under the instance and its report line.
        EmulatorAutostartHostClear => "emulator_autostart_host_clear": info / none,
        /// Error (Workflow #511 HOSTDESK-2). A person's, an agent's or the Lab's emulator start or
        /// restart is refused before anything is driven: the emulators' windows are on two
        /// desktops or more, or a service of the emulators runs twice (keys `alias`, `emulators`,
        /// `service_duplicated`).
        EmulatorControlHostSplit => "emulator_control_host_split": error / none,
        /// Error (Workflow #511 HOSTDESK-2). A person's, an agent's or the Lab's emulator start or
        /// restart is refused before anything is driven: every running emulator's window is on
        /// one desktop and the emulator would land on another (keys `alias`, `emulators`,
        /// `landing_desktop`).
        EmulatorControlHostMisplaced => "emulator_control_host_misplaced": error / none,
        /// Warning (Workflow #511 HOSTDESK-2). A start decision's read could not tell where the
        /// emulator host program runs; nothing is held for it (keys `alias`,
        /// `placement_unreadable`, `desktop`, `os_error`). Once per change of what the reads find,
        /// host-wide; a `runtime.failed` record under the instance.
        EmulatorHostUnreadable => "emulator_host_unreadable": warning / none,
        // Workflow #511 HOSTDESK-2 end
        // Workflow #511 HOSTDESK-3 begin: the Runtime places the emulator host program on the
        // desktop `emulator_host.next_start` names, at a start decision, never holding the start.
        /// Info (Workflow #511 HOSTDESK-3). The emulator host program did not run and the Runtime
        /// started it on the setting's desktop, where it was seen (keys `alias`, `desktop`, `pid`,
        /// `elapsed_ms`). A `runtime.failed` record under the instance; an automatic start's also
        /// its report line.
        EmulatorHostStarted => "emulator_host_started": info / none,
        /// Info (Workflow #511 HOSTDESK-3). The emulator host program ran on another desktop
        /// while no emulator ran; the Runtime ended it and started it again on the setting's
        /// desktop with its own arguments, where it was seen (keys `alias`, `desktop`, `pid`,
        /// `replaced_pid`, `count` of its helpers ended, `remaining_count` of those that could not
        /// be, `elapsed_ms`). A `runtime.failed` record under the instance; an automatic start's
        /// also its report line.
        EmulatorHostReplaced => "emulator_host_replaced": info / none,
        /// Warning (Workflow #511 HOSTDESK-3). A placement of the emulator host program failed at
        /// one step (keys `alias`, `desktop`, `placement_failure`, `os_error`, `pid` of the one
        /// started, `replaced_pid` of the one ended); the start goes on. A `runtime.failed` record
        /// under the instance; an automatic start's also its report line.
        EmulatorHostPlacementFailed => "emulator_host_placement_failed": warning / none,
        /// Warning (Workflow #511 HOSTDESK-3). The Runtime's job lets no child leave it, or that
        /// could not be read, so the emulator host program was not started (keys `alias`,
        /// `desktop`, `os_error`, `replaced_pid` when one was ended first); the start goes on. A
        /// `runtime.failed` record under the instance; an automatic start's also its report line.
        EmulatorHostBreakawayRefused => "emulator_host_breakaway_refused": warning / none,
        /// Info (Workflow #511 HOSTDESK-3). A placement was due while the emulator host program's
        /// updater runs, so nothing was done (keys `alias`, `desktop`, `pid` of the updater); the
        /// start goes on, the next start decision looks again. A `runtime.failed` record under the
        /// instance; an automatic start's also its report line.
        EmulatorHostUpdaterRunning => "emulator_host_updater_running": info / none,
        /// Info (Workflow #511 HOSTDESK-3). A placement was due within
        /// `emulator_host.placement_spacing_ms` of the latest attempt, so nothing was done (keys
        /// `alias`, `desktop`, `retry_after_ms`); the start goes on. A `runtime.failed` record
        /// under the instance; an automatic start's also its report line.
        EmulatorHostPlacementSpaced => "emulator_host_placement_spaced": info / none,
        // Workflow #511 HOSTDESK-3 end
        /// Warning (Workflow #511 HOSTDESK-HELD). A placement of the emulator host program was
        /// due before a start and the process table held it, so nothing was done (keys `alias`,
        /// `desktop`, `placement_hold`, `host_desktop` when the host program runs,
        /// `running_images`); the start goes on. Once per word within
        /// `emulator_host.placement_spacing_ms`, host-wide. A `runtime.failed` record under the
        /// instance; an automatic start's also its report line.
        EmulatorHostPlacementHeld => "emulator_host_placement_held": warning / none,
        /// Info. A configured start was performed and the connection preparation after it passed
        /// (Workflow #369 S6c; keys `alias`). A report line.
        EmulatorAutostartStarted => "emulator_autostart_started": info / none,
        /// Warning. A configured start was performed, but the connection preparation after it did
        /// not pass; the ladder it admitted holds the key (Workflow #369 S6c; keys `alias`). A
        /// report line.
        EmulatorAutostartPreparationFailed => "emulator_autostart_preparation_failed": warning / none,
        /// Error. A configured start ended without its emulator started: its failure (a refused
        /// claim, a refused renewal, a failed control) is the `caused_by` link, recorded where it
        /// happened (Workflow #369 S6c; keys `alias`). A report line.
        EmulatorAutostartFailed => "emulator_autostart_failed": error / none,
        /// Info. An operator emulator control waits on the instance: the autostart claim releases
        /// its key before its Start, with no failure pair (Workflow #369 S6c; keys `alias`). A
        /// report line.
        EmulatorAutostartSuperseded => "emulator_autostart_superseded": info / none,
        /// Info. The instance already runs when its autostart claim holds the key: the claim
        /// ends without action (Workflow #369 S6c; keys `alias`). emu-watch: for the watch's
        /// claim, the status read just before its Start found the emulator process running. A
        /// report line. WATCH-P (0.12.32): with `skip_reason` `instance_paused`, the watch
        /// requested no restart or recognition (`watch_kind`) for an instance its own pause holds.
        /// PAUSE-AUTO (0.12.34): with `skip_reason` and no `watch_kind`, the daemon start
        /// requested no configured start, or its claim met the pause on its key and started
        /// nothing; with `idle_action` `stop_emulator` too, IDLE-1's wake was not queued, or its
        /// claim so ended; with `watch_kind`, also a watch restart or recognition claim requested
        /// before the pause so ended.
        EmulatorAutostartSkipped => "emulator_autostart_skipped": info / none,
        /// Info (EMU-HANG H4, since 0.12.139; the coordinator's rulings of 12-06). An autostart
        /// claim's recognition of a running emulator (EMU-BIND: `watch_kind` `recognize`) ran on its
        /// key and the self-check after it passed: the reported port is bound and the instance
        /// prepared (keys `alias`, `watch_kind`). A report line. Until 0.12.139 this was
        /// `emulator_autostart_skipped`, which now keeps only "not needed any more" and "held".
        EmulatorAutostartRecognized => "emulator_autostart_recognized": info / none,
        /// Info. A drain or a shutdown ended the autostart claim before its Start; it releases
        /// its key (Workflow #369 S6c; keys `alias`). A report line.
        EmulatorAutostartInterrupted => "emulator_autostart_interrupted": info / none,
        /// Warning. A persistent gate (a budget, a closed activity window, a task paused by
        /// failure suspension, or the configuration) refused a due clock slot; recorded once
        /// per (task, instance, occurrence) as a `goal_missed` planning signal (keys `task_id`,
        /// `alias`, `gate_code`, `occurrence_unix_ms`, and `budget_dimension`,
        /// `window_end_unix_ms`, `next_eligible_unix_ms`, `next_occurrence_unix_ms` when known;
        /// Workflow #372 K2).
        ClockSlotRefused => "clock_slot_refused": warning / none,
        /// Info. A transient gate held a due clock slot back: a control gate (an operator pause;
        /// Workflow #429 R-7a2: a #403 fence) at first sight, a queue wait or an unavailable
        /// instance only once the pair's activity window has closed; recorded once per (task,
        /// instance, occurrence) as a `goal_missed` planning signal (same keys as
        /// `clock_slot_refused`; Workflow #372 K2).
        ClockSlotDeferred => "clock_slot_deferred": info / none,
        /// Info. A selected dispatch serves a clock occurrence from before its activity window
        /// opened; recorded once at the first cycle that selects it, as a `goal_missed`
        /// planning signal (keys `task_id`, `alias`, `occurrence_unix_ms`,
        /// `window_start_unix_ms`, and `next_occurrence_unix_ms`, `first_run` when known;
        /// Workflow #372 K2).
        ClockSlotOwed => "clock_slot_owed": info / none,
        /// Info. An unserved clock occurrence whose clock has `missed: skip_after` lost its
        /// grace and was skipped, while the pair would have come due; recorded once per (task,
        /// instance, occurrence) as a `goal_missed` planning signal (keys `task_id`, `alias`,
        /// `occurrence_unix_ms`, `grace_ms`, and `next_occurrence_unix_ms` when known; Workflow
        /// #372 K4).
        ClockSlotExpired => "clock_slot_expired": info / none,
        /// Warning. An unserved clock occurrence was absorbed by a later occurrence of the
        /// pair's clocks with no other record of it, while the pair would have come due;
        /// recorded once per (task, instance, occurrence) as a `goal_missed` planning signal
        /// (keys `task_id`, `alias`, `occurrence_unix_ms`, `next_occurrence_unix_ms`; Workflow
        /// #372 K4).
        ClockSlotSuperseded => "clock_slot_superseded": warning / none,
        // INST-1 (Workflow #390) begin
        // Workflow #434 LAB-6S4a: `install_preparation_instance_unavailable` is retired in 0.12.63
        // with the five request kinds of LAB-6S4a, which were their only emitters.
        // INST-1 (Workflow #390) end
        // Workflow #403 begin
        /// Error. An unconfirmed close of one instance's own resources fenced that instance
        /// instead of the whole Runtime: no new dispatch, its key goes to the recovery ladder
        /// only, and a person after an unproven ladder. One `runtime.failed` record when
        /// fenced (keys `instance_id`; `caused_by` the unconfirmed failure); also the code of
        /// the non-fatal failure of the work that met it and of a refusal while fenced.
        InstanceResourcesFenced => "instance_resources_fenced": error / environment_fault,
        /// Info. A preparation of a fenced instance passed its self-check after the unconfirmed
        /// close, which proves the close: the fence is lifted and the instance schedules again.
        /// One `resource_fence_lifted` lifecycle record (keys `instance_id`).
        InstanceResourcesFenceLifted => "instance_resources_fence_lifted": info / none,
        /// Info. A resource fence's ladder skipped a rung that cannot prove the close (the
        /// rung's `recovery_rung_finished` outcome).
        RecoveryRungSkippedResourceFence => "recovery_rung_skipped_resource_fence": info / none,
        /// Warning (#411 A38). A fenced instance began to wait for a person: its ladder ended
        /// without proving the close, none could start, or manual work met the fence. One
        /// `runtime.failed` record under the instance's links (keys `instance_id`,
        /// `failure_code` the fence's cause, `limit_count` the most rechecks, `retry_after_ms`
        /// their interval, `next_occurrence_unix_ms` the first one's time while rechecks are on).
        InstanceResourcesFenceAwaitingPerson => "instance_resources_fence_awaiting_person": warning / none,
        /// Warning (#411 A38). A periodic self-check of a fenced instance that waits for a
        /// person failed; the instance stays fenced and waiting. One `runtime.failed` record per
        /// failed recheck (keys `instance_id`, `attempts` its number, `limit_count`,
        /// `failure_code` the self-check's failure, `next_occurrence_unix_ms` the next one's
        /// time, absent after the last).
        InstanceResourcesFenceRecheckFailed => "instance_resources_fence_recheck_failed": warning / none,
        /// Info (#411 A38). A periodic self-check of a fenced instance that waited for a person
        /// passed: the fence is lifted as a person's self-check lifts it and the instance
        /// schedules again. The outcome of that lift's `resource_fence_lifted` record (keys
        /// `instance_id`, `attempts` the passing recheck's number, `limit_count`).
        InstanceResourcesFenceRecheckPassed => "instance_resources_fence_recheck_passed": info / none,
        // Workflow #403 end
        // Workflow #489 AVAIL-1 begin: an instance its device self-check made unavailable is
        // probed again.
        /// Warning (Workflow #489 AVAIL-1). A probe of an instance its device self-check made
        /// unavailable (its device self-check only) did not pass; the instance stays unavailable.
        /// One `runtime.failed` record per probe (keys `instance_id`, `attempts` the probe's
        /// number, `failure_code` the self-check's failure or the refusal of its claim,
        /// `next_occurrence_unix_ms` the next probe's time).
        InstanceUnavailableProbeFailed => "instance_unavailable_probe_failed": warning / none,
        /// Info (Workflow #489 AVAIL-1). A probe of an instance its device self-check made
        /// unavailable passed: the instance is available to the scheduler again. One
        /// `runtime.failed` record (keys `instance_id`, `attempts` the probe's number,
        /// `elapsed_ms` how long it was unavailable, `failure_code` the cause it had).
        InstanceUnavailableProbePassed => "instance_unavailable_probe_passed": info / none,
        /// Warning (Workflow #489 AVAIL-1). An instance stayed unavailable by its device self-check
        /// for `scheduling.unavailable_probe.attention_after_ms`: a person is told, once per
        /// unavailability (keys `instance_id`, `elapsed_ms`, `limit_ms` the configured time,
        /// `attempts` the probes so far, `failure_code` its cause, `next_occurrence_unix_ms` the
        /// next probe's time).
        InstanceUnavailableAwaitingPerson => "instance_unavailable_awaiting_person": warning / none,
        // Workflow #489 AVAIL-1 end
        // Workflow #490 ENTRY-A begin: a run that failed at its entry blocks its instance.
        /// Info (Workflow #490 ENTRY-A). The candidate's instance is entry-blocked: a scheduled run
        /// there failed at its entry (its main package executed no step, its failure's class
        /// `pack_logic_mismatch`), and since then no recovery and no run of the instance
        /// succeeded, no resume lifted a pause of it, and no blackout covered it and no fence took
        /// it. Every candidate of the instance but a store update package's task is deferred with
        /// no wake of its own, the fact refresh naming it as its gate (keys `instance_id`,
        /// `task_id` and `decision_id` of the run that blocked it, `failure_code` its failure,
        /// `observed_at_unix_ms` when it was blocked).
        InstanceEntryBlocked => "instance_entry_blocked": info / none,
        /// Warning (Workflow #490 ENTRY-A). An entry-blocked instance waits for a person, once per
        /// stretch of blocks with nothing let in between them: the stretch lasted
        /// `scheduling.unavailable_probe.attention_after_ms` (`elapsed_ms`, `limit_ms`), whatever
        /// holds it, while no pause, fence or idle stop owns the instance (keys `instance_id`,
        /// `task_id`, `decision_id`, `failure_code`, `observed_at_unix_ms` as above).
        InstanceEntryBlockedAwaitingPerson => "instance_entry_blocked_awaiting_person": warning / none,
        /// Warning (Workflow #490 ENTRY-A). One of an entry-blocked instance's own recoveries ended
        /// without recovering (`entry_recovery_end`: its ladder exhausted, the game's update
        /// dialog ended a rung's run, its worker panicked, its worker's payload ended with an
        /// error the worker contained; `trigger_rule` the trigger item it was admitted under): the
        /// instance stays blocked, once per block; after an exhausted climb the block climbs again
        /// by itself (`next_occurrence_unix_ms` its earliest time), after the update dialog no
        /// climb again in the stretch, after a panicked or failed worker none in the block (keys
        /// as above).
        InstanceEntryBlockedRecoveryFailed => "instance_entry_blocked_recovery_failed": warning / none,
        /// Info (Workflow #490 ENTRY-A fix round 4, ruling 2). The candidate's task failed at its
        /// entry on its instance `count` times in a row in its activity window, the latest
        /// (`decision_id`, `failure_code`, settled at `observed_at_unix_ms`) less than
        /// `scheduling.unavailable_probe`'s interval for `count` before now, counted from the end
        /// of the block it set and of any later block of the instance (from its settlement until a
        /// block ends): it is not dispatched there
        /// before `next_eligible_unix_ms` (never after the window's end), when it wakes; the fact
        /// refresh names it as its gate (keys `instance_id`, `task_id` as well). Fix round 5: past
        /// `max_interval_ms` one more `first_interval_ms` per further failure in a row, and a
        /// scheduled run let in on the instance ends the wait at once.
        InstanceEntryTaskWaiting => "instance_entry_task_waiting": info / none,
        /// Info (Workflow #490 ENTRY-A fix round 4, ruling 3). The candidate's task is set aside on
        /// its instance until its activity window ends (`window_end_unix_ms`), when it wakes: in
        /// that window `count` of its failures at the entry came although the instance had let
        /// another scheduled run in since its previous one, reaching its rule's
        /// `escalation_threshold` (`limit_count`); its latest `decision_id`, `failure_code`,
        /// `observed_at_unix_ms` (keys `instance_id`, `task_id` as well). The fact refresh names it
        /// as its gate.
        InstanceEntryTaskSetAside => "instance_entry_task_set_aside": info / none,
        /// Warning (Workflow #490 ENTRY-A fix round 4, ruling 3). A person is told, once per task,
        /// instance and window (and again when it is set aside again after a release, by a
        /// catalogue that binds its task otherwise or a changed package of its game, SETASIDE-KEEP,
        /// or after a Runtime start cleared the counts; fix round 5, ruling 6), that a task is
        /// set aside on its instance until its activity window ends
        /// (`window_end_unix_ms`): `count` of its failures at the entry in that window came
        /// although the instance had let another scheduled run in since its previous one, which
        /// reached its rule's `escalation_threshold` (`limit_count`); keys `instance_id`, `task_id`,
        /// `decision_id`, `failure_code`, `observed_at_unix_ms` of the failure that reached it.
        InstanceEntryTaskSetAsideReported => "instance_entry_task_set_aside_reported": warning / none,
        /// Warning (Workflow #490 ENTRY-A, the owner's ruling of 12-08, E5; since 0.12.144). A
        /// task has failed at its entry on its instance `count` times in a row with no run let in
        /// on the instance since the first, for `scheduling.unavailable_probe.attention_after_ms`
        /// (`elapsed_ms` from the first, `limit_ms`), the latest blocking nothing: a person is told
        /// once per such series; the task is still tried at its intervals (keys `instance_id`,
        /// `task_id`, `decision_id`, `failure_code`, `observed_at_unix_ms` of the latest).
        InstanceEntryTaskFailingAwaitingPerson => "instance_entry_task_failing_awaiting_person": warning / none,
        /// Info (Workflow #490 ENTRY-A fix round 4, ruling 4). An entry-blocked instance's ladder
        /// did not run its emulator restart rung: a ladder of the instance's stretch of entry
        /// blocks (blocks with no run let in between them) has run that rung already, and the
        /// emulator is restarted at most once in a stretch (the rung's `recovery_rung_finished`
        /// outcome, `skipped`; the climb's plan lists the rung pending, as a plan drill's does).
        RecoveryRungSkippedEmulatorRestartedInStretch => "recovery_rung_skipped_emulator_restarted_in_stretch": info / none,
        // Workflow #490 ENTRY-A end
        // #503 PACE begin: a pair whose scheduled runs keep failing waits between its dispatches.
        /// Info (#503 PACE). The candidate's task failed on its instance `count` times in a row
        /// in its activity window (failures with no condition that left it unpaused), the latest
        /// (`decision_id`, `failure_code`, settled at `observed_at_unix_ms`) less than
        /// `scheduling.unavailable_probe`'s interval for `count` − 1 before now: it is not
        /// dispatched there before `next_eligible_unix_ms` (never after the window's end), when it
        /// wakes; the fact refresh names it as its gate (keys `instance_id`, `task_id` as well).
        /// The settlement of each failure that sets such a wait writes it once too, as a
        /// `runtime.failed` record under the instance with the same keys; no evaluation does.
        InstanceTaskFailureWaiting => "instance_task_failure_waiting": info / none,
        /// Info (#503 PACE). The candidate's task is set aside on its instance until its activity
        /// window ends (`window_end_unix_ms`), when it wakes: in that window `count` of its
        /// failures in a row, each setting `scheduling.unavailable_probe`'s longest interval as
        /// its wait (fix round 2), came although another scheduled run had succeeded on the
        /// instance since its previous one, reaching its rule's `escalation_threshold`
        /// (`limit_count`); its latest `decision_id`, `failure_code`, `observed_at_unix_ms` (keys
        /// `instance_id`, `task_id` as well). The fact refresh names it as its gate.
        InstanceTaskFailureSetAside => "instance_task_failure_set_aside": info / none,
        /// Warning (#503 PACE). A person is told, once per task, instance and window (and again
        /// when it is set aside again after a release, by a catalogue that binds its task
        /// otherwise or a changed package of its game, SETASIDE-KEEP, by the registration of the
        /// external runner its latest failure missed, External runners E4, or after a store update
        /// task's success on the instance or a Runtime start cleared the counts), that a task is
        /// set aside on its instance until its activity window ends
        /// (`window_end_unix_ms`): `count` of its failures in a row in that window, each setting
        /// the longest interval as its wait (fix round 2), came although another scheduled run had
        /// succeeded on the instance since its previous one, which reached its rule's
        /// `escalation_threshold` (`limit_count`); keys `instance_id`, `task_id`, `decision_id`,
        /// `failure_code`, `observed_at_unix_ms` of the failure that reached it.
        InstanceTaskFailureSetAsideReported => "instance_task_failure_set_aside_reported": warning / none,
        // #503 PACE end
        // Workflow #387 D1c begin
        /// Info. A ladder skipped a rung before the start rung its trigger item names (the
        /// rung's `recovery_rung_finished` outcome; M387 §4.1).
        RecoveryRungSkippedBeforeStartRung => "recovery_rung_skipped_before_start_rung": info / none,
        /// Info. A ladder skipped a rung whose entry the device-state gate holds (a locked
        /// screen, heat, a low battery, a device in use; the rung's `recovery_rung_finished`
        /// outcome). The skip reason is registered with D1c (M398 §6.4); RD-5 emits it.
        RecoveryRungSkippedDeviceNotReady => "recovery_rung_skipped_device_not_ready": info / none,
        /// Error. A run's navigation recovery chain ran out without reaching its entry page (keys
        /// `count`, the steps run; caused by the last locate's code; Workflow #373 M-373 §5, §9).
        /// Registered with D1c for its default trigger item `navigation_exhausted` (M-373 §15
        /// ruling 1); NAV-5 emits it.
        ContainedTaskNavigationRecoveryExhausted => "contained_task_navigation_recovery_exhausted": error / pack_logic_mismatch,
        // Workflow #387 D1c end
        // #411 B37 (A35-S1) begin: a busy end and the ladder's busy hold.
        /// Info (#411 B37). A rung's package run completed on a mapping its package marks
        /// `busy`: the instance still shows an activity in progress, so the rung did not recover
        /// it (the rung's `recovery_rung_finished` outcome, `failed`; keys `outcome_key`,
        /// `page_id`, `held_ms` since the climb's first busy end, `limit_ms` the configured hold,
        /// `retry_after_ms` the wait before the return-home rung runs again, absent when the hold
        /// ends).
        RecoveryRungBusyOutcome => "recovery_rung_busy_outcome": info / planned_stop,
        /// Warning (#411 B37). A climb's busy hold reached `recovery_ladder.busy.outcome.max_wait_ms`
        /// under `on_exhausted = stop`: the ladder ended without a restart (the
        /// `recovery_ladder_finished` outcome, `exhausted`; keys `held_ms`, `limit_ms`; caused by
        /// the last busy rung's outcome). #411 A35 (A35-S2): the screen hold's limit,
        /// `busy.screen.max_wait_ms` under `busy.screen.on_exhausted = stop`, ends the same way,
        /// caused by the last `recovery_rung_screen_changing`.
        RecoveryLadderHoldExhausted => "recovery_ladder_hold_exhausted": warning / planned_stop,
        // #411 B37 (A35-S1) end
        // #411 A35 (A35-S2) begin: the settle gate after a return-home failure.
        /// Info (#411 A35). A return-home rung failed with a code whose ladder class
        /// `recovery_ladder.busy.screen.classes` lists, and the ladder's read-only probe found the
        /// screen still changing, so the ladder holds instead of climbing on (the rung's
        /// `recovery_rung_finished` outcome, `failed`; keys `count` the frames probed,
        /// `score_milli` the largest frame change between two consecutive ones, `held_ms` since
        /// the climb's first "changing" verdict, `limit_ms` the configured hold, `retry_after_ms`
        /// the wait before the next probe, absent when the hold ends; caused by the run's code).
        RecoveryRungScreenChanging => "recovery_rung_screen_changing": info / planned_stop,
        // #411 A35 (A35-S2) end
        /// Info (Workflow #437 LADDER-FRONT, since 0.12.205). A ladder skipped the return-home rung
        /// of a member of a device group of several: the member's own application was not in front
        /// of the device when it was read before its package (another application or the home
        /// screen, or no answer where the ladder did not know it in front), so the package was not
        /// run and nothing was pressed (the rung's `recovery_rung_finished` outcome, `skipped`; the
        /// cause of a climb's `recovery_ladder_exhausted` when no rung ran after it). Caused by
        /// `application_foreground_unknown` when the device did not say what was in front; without a
        /// cause it said that another application or the home screen was.
        RecoveryRungSkippedNotInFront => "recovery_rung_skipped_not_in_front": info / none,
        // Workflow #390 DRILL-1 begin: a person's drill of an instance's ladder.
        /// Info. The trigger of a drill's ladder: a person asked for it (`DrillRecoveryLadder`);
        /// its `recovery_ladder_started` names it as the trigger's `failure_code`, stage `drill`.
        RecoveryLadderDrillRequested => "recovery_ladder_drill_requested": info / none,
        /// Info. A plan drill did not run a rung the ladder would have run: it never acts on the
        /// device (the rung's `recovery_rung_finished` outcome).
        RecoveryRungSkippedDrillPlan => "recovery_rung_skipped_drill_plan": info / none,
        /// Error. A drill was refused: stuck recovery is off for the instance, so no ladder
        /// starts on it (the command's `command.rejected` and the receipt).
        RecoveryLadderDrillDisabled => "recovery_ladder_drill_disabled": error / none,
        /// Error. A message to a registered channel failed (Workflow #432 AGT-1b;
        /// `contracts/agent-wake.md`): `agent_delivery_state` says how it ended and
        /// `agent_delivery_problem` why, or the worker's own iteration failed. It carries no
        /// instance link and no client text, and only its operation fails.
        AgentWakeDeliveryFailed => "agent_wake_delivery_failed": error / none,
        /// Error. A message does not fit `agent_wake.summary.max_chars` with its header, kind word
        /// and path, none of which is ever cut: the limit was set below the channel's floor while
        /// the Runtime ran. The row ends `failed` and nothing is sent.
        AgentWakeMessageTooLong => "agent_wake_message_too_long": error / none,
        /// Error. A channel the readable registry does not list: an `AgentWakeTest` is refused, a
        /// row ends `failed`.
        AgentWakeChannelUnknown => "agent_wake_channel_unknown": error / none,
        /// Error. `AgentWakeTest` while the `agent_wake` section is absent or `enabled` is false.
        AgentWakeDisabled => "agent_wake_disabled": error / none,
        /// Warning. A rule's `daily_cap` or `agent_wake.budget.daily_cap` is used up for the
        /// host's local day (Workflow #432 AGT-2): said once, by the wake that filled it, and no
        /// wake of that rule (or of any rule) is made again until the next local day. `config_key`
        /// names the cap, `label` the rule, `limit_count` the cap's value. No instance link.
        AgentBudgetExhausted => "agent_budget_exhausted": warning / none,
        /// Warning (since 0.12.205; `contracts/agent-wake.md`, "What went wrong, by kind"). The
        /// Runtime started after one that never closed (this start's record is `runtime.takeover`): it
        /// was killed or crashed, the power went, the ledger gave a write up, or its close was not
        /// clean. One that met a fatal error and then closed is none of these. The code of the wake
        /// `runtime_started` makes of such a start, in its body and its row; no record of the ledger
        /// carries it as its outcome.
        RuntimeStartedAfterCrash => "runtime_started_after_crash": warning / none,
        /// Info (since 0.12.205). The Runtime started with another build than the last start that
        /// looked (`host.agent_wake_build`), and the one before it had closed. Where it is carried is
        /// `runtime_started_after_crash`'s.
        RuntimeStartedAfterUpdate => "runtime_started_after_update": info / none,
        /// Error. A drill was refused: a ladder holds or waits for the instance and
        /// `rules.already_running` is `suppress` (its `recovery_ladder_suppressed`, tagged
        /// `drill`, says `already_running`).
        RecoveryLadderDrillAlreadyRunning => "recovery_ladder_drill_already_running": error / none,
        /// Error. A drill was refused: the instance's cool-down window is open and
        /// `trigger_defaults.respect_cooldown` holds the drill (keys `next_eligible_unix_ms`, the
        /// window's end).
        RecoveryLadderDrillCoolingDown => "recovery_ladder_drill_cooling_down": error / none,
        // Workflow #390 DRILL-1 end
        ActionIdIssueFailed => "action_id_issue_failed": error / none,
        ActiveLeaseInstanceMissing => "active_lease_instance_missing": error / none,
        // Workflow #513 A3 (0.12.137): the 34 `agent_*` codes of the agent dispatcher, its three
        // requests and its start-up check (`agent_context_invalid` through `agent_wake_unknown`;
        // the `agent_wake_*` codes of Workflow #432 above are another thing and stay) are
        // retired with it, and `session_timeout` below.
        ApplicationForegroundUnknown => "application_foreground_unknown": error / environment_fault,
        ApplicationLifecycleActionIdMissing => "application_lifecycle_action_id_missing": error / none,
        ApplicationLifecycleDurableStateInconsistent => "application_lifecycle_durable_state_inconsistent": error / none,
        ApplicationLifecyclePreviousAttemptIncomplete => "application_lifecycle_previous_attempt_incomplete": error / none,
        ApplicationLifecycleRequestIdentityReused => "application_lifecycle_request_identity_reused": error / none,
        ApplicationLifecycleResultInvalid => "application_lifecycle_result_invalid": error / none,
        ApplicationNotForeground => "application_not_foreground": error / environment_fault,
        ApprovalProjectionCapacityExceeded => "approval_projection_capacity_exceeded": error / none,
        ApprovalProjectionPositionInvalid => "approval_projection_position_invalid": error / none,
        ApprovalProjectionQueryFailed => "approval_projection_query_failed": error / none,
        ApprovalReadIdsExceeded => "approval_read_ids_exceeded": error / none,
        // Workflow #434 LAB-6S4a: `approval_replay_conflict` and `approval_replay_payload_mismatch`
        // are retired in 0.12.63 with the five request kinds of LAB-6S4a, which were their only
        // emitters.
        ArtifactEvictionRecoveryDeadline => "artifact_eviction_recovery_deadline": error / none,
        ArtifactEvictionRecoveryDeferred => "artifact_eviction_recovery_deferred": error / none,
        ArtifactIdentityEncodeFailed => "artifact_identity_encode_failed": error / none,
        ArtifactPinCorrelationMissing => "artifact_pin_correlation_missing": error / none,
        ArtifactPinInstanceMissing => "artifact_pin_instance_missing": error / none,
        ArtifactPinRequestMissing => "artifact_pin_request_missing": error / none,
        ArtifactPinSourceNotVerified => "artifact_pin_source_not_verified": error / none,
        ArtifactRetentionByteCountOverflow => "artifact_retention_byte_count_overflow": error / none,
        ArtifactRetentionCandidateBoundExceeded => "artifact_retention_candidate_bound_exceeded": error / none,
        ArtifactStoreFailure => "artifact_store_failure": error / none,
        BackendSelfcheckFactOverflow => "backend_selfcheck_fact_overflow": error / none,
        BackendSelfcheckInstanceMissing => "backend_selfcheck_instance_missing": error / none,
        BackendSelfcheckInstanceUnregistered => "backend_selfcheck_instance_unregistered": error / none,
        BackupBindingInvalid => "backup_binding_invalid": error / none,
        BackupChanged => "backup_changed": error / none,
        BackupProjectionMismatch => "backup_projection_mismatch": error / none,
        C4ClientSourceUnsupported => "c4_client_source_unsupported": error / none,
        CandidateRequiresExplicitDisposition => "candidate_requires_explicit_disposition": error / none,
        /// Error (since 0.12.198; `contracts/capacity-admission.md`, "While the gate is closed").
        /// The disk capacity gate closed: a volume's free space is below the hard line or cannot be
        /// read, and no new work is let in until it opens (keys `limit_bytes`, the hard line,
        /// `capacity_purposes`, `free_bytes`, `count`). Once for each closing, and once by a start
        /// that finds it closed.
        CapacityGateClosed => "capacity_gate_closed": error / none,
        /// Info (since 0.12.198). The gate opened again (keys `elapsed_ms`, how long it was closed,
        /// and `limit_bytes`, the hard line). Once for each opening.
        CapacityGateOpened => "capacity_gate_opened": info / none,
        /// Warning (since 0.12.205; `contracts/capacity-admission.md`, "How much is stored and how
        /// long the disk lasts"). The state root's volume has less free space than
        /// `storage.free_warn_bytes` (keys `free_bytes`, `limit_bytes` the line, `elapsed_ms` since
        /// it was first found so: 0 the first time). Said once as it begins and again each
        /// `storage.warn_repeat_ms` while it lasts. It refuses nothing.
        CapacityFreeLow => "capacity_free_low": warning / none,
        /// Info (since 0.12.205). That volume had a tenth more free space than the line in three readings
        /// in a row (keys `free_bytes`, `limit_bytes`, `elapsed_ms` how long the warning held).
        CapacityFreeRecovered => "capacity_free_recovered": info / none,
        /// Warning (since 0.12.205). At the growth of the last day that volume's free space lasts for
        /// fewer days than `storage.days_left_warn` (keys `days_left`, `days_left_limit` the line,
        /// `free_bytes`, `growth_bytes_per_day`, `elapsed_ms`). Said as `capacity_free_low` is.
        CapacityDaysLow => "capacity_days_low": warning / none,
        /// Info (since 0.12.205). In three readings in a row it lasted for half more days than the line,
        /// or nothing grew (keys `days_left_limit`, `elapsed_ms`; `days_left` while something grows).
        CapacityDaysRecovered => "capacity_days_recovered": info / none,
        /// Warning (since 0.12.205). How large the ledger's database is could not be read; its cause
        /// is the database's failure. Said once until a reading goes through; the other numbers are
        /// reported all the same.
        CapacityUsageUnreadable => "capacity_usage_unreadable": warning / none,
        CapacityInstallationPathFailed => "capacity_installation_path_failed": error / none,
        CapacityProjectionPoisoned => "capacity_projection_poisoned": error / none,
        CapacityRecordedFactMissing => "capacity_recorded_fact_missing": error / none,
        CapacitySampleUnavailable => "capacity_sample_unavailable": error / none,
        CapacitySummaryMissing => "capacity_summary_missing": error / none,
        CapturePinMaterialChanged => "capture_pin_material_changed": error / none,
        CapturePressurePauseStopped => "capture_pressure_pause_stopped": error / planned_stop,
        CaptureSequenceResultInvalid => "capture_sequence_result_invalid": error / none,
        CaptureSequenceSpecInvalid => "capture_sequence_spec_invalid": error / none,
        CaptureSequenceTerminalMissing => "capture_sequence_terminal_missing": error / none,
        CaptureSummaryFrameMissing => "capture_summary_frame_missing": error / none,
        CaptureSummaryPhaseConflict => "capture_summary_phase_conflict": error / none,
        CaptureSummaryStateConflict => "capture_summary_state_conflict": error / none,
        CaptureSummaryStateInconsistent => "capture_summary_state_inconsistent": error / none,
        /// Info (since 0.12.205; `contracts/performance-timing-signals.md`, "The parts of an
        /// acquisition"). What captures of an application measured of their own parts, summed up
        /// (keys `instance_id` the alias, `capture_purpose`, `capture_measures`): one
        /// `device_state_observed` record at a run's end, under the run's links, and at most one a
        /// minute for each purpose of the captures outside a run (`elapsed_ms` the time it covers).
        /// None where no frame measured anything.
        CaptureTimingSummarized => "capture_timing_summarized": info / none,
        CatalogActivationNotNewer => "catalog_activation_not_newer": error / none,
        CatalogActiveGenerationChanged => "catalog_active_generation_changed": error / none,
        CatalogActiveSourceMismatch => "catalog_active_source_mismatch": fatal / none,
        CatalogCompileFailed => "catalog_compile_failed": error / none,
        CatalogDirectorySyncFailed => "catalog_directory_sync_failed": error / none,
        CatalogFailureFactUndurable => "catalog_failure_fact_undurable": error / none,
        CatalogFileCreateFailed => "catalog_file_create_failed": error / none,
        CatalogFileReadFailed => "catalog_file_read_failed": error / none,
        CatalogFileTooLarge => "catalog_file_too_large": error / none,
        CatalogFileUnavailable => "catalog_file_unavailable": error / none,
        CatalogFileWriteFailed => "catalog_file_write_failed": error / none,
        CatalogGenerationContentMismatch => "catalog_generation_content_mismatch": error / none,
        CatalogGenerationCreateFailed => "catalog_generation_create_failed": error / none,
        CatalogGenerationIdentityMismatch => "catalog_generation_identity_mismatch": error / none,
        CatalogGenerationInvalid => "catalog_generation_invalid": error / none,
        CatalogGenerationPublishFailed => "catalog_generation_publish_failed": error / none,
        CatalogGenerationSourceConflict => "catalog_generation_source_conflict": error / none,
        CatalogHashInvalid => "catalog_hash_invalid": error / none,
        CatalogIntentIdentityMissing => "catalog_intent_identity_missing": error / none,
        CatalogIntentSourceConflict => "catalog_intent_source_conflict": error / none,
        CatalogLegacyPointerPending => "catalog_legacy_pointer_pending": error / none,
        CatalogManifestEncodeFailed => "catalog_manifest_encode_failed": error / none,
        CatalogManifestInvalid => "catalog_manifest_invalid": error / none,
        CatalogMigrationMissing => "catalog_migration_missing": error / none,
        CatalogMigrationSourceConflict => "catalog_migration_source_conflict": error / none,
        CatalogMigrationSourceMissing => "catalog_migration_source_missing": fatal / none,
        CatalogOutcomeIdentityMissing => "catalog_outcome_identity_missing": error / none,
        CatalogOutcomeIntentMissing => "catalog_outcome_intent_missing": error / none,
        CatalogOutcomeSourceConflict => "catalog_outcome_source_conflict": error / none,
        CatalogPlanGenerationMismatch => "catalog_plan_generation_mismatch": error / none,
        CatalogPointerCleanupFailed => "catalog_pointer_cleanup_failed": error / none,
        CatalogPointerEncodeFailed => "catalog_pointer_encode_failed": error / none,
        CatalogPointerGenerationMismatch => "catalog_pointer_generation_mismatch": error / none,
        CatalogPointerInvalid => "catalog_pointer_invalid": error / none,
        CatalogPointerVersionUnsupported => "catalog_pointer_version_unsupported": error / none,
        CatalogPreviousSourceMismatch => "catalog_previous_source_mismatch": error / none,
        CatalogProjectionIdentityMismatch => "catalog_projection_identity_mismatch": error / none,
        CatalogProjectionPositionInvalid => "catalog_projection_position_invalid": error / none,
        CatalogProjectionQueryFailed => "catalog_projection_query_failed": error / none,
        CatalogReplaceVersionNotNewer => "catalog_replace_version_not_newer": error / none,
        CatalogRollbackNotOlder => "catalog_rollback_not_older": error / none,
        CatalogRollbackSourceMissing => "catalog_rollback_source_missing": error / none,
        CatalogSourceHashMismatch => "catalog_source_hash_mismatch": error / none,
        CatalogSourceMissing => "catalog_source_missing": error / none,
        CatalogStateCreateFailed => "catalog_state_create_failed": error / none,
        CatalogTemporaryCleanupFailed => "catalog_temporary_cleanup_failed": error / none,
        CatalogTransactionFactMismatch => "catalog_transaction_fact_mismatch": error / none,
        CatalogTransitionExpectationMismatch => "catalog_transition_expectation_mismatch": error / none,
        CleanupTransferRemainedDestructive => "cleanup_transfer_remained_destructive": error / none,
        ClientActionReplayConflict => "client_action_replay_conflict": error / none,
        ClientActionReplayPayloadMismatch => "client_action_replay_payload_mismatch": error / none,
        ClientFactReplayAmbiguous => "client_fact_replay_ambiguous": error / none,
        ClientFactReplayOriginConflict => "client_fact_replay_origin_conflict": error / none,
        ClientFactRequestIdConflict => "client_fact_request_id_conflict": error / none,
        ConnectionPreparationCooldownOverflow => "connection_preparation_cooldown_overflow": error / none,
        /// Fatal (#411 A65). The runtime fact `host.contained_settlement`, which names the start
        /// event of the start that last completed the previous-epoch settlement of direct runs,
        /// is not the Runtime's integer or names no start event before this start's. The start
        /// fails; the fact comes back at every start.
        ContainedSettlementAnchorInvalid => "contained_settlement_anchor_invalid": fatal / none,
        ContainedTaskActiveIdentityMismatch => "contained_task_active_identity_mismatch": error / none,
        ContainedTaskAlreadyRunning => "contained_task_already_running": error / none,
        ContainedTaskCancellationIdentityMissing => "contained_task_cancellation_identity_missing": error / none,
        ContainedTaskCancellationStateInvalid => "contained_task_cancellation_state_invalid": error / none,
        ContainedTaskCancellationStateMissing => "contained_task_cancellation_state_missing": error / none,
        ContainedTaskDeadlineOverflow => "contained_task_deadline_overflow": error / none,
        ContainedTaskDeadlineStateInvalid => "contained_task_deadline_state_invalid": error / none,
        ContainedTaskDeadlineUnavailable => "contained_task_deadline_unavailable": error / none,
        ContainedTaskEffectFrameIdentityMismatch => "contained_task_effect_frame_identity_mismatch": error / none,
        ContainedTaskEffectInvalid => "contained_task_effect_invalid": error / none,
        ContainedTaskFinalizingStateInvalid => "contained_task_finalizing_state_invalid": error / none,
        ContainedTaskFrameIdentityMissing => "contained_task_frame_identity_missing": error / none,
        ContainedTaskGeometryBudgetUnavailable => "contained_task_geometry_budget_unavailable": error / none,
        /// Error. Workflow #392 DA-A: a contained task's frame and the logical display it was
        /// captured from have different aspect ratios, so the run is refused before any input.
        /// The frame's own aspect ratio is never checked. Replaces
        /// `contained_task_geometry_aspect_mismatch`.
        ContainedTaskGeometryFrameDisplayMismatch => "contained_task_geometry_frame_display_mismatch": error / environment_fault,
        ContainedTaskGeometryFrameExtentInvalid => "contained_task_geometry_frame_extent_invalid": error / environment_fault,
        ContainedTaskGeometryFrameUnavailable => "contained_task_geometry_frame_unavailable": error / environment_fault,
        ContainedTaskGeometryInputPrerequisiteMissing => "contained_task_geometry_input_prerequisite_missing": error / none,
        ContainedTaskGeometryProducerBindingMismatch => "contained_task_geometry_producer_binding_mismatch": error / none,
        ContainedTaskGeometrySessionUnavailable => "contained_task_geometry_session_unavailable": error / environment_fault,
        ContainedTaskGeometryUnavailable => "contained_task_geometry_unavailable": error / environment_fault,
        ContainedTaskGeometryUnknown => "contained_task_geometry_unknown": error / environment_fault,
        ContainedTaskHomeRecoveryBindingInvalid => "contained_task_home_recovery_binding_invalid": error / declaration_error,
        ContainedTaskHomeRecoveryBindingMissing => "contained_task_home_recovery_binding_missing": error / pack_logic_mismatch,
        ContainedTaskHomeRecoveryFinalPageMissing => "contained_task_home_recovery_final_page_missing": error / pack_logic_mismatch,
        ContainedTaskHomeRecoveryPersistentlyNonHome => "contained_task_home_recovery_persistently_non_home": error / pack_logic_mismatch,
        ContainedTaskHomeRecoveryStepLimit => "contained_task_home_recovery_step_limit": error / pack_logic_mismatch,
        ContainedTaskHomeRecoveryTerminalNonHome => "contained_task_home_recovery_terminal_non_home": error / pack_logic_mismatch,
        /// Error. Workflow #411 A16: the run's entry did not match and its entry recovery package
        /// declares no final page in the required entry set, so the recovery is refused before it
        /// runs, with no input. The registry's `linear_steps` return-home package is not compared.
        ContainedTaskHomeRecoveryTerminalOutsideEntry => "contained_task_home_recovery_terminal_outside_entry": error / pack_logic_mismatch,
        // #411 B37 (A35-S4) begin: a busy end of an entry layer ends the run.
        /// Warning (#411 B37). A home entry's return-home layer, or a navigation recovery chain
        /// step, completed on a scheduling outcome mapping its package marks `busy`: the instance
        /// shows an activity still in progress, so the run ends before its own steps, with no
        /// entry check after the layer, no further chain step and no ladder (keys `package_id`
        /// the layer's package, `page_id` the page it ended on, `outcome_key` the mapping's key).
        ContainedTaskEntryBusy => "contained_task_entry_busy": warning / planned_stop,
        // #411 B37 (A35-S4) end
        ContainedTaskIdentityMissing => "contained_task_identity_missing": error / none,
        ContainedTaskInputResultInvalid => "contained_task_input_result_invalid": error / none,
        ContainedTaskLadderSourceStateInvalid => "contained_task_ladder_source_state_invalid": error / none,
        ContainedTaskLeaseDeadlineInvalid => "contained_task_lease_deadline_invalid": error / none,
        ContainedTaskLeaseTerminalStateInconsistent => "contained_task_lease_terminal_state_inconsistent": error / none,
        ContainedTaskLeaseTtlOverflow => "contained_task_lease_ttl_overflow": error / none,
        ContainedTaskOutcomeComparisonConflict => "contained_task_outcome_comparison_conflict": error / none,
        ContainedTaskOutcomeDeclarationMissing => "contained_task_outcome_declaration_missing": error / declaration_error,
        ContainedTaskOutcomeDesignatedEffectDuplicate => "contained_task_outcome_designated_effect_duplicate": error / none,
        ContainedTaskOutcomeDesignatedStepNotUnique => "contained_task_outcome_designated_step_not_unique": error / none,
        ContainedTaskOutcomeDispositionInvalid => "contained_task_outcome_disposition_invalid": error / none,
        ContainedTaskOutcomeEffectOutsideExecutedSteps => "contained_task_outcome_effect_outside_executed_steps": error / none,
        ContainedTaskOutcomeFinalObservationMissing => "contained_task_outcome_final_observation_missing": error / none,
        ContainedTaskOutcomeFinalPageConflict => "contained_task_outcome_final_page_conflict": error / none,
        ContainedTaskOutcomeFinalStepNotUnique => "contained_task_outcome_final_step_not_unique": error / none,
        ContainedTaskOutcomeMappingConflict => "contained_task_outcome_mapping_conflict": error / none,
        ContainedTaskOutcomeMappingMissing => "contained_task_outcome_mapping_missing": error / none,
        ContainedTaskOutcomeProgressMissing => "contained_task_outcome_progress_missing": error / none,
        ContainedTaskOutcomeRequiresSuccess => "contained_task_outcome_requires_success": error / none,
        ContainedTaskOutcomeTerminalPageMissing => "contained_task_outcome_terminal_page_missing": error / none,
        ContainedTaskPackageStateInvalid => "contained_task_package_state_invalid": error / none,
        ContainedTaskPathNotAbsolute => "contained_task_path_not_absolute": error / none,
        ContainedTaskPostAdmissionOcrComparisonInvalid => "contained_task_post_admission_ocr_comparison_invalid": error / none,
        ContainedTaskPostAdmissionOcrCountOverflow => "contained_task_post_admission_ocr_count_overflow": error / none,
        ContainedTaskPostAdmissionOcrEvidenceEncodeFailed => "contained_task_post_admission_ocr_evidence_encode_failed": error / none,
        ContainedTaskPostAdmissionOcrFailureCorrelationMissing => "contained_task_post_admission_ocr_failure_correlation_missing": error / none,
        ContainedTaskPostAdmissionOcrFailureDetailTooLarge => "contained_task_post_admission_ocr_failure_detail_too_large": error / none,
        ContainedTaskPostAdmissionOcrFailureEvidenceEncodeFailed => "contained_task_post_admission_ocr_failure_evidence_encode_failed": error / none,
        ContainedTaskPostAdmissionOcrFailureFrameMissing => "contained_task_post_admission_ocr_failure_frame_missing": error / none,
        ContainedTaskPostAdmissionOcrFailureRequestMissing => "contained_task_post_admission_ocr_failure_request_missing": error / none,
        ContainedTaskPostAdmissionOcrFrameArtifactMissing => "contained_task_post_admission_ocr_frame_artifact_missing": error / none,
        ContainedTaskPostAdmissionOcrFrameMissing => "contained_task_post_admission_ocr_frame_missing": error / none,
        ContainedTaskPostAdmissionOcrStateInvalid => "contained_task_post_admission_ocr_state_invalid": error / none,
        ContainedTaskPrerequisiteAdmissionFailed => "contained_task_prerequisite_admission_failed": error / declaration_error,
        ContainedTaskPrerequisiteFinalPageMissing => "contained_task_prerequisite_final_page_missing": error / pack_logic_mismatch,
        /// Error (Workflow #482 T, since 0.12.110). A direct run's request gives the path of a
        /// prerequisite package (`prerequisite_paths`) that no declared layer of its chain takes:
        /// an id the chain does not declare, a return-home layer's or an id given twice (key
        /// `package_id`). Denied in the run's preparation, before any record, claim or lease.
        ContainedTaskPrerequisitePathUnused => "contained_task_prerequisite_path_unused": error / none,
        ContainedTaskPreviousAttemptIncomplete => "contained_task_previous_attempt_incomplete": error / none,
        ContainedTaskRecognitionIdentityMissing => "contained_task_recognition_identity_missing": error / none,
        ContainedTaskRecognitionStateInvalid => "contained_task_recognition_state_invalid": error / none,
        ContainedTaskRecoveredAfterRestart => "contained_task_recovered_after_restart": error / none,
        ContainedTaskRecoveredTerminalFailure => "contained_task_recovered_terminal_failure": error / none,
        ContainedTaskRecoveryIdentityInvalid => "contained_task_recovery_identity_invalid": error / none,
        ContainedTaskRecoveryInstanceMissing => "contained_task_recovery_instance_missing": error / none,
        ContainedTaskRecoveryLeaseBusy => "contained_task_recovery_lease_busy": error / none,
        ContainedTaskRequestIdentityReused => "contained_task_request_identity_reused": error / none,
        ContainedTaskRequestPackageReused => "contained_task_request_package_reused": error / none,
        ContainedTaskRequestRecoveryReused => "contained_task_request_recovery_reused": error / none,
        ContainedTaskResourceReadingDuplicate => "contained_task_resource_reading_duplicate": error / none,
        ContainedTaskResourceReadingFrameMismatch => "contained_task_resource_reading_frame_mismatch": error / none,
        ContainedTaskResourceReadingFrameMissing => "contained_task_resource_reading_frame_missing": error / none,
        ContainedTaskResourceReadingRejected => "contained_task_resource_reading_rejected": error / none,
        ContainedTaskResourceReadingRunKindUnsupported => "contained_task_resource_reading_run_kind_unsupported": error / none,
        ContainedTaskSamplingSeedEncodeFailed => "contained_task_sampling_seed_encode_failed": error / none,
        ContainedTaskSamplingSeedMissing => "contained_task_sampling_seed_missing": error / none,
        /// Error. A run asked for an action seed it had been handed already (operation
        /// `derive_contained_task_action_seed`): only that run fails, not severe, before the
        /// input the seed was asked for is sent; its failure terminal is written and its lease
        /// ended as for any failure of a run in its course, and the Runtime goes on.
        ContainedTaskSamplingSeedReused => "contained_task_sampling_seed_reused": error / none,
        ContainedTaskSelectionRecordUnreturned => "contained_task_selection_record_unreturned": error / none,
        ContainedTaskStabilityBaselineInvalid => "contained_task_stability_baseline_invalid": error / none,
        ContainedTaskStabilityBaselineMissing => "contained_task_stability_baseline_missing": error / none,
        ContainedTaskStabilityComparisonInvalid => "contained_task_stability_comparison_invalid": error / none,
        ContainedTaskStabilityCountInvalid => "contained_task_stability_count_invalid": error / none,
        ContainedTaskStabilityCountOverflow => "contained_task_stability_count_overflow": error / none,
        ContainedTaskStabilityEvidenceEncodeFailed => "contained_task_stability_evidence_encode_failed": error / none,
        ContainedTaskStabilityFrameIdentityMissing => "contained_task_stability_frame_identity_missing": error / none,
        ContainedTaskStabilityFrameIdentityReused => "contained_task_stability_frame_identity_reused": error / none,
        ContainedTaskStabilityStateMissing => "contained_task_stability_state_missing": error / none,
        ContainedTaskStabilityStepInvalid => "contained_task_stability_step_invalid": error / none,
        ContainedTaskStabilityStepOverflow => "contained_task_stability_step_overflow": error / none,
        ContainedTaskStabilityTerminalMismatch => "contained_task_stability_terminal_mismatch": error / none,
        ContainedTaskStabilityTerminalMissing => "contained_task_stability_terminal_missing": error / none,
        ContainedTaskStabilityTerminalReasonInvalid => "contained_task_stability_terminal_reason_invalid": error / none,
        ContainedTaskStepIdentityMismatch => "contained_task_step_identity_mismatch": error / none,
        ContainedTaskStepIdentityMissing => "contained_task_step_identity_missing": error / none,
        ContainedTaskStepIdentityReused => "contained_task_step_identity_reused": error / none,
        ContainedTaskStepIndexOverflow => "contained_task_step_index_overflow": error / none,
        ContainedTaskTerminalAlreadyCommitted => "contained_task_terminal_already_committed": error / none,
        ContainedTaskTerminalSeverityInvalid => "contained_task_terminal_severity_invalid": error / none,
        ContainedTaskTerminalStateInconsistent => "contained_task_terminal_state_inconsistent": error / none,
        CriticalActionMappingInvalid => "critical_action_mapping_invalid": error / none,
        CriticalEventPlanInvalid => "critical_event_plan_invalid": error / none,
        DebugPackageContainmentFailed => "debug_package_containment_failed": error / none,
        DebugPackageDeadlineOverflow => "debug_package_deadline_overflow": error / none,
        DebugPackageEntryCountOverflow => "debug_package_entry_count_overflow": error / none,
        DebugPackageInstanceInvalid => "debug_package_instance_invalid": error / none,
        DebugPackageNameInvalid => "debug_package_name_invalid": error / none,
        DebugPackagePathNotAbsolute => "debug_package_path_not_absolute": error / none,
        DebugPackageSummaryInvalid => "debug_package_summary_invalid": error / none,
        DebugPackageTaskCountOverflow => "debug_package_task_count_overflow": error / none,
        DispatchPausedGlobal => "dispatch_paused_global": info / none,
        DispatchPausedInstance => "dispatch_paused_instance": info / none,
        // Workflow #429 R-7a (register §1.233): the control gates' effective codes 1 and 4
        // (R-7a §2.6 O-1, the contract's `ControlGateCode`); R-7a2 and R-7b first emit them.
        DispatchPlayerHeld => "dispatch_player_held": info / none,
        DispatchResourceFenced => "dispatch_resource_fenced": info / none,
        // Workflow #434 LAB-6S4a: `drain_timeout` is retired in 0.12.63 with the five request kinds
        // of LAB-6S4a, which were their only emitters.
        DuplicateEmulatorCapabilityRequirement => "duplicate_emulator_capability_requirement": error / none,
        DuplicateInstanceAlias => "duplicate_instance_alias": error / none,
        DuplicateInstanceId => "duplicate_instance_id": error / none,
        DuplicateRuntimeInstanceId => "duplicate_runtime_instance_id": error / none,
        EligibleSinceUnknown => "eligible_since_unknown": info / none,
        EmptyExecutionBackendRegistry => "empty_execution_backend_registry": error / none,
        EmulatorCapabilityProbeFailed => "emulator_capability_probe_failed": error / none,
        EmulatorCapabilityUnavailable => "emulator_capability_unavailable": error / none,
        EmulatorControlAdbNotReady => "emulator_control_adb_not_ready": error / environment_fault,
        EmulatorControlBusy => "emulator_control_busy": error / none,
        EmulatorControlEndpointUnresolved => "emulator_control_endpoint_unresolved": error / environment_fault,
        EmulatorControlFailed => "emulator_control_failed": error / environment_fault,
        EmulatorControlInstanceUnconfirmed => "emulator_control_instance_unconfirmed": error / environment_fault,
        EmulatorControlUnavailable => "emulator_control_unavailable": error / none,
        EmulatorControlUnsupported => "emulator_control_unsupported": error / none,
        EmulatorControlWaitTimeout => "emulator_control_wait_timeout": error / environment_fault,
        EventFingerprinterFailed => "event_fingerprinter_failed": error / none,
        EventIdIssueFailed => "event_id_issue_failed": error / none,
        EvidenceCaptureIdentityMismatch => "evidence_capture_identity_mismatch": error / none,
        EvidenceExportTerminalMissing => "evidence_export_terminal_missing": error / none,
        EvidenceOutputPathInvalid => "evidence_output_path_invalid": error / none,
        ExecutionBackendProvenanceMismatch => "execution_backend_provenance_mismatch": error / none,
        ExecutionBackendSelectionNotExplicit => "execution_backend_selection_not_explicit": error / none,
        ExecutionBackendTargetMismatch => "execution_backend_target_mismatch": error / none,
        ExecutionCapabilityProfileInvalid => "execution_capability_profile_invalid": error / none,
        ExecutionCapabilityProfileMergeInvalid => "execution_capability_profile_merge_invalid": error / none,
        ExecutionConfigurationTimeoutOverflow => "execution_configuration_timeout_overflow": error / none,
        ExpiredQueueContextMissing => "expired_queue_context_missing": error / none,
        /// Info (Workflow #384 D2-S3). A run's confirmed resource adjustment wrote nothing (keys
        /// `instance_id`, `fact_key`, `adjustment_reason`, optional `task_id`); with
        /// `after_read_missing` and `amount_unresolved` the key's record is dropped.
        FactAdjustmentSkipped => "fact_adjustment_skipped": info / none,
        /// Warning (Workflow #384 D2-S3). A run's confirmed resource adjustment would take its
        /// key below zero; nothing is written and the key's record is dropped (keys
        /// `instance_id`, `fact_key`, optional `task_id`).
        FactAdjustmentUnderflow => "fact_adjustment_underflow": warning / none,
        FactCommitMissing => "fact_commit_missing": error / none,
        FactContextInvalid => "fact_context_invalid": error / none,
        FactGeneratedInvalidationMismatch => "fact_generated_invalidation_mismatch": error / none,
        FactGeneratedInvalidationMissing => "fact_generated_invalidation_missing": error / none,
        FactHistoryReadFailed => "fact_history_read_failed": error / none,
        /// Error (Workflow #285 R3). The records that tell the facts at an earlier position were
        /// reclaimed; only what asked is refused (key `ledger_sequence`, a position to ask from).
        FactHistoryReclaimed => "fact_history_reclaimed": error / none,
        FactInputScopeCapacityExceeded => "fact_input_scope_capacity_exceeded": error / none,
        FactInputScopeMissing => "fact_input_scope_missing": error / none,
        FactInvalidationScopeUnbound => "fact_invalidation_scope_unbound": error / none,
        FactInvalidationTargetMissing => "fact_invalidation_target_missing": error / none,
        FactLedgerPositionInvalid => "fact_ledger_position_invalid": error / none,
        FactObservationInFuture => "fact_observation_in_future": error / none,
        FactObservationIncompleteRefresh => "fact_observation_incomplete_refresh": error / none,
        FactObservationInvalid => "fact_observation_invalid": error / none,
        FactObservationNotNewer => "fact_observation_not_newer": error / none,
        FactObservationPrecedesInput => "fact_observation_precedes_input": error / none,
        FactObservationVersionConflict => "fact_observation_version_conflict": error / none,
        FactProjectionSourceMissing => "fact_projection_source_missing": error / none,
        /// Warning (Workflow #384 D2-S2). A start found an instance's recognition package
        /// binding invalid and runs without it (keys `instance_id`, `package_id`; caused by
        /// `fact_reader_binding_invalid`).
        FactReaderBindingIgnored => "fact_reader_binding_ignored": warning / none,
        /// Error (Workflow #384 D2-S2). An instance's recognition package binding is no reader:
        /// its package cannot be read, does not qualify, or marks a key the configuration
        /// claims (keys `reader_problem`, `package_id`, `fact_key`, `instance_id`, `path`).
        FactReaderBindingInvalid => "fact_reader_binding_invalid": error / none,
        /// Warning (Workflow #384 D2-S2). The scheduler reads a realistic instance fact whose
        /// instance has no reader marking it (keys `instance_id`, `fact_key`, `task_id`).
        FactReaderMissing => "fact_reader_missing": warning / none,
        /// Warning (Workflow #384 D2). A reading mark is looser than the scheduling document that
        /// reads its key (keys `package_id`, `fact_key`, `reader_problem`); emitted once actingd
        /// loads a scheduling-layer document.
        FactReaderDocumentMismatch => "fact_reader_document_mismatch": warning / none,
        /// Warning (Workflow #384 D2-S5). One instance's candidates have waited for one key
        /// longer than `scheduling.fact_refresh.overdue_ms`: a transition of the fact refresh
        /// recorder, reported once per wait and never read by a decision (keys `instance_id`,
        /// `fact_key`, `elapsed_ms`; optional `package_id`).
        FactReaderOverdue => "fact_reader_overdue": warning / none,
        FactPublicationSequenceMissing => "fact_publication_sequence_missing": error / none,
        FactPublisherProjectionMissing => "fact_publisher_projection_missing": error / none,
        FactRecordInvalid => "fact_record_invalid": error / none,
        FactScopeProjectionMissing => "fact_scope_projection_missing": error / none,
        FactSequenceInvalid => "fact_sequence_invalid": error / none,
        FactSequenceOverflow => "fact_sequence_overflow": error / none,
        FactSnapshotEncodeFailed => "fact_snapshot_encode_failed": error / none,
        FactSnapshotInvalid => "fact_snapshot_invalid": error / none,
        FactSourceSnapshotIdentityConflict => "fact_source_snapshot_identity_conflict": error / none,
        FactSourceSnapshotInvalidated => "fact_source_snapshot_invalidated": error / none,
        FactSourceSnapshotRepublished => "fact_source_snapshot_republished": error / none,
        FactStoreCapacityExceeded => "fact_store_capacity_exceeded": error / none,
        FactStoreQueryFailed => "fact_store_query_failed": error / none,
        FactStoreRecoveryFailed => "fact_store_recovery_failed": error / none,
        FactStoreSyncFailed => "fact_store_sync_failed": error / none,
        FactTombstoneCompactionBlocked => "fact_tombstone_compaction_blocked": error / none,
        FactTombstoneProjectionIdentityMismatch => "fact_tombstone_projection_identity_mismatch": error / none,
        FactTombstoneProjectionInvalid => "fact_tombstone_projection_invalid": error / none,
        FatalStatePoisoned => "fatal_state_poisoned": error / none,
        FencedStepNotReclaimed => "fenced_step_not_reclaimed": error / none,
        FixtureCaptureOutsideSimulationScope => "fixture_capture_outside_simulation_scope": error / none,
        FixtureExecutionScopeForbidden => "fixture_execution_scope_forbidden": error / none,
        FixtureMonitorScopeForbidden => "fixture_monitor_scope_forbidden": error / none,
        // Workflow #434 LAB-6S4a: `governance_authority_required` and
        // `governance_connection_state_conflict` are retired in 0.12.63 with the five request kinds
        // of LAB-6S4a, which were their only emitters.
        HostKeyRequestInvalid => "host_key_request_invalid": error / none,
        HostPackageLeaseIdentityMismatch => "host_package_lease_identity_mismatch": error / none,
        HostTestObservationInstallLockPoisoned => "host_test_observation_install_lock_poisoned": error / none,
        HostTestObservationOwnerOverflow => "host_test_observation_owner_overflow": error / none,
        HostTestObservationSinkAlreadyInstalled => "host_test_observation_sink_already_installed": error / none,
        HostTestObservationSinkLockPoisoned => "host_test_observation_sink_lock_poisoned": error / none,
        InputExecutionPlanInvalid => "input_execution_plan_invalid": error / none,
        InputFrameUnavailable => "input_frame_unavailable": error / none,
        // Workflow #463, the key train (register §1.447, "Train"): a key the instance's input
        // backend does not send, on an input other than the Nemu input that sends the back key
        // alone (`adb_shell_input`); refused before anything is sent and before an intent.
        InputKeyUnsupported => "input_key_unsupported": error / none,
        // Workflow #434 LAB-6S4a: `install_abort_state_invalid`, `install_fact_clock_overflow`,
        // `install_fact_field_invalid`, `install_identity_encode_failed`,
        // `install_identity_required`, `install_not_drained`, `install_owner_mismatch`,
        // `install_owner_stopping`, `install_pause_scope_mismatch`,
        // `install_preparation_not_authorized`, `install_preparation_selfcheck_failed`,
        // `install_previous_drain_unverified`, `install_previous_owner_invalid`,
        // `install_previous_pause_identity_mismatch`, `install_previous_pause_identity_missing`,
        // `install_previous_pause_not_settled`, `install_previous_pause_revision_invalid`,
        // `install_previous_pause_scope_invalid`, `install_previous_pause_time_invalid`,
        // `install_previous_pauses_invalid`, `install_previous_pauses_missing`,
        // `install_previous_shutdown_unverified`, `install_previous_transition_invalid`,
        // `install_previous_transition_missing`, `install_previous_verification_timeout`,
        // `install_release_state_invalid`, `install_ticket_mismatch`, `install_transition_conflict`
        // and `install_transition_unknown` are retired in 0.12.63 with the five request kinds of
        // LAB-6S4a, which were their only emitters.
        /// Error (ISO-M #419, R8). A lock of one instance alone that guards no data (its admission
        /// guard, its queue-order lock) was left poisoned by a panic: its poison is cleared, the
        /// work that met it fails and the instance is fenced; every other instance goes on.
        InstanceLockPoisoned => "instance_lock_poisoned": error / none,
        InstanceNotRunning => "instance_not_running": error / none,
        InstanceWorkerSpawnFailed => "instance_worker_spawn_failed": error / none,
        InstanceWorkerUnavailable => "instance_worker_unavailable": error / none,
        InvalidApplicationIdentity => "invalid_application_identity": error / none,
        InvalidCapacitySampleTarget => "invalid_capacity_sample_target": error / none,
        InvalidEmulatorCapabilityRequirementCount => "invalid_emulator_capability_requirement_count": error / none,
        // Workflow #513 (0.12.196): `invalid_governance_policy` is retired with the configuration's
        // `governance` section (`actingd-config` revision 74).
        InvalidMonitorInstanceRegistry => "invalid_monitor_instance_registry": error / none,
        InvalidPolicyCadence => "invalid_policy_cadence": error / none,
        InvalidPolicyTime => "invalid_policy_time": error / none,
        InvalidRuntimeConfigManifest => "invalid_runtime_config_manifest": error / none,
        InvalidRuntimeHostConfig => "invalid_runtime_host_config": error / none,
        InvalidStartupPackage => "invalid_startup_package": error / none,
        InvalidStuckRecovery => "invalid_stuck_recovery": error / none,
        LabArrivalClockRegressed => "lab_arrival_clock_regressed": error / none,
        LabArrivalDeadlineOverflow => "lab_arrival_deadline_overflow": error / none,
        LabArrivalObservationFailed => "lab_arrival_observation_failed": error / none,
        LabArrivalPageAbsent => "lab_arrival_page_absent": error / none,
        LabArrivalShutdown => "lab_arrival_shutdown": error / planned_stop,
        LabFrameHashInvalid => "lab_frame_hash_invalid": error / none,
        LabFrameIdIssueFailed => "lab_frame_id_issue_failed": error / none,
        LabInputActionMissing => "lab_input_action_missing": error / none,
        LabInputEffectMissing => "lab_input_effect_missing": error / none,
        LabInputIntentMismatch => "lab_input_intent_mismatch": error / none,
        LabInputIntentNotUnique => "lab_input_intent_not_unique": error / none,
        LabInputOutcomeConflict => "lab_input_outcome_conflict": error / none,
        LabInputOutcomeEffectMismatch => "lab_input_outcome_effect_mismatch": error / none,
        LabInputOutcomeMismatch => "lab_input_outcome_mismatch": error / none,
        LabInputOutcomeMissing => "lab_input_outcome_missing": error / none,
        /// Error. #412 Lab B-3 S2 (ledger revision 4 row LR-10; decision Q7): a Lab operation
        /// that runs a declared operation took the most frames its record lists; the next
        /// capture is refused and ends the operation (`count`, `limit_count`).
        LabOperationFrameLimitReached => "lab_operation_frame_limit_reached": error / none,
        LabOperationLeaseResultInvalid => "lab_operation_lease_result_invalid": error / none,
        LabOperationResultInvalid => "lab_operation_result_invalid": error / none,
        LabPackageDeadlineOverflow => "lab_package_deadline_overflow": error / none,
        LabPreparedEncodeFailed => "lab_prepared_encode_failed": error / none,
        LabProjectionEncodeFailed => "lab_projection_encode_failed": error / none,
        LabProjectionIdIssueFailed => "lab_projection_id_issue_failed": error / none,
        LabRecognitionIdIssueFailed => "lab_recognition_id_issue_failed": error / none,
        LabReturnedInputTerminalMismatch => "lab_returned_input_terminal_mismatch": error / none,
        LabReturnedInputTerminalMissing => "lab_returned_input_terminal_missing": error / none,
        LabTerminalEncodeFailed => "lab_terminal_encode_failed": error / none,
        LeaseRefusedPerformanceControl => "lease_refused_performance_control": error / none,
        LeaseTerminalEventDuplicated => "lease_terminal_event_duplicated": error / none,
        LeaseTerminalEventMissing => "lease_terminal_event_missing": error / none,
        LeaseTransferCommitFailedAfterDurableFact => "lease_transfer_commit_failed_after_durable_fact": error / none,
        LeaseTransferContextMismatch => "lease_transfer_context_mismatch": error / none,
        LeaseTransferContextMissing => "lease_transfer_context_missing": error / none,
        LeaseTransferRequestInvalid => "lease_transfer_request_invalid": error / none,
        LeaseTransferTokenMismatchAfterDurableFact => "lease_transfer_token_mismatch_after_durable_fact": error / none,
        LiftCheckHashUnmeasured => "lift_check_hash_unmeasured": warning / none,
        MaintenanceArchiveFailed => "maintenance_archive_failed": error / none,
        MaintenanceArgumentsInvalid => "maintenance_arguments_invalid": error / none,
        MaintenanceCheckInterrupted => "maintenance_check_interrupted": error / none,
        MaintenanceEvidenceCapacityExceeded => "maintenance_evidence_capacity_exceeded": error / none,
        MaintenanceEvidenceTimestampMissing => "maintenance_evidence_timestamp_missing": error / none,
        MaintenanceIoFailed => "maintenance_io_failed": error / none,
        MaintenanceLedgerPositionInvalid => "maintenance_ledger_position_invalid": error / none,
        MaintenanceLedgerPositionQueryFailed => "maintenance_ledger_position_query_failed": error / none,
        MaintenanceLedgerQueryFailed => "maintenance_ledger_query_failed": error / none,
        MaintenanceLedgerQueryInvalid => "maintenance_ledger_query_invalid": error / none,
        MaintenancePathMissing => "maintenance_path_missing": error / none,
        MaintenanceRecheckSuggested => "maintenance_recheck_suggested": info / none,
        MigrationBackupSourceMismatch => "migration_backup_source_mismatch": error / none,
        MigrationCurrentStateConflict => "migration_current_state_conflict": error / none,
        MonitorCommittedStateMissing => "monitor_committed_state_missing": error / none,
        MonitorDecisionInvalid => "monitor_decision_invalid": error / none,
        MonitorDueQueryInvalid => "monitor_due_query_invalid": error / none,
        MonitorFileOpenFailed => "monitor_file_open_failed": error / none,
        MonitorFileReadFailed => "monitor_file_read_failed": error / none,
        MonitorFrameIdentityMissing => "monitor_frame_identity_missing": error / none,
        MonitorImportConflict => "monitor_import_conflict": fatal / none,
        MonitorImportSourceConflict => "monitor_import_source_conflict": fatal / none,
        MonitorInstanceUnknown => "monitor_instance_unknown": error / none,
        MonitorJournalTooLarge => "monitor_journal_too_large": fatal / none,
        MonitorLedgerFailure => "monitor_ledger_failure": error / none,
        MonitorMetadataFailed => "monitor_metadata_failed": error / none,
        MonitorPolicyInvalid => "monitor_policy_invalid": error / none,
        MonitorProbeIdIssueFailed => "monitor_probe_id_issue_failed": error / none,
        MonitorRecordInvalid => "monitor_record_invalid": error / none,
        MonitorRecoveryFencingStateInvalid => "monitor_recovery_fencing_state_invalid": error / none,
        MonitorRevisionOverflow => "monitor_revision_overflow": error / none,
        MonitorSourceChanged => "monitor_source_changed": error / none,
        MonitorStateInvalid => "monitor_state_invalid": error / none,
        MonotonicClockOverflow => "monotonic_clock_overflow": error / none,
        MonotonicClockRegressed => "monotonic_clock_regressed": error / none,
        MumuManagerVersionUnsupported => "mumu_manager_version_unsupported": error / none,
        // #402 HS-3 (register §1.271): a paired Nemu open resolved no application index; the
        // `caused_by` of `paired_backend_open_failed`, with `nemu_app_index_problem`.
        NemuAppIndexMissing => "nemu_app_index_missing": error / none,
        NemuApplicationIdentityInvalid => "nemu_application_identity_invalid": error / none,
        NemuCloseInstanceMissing => "nemu_close_instance_missing": error / none,
        NemuInputCapabilityUnsupported => "nemu_input_capability_unsupported": error / none,
        NemuInputDeadlineOverflow => "nemu_input_deadline_overflow": error / none,
        NemuInputRequiresPairedCapture => "nemu_input_requires_paired_capture": error / none,
        NemuInputTaskDeadlineMissing => "nemu_input_task_deadline_missing": error / none,
        // #402 HS-2 (register §1.270; design HS-M §3.6): a `ConfigureSettings` that switches an
        // instance's backends did not switch them (keys `alias`, `backend_switch_problem`; the
        // failure behind it is its `caused_by`).
        BackendSwitchRefused => "backend_switch_refused": error / none,
        // Workflow #513 B1-1a: an `ApplyInstanceChange` was refused (keys
        // `instance_change_problem`, and `alias`, `keys`, `aliases` or (Workflow #513 B1-4)
        // `hold_reason`, since 0.12.197 with its deadline `due_at_unix_ms`, as the problem names
        // them; the refusal behind it is its `caused_by`).
        // Nothing was recorded or changed.
        InstanceChangeRefused => "instance_change_refused": error / none,
        NonfatalErrorMarkedFatal => "nonfatal_error_marked_fatal": error / none,
        // ---- Workflow #378 A6a (model section 7.4): the host's facts actingd writes as daemon
        // lines.
        /// Info. The start opened its ledger (keys `event_count`, `artifact_count`,
        /// `artifact_bytes`, `worker_count`, `sql_read_ms`, `verify_ms`, `material_ms`,
        /// `restore_ms`, `timeout_ms`; N1; #422 LN-8: the phases `meta_ms`, `tail_ms`,
        /// `index_ms` and `import_ms`).
        LedgerOpened => "ledger_opened": info / none,
        /// Info. What a ledger open or a maintenance read measured before it failed: the same
        /// keys as `ledger_opened`, as a `note` link of the failure (N1).
        LedgerOpenMeasured => "ledger_open_measured": info / none,
        /// Warning (P0-LO). The start's ledger open took longer than
        /// `ledger_observer.open_warn_ratio_milli` thousandths of its deadline (keys `elapsed_ms`:
        /// the sum of the open's phases, `timeout_ms`: the deadline, `event_count`); actingd
        /// writes it as a daemon line right after `ledger_opened`.
        LedgerOpenSlow => "ledger_open_slow": warning / none,
        /// Error (Workflow #285 R1). `ledger-copy.json` marks a state root as a copy taken of a
        /// running Runtime's, and cannot be read as such a mark or does not match the root beside it
        /// (key `field`, the member; empty: the file itself).
        LedgerCopyRecordInvalid => "ledger_copy_record_invalid": error / none,
        /// Error (Workflow #285 R4). The file `ledger_observer.start_read_log_path` names, which says
        /// which ledger records this Runtime read, could not be written (its cause says why): at the
        /// end of a start it fails the start, at the end of a close it is that close's failure.
        LedgerStartReadsWriteFailed => "ledger_start_reads_write_failed": error / none,
        /// Info. The start released the previous owner, whose process had exited (keys
        /// `owner_pid`, `at_unix_ms`: when that owner started).
        OwnerReleased => "owner_released": info / none,
        /// Info. The start restored a scheduling pause (keys `alias` for an instance's pause,
        /// `at_unix_ms`: since when it holds).
        SchedulingPauseRestored => "scheduling_pause_restored": info / none,
        /// Info. The start dropped an instance's scheduling pause because the instance is not
        /// registered (keys `alias`).
        SchedulingPauseDropped => "scheduling_pause_dropped": info / none,
        /// Info. Workflow #513 B1-3a: the start's load of the monitor registry dropped the records
        /// of an alias that is not registered (keys `alias`), as the pause of such an alias is
        /// dropped.
        MonitorRecordDropped => "monitor_record_dropped": info / none,
        /// Info. `actingd suspended` compares no error frames: a run of the pair recorded none
        /// (the comparison's `outcome`; was the text `frame_missing`).
        SuspendedFrameMissing => "suspended_frame_missing": info / none,
        /// Warning. `actingd suspended` could not read a recorded error frame; the artifact
        /// store's failure is the `caused_by` link (was the text `artifact_unreadable`).
        SuspendedFrameUnreadable => "suspended_frame_unreadable": warning / none,
        // ---- Workflow #378 A6a: end
        // ---- Workflow #453 S11 (`contracts/state-root-installation.md`): the state root's record
        // of the installation that claimed it.
        /// Fatal (since 0.12.60). The state root's record `installation.json` names another
        /// installation than the one the writer runs from, or this installation has no identity
        /// file `install\identity.json` while the state root has a record; the text says which.
        /// Nothing was written (keys `path` the state root, `at_unix_ms` the record's claim
        /// time).
        StateRootInstallationMismatch => "state_root_installation_mismatch": fatal / none,
        /// Fatal (since 0.12.60). The state root's record, the installation's identity file or
        /// the installer's state file cannot be read or has another shape; nothing was written
        /// (keys `path` the file; the read failure is the `caused_by` link).
        StateRootInstallationRecordInvalid => "state_root_installation_record_invalid": fatal / none,
        /// Fatal (since 0.12.60). A start's claim could not mint the installation's identity or
        /// write the state root's record (keys `path` the file; the operating system's failure is
        /// the `caused_by` link).
        StateRootClaimFailed => "state_root_claim_failed": fatal / none,
        /// Info (since 0.12.60). The start recorded in the state root the installation it runs
        /// from, once; actingd writes it as a daemon line (keys `path` the state root).
        StateRootClaimed => "state_root_claimed": info / none,
        // ---- Workflow #453 S11: end
        ObservationEvidenceEncodeFailed => "observation_evidence_encode_failed": error / none,
        ObservationEvidenceLimitExceeded => "observation_evidence_limit_exceeded": error / none,
        ObservationFrameContextMissing => "observation_frame_context_missing": error / none,
        ObservationFrameHashInvalid => "observation_frame_hash_invalid": error / none,
        ObservationFrameIdentityMissing => "observation_frame_identity_missing": error / none,
        ObservationPackageDeadlineOverflow => "observation_package_deadline_overflow": error / none,
        ObservationPathNotAbsolute => "observation_path_not_absolute": error / none,
        ObservationRecognitionIdIssueFailed => "observation_recognition_id_issue_failed": error / none,
        ObservationResultInvalid => "observation_result_invalid": error / none,
        /// #411 Lab L5: an input reached the instance while a keyless online Lab observation took
        /// the frames its package's target consensus needs, so the frames are not one screen.
        ObservationSamplesInterrupted => "observation_samples_interrupted": error / none,
        ObservationVerifiedArtifactMismatch => "observation_verified_artifact_mismatch": error / none,
        ObservationVerifiedEventMissing => "observation_verified_event_missing": error / none,
        OutcomeKeyTooLongForSettlement => "outcome_key_too_long_for_settlement": error / none,
        OwnerCompactionCleanupFailed => "owner_compaction_cleanup_failed": error / none,
        OwnerCompactionRewriteFailed => "owner_compaction_rewrite_failed": error / none,
        OwnerCompactionSideReadFailed => "owner_compaction_side_read_failed": error / none,
        OwnerCompactionStageFailed => "owner_compaction_stage_failed": error / none,
        OwnerEpochIssueFailed => "owner_epoch_issue_failed": error / none,
        OwnerFileMissing => "owner_file_missing": error / none,
        OwnerFileOpenFailed => "owner_file_open_failed": error / none,
        OwnerLockFailed => "owner_lock_failed": error / none,
        OwnerRecordEncodeFailed => "owner_record_encode_failed": error / none,
        OwnerResourceUnconfirmed => "owner_resource_unconfirmed": error / none,
        OwnerRevisionOverflow => "owner_revision_overflow": error / none,
        OwnerSyncFailed => "owner_sync_failed": error / none,
        OwnerUnlockConfirmationMissing => "owner_unlock_confirmation_missing": error / none,
        OwnerUnlockDaemonActive => "owner_unlock_daemon_active": error / none,
        OwnerUnlockFailed => "owner_unlock_failed": error / none,
        OwnerUnlockNotRequired => "owner_unlock_not_required": error / none,
        OwnerWriteFailed => "owner_write_failed": error / none,
        PerformanceCapacityDeadlineConflict => "performance_capacity_deadline_conflict": error / none,
        PerformanceConfigInvalid => "performance_config_invalid": error / none,
        PerformanceContentionDispatchDeferred => "performance_contention_dispatch_deferred": error / none,
        PerformanceContextInvalid => "performance_context_invalid": error / none,
        PerformanceContextQueryInvalid => "performance_context_query_invalid": error / none,
        PerformanceControlCandidatesOverflow => "performance_control_candidates_overflow": error / none,
        PerformanceControlConfigInvalid => "performance_control_config_invalid": error / none,
        PerformanceControlDurationOverflow => "performance_control_duration_overflow": error / none,
        PerformanceControlInstanceInvalid => "performance_control_instance_invalid": error / none,
        PerformanceControlInstanceMissing => "performance_control_instance_missing": error / none,
        PerformanceControlObservationInvalid => "performance_control_observation_invalid": error / none,
        PerformanceControlSampleIdentityConflict => "performance_control_sample_identity_conflict": error / none,
        PerformanceControlSampleMissing => "performance_control_sample_missing": error / none,
        PerformanceControlSampleTimeInvalid => "performance_control_sample_time_invalid": error / none,
        PerformanceControlTickInvalid => "performance_control_tick_invalid": error / none,
        PerformanceControlTimeInvalid => "performance_control_time_invalid": error / none,
        PerformanceControlTimeOverflow => "performance_control_time_overflow": error / none,
        PerformanceControlWorkloadInvalid => "performance_control_workload_invalid": error / none,
        PerformanceDispatchGateInvalid => "performance_dispatch_gate_invalid": error / none,
        PerformanceDurationOverflow => "performance_duration_overflow": error / none,
        PerformanceFrameGapMissing => "performance_frame_gap_missing": error / none,
        PerformanceHeavyCountOverflow => "performance_heavy_count_overflow": error / none,
        PerformanceInstanceTrackingExhausted => "performance_instance_tracking_exhausted": error / none,
        PerformanceMonitorDisabled => "performance_monitor_disabled": error / none,
        PerformanceMonitorFailureInvalid => "performance_monitor_failure_invalid": error / none,
        PerformanceMonitorUnavailable => "performance_monitor_unavailable": error / none,
        PerformancePipelineActionMissing => "performance_pipeline_action_missing": error / none,
        PerformancePipelineFrameMissing => "performance_pipeline_frame_missing": error / none,
        PerformancePipelineIdentityConflict => "performance_pipeline_identity_conflict": error / none,
        PerformancePipelineIdentityReused => "performance_pipeline_identity_reused": error / none,
        PerformancePipelineInstanceMissing => "performance_pipeline_instance_missing": error / none,
        PerformancePipelineInstanceUnknown => "performance_pipeline_instance_unknown": error / none,
        PerformancePipelineObservationInvalid => "performance_pipeline_observation_invalid": error / none,
        PerformancePipelineRecognitionMissing => "performance_pipeline_recognition_missing": error / none,
        PerformancePipelineSignalInvalid => "performance_pipeline_signal_invalid": error / none,
        PerformancePipelineStartMissing => "performance_pipeline_start_missing": error / none,
        PerformancePipelineTimeInvalid => "performance_pipeline_time_invalid": error / none,
        PerformancePipelineTrackingExhausted => "performance_pipeline_tracking_exhausted": error / none,
        PerformancePressureStreakOverflow => "performance_pressure_streak_overflow": error / none,
        PerformanceProcessSampleMissing => "performance_process_sample_missing": error / none,
        PerformanceSampleCountOverflow => "performance_sample_count_overflow": error / none,
        PerformanceSampleInvalid => "performance_sample_invalid": error / none,
        PerformanceSamplerUnavailable => "performance_sampler_unavailable": error / none,
        PerformanceThresholdInvalid => "performance_threshold_invalid": error / none,
        PlanningDocumentInvalid => "planning_document_invalid": error / none,
        // Workflow #429 R-7a (register §1.233, since 0.12.35; contracts/player-hold.md): the
        // player hold's host codes, registered with the contract; R-7b first emits them.
        PlayerHoldActive => "player_hold_active": error / none,
        PlayerHoldAlreadyHeld => "player_hold_already_held": error / none,
        PlayerHoldAcquiring => "player_hold_acquiring": error / none,
        PlayerHoldReleasing => "player_hold_releasing": error / none,
        PlayerHoldNotHeld => "player_hold_not_held": error / none,
        PlayerHoldExpectationMismatch => "player_hold_expectation_mismatch": error / none,
        PlayerHoldRequestReused => "player_hold_request_reused": error / none,
        PlayerHoldDrainIncomplete => "player_hold_drain_incomplete": error / none,
        PlayerHoldHandbackBusy => "player_hold_handback_busy": error / none,
        PlayerHoldInterrupted => "player_hold_interrupted": warning / none,
        PlayerHoldPersistFailed => "player_hold_persist_failed": error / none,
        PlayerHoldNotDurable => "player_hold_not_durable": error / none,
        PlayerHoldFactInvalid => "player_hold_fact_invalid": error / none,
        PlayerHoldFactUntagged => "player_hold_fact_untagged": error / none,
        PlayerHoldRestored => "player_hold_restored": info / none,
        PlayerHoldDropped => "player_hold_dropped": warning / none,
        PolicyActivityDayOverflow => "policy_activity_day_overflow": error / none,
        PolicyActivityIntervalActive => "policy_activity_interval_active": error / none,
        PolicyActivityIntervalInvalid => "policy_activity_interval_invalid": error / none,
        PolicyActivityProfileMissing => "policy_activity_profile_missing": error / none,
        PolicyActivityTimeOverflow => "policy_activity_time_overflow": error / none,
        PolicyActivityWindowClosed => "policy_activity_window_closed": error / none,
        PolicyAdmissionClockOverflow => "policy_admission_clock_overflow": error / none,
        PolicyAdmissionClockRegressed => "policy_admission_clock_regressed": error / none,
        PolicyAdmissionContextUntrusted => "policy_admission_context_untrusted": error / none,
        PolicyAdmissionEventInvalid => "policy_admission_event_invalid": error / none,
        PolicyApprovalFactMissing => "policy_approval_fact_missing": error / none,
        /// Warning (Workflow #463 U1b fix round 2, since 0.12.63). The break-in of a scheduled
        /// run's pair could not be established before the run executed; the run went on as one
        /// outside its break-in (`contracts/policy-suspension.md`, "Only during a package's
        /// break-in"). Fix round 3: which half, `break_in_problem` ([`BreakInProblem`]).
        PolicyBreakInUnread => "policy_break_in_unread": warning / none,
        PolicyBudgetCounterOverflow => "policy_budget_counter_overflow": error / none,
        PolicyBudgetExhausted => "policy_budget_exhausted": error / budget_or_permission,
        PolicyBudgetReceiptInvalid => "policy_budget_receipt_invalid": error / none,
        PolicyBudgetReceiptMismatch => "policy_budget_receipt_mismatch": error / none,
        PolicyCatalogApprovalConflict => "policy_catalog_approval_conflict": error / none,
        PolicyCatalogMismatch => "policy_catalog_mismatch": error / none,
        PolicyCatalogRevocationInvalid => "policy_catalog_revocation_invalid": error / none,
        PolicyDecisionIdentityConflict => "policy_decision_identity_conflict": error / none,
        PolicyDecisionNotHostEvaluated => "policy_decision_not_host_evaluated": error / none,
        PolicyDetectionBudgetOverflow => "policy_detection_budget_overflow": error / none,
        PolicyDetectionBudgetProfileMismatch => "policy_detection_budget_profile_mismatch": error / none,
        PolicyDetectionBudgetReceiptMismatch => "policy_detection_budget_receipt_mismatch": error / none,
        PolicyDetectionBudgetWindowMismatch => "policy_detection_budget_window_mismatch": error / none,
        PolicyDetectionInstanceMissing => "policy_detection_instance_missing": error / none,
        PolicyDetectionQuotaCacheInvariant => "policy_detection_quota_cache_invariant": error / none,
        PolicyDetectionSignalRuntimeOwned => "policy_detection_signal_runtime_owned": error / none,
        PolicyDetectionTimeInvalid => "policy_detection_time_invalid": error / none,
        PolicyDispatchAdmissionMissing => "policy_dispatch_admission_missing": error / none,
        PolicyDispatchClockIdentityConflict => "policy_dispatch_clock_identity_conflict": error / none,
        PolicyDispatchClockMissing => "policy_dispatch_clock_missing": error / none,
        PolicyDispatchClockRegressed => "policy_dispatch_clock_regressed": error / none,
        PolicyDispatchCompletionIncomplete => "policy_dispatch_completion_incomplete": error / none,
        PolicyDispatchCompletionNotUnique => "policy_dispatch_completion_not_unique": error / none,
        PolicyDispatchIntentMissing => "policy_dispatch_intent_missing": error / none,
        PolicyDispatchIntentNotUnique => "policy_dispatch_intent_not_unique": error / none,
        PolicyDispatchLifecycleInvalid => "policy_dispatch_lifecycle_invalid": error / none,
        PolicyDispatchNotAdmitted => "policy_dispatch_not_admitted": error / none,
        PolicyDispatchNotPinned => "policy_dispatch_not_pinned": error / none,
        PolicyDispatchOrderCorrupt => "policy_dispatch_order_corrupt": error / none,
        PolicyDispatchSequenceConflict => "policy_dispatch_sequence_conflict": error / none,
        PolicyDispatchSnapshotInvalid => "policy_dispatch_snapshot_invalid": error / none,
        PolicyDispatchStateIncomplete => "policy_dispatch_state_incomplete": error / none,
        PolicyDispatchUnknown => "policy_dispatch_unknown": error / none,
        PolicyEvaluationMeasurementOverflow => "policy_evaluation_measurement_overflow": error / none,
        PolicyEvaluationRejected => "policy_evaluation_rejected": error / none,
        /// Warning (ISO-PE, #419). A policy evaluation failed with a failure that is not global
        /// and the Runtime skipped it: nothing was dispatched from it, and the driver evaluates
        /// again at `next_eligible_unix_ms`, `retry_after_ms` later
        /// (`scheduling.evaluation.retry_ms`). Keys `count` (the evaluations in a row that did
        /// not evaluate: the skipped ones and, fix 1, the waits for an outcome projection),
        /// `limit_count` (`scheduling.evaluation.escalate_after`), `retry_after_ms`,
        /// `next_eligible_unix_ms`; the failure is the `caused_by` link.
        PolicyEvaluationSkipped => "policy_evaluation_skipped": warning / none,
        /// Error (ISO-PE, #419). `limit_count` policy evaluations in a row did not evaluate (fix
        /// 1: waits for an outcome projection count) and the latest was skipped: the evaluation
        /// waits for a person to fix its input. The Runtime keeps running and keeps
        /// evaluating every `retry_after_ms`; recorded once per run of skips (keys `count`,
        /// `limit_count`, `retry_after_ms`; the latest failure is the `caused_by` link).
        PolicyEvaluationAwaitingPerson => "policy_evaluation_awaiting_person": error / none,
        PolicyExecutionClockRegressed => "policy_execution_clock_regressed": error / none,
        PolicyExecutionDuplicate => "policy_execution_duplicate": error / none,
        PolicyExecutionIdentityConflict => "policy_execution_identity_conflict": error / none,
        PolicyExecutionLifecycleInvalid => "policy_execution_lifecycle_invalid": error / none,
        PolicyExecutionOutcomeMissing => "policy_execution_outcome_missing": error / none,
        PolicyExecutionRecordMismatch => "policy_execution_record_mismatch": error / none,
        PolicyExecutionRecoveryConflict => "policy_execution_recovery_conflict": error / none,
        PolicyExecutionRecoveryOutcomeConflict => "policy_execution_recovery_outcome_conflict": error / none,
        PolicyExecutionTimeOverflow => "policy_execution_time_overflow": error / none,
        PolicyFactAuthorityConflict => "policy_fact_authority_conflict": error / none,
        PolicyFactPositionMismatch => "policy_fact_position_mismatch": error / none,
        PolicyFactsStale => "policy_facts_stale": error / none,
        PolicyFailureCountOverflow => "policy_failure_count_overflow": error / none,
        PolicyFailureFrameCompareUnavailable => "policy_failure_frame_compare_unavailable": error / none,
        PolicyFailureIdentityUnavailable => "policy_failure_identity_unavailable": error / none,
        PolicyFencingMismatch => "policy_fencing_mismatch": error / none,
        PolicyIdentifierIssueFailed => "policy_identifier_issue_failed": error / none,
        PolicyInputIdentityInvalid => "policy_input_identity_invalid": error / none,
        PolicyInputPositionUnavailable => "policy_input_position_unavailable": error / none,
        PolicyInputsUnconfigured => "policy_inputs_unconfigured": error / none,
        PolicyInstanceDispatchConflict => "policy_instance_dispatch_conflict": error / none,
        PolicyInstanceMetadataUntrusted => "policy_instance_metadata_untrusted": error / none,
        PolicyInstanceSeedEncodeFailed => "policy_instance_seed_encode_failed": error / none,
        PolicyInstanceSeedIdentityConflict => "policy_instance_seed_identity_conflict": error / none,
        PolicyIntentCatalogMismatch => "policy_intent_catalog_mismatch": error / none,
        PolicyLeaseResultInvalid => "policy_lease_result_invalid": error / none,
        PolicyOutcomeAuthorityConflict => "policy_outcome_authority_conflict": error / none,
        PolicyOutcomeFailedRunResidual => "policy_outcome_failed_run_residual": error / none,
        PolicyOutcomeIdentityInvalid => "policy_outcome_identity_invalid": error / none,
        PolicyOutcomeProjectionMismatch => "policy_outcome_projection_mismatch": error / none,
        PolicyOutcomeReplayOrderConflict => "policy_outcome_replay_order_conflict": error / none,
        PolicyOutcomeSnapshotChanged => "policy_outcome_snapshot_changed": error / none,
        PolicyOutcomeTerminalInvalid => "policy_outcome_terminal_invalid": error / none,
        PolicyOutcomeTerminalNotUnique => "policy_outcome_terminal_not_unique": error / none,
        PolicyPoolAuthorityConflict => "policy_pool_authority_conflict": error / none,
        PolicyPoolBindingInvalid => "policy_pool_binding_invalid": error / none,
        // ROUT-L RL-1b (RL-1a review, #386 6399836824 item 1): a configured static pool reading
        // names a pool no composed game declares; it is left out of the evaluation (`pool_id`).
        PolicyPoolReadingUnused => "policy_pool_reading_unused": warning / none,
        PolicyReasonChainMismatch => "policy_reason_chain_mismatch": error / none,
        PolicyRecomputePositionRegressed => "policy_recompute_position_regressed": error / none,
        PolicyRecomputeProjectionInvalid => "policy_recompute_projection_invalid": error / none,
        PolicyRecoveryFailed => "policy_recovery_failed": error / none,
        PolicyResourceMetadataUntrusted => "policy_resource_metadata_untrusted": error / none,
        PolicyRetryBackoffActive => "policy_retry_backoff_active": error / none,
        PolicyRetryRoundEnded => "policy_retry_round_ended": error / none,
        PolicyRetryTimeOverflow => "policy_retry_time_overflow": error / none,
        PolicyRunAdmissionConflict => "policy_run_admission_conflict": error / none,
        PolicyRunAdmissionInvalid => "policy_run_admission_invalid": error / none,
        PolicyRunCatalogIdentityMismatch => "policy_run_catalog_identity_mismatch": error / none,
        PolicyRunCompletedContextMismatch => "policy_run_completed_context_mismatch": error / none,
        PolicyRunContextMismatch => "policy_run_context_mismatch": error / none,
        PolicyRunDecisionMismatch => "policy_run_decision_mismatch": error / none,
        PolicyRunDispatchUnknown => "policy_run_dispatch_unknown": error / none,
        PolicyRunExecutionIdentityMismatch => "policy_run_execution_identity_mismatch": error / none,
        // `policy_run_failure_severity_ambiguous` is retired in 0.12.200 (Workflow #378, the
        // coordinator's ruling of 12-28): a failed run's class comes from its record's failure code
        // and `failure_severe`, no longer from the record's severity.
        PolicyRunFailureStateInvalid => "policy_run_failure_state_invalid": error / none,
        PolicyRunFailureTerminalConflict => "policy_run_failure_terminal_conflict": error / none,
        PolicyRunFailureTerminalInvalid => "policy_run_failure_terminal_invalid": error / none,
        PolicyRunFailureTerminalMismatch => "policy_run_failure_terminal_mismatch": error / none,
        PolicyRunIdentityMismatch => "policy_run_identity_mismatch": error / none,
        PolicyRunIdentityMissing => "policy_run_identity_missing": error / none,
        PolicyRunLeaseFactNotUnique => "policy_run_lease_fact_not_unique": error / none,
        PolicyRunLeaseInstanceMismatch => "policy_run_lease_instance_mismatch": error / none,
        PolicyRunNotAdmitted => "policy_run_not_admitted": error / none,
        PolicyRunOutcomeDeclarationMismatch => "policy_run_outcome_declaration_mismatch": error / none,
        PolicyRunReceiptIdentityMismatch => "policy_run_receipt_identity_mismatch": error / none,
        PolicyRunReceiptInvalid => "policy_run_receipt_invalid": error / none,
        PolicyRunReceiptResultInvalid => "policy_run_receipt_result_invalid": error / none,
        PolicyRunReceiptTerminalMismatch => "policy_run_receipt_terminal_mismatch": error / none,
        PolicyRunReceiptTerminalMissing => "policy_run_receipt_terminal_missing": error / none,
        PolicyRunRecoveryIdentityInvalid => "policy_run_recovery_identity_invalid": error / none,
        PolicyRunReleaseFactNotUnique => "policy_run_release_fact_not_unique": error / none,
        PolicyRunReleaseMissing => "policy_run_release_missing": error / none,
        PolicyRunRequestInvalid => "policy_run_request_invalid": error / none,
        PolicyRunTaskRequestNotUnique => "policy_run_task_request_not_unique": error / none,
        PolicyRunTerminalConflict => "policy_run_terminal_conflict": error / none,
        PolicyRunTerminalDispositionMissing => "policy_run_terminal_disposition_missing": error / none,
        PolicyRunTerminalInvalid => "policy_run_terminal_invalid": error / none,
        PolicyRunTerminalMissing => "policy_run_terminal_missing": error / none,
        PolicyRunTerminalNotUnique => "policy_run_terminal_not_unique": error / none,
        PolicyRuntimeContractInvalid => "policy_runtime_contract_invalid": error / none,
        PolicySchedulingOutcomeCapacityExceeded => "policy_scheduling_outcome_capacity_exceeded": error / none,
        PolicySeedEncodeFailed => "policy_seed_encode_failed": error / none,
        PolicySettlementFactOverflow => "policy_settlement_fact_overflow": error / none,
        PolicySettlementInstanceUnknown => "policy_settlement_instance_unknown": error / none,
        PolicySettlementMissing => "policy_settlement_missing": error / none,
        PolicySettlementOutcomeOverflow => "policy_settlement_outcome_overflow": error / none,
        PolicyStateLedgerIncomplete => "policy_state_ledger_incomplete": error / none,
        PolicyTaskMissing => "policy_task_missing": error / none,
        PolicyTaskPaused => "policy_task_paused": error / none,
        PolicyTaskRequestInvalid => "policy_task_request_invalid": error / none,
        PolicyTaskRequestOriginMismatch => "policy_task_request_origin_mismatch": error / none,
        PolicyTimeOverflow => "policy_time_overflow": error / none,
        PolicyTrustedContextMismatch => "policy_trusted_context_mismatch": error / none,
        PoolFactInvalidationBindingMissing => "pool_fact_invalidation_binding_missing": error / none,
        PpocrDiagnosticInvalid => "ppocr_diagnostic_invalid": error / none,
        PpocrDiagnosticVerifiedEventMissing => "ppocr_diagnostic_verified_event_missing": error / none,
        PpocrDiagnosticWriteFailed => "ppocr_diagnostic_write_failed": error / none,
        PpocrOriginalErrorEncodeFailed => "ppocr_original_error_encode_failed": error / none,
        PreemptedTransferRemainedDestructive => "preempted_transfer_remained_destructive": error / none,
        PreemptionActiveLeaseMissing => "preemption_active_lease_missing": error / none,
        PreemptionStateMismatch => "preemption_state_mismatch": error / none,
        ProcedureBindingDigestMismatch => "procedure_binding_digest_mismatch": error / none,
        ProcedureBindingDigestMissing => "procedure_binding_digest_missing": error / none,
        ProcedureBindingEncodeFailed => "procedure_binding_encode_failed": error / none,
        ProcedureBindingEventInvalid => "procedure_binding_event_invalid": error / none,
        ProcedureDecisionIdentityDuplicate => "procedure_decision_identity_duplicate": error / none,
        ProcedureDecisionIdentityEncodeFailed => "procedure_decision_identity_encode_failed": error / none,
        ProcedureDecisionIdentityInvalid => "procedure_decision_identity_invalid": error / none,
        ProcedureIntentAlreadyBound => "procedure_intent_already_bound": error / none,
        ProcedureManifestAliasDuplicate => "procedure_manifest_alias_duplicate": error / none,
        ProcedureManifestEmpty => "procedure_manifest_empty": error / none,
        ProcedureManifestTokenInvalid => "procedure_manifest_token_invalid": error / none,
        ProcedureManifestUnconfigured => "procedure_manifest_unconfigured": error / none,
        ProcedureOperationMismatch => "procedure_operation_mismatch": error / none,
        ProcedureReasonChainIdentityMismatch => "procedure_reason_chain_identity_mismatch": error / none,
        ProcedureReasonChainMissing => "procedure_reason_chain_missing": error / none,
        ProcedureYieldPointsMismatch => "procedure_yield_points_mismatch": error / none,
        ProjectDecisionCountOverflow => "project_decision_count_overflow": error / none,
        ProjectDecisionPageMissing => "project_decision_page_missing": error / none,
        ProjectInterfaceCountOverflow => "project_interface_count_overflow": error / none,
        ProjectInterfaceV1RequiresV3 => "project_interface_v1_requires_v3": error / none,
        ProjectInterfaceV2RequiresV3 => "project_interface_v2_requires_v3": error / none,
        ProjectSnapshotPositionMismatch => "project_snapshot_position_mismatch": error / none,
        ProposalActivationMismatch => "proposal_activation_mismatch": error / none,
        ProposalActiveCatalogChanged => "proposal_active_catalog_changed": error / none,
        ProposalActiveCatalogUnavailable => "proposal_active_catalog_unavailable": error / none,
        ProposalApprovalMissing => "proposal_approval_missing": error / none,
        ProposalAuthorizationInvalid => "proposal_authorization_invalid": error / none,
        ProposalBaseCatalogChanged => "proposal_base_catalog_changed": error / none,
        ProposalBaseCatalogUnavailable => "proposal_base_catalog_unavailable": error / none,
        ProposalBaseDocumentInvalid => "proposal_base_document_invalid": error / none,
        ProposalBaseSourcesUnavailable => "proposal_base_sources_unavailable": error / none,
        ProposalCatalogCompileFailed => "proposal_catalog_compile_failed": error / none,
        // In composer mode the catalog is composed only from the packages' schedule files, so a
        // proposal is neither compiled nor promoted; the request is refused and the Runtime keeps
        // running.
        ProposalCatalogComposed => "proposal_catalog_composed": error / none,
        ProposalCatalogShapeInvalid => "proposal_catalog_shape_invalid": error / none,
        ProposalDocumentEncodeFailed => "proposal_document_encode_failed": error / none,
        ProposalPatchIndexInvalid => "proposal_patch_index_invalid": error / none,
        ProposalPatchParentInvalid => "proposal_patch_parent_invalid": error / none,
        ProposalPatchParentMissing => "proposal_patch_parent_missing": error / none,
        ProposalPatchPathInvalid => "proposal_patch_path_invalid": error / none,
        ProposalPatchTargetConflict => "proposal_patch_target_conflict": error / none,
        ProposalPatchValueInvalid => "proposal_patch_value_invalid": error / none,
        ProposalPatchValueMissing => "proposal_patch_value_missing": error / none,
        ProposalPreviewInvalid => "proposal_preview_invalid": error / none,
        ProposalPromotionInvalid => "proposal_promotion_invalid": error / none,
        ProposalReportUnverified => "proposal_report_unverified": error / none,
        ProposalRequiresHumanSpecification => "proposal_requires_human_specification": error / none,
        ProposalTargetHashMissing => "proposal_target_hash_missing": error / none,
        ProposalTargetVersionMismatch => "proposal_target_version_mismatch": error / none,
        ProposalTaskIdentityConflict => "proposal_task_identity_conflict": error / none,
        ProposalTasksShapeInvalid => "proposal_tasks_shape_invalid": error / none,
        ProposalTemplateApprovalMissing => "proposal_template_approval_missing": error / none,
        ProposalTemplateShapeInvalid => "proposal_template_shape_invalid": error / none,
        ProposalTemplateUnknown => "proposal_template_unknown": error / none,
        QueueGrantTerminalMissing => "queue_grant_terminal_missing": error / none,
        QueuedRequestCollision => "queued_request_collision": error / none,
        QueuedRequestConnectionMismatch => "queued_request_connection_mismatch": error / none,
        QueuedRequestContextInvalid => "queued_request_context_invalid": error / none,
        QueuedRequestContextMissing => "queued_request_context_missing": error / none,
        QueuedRequestIdentityMismatch => "queued_request_identity_mismatch": error / none,
        QueuedRequestInstanceMismatch => "queued_request_instance_mismatch": error / none,
        ReadonlyCapabilityIssueFailed => "readonly_capability_issue_failed": error / none,
        ReadonlyObservationInvalid => "readonly_observation_invalid": error / none,
        RecoveryAdmissionDenied => "recovery_admission_denied": error / none,
        RecoveryAndroidNotBooted => "recovery_android_not_booted": error / environment_fault,
        RecoveryApplicationStopRequestInvalid => "recovery_application_stop_request_invalid": error / none,
        RecoveryCaptureUnavailable => "recovery_capture_unavailable": error / environment_fault,
        RecoveryEnvironmentNotReady => "recovery_environment_not_ready": error / environment_fault,
        RecoveryInputUnavailable => "recovery_input_unavailable": error / environment_fault,
        RecoveryLadderAdbNotReady => "recovery_ladder_adb_not_ready": error / environment_fault,
        RecoveryLadderClaimRequestInvalid => "recovery_ladder_claim_request_invalid": error / none,
        RecoveryLadderContinuationGrantedEarly => "recovery_ladder_continuation_granted_early": error / none,
        RecoveryLadderDrainRequested => "recovery_ladder_drain_requested": error / planned_stop,
        RecoveryLadderInstanceMissing => "recovery_ladder_instance_missing": error / none,
        RecoveryLadderPackageMissing => "recovery_ladder_package_missing": error / declaration_error,
        RecoveryLadderRecoveryPackageMissing => "recovery_ladder_recovery_package_missing": error / declaration_error,
        RecoveryLadderShutdownRequested => "recovery_ladder_shutdown_requested": error / planned_stop,
        RecoveryLadderStartupPackageMissing => "recovery_ladder_startup_package_missing": error / declaration_error,
        RecoveryPreparationUnconfirmed => "recovery_preparation_unconfirmed": error / environment_fault,
        RecoveryReadinessAdbUnconfirmed => "recovery_readiness_adb_unconfirmed": error / environment_fault,
        RecoveryRungResultInvalid => "recovery_rung_result_invalid": error / none,
        RecoveryRungTargetNotReached => "recovery_rung_target_not_reached": error / pack_logic_mismatch,
        RecoveryStartMissing => "recovery_start_missing": error / none,
        RecoveryStopMissing => "recovery_stop_missing": error / none,
        RecoveryStopUnconfirmed => "recovery_stop_unconfirmed": error / environment_fault,
        ReleaseFactIdentityConflict => "release_fact_identity_conflict": fatal / none,
        ReleaseFailureFactUndurable => "release_failure_fact_undurable": error / none,
        ReleaseFailureIdentityMismatch => "release_failure_identity_mismatch": fatal / none,
        ReleaseIntentOriginInvalid => "release_intent_origin_invalid": fatal / none,
        ReleaseIntentOutcomeOrderInvalid => "release_intent_outcome_order_invalid": fatal / none,
        ReleaseIntentPayloadInvalid => "release_intent_payload_invalid": fatal / none,
        ReleaseOutcomeIdentityMismatch => "release_outcome_identity_mismatch": fatal / none,
        ReleaseOutcomePayloadInvalid => "release_outcome_payload_invalid": fatal / none,
        ReleaseRecoveryCursorInvalid => "release_recovery_cursor_invalid": error / none,
        ReleaseRecoveryMemberInvalid => "release_recovery_member_invalid": error / none,
        ReleaseTransitionEffectUnresolved => "release_transition_effect_unresolved": fatal / none,
        RequestTerminalEventDuplicated => "request_terminal_event_duplicated": error / none,
        RequestTerminalEventMissing => "request_terminal_event_missing": error / none,
        ResourceCloseInstanceMissing => "resource_close_instance_missing": error / none,
        ResourceTargetViewInstanceUnconfigured => "resource_target_view_instance_unconfigured": error / none,
        ResourceTargetViewInternal => "resource_target_view_internal": error / none,
        ResourceTargetViewInvalid => "resource_target_view_invalid": error / none,
        ResourceTargetViewPolicyInconsistent => "resource_target_view_policy_inconsistent": error / none,
        ResourceTargetViewPolicyUnreadable => "resource_target_view_policy_unreadable": error / none,
        // Workflow #428 S168-4: a publication of a key under `inventory.list.` other than the
        // host's own list reading, refused before the fact write gate (key `fact_key`).
        ListReadingKeyReserved => "list_reading_key_reserved": error / none,
        ResourceTargetsFormalEntryRequired => "resource_targets_formal_entry_required": error / none,
        ResourceTargetsKeyReserved => "resource_targets_key_reserved": error / none,
        ResourceTargetsRecordInvalid => "resource_targets_record_invalid": error / none,
        ResourceTargetsRejected => "resource_targets_rejected": error / none,
        // Workflow #455 RR2 (register §1.537; `contracts/instance-fact-store.md`, "Goal records
        // facts"): the key `session.goal_records` mirrors `session.resource_targets`, whose three
        // codes above name that key: its formal entry, its reservation in the projection's inputs
        // and a record the Runtime built that its reader does not take.
        GoalRecordsFormalEntryRequired => "goal_records_formal_entry_required": error / none,
        GoalRecordsKeyReserved => "goal_records_key_reserved": error / none,
        GoalRecordsRecordInvalid => "goal_records_record_invalid": error / none,
        RestoreArtifactSizeOverflow => "restore_artifact_size_overflow": error / none,
        RestoreSourceChanged => "restore_source_changed": error / none,
        RestoreStateHasAdvanced => "restore_state_has_advanced": error / none,
        RestoreTargetExists => "restore_target_exists": error / none,
        RestoreWouldDiscardNewEvents => "restore_would_discard_new_events": error / none,
        RestoredProjectionMismatch => "restored_projection_mismatch": error / none,
        RestoredStateMismatch => "restored_state_mismatch": error / none,
        RunIdIssueFailed => "run_id_issue_failed": error / none,
        RuntimeAcceptFailed => "runtime_accept_failed": error / none,
        RuntimeAcceptSpawnFailed => "runtime_accept_spawn_failed": error / none,
        RuntimeBindFailed => "runtime_bind_failed": error / none,
        RuntimeComponentAlreadyPrepared => "runtime_component_already_prepared": error / none,
        RuntimeComponentNotPrepared => "runtime_component_not_prepared": error / none,
        RuntimeConnectionPanicked => "runtime_connection_panicked": error / none,
        RuntimeConnectionSpawnFailed => "runtime_connection_spawn_failed": error / none,
        RuntimeDebugContextConflict => "runtime_debug_context_conflict": error / none,
        RuntimeDebugContextMissing => "runtime_debug_context_missing": error / none,
        RuntimeDebugContextMissingAfterTerminal => "runtime_debug_context_missing_after_terminal": error / none,
        RuntimeEvidenceExportConflict => "runtime_evidence_export_conflict": error / none,
        RuntimeFactCapacityExceeded => "runtime_fact_capacity_exceeded": error / none,
        RuntimeFactInstanceUnknown => "runtime_fact_instance_unknown": error / none,
        RuntimeFactMissing => "runtime_fact_missing": error / none,
        RuntimeFactSnapshotTooLargeForFrame => "runtime_fact_snapshot_too_large_for_frame": error / none,
        // Workflow #389 MCP-4: an instance fact read whose reply exceeds one IPC frame.
        InstanceFactSnapshotTooLargeForFrame => "instance_fact_snapshot_too_large_for_frame": error / none,
        // Workflow #384 D2-S5: a fact refresh status read whose reply exceeds one IPC frame.
        RuntimeFactRefreshStatusTooLargeForFrame => "runtime_fact_refresh_status_too_large_for_frame": error / none,
        // Workflow #386 SR-6b, MCP-19a: a schedule explanation read whose reply exceeds one IPC
        // frame.
        RuntimeScheduleExplanationTooLargeForFrame => "runtime_schedule_explanation_too_large_for_frame": error / none,
        /// Error (Workflow #503 FACT-P, since 0.12.105). A read that changes nothing (class read,
        /// no G14 copy) whose answer, encoded as its connection would write it, takes more bytes
        /// (`actual_bytes`) than one frame carries (`limit_bytes`), and that no cut of a
        /// subscription batch brings within it (fix round 1: the batch's first event alone passes
        /// it, named by `ledger_sequence`, or the cut, measured once more, still does): Denied,
        /// nothing of the answer is sent, nothing is changed or recorded, the connection goes on.
        /// Before it the frame write failed and the connection ended without a receipt.
        RuntimeReadTooLargeForFrame => "runtime_read_too_large_for_frame": error / none,
        RuntimeFactStale => "runtime_fact_stale": error / none,
        RuntimeFactStoreDesync => "runtime_fact_store_desync": error / none,
        RuntimeFrameEncodeFailed => "runtime_frame_encode_failed": error / none,
        RuntimeFrameLengthInvalid => "runtime_frame_length_invalid": error / none,
        RuntimeFrameReadFailed => "runtime_frame_read_failed": error / none,
        RuntimeFrameTimeout => "runtime_frame_timeout": error / none,
        RuntimeFrameTruncated => "runtime_frame_truncated": error / none,
        RuntimeFrameWriteFailed => "runtime_frame_write_failed": error / none,
        RuntimeHostClosed => "runtime_host_closed": error / none,
        RuntimeInfoCreateFailed => "runtime_info_create_failed": error / none,
        RuntimeInfoEncodeFailed => "runtime_info_encode_failed": error / none,
        RuntimeInfoParentMissing => "runtime_info_parent_missing": error / none,
        RuntimeInfoPublishFailed => "runtime_info_publish_failed": error / none,
        RuntimeInfoRemoveFailed => "runtime_info_remove_failed": error / none,
        RuntimeInfoReplaceFailed => "runtime_info_replace_failed": error / none,
        RuntimeInfoTempRemoveFailed => "runtime_info_temp_remove_failed": error / none,
        RuntimeInfoWriteFailed => "runtime_info_write_failed": error / none,
        RuntimeInstanceIdentityMismatch => "runtime_instance_identity_mismatch": error / none,
        RuntimeInstanceRegistryIncomplete => "runtime_instance_registry_incomplete": error / none,
        RuntimeListenerAddressFailed => "runtime_listener_address_failed": error / none,
        RuntimeListenerConfigFailed => "runtime_listener_config_failed": error / none,
        /// Error. A Runtime monitor thread could not be spawned: the monitor probe at the host's
        /// start, or the emulator watch (emu-watch). The Runtime halts.
        RuntimeMonitorSpawnFailed => "runtime_monitor_spawn_failed": error / none,
        /// Error. The thread of the task package admission after start could not be started;
        /// the start fails (Workflow #386 SR-3).
        RuntimePackAdmissionSpawnFailed => "runtime_pack_admission_spawn_failed": error / none,
        RuntimePerformanceSpawnFailed => "runtime_performance_spawn_failed": error / none,
        RuntimeProtocolInvalid => "runtime_protocol_invalid": error / none,
        RuntimeReferenceLeaked => "runtime_reference_leaked": error / none,
        /// Info. A shutdown request was accepted: who asked and when, one report line written
        /// after the request's `runtime.lifecycle_observed` record and before the stop is raised
        /// (keys `source`, `actor`, the request envelope's; `channel` and `via` as the door tagged
        /// the request, `channel` absent for a request that passed no door, `via` only where the
        /// binding names one; `request_id`; `at_unix_ms`, the record's time). A refused request
        /// makes none.
        RuntimeShutdownAccepted => "runtime_shutdown_accepted": info / none,
        RuntimeShutdownDenied => "runtime_shutdown_denied": error / none,
        /// Error (Workflow #503 SD-1, since 0.12.83). A shutdown request of this Runtime's own
        /// target found nothing that refuses it but lifecycle work in flight on other threads, and
        /// that work did not end within the request's settle: the settling window opens (no new
        /// policy cycle, no new performance tick, until it ends by itself or a shutdown is
        /// accepted), and the request is refused with `retry_after_ms`, when to ask again. Its
        /// Runtime error code is `runtime_busy`.
        RuntimeShutdownSettling => "runtime_shutdown_settling": error / none,
        RuntimeSocketModeFailed => "runtime_socket_mode_failed": error / none,
        RuntimeStatePoisoned => "runtime_state_poisoned": error / none,
        RuntimeStatusProjectionInvalid => "runtime_status_projection_invalid": error / none,
        RuntimeStatusQueueCountOverflow => "runtime_status_queue_count_overflow": error / none,
        RuntimeStopping => "runtime_stopping": error / none,
        RuntimeSweeperSpawnFailed => "runtime_sweeper_spawn_failed": error / none,
        RuntimeTaskOutcomeConflict => "runtime_task_outcome_conflict": error / none,
        RuntimeTaskTerminalMissing => "runtime_task_terminal_missing": error / none,
        RuntimeThreadPanicked => "runtime_thread_panicked": error / none,
        SafeResetActionIdMissing => "safe_reset_action_id_missing": error / none,
        SafeResetDurableStateInconsistent => "safe_reset_durable_state_inconsistent": error / none,
        SafeResetInputResultInvalid => "safe_reset_input_result_invalid": error / none,
        SafeResetPreviousAttemptIncomplete => "safe_reset_previous_attempt_incomplete": error / none,
        SafeResetRequestIdReused => "safe_reset_request_id_reused": error / none,
        SafeResetRequestIdentityReused => "safe_reset_request_identity_reused": error / none,
        SavedOcrDeadlineExceeded => "saved_ocr_deadline_exceeded": error / none,
        SavedOcrDeadlineOverflow => "saved_ocr_deadline_overflow": error / none,
        SavedOcrEvaluationFailed => "saved_ocr_evaluation_failed": error / none,
        SavedOcrPackageInvalid => "saved_ocr_package_invalid": error / none,
        SavedOcrProviderUnavailable => "saved_ocr_provider_unavailable": error / none,
        SavedOcrSerializationFailed => "saved_ocr_serialization_failed": error / none,
        SavedOcrVerifiedEventMissing => "saved_ocr_verified_event_missing": error / none,
        SavedSourceArtifactBudget => "saved_source_artifact_budget": error / none,
        SavedSourceArtifactEvicted => "saved_source_artifact_evicted": error / none,
        SavedSourceArtifactEvictionFailed => "saved_source_artifact_eviction_failed": error / none,
        SavedSourceArtifactMismatch => "saved_source_artifact_mismatch": error / none,
        SavedSourceArtifactPendingEviction => "saved_source_artifact_pending_eviction": error / none,
        SavedSourceArtifactUnverified => "saved_source_artifact_unverified": error / none,
        SavedSourceCaptureInvalid => "saved_source_capture_invalid": error / none,
        SavedSourceEventMismatch => "saved_source_event_mismatch": error / none,
        SavedSourceIncomplete => "saved_source_incomplete": error / none,
        SavedSourceIsTarget => "saved_source_is_target": error / none,
        SavedSourceLedgerUnavailable => "saved_source_ledger_unavailable": error / none,
        SavedSourceLinksMismatch => "saved_source_links_mismatch": error / none,
        SavedSourceLockUnavailable => "saved_source_lock_unavailable": error / none,
        SavedSourceNotFrozen => "saved_source_not_frozen": error / none,
        SavedSourcePositionInvalid => "saved_source_position_invalid": error / none,
        SavedSourceRootUnavailable => "saved_source_root_unavailable": error / none,
        SavedTargetLedgerUnavailable => "saved_target_ledger_unavailable": error / none,
        SchedulerCleanupStateMismatch => "scheduler_cleanup_state_mismatch": error / none,
        SchedulingAlreadyPaused => "scheduling_already_paused": error / none,
        SchedulingNotPaused => "scheduling_not_paused": error / none,
        SchedulingPauseDrainCountOverflow => "scheduling_pause_drain_count_overflow": error / none,
        SchedulingPauseDrainDeadlineOverflow => "scheduling_pause_drain_deadline_overflow": error / none,
        SchedulingPauseDrainIncomplete => "scheduling_pause_drain_incomplete": error / none,
        SchedulingPauseDrainInterrupted => "scheduling_pause_drain_interrupted": error / none,
        SchedulingPauseDraining => "scheduling_pause_draining": error / none,
        SchedulingPauseEpochEncodeFailed => "scheduling_pause_epoch_encode_failed": error / none,
        SchedulingPauseFactClockOverflow => "scheduling_pause_fact_clock_overflow": error / none,
        SchedulingPauseFactInvalid => "scheduling_pause_fact_invalid": fatal / none,
        SchedulingPauseOriginMissing => "scheduling_pause_origin_missing": error / none,
        SchedulingPauseOwnerEpochMismatch => "scheduling_pause_owner_epoch_mismatch": error / none,
        SchedulingPausePersistFailed => "scheduling_pause_persist_failed": error / none,
        SchedulingPauseReleaseBusy => "scheduling_pause_release_busy": error / none,
        SchedulingPauseReleaseInterrupted => "scheduling_pause_release_interrupted": error / none,
        SchedulingPauseReleasing => "scheduling_pause_releasing": error / none,
        SchedulingPauseRevisionMismatch => "scheduling_pause_revision_mismatch": error / none,
        SchedulingPauseRevisionOverflow => "scheduling_pause_revision_overflow": error / none,
        SchedulingPauseStateInvalid => "scheduling_pause_state_invalid": error / none,
        SchedulingPauseStateLost => "scheduling_pause_state_lost": error / none,
        StartupPackageAdbNotReady => "startup_package_adb_not_ready": error / environment_fault,
        StartupPackageAdmissionFailed => "startup_package_admission_failed": error / declaration_error,
        StartupPackageClaimRequestInvalid => "startup_package_claim_request_invalid": error / none,
        StartupPackageInstanceMismatch => "startup_package_instance_mismatch": error / none,
        StartupPackageInstanceUnknown => "startup_package_instance_unknown": error / none,
        StartupPackageMissing => "startup_package_missing": error / declaration_error,
        StartupPackageRequestInvalid => "startup_package_request_invalid": error / none,
        StartupPackageRequiresPhysicalInstance => "startup_package_requires_physical_instance": error / none,
        StrategicCatalogUnavailable => "strategic_catalog_unavailable": error / none,
        StrategicEvidenceInvalid => "strategic_evidence_invalid": error / none,
        StrategicEvidenceMismatch => "strategic_evidence_mismatch": error / none,
        StrategicEvidenceUnverified => "strategic_evidence_unverified": error / none,
        StrategicReportEncodeFailed => "strategic_report_encode_failed": error / none,
        StrategicReportIdentityConflict => "strategic_report_identity_conflict": error / none,
        StrategicReportPositionUnavailable => "strategic_report_position_unavailable": error / none,
        StrategicSignalIdentityEncodeFailed => "strategic_signal_identity_encode_failed": error / none,
        StrategyCatalogSourceInvalid => "strategy_catalog_source_invalid": error / none,
        StrategyPatchBudgetExceeded => "strategy_patch_budget_exceeded": error / none,
        StrategyPatchEncodeFailed => "strategy_patch_encode_failed": error / none,
        StrategyPatchInvalid => "strategy_patch_invalid": error / none,
        StrategyPlanShapeInvalid => "strategy_plan_shape_invalid": error / none,
        StrategyProposalInvalid => "strategy_proposal_invalid": error / none,
        StrategyVersionPatchInvalid => "strategy_version_patch_invalid": error / none,
        StuckRecoveryInstanceUnknown => "stuck_recovery_instance_unknown": error / none,
        // `suspended_ledger_incomplete` is retired in 0.12.205: the suspension report reads the
        // SQLite ledger alone, and a read its deadline cuts gives a report that names what it left
        // out. A root still in segment format is `suspended_ledger_unavailable`.
        SuspendedLedgerUnavailable => "suspended_ledger_unavailable": error / none,
        SyntheticRequestInvalid => "synthetic_request_invalid": error / none,
        SystemClockOverflow => "system_clock_overflow": error / none,
        TaskIdIssueFailed => "task_id_issue_failed": error / none,
        TaskIdTooLongForFacts => "task_id_too_long_for_facts": error / none,
        TerminalAlreadyCommitted => "terminal_already_committed": error / none,
        UnknownEmulatorCapability => "unknown_emulator_capability": error / none,
        // Workflow #378 A3 (ledger revision 3): the outcomes of records whose former
        // reason or code was an unregistered spelling. Pending (B2 settles them).
        RecoveryRungSkippedNoRecoveryPackage => "recovery_rung_skipped_no_recovery_package": info / none,
        RecoveryRungSkippedNoStartupPackage => "recovery_rung_skipped_no_startup_package": info / none,
        RecoveryRungSkippedNoEmulatorControl => "recovery_rung_skipped_no_emulator_control": info / none,
        RecoveryRungSkippedCaptureUnavailable => "recovery_rung_skipped_capture_unavailable": info / none,
        RecoveryRungSkippedInputUnavailable => "recovery_rung_skipped_input_unavailable": info / none,
        RecoveryRungSkippedAdbUnavailable => "recovery_rung_skipped_adb_unavailable": info / none,
        // Workflow #513 A3 (0.12.137): `session_timeout`, the response the agent dispatcher
        // recorded for a session past `agent_dispatcher.max_session_ms`, is retired with it.
        RecoveryLadderExhausted => "recovery_ladder_exhausted": error / environment_fault,
        RecoveryLadderInterrupted => "recovery_ladder_interrupted": warning / planned_stop,
        // ---- #389 U-0 registrations (pending): the unified interface's host codes, registered
        // ahead of the slices that emit them (contracts/runtime-interface.md, "Outcome codes").
        /// Error. From U-6, an unbound connection sent a request other than the handshake;
        /// receipt only, no ledger record (keys `operation`).
        ChannelBindingMissing => "channel_binding_missing": error / none,
        /// Error. A second BindChannel on one connection (keys `channel`). Emitted from U-2.
        ChannelBindingExists => "channel_binding_exists": error / none,
        /// Error. From U-6, the gate does not take this request kind on this channel (keys
        /// `operation`, `channel`).
        ChannelRequestRefused => "channel_request_refused": error / none,
        // `lab_module_not_installed` and `lab_module_option_disabled`, planned for U-6's gate,
        // which was not built, are retired in 0.12.181 (Workflow #378, the coordinator's ruling of
        // 12-20): the gate judges no Lab option (contracts/lab-two-entries.md section 2.5), and
        // nothing emitted them.
        // Workflow #434 LAB-6S4a: `upgrade_state_entered`, `upgrade_state_cancelled`,
        // `upgrade_state_released`, `upgrade_state_requester_disconnected` and
        // `upgrade_state_aborted` are retired in 0.12.63 with `UpgradeState`, which answered
        // `not_implemented` and so never emitted them.
        /// Success. LoadPack (keys `package_id`). Emitted from U-3, as are the five codes below.
        PackRegistryLoaded => "pack_registry_loaded": success / none,
        /// Success. UnloadPack, after stopping the runs that used the package (keys
        /// `package_id`).
        PackRegistryUnloaded => "pack_registry_unloaded": success / none,
        /// Error. The package is neither in the loaded-pack table nor in the configuration
        /// (keys `package_id`).
        PackRegistryEntryUnknown => "pack_registry_entry_unknown": error / none,
        /// Error. A replacing binding changes the entry's run mode (keys `package_id`).
        PackRegistryEntryInvalid => "pack_registry_entry_invalid": error / none,
        /// Info. A Runtime requester met an unloaded package: deferred or skipped (keys
        /// `package_id`; optional `instance_id`).
        PackRegistryNotLoaded => "pack_registry_not_loaded": info / none,
        /// Info. An unload withdrew an admitted, unstarted dispatch (keys `package_id`;
        /// optional `request_id`, `instance_id`).
        PackRegistryDispatchWithdrawn => "pack_registry_dispatch_withdrawn": info / none,
        // ---- end of #389 U-0 registrations
        // ---- Workflow #373 NAV-6 (standard-pack root, shared interrupt pages): begin
        /// Info. A standard-pack game root's registry was read at startup, or a run's
        /// preparation read one that differs from the last (keys `game`, `count`; optional
        /// `added_package_ids`, `removed_package_ids`).
        StandardPackRegistered => "standard_pack_registered": info / none,
        /// Error. A standard-pack game directory or root file could not be read; the OS error
        /// is the cause (key `path`; optional `game`, absent when the root itself cannot be
        /// listed).
        StandardPackRootUnreadable => "standard_pack_root_unreadable": error / declaration_error,
        /// Error. A standard-pack package named for a part in a run is not of the run's server,
        /// cannot be admitted or is not eligible (keys `package_id`, `navigation_role`,
        /// `navigation_problem`).
        ContainedTaskNavigationPackageInvalid => "contained_task_navigation_package_invalid": error / declaration_error,
        /// Info. A shared interrupt page was handled (keys `page_id`, `count`).
        ContainedTaskInterruptHandled => "contained_task_interrupt_handled": info / none,
        /// Warning. One frame matched two or more shared interrupt pages; none was handled
        /// (keys `page_ids`).
        ContainedTaskInterruptAmbiguous => "contained_task_interrupt_ambiguous": warning / none,
        /// Error. A shared interrupt page was seen once more than the run may handle it (keys
        /// `page_id`, `count`, `limit_count`).
        ContainedTaskInterruptLimitReached => "contained_task_interrupt_limit_reached": error / pack_logic_mismatch,
        /// Error. A shared interrupt page whose `then` is `end_run` was handled, or (Workflow #463
        /// INT-1) met where its entry names no handler (keys `page_id`).
        ContainedTaskInterruptEscalated => "contained_task_interrupt_escalated": error / pack_logic_mismatch,
        /// Error. Workflow #411 B43: a shared interrupt page whose `limit_cause` is
        /// `environment` was seen once more than its `max_per_run` (keys `page_id`, `count`,
        /// `limit_count`); rerun only, it never accumulates toward a pause.
        ContainedTaskInterruptEnvironmentLimitReached => "contained_task_interrupt_environment_limit_reached": error / budget_or_permission,
        // ---- Workflow #373 NAV-6: end
        // ---- Workflow #463 INT-1 (register §1.473): begin
        /// Error. A shared interrupt page whose `interrupts.json` entry declares `result`
        /// `environment_reset` ended the run (`then: end_run`), after its handler or, where the
        /// entry names none, at once with nothing pressed: the environment took the game out of
        /// the task (keys `page_id`). Named outside the prefix whose failures accumulate, so it is
        /// rerun only; no default trigger item reads its class.
        ContainedTaskEnvironmentReset => "contained_task_environment_reset": error / budget_or_permission,
        // ---- Workflow #463 INT-1: end
        // ---- Workflow #357 DB-1 (shared tables, M-357a v1.1 §2.2, register §1.65 TB3): begin
        /// Warning. A column of a standard-pack table declares `valid_until_unix_s` and that
        /// second has passed: every cell of the column reads `null` (keys `game`, `path`,
        /// `table_column`). A note of check-config.
        StandardPackTableColumnExpired => "standard_pack_table_column_expired": warning / none,
        /// Workflow #357 DB-2 (K1): a run's select step declares a table its game root lacks.
        StandardPackTableMissing => "standard_pack_table_missing": error / declaration_error,
        /// Workflow #357 DB-2 (K2): a table differs from its document's declaration.
        StandardPackTableMismatch => "standard_pack_table_mismatch": error / declaration_error,
        /// Info. Workflow #357 DB-2 (register §1.244): a run read this table for its select steps
        /// (keys `game`, `path`, `actual_sha256`).
        StandardPackTableRead => "standard_pack_table_read": info / none,
        // ---- Workflow #357 DB-1: end
        // ---- Workflow #373 NAV-5 (full-match entry routing, M-373 §5, §9.1): begin
        /// Info. A locate of the entry gate matched exactly one page of `pages.json` (keys
        /// `page_id`, `count`: the locate's number).
        ContainedTaskNavigationLocated => "contained_task_navigation_located": info / none,
        /// Warning. A locate matched no page of `pages.json`; the recovery chain's next step
        /// runs (keys `count`).
        ContainedTaskNavigationPageUnrecognized => "contained_task_navigation_page_unrecognized": warning / none,
        /// Warning. A locate matched more than one page of `pages.json`; none is picked and the
        /// recovery chain's next step runs (keys `page_ids`).
        ContainedTaskNavigationPageAmbiguous => "contained_task_navigation_page_ambiguous": warning / none,
        /// Warning. No edge of the run's server leads from the located page to the entry; the
        /// recovery chain's next step runs (keys `page_id`).
        ContainedTaskNavigationRouteMissing => "contained_task_navigation_route_missing": warning / none,
        /// Warning. After an edge's package ran, the feature package did not see the edge's `to`
        /// page within the package's step timeout; the run locates again (keys `package_id`,
        /// `page_id`).
        ContainedTaskNavigationHopUnconfirmed => "contained_task_navigation_hop_unconfirmed": warning / none,
        /// Warning. The run's entry pages are not all pages of `pages.json`, so its entry gate
        /// does not navigate (keys `page_ids`).
        ContainedTaskNavigationEntryUnlisted => "contained_task_navigation_entry_unlisted": warning / none,
        /// Error. The navigation reached the run's entry by the page list, and the package's own
        /// recheck did not pass (keys `page_ids`).
        ContainedTaskNavigationEntryUnconfirmed => "contained_task_navigation_entry_unconfirmed": error / pack_logic_mismatch,
        /// Error. An entry gate's 16 locates or 16 hops, or the run's 1000 steps, are spent
        /// (keys `navigation_limit`, `count`, `limit_count`).
        ContainedTaskNavigationLimitReached => "contained_task_navigation_limit_reached": error / budget_or_permission,
        // ---- Workflow #373 NAV-5: end
        /// Error. A performance observation event the contract refused was dropped and the
        /// performance monitor degraded instead of ending the Runtime (keys `event_type`; its
        /// `caused_by` link is the contract's sanitization outcome; Workflow #378 A2-P).
        PerformanceEventRejected => "performance_event_rejected": error / none,
        /// Error. The host could not build a runtime receipt (A2-P: was the client's
        /// `runtime_receipt_invalid`).
        RuntimeReceiptBuildFailed => "runtime_receipt_build_failed": error / none,
        /// Info. Workflow #378 A2-P (keys `fact_key`, `unknown_reason`).
        PlanningFactUnknown => "planning_fact_unknown": info / none,
        /// Info. Workflow #378 A2-P.
        StrategicFeasibilityRed => "strategic_feasibility_red": info / none,
        /// Info. Workflow #378 A2-P.
        StrategicTimelineReached => "strategic_timeline_reached": info / none,
        /// Warning. Workflow #378 A2-P (keys `fact_key`).
        PolicyInstanceFactMissing => "policy_instance_fact_missing": warning / none,
        /// Warning. Workflow #378 A2-P (keys `task_id`).
        PriorityOffsetUnknownTask => "priority_offset_unknown_task": warning / none,
        /// Error. Workflow #378 A2-P.
        PolicyDetectionReasonUnknown => "policy_detection_reason_unknown": error / none,
        // ---- Workflow #398 RD-2 (model-398 v1.1 §4, §10.1): a handset's wired device link
        // and its watch: begin
        /// Error. A run (or the opening of a handset's backends) ended because the handset's
        /// device link left `device`; the device failure it met is its `caused_by` link, and
        /// no input follows (keys `device_label`, `device_link_state`).
        DeviceLinkLost => "device_link_lost": error / environment_fault,
        /// Warning. A handset left `device`: its availability is withdrawn
        /// (`device_link:<state>`) and the Runtime waits for the link (keys `device_label`,
        /// `device_link_state`).
        DeviceLinkWaiting => "device_link_waiting": warning / none,
        /// Info. A handset is back at `device` and its preparation passed: available again
        /// (keys `device_label`).
        DeviceLinkRestored => "device_link_restored": info / none,
        /// Warning. The device-link watch ended and was started again within its restart budget
        /// (keys `device_watch_problem`).
        DeviceWatchRestarted => "device_watch_restarted": warning / none,
        /// Error. The device-link watch could not start, read an output of unknown shape, or
        /// ended more often than its restart budget allows: every handset is `unwatched` and
        /// unavailable until a person's self-check (keys `device_watch_problem`). Workflow #513
        /// B1-H1: one with `device_label` is the watch that would list that handset, added while
        /// the Runtime runs: it alone is `unwatched`, and the running watch goes on. Since 0.12.198
        /// one with `first_list_overdue` is a watch that runs and gave no first list in time: it is
        /// left running, and its first list ends the wait (`device_watch_recovered`).
        DeviceWatchFailed => "device_watch_failed": error / none,
        /// Info. Since 0.12.198: the first list of a watch told `first_list_overdue` came after all:
        /// every handset's link state is read again (keys `device_watch_problem`).
        DeviceWatchRecovered => "device_watch_recovered": info / none,
        /// Warning. Since 0.12.198: a list of the watch has more lines than the one before it that
        /// are no serial, tab and state; they are left out and the others are read (keys `count`,
        /// the list's such lines).
        DeviceWatchLinesSkipped => "device_watch_lines_skipped": warning / none,
        /// Warning. The one reconnect of an `offline` handset's transport
        /// (`device_link.offline_action = kick_once`) failed; the Runtime waits for the link as
        /// under `wait` (keys `device_label`; adb's text is the cause).
        DeviceLinkReconnectFailed => "device_link_reconnect_failed": warning / none,
        // ---- Workflow #398 RD-2: end
        // ---- Workflow #411 A22: begin
        /// Error. A direct task run (CLI or console task-run, MCP `ac_run_pack`) binds a recovery
        /// package that no path of the run can use: not its home entry (its entry is not
        /// checked, or it enters through its prerequisite chain) and not the stuck-recovery
        /// ladder (its failed end starts none). It is denied before any lease and nothing runs
        /// (keys `package_id`; the native detail names `reason=entry_not_checked` or
        /// `reason=prerequisite_gate`).
        ContainedTaskRecoveryBindingUnused => "contained_task_recovery_binding_unused": error / declaration_error,
        // ---- Workflow #411 A22: end
        // ---- #411 A48: a self-check reads the emulator status first: begin
        /// Error. A self-check (`SelfCheckInstance`, an instance resume's reconnect) read the
        /// emulator status first and found its process running, but its device could not be
        /// recognized: Android not started or no ADB port reported (stage `read_instance_state`),
        /// or adbd silent through the ADB baseline wait after the reported port was bound (stage
        /// `probe_adb_baseline`; the last probe's failure, or the fence an unconfirmed probe
        /// caused, is the cause). Nothing opened (keys `process_started`, `android_started`,
        /// `adb_port_present`, `adb_port`, `elapsed_ms`).
        EmulatorDeviceUnrecognized => "emulator_device_unrecognized": error / environment_fault,
        /// Warning. A self-check's emulator status read failed; the check went on from the
        /// Runtime's own state of the instance. The read's failure text is the cause. emu-watch:
        /// also a failed status read of the emulator watch, or of its autostart claim just before
        /// the Start (keys `alias`); the instance's reading stays.
        /// Since 0.12.200 also a read the vendor's tool answered without telling which emulator is under
        /// the instance's number (`emulator_name.rs`): it names none, or two answers disagree; the
        /// instance stays as last known.
        EmulatorStateReadFailed => "emulator_state_read_failed": warning / none,
        // ---- #411 A48: end
        // ---- A status that contradicts itself (0.12.205; `contracts/emulator-control.md`): begin
        /// Warning. The vendor's tool denies that the instance's Android started and still carries a
        /// launch error, while its own state says that the start finished and gives an ADB port; ADB
        /// was asked there (keys `alias`, `launch_error_code` the tool's, `adb_port`, `running`
        /// whether ADB answered). Answered, the Runtime takes the emulator as running; silent, as the
        /// tool says, ADB's failure its cause. A `device_state_observed` record under the instance and
        /// a report line, once for as long as the tool goes on so and ADB's answer stays the same.
        EmulatorStatusContradictory => "emulator_status_contradictory": warning / none,
        // ---- A status that contradicts itself: end
        // ---- The emulator under a number (0.12.200; `contracts/provider-startup.md`): begin
        /// Error. Another emulator than the one the instance was last bound to is under its number, by
        /// its name (keys `alias`, `instance_index`, `instance_name` the name its own is to have,
        /// `instances` the one there now). The instance is held: nothing is started, stopped, pressed or
        /// run on it until the name is back, its entry names another emulator or a person takes the name.
        /// A `runtime.failed` record under the instance, once per hold and at each start under it, and a
        /// daemon line; the cause of every refusal meanwhile.
        EmulatorNameMismatch => "emulator_name_mismatch": error / none,
        /// Warning. A start found the entry of an instance under another number than it was last bound
        /// to, and the emulator there has another name too (keys `alias`, `instance_index` and
        /// `instance_name` now, `instances` the ones before). The file says so, so it is taken; two
        /// numbers mixed up in it look the same.
        EmulatorNameChangedWithNumber => "emulator_name_changed_with_number": warning / none,
        /// Warning. At a start, several emulators bound by number have one name (keys `aliases` their
        /// instances, `instance_name`): exchanged, they could not be told apart. Nothing is held.
        EmulatorNamesShared => "emulator_names_shared": warning / none,
        /// Error. A person's self-check said that the emulator under the instance's number has a name it
        /// does not have now (keys `alias`, `instance_name` the one said, `instance_index`, `instances`
        /// the one read), or none could be read (its `caused_by` link). Nothing changed.
        EmulatorNameNotAccepted => "emulator_name_not_accepted": error / none,
        // ---- The emulator under a number: end
        // ---- #411 A50: a restart launches only after the old VM has exited: begin
        /// Error. A restart (an operator's, or the ladder's emulator-restart rung) whose Stop's
        /// readiness wait expired read the emulator status until
        /// `emulator_control.restart_exit_wait_ms`, and the old VM's process was still running:
        /// the restart fails and launches nothing (keys `instance_id`, `elapsed_ms` the time
        /// waited, `timeout_ms` the bound, `config_key` the bound's key, and the last read's
        /// `process_started`, `android_started`, `adb_port_present` when a read answered). The
        /// Stop's failure is its `caused_by` link.
        EmulatorRestartPreviousInstanceRunning => "emulator_restart_previous_instance_running": error / environment_fault,
        // ---- #411 A50: end
        // ---- #503 EMU-UNSTOP (0.12.128): the instance's own emulator process that the vendor's
        // Stop could not stop: begin
        /// Info. Just before a Stop of any kind was sent, the Runtime read the instance's own
        /// processes, ending nothing (keys `alias`, `count` of its own emulator processes,
        /// `virtual_machine_found`, `instance_process_problem` when no one of them would be
        /// ended). A `runtime.failed` record under the instance and a daemon line.
        EmulatorInstanceProcessesRead => "emulator_instance_processes_read": info / none,
        /// Warning. A restart whose old emulator still ran at
        /// `emulator_control.restart_exit_wait_ms` ended the instance's one own emulator process
        /// (keys `alias`, `count`, `pid`). A `runtime.failed` record under the instance and a
        /// daemon line.
        EmulatorInstanceProcessEnded => "emulator_instance_process_ended": warning / none,
        // ---- #503 EMU-UNSTOP: end
        // ---- Workflow #437 MAPP-1b (`contracts/device-group.md`, "Device-level actions"): begin
        /// Error. A device-level action on a member of a device group of several, refused before
        /// any device step: an operator's emulator control (start, stop, restart) of the member,
        /// or a keyless read-only observation of it while another member holds the device (keys
        /// `alias` the member, `operation` the action refused).
        DeviceGroupActionRefused => "device_group_action_refused": error / none,
        // ---- Workflow #437 MAPP-1b: end
        // ---- Workflow #437 MAPP-2a (`contracts/device-group.md`, "The switch before a run"): begin
        /// Error. The switch that brings a member of a device group of several to the front
        /// before its run failed at one of its steps: the foreground read, the stop of another
        /// member's application, the member's startup package on the run's key or (Workflow #437
        /// MAPP-2d) the run's renewal of its lease after that startup run (keys `alias` the member
        /// to run, `application_switch_step`, `failure_code` the step's own code, `application_id`
        /// the package the step concerned; the step's failure is its cause).
        ApplicationSwitchFailed => "application_switch_failed": error / none,
        // ---- Workflow #437 MAPP-2a: end
        // ---- SWITCH-ALERT (`contracts/device-group.md`, "A switch that keeps failing"): begin
        /// Warning (since 0.12.147). The switch before a run of an instance has failed `count`
        /// times in a row (`application_switch_failed`, each step's own code of no class
        /// `planned_stop`) with nothing ending the series, for
        /// `scheduling.unavailable_probe.attention_after_ms` (`elapsed_ms` from the first,
        /// `limit_ms`): a person is told once per series (keys `instance_id`, and
        /// `application_switch_step` and `failure_code` of the latest), at a lease sweep tick at
        /// which nothing owns the instance (a pause, a fence, an idle stop, or a wait for a
        /// person, the instance's own or another member's of its device).
        InstanceSwitchFailingAwaitingPerson => "instance_switch_failing_awaiting_person": warning / none,
        // ---- SWITCH-ALERT: end
        // ---- RUN-SCOPE (`contracts/runtime-outcomes.md`, "A breach of one run's own account")
        // begin
        /// Warning (since 0.12.149). A check of what one run's kernel sent the host, or of the
        /// host's own state of that run, failed (a breach of the run's own account): only that
        /// run ends, with the check's own code (`failure_code`, at `operation`), its failure
        /// terminal written and its lease ended; nothing more of the run reaches the device or the
        /// ledger. Once per run, under the run's links (keys `alias`, `request_id`).
        ContainedTaskBreachContained => "contained_task_breach_contained": warning / none,
        // ---- RUN-SCOPE: end
        // ---- Workflow #437 G1 (`contracts/device-group.md`, "A failure stays where it belongs"): begin
        /// Error. A request of a member of a device group of several that asks for the device (a
        /// client's lease, a Lab operation, a direct run, an input or application command, a
        /// self-check, a resume, a backend switch, the member's own connection preparation) while
        /// another member of the device is fenced (Workflow #403): the device is held for that
        /// member's unconfirmed close until a preparation of it whose self-check passes lifts the
        /// fence. Nothing was granted (keys `alias` the fenced member).
        DeviceHeldForMemberClose => "device_held_for_member_close": error / none,
        // ---- Workflow #437 G1: end
        // ---- Workflow #479 F-2 (`contracts/device-binding.md`, "An iOS handset"): begin
        /// Error. An operation on an iOS handset refused before anything was opened or run: this
        /// build has no backend of that operation for that device system (the stage
        /// `device_system_unsupported`). The `caused_by` of the operation's own failure; only that
        /// instance's operation fails. Fix round 2: also of a person's self-check and ladder drill
        /// on it, each refused at its entry (its pause and its resume are not refused). Workflow
        /// #479 F-3a: its read-only capture has one (`capture_ios_failed`); an input, a run's
        /// capture and a monitor's configuration stay refused. Workflow #479 IOS-APP: its
        /// application commands have one too (`application_ios_failed`). Workflow #479 IOS-RUN:
        /// and its coordinate inputs and reset, a run's capture and a self-check; a key, a text,
        /// a monitor's configuration and a drill stay refused.
        DeviceSystemBackendMissing => "device_system_backend_missing": error / declaration_error,
        /// Error. Workflow #479 F-2 fix round 2: a person's drill of the recovery ladder of an
        /// instance whose device system has no backend in this build (an iOS handset, bound or
        /// not) was refused at its entry, before any ladder was admitted or anything of the
        /// instance's stand-in registration was asked: no rung can act on it (the command's
        /// `command.rejected` and the receipt, caused by `device_system_backend_missing`).
        RecoveryLadderDrillUnsupported => "recovery_ladder_drill_unsupported": error / none,
        /// Info. Workflow #479 F-2 fix round 2, the coordinator's follow-up: a resume (a person's
        /// or a tool's) of an instance whose device system has no backend in this build (an iOS
        /// handset, bound or not) lifted its pause and attempted no reconnect: there is nothing to
        /// reconnect, and nothing was opened or sent. The cause of the resume's success code, and
        /// one `device_state_observed` record under the pause's links; its self-check has both
        /// sides `ok: false`, no values and no `failure_code`. Nothing failed.
        SchedulingResumeWithoutBackend => "scheduling_resume_without_backend": info / none,
        // ---- Workflow #479 F-2: end
        // ---- Workflow #479 F-3a (`contracts/device-binding.md`, "An iOS handset"): begin
        /// Error. A capture of an iOS handset through `acib screenshot` took no frame. The
        /// `caused_by` of `capture_backend_operation_failed` (the backend's open takes no frame,
        /// so every frame is an operation's), or of `capture_backend_open_failed` when the
        /// registration knows no `acib` at all, with the existing failure records; its one cause
        /// is the required `ios_capture_problem`, beside `acib`'s own word (`acib_problem`) and
        /// stage (`acib_stage`) where it answered them. Only that instance's capture fails; a child
        /// whose end cannot be confirmed (`acib_not_ended`) fences that instance alone.
        CaptureIosFailed => "capture_ios_failed": error / environment_fault,
        /// Error. A capture's picture whose every byte is zero once converted to the 8-bit sRGB
        /// frame (an iOS handset's through `acib`): no frame (the coordinator's ruling 3 on #479
        /// F-3). The `caused_by` of `capture_backend_operation_failed`; no picture is stored, no
        /// session is closed and nothing is fenced, and the next capture uses the same backend,
        /// unless the same failure also left a resource unconfirmed, which is then handled as any
        /// unconfirmed resource (fix round 2). No lock state is read.
        CaptureFrameAllBlack => "capture_frame_all_black": error / none,
        // ---- Workflow #479 F-3a: end
        // ---- Workflow #479 IOS-APP (`contracts/device-binding.md`, "An iOS handset", "The
        // application commands"): begin
        /// Error. An application command of an iOS handset through `acib` (`acib launch --via
        /// appservice`, `acib stop --via appservice --signal kill`, a restart a stop then a
        /// launch) failed. The `caused_by` of
        /// `application_backend_operation_failed`, with the existing failure records; its one
        /// cause is the required `ios_application_problem`, beside `acib`'s own word
        /// (`acib_problem`) and stage (`acib_application_stage`) where it answered them. Only that
        /// command fails; a child whose end cannot be confirmed (`acib_not_ended`) fences that
        /// instance alone.
        ApplicationIosFailed => "application_ios_failed": error / environment_fault,
        // ---- Workflow #479 IOS-APP: end
        // ---- Workflow #479 IOS-RUN (`contracts/device-binding.md`, "An iOS handset", "The
        // input" and "The orientation before an input"): begin
        /// Error. An input of an iOS handset through `acib` (one child per input) failed, or was
        /// refused by its backend before anything was sent. The `caused_by` of
        /// `input_backend_operation_failed` (or `input_backend_open_failed` when its open's probe
        /// failed), with the existing failure records; since 0.12.196 also the failure itself of a
        /// coordinate input denied before its intent because the interface's orientation could not
        /// be read (`ios_front_unread`, with why in `ios_front_problem`); its one cause is the
        /// required `ios_input_problem`, beside `acib`'s own word of the device or the tunnel
        /// (`acib_problem`) where it answered one; Workflow #437 GROUP-PROBE: of an open whose
        /// `acib hid-probe` named no problem, the first of its parts not answered, in `acib`'s
        /// words (`acib_probe_part`). An input whose child ended without an answer
        /// saying its press was lifted has an unknown result, and the handset refuses every
        /// coordinate input after it (`input_ios_press_unsettled`); a child whose end cannot be
        /// confirmed fences that instance alone. Fix round 2: such a gesture is followed by one
        /// bounded `acib release` that stops the stream left on the phone; when it fails, its own
        /// `input_ios_failed` is this cause's `cleanup` link.
        InputIosFailed => "input_ios_failed": error / environment_fault,
        /// Error. A coordinate input (a tap, a long tap, a swipe, a drag) of an iOS handset named
        /// no frame: its touch presses only on the frame it was decided on, whose size and
        /// orientation it sends. Denied before the orientation is read and before its intent;
        /// nothing is sent.
        InputIosFrameRequired => "input_ios_frame_required": error / none,
        /// Error. A coordinate input of an iOS handset was refused before its intent: an
        /// earlier gesture's child ended without an answer saying its press was lifted, so the
        /// phone may still hold it. Denied, nothing asked or sent, until the application was
        /// stopped and launched again (a restart, or a stop then a launch); a release does not
        /// lift it.
        InputIosPressUnsettled => "input_ios_press_unsettled": error / environment_fault,
        // ---- Workflow #479 IOS-RUN: end
        // ---- Workflow #515 ACIPB-WIRE fix round 1 (`contracts/device-binding.md`, "The ACIPB
        // backends"): begin. Inputs an Android handset's ACIPB touch refuses before anything is
        // sent, with no ladder class.
        /// Error. A coordinate input (a tap, a long tap, a swipe, a drag) of a handset whose touch
        /// is ACIPB names no frame the Runtime committed: its touch presses only on the screen
        /// such a frame shows. Denied at the input's admission, before its intent; nothing is
        /// sent. The session's own check, when the input got past the
        /// admission, refuses it the same way before anything is pressed (value `acipb_problem`
        /// `frame_missing`), its record saying its effect not performed.
        InputAcipbFrameRequired => "input_acipb_frame_required": error / none,
        /// Error. An input a handset whose touch is ACIPB does not perform, its one cause the
        /// required value `acipb_problem`: a point outside the frame it rests on
        /// (`point_outside`), a plan whose longest gap between two frames is not under the idle
        /// time of its touch's open less one second (`plan_unusable`), a key other than the back
        /// key (`key_unsupported`) or a text (`text_unsupported`). Denied at the input's
        /// admission, before its intent; one the session meets after the admission is refused
        /// the same way before anything is pressed, its record saying its effect not performed.
        InputAcipbUnsupported => "input_acipb_unsupported": error / none,
        // ---- Workflow #515 ACIPB-WIRE fix round 1: end
        // ---- Workflow #463 S3-8 (`contracts/runtime-interface.md`, "The variable values of a
        // contained run"): begin. Each refuses a direct run in its preparation, before any record,
        // claim or lease (keys `package_id` the run's package, `variable_name` the value's name).
        /// Error. The request gives a value under a name its package declares no variable of.
        RunVariableUndeclared => "run_variable_undeclared": error / none,
        /// Error. The request gives a value the variable does not take whole, as the dispatch's own
        /// judgement (`resolve_variable`) answers it (key `variable_problem` its word).
        RunVariableValueRefused => "run_variable_value_refused": error / none,
        /// Error. The request gives a value of a variable that does not apply in the instance's
        /// game root now, as a dispatch's table says it (key `variable_problem` the root's word).
        RunVariableNotApplying => "run_variable_not_applying": error / none,
        /// Error. Fix round of the 0.12.68 train: the judgement of a given value of an applying
        /// variable (`resolve_variable`) gave neither the value nor a word, which cannot happen;
        /// the run alone is refused instead of a panic that would stop the Runtime.
        RunVariableUnjudged => "run_variable_unjudged": error / none,
        // ---- Workflow #463 S3-8: end
        // ---- Workflow #455 TK-1 (`contracts/package-variables.md`, "A variable a rule gives"):
        // begin
        /// Error (since 0.12.89). The request gives no value of a variable its package declares
        /// only a rule gives (`given_by: "rule"`), which has no default to read (keys
        /// `package_id`, `variable_name`, the first such variable in declaration order). Denied in
        /// the run's preparation, before any record, claim or lease; nothing runs.
        RunVariableMissing => "run_variable_missing": error / none,
        // ---- Workflow #455 TK-1: end
        // ---- #480 PG-1 fix round 1 (`contracts/scheduling-pause.md`, "Instance pause: three
        // stages", (c)): begin
        /// Info (an error before #480 PG-2c). A shutdown came within the caller's time of a
        /// person's instance pause (`stand`) that had not reached stage `released`: the request
        /// answers Completed with this cause, the pause is not lifted, its fact still names the
        /// instance and the next start restores it (key `pause_stage` the stage it had reached).
        SchedulingPauseKeptAtShutdown => "scheduling_pause_kept_at_shutdown": info / none,
        // ---- #480 PG-1 fix round 1: end
        // ---- #480 PG-2c (`contracts/scheduling-pause.md`, "Two modes"): begin
        /// Info. A person's instance pause (`stand`) answered at the end of its caller's time
        /// before its instance was quiet: Completed with this cause (keys `pause_stage` the stage
        /// it had reached, `in_the_way` what was still in the way); the host carries the rest of
        /// its stages on.
        SchedulingPauseStanding => "scheduling_pause_standing": info / none,
        /// Info. A resume lifted a person's instance pause (`stand`) while its own request still
        /// ran its stages: Completed with this cause (key `pause_stage`).
        SchedulingPauseLiftedByResume => "scheduling_pause_lifted_by_resume": info / none,
        /// Error. The thread that carries a standing pause's stages on could not be started
        /// (fatal; the pause is restored at the next start).
        SchedulingPauseCarryOnSpawnFailed => "scheduling_pause_carry_on_spawn_failed": error / none,
        /// Info (fix round 3). A person's resume of a pause in `draining` or `paused` ran no
        /// reconnect (the session was never closed): the cause of the resume's success code; its
        /// self-check has both sides `ok: false`, no values and no `failure_code`.
        SchedulingResumeWithoutReconnect => "scheduling_resume_without_reconnect": info / none,
        // ---- #480 PG-2c: end
        // ---- #480 PG-2d (`contracts/scheduling-pause.md`, "A pause's life in the ledger"): begin
        /// Info. A person's instance pause (`stand`) that answered `scheduling_pause_standing`
        /// reached stage `released` by itself, its stages carried on by the host: written once,
        /// as a `device_state_observed` record under the instance with its request's links.
        SchedulingPauseSettled => "scheduling_pause_settled": info / none,
        /// Warning. A tool's hold (`quiet_or_lift`) was lifted without its instance having become
        /// quiet (its caller's time ended first; fix round 1: or a queued entry refused its
        /// hand-back, or its close lease was refused): written once, as a `device_state_observed`
        /// record under the instance with its request's links (keys `pause_reason` the hold's
        /// reason, `in_the_way` what was in the way; the Runtime's own code of that failure is its
        /// cause).
        SchedulingPauseLiftedNotQuiet => "scheduling_pause_lifted_not_quiet": warning / none,
        // ---- #480 PG-2d: end
        // ---- MARK-LOUD (`contracts/resource-readings.md`, "A reading the run left
        // unresolved"): begin
        /// Info (since 0.12.161). A successful run of a package read again, on its instance, a
        /// reading (a mark, an adjustment's amount, a list that declares `on_unresolved: warn`)
        /// that the last successful run that judged it there left unresolved: one record per run,
        /// after its terminal, under the run's links, handed to the daemon's log (keys
        /// `reading_id`, `fact_key` and `reading_problem` of the first such reading, the problem
        /// its last miss gave; `reading_misses` every such reading; `instance_id`, `package_id`,
        /// `request_id`). The warning `contained_task_resource_reading_unresolved` that the host
        /// writes on its side is the kernel's code.
        ContainedTaskResourceReadingRecovered => "contained_task_resource_reading_recovered": info / none,
        // ---- MARK-LOUD: end
        // ---- PAUSE-LOUD (`contracts/policy-suspension.md`, "Telling a pause"): begin
        /// Warning (since 0.12.163). A settlement held its pair (task, instance) paused
        /// (`paused_task`, whatever its `pause_cause`): written once per paused dispatch as a
        /// `goal_missed` planning signal `signal:task_pause:held:<hex>` and, where that record is
        /// new, told: the daemon's log and one `runtime.failed` record under the instance's links
        /// (keys `task_id`, `instance_id` the alias, `decision_id` the paused dispatch,
        /// `pause_cause`, `failure_code`, `artifact_id` when the failure carries one). A start
        /// writes and tells the pause of a pair it restores paused whose record is missing.
        PolicyTaskPauseHeld => "policy_task_pause_held": warning / none,
        /// Info (since 0.12.163). A start restored a pair paused whose
        /// `signal:task_pause:held:` record is missing, and its dispatch journal holds no execution
        /// record of the paused dispatch to write it from: nothing is written of the pause and
        /// nothing told; one `runtime.failed` record under the instance's links and a line of the
        /// daemon's log say so (keys `task_id`, `instance_id` the alias, `decision_id`).
        PolicyTaskPauseUnread => "policy_task_pause_unread": info / none,
        // ---- PAUSE-LOUD: end
        // ---- A pause lifted by hand (`contracts/policy-suspension.md`, "Lifting (R19)"; the
        // coordinator's rulings of 12-20 on lifting a pause by hand): begin
        /// Info (since 0.12.183). A person lifted the pause that held the pair (task, instance) by
        /// the dispatch `decision_id` (`LiftTaskPause`): written once per paused dispatch as a
        /// `goal_missed` planning signal `signal:task_pause:released:<hex>`, the `<hex>` of the
        /// pause's `signal:task_pause:held:` record, and a line of the daemon's log (keys
        /// `task_id`, `instance_id` the alias, `decision_id`, `pause_cause`, `failure_code`,
        /// `lift_reason`). The pair is admitted again at its next due evaluation.
        PolicyTaskPauseReleased => "policy_task_pause_released": info / none,
        /// A `LiftTaskPause` names a pair no pause holds now (no failure paused it, a later run
        /// cleared it, or the first interrupted settlement in a row, which the restart lifted):
        /// refused, nothing written (keys `task_id`, `instance_id`).
        PolicyTaskPauseNotHeld => "policy_task_pause_not_held": error / none,
        /// A `LiftTaskPause` names a dispatch whose pause is not the one that holds the pair now:
        /// refused, nothing written (keys `task_id`, `instance_id`, `decision_id` the dispatch
        /// whose pause holds it).
        PolicyTaskPauseDecisionMismatch => "policy_task_pause_decision_mismatch": error / none,
        /// A `LiftTaskPause` names the fact refresh, whose pair no pause holds: refused, nothing
        /// written (keys `task_id`, `instance_id`).
        PolicyTaskPauseFactRefresh => "policy_task_pause_fact_refresh": error / none,
        /// A `LiftTaskPause` names a pair whose pause the dispatch journal cannot tie to the
        /// execution record that paused it, so why it paused is not known: refused, nothing
        /// written (keys `task_id`, `instance_id`, `decision_id`).
        PolicyTaskPauseUnidentified => "policy_task_pause_unidentified": error / none,
        // ---- A pause lifted by hand: end
        // ---- RESUME-DEFER (`contracts/scheduling-pause.md`, "Resume"): begin
        /// Info (since 0.12.164). The resume of a member of a device group of several whose
        /// reconnect claim was not granted within its wait while another member held the device:
        /// the pause was lifted (or, with a person's word, the wait ended) without the reconnect,
        /// which a claim of the Runtime's own makes once the device is free, before the member's
        /// startup package and dispatch. The cause of the resume's success code and one
        /// `device_state_observed` record under the pause's links (keys `holder_kind` the other
        /// member's holder, `timeout_ms` the claim's wait, fix round 1 `request_id` the resume's
        /// request); its self-check has both sides `ok: false`, no values and no `failure_code`.
        /// Nothing failed. The member's status shows nothing of the waiting reconnect: this record
        /// does.
        SchedulingResumeReconnectDeferred => "scheduling_resume_reconnect_deferred": info / none,
        // ---- RESUME-DEFER: end
        // ---- PAUSE-EXPIRY (`contracts/scheduling-pause.md`, "Persistence and expiry"): begin
        /// Info (since 0.12.169). The Runtime lifted a tool's instance hold at the deadline its
        /// request gave it (keys `pause_reason` the hold's reason, `due_at_unix_ms` its deadline,
        /// `pause_stage` the stage it had reached; `alias` on a start's line): one
        /// `device_state_observed` record under the pause's links (else the instance's fresh system
        /// links), the cause a hold's request still running its stages answers, and a start's daemon
        /// line for a persisted pause whose deadline had come, which it does not restore. A pause
        /// lifted in stage `released` is reconnected as a resume reconnects it.
        SchedulingPauseExpired => "scheduling_pause_expired": info / none,
        /// Info (since 0.12.169). A person's pause displaced the tool's instance hold that had a
        /// deadline (keys `pause_reason` the displaced hold's reason, `due_at_unix_ms` its
        /// deadline, `pause_stage` the stage it had reached): one `device_state_observed` record
        /// under the displaced hold's links, and the cause the displaced hold's request answers
        /// when it still ran its stages. Fix round 1: never the displacing request's cause, which
        /// answers as a person's pause on a free instance does.
        SchedulingPauseDisplaced => "scheduling_pause_displaced": info / none,
        /// Error (since 0.12.169, fix round 2). A tool's instance hold whose stages found their
        /// pause no longer held at its revision, with no note of how it ended (key `pause_stage`
        /// the stage they had reached): another path ended it. That request alone fails (receipt
        /// `Failed`, `runtime_unavailable`) and lifts nothing; the Runtime goes on.
        SchedulingPauseEndedUnnoted => "scheduling_pause_ended_unnoted": error / none,
        // ---- PAUSE-EXPIRY: end
        // ---- Workflow #501 S4 (`contracts/linear-steps.md`, "External steps"): begin
        /// Error. The process tree of an external step could not be confirmed empty once the
        /// Runtime ended it (keys `pack_operation_id`, `external_runner`; fix round 1: `count`
        /// the processes the last count found, `os_error` the system's error of the end): what it
        /// started may still drive the device, so its instance alone is fenced
        /// (`instance_resources_fenced` caused by it) and every other instance goes on.
        ExternalRunTreeUnconfirmed => "external_run_tree_unconfirmed": error / environment_fault,
        /// Error. A keyless read-only observation of an instance whose device a run lends to an
        /// external runner now, refused before anything is captured (keys `alias`, `operation`).
        /// The monitor's probe of such an instance waits instead, as it waits for another member
        /// of a device group.
        DeviceLentExternal => "device_lent_external": error / none,
        /// Warning. The information probe of an external step reached one of its runner's bounds
        /// (`probe.max_events`, `probe.max_bytes`): it keeps nothing more of the step, whose
        /// result says it is not complete; the step goes on (keys `pack_operation_id`,
        /// `external_runner`, `limit_count` the bound reached, `count` what it had kept).
        ExternalProbeCapReached => "external_probe_cap_reached": warning / none,
        /// Warning. A runner's `probe.level` is `frames`, and this build keeps no images: its
        /// step's greeting asks `events` and keeps its events alone (keys `pack_operation_id`,
        /// `external_runner`).
        ExternalProbeLevelLowered => "external_probe_level_lowered": warning / none,
        // ---- Workflow #501 S4: end
        // ---- Since 0.12.194 (`contracts/linear-steps.md`, "External steps", "The adb guard"):
        // begin
        /// Warning. The adb guard refused commands of an external step's program, one record for
        /// each command and class once its tree ended (keys `pack_operation_id`, `external_runner`,
        /// `subcommand` adb's word for it or `other`, `adb_refusal` the class, `count` how often);
        /// never an argument. No refused command reached adb, and the refusal fails nothing.
        ExternalAdbCommandRefused => "external_adb_command_refused": warning / none,
        /// Error. The machine's adb server was another process, or none, once the tree of an
        /// external step's program ended than right before it started (keys `pack_operation_id`,
        /// `external_runner`, `replaced_pid` the process it was, `pid` the one that listens in its
        /// place, absent for none): every device's connection through it was dropped. The step
        /// fails, and a scheduled run's task is held at this first failure; nothing restarts a
        /// server. No ladder counts it: the instance's device has no fault to climb for.
        ExternalAdbServerChanged => "external_adb_server_changed": error / none,
        /// Warning, in the daemon's log alone. Which process is the machine's adb server is not
        /// known: nothing listens on its port (`adb_port`), or the system did not say (`os_error`).
        /// Said once at the start of a Runtime that names an external runner, and each time an
        /// external step is refused for it or fails by it (keys `pack_operation_id`,
        /// `external_runner`, absent at the start); that step's own failure is in the ledger.
        ExternalAdbServerUnknown => "external_adb_server_unknown": warning / none,
        // ---- Since 0.12.194: end
    }
}

actingcommand_contract::outcome_vocabulary! {
    /// What the operating system reported about a recorded owner process (vocabulary
    /// `owner_probe_state`; Workflow #378 A6a: `owner_resource_unconfirmed` carries it).
    pub enum OwnerProbeState: "owner_probe_state" {
        Running => "running",
        NotRunning => "not_running",
        Unknown => "unknown",
    }
}

actingcommand_contract::outcome_vocabulary! {
    /// Workflow #437 MAPP-2a: the step of the switch before a run that failed (vocabulary
    /// `application_switch_step`; `application_switch_failed` carries it). Workflow #437 MAPP-2d
    /// adds `lease_renewal`, the run's renewal of its lease after the startup run.
    pub enum ApplicationSwitchStep: "application_switch_step" {
        ForegroundRead => "foreground_read",
        Stop => "stop",
        StartupPackage => "startup_package",
        LeaseRenewal => "lease_renewal",
    }
}

actingcommand_contract::outcome_vocabulary! {
    /// Workflow #531: what the captures a `capture_timing_summarized` sums up were taken for
    /// (vocabulary `capture_purpose`).
    pub enum CapturePurpose: "capture_purpose" {
        /// One run's, to its end.
        Run => "run",
        /// The monitor's probes.
        Monitor => "monitor",
        /// The frames a control window of a live view acts on.
        LiveControl => "live_control",
        /// Every other frame taken outside a run: a client's observations, a Lab operation's
        /// frames, the Runtime's own looks at a screen.
        Observation => "observation",
    }
}

actingcommand_contract::outcome_vocabulary! {
    /// Workflow #531: a number of `actingcommand_device::CaptureTiming`, its word the member's
    /// name, which ends in the number's unit (vocabulary `capture_measure`).
    pub enum CaptureMeasure: "capture_measure" {
        FrameAge => "frame_age_us",
        StreamFirstFrame => "stream_first_frame_us",
        Decode => "decode_us",
        AcibRequest => "acib_request_ms",
        AcibCommand => "acib_command_ms",
        ChildCpu => "child_cpu_us",
    }
}

actingcommand_contract::outcome_locations! {
    /// The Runtime host's operations and stages (the `operation` and `stage` of its errors).
    pub enum HostLocation {
        // Thirty-two locations nothing reports at are retired in 0.12.200, each named below where it
        // stood (Workflow #378, the coordinator's ruling of 12-28): 0.12.63 took away the installer's
        // transition, the start held for it and a connection's governance identity (Workflow #434
        // LAB-6S4a), which used all but two of them.
        AcceptRuntimeConnection => "accept_runtime_connection",
        AccessPreparedRuntime => "access_prepared_runtime",
        AcknowledgeFactInvalidation => "acknowledge_fact_invalidation",
        AcquireOwnerFile => "acquire_owner_file",
        // Workflow #453 S11: the read-only check of the state root's installation record, and a
        // start's claim under the owner lock.
        CheckStateRootInstallation => "check_state_root_installation",
        RecordStateRootInstallation => "record_state_root_installation",
        AcquireResourceCloseLease => "acquire_resource_close_lease",
        ActivatePolicyCatalog => "activate_policy_catalog",
        ActivateReleaseSet => "activate_release_set",
        AdmitCapacity => "admit_capacity",
        AdmitContainedTaskCapture => "admit_contained_task_capture",
        AdmitDatabaseRestore => "admit_database_restore",
        AdmitEmulatorCapabilities => "admit_emulator_capabilities",
        // Retired in 0.12.200: `admit_install_reset_cleanup`.
        AdmitLabOperation => "admit_lab_operation",
        AdmitNewBusiness => "admit_new_business",
        AdmitPolicyDispatch => "admit_policy_dispatch",
        AdmitRecoveryLadder => "admit_recovery_ladder",
        // Workflow #390 DRILL-1: a person's drill of an instance's ladder.
        RecoveryLadderDrill => "recovery_ladder_drill",
        // Workflow #432 AGT-1b: the worker of the Runtime's messages, its start and a person's test.
        AgentWakeWorker => "agent_wake_worker",
        AgentWakeRestore => "agent_wake_restore",
        AgentWakeTest => "agent_wake_test",
        JoinAgentWakeWorker => "join_agent_wake_worker",
        AdmitRuntimeCleanup => "admit_runtime_cleanup",
        AdmitRuntimeContinuation => "admit_runtime_continuation",
        AdmitRuntimeWork => "admit_runtime_work",
        // Retired in 0.12.200: `adopt_install_pause_origins`, `advance_install_transition`.
        AppendApprovalTransaction => "append_approval_transaction",
        AppendBackendOpenObservations => "append_backend_open_observations",
        AppendContainedTaskTerminal => "append_contained_task_terminal",
        AppendCriticalIntent => "append_critical_intent",
        AppendCriticalOutcome => "append_critical_outcome",
        AppendDeviceDiagnosticBudget => "append_device_diagnostic_budget",
        // Retired in 0.12.200: `append_fact_transaction` (an append that fails keeps the location of
        // the ledger or the state).
        AppendPlanningTransaction => "append_planning_transaction",
        AppendProviderStartup => "append_provider_startup",
        AppendRequestLifecycle => "append_request_lifecycle",
        AppendRuntimeConnectionFailure => "append_runtime_connection_failure",
        AppendRuntimeEvent => "append_runtime_event",
        AppendRuntimeFactInvalidated => "append_runtime_fact_invalidated",
        AppendRuntimeFactSnapshot => "append_runtime_fact_snapshot",
        AppendRuntimeInstanceBound => "append_runtime_instance_bound",
        AppendRuntimeLifecycleFailure => "append_runtime_lifecycle_failure",
        AppendRuntimeLifecycleObserved => "append_runtime_lifecycle_observed",
        AppendRuntimeStart => "append_runtime_start",
        AppendRuntimeStateEvent => "append_runtime_state_event",
        AppendScheduledRequestLifecycle => "append_scheduled_request_lifecycle",
        AppendVendorStdioClose => "append_vendor_stdio_close",
        ApplicationLifecyclePreemptedAtSafeBoundary => "application_lifecycle_preempted_at_safe_boundary",
        ApplyForwardPerformanceControl => "apply_forward_performance_control",
        ApplyPerformanceControlResources => "apply_performance_control_resources",
        ApplyPolicyAdmissionEvents => "apply_policy_admission_events",
        ApplyPolicyCatalogTransition => "apply_policy_catalog_transition",
        ApplyPolicyPerformanceControl => "apply_policy_performance_control",
        ApplyProposalPatch => "apply_proposal_patch",
        ApplyResourceTargetsFacts => "apply_resource_targets_facts",
        ApplyResourceTargetsOutcomeKeys => "apply_resource_targets_outcome_keys",
        ApplyResourceTargetsOutcomeState => "apply_resource_targets_outcome_state",
        ArbitratePerformanceInstances => "arbitrate_performance_instances",
        ArchivePpocrDiagnostic => "archive_ppocr_diagnostic",
        AssembleProvider => "assemble_provider",
        // Retired in 0.12.200: `authorize_approval_connection`, `authorize_install_transition`.
        AuthorizePolicyDispatch => "authorize_policy_dispatch",
        AuthorizeTrustedPolicyDispatch => "authorize_trusted_policy_dispatch",
        AwaitClientReset => "await_client_reset",
        AwaitOperatorClaim => "await_operator_claim",
        AwaitPolicyAdmissionsForPause => "await_policy_admissions_for_pause",
        // #411 A38: a fenced instance begins to wait for a person.
        AwaitResourceFencePerson => "await_resource_fence_person",
        BackendOpenSource => "backend_open_source",
        BeginContainedRun => "begin_contained_run",
        BeginDestructiveApplication => "begin_destructive_application",
        BeginDestructiveInput => "begin_destructive_input",
        BeginDestructiveResourceClose => "begin_destructive_resource_close",
        // Workflow #429 R-0b (register §1.238): an instance's activity begins (memory only).
        BeginInstanceActivity => "begin_instance_activity",
        BeginPolicyWork => "begin_policy_work",
        BeginPreparationAttempt => "begin_preparation_attempt",
        BindChannel => "bind_channel",
        BindFactScope => "bind_fact_scope",
        BindPolicyEvaluation => "bind_policy_evaluation",
        BindProcedure => "bind_procedure",
        BindRuntimeFactScope => "bind_runtime_fact_scope",
        BuildCatalogFailure => "build_catalog_failure",
        BuildCriticalEvent => "build_critical_event",
        BuildExecutionBackendRegistry => "build_execution_backend_registry",
        BuildFailureIdentity => "build_failure_identity",
        BuildLadderConnection => "build_ladder_connection",
        BuildPolicyConnection => "build_policy_connection",
        BuildPolicyDispatchEvent => "build_policy_dispatch_event",
        BuildPolicyRunContext => "build_policy_run_context",
        BuildPolicyRunEventLinks => "build_policy_run_event_links",
        BuildPolicyRuntimeRequest => "build_policy_runtime_request",
        BuildProcedureManifest => "build_procedure_manifest",
        BuildResourceCloseConnection => "build_resource_close_connection",
        BuildRuntimeEvent => "build_runtime_event",
        BuildRuntimeEventBatch => "build_runtime_event_batch",
        BuildRuntimeReceipt => "build_runtime_receipt",
        BuildStartupPackageConnection => "build_startup_package_connection",
        CachePolicyDetectionQuota => "cache_policy_detection_quota",
        CancelHostClaim => "cancel_host_claim",
        CancelInstanceQueue => "cancel_instance_queue",
        // Retired in 0.12.200: `cancel_queues_for_drain`.
        ChangeSchedulingPause => "change_scheduling_pause",
        CheckCleanupLease => "check_cleanup_lease",
        CheckContainedTaskDeadline => "check_contained_task_deadline",
        CheckContainedTaskTerminal => "check_contained_task_terminal",
        // Since 0.12.200: whose emulator is under an instance's number, by its name.
        CheckEmulatorName => "check_emulator_name",
        CheckInstallCleanup => "check_install_cleanup",
        CheckInstallLeases => "check_install_leases",
        // Retired in 0.12.200: `check_install_preparation` (the method of that name reports at
        // `install_transition`), `check_install_selfcheck`.
        // Workflow #386 SR-3: the task package admission after start and its suspensions.
        CheckPackAdmission => "check_pack_admission",
        CheckSchedulerCleanup => "check_scheduler_cleanup",
        CheckSuspensionLift => "check_suspension_lift",
        ClassifyMonitorObservation => "classify_monitor_observation",
        ClassifyPolicyOutcome => "classify_policy_outcome",
        CleanupConnectionChannel => "cleanup_connection_channel",
        CleanupConnectionQueues => "cleanup_connection_queues",
        // Retired in 0.12.200: `cleanup_governance_connection`.
        CleanupRuntimeConnection => "cleanup_runtime_connection",
        CleanupRuntimeLease => "cleanup_runtime_lease",
        ClearMonitorPolicy => "clear_monitor_policy",
        ClearMonitorRegistry => "clear_monitor_registry",
        ClearPolicyDispatchStart => "clear_policy_dispatch_start",
        ClearReconciledPolicyClock => "clear_reconciled_policy_clock",
        CloseDeviceDiagnosticBudget => "close_device_diagnostic_budget",
        CloseEmulatorDeviceSession => "close_emulator_device_session",
        CloseExecutionKernel => "close_execution_kernel",
        CloseExecutionSession => "close_execution_session",
        CloseGlobalLedger => "close_global_ledger",
        CloseOwnerFile => "close_owner_file",
        ClosePausedInstanceSession => "close_paused_instance_session",
        ClosePreparedInstanceSession => "close_prepared_instance_session",
        CloseRuntimeHost => "close_runtime_host",
        CommitCaptureInputFrame => "commit_capture_input_frame",
        CommitCatalogState => "commit_catalog_state",
        CommitFact => "commit_fact",
        CommitFactInvalidation => "commit_fact_invalidation",
        CommitInputOutcome => "commit_input_outcome",
        CommitLease => "commit_lease",
        CommitLeaseTransfer => "commit_lease_transfer",
        CommitMonitorUpdate => "commit_monitor_update",
        CommitPolicyBudget => "commit_policy_budget",
        CommitPolicyDetectionBudget => "commit_policy_detection_budget",
        CommitPolicyExecutionOutcome => "commit_policy_execution_outcome",
        CommitPolicyOutcome => "commit_policy_outcome",
        CommitPolicySchedulingOutcome => "commit_policy_scheduling_outcome",
        CompactFactTombstones => "compact_fact_tombstones",
        CompareFailureFrames => "compare_failure_frames",
        CompleteMonitorProbe => "complete_monitor_probe",
        CompletePolicyDispatch => "complete_policy_dispatch",
        CompletePolicyDispatchOutcome => "complete_policy_dispatch_outcome",
        CompleteScheduledPolicyFailure => "complete_scheduled_policy_failure",
        CompleteScheduledPolicyRun => "complete_scheduled_policy_run",
        ConfigureContainedTaskDeadline => "configure_contained_task_deadline",
        ConfigureMonitorPolicy => "configure_monitor_policy",
        ConfigureMonitorRegistry => "configure_monitor_registry",
        ConfirmDeferredAppends => "confirm_deferred_appends",
        ControlApplication => "control_application",
        ConvertPerformanceControlDuration => "convert_performance_control_duration",
        ConvertPerformanceDuration => "convert_performance_duration",
        CoordinateMonitorRecovery => "coordinate_monitor_recovery",
        CreateRestoreTarget => "create_restore_target",
        // Retired in 0.12.200: `declare_governance_connection`.
        DecodeBackupBinding => "decode_backup_binding",
        DegradePerformanceMonitor => "degrade_performance_monitor",
        DegradePerformancePipelineMonitor => "degrade_performance_pipeline_monitor",
        DeriveContainedTaskActionSeed => "derive_contained_task_action_seed",
        DeriveContainedTaskDeadline => "derive_contained_task_deadline",
        DeriveContainedTaskLeaseTtl => "derive_contained_task_lease_ttl",
        DeriveContainedTaskSamplingSeed => "derive_contained_task_sampling_seed",
        DeriveFactInvalidation => "derive_fact_invalidation",
        DerivePolicySeed => "derive_policy_seed",
        DeviceDiagnosticBudgetClosed => "device_diagnostic_budget_closed",
        DeviceDiagnosticCountOverflow => "device_diagnostic_count_overflow",
        DrainPausedInstance => "drain_paused_instance",
        // Workflow #463 V3 (register §1.383): one value of an application's goal page by name.
        EditGoal => "edit_goal",
        // Workflow #429 R-0 (register §1.213): the workbench's kinds, refused `not_implemented`
        // until their slices (R-8, R-13c) add the behaviour; R-8 (register §1.308) built the edit.
        EditPackSchedule => "edit_pack_schedule",
        EditResourceTarget => "edit_resource_target",
        EffectiveConfigurationLimitExceeded => "effective_configuration_limit_exceeded",
        EncodeBackupBinding => "encode_backup_binding",
        EncodeEffectiveConfiguration => "encode_effective_configuration",
        // Retired in 0.12.200: `encode_runtime_lifecycle_failure` (`append_runtime_lifecycle_failure`
        // covers preparing those records too).
        EndLeaseDeviceUse => "end_lease_device_use",
        /// Workflow #369 S6c: enqueuing the configured emulator starts' claims.
        EnqueueEmulatorAutostart => "enqueue_emulator_autostart",
        EnqueueHostClaim => "enqueue_host_claim",
        EvaluateFullPolicyCycle => "evaluate_full_policy_cycle",
        EvaluatePerformancePacing => "evaluate_performance_pacing",
        EvaluatePolicyCycle => "evaluate_policy_cycle",
        EvaluatePolicyEvent => "evaluate_policy_event",
        EvaluateReconciliationTrigger => "evaluate_reconciliation_trigger",
        ExecuteApplicationBackend => "execute_application_backend",
        ExecuteApplicationLifecycle => "execute_application_lifecycle",
        ExecuteCaptureBackend => "execute_capture_backend",
        ExecuteInput => "execute_input",
        ExecuteInputBackend => "execute_input_backend",
        ExecuteSafeReset => "execute_safe_reset",
        FenceInstanceResources => "fence_instance_resources",
        ExpireOperatorClaim => "expire_operator_claim",
        ExpireQueuedRequests => "expire_queued_requests",
        ExportRuntimeEvidence => "export_runtime_evidence",
        FailInstallPreparation => "fail_install_preparation",
        FailMonitorProbe => "fail_monitor_probe",
        FenceOwnEmulatorControl => "fence_own_emulator_control",
        FinalizeContainedTaskCancellation => "finalize_contained_task_cancellation",
        FinalizeContainedTaskCaptureSummary => "finalize_contained_task_capture_summary",
        FindStrategicReport => "find_strategic_report",
        FinishCaptureFailure => "finish_capture_failure",
        FinishDestructiveInput => "finish_destructive_input",
        FinishInstallPreparation => "finish_install_preparation",
        FinishInstancePauseDrain => "finish_instance_pause_drain",
        FinishInstancePauseRelease => "finish_instance_pause_release",
        FinishMonitorProbe => "finish_monitor_probe",
        FinishReplayedPolicyOutcome => "finish_replayed_policy_outcome",
        ForgetClientResets => "forget_client_resets",
        ForgetHostClaimWork => "forget_host_claim_work",
        ForgetLeaseInputFrames => "forget_lease_input_frames",
        ForgetScheduledResolution => "forget_scheduled_resolution",
        GateLeasePerformanceControl => "gate_lease_performance_control",
        GatePerformanceDispatch => "gate_performance_dispatch",
        GatePolicyPerformanceDispatch => "gate_policy_performance_dispatch",
        GatePolicySchedulingPause => "gate_policy_scheduling_pause",
        GatePumpPerformanceControl => "gate_pump_performance_control",
        GateRecoveryPause => "gate_recovery_pause",
        GateRecoveryPreparation => "gate_recovery_preparation",
        // Workflow #455 RR4b-1 (register §1.557): one page of one part of an application's goal
        // page.
        GoalPageView => "goal_page_view",
        // Workflow #463 V3 (register §1.383): one application's goal page.
        GoalView => "goal_view",
        // Workflow #369 S6b.
        HandOffToClaim => "hand_off_to_claim",
        HandOffToLadder => "hand_off_to_ladder",
        HandResourceFencesToLadders => "hand_resource_fences_to_ladders",
        HashFactSnapshot => "hash_fact_snapshot",
        HashPolicyFactSnapshot => "hash_policy_fact_snapshot",
        HoldStartInstancePause => "hold_start_instance_pause",
        HoldUnsettledDispatches => "hold_unsettled_dispatches",
        ImportMonitorRegistry => "import_monitor_registry",
        IngestPerformanceSample => "ingest_performance_sample",
        // Retired in 0.12.200: `initialize_install_transition`.
        InitializePolicyRuntime => "initialize_policy_runtime",
        InitializeRuntimeEvents => "initialize_runtime_events",
        InitializeRuntimeInstanceRegistry => "initialize_runtime_instance_registry",
        InputPreemptedAtSafeBoundary => "input_preempted_at_safe_boundary",
        InspectExecutionSession => "inspect_execution_session",
        InspectLeaseEndSession => "inspect_lease_end_session",
        InspectRemainingExecutionSessions => "inspect_remaining_execution_sessions",
        InspectRetainedSession => "inspect_retained_session",
        InstanceDiscoveryObservationKind => "instance_discovery_observation_kind",
        InstanceDiscoverySource => "instance_discovery_source",
        InstantiateTemplate => "instantiate_template",
        InvalidateBackendSelfcheckFacts => "invalidate_backend_selfcheck_facts",
        InvalidatePreparationAttempt => "invalidate_preparation_attempt",
        InvalidateRuntimeFact => "invalidate_runtime_fact",
        InvalidateRuntimeFactsOnTakeover => "invalidate_runtime_facts_on_takeover",
        IssuePolicyCorrelationId => "issue_policy_correlation_id",
        IssuePolicyHolderId => "issue_policy_holder_id",
        IssuePolicyRequestId => "issue_policy_request_id",
        IssuePolicyRunId => "issue_policy_run_id",
        IssuePolicyTaskId => "issue_policy_task_id",
        IssueReadonlyCapability => "issue_readonly_capability",
        JoinInstanceWorker => "join_instance_worker",
        JoinRuntimeAccept => "join_runtime_accept",
        JoinRuntimeConnection => "join_runtime_connection",
        JoinRuntimeMonitor => "join_runtime_monitor",
        // Workflow #386 SR-3.
        JoinRuntimePackAdmission => "join_runtime_pack_admission",
        JoinRuntimePerformance => "join_runtime_performance",
        JoinRuntimePerformanceProbe => "join_runtime_performance_probe",
        JoinRuntimeSweeper => "join_runtime_sweeper",
        LiftFailedInstancePause => "lift_failed_instance_pause",
        LiftInstanceResourceFence => "lift_instance_resource_fence",
        ListConnectionLeases => "list_connection_leases",
        ListConnectionQueues => "list_connection_queues",
        ListPhysicalInstances => "list_physical_instances",
        ListRetainedSessions => "list_retained_sessions",
        ListRuntimeLeases => "list_runtime_leases",
        ListWorkerInstances => "list_worker_instances",
        LoadActiveCatalog => "load_active_catalog",
        LoadCatalogGeneration => "load_catalog_generation",
        LoadPack => "load_pack",
        LoadPolicyCatalogRollback => "load_policy_catalog_rollback",
        LockApplicationPreparation => "lock_application_preparation",
        LockInstanceAdmission => "lock_instance_admission",
        LockInstanceQueueOrder => "lock_instance_queue_order",
        LockLabOperationCapture => "lock_lab_operation_capture",
        LockObserveMarks => "lock_observe_marks",
        LockRuntimeDebugRuns => "lock_runtime_debug_runs",
        MaintainFrameRetention => "maintain_frame_retention",
        MaintainRuntimeLedger => "maintain_runtime_ledger",
        MapCriticalResult => "map_critical_result",
        MapRuntimeCaptureBackend => "map_runtime_capture_backend",
        MarkOwnerResourcesInUse => "mark_owner_resources_in_use",
        MarkRuntimeFatal => "mark_runtime_fatal",
        MaterialReadContextMissing => "material_read_context_missing",
        MaterialReadReplyEncodeFailed => "material_read_reply_encode_failed",
        MeasurePerformancePressure => "measure_performance_pressure",
        MeasurePolicyEvaluation => "measure_policy_evaluation",
        MigrateActiveCatalog => "migrate_active_catalog",
        MonitorStateObservationKind => "monitor_state_observation_kind",
        MonitorStateSource => "monitor_state_source",
        NegotiateProjectInterface => "negotiate_project_interface",
        NoteContainedTaskLadderSource => "note_contained_task_ladder_source",
        NoteContainedTaskPackage => "note_contained_task_package",
        NoteFailedTaskTerminal => "note_failed_task_terminal",
        ObserveDeviceDiagnosticBudget => "observe_device_diagnostic_budget",
        ObservePerformanceBackend => "observe_performance_backend",
        ObservePerformanceClockJump => "observe_performance_clock_jump",
        ObservePerformanceContention => "observe_performance_contention",
        ObservePerformancePipelineEvent => "observe_performance_pipeline_event",
        ObservePerformanceTick => "observe_performance_tick",
        ObservePerformanceTickClockJump => "observe_performance_tick_clock_jump",
        ObserveTaskGeometry => "observe_task_geometry",
        OpenCapture => "open_capture",
        OpenCatalogStore => "open_catalog_store",
        OpenInput => "open_input",
        OpenInstanceBackends => "open_instance_backends",
        OpenLabOperationPackage => "open_lab_operation_package",
        OpenMonitorRegistry => "open_monitor_registry",
        OpenNemuSession => "open_nemu_session",
        OpenObservationPackage => "open_observation_package",
        OpenOwnerFile => "open_owner_file",
        // Workflow #383 AO-7: the daemon's policy monitor opens the host's business notifications.
        OpenPolicyWakes => "open_policy_wakes",
        OpenRecoveryLadderWindow => "open_recovery_ladder_window",
        OpenSuspensionLedger => "open_suspension_ledger",
        // Workflow #429 R-0c (register §1.216): the pack schedule's read view, refused
        // `not_implemented` until R-8 (register §1.308) added the behaviour.
        PackScheduleView => "pack_schedule_view",
        PauseGlobalScheduling => "pause_global_scheduling",
        PauseInstanceScheduling => "pause_instance_scheduling",
        PersistContainedPageObservation => "persist_contained_page_observation",
        PersistContainedTaskPostAdmissionOcrFailure => "persist_contained_task_post_admission_ocr_failure",
        PersistFailedInstancePause => "persist_failed_instance_pause",
        PersistGlobalSchedulingPause => "persist_global_scheduling_pause",
        PersistGlobalSchedulingResume => "persist_global_scheduling_resume",
        PersistInstanceSchedulingPause => "persist_instance_scheduling_pause",
        PersistInstanceSchedulingResume => "persist_instance_scheduling_resume",
        PersistSchedulingPause => "persist_scheduling_pause",
        PlanPolicyCatalogApprovals => "plan_policy_catalog_approvals",
        PlanPolicyCatalogTransition => "plan_policy_catalog_transition",
        PlanPolicyDetection => "plan_policy_detection",
        // POOL-VIEW (`runtime-client` 23): one application's pools read now.
        PoolView => "pool_view",
        PostHostClaim => "post_host_claim",
        PrepareApplicationResources => "prepare_application_resources",
        // Workflow #369 S6b.
        PrepareClaimHandOff => "prepare_claim_hand_off",
        PrepareCleanupTransfer => "prepare_cleanup_transfer",
        PrepareHostClaim => "prepare_host_claim",
        PrepareIdlePreemption => "prepare_idle_preemption",
        PrepareInput => "prepare_input",
        PrepareInputExecutionPlan => "prepare_input_execution_plan",
        PrepareInstanceConnection => "prepare_instance_connection",
        PrepareLadderHandOff => "prepare_ladder_hand_off",
        PrepareLease => "prepare_lease",
        PrepareLeaseTransfer => "prepare_lease_transfer",
        PrepareMonitorUpdate => "prepare_monitor_update",
        PrepareNemuClose => "prepare_nemu_close",
        PrepareNemuInput => "prepare_nemu_input",
        PreparePolicyClocks => "prepare_policy_clocks",
        PreparePolicyExecutionOutcome => "prepare_policy_execution_outcome",
        PreparePolicyOutcomes => "prepare_policy_outcomes",
        PreparePreemptedTransfer => "prepare_preempted_transfer",
        PrepareProposalPromotion => "prepare_proposal_promotion",
        PrepareQueueGrant => "prepare_queue_grant",
        PrepareRegisteredInstances => "prepare_registered_instances",
        PrepareReleaseTransfer => "prepare_release_transfer",
        PrepareResourceCloseLease => "prepare_resource_close_lease",
        PrepareRuntime => "prepare_runtime",
        PreviewPolicyCatalog => "preview_policy_catalog",
        ProbeAdbBaseline => "probe_adb_baseline",
        ProjectEvidenceEvents => "project_evidence_events",
        ProjectFactHistory => "project_fact_history",
        ProjectFactPools => "project_fact_pools",
        ProjectForwardCatalog => "project_forward_catalog",
        ProjectForwardFactPosition => "project_forward_fact_position",
        ProjectForwardFacts => "project_forward_facts",
        ProjectPolicyApprovals => "project_policy_approvals",
        ProjectPolicyCatalog => "project_policy_catalog",
        ProjectPolicyDispatches => "project_policy_dispatches",
        ProjectPolicyFacts => "project_policy_facts",
        ProjectPolicyInputIdentityFacts => "project_policy_input_identity_facts",
        ProjectPolicyOutcome => "project_policy_outcome",
        ProjectPolicySchedulingOutcome => "project_policy_scheduling_outcome",
        ProjectPolicySchedulingOutcomes => "project_policy_scheduling_outcomes",
        ProjectPolicySettlement => "project_policy_settlement",
        ProjectPolicyTaskState => "project_policy_task_state",
        ProjectRuntimeApprovals => "project_runtime_approvals",
        ProjectRuntimeControlPlaneStatus => "project_runtime_control_plane_status",
        ProjectRuntimeDiagnostics => "project_runtime_diagnostics",
        ProjectRuntimeFacts => "project_runtime_facts",
        ProjectRuntimeInterface => "project_runtime_interface",
        ProjectRuntimePolicy => "project_runtime_policy",
        ProjectRuntimePosition => "project_runtime_position",
        ProjectRuntimeSubscription => "project_runtime_subscription",
        ProjectStateObservationKind => "project_state_observation_kind",
        ProjectStateSource => "project_state_source",
        ProjectStrategicFacts => "project_strategic_facts",
        PublishResourceReadings => "publish_resource_readings",
        PublishRuntimeInfo => "publish_runtime_info",
        PumpInstanceQueue => "pump_instance_queue",
        QueryClientFactReplay => "query_client_fact_replay",
        QueryContainedTaskCancellation => "query_contained_task_cancellation",
        QueryContainedTaskLeaseTerminal => "query_contained_task_lease_terminal",
        QueryEvidenceTerminal => "query_evidence_terminal",
        QueryLabInputIntent => "query_lab_input_intent",
        QueryLabInputOutcome => "query_lab_input_outcome",
        QueryLabReturnedInputTerminal => "query_lab_returned_input_terminal",
        QueryLeaseTerminal => "query_lease_terminal",
        QueryRecoveredContainedTaskLeaseTerminal => "query_recovered_contained_task_lease_terminal",
        QueryRequestTerminal => "query_request_terminal",
        QueryStateMigrations => "query_state_migrations",
        QueueLeaseStatus => "queue_lease_status",
        // #411 A38: the lease sweep queues the due rechecks of fences that wait for a person.
        QueueResourceFenceRechecks => "queue_resource_fence_rechecks",
        // Workflow #489 AVAIL-1: the lease sweep queues the due probes of instances their device
        // self-check made unavailable, and tells a person of one unavailable too long.
        QueueUnavailableProbes => "queue_unavailable_probes",
        // Workflow #490 ENTRY-A: an instance's entry block, set by a run that failed at its entry,
        // ended by a recovery, a run or a resume, and the attention of a person once its recovery
        // ended without success; the lease sweep takes up a recovery its cool-down held back.
        InstanceEntryBlock => "instance_entry_block",
        TakeUpEntryRecoveries => "take_up_entry_recoveries",
        // #503 PACE: the pairs whose scheduled runs keep failing, their waits, their being set
        // aside and the warning that tells a person of it.
        InstanceTaskFailurePacing => "instance_task_failure_pacing",
        ReadActiveContainedRun => "read_active_contained_run",
        ReadActiveContainedRuns => "read_active_contained_runs",
        ReadActiveInstances => "read_active_instances",
        ReadActivePerformanceWorkloads => "read_active_performance_workloads",
        ReadActivePolicyCatalog => "read_active_policy_catalog",
        ReadActiveReleaseSet => "read_active_release_set",
        ReadApplicationForeground => "read_application_foreground",
        ReadAwaitedClientResets => "read_awaited_client_resets",
        ReadBackendSelfcheckFact => "read_backend_selfcheck_fact",
        ReadBackendSelfcheckFacts => "read_backend_selfcheck_facts",
        ReadBackendSelfcheckInstance => "read_backend_selfcheck_instance",
        ReadBackendSelfcheckStatus => "read_backend_selfcheck_status",
        ReadCatalogState => "read_catalog_state",
        ReadConnectionChannel => "read_connection_channel",
        ReadContainedTaskDeadlineConfig => "read_contained_task_deadline_config",
        ReadContainedTaskLeaseTtlConfig => "read_contained_task_lease_ttl_config",
        ReadDeviceSessionGate => "read_device_session_gate",
        ReadDispatchProcedureRef => "read_dispatch_procedure_ref",
        ReadDueMonitors => "read_due_monitors",
        // Workflow #369 S6b.
        ReadEmulatorControlClaimTtl => "read_emulator_control_claim_ttl",
        /// Workflow #511 HOSTDESK-2: the read of where the emulator host program runs that a start
        /// decision makes, and what it holds or refuses.
        ReadEmulatorHostPlacement => "read_emulator_host_placement",
        /// Workflow #511 HOSTDESK-3: the placement of the emulator host program on the setting's
        /// desktop that a start decision makes, and its spacing.
        EmulatorHostPlacement => "emulator_host_placement",
        /// #503 EMU-UNSTOP: the read of an instance's own processes before its Stop is sent, and
        /// the end of its one emulator process that a restart makes when the old emulator still
        /// runs at its bound.
        EmulatorInstanceProcesses => "emulator_instance_processes",
        ReadExecutionCloseResult => "read_execution_close_result",
        ReadFactSnapshot => "read_fact_snapshot",
        ReadFactSource => "read_fact_source",
        ReadFactTombstone => "read_fact_tombstone",
        ReadFailureIdentityRows => "read_failure_identity_rows",
        // Workflow #515 FOCUS-READ (`runtime-client` 31): what is in front of an instance's device
        // now.
        ReadForegroundView => "read_foreground_view",
        ReadGatedPolicyInstance => "read_gated_policy_instance",
        // Retired in 0.12.200: `read_governance_connection`.
        ReadHostKey => "read_host_key",
        ReadHostKeyRelease => "read_host_key_release",
        ReadHostKeyTtlBound => "read_host_key_ttl_bound",
        ReadInputLifecycleClaimTtl => "read_input_lifecycle_claim_ttl",
        // Retired in 0.12.200: `read_install_fact_clock`, `read_install_pause_instances`,
        // `read_install_pauses`, `read_install_preparation_deadline`, `read_install_previous_facts`,
        // `read_install_reset_cleanup`, `read_install_restored_pauses`.
        ReadInstallStartupPause => "read_install_startup_pause",
        ReadInstanceAdmission => "read_instance_admission",
        ReadInstanceDiscoveryRegistry => "read_instance_discovery_registry",
        ReadInstanceFactPosition => "read_instance_fact_position",
        ReadInstanceFactSnapshot => "read_instance_fact_snapshot",
        ReadInstanceQueueOrder => "read_instance_queue_order",
        ReadInstanceRegistry => "read_instance_registry",
        ReadInstanceResourceFence => "read_instance_resource_fence",
        ReadInstanceStringFact => "read_instance_string_fact",
        ReadLabOperationCleanupLease => "read_lab_operation_cleanup_lease",
        ReadLabOperationRun => "read_lab_operation_run",
        ReadLatestApprovalDecisions => "read_latest_approval_decisions",
        ReadLeaseConnection => "read_lease_connection",
        ReadLeaseEndStep => "read_lease_end_step",
        ReadLedgerCopyRecord => "read_ledger_copy_record",
        ReadLifecycleDraining => "read_lifecycle_draining",
        ReadMonitorRegistry => "read_monitor_registry",
        ReadMonitorStatus => "read_monitor_status",
        ReadObservedBinding => "read_observed_binding",
        ReadOldInstallTransition => "read_old_install_transition",
        ReadPausedInstanceRuns => "read_paused_instance_runs",
        ReadPerformanceContext => "read_performance_context",
        ReadPerformanceControlDirective => "read_performance_control_directive",
        ReadPerformanceControlObservation => "read_performance_control_observation",
        ReadPerformanceControlRaised => "read_performance_control_raised",
        ReadPerformanceMeasurement => "read_performance_measurement",
        ReadPerformanceMonitorState => "read_performance_monitor_state",
        ReadPerformanceOwnedLeases => "read_performance_owned_leases",
        ReadPerformancePipelineQuiet => "read_performance_pipeline_quiet",
        ReadPerformanceStatus => "read_performance_status",
        // Workflow #384 D2-S5.
        ReadFactRefreshStatus => "read_fact_refresh_status",
        // Workflow #386 SR-6b, MCP-19a.
        ReadScheduleExplanation => "read_schedule_explanation",
        ReadPerformanceWorkloads => "read_performance_workloads",
        ReadPinnedPolicyCatalog => "read_pinned_policy_catalog",
        ReadPolicyAdmissionTime => "read_policy_admission_time",
        ReadPolicyCatalogLineage => "read_policy_catalog_lineage",
        ReadPolicyDispatchCompletion => "read_policy_dispatch_completion",
        ReadPolicyDispatchInstance => "read_policy_dispatch_instance",
        ReadPolicyDispatchLifecycle => "read_policy_dispatch_lifecycle",
        ReadPolicyDispatchStart => "read_policy_dispatch_start",
        ReadPolicyExecutionOutcome => "read_policy_execution_outcome",
        ReadPolicyFactPosition => "read_policy_fact_position",
        ReadPolicyFailureIdentity => "read_policy_failure_identity",
        ReadPolicyInputIdentityOutcomeKeys => "read_policy_input_identity_outcome_keys",
        ReadPolicyInputs => "read_policy_inputs",
        ReadPolicyInstanceAvailability => "read_policy_instance_availability",
        ReadPolicyInstanceOccupancy => "read_policy_instance_occupancy",
        ReadPolicyInstanceRegistry => "read_policy_instance_registry",
        ReadPolicyLedgerPosition => "read_policy_ledger_position",
        ReadPolicyOutcomeKeys => "read_policy_outcome_keys",
        ReadPolicyOutcomePosition => "read_policy_outcome_position",
        ReadPolicyOutcomeTerminal => "read_policy_outcome_terminal",
        ReadPolicyPerformanceWorkloads => "read_policy_performance_workloads",
        ReadPolicyRecomputePosition => "read_policy_recompute_position",
        ReadPolicyRuntimeBudget => "read_policy_runtime_budget",
        ReadPolicySchedulingPause => "read_policy_scheduling_pause",
        ReadPolicySettlement => "read_policy_settlement",
        ReadPolicySettlements => "read_policy_settlements",
        ReadPreemptionState => "read_preemption_state",
        ReadPreparationClaimTtl => "read_preparation_claim_ttl",
        ReadPreparationInstance => "read_preparation_instance",
        ReadProcedureManifest => "read_procedure_manifest",
        ReadQueueGrantCandidate => "read_queue_grant_candidate",
        ReadQueueTerminal => "read_queue_terminal",
        ReadQueuedRequest => "read_queued_request",
        ReadQueuedStartupClaims => "read_queued_startup_claims",
        ReadRecoveryEntryChannels => "read_recovery_entry_channels",
        ReadRecoveryLadderHold => "read_recovery_ladder_hold",
        ReadRecoveryLadderInstance => "read_recovery_ladder_instance",
        ReadRecoveryLadderTrigger => "read_recovery_ladder_trigger",
        ReadReleasedInstanceLease => "read_released_instance_lease",
        ReadReleasedInstanceRuns => "read_released_instance_runs",
        ReadResourceCloseConnection => "read_resource_close_connection",
        ReadResourceCloseInstance => "read_resource_close_instance",
        ReadResourceCloseLease => "read_resource_close_lease",
        ReadRoutineGate => "read_routine_gate",
        ReadRuntimeClock => "read_runtime_clock",
        ReadRuntimeDebugEventContext => "read_runtime_debug_event_context",
        ReadRuntimeDebugRun => "read_runtime_debug_run",
        ReadRuntimeFactPosition => "read_runtime_fact_position",
        ReadRuntimeFactSnapshot => "read_runtime_fact_snapshot",
        ReadRuntimeFatal => "read_runtime_fatal",
        ReadRuntimeHealth => "read_runtime_health",
        ReadRuntimeShutdown => "read_runtime_shutdown",
        ReadRuntimeStatusPolicyGames => "read_runtime_status_policy_games",
        ReadRuntimeStatusRegistry => "read_runtime_status_registry",
        ReadRuntimeStatusScheduler => "read_runtime_status_scheduler",
        ReadRuntimeStatusSchedulingPause => "read_runtime_status_scheduling_pause",
        ReadScheduledPolicyOutcome => "read_scheduled_policy_outcome",
        ReadScheduledResolution => "read_scheduled_resolution",
        ReadSchedulingPauseFact => "read_scheduling_pause_fact",
        ReadSchedulingPauseFactClock => "read_scheduling_pause_fact_clock",
        ReadSchedulingPauseScopes => "read_scheduling_pause_scopes",
        ReadSchedulingPauseTable => "read_scheduling_pause_table",
        ReadSelectionState => "read_selection_state",
        ReadStrategicOutcomeKeys => "read_strategic_outcome_keys",
        ReadStrategicReport => "read_strategic_report",
        ReadSupersededCatalogApprovals => "read_superseded_catalog_approvals",
        ReadSystemClock => "read_system_clock",
        ReadTaskLeaseConnection => "read_task_lease_connection",
        // Retired in 0.12.200: `read_test_ledger_head`.
        ReadTransferRequest => "read_transfer_request",
        ReadUnsettledDispatchInstance => "read_unsettled_dispatch_instance",
        ReadUnsettledDispatchRecords => "read_unsettled_dispatch_records",
        RebindInstanceEndpoint => "rebind_instance_endpoint",
        RebuildApprovalProjection => "rebuild_approval_projection",
        ReceiveRuntimeSubscription => "receive_runtime_subscription",
        ReconcilePerformanceControl => "reconcile_performance_control",
        ReconcilePerformanceTick => "reconcile_performance_tick",
        ReconcilePolicyDispatches => "reconcile_policy_dispatches",
        ReconcilePolicyOutcomes => "reconcile_policy_outcomes",
        ReconcilePolicySettlements => "reconcile_policy_settlements",
        ReconcileReleaseState => "reconcile_release_state",
        ReconcileRuntimeState => "reconcile_runtime_state",
        RecordBackendSelfcheckFacts => "record_backend_selfcheck_facts",
        RecordClaimGrant => "record_claim_grant",
        RecordConfiguredApproval => "record_configured_approval",
        RecordContainedTaskCapture => "record_contained_task_capture",
        RecordContainedTaskEffect => "record_contained_task_effect",
        RecordContainedTaskPin => "record_contained_task_pin",
        RecordContainedTaskSelection => "record_contained_task_selection",
        RecordContainedTaskStability => "record_contained_task_stability",
        RecordMonitorRestoreFailure => "record_monitor_restore_failure",
        RecordOpenScheduledDispatches => "record_open_scheduled_dispatches",
        RecordOwnerResourceClose => "record_owner_resource_close",
        RecordPerformanceEventReference => "record_performance_event_reference",
        RecordPerformanceMonitorFailure => "record_performance_monitor_failure",
        RecordPerformancePipelineSignal => "record_performance_pipeline_signal",
        RecordPerformanceProbeSample => "record_performance_probe_sample",
        RecordPipelinePerformance => "record_pipeline_performance",
        RecordPolicyAdmissionFailure => "record_policy_admission_failure",
        RecordPolicyDispatchOutcome => "record_policy_dispatch_outcome",
        RecordPolicyDispatchStart => "record_policy_dispatch_start",
        RecordPolicyPlanningSignal => "record_policy_planning_signal",
        RecordPolicySettlementFacts => "record_policy_settlement_facts",
        RecordPreparationAttempt => "record_preparation_attempt",
        RecordQueueTerminal => "record_queue_terminal",
        RecordQueuedRequestTerminal => "record_queued_request_terminal",
        RecordRuntimeFact => "record_runtime_fact",
        RecordRuntimeLifecycleFailure => "record_runtime_lifecycle_failure",
        RecordScheduledDispatchDiagnostic => "record_scheduled_dispatch_diagnostic",
        RecordScheduledResolution => "record_scheduled_resolution",
        RecordSchedulerPreemption => "record_scheduler_preemption",
        RecordTrustedPolicyDispatch => "record_trusted_policy_dispatch",
        RecordTrustedPolicyDispatches => "record_trusted_policy_dispatches",
        // Workflow #384 D2-S5.
        RecordFactRefreshTransitions => "record_fact_refresh_transitions",
        // FOREIGN-WRITE fix round 1.
        RecordVendorOutputWarnings => "record_vendor_output_warnings",
        // Since 0.12.197: the watch of the adb gate, what it records of it and its end with the host.
        RecordAdbGate => "record_adb_gate",
        RecoverApplicationLifecycle => "recover_application_lifecycle",
        RecoverContainedTask => "recover_contained_task",
        RecoverContainedTaskTerminal => "recover_contained_task_terminal",
        RecoverFactStore => "recover_fact_store",
        RecoverIdempotentLeaseRequest => "recover_idempotent_lease_request",
        RecoverIdempotentRuntimeRequest => "recover_idempotent_runtime_request",
        RecoverOnlinePolicyOutcomes => "recover_online_policy_outcomes",
        RecoverPerformanceInstance => "recover_performance_instance",
        RecoverPerformancePipelineMonitor => "recover_performance_pipeline_monitor",
        RecoverPolicyControl => "recover_policy_control",
        RecoverPolicyDispatchClocks => "recover_policy_dispatch_clocks",
        RecoverPolicyDispatches => "recover_policy_dispatches",
        RecoverPolicyOutcomePosition => "recover_policy_outcome_position",
        RecoverPolicyPlanningSignals => "recover_policy_planning_signals",
        RecoverPolicySchedulingOutcomes => "recover_policy_scheduling_outcomes",
        RecoverPolicySchedulingTerminal => "recover_policy_scheduling_terminal",
        RecoverProposalApprovals => "recover_proposal_approvals",
        RecoverQueuedLeaseGrant => "recover_queued_lease_grant",
        RecoverRuntimeFacts => "recover_runtime_facts",
        RecoverSafeReset => "recover_safe_reset",
        RecoverUnreleasedPolicyRuns => "recover_unreleased_policy_runs",
        RefuseMonitorProbe => "refuse_monitor_probe",
        RegisterHostClaimWork => "register_host_claim_work",
        RegisterQueuedRequest => "register_queued_request",
        RegisterScheduledResolution => "register_scheduled_resolution",
        // Retired in 0.12.200: `reject_install_request`.
        ReleaseFailedPolicyRun => "release_failed_policy_run",
        ReleaseHostKey => "release_host_key",
        ReleasePausedInstance => "release_paused_instance",
        RemoveQueuedRequest => "remove_queued_request",
        RenewHeldLease => "renew_held_lease",
        RenewHostKey => "renew_host_key",
        ReplayFactEvent => "replay_fact_event",
        ReplayFactInputBoundary => "replay_fact_input_boundary",
        ReplayMonitorConfiguration => "replay_monitor_configuration",
        ReplayMonitorEvent => "replay_monitor_event",
        ReplayMonitorRevision => "replay_monitor_revision",
        ReplayMonitorUnchangedState => "replay_monitor_unchanged_state",
        ReplayPolicyDispatch => "replay_policy_dispatch",
        ReplayPolicyDispatchOutcome => "replay_policy_dispatch_outcome",
        ReplayPolicyExecutionOutcome => "replay_policy_execution_outcome",
        ReplayPolicyFailureIdentity => "replay_policy_failure_identity",
        ReplayReleaseLease => "replay_release_lease",
        ReplayRenewLease => "replay_renew_lease",
        ReplayScheduledPolicyCompletion => "replay_scheduled_policy_completion",
        RequestHostClaim => "request_host_claim",
        RequireBoundAdbEndpoint => "require_bound_adb_endpoint",
        RequireForegroundApplication => "require_foreground_application",
        RequirePhysicalExecutionBackend => "require_physical_execution_backend",
        ReservePolicyBudget => "reserve_policy_budget",
        ReservePolicyDetectionBudget => "reserve_policy_detection_budget",
        ResolveActivityWindow => "resolve_activity_window",
        ResolveCatalogGeneration => "resolve_catalog_generation",
        ResolveClientActionInstance => "resolve_client_action_instance",
        ResolveCommittedInputFrame => "resolve_committed_input_frame",
        ResolveContainedTaskConfiguration => "resolve_contained_task_configuration",
        ResolveCurrentLabOperation => "resolve_current_lab_operation",
        ResolveDeviceSessionGate => "resolve_device_session_gate",
        // Retired in 0.12.200: `resolve_governance_identity_instance`.
        ResolveInputFrame => "resolve_input_frame",
        ResolveLabInputEvidence => "resolve_lab_input_evidence",
        ResolveMonitorInstance => "resolve_monitor_instance",
        ResolveNemuCloseInstance => "resolve_nemu_close_instance",
        ResolveNemuInputConfiguration => "resolve_nemu_input_configuration",
        ResolvePerformancePipelineInstance => "resolve_performance_pipeline_instance",
        ResolvePolicyControl => "resolve_policy_control",
        ResolvePolicySettlementInstance => "resolve_policy_settlement_instance",
        ResolvePrerequisiteChain => "resolve_prerequisite_chain",
        ResolveRetryRound => "resolve_retry_round",
        ResolveRuntimeInstance => "resolve_runtime_instance",
        ResourceTargetViewActivePolicy => "resource_target_view_active_policy",
        ResourceTargetViewFacts => "resource_target_view_facts",
        ResourceTargetViewOutcomeKeys => "resource_target_view_outcome_keys",
        ResourceTargetViewOutcomeState => "resource_target_view_outcome_state",
        RestoreArtifactMaterial => "restore_artifact_material",
        // Retired in 0.12.200: `restore_install_pauses`.
        RestoreSchedulingPauses => "restore_scheduling_pauses",
        RetainUnconfirmedOwner => "retain_unconfirmed_owner",
        RetainUnconfirmedOwnerFile => "retain_unconfirmed_owner_file",
        RollbackLease => "rollback_lease",
        RollbackPolicyCatalog => "rollback_policy_catalog",
        RollbackReleaseSet => "rollback_release_set",
        // Workflow #429 R-0: the routine summary read (R-12).
        RoutineSummary => "routine_summary",
        RunContainedTaskCapture => "run_contained_task_capture",
        /// Workflow #369 S6c: an autostart claim's hold and Start on its instance's worker.
        RunEmulatorAutostart => "run_emulator_autostart",
        // Workflow #429 R-0: run a bound task now (R-5).
        RunInstanceTask => "run_instance_task",
        RunInstanceWorker => "run_instance_worker",
        /// Workflow #427-A: the policy driver hands an admitted scheduled run to its instance's
        /// worker, registering it as in flight.
        HandOffScheduledPolicyRun => "hand_off_scheduled_policy_run",
        /// Workflow #427-A: a handed-off scheduled run on its instance's worker: its admission,
        /// run and settlement.
        RunHandedPolicyRun => "run_handed_policy_run",
        /// Workflow #427-A: a read of the in-flight policy runs (occupancy, reconciliation,
        /// pause and install drain).
        ReadPolicyRunsInFlight => "read_policy_runs_in_flight",
        /// Workflow #427-A: a change of the in-flight policy runs (registration, its end).
        UpdatePolicyRunsInFlight => "update_policy_runs_in_flight",
        RunMonitorCapture => "run_monitor_capture",
        RunMonitorProbe => "run_monitor_probe",
        /// Workflow #501 S4: a run's external step: its runner's recheck, its check of the
        /// application in front, its program's run and the end of its process tree, and its
        /// attachments.
        RunExternalStep => "run_external_step",
        /// Workflow #501 S4: the lend of an instance's device to an external step's program: the
        /// instance marked lent from the program's start, and its own session closed once the
        /// program answered its handshake. Fix round 1: named under the `external_` domain (G8),
        /// and also the lease's lend, its end, and the check that the run's key is still its own.
        ExternalDeviceLend => "external_device_lend",
        RunPerformanceProbe => "run_performance_probe",
        RunPreparedPackage => "run_prepared_package",
        RunRecoveryLadder => "run_recovery_ladder",
        // #411 A38: one recheck of a fence that waits for a person, on its instance's worker.
        RunResourceFenceRecheck => "run_resource_fence_recheck",
        RunScheduledContainedTask => "run_scheduled_contained_task",
        // Workflow #489 AVAIL-1: one probe of an unavailable instance, on its instance's worker.
        RunUnavailableProbe => "run_unavailable_probe",
        RunStartupPackage => "run_startup_package",
        RuntimeLocalIpc => "runtime_local_ipc",
        RuntimeRequestDecodeFailed => "runtime_request_decode_failed",
        RuntimeRequestIdReused => "runtime_request_id_reused",
        RuntimeStateObservationKind => "runtime_state_observation_kind",
        RuntimeStateSource => "runtime_state_source",
        SampleActivityInterval => "sample_activity_interval",
        SampleCapacityBeforeBusiness => "sample_capacity_before_business",
        SamplePerformance => "sample_performance",
        SamplePerformanceLedger => "sample_performance_ledger",
        SamplePerformanceMonitor => "sample_performance_monitor",
        SanitizeRuntimeEvent => "sanitize_runtime_event",
        ScanExpiredLeases => "scan_expired_leases",
        ScanInstanceExpiry => "scan_instance_expiry",
        ScheduleStartupPackage => "schedule_startup_package",
        SchedulerAdmission => "scheduler_admission",
        SeedPolicyInstanceFacts => "seed_policy_instance_facts",
        SelectPolicySettlements => "select_policy_settlements",
        SelectRuntimeStorage => "select_runtime_storage",
        ServeRuntimeConnection => "serve_runtime_connection",
        SetReadTimeout => "set_read_timeout",
        SetTcpNodelay => "set_tcp_nodelay",
        SetWriteTimeout => "set_write_timeout",
        SettleClientReset => "settle_client_reset",
        SettlePreviousEpochContainedRuns => "settle_previous_epoch_contained_runs",
        SnapshotPolicyInputIdentityOutcomeState => "snapshot_policy_input_identity_outcome_state",
        SnapshotPolicyOutcomeState => "snapshot_policy_outcome_state",
        SnapshotStrategicOutcomeState => "snapshot_strategic_outcome_state",
        SpawnInstanceWorkers => "spawn_instance_workers",
        StageCatalogGeneration => "stage_catalog_generation",
        StagePolicyCatalog => "stage_policy_catalog",
        StageReleaseSet => "stage_release_set",
        StartRuntimeHost => "start_runtime_host",
        // Workflow #429 R-0: stop an instance's run, the Runtime resetting (R-6).
        StopInstanceRun => "stop_instance_run",
        StopInstanceWorkers => "stop_instance_workers",
        StoreStrategicReport => "store_strategic_report",
        SupersedePreparationAttempt => "supersede_preparation_attempt",
        SuspendPerformanceInstance => "suspend_performance_instance",
        SwitchActiveCatalog => "switch_active_catalog",
        SwitchActivePolicyCatalog => "switch_active_policy_catalog",
        SwitchReleaseSet => "switch_release_set",
        SyncPerformanceWorkloads => "sync_performance_workloads",
        SynchronizeFactStore => "synchronize_fact_store",
        TakeFailedTaskTerminal => "take_failed_task_terminal",
        TakeHostClaimWork => "take_host_claim_work",
        TaskDiagnosticFailed => "task_diagnostic_failed",
        TransitionPerformanceControl => "transition_performance_control",
        TryLockInstanceAdmission => "try_lock_instance_admission",
        UnloadPack => "unload_pack",
        UnlockOwnerFile => "unlock_owner_file",
        UpdateOwnerFile => "update_owner_file",
        UpdateOwnerResourceDisposition => "update_owner_resource_disposition",
        UpdatePerformancePressures => "update_performance_pressures",
        UpdatePolicySchedulingOutcome => "update_policy_scheduling_outcome",
        UpdateRuntimeDebugRunOutcome => "update_runtime_debug_run_outcome",
        // `upgrade_state` and `upgrade_state_status` are retired in 0.12.181 (Workflow #378, the
        // coordinator's ruling of 12-20): their request kinds went in 0.12.63 (Workflow #434
        // LAB-6S4a).
        ValidateCatalogFailure => "validate_catalog_failure",
        ValidateFactInputBoundary => "validate_fact_input_boundary",
        // Retired in 0.12.200: `validate_install_pause_scopes`.
        ValidateLabAfterProjection => "validate_lab_after_projection",
        ValidateLabArrivalToken => "validate_lab_arrival_token",
        ValidateLedgerMaintenance => "validate_ledger_maintenance",
        ValidateMonitorInstance => "validate_monitor_instance",
        ValidateMonitorRegistry => "validate_monitor_registry",
        ValidatePerformanceConfig => "validate_performance_config",
        ValidatePerformanceControlConfig => "validate_performance_control_config",
        ValidatePolicyDetectionBudget => "validate_policy_detection_budget",
        ValidatePolicyDispatch => "validate_policy_dispatch",
        ValidatePolicyFactFreshness => "validate_policy_fact_freshness",
        ValidatePolicyInstanceMetadata => "validate_policy_instance_metadata",
        ValidatePolicyOutcomeDeclaration => "validate_policy_outcome_declaration",
        ValidatePolicyOutcomeKeySnapshot => "validate_policy_outcome_key_snapshot",
        ValidatePolicyRunContext => "validate_policy_run_context",
        ValidatePolicyRunFailure => "validate_policy_run_failure",
        ValidatePolicyRunRelease => "validate_policy_run_release",
        ValidatePolicyRunTerminal => "validate_policy_run_terminal",
        ValidatePolicyRuntimeRequest => "validate_policy_runtime_request",
        ValidatePolicySchedulingAdmission => "validate_policy_scheduling_admission",
        ValidateProcedureManifest => "validate_procedure_manifest",
        ValidateRuntimeConfig => "validate_runtime_config",
        ValidateRuntimeLease => "validate_runtime_lease",
        ValidateScheduledPolicyTerminal => "validate_scheduled_policy_terminal",
        ValidateTaskGeometryInput => "validate_task_geometry_input",
        ValidateTaskGeometrySession => "validate_task_geometry_session",
        VerifyBackupBinding => "verify_backup_binding",
        VerifyCompleteArtifactMaterial => "verify_complete_artifact_material",
        // Retired in 0.12.200: `verify_install_previous`, `verify_install_previous_shutdown`.
        VerifyLedgerArchive => "verify_ledger_archive",
        VerifyProposalReports => "verify_proposal_reports",
        VerifyRecoveredContainedTaskLease => "verify_recovered_contained_task_lease",
        VerifyRestoredRoot => "verify_restored_root",
        VerifyStrategicEvidence => "verify_strategic_evidence",
        WaitClaimGrant => "wait_claim_grant",
        // Retired in 0.12.200: `wait_install_release`.
        WaitLabArrival => "wait_lab_arrival",
        WithholdPolicyInstanceAvailability => "withhold_policy_instance_availability",
        WriteCatalogState => "write_catalog_state",
        /// Workflow #285 R4: writing one of the two small files beside a ledger database written anew,
        /// written.json once it was written to its end or build.json once it passed every check. Writing
        /// the database itself is `ledger_reclaim_build`.
        WriteLedgerReclaimBuildRecord => "write_ledger_reclaim_build_record",
        /// Workflow #285 R4: writing which ledger records this Runtime read, for a rehearsal that asks
        /// for it (`ledger_observer.start_read_log_path`), at the end of the start and of the close.
        WriteLedgerStartReads => "write_ledger_start_reads",
        WriteOwnerFile => "write_owner_file",
        // Workflow #378 A3: the stages of runtime lifecycle failures (`runtime.failed`), which
        // were the dotted tokens `runtime.lifecycle.*`; since A2-P also the detail's stage.
        // Retired in 0.12.200: `runtime_lifecycle_install_drain`, `runtime_lifecycle_install_held`,
        // `runtime_lifecycle_install_release`.
        RuntimeLifecyclePolicyInitialization => "runtime_lifecycle_policy_initialization",
        RuntimeLifecyclePolicyMonitor => "runtime_lifecycle_policy_monitor",
        RuntimeLifecyclePolicyForward => "runtime_lifecycle_policy_forward",
        RuntimeLifecycleStrategicReport => "runtime_lifecycle_strategic_report",
        RuntimeLifecycleSessionClose => "runtime_lifecycle_session_close",
        RuntimeLifecycleConnectionPreparation => "runtime_lifecycle_connection_preparation",
        RuntimeLifecycleOperationCleanup => "runtime_lifecycle_operation_cleanup",
        RuntimeLifecycleConnectionCleanup => "runtime_lifecycle_connection_cleanup",
        RuntimeLifecycleShutdownJoin => "runtime_lifecycle_shutdown_join",
        RuntimeLifecycleInfoFileRemoval => "runtime_lifecycle_info_file_removal",
        RuntimeLifecycleRetainedReference => "runtime_lifecycle_retained_reference",
        RuntimeLifecycleHostClose => "runtime_lifecycle_host_close",
        RuntimeLifecyclePolicyDriver => "runtime_lifecycle_policy_driver",
        RuntimeLifecyclePolicyControl => "runtime_lifecycle_policy_control",
        RuntimeLifecyclePolicyBootstrap => "runtime_lifecycle_policy_bootstrap",
        RuntimeLifecycleSelectionRecord => "runtime_lifecycle_selection_record",
        RuntimeLifecycleShutdownRequested => "runtime_lifecycle_shutdown_requested",
        // Workflow #373 NAV-6: reading and recording a standard-pack game root, and the shared
        // interrupt pages of a run.
        StandardPackRead => "standard_pack_read",
        StandardPackRegister => "standard_pack_register",
        InterruptCheck => "interrupt_check",
        InterruptHandle => "interrupt_handle",
        // Workflow #373 NAV-5: an entry gate's full match, its route, an edge's package and a
        // recovery chain step.
        NavigationLocate => "navigation_locate",
        NavigationRoute => "navigation_route",
        NavigationHop => "navigation_hop",
        NavigationChain => "navigation_chain",
        AdbEndpointPending => "adb_endpoint_pending",
        AdbEndpointUnresolved => "adb_endpoint_unresolved",
        // Workflow #398 RD-1b: a handset the private binding file binds no device to.
        DeviceEndpointUnbound => "device_endpoint_unbound",
        // Workflow #479 F-2: an iOS handset, for which this build has no backend.
        DeviceSystemUnsupported => "device_system_unsupported",
        DeviceRegistryInputOperation => "device_registry_input_operation",
        EmulatorControlBinding => "emulator_control_binding",
        EmulatorControlRegistration => "emulator_control_registration",
        /// Workflow #369 S6c: the report lines of the configured emulator starts.
        EmulatorAutostartReports => "emulator_autostart_reports",
        RuntimeIpcRequestRead => "runtime_ipc_request_read",
        RuntimeIpcRequestDecode => "runtime_ipc_request_decode",
        RuntimeIpcRequestCache => "runtime_ipc_request_cache",
        RuntimeIpcDispatch => "runtime_ipc_dispatch",
        RuntimeIpcReceiptBuild => "runtime_ipc_receipt_build",
        RuntimeIpcReceiptWrite => "runtime_ipc_receipt_write",
        RuntimeIpcConnectionPanic => "runtime_ipc_connection_panic",
        FrameRetentionMove => "frame_retention_move",
        FrameRetentionCounter => "frame_retention_counter",
        FrameRetentionRemove => "frame_retention_remove",
        // Workflow #411 A29: deleting a removed or moved frame's use lock.
        FrameRetentionLockRemove => "frame_retention_lock_remove",
        RuntimeMonitorRestore => "runtime_monitor_restore",
        ObservationFailed => "observation_failed",
        InstanceDiscoveryFailed => "instance_discovery_failed",
        MumuManagerControl => "mumu_manager_control",
        MumuManagerProcessList => "mumu_manager_process_list",
        MaterialReadAttempt => "material_read_attempt",
        UnlockOwnerLedger => "unlock_owner_ledger",
        MaterialReadDeadlineCompute => "material_read_deadline_compute",
        MaterialReadLengthConvert => "material_read_length_convert",
        EffectiveConfigurationSizeCheck => "effective_configuration_size_check",
        // Workflow #387 D1c: direction ①'s count on the append path and its admission by the
        // lease sweep; the record of a code the catalog does not list.
        RecoveryStabilityCount => "recovery_stability_count",
        RecoveryStabilityAdmission => "recovery_stability_admission",
        RecoveryUnclassifiedNote => "recovery_unclassified_note",
        // Workflow #398 RD-2: the device-link watch of the handsets, the link states it applies,
        // the restore preparation it queues and the retained session it closes.
        DeviceLinkWatch => "device_link_watch",
        DeviceLinkApply => "device_link_apply",
        DeviceLinkRestore => "device_link_restore",
        DeviceLinkSessionClose => "device_link_session_close",
        DeviceLinkReconnect => "device_link_reconnect",
        DeviceLinkRead => "device_link_read",
        DeviceLinkRun => "device_link_run",
        // Workflow #411 A22: the check of a direct run's recovery binding in its preparation.
        CheckRecoveryBinding => "check_recovery_binding",
        // #411 Lab L5: the check that no input reached the instance while a keyless online Lab
        // observation took its frames.
        CheckObservationSampleInputs => "check_observation_sample_inputs",
        // #402 HS-2: an instance's backend switch, and the start's write of the restored
        // backends into the registry before any instance is prepared.
        SwitchInstanceBackends => "switch_instance_backends",
        ApplyRestoredBackends => "apply_restored_backends",
        // Workflow #513 B1-1a: an `ApplyInstanceChange`, from the reading of the named file
        // through the comparisons with the configuration in use.
        ApplyInstanceChange => "apply_instance_change",
        // Workflow #437 MAPP-2a: the switch that brings a member of a device group of several to
        // the front before its run, and its parts.
        SwitchApplication => "switch_application",
        // Workflow #437 G1 fix round 2: the lease sweep's step that queues the start preparation
        // of a member the device's hold refused (its list of such members, the member's pause, the
        // device's state, its mark as queued), the claim's queueing and lease time, the settlement
        // of a claim the queue refused, and the preparation on the member's worker.
        ListHeldStartPreparations => "list_held_start_preparations",
        ReadHeldStartPreparationPause => "read_held_start_preparation_pause",
        ReadHeldStartPreparationDevice => "read_held_start_preparation_device",
        MarkHeldStartPreparationQueued => "mark_held_start_preparation_queued",
        QueueHeldStartPreparation => "queue_held_start_preparation",
        ReadHeldStartPreparationClaimTtl => "read_held_start_preparation_claim_ttl",
        SettleHeldStartPreparation => "settle_held_start_preparation",
        RunHeldStartPreparation => "run_held_start_preparation",
        // Workflow #463 S3-8: the check of a direct run's given variable values in its
        // preparation.
        CheckRunVariables => "check_run_variables",
        // #479 PERSON fix round 1: the instances that wait for a person, as the host keeps them
        // beside their fact for its gates.
        ReadPersonWaits => "read_person_waits",
        // RESUME-DEFER: a member's resume whose reconnect claim another member's holder kept from
        // it (the read of that holder and the resume's hold until its lift is done), the queueing
        // of the reconnect on a claim of the Runtime's own, its run on the device's worker, and
        // the routine gate's read of whether one waits (fix round 1: and an instance pause's read
        // of the ones it cancels).
        ResumeDeferReconnect => "resume_defer_reconnect",
        QueueDeferredResumeReconnect => "queue_deferred_resume_reconnect",
        RunDeferredResumeReconnect => "run_deferred_resume_reconnect",
        ReadDeferredResumeReconnect => "read_deferred_resume_reconnect",
        // PAUSE-EXPIRY: the lease sweep's step that lifts the instance pauses whose deadline has
        // come (the read of the due ones, a lift without a reconnect, the queueing of a claim of
        // the Runtime's own, a failure's rest), and that claim's run on the device's worker (the
        // lift under the persist gate and the reconnect on its key).
        ExpireSchedulingPauses => "expire_scheduling_pauses",
        RunSchedulingPauseExpiry => "run_scheduling_pause_expiry",
        // A realtime takeover handed over (0.12.196): the lease sweep's step that looks at the
        // battles that run out (which ones, when, the queueing of a claim of the Runtime's own), and
        // one look on the device's worker.
        QueueRealtimeLooks => "queue_realtime_looks",
        RunRealtimeLook => "run_realtime_look",
    }
}

actingcommand_contract::outcome_vocabulary! {
    /// #402 HS-2 (register §1.270; design HS-M §3.6): why `backend_switch_refused` refused an
    /// instance's backend switch (vocabulary `backend_switch_problem`).
    pub enum BackendSwitchProblem: "backend_switch_problem" {
        /// The instance was not free within the switch claim's wait: a run, a ladder, a lease,
        /// a Lab operation or another operator claim held it.
        InstanceBusy => "instance_busy",
        /// A player holds the instance.
        PlayerHeld => "player_held",
        /// A #403 fence holds the instance; a self-check lifts it.
        InstanceFenced => "instance_fenced",
        /// The instance's endpoint is pending (its emulator is stopped) or its handset is not
        /// bound: no backend can open.
        EndpointUnavailable => "endpoint_unavailable",
        /// The new backends did not open or pass their self-check; the previous ones are back.
        OpenFailed => "open_failed",
        /// The new backends did not open, and the previous ones did not open again either: the
        /// instance is unavailable, the others are untouched.
        RestoreFailed => "restore_failed",
    }
}

actingcommand_contract::outcome_vocabulary! {
    /// Workflow #513 B1-1a (the coordinator's shape): why `instance_change_refused` refused an
    /// `ApplyInstanceChange` (vocabulary `instance_change_problem`).
    pub enum InstanceChangeProblem: "instance_change_problem" {
        /// No `part`, or a `part` that is no candidate's name beside the configuration file.
        CandidateNameInvalid => "candidate_name_invalid",
        /// The candidate cannot be read or decoded as the start reads its file.
        CandidateUnreadable => "candidate_unreadable",
        /// The file's sha256 is not the request's `config_sha256`.
        ConfigChanged => "config_changed",
        /// A start would refuse the candidate.
        CandidateInvalid => "candidate_invalid",
        /// The candidate differs from the configuration in use outside one instance's part.
        NotSingleInstance => "not_single_instance",
        /// The change of the one instance would change another instance, or an instruction value
        /// of another instance or of no instance.
        OtherInstancesAffected => "other_instances_affected",
        /// The comparison of the files and that of the rows in effect do not agree.
        ChecksDisagree => "checks_disagree",
        /// The candidate's subsystems are not those in use: one is there on one side only, or is
        /// on or off, or for a reason, otherwise.
        SubsystemsChanged => "subsystems_changed",
        /// A change this Runtime does not make.
        UnsupportedChange => "unsupported_change",
        /// Workflow #513 B1-1b: the apply's discovery of the instance it adds, bound by
        /// discovery, failed or found it as a start would refuse it.
        DiscoveryFailed => "discovery_failed",
        /// Workflow #513 B1-3a: the apply of a removal found the instance not quiet under its
        /// admission guard (not paused at `released`, or a lease, a queued entry, a ladder, a run
        /// or a policy run registered on it, or its guard taken); nothing waited. Workflow #513
        /// B1-4: so did the apply of a changed entry whose members need it quiet, or whose session
        /// could not be closed, or whose settings its realtime takeover judges by. Since 0.12.197: so
        /// did the apply that adds a handset to a phone, or removes one, which an application of that
        /// phone has (`aliases`, unless it is the instance itself).
        InstanceNotQuiet => "instance_not_quiet",
        /// Workflow #501 E1: the apply of a change of the external runners found a registered run
        /// whose package names a runner the change removes or replaces; nothing waited.
        ExternalRunnerInUse => "external_runner_in_use",
    }
}

/// Spellings that only runtime-host's own test scaffolding uses (the `*_for_test` methods, test
/// hooks and injected failures). They exist only in test builds: the Runtime never emits them,
/// so they are neither in the catalog nor seen by the outcome guard, which skips test code.
#[cfg(test)]
pub(crate) mod test_spellings {
    actingcommand_contract::outcome_codes! {
        /// Test-only codes of injected and scaffolding failures.
        pub(crate) enum TestCode {
            // Workflow #522 BOOK-B3: a read of the rules of a run's readings made to fail, as a
            // catalog that cannot be read fails it.
            BookRulesUnreadForTest => "book_rules_unread_for_test": error / none,
            // Workflow #522 BOOK-B4a-3: a write of a resource book the store does not take.
            BookWriteRefusedForTest => "book_write_refused_for_test": error / none,
            ContainedTaskCheckpointTestHookAlreadyInstalled => "contained_task_checkpoint_test_hook_already_installed": error / none,
            // Workflow #453 S12: a hand-over of `actingd claim-state-root` stopped after one of
            // its steps, as a process that died there would.
            HandOverCrashedForTest => "hand_over_crashed_for_test": error / none,
            // Workflow #513 B1-1b: an apply of a change of one instance stopped after one of its
            // steps, as a Runtime that ended there would.
            InstanceChangeStoppedForTest => "instance_change_stopped_for_test": error / none,
            LeaseCleanupFailed => "lease_cleanup_failed": error / none,
            // #480 PG-2c fix round 1: a check of a pause's hand-back made to fail as a failure of
            // the Runtime that is not fatal and concerns only the operation does.
            PauseCheckFailedForTest => "pause_check_failed_for_test": error / none,
            // PAUSE-EXPIRY: a lift of a pause at its deadline made to fail as a failure of the
            // Runtime that is not fatal does.
            PauseExpiryFailedForTest => "pause_expiry_failed_for_test": error / none,
            PolicyOutcomeProjectionInjectedFailure => "policy_outcome_projection_injected_failure": error / none,
            PolicyOutcomeTransitionTestHookAlreadyInstalled => "policy_outcome_transition_test_hook_already_installed": error / none,
            QueueOperationTestHookAlreadyInstalled => "queue_operation_test_hook_already_installed": error / none,
            // RUN-SCOPE fix round 1 (U3): the ledger refused a run's breach warning, as it refuses
            // a record it cannot write.
            RunBreachWarningInjectedRefusal => "run_breach_warning_injected_refusal": error / none,
            // REC-CONTENT (test 7): the ledger's write of a run's record failed, as a writer that
            // gave up on it would fail it.
            RunRecordWriteInjectedFailure => "run_record_write_injected_failure": error / none,
            ScheduledPolicyCheckpointMarkerWriteFailed => "scheduled_policy_checkpoint_marker_write_failed": error / none,
            ScheduledPolicyCheckpointTestHookAlreadyInstalled => "scheduled_policy_checkpoint_test_hook_already_installed": error / none,
            SchedulingTerminalAppendInjectedFailure => "scheduling_terminal_append_injected_failure": error / none,
            // Workflow #453 S11 fix round 1: a start made to fail right after its claim of the
            // state root, before the ledger is opened.
            StartFailedAfterClaimForTest => "start_failed_after_claim_for_test": error / none,
            // #411 A65: a start made to fail right after it appended its start event.
            StartFailedAfterStartEventForTest => "start_failed_after_start_event_for_test": error / none,
            TestClaimNotGranted => "test_claim_not_granted": error / none,
            TestInstanceMissing => "test_instance_missing": error / none,
            TestLeaseExpiryCheckpointDuplicate => "test_lease_expiry_checkpoint_duplicate": error / none,
            TestLeaseExpiryCheckpointInconsistent => "test_lease_expiry_checkpoint_inconsistent": error / none,
            TestLeaseExpiryCheckpointMissing => "test_lease_expiry_checkpoint_missing": error / none,
            TestLeaseExpiryTerminalMissing => "test_lease_expiry_terminal_missing": error / none,
            TestLeaseExpiryTerminalNotUnique => "test_lease_expiry_terminal_not_unique": error / none,
            TestLeaseExpiryTerminalTokenStillActive => "test_lease_expiry_terminal_token_still_active": error / none,
            TestLeaseExpiryTokenCandidateNotUnique => "test_lease_expiry_token_candidate_not_unique": error / none,
            TestLeaseExpiryTokenCleanupIncomplete => "test_lease_expiry_token_cleanup_incomplete": error / none,
            TestLeaseExpiryTokenIdentityMismatch => "test_lease_expiry_token_identity_mismatch": error / none,
            TestLeaseExpiryTokenMissing => "test_lease_expiry_token_missing": error / none,
            TestLeaseExpiryTokenNotDue => "test_lease_expiry_token_not_due": error / none,
            TestReceiptInvalid => "test_receipt_invalid": error / none,
            TestReceiptMissing => "test_receipt_missing": error / none,
        }
    }

    actingcommand_contract::outcome_locations! {
        /// Test-only operations of the test scaffolding.
        pub(crate) enum TestLocation {
            ActivatePolicyCatalogWithExpectedForTest => "activate_policy_catalog_with_expected_for_test",
            AppendPolicyExecution => "append_policy_execution",
            AppendRuntimeFactSnapshotForTest => "append_runtime_fact_snapshot_for_test",
            AppendTestApprovalEvent => "append_test_approval_event",
            AppendTestContainedTaskSemantic => "append_test_contained_task_semantic",
            AppendTestLifecycleObserved => "append_test_lifecycle_observed",
            BuildTestClaimConnection => "build_test_claim_connection",
            CompletePolicySuccessWithPartialLinksForTest => "complete_policy_success_with_partial_links_for_test",
            CompleteScheduledPolicyFailureWithoutTerminalForTest => "complete_scheduled_policy_failure_without_terminal_for_test",
            CompleteScheduledPolicySuccessWithoutTerminalForTest => "complete_scheduled_policy_success_without_terminal_for_test",
            ConsumeContainedTaskCheckpointTestHook => "consume_contained_task_checkpoint_test_hook",
            // #411 A36c: the hook between a PP-OCR diagnostic stream's writes and its seal.
            ConsumePpocrSealTestHook => "consume_ppocr_seal_test_hook",
            ConsumeScheduledPolicyCheckpointTestHook => "consume_scheduled_policy_checkpoint_test_hook",
            // ISO-M (#419): `contain_failure` at a boundary, and a fence that fails.
            ContainFailureForTest => "contain_failure_for_test",
            // Workflow #453 S12: a test stops a hand-over after one of its steps.
            CrashHandOverForTest => "crash_hand_over_for_test",
            ExpireAllQueuedForTest => "expire_all_queued_for_test",
            ExpireDueLeasesForTest => "expire_due_leases_for_test",
            ExpireLeaseOnceForTest => "expire_lease_once_for_test",
            // Workflow #463 U1b, fix round 3: a test makes a scheduled run's read of its break-in
            // fail.
            FailBreakInReadForTest => "fail_break_in_read_for_test",
            // Workflow #463 U1, fix round 3: a test makes a scheduled run's read of its runtime
            // budget's end fail.
            FailPolicyRunBudgetEndForTest => "fail_policy_run_budget_end_for_test",
            FailScheduledHostClaimForTest => "fail_scheduled_host_claim_for_test",
            FailStartAfterClaimForTest => "fail_start_after_claim_for_test",
            FailStartAfterStartEventForTest => "fail_start_after_start_event_for_test",
            InjectInstanceWorkerPanicForTest => "inject_instance_worker_panic_for_test",
            // A test makes a seed of a run count as handed out already.
            InjectTestActionSeedReuse => "inject_test_action_seed_reuse",
            // RUN-SCOPE (0.12.149): a test sends a run's requests on its run object, or makes a
            // step or a `Finalizing` of a run meet its run's state out of order.
            InjectTestRunBreach => "inject_test_run_breach",
            InjectTestContainedTaskOcrFailurePersistence => "inject_test_contained_task_ocr_failure_persistence",
            InjectTestContainedTaskStabilityEventAppendFailure => "inject_test_contained_task_stability_event_append_failure",
            InjectTestContainedTaskStabilityPersistenceFailure => "inject_test_contained_task_stability_persistence_failure",
            InjectTestFenceFailure => "inject_test_fence_failure",
            InjectTestPolicyOutcomeProjectionFailure => "inject_test_policy_outcome_projection_failure",
            InjectTestPolicyOutcomeProjectionPosition => "inject_test_policy_outcome_projection_position",
            InjectTestSchedulingTerminalAppendFailure => "inject_test_scheduling_terminal_append_failure",
            InjectTestTaskGeometryFrameExtentFault => "inject_test_task_geometry_frame_extent_fault",
            InstallContainedTaskCheckpointTestHook => "install_contained_task_checkpoint_test_hook",
            InstallPolicyOutcomeTransitionTestHook => "install_policy_outcome_transition_test_hook",
            InstallPpocrSealTestHook => "install_ppocr_seal_test_hook",
            InstallQueueOperationTestHook => "install_queue_operation_test_hook",
            InstallScheduledPolicyCheckpointTestHook => "install_scheduled_policy_checkpoint_test_hook",
            // Workflow #429 R-0b: a test reads every activity an instance has registered.
            InstanceActivitiesForTest => "instance_activities_for_test",
            InstanceAdmissionForTest => "instance_admission_for_test",
            InstanceClaimsForTest => "instance_claims_for_test",
            // Workflow #437 MAPP-1c: a test turns the slice's branch off.
            Mapp1cOffForTest => "mapp1c_off_for_test",
            // Workflow #437 MAPP-1d: a test turns the slice's branches off, holds the resident
            // monitor loop and runs a due probe itself, and lifts an instance pause.
            Mapp1dOffForTest => "mapp1d_off_for_test",
            HoldMonitorLoopForTest => "hold_monitor_loop_for_test",
            RunDueMonitorProbeForTest => "run_due_monitor_probe_for_test",
            LiftInstancePauseForTest => "lift_instance_pause_for_test",
            // Workflows #456 and #458: a test turns the two slices off, and makes the record of a
            // refused close fail.
            CloseIsolatesOffForTest => "close_isolates_off_for_test",
            FailRefusedCloseRecordForTest => "fail_refused_close_record_for_test",
            // Workflow #461: a test ends a client's connection as its thread does once its stream
            // is gone.
            EndConnectionForTest => "end_connection_for_test",
            // Workflow #475: a test runs a hook before the next close of an instance's resources
            // asks its write authority.
            RunBeforeNextResourceCloseForTest => "run_before_next_resource_close_for_test",
            // Workflow #475: a test reads whether the owner is retained as unconfirmed.
            OwnerRetainedUnconfirmedForTest => "owner_retained_unconfirmed_for_test",
            // Workflow #475 fix round 1: a test reads how many hand-overs to a ladder withheld the
            // key for an owed close.
            LadderHandOffsWithheldForTest => "ladder_hand_offs_withheld_for_test",
            // #411 A51: a test latches a condition in the Runtime's fatal state.
            MarkRuntimeFatalForTest => "mark_runtime_fatal_for_test",
            ObserveTestPerformanceControl => "observe_test_performance_control",
            // #503 PERF-GATE: a test runs the controller's step of one performance tick.
            PerformanceTickForTest => "performance_tick_for_test",
            // #503 PERF-GATE-T: a test appends a pipeline record through the host, reads the
            // monitor's read for the controller and takes a performance tick itself.
            AppendPipelineEventForTest => "append_pipeline_event_for_test",
            PerformanceControlObservationForTest => "performance_control_observation_for_test",
            SamplePerformanceForTest => "sample_performance_for_test",
            PersistContainedTaskStabilityComparison => "persist_contained_task_stability_comparison",
            // #385 P-k: a test pins the pacing factor an instance's runs are handed.
            PinPacingFactorForTest => "pin_pacing_factor_for_test",
            // Since 0.12.181: a test scripts the backend's span of the next committed inputs.
            ScriptTouchResponsesForTest => "script_touch_responses_for_test",
            PolicyOutcomeKeySnapshotForTest => "policy_outcome_key_snapshot_for_test",
            ProcessTestRequest => "process_test_request",
            QueryTestPersistedEvents => "query_test_persisted_events",
            // Workflow #437 MAPP-1c: a test reads the queue-order lock of an instance's device.
            QueueOrderLockForTest => "queue_order_lock_for_test",
            ReadContainedTaskCheckpointTestControl => "read_contained_task_checkpoint_test_control",
            // Workflow #522 BOOK-B3: a test makes the next read of the rules of a run's readings
            // fail.
            RefuseBookRulesForTest => "refuse_book_rules_for_test",
            // Workflow #522 BOOK-B4a-3: a test makes the next write of a resource book refused.
            RefuseBookWriteForTest => "refuse_book_write_for_test",
            ReadFailureDetailForTest => "read_failure_detail_for_test",
            // #71 FLK-07: the test client takes a handle to the Runtime's fatal state.
            ReadFatalStateForTest => "read_fatal_state_for_test",
            ReadInstanceClaimsForTest => "read_instance_claims_for_test",
            // Workflow #513 B1-0: the instance state summary two starts of one root compare.
            ReadInstanceStateSummaryForTest => "read_instance_state_summary_for_test",
            ReadOwnStart => "read_own_start",
            ReadPolicyOutcomeTransitionTestHook => "read_policy_outcome_transition_test_hook",
            ReadQueueOperationTestHook => "read_queue_operation_test_hook",
            ReadReleasedOwner => "read_released_owner",
            ReadRetainedOwner => "read_retained_owner",
            ReadSchedulingPausesForTest => "read_scheduling_pauses_for_test",
            ReadStuckRecoveryForTest => "read_stuck_recovery_for_test",
            ReadTestLeaseExpiryCheckpoint => "read_test_lease_expiry_checkpoint",
            ReadTestLeaseExpiryConnection => "read_test_lease_expiry_connection",
            ReadTestLeaseExpiryPosition => "read_test_lease_expiry_position",
            ReadTestLeaseExpiryTerminal => "read_test_lease_expiry_terminal",
            ReadTestLeaseExpiryToken => "read_test_lease_expiry_token",
            ReadTestPerformanceContext => "read_test_performance_context",
            ReadTestReceipt => "read_test_receipt",
            // Workflow #429 R-4: a test records a later Runtime's `host.config_overrides`.
            RecordConfigOverridesForTest => "record_config_overrides_for_test",
            RecordContainedTaskCheckpointTestIdentity => "record_contained_task_checkpoint_test_identity",
            RecordFailureDetailForTest => "record_failure_detail_for_test",
            RecordTestLeaseExpiryCheckpoint => "record_test_lease_expiry_checkpoint",
            ReleaseHostClaimForTest => "release_host_claim_for_test",
            ReleasePolicyDispatchLeaseForTest => "release_policy_dispatch_lease_for_test",
            RenewHostClaimForTest => "renew_host_claim_for_test",
            ReplaceInstanceEndpointForTest => "replace_instance_endpoint_for_test",
            ReplaceProcedureManifestForTest => "replace_procedure_manifest_for_test",
            ReplaceTestCapacitySampler => "replace_test_capacity_sampler",
            ReplaceTestInstanceEndpoint => "replace_test_instance_endpoint",
            RequestHostClaimForTest => "request_host_claim_for_test",
            RunPackageOnHeldClaimForTest => "run_package_on_held_claim_for_test",
            SampleTestCapacity => "sample_test_capacity",
            ScanTestLeaseExpiry => "scan_test_lease_expiry",
            ScheduleStartupPackageForTest => "schedule_startup_package_for_test",
            SerializeTestLeaseExpiryScan => "serialize_test_lease_expiry_scan",
            SetPolicyConditionForTest => "set_policy_condition_for_test",
            SetTestPolicyInputs => "set_test_policy_inputs",
            StagePolicyCatalogForCasTest => "stage_policy_catalog_for_cas_test",
            StoreTestReport => "store_test_report",
            TakePolicyConditionForTest => "take_policy_condition_for_test",
            ValidatePolicyAdmissionRequestForTest => "validate_policy_admission_request_for_test",
            // #402 HS-2: a test's player hold, fence and read of the multi-Nemu gate.
            HoldPlayerForTest => "hold_player_for_test",
            // Workflow #501 S4: a test lends an instance's device to an external runner.
            LendInstanceForTest => "lend_instance_for_test",
            FenceInstanceForTest => "fence_instance_for_test",
            KeepsDeviceSessionForTest => "keeps_device_session_for_test",
            FailNextConfigPersistForTest => "fail_next_config_persist_for_test",
            // Workflow #398 RD-2: a test hands the device-link watch's events and timers in.
            DeviceLinkEventForTest => "device_link_event_for_test",
            DeviceLinkTickForTest => "device_link_tick_for_test",
            FenceRecheckTickForTest => "fence_recheck_tick_for_test",
            // Workflow #489 AVAIL-1: a test runs one tick of the unavailable instances' probes
            // and opens an instance's recovery cool-down.
            UnavailableProbeTickForTest => "unavailable_probe_tick_for_test",
            OpenRecoveryCooldownForTest => "open_recovery_cooldown_for_test",
            HoldEmulatorStoppedForTest => "hold_emulator_stopped_for_test",
            // Fix round 1: a test reads an instance as the unavailable instances hold it.
            UnavailableForTest => "unavailable_for_test",
            // Workflow #490 ENTRY-A: a test settles the next run as one that failed at its entry,
            // reads an instance's entry block and runs one tick of the blocks' held recoveries.
            SettleAtEntryForTest => "settle_at_entry_for_test",
            EntryBlockForTest => "entry_block_for_test",
            EntryBlockTickForTest => "entry_block_tick_for_test",
            // Workflow #490 ENTRY-A: a test settles the next run as one whose main package started
            // after its entry check, ends a recovery of an instance and (fix round 4) reads a
            // pair's failures at the entry and its wait.
            SettlePastEntryForTest => "settle_past_entry_for_test",
            RecoverInstanceForTest => "recover_instance_for_test",
            EntryPairForTest => "entry_pair_for_test",
            // Workflow #490 ENTRY-A fix round 3: a test lets a scheduled run in on an instance, as
            // its settlement tells the entry blocks.
            LetRunInForTest => "let_run_in_for_test",
            // #503 PACE: a test reads and seeds a pair whose scheduled runs keep failing.
            FailurePairForTest => "failure_pair_for_test",
            // Workflow #398 RD-5b: a test runs one sample of the handsets' device state at once.
            DeviceStateSampleForTest => "device_state_sample_for_test",
            // ISO-START-1 (#419): a test writes and reads the Runtime's fact store.
            ReadRuntimeFactForTest => "read_runtime_fact_for_test",
            RecordRuntimeFactForTest => "record_runtime_fact_for_test",
            // Workflow #437 MAPP-2a: a test drives the switch's parts and counts its entries.
            StopMemberApplicationForTest => "stop_member_application_for_test",
            RunBorrowedStartupForTest => "run_borrowed_startup_for_test",
            SwitchEntriesForTest => "switch_entries_for_test",
            KeyRemainingForTest => "key_remaining_for_test",
            FailNextMemberCloseForTest => "fail_next_member_close_for_test",
            // Workflow #437 MAPP-2b: a test turns the slice's branch off and reads a cooldown and
            // a dispatch's switch time.
            SwitchOffForTest => "switch_off_for_test",
            SwitchCooldownForTest => "switch_cooldown_for_test",
            PolicySwitchTimeForTest => "policy_switch_time_for_test",
            // Workflow #437 MAPP-2d: a test refuses the next renewal after a switch, or fails a
            // run right after its switch.
            RefuseNextSwitchRenewalForTest => "refuse_next_switch_renewal_for_test",
            FailNextRunAfterSwitchForTest => "fail_next_run_after_switch_for_test",
            // Workflow #437 MAPP-2d fix round 1: a test makes the release of a policy run's failed
            // settlement take the granted token.
            ReleaseFailedPolicyRunWithGrantedTokenForTest => "release_failed_policy_run_with_granted_token_for_test",
            // Workflow #457: a test turns off the release of a direct run's lease on a return
            // from its terminal step, as before the fix.
            DirectRunTerminalReleaseOffForTest => "direct_run_terminal_release_off_for_test",
            // Workflow #437 ORD-1c: a test reads the member in front of a device and a pair's queue
            // wait.
            QueueOrderForTest => "queue_order_for_test",
        }
    }
}

// ---- Workflow #386 SR-0 (scheduling rules): registered ahead of their slices; begin ----
actingcommand_contract::outcome_codes! {
    /// Codes the scheduling rules (Workflow #386) register in the documentation slice SR-0,
    /// ahead of the slices that emit them (named on each entry). Contracts:
    /// `contracts/policy-suspension.md`, `contracts/scheduling-blackout.md`,
    /// `contracts/cost-commit.md`, `contracts/instance-fact-store.md`.
    pub(crate) enum SchedulingRuleHostCode {
        /// Info. A rerun of a condition-terminated policy run is owed: the pair is treated as
        /// triggered and promoted (keys `task_id`, `instance_id`, `failure_code`, `count`;
        /// SR-2b).
        PolicyRerunOwed => "policy_rerun_owed": info / none,
        /// Info. An owed rerun waits because the instance's pacing stage is above the resume
        /// stage or has not settled (keys `instance_id`, `pacing_stage`, and
        /// `next_eligible_unix_ms` when known; SR-2b).
        PolicyRerunWaiting => "policy_rerun_waiting": info / none,
        /// Warning. An owed rerun was not served before its bookkeeping window ended (keys
        /// `task_id`, `instance_id`, `failure_code`, `window_end_unix_ms`; SR-2b).
        PolicyRerunExpired => "policy_rerun_expired": warning / none,
        /// Warning. A pair ended by a condition more often in one occurrence than the limit
        /// allows; the last one settles as an ordinary failure (keys `task_id`, `instance_id`,
        /// `count`, `limit_count`; SR-2b).
        PolicyRerunExhausted => "policy_rerun_exhausted": warning / none,
        /// Error. A task package was suspended because admission refused it with a suspend
        /// code (keys `package_id`, `actual_digest` (its content hash), `failure_code`,
        /// `runtime_commit`; SR-3).
        PackAdmissionSuspended => "pack_admission_suspended": error / declaration_error,
        /// Info. A task package suspension was lifted: its content hash or the Runtime build
        /// changed (keys `package_id`, `actual_digest`, `runtime_commit`; SR-3).
        PackAdmissionLifted => "pack_admission_lifted": info / none,
        /// Info. A candidate is deferred inside a blackout until its end (keys `instance_id`,
        /// `blackout_id`, `blackout_source`, `next_eligible_unix_ms`; SR-4a2), and admission
        /// refuses an intent that crossed into it.
        BlackoutActive => "blackout_active": info / none,
        /// Info. A candidate is deferred because its horizon plus the quiet margin reaches the
        /// next blackout start (keys `instance_id`, `blackout_id`, `blackout_source`,
        /// `blackout_start_unix_ms`, `required_ms`; SR-4a2), and admission refuses it the same.
        BlackoutApproaching => "blackout_approaching": info / none,
        /// Info. A Runtime-started policy run would not end, by its expected duration, before
        /// the end of the activity window it would be admitted in; it waits for the next window
        /// (keys `instance_id`, `window_end_unix_ms`, `required_ms`, `next_eligible_unix_ms`;
        /// SCH-M D-6, slice SR-4a2), and admission refuses it the same.
        PolicyDayBoundaryApproaching => "policy_day_boundary_approaching": info / none,
        /// Error. A run still active when a blackout started was stopped at its next
        /// checkpoint (keys `blackout_id`, `blackout_start_unix_ms`; SR-4b).
        BlackoutRunStopped => "blackout_run_stopped": error / planned_stop,
        /// Error. A `session.feature.*` record breaks the feature-lock fact rules; the request
        /// is refused (keys `fact_key`; SR-5a).
        SessionFeatureFactInvalid => "session_feature_fact_invalid": error / none,
        /// Info. A candidate with an entry-cost step waits because the instance's pacing stage
        /// is above the entry-cost stage limit (keys `instance_id`, `pacing_stage`, and
        /// `next_eligible_unix_ms` when known; SR-10).
        PolicyCostCommitWaiting => "policy_cost_commit_waiting": info / none,
        /// Error. A `session.pack.schedule` record breaks the pack schedule rules; the request
        /// is refused (keys `fact_key`, `field`; SR-11).
        SessionPackScheduleInvalid => "session_pack_schedule_invalid": error / none,
    }
}
// ---- Workflow #386 SR-0 (scheduling rules): end ----

// ---- Workflow #387 D1b (shared configuration mechanism): begin ----
actingcommand_contract::outcome_codes! {
    /// The host's codes of the configuration in effect (Workflow #387 D1b, model v1.2 §5.6,
    /// §5.7). The refusals of a `ConfigureSettings` change are the configuration crate's
    /// (`actingcommand_runtime_config::ConfigCode`).
    pub(crate) enum ConfigHostCode {
        /// Error. At start the recorded `host.config_overrides` is not of the shape this build
        /// writes; the start fails, and every later start until the ledger is repaired. Workflow
        /// #513 B1-1a: also the Runtime's own instruction values that do not restore over the
        /// candidate of an `ApplyInstanceChange` (fatal, never the candidate's refusal).
        OverridesFactInvalid => "host_config_overrides_fact_invalid": error / none,
        /// Error. A `ConfigureSettings` change could not record `host.config_overrides`; nothing
        /// changed and the request is refused (`caused_by`: the ledger's refusal).
        OverridesPersistFailed => "host_config_overrides_persist_failed": error / none,
        /// Error. A configuration fact cannot be recorded after the previous one: its observation
        /// time would overflow.
        OverridesFactClockOverflow => "host_config_overrides_fact_clock_overflow": error / none,
        /// Error. A value the configuration in effect holds, or an identity a configuration
        /// record needs, is not of the type the reader expects (an internal invariant).
        ValueTypeInvalid => "host_config_value_type_invalid": error / none,
    }
}

actingcommand_contract::outcome_locations! {
    /// The host's operations of the configuration in effect (Workflow #387 D1b).
    pub(crate) enum ConfigHostLocation {
        ConfigureSettings => "configure_settings",
        RestoreConfigOverrides => "restore_config_overrides",
        PersistConfigOverrides => "persist_config_overrides",
        ReadRuntimeConfig => "read_runtime_config",
        RecordRuntimeConfig => "record_runtime_config",
    }
}
// ---- Workflow #387 D1b (shared configuration mechanism): end ----

// ---- Workflow #383 SH-1 (the v0.12.0 shape slice): begin ----
actingcommand_contract::outcome_codes! {
    /// Codes SH-1 registers with the shapes they belong to, ahead of the slices that emit them
    /// (named on each entry): the two performance endings of a policy run that
    /// `ContainedTaskCancellationReason::PerformanceYield` reads (register P7; Workflow #385 PERF
    /// §11, M387 §3.2).
    pub(crate) enum ShapeHostCode {
        /// Info. A policy run hit its wall-clock ceiling after pacing lengthened it, or was
        /// preempted while held; it ends and is owed a rerun (keys `instance_id`,
        /// `yield_cause`, `held_ms`, optional `timeout_ms`; P-k, P-h).
        PerfRunYielded => "perf_run_yielded": info / planned_stop,
        /// Info. A policy run was held longer than the hold limit; it ends, is owed a rerun, and
        /// the default ladder item starts once performance releases the instance (keys
        /// `instance_id`, `held_ms`, `timeout_ms`; P-h).
        PerfHoldExpired => "perf_hold_expired": info / planned_stop,
        // `input_action_unsupported` is retired in 0.12.200 (Workflow #378, the coordinator's
        // ruling of 12-28): it refused the single-touch path drag, reserved until #406 T-3
        // performed it (register §1.18, §1.137), and nothing has emitted it since.
    }
}
// ---- Workflow #383 SH-1: end ----

// ---- Workflow #385 P-m (the shadow measurement, PERF §11): begin ----
actingcommand_contract::outcome_codes! {
    /// The shadow measurement's codes (Workflow #385 P-m, PERF §11): a stage transition, which
    /// `perf.pacing_changed` carries, and the two warnings the status read carries. Since
    /// 0.12.179, the slow judgment of an emulator instance's touch and frame signals: its three
    /// records, the first two of which the status read carries while they hold.
    pub(crate) enum PacingCode {
        /// Info. A scope's pacing stage changed (keys `pacing_stage_from`, `pacing_stage_to`,
        /// `responsiveness_bp`, `factor_milli`, `pacing_cause`, `pacing_mode`; optional
        /// `instance_id`, `host_responsiveness_bp`, `emulator_responsiveness_bp`,
        /// `pacing_learning_capped`).
        StageChanged => "perf_stage_changed": info / none,
        /// Warning. A host probe could not run; its signal stays unknown (key `probe_kind`,
        /// caused by the operating system's failure).
        ProbeUnavailable => "perf_probe_unavailable": warning / none,
        /// Warning. A learned baseline is held at its clamp (keys `signal_kind`, `baseline_us`,
        /// `limit_us`; optional `instance_id`).
        BaselineClamped => "perf_baseline_clamped": warning / none,
        /// Warning. #407 PERF-READ: the status read shows no `memory.process`, never a zero in
        /// its place: the process's own memory sample failed (caused by the sampler's failure),
        /// or the parts read beside it claimed more than its private bytes (keys `actual_bytes`,
        /// the parts, and `limit_bytes`, the private bytes).
        MemoryUnavailable => "perf_memory_unavailable": warning / none,
        /// Warning. One signal (`signal_kind`: `touch_response` or `capture_acquire`) of an
        /// emulator instance stayed at or above its slow limit for `sustain_ms` (keys
        /// `instance_id`, `signal_kind`, `baseline_us`, `limit_us`, `observed_us`, `count`,
        /// `held_ms`).
        SignalSlow => "perf_signal_slow": warning / none,
        /// Warning. The judged signal was still slow `sustain_ms` after the instance's emulator
        /// was started again (the same keys).
        SignalSlowUnresolved => "perf_signal_slow_unresolved": warning / none,
        /// Info. The judged signal stayed below its slow limit for `recover_ms` (the same keys).
        SignalRecovered => "perf_signal_recovered": info / none,
    }
}

actingcommand_contract::outcome_vocabulary! {
    /// Why a pacing stage changed (vocabulary `pacing_cause`, PERF §11).
    pub enum PacingCause: "pacing_cause" {
        /// The tracked responsiveness moved the stage.
        Responsiveness => "responsiveness",
        /// A pressure's stage-one floor began or ended.
        Pressure => "pressure",
        /// The tracked responsiveness recovered.
        Recovery => "recovery",
        /// Without any evidence, the tracked value recovered toward the top.
        IdleRecovery => "idle_recovery",
        /// The clock jumped.
        ClockJump => "clock_jump",
    }
}

actingcommand_contract::outcome_vocabulary! {
    /// A host probe of the shadow measurement (vocabulary `probe_kind`, PERF §3.2).
    pub enum ProbeKind: "probe_kind" {
        /// Repeated short sleeps; their oversleep is the ready queue's delay.
        Timer => "timer",
        /// A posted message's delay until its thread handles it.
        Message => "message",
    }
}

actingcommand_contract::outcome_vocabulary! {
    /// A scored signal of the shadow measurement (vocabulary `signal_kind`, PERF §3.2).
    pub enum PacingSignal: "signal_kind" {
        /// One frame's acquisition from the capture backend.
        CaptureAcquire => "capture_acquire",
        /// One input's backend response.
        TouchResponse => "touch_response",
        /// The host timer probe.
        Timer => "timer",
        /// The host message probe.
        Message => "message",
    }
}
// ---- Workflow #385 P-m: end ----

// ---- Workflow #384 D2-S3: begin ----
actingcommand_contract::outcome_vocabulary! {
    /// Why a run's confirmed resource adjustment wrote nothing (the vocabulary
    /// `adjustment_reason`, D2 model §3.6, §7.3).
    pub enum AdjustmentReason: "adjustment_reason" {
        /// The key had no current record to adjust.
        BaseMissing => "base_missing",
        /// The key's current record had expired.
        BaseExpired => "base_expired",
        /// An observation of the key at or after the confirmation already holds the change.
        NewerObservation => "newer_observation",
        /// The change the screen shows could not be read; the key's record is dropped.
        AmountUnresolved => "amount_unresolved",
        /// No reading of the key followed the confirmation; the key's record is dropped.
        AfterReadMissing => "after_read_missing",
    }
}
// ---- Workflow #384 D2-S3: end ----

// ---- Workflow #398 RD-5b (a handset's device state): begin ----
actingcommand_contract::outcome_codes! {
    /// The host's codes of a handset's device state (Workflow #398 RD-5b, model-398 v1.1 §7,
    /// §10.1): the holds its sampling or its start gate finds, their lifting, the wake key, and
    /// the sampling itself. The screen-check codes (`device_wake_failed`,
    /// `device_keyguard_dismiss_failed`, `device_locked`, and since Workflow #515 NO-WAKE
    /// `device_asleep`) and `device_state_unreadable` are the device layer's
    /// (`actingcommand_device::DeviceStateCode`, RD-5a).
    pub(crate) enum DeviceStateHostCode {
        /// Warning. The handset's thermal status reached `device_state.thermal_hold_at`: it is
        /// unavailable (`device_state:thermal`) until the status falls below
        /// `device_state.thermal_resume_below`; at a run's start the run does not start (keys
        /// `thermal_status`, `device_label`).
        ThermalHold => "device_thermal_hold": warning / planned_stop,
        /// Warning. The handset is on no power source and its battery is below
        /// `device_state.battery_min_percent`: it is unavailable (`device_state:battery_low`)
        /// until it is plugged in or charged; at a run's start the run does not start (keys
        /// `battery_percent`, `device_label`).
        BatteryLow => "device_battery_low": warning / planned_stop,
        /// Warning. At a run's start another application was in the handset's foreground
        /// (`device_state.in_use_gate`): the run does not start, and the handset is unavailable
        /// (`device_state:in_use`) until a sample after `device_state.in_use_backoff_ms` finds
        /// the instance's application, the home screen or nothing there (keys `device_label`).
        InUse => "device_in_use": warning / planned_stop,
        /// Info. The start gate, or the check before an input, lit the handset's screen with the
        /// wake key (keys `device_label`).
        ScreenWoken => "device_screen_woken": info / none,
        /// Info. A hold of the handset lifted; with no hold left it is available again as its
        /// self-check and its link allow (keys `device_hold`, `device_label`).
        HoldLifted => "device_hold_lifted": info / none,
        /// Error. The device-state sampling of the handsets could not start; the Runtime does not
        /// run without it.
        SamplingFailed => "device_state_sampling_failed": error / none,
    }
}

actingcommand_contract::outcome_vocabulary! {
    /// What holds a handset (vocabulary `device_hold`, model-398 §7.3-§7.5, §10.1), in the order
    /// its availability names the first of them (`device_state:<hold>`).
    pub enum DeviceHold: "device_hold" {
        /// A keyguard waits for a person (`device_locked`).
        Locked => "locked",
        /// The thermal status reached the hold level (`device_thermal_hold`).
        Thermal => "thermal",
        /// On no power source, below the battery level (`device_battery_low`).
        BatteryLow => "battery_low",
        /// Another application was in the foreground at a run's start (`device_in_use`).
        InUse => "in_use",
        /// Workflow #515 NO-WAKE: the screen was not awake under `device_state.screen_asleep`
        /// `wait` (`device_asleep`).
        Asleep => "asleep",
    }
}

actingcommand_contract::outcome_locations! {
    /// The host's operations of a handset's device state (Workflow #398 RD-5b).
    pub(crate) enum DeviceStateLocation {
        Gate => "device_state_gate",
        Sample => "device_state_sample",
        Keepalive => "device_state_keepalive",
        Read => "device_state_read",
        Apply => "device_state_apply",
        Step => "device_state_step",
    }
}
// ---- Workflow #398 RD-5b: end ----

// ---- Workflow #411 B15 R0 (declared remedies): registered ahead of their slices; begin ----
actingcommand_contract::outcome_codes! {
    /// The host's codes of declared remedies (Workflow #411 B15), registered in the
    /// documentation slice R0 ahead of the slices that emit them (named on each entry).
    /// Contracts: `contracts/remedies.md`, `contracts/instance-fact-store.md`. The evaluator's
    /// remedy reasons and stop codes are the policy crate's (`PolicyCode`).
    pub(crate) enum RemedyHostCode {
        /// Info. A remedy request or retry was not admitted because its round was resolved,
        /// stopped or expired, or its layer already served, after the evaluation that chose it;
        /// refused as `policy.dispatch_rejected` (keys `task_id`, `instance_id`, `decision_id`;
        /// R4).
        PolicyRemedyRoundClosed => "policy_remedy_round_closed": info / none,
        /// Warning. A check-config note: a remedy a bound package declares cannot be used as
        /// configured, or a configuration row names a need, capability, parameter or option the
        /// packages do not declare (key `remedy_problem`; optional `task_id`, `outcome_key`,
        /// `need`, `capability`, `instance_id`, `package_id`: a blocked mapping names all of the
        /// first three, a configuration row with an unknown need `need` only, a parameter row
        /// none of them; R7).
        PolicyRemedyDeclarationUnusable => "policy_remedy_declaration_unusable": warning / none,
        /// Error. A write of `session.remedy.choices` breaks its rules; the request is refused
        /// and nothing is appended (keys `fact_key`, `field`; optional `instance_id`; R6).
        SessionRemedyChoicesInvalid => "session_remedy_choices_invalid": error / none,
        /// Error. A publication names a key under `session.dispatch.`, reserved for a run's
        /// read-only parameters; the request is refused and nothing is appended (keys
        /// `fact_key`; R5, shared with Workflow #411 B8).
        SessionDispatchKeyReserved => "session_dispatch_key_reserved": error / none,
    }
}
// ---- Workflow #411 B15 R0: end ----

// ---- emu-watch (Alice's ruling 35; review item 5): begin ----
actingcommand_contract::outcome_codes! {
    /// The host's own codes of the emulator watch (emu-watch): it polls the emulator status of
    /// every discovery-bound instance and starts a configured one it finds stopped, within a
    /// bound. Each is a `device_state_observed` record under the instance and the same report
    /// line, which actingd writes as a daemon line. #420 S4: everything else the watch says is an
    /// existing code (`emulator_state_read_failed`, `emulator_autostart_queued`,
    /// `emulator_autostart_skipped` for a skip under a pause (WATCH-P),
    /// `runtime_monitor_spawn_failed`).
    pub(crate) enum EmulatorWatchCode {
        /// Info. A poll read the instance's emulator in another running state than the Runtime
        /// held: `emulator_state` takes the reading (keys `alias`, `process_started`,
        /// `android_started`, `adb_port_present`).
        StateChanged => "emulator_watch_state_changed": info / none,
        /// Warning. A poll found the configured instance's emulator stopped, but the watch already
        /// started it `emulator_control.restart_attempts` times within
        /// `emulator_control.restart_window_ms`: no start until the oldest leaves the window
        /// (`retry_after_ms`) or a person's emulator control of the instance. Once per streak
        /// (keys `alias`, `attempts`, `limit_count`, `retry_after_ms`). EMU-BIND (0.12.28):
        /// `watch_kind` `restart` for that bound, `recognize` for the recognitions of a running
        /// emulator whose endpoint is pending or bound to another port, counted apart.
        RestartExhausted => "emulator_watch_restart_exhausted": warning / none,
    }
}

actingcommand_contract::outcome_locations! {
    /// The host's operation of the emulator watch (emu-watch).
    pub(crate) enum EmulatorWatchLocation {
        /// The watch: its start (`RuntimeHost::start_emulator_watch`), its polls of the emulator
        /// status and the restarts they request, and its end with the host.
        Watch => "emulator_watch",
    }
}
// ---- emu-watch: end ----

// ---- IDLE-1 (Alice's ruling 41 of 10-24 and her ruling of 10-25): begin ----
actingcommand_contract::outcome_codes! {
    /// The host's codes of the idle action (IDLE-1; #420 S4: one domain code with values, and
    /// the one warning a code of one category cannot carry). Everything else the action and its
    /// wake say is an existing code: the stop's and the close's own command and failure records,
    /// `emulator_autostart_queued` and the startup package's `startup_package_scheduled`,
    /// `invalid_application_identity`, `application_foreground_unknown`.
    pub(crate) enum IdleCode {
        /// Info. An idle instance's action ran (`operation` `run_idle_action`: the game's
        /// application was stopped, or the instance's sessions were closed and its emulator
        /// stopped), or its wake was queued (`operation` `queue_idle_wake`). Keys `alias`,
        /// `idle_action` (`close_app` or `stop_emulator`), `next_occurrence_unix_ms` (the next
        /// due time the scheduler gave, when it gave one), `at_unix_ms` (the planned wake, when
        /// there is one) and, for `close_app`, `application_id`. A `device_state_observed` record
        /// under the instance and the same report line. IDLE-2: under `auto` `idle_action` is the
        /// tier taken, never `auto`; `return_home` (with `run_idle_action`) is a rest at home,
        /// which owes no wake. #503 IDLE-AWAKE (since 0.12.113): with `operation`
        /// `check_idle_instances` and `idle_wake_cause` `emulator_running`, an instance asleep
        /// after `stop_emulator` was found with its emulator, known stopped in that sleep, running
        /// again and is awake, its wake (`at_unix_ms`, when one was planned) dropped and nothing
        /// queued.
        Taken => "instance_idle_action": info / none,
        /// Warning (Fail Loud). The instance's idle action in effect cannot work, because the
        /// instance cannot be brought back after it: `member` names what its `instances[]` entry
        /// lacks, `startup_package` (both actions) or `start_emulator` (`stop_emulator`). The
        /// action never runs on it; reported once per action in effect, at the first idle check
        /// that finds it (`operation` `check_idle_instances`). Keys `alias`, `idle_action`,
        /// `member`. A `device_state_observed` record under the instance and the same report
        /// line. IDLE-2: `idle_action` `return_home`, `member` `maintenance` (`operation`
        /// `run_idle_action`): the game declares no return-home package for the instance's
        /// server, so no rest runs; once per start and instance.
        Unsupported => "instance_idle_action_unsupported": warning / none,
        /// Warning (#486 ASLEEP-1, since 0.12.77; register §1.497, ruling 6). An idle wake started
        /// the instance's emulator (after `stop_emulator`), and no scheduled run has been
        /// admitted on the instance since: the idle check that would have stopped the emulator
        /// again does not (under `auto` it takes `close_app` at most). Once per such wake, the
        /// first time (`operation` `check_idle_instances`). Keys `alias`, `idle_action`
        /// (`stop_emulator`, the stop not taken), `idle_wake_cause` (why the wake came), `task_id`
        /// (the task it named, with `task_due`), `at_unix_ms` (when it was queued). A
        /// `device_state_observed` record under the instance and the same report line. #486
        /// ASLEEP-3 (since 0.12.79; register §1.512): `next_eligible_unix_ms`, when the wake's hold
        /// ends and the check takes the action again. Relief (since 0.12.195): the same code with
        /// `relief_cause` (`operation` `sample_performance`) says that such a wake kept memory
        /// relief from the emulator it started, once per wake and apart from the check's own:
        /// relief would have chosen the instance for that cause, and may from
        /// `next_eligible_unix_ms` on, the wake's hold counted from the wake itself.
        StopWithheld => "instance_idle_stop_withheld": warning / none,
        /// Warning (EMU-HANG H2, since 0.12.139; the coordinator's rulings of 12-06). The
        /// instance's idle `stop_emulator` failed (relief's among them), so the idle check holds
        /// its idle actions back, and relief's stop of it, until the hold's end: the larger of
        /// twice the `stop_emulator` wake lead in effect and 10 minutes, doubled for each idle stop
        /// of the instance that failed in a row before it, at most two hours, from that failure.
        /// Once per failure, the first time the check held an action back for it (`operation`
        /// `check_idle_instances`). Keys `alias`, `idle_action` (the action held back), `attempts`
        /// (the idle stops that failed in a row), `next_eligible_unix_ms` (the hold's end). A
        /// `device_state_observed` record under the instance and the same report line.
        HeldAfterFailedStop => "instance_idle_held_after_failed_stop": warning / none,
        /// Warning (Workflow #526 rest withheld, since 0.12.181; the coordinator's ruling of 12-20).
        /// The instance's idle action in effect rests it (`return_home`, or `auto` that can only
        /// rest), it has been free for `idle.return_home_min_gap_ms` since its idle stretch began,
        /// and the idle check has not decided a rest: `idle_hold` says what held it. Once per idle
        /// stretch, and once more each time that word changes; a rest decided, or work on the
        /// instance, ends the stretch. A device group of several records it once, under one member
        /// (`operation` `check_idle_instances`). Keys `alias`, `idle_action`, `idle_hold`,
        /// `at_unix_ms` (when the stretch began), `idle_hold_alias` (the member of a device of
        /// several it names), `task_id` (the task due, with `task_due`), `next_occurrence_unix_ms`
        /// (the plan's next work) and, since 0.12.188, `gate_code` (the code the task or the reading
        /// due waits with, with `task_due` and `reading_due`). A `device_state_observed` record under
        /// the instance and the same report line. Workflow #526 rest here (since 0.12.193): with
        /// `operation` `run_idle_action`, of the member its device is told to rest on
        /// (`idle.rest_device_here`), or of the one a failed move had stopped: the switch to it was
        /// taken up and the device left as it was, nothing stopped or started, for what `idle_hold`
        /// names (`outside_in_front`, `other_in_front`, `front_unknown`, `handset_unready`).
        /// `handset_unready` once until the device is used again, however often the move is tried.
        RestWithheld => "instance_idle_rest_withheld": warning / none,
        /// Warning (Workflow #526 standby, since 0.12.192). The instance's standby package
        /// (`package_id`) did not leave it on its screen: its run did not complete, or it was not
        /// run because it may not be a standby package any more (`standby_problem`, with `page_id`,
        /// `pool_id` and `blocking_package_id` where the rule has them). It is set aside until the
        /// hold's end (`next_eligible_unix_ms`: 10 minutes from this failure, doubled for each
        /// failure in a row before it, at most two hours; `attempts`, the failures in a row), and
        /// the instance rests at home meanwhile. Once per failure (`operation` `run_idle_action`,
        /// or `check_idle_instances` for a rest whose claim could not be queued), never for a run a
        /// person's pause stopped. Keys `alias`, `package_id`, `standby_problem`, `attempts`, `next_eligible_unix_ms`. A
        /// `device_state_observed` record under the instance and the same report line.
        StandbySetAside => "instance_idle_standby_set_aside": warning / none,
        /// Warning (Workflow #526 rest here, since 0.12.193). The idle check could not move a device
        /// of several to the member it is told to rest on (`alias`, `idle.rest_device_here`): the
        /// switch failed, which its own `application_switch_failed` before this record says, or its
        /// claim could not be queued. The move is set aside until the hold's end
        /// (`next_eligible_unix_ms`: 10 minutes from this failure, doubled for each failure in a row
        /// before it, at most two hours; `attempts`, the failures in a row); a dispatch switches the
        /// device as before. `remaining_count`, how many more may fail before the device's next work:
        /// at 0, the third since its last, the move is given up until then and no
        /// `next_eligible_unix_ms` is named. Once per failure (`operation` `run_idle_action`, or
        /// `check_idle_instances` for a claim that could not be queued). A `device_state_observed`
        /// record under the instance and the same report line.
        RestHereSetAside => "instance_idle_rest_here_set_aside": warning / none,
        /// Warning (Workflow #526 rest here, since 0.12.193). A move of a device of several failed once
        /// it had stopped the member in front (`alias`), and the one start of that member after it did
        /// not put it back: `alias` is not in front (another application may be), so nothing of it
        /// keeps a handset's screen on. With `idle_hold` (`idle_hold_alias`, the member it names) the
        /// start was not tried: a pause (one that stopped the move itself among them), a person's wait,
        /// a fence, a screen dark or locked, another member that work put in front, or a device acted
        /// on meanwhile that tells nothing in front; without it the start failed, or its claim could
        /// not be queued, as the failure recorded beside it says. Once per move (`operation`
        /// `run_idle_action`). A `device_state_observed` record under the instance and the same report
        /// line.
        RestHereNotBack => "instance_idle_rest_here_not_back": warning / none,
        /// Info (Workflow #526 rest here, since 0.12.193). The idle check's switch of a device of
        /// several, to the member it is told to rest on or back to the one a failed move had stopped
        /// (`alias`), found another application in front (`application_id`) right before it started
        /// `alias`: neither the home screen nor `alias`'s own. `alias` was started over it, and it was
        /// neither stopped nor pressed. No failure: how the switch then ended has its own record
        /// (`operation` `run_idle_action`). A `device_state_observed` record under the instance and
        /// the same report line.
        RestHereTakenMeanwhile => "instance_idle_rest_here_taken_meanwhile": info / none,
    }
}

actingcommand_contract::outcome_locations! {
    /// The host's operations of the idle action (IDLE-1).
    pub(crate) enum IdleLocation {
        /// The idle check of every instance, at every policy cycle and every lease sweep
        /// (`HostShared::check_idle_instances`).
        Check => "check_idle_instances",
        /// One instance's idle action on its emulator-control claim
        /// (`HostShared::run_idle_action`).
        Action => "run_idle_action",
        /// One instance's wake: the configured emulator start and the startup package queued
        /// (`HostShared::queue_idle_wake`).
        Wake => "queue_idle_wake",
        /// IDLE-1P (#405): the start's restore of the closed instances and their wakes from
        /// `host.idle_state` (`HostShared::restore_idle_state`).
        Restore => "restore_idle_state",
    }
}
// ---- IDLE-1: end ----

// ---- SCH-M ED-2 (frozen model v1.0 §3.4; Alice 10-22 「近5次该任务包的平均时间加5分钟」): begin ----
actingcommand_contract::outcome_codes! {
    /// The host's codes of the run-duration samples (SCH-M ED-2; #420 S4: the two codes the
    /// model names, one of them a domain code with values). Everything else is an existing
    /// code: the store's own refusals, `policy_facts_stale`.
    pub(crate) enum RunDurationCode {
        /// Error. A client published `health.run_duration`, which only the Runtime writes; the
        /// publication is refused before the fact write gate and nothing is appended. Keys
        /// `fact_key`.
        KeyReserved => "run_duration_key_reserved": error / none,
        /// Warning (Fail Loud). A row of an instance's `health.run_duration` record was dropped,
        /// or a sample was not recorded: a new package's row beyond the 256-row bound dropped the
        /// row with the oldest `at` (`package_id` that row's); the write dropped a stored row it
        /// could not read (`package_id` when it could be read); or the store refused the
        /// record's publication (`package_id` the run's, the refusal as the `caused_by` link).
        /// That package's next expected duration is its declared one until it has runs again.
        /// Keys `instance_id` (the instance alias), `package_id`.
        RowDropped => "run_duration_row_dropped": warning / none,
    }
}

actingcommand_contract::outcome_locations! {
    /// The host's operations of the run-duration samples (SCH-M ED-2).
    pub(crate) enum RunDurationLocation {
        /// One successful scheduled run's sample written to its instance's `health.run_duration`
        /// record at its settlement (`HostShared::add_run_duration_sample`).
        RecordSample => "record_run_duration_sample",
        /// The expected durations E projected from the instances' records into an evaluation's
        /// task states (`HostShared::project_expected_runtimes`).
        Project => "project_expected_runtime",
    }
}
// ---- SCH-M ED-2: end ----

// ---- Workflow #522 BOOK-B1 (the coordinator's rulings of 12-20; the resource book): begin ----
actingcommand_contract::outcome_codes! {
    /// The host's codes of an instance's resource book `session.book` (Workflow #522 BOOK-B1; the
    /// coordinator's rulings of 12-20, ruling 14: each new code one cause). Everything else is an
    /// existing code: the store's own refusals.
    pub(crate) enum ResourceBookCode {
        /// Error. A publication other than the Runtime's own write of the book named
        /// `session.book`: a client's `PublishFact` / `PublishFacts` (a package's, the Lab's, any
        /// request's) or another publication path of the Runtime. Refused before the fact write
        /// gate; nothing is appended. Keys `fact_key`.
        KeyReserved => "resource_book_key_reserved": error / none,
        /// Warning (Fail Loud). The Runtime's write of an instance's book met a stored
        /// `session.book` record the version 1 format cannot read whole: no row of it is taken,
        /// the write replaces it whole and the host goes on. Keys `alias`,
        /// `resource_book_problem`, and `member`, `fact_key`, `schema_version` where the problem
        /// names them; never an amount.
        RecordUnreadable => "resource_book_record_unreadable": warning / none,
        /// Warning (Fail Loud; Workflow #522 BOOK-B2; the coordinator's rulings of 12-20, rulings 5
        /// and 8). An instance's book could not take what a run's end, a stop outside a run or the
        /// start should have written: its path failed (`caused_by` the failure: the store's
        /// refusal short of fatal, a lock, the clock, a confirmation of the run that could not be
        /// counted), or a row past the format's bound of keys (`resource_book_problem`
        /// `keys_exceeded`, `fact_key`). What could be written is; the run's terminal and the host
        /// go on. Keys `alias`, `operation`.
        Unwritten => "resource_book_unwritten": warning / none,
        /// Warning (Workflow #522 BOOK-B2; ruling 4). Booking a run's changes of a key would have
        /// taken its booked value out of range at one of its steps (below 0, or past the largest
        /// integer): nothing of the run is booked and the key's row ends (`underflow`, the word for
        /// either side). Keys `alias`, `fact_key`, `booked_runs`; never an amount.
        Underflow => "resource_book_underflow": warning / none,
        /// Warning (Workflow #522 BOOK-B3; the coordinator's rulings of 12-20 on B3, rulings 20 to
        /// 24). A real reading a run published of a key whose row was in force on the record it
        /// replaced lay outside what the book expected: the row ends (`drift`) resting on the
        /// reading, so no row opens on it; the next real reading opens one as before. Under the
        /// run's links. Keys `alias`, `fact_key`, `booked_runs`, `base_observed_at_unix_ms`,
        /// `book_as_of_unix_ms`, `first_run_id`, `last_run_id` and `drift_by` (how far outside:
        /// positive above, negative below); never the reading or the expectation, and the daemon's
        /// log line names no number.
        Drift => "resource_book_drift": warning / none,
        /// Info (Workflow #515, since 0.12.205). A real reading a run published of a key whose row was
        /// in force on the record it replaced was what the book expected, or lay within the range it
        /// expected: told whether the instance's switch is on or off, since a reading compared with
        /// nothing tells nothing either way. One `device_state_observed` record for each such key under
        /// the links of the run whose reading it was, never a `runtime.failed`. Keys `alias`,
        /// `fact_key`, `match_exact` (false of a reading that only lay within a range, which does not
        /// say that the booked amount is right), `operation`, and `first_run_id`, absent while no run
        /// booked on the row; no amount, no count and no instant.
        Matched => "resource_book_matched": info / none,
    }
}

actingcommand_contract::outcome_locations! {
    /// The host's operations of the resource book (Workflow #522 BOOK-B1).
    pub(crate) enum ResourceBookLocation {
        /// One instance's book read, changed and published whole in one hold of the fact write
        /// gate (`HostShared::write_resource_book`).
        Write => "write_resource_book",
        /// Workflow #522 BOOK-B2: a run's end booked on its instance's book, in the hold of the
        /// gate its terminal is committed in (`HostShared::book_run_under_gate`).
        BookRun => "write_run_resource_book",
        /// Workflow #522 BOOK-B2: an instance's book stopped outside a run: at the start, by a
        /// takeover or by an input no run sent (`HostShared::stop_resource_book`); BOOK-B4b-4a: or by a
        /// run that ended without its terminal.
        Stop => "stop_resource_book",
    }
}
// ---- Workflow #522 BOOK-B1: end ----

// ---- STORE-FG-2 (design-store-fg §2.2, §3; Alice's ruling of 2026-10-29 10:1x): begin ----
actingcommand_contract::outcome_codes! {
    /// The host's code of the store foreground allowance (STORE-FG-2; design §3: the slice's one
    /// new code).
    pub(crate) enum StoreForegroundCode {
        /// Error. A store update package's run names a store application that
        /// `store_foreground.allowed_application_ids` does not list: the run is refused before any
        /// capture or input (`operation` `admit_store_foreground`; until 0.12.185 a store tap was
        /// refused too). Keys `alias`, `application_id` (the declared store).
        NotAllowed => "application_store_not_allowed": error / declaration_error,
    }
}

actingcommand_contract::outcome_locations! {
    /// The host's operations of the store foreground allowance (STORE-FG-2).
    pub(crate) enum StoreForegroundLocation {
        /// The allowlist check of a store update package's own run, before any capture or input
        /// (`HostShared::admit_store_foreground`).
        Admit => "admit_store_foreground",
    }
}
// ---- STORE-FG-2: end ----

// 0.12.185 (the coordinator's rulings of 12-25 on the foreground gate): the two codes of Workflow
// #515 NAMED-TAP, `application_named_tap_not_android_handset` and
// `application_named_tap_not_allowed`, are retired with the named tap.

// ---- ACT-1, ACT-2 (Workflow #407, register §1.250): begin ----
actingcommand_contract::outcome_codes! {
    /// The host's code of the `execution.action_gap` keys. No existing code fits: nothing else
    /// says a step's gap was drawn or an operation went back to its `post_delay_ms`. One domain
    /// code with values (#420 S4); written to the run's diagnostics only, no ledger shape.
    pub(crate) enum ActionGapCode {
        /// Info. Written to a run's diagnostics as a row of the phase `action_gap`. With
        /// `action_gap_ms`: the gap a step drew under `execution.action_gap.kind` `random`. With
        /// `package_id` and `pack_operation_id`: that operation failed while the settled path was
        /// handed, so the run's later steps keep their `post_delay_ms` and the operation stays on
        /// it for `execution.action_gap.fallback_hold_ms`.
        Recorded => "contained_task_action_gap_recorded": info / none,
    }
}
// ---- ACT-1, ACT-2: end ----

// ---- LOAD-3 (Workflow #407, register §1.260): begin ----
actingcommand_contract::outcome_codes! {
    /// The host's code of a wait's loading pages under `execution.loading.mode` `shadow` or `on`.
    /// No existing code fits: nothing else says a wait saw a loading page come or go. One domain
    /// code with values (#420 S4); written to the run's diagnostics only, no ledger shape.
    pub(crate) enum LoadingCode {
        /// Info. Written to a run's diagnostics as a row of the phase `loading` on the frame it
        /// names: `loading_event` `entered` (the first transition frame of a stretch), `left` (the
        /// first frame after it, with `loading_exit_gap_ms`) or `limit_reached` (a transition
        /// frame after the allowance was spent), with `loading_page_id`, `loading_ms`,
        /// `loading_limit_ms`, and `pack_operation_id` and `page_id` where there are.
        Recorded => "contained_task_loading_recorded": info / none,
    }
}
// ---- LOAD-3: end ----

// ---- UPD-1 (design-upd1 §2, §3, §4; Alice's rulings 95 and 96 of 2026-10-29 17:1x): begin ----
actingcommand_contract::outcome_codes! {
    /// The host's codes of the "client out of date" path (UPD-1, register §1.215): the named end
    /// of a run, the reserved instance fact and the scheduling gate it holds. No existing code
    /// fits: `contained_task_interrupt_escalated` is a pack-logic failure that accumulates and
    /// opens the ladder, and the gate needs its own reason in the execution table.
    pub(crate) enum ApplicationUpdateCode {
        /// Warning. A shared interrupt page whose `interrupts.json` entry declares `result`
        /// `application_update_required` ended the run (`then: end_run`) after its handler: the
        /// game says its client must be updated, the run ends with no further input, and the
        /// instance fact `health.application.update_required` is true. A scheduled run ends by
        /// a condition (the default `scheduling.rerun.condition_codes`); no ladder by default.
        /// Keys `page_id`. Workflow #469 D4a (since 0.12.62): of the ladder class
        /// `planned_stop`, since the package declares the page and the run stops on purpose.
        RunEnded => "contained_task_application_update_required": warning / planned_stop,
        /// Info. The candidate's instance waits for its game's client update
        /// (`health.application.update_required` true): every task of the instance except a
        /// `store_update` package's is deferred, position 4a, with no wake of its own. Keys
        /// `instance_id` (the instance alias), `fact_key`.
        Pending => "application_update_pending": info / none,
        /// Error. A client published `health.application.update_required`, which only the
        /// Runtime writes; the publication is refused before the fact write gate and nothing is
        /// appended. Keys `fact_key`.
        KeyReserved => "application_update_key_reserved": error / none,
    }
}
// ---- UPD-1: end ----

// ---- #479 PERSON (beside UPD-1; contracts/package-reference.md, `interrupts.json` `result`): begin
actingcommand_contract::outcome_codes! {
    /// The host's codes of a page only a person can deal with (#479 PERSON): the named end of a
    /// run, the reserved instance fact and the scheduling hold it gives. No existing code fits:
    /// `contained_task_interrupt_escalated` is a pack-logic failure that accumulates and opens the
    /// ladder, UPD-1's codes name the client update and its store update package, and the hold
    /// needs its own reason in the execution table.
    pub(crate) enum PersonRequiredCode {
        /// Warning. A shared interrupt page whose `interrupts.json` entry declares `result`
        /// `person_required` ended the run (`then: end_run`), after its handler where it names one
        /// or at once where it names none: only a person can deal with the page; the run ends with
        /// no further input, and the instance fact `health.application.person_required` names the
        /// page. A scheduled run ends by a condition (the default
        /// `scheduling.rerun.condition_codes`); no ladder by default, and a ladder rung's run that
        /// ends with it stops the ladder. Keys `page_id`. Of the ladder class `planned_stop`, as
        /// UPD-1's run end: the data declares the page and the run stops on purpose.
        RunEnded => "contained_task_person_required": warning / planned_stop,
        /// Info. The candidate's instance waits for a person (`health.application.person_required`
        /// names a page): every task of the instance is deferred, with no wake of its own, until a
        /// person's resume of the instance with `person_dealt_with` (fix round 1) lets it go. Keys
        /// `instance_id` (the instance alias), `fact_key`, `page_id` (the page met) and
        /// `observed_at_unix_ms` (since when).
        Pending => "person_required_pending": info / none,
        /// Error. A client published `health.application.person_required`, which only the Runtime
        /// writes; the publication is refused before the fact write gate and nothing is appended.
        /// Keys `fact_key`.
        KeyReserved => "person_required_key_reserved": error / none,
        /// Error (#479 PERSON fix round 1). A resume that says a person dealt with the page
        /// (`ResumeScheduling.person_dealt_with`) names no instance that waits for a person: the
        /// instance it names has no page in its `health.application.person_required`, or it names
        /// none (the global scope). Denied before anything is lifted. Keys `instance_id` (the
        /// alias named, absent for the global scope).
        NotWaiting => "person_required_not_waiting": error / none,
    }
}
// ---- #479 PERSON: end ----

// ---- MAINT-HOLD (beside UPD-1 and #479 PERSON; contracts/package-reference.md, `interrupts.json`
// `result`): begin
actingcommand_contract::outcome_codes! {
    /// The host's codes of a game closed for maintenance (MAINT-HOLD): the named end of a run, the
    /// reserved instance fact and the deferral it gives. No existing code fits: UPD-1's codes name
    /// the client update and its store update package, #479 PERSON's a wait only a person ends,
    /// and this deferral ends by itself at a time of its own.
    pub(crate) enum MaintenanceCode {
        /// Warning. A shared interrupt page whose `interrupts.json` entry declares `result`
        /// `maintenance` ended the run (`then: end_run`), after its handler where it names one or at
        /// once where it names none: the game is closed for maintenance. The instance fact
        /// `health.application.maintenance` is one higher and the application of an instance that
        /// declares a startup package is stopped before the run's terminal (one that declares none
        /// keeps it). A scheduled run ends by a condition (the default
        /// `scheduling.rerun.condition_codes`) that no `max_per_occurrence` counts; no ladder by
        /// default, and a ladder rung's run that ends with it stops the ladder. Keys `page_id`. Of
        /// the ladder class `planned_stop`: the data declares the page and the run stops on
        /// purpose.
        RunEnded => "contained_task_maintenance": warning / planned_stop,
        /// Info. The candidate's instance met a maintenance page lately
        /// (`health.application.maintenance` above 0): every task of the instance waits until the
        /// fact's observation plus the `scheduling.unavailable_probe` interval for its count, the
        /// candidate's wake. Keys `instance_id` (the instance alias), `fact_key`, `count`,
        /// `observed_at_unix_ms` and `next_eligible_unix_ms`.
        Pending => "maintenance_pending": info / none,
        /// Error. A client published `health.application.maintenance`, which only the Runtime
        /// writes; the publication is refused before the fact write gate and nothing is appended.
        /// Keys `fact_key`.
        KeyReserved => "maintenance_key_reserved": error / none,
    }
}
// ---- MAINT-HOLD: end ----

// ---- #428 SCHED-C1d (register §1.299 SC1-11): begin ----
actingcommand_contract::outcome_codes! {
    /// The host's code of the capped episodes kept across a start (SCHED-C1d): the one warning a
    /// dropped or refused `host.capped_episodes` is. No existing code fits:
    /// `invalid_runtime_state_fact` is a request error of another kind of record, and a refused
    /// record's own code is kept as the warning's `caused_by` link.
    pub(crate) enum CappedStateCode {
        /// Warning (since 0.12.53). The start dropped what it read of `host.capped_episodes`
        /// (`operation` `load_capped_episodes`): a value that does not read back as this build's
        /// shape or breaks its rules, one another start recorded after it (the anchor rule), or one
        /// episode whose instance is not registered or whose pool the active catalog does not give
        /// a declared valuation (`instance_id`, `pool_id`); the start goes on and that pool begins
        /// without an episode. Or the fact store refused a record of it (`operation`
        /// `store_capped_episodes`, the refusal as the `caused_by` link); the Runtime goes on with
        /// the episodes in memory. Keys `fact_key` (`host.capped_episodes`).
        Failed => "capped_state_failed": warning / none,
    }
}

actingcommand_contract::outcome_locations! {
    /// The host's operations of the capped episodes kept across a start (SCHED-C1d).
    pub(crate) enum CappedStateLocation {
        /// The start's read of `host.capped_episodes` (`HostShared::restore_capped_episodes`).
        Load => "load_capped_episodes",
        /// A record of `host.capped_episodes` (`HostShared::keep_capped_episodes`).
        Store => "store_capped_episodes",
    }
}
// ---- #428 SCHED-C1d: end ----

// ---- #428 S168-LB1a (register §1.309 LB1-5, §1.311): begin ----
actingcommand_contract::outcome_codes! {
    /// The host's code of a record list the scheduler's projection leaves out for its rows
    /// (S168-LB1a; `contracts/instance-fact-store.md`, "Left out of the projection"). No existing
    /// code fits: `policy_evaluation_input_invalid` refuses the whole input, which the projection
    /// now avoids, and `policy_instance_fact_missing` names a policy instance key.
    pub(crate) enum PolicyFactRowsCode {
        /// Warning (since 0.12.55). The scheduler's fact projection left out an inline record list
        /// of more rows than the evaluation reads (256) for every instance its scope applies to: a
        /// predicate that reads it is Unknown there and the key raises no fact refresh demand.
        /// Recorded once for each such record after a start, never on a decision. Keys `fact_key`,
        /// `count` (the record's rows).
        Exceeded => "policy_fact_rows_exceeded": warning / none,
    }
}

// ---- Workflow #463 V2 (register §1.382; contracts/package-variables.md, "The run"): begin ----
actingcommand_contract::outcome_codes! {
    /// The host's code of a value set on an application that a dispatch does not hand its run
    /// (Workflow #463 V2). No existing code fits: `policy_fact_rows_exceeded` names a projection's
    /// record list, and no remedy code speaks of a package's variable.
    pub(crate) enum GoalValueCode {
        /// Warning (since 0.12.61). A new dispatch of the task (`task_id`) on the application
        /// (`instance_id`) reads the default of its package's (`package_id`) variable
        /// (`variable_name`, declared as `declaration_sha256`) instead of the value set there, for
        /// the reason `variable_problem` names. Written once per (application, name, declaration,
        /// and since fix round 1 the stored value) after a start; the run goes on.
        NotApplied => "goal_value_not_applied": warning / none,
        /// Error (Workflow #463 V3, since 0.12.61). An `EditGoal` was refused under the fact write
        /// gate, after the version comparison, against the record it would change: the name it
        /// names (`goal_name`, when it has an entry name's form) or its value is none the
        /// application's goal page takes, for the reason `goal_problem` names (with
        /// `json_pointer`, `range_min`, `range_max`, `pool_id` or `variable_problem` where they
        /// apply). Denied; nothing is appended.
        Invalid => "goal_value_invalid": error / none,
        /// Warning (since 0.12.61; fix round 2). A new dispatch of the task (`task_id`) on the
        /// application (`instance_id`) runs a package (`package_id`) whose declaration the
        /// scheduler workbench could not read, so its variables are not known: the dispatch hands
        /// its run no value and the run reads the package's defaults. Written once per
        /// (application, package, state of the package's files) after a start; the run goes on.
        PackageUnreadable => "goal_value_package_unreadable": warning / none,
        /// Info (Workflow #500 SV-2, since 0.12.81). The candidate of the task (`task_id`) on the
        /// application (`instance_id`) is held back: the task's rule of `schedule.json` carries a
        /// value for the variable (`variable_name`) other than the value set on the application,
        /// which decides which rules may run. A decision's reason, at position 5a of the order of
        /// the deferrals, with no wake of its own: clearing or changing the set value, a change of
        /// facts, ends it. Nothing fails and no budget is taken.
        ExcludesRule => "goal_value_excludes_rule": info / none,
        /// Warning (Workflow #500 SV-2 fix round 1, since 0.12.81). The candidate of the task
        /// (`task_id`) on the application (`instance_id`) is held back: the declaration in force
        /// of its package (`package_id`) does not take the value the task's rule carries for the
        /// variable (`variable_name`), for the reason `variable_problem` names (absent only when
        /// the goal store would not keep the value's text, which no compiled task carries): the
        /// package was replaced since the generation in force was composed. A decision's reason
        /// at position 5a, with no wake of its own; nothing is dispatched, nothing fails.
        RuleRefused => "goal_value_rule_refused": warning / none,
        /// Warning (Workflow #455 TK-1, since 0.12.89). The candidate of the task (`task_id`) on
        /// the application (`instance_id`) is held back: the declaration in force of its package
        /// (`package_id`) declares a variable (`variable_name`) only a rule gives, and the task's
        /// rule carries no value for it: the package was changed since the generation in force
        /// was composed. A decision's reason at position 5a, first there, with no wake of its
        /// own; nothing is dispatched, nothing fails. Only the resource side can mend it.
        RuleMissing => "goal_value_rule_missing": warning / none,
    }
}

actingcommand_contract::outcome_codes! {
    /// The host's codes of the goal page read in pages (Workflow #455 RR4b-1, register §1.557;
    /// `contracts/runtime-interface.md`, "Goal request kinds"). No existing code fits:
    /// `goal_value_invalid` refuses an edit, and the cursor of event pages names a ledger snapshot
    /// a page of memory does not have. One code for each cause a reader tells apart: a part that
    /// names what the root does not have, each source of a cursor that moved, and (fix round 1) a
    /// cursor sent to a page that is not in memory.
    pub(crate) enum GoalPageCode {
        /// Error (since 0.12.104). A `GoalPageView` names, for its part, what the application's
        /// game root does not have, for the reason `goal_problem` names at `json_pointer`, the
        /// edit's words: no records entry of that name whose table is one of the root's accepted
        /// tables (`name_unknown` at `/part/entry`), no such key or class of the table
        /// (`not_an_option` at `/part/ladder/key` or `/part/ladder/class`), no such ladder
        /// (`out_of_range` at `/part/ladder/column` or `/part/ladder/sub`). Denied, nothing
        /// answered.
        Refused => "goal_page_view_refused": error / none,
        /// Error (since 0.12.104). The cursor of a `GoalPageView` of the part `records` was
        /// answered over other stored records: the instance's `session.goal_records` record was
        /// written after that page (`current_version` the goal page's version now). Denied,
        /// nothing answered: read the part again from its first page.
        RecordsMoved => "goal_page_view_records_moved": error / none,
        /// Error (since 0.12.104). The cursor of a `GoalPageView` was answered over another
        /// declaration: the root's accepted `goal-tables.json` or its `records` entries changed
        /// after that page (`current_version` the goal page's version now). Denied, nothing
        /// answered: read the part again from its first page.
        DeclarationMoved => "goal_page_view_declaration_moved": error / none,
        /// Error (since 0.12.104, fix round 1). The cursor of a `GoalPageView` reached a page that
        /// is not in the Runtime's memory, which holds nothing of its part (`goal_problem` its
        /// declaration's state: `not_checked_yet`, `root_failing` or `no_schedule`); the
        /// declaration did not move (`current_version` the goal page's version now). Denied,
        /// nothing answered: keep what was kept under the tables' sha256 and read the part again
        /// from its first page once a first page says the declaration is in memory.
        DeclarationAbsent => "goal_page_view_declaration_absent": error / none,
        /// Error (since 0.12.105, Workflow #455 RR4b-2). The cursor of a `GoalPageView` of the
        /// part `needs`, `items` or `lines` was cut from rows that were replaced since: the set
        /// the last evaluation kept of the instance's records has another identity, or none
        /// (`needs`, `items`), or the stored lines changed (`lines`) (`current_version` the goal
        /// page's version now). A later evaluation that keeps a set of the same identity is not
        /// this. Denied, nothing answered: read the part again from its first page.
        SetReplaced => "goal_page_view_set_replaced": error / none,
    }
}

actingcommand_contract::outcome_codes! {
    /// The host's code of a game root's `goals.json` that is not applied while the root runs
    /// (Workflow #463 V2 fix round 2). No existing code fits: `standard_pack_root_invalid` and
    /// `standard_pack_root_unreadable` say of every other root file that the root is not
    /// composed, and here the root runs and only its goal document is not applied. Workflow #455
    /// RR1 fix round 1: and its code of the root's `goal-tables.json` that is not applied, which
    /// has another consequence (one code, one file).
    pub(crate) enum StandardPackGoalsCode {
        /// Warning (since 0.12.61). The scheduler workbench does not apply the game root's
        /// (`game`) `goals.json` (`path`), for the reason `goals_failure` names: the contract
        /// crate's reader refused it (its first problem as the cause, a
        /// `standard_pack_root_invalid`) or it could not be read (the operating system's failure
        /// as the cause). The root runs; no entry of the file takes a name, and a file that
        /// cannot be read keeps every variable of the root from applying. Recorded once per
        /// sha256 of a refused file, and once until an unreadable file reads again. `goals.json`'s
        /// alone.
        NotApplied => "standard_pack_goals_not_applied": warning / none,
        /// Warning (Workflow #455 RR1 fix round 1, since 0.12.92). The scheduler workbench does
        /// not apply the game root's (`game`) `goal-tables.json` (`path`), for the reason
        /// `goals_failure` names, with the same causes as `goals.json`'s. The root runs and every
        /// entry of its `goals.json` applies as before but its `records` entries, which apply
        /// none. Recorded once per sha256 of a refused file, and once until an unreadable file
        /// reads again.
        TablesNotApplied => "standard_pack_goal_tables_not_applied": warning / none,
    }
}

actingcommand_contract::outcome_vocabulary! {
    /// Why a game root's `goals.json` is not applied (vocabulary `goals_failure`; Workflow #463 V2
    /// fix round 2, `standard_pack_goals_not_applied` carries it); Workflow #455 RR1 fix round 1:
    /// or its `goal-tables.json` (`standard_pack_goal_tables_not_applied` carries it).
    pub enum GoalsFailure: "goals_failure" {
        /// The contract crate's reader refused the file.
        Refused => "refused",
        /// The file could not be read: an I/O failure other than its absence.
        Unreadable => "unreadable",
    }
}
// ---- Workflow #463 V2: end ----
// ---- #428 S168-LB1a: end ----

// ---- Workflow #438 HELD-1 (register §1.322 HELD-R1 to HELD-R4; `contracts/scheduling/README.md`,
// "Held records"): begin ----
actingcommand_contract::outcome_codes! {
    /// The host's codes of the held records (HELD-1; #420 S4: one code for one state, the
    /// eligibility a value, and one for its end). No existing code fits: the clock-slot codes name
    /// one occurrence of a clock, a held record a run of evaluations of one pair.
    pub(crate) enum TaskHeldCode {
        /// Warning. A pair (task, instance alias) that should run has been held by one `why` code
        /// of the held set past the threshold in effect: one `goal_missed` planning signal
        /// `signal:task_held:held:<hex>` per hold (keys `task_id`, `alias`, `gate_code` the row's
        /// code, `held_state`, `held_since_unix_ms`, `held_for_ms`, `held_after_ms`; one
        /// `caused_by` link, the row's `why` outcome whole). Changes no decision.
        Held => "task_held": warning / none,
        /// Info. A reported hold ended: `signal:task_held:ended:<hex>`, the held record's `<hex>`
        /// (keys `task_id`, `alias`, `gate_code`, `held_since_unix_ms`, `held_end`, and
        /// `held_for_ms` except for `restarted`).
        Ended => "task_held_ended": info / none,
    }
}

actingcommand_contract::outcome_vocabulary! {
    /// How a held pair stood when it was reported (the vocabulary `held_state`): the row's
    /// eligibility.
    pub enum HeldState: "held_state" {
        /// Eligibility `true`: the pair is due and something holds it.
        Due => "due",
        /// Eligibility `unknown`: whether the pair is due cannot be decided.
        Undecidable => "undecidable",
    }
}

actingcommand_contract::outcome_vocabulary! {
    /// How a reported hold ended (the vocabulary `held_end`).
    pub enum HeldEnd: "held_end" {
        /// The evaluation selected the pair's decision.
        Selected => "selected",
        /// The pair's row carries another `why` code (or the same refresh wait of another key).
        WhyChanged => "why_changed",
        /// The instance has rows and none of the pair.
        RowGone => "row_gone",
        /// The evaluation decided nothing for the instance.
        InstanceGone => "instance_gone",
        /// The hold was reported by an earlier run of the Runtime; its start ended it.
        Restarted => "restarted",
    }
}
// ---- Workflow #438 HELD-1: end ----

// ---- Workflow #469 V0 (register §1.386; the design's places 3 and 4): begin ----
actingcommand_contract::outcome_vocabulary! {
    /// Who withdrew an application's availability, from the source of the active
    /// `session.instance.available` record that withdrew it (vocabulary `availability_source`,
    /// since 0.12.62): the value of `instance_unavailable`. The host slice sets it.
    pub enum AvailabilitySource: "availability_source" {
        /// The configured seed: the configuration marks the application unavailable.
        Configured => "configured",
        /// The backend self-check gate: a self-check not passed, not yet recorded or no longer
        /// valid, or a resource fence (they share the record's source); a gated instance the
        /// configuration marks unavailable reads `configured` (Workflow #469 H1 fix round 2).
        SelfCheck => "self_check",
        /// The handset's wired device link is not `device` (with `device_link_state`).
        DeviceLink => "device_link",
        /// The handset is held (with `device_hold`).
        DeviceState => "device_state",
        /// Workflow #479 F-2: the handset's device system has no backend in this build (an iOS
        /// handset before its capture slice), so it is never available to policy.
        DeviceSystem => "device_system",
        /// Since 0.12.200: the start's discovery answered and did not resolve the emulator the
        /// instance's entry names (with `failure_code`, the code the entry was refused with).
        EmulatorUnresolved => "emulator_unresolved",
        /// A publisher other than these six.
        OtherPublisher => "other_publisher",
        /// The instance's facts are missing or unreadable.
        FactsMissing => "facts_missing",
    }
}

actingcommand_contract::outcome_vocabulary! {
    /// Why a failure paused its task on the application, in the settlement's own order: a
    /// severe failure first, then a sensitive task, then the streak, then `on_failure`
    /// (vocabulary `pause_cause`, since 0.12.62): the value of `policy_task_paused`. The host
    /// slice sets it.
    pub enum PauseCause: "pause_cause" {
        /// A failure that pauses its task at the first occurrence.
        SevereFailure => "severe_failure",
        /// The package met a screen it never recorded.
        UnrecordedScreen => "unrecorded_screen",
        /// The run took longer than its runtime budget.
        RuntimeBudgetExceeded => "runtime_budget_exceeded",
        /// The run was cut short by the Runtime's own end twice in a row.
        InterruptedAgain => "interrupted_again",
        /// A task marked sensitive failed.
        SensitiveTask => "sensitive_task",
        /// The same failure repeated up to the task's threshold.
        RepeatedFailure => "repeated_failure",
        /// The task used up its retries and is set to pause on failure.
        RetriesExhausted => "retries_exhausted",
    }
}
// ---- Workflow #469 V0: end ----

// ---- Workflow #463 U1b fix round 3 (register §1.389): begin ----
actingcommand_contract::outcome_vocabulary! {
    /// What of a scheduled run's break-in could not be established before the run executed
    /// (vocabulary `break_in_problem`, since 0.12.63): the value of `policy_break_in_unread`, whose
    /// `caused_by` link is the failure behind it. The run is judged outside its break-in whichever
    /// word it is.
    pub enum BreakInProblem: "break_in_problem" {
        /// The package's content was not measured when the run was prepared: the containment
        /// could not measure the package, or a read the measurement needs (the Runtime clock,
        /// `scheduling.suspension.lift_check_min_interval_ms`, the lift checks' memory) failed.
        /// The run counts in no break-in.
        ContentUnmeasured => "content_unmeasured",
        /// The pair's break-in could not be judged before the run executed: the decision memory
        /// does not hold the run's dispatch, or the two keys or the Runtime clock could not be
        /// read. The run counts as any run of its content does.
        RecordUnread => "record_unread",
    }
}
// ---- Workflow #463 U1b fix round 3: end ----

// ---- #484 IDLE-W2 (register §1.488): begin ----
actingcommand_contract::outcome_vocabulary! {
    /// Why an idle instance's wake was queued (vocabulary `idle_wake_cause`, since 0.12.75): the
    /// value of `instance_idle_action` with `operation` `queue_idle_wake`, the first that holds in
    /// this order (`idle_action::IdlePlanner`'s wake). #503 IDLE-AWAKE (since 0.12.113): and why an
    /// instance asleep after `stop_emulator` is awake with no wake (`operation`
    /// `check_idle_instances`).
    pub enum IdleWakeCause: "idle_wake_cause" {
        /// The scheduler's latest plan shows a task of the instance due that can be dispatched now
        /// (its `task_id` beside the word).
        TaskDue => "task_due",
        /// The idle action in effect is no longer the one taken on the instance.
        ActionChanged => "action_changed",
        /// The start owed the wake: the instance was restored woken, or with no usable record of
        /// what the idle action left.
        OwedAtStart => "owed_at_start",
        /// The planned wake time (the next due task's time less the action's wake lead) was
        /// reached.
        PlannedTimeReached => "planned_time_reached",
        /// #503 IDLE-AWAKE (since 0.12.113): with `operation` `check_idle_instances`, no wake: the
        /// instance slept after `stop_emulator`, its wake not owed to the start, and its emulator,
        /// known stopped in that sleep, runs again as the Runtime's registry shows it (on, its
        /// endpoint bound), so the check turned it awake, queuing nothing.
        EmulatorRunning => "emulator_running",
    }
}
// ---- #484 IDLE-W2: end ----

// ---- Workflow #526 rest withheld (0.12.181, the coordinator's ruling of 12-20): begin ----
actingcommand_contract::outcome_vocabulary! {
    /// What held an instance whose idle action rests it from a rest it had been free long enough
    /// for (vocabulary `idle_hold`, since 0.12.181): the value of `instance_idle_rest_withheld`, one
    /// word for each way the idle planner (`idle_action::IdlePlanner`) decides no rest, in the
    /// order it reads them.
    pub enum IdleHold: "idle_hold" {
        /// A scheduling pause holds the instance: its own, the global one, or its resume's
        /// reconnect still waiting in its queue.
        Paused => "paused",
        /// A player holds the instance, or (a device group of several) a member of its device
        /// (`idle_hold_alias`).
        PlayerHeld => "player_held",
        /// A person's wait holds the instance or another member of its device.
        PersonWait => "person_wait",
        /// A resource fence holds the instance, or (a device group of several) a member of its
        /// device (`idle_hold_alias`).
        Fenced => "fenced",
        /// A blackout covers the instance.
        Blackout => "blackout",
        /// The instance's emulator does not run as the Runtime last read it (an emulator's
        /// instance; a handset has none).
        EmulatorOff => "emulator_off",
        /// A device group of several: what is in front of the device is not known. Since 0.12.189 a
        /// front the Runtime left down has nothing to rest and no word.
        FrontUnknown => "front_unknown",
        /// A device group of several: another member is in front of the device (`idle_hold_alias`),
        /// and its own idle action rests nothing.
        OtherInFront => "other_in_front",
        /// No evaluated plan yet: of the instance, or of a member of its device whose plan its
        /// rest reads (`idle_hold_alias`).
        NoPlan => "no_plan",
        /// The plan does not count the end of a run the policy dispatched on the instance (or the
        /// member `idle_hold_alias`).
        RunUncounted => "run_uncounted",
        /// The plan was evaluated before the last check that found the instance in use.
        PlanOutdated => "plan_outdated",
        /// A task is due (`task_id`; of the member `idle_hold_alias`): selected, or its trigger
        /// true with no later time of its own named (`gate_code`, why it was not dispatched). Since
        /// 0.12.189, while work of the device is selected, only once it has stayed so for the
        /// threshold.
        TaskDue => "task_due",
        /// A fact-refresh reading is due (`gate_code`, why it was not dispatched). Since 0.12.189,
        /// while work of the device is selected, as for a task.
        ReadingDue => "reading_due",
        /// The next task or reading (`next_occurrence_unix_ms`) is closer than
        /// `idle.return_home_min_gap_ms`.
        NextWorkClose => "next_work_close",
        /// A handset under `auto`: only `return_home` rests a handset.
        DeviceCannotRest => "device_cannot_rest",
        /// A handset that may not rest now (unbound, held, its self-check failed, fenced, or its
        /// screen not known awake) gave the stretch up, as its check or the rest's key found it.
        HandsetUnready => "handset_unready",
        /// The hold of a failed idle stop of the instance holds its idle actions back.
        FailedStopHold => "failed_stop_hold",
        /// A rest decided in the stretch was given up on its claim's key (a pause, a queued
        /// request, a later plan or the device's member in front changed there), and the next
        /// check decided it again.
        AbandonedOnKey => "abandoned_on_key",
        /// Workflow #526 rest here (since 0.12.193): the device to move to the member it is told to
        /// rest on shows an application of none of its members, or its home screen; whoever uses the
        /// device keeps it. Never the planner's word: the switch reads it on its key.
        OutsideInFront => "outside_in_front",
    }
}
// ---- Workflow #526 rest withheld: end ----

// ---- Workflow #490 ENTRY-A fix round 1 (register §1.494): begin ----
actingcommand_contract::outcome_vocabulary! {
    /// How an entry-blocked instance's own recovery ended without recovering (vocabulary
    /// `entry_recovery_end`, since 0.12.77): the value of `instance_entry_blocked_recovery_failed`.
    pub enum EntryRecoveryEnd: "entry_recovery_end" {
        /// The recovery ladder climbed its rungs and ended `exhausted`.
        Exhausted => "exhausted",
        /// Fix round 3 (ruling 4): the game's update dialog ended a rung's run, which ends the
        /// ladder `exhausted` at Warning; no climb again in the instance's stretch of blocks.
        UpdateDialog => "update_dialog",
        /// The worker that climbed the ladder panicked; the ladder ended there.
        WorkerPanicked => "worker_panicked",
        /// #503 ISO-A fix round 1 (since 0.12.102): the payload that climbed the ladder ended with
        /// an error its worker contained (the error's own record says which); the ladder ended
        /// there. Its effect on the block is `WorkerPanicked`'s.
        WorkerFailed => "worker_failed",
        /// #479 PERSON (since 0.12.116): a page only a person can deal with ended a rung's run
        /// (`contained_task_person_required`), which ends the ladder `exhausted` at Warning; as
        /// after `update_dialog`, no climb again in the instance's stretch of blocks.
        PersonRequired => "person_required",
    }
}
// ---- Workflow #490 ENTRY-A fix round 1: end ----

// ---- #498 FACT-CAP (register §1.496; contracts/instance-fact-store.md): begin ----
actingcommand_contract::outcome_codes! {
    /// The host's code of an instance whose own facts near their bound in the instance fact store
    /// (Workflow #498). No existing code fits: `fact_store_capacity_exceeded` is the refusal of a
    /// key the bound has no room for, and nothing was refused here.
    pub(crate) enum FactCapacityCode {
        /// Warning (since 0.12.76). An instance's own active facts reached 80% of its bound: one
        /// Warning `runtime.failed` under the instance's links (`instance_id` the alias, `count`
        /// its own active facts, `limit_count` its bound), once until the count falls back under
        /// the share, and once more after a start that finds it at or past it. Nothing is
        /// refused; the instance takes new keys up to its bound.
        ShareReached => "fact_store_capacity_share_reached": warning / none,
        /// Warning (Workflow #503 FACT-R, since 0.12.103). A scope at its bound took a
        /// publication's new keys in the room of its records that had been expired for more than
        /// seven days: one Warning `runtime.failed` under the system links (`instance_id` the
        /// alias, or `server` or `game`; `count` the records removed; `limit_count` the scope's
        /// bound), each removed record's `fact.invalidated` naming it as its trigger. The
        /// publication goes on.
        ExpiredFactsReclaimed => "fact_store_expired_facts_reclaimed": warning / none,
    }
}
// ---- #498 FACT-CAP: end ----

// ---- Workflow #503 SD-1 (register §1.525): begin ----
actingcommand_contract::outcome_vocabulary! {
    /// What refused a shutdown request of this Runtime's own target as busy (vocabulary
    /// `shutdown_obstacle`, since 0.12.83): the value of `runtime_shutdown_denied` with
    /// `runtime_code` `runtime_busy`, the first that holds in this order
    /// (`host::installation::shutdown_busy`). Each is refused at once and opens no settling window;
    /// lifecycle work in flight on other threads alone is `runtime_shutdown_settling` instead.
    pub enum ShutdownObstacle: "shutdown_obstacle" {
        /// The Runtime's start still prepares.
        StartPreparing => "start_preparing",
        /// A lease is held: a client's, a run's, a claim's.
        Lease => "lease",
        /// An entry waits in a queue that no scheduling pause holds.
        WaitingEntry => "waiting_entry",
        /// A client whose contained run ended cancelled has not reset its instance yet
        /// (`SafeReset`, an install cleanup pending).
        ClientReset => "client_reset",
        /// A policy run an instance worker holds, from its hand-off to its settlement.
        PolicyRun => "policy_run",
        /// Lifecycle work of the requesting thread itself, which cannot end while it waits.
        RequestingThreadWork => "requesting_thread_work",
        /// Fix round 1: lifecycle work in flight on other threads alone outlived a settling
        /// window: the window reached its bound from its first opening, or ended, and no policy
        /// cycle has begun since, so none opens.
        WorkOutlivedWindow => "work_outlived_window",
    }
}
// ---- Workflow #503 SD-1: end ----

// ---- #503 MEM-R (register §1.561): begin ----
actingcommand_contract::outcome_vocabulary! {
    /// Why relief chose the instance whose emulator it stopped (vocabulary `relief_cause`, since
    /// 0.12.105): the value of `emulator_stopped_commit_short`, in the order relief chooses.
    pub enum ReliefCause: "relief_cause" {
        /// A scheduled run's failure at its entry blocked the instance (`instance_entry_blocked`);
        /// the longest-blocked is chosen first.
        EntryBlocked => "entry_blocked",
        /// The instance ran nothing between its tasks; the one whose next wake is farthest (none
        /// counts as farthest) is chosen first.
        Idle => "idle",
        /// Relief's last resort (since 0.12.195, the owner's ruling of 12-27): the instance's idle
        /// action in effect (`none`, `return_home` or `close_app`) keeps its emulator on, and for a
        /// further confirm time no emulator an idle action may stop was free to stop. Of several, in
        /// the order of the two words above.
        AlwaysOn => "always_on",
    }
}
// ---- #503 MEM-R: end ----

// ---- #503 EMU-UNSTOP (0.12.128): begin ----
actingcommand_contract::outcome_vocabulary! {
    /// Why a restart whose old emulator still ran at its bound ended no process of the instance,
    /// or why it still failed after ending one (vocabulary `instance_process_problem`, since
    /// 0.12.128); also why the read before a Stop would end none.
    pub enum InstanceProcessProblem: "instance_process_problem" {
        /// The instance's processes were not read before its Stop was sent: the provider has no
        /// processes to read for it, or `emulator_control.end_unstoppable_instance` was false then.
        Unread => "unread",
        /// The processes could not be listed.
        ProcessesUnlisted => "processes_unlisted",
        /// The installation's root has no plain form in Unicode.
        RootUnknown => "root_unknown",
        /// The command line of a process of the emulator's image could not be read.
        CommandLineUnreadable => "command_line_unreadable",
        /// A process of the emulator's image names the instance under the root, but its creation
        /// time could not be read.
        CreatedUnreadable => "created_unreadable",
        /// No process of the emulator's image is the instance's own.
        NotFound => "not_found",
        /// More than one is.
        SeveralFound => "several_found",
        /// The system did not let the one process end.
        EndFailed => "end_failed",
        /// The one process was ended, and the emulator status still read it running at the bound.
        StillRunning => "still_running",
        /// EMU-HANG H6 (since 0.12.139; the coordinator's rulings of 12-06): an automatic Stop's
        /// end was due while the instance was held: a scheduling pause (its own or the global one,
        /// whatever its reason) held it, or an operator's request (a person's, an agent's, the
        /// Lab's) waited for it. Nothing was ended: the Runtime ends no process of an instance a
        /// person has taken over.
        InstanceHeld => "instance_held",
    }
}
// ---- #503 EMU-UNSTOP: end ----

// ---- Realtime S2 (`runtime-client` 33; `RealtimeControl`): begin ----
actingcommand_contract::outcome_codes! {
    /// The host's codes of `RealtimeControl`, a takeover's realtime state (Realtime S2; the
    /// coordinator's rulings of 12-20, item 9: one code for one cause). No existing code fits: the
    /// scheduling pause's codes judge a pause request, not whether a takeover's hold is still the
    /// one its holder names, and a game root's `realtime.json` is read by this request alone.
    pub(crate) enum RealtimeCode {
        /// Error (since 0.12.181). The application (`alias`) is not held by the hold the request
        /// names: its own pause is not of the request's reason (`hold_reason`) or has no deadline
        /// (`pause_reason` and `due_at_unix_ms` the pause found, when one holds it). Denied before
        /// anything is read or written, whatever the action.
        HoldMissing => "realtime_hold_missing": error / none,
        /// Error (since 0.12.181). The application's game root (`game`) declares no realtime
        /// battles for its server (`server`): no standard-pack root is set, the game has no root,
        /// the root holds no `realtime.json` (`path`), or the file has no entry of the server.
        /// Denied; nothing is written, and the takeover stays as it was.
        DeclarationAbsent => "realtime_declaration_absent": error / declaration_error,
        /// Error (since 0.12.181). The game root's `realtime.json` (`path`), or the package its
        /// entry of the application's server names (`package_id`), does not serve the declaration
        /// for the reason `realtime_problem` gives, at `json_pointer` (with `standard_pack_problem`
        /// where the contract crate's reader or check named it). Denied; nothing is written.
        DeclarationInvalid => "realtime_declaration_invalid": error / declaration_error,
        // Realtime S5 fix round (0.12.182; the coordinator's rulings of 12-20 on S5, item 11): a
        // `resume` or a `step` under a normal takeover is the contract's `SharedCode` now, which
        // actinglab's `realtime pause` answers too.
        /// Error (since 0.12.182; Realtime S3, `runtime-client` 35; the coordinator's rulings of
        /// 12-20, items 1 and 7, and on S3, items 2 to 4). A realtime judgement of the application
        /// (`alias`) about its set's click (`realtime_press`) found no evidence that the click
        /// could be pressed safely within its declared time: what the screen lacked is
        /// `realtime_evidence`, over `captures` frames and `waited_ms` (`realtime_set` where a
        /// set's page was seen, `realtime_limit` the bound that ended it). Nothing was pressed;
        /// the game may still be running. Failed, the answer on the receipt. Since 0.12.195 also of
        /// the agent's own input of a press (`realtime_press` `agent`, `input_refused`), refused
        /// before anything was sent, the refusal its `caused_by`.
        NotPressed => "realtime_not_pressed": error / none,
        /// Error (since 0.12.182; Realtime S3, `runtime-client` 35; the coordinator's rulings of
        /// 12-20, item 1, and on S3, items 1, 3 and 4). A realtime judgement of the application
        /// (`alias`) pressed its set's (`realtime_set`) click (`realtime_press`) `presses` times
        /// and did not see the page the click leads to within the set's `confirm_within_ms` (or the
        /// request's bound, `realtime_limit`), over `captures` frames and `waited_ms`, or a failure
        /// came after the press (its `caused_by`). The press was sent; the game's state is not
        /// known. Failed, the answer on the receipt. Since 0.12.195 also of the agent's own input of
        /// a press (`realtime_press` `agent`): sent with no pause judged after it (`presses` 1), or
        /// failed at its device (`presses` 0).
        Unconfirmed => "realtime_unconfirmed": error / none,
        /// Warning (since 0.12.196; `runtime-client` 44). A realtime takeover of the application
        /// (`alias`) was handed over and its holds replaced by the Runtime's own pause until
        /// `due_at_unix_ms`, but its battle was not seen running: the resume was not pressed or not
        /// confirmed (its `caused_by`, `realtime_not_pressed` or `realtime_unconfirmed`). The game may
        /// still be paused; the Runtime looks again and presses the resume of a paused battle in the
        /// rounds left. The cause of the completed request's success code, and since 0.12.205 a
        /// `device_state_observed` record under that request too. Since 0.12.197 also of a
        /// takeover handed over at its deadline, then the cause of the battle's application's
        /// `realtime_hand_over_at_deadline` and a line of the daemon's log; its `caused_by` is then also
        /// a failure before anything was seen (a capture's, a package that does not load).
        HandOverUnresumed => "realtime_hand_over_unresumed": warning / none,
        /// Warning (since 0.12.196; `runtime-client` 44). A realtime takeover of the application
        /// (`alias`) was handed over and its holds replaced by the Runtime's own pause, but the row of
        /// `host.realtime_holds` the looks at its battle go by could not be written (its `caused_by`):
        /// nothing looks at the battle, and the pause ends at `due_at_unix_ms`, not before. The cause
        /// of the completed request's success code, or beside `realtime_hand_over_unresumed` as its
        /// `secondary`; a line of the daemon's log too. Since 0.12.197 also at a takeover's deadline, as
        /// `realtime_hand_over_unresumed` is; and, in the daemon's log alone, where a new takeover that
        /// failed gave the battle its pause back and the row had to be written again.
        HandOverUnwatched => "realtime_hand_over_unwatched": warning / none,
        /// Warning (since 0.12.196; `runtime-client` 44). A realtime takeover of the application
        /// (`alias`) was handed over and its holds replaced by the Runtime's own pause until
        /// `due_at_unix_ms` at the latest, but the request's terminal record could not be written (its
        /// `caused_by`), so the ledger does not hold what the hand-over saw and pressed; nothing else
        /// changes. The cause of the completed request's success code, or beside an earlier warning of
        /// it as its `secondary`; a line of the daemon's log too.
        HandOverUnrecorded => "realtime_hand_over_unrecorded": warning / none,
        /// Info (since 0.12.196; `runtime-client` 44). The battle an application's pause
        /// (`pause_reason` `takeover.running_out`) waited for is over: two looks one after another
        /// showed a page outside the battle, so the pause is lifted before its deadline
        /// (`due_at_unix_ms`), in the stage `pause_stage`.
        BattleLeft => "realtime_battle_left": info / none,
        /// Info (since 0.12.197). An application's pause (`pause_reason` `takeover.running_out`) only
        /// stood beside the battle of another application of its device, and that one has no such pause
        /// any more: a person resumed or paused it. So this pause is lifted before its deadline
        /// (`due_at_unix_ms`), in the stage `pause_stage`.
        BattleLetGo => "realtime_battle_let_go": info / none,
        /// Info (since 0.12.197). The deadline (`due_at_unix_ms`) of a realtime takeover came before
        /// anybody handed it over, and its battle was not seen over: the application's hold
        /// (`pause_reason`) was replaced by the Runtime's own pause `takeover.running_out`, as a hand-over
        /// replaces it. Each application the takeover held writes one; the battle's own says how often
        /// its resume was pressed (`presses`), and the hand-over's warnings are its `caused_by`.
        HandOverAtDeadline => "realtime_hand_over_at_deadline": info / none,
    }
}
// ---- Realtime S2: end ----

// ---- The console's live view, S2 (`contracts/live-view.md`): begin ----
actingcommand_contract::outcome_codes! {
    /// The host's refusals of the four requests of the console's live view (S2, since 0.12.182;
    /// the coordinator's rulings of 12-20; one code for one cause, the cause's detail in a value),
    /// the two daemon lines of a view's memory and (S6, since 0.12.185) the four of a stream the
    /// Runtime manages for the views, with one cause of its own. Revision 48 adds the host's
    /// refusals of `LiveViewControl`. A request past a bound of the contract keeps
    /// `invalid_live_view_request` or `invalid_live_view_control`. An open of an unknown application
    /// keeps `instance_unknown` and an open while the Runtime stops `runtime_stopping`.
    pub(crate) enum LiveViewCode {
        /// Error (since 0.12.182). An `OpenLiveView` while `live_view.max_streams` views
        /// (`limit_count`) are open already, whatever their connection or device. Denied; no
        /// surface is made.
        StreamsExhausted => "live_view_streams_exhausted": error / none,
        /// Error (since 0.12.182). A `RenewLiveView` or a `CloseLiveView` of a view the Runtime
        /// does not hold open for the request's connection (another connection's is unknown to
        /// it), or a `LiveViewStatus` of one it does not know: never opened, ended (its end is told
        /// once more to its own connection only), or opened by a connection that closed or before
        /// a restart. Denied.
        Unknown => "live_view_unknown": error / none,
        /// Error (since 0.12.182). The view's surface or the writer that serves it could not be
        /// made; `live_view_surface_step` names the step (a system call of the surface, its size,
        /// its name, the writer's thread), `os_error` the system's code when a call refused.
        /// Denied; nothing of the view is kept.
        SurfaceFailed => "live_view_surface_failed": error / none,
        /// Error (since 0.12.182). An `OpenLiveView` of the original tier on a device (`alias`)
        /// none of whose sessions has taken a frame since the Runtime started, so its size is not
        /// known. Denied.
        FrameSizeUnknown => "live_view_frame_size_unknown": error / none,
        /// Error (since 0.12.182). An `OpenLiveView` of the original tier on a device (`alias`)
        /// whose latest frame (`frame_width`, `frame_height`) has a longer edge than
        /// `live_view.original_max_edge` (`limit_count`). Denied.
        FrameTooLarge => "live_view_frame_too_large": error / none,
        /// Error (since 0.12.182). An `OpenLiveView` of an application (`alias`) that gives a view
        /// no frame it can name: its session's frames are a simulation's, or the capture its
        /// session would open is none this build implements. Denied.
        Unsupported => "live_view_unsupported": error / none,
        /// The connection, window, binding or control id no longer identifies this takeover, or
        /// (since 0.12.206) the action is the other kind of control's.
        ControlInvalid => "live_view_control_invalid": error / none,
        /// The device group or this control already has an outstanding operation; since 0.12.206 also
        /// a press on the live video whose session another work closed under it.
        ControlBusy => "live_view_control_busy": error / none,
        /// The device group cannot be controlled now or the window cannot publish its frame. Of a
        /// control on the live video always that the window has not got the device or has it no more;
        /// of one on pictures also that a gesture is longer than the time the window or the hold has
        /// left, and that one alone leaves the control where it is.
        ControlUnavailable => "live_view_control_unavailable": error / none,
        /// The queue or lease deadline has passed, even if the view itself was renewed.
        ControlExpired => "live_view_control_expired": error / none,
        /// This window has exclusive control of the device group no more: the scheduler grants it no
        /// longer or, of a control on pictures alone, the Runtime ended it because just before the
        /// finger no more time was left of the window or the hold than the gesture takes.
        ControlLost => "live_view_control_lost": error / none,
        /// No current, unused capture of this input session matches the frame and geometry.
        ControlFrameStale => "live_view_control_frame_stale": error / none,
        /// Capture and input are not known to share a display or the gesture is not supported; since
        /// 0.12.206 also a control on the live video, or a press of it, whose touch does not read the
        /// screen it presses on.
        ControlUnsupported => "live_view_control_unsupported": error / none,
        /// A gesture names a point outside the refreshed picture or the video's frame it was made on,
        /// before inverse sampling.
        ControlPointOutside => "live_view_control_point_outside": error / none,
        /// Error (since 0.12.206; `runtime-client` 57). A press on a window's live video was for
        /// another screen than the device's is now (`live_view_geometry_part`). Denied; nothing was
        /// pressed and the control stays.
        ControlGeometryChanged => "live_view_control_geometry_changed": error / none,
        /// Error (since 0.12.206). A press on a window's live video came too late to be made
        /// (`live_view_late_cause`): on a frame too old to press on, `elapsed_ms` being by how much, or
        /// as a gesture of `elapsed_ms` too long for a screen that has changed since; the setting it
        /// passes is `limit_ms`. Denied; nothing was pressed and the control stays.
        ControlVideoLate => "live_view_control_video_late": error / none,
        /// Error (since 0.12.206). A press on a window's live video found no video to press on
        /// (`live_view_video_problem`). Denied; nothing was pressed and the control stays.
        ControlVideoUnusable => "live_view_control_video_unusable": error / none,
        /// Error (since 0.12.206). The application's touches land on another display than the main
        /// one, which the video shows. Denied: a takeover on the video is not granted, a press leaves
        /// the control where it is.
        ControlOtherDisplay => "live_view_control_other_display": error / none,
        /// Error (since 0.12.206). A gesture of `required_ms` on a window's live video is not shorter
        /// than the device's touch can make one, `limit_ms`. Denied before any intent, and neither the
        /// window nor the hold is renewed for it; the control stays.
        ControlGestureTooLong => "live_view_control_gesture_too_long": error / none,
        /// Error (since 0.12.206). A gesture of `required_ms` on a window's live video is not shorter
        /// than the window can be kept for it, `limit_ms`: a view's longest lease less
        /// `live_view.control.press_margin_ms`. Denied before any intent, and neither the window nor
        /// the hold is renewed for it; the control stays.
        ControlGestureOutlastsWindow => "live_view_control_gesture_outlasts_window": error / none,
        /// Error (since 0.12.206). A press on a window's live video took longer on its way to the
        /// finger than there was to spare. Of the window or the hold, which were made to last for its
        /// gesture of `required_ms` and `live_view.control.press_margin_ms` more, or of an emulator's
        /// command, which has to last for its lift too, no more than `remaining_ms` was left for it.
        /// The gesture is none too long, and made again it has all of that time anew. Denied before
        /// the intent or, its input recorded as not performed, behind it or just before the finger,
        /// where alone the command is looked at; nothing was pressed and the control stays.
        ControlTimeRanOut => "live_view_control_time_ran_out": error / none,
        /// Error (since 0.12.205; `runtime-client` 54). The window of an iPhone (`alias`) did not
        /// open, or its controller's refresh or gesture was not carried out and the control given
        /// back: the Runtime looked at the phone first and it was not as it has to be
        /// (`live_view_phone_state`). Why a look gave no answer is `ios_front_problem`, with
        /// `acib`'s own word (`acib_problem`) where it answered one; such a look takes no control
        /// back. Denied; nothing was sent to the phone's screen.
        PhoneUnready => "live_view_phone_unready": error / none,
        /// Info (since 0.12.182; the coordinator's rulings of 12-20 on S2, item 3). A view opened:
        /// the views open now (`count`) and the bytes their surfaces map (`mapped_bytes`). A daemon
        /// line only, numbers and nothing of a frame.
        SurfaceMapped => "live_view_surface_mapped": info / none,
        /// Info (since 0.12.182; the same item). A view ended and its surface was given up: the
        /// views open now (`count`) and the bytes their surfaces map (`mapped_bytes`). A daemon
        /// line only, numbers and nothing of a frame.
        SurfaceReleased => "live_view_surface_released": info / none,
        /// Info (since 0.12.185; the coordinator's rulings of 12-20 on S6, item 7). The Runtime
        /// opened a stream of the device of `alias` for the live views: how long the open took
        /// (`elapsed_ms`) and the video's size (`frame_width`, `frame_height`). A daemon line
        /// only, nothing of a frame.
        StreamOpened => "live_view_stream_opened": info / none,
        /// Info (since 0.12.185; the same item). The Runtime closed the stream it managed for the
        /// live views of the device of `alias`, which was still running: no view used it any more,
        /// its application was removed or the Runtime stops. `elapsed_ms` is how long it was open.
        /// A daemon line only.
        StreamClosed => "live_view_stream_closed": info / none,
        /// Warning (since 0.12.185; items 5 and 7). A stream for the live views of the device of
        /// `alias` did not open or stopped by itself: why (`failure_code`), at which step
        /// (`stage`, when known), and after how long the next is tried (`retry_after_ms`). The
        /// device's views go on, `paused` `capture_failed` until then. A daemon line only.
        StreamFailed => "live_view_stream_failed": warning / none,
        /// Error (since 0.12.185; the coordinator's rulings of 12-25 on the S6 review, S2). The
        /// system did not start the thread that opens and keeps a stream for the live views, its
        /// keeper. Only a `failure_code` of `live_view_stream_failed`.
        StreamKeeperSpawnFailed => "live_view_stream_keeper_spawn_failed": error / none,
        /// Warning (since 0.12.185; item 6). A stream for the live views of the device of `alias`
        /// was closed, or did not open, and `count` of its resources (its server's process on this
        /// host, its adb forward, an adb command of its open) are not confirmed closed. The
        /// application is not fenced; the process and the forward are tried again before the next
        /// open. A daemon line only.
        StreamUnconfirmed => "live_view_stream_unconfirmed": warning / none,
        /// Info (since 0.12.206). What a press on a window's live video was made on and where it was
        /// sent: the frame it named, the frame's place on the device's screen, each point of the
        /// gesture on both, how late the frame was and what became of its picture
        /// (`live_view_press_picture`). A `device_state_observed` record under the press's request and
        /// action, behind its intent.
        PressMapped => "live_view_press_mapped": info / none,
        /// Info (since 0.12.206). The picture after a press on a window's live video was not stored:
        /// why is `live_view_picture_absence`. The press stands as its own records say. What refused
        /// the picture, where something did, is its `caused_by` link. A `device_state_observed`
        /// record under the press's request and action.
        AfterPictureAbsent => "live_view_after_picture_absent": info / none,
        /// Error (since 0.12.206). The system did not start the thread that stores the pictures of
        /// presses. Only what a picture that was not stored for it names: the outcome of its
        /// `capture.failed`, or the cause of `live_view_after_picture_absent`.
        PictureThreadSpawnFailed => "live_view_picture_thread_spawn_failed": error / none,
    }
}

actingcommand_contract::outcome_vocabulary! {
    /// The console's live view, S2 (the coordinator's rulings of 12-20 on S2, item 10): the step
    /// of making a view's surface or its writer that failed (vocabulary `live_view_surface_step`;
    /// `live_view_surface_failed` carries it). Each system call is a call of the surface crate's
    /// own `SystemCall`, word for word.
    pub enum LiveViewSurfaceStep: "live_view_surface_step" {
        OpenProcessToken => "open_process_token",
        GetTokenInformation => "get_token_information",
        InitializeAcl => "initialize_acl",
        AddAccessAllowedAceEx => "add_access_allowed_ace_ex",
        InitializeSecurityDescriptor => "initialize_security_descriptor",
        SetSecurityDescriptorDacl => "set_security_descriptor_dacl",
        SetSecurityDescriptorControl => "set_security_descriptor_control",
        CreateFileMapping => "create_file_mapping",
        OpenFileMapping => "open_file_mapping",
        MapViewOfFile => "map_view_of_file",
        VirtualQuery => "virtual_query",
        /// The surface's size: an empty picture, an overflow, or a size past its limit.
        Size => "size",
        /// The surface's name: the system's random source failed, or a section of the minted name
        /// exists already.
        Name => "name",
        /// The status the surface was to start with.
        InitialStatus => "initial_status",
        /// What the surface's own check read back is no surface of its layout.
        Layout => "layout",
        /// The view's writer thread did not start.
        WriterThread => "writer_thread",
        /// The platform has no surface (it exists on Windows only).
        Platform => "platform",
    }
}

actingcommand_contract::outcome_vocabulary! {
    /// Since 0.12.205 (vocabulary `live_view_phone_state`; `contracts/live-view.md`, "An iPhone's
    /// window"): what of an iPhone kept its window from opening or its controller's action from
    /// being carried out (`live_view_phone_unready` carries it).
    pub enum LiveViewPhoneState: "live_view_phone_state" {
        /// The phone streams its screen, and no work of the Runtime holds the phone.
        ScreenStreamed => "screen_streamed",
        /// The phone did not tell clearly whether it streams its screen.
        StreamUnknown => "stream_unknown",
        /// The phone is not listed over USB.
        NotOnUsb => "not_on_usb",
        /// The phone was unplugged and plugged in again since the takeover's first look.
        PluggedAgain => "plugged_again",
        /// The look gave no answer, so nothing is known of the phone: a control stays.
        Unread => "unread",
    }
}

actingcommand_contract::outcome_vocabulary! {
    /// Since 0.12.206 (vocabulary `live_view_picture_absence`): why a press on a window's live video
    /// has no picture of the screen before it or after it. The press is made all the same.
    pub enum LiveViewPictureAbsence: "live_view_picture_absence" {
        /// As many pictures as may wait to be stored were waiting.
        Busy => "busy",
        /// The capacity gate takes no new material.
        Capacity => "capacity",
        /// The video showed no new picture after the press.
        Unchanged => "unchanged",
        /// The video ended before a picture after the press was taken.
        StreamEnded => "stream_ended",
        /// The picture was taken and could not be stored, or the Runtime was stopping already.
        StoreFailed => "store_failed",
    }
}

actingcommand_contract::outcome_vocabulary! {
    /// Since 0.12.206 (vocabulary `live_view_geometry_part`; `contracts/live-view.md`, "Control on the
    /// live video"): in what the device's screen was not the one a press was for
    /// (`live_view_control_geometry_changed` carries it).
    pub enum LiveViewGeometryPart: "live_view_geometry_part" {
        /// The press named another geometry than the window's newest frame has.
        Sequence => "sequence",
        /// The screen, or the video's newest picture of it, has another size than the frame pressed on
        /// shows.
        Size => "size",
        /// The screen was turned, and the window shows it as it is now or cannot tell.
        Rotation => "rotation",
    }
}

actingcommand_contract::outcome_vocabulary! {
    /// Since 0.12.206 (vocabulary `live_view_late_cause`): what made a press on a window's live video
    /// come too late (`live_view_control_video_late` carries it).
    pub enum LiveViewLateCause: "live_view_late_cause" {
        /// The video is behind the device.
        Behind => "behind",
        /// The screen had been another one for too long, or the window no longer knows the frame.
        Superseded => "superseded",
        /// The screen changed, and the gesture is longer than may be played on a changed one.
        Gesture => "gesture",
    }
}

actingcommand_contract::outcome_vocabulary! {
    /// Since 0.12.206 (vocabulary `live_view_video_problem`): why a window's video was none to press on
    /// (`live_view_control_video_unusable` carries it).
    pub enum LiveViewVideoProblem: "live_view_video_problem" {
        /// The window shows no live video now.
        NotLive => "not_live",
        /// Where the frame's pixels are on the device is not known.
        GeometryUnknown => "geometry_unknown",
    }
}

actingcommand_contract::outcome_vocabulary! {
    /// Since 0.12.206 (vocabulary `live_view_press_picture`): what became of the picture of the frame a
    /// press on a window's live video was made on (`live_view_press_mapped` carries it).
    pub enum LiveViewPressPictureFate: "live_view_press_picture" {
        /// The intent names it, and it is handed over to be stored.
        Bound => "bound",
        /// An earlier press was made on the same frame, and the intent names that one's picture.
        Shared => "shared",
        /// The window had no picture of that frame any more, nor of one near it.
        NotKept => "not_kept",
        /// As many pictures as may wait to be stored were waiting.
        Busy => "busy",
        /// The capacity gate takes no new material.
        Capacity => "capacity",
    }
}
// ---- The console's live view, S2: end ----

// ---- The owner's direction of 12-25, a screen no page is recognised on (since 0.12.186; the
// coordinator's rulings of 12-25 on the unknown screen, items 3, 6, 11, 14 and 15, and of 12-26,
// items 23 to 25, 27, 33 to 37, 40, 42, 46 to 49, 51 and 52; contracts/contained-page-observation.md,
// "A screen no page is recognised on"): begin ----
actingcommand_contract::outcome_codes! {
    /// The host's codes of what a run on its way to the home page did about a screen no page is
    /// recognised on, by its game root's `unknown_screen`. No existing code fits: the shared
    /// interrupt pages' and the navigation's name a listed page or a package, and both families
    /// accumulate toward a pause in every scope, so these stand outside their prefixes.
    pub(crate) enum UnknownScreenCode {
        /// Warning (since 0.12.186). The run pressed once: `count` its number in the run,
        /// `limit_count` the run's most, `unknown_screen_gesture` what it pressed by and `label` the
        /// declaration's own name of it, `last_press_changed` whether the press before it changed the
        /// screen (absent for the first of a handling, and after one on a screen that moved, which
        /// changes by itself). Where what is in front could not be read
        /// before it, that read's outcome is its `related` link. Its record names the action of the
        /// input it explains; the text read on the screen goes to the run's diagnostics alone.
        Pressed => "contained_task_unknown_screen_pressed": warning / none,
        /// Info (since 0.12.186). After a press the screen shows a page (`page_id`); `presses` how
        /// many the handling took. The run goes on.
        Cleared => "contained_task_unknown_screen_cleared": info / none,
        /// Warning (since 0.12.186). The run left the screen as it is: why is `unknown_screen_stop`,
        /// after `presses` presses of the handling, with the failure behind it as its cause where
        /// there is one. The run goes on as without the declaration; where a press brought a frame the
        /// run cannot use, it ends (`contained_task_page_unknown`).
        Left => "contained_task_unknown_screen_left": warning / none,
        /// Error (since 0.12.186). The screen asks something: more than one of the declared words, close
        /// words (`close_words_shown`) or choice words (`choice_words_shown`), each in a box of its own
        /// or in a row in one (one choice word alone does not since 0.12.188). Nothing of it was
        /// pressed, whatever the handling pressed before it (`presses`), and the run ends.
        Choice => "contained_task_unknown_screen_choice": error / pack_logic_mismatch,
    }
}

actingcommand_contract::outcome_vocabulary! {
    /// What a press on a screen no page is recognised on went by (vocabulary
    /// `unknown_screen_gesture`, since 0.12.186).
    pub enum UnknownScreenGesture: "unknown_screen_gesture" {
        /// The one button whose whole text is a close word.
        CloseWord => "close_word",
        /// A declared icon found on the screen (since 0.12.188).
        Icon => "icon",
        /// A declared position.
        Position => "position",
        /// The device's back key, where the declaration lets it be pressed (since 0.12.188).
        BackKey => "back_key",
    }
}

actingcommand_contract::outcome_vocabulary! {
    /// Why a run left a screen no page is recognised on (vocabulary `unknown_screen_stop`, since
    /// 0.12.186): one word per cause.
    pub enum UnknownScreenStop: "unknown_screen_stop" {
        /// Everything the declaration names was tried on it and it did not change.
        NoGestureLeft => "no_gesture_left",
        /// The run made its `max_presses`.
        PressesUsed => "presses_used",
        /// The run spent its `max_ms` on such screens.
        TimeUsed => "time_used",
        /// The run's own time is too short for the next step; recorded once in a run.
        RunTimeShort => "run_time_short",
        /// Its text could not be read whole.
        TextUnread => "text_unread",
        /// A text of too low a confidence may be a declared word.
        WordUncertain => "word_uncertain",
        /// Another application is in front.
        OtherApplication => "other_application",
        /// No place to press lies on this display.
        PositionUnplaced => "position_unplaced",
        /// Whether a page is on it could not be judged.
        PagesUnjudged => "pages_unjudged",
        /// On an iOS handset, nothing was sent: what is in front could not be read before the press,
        /// so it was not asked for (since 0.12.196), or the check before its coordinate input
        /// refused it.
        PressRefused => "press_refused",
        /// A press brought a frame the run cannot use, with the instance's own application in front
        /// or with no answer to what is.
        FrameUnusable => "frame_unusable",
        /// It is a page only the feature package knows, reached by a press, and asks something.
        ChoiceShown => "choice_shown",
        /// It moves (since 0.12.187): after its text was read a second time for a small change, a
        /// look showed neither of the frames that were read.
        ScreenMoving => "screen_moving",
        /// Two looks of it were read with one close word each (since 0.12.187), not the same one at
        /// the same place, whichever of them it shows last.
        ButtonsDiffer => "buttons_differ",
        /// After a press it went blank and stayed so for `settle_ms` (since 0.12.188): frames of one
        /// colour alone, or no picture at all.
        ScreenBlank => "screen_blank",
        /// It stands still and shows one choice word and no other declared word (since 0.12.188), as a
        /// download shows beside its progress: nothing of it is pressed, and the run goes on.
        LoneChoice => "lone_choice",
    }
}
// ---- A screen no page is recognised on: end ----

// ---- Workflow #285, ledger holds (since 0.12.206; `contracts/ledger-store.md`, "Ledger holds"):
// begin ----
actingcommand_contract::outcome_codes! {
    /// The host's refusals of a `LedgerHold`, each of which writes nothing, and what its frame cleaner
    /// says of a stored hold it cannot read whole. A name, a reason or a time that is none keeps the
    /// contract's `invalid_arguments`, an unknown application `instance_unknown`.
    pub(crate) enum LedgerHoldCode {
        /// Error. The name (`name`) is another hold's: of a new hold any, of an import one of other
        /// contents. Nothing of the import is taken in.
        NameTaken => "ledger_hold_name_taken": error / none,
        /// Error. No hold has the name (`name`) a release gives.
        Unknown => "ledger_hold_unknown": error / none,
        /// Error. There would be more holds (`count`) than there may be (`limit_count`).
        LimitReached => "ledger_hold_limit_reached": error / none,
        /// Error. The ledger has no record of the run a hold (`name`) is to keep.
        RunUnknown => "ledger_hold_run_unknown": error / none,
        /// Error. The ledger has not recorded the time a hold (`name`) is to keep: what of it is
        /// `hold_range_problem`, with the end it is about (`at_unix_ms`), or for an exported range its
        /// first sequence (`ledger_sequence`) and the ledger's head (`head_sequence`).
        RangeUnrecorded => "ledger_hold_range_unrecorded": error / none,
        /// Warning. Rows (`count`) of the stored holds (`fact_key`) do not read whole; each holds as
        /// far as it reads. Said once for each list the cleaner reads.
        RowsUnread => "ledger_hold_rows_unread": warning / none,
    }
}

actingcommand_contract::outcome_vocabulary! {
    /// What the ledger does not have of the time a hold is to keep (vocabulary `hold_range_problem`,
    /// since 0.12.206): one word per cause.
    pub enum HoldRangeProblem: "hold_range_problem" {
        /// It ends later than the Runtime's clock.
        NotOver => "not_over",
        /// It ends before the ledger's first record.
        BeforeFirstRecord => "before_first_record",
        /// Nothing was recorded from its start to its end.
        NoRecord => "no_record",
        /// An exported one begins after the ledger's last record.
        AfterHead => "after_head",
    }
}
// ---- Ledger holds: end ----

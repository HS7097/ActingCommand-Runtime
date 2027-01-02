// SPDX-License-Identifier: AGPL-3.0-only

//! Workflow #378 A8 (order-v012 §3.6; contracts/v012-register.md §6; model-378 §10 as amended
//! by §16 A-7): the Runtime's interface declaration `distribution/windows/component-interfaces.json`
//! declares each v0.12.0 revision once, and the Windows exact-SHA build validates every interface
//! the declaration names before it copies the declaration into the Runtime and Tools manifests.
//!
//! The ranges follow the bump rule of `contracts/component-interfaces.md`: a writer of a new
//! revision raises `max`, and `min` rises where v0.12.0 no longer reads the older revision (no
//! old-version compatibility, Alice 2026-10-11).

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};

const DECLARATION: &str = "distribution/windows/component-interfaces.json";
const BUILD_WORKFLOW: &str = ".github/workflows/windows-remote-build.yml";
const SCHEMA_VERSION: &str = "actingcommand.component-interfaces.v1";

/// The v0.12.0 declaration, one row per interface:
/// - `actingd-config` 5 (register §5): the one revision v0.12.0 raises; the keys option 丙 and
///   NAV-3a removed are refused, so no revision-4 file is read. Workflow #411 B15 R3 (v0.12.3,
///   register §1.113): revision 6 adds the optional remedy keys; a revision-5 file is still read,
///   so [5, 6]. Workflow #406 T12 (register §1.136): revision 7 adds the optional `touch`
///   section; a revision-5 or revision-6 file is still read, so [5, 7]. #411 A38 (register
///   §1.148): revision 8 adds the optional `recovery_ladder.fence_recheck` member; revisions 5
///   to 7 are still read, so [5, 8]. The 0.12.x release after v0.12.9 (#411 wave 3, register
///   §1.168 A35-5): revision 9 adds that release's configuration keys; revisions 5 to 8 are
///   still read, so [5, 9]. P0-LO (v0.12.11): revision 10 adds
///   `ledger_observer.open_timeout_ms` and `ledger_observer.open_warn_ratio_milli`; revisions 5
///   to 9 are still read, so [5, 10]. #411 A64 (v0.12.12, ruling C-43): revision 11 adds
///   `host_claims.run_end_grace_ms`, #411 A66 (same release) adds to it the `watchdog` section
///   (`start_window_ms`), PERF-B1 (Workflow #407 B1, register §1.177, same release) the
///   optional `execution` section, SCH-M ED-1 (register §1.178, same release) the
///   expected-duration keys and emu-watch the emulator watch's `emulator_control` keys;
///   revisions 5 to 10 are still read, so [5, 11]. IDLE-1 (v0.12.13, Alice's ruling 41):
///   revision 12 adds the `idle` section and an instance entry's `idle` member; ROUT-L RL-1b
///   (same release) adds to it the `standard_packs` keys `check_interval_ms` and
///   `cached_generations`, and a `policy` section without `catalog` (composer mode), LN-5 (#422,
///   same release) `ledger_observer.history_page_rows` and LN-TUNE (#422, same release)
///   `ledger_observer.writer_reply_timeout_ms`; revisions 5 to 11 are still read, so [5, 12].
///   LN-8 (#422, the release after v0.12.13): revision 13 adds
///   `ledger_observer.open_verify_tail_records`, and LN-9 (#422, same release) the scrub's
///   `ledger_observer` keys `scrub_rows_per_second`, `scrub_chunk_rows` and
///   `scrub_pass_interval_ms`; revisions 5 to 12 are still read, so [5, 13]. LN-WS (#422,
///   v0.12.15): revision 14 adds `ledger_observer.read_check_vm_steps` and
///   `ledger_observer.history_scan_rows`; revisions 5 to 13 are still read, so [5, 14].
///   Workflow #392 DA-4b-D (v0.12.16, Alice's ruling 69): revision 15 adds the `display_safe_area`
///   section and an instance entry's `display_safe_area` member; revisions 5 to 14 are still read,
///   so [5, 15]. #422 LN-7c Q (v0.12.17, Alice's ruling 70): revision 16 adds the top-level
///   `frame_retention_evidence_max_age_days` and the `ledger_observer` keys
///   `frame_query_steps_per_second` and `frame_query_chunk_frames`; revisions 5 to 15 are still
///   read, so [5, 16]. Workflow #421 INST-1 (v0.12.18): revision 17 adds the `install` section
///   (`actingctl install`'s waits, attempts, margins and guard values); revisions 5 to 16 are
///   still read, so [5, 17]. Workflow #421 INST-2 (v0.12.19, Alice's decision 75 of 10-27):
///   revision 18 adds `install.start.sample_interval_ms`, `install.start.stall_after_ms`,
///   `install.start.stall_read_bytes`, `install.start.memory_wait_ms` and
///   `install.stop.busy_wait_ms` and retires `install.guard.blocked_windows`; revisions 5 to 17
///   are still read, so [5, 18]. Workflow #427-A and #427-B (one release): revision 19 adds
///   `scheduling.parallel.enabled` (#427-A) and `performance.pacing.max_concurrent_runs`
///   (#427-B); revisions 5 to 18 are still read, so [5, 19]. RB-2 (0.12.28, Alice's ruling of
///   2026-10-29): revision 20 adds the `host` section (`host.process_memory_priority`,
///   `host.process_io_priority`), and ISO-PE (#419, same release) `scheduling.evaluation.retry_ms`
///   and `scheduling.evaluation.escalate_after`; revisions 5 to 19 are still read, so [5, 20].
///   STORE-FG-2 (0.12.29, Alice's ruling of 2026-10-29): revision 21 adds the `store_foreground`
///   section (`store_foreground.allowed_application_ids`); revisions 5 to 20 are still read, so
///   [5, 21]. Workflow #429 R-2 (0.12.31, Alice's rulings 98 and 99): revision 22 adds
///   `performance.presets`; revisions 5 to 21 are still read, so [5, 22]. SS-4 (0.12.34, Alice's
///   ruling 105 A, register §1.231): revision 23 adds `scheduling.no_progress.enabled` and an
///   instance entry's `scheduling.no_progress`; revisions 5 to 22 are still read, so [5, 23].
///   Workflow #432 AGT-1a (0.12.37, Alice's words of 2026-11-02, register §1.245): revision 24 adds
///   the optional `agent_wake` section, and ACT-1 and ACT-2 (same release, register §1.250)
///   `execution.action_gap` and an instance entry's `execution`; revisions 5 to 23 are still
///   read, so [5, 24]. Workflow #432 AGT-2b (0.12.38, Alice's words of 2026-11-02 19:4x, register
///   §1.263): revision 25 adds a rule's `on.at_minute_of_day` and `on.utc_offset_minutes`, the time
///   of a `daily_summary` rule; revisions 5 to 24 are still read (only a `daily_summary` rule, which
///   had no emitter, now needs its time), so [5, 25]. #402 HS-1 (0.12.39, Alice's words of
///   2026-11-03 11:4x, register §1.267): revision 26 relaxes `nemu_app_index` (any emulator entry
///   may name it, and Nemu touch no longer needs it); revisions 5 to 25 are still read, so
///   [5, 26]. Workflow #407 GPU-1 D (0.12.44, Alice's approval of 166, register §1.286): revision
///   27 adds `vision.execution_provider` `directml` with `vision.directml_device` and
///   `vision.gpu_fallback`; revisions 5 to 26 are still read, so [5, 27]. Revision 28 (0.12.54)
///   is one raise for two slices: #428 SCHED-C1e (register §1.299 SC1-12) adds an instance
///   entry's `scheduling.pool_lines`, and IDLE-2 (register §1.304) adds the `idle.action` value
///   `auto` and the keys `idle.return_home_min_gap_ms` and `idle.stop_emulator_min_gap_ms`
///   (section and per instance); revisions 5 to 27 are still read, so [5, 28]. Revision 29
///   (0.12.56) is one raise for two slices: Workflow #438 HELD-1 (register §1.322, §1.327) adds
///   the member `task_held` (`enabled`, `after_ms`) of the `scheduling` section and of an instance
///   entry's `scheduling`, and Workflow #437 MAPP-1 (register §1.328) adds an instance entry's
///   `device_group` and check-config's report member `device_group`; revisions 5 to 28 are still
///   read, so [5, 29]. Workflow #437 MAPP-2b (0.12.60, register §1.353) raises it to 30: the
///   member `device_group.switch_failure_cooldown_ms` of the `scheduling` section; revisions 5 to
///   29 are still read, so [5, 30]. Workflow #453 S2 (0.12.60, register §1.362) raises it to 31:
///   the member `start_paused` of an instance entry; revisions 5 to 30 are still read, so [5, 31].
///   Workflow #437 ORD-1c (0.12.60, register §1.373) raises it to 32: the member
///   `device_group.max_queue_wait_ms` of the `scheduling` section; revisions 5 to 31 are still
///   read, so [5, 32]. Workflow #463 U1b (0.12.63, register §1.389) raises it to 33: the members
///   `suspension.break_in_runs` and `suspension.break_in_ms` of the `scheduling` section; revisions
///   5 to 32 are still read, so [5, 33]. Workflow #479 F-2 (0.12.74, register §1.482) raises it to
///   34: an instance entry's `device.system` (`android` or `ios`, a handset's only); revisions 5
///   to 33 are still read, so [5, 34]. Workflow #489 AVAIL-1 (0.12.76, register §1.493) raises it
///   to 35: the member `unavailable_probe` of the `scheduling` section; revisions 5 to 34 are
///   still read, so [5, 35]. #503 MEM (0.12.102, register §1.556) raises it to 36: the members
///   `start_commit_reserve_bytes` and `start_spacing_ms` of the `emulator_control` section;
///   revisions 5 to 35 are still read, so [5, 36]. #503 MEM-R (0.12.105, register §1.561) raises
///   it to 37: the members `relief_commit_bytes` and `relief_confirm_ms` of the `emulator_control`
///   section; revisions 5 to 36 are still read, so [5, 37]. Workflow #511 HOSTDESK-2 (0.12.114)
///   raises it to 38: the section `emulator_host` (`next_start`, `background_desktop`,
///   `duplicate_confirm_ms`); revisions 5 to 37 are still read, so [5, 38]. Workflow #511
///   HOSTDESK-3 (0.12.115) raises it to 39: the members `placement_spacing_ms` and
///   `placement_wait_ms` of the `emulator_host` section; revisions 5 to 38 are still read, so
///   [5, 39]. #479 TPL-ALLOW (0.12.116) raises it to 40: an instance entry's
///   `execution.template_allowance_milli`; revisions 5 to 39 are still read, so [5, 40]. #503
///   MEM-4 (0.12.120) raises it to 41: the members `start_ramp_ms` and
///   `start_ramp_reserve_bytes` of the `emulator_control` section; revisions 5 to 40 are still
///   read, so [5, 41]. Workflow #392 DA-2b-B (0.12.123) raises it to 42: an instance entry's
///   `display_layout` (`scale.by`, `scale.area`, `anchor_area`); revisions 5 to 41 are still read,
///   so [5, 42]. #503 EMU-UNSTOP (0.12.128) raises it to 43: the member `end_unstoppable_instance`
///   of the `emulator_control` section; revisions 5 to 42 are still read, so [5, 43]. Workflow
///   #513 A1 (0.12.129) raises it to 44: the top-level `frame_retention_enabled` and
///   `device_diagnostic_mode` are retired, and a file that names either is refused; a file of
///   revisions 5 to 43 that names neither is still read, so [5, 44]. Workflow #513 A2 (0.12.130)
///   raises it to 45: the `policy` section's member `monitor` is retired, and a file that names it
///   is refused; a file of revisions 5 to 44 that does not name it is still read, so [5, 45].
///   Workflow #513 A3 (0.12.137) raises it to 46: the section `agent_dispatcher` is retired, and
///   a file that names it is refused; a file of revisions 5 to 45 that does not name it is still
///   read, so [5, 46]. Workflow #392 DA-V (0.12.138) raises it to 47: an instance entry's
///   `execution.template_variants`; revisions 5 to 46 are still read, so [5, 47]. Workflow #392
///   RM-1 (0.12.141) raises it to 48: the member `smoothed_retry` (`enabled`) of the `execution`
///   section; revisions 5 to 47 are still read, so [5, 48]. Workflow #501 S2 (0.12.165) raises it
///   to 49: the top-level member `external_runners`; Workflow #522 S1 shares the revision: an
///   instance entry's `display_layout.scale.factor_milli` and the word `factor` of its
///   `display_layout.scale.by`; revisions 5 to 48 are still read, so [5, 49]. The frame cleaner's
///   reclamation of the diagnostic JSON objects of ended runs (the release after 0.12.167) raises
///   it to 50: the top-level member `frame_retention_diagnostic_max_age_days`; revisions 5 to 49
///   are still read, so [5, 50]. SCAN-MEASURED and Workflow #501 P2 raise it to 51, sharing the
///   revision: the member `scan` (`measured_margin_milli`) of the `execution` section, and an
///   external runner's `device_access` `proxy` and its member `capture_interval_ms`; revisions 5
///   to 50 are still read, so [5, 51]. #402 SCRCPY-EMU (0.12.170) raises it to 52: an emulator
///   entry's `capture_backend` `scrcpy`, which an earlier Runtime refuses; revisions 5 to 51 are
///   still read, so [5, 52]. Workflow #515 NO-WAKE raises it to 53: the member `screen_asleep` of
///   the `device_state` section; revisions 5 to 52 are still read, so [5, 53]. Workflow #515 T3
///   raises it to 54: an Android handset's entry members `android_user_id` and
///   `launch_component`; revisions 5 to 53 are still read, so [5, 54]. Workflow #515 ACIPB-WIRE
///   raises it to 55: the value `acipb` of an Android handset's `touch_backend` and
///   `capture_backend`, which an earlier Runtime refuses; revisions 5 to 54 are still read, so
///   [5, 55]. Workflow #515 NAMED-TAP raises it to 56: the section `named_tap`
///   (`allowed_application_ids`), which an earlier Runtime refuses; revisions 5 to 55 are still
///   read, so [5, 56]. Workflow #526 A1 raises it to 57: the value `return_home` of `idle.action`,
///   which an earlier Runtime refuses; revisions 5 to 56 are still read, so [5, 57]. Workflow #526
///   A3a raises it to 58: `return_home` on a member of a device group of several, which an earlier
///   Runtime refuses; revisions 5 to 57 are still read, so [5, 58]. 0.12.179 raises it to 59: the
///   twelve `performance.responsiveness.signals.*.slow.*` keys of the slow judgment, which an
///   earlier Runtime refuses; revisions 5 to 58 are still read, so [5, 59]. 0.12.179 raises it
///   again to 60: the two `performance.responsiveness.signals.*.slow.exempt_host_score` keys,
///   which an earlier Runtime refuses; revisions 5 to 59 are still read, so [5, 60]. The console's
///   live view, S2 (0.12.182), raises it to 61: the section `live_view` (`max_streams`,
///   `original_max_edge`, `fps_by_level.*`, nine keys), which an earlier Runtime refuses; revisions
///   5 to 60 are still read, so [5, 61]. Workflow #522 C2b (0.12.183) raises it to 62: the word
///   `calibrated` of an instance entry's `display_layout.scale.by` and its member
///   `display_layout.calibration.generation`, which an earlier Runtime refuses; revisions 5 to 61
///   are still read, so [5, 62]. The console's live view, S6 (0.12.185), raises it to 63: the
///   member `display_stream` of the section `live_view` (`instances`, `video_bit_rate`, `max_fps`,
///   `retry_ms`, `linger_ms`, five keys), which an earlier Runtime refuses; revisions 5 to 62 are
///   still read, so [5, 63]. 0.12.185 (the coordinator's rulings of 12-25 on the foreground gate)
///   also raises it to 64: the section `named_tap` is removed, and a file that names it is
///   refused; a file of revisions 5 to 63 that does not name it is still read, so [5, 64].
///   Workflow #522 BOOK-B4a-3 raises it to 65: the member `resource_book` (`enabled`) of the
///   `scheduling` section and of an instance entry's own `scheduling`, which an earlier Runtime
///   refuses; revisions 5 to 64 are still read, so [5, 65]. #503 MEM-5 raises it to 66: the
///   members `start_memory_reserve_bytes` and `start_memory_wait_ms` of the `emulator_control`
///   section, which an earlier Runtime refuses; revisions 5 to 65 are still read, so [5, 66].
///   External runners E3 raises it to 67: the members `label` and `describe` of a runner of
///   `external_runners`, which an earlier Runtime refuses; revisions 5 to 66 are still read, so
///   [5, 67]. Workflow #526 standby raises it to 68: the member `idle.standby_package` of an
///   instance entry, which an earlier Runtime refuses; revisions 5 to 67 are still read, so
///   [5, 68]. 0.12.193 raises it to 69: the `ledger_observer` keys
///   `scrub_whole_file_check_interval_ms`, `wal_checkpoint_interval_ms`, `wal_limit_bytes` and
///   `wal_over_limit_ms`, which an earlier Runtime refuses; revisions 5 to 68 are still read, so
///   [5, 69]. Workflow #526 rest here raises it to 70: the member `idle.rest_device_here` of an
///   instance entry, which an earlier Runtime refuses; revisions 5 to 69 are still read, so
///   [5, 70]. External runners R1 raises it to 71: the members `kind`, `home` and `instance` of a
///   runner of `external_runners`, which an earlier Runtime refuses; revisions 5 to 70 are still
///   read, so [5, 71]. The adb gate, S0, raises it to 72: the `adb_gate` section (`server_port`),
///   which an earlier Runtime refuses; revisions 5 to 71 are still read, so [5, 72]. The record of
///   the ledger's background check (0.12.196) raises it to 73: the `ledger_observer` keys
///   `scrub_progress_interval_ms` and `scrub_overdue_days`, which an earlier Runtime refuses;
///   revisions 5 to 72 are still read, so [5, 73]. Workflow #513 raises it to 74: the section
///   `governance`, `allow_env_overrides`, `governance_capability` and `vision_provider_manifest`
///   are retired, and a file that names one is refused as an unknown member; a file of revisions 5
///   to 73 that names none is still read, so [5, 74]. A realtime takeover handed over (0.12.196):
///   revision 75 adds the member `scheduling.realtime`, which an earlier Runtime refuses; revisions 5
///   to 74 are still read, so [5, 75]. The adb gate, S3 (0.12.197), raises it to 76: the members `mode`
///   and `allow` of the `adb_gate` section, which an earlier Runtime refuses; revisions 5 to 75 are
///   still read, so [5, 76]. Workflow #522 BOOK-B4b-4b (0.12.198) raises it to 77: the member `spending`
///   of `scheduling.resource_book` and of an instance entry's own, which an earlier Runtime refuses;
///   revisions 5 to 76 are still read, so [5, 77]. The ledger's whole-file check, table by table
///   (0.12.200), raises it to 78: the `ledger_observer` key `scrub_whole_file_check_wal_limit_bytes`,
///   which an earlier Runtime refuses; revisions 5 to 77 are still read, so [5, 78]. The adb gate's
///   optional `adb_gate.check_device_registration` raises it to 79: an earlier Runtime refuses a
///   file that names it; revisions 5 to 78 are still read, so [5, 79]. #285 S1 (0.12.205) raises it
///   to 80: the `ledger_observer` key `fact_snapshot_interval_ms`, which an earlier Runtime refuses;
///   revisions 5 to 79 are still read, so [5, 80]. What the ledger's background check of a table may
///   use (0.12.205) raises it to 81: the `ledger_observer` keys `scrub_table_check_*`, which an
///   earlier Runtime refuses; revisions 5 to 80 are still read, 80 another change's of the same
///   release, so [5, 81]. #285 S12 (0.12.205) raises it to 82 (80 and 81 are other slices' of #285):
///   the section `storage` and the kind `storage_low` of an `agent_wake` rule, each of which an
///   earlier Runtime refuses; every earlier revision is still read, so [5, 82].
///   The kinds of what went wrong (0.12.205) raise it to 83 (80 to 82 are other slices'): nine words of
///   an `agent_wake` rule's `on.kinds`, each of which an earlier Runtime refuses; every earlier revision
///   is still read, so [5, 83]. Window control's times (0.12.206) raise it to 84: the member `control`
///   of the section `live_view` (`hold_ms`, `refreshes_alone_ms`, `picture_max_age_ms`,
///   `ios_picture_max_age_ms`, four keys), which an earlier Runtime refuses; every earlier revision is
///   still read, so [5, 84]. What the ledger holds go by (#285, 0.12.206) raises it to 85: the member
///   `ledger_holds` of the section `storage` (`widen_records`, `max_holds`), which an earlier Runtime
///   refuses; every earlier revision is still read, so [5, 85]. Control on a window's live video
///   (0.12.206) raises it to 86: twelve more keys of `live_view.control`, each of which an earlier
///   Runtime refuses; every earlier revision is still read, so [5, 86]. The log of a rehearsal's
///   reads (#285 R4, 0.12.206) raises it to 87: the member `start_read_log_path` of the section
///   `ledger_observer`, which an earlier Runtime refuses; every earlier revision is still read, so
///   [5, 87].
/// - `install-control` was [0, 1] (model-378 §16 A-7). Workflow #434 LAB-6S4a (0.12.63, register
///   §1.287, "Slice LAB-6S4a") lowers it to [0, 0]: the request kind `InstallTransition` and
///   actingd's `--install-held` start, which revision 1 named, are gone; an installer that speaks
///   [0, 1] meets [0, 0] and takes its cold path (revision 0).
/// - `install-selection` was [1, 1] (unchanged by model-378 §10). Workflow #513 (0.12.200) lowers it
///   to [0, 0], the range of a component that reads no installation selection: no program of the
///   Runtime reads or writes one, and each refuses a root that holds one. No reader of the
///   declaration checks the Runtime's range, and the Runtime's manifests name no
///   `installation_selection_schema`, as they never did.
/// - `ledger` [3, 3]: SQLite format 2, `actingcommand.event.v3`; format 1 is refused. Workflow
///   #411 BT-LR (register §1.153) raises `max` to 4 once for the 0.12.x B train (Alice
///   2026-10-20): additive members and two task record types; a revision-3 ledger is still read,
///   so [3, 4], with no fresh state root and no migration. Workflow 114-A (0.12.36, register
///   §1.236) raises `max` to 5: the record type `policy.not_run_changed` and its payloads, shapes
///   only (no Runtime of 114-A writes one); revision-3 and revision-4 ledgers are still read, so
///   [3, 5], one way. #402 HS-2b (0.12.39, register §1.274) raises `max` to 6: HS-2's closed
///   action `device.backend_switched` and its payload, with the vocabulary
///   `nemu_app_index_source`; revision-3 to revision-5 ledgers are still read, so [3, 6], one way.
///   Workflow #404 FS-3 (0.12.43, register §1.284) raises `max` to 7: the select confirmations
///   `tracked` and `track_lost`; revision-3 to revision-6 ledgers are still read, so [3, 7], one
///   way. Workflow #428 S168-LB1a (0.12.55, register §1.309, §1.311) raises `max` to 8: a
///   `fact.published` `record_list` record of 257 to 1024 rows; revision-3 to revision-7 ledgers
///   are still read, so [3, 8], one way. Workflow #463 CH-1 (0.12.71, register §1.455) raises
///   `max` to 9: the optional members `content_hash` and `variables` of the run's admission record
///   (`task.requested`, `PackageAdmitted`); revision-3 to revision-8 ledgers are still read, so
///   [3, 9], one way. #503 CYC-3 (0.12.86, register §1.529) raises `max` to 10: the optional
///   member `window_until_unix_ms` of the policy admission record's activity sample
///   (`PolicyActivitySample`, in `policy.dispatch_admitted` and `policy.dispatch_completed`);
///   revision-3 to revision-9 ledgers are still read, so [3, 10], one way. #503 FACT-R (0.12.103,
///   register §1.555) raises `max` to 11: a `fact.invalidated` of the existing shape that reclaims
///   a record expired for more than seven days, its trigger a `runtime.failed` the record does not
///   list, a changed rule of an existing record that an older history read refuses; revision-3 to
///   revision-10 ledgers are still read, so [3, 11], one way. Workflow #479 IOS-RUN (0.12.116)
///   raises `max` to 12: a run's geometry record of an iOS handset's frame, which names the capture
///   backend `acib_screen_capture` (F-3a's refusal of it gone), the source `acib_screenshot` and the
///   rotation source `picture_shape`, and a backend open record of the input `acib_touch` with its
///   check passed; #479 TPL-ALLOW (the same release) shares the revision: the optional member
///   `allowance` of a template row and of an OCR anchor's evidence, written only under a template
///   allowance above 0; revision-3 to revision-11 ledgers are still read, so [3, 12], one way.
///   Workflow #392 RM-1 (0.12.141) raises `max` to 13: the optional member `smoothed` of a template
///   row, written only for a match found by the second comparison on a resampled frame;
///   revision-3 to revision-12 ledgers are still read, so [3, 13], one way. Workflow #501 L-1
///   raises `max` to 14: the optional members of an external step, `external` on its
///   `task.step_started`, `external_result` on its `task.effect_completed` or else on the run's
///   failed or cancelled terminal, and `source_step_action_id` on a `capture.requested` and an
///   `application.intent`, shapes only (no Runtime of L-1 writes one); Workflow #522 S1 shares the
///   revision: the word `factor` of a run's geometry record's `display_map.scale_by`, whose map
///   then names no `scale_area`; revision-3 to revision-13 ledgers are still read, so [3, 14], one
///   way. An OCR region between two templates raises `max` to 15: the optional member `between` of
///   an OCR region's evidence and the word `region_too_narrow` of its `unresolved`; revision-3 to
///   revision-14 ledgers are still read, so [3, 15], one way. Workflow #515 ACIPB-WIRE raises
///   `max` to 16: a backend open record of the input or the capture `acipb`, a run's geometry
///   record naming the capture backend `acipb`, the source `acipb_frame_header` and the rotation
///   source `frame_header`; revision-3 to revision-15 ledgers are still read, so [3, 16], one way.
///   Workflow #522 S4c raises `max` to 17: the optional member `display_anchor` of an effect
///   intent's sampling region, written only for an input that follows a recognition target that
///   declares its anchor, on a translated display; revision-3 to revision-16 ledgers are still
///   read, so [3, 17], one way. Workflow #515 NAMED-TAP raises `max` to 18: the optional member
///   `named_application` of an input intent's provenance, written only for a plain tap that names
///   the package of the window it is for; revision-3 to revision-17 ledgers are still read, so
///   [3, 18], one way. Since 0.12.185 the member is read only: nothing writes it, and the range
///   stays. The evidence of two color judgements raises `max` to 19: the optional members
///   `color_share` and `color_compare` of a task-diagnostic target row, shapes and reader only;
///   revision-3 to revision-18 ledgers are still read, so [3, 19], one way. The console's live
///   view, S5 (0.12.194), raises `max` to 20: the closed action `runtime.live_view` with the
///   member `view_id` of its `command.received`, a view's open, and the runtime payload
///   `live_view_ended`, its end; revision-3 to revision-19 ledgers are still read, so [3, 20], one
///   way. The record of the ledger's background check (0.12.196) raises `max` to 21: a
///   `ledger.health_observed` takes an info too; revision-3 to revision-20 ledgers are still read, so
///   [3, 21], one way. A database without its reclaimed records in the place of the old one (#285 R5,
///   0.12.206) raises `max` to 22: SQLite format 3, which an older Runtime refuses at its open and the
///   installer does not look at; it is raised in the version that can put one in place, not in an
///   earlier one that only reads it. Revision-3 to revision-21 ledgers are still read, so [3, 22], one
///   way.
/// - `package` 3: the one `package` bump of v0.12.0 (register §6); only bundle index v4 is read.
///   Workflow #411 B15 R1 (register §1.111) raises `max` to 4 in v0.12.3: a pack's `remedy` and
///   `provides`; a revision-3 pack is still read. Workflow #406 T3 (register §1.137) raises it to
///   5: the click `single_touch_path_drag_v1`; a revision-3 or revision-4 pack is still read.
///   Workflow #357 DB-2 (0.12.37, register §1.244) raises it to 6: a selection document's `tables`
///   and the value source `table`; a document without them keeps its bytes, so earlier packs are
///   still read. Workflow #404 FS-1 and FS-2 (0.12.43, register §1.282, §1.283) raise it to 7: a
///   `repeated_anchor` anchor's `mask` and `scales` and the feature value `anchor_milli`; a pack
///   without them is read as before, so [3, 7]. FS-3 (same release, register §1.284) adds a
///   select step's `confirm: "track"` and `track_px` to revision 7, no second raise. Workflow #428
///   S168-4 and S168-5a (0.12.50, register §1.291) raise it to 8: a task operation's effect
///   `read_list` and a selection document's value source `table_max_over_list`; a pack without
///   them keeps its revision and a document without the source its bytes, so [3, 8]. Workflow
///   #428 S168-LB1b (0.12.55, register §1.312) raises it to 9: `table_max_over_list`'s optional
///   member `lower_bound_column`; a document without it keeps its bytes, so [3, 9]. Workflow #444
///   NOTICES-2 (0.12.58, register §1.335) raises it to 10: a bundle zip's notices directory
///   `notices/`, placed by the installer and opened by no reader of the Runtime; a bundle without
///   it keeps its revision, so [3, 10]. Workflow #450 FL-1 (0.12.59, register §1.343) raises it to
///   11: a task's `field_lists`, OCR fields grouped into one list fact; a pack without it keeps
///   its revision, so [3, 11]. Workflow #455 G-R1 (0.12.60, register §1.356) raises it to 12: a
///   game root's goal declaration `goals.json`, placed by the installer and opened by no reader of
///   the Runtime of 0.12.60 (since Workflow #463 V2, 0.12.61, the scheduler workbench reads it for
///   the variables' judgement alone, no revision moving); a bundle without it keeps its revision,
///   so [3, 12]. Workflow #463 K1
///   (0.12.61, register §1.374) raises it to 13: a `linear_steps` task's select step, which every
///   Runtime before it refuses at admission; a pack without one keeps its revision, so [3, 13].
///   Workflow #463 V1 (0.12.61, register §1.378) raises it to 14: a package's `variables` in its
///   `control.json`, which an earlier Runtime refuses at its declaration gate, and (its fix round
///   3) version 2 of `goals.json`, which a bundle that carries it declares with 14; a pack without
///   them keeps its revision, so [3, 14]. Workflow #463 K2 (0.12.61, register §1.380) raises it to
///   15: a `linear_steps` task's ending pages, which every Runtime before it refuses at admission
///   (`reason=terminal_page`); a pack without one keeps its revision, so [3, 15]. Workflow #477
///   PC-1 fix round 1 (0.12.68, register §1.438) raises it to 16: a bundle zip's root file
///   `pack-catalog.json`, which no reader of the Runtime opens and which an installer before it
///   refuses as a member it does not know; a bundle without it keeps its revision, so [3, 16].
///   Workflow #463 KP-1 (0.12.69, register §1.448) raises it to 17: a `linear_steps` task's key
///   step, which every Runtime before it refuses at its declaration gate (`UnknownField` at
///   `/operations/<i>/key`); a pack without one keeps its revision, so [3, 17]. Workflow #463 K-c
///   (0.12.70, register §1.454) raises it to 18: a select step's scan that declares `early_stop`
///   and no `end`, which every Runtime before it refuses at its declaration gate (`MissingField`
///   at `/operations/<i>/select/scan/end`); a pack without one keeps its revision, so [3, 18].
///   Workflow #463 INT-1 (0.12.73, register §1.473) raises it to 19: an `interrupts.json` entry
///   that names no handler or whose `result` is `environment_reset`, which every Runtime before
///   it refuses (the whole game root `standard_pack_root_invalid`); a root without one keeps its
///   revision, so [3, 19]. Workflow #463 SEL-2L (0.12.74, register §1.480) raises it to 20: a
///   `repeated_anchor` layout that declares `shared_ocr`, which every Runtime before it refuses at
///   its declaration gate (`UnknownField` at `/candidate_layouts/<i>/shared_ocr`); a pack without
///   one keeps its revision, so [3, 20]. Workflow #463 SEL-GRID G2 (0.12.76, register §1.491)
///   raises it to 21: a layout's shared read that declares `lines`, which every Runtime before it
///   refuses at its declaration gate (`UnknownField` at `/candidate_layouts/<i>/shared_ocr/lines`);
///   a pack without it keeps its revision, so [3, 21]. Workflow #428 S168-LK (0.12.78, register
///   §1.500) raises it to 22: a `linear_steps` task's list reading (`read_list`), which every
///   Runtime before it refuses at admission (`contained_task_linear_invalid`, `reason=read_list`);
///   a pack without one, and a page-graph list reading, keep their revision, so [3, 22].
///   Workflow #455 G-SLx (0.12.78, register §1.501) raises it to 23: a pack's variables beside a
///   capability its own `provides` marks irreversible, which every Runtime before it refuses at
///   admission (`contained_task_control_invalid`, `reason=variables_on_irreversible`); a pack
///   without such a pair keeps its revision, so [3, 23]. Workflow #477 CV-1 (0.12.79, register
///   §1.507) raises it to 24: a bundle zip that carries `pack-catalog.json` of version 2, whose
///   reader in every installer before it takes the file as `malformed` at `/schema_version`; a
///   bundle with a version 1 file keeps 16, so [3, 24]. Workflow #477 LR-1 (0.12.79, register
///   §1.513) raises it to 25: a `linear_steps` press step's count (`presses`), which every
///   Runtime before it refuses at its declaration gate (`UnknownField` at
///   `/operations/<i>/presses`); a pack without one keeps its revision, so [3, 25]. Workflow #455
///   TK-1 (0.12.89, register §1.532) raises it to 26: a variable's `given_by` in a pack's
///   `control.json`, which every reader before it refuses at the declaration (`variables_invalid`
///   at `/variables/<i>/given_by`); a pack without it keeps its revision, so [3, 26]. Workflow
///   #503 LIST-A (0.12.90, register §1.533) raises it to 27: a list reading's `others`, which
///   every Runtime before it refuses at its declaration gate (`UnknownField` at
///   `/operations/<i>/read_list/others`); a pack without one keeps its revision, so [3, 27].
///   Workflow #455 RR1 (0.12.92, register §1.535) raises it to 28: a root file `goals.json` of
///   version 3, which every reader before it takes as `malformed` at `/schema_version`, and the
///   root file `goal-tables.json`, which no installer before it places; a bundle with neither
///   keeps its revision, so [3, 28]. Workflow #503 LIST-B (0.12.93, register §1.536) raises it
///   to 29: a `repeated_anchor` layout's picture pool (`identity_templates`) and its feature's
///   `region`, which every Runtime before it refuses at its declaration gate (`UnknownField` at
///   the member); a pack without them keeps its revision, so [3, 29]. Workflow #503 LIST-C (0.12.97,
///   register §1.541) raises it to 30: a scan's `end` that writes `require_stationary`, which
///   every Runtime before it refuses at its admission as an unknown member of `end`; a pack without
///   it keeps its revision, so [3, 30]. Workflow #503 LIST-D (0.12.99, register §1.544) raises it
///   to 31: a candidate layout's own budget of evaluations (`provider_evaluations`), which every
///   Runtime before it refuses where it reads a layout (`UnknownField` at the member); a pack
///   without it keeps its revision, so [3, 31]. Workflow #455 RR4a (0.12.100, register §1.546)
///   raises it to 32: a root's `goal-tables.json` that writes `names`, the names a person reads,
///   which every reader before it refuses as an unknown member (the file then applies no records
///   entry); a file without it keeps its revision, so [3, 32]. Workflow #506 S1 (0.12.106,
///   register §1.564) raises it to 33: a `linear_steps` task's `loop`, which every Runtime before
///   it refuses at its declaration gate (`UnknownField` at `/loop`); a pack without one keeps its
///   revision, so [3, 33]. Workflow #506 S2 (0.12.108, register §1.570) raises it to 34: a loop's
///   `reads`, which a Runtime of 0.12.106 refuses at its declaration gate (`UnknownField` at
///   `/loop/reads`); a pack without it keeps its revision, so [3, 34]. Workflow #506 S5 (0.12.108,
///   register §1.571) raises it to 35: a dictionary's `words`, a layout feature's
///   `integer.dictionary` and `when_seen` of a reading mark and of a feature's `integer`, which
///   every Runtime before it refuses at its declaration gate; a pack without them keeps its
///   revision, so [3, 35]. Workflow #506 S4 (0.12.108, register §1.572) raises it to 36: a press
///   step's `{"maximum": true}`, which every Runtime before it refuses at its declaration gate
///   (`UnknownField` at `/operations/<i>/presses/maximum`); a pack without it keeps its revision,
///   so [3, 36]. Workflow #500 SEEK (0.12.110) raises it to 37: a scan's `page_order.seek`, which
///   every Runtime before it refuses at its kernel's reader of `page_order`; a pack without it
///   keeps its revision, so [3, 37]. Workflow #482 K1-S1 (0.12.111) raises it to 38: a select
///   step's `others`, which every Runtime before it refuses at its declaration gate
///   (`UnknownField` at `/operations/<i>/select/others`); a pack without it keeps its revision,
///   so [3, 38]. Workflow #482 K1-L and 6b (0.12.112) raise it to 39: a list reading's
///   `passed_over_fact_key` and `on_unresolved`, which every Runtime before it refuses at its
///   declaration gate (`UnknownField` at `/operations/<i>/read_list/<member>`); and Workflow #482
///   K1-S2 (0.12.112) joins the same revision: a select step's `on_empty.passed_over_key` and a
///   mapping's `uncertain`, refused there too (`UnknownField` at
///   `…/select/on_empty/passed_over_key` and at `/scheduling_outcome/mappings/<j>/uncertain`); a
///   pack without any of them keeps its revision, so [3, 39]. Workflow #482 LOOP-EMPTY (0.12.112)
///   raises it to 40: a loop's select `first` that declares `on_empty`, which every Runtime before
///   it refuses at admission (`contained_task_linear_invalid`, `reason=loop_select_on_empty`); a
///   pack without one keeps its revision, so [3, 40]. Workflow #479 APP-SYS (0.12.116) raises it
///   to 41: a game root's `applications.json` whose server writes `system_application_ids`, which
///   every Runtime before it reads as if the member were not there (its idle action compares the
///   instance's application with the server's `application_id` alone); a table without it keeps
///   its revision, so [3, 41]. #479 PERSON (the same release) shares revision 41: the word
///   `person_required` of an `interrupts.json` entry's `result`, which every Runtime before it
///   refuses as `malformed`; a root without it keeps its revision. The drag within a sought page
///   raises it to 42: a seek's `within_page`, which every Runtime before it refuses at its
///   kernel's reader of `seek`; a pack without it keeps its revision. OCR-BAND is of the same 42:
///   a shared read's `lines.band_height`, which every Runtime before it refuses at its declaration
///   gate (`UnknownField` at `…/shared_ocr/lines/band_height`); lines without it keep their
///   revision, so [3, 42]. LINEAR-IDENTITY raises it to 43: a select step's own `expect_identity`
///   in a `linear_steps` package, which every Runtime before it refuses at admission
///   (`contained_task_linear_invalid`, `reason=expect_identity`); a pack without it keeps its
///   revision, so [3, 43]. MAINT-HOLD raises it to 44: the word `maintenance` of an
///   `interrupts.json` entry's `result`, which every Runtime before it refuses as `malformed`; a
///   root without it keeps its revision, so [3, 44]. LINEAR-AGAIN raises it to 45: a
///   `linear_steps` task's `again`, which every Runtime before it refuses at its declaration gate
///   (`UnknownField` at `/again`); a pack without it keeps its revision, so [3, 45]. READ-LOUD
///   raises it to 46: the word `warn` of a list reading's `on_unresolved`, which every Runtime
///   before it refuses at its declaration gate (`InvalidValue`), and a field list's
///   `on_unresolved`, refused there too (`UnknownField` at `/field_lists/<i>/on_unresolved`); a
///   pack without them keeps its revision, so [3, 46]. Workflow #501 S3 raises it to 47: a
///   `linear_steps` operation's `external`, an external step, which every Runtime before it
///   refuses at its declaration gate (`UnknownField` at `/operations/<i>/external`); a pack
///   without it keeps its revision, so [3, 47]. An OCR region between two templates raises it to
///   48: the `mode` `between_templates` of an OCR target's region, which every Runtime before it
///   refuses at its declaration gate (`InvalidValue` at `/ocr_targets/<i>/region/mode`); a pack
///   without it keeps its revision, so [3, 48]. Workflow #522 S4b raises it to 49: a box's
///   `display_anchor` on a recognition target or its colour check, which every Runtime before it
///   refuses at its declaration gate (`UnknownField` at the member); a pack without it keeps its
///   revision, so [3, 49]. Workflow #463 SELECT-STAY raises it to 50: a `linear_steps` select step
///   whose destination is its own page, which every Runtime before it refuses at admission
///   (`contained_task_linear_invalid`, `reason=to_equals_from`); a pack without it keeps its
///   revision, so [3, 50]. Workflow #522 S4d raises it to 51: an input's own `display_anchor` on a
///   click and a recognition target's `click_display_anchor`, which every Runtime before it refuses
///   at its declaration gate (`UnknownField` at the member); a pack without them keeps its
///   revision, so [3, 51]. A drag's pause written as a range (0.12.180) raises it to 52: a scan's
///   drag whose `pause_ms` is `{min_ms, max_ms}`, which every Runtime before it refuses at its
///   kernel's reader of the drag; a pause written as a whole number keeps its revision, so
///   [3, 52]. Realtime S1 (0.12.181) raises it to 53: a game root's `realtime.json`, which every
///   installer before it refuses as a member no layout knows; a root without it keeps its
///   revision, so [3, 53]. Workflow #522 BOOK-B2 (0.12.182) raises it to 54: a task's
///   `resource_bookings`, which every Runtime before it refuses at its declaration gate
///   (`UnknownField` at `/resource_bookings`); a pack without it keeps its revision, so [3, 54].
///   Workflow #522 S4e (0.12.183) raises it to 55: a candidate layout's `display_anchor`, which
///   every Runtime before it refuses at its declaration gate (`UnknownField` at the member); a pack
///   without it keeps its revision, so [3, 55].
///   Workflow #522 C2a (0.12.183) raises it to 56 (55 is another slice's): a game root's
///   `display-calibration.json`, which every installer before it refuses as a member no layout
///   knows; a root without it keeps its revision, so [3, 56].
///   The owner's direction of 12-25 (0.12.185) raises it to 57: the member `unknown_screen` of a
///   game root's `interrupts.json`, which every Runtime before it refuses as `malformed`; a root
///   without it keeps its revision, so [3, 57].
///   The coordinator's rulings of 12-26 raise it to 58: the member `share` of a color probe, which
///   every Runtime before it refuses at its declaration gate (`UnknownField` at
///   `/color_probes/<i>/share`); a pack without it keeps its revision, so [3, 58]. Workflow #526
///   standby raises it to 59: the use `standby` of a `bundle.json` maintenance entry, for which an
///   earlier Runtime refuses the whole game root (`malformed`); a bundle without it keeps its
///   revision, so [3, 59]. 0.12.206 raises it to 60: a `repeated_anchor` layout's
///   `instance_suppress_iou_milli`, which every Runtime before it refuses at its declaration gate
///   (`UnknownField` at `/candidate_layouts/<i>/instance_suppress_iou_milli`); a pack without it
///   keeps its revision, so [3, 60].
/// - `runtime-client` [2, 2]: request v4, receipt v2; requests v1 to v3 are refused. Workflow
///   #429 R-0 (0.12.30, register §1.213) raises `max` to 3: the workbench's request kinds and
///   members; every revision-2 request is still answered as before, so [2, 3]. Workflow #429
///   R-7a (0.12.35, register §1.233) raises `max` to 4: the player hold's request kinds, results
///   and members; R-7a fills none and still answers every revision-2 and revision-3 request as
///   before, so [2, 4]. Workflow #429 R-0b (0.12.36, register §1.238) raises `min` to 3: it fills
///   the status member `RuntimeInstanceStatus.activity`, which a revision-2 reader refuses (the
///   status denies unknown members), so [3, 4]. Workflow #432 AGT-1b (0.12.37, register §1.246)
///   raises `max` to 5: the request kind `AgentWakeTest`, its result and the status member
///   `agent_wake`, which is absent with no `agent_wake` section; every earlier request is answered
///   as before, so [3, 5]. Workflow #407 PERF-READ (0.12.41, register §1.280) raises `max` to 6:
///   the `PerformanceStatus` answer's members `memory` and `vision`, which a reader whose `max` is
///   below 6 refuses (the status denies unknown members); no request changes and every earlier
///   request is answered as before, so [3, 6]. Workflow #428 S168-LB1a (0.12.55, register §1.309,
///   §1.311) raises `max` to 7: an `InstanceFactSnapshot` view with a record list of 257 to 1024
///   rows, the request's optional `key_prefix` and the answer's optional `records_total`; a
///   request without the member is answered as before, so [3, 7]. Workflow #434 LAB-6S1a
///   (0.12.58, register §1.287, "Slice LAB-6S1a") raises `max` to 8: the optional `initiator` of
///   `BindChannel`, `ChannelBound` and the receipt; a client of 3 to 7 neither sends nor receives
///   it, so [3, 8]. Workflow #463 V3 (0.12.61, register §1.383) raises `max` to 9: the request
///   kinds `GoalView` and `EditGoal` with their results; every earlier request is answered as
///   before and no answer of an earlier kind changes, so [3, 9]. Workflow #437 G1 fix round 2
///   (0.12.67, register §1.433) raises `max` to 10: the status member `device_held`, which a
///   reader whose `max` is below 10 refuses (the status denies unknown members); no installation
///   can fill it while the load refuses every device group of several, so `min` stays: [3, 10].
///   Workflow #463 S3-8 (0.12.68, register §1.444) raises `max` to 11: the request member
///   `ContainedTaskRequest.variables`, which a Runtime of 10 or lower cannot decode; a request
///   without it serializes and is answered as before and no answer changes, so [3, 11]. #480
///   PG-2c (0.12.73, register §1.472) raises `max` to 12: the request member
///   `PauseScheduling.pause_mode`, which a Runtime of 11 or lower cannot decode and whose absence
///   is `stand`, and the instance pause's status members `pause_mode` and `in_the_way`, which a
///   reader of 11 or lower refuses and no Runtime of 0.12.73 answers, so `min` stays: [3, 12].
///   #480 PG-2e (0.12.75, register §1.485) raises `min` to 12: the Runtime answers both status
///   members for every instance pause, which a reader below 12 refuses and which the Runtime
///   cannot withhold from one (it cannot tell a client's revision), so [12, 12]. #479 F-3b fix
///   round 1 (0.12.75, register §1.487) raises `max` to 13: an observation's projection frame
///   reduced from a display within a pixel of its base's shape, which a client library of 12 or
///   lower judges invalid; no request changes and `min` stays, so [12, 13]. Workflow #479 F-3a
///   (0.12.75, register §1.486) joins revision 13: the value `acib_screen_capture` of
///   `RuntimeCaptureBackend`, which a reader of 12 or lower refuses and only a configured iOS
///   handset's observation carries; the range stays [12, 13]. Workflow #489 AVAIL-1 (0.12.76,
///   register §1.493) raises `max` to 14: the status member `RuntimeInstanceStatus.unavailable`,
///   which a reader of 13 or lower refuses, so (fix round 1) this build's Runtime answers it for no
///   instance and `min` stays until the release that answers it, so [12, 14]. Workflow #455 RR4b-1
///   (0.12.104, register §1.557) raises `max` to 15: the request kind `GoalPageView` with its
///   result, which no client of 14 sends; every earlier request is answered as before, `GoalView`
///   byte for byte, so [12, 15]. Workflow #455 RR4b-2 (0.12.105, register §1.562) and Workflow
///   #503 FACT-P (0.12.105, register §1.563) raise `max` to 16 together: the parts `needs`,
///   `items` and `lines` of `GoalPageView`, which no client of 15 sends, and the request member
///   `InstanceFactSnapshot.page` with the answer's `page`, which only a request with the member
///   gets; every part and every request of 15 is answered byte for byte as before, so [12, 16].
///   Workflow #482 T (0.12.110) raises `max` to 17: the request member
///   `ContainedTaskRequest.prerequisite_paths`, which only a direct run given paths sends; a
///   request without it is byte for byte that of 16, so [12, 17]. Workflow #511 HOSTDESK-1
///   (0.12.114) raises `max` to 18: the status member `emulator_host`, which a reader of 17 or
///   lower refuses, so the Runtime answers it on no connection bound to `ui` (the console gets
///   every answer as before) and `min` stays: [12, 18]. HOSTDESK-2 (the same release, before 18
///   was first released) changes the member's shape in place and keeps the range. #479 PERSON fix
///   round 1 (0.12.116) raises `max` to 19: the request member `ResumeScheduling.person_dealt_with`,
///   which only a person's resume with the word sends; a request without it is byte for byte that
///   of 18 and answered as before, so [12, 19]. Workflow #512 (0.12.130) raises `max` to 20: the
///   query member `EventQuery.policy_task_prefix`, which only a read by a task prefix sends; a
///   query without it is byte for byte that of 19 and answered as before, so [12, 20]. Workflow
///   #513 B1-1a (0.12.131) raises `max` to 21: the request kind `ApplyInstanceChange` with its
///   result, which no client of 20 sends; every earlier request is answered as before, so
///   [12, 21]. Workflow #513 A3 and Workflow #392 (0.12.137) raise `max` to 22 together: the agent
///   dispatcher's request kinds `StartAgentSession`, `ResumeAgentSession`, `AgentSessionStatus`
///   and `RecordAgentResponse` and their results are removed, which no client sends; the page
///   request member `with_sampling`, which only a page asking for its effect intents' sampling
///   evidence sends (a page without it is byte for byte that of 21, its answer too), and the
///   request kind `DisplayRuleView` with its result, which no client of 21 sends, are added; every
///   other request is answered as before, so [12, 22]. POOL-VIEW raises `max` to 23: the request
///   kind `PoolView` with its result, which no client of 22 sends; every earlier request is
///   answered as before, so [12, 23]. HOLD-WAIT raises `max` to 24: the same word `quiet_or_lift`
///   asks no run to stop and `PauseScheduling.drain_timeout_ms` is taken up to 3 600 000; no word
///   or member changes, so [12, 24]. FGBG-1 raises `max` to 25 and `min` to 18: the status member
///   `emulator_host.pending_move`, answered on no connection bound to `ui`, and `emulator_host`
///   answered on those connections too in revision 18's shape, which a reader of 17 or lower
///   refuses and which the Runtime cannot withhold from one (it cannot tell a client's revision),
///   so [18, 25]. LIFECYCLE-PHASE raises `max` to 26: the page request member
///   `with_lifecycle_phase`, which only a page asking for its lifecycle records' phases sends (a
///   page without it is byte for byte that of 25, its answer too), so [18, 26]. FACT-PREFIX raises
///   `max` to 27: the request member `RuntimeFactSnapshot.key_prefixes` with the answer member
///   `records_total`, which only a read by key prefixes sends and gets (a read without it is byte
///   for byte that of 26, its answer too), so [18, 27]. PAUSE-EXPIRY raises `max` to 28: the
///   request member `PauseScheduling.expires_at_unix_ms`, which only a tool's instance hold with a
///   deadline sends (a request without it is byte for byte that of 27), and the status member
///   `InstancePauseState.expires_at_unix_ms`, answered on no connection bound to `ui`, so [18, 28].
///   Workflow #515 INSTANCE-FACTS raises `max` to 29: each instance's parameter rows are a runtime
///   fact of their own, `config.parameters.instance.<instance id>`, in place of the one
///   `config.parameters.instance` (recorded empty at the first start), the rows themselves as they
///   were; no request or answer shape changes, so `min` stays: [18, 29]. Workflow #515 ACIPB-WIRE
///   raises `max` to 30: the value `acipb` of `RuntimeCaptureBackend`, which only an observation of
///   an instance whose capture is `acipb` carries and a reader of 29 or lower refuses; no request
///   changes, so `min` stays: [18, 30]. Workflow #515 FOCUS-READ raises `max` to 31: the request
///   kind `ForegroundView` with its result `ForegroundViewed`, which no client of 30 sends; every
///   earlier request is answered as before, so `min` stays: [18, 31]. Workflow #515 NAMED-TAP
///   shares revision 31: the optional request member `Input.named_application_id`, which only a
///   plain tap that names a package sends. Workflow #468 S4b raises `max` to 32: the request kind
///   `QueryRuns` with its result `RunsQueried`, which no client of 31 sends; every earlier request
///   is answered as before, so `min` stays: [18, 32]. Realtime S2 raises `max` to 33: the request
///   kind `RealtimeControl` with its result `RealtimeControlled`, which no client of 32 sends; every
///   earlier request is answered as before, so `min` stays: [18, 33]. The console's live view, S0,
///   raises `max` to 34: the request kinds `OpenLiveView`, `RenewLiveView`, `CloseLiveView` and
///   `LiveViewStatus` with their results, which no client of 33 sends; every earlier request is
///   answered as before, so `min` stays: [18, 34]. Realtime S3 raises `max` to 35: a realtime
///   takeover's judgement in `RealtimeControlled`'s answer and a failed `RealtimeControl` receipt
///   that carries it, which only the kind of 33 gets and no client of 33 or 34 sends; every earlier
///   request is answered as before, so `min` stays: [18, 35]. A pause lifted by hand raises `max`
///   to 36: the request kind `LiftTaskPause` with its result `TaskPauseLifted`, which no client of
///   35 sends; every earlier request is answered as before, so `min` stays: [18, 36]. 0.12.185 (the
///   coordinator's rulings of 12-25 on the foreground gate) raises `max` to 37: the request member
///   `Input.named_application_id` is removed, and an `Input` that carries it does not decode; every
///   request without it is byte for byte that of 36 and answered as before, so `min` stays:
///   [18, 37]. Workflow #501 E1 (0.12.190) raises `max` to 38: `ApplyInstanceChange` answers the
///   kind `external_runners` for a file that differs in that section alone, which no client of 37
///   sends; every other request is answered as before, so `min` stays: [18, 38]. Workflow #522
///   BOOK-B5-1 (0.12.192) raises `max` to 39: the request member `PoolView.with_book` with the
///   answer's `book_in_use` and `book`, which only a view that asks for the book sends and gets; every
///   request without it is byte for byte that of 38 and answered as before, so `min` stays: [18, 39].
///   External runners E4 (0.12.192) raises `max` to 40: the request member
///   `ApplyInstanceChange.with_paused_tasks` with the answer's `paused_tasks`, which only an apply that
///   asks for the tasks still paused sends and gets; every request without it is byte for byte that of
///   39 and answered as before, so `min` stays: [18, 40]. Workflow #522 BOOK-B5-3 (0.12.193) raises
///   `max` to 41: the request member `GoalPageView.with_book` with the member `booked_pools` of the
///   row `set`, which only a page that asks for the book sends and gets; every request without it is
///   byte for byte that of 40 and answered as before, so `min` stays: [18, 41]. The press in one
///   action (0.12.195) raises `max` to 42: the action `press` of `RealtimeControl` with the answer's
///   `agent_press`, which no client of 41 sends or gets; every other action and its answer are byte for
///   byte those of 41, so `min` stays: [18, 42]. The record of the ledger's background check (0.12.196)
///   raises `max` to 43: the request member `PerformanceStatus.with_ledger_check` with the answer's
///   `ledger_check`, which only a request that asks for it sends and gets; every request without it is
///   byte for byte that of 42 and answered as before, so `min` stays: [18, 43]. A realtime takeover
///   handed over (0.12.196) raises `max` to 44: the action `hand_over` of `RealtimeControl` with the
///   answer's `run_out`, which no client of 43 sends or gets; every other action and its answer are
///   byte for byte those of 43, so `min` stays: [18, 44]. Four reads of a client (0.12.198) raise `max`
///   to 45: `DisplayRuleView.frame_id` with the answer's `frame_rotation`, and
///   `ScheduleExplanation.with_paused_tasks` with the answer's `paused_tasks`, which only a request
///   that asks sends and gets, `until_unix_ms` of a live view that follows a run, a member of revision
///   34, and the run and the frame a live view's slot names; every request without them is byte for
///   byte that of 44 and answered as before, so `min` stays: [18, 45]. An emulator renumbered (0.12.200)
///   raises `max` to 46: the request member `ApplyInstanceChange.with_device` with the answer's
///   `device`, which only a request that asks sends and gets; every request without it is byte for byte
///   that of 45 and answered as before, so `min` stays: [18, 46]. Read-only device windows raise
///   `max` to 47: `OpenLiveView.request.window_for` asks for video on demand. The ordinary preview
///   omits it and all four answers keep their shapes, so `min` stays: [18, 47]. Explicit control of
///   a device window adds `LiveViewControl` and `LiveViewControlled` only for clients asking for
///   control, so `max` rises to 48 and `min` stays: [18, 48]. A console can ask for pause
///   deadlines with `Status.with_pause_expiry`; earlier reads stay the same: [18, 49].
///   Only a Status with `with_handset_bindings` gets the handset registry: [18, 50].
///   A conditional handset change adds only `ApplyInstanceChange.expected_binding`: [18, 51].
///   Only `expected_group_binding` asks to change an entire named group: [18, 52].
///   Only a Status with `with_standby` gets how the instances' standby stands: [18, 53].
///   Only `OpenLiveView.request.ios_window` opens an iPhone's window, without video; 53 is
///   another slice's: [18, 54].
///   Only a `StartReport` with `with_timings` gets how long the start took (53 and 54 are other
///   slices'): [18, 55].
///   Only a client of 56 sends `LedgerHold` and `LedgerHoldView`: [18, 56].
///   Only a console of 57 sends the actions `take_over_video`, `press` and `presence`: [18, 57].
///   Only a client of 58 sends `ReclaimedRuns` and `QueryRuns.with_reclaimed`: [18, 58].
/// - `runtime-outcomes` [1, 1]: the new interface of model-378 §10.
/// - `external-proxy` [1, 1] (Workflow #501 P1, contracts/external-proxy.md): the line protocol
///   between the Runtime and an external runner over its standard streams, a negotiation the
///   handshake's `protocol` checks at each run; a component that does not declare it is taken as
///   [0, 0].
const V0120: &[(&str, [u64; 2])] = &[
    ("actingd-config", [5, 87]),
    ("external-proxy", [1, 1]),
    ("install-control", [0, 0]),
    ("install-selection", [0, 0]),
    ("ledger", [3, 22]),
    ("package", [3, 60]),
    ("runtime-client", [18, 58]),
    ("runtime-outcomes", [1, 1]),
];

#[test]
fn the_runtime_declares_each_v0120_interface_revision_once() {
    let declaration = read_declaration();
    assert_eq!(
        declaration
            .get("schema_version")
            .and_then(serde_json::Value::as_str),
        Some(SCHEMA_VERSION),
        "{DECLARATION}: schema_version"
    );
    let speaks = declaration
        .get("speaks")
        .and_then(serde_json::Value::as_object)
        .unwrap_or_else(|| panic!("{DECLARATION}: `speaks` is an object"));
    let declared = speaks
        .iter()
        .map(|(name, range)| {
            let range = range
                .as_array()
                .and_then(|range| match range.as_slice() {
                    [min, max] => Some([min.as_u64()?, max.as_u64()?]),
                    _ => None,
                })
                .unwrap_or_else(|| panic!("{DECLARATION}: speaks.{name} is [min, max]"));
            (name.as_str(), range)
        })
        .collect::<Vec<_>>();
    let mut required = V0120.to_vec();
    required.sort_unstable();
    let mut declared = declared;
    declared.sort_unstable();
    assert_eq!(
        declared, required,
        "{DECLARATION} declares the v0.12.0 revisions of order-v012 §3.6 and register §6"
    );
}

#[test]
fn the_exact_sha_build_validates_every_declared_interface() {
    let workflow = fs::read_to_string(workspace_root().join(BUILD_WORKFLOW))
        .unwrap_or_else(|error| panic!("read {BUILD_WORKFLOW}: {error}"));
    // The validator is the one-line `foreach ($name in @('…', …))` that follows the line
    // reading the declaration (`$interfacesPath`).
    let validated = workflow
        .lines()
        .skip_while(|line| !line.contains("$interfacesPath = "))
        .find(|line| line.trim_start().starts_with("foreach ($name in @("))
        .unwrap_or_else(|| {
            panic!("{BUILD_WORKFLOW}: no validator loop after the declaration is read")
        })
        .split('\'')
        .skip(1)
        .step_by(2)
        .map(str::to_owned)
        .collect::<BTreeSet<_>>();
    let declared = read_declaration()
        .get("speaks")
        .and_then(serde_json::Value::as_object)
        .map(|speaks| speaks.keys().cloned().collect::<BTreeSet<_>>())
        .unwrap_or_default();
    let required = V0120
        .iter()
        .map(|(name, _)| (*name).to_owned())
        .collect::<BTreeSet<_>>();
    assert_eq!(
        validated, required,
        "{BUILD_WORKFLOW} validates every v0.12.0 interface (model-378 §10: runtime-outcomes joins the loop)"
    );
    assert_eq!(
        validated, declared,
        "{BUILD_WORKFLOW} validates exactly the interfaces {DECLARATION} names"
    );
}

fn read_declaration() -> serde_json::Value {
    let path = workspace_root().join(DECLARATION);
    let text = fs::read_to_string(&path)
        .unwrap_or_else(|error| panic!("read {}: {error}", path.display()));
    serde_json::from_str(&text).unwrap_or_else(|error| panic!("parse {DECLARATION}: {error}"))
}

fn workspace_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(Path::parent)
        .expect("the architecture tool sits two levels below the workspace root")
        .to_path_buf()
}

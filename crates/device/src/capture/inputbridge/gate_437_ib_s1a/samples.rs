// SPDX-License-Identifier: AGPL-3.0-only

// Workflow #437 InputBridge S1a: the gate's samples, made from the bytes six phones printed
// (the coordinator's rulings of 12-06, 19 and 31). Replaced before they came here: the boot
// ids, the descriptor, the touchscreen's name, every clock reading and wall time, the policy's
// digest and the prefix of its schema (example-), the snapshots, the cgroup's directory, the
// uids, a class name of the module and every package (com.example.app); a session answer's id
// is the placeholder @ID@, which a test sets to its request's. Everything else is as the phones
// printed it, each line ending with CRLF as they do. No phone is named: the six are handset 1
// to 6.

/// The policy, the controlled root's and the touch channel's status answers of six phones, as
/// each printed them (its line and CRLF), all three passing the open's self-check.
pub(super) const HANDSETS: [[&str; 3]; 6] = [
    [
        concat!(
            r#"{"inventory_update":{"trigger":"PROPERTY_SOURCE_EPOCH_CHANGED","result":"SUCCESS","sequence":1,"last_attempt_wall_ms":1000000000000,"error":null,"last_success_sequence":1,"last_success_generation":34,"last_success_wall_ms":1000000000000,"last_failure_sequence":null,"last_failure_wall_ms":null,"last_failure_error":null},"schema":"example-ordinary-policy-status\/2","state":"ACTIVE","effective_projection_active":true,"process_selector_enabled":true,"transition_generation":32,"policy_generation":34,"boot_id":"neutral-boot-id","classifier_snapshot_sha256":"0000000000000000000000000000000000000000000000000000000000000000","surfaces":[{"surface":"CLASSIFIER","known":true,"state":2,"generation":34,"selector":true,"notification_complete":true},{"surface":"NATIVE_PROPERTY","known":true,"state":2,"generation":34,"selector":true,"notification_complete":true},{"surface":"SETTINGS_PROVIDER","known":true,"state":2,"generation":34,"selector":true,"notification_complete":true},{"surface":"ACCESSIBILITY_MANAGER","known":true,"state":2,"generation":34,"selector":true,"notification_complete":true},{"surface":"USB","known":true,"state":2,"generation":34,"selector":true,"notification_complete":true},{"surface":"INPUT","known":true,"state":2,"generation":34,"selector":true,"notification_complete":true},{"surface":"PROCESS_SELECTOR","known":true,"state":2,"generation":34,"selector":true,"notification_complete":true},{"surface":"CACHE","known":true,"state":2,"generation":34,"selector":true,"notification_complete":true}],"control_roles":[],"warnings":["stale prior-boot journal requires fresh BOOT_OFF cleanup committed=[CLASSIFIER, NATIVE_PROPERTY, SETTINGS_PROVIDER, ACCESSIBILITY_MANAGER, USB, INPUT, PROCESS_SELECTOR, CACHE]"],"secondary_errors":[],"input_parameter_source":"caller_payload_or_original_platform_event","input_precision_source":"current_touchscreen_mapper","input_snapshot":"idle@0@0","input_snapshot_failure":null,"first_error":null,"failed_participant":null,"committed_surfaces":[],"quarantined_journal_read_failed":false,"quarantined_journal_write_failed":false}"#,
            "\r\n"
        ),
        concat!(
            r#"{"schema":"inputbridge-adb-root-status/1","status":"OFF","boot_id":"neutral-boot-id","enabled":false,"cgroup_root":"/sys/fs/cgroup/neutral_adb_root","active_grant_leaves":0,"active_cgroup_tasks":0,"ksu_driver_supported":true,"ksu_adb_root_feature":0,"unscoped_shell_root_granted":false,"touch_driver_query_ok":true,"grant_generation":11,"total_open_touch_sessions":0,"scoped_open_touch_sessions":0,"active_unrevoked_scoped_touch_sessions":0,"error":null}"#,
            "\r\n"
        ),
        concat!(
            r#"{"schema":"inputbridge-touch-status/2","status":"OK","bound":true,"suspended":false,"current_generation":11,"total_open_sessions":0,"scoped_open_sessions":0,"active_unrevoked_scoped_sessions":0,"hw_slot_mask":0,"sw_slot_mask":0,"hw_frame_open":0,"deferred_pending":0,"num_slots":10,"max_slots_cap":16,"device_max_slots":10,"profile_matched":true,"capability_mismatch_fail_closed":false,"active_owner_epoch":0,"current_owner_epoch":36,"current_layout_seq":11,"current_focus_seq":33,"display_calibrated":true,"display_width":2400,"display_height":1080,"display_rotation":1,"sw_shield_active":true,"hw_shadow_slot_mask":0,"hw_shadow_frame_open":0,"hw_shadow_all_slots_lifted_at_complete_syn":true,"blackout_fsm_state":"ON","power_key_intercept_enabled":true,"l2_draining_slot_mask":0,"l4_quarantined":false,"first_error_code":0,"last_secondary_error_code":0,"secondary_error_count":0,"aborted_gesture_count":1,"last_abort_reason":"FOCUS_CHANGED","last_reject_reason":"ERANGE_COORD","rejected_admission_count":1,"kernel_rejected_admission_count":0,"frontend_rejected_admission_count":1,"kernel_last_reject_reason":"NONE","frontend_last_reject_reason":"ERANGE_COORD","abs_x_max":143999,"abs_y_max":319999,"touch_major_max":255,"width_major_max":100,"width_minor_max":100,"has_pressure":false,"hw_preemptions":0,"watchdog_releases":0,"error":null,"broker_quarantined":false,"broker_first_error":null,"broker_secondary_error_count":0,"broker_secondary_errors":[]}"#,
            "\r\n"
        ),
    ],
    [
        concat!(
            r#"{"inventory_update":{"trigger":"INPUT_DEVICE_CHANGED","result":"SUCCESS","sequence":1,"last_attempt_wall_ms":1000000000000,"error":null,"last_success_sequence":1,"last_success_generation":55,"last_success_wall_ms":1000000000000,"last_failure_sequence":null,"last_failure_wall_ms":null,"last_failure_error":null},"schema":"example-ordinary-policy-status\/2","state":"ACTIVE","effective_projection_active":true,"process_selector_enabled":true,"transition_generation":54,"policy_generation":55,"boot_id":"neutral-boot-id","classifier_snapshot_sha256":"0000000000000000000000000000000000000000000000000000000000000000","surfaces":[{"surface":"CLASSIFIER","known":true,"state":2,"generation":55,"selector":true,"notification_complete":true},{"surface":"NATIVE_PROPERTY","known":true,"state":2,"generation":55,"selector":true,"notification_complete":true},{"surface":"SETTINGS_PROVIDER","known":true,"state":2,"generation":55,"selector":true,"notification_complete":true},{"surface":"ACCESSIBILITY_MANAGER","known":true,"state":2,"generation":55,"selector":true,"notification_complete":true},{"surface":"USB","known":true,"state":2,"generation":55,"selector":true,"notification_complete":true},{"surface":"INPUT","known":true,"state":2,"generation":55,"selector":true,"notification_complete":true},{"surface":"PROCESS_SELECTOR","known":true,"state":2,"generation":55,"selector":true,"notification_complete":true},{"surface":"CACHE","known":true,"state":2,"generation":55,"selector":true,"notification_complete":true}],"control_roles":[],"warnings":["REATTACH_COMMITTED owner=913840 source_epoch=25","REATTACH_COMMITTED refreshed live classifier inventory"],"secondary_errors":[],"input_parameter_source":"caller_payload_or_original_platform_event","input_precision_source":"current_touchscreen_mapper","input_snapshot":"idle@0@0","input_snapshot_failure":null,"first_error":null,"failed_participant":null,"committed_surfaces":[],"quarantined_journal_read_failed":false,"quarantined_journal_write_failed":false}"#,
            "\r\n"
        ),
        concat!(
            r#"{"schema":"inputbridge-adb-root-status/1","status":"OFF","boot_id":"neutral-boot-id","enabled":false,"cgroup_root":"/sys/fs/cgroup/neutral_adb_root","active_grant_leaves":0,"active_cgroup_tasks":0,"ksu_driver_supported":true,"ksu_adb_root_feature":0,"unscoped_shell_root_granted":false,"touch_driver_query_ok":true,"grant_generation":21,"total_open_touch_sessions":0,"scoped_open_touch_sessions":0,"active_unrevoked_scoped_touch_sessions":0,"error":null}"#,
            "\r\n"
        ),
        concat!(
            r#"{"schema":"inputbridge-touch-status/2","status":"OK","bound":true,"suspended":false,"current_generation":21,"total_open_sessions":0,"scoped_open_sessions":0,"active_unrevoked_scoped_sessions":0,"hw_slot_mask":0,"sw_slot_mask":0,"hw_frame_open":0,"deferred_pending":0,"num_slots":10,"max_slots_cap":16,"device_max_slots":10,"profile_matched":true,"capability_mismatch_fail_closed":false,"active_owner_epoch":0,"current_owner_epoch":43,"current_layout_seq":18,"current_focus_seq":52,"display_calibrated":true,"display_width":2400,"display_height":1080,"display_rotation":1,"sw_shield_active":true,"hw_shadow_slot_mask":0,"hw_shadow_frame_open":0,"hw_shadow_all_slots_lifted_at_complete_syn":true,"blackout_fsm_state":"ON","power_key_intercept_enabled":true,"l2_draining_slot_mask":0,"l4_quarantined":false,"first_error_code":0,"last_secondary_error_code":0,"secondary_error_count":0,"aborted_gesture_count":0,"last_abort_reason":"NONE","last_reject_reason":"ERANGE_COORD","rejected_admission_count":2,"kernel_rejected_admission_count":0,"frontend_rejected_admission_count":2,"kernel_last_reject_reason":"NONE","frontend_last_reject_reason":"ERANGE_COORD","abs_x_max":143999,"abs_y_max":319999,"touch_major_max":255,"width_major_max":100,"width_minor_max":100,"has_pressure":false,"hw_preemptions":0,"watchdog_releases":0,"error":null,"broker_quarantined":false,"broker_first_error":null,"broker_secondary_error_count":0,"broker_secondary_errors":[]}"#,
            "\r\n"
        ),
    ],
    [
        concat!(
            r#"{"inventory_update":{"trigger":"CHILD_REGISTERED","result":"SUCCESS","sequence":8,"last_attempt_wall_ms":1000000000000,"error":null,"last_success_sequence":8,"last_success_generation":34,"last_success_wall_ms":1000000000000,"last_failure_sequence":null,"last_failure_wall_ms":null,"last_failure_error":null},"schema":"example-ordinary-policy-status\/2","state":"ACTIVE","effective_projection_active":true,"process_selector_enabled":true,"transition_generation":32,"policy_generation":34,"boot_id":"neutral-boot-id","classifier_snapshot_sha256":"0000000000000000000000000000000000000000000000000000000000000000","surfaces":[{"surface":"CLASSIFIER","known":true,"state":2,"generation":34,"selector":true,"notification_complete":true},{"surface":"NATIVE_PROPERTY","known":true,"state":2,"generation":34,"selector":true,"notification_complete":true},{"surface":"SETTINGS_PROVIDER","known":true,"state":2,"generation":34,"selector":true,"notification_complete":true},{"surface":"ACCESSIBILITY_MANAGER","known":true,"state":2,"generation":34,"selector":true,"notification_complete":true},{"surface":"USB","known":true,"state":2,"generation":34,"selector":true,"notification_complete":true},{"surface":"INPUT","known":true,"state":2,"generation":34,"selector":true,"notification_complete":true},{"surface":"PROCESS_SELECTOR","known":true,"state":2,"generation":34,"selector":true,"notification_complete":true},{"surface":"CACHE","known":true,"state":2,"generation":34,"selector":true,"notification_complete":true}],"control_roles":[],"warnings":["stale prior-boot journal requires fresh BOOT_OFF cleanup"],"secondary_errors":[],"input_parameter_source":"caller_payload_or_original_platform_event","input_precision_source":"current_touchscreen_mapper","input_snapshot":"idle@0@0","input_snapshot_failure":null,"first_error":null,"failed_participant":null,"committed_surfaces":[],"quarantined_journal_read_failed":false,"quarantined_journal_write_failed":false}"#,
            "\r\n"
        ),
        concat!(
            r#"{"schema":"inputbridge-adb-root-status/1","status":"OFF","boot_id":"neutral-boot-id","enabled":false,"cgroup_root":"/sys/fs/cgroup/neutral_adb_root","active_grant_leaves":0,"active_cgroup_tasks":0,"ksu_driver_supported":true,"ksu_adb_root_feature":0,"unscoped_shell_root_granted":false,"touch_driver_query_ok":true,"grant_generation":16,"total_open_touch_sessions":0,"scoped_open_touch_sessions":0,"active_unrevoked_scoped_touch_sessions":0,"error":null}"#,
            "\r\n"
        ),
        concat!(
            r#"{"schema":"inputbridge-touch-status/2","status":"OK","bound":true,"suspended":false,"current_generation":16,"total_open_sessions":0,"scoped_open_sessions":0,"active_unrevoked_scoped_sessions":0,"hw_slot_mask":0,"sw_slot_mask":0,"hw_frame_open":0,"deferred_pending":0,"num_slots":10,"max_slots_cap":16,"device_max_slots":10,"profile_matched":true,"capability_mismatch_fail_closed":false,"active_owner_epoch":0,"current_owner_epoch":22,"current_layout_seq":5,"current_focus_seq":37,"display_calibrated":true,"display_width":2800,"display_height":1272,"display_rotation":1,"sw_shield_active":true,"hw_shadow_slot_mask":0,"hw_shadow_frame_open":0,"hw_shadow_all_slots_lifted_at_complete_syn":true,"blackout_fsm_state":"ON","power_key_intercept_enabled":true,"l2_draining_slot_mask":0,"l4_quarantined":false,"first_error_code":0,"last_secondary_error_code":0,"secondary_error_count":0,"aborted_gesture_count":0,"last_abort_reason":"NONE","last_reject_reason":"NONE","rejected_admission_count":0,"kernel_rejected_admission_count":0,"frontend_rejected_admission_count":0,"kernel_last_reject_reason":"NONE","frontend_last_reject_reason":"NONE","abs_x_max":20352,"abs_y_max":44800,"touch_major_max":255,"width_major_max":0,"width_minor_max":0,"has_pressure":false,"hw_preemptions":0,"watchdog_releases":0,"error":null,"broker_quarantined":false,"broker_first_error":null,"broker_secondary_error_count":0,"broker_secondary_errors":[]}"#,
            "\r\n"
        ),
    ],
    [
        concat!(
            r#"{"inventory_update":{"trigger":"CHILD_REGISTERED","result":"SUCCESS","sequence":1,"last_attempt_wall_ms":1000000000000,"error":null,"last_success_sequence":1,"last_success_generation":15,"last_success_wall_ms":1000000000000,"last_failure_sequence":null,"last_failure_wall_ms":null,"last_failure_error":null},"schema":"example-ordinary-policy-status\/2","state":"ACTIVE","effective_projection_active":true,"process_selector_enabled":true,"transition_generation":13,"policy_generation":15,"boot_id":"neutral-boot-id","classifier_snapshot_sha256":"0000000000000000000000000000000000000000000000000000000000000000","surfaces":[{"surface":"CLASSIFIER","known":true,"state":2,"generation":15,"selector":true,"notification_complete":true},{"surface":"NATIVE_PROPERTY","known":true,"state":2,"generation":15,"selector":true,"notification_complete":true},{"surface":"SETTINGS_PROVIDER","known":true,"state":2,"generation":15,"selector":true,"notification_complete":true},{"surface":"ACCESSIBILITY_MANAGER","known":true,"state":2,"generation":15,"selector":true,"notification_complete":true},{"surface":"USB","known":true,"state":2,"generation":15,"selector":true,"notification_complete":true},{"surface":"INPUT","known":true,"state":2,"generation":15,"selector":true,"notification_complete":true},{"surface":"PROCESS_SELECTOR","known":true,"state":2,"generation":15,"selector":true,"notification_complete":true},{"surface":"CACHE","known":true,"state":2,"generation":15,"selector":true,"notification_complete":true}],"control_roles":[],"warnings":["stale prior-boot journal requires fresh BOOT_OFF cleanup"],"secondary_errors":[],"input_parameter_source":"caller_payload_or_original_platform_event","input_precision_source":"current_touchscreen_mapper","input_snapshot":"idle@0@0","input_snapshot_failure":null,"first_error":null,"failed_participant":null,"committed_surfaces":[],"quarantined_journal_read_failed":false,"quarantined_journal_write_failed":false}"#,
            "\r\n"
        ),
        concat!(
            r#"{"schema":"inputbridge-adb-root-status/1","status":"OFF","boot_id":"neutral-boot-id","enabled":false,"cgroup_root":"/sys/fs/cgroup/neutral_adb_root","active_grant_leaves":0,"active_cgroup_tasks":0,"ksu_driver_supported":true,"ksu_adb_root_feature":0,"unscoped_shell_root_granted":false,"touch_driver_query_ok":true,"grant_generation":3,"total_open_touch_sessions":0,"scoped_open_touch_sessions":0,"active_unrevoked_scoped_touch_sessions":0,"error":null}"#,
            "\r\n"
        ),
        concat!(
            r#"{"schema":"inputbridge-touch-status/2","status":"OK","bound":true,"suspended":false,"current_generation":3,"total_open_sessions":0,"scoped_open_sessions":0,"active_unrevoked_scoped_sessions":0,"hw_slot_mask":0,"sw_slot_mask":0,"hw_frame_open":0,"deferred_pending":0,"num_slots":10,"max_slots_cap":16,"device_max_slots":10,"profile_matched":true,"capability_mismatch_fail_closed":false,"active_owner_epoch":0,"current_owner_epoch":12,"current_layout_seq":7,"current_focus_seq":26,"display_calibrated":true,"display_width":2412,"display_height":1080,"display_rotation":1,"sw_shield_active":true,"hw_shadow_slot_mask":0,"hw_shadow_frame_open":0,"hw_shadow_all_slots_lifted_at_complete_syn":true,"blackout_fsm_state":"ON","power_key_intercept_enabled":true,"l2_draining_slot_mask":0,"l4_quarantined":false,"first_error_code":0,"last_secondary_error_code":0,"secondary_error_count":0,"aborted_gesture_count":0,"last_abort_reason":"NONE","last_reject_reason":"NONE","rejected_admission_count":0,"kernel_rejected_admission_count":0,"frontend_rejected_admission_count":0,"kernel_last_reject_reason":"NONE","frontend_last_reject_reason":"NONE","abs_x_max":1080,"abs_y_max":2412,"touch_major_max":255,"width_major_max":0,"width_minor_max":0,"has_pressure":false,"hw_preemptions":0,"watchdog_releases":0,"error":null,"broker_quarantined":false,"broker_first_error":null,"broker_secondary_error_count":0,"broker_secondary_errors":[]}"#,
            "\r\n"
        ),
    ],
    [
        concat!(
            r#"{"inventory_update":{"trigger":"CHILD_REGISTERED","result":"SUCCESS","sequence":36,"last_attempt_wall_ms":1000000000000,"error":null,"last_success_sequence":36,"last_success_generation":73,"last_success_wall_ms":1000000000000,"last_failure_sequence":null,"last_failure_wall_ms":null,"last_failure_error":null},"schema":"example-ordinary-policy-status\/2","state":"ACTIVE","effective_projection_active":true,"process_selector_enabled":true,"transition_generation":71,"policy_generation":73,"boot_id":"neutral-boot-id","classifier_snapshot_sha256":"0000000000000000000000000000000000000000000000000000000000000000","surfaces":[{"surface":"CLASSIFIER","known":true,"state":2,"generation":73,"selector":true,"notification_complete":true},{"surface":"NATIVE_PROPERTY","known":true,"state":2,"generation":73,"selector":true,"notification_complete":true},{"surface":"SETTINGS_PROVIDER","known":true,"state":2,"generation":73,"selector":true,"notification_complete":true},{"surface":"ACCESSIBILITY_MANAGER","known":true,"state":2,"generation":73,"selector":true,"notification_complete":true},{"surface":"USB","known":true,"state":2,"generation":73,"selector":true,"notification_complete":true},{"surface":"INPUT","known":true,"state":2,"generation":73,"selector":true,"notification_complete":true},{"surface":"PROCESS_SELECTOR","known":true,"state":2,"generation":73,"selector":true,"notification_complete":true},{"surface":"CACHE","known":true,"state":2,"generation":73,"selector":true,"notification_complete":true}],"control_roles":[],"warnings":["stale prior-boot journal requires fresh BOOT_OFF cleanup"],"secondary_errors":[],"input_parameter_source":"caller_payload_or_original_platform_event","input_precision_source":"current_touchscreen_mapper","input_snapshot":"idle@0@0","input_snapshot_failure":null,"first_error":null,"failed_participant":null,"committed_surfaces":[],"quarantined_journal_read_failed":false,"quarantined_journal_write_failed":false}"#,
            "\r\n"
        ),
        concat!(
            r#"{"schema":"inputbridge-adb-root-status/1","status":"OFF","boot_id":"neutral-boot-id","enabled":false,"cgroup_root":"/sys/fs/cgroup/neutral_adb_root","active_grant_leaves":0,"active_cgroup_tasks":0,"ksu_driver_supported":true,"ksu_adb_root_feature":0,"unscoped_shell_root_granted":false,"touch_driver_query_ok":true,"grant_generation":19,"total_open_touch_sessions":0,"scoped_open_touch_sessions":0,"active_unrevoked_scoped_touch_sessions":0,"error":null}"#,
            "\r\n"
        ),
        concat!(
            r#"{"schema":"inputbridge-touch-status/2","status":"OK","bound":true,"suspended":false,"current_generation":19,"total_open_sessions":0,"scoped_open_sessions":0,"active_unrevoked_scoped_sessions":0,"hw_slot_mask":0,"sw_slot_mask":0,"hw_frame_open":0,"deferred_pending":0,"num_slots":10,"max_slots_cap":16,"device_max_slots":10,"profile_matched":true,"capability_mismatch_fail_closed":false,"active_owner_epoch":0,"current_owner_epoch":17,"current_layout_seq":9,"current_focus_seq":31,"display_calibrated":true,"display_width":2340,"display_height":1080,"display_rotation":1,"sw_shield_active":true,"hw_shadow_slot_mask":0,"hw_shadow_frame_open":0,"hw_shadow_all_slots_lifted_at_complete_syn":true,"blackout_fsm_state":"ON","power_key_intercept_enabled":true,"l2_draining_slot_mask":0,"l4_quarantined":false,"first_error_code":0,"last_secondary_error_code":0,"secondary_error_count":0,"aborted_gesture_count":0,"last_abort_reason":"NONE","last_reject_reason":"NONE","rejected_admission_count":0,"kernel_rejected_admission_count":0,"frontend_rejected_admission_count":0,"kernel_last_reject_reason":"NONE","frontend_last_reject_reason":"NONE","abs_x_max":4095,"abs_y_max":4095,"touch_major_max":255,"width_major_max":0,"width_minor_max":0,"has_pressure":false,"hw_preemptions":0,"watchdog_releases":0,"error":null,"broker_quarantined":false,"broker_first_error":null,"broker_secondary_error_count":0,"broker_secondary_errors":[]}"#,
            "\r\n"
        ),
    ],
    [
        concat!(
            r#"{"inventory_update":{"trigger":"PACKAGE_OR_USER","result":"SUCCESS","sequence":13,"last_attempt_wall_ms":1000000000000,"error":null,"last_success_sequence":13,"last_success_generation":37,"last_success_wall_ms":1000000000000,"last_failure_sequence":null,"last_failure_wall_ms":null,"last_failure_error":null},"schema":"example-ordinary-policy-status\/2","state":"ACTIVE","effective_projection_active":true,"process_selector_enabled":true,"transition_generation":35,"policy_generation":37,"boot_id":"neutral-boot-id","classifier_snapshot_sha256":"0000000000000000000000000000000000000000000000000000000000000000","surfaces":[{"surface":"CLASSIFIER","known":true,"state":2,"generation":37,"selector":true,"notification_complete":true},{"surface":"NATIVE_PROPERTY","known":true,"state":2,"generation":37,"selector":true,"notification_complete":true},{"surface":"SETTINGS_PROVIDER","known":true,"state":2,"generation":37,"selector":true,"notification_complete":true},{"surface":"ACCESSIBILITY_MANAGER","known":true,"state":2,"generation":37,"selector":true,"notification_complete":true},{"surface":"USB","known":true,"state":2,"generation":37,"selector":true,"notification_complete":true},{"surface":"INPUT","known":true,"state":2,"generation":37,"selector":true,"notification_complete":true},{"surface":"PROCESS_SELECTOR","known":true,"state":2,"generation":37,"selector":true,"notification_complete":true},{"surface":"CACHE","known":true,"state":2,"generation":37,"selector":true,"notification_complete":true}],"control_roles":[],"warnings":["stale prior-boot journal requires fresh BOOT_OFF cleanup"],"secondary_errors":[],"input_parameter_source":"caller_payload_or_original_platform_event","input_precision_source":"current_touchscreen_mapper","input_snapshot":"idle@0@0","input_snapshot_failure":null,"first_error":null,"failed_participant":null,"committed_surfaces":[],"quarantined_journal_read_failed":false,"quarantined_journal_write_failed":false}"#,
            "\r\n"
        ),
        concat!(
            r#"{"schema":"inputbridge-adb-root-status/1","status":"OFF","boot_id":"neutral-boot-id","enabled":false,"cgroup_root":"/sys/fs/cgroup/neutral_adb_root","active_grant_leaves":0,"active_cgroup_tasks":0,"ksu_driver_supported":true,"ksu_adb_root_feature":0,"unscoped_shell_root_granted":false,"touch_driver_query_ok":true,"grant_generation":17,"total_open_touch_sessions":0,"scoped_open_touch_sessions":0,"active_unrevoked_scoped_touch_sessions":0,"error":null}"#,
            "\r\n"
        ),
        concat!(
            r#"{"schema":"inputbridge-touch-status/2","status":"OK","bound":true,"suspended":false,"current_generation":17,"total_open_sessions":0,"scoped_open_sessions":0,"active_unrevoked_scoped_sessions":0,"hw_slot_mask":0,"sw_slot_mask":0,"hw_frame_open":0,"deferred_pending":0,"num_slots":10,"max_slots_cap":16,"device_max_slots":10,"profile_matched":true,"capability_mismatch_fail_closed":false,"active_owner_epoch":0,"current_owner_epoch":0,"current_layout_seq":6,"current_focus_seq":17,"display_calibrated":true,"display_width":1080,"display_height":2460,"display_rotation":0,"sw_shield_active":true,"hw_shadow_slot_mask":0,"hw_shadow_frame_open":0,"hw_shadow_all_slots_lifted_at_complete_syn":true,"blackout_fsm_state":"ON","power_key_intercept_enabled":true,"l2_draining_slot_mask":0,"l4_quarantined":false,"first_error_code":0,"last_secondary_error_code":0,"secondary_error_count":0,"aborted_gesture_count":0,"last_abort_reason":"NONE","last_reject_reason":"NONE","rejected_admission_count":0,"kernel_rejected_admission_count":0,"frontend_rejected_admission_count":0,"kernel_last_reject_reason":"NONE","frontend_last_reject_reason":"NONE","abs_x_max":10800,"abs_y_max":24600,"touch_major_max":255,"width_major_max":0,"width_minor_max":0,"has_pressure":true,"hw_preemptions":0,"watchdog_releases":0,"error":null,"broker_quarantined":false,"broker_first_error":null,"broker_secondary_error_count":0,"broker_secondary_errors":[]}"#,
            "\r\n"
        ),
    ],
];

// Workflow #515 ACIPB-T1A: the session's lines of the module's protocol version 2, as the phones
// printed them with their identifiers replaced (the coordinator's neutral copy of the samples): the
// touch device's name and descriptor, every package. A session answer's id is the placeholder @ID@,
// which the scripted session sets to its request's; the handshake's own id, __v2_init__, is the
// module's and stays. Each line ends with CRLF, as the phones' session lines do through adb (S1a's
// samples). The ping's and the capabilities' answers were the read-only channel's samples (no
// writer session's was sampled).
//
// Workflow #515 FREE-TOUCH: the module's touch is free (it binds nothing). No line of the free
// touch's firmware has been sampled on a phone yet: the lines below were rewritten from those
// samples by the text of the module's protocol of 2026-12-18 (its section 4.3), and are not the
// phones' own bytes. By that text every answer carries the thirteen members its protocol names
// (protocol_version, id, ok, code, request_disposition, session_state, connection_state,
// gesture_active, active_pointer_count, cleanup_attempted, cleanup_ok, first_error, error) and a
// success's own beside them, and none of a binding (no binding generation, no bound package or
// uid); a writer's session is ACTIVE from its handshake on; the hello and the capabilities list
// no bind or unbind; the refusals are of the module's current words. Line by line:
// - UNKNOWN_COMMAND, DOWN_LAYOUT_CHANGED and MOVE_LAYOUT_CHANGED are written from that text alone
//   (the samples had no line of theirs);
// - SCREEN is the old bind's answer with its binding's members (the generations, the bound
//   package and uid) removed, renamed, and the capabilities sample's other members beside its
//   screen;
// - PONG and CAPABILITIES are still the read-only channel's samples, their binding's members (and
//   the capabilities' bind and unbind commands) removed and their session_state turned from
//   READONLY to ACTIVE (no writer session's was sampled);
// - HELLO, BUSY, the three answers of a frame done, LOCAL_PRIOR_GESTURE_ABORTED and
//   DOWN_REJECTED_L3 are the old samples with their binding's members removed (the hello's bind
//   and unbind commands too; LOCAL_PRIOR_GESTURE_ABORTED's session_state turned from UNBOUND to
//   ACTIVE).

/// The hello of a writer session: the module's first line, version 2 among its versions.
pub(super) const HELLO: &str = concat!(
    r#"{"protocol":"inputbridge\/1","service":"system_server","clock":"CLOCK_MONOTONIC","now_ns":"435083594364","max_pointers":10,"uapi_max_slots_cap":16,"max_line_bytes":65536,"idle_timeout_ms":10000,"input_available":true,"input_policy_snapshot":"idle@79@0","input_policy_failure":null,"first_dispatch_failure":null,"timestamp_window_past_ns":"250000000","timestamp_window_future_ns":"5000000","supported_commands":["hello","ping","status","capabilities","down","move","up","cancel"],"receipt_boundary":"native_dispatch_finished; application_trace_required_for_receiver_validation","type":"hello","ok":true,"supported_protocol_versions":[2],"endpoint":"rw"}"#,
    "\r\n"
);

/// The module's handshake refused: another writer holds the seat (its second line, then exit 2).
pub(super) const BUSY: &str = concat!(
    r#"{"protocol_version":2,"id":"__v2_init__","ok":false,"code":"BUSY","request_disposition":"REJECTED_NOT_EXECUTED","session_state":"RETIRED","connection_state":"CLOSING","gesture_active":false,"active_pointer_count":0,"cleanup_attempted":false,"cleanup_ok":true,"first_error":"BUSY: Single writer slot is already owned by another active connection","error":"Single writer slot is already owned by another active connection"}"#,
    "\r\n"
);

/// A ping's answer.
pub(super) const PONG: &str = concat!(
    r#"{"protocol_version":2,"id":"@ID@","ok":true,"code":"OK","request_disposition":"EXECUTED","session_state":"ACTIVE","connection_state":"KEEP_ALIVE","gesture_active":false,"active_pointer_count":0,"cleanup_attempted":false,"cleanup_ok":true,"first_error":null,"error":null,"pong":true,"now_ns":"435200123456"}"#,
    "\r\n"
);

/// A capabilities' answer: 2412 x 1080, rotation 1, ten contacts.
pub(super) const CAPABILITIES: &str = concat!(
    r#"{"protocol_version":2,"id":"@ID@","ok":true,"code":"OK","request_disposition":"EXECUTED","session_state":"ACTIVE","connection_state":"KEEP_ALIVE","gesture_active":false,"active_pointer_count":0,"cleanup_attempted":false,"cleanup_ok":true,"first_error":null,"error":null,"protocol":"inputbridge\/1","service":"system_server","clock":"CLOCK_MONOTONIC","now_ns":"435083594364","max_pointers":10,"uapi_max_slots_cap":16,"max_line_bytes":65536,"idle_timeout_ms":10000,"input_available":true,"input_policy_snapshot":"idle@50@0","input_policy_failure":null,"first_dispatch_failure":null,"timestamp_window_past_ns":"250000000","timestamp_window_future_ns":"5000000","supported_commands":["hello","ping","status","capabilities","down","move","up","cancel"],"receipt_boundary":"native_dispatch_finished; application_trace_required_for_receiver_validation","device_id":6,"device_generation":50,"descriptor":"0000000000000000000000000000000000000000","device_name":"neutral_touch","display_id":0,"rotation":1,"width":2412,"height":1080,"raw_min_x":0,"raw_max_x":1080,"raw_min_y":0,"raw_max_y":2412,"device_max_slots":10,"capability_outcome":"EXACT_MATCH","x_precision":1.000925898551941,"y_precision":1.0004146099090576,"coordinate_units":"logical_display_pixels","time_units":"nanoseconds_decimal_string","pressure":"caller_supplied_normalized_value","optional_pointer_fields":["size","touch_major","touch_minor","tool_major","tool_minor","orientation"],"optional_event_fields":["at_ns","x_precision","y_precision","release_at_ns"]}"#,
    "\r\n"
);

/// Workflow #515 FREE-TOUCH: a capabilities' answer of the gestures' screen: 2400 x 1080, rotation
/// 1, ten contacts (the screen the bind's answer named before).
pub(super) const SCREEN: &str = concat!(
    r#"{"protocol_version":2,"id":"@ID@","ok":true,"code":"OK","request_disposition":"EXECUTED","session_state":"ACTIVE","connection_state":"KEEP_ALIVE","gesture_active":false,"active_pointer_count":0,"cleanup_attempted":false,"cleanup_ok":true,"first_error":null,"error":null,"protocol":"inputbridge\/1","service":"system_server","clock":"CLOCK_MONOTONIC","now_ns":"435083594364","max_pointers":10,"uapi_max_slots_cap":16,"max_line_bytes":65536,"idle_timeout_ms":10000,"input_available":true,"input_policy_snapshot":"idle@50@0","input_policy_failure":null,"first_dispatch_failure":null,"timestamp_window_past_ns":"250000000","timestamp_window_future_ns":"5000000","supported_commands":["hello","ping","status","capabilities","down","move","up","cancel"],"receipt_boundary":"native_dispatch_finished; application_trace_required_for_receiver_validation","device_id":6,"device_generation":50,"descriptor":"0000000000000000000000000000000000000000","device_name":"neutral_touch","display_id":0,"rotation":1,"width":2400,"height":1080,"raw_min_x":0,"raw_max_x":143999,"raw_min_y":0,"raw_max_y":319999,"device_max_slots":10,"capability_outcome":"EXACT_MATCH","x_precision":59.999584,"y_precision":296.29538,"coordinate_units":"logical_display_pixels","time_units":"nanoseconds_decimal_string","pressure":"caller_supplied_normalized_value","optional_pointer_fields":["size","touch_major","touch_minor","tool_major","tool_minor","orientation"],"optional_event_fields":["at_ns","x_precision","y_precision","release_at_ns"]}"#,
    "\r\n"
);

/// A down's answer: dispatched, one contact down.
pub(super) const DOWN_DONE: &str = concat!(
    r#"{"protocol_version":2,"id":"@ID@","ok":true,"code":"OK","request_disposition":"EXECUTED","session_state":"ACTIVE","connection_state":"KEEP_ALIVE","gesture_active":true,"active_pointer_count":1,"cleanup_attempted":false,"cleanup_ok":true,"first_error":null,"error":null,"status":"NATIVE_DISPATCH_FINISHED","event_time_ns":"435120000000","down_time_ns":"435120000000","kernel_dispatch_submitted_ns":"435120110000","kernel_dispatch_completed_ns":"435120290000","release_at_ns":null,"action":0,"device_id":6,"x_precision":59.999584,"y_precision":296.29538}"#,
    "\r\n"
);

/// A move's answer: dispatched, one contact down.
pub(super) const MOVE_DONE: &str = concat!(
    r#"{"protocol_version":2,"id":"@ID@","ok":true,"code":"OK","request_disposition":"EXECUTED","session_state":"ACTIVE","connection_state":"KEEP_ALIVE","gesture_active":true,"active_pointer_count":1,"cleanup_attempted":false,"cleanup_ok":true,"first_error":null,"error":null,"status":"NATIVE_DISPATCH_FINISHED","event_time_ns":"435136000000","down_time_ns":"435120000000","kernel_dispatch_submitted_ns":"435136090000","kernel_dispatch_completed_ns":"435136240000","release_at_ns":null,"action":2,"device_id":6,"x_precision":59.999584,"y_precision":296.29538}"#,
    "\r\n"
);

/// An up's answer: dispatched, no contact down.
pub(super) const UP_DONE: &str = concat!(
    r#"{"protocol_version":2,"id":"@ID@","ok":true,"code":"OK","request_disposition":"EXECUTED","session_state":"ACTIVE","connection_state":"KEEP_ALIVE","gesture_active":false,"active_pointer_count":0,"cleanup_attempted":false,"cleanup_ok":true,"first_error":null,"error":null,"status":"NATIVE_DISPATCH_FINISHED","event_time_ns":"435160000000","down_time_ns":"435120000000","kernel_dispatch_submitted_ns":"435160080000","kernel_dispatch_completed_ns":"435160250000","release_at_ns":null,"action":1,"device_id":6,"x_precision":59.999584,"y_precision":296.29538}"#,
    "\r\n"
);

/// Workflow #515 FREE-TOUCH: a request the module does not take (a bind among them): UNKNOWN_COMMAND,
/// not executed, kept alive.
pub(super) const UNKNOWN_COMMAND: &str = concat!(
    r#"{"protocol_version":2,"id":"@ID@","ok":false,"code":"UNKNOWN_COMMAND","request_disposition":"REJECTED_NOT_EXECUTED","session_state":"ACTIVE","connection_state":"KEEP_ALIVE","gesture_active":false,"active_pointer_count":0,"cleanup_attempted":false,"cleanup_ok":true,"first_error":"UNKNOWN_COMMAND: Unknown command","error":"Unknown command"}"#,
    "\r\n"
);

/// Workflow #515 FREE-TOUCH: a down after the screen's layout changed: LAYOUT_OR_DEVICE_CHANGED,
/// not executed, kept alive.
pub(super) const DOWN_LAYOUT_CHANGED: &str = concat!(
    r#"{"protocol_version":2,"id":"@ID@","ok":false,"code":"LAYOUT_OR_DEVICE_CHANGED","request_disposition":"REJECTED_NOT_EXECUTED","session_state":"ACTIVE","connection_state":"KEEP_ALIVE","gesture_active":false,"active_pointer_count":0,"cleanup_attempted":false,"cleanup_ok":true,"first_error":"LAYOUT_OR_DEVICE_CHANGED: Display layout changed","error":"Display layout changed"}"#,
    "\r\n"
);

/// Workflow #515 FREE-TOUCH: a frame after the screen's layout changed during the gesture:
/// LAYOUT_OR_DEVICE_CHANGED, cancelled and cleaned (the phone lifted the contact).
pub(super) const MOVE_LAYOUT_CHANGED: &str = concat!(
    r#"{"protocol_version":2,"id":"@ID@","ok":false,"code":"LAYOUT_OR_DEVICE_CHANGED","request_disposition":"CANCELLED_CLEANED","session_state":"ACTIVE","connection_state":"KEEP_ALIVE","gesture_active":false,"active_pointer_count":0,"cleanup_attempted":true,"cleanup_ok":true,"first_error":"LAYOUT_OR_DEVICE_CHANGED","error":"LAYOUT_OR_DEVICE_CHANGED"}"#,
    "\r\n"
);

/// A frame the module's client refused without sending, an earlier frame of its gesture failed.
pub(super) const LOCAL_PRIOR_GESTURE_ABORTED: &str = concat!(
    r#"{"protocol_version":2,"id":"@ID@","ok":false,"code":"LOCAL_PRIOR_GESTURE_ABORTED","request_disposition":"REJECTED_NOT_EXECUTED","session_state":"ACTIVE","connection_state":"KEEP_ALIVE","gesture_active":false,"active_pointer_count":0,"cleanup_attempted":false,"cleanup_ok":true,"first_error":"LOCAL_PRIOR_GESTURE_ABORTED","error":"Prior frame of gesture_id=g1 was rejected or cancelled; aborted locally without sending","gesture_id":"g1"}"#,
    "\r\n"
);

/// A first frame outside the screen: REJECTED_L3, not executed, kept alive.
pub(super) const DOWN_REJECTED_L3: &str = concat!(
    r#"{"protocol_version":2,"id":"@ID@","ok":false,"code":"REJECTED_L3","request_disposition":"REJECTED_NOT_EXECUTED","session_state":"ACTIVE","connection_state":"KEEP_ALIVE","gesture_active":false,"active_pointer_count":0,"cleanup_attempted":false,"cleanup_ok":true,"first_error":"java.lang.IllegalArgumentException: Value out of range: x","error":"java.lang.IllegalArgumentException: Value out of range: x"}"#,
    "\r\n"
);

/// A frame outside the screen during the gesture: REJECTED_L3, cancelled and cleaned (the
/// samples' first frame refused, its disposition the one the samples give a later frame).
pub(super) fn move_rejected_l3() -> String {
    DOWN_REJECTED_L3.replace(
        r#""request_disposition":"REJECTED_NOT_EXECUTED""#,
        r#""request_disposition":"CANCELLED_CLEANED""#,
    )
}

/// An answer whose connection is closing with the word `code`: the samples' BUSY line under the
/// request's id, its code replaced (no such line of the other words was sampled), and for
/// TRANSPORT_UNKNOWN_OUTCOME its disposition UNKNOWN, as the samples give it.
pub(super) fn closing(code: &str) -> String {
    let line = BUSY
        .replace(r#""id":"__v2_init__""#, r#""id":"@ID@""#)
        .replace(r#""code":"BUSY""#, &format!(r#""code":"{code}""#));
    if code == "TRANSPORT_UNKNOWN_OUTCOME" {
        line.replace(
            r#""request_disposition":"REJECTED_NOT_EXECUTED""#,
            r#""request_disposition":"UNKNOWN""#,
        )
    } else {
        line
    }
}

/// Workflow #515 S2b: one instant for the gates that keep a clock of their own to count its times
/// from: an `Instant` has no other source than the system's, so it is taken here once; nothing is
/// measured against it.
pub(super) fn counted_from() -> std::time::Instant {
    static ORIGIN: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new();
    *ORIGIN.get_or_init(std::time::Instant::now)
}

/// Workflow #515 ACIPB-WIRE fix round 1: a deadline an hour from now, for a call whose signature
/// takes one (`CaptureBackend::observe_geometry`). This deadline is never reached: it only meets
/// the signature, and no result of a test changes with the time. It is read here, outside the gate
/// files, as the Runtime host's test support reads its clock.
pub(super) fn unreached_deadline() -> std::time::Instant {
    std::time::Instant::now() + std::time::Duration::from_secs(3_600)
}

// SPDX-License-Identifier: AGPL-3.0-only

//! The one key table (catalog `keys`, Workflow #378 model section 3.3): every value key with its
//! type. `outcome_keys!` turns each line into a typed setter on [`super::Outcome`] and
//! [`super::Record`] and into an entry of [`KEY_TABLE`]; the outcome guard (G7) checks this table
//! against `contracts/outcome-codes/catalog.json` in both directions. Keys whose name starts
//! with `setup_` or `console_` belong to the UI's own table and never appear here.

outcome_keys! {
    operation: location,
    stage: location,
    boundary: location,
    origin_module: vocab(origin_module),
    command: vocab(command),
    alias: name,
    aliases: list(name),
    instance_id: id,
    instance_index: integer,
    device_label: name,
    path: path,
    install_root: path,
    state_root: path,
    config_path: path,
    tools_dir: path,
    adb_path: path,
    mumu_root: path,
    program: path,
    log: path,
    from_path: path,
    to_path: path,
    download_dir: path,
    entry: path,
    file: name,
    pid: integer,
    owner_pid: integer,
    launcher_pid: integer,
    exit_code: integer,
    owner_probe_state: vocab(owner_probe_state),
    thread: name,
    source_location: name,
    processes: records(pid, program),
    owner_epoch: id,
    raw_source: vocab(raw_source),
    raw_code: token,
    raw_text: evidence,
    raw_text_truncated: boolean,
    raw_text_sensitivity: vocab(sensitivity),
    raw_text_redacted: boolean,
    os_error: integer,
    connectivity_reason: vocab(connectivity_reason),
    io_kind: vocab(io_kind),
    io_op: vocab(io_op),
    http_status: integer,
    transport_kind: vocab(transport_kind),
    elapsed_ms: duration_ms,
    timeout_ms: duration_ms,
    retry_after_ms: duration_ms,
    at_unix_ms: unix_ms,
    occurrence_unix_ms: unix_ms,
    next_eligible_unix_ms: unix_ms,
    next_occurrence_unix_ms: unix_ms,
    window_start_unix_ms: unix_ms,
    window_end_unix_ms: unix_ms,
    first_run: boolean,
    grace_ms: duration_ms,
    count: integer,
    holder_kind: vocab(claim_kind),
    queue_position: integer,
    limit_count: integer,
    used: integer,
    requested: integer,
    attempted_count: integer,
    remaining_count: integer,
    // Workflow #427-B (shared run limits, contracts/scheduling/README.md): the two parts of
    // `used` against a shared run limit.
    admitted_count: integer,
    round_selected_count: integer,
    expected_bytes: integer,
    actual_bytes: integer,
    limit_bytes: integer,
    free_bytes: integer,
    memory_total_bytes: integer,
    memory_available_bytes: integer,
    memory_reserve_bytes: integer,
    memory_floor_bytes: integer,
    // #503 MEM (register §1.556): the host's commit as an automatic emulator start's gate reads it.
    commit_limit_bytes: integer,
    commit_available_bytes: integer,
    commit_reserve_bytes: integer,
    // #503 MEM-R (register §1.561): the relief line in effect below the start gate's reserve.
    commit_relief_bytes: integer,
    // #503 MEM-4: the share the start gate adds to its reserve for the emulators just started, and
    // how many it counted.
    commit_ramp_reserve_bytes: integer,
    commit_ramp_count: integer,
    // EMU-HANG H3: the commit the ladder's emulator-restart rung counts its own Stop to free.
    commit_stop_credit_bytes: integer,
    // EMU-HANG H8: the automatic start, held short, whose turn that rung went ahead of.
    commit_stop_credit_overtaken_alias: name,
    // Workflow #511 HOSTDESK-2: where the emulator host program runs, as a start decision read it.
    desktop: name,
    landing_desktop: name,
    emulators: records(desktop; instance_index),
    service_duplicated: boolean,
    placement_unreadable: vocab(host_placement_unreadable),
    // Workflow #511 HOSTDESK-3: the Runtime's placement of the emulator host program.
    placement_failure: vocab(host_placement_failure),
    replaced_pid: integer,
    // Workflow #511 HOSTDESK-HELD: a placement that was due and held: what held it, where the host
    // program ran and the processes the placement's listing found.
    placement_hold: vocab(host_placement_hold),
    host_desktop: name,
    running_images: list(name),
    carried_bytes: integer,
    count_known: boolean,
    event_count: integer,
    artifact_count: integer,
    artifact_bytes: integer,
    worker_count: integer,
    sql_read_ms: duration_ms,
    verify_ms: duration_ms,
    material_ms: duration_ms,
    restore_ms: duration_ms,
    // #422 LN-8: the phases of the start's bounded ledger open.
    meta_ms: duration_ms,
    tail_ms: duration_ms,
    index_ms: duration_ms,
    import_ms: duration_ms,
    pending_evictions: integer,
    runtime_code: code,
    client_code: code,
    failure_code: code,
    receipt_state: vocab(receipt_state),
    request_id: id,
    holder_id: id,
    lease_id: id,
    disposition: vocab(disposition),
    host_halted: boolean,
    transition_id: id,
    artifact_id: id,
    event_id: id,
    phase: vocab(install_phase),
    slot: vocab(slot),
    target_slot: vocab(slot),
    generation: integer,
    unselected_generation: integer,
    range_min: integer,
    range_max: integer,
    component: vocab(component),
    interface: vocab(interface),
    release_source: vocab(release_source),
    tag: name,
    repository: name,
    acsetup_version: version,
    runtime_commit: commit,
    ui_commit: commit,
    candidate_runtime_commit: commit,
    candidate_ui_commit: commit,
    installed_runtime_commit: commit,
    installed_ui_commit: commit,
    installation_changed: boolean,
    log_created: boolean,
    staging_removed: boolean,
    generation_retained: boolean,
    previous_restored: boolean,
    part_removed: boolean,
    committed: boolean,
    materials_root: path,
    staging_path: path,
    candidate_path: path,
    kept_path: path,
    kept_as: path,
    selection_state: vocab(selection_state),
    root_tools_state: vocab(root_tools_state),
    config_state: vocab(config_state),
    runtime_state: vocab(runtime_state),
    resources_state: vocab(resources_state),
    catalog_id: name,
    catalog_version: integer,
    catalog_hash: hash,
    active_catalog_id: name,
    active_catalog_version: integer,
    active_catalog_hash: hash,
    configured_catalog_id: name,
    configured_catalog_version: integer,
    configured_catalog_hash: hash,
    task_id: name,
    fact_key: token,
    gate_code: code,
    budget_dimension: vocab(budget_dimension),
    // Workflow #396 REC-1.
    target_id: id,
    text_read_budget: vocab(text_read_budget),
    // Workflow #396 REC-2.
    target_kind: vocab(target_kind),
    score_milli: integer,
    second_score_milli: integer,
    margin_milli: integer,
    // Workflow #396 REC-6.
    value_side: vocab(value_side),
    value_problem: vocab(value_problem),
    value_op: vocab(value_op),
    // Workflow #396 REC-4.
    mark_id: id,
    follow_problem: vocab(follow_problem),
    // #463 R1.
    select_problem: vocab(select_problem),
    // #463 R2: why an ending of a stopped recording cannot hold, and the screen an ending's page
    // passes on.
    ending_problem: vocab(ending_problem),
    against: vocab(ending_against),
    // #463 R4: why an optional step a stopped recording inserts after one of its steps cannot hold.
    optional_after_problem: vocab(optional_after_problem),
    // #506 T2: why a press step a stopped recording inserts before one of its steps cannot hold.
    insert_before_problem: vocab(insert_before_problem),
    // #506 T3: why a loop a stopped recording declares over steps of its path cannot hold.
    loop_problem: vocab(loop_problem),
    unknown_reason: vocab(unknown_reason),
    rule_id: token,
    unknown_clause: vocab(unknown_clause),
    reader_problem: vocab(reader_problem),
    // Workflow #384 D2-S2: a reading mark that gave no reading.
    reading_id: id,
    reading_problem: vocab(reading_problem),
    // Workflow #522 BOOK-B1: why a stored resource book cannot be read whole.
    resource_book_problem: vocab(resource_book_problem),
    // Workflow #522 BOOK-B2: how many runs a resource book's row of a key had booked.
    booked_runs: integer,
    // Workflow #522 BOOK-B3: a real reading that lay outside what a resource book's row expected:
    // when the row's base was observed and its value set, its first and latest runs, and how far
    // outside the reading lay (positive above, negative below), never the reading itself.
    base_observed_at_unix_ms: unix_ms,
    book_as_of_unix_ms: unix_ms,
    first_run_id: id,
    last_run_id: id,
    drift_by: integer,
    // Workflow #515 (since 0.12.205): whether only one reading would have matched a resource book's
    // row, and the real reading was that one (`resource_book_matched`); false of one that lay within a
    // range, whatever it read.
    match_exact: boolean,
    // Workflow #522 BOOK-B6: what a package's booking of one run and a rule's effect on the same
    // pool each declare that one run changes; constants of a standard pack, never an account's.
    booked_amount: integer,
    effect_amount: integer,
    // Workflow #450 FL-1b: the fields report's frames a field list's miss names.
    frame_indices: list(integer),
    // Workflow #384 D2-S3: why a confirmed resource adjustment wrote nothing.
    adjustment_reason: vocab(adjustment_reason),
    // Workflow #384 D2-S4: which limit holds a recognition maintenance package back.
    refresh_limit: vocab(refresh_limit),
    // Workflow #373 NAV-3b: why a task's entry page set is refused.
    entry_problem: vocab(entry_problem),
    // Workflow #308 SEL-L3: a select step's scan session.
    viewport_index: integer,
    position_index: integer,
    gap_px: integer,
    expected_identity: id,
    observed_identity: id,
    scan_alignment_failure: vocab(scan_alignment_failure),
    scan_spacing_failure: vocab(scan_spacing_failure),
    scan_bound: vocab(scan_bound),
    // Workflow #308 SEL-L4b: a select step's decision and its identity checks.
    selection_kind: vocab(selection_kind),
    outcome_key: token,
    selection_blocking: vocab(selection_blocking),
    identity_state: vocab(identity_state),
    // Workflow #404 FS-3: a select step that confirms by tracking its choice.
    confirm: vocab(selection_confirm),
    shift_px: integer,
    pause_reason: name,
    // Workflow #432 AGT-1b: a delivery failure of the Runtime's message to a registered channel.
    agent_channel: name,
    agent_delivery_state: vocab(agent_delivery_state),
    agent_delivery_problem: vocab(agent_delivery_problem),
    expected_sha256: hash,
    actual_sha256: hash,
    state: vocab(file_state),
    files: records(path, state; expected_sha256, actual_sha256),
    device_category: vocab(device_category),
    device_stage: vocab(device_stage),
    device_backend: vocab(device_backend),
    mumu_root_source: vocab(mumu_root_source),
    install_source: vocab(install_source),
    count_kind: vocab(count_kind),
    configured_adb_class: vocab(configured_adb_class),
    nemu_reason: code,
    explicit_root: boolean,
    explicit_dll: boolean,
    mcp_blocker: vocab(mcp_blocker),
    required_tier: vocab(mcp_tier),
    model_name: name,
    invalid_models: records(model_name, path, failure_code),
    variable: name,
    package_id: name,
    input: vocab(input),
    invocation: vocab(invocation),
    action: vocab(action),
    control: vocab(control),
    language: vocab(language),
    field: pointer,
    planned: boolean,
    confirmed: boolean,
    url: url,
    absent: integer,
    differs: integer,
    placed: integer,
    reused: integer,
    actingd_config: integer,
    runtime_client: integer,
    start_control: vocab(control),
    close_control: vocab(control),
    activated: boolean,
    expected_digest: hash,
    actual_digest: hash,
    expected_files: integer,
    actual_files: integer,
    adb_revision: version,
    flag: vocab(cli_flag),
    flags: list(vocab(cli_flag)),
    added: list(vocab(cli_flag)),
    rewritten: list(vocab(cli_flag)),
    allowed: list(name),
    api: vocab(api),
    application_id: name,
    applications_schema: name,
    bundle_schema: name,
    declared_schema: name,
    expected_schema: name,
    schema_version: name,
    assignments: records(alias, label, path),
    label: name,
    attempts: integer,
    autostart_path: path,
    bundle: name,
    bundle_source: name,
    bytes_done: integer,
    candidate_published_at: unix_ms,
    installed_published_at: unix_ms,
    changes: records(; alias, old_path, new_path),
    old_path: path,
    new_path: path,
    checkpoint: vocab(checkpoint),
    child_count: integer,
    column: integer,
    line: integer,
    commit_sha: commit,
    config_present: boolean,
    runtime_manifest_present: boolean,
    config_provider: name,
    selection_provider: path,
    counts_prerequisite: integer,
    counts_startup: integer,
    counts_return_home: integer,
    cuda_device: integer,
    current_generation: integer,
    planned_generation: integer,
    current_resource_package: path,
    dir: vocab(dir),
    edges: records(interface, party_source; party_tag, range_min, range_max, written, needs),
    party_source: vocab(party_source),
    party_tag: name,
    written: integer,
    needs: name,
    edition: vocab(edition),
    entries: records(name, fate; slot),
    name: name,
    fate: vocab(fate),
    entry_root: path,
    other_root: path,
    fixed_manager: path,
    given: path,
    proposed_state_root: path,
    settings_path: path,
    other_path: path,
    execution_provider: vocab(execution_provider),
    // Workflow #407 GPU-1 A: why the configured GPU execution provider cannot be used, and
    // what the process does instead (`vision_gpu_unavailable`).
    gpu_unavailable_reason: vocab(gpu_unavailable_reason),
    gpu_fallback: vocab(gpu_fallback),
    folder: vocab(folder),
    format: vocab(format),
    game: name,
    server: name,
    other_bundle: name,
    other_game: name,
    index: integer,
    inherited: boolean,
    instances: records(; alias, lease_active, instance_index, instance_name, adb_host, adb_port, running, bound_alias, android_version),
    lease_active: boolean,
    running: boolean,
    instance_name: name,
    adb_host: name,
    adb_port: integer,
    bound_alias: name,
    android_version: name,
    items: records(path; expected_sha256, expected_digest),
    keys: list(name),
    ledger_status: token,
    listed_in: name,
    may_need_conflicts: boolean,
    members_sha256: hash,
    sums_sha256: hash,
    mode: vocab(mode),
    names: list(name),
    needed: integer,
    reboot_reasons: integer,
    not_spoken: list(vocab(interface)),
    offset: integer,
    options: records(; bundle, server, file, flag_value, label),
    flag_value: name,
    page: vocab(page),
    parts: list(vocab(upgrade_part)),
    paths: list(path),
    percent: integer,
    prerelease: boolean,
    present: vocab(present),
    problems: records(file, failure_code),
    provider_carried: boolean,
    qualified: boolean,
    record: vocab(record),
    replaced: list(name),
    retired: list(name),
    sources: list(name),
    supported: list(name),
    tools: list(name),
    resolution: vocab(resolution),
    retained: list(path),
    return_value: integer,
    rows: records(; alias, package_id, game, server, old_path, old_sha256, old_source, new_path, new_sha256, new_source, choice),
    old_sha256: hash,
    new_sha256: hash,
    old_source: name,
    new_source: name,
    choice: vocab(choice),
    section: vocab(section),
    servers: records(bundle, game, server, offered; application_id),
    offered: boolean,
    shortcuts: list(path),
    side: vocab(side),
    site: name,
    speaks: records(interface, range_min, range_max),
    steps: records(stage; path, from_path, to_path, os_error, io_kind),
    stop_os_error: integer,
    stopped: boolean,
    stream: vocab(stream),
    subcommand: name,
    target: vocab(target),
    tools_layout: integer,
    unanswered: integer,
    unproved_by: vocab(unproved_by),
    with_console: boolean,
    // Workflow #381 B: an operator emulator restart's failure and a Stop's process check.
    restart_phase: vocab(emulator_restart_phase),
    stop_result: vocab(emulator_stop_result),
    stop_elapsed_ms: duration_ms,
    start_elapsed_ms: duration_ms,
    start_dispatched: boolean,
    process_started: boolean,
    android_started: boolean,
    adb_port_present: boolean,
    device_process_present: vocab(device_process_presence),
    // Since 0.12.205: the launch error the vendor's tool carries for an instance, by its own code.
    launch_error_code: integer,
    // #411 A50: why a capture backend's open failed, when the backend can tell.
    capture_open_cause: vocab(capture_open_cause),
    // EMU-BIND (0.12.28): what the emulator watch asked of an instance's emulator, a restart of a
    // stopped one or the recognition of a running one whose endpoint is not bound to it.
    watch_kind: vocab(emulator_watch_kind),
    // WATCH-P (0.12.32): why the emulator watch requested no claim it would otherwise have
    // requested (Alice's ruling 112: not for an instance its own pause holds).
    skip_reason: vocab(emulator_autostart_skip_reason),
    // #480 PG-2c (0.12.73): the stage an instance pause had reached when its request answered, and
    // what was still in the way of its stages then.
    pause_stage: vocab(instance_pause_stage),
    in_the_way: list(vocab(pause_obstacle)),
    // #480 PG-2c fix round 2 (0.12.73; fix round 3: not `pause_cause`, which is Workflow #469 V0's
    // vocabulary key): the informing code a pause's completed receipt carried as its cause, as a
    // tool's hold that did not get a quiet instance relays it.
    receipt_cause: code,
    // Workflow #383 AO-0 (ledger observer): the values of the observer's codes. Begin.
    duplicate_count: integer,
    dump_sealed: boolean,
    dump_sha256: hash,
    dump_version: integer,
    gap_start_unix_ms: unix_ms,
    gap_end_unix_ms: unix_ms,
    ledger_source: vocab(ledger_source),
    source_lineage: id,
    source_revision: integer,
    expected_revision: integer,
    segment_edge: vocab(segment_edge),
    buffer_bytes: integer,
    source_counts: records(ledger_source, count),
    // Workflow #383 AO-0. End.
    // Workflow #389 U-0 (unified interface; coordinator decision 2): the keys of the interface's
    // codes. Begin.
    channel: vocab(channel),
    lab_option: vocab(lab_option),
    // Workflow #389 U-0. End.
    // Who asked for an accepted shutdown (`runtime_shutdown_accepted`): the request envelope's
    // source and actor, and the counter its connection's binding names as the one that forwarded
    // it.
    source: vocab(event_source),
    actor: vocab(event_actor),
    via: vocab(channel_via),
    // ---- Workflow #386 SR-0 (scheduling rules): begin ----
    required_ms: duration_ms,
    remaining_ms: duration_ms,
    limit_ms: duration_ms,
    pack_operation_id: id,
    step_id: id,
    page_id: id,
    blackout_id: id,
    blackout_start_unix_ms: unix_ms,
    // Workflow #386 SR-4a1 (SCH-M §3.2 D-1): which of the three sources a blackout comes from.
    blackout_source: vocab(blackout_source),
    pacing_stage: vocab(pacing_stage),
    // ---- Workflow #386 SR-0 (scheduling rules): end ----
    // Workflow #387 D1a: a code's ladder class, as a value.
    ladder_class: vocab(ladder_class),
    // Workflow #387 D1b: the configuration key a configuration code concerns.
    config_key: token,
    config_value_problem: vocab(config_value_problem),
    // Workflow #398 RD-5a: the device-state read of a handset that failed.
    device_state_probe: vocab(device_state_probe),
    // Workflow #398 RD-1b: what is wrong with an instance's device declaration or with the
    // private device-binding file.
    device_config_problem: vocab(device_config_problem),
    device_binding_problem: vocab(device_binding_problem),
    // Workflow #398 RD-2: the state of a handset's device link and what went wrong with the
    // device-link watch.
    device_link_state: vocab(device_link_state),
    device_watch_problem: vocab(device_watch_problem),
    // Workflow #398 RD-5b: the hold of a handset's device state, its thermal status and its
    // battery level.
    device_hold: vocab(device_hold),
    thermal_status: vocab(thermal_status),
    battery_percent: integer,
    // Workflow #378 A3 (acceptance): the MuMuManager version a provider startup refusal names.
    mumu_manager_version: version,
    // ---- Workflow #373 NAV-6 (standard-pack root, shared interrupt pages): begin ----
    standard_pack_problem: vocab(standard_pack_problem),
    json_pointer: pointer,
    navigation_role: vocab(navigation_role),
    navigation_problem: vocab(navigation_problem),
    page_ids: list(id),
    added_package_ids: list(name),
    removed_package_ids: list(name),
    // ---- Workflow #373 NAV-6: end ----
    // Workflow #522: the anchors' cross-check of a game root's packages.
    layout_id: id,
    baseline_package_id: name,
    display_anchor: token,
    baseline_display_anchor: token,
    // Workflow #477 PC-1 (contracts/pack-catalog.md): the side of a package's business part a
    // pool stands on, and which of `pack-catalog.json` and `schedule.json` lacks it.
    catalog_side: vocab(catalog_side),
    catalog_difference: vocab(catalog_difference),
    // Workflow #477 PC-2: why `standard-pack catalog` refuses a package its `refresh` names.
    catalog_refresh_problem: vocab(catalog_refresh_problem),
    // ROUT-L RL-1b (frozen model v1.0 §3.8): what a game's `schedule.json` gave the scheduler
    // workbench: its sha256 and its rules, held and unclassified packages.
    schedule_sha256: hash,
    rules: integer,
    held: integer,
    unclassified: integer,
    // Workflow #373 NAV-3a: why a prerequisite package is not bound.
    registry_problem: vocab(registry_problem),
    // Workflow #373 NAV-5: which navigation bound a run reached.
    navigation_limit: vocab(navigation_limit),
    // Workflow #378 A2-P: a ledger event type (the rejected performance event's).
    event_type: vocab(event_type),
    // Workflow #378 A2-P: a resource target of an instance's resource-targets document.
    resource_target_id: token,
    // ---- Workflow #378 A5 (actingctl, MCP and watchdog outcomes): begin ----
    argument: name,
    argument_problem: vocab(argument_problem),
    instance_selector: name,
    mcp_tool: name,
    material_state: vocab(material_state),
    material_limit: vocab(material_limit),
    req_id: id,
    owner_closed: boolean,
    process_alive: boolean,
    run_state: vocab(run_state),
    resource_targets_rejection_reason: vocab(resource_targets_rejection_reason),
    media_type: name,
    // ---- Workflow #378 A5: end ----
    // ---- Workflow #383 SH-1 (performance endings of a policy run, PERF §11): begin ----
    yield_cause: vocab(yield_cause),
    held_ms: duration_ms,
    // ---- Workflow #383 SH-1: end ----
    // Workflow #389 MCP-14: an outcome code's name as a lookup was given it.
    code_name: name,
    // Workflow #389 MCP-21: how long a command's `--wait` waited for its request.
    waited_ms: duration_ms,
    // Workflow #398 RD-1c: a device's handle in adb's list, `<transport>:<transport_id>`.
    handle: token,
    // #398 DB-2: why a device row cannot be bound to a handset instance.
    device_row_problem: vocab(device_row_problem),
    // Workflow #479 F-2: why `acib` gave no list of iOS phones.
    ios_list_problem: vocab(ios_list_problem),
    // ---- Workflow #479 F-3a (an iOS handset's frame through `acib`, contracts/device-binding.md
    // "An iOS handset"): begin. Why `capture_ios_failed` took no frame, `acib`'s own word for it
    // and, beside its `deadline_passed`, the step it was waiting in. ----
    ios_capture_problem: vocab(ios_capture_problem),
    acib_problem: vocab(acib_problem),
    acib_stage: vocab(acib_stage),
    // ---- Workflow #479 F-3a: end ----
    // ---- Workflow #479 IOS-APP (an iOS handset's application commands through `acib`,
    // contracts/device-binding.md "An iOS handset"): begin. Why `application_ios_failed` failed
    // and, beside `acib`'s `deadline_passed`, the step it was waiting in (`acib_problem` above
    // keeps its word of the device, the tunnel or the instruments server). ----
    ios_application_problem: vocab(ios_application_problem),
    acib_application_stage: vocab(acib_application_stage),
    // ---- Workflow #479 IOS-APP: end ----
    // ---- Workflow #479 IOS-RUN (an iOS handset's input and the reads of its screen through `acib`,
    // contracts/device-binding.md "An iOS handset"): begin. Why `input_ios_failed` failed; what
    // `acib` read of the screen that disagrees (beside `capture_frame_stale` since 0.12.196, beside
    // `application_not_foreground` until then), and why it read nothing (beside
    // `application_foreground_unknown`, and since 0.12.196 beside `input_ios_failed` whose
    // orientation was not read). `acib_problem` above keeps its word of the device or the
    // tunnel. ----
    ios_input_problem: vocab(ios_input_problem),
    ios_front_mismatch: vocab(ios_front_mismatch),
    ios_front_problem: vocab(ios_front_problem),
    // ---- Workflow #479 IOS-RUN: end ----
    // Workflow #437 GROUP-PROBE: beside `input_ios_failed` of a failed `acib hid-probe`, the first
    // of its parts that was not answered and `acib`'s words for it.
    acib_probe_part: token,
    // ---- Workflow #515 ACIPB-WIRE (an Android handset's touch and frames through ACIPB,
    // contracts/device-binding.md "The ACIPB backends"): begin. Why its open, its input or its
    // frame failed or was refused, beside the code it landed on, and the size of the PNG picture
    // whose header named another (`capture_frame_invalid`, beside `frame_width` and
    // `frame_height`, the header's). ----
    acipb_problem: vocab(acipb_problem),
    picture_width: integer,
    picture_height: integer,
    // ---- Workflow #515 ACIPB-WIRE: end ----
    // ---- Workflow #385 P-m (the shadow measurement's codes, PERF §11): begin ----
    pacing_stage_from: vocab(pacing_stage),
    pacing_stage_to: vocab(pacing_stage),
    responsiveness_bp: integer,
    host_responsiveness_bp: integer,
    emulator_responsiveness_bp: integer,
    factor_milli: integer,
    pacing_cause: vocab(pacing_cause),
    pacing_mode: vocab(pacing_mode),
    pacing_learning_capped: boolean,
    probe_kind: vocab(probe_kind),
    signal_kind: vocab(signal_kind),
    baseline_us: integer,
    limit_us: integer,
    // Since 0.12.179: a signal's quantile over one window of the slow judgment.
    observed_us: integer,
    // Since 0.12.181: the backend's span of one committed input, the last of a step that was not
    // confirmed (one input's, never a window's quantile).
    touch_response_us: integer,
    // ---- Workflow #385 P-m: end ----
    // ---- Workflow #411 B15 R0 (declared remedies, contracts/remedies.md): begin ----
    need: token,
    capability: token,
    capabilities_allowed: list(token),
    capabilities_declared: list(token),
    remedy_source: vocab(remedy_source),
    remedy_problem: vocab(remedy_problem),
    remedy_depth: integer,
    decision_id: id,
    irreversible: boolean,
    remedy_inputs_digest: hash,
    parameter_name: token,
    parameter_value: token,
    run_parameters: records(parameter_name, parameter_value, remedy_source),
    // ---- Workflow #411 B15 R0: end ----
    // ---- Workflow #411 RV-1 (actinglab resource verify, contracts/resource-verify.md): begin ----
    step: vocab(resource_verify_step),
    step_count: integer,
    failed_step_count: integer,
    git_command: vocab(git_command),
    repo: path,
    checkout_problem: vocab(checkout_problem),
    path_count: integer,
    first_path: path,
    dirty_problem: vocab(dirty_problem),
    base: name,
    base_problem: vocab(base_problem),
    manifest_path: path,
    tools_problem: vocab(tools_problem),
    layout_problem: vocab(layout_problem),
    member: name,
    bundle_problem: vocab(bundle_problem),
    readback_problem: vocab(readback_problem),
    found_after_first: boolean,
    unformatted: list(path),
    // ---- Workflow #411 RV-1: end ----
    // ---- Workflow #405 W1 (fact-time wake, contracts/scheduling/README.md): begin ----
    fact_time_problem: vocab(fact_time_problem),
    // ---- Workflow #405 W1: end ----
    // ---- Workflow #405 D1 (the scheduler random delay, scheduling-blackout.md): begin ----
    due_at_unix_ms: unix_ms,
    random_delay_ms: duration_ms,
    // ---- Workflow #405 D1: end ----
    // ---- Workflow #411 A26 (why a listed candidate did not run, persisted): begin ----
    why: code,
    decision_state: vocab(decision_state),
    eligibility: vocab(eligibility),
    omitted_why: records(why, count),
    // ---- Workflow #411 A26: end ----
    // ---- Workflow #411 A39 (which rule of a task program refused it): begin ----
    program_problem: vocab(program_problem),
    // ---- Workflow #411 A39: end ----
    // ---- Workflow #411 A37 (a Lab operation's target of the wrong type): begin ----
    expected_target_type: vocab(lab_target_type),
    received_target_type: vocab(lab_target_type),
    // ---- Workflow #411 A37: end ----
    // ---- Workflow #412 B-3 S0 (why the Lab cannot run a declared operation): begin ----
    lab_operation_problem: vocab(lab_operation_problem),
    // ---- Workflow #412 B-3 S0: end ----
    // ---- Workflow #411 B8 (a dispatch's schedule values, contracts/remedies.md section 4): begin ----
    last_in_window: boolean,
    last_daily_slot: boolean,
    daily_remaining: integer,
    // ---- Workflow #411 B8: end ----
    // ---- SS-6 (a dispatch's spend allowance, remaining gap and run cap, contracts/remedies.md section 4): begin ----
    run_cap: integer,
    effect_index: integer,
    spend_allowance: integer,
    gap_remaining: integer,
    spend_allowances: records(effect_index, spend_allowance),
    gaps_remaining: records(effect_index, gap_remaining),
    // ---- SS-6: end ----
    // ---- Workflow #411 E4 (B27, B28, B34, B39 A part: refusals and warnings that say what is wrong): begin ----
    argument_value: name,
    expected_shape: vocab(expected_shape),
    box_x: integer,
    box_y: integer,
    box_width: integer,
    box_height: integer,
    layer_outcome_key: name,
    // ---- Workflow #411 E4: end ----
    // ---- Workflow #411 B16 part 2 (task reserves, contracts/scheduling/README.md): begin ----
    pool_id: name,
    reserve_at_least: integer,
    amount_after: integer,
    // ---- Workflow #411 B16 part 2: end ----
    // ---- SCH-M CF-1 (condition edges, contracts/scheduling/README.md): begin ----
    predecessor_task_id: name,
    served_by_dispatch_unix_ms: unix_ms,
    // ---- SCH-M CF-1: end ----
    // ---- Workflow #357 DB-1 (shared tables, M-357a v1.1 §6.1): begin ----
    table_column: token,
    // ---- Workflow #357 DB-1: end ----
    // ---- Workflow #357 DB-2 (M-357a v1.1 §6.1): begin ----
    table_id: token,
    table_mismatch: vocab(table_mismatch),
    // ---- Workflow #357 DB-2: end ----
    // ---- Workflow #421 INST-0 (`actingctl install`, contracts/install-cli.md): begin ----
    install_operation_id: id,
    plan_id: id,
    install_refusal: vocab(install_refusal),
    release_checks: list(vocab(release_check)),
    rollback_gate_parts: list(vocab(rollback_gate_part)),
    ledger_sequence: integer,
    install_guards: list(vocab(install_guard)),
    // Ruling 54 (#420 S4): the kind of `install_caveat_noted`, the one warning of the family.
    install_caveat: vocab(install_caveat),
    // ---- Workflow #421 INST-0: end ----
    // ---- Workflow #429 R-15b (the A/B install contract, since 0.12.35; withdrawn with the A/B
    // layout in 0.12.78, Workflow #429 AB-1, its keys kept: the key table only grows): begin.
    // R-7a's `hold_phase`, `alias`, `source_*` and `ended_by_*` are referenced, not registered
    // again. ----
    attempt_phase: vocab(install_attempt_phase),
    hold_reason: name,
    s0_from: id,
    player_hold_range: list(integer),
    confirm_argv: list(name),
    child_pid: integer,
    child_state: vocab(entry_child_state),
    child_exit_code: integer,
    inherited_sha256: hash,
    active_sha256: hash,
    install_member: vocab(install_member),
    // ---- Workflow #429 R-15b: end ----
    // ---- IDLE-1 (the idle action, Alice's ruling 41): begin ----
    idle_action: name,
    // ---- IDLE-1: end ----
    // ---- Workflow #392 DA-1 (the display adapter, model 392 v1.2 §9.1): begin ----
    display_problem: vocab(display_problem),
    frame_width: integer,
    frame_height: integer,
    base_width: integer,
    base_height: integer,
    // Since 0.12.197 (contracts/display-adapter.md section 15): how far the farthest mark of a
    // calibration's candidate lies from its place; beside it `target_id` names that mark,
    // `factor_milli` and `score_milli` the candidate, `page_id` the page it was measured on.
    misplaced_px: integer,
    // Since 0.12.198 (contracts/display-adapter.md section 15): the factor the places of a
    // calibration's marks gave beside that candidate, and how far the farthest mark lies under it.
    refined_factor_milli: integer,
    refined_misplaced_px: integer,
    // Since 0.12.199: the lowest score of the marks under it.
    refined_score_milli: integer,
    // Since 0.12.198 (contracts/package-reference.md, `display-calibration.json`): the largest
    // display scale the places of a page's marks tell.
    factor_limit_milli: integer,
    // Since 0.12.198 (contracts/display-adapter.md section 15): the target that kept a
    // calibration's page from being recognised, why, and its score or confidence; never a text.
    unmet_target_id: id,
    unmet_target_problem: vocab(unmet_target_problem),
    unmet_target_score_milli: integer,
    // ---- Workflow #392 DA-1: end ----
    // ---- RB-2 (actingd's own memory and I/O priority at start): begin ----
    memory_priority_requested: integer,
    memory_priority_read: integer,
    io_priority_requested: integer,
    io_priority_read: integer,
    // ---- RB-2: end ----
    // ---- ISO-PE (#419; a rejected policy evaluation input names itself): begin ----
    policy_input: vocab(policy_input),
    policy_input_problem: vocab(policy_input_problem),
    observed_at_unix_ms: unix_ms,
    evaluated_at_unix_ms: unix_ms,
    // ---- ISO-PE: end ----
    // ---- SS-2b (net benefit within a tier, contracts/scheduling/README.md): begin ----
    benefit_gap: vocab(benefit_gap),
    benefit_milli: integer,
    expected_duration_ms: duration_ms,
    // ---- SS-2b: end ----
    // ---- SS-4 (the no-progress guard, contracts/scheduling/README.md): begin ----
    reading_value: name,
    reading_digest: hash,
    basis_readings: records(fact_key; reading_value, reading_digest, observed_at_unix_ms, pool_amount_source),
    // ---- SS-4: end ----
    // ---- ACT-2 (the gap between two actions, contracts/runtime-config.md): begin ----
    action_gap_ms: duration_ms,
    // ---- ACT-2: end ----
    // ---- LOAD-3 (loading pages in a wait, contracts/resource-declarations.md "Loading pages"):
    // begin ----
    loading_event: vocab(loading_event),
    loading_page_id: id,
    loading_ms: duration_ms,
    loading_limit_ms: duration_ms,
    loading_exit_gap_ms: duration_ms,
    // ---- LOAD-3: end ----
    // ---- Workflow #429 R-7a (the player hold, contracts/player-hold.md): begin ----
    hold_id: id,
    hold_phase: vocab(player_hold_phase),
    failed_phase: vocab(player_hold_phase),
    hold_revision: integer,
    current_owner_epoch: id,
    current_hold_id: id,
    current_revision: integer,
    current_phase: vocab(player_hold_phase),
    hold_count: integer,
    restored_from_phase: vocab(player_hold_restored_from),
    operation_kind: vocab(player_hold_operation_kind),
    settlement_rule: vocab(player_hold_settlement_rule),
    settlement_trigger: vocab(player_hold_settlement_trigger),
    settlement_final: boolean,
    settlement_outcome: vocab(player_hold_settlement_outcome),
    settlement_observed: vocab(player_hold_unconfirmed_observed),
    hold_next: vocab(player_hold_next),
    startup_package: vocab(player_hold_startup_package),
    startup_package_withheld: vocab(player_hold_next),
    pause_instance_revision: integer,
    pause_global_revision: integer,
    drained_finished: integer,
    drained_cancelled: integer,
    selfcheck_failure_code: code,
    hold_restored: boolean,
    source_actor: vocab(player_hold_source_actor),
    source_channel: vocab(channel),
    source_via: vocab(channel),
    ended_by_actor: vocab(player_hold_source_actor),
    ended_by_channel: vocab(channel),
    ended_by_via: vocab(channel),
    ended_by_state: vocab(player_hold_operation_state),
    operation_kind_now: vocab(player_hold_operation_kind),
    operation_state_now: vocab(player_hold_operation_state),
    // ---- Workflow #429 R-7a: end ----
    // ---- SS-2d (the zero band, contracts/scheduling/README.md "Within tolerance"): begin ----
    tolerance_milli: integer,
    zero_tier: vocab(zero_tier),
    // ---- SS-2d: end ----
    // ---- Workflow #429 R-4 (the edit-version tokens, contracts/runtime-interface.md "Workbench
    // request kinds"): the token now, in a refused `expected_version`; kept in codes mode. ----
    current_version: integer,
    // ---- #419 SUB-LAG-1 (a lagged event subscription, contracts/runtime-interface.md "A
    // subscriber that falls behind"): the cursor to subscribe again from; kept in codes mode. ----
    resume_after_sequence: integer,
    // ---- #402 HS-2 (an instance's backend switch, contracts/runtime-config.md "Switching an
    // instance's backends"): why `backend_switch_refused` refused the switch. ----
    backend_switch_problem: vocab(backend_switch_problem),
    // ---- Workflow #513 B1-1a (a change of one instance's entry while the Runtime runs,
    // contracts/runtime-interface.md "Changing one instance while the Runtime runs"): why
    // `instance_change_refused` refused it. ----
    instance_change_problem: vocab(instance_change_problem),
    // ---- #402 HS-3 (the Nemu application index resolved at the paired open,
    // contracts/device-binding.md "Backends"): why `nemu_app_index_missing` found no index. ----
    nemu_app_index_problem: vocab(nemu_app_index_problem),
    // ---- #503 NEMU-VER (the Nemu input's version read at the paired open,
    // contracts/device-binding.md "Backends"): which way `manager_version_failed` or
    // `manager_version_timeout` found no version the Nemu input accepts. ----
    manager_version_problem: vocab(manager_version_problem),
    // ---- SS-2h (pool lines and the capped spending order, contracts/scheduling/README.md "Pool
    // lines", "Capped spending order"): begin ----
    pool_capacity: integer,
    stop_line: integer,
    hard_line: integer,
    pool_reading: integer,
    capped_episode: integer,
    capped_round: integer,
    capped_rank: integer,
    pool_line_hold: vocab(pool_line_hold),
    // ---- SS-2h: end ----
    // ---- #428 CW-1 (a composed catalog's compile warnings, contracts/standard-pack-schedule.md
    // "The scheduler workbench"): begin ----
    warning_code: code,
    compile_warnings: records(warning_code, json_pointer),
    // ---- #428 CW-1: end ----
    // ---- #428 S168-5a (what a list maximum read, contracts/selection-policy.md "Table maximum
    // over a list"): begin ----
    fact_keys: list(token),
    maximum: integer,
    maximum_identity: id,
    // ---- #428 S168-5a: end ----
    // ---- #428 S168-LB1b (a list maximum read as a lower bound, contracts/selection-policy.md
    // "Lower bound of a list maximum"): begin ----
    bound: vocab(list_max_bound),
    unknown_count: integer,
    lower_bound: integer,
    lower_bound_identity: id,
    // ---- #428 S168-LB1b: end ----
    // ---- #428 SCHED-C1a (a rule's fixed value, contracts/scheduling/README.md "Fixed values
    // written in the pack"): the value `V` a judged candidate's net benefit was computed from. ----
    fixed_value_milli: integer,
    // ---- Workflow #429 R-6 (contracts/runtime-interface.md "Workbench request kinds", the row
    // `StopInstanceRun`): who started the run a stop refused; kept in codes mode. ----
    run_origin: vocab(run_origin),
    // ---- #428 SCHED-C1c (a pool's trigger line, and a pool its lines cannot spend,
    // contracts/scheduling/README.md "Pool lines"): begin ----
    trigger_line: integer,
    least_consumption: integer,
    // ---- #428 SCHED-C1c: end ----
    // ---- #428 SCHED-C1e (lines given for one instance, contracts/scheduling/README.md "Lines
    // for one instance"): where a pool's lines in effect come from. ----
    lines_source: vocab(lines_source),
    // ---- #428 SCHED-C1f1 (a run's consumption read from a fact, contracts/scheduling/README.md
    // "A run's consumption read from a fact"): begin ----
    consumption: integer,
    consumption_source: vocab(consumption_source),
    // ---- #428 SCHED-C1f1: end ----
    // Workflow #522 BOOK-B4a-2: where the pool amount a reason names comes from when it is not the
    // reading of the pool's record.
    pool_amount_source: vocab(pool_amount_source),
    // ---- #428 DIAG-SI (register §1.320): what `contained_task_state_invalid` found invalid, kept
    // in codes mode, and the declared id of the stage a phased route's run was in. ----
    state_problem: vocab(state_problem),
    phase_id: id,
    // ---- Workflow #438 HELD-1 (a held record and its end, contracts/scheduling/README.md "Held
    // records"; register §1.322 HELD-R3): begin ----
    held_state: vocab(held_state),
    held_end: vocab(held_end),
    held_since_unix_ms: unix_ms,
    held_for_ms: duration_ms,
    held_after_ms: duration_ms,
    // ---- Workflow #438 HELD-1: end ----
    // ---- Workflow #437 MAPP-1 (contracts/device-group.md): which rule of device groups a
    // configuration breaks, and why a member of a device group waits for its device; both kept
    // in codes mode. ----
    device_group_problem: vocab(device_group_problem),
    device_group_wait: vocab(device_group_wait),
    // ---- Workflow #437 MAPP-2a (contracts/device-group.md "The switch before a run"): which step
    // of the switch before a member's run failed; kept in codes mode. ----
    application_switch_step: vocab(application_switch_step),
    // ---- Workflow #464 P1 (`actinglab standard-pack adopt`, contracts/standard-pack-authoring.md):
    // which check of the adoption refused; kept in codes mode. ----
    adopt_problem: vocab(adopt_problem),
    // ---- Workflow #464 P3 (contracts/standard-pack-schedule.md "Readiness"): which readiness item
    // of a pack waits or was not judged, and why; kept in codes mode. ----
    readiness_item: vocab(readiness_item),
    readiness_problem: vocab(readiness_problem),
    readiness_unjudged: vocab(readiness_unjudged),
    required_revision: integer,
    // Workflow #464 P3 fix round 1: the pack whose problem keeps another waiting (a follower's
    // head, a refused layer of a prerequisite chain, the pack the root check refused at).
    blocking_package_id: name,
    // ---- Workflow #467 RPT-1 fix round 1 (contracts/problem-report.md section 9): the closed
    // values of `report export`'s codes: which part is missing and why, the write's step, whether
    // the archive fits its bound, and the root a refused output lies in. ----
    report_part: vocab(report_part),
    report_part_reason: vocab(report_part_reason),
    report_write_step: vocab(report_write_step),
    report_fit: vocab(report_fit),
    report_output_root: vocab(report_output_root),
    // ---- Workflow #463 V2 (a run reads its package's variables, contracts/package-variables.md
    // "The run"): begin ----
    variable_name: token,
    // Fix round 1: a `json` key, which holds what the goal store keeps (1024 bytes).
    value_json: json,
    variable_source: vocab(variable_source),
    set_unix_ms: unix_ms,
    set_channel: vocab(channel),
    variable_problem: vocab(variable_problem),
    // Fix round 2: a record whose value's text does not fit the ledger record's bound carries the
    // text's sha256 and length in its place, and says so.
    value_sha256: hash,
    value_bytes: integer,
    value_json_left_out: boolean,
    variable_values: records(variable_name, variable_source; value_json, set_unix_ms, set_channel, variable_problem, value_sha256, value_bytes, value_json_left_out),
    declaration_sha256: hash,
    // Fix round 2: why a game root's goals.json is not applied (`standard_pack_goals_not_applied`).
    goals_failure: vocab(goals_failure),
    // ---- Workflow #463 V2: end ----
    // ---- Workflow #463 V3 (an application's goals read and set by name,
    // contracts/runtime-interface.md "Goal request kinds"): the name an `EditGoal` named and why it
    // was refused; kept in codes mode. ----
    goal_name: token,
    goal_problem: vocab(goal_problem),
    // ---- Workflow #469 V0 (register §1.386; the owner's option A on board #469): the reason
    // words of the most mixed codes, optional values beside the code, never in the detail text;
    // kept in codes mode. ----
    confirmation_problem: vocab(confirmation_problem),
    guard_problem: vocab(guard_problem),
    availability_source: vocab(availability_source),
    pause_cause: vocab(pause_cause),
    // ---- Workflow #463 U1b fix round 3 (register §1.389): what of a scheduled run's break-in
    // could not be established (`policy_break_in_unread`); kept in codes mode. ----
    break_in_problem: vocab(break_in_problem),
    // ---- Workflow #463 S3-10 (`actinglab standard-pack trial`, contracts/standard-pack-trial.md):
    // where a state directory refused for trial records lies, and (fix round 2) why a file of a
    // trial record's name is not read as that record; kept in codes mode. ----
    trial_state_place: vocab(trial_state_place),
    trial_record_problem: vocab(trial_record_problem),
    // ---- Workflow #463 S3-11 (the run of `actinglab standard-pack trial`): why a run `--collect`
    // names is not a run of the trial; kept in codes mode. ----
    trial_collect_problem: vocab(trial_collect_problem),
    // ---- #463 S2-7 (`record mark`'s `drop_step` on a step before the last,
    // contracts/lab-recording.md "Steps, frames and remediation"): why it is not dropped: the
    // stored frames do not hold what the comparison needs, or they show a change. ----
    drop_problem: vocab(drop_problem),
    // ---- #463 S2-7 fix round 1 (the same refusal): which of the two comparisons of two stored
    // frames, the whole frame or the neighbourhood of the press, showed the change. ----
    drop_comparison: vocab(drop_comparison),
    // ---- #463 S2-10 (`record stop` writes the package's regression cases,
    // contracts/lab-recording.md "Regression cases written with the package"): the word of the
    // first failed check of a case that does not pass on its package (`record_case_failed`). ----
    regression_problem: vocab(regression_problem),
    // ---- #463 S2-8' (`record mark`'s `fold_scan` and `unfold_scan`, contracts/lab-recording.md
    // "Folding swipes into a scrolling search"): why the swipes recorded before a press cannot be
    // folded into its scrolling search, the fold undone or generated (`record_scan_invalid`). ----
    scan_problem: vocab(scan_problem),
    // ---- #463 KR-1 (a recording's step may press the back key, contracts/lab-recording.md "Key
    // steps"): why a step's key cannot be declared or generated (`record_key_invalid`). ----
    key_problem: vocab(key_problem),
    // ---- #463 PRIV-1 (contracts/privacy-zones.md, "Codes"): the facts of a privacy finding,
    // declared ahead of the first answer of the `privacy_` codes: which rectangle, which zone and
    // of what kind, whether the region is a reading, and what a rectangle cannot see (fix round 1:
    // the records key is `privacy_unseen_counts`, so that no key is spelled as a code). ----
    privacy_rect_kind: vocab(privacy_rect_kind),
    privacy_zone_id: token,
    privacy_zone_kind: vocab(privacy_zone_kind),
    privacy_reading: boolean,
    privacy_unseen_kind: vocab(privacy_unseen_kind),
    privacy_unseen_counts: records(privacy_unseen_kind, count),
    // ---- #484 IDLE-W2 (register §1.488): why an idle instance's wake was queued
    // (`instance_idle_action`, operation `queue_idle_wake`); kept in codes mode. ----
    idle_wake_cause: vocab(idle_wake_cause),
    // ---- Workflow #526 rest withheld (0.12.181): what held an instance whose idle action rests it
    // from a rest, and the member of its device of several that word names
    // (`instance_idle_rest_withheld`); the word kept in codes mode. ----
    idle_hold: vocab(idle_hold),
    idle_hold_alias: name,
    // ---- Workflow #526 standby (0.12.192): why a package may not be an instance's standby package,
    // or was set aside as one (`config_value_invalid`, `instance_idle_standby_set_aside`); kept in
    // codes mode. ----
    standby_problem: vocab(standby_problem),
    // ---- Workflow #490 ENTRY-A fix round 1 (register §1.494): how an entry-blocked instance's own
    // recovery ended without recovering, and the trigger item it was admitted under
    // (`instance_entry_blocked_recovery_failed`); kept in codes mode. ----
    entry_recovery_end: vocab(entry_recovery_end),
    trigger_rule: name,
    // ---- Workflow #503 SD-1 (register §1.525): what refused a shutdown request as busy
    // (`runtime_shutdown_denied` with `runtime_code` `runtime_busy`); kept in codes mode. ----
    shutdown_obstacle: vocab(shutdown_obstacle),
    // ---- #455 SL3 (register §1.559; contracts/scheduling/README.md "A pool whose spending a line
    // governs"): a pool's line in effect, the shortfall a run leaves below it, and what the run is
    // charged for it (`spend_line_pressed`). ----
    line_at_least: integer,
    line_shortfall: integer,
    pressing_milli: integer,
    // ---- #503 MEM-R (register §1.561; contracts/emulator-control.md "Relief below the start
    // gate"): why relief stopped this instance's emulator (`emulator_stopped_commit_short`). ----
    relief_cause: vocab(relief_cause),
    // ---- #506 S1 (register §1.564; contracts/linear-steps.md "A bounded loop"): which bound gave
    // a linear loop's rounds (`contained_task_loop_*`). ----
    rounds_source: vocab(rounds_source),
    // ---- #506 S3 (register §1.565; contracts/remedies.md section 4, "Schedule values"): whether
    // anything of the evaluation bounds what a dispatch may spend (`policy_dispatch_parameters`
    // of a task that opts in). ----
    spend_bounded: boolean,
    // ---- #506 S2 fix round 1 (register §1.570; contracts/linear-steps.md "What a round reads"):
    // what a loop's round judged by, one record per key a mark of `reads` publishes
    // (`contained_task_loop_round_read`). ----
    round_readings: records(reading_id, fact_key; reading_value, score_milli, unknown_reason),
    // ---- Workflow #482 K1-S1 (contracts/selection-graph.md "Passing over a name out of the
    // dictionary"): which cells a select step passed over, and which of them its decision did not
    // stand by (`selection_passed_over`). ----
    slot_index: integer,
    passed_over_slots: records(slot_index; selection_blocking),
    passed_over_positions: records(viewport_index, position_index; selection_blocking),
    // ---- #503 EMU-UNSTOP (contracts/emulator-control.md "Restart"): why no process of an
    // instance whose old emulator still ran was ended, how many were ended, and whether a virtual
    // machine names the instance (only noted). ----
    instance_process_problem: vocab(instance_process_problem),
    ended_process_count: integer,
    virtual_machine_found: boolean,
    // ---- Workflow #392 DA-V (contracts/package-reference.md "Template variants"): the variant a
    // refused variant image of a package lies under, and which rule of variants it breaks
    // (`package_template_variant_invalid`). ----
    template_variant: name,
    template_variant_problem: vocab(template_variant_problem),
    // ---- MARK-LOUD (contracts/resource-readings.md "A reading the run left unresolved"): the
    // readings a successful run's record names, each with its problem
    // (`contained_task_resource_reading_unresolved`, `contained_task_resource_reading_recovered`).
    // ----
    reading_misses: records(reading_id, fact_key, reading_problem),
    // ---- Workflow #501 S2 (contracts/runtime-config.md "External runners"): the external runner a
    // refusal or a warning names, and which of its files by place, never by path
    // (`external_runner_unknown`, `external_runner_hash_mismatch`, and since fix round 2
    // `external_runner_unavailable` and `config_value_invalid` for a runner's shape); Workflow
    // #501 S3 (contracts/linear-steps.md "External steps"): also the runner a linear step names,
    // by the identifier the configuration lists it under. ----
    external_runner: token,
    external_runner_file: integer,
    // ---- Workflow #501 S4 fix round 1 (contracts/linear-steps.md "External steps", "The host"):
    // how the handshake of an external step's program failed (`external_run_handshake_failed`),
    // and where its start or the wait for it stopped (`external_run_spawn_failed`,
    // `external_run_wait_failed`). ----
    external_handshake_failure: vocab(external_handshake_failure),
    external_run_stage: vocab(external_run_stage),
    // ---- Since 0.12.194 (contracts/linear-steps.md "External steps", "The adb guard"): why the
    // adb guard refused a command of an external step's program, beside `subcommand` its word and
    // `count` how often (`external_adb_command_refused`). ----
    adb_refusal: vocab(adb_refusal),
    // ---- SCAN-MEASURED (contracts/business-identity-consensus.md, the select step's budget): a
    // select's scan refused a later viewport by the need it measured (`required_ms` is that need,
    // not the declared one; `candidate_sample_budget_insufficient`). ----
    required_measured: boolean,
    // ---- Realtime S2 (`runtime-client` 33; contracts/runtime-interface.md, `RealtimeControl`):
    // why a game root's `realtime.json` or the package it names does not serve a realtime
    // declaration (`realtime_declaration_invalid`). ----
    realtime_problem: vocab(realtime_problem),
    // ---- The console's live view, S2 (the coordinator's rulings of 12-20 on S2, items 3 and 10;
    // contracts/live-view.md): the step of making a view's surface or writer that failed
    // (`live_view_surface_failed`), and the bytes the open views' surfaces map, beside `count`
    // the views (`live_view_surface_mapped`, `live_view_surface_released`, daemon lines only). ----
    live_view_surface_step: vocab(live_view_surface_step),
    mapped_bytes: integer,
    // ---- An iPhone's window (since 0.12.205; contracts/live-view.md): what of the phone kept it
    // from opening or its controller's action from being done (`live_view_phone_unready`). ----
    live_view_phone_state: vocab(live_view_phone_state),
    // ---- The pictures of a press on a window's live video (since 0.12.206): why one was not stored
    // (`live_view_after_picture_absent`). ----
    live_view_picture_absence: vocab(live_view_picture_absence),
    // ---- Control on a window's live video (since 0.12.206; contracts/live-view.md, "Control on the
    // live video"): in what the screen was not the one a press was for
    // (`live_view_control_geometry_changed`), what made it too late, beside `elapsed_ms` and
    // `limit_ms` (`live_view_control_video_late`), and why the video is none to press on
    // (`live_view_control_video_unusable`). ----
    live_view_geometry_part: vocab(live_view_geometry_part),
    live_view_late_cause: vocab(live_view_late_cause),
    live_view_video_problem: vocab(live_view_video_problem),
    // What a press was made on and where it went (`live_view_press_mapped`): the frame it named, by its
    // number and its geometry's on the window and by the stream's own, and the frame its picture is
    // of; the sizes of that frame, of the video's picture and of the device's screen, and how far into
    // the screen the video begins; each point of the gesture on the frame and on the device; how late
    // the frame came, for how long the screen had been another one, and how long ago the frame came;
    // and what became of its picture.
    live_view_press_picture: vocab(live_view_press_picture),
    frame_seq: integer,
    geometry_seq: integer,
    source_seq: integer,
    picture_frame_seq: integer,
    image_width: integer,
    image_height: integer,
    video_width: integer,
    video_height: integer,
    screen_width: integer,
    screen_height: integer,
    crop_left: integer,
    crop_top: integer,
    image_x: integer,
    image_y: integer,
    device_x: integer,
    device_y: integer,
    press_points: records(image_x, image_y, device_x, device_y),
    video_lag_ms: duration_ms,
    superseded_ms: duration_ms,
    frame_age_ms: duration_ms,
    // ---- The console's live view, the Lab's probe (since 0.12.183; the coordinator's rulings of
    // 12-20 on the probe, item 12; contracts/lab-two-entries.md §9.3): the step at which the
    // probe could not map or read the surface of the view it opened
    // (`lab_live_view_surface_unreadable`). ----
    live_view_probe_step: vocab(live_view_probe_step),
    // ---- The Lab's probe of a device window's control (since 0.12.205; contracts/lab-two-entries.md
    // §9.3): why its one tap was not sent (`lab_live_view_tap_not_sent`). ----
    live_view_tap_stop: vocab(live_view_tap_stop),
    // ---- Realtime S3 (contracts/runtime-interface.md, `RealtimeControl`): a realtime judgement
    // that pressed nothing for want of safe evidence or pressed without seeing its page in time
    // (`realtime_not_pressed`, `realtime_unconfirmed`): the click it was about, what the screen
    // lacked, the set, how many presses it sent and how many frames it read. ----
    realtime_press: vocab(realtime_press),
    realtime_evidence: vocab(realtime_evidence),
    realtime_set: id,
    presses: integer,
    captures: integer,
    // Realtime S3 fix round 1 (the coordinator's rulings of 12-20 on S3, items 3 and 4): the bound
    // that ended such a judgement.
    realtime_limit: vocab(realtime_limit),
    // ---- A press that resumes its battle first (since 0.12.195; contracts/lab-two-entries.md
    // §9.3): what the screen was when the press was not sent (`lab_realtime_press_not_sent`). ----
    realtime_screen: vocab(realtime_screen),
    // ---- A pause lifted by hand (since 0.12.183; contracts/policy-suspension.md, "Lifting
    // (R19)"): the closed word of why a person lifted a pause (`policy_task_pause_released`). ----
    lift_reason: vocab(lift_reason),
    // ---- A screen no page is recognised on (since 0.12.186; the coordinator's rulings of 12-25 on
    // the unknown screen, item 14; contracts/contained-page-observation.md): what a press on it
    // went by and whether the press before changed it (`contained_task_unknown_screen_pressed`),
    // why it was left (`contained_task_unknown_screen_left`), and how many close and choice words
    // it showed (`contained_task_unknown_screen_choice`). ----
    unknown_screen_gesture: vocab(unknown_screen_gesture),
    unknown_screen_stop: vocab(unknown_screen_stop),
    last_press_changed: boolean,
    close_words_shown: integer,
    choice_words_shown: integer,
    // ---- Since 0.12.196 (contracts/runtime-config.md, "The adb gate"): what keeps the adb gate from
    // its place or the adb server from its port (`adb_gate_not_standing`,
    // `adb_gate_server_unready`). ----
    adb_gate_trouble: vocab(adb_gate_trouble),
    // ---- Since 0.12.197 (contracts/runtime-config.md, "What the Runtime records of the gate"): why
    // the gate refuses a program and what that program asked of adb, never of which device
    // (`adb_gate_program_refused`, `adb_gate_refusals_counted`, `adb_gate_refusals_observed`). ----
    adb_gate_refusal: vocab(adb_gate_refusal),
    adb_request: vocab(adb_request),
    // ---- A ledger dump with a record closing a prior owner (since 0.12.195;
    // contracts/ledger-observer.md §9.4): why such a record was refused, beside `path` the dump
    // (`prior_epoch_close_admission_conflict`). ----
    prior_epoch_refusal: vocab(prior_epoch_refusal),
    // ---- The ledger's background check (since 0.12.196; contracts/ledger-observer.md §15): what an
    // open of the ledger needs to go on where the check before it stood. Every record the check
    // writes of itself carries all of it: the last record its pass authenticated, what comes next,
    // the end of the latest round (or, while none has ended, since when they are counted), when a
    // pass last ended and whether the one under way is that one, when a missing round was last said
    // and the latest interruption of a whole-file check. `check_missing` is the missing round's
    // alone: which part of it is. Since 0.12.200 also `check_tables_left`, the tables the round's
    // check of the whole database file has not found sound yet. ----
    check_position: integer,
    check_phase: vocab(ledger_check_phase),
    checked_at_unix_ms: unix_ms,
    unchecked_since_unix_ms: unix_ms,
    rows_checked_at_unix_ms: unix_ms,
    check_tail_only: boolean,
    check_tables_left: list(name),
    check_missing: vocab(ledger_check_part),
    overdue_said_unix_ms: unix_ms,
    interrupted_at_unix_ms: unix_ms,
    interrupted_by: vocab(ledger_check_interruption),
    // Since 0.12.205: how often in a row each table of `check_tables_left` was put off, and how often
    // for its estimate since it was last begun; the table a record is about; what its check is
    // expected to read and how long; and how fast the write-ahead log grows.
    check_deferrals: list(integer),
    check_not_begun: list(integer),
    check_table: name,
    check_read_bytes: integer,
    check_read_ms: duration_ms,
    wal_bytes_per_second: integer,
    // ---- Since 0.12.198 (contracts/capacity-admission.md, "While the gate is closed"): what the
    // volume that closed the disk capacity gate is used for, beside its `free_bytes` and the line
    // `limit_bytes` (`capacity_gate_closed`). ----
    capacity_purposes: list(vocab(capacity_purpose)),
    // ---- External runners L3 (since 0.12.198; contracts/install-cli.md, "The hosts placed in the
    // root"): what is wrong with the attachment a host is placed from, beside `install_refusal`
    // `runner_host_attachment_invalid` (`install_command_refused`). ----
    runner_host_problem: vocab(runner_host_problem),
    // ---- #285 S12 (since 0.12.205; contracts/capacity-admission.md, "How much is stored and how long
    // the disk lasts"): the days the free space of the state root's volume lasts at the growth of the
    // last day, beside `free_bytes` and that growth, and the line they are judged by
    // (`capacity_days_low`, `capacity_days_recovered`). ----
    days_left: integer,
    days_left_limit: integer,
    growth_bytes_per_day: integer,
    // ---- Workflow #531 (since 0.12.205; contracts/performance-timing-signals.md, "The parts of an
    // acquisition"): what captures measured of their own parts, summed up
    // (`capture_timing_summarized`): what the captures were taken for, and for each measure how many
    // frames gave it and its least, its median, its 95th percentile and its greatest value, in the
    // unit the measure's word ends in. ----
    capture_purpose: vocab(capture_purpose),
    capture_measure: vocab(capture_measure),
    measure_min: integer,
    measure_median: integer,
    measure_p95: integer,
    measure_max: integer,
    capture_measures: records(capture_measure, count, measure_min, measure_median, measure_p95, measure_max),
    // ---- Workflow #285, ledger holds (since 0.12.206; contracts/ledger-store.md, "Ledger holds"): what
    // the ledger does not have of the time a hold is to keep (`ledger_hold_range_unrecorded`), and, of an
    // exported one that begins after the ledger's last record (`ledger_sequence` its first), that
    // record's sequence. ----
    hold_range_problem: vocab(hold_range_problem),
    head_sequence: integer,
}

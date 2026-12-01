// SPDX-License-Identifier: AGPL-3.0-only

//! actinglab's outcome codes (Workflow #378). Every entry is listed in the fragment
//! `contracts/outcome-codes/actinglab.json`; the outcome guard (G1) checks both directions.

actingcommand_contract::outcome_codes! {
    /// actinglab's registered codes; the #389 U-0 block is registered ahead of the slice that
    /// emits it.
    // ---- #389 U-0 registrations (pending), emitted from U-3
    // (contracts/runtime-interface.md, "Outcome codes"). Nothing emits them yet.
    #[allow(dead_code)]
    pub(crate) enum ActinglabCode {
        /// Error. An offline package-tool command while Lab option one (authoring) is not
        /// installed (keys `operation`, `lab_option`).
        LabCommandOptionDisabled => "lab_command_option_disabled": error / none,
        // ---- end of #389 U-0 registrations
        // ---- #391 MCP-391b (pending)
        /// Error. `observe`'s Min output still exceeds its hard byte limit with every fact row
        /// and every projection entry omitted, so only the identity is left and it does not
        /// fit (keys `actual_bytes`, `limit_bytes`). An unknown page's near-miss candidates are
        /// cut first (marked `candidates_truncated`), so it means the identity itself does not
        /// fit (#411 A9).
        ObserveIdentityLimitExceeded => "observe_identity_limit_exceeded": error / none,
        // ---- end of #391 MCP-391b
        // ---- Workflow #308 SEL-L6a (pending): `actinglab replay --frames`.
        /// Error. The replayed run did not complete: it ended with the outcome the details carry
        /// as `end.outcome` (`offline_fixture_exhausted` when it needed a frame after the last).
        ReplayRunRefused => "replay_run_refused": error / none,
        /// Error. The `--frames` directory or one of its entries could not be listed.
        ReplayFramesUnreadable => "replay_frames_unreadable": error / none,
        /// Error. The `--frames` directory holds an entry that is not a PNG file.
        ReplayFramesInvalid => "replay_frames_invalid": error / none,
        /// Error. The `--facts` file could not be opened or read.
        ReplayFactsUnreadable => "replay_facts_unreadable": error / none,
        /// Error. The `--facts` file is not one complete instance fact answer of a Runtime.
        ReplayFactsInvalid => "replay_facts_invalid": error / none,
        // ---- end of SEL-L6a
        // ---- Workflow #308 SEL-L6b (pending): `actinglab replay --frames --select --scan`.
        /// Error. The replayed scan did not cover its list: the evaluator ended it before its
        /// coverage (the details carry the scan with its decision), or it failed with the
        /// outcome the details carry as `end.outcome` (`selection_scan_replay_frame_missing`
        /// when it needed a frame the sequence does not hold).
        ReplayScanRefused => "replay_scan_refused": error / none,
        /// Error. The `--scan` file could not be opened or read.
        ReplayScanUnreadable => "replay_scan_unreadable": error / none,
        /// Error. The `--scan` file is not one scan declaration of a select step.
        ReplayScanInvalid => "replay_scan_invalid": error / none,
        // ---- end of SEL-L6b
        // ---- Workflow #503 LIST-A3: `actinglab package list-check` (contracts/resource-readings.md,
        // "List readings", "Offline").
        /// Error. The check ran over the frames and the scan of a list reading it checked reached
        /// the list's end with the list not whole: a position unread, two positions of one key or a
        /// position past the list's bound (each step's miss in the details, with every position
        /// it read). A scan that failed before the end answers its own code instead.
        PackageListCheckNotWhole => "package_list_check_not_whole": error / none,
        // ---- end of LIST-A3
        // ---- Workflow #331 RSU-1 (pending): `actinglab recognition-regression`.
        /// Error. An `--evidence` file could not be opened or read.
        RecognitionRegressionEvidenceUnreadable => "recognition_regression_evidence_unreadable": error / none,
        /// Error. An `--evidence` file is not one page of a run's evidence (`request_id`, and
        /// `steps` with their frame references), or its pages are of different runs, or it names
        /// no frame.
        RecognitionRegressionEvidenceInvalid => "recognition_regression_evidence_invalid": error / none,
        /// Error. The ledger of `--state-root` could not be opened, is incomplete, or the run's
        /// events or an artifact could not be read.
        RecognitionRegressionLedgerUnreadable => "recognition_regression_ledger_unreadable": error / none,
        /// Error. A frame reference of the evidence names no verified capture frame of the run in
        /// the ledger of `--state-root`.
        RecognitionRegressionFrameUnknown => "recognition_regression_frame_unknown": error / none,
        /// Error. A referenced frame's material is not a PNG image, does not read or does not
        /// decode.
        RecognitionRegressionFrameInvalid => "recognition_regression_frame_invalid": error / none,
        // ---- end of RSU-1
        // ---- Workflow #390 TOOL-1 (pending): `actinglab package fmt` and `package edit`.
        /// Error. `package fmt --check` found JSON files of the content directory that are not
        /// in the canonical serialization; nothing was written.
        PackageFmtCheckFailed => "package_fmt_check_failed": error / none,
        /// Error. `package fmt` could not write a reformatted file over the old one.
        PackageFmtWriteFailed => "package_fmt_write_failed": error / none,
        /// Error. The edits of `package edit` are not an edit list, or an edit names a file the
        /// package does not hold or that is not JSON, or its path is not a JSON pointer.
        PackageEditPatchInvalid => "package_edit_patch_invalid": error / none,
        /// Error. An edit's JSON pointer does not name a place its operation can take.
        PackageEditPointerUnresolved => "package_edit_pointer_unresolved": error / none,
        /// Error. The edited package fails structural admission; nothing was written.
        PackageEditAdmissionRefused => "package_edit_admission_refused": error / none,
        /// Error. `package edit` could not write an edited file over the old one.
        PackageEditWriteFailed => "package_edit_write_failed": error / none,
        // ---- end of TOOL-1
        // ---- Workflow #410 item 1 (pending): observe and do say what their frame is.
        /// Warning. `observe --preview` or a performed `do` could not export a frame: reading the
        /// Runtime's verified frame, encoding its JPEG preview or writing the frame or the
        /// preview into the Lab frame directory failed. The answer still succeeds and carries,
        /// in place of the part not written, `failure {code, path?, raw_text?}` (keys `path`,
        /// `raw_text`).
        LabFrameExportFailed => "lab_frame_export_failed": warning / none,
        // ---- end of #410 item 1
        // ---- Workflow #390 nine6 (pending): `resource validate` reads a pools document.
        /// Warning. A `ledger_fact` pool of a validated pools document that nothing in the
        /// repository publishes: no reading mark (its `fact_key` or `capacity_fact_key`) and no
        /// adjustment of an operation writes the pool's key, or the pool is not of instance
        /// scope, which is the only scope a reading or an adjustment writes. The validation
        /// still succeeds (keys `path`, `json_pointer`, `fact_key`).
        ResourcePoolProducerMissing => "resource_pool_producer_missing": warning / none,
        /// Workflow #357 DB-2 (TB5): a document's table has no row for identities of its layout.
        ResourceTableIdentityUncovered => "resource_table_identity_uncovered": warning / none,
        // ---- end of nine6
        // ---- #411 RV-1 (pending): `actinglab resource verify` (contracts/resource-verify.md).
        /// Success. Every step of `resource verify` passed (keys `step_count`).
        ResourceVerifyPassed => "resource_verify_passed": success / none,
        /// Error. One or more steps failed; the causes are each failed step's first failure,
        /// with `step` (keys `failed_step_count`).
        ResourceVerifyFailed => "resource_verify_failed": error / none,
        /// Error. `--work`, `--report` or `<report>.part` exists, or its parent does not; nothing
        /// was read or written (keys `path`).
        ResourceVerifyOutputExists => "resource_verify_output_exists": error / none,
        /// Error. git could not start or exited with a code that is no answer; the cause is the
        /// OS failure or git's stderr as `raw_text` (keys `git_command`, `exit_code`, `step`).
        ResourceVerifyGitFailed => "resource_verify_git_failed": error / none,
        /// Error. `--repo` is not the top of a work tree, HEAD is no commit, or `--commit` is not
        /// HEAD (keys `repo`, `checkout_problem`, `step`).
        ResourceVerifyCheckoutInvalid => "resource_verify_checkout_invalid": error / none,
        /// Error. The checkout is not the commit's clean tree (keys `path_count`, `first_path`,
        /// `dirty_problem`, `step`).
        ResourceVerifyCheckoutDirty => "resource_verify_checkout_dirty": error / none,
        /// Error. `--base` names no commit, or one that is not an ancestor of HEAD (keys `base`,
        /// `base_problem`, `step`).
        ResourceVerifyBaseInvalid => "resource_verify_base_invalid": error / none,
        /// Error. The `BUILD-MANIFEST.json` beside the executable names other bytes or another
        /// commit, or does not read (keys `manifest_path`, `tools_problem`, `step`).
        ResourceVerifyToolsMismatch => "resource_verify_tools_mismatch": error / none,
        /// Error. The repository's layout or a pack's identity breaks a rule of the bundle
        /// source (keys `path`, `layout_problem`, `step`).
        ResourceVerifyLayoutInvalid => "resource_verify_layout_invalid": error / none,
        /// Error. A tracked pack or procedure-manifest JSON carries a pin member (keys `path`,
        /// `json_pointer`, `member`, `step`).
        ResourceVerifyPinCommitted => "resource_verify_pin_committed": error / none,
        /// Error. The bundle `package bundle` wrote is not the source it was given (keys `path`,
        /// `bundle_problem`, `step`).
        ResourceVerifyBundleMismatch => "resource_verify_bundle_mismatch": error / none,
        /// Error. The zip does not read back as written (keys `entry`, `readback_problem`,
        /// `step`).
        ResourceVerifyReadbackMismatch => "resource_verify_readback_mismatch": error / none,
        /// Error. The report could not be written; stdout still carries it (keys `path`).
        ResourceVerifyReportWriteFailed => "resource_verify_report_write_failed": error / none,
        // Workflow #434 LAB-2 fix 1: `resource_check_release_retired` is retired in 0.12.47 with
        // the word `resource check-release` (catalog `status` `retired`).
        // ---- end of #411 RV-1
        // ---- Workflow #464 P2 (pending): `actinglab standard-pack build`
        // (contracts/resource-verify.md, "`standard-pack build`").
        /// Error. `--out` names a file, a directory that is not empty, a path whose parent is no
        /// directory, or a place inside `--repo`; nothing was read or written (keys `path`).
        ResourceBuildOutputInvalid => "resource_build_output_invalid": error / none,
        /// Error. The steps of `resource verify` did not all pass; the cause is their outcome
        /// (`resource_verify_failed`, or the code of the precondition that failed), and nothing
        /// of the product was written (keys `failed_step_count`).
        ResourceBuildFailed => "resource_build_failed": error / none,
        /// Error. A file of the product (the zip's copy, `SHA256SUMS`, `build.json`) could not be
        /// written under its `.part` name or renamed to its final name, or the steps' zip no
        /// longer reads as they wrote it; the files already written stay (keys `path`). Fix round
        /// 1: the three codes take the prefix `resource_` of the Lab's fragment, as
        /// `resource verify`'s own do (`standard_pack_` is the contract's and the host's).
        ResourceBuildWriteFailed => "resource_build_write_failed": error / none,
        // ---- end of #464 P2
        // ---- Workflow #463 S3-7 fix round 2 (pending): `standard-pack build` answers the
        // readiness of its installed root (contracts/resource-verify.md, "`standard-pack build`").
        /// Warning. The product is written and the readiness function refused the installed root
        /// the steps laid out: the answer has no readiness, its `readiness_refused` is the
        /// refusal, and the build succeeded (keys `path`; the cause the refusal's own code).
        ResourceBuildReadinessRefused => "resource_build_readiness_refused": warning / none,
        // ---- end of #463 S3-7
        // ---- #463 RC-1 (pending): `actinglab resource regression`
        // (contracts/resource-regression-case.md, "The operation").
        /// Error. At least one regression case of the checkout failed; every selected case was run.
        /// Fix round 1: the details are the counts and the short rows of the first cases that did
        /// not pass, failed first, at most `ROWS_LISTED_MAX` (no keys). Exit 1 on actinglab's own
        /// line, 2 on the `--via` line.
        ResourceRegressionFailed => "resource_regression_failed": error / none,
        /// Warning. #463 RC-1 fix round 1: cases of the run are partial: what ran passed and
        /// something did not run (key `count`: how many); a run with no failed case succeeds.
        ResourceRegressionPartial => "resource_regression_partial": warning / none,
        // ---- end of #463 RC-1
        // ---- Workflow #411 B34 (slice E4, pending): `package check` warns on a click box of one
        // point.
        /// Warning. `package check` admitted the package, and an operation's click declares a
        /// box of one point: a `point` click, a long press without a box, or a `rect`,
        /// `specific_rect` or long-press box of 1×1. The package still passes (keys
        /// `pack_operation_id`, `box_x`, `box_y`, `box_width`, `box_height`).
        PackageCheckClickBoxSinglePoint => "package_check_click_box_single_point": warning / none,
        // ---- end of B34
        // ---- Workflow #482 SC (pending): `package check` warns on a scan's step beyond its window.
        /// Warning. `package check` admitted the package, and an operation's scan (a select step's
        /// or a list reading's) declares an advance whose largest step exceeds the window of its
        /// step, the kernel's `overlap_window` of the scan's declaration: past it two neighbouring
        /// viewports share the rows an alignment needs or not by where the rows lie. The package
        /// still passes (keys `pack_operation_id`, `gap_px`: by how many pixels).
        PackageCheckScanStepBeyondOverlap => "package_check_scan_step_beyond_overlap": warning / none,
        // ---- end of #482 SC
        // ---- Workflow #433 LABDO-1 (pending): a Lab operation the Runtime answered.
        /// Error. Online `do --capture` sent its request and the Runtime answered it, then a
        /// check of the runtime client after the receipt failed (its event queries or its
        /// evidence check). The operation ran as the receipt reports: the
        /// details carry the receipt's `req_id`, `correlation_id` and `receipt_state`, the
        /// `effect` and `executed` its record reports, its `failure` when it reports one, and the
        /// client's `client_code` and `client_message` (keys `req_id`, `receipt_state`,
        /// `client_code`). Workflow #434 LAB-2b: on the command line the CLI module's line exits
        /// 1 with it, its details nested whole; a `--via` line (MCP's actinglab child) exits 5.
        LabOperationCheckFailed => "lab_operation_check_failed": error / none,
        // ---- end of LABDO-1
        // Workflow #434 LAB-5G1b: `lab_operation_completed` (LAB-2) is registered in
        // `crates/lab-ops` (`ActingctlCode::LabOperationCompleted`), its fragment owner
        // `actingctl`'s, so that every program that serves a row through the operation layer
        // answers it; actinglab's own commands answer it from there.
    }
}

// ---- #411 RV-1: the vocabularies of `resource verify`'s values (contracts/resource-verify.md).
actingcommand_contract::outcome_vocabulary! {
    /// The steps of `resource verify`, in the order they run (vocabulary
    /// `resource_verify_step`).
    pub(crate) enum VerifyStep: "resource_verify_step" {
        /// The build that runs: its head and its executable's bytes.
        Tools => "tools",
        /// The precondition: the commit's clean tree.
        Checkout => "checkout",
        /// The declaration selection, read by `resource validate`'s reader.
        Declarations => "declarations",
        /// The committed pin members.
        Pins => "pins",
        /// Every pack admitted as `package preflight` admits it, and its identity.
        Admission => "admission",
        /// `package fmt --check` of every pack.
        Format => "format",
        /// The bundle, its zip, its read-back and its installed root.
        Bundle => "bundle",
    }
}

actingcommand_contract::outcome_vocabulary! {
    /// The read-only git command that failed (vocabulary `git_command`).
    pub(crate) enum GitCommand: "git_command" {
        RevParse => "rev_parse",
        MergeBase => "merge_base",
        Status => "status",
        LsFiles => "ls_files",
        HashObject => "hash_object",
        Diff => "diff",
    }
}

actingcommand_contract::outcome_vocabulary! {
    /// Why `--repo` is no checkout of the commit (vocabulary `checkout_problem`).
    pub(crate) enum CheckoutProblem: "checkout_problem" {
        NotTopLevel => "not_top_level",
        HeadNotCommit => "head_not_commit",
        CommitMismatch => "commit_mismatch",
    }
}

actingcommand_contract::outcome_vocabulary! {
    /// How the checkout differs from the commit's tree (vocabulary `dirty_problem`).
    pub(crate) enum DirtyProblem: "dirty_problem" {
        TrackedChange => "tracked_change",
        Untracked => "untracked",
        IgnoredInReadPath => "ignored_in_read_path",
        BlobMismatch => "blob_mismatch",
    }
}

actingcommand_contract::outcome_vocabulary! {
    /// Why `--base` is refused (vocabulary `base_problem`).
    pub(crate) enum BaseProblem: "base_problem" {
        Unresolved => "unresolved",
        NotAncestor => "not_ancestor",
    }
}

actingcommand_contract::outcome_vocabulary! {
    /// What the build manifest beside the executable does not confirm (vocabulary
    /// `tools_problem`).
    pub(crate) enum ToolsProblem: "tools_problem" {
        ExecutableSha256 => "executable_sha256",
        Commit => "commit",
        ManifestInvalid => "manifest_invalid",
    }
}

actingcommand_contract::outcome_vocabulary! {
    /// Which rule of the bundle source the repository breaks (vocabulary `layout_problem`).
    pub(crate) enum LayoutProblem: "layout_problem" {
        ApplicationsMissing => "applications_missing",
        MaintenanceMissing => "maintenance_missing",
        PacksMissing => "packs_missing",
        PacksEntryInvalid => "packs_entry_invalid",
        PackNameMismatch => "pack_name_mismatch",
        PackGameMismatch => "pack_game_mismatch",
        PackServerUndeclared => "pack_server_undeclared",
    }
}

actingcommand_contract::outcome_vocabulary! {
    /// How the written bundle differs from its source (vocabulary `bundle_problem`).
    pub(crate) enum BundleProblem: "bundle_problem" {
        IndexSchema => "index_schema",
        MaintenanceDiffers => "maintenance_differs",
        ApplicationsDiffers => "applications_differs",
        SourceDiffers => "source_differs",
        PackListDiffers => "pack_list_differs",
        PackCopyDiffers => "pack_copy_differs",
        PackCountsDiffer => "pack_counts_differ",
        DefaultPackageUnmatched => "default_package_unmatched",
        RootFileDiffers => "root_file_differs",
        RootFilesUnread => "root_files_unread",
    }
}

actingcommand_contract::outcome_vocabulary! {
    /// How the zip reads back (vocabulary `readback_problem`).
    pub(crate) enum ReadbackProblem: "readback_problem" {
        EntrySetDiffers => "entry_set_differs",
        BytesDiffer => "bytes_differ",
        InterfacesDiffers => "interfaces_differs",
    }
}
// ---- end of #411 RV-1

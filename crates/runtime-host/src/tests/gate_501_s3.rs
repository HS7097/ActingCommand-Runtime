// SPDX-License-Identifier: AGPL-3.0-only

// Workflow #501 S3 (contracts/linear-steps.md, "External steps"; contracts/policy-suspension.md,
// "detail′" and "Which failures accumulate"; the coordinator's ruling E4), the host's half of a
// step whose process exited with another code than 0: the kernel ends its run with
// `external_run_exit_nonzero`, its detail `operation=<id> runner=<id> exit_code=<code>`. A
// scheduled run's failure identity keeps the runner and the exit code of that detail (detail′), so
// two exit codes, or two runners, are two identities, and the failure accumulates in the `main`
// scope outside a restart segment: rerun at once, and the same identity again pauses the pair
// until the package's content changes.

use crate::failure_identity::{failure_accumulates, failure_detail_fingerprint, failure_key};
use actingcommand_contract::outcome::CodeStr;
use actingcommand_execution_kernel::ExecutionKernelCode;

// The detail of `runner`'s step `run` that exited with `exit_code`.
fn detail(runner: &str, exit_code: i32) -> String {
    format!("operation=run runner={runner} exit_code={exit_code}")
}

// The failure key of that failure in the `main` scope.
fn key(code: &CodeStr, runner: &str, exit_code: i32) -> String {
    let kept = failure_detail_fingerprint(Some(detail(runner, exit_code).as_str()));
    failure_key(code, "main", "run", &kept)
}

#[test]
fn s3_the_failure_identity_keeps_the_runner_and_the_exit_code_and_accumulates() {
    let code = CodeStr::from(ExecutionKernelCode::ExternalRunExitNonzero.code());
    assert_eq!(
        failure_detail_fingerprint(Some(detail("stage_runner", 2).as_str())),
        detail("stage_runner", 2),
        "every fragment is kept"
    );
    assert_eq!(key(&code, "stage_runner", 2), key(&code, "stage_runner", 2));
    assert_ne!(key(&code, "stage_runner", 2), key(&code, "stage_runner", 3));
    assert_ne!(key(&code, "stage_runner", 2), key(&code, "other_runner", 2));
    assert!(failure_accumulates(&code, "main", false));
}

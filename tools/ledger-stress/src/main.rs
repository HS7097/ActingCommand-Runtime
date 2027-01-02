// SPDX-License-Identifier: AGPL-3.0-only

//! `ledger-stress --help` says what it takes; the library says what it does.

use actingcommand_ledger_stress::error::REFUSED;
use std::process::ExitCode;

/// A limit was crossed, what it limits was never measured, or a brake stopped the run.
const NOT_WITHIN: u8 = 3;

fn main() -> ExitCode {
    let arguments = std::env::args_os()
        .skip(1)
        .map(|argument| argument.into_string())
        .collect::<Result<Vec<_>, _>>();
    let arguments = match arguments {
        Ok(arguments) => arguments,
        Err(argument) => {
            eprintln!("ERROR ledger-stress: {argument:?} is no Unicode text");
            return ExitCode::from(REFUSED);
        }
    };
    match actingcommand_ledger_stress::run(&arguments) {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => ExitCode::from(NOT_WITHIN),
        Err(error) => {
            eprintln!("ERROR ledger-stress: {error}");
            if error.is_refusal() {
                ExitCode::from(REFUSED)
            } else {
                ExitCode::FAILURE
            }
        }
    }
}

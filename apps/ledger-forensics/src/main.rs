// SPDX-License-Identifier: AGPL-3.0-only

fn main() {
    // Since 0.12.200 a program of an A/B installation is refused.
    if let Err(error) = actingcommand_contract::refuse_ab_process() {
        eprintln!("FATAL actingledger: {error}");
        std::process::exit(1);
    }
    if let Err(error) = actingledger::run_env() {
        eprintln!("actingledger: {error}");
        std::process::exit(1);
    }
}

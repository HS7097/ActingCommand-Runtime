// SPDX-License-Identifier: AGPL-3.0-only

//! Since 0.12.196 (`contracts/runtime-config.md`, "The adb gate"): the Runtime's part in keeping the
//! adb gate, the program that stands on adb's own port once the adb server is on another
//! (`actingcommand_adb_gate_link`, which the watchdog's tick goes by too).
//!
//! At its start, once it holds its owner lock ([`start_host`]), the Runtime looks whether the
//! installation's gate stands and starts it where it does not, on a thread of its own: nothing of the
//! start waits for it, and a gate that cannot be had stops nothing, since the Runtime's own adb goes to
//! the server's port directly. The thread then holds the gate's control channel, whose end is the
//! gate's, and looks again at once, not at the watchdog's next minute; a gate that ends again and again
//! is started with growing rests between.
//!
//! A gate that is started begins with the configuration file's rules. The ones in effect, which an
//! instruction may have changed, the host tells it, as it does the gate that stands already
//! (`crates/runtime-host/src/host/adb_gate.rs`): within seconds, but during the Runtime's own start once
//! that is through, since the values of instructions are known only then. Nothing is told here.
//!
//! **While the adb server is on adb's own port, the default, there is no thread and nothing is done.**
//! A Runtime that runs from no installation has no gate to start either.

use crate::{daemon_lines, write_stderr};
use actingcommand_adb_gate_link::{self as link, AdbGateTrouble, Kept, RulesFor, Trouble};
use actingcommand_contract::adb_child::DEFAULT_ADB_SERVER_PORT;
use actingcommand_contract::outcome::Outcome;
use actingcommand_runtime_config::adb_gate::AdbGateConfig;
use actingcommand_runtime_host::{
    ExecutionBackendProvider, ProviderStartup, RuntimeHost, RuntimeHostConfig, RuntimeHostResult,
};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

/// How long the Runtime rests before it looks again, by how many gates in a row did not stand for
/// [`STOOD`]: none before the first look after one that did.
const RESTS: [Duration; 5] = [
    Duration::ZERO,
    Duration::from_secs(1),
    Duration::from_secs(5),
    Duration::from_secs(30),
    Duration::from_secs(60),
];
const STOOD: Duration = Duration::from_secs(60);

/// What looking after the gate asks of the machine; a test passes its own.
pub(crate) trait Upkeep {
    /// Looks whether the gate stands and starts it where it does not.
    fn keep(&self) -> Kept;
    /// Returns once the gate that stands ended; how long that was.
    fn stands(&self) -> Duration;
    fn rest(&self, time: Duration);
    fn say(&self, outcome: &Outcome);
    fn goes_on(&self) -> bool;
}

struct Installed {
    root: PathBuf,
    gate: AdbGateConfig,
}

impl Upkeep for Installed {
    fn keep(&self) -> Kept {
        let gate = &self.gate;
        link::keep(
            self.root.clone(),
            gate.server_port,
            &gate.rules,
            RulesFor::AStart,
        )
    }

    fn stands(&self) -> Duration {
        let from = Instant::now();
        link::stands_until_it_ends();
        from.elapsed()
    }

    fn rest(&self, time: Duration) {
        thread::sleep(time);
    }

    fn say(&self, outcome: &Outcome) {
        write_stderr(&daemon_lines(outcome, None));
    }

    fn goes_on(&self) -> bool {
        true
    }
}

/// Starts the host of `config`, whose devices `assemble` opens. `look_after` runs before that and once
/// the host holds its owner lock: a gate that is started ends the adb server on adb's own port, which
/// may be the one a Runtime that has the lock uses. A process that finds the lock held ends as ever,
/// with neither of the two run.
pub(crate) fn start_host(
    config: RuntimeHostConfig,
    look_after: impl FnOnce(),
    assemble: impl FnOnce(
        &mut ProviderStartup<'_>,
    ) -> RuntimeHostResult<Arc<dyn ExecutionBackendProvider>>,
) -> RuntimeHostResult<RuntimeHost> {
    RuntimeHost::start_with_provider(config, |startup| {
        look_after();
        assemble(startup)
    })
}

/// The installation whose gate the Runtime keeps; none on adb's own port, and none outside one.
pub(crate) fn kept_for(server_port: u16, install_root: Option<&Path>) -> Option<&Path> {
    install_root.filter(|_| server_port != DEFAULT_ADB_SERVER_PORT)
}

/// Looks after the gate of the installation at `install_root`, as the section `gate` of its
/// configuration has it, for as long as the process runs, where there is to be one ([`kept_for`]).
pub(crate) fn look_after(gate: &AdbGateConfig, install_root: Option<&Path>) {
    let Some(root) = kept_for(gate.server_port, install_root) else {
        return;
    };
    let installed = Installed {
        root: root.to_owned(),
        gate: gate.clone(),
    };
    let started = thread::Builder::new()
        .name("adb-gate-keeper".to_owned())
        .spawn(move || look_after_with(&installed));
    if let Err(error) = started {
        let refused = Trouble::of(AdbGateTrouble::StartRefused).with_os_error(
            error
                .raw_os_error()
                .and_then(|number| u32::try_from(number).ok()),
        );
        write_stderr(&daemon_lines(&refused.not_standing(), None));
    }
}

/// [`look_after`] on `upkeep`. What is said once is not said again while it lasts.
pub(crate) fn look_after_with(upkeep: &dyn Upkeep) {
    let mut said: Vec<Outcome> = Vec::new();
    let mut early = 0;
    while upkeep.goes_on() {
        let kept = upkeep.keep();
        for outcome in kept.said.iter().filter(|outcome| !said.contains(outcome)) {
            upkeep.say(outcome);
        }
        said = kept.said;
        let stood = if kept.status.is_some() {
            upkeep.stands()
        } else {
            Duration::ZERO
        };
        early = if stood >= STOOD {
            0
        } else {
            (early + 1).min(RESTS.len() - 1)
        };
        upkeep.rest(RESTS[early]);
    }
}

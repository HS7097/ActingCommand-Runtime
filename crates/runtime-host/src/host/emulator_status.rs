// SPDX-License-Identifier: AGPL-3.0-only

//! A status that contradicts itself (since 0.12.205; `contracts/emulator-control.md`, "A status that
//! contradicts itself").
//!
//! An emulator whose launch passes the vendor tool's own bound comes up all the same, but the tool
//! keeps the launch error it noted and denies from then on that Android started, until the emulator is
//! next shut down. Taken at its word, such an emulator got no work and no restart for as long as it ran.
//!
//! - **Which answer.** One that denies Android while it carries a launch error, a finished start of the
//!   tool's own and an ADB port ([`InstanceState::started_despite_launch_error`]). Every other answer is
//!   read as it stands, and nothing is asked for it.
//! - **After the name, never before** (`emulator_name.rs`). A caller settles an answer only once
//!   [`HostShared::judge_emulator_state`] or [`HostShared::check_emulator_identity`] found it to be of
//!   the instance's own emulator. One without a name, or of another emulator, is left as it is: no port
//!   of an emulator that is not known to be the instance's is asked for anything.
//! - **ADB decides** ([`HostShared::settle_emulator_status`]): one probe at the port the answer gives, as
//!   the ADB baseline's are, within [`REPORTED_ADB_PROBE`]. Answered, the emulator is on and the caller
//!   goes on with `android_started` true; silent, it is as the tool says. The watch's polls, a self-check's
//!   first read, a claim's last read before its start or recognition, the read before a start is sent and
//!   the one after a failed control ask so. A window asks nothing of its own and goes by what these found.
//! - **Said once** ([`HostShared::note_contradicted_status`]): `emulator_status_contradictory` (warning)
//!   under the instance and as a report line, once for as long as the tool goes on so and ADB's answer
//!   stays the same. A consistent answer, or a stop that worked, ends the stretch.

use super::*;
use crate::InstanceState;
use crate::codes::{EmulatorWatchLocation, HostCode, HostLocation};
use actingcommand_contract::outcome::Outcome;

/// Where the stretches are kept: beside the watch's own.
const AT: EmulatorWatchLocation = EmulatorWatchLocation::Watch;

/// The longest the one probe takes: within what a control's key is renewed to for its step
/// (`emulator_instance::control_step_ms` and the margin), before its command and after it failed.
const REPORTED_ADB_PROBE: Duration = Duration::from_secs(5);

impl HostShared {
    /// Module documentation ("ADB decides"): settles `state`, an answer for the number of `instance_id`
    /// (`alias`) found to be of its own emulator. The caller holds the instance's admission guard or its
    /// key. An adb child the probe leaves unconfirmed fences the instance, as every ADB check's does.
    pub(super) fn settle_emulator_status(
        &self,
        instance_id: InstanceId,
        alias: &str,
        state: &mut InstanceState,
    ) -> RuntimeHostResult<()> {
        let Some(adb_port) = state
            .adb_port
            .filter(|_| state.started_despite_launch_error())
        else {
            return self.end_contradicted_status(instance_id);
        };
        let stopped = || self.fatal.is_shutdown_requested();
        let deadline = Instant::now() + REPORTED_ADB_PROBE;
        let silent = match self
            .execution()?
            .probe_reported_adb_until(alias, adb_port, deadline, &stopped)
        {
            Ok(()) => {
                state.android_started = true;
                None
            }
            // A shutdown ended the probe: nothing was learnt.
            Err(_) if stopped() => return Ok(()),
            Err(error) => {
                let failure = RuntimeHostError::execution(HostLocation::ProbeAdbBaseline, &error);
                Some(
                    if error.resource_quiescence() == Some(ResourceQuiescence::Unconfirmed) {
                        let links = self.emulator_watch_links(instance_id)?;
                        self.settle_unconfirmed_adb(failure, instance_id, links)?
                            .outcome()
                    } else {
                        failure.record_outcome()
                    },
                )
            }
        };
        self.note_contradicted_status(instance_id, alias, adb_port, state.launch_err_code, silent)
    }

    /// Module documentation ("Said once"): the tool still carries `launch_err_code` for `instance_id`
    /// (`alias`) although it says that the start finished, and ADB answered at `adb_port` or (`silent`,
    /// why not) did not.
    pub(super) fn note_contradicted_status(
        &self,
        instance_id: InstanceId,
        alias: &str,
        adb_port: u16,
        launch_err_code: i64,
        silent: Option<Outcome>,
    ) -> RuntimeHostResult<()> {
        let running = silent.is_none();
        if !lock(&self.emulator_watch, AT)?.note_contradicted(instance_id, running) {
            return Ok(());
        }
        let outcome = Outcome::new(HostCode::EmulatorStatusContradictory)
            .alias(alias)
            .launch_error_code(launch_err_code)
            .adb_port(adb_port)
            .running(running);
        let outcome = match silent {
            Some(cause) => outcome.caused_by(cause),
            None => outcome,
        };
        self.record_emulator_watch(instance_id, outcome)
    }

    /// The emulator of `instance_id` was told of without contradiction, or is stopped.
    pub(super) fn end_contradicted_status(&self, instance_id: InstanceId) -> RuntimeHostResult<()> {
        lock(&self.emulator_watch, AT)?.note_uncontradicted(instance_id);
        Ok(())
    }

    /// Whether ADB answered when a contradictory status of `alias` was last settled: what a window,
    /// which holds neither admission nor key, goes by.
    pub(super) fn contradicted_status_runs(&self, alias: &str) -> RuntimeHostResult<bool> {
        let instance_id = lock(&self.registered_instances, AT)?
            .values()
            .find(|instance| instance.instance_alias == alias)
            .map(RegisteredInstance::instance_id);
        match instance_id {
            Some(instance_id) => {
                Ok(lock(&self.emulator_watch, AT)?.contradicted_running(instance_id))
            }
            None => Ok(false),
        }
    }
}

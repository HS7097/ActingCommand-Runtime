// SPDX-License-Identifier: AGPL-3.0-only

//! The outcome codes of the adb gate and of keeping it, listed in the fragment
//! `contracts/outcome-codes/adb-gate-link.json`; the outcome guard (G1) checks both directions. The
//! watchdog writes them in its log, the Runtime in its daemon's log and, since 0.12.197, in the ledger.

actingcommand_contract::outcome_codes! {
    /// What became of the gate.
    pub enum AdbGateCode {
        /// A gate was started (`pid`, `program`) and answers.
        AdbGateStarted => "adb_gate_started": info / none,
        /// The installation's gate does not stand on adb's own port (`adb_gate_trouble`).
        AdbGateNotStanding => "adb_gate_not_standing": warning / none,
        /// The Runtime could not open or keep the gate's device registration channel
        /// (`adb_gate_trouble`, `os_error` where known).
        AdbGateRegistryUnavailable => "adb_gate_registry_unavailable": warning / none,
        /// The gate found no adb server of its own on the configured port and could not start one
        /// (`adb_gate_trouble`).
        AdbGateServerUnready => "adb_gate_server_unready": warning / none,
        /// The gate ended an adb server that was not the real one, on adb's own port to have it or
        /// (since 0.12.198) another program's on any other port, the first of that program (`pid`,
        /// `program`, `adb_port`, `at_unix_ms`; `count`, how many it ended since it was started).
        AdbGateServerClosed => "adb_gate_server_closed": warning / none,
        /// Since 0.12.198: the adb servers of one program the gate ended on other ports than adb's own,
        /// counted since it began (`count`, the last `at_unix_ms`; the last one's `program` and
        /// `adb_port`); without a program, those of the programs that have no record of their own.
        AdbGateClosesCounted => "adb_gate_closes_counted": info / none,
        /// Since 0.12.198: the gate left what is, or may be, another program's adb server on another
        /// port than adb's own (`adb_gate_trouble`, `at_unix_ms`; `pid`, `program`, `adb_port` and
        /// `os_error` where they are known).
        AdbGateServerLeft => "adb_gate_server_left": warning / none,
        /// The gate refused a program for a reason it had not refused it for (`adb_gate_refusal`,
        /// `adb_request`, `adb_path` the protected adb, `at_unix_ms`; `program` and `actual_sha256`
        /// where they could be told).
        AdbGateProgramRefused => "adb_gate_program_refused": warning / none,
        /// Refusals of one program for one reason, counted since the gate began (`count`, the last
        /// `at_unix_ms`; `adb_gate_refusal`, and `program` where it could be told); without a reason,
        /// those of the programs that have no record of their own.
        AdbGateRefusalsCounted => "adb_gate_refusals_counted": info / none,
        /// The same of a program the gate let through because its mode only observes.
        AdbGateRefusalsObserved => "adb_gate_refusals_observed": info / none,
        /// The gate had the real adb server started (`pid`, `adb_port`, `at_unix_ms`).
        AdbGateServerStarted => "adb_gate_server_started": info / none,
        /// The gate found the real adb server there and took it on (`pid`, `adb_port`, `at_unix_ms`).
        AdbGateServerTakenOn => "adb_gate_server_taken_on": info / none,
        /// A gate took an earlier one's place (`pid`, `at_unix_ms`; `replaced_pid` the earlier one).
        AdbGateRelieved => "adb_gate_relieved": info / none,
        /// The gate had no room to keep `count` of what it did or first refused until it was recorded.
        AdbGateNewsLost => "adb_gate_news_lost": warning / none,
        /// The Runtime could not secure a machine-wide job or report an external step's loan
        /// (`pack_operation_id`, `external_runner`, `adb_gate_trouble`). Only `job_unnamed` blocks startup.
        AdbGateStepUntold => "adb_gate_step_untold": warning / none,
    }
}

actingcommand_contract::outcome_vocabulary! {
    /// Why the gate refuses a request, or would (vocabulary `adb_gate_refusal`).
    #[derive(serde::Serialize, serde::Deserialize)]
    #[serde(rename_all = "snake_case")]
    pub enum AdbGateRefusal: "adb_gate_refusal" {
        /// It touches the server every device is reached through, which nobody may.
        WholeServer => "whole_server",
        /// It is no request of adb's protocol.
        NoRequest => "no_request",
        /// An adb that is not the protected one asks.
        OtherAdb => "other_adb",
        /// An adb asks while none passes, for what is wrong with the protected one's file.
        NoProtectedAdb => "no_protected_adb",
        /// The adb server itself asks, for a device with a way back to the gate.
        TheServer => "the_server",
        /// An unlisted direct client asks for a device the Runtime manages.
        NotListed => "not_listed",
        /// The request cannot be tied to one device.
        TargetUnknown => "target_unknown",
        /// The gate needs to know whether the Runtime manages that device and cannot tell.
        RegistryUnavailable => "registry_unavailable",
        /// Nobody can say which program asks.
        Untold => "untold",
        /// Since 0.12.198: a program of an external step asks for what the step does not lend it
        /// (`adb_refusal`).
        ExternalStep => "external_step",
        /// Since 0.12.198: a program of an external step asks, and no Runtime says now which device that
        /// step lends.
        ExternalStepUntold => "external_step_untold",
    }
}

actingcommand_contract::outcome_vocabulary! {
    /// What keeps the gate, server, device registration channel or external step from working,
    /// or why another program's adb server elsewhere was left (vocabulary `adb_gate_trouble`).
    #[derive(serde::Serialize, serde::Deserialize)]
    #[serde(rename_all = "snake_case")]
    pub enum AdbGateTrouble: "adb_gate_trouble" {
        /// No gate answers.
        Absent => "absent",
        /// The gate's program in the installed Tools is not the one they list.
        GateUnready => "gate_unready",
        /// The protected adb is not the one the installed Tools list.
        AdbUnready => "adb_unready",
        /// The system did not start the gate, for another reason than the job of whoever starts it.
        StartRefused => "start_refused",
        /// Since 0.12.200: the log every gate of the installation writes cannot be opened.
        LogRefused => "log_refused",
        /// Since 0.12.200: that job lets no process leave it, and WMI, asked to start the gate instead,
        /// did not (`return_value`).
        WmiStartRefused => "wmi_start_refused",
        /// Since 0.12.200: the same, and WMI gave no answer (`timeout_ms`, or the link that says why).
        WmiUnanswered => "wmi_unanswered",
        /// The gate that was started, or the one that stands, does not answer.
        Silent => "silent",
        /// The system does not open the gate's channel to this user.
        ChannelRefused => "channel_refused",
        /// The gate that stands is another installation's.
        OtherInstallation => "other_installation",
        /// The gate that stands was to be replaced and still stands.
        NotReplaced => "not_replaced",
        /// A program that is no adb listens on adb's own port.
        PortOtherProgram => "port_other_program",
        /// The real server itself has adb's own port beside its own: a forward of it, never ended.
        PortTheServer => "port_the_server",
        /// An adb server is on adb's own port, and nobody can say whether it is the real one.
        PortServerUntold => "port_server_untold",
        /// The adb server on adb's own port is another installation's of this software.
        PortOtherInstallation => "port_other_installation",
        /// The same program's adb server was ended on adb's own port again and again and is back.
        PortKeepsComing => "port_keeps_coming",
        /// An adb server on adb's own port that is not the real one is left, since the mode is `off`.
        PortModeOff => "port_mode_off",
        /// Nobody can say which program listens on adb's own port.
        PortUntold => "port_untold",
        /// An adb server on adb's own port that is not the real one could not be ended.
        PortCloseRefused => "port_close_refused",
        /// The system does not give adb's own port, though no process listens on it.
        PortRefused => "port_refused",
        /// Another program than the protected adb listens on the adb server's port.
        ServerOtherProgram => "server_other_program",
        /// Nobody can say which program listens on the adb server's port.
        ServerUntold => "server_untold",
        /// The adb server was started and does not listen on its port.
        ServerNotStarted => "server_not_started",
        /// None was started, since another stands on adb's own port, or a program nobody can tell.
        ServerWithheld => "server_withheld",
        /// Since 0.12.198: the system gave an external step's job no name that every session sees.
        JobUnnamed => "job_unnamed",
        /// Since 0.12.198: the system does not show the gate an external step's job.
        JobUnseen => "job_unseen",
        /// Another program's adb server on another port than adb's own could not be ended.
        ElsewhereCloseRefused => "elsewhere_close_refused",
        /// Nobody can say whether what listens on such a port is another program's adb server.
        ElsewhereUntold => "elsewhere_untold",
    }
}

// SPDX-License-Identifier: AGPL-3.0-only

//! The outcome codes of keeping the adb gate, listed in the fragment
//! `contracts/outcome-codes/adb-gate-link.json`; the outcome guard (G1) checks both directions. The
//! watchdog writes them in its log and the Runtime in its daemon's log.

actingcommand_contract::outcome_codes! {
    /// What became of the gate.
    pub enum AdbGateCode {
        /// A gate was started (`pid`, `program`) and answers.
        AdbGateStarted => "adb_gate_started": info / none,
        /// The installation's gate does not stand on adb's own port (`adb_gate_trouble`).
        AdbGateNotStanding => "adb_gate_not_standing": warning / none,
        /// The gate found no adb server of its own on the configured port and could not start one
        /// (`adb_gate_trouble`).
        AdbGateServerUnready => "adb_gate_server_unready": warning / none,
        /// The gate ended an adb server that was not the real one to have adb's own port (`pid`,
        /// `program`, `adb_port`, `at_unix_ms`; `count`, how many it ended since it was started).
        AdbGateServerClosed => "adb_gate_server_closed": warning / none,
    }
}

actingcommand_contract::outcome_vocabulary! {
    /// What keeps the gate from its place, or the adb server from its port (vocabulary
    /// `adb_gate_trouble`).
    #[derive(serde::Serialize, serde::Deserialize)]
    #[serde(rename_all = "snake_case")]
    pub enum AdbGateTrouble: "adb_gate_trouble" {
        /// No gate answers.
        Absent => "absent",
        /// The gate's program in the installed Tools is not the one they list.
        GateUnready => "gate_unready",
        /// The protected adb is not the one the installed Tools list.
        AdbUnready => "adb_unready",
        /// The system did not start the gate.
        StartRefused => "start_refused",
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
    }
}

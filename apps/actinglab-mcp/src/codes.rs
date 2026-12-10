// SPDX-License-Identifier: AGPL-3.0-only

//! The codes of `actinglab-mcp` (`contracts/outcome-codes/actinglab-mcp.json`; Workflow #434
//! LAB-5G2a). The JSON-RPC errors and the usage refusals it answers are actingctl's, as today's MCP
//! server answers them (`actingcommand_lab_ops::codes`).

actingcommand_contract::outcome_codes! {
    /// The codes only this server emits.
    pub enum McpCode {
        OperationUnsupported => "mcp_operation_unsupported": error / none,
        // Workflow #434 LAB-6S4a: `mcp_identity_declaration_refused` is retired in 0.12.63 with
        // the identity card declared before a write.
        // Workflow #434 LAB-5G3: the call goes on as a job of this server, named by its handle.
        JobStarted => "mcp_job_started": info / none,
        // #517 LOOK: a look's image was not attached to the answer (over the image's bound, or
        // unreadable); the line keeps its path.
        LookImageNotAttached => "mcp_look_image_not_attached": warning / none,
    }
}

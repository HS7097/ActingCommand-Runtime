<p align="right">🌐 <b>English</b> · <a href="./README.zh-CN.md">简体中文</a></p>

# <img src="docs/assets/readme/actingcommand-icon.png" width="42" alt=""> ActingCommand Runtime

A Rust runtime for multi-instance automation on Windows x64. `actingd` schedules tasks from clock events and observed facts, executes visual workflows, handles recovery and records events in a local SQLite ledger. Lab exposes the same operations through the CLI and MCP over stdio.

<div align="center">

**Chief Executive Officer & Chairman** — HS7097<br/>
**Chief Technology Officer & Chief Architect** — Claude Opus 5.5 · GPT‑6 Astra · Claude Fable 5.2 · Claude Fable 5.1 · Claude Fable 5 · GPT‑5.5<br/>
**Board Secretary & Chief Audit Officer** — Claude Opus 5.5 · GPT‑6.3 Astra · Claude Fable 5.2 · Claude Fable 5.1 · Claude Fable 5 · Claude Opus 4.8 · Gemini‑4 Neon<br/>
**Principal Engineer** — GPT‑6 Astra · Claude Opus 5.5 · GPT‑5.6 Sol · GPT‑5.5<br/>
**Director of Fleet Operations** — Gemini‑4 Neon · Gemini‑4 Carbon · GPT‑6 Astra<br/>
**Fleet Supervisor** — GPT‑6 Sol Daybreak · GPT‑5.6 Sol Daybreak · DeepSeek V4.1 Flash 1017<br/>
**Business Operations Lead** — Gemini‑4 Carbon · Gemini‑4 Argon · Gemini‑4 Neon · Gemini‑4 Hydrogen

</div>

[Project overview](https://github.com/HS7097/ActingCommand) · [Runtime / Tools](https://github.com/HS7097/ActingCommand-Runtime/releases) · [Console](https://github.com/HS7097/ActingCommand-UI)

## Single-root deployment

PowerShell · `.\release\`: both original ZIPs and `SHA256SUMS` from one Runtime release. `.\tools\`: extracted, verified Tools. `.\AC\`: absent or empty.

```powershell
.\tools\actinglab.exe new "$PWD\AC" --build "$PWD\release"
.\AC\tools\actinglab.exe status --sections install
```

`new` initializes the configuration and state directory without starting the daemon. Configure device bindings, standard packs and vision models separately. Start the configured root with `.\AC\tools\actinglab.exe up`.

<details>
<summary>Release files and interface compatibility</summary>

Written on 2026-12-15, for the current release **v0.12.167**.

- **Release.** The current release is v0.12.167 (a pre-release). `actingcommand-runtime-<sha>.zip` contains the background program, configuration templates and installation guide. `actingcommand-tools-<sha>.zip` contains Lab, the MCP server, ledger reader, watchdog and device tools. Supply recognition models and ONNX Runtime separately.
- **Interfaces and pairing.** v0.12.167 declares `actingd-config` [5, 49], `install-selection` [1, 1], `install-control` [0, 0], `ledger` [3, 15], `runtime-client` [18, 27], `package` [3, 48], `runtime-outcomes` [1, 1] and `external-proxy` [1, 1]. Components are released independently, and whether they fit together is decided by the interface revisions each one declares, not by matching version numbers: the newest UI release, v0.12.78, declares `ledger` [3, 15] and `runtime-client` [12, 27] and fits this release.
- This release upgrades the ledger in one direction. Read the [release notes](distribution/windows/RELEASE-NOTES.md) before upgrading. Do not copy older binaries back over the installation.

</details>

[Windows installation](distribution/windows/INSTALL.md) · [Reference](REFERENCE.md) · [MCP manual](apps/actinglab-mcp/MANUAL.md) · [Contracts](contracts/) · [CI](https://github.com/HS7097/ActingCommand-Runtime/actions/workflows/ci.yml)

Submit external proposals via [Issues](https://github.com/HS7097/ActingCommand-Runtime/issues). CI checks commit identities against the project allowlist.

[AGPL-3.0-only](LICENSE) · [Third-party notices](NOTICE.md) · [License policy](https://github.com/HS7097/ActingCommand/blob/main/LICENSE_POLICY.md)

<p align="right">🌐 <b>English</b> · <a href="./README.zh-CN.md">简体中文</a></p>

# <img src="docs/assets/readme/actingcommand-icon.png" width="42" alt=""> ActingCommand Runtime

This Windows program runs in the background. It schedules tasks using the clock and on-screen readings, carries them out and records the results locally. Use the [console](https://github.com/HS7097/ActingCommand-UI) to see the screen, change goals or pause tasks.

**Looking for something ready to run?** Start with the [project guide](https://github.com/HS7097/ActingCommand). These preview downloads contain the programs and tools, not game packs. A new installation has no devices or tasks.

<details>
<summary>Project team</summary>

**Chief Executive Officer & Chairman** — HS7097<br/>
**Chief Technology Officer & Chief Architect** — Claude Opus 5.5 · GPT‑6 Astra · Claude Fable 5.2 · Claude Fable 5.1 · Claude Fable 5 · GPT‑5.5<br/>
**Board Secretary & Chief Audit Officer** — Claude Opus 5.5 · Claude Fable 5.2 · Claude Fable 5.1 · Claude Fable 5 · Claude Opus 4.8 · Gemini Neon · Astra 6.3<br/>
**Principal Engineer** — GPT‑6 Astra · Claude Opus 5.5 · GPT‑5.6 Sol · GPT‑5.5<br/>
**Director of Fleet Operations** — GPT‑6 Astra<br/>
**Fleet Supervisor** — GPT‑6 Sol Daybreak · GPT‑5.6 Sol Daybreak · DeepSeek V4.1 Flash 1017<br/>
**Business Operations Lead** — Gemini‑4 Carbon · Gemini‑4 Argon · Gemini Neon · Gemini Hydrogen

</details>

## Create an empty installation

Windows x64, PowerShell. Put both ZIPs (Runtime and Tools) and `SHA256SUMS` from the [same release](https://github.com/HS7097/ActingCommand-Runtime/releases) in `.\release\`. Verify the hashes, keep both ZIPs there and extract Tools to `.\tools\`. Run from the parent folder. `AC` must be empty or not exist yet.

```powershell
.\tools\actinglab.exe new "$PWD\AC" --build "$PWD\release"
.\AC\tools\actinglab.exe status --sections install
```

Look for `runtime_overview_reported` and an `install` section. This confirms the installation can be read. `new` starts nothing. Skip it for an existing installation. Once configured, start Runtime with `.\AC\tools\actinglab.exe up`.

<details>
<summary>Release files and interface compatibility</summary>

Written on 2026-12-15, for the current release **v0.12.167**.

- **Release.** The current release is v0.12.167 (a pre-release). `actingcommand-runtime-<sha>.zip` contains the background program, configuration templates and installation guide. `actingcommand-tools-<sha>.zip` contains Lab, the MCP server, ledger reader, watchdog and device tools. Supply recognition models and ONNX Runtime separately.
- **Interfaces and pairing.** v0.12.167 declares `actingd-config` [5, 49], `install-selection` [1, 1], `install-control` [0, 0], `ledger` [3, 15], `runtime-client` [18, 27], `package` [3, 48], `runtime-outcomes` [1, 1] and `external-proxy` [1, 1]. Components are released independently, and whether they fit together is decided by the interface revisions each one declares, not by matching version numbers: the newest UI release, v0.12.78, declares `ledger` [3, 15] and `runtime-client` [12, 27] and fits this release.
- This release upgrades the ledger in one direction. Read the [release notes](distribution/windows/RELEASE-NOTES.md) before upgrading. Do not copy older binaries back over the installation.

</details>

[Windows installation](distribution/windows/INSTALL.md) · [Reference](REFERENCE.md) · [MCP manual](apps/actinglab-mcp/MANUAL.md) · [Contracts](contracts/) · [CI](https://github.com/HS7097/ActingCommand-Runtime/actions/workflows/ci.yml)

Please use [Issues](https://github.com/HS7097/ActingCommand-Runtime/issues) for bugs and proposed changes. The commit identity check currently accepts only accounts on the project's allowlist.

[AGPL-3.0-only](LICENSE) · [Third-party notices](NOTICE.md) · [License policy](https://github.com/HS7097/ActingCommand/blob/main/LICENSE_POLICY.md)

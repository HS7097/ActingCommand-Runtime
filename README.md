<p align="right"><strong>English</strong> · <a href="./README.zh-CN.md">简体中文</a></p>

<div align="center">

<img src="docs/assets/readme/actingcommand-icon.png" width="64" alt="ActingCommand Runtime">

<h1>ActingCommand Runtime</h1>

<p><strong>Rust multi-instance automation runtime for Windows x64</strong><br/><code>actingd</code> handles clock- and fact-driven scheduling, visual execution, fault recovery and the local SQLite ledger; <code>actinglab</code> exposes the shared CLI and stdio MCP surface</p>

<p>
  <img src="https://img.shields.io/badge/platform-Windows%20x64-1f2328?style=flat-square&labelColor=0d1117" alt="Windows x64">
  <img src="https://img.shields.io/badge/core-Rust-3b434b?style=flat-square&labelColor=0d1117" alt="Rust">
  <img src="https://img.shields.io/badge/release-v0.12.201%20pre--release-8a6d3b?style=flat-square&labelColor=0d1117" alt="v0.12.201 pre-release">
  <img src="https://img.shields.io/badge/license-AGPL--3.0--only-2d333b?style=flat-square&labelColor=0d1117" alt="AGPL-3.0-only">
  <a href="https://github.com/HS7097/ActingCommand-Runtime/actions/workflows/ci.yml"><img src="https://img.shields.io/github/actions/workflow/status/HS7097/ActingCommand-Runtime/ci.yml?branch=main&style=flat-square&label=CI&labelColor=0d1117" alt="CI"></a>
</p>

<p>
  <a href="https://github.com/HS7097/ActingCommand">Project overview</a> ·
  <a href="https://github.com/HS7097/ActingCommand-Runtime/releases">Runtime / Tools</a> ·
  <a href="https://github.com/HS7097/ActingCommand-UI">Console</a> ·
  <a href="distribution/windows/INSTALL.md">Windows installation</a> ·
  <a href="REFERENCE.md">Reference</a> ·
  <a href="contracts/">Contracts</a>
</p>

</div>

---

## Single-root deployment

Directory layout (PowerShell): `.\release\` holds both original ZIPs and `SHA256SUMS` from one Runtime release; `.\tools\` contains extracted, verified Tools; `.\AC\` must be absent or empty.

```powershell
.\tools\actinglab.exe new "$PWD\AC" --build "$PWD\release"
.\AC\tools\actinglab.exe status --sections install
```

- `new` initializes the configuration and state directory without starting the daemon.
- Configure device bindings, standard packs and vision models (OCR / ONNX Runtime) separately.
- Start the configured root with `.\AC\tools\actinglab.exe up`.

> [!WARNING]
> The maximum ledger revision remains 21. Upgrades from builds with a lower maximum are **one-way**. Use the [installer's rollback checks](contracts/install-cli.md#the-rollback-gate) and never overwrite an installation with older binaries.

## Release artifacts and interface compatibility

<details>
<summary><strong>v0.12.201 (pre-release · 2026-12-29) artifacts and interface revision matrix</strong></summary>

<br/>

- `actingcommand-runtime-<sha>.zip`: background daemon `actingcommand-actingd.exe`, configuration templates, defaults, `INSTALL.md` and `RELEASE-NOTES.md`.
- `actingcommand-tools-<sha>.zip`: Lab CLI (`actinglab.exe`), MCP server (`actinglab-mcp.exe`), MCP entry (`actingcommand-mcp-entry-g2.exe`), ledger reader (`actingledger.exe`), vision check, watchdog (`actingwatch.exe`), iOS device bridge (`acib.exe` with third-party notices) and Android platform-tools (`37.0.1`). `actingctl` and the first-generation MCP entry are no longer shipped from `v0.12.168` on; vision models and ONNX Runtime are supplied separately.

Components ship independently. On a single-root installation, the latest UI `v0.12.94` and this release share `actingd-config [5, 77]`, `ledger [3, 21]`, `runtime-client [18, 45]` and `runtime-outcomes [1, 1]`:

| Interface | Runtime `v0.12.201` revisions | Notes |
|---|---|---|
| `actingd-config` | `[5, 78]` | Primary runtime configuration contract |
| `install-selection` | `[0, 0]` | A/B slot selection retired. Runtime refuses roots containing `install/active.json` and will not run from a slot. |
| `install-control` | `[0, 0]` | Installation control surface |
| `ledger` | `[3, 21]` | SQLite event ledger (pairs with UI `v0.12.94` `[3, 21]`) |
| `runtime-client` | `[18, 46]` | Local IPC client protocol (pairs with UI `v0.12.94` `[12, 45]`) |
| `package` | `[3, 59]` | Standard pack and task package schema |
| `runtime-outcomes` | `[1, 1]` | Standard outcome code set |
| `external-proxy` | `[1, 1]` | External backend proxy contract |

> For unreleased interface revisions on `main` ahead of `v0.12.201`, see [component-interfaces.json](distribution/windows/component-interfaces.json).

</details>

## References and governance

- **Documentation**: [Windows installation](distribution/windows/INSTALL.md) · [Reference](REFERENCE.md) · [MCP manual](apps/actinglab-mcp/MANUAL.md) · [Contracts](contracts/) · [CI](https://github.com/HS7097/ActingCommand-Runtime/actions/workflows/ci.yml)
- **Contributions**: Submit external proposals and bug reports via [Issues](https://github.com/HS7097/ActingCommand-Runtime/issues). CI validates commit author and committer identities against the project allowlist.

<details>
<summary>Project roster</summary>

<br/>

| Role | Member / Models |
|---|---|
| Chief Executive Officer & Chairman | HS7097 |
| Chief Technology Officer & Chief Architect | Claude Opus 5.5 · GPT‑6 Astra · Claude Fable 5.2 · Claude Fable 5.1 · Claude Fable 5 · GPT‑5.5 |
| Board Secretary & Chief Audit Officer | Claude Opus 5.5 · GPT‑6.3 Astra · Claude Fable 5.2 · Claude Fable 5.1 · Claude Fable 5 · Claude Opus 4.8 · Gemini‑4 Neon |
| Principal Engineer | GPT‑6 Astra · Claude Opus 5.5 · GPT‑5.6 Sol · GPT‑5.5 |
| Director of Fleet Operations | Gemini‑4 Neon · Gemini‑4 Carbon · GPT‑6 Astra |
| Fleet Supervisor | GPT‑6 Sol Daybreak · GPT‑5.6 Sol Daybreak · DeepSeek V4.1 Flash 1017 |
| Business Operations Lead | Gemini‑4 Carbon · Gemini‑4 Argon · Gemini‑4 Neon · Gemini‑4 Hydrogen |

</details>

---

[AGPL-3.0-only](LICENSE) · [Third-party notices](NOTICE.md) · [License policy](https://github.com/HS7097/ActingCommand/blob/main/LICENSE_POLICY.md)

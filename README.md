<p align="right"><strong>English</strong> · <a href="./README.zh-CN.md">简体中文</a></p>

<div align="center">

<img src="docs/assets/readme/actingcommand-icon.png" width="64" alt="ActingCommand Runtime">

<h1>ActingCommand Runtime</h1>

<p><strong>A Rust runtime for multi-instance automation on Windows x64</strong><br/>
Clock and fact triggers · Visual execution · Device arbitration · SQLite event ledger</p>

<p>
  <img src="https://img.shields.io/badge/platform-Windows%20x64-1f2328?style=flat-square&labelColor=0d1117" alt="Windows x64">
  <img src="https://img.shields.io/badge/core-Rust-3b434b?style=flat-square&labelColor=0d1117" alt="Rust">
  <a href="https://github.com/HS7097/ActingCommand-Runtime/releases/tag/v0.12.206"><img src="https://img.shields.io/badge/release-v0.12.206%20pre--release-8a6d3b?style=flat-square&labelColor=0d1117" alt="v0.12.206 pre-release"></a>
  <img src="https://img.shields.io/badge/license-AGPL--3.0--only-2d333b?style=flat-square&labelColor=0d1117" alt="AGPL-3.0-only">
  <a href="https://github.com/HS7097/ActingCommand-Runtime/actions/workflows/ci.yml"><img src="https://img.shields.io/github/actions/workflow/status/HS7097/ActingCommand-Runtime/ci.yml?branch=main&style=flat-square&label=CI&labelColor=0d1117" alt="CI"></a>
</p>

<p>
  <a href="https://github.com/HS7097/ActingCommand">Project overview</a> ·
  <a href="https://github.com/HS7097/ActingCommand-Runtime/releases/tag/v0.12.206">Download Runtime / Tools</a> ·
  <a href="https://github.com/HS7097/ActingCommand-UI">Console</a> ·
  <a href="distribution/windows/INSTALL.md">Windows installation</a> ·
  <a href="apps/actinglab-mcp/MANUAL.md">MCP manual</a> ·
  <a href="contracts/">Contracts</a>
</p>

</div>

`actingd` is the resident daemon. Standard packs supply pages, recognition regions, actions and schedules. Runtime embeds no game logic. CLI and MCP use the Lab channel; the console uses the UI channel over [local IPC](contracts/runtime-interface.md). The scheduler grants a write lease per device. Runtime checks the fence before each write. Closing a client leaves scheduling active.

## Release and single-root installation

[Runtime v0.12.206](https://github.com/HS7097/ActingCommand-Runtime/releases/tag/v0.12.206) (pre-release). Both ZIPs use the same full commit as `<sha>`. `SHA256SUMS` covers the archives; each `BUILD-MANIFEST.json` binds the source, files and interfaces.

| Archive | Payload |
|---|---|
| `actingcommand-runtime-<sha>.zip` | `actingcommand-actingd.exe`, first and example configuration templates, defaults, installation instructions and release notes |
| `actingcommand-tools-<sha>.zip` | `actinglab.exe`, `actinglab-mcp.exe` and G2 entry, `actingledger.exe`, `actingwatch.exe`, vision checker, Android platform-tools 37.0.1, ADB guard and gate, iOS bridge `acib.exe` and third-party notices |

PowerShell: keep only the two original ZIPs and `SHA256SUMS` in `.\release\`. Verify the hashes and extract Tools to `.\tools\`. `.\AC\` must be absent or empty.

```powershell
.\tools\actinglab.exe new "$PWD\AC" --build "$PWD\release"
$lab = "$PWD\AC\tools\actinglab.exe"
& $lab status --sections install
& $lab check-config
```

[`new`](contracts/install-cli.md) creates private configuration and empty `state\` and `vision\` folders. It adds no instances and starts no daemon. Without `release-facts.json`, archive and manifest checks still apply; expect `release_unconfirmed` / `local_build`. Commands below omit `& $lab`. See the [Lab operation table](contracts/lab-operations.json).

- **Packs:** supply a 0.12 bundle. `place <zip> --plan` → for changes, place with `--authorization <ref>` and one `--enables <id>` per `schedule_changes.enters` entry → `instance add`. Android requires explicit `--touch-backend` and `--capture-backend`; iOS rejects both.
- **Vision:** supply [OCR / NN models and ONNX Runtime](contracts/vision-model-folders.md) separately. Configure `vision`, run `vision place --from <dir>` with the daemon stopped, then `vision check`.
- **Scheduling:** `check-config` → `up` → `status <alias>`. Instances added offline start paused. `resume <alias>` enables dispatch, `pause <alias>` suspends it and `down` stops the daemon. The optional [watchdog](contracts/runtime-watchdog.md) respects clean and fatal shutdowns.

## Execution and authoring

| Module | Operations and limits |
|---|---|
| [Composition](contracts/standard-pack-schedule.md) / [scheduling](contracts/scheduling/README.md) | `schedule.json` combines clock and fact triggers with goals, reserves, benefit, blackouts and concurrency limits. `schedule` explains deferrals. |
| [Packages](contracts/package-reference.md) / [linear steps](contracts/linear-steps.md) | Page graphs and step sequences support templates, color, OCR and list selection. `run start <alias> <path>` acts on the device; failures can trigger recovery or [task suspension](contracts/policy-suspension.md). |
| [Bindings](contracts/device-binding.md) / [groups](contracts/device-group.md) | One queue and lease per device; `takeover` / `handback` for timed control. `instance device`: MuMu emulator (index) ↔ phone (`devices` key), hot if preflight permits. Add `--hot-only` to rule out a restart. |
| [Capture and input](contracts/input-receipt-wait.md) | Android supports ADB / scrcpy capture and ADB / MaaTouch / minitouch input; MuMu adds DroidCast capture and Nemu IPC (input requires matching capture), while Android phones support `acipb` with InputBridge. iOS uses `acib` for capture and touch, without key or text input. |
| [Live view](contracts/live-view.md) / [display mapping](contracts/display-adapter.md) | The console reads frames from shared memory. Anchors and safe areas map recognition and input on wide screens; **translated layouts support execution but not direct recording**. |
| [Recording](contracts/lab-recording.md) | `--instance <alias>` throughout: `record start` → `capture --record` → `record mark` → `do --capture --record`. Above 1280×720: game ID and pure scaling; v0.12.202 `--display-frame-id` cites an existing ACIPB/ACIB observation, no first-frame capture. |
| [Resource checkout](contracts/standard-pack-authoring.md) / [build](contracts/resource-verify.md) | `record stop` emits a linear package, `standard-pack adopt` adds it to the checkout and `standard-pack build` produces a ZIP and checksums from a clean commit. Neither offline replay nor an [authorized trial](contracts/standard-pack-trial.md) enables scheduling. |
| [External runners](contracts/external-runner-declaration.md) | `external-runner add` registers a separately supplied local program; external steps use [`proxy` / `lent`](contracts/external-proxy.md) as declared. |

## MCP and evidence

- **[stdio](apps/actinglab-mcp/MANUAL.md):** create `AC\mcp-entry\g2\` and copy `AC\tools\actingcommand-mcp-entry-g2.exe` there. `--json mcp config --client codex` only prints the registration snippet. `--list` filters `tools/list` without restricting calls. Start with `ac_status` and track long jobs with `ac_run_show`.
- **Diagnostics:** `runs` → `run evidence <id>` for steps and frames; `diagnose` for failures and suspensions. [`report export --no-frames --out <dir>`](contracts/problem-report.md) omits frames and readings. Offline, `actingledger.exe --state-root <state> chain --req <request_id>` reads the request chain from the [SQLite ledger](contracts/ledger-store.md).
- **Retention:** [`material`](contracts/material-read.md) / `ac_material` reads content without marking it. `evidence mark-seen` / `ac_evidence_mark_seen` returns no content and **irreversibly marks evidence as seen**, making it eligible for cleanup.

## Compatibility and upgrades

[UI v0.12.98](https://github.com/HS7097/ActingCommand-UI/releases/tag/v0.12.98) (pre-release) was built against the Runtime libraries of commit [7cc0893a](https://github.com/HS7097/ActingCommand-Runtime/commit/7cc0893a59fe4741b38d8294e8c87e42e6240565), which v0.12.205 contains, and ships `acui.exe` and `acsetup.exe` without an installation set. The [shared revisions](https://github.com/HS7097/ActingCommand-UI/blob/v0.12.98/component-interfaces.json) for single-root installs cover ordinary previews, [device windows](contracts/live-view.md), which require `runtime-client` 47 for viewing and 48 for explicit takeover, and the standby read (53). The window of an iOS handset (`runtime-client` 54), the start report's timings (55), ledger holds (56), control on a window's live video (57) and the read of what was reclaimed of runs (58) are beyond UI v0.12.98.

| Interface | Runtime / Tools v0.12.206 | Shared with UI v0.12.98 |
|---|---|---|
| `actingd-config` | `[5, 88]` | `[5, 79]` |
| `ledger` | `[3, 21]` | `[3, 21]` |
| `runtime-client` | `[18, 58]` | `[18, 53]` |
| `runtime-outcomes` | `[1, 1]` | `[1, 1]` |

The [full declaration](distribution/windows/component-interfaces.json) also covers `package [3, 60]`, `external-proxy [1, 1]`, `install-selection [0, 0]` and `install-control [0, 0]`. A bundle's maximum `package` revision must fit both installer and Runtime ranges. Releases since v0.12.168 omit `actingctl` and the first-generation MCP entry.

> [!WARNING]
> This build refuses roots containing `install\active.json` and cannot run from A/B slots. The [v0.11.4 suite](https://github.com/HS7097/ActingCommand/releases/tag/v0.11.4) is for the old series. Start 0.12 in a fresh root with empty state. **Upgrading from a maximum ledger revision below 21 to this build is one-way.** `deploy <commit> --plan` previews a staged build. Binary rollback requires the [rollback gate](contracts/install-cli.md#the-rollback-gate) and does not restore ledger, configuration or packs.

[Configuration](contracts/runtime-config.md) · [Ledger maintenance](contracts/ledger-maintenance.md) · [Historical reference through v0.12.83](REFERENCE.md) · [Issues and proposals](https://github.com/HS7097/ActingCommand-Runtime/issues) (CI checks commit authors and committers against an allowlist)

[AGPL-3.0-only](LICENSE) · [Third-party notices](NOTICE.md) · [License policy](https://github.com/HS7097/ActingCommand/blob/main/LICENSE_POLICY.md)

## Project roster

Models are listed newest first within each role, by release date.

| Role | Member / Models |
|---|---|
| Chief Executive Officer & Chairman | HS7097 |
| Chief Technology Officer & Chief Architect | GPT‑6.3 Astra · Claude Fable 5.2 · Claude Opus 5.5 · GPT‑6 Astra · Claude Fable 5.1 · Claude Fable 5 · GPT‑5.5 |
| Board Secretary & Chief Audit Officer | GPT‑6.3 Astra · Gemini‑4 Neon · Claude Fable 5.2 · Claude Opus 5.5 · Claude Fable 5.1 · Claude Fable 5 · Claude Opus 4.8 |
| Principal Engineer | Claude Opus 5.6 · GPT‑6.3 Astra · Claude Opus 5.5 · GPT‑6 Astra · GPT‑5.6 Sol · GPT‑5.5 |
| Director of Fleet Operations | Gemini‑4 Neon · Gemini‑4 Carbon · GPT‑6 Astra |
| Fleet Supervisor | DeepSeek V4.1 Flash 1017 · GPT‑6 Sol Daybreak · GPT‑5.6 Sol Daybreak |
| Business Operations Lead | Gemini‑4 Neon · Gemini‑4 Hydrogen · Gemini‑4 Carbon · Gemini‑4 Argon |

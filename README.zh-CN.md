<p align="right"><a href="./README.md">English</a> · <strong>简体中文</strong></p>

<div align="center">

<img src="docs/assets/readme/actingcommand-icon.png" width="64" alt="ActingCommand Runtime">

<h1>ActingCommand Runtime</h1>

<p><strong>Windows x64 Rust 多实例自动化运行时</strong><br/><code>actingd</code> 负责时钟与事实驱动的任务调度、视觉执行、故障恢复与本地 SQLite 账本；<code>actinglab</code> 提供 CLI 与 stdio MCP 统一操作面</p>

<p>
  <img src="https://img.shields.io/badge/platform-Windows%20x64-1f2328?style=flat-square&labelColor=0d1117" alt="Windows x64">
  <img src="https://img.shields.io/badge/core-Rust-3b434b?style=flat-square&labelColor=0d1117" alt="Rust">
  <img src="https://img.shields.io/badge/release-v0.12.202%20pre--release-8a6d3b?style=flat-square&labelColor=0d1117" alt="v0.12.202 pre-release">
  <img src="https://img.shields.io/badge/license-AGPL--3.0--only-2d333b?style=flat-square&labelColor=0d1117" alt="AGPL-3.0-only">
  <a href="https://github.com/HS7097/ActingCommand-Runtime/actions/workflows/ci.yml"><img src="https://img.shields.io/github/actions/workflow/status/HS7097/ActingCommand-Runtime/ci.yml?branch=main&style=flat-square&label=CI&labelColor=0d1117" alt="CI"></a>
</p>

<p>
  <a href="https://github.com/HS7097/ActingCommand/blob/main/README.zh-CN.md">项目总览</a> ·
  <a href="https://github.com/HS7097/ActingCommand-Runtime/releases">Runtime / Tools</a> ·
  <a href="https://github.com/HS7097/ActingCommand-UI/blob/main/README.zh-CN.md">监控台</a> ·
  <a href="distribution/windows/INSTALL.md">Windows 安装</a> ·
  <a href="REFERENCE.zh-CN.md">详细参考</a> ·
  <a href="contracts/">接口约定</a>
</p>

</div>

---

## 单根部署

环境与目录约定（PowerShell）：`.\release\` 存放同一版 Runtime / Tools 原始 ZIP 与 `SHA256SUMS`；`.\tools\` 为经哈希校验的 Tools 展开目录；`.\AC\` 为新建或空目标根。

```powershell
.\tools\actinglab.exe new "$PWD\AC" --build "$PWD\release"
.\AC\tools\actinglab.exe status --sections install
```

- `new` 仅初始化配置与状态目录，不启动后台服务。
- 设备绑定、标准包与视觉模型（OCR / ONNX Runtime）独立部署与配置。
- 配置就绪后执行 `.\AC\tools\actinglab.exe up` 启动常驻调度。

> [!WARNING]
> 本版账本修订上限仍为 21。从上限低于 21 的版本升级是**单向的**。回退须通过[安装器的回退检查](contracts/install-cli.md#the-rollback-gate)，切勿直接用旧版二进制覆盖现有安装根。

## 制品与接口兼容

<details>
<summary><strong>v0.12.202（预发布 · 2026-12-30）制品清单与接口修订矩阵</strong></summary>

<br/>

- `actingcommand-runtime-<sha>.zip`：后台常驻程序 `actingcommand-actingd.exe`、配置模板、默认值、`INSTALL.md` 与 `RELEASE-NOTES.md`。
- `actingcommand-tools-<sha>.zip`：Lab CLI（`actinglab.exe`）、MCP 服务（`actinglab-mcp.exe`）、MCP 入口（`actingcommand-mcp-entry-g2.exe`）、账本读取器（`actingledger.exe`）、视觉检查程序、看门狗（`actingwatch.exe`）、iOS 设备桥（`acib.exe` 及第三方声明）与 Android platform-tools（`37.0.1`）。自 `v0.12.168` 起不再提供 `actingctl` 与第一代 MCP 入口；视觉模型与 ONNX Runtime 需另备。

各组件独立发版。单根部署下，最新 UI `v0.12.94` 与本版共同支持的接口修订范围为 `actingd-config [5, 77]`、`ledger [3, 21]`、`runtime-client [18, 45]` 和 `runtime-outcomes [1, 1]`：

| 接口 | Runtime `v0.12.202` 修订范围 | 说明 |
|---|---|---|
| `actingd-config` | `[5, 78]` | 主配置契约 |
| `install-selection` | `[0, 0]` | A/B 槽选择已退役。Runtime 拒绝含 `install/active.json` 的安装根，也不从槽内启动。 |
| `install-control` | `[0, 0]` | 安装控制面 |
| `ledger` | `[3, 21]` | SQLite 事件账本（与 UI `v0.12.94` `[3, 21]` 匹配） |
| `runtime-client` | `[18, 46]` | 本地 IPC 客户端协议（与 UI `v0.12.94` `[12, 45]` 匹配） |
| `package` | `[3, 59]` | 标准包与任务包格式 |
| `runtime-outcomes` | `[1, 1]` | 标准结果码集 |
| `external-proxy` | `[1, 1]` | 外部后端代理契约 |

> `main` 上领先于 `v0.12.202` 的未发布接口修订，请以 [component-interfaces.json](distribution/windows/component-interfaces.json) 为准。

</details>

## 参考与治理

- **核心文档**：[Windows 安装说明](distribution/windows/INSTALL.md) · [详细参考](REFERENCE.zh-CN.md) · [MCP 手册](apps/actinglab-mcp/MANUAL.md) · [接口约定](contracts/) · [构建检查](https://github.com/HS7097/ActingCommand-Runtime/actions/workflows/ci.yml)
- **贡献约束**：外部提案与缺陷报告请走 [Issues](https://github.com/HS7097/ActingCommand-Runtime/issues)；提交作者与提交者身份由 CI 白名单校验。

<details>
<summary>项目编制（Project Roster）</summary>

<br/>

| 角色 | 成员 / 模型 |
|---|---|
| 首席执行官 兼 董事长 | HS7097 |
| 首席技术官 兼 首席架构师 | Claude Opus 5.5 · GPT‑6 Astra · Claude Fable 5.2 · Claude Fable 5.1 · Claude Fable 5 · GPT‑5.5 |
| 董事会秘书 兼 首席审计官 | Claude Opus 5.5 · GPT‑6.3 Astra · Claude Fable 5.2 · Claude Fable 5.1 · Claude Fable 5 · Claude Opus 4.8 · Gemini‑4 Neon |
| 首席技术工程师 | GPT‑6 Astra · Claude Opus 5.5 · GPT‑5.6 Sol · GPT‑5.5 |
| 运维总监 | Gemini‑4 Neon · Gemini‑4 Carbon · GPT‑6 Astra |
| 运维主管 | GPT‑6 Sol Daybreak · GPT‑5.6 Sol Daybreak · DeepSeek V4.1 Flash 1017 |
| 业务运营组长 | Gemini‑4 Carbon · Gemini‑4 Argon · Gemini‑4 Neon · Gemini‑4 Hydrogen |

</details>

---

[AGPL-3.0-only](LICENSE) · [第三方声明](NOTICE.md) · [许可说明](https://github.com/HS7097/ActingCommand/blob/main/LICENSE_POLICY.md)

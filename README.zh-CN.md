<p align="right">🌐 <a href="./README.md">English</a> · <b>简体中文</b></p>

# <img src="docs/assets/readme/actingcommand-icon.png" width="42" alt=""> ActingCommand Runtime

Windows x64 上的 Rust 多实例自动化运行时。`actingd` 负责基于时钟与事实的任务调度、视觉执行和故障恢复，执行事件写入本地 SQLite 账本。`actinglab` 提供 CLI 与 stdio MCP 共用的操作接口。

<div align="center">

**首席执行官 兼 董事长** — HS7097<br/>
**首席技术官 兼 首席架构师** — Claude Opus 5.5 · GPT‑6 Astra · Claude Fable 5.2 · Claude Fable 5.1 · Claude Fable 5 · GPT‑5.5<br/>
**董事会秘书 兼 首席审计官** — Claude Opus 5.5 · GPT‑6.3 Astra · Claude Fable 5.2 · Claude Fable 5.1 · Claude Fable 5 · Claude Opus 4.8 · Gemini‑4 Neon<br/>
**首席技术工程师** — GPT‑6 Astra · Claude Opus 5.5 · GPT‑5.6 Sol · GPT‑5.5<br/>
**运维总监** — Gemini‑4 Neon · Gemini‑4 Carbon · GPT‑6 Astra<br/>
**运维主管** — GPT‑6 Sol Daybreak · GPT‑5.6 Sol Daybreak · DeepSeek V4.1 Flash 1017<br/>
**业务运营组长** — Gemini‑4 Carbon · Gemini‑4 Argon · Gemini‑4 Neon · Gemini‑4 Hydrogen

</div>

[项目总览](https://github.com/HS7097/ActingCommand/blob/main/README.zh-CN.md) · [Runtime / Tools](https://github.com/HS7097/ActingCommand-Runtime/releases) · [监控台](https://github.com/HS7097/ActingCommand-UI/blob/main/README.zh-CN.md)

## 单根部署

PowerShell · `.\release\`：同一版 Runtime / Tools 原始 ZIP 与 `SHA256SUMS`；`.\tools\`：已校验的 Tools 展开目录；`.\AC\`：新建或空目录。

```powershell
.\tools\actinglab.exe new "$PWD\AC" --build "$PWD\release"
.\AC\tools\actinglab.exe status --sections install
```

`new` 初始化配置和状态目录，不启动服务。设备绑定、标准包和视觉模型独立配置。配置就绪后用 `.\AC\tools\actinglab.exe up` 启动。

<details>
<summary>发布文件、接口与搭配</summary>

写于 2026-12-15，对应当前发布 **v0.12.167**。

- **发布。** 当前发布是 v0.12.167（预发布）。`actingcommand-runtime-<sha>.zip` 含后台程序、配置模板和安装说明；`actingcommand-tools-<sha>.zip` 含 Lab、MCP 服务、账本、看门狗和设备工具。识别模型与 ONNX Runtime 需另备。
- **接口与搭配。** v0.12.167 声明 `actingd-config` [5, 49]、`install-selection` [1, 1]、`install-control` [0, 0]、`ledger` [3, 15]、`runtime-client` [18, 27]、`package` [3, 48]、`runtime-outcomes` [1, 1]、`external-proxy` [1, 1]。各组件各自发版，能否搭配看各自声明的接口修订，不看版本号是否一致：最新的 UI v0.12.78 声明 `ledger` [3, 15]、`runtime-client` [12, 27]，可与本版搭配。
- 本版账本升级是单向的。升级前请看[发版说明](distribution/windows/RELEASE-NOTES.md)，不要把旧版程序直接覆盖回来。

</details>

[Windows 安装说明](distribution/windows/INSTALL.md) · [详细参考](REFERENCE.zh-CN.md) · [MCP 手册](apps/actinglab-mcp/MANUAL.md) · [接口约定](contracts/) · [构建检查](https://github.com/HS7097/ActingCommand-Runtime/actions/workflows/ci.yml)

外部贡献请走 [Issues](https://github.com/HS7097/ActingCommand-Runtime/issues)。提交身份由 CI 白名单校验。

[AGPL-3.0-only](LICENSE) · [第三方声明](NOTICE.md) · [许可说明](https://github.com/HS7097/ActingCommand/blob/main/LICENSE_POLICY.md)

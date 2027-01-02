<p align="right"><a href="./README.md">English</a> · <strong>简体中文</strong></p>

<div align="center">

<img src="docs/assets/readme/actingcommand-icon.png" width="64" alt="ActingCommand Runtime">

<h1>ActingCommand Runtime</h1>

<p><strong>Windows x64 上的 Rust 多实例自动化运行时</strong><br/>
时钟与事实驱动调度 · 视觉执行 · 设备仲裁 · SQLite 事件账本</p>

<p>
  <img src="https://img.shields.io/badge/platform-Windows%20x64-1f2328?style=flat-square&labelColor=0d1117" alt="Windows x64">
  <img src="https://img.shields.io/badge/core-Rust-3b434b?style=flat-square&labelColor=0d1117" alt="Rust">
  <a href="https://github.com/HS7097/ActingCommand-Runtime/releases/tag/v0.12.206"><img src="https://img.shields.io/badge/release-v0.12.206%20pre--release-8a6d3b?style=flat-square&labelColor=0d1117" alt="v0.12.206 预发布"></a>
  <img src="https://img.shields.io/badge/license-AGPL--3.0--only-2d333b?style=flat-square&labelColor=0d1117" alt="AGPL-3.0-only">
  <a href="https://github.com/HS7097/ActingCommand-Runtime/actions/workflows/ci.yml"><img src="https://img.shields.io/github/actions/workflow/status/HS7097/ActingCommand-Runtime/ci.yml?branch=main&style=flat-square&label=CI&labelColor=0d1117" alt="CI"></a>
</p>

<p>
  <a href="https://github.com/HS7097/ActingCommand/blob/main/README.zh-CN.md">项目总览</a> ·
  <a href="https://github.com/HS7097/ActingCommand-Runtime/releases/tag/v0.12.206">下载 Runtime / Tools</a> ·
  <a href="https://github.com/HS7097/ActingCommand-UI/blob/main/README.zh-CN.md">监控台</a> ·
  <a href="distribution/windows/INSTALL.md">Windows 安装</a> ·
  <a href="apps/actinglab-mcp/MANUAL.md">MCP 手册</a> ·
  <a href="contracts/">接口约定</a>
</p>

</div>

`actingd` 是常驻进程。标准包提供页面、识别区域、动作和排程；Runtime 不内置游戏逻辑。CLI / MCP 经 Lab、监控台经 UI 通道进入[本机 IPC](contracts/runtime-interface.md)。调度器按设备发放写入租约，Runtime 在写入前校验围栏；客户端退出不结束调度。

## 发布与单根安装

[Runtime v0.12.206](https://github.com/HS7097/ActingCommand-Runtime/releases/tag/v0.12.206)（预发布）。同版两个 ZIP 的 `<sha>` 是完整提交号。`SHA256SUMS` 校验归档，各自的 `BUILD-MANIFEST.json` 绑定源码、文件和接口。

| 归档 | 交付物 |
|---|---|
| `actingcommand-runtime-<sha>.zip` | `actingcommand-actingd.exe`、首份配置与示例模板、默认值、安装说明和版本记录 |
| `actingcommand-tools-<sha>.zip` | `actinglab.exe`、`actinglab-mcp.exe` 和 G2 入口、`actingledger.exe`、`actingwatch.exe`、视觉检查程序、Android platform-tools 37.0.1、ADB guard / gate、iOS 桥 `acib.exe` 及第三方声明 |

PowerShell：`.\release\` 只放上述两个原始 ZIP 与 `SHA256SUMS`；校验后把 Tools 展开到 `.\tools\`。`.\AC\` 须不存在或为空。

```powershell
.\tools\actinglab.exe new "$PWD\AC" --build "$PWD\release"
$lab = "$PWD\AC\tools\actinglab.exe"
& $lab status --sections install
& $lab check-config
```

[`new`](contracts/install-cli.md) 生成私有配置与空的 `state\`、`vision\`，零实例，不启动服务。缺 `release-facts.json` 时仍校验 ZIP 和清单，标记 `release_unconfirmed` / `local_build`。后续命令省略 `& $lab`，参数见 [Lab 操作表](contracts/lab-operations.json)。

- **标准包**：另备 0.12 包。`place <zip> --plan` → 有变更时以 `--authorization <ref>` 放置，按 `schedule_changes.enters` 逐项给 `--enables <id>` → `instance add`。Android 显式指定 `--touch-backend`、`--capture-backend`；iOS 禁用这两个参数。
- **视觉**：[OCR / NN 模型及 ONNX Runtime](contracts/vision-model-folders.md) 另备。配置 `vision` 后停机执行 `vision place --from <dir>`，再用 `vision check` 核验。
- **调度**：`check-config` → `up` → `status <alias>`。停机添加的实例初始暂停；`resume <alias>` 开放派发，`pause <alias>` 暂停，`down` 正式停机。可选[看门狗](contracts/runtime-watchdog.md)不重启正式关闭或致命故障的进程。

## 运行与制包速查

| 模块 | 能力与边界 |
|---|---|
| [规则组合](contracts/standard-pack-schedule.md) / [调度](contracts/scheduling/README.md) | `schedule.json` 按时钟和事实触发，受目标、资源预留、收益、禁用时段和并发预算约束。`schedule` 解释未派发原因。 |
| [任务包](contracts/package-reference.md) / [线性步骤](contracts/linear-steps.md) | 页面图或按步执行，支持模板、颜色、OCR 和列表选择。`run start <alias> <path>` 实际操作设备，失败可触发恢复或[任务挂起](contracts/policy-suspension.md)。 |
| [绑定](contracts/device-binding.md) / [设备组](contracts/device-group.md) | 同设备共享队列和租约，`takeover` / `handback` 限时接管。`instance device` 换绑模拟器（MuMu 索引）与手机（`devices` 设备键），能否热切以预检为准。加 `--hot-only` 可禁止回退到重启。 |
| [取帧与输入](contracts/input-receipt-wait.md) | Android 支持 ADB、scrcpy 取帧及 ADB、MaaTouch、minitouch 输入；MuMu 另支持 DroidCast 取帧和 Nemu IPC（输入须配同名取帧），Android 手机可选 `acipb`（需 InputBridge）。iOS 用 `acib` 取帧和触控，不支持按键或文本输入。 |
| [实时画面](contracts/live-view.md) / [显示适配](contracts/display-adapter.md) | 监控台经共享内存读帧。宽屏可按锚点和安全区映射识别与输入；**平移布局可执行，不可直接录制**。 |
| [录制](contracts/lab-recording.md) | 全程 `--instance <alias>`：`record start` → `capture --record` → `record mark` → `do --capture --record`。超 1280×720 须指定游戏且纯缩放；v0.12.202 `--display-frame-id` 引用已有 ACIPB/ACIB 观察，不抓首帧。 |
| [资源仓](contracts/standard-pack-authoring.md) / [制包](contracts/resource-verify.md) | `record stop` 生成线性任务包，`standard-pack adopt` 纳入资源仓，`standard-pack build` 从干净提交产出 ZIP 和校验表。离线回放和[授权试跑](contracts/standard-pack-trial.md)均不启用调度。 |
| [外部执行器](contracts/external-runner-declaration.md) | `external-runner add` 注册另备的本地程序；外部步骤按声明使用 [`proxy` / `lent`](contracts/external-proxy.md)。 |

## MCP 与证据

- **[stdio](apps/actinglab-mcp/MANUAL.md)**：将 `AC\tools\actingcommand-mcp-entry-g2.exe` 复制到新建的 `AC\mcp-entry\g2\`。`--json mcp config --client codex` 只打印注册片段；`--list` 只筛选 `tools/list`，不限制调用。首调 `ac_status`，长任务用 `ac_run_show` 跟踪。
- **诊断**：`runs` → `run evidence <id>` 查步骤和帧；`diagnose` 查故障及挂起。[`report export --no-frames --out <dir>`](contracts/problem-report.md) 排除画面及读数。离线用 `actingledger.exe --state-root <state> chain --req <request_id>` 只读追溯 [SQLite 账本](contracts/ledger-store.md)。
- **证据保留**：[`material`](contracts/material-read.md) / `ac_material` 读取内容，不标记。`evidence mark-seen` / `ac_evidence_mark_seen` 不读内容，**不可逆地标记已读**，后续清理可删除相应证据。

## 兼容与升级

[UI v0.12.98 预发布版](https://github.com/HS7097/ActingCommand-UI/releases/tag/v0.12.98) 构建时依赖 Runtime 在提交 [7cc0893a](https://github.com/HS7097/ActingCommand-Runtime/commit/7cc0893a59fe4741b38d8294e8c87e42e6240565) 上的库（已包含在 v0.12.205 中），含 `acui.exe`、`acsetup.exe`，不含安装集。单根安装的[接口交集](https://github.com/HS7097/ActingCommand-UI/blob/v0.12.98/component-interfaces.json)支持普通预览和[设备窗口](contracts/live-view.md)（只读查看需要 `runtime-client` 47，显式接管需要 48）以及待机读面（53）。iOS 手机的专窗（`runtime-client` 54）、启动报告的分段计时（55）、账本保全标记（56）、接管后直接在视频上操作（57）和已回收运行的读面（58）超出 UI v0.12.98 的支持范围。

| 接口 | Runtime / Tools v0.12.206 | 与 UI v0.12.98 共有 |
|---|---|---|
| `actingd-config` | `[5, 88]` | `[5, 79]` |
| `ledger` | `[3, 21]` | `[3, 21]` |
| `runtime-client` | `[18, 58]` | `[18, 53]` |
| `runtime-outcomes` | `[1, 1]` | `[1, 1]` |

[完整声明](distribution/windows/component-interfaces.json)另含 `package [3, 60]`、`external-proxy [1, 1]`、`install-selection [0, 0]`、`install-control [0, 0]`。标准包声明的 `package` 上限须在安装器和 Runtime 支持范围内。自 v0.12.168 起不再分发 `actingctl` 和第一代 MCP 入口。

> [!WARNING]
> 本版拒绝含 `install\active.json` 的根，也不从 A/B 槽启动。[伞仓 v0.11.4 套件](https://github.com/HS7097/ActingCommand/releases/tag/v0.11.4)仅供旧系列；0.12 另建空根和状态目录。**从账本修订上限低于 21 的版本升级到本版是单向的。** `deploy <commit> --plan` 预览已暂存构建；[回退检查](contracts/install-cli.md#the-rollback-gate)通过后才可回退程序，不回退账本、配置或包。

[运行配置](contracts/runtime-config.md) · [账本维护](contracts/ledger-maintenance.md) · [历史参考（截至 v0.12.83）](REFERENCE.zh-CN.md) · [问题与提案](https://github.com/HS7097/ActingCommand-Runtime/issues)（CI 校验作者与提交者身份）

[AGPL-3.0-only](LICENSE) · [第三方声明](NOTICE.md) · [许可说明](https://github.com/HS7097/ActingCommand/blob/main/LICENSE_POLICY.md)

## 项目编制

各岗位内按模型发布日期从新到旧排列。

| 角色 | 成员 / 模型 |
|---|---|
| 首席执行官 兼 董事长 | HS7097 |
| 首席技术官 兼 首席架构师 | GPT‑6.3 Astra · Claude Fable 5.2 · Claude Opus 5.5 · GPT‑6 Astra · Claude Fable 5.1 · Claude Fable 5 · GPT‑5.5 |
| 董事会秘书 兼 首席审计官 | GPT‑6.3 Astra · Gemini‑4 Neon · Claude Fable 5.2 · Claude Opus 5.5 · Claude Fable 5.1 · Claude Fable 5 · Claude Opus 4.8 |
| 首席技术工程师 | Claude Opus 5.6 · GPT‑6.3 Astra · Claude Opus 5.5 · GPT‑6 Astra · GPT‑5.6 Sol · GPT‑5.5 |
| 运维总监 | Gemini‑4 Neon · Gemini‑4 Carbon · GPT‑6 Astra |
| 运维主管 | DeepSeek V4.1 Flash 1017 · GPT‑6 Sol Daybreak · GPT‑5.6 Sol Daybreak |
| 业务运营组长 | Gemini‑4 Neon · Gemini‑4 Hydrogen · Gemini‑4 Carbon · Gemini‑4 Argon |

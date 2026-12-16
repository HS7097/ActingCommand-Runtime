<p align="right">🌐 <a href="./README.md">English</a> · <b>简体中文</b></p>

# <img src="docs/assets/readme/actingcommand-icon.png" width="42" alt=""> ActingCommand Runtime

这是在 Windows 后台做事的程序。它按时间和屏幕上的读数安排任务，执行后把结果记在本机。想看画面、改目标或暂停任务，请用[监控台](https://github.com/HS7097/ActingCommand-UI/blob/main/README.zh-CN.md)。

**只想下载后直接用？** 先看[项目主页](https://github.com/HS7097/ActingCommand/blob/main/README.zh-CN.md)。这里提供预览版程序和工具，不含游戏任务包。新安装里没有设备和任务。

<details>
<summary>项目成员</summary>

**首席执行官 兼 董事长** — HS7097<br/>
**首席技术官 兼 首席架构师** — Claude Opus 5.5 · GPT‑6 Astra · Claude Fable 5.2 · Claude Fable 5.1 · Claude Fable 5 · GPT‑5.5<br/>
**董事会秘书 兼 首席审计官** — Claude Opus 5.5 · Claude Fable 5.2 · Claude Fable 5.1 · Claude Fable 5 · Claude Opus 4.8 · Gemini Neon · Astra 6.3<br/>
**首席技术工程师** — GPT‑6 Astra · Claude Opus 5.5 · GPT‑5.6 Sol · GPT‑5.5<br/>
**运维总监** — GPT‑6 Astra<br/>
**运维主管** — GPT‑6 Sol Daybreak · GPT‑5.6 Sol Daybreak · DeepSeek V4.1 Flash 1017<br/>
**业务运营组长** — Gemini‑4 Carbon · Gemini‑4 Argon · Gemini Neon · Gemini Hydrogen

</details>

## 新建一套空安装

Windows x64，PowerShell。把[同一版](https://github.com/HS7097/ActingCommand-Runtime/releases)的 Runtime 和 Tools 两个 ZIP 及 `SHA256SUMS` 放进 `.\release\`。校验哈希，保留两个原包，另把 Tools 解压到 `.\tools\`。在上一级目录运行，`AC` 必须为空或尚不存在：

```powershell
.\tools\actinglab.exe new "$PWD\AC" --build "$PWD\release"
.\AC\tools\actinglab.exe status --sections install
```

看到 `runtime_overview_reported` 和 `install` 就能确认安装信息可读。`new` 不启动后台程序。已有安装请跳过这一步；配置好后用 `.\AC\tools\actinglab.exe up` 启动。

<details>
<summary>发布文件、接口与搭配</summary>

写于 2026-12-15，对应当前发布 **v0.12.167**。

- **发布。** 当前发布是 v0.12.167（预发布）。`actingcommand-runtime-<sha>.zip` 含后台程序、配置模板和安装说明；`actingcommand-tools-<sha>.zip` 含 Lab、MCP 服务、账本、看门狗和设备工具。识别模型与 ONNX Runtime 需另备。
- **接口与搭配。** v0.12.167 声明 `actingd-config` [5, 49]、`install-selection` [1, 1]、`install-control` [0, 0]、`ledger` [3, 15]、`runtime-client` [18, 27]、`package` [3, 48]、`runtime-outcomes` [1, 1]、`external-proxy` [1, 1]。各组件各自发版，能否搭配看各自声明的接口修订，不看版本号是否一致：最新的 UI v0.12.78 声明 `ledger` [3, 15]、`runtime-client` [12, 27]，可与本版搭配。
- 本版账本升级是单向的。升级前请看[发版说明](distribution/windows/RELEASE-NOTES.md)，不要把旧版程序直接覆盖回来。

</details>

[Windows 安装说明](distribution/windows/INSTALL.md) · [详细参考](REFERENCE.zh-CN.md) · [MCP 手册](apps/actinglab-mcp/MANUAL.md) · [接口约定](contracts/) · [构建检查](https://github.com/HS7097/ActingCommand-Runtime/actions/workflows/ci.yml)

欢迎在 [Issues](https://github.com/HS7097/ActingCommand-Runtime/issues) 描述问题和修改建议。提交身份检查目前只接受项目名单内的账号。

[AGPL-3.0-only](LICENSE) · [第三方声明](NOTICE.md) · [许可说明](https://github.com/HS7097/ActingCommand/blob/main/LICENSE_POLICY.md)

<p align="right">🌐 <a href="./README.md">English</a> · <b>简体中文</b></p>

<div align="center">

<img src="docs/assets/readme/actingcommand-icon.png" width="112" alt="ActingCommand 图标">

**首席执行官 兼 董事长** — HS7097<br/>
**首席技术官 兼 首席架构师** — Claude Opus 5.5 · GPT‑6 Astra · Claude Fable 5.2 · Claude Fable 5.1 · Claude Fable 5 · GPT‑5.5<br/>
**董事会秘书 兼 首席审计官** — Claude Opus 5.5 · Claude Fable 5.2 · Claude Fable 5.1 · Claude Fable 5 · Claude Opus 4.8 · Gemini Neon · Astra 6.3<br/>
**首席技术工程师** — GPT‑6 Astra · Claude Opus 5.5 · GPT‑5.6 Sol · GPT‑5.5<br/>
**运维总监** — GPT‑6 Astra<br/>
**运维主管** — GPT‑6 Sol Daybreak · GPT‑5.6 Sol Daybreak · DeepSeek V4.1 Flash 1017<br/>
**业务运营组长** — Gemini‑4 Carbon · Gemini‑4 Argon · Gemini Neon · Gemini Hydrogen

</div>

**⚠️ 预发布，调试阶段。到目前为止的每个发布都是预发布；接口、配置与文件格式仍会变化，只支持最新版。**

# ActingCommand Runtime

ActingCommand Runtime 是一个常驻的 Rust 运行时，用于在安卓模拟器和设备上执行多目标自动化。程序本体（Runtime、Tools 与 MCP 服务）保持中立，不含任何具体目标的逻辑或信息；一切目标专属内容都在声明式资源包里，支持另一个目标就是换一份包，程序不改。账本是唯一事实来源；Runtime 只监听本机环回地址，本身没有网络代码；所有边界都 Fail Loud。

[CI 主线状态](https://github.com/HS7097/ActingCommand-Runtime/actions/workflows/ci.yml?query=branch%3Amain) · [精确 SHA 的 Windows 构建](https://github.com/HS7097/ActingCommand-Runtime/actions/workflows/windows-remote-build.yml) · [Releases](https://github.com/HS7097/ActingCommand-Runtime/releases) · 许可 `AGPL-3.0-only` · [伞仓](https://github.com/HS7097/ActingCommand) · [UI 控制台](https://github.com/HS7097/ActingCommand-UI)

## 现状

写于 2026-12-17，对应当前发布 **v0.12.174**。

- **发布。** 当前发布是 v0.12.174（0.12 系列，预发布），在本仓 [Releases](https://github.com/HS7097/ActingCommand-Runtime/releases) 页。每个 Release 带两个 zip 与 `SHA256SUMS`：`actingcommand-runtime-<sha>.zip`（守护进程 `actingcommand-actingd.exe`、配置模板与默认值、`INSTALL.md`、`RELEASE-NOTES.md`）和 `actingcommand-tools-<sha>.zip`（`actinglab.exe`、Lab 的 MCP 服务 `actinglab-mcp.exe`、第二代 MCP 入口 `actingcommand-mcp-entry-g2.exe`、账本读取器 `actingledger.exe`、视觉检查程序、看门狗 `actingwatch.exe`，从 v0.12.111 起还有 iOS 设备桥 `acib.exe` 和它的第三方声明，以及 Android platform-tools 37.0.1）。视觉模型与 ONNX Runtime 不随发布。
- **接口与搭配。** v0.12.174 声明 `actingd-config` [5, 55]、`install-selection` [1, 1]、`install-control` [0, 0]、`ledger` [3, 17]、`runtime-client` [18, 30]、`package` [3, 50]、`runtime-outcomes` [1, 1]、`external-proxy` [1, 1]。各组件各自发版，能否搭配看各自声明的接口修订，不看版本号是否一致：最新的 UI v0.12.81 声明 `ledger` [3, 17]、`runtime-client` [12, 30]，可与这一版搭配；声明 `ledger` 上限低于 17 的更早版本配不了这一版；v0.12.174 把 `ledger` 抬到 17（单向：这一版成为现役以后退不回 v0.12.173；新形状的记录只有在平移的显示上、跟着声明了 `display_anchor` 的识别目标点出去的输入才写），声明 `ledger` 17 的 UI 从 v0.12.81 起有了；v0.12.173 把 `package` 的上限升到 50（步骤计划里的选择步可以留在本页），下限不变；v0.12.171 把 `actingd-config` 升到修订 55（安卓手机条目的 `touch_backend`、`capture_backend` 可以写 `acipb`），把 `ledger` 抬到 16（单向：这一版成为现役以后退不回 v0.12.170；新形状的记录只有触控或取帧用 `acipb` 的应用才写），声明 `ledger` 16 的 UI 从 v0.12.80 起有了；把 `runtime-client` 的上限升到 30（只读观察回执里的取帧后端多一个值 `acipb`），下限不变；v0.12.170 把 `actingd-config` 升到修订 54（三次：模拟器可以显式选 scrcpy 取帧；键 `device_state.screen_asleep`，手机屏幕没亮时等人；安卓手机条目的 `android_user_id` 和 `launch_component`），把 `runtime-client` 的上限升到 29（每个应用的配置行各记一条运行态事实 `config.parameters.instance.<实例号>`），把 `package` 的上限升到 49（识别目标的框可以声明 `display_anchor`），三个下限都不变；v0.12.169 把 `actingd-config` 升到修订 51（两处新增共用这一修订：select 步的扫描按实测取余量的键 `execution.scan.measured_margin_milli`；外部程序登记里的 `proxy` 形态和它的取帧间隔 `capture_interval_ms`），把 `runtime-client` 的上限升到 28（暂停可以带期限），两个下限都不变；v0.12.168 把 `actingd-config` 升到修订 50（多一个可选的键：已结束运行的诊断文件按天数回收，不设就不回收），下限仍是 5；这一版起发布包里没有 `actingctl` 和第一代 MCP 入口；v0.12.167 把 `ledger` 抬到 15（单向：这一版成为现役以后退不回 v0.12.166；新形状的记录只在包里用了两个模板之间的认字框时才写），声明 `ledger` 15 的 UI 从 v0.12.77 起有了；把 `runtime-client` 升到修订 27（26：事件页可以要生命周期记录的阶段；27：运行态事实可以按键前缀读），下限仍是 18；把 `package` 升到修订 48（两个模板之间的认字框）；v0.12.165 把 `ledger` 抬到 14，声明 `ledger` 14 的 UI 从 v0.12.75 起有了；v0.12.165 把 `runtime-client` 升到修订 25、下限抬到 18（控制台的连接上也回模拟器主程序在哪个桌面，低于 18 的控制台读不了；状态请求可以用 `with_pending_move` 问这个程序的挪动在等什么；声明 18 到 24 的控制台照旧得到回答），把 `ledger` 升到修订 14（单向：跑过这一版的安装不能再回到更早的版本），多了外部步的标签和结果、运行记下的显示映射里的词 `factor`，声明 `ledger` [3, 13] 的读者读不了；把 `actingd-config` 升到修订 49（外部步可以运行的程序 `external_runners`，只能在配置文件里写；实例的显示规则可以直接给倍数 `scale.factor_milli`；两样都不写的配置照旧），把 `package` 升到修订 47（`linear_steps` 的一步可以是外部步，把实例借给其中一个程序；不写的包照旧，更早的 Runtime 不认写了它的包），并新增接口 `external-proxy` [1, 1]（Runtime 和这种程序在标准输入输出上的行协议，以三步握手开头）；v0.12.160 把 `runtime-client` 升到修订 24（工具的保留 `quiet_or_lift` 不再把运行叫停：它等在跑的运行自己结束，到时间还有运行在跑，这次保留失败、被撤掉、什么都不改；暂停的排空时间可以要到 3600000 毫秒；词、成员、请求都没变，人的暂停照旧）；v0.12.158 把 `runtime-client` 升到修订 23（客户端可以问一个实例的资源池在请求那一刻的读数，`PoolView`：每个池的读数或者读不到的原因、上限、回复规则和游戏根给它的名字，什么都不记录；以前的请求照旧回答，更早的 Runtime 不认这个请求、会断开连接，客户端报不支持）；v0.12.157 把 `package` 升到修订 46（一张列表没读成，`read_list` 步的或 field list 的，这一趟现在默认以失败结束；列表可以声明 `on_unresolved: warn`，照旧只写警告、接着往下走，field list 多了这个成员；两样都不声明的包照旧准入，更早的 Runtime 不认声明了 `warn` 或 field list 这个成员的包）；v0.12.154 把 `package` 升到修订 45（步骤计划可以声明 `again`：屏幕回到这一段第一步所在的页时，这一段从头再走一遍，最多走声明的轮数；每一轮都回到那一页的运行以失败结束，这种失败不起恢复、不马上重跑；不声明的任务照旧，更早的 Runtime 不认声明了它的任务）；v0.12.153 把 `package` 升到修订 44（游戏根的 `interrupts.json` 里一条可以声明结果 `maintenance`：碰到这一页的运行就此结束，这台实例的任务按连着碰到的次数越等越久，下一趟冷启动去试；不声明的根照旧，更早的 Runtime 不认声明了它的根）；v0.12.151 把 `package` 升到修订 43（`linear_steps` 的包里，挑选那一步可以声明自己的 `expect_identity`：按下以后读到达的那一页上的名字，和刚挑中的那一项比，对不上或读不出就在后面的输入发出以前结束这一趟；不声明的包照旧，更早的 Runtime 不认声明了它的包）；v0.12.148 把 `package` 升到修订 42（包可以多写两个可选成员：翻页选择的 `seek.within_page`，翻到目标页以后在页内拖着读；共享读的 `lines.band_height`，一行高的名字块只读正中的几行；两样都不写的包照旧，更早的 Runtime 不认写了其中一样的包）；v0.12.141 把 `ledger` 升到修订 13（单向：跑过这一版的安装不能再回到更早的版本），多了模板证据里一个可选成员（`smoothed`，只在再比的开关打开时才写），声明 `ledger` [3, 12] 的 UI v0.12.49 及更早的读不了；同时把 `actingd-config` 升到修订 48（一个开关：帧闸缩过的帧上，原样没过线的模板两边柔化以后再比一次，`execution.smoothed_retry.enabled`，默认关；不写这个成员的配置照旧）；v0.12.138 把 `actingd-config` 升到修订 47（实例可以声明素材变体 `execution.template_variants`：包可以在 `resources/template_variants/<名>/` 下给某张模板另带一张图，只给声明了这个变体的实例读；带这个目录的包在准备时会被检查，不写这个成员的配置照旧）；v0.12.137 把 `runtime-client` 升到修订 22（事件页在被要求时可以带上每条效果意图的取样证据 `with_sampling`；多一个只读请求 `DisplayRuleView`，回答一台实例上这样大小的一帧会按什么规则映射；退役三个 agent 会话请求和 `AgentSessionStatus`，它们没有任何发送方），把 `actingd-config` 升到修订 46，退役了 `agent_dispatcher` 一节：配置文件里写了它的不再读得进（升级前先去掉），别的配置照旧；v0.12.137 起 `ApplyInstanceChange` 还能把删掉的一台模拟器实例应用进去、不用重启（Lab 的 `instance remove` 从 v0.12.139 起发它）；v0.12.131 把 `runtime-client` 升到修订 21（多一个请求 `ApplyInstanceChange`：问改过的配置文件只动了哪一台实例；v0.12.131 只提供试算，不记账、不改任何状态，v0.12.132 起还能把加进来的一台模拟器实例应用进去、不用重启，v0.12.134 起已绑定的安卓手机也可以），之前各修订的请求和回答都没有变；v0.12.130 把 `actingd-config` 升到修订 45，退役了 `policy` 一节的成员 `monitor`：配置文件的 `policy` 里写了它的不再读得进（升级前先去掉），别的配置都没有变；同一版把 `runtime-client` 升到修订 20（账本查询可以只留某一个任务的调度运行的记录，`policy_task_prefix`），之前各修订的请求和回答都没有变；v0.12.129 把 `actingd-config` 升到修订 44，退役了两个顶层开关：配置文件里写了 `frame_retention_enabled` 或 `device_diagnostic_mode` 的不再读得进，别的配置都没有变；v0.12.128 升到修订 43（模拟器控制一节的一个键：重启时厂商的停止命令停不掉的模拟器，是否结束它自己的进程；v0.12.139 起 Runtime 自己给空闲实例发的停止也归这个键管），v0.12.123 升到修订 42（实例可选的显示布局规则），v0.12.120 升到修订 41（启动闸给刚起的模拟器留余量的两个键），之前各修订的配置都没有变；v0.12.116 把 `ledger` 升到修订 12（单向：跑过这一版的安装不能再回到更早的版本），多了 iOS 手机上跑一趟的记录和模板证据里一个可选成员，声明 `ledger` [3, 11] 的 UI v0.12.43 及更早版本读不了这两类记录；同一版把 `runtime-client` 升到修订 19（resume 可以说明只有人能处理的那一页已经处理好了）、把 `package` 升到修订 41（游戏的应用表可以按设备系统各写一个应用，共享插页可以声明成只有人能处理）、把 `actingd-config` 升到修订 40（实例的模板分数容差），之前各修订的包、请求、回答和配置都没有变；v0.12.112 把 `package` 升到修订 39（读列表可以把跳过了几格发布出来、可以声明读不全算失败；挑选步跳过了词典外的名字又没找到要的时，可以落一个自己的结局键）和 40（循环打头的挑选步落空时可以用自己的键结束运行），较早修订的包照常运行；v0.12.111 把 `package` 升到修订 38（挑选步可以跳过词典外的名字），较早修订的包照常运行；v0.12.110 把 `package` 升到修订 37（挑选步的翻页扫描可以直奔变量点名的那一页），把 `runtime-client` 升到修订 17（手动发起的运行可以指明前置包从哪里读），之前各修订的包、请求和回答都没有变；v0.12.108 把 `package` 升到修订 36（循环的一轮可以读自己的数、读数可以声明什么算作一个数、按压步骤可以按弹窗的最大），v0.12.106 升到修订 33（线性包可以声明有界的循环），较早修订的包照常运行；v0.12.105 把 `runtime-client` 升到修订 16（给目标页的读取加了几个部分，给实例事实的读取加了一个可选成员），v0.12.104 升到修订 15（新增那种读取），两次都没有改动前一个修订的任何请求和回答，所以较早修订的监控台照常可用、显示它认得的部分；v0.12.103 把 `ledger` 升到修订 11（单向：跑过这一版的安装不能再回到更早的版本），记录的形状没有变，所以声明 `ledger` [3, 10] 的 UI v0.12.36 仍读得了每一条记录；v0.12.86 把 `ledger` 升到修订 10（单向），所以声明 `ledger` [3, 9] 的 UI v0.12.33 及更早版本只能配到 v0.12.85。0.11 系列的 UI、安装向导和标准包都不能用于 0.12。
- **调度。** 守护进程 `actingd` 常驻，调度多台实例：MuMu 模拟器和 USB 连接的安卓真机。任务由时钟槽和实例事实触发；业务任务按单次净收益除以预计运行时长排序，净收益未知或不为正的不派；资源池有停止线与硬红线；可以为账号的资源池设目标，目标的缺口计入对应任务的收益；花费由线管着的池可以设一条线，低于线时花这个池的任务按它从线下拿走的量被压低，离线越远压得越重；也可以给实例记下练谁、练到哪一档，每次评估前按标准包里的规则表、进度列表和持有算出这些角色还缺多少，叠在目标上；一条任务在某台实例上连着失败时，重派的间隔逐次拉长，等到最长间隔以后仍在失败、别的任务却在成功，就在这个活动窗口里搁置；每个没派出去的候选都记下原因。一段时间没有待办的实例按配置关掉应用或停掉模拟器，下一轮任务前再唤醒；睡着的时候，只花会回的池、而池子还没到触发线的任务不会把它提前叫醒。自动启动模拟器前先看主机的可提交内存余量，低于配置的保留量就等；两次自动启动之间隔开配置的间隔；余量持续低于配置的缓解线时，关掉一台没有在跑任务的模拟器，一次一台，等余量回到保留量才再开；恢复梯子重启模拟器也过同一道闸，被拦下的实例保持停着，由唤醒再启动。
- **识别与恢复。** 八种识别目标：模板匹配、颜色、颜色摘要、仅点击、OCR、ONNX 神经网络、组合条件、数值比对。标准包按 1280×720 制作，同比例更大的画面缩到这个基准。例行任务失败后由配置里的恢复阶梯接手；阶梯用尽、实例被隔离等人处理、或运行以规则列出的结果码失败时，可以按配置唤醒已登记的智能体会话。只属于一台实例的故障只围住那一台，其余实例照常运转。
- **账本与证据。** 每一步看到了什么、点了哪里、得到什么结果都写进本机的 SQLite 账本，每条带结果的记录带一个登记过的结果码；截图按内容摘要存储，按类别到期清理。
- **Lab 与 MCP。** `actinglab` 的一张操作表（171 个操作）同时驱动命令行和 MCP 服务 `actinglab-mcp`（Windows 上 171 个工具，不分档）：录制任务包、检查与试跑标准包、放置标准包、添加实例、部署与回退。第一代的 `actingctl mcp-serve` 和 `actingctl` 本身从 v0.12.168 起不再提供。
- **安装。** 三条路：UI 仓的安装向导 `acsetup`（从一份安装集安装）、Tools 里的 `actinglab new <新根> --build <发布目录>`，或按 [INSTALL.md](distribution/windows/INSTALL.md) 手动铺开。0.12 的安装从空的状态根开始。
- **实机现状。** 在项目自己的机器上，0.12 系列的 Runtime 调度七台 MuMu 实例，四个标准包每天按目录跑例行批次。标准包的内容覆盖还不完整，未公开。
- **还没做成的。** 同一台设备上多个应用的轮换调度，目前只接受绑在同一部 iOS 手机上的几个实例，模拟器和安卓真机上的还没做；比基准更宽或更高的画面，从 v0.12.123 起只在游戏根或实例声明了显示布局规则时按规则映射，没有规则的照旧拒绝；在项目自己的机器上只在一台画面和基准相差不到一个像素的手机上跑过，真正更宽的真机还没验过；iOS 设备后端（`apps/acib`；自 0.12.111 起发版的 Tools 压缩包带 `acib.exe` 和它的第三方许可声明）从 v0.12.116 起能在绑定的 iOS 手机上截图、输入、起停应用并跑任务（v0.12.116 和 v0.12.117 打不开真手机的输入，v0.12.118 起照 `acib` 实际打印的样子读触控探测的答案；到 v0.12.118 为止，单独一台手机上的应用不在前台时没有谁去起它，v0.12.119 起每一趟之前先用这台实例的启动包把它带到前台），从 v0.12.117 起 Lab 能把 iOS 手机加成实例、把实例在模拟器和手机之间改过去（`instance add --handset ios`、`instance device`），还没有在项目自己的机器上经过整天的调度。

## 文档

- [REFERENCE.zh-CN.md](./REFERENCE.zh-CN.md)：从本页移出的详细参考（架构、一次请求怎么走、调度与恢复、证据面、守卫、Workspace 成员、设备与识别、MCP 服务、构建与运行的命令），不随每次发布更新。
- `contracts/`：合约，行为以它为准。
- [INSTALL.md](distribution/windows/INSTALL.md)：安装、配置、启动与关闭、看门狗、升级边界。
- [RELEASE-NOTES.md](distribution/windows/RELEASE-NOTES.md)：各版本的变化。

## 参与

欢迎开 issue。提交身份守卫只接受作者与提交者都在本项目白名单内的提交，因此其他账号的 PR 过不了 CI；改动建议请写在 issue 里。运行时报告、账本、可变状态与发布指针都写在运行时状态根下，绝不写进资源包。

## 许可

`AGPL-3.0-only`。完整文本见 [LICENSE](./LICENSE)。第三方材料见 [NOTICE.md](./NOTICE.md)：本仓没有其他自动化项目的源码。整个项目族的上游许可矩阵见伞仓的 [LICENSE_POLICY.md](https://github.com/HS7097/ActingCommand/blob/main/LICENSE_POLICY.md)。

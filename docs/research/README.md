# Khor 技术尽调 · 2026 年 12 月

**新增调研**　[以 Task 为中心的跨设备协作](task-orchestration.md)从用户目标出发，对照原版委派、设备调度、断线恢复和人工审批，记录与 Zed 的依赖解析实验。工作流引擎尚未选定。

> 这是清理前的技术调查快照。文中提到的源码路径、运行现状和实验建议对应各章注明的 Git 提交。可用 `git show <提交>:<路径>` 阅读当时的源码。最新取舍见[选型记录](../decisions/README.md)。

2026-12-19 更新 · Khor 基线 `99875be2a` · Sailry、Zed 与插件专项复核至 `2a9649ef3` · 已定选型与待验证方案

**我建议把执行机上的智能体适配器、终端视图和通用 GUI 组件交给上游。Khor 集中负责用户在哪台机器上、对哪个会话、以什么权限做了什么，以及断线后怎样可靠地接回来。** 第一项验证放在“消息有没有送到正确的会话”。它同时影响稳定性、临时协作和后续能删多少代码。

**选型更正。** [Codux 在 10 月 19 日宣布归档](https://github.com/duxweb/codux/commit/f480093bbbb5bdb80eb4d50340e331de250b2fd5)。团队后续的 [Sailry Code](https://github.com/sailry/sailry-code/blob/5e93f290c717b316e0d981280891ec2b1f9f9cea/README.zh-CN.md) 是完整应用，[Sailry Harness](https://github.com/sailry/sailry-harness/blob/e1b631eb6dab89d6032b08bbf181299d25f6c534/README.zh-CN.md) 是运行时和 SDK。[成品的桌面和手机端](https://github.com/sailry/sailry-code/blob/5e93f290c717b316e0d981280891ec2b1f9f9cea/ARCHITECTURE.md#L130-L135) 都用 Go 与 MyGo。Flutter 属于 Harness 参考应用。旧版 GPUI 与 iroh 实现只作历史参考。建议采用 Sailry 的消息确认与恢复规则，暂不整套迁入。[会话与终端调查](sailry.md) · [SDK 取舍](sailry-sdk.md)

## 最值得先处理的发现

1. **Khor 也有你在 Ghostex 上担心的体验风险。** 已经提示读取中断时，只要上一份能力还在，发送按钮的局部判断仍可为真。普通消息写完本地连接后，客户端就可以结算草稿，执行机随后仍可能拒收。系统已有租约、通知和部分退回文字的处理。先用已有请求号和执行日志补齐“确认中、已接单、已拒绝”的依据。尚未证实真机发生丢失或误投。[源码路径和验证方法](sessions.md)
2. **最先能少养的是两套智能体翻译器。** 主线中的内置 Claude 和 Codex 会转到 Khor 自己的程序。6 个候选文件共有 3,752 行，含注释和测试。接入上游后按行为逐项删，不能把总数当成已节省量。40 个预设里 38 个能在公开 ACP 目录找到同名 ID。19 个可直接比较的 npm 包字符串有 18 个不同，建议由审核过的快照生成目录，减少人工追版本。[逐项对照](adapters.json)
3. **网络有两份补丁可以先试退。** 核对 9 个本地覆盖包的 56 个 Rust 差异文件后，优先验证 Apple UDP 源地址与 Loro 版本向量。移动换网、旧 Relay 卡住、Peer Relay、借网和受限队列仍有独立的产品要求。每次用同一个故障验证上游原版，成功一个退一个。[网络审计](network.md)
4. **内置 Zed 编辑器已定，插件另有接入工作。** 建议一个扩展入口，分别接 Zed 扩展、ACP 智能体和 MCP 工具。Khor 已能在执行机启动 DeepSeek Harness。可信模块可借鉴 Cordis 的依赖管理，按机器和会话执行授权。已核对 1,616 条 Zed 索引和 9 个样本，仍需验证实际运行与官方市场服务接入条件。[插件架构](plugins.md) · [Zed 市场核查](zed-extensions.md)

## 选型表

| 领域 | 选型或候选 | 能替换什么 | 需要验证什么 |
|---|---|---|---|
| 整个应用 | [Sailry Code](https://github.com/sailry/sailry-code)、[Ghostex](https://github.com/maddada/Ghostex) 和 [T3 Code](https://github.com/pingdotgg/t3code) 比较会话体验 | 有条件地连外壳和会话管理一起换 | 暂无整套采用首选。须能只保留一套身份、连接、执行与同步，保住独立分享和借网，分发许可适合 |
| 智能体与发现 | [Claude Agent ACP](https://github.com/agentclientprotocol/claude-agent-acp/releases/tag/v0.118.1)、[Codex ACP](https://github.com/agentclientprotocol/codex-acp/releases/tag/v2.16.1)、原生 ACP、现有发现库 | 手写翻译、重复的只读列表和部分历史解析 | 读取不唤醒写进程，账号与会话身份稳定，断连、审批、工具、附件和恢复都通过。仅有历史时默认只读 |
| 内置编辑器 | **已选定 [Zed editor](zed-editor.md)** | 直接在 Khor 的 GPUI 窗口内复用 Zed 编辑视图和缓冲区。打开文件即编辑，不分轻重模式 | 核对许可和 GPUI 版本，验证远程保存、冲突、断线和撤权。移动端适配另验 |
| 插件与扩展 | [Cordis 机制](cordis-internals.md)和 [Zed 扩展宿主](zed-extensions.md) | 复用成熟的依赖、清理和扩展加载逻辑。ACP、MCP 继续用原有协议 | 服务按使用者隔离，撤权立即生效。先验证资源类扩展，再验证远程语言服务 |
| 内置浏览器 | [Wry 与完整 GPUI 浏览器调研](zed.md) | 继续寻找可复用的标签栏、历史、下载管理等上层功能 | 验证借网授权和多出口隔离，浏览器选型仍待确定 |
| 桌面和主题 | [GPUI](https://github.com/zed-industries/gpui) + [GPUI Kit](https://github.com/longbridge/gpui-kit) + [Lucide](https://lucide.dev/license) | 列表、菜单、对话框、布局、通用输入和图标 | 颜色跟随系统或选浅深，材质可选实色、轻透、玻璃。借网浏览器的出口、数据隔离和权限提示在各平台都可靠 |
| 终端 | iOS 先试 [GhosttyTerminal](https://github.com/Lakr233/libghostty-spm)，Mac 可共用。Android 先试 [SagerNet](https://github.com/SagerNet/libghostty-android)。Web 保留 xterm | 手机的输入法、选区、滚动、绘制与手势适配 | Android 发布包仍为 alpha。回放零写入、只有控制者应答、尺寸变化、中文、粘贴和全屏 TUI 正常后分平台替换 |
| 设备与分享 | iroh 身份、现有根信任、独立访客入口、执行机授权 | 避免再建账号体系或自制整套凭证协议 | 一条会话和一台机器可分别临时邀请。不暴露个人设备表。允许写入须先解决执行隔离。撤权作用于已开的连接 |
| 网络 | iroh 原生传输与发现，按需考察 blobs 和 irpc | 一部分重复的底层处理与文件管道 | 直接、中继、同伴转发的真实业务恢复与旧版本兼容通过后，才能删对应本地行为 |

## 同一会话的三个面

- 新建支持结构化协议的智能体会话，建议默认 **Native-GUI**。直接呈现消息、工具和审批。
- 已经运行的命令行会话留在原进程。可靠解析时可用 **GUI like TUI**，按需切到 **TUI**。没有准确输入目标时可读，不自动代用户恢复。
- 普通 Shell 默认 **TUI**。跨原生协议和 CLI 需要重启时，先说明会发生什么。切换视图本身不应新开进程。手机、桌面和访客看到的可操作范围由执行机决定。

## 下一步只做一个小验证

在一台隔离执行机上，先沿用现有界面和注册入口，显式注册 Claude 的独立 ACP 包，仅用于测试项目。用临时目录与测试身份，不更改内置默认，不碰日常会话。优先选发布目录有固定摘要的目标。先核对安装来源、认证及发行条件。

| 次序 | 操作 | 通过标准 |
|---|---|---|
| 1 | 从已有客户端打开只读历史，再建立一个可写会话 | 仅看历史不抢写入权。按能力展示可用视图，核对同一对话标识。无 PTY 不展示 TUI，无法接管时明确显示只读 |
| 2 | 退出智能体并保留 Shell。模拟远端读取中断和回前台。准备附件时换宿主 | 可以继续编辑。旧按钮、快捷键、重试和审批均不能把内容投给错误进程 |
| 3 | 两个窗口同时发消息。分别在写完帧、宿主记账与回执返回之间断线 | 宿主接单可查。拒绝能找回文字和附件。未确认的请求不自动重复执行，内容相同的两次主动发送仍可区分 |
| 4 | 重开视图、取消任务、恢复对话、切账户和工作目录 | 原生 ID 和执行机正确。只销毁本次应释放的资源。没有额外写入者或跨账户泄漏 |

通过后再退 Claude 的自研翻译，Codex 复用同一组验收。上游缺少某个行为时先把缺口限定在该适配器。隔离试验失败只要取消测试注册，旧会话继续可用。后续将手机终端、单会话分享、网络补丁分别验收。插件调研按[插件验证顺序](plugins.md)单独记录，不改变本节的会话验证优先级。整套桌面迁移留到借网浏览器和远端终端验证后决定。

## 阅读与复核

- [Khor 插件设计与 Rust 选型](plugins.md) · [DeepSeek 如何使用 Cordis](cordis-internals.md) · [Zed 插件市场与样本](zed-extensions.md)

- [内嵌 Zed 的决策与借网浏览器调研](zed.md) · [Zed editor 的源码与接入边界](zed-editor.md)
- [Sailry 如何处理弱网发送、会话恢复与终端接管](sailry.md) · [可导入的 SDK 与接入成本](sailry-sdk.md)
- [会话发现、三个面、适配器和发送回执](sessions.md)
- [整套应用、桌面、主题、借网浏览器和后端资源](clients.md)
- [手机终端源码、操作体验与验收表](mobile-terminal.md)
- [单会话、单机器授权与 awesome-iroh 取舍](sharing.md)
- [9 个本地依赖与回归用例](network.md) 和 [56 个文件的摘要与差异](patches.json)
- [首轮筛选记录](initial-review.md) · [早期会话讨论原文](session-views.md)

**证据边界。** 这轮已核上游清单、代码调用、发布元数据、依赖差异与按钮逻辑。没有启动厂商程序、安装新依赖到产品、运行真机或测量资源。按约定跳过性能横评，GPUI 的收益仍是假设。复用方案需经功能验证，许可和发行条款需在选定具体交付方式后复核。未修改 Khor 工作树、合并或发布。

原始调查包另存了只读复核脚本与缓存说明。这里保留[适配器对照](adapters.json)和[依赖补丁清单](patches.json)，便于追溯当时的版本和差异。

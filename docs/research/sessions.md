# Session 选型与淘汰条件

## 最值得先删的两套实现

**把内置 Claude 与 Codex 的协议翻译逐个交给 ACP 上游。** 首次试验从 Claude 开始，用上游独立进程承接一条隔离会话。维持现有 ACP v1 客户端和 Khor 远端宿主，降低同时改变的变量。Codex 走同一组验收，先解清分发依赖。先不换 GUI 就能验证这个最大的不确定项。

### 主线实际怎么启动

基线 `99875be2a`。这部分按可执行路径核对。旧的 `docs/ACP.md` 和部分源码注释反映了不同阶段，不能单凭注册表里的名字判断最后运行的程序。

| 场景 | 主线证据 | 迁移影响 |
|---|---|---|
| 默认新建 | `crates/node/src/lib.rs:5312–5333` 让显式注册优先，随后可能选内置规格，固定 KHOR_CODEX / KHOR_CLAUDE 等情况还可落回 shim。实际命令在执行设备解析 | 不覆盖明确注册的命令，远端不接受手机传来的可执行文件路径 |
| 解析内置规格 | `crates/sync/src/agents/registry.rs:64–101,391–406` 中 Builtin 记录保留旧 argv。最终 `crates/node/src/lib.rs:2698–2719,6840–6843` 将这两种 Builtin 转到本机签名 Khor 的 `_cagent` / `_codexagent`。非内置注册走自己的启动规则 | 仅把 npm 版本更新不会替换这两个进程。替换点是执行机的启动解析、安装校验、身份和能力协商 |
| 发现与来源 | `crates/node/src/session_import/discovery.rs:22–57,119–161` 对内置进程核对名和版本并从原生目录取列表。只读预览抑制 npx 自动安装。另有受限制的本地读取路径 | 切到上游后须根据真实握手使用列表，逐项退役原生重复读取，保留无下载预览和拒绝登录失败时绕过 |
| 仅查看 | `crates/acp/src/session_read.rs:13–31,83–113,252–323` 已有能力检查、游标、暂存和失效重读。执行端 `observation_read.rs:211–338` 核对配置、串行刷新、成功才更新本地观察副本 | 上游支持时用同一条读链。内置适配器的握手不能因客户端支持就假定也支持。配置改变后旧缓存不能直接获得执行权 |
| 外部宿主与接管 | `session_import/external_owner.rs:22–85,278,319` 只认可两个精确版本和参数，对非 Unix 目录身份证据保守返回空。`session_import.rs:32–78` 保留特定历史版本别名。`lib.rs:5480–5507` 转换另有显式分支 | 新的二进制发放、版本与参数都要重新校验，不能扩大为任意同名程序。先验证归档、配置目录和 writer 语义，再更换识别依据。Windows 无证明时回只读 |
| 定向留言与原始输入 | `crates/node/src/native_queue.rs:1–25` 对 Codex 用带线程标识的 queue，DSH 有另一种入口。`terminal_control.rs:1–23` 在 CLI/MCP 已有 token、generation、revision | 区分排队、已接收和已完成。不能假定 GUI、外部 TTY 和所有智能体都享有相同保障 |

**可清理范围。** Claude 侧 `cagent.rs`、`cagent_config.rs`、`cagent_exec_title.rs` 共 2,104 行。Codex 侧 `codexagent.rs`、`codexagent_config.rs`、`codexagent_updates.rs` 共 1,648 行。共 3,752 行含测试与注释，只是检查范围。必要的标签、审批回归和错误映射会留下。另有启动分派、CLI 命令、版本校验、运行包清单、转换入口及测试需要一起退。不能一改注册表就删文件。[逐项计数](adapters.json)

### 用哪个上游

| 候选 | 核实的能力与限制 | 建议 |
|---|---|---|
| [Claude Agent ACP 0.118.1](https://github.com/agentclientprotocol/claude-agent-acp/releases/tag/v0.118.1) | 发布资产包含 Mac、Windows、Linux glibc/musl 的 x64、arm64 共 8 包。[说明](https://github.com/agentclientprotocol/claude-agent-acp/blob/v0.118.1/README.md#L42-L93)列明可无需用户安装 Node.js，也可指定符合要求的 Claude Code 2.1.327+。支持 v1 和预览 v2 | 第一候选。先在测试执行机以显式注册使用原包，确认签名、启动、账户、工具审批、中文、图片、取消、退出、恢复。适配器与随附 CLI 分别审查。兼容旧 CLI 的声明要精确 |
| [Codex ACP 2.16.1](https://github.com/agentclientprotocol/codex-acp/blob/v2.16.1/README.md) | 已用 Codex App Server 翻译。该版本[发布页](https://github.com/agentclientprotocol/codex-acp/releases/tag/v2.16.1)未列独立附件，本次 ACP 目录仅 npx。包带兼容 Codex 依赖，CODEX_PATH 可指定真实程序 | 允许已有 Node 的宿主先用固定包。无 Node 时先保持当前路径。须证明 app-server 的账号、目录、沙箱、审批、子会话、恢复和原生队列没有倒退 |
| [cmux-codex-acp](https://github.com/manaflow-ai/cmux-codex-acp) | Rust Translator 和 stdio 程序，一个 app-server 可承载多线程。项目声明 GPL-3.0-or-later | 若分发条件和协议覆盖合适，作为 Codex 免 Node 候选。共享进程降低副本数的同时扩大故障范围。不得把可共享等同于允许跨账户、工作区或访客混跑 |
| 原生支持 ACP 的智能体 | [ACP 官方探测](https://github.com/agentclientprotocol/registry/blob/4a648bfb580c1870a33886a1373abf9b98c06ca9/.protocol-matrix/latest.md) 2026-12-17 覆盖 43 个，42 个 initialize 成功，session/resume 的方法探测 16 个支持、13 个需要认证、10 个无此方法、4 个其他 | 直接使用其原生 ACP，由握手和本次操作确定能做什么。不能拿探测表当当前设备的结果 |

以上适配器由 ACP 项目维护。对 Claude，产品接入前单独复核 [Anthropic 分发和认证条件](https://code.claude.com/docs/en/legal-and-compliance) 与 [Agent SDK 说明](https://platform.claude.com/docs/en/agent-sdk/overview)，不要由适配器的 Apache 许可推导能转售、代登录或随意重打包厂商二进制。访客不获得主人的凭证。对 Codex，[App Server](https://learn.chatgpt.com/docs/app-server) 是厂商接口。已有适配器能完成的翻译优先交它维护。

**分发上的实际差异。** 逐项对照 [ACP 目录](https://cdn.agentclientprotocol.com/registry/v1/latest/registry.json) 和 [Claude 发行元数据](https://github.com/agentclientprotocol/claude-agent-acp/releases/tag/v0.118.1)，8 个独立压缩包里只有 6 个出现在该日目录，对应 URL 和 SHA-256 都一致。两个 Windows 包只在发行页。各平台单包约 182–209 MiB，建议仅在执行机按平台按需安装，手机和只读端不随包携带。首个隔离试验可用目录中有摘要的 macOS arm64 或 Linux x86_64。Windows 单独审查来源、签名和更新，不能从其他平台猜地址。这里核对的是发布元数据，未下载或验证二进制。

[Claude 的 npm 包](https://github.com/agentclientprotocol/claude-agent-acp/blob/37be4f3713172c663ab048485f34e683e117bdc7/package.json)要求 Node ≥22，独立包可省去它。[Codex 的 npm 包](https://github.com/agentclientprotocol/codex-acp/blob/39db6945183e308712631e1f2ecec94f2ce4139c/package.json)对 @openai/codex 使用 ^0.178.0，也有其他范围依赖。仅固定顶层版本不足以复现整个运行环境，使用审核过的依赖锁、完整性和离线可用的安装目录。交叉对照在 [adapters.json 的 release_check](adapters.json)。

### 能减掉的目录与发现工作

- `crates/sync/src/agents/registry.rs` 的 KNOWN 静态表 40 项。[上游分发目录](https://cdn.agentclientprotocol.com/registry/v1/latest/registry.json) 当日取样 46 项，按字面 ID 交集 38 项。两侧均给出 npx 包的 19 项中，18 项包名或版本字符串不同。与 43 项的协议探测表用途、时间和覆盖不同。差异表见 [adapters.json](adapters.json)。差异只用于安排核查次序，无法推断每个旧入口的运行状态。
- 用[目录格式](https://github.com/agentclientprotocol/registry/blob/4a648bfb580c1870a33886a1373abf9b98c06ca9/FORMAT.md)生成**随版本固定的快照**，保留已审核的版本、包完整性、平台和运行限制。升级评审只看差异，不让手机远程指定命令，不在读取历史时按 latest 安装依赖。内置选择、老版本别名、显式注册与本地绝对路径分开。不要让旧 argv 或可伪造的进程名证明某个执行目标可信。
- Khor 已依赖 [franken-agent-detection 0.4.1](https://github.com/Dicklesworthstone/franken_agent_detection/blob/0aa31157d399370a2fa19faa0341dc1725324880/src/lib.rs#L23-L36)，`crates/node/Cargo.toml:111` 未开启 connectors，`agent_fleet.rs:432` 已取安装信息。优先试其 [Connector](https://github.com/Dicklesworthstone/franken_agent_detection/blob/0aa31157d399370a2fa19faa0341dc1725324880/src/connectors/mod.rs#L98-L147) 补无 ACP 的只读发现。Claude、Codex 可按会话回调，返回的 [NormalizedConversation](https://github.com/Dicklesworthstone/franken_agent_detection/blob/0aa31157d399370a2fa19faa0341dc1725324880/src/types.rs#L31-L64) 仍含消息 Vec。指定实际 profile 的根，验证不会退回默认 home。先试覆盖目录索引，不让列表刷新把每条大对话装进内存。
- [agent-sessions 0.5.0](https://github.com/majiayu000/agent-sessions/blob/771963dd4eae83ee699af668b1daba58a9002f0a/Cargo.toml) 事件读取有吸引力，但发布包要求 rusqlite 0.41.1，Khor 锁 0.43.0，分别带 [libsqlite3-sys 0.39](https://github.com/rusqlite/rusqlite/blob/v0.41.1/Cargo.toml) 与 [0.40](https://github.com/rusqlite/rusqlite/blob/v0.43.0/Cargo.toml)，两者声明同一个 sqlite3 [原生链接名](https://doc.rust-lang.org/cargo/reference/resolver.html#links)。按这些版本约束无法在同一解析结果中同时满足。等上游对齐，避免再养补丁。[agent-session 0.5.19](https://github.com/eunomia-bpf/agentsight/blob/bf7d913a74b9c3b187de60a56bbdb793b6873d22/ext/session/src/process_match.rs) 有进程置信度，可用于展示候选，不能授予写权限。
- `adaptor/transcript_window.rs:1–20` 已有 256 KiB 读取窗、64 KiB 内联记录与未写完边界，`transcript_page.rs` 支持单条大记录跨页。候选若只能整段读，保留这层。附件、工具权限、分支、撤回、超长行、尾部半行、重命名、压缩和断点重读均通过后才删重复解析。原生进程和 writer 证明独立保留。

## 三个面的实际边界

一次会话有一个稳定的 Khor 标识。执行设备、适配器与账号数据目录、原生会话完整 ID 用来路由到同一条对话。哪个进程正占用它、持有哪个输入通道、当前可接受哪些动作是短期事实。客户端保存阅读位置、草稿和喜欢的视图。连接从 IPv6 切到 Relay 不换会话，宿主重启必须重新确认输入对象。

| 场景 | 默认展示 | 可以做什么 | 不自动做什么 |
|---|---|---|---|
| 支持结构化协议的新会话 | Native-GUI | 用同一条 ACP 连接处理消息、附件、进度、工具、取消和审批 | 不虚构一块正在运行的 TUI。需要另启 CLI 时说明影响 |
| 已有活跃 CLI，拿得到结构化历史 | GUI like TUI | 观察同一对话，若存在明确指向目标的输入接口才开放发送或留言。已有 PTY 时可切回 TUI | 不把预览变成 resume，不抢现有 writer，不把聊天文字粘给可能退回 Shell 的终端 |
| 普通 Shell 或无法可靠解析的 CLI | TUI | 用户显式操作真实终端。安全的只读历史仍可单开 | 不凭进程名、窗口标题、cwd 或最后一屏取得代发权 |
| 只剩记录，找不到宿主 | 原呈现的历史视图 | 显示最后更新时间。可续接时提供“恢复”，恢复后核对原生 ID 和新代次 | 不在用户按发送后无声重启，不自动把草稿投给新进程 |

**新建默认是产品建议，尚未改变 Khor。** 同一 CLI 的 GUI 与 TUI 共享进程。Native 与 CLI 互换仅在同一 writer 可以安全复用时即时完成。其他情形明确提示需恢复或另开，保持原对话和草稿。

### Ghostex、归档 Codux 与现行 Sailry 的发送逻辑

- [Ghostex 接收 agentGone](https://github.com/maddada/Ghostex/blob/v13.7.0/packages/gx-chat-core/src/session/apply.rs#L135-L148)，[活动处理](https://github.com/maddada/Ghostex/blob/v13.7.0/packages/gx-chat-core/src/session/working.rs#L133-L145)会处理过时的忙碌状态。所查[桌面输入条件](https://github.com/maddada/Ghostex/blob/v13.7.0/packages/gx-chat-core/src/composer/document.rs#L402-L434)没有把 agent_gone 本身作为统一的禁止发送条件。[发送控件](https://github.com/maddada/Ghostex/blob/v13.7.0/apps/desktop/src/app/native_chat/send_control.rs#L125-L146)还考虑输入框就绪、启动和阻止原因。普通终端聊天[发送路径](https://github.com/maddada/Ghostex/blob/v13.7.0/server/src/session_chat_queue_runtime/send.rs#L1596-L1628)可以进入[退出后再启动](https://github.com/maddada/Ghostex/blob/v13.7.0/server/src/session_chat_queue_runtime/send_heal.rs#L248-L319)。有退出提示，或 Claude/Codex 输入框消失等条件成立，且未在启动、对应进程已不在时，会尝试恢复、保留发送或报告失败。这与用户观察相符，不能据此断言所有模式都会误投。借用退出识别和消息展示，恢复由用户明确触发。
- [已归档的 Codux](https://github.com/duxweb/codux/blob/f480093bbbb5bdb80eb4d50340e331de250b2fd5/README.md#L7-L8) 的[历史调度](https://github.com/duxweb/codux/blob/f480093bbbb5bdb80eb4d50340e331de250b2fd5/crates/codux-ai-sessions/src/dispatch.rs#L1-L103)可以列举、读详情、改名、恢复和分叉，其中 restore 会生成恢复命令。[桌面宿主](https://github.com/duxweb/codux/blob/f480093bbbb5bdb80eb4d50340e331de250b2fd5/apps/desktop/runtime/src/remote/host/terminal_dispatch.rs#L313-L361)部分终端输入先确认收件再确保启动及写入。[无头宿主](https://github.com/duxweb/codux/blob/f480093bbbb5bdb80eb4d50340e331de250b2fd5/apps/agent/src/terminals.rs#L984-L1040)在 driver.write 成功后答复。两者只证明各自边界上的进展。没有一条能独自证明目标智能体接受了问题。
- **Khor 自己有一个可验证的界面缺口。** `apps/gui/src/lib/read-freshness.ts` 和 `ChatView.tsx:1150–1155,1222–1225` 能标记读取停滞，`1178,1352` 处理退役，`1726,2486` 的发送条件包含 gone、历史、忙碌、审批、输入和附件，却没有直接检查 stall 或状态新鲜度。旧 facts 尚在时，按钮是否继续允发值得优先复现。这里是源码风险，未证实真机误投。已有 `gui_input.rs` 及 `gui_host.rs:2099–2165` 的本宿主排队、令牌和取消可以复用，不再做第二套队列。

**Harness 桌面端会在首发丢回执后找回原会话。** [Harness 在执行机创建会话时](https://github.com/sailry/sailry-harness/blob/e1b631eb6dab89d6032b08bbf181299d25f6c534/ARCHITECTURE.md#L329-L339)，首条消息、目标机器、附件与请求身份有明确关系。若丢了确认，控制端查原请求和对应任务，不把相同内容再发一遍。[命令协议](https://github.com/sailry/sailry-harness/blob/e1b631eb6dab89d6032b08bbf181299d25f6c534/ARCHITECTURE.md#L603-L627) 区分传输收件、执行机持久接单和业务结果。请求号相同但内容不同要拒绝，重启后无法确认结果就保留未知。这里针对有持久记录的请求，不能延伸为任意终端按键都可重试。

[请求记录实现](https://github.com/sailry/sailry-harness/blob/e1b631eb6dab89d6032b08bbf181299d25f6c534/internal/node/admission/ledger.go#L74-L118) 和[桌面发送测试](https://github.com/sailry/sailry-harness/blob/e1b631eb6dab89d6032b08bbf181299d25f6c534/internal/desktop/acceptance/live_admission_test.go#L128)都在内部目录。另有[裁剪历史后的恢复测试](https://github.com/sailry/sailry-harness/blob/e1b631eb6dab89d6032b08bbf181299d25f6c534/internal/node/admission_replay_test.go#L15)。Khor 可以把这几种情形加入现有用例，复用自己的 token 和执行日志。断线期间保留草稿，恢复后查原执行机，对失去记录的请求不自动补发，点击与回车不能产生重复回合。这里核对到源码和上游测试，未运行该产品。

Sailry Code 手机端已有会话的普通文字另走一条待发队列。能否离线入队、重连后怎样核对版本与原请求、哪些状态能直接复用，详见 [Sailry 专项](sailry.md)。

### 上游已经给了多少

[Claude 的只读历史](https://github.com/agentclientprotocol/claude-agent-acp/blob/v0.118.1/docs/session-read.md)和 [Codex 的只读历史](https://github.com/agentclientprotocol/codex-acp/blob/v2.16.1/docs/session-read.md)都支持从握手发现 `_meta.sessionRead.supported`，在 v1 声明 session.cursors 后可以走增量。Codex 不需要拿 writer，Claude 不需要另启 Claude 和 MCP。先拿完整快照，成功后连同游标提交。无效游标重读，认证错误、断网或权限撤销不能当空会话。先读可见会话，子会话按需，手机隐藏视图时停止轮询。

[Claude 的 session/status](https://github.com/agentclientprotocol/claude-agent-acp/blob/v0.118.1/src/v1/acp-agent.ts#L8589-L8603)检查当前连接是否持有会话。未持有时，[saved 判断](https://github.com/agentclientprotocol/claude-agent-acp/blob/v0.118.1/src/session-status.ts#L1-L31)可能只说明存在非空文件，恢复仍可失败。open 也不能证明输入正可用，尤其是另一终端的 CLI。[ACP v2](https://agentclientprotocol.com/protocol/v2/overview)仍处预览，[Rust SDK 5.9](https://docs.rs/agent-client-protocol/5.9.0/agent_client_protocol/)用 unstable_protocol_v2 隔离相关接口。因此先用 v1 已有的只读能力，不把整个重构押在 v2。

确认 v2 支持时，优先消费[Claude 的提示词去重](https://github.com/agentclientprotocol/claude-agent-acp/blob/v0.118.1/src/v2/prompt-keys.ts#L1-L35)和 [Codex 的回执实现](https://github.com/agentclientprotocol/codex-acp/blob/v2.16.1/src/AcpV2Prompt.ts#L1-L49)。同一会话的同一意图保留原请求键，按上游仍记住它的范围重试。Claude 不落历史的命令有不同保留期。v1、原始 PTY 或已超出去重窗口时，不可把“超时”当作“没收到”。明确显示尚未确认，先查原请求，不能确认就保留草稿且不自动补发。

## 一次最小验证，先验证能否投给正确的人

用临时目录、独立测试身份、无副作用的固定消息。直接扩展现有 `crates/acp/tests/session_read.rs`、`crates/node/src/observation_read.rs` 和 `crates/cli/tests/{cagent,codexagent,codexagent_sched}.rs` 的案例。先跑同一组在旧路径和上游原包，失败时只保留失败能力对应的兼容入口。

| 条件 | 用户应看到 | 执行端必须证明 |
|---|---|---|
| 启动 CLI 后开 GUI，再切 TUI | 同一历史与会话，没有重启 | 只有原 writer，原 PTY 和会话 ID 未变，预览无安装、无工具副作用 |
| 退出 CLI 保留 Shell | 输入前或输入中显示“智能体已退出，可恢复” | 没有字节进 Shell。进程状态不可判定时进入确认中，不能把探测结果当授权 |
| 退出恰好在最后检查之后 | 草稿保留，不报告已发 | 只写目标专属协议通道或宿主拥有且退出即关闭的输入通道。任意共享 PTY 无法原子保证，GUI 只读或切到明确的原始终端 |
| 锁屏、断网、回前台、换设备或失去宿主 | “正在确认连接”或“只读”，可继续编辑草稿 | 使旧证据失效。靠状态事件和现有长轮询刷新，发送时在宿主内复核代次、所有权、当前输入能力和权限。健康时无固定额外跨网往返 |
| 正在工作、需批准、支持排队 | 明确显示“加入队列”“追加指令”或“等待审批” | 不让普通文字授权审批。队列绑定宿主，换代不转发，反馈与相同请求对应 |
| 发后丢回执、双端同时点发送 | 区分等待确认、已排队、目标已接收、执行结束 | 同一请求键不产生两个用户回合，不能证明时不主动重发。人工刻意发送的两条相同文本仍应可区分 |
| 换账户、换工作目录、会话分叉、归档或撤销分享 | 原视图不获得新权利 | 旧来源不能写到别的原生 ID，查阅不会复活已归档会话，撤销切断已开流 |

实现时只给现有宿主状态增加缺少的证据和用户提示。先检查 `gui_host` 的真实发送边界、`session_import/admission.rs` 和 `terminal_control.rs` 能复用多少。不要新增统一进程管理器、全局事件总线或自写 ACP v2。


## 追到代码里的两个具体缺口

### 已经知道读取停滞，还能不能点发送

在已挂接、页面可见、处于观察状态的对话里，`apps/gui/src/lib/read-freshness.ts` 用“距上次确认达到 10 秒”或“至少 3 次失败且距上次确认达到 1.5 秒”识别过期。`ChatView.tsx:1150–1155` 每秒检查。`978–991` 已经停止把它算作正常阅读，并提交通知。这个判断只表示读不到新状态，远端程序可能还活着。

在 `1723–1730,2365–2368,2485–2487`，若当前为有输入内容的实时会话、没有收到结束事件、当前空闲、没有待审批、附件可用且有之前收到的智能体能力，局部表达式仍允许发送。`canConfirm` 和 `canAnswer` 也没有直接看读取停滞。用原始调查包中的 `verify.py` 核对同一提交的原表达式后，枚举八个布尔条件的 256 种输入。单独翻转 stall 不改变任何一次结果。例子如下。这里没有统计出现频率，也没有实际点按钮。

| 读状态 | 其他信息 | 当前局部判断 | 建议反馈 |
|---|---|---|---|
| 正常 | 已挂接、空闲、有文字 | 可发 | 发送 |
| 确认中断 | 沿用同一份能力，未收到退出 | 仍可发 | 正在确认连接。保留草稿，先不发、不批准 |
| 宿主明确退出 | gone 成立 | 不可发 | 已结束。保留记录与草稿，能恢复时让用户明确恢复 |
| 恢复后是新进程 | 旧视图可能尚未更新 | 靠其他挂接和宿主检查 | 重新确认会话归属和新进程能力，禁止把旧输入自动转给新进程 |

不要仅在按钮上加一条条件就算完成。用户准备附件期间也能发生换代，键盘提交、失败重试、审批和原始终端另有入口。执行端仍须核对目标和权限。健康的有状态连接复用已有事件，过期时才要求一次新确认。超时值只是现状，避免按固定 10 秒向所有设备定时发包。

### 消息走到了哪一步

| 边界 | 对应的源码证据 | 最多能向用户承诺什么 |
|---|---|---|
| 客户端 | `ChatView.tsx:1717–1763` 创建 token、本地显示并调用 say。`apps/gui/src/api.ts:2535–2544` 用视图租约。`apps/gui/core/src/chat.rs:623–627,757–787` 校验租约，排在先前控制操作之后 | 已发起，可能还没上网 |
| 写完帧 | `apps/gui/core/src/chat.rs:785–807,808–842` 的普通输入在写入成功且符合条件时产生 SendCommitted。`crates/node/src/gui_host.rs:258–288` 写整帧或末尾的 Parts。这里不等待宿主回应。`ChatView.tsx:1182–1185` 用它结算草稿 | 已写出。不能证明远端宿主、智能体或模型收件 |
| 执行机拒绝 | `gui_host.rs:2116–2135` 有其他回合、控制或引导操作在途时，可回 Refused，带原因。`ChatView.tsx:642–653,1288–1313` 已显示拒绝，尝试移除尾部同文消息并在输入框为空时放回文字 | 这条没有进入目标回合。现有补偿有价值，但拒绝分支没有带回该请求 token。需要验证两端竞发、已有新草稿和附件 |
| 宿主记账 | `gui_host.rs:1698–1716` 在调用 prompt 之前先让 journal 接收、通知 Turning。`crates/node/src/session_content/journal.rs:622–668` 写入原消息、活动回合并另记 PromptOrigin 中的 token | 宿主接单与智能体真正接受是两步。Turning 也可来自另一个窗口，不能仅凭它认领本次请求 |
| 显式追加和排队 | `ChatView.tsx:1199–1209` 和 `gui_host.rs:2096–2115` 已按 token 处理部分结果 | 保留已有状态语义，排队、注入、发送、丢弃和执行完成分别展示 |

**先借现有回执通道补齐普通请求。** 商定能力后，执行机用同一请求标识返回接单或拒绝，区分所属会话、执行代次和发送方，结果可在重连时查询。先核对现有日志能否按请求找回结果，能靠它解决就不引入另一个消息系统。普通请求保留可恢复的载荷到明确结果为止，长附件用现有受限存储，避免常驻复制。发生超时先查结果，无法确认就标待确认，不能二次执行。旧端只确认写入时如实展示，不能伪造对方已读。

**三个最有区分力的故障点。** 一是写完帧但宿主还没读到就断开。二是日志已有消息、尚未关联请求号时中断，验证缺失标识时的恢复策略。三是宿主已记录并启动了回合、回执丢失。每个故障都用两条内容相同但请求号不同的输入做对照。先扩展 `apps/gui/scripts/check-chat-poll.mjs` 的真实 ChatView 与模拟传输、`check-chat-drafts.mjs:195–197` 的新鲜度检查，再在隔离执行机上让真实适配器退出和恢复。通过标准是已确认的请求不重跑，未确认的输入可找回，新草稿不会被回填覆盖，拒绝不记成成功。

这两项是静态可见的语义边界。代码已有视图租约、通知、回退、任务独占和取消。尚无运行证据表明发生了消息丢失、权限绕过或误投。

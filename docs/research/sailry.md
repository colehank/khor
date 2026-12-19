# Sailry 能替 Khor 做什么

2026-12-18 · [Sailry Code v0.5.10](https://github.com/sailry/sailry-code/releases/tag/v0.5.10) · 依赖 [Harness e1b631eb](https://github.com/sailry/sailry-code/blob/5e93f290c717b316e0d981280891ec2b1f9f9cea/go.mod#L19) · Khor 主线快照 `2a9649ef3`

**建议先采用它判断「这条消息到底发出去没有」的做法。** 在现有 Khor 旁边运行完整 Sailry，默认要同时维护两套运行时、身份和网络。单拿它的 Go ACP 客户端，又得不到最有用的恢复能力。Khor 可以沿用现有的会话标识、输入权和请求日志，由执行机统一确认是否接到了消息。首个改动应当让用户在点击前知道能否发送，断线后知道是否需要再发。

| Khor 想省掉的工作 | 从 Sailry 查到的结果 | 取舍 |
|---|---|---|
| 找到外部已开的 Claude / Codex 并接手 | 能复用自己管理的智能体上下文，没找到直接接管任意现存 CLI 的通用入口 | 外部发现继续用供应商支持的接口。把仅能读历史的会话标为只读 |
| 新建会话、去重、断线后查结果 | 桌面提交首条消息和手机提交后续文字分别有完整处理 | 采用确认规则与故障用例。复用 Khor 原有日志 |
| 同一会话在三种视图间切换 | 原生对话和终端都存在，底层对象与控制权分开 | 只有确实关联同一运行实例时才给切换入口 |
| 一套手机终端 | 成品用 MyGo 绘制 CVT 单元格，执行机管理终端 | 学控制权、重连和输入。libghostty 选型另看[手机终端调查](mobile-terminal.md) |
| 远端连接与临时分享 | 可经已配对的桌面操作目标节点，信任和数据流都受入口影响 | 保留 iroh、Peer Relay 和借网。访客权限直接限制在目标资源上 |

## 如果从头选，是否直接用 Sailry

**整套换也有成立的条件。** 若 Khor 只做「在自己的手机上控制由桌面托管的智能体」，[Sailry Code 成品](https://github.com/sailry/sailry-code/blob/5e93f290c717b316e0d981280891ec2b1f9f9cea/ARCHITECTURE.md#L5-L27) 已把桌面、无界面 Host 和手机配好，可以优先直接用它，省下自建会话、工具、终端与发布链的工作。Khor 还要求接手外部已开的会话、让访客只访问一项资源、每个网页单独选择借哪台机器的网。要保有这些体验，仍得在上游界面、路由和授权处长期维护差异。

**端口转发只覆盖了借网的一部分。** 把 MacLab 上的开发服务 3000 端口映射到手机，Sailry 有现成的[资源页](https://github.com/sailry/sailry-code/blob/5e93f290c717b316e0d981280891ec2b1f9f9cea/internal/mobile/resources/ports.go#L21-L78)与[临时隧道](https://github.com/sailry/sailry-code/blob/5e93f290c717b316e0d981280891ec2b1f9f9cea/internal/mobile/wire/forward.go#L8-L29)。这条路径在[手机监听回环地址](https://github.com/sailry/sailry-harness/blob/e1b631eb6dab89d6032b08bbf181299d25f6c534/internal/client/ports.go#L193-L213)，在[执行机连接指定的本机端口](https://github.com/sailry/sailry-harness/blob/e1b631eb6dab89d6032b08bbf181299d25f6c534/internal/node/ports/ports.go#L87-L108)。Khor 借网还要让网页经 MacLab 访问任意获准的站点，并把站点数据和本机出口隔离。只找到端口转发，无法据此判定借网已经被覆盖。

**若只换掉会话后端，** 可以把 Sailry Node 嵌入无图形、关闭其对等网络的 Go 进程。适用于决定所有新会话、工具、审批和历史都交给该节点的情形。现有外部 CLI 仍需另一套接管，Khor 与 Go 之间还要维护事件、取消、权限和升级。除非这个选择能连同旧执行机的对应部分一起退掉，否则优先接供应商维护的适配器。具体成本见 [SDK 评估](sailry-sdk.md)。

## 一条消息在弱网下经历了什么

设想用 iPhone 给 MacLab 一条已有会话发「继续」。发送后马上锁屏，MacLab 已经开始执行，手机却没收到答复。用户回来又点一次「继续」。**这两次文字相同，可能是一次误重试，也可能是用户真想发两次。** Sailry 给两次主动提交各自的请求身份。断线恢复只核对丢了确认的那一次。

1. **决定能否暂存。** 手机先检查是否有现存可写会话、有效版本和待发队列。普通文字满足条件才可以进入队列。新建会话、附件、已选中的机器人提及、正在处理的交互与原始按键不能一概套用。进入队列允许显示「待发送」。[输入入口](https://github.com/sailry/sailry-code/blob/5e93f290c717b316e0d981280891ec2b1f9f9cea/internal/mobile/composer.go#L31-L113) [准入条件](https://github.com/sailry/sailry-code/blob/5e93f290c717b316e0d981280891ec2b1f9f9cea/internal/mobile/outgoing.go#L11-L34)
2. **发送前固定目标。** 一条配对路线维护一份队列，最多 48 项，单条文字最多 64 KiB。入队先改内存，后台保存。准备好请求后，必须先把请求身份写入本地，再核对当前连接和会话，之后才可执行。模型、权限或工作目录等发生版本变化，离线文字不自动改投。刚入队和已安全落盘是两个时刻。[初始化与上限](https://github.com/sailry/sailry-code/blob/5e93f290c717b316e0d981280891ec2b1f9f9cea/internal/mobile/inbox/outbox.go#L23-L128) [入队](https://github.com/sailry/sailry-code/blob/5e93f290c717b316e0d981280891ec2b1f9f9cea/internal/mobile/inbox/outbox.go#L165-L184) [发送前检查](https://github.com/sailry/sailry-code/blob/5e93f290c717b316e0d981280891ec2b1f9f9cea/internal/mobile/inbox/outbox.go#L423-L477)
3. **收到什么才算成功。** 连接层收件、执行机把命令记入账本、该命令的业务结果、智能体完成生成，各自回答不同的问题。手机校验回执的会话和轮次，再用轮次合并对话里的气泡。命令的结果可以只是「排入下一轮」。[接单协议](https://github.com/sailry/sailry-harness/blob/e1b631eb6dab89d6032b08bbf181299d25f6c534/ARCHITECTURE.md#L603-L627) [回执校验](https://github.com/sailry/sailry-code/blob/5e93f290c717b316e0d981280891ec2b1f9f9cea/internal/mobile/inbox/actions.go#L88-L123) [气泡合并](https://github.com/sailry/sailry-code/blob/5e93f290c717b316e0d981280891ec2b1f9f9cea/internal/mobile/inbox/outbox.go#L295-L323)
4. **丢了确认怎么办。** 已经存下请求身份的消息，即使进程中止在写网络之前，也先查结果。连接恢复后拿到可信会话列表才启动核查。新连接先到、旧连接的失败后到，也会切换到查结果。已知归档的会话不继续发送。若会话从当前与归档清单中都消失，这份实现会移除对应队列项，不能据此承诺草稿永远可找回。[重启恢复](https://github.com/sailry/sailry-code/blob/5e93f290c717b316e0d981280891ec2b1f9f9cea/internal/mobile/inbox/outbox.go#L90-L128) [重新同步](https://github.com/sailry/sailry-code/blob/5e93f290c717b316e0d981280891ec2b1f9f9cea/internal/mobile/inbox/outbox.go#L187-L235) [迟到的回执](https://github.com/sailry/sailry-code/blob/5e93f290c717b316e0d981280891ec2b1f9f9cea/internal/mobile/inbox/outbox.go#L498-L546)
5. **新会话另有处理。** Harness 桌面在目标执行机预存附件，受用户和设备限制。首条消息获接纳时，建会话与绑定附件在一次事务里完成。回复丢失后，通过原请求回执或匹配的任务找回已经创建的会话。其请求账本保留七天，过期后查无记录不能证明从未执行。这个保证不能直接套给手机上所有操作。[桌面首发协议](https://github.com/sailry/sailry-harness/blob/e1b631eb6dab89d6032b08bbf181299d25f6c534/ARCHITECTURE.md#L329-L339) [账本实现](https://github.com/sailry/sailry-harness/blob/e1b631eb6dab89d6032b08bbf181299d25f6c534/internal/node/admission/ledger.go#L74-L127) [桌面用例](https://github.com/sailry/sailry-harness/blob/e1b631eb6dab89d6032b08bbf181299d25f6c534/internal/desktop/acceptance/live_admission_test.go#L128)

### 手机显示什么才不会误导人

下表是给 Khor 的界面建议。上游 [Resolve 的六种协议结果](https://github.com/sailry/sailry-harness/blob/e1b631eb6dab89d6032b08bbf181299d25f6c534/internal/client/resolve.go#L12-L85) 与 [手机的发送状态](https://github.com/sailry/sailry-code/blob/5e93f290c717b316e0d981280891ec2b1f9f9cea/internal/mobile/outgoing.go#L17-L34) 处在不同层次，用户只需要知道能做什么。

| 实际情况 | 手机上的提示与可用动作 |
|---|---|
| 只看到了历史，进程已退出或当前没有写入权 | 「只读 · 进程已退出」或「由另一台设备控制」。可以复制和编辑自己的草稿。恢复、申请接管各有单独入口 |
| 回到前台，手机还没拿到当前执行状态 | 「正在确认是否可发送」。可以输入。先保留草稿，不把最后一次在线当成现在可写的证据 |
| 已确定没有发出，或者执行机明确拒绝 | 给出具体原因、保留原文。版本变更时展示变更项，由用户决定是否按新条件发 |
| 可能已经发出，查询也超时 | 「正在核对」或「结果未知」。主要操作是查原请求，避免把「再发一条」放在原按钮位置 |
| 执行机已接单，或已经产生新一轮 | 显示「已排队」或「执行中」。以原轮次和后续事件合并，不重复生成消息 |

查询本身也会失败。下游明确答复没接到、请求已过期、完全联系不上执行机，是三种情况。转发节点允许按原请求继续核实时，保留完整的原身份。单凭超时或同样的文字都不能安全推断是否需要重发。

**不照搬它的调度。** 一条配对路线只有一个发送循环，选中一项后同步等待，该次操作设了 45 秒超时。一个会话的慢查询有机会拖住同路线另一会话的发送，保存草稿仍可独立进行。这是代码允许出现的等待，没有做实测。Khor 应保持同一会话有序，用现有并发限制隔离不同会话，不把目录、终端与消息核查放进同一条等待队列。[启动两个不同任务](https://github.com/sailry/sailry-code/blob/5e93f290c717b316e0d981280891ec2b1f9f9cea/internal/mobile/inbox/outbox.go#L69-L128) [取件和执行顺序](https://github.com/sailry/sailry-code/blob/5e93f290c717b316e0d981280891ec2b1f9f9cea/internal/mobile/inbox/outbox.go#L378-L430)

## 找回对话、接手进程与切换视图

**Sailry 对「宿主还活着吗」也只能回答一部分。** 手机在提交前能识别只读、离线、交互锁定和输入法仍在组词。会话有实时版本号，终端有独立的输入权。一个外部 Claude 已退出但 Shell 仍在，或者用户只导入了 Codex 的历史文件，靠这些界面条件无法证明原进程还能接话。[按钮逻辑](https://github.com/sailry/sailry-code/blob/5e93f290c717b316e0d981280891ec2b1f9f9cea/internal/mobile/composer.go#L247-L263) [手机使用的会话目录](https://github.com/sailry/sailry-code/blob/5e93f290c717b316e0d981280891ec2b1f9f9cea/ARCHITECTURE.md#L130-L135)

- **找得到。** Sailry 的 Node 管任务、历史、审批和工具。内置的 ACP 模式将外部智能体用作模型，宿主执行其工具请求。它知道由自己启动和保存的会话。本轮检查了程序发现、ACP 协议调用和移动端目录，没有找到可以直接复用的跨供应商外部进程接管器。[运行时分工](https://github.com/sailry/sailry-harness/blob/e1b631eb6dab89d6032b08bbf181299d25f6c534/ARCHITECTURE.md#L643-L675) [工具约束](https://github.com/sailry/sailry-harness/blob/e1b631eb6dab89d6032b08bbf181299d25f6c534/internal/node/agent/model/acp.go#L408-L450)
- **接得上。** 节点记录程序身份、会话映射和已见消息摘要。该索引每个程序保留至多 256 条记录，不等于保留 256 个常驻进程。重开时先核对历史前缀、策略和已失效的标识，再按能力尝试 `session/resume`、`session/load`。恢复不了可以向新会话回放历史。只导入单独的 Go ACP 包拿不到这套持久映射。[持久索引](https://github.com/sailry/sailry-harness/blob/e1b631eb6dab89d6032b08bbf181299d25f6c534/internal/node/agent/model/acp_session.go#L21-L49) [恢复判断](https://github.com/sailry/sailry-harness/blob/e1b631eb6dab89d6032b08bbf181299d25f6c534/internal/node/agent/model/acp_session.go#L121-L166) [旧进程用例](https://github.com/sailry/sailry-harness/blob/e1b631eb6dab89d6032b08bbf181299d25f6c534/internal/node/agent/model/acp_runtime_test.go#L118) [独立包约定](https://github.com/sailry/sailry-harness/blob/e1b631eb6dab89d6032b08bbf181299d25f6c534/sdk/runtime/acp/README.md#L44-L68)
- **能写入。** 同一个标题、目录或历史 ID 都不足以授权写入。Khor 应把「已连接原进程」「已恢复对话」「基于历史另开」「只读历史」明确分开。仅重新接入原宿主且授权仍有效时，已有的写入资格才可能延续。新会话不得静默继承旧草稿、审批和粘贴内容。

| 用户看到的面 | 切换所需的事实 | 失败时 |
|---|---|---|
| Native GUI，结构化对话 | 宿主提供可回执的原生会话，能给出当前轮次与能力 | 只展示历史，提供恢复或另开 |
| GUI like TUI，图形化观察 CLI | 有证据把事件记录绑定到同一 CLI 实例，存在明确输入通道 | 保留观察，禁止凭窗口标题或目录向 Shell 注入文本 |
| TUI，完整终端 | 同一个 PTY 仍在，当前控制权和版本有效 | 允许看回放，重新申请控制。智能体退出时标「已回到 Shell」 |

这里采用 [Khor 的三个面](session-views.md) 作为判断标准。Sailry 的普通聊天和终端有各自的身份和协议。没有证据表明任意对话天然配有同一个 PTY，不能把三个面都显示成无条件可切换。

## 手机终端哪些细节值得采用

**版本更正。** [Harness 的说明](https://github.com/sailry/sailry-harness/blob/e1b631eb6dab89d6032b08bbf181299d25f6c534/README.zh-CN.md#L63-L76) 介绍 Flutter 客户端。实际 [Sailry Code 的手机入口](https://github.com/sailry/sailry-code/blob/5e93f290c717b316e0d981280891ec2b1f9f9cea/ARCHITECTURE.md#L130-L135) 在进程内调用 `sdk/mobile`，界面是 Go 与 MyGo，终端用 [Charm 的 CVT](https://github.com/sailry/sailry-code/blob/5e93f290c717b316e0d981280891ec2b1f9f9cea/go.mod#L5-L21)。这个项目适合参考多端控制和输入，不能作为 libghostty 在移动端落地的证据。它列出的[移动端要求](https://github.com/sailry/sailry-code/blob/5e93f290c717b316e0d981280891ec2b1f9f9cea/README.md#L34-L39)是 iOS 17+、Android 8.0+ ARM64。若整套采用，需要解释 Khor 现有 iOS 15 与 Android API 24 用户如何继续使用。

| 问题 | 上游做法 | 对 Khor 最有用的测试 |
|---|---|---|
| 桌面和手机同时打开终端，查询应答混入 Shell | 手机把模拟器的查询回复读走并丢弃，由宿主答复 PTY。回滚上限 1,000 行。[屏幕初始化](https://github.com/sailry/sailry-code/blob/5e93f290c717b316e0d981280891ec2b1f9f9cea/internal/mobile/term/screen.go#L60-L80) | 用两个视图看同一个程序。实时查询只收到一次应答，回放不会向 Shell 写入任何回复。先确保执行机能完整应答，再改变现有客户端行为 |
| 重连后丢了一帧，屏幕错位 | 快照或尺寸变化时重建模拟器。增量帧必须连续。断流清掉旧输入权和组合输入，有限次重订阅，失败显示重试。[帧检查](https://github.com/sailry/sailry-code/blob/5e93f290c717b316e0d981280891ec2b1f9f9cea/internal/mobile/term/screen.go#L83-L129) [重连循环](https://github.com/sailry/sailry-code/blob/5e93f290c717b316e0d981280891ec2b1f9f9cea/internal/mobile/term/session.go#L163-L226) | 丢一帧后重取快照。断线前正在输入的中文、粘贴和控制键不得自动进入新终端 |
| 手机和桌面经同一台机器转发，调用者看起来相同 | 每次成功接管都递增版本。输入时检查调用者、版本和运行状态。[执行机判定](https://github.com/sailry/sailry-code/blob/5e93f290c717b316e0d981280891ec2b1f9f9cea/modules/code/terminal/service/operations.go#L18-L95) [接管用例](https://github.com/sailry/sailry-code/blob/5e93f290c717b316e0d981280891ec2b1f9f9cea/internal/mobile/term/session_test.go#L169) | 两个控制端经同一入口接管。旧连接迟到的 Enter、粘贴和调整大小均无效 |

Khor 的 `apps/gui/src/lib/term-replies.ts:1–23` 已解释回放应答污染，`crates/node/src/terminal_control.rs:10–24` 也有带版本的输入请求。应先核对 GUI 和 CLI/MCP 是否执行了等价限制。已有保护可通过同一批用例时，保留一份即可。另需把「草稿还在」「待发消息已保存」「后台仍有活连接」区分开。[Sailry 手机说明](https://github.com/sailry/sailry-code/blob/5e93f290c717b316e0d981280891ec2b1f9f9cea/apps/mobile/README.md#L51-L62) 明确写了 iOS 挂起时不能接收实时事件，关闭应用可能丢失未发送的草稿。

## 换网、Relay 和单独分享

**最值得移植的网络用例，是让旧连接的失败晚于新连接的成功。** 例如 iPhone 从 Wi‑Fi 切回 5G，MacLab 的新流已能读目录。此时上一条连接的探测超时，不应顺手关闭刚恢复的路径或波及其他正常业务。

- [换网触发一次限时核查](https://github.com/sailry/sailry-harness/blob/e1b631eb6dab89d6032b08bbf181299d25f6c534/internal/link/network.go#L148-L197)。实现给一次应用层检查设 [3 秒上限](https://github.com/sailry/sailry-harness/blob/e1b631eb6dab89d6032b08bbf181299d25f6c534/internal/link/network.go#L26-L30)，连拒绝帧也能说明对端会响应。清理前比较[被测连接是不是当前连接](https://github.com/sailry/sailry-harness/blob/e1b631eb6dab89d6032b08bbf181299d25f6c534/internal/link/network.go#L284-L301)。多条物理路线仍在时，[保留可用逻辑连接](https://github.com/sailry/sailry-harness/blob/e1b631eb6dab89d6032b08bbf181299d25f6c534/internal/link/libp2p_connection.go#L592-L601)，清理范围限于[被测且无其他相关流的路径](https://github.com/sailry/sailry-harness/blob/e1b631eb6dab89d6032b08bbf181299d25f6c534/internal/link/libp2p_liveness.go#L5-L22)。可直接借鉴[替换连接测试](https://github.com/sailry/sailry-harness/blob/e1b631eb6dab89d6032b08bbf181299d25f6c534/internal/link/libp2p_selection_test.go#L128)和[多路测试](https://github.com/sailry/sailry-harness/blob/e1b631eb6dab89d6032b08bbf181299d25f6c534/internal/link/libp2p_liveness_test.go#L66)的场景。3 秒是上游参数，不能直接当成 Khor 的恢复指标。
- [Sailry Link v2](https://github.com/sailry/sailry-harness/blob/e1b631eb6dab89d6032b08bbf181299d25f6c534/ARCHITECTURE.md#L2156-L2176) 用 libp2p，能先经 Circuit Relay v2 恢复，再尝试局域网或打洞。直连成功后优先给新流，已开的中继流继续原路。上游有命名中继目录和自定义配置，也明确没有自动替用户选公共数据中继。与 Khor 的公共池、Peer Relay、按页借网有不同取舍。
- **机器列表 40 ms，目录仍然卡住是可能的。** 逻辑连接可以显示首选的新直连，旧目录流仍在中继。上游会[在路线类别变化时清掉 RTT](https://github.com/sailry/sailry-harness/blob/e1b631eb6dab89d6032b08bbf181299d25f6c534/internal/link/libp2p_connection.go#L428-L462)，通过[不另行拨号的 Peer Ping](https://github.com/sailry/sailry-harness/blob/e1b631eb6dab89d6032b08bbf181299d25f6c534/internal/link/libp2p_connection.go#L496-L555)更新。这个值不能证明某一条业务流已恢复。建议 Khor 分开记录当前路径探测、具体业务所用连接、首个应答和最后进展。只有只读且仍有效的请求才能按策略重试。这里是机制分析，无法据此归因 Khor 过往某一次高延迟。

**中转机器不等于授权对象。** Sailry 手机同时记住入口和目标节点，入口目录不会递归导入下一层的设备。请求、订阅和字节流都沿入口到目标，保留原请求身份。它的手机配对让手机按入口机器的本地用户操作，执行节点使用另一种用户映射。邀请短时有效不代表配对后只能临时看某条会话。[配对和资源目录](https://github.com/sailry/sailry-harness/blob/e1b631eb6dab89d6032b08bbf181299d25f6c534/ARCHITECTURE.md#L2073-L2095) [两种授权方向](https://github.com/sailry/sailry-harness/blob/e1b631eb6dab89d6032b08bbf181299d25f6c534/ARCHITECTURE.md#L2148-L2155) [多机转发用例](https://github.com/sailry/sailry-harness/blob/e1b631eb6dab89d6032b08bbf181299d25f6c534/internal/link/resource_route_integration_test.go#L51)

Khor 可以借鉴把「经过谁」和「实际操作谁」分开保存。访客身份、授权范围、过期时间和撤销状态由目标执行机校验。切换到另一台 Peer Relay 或重新连接时，访客也只能看到原先那一项。已有访问在撤销后应停止接收新数据，不得沿路取得目录、别的会话、终端或借网权限。详见[临时分享](sharing.md)和[网络专项](network.md)。

## 对照 Khor，第一步改哪里

以下按 Khor `2a9649ef3c872c09ed224eef8761cf70872c7772` 静态核对。与总报告的 `99875be2a` 相比，这部分产品代码未变。观察到的是分散的判断时点，未在真机上证明下列窗口已造成消息丢失。

| 位置 | 现有行为 | 最小调整建议 |
|---|---|---|
| `apps/gui/src/views/ChatView.tsx:1150–1155,1723–1728,2484–2488` | 能发现长时间没读到新数据。发送按钮检查已打开、未退出、当前轮次、附件与能力等条件。可见的读取中断没有直接进入这条表达式 | 让按钮、回车、重试和审批读取同一份当前可执行动作。宿主变更、回前台或观测过期先撤销旧的可写提示。在已有订阅中恢复状态，健康时不为每次发送多跑一次网络往返 |
| `apps/gui/core/src/chat.rs:785–868`，`crates/node/src/gui_host.rs:2116–2135` | 普通发送写完会发出 `SendCommitted`，执行机仍能因另一轮正在处理而拒绝。显式追加有单独的处理 | 先给普通请求关联明确的执行机接单或拒绝结果。写完只更新本地进度。显式追加沿用原队列 |
| `apps/gui/src/views/ChatView.tsx:1182–1189,1288–1313` | 收到提交事件会完成草稿处理。遇到忙拒绝时按最近文本和输入框是否为空回填 | 以已有请求 token 关联原发送项。原消息保留为可恢复项，用户刚输入的新草稿不被覆盖。两条相同文字也能各自撤回 |
| `crates/node/src/gui_host.rs:1698–1716`，`crates/node/src/session_content/journal.rs:622–668,1635–1661` | 日志接受后才调用智能体。提示、活动轮次清单和请求来源分步记录，主机可能中途退出 | 先让记录能可靠回答「这个 token 对应哪一轮」。在既有日志中补齐一致性判断，历史无标识的记录保守处理。同一 token 换目标或内容要拒绝 |

**优先次序。** 先补执行机的结果查询和接单确认，再让客户端据此决定何时清草稿、何时可以发。最后才考虑给离线普通文字增加自动投递。第一轮无需引入 Go 服务、第二套数据库和新配对。不支持新回执的旧宿主保留现有功能，并明确告诉用户只能确认到哪一步。

### 一次隔离验证覆盖的故障

| 主动制造的条件 | 合格结果 | 可对照的上游用例 |
|---|---|---|
| 宿主接单后丢回执，随后杀掉手机应用重开 | 只查原请求。只生成一轮，已有结果能回到原会话 | [重启](https://github.com/sailry/sailry-code/blob/5e93f290c717b316e0d981280891ec2b1f9f9cea/internal/mobile/inbox/outbox_test.go#L58) · [记录裁剪](https://github.com/sailry/sailry-harness/blob/e1b631eb6dab89d6032b08bbf181299d25f6c534/internal/node/admission_replay_test.go#L15) |
| 新连接成功，旧连接随后返回超时。时间线先于回执 | 不关闭好连接。只出现一条气泡，旧回执不覆盖新轮次 | [重连竞争](https://github.com/sailry/sailry-code/blob/5e93f290c717b316e0d981280891ec2b1f9f9cea/internal/mobile/inbox/outbox_test.go#L254) · [时间线先到](https://github.com/sailry/sailry-code/blob/5e93f290c717b316e0d981280891ec2b1f9f9cea/internal/mobile/inbox/outbox_test.go#L224) · [旧回执](https://github.com/sailry/sailry-code/blob/5e93f290c717b316e0d981280891ec2b1f9f9cea/internal/mobile/inbox/outbox_test.go#L396) |
| 两台设备同时发一样的「继续」，期间又打了下一句 | 按不同 token 分辨。拒绝能找回原文，新草稿还在 | [连续发送](https://github.com/sailry/sailry-code/blob/5e93f290c717b316e0d981280891ec2b1f9f9cea/internal/mobile/inbox/outbox_test.go#L168) 加 Khor 双写入端场景 |
| 离线换模型、目录、登录身份或撤销授权，再恢复 | 不自动向新目标发消息，访客不能再取回失权资源 | [版本与撤销](https://github.com/sailry/sailry-code/blob/5e93f290c717b316e0d981280891ec2b1f9f9cea/internal/mobile/inbox/outbox_test.go#L118) · [目录未确认](https://github.com/sailry/sailry-code/blob/5e93f290c717b316e0d981280891ec2b1f9f9cea/internal/mobile/inbox/outbox_test.go#L144) |
| 同一机器的会话 A 卡住，B 正常。另一窗口接管终端 | B、目录和终端仍可交互。旧终端按键不重放 | [发送循环](https://github.com/sailry/sailry-code/blob/5e93f290c717b316e0d981280891ec2b1f9f9cea/internal/mobile/inbox/outbox.go#L404-L425)是反例候选，配合[输入权测试](https://github.com/sailry/sailry-code/blob/5e93f290c717b316e0d981280891ec2b1f9f9cea/internal/mobile/term/session_test.go#L113) |
| 手机锁屏导致前端关闭观察，执行机还在生成 | 工作继续，回前台接同一轮。只有显式停止才中断 | [原生调用取消](https://github.com/sailry/sailry-harness/blob/e1b631eb6dab89d6032b08bbf181299d25f6c534/sdk/runtime/native/client_test.go#L195-L225) 与[手机关闭观察](https://github.com/sailry/sailry-code/blob/5e93f290c717b316e0d981280891ec2b1f9f9cea/internal/mobile/wire/client.go#L129-L190)要分别测 |
| 原进程退出，只剩 Shell。恢复协议又失败 | GUI 能标出历史、恢复或另开。聊天文字绝不落入 Shell | [过时进程](https://github.com/sailry/sailry-harness/blob/e1b631eb6dab89d6032b08bbf181299d25f6c534/internal/node/agent/model/acp_runtime_test.go#L118) 加 Khor 真实 PTY 用例 |

可以先用现有 `apps/gui/scripts/check-chat-poll.mjs` 和 `check-chat-drafts.mjs` 模拟回执顺序，再在隔离执行机用[会话专项](sessions.md)里的原版适配器跑同一组故障。上游试验只有在能去掉 Khor 对应分支、还保住这些行为时，才算降低维护量。

**证据范围。** 本文检查源码和测试定义，未运行上述用例或测量内存。引用按成品 `5e93f290` 与其 Go 依赖 `e1b631eb` 固定。构建、授权边界和公共 SDK 详见 [Sailry SDK 评估](sailry-sdk.md)。

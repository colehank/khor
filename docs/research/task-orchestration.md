# 以 Task 为中心的跨设备协作

2026-12-19 · 方案调研，尚未选定引擎 · [现有架构](../architecture/rebuild.md) · [技术尽调](README.md)

**建议将 Khor 定义为以设备身份为信任基础、以用户任务为中心的分布式运行平台。用户说明要达成的结果，Khor 在授权范围内协调设备、数据、智能体和插件，交付可检查的成果。**

## 用户回来以后看到什么

用户在 iPhone 上说「修复借网断线，给我一个通过测试、可在 TestFlight 安装的版本」。即使中间换电脑、换智能体、开了三次终端，用户回来只需找到这一项任务。优先显示目前有什么结果、卡在哪里、下一步需要谁做什么。展开后再看具体会话、机器和日志。

| 时间 | 用户看到的进度 | Khor 需要掌握的事实 |
| --- | --- | --- |
| 手机发起 | MacLab 已接手，可以退出 | MacLab 已持久保存目标与验收条件，重复提交能找回同一个任务 |
| 并行执行 | Turing 已通过 Linux 回归，macserver 正在构建 | 两份结果对应同一份源码。执行机分别确认接单 |
| 等人 | 等你确认是否上传构建 A | 从其他设备审批也要对应同一份构建。换成构建 B 后，旧批准失效 |
| 上传时断网 | 正在核实构建 A 的上传结果 | 先查询原操作回执和目标服务，无法确认时明确提示，避免重复上传 |
| 完成 | 可安装的版本、对应改动、测试报告 | 目标中的每个验收条件均有证据。若只上传成功，仍需等待处理结果 |

此例假设用户允许这些设备参与和要求上传前确认。只读文件、开终端、借网仍能直接做。值得长期追踪、跨设备接力或需要交付结果的工作才需要独立 Task。用户也可以把正在进行的会话关联到任务，不必先填写计划。

## 哪些东西需要各自的身份

| 概念 | 回答的问题 | 生命周期 |
| --- | --- | --- |
| Task 任务 | 用户要什么，怎样算完成 | 跨多次计划调整，有目标、验收条件、进度和成果。执行前可以还没有会话 |
| Step 步骤 | 当前计划还要做哪些事 | 只在需要拆分时存在。保留输入版本、依赖、所需能力和是否允许重试 |
| Run 执行尝试 | 哪台机器实际做了哪一次 | 失败重试产生新尝试。同一操作的重传仍沿用原操作 ID |
| Session 会话 | 人或智能体从哪里观察、操作和接管 | 可服务于多个任务，一个任务也可以使用多个会话。纯后台操作可没有会话 |
| Artifact 成果 | 结果在哪里，能否验收 | 引用来源、版本和产出它的执行。可只传引用，读取时按资源授权检查 |

一个人能查看会话，不代表可以发消息或批准发布。分享一条会话不自动分享整项任务、兄弟会话或设备清单。已有的 [Native-GUI、GUI like TUI 和 TUI](session-views.md) 仍是同一会话的不同视图。只有历史记录或写入权已撤销时，发送前就应该说明原因，宿主收到输入还要再次检查。[会话调查](sessions.md) · [分享边界](sharing.md)

## 原版有哪些可以直接带走

以 `609cf5c1c` 为准。重建时优先移植边界清楚的行为和对应测试，先不带入整套节点。

- [记录结构](https://github.com/colehank/khor/blob/609cf5c1c67d31243ef29f1996e8580a05d3581c/crates/a2a/src/lib.rs#L25-L59)已区分任务、父任务引用和当前会话。父引用只用来追溯，不能据此取得权限。[上下文与任务归属](https://github.com/colehank/khor/blob/609cf5c1c67d31243ef29f1996e8580a05d3581c/docs/A2A.md#L101-L125)
- [接单逻辑](https://github.com/colehank/khor/blob/609cf5c1c67d31243ef29f1996e8580a05d3581c/crates/a2a/src/store.rs#L394-L408)按调用设备、智能体和消息 ID 去重。同号异参被拒绝。执行中或已结束的重复请求只返回回执。[调度检查](https://github.com/colehank/khor/blob/609cf5c1c67d31243ef29f1996e8580a05d3581c/crates/node/src/delegation.rs#L458-L477) · [已有测试](https://github.com/colehank/khor/blob/609cf5c1c67d31243ef29f1996e8580a05d3581c/crates/a2a/tests/delegation.rs#L629-L704)
- [HTTP 委派](https://github.com/colehank/khor/blob/609cf5c1c67d31243ef29f1996e8580a05d3581c/crates/node/src/a2a_http.rs#L822-L838)先记发送意图。响应丢失时[按消息 ID 有限翻页查询](https://github.com/colehank/khor/blob/609cf5c1c67d31243ef29f1996e8580a05d3581c/crates/node/src/a2a_http.rs#L657-L697)。查不到并不能证明没执行，保留[不确定时不盲发的规则](https://github.com/colehank/khor/blob/609cf5c1c67d31243ef29f1996e8580a05d3581c/docs/A2A.md#L52-L58)。
- **缺口在整项目标如何继续。** [原版 ACP 委派](https://github.com/colehank/khor/blob/609cf5c1c67d31243ef29f1996e8580a05d3581c/docs/A2A.md#L104)遇到 `EndTurn` 就结束本次任务。[恢复逻辑](https://github.com/colehank/khor/blob/609cf5c1c67d31243ef29f1996e8580a05d3581c/crates/a2a/src/store.rs#L783-L816)把已失去执行者的 `Working` 标为失败，不自动重跑。这样保护了外部操作，但还需要有人判断整项目标下一步做什么。

保留 [A2A 的任务生命周期](https://a2a-protocol.org/latest/topics/life-of-a-task/) 和 [ACP 的会话语义](https://agentclientprotocol.com/protocol/session-setup)。A2A 任务进入终态后，后续工作可以沿用上下文创建新委派。Khor 用同一用户任务关联这些委派，分别记录来源设备、服务和协议 ID。即使经过多次委派，用户仍看到一个目标。

## 谁决定下一步

**首个原型建议让每个任务有一台负责设备。** 用户可以指定，也可以接受 Khor 从有权限且适合持续在线的设备中推荐的选择。不同任务可以选不同设备，无需全网共用一台服务器。负责设备保存计划和验收进度，执行设备保管本机操作的接单记录、实际成果和回执。客户端只缓存自己有权看到的摘要。

1. **先确认接单。** 手机用稳定请求号创建任务。只有负责设备保存成功才显示「已接手」。确认丢失时凭原请求号查询，不能在另一台机器悄悄再建一次。
2. **再决定谁执行。** 先检查授权、数据能否离开原设备、工作区版本、平台、凭据位置和插件能力。随后在可用设备间比较排队、传输、执行和取回结果的预计总耗时。Turing 跑测试快，签名凭据在 macserver，最低网络 RTT 无法代替这两个事实。执行机接单时再核对权限和容量。
3. **保存决策。** 模型生成计划、查询设备状态、发起远端工作都在可记录结果的步骤中执行。恢复时读取已确认的计划版本和决定。持续很久的工作先拿执行机的作业 ID，之后等回执或查询状态，无需让手机或一条连接常驻。
4. **区分失联和失败。** 负责设备下线后，已接单的远端工作可能仍在进行。其他设备展示最近一次确认的状态和时间，暂停新派单，恢复后按原操作 ID 对账。初版接受这一可用性代价。要自动换负责人，必须能让执行机拒绝旧负责人迟到的命令，并找回未决操作，单靠心跳超时做不到。
5. **按结果验收。** 同一意图重试使用稳定操作 ID，新的执行尝试另记 Run ID。输入、计划或目标发生实质变化时，重新判断哪些证据和批准仍有效。取消先展示「已请求」，收到执行端确认后再更新，已经产生的外部效果单独显示。

对插件作者，最小接入可以只是声明需要什么能力、在哪里能运行、返回什么结果。需要远程长任务时再提供接单、按操作 ID 查询和可选取消。插件不需要实现设备发现、工作流重放或整套界面。不能查回执、也无法去重的外部写操作，失联后交给用户核实。

## 哪些现成项目值得用

以下比较按复用边界划分。对照场景是个人设备网，用户不必再运维一套服务器。

| 问题 | 上游实际提供什么 | 给 Khor 的建议 |
| --- | --- | --- |
| 智能体说做完了，任务算完成吗 | [OpenAI Symphony 规范草案](https://github.com/openai/symphony/blob/be10a1b79df723d6d7612b5651c8522704dafb2e/SPEC.md#L38-L58)从工单派发工作，有并发限制和统一的重试、核对逻辑。一次运行成功可以只到人工审核 | 借用验收独立于执行的规则。工单系统可作为任务来源，个人操作无需先建工单 |
| 两个智能体抢同一步，或旧审批迟到 | Paperclip 有[原子认领](https://github.com/paperclipai/paperclip/blob/11236f82575473f334401d12f379bc9d37ac0d26/docs/api/issues.md#L249-L263)和[带阶段与尝试编号的审批](https://github.com/paperclipai/paperclip/blob/11236f82575473f334401d12f379bc9d37ac0d26/docs/api/issues.md#L184-L189) | 借用认领和审批校验规则。在用户审批后又换过构建时，旧批准不得放行 |
| 哪台机器适合 | [Ray](https://docs.ray.io/en/latest/core/scheduling/index.html)区分能力满足和当前可用。[Bacalhau](https://bacalhau.org/docs/overview/architecture/)会考虑数据位置与资源，另有调度节点和 NATS，支持[标签约束](https://bacalhau.org/docs/guides/labels-and-constraints/) | 个人设备先做少量明确规则。已有集群可由插件提交作业，手机无需加入集群 |
| 有没有 iroh 上的现成平台 | [Aspen](https://github.com/brittonr/aspen/blob/d7b0d8d4e6f7d652ba0c85e1465dad223fa834f4/README.md#L109-L111)组合了 iroh、Redb 和 Wasmtime，有[作业输入、产出和回执的实验](https://github.com/brittonr/aspen/blob/d7b0d8d4e6f7d652ba0c85e1465dad223fa834f4/docs/runtime-reference.md#L579-L602)。[项目声明](https://github.com/brittonr/aspen/blob/d7b0d8d4e6f7d652ba0c85e1465dad223fa834f4/README.md#L13)仍在开发预览阶段 | 参考按内容引用成果的做法，暂不把整个平台作为 Khor 的运行基础 |

### 最值得先验证的嵌入式候选是 Duroxide

[Microsoft Duroxide v0.3.0](https://github.com/microsoft/duroxide/blob/6be9da8270d62270640ff76d0fb803dc006e1812/README.md#L20-L54) 可嵌入 Rust/Tokio 进程，用本地 SQLite 文件保存历史。可以让负责设备上的 Khor 节点运行一个工作流，复用持久计时、并行等待和[重启后的历史重放](https://github.com/microsoft/duroxide/blob/6be9da8270d62270640ff76d0fb803dc006e1812/README.md#L285-L302)。远端执行用 Khor 已有的设备连接，首个实验只需把提交和查询封装成短操作。

有三个直接影响用户体验的限制。

- **审批可能早到。** 普通信号在订阅建立之前会丢失。先确认工作流已经启动，再将审批写入[可缓冲的事件队列](https://github.com/microsoft/duroxide/blob/6be9da8270d62270640ff76d0fb803dc006e1812/docs/external-events.md#L5-L60)，按决策 ID 去重。用户需要知道批准是否已被接受。
- **运行标签无法代替选机器。** 如果没有匹配标签的 Worker，[工作可以无限等待](https://github.com/microsoft/duroxide/blob/6be9da8270d62270640ff76d0fb803dc006e1812/docs/ORCHESTRATION-GUIDE.md#L866-L930)。Khor 仍需明确显示缺少哪种能力，何时重查，是否允许换机。
- **历史重放无法证明外部操作只发生一次。** [上游恢复说明](https://github.com/microsoft/duroxide/blob/6be9da8270d62270640ff76d0fb803dc006e1812/docs/ORCHESTRATION-GUIDE.md#L300-L305)明确指出重试可能重复产生外部效果。模型输出、设备选择和批准随版本记录，恢复时先查原回执，不能重新调用模型生成另一份计划再自动发布。

### 实测发现的依赖限制

桌面已决定内嵌 Zed。核对的依赖链是 Zed 1.33.0 的 [editor](https://github.com/zed-industries/zed/blob/3b41dc26161f439597e42a189131869c46775d8c/crates/editor/Cargo.toml#L47) → [db](https://github.com/zed-industries/zed/blob/3b41dc26161f439597e42a189131869c46775d8c/crates/db/Cargo.toml#L26) → [sqlez](https://github.com/zed-industries/zed/blob/3b41dc26161f439597e42a189131869c46775d8c/crates/sqlez/Cargo.toml#L19) → [libsqlite3-sys 0.30.1](https://github.com/zed-industries/zed/blob/3b41dc26161f439597e42a189131869c46775d8c/Cargo.toml#L653)。[Duroxide 的 SQLite 特性](https://github.com/microsoft/duroxide/blob/6be9da8270d62270640ff76d0fb803dc006e1812/Cargo.toml#L15-L44)要求 0.39.1。原版 [Khor 节点](https://github.com/colehank/khor/blob/609cf5c1c67d31243ef29f1996e8580a05d3581c/crates/node/Cargo.toml#L29-L30)还通过 rusqlite 0.43 引入 0.40.0 用来构建 ACP 历史索引，[A2A 核心](https://github.com/colehank/khor/blob/609cf5c1c67d31243ef29f1996e8580a05d3581c/crates/a2a/Cargo.toml)本身无需这个索引。

用 Cargo 1.95.0 执行 `cargo generate-lockfile`。按 [Cargo 的 links 约束](https://doc.rust-lang.org/cargo/reference/resolver.html#links)，同一依赖图不能同时解析多个链接到 `sqlite3` 的包版本。[同一 workspace 的成员共享锁文件](https://doc.rust-lang.org/cargo/reference/workspaces.html)。

| 最小依赖组合 | 实际解析结果 |
| --- | --- |
| Duroxide v0.3.0 开启 SQLite，单独 | 通过，SQLx 0.9.1，libsqlite3-sys 0.39.1 |
| 上一组合加入 Zed 的 SQLite 依赖，或单独加入旧节点的 rusqlite | 两组均因 `links = "sqlite3"` 冲突失败 |
| 同一 workspace，节点和 UI 分成两个二进制包，分别引用 Duroxide 和 Zed 的 SQLite 依赖 | 仍失败 |
| 相同的两个包各有自己的 workspace 和锁文件 | 两边各自通过 |
| Duroxide v0.3.0 关闭 SQLite，加 Zed 的 SQLite 依赖 | 通过，但需要另找持久存储 |
| 注册表 Duroxide 0.2.1 开启 SQLite，加 Zed 的 SQLite 依赖 | 通过，解析到 0.30.1。仅作对照，见[上游升级说明](https://github.com/microsoft/duroxide/blob/6be9da8270d62270640ff76d0fb803dc006e1812/CHANGELOG.md#L10-L36) |

**建议先在能独立运行的节点上做小实验。** 如果节点与桌面本来就独立分发，可以分别解析依赖，复用已有通信边界。若最终要求同一进程，先重新核对双方支持的版本和存储方案。暂不为这项候选引入自维护的数据库适配器、Zed 分叉或版本回退。

复现范围仅为清单解析。使用 [v0.3.0 对应的包清单](https://github.com/microsoft/duroxide/blob/6be9da8270d62270640ff76d0fb803dc006e1812/Cargo.toml)作为本地路径依赖，移除其仓库工作区配置，以空库作为解析目标，分别组合上表中的依赖。Zed 侧直接写入 `libsqlite3-sys = { version = "0.30.1", features = ["bundled"] }`。本次所用注册表索引只能解析到 Duroxide 0.2.1，因此 0.3.0 的结论针对 Git 标签。没有编译完整 Zed、运行工作流或做故障测试。

## 需要共享服务时有哪些选择

若用户已有常开的基础设施，或团队愿意为跨设备接管运维共享服务，再比较下面三种方案。共享存储单独不能保证安全接管，仍需要明确的任务归属和外部操作去重。

### Temporal

[官方 Rust SDK 于 2026-09-04 正式可用](https://temporal.io/changelog/rust-sdk-generally-available)，本次核对了 [1.4.0](https://github.com/temporalio/sdk-rust/releases/tag/v1.4.0)。Khor 可在进程内运行 Worker，工作流历史和调度仍由 [Temporal Cloud](https://docs.temporal.io/evaluate/cloud) 或自建服务承载。[官方小型部署](https://docs.temporal.io/self-hosted-guide/small-deployment)使用独立 Server 和 PostgreSQL，SQLite 仅供开发测试。

手机提交任务后可以退出。另一台设备上的用户或智能体可向同一工作流[发送 Signal 或 Update](https://docs.temporal.io/encyclopedia/workflow-message-passing)。前者在 Worker 离线时也可送达服务端，后者可等 Worker 校验审批并返回结果。Worker 恢复时[重放事件历史](https://docs.temporal.io/workflow-execution)。若上传已成功却没能上报完成，[Activity 仍可能重试](https://docs.temporal.io/activity-definition#idempotency)，应由接收操作的一方按操作 ID 去重。

### Restate

[官方 Rust SDK 0.14.0](https://github.com/restatedev/sdk-rust/releases/tag/v0.14.0) 于 2026-12-16 发布。应用嵌入 SDK，另需[独立的 Restate Server](https://docs.restate.dev/foundations/key-concepts)。单节点可用一个自带存储的可执行文件，崩溃后从磁盘恢复并重放日志。若仅在手机运行 Server，手机离线时其他设备无法推进该 Task。

可用 Task ID 标识工作流，让 [Rust 共享处理器](https://docs.rs/restate-sdk/latest/restate_sdk/#workflows)接收审批，将决策写入主流程等待的 Promise。若外部请求已送达，连接中断后[重试可能与原调用重叠](https://docs.restate.dev/develop/ts/durable-steps)，两次请求需携带相同的幂等键。

### DBOS

[DBOS Transact for Rust 0.7.0](https://github.com/dbos-inc/dbos-transact-rust/releases/tag/v0.7.0) 于 2026-12-17 发布，官方预计这是 1.0 前最后一版。[编排逻辑可直接嵌入 Rust 进程](https://docs.rs/dbos/latest/dbos/)，无需独立调度服务，但检查点保存在 PostgreSQL。各设备各用本地数据库，无法据此接管同一 Task。

另一台设备可通过应用按工作流 ID [发送审批消息，等待方用 `recv` 接收](https://docs.dbos.dev/rust/tutorials/workflow-communication)。执行器重启后从检查点继续。若确认原执行器不会重启，还可用 [`recover_workflows`](https://github.com/dbos-inc/dbos-transact-rust/releases/tag/v0.7.0) 将未完成任务重新入队。若外部写入成功后、检查点提交前崩溃，[该步骤会再次执行](https://docs.dbos.dev/rust/tutorials/step-tutorial)。下游不支持去重时，建议将结果标为待核实，先查回执或请用户确认，再决定是否重发。

## 下一项验证应当能淘汰方案

**先让两台机器完成一次可中断、可核实的小任务。** MacLab 负责任务，Turing 为固定版本的输入生成一份测试报告。首轮以带操作 ID 的无害记录模拟上传，不触发真实发布。任务最终必须能从另一客户端找到，并给出报告与确认记录。以下是计划中的验证，尚未执行。

| 注入的情况 | 通过标准 |
| --- | --- |
| 负责设备已接单，手机在确认到达前退出 | 再次提交原请求只有一个任务。手机不在线时，Turing 可以完成 |
| 执行机已写入结果，回执到达前杀掉负责进程 | 重启后找回原操作和报告。独立计数确认只写过一次，不能仅凭界面去重判通过 |
| 外部系统既无法去重也无法查询，执行结果未知 | 显示待核实并允许接管，重启、切网、重复点击都不会触发隐式重发 |
| 没有能执行的设备，或正在等待的设备被撤权 | 说明被阻塞的具体原因。旧权限无法启动工作，换机必须满足相同约束 |
| 同一审批提前到、重复到，或旧版成果的审批迟到 | 合法审批只应用一次，过期批准不能给新版本放行 |
| 用户取消时执行机离线，稍后带回完成回执 | 如实区分取消请求、确认停止和已经发生的操作。旧结果不覆盖更新计划 |
| 不同版本的负责进程接续未完成任务 | 能用旧历史恢复，或明确阻止不兼容的升级并保留原数据。不能静默重做 |

若这些用例需要 Khor 再维护一套工作流日志、重试队列和重放机制，就停止引入该候选。若要求负责设备永久离线后仍自动继续，下一轮优先比较共享持久服务和接管成本。两种情形都保留同一套任务、授权和回执语义。

# Khor 的五个领域与 Host

[运行示例](../../README.md) · [设备与会话设计](rebuild.md) · [任务调研](../research/task-orchestration.md)

## 从一项任务看代码

在 [CLI](../../apps/cli/src/main.rs) 运行 `demo 'Khor 中文'`。目标是统计一段文本，成果是行数、Unicode 标量数与 UTF-8 字节数。输入在本进程内处理，不读写用户文件。这个例子让任务从发起走到交付，无需启动图形界面或连接真实设备。

1. Host 创建演示节点，把 [TextStats](../../plugins/text-stats/src/lib.rs) 注册为资源 `document` 的 `text.stats` 能力。此时只登记如何创建插件。
2. 节点给演示用户一份 60 秒的授权，只覆盖这一台节点、这一项资源、这一个操作。客户端发现资源时只得到自己当前可用的条目。
3. Workbench 按能力从快照中选择目标。没有候选时返回 `NoCandidate`。有多个候选时返回 `ChooseTarget`，调用方可传入明确的目标。
4. Host 按目标节点交付请求。目标离线时返回 `Unavailable`。执行侧重新核验当前授权，过期或撤销返回 `AccessDenied`。只有通过检查才会首次加载插件。
5. Workbench 返回 `Artifact`，其中保留原始目标、执行来源和统计结果。已选资源消失时，不将输入发往其他设备。

## 模块和依赖方向

| 模块 | 控制的状态与操作 | 允许直接依赖的核心模块 |
| --- | --- | --- |
| [Theme](../../crates/theme/src/lib.rs) | 跨平台语义主题、材质和密度令牌，不依赖渲染器 | 无 |
| [Runtime](../../crates/runtime/src/lib.rs) | 注册、首次调用时初始化、复用和释放插件实例 | 无 |
| [Trust](../../crates/trust/src/lib.rs) | 操作范围、授权有效期、撤销 | 无 |
| [Network](../../crates/network/src/lib.rs) | 进程内端点，以及可选的 iroh 身份、私有直连与内存地址提示 | 默认无。Windows 的 `p2p` 仅复用 Protocol 的[私有文件接口](../decisions/0018-windows-task-client.md) |
| [Resource Graph](../../crates/resource-graph/src/lib.rs) | 调用方可见的资源与能力快照 | Trust |
| [Workbench](../../crates/workbench/src/lib.rs) | Task、候选选择、执行接口、Artifact | Resource Graph |
| [Task Store](../../crates/task-store/src/lib.rs) | 可选单写者事务存储、原请求索引、Run与成果版本 | Workbench |
| [Host](../../crates/host/src/lib.rs) | 将五个领域装配到一起，在执行节点检查权限 | 五个领域、可选 Protocol、Task Store |

[移动传输入口](../decisions/0017-mobile-transport.md) 以 Headless 角色装配受权的远程会话与文件客户端。终端渲染层保留 Core 依赖边界。

**运行时的调用顺序和源码依赖方向可以不同。** Workbench 声明 `Executor`，Host 中的 `Client` 实现该接口。网络模块无需理解任务，Workbench 无需直接依赖网络或界面。应用入口决定启用哪些插件，Host 不引用具体官方插件。

架构检查同时覆盖声明的本地依赖和全特性解析图，具体边界与验证入口见[架构验收](principles.md)。

## 如何扩展

- 新增可信文本操作时，参考 `plugins/text-stats` 和[插件接口](plugin-api.md)。插件只依赖 Runtime，在应用入口注册。`PluginManifest` 提供稳定标识、实现版本、接口版本和能力清单；版本不兼容时在首次初始化前拒绝。当前的 `TextPlugin` 仍是受信任的进程内接口，不承诺社区 SDK 兼容性，第三方扩展优先沿用 Zed、ACP 或 MCP 的边界。
- 桌面、移动、Web 和常驻节点分别规划在 `apps/desktop`、`apps/mobile`、`apps/web`、`apps/node`。各端按需组装，业务逻辑留在领域模块。当前已有 CLI、Node 与独立 Session Host；其他入口等有实际功能时再加入工作区。桌面和移动端共享 `khor-theme` 的语义令牌，原生渲染器只负责转换，不在各端复制主题值。
- [私有设备连接](device-network.md)通过显式 `p2p` feature 接入 iroh，Host 将完成握手的设备身份绑定到 Trust 配对判定。`Host::client` 仍只供本地示例标签，远端不会调用它。后续恢复能力按[网络继承审计](network-inheritance.md)推进。
- [远端终端](remote-terminal.md)通过显式会话授权接回已有P1 PTY。Host可选依赖Protocol，只映射有界读写与回执，不把传输依赖引入Protocol或Session Host。边界见[决策0004](../decisions/0004-remote-terminal.md)。
- Workbench声明持久Task/Run/Artifact领域模型，Task Store提供有界事务存储，Host从认证身份与当前授权组装执行。默认CLI样例仍为一次性内存任务；可选 [P5.1入口](durable-tasks.md)保存输入版本、原操作号和成果，未知时仅查原回执，不宣称任意外部写操作恰好一次。

## 如何防止依赖倒置失效

[架构测试](../../tools/architecture/tests/dependencies.rs)使用 `cargo_metadata` 读取每个成员清单中声明的依赖。检查包含未启用的可选依赖、改名依赖、平台限定依赖、构建依赖与开发依赖。按规范化路径识别成员，工作区外的本地路径默认拒绝。

新增 crate 时把它加入 `RULES`，列出允许直接依赖的成员。被依赖方排在调用方前面。新成员缺少规则、规则已失效、依赖未知成员或出现反向引用都会失败。插件和应用同样受检。

新增成员还要在[传递依赖检查](../../tools/architecture/tests/footprint.rs)中指定角色。检查按真实包名遍历全特性解析图，报告通过其他库引入的受限依赖。`cargo-deny` 负责来源、许可证和公告等规则。动态加载、跨进程调用、真实设备身份和第三方插件隔离需要独立的运行时验证。将来若为原生库冲突拆出独立工作区，须先明确跨工作区通信方式及检查范围。

[集成测试](../../apps/cli/tests/task.rs)覆盖撤权、越权、节点离线、候选冲突和重复绑定。[质量检查](../../.github/workflows/rebuild-quality.yml)只针对推送到 `rebuild` 和以它为目标的拉取请求，使用 Linux，未配置签名、部署或发布。

## 本机进程入口

[Protocol](../../crates/protocol/src/lib.rs) 定义版本、身份凭证、Session／代次、输出游标和输入回执，并提供有界本机帧与原子记录。角色是 Core。

[Node](../../apps/node/src/main.rs) 是 Headless 入口，以数据目录内核锁互斥，维护会话索引和创建回执，通过私有端点接回已有宿主。节点退出保留会话。当前不组装 P2P 领域，也不自动接管旧安装版目录。

[Session Host](../../apps/session-host/src/main.rs) 只依赖 Protocol，复用 portable-pty 持有真实 PTY 和工作进程。输出、输入事务、控制通道分别有界。历史读取不启动宿主；子进程结束后保存最终窗口、回收宿主与镜像引用。[验证方法](runtime-validation.md)。

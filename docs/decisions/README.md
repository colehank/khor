# 选型记录

2026-12-19 · [架构总图](../architecture/rebuild.md) · [技术尽调](../research/README.md)

## 架构决策记录

- [0001 · 以可执行检查约束领域与运行成本](0001-architecture-checks.md)（已采纳）
- [0002 · 本机节点与持久终端](0002-local-runtime.md)
- [0003 · 私有设备身份与直连](0003-private-device-network.md)
- [0004 · 可信设备接回已有终端](0004-remote-terminal.md)
- [0007 · Runtime 分类接纳与有界等待](0007-runtime-admission.md)
- [0012 · 控制视图按授权续期](0012-controller-lease.md)

改变领域依赖、进程归属、资源预算或合并条件时，新增一份编号记录，链接替代的旧决定。写清背景、考虑过的选项、取舍、可运行的验收和撤销条件。日常实现沿用现有决策即可。

## 已确定的方向

| 议题 | 决定 | 依据 |
| --- | --- | --- |
| 重建起点 | 保留 Git 历史，从文档开始逐项引入实现。优先复用成熟项目，旧模块按需求评估 | [首轮筛选](../research/initial-review.md) |
| 工程架构 | Rust 优先，单个 Cargo Workspace。Runtime、Trust、Network、Resource Graph、Workbench 五个领域由 Host 组装，架构规则由工作区测试执行 | [工作区](../architecture/workspace.md) |
| 任务与会话 | Task 记录目标，Session 提供交互，Artifact 承载成果。允许无界面任务和独立会话。首个样例支持一次性内存任务，持久执行引擎待选 | [编排与恢复](../research/task-orchestration.md) |
| 桌面编辑器 | 直接内嵌 Zed 编辑器，打开文件即可编辑。移动端单独验证 | [Zed 接入边界](../research/zed-editor.md) |
| 社区扩展 | 独立作者能给 Khor 的设备、会话与工作区新增能力，无须向 Zed 市场投稿。编辑器扩展可复用 Zed 生态 | [插件架构](../research/plugins.md) |
| 会话 | 同一个会话可按宿主能力呈现 Native-GUI、GUI like TUI 或 TUI。历史记录与可写进程分别判断 | [三种视图](../research/session-views.md) |
| 设备与分享 | 保留个人设备网，支持单条会话或单台机器的临时授权。访客不自动加入个人网 | [分享边界](../research/sharing.md) |
| 连接与借网 | 按可用性与实测质量选择直连、中继或同伴转发。访问端、执行端和网络出口各自独立 | [网络调查](../research/network.md) |

## 待验证的方案

- **客户端**　核对 Zed 的分发条件和依赖范围。验证 GPUI、移动端 libghostty、内置浏览器与借网的组合。内存收益仍需实测。[客户端](../research/clients.md) · [移动终端](../research/mobile-terminal.md) · [浏览器](../research/zed.md)
- **扩展**　借鉴 Cordis 的依赖与清理机制。第三方代码隔离、运行时、扩展分发和市场接入仍待验证。[Cordis](../research/cordis-internals.md) · [Zed 扩展](../research/zed-extensions.md)
- **会话与智能体**　核对上游适配器能否完成发现、只读预览、发送确认、审批与恢复。区分执行机接单、明确拒绝和结果未知。[会话验证](../research/sessions.md) · [Sailry 调查](../research/sailry.md)

- [0005 · 指定主体的临时分享](0005-temporary-sharing.md)

- [0006 · 显式自建Relay与实际路径证据](0006-explicit-relay.md)

- [0008 · 有界业务流进度与同端点恢复](0008-business-recovery.md)
- [0009 · One GPUI source for the native desktop](0009-native-desktop.md)
- [0010 · 固定执行设备与显式借网出口](0010-execution-and-exit-selection.md)（P3.2）

- [0011 · 持久任务、执行记录与输入版本](0011-durable-task-records.md)（P5.1）
- [0013 · 会话视图与服务端输入意图](0013-session-views.md)
- [0014 · 委派、版本审批与原操作核实](0014-delegation-and-approval.md)（P5.2实现中）

- [0015 · 按需浏览器与受权出口](0015-browser-egress.md)（P4.4实现中）
- [0016 · libghostty-vt 作为终端状态机](0016-terminal-engine.md)（P4.5选型）
- [0017 · 移动端的受权远程视图](0017-mobile-transport.md)（P4.5）
- [0018 · Windows 接续远端 Task 的 Shell](0018-windows-task-client.md)（QA.2 客户端）

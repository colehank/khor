# Khor · 一个 Session 的三个面

2026-12-18 · 产品讨论备忘，独立于运行时迁移计划。尚未实施。

用户提出，同一个 Session 应有稳定身份，按能力提供三种使用方式。

| 呈现方式 | 执行与交互 |
|---|---|
| Native-GUI | 智能体通过结构化协议提供消息、工具调用、输入和审批 |
| GUI like TUI | 保留现有 CLI 进程，从智能体对话记录和活动状态绘制 GUI，经原 CLI 交互 |
| TUI | 直接接入同一终端，呈现原始 PTY 输出，保留完整键盘操作 |

执行方式和视图偏好分开保存。GUI like TUI 与 TUI 切换应复用同一宿主和运行代次。跨 Native 与 CLI 若需重启，提前告知影响，核对执行设备、智能体原生对话 ID 和续接能力。无法安全续接时保留原会话。发现历史记录不能推断可接管活进程。

**建议，待确认。** 新建支持结构化协议的会话优先 Native-GUI。已有运行中 CLI 优先保留进程，能解析时可打开 GUI like TUI，随时回 TUI。普通 Shell 默认 TUI。

**参考。** Ghostex v13.7.0 首次安装默认 Chat，按智能体能力初始化 Native 偏好，保留显式设置。见[默认值](https://github.com/maddada/Ghostex/blob/v13.7.0/packages/settings-catalog/src/lib.rs#L385-L450)与[模式切换](https://github.com/maddada/Ghostex/blob/v13.7.0/server/src/acp/host_mode_switching.rs)。

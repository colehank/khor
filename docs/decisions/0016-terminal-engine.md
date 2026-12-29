# 0016 · libghostty-vt 作为终端状态机

## 决定

Khor 的新终端视图统一以 **libghostty-vt** 作为终端状态机和解析核心。桌面、iOS、Android 只各自提供平台渲染、输入法、选区和生命周期适配。Khor 继续拥有会话授权、只读边界、设备回包、尺寸上报和恢复逻辑。

现有桌面 `alacritty_terminal` 适配器在迁移完成前保留为兼容实现。它不能成为新功能的扩展点，也不能与第二套终端状态机并行维护行为差异。迁移完成后删除直接依赖和旧适配器。

## 背景

当前桌面网格封装了 Zed 的 Alacritty fork。它已经覆盖光标、替代屏、宽字符和 ANSI 颜色，但 Khor 需要把同一会话带到移动端，并减少自维护的解析和回放行为。libghostty-vt 提供独立于完整 Ghostty 应用的 VT 核心，平台视图可以共用相同的状态语义，同时保留 Khor 的远程传输和授权模型。

## 边界

- libghostty-vt 只接收字节、尺寸和明确的输入事件，不持有 Khor 的 Node 身份、Grant、Relay 或会话进程。
- 终端发出的设备查询回包必须经过 Khor 的 authority epoch 和只读策略。历史回放不能产生远端副作用。
- 输入、粘贴、剪贴板、链接和鼠标事件由平台适配器转成受权的 Khor 操作。引擎的默认写出口不能绕过 Host。
- 一个 Session 只有一个共享终端状态实例。多个视图订阅同一实例，各自保存滚动、选区和视图偏好。
- snapshot 只用于同版本的短期恢复，不能替代远端 PTY 输出和输入回执。

## 迁移顺序

1. 定义 `TerminalEngine` 的最小 Rust 接口，覆盖 feed、replay feed、resize、snapshot、scroll 和 device reply。
2. 为现有 Alacritty 实现接入该接口，保持当前桌面行为和回归夹具不变。
3. 接入锁定版本的 libghostty-vt 实现，复用同一组网格、回放、权限和恢复测试。
4. 先在桌面 QA 视图双跑并比较快照，再接入 iOS 和 Android 的平台渲染层。
5. 通过真机输入法、尺寸回包、替代屏、宽字符、异常回放和换网恢复验收后，删除 Alacritty 适配器。

## 当前实现状态

`TerminalEngine` 已经在桌面端接管渲染层的终端契约。共享的 `ghostty-vt` 适配器位于
`crates/terminal/src/ghostty_vt.rs`，桌面通过 `ghostty-vt` feature，移动端通过
`khor-mobile` 的 `libghostty-vt` feature 选择它，默认发行配置仍使用 Alacritty 兼容实现。
适配器已覆盖 VT 输入、Unicode、宽字符、替代屏、滚动、尺寸调整、光标模式和 CPR 设备回包，并
复用 Khor 的 authority epoch 规则。移动端原生视图、双后端快照对照、输入法和真机验收仍然是后续
迁移门槛。Rust feature 测试只证明共享引擎契约，不代表 iOS 或 Android 已接入。

## 本轮评估与默认选择

VISION 已将 libghostty 列为优先方向，本决定已经选定共享 libghostty-vt，
Alacritty 只保留迁移兼容作用。桌面暂时默认兼容实现，是为了遵守先数据对照、再原生平台验收的迁移顺序。
此前双后端实测暴露了跨控制代次 CPR、同块查询时点和历史视图差异；本轮已用同一组真实解析输入
修复并通过无窗口对照，但这些数据测试不代替原生渲染和输入接缝的验收。
切换默认还需完成桌面与移动真机的中文 IME、直接 PTY 输入、粘贴、TUI/替代屏、尺寸与历史光标、
控制交接和会话恢复，并记录渲染/内存预算及各平台的 Zig 构建与分发条件。
通过后将桌面默认 feature 切到 `ghostty-vt`，兼容实现作为显式回退保留到迁移验收完成；
不会另立长期的第二套行为标准。

共享 `TerminalEngine::scroll` 以正数访问较早历史，负数返回实时输出。移动入口将既有负数向历史
的手势值转换到此契约，不改变 Swift、Kotlin 或 C ABI 的参数意义。设备查询由上游解析器在实际
查询位置产生，未完成控制串只在同一 authority epoch 内允许回包。历史光标与 `display_offset`
使用上游 viewport/scrollbar 数据。

桌面默认 `cargo build -p khor-desktop` 仍选择 Alacritty，不因开发依赖启用 Ghostty。Unix 默认
桌面测试额外比较两种后端，需要明确安装已锁定的 Zig；现有 Linux quality 已具备此步骤。
Windows 的默认桌面构建和测试不引入这项开发 feature，显式 `--features ghostty-vt` 时才比较并要求 Zig。
`cargo test --workspace` 原本即包含默认启用 libghostty-vt 的 mobile-ffi，因此其 Zig 要求不是本轮新增。
现有 Windows storage/Task CI 仅选择对应后端包，不选择桌面或 mobile-ffi，保持不要求 Zig。

## 验收

- 同一组输入字节在两种实现中产生相同的可见网格、光标模式、替代屏状态和设备回包。
- replay feed 不发送设备回包，authority 变化时未完成的控制序列不会跨权限边界产生写入。
- 观察视图始终只读，失去控制权时保留网格但拒绝输入和尺寸副作用。
- iOS 与 Android 真机覆盖中文 IME、粘贴确认、旋转尺寸、后台恢复和连续输出。
- 迁移前后现有 PTY 恢复夹具、业务回执夹具和内存预算均通过。没有完成这些验收时，不移除 Alacritty 兼容实现。

## 撤销条件

如果 libghostty-vt 在目标平台无法提供稳定的输入回包、快照格式或许可条件，保留接口抽象并回退到经过审查的现有实现。回退不能恢复第二套业务协议或把终端状态重新绑定到客户端版本。

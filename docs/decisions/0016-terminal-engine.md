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
`crates/terminal/src/ghostty_vt.rs`，macOS 普通桌面通过目标依赖默认启用它，显式 `ghostty-vt` 选择相同工厂。移动端通过
`khor-mobile` 的 `libghostty-vt` feature 选择它，现有 iOS/Android native 构建链路保持不变。
非 macOS 默认仍为兼容实现，原生桌面 GUI 入口目前只在 macOS 提供。
适配器已覆盖 VT 输入、Unicode、宽字符、替代屏、滚动、尺寸调整、光标模式和 CPR 设备回包，并
复用 Khor 的 authority epoch 规则。双后端对照、输入法和各平台真机验收仍是迁移证据门槛。现有 native 接线不等于
所有平台体验验收完成，Rust feature 测试也不代替这些证据。

## 本轮评估与默认选择

VISION 已将 libghostty 列为优先方向，本决定已经选定共享 libghostty-vt，
Alacritty 只保留迁移兼容作用。本候选将 macOS 普通桌面默认对齐已选定的 Ghostty，
保留显式兼容回退与 Unix 双后端对照，不据此宣布完整迁移验收完成。
此前双后端实测暴露了跨控制代次 CPR、同块查询时点和历史视图差异；本轮已用同一组真实解析输入
修复并通过无窗口对照，但这些数据测试不代替原生渲染和输入接缝的验收。
切换默认还需完成桌面与移动真机的中文 IME、直接 PTY 输入、粘贴、TUI/替代屏、尺寸与历史光标、
控制交接和会话恢复，并记录渲染/内存预算及各平台的原生资源构建与分发条件。
macOS 默认不依赖全局 default feature，避免改变 Windows/Linux 现有默认与构建要求。
兼容实现保留到迁移验收完成，不另立长期的第二套行为标准。

共享 `TerminalEngine::scroll` 以正数访问较早历史，负数返回实时输出。移动入口将既有负数向历史
的手势值转换到此契约，不改变 Swift、Kotlin 或 C ABI 的参数意义。设备查询由上游解析器在实际
查询位置产生，未完成控制串只在同一 authority epoch 内允许回包。历史光标与 `display_offset`
使用上游 viewport/scrollbar 数据。

macOS 默认 `cargo build -p khor-desktop` 选择 Ghostty。`--features alacritty-compat` 显式
选择兼容工厂；若同时启用 `ghostty-vt`，后者优先，因此 `--all-features` 仍选择 Ghostty。
QA 的 terminal_engine 标量与工厂来自同一选择模块，不再凭 feature 名另作推断。
普通 macOS 构建不启用 Alacritty 依赖或编译旧适配器，测试及显式兼容构建才包含它。
macOS 目标依赖始终启用 Ghostty，但锁定 sys 的 Apple 默认分支读取同版本 XCFramework
zip 并验证 SHA-256，不需要 Zig。显式兼容也保持该目标依赖，仍需这份锁定资源。
`GHOSTTY_RELEASE_DIR` 可指向已有离线归档目录，不改变文件名或校验；不能将 Cargo 的
`--offline` 误当作 sys 构建脚本已具备资源。明确要求源码构建时才走另一条 Zig 路径。
Windows/Linux 普通默认不变。Unix 双后端测试在 Linux 等源码构建目标需要锁定 Zig，
Apple 默认预编译分支不需要；现有 Linux quality 已准备 Zig。
Windows 默认桌面构建和测试不引入该开发 feature，显式 Ghostty 时由 sys 的目标和
显式选项决定预编译库或源码路径，不将所有 Windows 目标一概写成需要 Zig。
`cargo test --workspace` 原本包含默认启用 Ghostty 的 mobile-ffi，资源条件仍按目标区分。
现有 Windows storage/Task CI 仅选择对应后端包，不选择桌面或 mobile-ffi，保持不要求 Zig。

## 验收

- 同一组输入字节在两种实现中产生相同的可见网格、光标模式、替代屏状态和设备回包。
- replay feed 不发送设备回包，authority 变化时未完成的控制序列不会跨权限边界产生写入。
- 观察视图始终只读，失去控制权时保留网格但拒绝输入和尺寸副作用。
- iOS 与 Android 真机覆盖中文 IME、粘贴确认、旋转尺寸、后台恢复和连续输出。
- 迁移前后现有 PTY 恢复夹具、业务回执夹具和内存预算均通过。没有完成这些验收时，不移除 Alacritty 兼容实现。

## 撤销条件

如果 libghostty-vt 在目标平台无法提供稳定的输入回包、快照格式或许可条件，保留接口抽象并回退到经过审查的现有实现。回退不能恢复第二套业务协议或把终端状态重新绑定到客户端版本。


## macOS 默认候选的独立验证

候选基线 `2ea27879f8fd8448bad3240ecf4c30cb370538d5`。改动限桌面目标依赖、工厂选择、
兼容代码分离与 QA 名称，不改变终端字节、权限、回执、文本 vte 投影、移动端或 CI。
兼容适配器主体与原测试原样保留，其余验收和架构门不放宽。源码机只运行九项纯文本
manifest/cfg 控制，不运行 Cargo、编译或原生程序。以下由构建机执行并留存原始输出。

macOS 先确认目标依赖解析，再构建普通、显式 Ghostty 与显式兼容候选。使用各自独立
的 target 目录或先冻结产物，避免同名可执行文件覆盖对照。构建前准备锁定 sys
`0.9.0+ghostty-vt.1.0.1` 所需的 Apple release 资源，不在验收运行内下载或重编资源。
默认文件为 `ghostty-vt-1.0.1.xcframework.zip`，SHA-256 为
`c0f9631277f726154c8f521954d17cdc41aac4626fc0df8cf925a19ee58e829b`。
可把该文件放入显式 `GHOSTTY_RELEASE_DIR` 供默认 sys 离线读取，校验仍由原版 sys 执行。
没有提供本地目录时 sys 使用锁定发布来源。GHOSTTY_SOURCE_DIR、强制源码、静态库目录
或自定义预编译 URL 属于不同的显式构建路径，不能拿它们推断默认 Apple 分支。
无需为本次候选安装 hosted Zig、修改工作流 YAML 或新建 macOS 库构建桥。

```sh
cargo tree --locked -p khor-desktop --target "$MAC_TARGET" -e normal
cargo tree --locked -p khor-desktop --target "$MAC_TARGET" -e normal --features ghostty-vt
cargo build --locked --release -p khor-desktop
cargo build --locked --release -p khor-desktop --features ghostty-vt
cargo build --locked --release -p khor-desktop --features alacritty-compat
cargo test --locked -p khor-desktop --lib terminal_grid
cargo test --locked -p khor-desktop --features ghostty-vt --lib terminal_grid
cargo test --locked -p khor-desktop --features alacritty-compat --lib terminal_grid
cargo test --locked -p khor-desktop --all-features --lib terminal_grid
```

前两棵 normal 依赖树均不得含 alacritty_terminal，测试依赖树有意保留双后端。
普通和显式 Ghostty 产物都不得编译 terminal_grid/alacritty.rs；构建机可保留 verbose
构建与 feature 树确认，不以链接器可能删除代码来代替依赖隔离。all-features 明确
启用兼容依赖并用于对照，但实际工厂仍为 Ghostty，不作为精简普通产物的构建方式。
已有 qa 窗口报告需分别核对默认为 libghostty-vt、显式 Ghostty 为 libghostty-vt、仅
显式兼容为 alacritty。沿用既有正常输入、真实 PTY、TUI、尺寸与回放验收，不另加协议。

Windows 与 Linux 在原工具链条件下分别留存默认 normal 树和普通桌面构建，默认树
不应引入 Ghostty/Zig。Linux 的双后端测试仍按既有要求准备 Zig，Apple 默认预编译路径
不新增 Zig，Windows 默认测试条件不变。
本节不声称源码控制已经证明 Cargo 解析、链接、体积改善或原生体验通过。

```sh
python3 -BS tests/desktop/test_engine_selection.py
```


### 构建机已有回归与结论边界

z9 对 `fcce018e6` 的默认、显式 Ghostty、显式兼容、all-features 四组终端契约各为
13/13，normal 依赖树及格式检查通过。这不等于普通产品的 IME、TUI、会话恢复或
资源预算已经验收。上述原生体验仍按既有清单独立检查。

共享 `tests/ci/macos-desktop.sh` 已有默认完整测试及 all-features 完整测试，本次仅
追加显式兼容的 selection_tests 库测试，复用暖依赖和同一锁定预编译资源，不重复
整套重型构建，不覆盖随后检查的普通桌面二进制。公开/私有路由调用的仍是原脚本，
不修改触发器、权限、runner、私库或冻结 job 清单。

本次轻量复核为选型纯控 9/9、既有路由纯控 8/8，冻结 job 核对保持通过。

## Kitty Graphics 与 Codex TUI 图片

桌面选中 Ghostty 时，新建本地 Shell 通过 Start 携带锁定版本的 terminfo 缓存目录。
Host 确认绝对路径下同时有两种 ncurses 目录布局，再设置 `TERM=xterm-ghostty`、
`TERMINFO` 和 `COLORTERM=truecolor`，并移除外层终端身份。原生 ACP、旧记录、
资源缺失和显式兼容引擎沿用原路径。已运行的 PTY 保持原有环境，接入后需要新建
Ghostty Shell 再启动 Codex。仅控制方的尺寸请求可附加实际字格像素，旧请求仍可省略。

- 复用 libghostty-vt 的图像存储、分块解析、位置计算和层次排序。只接收 PTY 内联数据，
  禁止按终端指令读取客户端路径、临时文件或共享内存。PNG 解码前检查尺寸，单边最多
  4096 像素，图像存储和每帧去重后的 RGBA 数据各限 10,000,000 字节，最多呈现 512 个位置。
  宿主纹理和解码临时内存另计。
- 同一快照的文字和可见图片组成一帧。图片代次用作缓存键，滚动和缩放重新计算位置，
  同 ID 替换时刷新像素。GPUI 接收 BGRA，UIKit 使用 CGImage，Android 使用 Bitmap。
  移动 ABI 复用帧代次和授权校验，图片按 1024 字节分页。进入后台、撤权或重连后旧页失效。
- TUI 开启鼠标上报后，桌面单击和移动端轻触会由 libghostty-vt 编码为一组按下和释放，
  通过当前控制方的输入队列发送。普通 Shell 仍然聚焦输入框，历史滚动区和只读端不发送。
  客户端不解析或打开终端中的本地路径。
- 回放和旁观不回写设备响应。已有引擎可在同一会话重连时保留图像，重建网格只能利用
  保留窗口内的 PTY 字节。如果传输头已滑出 1 MiB 历史，需由 TUI 重绘或重新打开预览。
  本次只覆盖 Kitty Graphics，未增加 Sixel 或 iTerm2 图片协议。

构建机上运行 `cargo test --locked -p khor-terminal --features ghostty-vt`、
`cargo test --locked -p khor-mobile-ffi` 和桌面双引擎测试。登录 macOS 的原生验收使用
`python3 tests/desktop/vt_native.py NEW_ROOT --bin-dir QA_BIN_DIR`。raw 用例在自有 PTY
显示和删除 PNG，检查控制与只读两端的可见图片数，并从控制窗口的两张 QA 截图核对
红绿蓝顺序和删除效果。另用真实 Codex TUI 打开 PNG 核对布局、滚动和返回。

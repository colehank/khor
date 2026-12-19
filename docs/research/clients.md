# 客户端、终端与后端常驻成本

2026-12-18，Khor 源码固定在 `99875be2a`。结论来自上游发布包、依赖清单与调用路径。按产品要求把 GPUI 有桌面性能潜力当作选型前提。本轮没有做内存排名、耗电实验或真机运行。

## 先看能否换掉整个应用

**撤回把 Codux 作为整套替换首选的建议。** 上一轮只看了技术重叠，漏掉了同一提交里的归档说明。Khor 希望少维护代码，接手一套已停止维护的完整产品会把平台兼容、漏洞修复、构建与发布都带回来。目前没有一家通过整套采用的条件。优先接能独立更新的适配器、界面组件和终端视图。

### Codux 之后该看哪两个仓库

2026 年 10 月 19 日，duxweb/codux 的 [f480093](https://github.com/duxweb/codux/commit/f480093bbbb5bdb80eb4d50340e331de250b2fd5) 在 [README](https://github.com/duxweb/codux/blob/f480093bbbb5bdb80eb4d50340e331de250b2fd5/README.md#L7-L8) 里宣布停止更新，并指向同团队的 Sailry。GitHub 当前标记 archived。这个提交就是首轮用的代码快照。原仓、运行时仓和成品仓在 GitHub 上有三个不同的仓库 ID，原链接继续指向归档。公告中当时对 GPUI 的描述已经过时。

| 现在的入口 | 核到的内容 | 对 Khor 的价值 |
|---|---|---|
| [Sailry Code](https://github.com/sailry/sailry-code/blob/5e93f290c717b316e0d981280891ec2b1f9f9cea/README.zh-CN.md#L30-L39) | 面向用户的桌面、Host 和手机应用。[v0.5.10](https://github.com/sailry/sailry-code/releases/tag/v0.5.10) 在 12 月 17 日发布，项目仍标早期预览。[依赖清单](https://github.com/sailry/sailry-code/blob/5e93f290c717b316e0d981280891ec2b1f9f9cea/go.mod#L5-L23) 直接引入 MyGo 和 Harness，锁定的是含 e1b631eb6dab 的 Go 伪版本 | 实际手机端使用 [MyGo 和 CVT](https://github.com/sailry/sailry-code/blob/5e93f290c717b316e0d981280891ec2b1f9f9cea/ARCHITECTURE.md#L130-L135)，可参考手机接手、终端和项目协同。若要拿整套应用，还需要验证原生会话接管、只授一条会话、单机隔离与按页借网 |
| [Sailry Harness](https://github.com/sailry/sailry-harness/blob/e1b631eb6dab89d6032b08bbf181299d25f6c534/README.zh-CN.md#L63-L76) | 共享的 Go 智能体运行时、客户端和 SDK。Harness 另提供 Flutter 参考应用。桌面用 MyGo，Link v2 用 libp2p。[go.mod](https://github.com/sailry/sailry-harness/blob/e1b631eb6dab89d6032b08bbf181299d25f6c534/go.mod#L27-L49) 与 [架构说明](https://github.com/sailry/sailry-harness/blob/e1b631eb6dab89d6032b08bbf181299d25f6c534/ARCHITECTURE.md#L7-L23) 相符。[v0.5.3](https://github.com/sailry/sailry-harness/releases/tag/v0.5.3) 为库发布，版本号和客户端分开 | [请求接单、结果查询与重连](https://github.com/sailry/sailry-harness/blob/e1b631eb6dab89d6032b08bbf181299d25f6c534/ARCHITECTURE.md#L603-L627) 值得采用为验收标准。公共边界是 sdk 和移动包。内部实现不属于稳定的接入接口。Khor 若保留 Rust 与 iroh，直接嵌入整个运行时要处理跨语言和两套传输的成本 |

两库根目录分别为 [Code Apache-2.0](https://github.com/sailry/sailry-code/blob/5e93f290c717b316e0d981280891ec2b1f9f9cea/LICENSE) 和 [Harness Apache-2.0](https://github.com/sailry/sailry-harness/blob/e1b631eb6dab89d6032b08bbf181299d25f6c534/LICENSE)。旧版 Codux 的 GPLv3 和旧源码仍按原许可评估。没有根据团队延续推断代码继承或授权变化。上游仍在预览期。本轮按 Code 依赖文件指定的 Harness 提交核对。[会话恢复、移动输入和网络](sailry.md) · [Go SDK、独立运行和分发](sailry-sdk.md)

### 与其他整体候选比较

| 候选 | 最值得拿的部分 | 直接拿来的具体成本 | 结论与翻转条件 |
|---|---|---|---|
| 已归档的 [Codux](https://github.com/duxweb/codux/blob/f480093bbbb5bdb80eb4d50340e331de250b2fd5/Cargo.toml) | 已把 [GPUI 桌面](https://github.com/duxweb/codux/blob/f480093bbbb5bdb80eb4d50340e331de250b2fd5/apps/desktop/Cargo.toml)、[Flutter 手机](https://github.com/duxweb/codux/blob/f480093bbbb5bdb80eb4d50340e331de250b2fd5/apps/mobile/pubspec.yaml)、[远端 iroh](https://github.com/duxweb/codux/blob/f480093bbbb5bdb80eb4d50340e331de250b2fd5/crates/codux-remote-transport/Cargo.toml) 和 [Alacritty 终端](https://github.com/duxweb/codux/blob/f480093bbbb5bdb80eb4d50340e331de250b2fd5/crates/codux-terminal-core/Cargo.toml) 放进同一产品 | 远端清单要求 iroh 1.0.2、mDNS 0.4、blobs 0.103、tickets 1.0，均为清单要求，实际版本由锁文件决定。[建联实现](https://github.com/duxweb/codux/blob/f480093bbbb5bdb80eb4d50340e331de250b2fd5/crates/codux-remote-transport/src/iroh_link.rs#L108-L128)有自己的协议和通道。发行需核对 [GPLv3 许可](https://github.com/duxweb/codux/blob/f480093bbbb5bdb80eb4d50340e331de250b2fd5/LICENSE) | 仅查阅历史上的技术实现。现行 Sailry 另行评估，不把旧库的技术栈和许可套到新项目 |
| [Ghostex](https://github.com/maddada/Ghostex/blob/v13.7.0/LICENSE) | 会话发现与三个面、[跨端聊天文档](https://github.com/maddada/Ghostex/blob/v13.7.0/packages/gx-chat-core/src/composer/document.rs)、[终端快照](https://github.com/maddada/Ghostex/blob/v13.7.0/apps/desktop/src/terminal_model.rs) | [桌面清单](https://github.com/maddada/Ghostex/blob/v13.7.0/apps/desktop/Cargo.toml) 的普通直接依赖 68 个，其中 19 个指向本地路径。还有 [Zed、GPUI 组件、zmx 等子模块和独立移动项目](https://github.com/maddada/Ghostex/blob/v13.7.0/.gitmodules)。[聊天核心](https://github.com/maddada/Ghostex/blob/v13.7.0/packages/gx-chat-core/Cargo.toml) 关闭发布且依赖同仓协议和视觉包 | 根许可为 MIT。先借用交互与状态处理思路。若聊天模型可独立发布，能直接接 Khor 的增量事件并替换现有解析器，再考虑按包使用 |
| [T3 Code](https://github.com/pingdotgg/t3code/blob/56802e2725d92b1e77bfd7acf31142c201ea0aaa/LICENSE) | 跨设备线程、提供商切换、移动端输入、管理多种协议 | 核对的 [provider-core](https://github.com/pingdotgg/t3code/blob/56802e2725d92b1e77bfd7acf31142c201ea0aaa/packages/provider-core/package.json)、[ACP](https://github.com/pingdotgg/t3code/blob/56802e2725d92b1e77bfd7acf31142c201ea0aaa/packages/provider-acp/package.json)、[注册表](https://github.com/pingdotgg/t3code/blob/56802e2725d92b1e77bfd7acf31142c201ea0aaa/packages/provider-acp-registry/package.json)、[client-runtime](https://github.com/pingdotgg/t3code/blob/56802e2725d92b1e77bfd7acf31142c201ea0aaa/packages/client-runtime/package.json)、[Codex](https://github.com/pingdotgg/t3code/blob/56802e2725d92b1e77bfd7acf31142c201ea0aaa/packages/effect-codex-app-server/package.json) 五个包都标了 private，部分有工作区依赖 | 根许可 MIT。打包边界和各子模块许可另查。现阶段用它校对产品能力，优先使用协议适配器的原发行件 |
| [Zed](https://github.com/zed-industries/zed#license) | GPUI、编辑器交互、ACP 生态、[终端](https://github.com/zed-industries/zed/blob/main/crates/terminal/Cargo.toml) | 整套编辑器与 workspace、项目、设置和工具链耦合。主项目与标明 Apache 的库有不同许可 | 已选定[内嵌 Zed editor](zed.md)。核对许可、依赖和跨端支持，完整 IDE 另行评估 |

同样查了 [Happy](https://github.com/slopus/happy) 的手机接管和密钥交互、[Vibex](https://github.com/vibex-ai/vibex) 的线程与多提供商界面、[slopd](https://github.com/futpib/slopd) 的 tmux 托管。它们可比较单项交互。现有证据不足以确认有一个能连同 Khor 的个人设备网络、浏览器代理隔离和访客授权一起接管。若仅替换 Web 聊天，先试 [assistant-ui 的 ExternalStoreRuntime](https://www.assistant-ui.com/docs/runtimes/custom/external-store) 读取现有消息状态。前提是它能直接替掉时间线、输入、工具和审批的主要维护面，避免增加一个需要双向同步的会话仓库。

具体发送失败、队列、原生对话身份和 CLI 退回条件看 [Session 尽调](sessions.md)。候选是否支持某一项，以核过的版本和入口为限。私有包标记只说明发布方式，根许可也不自动涵盖每个子模块、图标、字体和分发的二进制。

## 桌面 GUI 能删到什么程度

现有 `apps/gui/package.json` 与 `apps/gui/src/components` 已在用 React、Tauri、Glisse、[Radix](https://www.radix-ui.com/primitives/docs/overview/introduction)、[TanStack Virtual](https://tanstack.com/virtual/latest/docs/introduction)、Lucide、CodeMirror、Shiki 和 xterm。聊天里已有 `VirtualRows` 和放在源码树内维护的 AI 元件。优先看的成本是我们在这些库之间维护的业务组件、样式分叉、缓存、输入与焦点逻辑。没有必要为“换库”给已由上游负责的东西再加一层抽象。

**桌面第一选择是独立 [GPUI](https://github.com/zed-industries/gpui/blob/a91d14f90fc2b3f4d20839224eb58199d550e103/README.md) 加 [GPUI Kit](https://github.com/longbridge/gpui-kit/blob/9c586e3a6ee147841a75aed97a33dcc8f47a870f/crates/kit/README.md)。** 前者有独立仓库，桌面覆盖 macOS、Windows、Linux、FreeBSD，另有 WebAssembly，iOS 标为实验。Kit 1.0.0 的[发布清单](https://docs.rs/crate/gpui-kit/1.0.0/source/Cargo.toml)将标准 GPUI 固定为 0.3.0，另有可选 GPUI Fast。初次只取标准版本。代理页在该版本上能否可靠工作决定是否值得改变后端。两者的类型和平台能力必须连同整个组件树核对。

| 场景 | 直接复用 | Khor 仍负责 | 通过后应退出的代码 |
|---|---|---|---|
| 机器、会话列表和文件树 | [Kit 组件目录](https://github.com/longbridge/gpui-kit/blob/9c586e3a6ee147841a75aed97a33dcc8f47a870f/crates/component/src/lib.rs) 中的列表、表格、树、虚拟列表、筛选输入、菜单、对话框和停靠布局 | 路由、排序策略、邀请谁、操作权限、离线原因、加载更多的游标 | 桌面重复的通用列表、滚动条、焦点和弹层实现。仍服务 Web 与手机的代码单算，计入分叉成本 |
| 消息和审批 | [现成文本和 Markdown 组件](https://docs.rs/gpui-component/1.0.0/gpui_component/)，差异视图、输入框、选择与快捷键 | 工具事件、内嵌审批、来源、部分输出、草稿、回执状态 | 相同 Markdown 的第二套解析和排版、为桌面单写的通用气泡。先验证大段代码换行、复制、流式追加时不跳行、中文候选和读屏 |
| 外观 | [Kit Theme](https://github.com/longbridge/gpui-kit/blob/9c586e3a6ee147841a75aed97a33dcc8f47a870f/crates/component/src/theme/mod.rs) 与 [assets](https://github.com/longbridge/gpui-kit/blob/9c586e3a6ee147841a75aed97a33dcc8f47a870f/crates/assets/README.md) | 语义色、品牌重点、减少透明度、跨平台降级 | 每屏独立的深浅色、模糊、图标和浮层规则。已有设计系统语义继续作为对照 |
| 代码阅读与编辑 | [Zed 编辑视图和缓冲区](zed-editor.md) | 路径权限、远端文件版本、冲突、保存状态 | 现有 CodeMirror 路径在对应平台的打开、编辑、撤销、保存、对比与多语言输入验收通过后再替换 |

**移动端独立选。** [gpui-mobile 的发布说明](https://docs.rs/gpui-mobile/0.1.0/gpui_mobile/)区分工具包和完整平台实现。[gpui-android](https://github.com/namecallfilter/gpui-android/blob/f9dcda1bc9f22129f975972328d0ea798cb9ec90/README.md)采用单独的 Android 栈和原生视图。能用相似写法，不代表把现有桌面窗口与输入链直接编到两台手机就能用。首选复用业务协议、主题语义和内容模型，移动端只在替换收益最确定的终端区域试成品原生视图。

### 玻璃程度 × 深浅色

用户只需要选两项。色彩跟随系统、浅色或深色。材质选实色、轻透或玻璃。两项可以自由组合，换材质不用换整套布局或图标。原有 `docs/design-system/README.md` 的背景层级、焦点、重点色和状态语义是适配输入。

- 消息正文、代码、输入文本和终端底色以可读为先。玻璃集中在悬浮的导航、工具栏和临时控制面板，避免大面积叠层。轻透降低透射和高光。实色保留形状和层级。
- 系统[降低透明度](https://developer.apple.com/documentation/uikit/uiaccessibility/isreducetransparencyenabled)或对比度不足时改用实色。先服从平台设置，保存用户偏好以便恢复。可对照 [Apple 材质指南](https://developer.apple.com/design/human-interface-guidelines/materials)。
- [GPUI 窗口背景 API](https://github.com/zed-industries/gpui/blob/531fd5df2f7fb9c6f8406f885c5254dfa5755ba9/crates/gpui/src/platform.rs#L3127-L3148) 有不透明、透明、模糊和 Windows Mica 等选项，效果受窗口系统限制。窗口背后模糊与同一窗口里一条工具栏对滚动内容的折射不同。[Kit 的局部背景材质提案](https://github.com/longbridge/gpui-kit/issues/3598) 只能说明需求。平台能提供原生玻璃时用原生能力，其余用现有主题、边框和底色。避免自养着色器分支。
- 统一走 [Lucide](https://lucide.dev/license) 的语义图标名。Kit 此版默认 101 枚，完整集 1,830 枚，含 1,818 枚 Lucide 1.43.0 和 12 枚旧图标。Khor 的 lucide-react 要求 ^1.61.0。先核对双方交集与别名，按需打包和保留许可说明。系统专用控件按平台习惯呈现，品牌图标单列。

### 借网浏览器有否决权

[Zed 与浏览器专项](zed.md)核对了默认浏览器命令、Ghostex 的 CEF 资料隔离与 Khor 当前依赖。Linux 多个出口可能共用同一 WebContext，应先做隔离验证。Android 仅在实验构建启用单出口借网页。

[gpui-webview 1.0.0](https://github.com/longbridge/gpui-kit/blob/9c586e3a6ee147841a75aed97a33dcc8f47a870f/crates/webview/README.md) 仍标实验。[构造函数](https://github.com/longbridge/gpui-kit/blob/9c586e3a6ee147841a75aed97a33dcc8f47a870f/crates/webview/src/lib.rs#L109) 可接已建好的 Wry WebView。发布包要求 Wry 0.57.3，Khor 锁文件有 0.57.4，给复用现有代理构造留下空间。这个版本 Windows 的 WebView2 会盖住 GPUI 浮层，Linux 需 X11 或 XWayland，原生 Wayland 尚不支持。macOS 和 Linux 的视图上层合成还要求两边都启用 GPUI Fast。不能据此承诺通用的内嵌网页覆盖控件。

现有桌面代理和数据目录入口在 `apps/gui/src-tauri/src/lib.rs:2483–2512`，iOS 在 `apps/gui/src-tauri/src/phone_page.rs:1318,1338`，Android 在 `apps/gui/native-pages/android/src/main/java/cloud/khor/pages/KhorPagesPlugin.kt:700–898`。先独立保留这段能力，沿用 `apps/gui/core/tests/fixtures/webkit_loopback.swift` 的受控回环测试思路。一次真实验证需同时覆盖以下事件。

1. 同一地址分别打开本机、借 A、借 B。检查实际出口、会话存储、Cookie 和缓存能否按预期分离。地址栏始终显示实际出口。
2. 借 A 时切网络、关闭 A 或撤权。页面明确报错，测试请求没有偷偷走本地。重连成功后原视图恢复，不用重开应用。
3. 页面上方的退出、切换和权限提示可见可点，IME、快捷键、后退、滚动和辅助功能照常工作。平台合成受限时可用独立浏览器窗口和窗口外工具栏。避免为了浮层再嵌一套 Chromium。
4. 如果只能让整套旧 Web 客户端与新桌面同时常驻，先暂停替换桌面外壳。能独立运行旧浏览器与保留整套双客户端，长期成本差别很大。

## 终端有三个独立替换点

执行机保留进程和 PTY，终端引擎解释控制序列，客户端视图处理显示与输入。选定一个终端引擎只解决其中一层。[libghostty-vt](https://lib.ghostty.org/vt/index.html) 给出终端状态和渲染所需数据，[头文件](https://github.com/ghostty-org/ghostty/blob/main/include/ghostty/vt.h) 说明 C ABI 从 1.0 起稳定。仍需把字体、滚动、输入法、选区和回写接好。优先找接受外部数据的完整视图。

| 位置 | 可用选择和限制 | 决策 |
|---|---|---|
| 浏览器和现有桌面 | [xterm.js](https://xtermjs.org/docs/api/terminal/classes/terminal/) 已接在 `apps/gui/src/views/TerminalPane.tsx` | 保留能跑远端字节流的对照。换库后逐个核销 `term-ime`、`term-select`、`term-scroller`、`term-keys`、`term-atlas` 等适配。预测、协议回包和 tmux 历史须另核 |
| GPUI 桌面 | [gpui-terminal 0.1.0](https://docs.rs/gpui-terminal/0.1.0/gpui_terminal/) 接 Read / Write 与 Alacritty，接口贴近需求。但[发布清单](https://docs.rs/crate/gpui-terminal/0.1.0/source/Cargo.toml)要求 GPUI 0.2.2，和 Kit 的 0.3.0 无交集 | 可先向上游核对版本支持。两个版本并存也不能直接交换 View 和 Window。避免建立长期维护的私有移植版。若要自行重写远端输入或全套渲染，放弃此候选 |
| GPUI + Ghostty | [gpui-libghostty 0.4.1](https://github.com/behzade/gpui-libghostty/blob/abb9b93fcfe60162be6ecdc8d83458783f641a96/README.md) 标为 alpha，支持 macOS、Linux Wayland，有 Zig 0.17 与 Ghostty 补丁，公开示例从 Terminal::spawn 开始。[gpui-ghostty 0.0.1](https://docs.rs/crate/gpui-ghostty/0.0.1/source/src/lib.rs) 还只是版本占位 | 未确认能无本地子进程地完整接远端流，也缺少所需的平台覆盖。先不养第三套渲染器 |
| 手机 | [原生终端专项及九个对照](mobile-terminal.md) | iOS 先验 GhosttyTerminal，Android 先验 SagerNet。只有原生端确实接管 IME、选区、滚动、缩放、控制键和读屏后，才退出对应手机分支。Web 仍使用 xterm |
| 执行机 | [zmx](https://zmx.sh/) 可在 Unix 上持久化、多人接入、用 libghostty-vt 复原，已有 [Zig 包](https://zmx.sh/zig-package)。[tmux](https://github.com/tmux/tmux/wiki/Getting-Started) 用户应能继续接回自己的会话 | 用 zmx 替换持久 PTY 的候选范围限 Unix。只有能同时删寿命管理、回放与重连逻辑，且 Windows 的维护成本可控，才值得上。Khor 已有持久宿主，避免嵌套多层复用器。保留 [portable-pty](https://docs.rs/portable-pty/latest/portable_pty/) 作为现状对照 |

**Apple 有一个可以少维护一套终端的机会。** 同一份 [GhosttyTerminal 清单](https://github.com/Lakr233/libghostty-spm/blob/acf74c66c945c029ccd3bc3901742a9a32329828/Package.swift#L16-L26) 支持 iOS 15 和 macOS 13，Khor 的桌面 CI 在 `apps/gui/src-tauri/tauri.ci.json:6` 设 macOS 14。其 [TerminalView](https://github.com/Lakr233/libghostty-spm/blob/acf74c66c945c029ccd3bc3901742a9a32329828/Sources/GhosttyTerminal/View/TerminalView.swift#L13-L20) 在 iOS 使用 UIKit，在 Mac 对应 [NSView](https://github.com/Lakr233/libghostty-spm/blob/acf74c66c945c029ccd3bc3901742a9a32329828/Sources/GhosttyTerminal/Platform/AppKit/AppTerminalView.swift#L15-L23)，有 [NSTextInputClient](https://github.com/Lakr233/libghostty-spm/blob/acf74c66c945c029ccd3bc3901742a9a32329828/Sources/GhosttyTerminal/Platform/AppKit/AppTerminalView+NSTextInputClient.swift#L10-L32) 实现。先在 iOS 验证 [InMemoryTerminalSession](https://github.com/Lakr233/libghostty-spm/blob/acf74c66c945c029ccd3bc3901742a9a32329828/Sources/GhosttyTerminal/InMemory/InMemoryTerminalSession.swift#L96-L111) 的写入、尺寸与外部输出，再看同一个接入能否嵌进 Mac。默认不为 Mac 单独开第二条移植线。只有同一上游能负责两个平台的输入法、显示、滚动和选区，嵌入不需改 GPUI 或截获全局按键，才考虑共用。签名、工具链、焦点、裁剪、滚动和浮层仍需平台实测。这个机会不解决 Windows 和 Linux 的桌面覆盖。

第一条功能验证用已有远端 PTY，向同一会话接入两台显示端。一个控制者独占输入和终端查询回包，旁观者、历史回放与快照恢复都不得回写。断线重连时当前窗口尺寸、光标、全屏 TUI、括号粘贴、鼠标模式与输入法组合态都要正确。测试恶意转义序列时使用无敏感剪贴板、无网络权限的隔离夹具，参见 [xterm 安全指引](https://xtermjs.org/docs/guides/security/)。未经允许不让终端输出开启链接、写剪贴板或请求本地文件。

## 内存与后端稳定性按持有者检查

下表记录现有上限和连接寿命。不能把容量相加推算 RSS。上游新适配器也可能再拉起一个运行时，尤其要检查无图形界面的 Linux 节点。

| 资源 | 已核到的源头 | 一次功能性验证能回答的问题 |
|---|---|---|
| 活动终端 | `crates/node/src/host.rs:1–20,209` 每个持久会话一个独立宿主，原始字节环上限 1 MiB | 关闭视图保留任务，明确终止只销毁本会话。重复接入不再起一个 PTY，重放不向对端回复 |
| 智能体 | `crates/node/src/gui_host.rs:1–34,207–215,293–317` 每个 GUI 宿主持有一个 ACP 智能体。实际还有可能存在翻译进程和厂商进程。附件分片 256 KiB，单操作共 64 MiB 上限 | 仅查看历史不拉起可写智能体。取消传输、断网和失败后释放未完成的附件。杀掉适配器时终端和别的会话不受影响，原宿主不能假报可发送 |
| 观察与历史 | `crates/node/src/observation_read.rs:384–418` 缓存至多 8 个入口。`crates/acp/src/session_read.rs:8–9,95–111,129–190` 有空闲 20 秒的接收等待和 512 MiB / 100 万条暂存防线。被缓存淘汰的实例也可能还有使用者 | 看完历史释放最后一个使用者，验证读进程能退出。跨账户、目录、设备不共享读进程。观察读取与活会话写入不争抢同一个游标 |
| GUI 历史 | `apps/gui/src/lib/history-page-cache.ts:7–41` 按编码体积 8 MiB、128 页淘汰，`history-message-cache.ts:4–18` 按估算 4 MiB、32 条淘汰。另有可见行与组件引用，`crates/node/src/adaptor/transcript_window.rs:9` 的扫描窗为 256 KiB | 换会话、折叠长工具输出、跳转、切账户时，引用可释放且旧请求不能重新填入新账户。新界面只取所需页面，避免同时复制整段 JSON、字符串、富文档和终端快照 |

建议把“能释放的资源随界面退出，用户要保留的工作留在执行机”作为约束。优先使用现有 ACP 观察、宿主、授权、缓存和 `crates/runtime/src/lib.rs` 中的运行文件管理。每接一个上游都检查它是否加了长期存活的新守护进程、全量历史或第二个写入者。资源横评按约定跳过，当前证据不能给出内存下降百分比。

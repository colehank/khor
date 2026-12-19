# Khor 内置编辑器选定 Zed，浏览器继续调研

2026-12-19 · Khor `2a9649ef3` · [Zed 1.33.0](https://github.com/zed-industries/zed/releases/tag/v1.33.0) · [GPUI Kit 1.0.0](https://github.com/longbridge/gpui-kit/blob/9c586e3a6ee147841a75aed97a33dcc8f47a870f/crates/webview/README.md)

**2026-12-19 已确定，Khor 内置编辑器直接复用 Zed 的 `editor` 组件。** 用户点击工作区文件后，在 Khor 窗口内直接编辑，不需要选「轻量」或「重度」，也无需为这条路径另装 Zed。选型已定，集成尚未开始。插件能力另见 [Khor 插件架构](plugins.md)和 [Zed 市场接入条件](zed-extensions.md)。

| 用户实际要做的事 | 可直接复用 | Khor 需要留下的能力 |
|---|---|---|
| 在 Khor 中编辑本机或远端文件 | 目前使用 CodeMirror 6。GPUI 桌面计划直接嵌入 Zed 的 `Editor::for_buffer` | 工作区、草稿持久化、远端读写、版本冲突、保存确认和撤权 |
| 在外部 IDE 打开整个项目（可选） | 可另行评估外部 Zed 和 Zed Remote SSH | 确认用户已有 SSH 权限，保护 Khor 未保存的草稿 |
| 在 Khor 内借 MacLab 的网打开网页 | 现有平台 WebView。GPUI 桌面可以试 `gpui-webview` + Wry | 出口标识与隔离、代理、导航、证书、下载、切换与失效处理 |

## 现有编辑入口与默认体验

**当前没有「轻量编辑」和「重度编辑」两个产品模式。** 这两个词曾用来描述使用场景。实际入口取决于用户要打开的对象。

- **点击工作区文件**就用 Khor 内置的 CodeMirror 6 编辑器。
- **点击机器页或工作区的 VS Code 图标**可在支持的环境里打开目标机的 VS Code 网页版。机器页不指定目录，工作区会带上当前目录。入口见 `apps/gui/src/App.tsx:2107–2124`、`apps/gui/src/views/WorkspacePane.tsx:585` 和 `apps/gui/src/components/CodeWindow.tsx:300–302`。

**目标体验。** 本机与远端文件使用同一个内置编辑器。Zed 负责文本缓冲区、选区、输入法、撤销和编辑视图。Khor 负责打开获准的文件、跟踪保存结果和处理多端冲突。移动端能否复用同一组件仍需验证。

Khor 已经把基础文本编辑交给 [CodeMirror](https://codemirror.net/docs/guide/)。`apps/gui/src/components/CodeEditor.tsx:25–37,186,273–292,348` 用了现成的编辑视图、撤销历史和合并视图。`apps/gui/src/views/FileView.tsx:830–855,1214–1236` 负责自动保存、合并确认、输入法组词时暂停刷新。历史和工作区快照也有只读用途。换库不会自动删掉这些业务判断。

机器页和工作区的 VS Code 入口通过目标机已有的命令行工具启动 `code serve-web`，在 Khor 网页窗口里显示。见 `apps/gui/src/components/CodeWindow.tsx:69–85,198` 和 `crates/node/src/code.rs:1–20`。此次决定只涉及默认内置编辑器，现有 VS Code 入口的去留另议。

**迁移原则。** 在同一份文件上验证打开、中文输入、撤销、对比、保存与断线恢复，逐项确认哪些旧逻辑可由 Zed 接管。现有 CodeMirror 实现在验证通过前继续工作。

## 在 Khor 窗口内嵌入 Zed

**Zed 的单文件视图有可用的源码入口。** [Zed 自己的窗口](https://github.com/zed-industries/zed/blob/3b41dc26161f439597e42a189131869c46775d8c/crates/settings_ui/src/pages/skill_creator.rs#L180-L215)和[独立基准程序](https://github.com/zed-industries/zed/blob/3b41dc26161f439597e42a189131869c46775d8c/crates/editor_benchmarks/src/main.rs#L115-L170)创建本地缓冲区，用 `Editor::for_buffer` 与空项目参数挂入 GPUI。项目实例可省，编辑器仍依赖项目、工作区、数据库等仓内代码。静态核对有 61 个非可选常规直接依赖，其中 36 个来自 Zed 仓内路径。这是依赖声明的计数，不能拿来估算内存。

**需要单独决定分发方式。** [Zed editor 清单](https://github.com/zed-industries/zed/blob/3b41dc26161f439597e42a189131869c46775d8c/crates/editor/Cargo.toml#L1-L8)为 GPL-3.0-or-later，继承工作区的 [`publish = false` 配置](https://github.com/zed-industries/zed/blob/3b41dc26161f439597e42a189131869c46775d8c/Cargo.toml#L259-L265)。[GPUI 本身](https://zed.dev/blog/gpui-own-repository)采用 Apache-2.0。这里的 `publish = false` 限制 Cargo 发布包，与成品应用的分发许可是两个问题。若内嵌并对外分发，先核对组合方式、[GPL 对对应源码和分发的要求](https://github.com/zed-industries/zed/blob/3b41dc26161f439597e42a189131869c46775d8c/LICENSE-GPL)及 Khor 的发行目标。更多源码和统计见 [Zed 编辑器明细](zed-editor.md)。

### GPUI Kit 的适用范围

通用控件和网页容器可继续评估 GPUI Kit。内置文件编辑器已选定 Zed。以下保留早期对 Kit 的调查，供核对依赖和迁移行为使用。

Kit 的[带样式 Editor](https://github.com/longbridge/gpui-kit/blob/9c586e3a6ee147841a75aed97a33dcc8f47a870f/crates/component/src/input/editor.rs#L18-L98) 复用 [GPUI Base 的 EditorState](https://github.com/longbridge/gpui-kit/blob/9c586e3a6ee147841a75aed97a33dcc8f47a870f/crates/base/src/input/editor/mod.rs#L100-L105)。它能提供[搜索](https://github.com/longbridge/gpui-kit/blob/9c586e3a6ee147841a75aed97a33dcc8f47a870f/crates/base/src/input/base/state.rs#L15992-L16008)、[语言和折叠](https://github.com/longbridge/gpui-kit/blob/9c586e3a6ee147841a75aed97a33dcc8f47a870f/crates/base/src/input/base/state.rs#L16216-L16257)、[行号与自动闭合设置](https://github.com/longbridge/gpui-kit/blob/9c586e3a6ee147841a75aed97a33dcc8f47a870f/crates/base/src/input/base/state.rs#L16401-L16472)，补全可按需开启。另有 [Diff 视图](https://github.com/longbridge/gpui-kit/blob/9c586e3a6ee147841a75aed97a33dcc8f47a870f/crates/component/src/diff/mod.rs#L268-L368)，仍要验证逐块保留或放弃时怎样更新文本和确认冲突。

这里有个容易复现的集成风险。Kit 的 [`set_value`](https://github.com/longbridge/gpui-kit/blob/9c586e3a6ee147841a75aed97a33dcc8f47a870f/crates/base/src/input/base/state.rs#L1408-L1435) 会清除撤销栈、重置选区和滚动位置。首次打开时可使用。后台轮询、远端版本通知和标签切换不应一律重设全文。应以「设备、路径、当前版本」判定是否重载，中文组词、未存修改和保存中的新编辑都要保住。

**不要在同一进程随意拼接两套 GPUI。** Zed 1.33.0 锁定 [Git 提交 7272919](https://github.com/zed-industries/zed/blob/3b41dc26161f439597e42a189131869c46775d8c/Cargo.toml#L357-L362)，Kit 1.0.0 标准后端使用 [GPUI 0.3.0 发布包](https://github.com/longbridge/gpui-kit/blob/9c586e3a6ee147841a75aed97a33dcc8f47a870f/Cargo.toml#L62-L63)。上游要求[统一框架来源和版本](https://gpui.rs/docs/reference/versioning/)。以 Zed editor 所需的 GPUI 版本为基准，接入 Kit 的其他控件时先验证能否统一依赖。

### 可选的外部项目入口

以下 SSH 配置仅用于外部 Zed。Khor 内置编辑远端文件沿用已有文件通道，无需对端安装 Zed Server 或另开 SSH。

已能直达 SSH 时，Zed 直接打开原 SSH 目标。只有需要经 Khor 才能到达目标时，才加下图中间的一步。

```text
桌面 Zed
  │ 调用系统 SSH，使用本人已有的主机别名和登录身份
  ↓
本机 khor pipe → 已配对的 Khor 出口 → 目标机器的 SSH 服务
                                        ↓
                                Zed Server 打开原目录
```

1. **Khor 已有接法。** `apps/gui/src/views/AddMachine.tsx:918–953` 能展示可复制的 SSH 配置。`crates/node/src/pipe.rs:1–23,74–104` 生成 `ProxyCommand`，用 `khor pipe --via` 把输入输出送至目标。出口机和目标机可以是两台机器。配置中的目标地址应从出口机看得见。保留原有的 SSH 主机密钥校验和用户认证。
2. **Zed 已有接法。** 其[远程开发文档](https://github.com/zed-industries/zed/blob/3b41dc26161f439597e42a189131869c46775d8c/docs/src/remote-development.md#L13-L57)和[桌面调用代码](https://github.com/zed-industries/zed/blob/3b41dc26161f439597e42a189131869c46775d8c/crates/remote/src/transport/ssh.rs#L305-L338)表明它会使用系统 SSH 配置。用已配置的别名选择项目，或通过 [CLI](https://zed.dev/docs/reference/cli) 打开 `zed ssh://<主机别名>/<远程项目路径>`。首次使用或版本不符时，Zed 会尝试[在目标机安装匹配的服务端](https://github.com/zed-industries/zed/blob/3b41dc26161f439597e42a189131869c46775d8c/docs/src/remote-development.md#L224-L236)。这一步应在用户选择完整开发环境时明示。
3. **避免远端文件出现两份可写副本。** Zed 在目标上保存。Khor 回到前台时按已有文件版本刷新，原有脏草稿出现差异时继续处理冲突。不要下载到临时文件、等 Zed 退出再整份写回。正式版的 [URL 分派](https://github.com/zed-industries/zed/blob/3b41dc26161f439597e42a189131869c46775d8c/crates/zed/src/zed/open_listener.rs#L617-L645)可以立即返回成功，[普通路径的等待](https://github.com/zed-industries/zed/blob/3b41dc26161f439597e42a189131869c46775d8c/crates/zed/src/zed/open_listener.rs#L1044-L1125)关注窗口或文件项释放，两者都不足以确认远端写入。
4. **只对已有独立 SSH 权限的人提供这个入口。** `crates/node/src/tunnel.rs:244–280` 的转发要先通过配对检查。可用的 TCP 通道并不授予 SSH 身份。反过来，用户自己的 SSH 账户可能有整个项目乃至 Shell 的权限。仅被邀请看一条会话的人不应从邀请获得通用隧道、SSH 或完整工作区。Khor 撤销临时授权也无法代替撤销独立的 SSH 凭据。

**验证边界。** 用独立临时配置和虚构域名调用本机 [`ssh -G -F`](https://man.openbsd.org/ssh.1)，普通名称及含空格名称的 `ProxyCommand` 均被正确解析。没有发起连接、改用户配置、安装 Zed 或部署服务端。真实的 Zed → SSH → Khor → 远端保存仍需在隔离项目验证。

## Wry 做什么，浏览器还能复用哪一层

[Wry](https://github.com/tauri-apps/wry) 是 Rust 库，负责把系统提供的网页视图（WebView）嵌入应用窗口。网页的排版、脚本执行和绘制由[平台引擎](https://v2.tauri.app/reference/webview-versions/)负责。桌面端在 macOS 上用 WKWebView，Windows 上用 WebView2，Linux 上用 WebKitGTK。

| 桌面方案 | 网页从哪里打开 |
|---|---|
| 现有 Khor | Khor → Tauri → Wry → 系统网页视图 |
| GPUI 候选，尚未集成 | Khor → GPUI + gpui-webview → Wry → 系统网页视图 |

换成 GPUI 仍可评估沿用 Wry。单独接入 Wry 只能解决网页承载，标签栏、地址栏、历史记录和下载管理仍需要浏览器上层提供。Khor 要确保网页始终使用获授权的设备出口。手机端另行核对平台接入。

**查到的是系统浏览器入口、专用预览器和命令代理。** 对照 Zed 1.33.0 正式版源码及 [12 月 18 日主线清单](https://github.com/zed-industries/zed/blob/19a29e344f5a187606f8ee865563b26dd458bfc3/Cargo.toml)，没有找到可直接挂进 Khor、能访问任意网站并独立设置出口的通用浏览器。

| 容易被误认为内置浏览器的名称 | 实际源码行为 |
|---|---|
| `OpenBrowser` 或「打开 URL」 | [动作声明](https://github.com/zed-industries/zed/blob/3b41dc26161f439597e42a189131869c46775d8c/crates/zed_actions/src/lib.rs#L15-L21)明确使用系统默认浏览器。[Zed 动作](https://github.com/zed-industries/zed/blob/3b41dc26161f439597e42a189131869c46775d8c/crates/zed/src/zed.rs#L1053-L1074) 与 [URL 输入框](https://github.com/zed-industries/zed/blob/3b41dc26161f439597e42a189131869c46775d8c/crates/zed/src/zed/open_url_modal.rs#L53-L71) 对普通网址调用 [`cx.open_url`](https://github.com/zed-industries/gpui/blob/72729192efec27c9f1072f5fba3c272dc38ee2fa/crates/gpui/src/app.rs#L2199-L2201)。在 macOS 上最终交给 [NSWorkspace](https://github.com/zed-industries/gpui/blob/72729192efec27c9f1072f5fba3c272dc38ee2fa/crates/gpui_macos/src/platform.rs#L808-L814)，网页不会自动沿用 Khor 所选出口 |
| Markdown 预览 | 用 [MarkdownElement](https://github.com/zed-industries/zed/blob/3b41dc26161f439597e42a189131869c46775d8c/crates/markdown_preview/src/markdown_preview_view.rs#L1108-L1128) 渲染文档。可以参考预览交互，不能用来登录网站、执行网页应用或隔离网页身份 |
| `http_proxy` | [说明与实现](https://github.com/zed-industries/zed/blob/3b41dc26161f439597e42a189131869c46775d8c/crates/http_proxy/src/http_proxy.rs#L1-L23) 用在受限终端命令，按域名控制访问。能处理 CONNECT 也没有 Khor 的设备授权、借网通道或页面容器 |

Khor 已经在复用浏览器引擎。若桌面转 GPUI，候选 [`gpui-webview` 1.0.0](https://github.com/longbridge/gpui-kit/blob/9c586e3a6ee147841a75aed97a33dcc8f47a870f/crates/webview/README.md#L1-L27) 允许注入 [Wry WebView](https://github.com/longbridge/gpui-kit/blob/9c586e3a6ee147841a75aed97a33dcc8f47a870f/crates/webview/src/lib.rs#L98-L119) 或 [WebViewBuilder](https://github.com/longbridge/gpui-kit/blob/9c586e3a6ee147841a75aed97a33dcc8f47a870f/crates/webview/src/lib.rs#L199-L229)，可接管视图挂载、几何同步、显隐与焦点。它的 [Wry 版本要求](https://github.com/longbridge/gpui-kit/blob/9c586e3a6ee147841a75aed97a33dcc8f47a870f/crates/webview/Cargo.toml#L28-L36) 是 `0.57.3`，Khor 的 `Cargo.lock:11437` 锁定 `0.57.4`。版本区间有交集，仍需核对平台功能开关和原生窗口。现有 Tauri Webview 也不能当成一个可直接移交所有权的 Wry 对象。

### Ghostex 提供了另一个有用的对照

[Ghostex 的独立 Editor](https://github.com/maddada/Ghostex/blob/bb339fd21864837423bfc243b50171b2068c07cf/apps/editor/README.md#L1-L7) 用 Lexical 编辑会话提示词。这个名字很容易和源码编辑器混淆。它的内置浏览器则基于 [CEF 辅助进程](https://github.com/maddada/Ghostex/blob/bb339fd21864837423bfc243b50171b2068c07cf/apps/desktop/Cargo.toml#L13-L20) 与 [cef-rs](https://github.com/maddada/Ghostex/blob/bb339fd21864837423bfc243b50171b2068c07cf/apps/desktop/Cargo.toml#L59-L62)，没有沿用 Zed 的系统浏览器命令来承载页面。

值得借的是它的操作顺序。用[远端设备和浏览器资料共同标识上下文](https://github.com/maddada/Ghostex/blob/bb339fd21864837423bfc243b50171b2068c07cf/apps/desktop/src/cef/shell/remote_browser.rs#L86-L110)，[等代理配置成功再放行页面](https://github.com/maddada/Ghostex/blob/bb339fd21864837423bfc243b50171b2068c07cf/apps/desktop/src/cef/shell/remote_browser.rs#L281-L293)，不同窗口[按需共用同一设备的隧道](https://github.com/maddada/Ghostex/blob/bb339fd21864837423bfc243b50171b2068c07cf/apps/desktop/src/app/remote_browser.rs#L12-L70)。但 [Ghostex 的地址选择规则](https://github.com/maddada/Ghostex/blob/bb339fd21864837423bfc243b50171b2068c07cf/apps/desktop/src/app/helpers/remote/browser_route.rs#L1-L15)仅将目标机本身与指定内网地址送去远端，其他地址从本机访问。Khor 明确选了「借 MacLab 的网」后，公网网页也应从指定出口访问。若未来提供仅访问远端开发服务的模式，应有独立名称和出口提示，不改当前借网语义。

若跨平台网页覆盖层或浏览器引擎兼容性成为硬需求，再评估整套 Chromium。需要把辅助程序、平台窗口交互、安全更新和安装体积算进迁移成本。当前没有实测依据认为换成 CEF 会降低内存。

### 换壳后哪些工作仍然存在

- **macOS 和 iOS。** 桌面按出口选择数据存储。Wry 的 [macOS 代理功能](https://docs.rs/crate/wry/0.57.4/source/src/lib.rs#1458) 要求 macOS 14+ 和 `mac-proxy`，目前由 Khor 的 `apps/gui/src-tauri/Cargo.toml:84–100` 经 Tauri 开启。移除 Tauri 时须重新核对。iOS 的 `phone_page.rs:1312–1342` 设置 [WKWebsiteDataStore 代理](https://developer.apple.com/documentation/webkit/wkwebsitedatastore/proxyconfigurations-cdc1)。Khor 当前在 iOS 17 起提供这一入口，桌面 WebView 包不能替代手机接入。
- **Windows。** `apps/gui/src-tauri/src/lib.rs:2496–2508` 为不同出口处理 WebView2 数据目录和代理启动参数。Kit 当前不能保证 GPUI 弹层压在网页之上。优先把关键的返回、退出、切换出口和授权操作放在原生网页矩形之外。
- **Linux。** 这个 Kit 版本要求 X11 或 XWayland，未提供原生 Wayland 的内嵌方案。在 macOS 与 Linux 上，网页上方的 GPUI 弹层还依赖一致启用 GPUI Fast，合成失败仍可能回退。保持独立窗口或现有入口，直到通过真实窗口验收。
- **Android。** 当前默认构建没有打开借网页实验。实验构建使用 [AndroidX ProxyController](https://developer.android.com/reference/androidx/webkit/ProxyController)，同一时刻一个出口。切换前先关闭原页面和旧借网，不能承诺每个标签独立出口。见 `apps/gui/src/lib/here.ts:37–60`、`page-exit.ts:1–12` 和 `KhorPagesPlugin.kt:683–723`。

**验证出口时，要把网页能否打开和所有请求是否遵循出口规则分开。** Khor 已在 `apps/gui/core/src/page_shim.js:9–23,33–62` 记录了 WebKit 的特殊行为，借网页对部分 API 有单独处理，并注明 DNS 预取的边界。新容器也要在加载前配置代理和文档初始化脚本，分别验证主文档、子资源、弹出窗口、下载与 DNS。不能只打开一个显示公网 IP 的网页就宣布隔离完成。这是对仓库现有说明的复核，尚未复测各系统当前版本。

因此，可以交给库的是视图容器与编辑动作。仍需保留出口选择与生命周期、页面与文件预览分离、证书信任、下载、弹窗和失败恢复。应让这些操作只维护一份，不在新外壳里重新实现借网协议。

## 下一轮调研完整的 GPUI 浏览器

**下一轮先查整套浏览器，再决定哪些功能需要自己维护。** 目标是找到持续维护、许可合适、能独立嵌入或拆出组件的 GPUI 项目。逐项核对标签、地址栏、前进后退、历史、下载、弹窗和崩溃恢复，列出接入后能删除的 Khor 代码。当前尚未选定项目。

用「本机、借 MacLab、借 Turing」三个页面同时打开作为验收场景。验证首个请求就走指定出口、不同出口的登录状态能隔离、切换或撤权后不会静默改走本机。下载和弹窗也应沿用原页面的出口。若整套浏览器无法保证这些行为，优先复用可分离的通用控件，保留 Khor 的授权和借网逻辑。

## Linux 借网应先做一次隔离检查

**这是静态审查发现的风险，尚未在 Linux 真机上复现。** 两个普通网页分别借 A 和 B 的网时，创建 B 可能改变 A 后续新请求所用的代理。这个判断不延伸到其他平台，也不能据此解释此前 iPhone 上的延迟。

1. Khor 的 `apps/gui/src-tauri/src/lib.rs:2351–2372,2483–2515` 按机器申请代理。在这条普通页面构建路径中，macOS 区分数据存储标识，Windows 区分数据目录，没有看到 Linux 按出口传入不同目录。文件预览另用隐私模式。
2. [Tauri 2.12.7](https://github.com/tauri-apps/tauri/blob/9319e539f34237035cb4693bed9246660bc0a926/crates/tauri/src/manager/webview.rs#L559-L569) 在 Linux 未指定目录时使用应用本地目录。[Tauri Runtime Wry 2.12.5](https://github.com/tauri-apps/tauri/blob/9319e539f34237035cb4693bed9246660bc0a926/crates/tauri-runtime-wry/src/lib.rs#L4715-L4741) 以该目录为键，命中时复用同一 WebContext。
3. [Wry 0.57.4](https://docs.rs/crate/wry/0.57.4/source/src/webkitgtk/mod.rs#257) 在普通模式采用传入的上下文，将代理设在上下文的 [WebsiteDataManager](https://webkitgtk.org/reference/webkit2gtk/2.39.2/method.WebsiteDataManager.set_network_proxy_settings.html) 上。单独创建两个标签不能证明它们拥有两套代理。这三个发行包已按 Khor 的 Cargo.lock 校验摘要。

**最小验证**用两个隔离测试出口和一个仅返回出口标识的测试服务，无需日常账号或真实网站。先用 A 打开普通页，再用 B 开另一页。交替在两页请求带独立随机标识、禁止缓存的新资源，分别核对服务端看到的出口。再打开本机页、关闭 B、撤销 A，检查本机始终本机，其他页在权限失效后明确失败，不偷偷改走直出。另测同站点的测试 Cookie 和存储。要排除已有连接和缓存掩盖问题，应让新请求建立新连接。

若复现，先在现有浏览器入口按出口隔离 WebContext 与数据目录，明确借网停止后的销毁顺序。若平台无法隔离，退到显式单出口切换。迁移 GPUI 时把同一用例重跑一遍。

## 下一步验证

1. **先验证内嵌 Zed。** 核对分发许可，对齐 GPUI 依赖，用 `Buffer::local` 和 `Editor::for_buffer` 在 Khor 窗口内打开一份远端文件。测试期间无需启动外部 IDE。
2. **验证远端编辑。** 检查中文组词、撤销、保存期间继续输入、双端冲突、断线重连和撤权。只有远端确认写入的版本能标为已保存，更新的改动保留为草稿。验收后再按平台移除重复实现。
3. **单独验证浏览器。** 在现有 Linux 桌面检查双出口，再验收 GPUI 网页容器和整套浏览器候选，确认关键控件可见、页面出口相互隔离。

**证据边界。** 只做源码、依赖和配置检查。没有构建 Zed、运行 Khor 真机、触碰远端工作区或改变任何机器的代理设置。没有测量性能或认定许可兼容。另见 [整套 GUI 与借网选型](clients.md)、[单项授权](sharing.md)和[总览](README.md)。

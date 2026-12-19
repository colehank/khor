# Khor 能接入 Zed 插件市场吗

**建议先兼容 Zed 扩展，市场来源可替换。** 目标是让用户在 Khor 搜索扩展并查看可用功能。直连 Zed 官方的搜索、下载和更新服务仍待确认。即使暂时无法接入官方服务，也可以先验证许可合适、来源明确的扩展。已确定的[编辑器选型](zed.md)不变。

2026-12-19 · [Zed 1.33.0](https://github.com/zed-industries/zed/releases/tag/v1.33.0) · [扩展目录快照 4bb9618](https://github.com/zed-industries/extensions/blob/4bb96184380da86d03147829ac274043c250b41c/extensions.toml) · [Khor 插件架构](plugins.md)

## 四件事要分开判断

| 能力 | 已有依据 | 对 Khor 的含义 |
|---|---|---|
| 找到插件 | [公开目录](https://github.com/zed-industries/extensions/blob/4bb96184380da86d03147829ac274043c250b41c/README.md#L1-L8)列出源码位置与版本。Zed 客户端另有[搜索接口](https://github.com/zed-industries/zed/blob/3b41dc26161f439597e42a189131869c46775d8c/crates/extension_host/src/extension_host.rs#L660-L684) | 目录能定位版本。搜索、热度、更新和下载服务另行处理 |
| 安装插件 | [目录的打包流程](https://github.com/zed-industries/extensions/blob/4bb96184380da86d03147829ac274043c250b41c/.github/workflows/ci.yml#L45-L80)和 [Zed 打包工具](https://github.com/zed-industries/zed/blob/3b41dc26161f439597e42a189131869c46775d8c/crates/extension_cli/src/main.rs#L90-L165)编译、校验资源并生成压缩包 | 复用上游打包工具，隔离构建过程。在用户设备仅安装经过核对、固定摘要的包 |
| 运行插件 | [扩展宿主](https://github.com/zed-industries/zed/blob/3b41dc26161f439597e42a189131869c46775d8c/crates/extension_host/src/extension_host.rs#L319-L356)与[编辑器](https://github.com/zed-industries/zed/blob/3b41dc26161f439597e42a189131869c46775d8c/crates/editor/Cargo.toml#L36-L107)分开。Zed 还分别注册[语言和调试](https://github.com/zed-industries/zed/blob/3b41dc26161f439597e42a189131869c46775d8c/crates/zed/src/main.rs#L536-L562)、[宿主和主题](https://github.com/zed-industries/zed/blob/3b41dc26161f439597e42a189131869c46775d8c/crates/zed/src/main.rs#L652-L666)、[市场界面](https://github.com/zed-industries/zed/blob/3b41dc26161f439597e42a189131869c46775d8c/crates/zed/src/main.rs#L771-L777) | 嵌入编辑器后还需显式接入需要的能力。Zed 只描述编辑器相关的[扩展接口](https://github.com/zed-industries/zed/blob/3b41dc26161f439597e42a189131869c46775d8c/crates/extension_api/src/extension_api.rs#L68-L271)，不自动提供 Khor 会话、借网或任意 GPUI 面板接口 |
| 使用官方服务 | [产品条款第 3 节](https://zed.dev/terms/zed)区分开源代码与在线服务。[通用条款第 2 节](https://zed.dev/terms)另有访问方式和使用限制 | 本次未找到面向第三方客户端的市场服务授权或稳定接入承诺。正式接入前向 Zed 核实可用接口、下载、缓存和再分发条件。未调用线上市场接口 |

**分发需要分项确认。** Zed 的 [editor](https://github.com/zed-industries/zed/blob/3b41dc26161f439597e42a189131869c46775d8c/crates/editor/Cargo.toml#L1-L8)、[extension_host](https://github.com/zed-industries/zed/blob/3b41dc26161f439597e42a189131869c46775d8c/crates/extension_host/Cargo.toml#L1-L9) 和 [extensions_ui](https://github.com/zed-industries/zed/blob/3b41dc26161f439597e42a189131869c46775d8c/crates/extensions_ui/Cargo.toml#L1-L9) 标明 GPL-3.0-or-later，[插件作者 SDK](https://github.com/zed-industries/zed/blob/3b41dc26161f439597e42a189131869c46775d8c/crates/extension_api/Cargo.toml#L1-L12) 为 Apache-2.0。每个扩展及随附资源还要查看[各自的许可](https://github.com/zed-industries/zed/blob/3b41dc26161f439597e42a189131869c46775d8c/docs/src/extensions/publishing/license-requirements.md#L6-L26)。应在投入大规模集成前确定 Khor 的发行方式，不能由 SDK 的许可推断整套应用可如何分发。

## 实际抽查了哪些插件

在 2026-12-04 的索引提交中解析出 **1,616 个条目、1,614 个不同的子模块路径、144 个带子目录的条目**。每个条目都能对应到固定 Git 提交。例如 [GLSL](https://github.com/zed-industries/extensions/blob/4bb96184380da86d03147829ac274043c250b41c/extensions.toml#L2193-L2196)、[HTML](https://github.com/zed-industries/extensions/blob/4bb96184380da86d03147829ac274043c250b41c/extensions.toml#L2539-L2542) 和 [Proto](https://github.com/zed-industries/extensions/blob/4bb96184380da86d03147829ac274043c250b41c/extensions.toml#L4668-L4671) 使用同一子模块的不同目录。不能按仓库名去重。以上是源码索引统计，无法据此计算可运行数量。

从中按功能挑了 9 个样本，逐个核对索引版本、源码提交、`extension.toml` 与文件树。9 份清单的 ID 和版本全部与索引相符。下表里每行可以回到对应样本。这批样本用来暴露不同的接入成本，不能代表全市场兼容率。

| 固定样本 | 从源文件读到的能力 | Khor 应验证什么 |
|---|---|---|
| [Catppuccin 0.2.27](https://github.com/catppuccin/zed/blob/83fe57ba356a3b4dc4ac78b8d98d8ae95e093e45/extension.toml) | [默认](https://github.com/catppuccin/zed/blob/83fe57ba356a3b4dc4ac78b8d98d8ae95e093e45/themes/catppuccin-mauve.json)和[无斜体](https://github.com/catppuccin/zed/blob/83fe57ba356a3b4dc4ac78b8d98d8ae95e093e45/themes/catppuccin-no-italics-mauve.json)两个 JSON，共 8 个主题条目 | 配色、亮暗、撤销与离线重开 |
| [Catppuccin Icons 1.24.0](https://github.com/catppuccin/zed-icons/blob/fe864c992c5da1e417e5897b741b7de9b90830e0/extension.toml) | [图标主题 JSON](https://github.com/catppuccin/zed-icons/blob/fe864c992c5da1e417e5897b741b7de9b90830e0/icon_themes/catppuccin-icons.json)含 8 组定义 | 检查文件树映射、资源路径和缺失图标回退 |
| [Python Snippets 0.1.3](https://github.com/jctosta/python-zed-snippets/blob/e99994bccdc841643ca8ada73177cfd9f65113dd/extension.toml) | [片段文件](https://github.com/jctosta/python-zed-snippets/blob/e99994bccdc841643ca8ada73177cfd9f65113dd/snippets/python.json)中读到 44 个顶层条目 | 插入、占位符跳转、撤销。无需为片段启动 Python |
| [TOML 1.1.0](https://github.com/zed-extensions/toml/blob/8e18e5045841f0f265f9c8b89f138c7f7dd09e2e/extension.toml) | Taplo 可来自[用户配置或已有程序](https://github.com/zed-extensions/toml/blob/8e18e5045841f0f265f9c8b89f138c7f7dd09e2e/src/toml.rs#L24-L48)，也可能[另行下载](https://github.com/zed-extensions/toml/blob/8e18e5045841f0f265f9c8b89f138c7f7dd09e2e/src/toml.rs#L108-L126) | 先按授权复用工作区机已有版本，区分允许高亮、联网下载、启动进程 |
| [Zig 0.4.2](https://github.com/zed-extensions/zig/blob/64fc8ac0fb074565f91764cf76ac5ff68638df8d/extension.toml) | 语法、ZLS 和调试定位器 | 拒绝调试时保留获准的编辑功能 |
| [Vue 0.4.1](https://github.com/zed-extensions/vue/blob/7a57c87c8dde8b33002ea0a8e3d6e6e247fc9cca/extension.toml) | 语法和 Vue 语言服务 | 核对项目依赖、目标机和服务版本 |
| [Dockerfile 0.3.0](https://github.com/zed-extensions/dockerfile/blob/b7654306705893d3617565443e1156ff956aacbe/extension.toml) | 两项语言服务、两份语法与调试适配器 | 同一扩展按能力授权，不因打开文件允许调试 |
| [Context7 MCP 0.0.5](https://github.com/akbxr/zed-mcp-server-context7/blob/c6b427cff4bc5c36df15533ea64608cb47ab81ff/extension.toml) | [实现](https://github.com/akbxr/zed-mcp-server-context7/blob/c6b427cff4bc5c36df15533ea64608cb47ab81ff/src/mcp_server_context7.rs#L25-L43)可能安装 npm 包，并读取配置 | 复用 MCP 宿主，凭据留在实际执行机，避免两边重复启动 |
| [Unity Debugger 26.4.6](https://github.com/tomires/zed-unity-debugger/blob/6aafe133ff066cd7f3f4f84320201fa41588d5d1/extension.toml) | 清单显式申请执行外部程序的能力 | 调试权限单独批准。临时只读分享不能隐式批准进程执行 |

两个 Catppuccin 清单主要是元数据，实际资源需要扫描目录。[Zed 自己会查找主题和图标目录](https://github.com/zed-industries/zed/blob/3b41dc26161f439597e42a189131869c46775d8c/crates/extension/src/extension_manifest.rs#L394-L431)。因此，建议沿用它的资源加载流程。上述数据来自静态解析，没有渲染主题、编译语法、执行插件或运行外部工具。

## 哪些源代码值得直接带过来

优先将编辑器、扩展声明、扩展宿主和需要的适配器锁在同一个 Zed 提交。借用[编辑器明细](zed-editor.md)的计数方法，只数非可选常规依赖中的仓内路径。下面包括入口本身，逐行累计，不计测试、构建和平台专用项。

| 一起引入的入口 | 仓内包合计 | 新增仓内包 |
|---|---:|---:|
| `editor` | 89 | 其中 88 个依赖 |
| 加上 `extension_host` | 90 | 1 |
| 再加语言、主题、调试适配器 | 93 | 3 |
| 再加 `extensions_ui` | 97 | 4 |

**建议先试复用原宿主。** 大量依赖已经重叠，重新实现 Wasm 接口会增加持续跟踪上游的工作。但[宿主还会引入 Wasmtime 和 WASI](https://github.com/zed-industries/zed/blob/3b41dc26161f439597e42a189131869c46775d8c/crates/extension_host/Cargo.toml#L18-L59)。表中不含这些外部依赖，也没有测量包体和内存。首个实现可以先复用静态资源加载，运行时按需启动。市场界面看能否接入统一扩展入口，再决定采用多少。

**不要原样调用整个应用的初始化。** [默认入口](https://github.com/zed-industries/zed/blob/3b41dc26161f439597e42a189131869c46775d8c/crates/extension_host/src/extension_host.rs#L319-L356)会绑定全局状态、Zed 客户端和远程项目。[构造函数](https://github.com/zed-industries/zed/blob/3b41dc26161f439597e42a189131869c46775d8c/crates/extension_host/src/extension_host.rs#L368-L384)允许传入独立目录和可选遥测，加载后还会[触发自动安装和更新检查](https://github.com/zed-industries/zed/blob/3b41dc26161f439597e42a189131869c46775d8c/crates/extension_host/src/extension_host.rs#L463-L469)。Khor 应使用自己的目录、来源与策略，先在无网环境验收。不要写入用户日常 Zed 的配置或扩展目录。

**兼容性要看构建产物。** 1.33.0 的[清单版本上限是 1](https://github.com/zed-industries/zed/blob/3b41dc26161f439597e42a189131869c46775d8c/crates/extension/src/extension_manifest.rs#L43-L57)。[稳定版与预览版使用同一 Wasm API 上限](https://github.com/zed-industries/zed/blob/3b41dc26161f439597e42a189131869c46775d8c/crates/extension_host/src/wasm_host/wit.rs#L52-L69)，范围从 [0.0.1](https://github.com/zed-industries/zed/blob/3b41dc26161f439597e42a189131869c46775d8c/crates/extension_host/src/wasm_host/wit/since_v0_0_1.rs#L12) 到 [0.7.0](https://github.com/zed-industries/zed/blob/3b41dc26161f439597e42a189131869c46775d8c/crates/extension_host/src/wasm_host/wit/since_v0_6_0.rs#L11-L12)。源码树内 [SDK 写着 0.8.0](https://github.com/zed-industries/zed/blob/3b41dc26161f439597e42a189131869c46775d8c/crates/extension_api/Cargo.toml#L1-L12)，该版本仍有[发布通道限制](https://github.com/zed-industries/zed/blob/3b41dc26161f439597e42a189131869c46775d8c/crates/extension_host/src/wasm_host/wit.rs#L71-L90)。6 个带 Rust 工程的样本中，[Unity](https://github.com/tomires/zed-unity-debugger/blob/6aafe133ff066cd7f3f4f84320201fa41588d5d1/Cargo.toml) 声明 0.6.0，[TOML](https://github.com/zed-extensions/toml/blob/8e18e5045841f0f265f9c8b89f138c7f7dd09e2e/Cargo.toml)、[Zig](https://github.com/zed-extensions/zig/blob/64fc8ac0fb074565f91764cf76ac5ff68638df8d/Cargo.toml)、[Vue](https://github.com/zed-extensions/vue/blob/7a57c87c8dde8b33002ea0a8e3d6e6e247fc9cca/Cargo.toml)、[Dockerfile](https://github.com/zed-extensions/dockerfile/blob/b7654306705893d3617565443e1156ff956aacbe/Cargo.toml) 和 [Context7](https://github.com/akbxr/zed-mcp-server-context7/blob/c6b427cff4bc5c36df15533ea64608cb47ab81ff/Cargo.toml) 声明 0.7.0。依赖声明只能初筛，还要用上游规则核对[模块实际携带的版本](https://github.com/zed-industries/zed/blob/3b41dc26161f439597e42a189131869c46775d8c/crates/extension_api/src/extension_api.rs#L348-L353)以及宿主提供的功能。

## 远端与权限最容易踩坑

1. **远程同步要按使用者隔离。** Zed 根据[语言服务器、调试适配器和调试定位器](https://github.com/zed-industries/zed/blob/3b41dc26161f439597e42a189131869c46775d8c/crates/extension/src/extension_manifest.rs#L189-L210)选择远端加载对象，带上[语言依赖](https://github.com/zed-industries/zed/blob/3b41dc26161f439597e42a189131869c46775d8c/crates/extension_host/src/extension_host.rs#L229-L261)，通过[远程协议](https://github.com/zed-industries/zed/blob/3b41dc26161f439597e42a189131869c46775d8c/crates/extension_host/src/extension_host.rs#L2116-L2174)同步。远端存储会[移除本次客户端清单之外的已加载项](https://github.com/zed-industries/zed/blob/3b41dc26161f439597e42a189131869c46775d8c/crates/extension_host/src/headless_host.rs#L101-L151)。若多个 Khor 客户端共用同一个存储并独立覆盖全量清单，手机重连可能影响桌面正在使用的服务。这是拟接入时的风险，未在 Khor 中实测。由执行机合并仍有效的需求，按身份、工作区、配置、版本和权限隔离实例。最后一个使用者离开才停共享服务。撤销某个用户的权限立即切断该用户的访问。
2. **Wasm 访问宿主的能力需要逐项检查。** Zed 通过 [Wasmtime 实例](https://github.com/zed-industries/zed/blob/3b41dc26161f439597e42a189131869c46775d8c/crates/extension_host/src/wasm_host.rs#L596-L645)和[扩展工作目录](https://github.com/zed-industries/zed/blob/3b41dc26161f439597e42a189131869c46775d8c/crates/extension_host/src/wasm_host.rs#L695-L716)运行模块。[宿主分别检查命令、下载和 npm 安装](https://github.com/zed-industries/zed/blob/3b41dc26161f439597e42a189131869c46775d8c/crates/extension_host/src/capability_granter.rs#L23-L82)。扩展一旦启动外部程序，保护范围还需覆盖该进程和它能读写的资源。尤其注意 [Zed 工作区信任的全局服务例外](https://github.com/zed-industries/zed/blob/3b41dc26161f439597e42a189131869c46775d8c/docs/src/worktree-trust.md#L13-L26)。Khor 临时访客默认不继承主人的全局工具、文件访问和网络权限。
3. **智能体走已有协议。** [Zed 已转向 ACP Registry](https://zed.dev/docs/extensions/agent-servers)，其[发布规则](https://github.com/zed-industries/zed/blob/3b41dc26161f439597e42a189131869c46775d8c/docs/src/extensions/publishing/prerequisites.md#L74-L76)也停止接收新的智能体和斜杠命令扩展。Khor 的[智能体接入](sessions.md)可复用上游目录与现有会话回执。不要再为同一智能体维护第二套 Zed 安装和登录逻辑。
4. **先把可执行扩展留在工作区机。** 手机只取已授权的结果，主题等数据资源单独评估。手机若需下载和执行扩展，再按[平台分发规则](https://developer.apple.com/app-store/review/guidelines/)和实际产品形态核实。

**核查材料。** 原始调查包的 `plugin-audit.py` 固定了提交与样本清单摘要，可用来复算目录数量、抽样版本和依赖统计。本次未安装扩展、调用市场服务或执行跨设备测试。[回到插件建议](plugins.md)

# Khor 插件架构与 Cordis 选型

2026-12-19 · Khor `2a9649ef3` · 已确定内嵌 Zed editor，以下为插件设计建议。没有在产品中启用新插件。

**建议只给用户一个「扩展」入口。** 用户能搜到主题、编程语言、智能体和工具，每项都能看到来源、运行设备和需要的权限。Khor 优先采用各生态已有的插件格式和运行方式。首版不新建公共市场，也不要求插件作者重写一遍。

| 用户做的事 | 优先复用 | Khor 承担的工作 |
|---|---|---|
| 换配色、图标，使用代码片段 | Zed 主题、图标和片段资源 | 展示预览，区分本机与工作区。编辑器配色和全局玻璃程度独立 |
| 在 MacLab 的项目里写 TOML | Zed 编辑器、语法、扩展宿主，复用 Taplo 语言服务 | 本机处理输入，项目机按授权启动语言服务。连接中断仍可编辑草稿 |
| 在 Turing 用 DeepSeek 或 Claude | [ACP Registry](https://agentclientprotocol.com/registry)、已有 ACP 启动和会话路径 | 核对执行机、注册命令、登录身份和会话状态，提供发送回执 |
| 启用智能体工具 | MCP 接口或智能体本身的插件机制 | 展示实际运行位置、访问范围和审批记录。已有代理管理的工具避免重复启动 |
| 增加终端、借网等 Khor 功能 | 可信 Rust 模块按依赖启停，独立进程承载需隔离的服务 | 核心保留设备身份、授权、会话归属、审计和恢复控制。网络出口必须由设备所有者授权 |

## 谁可以扩展 Khor 本身

**内置模块**可以注册命令、视图和服务。设备身份、凭据、授权与撤销、请求去重、进程归属和更新校验始终由核心控制。一个主题停用不应中断会话，一个语言服务器崩溃不应让文件页失去编辑能力。

**第三方插件**优先沿用所在生态的接口。给 Zed 添加语言支持就使用 Zed 扩展，添加智能体走 ACP，让智能体调用工具走 MCP。需要向 Khor 工作区增加专属操作时，先验证一个窄接口，例如「对当前选区运行命令并返回建议修改」。由 Khor 展示差异、校验文档版本并让用户确认应用，插件只接收本次允许的内容。在确有多种此类需求之前，暂缓通用面板 SDK 和任意原生库加载。

**要分清三个生命周期。** 用户安装过某个版本，表示机器能找到它。工作区启用它，表示该项目希望使用它。某次操作能否执行，还取决于当前用户、设备与会话授权。可以共用包缓存，不等于可以共用凭据、进程或访问权。

## 先跟一条用户操作走

举例，Mac 和 iPhone 同时看 Turing 上的同一个项目，朋友只能看其中一条会话。

1. **打开即用。** Mac 打开 `Cargo.toml`，先用本地编辑视图。若需要项目补全，扩展页显示「TOML · 语言服务将在 Turing 运行」。首次安装前显示软件来源和执行范围。只读预览不触发安装。
2. **分开管理界面和进程。** Mac 的编辑视图随标签关闭。Turing 的语言服务由执行机管理，同一身份、工作区、版本、配置和权限相容时才共用。关闭一个窗口仅释放该窗口的使用权。手机只看会话时不会接管语言服务或改变服务器的已装插件。
3. **服务丢失有明确表现。** 断网时本地保留文本、撤销和草稿。补全标为暂不可用，远端保存等待确认。智能体未就绪时禁用发送并保留输入。服务回来后先核对工作区、身份与进程代次，忽略上一个连接迟到的结果。已提交但结果未知的写操作先查原请求回执。
4. **分享不扩大权限。** 朋友只收到获准的会话内容，不能安装插件、打开项目、调用工具或借网。撤权时先在资源机拒绝后续操作，再停对应订阅、通道和专属进程。主人的会话和其他获准用户不受影响。

## 从 DeepSeek 复用什么

[DeepSeek Harness 的随仓说明](https://github.com/deepseek-ai/deepseek-harness/blob/9e7a0955611d0ce6ad198b8b750cbb90ee1d120b/vendor/README.md#L3-L20)记录了从 `cordiverse/cordis` 复制、修改并固定版本的过程。其 [`@deepseek-ai/cordis` 4.2.1](https://github.com/deepseek-ai/deepseek-harness/blob/9e7a0955611d0ce6ad198b8b750cbb90ee1d120b/vendor/cordis/package.json#L1-L45) 是 JavaScript 生态的框架。最值得借鉴的是服务由谁提供、谁依赖它、配置变化或服务消失时谁先退出。详见 [Cordis 源码核对](cordis-internals.md)。

**Khor 已有接入点。** `docs/DEEPSEEK-HARNESS.md:3–30` 和 `crates/sync/src/agents/registry.rs:75–101` 已把 `dsh --profile acp` 放在执行机启动。DeepSeek 专属插件继续由该机的 Harness 管理，Khor 只展示 ACP 实际返回的能力。不能假定 DSH 的所有界面插件都会出现在 Khor 中。

**服务作用域解决依赖关系，授权要在执行端检查。** DeepSeek 明确提醒，[Host 插件在宿主进程内运行，工作区沙箱不覆盖它们](https://github.com/deepseek-ai/deepseek-harness/blob/9e7a0955611d0ce6ad198b8b750cbb90ee1d120b/packages/boot/plugin-manager/README.md#L31)。Khor 的可信代码可以用这种组合方式。第三方代码不获得整个 Node 对象、设备私钥、通用命令执行或任意 TCP 接口。独立进程还需要限制凭据、文件、网络和资源，由宿主在每次敏感调用时校验权限。

## Rust 侧的选择

| 候选 | 有用的部分 | 建议 |
|---|---|---|
| 现有 Rust 接口、Tokio 和进程句柄 | 已有进程退出确认、文件资源租约与会话回执 | 用作基准。简单的固定依赖继续静态连接 |
| [dshbox/cordis-rs](https://github.com/dshbox/cordis-rs/blob/9722d6844abe46567a22f18e4a2d7bae95825319/README.md#L16-L58) | [cordis-core 管理服务、事件、作用域和清理](https://github.com/dshbox/cordis-rs/blob/9722d6844abe46567a22f18e4a2d7bae95825319/README.md#L329-L339)，[私有作用域缺失时不会回退](https://github.com/dshbox/cordis-rs/blob/9722d6844abe46567a22f18e4a2d7bae95825319/README.md#L255-L266) | 优先用同一语言服务做小范围验证。先试 [cordis-core 0.6.1](https://github.com/dshbox/cordis-rs/blob/9722d6844abe46567a22f18e4a2d7bae95825319/Cargo.toml#L16-L32)，同期外层包为 [cordis-rs 0.11.1](https://github.com/dshbox/cordis-rs/blob/9722d6844abe46567a22f18e4a2d7bae95825319/crates/cordis/Cargo.toml#L1-L22)。[接口仍在 1.0 前稳定期](https://github.com/dshbox/cordis-rs/blob/9722d6844abe46567a22f18e4a2d7bae95825319/docs/compatibility-policy.md#L1-L8) |
| [cordis-harness](https://github.com/helloworldtang/cordis-rust/blob/3f188c15ef3315e56a7f36a39ab60775ef7aa9ba/README.md#L1-L24) 和 [cordis-rust](https://github.com/itongxiaojun/cordis-rust/blob/c50d4ffd09a87c2cfea29300bfb93d60709f1241/README.md#L48-L77) | 都有依赖注入和清理机制。前者面向 Harness 语义，后者注明与 JS 行为的差异 | 留作对照。均为社区实现，不能直接执行 DSH 的 TypeScript 插件或 Zed 的 Wasm 插件 |
| 直接引入 DeepSeek 的 JS 运行环境 | 保留已有的 JS 插件兼容性 | 有明确的 DSH 插件需求时优先走执行机上的 DSH。暂不把 Node.js 设为每个客户端启动的前提 |

使用 `cordis-core` 也要保留句柄并按顺序显式释放。[上游说明](https://github.com/dshbox/cordis-rs/blob/9722d6844abe46567a22f18e4a2d7bae95825319/docs/application-teardown.md#L8-L26)写明没有全局关停操作。先检查它能否实际替代 Khor 的订阅、依赖变化和清理逻辑。如果还要另写同等规模的一套状态管理，就保留已有 Rust 接口。服务作用域不承担远程协议、用户身份或权限判断。

## 如何接入现有 Khor

| 现有位置 | 建议保留的责任 |
|---|---|
| `crates/runtime/src/lib.rs:1–18,41–66` | 管理本机可执行资源和租约。可以评估复用资源缓存与版本校验，避免把会话状态塞进文件仓库 |
| `crates/acp/src/lifecycle.rs:15–30,91–109` | 由进程所有者等待退出与 I/O 收尾。界面关闭或等待者取消不等于进程已退出 |
| `crates/node/src/lib.rs:2698–2725` 和 `crates/sync/src/agents/registry.rs:63–101` | 由执行机解析允许的命令和已安装版本。同步扩展偏好时排除凭据和本机程序路径 |
| `crates/net/src/trust.rs:1–17` 与 `crates/node/src/tunnel.rs:264–278` | 继续核对设备与配对。按[临时分享方案](sharing.md)额外检查资源和动作，不把「可看会话」换成「可访问机器」 |

**扩展中心只统一展示和操作。** 每个来源报告标识、版本、可用平台、运行设备、权限、状态和停用方式。一个插件可能同时提供多种能力，用户可以只开语法高亮。升级新增下载、执行或联网权限时重新确认。扩展目录离线时，已安装且仍获授权的本地功能应继续可用。

## 首个验证与通过条件

1. **先跑通本地。** 在内嵌 Zed 的单文件视图里应用一套主题，插入一个 Python 片段。用现成加载逻辑验证启用、停用、离线重开。整个操作无需启动外部 Zed、SSH 或远端进程。
2. **再跑通一个远端服务。** 固定 TOML 扩展与 Taplo 的版本。先用已有 Rust 句柄，再用 Cordis Core 处理同一个实例的依赖和释放。比较删除了哪些自有逻辑、关闭后是否还留进程、断线时能否恢复。平台或服务不具备条件时仍能查看和编辑获准文件。
3. **两端并发和撤权。** 两个窗口打开同一项目，关闭其中一个、从手机重连、撤销访客、切换项目和更新失败。检查没有重复写入、旧权限调用、重复启动及其他用户的扩展被卸载。权限改变后不允许旧的待执行请求继续使用原权利。
4. **接入来源。** 先从[Zed 扩展核查](zed-extensions.md)中的固定样本验证格式和分发条件。外部目录断连时仍可用本地已验证版本。验证通过后再扩大兼容范围。

以上均为待验收设计。仅核对了源码、依赖清单、公开目录和扩展样本，没有运行插件或迁移 Khor 服务。[返回选型表](README.md)

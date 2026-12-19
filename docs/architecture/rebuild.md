# Khor rebuild · 跨设备架构与社区插件

2026-12-19 · [选型记录](../decisions/README.md) · [技术尽调](../research/README.md)

当前可运行的范围见[五个领域与 Host](workspace.md)。下图描述跨设备产品目标，示例目前只使用进程内传输。

## 架构总图

**访问、执行和网络出口可以在三台设备上，也可以在同一台。** 手机查看 Turing 上的会话，进程仍在 Turing。需要借网时可以选 MacLab 作为出口。到达 Turing 的路径可以在直连、Relay 和 Peer Relay 之间切换，转发流量的设备不会因此成为会话的执行机或借网出口。

![访问设备、执行设备和可选出口之间的关系，以及各端共享的核心、设备资源和社区插件](rebuild.svg)

实心圆表示原版 Khor 在 `609cf5c1c` 已有的能力，菱形表示已确定的设计方向，空心圆表示待验证方案。下面的「现有设计依据」链接固定到该提交。原版桌面使用 Tauri，本分支已有 CLI 和可信文本插件示例，图形客户端与访客隔离仍待实现。

## 会话、宿主与权限

**用户打开的是视图，输入要送到仍在运行且获准操作的目标。** 发现一条历史记录时只需要可读能力。发送前核对资源设备、宿主运行代次和写入权，执行端收到请求时再核验。确认结果未知时保留草稿，按原请求号查询，避免重放有副作用的操作。

![从可选工作区到会话宿主，三种视图如何对应执行方式，以及输入确认和临时分享的边界](rebuild-session.svg)

| 概念 | 归属与约束 | 现有设计依据 |
| --- | --- | --- |
| 设备与访问 | 个人设备依据根信任和设备名单配对。单会话、单机邀请另行授权，访客不继承整张网的可见性 | [设备网络](https://github.com/colehank/khor/blob/609cf5c1c67d31243ef29f1996e8580a05d3581c/docs/NET.md) · [身份与连接目标](https://github.com/colehank/khor/blob/609cf5c1c67d31243ef29f1996e8580a05d3581c/docs/CONNECT.md) |
| 工作区与文件 | 工作区由用户指定，以设备和路径标识。同步工作区记录不自动复制目录。文件在所属设备读写，SSH 卫星由代管设备转交操作 | [工作区](https://github.com/colehank/khor/blob/609cf5c1c67d31243ef29f1996e8580a05d3581c/docs/WORKSPACE.md) · [设备网络](https://github.com/colehank/khor/blob/609cf5c1c67d31243ef29f1996e8580a05d3581c/docs/NET.md) |
| 会话与进程 | 对话、终端和传输复用会话身份与状态。可复制的记录、实时 PTY 和有终点的传输分别处理。只读视图关闭时释放自己的订阅 | [会话](https://github.com/colehank/khor/blob/609cf5c1c67d31243ef29f1996e8580a05d3581c/docs/SESSION.md) · [终端](https://github.com/colehank/khor/blob/609cf5c1c67d31243ef29f1996e8580a05d3581c/docs/TERMINAL.md) |
| 智能体与任务 | Khor 主会话可以委派任务。一个任务、子会话记录与可写执行进程有各自的生命周期。账号凭据留在账户设备，审批对应具体操作 | [智能体](https://github.com/colehank/khor/blob/609cf5c1c67d31243ef29f1996e8580a05d3581c/docs/AGENT.md) · [协作](https://github.com/colehank/khor/blob/609cf5c1c67d31243ef29f1996e8580a05d3581c/docs/A2A.md) · [ACP](https://github.com/colehank/khor/blob/609cf5c1c67d31243ef29f1996e8580a05d3581c/docs/architecture/acp-unification.md) |
| 应用与扩展 | 桌面、手机、Web、CLI 共用能力和授权规则。社区插件可独立发布。编辑器扩展、智能体和工具沿用各自生态 | [产品入口](https://github.com/colehank/khor/blob/609cf5c1c67d31243ef29f1996e8580a05d3581c/docs/KHOR.md) · [命令](https://github.com/colehank/khor/blob/609cf5c1c67d31243ef29f1996e8580a05d3581c/docs/CONSOLE.md) |

## 社区插件与性能边界

**已确定方向**　桌面编辑器直接复用 Zed。Khor 本身也向社区开放扩展，让独立作者能够给会话、工作区和设备增加功能，无须修改 Khor 主仓、编译整个应用或向 Zed 市场投稿。

**待验证的方案**　借鉴 Cordis 管理内部服务的依赖和生命周期。对外公布小而稳定、带版本的能力接口，让插件能独立发布。语言、运行时、市场运营方式和是否引入 Cordis 的 Rust 实现均待验证。

## 一位贡献者怎样加功能

第一个示例建议做「把选中的会话消息导出为 Markdown」。它在没有编辑器的情况下也能工作。

1. 作者在自己的仓库提供清单、处理逻辑和一组脱敏的输入输出样例。清单声明扩展标识、版本、兼容的接口版本、菜单位置、启用条件、执行位置和申请的权限。
2. Khor 用清单生成菜单。只在用户有导出权限并选中消息时展示操作。显示菜单不执行第三方代码。
3. 用户点击后，资源所在设备复核授权。插件在本地受限环境中只接收本次获准的消息，返回 Markdown。Khor 展示预览并负责保存。插件拿不到整段历史、任意路径、网络连接或设备密钥。
4. 作者用同一组样例在本地验证，再发布固定版本。用户可从本地包安装，社区索引可通过 PR 收录来源、版本和摘要。收录、安装和授权分别处理。主程序无需跟着每个插件发版。

先给作者一份公开规范、一个能跑的示例和一个兼容性测试工具。首批只支持有限的命令、菜单和结果展示。纯资源与声明式配置无需运行代码。执行第三方逻辑前要验证权限隔离、超时、内存上限和中止行为。暂不承诺任意原生库、任意 GUI 注入或所有平台都能加载动态代码。

## 哪些接口值得复用

| 需求 | 首选路径 |
| --- | --- |
| 给会话、机器、工作区增加操作 | Khor 的公开接口。宿主绘制界面，插件只申请实际使用的能力 |
| 增加编辑器语言、主题或片段 | 复用 [Zed 扩展](https://zed.dev/docs/extensions/developing-extensions)。另行确认分发许可和市场服务接入条件 |
| 增加智能体、工具 | 沿用 [原版 ACP 接入](https://github.com/colehank/khor/blob/609cf5c1c67d31243ef29f1996e8580a05d3581c/docs/architecture/acp-unification.md) 和 MCP，无需再实现一套 Khor 协议 |
| 管理可信的内部模块 | 用作用域区分设备、项目与会话，跟踪每项服务和资源的归属。保留执行端的身份、授权、撤权和进程管理 |

## Cordis 能省下哪些工作

以下判断来自 DeepSeek Harness 随仓 Cordis 的源码。未做 Khor 性能实测。

| 源码行为 | 在 Khor 中的用法和限制 |
| --- | --- |
| [缺少依赖时等待，依赖标识未变时跳过重载](https://github.com/deepseek-ai/deepseek-harness/blob/9e7a0955611d0ce6ad198b8b750cbb90ee1d120b/vendor/cordis/src/fiber.ts#L639-L668) | 只看会话历史时不拉起写入进程。另借鉴 [VS Code 按命令激活](https://code.visualstudio.com/api/get-started/extension-anatomy)，先读清单，首次调用再加载代码。等待依赖本身无法省去模块导入 |
| [相同入口复用注册信息，每次挂载仍创建实例](https://github.com/deepseek-ai/deepseek-harness/blob/9e7a0955611d0ce6ad198b8b750cbb90ee1d120b/vendor/cordis/src/registry.ts#L316-L335) | Mac 和 iPhone 查看同一会话时复用执行机的既有会话服务，各持独立订阅。进程去重和使用权由执行机管理，不能靠插件注册自动实现 |
| [先等使用者退出，再清理已登记的资源](https://github.com/deepseek-ai/deepseek-harness/blob/9e7a0955611d0ce6ad198b8b750cbb90ee1d120b/vendor/cordis/src/fiber.ts#L734-L758) | 关窗口回收该窗口的订阅、定时器和临时任务。会话进程独立存活。撤权先拒绝新请求，再取消在途操作并丢弃迟到结果 |
| [服务变化时遍历已挂载实例](https://github.com/deepseek-ai/deepseek-harness/blob/9e7a0955611d0ce6ad198b8b750cbb90ee1d120b/vendor/cordis/src/reflect.ts#L362-L381)，[串行事件会逐个等待](https://github.com/deepseek-ai/deepseek-harness/blob/9e7a0955611d0ce6ad198b8b750cbb90ee1d120b/vendor/cordis/src/events.ts#L259-L287) | 仅用来处理启停、配置和低频状态变化。终端字节、按键、流式文本、网络包保留直接通道。观察插件使用有上限的异步队列，不阻塞主流程 |

[DeepSeek 的 Host 插件在进程内执行，工作区沙箱不覆盖它们](https://github.com/deepseek-ai/deepseek-harness/blob/9e7a0955611d0ce6ad198b8b750cbb90ee1d120b/packages/boot/plugin-manager/README.md#L31)。作用域管理依赖，不能单独承担第三方代码隔离。可信模块与社区插件可以复用一套能力声明，执行权限由宿主逐次核对。

## 第一个验收样例

- 安装示例后只浏览会话，菜单可见，插件代码执行次数和专属子进程数均为零。首次导出只启动一次。记录首次调用等待时间，防止把启动卡顿转移到点击时。
- 不启动 Zed 就能完成导出。访客只有查看权限时，直接调用也会拒绝。导出中途撤权，未获准的结果不会保存。
- 两端查看同一会话时，执行机不新增第二个智能体进程。反复打开、关闭与停用扩展后，订阅、任务和临时进程回到基线，原会话继续运行。
- 模拟慢插件和异常退出，检查终端输入、会话流式输出与其他设备是否继续响应。记录空闲内存、唤醒次数及交互延迟，区分按需加载的收益和插件自身开销。

# Khor 技术选型与复用原则 · 首轮记录 · 2026-12-18

> **最新结论见 [技术尽调与复用决策](README.md)。** 本页保留最初筛选过程。新一轮已核到 Khor `99875be2a`，更新了整套应用、发送回执、网络与临时访问的结论。[手机终端专项](mobile-terminal.md)已将 iOS 与 Android 首选分别改为 GhosttyTerminal 和 SagerNet，原候选留作对照。Codux 已归档，撤回首轮整套选用建议。后续项目详见 [Sailry Code 和 Harness](clients.md)。

本轮记录用户方向与第一轮源码筛选。接续 [Session 的三个面](session-views.md)。独立于已撤销的联合迁移计划。尚未选定底座、实现或实测。

## 决策规则

- 默认优先采用上游完整实现。现成应用、独立服务、标准协议、官方 SDK、组件库均可选。旧代码没有保留配额，Ghostex 也没有优先通过权。
- 对每个候选记录它替代的模块、仍需维护的代码、跨平台依赖、许可证、上游升级路径、影响用户的缺口和退出成本。整套接入能删去更多长期维护工作时，允许替换整个子系统。搬入源码、长期 fork 和适配层都计入自维护成本。先试原版加薄适配，任何新抽象都要说明能删掉什么。
- 取消独立的资源横评及三套完整原型。暂按 GPUI 有桌面性能优势做决策，未实测。无头节点内存问题独立保留。第一轮先验证会阻止采用的功能，让同一台隔离机器完成即可。选中方案后才做必要的发布回归。
- 审查基线为 Khor origin/main bbf7afd3d、Ghostex v13.7.0。网络旧树已退役，按 origin/main 的 docs/net-optimization/STATE.md、PLAN.md 与现行 docs/NET.md、CONNECT.md 核对。早期范围只做个人可信网，本次新要求加入临时分享。

## 首批必须满足的产品行为

### 个人设备与临时访问分开

沿用个人设备钥匙、根信任与撤销思路。自己的设备走长期配对。访客不加入个人网、不收到设备表、其他 Session、历史、工作区或转发资格。临时入口限指定执行设备与资源，接入及操作都在执行端验证。不得依赖隐藏按钮。邀请兑换期限与实际访问期限分开，建议一次兑换后绑定对方设备，支持到期、即时撤销、主动断开已开流，重连重新检查。执行机重启不得延长授权。明确离线撤销在执行机收到前的限制。

- 分享 Session，最小版本限一条会话、只读、默认只看分享后的内容。交互与审批分开授权。可操作的原始 Shell 或能调用工具的 Agent 可能获得宿主账号权限。受限协作只开放隔离执行环境，不能承诺给现有高权限终端加一层界面就能隔离。会话更换宿主或原生对话时默认暂停分享，防止串到下一段工作。
- 分享机器，允许只邀请访问指定机器。明确区分受限工作环境、指定服务与整机控制。继承 docs/CONNECT.md 第 92 行起的容器设想，按目录、资源和网络出口隔离，不挂主人的密钥、管理 socket 或节点目录。整机权限单独高风险确认，无法隔离时不静默扩大授权。机器分享默认不开放借网、其他设备、转分享和个人网管理。
- 验收用主人 A、被分享机器 B、访客 C。C 枚举不到 A 或 B 的无关会话，不能借 B 访问 A；更换资源 ID、复用邀请码、撤销前已建立的流、过期重连、重启、访客越权分别验证。撤销终止访问，已看到的数据不能收回，执行中任务的归属另定。

### 可查看、宿主存活、可投递分开

保留 Khor docs/SESSION.md 的宿主中断语义。执行设备以原生会话 ID、当前宿主代次、输入通道、权限和接收状态判断能否投递。机器在线、历史可见、PID 存活均不充分。优先消费上游状态事件，打开会话、回前台和重连后刷新。状态过期时显示确认中，保留草稿，避免每次发送都固定追加一次跨网往返。发送时在实际投递边界复核目标，丢回执查询原请求，结果未知不盲重发。

**首个淘汰用例**　在终端启动 Codex，打开 GUI，退出 Codex 并保留 Shell。再切回 GUI，输入框应在发送前说明智能体已退出，提供恢复，草稿保留。即使退出发生在最后一次检查之后，消息也绝不能落进 Shell 或新对话。无法保证定向投递的路径只读或让用户明确进入终端。另测宿主消失但子进程存活、切换线程、失联、等待审批和共享撤销。区分可直接发送、仅排队、不可发送及未知。

## 第一轮候选与待证问题

| 范围 | 优先看 | 先判定什么 |
|---|---|---|
| 整体底座 | [Codux 归档公告](https://github.com/duxweb/codux/blob/f480093bbbb5bdb80eb4d50340e331de250b2fd5/README.md#L7-L8)、[Sailry Code](https://github.com/sailry/sailry-code/blob/5e93f290c717b316e0d981280891ec2b1f9f9cea/README.zh-CN.md)、[Ghostex](https://github.com/maddada/Ghostex) | 更正后仅保留 Codux 历史参考。Sailry Code 用于产品对照，Harness 提供 Go 运行时和 SDK。暂无整套采用首选 |
| 会话 | [Ghostex 退出活动处理](https://github.com/maddada/Ghostex/blob/v13.7.0/server/src/session_chat_agent_gone_activity.rs)、[聊天核心](https://github.com/maddada/Ghostex/tree/v13.7.0/packages/gx-chat-core)、厂商驱动、ACP、zmx、tmux | 已有退出处理不代表输入框及时禁用。拿上面的误投用例验证。三种呈现保留同一身份，切换执行方式可能需恢复进程 |
| 网络 | [awesome-iroh](https://github.com/n0-computer/awesome-iroh)、[iroh](https://github.com/n0-computer/iroh)、[iroh-blobs](https://github.com/n0-computer/iroh-blobs)、[pai-sho](https://github.com/cablehead/pai-sho)、[koh](https://github.com/gold-silver-copper/koh) | 盘点传输、发现、DNS、mDNS、Relay、Peer Relay、地址变化、文件、隧道与诊断。逐项对照 vendor 下 iroh、noq-proto、noq-udp、iroh-mdns-address-lookup 的 KHOR.md。标出上游已覆盖、可换库、仅应用策略、仍需补丁。复用已有断网/换网用例，不作流量横评 |
| 资源授权 | [iroh-rings](https://github.com/rikettsie/iroh-rings)、[iroh auth hook](https://github.com/n0-computer/iroh/blob/main/iroh/examples/auth-hook.rs)、[iroh-tickets](https://github.com/n0-computer/iroh-tickets)、[Biscuit](https://github.com/eclipse-biscuit/biscuit-rust) | 身份认证、寻址票据、资源许可分开。先测 rings 的权限并集、撤销、到期和长连接。无需委托时先评估执行端本地授权记录，避免引入不必要的权限系统 |
| 分享体验 | [Zeco](https://github.com/julianbuettner/zeco)、[p2pmux](https://github.com/pelazas/p2pmux)、[Wispers Access](https://github.com/s-te-ch/wispers-access)、[Tailscale 分享](https://tailscale.com/docs/features/sharing) | 分别参考单终端邀请、协作、单 Web 服务、单机器分享。p2pmux 明示参与者可控制终端，不可直接当只读方案 |
| UI / UX | [GPUI Kit](https://github.com/longbridge/gpui-kit)、[Lucide](https://lucide.dev/)、[libghostty-vt](https://lib.ghostty.org/vt/)、Zed 组件 | 桌面先试现成整套控件、窗口布局、焦点、键盘与默认图标。主题仅覆盖语义参数，玻璃程度（无、磨砂、液态）与明暗（系统、浅、深）独立。高级材质不能迫使维护渲染器 fork。Web、移动端分别复用成熟控件。查字体、图标、品牌与代码许可 |

## 移动终端 · 单独选型（2026-12-18）

用户要求移动端也优先找基于 libghostty 的成熟参考。区分 VT 模拟库、原生终端视图与完整应用。优先选能直接接 Khor 远端 PTY 字节流的组件，输出交给视图，输入与尺寸变化交回 Khor。会话身份、鉴权、恢复、回放和宿主可写性仍由执行端负责。以下据公开项目资料初筛，未真机验证。

| 平台 | 候选 | 重点与限制 |
|---|---|---|
| iOS / Android | [expo-libghostty](https://github.com/arcboxlabs/expo-libghostty) | 首查跨端组件。自带传输接口，iOS 用 GhosttyKit / Metal，Android 用 libghostty-vt / JNI / Canvas。核对输入法、选区、滚屏与回调。依赖 Expo / React Native，现有客户端不能直接装入，若需引入整套运行时则只作参考 |
| iOS | [Termini](https://github.com/hudsonkit/Termini) | 首查 SwiftUI 直接嵌入与自有字节流。需核算其 Ghostty 定制补丁、二进制来源及升级负担 |
| iOS / iPadOS | [gterm](https://github.com/madeye/gterm)、[Spectty](https://github.com/ocnc/spectty) | 前者有商店入口、辅助键与外接键盘测试，后者可参考 libghostty-vt、中文预编辑、Metal 按需绘制及 Mosh 恢复。区分传输层与视图的贡献 |
| Android | [Chuchu](https://github.com/jossephus/chuchu) | Compose 终端、修饰键、回滚与鼠标事件。项目仍在发展，先作体验参考 |

最短验收用例：手机上使用真实 Codex/Claude TUI，中文组合输入与中英文混排不重发，Ctrl-C/Esc/Tab 与外接键盘正确。长按选择、跨屏复制、多行粘贴确认可用。输出持续时上翻不被拽到底，进入 vim/tmux 后区分鼠标滚动与历史滚动。键盘开合、旋转和缩放后网格正确。锁屏、切网、重连后接回原 PTY，无旧输入重放。只读分享在执行端拒绝输入、粘贴、鼠标和改变远端尺寸。先判断可嵌入性与功能缺口，不做独立性能横评。

## 第一轮源码核验 · 2026-12-18

已核对下列上游源码，未运行二进制。所有结论只针对所列路径，暂不判定实际误投或平台稳定性。

- **Ghostex v13.7.0** 的 [桌面发送控件](https://github.com/maddada/Ghostex/blob/v13.7.0/apps/desktop/src/app/native_chat/send_control.rs#L125-L141)读取 composer_ready、starting 和 sendBlockedReason。[测试](https://github.com/maddada/Ghostex/blob/v13.7.0/server/src/server/tests/session_chat_agent_gone.rs)覆盖 agentGone 唤醒长轮询。[guarded_write](https://github.com/maddada/Ghostex/blob/v13.7.0/server/src/session_chat_send/guarded_write.rs#L125-L157) 的特定前台进程检查用于 Unix 上缺少输入框识别的 GBot，不能推断所有 CLI 都有该保护。其他路径另有读屏检查。下一项核对普通 Codex 退出后 agentGone 到发送控件的传播与排队消息是否可能跨代。借鉴状态事件和读屏，保留按对话身份投递的要求。
- **归档 Codux f480093b** 的远程终端输入有控制权检查。[桌面宿主](https://github.com/duxweb/codux/blob/f480093bbbb5bdb80eb4d50340e331de250b2fd5/apps/desktop/runtime/src/remote/host/terminal_dispatch.rs#L313-L361)有 inputId 时先回复 accepted，再确保启动并写入，失败另报错。[无头宿主](https://github.com/duxweb/codux/blob/f480093bbbb5bdb80eb4d50340e331de250b2fd5/apps/agent/src/terminals.rs#L984-L1039)等待 driver.write 成功再回复。原始终端输入与智能体消息要分开评估，两种回执都不能用作智能体接收证明。
- **iOS** 优先验证 [Termini f06e2cb1](https://github.com/hudsonkit/Termini/blob/f06e2cb1ecca6053a56ceb647a543b1a06a35588/Sources/Termini/TerminiTerminalController.swift#L44-L69) 的 processRemoteOutput、onTransportWrite、onSizeChange，可直接表达三类字节流操作。Package.swift 声明 iOS 17，核对最低版本、GhosttyKit 定制补丁和视图就绪前 pendingOutputChunks 的积压。尚未验证 Khor 宿主嵌入。
- **Android** [expo-libghostty f53920f2](https://github.com/arcboxlabs/expo-libghostty/blob/f53920f2bc6945706cff21abf21fd55dd333dc87/android/src/main/java/expo/modules/libghostty/GhosttyTerminalView.kt#L39-L50) 内层是 internal Android View，外层 ExpoLibghosttyView 才接 Expo 事件。可作为原生提取候选，JNI、构建脚本及后续补丁成本待核。暂不为该组件引入整套 Expo。

## 首轮列出的后续工作

前两项已完成源码核对，功能验证的建议顺序见[下一轮入口](README.md)。

1. 继续核对 Ghostex 普通会话退出事件和排队路径、Codux 智能体定向输入、两者的许可与构建边界。输出可以整用、可抽取、只参考、排除及证据。
2. 按上面的资源边界筛选现有分享与隔离方案，同时盘点可删除的网络补丁和本地 UI 组件。
3. 仅对书面证据无法排除的高风险问题做小型功能验证，列出可直接删除的现有模块和保留理由。用户决定底座后再做迁移，不把实验当作发布结果。

# 0010 · 固定执行设备与显式借网出口

状态：P3.2 实现中。沿用 [0003](0003-private-device-network.md)、[0004](0004-remote-terminal.md) 与 [0006](0006-explicit-relay.md) 的身份、会话和传输约束。

访问者 A、执行设备 B、出口 C 是三个独立主体。Workbench 保存 A 的身份、B 的资源与代次及可选 C 的资源与代次；这个选择表示意图，不授予权限。恢复必须保持原选择。离线、撤权、代次变化、协议不支持都返回失败，不能换成本机或另一台设备。

文件与终端直接使用选定 B 上的当前权限。文件读取复用 P3.1 源授权，绑定 admission、publication generation、gateway 和有效期；读前后检查权限与文件对象，每块最多 16 KiB。后续分块必须提交原 revision，文件变化要求重新选择。文件路径只在提供者解析；客户端只提供资源号、代次和游标。已有终端仍通过 P2.4 的接口接回原 session/generation，读取不创建宿主，输入不重放。

借网采用已有认证 QUIC 上的新 `khor/routing/1` ALPN，复用 Hyper 的 HTTP/1 解析及 CONNECT upgrade，不复制旧隧道或另造可靠传输。旧 status、catalog、terminal、sharing 协议保持原样。Host 中编排，Network 只增加窄 ALPN 入口，Workbench 不依赖网络运行时。Hyper、hyper-util、http-body-util、bytes 均复用工作区已锁定的成熟依赖；文件安全打开使用 libc 的 NOFOLLOW/NONBLOCK。

B 必须显式授权 A 使用指定路由。C 必须另行明确授权认证 B 为指定 A 执行指定操作；仅允许 B 自用的授权不能用于 A。两段授权均绑定资源、代次、admission、服务 epoch、有效期。C 只连接管理员发布的固定 IP:port，CONNECT authority 必须完全匹配；不接受任意 URL、代理环境变量或调用者指定的解析结果。TCP 可达不构成转授权。未来 P4.4 若增加主机名，需要另行约束授权主机、端口和 C 侧解析结果，不能放宽现有边界。

借网有副作用的请求先持久预留原请求号，再开始连接/执行。回复丢失表达 unknown，核实只能查询同号结果；不得自动重发 HTTP 请求。执行者、出口或授权变化也不能清空已接单记录来重试。存量转发定期复核权限，撤权或到期关闭数据流；半关闭沿用 Tokio 的双向复制语义。关闭访问视图不结束 B 的原终端进程。

验收分三片：固定选择与真实文件读取；显式 B/A 委托的固定目标 CONNECT；三端、恢复与负例实测。每片保留独立可运行命令、实际进程与隔离测试目录。未覆盖平台或通用代理行为不得描述为通过。

撤销条件：越过原身份/代次、静默改投、凭据或路径进入目录、丢回复后业务重发、撤权后存量连接持续使用、无界线程/队列，均阻止合入。撤回 feature 不更改原 PTY 或其它工作区的数据。

跨机仅中继的实测发现 32 KiB 全255正文转成 JSON 十进制数组后超过128 KiB，原5秒请求截止内无法传回，虽然 B 已保存 complete。仅 wire 改为已锁定 base64 0.22 的标准带填充编码，把最大正文降到约44 KiB；不放宽截止、原始大小或重发规则。请求 `x-khor-binary-encoding: base64` 显式协商，响应 `binary_encoding: base64` 自描述。没有请求头的旧CLI仍收原数组，新CLI也接受旧wire；未知编码拒绝。CLI stdout、Rust DTO和journal持久格式继续使用原数组，升级与回滚无需迁移或清空接受记录。

正文授权进一步绑定原 grant id、admission、gateway epoch 与有效期，只持久保存其散列；重新授权不能继承旧正文。journal v2 显式保留旧 highwater，缺原授权证明的 v1 结果拒绝正文。policy 中先保存 journal_version=2，使旧 routing 启动在改 epoch 前拒绝；v2 journal 遗失时同样拒绝，不能重建空记录。回退仍可通过原终端入口接原 PID，借网恢复需支持 v2 的构建。该约束不修改 Node/PTy 协议与数据。

中继三端串联还会把 B→C 冷拨与向 A 传完整结果叠在同一5秒内。保留每次请求原截止，只有 fetch=unknown 时在同一认证连接按原号自动做一次只读 Receipt；只接受完全匹配的 complete，不再发 CONNECT/GET或另拨设备。实际 gate 阻住首次完成回复超过5秒、目标只接一次 GET，原号核实取回32KiB完整正文，证明不是重发。

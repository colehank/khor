# 自己的设备、临时分享和借网

## 产品选择

保留个人设备的根信任。对另一个人只发他需要的那一项，可以是一条 Session，也可以是一台机器。首次使用不要求在 Khor 注册账号。访客用自己的设备密钥连接资源所在机器，主人在原个人网内管理访问。临时分享默认只读，可收回，访客不会出现在主人的设备名单里。

对照 [Sailry 的两种邀请](sailry.md)。它把入口与目标分别记录，手机远程配对可按入口的本地用户操作。Khor 的单会话访客不能继承这类权限。

| 用户想做什么 | 给对方的入口 | 从哪里执行检查 | 默认挡住什么 |
|---|---|---|---|
| 让同事看一个智能体工作 | 一条 Session 的增量消息，默认从分享后开始 | 宿主只导出获准的事件和附件，限制序号和代次 | 历史回填、工具原始参数、文件路径跳转、会话列表、终端输入、审批、借网 |
| 让同事在同一 Session 协作 | 显式开放特定能力，如在隔离会话发消息 | 宿主按本次授权、当前输入目标和动作检查 | 控制原始 Shell、改变运行环境、替主人审批 |
| 让同事用某台机器 | 该机器上的独立工作环境，或某个固定服务 | 主人指定隔离环境、目录、资源和可达网络 | 主人的网络、凭证、其余目录、管理 socket、其他机器、任意端口转发 |
| 把自己的另一台机器加进来 | 原有长期配对 | 现有根签名、设备证书、名单和撤销 | 临时邀请码不得走这条路径 |

**重要边界。** 邀请看一个终端也可能暴露屏幕上的密钥。只分享未来的原始输出无法保证没有历史，重绘、滚屏、恢复快照甚至智能体转述都可能带出过去的内容。首版优先输出结构化消息的允许字段。需要原始终端时清楚说明可见范围，无法生成安全的新起点就从新会话开始。不能任意代替主人发送命令的协作，仅在受控运行环境开放。给完整权限的 Agent 发一句话也可能执行工具。

## 可以直接复用的机制

1. `crates/net/src/trust.rs:1–17` 的根签名证明“这些设备是我的”，继续用于个人设备。现行 `crates/net/src/endpoint.rs:1132–1148`、`crates/node/src/link.rs:12477–12558` 和 `doc_transfer_state/pairing.rs` 已有一次性凭据、签发端计时与配对流程。复用随机数、过期、二维码展示和地址编码，临时邀请用不同类型和兑换分支，不能调用现有 pair 去增加成员。不要给访客复制个人 CRDT 再靠 UI 筛选。
2. 保留 iroh 的设备身份验证、连接、地址发现与中继。用同一 Endpoint 的**独立客人协议入口**，拒绝个人 RPC、更新、借网和转发，通过已认证的 remote_id 识别对方。现有 `endpoint.rs:691–714` 分开了普通、借网和更新三类 ALPN。先验证接入层有没有把所有已握手者写进个人联系人或自动开放其他协议。若做不到隔离或需要隐藏长期设备身份，启用单独的访客 Endpoint 与临时密钥。ALPN 仅分派处理器，[EndpointHooks](https://github.com/n0-computer/iroh/blob/21eba9a79aacee3542db5ca2e820c8414e36f26f/iroh/src/endpoint/hooks.rs#L68-L115)适合粗筛连接，仍须执行端按资源和动作判定。协商临时身份、兑换、发消息与写操作都禁用 0-RTT 重放。
3. 在资源所在机用现有持久化能力存一条授权，至少绑定访客公钥、执行机、资源标识、所属代次、动作、起始位置、有效期和撤销状态。一对一、不转授的产品从这里起步。用独立的邀请兑换期限，原子兑换防并发，默认指定收件设备或让主人比对后确认首次认领。拿到链接即可抢先兑换的模式需明确风险。日志不给出凭据。过期和撤销时停止输出、取消所有关联流及待发送操作，重连和恢复后重新检查，跨重启不续时。执行端时间异常时暂停敏感操作。已完成的动作、已复制的内容无法收回。
4. 把“已撤销”绑定到执行机的确认。管理员与资源机失联时显示撤销待送达，不能承诺立即收回。若产品要求更短离线窗口，用短租期并在无法续期时停止，不强依赖中心账号。分享授权与启动任务分开，撤销不应误杀主人的任务。访客独占环境的到期清理由主人事先选定。
5. **借网继续独立。** `crates/node/src/tunnel.rs:1–21,244–277` 当前为已配对方提供指向 host:port 的长期双向流，`crates/web/src/lib.rs:1–20` 是整网的局域网 Web 入口。二者都不应直接充当访客入口。单服务分享由执行端固定目标和路由，阻断重定向、DNS 变化、代理 CONNECT 和二跳扩大权限。设备离线时不悄悄改走本机出口。

## 技术选型

| 候选 | 可拿走什么 | 为什么首版用或不用 |
|---|---|---|
| [iroh-tickets](https://github.com/n0-computer/iroh-tickets) | 票据编码和交换约定 | Khor 已有 Ticket，可复用编码。资源机另外负责校验权限、到期和撤销。避免再写一套密钥体系 |
| [iroh-rings 0.8.2](https://github.com/rikettsie/iroh-rings/blob/8aab11d70cfb06683709bd2c20c666a9bba98b7b/src/registry.rs#L9-L85) | 已认证设备与资源的组关系、读写删除、成员过期，mem/redb 后端 | 适合多人重复共享同一组资源。单人单会话的临时授权不需要为每个邀请造一个组。多组权限会累加，开放组会令资源公开可读。成员到期不能替代单条授权到期 |
| [RingGate 的请求处理](https://github.com/rikettsie/iroh-rings/blob/8aab11d70cfb06683709bd2c20c666a9bba98b7b/src/protocol/gate.rs#L110-L182) | 从连接读 remote_id，每条流验证资源后交给 Transfer | has_permission 与 can_access 任一路放行。长流交给 Transfer 后仍需 Khor 处理撤销和截止。Delete 在这里指解除资源关联，不能拿来代表“结束 Session”。先不接整套 Gate |
| [Biscuit](https://www.biscuitsec.org/) 与 [Rust 实现](https://github.com/eclipse-biscuit/biscuit-rust) | 需要第三方离线验证、逐级收窄和转授时的令牌 | 目前只有执行机一个决定方。转授未在目标中，在线断流和撤销仍要做，暂缓 |
| [Upterm](https://github.com/owenthereal/upterm/blob/master/docs/upterm_host.md)、[Zeco](https://github.com/julianbuettner/zeco)、[p2pmux](https://github.com/pelazas/p2pmux) | 单终端邀请、只读、持有控制权和断开 | Upterm 的 SSH 只读与授权密钥适合独立终端临时协助。Zeco 依赖同版 Zellij。p2pmux 明确是互相信任的共享 Shell。都不能直接表达原生智能体的消息、审批和历史权限 |
| [Wispers Access](https://github.com/s-te-ch/wispers-access)、[Tailscale 单机分享](https://tailscale.com/docs/features/sharing) | 一个服务或一台设备的邀请体验 | 参考资源范围、接受和收回。前者适合分享 Web 服务，后者采用另一套网络身份。都不覆盖 Khor 单会话权限 |
| [Docker Rootless](https://docs.docker.com/engine/security/rootless/)、[只读挂载](https://docs.docker.com/engine/storage/bind-mounts/)、[网络隔离](https://docs.docker.com/engine/network/drivers/none/)、[gVisor](https://gvisor.dev/docs/architecture_guide/security/) | 隔离进程、文件和网络，复用已有容器与 VM | 继承 `docs/CONNECT.md:92–100`。Linux 有运行时的机器先做，独立访客节点或受限代理，网络默认拒绝、按需打开。禁用特权模式、宿主控制 socket 和敏感挂载。对不可信代码优先更强隔离或 VM。其他平台缺可用隔离时只提供明确可行的范围 |

## 从 awesome-iroh 筛出来的网络复用项

[项目清单](https://github.com/n0-computer/awesome-iroh)用于发现，具体能力需看各个项目。优先级按能删掉的长期工作排序。

- **大文件只试一个切口。** [iroh-blobs](https://docs.iroh.computer/protocols/blobs)用于内容稳定、可哈希的分片和断点续传。适合快照或附件。原地修改文件、目录、权限和冲突语义继续留在工作区层。[0.105.0 自述](https://docs.rs/iroh-blobs/0.105.0/iroh_blobs/)仍有生产成熟度提醒，先验证磁盘额外复制、取消清理、重启续传和私有内容授权。不能把知道 hash 当成有权下载。
- **不重新发明 RPC 和发现。** [irpc](https://github.com/n0-computer/irpc) 用于新协议或明确能删除两套编解码的情况，先试一个订阅和一个取消请求，不批量重写既有 RPC。[imsg](https://github.com/n0-computer/imsg)、[iroh-http](https://github.com/changesbyjames/iroh-http) 分别侧重消息流和请求响应。已有成熟流时不叠加。按主题找人的 [iroh-lighthouse](https://github.com/Jezza/iroh-lighthouse)、[iroh-gossip](https://github.com/n0-computer/iroh-gossip) 和 [iroh-docs](https://github.com/n0-computer/iroh-docs) 不能单凭功能重叠就替代设备名单、Loro 既有历史或访客撤销。
- **不要为通用端口转发重做借网。** [dumbpipe](https://github.com/n0-computer/dumbpipe)、[pai-sho](https://github.com/cablehead/pai-sho)、[iroh-ssh](https://github.com/rustonbsd/iroh-ssh) 可直接用于运维临时管道、固定端口和 SSH。[koh](https://github.com/gold-silver-copper/koh) 参考弱网 Shell。Khor 的借网还需要按浏览窗口或 Session 指定出口、对端授权、停滞恢复与半关闭，Peer Relay 还须在中间机转发端到端密文。先保留已有应用能力，传输层减负详见[补丁审计](network.md)。

## 最小否决测试

主人 A，执行机 B，访客 C，旁观设备 D。只用测试身份、合成数据及隔离环境。测试与产品实现分开。

1. 正确邀请仅打开 B 的 S1，C 既拿不到 A 和其他机器，也拿不到 S2、共享起点以前的消息、隐藏工具参数和原始同步文档。替换资源、游标、路径、导出、连接协议或猜测 ID 都拒绝。
2. C 与 D 同时兑换，只有指定者成功。邀请码再次使用、过期或取消后使用都失败。伪造设备名不能替换连接公钥。临时凭据不能添加成员。
3. 只读客户端发送键盘、粘贴、IME、鼠标、resize、终端自动回包、文件、审批、借网及转发，执行端均无副作用。重放内容不触发剪贴板、设备查询回复或外部链接。
4. 已打开的流上撤销、到期和宿主换代都停止后续数据与未执行操作。丢 ACK 后重连不能重复输入。A 离线时明确标记未送达，B 重启不延长。两个并行授权只撤一条时显示其余有效范围。
5. 受限环境不能访问主人的 SSH agent、云密钥、网络、宿主文件或容器管理接口。只给固定 Web 服务的邀请不能变成任意代理。没有可靠隔离就不开放代执行。

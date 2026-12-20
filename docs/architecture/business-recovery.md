# P2.4 业务恢复（首批）

显式 `auto_direct_relay` 复用固定 iroh 1.7.0 的原生直连与已配置 Relay。默认私有直连、严格 `relay_only` 保持原语义，不使用公共发现或第二个同身份 Relay 注册。配置与 CLI 见[自建 Relay](self-hosted-relay.md)。

## 请求与权限

新终端网关的 Attach 返回 `recovery_version:1`。只有 auto 客户端协商后，后续请求带 `progress:true`。默认模式和旧客户端仍读写原 JSON。auto status 显式请求 `status/progress/1`，旧 `status` 的请求和回复不变。旧网关不支持该操作时明确失败，不猜测业务成功。

进度采用四字节大端长度封装。零长度只表示原业务流可以传输，最后一个非零长度帧才包含原业务回复，随后 FIN。首个空帧延迟 200ms，快请求没有额外心跳。最多 25 个空帧、100 字节，最终终端回复不超过 128KiB，status 不超过 1KiB。进度不续期，不表示执行成功，也不携带资源或授权信息。慢身份/授权读取也可发空帧，业务接纳和受保护结果仍核对当前身份、配对、grant、会话代次及写者。

一笔操作的预检、open、write、read、探测、复拨及补读共享原五秒截止。只有原请求流无新数据、确有 STREAM 发出及有界新 TLS 观察后，才考虑当前连接失答。探测占端点最多两个并发名额，设备锁不等待，同笔最多三次。窗口 250–750ms，单次慢处理、明确拒绝或忙回复不是路径失效。高 RTT 超过观察窗口时证据不足，保留有界失败，不强行切路。

恢复只关闭已判定失答的连接，等待 iroh 公布其 PathList 结束，再从同一主 Endpoint 复拨。保留主 socket 和其他设备连接。新连接的 TLS 身份、当前配对、原 grant 与会话代次均重新核对。写者使用网关内存中的随机 epoch 比对接管，显式接管、detach、撤权重授或网关重启均不能被旧恢复覆盖。

只读 Read、WriteReady 和原 ID 的 Receipt 可以在原截止内补一次。Input 从不重发，失答后只能查原 ID 的 Receipt。已接纳副作用可能已经发生，`unknown` 仍表示未知。原 ID 与必要状态应由调用者保存，不能为此落盘终端明文或口令。Detach、Attach、明确关闭/拒绝不触发自动业务恢复。既有 30 秒空闲、300 秒连接和 wire 配额保留。

## 当前证据与边界

基线 `2794c4bb1` 的独立重复验证显示 Relay→Direct 也有失败，Direct→Relay 三次失败。最小原生实验已确认，同一 Endpoint 清除单条失效连接后可以经 Relay 收到实际载荷，单纯新 TLS 成功不作业务通过。

首批开发构建的真实 QUIC/PTY 双向各三次通过，Relay→Direct 112–213ms，Direct→Relay 575–647ms。核对原 Shell、已接纳输入一次及原 ID 回执，Relay 控制 Pong 保持而业务数据确实停滞。自动测试入口为 [tests/recovery/verify.py](../../tests/recovery/verify.py)。这不是公网或切网整体通过。慢处理、最终回程失答、授权竞态、同 Endpoint 多节点与原门禁仍在补充独立回归，完成后再给出完整验收结论。

已知暂态中，auto 的全部路径仍须属于 IP 或唯一配置 Relay，允许 iroh 原生换路时短暂无 selected。空路径、未知设施和多个 selected 仍拒绝，严格 `relay_only` 保持恰一个 selected。

冷 CLI 仍须建立 Endpoint 和注册 Relay。一次跨机观察中，严格 Relay 冷启动绑定约 2.23–2.29 秒，业务往返约 390–491ms。未来 Workbench 应复用常驻 Endpoint，本批不扩大生命周期或取消预算。

## 单向故障的阻断与接口评估

`d831e94a4` 的独立重复样本在双向屏蔽或只屏蔽控制端UDP时能够切换，但只屏蔽执行端UDP的IPv4、IPv6样本均未恢复。原Shell和一次输入仍保留，控制Pong和备用Relay收到包都不能抵消原Read没有业务回复。这是尚未解决的阻断，前面的双向通过不代表此项通过。

固定iroh 1.7.0的 `src/socket/remote_map/remote_state.rs::State::handle_msg_send_datagram` 在已有selected_path时把新握手发往该路径。仅清理调用方旧连接，不能保证执行方仍活着的旧连接和按设备共享的选路状态已经清除。即便新TLS偶尔成功，也必须继续验证原业务及后续流控。

已核对的公开入口有以下限制。

- `Connection::paths`、`PathList`和`Path`提供状态观察，`src/socket/remote_map/remote_state/path_watcher.rs::Path`没有关闭或改变路径的公开方法。
- noq 1.7.0 `SendStream::set_affinity(Sticky)`只约束STREAM。隔离原生实验已经看到备用Relay承载真实载荷，但后续流在MAX_STREAMS等控制帧仍走失效路径时停住。不能增加并发流额度掩盖它，也不能把一次载荷通过记作可靠修复。
- `PathSelector`受unstable-custom-transports控制，调用点是连接登记与路径Established/Abandoned。它没有公开的按设备重新选择触发器，不能用它假定原握手已经成功。尚未为此新增feature或复制默认选路器。
- `Endpoint::network_change`请求网卡重新检查，不能当作指定设备的路径失效通知。第二个同身份Relay注册会影响原注册，不能以此修复一条业务流。

最小上游方向是由拥有RemoteState的actor接收指定设备、当前连接和路径的失效报告，核对仍属同一个网络路径，并通过原生noq路径关闭和选择逻辑处理该设备各连接上的失效路径。这样可保留QUIC连接、其他会话和传输偏移，控制帧与业务帧一起交给原生备用路。初步预计涉及Endpoint入口、actor消息、RemoteState和测试约四处，约80～120行实现，另计正反测试。尚未引入fork、vendor或上游源码补丁。真正接入前仍须验证并发、备用路同时失效、旧主路恢复、其他会话、授权及总期限，不把接口设计当作通过。

## Relay冷注册另行观察

严格Relay的新进程可能在尚未接入PTY前返回 `network ready deadline at relay_registration: no_connected_relay_observed`。独立真机样本中新新与混合版本首轮成功后均出现过此类结果。它属于冷启动注册状态，不能归因为单向UDP丢失，也不能由控制器续期掩盖。必须分别记录注册阶段、当时原生Relay状态与原总截止，不把普通HTTPS探针或一次成功注册当作持续可用。真实基础设施复验由独立验收记录补充，本分支不改变公共设施或默认策略。

# P2.4 业务恢复（研究中）

目标是在网络载体失效时继续使用同一条终端，保留 Shell、输入结果和授权边界。本分支正在接入单包恢复候选，尚未完成全部 P2.4。独立实机仍有一条恢复边界早退，必须保留并解决，不能用其他通过项抵消。

显式 `auto_direct_relay` 复用固定 iroh 1.7.0 的原生直连与已配置 Relay。默认私有直连、严格 `relay_only` 保持原语义，不使用公共发现或第二个同身份 Relay 注册。配置与 CLI 见[自建 Relay](self-hosted-relay.md)。

## 当前候选

候选保留原 QUIC 连接和原业务流。固定 iroh 1.7.0 的三文件扩展负责有界备用验证和只针对原连接的路径反馈，Noq、密码实现及原生容量不变。实际源码、标准包字节清单、许可和可逆补丁见[单包来源](evidence/p24/README.md)。path crate 已接入共用 registry 镜像和正反字节校验，主图及上游镜像公告门已在开发环境通过，独立实机红例解决前不进入正式验收。

备用尚未建立时，消费者在原五秒内最多准备五次，每次不超过 750ms，预留 500ms 处理原响应。准备和 TLS 观察共用端点两个并发名额，不排队。原请求持续被轮询，最多两次带原 RX 快照的路径反馈。没有已验证备用仍拒绝，拒绝不代表业务失败。任何原回复都在交给调用方前重新核对当前权限，不延长授权或请求期限，不重发输入。

当前协议开发构建通过 37 项 Host/Network 测试、30 项双栈真实 PTY 故障用例，以及 peer/route 两入口各 500 批输入、35 秒空闲和 310 秒续期。另有 16 次恢复边界重复用例通过。它们是合成夹具实证，不代替独立跨机验收。独立实机 v13 单轮为 23/24，失败一组已切到 Relay，在 UDP 恢复附近第二次反馈后非 deadline 早退，原 PTY 和输入一次保持。四组五连断通过，其中一笔读耗时接近五秒。固定错误分类诊断正在定位此红例，见[开发记录](evidence/p24/recovery-development.json)。

旧 7d 实验包的 128 条应用上限不能用来证明当前长期控制器。当前控制器没有取消额度，而是沿用 [ADR 0012](../decisions/0012-controller-lease.md) 的授权续期与分段预算。Peer Relay、SSH、借网及移动端能耗仍是后续独立验收，路由 HTTP 流也不能自动套用终端进度帧的结论。

## 首批协议与权限边界

新终端网关的 Attach 返回 `recovery_version:1`。只有 auto 客户端协商后，后续请求带 `progress:true`。默认模式和旧客户端仍读写原 JSON。auto status 显式请求 `status/progress/1`，旧 `status` 的请求和回复不变。旧网关不支持该操作时明确失败，不猜测业务成功。

进度采用四字节大端长度封装。零长度只表示原业务流可以传输，最后一个非零长度帧才包含原业务回复，随后 FIN。首个空帧延迟 200ms，快请求没有额外心跳。最多 25 个空帧、100 字节，最终终端回复不超过 128KiB，status 不超过 1KiB。进度不续期，不表示执行成功，也不携带资源或授权信息。慢身份/授权读取也可发空帧，业务接纳和受保护结果仍核对当前身份、配对、grant、会话代次及写者。

一笔操作的预检、open、write、read、探测、复拨及补读共享原五秒截止。只有原请求流无新数据、确有 STREAM 发出及有界新 TLS 观察后，才考虑当前连接失答。探测占端点最多两个并发名额，设备锁不等待，同笔最多三次。窗口 250–750ms，单次慢处理、明确拒绝或忙回复不是路径失效。高 RTT 超过观察窗口时证据不足，保留有界失败，不强行切路。

首批草案曾关闭失答连接后从同一主 Endpoint 复拨，它在单向故障和流控负例中不能可靠恢复，只保留为固定对照。后述原型保留原 QUIC 连接和原业务流。需要恢复写视图时仍核对 TLS 身份、当前配对、原 grant、会话代次及网关随机 epoch，显式接管、detach、撤权重授或网关重启均不能被旧恢复覆盖。

若上层必须重建连接，只有无副作用的 Read、WriteReady 和原 ID 的 Receipt 可以在原截止内补一次。Input 从不重发，失答后只能查原 ID 的 Receipt。已接纳副作用可能已经发生，`unknown` 仍表示未知。原 ID 与必要状态应由调用者保存，不能为此落盘终端明文或口令。Detach、Attach、明确关闭/拒绝不触发自动业务恢复。主线控制器续期见 [ADR 0012](../decisions/0012-controller-lease.md)。续期、恢复和流量分段不能复活过期视图，恢复沿用原写视图到期时间。

## 当前证据与边界

基线 `2794c4bb1` 的独立重复验证显示 Relay→Direct 也有失败，Direct→Relay 三次失败。最小原生实验已确认，同一 Endpoint 清除单条失效连接后可以经 Relay 收到实际载荷，单纯新 TLS 成功不作业务通过。

首批开发构建的真实 QUIC/PTY 双向各三次通过，Relay→Direct 112–213ms，Direct→Relay 575–647ms。核对原 Shell、已接纳输入一次及原 ID 回执，Relay 控制 Pong 保持而业务数据确实停滞。自动测试入口为 [tests/recovery/verify.py](../../tests/recovery/verify.py)。这不是公网或切网整体通过。慢处理、最终回程失答、授权竞态、同 Endpoint 多节点与原门禁仍在补充独立回归，完成后再给出完整验收结论。

已知暂态中，auto 的全部路径仍须属于 IP 或唯一配置 Relay，允许 iroh 原生换路时短暂无 selected。空路径、未知设施和多个 selected 仍拒绝，严格 `relay_only` 保持恰一个 selected。

冷 CLI 仍须建立 Endpoint 和注册 Relay。一次跨机观察中，严格 Relay 冷启动绑定约 2.23–2.29 秒，业务往返约 390–491ms。未来 Workbench 应复用常驻 Endpoint，本批不扩大生命周期或取消预算。

## 单向故障的阻断与接口评估

`d831e94a4` 的独立重复样本在双向屏蔽或只屏蔽控制端UDP时能够切换，但只屏蔽执行端UDP的IPv4、IPv6样本均未恢复。原Shell和一次输入仍保留，控制Pong和备用Relay收到包都不能抵消原Read没有业务回复。这是当时的阻断。后述隔离原型已补上单向故障和未建备用负例，但尚未接入本分支产品，前面的双向通过不代表完整验收。

固定iroh 1.7.0的 `src/socket/remote_map/remote_state.rs::State::handle_msg_send_datagram` 在已有selected_path时把新握手发往该路径。仅清理调用方旧连接，不能保证执行方仍活着的旧连接和按设备共享的选路状态已经清除。即便新TLS偶尔成功，也必须继续验证原业务及后续流控。

已核对的公开入口有以下限制。

- `Connection::paths`、`PathList`和`Path`提供状态观察，`src/socket/remote_map/remote_state/path_watcher.rs::Path`没有关闭或改变路径的公开方法。
- noq 1.7.0 `SendStream::set_affinity(Sticky)`只约束STREAM。隔离原生实验已经看到备用Relay承载真实载荷，但后续流在MAX_STREAMS等控制帧仍走失效路径时停住。不能增加并发流额度掩盖它，也不能把一次载荷通过记作可靠修复。
- `PathSelector`受unstable-custom-transports控制，调用点是连接登记与路径Established/Abandoned。它没有公开的按设备重新选择触发器，不能用它假定原握手已经成功。尚未为此新增feature或复制默认选路器。
- `Endpoint::network_change`请求网卡重新检查，不能当作指定设备的路径失效通知。第二个同身份Relay注册会影响原注册，不能以此修复一条业务流。

隔离原型由持有 RemoteState 的 actor 接收指定设备、原弱连接句柄和路径的失答报告。只影响这条连接，不按设备迁移其他连接。原生 QUIC 负责路径关闭、重传及流控，原连接和原业务流继续运行。最初 80～120 行的估计不再适用，候选准备、代次、取消、再探与重复路径回收均需要明确状态和负例。下面记录实际维护范围。

## Relay冷注册另行观察

严格Relay的新进程可能在尚未接入PTY前返回 `network ready deadline at relay_registration: no_connected_relay_observed`。独立真机样本中新新与混合版本首轮成功后均出现过此类结果。它属于冷启动注册状态，不能归因为单向UDP丢失，也不能由控制器续期掩盖。必须分别记录注册阶段、当时原生Relay状态与原总截止，不把普通HTTPS探针或一次成功注册当作持续可用。真实基础设施复验由独立验收记录补充，本分支不改变公共设施或默认策略。

## 隔离原型与维护方案

`prepare-v10` 固定消费者基线 `7d612a5a181353fc37aa442d3f1e00097c273341`。标准 iroh 1.7.0 原包 SHA256 为 `1a77268a1eee8cc08d4379f5ec1fb141ed801e8d3b002cd2eaa339505dcb0359`，只改 `src/endpoint.rs`、`src/socket.rs`、`src/socket/remote_map/remote_state.rs`。其余 84 文件与原包一致。没有修改 noq、密码实现或原生配额，没有第二个同身份 Relay 注册。它与包含后续协议的主线同步检查点不是同一份产品候选。

在原业务停滞后，先为原连接准备已知的相反承载，最多 1.5 秒、两个已知候选、每连接一个待处理准备。已有验证可以复用，未完成的旧验证不能占满总期限。只有当前弱句柄、设备、连接代次和候选事件匹配才完成准备。随后仍核对当前权限、原 STREAM 发送基线与新 RX，再提交最多 500ms 的失答报告。所有阶段共用原五秒截止，原业务持续被轮询。新握手和原生路径状态均不当作业务成功。

重复准备的双栈负例在 Relay 数据被丢弃时连续调用 32 次。原生只分配前 7 个路径名额，随后 25 次拒绝，健康原直连继续收到回复。放开数据后，v9 留下 7 条重复 Relay 路径，实际断言失败。v10 仅跟踪准备产生的每连接最多 8 个路径 ID，完全相同的 FourTuple 另有已验证路径时才关闭后验证的重复路径。保留先验证成功者，不合并不同本地接口。双栈均只保留一条 Relay 和一条 IP，另一条同设备连接及另一设备的原连接、原 IP 路径与实际回复继续有效。未完成验证仍由原生容量及超时约束，取消调用不表示底层验证立即关闭。

本轮隔离开发构建通过 22 组真实 PTY 夹具与 9 组原生/授权夹具。范围包含双栈单向丢 UDP、无已建备用的早期故障、主路回切、备用再次失效、慢处理与高 RTT、最终回程失答、两路失效时保持未知且不重放输入，以及同连接健康流、同设备另一连接、另一设备。回复与撤权同时就绪的三条路径统一在原截止内事后核权。这里只记录合成夹具结果，不把它们当作公网或完整 Trust 真机通过。

仍有保守边界。同连接另一条业务流持续进展时，不能仅凭单条流的软件停滞断言路径失效，当前等原期限并保留未知结果。open/write 本地容量等待有总截止，不能当作失效证据。原地址按约 1/3/7 秒最多再探三次，覆盖状态 15 秒后结束，第三次 STREAM 统计可能含重传，包与字节成本仍须量化。重复反馈、CID 回收和协议更新后的集成还需独立复验。严格 Relay 空闲时的无效 NAT 重试另作一笔处理。

建议的正式分发只维护一个标准 iroh 包及上述三文件补丁，保留 `MIT OR Apache-2.0` 许可及 Tailscale 衍生部分的 `LICENSE-BSD3` 告知，许可全文与来源见[固定记录](evidence/p24/licenses/sources.json)。用固定原包哈希、87 文件清单和小补丁做离线正反校验，反向应用后不得有缺失、额外或变动文件。第三方包排除在 workspace 成员之外，保持现有默认 feature、其余锁内版本及轻量角色边界，CI 显式执行启用 p2p 的路径。公开材料仅用合成夹具。版本变化、补丁变化和许可来源需要重新审查。

固定独立 git 提交仍需额外仓库和取源，现有原生公开 API 又不足以按连接处理指定失效路径，Sticky 也无法承载控制帧。标准单包方案因此更易离线复现，但在审查通过前不设为产品依赖。后续上游覆盖时，须通过同条件故障、并发、授权、未知输入和成本对照，再移除此补丁。


## Single-origin NativeAuto transport observation

The retained G6 namespace samples `ndual37`/`nmon37` distinguish a native path
prerequisite from recovery. Native iroh deliberately closes redundant IP paths;
a simultaneous dual-family snapshot does not establish two persistent backups.
The separate monitored single-origin cases retained Relay, one original stream
and the original five-second request. Two cases still timed out with
`read_unacknowledged`, `probe=unavailable`, one observation and no path report;
server receive counts stayed at the completed warm-up count. The successful
opposite-direction sample remains mixed/unknown carrier evidence, not proof
inferred from a selected path.

The earlier pool increment `ffbccd57a` explicitly preserved non-pool probe
eligibility. Its helper accepted NativeAuto only for a configured pool, leaving
legal single-origin NativeAuto without a transport hint. This was an incremental
scope boundary, not evidence that a same-origin authenticated transport probe is
unsafe. On that route the observation returned unavailable, preventing a guarded
path report and leaving the original stream waiting until its unchanged deadline.
`read_unacknowledged` means sender completion had not been observed; stage2 still
permits preparation/probing and is not a requirement to await an ACK first.

Single-origin automatic native observations now use the same explicit approved
Relay hint builder and existing Endpoint, ALPN, TLS identity verification,
capacity limit, observation window and original absolute deadline as pool
observations. They carry no business payload and do not redial/replay the pending
request. A single-origin observation cannot add Relay hints for a legacy isolated
owner (`include_relays=false`). Strict Relay-only, direct and explicit-IP policies
retain their previous eligibility. No discovery provider, extra origin, policy
conversion, native path-selection/old-path guard or vendor change is introduced.

Like pools, a native single-origin probe releases the shared device lock before
its bounded network await. It checks route retirement before starting, then
reacquires without waiting and rejects closure, changed route/address/generation,
or a busy device afterward. These are transport observations only; application
identity, permissions, version and receipt guarantees remain their existing
independent checks. Cancellation releases the local guard/permit as before.

Independent red control: commit `da42dcf17`, then the separate green increment:

```sh
cargo test --locked --offline -p khor-network --features p2p --lib single_native_auto_transport_probe_uses_only_the_authorized_origin
cargo test --locked --offline -p khor-network --features p2p --lib single_native_probe_releases_device_lock_and_cancellation_reclaims_it
cargo test --locked --offline -p khor-network --features p2p --lib
cargo test --locked --offline -p khor-network --features peer-relay --lib
```

Retain and rerun the three `monitor-*` namespace cases from
`tests/network/ADDRESS_CHANGE.md` using a newly built lib-test executable; do not
replace the earlier failures. Eligibility/lock controls alone do not prove live
recovery, target-family delivery, Host grant/PTY continuity or a universal five-
second restoration bound. If the native report/alternate path still fails, keep
that strict result and diagnose it separately without relaxing the business gate.

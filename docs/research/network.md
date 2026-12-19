# 从网络补丁里先减什么

Khor 基线 `99875be2a`，2026-12-18。以下是源码与发布包对照。未修改代码、服务、线上 Relay 或设备，也没有把版本差异当成实机结果。文中 Khor 路径均指这次固定提交。

另核对了 [Sailry 的网络切换](sailry.md)。它能保护替换后的新连接，换路后清除旧 RTT。建议把迟到的旧探测与仍经中继的活动流列为回归用例。

## 先做两个可以单独回滚的替换

1. **Apple UDP 源地址。** 本地 `vendor/noq-udp` 的两处 Rust 改动都在 Darwin IPv4 发送端。1.7.0 的[快速发送](https://github.com/n0-computer/noq/blob/192aa482b8f4cdbf39f97b757cebb6b4a787f023/noq-udp/src/apple_fast.rs#L105-L119)和[普通发送](https://github.com/n0-computer/noq/blob/192aa482b8f4cdbf39f97b757cebb6b4a787f023/noq-udp/src/unix.rs#L684-L705)都已用 `IP_PKTINFO`、零 ifindex 和 `ipi_spec_dst`。旧快速发送分支有 `encode_src_ip`，新版的控制流有变化。先在同一套兼容的 noq 依赖中去掉这份覆盖，检查锁文件实际来源，在通配、显式绑定、双网卡加 TUN、IPv6、iOS 前后台和 5G 换 Wi-Fi 下核对实际源地址与首个应用回包。通过后删目录及根补丁项。不要把该项外推成对所有 Relay 卡顿的修复。
2. **Loro 版本向量。** `vendor/loro-internal/src/version.rs` 只改了一处，避免合并已覆盖的计数器时写时复制。上游 1.21.1 的 [extend_peer 和 extend_to_include_vv](https://github.com/loro-dev/loro/blob/b78f10c7ffbf6f54bdb52d281a7320048eec91cd/crates/loro-internal/src/version.rs#L708-L779)已先读后写，内部容器也有变化。按 Loro 对外依赖整组验证旧快照读取、两端增量合并、重复合并、异常计数归一化、离线重连及历史长文档，成功后撤掉这份本地库。它解决的是一个复制来源，整机内存问题仍需分别看宿主、历史驻留和渲染。

两项可以分开做。所谓删掉两份本地库，是免去以后搬运两棵上游源码树，直接去掉的本地增量只合计 19 行新增、11 行删除。真正重的维护仍在路径调度。

## 本地维护清单

按根 `[patch.crates-io]`、`Cargo.lock` 和发布包逐项对应。对照版本是本轮取样，不要求所有依赖一并更新。[逐文件证据及 SHA-256](patches.json) 记录了 9 个包、56 个变动文件。计数仅含 `src/**/*.rs`，用 Git Myers 行差，含测试、注释、格式和新增文件，排除清单和独立 tests。加减行数不能当作运行时代码量、可删除行数或性能收益。

| 本地包 | 基线 → 对照 | 文件 | 增 / 删 | 处置 |
|---|---|---:|---:|---|
| iroh | 1.5.0 → 1.7.0 | 21 | 6924 / 422 | 拆分队列、路径测量、可观测性和移动恢复，逐组退 |
| noq-proto | 1.5.0 → 1.7.0 | 14 | 1237 / 22 | 与 iroh 的新鲜度、备用与 ACK 语义配套验证 |
| noq-udp | 1.5.0 → 1.7.0 | 2 | 11 / 5 | 首批退补丁 |
| iroh-mdns-address-lookup | 0.6.1 → 同版 | 1 | 43 / 13 | 已经用上游发现服务。只剩收到重复广播时先比较 ID 再解码等改动，优先提交上游 |
| loro-internal | 1.16.2 → 1.21.1 | 1 | 8 / 6 | 首批退补丁 |
| agent-client-protocol | 3.5.0 → 5.9.0 | 9 | 361 / 60 | 有跨大版本变化，保留入口端流控语义 |
| portable-pty | 0.9.0 → 同版 | 2 | 15 / 3 | 无控制台父进程启动 Windows ConPTY 的回归仍需保住。客户端换终端视图不改变此项 |
| tiny_http | 0.12.0 → 同版 | 2 | 142 / 4 | 回收与读取资源预留。先看调用端能否整体并入现有 HTTP 栈 |
| patchbay | 0.8.0 → 同版 | 4 | 24 / 5 | Linux Netlab 用的双栈测试能力，独立于用户端依赖 |

## iroh 的分界

- **直接用上游。** `crates/net/src/endpoint.rs:685–790` 已配置 iroh mDNS、Pkarr、DNS、RelayMap 和地址过滤。直接地址、Relay、QAD 观测与 NAT 穿透继续交给 iroh。Khor 只选用户允许的服务、哪些地址可以发布、是否接受对端中继及如何信任自定义配置。已有 `configuration.rs` 中的 NetworkPolicy、Profile、SignedProfile 可沿用。QAD 提供外部地址等观测，寻址回答去哪里找设备，Relay 传输业务，三者权限可以分别关闭。上游 [Endpoint](https://github.com/n0-computer/iroh/blob/21eba9a79aacee3542db5ca2e820c8414e36f26f/iroh/src/endpoint.rs) 已提供 network_change、watch_addr、home_relay_status、net_report、insert_relay 和 remove_relay。
- **优先试退中继的重复防护。** [iroh 1.6.0](https://github.com/n0-computer/iroh/releases/tag/v1.6.0) 处理满队列、从表中删除当前中继等情形。[1.7.0 发送实现](https://github.com/n0-computer/iroh/blob/21eba9a79aacee3542db5ca2e820c8414e36f26f/iroh/src/socket/transports/relay/actor.rs#L1264-L1292)对满队列采取丢包，避免拖住别的 Relay。用一个 Relay 堵塞、第二个健康的用例验证，再决定还要不要本地队列容量调整及等待处理。不要从该变化推断同一个连接的业务数据停滞会自动恢复。
- **仍有实际调用方。** `crates/node/src/link.rs:14707,14758` 与 `tunnel.rs:433–440` 使用按需健康比较，`directory_timing.rs:148` 依赖发送观测。控制 Pong 正常、单向业务无 ACK、别的连接仍活跃是不同情况。避免每次慢都拆共享 socket，也避免只换逻辑拨号仍落回旧通道。等上游有等价行为或原版通过下面的故障用例，再删对应改动。只有诊断用途的接口优先改用上游事件和应用请求时钟。
- **速度和稳定性策略可以留在 Khor。** `crates/net/src/carry.rs:1–25,600–669` 已经使用 iroh 自定义传输和 RoadOrder，在直连、公共/自建 Relay、Peer Relay 和 SSH 承载间比较实际可用性与切换收益。上游 [PathSelector](https://github.com/n0-computer/iroh/blob/21eba9a79aacee3542db5ca2e820c8414e36f26f/iroh/src/socket/remote_map/remote_state.rs#L1329-L1509)提供 current、paths、stats、set，受 [unstable-custom-transports](https://github.com/n0-computer/iroh/blob/21eba9a79aacee3542db5ca2e820c8414e36f26f/iroh/src/endpoint.rs#L900-L913) 控制，缺本地 set_backup。上游 [PathStats](https://github.com/n0-computer/noq/blob/192aa482b8f4cdbf39f97b757cebb6b4a787f023/noq-proto/src/connection/stats.rs#L213-L284) 与按路径的实际 ACK 样本计数、发送及到达时刻不同。读取旧 RTT 的时间不能代替新包的确认时间。优先向上游提小接口，减少在 remote_state.rs 中常驻的应用策略。直接拔掉两套 patch 会缺调用接口。
- **兼容性。** [中继协议最低版本选项](https://github.com/n0-computer/iroh/blob/21eba9a79aacee3542db5ca2e820c8414e36f26f/iroh/src/endpoint.rs#L590-L616)说明 V3 把握手绑定到 URL，需要配置过对外 URL 的 1.6+ Relay。客户端升级后强制 V3 可能排除用户旧自建节点或对端家中继。先查服务版本和配置、确认协商结果、再提供严格模式及明确的错误。这里没有查线上节点。
- **ACP 入口。** 5.9.0 的[输入搬运](https://github.com/agentclientprotocol/rust-sdk/blob/ba6ead7e57b622fa7bc8ceb07c9c7a93dec3ddd0/src/agent-client-protocol/src/jsonrpc/transport_actor.rs#L259-L284)仍向 unbounded 通道送帧。Khor 本地额度随物理帧经过中间适配和克隆，直到派发或丢弃才释放。要同时验证慢消费者、大历史、单超大帧独占、取消和解析失败归还额度。总历史截断和仅在末端限流都无法保证这个边界。优先争取上游接受按字节背压或公开持有帧的接口。

## 用既有测试决定是否真能删除

| 一次只改变这一项 | 观察到什么才算通过 |
|---|---|
| 原版发送队列 | 一个中继队列满时，另一个仍能完成实际请求。允许丢弃过时数据报，内存和等待有界 |
| 原版健康检查 | 保留 Pong，分别丢单向和双向业务包。目录、创建 Session、文件分片、终端、正常和半关闭借网都能恢复，其他健康连接不被重复重置 |
| 原版选路和 ACK | 重复 RTT 仍分得出新样本，迁移前的迟到包不计入恢复，备用路经过新往返确认，既测快直连也测慢直连和更快的 Peer Relay，用户关闭转发时无该路径 |
| 发现与换网 | 私有自建模式不回退到公共服务。IPv4/IPv6、NAT64、TUN、多网卡、前后台和更换网络后撤回旧地址，不把已撤销设备重新信任 |
| 上游诊断替代 | 仍能分开用户等待、申请流、发出、确认和收到业务回复，日志无消息内容。只有探针缺失时单独降级诊断 |

可复用 `crates/node/src/link/dial_budget/relay_no_ack.rs`、`crates/net/tests/{carry,pkarr,qad_home}.rs`、`crates/cli/tests/relay_https.rs`、`vendor/noq-proto/src/connection/` 内的回归与 `docs/net-optimization/ACCEPTANCE.md`。先把会随 vendor 消失的关键断言迁到可独立复跑的位置。每轮比较一个行为和原版，保留原始失败复现。编译成功后还要重放对应生产故障，才能移除防护。

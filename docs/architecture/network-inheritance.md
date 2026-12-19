# P2.0 · 网络能力继承审计

本文固定P2.0审计起点。后续已接入的私有身份与直连状态请求、准确候选和独立双机结果见[P2.1设备连接](device-network.md)，不改变下列旧优化的逐项验收边界。

2026-12-19。重建后应保住已有体验。换网或中继失效后继续使用原终端，下载时仍能打开目录和打字，临时分享到期后确实失去写入权。**先继承 iroh 的成熟传输和发现、旧 Khor 的网络政策与恢复保障，再逐项减少本地补丁。** 最先试用上游 Apple 源地址与 Relay 队列处理。选路、新 ACK 和假活恢复仍有业务调用，不能整包拔掉。本文是静态审计与迁移验收设计，未接入产品或执行新的运行验收。rebuild 当前 Network 仍是[进程内映射](../../crates/network/src/lib.rs)，它的标签不是远端身份。P1 的真实 PTY 与网络恢复验收也不能互相替代。

## 固定证据与读法

- 旧产品唯一源码基线：`609cf5c1c67d31243ef29f1996e8580a05d3581c`（下称 **H**），不跟随 main。
- rebuild 审计起点：`c5c31ebdf`。模块方向依[工作区](workspace.md)、[架构验收](principles.md)，授权依[跨设备设计](rebuild.md)。本文不修改其依赖和预算。
- [网络尽调](../research/network.md)与[文件清单](../research/patches.json)取样于旧 `99875be2a`。本轮核对四棵网络 vendor 的清单中全部 **38 个变动 Rust 文件**，H 的 SHA-256 均匹配。这只能转移文件差异证据，不能转移运行结果。可运行 `python3 docs/architecture/evidence/network-inheritance/verify.py --check`。完整哈希、KHOR 编号/行号见[本轮静态证据](evidence/network-inheritance/snapshot.json)。
- 历史计划与结果使用 H 中的固定记录包括[STATE](https://github.com/colehank/khor/blob/609cf5c1c67d31243ef29f1996e8580a05d3581c/docs/net-optimization/STATE.md)、[PLAN](https://github.com/colehank/khor/blob/609cf5c1c67d31243ef29f1996e8580a05d3581c/docs/net-optimization/PLAN.md)、[ACCEPTANCE](https://github.com/colehank/khor/blob/609cf5c1c67d31243ef29f1996e8580a05d3581c/docs/net-optimization/ACCEPTANCE.md)、[PATCH-REVIEW](https://github.com/colehank/khor/blob/609cf5c1c67d31243ef29f1996e8580a05d3581c/docs/net-optimization/PATCH-REVIEW.md)。
- `I<n>` 指 H 的 [iroh/KHOR.md](https://github.com/colehank/khor/blob/609cf5c1c67d31243ef29f1996e8580a05d3581c/vendor/iroh/KHOR.md)，`N<n>` 指 [noq-proto/KHOR.md](https://github.com/colehank/khor/blob/609cf5c1c67d31243ef29f1996e8580a05d3581c/vendor/noq-proto/KHOR.md)。编号不是必要性或验收状态。I42–44 是隔离实验编号，不是漏审或待自动迁入的产品功能。

分类用于决定迁移工作。**直接继承**＝复用成熟库/现有行为要求。**适配迁移**＝行为要保留，重新接到 rebuild 边界。**上游已覆盖**＝固定源码有相应局部行为，仍需同条件验收。**待对照验证**＝价值、等价替代或成本不足以判定。表中 G1–G8 为后文的验收组。移除表中每项补丁都必须满足共同通过条件和对应组，不能凭同名方法或编译绿删除。

## 先划清复用边界

iroh 继续承担端点身份认证、QUIC、NAT 穿透、Relay 和地址发现。noq 承担传输重发和拥塞控制，mDNS/Pkarr/DNS 继续用已有实现。Khor 保留用户允许的基础设施、发布范围、可信 Peer Relay/SSH 承载、请求总期限与取消、按实际体验选路、操作授权和业务回执。不要为重建另造传输栈，也不要把整棵 vendor 连同 Node 巨型调用方搬回。

`NetworkPolicy/Profile/SignedProfile`、`bind_network/policy_builder` 是旧接口的适配依据，不是可原样启用的默认配置。旧 `NetworkPolicy::default()` 会允许多种公共服务。重建必须明确迁移用户已有选择，不能把配置缺失解释成同意公开发布。`self_hosted()` 仍保留 mDNS，不能称为完全无地址广播。QAD 外部地址观测、发现、Relay 数据传输、接受对端广告和 Peer Relay 分别控制。签名配置不携带设备本地 Relay token，签名校验也不替代设备授权或配置版本防回退。

## 固定上游快照的结论

本轮从 crates.io 取样并核对 SHA-256，仅在内存检查源码，没有保存第三方源码树。精确版本、提交与包哈希沿用 `patches.json`。它们是对照候选，不是已选定的兼容依赖组合。

| 对照 | 本轮能下的结论 | 仍需验证 |
|---|---|---|
| noq-udp 1.7.0，`192aa482b8f4cdbf39f97b757cebb6b4a787f023` | **上游已覆盖** Apple IPv4 源地址编码。`apple_fast.rs:110–117`、`unix.rs:688–695` 使用零 ifindex、`ipi_spec_dst` 与 `IP_PKTINFO`。见[固定快速发送](https://github.com/n0-computer/noq/blob/192aa482b8f4cdbf39f97b757cebb6b4a787f023/noq-udp/src/apple_fast.rs#L110-L117)和[普通发送](https://github.com/n0-computer/noq/blob/192aa482b8f4cdbf39f97b757cebb6b4a787f023/noq-udp/src/unix.rs#L688-L695)。 | G6 两发送分支、多网卡/TUN、真实认证和首个业务回包。依赖整组兼容、锁文件来源。历史 UDP 回包仅证明源地址缺陷。 |
| iroh 1.7.0，`21eba9a79aacee3542db5ca2e820c8414e36f26f` | **上游已覆盖** I15 的满发送队列不拖其他 Relay 这一部分。[try_send_datagram:1265–1289](https://github.com/n0-computer/iroh/blob/21eba9a79aacee3542db5ca2e820c8414e36f26f/iroh/src/socket/transports/relay/actor.rs#L1265-L1289)满时丢数据报。旧 I15 的 WebSocket close 部分在 H 已用上游 run_closing。 | G3。不能推导数据面假活、route query、按需检查和重连探测全部覆盖。容量调整的价值仍需 A/B。 |
| iroh 1.7.0 PathSelector/PathList/stats/custom transport | **直接继承**扩展点。公开[选择器](https://github.com/n0-computer/iroh/blob/21eba9a79aacee3542db5ca2e820c8414e36f26f/iroh/src/socket/remote_map/remote_state.rs#L1329-L1509)可以承载 Khor 策略。该快照没有本地 set_backup 的等价调用接口。 | G1/G2。noq 1.7.0 `PathStats` 不具有本地全部样本计数/发送与 ACK 处理时刻语义。无接口不等于无法薄适配，缺行为证据的 I/N 项保持待验。 |
| iroh I22 的 IPv6 Relay TLS 名称 | **上游已覆盖**局部解析：H 已改用 relay_tls_server_name，历史手工去方括号不再迁入。 | G4/G6 域名、IPv4、IPv6 字面量与真实 QAD。不是本轮实机通过。 |
| mDNS 0.6.1，`0f5f547cc65514e4537d4e66f776319ea8e30a2e` | **直接继承**发现服务。**待对照验证**本地解析缓存。固定上游 `src/lib.rs:379` 仍先 PublicKey::from_str，不能称已覆盖优化。 | G7 重复广播/非法 ID/1024 上限清空、过期/替换/关闭及 CPU 对照。无需重写发现协议。 |

其余“上游有等价行为”未建立本轮证据，保持适配或待验。历史 PATCH-REVIEW 对 iroh1.4.1/noq1.4.0 的删除实验和源码结论不能直接外推到 1.7.0。中继协议 V3 的 URL 绑定与旧自建 Relay 兼容性要独立测协商、配置和明确失败，不在升级时静默强制。

## iroh 逐项继承账目

以下源码简称均在 H 的 `vendor/iroh/src/`。**R**＝[socket/remote_map/remote_state.rs](https://github.com/colehank/khor/blob/609cf5c1c67d31243ef29f1996e8580a05d3581c/vendor/iroh/src/socket/remote_map/remote_state.rs)，**S**＝`socket.rs`，**E**＝`endpoint.rs`，**HReport**＝`net_report.rs`，**RA**＝`socket/transports/relay/actor.rs`，**PW**＝`socket/remote_map/remote_state/path_watcher.rs`，**PS**＝同目录 `path_state.rs`。固定路径可用 `git show 609cf5c1c:vendor/iroh/src/socket/remote_map/remote_state.rs` 查看。行号与函数名由静态证据索引核对。

| 项 | 分类 | 实现/调用事实。迁移或退出要保住什么 | 门 |
|---|---|---|---|
| I1 | 适配迁移 | R::queue_pending_open_path 有界、保留新地址、path ID 释放后重试。普通 dedup 不够 | G2/G7 |
| I2 | 适配迁移 | util::reqwest_client_builder 的系统代理清除与调用方显式代理重加。避免代理环路，保留用户政策 | G4/G6 |
| I3 | 适配迁移 | HReport::add_report_history_and_set_preferred_relay，显式首选可达才采用，失败能回退 | G4 |
| I4 | 适配迁移 | RA::EndpointGone 类型化离开通知给 Node。断连提示不等于撤销信任 | G2/G7 |
| I5 | 适配迁移 | HReport::successors，测量可达后迁移、可回退，不能硬迁到坏 TCP | G4 |
| I6 | 适配迁移 | R::handle_msg_add_connection，Relay 先赢也补开已知 Custom，比较完整两腿 | G1/G5 |
| I7 | 适配迁移 | E::watch_direct_addrs 来源信息区分真实接口变化与 QAD 来源抖动 | G6/G7 |
| I8 | 待对照验证 | R::HolepunchRound 结构化事件供 journal。先换验收工具再退观测接口 | G7 |
| I9 | 适配迁移 | address_lookup::filtered，同一发布过滤还约束 local_candidates/QNT 打洞提示 | G4/G6 |
| I10 | 适配迁移 | R::PeerObserved 认证路径观察、TTL/数量受限。旧外部地址不是永久候选 | G6/G7 |
| I11 | 适配迁移 | HReport::measured_all，增量没量家不能推断家坏。完整报告另判 | G4 |
| I12 | 适配迁移 | E::offer_addrs 已有连接打开新 Custom，避免重复建业务连接或重写请求 | G2/G5 |
| I13 | 适配迁移 | E::close_carried_if 在 actor 内复核替代代次。迟到旧关闭不得拆新路 | G2/G5 |
| I14 | 适配迁移 | HReport::have_enough_reports 等配置的非 QAD Relay HTTPS 完成，仍有探测期限 | G4 |
| I15 | 上游已覆盖（部分） | RA::start_health_check 的本地需求合并/原期限仍适配。逐部分退出队列、close、route query、健康检查 | G3/G7 |
| I16 | 适配迁移 | E::network_change_major 显式恢复提示，不换身份/Endpoint，不新领总预算 | G2/G6 |
| I17 | 适配迁移 | R::measured_step 与 carry::RoadOrder 持续、有界确认。可达性与质量分离 | G1/G2 |
| I18 | 待对照验证 | R::set_backup 单条备用直连、逐路保活。iOS 原默认关闭，价值与唤醒成本一起测 | G1/G8 |
| I19 | 适配迁移 | R::punch_soon 退化时有界重打洞，健康/短噪声不触发风暴 | G1/G2/G8 |
| I20 | 适配迁移 | S::store_direct_addresses 地址集与来源变化分开，保留 Local 身份 | G6/G7 |
| I21 | 待对照验证 | PW 的 Path::ping 有调用。buffer64 相比8无必要性证明。Lagged 后重建 opening/closing/selected 快照 | G2/G7/G8 |
| I22 | 上游已覆盖 | IPv6 relay_tls_server_name。迁移上游解析，不恢复手工括号补丁 | G4/G6 |
| I23 | 适配迁移 | HReport::fallback 兜底档仅其他均不可用才当家。家档位不代替端到端最优路 | G1/G4 |
| I24 | 待对照验证 | HReport::home_dwell 对等历史/最短驻留，坏家立即逃逸。数字策略需同条件成本证明 | G4/G8 |
| I25 | 待对照验证 | HReport::follow_home 只认 HTTPS 可达。不稳 successor 停用及换网复位，一小时非最优性证明 | G4/G8 |
| I26 | 适配迁移 | HReport::qad_family_done 复用首个 QAD 值，一族失败不吞另一族进度 | G4/G6/G8 |
| I27 | 适配迁移 | S::virtual_bridge 窄过滤 VM/容器桥，保留真私网 LAN 和显式绑定 | G6 |
| I28 | 适配迁移 | R::confirm_move 各承载使用新鲜测量/收益，Direct 标签不直接晋级 | G1 |
| I29 | 适配迁移 | R::ActiveRefresh 真 ACK 样本、8点/2秒质量窗，STREAM 活动下有界轮换备用刷新 | G1/G8 |
| I30 | 适配迁移 | R::unanswered_for 委托 Noq 同一失答事实，避免选路/重发分裂 | G1/G2 |
| I31 | 适配迁移 | R::Reading::observe 的真实 sent/received 与计数。读旧 stats 不生成新样本 | G1/G2 |
| I32 | 适配迁移 | R::recalculate 样本过期重算同一质量，不伪造 ACK | G1 |
| I33 | 适配迁移 | R::measured_step 快迁移也要决定后往返并复测当前路 | G1/G2 |
| I34 | 适配迁移 | R::punch_soon 普通慢质量先新鲜验证。真失答/极慢分支另判 | G1/G8 |
| I35 | 适配迁移 | R::complete_read 首次新应答恢复可用性，不要求质量胜出。重复故障保留 hold | G2 |
| I36 | 适配迁移 | R 的当前故障副本探测与决定后备用证据，不能借别的副本旧 ACK 达标 | G1/G2 |
| I37 | 适配迁移 | R::Moving::leave 无当前接收提示时仍接受故障后备用新往返，旧包不算 | G2 |
| I38 | 适配迁移 | R::refresh_path_tuples 以 Noq 真 FourTuple 更新缓存/Reading/实际选择。不搬旧质量到新地址 | G2/G6 |
| I39 | 适配迁移 | R::probe_recovering 已知 hinted 路即使 PTO 清除也有限确认，自然新证据停止主动采样 | G2/G8 |
| I40 | 适配迁移 | R::recovery_deadline 同 live 副本、精确有限唤醒，过期/关闭解除，防忙转 | G2/G8 |
| I41 | 适配迁移 | R::restart_quality 恢复质量 epoch，显著下降最多三阶、旧 sent 包不得刷新新窗口 | G1/G2 |
| I42–44 | 待对照验证 | 历史隔离试验，不在当前产品编号集合。不得为补齐编号自动导入 | G2，先明确实验来源 |
| I45 | 待对照验证 | PS::discard_ip_hints_before API 尚在。PATCH-REVIEW/STATE 说明唯一生产 caller 已删。本轮不恢复它。独立查无调用及迁走保护后再删 API | G2/G6 |
| I46 | 适配迁移 | R::recovery_quality_step 故障前真实质量仅触发首次重测，不充当新样本 | G1/G2 |
| I47 | 适配迁移 | R::samples_after 质量/年龄/计数必须来自同代表副本，代表更换仍须新证据 | G1/G2 |
| I48 | 适配迁移 | E::with_initial_custom_addr 每次握手指定显式 Custom。TLS 目标、其他连接、原期限与写门保留 | G2/G5/G8 |
| I49 | 适配迁移 | PW::record_selected 共享首选属于另一连接时只报告唯一 established/open 实际路。零/多未匹配仍 Unknown | G1/G5/G7 |
| I50 | 待对照验证 | R::khor_stream_snapshot_v1 只供诊断，含 actor/registry/连接代次。不开日志不构造快照 | G7/G8 |
| I51 | 适配迁移 | S::home_connection_lost 同 URL Connected→非 Connected 请求既有完整 report，单 pending 合并、不伪称 major | G4/G8 |
| Relay 重连（无编号） | 适配迁移 | 新 TCP 会话只探测该 Relay 上已有未确认 QUIC 路径。唤醒原 loss recovery，不重放应用请求 | G2/G3/G8 |

## Noq 与底层逐项账目

以下路径在 H 的 `vendor/noq-proto/src/`，**C**＝`connection/mod.rs`，**P**＝`connection/paths.rs`，**Stats**＝`connection/stats.rs`。不要把“公开新观测字段”误记为对传输数学的修改，也不能用一个拥塞补丁退出整个包。

| 项 | 分类 | 实现/语义和退出边界 | 门 |
|---|---|---|---|
| N1 | 适配迁移 | congestion::Controller::on_app_limited、BBR3 与 C 空闲发送通知。固定 1.7 等价性尚未建立，保住空闲后小输出 | G8 |
| N2 | 适配迁移 | C OBSERVED_ADDRESS 只在 1-RTT。真实 resumption/早数据控制，不能用禁用地址报告的测试替代 | G2/G6 |
| N3 | 适配迁移 | C::path_stats/Stats 的 PTO、last_received、unacked_since、pto。旧低 RTT 不代表黑洞仍活 | G1/G2 |
| N4 | 适配迁移 | C::acks_on_own_path/acks_go_on，已验证可发路径 ACK 本路，未验证/放弃/非多路径仍走原兜底 | G1/G2/G8 |
| N5 | 适配迁移 | C::on_ack_received，largest_newly_acked 才取 RTT，不能借旧最大发送时刻 | G1 |
| N6 | 适配迁移 | 路径级 keepalive 覆盖连接级，避免备用被5秒轮询带醒。无路径计时器负控制仍保活 | G2/G8 |
| N7 | 适配迁移 | C::resend_off_backups，明显慢 Backup 的可重传在飞帧换路。MTU 探测排除、原丢包/拥塞与去重保持 | G2/G8 |
| N8 | 适配迁移 | P RTT latest sample/rtt_samples，等值新 RTT 也计数，初始估计不计 | G1/G7 |
| N9 | 适配迁移 | Stats::unanswered_for 与 C 重排共享失答谓词。同速黑洞也释放，健康同速/短停顿不重排 | G1/G2 |
| N10 | 适配迁移 | P::RttEstimator::update_at/sample_times 真实发送与 ACK 处理时刻。它不是内核收包时间 | G1/G7 |
| N11 | 适配迁移 | 已成为 Backup 后才失效，沿原 PTO 请求下一 poll_transmit 重排，无新定时器 | G2/G8 |
| N12 | 适配迁移 | P 的独立 latest_sample 下界校正。不改变 transport SRTT/PTO/拥塞。上游等价性未证 | G1/G8 |
| N13 | 适配迁移 | C 的显式路径 probe 仅 established、已协商支持的1-RTT 附 IMMEDIATE_ACK。普通 ping/握手/0-RTT 不附 | G1/G2/G8 |
| ACK 分量诊断 | 待对照验证 | update_at 的 khor_net_samples，日志记录时刻/校正分量，不记录载荷。可在工具替代后单独退 | G7/G8 |
| noq-udp Apple 补丁 | 上游已覆盖 | 两个发送入口都须替换，同组依赖解析后才可删 patch/目录 | G6 |
| mDNS 解析缓存 | 待对照验证 | lib.rs 原始 own_id 比较、解析结果含失败缓存，上限1024满后清空。保留过期/地址替换/关闭 | G7/G8 |
| patchbay 双栈增量 | 待对照验证 | `crates/cli/Cargo.toml:37–42` 的 Linux 目标 dev-dependencies，4文件 core/lab/nft 修改。不是用户端传输依赖，须独立保留双栈故障注入能力 | G6，先校准执行器 |

## 非 vendor 能力也要迁移

所有以下路径均指 H。测试符号和源码哈希见静态证据。这里只搬行为要求和可独立复用的小模块，旧 root/IPC/Session 类型与 UI 不整体复制。

| 能力与分类 | 固定实现/回归入口 | rebuild 边界与缺口 |
|---|---|---|
| 速度优先与备用：适配迁移 | `crates/net/src/carry.rs::RoadOrder::select`、choose_settling、Spare。测试 measured_speed_wins_for_every_transport_pair、a_healthy_road_holds_when_a_near_direct_is_available | Network 适配路径事实，策略比较完整端到端。5/10ms、60秒驻留、near10ms 和 iOS spare off 是旧参数，先在相同条件下继承，再比较逐项移除的结果，不将 home 排名当 peer 排名。 |
| Relay 假活：适配迁移 | `crates/node/src/link.rs` 调 check_relay_for_stalled_stream/check_relay_for_demand/check_relay_connections。`tunnel.rs` 同门。`link/dial_budget/relay_no_ack.rs` | Pong、反向业务、别的 peer 活跃与本请求新 ACK 分开。保护健康共享 socket。健康慢应用回复不得触发备用风暴。 |
| 首拨、恢复、并发、取消：适配迁移 | `link.rs` 的新载体 options.with_initial_custom_addr。`link/dial_budget/{admission,probe,peer_contact,cached_quotas,initial_custom}.rs`。`crates/node/tests/{resume,early}.rs` | 单一绝对期限下竞速，输家取消并 join 后才复用并发槽。cached quotas 不能为读额度重复打开 root owner。前后台/联系代次、迟到 Asleep/STOP/retire 不得拆新 wire。 |
| Peer Relay / SSH：适配迁移 | `crates/net/src/carry.rs::{Links,attach_if,detach_attached}`、`crates/net/tests/carry.rs`。`crates/node/src/link.rs` 与 `link/dial_budget/initial_custom.rs` | 自定义传输复用 iroh，认证仍是目标 EndpointId。可信 middle、用户允许、单跳/两腿真实可达、serial 代次、背压及取消。SSH 凭据不传播给对端。载体不是执行机或借网出口。 |
| 基础设施信任/隐私：适配迁移 | `crates/net/src/{configuration,endpoint}.rs`。`crates/net/tests/network_policy.rs` 的 configured_relay_works_and_an_advertised_relay_receives_no_connection、self_hosted_lookup_finds_a_peer_by_key_and_keeps_ips_private | Network 接入政策，Trust/Host 检查主体。撤回旧地址覆盖发布、发现缓存和打洞提示。禁止公共回退必须实际抓取连接/发布证据。未知/撤销设备不能因新地址重新信任。 |
| 家与登记故障域：适配迁移 | `crates/net/tests/{pkarr,qad_home}.rs`。pkarr::a_whole_relay_and_registry_domain_can_fail_without_restarting_the_peer | 冷 id-only 寻址与暖业务分开。多登记点不等于双家，QAD 答不等于 HTTPS 可传业务。不预设第二 Endpoint/双家，需非对称出口、容量和持续 Node 业务证据。 |
| Apple / IPv4 / IPv6 / NAT64 / TUN：适配迁移 | endpoint::policy_builder、bind_network、unroutable。`docs/net-optimization/DNS-NAT64.md`。I7/9/20/22/26/27/38 | 系统 DNS 与 Never fallback 语义按政策保留。固定 DNS64/SIIT 不是动态 CLAT/手机。双网卡＋TUN 上认证回包、隐私 IPv6 换址/前缀变化/跨族迁移独立验。 |
| 借网：适配迁移 | `crates/node/src/tunnel.rs`，relay_no_ack::one_sided_relay_stall_recovers_an_active_borrow_tunnel 与 half_closed 版本 | 专属授权到出口/目的/操作，复用现有流控/半关闭。[823def50b](https://github.com/colehank/khor/commit/823def50b31640d0793af5272d1524544224bdd2) 已在 H：tunnel::dial_inner 在 write_target/等待状态字节时就用 watch_path，不能只在 splice 后监视。G3 另复用 `crates/cli/tests/netlab/relay/borrow.rs::borrowed_web_connect_recovers_after_relay_wedge`，分别卡 CONNECT 前/后、慢目标/拒绝目标、反向流与半关闭。HTTP 成功状态前不能漏恢复，成功后不能自动重做有副作用请求。撤权中断在途转发，关闭视图不能误杀仍授权的会话进程。 |
| 慢存储隔离与分片准入：适配迁移 | `crates/node/src/storage_io.rs::{StorageIo::read_slice,Lane::run}`、`link_storage_isolation_tests.rs`。历史 [bd3ed5002](https://github.com/colehank/khor/commit/bd3ed500202368693c1371f75b734bf17077e524) 和 [#28](https://github.com/colehank/khor/commit/499eef6e2dd9a0dd33968eed58215b9d27a4d1e5) 已在 H | NFS 等同步调用不占网络 runtime。超时后真实工作未返回仍占 并发名额，不能假释放/无限增线程。分片专用准入在原请求期限内等待短暂竞争，不能 try_acquire 忙即误报。保留一席给其他网络文件工作，本地文件/目录/回执独立推进。G8 加 stalled_network_file_keeps_its_slot_while_a_fresh_wire_reads_local_files、stalled_receipts_do_not_hold_the_directory_listing、blocked_admission_does_not_starve_the_resident_reactor，覆盖等待取消/截止、容量用尽和真实回收。 |
| 每设备交互并发：适配迁移 | `crates/node/src/wires.rs::request_slots`、`link.rs::request_class`。`link/dial_budget/admission.rs::a_remote_directory_can_open_while_metadata_reads_are_stalled`。[#34 中 bb26a9a26](https://github.com/colehank/khor/commit/bb26a9a261d1cec4afb1ac2034f5de04a6da6010) | shared wire 按 peer/类别分池，H 的 Interactive8、Ordinary16、Content独立额度作为初始对照，专用文件 wire 有自己额度。G8 用100个阻塞 metadata 请求验证目录仍能开流，另测终端输入/取消及另一设备不被占满。本地排队计入原期限但不得当远端失答去 retire wire。参数独立消融。 |
| 观测：适配迁移，深诊断待验 | `crates/node/src/directory_timing.rs::{begin,observe}`。I8/21/49/50、N8/10，`scripts/netlab-{first-action,first-action-streams,idle-action-guard,observer,peer-decision}.py` | 分开用户等待、申请流、交给传输、排队、flush、ACK、业务回复。旧发送 watch 至多8个随 scope 释放，首个包可能混别的 stream，不能宣称逐请求因果。日志不留内容/密钥/token。 |
| 共存/资源：适配迁移，调参待验 | `crates/net/tests/congestion.rs`，`link/dial_budget/pull_window_wire/`，`scripts/netlab-workload-*.py`、`docs/net-optimization/{COEXISTENCE-DECISION,COST}.md` | 共享连接旧默认保留为对照。分连接是 opt-in，不能因某目录 p95 好就全局采用。控制/终端/文件/同步公平、停止与回收均要验。worker cap 旧实验曾被拒绝，不自动迁入。 |

临时访问是 rebuild P2 的新增完整验收范围，旧 PLAN U5 仅个人网，不能沿用为排除访客的理由。TLS 对端身份要可验证地绑定 Trust 主体，远端标签绝不能直接喂给 Host::client。临时授权必须限定主体、执行设备、Session/资源、操作、期限。发现结果也按权限过滤。执行端逐次校验、过期/撤权拒绝新写入，取消在途操作并处置迟到结果。有效长活 PTY/借网流要定义并验证撤权时点。转发授权不扩散成全网发现、SSH 凭据或写权。保持 Session/宿主代次、输入回执，失答时按原请求查结果，不因换路重新执行命令。签名/认证继续用既有库，不另造实现。

## 可执行的迁移验收

### 移除补丁的共同通过条件

A＝H 对应行为的基线适配，B＝**同一个 rebuild 候选只退出一个行为**的上游/薄适配。升级依赖整组时先冻结相容组合，随后分行为消融。无法拆开的联合项须列出集合及因果限制。先把 vendor 内关键断言移到独立行为要求测试/外部夹具并在 A 运行。测试保护的提交与产品替换的提交分开，原红/原绿、测试源码哈希、原始日志和负控制都保留。不能为了 B 通过改变测试、延长期限或降级负控制。

冻结源码/tree/lock、feature、编译模式、OS/CPU/设备、拓扑/延迟/丢包/队列、数据与固定测试范围、采样时钟、重复次数和对应 ACCEPTANCE 修订。普通性能与诊断分跑，基线/候选同机串行、顺序平衡。历史失败的成功重跑不能抵销原失败，ignored、未执行、准备失败与业务失败分别计数。所有安全和正确性断言须全过。性能/成本须过既有对应绝对/相对门，未定义的门在运行前冻结，不能事后取 p95 放宽。样本不足、不支持某场景、执行器争用则该项未验。移除单项后跑相关短组，再对最终组合做完整集成。未覆盖的收益/能耗不得写“无回归”。

### G1–G8 行为要求与现成入口

| 组 | 复用的 H 测试/协议 | A/B 通达标和失败控制 |
|---|---|---|
| G1 质量与新 ACK | R 单元 an_initial_estimate_change_is_not_a_fresh_ack、a_delayed_stats_read_does_not_make_an_old_ack_new、a_backlogged_ack_cannot_confirm_a_post_stall_round_trip、expiring_an_old_sample_updates_quality_without_creating_an_ack。Noq `src/tests/ack_sampling.rs` 与 `connection/ack_sampling_contract.rs`。carry.rs | 相同 RTT 新计数、旧包迟到/初始估计/读取延迟不算决定后新往返。质量/年龄/计数同副本。快 Direct/慢 Relay、反向、更快 Peer Relay、噪声和 CPU 停顿各过对应 NET-01/02/04/11 门。普通确认2秒/决定后两fresh及收益门不偷换为“每次等2秒”。快迁移/故障分支按对应最新协议。 |
| G2 换路与恢复 | R 的 a_fault_move_probes_the_current_road_and_requires_a_post_decision_backup_sample、recovery_probe_requests_are_paced_and_cannot_refill_the_same_epoch、silent_closed_and_expired_recovery_episodes_disarm_their_due_wake。Noq multipath::what_is_in_flight_on_a_far_slower_backup_is_resent_on_the_new_path、what_is_in_flight_on_a_backup_of_one_speed_is_not_resent、a_blackholed_backup_resends_in_flight_even_if_its_last_rtt_was_fast、a_backup_that_fails_after_the_path_move_releases_its_in_flight_data。node/tests/{resume,early}.rs | p3、f4、p7 及后续 Peer Relay 四秒决策行为要求各保留自身原门/修订，不能统一成四秒。恢复预约≤3、间隔≥250ms、2秒 episode，自然证据/关闭/过期停止。不重领并发/总期限、不重放写，resumption OBSERVED_ADDRESS 和 probe ACK 请求均不进0-RTT。睡眠/换网保留 Endpoint 与宿主身份、输入唯一。 |
| G3 Relay 假活与隔离 | `link/dial_budget/relay_no_ack.rs` 全部10项真实测试（索引逐一列出）。a_relay_with_live_control_and_stalled_peer_data_recovers_the_pending_stream、a_relay_with_reverse_traffic_recovers_an_unacknowledged_request、one_sided_relay_stall_recovers_the_original_session_creation、…original_file_slice、…fixed_terminal_pipe、…active_borrow_tunnel、…half_closed_borrow_tunnel。RA 健康单元 | 保留 Pong，分别屏蔽出向/双向业务，反向继续流。原请求/流在原期限恢复，目录、Session创建、分片、终端、借网及半关闭均过。无可用替代时按期失败，可用直连时恢复。健康慢回复 an_acknowledged_directory_does_not_open_a_backup_for_a_slow_reply 负控制不误重连，其他健康 peer 不被拆。一个 Relay 队列满另一健康 Relay 仍完成真实请求，队列/等待有界。 |
| G4 家/发现/基础设施政策 | net/tests/{network_policy,pkarr,qad_home}.rs。`crates/cli/tests/relay_https.rs`。NET-06/08/14/16 | pkarr 整域场景固定3轮、20秒新家发布/30秒总恢复、15秒冷lookup/2秒payload，各为该场景局部门。暖连接无登记继续、全登记下线新客户端原8秒内失败。HTTP发布准备前置与客户端冷缓存分开。偏好/后继/兜底/停用、只自建不连广告和公共、签名配置防回退/错误 token/TLS、V3协商单独负控。 |
| G5 Peer Relay / SSH / 生命周期 | carry.rs::a_rejected_carrier_keeps_the_protected_stream_and_its_owner、a_blocked_carrier_stops_on_detach_or_replacement。net/tests/carry.rs、node/link/dial_budget/{initial_custom,peer_contact}.rs。ACCEPTANCE U11/U12/U17 | 真两腿和 TLS 到目标。保持活 IP 连接同时新 Custom 握手，错身份拒绝。只剩单邻居且其第二腿经 Relay、第二腿缺失/旧缓存、middle冻结/恢复/移动各实测。用户禁转发即无该路。迟到 close/STOP/旧 owner 不拆新路。输家/取消/超时释放读写 task、租约和并发槽，不扩期限。 |
| G6 地址/平台 | net endpoint 的 a_punching_round_offers_no_unroutable_address、only_the_unroutable_range_is_hidden。Noq address_discovery_reporting_waits_for_one_rtt_on_resumption。DNS-NAT64 与 ACCEPTANCE U12 | v4-only/v6-only/dual/NAT64、LAN/NAT重绑、隐私地址/前缀独变与同变、前后台/5G↔Wi-Fi。同设备两物理 NIC＋TUN 的 wildcard/显式 bind、普通/快速 Apple 发送均核实际源地址、认证直连和首应用包，默认路由负控。Noq 真 tuple 与选中/journal 一致。旧epoch回报不撤新地址，桥/TUN过滤不误杀真实LAN。 |
| G7 观测与回收 | directory_timing 单元、R pending_open_paths_*、PW lagged 快照。endpoint::a_closed_endpoint_takes_its_mdns_with_it。scripts/tests/test_netlab_{first_action,first_action_streams,idle_action_guard,observer}.py | 合成阳性/阴性先过再接真实记录。缺时钟/缺STREAM/连接集合变化不能伪称静默。日志脱敏、watch≤8、缓存≤1024/TTL/事件队列有界。关闭/替换/取消后资源回到基线，观察器缺失只降级诊断不改变数据路。替代事件/接口能保留同等归因才删诊断补丁。 |
| G8 共存与成本 | net/tests/congestion.rs。Noq multipath 的 a_path_keepalive_is_not_shortened_by_the_connection_timer、a_backup_probe_is_acked_when_the_responders_data_road_is_blackholed。path_probe.rs 的4行为要求。workload、COST、COEXISTENCE-DECISION | BBR 空闲后小输出、文件＋打字/目录/取消＋同步，记录交互 p95/p99、吞吐/公平及 CPU/RSS/队列/连接/探针/线上包/唤醒。1/3/5设备、离线peer、多设备同步恢复、静默与动态分开。普通 ping 保持延迟ACK、显式 path probe及时、未协商/握手/0-RTT不发扩展。PING不增不能推出总ACK包或手机能耗不增。参数变化需新增同条件测量。 |

### 既有体验通过条件，按各自协议复用

- **p2 v2**：故障前至少一端在将变慢的 second 腿。保持原约21ms慢腿注入，10秒内两端进入已知快集合（LAN **或** Relay），不关闭原连接。200ms间隔请求，首次达标后继续至少30次，零错、最坏请求<1秒、全部样本p95<200ms、结束仍在快集合。p2i只观察同样收敛与连接是否被关闭，不以没有请求证明业务恢复。[固定纠错协议](https://github.com/colehank/khor/blob/609cf5c1c67d31243ef29f1996e8580a05d3581c/docs/net-optimization/ACCEPTANCE.md#L54-L64)
- **p3**：真实黑洞最慢业务请求保持原1秒内且不关闭原连接。与p2/p7同一fixture修订、单场景顺序至少3轮，保留每轮红。[首批门与重复规则](https://github.com/colehank/khor/blob/609cf5c1c67d31243ef29f1996e8580a05d3581c/docs/net-optimization/ACCEPTANCE.md#L5-L21)
- **p6**：Strict NAT＋共享直连，middle单腿40ms RTT，完整两腿约80ms。分别用约300ms直连和LAN速度验证稳定择优。候选建立等待10秒，再最多15秒到目标，30次目录/200ms间隔，零错、p95<200ms、结束两端仍在目标路。n30不报p99，至少3轮。[固定拓扑与门](https://github.com/colehank/khor/blob/609cf5c1c67d31243ef29f1996e8580a05d3581c/docs/net-optimization/ACCEPTANCE.md#L5-L21)
- **p7**：先确认两端约80ms Relay，预热10秒，300ms直连恢复LAN。交互10秒内两端回Direct且零请求失败，闲置20秒内回Direct，最多观察45秒。交互注入相位0/2/4秒、闲置0/5/10/14秒，每相位独立Lab，顺序三轮共21项。准备没命中Relay单列失败，不用旧phase0回填。[原恢复门](https://github.com/colehank/khor/blob/609cf5c1c67d31243ef29f1996e8580a05d3581c/docs/net-optimization/ACCEPTANCE.md#L44-L52) · [相位修订](https://github.com/colehank/khor/blob/609cf5c1c67d31243ef29f1996e8580a05d3581c/docs/net-optimization/ACCEPTANCE.md#L66-L70)

这些是对应旧场景的数值行为要求。P2产品尚未有目录请求时先由独立实际载荷夹具验传输，目录业务保持未结。后续Peer Relay四秒行为要求仍是另一场景，不能替换p2/p3/p6/p7门。

### 执行入口与凭据边界

先在专用测试分支从 H 用 `git show 609cf5c1c:<path>` 提取**最小测试与夹具**，将旧模块类型适配为行为要求驱动。不切换主工作树、不复制 vendor 树、不直接运行旧 `scripts/netlab.sh --on ...`。该脚本包含 rsync --delete 和历史目录布局，只作为入口说明。旧 Linux 场景源在 `crates/cli/tests/netlab.rs`，相关模块依 `docs/NETLAB.md` 与最新 ACCEPTANCE 定位。本轮未执行。patchbay 双栈改动和系统DNS/用户 namespace/SIIT/代理先校准，否则无资格判断产品红绿。

未来远端依现有私库 khor-build 控制/收据，在批准的 Khor 分类目录中执行。先提交准确测试源、列出实际枚举的测试名，再按组运行，不盲用测试名过滤得到0测试绿。Mac 原生、Linux netlab、物理 WAN/手机分层留证。每次记录 source/tree/lock、control、run/attempt、artifact哈希、测试范围/负控/原期限、结果分类与待验项。仅保存脱敏证据，不复制真实 IP、token、设备密钥或个人消息。

## 历史成果与本轮缺口

历史 STATE 记录准确运行代码 F99 的 Linux368/Mac364 和 I51 整域三轮成功。KHOR.md 某些小节还保留早期“候选待验”，采用更晚记录的**窄范围**状态，不能把文档字样当最新运行结论。PATCH-REVIEW 的60项审查加 I51 共61项是审查账目，不是61项独立性能收益。I42–44隔离、I45 caller 已退、WebSocket close/I22局部用上游要分别保留。历史外部 E 证据目录未在本轮逐个重验，运行数字只归属历史记录。

历史 DNS/NAT64、双端换址、IPv6、单 middle 两腿、恢复/取消、共享连接对照、资源成本与 Mac Lab 成果都保留为可定位的回归依据。本轮没有远端构建/Release性能、线上Relay检查、候选真机换网/锁屏/能耗或整N0–N5完成证明。旧Release A/B曾停在准备阶段，worker cap曾被拒，手机/硬件唤醒缺口不因重建清零，也不把旧失败隐藏成绿。P2正式接受仍须新的跨设备业务与临时访问撤权证据。

## P2.1～P2.4 顺序与交付边界

1. **P2.1 iroh 与稳定设备身份。** 固定兼容依赖组，以成熟 iroh 接 Network，Host 绑定可验证设备主体与 Trust，拒绝未配对/撤销设备。先做两设备认证请求、明确断连与身份保持。网络政策采用显式配置。G1/G2/G3/G6 中还没有产品调用的部分先迁独立行为要求与夹具，记录未结项，不以目录/UI或完整任务落地为前置。
2. **P2.2 跨设备真实终端。** CLI 访问 Linux 上的一条真实 PTY，保持同一 Shell PID、Session/宿主代次与输入回执。断线重接、输出游标补齐、失答输入查回执，不能重复执行。验证网络连接被换掉时宿主仍唯一，视图关闭释放自己的订阅。结合G2/G3/G7/G8，业务尚未接入的文件/目录/同步先用独立流行为要求，明确尚未获得这些产品业务验收。
3. **P2.3 临时分享与分权。** 单会话/单机器限时分享，分开访问、写入、导出、网络出口。执行端逐次复核，过期、撤权、伪造主体、旧快照重用和在途操作均有负控制。不能通过分享得到整网发现、其他Session或出口凭据。长活流撤权与迟到结果处理在这一阶段形成明确行为要求，并验证P2.2原Shell与回执不被破坏。
4. **P2.4 换网、多路径与借网回归。** 依G1～G8接入速度优先、Relay/Peer Relay与SSH承载、借网，覆盖切网/前后台/黑洞/假活/故障域。先保留旧预算与默认，再逐项在相同条件下比较 Apple两发送路径、队列/close、备用与数字策略、观测接口。目录、Session创建、文件、同步等尚未接入的业务用已有夹具保护，产品验收保持未结。已接入的终端和借网走真实端到端。普通Release共存/成本/长稳、Mac/Linux、两台真实设备与手机锁屏/能耗分层留证。所有引用调用方改完、独立保护保留且最终组合通过，才逐项删 vendor/patch行。

G组跨阶段持续执行。阶段完成只覆盖已接入产品与明确列出的独立行为要求，不把夹具成功扩大成尚未实现业务的通过。P2.0只完成继承账目、证据索引与可执行验收设计。P2.1～2.4的实现和运行结果另行记录。

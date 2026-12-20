# 活跃终端直连回探

CLI 可显式试用已配置 Relay 上的直连回探。先保持原终端通路和权限，在前台真实操作成功后让原生 iroh/Noq 再尝试已有候选。不会重拨、重发输入或替换执行设备。当前是有开关的候选策略，旧配置及默认调用仍使用原生 60 秒检查周期。

```sh
khor-peer --active-direct-reprobe --observe-network --network PRIVATE_CONFIG terminal DATA BIND B_ID HINT SESSION GENERATION VIEW resume
khor-route --active-direct-reprobe --network PRIVATE_CONFIG terminal DATA BIND B_ID HINT SESSION GENERATION VIEW resume
```

只允许 `auto_direct_relay` 的两个终端入口启用。默认私有、严格 `relay_only`、管理命令和服务入口拒绝该旗标。自动 Peer Relay 选路不在此片，不能因中间设备可见就认为两段公网中继更快。界面和其他库调用默认 `act` 保持被动，只有明确的前台调用才使用 `act_foreground`。不得把隐藏页面的轮询标记为用户活动。

首个成功前台操作开始计时，每设备最多 10 秒一次，多个连接共用准入。这个试验值不修改原生 60 秒常量，也不作为未验收的产品默认。正常 KeepAlive、失败或拒绝答复、detach、已关闭连接和已选直连均不申请回探。没有空闲后台计时器。已有在途原生验证按其协议完成或超时，不因页面关闭而重放业务。

每个 Endpoint 复用原来的 4 个探测并发名额，不等待空位，也不排队等待同设备的慢拨号。业务原始 5 秒截止不延长。一次申请最多使用剩余期限内的 500ms 原生消息期限，调用方收尾限于剩余期限内的 750ms。申请在响应之后独立推进，用户不等候它。连接仅以弱引用交给原生层，不因此常驻控制视图。

## 固定原生边界

已有 `prepare_alternative_path` 只能验证已知 IP 路径，不能重启 QNT。双 NAT 对照中它增加了 PATH_CHALLENGE，但 ReachOut 仍为 6，可达性恢复后仍约等 45.8 秒才切直连。

固定 iroh 1.7.0 单包的 [小补丁](evidence/p24/iroh-active-reprobe.patch)开放现有 Noq `initiate_nat_traversal_round` 的窄入口。原生层复核实际 peer、原连接弱引用、当前所选 Relay 路径、客户端角色、已有候选和消息期限。已处于业务故障恢复时不竞争其路径。每个 peer 另受既有 5 秒最小间隔限制，拒绝时不安排额外的空闲重试。不会增加候选、QAD 来源或设施，不调用全局 `network_change`，不关闭路径或强制选择更慢的直连。是否采用新路径继续由原生路径选择器决定。

观测开关下新增 `address_discovery.active_direct_reprobe_requests` 和 `active_direct_reprobe_rounds_started`。后者只表示原生轮次发起成功，不表示洞穿或业务交付成功。验收仍以原连接上的真实业务回包、所选 IP、原 Shell 和原号一次生效为准。诊断不输出映射地址、令牌或不可信错误。

原许可、身份、宿主代次、写者归属和回执规则不变。拒绝或撤权后的操作不会启动新回探，未知输入仍按原号查询。新轮次不续期授权，不取得其他会话或出口权限。

## 验证与退出

Rust 回归覆盖准入并发、严格无 IP、健康直连、错误 peer、过期及关闭连接，原有失答后核权、健康同连接流、地址隔离和回执用例继续运行。CLI 负例 `tests/network/reprobe_controls.py PEER ROUTE NEW_PRIVATE_DIRECTORY` 验证管理、私有及严格入口没有副作用。

真实双 NAT 使用独占 user/network/mount 命名空间、标准私有 TLS/QAD Relay 和 PTY。单端按目的改变映射，另一端严格过滤，约 13.6 秒后只放开可达性，不改候选。前台试用的两方向首次 IP 业务分别在放开后约 0.99 秒，随后超过 20 秒维持直连且额外申请/轮次各停在 1。37 秒空闲含续期、约 25 秒撤权后持续拒绝读取均无额外轮次。原 Shell 和一次输入效果保留。脱敏口径见[记录](evidence/p24/active-direct-reprobe.json)，跨网与移动端仍须另验。

共享 [vendor 门](vendor-policy.md)继续核对完整标准包、按序反向补丁与 registry 公告镜像。没有新增解析版本或 Noq fork。上游若提供逐连接、可取消且有界的活动回探接口，应在相同 NAT、空闲、撤权、并发及成本对照通过后移除此增量。默认策略、多来源 QAD、移动端能耗和多路径排序仍待独立验收，不由本次局部成功代替。

# 单个已授权 Peer Relay 的故障接管试验

前台终端原来的直连和已配置 Relay 都无法交付业务时，访问端可显式准备一个获授权的 M，接回原 B 上的同一会话。这个入口默认关闭，只处理故障恢复，不按速度竞选 M，不保证双跳公网更快。它建立新连接，不声称迁移原 QUIC socket。SSH、多候选排序、切回原生主路及移动端默认策略仍待后续验收。

## 显式配置

先按[手动双跳](peer-relay.md#手动双跳终端)配置 A/M/B 配对、B 对 A 的原终端授权，以及 M/B 针对同一会话和宿主代次的转发许可。B 使用 `serve-terminal-relay`，M 使用 `serve-peer-relay`。普通配对不授予转发或终端权。

`fallback.json` 只接受下列字段，建议保存为本人可读写的私有普通文件。文件受原有 4096 字节、非符号链接和非 FIFO 限制。它在启动时读取，不是动态配置接口。

```json
{"enabled":true,"middle":"M_ID","hint":"M_IP:PORT","grant":"M_GRANT"}
```

`middle` 是已配对的固定 M 身份。`hint` 只能是数字 IP 端口，或当前显式网络配置允许的 `relay` 提示，不能填写任意 URL。最终 B、session、generation 和 attachment 从原来已接入的终端绑定取得，文件不能替换它们。

```sh
cargo build --locked -p khor-cli --features peer-relay --bin khor-peer
khor-peer --network AUTO_CONFIG --peer-relay-fallback fallback.json terminal A_DATA A_IP:0 B_ID B_HINT SESSION GENERATION VIEW write
```

仅 `khor-peer terminal` 的显式 `auto_direct_relay` 配置允许这个试验。`direct_private`、`relay_only`、`terminal-via`、路由和管理入口均拒绝此旗标，不能与回探或握手预取旗标组合。未提供文件、`enabled=false`、未知字段和非法提示都不能启用。不会访问未配置的 Relay、发现服务或外部地址。停止 CLI、正常 EOF 或在 M/B 执行原 `forward-revoke` 可停止转发。重签许可必须沿用原管理员入口，不能复活旧 grant 或 epoch。

## 业务与授权边界

原生观察器先检查本次已提交请求的业务进度，再作有界的新鲜传输观察。候选准备可以与原生恢复重叠，只完成两腿 Ready 和最终身份的 TLS，不提前 attach 或夺写。主路返回时优先使用原回包，新的业务进度会使旧候选失效并清理。显式拒绝和忙不作为接管依据。健康慢请求的业务进度会取消准备，普通 KeepAlive 和被动刷新不启动候选。

接管使用 [RecoveryBinding](peer-relay.md#恢复原视图的授权边界) 固定的原主体、B、会话、代次、grant、读写上限和写者 epoch。M 逐帧复核转发许可，B 复核 A 的终端授权与 epoch。候选保留自身的载体许可，不借用原 Host 绕开检查。换写者、撤权重授、到期和原代次变化均拒绝恢复。读视图不会变成写视图。

首次绑定和手动接管会在执行端持久化写入视图。自动恢复只有在原写者 epoch 仍有效、授权和已落盘的 attachment 与原视图完全匹配时才可继续。执行端保留会话锁和管理锁下的授权复核，复核后再检查写者 epoch 与截止时间，仅轮换内存中的写者标识，沿用原租期。这样一次恢复可以省去配对文件的临时写入、同步、改名与目录同步。已清除的绑定不能由恢复请求重新写回。慢盘上的身份和授权读取仍可能导致恢复超时。

一笔输入仍只有原来的 WriteReady 和 Input 两次请求。两段及候选准备共用开始时的 5 秒，不另领期限。WriteReady 需要接管时只恢复原视图并返回 `ok=false`、`value.state="not_dispatched"`，不发送 Input，也不查询旧同号回执。用户确认后才能显式提交输入。若预检在主路恢复，实际 Input 使用新的观察，不继承前一段已取消的候选。

实际 Input 已开始后失答，候选只能查询原号 Receipt。成功回执还必须匹配本次字节摘要和原宿主代次，同号不同内容的旧成功不能当成本次成功。读和原号回执可以安全补读，Input 永不自动重发。已接纳的副作用可能已发生，撤权或取消不能撤回它。不要为恢复而落盘终端明文或口令。

同一时刻只准备一个候选。输入的两段最多各作一次顺序准备，旧候选清理期间仍占原节点总共 8 个名额。取消会丢弃准备和专属内层，成功 detach 也立即清理载体。候选已恢复写者但仍在等待业务回包时取消，会关闭该内层连接并释放写者。主 Endpoint 和其他会话不被重建。已接管后的载体断开不会再暗中选择新 M，需显式重接。明确关闭、身份或授权失败也不当作路径停滞自动切换。

## 诊断与回归

stdout 沿用原 Reply，`_network.after.mode` 显示当前实际业务通道。Peer 接管后应为 `peer_relay`，所有内层路径均为 `peer_relay`，本地 IP 地址列表为空。stderr 仅增加固定本机事件 `peer_fallback.stage`，值为 `candidate_ready` 或 `restored_original_binding`，不输出身份、授权号、地址、输入或凭据。Ready 不是业务成功，只有真实 Reply 和当前权限检查通过才可交付。

在 Linux 私有目录运行下列入口。`UDP_GATE_SO` 用已有 `tests/recovery/udp_gate.c` 编译，新增 mode 4 仅丢弃指定目的 UDP 端口，保留原 24 字节 ABI 和所有旧模式。另用原 RelayGate 丢业务数据帧，标准 Relay 的控制 PONG 仍可观测。夹具不修改主机网络。

```sh
python3 tests/peer-relay/fallback_controls.py PEER NEW_PRIVATE_DIRECTORY
python3 tests/peer-relay/fallback.py PEER NODE SESSION_HOST PRIVATE_RELAY UDP_GATE_SO NEW_PRIVATE_DIRECTORY fallback
```

CI 还逐项运行 `baseline`、`native-return`、`relay-return`、`healthy-slow`、`ready-race`、`unknown-input`、`revoke`、`cancel`、`no-grant`、`preflight-old-id`、`conflicting-input`、`preflight-then-input` 、`cancel-restored` 、`relay-unblock-observe`、`native-unblock-observe` 和 `healthy-500`。`native-return` 先确认原 Read 已到执行端，再阻断其回程，并把候选扣在 B 的实际 Ready 预检。恢复原业务后必须收到原生回包，才能释放预检屏障。`native-unblock-observe` 和 `relay-unblock-observe` 分别保留 0.9 秒 UDP / Relay 数据面放行观察，允许原生或 Peer 在原 5 秒内真实响应，不把物理放开等同于原 QUIC 已恢复。UDP 观察记录执行端 Read 到达相对时间及其是否早于原绑定恢复事件，只有实际原生回包才计作原生恢复。原固定时钟断言在两核对照中 8 次有 2 次失败，这两次放行后直到 Peer 恢复原绑定都没有原 Read 到达。失败证据保留，不把兜底成功改称原路恢复。`ready-race` 在原 Read 的最终回包扣住、候选已完成 TLS/Ready 时放行原业务，要求原主路胜出。输入相关场景在真实 Node IPC 记录派发次数、原号回执与一次文件副作用，包含旧同号不同内容和两段连续失答。`healthy-500` 以真实输入跨越原 256-wire 续期段，不启动载体。另保留不同会话的健康写者，取消恢复中的候选后再以不夺写的普通 attach 验证旧写者已回收。

当前证据来自隔离 Linux 开发构建，不替代跨机器、高 RTT、移动休眠和能耗验收。默认无此开关的原网络回归、严格中继、原终端权限和节点总容量门继续执行。

### Ready 实验的前提与负控

`fallback.py … ready-race` 的矩阵保留 ready-race、retired-ip-dual-udp、
ready-one-way-loss，另加 retired-ip-blocked-control。仍要求全部用例通过，
不重跑挑结果、不将场景未达到算成功。新负控也可单独用同一命令尾参运行。
它保留真实 UDP 故障：旧 A–B 目标端口双向一直封锁、原配置 Relay 一直损坏，
Peer A–M–B 的独立目标不封。必须观察已接受的路径报告、候选 Ready、真实
handoff，且当时旧 IP 不存在、只有 Relay、没有进展撤销，最后真实业务走 Peer。
它不能替代恢复双 UDP 的原严格用例。

Turing matrix-2 的双 UDP 样本曾观察到 IP 退休，但恢复双 UDP并释放原 Read 后，
约 287ms 内旧连接交付了同一原始快照，没有 Peer 接管。路径报告只证明当时
移除路径，不保证原连接永不恢复；这一结果保留为严格用例失败，不能冒称达到
“退休后持续无进展”的前提。产品当前仍允许真实业务进展撤销候选。

WSL2 matrix-2 的 ready-race 在观察 Ready 前已经出现 RuntimeGate BarrierTimeout。
其原 Read 夹具屏障限时 1.8 秒，而 Ready marker 观察上限 4 秒；后者不能延长前者。
观察现在会在屏障前提失效时直接失败，既不放行屏障也不扩大任何业务或夹具期限。
结果中的 fixture_prerequisites 区分前提失效与已达到前提后的断言失败。

所有 Ready 用例即使在首输入阶段退出也写 input-preparation.json：原输入/原号
Receipt 的阶段时间、有限状态、RuntimeGate 转发时序和错误类别。共享 5 秒及
Input 单次发送不变。原号/代次/摘要检查全部通过且实际一次副作用成立才记录
confirmed=true。报告不保存输入、回执摘要、会话 ID、地址或凭据。若首输入未确认，
fault_installed=false，不能将该样本作为故障恢复失败的证据。

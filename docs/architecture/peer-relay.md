# Peer Relay

本人可信设备可以显式选择第三台设备转发到原终端，断开后按原请求核实回执并接回同一 Shell。中间设备只搬运加密数据，不获得最终会话写权。当前提供手动授权的 CLI，不自动参与选路。

## 有界载体适配

`khor-network/peer-relay` 是默认关闭的可选 feature，使用固定 iroh 1.7 的 `unstable-custom-transports` 公开接口。通过同名 CLI feature 显式构建后才有转发入口。默认私有、自动直连和严格中继配置保持原含义。没有新增上游实现补丁或解析版本，额外直接依赖均为锁内的 `iroh-base`、`n0-watcher`、`noq-udp`。共享 vendor 门同时审计启用的原生接口。

实现依据是固定历史 `609cf5c1c` 的 `crates/net/src/carry.rs::{Links,attach_if,detach_attached}`。保留长度前缀、UDP 队列满时丢弃、载体代次匹配与取消，移除旧选路策略和无界历史表。不会复制旧 ACK 或 Noq 选路补丁。

`CarrierEndpoint` 为后续 Host 组装提供专用内层端点，沿用数据目录中的设备私钥，只接受现有 terminal ALPN。构造时清空 IP、Relay 和地址查找，并验证没有产生 IP socket 或 Relay URL。拨号前后核对当前载体代次与期限，TLS 仍认证最终目标，路径只能是匹配目标的自定义传输。本地诊断明确标记 `peer_relay`。手动关闭取消载体、等待实际名额归还并关闭内层端点，停止后的 factory 不能重新绑定。外层连接继续独立遵守原用户配置。

| 行为要求 | 当前边界 |
|---|---|
| 单个 Endpoint 的载体数 | 活跃及关闭中的读写任务合计最多 8 个，每个目标一个当前代次。收尾未完成时继续占名额，不能用连续替换绕过上限。旧 owner 无法清理新代次 |
| 队列和帧 | 每个发送队列与共享接收队列各 32 帧，每帧最多 16 KiB。内存有界，不为发送占满等待整个业务截止 |
| 生命周期 | 每次最长 300 秒固定租期，流量不续期。入队、出队、写帧及 flush 前都现场核对代次与期限，不依赖定时任务先被调度。替换、关闭 Endpoint 或丢弃 Attachment 都取消读写，包含阻塞的 flush |
| 停止确认 | `Attachment::close` 最多等待 500ms 收尾。成功前读写 Future 已释放、名额已返还。先释放再确认，失败必须向调用方报告 |
| 迟到数据 | 入队和出队均核对目标及代次，已排队的旧帧也不交给新代次 |
| 绑定 | 一个 factory 同时只有一个接收 Endpoint，禁止悄悄替换已有 inbox |
| 接收元数据 | 每个自定义接收槽重置完整 RecvMeta，不继承其他 IP 传输的 ECN、源地址或目的 IP |
| 调度 | 持续可读且接收队列已满时，每 32 帧仍让出调度。写侧每个有限批次后让出，反向转发、撤销和时限不依赖入站流先停下来 |
| 权限 | 本适配不签发权限。Host 必须先完成真实对端认证、两腿显式许可和会话授权，再调用 attach，并在撤权时关闭对应 Attachment |

自动测试位于 [carrier.rs](../../crates/network/src/p2p/carrier.rs)。运行 `cargo test --locked -p khor-network --all-features carrier::tests`。真实传输用例在 IPv4、IPv6 分别建立 A→M 与 M→B 两条原生 QUIC 流，M 转发不透明字节。内层 Endpoint 禁止 IP 和 Relay，只通过载体交换一笔请求，验证 A/B 原身份以及冒充 M 失败。其他用例验证阻塞写入取消、容量回收、固定到期、另一目标保持可用、旧帧与旧 cleanup 被围挡。延迟后台清理、旧 IP 元数据和连续替换的容量绕过均先复现失败，随后由独立负例保护。到期的发送与已排队写入也单独验证。CI 的全特性 Rust 测试会运行这些入口。

Host 组合回归接入真实 PTY、原请求去重、两侧授权撤销、过期、同身份重授和容量回收。跨机器独立验收、故障后自动选择其他载体、Peer Relay 选路策略与移动端能耗仍需后续证据。HTTPS IPv6 字面量的独立上游限制见[自建 Relay](self-hosted-relay.md)，不能放宽证书校验来绕过。

持续 Ready 的入站帧与满接收队列、关闭确认早于名额返还都先复现失败。回归包含双线程和 current_thread 的反向进展及撤销，以及在测试中暂停确认后的任务尾部，验证满容量时 close 返回后可以立即补位。该暂停只编译进测试，不进入产品路径。


## 恢复原视图的授权边界

Host 内部的 `RecoveryBinding` 只能从已认证且完成 attach 的客户端视图取得，固定原访问主体、执行设备、会话、宿主代次、attachment、grant、读写上限及写者 epoch。它不序列化、不签发新权限，也不作为新的网络消息。原生恢复与后续候选载体必须共用 `restore_bound_view`，不得改用手动 `attach(resume=true)`。

恢复仍使用现有 Attach 协议。执行端逐笔检查当前权限和原 epoch，成功后旋转 epoch 并保留原写视图截止。客户端还核对响应中的 grant、会话、宿主代次、读写上限及恢复版本。换写者、撤权再授权或旧 epoch 均不能恢复旧写权。读视图不能由恢复变成写视图。候选保留自己的 Host 与载体许可检查，不把内层连接移接到缺少转发检查的原 Host。

这一步只共用校验入口，尚未启用自动 Peer Relay。现有默认请求仍由原生连接处理，既有手动双跳命令不变。测试 `cargo test --locked -p khor-host --all-features bound_restore` 使用真实认证连接，覆盖原 epoch 恢复、迟到恢复被围挡、撤权重授、错误主体或目标、错误会话或代次、原截止以及只读上限。原有 `automatic_resume_requires_current_grant_epoch_and_cannot_take_a_new_writer` 和 `recovery_keeps_original_lease_deadline_and_rejects_expired_epoch` 继续核对执行端协议。

默认关闭的[单候选故障接管](single-peer-fallback.md)复用上述恢复绑定。它与手动双跳分开，不改变严格中继或固定策略。

## 手动双跳终端

A 是访问设备，M 是转发设备，B 是原 Shell 所在设备。三者分别显式配对其余两者。配对本身不授权转发。B 还须用原 `grant-terminal` 授权 A 访问这个会话，读写范围完全沿用原授权。写原 Shell 仍可访问该账号的文件、程序与凭据，仅用于本人可信设备，不是访客沙盒。

```sh
cargo build --locked -p khor-cli --bin khor-peer --features peer-relay
# B，另一个本机终端网关不得同时占用这个 Runtime
khor-peer serve-terminal-relay B_DATA B_IP:PORT RUNTIME
# M，只接受转发 ALPN，不开放 status、catalog 或 Runtime 控制面
khor-peer serve-peer-relay M_DATA M_IP:PORT
# B，本机管理员先授权原会话，取返回的 generation
khor-peer grant-terminal B_DATA RUNTIME A_ID SESSION write
```

B 的 `target.json` 为 `{"source":"A_ID","middle":"M_ID","session":"SESSION","generation":"GENERATION"}`。M 的 `middle.json` 为 `{"source":"A_ID","target":"B_ID","target_hint":"B_IP:PORT","target_grant":"B_GRANT","session":"SESSION","generation":"GENERATION"}`。配置为最多 4096 字节的普通 JSON 文件，不接受 FIFO、符号链接和额外字段。标识按实际返回值替换。

```sh
# 两个命令都由所在设备的本机可信管理员执行。TTL 为毫秒，范围 1..300000
khor-peer forward-allow B_DATA target target.json 120000
# 将返回的 grant 填入 middle.json 的 target_grant
khor-peer forward-allow M_DATA middle middle.json 120000
# A，使用 M 返回的 grant。JSON stdin/stdout 沿用 terminal，可用 read/write/resume
khor-peer terminal-via A_DATA A_IP:0 M_ID M_IP:PORT M_GRANT B_ID SESSION GENERATION VIEW write
```

`terminal-via` 的输入仍是 `{"op":"read","cursor":0}`、`{"op":"input","request":"1","bytes":[...]}` 或 `{"op":"receipt","request":"1"}` 等原协议。EOF 关闭本载体，不终止 Shell。失答后保存请求标识和必要状态，重新建立许可仍有效的载体并用 `resume` 接回，先查原回执。不得自动重发未知输入，也不应为恢复而落盘终端明文或口令。授权到期必须本机重新签发，流量和终端续期均不延长转发期限。

本地响应增加 `_network`，其中 `carrier` 为 `peer_relay`，`inner.mode` 为 `peer_relay`，`inner.paths[].kind` 必须全为 `peer_relay`，`inner.local_addresses` 为空。首笔记录建联到 attach 业务回包耗时，后续记录每笔业务回包耗时。M 通过自己的固定 B 地址拨号并认证 B，B 认证实际 M，内层 QUIC 再认证 A/B。载体没有 IP 或标准 Relay 旁路。外层连接遵守各自的 `--network PRIVATE_CONFIG`，未配置基础设施不会被访问。严格中继仍须使用 `relay` 提示，HTTPS 校验保持不变。

### 跨网首连诊断

显式添加 `--observe-network` 时，首个终端响应的 `_network.setup` 增加本机分段耗时。未添加时不采集这些阶段，也不改变原 stdout 字段。现有协议、授权判断和截止不变，可与旧版 M/B 搭配。

| phase | 本机观察范围 |
|---|---|
| `endpoint_bind` | 外层端点构造及原配置要求的 Relay 注册 |
| `local_admission` | A 本机配对与主体复核，Ready 后再次复核，两次累加 |
| `carrier_prepare` | 节点名额、身份读取与专属内层端点准备 |
| `outer_connect` | A→M 原生 QUIC 认证 |
| `upstream_ready` | 打开外层流、发送范围头并等待 M 返回 Ready，包含 M→B 与 B 预检，不能据此断言某条远端路径故障 |
| `inner_connect` | 通过载体完成 A→B 内层认证 |
| `terminal_attach` | 原终端 Attach 或 resume 到业务响应 |

每项有 `calls`、`completed`、`in_flight` 和 `elapsed_ms`，总耗时 `total_ms` 从 CLI 启动计量。`attach_response_received` 表示收到 Attach 响应，允许与否仍看原 `ok`。错误或取消保留最后未完成阶段。失败时 stderr 额外输出一行 `peer_relay_setup_failure`，只有固定错误分类 `deadline` / `operation_failed`、`outcome: unconfirmed` 和这些阶段，不包含地址、身份、授权、载荷或不可信错误文本。它不能证明未发生副作用，输入失答仍按原号查回执。

`in_flight` 是该阶段尚未结束的调用数，`elapsed_ms` 同时包含其正在进行的时长。重复观察不会写回累计值，调用结束后也不重复计时。同阶段并发调用按各自耗时合计，跨阶段重叠仍以 `timings_overlap` 标明，不能作为总墙钟时间相加。

```sh
khor-peer --observe-network --network PRIVATE_CONFIG terminal-via A_DATA relay M_ID relay M_GRANT B_ID SESSION GENERATION VIEW resume
```

双重公网 Relay 可能增加两腿与内层认证的实际耗时。当前只显式选择，不因 M 可见而声称更快，也不扩大首轮 5 秒预算。阶段证据用于区分本机准备、认证、上游响应与业务 Attach，不能把 HTTP 探针或单次新连接成功当作原终端已经恢复。

### 可选的首轮握手重叠

`--prefetch-peer-initial` 仅用于 `terminal-via`，默认关闭。A 完成当前本机配对、范围和容量检查并写完原 Hello 后，可提前向 A→M 流排队最多两帧、合计 4096 字节的原生握手数据。它们来自新的专属 iroh Endpoint 的普通 `connect`，没有调用 0-RTT，也没有可用的业务客户端。M 仍按原顺序认证 B、验证原 Ready 并重新核权，才转发这些数据。A 完整验证同一 Ready 并再次核权后，才交付内层入站数据、开放后续发送。最后仍要完成 B 身份认证与真实 Attach。旧 M/B 的协议和 Ready 含义不变。

```sh
khor-peer --prefetch-peer-initial --observe-network --network PRIVATE_CONFIG terminal-via A_DATA relay M_ID relay M_GRANT B_ID SESSION GENERATION VIEW resume
```

该开关只尝试重叠已有握手等待。首轮建联仍共用原 5 秒截止，不改 Attach、输入或回执规则，不自动重发业务。阶段并行时 `setup.timings_overlap` 为 true，不能把各段耗时相加，总时长仍看 `total_ms`。如果等待 Ready 失败，保留其原错误；读侧取消会唤醒受限写侧，收尾仍由原载体任务负责，没有额外常驻代理任务。Ready 的剩余期是固定截止，后续每次读写、flush 和等待都会检查，适配读写及其名额的到期不依赖最大 300 秒。

实现只处理已有载体的长度前缀与计数，不解析 QUIC 载荷，不自行生成握手或处理密码材料。Rust 负例覆盖两帧与字节预算、原拒绝原因、读侧取消、阻塞 IO 到期，以及保留旧 owner 时静默短期到期归还全部 8 个适配名额。CI 同时运行默认与启用开关的真实 PTY 授权、原号去重和节点容量回归。受控高 RTT 的单帧实验无稳定收益，双帧才另有正例，不能由此推断任意公网或双重 Relay 都更快。

首轮 Linux 开发构建对照使用同一私有标准 V3 Relay 和旧版 M/B，每个代理转发方向延迟 200ms。默认路径两次都在原建联 5 秒截止超时，启用后两次在约 4.61 秒内完成建联，随后完成 Attach。包含绑定与独立 Attach 预算的整条 CLI 接入分别约 7.40 / 7.35 秒，原 Shell、原号去重和一次副作用均通过。这是受控场景的候选证据，不是 Release 性能承诺或公网验收结论。

`forward-revoke DATA GRANT` 是单项手动关闭。撤销或撤配在现有配对记录中生效，不另建许可存储。每笔执行在 B 的原会话锁内检查实际身份、原终端授权号、会话与宿主代次和本载体许可，返回前再核权。已接纳的输入可能已经产生副作用，撤销不能撤回已发生的效果。已失效的结果不再返回，恢复只能查原回执。M 每帧发送前检查当前许可，后台只读监测独立处理空闲、撤权和到期，不用写盘轮询。

### 转发授权的时钟和重启

同一次系统启动内，网关进程正常重启保留仍然有效的转发授权。有效期遵循系统的连续时钟，正常睡眠也消耗有效期。Linux 使用 [CLOCK_BOOTTIME](https://www.man7.org/linux/man-pages/man3/clock_gettime.3.html)，macOS 使用系统 `clock_gettime(3)` 中的 `CLOCK_MONOTONIC`。平台还必须提供可验证的本次启动标识。现有 Windows 客户端的配对与访问不依赖此能力。缺少支持的系统不能新开转发网关。

发权和转发都检查同一份时钟依据。墙钟与连续时钟的偏差在 2 秒内时，仍按连续时钟计算到期，避免小幅校时让过期授权恢复。超过阈值、启动标识改变或依据失效时，停止受影响 epoch 的转发并退役其中的转发授权。旧观察只能退役同一 epoch。管理员确认设备时间可信后，执行 `forward-reset DATA`，再分别向需要的设备颁发新的转发授权。`forward-revoke DATA GRANT` 仍可用于单项撤销。这些操作均保留原终端权限和设备配对。时间自行恢复、重新启动、持有旧快照或重复请求均不能把旧 grant 变成新授权。

`peers.json` 的配对记录格式不变。独立私有文件 `peer-relay-clock.json` 记录该 epoch、启动标识的摘要、墙钟与连续时钟的初始样本及状态。文件摘要用于发现存储损坏。已有授权仍以配对记录为准。时钟文件本身没有发权能力。旧目录缺少可核实的依据时，必须在升级后的网关上重置并重新授予转发权限。独立的 `peer-relay-clock.lock` 使发权程序能识别旧版常驻进程并拒绝沿用它的转发权限。升级时须停止旧服务并使用配套版本的管理工具。

新建或重置 epoch 时，先在同一管理锁下发布已清除旧授权的配对记录，再发布与新 epoch 匹配的时钟依据。两次写入之间中断会留下一个空的新 epoch，旧时钟文件无法为它签发新权。启动时和管理员发权时复核私有文件。正常转发路径复用已核实的当前锚点，继续逐笔核对现有授权和会话。用户目录与底层文件系统必须可信，持久化失败时不能宣称已完成永久退役。

在私有测试目录运行以下普通 Rust 单元测试即可检查授权、重启与时钟判定。测试使用数值样本和临时存储，不更改系统或进程的时钟。

```sh
cargo test --locked -p khor-host --features peer-relay --lib peer_relay::service::clock::tests
cargo test --locked -p khor-host --features peer-relay --lib peer_relay::service::tests
```

每数据目录的固定内核锁限定所有会话、所有进程和关闭中的载体合计最多 8 条。M 复用原服务端点拨第二腿，不新增基础设施或套接字策略。A/B 仅在实际建联时分配独立内层端点，闲置授权仅存元数据。关闭请求最多等 5 秒，资源释放任务继续持有名额直到实际收尾完成，取消等待不能绕过限额。异常未能确认收尾时保留名额并拒绝扩容，需停止这个独占服务后检查。每方向最多 65536 帧及 16 MiB，单帧不超过 16 KiB。许可固定最长 300 秒，任何流量都不能续期。首轮两腿与内层认证共用 5 秒预算，每笔业务仍使用原终端截止和限额。

组合回归为 `python3 tests/peer-relay/verify.py PEER NODE SESSION_HOST NEW_PRIVATE_DIRECTORY`。它验证真实两跳、原 Shell PID、失答查回执与一次副作用、兄弟会话隔离、M/B 撤权、旧连接活着时同身份重授、绝对到期、同进程重置、撤配重配和三轮满 8 拒第 9、关闭后补位。Linux 同时检查两端服务进程的任务数与 RSS 增量有界。普通终端、路由和限时分享仍由各自原回归保护。

### 网关核权读取的线程边界

转发的逐帧核权和空闲监测会产生许多短读取。旧实现的 Semaphore 只限定正在执行的闭包，闭包释放名额时 Tokio 工作线程可能还未返回空闲池。四核满容量对照中，M 线程从 7 增至 17，FD 不变，随后才回落。这是共享阻塞池的短期扩张，不能通过等待线程闲置或抬高测试门槛掩盖。

仅显式启用转发的 M/B 网关使用独立的 Tokio current-thread Runtime，只调用其原生 `spawn_blocking`，最多两个核权线程和两个在途读取。没有异步工作线程、自建队列或额外依赖。未启用转发时不创建该 Runtime。普通 Node/Host IPC 和其他入口继续使用原执行器。每次仍重新读取身份与当前授权，不缓存许可，也不改变每帧检查、500ms 空闲核权截止、固定 TTL 和业务截止。

取消尚未启动的读取会取消其 JoinHandle。已经进入系统调用的读取继续占用自己的名额，并持有网关的内核锁直到实际返回。关闭使用 Tokio 的非阻塞关闭机制，池的退出回调也持有该锁，防止旧读取或线程尚未退出时同目录重新开放网关。持续卡住两条读取会按原截止失败关闭，不能扩容或复用旧授权结果。

`check_io::tests` 验证运行中取消不提前释放名额、另一条读取继续前进、排队后撤配读取最新记录、取消排队任务不迟到执行、截止后不返回迟到结果，以及 panic 和关闭后的内核锁回收。负对照保留原生 JoinHandle 仅被丢弃时排队闭包仍会执行的行为。Linux 可用 `--grant-io-gate SO` 在上述组合回归中暂停独占测试目录的实际读取。满 8 路逐一取消时，其他连接须在暂停期间取得真实业务进展，放行后其余首笔读取全部成功。磁盘完全不可读的独立负例须在原核权截止后关闭通路，再验证名额可复用。CI 默认和预取两种模式均运行该夹具，原 +8 线程及 64MiB RSS 增量门保持不变。

当前不声称载体中断后自动选择新 M，也不共享会话之间的转发许可。断开后由调用者显式重接同一授权范围。活跃中继回探已在直接终端入口提供默认关闭的[显式试验](active-direct-reprobe.md)，尚未用于 Peer Relay 载体选路。SSH、多 QAD 来源、移动端休眠与无 IP 传输的空闲唤醒成本另分片验证。


## 专属内层的收尾

短暂单向断流会抬高 QUIC 的 RTT/PTO。上游 `Endpoint::close` 按当前 PTO 等待关闭通知，恢复后即使已经收到 `delivered` 仍可能排空十多秒。提前关载体也会阻断关闭通知，单纯取消 `close` Future 则可能跳过真正的运行时退出。首轮两个顺序对照都保留失败记录。

固定单包新增 [iroh-carrier-close.patch](evidence/p24/iroh-carrier-close.patch)。`close_with_drain_timeout` 仅在原生自定义传输 feature 下提供，默认 `Endpoint::close` 的排空行为不变。专属内层最多给关闭通知 1 秒，随后仍等待原 Socket actor 和 Noq Runtime 退出，再停止适配读写并回收名额。并发调用等待同一关闭完成。它不应用于主服务 Endpoint，也不结束其他会话或其他目标。内层关闭前保持外层通路，未决业务不会因关闭被冒充为成功，输入失答仍只能查询原号。

没有新增上游包、版本或许可证例外。共享 [vendor 审计](vendor-policy.md)按[审查记录](evidence/p24/iroh-vendor.json)的顺序反向应用三个小补丁（业务恢复、专属内层收尾、显式前台直连回探），校对完整 87 文件及标准发布包，继续对 registry 基线执行 RustSec/yanked 门。上游若提供有界排空并确认运行时停止的等价公开 API，在同条件短断流、强退、未决回执和并发关闭回归通过后移除此增量。每次升级必须重新核对关闭状态机、取消与任务回收，不机械套用补丁。

Linux 故障回归使用现有 `tests/recovery/udp_gate.c`，只拦截独占 B 测试进程的 UDP 发送，不改主机网络。`tests/peer-relay/fault.py PEER NODE SESSION_HOST NEW_PRIVATE_DIRECTORY UDP_GATE_SO SECONDS eof|signal` 验证 0.2/1/2 秒单向间歇，原回执、EOF 或强退后 resume、原号去重与三端名额回收。它与三独立网络命名空间强制 A–B 不可达的独立主审对照分别记录，不能互相替代。

# 委派执行与隔离发布验收

[ADR 0014](../decisions/0014-delegation-and-approval.md) · [持久任务](durable-tasks.md)

P5.2 的事务、认证执行与测试发布使用原 Task HTTP/QUIC 入口。普通 `tasks` 构建能管理意图、批准、状态及原回执，但不能配置或执行发布适配器。仅显式 `task-fixture` 构建开启固定 loopback HTTP 测试发布。没有外部生产发布能力。

## Linux 自动实测

在独占的私有工作目录设置 `TMPDIR` 与 `CARGO_TARGET_DIR`，使用固定工具链。不要使用系统 `/tmp`、真实身份或现有服务目录。以下步骤加入 required Linux quality job；Windows required job 同时检查可移植存储、真实旧库兼容、本机 ConPTY 和[终端任务客户端](../decisions/0018-windows-task-client.md)。委派执行端尚未在 Windows 上验收。

```sh
cargo test --locked --features tasks -p khor-host fixture_configuration_requires_a_native_owner_and_an_explicit_build_feature
cargo build --locked --features task-fixture -p khor-cli --bin khor-task --bin khor-route
cargo build --locked -p khor-network --features p2p --example private-relay
cc -shared -fPIC -O2 -Wall -Wextra -Werror tests/tasks/commit_gate.c -ldl -o "$LAB/commit-gate.so"
python3 tests/tasks/delegation.py --route "$CARGO_TARGET_DIR/debug/khor-route" --task "$CARGO_TARGET_DIR/debug/khor-task" --root "$LAB"
python3 tests/tasks/delegation_boundaries.py --route "$CARGO_TARGET_DIR/debug/khor-route" --task "$CARGO_TARGET_DIR/debug/khor-task" --gate "$LAB/commit-gate.so" --root "$LAB"
python3 tests/tasks/delegation_relay.py --relay "$CARGO_TARGET_DIR/debug/examples/private-relay" --route "$CARGO_TARGET_DIR/debug/khor-route" --task "$CARGO_TARGET_DIR/debug/khor-task" --root "$LAB"
```

第一个脚本使用三个独立身份/Host 进程，真实 GET 产生 32768 字节全 255 的成果，SQLite HTTP 夹具保存实际发布正文与原操作回执，分别计数收到的 POST 和实际效果。覆盖无 C 授权、原号重复、首个发布答复丢失、原生管理首答丢失、执行中撤销与真实到期、B/C 杀进程重启、原只读回执授权及换配对拒绝。接单后客户端退出不影响 owner job。在途回执查询撤权再重授时，旧查询不能借用新 grant 释放结果；允许私有保存已经发生的事实。

第二个脚本只给自己创建的 Linux Host 子进程加载现有 `commit_gate.c`，初始化时清除注入环境，不进入 Shell 或生产实现。在 B 接单期间第一次文件同步前后分别杀掉 task CLI，以及在 C 接单期间第一次同步前后分别超过原五秒答复截止，仍有工作者负责，操作均只产生一次 POST。C 未领取时撤销 B 清单得到确定的 denied、零 POST。首包、业务写入和 POST 都不自动重发。夹具的原号幂等不代替请求计数断言。

第三个脚本复用现有原生私有 Relay V3 夹具，明确禁用 IP 传输，运行完整流程及同一个三机分角色驱动的本机烟测。

有独立旧构建时，补双向兼容（`LEGACY_TASK` 是未修改的旧 `khor-task`，不能复制当前二进制充当旧版）：

```sh
python3 tests/tasks/delegation_compat.py --route "$CARGO_TARGET_DIR/debug/khor-route" --task "$CARGO_TARGET_DIR/debug/khor-task" --legacy "$LEGACY_TASK" --root "$LAB"
```

脚本核对两份程序哈希不同，并分别执行新 B→旧 C、旧 B→新 C 的真实 32768 字节发布和原号查询；每项均一 POST。新 wire 的真实流控、停滞、总截止、撤权及长度负例由 required Linux job 已有的 `cargo test --locked --all-features -p khor-host` 自动执行。

这些是单机多进程真实网络/存储/副作用测试。物理三机严格中继、跨机重连与独立回退另行验收；临时 tmpfs 样本不能代表持久盘断电或长稳性能。

## 原回执授权拒绝与瞬断恢复

回执读取仅在原认证执行设备返回请求关联一致的应用级 `denied`／`not_visible`、且无成果值时提前结束等待。此时已领取的原操作转为 `needs_reconciliation`，不推断发送成功或任务失败，不重复业务写入。新的原回执读取授权仍需明确授予，核实只读原操作。通用 HTTP403、错误请求号、忙、不兼容、损坏或丢失答复均不作为这个信号；它们保留既有恢复窗口。

内部 `task_reply` 保留真实交换错误与响应体的区别；公开 Task 客户端继续原有 HTTP 拒绝展示和 wire 形状。三十秒 owner job、五秒请求期限和既有执行/读取授权复核都未放宽。Noq 对照测试验证通用 HTTP403 的原始错误、旧公开返回方式、错误请求关联及正确应用拒绝；纯分类测试覆盖未知、忙和缺损拒绝。

```sh
python3 tests/tasks/receipt_refusal.py --route "$CARGO_TARGET_DIR/debug/khor-route" \
  --task "$CARGO_TARGET_DIR/debug/khor-task" --relay "$CARGO_TARGET_DIR/debug/examples/private-relay" --root "$LAB"
```

该脚本使用三个真实 Host、独占身份、实际 HTTP 发布和受控私有 Relay V3。先等真实 32768 字节效果落盘，再撤权/制造断链；原 B/C 进程不重启。C 的独立发布数据库验证原 POST 与真实效果各一次，原成果精确匹配，重复 dispatch 为 unapplied，另外一个授权清单不受影响。断链超过单次请求期限，断链期间仍为 working；网络恢复后只有明确授权拒绝才提前待核对，未撤权时自动读取原回执完成。

2026-12-20 Linux x86_64、私有 tmpfs、Rust 1.95 debug 的单次最终样本：

| 条件 | 观察起点 | 达到状态 | 耗时 |
|---|---|---|---:|
| 在线明确撤权 | C 撤权完成 | needs_reconciliation | 140 ms |
| 6.3 秒真实 Relay 断链后撤权 | 原两个 Host 重新注册中继 | needs_reconciliation | 556 ms |
| 同样断链、未撤权 | 原两个 Host 重新注册中继 | complete | 133 ms |

旧版在线撤权的同一夹具在 8038 ms 仍为 working，按新增八秒验收界限判红；没有延长期限或依赖重跑。表中是状态采样的单次观测，不是延迟保证。恢复注册耗时及后续人工只读核实另计。既有完整委派脚本也通过，保留首答丢失、真实到期、在途撤权和两 Host 重启边界。Rust 1.95 的 Host 检查为 23 个库测试、7 个浏览器测试、14 个 peer 测试；1.95／1.100 的 task-fixture Clippy 均通过。

另以未修改的 `a20f02e21` 旧构建核对新 B→旧 C、旧 B→新 C；两份二进制哈希不同，两方向均完成原 32768 字节成果及一笔 POST。存储与网络 wire 未更改。

此新增实测进入既有 required `business_recovery` job，避免继续堆叠已接近期限的 Linux quality job；保留全部旧检查和原 CI 期限。没有执行新的物理三机或 Windows Host 验收。

## 物理三机操作

A 为访问/批准设备，B 为任务权威，C 为执行设备。三台机器各自建 0700 的独占目录，所有复制的配置、动作和状态文件为 0600；身份仅在本机生成，不复制私钥。以下变量分别在对应机器设置，路径均指向其自己的隔离资料：

- `TASK`、`ROUTE` 是同一冻结提交构建的 `khor-task`、`khor-route`；`DRIVER` 指向 `tests/tasks/delegation_remote.py`。
- `DATA` 为该机私有身份/数据目录（保持 `DATA/tasks/admin.sock` 短于本机 Unix socket 路径上限），`NET` 为该机 0600 的明确 `relay_only` 配置，指定同一受控中继 `relay_url`。不要使用 auto/default 网络配置。
- `STATE` 为只含本测试公开选择、不可变清单和原请求号的私有交接 JSON 文件。用安全复制工具在 A/B/C 之间复制它，保留 0600；不要复制整个身份目录。
- `A_ID`、`B_ID`、`C_ID` 是各机 `init` 输出；严格中继的 `B_HINT`、`C_HINT` 均明确设为 `relay`；服务就绪 `addresses=[]`，不能凭空选择 IP hint。目标身份始终另外固定，不靠 hint 授权。

每台机器初始化自己的身份；B 与 C 另初始化 Task 库。A↔B、B↔C 各自在本机明确配对；不必配对 A↔C。

```sh
umask 077
"$ROUTE" --network "$NET" init "$DATA"
# 仅 B、C：
"$TASK" --network "$NET" init "$DATA"
# 按机器分别执行：A pair B_ID；B pair A_ID、C_ID；C pair B_ID
"$ROUTE" --network "$NET" pair "$DATA" "$OTHER_ID"
```

C 上独立终端运行测试夹具，它仅绑定本机 127.0.0.1。就绪 JSON 给出 `address`、公开 `publisher` 实例标识及 `fixture_version=1`；这个标识不是凭据。`/artifact` 返回固定 32768 字节全 255 的测试数据，`/publish` 记录隔离效果，绝无对外发布。

```sh
python3 tests/tasks/publisher.py --root "$LAB/publisher"
```

C 使用该 `address` 发布原 P3.2 固定出口，记录返回的 `generation`；B 使用 C 的出口配置发布固定执行路由。然后分别启动两个独立 Task Host。确认其 `addresses=[]`，三机均明确使用 `NET` 与 `relay` hint。

```sh
# C，在启动 Host 前：
"$ROUTE" --network "$NET" publish-exit "$DATA" exit "$FIXTURE_ADDRESS"
"$TASK" --network "$NET" serve "$DATA" relay
# B，在启动 Host 前；输出保存为 0600 route.json 并交 A：
"$ROUTE" --network "$NET" publish-route "$DATA" route "$C_ID" "$C_HINT" exit "$EXIT_GENERATION" "$FIXTURE_ADDRESS" > "$LAB/route.json"
"$TASK" --network "$NET" serve "$DATA" relay
```

服务保持运行，另开本机终端设置授权；`900000` 为原 P3.2 毫秒 TTL，驱动的 `--ttl` 为秒。

```sh
# B：
"$ROUTE" --network "$NET" grant-route "$DATA" route "$A_ID" 900000
python3 "$DRIVER" --task "$TASK" --network "$NET" --data "$DATA" initialize
# C：
"$ROUTE" --network "$NET" grant-exit "$DATA" exit "$B_ID" "$A_ID" 900000
python3 "$DRIVER" --task "$TASK" --network "$NET" --data "$DATA" initialize
python3 "$DRIVER" --task "$TASK" --network "$NET" --data "$DATA" configure --address "$FIXTURE_ADDRESS" --publisher "$PUBLISHER_ID" > "$LAB/target.json"
```

把 B 的 `route.json`、C 的 `target.json` 交 A，保持私有权限。A 驱动固定原请求、一次提交/开始和一次准备；若答复丢失，只查原索引，不重发业务。

```sh
# A：
python3 "$DRIVER" --task "$TASK" --network "$NET" --data "$DATA" --state "$STATE" prepare --authority "$B_ID" --hint "$B_HINT" --route-file "$LAB/route.json" --target-file "$LAB/target.json" --operation 1 --request physical-fixture-one
```

输出含原 `task`、`run`、`artifact`、`manifest`；`manifest.binding.initiator.device=A_ID`、`task.node=B_ID`、`target.node=C_ID`、`byte_len=32768`。将 STATE 精确交给 B 和 C。B grant 不替 A 批准，C executor 不将 B 自用权限转交给 A。

```sh
# B，精确清单派发权 + A 审批权：
python3 "$DRIVER" --task "$TASK" --network "$NET" --data "$DATA" --state "$STATE" grant --ttl 900
# C，允许原 B 代清单固定的原 A 执行：
python3 "$DRIVER" --task "$TASK" --network "$NET" --data "$DATA" --state "$STATE" executor --ttl 900
# A，明确绝对截止的批准；保存后的 STATE 含 decision：
python3 "$DRIVER" --task "$TASK" --network "$NET" --data "$DATA" --state "$STATE" approve --authority "$B_ID" --hint "$B_HINT" --ttl 600
python3 "$DRIVER" --task "$TASK" --network "$NET" --data "$DATA" --state "$STATE" dispatch --authority "$B_ID" --hint "$B_HINT" --target-hint "$C_HINT"
```

成功输出 `phase=complete`，回执的 `manifest`、`decision`、`operation`、`publisher` 与原清单/批准/夹具一致。C 本机读取 `http://FIXTURE_ADDRESS/stats` 应显示 `source_gets=1`、`posts=1`、一个效果、`bytes=32768`，`verified_sha256` 等于 `content_digest`。驱动重复调用 dispatch 会只查已有状态，绝不再发 Execute。终止 A 客户端后以 status 查原号；不能用删除 STATE 或改操作号来绕过 unknown。

## 同号恢复与撤权

将已更新的原 STATE 交 C，在 C/B Host 被杀重开后，原执行许可因 writer epoch 失效。A 的 status 应显示 `needs_reconciliation`，普通 reconcile 不应发布或取得新授权。C owner 可显式授予原操作的只读核实权：

```sh
# C（不调用 executor，不增加正文权）：
python3 "$DRIVER" --task "$TASK" --network "$NET" --data "$DATA" --state "$STATE" receipt --ttl 300
# A，只读原回执：
python3 "$DRIVER" --task "$TASK" --network "$NET" --data "$DATA" --state "$STATE" reconcile --authority "$B_ID" --hint "$B_HINT" --target-hint "$C_HINT"
# C，撤销执行权和该操作的只读核实权：
python3 "$DRIVER" --task "$TASK" --network "$NET" --data "$DATA" --state "$STATE" withdraw
```

已完成状态作为历史事实保留。B 向 A 释放它仍要求当前 Task 查看权；C 普通回执要么保持当前执行范围和 B 的只读许可，要么有上述独立原操作核实权。C 撤配/重配 B 后，新 admission 不能读旧结果或重授旧原操作核实权。C owner 的 `local-status` 只能审计私有状态，不赋予网络主体权限。

执行中撤权的确定性负例在 Linux 自动脚本中用私有提交屏障及夹具事件完成；物理三机测试若需稳定延后/丢答，可在独立 fixture 进程内使用 `Publisher.rules` 的 entered/release、committed/after、drop_reply 和 receipt_entered/receipt_release，不修改产品或系统环境。已送达夹具的字节不能撤回，结果可保持 unknown；后续只读核实不重做 POST。

## 有界范围

B/C 各最多 4 个接单/执行 owner job，与 P5.1 共享；数据库阻塞池各 2，原回执外部 GET 另限 2。无后台空转轮询；仅活跃 job 按 250ms 复核，整项 IO 期限 30s。控制 Task/RPC 保留原 5s 截止。正文上限 32768 字节，新端在接收 C 精确授权后使用独立的有界数据传输期限，见下节；慢/离线或丢答仍可能 unknown，后续只读原号。CLI 输出、原 JSON 入口和持久格式保持兼容。

夹具最多 8 个请求线程、256 个实际效果、1024 个 POST 记录，SQLite FULL 同步；它不是产品授权服务。目标只从 C owner 保存的 loopback 地址及公开实例标识读取，不跟环境代理、DNS、重定向或来访方任意地址。若节点、清单、授权、版本或连接不确定，不能静默改投本机或第三台。


## 开发样本（2026-12-20）

Linux x86_64 私有 tmpfs、Rust 1.100.1 debug：直接连接与严格私有 Relay V3 两次完整流程均为三 Host、32768 字节成果、7 次输入 GET、6 次 POST、6 个实际效果；无 C 授权案例为零 POST。四个取消/截止屏障接单工作均在活 Host 中自行完成，每操作一 POST；执行前撤回清单案例零 POST。C 执行 grant 真实六秒到期后只读核实，不再执行。旧在途回执查询不能借用重授权限，后续新查询才取得原结果。原生三机分角色驱动在本机严格中继烟测中一 GET/一 POST，重复 dispatch 未增加 POST。

样本只统计测试 fixture 的实际记录，未覆盖物理跨机时延、持久盘断电、第三方服务故障协议或长稳容量。物理三机和 CI 结论以独立验收为准，P3.2/P2.4 交叉恢复条件继续单列，不能由本样本替代。


## 慢回调与接单收尾

C 的精确本机代执行 grant 必须先通过，接单事务才可保存该清单的一条 Pending。它仍受同一容量/结果预留和四项 owner job 限制；配对、TCP 可达或任意决定摘要均不授予新的清单容量。无 grant 的请求在读既有操作之前拒绝，不产生操作记录。C 保存接单后才拨源端验证；源端不可达或明确拒绝时，尚未领取的操作私有收尾为 Denied，不能因一次回调失败丢掉恢复依据。若 C 根本没收到完整请求或接单不成立，没有记录仍是 unknown，不能把暂未观察到当作未执行证明。

发布需要领取前与 TCP 就绪后的源许可。最后一次远端答复之后立即复核本机原主体/代次/grant，再向 Hyper 交付唯一 POST；其间不再等待网络或写诊断。远端慢应答期间，本机权限仍每 250ms 复核，撤权会取消等待。重新配对或重授不替旧在途请求取得新权限。已经交给对方的字节、已发生的效果与其回执不能撤回；核实原号不授予再次发送。

回执区分两条路径：纯本地已有事实只在返回前向 B 核实一次只读许可；对外 GET 原回执仍须发送前的 B 只读许可和 C 本机权限，并在连接前、连接后核对本次权限摘要。拿到结果后可私有记录事实，释放前再次核实 B 和 C 的原权限。显式 C owner 原操作核实权仍只覆盖原号、原 B/admission，不允许发布或成果正文。无权调用者不能靠查回执驱动外部探查。自动核实与执行共享原三十秒 owner IO 截止，不在期限后延长执行槽。

`task-fixture` 构建的 stderr 发出有界阶段 JSON：`delegation_operation`、固定 `stage` 和该阶段段落的 `elapsed_ms`。没有正文、地址、凭据或原始参数。B 的 executor_connect / executor_ready / execute_send 阶段，与 C 的 body_received / acceptance_durable / authority_connect / permit_before_claim / claimed / publisher.connect / publisher.source_permit / publisher.response_headers 可按原操作关联；source.permit 的 confirmed/denied/rejected/unknown 区分实际回调结果。没有 C body_received 不能归因成回调失败。普通构建不发这些测试适配器诊断。

定向自动验收是 `cargo test --locked -p khor-host --all-features peer::routing::tasks::delegation::fixture::tests`。私有测试服务器使用真实认证 Noq/HTTP，只延后已经计算出的允许答复；它不修改生产环境。冻结 bf65 的原 publish 函数在同一夹具上复现撤权后仍发一 POST，新路径的有效控制一 POST、撤权/重授/重配零 POST。外部回执 GET 的慢回调中撤权重授，旧请求零 TCP 探查，新请求凭独立原号读取权仍可完成一次 GET。另覆盖八次无 grant 拒绝不创建记录、撤权后不能读既有结果、源端黑洞下 Pending 落盘再收尾 Denied。单机严格 Relay V3 与四个接单取消/截止屏障继续通过；这些分段证据不能替代物理三机复验。

## 正文传输与控制截止

物理跨机旧 JSON 对照中，128 字节、4 KiB 能完成，32 KiB 则在 B 开始 Execute 后约 5 秒 unknown，C 尚无 body_received、接单或 POST。不能将这个样本归因为 C 的授权回调；在同一控制截止中传输 base64 正文会把仍在推进的请求取消。

`dd49543fa` 新增标准 HTTP 二进制正文入口。C 的 Info 仅在显式 fixture 构建公布 `raw_effect=1`；B 在唯一一次业务提交之前选择 wire。支持时 POST `/tasks/effect`，标准 base64 的有界 `x-khor-effect` 请求头只带不可变清单、决定和原 B hint，正文为原始字节；否则直接使用原 JSON Execute。丢答、拒绝或格式错误均不尝试另一入口，不重发正文。旧端不理解新能力时仍保留原五秒 JSON 行为。

接收端要求固定且唯一的 Content-Length，与清单长度一致且不超过 32768；拒绝 transfer/content encoding、重复元数据头及大于 6144 字节的编码元数据。先校验认证 B、原配对、C 精确 grant、资源代次和可用执行槽，再分配最多 32 KiB 正文缓冲。接收过程中每 250ms 复核权限；私有 admission witness 覆盖本次 grant 与目标选择，并在接单写事务中再次匹配。该 witness 不上网、不落盘、不授予源成果读取权。完整长度、字节摘要和当前权限通过之后才可形成 Pending；部分正文和缺少记录仍是不确定，不可判定未执行。

未授权、控制和旧 JSON 请求仍是原五秒总截止。已授权二进制接收使用五秒无正文进展截止和二十秒完整传输上限。发送端只因真实传输写入或读取非空响应更新无进展时钟；有通知时使用其记录时间，而不是消费通知的时刻。截止与进展同时可用时先处理已记录进展，陈旧通知不能续期，持续进展也不能去掉二十秒总上限。接收端以实际读到的正文更新进展。HTTP driver 随调用取消退出，B 的原三十秒 owner job 总预算和执行中授权检查仍生效。

`upload.transport_accepted` 表示本地 Noq 接收的累计传输字节（含 HTTP 头），不是 C 接单或远端收到的证明；只有 C 的 `upload.body_read`、`body_verified`、`acceptance_durable` 分别表示接收、完整校验与接单落盘。成功仍以原操作业务回执为准。新诊断只增加字节计数，不打印正文、地址、凭据或原始参数。

Linux 私有 tmpfs 的真实 Noq 样本：立即可用的 Full 正文，对端同一生产 HTTP 适配器每 800ms 最多读 4 KiB，B 最后一批本地接受约 5.62 秒、C 收齐 32768 字节约 6.41 秒、B 收结果约 6.44 秒。此配置的原生流控使发送端不能一次把全正文吞进本地缓冲；另有慢 producer 用例，二者分别记录。完全无正文进展约五秒取消，持续 1 KiB/800ms 的进展仍在约二十秒停止；中途撤权释放执行槽且不接单，错误长度在读取正文前拒绝。数据传输不创建新池、不增加四执行槽，不宣称获得尚未验收的 P2.4 断网恢复能力。物理 Mac/WSL 跨机结果由独立主审补验，此单机证据不替代它。

普通 `p2p` 构建与 `task-fixture` 全特性构建分开验收：Rust 1.95 和 1.100 均执行 `cargo build --locked --features p2p -p khor-cli --bin khor-peer --bin khor-route`。全特性通过不能替代普通组合。HTTP service 只将业务调用擦除为 `dyn Future + Send`，避免 Hyper 的具体 CONNECT future 层层展开；不调整全局编译限制、不新增任务或分配。原来的单次 Box、调度、取消、授权与截止保持不变。MSRV required job 显式保留上述普通构建，当前工具链的 Linux 和 controller required job 继续执行相同入口。

[移动审批收件箱](approval-inbox.md) 介绍通过正常客户端查询和答复独立限时审批请求。

### 分开观察提交与扩容

默认取消测试保持覆盖目标库第一次同步，包括扩容。下面的单独诊断锁定了 Linux x86_64 上的 redb 5.0.1、归档校验和及文件头写入。更换版本、写入格式或运行环境后，无法观察预期的系统调用即失败。先按上文构建并编译同步门，随后在私有实验目录运行。

~~~sh
bin="$CARGO_TARGET_DIR/debug"
cargo build --locked -p khor-node -p khor-session-host
python3 tests/tasks/delegation_boundaries.py --route "$bin/khor-route" --task "$bin/khor-task" \
  --gate "$LAB/commit-gate.so" --root "$LAB" --probe-held
python3 tests/tasks/database_growth.py --route "$bin/khor-route" --task "$bin/khor-task" \
  --gate "$LAB/commit-gate.so" --root "$LAB" --node "$bin/khor-node" --host "$bin/khor-session-host"
~~~

- 提交诊断仅选择目标库同一线程完成 320 字节文件头写入后的同步。门内查原号一次，要求明确返回 not_ready 且零次发布。放行后必须查到原号完成，恰好发布一次。错误文件、错误偏移、短写、布防前写入和扩容同步均不能冒充该提交。
- 扩容诊断只提交一笔带 16 KiB 合成输入的任务。同步门核对目标库的长度确实增加。原号查询仍在等待时，要求同机独立终端能够写入、确认输入回执并读到命令输出。约一秒后放开同步，核对任务与初次提交对应。查询可能读到提交前的空快照，只有再查原号才能确认。两个诊断对 unknown 和超时都直接失败，不放宽五秒业务期限。

2026-12-29 的 Linux 控制实验中，未区分同步位置时，一次原号查询等待 5.19 秒后返回 unknown。采样时写线程在 grow → sync_file，读取线程在 begin_read → latest_committed_snapshot 等待状态锁。另一次系统调用记录显示文件增长到 561152 字节并完成 fdatasync，查询超时放行后才写入新文件头。此时不能断言任务已经丢失。分开判断后，两轮独立扩容分别增加 262144 字节，任务查回耗时 1221 和 1169 毫秒，对应终端输入及读取为 947 和 660 毫秒。此处仅断言独立 Shell 在受控阻塞期间仍有进展，未验证无限期磁盘故障或低延迟服务保证。

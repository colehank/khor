# P2.2 · CLI接回远端同一PTY

构建 `cargo build --locked --workspace --features khor-cli/p2p`。本机不运行构建，以下命令供构建机和独立验收使用。设备身份和私有直连模式沿用[设备连接](device-network.md)，会话语义见[决策0004](../decisions/0004-remote-terminal.md)。

Linux端先按P1启动自己的测试Runtime并创建一条会话，记下其session、generation和Shell PID。两端显式配对仍仅允许状态；另行授权。

```sh
khor-peer grant-terminal PEER_DATA RUNTIME_DATA CLIENT_ID SESSION write
khor-peer serve-terminal PEER_DATA BIND_IP:PORT RUNTIME_DATA
# Mac/另一端，ATTACHMENT是调用者保存的稳定标识，例如my-terminal-view。
khor-peer terminal CLIENT_DATA LOCAL_IP:0 SERVER_ID SERVER_IP:PORT SESSION GENERATION ATTACHMENT write
```

首次stdout是attach结果，value.session包含同一Session／宿主代次及PID，value.grant仅为授权代号，不是本机IPC凭据。后续stdin每行一条JSON，stdout每行一个结果。每次input前有一次只读预检，两步共享五秒期限。未协商续期的连接最多256笔wire请求，旧CLI最多127条用户命令，达到上限后正常退出。新版双方按当前视图授权显式续期，见[控制视图续期](../decisions/0012-controller-lease.md)。attach拒绝、格式错误或传输失败退出非零。已收到的业务拒绝以ok=false返回，仍可继续读或查询回执。

```json
{"op":"read","cursor":0}
{"op":"input","request":"100","bytes":[101,99,104,111,32,72,105,10]}
{"op":"receipt","request":"100"}
{"op":"detach"}
```

回执不存在、已淘汰或暂时拒绝不等同于撤销会话授权，也不清掉已有读视图。Attach 的只读/可写范围是上限，新输入仍须使用原 grant、会话代次和附件做新的 WriteReady，执行端随后再核权。预检成功才允许发送这一次新输入。只读、detach、真正撤权、写者被取代和代次变化不会被这个恢复入口放宽，旧 Input 不自动重发。

输出value.bytes为PTY字节，value.next是下一游标，gap明确告知窗口缺口。input请求ID遵守P1数字序号并递增，保存原请求标识、必要状态或摘要，避免落盘终端明文或口令。未知结果只查receipt，不盲发。EOF或连接断开不杀Shell；用同一附件与保存游标重新连接，若原连接还可能存活，用模式resume明确接管，旧连接之后不能再写。read模式只读，用EOF退出，不会释放别人的写者。写者detach后当前客户端不能输入，另一个附件默认busy。按会话独占一个授权写者，其余可显式授只读。

```sh
khor-peer revoke-terminal PEER_DATA CLIENT_ID SESSION
khor-peer grant-terminal PEER_DATA RUNTIME_DATA CLIENT_ID SESSION read
```

网关只接受已有会话，不开放远程Create/End/Stop。撤销状态配对会同时清除其终端授权；再次pair不会复活旧会话权。写Shell只适用于本人可信设备，具有该用户Shell权限，不能当访客隔离。读写失败、超时或回执unknown不能当成未执行，先保留原请求查询。本轮没有GUI、raw-TTY键盘协议或P2.3临时分享。

自动验收入口为 `python3 tests/terminal/verify.py KHOR_PEER KHOR_NODE KHOR_SESSION_HOST NEW_PRIVATE_DIRECTORY`。测试使用真实独立PTY和认证QUIC，在私有目录验证状态权限不升级、附件/主体竞争、原PID与输出、丢失控制端回复后查询原回执、重复请求只输入一次、127条写命令边界、resume与迟到旧控制、撤权重授、状态服务拒绝终端ALPN、Node失联与宿主退出时发送前拒绝。物理Mac到Linux与更多故障回归另记，未有证据不预填通过。

慢回执发布的确定性回归为 `tests/terminal/admission.py`，复用P1的fsync_gate测试夹具，只注入新建的私有Session Host。修复前e0f3e414f在首笔执行并返回unknown后，下一笔因busy提前拒绝，固定红测保留。新版预检等待容量时不重发Input，验证释放后仅写一次、撤权/接管/五秒超时后无迟到写入，同时验证只读视图、原本允许的另一会话写者回执和本机管理回执不被等待阻塞。CLI仍只发送一次WriteReady和一次Input，不增加wire预算。已接纳的首笔仍可能在撤权后完成，按原回执追踪。

同一回归还持有实际内核会话锁六十毫秒，再释放并确认首个Read成功，持续占用则在原五秒内结束且没有输入回执或副作用。`session_lock_contention_waits_only_for_the_lock_and_releases_io_capacity`固定四个并行等待者，核对IO池仍可用、释放后成功、持续占用有界失败和取消生效。测试不重发Read掩盖锁竞争，原127次写入边界断言也保持不变。容量修复只对新版宿主提供确定的忙闲预检，已存在的旧宿主不重启，保留旧协议与显式busy结果。


## 本轮源码与进程自验

2026-12-20在独立Linux x86_64构建目录运行。首个候选888faedcc通过完整workspace测试、显式feature网络/Host测试、Clippy全目标全特性、架构与依赖范围检查。P1真实PTY/回执故障和P2.1私有网络回归通过。终端脚本额外覆盖保存游标后补齐新输出、Node已停而宿主仍活时不发送输入、宿主退出时拒绝，业务数据不含本机IPC凭据。

原版首候选逐笔等待QUIC确认。相同Linux loopback、tmpfs数据目录、dev构建、连续70批 `:\n` 真实Shell输入均含WriteReady，端到端首回执p50/p95为37.842/61.475 ms。改为只有最后一笔回复等待确认后，同条件为12.548/13.891 ms。这里只证明本机同条件改善，不当成WAN或交互键盘延迟承诺。最终256笔边界由 `terminal_final_wire_reply_arrives_before_bounded_connection_close` 验证，127次真实写入边界由进程脚本验证。P2.1状态协议保持原收尾方式。

独立Mac到Linux验收由审查者执行，固定候选与脱敏结果见下文。

### 独立跨机延迟对照

审查者在2026-12-20固定MacLab ARM64客户端888faedcc，Rust 1.100.1、dev debug=0，二进制SHA256为 `8f28e6ee2e74f68250ece3987d365a9f13620615feb36eec96ee4eb876f2ff10`。经私有局域网IPv4连接Turing Linux，仅替换Linux peer，Node与Session Host保持不变。每轮同一连接先无间隔读40次，再连续输入70批，以各笔delivered回执计时，包含WriteReady预检，不含建连和Shell执行。每轮最终由Shell核对结果恰好70字节。

| Linux peer源码 | 轮次 | 输入p50 / p95 | 输入超过25 ms |
| --- | --- | --- | --- |
| 888faedcc | 1 | 37.5 / 62.0 ms | 两轮合计120 / 140 |
| 888faedcc | 2 | 38.3 / 48.1 ms | 同上 |
| 6eb199417 | 1 | 14.1 / 18.0 ms | 两轮合计0 / 140 |
| 6eb199417 | 2 | 11.1 / 12.3 ms | 同上 |

无间隔read超过25 ms的次数从40 / 80降至0 / 80。以上限本次开发构建采样，不作为正式性能预算。旧Mac客户端对首候选Linux的P2.1 status亦通过，终端优化未更改状态协议。

Linux候选源码为 `6eb199417340168f81bf196887b6c920468f765b`，冻结khor-peer SHA256为 `822ced176e174b251374c09437cca1032340ba3fb874a0e7f1549b3285c319f7`。默认release CLI仍为539128 / 1048576字节，峰值RSS2252 / 8192 KiB，warm median 0 / 200 ms。本文仅发布脱敏结果，不包含端点或凭据。


### 同版本Mac到Linux最终验收

2026-12-20两端源码均为 `6eb199417340168f81bf196887b6c920468f765b`。MacLab ARM64使用远端构建机编译的Rust stable 1.100.1、dev debug=0产物，仅在MacLab运行。Mac khor-peer SHA256为 `7c39bd9168bf4b1764c20551f190c472c7228bda9dadf5cbd43a6003300e5652`，Linux使用上述冻结版。审查者独立完成两轮，以下均通过。

- 单Runtime只有一个网关。状态配对不提升为终端权，读者写入、兄弟资源和错误代次被拒绝。单写多读正常，Shell自身的 `$$` 与Session记录一致。
- 输入发出后等待服务端副作用出现，Mac控制器不读回复并强杀客户端，离线期间Shell继续输出。新启Mac CLI接回同会话、查询原回执并补读离线输出，分别用时64.3和89.4 ms。计时不含离线等待或失效探测。相同输入ID再次提交仍只写入一次。
- 显式resume后旧连接不能再写。Node重启、网关重启、detach后再接，均保留原会话。旧连接仍活着时撤权并转授新主体成功，撤配再配不恢复旧权。
- 独立连续70批输入无断开，到首回执p50/p95为15.4/17.5 ms，Shell核对结果恰好70字节。停止Node时输入被拒绝，重启后查询同请求无迟到副作用。detach后当前客户端不能输入。

这些结果覆盖P2.2的私有局域网CLI路径，未验证公网Relay、Peer Relay、切网与借网，也不表示P2.3访客隔离已实现。后续仍按[网络继承审计](network-inheritance.md)分阶段验收。


## P2.4首项 · 接管后回收旧连接

同一已认证主体、同一授权、会话及宿主代次、相同写附件成功resume后，执行端回收被替换的旧写视图。旧连接不再承载其他视图或在途请求时立即关闭，释放实际连接名额，不等待全局闲置超时。失败的授权、错误代次、不同附件以及同连接重附均不会触发误关。

一条连接仍可承载多个会话或读者。旧连接上的其他有效视图保留，在途操作也受保护，不能因A被接管而切断B。B主动detach若移除最后一个保留视图，先在原有期限内等待成功回执的QUIC确认，再关闭这条已被替换的空连接。普通read/input不逐笔等待传输ACK。旧连接清理只移除自己的登记，不清除新写者。已接纳但结果未知的输入仍按原请求查回执，不重放。

修复前的固定产品38242da1a与合并基线f6c93e42b树相同。真实Shell每轮先确认匹配回显，再kill -9并间隔30 ms，完成16轮后第17次连接被拒；正常EOF对照32/32通过。失败记录保留为红阶段证据。自动回归入口为 `tests/terminal/resume.py`，模式kill、kill-readers和eof分别验证强退、并存两个读者及正常退出。

附加真实QUIC测试 `multiplexed_writer_detach_reply_arrives_before_reclamation_and_other_readers_survive` 验A/B同连接写、独立读者和别的会话继续、B detach回执与实际关闭。`an_in_flight_other_session_read_survives_writer_resume_on_the_same_connection` 用有界本机协议夹具固定B在途读取的竞态。`concurrent_resume_and_failed_authorization_only_retire_exact_committed_writers` 多轮并发后核对唯一写者、旧任务回收以及撤权拒绝。实际PTY和输入回执由进程回归单独保护。连接总额16、访客上限、5秒请求/30秒闲置等预算均未增加或缩短。

本次候选的强退、并存两个读者强退、正常EOF三种模式均32/32通过。并存读者的修复前对照完成14轮后第15次失败。三个QUIC竞态测试连续三轮通过，每轮内部重复8次多写会话detach及8次并发接管，核对真实任务退出与唯一写者，不按短暂的客户端close_reason推测获胜连接。

## 控制视图续期

新版 `khor-peer terminal` 在空闲15秒后发送一次无副作用KeepAlive，正常业务会推迟它。接近段额度时由Read、Receipt或WriteReady捎带续期。stdout仍是首次Attach和每行命令的一行业务答复，心跳没有stdout事件。部分JSON输入跨心跳保留，EOF停止续期并关闭连接。真实撤权不自动恢复，仍须显式取得当前授权。授权被拒时停止后台心跳，已知输入回执继续按原请求处理。

`--observe-network` 可单独用于本机诊断，不改变默认私有策略。直连与严格中继的长测命令相同，仅替换最后一个传输参数。`RELAY_BINARY` 指向现有 `private-relay` 夹具，目录必须新建且私有。

```sh
python3 tests/terminal/lifetime.py PEER NODE HOST RELAY_BINARY LOG_DIR RUNTIME_DIR quota direct observe
python3 tests/terminal/lifetime.py PEER NODE HOST RELAY_BINARY LOG_DIR RUNTIME_DIR idle relay observe
python3 tests/terminal/lifetime.py PEER NODE HOST RELAY_BINARY LOG_DIR RUNTIME_DIR lifetime relay observe
```

开发夹具初测直连和严格中继各完成310秒、78次Read，以及500批真实Shell输入。旧基线在35秒闲置和第127条命令边界退出，红测保留。最终候选、跨机器记录和按相同口径测得的空闲流量在验收完成后追加。

# P2.4 业务恢复夹具

标准 iroh-relay 1.7 服务保持原样，透明 WebSocket 故障层只在测试中丢 V3 Datagram/Batch 帧，并继续向同一个已认证服务发原生 Ping、观察对应 Pong。测试先确认真实 QUIC 业务路径和在途请求，再改变故障。新的 TLS 连接或服务进程仍活着不算恢复，必须收到匹配的业务回复并核对 STREAM 路径计数、Shell 与回执。

`udp_gate.c` 只注入本轮创建的子进程，控制文件是私有常规文件。它保留真实 socket，仅在指定故障期间丢 UDP 发送；不创建系统网络规则，不改其他进程。回环 Relay 夹具的可选第四个 HTTP 参数只允许本地测试代理公开 URL，V3 认证仍由原生服务完成。

`verify.py` 参数依次为 peer、node、session-host、private-relay、UDP interposer、记录目录、短期运行目录，末尾选择方向。`cold-server` / `cold-client` 覆盖备用数据直到故障后 2.4 秒才可达，`boundary-server` / `boundary-client` 覆盖 55ms 早期故障及八秒后恢复边界，`repeat-server` / `repeat-client` 覆盖五次单向故障。末尾 `wan` 加入真实中继数据延迟，`ipv6` 切换双栈用例。两个目录必须不存在。脚本只操作自己创建的身份、授权、宿主和 Shell，结束时关闭这些进程。需要待验版本支持显式 `auto_direct_relay` 配置。

`recovery-probe` 是无业务授权副作用的原生 API 实验。确认原 Direct 读无回包及 UDP 丢包，再观察关闭前的同端点新 TLS 拨号。仅关闭该连接、等原生 PathList 结束，使用同一个 Endpoint 重拨后必须收到 Relay 真实载荷。它不证明终端授权、写者代次或自动业务重试已经正确。

本目录是独立行为保护。结果按源码和场景单独记录，未通过的反向故障不能被正向恢复或探针成功抵消。

单向UDP丢失必须分别覆盖执行端和控制端，并保留健康高RTT与双向对照。Sticky实验后续流控停滞和执行端单向红测属于未通过项，见[阻断与原生接口评估](../../docs/architecture/business-recovery.md#单向故障的阻断与接口评估)。

完整矩阵通过统一入口运行，最多两个夹具并行。两个根目录必须不存在，记录与运行时分开。

```sh
python3 tests/recovery/suite.py --peer PEER --node NODE --host HOST --relay PRIVATE_RELAY --gate UDP_GATE --logs NEW_LOGS --runtimes NEW_RUNTIME
```

`--group single` 跳过五连断，`--group repeated` 只跑五连断。CI 把全部矩阵和 auto 模式两入口 500 批输入、310 秒续期纳入独立质量门。源码有用例不表示独立实机已通过，已知失败和固定来源记录见[业务恢复](../../docs/architecture/business-recovery.md)。

矩阵失败时，suite 会在该条 JSON 中附上固定阶段、异常类型、控制 Pong、丢包、路径类型及收包数、是否已反馈和恢复的最小上下文。完整分项日志仍保留在指定目录，原断言和失败退出码不变。摘要不输出原始 stderr、请求字节、设备标识、地址或凭据。`context_test.py NEW_PRIVATE_DIRECTORY` 用含敏感标记和异常类型的数据验证摘要过滤。

`attach_reply`、`attached`、`input_reply`、`effect_wait` 分别定位 Attach 响应、已接入、首笔输入回执与 Shell 副作用观察。`delivered` 不能证明 Shell 已执行完命令，重定向创建文件也早于写入。副作用观察沿用原 8 秒上限，空文件继续等待，首次非空必须恰好为 `X`。错误或重复内容立即失败，后续仍核对一次副作用，业务的原 5 秒截止不变。`effect_test.py` 暂停在真实文件已打开但未写入的窗口，验证等待、空文件和缺失超时、错误或重复拒绝及过期不接纳。

`backup-dead` 的原生 `path_report accepted` 与代理线程观察到真实 Relay 数据帧是两个独立事件。测试在原来的故障起点加 3 秒观察截止内分别等待反馈、至少一条新增数据帧丢弃和至少两条新增控制 Pong，全部到齐后才恢复 IP。不会重置 5 秒业务预算。未观测到真正帧仍然失败，后面的同连接 Read、独立新直连 status、原回执及一次副作用检查保留。结果分别记录反馈和真实证据出现时间。

首笔 Input 的 `unknown` 表示尚未确认，不能当作失败或成功。固定 Host 在写入工作线程和持久发布未于 10ms 内完成时可以返回该状态。夹具保留一次 Input，从发送开始共用 5 秒总截止，仅对 `ok=true / unknown` 限频查询原请求号。每个回执都必须匹配原宿主代次和输入摘要，最终 RPC 回执必须为 `delivered` 才进入后续原故障。拒绝、过期、其他状态、错代或错摘要立即失败，迟到的 `delivered` 也不接纳。故障调度和原有冷备用、恢复时限及正反例不变。

`receipt_startup.py` 复用已有 `tests/runtime/fsync_gate.c`，只包装独占 Host 进程，在真实 PTY 已接纳输入后暂停回执目录的 fsync。它先观察首回复 `unknown`，再至少保持 120ms 后释放，避免用固定休眠猜测回复先后。`startup-receipt` 测试选项复用现有 `RuntimeGate` 记录真实 Input 派发次数，不修改产品。正常释放仍跑完整 cold-server 场景，发布失败、超出原截止或确认期间撤权必须失败，均检查实际 Input 恰好一次及 `X` 未重复。

```sh
cc -shared -fPIC -O2 -Wall -Wextra -Werror tests/runtime/fsync_gate.c -ldl -o PRIVATE_FSYNC_GATE
python3 tests/recovery/receipt_startup.py --peer PEER --node NODE --host HOST --relay PRIVATE_RELAY --udp-gate UDP_GATE --fsync-gate PRIVATE_FSYNC_GATE --root NEW_PRIVATE_DIRECTORY --family ipv6
# 发布失败 / 超时不算成功；用新的独占目录分别运行
# ... --mode error --expect unconfirmed
# ... --mode timeout --expect unconfirmed
# ... --mode revoke --expect rejected
```

修复前可将 `git show d9f8f76bac0d539a5e46223c195cc56a94714bd4:tests/recovery/verify.py` 保存为独占文件，再传 `--verify FILE --expect initial-unknown`。驱动只插入固定状态观察，原断言保留。实际 120ms 发布暂停已复现首回复 `ok=true / unknown` 时的 `input_reply` 误拒，修复后通过原号查询确认并完成原冷备用回归。原 CI 没有保存具体首回执状态，不能据此断言它只有这一个原因。失败摘要现保留允许枚举的首状态、查询数、确认耗时和一次 Input 提交数，仍不输出回执摘要、代次、命令、地址或不可信错误文本。

运行 `python3 tests/recovery/runtime_gate_test.py` 可检查同一会话与代次的 `WriteOffer` 只读预检、旧版 `Read(u64::MAX)` 屏障，以及错代次、越权操作和额外参数拒绝。Peer Relay 的 `native-return` 在新旧宿主上都等待候选通道 Ready 的 `Read(u64::MAX)`，它检查宿主存活。`preflight-then-input` 等待终端 WriteReady 的 `WriteOffer`，它检查写入能力。只有单独用旧宿主跑后者时才在该场景名后加 `--legacy-read-preflight`，改为等待旧版哨兵读取。回环测试按两种顺序检查屏障互不冒充。

### Failure cleanup of isolated PTY fixtures

`receipt_startup.py`, this directory's `verify.py`, and `tests/runtime/verify.py`
now register the exact original synthetic Create specification before sending it.
A failed/missing/late Create reply no longer makes an accepted PTY invisible to
cleanup. The previous recovery cleanup only knew confirmed replies, suppressed
End errors, and its outer timeout only stopped the driver; independent Host/Shell
processes could survive. This is a fixture lifecycle defect, not evidence of an
Input retry or a product authorization defect.

`tests/runtime/fixture_cleanup.py` pins the inode of the newly created private
root, rejects replaced roots, symlinks, nonprivate/foreign-owned directories and
records, and binds only registered `creates/request` records to the exact original
`start.json`. It never enumerates system processes, searches other runtimes,
reads endpoint/cookie records, changes grants, or sends a signal to a recorded
PID. No Create or Input is issued during cleanup.

Cleanup uses only ordinary `khor-node request` authentication and public
Stop/Ping/CreateReceipt/End/Read APIs. It stops the same temporary Node and proves
its private ownership lock was released, then starts a bounded temporary Node on
that same Runtime to reconcile the original request and End its original
generation. An already ended session is confirmed from the cursor-advancing final
Read. Linux checks only the returned original Host/Shell PIDs' `/proc/PID/stat`
start ticks, waiting for exit/zombie/replacement without signaling them. Host
exit observation is explicitly unknown on other platforms. Unknown ownership,
publication, refusal or exit is a cleanup failure, not permission to kill.
The temporary Node is stopped via its public API; signal fallback applies only
to the helper's own `Popen` handle. Operations share a 12-second cleanup budget;
owned helper-handle reaping has a separate bounded 4+2+2 seconds. Business/test
request deadlines and existing acceptance assertions are unchanged.

The inner recovery driver writes only to its owned Runtime root:
`OUTER/runtime/runtime/fixture-cleanup.json`. The outer startup driver writes
`OUTER/fixture-cleanup.json`; its independent success never erases or substitutes
for an inner cleanup failure. Before publishing a successful current-driver result,
the outer driver requires both reports; a missing/failed inner report remains a
failure even when the business case intentionally expects its child to fail.
The fixed historical baseline driver remains explicitly separate. The ordinary Lab writes `LAB/fixture-cleanup.json`.
The sibling log directory remains outside the inner report's write scope.
Each layer keeps scalar `fixture-cleanup.json` evidence (registered, confirmed,
ended, not accepted, observation support and error classes); publication failures
produce a scalar stderr notice. No body, identity, endpoint or cookie is emitted.
An original test exception remains the original exception; cleanup failure also
fails an otherwise successful run, including a successful `SystemExit(0)` path.
The outer startup driver releases its publication gate before its independent
cleanup, even if its child was stopped before producing a Create reply.

Local source-only controls:

```sh
python3 -B tests/runtime/fixture_cleanup_test.py
python3 -B tests/runtime/write_receipt.py
python3 -B tests/peer-relay/create_receipt.py
```

The new controls reproduce an unacknowledged Create followed by original-receipt
reconciliation, reject End refusal, cross-run/replaced/symlinked bindings, and
preserve an earlier exception when report publication also fails. They launch no
product binaries. Independent real acceptance should rerun the existing startup
pause/error/timeout/revoke cases with new private roots and the same binaries and
thresholds. Retain both the original failure and every layer's cleanup report;
for the interrupted-driver case also confirm both original recorded PIDs have
exited. No remote or product-binary run was performed on the source-only Mac.


The report-path regression control executes both actual call sites against real
nested private directories, verifies that both files coexist with independent
failure states, and rejects sibling-log publication. No report write scope was
expanded. A tracked-source audit found no selective fixture packaging that copies
only `verify.py`/`write_receipt.py` in this baseline; any external selective bundle
must include the new sibling `fixture_cleanup.py` alongside those two modules.

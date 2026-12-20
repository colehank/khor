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

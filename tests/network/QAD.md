# 可选 QAD 验证

仅 `auto_direct_relay` 的显式 `qad_port` 启用探测。省略时不发送 QAD，`relay_only` 不接受此字段。目标是配置 Relay 的同一主机与指定 UDP 端口，正常 TLS 证书校验保持。QAD 映射成功不等于跨 NAT 打洞成功。

Linux 隔离目录中运行以下命令，两个结果目录须尚不存在。命令不修改机器网络配置，也不使用公共基础设施。

```sh
cargo build --locked -p khor-cli --features p2p --bin khor-peer
cargo build --locked -p khor-network --all-features --example private-relay
cc -shared -fPIC -O2 -Wall -Wextra -Werror tests/recovery/udp_gate.c -o "$RUNNER_TEMP/udp-gate.so" -ldl
python3 tests/network/udp_observer.py "$RUNNER_TEMP/udp-gate.so" "$RUNNER_TEMP/udp-observer-results"
python3 tests/network/qad_namespace.py target/debug/khor-peer target/debug/examples/private-relay "$RUNNER_TEMP/udp-gate.so" "$RUNNER_TEMP/qad-results"
```

`qad.py` 先用 OpenSSL 验证回环 IPv4 / IPv6 SAN，再验证真实 TLS-QAD、同一显式 IP 绑定和经过认证的 status。七个场景包括两种地址族的自动配置开关与默认私有配置，以及 IPv4 严格中继。关闭场景要求专用 QAD 端口的收发计数均为零。固定 iroh-relay 1.7 的 HTTPS IPv6 字面量注册有独立基线问题，未算作通过，见[开发记录](../../docs/architecture/evidence/p24/qad-development.json)。

CI 使用 `qad_namespace.py` 创建一次性的私有网络命名空间，只给该空间的合成 veth 设置 IPv4 / IPv6 ULA，不修改宿主接口、路由或 sysctl，也没有外部网络默认路由。脚本先核对自身已离开宿主网络命名空间，隔离失败直接终止。优先使用无特权 userns。只有 GitHub 托管的临时 CI 运行器显式传入 `--allow-ci-sudo`，才允许在受 AppArmor 限制时使用无交互 sudo 创建私有 netns。提权使用可信系统工具和平台 Python `-I -S`，配置完成后恢复调用者 UID/GID，再运行夹具。普通开发环境与自托管运行器不尝试 sudo。`qad_namespace_controls.py` 验证未隔离时拒绝配置，以及四种未授权 sudo 回退均被拒绝。

原七组正例和零探测负例保持原断言。第二个私有空间只有 IPv4、IPv6 loopback 和 link-local，再跑七组作为明确的接口负控。固定 netwatch 的 `have_v6` 表示存在 Global/ULA，iroh 1.7 的 `net_report.rs::spawn_qad_probes` 在没有该状态时不启动 IPv6 QAD，即使 `::1` 本地业务可用。此负控要求 IPv6 enabled 两端专用端口均零收发、映射与原生 round-trip 均为 false，IPv4 成功条件保持。不能把这一组当成 IPv6 QAD 已通过。

每组在断言前输出不含身份、映射地址或凭据的摘要，并写入结果目录 `diagnostics.json`。摘要包含场景、阶段、收发计数、原生报告/映射布尔状态与 Linux 是否存在非本地 IPv6 地址。失败还输出固定异常类型与阶段。仅有 loopback 的机器直接运行 `qad.py` 原正例仍会失败，不能以重跑或延长探测期限解决这一前提缺失。

## P2/P3 路径证据

`khor-peer --observe-network` 的每个 `_network.before/after` 现在包含
`route_evidence`。它是脱敏的本地观测，记录 `route_generation`、`route_state`、
`selected_executor`、`selected_egress`、最近一次 `fresh_redial_ms` 和认证重连计数。
`tests/network/diagnostic_harness.py` 会移除地址和 Relay URL，并将 path id 变成
不可逆的短指纹，然后输出 `khor.netlab.evidence/v1` 报告。报告固定带有
`real_device_verified: false`，所以 loopback/netlab 结果不会被误标成 iPhone 或
跨网验收。撤权和离线必须由实际夹具在动作完成后写入场景事件，没有事件时保持
`not_recorded`。

报告还包含两个 fail-closed 合约。`route_contract.stale_to_fresh` 需要观察到旧
路径的 `stale` 状态后，`route_generation` 严格增加、且新拨号选择不同的 path
指纹。`route_contract.fixed_route_policy` 需要 netlab wrapper 在每个样本写入
`_network.route_policy`，并验证 `selected_executor` 与 `selected_egress` 没有
静默改投。未提供这些观测时合约保持 `not_recorded`，不会伪造通过。

## 专用端口观察器

这是 Linux 测试夹具，不是产品日志。`LD_PRELOAD` 指向编译后的观察器，`KHOR_TEST_UDP_GATE` 指向本人所有的普通控制文件。不能用于用户进程或非本轮测试目录。

旧 ABI 保持三个本机字节序 `u64`，共 24 字节。观察模式的第一个值为 `3 | (PORT << 16)`，后两个值为发送消息尝试数和字节数。发送计数包括失败的系统调用，不代表线上的数据包数量或交付。

可选 40 字节格式保留前 24 字节，再加两个 `u64`，分别记录来自指定源 UDP 端口、系统调用成功的接收消息数与字节数。零字节消息计入成功消息，非指定端口、失败调用和 `MSG_ERRQUEUE` 不计入。GRO 可能合并报文，因此这些是接收消息计数。观察器不读取或记录载荷，不改变返回值。

```python
import struct
control.write_bytes(struct.pack('QQQQQ', 3 | (port << 16), 0, 0, 0, 0))
# 运行隔离子进程后读取同一文件
mode, tx_attempts, tx_bytes, rx_messages, rx_bytes = struct.unpack('QQQQQ', control.read_bytes())
```

收到 UDP 不证明 TLS 完成或在原生三秒探测期限内收到了 `OBSERVED_ADDRESS`。产品 `--observe-network` 只给布尔映射状态及业务连接计数，不输出映射地址。跨网结果必须另外检查实际业务路径，不能以报告 ready 或观察器接收成功替代。

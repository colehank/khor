# 可选 QAD 验证

仅 `auto_direct_relay` 的显式 `qad_port` 启用探测。省略时不发送 QAD，`relay_only` 不接受此字段。目标是配置 Relay 的同一主机与指定 UDP 端口，正常 TLS 证书校验保持。QAD 映射成功不等于跨 NAT 打洞成功。

Linux 隔离目录中运行以下命令，两个结果目录须尚不存在。命令不修改机器网络配置，也不使用公共基础设施。

```sh
cargo build --locked -p khor-cli --features p2p --bin khor-peer
cargo build --locked -p khor-network --all-features --example private-relay
cc -shared -fPIC -O2 -Wall -Wextra -Werror tests/recovery/udp_gate.c -o "$RUNNER_TEMP/udp-gate.so" -ldl
python3 tests/network/udp_observer.py "$RUNNER_TEMP/udp-gate.so" "$RUNNER_TEMP/udp-observer-results"
python3 tests/network/qad.py target/debug/khor-peer target/debug/examples/private-relay "$RUNNER_TEMP/udp-gate.so" "$RUNNER_TEMP/qad-results"
```

`qad.py` 先用 OpenSSL 验证回环 IPv4 / IPv6 SAN，再验证真实 TLS-QAD、同一显式 IP 绑定和经过认证的 status。七个场景包括两种地址族的自动配置开关与默认私有配置，以及 IPv4 严格中继。关闭场景要求专用 QAD 端口的收发计数均为零。固定 iroh-relay 1.7 的 HTTPS IPv6 字面量注册有独立基线问题，未算作通过，见[开发记录](../../docs/architecture/evidence/p24/qad-development.json)。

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

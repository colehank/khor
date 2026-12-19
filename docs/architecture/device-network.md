# P2.1 · 两台设备的私有连接

`khor-peer` 让两台已明确配对的设备使用稳定节点身份建立经过认证的 QUIC 连接，并交换一次无副作用的状态请求。它不提供远程 Shell、文件或 P1 本机 Runtime 转接。身份、地址和操作授权的分工见[决策0003](../decisions/0003-private-device-network.md)。

## 构建和命令

在构建机执行。默认 CLI 与原有预算检查保持不变。

```sh
cargo build --locked --release --features p2p -p khor-cli --bin khor-peer
cargo test --locked --all-features -p khor-host
python3 tests/network/verify.py target/release/khor-peer /ABSOLUTE/PRIVATE/PARENT/fresh-network-check
```

最后一项要求目标目录尚不存在。它只创建自己的私有测试目录与身份，在回环地址运行真实 CLI 进程。记录位于该目录的 result.json，不能将其当作两台物理设备的通过。

| 命令 | 结果 |
|---|---|
| `khor-peer init DATA` | 显式创建私有目录和身份，返回完整公开节点ID。已有身份只复核，不换号 |
| `khor-peer id DATA` | 只读已有身份。缺失或损坏则失败 |
| `khor-peer pair DATA PEER_ID` | 允许该完整节点ID查询本设备状态 |
| `khor-peer revoke DATA PEER_ID` | 原子移除该配对，现有连接下一次操作也重判 |
| `khor-peer serve DATA BIND_IP:PORT` | 监听一个明确IP，首行JSON给出真实id、地址及direct-private模式。Ctrl-C退出 |
| `khor-peer probe DATA BIND_IP:PORT PEER_ID PEER_IP:PORT [COUNT INTERVAL_MS]` | 一次握手，同一连接查询1～128次，间隔0～20000ms。输出每次成功JSON，任何失败非0退出 |
| `khor-peer probe-hints DATA BIND_IP:PORT PEER_ID` | stdin每行一个IP:PORT，最多16行。保留主Endpoint，逐次替换提示、重新握手并查询，每行输出ok/false。失败后仍接下一行，EOF或第16行完成后退出，有任意失败则非0 |

IPv6地址用 `[IPv6]:PORT`，绑定端口0可自动分配。拒绝通配、多播和IPv4广播地址。提示只接受IP，不接受域名、Relay URL或附带其他服务的ticket。pair只对状态查询授权，不代表整网发现权或执行权。完整ID应通过已经可信的渠道核对，不能仅信任陌生地址给出的ID。

## 两台机器独立验收

在两台机器各选一个**新的测试数据目录**，父目录由本人拥有。不要使用已安装Khor或本机Runtime目录。用相同候选二进制、相同源码/lock，保存各自SHA-256。以下变量由验收者指定，命令不会寻找或改动旧配置。

```sh
# 两台机器分别执行。PEER_BIN为本次候选绝对路径。
"$PEER_BIN" init "$DATA"
"$PEER_BIN" id "$DATA"
# 核对交换完整ID后，两边分别允许另一端。
"$PEER_BIN" pair "$DATA" "$OTHER_ID"
# 服务端先运行，BIND是本机明确IP和测试端口。
"$PEER_BIN" serve "$DATA" "$BIND"
# 另一端运行。LOCAL_BIND可用明确IP:0，HINT来自服务端首行地址。
"$PEER_BIN" probe "$DATA" "$LOCAL_BIND" "$OTHER_ID" "$HINT"
```

成功响应的 reply.node 必须等于期望服务端ID，reply.subject 必须等于真实拨号端ID，operation为status。对调角色再运行，证明两台均可按自身身份被认证。TLS握手成功不等于已获授权，未配对方不得得到上述业务JSON。

1. 在第三个新目录初始化一个未配对身份，只在发起端允许目标。请求应失败，服务端不返回状态。用一个已配对但错误的目标ID连接同一地址也应失败。
2. 用 `probe ... 3 5000` 获取第一笔成功后，在服务端另一进程运行 revoke。该原连接下一笔应失败，新连接也应失败。重新pair后可再连接。再在发起端revoke目标，出站也应拒绝。
3. 使用 `probe-hints` 保持拨号进程和Endpoint。先向stdin写旧地址的一行并收到成功。停止服务端，用**同一DATA**在第二个IP或端口启动serve，id必须不变。再向原拨号进程stdin写新地址，必须获得同一node的新成功响应。可通过管道或控制进程分两次写入，不必预先知道第二个地址。
4. 在同一进程先送已失效的旧提示，再送新提示。前者失败应明确输出ok=false，后者仍能成功。结束后进程非0，保留旧失败。该场景验证提示替换与重连，不声称现有业务流已无缝迁移。
5. 停服务后复查身份；并发init的成功者应得到同一个ID。私钥文件必须0600、目录0700。用独立测试目录做损坏/丢key、symlink/FIFO及坏配对表的拒绝，不能在真实数据目录破坏密钥。

状态查询每次最多5秒，连接闲置30秒或总长300秒后会关闭。长间隔人工操作应重新启动查询进程，不能把连接过期算成换地址恢复成功。probe-hints在等待下一行时不保留旧QUIC连接，但保留主拨号Endpoint和内存寻址组件。旧地址被其他身份占用时，原握手失败可在原5秒内用同身份、同网卡的隔离出站通道补连一次；新通道采用临时本地UDP端口，按设备/当前提示复用，有并发和生命周期上限。成功行transport字段只在本机显示是否隔离和实际本地地址，不进入远端业务载荷。它不是旧socket迁移。第16行有效结果正常退出；零行EOF只代表没有执行请求。

## 范围与留证

本阶段只运行明确的私有直连模式。无DNS/Pkarr/mDNS公开发布，无公共/自建Relay、端口映射或静默回退。不能直达时明确失败，不能为了让演示成功接入生产服务。两台主机的端口/防火墙/地址必须本来可达，本工具不修改网络配置。

保存准确提交/tree、Cargo.lock和二进制哈希、OS/绑定与提示变化、每步结果、原始失败、服务端重启前后ID和客户端持续进程标识。业务输出只有公开ID和固定状态，证据脱敏后再入仓库；私钥、配对数据目录和个人日志不入仓库。

终端接管属于P2.2，单会话/单机器临时分享与在途撤权属于P2.3，Relay/Peer Relay、借网、跨网恢复和旧I/N保护属于P2.4。其余继承要求依[网络继承审计](network-inheritance.md)保持未结，回环或两机直连成功不会扩大为完整网络优化验收。

## 本轮结果

2026-12-20，源码 `7263a911ebf9122b2bccf92d55c96258f4c79bfd`。Turing 全84个跟踪文件与该提交逐文件SHA-256一致。两台独立Linux x86_64机器使用同一份dev构建、仅strip-debug的冻结产物，SHA-256为 `a1f10294f96edce154fd1d4de3cddc8fe5d9df5462f72c8d181664e9d34da080`，44,176,584字节。它不是Release性能候选。

协调者独立完成同网段IPv6双机验收，脱敏结果如下。

- 双向authenticated status，两端响应的node/subject均与真实身份一致。出站未配对拒绝，只有发起端单侧配对时服务端也拒绝。
- 服务端撤权后，同一连接下一笔与新连接均被拒。重新配对后同一连接连续128笔通过。
- probe-hints保留同一拨号Endpoint。先成功，关闭旧服务后旧提示明确失败。同服务身份换到第二个真实IPv6、保持同一端口，再输入新提示到收到匹配的业务回复单次85ms。该值包含观察通路，不含等待旧提示失败，只是一个样本，不是p95或跨网恢复指标。
- 原地址换成另一个身份时，错误目标身份的握手不接受；核对并明确改配正确身份后才通。
- 8进程并发init的成功者得到同一ID。目录/密钥权限、损坏/丢钥、FIFO、symlink和wildcard拒绝均通过。

开发侧在Turing私有隔离目录通过全feature检查和Clippy、8项真实QUIC/持久化回归及9组真实CLI进程验证。默认工作区回归包含架构依赖检查。P0 release CLI为539,152/1,048,576字节，峰值RSS2,308/8,192KiB，预热后中位数由GNU time的10ms精度报告为0ms，原200ms上限保持；该短命令在tmpfs执行，不能与旧NFS加载耗时直接解释为速度提升。

原P1真实进程/回执故障注入回归也通过。随后增强的真机组合发现，旧地址被其他身份占用时，原拨号进程首次新提示可能被旧缓存影响而失败。错误身份仍被拒绝；之前换地址的单项成功不能替代这一组合。隔离出站适配已使原组合回归固定20个独立轮次全部通过，原失败函数保持逐字不变。另有11项Host回归、1项真实TLS隔离容量/淘汰回归、全feature Clippy及增强后的9组CLI验证通过。修复后的准确候选仍需独立双机复验，不能沿用前述旧候选结果。

依赖政策的最终记录见后续验证证据。本阶段结果只覆盖上述认证、拒绝、提示替换和状态业务；公共Relay、跨NAT、真实终端、临时分享、借网与能耗仍未验。

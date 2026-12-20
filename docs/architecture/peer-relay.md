# Peer Relay

先复用 iroh 的自定义传输承载，随后接入显式转发许可和终端。载体不是执行设备或借网出口，中间设备不获得最终会话写权。

## 有界载体适配

`khor-network/peer-relay` 是默认关闭的可选 feature，使用固定 iroh 1.7 的 `unstable-custom-transports` 公开接口。当前没有 CLI 启用入口，不会改变默认私有、自动直连或严格中继配置。没有新增上游实现补丁或解析版本，额外直接依赖均为锁内的 `iroh-base`、`n0-watcher`、`noq-udp`。共享 vendor 门同时审计启用的原生接口。

实现依据是固定历史 `609cf5c1c` 的 `crates/net/src/carry.rs::{Links,attach_if,detach_attached}`。保留长度前缀、UDP 队列满时丢弃、载体代次匹配与取消，移除旧选路策略和无界历史表。不会复制旧 ACK 或 Noq 选路补丁。

| 行为要求 | 当前边界 |
|---|---|
| 单个 Endpoint 的载体数 | 活跃及关闭中的读写任务合计最多 8 个，每个目标一个当前代次。收尾未完成时继续占名额，不能用连续替换绕过上限。旧 owner 无法清理新代次 |
| 队列和帧 | 每个发送队列与共享接收队列各 32 帧，每帧最多 16 KiB。内存有界，不为发送占满等待整个业务截止 |
| 生命周期 | 每次最长 300 秒固定租期，流量不续期。入队、出队、写帧及 flush 前都现场核对代次与期限，不依赖定时任务先被调度。替换、关闭 Endpoint 或丢弃 Attachment 都取消读写，包含阻塞的 flush |
| 停止确认 | `Attachment::close` 最多等待 500ms 收尾。成功后载体读写任务已经退出，失败必须向调用方报告 |
| 迟到数据 | 入队和出队均核对目标及代次，已排队的旧帧也不交给新代次 |
| 绑定 | 一个 factory 同时只有一个接收 Endpoint，禁止悄悄替换已有 inbox |
| 接收元数据 | 每个自定义接收槽重置完整 RecvMeta，不继承其他 IP 传输的 ECN、源地址或目的 IP |
| 权限 | 本适配不签发权限。Host 必须先完成真实对端认证、两腿显式许可和会话授权，再调用 attach，并在撤权时关闭对应 Attachment |

自动测试位于 [carrier.rs](../../crates/network/src/p2p/carrier.rs)。运行 `cargo test --locked -p khor-network --all-features carrier::tests`。真实传输用例在 IPv4、IPv6 分别建立 A→M 与 M→B 两条原生 QUIC 流，M 转发不透明字节。内层 Endpoint 禁止 IP 和 Relay，只通过载体交换一笔请求，验证 A/B 原身份以及冒充 M 失败。其他用例验证阻塞写入取消、容量回收、固定到期、另一目标保持可用、旧帧与旧 cleanup 被围挡。延迟后台清理、旧 IP 元数据和连续替换的容量绕过均先复现失败，随后由独立负例保护。到期的发送与已排队写入也单独验证。CI 的全特性 Rust 测试会运行这些入口。

这只是第一片组件验收，不等于终端或转发授权已交付。两台独立机器、真实 PTY 一次生效、过期/撤销、手动关闭后零转发、故障恢复、Peer Relay 选路策略与移动端能耗仍需后续证据。HTTPS IPv6 字面量的独立上游限制见[自建 Relay](self-hosted-relay.md)，不能放宽证书校验来绕过。

# 0003 · P2.1 私有设备身份与直连

2026-12-20。依据[网络继承审计](../architecture/network-inheritance.md)和[模块边界](../architecture/workspace.md)。

## 选择

复用 crates.io **iroh 1.7.0**，固定 `=1.7.0`，上游提交 `21eba9a79aacee3542db5ca2e820c8414e36f26f`。实际解析的 iroh/noq 同族版本与校验和由 Cargo.lock 固定。没有引入旧 vendor、定制选路器或修改 QUIC/密码实现。

Network 的 `p2p` feature 使用 Minimal preset 和显式 RelayMode::Disabled，只绑定用户指定的单个 unicast IP。复用上游 MemoryLookup，按完整 EndpointId 替换内存地址提示，再按身份拨号。不会启用 N0 preset、公共 DNS/Pkarr、mDNS、Relay 或自动端口映射，也不自动从旧配置导入服务。编译选择上游默认使用的 tls-ring-ml-kem 和 Apple 快速发送，关闭 metrics、portmapper 等非本阶段必需的默认 feature。编译进依赖的组件不等于运行时启用该服务。

当前只实现已知可达 IP 的认证状态请求。跨 NAT、家中继、公共/自建登记点、自动发现、Peer Relay、SSH、完整换网和历史 I/N 恢复策略仍依继承审计在后续阶段验证。本阶段不宣布移除旧产品的保护。

## 边界

- Network 管理 iroh 端点、稳定身份和 Unix 私有文件读写。Host 将完成 TLS 握手的 connection.remote_id 绑定到 Trust 的设备允许集。请求中没有用户名、调用主体、Session 或本机 cookie。
- 配对是本机管理员对完整公钥 ID 的明确允许。发起端和响应端都检查，不用首次连接自动信任。只允许双方已配对的状态查询，没有远程文件、导出、Shell、终端或任务执行权。
- 同一连接的每次操作都重新读取当前配对表。状态响应在该读取判定处授权，响应只含协议版本、两端公开 ID 和固定操作名。撤销完成后新判定不再返回状态。跨时段操作、在途有副作用操作和长活流的撤权由 P2.3 单独定义。
- EndpointId 与地址独立。新地址通过上游 MemoryLookup::set_endpoint_info 覆盖应用提示，并显式传给connect。iroh自己的内部连接/路径缓存继续由上游维护，替换提示不声称清空所有历史状态。旧地址被另一身份占用的组合回归证明，仅更新lookup或再次传EndpointAddr都不保证新提示首次成功。
- 原Endpoint始终保留。显式IP提示改变且尚未发送业务时，在原5秒期限内直接选择隔离出站连接，不先等待可能耗完整个期限的旧主通道握手报错。它仍用同一身份、同一显式网卡，另分配临时UDP端口，只把当前设备的新地址交给本代iroh MemoryLookup，空入站ALPN、不启动accept、不发布或回退到公共服务。初始提示仍走主通道，没有0-RTT、重放业务或循环重拨，也不靠固定休眠赌旧缓存清除。P2.4在macOS再次复现原补连策略耗尽期限后采用此收紧，见[失败记录与回归](../architecture/device-network.md#失败与限制保留)。
- 设备锁和地址代各自独立，坏目标不占另一设备的拨号锁。隔离端点只在同设备、同提示这一代复用，不退回陈旧主通道。Client持有成功通道的租约，旧代仍被使用时不拆除，关闭和最后租约释放后回收。含活跃旧代和关闭中的端点全局最多4个，设备状态最多128个。名额满时只淘汰没有Client租约的闲置代，在原期限内等待其关闭释放；全在用时明确拒绝。关闭先标记停止新拨号，再关闭主端点与已登记的隔离通道，未完成登记的通道在取消时回收。
- CLI的transport.isolated和transport.local_addresses只是本机诊断。远端status载荷不含本地IP/端口。恢复时可能换本地UDP端口，不能称为旧socket无缝迁移；该取舍以原组合回归、健康并存连接和同提示连续新连测试约束。后续上游提供可靠逐地址隔离接口时应替换此小型适配。
- 独立 `khor-peer` binary 位于现有 CLI 包，需显式 `--features p2p`。默认 `khor-cli demo` 不链接或启动传输栈，P0 的1 MiB、8 MiB RSS、200ms预算保持。Core 和 Session Host 的传输依赖禁令保持，Host/Network 的既有 Headless 角色允许该可选依赖。没有新增本地依赖边或工作区成员。

## 身份和配对存储

必须显式 `init DATA`。它创建或复核当前用户拥有的0700目录，使用 getrandom 生成 iroh SecretKey，私钥文件0600。初始化持有内核文件锁，竞争者可能收到 busy，成功者必须得到相同 ID。身份对象没有 Debug/Serialize，原始密钥缓冲会清零。没有从已安装 Khor 读取密钥或复用 P1 cookie。

`identity.id` 记录公开 ID，私钥丢失、长度错误、标记不符、权限放宽或链接文件均拒绝。显式重复 init 不静默换号。首次初始化若在写入密钥后、标记前中断，显式 init 可以补齐匹配标记。所有文件用 O_NOFOLLOW/O_NONBLOCK 打开后核对普通文件、owner、权限、链接数和大小，FIFO 不等待写入者。临时文件与最终记录都只在私有目录内写入，fsync、原子 rename 和目录 fsync 完成后才报告成功。

配对表只允许固定 peers.json 文件，与本机 ID 绑定，最多128项。未知字段、坏版本、坏身份或损坏记录使授权失败。读写 API 不接受任意文件名，不能覆盖 identity.key/admin.lock。持久化不为抵抗同用户恶意进程、整目录回滚或管理员权限而设计，私钥丢失需要明确恢复，而不是沿用旧配对表创建新身份。

## 资源与验证

最多16条并发连接/握手，每条最多8个同时接收的双向流，没有单向流。握手和每次状态请求各有5秒总期限，流读取上限1024字节，空闲30秒，连接最长300秒/128次操作。最后一笔回复在原请求期限内等待确认再关闭。文件工作使用独立 blocking worker，最多4个并发名额，已超时的真实文件调用未返回前不释放自己的名额，避免 NFS 卡住网络 worker 或不断补开任务。

这些限制用于这个有界状态接口，不是重调历史选路参数或网络性能收益证明。CI 除默认回归外显式编译/测试 p2p feature，并用真实 CLI 进程验证拒绝、撤销、服务重启和同一拨号 Endpoint 更新地址。[验收方法](../architecture/device-network.md)列出源、产物和两台设备的独立验收。相同机器回环通过不替代两台真机验收。

## 全目标依赖政策

CI仍检查全feature、全目标解析图，不为了Unix首批实现而隐藏Windows/Wasm传递依赖。15个新增许可证只按crate和精确版本增加例外，全球允许列表保持Apache-2.0、MIT、Unicode-3.0。实际归档校验和、SPDX表达式和逐项额外许可见[复核清单](../architecture/evidence/p21/dependency-review.json)，[自动检查](../../tools/architecture/check-network-policy.py)逐项核对Cargo.lock与metadata。ring的表达式为Apache-2.0 AND ISC，只额外允许ISC；没有重新解释上游许可证或忽略许可证文件。

[公告RUSTSEC-2026-0543](https://rustsec.org/advisories/RUSTSEC-2026-0543.html)说明chrono所有版本均不再维护、没有修补版。2026-12-20核对crates.io，兼容的iroh1.7.0、netwatch0.20.3和wmi0.18.4均为最新稳定版。netwatch固定源码 `900a2e64d244f21bbf0dfd610506d511fae5a45a` 的[清单](https://github.com/n0-computer/net-tools/blob/900a2e64d244f21bbf0dfd610506d511fae5a45a/netwatch/Cargo.toml)直接在Windows依赖chrono，且wmi默认启用chrono，禁用wmi的feature不能移除前一条非可选依赖。此时为移除它引入vendor或重写接口监听不符合本阶段范围。

只对该一个公告设临时例外，保留其诊断为note，其余漏洞、unmaintained、来源、yanked和许可证检查继续执行。脚本在cargo-deny前验证chrono必须是crates.io的0.4.46，每条实际启用的进入边必须来自netwatch0.20.3或wmi0.18.4，并且全部为 `cfg(target_os = "windows")`；两类父包均须存在。同名其他版本、新父包、非Windows边或SPDX/归档变化均失败。P2.1 首批仅支持 Unix。Windows 客户端的增量复核见下文。2027-01-31是复核提醒，届时输出提醒，不因日历单独阻断不相关变更。

升级上游、移除chrono、改变平台支持或依赖路径时重审并尽可能删除例外。不得全局关闭unmaintained，不能用这份维护状态例外忽略chrono未来的其他安全公告。自动检查另有四个负控制，分别验证版本、父包版本、新父包和非Windows可达变化会被拒绝。


### 2026-12-20 ACP 增量复核

SDK schema 引入 serde_with 3.25.0 后，Cargo 全平台 metadata 通过 std／alloc 的
`chrono_0_4?/…` 弱特性转发保留一条 optional chrono 边。该包实际启用的特性为
alloc/default/json/macros/std，chrono 适配器未启用。真实 Cargo 逆向树中，Linux 与
Apple Silicon 均无 chrono；Windows 仍只有原 netwatch／wmi 父边。

复核清单只登记这一个精确源、版本和归档校验和，绑定 optional／别名／依赖声明、
完整启用特性及其定义，并限定 serde_with 仅从 Session Host 可达。启用 chrono 适配器、
强特性转发、改成必选、额外版本／来源或进入其他工作区角色都会失败。检查还执行
三目标真实 cargo tree，验证 metadata 休眠边与实际编译可达性一致。原 Windows 父边、
chrono 版本、安全公告、全局许可和 unmaintained 政策维持原值。

源码复核和原始逆向树见 [ACP 增量证据](../architecture/evidence/p42/native-dependency-policy.md)。


### 2026-12-29 Windows 客户端增量复核

复核 [RustSec 原公告](https://rustsec.org/advisories/RUSTSEC-2026-0543.html) 时，
RUSTSEC-2026-0543 仍为停止维护的信息公告，覆盖所有 chrono 版本，无已修补版本。
本次不改变豁免、版本、适用范围或 2027-01-31 复核提醒。

[ADR 0017](0017-windows-task-client.md) 允许显式启用 Windows 终端任务客户端。
本次实测默认 Windows CLI 正常依赖树不含 iroh、netwatch、wmi、chrono 和 khor-protocol。
显式启用 tasks 后，chrono 0.4.46 仅经 netwatch 0.20.3 和其依赖 wmi 0.18.4 进入
iroh 1.7.0，再由 Network、Host、CLI 引用。全特性下 Linux x86_64 和 macOS arm64
均无 chrono 逆向路径。

依赖门同时检查原三目标反向图和 Windows 默认 CLI 实际正向图。它要求 P2P 显式启用，
Windows 只开放身份管理、限定任务调用和终端接续，Host 在接受入站请求前拒绝服务，
路由命令仍要求 Unix。十个负例覆盖默认依赖、平台与特性、服务准入和命令白名单。
原生 Windows 测试仍须独立验证拒绝路径。新增平台、扩展权限或分发前须重新评估。

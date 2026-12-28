# 性能预算

[架构验收](principles.md) · [检查脚本](../../tools/architecture/check-cli-budget.sh) · [决策依据](../decisions/0001-architecture-checks.md)

## P0 · 当前阻止合并的指标

在 Linux x86_64 上使用仓库固定的 Rust 工具链、默认 release 配置和 GNU time。所有样本执行相同的 `khor-cli demo 'Khor 中文'`，逐次核对输出、退出状态与 5 秒超时。CI 在 Ubuntu 24.04 的本地文件系统运行。

```sh
cargo build --locked --release -p khor-cli
bash tools/architecture/check-cli-budget.sh target/release/khor-cli
```

| 指标 | 初始参照值 | 上限 | 测量方法 |
|---|---:|---:|---|
| 可执行文件 | 538,752 字节 | 1 MiB | release 产物原始文件大小 |
| 峰值 RSS | 2,192 KiB | 8 MiB | 预热和随后五次独立进程的最大值 |
| 预热后命令耗时 | 70 ms | 200 ms | 先运行一次，再取五次进程墙钟时间中位数，GNU time 精度 10 ms |

参照数据来自 2026-12-19 的 Turing，CLI 行为沿用 `b4b4e4952`。文件大小和峰值来自首批八次运行，预热后中位数来自随后首次执行检查脚本。Turing 从网络文件系统加载程序，耗时包含文件系统开销。初始上限留有环境差异余量，目的是拦住大幅退化。任何错误输出、超时或采样缺失也会失败。

这些数字只描述当前短命令。增加耗时操作时，保留可比的固定样例，并为新工作负载另建基线。脚本中的上限是实际执行值，变更时同步记录依据。

## P1 起的实测要求

| 工作负载 | 必须记录 | 可立即判定的失败 |
|---|---|---|
| 空闲节点与一万条历史会话 | 进程数、内存、空闲 CPU、唤醒、出入流量 | 仅为历史记录启动宿主 |
| 1、10、50 条活跃 PTY | 分角色内存、进程组总内存、创建和交互延迟 p50/p95 | 多个视图重复创建同一执行进程 |
| 关闭最后一个视图、卸载插件 | 订阅数、定时器、后台任务和进程数 | 已关闭视图仍持有订阅，或空闲插件被意外启动 |
| 升级、重连、结束宿主 | 旧镜像引用、宿主与 Shell PID、输入回执 | 兼容升级导致原会话丢失、输入重复、最后引用释放后无法回收镜像 |
| 反复换网与长时间运行 | 业务首个成功请求耗时、队列深度、流量、内存趋势 | 缓冲无限制增长或未经许可转投其他设备 |

在相同系统、构建配置和负载下对照候选与基线，保留提交、命令和原始样本。Linux 进程组优先合计 PSS，macOS 单独记录物理占用。分开统计 Khor 与实际智能体、Shell 的开销，避免把多进程共享页重复相加。

这些场景在对应功能交付时确定各平台的数值预算。没有真实宿主、网络与客户端的阶段不填模拟数字，也不将缺少的验收标记为已通过。

## P1 · 首个 Linux 基线

真实 Unix Node／PTY 宿主的空闲、10000 条合成历史、1／10／50 路及镜像引用释放已经建立 [实测基线](runtime-validation.md#2026-12-19-linux-x86_64-实测)。原始 `/proc` 数据、分角色 PSS／RSS、创建和交互分位数、采样限制及复现命令一并保留。该数据来自隔离 tmpfs 的短测；不能当作持久盘、跨平台或长稳门通过。原 P0 CLI 上限保持不变。

## CLI package dispatch 的体积证据

插件目录安装与升级让 `khor-cli` 增加了 package directory 的校验和事务发布路径。
为保持 P0 的 1 MiB 上限，只对 `khor-cli` 和 `khor-runtime` 的 release profile 使用
`opt-level = "s"`，不改变 workspace 默认值，也不放宽预算。命令行为和 JSON 输出保持不变。

在同一台 macOS 构建机上的 size diff 如下。Linux x86_64 的门禁仍以
`tools/architecture/check-cli-budget.sh` 的原始产物检查为准。

| 构建 | CLI 文件 | `.text` | 备注 |
|---|---:|---:|---|
| `origin/rebuild`，默认 release | 977.3 KiB | 476.3 KiB | 既有基线 |
| package directory，默认 release | 997.3 KiB | 488.4 KiB | 超出 Linux 预算 |
| package directory，`khor-cli` 与 `khor-runtime` 使用 `opt-level = "s"` | 951.7 KiB | 443.7 KiB | 低于 1 MiB |

`cargo bloat` 显示新增体积主要集中在 `read_package_source`、`install_source` 和
`upgrade_source`。目录枚举同时保留路径、符号链接、额外文件和总大小检查，避免通过
删除安全边界来换取体积。Linux CI 通过后再把该测量作为当前提交的门禁证据。

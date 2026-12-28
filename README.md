# Khor · rebuild

Khor 以用户任务为中心，在授权范围内协调设备、资源、智能体和插件。访问、执行与网络出口可以分别选择。

重建分支已有 Unix 和 Windows 本机 Node、独立 PTY 宿主、[Windows 接续 Linux Shell 的命令行客户端](docs/decisions/0017-windows-task-client.md)、稳定设备身份、认证终端、限时分享、显式自建 Relay 与持久任务。终端 CLI 在控制视图仍获授权时续期。输入与成果按原请求核实。图形客户端继续分批接入。P2.4 自动直连与已配置 Relay 的[业务恢复](docs/architecture/business-recovery.md)已接入固定单包候选并补单向故障、冷备用和连续故障回归，仍有独立实机恢复边界红例，尚未完成验收。[活跃终端回探](docs/architecture/active-direct-reprobe.md)提供显式试用开关，默认策略与移动成本另验。[Peer Relay](docs/architecture/peer-relay.md) 已接显式双跳授权、真实终端 CLI、首连分段诊断与默认关闭的握手重叠试验，跨网成本仍须实测。新增默认关闭的[单个授权候选接管试验](docs/architecture/single-peer-fallback.md)，仅在原业务停滞时准备固定 Peer Relay，不重放输入。多候选选路、SSH 与移动端另行验收。原版应用保留在 [main](https://github.com/colehank/khor/tree/main)。

## 运行首个 Task

在构建机上进入仓库根目录。Rust 版本和组件由 [rust-toolchain.toml](rust-toolchain.toml) 指定。

```sh
cargo run --locked -p khor-cli -- demo 'Khor 中文'
```

预期输出为 `Measure text @ demo-node/document → lines=1 chars=7 bytes=11`。

## 检查工作区

```sh
cargo arch
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --workspace --locked
cargo build --release --locked -p khor-cli
# Linux x86_64，使用 GNU time
bash tools/architecture/check-cli-budget.sh target/release/khor-cli
cargo deny --locked --workspace --all-features check
```

`cargo arch` 检查声明的本地依赖和完整解析图中的传递依赖，工作区测试也会执行它。最后一项需安装 [cargo-deny](https://github.com/EmbarkStudios/cargo-deny/releases/tag/0.20.2)，首次运行需获取公告库。

## 本机 Runtime 验证

在构建机使用独立私有目录。下面的验证脚本只操作自己创建的节点、宿主与 Shell，保留测试记录供复核。

```sh
cargo build --workspace --locked
mkdir -m 700 "$PWD/runtime-lab"
python3 tests/runtime/verify.py target/debug/khor-node target/debug/khor-session-host "$PWD/runtime-lab/check"
# Linux release 资源测量；10000 条合成历史记录不创建工作进程
cargo build --workspace --release --locked
python3 tests/runtime/resources.py target/release/khor-node target/release/khor-session-host "$PWD/runtime-lab/resources"
```

`khor-node serve DATA HOST_BINARY` 提供显式数据目录入口，`khor-node request DATA OP_JSON` 用于无敏感数据的开发调试。OP_JSON 是命令行参数，可能被进程列表看到，不能用它投递密码、密钥或私人终端输入。正式客户端应直接使用协议库连接私有端点，并按回执状态处理输入。丢失写入答复时，Runtime CLI 会输出带原请求号和只读核实操作的 `unknown` JSON，并以非零状态退出；不会自动重发业务写入。协议、支持范围和实测见 [本机 Runtime](docs/architecture/runtime-validation.md)。

## 从这里开始

- [Khor 愿景](docs/VISION.md) 从一项跨设备任务出发，说明产品目标、架构原则和分阶段验收标准。
- [架构验收](docs/architecture/principles.md) 对应每条约束、检查入口、性能预算和后续阶段需要补充的证据。
- [五个领域与 Host](docs/architecture/workspace.md) 说明代码目录、执行路径、依赖约束和扩展方式。
- [架构总图与会话模型](docs/architecture/rebuild.md) 说明任务在哪里执行、谁能操作，以及断线后怎样接回原会话。
- [选型记录](docs/decisions/README.md) 区分已确定方向和待验证方案。
- [私有设备连接](docs/architecture/device-network.md) 提供 P2.1 的稳定身份、配对与两机认证命令。
- [远端终端](docs/architecture/remote-terminal.md) 提供 P2.2 的显式会话授权、CLI 接续与输入回执。
- [临时分享](docs/architecture/temporary-sharing.md) 提供 P2.3 的指定主体、限时资源与分权服务入口。
- [持久任务](docs/architecture/durable-tasks.md) 提供 P5.1 的权威存储、显式受权执行、版本溯源与原号核实。
- [网络继承审计](docs/architecture/network-inheritance.md) 对照旧网络能力、补丁退出条件和 P2 分阶段验收。
- [技术尽调](docs/research/README.md) 汇集上游源码调查、替换条件与验收用例。

![设备连接、资源归属和开放插件接口](docs/architecture/rebuild.svg)

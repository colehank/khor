# Khor · rebuild

Khor 以用户任务为中心，在授权范围内协调设备、资源、智能体和插件。访问、执行与网络出口可以分别选择。

重建分支已经有可运行的 Rust 骨架。示例在单个进程里执行，使用本地身份标签和内存中的授权。真实 P2P、图形客户端和持久任务仍在规划中。原版应用保留在 [main](https://github.com/colehank/khor/tree/main)。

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

## 从这里开始

- [Khor 愿景](docs/VISION.md) 从一项跨设备任务出发，说明产品目标、架构原则和分阶段验收标准。
- [架构验收](docs/architecture/principles.md) 对应每条约束、检查入口、性能预算和后续阶段需要补充的证据。
- [五个领域与 Host](docs/architecture/workspace.md) 说明代码目录、执行路径、依赖约束和扩展方式。
- [架构总图与会话模型](docs/architecture/rebuild.md) 说明任务在哪里执行、谁能操作，以及断线后怎样接回原会话。
- [选型记录](docs/decisions/README.md) 区分已确定方向和待验证方案。
- [技术尽调](docs/research/README.md) 汇集上游源码调查、替换条件与验收用例。

![设备连接、资源归属和开放插件接口](docs/architecture/rebuild.svg)

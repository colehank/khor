# ACP 依赖政策增量复核

基线：`1b5207f9f`。Rust 1.100.1；`cargo metadata --locked --all-features`，未过滤产品图。

SDK 5.9.0 → schema 1.25.0 → serde_with 3.25.0，只有 Session Host 可达。
serde_with 默认特性是 std/macros，schema 另启 json。解析图特性为：
`alloc, default, json, macros, std`。其中 std/alloc 只弱转发 `chrono_0_4?/…`；
chrono_0_4 声明为 optional、无默认特性、仅 serde 适配能力，本次未启用。
Cargo 原始 metadata 仍列出该休眠进入边，旧检查误将它视为新增活动父边。

精确 serde_with 源、版本、校验和、声明和特性定义登记于
`p21/dependency-review.json`，不添加安全或许可例外、不改锁中版本。

真实命令（同一完整工作区、同一锁）：

```sh
cargo tree --locked --offline --all-features -i chrono --depth 1 --prefix none --format '{p}' --target x86_64-unknown-linux-gnu
cargo tree --locked --offline --all-features -i chrono --depth 1 --prefix none --format '{p}' --target aarch64-apple-darwin
cargo tree --locked --offline --all-features -i chrono --depth 1 --prefix none --format '{p}' --target x86_64-pc-windows-msvc
```

前两个输出为空。Windows 仅：

```text
chrono v0.4.46
netwatch v0.20.3
wmi v0.18.4
```

检查继续拒绝非 Windows 活动边；新增反例覆盖 optional 变必选、显式启用 chrono、
弱转发改成强转发、源／版本／第二版本及新增工作区角色。还保留原字体与上游补丁全部
负例，并执行原 registry advisory mirror、归档和反向补丁审计。复核不构成分发合规确认。

独立 Linux 验证（固定 cargo-deny 0.20.2，Rust 1.100.1）：原脚本在同一锁上
以 `chrono parent version changed` 失败；修复后政策脚本及 21 项图负例通过，
完整产品 `cargo-deny --locked --workspace --all-features check` 的 advisories、bans、
licenses、sources 全过。`vendor_policy.py --deny … --offline-advisories` 完成实际
上游镜像检查、反向补丁／归档核验，并由真实 cargo-deny 拒绝 vte 和 iroh 的
隔离测试公告；`cargo test --locked --offline -p khor-architecture` 的三个边界测试通过。
`Cargo.lock`、`deny.toml`、CI 步骤均未改变。

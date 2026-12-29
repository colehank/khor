# 真正的远端 CID 缺失

固定 `noq-proto 1.7.0` 标准包 SHA256 为 `554fa94a7dd9ef63d7b2dbf7d851466945d4ee6a0f76f512dba1f3a406d2a872`，由独立的 [`tools/architecture/upstream-audit/Cargo.lock`](../../../../tools/architecture/upstream-audit/Cargo.lock) 固定 registry 来源和 checksum。产品现已使用 vendored Noq；本夹具仍重放精确发布的上游标准包，不以根 `Cargo.lock` 推断其 registry checksum。测试入口是其 `src/tests/multipath.rs::regression_delayed_path_cids_blocked`，这与先前只达到 `MaxPathIdReached` 的 32 次路径容量夹具分开。

上游夹具执行真实 Noq 协议握手，暂扣一个携带 `PATH_NEW_CONNECTION_ID` 的已编码 datagram。握手完成后首次 `open_path` 因远端 CID 尚未到达而失败。只给现成测试增加精确的 `RemoteCidsExhausted` 枚举断言，不修改 Noq 实现或产品依赖。随后释放 CID datagram，原连接开闭路径成功，并检查废弃后的迟到 `PATH_CIDS_BLOCKED` 不触发 `PROTOCOL_VIOLATION`。这是受控协议状态/报文丢失测试，不是 OS UDP、iroh actor 或真实 PTY 整体通过。

[重放入口](../../../../tests/recovery/upstream_cid.py) 校验标准 archive 的 SHA256 与独立 audit 锁文件 checksum，在新建私有目录展开，仅加强该断言，运行精确测试名并检查确实执行一项且通过。不会以任意非零、空测试集或错误文本当作成功。历史 Rust 1.100.1 开发构建已执行通过，[记录](noq-cid.json) 不含真实设备资料。

```sh
# 构建机自己的 CARGO_HOME、CARGO_TARGET_DIR；NEW_PRIVATE_LAB 必须尚不存在。
# 独立 audit workspace 获取精确发布 archive，不依赖产品 vendored 构建填充缓存。
cargo fetch --locked --manifest-path tools/architecture/upstream-audit/Cargo.toml
python3 tests/recovery/upstream_cid.py \
  --crate "$CARGO_HOME/registry/cache/index.crates.io-1949cf8c6b5b557f/noq-proto-1.7.0.crate" \
  --lab "$NEW_PRIVATE_LAB"
# 冷缓存可显式加 --fetch，只按标准包自带锁文件取测试依赖。
```

固定 Noq 的 `Connection::open_path` 在缺 CID 时构造立即拒绝的 `OpenPath`，其 `path_id()` 为 None。iroh 准备逻辑对 None 有界返回，不关闭唯一主路、不增加配额、不无限排队。此分支与路径名额耗尽共享相同的拒绝入口，但不能用一个错误名称冒充另一个。端到端的准备/取消与权限边界仍由 Khor 故障回归另行验收。

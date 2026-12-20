# 旧地址交接的测试端口保留

固定基线为 `d28b32abec8bad11a4d9e8adbabea50b95069d35`。原 `peer.rs` 两个地址变更用例关闭 B 后，立即把已释放的匿名 UDP 端口交给 C。这个间隙并不保留端口，其他并发 `bind(:0)` 可以先得到它。CI 仅记录了 `network ready failed at transport_bind`，未保留原始 errno，不能追溯断言当时具体由哪个进程抢占。

受控红测在独立私有 netns 中进行。B 关闭后，仅在该空间内把匿名端口范围暂限为旧端口，独立 UDP `bind(127.0.0.1:0)` 确实得到 X。C 随后在原 `tests/peer.rs:31` 失败，临时诊断显示底层 `AddrInUse` / errno 98。没有更改宿主网络或端口范围。

修正只在 Linux 测试夹具保留 `127.0.0.1:P`，让 B/C 在标准 Linux 回环范围的 `127.0.0.2:P` 交接。旧地址和 B 的新地址都经同一个 reservation 分配入口，期间不直接对 `.2:0` 分配端口，以免新地址在另一个用例交接时抢走其旧地址。reservation 一直存活，其他 fixture 的 `127.0.0.1:0` 或 wildcard 匿名绑定无法抢走 P。每个并发 fixture 单独由内核分配 reservation，端口不同，不硬编码端口或假设系统匿名端口范围。其他平台不假设支持回环别名，沿用原 `127.0.0.1` 设置。

同条件绿测确认竞争的匿名绑定被 reservation 拒绝，恢复原私有空间端口范围后，C 占旧地址、B 换同 IP 的新端口，以及原测试的首次新提示、后续四次复用、健康 peer 和主 Endpoint 保留断言全部通过。没有重试绑定、延长预算或改变业务断言。

新增 `replacement_ports_stay_reserved_without_colliding_with_parallel_fixtures` 核对两个并发 reservation、同端口不同回环地址共存与 wildcard 抢占被拒。`occupied_explicit_udp_bind_does_not_fall_back_to_another_port` 核对产品对确实被占用的指定地址仍失败关闭，不能偷偷换端口。匿名端口由内核在真实绑定时选择，产品无需采用测试的交接技巧。

验证使用 Rust 1.100.1。14 项 peer 集成测试、50 轮 `cargo test --locked -p khor-host --all-features --test peer hint`、格式和 Clippy 均通过。这里只修复已证实的夹具窗口，不声称改变网络恢复能力。

复审后把 B 新地址也纳入 reservation，避免 `.2:0` 抢占别的用例。最终版本另过 14 项 peer 测试，以及明确 `--test-threads=2` 的 30 轮两组 hint 并行复验。

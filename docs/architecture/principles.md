# 架构验收

[愿景](../VISION.md) · [模块边界](workspace.md) · [性能预算](budgets.md) · [决策 0001](../decisions/0001-architecture-checks.md)

## 当前在 CI 执行的检查

| 约束 | 可运行的证据 |
|---|---|
| 新模块须明确依赖范围，领域由 Host 组装 | [声明检查](../../tools/architecture/tests/dependencies.rs) 检查工作区成员、过期规则、本地路径和依赖方向，覆盖改名、可选、平台、开发和构建依赖 |
| Network 不依赖会话或 IPC | Windows 的 `p2p` 仅可从[专用适配器](../../crates/network/src/p2p/windows_io.rs)导入 Protocol 私有文件接口。[声明检查](../../tools/architecture/tests/dependencies.rs)拒绝其他平台、默认激活、开发或构建依赖以及反向依赖 |
| 轻量模块不能间接引入指定重型库 | [传递依赖检查](../../tools/architecture/tests/footprint.rs) 按真实包名遍历全特性解析图，报告越界路径。新增成员缺少策略会失败 |
| 发现能力不启动插件，使用时复用，释放注册表时销毁 | [Runtime 测试](../../crates/runtime/src/lib.rs) 记录初始化与释放次数，覆盖未使用的插件 |
| 授权限定主体、设备、资源、操作与期限 | [Trust 测试](../../crates/trust/src/lib.rs) 和 [CLI 集成测试](../../apps/cli/tests/task.rs) 验证越权、撤销后重用旧快照及设备离线时不得转投其他目标 |
| 当前可执行程序符合预算且给出正确成果 | [Linux release 验收](../../tools/architecture/check-cli-budget.sh) 测量文件大小、峰值内存和耗时，核对 UTF-8 示例输出 |

以上行为测试使用进程内的可信调用者。远程身份验证和跨进程恢复需要独立验收。

## 修改依赖时

1. 在 `Cargo.toml` 声明依赖。新增成员同时登记直接依赖和角色。用 `cargo arch` 运行两组测试。
2. 检查失败时按报告的依赖路径定位引入点。优先将平台或传输适配放到对应入口。若确需调整已有边界，附上[决策记录](../decisions/README.md)、允许的样例和必须继续拒绝的反例。
3. 用 `cargo test --workspace --locked` 复核行为。变更进程、性能、协议或 CI 时也要核对对应验收。各项命令见 [README](../../README.md)。

| 角色 | 传递依赖约束 |
|---|---|
| Core | 禁用图形栈和传输栈。应用于 Runtime、Trust、Resource Graph、Workbench、文本示例和未来的 Protocol |
| Headless | 禁用图形栈。应用于 Network、Host、CLI 和未来的 Node |
| SessionHost | 禁用图形栈、传输栈及除 `khor-protocol` 外的 `khor-*` 依赖 |

图形栈检查匹配 `gpui`、`zed`、`wry`、`tauri`，传输栈匹配 `iroh`、`noq`，包括以短横线或下划线分隔的同族包。架构工具本身显式豁免这组限制。检查覆盖 Cargo 能解析的包，无法衡量任意新库的大小，也看不到运行时动态加载的原生库。Session Host 已有 [独立 PTY 宿主](../../apps/session-host/src/main.rs)，依赖边界与真实进程测试同时检查。

## 随功能一起交付的验收

| 阶段 | 增加的真实场景 | 通过条件 |
|---|---|---|
| P1 进程 | 同时启动多个客户端，再断开、升级节点并重接 | 同用户同数据目录只有一个业务节点。兼容升级保留原 Shell PID，输入不重复，宿主退出后回收旧镜像 |
| P2 连接与信任 | 两台真实设备换网、断中继、临时分享并撤权 | 业务请求恢复，访客只能使用获准的会话，过期后实际写入被拒绝 |
| P3 资源 | 两名访问者读取同一执行机的资源清单 | 各自只见获准项目。设备离线和授权变化后，旧快照不能继续执行 |
| P4 工作台 | 多个视图接入同一会话，切换后关闭 | 原宿主保持唯一，已关闭视图的订阅回收，发送前能辨别只读和离线 |
| P5 任务 | 已接单后重启，执行成功后丢失回执 | 恢复原任务，按原请求核对结果，外部副作用不重复 |
| P6 扩展 | 第三方插件超时、崩溃或运行中撤权 | 宿主保持响应，未经授权的结果不会写出，停用后资源释放 |

每个阶段在功能落地时补上可复现的测试和证据。手工场景记录提交、设备、条件、结果和失败日志。上表的待验场景不计入当前 CI 通过范围。

## 合并条件

[Rebuild quality](../../.github/workflows/rebuild-quality.yml) 对目标为 `rebuild` 的 PR 和该分支的 push 运行。GitHub Ruleset 单独要求 `Rebuild quality gate` 通过，检查来源为 GitHub Actions，并要求分支跟上基线。该工作流不执行发布。

修改检查名时先让新旧检查同时运行，更新仓库规则并核对生效后再移除旧名。可用 `gh api repos/colehank/khor/rules/branches/rebuild` 核对远端实际规则。规则和测试代码本身的改动仍需审阅。

### macOS 检查的调度与验收

为减少两次 macOS 排队，仓库所有者触发的本仓 `rebuild` push 或所有者发起的本仓非 fork PR 可在一台受管 Mac 上顺序执行 [ACP Runtime](../../tests/ci/native-runtime.sh) 和 [桌面](../../tests/ci/macos-desktop.sh) 检查。其他来源保留 GitHub 托管的两项 Mac 检查。两条路径共用脚本，Ubuntu ACP 和 Windows 等原门禁都要通过。

签发作业只检出固定提交 `9b5fccad4e4e8a206f4c52f2c6a02a02d3b8a175` 的 `scripts/build_bridge.py`。沿用现有证书和工单，由受信 bridge 复核来源，绑定产品提交（PR 使用 head SHA）、执行仓库 main 提交和本轮请求号。执行仓库先验签，再按 `probe/runtime/desktop/all` 分流。应先在 `khor-build` 部署支持此组合的 fleet，签发后若调度失败、走到普通 probe 或缺少任一实测步骤，质量门禁必须失败。

运行 `python3 tests/ci/rebuild_route.py` 可离线检查来源、命令路径、回执和跳过规则。该测试使用模拟回执。真实验收还需在签发作业的摘要中打开执行链接，核对 `admit` 与唯一的 `Rebuild macOS` 作业，确认源码 SHA、请求号、机器标签和两项原生检查均匹配。不得把测试脚本或文档变更作为运行证明。

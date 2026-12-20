# 浏览器内部切片 · 2026-12-20

[边界](browser-egress.md) · [决策](../decisions/0015-browser-egress.md)

本轮验证既有 Host 的私有租约、真实 Noq 出口、原生 WebKit 内容和按需控制桥。GPUI 同机入口与物理跨机的受控服务暂停／恢复已通过，物理换网尚未覆盖，不将其标为 P4.4 完成。所有身份、目录、服务和内容都是独占测试资源；受控 HTTP 目标只监听出口机器的 loopback。没有改系统代理、DNS/hosts、信任库或用户网络。

## 已执行样本

macOS ARM64 为访问端 A、Linux x86_64 为出口 C。两端明确配置 `relay_only`、同一个指定 V3 中继，bind/hint 均为 `relay`，不允许 IP 或其他设备回落。浏览器使用保留测试域名，Host 将其精确 authority 映射到原授权的 C loopback IP:port；不是由访问端 DNS 解析目标。

| 操作 | 租约准备 | 原生加载及快照 | 结果 |
|---|---:|---:|---|
| 首个明确选择 | 2417 ms | 6125 ms | 实际内容加载，640×480／577 文字像素 |
| A Host 重启，原 scope 只读重接 | 1635 ms | 未启动原生导航 | 保留原 scope，标记 GET 仍为 1 |
| C 撤销重授后查询旧 scope | 1474 ms | 未启动原生导航 | 明确 403，标记 GET 仍为 1 |
| 用户明确新选择 | 2080 ms | 5214 ms | 实际内容加载，577 文字像素；标记 GET 为 2 |

一次样本，不是分位数或可用性保证。时长来自访问端单调时钟，原生时长包含私有测试进程启动、实际加载和快照。C 独立保存两次有效 `/marker` GET 的计数；此计数不是全部 TCP 尝试或无效 HTTP 路径的审计。配套同机整合夹具另外统计 TCP accepts，未授权准备为零，原 scope 重接不发业务请求。

出口测试二进制 SHA-256：`f172ab6fb265b8eb2d8a0a706701f1d18354da06ef01dd4ac0a1b5ac57515cde`。Host 核心来自已验证的管理 API 组合（与 rebuild `a20f02e21` 的该路径相同），原生内容使用本轮 SDK。跨机样本直接调用私有管理租约和真实 SDK，没有经过新增 Rust 应用持有者或 GPUI 入口。源代码、平台二进制和原始日志在独占验收目录保留，公开记录不含机器地址、用户路径、临时身份或代理凭据。

Linux Rust 1.100 上，Desktop 可选 `browser` 路径 28 项测试和 Clippy 通过；其中三项 browser_client 测试覆盖匿名管道分包、容量、退出回收及六种失效／明确重试组合。旧实现的延后事件确定触发额外 mount／navigate，先红后绿。该管道夹具不模拟成 WebKit 或远端授权实测。Mac Rust 1.95 已构建真实 Host；核心 1.95 门未变。普通 Desktop 默认不开 browser，不引入浏览器常驻线程。

## 两端复验

### 已授权出口的只读清单

后续入口通过 `BrowserChoices::load` 访问显式选定的既有 Host 私有管理目录，不创建身份或 Endpoint，也不扫描用户目录。清单只包含本机已配置引用、经出口当前授权核实的项；每项绑定访问设备、出口及其代次、精确 authority 和原 scope。列出不建立目标 TCP，也不发页面请求；打开时仍须重新核验授权。没有管理连接时只能由用户明确选择本机模式，借网显示不可用。

一次清单最多检查 16 个引用，管理端同时只允许一次发现，使用四秒总截止。每波最多两个探针，保留四个策略检查槽中的业务容量，各波均分预算，结果保持配置顺序；前一波全部静默也不会占用后一波的份额。条目多时单项的冷连接预算会减少，未确认不等于无权，也不会替用户换出口。取消请求同时丢弃这两个探针，未核实项不作为可选出口。原 scope 不能用于更换 authority，撤权后重授不能复活原选择。

Rust 1.95 的真实 Noq／私有管理测试已覆盖空清单、未授权零目标请求、授权后的只读列出、撤权重授及撤回配对；额外静默 UDP 对照验证首波全失联后仍列出两条正常入口、顺序稳定、无目标预拨，以及在发现未完成时既有授权前台流量仍可传输，取消后管理入口可继续只读查询。这些测试沿用必需 Linux 门中的 Host 全特性测试。本段不代表 GPUI 入口已经验收。

### 手动两端验收

先从同一候选构建 `khor-route`，Mac 另用 `build_probe.py --entry view` 构建真实内容 fixture。每台机器各自创建 0700 私有目录和 0600 显式中继配置；Mac 的私有根路径短于 65 字节，避免 Unix socket 平台长度限制。只交换公有设备 ID 和 `manifest.json` 元数据，不复制私钥或代理密码。

两端各在自身目录初始化一次，已有 `data` 时脚本拒绝创建新身份：

```sh
python3 tests/browser/remote_view.py --route "$ROUTE" --root "$LAB" --network "$NETWORK" init
```

C 在自己的私有目录启动目标及 Host；保存自己的进程号以便结束，A_ID 来自 A 上一步的输出。此进程必须持续运行，授权绑定当前服务所有权：

```sh
python3 tests/browser/remote_view.py --route "$ROUTE" --root "$LAB" --network "$NETWORK" \
  provider --accessor "$A_ID"
```

把 C 的 `manifest.json` 作为元数据复制到 A 的私有目录。A 明确加载一次；凭据只从 Unix 管理租约到匿名 stdin，不进入 argv、URL、文件或打印输出：

```sh
python3 tests/browser/remote_view.py --route "$ROUTE" --root "$LAB" --network "$NETWORK" \
  consumer --manifest "$MANIFEST" --probe "$PROBE"
cp -p "$LAB/selection.json" "$LAB/original.json"
```

A 每次 consumer 结束会关闭自己创建的 Host；C 保持运行。原选择仅准备、不发 GET：

```sh
python3 tests/browser/remote_view.py --route "$ROUTE" --root "$LAB" --network "$NETWORK" \
  consumer --manifest "$MANIFEST" --probe "$PROBE" --original "$LAB/original.json" --prepare-only
```

C 按 manifest 的 resource 及原 A_ID 撤销并重新授予同一操作，均仅操作该隔离身份：

```sh
"$ROUTE" --network "$NETWORK" grant-exit "$LAB/data" "$RESOURCE" "$A_ID" "$A_ID" 0
"$ROUTE" --network "$NETWORK" grant-exit "$LAB/data" "$RESOURCE" "$A_ID" "$A_ID" 600000
```

A 用原号核实，必须明确拒绝且不启动原生导航；C 标记计数不增加。之后去掉 `--original` 和 `--denied` 才是用户明确新选择，允许第二次 GET：

```sh
python3 tests/browser/remote_view.py --route "$ROUTE" --root "$LAB" --network "$NETWORK" \
  consumer --manifest "$MANIFEST" --probe "$PROBE" --original "$LAB/original.json" --denied
```

任何未知或失败都保留原选择及计数，不自动重跑加载命令。结束时只停止自己创建的 provider，确认其 Host 子进程退出，再移除自己的临时 `data` 身份；保留二进制和脱敏证据到独立复验结束。

## GPUI 按需入口的同机样本

macOS ARM64 上，两个独立私有 Host、真实 Noq、打包的 WebKit helper 和真实 GPUI 窗口已通过同机整合。只用合成内容和 loopback 目标；测试目录在专用构建用户的持久盘，Linux 核心回归在独占 tmpfs，不能据此比较磁盘或内存性能。

| 动作 | 目标 GET 增量 |
|---|---:|
| 无选择／无出口授权 | 0 |
| 明确本机模式：正常、空文档、HTTP 503 | 3 |
| 明确选择已授权出口 | 1 |
| A 停机、同身份重启，用户明确 Retry | 1 |
| C 撤权、重授，旧 scope 明确 Retry | 0 |
| 关闭旧页，用户明确新选择 | 1 |
| 控制窗口关闭后再次明确打开 | 1 |
| 缺管理连接，明确本机模式 | 1 |

合计八次预期 GET。A 停机和原 scope 准备不会自动重载；C 重授不能复活原选择。候选修正前，真实撤权阶段错误显示为站点失败；同一失败的 `unconfirmed` 管道负例先红，退休原生票后完整流程通过。QA 的只读队列围栏返回先前命令处理后的真实状态，避免用旧的 Unknown 充当重试已拒绝。

原选中文本任务在刷新、浏览器打开和关闭期间保留，没有创建 Runtime Node。原生内容进程具有实际 800×632 外窗；控制窗口从自身渲染生成 PNG 并完整解码，明确没有显示器截图。该图片是 GPUI 控制界面，不冒充内容窗口像素；内容组件之前的像素样本见上文。控制窗口关闭以及主工作区正常关闭都不留下 helper；未配置管理连接的本机模式另外通过。

复跑仅在独占 Mac 构建／测试目录执行，使用同一锁文件：

```sh
cargo build --locked -p khor-desktop --features browser,qa
cargo build --locked -p khor-cli --features p2p --bin khor-route
xcrun swiftc -module-cache-path "$LAB/swift-cache" tests/desktop/owned-window.swift -o "$LAB/owned-window"
python3 tests/browser/desktop.py --desktop target/debug/khor-desktop \
  --route target/debug/khor-route --window "$LAB/owned-window" --root "$LAB"
```

`LAB` 必须已是当前用户的 0700 短私有目录，构建的 `TMPDIR`／缓存也在自己的目录。脚本只启动和结束自己的进程，成功后移除自己的临时身份，保留日志与图片；失败保留私有资料供复核。它调用相同的 UI 动作与真实窗口生命周期，尚未验证物理鼠标触达。窗口检查工具只查询明确 PID 的窗口元数据，helper 还需同时匹配独占缓存路径及父进程，退出判定不把裸 PID 复用当作存活。

## 同域数据与四路原生窗口补验

冻结产品提交 `7689f6d8a` 后，仅增加验收夹具，在 macOS ARM64／Rust 1.100.1 运行；[脱敏计数](../../tests/browser/evidence/2026-12-21-native.json)。真实内容组件仍为同一份 `BrowserViewController`，未增加测试用生产开关。

`data_isolation.swift` 创建同一个 `borrowed.test` origin 的两个借网 profile 与一个本机 profile，每个 store 都非持久且对象不同。先对借网和本机分别写入同名不同值 Cookie，确认各自正例与双向隔离；未访问用户的默认 store。本机这一部分使用公开 Cookie store API，没有本机 DNS／网页往返。两个借网 profile 则经过真实认证 CONNECT 代理：同一 profile 两次实际 GET 均带自己的 Cookie，第二次新 WebView 保留 localStorage；新 profile 的第三次 GET 没有旧 Cookie，localStorage 为空。目标共收到三次 GET，代理认证三次，凭据未送达目标。这不是本机与借网 localStorage 全路径互通性证明。

```sh
python3 tests/browser/build_probe.py --root "$PROBE_LAB" --entry data
python3 tests/browser/data_isolation.py --probe "$PROBE" --root "$LAB"
```

两个根目录均须预先创建为当前用户的 0700 私有目录，`PROBE` 为上一命令输出的程序。夹具退出时关闭自己的窗口和服务器，并移除自己的临时凭据配置。其余观察数据供复核。

另一个仅限已解锁 Mac 构建机的 ignored 测试通过真实 `BrowserClient::open` 同时打开四个打包内容 helper，四页均 Ready，受控 loopback 目标恰好四次 GET，第五路同步拒绝。释放客户端后，严格匹配本测试父进程与独占目录的 helper 数为零、临时 profile 为零，没有创建 Runtime Host。这一项是本机模式原生窗口，并非四个 GPUI 工作区或四路跨机借网。

```sh
cargo test --locked -p khor-desktop --features browser,qa \
  four_real_windows_are_bounded_and_drop_reclaims_helpers_and_profiles \
  -- --ignored --nocapture
```

在同一轮单样本中，以 25ms 等待间隔执行 `ps`，得到 19 次采样、四个 helper RSS 合计观测峰值 311792 KiB。采样包含 `ps` 执行时间，并非精确 25ms 周期或 OS 高水位；RSS 相加也会重复计算共享页。不含无法可靠归属的 WebKit XPC 内存、工作台、能耗或长稳，不是完整浏览器预算已通过。普通工作台仍不创建这些 helper。新增测试及全部可选特性通过 all-targets Clippy。

物理跨机 GPUI 补验使用独占访问端身份和 Linux loopback 目标，两端严格指定 V3 `relay_only`。五次访问端 Host 启动中，四次在 `relay_registration/no_connected_relay_observed` 明确失败，一次只启动 Host 的探针在 2.883s ready、无直接 IP 广告后正常退出。没有发送页面 GET，未改投本机或其他出口。失败原因尚未确定；不能把只读启动成功当成 GPUI 跨机恢复完成。

## GPUI 物理跨机的显式中继对照

在保留上述失败证据后，经明确许可，停止自己的原服务，以新隔离身份显式配置源码 `vendor/iroh/src/defaults.rs` 中的 USW1 公共 V3；两端仍为 `relay_only`，没有运行中自动改投其他出口。产品二进制仍为冻结的 `7689f6d8a`，不是后续提示修复版。macOS 的真实 GPUI／打包 WebKit 访问独立 Linux 出口，目标只监听 Linux 自己的 loopback；[脱敏阶段计数](../../tests/browser/evidence/2026-12-21-peer-gui.json)。

| 明确动作 | 界面结果 | Linux 目标累计 GET |
|---|---|---:|
| 首次选择出口并打开，9.417s | Ready | 1 |
| 仅暂停自己持有的 C Host，用户 Retry | 出口未确认 | 1 |
| 恢复 C 原 PID，只观察 | 仍未确认，没有自动加载 | 1 |
| 用户 Retry，13.072s | Ready | 2 |
| C 撤权后 Retry，4.685s | 出口未确认 | 2 |
| 同身份重授后用原 scope Retry，1.679s | 原选择仍未确认 | 2 |
| 关闭旧页，用户明确新选择 | 新 scope／Ready | 3 |

A 原文本任务、Host 身份及 C 原 Host 进程保持，没有创建 Runtime Node。阶段计数来自 C 夹具 stdout，最终三次 GET 另存为 `target-count.json`；目标断言没有收到 Proxy-Authorization。仅生成自己 GPUI 控制窗口的 PNG，不是其他窗口或内容页面截图。时长是单轮单样本，不是性能分位数；暂停用 SIGSTOP／SIGCONT 作用于夹具直接拥有的子进程，不是物理 Wi-Fi 换网、丢包率或 Noq 底层恢复保证。退出时仅收尾自己创建的角色进程；正常工作区关闭的验证仍见同机样本。

复跑仍先按前文在 A、C 各自初始化一次。网络配置、身份和规则目录均私有；只交换公有 A_ID 与 C 的 manifest。Linux C 使用有界交互模式，最多保留十五分钟，固定控制只能影响它直接创建的 Host：

```sh
python3 tests/browser/remote_view.py --route "$ROUTE" --root "$LAB" --network "$NETWORK" \
  provider --accessor "$A_ID" --control
```

保持 stdin 打开，在 A 的新私有 GUI 角色目录显式运行；`LAB/data` 必须是前文初始化的同一目录，角色只启动一个访问 Host，不复制身份：

```sh
python3 tests/browser/desktop_peer.py --desktop "$DESKTOP_QA" --route "$ROUTE" \
  --root "$LAB" --network "$NETWORK" --manifest "$MANIFEST"
```

每次只输入一条命令并等待对应输出。C 支持 `status`、`pause`、`resume`、`revoke`、`grant`、`stop`；A 支持 `status`、`retry`、`choose`、`capture`、`stop`。依照表格分别操作并核对 C 的计数；恢复 C 后先只观察，不能直接把下一次手工 Retry 当作自动恢复。`choose` 关闭旧页、重新核验并明确选择，`retry` 始终沿用原 scope。A 的只读队列围栏仅核实先前操作结果，不重发导航；任何失败都不得自动重跑页面命令。所有 GUI 动作经 QA 调用同一实现，未测试物理鼠标触达。收尾后确认自己的进程退出，再清除自己的临时身份，保留二进制及脱敏证据供独立复核。

## 尚未覆盖

未执行物理换网／中继切换后原连接恢复、任意网页／所有协议隔离、DNS 预取、本机与借网 localStorage 全路径隔离、四路跨机借网窗口、完整 WebKit XPC 预算／能耗／长稳、物理鼠标及完整无障碍验收；没有输出逐连接的路径诊断，中继结论依据显式隔离传输配置、无直接 IP 广告与成功业务。当前借网仍限定单 ASCII DNS origin、GET、无页面 JavaScript。撤权不能收回已经送达的页面数据；原号核实与原选择重接不意味着允许再次加载。按需入口不代表 P4.4 全部范围已经完成。


## 四窗口验收的站点边界

四窗忽略测试使用独占 loopback 标记页。旧夹具在 accept 后串行等待完整请求头：一条尚未发送头的预连接会阻塞其他请求，预连接 EOF 的 unwrap 还会结束整站点。因此超时不能直接归为原生导航或事件错误。

站点现在最多同时处理 8 条连接，每条头部限 8 KiB、总等候 3 秒；EOF、无效头和写失败只影响该连接，完成的任务及时回收。计数只含接入/完整请求/响应/EOF/期限/容量及客户端 Content 状态，不记录 URL、身份或页面内容。四窗口验收保留原 30 秒、4 Ready、恰好 4 个标记 GET、第五窗口拒绝、helper/profile 清零断言，并新增恰好 4 个已写响应断言。它先建立一条受控闲置预连接，确定性覆盖该边界。

旧站点下两项无 GUI 用例及真实四窗均变红；原生末态是接入 1、完整 GET 0、响应 0、四个 Loading。修复后 Mac ARM64 连续 10 轮四窗通过，采样 helper RSS 最大 315392 KiB，未归因 WebKit XPC。六轮还观察到真实 WebKit 额外连接 EOF，由新站点独立处理。无 GUI 用例覆盖闲置、EOF、超大头和连接容量释放；在 Linux 也运行。此修正仅涉及验收夹具，不改产品导航、代理或事件处理，也不将受控红例冒充所有历史自然超时的唯一根因。

# 浏览器与独立出口：开发切片

[ADR 0015](../decisions/0015-browser-egress.md) · [执行设备与出口](execution-routing.md)

P4.4 正在实现。页面/出口意图、真实固定 CONNECT、认证代理及同用户管理租约已有验证；产品原生浏览器窗口和物理换网尚未交付，不能把此片当成完整借网浏览器。P3.2/P2.4 交叉恢复条件继续单列。

## 已有接口

Workbench `browser::Page` 保留 URL、明确出口、导航与挂载代次。网络状态更新不导航、不更换活动页、不将旧页面事件应用到新选择；已出错页面不会因旧完成事件自动变回成功。同名视图关闭重开也必须拒绝上一次挂载的结果。这些类型只做关联，不是授权票据。

Host `PeerHost::prepare_browser_exit(exit, hint)` 复用已附着的路由 Endpoint，不自建第二个身份端点。访问者 A 直接借 C 时，C owner 用既有 `grant_route_exit(resource, A, A, ttl_ms)` 明确授予固定目标 CONNECT；GET grant 不会替代它。准备请求只读取当前授权，不拨目标 TCP；无权不能借此探查服务。

准备结果 `BrowserBinding` 固定 C 身份、resource/generation/IP:port、A 本机配对代次及 C 原 grant 的域分离摘要；不暴露原 grant、凭据或身份私钥，也不持久化它。`page_exit()` 只向视图模型提供关联选择。`connect()` 通过标准 HTTP CONNECT 新建一条流，C 在 TCP 拨号前复核原 scope，在连接后及传输中继续核对当前授权。撤销再重授或重新配对不复活旧绑定，需要用户明确建立新的选择。

连接调用只建立通道，不缓存或重放应用请求。Drop 关闭这一条 Noq 连接、driver 与活跃权限监测并释放流额度，不关闭共享 Endpoint 或无关会话。A 侧权限无法继续核实也会关闭流；`access_blocked()` 不是 C 撤权的最终证明，更不证明请求没有执行。C 撤权或到期可能表现为通道关闭，调用方保留不确定结果，不能重发原输入。

控制建立仍限五秒，C 原四流、双向各 1 MiB、三十秒与约 100ms 复核保持不变；A 同样占既有四流额度。仅活跃流有监测，准备对象不轮询。首片不提供任意域名解析或转授权，不改变旧 GET/CONNECT 的 wire 或持久格式。新浏览器先用有权的准备动作确认支持，旧端不支持时拒绝，不先向目标拨号，也不静默改走本机。

## 复现

使用独占 0700 工作目录与 TMPDIR；本机只编辑源码，实际检查在构建机运行：

```sh
cargo +1.95.0 test --locked -p khor-workbench
cargo +1.95.0 test --locked -p khor-host --features p2p --test browser
cargo +1.95.0 clippy --locked -p khor-host --features p2p --all-targets -- -D warnings
cargo +1.95.0 build --locked -p khor-cli --features p2p --bin khor-route
python3 tests/routing/egress.py --route "$CARGO_TARGET_DIR/debug/khor-route" --root "$LAB"
```

Host 三项用例使用真实认证 Noq/HTTP CONNECT、两个独立设备身份和实际 loopback TCP：未授权/错误目标/准备均无目标 TCP 连接；唯一输入按字节到达，半关闭后仍可读取反向应答；C 撤权关闭原流，撤销重授及双侧重配拒绝旧绑定；真实五秒 grant 到期后无应用重发。它们仍在一个 Rust 测试进程内，不冒称独立多机或原生 WebView。既有 egress 脚本另以三个真实 Host 进程验证原 P3.2 路径不回归。

## 原生 API 探针

`tests/browser/{build_probe.py,proxy_probe.py,webkit_proxy.swift}` 只构建和运行独立 AppKit/WKWebView 探针，使用非持久数据存储、随机代理凭据和自有受控目标（默认 loopback）；不打开真实网页或用户 profile，不改系统代理。不验证实际像素渲染，也不代替产品 UI。

在自己的 Mac 0700 目录运行：

```sh
python3 tests/browser/build_probe.py --root "$LAB"
python3 tests/browser/proxy_probe.py --probe "$LAB/ProxyProbe.app/Contents/MacOS/probe" --root "$LAB"
```

默认 ProxyConfiguration 的真实初测出现 loopback 页面成功、代理授权连接为零，严格断言将其判红；该样本不能用于开放借网页。进一步验证显式匹配本地地址、凭据、错误/缺失凭据和代理停止后的零目标请求。未通过前，平台借网能力保持未就绪。后续原生适配还须分别检查 HTTP/HTTPS、导航/重定向、子资源、Cookie/缓存隔离、DNS、WebTransport/WebRTC、取消与未知写入；代理 API 存在并不证明全部流量受限。

## 私有认证代理基础层

`BrowserBinding::proxy()` 仅为这一视图绑定随机 loopback 端口与凭据，不设置系统或环境代理。调用方必须经私有通道交给原生容器，不将密码放进 URL、argv 或日志。此层只接受有认证且目的 IP:port 与原绑定完全一致的标准 CONNECT；错误凭据、其他方法、域名或端口均在远端拨号之前拒绝。代理认证头不传给目标服务。

每个 Host 最多四个视图代理，每个代理最多八个握手，所有活动出口仍共享原四流限制。握手限五秒，转发沿用三十秒及 C 双向各 1 MiB。`close().await` 取消并等待子任务回收；Drop 发出取消，实际清理完成前保留视图配额。没有视图时不启动代理监听、后台任务或定时器。

新增两项真实 TCP/Noq 用例检查凭据、错误目标、半关闭、四视图上限、关闭活动流及八个慢握手的回收；另以实际 libcurl 的标准 CONNECT 完成一次请求。curl 的配置和密码只经 stdin，目标未收到 Proxy-Authorization。原三项授权用例继续通过，Rust 1.95 六项测试及 Clippy 已通过。基础层仍没有原生管理入口或可加载借网页，不能绕过下述平台否决条件。

原生保留域名 `borrowed.test` 的 HTTPS 对照（仅在测试代理内映射到受控目标，不改 DNS/hosts）已通过五项：正确凭据一笔认证 CONNECT/一笔 GET，错误/缺失凭据与代理停止均加载失败、零目标 GET；代理认证 challenge 仅对明确的代理 host/port 提供一次凭据，失败取消。字面本机地址的绕过红例继续保留，页面二次请求、其他协议及真实渲染尚未通过；单域正例不能证明任意网页隔离。

`proxy_for_authority(authority)` 可将一个显式选择的页面 authority 映射到原获准 IP:port。它要求端口与原目标相同，不允许 userinfo，不解析域名；代理仍只接受这个精确 authority，其他 origin 在拨号前拒绝。此映射不改变 C 的目标授权，不提供通配或多源访问。实际 curl 已分别验证 IP authority 和保留测试域名，目标仍是同一个受控 TCP 服务。

## 原生单 origin 对照

`origin_probe.py` 使用真实 Mac WKWebView 和自有两个 loopback HTTP 服务，未限制负控访问七类哨兵路径：样式、图片、iframe、CSS import、srcdoc、页面脚本及 CSS 背景。公开 [WKContentRuleList](https://developer.apple.com/documentation/webkit/wkcontentrulelist) 在首次加载前安装默认拒绝、仅允许明确 origin 的规则，配合原生导航门与禁止页面 JavaScript 后，主文档、同 origin 图片与样式仍通过认证 CONNECT，哨兵零请求；跨 origin 302 被拒，字面本机地址在加载前拒绝且零目标访问。规则编译失败同样不加载。此为单 origin、无页面 JavaScript 的初始范围，不代表任意网页或所有协议已隔离，也未验证像素与物理换网。规则存储仅在测试独占目录，原生数据存储不持久化。

```sh
python3 tests/browser/build_probe.py --root "$LAB"
PYTHONDONTWRITEBYTECODE=1 python3 tests/browser/origin_probe.py --probe "$LAB/ProxyProbe.app/Contents/MacOS/probe" --root "$LAB"
```

## 同用户管理租约

可选 `khor-route serve-browser DATA BIND [RUNTIME]` 在原 Host 上启用 `browser.sock`，普通 `serve` 不增加管理监听。目录要求当前用户私有，socket 要求同 owner、非链接、0600；两侧检查 Unix peer UID。独占内核锁先于旧 socket 清理，第二管理者拒绝且不能移走现有入口。关闭仅按原 dev/inode 清理本次 socket。没有新身份 Endpoint 或同身份自拨。

Host API `BrowserLease::open(DATA, BrowserOpen)` 经有界 HTTP upgrade 建立租约，首次返回仅私有代理凭据和选择 scope，随后只推送合并后的流状态；凭据不进入 argv、URL、公开 API、日志或持久记录。调用者关闭控制连接、进程离开或管理服务关闭，会关闭对应代理及流。最多四个管理连接，准备限五秒／8 KiB，控制记录限 2 KiB，慢控制客户端不产生无界队列；单条状态写入限五秒，写阻塞时仍并行处理控制 EOF／半关闭。

显式新选择使用 `original_scope: None`；原视图重接必须带回原 scope。scope 同时绑定原出口 grant、访问端配对代次与规范化 authority，任何一侧撤销重授／重新配对均不复活原选择，旧 scope 改换 authority 同样拒绝。核实支持和准备不会拨目标 TCP。新授权需要新用户选择，不由后台重连替换。

`ProxyState` 分开记录活跃流数量和最近流事件；它不是当前出口在线或仍获授权的承诺。通道双向 EOF 归为 `closed`（可能是对端期限、撤权或站点关闭，不能断言原因），本机三十秒绝对截止为 `timed_out`，本机无法确认原权限为 `access_blocked`。远端关闭、拨号失败或 C 拒绝而无法区分具体原因时为 `unconfirmed`，不伪称撤权或未执行；EOF 也不是业务成功。流关闭后不继续显示为当前已连接。状态不触发导航或业务重发。

真实管理用例覆盖重复 owner、非私有 socket 拒绝、准备零目标访问、控制 EOF 关闭活动流及端口、原选择接回、两侧授权代次变化拒绝、管理重启。分包读取的半行缓冲归租约持有，取消一次状态等待不会丢已收前缀。两个确定性流测试复现旧行为：取消半行丢前缀、客户端仅半关闭写端但不消费状态导致收尾阻塞；修正后均通过。该层尚未接入产品窗口，物理多机/换网、原生内存与像素验收仍未覆盖。

## 原生内容组件（内部切片）

`apps/desktop/native/browser` 是按需 AppKit/WKWebView 内容组件，不被普通 Desktop 构建或启动加载，没有产品浏览器入口。它要求明确的 local／borrowed 选择；borrowed 仅支持固定 ASCII DNS origin、GET、无页面 JavaScript，拒绝字面/旧式数字地址、本机域、跨 origin 导航、表单、下载、弹窗与文件选择。真实网络仍由原代理授权决定；内容规则和界面 ticket 均不授权。新 origin／出口必须新建组件与非持久 profile，不能修改旧组件转用新权利。

新导航采用新 WebView 对象而复用同授权的数据存储，公共 response 回调也能按对象拒绝旧事件。至多保留一份上次内容到新文档提交；网络丢失停止加载并保留内容，不自行导航。close 取消回调并移除内容，管理租约由调用方同时关闭。DOM 空内容、HTTP 站点错误、导航失败、出口状态未知分别报告，DOM 空不等于像素空白。Shell 的地址编辑、出口确认和进程控制桥仍未交付，不能据此把 P4.4 标完成。

真实 Mac 组件已验证同 origin 文档/图片/样式、跨 origin 302 与本机字面地址拒绝，以及 HTTPS 本机/借网/错凭据/缺凭据/代理停止五项；授权只有一笔目标 GET，三项拒绝均零 GET。TLS 自签名证书固定只在私有 fixture delegate 内处理，产品组件保留系统信任校验。显式像素用例曾因测试视口零尺寸判红，修正实际布局后 640×480 快照含 577 个文字像素；不替代完整窗口、主题、输入、无障碍、预算或物理换网验收。静态 DNS 预取、其他协议的全隔离仍未证实，当前不开放任意借网页。

```sh
python3 tests/browser/build_probe.py --root "$LAB" --entry view
PYTHONDONTWRITEBYTECODE=1 python3 tests/browser/proxy_probe.py --probe "$LAB/ProxyProbe.app/Contents/MacOS/probe" --root "$LAB" --target-host borrowed.test --scheme https --snapshot
```

探针使用自有服务和非持久 profile，不改系统代理、DNS/hosts 或信任库；真实 Host→原生私有管道的整合另行验证，以上代理 fixture 不是三机借网。

## Host 到原生容器的首片

新增内部按需容器经匿名管道接收已有 `BrowserLease` 的凭据和 scope，仍使用同一个内容 SDK。控制记录上限 16 KiB、待输出状态上限 64 KiB、状态写阻塞截止五秒；AppKit 每次只处理一条输入，空闲没有轮询。父管道或窗口关闭即退出；父调用方必须同时释放租约。旧 scope 不能改模式或 origin，导航 ticket 的迟到状态不能改变新页。容器不创建身份、Endpoint 或 Host。

真实 macOS 同机双 Host 的整合已通过：无 grant 时零目标 TCP/GET；授权后非模拟 Noq 流到受控目标、640×480 快照有 577 个文字像素；原 scope 重接不发 GET；撤销重授后旧 scope 拒绝，明确新选择才产生第二笔 GET。实际容器也已加载页面，并在父管道关闭后正常退出。数据只来自隔离身份与合成标记；同机多进程不能证明物理多机、换网或任意页面隔离。工作台入口、地址编辑与出口确认仍未交付。

```sh
python3 tests/browser/build_probe.py --root "$VIEW_LAB" --entry view
python3 tests/browser/build_probe.py --root "$HELPER_LAB" --entry host
PYTHONDONTWRITEBYTECODE=1 python3 tests/browser/host_view.py --route "$ROUTE" \
  --probe "$VIEW_LAB/ProxyProbe.app/Contents/MacOS/probe" \
  --helper "$HELPER_LAB/ProxyProbe.app/Contents/MacOS/probe" --root "$SHORT_PRIVATE_LAB"
```

`SHORT_PRIVATE_LAB` 必须是当前用户的 0700 私有目录；macOS Unix socket 路径有限，夹具要求根路径短于 65 字节。浏览器包对明确的 HTTP 网页使用 WebContent ATS 许可；HTTPS 保留系统 TLS 信任，自签名证书只在私有 fixture delegate 内校验。未测量原生 RSS／能耗／长稳，不据此声称性能预算通过。

## 工作台表面适配（生产切片）

`khor_workbench::browser::BrowserSurface` 是原生内容适配器与工作台之间的
无网络状态契约。它持有当前 `Page` 和导航票据，统一处理导航、位置、网络、内容
和关闭事件，并把旧票据事件交给 `Page` 的代次检查。它不创建身份、Endpoint、
租约或代理，也不执行任何重试。

Desktop 的 `BrowserClient` 已通过 `BrowserSurface` 驱动所有页面状态变化；GPUI
`BrowserWindow` 继续负责地址编辑、明确的本机／借网出口选择、状态展示和用户触发
的 Open／Retry／Focus／Close。未来的移动端或其他渲染器可以复用同一表面契约，
而无需依赖 GPUI 或复制迟到事件防护。

这只是生产接入切片。真实 WebView 生命周期、物理多机借网、移动端原生适配、换网
和能耗验收仍未完成，不能把 headless surface 测试当作完整 P4.4 交付。

## 应用侧租约持有者（内部 API）

Desktop 的可选 `browser` feature 提供 `browser_client::BrowserClient`，普通构建不开启。调用方明确给定 local 或 `BrowserOpen`、URL、已有 Host 的私有目录、私有临时缓存及可信原生 helper；它不创建身份、Endpoint 或 Node。每个打开视图按需启动一个线程，最多四个视图；命令队列四条、状态只保留最新快照。Drop 取消租约和 helper，子进程回收后才释放视图容量。

初次取得的 scope 保留到关闭；Host/原生进程失败只更新状态，用户明确操作才重接，仍核验原 scope；出口失效只接受 Retry，规则见下文。授权重授或 origin 改变不能借旧 Retry 得到新选择。管道记录上限 16 KiB、写入截止五秒、取消半条读取保留前缀。新导航 ticket、原生对象与 Workbench 意图共同拒绝迟到的页面事件；提交后的同 origin 重定向仅更新显示地址，不能改变授权或产生新业务请求。

内部 API 阶段 Linux 1.100 的 Desktop 27 项测试与 Clippy 已通过，新增两项使用私有假 helper 验证分包取消、容量、进程失败后不自动重启及 Drop 回收，不冒充 WebKit 验证。真实原生及真实 Host 证据见上一节，后续 GPUI 入口另行验证；单凭内部 API 不标记 P4.4 交付完成。CI 的既有 Desktop `--all-features` 测试和 Clippy 覆盖可选路径，核心 1.95 门不变。

出口失联或 `access_blocked` 会立即丢弃租约并退休当前原生票。已排队的 loaded、location、site_error、navigation_requested 均不能改状态或重挂；只有当前窗口的 close 仍可结束。失效期间 Navigate 不重接；用户明确 Retry 才核验原 scope、取得新代理并发新票，新授权必须新选择。原租约被确认不可用时也不继续尝试旧凭据。

独立审阅发现旧实现接受了延后事件；真实 BrowserClient 与私有 Unix 管理/渲染夹具先红复现旧事件触发新 mount（约 90 ms），修正后失联／AccessBlocked × 正常 close／明确 Retry 四组合通过。测试还核对原 scope、不保留旧租约及无额外管理请求；这项 Linux 回归不冒充远端授权或 WebKit 测试。

同样退休原生组件自身发出的 `exit_unconfirmed`（例如内容规则未就绪）对应票和租约。该来源也先红复现旧事件触发 navigate，扩展后的三种失效来源 × close／明确 Retry 六组合通过。

必需 Linux quality job 显式运行 `cargo test --locked -p khor-desktop --features browser --lib browser_client`，覆盖 Linux 专用管道竞态，不依赖默认 feature 或 Mac job 间接执行。该命令在开发隔离目录三项通过（测试本体约 0.5 秒）。既有 Mac job 继续全 feature 检查，并用 `build_probe.py` 编译真实内容 SDK、私有控制桥与视图 fixture；编译不冒充像素/网络验收。没有延长任何 CI 截止或删除旧检查。

代理报告 `unconfirmed` 或 `timed_out` 时同样退休原生票并释放旧租约，保留原选择供用户明确重试；不得把代理未确认归成站点 HTTP 失败。这些状态不证明授权已撤销，也不证明请求未执行。五种失效来源与关闭／明确重试的十种组合验证旧 helper 状态和导航意图不能复活当前票，网络事件不会重新发出页面请求。

GPUI 控制窗口分别显示真实页面状态和最近的操作提示。被拒绝的 Open 不能遮住出口未确认、正在加载或已经载入；成功入队的 Navigate、Retry、Focus 清除旧提示，拒绝入队保留未提交草稿。没有网页时 Retry／Focus 明确要求先选择地址与出口。输入区与选项标为「待打开」，「当前网页」始终显示实际持有的出口；改变待选项不会改变现有租约。真实双 Host／WebKit 回归覆盖失联后误点 Open、原 Host 恢复、明确 Retry 成功，原实现页面已经 Ready 却仍显示旧拒绝提示，修正后状态与提示分开且旧提示清除。

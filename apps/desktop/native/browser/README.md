# 原生浏览器内容组件

P4.4 的可选 `browser` 切片，要求 macOS 14+ 与对应系统 SDK。GPUI 工作区按需打开控制窗口，地址和出口由用户明确选择，内容由独立薄 AppKit 容器持有。普通构建默认关闭此特性。[边界与实测](../../../../docs/architecture/browser-egress.md)。

`BrowserViewController` 接收明确的 `BrowserSelection`、调用方的导航 ticket、私有规则目录和状态回调。借网凭据必须来自现有 Host 的 `BrowserLease`，只经私有管道传入；类型和界面 ticket 不授予权限。首次 start、用户明确 navigate、transportLost、close 分开，网络事件不触发导航。关闭时调用方同时释放租约、组件与临时目录。

借网首片为单 ASCII DNS origin、GET、禁页面 JavaScript；拒绝本机字面地址、跨源、表单、下载、弹窗与文件选择。新 origin／出口必须重新选定授权并创建新 profile。DOM 空、HTTP 错误、导航失败和出口未知分别报告；旧 WebView 回调不能应用到新导航。显示层由拥有它的 Shell 提供，不在这里复制地址栏、标签页或全局 token。

系统代理配置不足以证明全协议隔离。DNS 预取、其他协议、预算和物理换网尚未完成，不可据此开放任意借网页。TLS 默认使用系统信任；测试自签名证书仅由 `tests/browser/native_view.swift` 私有 fixture delegate 校验。

`main.swift` 是按需独立容器的内部控制桥。只从匿名 stdin 接收有界 JSON 行，从 stdout 返回导航 ticket 与状态；不从 argv、URL 或文件读取代理密码。输入最多一条交给 AppKit，输出累计最多 64 KiB，堵塞五秒退出；父管道、父进程或窗口关闭即结束。原 scope、模式和 origin 在这次进程生命周期固定，重新挂载只能换原 scope 下的私有代理凭据。地址和出口确认留在 GPUI 控制窗口，原生标题显示来源与所选出口，工作区入口可以找回已有窗口。

Mac 的 `build.rs` 在启用 `browser` 时编译同一份系统 SDK 适配，明确打开网页后才把公开 helper 放入 0700 私有 profile，程序为 0700、元数据为 0600。代理密码仍只经过匿名管道。浏览器包只对 WebContent 声明 HTTP 许可，HTTPS 继续使用系统 TLS 信任；不修改系统代理、证书或用户网络。单元测试启动真正打包的 helper 并核实管道 EOF 后退出。

已有访问端 Host 应显式以 `khor-route serve-browser` 提供同用户管理入口。Desktop 用 `--browser-manager PRIVATE_HOST_DIRECTORY` 选择它，用 `--browser-cache PRIVATE_CACHE_DIRECTORY` 指定自己的缓存。未配置管理入口时，本机模式仍须明确选择，借网显示不可用。普通工作台刷新不会创建浏览器、身份、Endpoint 或 Node；只有用户核验出口才启动有界 IPC 工作，取消或更改来源会取消原核验。

`tests/browser/desktop.py` 经既有 QA 命令机制调用相同 UI 动作，验证真实 GPUI、打包 WebKit、Noq、原任务保留和关闭回收。它用 `tests/desktop/owned-window.swift` 只检查明确进程的原生窗口，并从自己的 GPUI 窗口生成图片；不是物理鼠标触达或显示器截图。QA 构建的只读队列围栏确认先前 Retry 已处理，避免拿旧的 Unknown 当作新拒绝；普通构建没有此围栏。

`tests/browser/host_view.py` 在独占短目录启动两个真实 Host、受控 HTTP 目标和真实 WebKit。它分别验证未授权零访问、实际像素、原 scope 重接无业务请求、撤销重授后旧 scope 拒绝、新明确选择以及容器随父管道退出。`build_probe.py --entry host` 仅生成带测试 ATS 许可的私有 app 包；不是发布打包入口。

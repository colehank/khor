# 原生浏览器内容组件

内部 P4.4 切片；普通 GPUI 构建不加载它，尚无产品浏览器入口。由独立薄 AppKit 容器按需承载，避免给工作台引入另一份 GPUI、Wry 或 Tauri。[边界与实测](../../../../docs/architecture/browser-egress.md)。

`BrowserViewController` 接收明确的 `BrowserSelection`、调用方的导航 ticket、私有规则目录和状态回调。借网凭据必须来自现有 Host 的 `BrowserLease`，只经私有管道传入；类型和界面 ticket 不授予权限。首次 start、用户明确 navigate、transportLost、close 分开，网络事件不触发导航。关闭时调用方同时释放租约、组件与临时目录。

借网首片为单 ASCII DNS origin、GET、禁页面 JavaScript；拒绝本机字面地址、跨源、表单、下载、弹窗与文件选择。新 origin／出口必须重新选定授权并创建新 profile。DOM 空、HTTP 错误、导航失败和出口未知分别报告；旧 WebView 回调不能应用到新导航。显示层由拥有它的 Shell 提供，不在这里复制地址栏、标签页或全局 token。

系统代理配置不足以证明全协议隔离。DNS 预取、其他协议、预算和物理换网尚未完成，不可据此开放任意借网页。TLS 默认使用系统信任；测试自签名证书仅由 `tests/browser/native_view.swift` 私有 fixture delegate 校验。

`main.swift` 是按需独立容器的内部控制桥。只从匿名 stdin 接收有界 JSON 行，从 stdout 返回导航 ticket 与状态；不从 argv、URL 或文件读取代理密码。输入最多一条交给 AppKit，输出累计最多 64 KiB，堵塞五秒退出；父管道关闭或窗口关闭即结束。原 scope、模式和 origin 在这次进程生命周期固定，重新挂载只能换原 scope 下的私有代理凭据。容器没有地址栏、出口确认或工作台入口，不能替代 Shell 的明确选择。

`tests/browser/host_view.py` 在独占短目录启动两个真实 Host、受控 HTTP 目标和真实 WebKit。它分别验证未授权零访问、实际像素、原 scope 重接无业务请求、撤销重授后旧 scope 拒绝、新明确选择以及容器随父管道退出。`build_probe.py --entry host` 仅生成带测试 ATS 许可的私有 app 包；不是发布打包入口。

# 原生浏览器内容组件

内部 P4.4 切片；普通 GPUI 构建不加载它，尚无产品浏览器入口。由独立薄 AppKit 容器按需承载，避免给工作台引入另一份 GPUI、Wry 或 Tauri。[边界与实测](../../../../docs/architecture/browser-egress.md)。

`BrowserViewController` 接收明确的 `BrowserSelection`、调用方的导航 ticket、私有规则目录和状态回调。借网凭据必须来自现有 Host 的 `BrowserLease`，只经私有管道传入；类型和界面 ticket 不授予权限。首次 start、用户明确 navigate、transportLost、close 分开，网络事件不触发导航。关闭时调用方同时释放租约、组件与临时目录。

借网首片为单 ASCII DNS origin、GET、禁页面 JavaScript；拒绝本机字面地址、跨源、表单、下载、弹窗与文件选择。新 origin／出口必须重新选定授权并创建新 profile。DOM 空、HTTP 错误、导航失败和出口未知分别报告；旧 WebView 回调不能应用到新导航。显示层由拥有它的 Shell 提供，不在这里复制地址栏、标签页或全局 token。

系统代理配置不足以证明全协议隔离。DNS 预取、其他协议、预算和物理换网尚未完成，不可据此开放任意借网页。TLS 默认使用系统信任；测试自签名证书仅由 `tests/browser/native_view.swift` 私有 fixture delegate 校验。

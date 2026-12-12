# 前端成熟度审查：2026-12-12

## 范围与证据基线

用户要求全面审查前端稳定性、流畅性与架构，以成熟应用为目标。代码基线是 main `f074cb9b` 加未发布 PR46 的 `88ebb6b79`，本轮分支 `audit/frontend-maturity-20261212`。主仓四条用户未提交内容保持原样，不操作真实 App、宿主或用户会话。静态审查和确定时序检查不能冒充实际 iPhone／AppKit／GPU 测量。

审查使用仓库图先定位，再对固定 worktree 源码核对；图对部分 TSX 嵌套闭包／动态回调没有完整关系，因此没有把“无影响路径”当作无风险结论。下列覆盖是边界和调用链审查，不声称逐行审核所有第三方源码。

| 边界 | 已核对的生产路径 | 结果 |
| --- | --- | --- |
| 启动与平台桥 | main、api 模块求值、native event、window/viewport 全局订阅 | 启动 storage 异常缺口；其余明确原生与浏览器边界 |
| 导航与草稿 | App、SettingsShell、快捷键编辑、通知、原生/搜索/文件入口 | 外部导航未询问草稿，收口到完整 transaction |
| 页面保留 | DetailPane、SessionImportSidebar、窄屏 underlay、列表/ScrollArea | 导入预览双实例；标题发现对正文突变重复测量 |
| 会话与终端 | TerminalPane、xterm 创建/轮询/resize/销毁、atlas、ChatView 历史与流式更新 | 同一 atlas 重复清理；历史精细锚点成本待实测 |
| 异步数据 | transport、目录watch、history source/reader/find/cache、文件 handoff、composer transfer | 账户取消、发现整表乱序缺口；其余已有代际/预算/清理机制 |
| 内容与预览 | FileView、Markdown HTML清理、Mermaid清理、资源预览/下载、Office边界 | 未确认新增注入缺陷；Mermaid缓存与长文成本仍需预算/计量 |
| 公共控件与窗口 | Dialog/Combobox焦点、BrowserPane原生遮挡、设置层级 | 当前Dialog有所有权保护；Browser全局observer存在待测耦合 |
| 检查有效性 | Quality、Lab完整App、独立组件fixtures、历史红日志 | 区分源码/产物、Chromium/WebKit、确定调度与真实事件 |

## 确认问题与本批修复

| 问题 | 触发与影响 | 修复边界 |
| --- | --- | --- |
| 启动存储失败 | localStorage getter/read/write拒绝在 api 静态导入时抛错，React错误边界尚未挂载 | 链接凭据保留在窗口内存，URL清理继续，记忆失败不阻断启动 |
| 取消后继续账户操作 | poll或账户read在途取消，迟到成功继续 usage_configure/onDone | job入口与每个异步边界检查signal；保留真实已提交账户回执供能力失败重试 |
| 发现目录回退 | 两个刷新worker收到完整catalog，较旧回执覆盖新结果 | 初读、刷新、失败回读及更新事件共用新旧catalog接收规则 |
| 导航丢草稿 | 主导航、全局事件/快捷键/通知等绕过设置内部guard | SettingsShell声明当前guard，App批准整组副作用；通知批准前不消失 |
| 导入预览双活跃 | retained列表隐藏但手势底页再挂一个默认列表 | 原列表同时充当返回目的地，实例/过滤/选择/阅读状态只保留一份 |
| 正文更新同步探测 | SDK视口内每次childList都重新找owner、读header几何 | SDK已拥有的内部更新不重新发现；真实resize与替换仍走原所有者 |
| 共享atlas重复清理 | N个同配置terminal将同一atlas clear N次，每次通知所有sharer | 同一已成功清理atlas只clear一次，失败代表允许兄弟重试，每个terminal仍refresh |

目录的同毫秒时间戳不能证明先后，仍按既有到达语义接受，不虚构revision。取消不能回滚源端已经提交的账户写入，只阻止后续操作和失效回调。URL创建批准后立即进入浏览器；创建失败不自动回到旧编辑器。

## 架构判断

保留并沿用已有公共基础：pollQueue、受控请求代际、历史页与媒体预算、页级Fault、正式原生事件清理。不能以文件长或拆分文件本身作为质量成果。本批将数据版本接收、取消边界、导航批准和页面挂载所有权集中；不增加状态库、不平行维护第二套控件或滚动模型。

下一步结构工作应沿领域边界提取 Shell 导航命令、session运行状态和工作区资源生命周期，再缩小 App 的订阅范围。每次提取保持已有可操作的完整 App 断言；不进行一次性全仓格式或组件重写。

## 仍需测量和原生验收

- ChatView 每个scroll同步抓精细文字锚点，包含多次TreeWalker/caret/Range几何；消息级虚拟化无法限制单个16MiB长消息。需记录长消息滚动handler p95、布局量与阅读恢复误差，再决定延迟精细采样/索引策略。
- 活跃 BrowserPane 的body子树observer在样式动画时立即place并再排RAF，可能反复读取全局浮层/矩形；调整前需要原生子webview遮挡和菜单/流输出trace，不能破坏安全遮挡。
- Mermaid的按主题+源码SVG缓存尚无明确上限；长时多文档内存预算和队列离屏取消待测。
- Atlas计量只证明同一共享atlas的同步clear/模型/refresh数量，不证明多atlas复杂度或GPU实际帧耗时；缺字体跳过不计通过。
- 确定时序脚本替换transport/hook调度，不证明真实React/浏览器绘制。完整App检查另覆盖宽窄与Chromium/WebKit；真实Cmd1–5/CmdW/settings:open、系统键盘/IME、惯性与AppKit/GPU仍需安装版验收。

## 验证状态

静态语法与 diff 检查已通过。远端旧红／新绿及完整Quality尚待完成，最终运行ID、精确源提交、断言结果与未知项由本节后续更新。既有PR46证据保留，不以其旧结果代替本轮源。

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
| 松手标签拨盘残留（IMG_5891后续） | 结束事件落在控件外、触摸记录时序或捕获异常使selector／模糊背景仍保持steering | 共享接触所有者接收全局结束；异常不阻断收起；不确定接触取消、正常提交一次 |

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

运行时修复源为 `fb96a948c27da0a596e70fac2b983c6863de0833`；`4c233e484`、`7d699aa7b` 只修正浏览器检查脚本。诊断分支只额外替换临时 workflow，不合入产品分支。每次诊断构建与其源提交对应；不把旧产物或测试构造失败算通过。

| 证据 | 旧代码 | 本轮修复代码 |
| --- | --- | --- |
| [专项旧红／新绿 48953751318](https://github.com/colehank/khor/actions/runs/48953751318)，诊断源 `a985ec003` 与运行时源一致 | 18项异步检查中14项失败，覆盖全部4组 | 18/18通过：storage5、取消4、账户4、目录5 |
| 同次真实 ScrollArea，Chromium/WebKit × 390/1280 | 每例24次正文更新均额外测量标题 | 4/4通过，每例额外标题测量0；真实resize、停驻、替换、位置/range仍正确 |
| 同次真实 xterm/WebGL，含CJK像素、迟到字体、context loss | 12终端同一atlas清理12次，总refresh156次 | 同一atlas清理1次，总refresh24次；首次清理失败则尝试2次且成功1次 |
| 同次完整App设置导航，Chromium宽窄与WebKit窄屏 | 确认外部导航丢草稿；导入预览存在2个发现所有者 | 三个布局共18条取消/批准道路通过，导入原列表位置64及安全区0/47几何通过 |
| [完整App补验 48955395405](https://github.com/colehank/khor/actions/runs/48955395405)，诊断源 `fb0c97982` | 不重复运行已证明且源码未变的专项 | 4/5通过：Chromium两组真实触摸、WebKit安全区47、WebKit宽屏8条导航道路；另一例机器名读取了SDK隐藏副本文字 |
| [补验 48955969420](https://github.com/colehank/khor/actions/runs/48955969420)，诊断源 `e9c330f44` | 运行时代码仍相同 | 5/5通过：两引擎×安全区0/47的半途／取消／完成手势，及WebKit宽屏8条取消／批准导航道路；合计四布局26条导航道路通过 |

第一轮 `48952516056` 揭示并修复停驻页50px底部留白和WebKit隐藏父级丢失164px头部重叠。其异步结果读取器错误以及TTC字体不能作为单面TTF载入，均作为测试问题保留原日志，未算有效atlas红／绿。第二轮剩余3个App失败是WebKit不提供Touch构造器与定位到SDK的inert排练副本；`4c233e484` 改为支持的输入路径及排除inert，不改变断言或运行时代码。补验显式比对全部运行时源码及已通过专项脚本与前轮相同。`7d699aa7b` 在取值时排除SDK的inert／aria-hidden副本，保持选择和位置断言。

Chromium补验通过CDP原生触摸输入；WebKit补验使用明确标注的handler事件阶段，不能代替物理iPhone手势。独立异步检查替换transport/hook；真实浏览器App检查负责导航与DOM行为，两者证据不混用。

完整Quality：基线 `88ebb6b79` 的 [48947622084](https://github.com/colehank/khor/actions/runs/48947622084) 已通过；运行时修复 `fb96a948c` 的 [48953702139](https://github.com/colehank/khor/actions/runs/48953702139) 仍在运行，前端构建、完整GUI、完整App Lab、双引擎历史滚动／滚动生命周期、三平台原生会话契约已通过；尚待原生媒体退出、网络隔离和iOS键盘检查。新测试／文档提交仍须正常Quality，不跳过或降低门禁。

本轮未合并或发布。真实安装版验收与上述未测性能项保留为下一RC的明确边界。


## IMG_5891 后续：松手后标签拨盘残留

上一批返回手势检查覆盖页面返回的半途、取消和完成，没有覆盖 DeckBand 结束事件落在胶囊外、指针捕获异常及 touchstart 先于 React pointerdown 的时序。旧代码虽有 blur／pagehide／visibility／捕获丢失取消，但缺少全局 Pointer 结束接收；clearCapture 在清空 drag 后释放捕获，异常会让后续引擎退出未执行；touchstart 提前到达时所属 touch ID 未记录。

[旧实现复现 48964675833](https://github.com/colehank/khor/actions/runs/48964675833)，诊断源 df3000216：真实生产组件／门户、两引擎与顶部／底部共58项，28项失败。控件外结束、提前touchstart、未知接触消失及捕获取得／释放异常均复现；释放异常样例保留 selector=1、backdrop=1、phase=steering，与截图残留状态一致。受控故障复现证明代码缺口，不证明物理iPhone截图的唯一触发原因。

修复源10282cbda在共享DeckBand收口：全局捕获阶段接所属pointerup/cancel，兼容两种触摸顺序；所属接触不在活动列表但没有匹配结束时取消，不误提交另一手指；捕获异常不能阻断清理，新接触也释放原所有者。没有新增超时。新增独立门接入 session-navigation-ui／test:interaction，补验含主动切换／新建／全部只提交一次与重复结束。首轮修复验证[48965132801](https://github.com/colehank/khor/actions/runs/48965132801)类型通过，因诊断提交未包含测试登记文档而被登记门拦截，行为检查未运行；登记补齐后，[48965690971](https://github.com/colehank/khor/actions/runs/48965690971)（诊断源9849f8518，生产DeckBand／检查脚本／package与10282cbda一致）78/78通过，含两引擎×顶部／底部的释放、取消、异常与只提交一次检查，及Chromium两条CDP真实触摸；类型、登记门和原有deck-scrub状态机检查同时通过。物理iPhone仍需下一RC复验。

前一审查头74eab94d2的完整Quality48956468997最终为失败：仅ios-terminal-keyboard，终端点击后原生键盘仍为False；GUI／AppLab及其他已观察通过结果保留，不能称整轮全绿。该原生键盘失败与本次标签拨盘缺口是否相关尚未建立，原日志保留，不用本次定向通过替代。

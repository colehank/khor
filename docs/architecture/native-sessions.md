# 本机原生 ACP 执行配置

这是 P4.2 的本机原生切片：真实独占进程、stdio、原生会话身份和桌面对话页面。
不代表 ACP 全部能力或三种视图已经交付。

## 入口和身份

`khor-session-host` 默认启用 `native-acp`。`--no-default-features` 保留普通 PTY
宿主构建，用于同源码的 1／10／50 路负担对照；不调整既有预算。

```sh
cargo build --locked -p khor-node -p khor-session-host
# 先按 README 启动隔离 Node，再由本机 owner 显式提交：
khor-node request /private/runtime '{"NativeCreate":{"start":{"request":"chosen-request","cwd":"/explicit/work","program":"/absolute/acp-agent","args":[]},"home":"/explicit/execution-home"}}'
```

程序和参数由调用者明确选择，必须实现稳定 ACP v1 stdio。程序存在不等于已登录或
可运行：只有 SDK initialize 和 new-session 返回有效原生 ID，且原进程仍活着，才发布
`session.json`。显示名／版本来自 agent_info，自报名称不参与授权。

复用原 Node 的私有 owner Endpoint、版本／cookie／generation 校验、启动锁和子进程
回收器。不增加认证服务、远端 Endpoint 或 PTY。发现和回执查询不创建进程。
原生操作绑定 Session ID、Host generation 和 native ID；旧 Raw Read／WriteOffer／Input
和 geometry 在该配置拒绝。尚未开放 Network、访客、分享或插件的原生操作入口。

创建使用独立 native-creates 记录，旧 Start 格式不变。未知创建结果只查询同一
NativeCreateReceipt，不重启同一意图；确需重新创建时由用户选择新请求。首次启动只写
native-start.json，旧 Host 因没有 start.json 失败，不会将 ACP 程序接到 PTY。
已有会话目录禁止重新初始化。

## 发布、回执与退出

每个 Host 只有一个原生会话和一个在途 turn。SDK v1 没有独立 prompt 接受 ACK：
Waiting 仅代表 Host 已保留请求，Completed 仅用于原 ACP 请求以 end_turn 返回。
cancelled、refusal、max_tokens 和 max_turn_requests 保存为 Stopped，保留真实停止原因；
连接或持久化不确定为 Unknown。Unknown 只读核实原 request／intent，不自动重发或换号。
不同意图竞争同一序号只有一方能发布。活 Host 的已绑定内存记录能明确拒绝冲突；
磁盘记录缺失、损坏、冲突或中间态不能证明“未发送”，离线回执保守返回 Unknown。

提交前核对专属进程、启动定义、Session／native binding 和当前权威状态；磁盘准备后
再次核对进程与状态。普通元数据暂不可读拒绝此次发布，不将它当成真实撤权或进程离线。
已确认目标更换后本 Host 清空旧日志并禁止继续发送，旧元数据恢复不会复活原许可。
只读源观察器每250ms检查一次，证明超过1秒未更新就拒绝新操作；暂时读不到不会
当成撤权。显示名称／版本变化不改变目标身份。

单个有界磁盘工作器串行处理提交，状态锁内不读写磁盘。SDK 流、快照和当前 turn 的
取消通知不等待磁盘队列。End 立即终止自己拥有的智能体进程，随后回收并收尾磁盘；
不会为了等待持久化而保留该进程，也不会启动替代进程。

SDK 输入单行最多 2 MiB；展示日志最多 2 MiB／4096 事件，单个 Runtime 页最多128 KiB。
输出分别提供页 next 和整窗 end，断流后仍可读完整保留尾部。AgentText 按 UTF-8 边界分块。

## 能力和数据边界

固定官方 Rust SDK 5.9.0、稳定 v1／schema 1.25.0，关闭 SDK 默认特性，未使用实验 v2
或自行实现 JSON-RPC。stdio 使用成熟的有界 LinesCodec。SDK 只在 Session Host 可达，
共享 Protocol 仅含 Runtime DTO。版本和完整性校验在 Cargo.lock；未增加许可或安全例外。

当前投影文本、工具摘要和停止原因；客户端工具权限申请一律取消，文件／终端代理请求
没有开放。智能体程序仍具有执行用户原本的 OS 权限，此入口不是 OS 沙箱。
进程环境先清空，再设置显式执行机 HOME、PATH、LANG；不复制凭据或工作区内容。
本机启动定义和已发送的会话输出保留在 owner 私有 Runtime 目录，不进入工作区同步。

`tests/runtime/native.py NODE HOST NEW_PRIVATE_ROOT` 使用多个真实子进程和官方 SDK，
对端明确是 ACP 互操作夹具，不冒充真实 AI 服务。覆盖身份、流、原意图重查／重入、
不同意图竞争、各停止原因、取消、旧接口拒绝和目标失效；成功标记在进程回收后输出。

上游：[SDK 固定标签](https://github.com/agentclientprotocol/rust-sdk/tree/v5.9.0)。

## 桌面入口与连续性

创建成功后可在桌面「本机会话」选择 ACP 行，或明确打开刚返回的同一目标：

```sh
khor-desktop --node-data /private/runtime --session SESSION_ID --session-generation HOST_GENERATION
```

此入口不创建第二个宿主，不猜测智能体身份，也不因 Node 暂时不可达改投其他进程。
显示 SDK 原生会话的文本、工具摘要和实际停止原因，当前为单行消息输入；不提供
Markdown、工具确认、客户端文件／终端代理或 GUI-like-TUI。输入组件复用已有 IME
与 UTF-16 处理，不执行多行粘贴或截断后的片段。

发送消费一次许可并绑定不可变意图；等待最终结果时可继续编辑草稿。只有对应回执
确认结束，且草稿修订仍等于已发修订时才清空输入。未知结果仅按原意图有界退避查询；
取消指向原 turn，不把取消、拒绝或长度耗尽标作成功完成。

每个页面分别保存阅读位置、草稿和在途意图。源短忙保留页面与焦点，写许可超过两秒
未重新核实即停止新发送；独立 Host 的最新写入确认不因 Node 刷新失败而失效。
确证 native ID／代次／物理目录更换则清空不可见内容并永久退役旧页面，迟到结果与
恢复旧元数据均不能复活它。输出结束仍读完保留尾部；空读不重建全文或要求页面重绘。

macOS 显式 QA 构建可运行合成互操作验收，末参数必须是全新私有目录：

```sh
cargo build --locked -p khor-desktop --features qa -p khor-node -p khor-session-host
python3 tests/desktop/native.py /absolute/target/debug /absolute/source /private/new-native-window-test
```

脚本使用官方 SDK 对接显式 wire fixture，不使用真实账号、用户智能体或凭据；三窗口
覆盖两个原生身份、取消时的新中文草稿、真实消息副作用、短忙恢复与换身份不复活。
只捕获自己窗口的渲染，四张 PNG 在所有自有进程回收后真实解码，之后才输出 passed。
既有 CI 保留桌面全包与架构门，并检查该脚本语法；交互窗口验收在有桌面会话的隔离
Mac 上执行。多路原生宿主空闲成本及真实供应商互操作仍需后续独立验收。

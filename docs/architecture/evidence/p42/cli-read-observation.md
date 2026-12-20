# P4.2：现有 CLI 的只读结构化投影（后端切片）

现有 CLI 继续使用原 Session Host、PTY、Session ID 和运行代次。这个切片按需启动官方 ACP SDK 客户端及用户明确选择的只读适配器；不启动另一个智能体或执行宿主，不发送 new/load/resume/prompt/authenticate，不复制工作区、历史记录或凭据。结构化投影不提供聊天发送；原终端仍经既有控制器与意图回执输入。

此处的 native ID 是本机所有者明确关联的记录来源，不证明 CLI 当前身份、登录、活跃状态或写权限。来源能力和版本是上游自述，不能充当授权。当前入口仅有已认证的本机 Runtime 操作；未接入 Network、访客、分享或插件。新字段不写进严格解析的旧 session.json。

## 生命周期与边界

- 配置保存到独立私有 cli-observation-v1.json。Configure 是异步单序列元数据写；调用端按原 request 查询 Receipt，未知结果不得换号重发。发布前后复核原宿主、源目录、程序、profile、工作目录与目标代次。Info/Read 不注册或补写配置。
- 完整目标包含 session/generation/observation/nativeID。每个原宿主和配置代表独立的本机权限域，即便 nativeID 相同也不共享历史。不同读者只能在这一域内复用一个适配器。
- Open/Close 管理读者，不授予输入。首次 Open 先返回待确认；只有该次附着意图之后启动且成功的来源检查，才允许后续同 reader 重查拿到 lease。重附着也不复用上次检查的缓存。读者需在五秒内续读；最后一位离开即终止其拥有的适配器。重接产生新 token/epoch，迟到的旧 Close 只能停止自己捕获的旧实例。
- 授权新鲜度只用单调时钟（最多一秒）。部分写、损坏或暂时无法读取时停止返回新内容，保留已提交缓存；确认来源更换则永久退役旧绑定并清空历史，恢复旧文件不能复活。已配置来源在无读者时每秒监测，活动时 250ms；这不能保证捕获两次检查之间发生又恢复的每次物理路径替换。明确 Withdraw 和已经观察到的更换不依赖轮询重新放行，发布和重新附着另有因果复核。未知不是撤权。所有磁盘操作、进程等待和 SDK 操作均在状态锁之外。
- 上游通知先进入独立有界暂存区，只在成功 Read 和再次核权后提交。失败或坏工具身份不发布半份结果。外来 nativeID 通知被忽略，权限请求始终取消。
- SDK v1 的 unstable_session_cursors 特性只用于已有 _session/read 扩展。游标失效后保留旧已提交内容，重新完整读取成功才更换 revision；不尝试创建或接管对话。
- 每域保留最多 2 MiB 序列化事件/4096 条；文本按 UTF-8 边界切块，每帧最多 128 KiB。窗口包含真实起止游标和缺口，不能把保留的尾部称作全部历史。

这是活 CLI 后端切片。GUI 入口、原 CLI 结束时最终结构化尾部及重新打开历史的持久化尚待后续，不能把最后一次成功快照称为完整终态。观察失败或退出不改变原 PTY 的输入能力与原有最终终端输出。

## 可复验路径

先构建 `cargo build --locked -p khor-node -p khor-session-host`，然后在新的私有目录运行：

```sh
python3 tests/runtime/cli_observation.py target/debug/khor-node target/debug/khor-session-host - NEW_PRIVATE_DIRECTORY
```

`-` 选择显式标注的互操作夹具。它从原 PTY 中真实运行的测试 CLI 追加的合成记录读取；任何 new/load/resume/prompt/authenticate 都失败。该路径加入独立 native_runtime CI，不增加原 Linux 主门的构建步骤，也不放宽原 PTY 无默认特性对照。

用固定公开适配器替换 `-` 可复验相同实际 Runtime 路径。已在隔离 Linux 使用 Claude ACP 0.118.1：公开压缩包 208881296 bytes，SHA256 `803c87cf98d0b4e2b2ac14bf7d29b8c95618df77f6be6bf6b6d1170ec6b568d3`。只执行其中的适配器，未执行内含 Claude CLI、未登录账户。测试资料全部临时生成；没有读取真实用户历史。

实测包括同 nativeID 不同 profile 不串内容、两读者单适配器、旧 Close 不杀新实例、适配器崩溃时原 PTY 仍真实写入、短暂元数据失败恢复、记录/物理 profile 更换后旧绑定不复活，以及严格回收进程后才发布通过。私有上游兼容探针另外覆盖增量游标、无变化读取、失效游标恢复与不存在的 nativeID。

固定上游适配器单实例兼容探针约 88 MiB PSS；真实双 profile Runtime 测得两实例 PSS 分别 66660/69824 KiB（RSS 89616/92756 KiB），同一 profile 的两窗口只启动一个实例。这是活动读取角色的成本，不能算作轻量 PTY 的预算成绩。多窗口在同权限域共享这一进程，最后读者退出后回收。无读者不启动适配器；是否满足产品总体角色预算仍需独立资源验收，不宣称已完成分发合规。

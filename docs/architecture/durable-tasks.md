# 持久任务与原请求核实

P5.1使用独立的 `khor-task-store` 与 redb 5.0.1。领域模型在 Workbench 的可选 `durable` 功能，执行与身份在 Host 的可选 `tasks` 功能；默认轻CLI和Session Host不引入数据库。存储契约见 [ADR 0011](../decisions/0011-durable-task-records.md)。P3.2与P2.4最终交叉恢复验收仍未完成，本项记录恢复不能替代它。

## 使用与归属

先用既有 `khor-route` 初始化、确认设备身份及配对，配置显式执行路由和独立出口授权。P5.1的可执行能力为 `http-get`，只访问P3.2已授权的固定目标与相对路径；不提供任意Shell、发布、上传、自动规划或P5.2委派。

```sh
cargo build --locked -p khor-cli --features tasks --bin khor-task
khor-task init "$DATA"
khor-task serve "$DATA" 127.0.0.1:0
khor-task call "$VISITOR_DATA" 127.0.0.1:0 "$HOME_DEVICE" "$HOME_HINT" "$PRIVATE_ACTION"
# read a run from another paired device, optionally including one exact artifact body
khor-task result "$VISITOR_DATA" 127.0.0.1:0 "$HOME_DEVICE" "$HOME_HINT" "$TASK_JSON" "$RUN_ID" [ARTIFACT_INDEX]
# reconcile the original in-flight receipt without submitting a new operation
khor-task takeover "$VISITOR_DATA" 127.0.0.1:0 "$HOME_DEVICE" "$HOME_HINT" "$TASK_JSON" "$RUN_ID"
khor-task admin "$DATA" "$PRIVATE_ACTION"
```

`DATA/tasks`必须显式初始化。`serve`只打开原库，不创建、修复为空库或换设备。私有操作JSON文件须由当前用户拥有、无额外硬链接、无组/其他用户权限，最多128KiB；CLI不回显文件内容。`--network PRIVATE_CONFIG`可使用既有显式传输选型，不能更改执行归属。

远程调用复用原认证QUIC上的HTTP `/tasks`。Host从真实对端身份与当前pairing admission派生主体；数据库仅保存admission的领域摘要及授权指纹，不保存私钥、原始令牌或借网凭据。撤配再配不继承原Task。原设备本机管理走同一Host的私有Unix socket、目录/套接字权限和内核peer uid，使用同一存储实例；不启动同身份公网Endpoint，不放宽业务防自连。Unix socket路径受操作系统长度限制。

## 动作与恢复

操作文件的 `op` 为 `info`、`submit`、`lookup`、`inspect`、`revise`、`start`、`run`、`run_lookup`、`reconcile`、`abandon` 或 `body`。本机owner另有 `progress_access`、`body_access`、`body_grant`。Serde拒绝未知字段，目标Task引用必须同时匹配node、store generation与task。

`result` 是跨设备工作台使用的只读便捷入口。它先按完整 `TaskRef` 和 Run ID 读取摘要，只有调用者明确给出结果数组中的 `ARTIFACT_INDEX` 时才按服务端返回的完整 `ArtifactRef` 再读正文。它不会接受调用者自造的 artifact ID，也不会在 Run 未确认时继续取正文。`takeover` 是恢复入口的用户语义别名，底层只发送 `reconcile`，核实原操作保留的 receipt，不会重新派发 HTTP 请求或创建新的 Run。二者均复用已配对的 QUIC Host 权限，正文仍受独立 `body_access`/`body_grant` 控制。

`submit`保存私有goal、criteria、input和execution，返回Task引用及进度。`definition.input.bytes`最多16KiB；可执行输入是以下JSON的UTF-8字节，`route`为原 `routes` 返回的完整固定选择：

```json
{"route":{"node":"...","resource":"...","generation":"...","exit":{"node":"...","resource":"...","generation":"...","target":"127.0.0.1:8080"}},"path":"/controlled"}
```

`definition.execution`固定 `node` 与 `capability: "http-get"`。来源revision仅为调用者声明；input version覆盖实际保存的字节、来源描述与执行选择，不冒充执行机核验过的Git版本。`revise`要求预期revision和独立请求号，旧revision不可变。

`start`另需Task引用、revision、请求号和显式非零 `operation` 数字，仍遵守原actor的P3.2高水位，不能用新Task重置操作号。Host在当前授权和执行容量通过后事务保存Run、原操作号和结果预留，再由后台领取一次。接单从持久写入前即归有界Host job所有；请求在数据库提交前后取消或按原5秒截止，均不会丢掉后续领取。相同请求/参数返回原Run；异参拒绝。一个Task只允许一条待执行、执行中或待核实Run。每Task最多128版本、128Run，每Run最多8个32KiB成果。

断客户端后已接单的执行继续持有原目标和授权检查，最长30秒，失败或截止不能触发新GET。Host进程消失后，原Pending/Working显示 `needs_reconciliation`，重开或查询不会重排。`run_lookup`按原Start请求号查Run，`reconcile`只核实原操作的保留journal，绝不派新操作。原回执缺失、退休、损坏或无法证明时继续未知。P3.2只保留最近16条原回执，Task已经提交的成果不受此窗口淘汰。

回复状态为 `confirmed`、`denied`、`rejected` 或 `unknown`。可能丢失答复时保留调用者请求号，不自动重发业务。`lookup`/`run_lookup`返回null只表示当前未观察到，不证明并发投递不会随后接单。接到拒绝也不能抹去同号先前可能存在的执行；核实仍沿用原请求。`abandon`只能结束尚未领取的Pending，原操作号继续保留，不回收给另一业务。

## 成果与权限

成果正文以有界原始字节保存，线上的正文使用base64。HTTP结果包含正文成果和一份独立HTTP状态报告；不保存完整HTTP头。每份成果的摘要绑定原Run、Task revision、input version、类型及实际字节，不能套在新输入上。一次执行完成只使当前版本显示 `results_available`，不宣称整个目标已经验收。

进度共享和正文授权只开放相应的读取操作。查看者可以通过 `takeover` 读取已完成的 Run 摘要。修改任务、访问执行定义、核对未决回执和变更 Run 阶段均在同一存储事务内校验本机 owner 或原创建者及其配对代次。启动和领取执行仍只允许原创建者。撤权后重新配对不会继承原创建者身份。

进度不含goal、criteria、输入、命令、路径或敏感参数；它只包含引用、版本、状态与成果摘要。新建任务和缺少新字段的旧记录都保持 creator-only，历史 `view=true` 不会单独变成公开共享。owner 通过 `progress_access=true` 才会写入显式共享标记，让已通过 Host pairing admission 的 viewer 读取进度；`false` 撤销所有非-owner（包括原 creator）的进度读取。该兼容标记与旧 `view` 位分开保存在 `task_meta_v1` 的独立记录中，旧 Head JSON 和旧 writer 都可继续读取，缺少 marker 按关闭共享处理。正文权限独立校验：原资源授权撤销、重授或Host换代后，保留私有成果但不将旧正文释放给新授权。恢复可从严格绑定原actor/admission摘要、授权摘要、路由、相对路径和操作号的旧journal归档证据；此私有接口不改变原路由回执权限。

`body_grant`只对一个精确Artifact版本、当前配对主体与当前写者代次授权，最多一天。Host取单调floor与highwater时钟；本次运行的墙钟回拨不能复活已过期授权，重启使旧显式授权失效。`body_access`改变固定宽度的正文策略代次，使旧显式授权整体失效；撤销单个显式授权只删除。进度撤权不暗中撤正文，正文授权也不打开进度。

CLI操作中的`ttl_seconds`是相对请求值；Host取当前整秒并加TTL，存为绝对截止`until`（Unix秒）。向下取整可能使实际剩余时间比填写值少不足一秒，持久写入、排队与RPC还会消耗剩余时间。读取时`now >= until`即拒绝，不因写盘慢或客户端未收到答复而延长。当前桌面尚无成果正文授权界面。CLI 的 `result`/`takeover` 先提供跨端工作台所需的可复核入口，桌面接入必须复用同一动作与权限契约，不能绕过 Host 直接读 redb。

## 约束与检查

数据库单一权威写者、2MiB缓存。64MiB逻辑记录预算包含在途结果预留；另有最多10,000字节进度撤权控制空间。正常请求按索引读取，不遍历全库。接受Run前预留结果和元数据空间，满额仍可核实未知、保存已接单结果与撤权。该预算不等于物理文件大小或可用磁盘。

后台接单及执行合计最多4条，存储阻塞工作最多2条，本机管理连接最多4条。数据库事务不跨外部网络操作。不能停止的阻塞调用保留自己的槽位；超时不会凭空释放为无界后台工作。任务执行不会消耗额外无界线程。领取前后的完整原路由ticket必须相同，重新配对/重授不能使旧Run改用新权限。owner可审计和对账其他主体成果，但不能代其启动Run。Core 支持 Windows 持久化检查。[Windows 客户端](../decisions/0018-windows-task-client.md)可在远端提交终端任务，并以原设备身份绑定、接续已有 Shell。网络服务端与私有管理仍限 Unix。

自动检查包括存储进程退出/杀进程重开、并发领取、满额撤权及结果预留，以及Linux三身份进程的实际受权GET、journal已完成但Task提交前杀Host、原号只读核实、客户端离开、原答复正文丢弃、未知不重发、正文与进度分别撤权、过期与重新配对。墙钟回拨使用私有Host夹具，不更改系统时钟。tmpfs进程崩溃测试不代表断电或持久盘故障通过；跨物理设备另由独立验收记录。


P5.2 在同一可选 Host 中另接不可变委派与版本审批；只有显式 `task-fixture` 构建可在精确授权下执行隔离 loopback 发布。原 Task v2 数据与 P5.1 操作保持兼容，细节、真实进程回归及三机分角色命令见[委派执行验收](delegation-validation.md)。

For a second device reading a phone Run, see [Desktop Task results](desktop-task-results.md).

## 只读的任务关联

新客户端只在用户展开任务关联、且原执行机的 `Info` 为所选节点和存储代次明确返回 `task_activity: 1` 后，才发送 `Activity {task, run}`。旧主机继续用原有 `Run` 查询。原版本消息不变。查询对准一个既有任务和运行编号，同时返回当前修订、阶段和最近一次运行编号，以免把历史结果当作当前验收结果。

进度授权仍是外层门槛。创建者和执行机所有者可以查看该次目标、验收要求，以及最近八条会话绑定中仍有当前读取权限且代次一致的部分。只有创建者能够在原路由仍可读时查看出口标识。审批者只能看到本人仍有权查看的委派及自己的审批状态。委派沿用任务索引，按本次运行的成果、既有观察权限和审批有效期过滤，最多八条。展示时限从请求发起计，最多五秒，不能借进度续期正文。旧绑定、发布回执和审批状态均不赋予控制、读取正文或重放动作的权限。

这是一项已有目标下的关联查询，不创建跨任务分组，也不会按相同目标文字合并不同任务。

## 尚无运行编号的任务

只提供 `TaskRef` 时，支持 `Info.task_context = 1` 的执行机可响应只读 `Context { task }`。它沿用 `Inspect` 的进度权限，先验证创建者仍然是原配对代次。只有原创建者或所有者得到目标和验收要求。其他读者还需所有者明确共享进度，并单独取得这台执行设备上相同终端与代次的读取授权，才会看到对应会话。不可见的会话不带占位信息、编号或总数。

返回的最近八条绑定只用于定位。旧修订始终禁止在该任务下取得输入权。当前修订的可写提示也不包含授权凭据。控制者变更仍须所有者先撤回旧写权、再对新设备签发独立写权。既有 `Session`、`BindSession`、`Inspect` 和写入路径的权限保持不变。旧执行机不支持新能力时只能通过 `Inspect` 显示进度，不从历史结果推断当前连接或控制权。

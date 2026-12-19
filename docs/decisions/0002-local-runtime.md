# 0002 · 本机节点与持久终端

状态：P1.1 决策，实施和实测随后提交。

## 复用

PTY 复用 WezTerm 的 portable-pty 0.9；序列化复用 serde/serde_json；系统随机凭证复用 getrandom，用户身份查询复用 rustix。节点互斥使用 Rust 标准库文件锁。独立宿主只依赖 khor-protocol，不引入业务域、GUI、iroh 或插件。

## 边界和协议

P1 首先支持 Unix 本机用户。显式数据目录必须属于当前用户且为 0700；端点和回执为 0600。不同目录是不同节点，同一目录的并发启动竞争内核锁，PID 文件和旧端点不是所有权依据。监听仅绑定 IPv4 回环，随机 256 位 cookie 作为本机用户凭证，不出现在命令行与日志。读取用户私有目录的同用户程序属于本阶段可信边界。NFS 跨机器目录归属与 Windows 身份验证不在本协议的已验范围。

每帧有固定协议版本；凭证验证通过后才分派操作。不兼容版本拒绝，绝不终止或替换已有节点、宿主和子进程。Node 重启后读取宿主记录，逐请求握手。端口复用不能绕过随机凭证和协议检查。

Session ID 与宿主代次分别为随机标识，不使用 PID 或客户端版本作身份。创建使用调用者稳定 request ID，先持久记录接纳，再启动；无法确认启动结果时返回 unknown，重试不启动第二个宿主。会话创建请求参数与原请求绑定，冲突拒绝。历史查询只读记录，不启动宿主。

宿主持有 PTY、工作进程及 1 MiB 字节窗口。读取携带绝对游标，响应最多 16 KiB，落后窗口明确返回 gap。无客户端时继续消费输出，不建立每观察者后台任务或无界队列。Node 与客户端停止不停止宿主。

输入请求绑定 Session、代次和请求 ID。宿主先原子持久化 unknown，再写 PTY，完整写入才持久化 delivered。重复 token 查询原回执，不重新投递；相同 token 不同输入拒绝。崩溃、部分写入和最终落盘失败保持 unknown。delivered 表示字节交给 PTY，不表示命令执行成功。输入回执持久保留，容量上限到达时拒绝新增输入，不淘汰去重依据。

退出会话关闭原工作进程并保存退出状态；宿主退出释放镜像引用。普通终端自然结束后保存最终有界输出与回执，历史查询不重新执行命令。整机重启只可回看；P1 不自动重放启动命令或交互输入。

## 验收

真实 Linux PTY 验证单实例、多目录、遗留锁、凭证拒绝、Node 终止／兼容版本切换／回滚、相同 PID 和代次、游标补读及缺口、丢回执重试、冲突输入、错误代次、不兼容保留和终态回收。资源记录空闲、1/10/50 路及一万条历史，按 Node／Host／Shell 分开测量 PSS、RSS、CPU、唤醒和 I/O。未执行的平台不计通过。

参考：[portable-pty](https://docs.rs/portable-pty/0.9.0/portable_pty/)、[getrandom](https://docs.rs/getrandom/latest/getrandom/fn.fill.html)、[rustix getuid](https://docs.rs/rustix/latest/rustix/process/fn.getuid.html)。

# 0002 · 本机节点与持久终端

状态：已实施本机 Unix Runtime 与 Windows 本机 ConPTY 子集，实测见 [P1 验收](../architecture/runtime-validation.md)。

## 复用

PTY 复用 WezTerm 的 portable-pty 0.9；序列化复用 serde/serde_json；系统随机凭证复用 getrandom，用户身份查询复用 rustix。节点互斥使用 Rust 标准库文件锁。独立宿主只依赖 khor-protocol，不引入业务域、GUI、iroh 或插件。

## 边界和协议

P1 首先支持 Unix 本机用户。显式数据目录必须属于当前用户且为 0700；端点和回执为 0600。不同目录是不同节点，同一目录的并发启动竞争内核锁，PID 文件和旧端点不是所有权依据。监听仅绑定 IPv4 回环，随机 256 位 cookie 作为本机用户凭证，不出现在命令行与日志。读取用户私有目录的同用户程序属于本阶段可信边界。NFS 跨机器目录归属未验。

每帧有固定协议版本；凭证验证通过后才分派操作。不兼容版本拒绝，绝不终止或替换已有节点、宿主和子进程。Node 重启后读取宿主记录，逐请求握手。端口复用不能绕过随机凭证和协议检查。

Session ID 与宿主代次分别为随机标识，不使用 PID 或客户端版本作身份。创建使用调用者稳定 request ID，先持久记录接纳，再启动；无法确认启动结果时返回 unknown，重试不启动第二个宿主。会话创建请求参数与原请求绑定，冲突拒绝。历史查询只读记录，不启动宿主。

宿主持有 PTY、工作进程及 1 MiB 字节窗口。读取携带绝对游标，响应最多 16 KiB，落后窗口明确返回 gap。无客户端时继续消费输出，不建立每观察者后台任务或无界队列。Node 与客户端停止不停止宿主。

输入请求绑定 Session、代次和请求 ID。宿主先原子持久化 unknown，再写 PTY，完整写入才持久化 delivered。PTY 写入在独立线程进行，同时最多一个已接纳事务；控制线程只等 10ms 确认，未完成则返回 unknown，查询回执后再继续。忙时拒绝新的输入但不消耗其序号，Read、Receipt、End 继续服务。重复 token 查询原回执，不重新投递；相同 token 不同输入拒绝。崩溃、部分写入和最终落盘失败保持 unknown。delivered 表示字节交给 PTY，不表示命令执行成功。输入使用单写者递增序号；只存摘要与状态，不落盘明文按键。保留最近 1024 份回执，持久高水位使旧序号即使回执已淘汰也不能重新投递。未知或过期序号拒绝重放，新序号仍可输入。事务级批次提交并同步确认，延迟须实测，不能把每次按键无条件变成一次磁盘事务。

退出会话关闭原工作进程并保存退出状态；宿主退出释放镜像引用。普通终端自然结束后保存最终有界输出与回执，历史查询不重新执行命令。整机重启只可回看；P1 不自动重放启动命令或交互输入。

## 验收

真实 Linux PTY 验证单实例、多目录、遗留锁、凭证拒绝、Node 终止／兼容版本切换／回滚、相同 PID 和代次、游标补读及缺口、丢回执重试、冲突输入、错误代次、不兼容保留和终态回收。资源记录空闲、1/10/50 路及一万条历史，按 Node／Host／Shell 分开测量 PSS、RSS、CPU、唤醒和 I/O。未执行的平台不计通过。

参考：[portable-pty](https://docs.rs/portable-pty/0.9.0/portable_pty/)、[getrandom](https://docs.rs/getrandom/latest/getrandom/fn.fill.html)、[rustix getuid](https://docs.rs/rustix/latest/rustix/process/fn.getuid.html)。

## 与旧实现的关系

保留旧协议的行为约束及真实测试场景：单实例竞争、用户私有凭证、创建结果未知不重复创建、代次绑定、丢回执先查询、兼容升级／回退接回同 PID、拒绝不兼容并保留活进程、关闭客户端与关闭节点不等于结束会话。旧的 two_serves、serve_keeper、attach_version、terminal input receipts 场景转为本工作区独立真实进程测试。

不直接搬迁旧 crates/node 与 keeper：它们与同步、网络、GUI 和旧数据布局耦合，违反独立 SessionHost 的传递依赖边界。当前 rebuild 还没有这些成员，移植其状态机会造成无法在 P1 独立验证的兼容承诺。本协议是新的本机协议 v1，不声称能读取旧安装版数据或接管其宿主。整机重启恢复、ACP/Web、设备间访问、NFS 多机数据归属分别留在对应阶段，不能用旧版测试结果填本版通过。


## Windows 本机 ConPTY

Windows 与 Unix 共用 v1 回环协议、Node 接纳、输出窗口、控制租约、单写者及原号回执。仅平台文件操作、宿主进程组及 ConPTY 启停分开实现。Windows 不构建 Unix 专用的原生 ACP 执行依赖，拒绝对应能力。此阶段没有打开远程写入口。

[Windows 文件适配](../../crates/protocol/src/windows.rs) 通过 winsafe 0.0.29 取得进程令牌的用户 SID，通过 windows-permissions 0.2.4 从打开的句柄检查所有者和 DACL。两个依赖仅用于 Windows，无新增终端引擎。数据根由调用方预建在本机固定盘，要求显式授予当前用户唯一的、对子目录和文件都可继承的完全控制权限，且所有者为当前用户。所有祖先路径禁止联接和重解析点，运行时持有不共享删除的目录句柄。拒绝替代数据流和保留设备名。对具有正确继承权限的新建子项，提升权限的进程可能默认使用管理员组所有者，只在创建时设回当前用户并复核。绝不修复已有对象。写入使用同目录独占临时文件、文件同步、替换及重新同步，验证范围限于本机进程重启。

[启动握手](../../apps/session-host/src/conpty.rs) 复用原版 Khor 对 ConPTY 初始光标查询的处理。实机未回复时，输出仅含四字节 ESC[6n，输入没有实际效果。现在先消费并回复初始查询再公布会话，后续查询仍交给终端。portable-pty 0.9.0 的 WinChildKiller 误判 TerminateProcess 返回值，End 以最初保存的子进程句柄的等待结果确认，无需按 PID 打开其他进程。测试方法见 [Windows 本机接续](../architecture/runtime-validation.md#windows-本机接续)。

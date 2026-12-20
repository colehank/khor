# 0007 · Runtime 分类接纳与有界等待

背景：16 个等待同一宿主的 Read，或16个真实大历史刷新，会占满旧 Node 的16个请求线程，导致另一会话 Input、Ping、History 直接被拒。只增加16不能保证交互，也会增加同时解析历史的内存。

## 复用与边界

Node 复用 Tokio 1.54.2 的单线程 I/O、FIFO Semaphore 和按需 blocking 池，不自建线程池或轮询调度。新依赖只进入 Headless Node；Protocol、SessionHost 和领域依赖方向不变。直接和传递依赖仍由 cargo arch 检查，CLI 原预算不改。

| 资源 | 上限（等待与执行合计） | 同步执行上限 |
|---|---:|---:|
| 所有已接纳连接 | 32 | — |
| Input／Create／End／Stop／Ping | 4 | 3 |
| Receipt／CreateReceipt／Read(MAX) 容量探测 | 4 | 1 |
| Read／History | 24 | 4 |
| 同一 Session 的 Read／History | 22 | 3 |

旧上限16约束的是同时处理的请求线程。现在连接等待与实际执行分开，阻塞执行总量下降为8；32个连接为20个普通短读突发与交互留出有界等待空间。背景全局24、单会话22的差额保留另一会话的排队位置，执行4／3的差额保留另一会话的读执行位。先取会话许可，再取全局许可，防止一个会话的等待者占满全部读执行位。

本机I/O和排队沿用2秒期限；排队超时后不再开始业务工作。已经开始的阻塞I/O无法强制取消，仍持有连接、类别和会话许可直到真实结束；客户端不等于释放执行资源。所有写入仍只提交一次，未知状态沿用原号核实，不自动重试。

没有接纳位置的连接只做小型 best-effort 拒绝，不为拒绝创建任务。接纳后的异步任务总量受32限制，帧大小仍为256KiB。背景或会话队列饱和返回明确的临时过载，不能表示为成功输出。未知帧连接把32全部占住、多个不同会话填满所有类别，仍可能临时拒绝或到期；此方案不是无限接纳承诺。

## 生命周期与成本

只有主I/O线程和既有子进程回收线程常驻。blocking 线程按需创建、最多8个，空闲500ms退回，不后台轮询。不会为每条连接创建OS线程，不为历史创建宿主。主动 Stop 不无限等待不可取消的文件调用，独立宿主保持原生命周期。

调度和输出仍可能受系统CPU、文件系统及宿主自身暂停影响。必须对照空闲两个线程、VmHWM 和活动期间采样，不能把收尾RSS当峰值。Linux release 的实际验收见 [Runtime 验证](../architecture/runtime-validation.md)，macOS 需独立测物理占用。

## 正反例

- 16／20个短时 Read 或真实1MiB PTY 历史（约4MiB JSON）并发，背景全部读成功；另一会话 Input、Ping、Receipt、History 和实际回显继续可用。
- 同一宿主短时暂停时，同会话 Input 可等待原宿主恢复，但不会因背景读占满 Node 被拒；原进程和输入回执保持一致。
- 40条A会话读饱和时，一部分明确临时过载；B会话仍能输入并读到实际PTY回显，不能靠丢掉全部读过关。
- 取消等待者后会话键必须回收；客户端超时后真实阻塞工作仍占位。输入撤权、接管、断线恢复与原回执测试继续执行。

参考：[Tokio Semaphore 公平性](https://docs.rs/tokio/1.54.2/tokio/sync/struct.Semaphore.html)、[blocking 池上限与空闲回收](https://docs.rs/tokio/1.54.2/tokio/runtime/struct.Builder.html)、[spawn_blocking 不能强制取消](https://docs.rs/tokio/1.54.2/tokio/task/fn.spawn_blocking.html)。

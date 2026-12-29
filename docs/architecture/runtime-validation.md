# P1 · 本机 Runtime 验证

实现与协议：[决策 0002](../decisions/0002-local-runtime.md)。Node 和 Session Host 支持 Unix 本机运行。Windows 已支持下文单独验证的本机 ConPTY 子集。此协议不能接管旧安装版数据或宿主。

## 复现

在仓库根目录执行 README 的 [Runtime 命令](../../README.md#本机-runtime-验证)。`verify.py` 的三个位置参数分别为 Node、Host 和尚不存在的私有测试目录。脚本保留隔离数据供复核，退出时停止自己启动的 Node 与会话。`--alternate-node PATH` 使用另一个实际构建进行跨构建接管和回滚；省略时只验证同版重启。

真实进程用例覆盖初次目录创建竞争、同目录单实例、独立目录、遗留锁、错误凭证／协议／代次拒绝、真实 PTY、并发观察、节点终止后的同 PID 续接、创建重试、丢输入回执后查询和重试、有界输出与 gap、终态尾部、自然退出回收、不兼容保留，以及精确 1024 个回执的边界和淘汰后继续输入。

背压用例运行真实 `/bin/sh -c 'stty raw -echo; echo ok > ready; sleep 7'`，待 PTY 不读数据后提交允许上限 16384 字节，验证 Read／Receipt／End 仍响应，重复未知事务不再次排队，忙时新事务拒绝，最终宿主确实退出。输入 delivered 只保证 PTY 写入完成，命令执行结果由输出确认。

## Windows 本机接续

使用支持 ConPTY 的 Windows 和 Windows PowerShell 5.1，在已存在的本地实验目录运行。脚本为每轮创建独立的私有子目录，保留证据，只停止该轮测试进程。

```powershell
cargo +1.95.0 build --locked -p khor-node -p khor-session-host
cargo +1.95.0 test --locked -p khor-node -p khor-session-host -p khor-protocol
.\tests\runtime\windows.ps1 -Node .\target\debug\khor-node.exe `
    -HostBinary .\target\debug\khor-session-host.exe -Lab $env:LOCALAPPDATA
```

2026-12-29 在 Windows x86_64 MSVC、Rust 1.95.0 的隔离构建上，三个包共 20 项单测通过。[原生进程脚本](../../tests/runtime/windows.ps1) 连续五轮通过。

- 在真实 ConPTY 前暂扣首次光标查询，握手超时后用原进程句柄确认 Shell 已退出。另在运行中的 Node 验证 NativeCreate、NativeCreateReceipt、NativeRead 和 CLI 观察被明确拒绝，未生成会话。
- 同一目录启动第二个 Node 后，原端点及进程不变。额外 ACL、隐式所有权或继承、目录联接、错误 Node 与 Host 凭证、相对程序路径、已改变权限的会话记录、错误代次、失效控制权和冲突输入均拒绝。
- 运行真实 `cmd.exe /d /q` 并将 ConPTY 调到 103 × 31。写入环境变量及一次文件标记，强制结束 Node，再用新凭证接续原代次、原 Host 和原 Shell。重交同一已执行输入只获得已有结果，文件仍仅一行。发出八笔独立读取后，在收取这些回复之前提交下一笔输入，验证原环境变量及所有读取。该实验不度量同时执行的工作线程数。
- End 后检查两个进程退出，再从保留记录读取输出和原号回执。检查所有运行文件的所有者和唯一访问主体。夹具保留原始私有运行数据，包含本机凭证，勿上传这些文件。

此处验证了本机协议和 Session Host。Windows 的任务客户端、远端身份与写授权、原生 ACP、跨系统接续、断电落盘、系统注销或作业对象整体终止均需另验。

## 测量口径

`resources.py` 用 Linux `/proc` 实际采样 Node／Host／Shell 的 PSS、RSS、CPU ticks、全部线程的上下文切换和进程 I/O。先测空闲，再生成一万份明确标记的合成历史记录，并从 `/proc/*/task/*/children` 核对没有新增宿主。1／10／50 路使用真实 PTY 和 Shell；两次观察请求用于每条会话，最多四个读者同时执行，核对实际子进程集合不变。表中的请求合计不代表同等数量的同时在线客户端。

各段静置采样为 2 秒，是可复现的短基线，不代替长稳。上下文切换只是唤醒活动的代理，未使用 perf 测量内核唤醒事件；I/O syscall 计数不等于独立的网卡流量计数。数据与镜像都在隔离 tmpfs；验证 fsync 和原子替换的程序路径，不代表断电后持久盘恢复，也不代表 NFS 多机归属。资源结果不能直接外推 macOS／Windows 或真实智能体负载。

结束全部会话后，从 `/proc` 等待真实宿主 PID 消失，核对旧测试宿主镜像没有执行引用，随后删除那一份隔离镜像。当前无安装器或镜像仓库清理器，镜像管理按调用者指定的 Host_BINARY 路径进行；此项证明 OS 引用随宿主生命周期释放。

## 2026-12-19 Linux x86_64 实测

源码 `222e1bf99`，Rust 1.95.0，Cargo 默认 release；Node 与 Host 共享相同构建目录，使用 `/bin/sh`。隔离 tmpfs 的短采样结果如下，均是进程实测，历史数据是合成记录。

| 活跃 PTY | Node PSS MiB | Host 合计 PSS MiB | Shell 合计 PSS MiB | 创建 p50／p95 ms | 输入到回显 p50／p95 ms |
|---:|---:|---:|---:|---:|---:|
| 1 | 0.925 | 1.032 | 0.137 | 12.58／12.58 | 2.81／2.81 |
| 10 | 0.979 | 3.470 | 1.081 | 11.71／12.16 | 2.48／2.70 |
| 50 | 1.025 | 14.021 | 5.019 | 11.52／11.79 | 2.28／2.52 |

空闲 Node 为 920 KiB PSS、2628 KiB RSS，2 个线程；一万份历史访问后为 928 KiB PSS、2636 KiB RSS，实际子进程数仍为 0。两个 2 秒静置窗口均为 0 CPU ticks 增量、0 上下文切换增量、0 I/O syscall 增量。50 路时 Node 仍是 2 个线程。此处输入是单批文本事务，不是每个按键单独落盘。

各阶段分别新增 1／9／40 条会话，创建延迟是该阶段新增样本的分位数；交互在全部 1／10／50 条真实会话上执行。每条会话发送两次观察请求，请求合计 2／20／100，实际最多 4 个读者并发，`/proc` 验证子进程没有增加。结束后所有 Host PID 消失，旧镜像执行引用为 0，隔离旧镜像文件可删除。

[完整原始样本](evidence/p1-runtime/linux-release.json) 保留每进程的前后 PSS、RSS、CPU、上下文切换与 I/O；[跨构建检查结果](evidence/p1-runtime/cross-build.json) 来自两个哈希不同的 Node 构建。第一份来源 `60e00587e`，第二份为 `222e1bf99`，接管及回滚保留相同 Session、Host／Shell PID 与代次，输入不重复。早期构建曾有未缓冲大 JSON 与阻塞 PTY 写入缺陷，仅用作兼容版本切换对照，不作为最终质量通过版本。

首个 P1 没有可比的既有 Runtime release 基线；原 P0 CLI 是另一工作负载，继续独立守住原门限。当前 CLI 为 538752 字节、实测峰值 RSS 2300 KiB，未触及 1 MiB／8 MiB／200ms 原门限。P1 数据建立后续相同平台、构建与负载比较的基线，不将本次 tmpfs 结果设为跨平台通用预算。尚未完成 macOS／Windows 原生生命周期、持久盘故障注入、真实整机重启及长稳；未执行项不计通过。

## 输入回执发布回归

`rename` 只使文件可见，不能替代目录同步完成。活宿主用同一把短时内存锁发布回执状态和写入许可：只有 PTY 写入及完整持久化都成功才对外显示 delivered。同步失败的事务继续显示 unknown；相同 ID 重试读取原状态，不重放输入。内存回执随既有 1024 条窗口一起淘汰，不存明文按键，锁不覆盖 PTY 或磁盘 I/O。

Node 查询活宿主，不绕过它读取尚未发布的文件。宿主监听端口先于所有权释放的收尾窗口返回 unknown；所有权释放后，Node 显式同步记录与目录再对账。此时之前结果未知的输入可以被确认为 delivered，依据是幸存记录与新完成的同步，并非仅看到文件中的字段。宿主已停止时不向历史端口发送凭证。

Linux 定向回归使用测试目录中的 C 拦截器，仅注入私有 Host；构造函数移除注入环境，PTY 内 Shell 不继承，生产代码没有故障注入开关。测试分别暂停 delivered rename 后的目录同步、令该同步失败，以及暂停 Host 所有权释放。验证 Receipt、同 ID 重试、单次后继输入、Read／End、真实副作用只出现一次、收尾查询恢复，以及历史端口复用不会收到连接。原真实背压与 1029 笔连续输入验收保持不变。

先按 README 构建 Node／Host、创建私有 `runtime-lab`，再运行：

```sh
cc -shared -fPIC -O2 -Wall -Wextra -Werror tests/runtime/fsync_gate.c -ldl -o "$PWD/runtime-lab/fsync-gate.so"
python3 tests/runtime/receipt_publication.py target/debug/khor-node target/debug/khor-session-host "$PWD/runtime-lab/fsync-gate.so" "$PWD/runtime-lab/receipts"
```

`--case publish-pause|publish-error|owner-close` 可单独复现相应边界。旧基线 `c5c31ebdf` 的三个定向用例分别失败，修复后全部通过；没有增加输入重试或延长生产超时。

## Runtime 请求结果未知

本机传输期限维持 2 秒，不把等不到答复当成撤销或明确拒绝。`khor-node request` 对可能已投递、但失去答复的写请求输出非零退出码和 JSON：`ok:false`，`value.state:"unknown"`，携带原 `operation`、`request` 以及只读 `reconcile` 操作。JSON 不包含 cookie、工作目录、启动参数或输入字节。打印恢复操作不会自动执行它，也不会重发业务写入。

| 观察结果 | 含义与下一步 |
|---|---|
| `not_sent` | 在端点读取、版本／帧检查或连接阶段就失败，还未发送本次请求帧，不会覆盖同号旧操作的状态。不会自动重试 |
| `unknown` | 可能已接单或执行；保留原请求号，执行返回的只读核实操作。不能换号重发输入 |
| 明确的 `ok:false` 拒绝答复 | 原端点已返回拒绝，如错误代次、凭据失效、请求参数冲突或忙；不改写为 unknown |
| `unavailable` | 只读核实本身暂不可用；原业务结果仍须保留，不能据此推断未执行 |

创建使用新增的只读 `CreateReceipt`，输入使用原 `Receipt`。例如：

```json
{"CreateReceipt":{"request":"original-create-id"}}
```

查询不加载 Start 参数去执行，也不创建宿主。`confirmed` 带原会话公开身份，只表示已有创建记录，不保证当前仍在线或可写；`unknown` 表示已见接纳意图但尚不能确认对应宿主。`not_found` 仅说明本次读取时没有观察到意图，**不能证明此前结果未知的 Create 没有执行**：并发请求可能尚未发布记录。保持原号只读核实，不能以 not_found 触发自动重建。

保存的 request、Session ID、会话私有子目录中的 start.json 与原始 Start、最终 session.id 必须相互一致；start.json 会持久保留。悬空链接、读取错误、不安全目录、无效 ID 或损坏记录不得被当成 not_found／confirmed，也不能被 Create 覆盖后再启动第二个宿主。

旧 Node 可能明确拒绝不认识的 CreateReceipt；这是只读查询能力不可用，不是原 Create 已被拒绝。保留原 unknown 与请求号，待可核实的 Node 或人工对账，不回退为自动重发 Create。Input 的 delivered 仍只表示字节交给原代次 PTY，不表示 Shell 命令成功。

`tests/runtime/outcome.py` 只暂停自己创建的真实 Node，使 Create 和 Input 都在原期限内丢失答复；恢复后按原号只读核实，重启 Node 仍为相同 Host／Shell、一个输入副作用，缺失查询不产生宿主。另测明确拒绝、错误凭据、未发送、损坏和不一致记录。原基线 f95e8f71d 在 Create、Input 两项分别红测，协议单测还覆盖收到完整帧后丢答复、拒绝答复保持不变、发送前超大帧失败和恢复 JSON 脱敏。

```sh
python3 tests/runtime/outcome.py target/debug/khor-node target/debug/khor-session-host "$PWD/runtime-lab/outcome"
```

协议库的 `call` 继续通过 Result/Err 返回传输故障，不把故障伪装成成功回执；Runtime CLI／Node 边界才生成上述 JSON。远端终端、分享、接管与撤权继续使用既有授权和回执路径。

## 并发接纳隔离

[决策 0007](../decisions/0007-runtime-admission.md) 将有界等待与执行分开。Node 的同步执行总量从16降为8，按前台3、回执／容量探测1、读取4保留执行位；连接总量32，背景合计24，同会话背景22且最多同时执行3。先取得会话许可再取全局许可，一个会话不会占满所有读取排队／执行位。工作线程按需启动，空闲500ms回收；不会为每条请求创建线程。

`tests/runtime/isolation.py` 在原基线9827b1f25分别复现：16个等候暂停宿主的读、16个真实1MiB PTY历史的刷新，都使另一会话 Input、Ping、History 被 node busy 拒绝。新实现以相同 Linux、Rust 1.95.0、release 及 tmpfs 对照：

| 压力 | 背景读结果 | 前台 Input 最大耗时 | 实际ACK回显读取最大耗时 |
|---|---:|---:|---:|
| 暂停会话A，16／20读各3轮 | 108／108成功 | 1.94ms | 1.21ms |
| 真实约4MiB历史JSON，16／20读各3轮 | 108／108成功 | 1.83ms | 1.03ms |
| 同一会话短时暂停后恢复，16／20读各3轮 | 108／108成功 | 551.85ms（含宿主暂停） | 1.13ms |
| A会话40读饱和 | 22成功、18明确临时过载 | B会话1.73ms | B会话1.09ms |

所有普通读都必须成功，不能靠全丢背景读过关。饱和拒绝只允许明确的临时会话／类别／连接过载；B仍须输入、Ping、查询回执、读取History并从真实PTY读到ACK。每笔输入只提交一次，再只读核对回执与一个副作用；未增加业务重试或单次超时。

[原始样本](evidence/runtime-admission/linux-release.json) 包括5ms活动采样、`VmHWM`、`smaps_rollup` RSS/PSS以及空闲前后快照。此轮峰值6线程、历史采样RSS峰值12148KiB，VmHWM为9480KiB；内核VmRSS/VmHWM近似计数可能低于精确页表采样，验收取两者较大值，不能用收尾RSS冒充峰值。脚本保留Linux release的32MiB峰值和10线程上限以拦住退化，P0 CLI预算不变。

空闲仍为原来的2线程；冷空闲PSS约1.2MiB（原P1参照约0.9MiB）。历史压力后线程回到2，热PSS约8.5MiB，包含分配器保留，不宣称立即回到冷内存。会话接纳键最后使用者离开即删除，1000个历史键和取消等待者的测试验证没有保留会话表。当前实测只代表Linux短负载；macOS物理占用与长稳另行测量。

```sh
cargo build --locked --release -p khor-node -p khor-session-host
python3 tests/runtime/isolation.py target/release/khor-node target/release/khor-session-host "$PWD/runtime-lab/isolation"
```

32连接或分类等待队列确实饱和时仍会拒绝新请求；背景单会话22的位置与24全局位仅保证至少另一会话有余量，并非任意数量会话的无限接纳。排队过期后不新启动业务；已开始的阻塞I/O仍持有全部许可直到实际结束。主动Stop不无限等待阻塞系统调用。原回执发布、结果未知、真实背压、远端接管／撤权与重连验收继续执行。

## QA.1 已有 Shell 的并发读取

Node 访问已有会话时逐次只读校验数据根、sessions、会话目录和记录的属主、权限、文件类型以及会话标识。请求仍须通过原来的代次和作用域校验。创建路径保持独立。旧实现每次读取都先对已有目录发起 mkdir，在 NFS 上即使得到 EEXIST 也会占用执行位。单会话同时执行 3 笔读，8 笔分成 3 批，单次多等 750ms 就足以耗尽原有的 2 秒期限。

Linux 可用支持 -P、-D 与 delay_enter 的 strace 复核。下面的命令创建新的独立目录，只跟踪本次启动的 Node，保留真实 SessionHost 和 PTY。先对已存在目录做注入正对照，再对该会话目录的 mkdir 和 mkdirat 注入 750ms。脚本同时提交 8 笔 Read 和 1 笔 Input，随后核对回显、单次副作用和 History 的会话身份。实验不扩大接纳上限，不延长期限。

```sh
cargo build --locked -p khor-node -p khor-session-host
mkdir -p "$HOME/khor-netlab"
lab="$(mktemp -d "$HOME/khor-netlab/read-pressure.XXXXXXXX")"
python3 -BS tests/runtime/read_pressure.py target/debug/khor-node target/debug/khor-session-host "$lab/run"
```

Turing Linux x86_64、NFS 家目录、debug 构建，同一 SessionHost 二进制的实测样本如下。mkdir 次数统计至 History 验证结束，包含 Input 和回显轮询。

| Node | 目标目录 mkdir | 8 笔 Read 成功 | 最慢一笔 | 输入副作用 |
|---|---:|---:|---:|---:|
| 02d01a7fc | 12 | 6 | 2008.0ms | 1 |
| 只读校验 | 0 | 8 | 259.5ms | 1 |

这组对照确认了冗余目录写入的影响。真实 NFS 的元数据读取、新建会话、持久化回执仍可能变慢。测试不保证任意文件系统停顿期间可用。tests/runtime/verify.py 另用已退出的 Shell 验证权限变化、符号链接替换、记录身份错误和过期代次均被拒绝。

## QA.1 写入预留期间的读取

同一测试会话只向 Node 提交一次输入，分别在 Host 保存输入序号、待决回执、最终回执时暂停该目录的 fsync 约 2.22 秒。Turing Linux 的一次对照中，原 Host 直接读分别等待 2560ms、2357ms、1.2ms，经 94b7814c2 Node 的前两次读取在 2 秒到期。只冻结最终回执时，读仍可用。这将阻塞定位到 Host 接收线程中的两次同步持久化。

现在沿用单槽写入线程，接收线程先预留序号和未决回执。落盘顺序仍然是高水位、待决回执、写 PTY、最终回执。确认两项预留落盘后，原 Host 复核私有路径、会话身份和控制权。释放或到期发生在此检查前，写入就不会进入 PTY。此后不持锁等待 PTY，已接纳的输入仍可能完成。远端 Gateway 对已接纳输入的边界沿用[远端终端契约](remote-terminal.md)。回执窗口仍为 1024，待决时相同令牌只返回原结果，新输入不会排队。预留或最终发布失败均不把未确认输入标为已完成。

复用上方输入回执发布回归命令。除原三例外，receipt_publication.py 在同一隔离 Host 夹具中新增七个用例，覆盖高水位和待决回执两处冻结、两处 I/O 错误、释放控制权、切换会话代次、Host 崩溃与随后 Node 重启。可加 `--case highwater-pause` 或 `--case reserve-pause` 单独复核。前两例在持续冻结到读取结束时分别用 2.83ms、3.65ms 完成了读取。它们只证明同一 Host 的同步磁盘写入不再挡住读取。Node 本身的元数据读取和远端网关核权仍可能受慢盘影响。

## QA.1 派生进程延后锁释放的诊断

2026-12-29，协调者提供的 Turing Linux 私有 NFS 满并发 host 单测追踪显示，两次独立 admin.lock 获取成功后，另一线程在 85.380371 发起 `CLONE_VM|CLONE_VFORK|SIGCHLD`，没有 `CLONE_FILES`，调用持续 2.336750 秒。原线程在 85.517557 与 85.549956 关闭锁描述符成功；87.023500 与 87.023531 的后续获取仍得到 EAGAIN。子进程 87.768584 才读取动态加载器缓存。这支持 fork 到 exec 之间继承的打开文件描述仍保留 flock，而不是 clock 测试主动启动了同目录后台事务。

独立 Python 控制探针在同一 NFS 上观察到：子进程仍活着时，父 owner 只 close 后新获取被拒绝；父 owner 先显式 unlock 再 close 后立即可获取。CLOEXEC 只保证 exec 时关闭，不消除 exec 前的继承窗口。该实验不证明所有 NFS 阻塞均源于继承，也不能替代完整 host 回归。

确定性单测 `logical_owner_release_does_not_wait_for_an_inherited_description` 用 `File::try_clone` 共享同一打开文件描述，覆盖原 owner 活着时拒绝第二 owner、释放逻辑 owner 后不等待副本关闭即可接续，以及旧副本关闭不释放新 owner 的锁。它不派生进程、不依赖时间与重试。在原裸 File 关闭实现上，预期在 owner 释放后立即接续的断言失败。

```sh
cargo test --locked --offline -p khor-network --features p2p logical_owner_release_does_not_wait_for_an_inherited_description
```

修复应只在最终逻辑独占 owner 结束时显式解锁，不能在 Arc 克隆、仍在执行的磁盘任务或有意跨进程继承的 PTY/回执 owner 上提前解锁。立即拒绝第二写者、撤销检查及请求期限保持原契约。

协调者随后在 Turing 对 d579eb496 的确定性单测复验：0/1 通过，失败信息为 inherited descriptor retained the released owner lock / WouldBlock。独立探针在 APFS 与 NFS 都得到只 close 被挡、显式 unlock 可接续的同方向结果。

实现以不可克隆、无内部 FD 接口的 `RecordLock` 管理 PrivateStore 的 admin、session、sharing gateway、relay gateway、clock 与 slot。Unix 的最终 guard Drop 显式 unlock；Windows 沿用原 File 关闭行为。Relay GatewayOwner 仍由 Arc 留存到所有检查工作退出，slot 仍留存到载体清理完成。终端 runtime 的 Gateway 沿用已有 Arc 生命周期，在最终 Drop 解锁；没有修改通用 protocol::lock，因此有意跨进程继承的其他 owner 不受影响。同类 guard 与 terminal 回归还覆盖 Arc 非最终释放不能解锁。没有增加重试、期限或并发限制。一次性 Python 控制探针与输出私有目录的诊断已移除；terminal 失败仅保留数字索引、状态与错误类别。

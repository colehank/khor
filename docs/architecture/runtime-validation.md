# P1 · 本机 Runtime 验证

实现与协议：[决策 0002](../decisions/0002-local-runtime.md)。Node 和 Session Host 的平台实现为 Unix，其他平台可以编译并明确报告尚不支持。此协议不能接管旧安装版数据或宿主。

## 复现

在仓库根目录执行 README 的 [Runtime 命令](../../README.md#本机-runtime-验证)。`verify.py` 的三个位置参数分别为 Node、Host 和尚不存在的私有测试目录。脚本保留隔离数据供复核，退出时停止自己启动的 Node 与会话。`--alternate-node PATH` 使用另一个实际构建进行跨构建接管和回滚；省略时只验证同版重启。

真实进程用例覆盖初次目录创建竞争、同目录单实例、独立目录、遗留锁、错误凭证／协议／代次拒绝、真实 PTY、并发观察、节点终止后的同 PID 续接、创建重试、丢输入回执后查询和重试、有界输出与 gap、终态尾部、自然退出回收、不兼容保留，以及精确 1024 个回执的边界和淘汰后继续输入。

背压用例运行真实 `/bin/sh -c 'stty raw -echo; echo ok > ready; sleep 7'`，待 PTY 不读数据后提交允许上限 16384 字节，验证 Read／Receipt／End 仍响应，重复未知事务不再次排队，忙时新事务拒绝，最终宿主确实退出。输入 delivered 只保证 PTY 写入完成，命令执行结果由输出确认。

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

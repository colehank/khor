# ADR 0018　Windows 接续远端 Task 的 Shell

Windows 客户端复用现有的 iroh、Task 查询、终端授权和输入回执。开发构建只需启用 `tasks`。Windows 上的 `khor-peer` 仅接受 `init`、`id`、`pair`、`revoke`。`khor-task` 接受远端 `terminal`、只读 `result` 和一组受限的 `call` 操作，含查询存储代次、向指定执行机提交 terminal 任务、按原号查回执、绑定和读取会话。Windows 端拒绝提供远端服务、执行 Run、本地 Task 管理或发布文件。此次未增加终端引擎。

## 私有文件

复用 Protocol 中已有的 Windows 文件句柄、SID 和 DACL 校验。启动前显式准备当前用户独占、固定本机磁盘上的数据根目录。根目录要求当前用户为所有者，且仅有一条显式、可继承的完全控制 ACE。身份、配对、锁、配置及操作记录不接受额外的访问主体、重解析点、硬链接和超限内容。操作文件也须位于这样的私有根目录。验证已有对象失败时直接拒绝，不修复权限或生成替代身份。

Network 的默认依赖仍然没有本地业务 crate。只有 `p2p` 在 `cfg(windows)` 下可选用 `khor-protocol` 的 `private_records`，并禁用依赖默认特性。唯一入口是 [windows_io.rs](../../crates/network/src/p2p/windows_io.rs)。禁止导入 Session、IPC 和 Runtime 指令。架构门检查真实 Cargo metadata、唯一入口和负例，其他平台、dev/build、默认激活、反向依赖都要失败。Session Host 的传递依赖检查维持原规则。

## 当前权限和交接

Task 由发起设备的配对代次或本机 owner 绑定和读取。每次连接均查询当前任务版本并验证终端的执行机、会话、代次和权限。重连需要沿用原身份和 attachment。写入结果按原号查证，禁止重发。第二个设备即使已经配对并且获授该终端的读取权，也不能借 Task ID 继承发起者权限。

## 原任务结果

`khor-task [--network POLICY] result DATA BIND DEVICE HINT TASK_JSON RUN [ARTIFACT_INDEX]` 使用已配对的查看者身份。任务引用必须指向显式选择的执行设备，Run 编号必须与回执一致。默认仅读取进度和成果元数据。只有附带整数序号才按该回执中的原引用读取一份成果，核对长度、版本和指纹。执行机独立校验进度和正文权限，仅获进度权限时保留进度，正文返回拒绝。连接期间查看者在本机的配对代次发生变化也会拒绝输出。客户端沿用已有的 `run` 和 `body` 操作，旧主机无需支持显示续期，读取不会重发原操作。Windows 的 `call` 文件白名单保持原样，不能借用它发起任意查询。

P5.3 的手机发起、电脑接管 Shell 写权仍需独立设计。建议在服务端增加显式、限时的观察授权，以 Task 版本、发起者与接收者配对代次、执行机及会话代次为边界。接管需单独批准，原子轮换唯一写控制权且保留输入高水位。换身份、撤权、超时和代次变化应同时终止观察与写入。需测试旧控制端拒写、双端争抢、原号核实及撤销后重配对，不能通过放宽现有 owner 校验实现。

## 复验

Windows 使用 PowerShell 5.1，选择专用实验父目录。离线回归使用保留域名且只测试配置和拒绝路径。真实跨端测试需要单独指定中继。

```powershell
cargo +1.95.0 test --locked -p khor-cli --features tasks --bin khor-task
cargo +1.95.0 build --locked -p khor-cli --features tasks --bin khor-task --bin khor-peer
.\tests\tasks\windows-client.ps1 -Bin .\target\debug -Parent $Lab -LocalOnly
```

Linux 端准备同一份测试脚本以及开发构建的 Node、Session Host 和两个 CLI。

```sh
cargo build --locked -p khor-cli --features tasks --bin khor-peer --bin khor-task
cargo build --locked -p khor-node -p khor-session-host
```

用具备两台实验机 SSH 访问权限的 Unix 控制端运行 [windows-pair.py](../../tests/tasks/windows-pair.py)。所有路径都用相应实验机的绝对路径。Linux 实验父目录须足够短以容纳 Unix 管理 socket。控制通道只传递实验指令、公有标识和结果。私钥保留在各自实验机，实际 Task 查询、终端输入和回执全部经过 iroh。客户端与服务端均固定为 `relay_only`，bind 和 hint 均为 `relay`。

```sh
python3 -BS tests/tasks/windows-pair.py \
  --windows "$WINDOWS_HOST" --windows-src "$WINDOWS_SRC" --windows-bin "$WINDOWS_BIN" --windows-parent "$WINDOWS_LAB" \
  --linux "$LINUX_HOST" --linux-src "$LINUX_SRC" --linux-bin "$LINUX_BIN" --linux-parent "$LINUX_LAB" \
  --relay "$RELAY_URL"
```

脚本会创建独占身份和合成测试 Shell，拒绝旧代次绑定，核对同一 Shell PID、原号回执和写入次数，撤销当前写权，再发放只读权限。第二个观察身份独立检查跨主体访问拒绝。Linux 清理会等待 Session Host 发布 final.json 并释放锁。观测结果见 [Windows 实测记录](../architecture/evidence/qa2/windows-task.md)。

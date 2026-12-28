# QA.2 Windows 发起并接续 Linux Shell

2026-12-29，在独立 Windows x64 和 Linux x64 实验目录验证。复验步骤与权限范围见 [ADR 0018](../../../decisions/0018-windows-task-client.md)。Windows 使用原生 PowerShell 5.1 和 MSVC，Linux 端复用 `fb6e021c5` 上的开发二进制，未更改已安装应用。网络使用 iroh 1.7.0，显式指定 `https://aps1-1.relay.n0.iroh.link./`，双方均只允许中继。

## 可重跑的结果

- Windows Rust 1.95.0 构建的 `khor-peer.exe` SHA-256 为 `ccebd459ba0f2f1061540f3982713eafe29b713dcbdb43cc8d0de2da7fca75ea`，`khor-task.exe` 为 `d2ff251da1cb81b9e5d794ba2287aa94f7e785b2cdc4c56486b97ccdc554a271`。构建使用 `CARGO_PROFILE_DEV_DEBUG=0`、`CARGO_INCREMENTAL=0`。
- Windows 上 `cargo arch` 通过 8 项，`cargo test --locked -p khor-network -p khor-host --all-features --lib` 通过 33 项，工具链为 1.100.1。依赖 Unix 私有目录创建、网关托管的夹具仍限 Unix。Windows 通过真实进程验证 SID 目录和任务权限。
- Rust 1.95.0 的 Node、Session Host 和 Protocol 共 20 项单测及 `tests/runtime/windows.ps1` 通过。`windows-client.ps1 -LocalOnly` 拒绝额外 ACE、硬链接配置文件、服务端命令、本机管理和超范围 Task 操作，双向检查本地配对与撤销。
- 真实网络试验先前在 Linux NFS 上出现过清理竞态，End 回包后 Session Host 仍会写最终记录。夹具改为等待最终记录和文件锁释放。下方为修改后两次运行的完整结果行。

```jsonl
{"passed":true,"relay_only":true,"same_pid":2831555,"observer":"denied","original_receipt":"delivered","after_revoke":"denied"}
{"passed":true,"relay_only":true,"same_pid":2837529,"observer":"denied","original_receipt":"delivered","after_revoke":"denied"}
```

每次运行都创建全新身份。Windows 发起方提交 Task，错误会话代次绑定被拒，正确代次绑定成功。另一个已配对且具终端查看权限的身份读取同一 Task 被拒。首次写入后杀掉客户端，再以原 attachment 重连，检查 PID 和原号 100 的回执。Linux 撤销写入方的终端授权，仍在运行的连接不能继续写。降为只读后不能恢复写入，读取仍成功。Linux 验证合成标记文件恰好含一个 X。

上述结果覆盖原始设备重新接续。手机发起后授权另一台电脑接管、Windows 作为服务端、GUI 渲染、直连打洞与移动换网均未在本项验证。

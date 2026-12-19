# P2.2 · CLI接回远端同一PTY

构建 `cargo build --locked --workspace --features khor-cli/p2p`。本机不运行构建，以下命令供构建机和独立验收使用。设备身份和私有直连模式沿用[设备连接](device-network.md)，会话语义见[决策0004](../decisions/0004-remote-terminal.md)。

Linux端先按P1启动自己的测试Runtime并创建一条会话，记下其session、generation和Shell PID。两端显式配对仍仅允许状态；另行授权。

```sh
khor-peer grant-terminal PEER_DATA RUNTIME_DATA CLIENT_ID SESSION write
khor-peer serve-terminal PEER_DATA BIND_IP:PORT RUNTIME_DATA
# Mac/另一端，ATTACHMENT是调用者保存的稳定标识，例如my-terminal-view。
khor-peer terminal CLIENT_DATA LOCAL_IP:0 SERVER_ID SERVER_IP:PORT SESSION GENERATION ATTACHMENT write
```

首次stdout是attach结果，value.session包含同一Session／宿主代次及PID，value.grant仅为授权代号，不是本机IPC凭据。后续stdin每行一条JSON，stdout每行一个结果。

```json
{"op":"read","cursor":0}
{"op":"input","request":"100","bytes":[101,99,104,111,32,72,105,10]}
{"op":"receipt","request":"100"}
{"op":"detach"}
```

输出value.bytes为PTY字节，value.next是下一游标，gap明确告知窗口缺口。input请求ID遵守P1数字序号并递增，保存原请求标识、必要状态或摘要，避免落盘终端明文或口令。未知结果只查receipt，不盲发。EOF或连接断开不杀Shell；用同一附件与保存游标重新连接，若原连接还可能存活，用模式resume明确接管，旧连接之后不能再写。read模式只读，用EOF退出，不会释放别人的写者。写者detach后当前客户端不能输入，另一个附件默认busy。按会话独占一个授权写者，其余可显式授只读。

```sh
khor-peer revoke-terminal PEER_DATA CLIENT_ID SESSION
khor-peer grant-terminal PEER_DATA RUNTIME_DATA CLIENT_ID SESSION read
```

网关只接受已有会话，不开放远程Create/End/Stop。撤销状态配对会同时清除其终端授权；再次pair不会复活旧会话权。写Shell只适用于本人可信设备，具有该用户Shell权限，不能当访客隔离。读写失败、超时或回执unknown不能当成未执行，先保留原请求查询。本轮没有GUI、raw-TTY键盘协议或P2.3临时分享。

自动验收入口为 `python3 tests/terminal/verify.py KHOR_PEER KHOR_NODE KHOR_SESSION_HOST NEW_PRIVATE_DIRECTORY`。测试使用真实独立PTY和认证QUIC，在私有目录验证状态权限不升级、附件/主体竞争、原PID与输出、丢失控制端回复后查询原回执、重复请求只输入一次、127条写命令边界、resume与迟到旧控制、撤权重授。物理Mac到Linux与更多故障回归另记，未有证据不预填通过。

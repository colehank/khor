# P2.3 · 临时分享指定内容与服务

访客可以限时查看一条会话、投递文字或使用主人发布的固定服务。访客不成为本人设备，不获得原账户Shell、其他会话或整网发现。规则见[决策0005](../decisions/0005-temporary-sharing.md)，本人终端继续使用[P2.2入口](remote-terminal.md)。

构建 `cargo build --locked --workspace --features khor-cli/p2p`。两端各用新建私有DATA目录初始化自己的身份，不能使用已安装Khor数据。资源机先启动分享网关，再签发临时授权。网络只使用显式单播IP，不公开发布或回退公共设施。

```sh
khor-peer serve-sharing OWNER_DATA IP:PORT RUNTIME_DATA
# 网关运行后，在同一执行机由本机管理员发布和授权。
khor-peer publish-inbox OWNER_DATA notes
khor-peer share-machine OWNER_DATA GUEST_ID notes view,input,export 120
# 只查看专用无敏感内容PTY，从此刻输出开始。
khor-peer share-session OWNER_DATA RUNTIME_DATA GUEST_ID SESSION view 120 --raw-output
# 固定服务出口，只支持HTTP GET /，服务端不会跟随重定向。
khor-peer publish-exit OWNER_DATA health SERVICE_IP:PORT
khor-peer share-machine OWNER_DATA GUEST_ID health egress 120
```

本机签发结果包含grant ID、允许资源及代次、起点和期限。将资源机身份、明确地址和grant ID传给指定访客，不传本机cookie或私钥。无需给访客pair。只给view时，export和input均拒绝。允许原始PTY查看仍可能暴露输出里的秘密，重绘不保证隐藏过去内容，主人应使用专用会话。

```sh
khor-peer guest GUEST_DATA LOCAL_IP:0 OWNER_ID OWNER_IP:PORT GRANT_ID
```

首次stdout自动Inspect，返回此授权仍有效的资源ID、代次、起点、种类、权限和期限，不返回出口地址、其他主体或其他资源。每行stdin是一个命令，stdout每行一个绑定主体/设备/grant的结果。例如使用Inspect返回的代次与起点。

```json
{"target":{"resource":"notes","generation":"FROM_INSPECT"},"action":{"op":"input","request":1,"text":"请核对这份输出"}}
{"target":{"resource":"notes","generation":"FROM_INSPECT"},"action":{"op":"receipt","request":1,"operation":"input"}}
{"target":{"resource":"notes","generation":"FROM_INSPECT"},"action":{"op":"read","cursor":0}}
{"target":{"resource":"notes","generation":"FROM_INSPECT"},"action":{"op":"export","cursor":0}}
{"target":{"resource":"health","generation":"FROM_INSPECT"},"action":{"op":"egress","request":1}}
{"target":null,"action":{"op":"inspect"}}
```

同一grant的input与egress共用递增请求序号，从1开始。相同ID/动作/资源/内容重试只返回已有回执，不重新输入或访问出口。旧回执已淘汰时也不重新执行。egress的started或unknown表示结果不能确定，不能据此重发。收件箱文字只作为数据保存，本机可用 `khor-peer inbox OWNER_DATA notes` 查结果，不会送入Shell。查看数据不禁止访客另行复制，export只是显式受检的服务端操作。

```sh
khor-peer revoke-share OWNER_DATA GRANT_ID
khor-peer unpublish OWNER_DATA notes
```

撤销在执行机提交后，旧连接和旧快照都无法继续操作。撤销一条授权不会扩大或取消另一条授权，曾经收到的内容不能收回。EOF关闭自己的连接。普通断网可重连，过期不续时，分享网关重启则所有临时grant失效并需重新签发。Node重启与分享网关重启不同，不会自动撤销尚有效的grant。P2.2原Shell及本人授权不因此消失。

每条grant最长3600秒，最短1秒。最多8个发布服务、8条grant，每条至多4个显式资源。收件箱全局保留最多8条文字，每条256 UTF-8字节，各收件箱使用独立序号。回执最多8条，输入高水位保留在grant中。策略记录最多16 KiB，容量不足时写入失败，仍可撤销grant或下线服务回收。总连接名额16，其中访客最多占12个，握手仍共用原有有界准入。访客每连接至多256笔协议请求、300秒存续、30秒闲置，每笔5秒，CLI最多127条用户命令。写入前预检与实际操作共用五秒。并发阻塞IO限4，超时不假释放未完成工作，固定HTTP回复最多4096字节。

自动入口为 `python3 tests/sharing/verify.py KHOR_PEER KHOR_NODE KHOR_SESSION_HOST NEW_PRIVATE_DIRECTORY`。它使用真实私有QUIC、独立PTY及固定HTTP夹具，验证主体/资源/代次/起点/操作隔离、数据输入去重、到期和撤权、慢结果丢弃、HTTP在途取消、服务换代、记录容量回收、网关重启及本人会话共存。物理跨机验收单独记录，不把本机夹具当成两台机器已通过。

## 本轮自验范围

2026-12-20，隔离Linux x86_64目录内，完整workspace、显式feature Network/Host、Clippy全目标全特性、架构及依赖范围检查通过。真实分享脚本重复通过，额外确认12条访客连接满额时第13条拒绝，本人status与原PTY仍可用。单元负例 `expired_or_cancelled_queued_work_never_runs_an_inbox_mutation` 证明等待并发名额时跨过期限或被取消的任务不执行。

原P1真实进程与回执发布故障、P2.1真实身份/换提示、P2.2真实PTY/接续/回执回归均通过。默认release CLI为539152 / 1048576字节，峰值RSS2164 / 8192 KiB，warm median 0 / 200 ms。P2.2已有的高频kill-resume旧半开连接占满额度问题由独立审查复现，另行修复，本阶段不以增加连接池或缩短全局超时掩盖它。

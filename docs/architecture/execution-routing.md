# 执行设备与借网出口

P3.2 的无界面入口是 `khor-route`（`cargo build -p khor-cli --features p2p --bin khor-route`）。[决策 0010](../decisions/0010-execution-and-exit-selection.md) 说明身份、权限与传输边界。它复用现有私有设备身份、配对确认、Network 配置和目录，不替用户发现或确认陌生设备。

访问者身份从本机私有 identity 读取，远端从 QUIC 的认证身份取得；请求体不能选择访问者。执行选择固定 device、resource、generation、operation。可选出口另外固定 device、resource、generation 和 IP:port。网络失败与撤权不会改选本机或第三台。Workbench `Selection` 可以保留并交给新连接的 `restore_selection`，或原终端选择的 `connect_selected_terminal`；这不替代当前授权。

## 文件和终端

`catalog DATA BIND DEVICE HINT` 读取 P3.1 授权目录。提供方继续用 `khor-peer publish-resource`、`grant-resource` 管理文件，`grant-terminal` 管理终端。`khor-route serve DATA BIND [RUNTIME]` 提供读取和路由，可选接入已经运行的 Runtime；不会创建 Shell。

`file DATA BIND DEVICE HINT RESOURCE GENERATION OFFSET [REVISION]` 从所选设备读取最多 16 KiB，返回总长、offset、bytes、eof、revision。继续读取必须带原 revision；换一个连接也一样。`local-file DATA RESOURCE GENERATION OFFSET [REVISION]` 明确使用本机所有者权限，不伪装成远端。目录不含路径，客户端不能传文件路径。提供方读前后复核 grant、admission、gateway、有效期、路径和实际文件对象。

发布授权的是提供方的规范路径。管理员在该路径替换普通文件后，新的 offset=0 无 revision 请求可读取新文件；旧 revision 的任何继续请求被拒绝。符号链接替换被拒绝。revision 是发布代次与文件对象元数据的散列，不暴露 inode/时间，也不宣称冻结了整个文件内容；调用者若要一致的多块结果，任何 revision 变化都要重新开始。空文件、整块末尾与 offset=length 是有效 EOF；越界被拒绝。

`terminal DATA BIND DEVICE HINT SESSION GENERATION ATTACHMENT read|write|resume` 使用 P2.4 原终端客户端，stdin 接收有界 JSON Action，保留同号 Receipt 语义。断开后用同一选择及 attachment 接回，绝不重新创建会话或重放 Input。CLI 不输出 attach grant。只读目录、文件与路由访问不启动宿主；关掉访问端不结束原 PTY。终端选择不接受 exit：本阶段不会悄悄给 Shell 改代理或改变网络环境。独立出口目前适用于下述固定目标 GET。

## 显式三端借网

以下命令中的 A/B/C 是分别运行在访问、执行、出口设备上的私有数据目录；`*_ID` 须经用户原有身份确认。A/B 双向配对，B/C 双向配对。C 无须把 A 加入个人设备网，但必须明确认可这个原发起人。

1. C：`publish-exit C exit TARGET_IP:PORT`，保存返回的 EXIT_GENERATION。
2. C：`serve C C_BIND`。B：`publish-route B route C_ID C_HINT exit EXIT_GENERATION TARGET_IP:PORT`，再 `serve B B_BIND`。
3. C：`grant-exit C exit B_ID A_ID TTL_MS` 明确允许 B 为 A 打开固定目标 CONNECT；`grant-exit C exit B_ID B_ID TTL_MS` 只允许 B 自用，不能用于 A。
4. B：`grant-route B route A_ID TTL_MS` 明确允许 A 在 B 执行 HTTP GET。A：`routes A A_BIND B_ID B_HINT` 获取允许选择的 RouteInfo。它只证明 B 的当前发布，不承诺 C 在线或已批准。
5. A 在私有请求文件保存 `{"route":ROUTE_INFO,"request":1,"path":"/controlled"}`，执行 `fetch A A_BIND B_ID B_HINT REQUEST_FILE`。相同请求只用 `receipt ... REQUEST_FILE` 核实；不自动再次发送业务请求。

原 request 是访问者范围内严格递增的 u64，0 无效。保留最多 16 份原结果和最多 128 个访问者的 highwater；超出结果窗口的同号返回 retired，不重新执行。并发乱序的较小 request 可能已被 highwater 拒绝，调用者应先分配有序号并处理结果。highwater 不因清理旧正文或服务重启消失；本阶段不提供破坏防重放记录的清理命令。

完整结果为 complete；传输、超时、解析或已接单后的失败为 unknown，保留原请求号和选择，不含正文。 fetch 得到 unknown 时只在同一认证连接上自动查一次原号只读 Receipt；只有原选择下的 complete 才取代 unknown，不重新拨号、CONNECT或GET。明确 denied 不触发核实，核实被撤权/离线/仍未知时保留原unknown。原操作与核实各最多5秒，串联事务在连接建立后最多10秒；没有延长其它请求或C转发的截止。denied 是本次调用明确被拒绝，不能用它断言此前同号从未执行。not_observed 是查询此刻尚未看到记录，不能证明正在并发投递的原请求不会执行。retired 仅表示结果已不在保留窗口。核实只读，不启动 CONNECT 或 GET。原结果只在 B 原 grant id、admission、gateway epoch 与有效期仍一致时释放，读取 journal 与保存完成后均重新复核。撤权、重新授权或换服务 epoch 后不给旧正文，也不能把旧号变成新 GET。持久记录只保存原授权的散列标识，不能当凭据使用。

服务重启清掉服务 epoch 对应的 grants，必须重新授权，原 publication generation 和 journal 保留。新授权既不能读取旧授权正文，也不能把旧 request 变成新的执行。新工作需新请求号。C 的授权约束存量 CONNECT 流；已合法取得并保存在 B 的结果由 B 当前的结果访问权控制，C 不能撤回已经交付的字节。

`TTL_MS=0` 撤销对应授权。两个授权段在存量执行期间每 100 ms 复核一次，文件系统检查耗时也计入实际撤权延迟。流最多 30 秒，每方向 1 MiB，GET 正文最多 32 KiB；超限为 unknown，不重发。每节点最多 4 条转发/执行、8 条 HTTP 工作、4 条阻塞 policy 工作和4条文件读取；实际阻塞任务退出前不归还其槽。连接与握手仍受原 Host 总量约束，routing 与 guest 合计最多12条常驻连接，为原 terminal/status 留4条。网络过载可拒绝新请求，不能换目的地。HTTP driver 在完成、取消或超时后中止，未引入每请求无界线程。

CONNECT 使用 Hyper 标准升级和 Tokio 双向复制，支持半关闭。C 只连接发布的 IP:port，authority 和显式(B,A)授权必须匹配；B 只发送相对路径的 GET，固定 Host，不接收任意主机/端口。没有系统代理、环境代理、DNS、任意转发或 Peer Relay。将来 P4.4 的主机名/远端解析必须扩展明确授权，不能把 TCP 接入当作转授权。

本机执行可显式使用 `local-fetch DATA BIND REQUEST_FILE` / `local-receipt DATA BIND REQUEST_FILE`。它要求 selection.node 等于该本机身份，并要求现有 routing 服务的有效 epoch、给所有者本人的 route grant 及 C 的自用 grant；不创建第二个网关，不把远端失败改成本机执行。

## 可复现检查

文件和 GET 正文的 HTTP wire 可协商标准 base64，避免十进制 JSON 数组在中继链路膨胀。CLI stdout 与 journal 始终保留 byte 数组。新客户端发送 `x-khor-binary-encoding: base64`，新服务回复 `binary_encoding: base64`；无头旧客户端得到旧格式，新客户端也兼容旧服务数组回复。未知 encoding 拒绝。32 KiB 原始限制和5秒请求截止保持原值。

在单机私有隔离目录执行：

```sh
python3 tests/routing/files.py --route target/debug/khor-route --peer target/debug/khor-peer --root "$PRIVATE_TEST_ROOT"
python3 tests/routing/egress.py --route target/debug/khor-route --root "$PRIVATE_TEST_ROOT"
```

脚本使用真实 QUIC 身份、服务进程和受控 loopback 请求目标，所有源与数据均在给定目录。它们是单机多端实测，不代表跨物理设备或公网质量。不得使用现有用户数据目录或修改系统代理运行这些测试。

[Linux debug 脱敏样本](evidence/routing/linux-debug.json) 给出具体范围。required Rebuild quality gate 还执行 limits、release、terminal 与 pressure：实际存量撤权/到期、首答复遗失、原号只读核实、同 PID 接回，以及4条借网流期间的终端输入。pressure 用 /proc 的实际子进程、5 ms RSS/线程采样和 VmHWM，不把收尾 RSS 当峰值。release_gate.c 只注入一个私有测试 Host，并在构造时清掉注入环境；产品没有故障注入入口。compatibility.py 另需两份不同来源的旧/新构建，验证 wire 双方向、旧 highwater、旧启动拒绝和证据遗失；它不把同一二进制复制当升级。

Journal v2 保留 v1 全部 highwater 和原请求证据；缺少原授权证明的 v1 条目不给正文。第一次写 v2 前先在 routing-policy 写 journal_version=2，旧版 routing 启动会因不识别该字段而拒绝，不重写 policy 或 journal。缺失 v2 journal 也拒绝新执行，不能当初次使用。回退可用原 khor-peer 的终端/目录入口接回相同 PTY，借网须恢复支持 v2 的构建；不删除旧证据来换取回退可写。

`khor-route terminal` 与 `khor-peer terminal` 共用控制输入、15秒空闲续期和部分JSON缓冲。续期固定原选择、授权与代次，不重新选择设备，不夺取写者，也不改变出口授权。旧端保留原有额度，新端按[控制视图续期](../decisions/0012-controller-lease.md)逐段接纳。

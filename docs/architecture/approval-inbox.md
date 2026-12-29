# 移动审批收件箱

[ADR 0014](../decisions/0014-delegation-and-approval.md) 规定任务权威设备保存审批。发起任务、审批、读取产物和派发各自授权。当前唯一能力是 `fixture_publish`（隔离测试发布）。生产入口可以请求、查询、批准和拒绝。批准只生成限定目标、版本和有效期的决定，不执行任何发布。

## 跨机使用

使用本分支的正常构建。权威机 B 运行 `cargo build --locked -p khor-cli --features tasks --bin khor-task --bin khor-route`，Mac 构建机执行 `apps/mobile/ios/build.sh simulator` 获取无测试命令的模拟器应用。在已初始化并正在服务的 Task 权威机上，使用[委派执行](delegation-validation.md)中的准备阶段取得一个准确的 manifest。停在 prepare，跳过旧的 grant、approve 和 dispatch。已经准备好意图时无需重新提交。下例中的 TASK 和 ROUTE 为对应二进制的路径，DATA 是 B 的独占私有目录，MID 是这份 manifest 的完整 ID。

1. 在新安装的应用里通过「执行设备」创建本机身份。核对公开 ID 后，B 的所有者使用 `"$ROUTE" pair "$DATA" "$PHONE"` 准入该设备，PHONE 为手机公开 ID。手机「添加执行设备」输入 B 的公开 ID、手机本机地址和 B 的地址，核对后确认。手机可以与任务发起者 A 不同，不需要终端、文件或任务正文授权。使用中继时，先单独配置同一可达网络策略，并按正常配对步骤选择地址。
2. B 的所有者在本机单独授予这份产物的限时审批权，再明确发出请求。grant 和 request 都成功才有待审批项。下列命令使用 Bash 和 jq，每次只执行一项并检查 `state=confirmed`。避免在结果未知时重新授予或请求。

```bash
umask 077
REVIEW=$(mktemp -d)
review_admin() {
    jq -n --arg mid "$MID" --arg device "$PHONE" --arg op "$1" --arg request "${RID:-}" \
      '{op:"coordination",action:({op:$op,manifest:$mid,device:$device} +
         if $op=="grant_approver" then {ttl_seconds:300}
         elif $op=="review_status" then {request:$request} else {} end)}' > "$REVIEW/action.json"
    "$TASK" admin "$DATA" "$REVIEW/action.json"
}
review_admin grant_approver
review_admin request_approval
```

3. 保存响应的 `value.request` 为 RID。在手机上点已配对的 B，核对连接地址并选「查看审批」。核对版本、产物 SHA-256、目标节点、资源代次及截止时间。在页底批准或拒绝，并在弹窗确认。选择下一项只查询，不会提交。若 B 未启用此协议，先升级并初始化协调表。旧客户端仍可使用原有未进入收件箱的授权，不能绕过收件箱提交决定。
4. 在 B 上用 `review_admin review_status` 核对 `value.outcome.state`。批准时 `outcome.decision` 是原决定 ID，`applicable` 表示决定此刻仍有效。拒绝不会生成可派发决定。换版本后必须准备新清单。撤权用原 grant 操作并把 `ttl_seconds` 改为 0，再次授权必须重新发出请求。

## 操作与核实

协议复用 `khor-task admin DATA FILE` 与 `khor-task call DATA BIND B_ID HINT FILE`，每个 FILE 是一个 0600 私有 JSON 文件。新命令先确认 `info.approval_inbox=1`。远端不支持时拒绝，不回退到通用批准。以下操作用真实审批设备身份调用，省略 device 字段，MANIFEST 和 REQUEST 必须来自同一条目。

```json
{"op":"coordination","action":{"op":"approval_inbox"}}
{"op":"coordination","action":{"op":"review_status","manifest":"MANIFEST","request":"REQUEST"}}
{"op":"coordination","action":{"op":"resolve_review","manifest":"MANIFEST","request":"REQUEST","approve":false}}
```

- 首页仅返回一条，下一页传 `after` 等于上一条的 manifest ID。读不到原请求号时先从审批设备查收件箱。审批设备只看到自己当前准入和有效授权下的请求。看不到其他设备的审批或未授权正文。
- 结果不明确时，保留原请求号，仅执行 review_status。短暂离线不会伪造拒绝或审批成功。授权失效后不能继续查看或回答原请求。归档与长期独立审计不在此入口的授权范围内。
- 同一个 grant 仅允许一个请求和一次解答。写事务取得写锁后重新检查主体准入、目标准入、来源授权、执行范围、当前版本和时间。决定与收件箱状态在同一事务提交。并发响应、旧确认框、重放、改动 grant 或升级代次都不能批准新目标。授权和真实派发还需分别在执行边界复核。
- 动作只由所有者或审批者明确发起。管理端可为其他人授予不同权限，拒绝本次请求不会撤回其他已生效的独立决定。

回归入口为 `cargo test --locked -p khor-task-store --test coordination` 和 `python3 tests/tasks/approval.py --task "$TASK" --route "$ROUTE" --root "$LAB"`。使用隔离临时身份及回环 HTTP/QUIC，不发布任何内容。

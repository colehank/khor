# 显式自建Relay

本步提供固定iroh 1.7.0的relay_only路径。默认命令仍为私有显式IP直连，不会自动接入Relay或公共发现。策略依据见[决策0006](../decisions/0006-explicit-relay.md)。

配置文件与同目录文件均属于本机用户，目录0700、文件0600，须为非符号链接的单链接常规文件。token_file与ca_file均为该目录内单个相对文件名，不能使用绝对路径或上级目录。文件不放入版本库。

```json
{"mode":"relay_only","relay_url":"https://relay.example/","token_file":"relay.token","ca_file":"relay-ca.der"}
```

后两项可以省略。token最长4096字节，允许末尾一个换行，拒绝其他控制字符。ca_file是DER根证书，指定后只信任该根，省略时使用原生可信CA。URL只接受根路径，拒绝userinfo、查询参数与fragment。非回环强制HTTPS，字面量回环HTTP只用于隔离夹具。没有skip-verify、代理或自动直连策略。

```sh
khor-peer --network PRIVATE_CONFIG serve DATA relay
khor-peer --network PRIVATE_CONFIG probe DATA relay PEER_ID relay
khor-peer --network PRIVATE_CONFIG serve-terminal DATA relay RUNTIME_DATA
khor-peer --network PRIVATE_CONFIG terminal DATA relay PEER_ID relay SESSION GENERATION ATTACHMENT write
```

两端分别配置自己的Relay接入。probe-hints仅用于原有私有IP地址提示，relay_only明确拒绝该入口。临时访客可用相同--network前缀访问serve-sharing和guest，但其grant独立于本人配对，Relay令牌也不能替代临时授权，授权中不会附带接入令牌。relay占位明确表示不创建IP传输，不能在该模式传IP作为静默兜底。只握手或HTTP探针成功不代表业务可用。serve只有在指定Relay完成原生握手/认证、地址精确匹配且UDP绑定为空后才输出ready。身份读取、传输绑定、Relay注册共享五秒截止，错误指出阶段，仅枚举已观察到的拒绝/版本不兼容/未在线状态，不回显服务器不可信错误。

probe保持顶层ok、sequence、reply与transport。terminal保持原version、node、subject、ok、value，每笔一行，--network时额外带本地_network字段，不修改线上业务协议，也不增加stdout事件行。_network.timing_ms给出endpoint_ready、dial、response、first_response、overall。first_response从CLI开始到首个实际业务回包，overall在交互命令中包含等待stdin的时间，response只计本笔操作，input包含写前预检。

before/after是实际连接路径快照，列出kind、selected、是否配置Relay、RTT、QUIC字节/报文与STREAM帧数。UDP绑定为空、唯一selected路径为配置Relay且真实业务成功，才构成本步的承载证据。路径计数含其他控制流量，不能当逐业务请求包数。私有直连不启用额外采样。

只允许已配对设备status与获准终端操作，Relay凭据不代替业务授权。切断Relay不会改拨IP或其他设施。结果未知时查原输入ID回执，不自动重发输入。既有Session、Shell PID、代次和P1回执继续保留。

旧1.5中继只支持V2，须升级并配置规范Relay URL才能用于本策略，客户端固定V3且不降级。无法仅由通用注册超时区分旧版本、TLS、链路或其他原因。回环夹具复用未改动的iroh-relay 1.7原生server，支持标准HTTP与校验测试CA的HTTPS，开发构建入口为 `cargo build --locked -p khor-network --features p2p --example private-relay`。它不开放非回环监听或自动申请证书。

自动验收入口为[tests/relay/verify.py](../../tests/relay/verify.py)，已接入CI。隔离回环HTTP/Bearer与HTTPS自定义CA均使用真实原生Relay、QUIC和PTY，证书先独立openssl verify。覆盖已授权status、访客Inspect与撤权、Shell输入/输出、丢失回复后的原ID回执和去重、唯一Relay停止后不执行新输入、恢复后原回执可查，以及V2-only、错误根证书、缺失令牌、重定向不转发凭据等负例。每次恢复先在十秒内确认服务网关重新注册，再开始各自五秒的客户端操作，另记重新注册耗时。未接纳的输入没有回执槽，应返回拒绝并保持实际副作用不变，另查已接纳ID证明恢复通路有效。

这组回归已在Linux开发构建通过。公网跨机结果单独验收，不能把HTTP探针或夹具当成公网中继、切网、假活与多路径均已验收。

## P2.4 的自动模式

```json
{"mode":"auto_direct_relay","relay_url":"https://relay.example/","token_file":"relay.token","ca_file":"relay-ca.der"}
```

这是显式选择的自动直连与指定 Relay 策略，不改变默认配置。文件、凭据、证书及 V3 下限沿用上文。两端绑定明确 IP，目标也传 IP hint；原生 iroh 负责 QUIC、打洞与多路径。没有公共发现、环境代理或额外 Relay 兜底。

自动模式的 ready 表示明确 IP 已绑定。可选 Relay 尚未注册、离线、拒绝或不兼容时，健康直连仍可使用；它不承诺 Relay 已可承载业务。严格 relay_only 的 ready 条件及禁止 IP 的语义保持不变。CLI 的 ready 标识为 auto-direct-relay，本地 _network.mode 为 auto_direct_relay，实际选中路径仍以每笔真实回复的路径和 STREAM 计数为准。

本项分批推进。原生自动模式已在隔离真实 PTY 场景中，从保留原生 Pong 但丢业务数据的 Relay 切到直连，原连接与输入回执保持。相反方向的直连黑洞原生实现仍出现五秒超时，当前不能称为双向业务恢复已完成。独立夹具和同主 Endpoint 原生复拨实验见 [tests/recovery](../../tests/recovery/README.md)，后续恢复护栏必须在真实业务与授权负例通过后接入门禁。

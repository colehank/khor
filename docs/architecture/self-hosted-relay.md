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

两端分别配置自己的Relay接入。relay占位明确表示不创建IP传输，不能在该模式传IP作为静默兜底。只握手或HTTP探针成功不代表业务可用。serve只有在指定Relay完成原生握手/认证、地址精确匹配且UDP绑定为空后才输出ready。身份读取、传输绑定、Relay注册共享五秒截止，错误指出阶段，仅枚举已观察到的拒绝/版本不兼容/未在线状态，不回显服务器不可信错误。

probe保持顶层ok、sequence、reply与transport。terminal保持原version、node、subject、ok、value，每笔一行，--network时额外带本地_network字段，不修改线上业务协议，也不增加stdout事件行。_network.timing_ms给出endpoint_ready、dial、response、first_response、overall。first_response从CLI开始到首个实际业务回包，overall在交互命令中包含等待stdin的时间，response只计本笔操作，input包含写前预检。

before/after是实际连接路径快照，列出kind、selected、是否配置Relay、RTT、QUIC字节/报文与STREAM帧数。UDP绑定为空、唯一selected路径为配置Relay且真实业务成功，才构成本步的承载证据。路径计数含其他控制流量，不能当逐业务请求包数。私有直连不启用额外采样。

只允许已配对设备status与获准终端操作，Relay凭据不代替业务授权。切断Relay不会改拨IP或其他设施。结果未知时查原输入ID回执，不自动重发输入。既有Session、Shell PID、代次和P1回执继续保留。

旧1.5中继只支持V2，须升级并配置规范Relay URL才能用于本策略，客户端固定V3且不降级。无法仅由通用注册超时区分旧版本、TLS、链路或其他原因。回环夹具复用未改动的iroh-relay 1.7原生server，支持标准HTTP与校验测试CA的HTTPS，开发构建入口为 `cargo build --locked -p khor-network --features p2p --example private-relay`。它不开放非回环监听或自动申请证书。

本轮已先完成隔离回环HTTP/Bearer与HTTPS自定义CA的真实status冒烟，证书先独立openssl verify。完整正反回归和跨机结果另行补充，不能把HTTP探针或夹具当成公网中继、切网、假活与多路径均已验收。

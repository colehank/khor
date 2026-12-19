# 0006 · 显式自建Relay与实际路径证据

复用固定iroh/iroh-relay 1.7.0，不搬旧vendor或另写中继。默认仍为私有显式IP直连，Relay、公共发现和端口映射关闭。本步只增加显式relay_only配置，用原生clear_ip_transports删除IP传输，只有一个由本机管理员指定的Relay URL。没有自动直连升级或公共兜底。

非回环必须HTTPS，证书由原生可信CA或显式DER根验证，不提供跳过验证。回环明文仅供隔离夹具。凭据从配置目录的私有文件读取，以原生Bearer头发送，不放URL或命令行。RelayConfig将令牌绑定到指定URL，未配置域没有令牌。客户端不启用环境代理，不跟随WebSocket升级的重定向，应用协议不接受对端替换基础设施配置。

配置只在进程启动时读取，同一Host及端点必须共享同一份配置Arc，修改CA或凭据需要创建新端点。默认direct的None配置保持原调用方式。业务身份仍取TLS认证对端，配对与终端权限不因Relay接入扩大，本机IPC cookie不经过中继。

原生Relay V3是最低版本。旧1.5服务仅支持V2，需升级并配置规范relay URLs，客户端不静默降级。老服务可能只报告通用失败，注册超时仅提示核对版本、URL和可达性，不据此断言凭据或TLS错误。

ready使用一次五秒绝对截止，区分身份读取、传输绑定与原生Relay注册。只有官方状态确认指定Relay已连接，地址集合恰好匹配且无UDP绑定，才报告ready。路径诊断来自Connection.paths与每路径QUIC计数，独立记录拨号、实际业务响应和整体耗时。计数包括控制包，不声称逐请求包归因。默认直连终端不采集这些额外统计。

原生server只作为Network的开发依赖与回环example夹具，不进入默认CLI运行依赖。验证配置、证书、Bearer、V2拒绝、重定向与真实PTY业务，步骤见[自建Relay](../architecture/self-hosted-relay.md)。本步不代表旧G1～G8多路径、假活、Peer Relay或借网验收已完成。

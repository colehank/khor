# P2.4 上游单包来源

`vendor/iroh` 本步保留标准发布的 iroh 1.7.0 完整包，不是旧 Khor vendor 树。原包 SHA256 为 `1a77268a1eee8cc08d4379f5ec1fb141ed801e8d3b002cd2eaa339505dcb0359`，87 个文件的字节哈希见 [清单](iroh-upstream-files.json)。元数据许可为 `MIT OR Apache-2.0`，全文来自固定上游提交，见 [许可来源与哈希](licenses/sources.json)。原包中 Tailscale 衍生部分的 `LICENSE-BSD3` 及源码告知也完整保留。未修改密码实现、Noq、默认 feature 或版本。

本步仅引入可复核的标准来源并从 workspace 成员中排除，不切换产品依赖。后续三文件补丁、实际文件清单与反向重建标准包校验将登记到共用 vendor policy。path crate 的 RustSec/yanked 审计必须由同版本同 checksum 的 registry 镜像继续执行，不能依赖 cargo-deny 对 source=None 的行为，也不新增全局许可或公告豁免。

网络恢复还须通过连续故障、当前授权和未知输入不重放等边界。源码来源可用不表示扩展已通过验收。上游提供等价原生能力后，同条件回归与成本对照通过，再退出本地补丁。

固定 Noq 的真实 CID 缺失与路径名额耗尽分别记录，见 [CID 回归](cid.md)。这只补上标准传输实现的专项证据，不替代终端整体验收。

# Khor · rebuild

Khor 让你从一台设备访问另一台设备上的会话、文件和智能体。执行任务的设备和访问网络的出口可以分别选择。

这里是重建分支，目前只有设计与研究资料。可运行的原版保留在 [main](https://github.com/colehank/khor/tree/main)。

## 从这里开始

- [架构总图与会话模型](docs/architecture/rebuild.md) 说明任务在哪里执行、谁能操作，以及断线后怎样接回原会话。
- [选型记录](docs/decisions/README.md) 区分已确定方向和待验证方案。
- [技术尽调](docs/research/README.md) 汇集上游源码调查、替换条件与验收用例。

![设备连接、资源归属和开放插件接口](docs/architecture/rebuild.svg)

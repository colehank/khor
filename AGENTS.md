# Khor · rebuild

- 先确认当前工作树和分支。重建的实现入口是 [工作区与模块](docs/architecture/workspace.md)，设计依据见 [架构图](docs/architecture/rebuild.md) 和 [选型记录](docs/decisions/README.md)。
- [技术尽调](docs/research/README.md) 记录的是各章标注版本的行为。查原版时用 `git show 609cf5c1c:<路径>`，无需切换工作树。研究材料里的旧构建命令、源码路径与实验建议仅供参考。
- 优先复用成熟实现。按具体需求引入模块，说明复用范围、依赖和验证结果。保留会话归属、设备授权与断线恢复的边界。
- 新增成员或依赖时核对 [架构测试](tools/architecture/tests/dependencies.rs)，保持 Host 负责组装。检查声明的依赖，包括可选、构建、开发和平台特定依赖。
- 本机用于源码和文档。重型构建与验证沿用项目的远端构建环境。[检查命令](README.md#检查工作区)与 [rebuild 质量检查](.github/workflows/rebuild-quality.yml)对应。此分支未配置发布。

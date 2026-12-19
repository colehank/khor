# Khor · rebuild

- 先确认当前工作树和分支。重建的实现入口是 [工作区与模块](docs/architecture/workspace.md)，设计依据见 [架构图](docs/architecture/rebuild.md) 和 [选型记录](docs/decisions/README.md)。
- [技术尽调](docs/research/README.md) 记录的是各章标注版本的行为。查原版时用 `git show 609cf5c1c:<路径>`，无需切换工作树。研究材料里的旧构建命令、源码路径与实验建议仅供参考。
- 优先复用成熟实现。按具体需求引入模块，说明复用范围、依赖和验证结果。保留会话归属、设备授权与断线恢复的边界。
- 新增成员时登记[直接依赖](tools/architecture/tests/dependencies.rs)和[传递依赖策略](tools/architecture/tests/footprint.rs)。变更架构边界、预算或门禁时按[架构验收](docs/architecture/principles.md)补决策依据与正反例。声明和实际解析图都用 `cargo arch` 检查。
- 本机用于源码和文档。重型构建与验证沿用项目的远端构建环境。[检查命令](README.md#检查工作区)与 [rebuild 质量检查](.github/workflows/rebuild-quality.yml)对应。此分支未配置发布。

- 本轮及后续 rebuild 开发分支在独立验收和必需 CI 通过后合入 rebuild；确认提交已合入且没有未保存工作，再清理该轮远端、本地开发分支和对应 worktree。保留 rebuild 及其他任务的分支与工作树。协调者负责执行合并和清理。

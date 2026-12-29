# QA.3 来源与打包材料核对

核对基线：`e3ab2cbcdde958aabeffda34dda1fef4f8b65e0b`（2026-12-29）。
这是工程材料完整性检查，不是法律意见或发布批准。QA.3 与 P4.3 的功能验收记录
仍以 Project 验收卡和原始证据为准；这里没有运行二进制、签名或分发产品。

## 可复核清单

运行 `python3 tools/release/materials.py > inventory.json`，无需网络、Cargo 缓存或编译。
输出分别记录根产品锁、独立 Zed 组件锁、上游审计锁的 SHA-256，以及每个包的
名称、版本、来源和 registry checksum。缺失来源的条目是本地/path 候选，不能据此
认定为 Khor 自有代码。锁包含休眠特性、跨平台和开发依赖，不能当作实际装包 SBOM。
真实分发还须保存对应平台/feature 的 `cargo metadata --locked --offline` 解析图、
构建日志、原生链接清单、资源目录清单与最终包哈希。审计 workspace 不能混入产品。

## 实际使用与独立边界

| 范围 | 已有来源材料 | 尚需打包核对 |
| --- | --- | --- |
| GPUI 桌面、浏览器探针 | 固定 GPUI `72729192efec27c9f1072f5fba3c272dc38ee2fa`；根 Cargo.lock、deny.toml、p41/dependency-review.json | 按真实目标保留 GPUI、zed-font-kit、zed-scap、字形/图像相关传递依赖的原文许可和 NOTICE；根 deny 通过不代替文件收集 |
| 独立 khor-zed | Zed `3b41dc26161f439597e42a189131869c46775d8c`；build.py 校验源码归档、上游锁、manifest 和 component.lock；--offline --locked 构建 | 必须单独审查组件实际解析图及全部上游 path 包、资源和修改；根 deny 不覆盖此 workspace |
| libghostty-vt | 根锁固定 ghostty-vt / ghostty-vt-sys `0.9.0+ghostty-vt.1.0.1`；crates/terminal 可选 ghostty-vt；移动端 opt-in libghostty-vt | macOS、Android、iOS 分别保存 sys 构建取得的 Ghostty/Zig/原生静态库来源、校验和、许可证及实际链接证据；Cargo checksum 只证明 crate，不证明另行下载/预编译库 |
| 浏览器与系统界面 | crates/browser-embed/native/BrowserEmbed.swift 直接使用 WebKit；iOS UIKit；见 architecture/mobile-workbench.md | 不以 Wry 的研究或架构禁入词证明实际链接 Wry；以目标解析图/链接命令核实。系统 SDK 版本、运行时依赖及平台分发条款单列 |
| 字形与视觉 | architecture/desktop.md 说明系统字体、font-kit；iOS TerminalCanvas 使用 UIKit 字体；p41 已记录字体解析依赖 | 区分调用系统字体与打包字体。逐项列出最终包内字体、图标、主题、语法、图像及其来源/修改/许可原文；未扫描最终包前不声明资源完整 |
| 本地补丁 | architecture/vendor-policy.md、evidence/vendor-reviews.json、third_party/vte 许可、p24/licenses | 复用 vendor_policy.py 的归档/反向补丁/原文件哈希核对；保留对应源码与变更说明 |

Zed editor 的固定版本 Cargo.toml 明确声明 `GPL-3.0-or-later`，不能沿用 GPUI
或根工作区许可推断整个编辑器组件：
[官方固定版本清单](https://github.com/zed-industries/zed/blob/3b41dc26161f439597e42a189131869c46775d8c/crates/editor/Cargo.toml)。
此处仅记录声明，未对链接、再分发或授权兼容性作法律结论。正式分发前需复核实际
组件来源树的逐包声明、对应原文、适用告知及源码提供材料，并由负责人决定。

## 发布包应附的可追溯材料

- 源码提交、干净/脏状态、源码归档哈希、双锁及平台解析图、工具链与 SDK 版本。
- 实际启用特性、上游源码/补丁/构建脚本、原生依赖和资源文件哈希清单。
- 实际入包依赖的许可证原文、版权声明、NOTICE、修改说明与适用源码材料。
- 构建日志、独立测试证据、最终包哈希、签名核实记录及审批回执；未执行的填“未执行”。
- 每个平台分别登记“已构建”“已测试”“已分发”；跨平台和旧候选结果不得互相替代。

当前结论：来源锁定入口可追溯；最终组件许可证/资源汇编、平台原生依赖来源与最终
发行包核对尚未完成。该清单不能将 QA.3 或 P4.3 自动标为完成。现有 p42 政策报告
也明确不构成分发合规确认。正式发布仍待单独决定。

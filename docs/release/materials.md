# QA.3 来源与打包材料核对

当前源码复核为 #185 `0eab400d6`。首轮基线为
`e3ab2cbcdde958aabeffda34dda1fef4f8b65e0b`（2026-12-29），下方历史实测保留原版本身份。
这是工程材料完整性检查，不是法律意见或发布批准。QA.3 与 P4.3 的功能验收记录
仍以 Project 验收卡和原始证据为准；这里没有运行二进制、签名或分发产品。

## #185 纯文本复核

本节源码机复核只运行已有 `materials.py` 与 `tests/release` 纯文件单测，没有运行 Cargo、
构建、网络、安装器或包内程序。12 项单测通过。三个锁的实际解析结果列于下表。包数
是各锁内条目数，包含跨平台、可选和开发依赖，不能相加当作产品依赖数。

| 锁 | SHA-256 | 条目 | registry / git / source 缺省 |
| --- | --- | ---: | --- |
| Cargo.lock | `b5cc0e9a46fb659f4f4e439dbe26c090a556d6833df02993740cb9243d6d525e` | 919 | 873 / 22 / 24 |
| apps/desktop/zed/component.lock | `0e1df935b36b780d88b449fdd6c2bcd26c68101c5c13664e0cc5daa2d6a17c70` | 1076 | 958 / 28 / 90 |
| tools/architecture/upstream-audit/Cargo.lock | `eaff8e5c774db8e77f99ad0f5ed9ca2e50857f7a998724cf275b3ba90edfed86` | 366 | 365 / 0 / 1 |

相对首轮基线，根锁和审计锁已变化，Zed 组件锁未变。历史 mat39b 的锁与实际编译
输入也不能替换本次清单。`source` 缺省仍只表示本地/path 候选，不表示自有代码。
所有历史 `unreviewed` 和材料缺项保持原状。本节没有新增实际入包、审批或回滚证明。

```sh
python3 -BS tests/release/materials.py > "$PRIVATE_EVIDENCE/lock-inventory.json"
python3 -BS -m unittest discover -s tests/release -p 'test_*.py'
```

`PRIVATE_EVIDENCE` 由操作者指定为已建的私有证据目录。清单不含本机缓存路径。
保存的源码身份应明确是本次产品基线，不能仅用之后的文档提交代替构建身份。

## 可复核清单

运行 `python3 tests/release/materials.py > inventory.json`，无需网络、Cargo 缓存或编译。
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
| libghostty-vt | 根锁固定 ghostty-vt / ghostty-vt-sys `0.9.0+ghostty-vt.1.0.1`；macOS 普通默认 Ghostty，显式兼容/测试另记；移动端普通 native 经 mobile-ffi 启用 | Apple 默认使用锁定 XCFramework zip 并核验 SHA-256，无需 Zig，可用 GHOSTTY_RELEASE_DIR 离线提供；分别保存目标 slice、原生库来源/校验、许可及实际链接证据，源码构建路径另记 Zig；Cargo checksum 不证明另行下载/预编译库 |
| 浏览器与系统界面 | macOS browser 的 apps/desktop/native/browser/BrowserView.swift 使用 WebKit；crates/browser-embed 的 inprocess 探针独立；iOS UIKit | 不以 Wry 的研究或架构禁入词证明实际链接 Wry；以目标解析图/链接命令核实。系统 SDK 版本、运行时依赖及平台分发条款单列 |
| 字形与视觉 | architecture/desktop.md 说明系统字体、font-kit；iOS TerminalCanvas 使用 UIKit 字体，界面通过 UIImage(systemName:) 取系统图标；p41 已记录字体解析依赖 | 区分调用系统字体与打包字体。逐项列出最终包内字体、图标、主题、语法、图像及其来源/修改/许可原文；未扫描最终包前不声明资源完整 |
| 本地补丁 | architecture/vendor-policy.md、evidence/vendor-reviews.json、third_party/vte 许可、p24/licenses | 复用 vendor_policy.py 的归档/反向补丁/原文件哈希核对；保留对应源码与变更说明 |

Zed editor 的固定版本 Cargo.toml 明确声明 `GPL-3.0-or-later`，不能沿用 GPUI
或根工作区许可推断整个编辑器组件：
[官方固定版本清单](https://github.com/zed-industries/zed/blob/3b41dc26161f439597e42a189131869c46775d8c/crates/editor/Cargo.toml)。
此处仅记录声明，未对链接、再分发或授权兼容性作法律结论。正式分发前需复核实际
组件来源树的逐包声明、对应原文、适用告知及源码提供材料，并由负责人决定。

#185 的普通输入修复与实验边界见 [CLEAN-MOBILE53.md](../../tests/mobile/CLEAN-MOBILE53.md)：
B1 事件 provider/私有 IPC、实验 feature 和旧实验 runner 没有纳入该普通切片。
`device-qa`、`qa`、`task-fixture`、开发依赖与审计 workspace 也不能默认计入分发包；
应以本次实际 feature、compiler-artifact 和包文件分别登记。审计镜像与运行中的
本地补丁不是两份同时链接的库。

当前还需逐平台补齐以下材料，不能仅重跑锁清单：

- iOS 普通 native 静态库、SDK/系统框架与最终安装包；Android 现有 apk.sh 明确打入 x86_64 原生库，不能外推所有 ABI。
- iroh 1.7.0 的本地源带 LICENSE-BSD3 派生代码材料；p24/licenses 的 MIT/Apache 来源索引绑定较早上游提交，需与当前归档和补丁实际对应，不据名称推断材料齐全。
- 现有 mat39b 仍只覆盖旧版 Linux CLI；最终资源文件清单未扫描，本轮不生成汇总 NOTICE 或声称其不需要。

## 发布包应附的可追溯材料

- 源码提交、干净/脏状态、源码归档哈希、三个锁及平台解析图、工具链与 SDK 版本。
- 实际启用特性、上游源码/补丁/构建脚本、原生依赖和资源文件哈希清单。
- 实际入包依赖的许可证原文、版权声明、NOTICE、修改说明与适用源码材料。
- 构建日志、独立测试证据、最终包哈希、签名核实记录及审批回执；未执行的填“未执行”。
- 每个平台分别登记“已构建”“已测试”“已分发”；跨平台和旧候选结果不得互相替代。

当前结论：来源锁定入口可追溯；最终组件许可证/资源汇编、平台原生依赖来源与最终
发行包核对尚未完成。该清单不能将 QA.3 或 P4.3 自动标为完成。现有 p42 政策报告
也明确不构成分发合规确认。正式发布仍待单独决定。

## 离线包材料拒绝门

`python3 tests/release/check_package.py EXTRACTED_PACKAGE MANIFEST.json --source-root SOURCE`
只读检查已解包目录；不运行安装器或包内程序，不下载依赖。manifest 放包外。
`python3 -m unittest discover -s tests/release -p 'test_*.py'` 运行纯文件夹具。

manifest schema 1 的字段：

| 字段 | 内容 |
| --- | --- |
| stage | candidate 或 distribution；前者只核对候选材料且保留 unresolved |
| source_commit / platform / features | 实际源码身份、目标及启用特性，均必填 |
| locks | materials.py 输出的 locks 数组，必须与源码三个锁完全相符 |
| files | 包中**每个常规文件**的相对路径 → SHA-256；禁止软链接、缺项及额外文件 |
| components | 每项含 kind（cargo/native/system/resource）、source、status、files、license_files；每个文件须恰归属一个组件，许可须实际在包中 |
| unresolved | 明确未决数组；distribution 必须为空 |
| evidence | distribution 必须有 resolved_graph/native_links/resource_scan/build/tests/approval/rollback，每项为源码目录内的 path、sha256 |

系统动态依赖可用空 files 单列，仍需 source 及其适用材料，不能因无 Cargo 包而略过。
非 Cargo 的原生库、字体、图标等使用同一文件与材料规则。发行模式拒绝未 reviewed
组件或缺少许可文件的组件；这是一道保守的材料门，适用文件由负责人审查填写。
工具验证声明及证据文件的完整性，不能理解任意日志是否证明通过，也不能自动证明
组件枚举、GPL 材料或批准内容充分。不得用构造的 fixture manifest 替代真实验收。
最终包外部签名/公证/商店回执另存证据；本工具不伪造这些内容。

## 最终组合版回滚与审批缺口（源码核对）

[Runtime 夹具](../../tests/runtime/verify.py) 的 `--alternate-node` 已真正重启另一
Node，再回退原 Node，保留原 Host/Shell、代次、输入回执及拒绝错误凭据。
[Task 纵向夹具](../../tests/tasks/vertical.py) 核对同版 Node/网关重启、同一 Task
绑定和撤权；它不等同于跨版降级。[审批夹具](../../tests/tasks/approval.py) 验真实
认证 RPC，明确没有启用发布副作用。[委派兼容夹具](../../tests/tasks/delegation_compat.py)
检查新旧进程双方向和一次写入，但不是持久审批库降级演练。

下一轮独立 Linux 验收应保存旧版/最终组合版各二进制哈希、源码身份与工具链，先运行
`tests/runtime/verify.py NODE HOST NEW_PRIVATE_DIR --alternate-node OLD_NODE`；再按
相反顺序独立运行。该命令仅是已有回滚门，不能抵消以下未决项：

- 在同一隔离 Task/授权存储中做旧→新→旧→新，核对原 Task/revision/session
  绑定、原 Shell PID/代次、原号回执查询和同号不同载荷拒绝，不产生重复输入。
- 在切换前后分别撤权/只读重授，旧版本不得重新获得写权；旧版本不支持的新动作
  必须明确拒绝，不能降级成更宽授权。
- 保存待审批、已批准、已消费、过期和撤销记录后降级，核对原制品摘要、授权目标、
  原审批请求号及执行回执；换制品不得沿用批准，未知结果不得自动重做副作用。
- 最终组合版、双向切换及真实平台结果与原始日志须匹配；历史 dual01 只计 Runtime，
  不计 Task/审批或完整发行回滚。失败和未运行仍为未通过。

这些缺口尚未执行，不填虚假绿测或签名。预算文档要求升级保留宿主与回执、无重复
输入，不能用纯 JSON 文件测试取代真实进程。MacLab 本轮仅执行文件材料单测。

## QA.3 回滚夹具增量

现已有 [双向真实构建夹具](../../tests/tasks/rollback.py) 和
[隔离前置拒绝单测](../../tests/tasks/rollback_test.py)，详细命令与契约见
[Task 验收说明](../../tests/tasks/README.md#qa3-actual-build-rollback)。这补齐上述
“缺夹具”的源码部分；最终组合树与最终产物的独立验收仍须使用它重新运行。

重启的安全契约不是保留可执行的旧审批：路由服务每次轮换 epoch、清除旧授权，
旧制品依赖的原 route-ticket fingerprint 不再适用。必须保留原 manifest/decision
可观察性，同时拒绝旧批准用于新的副作用。夹具对 pending/approved/revoked 分别
检查 alternate 与恢复原版后的拒绝，并以同版重启为对照。显式重授 route 后原
artifact 仍不能新建意图；恢复使用明确的新合成只读 GET Task、制品、意图和批准，
先核实原 GET 没有自动重放，再只允许一笔显式新 GET。没有真实发布副作用。

本次两组二进制由协调者指定，来源为 `0b62ea8a109494ebf5ac636de20fae99eb6d58c0`
和 `47127c923d5692c87abbb2179e6dcf163890d91f`（后组更新 Task/Route，其余三项
哈希相同）。二进制来源声明与实测 SHA-256 分开记录；没有声称从本地源码重建。
因此 Task 网关是真实跨版，Node 为同二进制重启、原 Host 保持活跃；不得把它描述为
两个不同 Node/Host 版本的验证。最终组合版及更早不认识新状态的版本仍需另测。

### 2026-12-29 独立 Linux 实测

上述指定构建对上，Task 两方向各三种授权模式、各 alternate→original，共十二次
真实网关切换/Node 重启通过；原 Shell、Task 绑定、输入回执及一次副作用保持，撤权
和只读均拒绝写。审批 pending/approved/revoked 两方向六个独立案例全部通过，
同构建重启三案例通过。审批恢复每例两笔合成 GET：原始一笔与明确新建 Task 一笔；
没有自动重放原 Task。原版恢复检查随每个 phase 单独保存。

最初要求旧批准重启后仍可用的夹具红测保留；同构建对照及源码确认该要求与当前
授权 epoch 契约冲突。随后明确核对旧记录仍可读、旧权限不可执行和显式新制品恢复，
不是通过放宽授权消除红测。未修改产品实现。两项前置拒绝单测通过，拒绝相同构建
冒充跨版测试及覆盖已有状态目录。源码与 Turing 实际执行脚本 SHA-256 已逐一相符。

原始隔离状态保留于 Turing `~/khor-netlab/q3r0642`、`q3r0644`、`q3a0645`、
`q3c0647`、`q3same0648`、`q3final0649`、`q3control0650`；红绿日志、二进制与
脚本哈希、结果副本在协调证据目录 `rebuild-20261229/qa3-materials/`。这些结果不
覆盖最终组合版、更多历史版本、真实发布 adapter、手机或跨网切换，不能证明完整
QA.3 或发行材料已通过。

这些纯 Python 检查位于 `tests/release`，与已有测试夹具并列。`tools/*` 保留给 Cargo workspace 工具 crate；脚本移动时须保留源码根定位与材料检查命令。

## 收集 Cargo 实际构建材料

`python3 -BS tests/release/resolved_materials.py metadata.json artifacts.jsonl > cargo-materials.json`
读取同一候选源码、工具链、目标和 feature 的已保存输入；脚本不调用 Cargo。
协调者在可构建机器上保存 `cargo metadata --locked --offline --format-version 1`
及实际产品构建命令的 `--locked --offline --message-format=json` stdout；stderr 另存。
保留完整构建命令、退出状态、目标 triple、feature、源码身份、锁哈希与工具链版本。
应使用隔离 target 目录，不能拿测试构建日志替代产品构建。metadata 的平台过滤须与
构建相同。适配器要求至少一个 compiler-artifact 和末尾 build-finished success=true；
拒绝失败、空白或截断构建。它仍不能证明输入确由上述命令产生。

输出只枚举 compiler-artifact 观察到的包，包含 build script、proc macro、测试目标及
其 kind/features/test 标记；这些不是最终链接或入包依赖。未观察到的锁包不会列入。
原始 metadata/日志可能含本机路径，留在受控证据目录，不作为公开报告；输出删除
Cargo package ID 和 manifest 绝对路径；source 仅输出原字符串 SHA-256 指纹，
不输出可能含私有路径或 URL 凭据的原值。负责人用受控原始 metadata 对照指纹。许可证原文仍需发布前人工检查隐私。

每个观察包从 metadata 指定源码根收集根层 LICENSE/NOTICE/COPYING/COPYRIGHT
文件及声明的 license_file，输出相对路径、内容与哈希。越界或缺失 license_file 不跟随读取，明确记录人工收集阻断。
这是实际文件收集，不是按 SPDX 推测许可；子目录、上游归档内嵌资源或其他告知未
穷举，无材料时明确未决，所有包均保持 unreviewed。不能自动批准任何许可证。

本地/path 包不硬编码名称；因此新增 Noq 等补丁随 metadata 输入出现。仍须独立运行
vendor_policy.py 并保留实际源码来源、归档哈希、补丁与反向校验，不能把 source=null
理解为自有代码。GPUI/Zed 的非 Cargo 资源、Ghostty/Zig/native 链接和系统 SDK 仍按
上表单独登记；compiler-artifact 无法代替链接 map、资源扫描或第三方来源验证。
现有 check_package 的发行拒绝条件保持适用。QA.3 仍需完整目标平台和回滚记录。

## #185 其余平台与真实包

下方同源 Linux 实测补齐了一组构建材料，其他平台仍按“收集 Cargo 实际构建材料”
保留同目标、同 feature 的输入。Swift/JNI、Ghostty/Zig、系统 SDK 和资源须另收集，
Zed 沿用独立锁和 build.py 校验，本地补丁沿用 [vendor-policy.md](../architecture/vendor-policy.md)。
真实包与人工填写的外置 manifest 备齐后，复用现有只读门。

```sh
python3 -BS tests/release/check_package.py "$EXTRACTED_PACKAGE" "$MANIFEST" --source-root .
```

candidate 保留未决，不自动填写 reviewed 或清空 unresolved。Task/审批和 Runtime
回滚继续使用上文已有入口，历史结果不替代当前包。安装、签名和分发均未由材料工具证明。

## 12 月 30 日 · Linux 命令行构建材料实测

使用 [#169 的传输候选](https://github.com/colehank/khor/commit/2c04a1c110ab4bd4410bb883000ac53f12bf9eb6) 的等价源码树，另建空的 Cargo 输出和构建目录。目标为 x86_64-unknown-linux-gnu，工具链为 Rust 1.100.1。解析和构建使用相同的锁与特性。下列命令应在同一构建目录执行，保留原始输出到访问受限的证据目录。

```sh
cargo metadata --locked --offline --format-version 1 --filter-platform x86_64-unknown-linux-gnu \
  --features khor-cli/peer-relay,khor-cli/tasks > meta.json
cargo build --release --locked --offline --features khor-cli/peer-relay,khor-cli/tasks \
  -p khor-cli -p khor-node -p khor-session-host --bins --message-format=json > artifacts.jsonl
python3 -BS tests/release/resolved_materials.py meta.json artifacts.jsonl > inventory.json
```

采集器取自本次验收工具，运行时使用 Python 3.11。被测产品树不含该脚本，复测历史提交时从验收工具所在目录指定脚本路径。Linux 与 Windows 主机的 WSL2 分别用 Python 3.11 和 3.12 通过脚本单测。Python 3.8 缺少本脚本使用的 `Path.is_relative_to`。

实际记录包含 **299 个包、347 条构建产物、0 条测试产物**。比较两次构建的六个程序，逐文件 SHA-256 一致。278 个包有至少一份根目录材料，21 个包仍缺材料。其中 12 个是工作区包，另外 9 个来自外部依赖。所有包保持 `unreviewed`，根目录文件存在也需要复核适用范围。

| 证据 | SHA-256 |
| --- | --- |
| Cargo.lock | `e4cd5a160deeb2df0df9cff33dc31d78231776f860e45a968f64a26145c85a60` |
| meta.json | `e703678263099ebe343e837b015eedc21d2398c20043ebf4f3d820de1653ac83` |
| artifacts.jsonl | `32b979c727d73e746f88ee49952e2b76e5aaeca38f342b840ee99b64244efb6b` |
| inventory.json | `9fc46f5e4adfad8e192dcba324ffa04e8cb97ed62368c67b9d5381b542d72acb` |

构建材料的原始记录保存在 mat39b，程序比对记录在 rel39u。原始路径、工具缓存和构建次序会影响记录摘要。这一轮只验证 Linux 上六个命令行程序的实际编译输入。桌面、移动端、原生链接、授权审查和正式发行仍需分别核对。

## #185 同源 Linux 构建材料实测

本批记录位于受控证据集的 `tmat56/materials56`，源码归档和来源标记位于同批
`materials56`。产品源码为 `0eab400d66a0f9a476d6abc9a5025f5ba6c3fe62`，与已合入
rebuild 的 `4f58c33be` 均对应 tree `fb463372f868b71a4b9441e42e085a1c2685c9d9`。
源码机只读复核归档 SHA-256，并逐项核对归档内 1172 个条目的 Git blob，未见缺失、
新增或内容差异。没有解包执行源码、构建或运行程序。

`run.sh` 记录 Rust/Cargo 1.100.1 与 Python 3.12.13，构建退出状态为 0，最终
build-finished 为 success=true。目标显式为 `x86_64-unknown-linux-gnu`，release，
三包为 khor-cli、khor-node 和 khor-session-host。六个 bin 产物与 bins.sha 的
khor-cli、khor-task、khor-peer、khor-route、khor-node、khor-session-host 一一对应。
协调者已核对六程序 SHA，本次源码机核对清单名称和材料哈希，不再次读取远端程序。

命令参数以同批 run.sh 为准，以下仅将输出目录改写为可移植变量。

```sh
cargo metadata --locked --offline --format-version 1 \
  --filter-platform x86_64-unknown-linux-gnu --features khor-cli/peer-relay,khor-cli/tasks \
  > "$PRIVATE_EVIDENCE/meta.json"
nice -n 10 cargo build --locked --offline --release --target x86_64-unknown-linux-gnu \
  --features khor-cli/peer-relay,khor-cli/tasks -p khor-cli -p khor-node -p khor-session-host \
  --bins --message-format=json > "$PRIVATE_EVIDENCE/artifacts.jsonl" 2> "$PRIVATE_EVIDENCE/build.log"
python3 -BS tests/release/resolved_materials.py \
  "$PRIVATE_EVIDENCE/meta.json" "$PRIVATE_EVIDENCE/artifacts.jsonl" > "$PRIVATE_EVIDENCE/inventory.json"
```

| 材料 | 本次复核 SHA-256 |
| --- | --- |
| source.tar.gz | `f3e21bf9b83244f735b13cff93bc19ba1b53c460e8c8a3b6d21cd4b1e76879b1` |
| run.sh | `342a4f5cc407940ce693bc14cd6b12582fd42f8edb9f0c38b36d061cb82fb176` |
| bins.sha | `da9195cc5d780f509cad0db5f6a3d0fa9be859ff9637fc22d6b389da8da73083` |
| lock-summary.json | `d96a0d57f098a7234b9774944c6c62b8499ebaab65619c9137b114e448cfef1a` |
| meta.json | `31ec9d1a7f94150788e00f3b09c84b6b6a01ef95b35a6d884987d96d694a9b43` |
| artifacts.jsonl | `b9414c2de93a12c0b52dbf23b97525e53d1996a7f2e6b583a8277ae37a0d951c` |
| inventory.json | `16edaad0ede784b39a03f7e11db232d3fe5c032b05c29e783a4fd75ec8f0f3f2` |

四份材料与 evidence.sha 一致，inventory 记录的两个输入摘要也匹配，lock-summary
与本页 #185 三锁纯解析结果一致。已保存的许可材料文本与其哈希一致，本页不复制
元数据、许可证原文或构建机绝对路径。同批 tests.log 记录现有 12 项纯控通过。

结果仍为 **299 个包、347 条编译产物、0 条测试产物，21 个包缺根层材料**，全部包
保持 **unreviewed**。历史 mat39b 使用 #169 等价树，记录的构建命令没有显式
--target，本批绑定 #185 并显式指定目标。两批材料摘要不同，计数相同不表示依赖和
材料集合相同，也没有新增两次独立构建逐字节复现的结论。

本批只补齐该目标和 feature 下六个 Linux 程序的构建来源材料，不是装包 SBOM。
原生链接、资源与适用告知、其他平台、实际发行包、审批及回滚仍须独立证据，所有
既有未决保持，不据本轮材料解析宣称审阅、分发或 QA.3 完成。

## 缺材料处理队列 gaps57

已有 resolved_materials 收集实际材料，check_package 核对包声明。本轮只补充离线
处理队列，不重复采集器或发布门，也不执行 Cargo。工具为
[material_gaps.py](../../tests/release/material_gaps.py)，本批脱敏结果见
[material-gaps57.json](evidence/material-gaps57.json)。

输入为同批 inventory.json 与 meta.json。工具先验证 inventory 中保存的 metadata
SHA-256，再用捕获的包身份、workspace_members、相对 manifest 与源码声明核对。
metadata 的构建机路径只作字符串比较，不打开、不解析为本机路径，也不输出账号、
绝对路径、源 URL、Cargo package ID 或许可正文。来源指纹与源码文件哈希保留。
此匹配不认证构建本身，实际构建来源仍按原材料记录核对。

本批基于 #185 同源树 `4f58c33be`，299 个已观察包中，12 个由 workspace 成员身份
和实际相对 manifest 佐证，284 个由 metadata 来源指纹与根锁共同佐证为 registry，
另有 3 个由实际路径与注册补丁记录佐证为三方 vendored。iroh、noq、noq-proto 虽然
source 缺省，仍不被归为 workspace 自身。它们有根层材料，仍保持 unreviewed。

实际 21 个缺口分成两组，均指采集器未找到包根层材料，不判断法律上需要什么告知。

| 处理队列 | 数量 | 下一步材料工作 |
| --- | ---: | --- |
| workspace 成员 | 12 | 集中核对项目来源与拟采用的材料，再逐成员记录适用性，不批量自动赋予许可 |
| 锁定的 registry 包 | 9 | 按精确包版本和来源指纹查看原归档的根层、子目录及内嵌资源告知，不按 SPDX 声明补造文件 |

JSON 保留每项包名、版本、inventory 行号、身份佐证和固定行动类别，可按队列处理，
不用重复定位 21 次来源。声明是否存在与实际材料是否采集分开。NOTICE 适用性审阅
和原生链接、资源、本地修改证据没有由本工具补齐。其他版本遇到多义身份、未注册
path 或无法匹配来源时保持 unresolved，不按名字或 source=null 猜测归属。

```sh
python3 -BS tests/release/material_gaps.py \
  --inventory "$CAPTURED_INVENTORY" --metadata "$CAPTURED_METADATA" --source-root . \
  > "$PRIVATE_EVIDENCE/material-gaps.json"
python3 -BS -m unittest discover -s tests/release -p 'test_*.py'
```

本次 19 项纯控通过，包含 7 项新归类负控。覆盖错批 metadata、同名不同来源、
名字伪装、三方 path、未注册 path、外部路径与源码软链接不跟随、已审状态输入拒绝
和许可正文/账号脱敏。实际报告的 21 项、三方 path 归属和输出字段另作纯文本核验。
所有包和队列保持 unreviewed，不写回原始材料，不减少 unresolved，不生成审批、
SBOM 或分发结论。原 check_package 的 distribution 拒绝条件完全不变。

## #185 独立回滚实测

指定 #168 与 #185 的双向八场景、#185 同版审批三项均已在 Turing 独立通过。
角色哈希、证据摘要、原 Host 保留边界与复验命令见 [rollback185.md](rollback185.md)。
本批仅针对 `4f58c33be`，不将其他工作树或后续变更算入。既有正文与未决保持原样。

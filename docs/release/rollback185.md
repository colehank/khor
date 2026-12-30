# QA.3 独立 #168 与 #185 回滚记录

本批由协调者在 Turing 执行，源码机只读复核证据，没有构建、运行程序或发布。
产品范围为 #168 `b6f80ef37648df75b1088a398f2eb6d0bdf076d2` 与 #185 合入点
`4f58c33be`。后者 tree 为 `fb463372f868b71a4b9441e42e085a1c2685c9d9`，与
#185 `0eab400d6` 的同源材料一致。本文不覆盖其他工作树或后续变更，新产物须重验。

## 独立结果

受控证据批次名为 rollback57。先核对 SHA256SUMS，24 个文件全部匹配，然后核对
结果、实际程序清单、来源标记和夹具源码摘要。没有抄入原始路径、个人信息、标识符、
状态目录、元数据或运行日志。

| 范围 | 实际场景 | 结果 |
| --- | --- | --- |
| #168 起始，切到 #185 再返回 | Task、pending、approved、revoked | 4/4 |
| #185 起始，切到 #168 再返回 | Task、pending、approved、revoked | 4/4 |
| #185 同版重启对照 | pending、approved、revoked | 3/3 |

mixed-results 的八项逐项为 passed=true，mixed-passed 明确 both_directions=true。
same-results 的三项逐项通过，same-passed 明确 same_build_control=true。
两组进程均以状态 0 退出，不用缺失的日志或仅有汇总标志代替逐项结果。

Task 场景每方向包含 write、revoked、read 三种许可状态，各自切换到另一版再回原版。
Node 与 Task 网关正常终止后重启，同一 Task、绑定、原 Host/Shell PID、代次和
原号输入回执保持，实际效果恰为一次。旧输入同号不同内容、已撤权和只读越权均拒绝。

审批场景在同一隔离协调库中轮换 Task 服务。原清单、请求和决定仍可观察，服务重启
使旧 route epoch 下的批准不再可用于新副作用。恢复采用明确新建的合成只读 GET，
不自动重放原 Task，也不把旧批准重新变成可执行权限。三个同版对照保留相同契约。
本批没有真实发布动作。

## 实际角色哈希

以下是 mixed-binary-hashes 中两套实际文件，五角色逐项不同。#185 一列与同源
Linux 构建材料中的五角色 SHA 一致，也与 same-binary-hashes 唯一一套程序一致。
程序来源标记与文件哈希分别核对，不声称本轮在源码机重建了这些字节。

| 程序 | #168 SHA-256 | #185 SHA-256 |
| --- | --- | --- |
| khor-task | `1458f192547e64e75a0cef89bbd5991fb73f67186601bf44e5098c15f9e2eb9a` | `2d2b91aa39a4bfd981de5676de5335320ce7f4c259776f776bee8ff94debe258` |
| khor-peer | `3163bcda1ffde77074068cb1577bd06cf18a476810e610b8cbf7f13a35d6b623` | `82bc7588c278590078ab0335da7a74aeada4aa8c37b553e475c5db0d2a7e2ffa` |
| khor-route | `a19a38b8bcd260e14720237068dd11a16a17c2d3358da165cae095840ab4630a` | `c7aff3946bd403966710e34fe6eeb81d4f29f187c15b1c47955ac1e2f7483949` |
| khor-node | `905708d4bd2fb009f8bb791ddb64932f8d8a88fa8304434d95e3c590c616488d` | `e36529091c176de3c70ce472dd4ab99e8afd670cd50c67935200732391451014` |
| khor-session-host | `c2dc7fbf02616990912cc0e3b2a983973964fe0824d44eed7863af28f20fcc3c` | `731601016aa143157653bce8b55ffa1a0def45d68ed2c2946337a53b1ca69402` |

两套 Host 文件哈希不同不等于在活会话中替换了 Host。每个 Task 案例保留最初的
运行 Host 与 Shell，切换的是 Node 和 Task 网关。反向案例另用另一版 Host 创建
自己的原会话。因此本批不是整个运行进程组替换，也不验证安装器、GUI/手机安装
回退、活 Host 热替换或最终发行包。正式发行和法律审批均不在本次结果中。

## 可复核证据摘要

原始证据保持受控，表中仅保留文件名和 SHA-256，不公布含路径的 JSON 内容。
校验和用于比对持有的同批文件，不把清单摘要当作独立批准。

| 记录 | SHA-256 |
| --- | --- |
| SHA256SUMS | `689a9cfa7a1344b74142a28bbd1727d273b3d68eb199b840787dd86e2ea3ddc9` |
| mixed-results.json | `e6e0fec960a93a70469d793ab6da1c2b656ebe4711911d598234652000702e25` |
| same-results.json | `a16c31638f89723bb88f1119c14a2f8e9ecd79360afcd3c3575a0c9df9bb22d5` |
| mixed-binary-hashes.json | `fd642bf54d6e7c99a9cbd5da6c4d1c50d52938bd5b460bc88e03d31243438f19` |
| same-binary-hashes.json | `9d21bf5de88a0b1dfef40af3c21377fe442378dd560f1cc91f057f380e8cafa0` |
| sources.sha | `434c34b81e262a1adb04251983d22d3da731529d94fbd131913e806caa570f72` |

sources.sha 对应下列三个夹具脚本，均与本次源码逐字节摘要一致。它绑定夹具，不能
替代产品构建来源。源码路径是仓库内的公开相对位置。

| 夹具源码 | SHA-256 |
| --- | --- |
| tests/tasks/rollback.py | `8b01d4cbc0a6f76e700b8a89345adf5d94b262f4861db628e6542b4b937389ba` |
| tests/tasks/approval.py | `fb03a791115ff029bb0fe7376357d387c3608158d56907a330519fce96ca808e` |
| tests/tasks/vertical.py | `ba92db360766c8dedb0dd3b2de3a3992988b273630ef2b7886e70a695fbdaae3` |

## 在获准主机重新验收

准备与角色表匹配的两套五程序目录，先核文件哈希。每次使用新的私有状态根，
现有 driver 拒绝相同 Task 构建冒充跨版，也拒绝覆盖已有状态。

```sh
python3 -BS tests/tasks/rollback.py --first "$BASE_BINS" --second "$CURRENT_BINS" \
  --root "$NEW_EVIDENCE/rollback-mixed" --scenario all
python3 -BS tests/tasks/rollback.py --first "$CURRENT_BINS" --second "$CURRENT_BINS" \
  --root "$NEW_EVIDENCE/rollback-same" --scenario approval --control-same-build
```

保留逐项结果、程序哈希、夹具摘要和退出状态。此处命令没有在源码机执行。
本批补齐 #185 对指定 #168 程序的普通 CLI/持久记录回读与重启证据，不关闭资源
长稳、其他平台、完整包材料或发行审批的既有未决项。

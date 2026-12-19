# DeepSeek Harness 如何使用 Cordis

**给 Khor 的建议**　在 Rust 中借鉴服务作用域、依赖驱动的启停和资源清理顺序。只有需要兼容现有 JavaScript 插件时，再评估引入独立的 JS 宿主。跨设备授权、数据同步和 UI 渲染应分别设计。

[Khor 插件架构建议](plugins.md) · [Zed 扩展核查](zed-extensions.md)

## 源码基线

本次只读核对公开源码、文档及测试用例，未构建或运行上游。

- [deepseek-ai/deepseek-harness 9e7a0955](https://github.com/deepseek-ai/deepseek-harness/blob/9e7a0955611d0ce6ad198b8b750cbb90ee1d120b/README.md#L5-L15) 仍处于开发预览。仓库根包为 [0.3.0-rc.4，要求 Node.js `^24.22.3 || >=26.13.1`](https://github.com/deepseek-ai/deepseek-harness/blob/9e7a0955611d0ce6ad198b8b750cbb90ee1d120b/package.json#L1-L10)。随仓框架是 [`@deepseek-ai/cordis` 4.2.1](https://github.com/deepseek-ai/deepseek-harness/blob/9e7a0955611d0ce6ad198b8b750cbb90ee1d120b/vendor/cordis/package.json#L1-L45)，以 TypeScript 开发，交付 ESM 和类型声明。上述 Node 版本范围属于 Harness 根包。
- [DeepSeek 记录的复制来源](https://github.com/deepseek-ai/deepseek-harness/blob/9e7a0955611d0ce6ad198b8b750cbb90ee1d120b/vendor/README.md#L3-L20)是独立项目 [cordiverse/cordis 的 `cordis` 4.0.0-rc.12](https://github.com/cordiverse/cordis/blob/01b396240ce47cf2779c40af9bc445bb748fe112/packages/core/package.json#L1-L34)，提交 `01b39624`。DeepSeek 另行合入[事件修复和卸载补丁](https://github.com/deepseek-ai/deepseek-harness/blob/9e7a0955611d0ce6ad198b8b750cbb90ee1d120b/vendor/README.md#L53-L62)。下文以随仓实现为准。
- [Harness](https://github.com/deepseek-ai/deepseek-harness/blob/9e7a0955611d0ce6ad198b8b750cbb90ee1d120b/LICENSE) 和[随仓 Cordis](https://github.com/deepseek-ai/deepseek-harness/blob/9e7a0955611d0ce6ad198b8b750cbb90ee1d120b/vendor/cordis/LICENSE) 均为 MIT，版权标注分别属于 DeepSeek 和 Shigma。复制或分发实质部分时须保留相应版权与许可声明。

## 一次插件挂载如何工作

1. **组合与实例**　Harness 以 profile 叠加 bundle 和用户补丁，得到插件树。函数、构造器或带 `apply` 的对象均可挂载。同一入口共享注册记录，每次 `ctx.plugin()` 分配独立的 `Fiber`，跟踪该实例的配置、依赖和清理工作。[启动配置](https://github.com/deepseek-ai/deepseek-harness/blob/9e7a0955611d0ce6ad198b8b750cbb90ee1d120b/docs/architecture.md#L13-L25) · [插件声明](https://github.com/deepseek-ai/deepseek-harness/blob/9e7a0955611d0ce6ad198b8b750cbb90ee1d120b/vendor/cordis/src/registry.ts#L91-L145) · [挂载实现](https://github.com/deepseek-ai/deepseek-harness/blob/9e7a0955611d0ce6ad198b8b750cbb90ee1d120b/vendor/cordis/src/registry.ts#L316-L335)
2. **服务与作用域**　`inject` 数组列出必需的服务名，对象形式还可附加拦截配置。`ctx.inject(deps, callback)` 能把依赖限定在一小段功能上。`ctx.provide` 注册服务，同一作用域重复提供会抛错。`ctx.isolate(name)` 为该服务创建独立绑定，缺失时不回退到外层注入值。[依赖声明](https://github.com/deepseek-ai/deepseek-harness/blob/9e7a0955611d0ce6ad198b8b750cbb90ee1d120b/vendor/cordis/src/registry.ts#L62-L88) · [局部挂载](https://github.com/deepseek-ai/deepseek-harness/blob/9e7a0955611d0ce6ad198b8b750cbb90ee1d120b/vendor/cordis/src/registry.ts#L164-L176) · [服务注册与通知](https://github.com/deepseek-ai/deepseek-harness/blob/9e7a0955611d0ce6ad198b8b750cbb90ee1d120b/vendor/cordis/src/reflect.ts#L314-L386) · [作用域](https://github.com/deepseek-ai/deepseek-harness/blob/9e7a0955611d0ce6ad198b8b750cbb90ee1d120b/vendor/cordis/src/context.ts#L111-L130)
3. **等待与失败**　依赖缺失时实例可停在 `PENDING`，所以 `await ctx.plugin(...)` 完成后仍要检查状态。依赖就绪才启动，绑定撤回或更换会触发卸载和重新判断。当前启动失败会清理已登记资源并进入 `FAILED`，修正后需显式 `update()` 才能让该实例重试。[依赖检查](https://github.com/deepseek-ai/deepseek-harness/blob/9e7a0955611d0ce6ad198b8b750cbb90ee1d120b/vendor/cordis/src/fiber.ts#L602-L668) · [加载与等待](https://github.com/deepseek-ai/deepseek-harness/blob/9e7a0955611d0ce6ad198b8b750cbb90ee1d120b/vendor/cordis/src/fiber.ts#L703-L782) · [更新](https://github.com/deepseek-ai/deepseek-harness/blob/9e7a0955611d0ce6ad198b8b750cbb90ee1d120b/vendor/cordis/src/fiber.ts#L798-L841)
4. **释放顺序**　`ctx.on` 将注销动作交给实例。`ctx.effect` 内收集的清理函数逆序执行，重复调用同一释放函数无效。卸载先等依赖者退出，再并发清理本实例的各项 effect，清理异常会记日志。有先后依赖的步骤应放入同一项清理流程。[监听注册](https://github.com/deepseek-ai/deepseek-harness/blob/9e7a0955611d0ce6ad198b8b750cbb90ee1d120b/vendor/cordis/src/events.ts#L318-L364) · [单项清理](https://github.com/deepseek-ai/deepseek-harness/blob/9e7a0955611d0ce6ad198b8b750cbb90ee1d120b/vendor/cordis/src/fiber.ts#L430-L470) · [卸载](https://github.com/deepseek-ai/deepseek-harness/blob/9e7a0955611d0ce6ad198b8b750cbb90ee1d120b/vendor/cordis/src/fiber.ts#L734-L768) · [顺序测试](https://github.com/deepseek-ai/deepseek-harness/blob/9e7a0955611d0ce6ad198b8b750cbb90ee1d120b/scripts/cordis-core-lifecycle.spec.ts#L74-L100)

## 事件和热更新的边界

| 调用 | 调度及异常行为 |
| --- | --- |
| [`emit` 与 `parallel`](https://github.com/deepseek-ai/deepseek-harness/blob/9e7a0955611d0ce6ad198b8b750cbb90ee1d120b/vendor/cordis/src/events.ts#L218-L257) | 前者不等 Promise，同步异常汇总抛出，异步拒绝记录日志。后者并发等待所有监听器结束并汇总异常。 |
| [`bail` 与 `serial`](https://github.com/deepseek-ai/deepseek-harness/blob/9e7a0955611d0ce6ad198b8b750cbb90ee1d120b/vendor/cordis/src/events.ts#L259-L287) | 前者同步，后者逐个等待。两者遇到[除 `null`、`undefined`、`false` 之外的返回值](https://github.com/deepseek-ai/deepseek-harness/blob/9e7a0955611d0ce6ad198b8b750cbb90ee1d120b/vendor/cordis/src/events.ts#L6-L14)即停止。 |
| [`waterfall`](https://github.com/deepseek-ai/deepseek-harness/blob/9e7a0955611d0ce6ad198b8b750cbb90ee1d120b/vendor/cordis/src/events.ts#L289-L316) | 监听器用 `next()` 继续执行，也可直接返回以截断后续逻辑。重复调用会抛错。 |

配置监听和代码替换由 Harness 的 [`dsh-hmr`](https://github.com/deepseek-ai/deepseek-harness/blob/9e7a0955611d0ce6ad198b8b750cbb90ee1d120b/packages/boot/hmr/README.md#L25-L43) 插件负责。关闭时，新配置等重启后生效。普通源模块替换失败可恢复旧实现，profile 重组若已清退旧模块，后续导入失败会让旧插件保持停用。两条路径的[恢复保证不同](https://github.com/deepseek-ai/deepseek-harness/blob/9e7a0955611d0ce6ad198b8b750cbb90ee1d120b/packages/boot/hmr/README.md#L65-L77)。

## 跨进程通信与信任

Host 和 Client 使用[各自的运行时上下文](https://github.com/deepseek-ai/deepseek-harness/blob/9e7a0955611d0ce6ad198b8b750cbb90ee1d120b/docs/cookbook/adding-a-package.md#L36-L50)。以插件清单为例，Host [注入 `loader`，用 `@Remote('list')` 暴露快照](https://github.com/deepseek-ai/deepseek-harness/blob/9e7a0955611d0ce6ad198b8b750cbb90ee1d120b/packages/host/plugin-inventory/src/index.ts#L51-L74)。浏览器通过 [HTTP POST 调用单次 RPC，经 WebSocket 传输多路流，均需认证](https://github.com/deepseek-ai/deepseek-harness/blob/9e7a0955611d0ce6ad198b8b750cbb90ee1d120b/packages/client/connection/README.md#L28-L43)。建立事件流时，Host 先挂增量监听再发 `ready`，连接失效后[取消旧流并忽略迟到的就绪信号](https://github.com/deepseek-ai/deepseek-harness/blob/9e7a0955611d0ce6ad198b8b750cbb90ee1d120b/packages/client/connection/README.md#L58-L64)。

**信任边界**　`ctx.get` 可[绕过注入声明读取服务](https://github.com/deepseek-ai/deepseek-harness/blob/9e7a0955611d0ce6ad198b8b750cbb90ee1d120b/vendor/cordis/src/reflect.ts#L272-L290)。安装的 Host 插件[在宿主进程中执行，处于工作区沙箱之外](https://github.com/deepseek-ai/deepseek-harness/blob/9e7a0955611d0ce6ad198b8b750cbb90ee1d120b/packages/boot/plugin-manager/README.md#L29-L31)。DeepSeek [明确提示尚未通过安全审计](https://github.com/deepseek-ai/deepseek-harness/blob/9e7a0955611d0ce6ad198b8b750cbb90ee1d120b/SAFETY.md#L5-L15)。因此建议 Khor 只在进程内加载可信模块，按设备和会话校验远程请求。验证原型时优先覆盖服务撤回、清理未完成时重连、旧连接迟到消息和替换失败四种情况。

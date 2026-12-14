# rc.44 安装版真实交互验收

本模块不启动应用、不注入假页面、不改写 fetch、不种 Khor 内部存储。CI/原生入口先在隔离配置启动已经安装的候选并连接 WebView2/WKWebView，再把其 Playwright page 传入。禁止对日常应用实例调用。

    import {checkInstalledControl,checkInstalledTurnRail} from './installed-gui/performance.mjs';
    const build={sha:candidateSha,version:installedVersion,installer:artifactSha256,
      platform:'windows',width:1200,refreshHz:60};
    await checkInstalledControl(page,{out:evidence,build,name:'wide-main',
      selector:'[data-landing-strip]'});
    // 窄屏使用实际原生窗口调整入口后再执行，不把viewport仿真当安装版。
    await checkInstalledControl(page,{out:evidence,build:{...build,width:390},name:'narrow-main',
      selector:'[data-float-nav]'});
    await checkInstalledControl(page,{out:evidence,build,name:'import-arrange',
      prepare:openImportViaUi,selector:'[data-import-header] [data-segmented]'});

每条路径默认30次常规真实点击、8次连续点按及拖离取消，先空载10秒取得T。额外 guard(page,{control,buttons,selected}) 回调在当前真实设置编辑器制造未保存项，点另页、拒绝、确认、返回，必须断言拒绝后选中未变和最后路由正确。不提供guard时结果明确guard=false，不能计为拦截通过。其他分段入口（工作区文件/历史、新建类型、终端键盘等）同函数逐项调用，prepare只允许操作真实UI。

输出每路径匿名trace与metrics。门：动画帧P95≤1.5T、无>3T空档、反馈回调P95≤2T。RAF/SDK inline位置仅是回调/写入证据，另录探针关闭的视频判断真正合成、玻璃外观与可见回弹，不能由这些数值单独放行。

    await checkInstalledTurnRail(page,{
      out:evidence,build,name:'dsh-legacy-readonly',
      open:openIsolatedLegacyDshRowViaUi,
      switchAwayAndBack:roundtripRealSessionTabs,
      append:appendSyntheticDshFrameAndVerifyExactlyOnceWithoutMidpointJump,
      replace:replaceSameLengthSyntheticRecordAndVerifyRealReset,
      truncate:truncateSyntheticHistoryAndVerifyReset,
    });

S4每个case在末尾/中段各静置2分钟。中段通过正式全历史滚动条跳转35–65%再真实滚轮阅读，数据需至少超过两倍缓存预算。每5秒采集匿名环与正文锚点/回合条状态；未变时要求零reset、同一rail根、无刻度重建/高亮漂移、锚点≤1px。之后真实悬停、收藏、跳转和切标签。append/replace/truncate回调只可触碰调用者预建的隔离原生/ACP来源，并返回 passed:true 及数值证据；缺任何回调直接拒绝执行，不把未测伪装通过。

Windows安装矩阵：DSH、Codex、Claude Code、独立ACP × 旧只读导入、临时预览、可写三种表面。不能保存只读的新接口应用rc.43隔离升级数据做旧记录场景。各case记录源数据来源、传输（Tauri直调/HTTP桥/跨设备）、候选SHA与安装包散列、原生窗口尺寸/刷新率。iPhone真机待TestFlight，不以该模块的桌面结果替代。

前置：生产 window.__khorPerformance（f08cd5417+9cf073327），保存的匿名数值trace也可用 node scripts/report-read-performance.mjs TRACE.json 复查。4096环由runner每≤10次点击或5秒分批收取，产品内存预算保持不变。

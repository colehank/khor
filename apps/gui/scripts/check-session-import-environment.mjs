// Production App -> loopback GUI core -> real Khor store -> synthetic vendors.
// No fetch interception. Each computer has its own home, PATH and Rust process.
import assert from 'node:assert/strict';
import {execFileSync,spawn} from 'node:child_process';
import {once} from 'node:events';
import {createInterface} from 'node:readline';
import {randomUUID} from 'node:crypto';
import {copyFileSync, existsSync, mkdtempSync, readFileSync, realpathSync, rmSync, writeFileSync} from 'node:fs';
import {tmpdir} from 'node:os';
import {join,resolve} from 'node:path';
import {createServer} from 'node:net';
import {chromium,webkit} from 'playwright-core';
import {preview} from 'vite';
import {fakeHome,fakeUsage,keychainAsked} from './fake-home.mjs';
import {installSources} from './fixtures/import-environment.mjs';

const gui = resolve(import.meta.dirname,'..');
const target = resolve(process.env.CARGO_TARGET_DIR || join(gui,'../../target'),'debug');
const scratch = realpathSync(mkdtempSync(join(process.env.KHOR_TEST_TMP??tmpdir(),'khor-import-check-')));
const windows = process.platform==='win32';
const binary = name => windows ? name+'.exe' : name;
const channel = process.env.PLAYWRIGHT_CHROMIUM_CHANNEL || undefined;

async function freePort() {
  const socket = createServer();
  socket.listen(0,'127.0.0.1');
  await once(socket,'listening');
  const {port} = socket.address();
  await new Promise(resolve => socket.close(resolve));
  return port;
}

async function startBridge(root, env) {
  const port = await freePort();
  const child = spawn(join(root,binary('bridge')),[],{cwd:root,env:{...env,BRIDGE_PORT:String(port)},
    stdio:['ignore','pipe','inherit']});
  const stopped = once(child,'exit');
  const stop = async () => {
    if (child.exitCode===null && !child.signalCode) child.kill();
    await stopped;
  };
  async function api(command,params={}) {
    const reply = await fetch('http://127.0.0.1:'+port+'/'+command,{
      method:'POST',headers:{'content-type':'application/json'},body:JSON.stringify(params),
      signal:AbortSignal.timeout(10000)});
    const value = await reply.json();
    assert(reply.ok, command+' '+JSON.stringify(value));
    return value;
  }
  try {
    // Do not poll a port that might belong to a different process.
    const ready = await Promise.race([once(child.stdout,'data',{signal:AbortSignal.timeout(30000)}),stopped]);
    assert.match(String(ready[0]),new RegExp('bridge listening on 127\\.0\\.0\\.1:'+port+'\\b'));
    child.stdout.resume();
    const device = (await api('devices')).find(d=>d.me);
    assert(device?.id);
    return {port,stop,home:device.id,api,
      catalog:async () => (await api('session_import',{home:device.id,action:{kind:'read'}})).value,
      // Every fresh Khor network has its own broadcast board. Other rows
      // (of any kind) must only appear after confirmation.
      sessions:async () => (await api('sessions',{by:'recent'})).filter(row=>row.id!=='wide/all')};
  } catch (error) {
    await stop();
    throw error;
  }
}

// Use the web face's normal same-origin /api/ path. Forward every call,
// including lock_state, unchanged to the current isolated Rust process.
const commandPath = url => new URL(url).pathname.replace(/^\/api\//,'/');
// Exercise the shipped ACP process separately so a later writer is tested
// at prompt time as well as at the catalog and admission boundaries.
async function checkClaudePrompt(root,env,source,writer,registry) {
  // Keep a launcher process between the adapter and Claude, as npm shims do.
  // The direct executable is covered by the GUI's subsequent import.
  const launcher=join(root,'launcher');
  writeFileSync(launcher,'#!/bin/sh\n"$KHOR_PATH/claude" "$@"\nexit $?\n',{mode:0o700});
  const child=spawn(join(root,binary('khor')),['_cagent'],{
    cwd:root,env:{...env,KHOR_CLAUDE:launcher,KHOR_VERIFY_IMPORT:'1',KHOR_IMPORT_ORIGINAL_CWD:source.original},
    stdio:['pipe','pipe','inherit'],
  });
  const lines=createInterface({input:child.stdout})[Symbol.asyncIterator]();
  const stopped=once(child,'exit');
  let serial=0;
  async function request(method,params) {
    const id=++serial;
    child.stdin.write(JSON.stringify({jsonrpc:'2.0',id,method,params})+'\n');
    const timeout=setTimeout(()=>child.kill(),15000);
    try {
      for(;;){
        const line=await lines.next();assert(!line.done,'adapter closed before '+method);
        const reply=JSON.parse(line.value);
        if(reply.id===id)return reply;
      }
    } finally {clearTimeout(timeout);}
  }
  try {
    const air={version:1,capabilities:['sessionWriterGuard']};
    const init=await request('initialize',{protocolVersion:1,clientCapabilities:{_meta:{jetbrains:{air}}}});
    assert(init.result._meta.jetbrains.air.capabilities.includes('sessionWriterGuard'));
    const load={sessionId:source.id,cwd:source.cwd,mcpServers:[]};
    writer();
    assert.equal((await request('session/load',load)).error.data.reason,'thread_active_writer');
    rmSync(registry);
    const opened=await request('session/load',load);assert(opened.result,JSON.stringify(opened.error));
    writer();
    const prompt=await request('session/prompt',{sessionId:source.id,prompt:[{type:'text',text:'must not be sent'}]});
    assert.equal(prompt.error.code,-32600);assert.equal(prompt.error.data.reason,'thread_active_writer');
  } finally {
    rmSync(registry,{force:true});child.stdin.end();
    const timeout=setTimeout(()=>child.kill(),5000);
    try{await stopped;}finally{clearTimeout(timeout);}
  }
}

async function checkProfile(browser, usage, profile) {
  const root = mkdtempSync(join(scratch,profile+'-'));
  const home = join(root,'home'), bin = join(home,'bin');
  // Intentionally do not inherit account credentials, an npm installation,
  // global shell profiles, user config overrides or runtime endpoints.
  const system = windows ? {
    SystemRoot:process.env.SystemRoot, WINDIR:process.env.WINDIR, ComSpec:process.env.ComSpec,
    PATHEXT:'.COM;.EXE;.BAT;.CMD', PATH:bin+';'+join(process.env.SystemRoot,'System32'),
    APPDATA:join(home,'AppData','Roaming'),LOCALAPPDATA:join(home,'AppData','Local'),
    TEMP:root,TMP:root,
  } : {PATH:bin+':/usr/bin:/bin',SHELL:'/bin/sh'};
  const env = {...system,...fakeHome(home,usage.url),USERPROFILE:home,KHOR_HOME:join(root,'store'),
    KHOR_VENDOR_HOME:home,KHOR_NAME:'isolated-'+profile,KHOR_PATH:bin,
    TMPDIR:root,LANG:'en_US.UTF-8',KHOR_INSTALL_SOURCE:join(root,binary('khor'))};
  writeFileSync(join(home,'.zprofile'),'');
  for (const name of ['.claude','.codex']) rmSync(join(home,name),{recursive:true,force:true});
  for (const name of ['khor','bridge']) copyFileSync(join(target,binary(name)),join(root,binary(name)));
  const {files,rows,customCommand,writableProgram} = installSources(home,profile);
  if(writableProgram)Object.assign(env,{KHOR_CODEX:writableProgram,CODEX_HOME:join(home,'.codex'),
    KHOR_INSTALL_SOURCE:join(root,binary('khor'))});
  const custom = profile==='custom'||profile==='faults';
  if (custom) {
    // Exercise registration via the CLI. This may itself ask for a catalog.
    execFileSync(join(root,binary('khor')),['agents','add','custom-work','--',customCommand,'--acp'],
      {cwd:root,env,timeout:30000});
  }
  if(profile==='adapters') {
    execFileSync(join(root,binary('khor')),['agents','add','codex-acp','--','npx','-y','@agentclientprotocol/codex-acp@2.2.2'],{cwd:root,env,timeout:30000});
  }
  const errors = [], actions = [], diagnostics = [];
  let bridge = await startBridge(root,env);
  let page, server;
  const close = async () => {
    await page?.close();
    await server?.close();
    await bridge.stop();
  };
  const open = async () => {
    const proxy = {'/api/':{target:'http://127.0.0.1:'+bridge.port, rewrite:path=>path.slice(4)}};
    server = await preview({root:gui,preview:{host:'127.0.0.1',port:await freePort(),strictPort:true,proxy}});
    const viewport=profile==='claude'?{width:390,height:844}:{width:1260,height:940};
    page = await browser.newPage({locale:'en-US',viewport,reducedMotion:'reduce'});
    const p = page;
    p.setDefaultTimeout(20000);
    const start = Date.now();
    const event = (name, ...details) => diagnostics.push([Date.now()-start,name,p.url(),...details]);
    p.on('pageerror',error=>errors.push([Date.now()-start,p.url(),error.name,error.message,error.stack?.slice(0,500)]));
    p.on('framenavigated',frame=>{if(frame===p.mainFrame())event('commit');});
    p.on('load',()=>event('load'));
    p.on('console',msg=>{if(msg.type()==='error' || msg.text().startsWith('import-lifecycle ')) event(msg.type(),msg.text().slice(0,300));});
    p.on('requestfailed',req=>diagnostics.push([commandPath(req.url()),req.failure()?.errorText]));
    p.on('response',async res=>{
      const path = commandPath(res.url());
      if (path==='/lock_state') diagnostics.push([res.status(),path]);
      if (!res.ok() || path.startsWith('/history_') || path==='/session_content') {
        const body = await res.text().catch(()=>'');
        diagnostics.push([res.status(),path,body.slice(0,360)]);
      }
    });
    p.on('request',req=>{
      if(req.method()==='POST' && commandPath(req.url())==='/session_import')
        actions.push(req.postDataJSON().action);
    });
    await p.addInitScript(()=>{
      for(const type of ['pagehide','unhandledrejection','error']) {
        window.addEventListener(type,e=>console.debug('import-lifecycle '+type,
          e.reason?.name??'',e.reason?.message??e.message??''));
      }
      localStorage.setItem('khor.place',JSON.stringify({landing:'sessions',screen:'list'}));
      localStorage.setItem('khor.lang','zh');
    });
    const ready = p.waitForResponse(res=>commandPath(res.url())==='/lock_state');
    const [,lock] = await Promise.all([p.goto(server.resolvedUrls.local[0]),ready]);
    assert(lock.ok(),'The app could not read the isolated profile lock state');
  };
  const row = id => page.locator('[data-import-row*="'+id+'"]:visible');
  const review = () => page.locator('[data-import-preview-panel]:visible,[data-import-preview-sheet]:visible');
  const confirm = () => review().locator('[data-import-confirm]');
  const problem = () => review().locator('span[role=status]:not(.sr-only)').filter({hasText:/\S/});
  const writes = () => actions.filter(a=>a.kind.startsWith('apply')||a.kind==='observe'||a.kind==='switch_mode');
  const methods = join(home,'methods.jsonl');
  const enterImport = async () => {
    if(!await page.locator('[data-session-creation-tab]:visible').count())
      await page.locator('[data-pane-new]:visible').first().click();
    const header=page.locator('[data-session-creation-header]:visible');
    const mode=header.getByRole('radio',{name:'Import',exact:true});
    await mode.waitFor();
    if(await mode.getAttribute('aria-checked')==='true')
      await header.getByRole('radio',{name:'New',exact:true}).click();
    const fresh=page.waitForResponse(res=>commandPath(res.url())==='/session_import'&&
      res.request().method()==='POST'&&res.request().postDataJSON().action.kind==='read');
    await mode.click();
    assert((await fresh).ok());
    const atlas=page.locator('[data-import-page]');
    await atlas.locator('[role=radio]').first().waitFor();
    await atlas.getByRole('radio',{name:'Time',exact:true}).click();
    await page.locator('[data-import-page][data-import-view="time"][aria-busy="false"]').waitFor();
  };
  const select = async id => {
    await row(id).locator('.session-import-entry-main').click();
    await review().waitFor();
  };
  const show = async source => {
    await select(source.id);
    await review().locator('[data-chat-column]').getByText(source.text,{exact:true}).first().waitFor();
    assert.equal(await review().locator('[data-chat-input], [data-composer-column] :is(textarea,input,[contenteditable=true])').count(),0);
    assert.equal(await review().locator('[data-notice-raw]').count(),0,'readonly history displayed raw startup noise');
    assert.equal(await review().getByRole('button',{name:/Fixture login|登录|原始消息|导出/}).count(),0);
    assert.equal(await review().locator('[data-import-review]').count(),0,'no second dialog in the preview');
  };
  const apply = async () => review().locator('[data-import-mode="GUI"]:enabled').click();
  const relocate = async cwd => {
    await review().locator('[data-import-relocate]:enabled').click();
    const path=page.locator('input[data-dir-picker-path],[data-dir-picker-path] input');
    // Let the directory field acquire focus before replacing its asynchronous home default.
    await path.click();
    await path.fill(cwd);
    assert.equal(await path.inputValue(),cwd,'the picked directory replaces the home prefix');
    const take=page.locator('[data-dir-picker-take]');
    const bounds=await take.boundingBox();
    const {width,height}=page.viewportSize();
    assert(bounds&&bounds.x>=0&&bounds.x+bounds.width<=width&&bounds.y+bounds.height<=height);
    await take.click();
  };
  const finished = async () => {
    await page.locator('[data-session-creation-tab]').waitFor({state:'detached'});
    await page.locator('[data-chat-input]:visible').first().waitFor();
  };
  const refresh = agent=>bridge.api('session_import',{home:bridge.home,action:{kind:'refresh',agent}});
  try {
    const fleet = (await bridge.api('session_import',{home:bridge.home,action:{kind:'inventory'}})).value;
    const codex = fleet.agents.find(agent=>agent.id==='codex');
    assert.equal(codex.road,({empty:null,claude:null,custom:null,faults:null,desktop:null,cli:'builtin',adapters:'builtin',writable:'builtin'})[profile]);
    assert.equal(!!codex.program,profile==='cli'||profile==='adapters'||profile==='writable');
    assert.equal(!!codex.config,profile!=='empty'&&profile!=='claude'&&!custom);
    assert.equal(fleet.runner,profile==='adapters'?'npx':null);
    if (custom) assert(!fleet.agents.some(agent=>agent.id==='custom-work'));
    else if (profile==='adapters') {
      // Explicit registration already listed this history. Installed Codex
      // can use the builtin while its manually pinned ACP source stays intact.
      const cached = await bridge.catalog();
      const source = cached.agents.find(item=>item.agent==='codex-acp');
      assert.equal(source.source,'custom');
      assert.equal(source.status,'sessions');
      assert.deepEqual(cached.rows.map(item=>[item.agent,item.native_id,item.preview,item.takeover]),
        [['codex-acp',rows[0].id,true,false]]);
    } else assert.equal((await bridge.catalog()).rows.length,0);
    assert.equal((await bridge.sessions()).length,0);
    await open();
    if (profile==='cli') {
      // Observe two actual list refreshes in an unlocked window with agents
      // on PATH. The import picker below must still discover them on demand.
      await page.locator('[data-pane-new]:visible').first().waitFor();
      const reads=await page.evaluate(()=>window.__sessionReads??0);
      await page.waitForFunction(n=>window.__sessionReads>=n+2,reads);
      assert.equal(actions.filter(a=>a.kind==='refresh').length,0,
        'a normal session list must not launch import discovery');
    }
    await enterImport();
    if(profile==='adapters'){
      await row(rows[0].id).waitFor();
      // A registered command can be absent from automatic detection. Probe
      // manual refresh through the same Rust API and re-read via the tab.
      await refresh('codex-acp');
      await enterImport();
    }
    if(custom){
      const [source]=rows;
      if(profile==='faults'){
        await show(source);
        for(const fault of ['list-login','list-disconnect']){
          writeFileSync(join(home,'fault'),fault);
          await assert.rejects(refresh('custom-work'));
          const catalog=await bridge.catalog();
          assert.equal(catalog.agents.find(a=>a.agent==='custom-work')?.status,'failed');
          await enterImport();
          await show(source);
          await review().locator('[data-import-confirm]:disabled').waitFor();
          assert.equal(await page.locator('[data-import-row]').count(),1);
          assert.equal((await bridge.sessions()).length,0);
        }
        rmSync(join(home,'fault'));
      }
      await refresh('custom-work');
      await enterImport();
    }
    if(profile==='empty'){
      assert.equal(await page.locator('[data-import-row]').count(),0);
      assert(!actions.some(a=>a.kind==='refresh'));
    } else if(profile==='claude'){
      const [source]=rows;
      const registry=join(home,'.claude','sessions',process.pid+'.json');
      const writer=()=>writeFileSync(registry,JSON.stringify({pid:process.pid,sessionId:source.id}));
      const readClaude=async()=> (await refresh(source.agent)).value.rows.find(r=>r.native_id===source.id);
      await row(source.id).waitFor();
      writer();
      const held=await readClaude();
      assert.equal(held.reason,'running_elsewhere');assert.equal(held.takeover,false);
      rmSync(registry);
      assert.equal((await readClaude()).reason,'directory_missing');
      await show(source);
      await review().locator('[data-import-relocate]:enabled').waitFor();
      writer();
      await relocate(source.cwd);
      const denied=page.locator('[data-dir-picker-refused]');
      await denied.waitFor();
      assert.match(await denied.innerText(),/other host/i);
      assert.equal((await bridge.sessions()).length,0);
      assert(!existsSync(join(home,'.claude/launch.json')));
      rmSync(registry);
      await checkClaudePrompt(root,env,source,writer,registry);
      assert(!existsSync(join(home,'.claude/unexpected-turn')));
      rmSync(join(home,'.claude/launch.json'));
      await page.locator('[data-dir-picker-take]').click();
      await finished();
      const saved=await bridge.sessions();assert.equal(saved.length,1);assert(saved[0].can_control);
      assert.deepEqual(JSON.parse(readFileSync(join(home,'.claude/launch.json'),'utf8')),{sessionId:source.id,cwd:source.cwd});
      assert(!existsSync(source.original));assert(!existsSync(join(home,'.claude/unexpected-turn')));
    } else if(profile==='writable'){
      const [first,second,third,moved]=rows;
      for(const source of rows){
        await show(source);
        await review().locator(source.original?'[data-import-relocate]:enabled':'[data-import-mode="GUI"]:enabled').waitFor();
      }
      assert.equal((await bridge.sessions()).length,0);
      await show(first);
      writeFileSync(join(home,'fault'),'load-fail:'+first.id);
      await apply();
      const issue=problem();
      await issue.waitFor();
      assert(!/Session import refused|setup-failed/.test(await issue.innerText()));
      assert.equal((await bridge.sessions()).length,0);
      // A failed item cannot block another single import. Reopening the
      // creation tab must retain the durable token of the failed item.
      await show(second);await apply();await finished();
      let saved=await bridge.sessions();assert.equal(saved.length,1);assert(saved[0].can_control);
      rmSync(join(home,'fault'));
      await enterImport();
      await row(second.id).locator('[data-import-existing]').waitFor();
      await show(first);await apply();await finished();
      saved=await bridge.sessions();assert.equal(saved.length,2);assert(saved.every(item=>item.can_control));
      await enterImport();
      await show(third);
      // A second caller races a held real original-session recovery. Its
      // different token cannot spawn another native writer or save a duplicate.
      writeFileSync(join(home,'fault'),'load-hold:'+third.id);
      const delivered=page.waitForResponse(res=>commandPath(res.url())==='/session_import'&&res.request().postDataJSON()?.action?.kind==='apply');
      await apply();
      try{
        const until=Date.now()+10000;while(!existsSync(join(home,'load-held'))){assert(Date.now()<until,'load never reached controlled native writer barrier');await new Promise(resolve=>setTimeout(resolve,20));}
        const before=readFileSync(methods,'utf8');
        await assert.rejects(bridge.api('session_import',{home:bridge.home,action:{kind:'apply',agent:third.agent,native_id:third.id,intent:'import',token:randomUUID()}}),/changing|unavailable|running|owner|writer|held|busy/i);
        assert.equal(readFileSync(methods,'utf8'),before,'contender must not reach another thread/resume');
        assert.equal((await bridge.sessions()).length,2);
      }finally{rmSync(join(home,'fault'),{force:true});}
      assert((await delivered).ok());
      await finished();
      await enterImport();
      await show(moved);
      await relocate(moved.cwd);
      await finished();
      const relocation=actions.find(action=>action.kind==='apply_in_directory');
      assert.equal(relocation.original,moved.original);
      assert.equal(relocation.cwd,moved.cwd);
      assert(!existsSync(moved.original));
      const replay=action=>bridge.api('session_import',{home:bridge.home,action});
      const receipt=await replay(relocation);
      await assert.rejects(replay({...relocation,cwd:home}),/token was used for another action/);
      const catalog=await bridge.catalog(),identities=rows.map(source=>({source,id:catalog.rows.find(item=>item.agent===source.agent&&item.native_id===source.id)?.existing_id}));
      assert.equal(receipt.id,identities.find(item=>item.source===moved).id);
      assert(identities.every(item=>item.id));assert.equal(new Set(identities.map(item=>item.id)).size,rows.length);
      const applies=actions.filter(action=>action.kind==='apply'),firstTokens=applies.filter(action=>action.native_id===first.id).map(action=>action.token);
      assert.equal(firstTokens.length,2);assert.equal(firstTokens[0],firstTokens[1],'a failed retry keeps its durable original action token');
      assert(!actions.some(action=>action.kind==='observe'||action.kind==='apply'&&action.intent!=='import'));
      const device=bridge.home;await close();bridge=await startBridge(root,env);assert.equal(bridge.home,device);await open();
      saved=await bridge.sessions();assert.equal(saved.length,rows.length);assert(saved.every(item=>item.can_control));
      for(const {source,id}of identities){
        await page.locator('[data-row="'+id+'"]:visible [data-row-open]').first().click();
        await page.locator('[data-chat-column]:visible').getByText(source.text,{exact:true}).first().waitFor();
        assert.equal(await page.locator('[data-chat-readonly]:visible').count(),0,'saved import remains writable after bridge restart');
      }
      await enterImport();
      for(const {source,id} of identities){
        await row(source.id).locator('[data-import-existing]').waitFor();
        assert.equal((await bridge.catalog()).rows.find(item=>item.native_id===source.id)?.existing_id,id);
      }
      const beforeOpen=writes().length;
      await show(first);
      await review().locator('[data-import-existing]').waitFor();
      await review().locator('[data-import-open]:enabled').click();
      await finished();
      await page.locator('[data-chat-column]:visible').getByText(first.text,{exact:true}).first().waitFor();
      const tabs=await page.evaluate(()=>JSON.parse(localStorage.getItem('khor.sessions.tabs')));
      assert.equal(tabs.active,identities[0].id);
      assert.equal(tabs.tabs.filter(id=>id===identities[0].id).length,1);
      assert(!tabs.tabs.includes('new-tab:create'));
      assert.equal(writes().length,beforeOpen,'opening an existing session must not attempt another import');
      assert.equal((await bridge.sessions()).length,rows.length);
    } else {
      for (const {id,agent,text} of rows) {
        const entry=(await bridge.catalog()).rows.find(r=>r.native_id===id&&r.agent===agent);
        assert(entry?.preview&&!entry.takeover&&!entry.existing_id,'readable history is not a takeover grant');
        if(profile==='desktop'&&agent==='codex-acp')
          assert(!actions.some(a=>a.kind==='preview'&&a.native_id===id),'cold history eagerly unpacked');
        await show({id,text});
        await review().locator('[data-import-confirm]:disabled').waitFor();
        if(profile==='desktop')assert.match(await confirm().getAttribute('title'),/could not find the .* runtime/i);
      }
      if(profile==='adapters'){
        await select('limited-1');
        await review().getByText(/does not provide read-only history/i).waitFor();
        assert(await confirm().isDisabled());
      }
      assert.equal((await bridge.sessions()).length,0,'preview or selection admitted a session');
      assert(!actions.some(a=>['apply','observe'].includes(a.kind)));
      if (profile==='faults') {
        for (const fault of ['read-login','read-disconnect']) {
          // A failed preview remains a preview failure; no row is saved.
          writeFileSync(join(home,'fault'),fault);
          await page.reload();await enterImport();await row('opaque-session').waitFor();
          await select('opaque-session');
          const issue=problem();
          await issue.waitFor();
          if(fault==='read-login')assert.match(await issue.innerText(),/sign in to custom-work/i);
          else assert.doesNotMatch(await issue.innerText(),/sign in|fixture read-disconnect/i);
          assert.equal((await bridge.sessions()).length,0);
        }
        rmSync(join(home,'fault'));
        // Concurrent previews share the per-source observation lock. Neither
        // contender may recover/create a writable session or save a row.
        writeFileSync(join(home,'fault'),'read-hold');
        const params={home:bridge.home,action:{kind:'preview',agent:'custom-work',native_id:'opaque-session'}};
        const reading=bridge.api('session_import',params).then(value=>({value}),error=>({error}));
        try{
          const until=Date.now()+5000;
          while(!existsSync(join(home,'read-held'))){assert(Date.now()<until,'synthetic read never reached its controlled barrier');await new Promise(resolve=>setTimeout(resolve,20));}
          const before=readFileSync(methods,'utf8');
          await assert.rejects(bridge.api('session_import',params),/This observation is already refreshing/);
          assert.equal(readFileSync(methods,'utf8'),before,'contender launched another provider operation');
          assert.equal((await bridge.sessions()).length,0);
        }finally{rmSync(join(home,'fault'),{force:true});}
        const finished=await reading;if(finished.error)throw finished.error;assert.equal(finished.value.kind,'previewed');
        await page.reload();await enterImport();await select('opaque-session');
        await review().locator('[data-chat-column]').getByText('ACP streamed history message',{exact:true}).first().waitFor();
        assert.equal(await problem().count(),0,'successful preview retry clears its earlier failure');
      }
      assert(await page.locator('[data-import-confirm]').isDisabled());
      assert.equal(writes().length,0,'read-only sources never persist a substitute for takeover');
      const device=bridge.home;
      await close();bridge=await startBridge(root,env);assert.equal(bridge.home,device);
      assert.equal((await bridge.sessions()).length,0,'preview survives no saved-row side effect across restart');
      await open();await enterImport();
    }
    assert(actions.some(a=>a.kind==='inventory'));
    assert.deepEqual(errors,[]);
    for (const [file,original] of files) assert.deepEqual(readFileSync(file),original);
    assert(!existsSync(join(home,'unexpected-cli')));
    assert.equal(keychainAsked(home),0);
    if (profile==='adapters' || custom) {
      const calls = readFileSync(methods,'utf8').trim().split('\n').map(line=>JSON.parse(line));
      const reader = custom?'unlisted-tool':'gemini';
      for (const agent of custom?['unlisted-tool']:['npx','gemini','opencode'])
        assert(calls.some(c=>c.agent===agent && c.method==='session/list'),agent);
      for (const call of calls.filter(c=>c.agent==='npx')) {
        assert(call.args.includes('--offline') && call.args.includes('--no'));
        assert(!call.args.includes('-y') && !call.args.includes('--prefer-offline'));
      }
      assert(calls.some(c=>c.agent===reader && c.method==='_session/read'));
      assert(calls.every(c=>['initialize','session/list'].includes(c.method) ||
        (c.agent===reader && c.method==='_session/read')),'unexpected provider method '+JSON.stringify(calls));
    } else if(profile==='writable'){
      const calls=readFileSync(methods,'utf8').trim().split('\n').map(line=>JSON.parse(line));
      assert(calls.some(call=>call.method==='thread/resume'));assert(!calls.some(call=>['thread/start','turn/start'].includes(call.method)),'takeover never creates a thread or resends history');
      for(const source of rows)assert(calls.some(call=>call.method==='thread/resume'&&call.native===source.id));
    } else assert(!existsSync(methods));
    console.log(profile+' passed. '+rows.length+' session(s) verified through the real App and Rust bridge.');
  } catch (error) {
    const state = await page?.evaluate(()=>({
      ready:document.readyState, lock:!!document.querySelector('[data-lock-wait]'),
      root:document.querySelector('#root')?.childElementCount, text:document.body.innerText.slice(0,1200),
    })).catch(()=>null);
    console.error(profile,actions,errors,diagnostics.filter(record=>typeof record[0]==='number' &&
      ['commit','load','debug','error'].includes(record[1])).slice(-60),diagnostics.slice(-25),state);
    throw error;
  } finally {
    rmSync(join(home,'fault'),{force:true});
    if(profile==='writable'||profile==='claude')for(const item of await bridge.sessions().catch(()=>[]))await bridge.api('close_session',{id:item.id}).catch(()=>{});
    await close();
  }
}

let usage;
try {
  usage = await fakeUsage();
  const failures = [];
  for (const profile of (process.env.IMPORT_PROFILES??('empty,desktop,cli,adapters,custom,faults,writable'+(windows?'':',claude'))).split(',')) {
    // Give each machine its own browser process as well as its own bridge.
    const browser = await (process.env.IMPORT_ENGINE==='webkit' ? webkit.launch() : chromium.launch({channel}));
    try { await checkProfile(browser,usage,profile); }
    catch (error) { failures.push(new Error(profile,{cause:error})); }
    finally { await browser.close(); }
  }
  if (failures.length) throw new AggregateError(failures,'Import environment checks failed');
} finally {
  await usage?.close();
  rmSync(scratch,{recursive:true,force:true,maxRetries:5});
}

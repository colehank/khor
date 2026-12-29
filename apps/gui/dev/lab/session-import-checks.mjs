import assert from 'node:assert/strict';
import path from 'node:path';
import {readFile} from 'node:fs/promises';
import ts from 'typescript';

/** Current sidebar discovery, temporary preview and explicit batch admission.
 * The standalone UI check imports this same scenario to avoid two UI contracts. */
export async function checkSessionImport(browser,{port,report,engine,width,theme='dark',base}){
 const name=`session-import-${engine}-${width}-${theme}`,context=await browser.newContext({viewport:{width,height:850},isMobile:width<600,hasTouch:width<600,colorScheme:theme});
 const page=await context.newPage(),errors=[];page.setDefaultTimeout(10000);page.on('pageerror',error=>errors.push(error.message));
 const out=report;
 let passed=false;
 const list=page.locator('[data-import-page], [data-import-sidebar]'),scope=page.locator('[data-session-creation-tab]:visible, [data-import-sidebar]:visible');
 const rows=list.locator('[data-import-row]');
 const row=id=>rows.filter({has:page.locator(`[data-import-select*='${id}']`)});
  const pendingFirst=async()=>{
   const states=await rows.evaluateAll(nodes=>nodes.map(node=>node.dataset.importIntent==='open'));
   assert(states.some(Boolean)&&states.some(value=>!value),'both pending and imported sessions are visible');
   const first=states.indexOf(true);assert(states.slice(first).every(Boolean),'unimported sessions precede the imported tier');
  };
 const tabs=()=>page.evaluate(()=>JSON.parse(localStorage.getItem('khor.sessions.tabs')));
 const back=async()=>{
   if(width<600)await page.getByRole('button',{name:'返回',exact:true}).filter({visible:true}).first().click();
   else {const creation=page.locator('[data-tab-open="new-tab:create"]:visible');if(await creation.count())await creation.click();}
 };
 const segment=key=>scope.locator('.lg-tab').filter({has:page.locator(`[data-segment="${key}"]`)});
 try{
  if(port&&width>=1200&&theme==='dark'){
    // The token uses origin storage. Reload it on a static page so the
    // browser doesn't abort outstanding App bootstrap requests mid-check.
    await page.goto(`http://127.0.0.1:${port}/lab/example`);
    const source=await readFile(new URL('../../src/lib/session-import-intent.ts',import.meta.url),'utf8');
    const compiled=ts.transpile(source,{target:ts.ScriptTarget.ES2022,module:ts.ModuleKind.CommonJS});
    const install=()=>page.evaluate(code=>{window.__importRetry=Function('exports',code+'\nreturn exports;')({});},compiled);
    await install();
    const tokens=await page.evaluate(()=>Promise.all([0,1].map(()=>window.__importRetry.claimImportIntent('test-home','test-agent','full-native','fork'))));
    assert.equal(tokens[0],tokens[1],'Concurrent callers serialize one unresolved action token');
    await page.reload();await install();
    const retry=await page.evaluate(()=>window.__importRetry.claimImportIntent('test-home','test-agent','full-native','fork'));
    assert.equal(retry,tokens[0],'A reload retries exactly the same token');
    assert(await page.evaluate(async()=>{try{await window.__importRetry.claimImportIntent('test-home','test-agent','full-native','import');return false;}catch{return true;}}),'Changing action cannot overwrite an unresolved fork');
    await page.evaluate(token=>window.__importRetry.settleImportIntent('test-home','test-agent','full-native','fork',token),retry);
    const next=await page.evaluate(()=>window.__importRetry.claimImportIntent('test-home','test-agent','full-native','fork'));assert.notEqual(next,retry,'A confirmed result permits a later independent action');
  }
  const url=new URL(base??`http://127.0.0.1:${port}/app/`);url.searchParams.set('scene','list');url.searchParams.set('data','fixture');await page.goto(url.href);await page.locator('[data-row]').first().waitFor();
  await page.evaluate(()=>{const original=window.fetch;window.__importProbe={calls:[],replies:[],longHome:null,offline:null};window.fetch=async(input,init)=>{
   const request=new Request(input,init),url=new URL(request.url),probe=window.__importProbe;
   if(url.pathname.endsWith('/devices')){const response=await original(input,init),devices=await response.clone().json();return new Response(JSON.stringify(devices.map(device=>device.id===probe.offline?{...device,paused:true}:device)),{headers:{'Content-Type':'application/json'}});}
   if(!url.pathname.endsWith('/session_import'))return original(input,init);
   const body=await request.clone().json();probe.calls.push(body);
   if(body.action.kind==='preview'&&body.action.native_id==='packed-history'&&probe.holdPacked)await probe.holdPacked;
   if(probe.longHome===body.home&&['read','refresh'].includes(body.action.kind))return new Response(JSON.stringify({kind:'catalog',value:{home:body.home,at_ms:Date.now(),agents:[{agent:'custom',at_ms:Date.now(),status:'sessions',read:false,load:false,resume:false,fork:false,archive:false,reason:null}],rows:Array.from({length:2000},(_,i)=>({agent:'custom',native_id:'long-'+i,title:'History '+i,cwd:'/long/project',updated_at:new Date(Date.now()-i*1000).toISOString(),intent:null,reason:'owner_unknown',execution:'unknown',existing_id:null}))}}),{headers:{'Content-Type':'application/json'}});
   const response=await original(input,init);probe.replies.push({body,ok:response.ok,value:await response.clone().json()});return response;
  };});
  const before=(await tabs()).tabs;
  await page.locator('[data-pane-new]:visible').first().click();
  const importMenu=page.locator('[data-new-item="import"]:visible');
  if(await importMenu.count()) await importMenu.click();
  else await page.getByRole('radio',{name:'导入',exact:true}).click();
  await list.waitFor();
  if(!await page.locator('[data-session-creation-tab]:visible').count()) await rows.first().waitFor();
  const after=(await tabs()).tabs;
  if(await page.locator('[data-session-creation-tab]:visible').count()) assert(after.includes('new-tab:create'),'unified import lives in the new-session tab');
  else assert.deepEqual(after,before,'legacy import keeps its tab contract');
  assert.equal(await page.getByRole('dialog').count(),0);
  // Atlas owns the import surface now. Keep this standalone check focused on
  // the unified route instead of probing controls that were deliberately
  // removed from the old sidebar shell.
  if(await page.locator('[data-session-creation-tab]:visible').count()){
    await page.locator('[data-import-page]:visible').waitFor();
    assert.equal(await page.locator('[data-screen-front] [data-side-head]').count(),0,'Atlas import has no landing search header');
    assert.equal(await page.locator('[data-session-screen]').count(),1,'Atlas import reuses the session screen at every width');
    if(width<760){
      assert.equal(await page.locator('[data-session-bar]').count(),1,'narrow Atlas import keeps the existing bottom session deck');
      assert.equal(await page.locator('[data-session-tabs]').count(),0,'narrow Atlas import does not duplicate a top tab strip');
    }else{
      assert.equal(await page.locator('[data-session-bar]').count(),0,'wide Atlas import does not render the narrow bottom session deck');
      assert.equal(await page.locator('[data-session-tabs]').count(),1,'wide Atlas import uses the shared top session tab strip');
      assert.equal(await page.locator('[data-tab-open="new-tab:create"]:visible').count(),1,'wide Atlas import keeps 新会话 as the active tab');
    }
    assert.match(await page.locator('.session-import-workspace-summary').first().innerText(),/个会话/,'Atlas workspace summary keeps the count');
    assert.equal(await page.locator('[data-import-page]:visible .session-import-workspace-head[aria-expanded="true"]').count(),0,'Atlas import enters with workspaces collapsed');
    const headerMeasure=page.locator('[data-session-creation-header]');
    const treeMeasure=page.locator('[data-import-list]:visible');
    const [headerBox,treeBox]=await Promise.all([headerMeasure.boundingBox(),treeMeasure.boundingBox()]);
    assert(headerBox&&treeBox&&Math.abs(headerBox.width-treeBox.width)<=1,'Atlas tree shares the header content width');
    await page.getByRole('radio',{name:'新建',exact:true}).click();
    const newForm=page.locator('[data-new-session-embedded-panel]');
    await newForm.waitFor();
    for(const el of [newForm,newForm.locator('[data-new-session-form]'),headerMeasure]){
      const box=await el.boundingBox();
      assert(Math.abs(treeBox.x-box.x)<=1&&Math.abs(treeBox.width-box.width)<=1,'new session form aligns to the same edges as Atlas');
    }
    await page.waitForTimeout(300);
    await page.screenshot({path:`${out}/${name}-new.png`});
    await page.getByRole('radio',{name:'导入',exact:true}).click();
    await treeMeasure.waitFor();
    const excerptReads=()=>page.evaluate(()=>window.__importProbe.calls.filter(c=>c.action.kind==='preview').map(c=>c.action.native_id));
    assert.deepEqual(await excerptReads(),[],'collapsed workspaces never read history');
    const workspaceHead=page.locator('[data-import-page]:visible .session-import-workspace-head').first();
    await workspaceHead.click();
    await page.locator('[data-import-page]:visible [data-import-row]').first().waitFor();
    const liveRow=page.locator('[data-import-row*="external-running"]').first();
    assert(!await liveRow.locator('.session-import-entry-name').innerText().then(t=>t.includes('/preview/project')),'session rows do not repeat the workspace path');
    const rowHeight=(await liveRow.boundingBox()).height;
    const excerpt=liveRow.locator('[data-import-message]');
    await excerpt.filter({hasText:'正在检查后台任务的执行结果。'}).waitFor();
    assert.equal((await liveRow.boundingBox()).height,rowHeight,'a late excerpt never moves the row');
    for(const id of ['packed-history','generic-history']){
      const row=page.locator(`[data-import-row*="${id}"]`).first();
      const offset=await row.evaluate(el=>{
        const center=node=>{const box=node.getBoundingClientRect();return box.y+box.height/2;};
        return center(el.querySelector('strong'))-center(el);
      });
      assert(Math.abs(offset)<=1,`${id} title must be centered without an excerpt, offset ${offset}`);
    }
    assert.equal(await page.locator('[data-chat-surface]:visible').count(),0,'reading excerpts never opens a preview');
    assert(!(await excerptReads()).some(id=>['packed-history','generic-history','original-b'].includes(id)),'skip on-demand, unreadable and collapsed sessions');
    await page.screenshot({path:`${out}/${name}-messages.png`});
    await workspaceHead.click();
    await workspaceHead.click();
    await excerpt.filter({hasText:'正在检查后台任务的执行结果。'}).waitFor();
    assert.equal((await excerptReads()).filter(id=>id==='external-running').length,1,'a completed excerpt survives collapse');
    const keylines=await page.evaluate(()=>{
      const selectors=[
        '[data-session-creation-header]',
        '[data-import-list] .session-import-workspace-head',
        '[data-import-list] .session-import-entry-state',
      ];
      return selectors.map(selector=>{
        const box=document.querySelector(selector)?.getBoundingClientRect();
        return {left:box?.left??NaN,right:box?.right??NaN};
      });
    });
    const rightKeylines=keylines.map(line=>line.right),leftKeylines=keylines.slice(0,2).map(line=>line.left);
    assert(keylines.every(line=>Number.isFinite(line.left)&&Number.isFinite(line.right))&&Math.max(...rightKeylines)-Math.min(...rightKeylines)<=1,'Atlas tree metadata shares the toolbar right keyline');
    assert(Math.max(...leftKeylines)-Math.min(...leftKeylines)<=1,'Atlas workspace root shares the machine capsule left keyline');
    assert(await page.locator('.session-import-session-icon').count()>0,'Atlas import uses compact session type marks');
    assert.equal(await list.locator('[data-import-row*="legacy-readonly"] [aria-level="2"]').count(),1,'stale catalog entries stay with active siblings');
    const archivedGroup=page.locator('[data-import-page]:visible .session-import-archive-head').first();
    assert.equal(await archivedGroup.locator('[data-icon="archive-box"]').count(),1);
    await archivedGroup.click();
    const archivedEntry=page.locator('.session-import-archive-rows [data-import-row]');
    assert.equal(await archivedEntry.count(),1);
    const activeBox=await list.locator('[data-import-row*="legacy-readonly"]').first().boundingBox();
    const archivedBox=await archivedEntry.boundingBox();
    assert(archivedBox.x>activeBox.x&&Math.abs(archivedBox.x+archivedBox.width-activeBox.x-activeBox.width)<=1,'archive steps in without moving the right keyline');
    await page.screenshot({path:`${out}/${name}-archive.png`});
    const firstImportRow=page.locator('[data-import-page]:visible [data-import-row*="original-a"]').first();
    await firstImportRow.locator('[data-import-updated]').waitFor();
    await page.waitForTimeout(250);
    await page.waitForFunction(()=>document.querySelector('[data-import-row*="original-a"] [data-import-updated]')?.textContent?.trim().length>0);
    await page.waitForFunction(()=>document.querySelector('[data-import-row*="original-a"] [data-import-stats]')?.textContent?.trim().length>0);
    assert.notEqual((await firstImportRow.locator('[data-import-updated]').innerText()).trim(),'','Atlas row places the latest time in the top-right slot');
    assert.match(await firstImportRow.locator('[data-import-stats]').innerText(),/条消息 ·/,'Atlas row keeps message count and size in the lower-right slot');
    const sparseImportRow=page.locator('[data-import-page]:visible [data-import-row*="external-running"]').first();
    assert.equal(await sparseImportRow.locator('[data-import-stats]').count(),0,'Rows with no source statistics omit the empty metadata line');
    const sizeOnlyImportRow=page.locator('[data-import-page]:visible [data-import-row*="packed-history"]').first();
    assert.equal(await sizeOnlyImportRow.locator('[data-import-stats]').count(),1,'Rows with only a safe byte size keep the size metadata');
    assert.match(await sizeOnlyImportRow.locator('[data-import-stats]').innerText(),/5\.0 MB/,'size-only rows show the exact available size');
    assert.doesNotMatch(await sizeOnlyImportRow.locator('[data-import-stats]').innerText(),/条消息|—/,'size-only rows never render a guessed message count');
    // Hold the first read until the same row is opened from the graph.
    await page.evaluate(()=>{
      const probe=window.__importProbe;
      probe.holdPacked=new Promise(resolve=>{probe.releasePacked=resolve;});
    });
    const review=page.locator(width<760?'[data-import-preview-sheet]':'[data-import-preview-panel]');
    const waitingForPacked=async()=>{
      await review.locator('[data-import-preview-loading]').waitFor({timeout:2000});
      assert.equal(await review.locator('[data-import-preview-title]').innerText(),'压缩历史（仅大小）');
      assert(await review.locator('[data-import-confirm]').isDisabled(),'pending reads cannot be submitted');
      assert.equal(await review.locator('[data-chat-surface]').count(),0,'no reader before a locator arrives');
      // The sheet first mounts at zero height, then slides up while the
      // response is still held. Measure the settled deck, not its first frame.
      await page.waitForFunction(()=>{
        const area=document.querySelector('[data-import-preview-loading]');
        if(!area?.clientHeight)return false;
        if(area.closest('.mobile-content-sheet')?.getAnimations().some(a=>a.playState==='running'))return false;
        const text=area.querySelector('[role=status]').getBoundingClientRect(),box=area.getBoundingClientRect();
        return text.top>=box.top-0.5&&text.bottom<=box.bottom+0.5;
      },undefined,{timeout:2000});
    };
    const previousSize=page.viewportSize();
    if(width===390)await page.setViewportSize({width,height:600});
    await sizeOnlyImportRow.locator('button').click();
    await waitingForPacked();
    if(width<760){
      const kept=await review.locator('[data-import-preview-loading]').evaluate(area=>{
        const panel=area.closest('[data-content-panel]');
        const pan=(type,y)=>{
          const changedTouches=[{target:area,identifier:1,clientX:100,clientY:y}];
          const touches=type==='touchend'?[]:changedTouches;
          return area.dispatchEvent(Object.assign(new Event(type,{bubbles:true,cancelable:true}),
            {touches,targetTouches:touches,changedTouches}));
        };
        pan('touchstart',350);
        const native=pan('touchmove',490)&&!panel.hasAttribute('data-sheet-pulling');
        pan('touchend',490);
        return native;
      });
      assert(kept,'reading during the initial preview request must not dismiss the sheet');
    }
    await review.locator('[data-import-preview-back]').click();
    await review.waitFor({state:'detached'});
    if(width===390)await page.setViewportSize(previousSize);
    const listBounds=await page.locator('[data-import-list]').boundingBox();
    const arrangements=page.locator('[data-import-page] [role="radio"]');
    assert.deepEqual(await arrangements.allTextContents().then(labels=>labels.map(s=>s.trim())),['工作区','时间','图']);
    await page.getByRole('radio',{name:'时间',exact:true}).click();
    const timeline=page.locator('[data-import-list][role="listbox"]');
    const entries=timeline.getByRole('option');
    await entries.first().waitFor();
    assert.equal(await entries.first().locator('.session-import-entry-name small').textContent(),'/preview/project','ungrouped rows retain their directory');
    assert.equal(await timeline.locator('[data-import-message]').count(),0);
    assert.equal(await entries.count(),8,'time view includes archived and active sessions from both workspaces');
    await timeline.locator('img[data-brand-mark="codex"]').first().evaluate(img=>img.decode());
    assert.equal(await timeline.locator('[data-import-workspace],.session-import-archive-head').count(),0);
    assert.equal(await timeline.locator('[data-import-archived]').count(),1);
    const timeBounds=await timeline.boundingBox();
    assert(Math.abs(listBounds.x-timeBounds.x)<=1&&Math.abs(listBounds.width-timeBounds.width)<=1);
    await entries.first().press('ArrowDown');
    assert(await entries.nth(1).evaluate(el=>el===document.activeElement));
    await entries.nth(1).press('Home');
    await page.waitForTimeout(250);
    await page.screenshot({path:`${out}/${name}-time.png`});
    // Exercise read-only presentation on the local fixture, then restore
    // the writable fixture before testing the enabled GUI and TUI actions.
    assert.equal(await page.locator('html').getAttribute('data-lab-source'),'fixture');
    await page.evaluate(()=>{document.documentElement.dataset.labSource='local-read';});
    try{
      await timeline.locator('[data-import-row*="original-a"] [data-import-session-icon]').click();
      const preview=page.locator(width<760?'[data-import-preview-deck]':'[data-import-preview-header]');
      const selector=preview.locator('[data-import-mode-menu]');
      await selector.waitFor();
      assert.equal(await preview.locator('[data-import-preview-title]').innerText(),'项目讨论');
      const confirm=preview.locator('[data-import-confirm]');
      assert(await confirm.isDisabled()&&await selector.isDisabled(),'read-only preview disables both halves of the split action');
      await selector.click({force:true});
      assert.equal(await page.locator('[data-import-mode-option]:visible').count(),0);
      await preview.locator('[data-import-preview-back]').click();
      await preview.waitFor({state:'hidden'});
    }finally{
      await page.evaluate(()=>{document.documentElement.dataset.labSource='fixture';});
    }
    await page.getByRole('radio',{name:'图',exact:true}).click();
    await page.locator('.session-map-axis').waitFor();
    assert.equal(await page.locator('.session-map-axis').innerText(),'目录');
    assert.equal(await page.locator('.session-map-axis svg,.session-map-axis img').count(),0);
    const directory=page.locator('[data-map-workspace="/preview/project"]');
    assert.equal(await directory.locator('strong').innerText(),'project');
    assert.equal(await directory.locator('[data-map-path]').getAttribute('title'),'/preview/project');
    assert.doesNotMatch(await directory.innerText(),/个会话/);
    const nodes=page.locator('[data-map-node]');
    const cells=page.locator('[data-map-cell]');
    await cells.first().waitFor();
    assert.equal(await page.locator('[data-map-workspace]').count(),2);
    assert.equal(await page.locator('[data-map-column]').count(),4);
    assert.equal(await page.locator('[data-map-archive] [data-icon="archive-box"]').count(),1);
    assert.equal(await page.locator('[data-map-fit] [data-icon="fit-map"]').count(),1);
    for(const name of ['session-tree','session-map']){
     assert(await page.locator(`[data-import-page] [data-icon="${name}"]`).count()>0);
    }
    assert.equal(await cells.count(),5,'no counts for empty intersections');
    const edges=page.locator('[data-map-edge]');
    const codex=page.locator('[data-map-column="Codex"]');
    const activeEdge=page.locator('[data-map-edge][data-map-highlight]');
    const blank=page.locator('[data-map-viewport]');
    const mapBounds=await blank.boundingBox();
    const deck=page.locator('[data-map-controls]');
    const deckBounds=await deck.boundingBox();
    assert(Math.abs(listBounds.x-mapBounds.x)<=1&&Math.abs(listBounds.width-mapBounds.width)<=1,'list and map have the same content edges');
    assert.equal(await deck.locator('[data-map-readout]').isVisible(),false,'no lower-left totals');
    assert(Math.abs(deckBounds.x+deckBounds.width-mapBounds.x-mapBounds.width)<=1,'map deck aligns to the trailing edge');
    assert(deckBounds.y>=mapBounds.y&&deckBounds.y+deckBounds.height<=mapBounds.y+mapBounds.height,'zoom floats inside the map');
    if(width<760)assert(deckBounds.y+deckBounds.height<(await page.locator('[data-session-bar]').boundingBox()).y,'zoom clears the session bar');
    assert(await blank.evaluate(el=>{
      const {left,bottom}=el.getBoundingClientRect();
      return el.contains(document.elementFromPoint(left+5,bottom-20));
    }),'the space beside the floating controls stays interactive');
    const clickBlank=async()=>blank.click({position:{x:5,y:Math.floor(0.95*(await blank.boundingBox()).height)}});
    assert.equal(await page.locator('.session-map-edge').count(),0,'no envelope layer over the counts');
    assert.equal(await edges.count(),0);
    const workspacePaths=()=>page.locator('[data-map-workspace]').evaluateAll(items=>items.map(item=>item.dataset.mapWorkspace));
    const allPaths=await workspacePaths();
    const columns=()=>page.locator('[data-map-column]').evaluateAll(items=>items.map(item=>[item.dataset.mapColumn,item.offsetLeft,item.offsetWidth]));
    const initialColumns=await columns();
    const claude=page.locator('[data-map-column="Claude"]');
    const claudeSummary=await claude.getAttribute('aria-description');
    await codex.click();
    assert.equal(await codex.getAttribute('aria-pressed'),'true');
    assert.deepEqual(await workspacePaths(),['/preview/project'],'filter removes workspaces without Codex');
    assert.deepEqual(await columns(),initialColumns,'agent columns keep their positions');
    assert.match(claudeSummary,/2 个工作区/);
    assert.equal(await claude.getAttribute('aria-description'),claudeSummary,'heading describes all matches when switching filters');
    assert.equal(await edges.count(),0,'focusing a column leaves counts unwrapped');
    assert.equal(await page.locator('[data-map-cell][data-map-dim]').count(),3,'matching workspaces retain their other agents');
    assert.equal(await page.locator('[data-chat-surface]').count(),0,'column focus is not a preview');
    await page.screenshot({path:`${out}/${name}-column.png`});
    await claude.click();
    const chosen=page.locator('[data-map-column][aria-pressed=true]');
    assert.equal(await chosen.count(),2,'plain clicks select both agent headings');
    assert.deepEqual(await workspacePaths(),['/preview/project'],'only workspaces with all selected agents remain');
    assert.equal(await page.locator('[data-map-cell][data-map-dim]').count(),2);
    await codex.click();
    assert.deepEqual(await workspacePaths(),allPaths,'deselecting one agent widens the results');
    assert.equal(await codex.getAttribute('aria-pressed'),'false');
    assert.equal(await claude.getAttribute('aria-pressed'),'true');
    await codex.click();
    const enterProject=async()=>{
      await directory.click();
      await page.locator('[data-map-agent="Codex"]').waitFor();
      assert.equal(await page.locator('[data-map-agent][aria-pressed=true],[data-map-highlight],[data-map-dim]').count(),0,
        'a workspace starts without inherited agent focus or dimmed sessions');
      assert.equal(await blank.evaluate(el=>el.scrollTop),0,'workspace starts at the top');
    };
    await enterProject();
    await page.locator('[data-map-agent="Claude"]').click();
    assert.equal(await activeEdge.getAttribute('data-map-edge'),'Claude','local focus still works');
    await page.locator('[data-map-back]').click();
    assert.equal(await codex.getAttribute('aria-pressed'),'true');
    assert.deepEqual(await workspacePaths(),['/preview/project'],'back restores the filtered overview');
    assert.equal(await chosen.count(),2);
    await enterProject();
    await page.locator('[data-map-back]').click();
    assert.equal(await chosen.count(),2);
    await clickBlank();
    assert.deepEqual(await workspacePaths(),allPaths);
    assert.equal(await chosen.count(),0,'one click on the background clears all agents');
    await codex.press('Enter');
    assert.equal(await codex.getAttribute('aria-pressed'),'true');
    await page.locator('[data-map-in]').click();
    await nodes.first().waitFor();
    assert.equal(await blank.evaluate(el=>el.scrollTop),0,'zoom from a filtered overview starts at the first match');
    await page.locator('[data-map-out]').click();
    await cells.first().waitFor();
    await codex.press('Escape');
    assert.equal(await codex.getAttribute('aria-pressed'),'false');
    assert.equal(await page.locator('[data-map-cell][data-map-dim]').count(),0);
    await clickBlank();
    await page.mouse.move(0,0);
    await page.screenshot({path:`${out}/${name}-overview.png`});
    const sumCounts=()=>cells.evaluateAll(items=>items.reduce((total,item)=>total+Number(item.dataset.mapCount),0));
    assert.equal(await sumCounts(),7);
    assert.equal(await nodes.count(),0,'overview has no per-session buttons');
    await page.locator('[data-map-archive]').click();
    assert.equal(await sumCounts(),8);
    await page.locator('[data-map-archive]').click();
    assert.equal(await deck.locator('button').count(),4,'the deck only needs archive and zoom controls');
    const cluster=cells.filter({hasText:'3'}).first();
    await claude.press('Enter');
    await codex.press('Space');
    assert.equal(await chosen.count(),2,'keyboard activation toggles each column independently');
    await cluster.click();
    assert.equal(await nodes.count(),3);
    await clickBlank();
    assert.equal(await chosen.count(),0,'background clears even with an expanded count');
    assert.equal(await nodes.count(),0);
    assert.deepEqual(await workspacePaths(),allPaths);
    // Freeze the transition rather than sampling an arbitrary frame on a
    // busy runner. Every disk starts at the centre of its own aggregate.
    if(engine==='chromium'&&width===430){
      await page.emulateMedia({reducedMotion:'no-preference'});
      const spread=await cluster.evaluate(async cell=>{
        const key=cell.dataset.mapCell,rect=cell.getBoundingClientRect();
        cell.click();
        await new Promise(resolve=>requestAnimationFrame(resolve));
        const disks=Array.from(document.querySelectorAll('[data-map-node]'))
          .filter(node=>node.dataset.mapParent===key).map(node=>node.querySelector('.session-map-disk'));
        return disks.map(disk=>{
          const move=disk.getAnimations().find(animation=>animation.effect.getKeyframes().some(frame=>frame.translate));
          if(!move)return Infinity;
          move.pause();move.currentTime=0;
          const b=disk.getBoundingClientRect();
          const error=Math.hypot(b.x+b.width/2-rect.x-rect.width/2,b.y+b.height/2-rect.y-rect.height/2);
          move.play();
          return error;
        });
      });
      assert.equal(spread.length,3);
      assert(spread.every(delta=>delta<1),'each disk leaves its own count');
      await cluster.click();
      await nodes.first().waitFor({state:'detached'});
      await page.waitForFunction(()=>!document.querySelector('[data-map-traces] > *'));
      await page.emulateMedia({reducedMotion:'reduce'});
    }
    await cluster.click();
    if(engine==='chromium'&&width===430){
      assert.equal(await page.locator('[data-map-traces] > *').count(),0,'reduced motion skips the transition');
      await page.emulateMedia({reducedMotion:'no-preference'});
    }
    await nodes.first().waitFor();
    assert.equal(await nodes.count(),3,'only the selected intersection expands');
    assert.equal(await cluster.getAttribute('aria-expanded'),'true');
    assert.equal(await cells.count(),5,'the expanded count remains a collapse toggle');
    assert.equal(await edges.count(),0,'inline expansion leaves the overview intact');
    assert.equal(await page.locator('[data-chat-surface]:visible').count(),0);
    assert(await nodes.evaluateAll(items=>items.every(n=>n.dataset.mapParent===document.querySelector('[data-map-cell][aria-expanded=true]').dataset.mapCell)));
    await page.locator('[data-map-node*="packed-history"]').click();
    await waitingForPacked();
    await page.screenshot({path:`${out}/${name}-loading.png`,animations:'disabled'});
    if(width<760){
      await review.locator('[data-import-preview-back]').click();
      await review.waitFor({state:'detached'});
    }
    await page.locator('[data-map-node*="external-running"]').click();
    await page.locator('[data-chat-surface]:visible').waitFor();
    if(width<760)await review.locator('[data-chat-scroll][data-sheet-reader="ready"]').waitFor();
    await page.evaluate(()=>window.__importProbe.releasePacked());
    await page.waitForFunction(()=>window.__importProbe.replies.some(r=>r.body.action.kind==='preview'&&r.body.action.native_id==='packed-history'));
    assert.equal(await review.locator('[data-import-preview-title]').innerText(),'其他宿主运行中的任务','late responses cannot replace a new selection');
    if(width<760)await page.locator('.mobile-content-scrim-creation:visible').click({position:{x:2,y:2}});
    else await page.locator('[data-import-preview-header] [data-import-preview-back]:not([inert])').click();
    await page.locator('[data-chat-surface]:visible').waitFor({state:'hidden'});
    assert.equal(await nodes.count(),3,'preview dismissal preserves the open count');
    const otherCell=page.locator('[role="group"][aria-label="Claude"] [data-map-cell]').last();
    await otherCell.click();
    assert.equal(await nodes.count(),1,'a different intersection replaces the open one');
    assert.equal(await cluster.getAttribute('aria-expanded'),'false');
    await otherCell.click();
    assert.equal(await nodes.count(),0);
    await page.locator('[data-map-in]').click();
    assert.equal(await edges.count(),4,'zoom expands the entire map');
    assert(await edges.evaluateAll(paths=>paths.every(path=>path.getTotalLength()>0&&Number(getComputedStyle(path).fillOpacity)>0)));
    assert.equal(await activeEdge.count(),0);
    assert.equal(await page.locator('[data-chat-surface]:visible').count(),0,'expanding counts never previews');
    assert.equal(await page.locator('[data-map-viewport]').evaluate(el=>el.scrollWidth<=el.clientWidth+1),true);
    assert.equal(await nodes.count(),7,'archived sessions start hidden');
    const expandedColumns=await columns();
    await codex.click();
    assert.deepEqual(await workspacePaths(),['/preview/project']);
    assert.deepEqual(await columns(),expandedColumns);
    assert.equal(await nodes.count(),6,'expanded view uses the same workspace predicate');
    await page.locator('[data-map-archive]').click();
    assert.equal(await nodes.count(),7,'include archived sessions within matching workspaces');
    await page.locator('[data-map-archive]').click();
    const previewNode=page.locator('[data-map-node*="external-running"]');
    await previewNode.click();
    await page.locator('[data-chat-surface]:visible').waitFor();
    if(width<760)await page.locator('.mobile-content-scrim-creation:visible').click({position:{x:2,y:2}});
    else await page.locator('[data-import-preview-header] [data-import-preview-back]:not([inert])').click();
    await page.locator('[data-chat-surface]:visible').waitFor({state:'hidden'});
    assert.equal(await codex.getAttribute('aria-pressed'),'true','preview dismissal retains the filter');
    assert.deepEqual(await workspacePaths(),['/preview/project']);
    await codex.click();
    assert.deepEqual(await workspacePaths(),allPaths);
    assert.equal(await nodes.count(),7,'clearing a filter keeps this zoom');
    assert.equal(await nodes.locator('[data-unknown]').count(),1,'missing storage stays identifiable');
    assert.equal(await nodes.locator('.session-map-lock').count(),1,'existing session is marked');
    assert(await nodes.evaluateAll(items=>items.every(node=>{
      const disk=node.querySelector('.session-map-disk'),style=getComputedStyle(disk);
      const mark=disk.querySelector(':scope > img, :scope > svg:not([data-icon])');
      return mark && style.backgroundColor==='rgba(0, 0, 0, 0)' && style.backgroundImage==='none'
        && style.boxShadow==='none' && style.borderWidth==='0px'
        && Math.abs(mark.getBoundingClientRect().width-disk.getBoundingClientRect().width)<1;
    })),'all sessions use bare agent marks, including small and unknown-size sessions');
    // Sample both edges in one frame, even while the whole page is sliding.
    const [mapBox,mapHead]=await page.evaluate(()=>['[data-map-viewport]','[data-session-creation-header]'].map(selector=>{
      const {left,right}=document.querySelector(selector).getBoundingClientRect();
      return {left,right};
    }));
    assert(Math.abs(mapBox.left-mapHead.left)<1&&Math.abs(mapBox.right-mapHead.right)<1,'map and header share both edges '+JSON.stringify({mapBox,mapHead}));
    await page.locator('[data-map-archive]').click();
    assert.equal(await nodes.count(),8);
    assert.equal(await nodes.locator('[data-archived] [data-icon="archive-box"]').count(),1);
    await page.locator('[data-map-archive]').click();
    await page.locator('[data-map-in]').click();
    await page.locator('[data-map-in]').click();
    assert.match(await nodes.allInnerTexts().then(text=>text.join(' ')),/项目讨论/,'zoom reveals titles');
    const viewport=page.locator('[data-map-viewport]');
    await viewport.evaluate(el=>{el.scrollLeft=el.scrollWidth;});
    await page.waitForFunction(()=>!document.querySelector('[data-map-viewport]').getAnimations({subtree:true})
      .some(animation=>animation.playState==='running'&&animation.effect.getKeyframes().some(frame=>frame.translate)));
    const rightEdge=await viewport.evaluate(el=>{
      const box=el.getBoundingClientRect();
      const axis=el.querySelector('.session-map-axis').getBoundingClientRect();
      const row=el.querySelector('[data-map-workspace]').getBoundingClientRect();
      const column=Array.from(el.querySelectorAll('[data-map-column]')).at(-1).getBoundingClientRect();
      return Math.abs(axis.left-box.left)<1&&Math.abs(row.left-box.left)<1&&
        Math.abs(column.top-box.top)<1&&Math.abs(column.right-box.right)<1;
    });
    assert(rightEdge,'workspace and agent headers remain visible after horizontal panning');
    {
      const originalSize=page.viewportSize();
      await page.setViewportSize({width,height:360});
      await viewport.evaluate(el=>{el.scrollTop=el.scrollHeight;});
      assert(await viewport.evaluate(el=>{
        const last=el.querySelector('[data-map-canvas]').getBoundingClientRect();
        const controls=document.querySelector('[data-map-controls]').getBoundingClientRect();
        return el.scrollTop>0&&last.bottom<controls.top;
      }),'the last zoomed row can scroll clear of the floating controls');
      await page.setViewportSize(originalSize);
    }
    await page.locator('[data-map-fit]').click();
    await page.locator('[data-map-workspace="/preview/project"] > span').click();
    await page.locator('[data-map-back]').waitFor();
    assert.equal(await page.locator('[data-map-workspace]').count(),0);
    assert.equal(await nodes.count(),6,'workspace focus excludes other workspaces');
    assert.match(await nodes.first().innerText(),/./,'focus reveals names');
    assert.equal(await edges.count(),4,'single-workspace view keeps agent groupings');
    await page.locator('[data-map-agent="Claude"]').click();
    assert.equal(await activeEdge.getAttribute('data-map-edge'),'Claude');
    assert.equal(await page.locator('[data-map-node][data-map-dim]').count(),5);
    await page.locator('[data-map-agent="Claude"]').click();
    assert.equal(await activeEdge.count(),0);
    await page.locator('[data-map-back]').click();
    await page.locator('[data-import-search-toggle]').click();
    await page.locator('[data-import-field]').fill('压缩历史');
    await page.waitForFunction(()=>document.querySelectorAll('[data-map-cell]').length===1);
    await cells.first().press('Enter');
    await page.waitForFunction(()=>document.querySelectorAll('[data-map-node]').length===1);
    assert(await nodes.first().evaluate(el=>el===document.activeElement),'keyboard focus transfers to the session');
    assert.equal(await page.locator('[data-map-node*="packed-history"]').count(),1);
    await nodes.first().press('Escape');
    assert(await cells.first().evaluate(el=>el===document.activeElement),'Escape restores focus to the count');
    await page.locator('[data-import-search-toggle]').click();
    await page.locator('[data-map-in]').click();
    await page.locator('[data-map-node*="generic-history"]').click();
    await review.getByText('智能体尚未提供只读历史接口',{exact:true}).waitFor();
    assert.equal(await page.locator('[data-chat-surface]:visible').count(),0);
    await review.locator('[data-import-preview-back]').click();
    await review.waitFor({state:'detached'});
    const dot=page.locator('[data-map-node*="original-a"]');
    await dot.click();
    await page.locator('[data-chat-surface]:visible').waitFor();
    assert.deepEqual((await tabs()).tabs,after,'map preview never opens a tab');
    assert.equal(await page.locator('[data-import-preview-sheet]:visible').count(),Number(width<760));
    assert.equal(await page.locator('[data-import-preview-panel]:visible').count(),Number(width>=760));
    assert.equal(await dot.getAttribute('aria-pressed'),'true');
    assert.equal(await edges.count(),4,'preview highlights one envelope while retaining context');
    assert.equal(await activeEdge.getAttribute('data-map-edge'),'Claude');
    assert.equal(await page.locator('[data-map-row][data-map-related]').getAttribute('data-map-row'),'/preview/project');
    assert.equal(await page.evaluate(()=>window.__importProbe.calls.some(c=>c.action.kind==='apply')),false,'preview never imports');
    await page.waitForTimeout(350);
    await page.screenshot({path:`${out}/${name}-map-preview.png`});
    if(width<760)await page.locator('.mobile-content-scrim-creation:visible').click({position:{x:2,y:2}});
    else if(width===1200){
      await page.locator('[data-map-column="Claude"]').click();
      await page.locator('[data-import-preview-panel]').waitFor({state:'detached'});
      assert.equal(await activeEdge.getAttribute('data-map-edge'),'Claude','column focus replaces the preview');
      await clickBlank();
    }else await page.locator('[data-import-preview-header] [data-import-preview-back]:not([inert])').click();
    await page.locator('[data-chat-surface]:visible').waitFor({state:'hidden'});
    assert.equal(await activeEdge.count(),0);
    await clickBlank();
    await cells.first().waitFor();
    assert.equal(await nodes.count(),0,'blank space restores the aggregate view');
    assert.equal(await edges.count(),0,'returning to counts removes the envelopes');
    await page.getByRole('radio',{name:'工作区',exact:true}).click();
    await firstImportRow.waitFor();
    // The glyph is an identity mark, while its parent row is the hit target.
    // Clicking the mark must bubble to the same preview action as clicking
    // the session title, so the mark never feels like a dead control.
    await page.locator('[data-import-page]:visible [data-import-row]').first().locator('[data-import-session-icon]').click();
    await page.locator('[data-chat-surface]:visible').waitFor();
    assert.equal(await page.locator('[data-import-review]:visible').count(),0,'un-imported previews do not render a session status dialog');
    assert.equal(await page.locator('[data-chat-box] [data-chat-readonly]:visible').count(),0,'un-imported previews do not render the imported-session composer state');
    assert.equal(await page.locator('[data-turn-index-favorites]:visible').count(),0,'import previews do not expose formal-session favorites');
    await page.locator('[data-import-preview-action] [data-import-confirm]:visible').waitFor();
    await page.evaluate(()=>Promise.all(document.querySelector('[data-mobile-content-sheet] [data-content-panel]')?.getAnimations().map(a=>a.finished.catch(()=>{}))??[]));
    await page.screenshot({path:`${out}/${name}-atlas.png`});
    // The only submission path is the preview itself. This page always
    // runs the isolated Lab fixture, including the apply operation.
    await page.locator('[data-import-preview-back]:not([inert])').click();
    await firstImportRow.locator('.session-import-entry-main').click();
    const bar=page.locator(width<760?'[data-import-preview-deck]':'[data-import-preview-header]');
    await bar.locator('[data-import-confirm]:enabled').waitFor();
    assert.equal(await page.locator('[data-import-confirm]').count(),1);
    assert.equal(await bar.locator('[data-import-preview-title]').innerText(),'项目讨论');
    await bar.locator('[data-import-confirm]').click();
    await bar.waitFor({state:'detached'});
    const applied=await page.evaluate(()=>window.__importProbe.calls.filter(c=>c.action.kind==='apply').map(c=>c.action.native_id));
    assert.deepEqual(applied,['original-a'],'import submits exactly the previewed session');
    // The unified Atlas tab intentionally has no legacy sidebar controls or
    // batch-selection path. The assertions above cover its tree, metadata,
    // preview and responsive shell. Do not fall through into the retired
    // sidebar contract below.
    assert.deepEqual(errors,[]);passed=true;await context.close();return{name,width,passed,errors};
  }
  const controls=await scope.evaluate(node=>[node.querySelector('[data-import-search-toggle]'),node.querySelector('[data-import-refresh]'),node.querySelector('[data-import-detect]'),node.querySelector('[data-import-machines]'),node.querySelector('[data-import-confirm]')].map(control=>control.getBoundingClientRect().height));
  assert(controls.every(height=>Math.abs(height-controls[0])<1),'search, machine/agent menus and Import share the same capsule height: '+controls);

  assert.equal(await scope.locator('[data-segment="workspace"][data-on="true"]').count()>0,true,'directory grouping is the default');
  assert.equal(await list.locator('[data-side-group]').count(),2);
  assert.equal(await scope.locator('[data-import-confirm]').textContent(),'导入 0');
  assert((await scope.locator('[data-import-detect]').textContent()).includes('所有智能体'));
  assert.equal(await scope.locator('[data-import-field]').count(),0,'list filter starts behind the search action');
  await scope.locator('[data-import-detect]').click();
  const detected=await page.locator('[data-import-detected-agent]').count();assert.equal(detected,4);assert((await page.locator('[data-import-agent-count]').textContent()).includes(String(detected)),'count and detected-agent disclosure share the same source');
  assert.equal(await page.getByRole('menuitem',{name:'重新识别',exact:true}).count(),0,'refresh lives beside arrangement, outside the agent menu');
  assert.equal(await page.locator('[data-import-all-agents]').count(),1,'one menu owns both All and detected-agent choices');
  await page.locator('[data-import-detected-agent="claude-acp"]').click();assert.equal(await rows.count(),2);
  await scope.locator('[data-import-detect]').click();await page.locator('[data-import-all-agents]').click();
  await segment('recent').click();assert.equal(await list.locator('[data-side-group]').count(),0,'recent mode has no collapse headings');
  await scope.locator('[data-import-search-toggle]').click();const find=scope.getByRole('searchbox');assert.equal(await find.getAttribute('type'),'search');assert.equal(await scope.locator('[data-path-browse]').count(),0,'import search filters rows and is not a path picker');await find.fill('/preview/other');assert.equal(await rows.count(),1,'search matches complete directories');
  await find.fill('项目讨论');assert.equal(await rows.count(),2,'same titles remain distinct');
  await page.waitForFunction(()=>[...document.querySelectorAll('[data-import-message]')].some(el=>el.textContent.includes('撤销和重做')));
  await page.screenshot({path:`${out}/${name}-recent.png`});
  const admitted=()=>page.evaluate(()=>window.__importProbe.calls.filter(call=>['observe','apply'].includes(call.action.kind)).length);
  const admissionBefore=await admitted();
  await row('original-a').locator('[data-side-open]').click();await page.locator('[data-import-preview]').getByText('撤销和重做的浏览器测试已通过。',{exact:true}).waitFor();
  const previewId='new-tab:import-preview';assert.equal((await tabs()).active,previewId);
  await page.locator('[data-chat-readonly]:visible').waitFor();
  assert.equal(await page.locator('[data-import-preview] [data-chat-input]').count(),0,'preview cannot send messages');
  assert.equal(await admitted(),admissionBefore,'preview does not import or take control');
  await page.screenshot({path:`${out}/${name}-preview.png`});
  await back();
  assert.equal(await find.inputValue(),'项目讨论');
  await row('original-b').locator('[data-side-open]').click();await page.locator('[data-import-preview]').getByText('准备整理另一个项目的目录。',{exact:true}).waitFor();
  assert.equal((await tabs()).tabs.filter(id=>id===previewId).length,1,'another source reuses the single ephemeral preview');await back();
  await row('original-a').locator('[data-import-select]').click();await row('original-b').locator('[data-import-select]').click();
  await find.fill('');await scope.locator('[data-import-search-toggle]').click();await segment('workspace').click();assert.equal(await scope.locator('[data-import-confirm]').textContent(),'导入 2','selection survives filtering and arrangement changes');
  await scope.locator('[data-import-confirm]').click();await page.waitForFunction(()=>window.__importProbe.replies.filter(reply=>reply.body.action.kind==='apply').length===2);
  await scope.getByText('已导入 2 个会话',{exact:true}).waitFor();assert(await scope.locator('[data-import-confirm]').isDisabled());
  assert(!(await tabs()).tabs.includes(previewId),'returning to the creation flow closes the ephemeral preview tab');
  assert.equal(await list.locator('[data-side-group]').first().getAttribute('data-group'),'/preview/project');
  assert((await rows.last().getAttribute('data-import-row')).includes('original-b'),'fully imported directory follows the mixed directory');
  await pendingFirst();await segment('recent').click();await pendingFirst();await segment('workspace').click();
  assert(await row('external-running').locator('[data-import-select]').isDisabled(),'external writers remain preview-only');
  await row('external-running').locator('[data-side-open]').click();await page.locator('[data-import-preview]').waitFor();await back();
  await segment('recent').click();await pendingFirst();
  const reads=await page.evaluate(()=>window.__importProbe.replies.filter(reply=>reply.body.action.kind==='read').length);
  await scope.locator('[data-import-refresh]').click();await page.waitForFunction(n=>window.__importProbe.replies.filter(reply=>reply.body.action.kind==='read').length>n,reads);
  // Reading the cached catalog precedes the per-agent checks.
  await scope.locator('[data-import-refresh]:enabled:not([aria-busy="true"])').waitFor();
  assert.equal(await scope.locator('details').count(),0,'the three-row header opens directly onto the session list');
  assert.equal(await row('external-running').getAttribute('data-import-intent'),'preview','read capability never becomes a saved observation');
  assert.equal((await page.evaluate(()=>window.__importProbe.calls)).filter(call=>call.action.kind==='observe'||call.action.kind==='apply'&&call.action.intent==='fork').length,0,'import has no silent readonly admission or fork');
  await segment('workspace').click();
  // An unreadable source still has actionable information in the review seat.
  const unavailable=row('dsh-history');
  assert(await unavailable.locator('[data-import-select]').isDisabled(),'unsupported source cannot be selected for import');
  const dshPreviews=()=>page.evaluate(()=>window.__importProbe.calls.filter(call=>call.action.kind==='preview'&&call.action.native_id==='dsh-history').length);
  const beforeUnavailableReads=await dshPreviews();assert.equal(beforeUnavailableReads,0,'unsupported rows never read eagerly');
  await unavailable.locator('[data-side-open]').click();
  assert.equal(await dshPreviews(),beforeUnavailableReads,'known unsupported source never starts a speculative preview');
  await page.locator('[data-import-review]').getByText('智能体尚未提供只读历史接口',{exact:true}).waitFor();await back();
  assert(await list.isVisible(),'the capability limitation remains visible in the source list');
  await scope.locator('[data-import-machines]').click();const machines=await page.locator('[data-import-machine]').evaluateAll(nodes=>nodes.map(el=>el.dataset.importMachine));assert(machines.length>0);const home=machines[0];
  await page.locator(`[data-import-machine="${home}"]`).click();
  if(width>=1200){
   await page.evaluate(home=>{window.__importProbe.offline=home;window.dispatchEvent(new Event('focus'));},home);
   await page.waitForFunction(()=>document.querySelector('[data-import-page] [data-empty], [data-import-sidebar] [data-empty]')?.textContent.includes('离线'),{},{timeout:20000});
   assert.equal(await rows.count(),0,'offline source does not show cached discovery rows');assert(await scope.locator('[data-import-confirm]').isDisabled());
   await page.evaluate(()=>{window.__importProbe.offline=null;window.dispatchEvent(new Event('focus'));});await rows.first().waitFor({timeout:20000});
  }
  await page.evaluate(home=>{window.__importProbe.longHome=home;},home);await scope.locator('[data-import-refresh]').click();await list.getByText('History 0',{exact:true}).waitFor();
  assert(await rows.count()<80,'canonical SideList windows the long source');
  const viewport=list.locator('.lg-scroll-view');await viewport.evaluate(node=>{node.scrollTop=node.scrollHeight;});await list.getByText('History 1999',{exact:true}).waitFor();
  const materials=await scope.evaluate(el=>[...el.querySelectorAll('.lg-input,.lg-button[data-khor-button]:not([data-variant=filled]),[data-glass-circle],.lg-tab-bar-glass')].map(node=>({blur:getComputedStyle(node).backdropFilter,glass:getComputedStyle(node).getPropertyValue('--lg-glass').trim(),expected:getComputedStyle(node).getPropertyValue('--glass-control-medium-fill').trim()})));
  assert(materials.length>=3);assert(materials.every(item=>item.blur.includes('blur(6px)')&&item.glass===item.expected),'standalone header controls retain the same frost as the workspace branch pill');
  await page.waitForTimeout(450);
  const bounds=await scope.boundingBox();
  assert(bounds&&bounds.x>=0&&bounds.x+bounds.width<=width+1,'three-row header stays inside the viewport');
  await page.screenshot({path:`${out}/${name}-long.png`});
  await scope.getByRole('button',{name:'返回',exact:true}).click();await list.waitFor({state:'detached'});assert.equal((await tabs()).tabs.filter(id=>id===previewId).length,0);
  assert.deepEqual(errors,[]);passed=true;
 }catch(error){await page.screenshot({path:`${out}/${name}-failed.png`});errors.push(error.stack??error.message);console.error(width,error.message);}
 await context.close();
 return{name,width,passed,errors};
}

/** Watching is a connection role: same conversation chrome, no composer and
 * no execution-changing request, even while the source reports a live writer. */
export async function checkSessionWatch(browser,{port,report,engine,width,theme}){
 const name=`session-watch-${engine}-${width}-${theme}`,context=await browser.newContext({viewport:{width,height:900},isMobile:width<500,hasTouch:width<500}),page=await context.newPage(),errors=[];
 page.setDefaultTimeout(15000);page.on('pageerror',error=>errors.push(String(error)));
 try{
  const environment=JSON.stringify({platform:width<500?'ios':'desktop',theme,material:'frost',opacity:20,keyboard:0,safeTop:0,safeBottom:0,background:theme});
  await page.goto(`http://127.0.0.1:${port}/app/?scene=list&machines=3&data=fixture&environment=${encodeURIComponent(environment)}`);
  await page.locator('html[data-lab-source="fixture"]').waitFor();
  assert.equal(await page.locator('html').getAttribute('data-lab-source'),'fixture');
  await page.locator('[data-pane-new]:visible').first().click();await page.locator('[data-new-item="import"]:visible').click();
  const list=page.locator('[data-import-sidebar]'),row=list.locator('[data-import-row*="legacy-readonly"]').first();await row.waitFor();
  assert.equal(await row.getAttribute('data-import-intent'),'open');assert(await row.locator('[data-import-select]').isDisabled());
  await row.locator('[data-side-open]').click();
  await page.locator('[data-chat-scroll]:visible').filter({hasText:'正在检查后台任务的执行结果。'}).waitFor();
  if(width<500)assert.equal(await page.locator('[data-session-header]:visible').count(),1,'Readonly GUI uses the ordinary conversation header');
  assert.equal(await page.locator('[data-chat-input]:visible,[data-chat-send]:visible').count(),0);
  assert.equal(await page.locator('[data-chat-box] [data-readonly-note]:visible').count(),1,'The observation explanation lives in the shared composer');
  assert.equal(await page.locator('[data-chat-box] [data-chat-readonly]:visible').count(),1,'Read-only status uses the same input surface');
  assert.equal(await page.locator('[data-chat-scroll] [data-readonly-note]').count(),0,'Status never becomes transcript content');
  const measure=await page.locator('[data-chat-box]:visible').evaluate(box=>({box:box.clientWidth,text:box.querySelector('[data-chat-readonly]').getBoundingClientRect().width}));
  assert(measure.text>measure.box*.7,'Readonly text keeps the reading width instead of falling into the attachment grid slot');
  await page.waitForFunction(async()=>{const calls=await(await fetch('/api/__ai_preview/import-calls',{method:'POST',body:'{}'})).json();return calls.some(call=>call.action.kind==='follow');});
  const calls=await page.evaluate(async()=>await(await fetch('/api/__ai_preview/import-calls',{method:'POST',body:'{}'})).json());
  assert.equal(calls.filter(call=>call.action.kind==='observe').length,0);assert.equal(calls.filter(call=>call.action.kind==='apply').length,0);
  const tabs=await page.evaluate(()=>JSON.parse(localStorage.getItem('khor.sessions.tabs')));assert(tabs.active.startsWith('observe/lab-watch-'));
  await page.screenshot({path:path.join(report,name+'.png')});
 }catch(error){errors.push(String(error));await page.screenshot({path:path.join(report,name+'-failure.png')}).catch(()=>{});}
 finally{await context.close();}
 return {name,errors};
}

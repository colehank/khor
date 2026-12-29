import assert from 'node:assert/strict';
import {chromium} from 'playwright-core';

// A short viewport exercises the real scrolling surface with the small Lab
// catalog. Keep both native scrolling and the tree's own disclosure controls.
async function checkWorkspacePin(page){
  const size=page.viewportSize(),scroll=page.locator('[data-import-scroll]');
  const header=page.locator('.session-import-workspace-head').first();
  await page.setViewportSize({...size,height:480});
  const scrollInside=()=>scroll.evaluate(view=>{
    const head=view.querySelector('.session-import-workspace-head');
    view.scrollTop=head.getBoundingClientRect().height*2;
  });
  const atTop=()=>header.evaluate(head=>{
    const view=head.closest('[data-import-scroll]'),bounds=head.getBoundingClientRect();
    return Math.abs(bounds.top-view.getBoundingClientRect().top)<1&&
      head.contains(document.elementFromPoint(bounds.left+bounds.width/2,bounds.top+bounds.height/2));
  });
  await scrollInside();
  assert(await scroll.evaluate(view=>view.scrollTop>0),'workspace fixture actually scrolls');
  assert(await atTop(),'expanded workspace stays visible and receives pointer events');
  const surface=await header.evaluate(head=>getComputedStyle(head).backgroundColor);
  await header.hover();
  assert.equal(await header.evaluate(head=>getComputedStyle(head).backgroundColor),surface,'hover preserves the sticky background');
  await header.focus();
  await page.keyboard.press('ArrowDown');
  const first=page.locator('[data-import-row] [role="treeitem"]').first();
  assert(await first.evaluate(row=>document.activeElement===row&&row.getBoundingClientRect().top>=
    row.closest('section').querySelector('.session-import-workspace-head').getBoundingClientRect().bottom-1),'focused child clears the pinned workspace');
  const archive=page.locator('.session-import-archive-head').first();
  await archive.click();
  await page.locator('.session-import-archive-rows').first().waitFor();
  assert(await atTop(),'opening archived sessions keeps their workspace pinned');
  await archive.click();
  assert(await atTop(),'closing archived sessions keeps their workspace pinned');
  await scrollInside();
  await header.click();
  assert.equal(await header.getAttribute('aria-expanded'),'false');
  // A short collapsed catalog may fit entirely in the viewport, restoring
  // its natural top inset. A long one must stay pinned at its prior offset.
  assert(await header.evaluate(head=>{
    const view=head.closest('[data-import-scroll]'),offset=head.getBoundingClientRect().top-view.getBoundingClientRect().top;
    return offset>=-1&&(offset<1||view.scrollHeight===view.clientHeight);
  }),'collapsing the pinned root never skips to a later workspace');
  assert.equal(await page.locator('[role="tree"] [role="treeitem"][tabindex="0"]').count(),1,'a collapsed tree still has a keyboard entry point');
  await header.click();
  await header.locator('..').locator('[data-import-row]').first().waitFor();
  await scroll.evaluate(view=>{view.scrollTop=0;});
  await page.setViewportSize(size);
  // The remounted session rows use content-visibility:auto.
  await page.evaluate(()=>new Promise(done=>requestAnimationFrame(()=>requestAnimationFrame(()=>done()))));
}

// Test the form inside its actual tab. A choice never starts a session.
async function checkLaunchPicker(page,mobile){
  const form=page.locator('[data-new-session-launch]'),trigger=form.locator('[data-launch-trigger]');
  const menu=page.locator('[data-launch-options]');
  const selected=()=>form.getAttribute('data-selected');
  const open=async()=>{
    await trigger.click();
    await menu.waitFor();
    await page.locator('[data-launch-popover]').waitFor();
  };
  const choose=async id=>{
    await open();
    await menu.locator(`[data-choice-option="${id}"]`).click();
    await menu.waitFor({state:'hidden'});
    assert.equal(await selected(),id);
  };
  const writes=()=>page.evaluate(async()=>(await(await fetch('/api/__ai_preview/new-session-calls',{method:'POST',body:'{}'})).json()).length);
  const before=await writes();
  await page.locator('[data-new-session-launch][data-selected="agent:claude"]').waitFor();
  assert.equal(await form.locator('[data-brand-variant="color"]').count(),0,'launch picker keeps monochrome marks');
  assert.equal(await page.locator('[data-new-session-form-switch]').count(),0);
  const toggle=mode=>form.locator(`[data-launch-switch="${mode}"]`);
  const assertMode=async mode=>assert.equal(await toggle(mode).getAttribute('aria-pressed'),'true');
  const fields=await page.locator('[data-new-session-form] .lg-input').evaluateAll(nodes=>nodes.slice(0,3).map(node=>{
    const rect=node.getBoundingClientRect(),style=getComputedStyle(node);
    return {left:rect.left,width:rect.width,height:rect.height,radius:style.borderRadius,
      background:style.backgroundColor,shadow:style.boxShadow,font:getComputedStyle(node.querySelector('input,textarea')).fontSize};
  }));
  assert.equal(fields.length,3);
  assert.deepEqual(fields[1],fields[0],'launch and directory share the same input surface and type size');
  assert.deepEqual(fields[1],fields[2],'launch and name share the same input surface and type size');
  const name=page.locator('[data-new-session-name]');
  const hint=()=>name.getAttribute('placeholder');
  assert.match(await hint(),/ · Claude$/);
  const guiName=await hint();
  assert.equal(await trigger.inputValue(),'Claude');
  await assertMode('GUI');
  await open();
  const claude=menu.locator('[data-launch-agent="agent:claude"]');
  assert.equal(await claude.count(),1);
  assert.equal(await claude.locator('[data-launch-mode]').count(),2);
  const centers=locator=>locator.evaluateAll(nodes=>nodes.map(node=>{
    const rect=node.getBoundingClientRect();
    return rect.x+rect.width/2;
  }));
  const inline=await centers(form.locator('[data-launch-switch]'));
  const matrix=await centers(claude.locator('[data-launch-mode]'));
  assert(inline.every((x,i)=>Math.abs(matrix[i]-x)<1),'mode controls line up with their recommendation columns');
  assert.equal(await claude.locator('[aria-pressed=true]').innerText(),'GUI');
  assert.equal(await menu.locator('[data-launch-agent="khor"] [data-launch-mode]').count(),1);
  assert(await menu.evaluate(node=>node.scrollWidth<=node.clientWidth));
  if(mobile)assert(await menu.locator('button').evaluateAll(nodes=>nodes.every(node=>node.getBoundingClientRect().height>=44)));
  await page.keyboard.press('Escape');
  await menu.waitFor({state:'hidden'});
  assert.equal(await selected(),'agent:claude');
  await toggle('TUI').click();
  assert.equal(await selected(),'term:claude');
  await toggle('GUI').click();
  assert.equal(await selected(),'agent:claude');
  await open();
  assert(await trigger.evaluate(node=>document.activeElement===node));
  await page.keyboard.type('cod');
  assert.equal(await trigger.inputValue(),'cod');
  assert.equal(await menu.locator('[data-launch-agent]').count(),1);
  assert.equal(await menu.locator('[data-launch-mode]').count(),2);
  assert(await page.locator('[data-new-session-create]').isDisabled());
  await trigger.press('Escape');
  await menu.waitFor({state:'hidden'});
  assert.equal(await trigger.inputValue(),'Claude');
  await trigger.fill('cod');
  await trigger.dispatchEvent('keydown',{key:'Enter',isComposing:true,keyCode:229});
  assert.equal(await selected(),'agent:claude','IME confirmation must not choose a launch');
  await toggle('TUI').click();
  assert.equal(await selected(),'term:codex');
  await trigger.fill('cla');
  await trigger.press('Enter');
  await menu.waitFor({state:'hidden'});
  assert.equal(await selected(),'agent:claude');
  await open();
  await trigger.press('ArrowDown');
  const active=await trigger.getAttribute('aria-activedescendant');
  assert(await trigger.evaluate((node,id)=>!!id&&!!node.ownerDocument.getElementById(id),active));
  await trigger.press('Escape');
  await choose('khor');
  assert(await toggle('TUI').isDisabled());
  await trigger.fill('echo hello');
  assert(await toggle('GUI').isDisabled());
  await trigger.press('Enter');
  assert.equal(await selected(),'command');
  assert.equal(await trigger.inputValue(),'echo hello');
  assert.match(await hint(),/ · echo$/);
  await choose('term:claude');
  assert.equal(await hint(),guiName,'the same agent starts with the same name in either mode');
  await name.fill('shell');
  await assertMode('TUI');
  assert.equal(await page.locator('[data-acp-setup]').count(),0);
  await choose('agent:codex');
  assert.equal(await name.inputValue(),'shell','switching agents preserves the explicit title');
  await name.fill('');
  assert.match(await hint(),/ · Codex$/);
  await open();
  await claude.locator('[data-launch-name]').click();
  await menu.waitFor({state:'hidden'});
  assert.equal(await selected(),'term:claude','the agent name restores its own recent mode');
  await choose('command');
  const command=form.locator('[data-launch-command]');
  assert(await page.locator('[data-new-session-create]').isDisabled());
  await command.click();
  await command.fill('codex');
  assert.equal(await selected(),'command');
  assert.equal(await command.inputValue(),'codex');
  assert(await page.locator('[data-new-session-create]').isEnabled());
  await choose('shell');
  assert.equal(await command.count(),0);
  await choose('agent:claude');
  assert.equal(await writes(),before,'choosing and dismissing never creates');
}

const base=process.env.CREATION_BASE??'http://127.0.0.1:25001/?theme=dark&scene=atlas&items=5';

// Drive the real shell and fixture transport, including the SDK touch gesture.
async function checkQuickImport(page,mobile){
  const draft='new-tab:create';
  const plus=page.getByRole('button',{name:'新会话',exact:true}).filter({visible:true}).first();
  const row=id=>page.locator('[data-import-row*="'+id+'"] .session-import-entry-main');
  const action=mode=>page.locator('[data-quick-import="'+mode+'"]:visible');
  const radio=name=>page.getByRole('radio',{name,exact:true}).first();
  const state=()=>page.evaluate(()=>JSON.parse(localStorage.getItem('khor.sessions.tabs')));
  const before=async()=>{
    await plus.click();
    await page.locator('[data-session-creation-tab]').waitFor();
  };
  const finish=async prefix=>{
    await page.locator('[data-session-creation-tab]').waitFor({state:'detached'});
    await page.waitForFunction(prefix=>{
      const current=JSON.parse(localStorage.getItem('khor.sessions.tabs'));
      return current.active?.startsWith(prefix)&&!current.tabs.includes('new-tab:create');
    },prefix);
    return state();
  };
  const hold=async entry=>{
    await entry.scrollIntoViewIfNeeded();
    const box=await entry.boundingBox(),touch=await page.context().newCDPSession(page);
    try{
      await touch.send('Input.dispatchTouchEvent',{type:'touchStart',touchPoints:[{x:box.x+box.width/2,y:box.y+box.height/2}]});
      await action('GUI').waitFor();
      await touch.send('Input.dispatchTouchEvent',{type:'touchEnd',touchPoints:[]});
    }finally{await touch.detach();}
  };
  // Delay just the receipt. The fixture lives in page fetch, before routing.
  const pauseReceipt=()=>page.evaluate(()=>{
    const original=window.fetch;
    window.fetch=async (input,init)=>{
      const request=new Request(input,init);
      if(new URL(request.url).pathname==='/api/session_import'&&(await request.clone().json()).action.kind==='apply_terminal'){
        window.fetch=original;
        return new Promise(resolve=>{
          window.completeQuick=ok=>{
            delete window.completeQuick;
            resolve(ok?original(input,init):Response.json('Session import refused: identity_conflict',{status:400}));
          };
        });
      }
      return original(input,init);
    };
  });
  await page.goto(base);
  await before();
  if(mobile){
    await radio('导入').click();
    await page.locator('.session-import-workspace-head').first().waitFor();
    await radio('时间').click();
    await hold(row('original-a'));
    assert.equal(await page.locator('[data-import-preview-sheet]').count(),0);
    await pauseReceipt();
    await action('TUI').tap();
    await page.waitForFunction(()=>!!window.completeQuick);
    await page.locator('[data-pill-progress]:visible,[data-deck-strip-loading]:visible').first().waitFor();
    await page.evaluate(()=>window.completeQuick(true));
    const {active,tabs}=await finish('tui/');
    assert.deepEqual(tabs,[active]);
    await page.locator('[data-terminal]:visible').first().waitFor();
    assert.equal(await page.locator('[data-import-preview-sheet]').count(),0);
    return;
  }
  await page.locator('[data-new-session-create]:enabled').click();
  const created=await finish('gui/');
  assert.deepEqual(created.tabs,[created.active]);
  await page.locator('[data-pane-new]:visible').first().click();
  await radio('导入').click();
  await page.locator('.session-import-workspace-head').first().click();
  await page.locator('[data-side-row]').filter({hasText:'AI Elements · 组件总览'}).first().click();
  await page.locator('[data-tab-open="new-tab:create"]:visible').click();
  await row('original-a').waitFor();
  const original=await state();
  assert.equal(original.tabs.indexOf(draft),1);
  assert.equal(original.tabs.length,3);
  await row('external-running').click({button:'right'});
  assert.equal(await action('GUI').count(),0,'an occupied source has no quick actions');
  await row('generic-history').click({button:'right'});
  await action('GUI').waitFor();
  assert(await action('TUI').isDisabled(),'a missing terminal route is not an import option');
  await page.keyboard.press('Escape');
  await action('GUI').waitFor({state:'hidden'});
  assert.deepEqual(await state(),original);
  assert.equal(await page.locator('[data-import-preview-panel]').count(),0);
  await row('external-running').click();
  await page.locator('[data-import-preview-header] [data-import-confirm]:disabled').waitFor();
  assert.equal(await row('external-running').getAttribute('aria-description'),'其他宿主运行中');
  assert.equal(await row('external-running').locator('[data-icon="session-activity"],[data-import-existing],[class*="animate-pulse"]').count(),0);
  assert.equal(await page.locator('[data-import-preview-header] [data-import-confirm]').innerText(),'运行中');
  await row('original-a').click({button:'right'});
  await action('GUI').click();
  const imported=await finish('observe/');
  assert.deepEqual(imported.tabs,[created.active,imported.active,original.tabs[2]],'the chosen row replaces only the middle draft tab');
  await page.locator('[data-chat-surface]:visible').first().waitFor();
  assert.equal(await page.locator('[data-import-preview-panel]').count(),0);
  const calls=await page.evaluate(async()=>await(await fetch('/api/__ai_preview/import-calls',{method:'POST',body:'{}'})).json());
  assert.deepEqual(calls.filter(c=>c.action.kind.startsWith('apply')).map(c=>c.action.native_id),['original-a']);
  await page.locator('[data-pane-new]:visible').first().click();
  await radio('导入').click();
  await page.locator('.session-import-workspace-head').first().click();
  const existing=row('original-a').locator('.session-import-entry-state > [data-import-existing]');
  const checkLabel=async()=>{
    await existing.scrollIntoViewIfNeeded();
    await page.waitForFunction(()=>{
      const row=document.querySelector('[data-import-row*="original-a"] .session-import-entry-main');
      const label=row?.querySelector('.session-import-entry-state > [data-import-existing]');
      return label?.innerText==='已导入'&&Math.abs(row.getBoundingClientRect().right-label.getBoundingClientRect().right)<1;
    },undefined,{timeout:4000});
  };
  await checkLabel();
  assert.equal(await row('original-a').locator('[data-icon="session-activity"],[data-import-updated],[data-import-existing] svg').count(),0);
  assert(await row('original-a').locator('[data-import-stats]').isVisible());
  assert.equal(await page.getByText(/旧版只读/).count(),0);
  await radio('时间').click();
  await checkLabel();
  assert.equal(await row('original-b').locator('[data-import-existing]').count(),0,'same title in another directory is a different source');
  await row('original-a').click({button:'right'});
  assert.equal(await action('GUI').count()+await action('TUI').count(),0,'managed rows cannot be quick-imported again');
  await row('original-a').click();
  await page.locator('[data-import-preview-header] [data-import-existing]').filter({hasText:'已导入'}).waitFor();
  assert.equal(await page.locator('[data-import-confirm]:enabled').innerText(),'打开');
  assert.equal(await page.locator('[data-import-mode-menu],[data-import-split]').count(),0);
  await page.locator('[data-import-confirm]:enabled').click();
  assert.deepEqual(await finish('observe/'),imported,'opening an existing session focuses its original tab exactly once');

  await page.reload();
  await page.locator('[data-pane-new]:visible').first().click();
  await radio('导入').click();
  await page.locator('.session-import-workspace-head').first().click();
  await existing.waitFor();
  await row('original-a').click();
  await page.locator('[data-import-confirm]:enabled').click();
  assert.equal((await finish('observe/')).active,imported.active);
  assert.equal(await page.locator('[data-side-row^="observe/"]').filter({hasText:'项目讨论'}).count(),1);
  await page.locator('[data-chat-surface]:visible').first().waitFor();
  // Start the independent TUI test with a fresh simulated machine.
  await page.evaluate(()=>localStorage.removeItem('khor.lab.identity'));
  await page.goto(base);
  await before();
  await radio('导入').click();
  await page.locator('.session-import-workspace-head').first().waitFor();
  await radio('图').click();
  await page.locator('[data-map-cell*="Claude"]').first().click();
  const node=page.locator('[data-map-node*="original-a"]');
  await node.click({button:'right'});
  await action('TUI').waitFor();
  assert.equal(await page.locator('[data-import-preview-panel]').count(),0);
  const beforeFailure=await state();
  await pauseReceipt();
  await action('TUI').click();
  await page.locator('[data-tab="new-tab:create"] [data-tab-progress]').waitFor();
  await page.waitForFunction(()=>!!window.completeQuick);
  assert.deepEqual(await state(),beforeFailure);
  await page.evaluate(()=>window.completeQuick(false));
  await page.locator('[data-import-error]').waitFor();
  assert.deepEqual(await state(),beforeFailure,'a failed import retains the draft and selected graph');
  await node.click({button:'right'});
  await pauseReceipt();
  await action('TUI').click();
  await page.waitForFunction(()=>!!window.completeQuick);
  await page.locator('[data-side-row]').filter({hasText:'AI Elements · 组件总览'}).first().click();
  const other=await state();
  assert.notEqual(other.active,draft);
  await page.evaluate(()=>window.completeQuick(true));
  await page.waitForFunction(()=>JSON.parse(localStorage.getItem('khor.sessions.tabs')).tabs.some(id=>id.startsWith('tui/')));
  const done=await state();
  assert.equal(done.active,other.active,'the receipt does not steal focus after the user switched tabs');
  assert.equal(done.tabs.findIndex(id=>id.startsWith('tui/')),other.tabs.indexOf(draft));
  assert(!done.tabs.includes(draft));
  await page.locator('[data-tab-open^="tui/"]:visible').click();
  await page.locator('[data-terminal]:visible').first().waitFor();
}

async function checkImportSwitch(page){
  const showImport=async()=>{
    await page.locator('[data-pane-new]:visible').first().click();
    await page.getByRole('radio',{name:'导入',exact:true}).first().click();
    const root=page.locator('.session-import-workspace-head').first();
    await root.waitFor();
    if(!await entry('original-a').count())await root.click();
  };
  const entry=id=>page.locator(`[data-import-row*="${id}"] .session-import-entry-main`);
  const menu=page.locator('[data-import-mode-menu]:enabled');
  const confirm=page.locator('[data-session-switch-confirm]:enabled');
  const gui=page.locator('[data-side-row^="observe/"]').filter({hasText:'项目讨论'});
  const tui=page.locator('[data-side-row^="tui/"]').filter({hasText:'项目讨论'});
  await page.goto(base);
  await showImport();
  await entry('generic-history').click();
  await page.locator('[data-import-mode="GUI"]:enabled').waitFor();
  assert.equal(await page.locator('[data-chat-surface]:visible').count(),0,'resume can be supported without a preview reader');
  await page.locator('.session-import-workspace-head').nth(1).click();
  await entry('original-b').click();
  await menu.click();
  await page.locator('[data-import-mode-setup="TUI"]').click();
  const setup=page.locator('[data-import-setup="TUI"]');
  await setup.waitFor();
  await setup.getByText('关闭',{exact:true}).click();
  await setup.waitFor({state:'hidden'});
  assert.equal(await gui.count(),0,'setup must not import anything');
  await entry('original-a').click();
  await page.locator('[data-import-mode="GUI"]:enabled').click();
  await gui.waitFor();
  await gui.click({button:'right'});
  await page.getByText('切换到 TUI',{exact:true}).first().click();
  await confirm.waitFor();
  const dialog=page.locator('[data-session-switch]');
  await dialog.getByText('取消',{exact:true}).click();
  await dialog.waitFor({state:'hidden'});
  assert(await gui.isVisible()&&!await tui.count(),'cancel leaves GUI running');
  await showImport();
  await entry('original-a').click();
  await page.locator('[data-import-open]:enabled').click();
  await gui.click({button:'right'});
  await page.getByText('切换到 TUI',{exact:true}).first().click();
  await confirm.click();
  await tui.waitFor();
  await gui.waitFor({state:'hidden'});
  await showImport();
  await entry('original-a').locator('.session-import-entry-state > [data-import-existing]').waitFor();
  await page.getByRole('radio',{name:'图',exact:true}).click();
  await page.locator('[data-map-cell*="Claude"]').first().click();
  const node=page.locator('[data-map-node*="original-a"]');
  await node.locator('[data-import-existing] > svg').waitFor();
  assert.equal(await node.locator('[data-icon="session-activity"],[class*="animate-pulse"]').count(),0);
  assert.equal(await node.locator('[data-import-existing]').innerText(),'');
  await page.getByRole('radio',{name:'工作区',exact:true}).click();
  if(!await entry('original-a').count())await page.locator('.session-import-workspace-head').first().click();
  await entry('original-a').click();
  await page.setViewportSize({width:320,height:850});
  await page.locator('[data-import-preview-deck] [data-import-existing]').filter({hasText:'已导入'}).waitFor();
  assert.equal(await page.locator('[data-import-preview-deck] [data-import-confirm]').innerText(),'打开');
  assert(await page.locator('[data-import-preview-pill] [data-import-existing]').evaluate(mark=>{
    const pill=mark.closest('[data-import-preview-pill]').getBoundingClientRect(),bounds=mark.getBoundingClientRect();
    return bounds.left>=pill.left&&bounds.right<=pill.right&&bounds.top>=pill.top&&bounds.bottom<=pill.bottom;
  }),'the status fits inside the narrow preview pill');
  assert.equal(await page.locator('[data-import-preview-deck] [data-import-mode-menu]').count(),0);
  await page.locator('[data-import-preview-deck] [data-import-open]').click();
  await page.setViewportSize({width:1280,height:850});
  await tui.click({button:'right'});
  await page.getByText('切换到 GUI',{exact:true}).first().click();
  await confirm.click();
  await dialog.waitFor({state:'hidden'});
  await gui.waitFor();
  assert.equal(await tui.count(),0,'returning to GUI retires the TUI row');
}
async function checkImportRecovery(page,mobile){
  const row=id=>page.locator('[data-import-row*="'+id+'"] .session-import-entry-main');
  const review=page.locator(mobile?'[data-import-preview-sheet]':'[data-import-preview-panel]');
  const calls=()=>page.evaluate(async()=>await(await fetch('/api/__ai_preview/import-calls',{method:'POST',body:'{}'})).json());
  const finished=prefix=>page.waitForFunction(prefix=>{
    const state=JSON.parse(localStorage.getItem('khor.sessions.tabs'));
    return state.active?.startsWith(prefix)&&!state.tabs.includes('new-tab:create');
  },prefix);
  await page.goto(base+'&tab=import&missing-directory=1');
  await page.locator('.session-import-workspace-head').first().click();
  if(!mobile){
    // The first check sees the writer. Age that one answer to exercise the
    // 60 s expiry without sleeping for a minute. Only the next check is idle.
    await page.evaluate(()=>{
      const original=window.fetch;
      let checks=0;
      window.fetch=async(input,init)=>{
        const request=new Request(input,init);
        if(!new URL(request.url).pathname.endsWith('/session_import'))return original(input,init);
        const {action}=await request.clone().json();
        const response=await original(input,init);
        if(action.kind!=='refresh'||action.agent!=='codex-acp')return response;
        const reply=await response.json();
        if(++checks===1)reply.value.agents.find(a=>a.agent===action.agent).at_ms=reply.value.at_ms-58_500;
        else Object.assign(reply.value.rows.find(r=>r.native_id==='external-running'),{execution:'ended',intent:'import',takeover:true});
        return Response.json(reply);
      };
    });
    await row('external-running').click();
    await review.locator('[data-import-confirm]:disabled').filter({hasText:'运行中'}).waitFor();
    await review.locator('[data-import-mode="GUI"]:enabled').waitFor({timeout:6000});
    assert.equal(await row('external-running').getAttribute('aria-description'),null);
    assert.equal((await calls()).filter(c=>c.action.kind==='refresh'&&c.action.agent==='codex-acp').length,2);
    assert.equal((await calls()).filter(c=>c.action.kind.startsWith('apply')).length,0);
    await row('terminal-only').click();
    await review.locator('[data-import-mode="TUI"]:enabled').click();
    await finished('tui/');
    const writes=(await calls()).filter(c=>c.action.kind.startsWith('apply'));
    assert.deepEqual(writes.map(c=>[c.action.kind,c.action.native_id,c.action.terminal_key]),[['apply_terminal','terminal-only','lab-terminal-only']]);
  }else{
    await page.locator('.session-import-workspace-head').nth(1).click();
    await row('original-b').click();
    await review.locator('[data-import-relocate]:enabled').click();
    const path=page.locator('input[data-dir-picker-path],[data-dir-picker-path] input');
    await path.fill('/preview/other');
    await page.locator('[data-dir-picker-take]').click();
    await page.locator('[data-dir-picker-refused]').waitFor();
    assert.equal((await calls()).filter(c=>c.action.kind.startsWith('apply')).length,0);
    await path.fill('/preview/replacement');
    await page.locator('[data-dir-picker-take]').click();
    await finished('observe/');
    const writes=(await calls()).filter(c=>c.action.kind.startsWith('apply'));
    assert.deepEqual(writes.map(c=>[c.action.kind,c.action.native_id,c.action.original,c.action.cwd]),
      [['apply_in_directory','original-b','/preview/other','/preview/replacement']]);
  }
}
const browser=await chromium.launch({channel:'chrome',headless:true});
const page=await browser.newPage({viewport:{width:1280,height:850}});
const errors=[];page.on('pageerror',error=>errors.push(error.message));
try{
  await page.goto(base);
  const plus=page.getByRole('button',{name:'新会话',exact:true}).filter({visible:true}).first();
  await plus.click();
  await page.locator('[data-session-creation-tab]').waitFor();
  assert.equal(await page.locator('[data-session-creation-tab]').count(),1,'plus opens one unified creation tab');
  assert.equal(await page.locator('[data-session-creation-header]').count(),1,'creation tab has one shared header');
  assert.equal(await page.locator('[data-session-creation-body]').evaluate(node=>getComputedStyle(node).overflow),'hidden','creation shell does not become a second scroll owner');
  assert.equal(await page.locator('[data-session-creation-body]').evaluate(node=>getComputedStyle(node).overscrollBehavior),'contain','creation shell contains scroll chaining');
  assert.equal(await page.locator('[data-session-bar]:visible').count(),0,'desktop creation does not render the narrow bottom session deck');
  assert.equal(await page.locator('[data-session-tabs]:visible').count(),1,'desktop creation uses the shared top session tab strip');
  assert.equal(await page.locator('[data-tab-open="new-tab:create"]:visible').count(),1,'desktop creation is the 新会话 tab');
  assert.equal(await page.locator('[data-new-item]').count(),0,'plus does not open a second new/import menu');

  assert.equal(await page.locator('[data-session-creation-header] :is([data-new-session-create],[data-import-confirm])').count(),0);
  assert.equal(await page.locator('[data-new-session-embedded-panel] [data-new-session-create]').count(),1,'create belongs to the form');
  await checkLaunchPicker(page,false);
  const machine=page.locator('[data-session-creation-header] [data-import-machines]');
  const selectedBefore=await machine.getAttribute('aria-label');
  await page.getByRole('radio',{name:'导入'}).click();
  await page.locator('[data-import-page]').waitFor();
  assert.equal(await page.locator('[data-session-creation-tab]').count(),1,'import stays inside the same tab');
  assert.equal(await page.locator('[data-session-creation-header]').count(),1,'import keeps the shared header');
  assert.equal(await page.locator('[data-import-controls]').count(),0,'import uses the Atlas body without legacy controls');
  assert.equal(await page.locator('[data-import-sidebar]').count(),0,'the old sidebar route is not mounted');
  await page.locator('.session-import-workspace').first().waitFor();
  assert(await page.locator('.session-import-directory').count()===1,'import uses the workspace directory surface');
  assert(await page.locator('.session-import-agent-icons [data-import-agent-icon]').count()>0,'workspace rows expose agent icons');
  await page.locator('[data-import-agent-icon] img[data-brand-mark="claude"]').first().evaluate(img=>img.decode());
  assert.match(await page.locator('.session-import-workspace-summary').first().innerText(),/个会话/,'workspace summary shows session count');
  assert.equal(await page.locator('.session-import-workspace-rows').count(),0,'workspaces start collapsed');
  await page.locator('.session-import-workspace-head').first().click();
  assert.equal(await page.locator('.session-import-workspace-rows').first().evaluate(node=>getComputedStyle(node).borderLeftStyle),'solid','Atlas keeps a light tree connector between the workspace root and sessions');
  await checkWorkspacePin(page);
  const firstSession=await page.locator('.session-import-entry-main').first().boundingBox();
  const root=await page.locator('.session-import-workspace-head').first().boundingBox();
  assert(firstSession&&root&&firstSession.x>root.x,'Atlas sessions are indented below the workspace root');
  const metadata=page.locator('[data-import-row*="original-a"] [data-import-stats]');
  await metadata.waitFor();
  assert.match(await metadata.innerText(),/条消息 · /,'session rows show message and size metadata');
  await page.locator('[data-import-row*="external-running"] [data-import-session-icon] img[data-brand-mark="codex"]').evaluate(img=>img.decode());
  assert.equal(await page.locator('[data-import-select]').count(),0,'Atlas rows keep import as an explicit preview action instead of an empty selection point');
  assert.equal(await page.locator('[role="tree"] [role="treeitem"][tabindex="0"]').count(),1,'Atlas tree exposes one roving keyboard tab stop');
  const importAction=page.locator('[data-import-confirm]:visible');
  assert.equal(await importAction.count(),0,'the preview button stays hidden until a preview opens');
  const firstTreeRow=page.locator('[data-import-row] [role="treeitem"]').first();
  await firstTreeRow.focus();await firstTreeRow.press('ArrowDown');
  assert.equal(await page.locator('[data-import-row] [role="treeitem"]').nth(1).evaluate(node=>node===document.activeElement),true,'tree rows support keyboard navigation');
  const firstRow=page.locator('[data-import-row*="external-running"] .session-import-entry-main');
  await firstRow.click();
  const bar=page.locator('[data-import-preview-header]');
  await bar.locator('[data-import-confirm]:disabled').waitFor();
  assert.equal(await bar.locator('[data-import-mode-menu]').count(),0,'unavailable sessions have no mode menu');
  const disabledImportBox=await importAction.boundingBox();
  assert(disabledImportBox&&disabledImportBox.width>=48&&disabledImportBox.height>=32,'disabled import keeps a full capsule');
  assert.match(await bar.locator('[data-import-preview-title]').innerText(),/其他宿主运行中的任务/);
  await bar.locator('[data-import-preview-back]').click();
  assert.equal(await importAction.count(),0,'return removes the preview action');
  const importable=page.locator('[data-import-row*="original-a"] .session-import-entry-main');
  if(!await importable.count())await page.locator('.session-import-archive-head').first().click();
  await importable.click();
  await bar.locator('[data-import-confirm]:enabled').waitFor();
  const modeMenu=bar.locator('[data-import-mode-menu]');
  await modeMenu.waitFor();
  assert.equal(await importAction.getAttribute('data-import-mode'),'GUI');
  await modeMenu.click();
  const guiOption=page.locator('[data-import-mode-option="GUI"]:visible');
  await guiOption.waitFor();
  assert.equal(await guiOption.getAttribute('aria-checked'),'true');
  await page.locator('[data-import-mode-option="TUI"]:visible').click();
  await bar.locator('[data-import-mode="TUI"]:enabled').waitFor();
  assert.match(await importAction.innerText(),/TUI/);
  assert.equal(await page.locator('[data-import-preview-panel]:visible').count(),1,'choosing a mode never submits');
  const enabledImportBox=await importAction.boundingBox();
  assert(enabledImportBox&&Math.abs(enabledImportBox.width-disabledImportBox.width)<1&&Math.abs(enabledImportBox.height-disabledImportBox.height)<1,'enabled and disabled import share the same geometry');
  assert.equal(await page.locator('[data-session-creation-tab]:visible').count(),1,'selecting a session keeps the unified creation tab');
  assert.equal(await page.locator('[data-session-screen]:visible').count(),1,'desktop selection uses the Khor session screen');
  assert.equal(await page.locator('[data-mobile-content-sheet]:visible').count(),0,'desktop selection uses a side preview instead of a bottom sheet');
  assert.equal(await page.locator('[data-session-bar]:visible').count(),0,'desktop selection keeps the bottom deck absent');
  // Preview admission is asynchronous.  The panel is intentionally absent
  // while no locator has been fetched, then appears once the read-only source
  // is real.
  await page.locator('[data-import-preview-panel]:visible').waitFor();
  assert.equal(await page.locator('[data-import-preview-panel]:visible').count(),1,'desktop selection expands the right preview panel');
  assert.equal(await page.locator('[data-import-preview-avatar]').count(),1,'preview header carries the session type avatar');
  await page.locator('[data-import-preview-avatar] img[data-brand-variant="color"]').evaluate(img=>img.decode());
  await page.locator('[data-chat-surface]:visible').waitFor();
  assert.equal(await page.locator('[data-import-peek]').count(),0,'selection does not create a second preview panel');
  assert.equal(await page.locator('[data-import-preview-bar]').count(),0,'preview does not add a second bar below the session bar');
  // Resizing may replace the preview surface, never the selection or tab.
  for(const width of [760,430,1280]){
    await page.setViewportSize({width,height:850});
    const surface=page.locator(width<760?'[data-import-preview-deck]':'[data-import-preview-header]');
    await surface.locator('[data-import-confirm]:enabled').waitFor();
    assert.equal(await importAction.getAttribute('data-import-mode'),'TUI','choice survives moving the preview between deck and header');
    if(width===430){
      await surface.locator('[data-import-mode-menu]').click();
      await page.locator('[data-import-mode-option="GUI"]:visible').click();
      await surface.locator('[data-import-mode="GUI"]:enabled').waitFor();
      await surface.locator('[data-import-mode-menu]').click();
      await page.locator('[data-import-mode-option="TUI"]:visible').click();
      await surface.locator('[data-import-mode="TUI"]:enabled').waitFor();
    }
    assert.equal(await surface.locator('[data-import-preview-title]').innerText(),'项目讨论');
    assert.equal(await importAction.count(),1,'only the current preview can import');
    const geometry=await page.evaluate(()=>{
      const rect=selector=>document.querySelector(selector).getBoundingClientRect();
      const avatar=rect('[data-import-machines] [data-side-face]'),trigger=rect('[data-import-machines]');
      const mode=rect('.session-creation-header-mode'),title=rect('[data-import-row*="original-a"] strong');
      return avatar.left>=trigger.left&&avatar.right<=trigger.right&&trigger.right<mode.left&&title.width>40;
    });
    assert(geometry,'the split pane leaves room for the machine face and session name at '+width);
  }
  // Switching modes while a preview is open must remove the ephemeral
  // preview immediately instead of leaving it beside the new-session form.
  await page.getByRole('radio',{name:'新建'}).click();
  await page.locator('[data-new-session-form]').waitFor();
  assert.equal(await page.locator('[data-import-preview-panel]:visible').count(),0,'desktop preview panel closes without leaving the creation tab');
  await page.getByRole('radio',{name:'导入'}).click();
  await page.locator('[data-import-page]').waitFor();
  assert.equal(await machine.getAttribute('aria-label'),selectedBefore,'machine selection survives mode switch');
  await page.locator('.session-import-workspace').first().waitFor();
  const wideAlignment=await page.evaluate(()=>{
    const header=document.querySelector('[data-session-creation-header]')?.getBoundingClientRect();
    const tree=document.querySelector('.session-import-directory')?.getBoundingClientRect();
    const workspace=document.querySelector('.session-import-workspace')?.getBoundingClientRect();
    return header&&tree&&workspace?{leftDelta:Math.abs(header.left-tree.left),widthDelta:Math.abs(header.width-tree.width),workspaceLeftDelta:Math.abs(header.left-workspace.left),workspaceWidthDelta:Math.abs(header.width-workspace.width)}:null;
  });
  assert(wideAlignment&&wideAlignment.leftDelta<1&&wideAlignment.widthDelta<1&&wideAlignment.workspaceLeftDelta<1&&wideAlignment.workspaceWidthDelta<1,'wide Atlas tree and workspace share the creation header measure');

  await page.getByRole('radio',{name:'新建'}).click();
  await page.locator('[data-new-session-form]').waitFor();
  assert.equal(await page.locator('[data-session-creation-tab]').count(),1,'new mode reuses the tab');
  assert.equal(await page.locator('[data-session-creation-heading]').count(),0,'new mode does not repeat the session title');
  assert.equal(await machine.getAttribute('aria-label'),selectedBefore,'machine selection survives switching back');
  // A creation surface is a real top tab. Closing the tab is its only way
  // out, so the page does not grow a second, sidebar-style back affordance.
  await page.locator('[data-tab="new-tab:create"] [data-tab-close]:visible').click();
  await page.locator('[data-session-creation-tab]').waitFor({state:'detached'});
  assert.equal(await page.locator('[data-session-creation-tab]').count(),0,'back closes the unified tab cleanly');
  const switching=await browser.newPage({viewport:{width:1440,height:860}});
  switching.on('pageerror',error=>errors.push(error.message));
  try{await checkImportSwitch(switching);}finally{await switching.close();}
  assert.deepEqual(errors,[]);

  // The phone keeps Atlas mounted and opens the selected row in Khor's
  // session-content sheet. It does not navigate to a second preview tab.
  const mobile=await browser.newPage({viewport:{width:390,height:844},isMobile:true,hasTouch:true});
  const mobileErrors=[];mobile.on('pageerror',error=>mobileErrors.push(error.message));
  try{
    await mobile.goto(base);
    await mobile.getByRole('button',{name:'新会话',exact:true}).click();
    await mobile.locator('[data-session-creation-tab]').waitFor();
    assert.equal(await mobile.locator('[data-session-creation-body]').evaluate(node=>getComputedStyle(node).overflow),'hidden','mobile creation keeps one scroll owner');
    assert.equal(await mobile.locator('[data-session-creation-body]').evaluate(node=>getComputedStyle(node).overscrollBehavior),'contain','mobile creation contains scroll chaining');
    assert.equal(await mobile.locator('[data-session-creation-active]').count(),1,'mobile creation marks its own surface');
    assert.equal(await mobile.locator('[data-session-screen]').count(),1,'mobile creation reuses the session screen');
    assert.equal(await mobile.locator('[data-session-bar]').count(),1,'mobile creation reuses the existing bottom bar');
    // A route transition may retain the previous page in the inert underlay
    // for its exit animation. Only the front screen is user-visible here.
    assert.equal(await mobile.locator('[data-screen-front] [data-side-head]').count(),0,'mobile creation has no landing search header');
    await checkLaunchPicker(mobile,true);
    await mobile.getByRole('radio',{name:'导入'}).click();
    await mobile.locator('[data-import-page]').waitFor();
    await mobile.locator('.session-import-workspace-head').first().click();
    await mobile.locator('[data-import-row]').first().waitFor();
    await checkWorkspacePin(mobile);
    assert.equal(await mobile.locator('[data-session-screen]').count(),1,'mobile import keeps the existing session deck');
    assert.equal(await mobile.getByRole('button',{name:'返回',exact:true}).count(),1,'mobile creation keeps a return affordance');
    assert.equal(await mobile.locator('.session-import-session-icon').count()>0,true,'mobile import keeps compact session type marks');
    assert.match(await mobile.locator('.session-import-workspace-summary').first().innerText(),/个会话/,'mobile workspace summary keeps the count');
    await mobile.locator('[data-import-row] .session-import-entry-main').first().click();
    assert.equal(await mobile.locator('[data-session-creation-tab]:visible').count(),1,'mobile selection keeps the Atlas creation tab visible');
    await mobile.locator('[data-import-preview-sheet]:visible').waitFor();
    assert.equal(await mobile.locator('[data-mobile-content-sheet]:visible').count(),1,'mobile selection opens the bottom session sheet directly');
    await mobile.locator('[data-chat-surface]:visible').waitFor();
    assert.equal(await mobile.locator('[data-mobile-content-sheet]:visible').count(),1,'mobile capsule opens the session-content sheet');
    assert.equal(await mobile.locator('[data-import-preview-sheet]:visible').count(),1,'mobile sheet hosts the normal read-only GUI review');
    assert.equal(await mobile.locator('[data-session-bar-under] [data-import-preview-bar]').count(),0,'mobile preview does not add an under-bar row');
    assert.equal(await mobile.locator('[data-import-peek]').count(),0,'mobile selection does not create a second preview panel');
    const deck=mobile.locator('[data-import-preview-deck][data-content-deck]');
    await deck.locator('[data-import-confirm]').waitFor();
    const pill=deck.locator('[data-import-preview-pill] button');
    assert.equal(await pill.locator('[data-import-preview-avatar]').count(),1);
    await pill.locator('[data-import-preview-avatar] img[data-brand-variant="color"]').evaluate(img=>img.decode());
    assert.equal(await mobile.locator('[data-import-confirm]').count(),1);
    await pill.click();
    await mobile.locator('[data-content-panel][data-detent="full"]').waitFor();
    await pill.click();
    await mobile.locator('[data-content-panel][data-detent="half"]').waitFor();
    await deck.locator('[data-import-preview-back]').click();
    assert.equal(await mobile.locator('[data-import-confirm]').count(),0);
    assert.match(await mobile.locator('[data-deck-pill]:visible').innerText(),/新会话/);
    await mobile.locator('[data-import-row] .session-import-entry-main').first().click();
    await deck.waitFor();
    await mobile.locator('.mobile-content-scrim:visible').click({position:{x:2,y:2}});
    assert.equal(await mobile.locator('[data-mobile-content-sheet]:visible').count(),0,'mobile scrim closes the selected preview sheet');
    assert.match(await mobile.locator('[data-deck-pill]:visible').innerText(),/新会话/,'mobile preview keeps the creation tab label unchanged');
    await mobile.getByRole('button',{name:'返回',exact:true}).click();
    await mobile.locator('[data-session-creation-tab]:visible').waitFor({state:'detached'});
    assert.deepEqual(mobileErrors,[]);
  }finally{await mobile.close();}
  const compact=await browser.newPage({viewport:{width:390,height:844},isMobile:true,hasTouch:true});
  try{
    await compact.goto(base);await compact.getByRole('button',{name:'新会话',exact:true}).click();await compact.locator('[data-session-creation-header]').waitFor();
    await compact.getByRole('radio',{name:'导入'}).click();await compact.locator('.session-import-workspace').first().waitFor();
    const compactGeometry=await compact.evaluate(()=>{
      const header=document.querySelector('[data-session-creation-header]');
      const headerBox=header?.getBoundingClientRect();
      const headerStyle=header&&getComputedStyle(header);
      const workspace=document.querySelector('.session-import-workspace')?.getBoundingClientRect();
      const machine=document.querySelector('.session-creation-header-machine')?.getBoundingClientRect();
      const mode=document.querySelector('.session-creation-header-mode')?.getBoundingClientRect();
      const contentLeft=headerBox&&headerStyle?headerBox.left+parseFloat(headerStyle.paddingLeft):NaN;
      const contentWidth=headerBox&&headerStyle?headerBox.width-parseFloat(headerStyle.paddingLeft)-parseFloat(headerStyle.paddingRight):NaN;
    return machine&&mode&&workspace?{gap:mode.left-machine.right,offset:Math.abs(machine.top-mode.top),endDelta:Math.abs(contentLeft+contentWidth-mode.right),workspaceLeftDelta:Math.abs(contentLeft-workspace.left),workspaceWidthDelta:Math.abs(contentWidth-workspace.width)}:null;
    });
    assert(compactGeometry&&compactGeometry.gap>0&&compactGeometry.offset<1&&compactGeometry.endDelta<1&&compactGeometry.workspaceLeftDelta<1&&compactGeometry.workspaceWidthDelta<1,'390px header and workspace stay aligned without control overlap');
  }finally{await compact.close();}
  for(const touch of [false,true]){
    const quick=await browser.newPage({viewport:{width:touch?390:1440,height:844},isMobile:touch,hasTouch:touch});
    const errors=[];
    quick.on('pageerror',error=>errors.push(error.message));
    try{
      await checkQuickImport(quick,touch);
      assert.deepEqual(errors,[]);
    }finally{await quick.close();}
  }
  for(const touch of [false,true]){
    const recovery=await browser.newPage({viewport:{width:touch?390:1440,height:844},isMobile:touch,hasTouch:touch});
    recovery.on('pageerror',error=>errors.push(error.message));
    try{await checkImportRecovery(recovery,touch);}finally{await recovery.close();}
  }
  assert.deepEqual(errors,[]);
  console.log('Session creation UI: unified tab, quick import, mode switch, refresh, TUI-only and directory recovery passed');
}finally{await browser.close();}

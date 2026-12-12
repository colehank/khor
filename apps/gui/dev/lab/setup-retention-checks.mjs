import assert from 'node:assert/strict';
import path from 'node:path';

/** The real discovery view is the gesture destination, not a second mount.
 * TouchEvents exercise the App's handler phases in both browser engines;
 * hardware gesture/compositing acceptance remains a separate native check. */
export async function checkSetupRetention(browser,{port,report,engine,safeTop=0}){
  const context=await browser.newContext({viewport:{width:390,height:844},isMobile:true,hasTouch:true});
  const page=await context.newPage(),errors=[],calls=[];page.setDefaultTimeout(12000);
  page.on('pageerror',error=>errors.push(String(error.stack??error)));
  page.on('request',request=>{
    if(!/\/(agent_fleet|session_import)$/.test(new URL(request.url()).pathname))return;
    const body=request.postDataJSON();if(body?.action?.kind==='preview')return;
    calls.push(body);
  });
  const evidence={};
  try{
    const environment={platform:'ios',theme:'dark',material:'solid',opacity:100,background:'dark',keyboard:0,safeTop,safeBottom:34};
    await page.goto(`http://127.0.0.1:${port}/app/?scene=list&data=fixture&machines=3&environment=${encodeURIComponent(JSON.stringify(environment))}`);
    await page.evaluate(()=>{
      const fetchOriginal=window.fetch;
      window.fetch=async(input,init)=>{
        const request=new Request(input,init);if(!new URL(request.url).pathname.endsWith('/session_import'))return fetchOriginal(input,init);
        const action=(await request.clone().json()).action;
        const response=await fetchOriginal(input,init);if(!['read','refresh'].includes(action.kind)||!response.ok)return response;
        const reply=await response.clone().json(),base=reply.kind==='catalog'&&reply.value.rows.find(row=>row.native_id==='original-b');
        if(!base)return response;
        reply.value.rows.push(...Array.from({length:90},(_,index)=>({...base,native_id:'retention-padding-'+index,title:'项目讨论 '+index,existing_id:null})));
        return new Response(JSON.stringify(reply),{headers:{'Content-Type':'application/json'}});
      };
    });
    await page.locator('[data-pane-new]:visible').first().click();await page.locator('[data-new-item="import"]').click();
    const header=page.locator('[data-import-header]:visible'),list=page.locator('[data-import-sidebar]');
    await list.locator('[data-import-row]').first().waitFor();
    const remote=await page.evaluate(async()=>{
      const devices=await(await fetch('/api/devices',{method:'POST',body:'{}'})).json();
      return devices.find(device=>device.hosts&&!device.me&&!device.sponsor)?.id;
    });
    assert(remote,'The fixture must have a second machine');
    await header.locator('[data-import-machines]').click();await page.locator(`[data-import-machine="${remote}"]`).click();
    await list.locator('[data-import-row]').first().waitFor();
    await header.locator('[data-import-search-toggle]').click();await header.getByRole('searchbox').fill('项目讨论');
    const original=list.locator('[data-import-row]').filter({has:page.locator('[data-import-select*="original-b"]')});
    await original.locator('[data-import-select]').click();
    await page.waitForFunction(()=>!document.querySelector('[data-import-refresh]').disabled);
    await original.locator('[data-side-open]').focus();
    await page.waitForFunction(()=>{const port=document.querySelector('[data-import-sidebar] [data-pane-body]');return port&&port.scrollHeight-port.clientHeight>256;});
    await list.locator('[data-pane-body]').evaluate(node=>{node.scrollTop=64;});
    await page.waitForFunction(()=>document.querySelector('[data-import-sidebar] [data-pane-body]')?.scrollTop===64);
    await page.evaluate(()=>new Promise(resolve=>requestAnimationFrame(()=>requestAnimationFrame(resolve))));
    await page.evaluate(()=>{window.__retainedImport=document.querySelector('[data-import-sidebar]');});
    const position=()=>page.evaluate(()=>{
      const list=window.__retainedImport,port=list.querySelector('[data-pane-body]'),head=document.querySelector('[data-import-header]').getBoundingClientRect();
      return {top:port.scrollTop,height:port.clientHeight,range:port.scrollHeight-port.clientHeight,headTop:head.top,headHeight:head.height};
    });
    evidence.position=await position();assert(evidence.position.top>0,'The retained fixture must have a real nonzero reading position');
    const beforeCalls=calls.length;
    evidence.before=await header.evaluate(node=>({machine:node.querySelector('[data-import-machines]').textContent,query:node.querySelector('input').value,picked:node.querySelector('[data-import-confirm]').textContent}));
    await page.keyboard.press('Enter');await page.locator('[data-import-preview]:visible').waitFor();
    await page.evaluate(()=>new Promise(resolve=>requestAnimationFrame(()=>requestAnimationFrame(resolve))));
    assert.equal(await page.locator('[data-import-sidebar]').count(),1,'Import preview must retain exactly one discovery owner, including its gesture destination');
    assert.equal(calls.length,beforeCalls,'Opening a preview must not mount another discovery request loop');
    assert.deepEqual(await position(),evidence.position,'Preview parking retains header, safe-area and viewport geometry');
    const gesture=async(phase)=>page.evaluate(async phase=>{
      const host=document.querySelector('[data-swipe-host]');
      if(phase==='start'){const box=host.getBoundingClientRect();window.__retainedGesture={left:box.left,width:box.width,y:box.top+Math.min(220,box.height/2),start:box.left+4};}
      const {left,width,y,start}=window.__retainedGesture;
      const send=(type,x)=>{const point=new Touch({identifier:17,target:host,clientX:x,clientY:y,pageX:x,pageY:y,screenX:x,screenY:y});host.dispatchEvent(new TouchEvent(type,{bubbles:true,cancelable:true,touches:type==='touchend'?[]:[point],changedTouches:[point]}));};
      const frame=()=>new Promise(requestAnimationFrame);
      if(phase==='start'){send('touchstart',start);await frame();send('touchmove',start+width*.5);await frame();return;}
      if(phase==='cancel'){send('touchmove',start);await frame();send('touchend',start);return;}
      send('touchmove',left+width*.8);await frame();send('touchend',left+width*.8);
    },phase);
    await gesture('start');await page.locator('html[data-swiping]').waitFor();
    evidence.half=await page.evaluate(()=>{
      const list=document.querySelector('[data-import-sidebar]'),header=document.querySelector('[data-import-header]');
      return {same:list===window.__retainedImport,visible:getComputedStyle(list).visibility,machine:header.querySelector('[data-import-machines]').textContent,query:header.querySelector('input').value,picked:header.querySelector('[data-import-confirm]').textContent};
    });
    assert.deepEqual(await position(),evidence.position,'The half gesture keeps the same vertical geometry and reading position');
    assert(evidence.half.same&&evidence.half.visible==='visible','The real retained view must be exposed throughout the back gesture');
    assert.deepEqual({machine:evidence.half.machine,query:evidence.half.query,picked:evidence.half.picked},evidence.before,'The revealed view keeps the selected machine, filter and picks');
    await page.screenshot({path:path.join(report,`setup-retention-${engine}-${safeTop}-half.png`)});
    await gesture('cancel');await page.waitForFunction(()=>!document.documentElement.hasAttribute('data-swiping'));
    assert(await page.locator('[data-import-preview]:visible').count(),'Cancelling the gesture leaves the preview open');
    await gesture('start');await gesture('commit');
    await page.locator('[data-import-header]:visible').waitFor();
    assert(await page.evaluate(()=>document.querySelector('[data-import-sidebar]')===window.__retainedImport),'The committed gesture restores the same mounted owner');
    assert.deepEqual(await header.evaluate(node=>({machine:node.querySelector('[data-import-machines]').textContent,query:node.querySelector('input').value,picked:node.querySelector('[data-import-confirm]').textContent})),evidence.before);
    assert.equal(calls.length,beforeCalls,'Returning never starts another discovery mount');
    assert.deepEqual(await position(),evidence.position,'The completed gesture keeps the same reading position and safe-area geometry');
  }catch(error){errors.push(String(error.stack??error));await page.screenshot({path:path.join(report,`setup-retention-${engine}-${safeTop}-failure.png`)}).catch(()=>{});}
  finally{await context.close();}
  return {name:`setup-retention-${engine}-${safeTop}`,evidence,errors,passed:errors.length===0};
}

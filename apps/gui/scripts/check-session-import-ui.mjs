import assert from 'node:assert/strict';
import fs from 'node:fs/promises';
import path from 'node:path';
import {chromium} from 'playwright-core';
const base=new URL(process.env.IMPORT_BASE??'http://127.0.0.1:25000');
assert(['127.0.0.1','localhost','[::1]'].includes(base.hostname));
assert(process.env.CHECK_OUT,'CHECK_OUT names the private evidence directory');
const out=path.resolve(process.env.CHECK_OUT);await fs.mkdir(out,{recursive:true});
const browser=await chromium.launch({channel:'chrome',headless:true}),results=[];
for(const [index,width]of (process.env.IMPORT_WIDTHS??'1200,390,320').split(',').map(Number).entries()){
 const context=await browser.newContext({viewport:{width,height:850},isMobile:width<600,hasTouch:width<600,colorScheme:index===2?'light':'dark'});
 const page=await context.newPage(),errors=[];page.setDefaultTimeout(10000);page.on('pageerror',error=>errors.push(error.message));
 const list=page.locator('[data-import-sidebar]'),header=page.locator('[data-import-header]');
 const rows=list.locator('[data-import-row]');
 const row=id=>rows.filter({has:page.locator(`[data-import-select*='${id}']`)});
  const pendingFirst=async()=>{
   const states=await rows.evaluateAll(nodes=>nodes.map(node=>node.dataset.importIntent==='open'));
   assert(states.some(Boolean)&&states.some(value=>!value),'both pending and imported sessions are visible');
   const first=states.indexOf(true);assert(states.slice(first).every(Boolean),'unimported sessions precede the imported tier');
  };
 const tabs=()=>page.evaluate(()=>JSON.parse(localStorage.getItem('khor.sessions.tabs')));
 const back=async()=>{if(width<600)await page.getByRole('button',{name:'返回',exact:true}).filter({visible:true}).first().click();};
 const segment=key=>header.locator('.lg-tab').filter({has:page.locator(`[data-segment="${key}"]`)});
 try{
  const url=new URL(base);url.searchParams.set('scene','list');url.searchParams.set('data','fixture');await page.goto(url.href);await page.locator('[data-row]').first().waitFor();
  await page.evaluate(()=>{const original=window.fetch;window.__importProbe={calls:[],replies:[],longHome:null,offline:null};window.fetch=async(input,init)=>{
   const request=new Request(input,init),url=new URL(request.url),probe=window.__importProbe;
   if(url.pathname.endsWith('/devices')){const response=await original(input,init),devices=await response.clone().json();return new Response(JSON.stringify(devices.map(device=>device.id===probe.offline?{...device,paused:true}:device)),{headers:{'Content-Type':'application/json'}});}
   if(!url.pathname.endsWith('/session_import'))return original(input,init);
   const body=await request.clone().json();probe.calls.push(body);
   if(probe.longHome===body.home&&['read','refresh'].includes(body.action.kind))return new Response(JSON.stringify({kind:'catalog',value:{home:body.home,at_ms:Date.now(),agents:[{agent:'custom',at_ms:Date.now(),status:'sessions',read:false,load:false,resume:false,fork:false,archive:false,reason:null}],rows:Array.from({length:2000},(_,i)=>({agent:'custom',native_id:'long-'+i,title:'History '+i,cwd:'/long/project',updated_at:new Date(Date.now()-i*1000).toISOString(),intent:null,reason:'owner_unknown',execution:'unknown',existing_id:null}))}}),{headers:{'Content-Type':'application/json'}});
   const response=await original(input,init);probe.replies.push({body,ok:response.ok,value:await response.clone().json()});return response;
  };});
  const before=(await tabs()).tabs;
  await page.locator('[data-pane-new]:visible').first().click();await page.locator('[data-new-item="import"]').click();await list.waitFor();await rows.first().waitFor();
  assert.deepEqual((await tabs()).tabs,before,'opening import changes only the sidebar, never creates a task tab');
  assert.equal(await page.getByRole('dialog').count(),0);
  const controls=await header.evaluate(node=>[node.querySelector('[data-import-search-toggle]'),node.querySelector('[data-import-refresh]'),node.querySelector('[data-import-detect]'),node.querySelector('[data-import-machines]'),node.querySelector('[data-import-confirm]')].map(control=>control.getBoundingClientRect().height));
  assert(controls.every(height=>Math.abs(height-controls[0])<1),'search, machine/agent menus and Import share the same capsule height: '+controls);

  assert.equal(await header.locator('[data-segment="workspace"][data-on="true"]').count()>0,true,'directory grouping is the default');
  assert.equal(await list.locator('[data-side-group]').count(),2);
  assert.equal(await header.locator('[data-import-confirm]').textContent(),'导入 0');
  assert((await header.locator('[data-import-detect]').textContent()).includes('所有智能体'));
  assert.equal(await header.locator('[data-import-field]').count(),0,'list filter starts behind the search action');
  await header.locator('[data-import-detect]').click();
  const detected=await page.locator('[data-import-detected-agent]').count();assert.equal(detected,4);assert((await page.locator('[data-import-agent-count]').textContent()).includes(String(detected)),'count and detected-agent disclosure share the same source');
  assert.equal(await page.getByRole('menuitem',{name:'重新识别',exact:true}).count(),0,'refresh lives beside arrangement, outside the agent menu');
  assert.equal(await page.locator('[data-import-all-agents]').count(),1,'one menu owns both All and detected-agent choices');
  await page.locator('[data-import-detected-agent="claude-acp"]').click();assert.equal(await rows.count(),2);
  await header.locator('[data-import-detect]').click();await page.locator('[data-import-all-agents]').click();
  await segment('recent').click();assert.equal(await list.locator('[data-side-group]').count(),0,'recent mode has no collapse headings');
  await header.locator('[data-import-search-toggle]').click();const find=header.getByRole('searchbox');assert.equal(await find.getAttribute('type'),'search');assert.equal(await header.locator('[data-path-browse]').count(),0,'import search filters rows and is not a path picker');await find.fill('/preview/other');assert.equal(await rows.count(),1,'search matches complete directories');
  await find.fill('项目讨论');assert.equal(await rows.count(),2,'same titles remain distinct');
  await page.waitForFunction(()=>[...document.querySelectorAll('[data-import-message]')].some(el=>el.textContent.includes('撤销和重做')));
  await page.screenshot({path:`${out}/recent-${width}.png`});
  const admitted=()=>page.evaluate(()=>window.__importProbe.calls.filter(call=>['observe','apply'].includes(call.action.kind)).length);
  const admissionBefore=await admitted();
  await row('original-a').locator('[data-side-open]').click();await page.locator('[data-import-preview]').getByText('撤销和重做的浏览器测试已通过。',{exact:true}).waitFor();
  const previewId='new-tab:import-preview';assert.equal((await tabs()).active,previewId);
  assert.equal(await page.locator('[data-import-preview] [data-composer-box], [data-import-preview] [data-chat-input], [data-import-preview] [data-composer-column]').count(),0,'preview has no composer');
  assert.equal(await admitted(),admissionBefore,'preview does not import or take control');
  await page.screenshot({path:`${out}/preview-${width}.png`});await back();
  assert.equal(await find.inputValue(),'项目讨论');
  await row('original-b').locator('[data-side-open]').click();await page.locator('[data-import-preview]').getByText('准备整理另一个项目的目录。',{exact:true}).waitFor();
  assert.equal((await tabs()).tabs.filter(id=>id===previewId).length,1,'another source reuses the single ephemeral preview');await back();
  await row('original-a').locator('[data-import-select]').click();await row('original-b').locator('[data-import-select]').click();
  await find.fill('');await header.locator('[data-import-search-toggle]').click();await segment('workspace').click();assert.equal(await header.locator('[data-import-confirm]').textContent(),'导入 2','selection survives filtering and arrangement changes');
  await header.locator('[data-import-confirm]').click();await page.waitForFunction(()=>window.__importProbe.replies.filter(reply=>reply.body.action.kind==='apply').length===2);
  await header.getByText('已导入 2 个会话',{exact:true}).waitFor();assert(await header.locator('[data-import-confirm]').isDisabled());
  assert(!(await tabs()).tabs.includes(previewId),'importing the preview converts it to a normal tab');
  assert((await tabs()).tabs.some(id=>id.includes('lab-import-')));
  assert.equal(await list.locator('[data-side-group]').first().getAttribute('data-group'),'/preview/project');
  assert((await rows.last().getAttribute('data-import-row')).includes('original-b'),'fully imported directory follows the mixed directory');
  await pendingFirst();await segment('recent').click();await pendingFirst();await segment('workspace').click();
  await row('external-running').locator('[data-import-select]').click();await header.locator('[data-import-confirm]').click();await page.waitForFunction(()=>window.__importProbe.replies.some(reply=>reply.body.action.kind==='observe'));
  await page.waitForFunction(()=>document.querySelector('[data-import-row*="external-running"]')?.dataset.importIntent==='open');
  await segment('recent').click();await pendingFirst();
  const reads=await page.evaluate(()=>window.__importProbe.replies.filter(reply=>reply.body.action.kind==='read').length);
  await header.locator('[data-import-refresh]').click();await page.waitForFunction(n=>window.__importProbe.replies.filter(reply=>reply.body.action.kind==='read').length>n,reads);
  await page.evaluate(()=>new Promise(resolve=>requestAnimationFrame(()=>requestAnimationFrame(resolve))));
  assert.equal(await row('external-running').getAttribute('data-import-intent'),'open','local read-only admission survives a catalog without existing_id');
  await pendingFirst();await segment('workspace').click();
  assert.equal((await page.evaluate(()=>window.__importProbe.calls)).filter(call=>call.action.kind==='apply'&&call.action.intent==='fork').length,0,'external source imports read-only without a hidden fork');
  await row('dsh-history').locator('[data-side-open]').click();await header.getByRole('alert').waitFor();assert(await list.isVisible(),'unsupported preview has explicit feedback');
  await header.locator('[data-import-machines]').click();const machines=await page.locator('[data-import-machine]').evaluateAll(nodes=>nodes.map(el=>el.dataset.importMachine));assert(machines.length>0);const home=machines[0];
  await page.locator(`[data-import-machine="${home}"]`).click();
  if(width===1200){
   await page.evaluate(home=>{window.__importProbe.offline=home;window.dispatchEvent(new Event('focus'));},home);
   await page.waitForFunction(()=>document.querySelector('[data-import-sidebar] [data-empty]')?.textContent.includes('离线'),{},{timeout:20000});
   assert.equal(await rows.count(),0,'offline source does not show cached discovery rows');assert(await header.locator('[data-import-confirm]').isDisabled());
   await page.evaluate(()=>{window.__importProbe.offline=null;window.dispatchEvent(new Event('focus'));});await rows.first().waitFor({timeout:20000});
  }
  await page.evaluate(home=>{window.__importProbe.longHome=home;},home);await header.locator('[data-import-refresh]').click();await list.getByText('History 0',{exact:true}).waitFor();
  assert(await rows.count()<80,'canonical SideList windows the long source');
  const viewport=list.locator('.lg-scroll-view');await viewport.evaluate(node=>{node.scrollTop=node.scrollHeight;});await list.getByText('History 1999',{exact:true}).waitFor();
  const materials=await header.evaluate(el=>[...el.querySelectorAll('.lg-input,.lg-button[data-khor-button]:not([data-variant=filled]),[data-glass-circle],.lg-tab-bar-glass')].map(node=>({blur:getComputedStyle(node).backdropFilter,glass:getComputedStyle(node).getPropertyValue('--lg-glass').trim(),expected:getComputedStyle(node).getPropertyValue('--glass-control-medium-fill').trim()})));
  assert(materials.length>=3);assert(materials.every(item=>item.blur.includes('blur(6px)')&&item.glass===item.expected),'standalone header controls retain the same frost as the workspace branch pill');
  const bounds=await header.boundingBox();assert(bounds&&bounds.x>=0&&bounds.x+bounds.width<=width+1,'three-row header stays inside the viewport');
  await page.screenshot({path:`${out}/long-${width}.png`});
  await header.getByRole('button',{name:'返回',exact:true}).click();await list.waitFor({state:'detached'});assert.equal((await tabs()).tabs.filter(id=>id===previewId).length,0);
  assert.deepEqual(errors,[]);results.push({width,ok:true,pendingFirst:true,refreshReceipt:true});
 }catch(error){await page.screenshot({path:`${out}/failed-${width}.png`});results.push({width,ok:false,error:error.message,errors});console.error(width,error.message);}
 await context.close();
}
await browser.close();await fs.writeFile(out+'/ui-results.json',JSON.stringify(results,null,2));console.log(JSON.stringify(results));if(results.some(result=>!result.ok))process.exitCode=1;

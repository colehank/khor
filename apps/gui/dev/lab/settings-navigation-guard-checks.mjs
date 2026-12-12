import assert from 'node:assert/strict';

/** Exercise App's public navigation roads against the real inline editor.
 * Custom events below are the existing composer/native-resume entry points;
 * no React callbacks, native markers or production state are replaced. */
export async function checkSettingsNavigationGuards(page,{mobile}) {
 const initial=await page.evaluate(()=>({tabs:JSON.parse(localStorage.getItem('khor.sessions.tabs'))}));
 const devices=await page.evaluate(async()=>(await fetch('/api/devices',{method:'POST',body:'{}'})).json());
 const target=initial.tabs.tabs.find(id=>id!==initial.tabs.active);
 assert(target,'The fixture must provide another existing session for the resume event');
 const keys=page.locator('[data-key-row-settings]:visible');
 const guard=page.locator('[data-task-discard]:visible');
 const results=[];
 const snapshot=()=>page.evaluate(()=>({
  place:JSON.parse(localStorage.getItem('khor.place')),
  tabs:JSON.parse(localStorage.getItem('khor.sessions.tabs')),
  saved:localStorage.getItem('khor.term-key-row'),
  name:document.querySelector('[data-key-row-settings] [data-key-entry-name]')?.value,
  steps:document.querySelector('[data-key-row-settings] [data-key-entry-steps]')?.textContent,
 }));
 const begin=async label=>{
  // A fresh fixture route isolates each attempt; the normal App restores it.
  // This setup never runs during the attempted navigation or its decision.
  await page.evaluate(({tabs,device})=>{
   localStorage.setItem('khor.sessions.tabs',JSON.stringify(tabs));
   localStorage.setItem('khor.place',JSON.stringify({landing:'devices',screen:'list',device}));
   localStorage.setItem('khor.settings-pane','session');
   localStorage.setItem('khor.more-page','session');
  },{tabs:initial.tabs,device:devices[0].id});
  await page.reload();
  await page.locator('[data-nav-more]:visible,[data-rail-more]:visible').first().click();
  await page.locator('[data-nav-more-page]:visible').click();
  if(mobile)await page.locator('[data-more-open="session"]:visible').click();
  await page.locator('[data-setting-row-name="term-key-row"]:visible').click();
  await page.locator('[data-settings-toolbar] [data-key-row-add]:visible').click();
  await keys.locator('[data-skbtn="{Enter}"]').click();
  await keys.locator('[data-key-entry-name]').fill(label);
  await page.waitForFunction(()=>{const place=JSON.parse(localStorage.getItem('khor.place'));return place.more==='session'&&place.screen==='detail';});
 };
 const event=(name,detail)=>page.evaluate(({name,detail})=>window.dispatchEvent(detail===undefined?new Event(name):new CustomEvent(name,{detail})),{name,detail});
 const cases=[
  ...(!mobile?[{
   name:'primary-tab',act:()=>page.getByRole('tab',{name:'会话',exact:true}).click(),
   landed:()=>page.waitForFunction(()=>JSON.parse(localStorage.getItem('khor.place')).landing==='sessions'&&JSON.parse(localStorage.getItem('khor.place')).more===null),
  },{
   name:'my-khor',act:async()=>{await page.locator('[data-rail-more]:visible').click();await page.locator('[data-nav-me]:visible').click();},
   landed:()=>page.waitForFunction(()=>JSON.parse(localStorage.getItem('khor.place')).more==='me'),
  },{
   name:'diagnostic-category',act:()=>page.locator('[data-settings-navigation] [data-more-open="doctor"]:visible').click(),
   landed:()=>page.locator('[data-more-page="doctor"]:visible').waitFor(),
  }]:[]),
  {
   name:'new-session-event',act:()=>event('khor:new-session',{machine:'',dir:''}),
   landed:async()=>{await page.locator('[data-new-session-sidebar]:visible').waitFor();assert.equal(await page.locator('[data-new-session-sidebar]:visible').count(),1);},
  },{
   name:'import-session-event',act:()=>event('khor:import-sessions'),
   landed:async()=>{await page.locator('[data-import-sidebar]:visible').waitFor();assert.equal(await page.locator('[data-import-sidebar]:visible').count(),1);},
  },{
   name:'open-session-event',act:()=>event('khor:open-session',{id:target}),
   landed:()=>page.waitForFunction(target=>{const place=JSON.parse(localStorage.getItem('khor.place')),tabs=JSON.parse(localStorage.getItem('khor.sessions.tabs'));return place.landing==='sessions'&&place.more===null&&place.screen==='detail'&&tabs.active===target;},target),
  },
 ];
 for(const entry of cases){
  await begin('Unsaved '+entry.name);
  const before=await snapshot();
  await entry.act();await guard.waitFor();
  assert.deepEqual(await snapshot(),before,entry.name+' must defer every route, selection and tab change until the decision');
  await guard.getByRole('button',{name:'继续编辑',exact:true}).click();
  await guard.waitFor({state:'hidden'});
  assert.deepEqual(await snapshot(),before,entry.name+' cancellation must retain the draft, source page and selection');
  assert.equal(await keys.count(),1);
  await entry.act();await guard.waitFor();
  await guard.getByRole('button',{name:'不保存',exact:true}).click();
  await entry.landed();
  if(entry.name==='diagnostic-category')await keys.waitFor({state:'hidden'});
  else await page.locator('[data-settings-shell]').waitFor({state:'detached'});
  assert.equal(await page.locator('[data-task-discard]:visible').count(),0,entry.name+' must finish without a second decision');
  const after=await snapshot();
  assert.equal(after.saved,before.saved,entry.name+' must not save the discarded key');
  if(entry.name==='open-session-event')assert.deepEqual(after.tabs,{...before.tabs,active:target},'Resume focuses the existing session once without adding tabs');
  else assert.deepEqual(after.tabs,before.tabs,entry.name+' must not create or focus a session as a partial transition');
  assert.equal(after.place.landing,['my-khor','diagnostic-category'].includes(entry.name)?'devices':'sessions');
  assert.equal(after.place.more,entry.name==='my-khor'?'me':entry.name==='diagnostic-category'?'doctor':null);
  assert.equal(after.place.device,before.place.device,'Navigation must retain the previous machine selection');
  results.push({name:entry.name,cancelled:true,approved:true,tabs:after.tabs.tabs.length});
 }
 return {results,uncovered:['Native Cmd1–5, CmdW, diagnostic and settings:open require a real native event host; the browser leaves app-only keys to its host']};
}

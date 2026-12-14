// Reused by packaged WKWebView/WebView2 entry points. No fetch interception,
// fixture seeding or browser launch here; the caller owns the isolated app.
import assert from 'node:assert/strict';
import {summarizeInstalledControl} from './metrics.mjs';
import {mkdir,writeFile} from 'node:fs/promises';
import {join} from 'node:path';
import {setTimeout as delay} from 'node:timers/promises';

const safe=name=>name.replace(/[^a-z0-9_-]/gi,'-');
const frame=page=>page.evaluate(()=>new Promise(resolve=>requestAnimationFrame(()=>requestAnimationFrame(resolve))));
async function native(page,build){
 assert(build?.sha&&build?.version&&build?.installer,'record exact candidate SHA, version and installed artifact');
 assert(await page.evaluate(()=>!!(window.__TAURI_INTERNALS__||window.__KHOR_WINDOW_TRANSPORT__)),'use the installed native app');
 assert(await page.evaluate(()=>!!window.__khorPerformance),'candidate lacks the opt-in production sampler');
}
async function begin(page){await page.evaluate(()=>window.__khorPerformance.start());await delay(10_000);}
async function collect(page,events){
 const value=await page.evaluate(()=>window.__khorPerformance.snapshot());
 for(const sample of value.samples)events.set(sample.request+':'+sample.stage+':'+sample.at,sample);
 return value;
}
async function finish(page,events,out,name,build,checks){
 const value=await page.evaluate(()=>window.__khorPerformance.stop());
 for(const sample of value.samples)events.set(sample.request+':'+sample.stage+':'+sample.at,sample);
 const trace={...value,samples:[...events.values()].sort((a,b)=>a.at-b.at)};
 await mkdir(out,{recursive:true});await writeFile(join(out,safe(name)+'.json'),JSON.stringify({build,checks,...trace},null,2));
 return trace;
}
const selected=control=>control.locator('button.lg-tab,a.lg-tab,[role=tab]').filter({visible:true}).evaluateAll(nodes=>nodes.findIndex(node=>node.hasAttribute('data-selected')||node.getAttribute('aria-selected')==='true'));
const buttons=control=>control.locator('button.lg-tab,a.lg-tab,[role=tab]').filter({visible:true});

/** Actual clicks and cancelled drags on a stable production control. Call once
 * per wide/narrow main navigation and each reachable segmented entry point.
 * prepare is allowed to navigate via the real UI, never to replace the control. */
export async function checkInstalledControl(page,{out,build,name,selector,prepare,repetitions=30,guard}){
 await native(page,build);assert(repetitions>=30);
 await prepare?.(page);
 const control=page.locator(selector).filter({visible:true}).first();await control.waitFor();
 assert(await buttons(control).count()>=2);
 const events=new Map(),checks={clicks:0,rapidClicks:0,cancelledDrags:0,guard:false};
 await begin(page);
 try{
  for(let i=0;i<repetitions;i++){
   const current=await selected(control),target=(Math.max(0,current)+1)%await buttons(control).count();
   await buttons(control).nth(target).click();
   await page.waitForFunction(({selector,target})=>{
    const root=[...document.querySelectorAll(selector)].find(node=>node.getClientRects().length);
    const nodes=[...root.querySelectorAll('button.lg-tab,a.lg-tab,[role=tab]')].filter(node=>node.getClientRects().length);
    return nodes.findIndex(node=>node.hasAttribute('data-selected')||node.getAttribute('aria-selected')==='true')===target;
   },{selector,target});
   checks.clicks++;await delay(1200);
   if(i%10===9)await collect(page,events);
  }
  // Consecutive real clicks retain the last committed destination, without
  // waiting for each intermediate page's data load.
  let target=0;
  for(let i=0;i<8;i++){target=i%await buttons(control).count();await buttons(control).nth(target).click();checks.rapidClicks++;}
  await frame(page);assert.equal(await selected(control),target);await delay(1200);await collect(page,events);
  // Press the current item and leave the control vertically before release:
  // cancellation must not choose another destination.
  const current=await selected(control),box=await buttons(control).nth(current).boundingBox();
  await page.mouse.move(box.x+box.width/2,box.y+box.height/2);await page.mouse.down();
  await page.mouse.move(box.x+box.width/2,box.y-box.height*2,{steps:8});await page.mouse.up();await frame(page);
  assert.equal(await selected(control),current);checks.cancelledDrags++;
  if(guard){await guard(page,{control,buttons:buttons(control),selected:()=>selected(control)});checks.guard=true;}
 }finally{
  const trace=await finish(page,events,out,name,build,checks),metrics=summarizeInstalledControl(trace);
  await writeFile(join(out,safe(name)+'-metrics.json'),JSON.stringify({build,checks,metrics},null,2));
  assert(metrics.baselineFrameMs>0&&metrics.frames.n>0,'missing measured idle baseline or input frames');
  assert(metrics.frames.p95<=metrics.baselineFrameMs*1.5,'animation frame P95 exceeds 1.5T');
  assert.equal(metrics.gapsOver3T,0,'animation has a frame gap above 3T');
  assert(metrics.firstFeedbackMs.n>=repetitions,'missing a first-feedback sample for normal interactions');
  assert(metrics.firstFeedbackMs.p95<=metrics.baselineFrameMs*2,'first visible-feedback callback exceeds 2T');
 }
 return checks;
}

async function railBaseline(page){
 await page.waitForFunction(()=>{const rail=document.querySelector('[data-chat-turn-index]');return rail&&rail.querySelectorAll('[data-turn-index-entry]').length>1&&rail.querySelector('[aria-current=location]')&&!rail.querySelector('[aria-busy=true]')});
 await delay(1500);
 await page.evaluate(()=>{
  const rail=document.querySelector('[data-chat-turn-index]'),viewport=document.querySelector('[data-chat-scroll]');
  const bounds=viewport.getBoundingClientRect(),row=[...viewport.querySelectorAll('[data-history-key]')].find(node=>{const r=node.getBoundingClientRect();return r.top<bounds.bottom-30&&r.bottom>bounds.top+30});
  if(!row)throw Error('fixture needs a visible measured body row');
  const target={key:row.dataset.historyKey,top:row.getBoundingClientRect().top,rail,current:rail.querySelector('[aria-current=location]')?.dataset.turnIndexEntry,changes:0};
  const ticks=node=>node.nodeType===1&&(node.matches?.('[data-turn-index-entry]')||node.querySelector?.('[data-turn-index-entry]'));
  const observer=new MutationObserver(records=>{for(const record of records)if([...record.addedNodes,...record.removedNodes].some(ticks))target.changes++;});
  observer.observe(rail,{childList:true,subtree:true});
  window.__khorInstalledRailCheck={target,observer};
 });
}
async function stableRail(page){
 return page.evaluate(()=>{
  const {target}=window.__khorInstalledRailCheck,rail=document.querySelector('[data-chat-turn-index]'),row=[...document.querySelectorAll('[data-history-key]')].find(node=>node.dataset.historyKey===target.key);
  return {sameRoot:rail===target.rail,tickChanges:target.changes,sameCurrent:rail?.querySelector('[aria-current=location]')?.dataset.turnIndexEntry===target.current,anchorDelta:row?row.getBoundingClientRect().top-target.top:null};
 });
}

/** An unchanged source is read through the installed App for two minutes at
 * tail and middle. Case.open must use real row/preview UI; source mutation
 * hooks may touch only the caller's disposable vendor store. */
export async function checkInstalledTurnRail(page,{out,build,name,open,idleMs=120_000,append,replace,truncate,switchAwayAndBack,journalOwned=false}){
 await native(page,build);assert(idleMs>=120_000,'release acceptance requires two minutes per reading position');
 assert(open&&append&&replace&&truncate&&switchAwayAndBack,'provide every original-source mutation and tab roundtrip hook');
 await open(page);
 const viewport=page.locator('[data-chat-scroll]:visible').first();await viewport.waitFor();
 const evidence=[];
 for(const position of ['tail','middle']){
  if(position==='tail'){
   const bottom=page.locator('[data-scroll-to-bottom]:visible').first();if(await bottom.count())await bottom.click();
  }else{
   const bar=page.locator('[data-history-scrollbar]:visible').first();
   assert(await bar.count(),'long-history acceptance needs the canonical global history scrollbar');
   const bounds=await bar.boundingBox();await page.mouse.click(bounds.x+bounds.width/2,bounds.y+bounds.height/2);
   await page.waitForFunction(()=>{const bar=document.querySelector('[data-history-scrollbar]');return bar&&!bar.hasAttribute('data-dragging')&&Number(bar.getAttribute('aria-valuenow'))>=35&&Number(bar.getAttribute('aria-valuenow'))<=65});
   await viewport.hover();await page.mouse.wheel(0,-120);
  }
  await frame(page);await railBaseline(page);
  const events=new Map();await begin(page);const start=Date.now();
  let check;
  try{
   while(Date.now()-start<idleMs){
    await delay(Math.min(5000,idleMs-(Date.now()-start)));await collect(page,events);
    check=await stableRail(page);
    assert(check.sameRoot,'unchanged history remounted the Turn Rail');
    assert.equal(check.tickChanges,0,'unchanged source rebuilt visible turn ticks');
    assert(check.sameCurrent,'unchanged history drifted the current turn');
    assert(check.anchorDelta!==null&&Math.abs(check.anchorDelta)<=1,'unchanged history moved or lost the measured reading anchor');
   }
  }finally{
   await page.evaluate(()=>window.__khorInstalledRailCheck?.observer.disconnect());
   const trace=await finish(page,events,out,name+'-'+position,build,{position,...check});
   assert.equal(trace.samples.filter(sample=>sample.stage==='history.reset').length,0);
   evidence.push({position,...check});
  }
 }
 // Real hover, bookmark, jump and tab roundtrip stay available after idling.
 const tick=page.locator('[data-turn-index-entry]:visible').first();await tick.hover();
 await page.locator('[data-turn-preview]:visible').waitFor();
 const save=page.locator('[data-turn-preview-save]:visible');await save.click();await tick.hover();
 await page.locator('[data-turn-preview-jump]:visible').click();await frame(page);
 await switchAwayAndBack(page);await page.locator('[data-chat-turn-index]:visible').waitFor();
 // Hooks return assertions/facts from known synthetic markers. They must
 // verify exactly-once append/no middle jump and real reset for replacement
 // and truncation; this generic runner cannot infer vendor record semantics.
 const changed={append:await append(page),replace:await replace(page),truncate:await truncate(page)};
 for(const [kind,result]of Object.entries(changed))assert(result?.passed===true||(journalOwned&&kind!=='append'&&result?.status==='not-applicable'&&result.reason),kind+' original-source acceptance is missing or failed');
 await writeFile(join(out,safe(name)+'-result.json'),JSON.stringify({build,evidence,changed,journalOwned},null,2));
 return{evidence,changed};
}

import assert from 'node:assert/strict';
import path from 'node:path';
import {writeFile} from 'node:fs/promises';

/** A seal may archive unattended work, but must keep inspected DOM and anchors. */
export async function checkStreamingDisclosures(browser,{port,report,engine}){
 const cases=[],errors=[];
 for(const mode of ['khor-group','acp-group','acp-tool','khor-closed']){
  const context=await browser.newContext({viewport:{width:390,height:844},isMobile:true,hasTouch:true}),page=await context.newPage();page.setDefaultTimeout(12000);
  await context.addInitScript(()=>{
   const trace=window.__streamTrace=[],ids=new WeakMap();let serial=0;
   const id=node=>{if(!node)return null;if(!ids.has(node))ids.set(node,++serial);return ids.get(node);};
   const record=(event,detail={})=>{
    if(trace.length>=500)return;
    trace.push({at:performance.now(),event,...detail,groups:[...document.querySelectorAll('[data-chat-older-tools]')].map(node=>{
     const box=node.getBoundingClientRect();return{id:id(node),open:node.getAttribute('aria-expanded'),connected:node.isConnected,
      preview:node.closest('[data-chat-activity]')?.querySelector('[data-chat-activity-preview]')?.getAttribute('data-chat-activity-preview'),
      row:node.closest('[data-index]')?.getAttribute('data-index'),text:node.textContent?.slice(0,90),box:{x:box.x,y:box.y,width:box.width,height:box.height}};
    })});
   };
   for(const name of ['pointerdown','pointerup','click'])document.addEventListener(name,event=>{
    const node=event.target?.closest?.('[data-chat-older-tools]');record(name,{target:event.target?.tagName,group:id(node),x:event.clientX,y:event.clientY,buttons:event.buttons});
    if(name==='click')queueMicrotask(()=>record('after-click'));
   },true);
   new MutationObserver(mutations=>{
    const changes=mutations.filter(m=>m.type==='attributes'&&m.target.matches?.('[data-chat-older-tools]')).map(m=>({id:id(m.target),attribute:m.attributeName,old:m.oldValue,value:m.target.getAttribute(m.attributeName),connected:m.target.isConnected}));
    if(changes.length||mutations.some(m=>m.type==='childList'&&m.target.closest?.('[data-chat-activity]')))record('mutation',{changes});
   }).observe(document,{subtree:true,childList:true,attributes:true,attributeOldValue:true,attributeFilter:['aria-expanded','data-tool-open']});
  });
  page.on('pageerror' ,error=>errors.push(String(error)));
  const api=(command,body={})=>page.evaluate(async({command,body})=>(await fetch('/api/'+command,{method:'POST',body:JSON.stringify(body)})).json(),{command,body});
  try{
   const khor=mode.startsWith('khor');await page.goto(`http://127.0.0.1:${port}/app/?scene=${khor?'khor':'gui'}`);
   let trigger,finish,tool;
   if(khor){
    await page.locator('[data-khor-agent-turn]').waitFor();await api('__ai_preview/khor-approval',{pending:true});await page.locator('[data-khor-agent-status=blocked]').waitFor();
    trigger=page.locator('[data-khor-agent-turn] [data-chat-older-tools]').first();
    finish=async()=>{await api('__ai_preview/khor-approval',{pending:false});await page.locator('[data-khor-agent-status=done]').waitFor();};
   }else{
    const prompt='保留工具阅读位置';await page.locator('[data-chat-input]').fill(prompt);await page.locator('[data-chat-send]:not([aria-hidden="true"])').click();await page.locator('[data-chat-stop]:not([aria-hidden="true"]):visible').waitFor();
    const note=(sessionUpdate,rest)=>({kind:'note',update:{update:{sessionUpdate,...rest}}});
    await api('__ai_preview/acp',{id:'gui/ai-elements-review',frames:[note('user_message_chunk',{content:{type:'text',text:prompt}}),...['inspection-a','inspection-b'].map(toolCallId=>note('tool_call',{toolCallId,title:toolCallId,kind:'execute',status:'completed',rawInput:{command:'fixture inspection'},content:[{type:'content',content:{type:'text',text:Array.from({length:100},(_,i)=>'inspection line '+i).join('\n')}}]}))]});
    trigger=page.locator('[data-chat-activity]:has([data-chat-activity-preview="inspection-b"]) [data-chat-older-tools]');
    finish=()=>page.locator('[data-chat-stop]:not([aria-hidden="true"]):visible').waitFor({state:'hidden'});
   }
   await trigger.waitFor();
   if(mode==='khor-closed'){
    await finish();const archive=page.locator('[data-khor-agent-turn] [data-chat-completed-toggle]');await archive.waitFor();assert.equal(await archive.getAttribute('aria-expanded'),'false');cases.push({mode,unattendedArchived:true});continue;
   }
   const group=await trigger.elementHandle();await group.click();assert.equal(await group.getAttribute('aria-expanded'),'true');
   if(mode==='acp-tool'){
    tool=page.locator('[data-chat-tool][data-tool-id="inspection-a"]');await tool.locator('[data-tool-toggle]').click();await tool.locator('[data-tool-out]').waitFor();
    await tool.locator('[data-tool-out]').evaluate(el=>{el.scrollTop=120;});
   }
   const node=mode==='acp-tool'?await tool.locator('[data-tool-toggle]').elementHandle():group;
   const before=await node.evaluate(el=>{const root=el.closest('[data-chat-scroll],[data-machine-chat-scroll]');return el.getBoundingClientRect().top-root.getBoundingClientRect().top;});
   const detail=tool?await tool.locator('[data-tool-out]').elementHandle():null,detailTop=detail?await detail.evaluate(el=>el.scrollTop):null;
   await finish();await page.waitForTimeout(350);
   assert(await group.evaluate(el=>el.isConnected&&el.getAttribute('aria-expanded')==='true'),'Completion retains the opened group and its actual node');
   const after=await node.evaluate(el=>{if(!el.isConnected)throw new Error('Reading anchor was replaced');const root=el.closest('[data-chat-scroll],[data-machine-chat-scroll]');return el.getBoundingClientRect().top-root.getBoundingClientRect().top;});
   assert(Math.abs(before-after)<3,'Completion preserves the reading anchor: '+JSON.stringify({before,after}));
   if(detail){assert(await detail.evaluate(el=>el.isConnected),'Opened tool detail keeps its DOM');assert.equal(await detail.evaluate(el=>el.scrollTop),detailTop);assert.equal(await tool.getAttribute('data-tool-open'),'yes');}
   await page.screenshot({path:path.join(report,`streaming-disclosure-${engine}-${mode}.png`)});cases.push({mode,before,after,detailTop,retained:true});
   await group.click();assert(await group.evaluate(el=>el.isConnected&&el.getAttribute('aria-expanded')==='false'),'A manual close after completion remains closed without reparenting');
  }catch(error){errors.push({mode,error:String(error.stack??error)});await page.screenshot({path:path.join(report,`streaming-disclosure-${engine}-${mode}-failure.png`)}).catch(()=>{});}
  finally{
   const state=await page.evaluate(()=>({trace:window.__streamTrace,body:document.body.innerText.slice(-16000)})).catch(error=>({unavailable:String(error)}));
   await writeFile(path.join(report,`streaming-disclosure-${engine}-${mode}-trace.json`),JSON.stringify(state,null,2));
   await context.close();
  }
 }
 return{name:`streaming-disclosures-${engine}`,cases,errors,passed:errors.length===0};
}

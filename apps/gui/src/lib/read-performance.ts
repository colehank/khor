/** Explicitly enabled, bounded measurements. Never accepts content, source
 * identifiers, paths, commands, tokens or error messages. Times are ms. */
type Stage='frame'|'input.down'|'input.up'|'input.key'|'control.resize'|'control.mount'|'control.unmount'|'lens.position'|'selection.commit'|'selection.dom'|'navigation.approved'|'lease.begin'|'lease.ready'|'page.transport'|'page.parse'|'page.merge'|'history.project'|'history.reset'|'cache.hit'|'cache.miss'|'cache.evict'|'cache.size'|'longtask'|'sessions.read'|'sessions.commit'|'reading.wheel'|'reading.scroll'|'reading.selection'|'reading.pointer'|'reading.key';
type Facts={duration?:number;count?:number;bytes?:number;width?:number;height?:number;x?:number;result?:'ready'|'failed'|'cancelled';cached?:boolean;history?:boolean};
type Sample=Facts&{request:number;stage:Stage;at:number};
const LIMIT=4096;
// IDs remain unique across captures, so late reads cannot enter a restarted
// capture. Controls use this same pool; callbacks also retain their generation.
let enabled=false,serial=0,floor=1,generation=0,samples:Sample[]=[],cleanup:(()=>void)|undefined;
export const readPerformanceRequest=()=>enabled?++serial:0;
export function readPerformance(stage:Stage,facts:Facts={},request=readPerformanceRequest()){
 if(!enabled||request<floor)return;
 samples.push({request,stage,at:performance.now(),...facts});
 if(samples.length>LIMIT)samples.splice(0,samples.length-LIMIT);
}
export function measureRead(stage:Stage,facts:Facts={}){
 if(!enabled)return(_result?:Facts['result'])=>{};
 const start=performance.now(),request=readPerformanceRequest();
 return(result:Facts['result']='ready')=>readPerformance(stage,{...facts,result,duration:performance.now()-start},request);
}
export function installReadPerformance(){
 const snapshot=()=>({schema:1,timeOrigin:performance.timeOrigin,units:'ms',enabled,limit:LIMIT,samples:samples.slice()});
 const stop=()=>{enabled=false;generation++;cleanup?.();cleanup=undefined;return snapshot()};
 const start=()=>{
  stop();samples=[];floor=serial+1;enabled=true;
  const capture=generation,active=()=>enabled&&generation===capture;
  let frame=0,previous=0;
  const known=new Map<Element,number>();
  const reading='[data-chat-scroll],[data-history-scrollbar],[data-chat-turn-index]';
  const controls='[data-segmented],[data-float-nav],[data-landing-strip],[data-chat-turn-index],[data-turn-index-empty],[data-history-scrollbar]';
  const paint=(now:number)=>{if(!active())return;if(previous)readPerformance('frame',{duration:now-previous});previous=now;frame=requestAnimationFrame(paint)};
  frame=requestAnimationFrame(paint);
  const down=(event:Event)=>{if(!active())return;if((event.target as Element|null)?.closest?.(reading))readPerformance('reading.pointer');if((event.target as Element|null)?.closest?.(controls))readPerformance('input.down')};
  const up=(event:Event)=>{if(!active())return;if((event.target as Element|null)?.closest?.(controls))readPerformance('input.up')};
  const key=(event:KeyboardEvent)=>{if(!active())return;if((event.target as Element|null)?.closest?.(reading))readPerformance('reading.key');if(['ArrowLeft','ArrowRight','ArrowUp','ArrowDown','Home','End','Enter',' '].includes(event.key)&&(event.target as Element|null)?.closest?.(controls))readPerformance('input.key')};
  const wheel=(event:Event)=>{if(active()&&(event.target as Element|null)?.closest?.(reading))readPerformance('reading.wheel')};
  const scroll=(event:Event)=>{if(active()&&(event.target as Element|null)?.closest?.(reading))readPerformance('reading.scroll')};
  const selection=()=>{if(!active())return;const node=document.getSelection()?.anchorNode,element=node?.nodeType===1?node as Element:node?.parentElement;if(element?.closest(reading))readPerformance('reading.selection')};
  document.addEventListener('pointerdown',down,true);document.addEventListener('pointerup',up,true);document.addEventListener('keydown',key,true);
  document.addEventListener('wheel',wheel,{capture:true,passive:true});document.addEventListener('scroll',scroll,{capture:true,passive:true});document.addEventListener('selectionchange',selection,true);
  const resize=new ResizeObserver(entries=>{if(!active())return;for(const entry of entries)readPerformance('control.resize',{width:entry.contentRect.width,height:entry.contentRect.height},known.get(entry.target))});
  // The SDK writes its lens transform inline. Observe numeric writes rather
  // than reading computed style/bounds in each animation frame.
  const lens=new MutationObserver(records=>{
   if(!active())return;
   for(const target of new Set(records.map(record=>record.target as HTMLElement))){
    const x=/translate(?:3d|X)?\((-?[\d.]+)px/.exec(target.style.transform);
    if(x)readPerformance('lens.position',{x:Number(x[1])},known.get(target.closest(controls)!));
   }
  });
  // Observation-only baselines (for example rc43) have no React timing hook.
  // Record actual committed selection attributes without changing the control.
  const committed=new MutationObserver(records=>{
   if(!active())return;
   for(const target of new Set(records.map(record=>record.target as Element))){
    const controller=target.closest(controls);
    if(controller&&!target.closest('[aria-hidden=true]'))readPerformance('selection.dom',{},known.get(controller));
   }
  });
  const scan=()=>{
   if(!active())return;
   const current=new Set(document.querySelectorAll(controls));
   for(const element of current)if(!known.has(element)){const id=readPerformanceRequest();known.set(element,id);resize.observe(element);readPerformance('control.mount',{},id);}
   for(const [element,id]of known)if(!current.has(element)){resize.unobserve(element);known.delete(element);readPerformance('control.unmount',{},id);}
   committed.disconnect();for(const element of current)committed.observe(element,{attributes:true,attributeFilter:['aria-selected','data-selected','data-on'],subtree:true});
   lens.disconnect();for(const element of current)for(const node of element.querySelectorAll('.lg-tab-lens,.lg-segmented-thumb'))lens.observe(node,{attributes:true,attributeFilter:['style']});
  };
  scan();let scheduled=false;
  const changes=new MutationObserver(()=>{if(!active()||scheduled)return;scheduled=true;queueMicrotask(()=>{scheduled=false;if(active())scan()})});changes.observe(document.body,{childList:true,subtree:true});
  let tasks:PerformanceObserver|undefined;
  try{tasks=new PerformanceObserver(list=>{if(!active())return;for(const task of list.getEntries())readPerformance('longtask',{duration:task.duration})});tasks.observe({entryTypes:['longtask']});}catch{/* WKWebView may not expose longtask. Frame gaps remain measured. */}
  cleanup=()=>{cancelAnimationFrame(frame);resize.disconnect();lens.disconnect();committed.disconnect();changes.disconnect();tasks?.disconnect();document.removeEventListener('pointerdown',down,true);document.removeEventListener('pointerup',up,true);document.removeEventListener('keydown',key,true);document.removeEventListener('wheel',wheel,true);document.removeEventListener('scroll',scroll,true);document.removeEventListener('selectionchange',selection,true)};
  return snapshot();
 };
 window.__khorPerformance={start,stop,snapshot};
}
declare global {interface Window {__khorPerformance?:{start:()=>unknown;stop:()=>unknown;snapshot:()=>unknown}}}

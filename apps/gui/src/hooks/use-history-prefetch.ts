import {useEffect,useRef,type RefObject} from 'react';
import type {HistoryReaderState} from '@/lib/history-reader';
import {historyPrefetchTarget,historyWindowHasRoom,HISTORY_CACHE_LIMITS} from '@/lib/history-window';
/** Direction belongs to the reader, not to layout/measurement scroll events.
 * Keep listening during IO so reversing a gesture cannot continue loading in
 * the old direction when that page arrives. Only one source read is admitted. */
export function useHistoryPrefetch(root:RefObject<HTMLElement|null>,state:HistoryReaderState|null,load:(preserveLatest:boolean,current:()=>boolean)=>boolean,newer:(current:()=>boolean)=>boolean,readingLatest:RefObject<boolean>,location?:()=>{top:number;bottom:number}){
 const current=useRef({state,load,newer,location});current.current={state,load,newer,location};
 const askNow=useRef(()=>{});
 const visit=useRef({seen:new Set<string>(),count:0});
 const armed=useRef(false);
 const direction=useRef<'up'|'down'|null>(null);
 useEffect(()=>{
  const element=root.current;if(!element)return;
  let frame=0,touchY:number|null=null,pointer=false,lastTop=element.scrollTop;
  const ask=()=>{
   frame=0;
   const {state,load,newer,location}=current.current;
   if(!state?.loaded||state.busy||state.error||element.clientHeight<=0||document.hidden)return;
   // WebKit can defer the physical write during a gesture. Its corrected
   // layout offset prevents a prepend from looking like another visit to 0.
   const position=location?.();
   const top=Math.max(0,position?.top??element.scrollTop);
   const bottom=Math.max(0,position?.bottom??element.scrollHeight-element.clientHeight-element.scrollTop);
   // For dense streamed tokens, an entire cache window may be only a few
   // scroll lengths tall. Reserve the middle for reading before a page load
   // can evict content on the opposite edge.
   const lead=historyWindowHasRoom(state.window)?element.clientHeight/2:
     Math.min(element.clientHeight/2,(top+bottom)/4);
   const fits=element.scrollHeight<=element.clientHeight+1;
   const nearTop=fits||top<=Math.max(1,lead),nearBottom=fits||bottom<=Math.max(1,lead);
   if(!nearTop&&!nearBottom){visit.current={seen:new Set(),count:0};return;}
   if(direction.current!==null&&!armed.current)return;
   const target=historyPrefetchTarget(state.window,nearTop,nearBottom,readingLatest.current,direction.current==='up',direction.current==='down');
   const cursor=target?`${target.direction}:${target.cursor}`:null;
   if(!cursor||visit.current.seen.has(cursor)||visit.current.count>=HISTORY_CACHE_LIMITS.entries)return;
   const owner=visit.current, intent=direction.current;
   const stillWanted=()=>visit.current===owner&&direction.current===intent;
   const accepted=target?.direction==='older'?load(intent===null&&readingLatest.current,stillWanted):newer(stillWanted);
   if(accepted){armed.current=false;owner.seen.add(cursor);owner.count++;}
  };
  const schedule=()=>{if(!frame)frame=requestAnimationFrame(ask);};askNow.current=schedule;
  const move=(up:boolean)=>{
   const next=up?'up':'down';
   // A response, resize or programmatic anchor correction cannot renew user
   // demand. Input during an in-flight read can still reverse that request.
   if(direction.current!==next||!current.current.state?.busy)armed.current=true;
   if(direction.current!==next)visit.current={seen:new Set(),count:0};
   direction.current=next;schedule();
  };
  const wheel=(event:WheelEvent)=>{if(event.deltaY!==0)move(event.deltaY<0);};
  const scroll=()=>{if(pointer&&Math.abs(element.scrollTop-lastTop)>.5)move(element.scrollTop<lastTop);lastTop=element.scrollTop;schedule();};
  const pointerDown=(event:PointerEvent)=>{pointer=event.pointerType==='mouse'&&event.target===element;lastTop=element.scrollTop;};
  const pointerUp=()=>{pointer=false;};
  const touchStart=(event:TouchEvent)=>{touchY=event.touches.length===1?event.touches[0].clientY:null;};
  const touchMove=(event:TouchEvent)=>{
   if(touchY===null||event.touches.length!==1)return;
   const next=event.touches[0].clientY;
   if(next!==touchY)move(next>touchY);
   touchY=next;
  };
  const key=(event:KeyboardEvent)=>{
   const target=event.target instanceof Element?event.target:null;
   if(target?.closest('input,textarea,select,[contenteditable]'))return;
   if(['ArrowUp','PageUp','Home'].includes(event.key))move(true);
   if(['ArrowDown','PageDown','End'].includes(event.key))move(false);
   if(event.key===' '&&!target?.closest('button,[role=button]'))move(event.shiftKey);
  };
  const observer=new ResizeObserver(schedule);observer.observe(element);
  if(element.firstElementChild)observer.observe(element.firstElementChild);
  element.addEventListener('scroll',scroll,{passive:true});element.addEventListener('wheel',wheel,{passive:true});
  element.addEventListener('pointerdown',pointerDown,{passive:true});document.addEventListener('pointerup',pointerUp);document.addEventListener('pointercancel',pointerUp);
  element.addEventListener('touchstart',touchStart,{passive:true});element.addEventListener('touchmove',touchMove,{passive:true});element.addEventListener('keydown',key);
  schedule();
  return()=>{cancelAnimationFrame(frame);observer.disconnect();askNow.current=()=>{};element.removeEventListener('scroll',scroll);element.removeEventListener('wheel',wheel);element.removeEventListener('pointerdown',pointerDown);document.removeEventListener('pointerup',pointerUp);document.removeEventListener('pointercancel',pointerUp);element.removeEventListener('touchstart',touchStart);element.removeEventListener('touchmove',touchMove);element.removeEventListener('keydown',key);};
 },[root,readingLatest]);
 useEffect(()=>{
  if(!state){direction.current=null;armed.current=false;visit.current={seen:new Set(),count:0};}
  askNow.current();
 },[state]);
 return()=>{direction.current=null;armed.current=false;visit.current={seen:new Set(),count:0};};
}

import {useEffect,useRef,type RefObject} from 'react';
import type {HistoryReaderState} from '@/lib/history-reader';
import {historyPrefetchTarget,HISTORY_CACHE_LIMITS} from '@/lib/history-window';
/** Direction belongs to the reader, not to layout/measurement scroll events.
 * Keep listening during IO so reversing a gesture cannot continue loading in
 * the old direction when that page arrives. Only one source read is admitted. */
export function useHistoryPrefetch(root:RefObject<HTMLElement|null>,state:HistoryReaderState|null,load:(preserveLatest:boolean)=>boolean,newer:()=>boolean,readingLatest:RefObject<boolean>,location?:()=>{top:number;bottom:number}){
 const current=useRef({state,load,newer,location});current.current={state,load,newer,location};
 const askNow=useRef(()=>{});
 const visit=useRef({seen:new Set<string>(),count:0});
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
   const nearTop=(position?.top??element.scrollTop)<=element.clientHeight/2;
   const nearBottom=(position?.bottom??element.scrollHeight-element.clientHeight-element.scrollTop)<=element.clientHeight/2;
   if(!nearTop&&!nearBottom){visit.current={seen:new Set(),count:0};return;}
   const target=historyPrefetchTarget(state.window,nearTop,nearBottom,readingLatest.current,direction.current==='up',direction.current==='down');
   const cursor=target?`${target.direction}:${target.cursor}`:null;
   if(!cursor||visit.current.seen.has(cursor)||visit.current.count>=HISTORY_CACHE_LIMITS.entries)return;
   const accepted=target?.direction==='older'?load(direction.current===null&&readingLatest.current):newer();
   if(accepted){visit.current.seen.add(cursor);visit.current.count++;}
  };
  const schedule=()=>{if(!frame)frame=requestAnimationFrame(ask);};askNow.current=schedule;
  const move=(up:boolean)=>{
   const next=up?'up':'down';
   if(direction.current!==next)visit.current={seen:new Set(),count:0};
   direction.current=next;schedule();
  };
  const wheel=(event:WheelEvent)=>{if(event.deltaY!==0)move(event.deltaY<0);};
  const scroll=()=>{if(pointer&&Math.abs(element.scrollTop-lastTop)>.5)move(element.scrollTop<lastTop);lastTop=element.scrollTop;schedule();};
  const pointerDown=()=>{pointer=true;lastTop=element.scrollTop;};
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
  if(!state){direction.current=null;visit.current={seen:new Set(),count:0};}
  askNow.current();
 },[state]);
 return()=>{direction.current=null;visit.current={seen:new Set(),count:0};};
}

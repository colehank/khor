import {useEffect,useRef,type RefObject} from 'react';
import type {HistoryReaderState} from '@/lib/history-reader';
import {historyPrefetchTarget,HISTORY_CACHE_LIMITS} from '@/lib/history-window';
/** Fill short pages and prefetch near the upper edge. One-frame wire pages
 * must be able to fill the existing entry budget. Each visit still bounds IO;
 * repeated cursors and failures require an explicit retry. */
export function useHistoryPrefetch(root:RefObject<HTMLElement|null>,state:HistoryReaderState|null,load:(preserveLatest:boolean)=>boolean,newer:()=>boolean,readingLatest:RefObject<boolean>){
 const latest=useRef({load,newer});latest.current={load,newer};
 const visit=useRef({seen:new Set<string>(),count:0});
 const direction=useRef<'up'|'down'|null>(null);
 useEffect(()=>{
  const element=root.current;if(!element||!state?.loaded||state.busy||state.error)return;
  const ask=(readerUp=false,readerDown=direction.current==="down")=>{
   if(element.clientHeight<=0||document.hidden)return;
   // An actual upward gesture starts a new visit. The same cursor may have
   // been prefetched and later evicted while following the live tail.
   if(readerUp)visit.current={seen:new Set(),count:0};
   const nearTop=element.scrollTop<=element.clientHeight/2;
   const nearBottom=element.scrollHeight-element.clientHeight-element.scrollTop<=element.clientHeight/2;
   if(!nearTop&&!nearBottom){visit.current={seen:new Set(),count:0};return;}
   const target=historyPrefetchTarget(state.window,nearTop,nearBottom,readingLatest.current,readerUp,readerDown);
   const cursor=target?`${target.direction}:${target.cursor}`:null;
   if(!cursor||visit.current.seen.has(cursor)||visit.current.count>=HISTORY_CACHE_LIMITS.entries)return;
   const accepted=target?.direction==='older'?latest.current.load(!readerUp&&readingLatest.current):latest.current.newer();
   if(accepted){visit.current.seen.add(cursor);visit.current.count++;}
  };
  const scroll=()=>ask();
  const move=(up:boolean)=>{direction.current=up?'up':'down';ask(up,!up);};
  const wheel=(event:WheelEvent)=>{if(event.deltaY!==0)move(event.deltaY<0);};
  let touchY:number|null=null;
  const touchStart=(event:TouchEvent)=>{touchY=event.touches.length===1?event.touches[0].clientY:null;};
  const touchMove=(event:TouchEvent)=>{
   if(touchY===null||event.touches.length!==1)return;
   const next=event.touches[0].clientY;
   if(next!==touchY)move(next>touchY);
   touchY=next;
  };
  const key=(event:KeyboardEvent)=>{
   if(event.target instanceof Element&&event.target.closest('input,textarea,[contenteditable=true]'))return;
   if(['ArrowUp','PageUp','Home'].includes(event.key))move(true);
   if(['ArrowDown','PageDown','End'].includes(event.key))move(false);
  };
  const frame=requestAnimationFrame(()=>ask());
  element.addEventListener('scroll',scroll,{passive:true});element.addEventListener('wheel',wheel,{passive:true});
  element.addEventListener('touchstart',touchStart,{passive:true});element.addEventListener('touchmove',touchMove,{passive:true});element.addEventListener('keydown',key);
  return()=>{cancelAnimationFrame(frame);element.removeEventListener('scroll',scroll);element.removeEventListener('wheel',wheel);element.removeEventListener('touchstart',touchStart);element.removeEventListener('touchmove',touchMove);element.removeEventListener('keydown',key);};
 },[root,state,readingLatest]);
}

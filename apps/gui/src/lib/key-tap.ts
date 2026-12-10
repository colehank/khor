import {useEffect,useRef,type PointerEvent,type TouchEvent,type MouseEvent} from 'react';

/** A finger travelling farther is scrolling the key row. */
export const KEY_SLOP=8;

/** WKWebView can deliver a complete touch followed by mousemove without
 * producing a compatibility click. Terminal keys therefore commit a valid
 * touch at release. Mouse, keyboard and accessibility retain their click.
 * The following compatibility click must never toggle a panel twice. */
export function useKeyTap(activate:()=>void,onEnd?:()=>void){
 const act=useRef(activate);act.current=activate;
 const ended=useRef(onEnd);ended.current=onEnd;
 const touch=useRef<{id:number;x:number;y:number}|null>(null);
 const consumed=useRef(false);
 const cancel=()=>{touch.current=null;ended.current?.();};
 useEffect(()=>{
  const leave=()=>cancel();
  const hidden=()=>{if(document.visibilityState!=='visible')cancel();};
  const multiple=(event:globalThis.TouchEvent)=>{if(event.touches.length>1)cancel();};
  window.addEventListener('blur',leave);
  document.addEventListener('visibilitychange',hidden);
  document.addEventListener('touchstart',multiple,{capture:true,passive:true});
  return()=>{window.removeEventListener('blur',leave);document.removeEventListener('visibilitychange',hidden);document.removeEventListener('touchstart',multiple,true);cancel();};
 },[]);
 const disabled=(node:HTMLElement)=>node.matches(':disabled,[aria-disabled="true"]');
 return {
  onPointerDown:(event:PointerEvent<HTMLElement>)=>{if(event.pointerType!=='touch')consumed.current=false;},
  onPointerCancel:()=>cancel(),
  onTouchStart:(event:TouchEvent<HTMLElement>)=>{
   consumed.current=true;
   if(event.defaultPrevented||event.touches.length!==1||disabled(event.currentTarget)){cancel();return;}
   const point=event.touches[0];touch.current={id:point.identifier,x:point.clientX,y:point.clientY};
  },
  onTouchMove:(event:TouchEvent<HTMLElement>)=>{
   const start=touch.current,point=Array.from(event.touches).find(point=>point.identifier===start?.id);
   // A repeat already holding pointer capture keeps its existing lifetime.
   // Only the short-tap candidate is discarded here.
   if(!point||!start||Math.hypot(point.clientX-start.x,point.clientY-start.y)>KEY_SLOP)touch.current=null;
  },
  onTouchCancel:()=>cancel(),
  onTouchEnd:(event:TouchEvent<HTMLElement>)=>{
   const start=touch.current;touch.current=null;ended.current?.();
   const point=Array.from(event.changedTouches).find(point=>point.identifier===start?.id),node=event.currentTarget;
   if(!start||!point||event.defaultPrevented||event.touches.length||disabled(node)||!node.isConnected||Math.hypot(point.clientX-start.x,point.clientY-start.y)>KEY_SLOP)return;
   // Hit-test the real target, including its enlarged CSS touch floor.
   const under=node.ownerDocument.elementFromPoint(point.clientX,point.clientY);
   if(!under||!node.contains(under))return;
   event.preventDefault();act.current();
  },
  onContextMenu:()=>cancel(),
  onClick:(event:MouseEvent<HTMLElement>)=>{
   if(disabled(event.currentTarget)){event.preventDefault();return;}
   if(consumed.current&&event.detail!==0){event.preventDefault();return;}
   act.current();
  },
 };
}

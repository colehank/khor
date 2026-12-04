import {useCallback,useLayoutEffect,useState,type CSSProperties,type RefObject,type Ref} from 'react';
import {autoUpdate} from '@floating-ui/dom';

type Align='start'|'center'|'end';
type Side='top'|'right'|'bottom'|'left';
/** Shared placement policy, not a second floating/menu controller. Radix still
 * resolves collisions; SDK Menu still owns its in-place surface and spring. */
export function readMenuPlacement(trigger:HTMLElement,align?:Align,side?:Side,content?:HTMLElement|null){
 const style=getComputedStyle(trigger),token=(name:string,fallback:number)=>parseFloat(style.getPropertyValue(name))||fallback;
 const edge=token('--menu-edge',8),view=window.visualViewport;
 const left=view?.offsetLeft??0,top=view?.offsetTop??0,width=view?.width??window.innerWidth,height=view?.height??window.innerHeight;
 const at=trigger.getBoundingClientRect(),boundary=trigger.closest('[data-chat-box],[data-workspace-navigation],[data-pane-bar],[data-content-toolbar],[data-session-bar],[data-float-nav],[data-side-l0]')?.getBoundingClientRect();
 // Preferred margins cannot cut through the source itself. Inherit a toolbar's
 // closer edge while keeping the menu inside the visible viewport.
 const safe={left:Math.min(edge,Math.max(0,at.left-left)),right:Math.min(edge,Math.max(0,left+width-at.right)),
  top:Math.min(edge,Math.max(0,at.top-top)),bottom:Math.min(edge,Math.max(0,top+height-at.bottom))};
 const availableWidth=Math.max(0,width-safe.left-safe.right),desired=Math.max(token('--menu-width',280),Math.min(at.width,availableWidth));
 const rtl=style.direction==='rtl',middle=boundary?boundary.left+boundary.width/2:left+width/2;
 let held=align??((at.left+at.width/2<middle)!==rtl?'start':'end');
 const room=(value:Align)=>value==='center'?availableWidth:(value==='end')!==rtl?at.right-left-safe.left:left+width-safe.right-at.left;
 if(held!=='center'&&room(held)<desired){const other=held==='start'?'end':'start';if(room(other)>room(held))held=other;}
 let bottom=top+height-safe.bottom;
 for(const dock of document.querySelectorAll<HTMLElement>('[data-float-nav]')){
  if(dock.getClientRects().length&&!dock.contains(trigger)&&!dock.closest('[data-screen-under],[inert]'))bottom=Math.min(bottom,dock.getBoundingClientRect().top-edge);
 }
 const above=at.bottom-top-safe.top,below=bottom-at.top,wanted=content?.offsetHeight??0;
 const direction=side??(below<wanted&&above>below?'top':'bottom');
 const blockRoom=!content?Math.max(above,below):direction==='top'?above:direction==='bottom'?below:height-safe.top-safe.bottom;
 const shift=direction==='top'?Math.max(0,at.bottom-bottom):Math.max(0,top+safe.top-at.top);
 return {width:desired,availableWidth,align:held,side:direction,sideOffset:direction==='top'||direction==='bottom'?-at.height+shift:edge,
  collisionPadding:{...safe,bottom:Math.max(safe.bottom,top+height-bottom)},
  style:{'--menu-available-width':`${availableWidth}px`,'--menu-inline-room':`${Math.max(0,room(held))}px`,
   '--menu-bottom-shift':`${Math.max(0,top+safe.top-at.top)}px`,'--menu-top-shift':`${Math.max(0,at.bottom-bottom)}px`,
   '--menu-available-height':`${Math.max(0,Math.min(height*.6,blockRoom))}px`,'--menu-source-width':`${at.width}px`,'--menu-source-height':`${at.height}px`} as CSSProperties};
}

export function useMenuPlacement(trigger:RefObject<HTMLElement|null>,active:boolean,align?:Align,side?:Side,content?:RefObject<HTMLElement|null>){
 const [placement,setPlacement]=useState<ReturnType<typeof readMenuPlacement>>({width:280,availableWidth:Infinity,align:align??'end',side:side??'bottom',sideOffset:0,
  collisionPadding:{top:8,left:8,right:8,bottom:8},style:{}});
 const refresh=useCallback(()=>{
  if(!trigger.current)return;
  const next=readMenuPlacement(trigger.current,align,side,content?.current);
  setPlacement(old=>JSON.stringify(old)===JSON.stringify(next)?old:next);
 },[trigger,align,side,content]);
 useLayoutEffect(()=>{
  if(!active||!trigger.current)return;let frame=0;
  const update=()=>{cancelAnimationFrame(frame);frame=requestAnimationFrame(refresh);};
  // The same mature observer utility Radix uses also tracks moving anchors
  // during viewport/keyboard animations, without observing closed menus.
  const stop=autoUpdate(trigger.current,content?.current??trigger.current,refresh,{animationFrame:true});
  window.visualViewport?.addEventListener('resize',update);window.visualViewport?.addEventListener('scroll',update);
  return()=>{cancelAnimationFrame(frame);stop();
   window.visualViewport?.removeEventListener('resize',update);window.visualViewport?.removeEventListener('scroll',update);};
 },[active,refresh,trigger,content]);
 return {placement,refresh};
}

export function assignRef<T>(ref:Ref<T>|undefined,value:T|null){if(typeof ref==='function')ref(value);else if(ref)ref.current=value;}

import {useLayoutEffect,useState,type CSSProperties,type RefObject} from 'react';
import {autoUpdate,computePosition,flip,offset,shift,size} from '@floating-ui/dom';

/** Suggestions stay adjacent to the field. Floating UI owns positioning and
 * collision handling; the existing search controller still owns every action. */
export function useSuggestionPlacement(source:RefObject<HTMLElement|null>,active:boolean){
 const [panel,setPanel]=useState<HTMLDivElement|null>(null),[style,setStyle]=useState<CSSProperties|null>(null);
 useLayoutEffect(()=>{
  const anchor=source.current;if(!active||!anchor||!panel){setStyle(null);return;}
  let live=true;
  const update=async()=>{
   const css=getComputedStyle(anchor),gap=parseFloat(css.getPropertyValue('--gap-in'))||8,edge=parseFloat(css.getPropertyValue('--menu-edge'))||8;
   const view=window.visualViewport,foot=(view?.offsetTop??0)+(view?.height??innerHeight);
   let bottom=edge;
   for(const dock of document.querySelectorAll<HTMLElement>('[data-float-nav]'))if(dock.getClientRects().length&&!dock.contains(anchor)&&!dock.closest('[data-screen-under],[inert]'))bottom=Math.max(bottom,foot-dock.getBoundingClientRect().top+edge);
   const padding={top:edge,left:edge,right:edge,bottom};let maxHeight=0,width=anchor.getBoundingClientRect().width;
   const placed=await computePosition(anchor,panel,{placement:'bottom-start',middleware:[offset(gap),flip({padding}),shift({padding}),size({padding,apply({availableHeight,availableWidth,elements}){
    maxHeight=Math.max(0,availableHeight);width=Math.min(width,Math.max(0,availableWidth));
    Object.assign(elements.floating.style,{width:`${width}px`,maxHeight:`${maxHeight}px`});
   }})]});
   if(live){const next={position:'absolute',left:placed.x,top:placed.y,width,maxHeight} satisfies CSSProperties;setStyle(old=>JSON.stringify(old)===JSON.stringify(next)?old:next);}
  };
  const stop=autoUpdate(anchor,panel,update,{animationFrame:true});
  window.visualViewport?.addEventListener('resize',update);window.visualViewport?.addEventListener('scroll',update);
  return()=>{live=false;stop();window.visualViewport?.removeEventListener('resize',update);window.visualViewport?.removeEventListener('scroll',update);};
 },[source,active,panel]);
 return {ref:setPanel,style:style??{position:'absolute',visibility:'hidden'} as CSSProperties};
}

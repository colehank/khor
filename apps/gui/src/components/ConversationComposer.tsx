import {useLayoutEffect,useState,type ReactNode,type RefObject} from 'react';
import {BarSeat} from '@/components/SessionBar';
import {ConversationGlassContext} from '@/components/ConversationGlass';
import {useNarrow} from '@/hooks/use-narrow';
import '@/styles/session-layout.css';
import '@/styles/conversation-glass.css';

/** A single floating input surface. Its measured room remains in the
 * transcript, so the last answer clears the glass without moving the viewport. */
export function ConversationComposer({children,readingViewport,inline=false}:{children:ReactNode;readingViewport:RefObject<HTMLDivElement|null>;inline?:boolean}){
 const narrow=useNarrow();
 const [element,seat]=useState<HTMLDivElement|null>(null);
 useLayoutEffect(()=>{
  if(!element)return;
  const screen=element.closest<HTMLElement>('[data-session-screen]')??element.closest<HTMLElement>('[data-chat-surface]');
  if(!screen)return;
  const footer=element.closest<HTMLElement>('[data-session-composer]')??element;
  const measure=()=>{
   // The reading viewport can exclude a turn rail or a neighboring panel.
   // A portalled composer must share that viewport, not the whole deck width.
   const viewport=readingViewport.current;
   if(viewport?.getClientRects().length){
    const view=viewport.getBoundingClientRect(),frame=element.getBoundingClientRect();
    const left=view.left+viewport.clientLeft,right=left+viewport.clientWidth;
    const insets={paddingLeft:`${Math.max(0,left-frame.left)}px`,paddingRight:`${Math.max(0,frame.right-right)}px`};
    for(const key of ['paddingLeft','paddingRight'] as const)if(element.style[key]!==insets[key])element.style[key]=insets[key];
   }
   // The footer reserves reading space for the entire queue and notices.
   // Only the glass itself should pick up colour from the transcript.
   const box=footer.querySelector('[data-chat-box]')?.getBoundingClientRect();
   const bounds=box && footer.getBoundingClientRect();
   const room=`${bounds?.height ?? 0}px`;
   const glass=`${box && bounds ? bounds.bottom-box.top : 0}px`;
   const inset=`${box && bounds ? bounds.bottom-box.bottom : 0}px`;
   if(screen.style.getPropertyValue('--chat-composer-room')!==room)screen.style.setProperty('--chat-composer-room',room);
   if(screen.style.getPropertyValue('--chat-glass-room')!==glass)screen.style.setProperty('--chat-glass-room',glass);
   if(screen.style.getPropertyValue('--chat-glass-inset')!==inset)screen.style.setProperty('--chat-glass-inset',inset);
  };
  // Measuring writes the transcript's reserved room. Coalesce observer
  // notifications outside their delivery phase instead of resizing an
  // observed viewport again in the same WebKit layout cycle.
  let frame:number|undefined;
  const schedule=()=>{if(frame===undefined)frame=requestAnimationFrame(()=>{frame=undefined;measure();});};
  measure();const observer=new ResizeObserver(schedule);observer.observe(footer);
  if(readingViewport.current)observer.observe(readingViewport.current);
  const content=new MutationObserver(schedule);content.observe(footer,{childList:true,subtree:true});
  return()=>{
   if(frame!==undefined)cancelAnimationFrame(frame);
   observer.disconnect();content.disconnect();
   screen.style.removeProperty('--chat-composer-room');
   screen.style.removeProperty('--chat-glass-room');
   screen.style.removeProperty('--chat-glass-inset');
  };
 },[element,readingViewport]);
 const composer=<ConversationGlassContext.Provider value={true}><div ref={seat} data-conversation-composer data-composer-wide={!narrow||undefined}>{children}</div></ConversationGlassContext.Provider>;
 return inline ? composer : <BarSeat at="above">{composer}</BarSeat>;
}

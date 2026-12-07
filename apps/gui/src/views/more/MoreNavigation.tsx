import {useLayoutEffect,useRef,type ComponentType} from 'react';
import {Toolbar,type ToolbarItem} from 'glisse';
import {IconAppearance,IconFiles,IconInfo,IconNetwork,IconPulse,IconSessions,IconShield,IconStore} from '@/components/icons';
import type {MorePage} from '@/lib/more-navigation';
import {menu} from '@/gen/catalog';
import {moreName} from './MorePage';

type NavigationPage=Exclude<MorePage,'me'|'terminal'>;
const glyphs:Record<NavigationPage,ComponentType<{className?:string}>>={
 appearance:IconAppearance,session:IconSessions,workspace:IconFiles,connection:IconNetwork,
 security:IconShield,about:IconInfo,store:IconStore,doctor:IconPulse,
};
const groups=[['session','workspace','appearance'],['connection','security','store','doctor'],['about']] as const;

/** Genuine ToolbarItem arrays: the SDK owns each shared glass and press state. */
export function MoreNavigation({page,onPage}:{page:MorePage;onPage:(page:MorePage)=>void}){
 const root=useRef<HTMLDivElement>(null),selected=page==='terminal'?'session':page;
 useLayoutEffect(()=>{
  const toolbar=root.current,viewport=toolbar?.parentElement;
  if(!toolbar||!viewport)return;
  const reveal=()=>toolbar.querySelector<HTMLElement>(':scope > .lg-toolbar-group > [aria-pressed="true"]')?.scrollIntoView({block:'nearest',inline:'nearest'});
  reveal();
  const resize=new ResizeObserver(reveal);resize.observe(viewport);resize.observe(toolbar);
  return ()=>resize.disconnect();
 },[selected]);
 const entries=groups.map(items=>items.map(key=>{
  const Glyph=glyphs[key];
  return {label:moreName(key),pressed:selected===key,onSelect:()=>onPage(key),
   icon:<span data-more-open={key} data-more-glyph={key} data-on={selected===key} data-settings-category>
    <Glyph/><span>{moreName(key)}</span>
   </span>} satisfies ToolbarItem;
 }));
 return <div data-settings-navigation-scroll className="min-w-0 overflow-x-auto py-in">
  <Toolbar ref={root} data-settings-navigation data-khor-glisse="settings-categories" aria-label={menu.settings}
   className="w-max min-w-full justify-between gap-in" items={entries}/>
 </div>;
}

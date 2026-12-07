import type {ComponentType} from 'react';
import {SidebarContent,SidebarGroup,SidebarGroupContent,SidebarMenu,SidebarMenuButton,SidebarMenuItem} from 'glisse';
import {IconAppearance,IconChevronRight,IconFiles,IconInfo,IconNetwork,IconPulse,IconSessions,IconShield,IconStore} from '@/components/icons';
import type {MorePage} from '@/lib/more-navigation';
import {moreName} from './MorePage';
import {SideSeat} from '@/components/SideHead';
import {menu} from '@/gen/catalog';
import {walkList} from '@/lib/shortcuts';

type NavigationPage=Exclude<MorePage,'me'|'terminal'>;
const glyphs:Record<NavigationPage,ComponentType<{className?:string}>>={
 appearance:IconAppearance,session:IconSessions,workspace:IconFiles,connection:IconNetwork,
 security:IconShield,about:IconInfo,store:IconStore,doctor:IconPulse,
};
const groups=[['session','workspace','appearance'],['connection','security','store','doctor'],['about']] as const;

/** Categories belong to the Sidebar; the active page owns its Toolbar. */
export function MoreNavigation({page,narrow,onPage}:{page:MorePage;narrow:boolean;onPage:(page:MorePage)=>void}){
 const selected=page==='terminal'?'session':page;
 return <>{!narrow&&<SideSeat><h1 data-list-title className="min-w-0 flex-1 truncate text-title-lg">{menu.settings}</h1></SideSeat>}<SidebarContent data-settings-navigation data-more-list className="min-h-0 gap-group"
   onKeyDown={narrow?event=>walkList(event,'[data-more-open]'):undefined}>
  {groups.map((items,index)=><SidebarGroup key={index} data-more-group={index}>
   <SidebarGroupContent><SidebarMenu data-more-card>{items.map(key=>{
    const Glyph=glyphs[key];
    return <SidebarMenuItem key={key}><SidebarMenuButton value={key} data-more-open={key}
      data-on={selected===key} isActive={selected===key} size={narrow?'lg':'default'} onClick={()=>onPage(key)}>
     <span data-more-glyph={key}><Glyph/></span><span className="min-w-0 flex-1 truncate">{moreName(key)}</span>
     {narrow&&<IconChevronRight/>}
    </SidebarMenuButton></SidebarMenuItem>;
   })}</SidebarMenu></SidebarGroupContent>
  </SidebarGroup>)}
 </SidebarContent></>;
}

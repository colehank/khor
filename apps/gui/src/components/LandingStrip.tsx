/** Wide primary navigation uses the same SDK selection and press as mobile. */
import type {CSSProperties,ReactNode} from 'react';
import {AppMenu} from '@/components/ui/dropdown-menu';
import {GlassCircle} from '@/components/Glass';
import {NavigationTabs,useNativeNavigationChrome} from '@/components/NavigationGlass';
import {NavBadge} from '@/components/FloatNav';
import {IconMore} from '@/components/icons';
import {NavigationOverflow,navigationItems} from '@/components/NavigationOverflow';
import {gui} from '@/gen/catalog';
export type StripSeat={key:string;name:string;glyph:ReactNode;badge?:number};
export function LandingStrip({seats,more,active,moreOn,onGo,onMore,onMe,portalMenu=false}:{
  seats:StripSeat[];more:StripSeat[];active:string|null;moreOn:boolean;onGo:(key:string)=>void;onMore:()=>void;onMe:()=>void;
  portalMenu?:boolean;
}){
  const native=useNativeNavigationChrome();
  return <div data-landing-pair style={{containerType:'inline-size'}} className="flex min-w-0 flex-1 items-center justify-between gap-in">
    <NavigationTabs data-landing-strip aria-label={gui.nav} className="min-w-0" style={{'--lg-tab-width':'max(var(--gap-group),calc((100cqw - var(--glass-btn) - var(--gap-in) - 2 * var(--lg-tab-inset)) / 4))'} as CSSProperties} value={active??''} onValueChange={onGo} items={seats.map(seat=>({value:seat.key,label:<span data-rail-item data-landing={seat.key} data-on={active===seat.key} aria-label={seat.name} title={seat.name} className="relative flex items-center justify-center">{seat.glyph}<span className="sr-only">{seat.name}</span><NavBadge count={seat.badge}/></span>}))}/>
    {native||portalMenu?<NavigationOverflow seats={more} onGo={onGo} onMore={onMore} onMe={onMe}>
      {native?<button type="button" data-rail-more data-rail-item data-on={moreOn} aria-label={gui.rail_more} className="glass grid size-glass-btn flex-none place-items-center rounded-full"><IconMore/></button>:<GlassCircle data-rail-more data-on={moreOn} aria-label={gui.rail_more} tip={false}><IconMore/></GlassCircle>}
    </NavigationOverflow>:<AppMenu data-khor-glisse="navigation-menu" data-rail-more data-on={moreOn} aria-label={gui.rail_more} icon={<IconMore/>} items={navigationItems({seats:more,onGo,onMore,onMe})}/>}
  </div>;
}

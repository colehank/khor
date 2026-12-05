import type {MenuEntry} from "glisse";
import {useRef,type ReactElement} from "react";
import type {NavSeat} from "@/components/FloatNav";
import {IconGear,IconNetwork} from "@/components/icons";
import {DropdownMenu,DropdownMenuContent,DropdownMenuItem,DropdownMenuTrigger} from "@/components/ui/dropdown-menu";
import {gui,menu} from "@/gen/catalog";

export function navigationItems({seats,onGo,onMore,onMe}:{seats:NavSeat[];onGo:(key:string)=>void;onMore:()=>void;onMe:()=>void}):MenuEntry[]{
  return [
    {label:<span data-nav-me>{gui.my_khor}</span>,icon:<IconNetwork/>,onSelect:onMe},
    ...seats.map(seat=>({label:<span data-more-landing={seat.key}>{seat.name}{!!seat.badge&&<span className="ml-2 tabular-nums">{seat.badge}</span>}</span>,icon:seat.glyph,onSelect:()=>onGo(seat.key)})),
    {label:<span data-nav-more-page>{menu.settings}</span>,icon:<IconGear/>,onSelect:onMore},
  ];
}

/** Hidden landings and More are peers; each opens its own navigation. */
export function NavigationOverflow({seats,onGo,onMore,onMe,mobile=false,children,open,onOpenChange,onCloseFocus}: {
  seats:NavSeat[];onGo:(key:string)=>void;onMore:()=>void;onMe:()=>void;mobile?:boolean;children:ReactElement;open?:boolean;onOpenChange?:(open:boolean)=>void;onCloseFocus?:()=>void;
}) {
  const outside=useRef(false);
  return <DropdownMenu open={open} onOpenChange={next=>{if(next)outside.current=false;onOpenChange?.(next);}}>
    <DropdownMenuTrigger asChild>{children}</DropdownMenuTrigger>
    {/* The fifth SDK tab uses a proxy anchor inside the reserved navigation
        region. Keep this menu above the bar and let its visible owner decide
        openness; the proxy is intentionally outside that collision region. */}
    <DropdownMenuContent data-nav-menu align="end" side={mobile ? "top" : "bottom"} hideWhenDetached={!mobile}
      onInteractOutside={event=>{const tab=(event.target as HTMLElement)?.closest?.('[data-float-nav] [role=tab]');if(mobile&&tab?.querySelector('[data-nav-more]'))event.preventDefault();else outside.current=true;}}
      className="min-w-nav-menu" onCloseAutoFocus={event=>{if(outside.current){outside.current=false;event.preventDefault();return;}if(onCloseFocus){event.preventDefault();onCloseFocus();}}}>
      <DropdownMenuItem data-nav-me className="[&_svg]:size-nav-glyph" onSelect={onMe}>
        <IconNetwork/>{gui.my_khor}
      </DropdownMenuItem>
      {seats.map(seat=><DropdownMenuItem key={seat.key} data-more-landing={seat.key}
        className="[&_svg]:size-nav-glyph" onSelect={()=>onGo(seat.key)}>
        {seat.glyph}<span className="flex-1">{seat.name}</span>
        {!!seat.badge && <span className="text-caption tabular-nums text-muted-foreground">{seat.badge}</span>}
      </DropdownMenuItem>)}
      <DropdownMenuItem data-nav-more-page className="[&_svg]:size-nav-glyph" onSelect={onMore}>
        <IconGear/>{menu.settings}
      </DropdownMenuItem>
    </DropdownMenuContent>
  </DropdownMenu>;
}

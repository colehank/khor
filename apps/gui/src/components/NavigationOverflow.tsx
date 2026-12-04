import type {MenuEntry} from "glisse";
import type {ReactElement} from "react";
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
  return <DropdownMenu open={open} onOpenChange={onOpenChange} modal={!mobile}>
    <DropdownMenuTrigger asChild>{children}</DropdownMenuTrigger>
    <DropdownMenuContent data-nav-menu align="end" side={mobile ? "top" : "bottom"}
      onInteractOutside={event=>{if(mobile&&(event.target as HTMLElement)?.closest?.("[data-float-nav]"))event.preventDefault();}} sideOffset={8} className="min-w-nav-menu" onCloseAutoFocus={event=>{if(onCloseFocus){event.preventDefault();onCloseFocus();}}}>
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

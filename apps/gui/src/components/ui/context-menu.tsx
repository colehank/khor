// shadcn/ui context-menu (new-york) over Radix, vendored the same way
// `dropdown-menu.tsx` was and departing from stock in the same places:
// imports name the individual `@radix-ui/react-*` package, motion rides
// our tokens, and the parts this app has no use for (submenus, checkbox
// and radio items, shortcut) are left out rather than vendored unused.
//
// **Why a second menu primitive at all**, when the dropdown is already
// here: the trigger is the whole difference. A dropdown opens from a
// button you can see; this one opens from `contextmenu` — and, on a
// touch screen, from a 700ms press with the callout suppressed, which
// is the half a dropdown has no answer for. Both sit on the same
// `@radix-ui/react-menu` underneath, so the menu itself — roving focus,
// typeahead, escape, dismiss, collision flipping — is one implementation
// wearing two triggers, not two.
import * as React from "react";
import {Glass, ContextMenu as GlassContextMenu, type ContextMenuProps} from "glisse";
import {useOverlayPortalContainer} from "./overlay-portal";
import * as ContextMenuPrimitive from "@radix-ui/react-context-menu";

import { cn } from "@/lib/utils";
import {MenuViewport} from "./menu-viewport";
import {assignRef} from './menu-placement';
import {anotherMenuOwns,retireSdkMenu,useMenuOwner} from './menu-owner';

const ContextAnchor=React.createContext<{source:React.RefObject<HTMLElement|null>;content:React.RefObject<HTMLDivElement|null>;replaced:React.RefObject<boolean>}|null>(null);

function ContextMenu({ ...props }: React.ComponentProps<typeof ContextMenuPrimitive.Root>) {
  const source=React.useRef<HTMLElement|null>(null),content=React.useRef<HTMLDivElement|null>(null),replaced=React.useRef(false),[local,setLocal]=React.useState(false),open=props.open??local;
  const change=(next:boolean)=>{setLocal(next);props.onOpenChange?.(next);};
  useMenuOwner(open,source,()=>{replaced.current=true;content.current?.setAttribute('data-menu-superseded','');change(false);});
  React.useLayoutEffect(()=>{if(open){replaced.current=false;content.current?.removeAttribute('data-menu-superseded');}},[open]);
  const anchor=React.useMemo(()=>({source,content,replaced}),[]);
  return <ContextAnchor.Provider value={anchor}><ContextMenuPrimitive.Root data-slot="context-menu" modal={false} {...props} open={open} onOpenChange={change}/></ContextAnchor.Provider>;
}

const ContextMenuTrigger=React.forwardRef<React.ComponentRef<typeof ContextMenuPrimitive.Trigger>,React.ComponentPropsWithoutRef<typeof ContextMenuPrimitive.Trigger>>(function ContextMenuTrigger(props,ref){
  const anchor=React.useContext(ContextAnchor),bind=React.useCallback((node:HTMLSpanElement|null)=>{if(anchor)anchor.source.current=node;assignRef(ref,node);},[anchor,ref]);
  return <ContextMenuPrimitive.Trigger data-slot="context-menu-trigger" {...props} ref={bind}/>;
});

function ContextMenuContent({
  className,
  children,
  ref,onCloseAutoFocus,
  ...props
}: React.ComponentProps<typeof ContextMenuPrimitive.Content>) {
  const container = useOverlayPortalContainer();
  const anchor=React.useContext(ContextAnchor),bind=React.useCallback((node:HTMLDivElement|null)=>{if(anchor)anchor.content.current=node;assignRef(ref,node);},[anchor,ref]);
  return <ContextMenuPrimitive.Portal container={container}>
    <ContextMenuPrimitive.Content asChild data-slot="context-menu-content" data-menu-frame {...props} ref={bind}
      onCloseAutoFocus={event=>{if(anchor&&(anchor.replaced.current||anotherMenuOwns(anchor.source.current))){event.preventDefault();return;}onCloseAutoFocus?.(event);}}>
      <Glass data-khor-glisse data-glisse-component="context-menu-compat" data-glisse-exception="labelled-context-semantics"
        className={cn("z-50 min-w-40 max-w-64 overflow-hidden rounded-menu outline-none", className)}>
        <MenuViewport room="var(--radix-context-menu-content-available-height, 100dvh)">{children}</MenuViewport>
      </Glass>
    </ContextMenuPrimitive.Content>
  </ContextMenuPrimitive.Portal>;

}

function ContextMenuItem({
  className,
  ...props
}: React.ComponentProps<typeof ContextMenuPrimitive.Item>) {
  return (
    <ContextMenuPrimitive.Item
      data-slot="context-menu-item"
      className={cn(
        "relative flex min-h-menu-item cursor-default items-center gap-row rounded-menu-item px-row text-body outline-hidden select-none focus:glass-sel focus:text-foreground data-[highlighted]:glass-sel data-[highlighted]:text-foreground data-[disabled]:pointer-events-none data-[disabled]:opacity-50 [&_svg]:pointer-events-none [&_svg]:shrink-0",
        className,
      )}
      {...props}
    />
  );
}

function ContextMenuLabel({
  className,
  ...props
}: React.ComponentProps<typeof ContextMenuPrimitive.Label>) {
  return (
    <ContextMenuPrimitive.Label
      data-slot="context-menu-label"
      // Departs from stock in two places, both because this label carries
      // a sentence rather than a heading: no weight of its own (a heading
      // is what stock uses it for), and it wraps — a warning truncated to
      // one line is a warning nobody reads.
      className={cn("px-2 py-1.5 text-callout whitespace-normal", className)}
      {...props}
    />
  );
}

function ContextMenuSeparator({
  className,
  ...props
}: React.ComponentProps<typeof ContextMenuPrimitive.Separator>) {
  return (
    <ContextMenuPrimitive.Separator
      data-slot="context-menu-separator"
      className={cn("mx-row my-[5px] h-px bg-border", className)}
      {...props}
    />
  );
}

export {
  ContextMenu,
  ContextMenuTrigger,
  ContextMenuContent,
  ContextMenuItem,
  ContextMenuLabel,
  ContextMenuSeparator,
};

export const AppContextMenu = React.forwardRef<HTMLDivElement, ContextMenuProps>(function AppContextMenu(props, ref) {
  const source=React.useRef<HTMLDivElement|null>(null),[surface,setSurface]=React.useState<HTMLElement|null>(null);
  const bind=React.useCallback((node:HTMLDivElement|null)=>{source.current=node;assignRef(ref,node);},[ref]);
  useMenuOwner(!!surface,source,()=>retireSdkMenu(surface));
  React.useEffect(()=>{
    if(!surface?.parentElement)return;
    const watch=new MutationObserver(()=>{if(!surface.isConnected)setSurface(old=>old===surface?null:old);});
    watch.observe(surface.parentElement,{childList:true});return()=>watch.disconnect();
  },[surface]);
  return <GlassContextMenu ref={bind} data-slot="app-context-menu" data-khor-glisse data-glisse-component="context-menu" {...props}
    onFocusCapture={event=>{props.onFocusCapture?.(event);const card=(event.target as HTMLElement).closest<HTMLElement>('.lg-context-menu-card');if(card)setSurface(card);}}
    onOpenChange={next=>{if(next)queueMicrotask(()=>{const card=Array.from(source.current?.ownerDocument.querySelectorAll<HTMLElement>('.lg-context-menu-card[data-phase=open]')??[]).filter(card=>card.getAttribute('aria-label')===props['aria-label']).at(-1);if(card)setSurface(card);});props.onOpenChange?.(next);}}/>;
});

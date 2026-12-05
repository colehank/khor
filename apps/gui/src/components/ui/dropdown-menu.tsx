// shadcn/ui dropdown-menu (new-york) over Radix. Departures from stock:
// imports name the individual `@radix-ui/react-*` package; the tick in a
// checkbox item is our own `IconCheck` rather than the stock one (one
// family per screen — see components/icons.tsx); motion rides our tokens;
// the radio item's mark is a dot of our own rather than a second icon
// family's circle; menus share source-relative placement, including compact
// submenu pages, while Radix retains keyboard, dismissal and focus ownership.
import * as React from "react";
import {Glass, Menu, type MenuProps} from "glisse";
import {useOverlayPortalContainer} from "./overlay-portal";
import * as DropdownMenuPrimitive from "@radix-ui/react-dropdown-menu";

import { IconBack,IconCheck } from "@/components/icons";
import {gui} from '@/gen/catalog';
import { cn } from "@/lib/utils";
import {MenuViewport} from "./menu-viewport";
import {assignRef,useMenuPlacement} from './menu-placement';
import {anotherMenuOwns,retireSdkMenu,useMenuOwner} from './menu-owner';

const MenuAnchor=React.createContext<{trigger:React.RefObject<HTMLElement|null>;content:React.RefObject<HTMLDivElement|null>;replaced:React.RefObject<boolean>;open:boolean;setOpen:(open:boolean)=>void}|null>(null);
const MenuPlacement=React.createContext<(ReturnType<typeof useMenuPlacement>['placement']&{frame:React.RefObject<HTMLDivElement|null>})|null>(null);
const SubAnchor=React.createContext<{trigger:React.RefObject<HTMLDivElement|null>;open:boolean;setOpen:(open:boolean)=>void}|null>(null);

function DropdownMenuSub(props:React.ComponentProps<typeof DropdownMenuPrimitive.Sub>){
  const trigger=React.useRef<HTMLDivElement|null>(null),[local,setLocal]=React.useState(props.defaultOpen??false);
  const change=React.useCallback((open:boolean)=>{setLocal(open);props.onOpenChange?.(open);},[props.onOpenChange]);
  return <SubAnchor.Provider value={{trigger,open:props.open??local,setOpen:change}}><DropdownMenuPrimitive.Sub {...props} open={props.open??local} onOpenChange={change}/></SubAnchor.Provider>;
}
const DropdownMenuSubTrigger=React.forwardRef<React.ComponentRef<typeof DropdownMenuPrimitive.SubTrigger>,React.ComponentPropsWithoutRef<typeof DropdownMenuPrimitive.SubTrigger>>(function DropdownMenuSubTrigger(props,ref){
  const anchor=React.useContext(SubAnchor),bind=React.useCallback((node:HTMLDivElement|null)=>{if(anchor)anchor.trigger.current=node;assignRef(ref,node);},[anchor?.trigger,ref]);
  return <DropdownMenuPrimitive.SubTrigger {...props} ref={bind}/>;
});

function DropdownMenu({ ...props }: React.ComponentProps<typeof DropdownMenuPrimitive.Root>) {
  const trigger=React.useRef<HTMLElement|null>(null),content=React.useRef<HTMLDivElement|null>(null),replaced=React.useRef(false),[local,setLocal]=React.useState(props.defaultOpen??false);
  const open=props.open??local,change=React.useCallback((next:boolean)=>{setLocal(next);props.onOpenChange?.(next);},[props.onOpenChange]);
  useMenuOwner(open,trigger,()=>{replaced.current=true;content.current?.setAttribute('data-menu-superseded','');change(false);});
  React.useLayoutEffect(()=>{if(open){replaced.current=false;content.current?.removeAttribute('data-menu-superseded');}},[open]);
  const value=React.useMemo(()=>({trigger,content,replaced,open,setOpen:change}),[open,change]);
  return <MenuAnchor.Provider value={value}><DropdownMenuPrimitive.Root data-slot="dropdown-menu" modal={false} {...props} open={open}
    onOpenChange={change}/></MenuAnchor.Provider>;
}

const DropdownMenuTrigger=React.forwardRef<React.ComponentRef<typeof DropdownMenuPrimitive.Trigger>,React.ComponentPropsWithoutRef<typeof DropdownMenuPrimitive.Trigger>>(function DropdownMenuTrigger(props,ref){
  const anchor=React.useContext(MenuAnchor);
  const bind=React.useCallback((node:HTMLButtonElement|null)=>{if(anchor)anchor.trigger.current=node;assignRef(ref,node);},[anchor?.trigger,ref]);
  // In-place menus must open after the initial press is released. Otherwise
  // pointerup can hit the new option over the source and instantly select it.
  return <DropdownMenuPrimitive.Trigger data-slot="dropdown-menu-trigger" data-menu-source-open={anchor?.open||undefined} {...props} ref={bind}
    onPointerDown={event=>{props.onPointerDown?.(event);if(anchor&&event.button===0&&!event.ctrlKey)event.preventDefault();}}
    onClick={event=>{props.onClick?.(event);if(anchor&&!event.defaultPrevented&&!props.disabled&&event.button===0&&!event.ctrlKey)anchor.setOpen(!anchor.open);}}/>;
});

function DropdownMenuContent({
  className,style,ref,side,align,alignOffset,onCloseAutoFocus,hideWhenDetached=true,
  sideOffset,
  // A menu keeps 8 from the screen's edges (the audit fix plan F4.6; N22).
  collisionPadding,
  children,
  ...props
}: React.ComponentProps<typeof DropdownMenuPrimitive.Content>) {
  const container = useOverlayPortalContainer();
  const anchor=React.useContext(MenuAnchor),orphan=React.useRef<HTMLElement|null>(null),[element,setElement]=React.useState<HTMLDivElement|null>(null);
  const content=React.useMemo(()=>({current:element}),[element]);
  const {placement}=useMenuPlacement(anchor?.trigger??orphan,anchor?.open??true,align,side,content);
  const bind=React.useCallback((node:HTMLDivElement|null)=>{setElement(node);if(anchor)anchor.content.current=node;assignRef(ref,node);},[ref,anchor?.content]);
  return <DropdownMenuPrimitive.Portal container={container}>
    <DropdownMenuPrimitive.Content asChild data-slot="dropdown-menu-content" data-menu-frame
      data-menu-expansion-scope={placement.scope}
      {...props} ref={bind}
      onCloseAutoFocus={event=>{if(anchor&&(anchor.replaced.current||anotherMenuOwns(anchor.trigger.current))){event.preventDefault();return;}onCloseAutoFocus?.(event);}}
      side={placement.side} align={placement.align} alignOffset={alignOffset??placement.alignOffset} sideOffset={sideOffset??placement.sideOffset}
      collisionPadding={collisionPadding??placement.collisionPadding} updatePositionStrategy="always" hideWhenDetached={hideWhenDetached}>
      <Glass data-khor-glisse data-glisse-component="menu-compat" data-glisse-exception="rich-menu-semantics"
        style={{...placement.style,...style}} className={cn("anchored-menu z-50 min-w-40 overflow-hidden rounded-menu outline-none", className)}>
        <MenuPlacement.Provider value={{...placement,frame:content}}><MenuViewport limit="var(--menu-available-height, 60dvh)" room="var(--radix-dropdown-menu-content-available-height, 100dvh)">{children}</MenuViewport></MenuPlacement.Provider>
      </Glass>
    </DropdownMenuPrimitive.Content>
  </DropdownMenuPrimitive.Portal>;

}

/** Nested choices need the same native-dialog portal seat as their parent.
 * MenuEntry has no submenu/open-state API, so Radix owns that semantic path;
 * the surface and its optics are the actual SDK Glass. */
function DropdownMenuSubContent({className,children,style,ref,alignOffset=0,sideOffset=4,collisionPadding,...props}: React.ComponentProps<typeof DropdownMenuPrimitive.SubContent>) {
  const container=useOverlayPortalContainer();
  const placement=React.useContext(MenuPlacement),anchor=React.useContext(SubAnchor),[element,setElement]=React.useState<HTMLDivElement|null>(null);
  const compact=!!(placement&&anchor&&placement.availableWidth<2*placement.width+sideOffset);
  const [page,setPage]=React.useState<{sideOffset:number;alignOffset:number;width:number}|null>(null);
  const bind=React.useCallback((node:HTMLDivElement|null)=>{setElement(node);assignRef(ref,node);},[ref]);
  React.useLayoutEffect(()=>{
    const parent=placement?.frame.current,source=anchor?.trigger.current,panel=element;
    if(!compact||!anchor?.open||!parent||!source||!panel){setPage(null);return;}
    let active=true;
    const measure=()=>{
      if(!active)return;const box=parent.getBoundingClientRect(),at=source.getBoundingClientRect(),height=panel.offsetHeight;
      const y=parent.dataset.side==='top'?box.bottom-height:box.top,rtl=getComputedStyle(source).direction==='rtl';
      const next={width:parent.offsetWidth,sideOffset:rtl?at.left-box.left-parent.offsetWidth:box.left-at.right,alignOffset:y-at.top};
      setPage(old=>JSON.stringify(old)===JSON.stringify(next)?old:next);
    };
    parent.setAttribute('data-menu-page-away','');measure();const observer=new ResizeObserver(measure);observer.observe(panel);
    for(const animation of parent.getAnimations())void animation.finished.then(measure,()=>{});
    return()=>{active=false;observer.disconnect();parent.removeAttribute('data-menu-page-away');requestAnimationFrame(()=>{if(source.isConnected&&parent.dataset.state==='open')source.focus({preventScroll:true});});};
  },[compact,placement,anchor?.trigger,anchor?.open,element]);
  return <DropdownMenuPrimitive.Portal container={container}>
    <DropdownMenuPrimitive.SubContent asChild data-slot="dropdown-menu-sub-content" data-menu-frame data-menu-page={compact||undefined}
      sideOffset={page?.sideOffset??sideOffset} alignOffset={page?.alignOffset??alignOffset}
      collisionPadding={collisionPadding??placement?.collisionPadding??8} {...props} ref={bind}>
      <Glass data-khor-glisse data-glisse-component="menu-compat" data-glisse-exception="submenu-semantics"
        style={{...placement?.style,...style,...(page?{width:page.width}:{})}} className={cn("anchored-menu z-50 min-w-40 overflow-hidden rounded-menu outline-none",className)}>
        <MenuViewport limit="var(--menu-available-height, 60dvh)" room="var(--radix-dropdown-menu-content-available-height, 100dvh)">
          {compact&&<><DropdownMenuItem data-menu-page-back onSelect={event=>{event.preventDefault();anchor?.setOpen(false);}}><IconBack className="size-affordance"/>{gui.back}</DropdownMenuItem><DropdownMenuSeparator/></>}{children}
        </MenuViewport>
      </Glass>
    </DropdownMenuPrimitive.SubContent>
  </DropdownMenuPrimitive.Portal>;
}

function DropdownMenuItem({
  className,
  ...props
}: React.ComponentProps<typeof DropdownMenuPrimitive.Item>) {
  return (
    <DropdownMenuPrimitive.Item
      data-slot="dropdown-menu-item"
      className={cn(
        "relative flex min-h-menu-item cursor-default items-center gap-row rounded-menu-item px-row text-body outline-hidden select-none focus:bg-fill focus:text-foreground data-[highlighted]:bg-fill data-[highlighted]:text-foreground data-[disabled]:pointer-events-none data-[disabled]:opacity-50 [&_svg]:pointer-events-none [&_svg]:shrink-0",
        className,
      )}
      {...props}
    />
  );
}

function DropdownMenuCheckboxItem({
  className,
  children,
  checked,
  ...props
}: React.ComponentProps<typeof DropdownMenuPrimitive.CheckboxItem>) {
  return (
    <DropdownMenuPrimitive.CheckboxItem
      data-slot="dropdown-menu-checkbox-item"
      className={cn(
        "relative flex min-h-menu-item cursor-default items-center gap-in rounded-menu-item pr-row pl-[26px] text-body outline-hidden select-none focus:bg-fill focus:text-foreground data-[highlighted]:bg-fill data-[highlighted]:text-foreground data-[disabled]:pointer-events-none data-[disabled]:opacity-50 [&_svg]:pointer-events-none [&_svg]:shrink-0",
        className,
      )}
      checked={checked}
      {...props}
    >
      <span className="pointer-events-none absolute left-[7px] flex size-4 items-center justify-center">
        <DropdownMenuPrimitive.ItemIndicator>
          <IconCheck />
        </DropdownMenuPrimitive.ItemIndicator>
      </span>
      {children}
    </DropdownMenuPrimitive.CheckboxItem>
  );
}

const DropdownMenuRadioGroup = DropdownMenuPrimitive.RadioGroup;

/**
 * One of several mutually exclusive choices.
 *
 * **The mark is a dot, not the tick a checkbox item uses.** Sitting in
 * the same menu, the two kinds have to look different or there is no way
 * to tell that picking one of these drops the previous choice while
 * ticking a word does not.
 */
function DropdownMenuRadioItem({
  className,
  children,
  indicator = "dot",
  ...props
}: React.ComponentProps<typeof DropdownMenuPrimitive.RadioItem> & {indicator?:"dot"|"check"}) {
  return (
    <DropdownMenuPrimitive.RadioItem
      data-slot="dropdown-menu-radio-item"
      className={cn(
        "relative flex min-h-menu-item cursor-default items-center gap-in rounded-menu-item pr-row pl-[26px] text-body outline-hidden select-none focus:bg-fill focus:text-foreground data-[highlighted]:bg-fill data-[highlighted]:text-foreground data-[disabled]:pointer-events-none data-[disabled]:opacity-50",
        className,
      )}
      {...props}
    >
      <span className="pointer-events-none absolute left-[7px] flex size-4 items-center justify-center">
        <DropdownMenuPrimitive.ItemIndicator>
          {indicator==="check"?<IconCheck/>:<span className="block size-2 rounded-full bg-current" />}
        </DropdownMenuPrimitive.ItemIndicator>
      </span>
      {children}
    </DropdownMenuPrimitive.RadioItem>
  );
}

function DropdownMenuLabel({
  className,
  ...props
}: React.ComponentProps<typeof DropdownMenuPrimitive.Label>) {
  return (
    <DropdownMenuPrimitive.Label
      data-slot="dropdown-menu-label"
      className={cn("px-row pt-1.5 pb-1 text-caption text-muted-foreground", className)}
      {...props}
    />
  );
}

function DropdownMenuSeparator({
  className,
  ...props
}: React.ComponentProps<typeof DropdownMenuPrimitive.Separator>) {
  return (
    <DropdownMenuPrimitive.Separator
      data-slot="dropdown-menu-separator"
      className={cn("mx-row my-[5px] h-px bg-border", className)}
      {...props}
    />
  );
}

/** **The key an item answers to, right-aligned** (the audit fix plan
    F6.7, wide P-2): a Mac menu's key equivalent, in the third ink so
    the item's word stays the thing read. Only where the item has a key
    (`keyLabel`); an item without one shows nothing here. */
function DropdownMenuShortcut({ className, ...props }: React.ComponentProps<"span">) {
  return (
    <span
      data-slot="dropdown-menu-shortcut"
      data-menu-key
      className={cn("ml-auto pl-base text-callout tracking-wide text-tertiary", className)}
      {...props}
    />
  );
}

export {
  DropdownMenu,
  DropdownMenuTrigger,
  DropdownMenuContent,
  DropdownMenuSubContent,
  DropdownMenuSub,
  DropdownMenuSubTrigger,
  DropdownMenuLabel,
  DropdownMenuItem,
  DropdownMenuCheckboxItem,
  DropdownMenuRadioGroup,
  DropdownMenuRadioItem,
  DropdownMenuSeparator,
  DropdownMenuShortcut,
};

/** Plain action menus use the SDK controller, morph, focus and spring. Rich
 * checked/grouped/custom-trigger menus retain the explicit compatibility API. */
export const AppMenu = React.forwardRef<HTMLDivElement, MenuProps>(function AppMenu({className,...props}, ref) {
  const root=React.useRef<HTMLDivElement|null>(null),reopening=React.useRef(false),[source,setSource]=React.useState<HTMLElement|null>(null),[active,setActive]=React.useState(false),[retired,setRetired]=React.useState(false);
  const trigger=React.useMemo(()=>({current:source}),[source]);
  const {placement,refresh}=useMenuPlacement(trigger,active&&!retired,props.align);
  const claim=useMenuOwner(active&&!retired,root,()=>{setRetired(true);retireSdkMenu(root.current?.querySelector<HTMLElement>(':scope > .lg-menu-card')??null);});
  React.useLayoutEffect(()=>{if(!active)setRetired(false);},[active]);
  React.useEffect(()=>{
    if(!root.current)return;
    const sync=()=>{
      // SDK material/context updates can replace the trigger DOM node.
      const button=root.current?.querySelector<HTMLElement>(':scope > button')??null;setSource(old=>old===button?old:button);
      const card=root.current?.querySelector<HTMLElement>(':scope > .lg-menu-card');
      const showing=card?.dataset.phase==='open'||card?.dataset.phase==='leaving'||button?.getAttribute('aria-expanded')==='true';
      // Reopening an exit reuses the SDK's mounted card. Its mount-only focus
      // setup won't run again, so return focus to that same live menu.
      if(reopening.current&&card?.dataset.phase==='open'){reopening.current=false;card.querySelector<HTMLElement>('.lg-menu-item:not(:disabled)')?.focus({preventScroll:true});}
      setActive(old=>old===showing?old:showing);
    };
    const watch=new MutationObserver(sync);watch.observe(root.current!,{subtree:true,childList:true,attributes:true,attributeFilter:['aria-expanded','data-phase']});sync();return()=>watch.disconnect();
  },[source]);
  const bind=React.useCallback((node:HTMLDivElement|null)=>{root.current=node;setSource(node?.querySelector<HTMLElement>(':scope > button')??null);assignRef(ref,node);},[ref]);
  return <Menu {...props} ref={bind} data-slot="app-menu" data-khor-glisse data-glisse-component="menu"
    data-menu-retired={retired||undefined}
    data-menu-expansion-scope={placement.scope}
    align={placement.align==='center'?'end':placement.align} style={{...placement.style,...props.style}}
    onClickCapture={event=>{props.onClickCapture?.(event);const button=root.current?.querySelector<HTMLElement>(':scope > button');if(!event.defaultPrevented&&button?.contains(event.target as Node)){if(button.getAttribute('aria-expanded')!=='true'){const card=root.current?.querySelector<HTMLElement>(':scope > .lg-menu-card');reopening.current=card?.dataset.phase==='leaving';card?.removeAttribute('data-menu-superseded');setRetired(false);claim();}if(button===source)refresh();else setSource(button);}}}
    className={cn('khor-glisse-menu',className)}/>;
});

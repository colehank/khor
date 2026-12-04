// shadcn/ui dropdown-menu (new-york) over Radix. Departures from stock:
// imports name the individual `@radix-ui/react-*` package; the tick in a
// checkbox item is our own `IconCheck` rather than the stock one (one
// family per screen — see components/icons.tsx); motion rides our tokens;
// the radio item's mark is a dot of our own rather than a second icon
// family's circle; and the parts this app has no use for yet (submenus,
// shortcut) are left out rather than vendored unused.
import * as React from "react";
import {Glass, Menu, type MenuProps} from "glisse";
import {useOverlayPortalContainer} from "./overlay-portal";
import * as DropdownMenuPrimitive from "@radix-ui/react-dropdown-menu";

import { IconCheck } from "@/components/icons";
import { cn } from "@/lib/utils";
import {MenuViewport} from "./menu-viewport";

function DropdownMenu({ ...props }: React.ComponentProps<typeof DropdownMenuPrimitive.Root>) {
  return <DropdownMenuPrimitive.Root data-slot="dropdown-menu" {...props} />;
}

function DropdownMenuTrigger({
  ...props
}: React.ComponentProps<typeof DropdownMenuPrimitive.Trigger>) {
  return <DropdownMenuPrimitive.Trigger data-slot="dropdown-menu-trigger" {...props} />;
}

/**
 * **A menu stops above what is under it** (V15): 8 from the screen's
 * edges, and on the narrow face 8 above the bottom bar (or the safe area
 * where no bar is drawn) — measured when it opens, since the bar floats.
 */
function bottomRoom(): number {
  if (typeof document === "undefined" || !document.documentElement.hasAttribute("data-narrow")) return 8;
  const bar = [...document.querySelectorAll<HTMLElement>("[data-float-nav]")].find(
    (e) => e.getClientRects().length > 0 && !e.closest("[data-screen-under]"),
  );
  if (bar) return Math.max(8, window.innerHeight - bar.getBoundingClientRect().top + 8);
  const safe = Number.parseFloat(getComputedStyle(document.documentElement).getPropertyValue("--safe-bottom")) || 0;
  return safe + 8;
}

function DropdownMenuContent({
  className,
  sideOffset = 4,
  // A menu keeps 8 from the screen's edges (the audit fix plan F4.6; N22).
  collisionPadding,
  children,
  ...props
}: React.ComponentProps<typeof DropdownMenuPrimitive.Content>) {
  const container = useOverlayPortalContainer();
  return <DropdownMenuPrimitive.Portal container={container}>
    <DropdownMenuPrimitive.Content asChild data-slot="dropdown-menu-content" data-menu-frame
      sideOffset={sideOffset} collisionPadding={collisionPadding ?? {top:8,left:8,right:8,bottom:bottomRoom()}} {...props}>
      <Glass data-khor-glisse data-glisse-component="menu-compat" data-glisse-exception="rich-menu-semantics"
        className={cn("z-50 min-w-40 overflow-hidden rounded-menu outline-none", className)}>
        <MenuViewport room="var(--radix-dropdown-menu-content-available-height, 100dvh)">{children}</MenuViewport>
      </Glass>
    </DropdownMenuPrimitive.Content>
  </DropdownMenuPrimitive.Portal>;

}

/** Nested choices need the same native-dialog portal seat as their parent.
 * MenuEntry has no submenu/open-state API, so Radix owns that semantic path;
 * the surface and its optics are the actual SDK Glass. */
function DropdownMenuSubContent({className,children,sideOffset=4,collisionPadding,...props}: React.ComponentProps<typeof DropdownMenuPrimitive.SubContent>) {
  const container=useOverlayPortalContainer();
  return <DropdownMenuPrimitive.Portal container={container}>
    <DropdownMenuPrimitive.SubContent asChild data-slot="dropdown-menu-sub-content" data-menu-frame
      sideOffset={sideOffset} collisionPadding={collisionPadding??{top:8,left:8,right:8,bottom:bottomRoom()}} {...props}>
      <Glass data-khor-glisse data-glisse-component="menu-compat" data-glisse-exception="submenu-semantics"
        className={cn("z-50 min-w-40 overflow-hidden rounded-menu outline-none",className)}>
        <MenuViewport room="var(--radix-dropdown-menu-content-available-height, 100dvh)">{children}</MenuViewport>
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
  return <Menu ref={ref} data-slot="app-menu" data-khor-glisse data-glisse-component="menu" className={cn('khor-glisse-menu',className)} {...props}/>;
});

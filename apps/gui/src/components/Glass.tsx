import { forwardRef, type ComponentProps, type ReactElement } from "react";
import { Button as GlisseButton, Toolbar as GlisseToolbar } from "glisse";

import { Tooltip, TooltipContent, TooltipTrigger } from "@/components/ui/tooltip";
import { useCoarse } from "@/hooks/use-coarse";
import { cn } from "@/lib/utils";

type Tip = { tip?: string | false; tipSide?: "top" | "bottom" };
function tipped(button: ReactElement, tip: string | false | undefined, label: unknown, side: "top" | "bottom" = "bottom") {
  const words = tip === false ? null : (tip ?? (typeof label === "string" ? label : null));
  if (!words) return button;
  return <Tooltip><TooltipTrigger asChild>{button}</TooltipTrigger><TooltipContent side={side}>{words}</TooltipContent></Tooltip>;
}

type Size = { size?: "head" };
type GlassButtonProps = Omit<ComponentProps<typeof GlisseButton>, "size">;

export const GlassCircle = forwardRef<HTMLButtonElement, GlassButtonProps & Size & Tip>(function GlassCircle(
  { className, type = "button", size, tip, tipSide, children, ...props }, ref,
) {
  const coarse = useCoarse();
  return tipped(<GlisseButton ref={ref} type={type} data-slot="button" data-glass-circle data-khor-glisse=""
    data-size-context={size} size={coarse ? "lg" : "md"} icon={children}
    className={cn("khor-glisse-control flex-none", className)} {...props} />,
    tip, props["aria-label"], tipSide);
});

/** Descriptor groups use one SDK glass capsule with native toolbar motion. */
export const GlassToolbar = forwardRef<HTMLDivElement, ComponentProps<typeof GlisseToolbar>>(function GlassToolbar({className,...props},ref) {
  return <GlisseToolbar ref={ref} data-khor-glisse="" className={cn("khor-glisse-control flex-none",className)} {...props}/>;
});

/** Complex children keep their actual refs, triggers and native event payloads.
 * SDK custom toolbar slots compose their individual SDK controls. */
export function GlassCapsule({ className, size, children, ...props }: ComponentProps<"div"> & Size) {
  return <GlassToolbar data-glass-capsule data-size-context={size} className={className}
    items={[<div className="flex min-w-0 items-center gap-xxs">{children}</div>]} {...props}/>;
}

export const GlassItem = forwardRef<HTMLButtonElement, GlassButtonProps & { on?: boolean } & Tip>(
  function GlassItem({ className, type = "button", on, tip, tipSide, children, ...props }, ref) {
    const coarse = useCoarse();
    const text = typeof children === "string" || typeof children === "number";
    return tipped(<GlisseButton ref={ref} type={type} data-slot="button" data-glass-item data-khor-glisse=""
      data-on={on || undefined} aria-pressed={on} tint={on ? "var(--rail-on-ink)" : undefined}
      icon={text ? undefined : children} size={coarse ? "lg" : "md"} className={cn("khor-glisse-control flex-none", className)}
      {...props}>{text ? children : undefined}</GlisseButton>,tip,props["aria-label"],tipSide);
  },
);

import * as React from "react";
import { Slot } from "@radix-ui/react-slot";
import { Button as GlisseButton } from "glisse";
import { cva, type VariantProps } from "class-variance-authority";

import { cn } from "@/lib/utils";
import { useCoarse } from "@/hooks/use-coarse";

// The application vocabulary remains semantic. Glisse owns the geometry,
// material, focus and press motion; these variants aren't CSS skins.
const buttonVariants = cva("", {
  variants: {
    variant: { default: "", primary: "", secondary: "", ghost: "", destructive: "", link: "", glass: "", filled: "" },
    size: { default: "", sm: "", md: "", lg: "", icon: "", auto: "" },
  },
  defaultVariants: { variant: "default", size: "default" },
});

export type ButtonProps = React.ComponentProps<"button"> & VariantProps<typeof buttonVariants> & {
  asChild?: boolean;
  compactTouch?: boolean;
  icon?: React.ReactNode;
  loading?: boolean;
  tint?: string;
};

const Button = React.forwardRef<HTMLButtonElement, ButtonProps>(function Button({
  className, variant = "default", size = "default", asChild = false,
  compactTouch = false, icon, loading, children, ...props
}, ref) {
  const coarse = useCoarse();
  // Inline links/composed anchors retain their actual native element.
  if (asChild || variant === "link") {
    const Component = asChild ? Slot : "button";
    return <Component ref={ref} data-slot="button" data-khor-native="inline-action"
      className={cn("inline-flex items-center gap-xxs text-body underline-offset-4 hover:underline focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-ring", className)}
      {...props}>{children}</Component>;
  }
  const iconOnly = size === "icon" && icon === undefined;
  return <GlisseButton ref={ref} data-slot="button" data-khor-glisse=""
    data-compact-primary={compactTouch ? variant === "primary" ? "brand" : "neutral" : undefined}
    variant={variant === "primary" || variant === "filled" ? "filled" : "glass"}
    destructive={variant === "destructive"}
    size={size === "sm" || size === "md" || size === "lg" ? size : coarse ? "lg" : "md"}
    icon={iconOnly ? children : icon}
    loading={loading ?? (props["aria-busy"] === true || props["aria-busy"] === "true")}
    className={cn("khor-glisse-control", className)} {...props}>
    {iconOnly ? undefined : children}
  </GlisseButton>;
});

export { Button, buttonVariants };

import {createContext, forwardRef, useContext, type ComponentProps} from 'react';
import {Glass, Button as GlassButton, type GlassProps} from 'glisse';
import {Tooltip, TooltipContent, TooltipTrigger} from '@/components/ui/tooltip';
import {cn} from '@/lib/utils';

/** Only the floating conversation uses this material. Notes and terminal
 * controls retain their own layout and interaction owners. */
export const ConversationGlassContext = createContext(false);
export const useConversationGlass = () => useContext(ConversationGlassContext);
/** Keep text and the native editor out of the filtered material's backing
 * layer. The decoration alone receives blur/refraction; the existing root
 * still owns layout, measurement, focus and gestures. */
export const ConversationGlass = forwardRef<HTMLDivElement,GlassProps>(function ConversationGlass(
  {children,className,variant,interactive,tint,...props},ref,
){
  return <div {...props} ref={ref} className={cn('conversation-glass',className)}>
    <Glass data-session-glass-material data-session-glass-decoration aria-hidden="true" variant={variant} interactive={interactive} tint={tint}/>
    {children}
  </div>;
});

type CircleProps=ComponentProps<'button'>&{tip?:string|false;tipSide?:'top'|'bottom';size?:'head'};
/** The same material on round conversation controls, with the existing
 * Khor geometry and tooltip. Other pages keep their own glass controls. */
export const ConversationGlassCircle=forwardRef<HTMLButtonElement,CircleProps>(function ConversationGlassCircle(
  {children,className,tip,tipSide='bottom',size,...props},ref,
){
  const words=tip===false?null:tip??props['aria-label'];
  const button=<GlassButton {...props} ref={ref} data-slot="button" data-glass-circle data-session-glass data-session-glass-material
    className={cn('grid flex-none place-items-center rounded-full text-foreground focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-ring',size==='head'?'size-head-ctl':'size-glass-btn',className)}>{children}</GlassButton>;
  return words?<Tooltip><TooltipTrigger asChild>{button}</TooltipTrigger><TooltipContent side={tipSide}>{words}</TooltipContent></Tooltip>:button;
});

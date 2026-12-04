import {forwardRef,useSyncExternalStore,type ComponentProps} from 'react';
import {Glass,Button as GlassButton} from 'glisse';
import {GlassCircle} from '@/components/Glass';
import {Tooltip,TooltipContent,TooltipTrigger} from '@/components/ui/tooltip';
import {onWindowSurface} from '@/lib/window-surface';
import {cn} from '@/lib/utils';
import '@/styles/navigation-glass.css';

const nativeChrome=()=>typeof document!=='undefined'&&document.documentElement.hasAttribute('data-window-transparent')&&document.documentElement.hasAttribute('data-window-native-chrome');
const serverChrome=()=>false;

/** Khor's navigation owns repeated-click folding, overflow triggers and
 * selection travel. Its independent Glisse backing supplies the material;
 * the native Sequoia window keeps its established material path. */
export const NavigationGlass=forwardRef<HTMLElement,ComponentProps<'nav'>>(function NavigationGlass({children,className,...props},ref){
  const native=useSyncExternalStore(onWindowSurface,nativeChrome,serverChrome);
  return <nav {...props} ref={ref} data-navigation-glass data-navigation-glass-native={native||undefined}
    className={cn('relative isolate',native&&'glass',className)}>
    {!native&&<Glass data-navigation-glass-material data-navigation-glass-decoration aria-hidden="true"/>}
    {children}
  </nav>;
});

type CircleProps=ComponentProps<typeof GlassCircle>;
export const NavigationGlassCircle=forwardRef<HTMLButtonElement,CircleProps>(function NavigationGlassCircle({children,className,tip,tipSide='bottom',size,...props},ref){
  const native=useSyncExternalStore(onWindowSurface,nativeChrome,serverChrome);
  if(native)return <GlassCircle {...props} ref={ref} className={className} tip={tip} tipSide={tipSide} size={size}>{children}</GlassCircle>;
  const words=tip===false?null:tip??props['aria-label'];
  const button=<GlassButton {...props} ref={ref} data-slot="button" data-glass-circle data-navigation-glass data-navigation-glass-material
    className={cn('grid flex-none place-items-center rounded-full text-foreground focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-ring',size==='head'?'size-head-ctl':'size-glass-btn',className)}>{children}</GlassButton>;
  return words?<Tooltip><TooltipTrigger asChild>{button}</TooltipTrigger><TooltipContent side={tipSide}>{words}</TooltipContent></Tooltip>:button;
});

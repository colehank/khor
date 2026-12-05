import {forwardRef, useContext, useImperativeHandle, useLayoutEffect, useRef, type ComponentProps} from 'react';
import {ScrollArea as GlisseScrollArea} from 'glisse';
import {ListReadingRegistrationContext} from '@/hooks/use-list-reading';
import {ownGlisseScrollbar} from '@/lib/glisse-scroll';

/** One native reading viewport. SDK edges and its scrollbar observe that
 * viewport; refs, events, virtual rows and scroll memory all address it.
 * The fixed band's measured depth is inherited, never padded a second time
 * by the legacy header fade. className/style size the SDK's outer frame. */
export const ScrollArea=forwardRef<HTMLDivElement,ComponentProps<typeof GlisseScrollArea>>(
  function ScrollArea(props,ref){
    const view=useRef<HTMLDivElement>(null);
    const register=useContext(ListReadingRegistrationContext);
    useImperativeHandle(ref,()=>view.current!,[]);
    useLayoutEffect(()=>{
      const element=view.current;
      if(!element)return;
      register?.(element);
      const release=ownGlisseScrollbar(element);
      return ()=>{release();register?.(null);};
    },[register]);
    return <GlisseScrollArea data-glisse-scroll-edges="" data-glisse-backdrop="" {...props} ref={view}/>;
  },
);

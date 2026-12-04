import {createContext, forwardRef, useContext} from 'react';
import {Glass, type GlassProps} from 'glisse';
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
    <Glass data-session-glass-material aria-hidden="true" variant={variant} interactive={interactive} tint={tint}/>
    {children}
  </div>;
});

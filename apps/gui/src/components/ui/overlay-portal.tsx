import {createContext,useContext} from 'react';

/** Rich pickers that need Radix's listbox/menu semantics must live inside
 * the owning native dialog's top layer, rather than its inert page. */
export const OverlayPortalContext=createContext<HTMLElement|null>(null);
export function useOverlayPortalContainer(){
  return useContext(OverlayPortalContext)??undefined;
}

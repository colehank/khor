import {createContext, useContext} from 'react';
import {Glass} from 'glisse';

/** Only the floating conversation uses this material. Notes and terminal
 * controls retain their own layout and interaction owners. */
export const ConversationGlassContext = createContext(false);
export const useConversationGlass = () => useContext(ConversationGlassContext);
export {Glass as ConversationGlass};

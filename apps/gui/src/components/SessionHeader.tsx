import {useLayoutEffect} from 'react';
import {TabAvatar} from '@/browse/TabStrip';
import {PillFace} from '@/components/ContentDeck';
import {DeckBand} from '@/components/DeckBand';
import {Button as GlassButton} from 'glisse';
import {ConversationGlass} from '@/components/ConversationGlass';
import {Tooltip, TooltipContent, TooltipTrigger} from '@/components/ui/tooltip';
import {band} from '@/lib/scroll-edge';
import {IconBack} from '@/components/icons';
import type {SessionHeaderProps} from '@/components/SessionBar';
import {gui} from '@/gen/catalog';
import '@/styles/session-layout.css';
import '@/styles/conversation-glass.css';

export function SessionHeader({barRef,onBack,children,hidden,faces,active,onFocus,onOpenContent,onOverview,onNew}:SessionHeaderProps){
  useLayoutEffect(() => {
    if (!hidden) return band(barRef.current);
  }, [barRef, hidden]);
  return <header ref={barRef} data-band={!hidden || undefined} data-band-reach data-band-material="glass" data-session-bar data-session-deck data-session-header style={hidden?{visibility:'hidden'}:undefined}>
    <Tooltip><TooltipTrigger asChild><GlassButton data-slot="button" data-lab-model-back data-glass-circle data-session-glass aria-label={gui.back} onClick={onBack} icon={<IconBack/>}/></TooltipTrigger><TooltipContent side="bottom">{gui.back}</TooltipContent></Tooltip>
    <ConversationGlass data-deck-pill data-session-glass variant="regular" className="flex h-glass-btn min-w-0 flex-1 items-center rounded-full px-glass-pad">
    {!hidden && <DeckBand placement="header" faces={faces} active={active} onFocus={onFocus}
      onTitle={onOpenContent} onOverview={onOverview} onNew={onNew}
      renderFace={face=><>
        <PillFace data-session-avatar aria-hidden="true"><TabAvatar f={face} bare="size-tab-face" seat="tab"/></PillFace>
        <span data-session-header-title className="min-w-0 truncate">{face.label}</span>
      </>}/>}
    </ConversationGlass>
    {children}
  </header>;
}

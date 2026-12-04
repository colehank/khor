/** One desktop content toolbar, retained across picker, file and webpage. */
import {useCallback,type ReactNode} from 'react';
import {NavigationGlass} from '@/components/NavigationGlass';
import {Toolbar} from 'glisse';
import {ContentScope} from '@/components/ContentScope';
import {GlassCircle} from '@/components/Glass';
import {IconBack,IconClose} from '@/components/icons';
import {gui} from '@/gen/catalog';
import type {ContentSource} from '@/hooks/use-content-navigation';
import {band} from '@/lib/scroll-edge';

export function ContentToolbar({kind,source,onSource,children,actions,progress,onClose,onBack,pinned=false,bareLocation=false}:{
  kind:'picker'|'file'|'page'|'commit';source:ContentSource;onSource:(source:ContentSource)=>void;
  children:ReactNode;actions?:ReactNode;progress?:ReactNode;onClose?:()=>void;onBack?:()=>void;pinned?:boolean;bareLocation?:boolean;
}) {
  const bind=useCallback((head:HTMLDivElement|null)=>{
    const locateLanding=kind==='page'?()=>head?.parentElement?.querySelector<HTMLElement>(':scope > [data-content-page-landing]')??null:undefined;
    return band(head,locateLanding);
  },[kind]);
  const entries:ReactNode[]=[<ContentScope key="scope" value={source} onChange={onSource} segmented/>];
  const columns=['auto'];
  if(onBack){entries.push(<GlassCircle key="back" data-content-back aria-label={gui.back} tipSide="top" onClick={onBack}><IconBack/></GlassCircle>);columns.push('auto');}
  entries.push(<NavigationGlass key="location" decoration bare={bareLocation} data-content-location-layer className="content-location-pill relative">{children}{progress}</NavigationGlass>);columns.push('minmax(0,1fr)');
  if(actions){entries.push(actions);columns.push('auto');}
  if(onClose){entries.push(<GlassCircle key="close" data-content-close disabled={pinned} aria-label={gui.close_tab} tipSide="top" onClick={onClose}><IconClose/></GlassCircle>);columns.push('auto');}
  return <Toolbar ref={bind} data-khor-glisse="content-toolbar" data-band data-content-toolbar={kind} data-content-page-bar={kind==='page'||undefined} className="session-content-location-bar" style={{display:'grid',gridTemplateColumns:columns.join(' ')}} items={entries}/>;
}

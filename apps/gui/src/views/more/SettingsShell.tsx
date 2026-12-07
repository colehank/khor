import {useCallback,useLayoutEffect,useMemo,useRef,useState,type ReactNode,type RefObject} from 'react';
import {SettingsChrome,type SettingsLeave} from './settings-chrome';
import {MoreNavigation} from './MoreNavigation';
import {SettingsToolbar} from './MorePage';
import type {MorePage} from '@/lib/more-navigation';
import {menu} from '@/gen/catalog';
import {WINDOW_DRAG} from '@/components/shell';

/** One settings destination, with the SDK category groups above the active
 * pane. Hiding the app sidebar retains its width and reading position. */
export function SettingsShell({page,onPage,onExit,backRef,caption,children}: {
  page:MorePage;onPage:(page:MorePage)=>void;onExit:()=>void;
  backRef:RefObject<(()=>void)|null>;caption?:ReactNode;children:ReactNode;
}) {
  const [seat,setSeat]=useState<HTMLDivElement|null>(null);
  const guard=useRef<SettingsLeave|undefined>(undefined),exitOwner=useRef(onExit);
  exitOwner.current=onExit;
  const request=useCallback((proceed:()=>void)=>guard.current ? guard.current(proceed) : proceed(),[]);
  const exit=useCallback(()=>request(()=>exitOwner.current()),[request]);
  const register=useCallback((back:()=>void,beforeLeave?:SettingsLeave)=>{
    backRef.current=back;guard.current=beforeLeave;
    return ()=>{
      if(backRef.current===back)backRef.current=exit;
      if(guard.current===beforeLeave)guard.current=undefined;
    };
  },[backRef,exit]);
  useLayoutEffect(()=>{
    if(!backRef.current)backRef.current=exit;
    const escape=(event:KeyboardEvent)=>{
      if(event.key!=='Escape'||event.defaultPrevented||event.isComposing||event.metaKey||event.ctrlKey||event.altKey||event.shiftKey)return;
      if([...document.querySelectorAll('dialog[open],[role="menu"],[role="listbox"]')].some(node=>node.getClientRects().length&&!node.closest('[inert],[aria-hidden="true"]')))return;
      event.preventDefault();event.stopImmediatePropagation();backRef.current?.();
    };
    // Fields and menus handle Escape first; the shell owns the remaining back.
    window.addEventListener('keydown',escape);
    return ()=>{window.removeEventListener('keydown',escape);backRef.current=null;};
  },[backRef,exit]);
  const chrome=useMemo(()=>({seat,exit,register}),[seat,exit,register]);
  return <SettingsChrome.Provider value={chrome}>
    <section data-settings-shell aria-label={menu.settings} className="flex h-full min-h-0 min-w-0 flex-col bg-background">
      <header data-settings-window-head {...WINDOW_DRAG} className="mx-auto flex w-full max-w-[calc(var(--measure)+2*var(--page-inset))] flex-none flex-col px-(--page-inset)">
        <div className="flex min-h-pane-head min-w-0 items-center">
          <div ref={setSeat} data-settings-head-seat className="min-w-0 flex-1 self-stretch empty:hidden"/>
          <div data-settings-head-fallback className="min-w-0 flex-1 self-stretch"><SettingsToolbar title={menu.settings} onBack={exit}/></div>
          {caption&&<span role="status" className="max-w-measure truncate ps-in text-caption text-tertiary">{caption}</span>}
        </div>
        <MoreNavigation page={page} onPage={next=>{if(next!==page)request(()=>onPage(next));}}/>
      </header>
      <div data-settings-pane className="min-h-0 min-w-0 flex-1">{children}</div>
    </section>
  </SettingsChrome.Provider>;
}

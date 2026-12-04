import {useLayoutEffect,useState} from 'react';
import {createRoot} from 'react-dom/client';
import {PopupButton} from '../../src/components/ui/popup-button';

const choices=[
  {value:'regular',label:'标准玻璃',note:'柔化背景，保留边缘折射'},
  {value:'clear',label:'清透玻璃',note:'背景更清楚，复杂背景下小字较难读'},
  {value:'frost',label:'柔雾玻璃',note:'保留模糊与亮边，关闭折射'},
];
function GlassTools(){
  const [value,setValue]=useState('regular');
  useLayoutEffect(()=>{
    const apply=()=>{
      for(const surface of document.querySelectorAll<HTMLElement>('[data-session-glass-material]')){
        const variant=value==='clear'?'clear':'regular';
        if(surface.dataset.variant!==variant)surface.dataset.variant=variant;
        if(value==='frost'){
          if(surface.dataset.glisseRefraction!=='off')surface.dataset.glisseRefraction='off';
        }else if(surface.hasAttribute('data-glisse-refraction'))surface.removeAttribute('data-glisse-refraction');
      }
    };
    apply();const observer=new MutationObserver(apply);
    observer.observe(document.body,{childList:true,subtree:true});
    return()=>observer.disconnect();
  },[value]);
  return <aside data-lab-glass-tools aria-label="Lab 材质对比" className="fixed right-row z-30 flex items-center gap-in rounded-lg bg-popover px-row py-in text-popover-foreground shadow-float"
    style={{top:'calc(var(--safe-top) + var(--glass-btn) + 2 * var(--gap-row))'}}>
    <span className="text-caption text-muted-foreground">Lab · 材质</span>
    <PopupButton label="材质" value={value} onPick={setValue} choices={choices} mark={{'data-lab-glass-choice':''}}/>
  </aside>;
}
/** Lab only: compare the same mounted conversation without replacing the
 * editor, changing its draft or moving the reading position. */
export function mountGlassTools(){
  const host=document.createElement('div');host.dataset.labGlassHost='';document.body.append(host);
  const root=createRoot(host);root.render(<GlassTools/>);
  window.addEventListener('pagehide',()=>{root.unmount();host.remove();},{once:true});
}

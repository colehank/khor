import {useLayoutEffect,useState} from 'react';
import {createRoot} from 'react-dom/client';
import {PopupButton} from '../../src/components/ui/popup-button';
import './glass-tools.css';

const choices=[
  {value:'clear',label:'清透玻璃',note:'背景更清楚，复杂背景下小字较难读'},
  {value:'light',label:'轻透玻璃',note:'清透与标准之间，稍微柔化背景'},
  {value:'medium',label:'均衡玻璃',note:'轻透与柔透之间，保留通透并稍增柔化'},
  {value:'balanced',label:'柔透玻璃',note:'更柔和的背景，文字更容易辨认'},
  {value:'mist',label:'薄雾玻璃',note:'轻底色、较强模糊，保留背景色彩'},
  {value:'regular',label:'标准玻璃',note:'柔化背景，采用较厚染色'},
  {value:'frost',label:'柔雾玻璃',note:'保留模糊与亮边，关闭折射'},
];
function GlassTools(){
  const [value,setValue]=useState('medium');
  const [edge,setEdge]=useState('original');
  useLayoutEffect(()=>{
    const previousEdge=document.documentElement.dataset.labGlassEdge;
    document.documentElement.dataset.labGlassEdge=edge;
    const frames=new Set<number>();
    const nextFrame=(run:()=>void)=>{const frame=requestAnimationFrame(()=>{frames.delete(frame);run()});frames.add(frame)};
    const apply=()=>{
      for(const surface of document.querySelectorAll<HTMLElement>('[data-session-glass-material],[data-navigation-glass-material]')){
        if(surface.closest('[inert]'))continue;
        if(surface.dataset.labGlassMaterial===value&&surface.dataset.labGlassEdge===edge)continue;
        surface.dataset.labGlassMaterial=value;
        surface.dataset.labGlassEdge=edge;
        const variant=value==='clear'?'clear':'regular';
        if(surface.dataset.variant!==variant)surface.dataset.variant=variant;
        // Refit through the public switch so WebKit's drawn rim also reads
        // the new material. A CSS change alone only updates native frosting.
        surface.dataset.glisseRefraction='off';
        if(value!=='frost')nextFrame(()=>nextFrame(()=>{
          if(surface.isConnected&&surface.dataset.labGlassMaterial===value)surface.removeAttribute('data-glisse-refraction');
        }));
      }
    };
    apply();const observer=new MutationObserver(apply);
    observer.observe(document.body,{childList:true,subtree:true});
    return()=>{
      observer.disconnect();for(const frame of frames)cancelAnimationFrame(frame);
      if(previousEdge===undefined)delete document.documentElement.dataset.labGlassEdge;
      else document.documentElement.dataset.labGlassEdge=previousEdge;
    };
  },[value,edge]);
  return <aside data-lab-glass-tools data-lab-glass-style={value} aria-label="Lab 材质对比" className="fixed right-row z-30 flex items-center gap-in rounded-lg bg-popover px-row py-in text-popover-foreground shadow-float"
    style={{top:'calc(var(--safe-top) + var(--glass-btn) + 2 * var(--gap-row))'}}>
    <span className="text-caption text-muted-foreground">Lab · 材质</span>
    <PopupButton label="材质" value={value} onPick={setValue} choices={choices} mark={{'data-lab-glass-choice':''}}/>
    <PopupButton label="边缘" value={edge} onPick={setEdge} choices={[
      {value:'original',label:'原有边缘'},
      {value:'enhanced',label:'增强边缘'},
    ]} mark={{'data-lab-glass-edge-choice':''}}/>
  </aside>;
}
/** Lab only: compare the same mounted conversation without replacing the
 * editor, changing its draft or moving the reading position. */
export function mountGlassTools(){
  const host=document.createElement('div');host.dataset.labGlassHost='';document.body.append(host);
  const root=createRoot(host);root.render(<GlassTools/>);
  window.addEventListener('pagehide',()=>{root.unmount();host.remove();},{once:true});
}

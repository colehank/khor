import {useLayoutEffect,useRef,type RefObject} from 'react';

type Mark={el:HTMLElement;x:number;y:number;width:number;height:number;cell?:string;tint:string};
type Scene=ReturnType<typeof measure>;

// Read screen coordinates before the zoom, then again after the scroll
// anchor has been restored. A session and its parent have distinct keys.
function measure(view:HTMLElement){
  const canvas=view.querySelector<HTMLElement>('[data-map-canvas]')!;
  const origin=canvas.getBoundingClientRect(),frame=view.getBoundingClientRect();
  const counts=new Map<string,Mark>(),disks=new Map<string,Mark>(),axes=new Map<string,Mark>();
  function mark(el:HTMLElement,cell?:string):Mark{
    const box=el.getBoundingClientRect();
    const tint=el.closest<HTMLElement>('[role=group]')?.style.getPropertyValue('--agent-color')??'';
    return {el,x:box.left+box.width/2,y:box.top+box.height/2,width:box.width,height:box.height,cell,tint};
  }
  for(const button of canvas.querySelectorAll<HTMLElement>('[data-map-cell]')){
    counts.set(button.dataset.mapCell!,mark(button.firstElementChild as HTMLElement));
  }
  const offsets=new Map<HTMLElement,DOMRect>();
  for(const pack of canvas.querySelectorAll<HTMLElement>('[data-map-pack],[data-map-expansion]'))offsets.set(pack,pack.getBoundingClientRect());
  for(const button of canvas.querySelectorAll<HTMLElement>('[data-map-node]')){
    // Skip layout reads for offscreen history, including named sessions.
    const parent=offsets.get(button.parentElement!)??origin;
    const x=parent.left+parseFloat(button.style.left);
    const y=parent.top+parseFloat(button.style.top);
    const pad=Math.max(parseFloat(button.style.width),parseFloat(button.style.height));
    if(x<frame.left-pad||x>frame.right+pad||y<frame.top-pad||y>frame.bottom+pad)continue;
    disks.set(button.dataset.mapNode!,mark(button.querySelector<HTMLElement>('.session-map-disk')!,button.dataset.mapParent));
  }
  for(const axis of view.querySelectorAll<HTMLElement>('[data-map-column],[data-map-workspace]')){
    const {mapColumn,mapWorkspace}=axis.dataset;
    axes.set(mapColumn?'agent:'+mapColumn:'dir:'+mapWorkspace,mark(axis));
  }
  return {canvas,origin,frame,counts,disks,axes};
}

function move(from:Mark,to:Mark){
  return (from.x-to.x)+'px '+(from.y-to.y)+'px';
}

function transition(before:Scene,after:Scene){
  const style=getComputedStyle(after.canvas);
  const duration=parseFloat(style.getPropertyValue('--dur-420'));
  const easing=style.getPropertyValue('--ease-move').trim();
  const animations=new Set<Animation>();
  const play=(el:Element,frames:Keyframe[],trace=false)=>{
    const animation=el.animate(frames,{duration,easing,fill:trace?'forwards':'none'});
    animations.add(animation);
    animation.addEventListener('finish',()=>animations.delete(animation),{once:true});
    return animation;
  };
  const visible=(p:Mark)=>p.y>=after.frame.top-40&&p.y<=after.frame.bottom+40
    &&p.x>=after.frame.left-40&&p.x<=after.frame.right+40;

  // Animate only the glyphs. The final hit targets, focus and tab order
  // are already in place, even when another gesture interrupts this one.
  for(const [key,to] of after.axes){
    const from=before.axes.get(key);
    if(from&&(visible(from)||visible(to))){
      const dx=to.el.hasAttribute('data-map-column')?from.x-to.x:0;
      play(to.el,[{translate:dx+'px '+(from.y-to.y)+'px'},{}]);
    }
  }
  for(const [key,to] of after.disks){
    const split=!before.disks.has(key);
    const from=before.disks.get(key)??before.counts.get(to.cell!);
    if(from)play(to.el,[{translate:move(from,to),...(split?{scale:.28,opacity:0}:{})},{}]);
    else play(to.el,[{opacity:0},{}]);
    const label=to.el.closest('button')?.querySelector('.session-map-name');
    if(label)play(label,[{opacity:0},{opacity:0,offset:.4},{}]);
  }
  for(const [key,to] of after.counts){
    if(!visible(to))continue;
    const from=before.counts.get(key);
    if(from)play(to.el,[{translate:move(from,to)},{}]);
    else if(before.disks.size)play(to.el,[{opacity:0,scale:.5},{opacity:0,scale:.65,offset:.46},{}]);
  }
  // Only marks leaving the React tree need a temporary, noninteractive
  // image. Never copy a button, a session title or a preview binding.
  const layer=after.canvas.querySelector<HTMLElement>('[data-map-traces]')!;
  // Counts and session nodes can coexist. A retained count must never
  // leave a second copy over its own disclosure button.
  const leave=(from:Mark,to?:Mark)=>{
    if(!visible(from))return;
    const trace=from.el.cloneNode(true) as HTMLElement;
    trace.style.setProperty('--agent-color',from.tint);
    trace.style.left=(from.x-after.origin.left-from.width/2)+'px';
    trace.style.top=(from.y-after.origin.top-from.height/2)+'px';
    layer.append(trace);
    const animation=play(trace,to
      ?[{}, {translate:move(to,from),scale:.28,opacity:0}]
      :[{}, {scale:.65,opacity:0,offset:.48}, {scale:.65,opacity:0}],true);
    animation.onfinish=()=>trace.remove();
  };
  for(const [key,from] of before.counts)if(!after.counts.has(key))leave(from);
  for(const [key,from] of before.disks)if(!after.disks.has(key))leave(from,after.counts.get(from.cell!));
  return ()=>{
    for(const animation of animations)animation.cancel();
    layer.replaceChildren();
  };
}

export function useMapMotion(viewport:RefObject<HTMLDivElement|null>){
  const snapshot=useRef<Scene|null>(null);
  const cancel=useRef<(()=>void)|null>(null);
  useLayoutEffect(()=>()=>cancel.current?.(),[]);
  useLayoutEffect(()=>{
    const before=snapshot.current;
    if(!before)return;
    snapshot.current=null;
    const view=viewport.current;
    if(view?.querySelector('[data-map-canvas]'))cancel.current=transition(before,measure(view));
  });
  return ()=>{
    const view=viewport.current;
    snapshot.current=view?.querySelector('[data-map-canvas]')&&!window.matchMedia('(prefers-reduced-motion: reduce)').matches
      ?measure(view):null;
    cancel.current?.();
    cancel.current=null;
  };
}

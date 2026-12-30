type Row = {
  load:(signal:AbortSignal)=>Promise<string>;
  show:(text:string)=>void;
  revision:string;
  pending?:AbortController;
};

// One observer and one idle timer for the whole list. A queue of visible
// elements, rather than promises, lets a fast scroll discard work for free.
export function createImportExcerpts(){
  const cache=new Map<string,string>();
  const rows=new Map<Element,Row>();
  const visible=new Set<Element>();
  let observer:IntersectionObserver|undefined;
  let viewport:HTMLElement|null=null;
  let idle:number|undefined;
  let running=0;

  function remove(element:Element,row:Row){
    if(rows.get(element)!==row)return;
    row.pending?.abort();
    observer?.unobserve(element);
    visible.delete(element);
    rows.delete(element);
    if(rows.size)return;
    observer?.disconnect();
    observer=undefined;
    viewport?.removeEventListener('scroll',settle);
    viewport=null;
    document.removeEventListener('visibilitychange',settle);
    clearTimeout(idle);
    idle=undefined;
  }

  function pump(){
    if(idle!==undefined||document.hidden)return;
    for(const element of visible){
      if(running>=2)return;
      const row=rows.get(element);
      if(!row||row.pending)continue;
      const request=new AbortController();
      row.pending=request;
      running++;
      const timeout=window.setTimeout(()=>request.abort(),5000);
      void row.load(request.signal).then(text=>{
        if(request.signal.aborted)return;
        cache.set(row.revision,text);
        if(cache.size>96)cache.delete(cache.keys().next().value!);
        row.show(text);
      },()=>{/* An unavailable excerpt never blocks explicit preview. */}).finally(()=>{
        clearTimeout(timeout);
        running--;
        if(row.pending===request){
          row.pending=undefined;
          remove(element,row);
        }
        pump();
      });
    }
  }

  function settle(){
    clearTimeout(idle);
    idle=window.setTimeout(()=>{idle=undefined;pump();},150);
  }

  function watch(element:HTMLElement,root:HTMLElement|null,row:Row){
    if(cache.has(row.revision)){
      row.show(cache.get(row.revision)!);
      return;
    }
    if(!observer){
      viewport=root;
      observer=new IntersectionObserver((entries,owner)=>{
        if(owner!==observer)return;
        for(const entry of entries){
          const row=rows.get(entry.target);
          if(!row)continue;
          if(entry.isIntersecting&&entry.intersectionRatio>=.1)visible.add(entry.target);
          else{
            visible.delete(entry.target);
            row.pending?.abort();
            row.pending=undefined;
          }
        }
        if(visible.size)settle();
      },{root,threshold:.1});
      root?.addEventListener('scroll',settle,{passive:true});
      document.addEventListener('visibilitychange',settle);
    }
    rows.set(element,row);
    observer.observe(element);
    return ()=>remove(element,row);
  }
  return {watch};
}

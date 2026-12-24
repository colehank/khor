import {useEffect,useRef,useState} from 'react';
import type {AcpResource,AcpTool} from '@/lib/acp-view';
import {historyApi} from '@/lib/history-api';
import {readHistoricalTool} from '@/lib/history-tools';
import {acquireHistoryMedia,cachedHistoryMedia} from '@/lib/history-media';
import {historyRecordFailure} from '@/lib/history-record-presentation';
import {useHistoryForeground} from '@/hooks/use-history-foreground';
import {AgentResource} from '@/components/ai-elements/resource';
import {HistoryRecordStatus} from './HistoryRecordStatus';

import {publicToolMedia} from '@/lib/chat-media';
export {publicToolMedia} from '@/lib/chat-media';

// Only the number of public results is known before their bodies arrive.
// Match the responsive image box, with bounded DOM even for large batches.
export const INLINE_MEDIA_LIMIT = 8;
export function PendingToolMedia({count = 1, error, onRetry}: {
 count?: number;
 error?: ReturnType<typeof historyRecordFailure>;
 onRetry: () => void;
}){
 return <>{Array.from({length: error ? 1 : Math.min(count || 1, INLINE_MEDIA_LIMIT)}, (_, index) =>
  <div key={index} className="grid aspect-[4/3] w-full max-w-sm place-items-center rounded-md bg-fill">
   {index === 0 && <HistoryRecordStatus error={error} onRetry={onRetry}/>}
  </div>
 )}</>;
}

export function HistoricalToolMedia({id,binding,tool,onOpenFile,existing=[]}:{id:string;binding:string;tool:AcpTool;onOpenFile:(path:string)=>void;existing?:readonly AcpResource[]}){
 const host=useRef<HTMLDivElement>(null),[near,setNear]=useState<boolean|null>(null),visible=useHistoryForeground();
 const key=JSON.stringify(['media',id,binding,tool.sourceTool?.selected_cursor??tool.sourceTool?.cursor,tool.sourceTool?.summary.media_revision??tool.sourceTool?.summary.position??tool.sourceRecords,tool.id]);
 const [state,setState]=useState<{key:string;tool?:AcpTool;error?:ReturnType<typeof historyRecordFailure>}>(),[attempt,retry]=useState(0);
 const cached=visible&&near!==false?cachedHistoryMedia(key):null;
 const active=visible&&(near===true||!!cached);
 useEffect(()=>{if(!host.current)return;const observer=new IntersectionObserver(([entry])=>setNear(entry.isIntersecting),{root:host.current.closest('[data-chat-scroll]'),rootMargin:'100% 0%'});observer.observe(host.current);return()=>observer.disconnect()},[]);
 useEffect(()=>{
  setState(undefined);if(!active)return;
  let current=true;
  const lease=acquireHistoryMedia(key,async signal=>{
   const source=historyApi(id,binding);
   try{return await readHistoricalTool(source,tool,tool.sourceRecords??[],signal,true)}finally{void source.dispose()}
  });
  void lease.promise.then(body=>{if(current)setState({key,tool:body})}).catch(error=>{if(current)setState({key,error:historyRecordFailure(error)})});
  return()=>{current=false;lease.release();};
 },[key,active,attempt]);
 const current=active?(state?.key===key?state:cached?{key,tool:cached}:undefined):undefined;
 const media=current?.tool?publicToolMedia(current.tool).filter(item=>!existing.some(other=>item.uri&&item.uri===other.uri||item.data&&item.data===other.data)):undefined;
 return <div ref={host} data-chat-result-media className="flex min-w-0 flex-col gap-row py-in">
  {media?media.map((item,index)=><AgentResource key={index} item={item} onOpenFile={onOpenFile}/>):
   <PendingToolMedia count={tool.sourceTool?.summary.media_count} error={current?.error} onRetry={()=>retry(x=>x+1)}/>}
 </div>;
}

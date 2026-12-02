import {useCallback,useEffect,useRef,useState} from 'react';
import type {HistoryRecordRef} from '@/gen/bindings/HistoryRecordRef';
import type {AcpItem} from '@/lib/acp-view';
import type {HistoryItem} from '@/lib/history-paint';
import {historyApi} from '@/lib/history-api';
import {admitHistoryRecord,retainHistoryRecord} from '@/lib/history-record-budget';
import type {HistoryExportControl} from '@/hooks/use-history-export';
import {emptyHistoryRecords,historyRecordFailure,presentHistoryRecord} from '@/lib/history-record-presentation';
import {SessionStatusLine} from '@/components/ai-elements/SessionStatusLine';
import {AgentContent} from '@/components/ai-elements/content';
import {Markdown} from '@/components/Markdown';
import {Button} from '@/components/ui/button';
import {gui} from '@/gen/catalog';

/** The source, decoded media and in-flight work belong to this visible
 * record, not a second transcript cache. Offscreen records release all three. */
export function HistoryRecordContent({id,binding,reference,exporter,onOpenFile,owner,existingTools,onTools,requested,onTurnMount,emptyRecords,measuredHeight}:{
 id:string;binding:string;reference:HistoryRecordRef;exporter:HistoryExportControl;onOpenFile:(path:string)=>void;
 emptyRecords:ReturnType<typeof emptyHistoryRecords>;measuredHeight:number;
 onTurnMount?:(element:HTMLDivElement|null)=>void;
 requested:boolean;owner:string;existingTools:ReadonlySet<string>;onTools:(owner:string,reference:HistoryRecordRef,items:AcpItem[],full:boolean)=>void;
}){
 const host=useRef<HTMLDivElement>(null),[visible,setVisible]=useState(false),[attempt,setAttempt]=useState(0);
 const attach=useCallback((element:HTMLDivElement|null)=>{host.current=element;onTurnMount?.(element);},[onTurnMount]);
 const [items,setItems]=useState<HistoryItem[]|null>(null),[error,setError]=useState<ReturnType<typeof historyRecordFailure>|null>(null);
 const [emptyRecord,setEmptyRecord]=useState<string|null>(null);
 const empty=emptyRecord===reference.cursor || emptyRecords.has(reference);
 const active=!empty&&(visible||requested);
 const tools=useRef(onTools);tools.current=onTools;
 const [reservedHeight,setReservedHeight]=useState(measuredHeight);
 const [expanded,setExpanded]=useState<ReadonlySet<string>>(new Set());
 useEffect(()=>{
  if(!host.current)return;
  const root=host.current.closest('[data-chat-scroll]');
  const observer=new IntersectionObserver(entries=>{
   const next=entries.some(entry=>entry.isIntersecting);
   if(!next&&host.current)setReservedHeight(host.current.getBoundingClientRect().height);
   setVisible(next);
  },{root,rootMargin:'100% 0%'});
  observer.observe(host.current);return()=>observer.disconnect();
 },[]);
 useEffect(()=>{
  setItems(null);setError(null);if(!active)return;
  const stop=new AbortController(),source=historyApi(id,binding);
  let release: (()=>void)|null=null;let settled:AcpItem[]=[];
  void (async()=>{const leave=await admitHistoryRecord(stop.signal);try{
    const value=await presentHistoryRecord(source,reference,stop.signal,undefined,emptyRecords.remember);
    if(!stop.signal.aborted&&!value.length){setEmptyRecord(reference.cursor);return;}
    if(!stop.signal.aborted){
      release=retainHistoryRecord(value);
      settled=value.filter((item):item is HistoryItem&AcpItem=>item.who!=='sys');
      tools.current(owner,reference,settled,true);
      setItems(value);
    }
  }finally{leave();}})().catch(failure=>{
   if(!stop.signal.aborted)setError(historyRecordFailure(failure));
  }).finally(()=>{void source.dispose();});
  return()=>{stop.abort();release?.();tools.current(owner,reference,settled,false);void source.dispose();};
 },[id,binding,reference.cursor,reference.start,reference.end,reference.item,active,attempt,owner,emptyRecords]);
 if(empty)return null;
 const displayed=items?.filter(item=>item.who!=='tool'||!existingTools.has(item.id));
 const content=!!displayed?.length || !!error;
 // An unresolved record can be bookkeeping with no public output. Only
 // reserve a height that this actual record has already occupied.
 return <div ref={attach} data-history-record-content aria-busy={active && !items && !error}
   style={{minHeight:!items&&!error ? reservedHeight || undefined : undefined}} className={content ? "py-in" : undefined}>
  {error&&<p role="status" className="text-caption text-muted-foreground">
   {error==='read' ? gui.history_read_failed : error==='limit' ? gui.history_record_preview_limit : gui.history_record_unsupported}
   {error==='read' ? <Button size="sm" variant="ghost" onClick={()=>setAttempt(value=>value+1)}>{gui.region_retry}</Button>
    : error!=='partial' && exporter.available && <Button size="sm" variant="ghost" disabled={exporter.busy} onClick={()=>exporter.run(reference)}>{gui.history_export}</Button>}
  </p>}
  {displayed?.map(item=>item.who==='sys'?<SessionStatusLine key={item.historyKey} text={item.text} severity={item.severity}/>:item.who==='user'?
   <div key={item.historyKey} role="article" aria-label="你" className="py-row"><Markdown text={item.text}/></div>:
   <AgentContent key={item.historyKey} item={item} streaming={false} active={false} onOpenFile={onOpenFile}
    open={item.who==='tool'&&expanded.has(item.id)} onOpenChange={shown=>{if(item.who==='tool')setExpanded(now=>{const next=new Set(now);if(shown)next.add(item.id);else next.delete(item.id);return next;});}}/>)}
 </div>;
}

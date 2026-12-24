import {messageAttachments,messageAttachmentText} from '@/lib/message-attachments';
import {useHistoryForeground} from '@/hooks/use-history-foreground';
import {HistoricalTool} from './HistoricalTool';
import {HistoricalToolGroup} from './HistoricalToolGroup';
import {summaryTool,toolPosition,toolPositionKey} from '@/lib/history-tools';
import {agentReplies,groupAgentActivity,transcriptBody} from '@/lib/acp-view';
import {ThoughtDisclosure} from '@/components/ai-elements/agent';
import {useCallback,useEffect,useRef,useState} from 'react';
import type {HistoryRecordRef} from '@/gen/bindings/HistoryRecordRef';
import type {AcpItem} from '@/lib/acp-view';
import type {HistoryItem} from '@/lib/history-paint';
import {historyApi} from '@/lib/history-api';
import {admitHistoryRecord} from '@/lib/history-record-budget';
import {acquireHistoryRecordMedia,cachedHistoryRecordMedia} from '@/lib/history-media';
import {emptyHistoryRecords,historyRecordFailure,presentHistoryRecord} from '@/lib/history-record-presentation';
import {SessionStatusLine} from '@/components/ai-elements/SessionStatusLine';
import {AgentContent} from '@/components/ai-elements/content';
import {UserChatMessage} from '@/views/UserChatMessage';
import {HistoryRecordStatus} from './HistoryRecordStatus';
import {historyReadAuthorityChanged,readHistoryWithRetry} from '@/lib/history-read-retry';

/** Visible records own their source reads. Standalone attachments also use
 * the shared bounded media cache across virtual-row retirement and revisits. */
export function HistoryRecordContent({id,binding,reference,onOpenFile,machine,shown,owner,existingTools,onTools,requested,onTurnMount,emptyRecords,measuredHeight}:{
 id:string;binding:string;machine:string;shown:string;reference:HistoryRecordRef;onOpenFile:(path:string)=>void;
 emptyRecords:ReturnType<typeof emptyHistoryRecords>;measuredHeight:number;
 onTurnMount?:(element:HTMLDivElement|null)=>void;
 requested:boolean;owner:string;existingTools:ReadonlySet<string>;onTools:(owner:string,reference:HistoryRecordRef,items:AcpItem[],full:boolean)=>void;
}){
 const host=useRef<HTMLDivElement>(null),[visible,setVisible]=useState<boolean|null>(null),[attempt,setAttempt]=useState(0);
 const attach=useCallback((element:HTMLDivElement|null)=>{host.current=element;onTurnMount?.(element);},[onTurnMount]);
 const key=JSON.stringify([owner,reference.cursor,reference.start,reference.end,reference.item]);
 const [record,setRecord]=useState<{key:string;items:HistoryItem[]}|null>(null),[error,setError]=useState<ReturnType<typeof historyRecordFailure>|null>(null);
 const [emptyRecord,setEmptyRecord]=useState<string|null>(null);
 const empty=emptyRecord===reference.cursor || emptyRecords.has(reference);
 const foreground=useHistoryForeground();
 const cached=foreground&&!empty&&visible!==false?cachedHistoryRecordMedia(key):null;
 const active=foreground&&!empty&&(visible===true||requested||!!cached);
 const items=active?(record?.key===key?record.items:cached):null;
 const tools=useRef(onTools);tools.current=onTools;
 const [reservedHeight,setReservedHeight]=useState(measuredHeight);
 const [groupOpen,setGroupOpen]=useState<ReadonlySet<number>>(new Set());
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
  setRecord(null);setError(null);if(!active)return;
  let current=true,settled:AcpItem[]=[];
  const lease=acquireHistoryRecordMedia(key,async signal=>{
   const leave=await admitHistoryRecord(signal),source=historyApi(id,binding);
   try{
    let meta;
    try{
      meta=await readHistoryWithRetry(()=>source.activity(reference.cursor,{kind:'ranges',positions:[toolPosition(reference)]},signal),signal);
    }catch(error){if(historyReadAuthorityChanged(error))throw error;}
    if(signal.aborted)throw new Error('已取消读取');
    const handled=meta?.read.state==='ready'&&!meta.read.more&&meta.read.handled.some(p=>p.start<=reference.start&&p.end>=reference.end);
    let value:HistoryItem[]=handled?meta!.tools.map(tool=>{const p=tool.summary.selected,record={...p,cursor:tool.selected_cursor,missing_start:false,missing_end:false};return {...summaryTool(tool),historyKey:`${p.start}:${p.item}:tool`,historyEntries:[`${p.start}:${p.item}`],historyRecords:[{entry:`${p.start}:${p.item}`,record}],sourceRecords:[record]}}):await presentHistoryRecord(source,reference,signal,undefined,emptyRecords.remember,true);
    const positions=value.flatMap(item=>item.who==='tool'?(item.sourceRecords??[]).map(toolPosition):[]);
    if(positions.length){
      try{
        const indexed=await readHistoryWithRetry(()=>source.activity(reference.cursor,{kind:'locate',positions:positions.slice(0,128)},signal),signal);
        if(indexed?.read.state==='ready')value=value.map(item=>{if(item.who!=='tool')return item;const descriptor=indexed.tools.find(tool=>tool.summary.id===item.id);return descriptor?{...item,sourceTool:descriptor,title:descriptor.summary.title,kind:descriptor.summary.kind,status:descriptor.summary.status}:item;});
      }catch(error){if(historyReadAuthorityChanged(error))throw error;}
    }
    if(signal.aborted)throw new Error('已取消读取');
    return transcriptBody(value);
   }finally{leave();void source.dispose();}
  });
  void lease.promise.then(value=>{
    if(!current)return;
    if(!value.length){setEmptyRecord(reference.cursor);return;}
    settled=value.filter((item):item is HistoryItem&AcpItem=>item.who!=='sys');
    tools.current(owner,reference,settled,true);
    setRecord({key,items:value});
  }).catch(failure=>{
   if(current)setError(historyRecordFailure(failure));
  });
  return()=>{current=false;lease.release();tools.current(owner,reference,settled,false);};
 },[id,binding,key,active,attempt,owner,emptyRecords]);
 if(empty)return null;
 const represented=new Set(items?.flatMap(item=>item.who==='tool'&&existingTools.has(item.id)&&item.sourceTool?[toolPositionKey(item.sourceTool.summary.span.position)]:[])??[]);
 const displayed=items?.filter(item=>item.who!=='tool'||!existingTools.has(item.id)&&(!item.sourceTool||!represented.has(toolPositionKey(item.sourceTool.summary.span.position))));
 const attachments=messageAttachments(displayed??[],reference.item===null);
 const pending=reservedHeight>1&&!items&&!error;
 const content=!!displayed?.length || !!error;
 const activity=groupAgentActivity(displayed??[]);
 const {finished}=agentReplies(displayed??[]);
 const render=(item:HistoryItem,index:number)=>attachments.groups.has(index)?<UserChatMessage key={item.historyKey} text={messageAttachmentText(displayed!,attachments.groups.get(index)!)} resources={attachments.groups.get(index)!.resources} machine={machine} shown={shown} atMs={item.atMs} onOpenFile={onOpenFile}/>:item.who==='tool'?<HistoricalTool key={item.historyKey} id={id} binding={binding} tool={item} references={item.sourceRecords??[reference]} open={expanded.has(item.id)} onOpenChange={shown=>setExpanded(previous=>{const next=new Set(previous);if(shown)next.add(item.id);else next.delete(item.id);return next})} onOpenFile={onOpenFile}/>:item.who==='sys'?<SessionStatusLine key={item.historyKey} text={item.text} severity={item.severity}/>:item.who==='user'?<UserChatMessage key={item.historyKey} text={item.text} machine={machine} shown={shown} atMs={item.atMs} onOpenFile={onOpenFile}/>:
   <AgentContent key={item.historyKey} item={item} streaming={false} active={false}
     finishedReply={finished.has(item) && item.who==='agent' && (item.completeMessage || item.semantic==='final_answer' || item.semantic==='answer')}
     onOpenFile={onOpenFile} open={false} onOpenChange={()=>{}}/>;

 // An unresolved record can be bookkeeping with no public output. Only
 // reserve a height that this actual record has already occupied.
 return <div ref={attach} data-history-record-content aria-busy={active && !items && !error}
   style={{minHeight:!items&&!error ? reservedHeight || undefined : undefined}} className={content ? "py-in" : undefined}>
  {pending&&<HistoryRecordStatus error={undefined} onRetry={()=>setAttempt(value=>value+1)}/>}
  {error&&<HistoryRecordStatus error={error} onRetry={()=>setAttempt(value=>value+1)}/>}
  {displayed?.map((item,index)=>{
   const owner=attachments.owner.get(index);if(owner!==undefined&&owner!==index)return null;
   if(item.who!=='tool'&&item.who!=='thought')return render(item,index);
   const group=activity.groups.get(index);
   if(!group||group.kind==='permissions')return activity.owner.has(index)?null:render(item,index);
   const change=(shown:boolean)=>setGroupOpen(previous=>{const next=new Set(previous);if(shown)next.add(index);else next.delete(index);return next});
   if(group.kind==='thoughts')return <ThoughtDisclosure key={item.historyKey} active={false} open={groupOpen.has(index)} onOpenChange={change}>
     {groupOpen.has(index)&&group.indices.map(i=>render(displayed[i],i))}
   </ThoughtDisclosure>;
   // The record only becomes visible after its tool lookup settles.
   return <HistoricalToolGroup key={item.historyKey} pending={false} id={id} binding={binding} activity={group}
     open={groupOpen.has(index)} onOpenChange={change}
     onOpenFile={onOpenFile} openTools={expanded} renderItem={i=>render(displayed[i],i)}/>;
  })}
 </div>;
}

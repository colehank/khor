import {useHistoryForeground} from '@/hooks/use-history-foreground';
import {useEffect,useLayoutEffect,useMemo,useRef,useState,type ReactNode} from 'react';
import type {AcpResource,AcpTool,ToolActivity} from '@/lib/acp-view';
import type {HistoryTool} from '@/gen/bindings/HistoryTool';
import type {HistoryEntry} from '@/gen/bindings/HistoryEntry';
import type {HistoryPage} from '@/gen/bindings/HistoryPage';
import type {ToolPosition} from '@/gen/bindings/ToolPosition';
import {historyApi} from '@/lib/history-api';
import {historyReader,type HistoryReaderState} from '@/lib/history-reader';
import {historyEntries} from '@/lib/history-window';
import {historicalToolGroup,summaryTool,toolPositionKey} from '@/lib/history-tools';
import {useHistoryPrefetch} from '@/hooks/use-history-prefetch';
import {AgentActivityDisclosure} from '@/components/ai-elements/agent';
import {VirtualRows,useVirtualRows} from '@/components/VirtualRows';
import {HistoricalTool} from './HistoricalTool';
import {HistoricalToolMedia,INLINE_MEDIA_LIMIT,PendingToolMedia,publicToolMedia} from './HistoricalToolMedia';
import {historyMediaLayout,rememberHistoryMediaLayout} from '@/lib/history-media';
import {AgentResource} from '@/components/ai-elements/resource';
import {Button} from '@/components/ui/button';
import {gui} from '@/gen/catalog';

type DirectoryEntry=HistoryEntry&{directoryTool:HistoryTool};
function ToolDirectory({id,binding,descriptor,onOpenFile,openTools,active=false,mediaOnly=false,existing=[]}:{
 mediaOnly?:boolean;existing?:readonly AcpResource[];active?:boolean;id:string;binding:string;descriptor:HistoryTool;onOpenFile:(path:string)=>void;openTools:ReadonlySet<string>
}){
 const visible=useHistoryForeground();
 const host=useRef<HTMLDivElement|null>(null),root=useRef<HTMLElement|null>(null),reader=useRef<ReturnType<typeof historyReader>|null>(null),readingLatest=useRef(false);
 const [state,setState]=useState<HistoryReaderState|null>(null),[near,setNear]=useState(true);
 const [opened,setOpened]=useState<ReadonlySet<string>>(new Set(openTools));
 const {span}=descriptor.summary;
 const epoch=JSON.stringify([id,binding,mediaOnly,mediaOnly?[span.media_count,span.media_revision]:descriptor.cursor,toolPositionKey(span.position)]);
 const retainedHeight=mediaOnly&&!state?.loaded?historyMediaLayout(epoch):undefined;
 useEffect(()=>{
  const source=historyApi(id,binding);let stopped=false;
  const group=span.position;
  const actor=historyReader({...source,cacheKey:JSON.stringify([source.cacheKey,'activity',descriptor.cursor,group,mediaOnly]),page:async(cursor:string|null,newer=false,signal?:AbortSignal):Promise<HistoryPage|null>=>{
   const boundary:ToolPosition|null=cursor?JSON.parse(cursor):null;
   const backwards=!!boundary&&!newer;
   const page=await source.activity(descriptor.cursor,{kind:'tools',group,contiguous:true,backwards,after:boundary,...(mediaOnly?{media_only:true}:{})},signal);
   if(!page)return null;if(page.read.state!=='ready')throw new Error('Tool directory unavailable');
   const entries:DirectoryEntry[]=page.tools.map(directoryTool=>{const s=directoryTool.summary;return{key:toolPositionKey(s.position),starts_message:true,record:null,tool_deferred:s.detail,directoryTool,frame:{kind:'note',update:{update:{sessionUpdate:'tool_call',toolCallId:s.id,title:s.title,kind:s.kind,status:s.status}}}}});
   const first=entries[0]?.directoryTool.summary.position,last=entries.at(-1)?.directoryTool.summary.position;
   return{entries,references:[],older:backwards?(page.read.more&&first?JSON.stringify(first):null):(boundary&&first?JSON.stringify(first):null),newer:last?JSON.stringify(last):cursor??'null',has_more:backwards||page.read.more,reset:false,encoded_bytes:new TextEncoder().encode(JSON.stringify(entries)).length+256};
  }},next=>{if(!stopped){if(next.authorityChanged)window.dispatchEvent(new Event('khor:read-authority-changed'));setState(previous=>mediaOnly&&previous?.loaded&&!next.loaded&&!next.authorityChanged?previous:next)}},()=>true,{schedule:(run,delay)=>window.setTimeout(run,delay),cancel:timer=>window.clearTimeout(timer)},false);
  reader.current=actor;void actor.start();
  return()=>{stopped=true;if(reader.current===actor)reader.current=null;void actor.dispose()};
 },[epoch]);
 useEffect(()=>{if(!host.current)return;const observer=new IntersectionObserver(([entry])=>setNear(entry.isIntersecting),{root:root.current,rootMargin:'200% 0%'});observer.observe(host.current);return()=>observer.disconnect()},[epoch]);
 useEffect(()=>{if(visible)reader.current?.resume();else reader.current?.pause()},[visible,epoch]);
 const entries=useMemo(()=>state?historyEntries(state.window) as DirectoryEntry[]:[],[state?.window]);
 useLayoutEffect(()=>{
  const element=host.current;
  if(!mediaOnly||!state?.loaded||!element)return;
  const observer=new ResizeObserver(([entry])=>rememberHistoryMediaLayout(epoch,entry.contentRect.height));
  observer.observe(element);
  return()=>observer.disconnect();
 },[epoch,mediaOnly,state?.loaded]);
 const renderEntry=(entry:DirectoryEntry)=>{
   const tool=summaryTool(entry.directoryTool),key=entry.key;
   if(mediaOnly)return <HistoricalToolMedia key={key} id={id} binding={binding} tool={tool} onOpenFile={onOpenFile} existing={existing}/>;
   return <HistoricalTool key={key} id={id} binding={binding} tool={tool} active={active} open={opened.has(key)||opened.has(tool.id)}
      onOpenChange={shown=>setOpened(previous=>{const next=new Set(previous);next.delete(tool.id);if(shown)next.add(key);else next.delete(key);return next})} onOpenFile={onOpenFile}/>
 };
 // The enclosing chat already virtualizes short, complete media groups.
 // A second virtualizer would attach another scroll owner just to show a photo.
 const inline=mediaOnly&&entries.length<=INLINE_MEDIA_LIMIT&&!state?.window.older&&state?.window.latest;
 const retry=()=>{void reader.current?.retry()};
 return <div ref={node=>{host.current=node;root.current=node?.closest<HTMLElement>('[data-chat-scroll]')??null;}} data-history-tool-directory style={retainedHeight&&!state?.error?{minHeight:retainedHeight}:undefined}>
  {!state?.loaded&&!state?.error&&(mediaOnly&&!retainedHeight
   ? Array.from({length:Math.min(span.media_count??1,INLINE_MEDIA_LIMIT)},(_,index)=>
      <div key={index} className="py-in"><PendingToolMedia onRetry={retry}/></div>)
   : <p role="status" className="text-caption text-muted-foreground">{gui.history_loading}</p>)}
  {!!state?.error&&<p role="status" className="text-caption text-muted-foreground">{gui.history_read_failed}<Button size="sm" variant="ghost" onClick={retry}>{gui.region_retry}</Button></p>}
  {state?.loaded&&(inline ? entries.map(renderEntry) :
   <PagedToolRows entries={entries} mediaOnly={mediaOnly} root={root} reader={reader} readingLatest={readingLatest}
     state={near&&visible?state:null}>{renderEntry}</PagedToolRows>)}
 </div>;
}
function PagedToolRows({entries,mediaOnly,root,reader,readingLatest,state,children}:{
 entries:DirectoryEntry[];mediaOnly:boolean;root:React.RefObject<HTMLElement|null>;
 reader:React.RefObject<ReturnType<typeof historyReader>|null>;readingLatest:React.RefObject<boolean>;
 state:HistoryReaderState|null;children:(entry:DirectoryEntry)=>ReactNode;
}){
 const rows=useVirtualRows(entries,item=>item.key,mediaOnly?320:68,{scrollSelector:'[data-chat-scroll]',follow:false,positioned:true,sharedScroll:true});
 const {waiting}=useHistoryPrefetch(root,state,(_preserve,current)=>!!reader.current?.older(current),current=>!!reader.current?.newer(current),readingLatest,
  ()=>({top:(rows.virtualizer.scrollOffset??0)-rows.virtualizer.options.scrollMargin,bottom:rows.virtualizer.getDistanceFromEnd(),firstRow:entries[0]?.key,lastRow:entries.at(-1)?.key}));
 return <>
  <VirtualRows items={entries} rows={rows}>{children}</VirtualRows>
  {waiting&&<p role="status" className="text-caption text-muted-foreground">{gui.history_loading}</p>}
 </>;
}
export function HistoricalToolGroup({id,binding,activity,completed=false,open,onOpenChange,onOpenFile,openTools,renderItem,active=false,complete=false,pending}:{
 pending:boolean;complete?:boolean;active?:boolean;id:string;binding:string;activity:ToolActivity;completed?:boolean;open:boolean;onOpenChange:(open:boolean)=>void;onOpenFile:(path:string)=>void;openTools:ReadonlySet<string>;renderItem:(index:number)=>ReactNode;
}){
 const {tools,indices}=activity;
 // A public thought owns a sibling row. Page only the uninterrupted tool span.
 const descriptor=historicalToolGroup(tools,true),group=descriptor?.summary.span;
 const preview=group?.latest?{...group.latest,raw:null,out:null,diff:null,where:[]}:tools.at(-1);
 const count=group?.count??(pending?undefined:new Set(tools.map(tool=>tool.id)).size);
 const inline=active&&!completed&&!group&&tools.length===1&&!tools[0].deferred;
 return <AgentActivityDisclosure kind="tools" archived={!inline} activity={activity} actionTotals={group?.actions} completed={completed} partial={!group&&!complete&&!pending} count={count} latest={preview} active={active&&!group?.closed} open={open} onOpenChange={onOpenChange}>
  {(open||inline)&&(descriptor?<ToolDirectory id={id} binding={binding} descriptor={descriptor} onOpenFile={onOpenFile} openTools={openTools} active={active&&!group?.closed}/>:indices.map(renderItem))}
 </AgentActivityDisclosure>;
}

/** User-facing tool results belong beside the answer, independently of the process disclosure. */
export function HistoricalToolMediaGroups({id,binding,tools,onOpenFile,existing=[]}:{id:string;binding:string;tools:readonly AcpTool[];onOpenFile:(path:string)=>void;existing?:readonly AcpResource[]}){
 const groups=new Map<string,HistoryTool>();
 const fallback=new Map<string,AcpTool>();
 for(const tool of tools){const source=tool.sourceTool;if(source?.summary.span.media_count){groups.set(toolPositionKey(source.summary.span.position),source)}
  else if(source?.summary.span.media_count===undefined&&source?.summary.presentation?.action==='imageGeneration')fallback.set(toolPositionKey(source.summary.position),tool);
 }
 return <>{[...groups].map(([key,descriptor])=><ToolDirectory key={key} id={id} binding={binding} descriptor={descriptor} mediaOnly existing={existing} onOpenFile={onOpenFile} openTools={new Set()}/>)}
  {[...fallback].map(([key,tool])=><HistoricalToolMedia key={key} id={id} binding={binding} tool={tool} onOpenFile={onOpenFile} existing={existing}/>)}
  {tools.filter(tool=>!tool.sourceTool).flatMap(tool=>publicToolMedia(tool)).filter(item=>!existing.some(other=>item.uri&&item.uri===other.uri||item.data&&item.data===other.data)).map((item,index)=><AgentResource key={index} item={item} onOpenFile={onOpenFile}/>)}</>;
}

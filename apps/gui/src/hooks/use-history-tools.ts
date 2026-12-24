import {useHistoryForeground} from './use-history-foreground';
import {useEffect,useMemo,useState} from 'react';
import {readHistoryWithRetry,retryableHistoryRead,historyReadAuthorityChanged} from '@/lib/history-read-retry';
import {historyApi} from '@/lib/history-api';
import {toolPosition,toolPositionKey,toolReferences} from '@/lib/history-tools';
import type {HistoryTool} from '@/gen/bindings/HistoryTool';
import type {HistoryItem} from '@/lib/history-paint';
import type {HistoryRecordRef} from '@/gen/bindings/HistoryRecordRef';
// An absent index is still a stable dependency of the transcript projection.
const noTools: ReadonlyMap<string,HistoryTool> = new Map();
const noReferences: readonly HistoryRecordRef[] = [];
const recordKey = (ref: HistoryRecordRef) => `${ref.start}:${ref.end}:${ref.item ?? 'record'}`;
type RangeProofs = ReadonlyMap<string, readonly string[]>;

// Adding another page must not unfold a finished turn while its neighbour
// is being classified. A batch is safe only while all its calls are present.
function retainProofs(proofs: RangeProofs | undefined, references: readonly HistoryRecordRef[],
 tools: ReadonlyMap<string, HistoryTool>, positions: readonly HistoryRecordRef[]) {
 const retained = new Map<string, readonly string[]>();
 if (!proofs?.size) return retained;
 const calls = new Set<string>();
 for (const position of positions) {
  const tool = tools.get(toolPositionKey(toolPosition(position)));
  if (tool) calls.add(toolPositionKey(tool.summary.position));
 }
 for (const ref of references) {
  const key = recordKey(ref), required = proofs.get(key);
  if (required?.every(call => calls.has(call))) retained.set(key, required);
 }
 return retained;
}

/** A call's span only names its first record. Ask the source which physical
 * ranges contain exclusively tool results or control events. A result can
 * disappear as a separate row only if its original call is already visible. */
async function representedRecords(source: ReturnType<typeof historyApi>, snapshot: string,
 references: readonly HistoryRecordRef[], tools: ReadonlyMap<string,HistoryTool>, signal: AbortSignal) {
 const covered = new Map<string, readonly string[]>();
 if (!references.length) return covered;
 const calls = new Set([...tools.values()].map(tool => toolPositionKey(tool.summary.position)));
 for (let offset = 0; offset < references.length && !signal.aborted; offset += 128) {
  const batch = references.slice(offset, offset + 128);
  const page = await readHistoryWithRetry(
   () => source.activity(snapshot, {kind:'ranges', positions:batch.map(toolPosition)}, signal), signal);
  if (page?.read.state !== 'ready' || page.read.more) continue;
  // The directory deduplicates repeated updates to one call across the batch.
  const required = page.tools.map(tool => toolPositionKey(tool.summary.position));
  if (required.some(key => !calls.has(key))) continue;
  for (const ref of batch) {
   if (page.read.handled.some(range => range.start <= ref.start && range.end >= ref.end)) covered.set(recordKey(ref),required);
  }
 }
 return covered;
}

/** Metadata has its own leases and never blocks the visible transcript. */
export function useHistoryTools(id:string,binding:string|null|undefined,snapshot:string|undefined|null,epoch:number,items:readonly {who:string;historyRecords?:HistoryItem['historyRecords']}[],sourceBytes=0,references:readonly HistoryRecordRef[]=noReferences){
 const [recovery,setRecovery]=useState<{owner:string;attempt:number}>({owner:'',attempt:0});
 const visible=useHistoryForeground(),owner=JSON.stringify([id,binding,epoch]);
 const positions=useMemo(()=>items.flatMap(item=>item.who==='tool'&&item.historyRecords?.length?[toolReferences(item as HistoryItem).at(-1)!].filter(Boolean):[]),[items]);
 const selection=useMemo(()=>positions.map(recordKey).join(';')+'|'+references.map(recordKey).join(';'),[positions,references]);
 const [state,setState]=useState<{owner:string;snapshot?:string|null;selection?:string;sourceBytes:number;tools:ReadonlyMap<string,HistoryTool>;covered?:RangeProofs;unsupported?:boolean;failed?:boolean}>({owner,sourceBytes,tools:new Map()});
 const reusable=state.owner===owner&&(state.snapshot===snapshot||state.sourceBytes>0&&sourceBytes>=state.sourceBytes);
 const current=state.owner===owner&&state.snapshot===snapshot;
 const proofs=useMemo(()=>retainProofs(current?state.covered:undefined,references,state.tools,positions),
  [current,state.covered,state.tools,references,positions]);
 useEffect(()=>{
  if(!visible||!binding||!snapshot||!positions.length)return;
  if(state.owner===owner&&state.snapshot===snapshot&&state.unsupported)return;
  const source=historyApi(id,binding),stop=new AbortController();
  const recoveryAttempt=recovery.owner===owner?recovery.attempt:0;
  let recoveryTimer:number|undefined;
  const prior=reusable?state.tools:noTools;
  const missing=state.snapshot===snapshot?positions.filter(ref=>!prior.has(toolPositionKey(toolPosition(ref)))):positions;
  const pause=(ms:number)=>new Promise<void>(resolve=>{const done=()=>{window.clearTimeout(timer);stop.signal.removeEventListener('abort',done);resolve()},timer=window.setTimeout(done,ms);stop.signal.addEventListener('abort',done,{once:true})});
  void(async()=>{
   for(let attempt=0;attempt<(recoveryAttempt?1:3)&&!stop.signal.aborted;attempt++){
    try{
     const tools=new Map(prior);
     for(let offset=0;offset<missing.length;offset+=128){
      const answer=await source.activity(snapshot,{kind:'locate',positions:missing.slice(offset,offset+128).map(toolPosition)},stop.signal);
      if(stop.signal.aborted)return;
      if(!answer||answer.read.state==='unsupported'){setState({owner,snapshot,selection,sourceBytes,tools:new Map(),unsupported:true});return;}
      if(answer.read.state!=='ready')throw new Error('Activity source changed');
      for(const tool of answer.tools)tools.set(toolPositionKey(tool.summary.selected),tool);
     }
     const retained=new Set(positions.map(ref=>toolPositionKey(toolPosition(ref))));
     const currentTools=new Map([...tools].filter(([key])=>retained.has(key)));
     const unchecked=references.filter(ref=>!proofs.has(recordKey(ref)));
     const verified=await representedRecords(source,snapshot,unchecked,currentTools,stop.signal).catch(error=>{
      if(historyReadAuthorityChanged(error))throw error;
      return undefined;
     });
     if(!stop.signal.aborted)setState({owner,snapshot,selection,sourceBytes,tools:currentTools,covered:new Map([...proofs,...(verified??[])])});
     return;
    }catch(error){
     if(stop.signal.aborted)return;
     if(historyReadAuthorityChanged(error)){window.dispatchEvent(new Event('khor:read-authority-changed'));return;}
     if(!recoveryAttempt&&attempt<2&&retryableHistoryRead(error)){await pause(250*2**attempt);continue;}
     // Keep verified facts visible, mark the range partial, and recover while
     // foregrounded. Persistent faults have a bounded low-rate probe.
     setState({owner,snapshot,selection,sourceBytes,tools:prior,covered:proofs,failed:true});
     if(retryableHistoryRead(error))recoveryTimer=window.setTimeout(()=>setRecovery({owner,attempt:recoveryAttempt+1}),Math.min(30_000,5000*2**Math.min(recoveryAttempt,3)));
     return;
    }
   }
  })().finally(()=>{void source.dispose()});
  return()=>{stop.abort();window.clearTimeout(recoveryTimer);void source.dispose()};
  // Selection is bounded by history admission. Retain facts only across source
  // growth, never a replacement/rewind. Refreshing does not flash a partial count.
 },[owner,selection,id,binding,snapshot,visible,sourceBytes,recovery]);
 // A fresh lookup has no verified count yet. Keep known groups during growth,
 // and expose the labelled page count only once the lookup has settled.
 const settled=current&&(state.unsupported===true||state.selection===selection);
 const pending=!!binding&&!!snapshot&&positions.length>0&&!settled;
 const unavailable=positions.length===0||!snapshot||settled&&(state.unsupported===true||state.failed===true);
 const covered=useMemo(()=>new Set(references.filter(ref=>proofs.has(recordKey(ref)))),[references,proofs]);
 return {tools:reusable?state.tools:noTools,unavailable,pending,covered};
}

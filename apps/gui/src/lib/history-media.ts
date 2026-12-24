import type {AcpTool} from './acp-view';
import type {HistoryItem} from './history-paint';
import {retainHistoryRecord} from './history-record-budget';
import {HistoryReadError} from './history-record-error';

type MediaBody=AcpTool|HistoryItem[];
type Entry={promise:Promise<MediaBody>;value?:MediaBody;keep:boolean;stop:AbortController;users:number;bytes:number;release?:()=>void;idle?:ReturnType<typeof setTimeout>};
const entries=new Map<string,Entry>();
const CACHE_BYTES=24*1024*1024,CACHE_ENTRIES=8;
// Virtual rows may leave the DOM while their decoded bodies stay in this
// bounded cache. Preserve only their measured geometry across those visits so
// the reading column does not collapse to a loading label and jump on return.
const layouts=new Map<string,number>();
const MAX_LAYOUTS=128;
const size=(value:unknown):number=>typeof value==='string'?value.length*2:value&&typeof value==='object'?Object.values(value).reduce<number>((bytes,part)=>bytes+size(part),0):0;
const remove=(key:string,entry:Entry)=>{if(entries.get(key)!==entry)return;entries.delete(key);clearTimeout(entry.idle);entry.stop.abort();entry.release?.();entry.release=undefined};
function trim(incomingBytes=0,incomingCount=0){
 let bytes=incomingBytes,count=incomingCount;for(const entry of entries.values())if(entry.release){bytes+=entry.bytes;count++}
 for(const [key,entry]of entries){if(bytes<=CACHE_BYTES&&count<=CACHE_ENTRIES)break;if(!entry.users&&entry.release){bytes-=entry.bytes;count--;remove(key,entry)}}
}
/** Known attachment reads survive brief viewport exits for up to 15s.
 * Decoded revisits use a bounded LRU within the shared 64MiB display budget. */
function acquireMedia<T extends MediaBody>(key:string,load:(signal:AbortSignal)=>Promise<T>,keep:(body:T)=>boolean,keepPending=false){
 let entry=entries.get(key);
 if(!entry){
  trim();const stop=new AbortController();
  entry={stop,users:0,bytes:0,keep:false,promise:undefined!};const owner=entry;
  let deadline:ReturnType<typeof setTimeout>;
  const cancelled=new Promise<never>((_,reject)=>stop.signal.addEventListener('abort',()=>reject(new HistoryReadError('Attachment read cancelled')),{once:true}));
  const timeout=new Promise<never>((_,reject)=>{deadline=setTimeout(()=>{stop.abort();reject(new HistoryReadError('Attachment read timed out'))},60_000)});
  owner.promise=Promise.race([Promise.resolve().then(()=>load(stop.signal)),timeout,cancelled]).then(body=>{
   if(stop.signal.aborted)throw new HistoryReadError('Attachment read cancelled');
   owner.bytes=size(body);trim(owner.bytes,1);
   owner.release=retainHistoryRecord(body);owner.value=body;owner.keep=keep(body);
   clearTimeout(owner.idle);
   if(!owner.users&&!owner.keep)remove(key,owner);else trim();
   return body;
  }).catch(error=>{remove(key,owner);throw error}).finally(()=>clearTimeout(deadline));
  entries.set(key,owner);
 }
 clearTimeout(entry.idle);entries.delete(key);entries.set(key,entry);entry.users++;
 const owner=entry;let released=false;
 return {promise:entry.promise as Promise<T>,release(){
  if(released)return;released=true;owner.users--;
  if(!owner.users&&entries.get(key)===owner){
   if(owner.release){if(owner.keep)trim();else remove(key,owner)}
   else if(keepPending)owner.idle=setTimeout(()=>remove(key,owner),15_000);
   else remove(key,owner);
  }
 }};
}

export function acquireHistoryMedia(key:string,load:(signal:AbortSignal)=>Promise<AcpTool>){
 return acquireMedia('tool:'+key,load,()=>true,true);
}

export function cachedHistoryMedia(key:string):AcpTool|null{
 const entry=entries.get('tool:'+key);
 return entry?.keep&&entry.value&&!Array.isArray(entry.value)?entry.value:null;
}

/** Standalone attachments share the tool-media budget. Text and tool-only
 * records retire with their last viewer rather than becoming another transcript cache. */
export function acquireHistoryRecordMedia(key:string,load:(signal:AbortSignal)=>Promise<HistoryItem[]>){
 return acquireMedia('record:'+key,load,body=>body.some(item=>item.who==='resource'&&!!item.data));
}

export function cachedHistoryRecordMedia(key:string):HistoryItem[]|null{
 const entry=entries.get('record:'+key);
 return entry?.keep&&Array.isArray(entry.value)?entry.value:null;
}

export function historyMediaLayout(key:string){
 const height=layouts.get(key);
 if(height!==undefined){layouts.delete(key);layouts.set(key,height);}
 return height;
}

export function rememberHistoryMediaLayout(key:string,height:number){
 if(!Number.isFinite(height)||height<=0)return;
 layouts.delete(key);layouts.set(key,height);
 while(layouts.size>MAX_LAYOUTS)layouts.delete(layouts.keys().next().value!);
}

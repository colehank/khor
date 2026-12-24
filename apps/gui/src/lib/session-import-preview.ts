import {beginHistoryRequest,cancelHistoryRequest,fetchHistoryPage,fetchHistoryRecord,fetchSessionContent,sessionImport,type ImportRow} from '@/api';
import type {HistoryEntry} from '@/gen/bindings/HistoryEntry';
import type {ImportAgent} from '@/gen/bindings/ImportAgent';
import {gui} from '@/gen/catalog';
import {historySource} from '@/lib/history-source';
import {browserCompletionTitle,messageKind,pendingBrowserCompletion,type AcpUpdate} from '@/lib/acp-view';
import {readHistoryWithRetry} from '@/lib/history-read-retry';

export type ImportPreview={home:string;row:ImportRow;source?:ImportAgent;id:string;locator:string;issue?:string;revision?:string;pending?:boolean};

export async function openImportPreview(home:string,row:ImportRow):Promise<ImportPreview>{
  const reply=await sessionImport(home,{kind:'preview',agent:row.agent,native_id:row.native_id});
  if(reply.kind!=='previewed'||reply.home!==home)throw new Error(gui.import_source_changed);
  return {home,row,id:reply.id,locator:reply.locator};
}

/** Only public conversation messages, never thoughts or tool output. A bounded
 * tail may begin partway through a message; the list needs an excerpt only. */
export function latestImportMessage(entries:readonly HistoryEntry[]):string{
  let text='',latest='',speaker='',clipped=false;
  let message:number|undefined,id:string|undefined,phase:unknown;
  const remember=()=>{
    if(!clipped&&speaker==='agent_message_chunk'&&browserCompletionTitle(text)!==undefined)return;
    if(text.trim())latest=text;
  };
  for(const entry of entries){
    if(entry.frame.kind!=='note')continue;
    const update=(entry.frame.update as {update?:AcpUpdate})?.update;
    if(!update||Array.isArray(update.content))continue;
    const kind=update.sessionUpdate;
    if(kind!=='agent_message_chunk'&&kind!=='user_message_chunk')continue;
    const semantic=messageKind(update);
    if(kind==='agent_message_chunk'&&['reasoning_summary','raw_reasoning','encrypted_reasoning','internal'].includes(String(semantic)))continue;
    if(entry.starts_message||kind!==speaker||semantic!==phase||entry.message?.start!==message
      ||(id!==undefined&&update.messageId!==undefined&&id!==update.messageId)){
      remember();
      text='';clipped=false;id=undefined;
    }
    speaker=kind;message=entry.message?.start;phase=semantic;id=update.messageId??id;
    if(update.content?.type==='text'&&typeof update.content.text==='string'){
      text+=update.content.text;
      // Only a potential activity needs its full prefix. Never classify a
      // clipped suffix of ordinary prose as a standalone browser message.
      if(text.length>512){
        if(!clipped&&kind==='agent_message_chunk'&&(pendingBrowserCompletion(text)||browserCompletionTitle(text)!==undefined))continue;
        clipped=true;
        text=text.slice(-512);
      }
    }
  }
  remember();
  return latest.replace(/\s+/g,' ').trim();
}

/** Reuses the canonical bounded reader, with its indexing and lease cleanup.
 * No list admission, control attachment, follow loop or transcript-wide scan. */
export async function readImportMessage(preview:ImportPreview,signal:AbortSignal){
  const content=await readHistoryWithRetry(()=>fetchSessionContent(preview.id,preview.locator),signal);
  if(!content)return '';
  if(signal.aborted||content.kind!=='available')return '';
  const {id}=preview,{binding}=content;
  const source=historySource(id,{
    begin:()=>beginHistoryRequest(id,binding),cancel:key=>cancelHistoryRequest(id,binding,key),
    page:(_,key,cursor,newer)=>fetchHistoryPage(id,binding,key,cursor,newer,true),
    record:(_,key,cursor,from)=>fetchHistoryRecord(id,binding,key,cursor,from),
  });
  try{
    const page=await readHistoryWithRetry(()=>source.page(null,false,signal),signal);
    return latestImportMessage(page?.entries??[]);
  }
  finally{await source.dispose();}
}

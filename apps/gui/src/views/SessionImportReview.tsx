import {useEffect,useRef,useState,type ReactNode} from 'react';
import {sessionImport} from '@/api';
import {ConversationState} from '@/components/ConversationAccess';
import {PathField,settledPath} from '@/components/PathField';
import {Button} from '@/components/ui/button';
import {gui} from '@/gen/catalog';
import {importFailure,importHint} from '@/lib/session-import-feedback';
import {canPreviewImport,importAction,importRowKey} from '@/lib/session-import';
import {openImportPreview,type ImportPreview} from '@/lib/session-import-preview';
import {claimImportIntent,settleImportIntent} from '@/lib/session-import-intent';
import {isImportApplying,markImportApplying} from '@/lib/session-import-progress';
import {readImportCatalog,refreshImportCatalog} from '@/lib/session-import-source';
import {ObservedSession} from '@/views/DetailPane';

/** This screen has no message editor. All recovery actions stay on the
 * execution device identified by the selected source, even across refresh. */
export function SessionImportReview({preview,machine,onOpen,onUpdate}:{
  preview:ImportPreview;machine?:string;onOpen:(id:string)=>void;onUpdate:(value:ImportPreview)=>void;
}){
  const {home,row,id,locator}=preview;
  const [directory,setDirectory]=useState<string|null>(null);
  const [busy,setBusy]=useState(false),[error,setError]=useState('');
  const active=useRef(true),pending=useRef(false);
  useEffect(()=>{active.current=true;return()=>{active.current=false;};},[]);
  const action=importAction(row,preview.source);
  const moved=row.reason==='directory_missing'&&machine!==undefined;
  const cwd=settledPath(directory??'');
  const run=async(submit:boolean)=>{
    if(pending.current||isImportApplying(home,row.agent,row.native_id))return;
    pending.current=true;setBusy(true);setError('');
    try{
      if(!submit){
        const catalog=await refreshImportCatalog(home,row.agent);
        const next=catalog.rows.find(item=>importRowKey(home,item)===importRowKey(home,row));
        if(!next)throw new Error(gui.import_source_changed);
        if(!active.current)return;
        if(next.existing_id&&!next.legacy_readonly){onOpen(next.existing_id);return;}
        const source=catalog.agents.find(item=>item.agent===row.agent);
        const unavailable=(issue:string)=>({home,row:next,source,id,locator:'',issue});
        const value=canPreviewImport(next,source)
          ?await openImportPreview(home,next).catch(error=>unavailable(importFailure(error,next,gui.content_unreadable)))
          :unavailable(gui.import_read_unsupported);
        if(active.current){
          if(next.cwd!==row.cwd||next.reason!=='directory_missing')setDirectory(null);
          onUpdate({...value,source});
        }
        return;
      }
      if(action!=='import'&&!(moved&&cwd))return;
      markImportApplying(home,row.agent,row.native_id,true);
      const {agent,native_id}=row;
      const token=await claimImportIntent(home,agent,native_id,'import');
      const reply=await sessionImport(home,moved?
        {kind:'apply_in_directory',agent,native_id,original:row.cwd,cwd,token}:
        {kind:'apply',agent,native_id,intent:'import',token});
      if(reply.kind!=='imported'||reply.home!==home||reply.intent!=='import')throw new Error(gui.import_source_changed);
      await settleImportIntent(home,agent,native_id,'import',token).catch(()=>{});
      if(active.current)onOpen(reply.id);
      void readImportCatalog(home).then(detail=>window.dispatchEvent(new CustomEvent('agent-catalog:updated',{detail}))).catch(()=>{});
    }catch(reason){
      if(active.current)setError(importFailure(reason,row));
    }finally{
      if(submit)markImportApplying(home,row.agent,row.native_id,false);
      pending.current=false;if(active.current)setBusy(false);
    }
  };
  const ready=action==='import',running=row.execution==='live'||row.reason==='running_elsewhere';
  const controls=(fault?:string,retry?:()=>void,floating?:ReactNode)=>preview.pending
    ?<ConversationState title={gui.import_refreshing} floating={floating}/>
    :<ConversationState floating={floating}
    title={running?gui.import_external_readonly:ready&&!error&&!preview.issue?gui.import_ready:gui.import_preview}
    detail={<div data-import-review className="flex min-w-0 flex-col gap-in [overflow-wrap:anywhere]">
      {!ready&&<p>{importHint(row)}</p>}
      {(error||preview.issue||fault)&&<p role="alert">{error||preview.issue||fault}</p>}
      {moved&&directory!==null&&<PathField aria-label={gui.import_change_directory} machine={machine} value={directory}
        keepHome={false} placement="above" disabled={busy} onValueChange={setDirectory}/>}
    </div>}
    actions={<>
      {retry&&<Button size="sm" variant="ghost" disabled={busy} onClick={retry}>{gui.region_retry}</Button>}
      {(!ready||error||preview.issue)&&<Button size="sm" variant="ghost" disabled={busy} onClick={()=>void run(false)}>{gui.import_recheck}</Button>}
      {moved&&directory===null?<Button size="sm" disabled={busy} onClick={()=>setDirectory('')}>{gui.import_change_directory}</Button>:
        (ready||moved)&&<Button size="sm" data-import-single disabled={busy||moved&&(!cwd||cwd===row.cwd)} onClick={()=>void run(true)}>{gui.import_sessions}</Button>}
    </>}/>;
  return <ObservedSession key={id} preview previewControls={controls} previewSource={{home,agent:row.agent,native:row.native_id}}
    row={{id,home,content_locator:locator,kind:'observe',category:row.agent,word:null,can_control:false}}/>;
}

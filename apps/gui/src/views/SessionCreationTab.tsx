import {useEffect,useMemo,useState} from 'react';
import type {DeviceRow} from '@/api';
import {SegmentedControl} from '@/components/ui/segmented-control';
import {ImportBackControl,ImportMachineControl} from '@/views/SessionImportControls';
import {NewSessionPage} from '@/views/NewSessionPage';
import {SessionImportSidebar} from '@/views/SessionImportSidebar';
import {readImportMessage,type ImportPreview} from '@/lib/session-import-preview';
import {SessionFace} from '@/components/SessionFace';
import type {PaneWidth} from '@/hooks/use-list-width';
import {gui,menu,speaking} from '@/gen/catalog';
import {agoOf} from '@/words';

export type SessionCreationMode='new'|'import';

export type SessionCreationTabProps={
  devices:DeviceRow[];
  mode:SessionCreationMode;
  machine:string;
  dir?:string;
  active?:boolean;
  pane?:PaneWidth|null;
  narrow?:boolean;
  watchCatalog?:boolean;
  preview:ImportPreview|null;
  onModeChange:(mode:SessionCreationMode)=>void;
  onMachineChange:(machine:string)=>void;
  onCancel:()=>void;
  onOpened:(id:string)=>void;
  onPreview:(preview:ImportPreview)=>void;
  onClearPreview:()=>void;
  onSyncPreview:(previous:ImportPreview,next:ImportPreview)=>void;
  onImported:(choice:{home:string;row:ImportPreview['row']},id:string)=>void;
  onFailure:(key:string,issue:string)=>void;
  onOpen:(id:string)=>void;
  onOpenPreview?:()=>void;
};

/**
 * The one entry point for starting or importing a conversation. The machine
 * and the operation mode live here so switching modes never remounts a second
 * navigation path with its own machine selection.
 */
export function SessionCreationTab({devices,mode,machine,dir,active=true,pane=null,narrow=false,watchCatalog=false,preview,onModeChange,onMachineChange,onCancel,onOpened,onPreview,onClearPreview,onSyncPreview,onImported,onFailure,onOpen,onOpenPreview}:SessionCreationTabProps){
  const [headerActionTarget,setHeaderActionTarget]=useState<HTMLDivElement|null>(null);
  const machines=useMemo(()=>devices.filter(device=>device.hosts&&!device.sponsor),[devices]);
  const current=machines.find(device=>device.id===machine||device.name===machine)||machines.find(device=>device.me)||machines[0]||null;
  const selected=current?.id??machine;
  const language=speaking();
  const machineControl=current&&<ImportMachineControl language={language} machines={machines} home={selected} disabled={false} onPick={onMachineChange}/>;
  const modeControl=<SegmentedControl className="session-creation-header-mode w-24 shrink-0 md:w-auto" appearance="glass" label={gui.new_session} value={mode} options={[
    {key:'new',label:menu.new},
    {key:'import',label:gui.import_sessions},
  ]} onChange={onModeChange}/>;
  return <div data-session-creation-tab className="flex h-full min-h-0 min-w-0 flex-1 flex-col overflow-x-hidden">
    <header data-session-creation-header className="mx-auto flex min-w-0 w-full max-w-[860px] flex-none items-center justify-between gap-group px-page pt-pane pb-in">
      <div className="session-creation-header-leading flex min-w-0 flex-1 items-center gap-in">
        <span className="inline-flex flex-none md:hidden"><ImportBackControl language={language} disabled={false} onCancel={onCancel}/></span>
        <div className="session-creation-header-machine min-w-0">{machineControl}</div>
        {modeControl}
      </div>
      <div ref={setHeaderActionTarget} className="session-creation-header-action flex min-w-0 flex-none justify-end" />
    </header>
    <div data-session-creation-body className="flex min-h-0 min-w-0 flex-1 flex-col">
      <div className="flex min-h-0 min-w-0 flex-1 flex-col">
      {mode==='new'?<NewSessionPage embedded headerActionTarget={headerActionTarget} hideMachine active={active} machine={selected} machineValue={selected} onMachineChange={onMachineChange} dir={dir} onCancel={onCancel} onOpened={onOpened}/>:<div className={`session-creation-import-shell flex min-h-0 min-w-0 flex-1${narrow?' is-narrow':''}`}>
        <SessionImportSidebar fullPage embedded devices={devices} pane={pane} narrow={narrow}
          machine={selected} onMachineChange={onMachineChange} watchCatalog={watchCatalog} preview={preview}
          onCancel={onCancel} onPreview={onPreview} onSyncPreview={onSyncPreview} onImported={onImported}
          onFailure={onFailure} onOpen={onOpen} onClosePreview={onClearPreview} headerActionTarget={headerActionTarget}/>
        {preview&&<ImportSessionPeek preview={preview} narrow={narrow} onClosePreview={onClearPreview} onOpenPreview={onOpenPreview}/>}
      </div>}
      </div>
    </div>
  </div>;
}

function ImportSessionPeek({preview,narrow,onClosePreview,onOpenPreview}:{preview:ImportPreview;narrow:boolean;onClosePreview:()=>void;onOpenPreview?:()=>void}){
  const [message,setMessage]=useState('');
  const [loading,setLoading]=useState(false);
  const [failed,setFailed]=useState(false);
  useEffect(()=>{
    const onKeyDown=(event:KeyboardEvent)=>{
      if(event.key!=='Escape'||event.defaultPrevented||event.isComposing)return;
      const target=event.target as HTMLElement|null;
      if(target?.closest('input,textarea,[contenteditable="true"],[role="combobox"],[role="dialog"],[role="menu"],[role="listbox"]'))return;
      event.preventDefault();
      onClosePreview();
    };
    window.addEventListener('keydown',onKeyDown);
    return()=>window.removeEventListener('keydown',onKeyDown);
  },[onClosePreview]);
  useEffect(()=>{
    let alive=true;
    setMessage('');setFailed(false);
    if(preview.pending||!preview.locator){setLoading(false);return;}
    setLoading(true);
    const controller=new AbortController();
    void readImportMessage(preview,controller.signal).then(value=>{
      if(alive)setMessage(value);
    },()=>{if(alive)setFailed(true);}).finally(()=>{if(alive)setLoading(false);});
    return()=>{alive=false;controller.abort();};
  },[preview]);
  const updatedAt=preview.row.updated_at?Date.parse(preview.row.updated_at):NaN;
  const updated=Number.isFinite(updatedAt)?agoOf(Math.max(0,Date.now()-updatedAt)):'';
  const existing=!!preview.row.existing_id&&!preview.row.legacy_readonly;
  return <aside data-import-peek className={`session-import-peek${narrow?' is-narrow':''}`} aria-label={gui.import_preview}>
    <div className="session-import-peek-head">
      {narrow&&<span data-import-peek-back className="flex-none"><ImportBackControl language={speaking()} disabled={false} onCancel={onClosePreview}/></span>}
      <div className="session-import-peek-identity">
        <SessionFace face={null} word={null} kind="observe" category={preview.row.agent} size="head"/>
        <div className="min-w-0"><strong title={preview.row.title}>{preview.row.title}</strong><small>{preview.row.agent}{updated&&` · ${updated}`}</small></div>
      </div>
      <span className="session-import-peek-state">{preview.pending?gui.import_refreshing:gui.import_preview}</span>
    </div>
    <div className="session-import-peek-body">
      <h3>{gui.import_preview}</h3>
      {preview.pending||loading?<p className="session-import-peek-muted">{gui.import_reading}</p>:preview.issue?<p className="session-import-peek-muted">{preview.issue}</p>:failed?<p className="session-import-peek-muted">{gui.content_unreadable}</p>:<p>{message||gui.chat_empty}</p>}
    </div>
    {onOpenPreview&&<button type="button" className="session-import-peek-action" onClick={onOpenPreview}>{existing?'打开会话':gui.import_details}</button>}
  </aside>;
}

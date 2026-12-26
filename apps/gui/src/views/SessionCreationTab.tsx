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
export function SessionCreationTab({devices,mode,machine,dir,active=true,pane=null,narrow=false,watchCatalog=false,preview,onModeChange,onMachineChange,onCancel,onOpened,onPreview,onSyncPreview,onImported,onFailure,onOpen,onOpenPreview}:SessionCreationTabProps){
  const machines=useMemo(()=>devices.filter(device=>device.hosts&&!device.sponsor),[devices]);
  const current=machines.find(device=>device.id===machine||device.name===machine)||machines.find(device=>device.me)||machines[0]||null;
  const selected=current?.id??machine;
  const language=speaking();
  const machineControl=current&&<ImportMachineControl language={language} machines={machines} home={selected} disabled={false} onPick={onMachineChange}/>;
  const modeControl=<SegmentedControl appearance="glass" label={gui.new_session} value={mode} options={[
    {key:'new',label:menu.new},
    {key:'import',label:gui.import_sessions},
  ]} onChange={onModeChange}/>;
  return <div data-session-creation-tab className="flex h-full min-h-0 min-w-0 flex-1 flex-col overflow-x-hidden">
    <header data-session-creation-header className="mx-auto flex min-w-0 w-full max-w-[860px] flex-none items-center justify-between gap-group px-page pt-pane pb-in">
      <div className="flex min-w-0 flex-1 items-center gap-in">
        <span className="inline-flex flex-none md:hidden"><ImportBackControl language={language} disabled={false} onCancel={onCancel}/></span>
        <div className="min-w-0 flex-1">{machineControl}</div>
      </div>
      <div className="flex min-w-0 flex-none justify-end">{modeControl}</div>
    </header>
    <div data-session-creation-body className="flex min-h-0 min-w-0 flex-1 flex-col">
      {mode==='import'&&<div data-session-creation-heading className="mx-auto flex w-full max-w-[860px] flex-none items-baseline px-page pb-in">
        <h1 className="min-w-0 truncate text-title-md font-title">{gui.import_title}</h1>
      </div>}
      <div className="flex min-h-0 min-w-0 flex-1 flex-col">
      {mode==='new'?<NewSessionPage embedded hideMachine active={active} machine={selected} machineValue={selected} onMachineChange={onMachineChange} dir={dir} onCancel={onCancel} onOpened={onOpened}/>:<div className="flex min-h-0 min-w-0 flex-1">
        <SessionImportSidebar fullPage embedded devices={devices} pane={pane} narrow={narrow}
          machine={selected} onMachineChange={onMachineChange} watchCatalog={watchCatalog} preview={preview}
          onCancel={onCancel} onPreview={onPreview} onSyncPreview={onSyncPreview} onImported={onImported}
          onFailure={onFailure} onOpen={onOpen}/>
        {preview&&<ImportSessionPeek preview={preview} narrow={narrow} onOpenPreview={onOpenPreview}/>}
      </div>}
      </div>
    </div>
  </div>;
}

function ImportSessionPeek({preview,narrow,onOpenPreview}:{preview:ImportPreview;narrow:boolean;onOpenPreview?:()=>void}){
  const [message,setMessage]=useState('');
  const [loading,setLoading]=useState(false);
  const [failed,setFailed]=useState(false);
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
  const updated=preview.row.updated_at?new Date(preview.row.updated_at).toLocaleString():'';
  const existing=!!preview.row.existing_id&&!preview.row.legacy_readonly;
  return <aside data-import-peek className={`session-import-peek${narrow?' is-narrow':''}`} aria-label={gui.import_preview}>
    <div className="session-import-peek-head">
      <div className="session-import-peek-identity">
        <SessionFace face={null} word={null} kind="observe" category={preview.row.agent} size="head"/>
        <div className="min-w-0"><strong title={preview.row.title}>{preview.row.title}</strong><small>{preview.row.agent}{updated&&` · ${updated}`}</small></div>
      </div>
      <span className="session-import-peek-state">{preview.pending?gui.import_refreshing:gui.import_preview}</span>
    </div>
    <div className="session-import-peek-body">
      <h3>最新消息</h3>
      {preview.pending||loading?<p className="session-import-peek-muted">正在读取…</p>:failed?<p className="session-import-peek-muted">暂时无法读取最新消息</p>:<p>{message||'暂无可显示的消息'}</p>}
    </div>
    {onOpenPreview&&<button type="button" className="session-import-peek-action" onClick={onOpenPreview}>{existing?'打开会话':'查看详情并导入'}</button>}
  </aside>;
}

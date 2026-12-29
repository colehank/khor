import {useMemo} from 'react';
import type {DeviceRow} from '@/api';
import {SegmentedControl} from '@/components/ui/segmented-control';
import {ImportMachineControl} from '@/views/SessionImportControls';
import {NewSessionPage} from '@/views/NewSessionPage';
import {SessionImportSidebar} from '@/views/SessionImportSidebar';
import type {ImportView} from '@/lib/session-import';
import type {ImportPreview} from '@/lib/session-import-preview';
import type {PaneWidth} from '@/hooks/use-list-width';
import {gui,menu,speaking} from '@/gen/catalog';

export type SessionCreationMode='new'|'import';

export type SessionCreationTabProps={
  devices:DeviceRow[];
  mode:SessionCreationMode;
  initialImportView?:ImportView;
  machine:string;
  dir?:string;
  active?:boolean;
  busy:boolean;
  onBusyChange:(busy:boolean)=>void;
  pane?:PaneWidth|null;
  narrow?:boolean;
  watchCatalog?:boolean;
  preview:ImportPreview|null;
  previewActionTarget:HTMLElement|null;
  onModeChange:(mode:SessionCreationMode)=>void;
  onMachineChange:(machine:string)=>void;
  onCancel:()=>void;
  onOpened:(id:string)=>void;
  onPreview:(preview:ImportPreview|null)=>void;
  onSyncPreview:(previous:ImportPreview,next:ImportPreview)=>void;
  onImported:(choice:{home:string;row:ImportPreview['row']},id:string)=>void;
  onFailure:(key:string,issue:string)=>void;
  onOpen:(id:string)=>void;
};

/**
 * The one entry point for starting or importing a conversation. The machine
 * and the operation mode live here so switching modes never remounts a second
 * navigation path with its own machine selection.
 */
export function SessionCreationTab({devices,initialImportView,mode,machine,dir,active=true,busy,onBusyChange,pane=null,narrow=false,watchCatalog=false,preview,previewActionTarget,onModeChange,onMachineChange,onCancel,onOpened,onPreview,onSyncPreview,onImported,onFailure,onOpen}:SessionCreationTabProps){
  const machines=useMemo(()=>devices.filter(device=>device.hosts&&!device.sponsor),[devices]);
  const current=machines.find(device=>device.id===machine||device.name===machine)||machines.find(device=>device.me)||machines[0]||null;
  const selected=current?.id??machine;
  const language=speaking();
  const machineControl=current&&<ImportMachineControl language={language} machines={machines} home={selected} disabled={busy} onPick={onMachineChange}/>;
  const modeControl=<SegmentedControl className="session-creation-header-mode min-w-0 shrink-0" appearance="glass" label={gui.new_session} value={mode} options={[
    {key:'new',label:menu.new},
    {key:'import',label:gui.import_sessions},
  ]} onChange={onModeChange}/>;
  return <div data-session-creation-tab aria-busy={busy} className="flex h-full min-h-0 min-w-0 flex-1 flex-col overflow-x-hidden">
    <header data-session-creation-header inert={busy} className="mx-auto grid min-w-0 flex-none items-center gap-in pt-pane pb-in">
      <div className="session-creation-header-machine min-w-0 justify-self-start">{machineControl}</div>
      {modeControl}
    </header>
    <div data-session-creation-body className="flex min-h-0 min-w-0 flex-1 flex-col">
      <div className="flex min-h-0 min-w-0 flex-1 flex-col">
      {mode==='new'?<NewSessionPage key={selected} embedded hideMachine active={active} machine={selected} dir={dir} onCancel={onCancel} onOpened={onOpened} onBusyChange={onBusyChange}/>:<div className={`session-creation-import-shell flex min-h-0 min-w-0 flex-1${narrow?' is-narrow':''}`}>
        <SessionImportSidebar onBusyChange={onBusyChange} initialView={initialImportView} fullPage embedded devices={devices} pane={pane} narrow={narrow}
          machine={selected} onMachineChange={onMachineChange} watchCatalog={watchCatalog} preview={preview}
          onCancel={onCancel} onPreview={onPreview} onClosePreview={()=>onPreview(null)} onSyncPreview={onSyncPreview} onImported={onImported}
          onFailure={onFailure} onOpen={onOpen} previewActionTarget={previewActionTarget}/>
      </div>}
      </div>
    </div>
  </div>;
}

import {useMemo} from 'react';
import type {DeviceRow} from '@/api';
import {SegmentedControl} from '@/components/ui/segmented-control';
import {ImportBackControl,ImportMachineControl} from '@/views/SessionImportControls';
import {NewSessionPage} from '@/views/NewSessionPage';
import {SessionImportSidebar} from '@/views/SessionImportSidebar';
import type {ImportPreview} from '@/lib/session-import-preview';
import type {PaneWidth} from '@/hooks/use-list-width';
import {gui,speaking} from '@/gen/catalog';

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
};

/**
 * The one entry point for starting or importing a conversation. The machine
 * and the operation mode live here so switching modes never remounts a second
 * navigation path with its own machine selection.
 */
export function SessionCreationTab({devices,mode,machine,dir,active=true,pane=null,narrow=false,watchCatalog=false,preview,onModeChange,onMachineChange,onCancel,onOpened,onPreview,onSyncPreview,onImported,onFailure,onOpen}:SessionCreationTabProps){
  const machines=useMemo(()=>devices.filter(device=>device.hosts&&!device.sponsor),[devices]);
  const current=machines.find(device=>device.id===machine||device.name===machine)||machines.find(device=>device.me)||machines[0]||null;
  const selected=current?.id??machine;
  const language=speaking();
  const machineControl=current&&<ImportMachineControl language={language} machines={machines} home={selected} disabled={false} onPick={onMachineChange}/>;
  const modeControl=<SegmentedControl appearance="glass" label={gui.new_session} value={mode} options={[
    {key:'new',label:gui.new_session},
    {key:'import',label:gui.import_sessions},
  ]} onChange={onModeChange}/>;
  return <div data-session-creation-tab className="flex h-full min-h-0 min-w-0 flex-1 flex-col overflow-x-hidden">
    <header data-session-creation-header className={`mx-auto flex min-w-0 w-full max-w-measure flex-none items-center gap-in px-page pt-pane pb-in ${narrow?'flex-wrap':''}`}>
      <ImportBackControl language={language} disabled={false} onCancel={onCancel}/>
      <h1 className="min-w-0 flex-1 truncate text-title font-semibold">{gui.new_session}</h1>
      {machineControl}
      {narrow?<div className="flex basis-full justify-end">{modeControl}</div>:modeControl}
    </header>
    <div className="flex min-h-0 min-w-0 flex-1 flex-col">
      {mode==='new'?<NewSessionPage embedded hideMachine active={active} machine={selected} machineValue={selected} onMachineChange={onMachineChange} dir={dir} onCancel={onCancel} onOpened={onOpened}/>:<SessionImportSidebar fullPage embedded devices={devices} pane={pane} narrow={narrow}
        machine={selected} onMachineChange={onMachineChange} watchCatalog={watchCatalog} preview={preview}
        onCancel={onCancel} onPreview={onPreview} onSyncPreview={onSyncPreview} onImported={onImported}
        onFailure={onFailure} onOpen={onOpen}/>}
    </div>
  </div>;
}

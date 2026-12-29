import {createContext,memo,useContext,useState,type ReactNode} from 'react';
import type {DeviceRow,ImportRow,ImportCatalog} from '@/api';
import {importModes,importRunning,managedImportId} from '@/lib/session-import';
import type {ImportMode,importAgentChoices} from '@/lib/session-import';
import {importMachineAway} from '@/components/ImportPicker';
import {MachineFace} from '@/components/SessionFace';
import {sessionMark} from '@/components/BrandIcons';
import {GlassCircle} from '@/components/Glass';
import {DirPicker} from '@/components/DirPicker';
import {Button} from '@/components/ui/button';
import {PopupButton} from '@/components/ui/popup-button';
import {ActionMenu} from '@/components/ui/action-menu';
import {AppContextMenu} from '@/components/ui/context-menu';
import {SearchField} from '@/components/ui/input';
import {SegmentedControl} from '@/components/ui/segmented-control';
import {IconBack,IconClose,IconFiles,IconHistory,IconSearch,IconReload,IconChevronDown,IconChat,IconTerminal,IconCheck} from '@/components/icons';
import {agentPresentation} from '@/lib/acp-session';
import {gui} from '@/gen/catalog';
import {ImportModeSetup} from './SessionModeSwitch';

type Localized={language:string};
// Catalog getters are not context: language remains an explicit memo input.
// No custom equality ignores callbacks, machine facts, source facts or counts.
export function ImportBack({disabled,onCancel}:{disabled:boolean;onCancel:()=>void}&Localized){
 return <GlassCircle disabled={disabled} onClick={onCancel} aria-label={gui.back}><IconBack/></GlassCircle>;
}
export const ImportBackControl=memo(ImportBack);

export function ImportMachines({machines,home,disabled,onPick}:{machines:DeviceRow[];home:string;disabled:boolean;onPick:(id:string)=>void}&Localized){
 return <PopupButton look="glass" className="max-w-full" label={gui.devices_tab} value={home} disabled={disabled}
  mark={{'data-import-machines':true}} onPick={onPick}
  choices={machines.map(machine=>({value:machine.id,label:machine.shown,preview:<MachineFace face={machine.face} system={machine.vitals?.vitals.system??null} size="tab"/>,
   note:importMachineAway(machine)?gui.import_status_offline:machine.me?gui.machine_here:undefined,mark:{'data-import-machine':machine.id}}))}/>;
}
export const ImportMachineControl=memo(ImportMachines);

export function ImportAgents({agents,agent,identified,refreshing,disabled,onPick}:{
 agents:ReturnType<typeof importAgentChoices>;agent:string;identified:number|null;refreshing:boolean;disabled:boolean;onPick:(agent:string)=>void;
}&Localized){
 return <ActionMenu label={gui.agent_recognition} trigger={<Button data-import-detect variant="glass" size="auto" className="min-w-0 w-full" loading={refreshing} disabled={disabled}>
  <span className="min-w-0 flex-1 truncate text-left">{agent?agentPresentation(agent).name:gui.import_all_agents}</span><IconChevronDown className="flex-none"/>
 </Button>} items={[
  {label:gui.import_all_agents,checked:agent==='',role:'menuitemradio',mark:{'data-import-all-agents':true},onSelect:()=>onPick('')},
  ...agents.map(item=>{const Glyph=sessionMark('observe',item.agent,'color');return {label:agentPresentation(item.agent).name,icon:<Glyph className="size-4"/>,mark:{'data-import-detected-agent':item.agent},checked:item.agent===agent,role:'menuitemradio' as const,onSelect:()=>onPick(item.agent)};}),
  'separator',{label:identified===null?gui.agent_recognition:gui.import_identified_count(identified),note:true,mark:{'data-import-agent-count':true}},
 ]}/>;
}
export const ImportAgentControl=memo(ImportAgents);

export function ImportSearchToggle({searching,onToggle}:{searching:boolean;onToggle:()=>void}&Localized){
 return <GlassCircle data-import-search-toggle aria-label={searching?gui.search_close:gui.import_search} onClick={onToggle}>{searching?<IconClose/>:<IconSearch/>}</GlassCircle>;
}
export const ImportSearchControl=memo(ImportSearchToggle);
export const ImportQueryField=memo(SearchField);

export function ImportArrangement({arrange,onChange}:{arrange:'workspace'|'recent';onChange:(value:'workspace'|'recent')=>void}&Localized){
 return <SegmentedControl appearance="glass" label={gui.import_arrangement} value={arrange} onChange={onChange} options={[
  {key:'workspace',label:gui.new_session_dir,icon:<IconFiles/>},{key:'recent',label:gui.group_recent,icon:<IconHistory/>},
 ]}/>;
}
export const ImportArrangementControl=memo(ImportArrangement);

export function ImportActions({refreshing,batch,refreshDisabled,canImport,imported,showCompleted,eligible,onRefresh,onApply}:{
 refreshing:boolean;batch:boolean;refreshDisabled:boolean;canImport:boolean;imported:number;showCompleted:boolean;eligible:number;onRefresh:()=>void;onApply:()=>void;
}&Localized){
 return <div data-import-actions className="flex flex-none items-center gap-in">
  <GlassCircle data-import-refresh aria-label={gui.import_refresh} loading={refreshing} disabled={refreshDisabled} onClick={onRefresh}><IconReload/></GlassCircle>
  <Button data-import-confirm variant="primary" size="auto" disabled={!canImport} loading={batch} onClick={onApply}>{showCompleted?<span role="status">{gui.import_completed_count(imported)}</span>:gui.import_selected_count(eligible)}</Button>
 </div>;
}
export const ImportActionControls=memo(ImportActions);

export function importStatusLabel(row:ImportRow){
  if(managedImportId(row))return gui.import_existing;
  return importRunning(row)?gui.import_external_readonly:null;
}

export function ImportStatus({row,at}:{row:ImportRow;at:'list'|'map'|'preview'}){
  if(!managedImportId(row))return null;
  if(at==='map')return <span data-import-existing="managed" data-import-status-at="map" aria-hidden="true"><IconCheck/></span>;
  return <span data-import-existing="managed" data-import-status-at={at}
    className="whitespace-nowrap text-caption font-body text-muted-foreground">{gui.import_existing}</span>;
}

export function ImportDirectory({home,disabled,onApply}:{home:string;disabled:boolean;onApply:(cwd:string)=>Promise<void>}){
  const [open,setOpen]=useState(false);
  return <>
    <Button data-import-confirm data-import-relocate variant="glass" size="auto" disabled={disabled}
      onClick={()=>setOpen(true)}>{gui.dir_picker}</Button>
    {open&&<DirPicker fixed machine={home} open={open} onOpenChange={setOpen}
      title={gui.import_change_directory} confirm={gui.import_as('GUI')}
      onPick={({path})=>onApply(path)}/>}
  </>;
}

const preferenceKey=(agent:string)=>'khor.import.mode.'+agent;
export function rememberImportMode(agent:string,mode:ImportMode){
  try{localStorage.setItem(preferenceKey(agent),mode);}catch{/* Storage is optional. */}
}

export const QuickImportContext=createContext<{
  catalog:ImportCatalog;checking:ReadonlySet<string>;busy:boolean;readOnly:boolean;
  run:(home:string,row:ImportRow,mode:ImportMode)=>void;
}|null>(null);

/** The same SDK gesture owns secondary clicks and touch holds on both
 * surfaces. Only individual sessions with an import route get a menu. */
export function QuickImportMenu({row,children}:{row:ImportRow;children:ReactNode}){
  const quick=useContext(QuickImportContext);
  if(!quick)return children;
  const source=quick.catalog.agents.find(agent=>agent.agent===row.agent);
  const modes=importModes(row,source);
  if(!modes.length)return children;
  const disabled=quick.busy||quick.readOnly||quick.checking.has(row.agent);
  return <AppContextMenu className="contents" aria-label={gui.import_mode}
    contentProps={{'data-quick-import-menu':true}}
    items={(['GUI','TUI'] as const).map(mode=>({
      label:gui.import_as(mode),icon:mode==='GUI'?<IconChat/>:<IconTerminal/>,
      mark:{'data-quick-import':mode},disabled:disabled||!modes.includes(mode),
      onSelect:()=>quick.run(quick.catalog.home,row,mode),
    }))}>{children}</AppContextMenu>;
}

/** Only a deliberate menu choice changes the preference. Visiting an agent
 * with one route should never overwrite a user's last dual-mode choice. */
export function ImportConfirm({agent,modes,readOnly,enabled,busy,onApply,device,onRecheck,checking,running,hint}:{
  agent:string;modes:ImportMode[];readOnly:boolean;enabled:boolean;busy:boolean;onApply:(mode:ImportMode)=>void;
  checking?:boolean;running?:boolean;hint?:string;
  device?:DeviceRow;onRecheck:()=>Promise<void>;
}){
  const [setup,setSetup]=useState<ImportMode|null>(null);
  const [preferred,setPreferred]=useState<ImportMode>(()=>{
    try{return localStorage.getItem(preferenceKey(agent))==='TUI'?'TUI':'GUI';}catch{return 'GUI';}
  });
  const mode=modes.includes(preferred)?preferred:modes[0];
  const disabled=!enabled||busy||!mode;
  const variant=enabled?'primary':'glass';
  // Keep the live-writer state legible until a new verdict replaces it.
  // A spinner alongside the label would resize the capsule on every check.
  const loading=busy||!!checking&&!running;
  const confirm=<Button data-import-confirm data-import-mode={mode} title={running?gui.import_external_readonly:readOnly?gui.import_preview:hint}
    variant={variant} size="auto" disabled={disabled} loading={loading} onClick={()=>mode&&onApply(mode)}>
    <span className={loading?'sr-only':undefined}>{running?gui.recovery_live:mode?gui.import_sessions+' '+mode:gui.import_sessions}</span>
  </Button>;
  if(!modes.length)return confirm;
  const selector=<Button data-import-mode-menu aria-label={gui.import_mode} variant={variant} size="auto" disabled={disabled}><IconChevronDown/></Button>;
  return <div data-import-split role="group" aria-label={gui.import_sessions}>
    {confirm}
    {disabled?selector:<ActionMenu align="end" label={gui.import_mode} trigger={selector}
      items={(['GUI','TUI'] as const).map(value=>modes.includes(value)?{
        label:value,role:'menuitemradio',checked:value===mode,mark:{'data-import-mode-option':value},
        onSelect:()=>{
          setPreferred(value);
          rememberImportMode(agent,value);
        },
      }:{
        label:gui.import_mode_setup(value),mark:{'data-import-mode-setup':value},
        onSelect:()=>setSetup(value),
      })}/>}
    {setup&&<ImportModeSetup agent={agent} device={device} mode={setup} onRecheck={onRecheck} onClose={()=>setSetup(null)}/>}
  </div>;
}

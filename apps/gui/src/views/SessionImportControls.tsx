import {memo,useState} from 'react';
import type {DeviceRow,ImportRow} from '@/api';
import {switchTarget} from '@/lib/session-import';
import type {ImportMode,importAgentChoices} from '@/lib/session-import';
import {importMachineAway} from '@/components/ImportPicker';
import {MachineFace} from '@/components/SessionFace';
import {sessionMark} from '@/components/BrandIcons';
import {GlassCircle} from '@/components/Glass';
import {Button} from '@/components/ui/button';
import {PopupButton} from '@/components/ui/popup-button';
import {ActionMenu} from '@/components/ui/action-menu';
import {SearchField} from '@/components/ui/input';
import {SegmentedControl} from '@/components/ui/segmented-control';
import {IconBack,IconClose,IconFiles,IconHistory,IconSearch,IconReload,IconChevronDown} from '@/components/icons';
import {agentPresentation} from '@/lib/acp-session';
import {gui} from '@/gen/catalog';
import {ImportModeSetup,SessionModeSwitch} from './SessionModeSwitch';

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

export function OpenImported({row,home,readOnly,onOpen,onSwitched}:{
  row:ImportRow;home:string;readOnly:boolean;onOpen:(id:string)=>void;onSwitched:(id:string)=>void;
}){
  const [switching,setSwitching]=useState(false);
  const id=row.existing_id;
  if(!id)return null;
  const target=switchTarget(id);
  const open=<Button data-import-confirm variant="primary" size="auto" onClick={()=>onOpen(id)}>{gui.web_open}</Button>;
  if(!row.switch_key||!target||row.archived||readOnly)return open;
  return <div data-import-split role="group" aria-label={gui.import_mode}>
    {open}
    <ActionMenu align="end" label={gui.import_mode}
      trigger={<Button data-import-mode-menu aria-label={gui.import_mode} variant="primary" size="auto"><IconChevronDown/></Button>}
      items={[{label:gui.import_switch_mode(target),mark:{'data-import-switch':target},onSelect:()=>setSwitching(true)}]}/>
    {switching&&<SessionModeSwitch home={home} id={id} initial={row} onClose={()=>setSwitching(false)} onSwitched={onSwitched}/>}
  </div>;
}

/** Only a deliberate menu choice changes the preference. Visiting an agent
 * with one route should never overwrite a user's last dual-mode choice. */
export function ImportConfirm({agent,modes,readOnly,enabled,busy,onApply,device,onRecheck}:{
  agent:string;modes:ImportMode[];readOnly:boolean;enabled:boolean;busy:boolean;onApply:(mode:ImportMode)=>void;
  device?:DeviceRow;onRecheck:()=>Promise<void>;
}){
  const [setup,setSetup]=useState<ImportMode|null>(null);
  const key='khor.import.mode.'+agent;
  const [preferred,setPreferred]=useState<ImportMode>(()=>{
    try{return localStorage.getItem(key)==='TUI'?'TUI':'GUI';}catch{return 'GUI';}
  });
  const mode=modes.includes(preferred)?preferred:modes[0];
  const disabled=!enabled||busy||!mode;
  const variant=enabled?'primary':'glass';
  const confirm=<Button data-import-confirm data-import-mode={mode} title={readOnly?gui.import_preview:undefined}
    variant={variant} size="auto" disabled={disabled} loading={busy} onClick={()=>mode&&onApply(mode)}>
    {mode?gui.import_sessions+' '+mode:gui.import_sessions}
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
          try{localStorage.setItem(key,value);}catch{/* Preference remains local to this preview. */}
        },
      }:{
        label:gui.import_mode_setup(value),mark:{'data-import-mode-setup':value},
        onSelect:()=>setSetup(value),
      })}/>}
    {setup&&<ImportModeSetup agent={agent} device={device} mode={setup} onRecheck={onRecheck} onClose={()=>setSetup(null)}/>}
  </div>;
}

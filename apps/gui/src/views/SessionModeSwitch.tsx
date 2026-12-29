import {useEffect,useRef,useState} from 'react';
import {agentFleet,agents,agentsKnown,registerKnownAgent,sessionImport,
  type DeviceRow,type ImportRow,type KnownAgent} from '@/api';
import {Button} from '@/components/ui/button';
import {Dialog,DialogContent,DialogFooter,DialogTitle} from '@/components/ui/dialog';
import {gui} from '@/gen/catalog';
import {agentPresentation} from '@/lib/acp-session';
import {isLabReadOnly} from '@/lib/backend-context';
import {archivedImportRow,switchTarget,type ImportMode} from '@/lib/session-import';
import {readImportCatalog} from '@/lib/session-import-source';

/** Registration is local. Never offer to install a local adapter on behalf
 * of a different machine, or guess a command for an unrelated provider. */
export function ImportModeSetup({agent,device,mode,onRecheck,onClose}:{
  agent:string;device?:DeviceRow;mode:ImportMode;onRecheck:()=>Promise<void>;onClose:()=>void;
}){
  const [adapter,setAdapter]=useState<KnownAgent>();
  const [program,setProgram]=useState<string>();
  const [pending,setPending]=useState(false);
  const [error,setError]=useState(false);
  useEffect(()=>{
    if(!device)return;
    let ignore=false;
    const vendor=agent.replace(/^native-cli:/,'').replace(/-acp$/,'');
    void agentFleet(device.id).then(fleet=>{
      const entry=fleet.agents.find(item=>item.id===vendor||item.registry===agent);
      if(!ignore&&mode==='TUI')setProgram(vendor==='dsh'?'dsh-tui':entry?.program??entry?.id);
    }).catch(()=>{});
    if(device.me&&mode==='GUI'&&agent.startsWith('native-cli:')&&!isLabReadOnly()){
      const id=vendor+'-acp';
      void Promise.all([agentsKnown(),agents()]).then(([known,configured])=>{
        if(!ignore&&!configured.some(item=>item.name===id&&item.registered))
          setAdapter(known.find(item=>item.id===id&&item.argv));
      }).catch(()=>{});
    }
    return ()=>{ignore=true;};
  },[agent,device?.id,device?.me,mode]);
  const recheck=async(attach?:KnownAgent)=>{
    if(pending)return;
    setPending(true);setError(false);
    try{
      if(attach&&device?.me&&!isLabReadOnly()){
        await registerKnownAgent(attach.id);
        setAdapter(undefined);
      }
      await onRecheck();
      onClose();
    }catch{setError(true);}
    finally{setPending(false);}
  };
  return <Dialog open onOpenChange={open=>{if(!open&&!pending)onClose();}}>
    <DialogContent data-import-setup={mode}>
      <DialogTitle>{gui.import_mode_setup(mode)}</DialogTitle>
      <p className="text-callout text-muted-foreground">{[device?.shown,agentPresentation(agent).name].filter(Boolean).join(' · ')}</p>
      <p className="text-body">{mode==='GUI'?gui.import_need_gui:gui.import_need_tui}</p>
      {(adapter?.argv||program)&&<p className="break-all text-callout text-muted-foreground">{adapter?.argv??program}</p>}
      {error&&<p role="alert" className="text-callout text-destructive">{gui.import_source_changed}</p>}
      <DialogFooter>
        <Button disabled={pending} onClick={onClose}>{gui.close}</Button>
        <Button disabled={pending} variant={adapter?'glass':'primary'} onClick={()=>void recheck()}>{gui.import_recheck}</Button>
        {adapter&&<Button disabled={pending} variant="primary" onClick={()=>void recheck(adapter)}>{gui.launch_attach_agent}</Button>}
      </DialogFooter>
    </DialogContent>
  </Dialog>;
}

/** The actual target is determined by the host's current binding. The
 * client only submits the generation it was shown, never a resume command. */
export function SessionModeSwitch({home,id,initial,onClose,onSwitched}:{
  home:string;id:string;initial?:ImportRow;onClose:()=>void;onSwitched:(id:string)=>void;
}){
  const target=switchTarget(id);
  const [row,setRow]=useState(initial);
  const [error,setError]=useState('');
  const [busy,setBusy]=useState(false);
  const submitting=useRef(false);
  useEffect(()=>{
    if(initial)return;
    let ignore=false;
    void readImportCatalog(home).then(catalog=>{
      if(ignore)return;
      const match=catalog.rows.find(item=>item.existing_id===id&&item.switch_key);
      if(match)setRow(match);
      else setError(gui.import_restore_unsupported);
    },()=>{if(!ignore)setError(gui.import_source_changed);});
    return ()=>{ignore=true;};
  },[home,id,initial]);
  if(!target)return null;
  const submit=async()=>{
    if(submitting.current||!row?.switch_key||row.existing_id!==id||row.legacy_readonly||archivedImportRow(row)||isLabReadOnly())return;
    submitting.current=true;setBusy(true);
    try{
      const result=await sessionImport(home,{kind:'switch_mode',agent:row.agent,native_id:row.native_id,
        existing_id:id,switch_key:row.switch_key,token:crypto.randomUUID()});
      if(result.kind!=='imported'||result.home!==home||result.intent!=='import'||switchTarget(result.id)===target||!switchTarget(result.id))
        throw new Error(gui.import_source_changed);
      try{localStorage.setItem('khor.import.mode.'+row.agent,target);}catch{/* storage is optional */}
      onSwitched(result.id);
      onClose();
    }catch(reason){
      setError(String(reason).includes('switch_busy')?gui.import_switch_busy:gui.import_switch_failed);
    }finally{submitting.current=false;setBusy(false);}
  };
  return <Dialog open onOpenChange={open=>{if(!open&&!submitting.current)onClose();}}>
    <DialogContent data-session-switch={target} onEscapeKeyDown={event=>{
      event.preventDefault();
      if(!submitting.current)onClose();
    }}>
      <DialogTitle>{gui.import_switch_title(target)}</DialogTitle>
      {row&&<p className="truncate text-callout text-muted-foreground">{row.title}</p>}
      {error?<p role="alert" className="text-body text-destructive">{error}</p>
        :<p className="text-body">{row?gui.import_switch_body:gui.import_opening}</p>}
      <DialogFooter>
        <Button disabled={busy} onClick={onClose}>{error?gui.close:gui.delete_keep}</Button>
        {!error&&<Button data-session-switch-confirm variant="primary" disabled={!row?.switch_key||busy||isLabReadOnly()} loading={busy} onClick={()=>void submit()}>
          {gui.import_switch_mode(target)}
        </Button>}
      </DialogFooter>
    </DialogContent>
  </Dialog>;
}

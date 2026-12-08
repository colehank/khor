import {useEffect,useRef,useState} from 'react';
import {importSubscription,type AccountRing,type DeviceRow} from '@/api';
import {SideSeat} from '@/components/SideHead';
import {SideList,type SideRow} from '@/components/SideList';
import {HeaderTitle} from '@/components/HeaderIdentity';
import {MachineAvatar} from '@/components/Avatar';
import {providerKind} from '@/components/SessionFace';
import {importMachineAway} from '@/components/ImportPicker';
import {GlassCircle,GlassCapsule,GlassItem} from '@/components/Glass';
import {RegionState} from '@/components/RegionState';
import {IconBack,IconDevices,IconPlus,IconReload} from '@/components/icons';
import {PopupButton} from '@/components/ui/popup-button';
import {SearchField} from '@/components/ui/input';
import {InlineTask,TaskActions} from '@/components/ui/dialog';
import {subscriptionMachines,subscriptionKey,useSubscriptionDiscovery,type DiscoveredSubscription} from '@/hooks/use-subscription-discovery';
import {gui} from '@/gen/catalog';

/** Discovery is the first account page, inside the existing ListPane viewport. */
export function SubscriptionDiscovery({devices,accounts,machine,onMachineChange,query,onQueryChange,onBack,onManual,onImported}:{
 devices:DeviceRow[];accounts:AccountRing[];machine:string;onMachineChange:(machine:string)=>void;
 query:string;onQueryChange:(query:string)=>void;
 onBack:()=>void;onManual:()=>void;onImported:(id:string)=>Promise<void>;
}){
 const machines=subscriptionMachines(devices),scoped=machines.filter(device=>!machine||device.id===machine);
 const {rows,pending,failed,refresh,ready}=useSubscriptionDiscovery(scoped);
 const [going,setGoing]=useState<string|null>(null),[error,setError]=useState<string|null>(null);
 const live=useRef(true),committing=useRef(false);
 useEffect(()=>{live.current=true;return()=>{live.current=false;};},[]);
 useEffect(()=>setError(null),[machine]);
 const words=query.trim().toLocaleLowerCase().split(/\s+/).filter(Boolean);
 const name=(row:DiscoveredSubscription)=>accounts.find(account=>account.reading.account===row.account)?.reading.name??row.vendor;
 const shown=rows.filter(row=>words.every(word=>[name(row),row.vendor,row.provider,row.device.shown].some(value=>value.toLocaleLowerCase().includes(word))));
 const go=async(row:DiscoveredSubscription)=>{
  if(committing.current||!ready(row.device.id))return;committing.current=true;setGoing(subscriptionKey(row));setError(null);
  try{
   // Even an existing remote ID goes through import to adopt its document here.
   const id=await importSubscription(row.device.id,row.provider);
   if(live.current)await onImported(id);
  }catch(reason){if(live.current)setError(String(reason instanceof Error?reason.message:reason));}
  finally{committing.current=false;if(live.current)setGoing(null);}
 };
 const side:SideRow[]=shown.map(row=>({
  id:subscriptionKey(row),group:machine?'':row.device.id,pinned:false,face:{machine:row.device.face},mark:providerKind(row.provider),
  title:name(row),sub:row.device.shown,find:[name(row),row.vendor,row.provider,row.device.shown].join(' '),
  corners:{top:going===subscriptionKey(row)?gui.subscriptions_importing:row.account?gui.subscriptions_added:gui.import_sessions},
  dim:!ready(row.device.id)||going!==null,menu:[],onOpen:()=>void go(row),
  rowData:{'data-subscription-row':subscriptionKey(row)},
  openData:{'data-subscription-machine':row.device.id,'data-subscription-provider':row.provider,'aria-disabled':!ready(row.device.id)||going!==null},
 }));
 const problems=failed.map(({device,error})=><div key={device.id} data-subscription-status={device.id} className="px-group [&>[data-empty-state]]:h-auto [&>[data-empty-state]]:p-in">
  <RegionState state="error" message={`${device.shown} · ${error}`} onRetry={refresh}/>
 </div>);
 return <InlineTask data-quota-register-page data-subscription-discovery className="pb-nav-room" header={()=>
  <SideSeat><div data-quota-register-header data-subscription-header className="flex min-w-0 w-full flex-col gap-in py-in">
   <div className="flex min-w-0 items-center gap-in">
    <GlassCircle aria-label={gui.back} disabled={going!==null} onClick={onBack}><IconBack/></GlassCircle>
    <div className="min-w-0 flex-1"><HeaderTitle>{gui.subscriptions_import}</HeaderTitle></div>
    <div className="min-w-0 max-w-1/2"><PopupButton look="glass" className="max-w-full" label={gui.devices_tab} value={machine} onPick={onMachineChange} disabled={going!==null} mark={{'data-subscription-home':true}}
     choices={[{value:'',label:gui.sessions_all,preview:<IconDevices/>},...machines.map(device=>({value:device.id,label:device.shown,preview:<MachineAvatar face={device.face} className="size-5"/>,note:importMachineAway(device)?gui.import_status_offline:device.me?gui.machine_here:undefined}))]}/></div>
   </div>
   <div className="flex min-w-0 items-center gap-in">
    <div className="min-w-0 flex-1"><SearchField data-subscription-search aria-label={gui.subscriptions_search} placeholder={gui.search_open} value={query} onValueChange={onQueryChange}/></div>
    <GlassCapsule data-subscription-actions role="group" aria-label={gui.subscriptions_import}>
     <GlassItem data-subscription-refresh aria-label={gui.subscriptions_refresh} icon={<IconReload/>} loading={pending} disabled={going!==null||scoped.length===0} onClick={refresh}/>
     <GlassItem data-subscription-manual aria-label={gui.agent_connect} icon={<IconPlus/>} disabled={going!==null||machines.length===0} onClick={onManual}/>
    </GlassCapsule>
   </div>
   <p data-subscription-count className="min-w-0 py-xxs text-caption text-muted-foreground">{pending?gui.import_refreshing:failed.length&&rows.length===0?gui.import_discovery_status:gui.subscriptions_detected(rows.length)}</p>
   {error&&<p role="alert" data-subscription-error className="text-callout text-state-failed">{error}</p>}
  </div></SideSeat>}>
  {!pending&&side.length===0&&failed.length>0?<div data-subscription-list>{problems}</div>:<SideList rows={side} loading={pending&&rows.length===0} query="" filtered={!!query} virtual
   mark={{'data-subscription-list':''}} label={id=>machines.find(device=>device.id===id)?.shown??id}
   empty={<span data-subscription-empty>{machines.length===0?gui.subscriptions_no_computers:query?gui.no_matches:gui.subscriptions_empty}</span>}
   none={<span data-subscription-empty>{gui.no_matches}</span>}/>}
  {side.length>0&&problems}
  <TaskActions busy={going!==null}/>
 </InlineTask>;
}

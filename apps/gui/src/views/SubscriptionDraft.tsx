import {useEffect,useRef,useState} from 'react';
import {importSubscription,khorAgent,renameAccount,said,type KhorAgentView} from '@/api';
import {Input} from '@/components/ui/input';
import {Button} from '@/components/ui/button';
import {TaskActions} from '@/components/ui/dialog';
import type {DiscoveredSubscription} from '@/hooks/use-subscription-discovery';
import {gui,msg} from '@/gen/catalog';

/** Choosing a discovered login is local draft state. Only Save adopts it. */
export function SubscriptionDraft({subscription,initialName,onCancel,onSaved}:{
 subscription:DiscoveredSubscription;initialName?:string;onCancel:()=>void;
 onSaved:(view:KhorAgentView,id:string)=>void;
}){
 const [name,setName]=useState(initialName||msg.sub_auto_name(subscription.vendor)),[busy,setBusy]=useState(false),[error,setError]=useState<string|null>(null);
 const committing=useRef(false),live=useRef(true);
 useEffect(()=>{live.current=true;return()=>{live.current=false;};},[]);
 const save=async()=>{
  if(committing.current)return;committing.current=true;setBusy(true);setError(null);
  try{
   // The idempotent import also adopts remote metadata. Never run it merely
   // to obtain a preview, nor delete an existing account when cancelling.
   const id=await importSubscription(subscription.device.id,subscription.provider);
   const view=await khorAgent('read'),account=view.accounts.find(account=>account.id===id);
   if(!account)throw new Error(gui.agent_auth_failed);
   const chosen=name.trim();
   if(chosen&&chosen!==account.name)await renameAccount(id,chosen);
   if(live.current)onSaved({...view,accounts:view.accounts.map(account=>account.id===id&&chosen?{...account,name:chosen}:account)},id);
  }catch(reason){if(live.current)setError(said(reason));}
  finally{committing.current=false;if(live.current)setBusy(false);}
 };
 return <div data-subscription-draft className="space-y-group">
  <div className="space-y-row">
   <div className="space-y-in"><p className="text-callout text-muted-foreground">{gui.accounts_provider}</p><p className="text-body">{subscription.vendor}</p></div>
   <label className="flex flex-col gap-in text-callout text-muted-foreground">{gui.agent_account_name}<Input data-subscription-name value={name} disabled={busy} onChange={event=>setName(event.target.value)}/></label>
   <p className="text-callout text-secondary-foreground">{gui.subscriptions_save_note}</p>
  </div>
  {error&&<p role="alert" data-subscription-error className="text-callout text-state-failed">{error}</p>}
  <TaskActions busy={busy} close={<Button variant="ghost" disabled={busy} onClick={onCancel}>{gui.close}</Button>}
   primary={<Button variant="primary" size="auto" data-subscription-save disabled={busy} loading={busy} onClick={()=>void save()}>{gui.watch_save}</Button>}/>
 </div>;
}

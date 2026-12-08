import { useEffect, useRef, useState } from "react";
import { fetchDevices, importSubscription, khorAgent, openLink, renameAccount, said, type KhorAgentView } from "@/api";
import type { DeviceRow } from "@/gen/bindings/DeviceRow";
import type { KhorAgentAccount } from "@/gen/bindings/KhorAgentAccount";
import { gui,msg } from "@/gen/catalog";
import { ChoiceField } from "@/components/ui/choice-field";
import { Input } from "@/components/ui/input";
import { Select } from "@/components/ui/select";
import { Button } from "@/components/ui/button";
import { PopupButton } from "@/components/ui/popup-button";
import { Dialog, TaskOverlay, TaskActions, DialogHeader, DialogTitle } from "@/components/ui/dialog";
import { MachineAvatar } from "@/components/Avatar";
import { managePi, piJob, type PiJob, type PiModel, type PiProvider } from "@/lib/pi-accounts";
import {AccountUsageSetup} from './AccountUsageSetup';
import {SubscriptionImport} from './SubscriptionImport';
import type {DiscoveredSubscription} from '@/hooks/use-subscription-discovery';
import {queryKeySupported,queryNeedsAdmin,subscriptionProvider} from '@/lib/account-capabilities';

const modelCache = new Map<string, PiModel[]>();
export function PiModelField({ account, value, onChange, enabled = true, disabled = false, label = gui.agent_model_session }: { account: KhorAgentAccount | undefined; value: string; onChange: (value: string) => void; enabled?: boolean; disabled?: boolean; label?: string }) {
  const [models, setModels] = useState<PiModel[]>([]), [error, setError] = useState<string | null>(null), [busy, setBusy] = useState(false), [revision, setRevision] = useState(0);
  useEffect(() => {
    if (!enabled || !account) return;
    const controller = new AbortController();
    setModels(modelCache.get(account.id) ?? []); setBusy(true); setError(null);
    void piJob(account.home, { operation: "models", account: account.id }, controller.signal).then((state) => {
      if (controller.signal.aborted) return;
      const models = state.result?.models ?? []; if (models.length || !state.result?.trouble) { modelCache.set(account.id, models); setModels(models); } setError(state.result?.trouble ?? null);
    }, (error) => { if (!controller.signal.aborted) setError(said(error)); }).finally(() => { if (!controller.signal.aborted) setBusy(false); });
    return () => controller.abort();
  }, [account?.id, account?.home, enabled, revision]);
  return <div className="space-y-in" data-pi-model-field>
    <div data-khor-agent-model><ChoiceField label={label} value={value} selected={value} onInput={onChange} onPick={onChange} placeholder={gui.agent_model_search}
      options={models.map((m) => ({ id: m.id, label: m.name, terms: m.id, aside: [m.reasoning ? gui.agent_reasoning_capability : "", m.image ? gui.agent_image_capability : ""].filter(Boolean).join(" · ") }))} disabled={disabled || !account} /></div>
    <div className="flex items-baseline gap-in text-caption text-secondary-foreground"><span className="min-w-0 flex-1">{busy ? gui.agent_model_loading : error ?? gui.agent_model_manual}</span><Button size="sm" variant="ghost" onClick={() => setRevision((n) => n + 1)} disabled={disabled || busy || !account}>{gui.agent_model_refresh}</Button></div>
  </div>;
}

export function PiAccountForm({ account, subscription:initialSubscription, home: initialHome = "", onDone, onCancel, allowUsage=false, hideHome=false, onConnected, onSourceLockChange }: { account?: KhorAgentAccount; subscription?:DiscoveredSubscription; home?: string; onDone: (view: KhorAgentView, id: string) => void; onCancel: () => void; allowUsage?:boolean;hideHome?:boolean;onConnected?:(account:KhorAgentAccount)=>void;onSourceLockChange?:(locked:boolean)=>void }) {
  const [providers, setProviders] = useState<PiProvider[]>([]), [machines, setMachines] = useState<DeviceRow[]>([]);
  const [home, setHome] = useState(account?.home ?? initialSubscription?.device.id ?? initialHome), [providerId, setProviderId] = useState(account?.provider ?? ""), [name, setName] = useState(account?.name ?? (initialSubscription?msg.sub_auto_name(initialSubscription.vendor):""));
  const [base, setBase] = useState(account?.base_url ?? ""), [custom, setCustom] = useState(!!account?.base_url), [method, setMethod] = useState(initialSubscription?"existing":account?.auth_type ?? "api_key");
  const [state, setState] = useState<PiJob | null>(null), [job, setJob] = useState(""), [answer, setAnswer] = useState("");
  const [error, setError] = useState<string | null>(null), [busy, setBusy] = useState(false), [responding, setResponding] = useState(false);
  const [ready, setReady] = useState<KhorAgentAccount | undefined>(allowUsage||account?.configured ? account : undefined), [model, setModel] = useState(account?.default_model ?? "");
  const [queryKey,setQueryKey]=useState(''),[usageBusy,setUsageBusy]=useState(false);
  const [subscription,setSubscription]=useState<DiscoveredSubscription|null>(initialSubscription??null);
  const operation = useRef<AbortController | null>(null);
  const target = useRef(account),savingSubscription=useRef(false),alive=useRef(true);
  useEffect(()=>{if(!target.current&&initialHome)setHome(initialHome);},[initialHome]);
  useEffect(() => {
    let live = true;alive.current=true;
    void Promise.all([khorAgent("catalog"), fetchDevices()]).then(([catalog, devices]) => {
      if (!live) return;
      const choices=(catalog.data as PiProvider[]).filter((p) => p.chat && p.methods.length);setProviders(choices);
      if(initialSubscription)setProviderId(choices.find(provider=>subscriptionProvider(provider.id)===initialSubscription.provider)?.id??"");
      const computers = devices.filter((d) => d.hosts && d.sponsor === null); setMachines(computers);
      setHome((old) => old || computers.find((d) => d.me)?.id || computers[0]?.id || "");
    }, (error) => { if (live) setError(said(error)); });
    return () => { live = false;alive.current=false;operation.current?.abort(); };
  }, []);
  useEffect(() => { setAnswer(""); }, [state?.ask]);
  const provider = providers.find((p) => p.id === providerId), machine = machines.find((d) => d.id === home);
  const providerName=provider?.id==="newapi"?gui.accounts_provider_newapi:provider?.name??"";
  const clearSubscription=()=>{if(subscription){setSubscription(null);if(!target.current)onSourceLockChange?.(false);}};
  const methods=provider?[...provider.methods,...(allowUsage&&(!target.current||subscription)&&subscriptionProvider(provider.id)?[{id:'existing',label:gui.account_existing_login}]:[]),...(allowUsage&&!target.current&&queryKeySupported(provider.id)?[{id:'query',label:gui.account_query_key}]:[])]:[];
  useEffect(() => { if (provider && !methods.some((m) => m.id === method)) setMethod(provider.methods[0]?.id ?? "api_key"); }, [provider, method,allowUsage]);
  const selectProvider = (id: string) => { if(id===providerId)return;if(subscription&&name===msg.sub_auto_name(subscription.vendor))setName("");clearSubscription();setProviderId(id); setMethod(providers.find((p) => p.id === id)?.methods[0]?.id ?? "api_key"); setBase(""); setCustom(id === "newapi"); setError(null); };
  const connected=(found:KhorAgentAccount)=>{target.current=found;setReady(found);setModel(found.default_model);setName(found.name);setProviderId(found.provider);setHome(found.home);onConnected?.(found);};
  const selectSubscription=async(row:DiscoveredSubscription)=>{
    if(!row.account){setSubscription(row);if(!name.trim())setName(msg.sub_auto_name(row.vendor));onSourceLockChange?.(true);return;}
    setBusy(true);setError(null);
    try{
      const view=await khorAgent('read'),found=view.accounts.find(account=>account.id===row.account);
      if(found){setSubscription(row);connected(found);}else{setSubscription(row);if(!name.trim())setName(msg.sub_auto_name(row.vendor));onSourceLockChange?.(true);}
    }catch(reason){setError(said(reason));}
    finally{setBusy(false);}
  };
  const connect = async () => {
    if (!home || !provider) { setError(gui.agent_provider_missing); return; }
    if(providerId==="newapi"&&!base.trim()){setError(msg.account_needs_address);return;}
    const controller = new AbortController(); operation.current = controller; setBusy(true); setError(null);
    try {
      if(method==='query'){
        if(!queryKey.trim())throw new Error(gui.need_key);
        const result=await managePi(home,{operation:'usage_configure',provider:providerId,name:name.trim()||providerName,base_url:base.trim()||null,key:queryKey.trim()});
        if(!result.accountInfo)throw new Error(gui.agent_auth_failed);setQueryKey('');connected(result.accountInfo);return;
      }
      const result = await piJob(home, { operation: "login", account: target.current?.id, provider: providerId, name: name.trim() || providerName, baseUrl: custom ? base.trim() : "", authType: method }, controller.signal, (state, id) => { setState(state); setJob(id); });
      const view = await khorAgent("read"), found = result.accountInfo ?? view.accounts.find((a) => a.id === result.account);
      if (!found) throw new Error(gui.agent_auth_failed);
      connected(found);setState(result);
    } catch (error) { if (!controller.signal.aborted) { setError(said(error)); setState(null); } }
    finally { if (!controller.signal.aborted) setBusy(false); }
  };
  const reply = async () => {
    if (!job || !state?.prompt || responding || (state.prompt.type !== "text" && !answer.trim())) return;
    setResponding(true); setError(null);
    try { await managePi(home, { operation: "reply", job, ask: state.ask, value: answer }); setState((s) => s ? { ...s, status: "running", prompt: undefined } : s); setAnswer(""); }
    catch (error) { setError(said(error)); }
    finally { setResponding(false); }
  };
  const finish = async () => {
    if (!ready || (!allowUsage&&!model.trim()) || busy || usageBusy) return;
    setBusy(true); setState(null); setError(null);
    try {
      let saved=ready;
      if(ready.configured&&model.trim()){const result=await managePi(ready.home,{operation:'default',account:ready.id,model:model.trim()});saved=result.accountInfo??{...ready,default_model:model.trim()};}
      if(allowUsage&&name.trim()&&name.trim()!==ready.name){const result=await managePi(ready.home,{operation:'usage_configure',account:ready.id,name:name.trim()});saved=result.accountInfo??{...saved,name:name.trim()};}
      const view=await khorAgent('read');onDone({...view,accounts:[...view.accounts.filter(a=>a.id!==saved.id),saved]},ready.id);
    }
    catch (error) { setError(said(error)); }
    finally { setBusy(false); }
  };
  const saveSubscription=async()=>{
    if(!subscription||savingSubscription.current)return;savingSubscription.current=true;setBusy(true);setError(null);
    try{
      const id=await importSubscription(subscription.device.id,subscription.provider);
      const view=await khorAgent('read'),found=view.accounts.find(account=>account.id===id);
      if(!found)throw new Error(gui.agent_auth_failed);
      const chosen=name.trim();if(chosen&&chosen!==found.name)await renameAccount(id,chosen);
      if(alive.current)onDone({...view,accounts:view.accounts.map(account=>account.id===id&&chosen?{...account,name:chosen}:account)},id);
    }catch(reason){if(alive.current)setError(said(reason));}
    finally{savingSubscription.current=false;if(alive.current)setBusy(false);}
  };
  return <div className="space-y-group" data-pi-account-form data-subscription-draft={!ready&&subscription?true:undefined}>
    {((!ready&&(!busy||subscription))||(allowUsage&&ready)) && <div className="space-y-row">
      {!hideHome&&<div className="space-y-in"><label className="block text-callout text-muted-foreground">{gui.agent_credential_home}</label><ChoiceField label={gui.agent_credential_home} value={machine?.name ?? ""} selected={home} disabled={!!target.current || !!initialHome} options={machines.map((m) => ({ id: m.id, label: m.name, icon: <MachineAvatar face={m.face} className="h-ctl-sm w-ctl-sm shrink-0" /> }))} onPick={setHome} /></div>}
      <div className="space-y-in"><label className="block text-callout text-muted-foreground">{gui.accounts_provider}</label><ChoiceField presentation="plain" label={gui.accounts_provider} value={providerName} selected={providerId} placeholder={gui.choice_placeholder} disabled={!!target.current||busy} options={providers.map((p) => ({ id: p.id, label: p.id === "newapi" ? gui.accounts_provider_newapi : p.name, terms: p.id === "newapi" ? `newapi new-api New API ${p.name} ${gui.agent_compatible_provider}` : p.id }))} onPick={selectProvider} /></div>
      {provider && (!ready||subscription||ready.auth_type) && <div className="space-y-in"><span className="text-callout text-muted-foreground">{gui.add_auth}</span><PopupButton look="field" label={gui.add_auth} value={subscription?"existing":ready?.auth_type??method} disabled={busy||!!ready} onPick={value=>{clearSubscription();setMethod(value);}} choices={methods.map((m) => ({ value: m.id, label: m.label,mark:{'data-account-method':m.id} }))} /></div>}
      <label className="flex flex-col gap-in text-callout text-muted-foreground">{gui.agent_account_name}<Input data-account-name disabled={busy} value={name} onChange={(e) => setName(e.target.value)} placeholder={providerName} /></label>
      {!ready&&provider&&method!=='existing' && (providerId === "newapi" || custom ? <label className="flex flex-col gap-in text-callout text-muted-foreground">{gui.agent_base_url}<Input value={base} onChange={(e) => {setBase(e.target.value);setError(null);}} placeholder="https://" autoCapitalize="off" autoCorrect="off" spellCheck={false} /></label> : <Button variant="ghost" size="sm" onClick={() => setCustom(true)}>{gui.agent_base_override}</Button>)}
      {!ready&&method==='query'&&<label className="flex flex-col gap-in text-callout text-muted-foreground">{gui.account_query_key}<Input type="password" data-account-initial-query autoComplete="off" value={queryKey} onChange={e=>{setQueryKey(e.target.value);setError(null);}}/>{queryNeedsAdmin(providerId)&&<span className="text-caption text-secondary-foreground">{gui.accounts_needs_admin}</span>}</label>}
      {!ready&&provider&&method==='existing'&&!subscription&&<SubscriptionImport devices={machines} registered={[]} machine={home} provider={subscriptionProvider(providerId)??undefined} actions={false} onCancel={onCancel} onSelect={row=>void selectSubscription(row)}/>}
      {!ready&&<p className="text-callout text-secondary-foreground">{subscription?gui.subscriptions_save_note:gui.agent_auth_local}</p>}
    </div>}
    {!ready && busy && !subscription && <div className="space-y-row" aria-busy={state?.status === "running"}>
      <p className="text-callout text-secondary-foreground">{gui.agent_auth_wait}</p>
      {(state?.events ?? []).map((event, index) => <div key={index} className="space-y-in text-callout">
        {(event.message || event.instructions) && <p className="whitespace-pre-wrap break-words">{event.message ?? event.instructions}</p>}
        {event.links?.map((link) => <Button key={link.url} variant="ghost" onClick={() => void openLink(link.url).catch((e) => setError(said(e)))}>{link.label ?? gui.agent_auth_open}</Button>)}
        {event.userCode && <p className="select-text font-mono text-read" data-selectable>{event.userCode}</p>}
        {(event.url || event.verificationUri) && <Button variant="secondary" onClick={() => void openLink(event.url ?? event.verificationUri!).catch((e) => setError(said(e)))}>{gui.agent_auth_open}</Button>}
      </div>)}
      {state?.prompt && <div className="space-y-in" key={state.ask}>
        <label className="block text-callout text-muted-foreground" htmlFor="pi-auth-answer">{state.prompt.message}</label>
        {state.prompt.type === "select" ? <Select id="pi-auth-answer" aria-label={state.prompt.message} value={answer} items={[{value:'',label:gui.choice_placeholder,disabled:true},...(state.prompt.options ?? []).map(option=>({value:option.id,label:option.label}))]} onValueChange={setAnswer} /> : <Input id="pi-auth-answer" data-pi-auth-answer type={state.prompt.type === "secret" ? "password" : "text"} autoComplete="off" autoCapitalize="off" autoCorrect="off" spellCheck={false} value={answer} placeholder={state.prompt.placeholder} onChange={(e) => setAnswer(e.target.value)} onKeyDown={(e) => { if (e.key === "Enter" && !e.nativeEvent.isComposing) { e.preventDefault(); void reply(); } }} />}
        <Button data-pi-auth-continue disabled={responding || (state.prompt.type !== "text" && !answer.trim())} onClick={() => void reply()}>{gui.agent_auth_continue}</Button>
      </div>}
    </div>}
    {ready&&<div data-account-capabilities className="space-y-group">
      {allowUsage&&<p className="text-callout text-secondary-foreground">{gui.account_ready}</p>}
      <section className="space-y-row" data-account-model>
       {allowUsage&&<h3 className="text-callout font-medium">{gui.agent_account_inference}</h3>}
       {ready.configured?<><label className="block text-callout text-muted-foreground">{gui.agent_default_model}</label><PiModelField account={ready} value={model} onChange={setModel} label={gui.agent_default_model} disabled={busy||usageBusy}/></>:<p className="text-callout text-secondary-foreground">{gui.account_model_unavailable}</p>}
       <Button variant="ghost" size="sm" data-account-model-connect disabled={busy||usageBusy} onClick={()=>{clearSubscription();setReady(undefined);setState(null);setMethod(ready.auth_type??provider?.methods[0]?.id??'api_key');}}>{ready.configured?gui.agent_auth_retry:gui.agent_account_auth}</Button>
      </section>
      {allowUsage&&<AccountUsageSetup account={ready} onAccount={updated=>{target.current=updated;setReady(updated);}} onBusy={setUsageBusy}/>}
    </div>}
    {error && <p role="alert" className="whitespace-pre-wrap break-words text-callout text-state-failed">{error}</p>}
    <TaskActions busy={usageBusy||(busy&&!["waiting","running"].includes(state?.status??""))} close={<Button variant="ghost" disabled={usageBusy} onClick={() => { operation.current?.abort(); onCancel(); }}>{gui.close}</Button>} primary={ready ? <Button variant="primary" size="auto" data-pi-save-default disabled={busy||usageBusy||(!allowUsage&&!model.trim())} onClick={() => void finish()}>{allowUsage?gui.watch_save:gui.agent_model_save_default}</Button> : subscription&&method==='existing' ? <Button variant="primary" size="auto" data-subscription-save disabled={busy} loading={busy} onClick={()=>void saveSubscription()}>{gui.watch_save}</Button> : !busy&&method!=='existing' && <Button variant="primary" size="auto" disabled={!provider || !home} data-pi-connect onClick={() => void connect()}>{gui.agent_connect}</Button>}/>
  </div>;
}
export function PiAccountDialog({ open, onOpenChange, account, home, onDone, restoreFocus = true }: { open: boolean; onOpenChange: (open: boolean) => void; account?: KhorAgentAccount; home?: string; onDone: (view: KhorAgentView, id: string) => void; restoreFocus?: boolean }) {
  const title = useRef<HTMLHeadingElement>(null);
  return <Dialog open={open} onOpenChange={onOpenChange}><TaskOverlay purpose="edit" scrollable data-pi-account-dialog onOpenAutoFocus={(e) => { e.preventDefault(); title.current?.focus(); }} onCloseAutoFocus={(e) => { if (!restoreFocus) e.preventDefault(); }}><DialogHeader><DialogTitle ref={title} tabIndex={-1}>{account ? gui.agent_model_account : gui.agent_account_add}</DialogTitle></DialogHeader>{open && <PiAccountForm key={account?.id ?? home ?? "new"} account={account} home={home} onCancel={() => onOpenChange(false)} onDone={(view, id) => { onDone(view, id); onOpenChange(false); }} />}</TaskOverlay></Dialog>;
}

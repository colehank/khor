import {useAgentDiscovery} from '@/hooks/use-agent-discovery';
import {importFailure} from '@/lib/session-import-feedback';
import {isImportApplying,markImportApplying} from '@/lib/session-import-progress';
import {useFocusedPage} from "@/lib/focused-page";
/** Discovery owns the import operation surface. Reading owns one ephemeral content tab. */
import {createContext,useCallback,useContext,useEffect,useMemo,useRef,useState,type KeyboardEvent} from 'react';
import {createPortal} from 'react-dom';
import {useCommittedCallback} from '@/hooks/use-committed-callback';
import {ImportBackControl,ImportMachineControl,ImportAgentControl,ImportSearchControl,ImportQueryField,ImportArrangementControl,ImportActionControls} from '@/views/SessionImportControls';
import {agentFleet,sessionImport,type DeviceRow,type ImportCatalog,type ImportRow} from '@/api';
import {importMachineAway} from '@/components/ImportPicker';
import {ListPane} from '@/components/ListPane';
import {SideSeat} from '@/components/SideHead';
import {SideList,type SideRow} from '@/components/SideList';
import {ScrollArea} from '@/components/ScrollArea';
import {sessionKind} from '@/components/SessionFace';
import {HeaderTitle} from '@/components/HeaderIdentity';
import {Button} from '@/components/ui/button';
import {IconCheck} from '@/components/icons';
import {ListReadingContext} from '@/hooks/use-list-reading';
import type {PaneWidth} from '@/hooks/use-list-width';
import {importAction,canPreviewImport,importAgentChoices,importRows,importRowKey,importWorkspaces,importRefreshChoices,importPreviewRevision,importPreviewRefreshRequired} from '@/lib/session-import';
import {readImportCatalog,refreshImportCatalog,receiveImportCatalog,type ImportSource} from '@/lib/session-import-source';
import {openImportPreview,readImportMessage,type ImportPreview} from '@/lib/session-import-preview';
import {claimImportIntent,settleImportIntent} from '@/lib/session-import-intent';
import {gui,speaking} from '@/gen/catalog';
import {agoOf} from '@/words';
import {imeKey} from '@/lib/ime';
import {ChevronDown,ChevronRight,FolderOpen} from 'lucide-react';
import '@/styles/session-directory.css';

const why=(error:unknown)=>importFailure(error,undefined,gui.import_refresh_required);
type Choice={home:string;row:ImportRow};
const archivedImportRow=(row:ImportRow)=>row.archived===true||row.reason==='stale'||(
  !!row.updated_at&&Number.isFinite(Date.parse(row.updated_at))&&Date.now()-Date.parse(row.updated_at)>30*86400000
);
const importTreeItems=(target:HTMLElement)=>{
  const tree=target.closest('[role="tree"]');
  return tree?[...tree.querySelectorAll<HTMLElement>('[role="treeitem"]')]:[];
};
const focusImportTreeItem=(event:KeyboardEvent<HTMLElement>,direction:'next'|'previous'|'first'|'last')=>{
  const items=importTreeItems(event.currentTarget),index=items.indexOf(event.currentTarget);
  if(index<0)return;
  const next=direction==='first'?items[0]:direction==='last'?items.at(-1):items[index+(direction==='next'?1:-1)];
  if(!next)return;
  event.preventDefault();items.forEach(item=>{item.tabIndex=item===next?0:-1;});next.focus({preventScroll:true});
};
/** Tree disclosure follows the same keyboard model as Finder's outline views.
 * Right opens a closed group, left closes an open group or returns to its
 * parent, and the vertical keys move through visible tree items. */
const importTreeRowKeyDown=(event:KeyboardEvent<HTMLElement>,open:()=>void)=>{
  const current=event.currentTarget;
  if(event.key==='Enter'||event.key===' '){event.preventDefault();open();return;}
  if(event.key==='ArrowRight'&&current.getAttribute('aria-expanded')==='false'){
    event.preventDefault();open();return;
  }
  if(event.key==='ArrowLeft'){
    if(current.getAttribute('aria-expanded')==='true'){
      event.preventDefault();open();return;
    }
    const archiveParent=current.closest('.session-import-archive-rows')?.parentElement?.querySelector<HTMLElement>('.session-import-archive-head');
    const workspaceParent=current.closest('.session-import-workspace')?.querySelector<HTMLElement>('.session-import-workspace-head');
    const parent=archiveParent??workspaceParent;
    if(parent&&parent!==current){event.preventDefault();importTreeItems(current).forEach(item=>{item.tabIndex=item===parent?0:-1;});parent.focus({preventScroll:true});return;}
  }
  if(event.key==='ArrowDown')focusImportTreeItem(event,'next');
  else if(event.key==='ArrowUp')focusImportTreeItem(event,'previous');
  else if(event.key==='Home')focusImportTreeItem(event,'first');
  else if(event.key==='End')focusImportTreeItem(event,'last');
};

/** Keep the directory's secondary facts compact and stable across rows. */
const formatImportBytes=(bytes:bigint|number)=>{
  const value=typeof bytes==='bigint'?Number(bytes):bytes;
  if(value<1024)return `${value} B`;
  if(value<1024*1024)return `${(value/1024).toFixed(1)} KB`;
  if(value<1024*1024*1024)return `${(value/(1024*1024)).toFixed(1)} MB`;
  return `${(value/(1024*1024*1024)).toFixed(1)} GB`;
};
const importRowStats=(row:ImportRow)=>{
  const messages=row.message_count==null?'—':row.message_count.toLocaleString();
  const size=row.size_bytes==null?'—':formatImportBytes(row.size_bytes);
  return `${messages} 条消息 · ${size}`;
};

// Shell refreshes advance the clock. Only mounted timestamps need that tick,
// even when the catalog contains thousands of sessions.
const ImportClock = createContext(0);
function ImportAge({at}: {at: number}) {
  const now = useContext(ImportClock);
  return <span title={gui.import_updated_at}>{agoOf(now - at)}</span>;
}

function MessageExcerpt({load}:{load:(signal:AbortSignal)=>Promise<string>}){
  const viewport=useContext(ListReadingContext),element=useRef<HTMLSpanElement>(null);
  const [text,setText]=useState('');
  useEffect(()=>{
    const controller=new AbortController();let started=false;
    const observer=new IntersectionObserver(entries=>{
      if(started||!entries.some(entry=>entry.isIntersecting))return;started=true;observer.disconnect();
      void load(controller.signal).then(text=>{if(!controller.signal.aborted)setText(text);},()=>{});
    },{root:viewport});
    if(element.current)observer.observe(element.current);
    return()=>{observer.disconnect();controller.abort();};
  },[load,viewport]);
  return <span ref={element} data-import-message title={text}>{text||'\u00a0'}</span>;
}

export function SessionImportSidebar({devices,pane,narrow,watchCatalog,preview,onCancel,onPreview,onClosePreview,onSyncPreview,onImported,onFailure,onOpen,fullPage=false,embedded=false,machine:controlledMachine,onMachineChange,headerActionTarget}:{
  devices:DeviceRow[];pane:PaneWidth|null;narrow:boolean;watchCatalog:boolean;preview:ImportPreview|null;fullPage?:boolean;embedded?:boolean;
  machine?:string;onMachineChange?:(id:string)=>void;
  headerActionTarget?:HTMLElement|null;
  onSyncPreview:(previous:ImportPreview,next:ImportPreview)=>void;
  onFailure:(key:string,issue:string)=>void;
  onCancel:()=>void;onPreview:(preview:ImportPreview)=>void;onClosePreview?:()=>void;onImported:(choice:Choice,id:string)=>void;onOpen?:(id:string)=>void;
}){
  useFocusedPage();
  const machines=useMemo(()=>devices.filter(machine=>machine.hosts&&!machine.sponsor),[devices]);
  const [machine,setMachine]=useState<string|null>(null);
  const home=(controlledMachine||machine||machines.find(device=>device.me)?.id||machines[0]?.id)||null;
  const device=machines.find(device=>device.id===home);
  const offline=!!home&&(!device||!!importMachineAway(device));
  const [sources,setSources]=useState<Record<string,ImportSource>>({});
  const sourcesRef=useRef(sources);sourcesRef.current=sources;
  const [queriedHome,setQueriedHome]=useState<string|null>(null);
  const [query,setQuery]=useState(''),[agent,setAgent]=useState('');
  const [searching,setSearching]=useState(false),searchField=useRef<HTMLInputElement>(null);
  useEffect(()=>{if(searching)searchField.current?.focus({preventScroll:true});},[searching]);
  const [arrange,setArrange]=useState<'workspace'|'recent'>('workspace');
  const [expandedWorkspaces,setExpandedWorkspaces]=useState<Set<string>>(new Set());
  const [expandedArchives,setExpandedArchives]=useState<Set<string>>(new Set());
  const [refreshing,setRefreshing]=useState(false),[batch,setBatch]=useState(false);
  // Preserve the list while checking an older snapshot. A slow provider
  // must not block rows already confirmed by another provider.
  const [checking,setChecking]=useState<ReadonlySet<string>>(new Set());
  const focus=preview?.home===home?preview.row.agent:agent;
  useAgentDiscovery(watchCatalog&&!offline&&!batch&&!refreshing?home:null,focus);
  const [picked,setPicked]=useState(new Map<string,Choice>());
  const [error,setError]=useState<string|null>(null);
  const [imported,setImported]=useState(0),[failures,setFailures]=useState<Record<string,string>>({});
  const epoch=useRef(0),live=useRef(true),applying=useRef(false);
  const previewKey=preview?importRowKey(preview.home,preview.row):null;
  const deliveries=useRef(new Map<string,string>());
  const admitted=useRef(new Map<string,string>());
  const previews=useRef(new Map<string,Promise<ImportPreview>>());
  const excerpts=useRef(new Map<string,{signal:AbortSignal;read:Promise<string>}>());
  const waiting=useRef<(()=>void)[]>([]),running=useRef(0);
  const source=!offline&&home===queriedHome&&home?sources[home]:undefined,catalog=source?.catalog;
  const agents=useMemo(()=>catalog?importAgentChoices(catalog,source?.fleet??null):[],[catalog,source?.fleet]);
  // A refreshed source may not yet include the completed read-only admission.
  // Sort with the same receipt that owns the row's displayed imported state.
  const rows=useMemo(()=>importRows(catalog?.rows.filter(row=>catalog.agents.some(item=>
    item.agent===row.agent&&(item.status==='sessions'||item.status==='failed'&&canPreviewImport(row,item))
  )).map(row=>{
    const id=admitted.current.get(importRowKey(home!,row));
    return id?{...row,existing_id:id,legacy_readonly:false,takeover:false}:row;
  })??[],agent,'',query),[catalog,home,agent,query]);
  const language=speaking(),unknownDirectory=gui.import_directory_unknown;
  const workspaces=useMemo(()=>importWorkspaces(rows),[rows]);
  useEffect(()=>{
    setExpandedWorkspaces(previous=>{
      const available=new Set(workspaces.map(group=>group.cwd));
      const next=new Set([...previous].filter(key=>available.has(key)));
      if(next.size===0&&workspaces[0])next.add(workspaces[0].cwd);
      return next;
    });
  },[workspaces]);
  // The menu count describes the same sources offered by the filter.
  const identified=catalog?agents.length:null;
  useEffect(()=>{live.current=true;return()=>{live.current=false;epoch.current++;};},[]);

  const checkSource=async(selected:string,agent:string,generation:number)=>{
    try{
      const fresh=await refreshImportCatalog(selected,agent);
      if(generation===epoch.current)setSources(was=>receiveImportCatalog(was,selected,fresh));
    }catch{
      if(generation!==epoch.current)return;
      // A failed refresh can still change which sessions are readable or importable.
      const failed=await readImportCatalog(selected).catch(()=>null);
      if(generation===epoch.current&&failed)setSources(was=>receiveImportCatalog(was,selected,failed));
    }finally{
      if(generation===epoch.current)setChecking(was=>{
        const next=new Set(was);next.delete(agent);return next;
      });
    }
  };
  const refresh=async(selected:string,force=false)=>{
    const generation=++epoch.current;
    setRefreshing(true);setError(null);
    setChecking(new Set(sourcesRef.current[selected]?.catalog.agents.map(item=>item.agent)));
    try{
      const [catalog,fleet]=await Promise.all([readImportCatalog(selected),agentFleet(selected).catch(()=>null)]);
      if(generation!==epoch.current)return;
      setSources(was=>receiveImportCatalog(was,selected,catalog,fleet));
      setQueriedHome(selected);
      const choices=importRefreshChoices(catalog,fleet,force);
      setChecking(new Set(choices.map(item=>item.agent)));
      let index=0;
      const worker=async()=>{while(generation===epoch.current&&index<choices.length){
        await checkSource(selected,choices[index++].agent,generation);
      }};
      await Promise.all([worker(),worker()]);
    }catch(error){if(generation===epoch.current){setQueriedHome(null);setSources(was=>{const next={...was};delete next[selected];return next;});setError(why(error));}}
    finally{if(generation===epoch.current){setChecking(new Set());setRefreshing(false);}}
  };
  useEffect(()=>{
    epoch.current++;setQueriedHome(null);setChecking(new Set());setRefreshing(false);setError(null);
    if(home&&!offline)void refresh(home);
    return()=>{epoch.current++;};
    // Reachability is part of the request lifetime: offline cached rows never render.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  },[home,offline]);
  useEffect(()=>{
    if(!home||offline)return;
    const updated=(event:Event)=>{const catalog=(event as CustomEvent<ImportCatalog>).detail;
      if(catalog?.home!==home)return;
      const previous=sourcesRef.current[home]?.catalog;
      if(!previous||catalog.at_ms<previous.at_ms)return;
      setSources(was=>receiveImportCatalog(was,home,catalog));
      setFailures(was=>{
        if(!Object.keys(was).length)return was;
        const refreshed=new Set(catalog.agents.filter(agent=>agent.at_ms!==previous.agents.find(old=>old.agent===agent.agent)?.at_ms).map(agent=>agent.agent));
        const next={...was};
        for(const row of catalog.rows){
          if(refreshed.has(row.agent)||row.existing_id&&!row.legacy_readonly)delete next[importRowKey(home,row)];
        }
        return next;
      });
      setPicked(was=>{
        if(!was.size)return was;
        const next=new Map(was);
        for(const row of catalog.rows){
          if(row.existing_id&&!row.legacy_readonly)next.delete(importRowKey(home,row));
        }
        return next.size===was.size?was:next;
      });
    };
    window.addEventListener('agent-catalog:updated',updated);
    return()=>window.removeEventListener('agent-catalog:updated',updated);
  },[home,offline]);

  const getPreview=useCallback((home:string,row:ImportRow,key:string)=>{
    let read=previews.current.get(key);
    if(!read){
      read=openImportPreview(home,row);
      previews.current.set(key,read);
      void read.catch(()=>{if(previews.current.get(key)===read)previews.current.delete(key);});
    }
    while(previews.current.size>96)previews.current.delete(previews.current.keys().next().value!);
    return read;
  },[]);
  const message=useCallback(async(home:string,row:ImportRow,signal:AbortSignal)=>{
    const source=sourcesRef.current[home]?.catalog.agents.find(item=>item.agent===row.agent);
    const key=importPreviewRevision(home,row,source);
    const cached=excerpts.current.get(key);if(cached&&!cached.signal.aborted)return cached.read;
    const read=(async()=>{
      await new Promise<void>(resolve=>{if(running.current<2){running.current++;resolve();}else waiting.current.push(resolve);});
      try{if(signal.aborted||!live.current)return '';return await readImportMessage(await getPreview(home,row,key),signal);}
      finally{const next=waiting.current.shift();if(next)next();else running.current--;}
    })();
    excerpts.current.set(key,{signal,read});
    const evict=()=>{if(excerpts.current.get(key)?.read===read)excerpts.current.delete(key);};
    void read.then(()=>{if(signal.aborted)evict();},evict);
    while(excerpts.current.size>96)excerpts.current.delete(excerpts.current.keys().next().value!);
    return read;
  },[getPreview]);
  const showPreview=useCommittedCallback((row:ImportRow)=>{
    if(!home||offline)return;
    const sameRow=preview&&preview.home===home&&importRowKey(home,preview.row)===importRowKey(home,row);
    if(sameRow&&onClosePreview){onClosePreview();return;}
    const watching=row.legacy_readonly&&(row.execution==='live'||row.reason==='running_elsewhere');
    // A row click is always a lightweight selection. Even an already
    // imported Khor row first renders its latest-message peek. Opening the
    // full conversation remains an explicit action from that peek.
    if(row.existing_id&&(!row.legacy_readonly||watching)){
      if(!fullPage||!embedded){onOpen?.(row.existing_id);return;}
      const sourceAgent=catalog?.agents.find(item=>item.agent===row.agent);
      const key=importRowKey(home,row);
      // Leave the revision unset so the catalog effect performs the bounded
      // preview read instead of treating this click as an already-resolved
      // selection.
      onPreview({home,row,source:sourceAgent,id:key,locator:'',pending:true});
      return;
    }
    setError(null);
    const sourceAgent=catalog?.agents.find(item=>item.agent===row.agent);
    const key=importRowKey(home,row);
    const refreshRequired=source&&sourceAgent
      ?importPreviewRefreshRequired(source.catalog,sourceAgent,row,performance.now()-source.receivedAt)
      :row.reason==='adapter_unavailable'||row.reason==='restore_unsupported'||row.reason==='stale';
    if(!batch&&!checking.has(row.agent)&&refreshRequired){
      setChecking(was=>new Set(was).add(row.agent));
      void checkSource(home,row.agent,epoch.current);
    }else if(!checking.has(row.agent)&&!canPreviewImport(row,sourceAgent)){
      onPreview({home,row,source:sourceAgent,id:key,locator:'',revision:importPreviewRevision(home,row,sourceAgent),issue:failures[key]??gui.import_read_unsupported});
      return;
    }
    // Only an explicit click can open a tab. A slow reply can update that
    // same selection, but must never navigate back to it.
    if(preview&&previewKey===key&&preview.locator){
      onPreview({...preview,pending:true});
    }else onPreview({home,row,source:sourceAgent,id:key,locator:'',pending:true});
  });
  const syncPreview=useCommittedCallback(onSyncPreview);
  useEffect(()=>{
    if(!preview||!previewKey||preview.home!==home||batch)return;
    if(!catalog&&!offline&&!error)return;
    const row=catalog?.rows.find(item=>item.agent===preview.row.agent&&item.native_id===preview.row.native_id);
    if(!row){
      const issue=offline?gui.import_status_offline:error??gui.import_source_changed;
      if(preview.pending||preview.issue!==issue)syncPreview(preview,{...preview,pending:false,revision:undefined,issue});
      return;
    }
    const sourceAgent=catalog?.agents.find(item=>item.agent===row.agent);
    const revision=importPreviewRevision(home,row,sourceAgent);
    const pending=checking.has(row.agent);
    if(preview.revision===revision){
      if(!!preview.pending!==pending)syncPreview(preview,{...preview,pending});
      return;
    }
    if(!preview.pending){
      syncPreview(preview,{...preview,pending:true});
      return;
    }
    const unavailable=(issue:string)=>syncPreview(preview,{home,row,source:sourceAgent,id:previewKey,locator:'',revision,pending,issue:failures[previewKey]??issue});
    if(!canPreviewImport(row,sourceAgent)){
      unavailable(gui.import_read_unsupported);
      return;
    }
    let stopped=false;
    void getPreview(home,row,revision).then(value=>{
      if(!stopped)syncPreview(preview,{...value,row,source:sourceAgent,revision,pending,issue:failures[previewKey]});
    },error=>{
      if(!stopped)unavailable(importFailure(error,row,gui.content_unreadable));
    });
    return()=>{stopped=true;};
  },[catalog,checking,failures,home,offline,error,batch,preview,previewKey,getPreview,syncPreview]);
  const selected=[...picked.values()];
  const eligible=selected.filter(choice=>{
    if(choice.home===home&&checking.has(choice.row.agent))return false;
    const machine=devices.find(device=>device.id===choice.home),catalog=sources[choice.home]?.catalog;
    const row=catalog?.rows.find(row=>importRowKey(choice.home,row)===importRowKey(choice.home,choice.row));
    return machine&&!importMachineAway(machine)&&row&&!admitted.current.has(importRowKey(choice.home,row))&&importAction(row,catalog?.agents.find(agent=>agent.agent===row.agent))==='import';
  });
  const canImport=eligible.length>0;
  const apply=async()=>{
    if(!canImport||applying.current)return;
    applying.current=true;setBatch(true);setError(null);setImported(0);
    setFailures(was=>Object.fromEntries(Object.entries(was).filter(([key])=>!eligible.some(choice=>importRowKey(choice.home,choice.row)===key))));
    for(const choice of eligible){
      if(!live.current)break;
      const key=importRowKey(choice.home,choice.row),row=sources[choice.home]?.catalog.rows.find(row=>importRowKey(choice.home,row)===key);
      if(!row||isImportApplying(choice.home,row.agent,row.native_id))continue;
      markImportApplying(choice.home,row.agent,row.native_id,true);
      try{
        const action=importAction(row,sources[choice.home]?.catalog.agents.find(agent=>agent.agent===row.agent));let id:string;
        if(action==='import'){
          const token=deliveries.current.get(key)??await claimImportIntent(choice.home,row.agent,row.native_id,'import');deliveries.current.set(key,token);
          const reply=await sessionImport(choice.home,{kind:'apply',agent:row.agent,native_id:row.native_id,intent:'import',token});
          if(reply.kind!=='imported'||reply.home!==choice.home||reply.intent!=='import')throw new Error(gui.import_source_changed);id=reply.id;
          await settleImportIntent(choice.home,row.agent,row.native_id,'import',token).then(()=>deliveries.current.delete(key),()=>undefined);
        }else throw new Error(gui.import_source_changed);
        if(!live.current)break;
        admitted.current.set(key,id);
        setPicked(was=>{const next=new Map(was);next.delete(key);return next;});setImported(count=>count+1);
        setSources(was=>{const old=was[choice.home];return old?{...was,[choice.home]:{...old,catalog:{...old.catalog,rows:old.catalog.rows.map(item=>importRowKey(choice.home,item)===key?{...item,existing_id:id,legacy_readonly:false,takeover:false}:item)}}}:was;});
        onImported(choice,id);
      }catch(error){
        if(live.current){
          const issue=importFailure(error,row);
          setFailures(was=>({...was,[key]:issue}));
          onFailure(key,issue);
        }
      }
      finally{markImportApplying(choice.home,row.agent,row.native_id,false);}
    }
    applying.current=false;if(live.current)setBatch(false);
  };

  const ordered=useMemo(()=>arrange==='workspace'
    ? workspaces.flatMap(group=>group.rows.map(row=>({row,group:group.cwd||unknownDirectory})))
    : rows.map(row=>({row,group:''})),[arrange,workspaces,rows,unknownDirectory]);
  const face=device?.face??null;
  const loading=!!home&&!offline&&!error&&(!catalog||refreshing&&rows.length===0);
  const filtered=!!query||!!agent;
  const empty=offline?gui.import_status_offline:!home?gui.import_no_machines:query?gui.no_matches:gui.import_empty;
  const list=useMemo(()=>{
    // Atlas mounts the modern workspace tree when embedded. Avoid constructing
    // the legacy virtual SideList at all on that path, especially for large
    // discovery catalogs where the old row descriptors are otherwise wasted.
    if(embedded)return null;
    const agentsById=new Map(catalog?.agents.map(agent=>[agent.agent,agent]));
    const sideRows:SideRow[]=ordered.map(({row,group})=>{
      const sourceAgent=agentsById.get(row.agent);
      const updatedAt=row.updated_at ? Date.parse(row.updated_at) : NaN;
      const pending=checking.has(row.agent);
      const key=importRowKey(home!,row),action=pending?'unavailable':admitted.current.has(key)?'open':importAction(row,sourceAgent);
      const readable=!pending&&canPreviewImport(row,sourceAgent),failure=failures[key];
      const state=pending?gui.import_refreshing:failure?gui.import_details:action==='import'?gui.import_ready:
        row.execution==='live'||row.reason==='running_elsewhere'?gui.import_external_readonly:gui.import_details;
      return {id:key,group,pinned:false,face:{machine:face},mark:sessionKind('observe',row.agent),title:row.title,
        name:row.title,find:`${row.title} ${row.cwd}`,selected:previewKey===key,
        sub:!readable||row.preview_on_demand?undefined:
          <ImportExcerpt key={importPreviewRevision(home!,row,sourceAgent)} row={row} home={home!} read={message}/>,
        corners:{top:admitted.current.has(key)||row.existing_id&&!row.legacy_readonly?gui.import_existing:state,bottom:Number.isFinite(updatedAt)?<ImportAge at={updatedAt}/>:undefined},
        menu:[],onOpen:()=>void showPreview(row),rowData:{'data-import-row':key,'data-import-agent':row.agent,'data-import-intent':action},
        after:<button type="button" data-import-select={key} aria-label={`${picked.has(key)?gui.files_deselect:gui.files_select} ${row.title}`} aria-pressed={picked.has(key)} disabled={action!=='import'||batch}
          onClick={()=>{setImported(0);setPicked(was=>{const next=new Map(was);if(!next.delete(key))next.set(key,{home:home!,row});return next;});}}
          className="flex min-h-touch w-touch flex-none items-center justify-center rounded-md disabled:opacity-40 focus-visible:outline-2 focus-visible:outline-ring">
          <span className={`grid size-4 place-items-center rounded-full border ${picked.has(key)?'border-brand-strong bg-brand-strong text-on-brand':''}`}>{picked.has(key)&&<IconCheck className="size-3"/>}</span>
        </button>};
    });
    return <SideList rows={sideRows} loading={loading} query="" filtered={filtered} virtual
      label={group=>group} empty={empty} none={gui.no_matches} mark={{'data-import-list':''}}/>;
  },[embedded,ordered,catalog,checking,home,failures,face,previewKey,message,showPreview,picked,batch,loading,filtered,empty,language]);
  const reload=useCommittedCallback(()=>{if(home)void refresh(home,true);});
  const modernList=useMemo(()=>{
    const notice=error&&<div data-import-error role="alert" className="session-import-directory-error text-callout text-state-failed"><span className="min-w-0 flex-1">{error}</span><Button size="sm" variant="ghost" onClick={reload}>{gui.import_recheck}</Button></div>;
    if(loading)return <div data-import-list className="session-import-directory-empty" role="status">{notice}<span>{gui.import_refreshing}</span></div>;
    if(!workspaces.length)return <div data-import-list className="session-import-directory-empty">{notice}<span>{empty}</span></div>;
    const agentsById=new Map(catalog?.agents.map(item=>[item.agent,item]));
    // Finder-style trees expose one tab stop. Keep the selected row focused
    // while its workspace is visible, then fall back to the first workspace
    // when the selected group is collapsed.
    const visiblePreviewKey=previewKey&&workspaces.some(group=>expandedWorkspaces.has(group.cwd)&&group.rows.some(row=>importRowKey(home!,row)===previewKey))?previewKey:null;
    const focusKey=visiblePreviewKey??(workspaces[0]?`workspace:${workspaces[0].cwd}`:null);
    return <div data-import-list className="session-import-directory" role="tree" aria-label={gui.import_title}>
      {notice}
      {workspaces.map(group=>{
        const open=expandedWorkspaces.has(group.cwd);
        const workspaceName=group.cwd.split('/').filter(Boolean).at(-1)||group.cwd;
        const recent=group.rows.filter(row=>!archivedImportRow(row));
        const archived=group.rows.filter(archivedImportRow);
        const archiveOpen=expandedArchives.has(group.cwd);
        const agentIds=[...new Set(group.rows.map(row=>row.agent))];
        const renderRow=(row:ImportRow)=>{
            const sourceAgent=agentsById.get(row.agent);
            const key=importRowKey(home!,row),pending=checking.has(row.agent);
            const action=pending?'unavailable':admitted.current.has(key)?'open':importAction(row,sourceAgent);
            const existing=admitted.current.has(key)||!!(row.existing_id&&!row.legacy_readonly);
            const state=pending?gui.import_refreshing:existing?gui.import_existing:action==='import'?gui.import_ready:row.execution==='live'||row.reason==='running_elsewhere'?gui.import_external_readonly:gui.import_details;
            const mark=sessionKind('observe',row.agent);
            const openRow=()=>{
              // Atlas uses the current preview as the single import selection.
              // This keeps the Finder row clean while making the top-right
              // action immediately reflect the item being inspected.
              setPicked(action==='import'&&!existing?new Map([[key,{home:home!,row}]]):new Map());
              setImported(0);
              void showPreview(row);
            };
            return <div key={key} className={`session-import-entry${previewKey===key?' is-selected':''}`} data-import-row={key}>
              <button type="button" role="treeitem" aria-level={3} aria-selected={previewKey===key} tabIndex={focusKey===key?0:-1} onKeyDown={event=>importTreeRowKeyDown(event,openRow)} className="session-import-entry-main" onClick={openRow}>
                <span data-import-session-icon className="session-import-session-icon" aria-hidden="true">{mark.glyph('size-6')}</span>
                <span className="min-w-0 flex-1"><strong className="block truncate">{row.title}</strong><small className="block truncate text-muted-foreground">{row.cwd}</small></span>
                <span className="session-import-entry-state"><span>{state}</span><small>{importRowStats(row)}</small></span>
              </button>
            </div>;
        };
        const agentIcons=agentIds.map(agentId=>{
          const mark=sessionKind('observe',agentId);
          return <span key={agentId} data-import-agent-icon className="session-import-agent-icon" aria-hidden="true">{mark.glyph('size-4')}</span>;
        });
        return <section key={group.cwd} className="session-import-workspace" data-import-workspace={group.cwd}>
          <button type="button" role="treeitem" aria-level={1} aria-expanded={open} tabIndex={focusKey===`workspace:${group.cwd}`?0:-1} onKeyDown={event=>importTreeRowKeyDown(event,()=>setExpandedWorkspaces(previous=>{const next=new Set(previous);if(next.has(group.cwd))next.delete(group.cwd);else next.add(group.cwd);return next;}))} className="session-import-workspace-head"
            onClick={()=>setExpandedWorkspaces(previous=>{const next=new Set(previous);if(next.has(group.cwd))next.delete(group.cwd);else next.add(group.cwd);return next;})}>
            {open?<ChevronDown size={15}/>:<ChevronRight size={15}/>}<FolderOpen size={17}/>
            <span className="session-import-workspace-copy min-w-0 flex-1" title={group.cwd}><strong>{workspaceName}</strong><small>{group.cwd}</small></span>
            <span className="session-import-workspace-summary"><small>{group.rows.length} 个会话</small><span className="session-import-agent-icons" aria-label={`${agentIds.length} 个智能体`}>{agentIcons}</span></span>
          </button>
          {open&&<div className="session-import-workspace-rows" role="group">
            {recent.map(renderRow)}
            {archived.length>0&&<>
              <button type="button" role="treeitem" aria-level={2} aria-expanded={archiveOpen} tabIndex={focusKey===`archive:${group.cwd}`?0:-1} onKeyDown={event=>importTreeRowKeyDown(event,()=>setExpandedArchives(previous=>{const next=new Set(previous);if(next.has(group.cwd))next.delete(group.cwd);else next.add(group.cwd);return next;}))} className="session-import-archive-head"
                onClick={()=>setExpandedArchives(previous=>{const next=new Set(previous);if(next.has(group.cwd))next.delete(group.cwd);else next.add(group.cwd);return next;})}>
                {archiveOpen?<ChevronDown size={14}/>:<ChevronRight size={14}/>}<span>已归档</span><small>{archived.length} 个会话</small>
              </button>
              {archiveOpen&&<div className="session-import-archive-rows" role="group" aria-label="已归档">{archived.map(renderRow)}</div>}
            </>}
          </div>}
        </section>;
      })}
    </div>;
  },[workspaces,loading,empty,error,catalog,expandedWorkspaces,expandedArchives,checking,home,admitted,previewKey,showPreview,reload]);
  const cancel=useCommittedCallback(onCancel),submit=useCommittedCallback(()=>{void apply();});
  const pickMachine=useCallback((id:string)=>{setAgent('');setMachine(id);onMachineChange?.(id);},[onMachineChange]);
  const toggleSearch=useCallback(()=>{setQuery('');setSearching(value=>!value);},[]);
  const searchKey=useCommittedCallback((event:KeyboardEvent<HTMLInputElement>)=>{if(!imeKey(event)&&event.key==='Escape'){event.preventDefault();if(query)setQuery('');else setSearching(false);}});
  const importControls=<div data-import-controls className={fullPage
    ? "mx-auto flex min-w-0 w-full max-w-measure flex-col gap-in px-page pb-in"
    : "flex min-w-0 w-full flex-col gap-in py-in"}>
    <div className="flex min-w-0 items-center gap-in">
      <div className="min-w-0 flex-1">{searching?<ImportQueryField ref={searchField} data-import-field aria-label={gui.import_search} placeholder={gui.import_search} value={query} onValueChange={setQuery} onKeyDown={searchKey}/>:<ImportAgentControl language={language} agents={agents} agent={agent} identified={identified} refreshing={refreshing} disabled={!home||offline||batch} onPick={setAgent}/>}</div>
      <ImportSearchControl language={language} searching={searching} onToggle={toggleSearch}/>
    </div>
    <div className="flex min-w-0 items-center justify-between gap-in">
      <ImportArrangementControl language={language} arrange={arrange} onChange={setArrange}/>
      <ImportActionControls language={language} refreshing={refreshing} batch={batch} refreshDisabled={!home||offline||batch} canImport={canImport} imported={imported} showCompleted={imported>0&&picked.size===0} eligible={eligible.length} onRefresh={reload} onApply={submit}/>
    </div>
    {picked.size>eligible.length&&!batch&&!refreshing&&<div className="flex items-center gap-in text-caption text-muted-foreground"><span className="min-w-0 flex-1">{gui.import_selection_unavailable}</span><Button size="sm" variant="ghost" onClick={()=>setPicked(new Map())}>{gui.import_clear_selection}</Button></div>}
    {error&&<p role="alert" className="text-callout text-destructive">{error}</p>}
  </div>;
  const headContent=<div data-import-header className={fullPage
    ? "mx-auto flex min-w-0 w-full max-w-measure flex-col gap-in px-page pt-pane pb-in"
    : "flex min-w-0 w-full flex-col gap-in py-in"}>
    <div className="flex min-w-0 items-center gap-in">
      <ImportBackControl language={language} disabled={batch} onCancel={cancel}/>
      <div className="min-w-0 flex-1"><HeaderTitle title={gui.import_title}>{gui.import_title}</HeaderTitle></div>
      <div className="min-w-0 max-w-1/2"><ImportMachineControl language={language} machines={machines} home={home??''} disabled={batch} onPick={pickMachine}/></div>
    </div>
    {importControls}
  </div>;
  const headerAction=embedded&&headerActionTarget?createPortal(
    <Button data-import-confirm variant="primary" size="auto" disabled={!canImport} loading={batch} onClick={submit}>
      {imported>0&&picked.size===0?<span role="status">{gui.import_completed_count(imported)}</span>:gui.import_selected_count(eligible.length)}
    </Button>,headerActionTarget):null;
  if(fullPage) return <div data-import-page className="flex h-full min-h-0 min-w-0 flex-1 flex-col">
    {/* The unified creation tab owns machine and mode in its shared header.
        Its import body is the Atlas tree, without the legacy filter/actions
        row that belonged to the former sidebar importer. */}
    {!embedded&&headContent}
    {headerAction}
    <ScrollArea data-import-scroll className="min-h-0 min-w-0 flex-1 px-page" viewportClassName="h-full min-h-0" bar="var(--band-h)">
      <div className={`${embedded?'w-full':'mx-auto w-full max-w-measure'} pb-nav-room`}><ImportClock.Provider value={Date.now()}>{embedded?modernList:list}</ImportClock.Provider></div>
    </ScrollArea>
  </div>;
  const head=<SideSeat>{headContent}</SideSeat>;
  return <ListPane mark="data-import-sidebar" name={gui.import_title} pane={pane} narrow={narrow} seat="side" head={head}
    onRefresh={home&&!offline?()=>refresh(home,true):undefined} seam={{'data-list-seam':''}}>
    <ImportClock.Provider value={Date.now()}>{list}</ImportClock.Provider>
  </ListPane>;
}

function ImportExcerpt({home,row,read}:{home:string;row:ImportRow;read:(home:string,row:ImportRow,signal:AbortSignal)=>Promise<string>}){
  const load=useCallback((signal:AbortSignal)=>read(home,row,signal),[home,row,read]);
  return <MessageExcerpt load={load}/>;
}

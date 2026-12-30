import {agentBrand,agentPresentation} from "@/lib/acp-session";
import {isLabReadOnly} from '@/lib/backend-context';
import {useAgentDiscovery} from '@/hooks/use-agent-discovery';
import {importFailure,importHint} from '@/lib/session-import-feedback';
import {isImportApplying,markImportApplying} from '@/lib/session-import-progress';
import {useFocusedPage} from "@/lib/focused-page";
import {createContext,lazy,Suspense,useCallback,useContext,useEffect,useMemo,useRef,useState,type KeyboardEvent} from 'react';
import {createPortal} from 'react-dom';
import {useCommittedCallback} from '@/hooks/use-committed-callback';
import {ImportConfirm,ImportDirectory,ImportStatus,ImportBackControl,ImportMachineControl,ImportAgentControl,ImportSearchControl,ImportQueryField,ImportArrangementControl,ImportActionControls,QuickImportContext,QuickImportMenu,rememberImportMode} from '@/views/SessionImportControls';
import {agentFleet,sessionImport,type DeviceRow,type ImportCatalog,type ImportRow} from '@/api';
import {importMachineAway} from '@/components/ImportPicker';
import {ListPane} from '@/components/ListPane';
import {SideSeat} from '@/components/SideHead';
import {SideList,type SideRow} from '@/components/SideList';
import {ScrollArea} from '@/components/ScrollArea';
import {sessionKind} from '@/components/SessionFace';
import {HeaderTitle} from '@/components/HeaderIdentity';
import {Button} from '@/components/ui/button';
import {IconChevronDown,IconChevronRight,IconFiles,IconCheck,IconArchiveBox,IconSessionTree,IconHistory,IconSessionMap} from '@/components/icons';
import {SegmentedControl} from '@/components/ui/segmented-control';
import {importRowStats} from '@/lib/session-import-stats';
import {ListReadingContext} from '@/hooks/use-list-reading';
import type {PaneWidth} from '@/hooks/use-list-width';
import {archivedImportRow,canRelocateImport,importFreshMs,importRunning,managedImportId,workspaceLabel,importAction,importModes,type ImportMode,type ImportView,canPreviewImport,importAgentChoices,importRows,importRowKey,importWorkspaces,importRefreshChoices,importPreviewRevision,importPreviewRefreshRequired} from '@/lib/session-import';
import {disconnectImportAgent,readImportCatalog,refreshImportCatalog,receiveImportCatalog,type ImportSource} from '@/lib/session-import-source';
import {createImportExcerpts} from '@/lib/session-import-excerpts';
import {openImportPreview,readImportMessage,type ImportPreview} from '@/lib/session-import-preview';
import {claimImportIntent,settleImportIntent} from '@/lib/session-import-intent';
import {gui,speaking} from '@/gen/catalog';
import {agoOf} from '@/words';
import {imeKey} from '@/lib/ime';
import '@/styles/session-directory.css';

const SessionMap=lazy(()=>import('@/views/SessionMap'));
const why=(error:unknown)=>importFailure(error,undefined,gui.import_refresh_required);
type Choice={home:string;row:ImportRow};
const importTreeItems=(target:HTMLElement)=>{
  const tree=target.closest('[data-import-list]');
  return tree?[...tree.querySelectorAll<HTMLElement>('[role="treeitem"],[role="option"]')]:[];
};
// Scroll only the directory, and keep a focused child below its own root.
// Measure on keyboard navigation, never on the scroll path.
function focusTreeRow(items:HTMLElement[],target:HTMLElement){
  items.forEach(item=>{item.tabIndex=item===target?0:-1;});
  target.focus({preventScroll:true});
  const view=target.closest<HTMLElement>('[data-import-scroll]');
  if(!view)return;
  const head=target.closest('[data-import-workspace]')?.querySelector('.session-import-workspace-head');
  const bounds=view.getBoundingClientRect(),row=target.getBoundingClientRect();
  const top=bounds.top+(head&&head!==target?head.getBoundingClientRect().height:0);
  if(row.top<top)view.scrollTop+=row.top-top;
  else if(row.bottom>bounds.bottom)view.scrollTop+=row.bottom-bounds.bottom;
}

const focusImportTreeItem=(event:KeyboardEvent<HTMLElement>,direction:'next'|'previous'|'first'|'last')=>{
  const items=importTreeItems(event.currentTarget),index=items.indexOf(event.currentTarget);
  if(index<0)return;
  const next=direction==='first'?items[0]:direction==='last'?items.at(-1):items[index+(direction==='next'?1:-1)];
  if(!next)return;
  event.preventDefault();focusTreeRow(items,next);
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
    if(parent&&parent!==current){event.preventDefault();focusTreeRow(importTreeItems(current),parent);return;}
  }
  if(event.key==='ArrowDown')focusImportTreeItem(event,'next');
  else if(event.key==='ArrowUp')focusImportTreeItem(event,'previous');
  else if(event.key==='Home')focusImportTreeItem(event,'first');
  else if(event.key==='End')focusImportTreeItem(event,'last');
};

const importRowStatsTitle=(row:ImportRow)=>{
  const hasCount=row.message_count!=null&&row.message_count.toString()!=='0';
  if(!hasCount&&row.size_bytes==null)
    return '来源未提供或当前不可安全读取本地历史统计';
  if(!hasCount)
    return '文件大小可读取。消息数未提供或未能安全统计，压缩历史不会在目录加载时解压';
  if(row.size_bytes==null)
    return '消息数可读取，但来源没有提供可读取的历史文件大小';
  return '统计用户和智能体可见消息，不含工具调用、思考和内部事件';
};

// Shell refreshes advance the clock. Only mounted timestamps need that tick,
// even when the catalog contains thousands of sessions.
const ImportClock = createContext(0);
function ImportAge({at}: {at: number}) {
  const now = useContext(ImportClock);
  return <span title={gui.import_updated_at}>{agoOf(now - at)}</span>;
}

function ImportExcerpt({revision,excerpts,load,scroll}:{
  revision:string;excerpts:ReturnType<typeof createImportExcerpts>;
  load:(signal:AbortSignal)=>Promise<string>;scroll:{current:HTMLElement|null};
}){
  const viewport=useContext(ListReadingContext),element=useRef<HTMLSpanElement>(null);
  const [text,setText]=useState('');
  const read=useCommittedCallback(load);
  useEffect(()=>{
    // An empty subtitle has no layout box. Observe the row until text arrives.
    const row=element.current?.closest<HTMLElement>('[data-import-row]');
    if(row)return excerpts.watch(row,scroll.current??viewport,{revision,load:read,show:setText});
  },[excerpts,scroll,viewport,revision,read]);
  return <span ref={element} data-import-message title={text||undefined} dir="auto">{text}</span>;
}

export function SessionImportSidebar({initialView='list',devices,pane,narrow,watchCatalog,preview,onCancel,onPreview,onClosePreview,onSyncPreview,onImported,onFailure,onOpen,fullPage=false,embedded=false,machine:controlledMachine,onMachineChange,previewActionTarget,onBusyChange}:{
  devices:DeviceRow[];pane:PaneWidth|null;narrow:boolean;watchCatalog:boolean;preview:ImportPreview|null;fullPage?:boolean;embedded?:boolean;
  machine?:string;onMachineChange?:(id:string)=>void;
  initialView?:ImportView;
  previewActionTarget?:HTMLElement|null;
  onBusyChange?:(busy:boolean)=>void;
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
  const [view,setView]=useState<ImportView>(initialView);
  const [includeArchived,setIncludeArchived]=useState(false);
  const [mapWorkspace,setMapWorkspace]=useState<string|null>(null);
  useEffect(()=>{setMapWorkspace(null);},[home,query]);
  const [expandedWorkspaces,setExpandedWorkspaces]=useState<Set<string>>(new Set());
  const [expandedArchives,setExpandedArchives]=useState<Set<string>>(new Set());
  const [refreshing,setRefreshing]=useState(false),[submitting,setSubmitting]=useState<Choice[]|null>(null);
  const batch=submitting!==null;
  useEffect(()=>{
    if(!batch||!onBusyChange)return;
    onBusyChange(true);
    return ()=>onBusyChange(false);
  },[batch,onBusyChange]);
  // Preserve the list while checking an older snapshot. A slow provider
  // must not block rows already confirmed by another provider.
  const [checking,setChecking]=useState<ReadonlySet<string>>(new Set());
  const lastCheck=useRef(new Map<string,number>());
  // While previewing, only the selected provider needs a fresh verdict.
  useAgentDiscovery(watchCatalog&&!offline&&!batch&&!refreshing&&!preview?home:null,agent);
  const [picked,setPicked]=useState(new Map<string,Choice>());
  const [error,setError]=useState<string|null>(null);
  const [imported,setImported]=useState(0),[failures,setFailures]=useState<Record<string,string>>({});
  const epoch=useRef(0),live=useRef(true),applying=useRef(false);
  const previewKey=preview?importRowKey(preview.home,preview.row):null;
  const deliveries=useRef(new Map<string,string>());
  const admitted=useRef(new Map<string,string>());
  const previews=useRef(new Map<string,Promise<ImportPreview>>());
  const excerpts=useMemo(createImportExcerpts,[]);
  const scroll=useRef<HTMLDivElement>(null);
  const source=!offline&&home===queriedHome&&home?sources[home]:undefined,catalog=source?.catalog;
  const agents=useMemo(()=>catalog?importAgentChoices(catalog,source?.fleet??null):[],[catalog,source?.fleet]);
  // A refreshed source may not yet include the completed import.
  // Sort with the same receipt that owns the row's displayed imported state.
  // The flat list uses chronological order. importWorkspaces applies its
  // own outstanding-first order to each group without changing this array.
  const rows=useMemo(()=>importRows(catalog?.rows.filter(row=>catalog.agents.some(item=>
    item.agent===row.agent&&(item.status==='sessions'||item.status==='failed'&&canPreviewImport(row,item))
  )).map(row=>{
    const id=admitted.current.get(importRowKey(home!,row));
    return id?{...row,existing_id:id,legacy_readonly:false,takeover:false}:row;
  })??[],agent,'',query,embedded?'time':'outstanding'),[catalog,home,agent,query,embedded]);
  const language=speaking(),unknownDirectory=gui.import_directory_unknown;
  const workspaces=useMemo(()=>importWorkspaces(rows),[rows]);
  useEffect(()=>{
    setExpandedWorkspaces(previous=>{
      const available=new Set(workspaces.map(group=>group.cwd));
      const next=new Set([...previous].filter(key=>available.has(key)));
      // A first visit is intentionally quiet. If a preview already exists
      // when the catalog refreshes or the mode returns to Import, reveal only
      // that preview's workspace so its selection remains findable.
      if(previewKey){
        const selected=workspaces.find(group=>group.rows.some(row=>importRowKey(home!,row)===previewKey));
        if(selected)next.add(selected.cwd);
      }
      return next;
    });
  },[workspaces,previewKey,home]);
  // The menu count describes the same sources offered by the filter.
  const identified=catalog?agents.length:null;
  useEffect(()=>{live.current=true;return()=>{live.current=false;epoch.current++;};},[]);

  const checkSource=async(selected:string,agent:string,generation:number)=>{
    lastCheck.current.set(agent,performance.now());
    try{
      const fresh=await refreshImportCatalog(selected,agent);
      if(generation===epoch.current)setSources(was=>receiveImportCatalog(was,selected,fresh));
    }catch{
      if(generation!==epoch.current)return;
      // A failed refresh can still change which sessions are readable or importable.
      const failed=await readImportCatalog(selected).catch(()=>null);
      if(generation===epoch.current)setSources(was=>failed
        ?receiveImportCatalog(was,selected,failed)
        :disconnectImportAgent(was,selected,agent));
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
    }catch(error){
      if(generation!==epoch.current)return;
      // Keep the last catalog visible when a refresh drops halfway through.
      // Clearing it turns a transient transport failure into the misleading
      // “没有可导入的会话” state and discards the user's current tree.
      const hadCatalog=!!sourcesRef.current[selected]?.catalog;
      setQueriedHome(hadCatalog?selected:null);
      if(!hadCatalog)setSources(was=>{const next={...was};delete next[selected];return next;});
      setError(why(error));
    }
    finally{if(generation===epoch.current){setChecking(new Set());setRefreshing(false);}}
  };
  useEffect(()=>{
    epoch.current++;lastCheck.current.clear();setQueriedHome(null);setChecking(new Set());setRefreshing(false);setError(null);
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
          if(refreshed.has(row.agent)||managedImportId(row))delete next[importRowKey(home,row)];
        }
        return next;
      });
      setPicked(was=>{
        if(!was.size)return was;
        const next=new Map(was);
        for(const row of catalog.rows){
          if(managedImportId(row))next.delete(importRowKey(home,row));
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
  const message=useCallback((home:string,row:ImportRow)=>{
    const agent=catalog?.agents.find(item=>item.agent===row.agent);
    if((refreshing&&checking.has(row.agent))||row.preview_on_demand||!canPreviewImport(row,agent))return;
    const revision=importPreviewRevision(home,row,agent);
    return <ImportExcerpt key={importRowKey(home,row)} revision={revision} excerpts={excerpts} scroll={scroll}
      load={async signal=>readImportMessage(await getPreview(home,row,revision),signal)}/>;
  },[catalog,refreshing,checking,excerpts,getPreview]);
  const showPreview=useCommittedCallback((row:ImportRow)=>{
    if(!home||offline)return;
    const sameRow=preview&&preview.home===home&&importRowKey(home,preview.row)===importRowKey(home,row);
    if(!embedded&&sameRow&&onClosePreview){onClosePreview();return;}
    // A row click is always a lightweight selection. Even an already
    // imported Khor row first renders its latest-message peek. Opening the
    // full conversation remains an explicit action from that peek.
    const id=managedImportId(row);
    if(id){
      if(!fullPage||!embedded){onOpen?.(id);return;}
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
    if(!batch&&!checking.has(row.agent)&&(refreshRequired||importRunning(row)||row.reason==='owner_unknown')){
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
  // The preview action follows the visible selection. A context action
  // carries its own row and must never borrow that selection.
  const openAtlasRow=useCommittedCallback((row:ImportRow)=>{
    setImported(0);
    showPreview(row);
  });
  const activeRow=embedded&&home&&previewKey?rows.find(row=>importRowKey(home,row)===previewKey):undefined;
  const mapGroup=workspaces.find(group=>group.cwd===mapWorkspace);
  const visibleSelection=activeRow&&(view!=='map'||((includeArchived||!archivedImportRow(activeRow))&&
    (!mapGroup||mapGroup.rows.includes(activeRow))));
  const selected=embedded
    ? visibleSelection&&home?[{home,row:activeRow}]:[]
    : [...picked.values()];
  const isEligible=(choice:Choice)=>{
    if(choice.home===home&&checking.has(choice.row.agent))return false;
    const machine=devices.find(device=>device.id===choice.home),catalog=sources[choice.home]?.catalog;
    const row=catalog?.rows.find(row=>importRowKey(choice.home,row)===importRowKey(choice.home,choice.row));
    return machine&&!importMachineAway(machine)&&row&&!admitted.current.has(importRowKey(choice.home,row))&&importAction(row,catalog?.agents.find(agent=>agent.agent===row.agent))==='import';
  };
  const eligible=selected.filter(isEligible);
  const readOnly=isLabReadOnly();
  const activeSource=catalog?.agents.find(agent=>agent.agent===activeRow?.agent);
  const modes=activeRow?importModes(activeRow,activeSource):[];
  const previewChecking=!!activeRow&&checking.has(activeRow.agent);
  const previewAgent=activeRow?.agent;
  const managed=activeRow&&managedImportId(activeRow);
  const recheckPreview=useCommittedCallback(()=>{
    if(!previewAgent||!home||offline||previewChecking||batch||refreshing||document.hidden)return;
    setChecking(was=>new Set(was).add(previewAgent));
    void checkSource(home,previewAgent,epoch.current);
  });
  useEffect(()=>{
    if(!home||!watchCatalog||offline||batch||refreshing||previewChecking||!previewAgent||managed||!source||!activeSource)return;
    // Age by the host's clock plus elapsed local time. A failed check must
    // never become an immediate retry loop, even with a frozen snapshot.
    const now=performance.now();
    const age=activeSource.at_ms===null?importFreshMs:source.catalog.at_ms-activeSource.at_ms+now-source.receivedAt;
    const last=lastCheck.current.get(previewAgent);
    const delay=age>=importFreshMs||age<0
      ?last===undefined?0:Math.max(0,last+importFreshMs-now)
      :importFreshMs-age;
    const timer=window.setTimeout(recheckPreview,delay);
    return ()=>window.clearTimeout(timer);
  },[home,previewAgent,managed,activeSource,source,watchCatalog,offline,batch,refreshing,previewChecking,recheckPreview]);
  // Some providers grant a native resume without a read-only history API.
  // Only a positive import verdict may proceed in that case. A failed read
  // from a provider that does support preview still requires a fresh check.
  const currentPreview=!!home&&!!activeRow&&!!preview&&!preview.pending&&
    preview.revision===importPreviewRevision(home,activeRow,activeSource)&&
    (canPreviewImport(activeRow,activeSource)?!!preview.locator&&!preview.issue:
      !!activeSource&&modes.length>0&&!failures[preview.id]);
  const canImport=!readOnly&&eligible.length>0&&(!embedded||currentPreview);
  const relocate=!!activeRow&&canRelocateImport(activeRow);
  const canMove=relocate&&selected.length===1&&!!home&&!!activeSource&&activeSource.status==='sessions'&&
    !readOnly&&!offline&&!previewChecking&&!batch&&!preview?.pending;
  const apply=async(mode?:ImportMode,direct?:Choice,cwd?:string)=>{
    if(!live.current||readOnly||applying.current)return;
    if(cwd!==undefined){
      if(!canMove||!activeRow||!cwd||cwd===activeRow.cwd)throw new Error(gui.import_directory_unavailable);
    }else if(direct){
      if(!embedded||!mode||home!==direct.home||offline||!rows.includes(direct.row)||!isEligible(direct)||
         !importModes(direct.row,catalog?.agents.find(agent=>agent.agent===direct.row.agent)).includes(mode)){
        setError(gui.import_source_changed);
        return;
      }
      rememberImportMode(direct.row.agent,mode);
    }else if(!canImport)return;
    const targets=cwd!==undefined?selected:direct?[direct]:eligible;
    let moveError:string|undefined;
    applying.current=true;setSubmitting(targets);setError(null);setImported(0);
    setFailures(was=>Object.fromEntries(Object.entries(was).filter(([key])=>!targets.some(choice=>importRowKey(choice.home,choice.row)===key))));
    for(const choice of targets){
      if(!live.current)break;
      const key=importRowKey(choice.home,choice.row),row=sources[choice.home]?.catalog.rows.find(row=>importRowKey(choice.home,row)===key);
      if(!row||isImportApplying(choice.home,row.agent,row.native_id)){
        if(cwd!==undefined)moveError=gui.import_source_changed;
        else if(embedded)setError(row?gui.import_switch_busy:gui.import_source_changed);
        continue;
      }
      markImportApplying(choice.home,row.agent,row.native_id,true);
      try{
        const source=sources[choice.home]?.catalog.agents.find(agent=>agent.agent===row.agent);
        const action=importAction(row,source);let id:string;
        const move=cwd!==undefined?{original:row.cwd,cwd}:undefined;
        if(move?canRelocateImport(row):action==='import'){
          if(!move&&embedded&&(!mode||!importModes(row,source).includes(mode)))throw new Error(gui.import_source_changed);
          const terminalKey=mode==='TUI'&&source?.source!=='native-cli'?row.terminal_key:undefined;
          const route=move??terminalKey;
          const delivery=JSON.stringify([key,route]);
          const token=deliveries.current.get(delivery)??await claimImportIntent(choice.home,row.agent,row.native_id,'import',route);
          deliveries.current.set(delivery,token);
          const identity={agent:row.agent,native_id:row.native_id,token};
          const reply=await sessionImport(choice.home,move
            ?{kind:'apply_in_directory',...identity,...move}:terminalKey
            ?{kind:'apply_terminal',...identity,terminal_key:terminalKey}
            :{kind:'apply',...identity,intent:'import'});
          if(reply.kind!=='imported'||reply.home!==choice.home||reply.intent!=='import')throw new Error(gui.import_source_changed);id=reply.id;
          await settleImportIntent(choice.home,row.agent,row.native_id,'import',token,route).then(()=>deliveries.current.delete(delivery),()=>undefined);
        }else throw new Error(gui.import_source_changed);
        if(!live.current)break;
        admitted.current.set(key,id);
        setPicked(was=>{const next=new Map(was);next.delete(key);return next;});setImported(count=>count+1);
        setSources(was=>{const old=was[choice.home];return old?{...was,[choice.home]:{...old,catalog:{...old.catalog,rows:old.catalog.rows.map(item=>importRowKey(choice.home,item)===key?{...item,existing_id:id,legacy_readonly:false,takeover:false}:item)}}}:was;});
        onImported(choice,id);
      }catch(error){
        if(live.current){
          const issue=importFailure(error,row);
          if(cwd!==undefined){moveError=issue;continue;}
          setFailures(was=>({...was,[key]:issue}));
          if(direct)setError(issue);
          onFailure(key,issue);
        }
      }
      finally{markImportApplying(choice.home,row.agent,row.native_id,false);}
    }
    applying.current=false;if(live.current)setSubmitting(null);
    if(moveError)throw new Error(moveError);
  };
  const quickApply=useCommittedCallback((home:string,row:ImportRow,mode:ImportMode)=>void apply(mode,{home,row}));
  const quickImport=useMemo(()=>embedded&&catalog?{catalog,checking,readOnly,busy:batch,run:quickApply}:null,
    [embedded,catalog,checking,readOnly,batch,quickApply]);

  const ordered=useMemo(()=>embedded?[]:arrange==='workspace'
    ? workspaces.flatMap(group=>group.rows.map(row=>({row,group:group.cwd||unknownDirectory})))
    : rows.map(row=>({row,group:''})),[embedded,arrange,workspaces,rows,unknownDirectory]);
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
      const stats=importRowStats(row);
      return {id:key,group,pinned:false,face:{machine:face},mark:sessionKind('observe',row.agent,'color'),title:row.title,
        name:row.title,find:`${row.title} ${row.cwd}`,selected:previewKey===key,
        sub:message(home!,row),
        corners:{top:managedImportId(row)?gui.import_existing:Number.isFinite(updatedAt)?<ImportAge at={updatedAt}/>:undefined,bottom:stats||undefined},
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
  const notice=error&&<div data-import-error role="alert" className="session-import-directory-error text-callout text-state-failed"><span className="min-w-0 flex-1">{error}</span><Button size="sm" variant="ghost" onClick={reload}>{gui.import_recheck}</Button></div>;
  const modernList=useMemo(()=>{
    if(!embedded||view==='map')return null;
    if(loading)return <div data-import-list className="session-import-directory-empty" role="status">{gui.import_refreshing}</div>;
    if(!workspaces.length)return <div data-import-list className="session-import-directory-empty">{empty}</div>;
    const timeline=view==='time';
    const previewVisible=activeRow&&(timeline||workspaces.some(group=>expandedWorkspaces.has(group.cwd)&&
      group.rows.includes(activeRow)&&(!archivedImportRow(activeRow)||expandedArchives.has(group.cwd))));
    const focusKey=previewVisible?previewKey:timeline?importRowKey(home!,rows[0]):`workspace:${workspaces[0].cwd}`;
    const renderRow=(row:ImportRow)=>{
      const key=importRowKey(home!,row);
      const updatedAt=Date.parse(row.updated_at??'');
      const mark=sessionKind('observe',row.agent,'color');
      const stats=importRowStats(row);
      const archived=archivedImportRow(row);
      const imported=!!managedImportId(row);
      const runningHint=importRunning(row)?gui.import_external_readonly:undefined;
      const openRow=()=>openAtlasRow(row);
      return <div key={key} className={`session-import-entry${previewKey===key?' is-selected':''}`} data-import-row={key}>
        <QuickImportMenu row={row}>
        <button type="button" role={timeline?'option':'treeitem'} aria-level={timeline?undefined:archived?3:2}
          title={runningHint} aria-description={runningHint}
          aria-selected={previewKey===key} tabIndex={focusKey===key?0:-1} onKeyDown={event=>importTreeRowKeyDown(event,openRow)}
          className="session-import-entry-main" onClick={openRow}>
          <span data-import-session-icon title={agentPresentation(row.agent).name} className="session-import-session-icon" aria-hidden="true">{mark.glyph('size-full object-contain')}</span>
          <span className="session-import-entry-name min-w-0 flex-1">
            <span className="flex items-center gap-xxs">
              <strong className="truncate">{row.title}</strong>
              {timeline&&archived&&<span data-import-archived role="img" aria-label={gui.import_archived} title={gui.import_archived} className="shrink-0 text-muted-foreground"><IconArchiveBox className="size-4"/></span>}
            </span>
            <small className="block truncate text-muted-foreground" title={timeline?row.cwd:undefined}>
              {timeline?row.cwd:message(home!,row)}
            </small>
          </span>
          <span className="session-import-entry-state">
            {imported?<ImportStatus row={row} at="list"/>:
              Number.isFinite(updatedAt)&&<span data-import-updated><ImportAge at={updatedAt}/></span>}
            {stats&&<small data-import-stats title={importRowStatsTitle(row)}>{stats}</small>}
          </span>
        </button>
        </QuickImportMenu>
      </div>;
    };
    if(timeline)return <div data-import-list className="session-import-directory session-creation-content-measure"
      role="listbox" aria-label={gui.import_recent}>{rows.map(renderRow)}</div>;
    return <div data-import-list className="session-import-directory session-creation-content-measure" role="tree" aria-label={gui.import_title}>
      {workspaces.map(group=>{
        const open=expandedWorkspaces.has(group.cwd);
        const toggleWorkspace=(head:HTMLElement)=>{
          // Before removing the children, bring the natural position up to
          // the pinned position so the collapsed root stays under the pointer.
          if(open){
            const view=head.closest<HTMLElement>('[data-import-scroll]');
            const section=head.closest('[data-import-workspace]');
            if(view&&section){
              // The roving tab stop may be on a child about to unmount.
              // A selected preview already restores its own tab stop on render.
              if(!previewVisible&&section.querySelector('.session-import-workspace-rows [tabindex="0"]'))head.tabIndex=0;
              const offset=head.getBoundingClientRect().top-section.getBoundingClientRect().top;
              if(offset>0)view.scrollTop-=offset;
            }
          }
          setExpandedWorkspaces(previous=>{
            const next=new Set(previous);
            if(next.has(group.cwd))next.delete(group.cwd);else next.add(group.cwd);
            return next;
          });
        };
        const workspaceName=workspaceLabel(group.cwd)||unknownDirectory;
        const recent=group.rows.filter(row=>!archivedImportRow(row));
        const archived=group.rows.filter(archivedImportRow);
        const archiveOpen=expandedArchives.has(group.cwd);
        const agentIds=[...new Set(group.rows.map(row=>agentBrand(row.agent)?.id??row.agent))];
        const names=agentIds.map(id=>agentPresentation(id).name).join(', ');
        const visibleAgents=agentIds.length>5?agentIds.slice(0,4):agentIds;
        const agentIcons=visibleAgents.map(agentId=>{
          const mark=sessionKind('observe',agentId,'color');
          return <span key={agentId} data-import-agent-icon className="session-import-agent-icon" aria-hidden="true">{mark.glyph('size-4')}</span>;
        });
        return <section key={group.cwd} className="session-import-workspace" data-import-workspace={group.cwd}>
          <button type="button" role="treeitem" aria-level={1} aria-expanded={open} tabIndex={focusKey===`workspace:${group.cwd}`?0:-1} className="session-import-workspace-head"
            onKeyDown={event=>importTreeRowKeyDown(event,()=>toggleWorkspace(event.currentTarget))}
            onClick={event=>toggleWorkspace(event.currentTarget)}>
            {open?<IconChevronDown/>:<IconChevronRight/>}<IconFiles className="size-4"/>
            <span className="session-import-workspace-copy min-w-0 flex-1" title={group.cwd}><strong>{workspaceName}</strong><small>{group.cwd}</small></span>
            <span className="session-import-workspace-summary"><small>{gui.import_session_count(group.rows.length)}</small><span className="session-import-agent-icons" role="img" title={names} aria-label={names}>{agentIcons}{agentIds.length>visibleAgents.length&&<small>+{agentIds.length-visibleAgents.length}</small>}</span></span>
          </button>
          {open&&<div className="session-import-workspace-rows" role="group">
            {recent.map(renderRow)}
            {archived.length>0&&<>
              <button type="button" role="treeitem" aria-level={2} aria-expanded={archiveOpen} tabIndex={focusKey===`archive:${group.cwd}`?0:-1} onKeyDown={event=>importTreeRowKeyDown(event,()=>setExpandedArchives(previous=>{const next=new Set(previous);if(next.has(group.cwd))next.delete(group.cwd);else next.add(group.cwd);return next;}))} className="session-import-archive-head"
                onClick={()=>setExpandedArchives(previous=>{const next=new Set(previous);if(next.has(group.cwd))next.delete(group.cwd);else next.add(group.cwd);return next;})}>
                {archiveOpen?<IconChevronDown/>:<IconChevronRight/>}<IconArchiveBox/><span>{gui.import_archived}</span><small>{gui.import_session_count(archived.length)}</small>
              </button>
              {archiveOpen&&<div className="session-import-archive-rows" role="group" aria-label={gui.import_archived}>{archived.map(renderRow)}</div>}
            </>}
          </div>}
        </section>;
      })}
    </div>;
  },[embedded,view,rows,workspaces,loading,empty,expandedWorkspaces,expandedArchives,home,previewKey,activeRow,openAtlasRow,unknownDirectory,language]);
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
  const changeView=(next:ImportView)=>{
    if(activeRow&&next!=='time'){
      const group=workspaces.find(group=>group.rows.includes(activeRow));
      if(group){
        if(next==='list'){
          setExpandedWorkspaces(previous=>new Set(previous).add(group.cwd));
          if(archivedImportRow(activeRow))setExpandedArchives(previous=>new Set(previous).add(group.cwd));
        }else{
          if(archivedImportRow(activeRow))setIncludeArchived(true);
          if(mapWorkspace!==group.cwd)setMapWorkspace(null);
        }
      }
    }
    setView(next);
  };
  const previewBusy=submitting?.some(choice=>importRowKey(choice.home,choice.row)===previewKey)??false;
  const previewAction=embedded&&previewActionTarget?createPortal(
    managed&&onOpen?
      <Button data-import-confirm data-import-open variant="primary" size="auto" disabled={batch} onClick={()=>onOpen(managed)}>{gui.web_open}</Button>:
    home&&activeRow&&relocate?
      <ImportDirectory key={JSON.stringify([previewKey,activeRow.cwd])} home={home} disabled={!canMove} onApply={cwd=>apply('GUI',undefined,cwd)}/>:
    <ImportConfirm checking={previewChecking} running={!!activeRow&&importRunning(activeRow)}
      hint={activeRow&&!modes.length?(activeRow.archived?gui.import_archived:importHint(activeRow)):undefined}
      key={JSON.stringify([previewKey,activeRow?.agent])} agent={activeRow?.agent??''} modes={modes} device={device}
      onRecheck={async()=>{if(home)await refresh(home,true);}}
      enabled={canImport&&(!batch||previewBusy)} busy={previewBusy} readOnly={readOnly} onApply={apply}/>,previewActionTarget):null;
  if(fullPage) return <div data-import-page aria-busy={refreshing||checking.size>0} data-import-view={view} className="flex h-full min-h-0 min-w-0 flex-1 flex-col">
    {/* The unified creation tab owns machine and mode in its shared header.
        Tree and map share discovery, search, selection and the import action. */}
    {!embedded&&headContent}
    {previewAction}
    {embedded&&<div className="flex shrink-0 px-page pt-in">
      <div className="session-creation-content-measure mx-auto flex items-center gap-in">
        <SegmentedControl appearance="glass" label={gui.import_arrangement} value={view} onChange={changeView}
          options={[
            {key:'list',label:gui.workspaces_tab,icon:<IconSessionTree/>},
            {key:'time',label:gui.import_time,icon:<IconHistory/>},
            {key:'map',label:gui.import_graph,icon:<IconSessionMap/>},
          ]}/>
        <div className="min-w-0 flex-1">
          {searching&&<ImportQueryField ref={searchField} data-import-field aria-label={gui.import_search} placeholder={gui.import_search} value={query} onValueChange={setQuery} onKeyDown={searchKey}/>}
        </div>
        <ImportSearchControl language={language} searching={searching} onToggle={toggleSearch}/>
      </div>
    </div>}
    {embedded&&notice&&<div className="shrink-0 px-page"><div className="session-creation-content-measure mx-auto">{notice}</div></div>}
    <QuickImportContext.Provider value={quickImport}>
    {embedded&&view==='map'?<>
      {loading||!home||!workspaces.length?<div role="status" className="session-import-directory-empty">{loading?gui.import_refreshing:empty}</div>:
        <Suspense fallback={<div role="status" className="session-import-directory-empty">{gui.import_refreshing}</div>}>
          <SessionMap key={home} home={home} groups={workspaces} selected={previewKey} onSelect={openAtlasRow} onClearSelection={onClosePreview}
            workspace={mapWorkspace} onWorkspace={setMapWorkspace}
            includeArchived={includeArchived} onArchived={setIncludeArchived}/>
        </Suspense>}
    </>:<ScrollArea key={view} ref={scroll} data-import-scroll className="min-h-0 min-w-0 flex-1 px-page" viewportClassName="h-full min-h-0" bar="var(--band-h)">
      <div className={`${embedded?'mx-auto session-creation-content-measure':'mx-auto w-full max-w-measure'} pb-nav-room`}><ImportClock.Provider value={Date.now()}>{embedded?modernList:list}</ImportClock.Provider></div>
    </ScrollArea>}
    </QuickImportContext.Provider>
  </div>;
  const head=<SideSeat>{headContent}</SideSeat>;
  return <ListPane mark="data-import-sidebar" name={gui.import_title} pane={pane} narrow={narrow} seat="side" head={head}
    onRefresh={home&&!offline?()=>refresh(home,true):undefined} seam={{'data-list-seam':''}}>
    <ImportClock.Provider value={Date.now()}>{list}</ImportClock.Provider>
  </ListPane>;
}

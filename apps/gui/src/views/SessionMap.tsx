import {memo,useLayoutEffect,useMemo,useRef,useState,type CSSProperties,type PointerEvent} from 'react';
import type {ImportRow} from '@/api';
import {MidName} from '@/browse/TabStrip';
import {GlassCapsule,GlassItem} from '@/components/Glass';
import {IconBack,IconChevronRight,IconFiles,IconArchiveBox,IconMinus,IconFitMap,IconPlus} from '@/components/icons';
import {sessionKind} from '@/components/SessionFace';
import {gui} from '@/gen/catalog';
import {useCommittedCallback} from '@/hooks/use-committed-callback';
import {archivedImportRow,importRowKey,workspaceLabel} from '@/lib/session-import';
import {formatImportBytes,importRowStats} from '@/lib/session-import-stats';
import {mapLayout,mapLevel,type MapCell,type Workspace} from '@/lib/session-map';
import {agoOf} from '@/words';
import {useMapMotion} from './session-map-motion';
import {ImportStatus,importStatusLabel,QuickImportMenu} from './SessionImportControls';
import '@/styles/session-map.css';

type Props={
  home:string;
  groups:Workspace[];
  selected:string|null;
  onSelect:(row:ImportRow)=>void;
  onClearSelection?:()=>void;
  workspace:string|null;
  onWorkspace:(cwd:string|null)=>void;
  includeArchived:boolean;
  onArchived:(include:boolean)=>void;
};

const colorFor=(name:string)=>{
  if(name==='Claude')return 'var(--model-haiku)';
  if(name==='Codex')return 'color-mix(in oklch,var(--model-series-2) 55%,var(--model-series-6))';
  if(name==='DeepSeek Harness')return 'color-mix(in oklch,var(--model-series-2) 80%,var(--foreground))';
  let hash=0;
  for(const char of name)hash=(hash*31+char.charCodeAt(0))>>>0;
  return ['var(--model-series-6)','var(--model-series-4)','var(--model-sonnet)','var(--model-fable)'][hash%4];
};

type Anchor={key:string; cellKey:string; x:number; y:number; keyboard?:boolean; keepTop?:boolean};
const minZoom=.5,maxZoom=2.5;

// Keep a session under the gesture as labels appear and packing changes.
// Scrolling uses native inertia. Only a drag with a mouse or a two-finger
// pinch needs an explicit gesture handler.
function useMapViewport(visible:Workspace[],focused:boolean,home:string,filters:string[]){
  const viewport=useRef<HTMLDivElement>(null);
  const [width,setWidth]=useState(0);
  const [zoom,setZoom]=useState(1);
  const [expandedKey,setExpandedKey]=useState<string|null>(null);
  const layout=useMemo(()=>mapLayout(visible,width,zoom,focused,filters,expandedKey),
    [visible,width,zoom,focused,filters,expandedKey]);
  const opened=layout.expansion?.cell.key;
  useLayoutEffect(()=>{
    if(expandedKey&&!opened)setExpandedKey(null);
  },[expandedKey,opened]);
  const anchor=useRef<Anchor|null>(null);
  const entered=useRef<string|null>(null);
  const drag=useRef<{x:number;y:number;left:number;top:number}|null>(null);
  const moved=useRef(false);
  const magnify=useCommittedCallback((next:number,x?:number,y?:number)=>{
    const el=viewport.current;
    const target=Math.max(minZoom,Math.min(maxZoom,next));
    if(!el||target===zoom)return;
    const box=el.getBoundingClientRect();
    // A second zoom from the controls follows the cluster just opened.
    // A gesture always follows the pointer, even after an earlier click.
    const entry=x===undefined&&entered.current&&!layout.matrix
      ?el.querySelector<HTMLElement>(`[data-map-node="${CSS.escape(entered.current)}"]`)?.getBoundingClientRect():null;
    const header=el.querySelector('.session-map-agents')?.clientHeight??0;
    const follow=entry&&entry.top>=box.top+header-1&&entry.bottom<=box.bottom+1&&
      entry.left>=box.left+layout.labelWidth-1&&entry.right<=box.right+1;
    // The zoom deck follows the selected column. A pinch, wheel gesture
    // or explicitly opened count still has a more specific anchor.
    const pinned=x===undefined&&!follow&&!focused
      ?layout.expansion?.region??layout.regions.find(region=>region.name===filters.at(-1)):null;
    const keepTop=!!pinned&&el.scrollTop<=0;
    const cx=x??(follow?entry.left+entry.width/2:box.left+box.width/2);
    const cy=y??(follow?entry.top+entry.height/2:box.top+box.height/2);
    const canvas=el.querySelector('[data-map-canvas]')?.getBoundingClientRect();
    if(!canvas)return;
    const shifts=new Map<string,number>();
    for(const pack of el.querySelectorAll<HTMLElement>('[data-map-pack]')){
      shifts.set(pack.dataset.mapPack!,pack.getBoundingClientRect().top-pack.parentElement!.getBoundingClientRect().top);
    }
    let distance=Infinity;
    for(const region of layout.regions)for(const node of layout.matrix?region.cells:region.nodes){
      if(pinned&&pinned!==region)continue;
      if(pinned&&layout.expansion&&node!==layout.expansion.cell)continue;
      const shift='cell' in node?shifts.get(node.cell.key)??0:0;
      const mx=canvas.left+node.x,my=canvas.top+node.y+shift;
      const delta=(mx-cx)**2+(my-cy)**2;
      if(delta>=distance)continue;
      distance=delta;
      const cell='cell' in node?node.cell:node;
      const row='row' in node?node.row:cell.rows[Math.floor(cell.rows.length/2)];
      anchor.current={key:importRowKey(home,row),cellKey:cell.key,x:mx,y:my,keepTop};
    }
    // During a pinch only animate changes in representation. Continuous
    // motion within a level already follows the user's fingers.
    if(x===undefined||mapLevel(zoom,focused)!==mapLevel(target,focused))capture();
    setZoom(target);
  });
  const expand=useCommittedCallback((cell:MapCell,button:HTMLButtonElement,keyboard:boolean)=>{
    const rect=button.getBoundingClientRect();
    const close=opened===cell.key;
    const key=importRowKey(home,cell.rows[0]);
    entered.current=close?null:key;
    anchor.current={key,cellKey:cell.key,x:rect.left+rect.width/2,y:rect.top+rect.height/2,keyboard};
    capture();
    setExpandedKey(close?null:cell.key);
  });
  const step=useCommittedCallback((factor:number,x:number,y:number)=>magnify(zoom*factor,x,y));
  useLayoutEffect(()=>{
    const el=viewport.current!;
    const observer=new ResizeObserver(()=>setWidth(el.clientWidth));
    observer.observe(el);
    setWidth(el.clientWidth);
    const wheel=(event:WheelEvent)=>{
      if(!event.ctrlKey&&!event.metaKey)return;
      event.preventDefault();
      step(Math.exp(-event.deltaY/250),event.clientX,event.clientY);
    };
    let start=0;
    const span=(touches:TouchList)=>Math.hypot(touches[0].clientX-touches[1].clientX,touches[0].clientY-touches[1].clientY);
    const begin=(event:TouchEvent)=>{if(event.touches.length===2)start=span(event.touches);};
    const pinch=(event:TouchEvent)=>{
      const t=event.touches;
      if(t.length!==2||!start)return;
      event.preventDefault();
      const dist=span(t);
      step(dist/start,(t[0].clientX+t[1].clientX)/2,(t[0].clientY+t[1].clientY)/2);
      start=dist;
    };
    el.addEventListener('wheel',wheel,{passive:false});
    el.addEventListener('touchstart',begin,{passive:true});
    el.addEventListener('touchmove',pinch,{passive:false});
    return ()=>{
      observer.disconnect();
      el.removeEventListener('wheel',wheel);
      el.removeEventListener('touchstart',begin);
      el.removeEventListener('touchmove',pinch);
    };
  },[step]);
  useLayoutEffect(()=>{
    const target=anchor.current;
    anchor.current=null;
    if(!target)return;
    const el=viewport.current!;
    const node=el.querySelector<HTMLElement>(layout.matrix
      ?`[data-map-cell="${CSS.escape(target.cellKey)}"]`
      :`[data-map-node="${CSS.escape(target.key)}"]`);
    if(!node)return;
    const b=node.getBoundingClientRect();
    const box=el.getBoundingClientRect();
    const left=box.left+layout.labelWidth+b.width/2;
    const x=Math.max(left,Math.min(target.x,box.right-b.width/2));
    const header=el.querySelector('.session-map-agents')?.clientHeight??0;
    const reveal=layout.expansion?.cell.key===target.cellKey?layout.expansion:null;
    // Leave the first line of titles above the floating controls.
    const doc=el.querySelector('[data-map-document]');
    const room=reveal&&doc?(reveal.cell.height-b.height)/2+reveal.region.nodes[0].height+
      parseFloat(getComputedStyle(doc).paddingBottom):0;
    const y=Math.max(box.top+header+b.height/2,Math.min(target.y,box.bottom-b.height/2-room));
    el.scrollBy(b.left+b.width/2-x,target.keepTop?-el.scrollTop:b.top+b.height/2-y);
    if(target.keyboard){
      const first=reveal?el.querySelector<HTMLElement>('[data-map-expansion] [data-map-node]'):null;
      (first??node).focus({preventScroll:true});
    }
  },[zoom,layout.matrix,opened]);
  const capture=useMapMotion(viewport);
  const fit=()=>{
    entered.current=null;
    if(zoom!==1)capture();
    setZoom(1);
    viewport.current?.scrollTo(0,0);
  };
  return {viewport,width,zoom,magnify,expand,setExpandedKey,setZoom,layout,fit,handlers:{
    onPointerDown:(e:PointerEvent<HTMLDivElement>)=>{
      moved.current=false;
      if(e.pointerType!=='mouse'||e.button!==0)return;
      drag.current={x:e.clientX,y:e.clientY,left:e.currentTarget.scrollLeft,top:e.currentTarget.scrollTop};
    },
    onPointerMove:(e:PointerEvent<HTMLDivElement>)=>{
      const d=drag.current;
      if(!d||!e.buttons)return;
      const dx=e.clientX-d.x,dy=e.clientY-d.y;
      if(!moved.current&&Math.hypot(dx,dy)<5)return;
      moved.current=true;
      e.currentTarget.setPointerCapture(e.pointerId);
      e.currentTarget.scrollTo(d.left-dx,d.top-dy);
    },
    onPointerUp:()=>{drag.current=null;},
    onPointerCancel:()=>{drag.current=null;},
    onClickCapture:(e:React.MouseEvent)=>{if(moved.current&&e.detail){e.stopPropagation();moved.current=false;}},
  }};
}

type MapRegion=ReturnType<typeof mapLayout>['regions'][number];
type Selection={region:MapRegion;cell:MapCell};
const columnSummary=(region:MapRegion)=>[region.name,gui.import_map_summary(region.workspaces,region.count)].join(' · ');
const MapCounts=memo(function MapCounts({region,selection,dim,opened,expand}:{
  region:MapRegion;selection?:Selection;dim:boolean;opened?:MapCell;
  expand:(cell:MapCell,button:HTMLButtonElement,keyboard:boolean)=>void;
}){
  return region.cells.map(cell=>{
    const {rows,group,x,y,width,height}=cell;
    const bytes=rows.every(row=>row.size_bytes!=null)
      ?formatImportBytes(rows.reduce((sum,row)=>sum+Number(row.size_bytes),0)):'';
    const fact=[workspaceLabel(group.cwd)||gui.import_directory_unknown,region.name,
      gui.import_session_count(rows.length),bytes].filter(Boolean).join(' · ');
    const weight=Math.min(1,Math.log2(rows.length)/5);
    const size=Math.min(height-10,width-10,28+weight*20);
    const hit=Math.max(44,size+8);
    return <button type="button" key={cell.key} data-map-cell={cell.key} data-map-count={rows.length}
      aria-expanded={opened===cell} aria-current={selection?.cell===cell||undefined} aria-label={fact} title={fact}
      data-map-dim={dim&&opened!==cell&&selection?.cell.group!==group||undefined} className="session-map-cell"
      style={{left:x,top:y,width:Math.min(width,hit),height:Math.min(height,hit)}}
      onClick={event=>expand(cell,event.currentTarget,event.detail===0)}>
      <span className="session-map-count" style={{minWidth:size,height:size,
        '--cell-tint':(11+weight*29)+'%'} as CSSProperties}>{rows.length.toLocaleString()}</span>
    </button>;
  });
});

const MapNodes=memo(function MapNodes({region,home,selected,onSelect,names,details,diskBox,dim,workspace,inline}:
  Pick<Props,'home'|'selected'|'onSelect'>&{
    region:MapRegion;
    dim:boolean;inline?:boolean;workspace?:Workspace;names:boolean;details:boolean;diskBox:number;
  }){
  const clock=Date.now();
  const render=({x,y,width:hit,height,size,row,cell}:MapRegion['nodes'][number],top=0)=>{
    const key=importRowKey(home,row);
    const title=row.title||gui.import_untitled_session;
    const at=Date.parse(row.updated_at??'');
    const days=Number.isFinite(at)?Math.max(0,(clock-at)/86400000):null;
    const archived=archivedImportRow(row);
    const stats=importRowStats(row);
    const time=days===null?'':agoOf(clock-at);
    const sub=[time,stats,archived&&gui.import_archived,importStatusLabel(row)].filter(Boolean).join(' · ');
    return <QuickImportMenu key={key} row={row}><button type="button" data-map-node={key} data-map-parent={cell.key} aria-pressed={selected===key}
      data-map-dim={dim&&cell.group!==workspace||undefined}
      className="session-map-node" onClick={()=>onSelect(row)}
      style={{left:x,top:y-top,width:hit,height}}
      aria-label={[title,region.name,row.cwd,sub].filter(Boolean).join(' · ')} title={[title,sub].filter(Boolean).join('\n')}>
      <span className="grid shrink-0 place-items-center" style={{height:names?diskBox:undefined}}>
        <span className="session-map-disk" data-unknown={row.size_bytes==null||undefined} data-archived={archived||undefined}
          style={{width:size,height:size,'--disk-opacity':days===null?.8:.6+.4/(1+days/22)} as CSSProperties}>
          {sessionKind('observe',row.agent,'color').glyph('size-full object-contain')}
          {archived&&<IconArchiveBox className="session-map-archive"/>}
          <ImportStatus row={row} at="map"/>
        </span>
      </span>
      {names&&<span className="session-map-name w-full text-callout">{title}</span>}
      {details&&<span className="w-full truncate text-caption text-muted-foreground">{[time,stats].filter(Boolean).join(' · ')}</span>}
    </button></QuickImportMenu>;
  };
  if(!names||inline)return region.nodes.map(node=>render(node));
  let offset=0;
  return region.cells.map(cell=>{
    const members=region.nodes.slice(offset,offset+cell.rows.length);
    offset+=members.length;
    const top=cell.y-cell.height/2+10;
    const height=members.at(-1)!.y+members[0].height/2-top;
    return <div key={cell.key} className="session-map-track" style={{top,height:cell.height-20}}>
      <div data-map-pack={cell.key} style={{height,top:`min(var(--touch), calc(100cqh - ${height}px))`}}>
        {members.map(node=>render(node,top))}
      </div>
    </div>;
  });
});

export default function SessionMap({home,groups,selected,onSelect,onClearSelection,workspace,onWorkspace,includeArchived,onArchived}:Props){
  const [filters,setFilters]=useState<string[]>([]);
  const [detailAgent,setDetailAgent]=useState<string|null>(null);
  const unfiltered=useRef<{top:number;left:number;zoom:number}|null>(null);
  const overview=useRef({top:0,left:0,zoom:1});
  const active=groups.find(group=>group.cwd===workspace);
  const visible=useMemo(()=>(active?[active]:groups).map(group=>includeArchived?group:
    {...group,rows:group.rows.filter(row=>!archivedImportRow(row))}).filter(group=>group.rows.length),
    [active,groups,includeArchived]);
  const {viewport,width,zoom,magnify,expand,setExpandedKey,setZoom,layout,fit,handlers}=useMapViewport(visible,!!active,home,filters);
  const {regions,outlines,matrix,names,details,expansion}=layout;
  const count=visible.reduce((n,g)=>n+g.rows.length,0);
  const selection=useMemo(()=>{
    if(!selected)return;
    for(const region of regions)for(const cell of region.cells){
      if(cell.rows.some(row=>importRowKey(home,row)===selected))return {region,cell};
    }
  },[regions,home,selected]);
  // A preview temporarily highlights one session. Closing it restores the
  // column filter. Inside one workspace, headings only focus their section.
  const isChosen=(region:MapRegion)=>active?region.name===detailAgent:filters.includes(region.name);
  const hasChoice=active?!!detailAgent:filters.length>0;
  const highlight=(region:MapRegion)=>selection?selection.region===region:isChosen(region);
  const dim=(region:MapRegion)=>(!!selection||hasChoice)&&!highlight(region);
  useLayoutEffect(()=>{
    if(active){
      if(detailAgent&&!regions.some(r=>r.name===detailAgent))setDetailAgent(null);
    }else if(filters.length){
      const valid=filters.filter(name=>regions.some(r=>r.name===name));
      if(valid.length!==filters.length)setFilters(valid);
    }
  },[regions,active,detailAgent,filters]);
  const changeColumns=(next:string[])=>{
    if(selected)onClearSelection?.();
    setExpandedKey(null);
    if(active){setDetailAgent(next.at(-1)??null);return;}
    const el=viewport.current!;
    if(next.length){
      if(!filters.length)unfiltered.current={top:el.scrollTop,left:el.scrollLeft,zoom};
      el.scrollTop=0;
    }
    setFilters(next);
  };
  useLayoutEffect(()=>{
    if(filters.length||!unfiltered.current)return;
    const saved=unfiltered.current;
    unfiltered.current=null;
    if(!active&&saved.zoom===zoom)viewport.current?.scrollTo(saved.left,saved.top);
  },[filters,active,zoom,viewport]);
  const focusAgent=(region:MapRegion)=>{
    const name=region.name;
    if(active)changeColumns(isChosen(region)?[]:[name]);
    else changeColumns(isChosen(region)?filters.filter(n=>n!==name):[...filters,name]);
  };
  const openCell=(cell:MapCell,button:HTMLButtonElement,keyboard:boolean)=>{
    if(selected)onClearSelection?.();
    expand(cell,button,keyboard);
  };
  const clearFocus=(keyboard=false)=>{
    if(selected)onClearSelection?.();
    else if(expansion){
      const button=viewport.current?.querySelector<HTMLButtonElement>('[data-map-cell][aria-expanded=true]');
      if(button)expand(expansion.cell,button,keyboard);
    }else if(hasChoice)changeColumns([]);
    else if(active)go(null);
    else if(zoom!==1)fit();
  };
  const previous=useRef(active?.cwd);
  const go=(cwd:string|null)=>{
    const el=viewport.current!;
    if(cwd!==null)overview.current={top:el.scrollTop,left:el.scrollLeft,zoom};
    setZoom(cwd===null?overview.current.zoom:1);
    if(selected)onClearSelection?.();
    // Overview filters belong to the directory. Each visit starts unfocused.
    setDetailAgent(null);
    onWorkspace(cwd);
  };
  const reset=()=>{
    if(selected)onClearSelection?.();
    unfiltered.current=null;
    setFilters([]);
    setExpandedKey(null);
    setDetailAgent(null);
    if(active){
      overview.current={top:0,left:0,zoom:1};
      onWorkspace(null);
      setZoom(1);
    }else fit();
  };
  useLayoutEffect(()=>{
    if(previous.current===active?.cwd)return;
    previous.current=active?.cwd;
    const el=viewport.current!;
    if(active)el.scrollTo(0,0);
    else el.scrollTo(overview.current.left,overview.current.top);
    if(!window.matchMedia('(prefers-reduced-motion: reduce)').matches)
      el.animate([{opacity:.4,transform:'scale(.98)'},{opacity:1,transform:'scale(1)'}],{duration:180,easing:'ease-out'});
  },[active?.cwd,viewport]);
  useLayoutEffect(()=>{
    if(!selected||!width)return;
    const target=viewport.current?.querySelector<HTMLElement>('[data-map-node][aria-pressed=true]')??
      viewport.current?.querySelector<HTMLElement>('[data-map-cell][aria-current=true]');
    target?.scrollIntoView({block:'nearest',inline:'nearest'});
  },[selected,width,viewport]);
  const summary=active?active.cwd:filters.length
    ?[filters.join(' + '),gui.import_map_summary(outlines.length,outlines.reduce((n,o)=>n+o.group.rows.length,0))].join(' · ')
    :gui.import_map_summary(visible.length,count);
  return <div data-session-map className="mx-auto flex w-full min-h-0 flex-1 flex-col px-page pt-in"
    onKeyDown={event=>{
      if(event.key==='Escape'&&(selected||expansion||hasChoice||active||zoom!==1)){
        event.preventDefault();
        event.stopPropagation();
        clearFocus(true);
      }
      if(event.key==='+'||event.key==='=')magnify(zoom+.25);
      if(event.key==='-')magnify(zoom-.25);
    }}>
    {active&&<button type="button" data-map-back onClick={()=>go(null)} aria-label={gui.import_map_overview}
      className="flex min-h-touch max-w-full items-center gap-in self-start text-body" title={active.cwd}>
      <IconBack className="shrink-0"/><strong className="truncate">{workspaceLabel(active.cwd)||gui.import_directory_unknown}</strong>
      <span className="shrink-0 text-caption text-muted-foreground">{gui.import_session_count(count)}</span>
    </button>}
    <div ref={viewport} data-map-viewport data-map-matrix={matrix||undefined}
      data-map-pan={layout.width>width&&!active||undefined}
      style={{scrollPaddingInlineStart:layout.labelWidth}} {...handlers}
      onClick={event=>{
        if((event.target as Element).closest('button'))return;
        // A background click clears the entire filter. Escape backs out one level at a time.
        if(hasChoice)changeColumns([]);
        else clearFocus();
      }}
      role="region" aria-label={gui.dial_view_map}
      aria-description={summary+' · '+gui.import_map_guide} tabIndex={0}>
      {!count?<div className="session-import-directory-empty">
        <span>{gui.import_map_no_active}</span>
        <button type="button" onClick={()=>onArchived(true)}>{gui.import_include_archived}</button>
      </div>:width>0&&<div data-map-document style={{width:layout.width}}>
        {!active&&<div className="session-map-agents">
          <div className="session-map-axis text-muted-foreground" style={{width:layout.labelWidth}}>
            <span className="truncate">{gui.new_session_dir}</span>
          </div>
          {regions.map(region=><button type="button" key={region.name} data-map-column={region.name}
            title={columnSummary(region)} aria-description={gui.import_map_summary(region.workspaces,region.count)}
            aria-label={region.name} aria-pressed={isChosen(region)}
            onClick={()=>focusAgent(region)}
            data-map-highlight={highlight(region)||undefined}
            style={{left:region.x,width:region.width,'--agent-color':colorFor(region.name)} as CSSProperties}>
            {sessionKind('observe',region.agent,'color').glyph('size-4 shrink-0')}
            <span className="truncate">{region.name==='DeepSeek Harness'?'DSH':region.name==='Claude'&&region.width<52?'CC':region.name}</span>
          </button>)}
        </div>}
        {!active&&!outlines.length&&<div data-map-empty className="session-import-directory-empty">
          <span role="status">{gui.import_map_no_common}</span>
          <button type="button" onClick={()=>changeColumns([])}>{gui.import_map_clear}</button>
        </div>}
        <div className="relative" style={{height:layout.height}} data-map-canvas>
          <div data-map-traces aria-hidden="true" inert/>
          {!matrix&&<svg aria-hidden="true" width={layout.width} height={layout.height}
            className="pointer-events-none absolute inset-0 session-map-edge">
            {regions.map(region=>region.path&&<path key={region.name} data-map-edge={region.name}
              data-map-highlight={highlight(region)||undefined}
              data-map-dim={dim(region)||undefined}
              d={region.path} color={colorFor(region.name)} fill="currentColor" stroke="currentColor"/>)}
          </svg>}
          {outlines.map(({group,y,height,labelWidth})=>
            <div key={group.cwd} className="session-map-row" data-map-row={group.cwd}
              data-map-related={group===selection?.cell.group||undefined} style={{top:y,height}}>
              <div className="session-map-stub" style={{width:labelWidth}}>
                <button type="button" data-map-workspace={group.cwd} title={group.cwd}
                  onClick={()=>go(group.cwd)} className="session-map-workspace">
                  <IconFiles className="text-muted-foreground"/>
                  <span className="flex min-w-0 flex-1 flex-col gap-xxs">
                    <strong className="w-full text-body font-label">{workspaceLabel(group.cwd)||gui.import_directory_unknown}</strong>
                    {group.cwd&&<span data-map-path title={group.cwd} className="min-w-0 text-caption text-muted-foreground">
                      <MidName text={group.cwd} even/>
                    </span>}
                  </span>
                  <IconChevronRight className="text-muted-foreground"/>
                </button>
              </div>
            </div>)}
          {regions.map(region=><div key={region.name} role="group" aria-label={region.name}
            style={{'--agent-color':colorFor(region.name)} as CSSProperties}>
            {active&&<button type="button" data-map-agent={region.name} aria-pressed={isChosen(region)}
              data-map-highlight={highlight(region)||undefined} onClick={()=>focusAgent(region)}
              className="absolute flex items-center gap-in text-callout" style={{top:region.y}}>
              {sessionKind('observe',region.agent,'color').glyph('size-5')}
              <strong className="truncate">{region.name}</strong><span>{region.nodes.length}</span>
            </button>}
            {matrix&&<MapCounts region={region} selection={selection} dim={dim(region)}
              opened={expansion?.cell} expand={openCell}/>}
            {expansion?.region===region&&<div className="session-map-track" style={{top:expansion.top,height:expansion.height}}>
              <div data-map-expansion={expansion.cell.key} style={{width}} role="group" aria-label={region.name}>
                <MapNodes region={region} home={home} selected={selected} onSelect={onSelect}
                  dim={false} inline names details={false} diskBox={42}/>
              </div>
            </div>}
            {!matrix&&
              <MapNodes region={region} home={home} selected={selected} onSelect={onSelect}
                dim={dim(region)} workspace={active?undefined:selection?.cell.group}
                names={names} details={details} diskBox={layout.diskBox}/>}
          </div>)}
        </div>
      </div>}
    </div>
    <div data-map-controls className="flex flex-col items-end gap-in">
      <GlassCapsule>
        <GlassItem data-map-archive tip={gui.import_include_archived} aria-pressed={includeArchived} on={includeArchived} aria-label={gui.import_include_archived} onClick={()=>onArchived(!includeArchived)}><IconArchiveBox/></GlassItem>
        <GlassItem data-map-out tip={gui.import_map_out} aria-label={gui.import_map_out} disabled={zoom<=minZoom} onClick={()=>magnify(zoom-.25)}><IconMinus/></GlassItem>
        <GlassItem data-map-fit tip={gui.import_map_fit} aria-label={gui.import_map_fit} onClick={reset}><IconFitMap/></GlassItem>
        <GlassItem data-map-in tip={gui.import_map_in} aria-label={gui.import_map_in} disabled={zoom>=maxZoom} onClick={()=>magnify(zoom+.25)}><IconPlus/></GlassItem>
      </GlassCapsule>
    </div>
  </div>;
}

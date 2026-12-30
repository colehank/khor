import type {ImportRow} from '@/api';
import {agentPresentation} from '@/lib/acp-session';

export type Workspace = {cwd:string; rows:ImportRow[]};
type Point = {x:number; y:number};
export type MapCell = Point & {key:string; group:Workspace; rows:ImportRow[]; width:number; height:number};
type Node = Point & {cell:MapCell; row:ImportRow; size:number; width:number; height:number};
type Section = {left:number; right:number; y:number; halfHeight:number};
type AgentTotals = {agent:string;count:number;workspaces:number};
type Region = AgentTotals & {name:string; x:number; y:number; width:number; path:string; cells:MapCell[]; nodes:Node[]};
type Outline = {group:Workspace; y:number; height:number; labelWidth:number};

// Keep small logos legible in compact maps. Scale the area range as
// a whole so small sessions keep their relative order on narrow screens.
export function diskSize(bytes:ImportRow['size_bytes'],scale=1){
  const min=Math.max(12,14*scale),max=42*scale;
  if(bytes==null)return Math.max(min,18*scale);
  const weight=Math.min(1,Math.log2(1+Number(bytes)/16384)/19);
  return Math.sqrt(min**2+weight*(max**2-min**2));
}

// Draw one contour per uninterrupted run. An empty intersection must
// stay blank even when the same agent occurs above and below it.
function contour(sections:Section[]){
  // Smooth the silhouette across neighbouring rows without cutting into
  // the outer disks or rounding across gaps in the source data.
  sections=sections.map((s,i)=>{
    const a=sections[i-1]??s,b=sections[i+1]??s;
    const left=Math.min(a.left,s.left,b.left),right=Math.max(a.right,s.right,b.right);
    // Keep the narrow connector between two separate workspaces.
    if(!s.halfHeight)return s;
    return {...s,left:s.left*.3+left*.7,right:s.right*.3+right*.7};
  });
  const first=sections[0],last=sections[sections.length-1];
  const cap=(s:Section,sign:number)=>{
    const from=sign===-1?s.left:s.right,to=sign===-1?s.right:s.left;
    const dy=sign*s.halfHeight;
    const r=Math.min(Math.abs(to-from)*.44,s.halfHeight)*Math.sign(to-from);
    const end=s.y+dy;
    return `C${from} ${end} ${from+r*.45} ${end} ${from+r} ${end} H${to-r} C${to-r*.45} ${end} ${to} ${end} ${to} ${s.y}`;
  };
  const side=(key:'left'|'right',step:number)=>{
    let d='';
    for(let i=step>0?1:sections.length-2;i>=0&&i<sections.length;i+=step){
      const a=sections[i-step],b=sections[i];
      // Keep the contour outside the boundary disks before tapering
      // towards a narrow connector, even when an entire row disappears.
      const inset=Math.min(Math.abs(b.y-a.y)*.18,Math.abs(b[key]-a[key])*.25,
        Math.max(a.halfHeight,b.halfHeight)*.43);
      const from=a.y+(a.halfHeight?step*inset:0),to=b.y-(b.halfHeight?step*inset:0);
      const mid=(from+to)/2;
      d+='L'+a[key]+' '+from;
      d+=`C${a[key]} ${mid} ${b[key]} ${mid} ${b[key]} ${to} L${b[key]} ${b.y}`;
    }
    return d;
  };
  return `M${first.left} ${first.y}${cap(first,-1)}${side('right',1)}${cap(last,1)}${side('left',-1)}Z`;
}

// A rounded cluster keeps recent sessions in reading order. Distribute
// more disks through its middle, with a hard capacity for narrow columns.
function clusterRows(count:number,columns:number){
  const lines=Math.max(Math.ceil(count/columns),count<3?1:Math.ceil(Math.sqrt(count)));
  const weights=Array.from({length:lines},(_,i)=>Math.sqrt(1-((2*i+1)/lines-1)**2));
  let total=weights.reduce((a,b)=>a+b,0),remaining=count;
  return weights.map((weight,i)=>{
    const after=lines-i-1;
    const n=Math.max(1,remaining-after*columns,
      Math.min(columns,remaining-after,Math.round(remaining*weight/total)));
    remaining-=n;
    total-=weight;
    return n;
  });
}

export function mapLevel(zoom:number,focused:boolean){
  if(!focused&&zoom<1.15)return 'matrix';
  return focused||zoom>=1.35?'names':'dots';
}

// Local disclosure shares the labelled-node renderer with the zoomed map.
// Only the opened intersection has nodes. A viewport-wide strip keeps titles
// readable even when many narrow agent columns share a phone screen.
function revealCell(region:Region,cell:MapCell,available:number,top:number){
  const columns=Math.max(1,Math.floor(available/140));
  const step=Math.min(180,available/columns);
  const stride=104;
  const start=(available-Math.min(columns,cell.rows.length)*step)/2;
  for(const [index,row] of cell.rows.entries()){
    region.nodes.push({row,cell,size:diskSize(row.size_bytes),width:step,height:stride,
      x:start+(index%columns+.5)*step,y:(Math.floor(index/columns)+.5)*stride});
  }
  return {region,cell,top,height:Math.ceil(cell.rows.length/columns)*stride};
}

export function mapLayout(groups:Workspace[],available:number,zoom:number,focused:boolean,
  filters:readonly string[]=[],expandedKey:string|null=null){
  const agents=new Map<string,AgentTotals>();
  const inventory=groups.map(group=>{
    const parts=new Map<string,ImportRow[]>();
    for(const row of group.rows){
      const name=agentPresentation(row.agent).name;
      const part=parts.get(name)??[];
      part.push(row);
      parts.set(name,part);
      const info=agents.get(name)??{agent:row.agent,count:0,workspaces:0};
      if(part.length===1)info.workspaces++;
      info.count++;
      agents.set(name,info);
    }
    return {group,parts};
  });
  // Filter rows after grouping aliases. Keep the column order and width
  // based on the whole inventory so switching agents never moves a header.
  const included=focused?[]:filters.filter(name=>agents.has(name));
  const byWorkspace=included.length
    ?inventory.filter(({parts})=>included.every(name=>parts.has(name))):inventory;
  const order=[...agents].sort(([a,aa],[b,bb])=>bb.count-aa.count||a.localeCompare(b));
  const compact=available<540,small=available<330;
  const level=mapLevel(zoom,focused);
  const matrix=level==='matrix',names=level==='names';
  const details=zoom>=(focused?1.25:1.85);
  // A side preview can leave a desktop map only a little wider than a
  // phone. Scale the pitch with the pane instead of the outer window.
  const density=Math.max(.46,Math.min(.94,available/800));
  const scale=names?Math.min(1.45,zoom):(zoom/1.25)*density;
  const cell=details?178:156;
  const minColumn=compact?44:84;
  const labelWidth=focused?0:matrix
    ?Math.max(100,Math.min(268,available*.39,available-order.length*minColumn))
    :Math.min(160,Math.max(small?82:96,available*.28));
  const paired=compact&&names&&!focused&&!details;
  const pitch=paired?Math.max(90,(available-labelWidth)/2):
    names?(focused&&compact&&zoom===1?Math.max(112,Math.min(188,(available-30)/2)):cell):Math.max(small?25:28,Math.round(53*scale));
  const stride=names?Math.round(48*scale)+(details?68:50):pitch*.92;
  const minimum=matrix?minColumn:paired?pitch:names?pitch+24:Math.max(44,pitch+10);
  const width=Math.max(available,names&&!paired?Math.round(available*zoom):0,labelWidth+minimum*(focused?1:order.length));
  const extra=width-labelWidth-minimum*order.length;
  const weight=(n:number)=>compact&&!names?n:Math.sqrt(n);
  const total=order.reduce((sum,[,info])=>sum+weight(info.count),0);
  const regions:Region[]=[], outlines:Outline[]=[];
  let left=labelWidth;
  for(const [name,info] of order){
    const span=focused?width:matrix||paired?(width-labelWidth)/order.length:minimum+extra*weight(info.count)/total;
    regions.push({name,...info,width:span,x:focused?0:left,y:0,cells:[],nodes:[],path:''});
    left+=span;
  }
  const sections=new Map<Region,Section[]>(matrix?[]:regions.map(region=>[region,[]]));
  const lookup=new Map(regions.map(region=>[region.name,region]));
  const rowGap=14;
  let top=focused||matrix?0:rowGap;
  // Pack the members of each intersection in balanced, staggered rows.
  // Empty intersections cost no DOM elements and one tall group only
  // increases the height of its own workspace.
  const addCell=(region:Region,group:Workspace,rows:ImportRow[],height:number)=>{
    const cell={key:JSON.stringify([group.cwd,region.name]),group,rows,
      x:region.x+region.width/2,y:top+height/2,width:region.width,height};
    region.cells.push(cell);
    return cell;
  };
  // Leave gaps in the contour where a workspace has no sessions for this agent.
  const beginRun=(region:Region,cell:MapCell)=>{
    const slices=sections.get(region)!;
    const last=region.cells.at(-2);
    if(last&&cell.y-cell.height/2-(last.y+last.height/2)>rowGap){
      region.path+=contour(slices);
      slices.length=0;
    }
    return slices;
  };
  const place=(entries:{region:Region;rows:ImportRow[]}[],group:Workspace)=>{
    const packs=entries.map(({region,rows})=>{
      const columns=Math.max(1,Math.floor((region.width-(names?20:6))/pitch));
      const cluster=names?null:clusterRows(rows.length,columns);
      return {region,rows,cluster,lines:cluster?.length??Math.ceil(rows.length/columns)};
    });
    const lines=Math.max(1,...packs.map(pack=>pack.lines));
    const height=Math.max(compact?84:98,lines*stride+20);
    if(!focused)outlines.push({group,y:top,height,labelWidth});
    for(const {region,rows,lines,cluster} of packs){
      const cell=addCell(region,group,rows,height);
      const center=cell.x;
      const slices=beginRun(region,cell);
      // A short labelled column sticks inside its workspace. Its contour
      // covers that cell's whole extent, including the sticky travel.
      const firstY=names?top+10+stride/2:top+(height-(lines-1)*stride)/2;
      const previous=slices.at(-1);
      if(previous){
        const y=(previous.y+firstY)/2;
        const radius=Math.min(region.width*.19,pitch*.58);
        slices.push({left:center-radius,right:center+radius,y,halfHeight:0});
      }
      let start=0;
      for(let line=0;line<lines;line++){
        const count=cluster?.[line]??Math.floor(rows.length/lines)+Number(line<rows.length%lines);
        const members=rows.slice(start,start+count).map(row=>{
          const size=diskSize(row.size_bytes,scale);
          const width=names?pitch:Math.min(pitch,Math.max(compact?25:34,size+pitch*.24));
          return {row,size,width};
        });
        start+=count;
        const span=members.reduce((sum,n)=>sum+n.width,0);
        const slack=Math.max(0,(region.width-span-6)/2);
        const offset=names||lines===1||(rows.length===3&&lines===2)?0:Math.min(slack,pitch*.18)*Math.sin(line*2.4-.7);
        let x=center-span/2+offset;
        const y=firstY+line*stride;
        const firstNode=region.nodes.length;
        for(const [index,member] of members.entries()){
          const stagger=names||count===1?0:Math.sin(index*2.6+line)*pitch*.05;
          region.nodes.push({...member,cell,x:x+member.width/2,y:y+stagger,
            height:names?stride:pitch*.82});
          x+=member.width;
        }
        const a=region.nodes[firstNode],b=region.nodes.at(-1)!;
        const pad=(node:Node)=>names?pitch*.65:Math.max(pitch*.48,node.size/2+pitch*.28);
        // Labelled rows need a continuous margin at the ends of long titles.
        const radius=names?(Math.ceil(rows.length/lines)-1)*pitch/2+pad(a):0;
        slices.push({left:Math.max(region.x+3,names?center-radius:a.x-pad(a)),
          right:Math.min(region.x+region.width-3,names?center+radius:b.x+pad(b)),
          y,halfHeight:stride/2+7});
      }
      if(names&&lines*stride+20<height-1){
        slices.push({...slices.at(-1)!,y:top+height-10-stride/2});
      }
    }
    top+=height+rowGap;
  };
  let expansion:ReturnType<typeof revealCell>|undefined;
  if(matrix){
    // Keep the count buttons in place when one workspace opens a strip.
    const height=Math.round(44+Math.max(0,zoom-.5)*(compact?32:40));
    for(const {group,parts} of byWorkspace){
      outlines.push({group,y:top,height,labelWidth});
      for(const [name,rows] of parts){
        const region=lookup.get(name)!;
        const cell=addCell(region,group,rows,height);
        if(cell.key===expandedKey)expansion=revealCell(region,cell,available,top+height);
      }
      top+=height;
      if(expansion?.cell.group===group)top+=expansion.height;
    }
  }else if(focused){
    for(const region of regions){
      region.y=top;
      top+=40;
      place([{region,rows:byWorkspace[0].parts.get(region.name)!}],groups[0]);
    }
  }else{
    for(const {group,parts} of byWorkspace)
      place([...parts].map(([name,rows])=>({region:lookup.get(name)!,rows})),group);
  }
  for(const [region,slices] of sections)if(slices.length)region.path+=contour(slices);
  return {width,height:top,matrix,labelWidth,expansion,names,details,regions,outlines,diskBox:42*scale};
}

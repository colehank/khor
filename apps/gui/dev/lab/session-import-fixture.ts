import type {ImportCatalog} from '../../src/gen/bindings/ImportCatalog';
import type {ImportIntent} from '../../src/gen/bindings/ImportIntent';
import type {ImportRow} from '../../src/gen/bindings/ImportRow';
import type {SessionImportAction} from '../../src/gen/bindings/SessionImportAction';
import type {SessionImportReply} from '../../src/gen/bindings/SessionImportReply';

// ts-rs models u64 as bigint. The fixture is sent by Response.json just
// like native wire data, so these small, exact amounts must stay numbers.
function wireCount(value:number):bigint{
  if(!Number.isSafeInteger(value)||value<0)throw new RangeError('Invalid fixture count');
  return value as unknown as bigint;
}

/** Closed protocol data only. DSH does not claim archive/fork capabilities. */
export function sessionImportFixture(homes:readonly string[],storage?:Storage,missingDirectory=false){
  const managed=new Map<string,{home:string;id:string;agent:string;native_id:string;title:string;intent:ImportIntent}>();
  const calls:{home:string;action:SessionImportAction}[]=[];
  const receipts=new Map<string,{fingerprint:string;value:SessionImportReply}>();
  const catalogs=new Map<string,ImportCatalog>(homes.map(home=>[home,{home,at_ms:Date.now(),
    agents:['claude-acp','codex-acp','dsh','generic-acp'].map(agent=>({agent,at_ms:Date.now(),status:'sessions',reason:null,load:agent!=='dsh',resume:true,fork:agent==='codex-acp',archive:agent!=='dsh',read:agent==='claude-acp'||agent==='codex-acp'})),
    rows:([
      {agent:'claude-acp',native_id:'original-a',terminal_key:'lab-original-a',title:'项目讨论',cwd:'/preview/project',updated_at:'2026-11-17T08:00:00Z',intent:'import',reason:null,execution:'ended',existing_id:null},
      {agent:'claude-acp',native_id:'original-b',title:'项目讨论',cwd:'/preview/other',updated_at:'2026-11-17T07:00:00Z',intent:'import',reason:null},
      {agent:'codex-acp',native_id:'external-running',title:'其他宿主运行中的任务',cwd:'/preview/project',updated_at:null,intent:'fork',reason:null},
      {agent:'codex-acp',native_id:'terminal-only',title:'终端会话',cwd:'/preview/project',updated_at:null,execution:'ended',intent:null,reason:'restore_unsupported',terminal_key:'lab-terminal-only'},
      {agent:'dsh',native_id:'dsh-history',title:'DeepSeek Harness 历史',cwd:'/preview/project',updated_at:null,intent:null,reason:'restore_unsupported'},
      {agent:'generic-acp',native_id:'generic-history',title:'自定义智能体历史',cwd:'/preview/project',updated_at:null,intent:'import',reason:null},
      // Packed or oversized histories expose exact bytes but deliberately do
      // not expose a message count during directory discovery.
      {agent:'codex-acp',native_id:'packed-history',preview_on_demand:true,title:'压缩历史（仅大小）',cwd:'/preview/project',updated_at:'2026-11-16T08:00:00Z',intent:'import',reason:null,message_count:undefined,size_bytes:wireCount(5*1024*1024)},
      {agent:'generic-acp',native_id:'unknown-owner',archived:true,title:'占用状态未知',cwd:'/preview/project',updated_at:null,intent:null,reason:'owner_unknown'},
    ] as const).map((row,index):ImportRow=>({execution:row.native_id==='external-running'?'live':row.intent==='import'?'ended':'unknown',existing_id:null,legacy_readonly:false,takeover:row.intent==='import',preview:row.agent==='claude-acp'||row.agent==='codex-acp',
      // The Lab fixture is deliberately concrete so the directory's metadata
      // layout is testable without pretending a generic ACP source exposed it.
      message_count:row.native_id==='external-running'?undefined:wireCount((index+1)*7),
      size_bytes:row.native_id==='external-running'?undefined:wireCount(24*1024+index*4096),
      ...row}))
  } satisfies ImportCatalog]));
  if(missingDirectory)for(const catalog of catalogs.values()){
    const row=catalog.rows.find(item=>item.native_id==='original-b')!;
    row.intent=null;
    row.takeover=false;
    row.reason='directory_missing';
  }
  // The simulated host survives a reload just like its tab strip. Restore
  // only successful fixture imports, never a real catalog or a preview.
  const storeKey='khor.lab.atlas.imports';
  const admit=(home:string,row:ImportRow,id:string)=>{
    const {agent,native_id,title}=row;
    managed.set(JSON.stringify([home,agent,native_id]),{home,id,agent,native_id,title,intent:'import'});
    if(row.takeover&&row.terminal_key||row.switch_key)row.switch_key='lab-switch-'+id;
    row.existing_id=id;
    row.legacy_readonly=false;
    row.takeover=false;
    row.intent=null;
    row.reason='already_managed';
    row.terminal_key=undefined;
  };
  if(storage){
    try{
      const saved=JSON.parse(storage.getItem(storeKey)??'[]');
      for(const [home,agent,native,id] of saved){
        const row=catalogs.get(home)?.rows.find(r=>r.agent===agent&&r.native_id===native);
        if(row&&(row.takeover||row.terminal_key||row.reason==='directory_missing')&&typeof id==='string'&&/^(observe|tui)\/[a-f0-9]{24}$/.test(id))admit(home,row,id);
      }
    }catch{/* An incompatible Lab snapshot can be discarded. */}
  }
  // Restored receipts may leave holes. A mode switch keeps the suffix.
  const nextId=()=>{
    const used=new Set([...managed.values()].map(item=>item.id.split('/')[1]));
    let i=managed.size;
    while(used.has(i.toString(16).padStart(24,'0')))i++;
    return i.toString(16).padStart(24,'0');
  };
  return {
    rows:()=>[...managed.values()],
    calls,
    request(home:string,action:SessionImportAction):SessionImportReply{
      calls.push(structuredClone({home,action}));
      const value=catalogs.get(home);if(!value)throw new Error('Unknown import source');
      if(action.kind==='inventory')return {kind:'inventory',home,value:{runner:'npx',agents:['claude','codex'].map(id=>({id,name:id,program:'/preview/bin/'+id,config:'/preview/config/'+id,road:'registry-acp',said:id,capabilities:['run','terminal','acp'],registry:id+'-acp'}))}};
      if(action.kind==='follow'||action.kind==='observe')throw new Error('Use a temporary session preview');
      if(action.kind==='preview'){
        const row=value.rows.find(row=>row.agent===action.agent&&row.native_id===action.native_id);
        if(!row||!value.agents.some(agent=>agent.agent===row.agent&&agent.read))throw new Error('Read-only history is unavailable');
        const id='observe/lab-preview-'+home.slice(0,12)+'-'+row.native_id;
        return {kind:'previewed',home,id,locator:'import-locator:'+id};
      }
      if(action.kind==='read')return {kind:'catalog',value:structuredClone(value)};
      if(action.kind==='refresh'){
        if(!value.agents.some(agent=>agent.agent===action.agent))throw new Error('Unknown import agent');
        value.at_ms=Date.now();
        value.agents.find(agent=>agent.agent===action.agent)!.at_ms=value.at_ms;
        return {kind:'catalog',value:structuredClone(value)};
      }
      const move=action.kind==='apply_in_directory'?action:null;
      const intent=action.kind==='apply'?action.intent:'import';
      const terminal=action.kind==='apply_terminal'?action.terminal_key:undefined;
      const change=action.kind==='switch_mode'?action:null;
      const fingerprint=JSON.stringify([home,action.agent,action.native_id,intent,terminal,move?.original,move?.cwd,change?.existing_id,change?.switch_key]);
      const previous=receipts.get(action.token);
      if(previous){if(previous.fingerprint!==fingerprint)throw new Error('Token belongs to another import');return structuredClone(previous.value);}
      const row=value.rows.find(row=>row.agent===action.agent&&row.native_id===action.native_id);
      if(!row||row.execution==='live')throw new Error('Session is no longer importable');
      if(action.kind==='apply_terminal'&&(!terminal||terminal!==row.terminal_key))throw new Error('Session route changed');
      if(change){
        if(!row.switch_key||row.switch_key!==change.switch_key||row.existing_id!==change.existing_id||row.archived||row.legacy_readonly)
          throw new Error('Session route changed');
      }else if(move){
        if(row.reason!=='directory_missing'||row.cwd!==move.original||!move.cwd.startsWith('/')||move.cwd===move.original)
          throw new Error('Session import is unavailable: directory_unavailable');
        row.cwd=move.cwd;
        row.reason=null;
        row.intent='import';
      }else if(!terminal&&(!row.takeover||row.intent!==intent))throw new Error('Session is no longer importable');
      const sourceKey=JSON.stringify([home,row.agent,row.native_id]);
      const id=change?(change.existing_id.startsWith('tui/')?'observe/':'tui/')+change.existing_id.split('/')[1]:
        (intent==='import'?managed.get(sourceKey)?.id:undefined)??(terminal?'tui/':'observe/')+nextId();
      if(intent==='import'){
        admit(home,row,id);
        value.at_ms=Date.now();
        if(storage){
          const saved=[...managed.values()].filter(item=>item.intent==='import')
            .map(item=>[item.home,item.agent,item.native_id,item.id]);
          try{storage.setItem(storeKey,JSON.stringify(saved));}catch{/* Storage is optional in Lab. */}
        }
      }else{
        managed.set(fingerprint,{home,id,agent:row.agent,native_id:row.native_id,intent,title:row.title+' · 分支'});
      }
      const result:SessionImportReply={kind:'imported',home,id,intent};
      receipts.set(action.token,{fingerprint,value:result});return result;
    }
  };
}

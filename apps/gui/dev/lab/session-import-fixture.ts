import type {ImportCatalog} from '../../src/gen/bindings/ImportCatalog';
import type {ImportIntent} from '../../src/gen/bindings/ImportIntent';
import type {ImportRow} from '../../src/gen/bindings/ImportRow';
import type {SessionImportAction} from '../../src/gen/bindings/SessionImportAction';
import type {SessionImportReply} from '../../src/gen/bindings/SessionImportReply';

/** Closed protocol data only. DSH does not claim archive/fork capabilities. */
export function sessionImportFixture(homes:readonly string[]){
  const managed=new Map<string,{home:string;id:string;agent:string;title:string;intent:ImportIntent|'observe'}>();
  const calls:{home:string;action:SessionImportAction}[]=[];
  const receipts=new Map<string,{fingerprint:string;value:SessionImportReply}>();
  const catalogs=new Map<string,ImportCatalog>(homes.map(home=>[home,{home,at_ms:Date.now(),
    agents:['claude-acp','codex-acp','dsh','generic-acp'].map(agent=>({agent,at_ms:Date.now(),status:'sessions',reason:null,load:agent!=='dsh',resume:true,fork:agent==='codex-acp',archive:agent!=='dsh',read:agent==='claude-acp'||agent==='codex-acp'})),
    rows:([
      {agent:'claude-acp',native_id:'original-a',terminal_key:'lab-original-a',title:'项目讨论',cwd:'/preview/project',updated_at:'2026-11-17T08:00:00Z',intent:'import',reason:null,execution:'ended',existing_id:null},
      {agent:'claude-acp',native_id:'original-b',title:'项目讨论',cwd:'/preview/other',updated_at:'2026-11-17T07:00:00Z',intent:'import',reason:null},
      {agent:'codex-acp',native_id:'external-running',title:'其他宿主运行中的任务',cwd:'/preview/project',updated_at:null,intent:'fork',reason:null},
      {agent:'codex-acp',native_id:'legacy-readonly',title:'旧版只读记录',cwd:'/preview/project',updated_at:null,intent:null,reason:'stale',archived:false,existing_id:'observe/lab-watch-legacy',legacy_readonly:true},
      {agent:'dsh',native_id:'dsh-history',title:'DeepSeek Harness 历史',cwd:'/preview/project',updated_at:null,intent:null,reason:'restore_unsupported'},
      {agent:'generic-acp',native_id:'generic-history',title:'自定义智能体历史',cwd:'/preview/project',updated_at:null,intent:'import',reason:null},
      // Packed or oversized histories expose exact bytes but deliberately do
      // not expose a message count during directory discovery.
      {agent:'codex-acp',native_id:'packed-history',preview_on_demand:true,title:'压缩历史（仅大小）',cwd:'/preview/project',updated_at:'2026-11-16T08:00:00Z',intent:'import',reason:null,message_count:undefined,size_bytes:5*1024*1024},
      {agent:'generic-acp',native_id:'unknown-owner',archived:true,title:'占用状态未知',cwd:'/preview/project',updated_at:null,intent:null,reason:'owner_unknown'},
    ] as const).map((row,index):ImportRow=>({execution:row.native_id==='external-running'?'live':row.intent==='import'?'ended':'unknown',existing_id:null,legacy_readonly:false,takeover:row.intent==='import',preview:row.agent==='claude-acp'||row.agent==='codex-acp',
      // The Lab fixture is deliberately concrete so the directory's metadata
      // layout is testable without pretending a generic ACP source exposed it.
      message_count:row.native_id==='external-running'?undefined:(index+1)*7 as unknown as bigint,
      size_bytes:row.native_id==='external-running'?undefined:(24*1024+index*4096) as unknown as bigint,
      ...row}))
  } satisfies ImportCatalog]));
  for(const home of homes){const id='observe/lab-watch-legacy-'+home.slice(0,12);catalogs.get(home)!.rows.find(row=>row.native_id==='legacy-readonly')!.existing_id=id;managed.set(JSON.stringify([home,'codex-acp','legacy-readonly']),{home,id,agent:'codex-acp',title:'旧版只读记录',intent:'observe'});}
  return {
    rows:()=>[...managed.values()],
    calls,
    request(home:string,action:SessionImportAction):SessionImportReply{
      calls.push(structuredClone({home,action}));
      const value=catalogs.get(home);if(!value)throw new Error('Unknown import source');
      if(action.kind==='inventory')return {kind:'inventory',home,value:{runner:'npx',agents:['claude','codex'].map(id=>({id,name:id,program:'/preview/bin/'+id,config:'/preview/config/'+id,road:'registry-acp',said:id,capabilities:['run','terminal','acp'],registry:id+'-acp'}))}};
      if(action.kind==='follow'){
        if(![...managed.values()].some(row=>row.id===action.id&&row.home===home&&row.intent==='observe'))throw new Error('No watching connection');
        return {kind:'observed',home,id:action.id,changed:false};
      }
      if(action.kind==='preview'){
        const row=value.rows.find(row=>row.agent===action.agent&&row.native_id===action.native_id);
        if(!row||!value.agents.some(agent=>agent.agent===row.agent&&agent.read))throw new Error('Read-only history is unavailable');
        const id='observe/lab-preview-'+home.slice(0,12)+'-'+row.native_id;
        return {kind:'previewed',home,id,locator:'import-locator:'+id};
      }
      if(action.kind==='observe'){
        const row=value.rows.find(row=>row.agent===action.agent&&row.native_id===action.native_id);
        if(!row||!value.agents.some(agent=>agent.agent===row.agent&&agent.read))throw new Error('Read-only history is unavailable');
        const key=JSON.stringify([home,row.agent,row.native_id]);
        const previous=managed.get(key);
        if(previous&&previous.intent!=='observe')throw new Error('This session is already controlled');
        const id=previous?.id??'observe/lab-watch-'+managed.size;
        managed.set(key,{home,id,agent:row.agent,title:row.title,intent:'observe'});
        return {kind:'observed',home,id,changed:!previous};
      }
      if(action.kind==='read')return {kind:'catalog',value:structuredClone(value)};
      if(action.kind==='refresh'){
        if(!value.agents.some(agent=>agent.agent===action.agent))throw new Error('Unknown import agent');
        value.at_ms=Date.now();return {kind:'catalog',value:structuredClone(value)};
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
      }else if(!row.takeover||row.intent!==intent)throw new Error('Session is no longer importable');
      const sourceKey=JSON.stringify([home,row.agent,row.native_id]);
      const id=change?(change.existing_id.startsWith('tui/')?'observe/':'tui/')+change.existing_id.split('/')[1]:
        (intent==='import'?managed.get(sourceKey)?.id:undefined)??(terminal?'tui/':'observe/')+managed.size.toString(16).padStart(24,'0');
      managed.set(intent==='fork'?fingerprint:sourceKey,{home,id,agent:row.agent,intent,title:row.title+(intent==='fork'?' · 分支':'')});
      if(intent==='import'){
        if(row.terminal_key||change)row.switch_key='lab-switch-'+action.token;
        row.existing_id=id;row.legacy_readonly=false;row.takeover=false;row.intent=null;row.terminal_key=undefined;
        value.at_ms=Date.now();
      }
      const result:SessionImportReply={kind:'imported',home,id,intent};
      receipts.set(action.token,{fingerprint,value:result});return result;
    }
  };
}

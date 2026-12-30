import {sessionImport,type AgentFleet,type ImportCatalog} from '@/api';
import {gui} from '@/gen/catalog';

export type ImportSource={catalog:ImportCatalog;fleet:AgentFleet|null;receivedAt:number};

// Older hosts used restore_unsupported even for local-only discoveries.
// A failed refresh may retain a readable snapshot but never a write grant.
function currentRows(catalog:ImportCatalog){
  const sources=new Map(catalog.agents.map(item=>[item.agent,item]));
  return catalog.rows.map(row=>{
    const source=sources.get(row.agent);
    if(source?.status==='failed'){
      const reason=source.authenticated===false?'auth_required':row.execution==='live'?'running_elsewhere':'stale';
      return {...row,reason,intent:null,takeover:false,terminal_key:undefined,switch_key:undefined};
    }
    if(!row.terminal_key&&row.reason==='restore_unsupported'&&source?.create===false&&!source.load&&!source.resume&&!source.fork){
      return {...row,reason:source.cli===false?'runtime_missing':'adapter_unavailable',intent:null,takeover:false};
    }
    return row;
  });
}
/** Every full-catalog reply uses the same timestamp guard, including failed
 * refresh reads and update events. Equal timestamps have no source revision:
 * their order cannot be established, so they retain arrival-order semantics. */
export function receiveImportCatalog(sources:Record<string,ImportSource>,home:string,catalog:ImportCatalog,fleet?:AgentFleet|null):Record<string,ImportSource>{
  const previous=sources[home];
  if(catalog.home!==home||(previous&&catalog.at_ms<previous.catalog.at_ms)||(!previous&&fleet===undefined))return sources;
  return {...sources,[home]:{catalog:{...catalog,rows:currentRows(catalog)},receivedAt:performance.now(),fleet:fleet===undefined?previous?.fleet??null:fleet}};
}

/** Neither the refresh nor the fallback read reached the host. Preserve the
 * reading surface, without renewing any cached action or snapshot timestamp. */
export function disconnectImportAgent(sources:Record<string,ImportSource>,home:string,agent:string){
  const current=sources[home];
  if(!current)return sources;
  const catalog={...current.catalog,agents:current.catalog.agents.map(item=>
    item.agent===agent?{...item,status:'failed'}:item)};
  return {...sources,[home]:{...current,catalog:{...catalog,rows:currentRows(catalog)}}};
}

const refreshing=new Map<string,Promise<ImportCatalog>>();
export async function readImportCatalog(home:string){
  const reply=await sessionImport(home,{kind:'read'});
  if(reply.kind!=='catalog'||reply.value.home!==home)throw new Error(gui.import_source_changed);
  return reply.value;
}
/** Discovery and an open browser share one request per exact home/launch.
 * No source response can leak into another machine's catalog. */
export function refreshImportCatalog(home:string,agent:string):Promise<ImportCatalog>{
  const key=JSON.stringify([home,agent]),held=refreshing.get(key);if(held)return held;
  const request=sessionImport(home,{kind:'refresh',agent}).then(reply=>{
    if(reply.kind!=='catalog'||reply.value.home!==home)throw new Error(gui.import_source_changed);
    window.dispatchEvent(new CustomEvent('agent-catalog:updated',{detail:reply.value}));
    return reply.value;
  }).finally(()=>{if(refreshing.get(key)===request)refreshing.delete(key);});
  refreshing.set(key,request);return request;
}

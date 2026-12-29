import type {AgentFleet,ImportCatalog,ImportRow} from '@/api';
import type {ImportAgent} from '@/gen/bindings/ImportAgent';
import {pathKey} from '@/lib/session-cwd';

export type ImportView='list'|'time'|'map';

// 'stale' describes the discovery snapshot. Only the provider can archive a session.
export const archivedImportRow=(row:ImportRow)=>row.archived===true;
export const workspaceLabel=(cwd:string)=>cwd.split(/[/\\]/).filter(Boolean).at(-1)||cwd;

export const importRowKey=(home:string,row:ImportRow)=>JSON.stringify([home,row.agent,row.native_id]);

// A discovery can replace the history route or the takeover verdict without
// changing the last message. Ignore refreshes of unrelated providers.
export function importPreviewRevision(home:string,row:ImportRow,source:ImportAgent|undefined){
  // Native selection keys already bind the transcript generation. An unrelated
  // registry refresh must not blank the preview or replay the same journal.
  const stamp=source?.source==='native-cli'?null:source?.at_ms;
  return JSON.stringify([importRowKey(home,row),stamp,source?.version,source?.read,
    row.updated_at,row.size_bytes?.toString(),row.message_count?.toString(),row.cwd,row.archived,row.preview,row.terminal_key,row.switch_key,row.intent,row.reason,row.execution,row.takeover,row.existing_id,row.legacy_readonly]);
}

// Match the execution host's FRESH_MS. Wall clocks on different devices can
// disagree, so only add time spent browsing locally to the host's age.
export const importFreshMs=60_000;
export function importSourceExpired(catalog:ImportCatalog,source:ImportAgent,elapsed=0){
  return source.at_ms===null||catalog.at_ms<source.at_ms||
    catalog.at_ms-source.at_ms+elapsed>importFreshMs;
}

/** A negative restore verdict from a legacy snapshot is provisional until the
 * selected agent has answered a fresh capability handshake. Older snapshots
 * may carry a null timestamp, so the caller must not use null as evidence that
 * the verdict is current. */
export function importPreviewRefreshRequired(catalog:ImportCatalog,source:ImportAgent|undefined,row:ImportRow,elapsed=0){
  if(source?.source==='native-cli')return false;
  if(row.reason==='adapter_unavailable'||row.reason==='stale')return true;
  // A current source that explicitly advertises no read capability is a
  // completed negative handshake. Explain it immediately instead of
  // refreshing once for every row click.
  if(source?.read===false&&source.status!=='unasked'&&source.status!=='failed')return false;
  // A restore-negative result from an old catalog is provisional. Once the
  // selected source has completed a current handshake, keep that negative
  // capability instead of refreshing on every row click.
  if(row.reason==='restore_unsupported'){
    if(!source||source.at_ms===null||source.status==='unasked'||source.status==='failed')return true;
    // A local history scan has no negotiated create/load/resume/fork facts.
    // Re-run the handshake before presenting it as a permanent limitation.
    if(source.create===false&&!source.load&&!source.resume&&!source.fork)return true;
    return false;
  }
  return !!source&&importSourceExpired(catalog,source,elapsed);
}

export function importRefreshChoices(catalog:ImportCatalog,fleet:AgentFleet|null,force:boolean){
  const choices=importAgentChoices(catalog,fleet).filter(source=>source.source!=='native-cli');
  if(force)return choices;
  if(!fleet)return [];
  const installed=discoveredImportAgents(fleet);
  // A native store may answer before an installed adapter initializes.
  // Recheck that fallback even when the directory listing itself is recent.
  const unconfirmed=new Set(catalog.rows.filter(row=>row.reason==='adapter_unavailable'||row.reason==='stale'||
    (row.reason==='restore_unsupported'&&catalog.agents.some(agent=>agent.agent===row.agent&&
      agent.create===false&&!agent.load&&!agent.resume&&!agent.fork)))
    .map(row=>row.agent));
  return choices.filter(item=>installed.has(item.agent)&&(
    importSourceExpired(catalog,item)||
    unconfirmed.has(item.agent)
  ));
}

/** Only the execution machine's positive takeover verdict grants a write.
 * Preview capability and legacy saved observations never imply admission.
 * A current adapter handshake is authoritative for reading. Older catalogs
 * often persisted `preview: false` while the adapter was unavailable, which
 * must not downgrade a session after the adapter reports read support again. */
export const canPreviewImport=(row:ImportRow,agent:ImportAgent|undefined)=>{
  const provisional=row.reason==='stale'||row.reason==='restore_unsupported'||row.reason==='adapter_unavailable';
  if(row.preview===true||agent?.read===true&& (row.preview!==false||provisional))return true;
  if(row.preview===false)return false;
  return !!agent?.read;
};
export const managedImportId=(row:ImportRow)=>row.legacy_readonly?null:row.existing_id;

export function importRunning(row:ImportRow){
  return !managedImportId(row)&&(row.execution==='live'||row.reason==='running_elsewhere'||row.reason==='thread_active_writer');
}

// The host can verify a terminal-only route even if the GUI adapter cannot
// load this history. Never infer one from CLI installation or a stale key.
function terminalOnly(row:ImportRow){
  return !!row.terminal_key&&!row.existing_id&&row.execution==='ended'&&row.takeover===false&&
    (row.reason==='restore_unsupported'||row.reason==='adapter_unavailable');
}

export function canRelocateImport(row:ImportRow){
  // Only an execution home can report a confirmed missing directory on a
  // relocatable source. Unavailable and unknown directories do not qualify.
  return row.reason==='directory_missing'&&row.execution==='ended'&&!row.existing_id&&
    !archivedImportRow(row)&&!!row.cwd;
}

export function importAction(row:ImportRow,agent:ImportAgent|undefined){
  if(managedImportId(row))return 'open';
  if(!archivedImportRow(row)&&!importRunning(row)&&agent?.status!=='failed'&&
     (row.takeover===true&&row.intent==='import'&&!row.reason||terminalOnly(row)))return 'import';
  if(canPreviewImport(row,agent))return 'preview';
  return 'unavailable';
}
export type ImportMode='GUI'|'TUI';

export function switchTarget(id:string):ImportMode|undefined{
  if(id.startsWith('observe/'))return 'TUI';
  if(id.startsWith('tui/'))return 'GUI';
}

// The source owns the routes. Native CLI rows use the original apply contract,
// while a second route on an ACP row needs its explicit owner-issued binding.
export function importModes(row:ImportRow,source:ImportAgent|undefined):ImportMode[]{
  if(!source||source.agent!==row.agent||importAction(row,source)!=='import')return [];
  if(source.source==='native-cli'||terminalOnly(row))return ['TUI'];
  return row.terminal_key?['GUI','TUI']:['GUI'];
}

const time=(row:ImportRow)=>{const value=Date.parse(row.updated_at??'');return Number.isFinite(value)?value:-Infinity;};
const latestFirst=(a:ImportRow,b:ImportRow)=>
  time(b)-time(a)||a.agent.localeCompare(b.agent)||a.native_id.localeCompare(b.native_id);
const rowOrder=(a:ImportRow,b:ImportRow)=>Number(!!a.existing_id)-Number(!!b.existing_id)||latestFirst(a,b);
export function importRows(rows:readonly ImportRow[],agent:string,cwd:string,query='',order:'outstanding'|'time'='outstanding'){
  const words=query.trim().toLocaleLowerCase().split(/\s+/).filter(Boolean);
  return rows.filter(row=>(!agent||row.agent===agent)&&(!cwd||pathKey(row.cwd)===pathKey(cwd))&&
    words.every(word=>[row.title,row.cwd].some(text=>text.toLocaleLowerCase().includes(word))))
    .sort(order==='time'?latestFirst:rowOrder);
}
export function importWorkspaces(rows:readonly ImportRow[]){
  const groups=new Map<string,{cwd:string;rows:ImportRow[]}>();
  for(const row of rows){const key=pathKey(row.cwd),group=groups.get(key)??{cwd:row.cwd,rows:[]};group.rows.push(row);groups.set(key,group);}
  for(const group of groups.values())group.rows.sort(rowOrder);
  return [...groups.values()].sort((a,b)=>Number(a.rows.every(row=>!!row.existing_id))-Number(b.rows.every(row=>!!row.existing_id))||
    Math.max(...b.rows.map(time))-Math.max(...a.rows.map(time))||a.cwd.localeCompare(b.cwd));
}

/** Exact inventory/registry IDs qualify installed defaults. Custom registered
 * launches remain visible; human-readable provider names never select routes. */
export function importAgentChoices(catalog:Pick<ImportCatalog,'agents'>,fleet:AgentFleet|null){
  if(!fleet)return catalog.agents;
  const known=new Set(fleet.agents.flatMap(agent=>[agent.id,...agent.registry?[agent.registry]:[]]));
  const installed=discoveredImportAgents(fleet);
  return catalog.agents.filter(agent=>agent.at_ms!==null||installed.has(agent.agent)||!known.has(agent.agent));
}

export function discoveredImportAgents(fleet:AgentFleet){
  return new Set(fleet.agents.filter(agent=>(agent.program&&['native-acp','registry-acp','builtin'].includes(agent.road??''))||
    (agent.config&&agent.capabilities.includes('read')))
    .flatMap(agent=>[agent.id,...agent.registry?[agent.registry]:[]]));
}

import assert from 'node:assert/strict';
import {build} from 'esbuild';
const bundled=await build({entryPoints:['src/lib/session-import.ts'],bundle:true,write:false,format:'esm',platform:'node',logLevel:'silent'});
const {archivedImportRow,importAction,importRunning,importModes,importRows,importWorkspaces,importAgentChoices,discoveredImportAgents,importRefreshChoices,importPreviewRefreshRequired,importPreviewRevision}=await import('data:text/javascript;base64,'+Buffer.from(bundled.outputFiles[0].text).toString('base64'));
const mapBundle=await build({entryPoints:['src/lib/session-map.ts'],bundle:true,write:false,format:'esm',platform:'node',logLevel:'silent'});
const {diskSize,mapLayout}=await import('data:text/javascript;base64,'+Buffer.from(mapBundle.outputFiles[0].text).toString('base64'));
assert(diskSize(0n)<diskSize(1024n)&&diskSize(1024n)<diskSize(3145728n)&&diskSize(3145728n)<diskSize(6442450944n));
assert(diskSize(1n<<56n)<=42,'bound very large sessions so a disk cannot hide its neighbours');
assert(diskSize(0n,.46)>=12&&diskSize(0n,.46)<diskSize(16384n,.46),'compact logos stay readable without flattening the size scale');
const many=Array.from({length:240},(_,i)=>({
 agent:['codex','codex-acp','claude-acp','dsh','other'][i%5],native_id:String(i),title:'same name',
 cwd:i<120?'/a/work':'/b/work',size_bytes:i%9===0?undefined:BigInt(i)*104857600n,
}));
const families=importWorkspaces(many);
// An agent column filters whole workspaces, never individual sessions.
const inventory=importWorkspaces(['codex-acp','claude','native-cli:codex','dsh'].map((agent,i)=>({
 ...many[i],agent,cwd:['/a','/a','/b','/c'][i]
})));
for(const zoom of [1,1.25,1.5]){
 const full=mapLayout(inventory,928,zoom,false);
 const filtered=mapLayout(inventory,928,zoom,false,['Codex']);
 const headers=layout=>layout.regions.map(({name,x,width})=>[name,x,width]);
 assert.deepEqual(headers(filtered),headers(full));
 assert.deepEqual(filtered.outlines.map(o=>o.group.cwd),full.outlines.map(o=>o.group.cwd).filter(cwd=>cwd!=='/c'));
 assert.equal(filtered.regions.flatMap(r=>r.cells).length,3);
 assert.equal(filtered.regions.find(r=>r.name==='Claude').cells.length,1);
 assert.equal(filtered.regions.find(r=>r.name==='DeepSeek Harness').path,'');
 assert.equal(filtered.regions.flatMap(r=>r.nodes).length,zoom===1?0:3);
 assert.equal(mapLayout(inventory,928,zoom,false,['DeepSeek Harness']).outlines.length,1);
 assert.equal(mapLayout(inventory,928,zoom,false,['gone']).outlines.length,3);
}
for(const zoom of [1,1.25,1.5]){
 const subset=mapLayout(inventory,390,zoom,false,['Claude','Codex']);
 assert.deepEqual(subset.outlines.map(item=>item.group.cwd),['/a'],'matches every selected column');
 assert.equal(subset.regions.length,3,'empty columns stay available to adjust the intersection');
 const none=mapLayout(inventory,390,zoom,false,['Claude','DeepSeek Harness']);
 assert.equal(none.outlines.length,0);
 assert.equal(none.regions.length,3);
}
for(const width of [280,390,928]){
 const matrix=mapLayout(families,width,1,false);
 const key=matrix.regions[0].cells[0].key;
 const expanded=mapLayout(families,width,1,false,[],key);
 assert.equal(expanded.matrix,true);
 assert.deepEqual(expanded.regions.map(r=>r.cells.length),matrix.regions.map(r=>r.cells.length));
 assert.equal(expanded.expansion.cell.key,key);
 assert.equal(expanded.regions.flatMap(r=>r.nodes).length,expanded.expansion.cell.rows.length);
 assert(expanded.expansion.region.nodes.every(n=>n.cell.key===key&&n.x>=n.width/2&&n.x+n.width/2<=width+1&&n.y+n.height/2<=expanded.expansion.height));
 assert.equal(expanded.outlines[1].y,matrix.outlines[1].y+expanded.expansion.height);
 assert.equal(mapLayout(families,width,1.25,false,[],key).expansion,undefined);
}
for(const zoom of [1.15,1.25,1.5]){
 const sparse=mapLayout([families[0],{cwd:'/empty',rows:[{...many[2],cwd:'/empty'}]},families[1]],928,zoom,false);
 assert.equal(sparse.regions.find(r=>r.name==='Codex').path.split('M').length-1,2,'an empty cell breaks the agent contour');
 assert.equal(sparse.regions.find(r=>r.name==='Claude').path.split('M').length-1,1,'adjacent workspaces share a continuous contour');
}
for(const width of [280,350,452,540,600,760,928])for(const zoom of [.5,1,1.15,1.25,1.34,1.5,2.5])for(const focus of [false,true]){
 const groups=focus?families.slice(0,1):families;
 const layout=mapLayout(groups,width,zoom,focus);
 assert.equal(layout.outlines.length,focus?0:groups.length);
 assert.equal(layout.regions.length,4,'one hyperedge per agent, including native and ACP variants');
 const nodes=layout.regions.flatMap(r=>r.nodes);
 const cells=layout.regions.flatMap(r=>r.cells);
 assert.equal(new Set(cells.map(cell=>cell.key)).size,groups.length*4);
 assert.deepEqual(new Set(cells.flatMap(c=>c.rows)),new Set(groups.flatMap(g=>g.rows)));
 assert.equal(layout.matrix,!focus&&zoom<=1);
 if(layout.matrix){
  assert.equal(nodes.length,0,'matrix renders only aggregates');
  assert(layout.regions.every(region=>!region.path),'count overview skips agent contours');
  assert.equal(layout.width,width);
  assert.equal(layout.regions[0].cells[0].rows.length,48);
  continue;
 }
 assert.deepEqual(new Set(nodes.map(n=>n.row)),new Set(groups.flatMap(g=>g.rows)),'full identities survive duplicate folder and session titles');
 assert.equal(nodes.length,focus?120:240);
 for(const region of layout.regions){
  assert.match(region.path,/^M.*Z$/);
  assert.doesNotMatch(region.path,/NaN|Infinity/);
  assert.deepEqual(region.nodes.map(n=>n.row),region.cells.flatMap(c=>c.rows),'packing preserves recent order per source');
  for(const n of region.nodes){
   assert(n.size<=n.width&&n.size<=n.height,'the painted disk fits its own hit box');
   assert(n.x-n.width/2>=region.x-.001&&n.x+n.width/2<=region.x+region.width+.001,'keep hits inside their agent column');
   assert(n.x-n.size/2>=region.x&&n.x+n.size/2<=region.x+region.width);
   const group=layout.outlines.find(o=>o.group.cwd===n.row.cwd);
   if(!focus)assert(group&&n.y-n.size/2>=group.y&&n.y+n.size/2<=group.y+group.height);
  }
 }
 for(const [i,a] of nodes.entries())for(let j=0;j<i;j++){
  const b=nodes[j];
  assert(Math.abs(a.x-b.x)>=(a.width+b.width)/2-.001||Math.abs(a.y-b.y)>=(a.height+b.height)/2-.001,'node hit boxes do not overlap');
 }
}
const row={agent:'codex-acp',native_id:'full/id',title:'Title',cwd:'/a/project',updated_at:null,intent:null,reason:null};
const agent={agent:'codex-acp',read:true};
const archivedControl={...row,archived:true,intent:'import',takeover:true,terminal_key:'old'};
assert.equal(importAction(archivedControl,agent),'preview','archive stays read-only even with stale control fields');
assert.deepEqual(importModes(archivedControl,agent),[]);
const cliOnly={...row,agent:agent.agent,execution:'ended',intent:null,takeover:false,terminal_key:'verified',reason:'restore_unsupported'};
assert.deepEqual(importModes(cliOnly,agent),['TUI'],'a verified TUI route is independent of GUI recovery');
assert.deepEqual(importModes({...cliOnly,reason:'adapter_unavailable'},agent),['TUI']);
for(const reason of ['stale','owner_unknown','identity_conflict','auth_required','directory_missing']){
  assert.deepEqual(importModes({...cliOnly,reason,takeover:true,intent:'import'},agent),[],'a refusal supersedes cached routes');
}
for(const change of [{terminal_key:null},{execution:'unknown'},{execution:'live'},{existing_id:'observe/id'},{reason:'identity_conflict'},{reason:'stale'},{reason:'auth_required'},{archived:true}]){
  assert.deepEqual(importModes({...cliOnly,...change},agent),[],'no alternate route for '+JSON.stringify(change));
}
for(const reason of ['stale','owner_unknown','running_elsewhere',null]){
  assert.equal(archivedImportRow({...row,reason}),false,'unknown archive status remains visible');
  assert.equal(archivedImportRow({...row,reason,archived:false}),false,'a stale catalog is not an archive');
  assert.equal(archivedImportRow({...row,reason,archived:true}),true,'explicit archive status survives refresh');
}
assert.equal(importAction({...row,intent:'import',takeover:true},agent),'import','a resumable history does not silently become read-only');
assert.equal(importAction({...row,intent:'fork',execution:'live'},agent),'preview','watch an external writer; never silently fork it');
assert.equal(importAction({...row,intent:'import',execution:'live'},agent),'preview','positive writer evidence wins over a conflicting old intent');
assert.equal(importAction({...row,existing_id:'observe/already'},agent),'open','existing full identity opens without a duplicate admission');
assert.equal(importRunning({...row,existing_id:'observe/already',execution:'live'}),false,'a managed writer is not an external host');
assert.equal(importRunning({...row,execution:'live'}),true,'an external writer still blocks import');
assert.equal(importAction(row,agent),'preview','unknown owner is preview-only');
assert.equal(importAction({...row,intent:'import'},agent),'preview','old hosts without a takeover verdict cannot grant control');
assert.equal(importAction({...row,existing_id:'observe/legacy',legacy_readonly:true,takeover:true,intent:'import'},agent),'import','eligible legacy observations can upgrade in place');
assert.equal(importAction({...row,preview:false},agent),'unavailable','an explicit current negative capability remains unavailable');
assert.equal(importAction({...row,preview:false,reason:'stale'},agent),'preview','a fresh adapter read capability upgrades a stale negative snapshot');
assert.equal(importAction(row,{...agent,read:false}),'unavailable');
const rows=[{...row,native_id:'old',updated_at:'2026-11-01T00:00:00Z'},{...row,native_id:'new',cwd:'/b/project',updated_at:'2026-12-01T00:00:00Z'},row];
assert.deepEqual(importRows(rows,'','').map(r=>r.native_id),['new','old','full/id']);
assert.equal(importRows(rows,'','/a/project').length,2);
assert.deepEqual(importRows(rows,'codex-acp','','/b').map(r=>r.native_id),['new']);
assert.equal(importWorkspaces(rows).length,2,'identical directory basenames stay separate full paths');
assert.equal(importWorkspaces(rows)[0].cwd,'/b/project','workspaces sort by their latest session');
assert.equal(importWorkspaces([{...row,cwd:'/a/project/'},{...row,cwd:'/a/project'}]).length,1,'workspace identity uses the shared path rules');
const mixed=[
 {...row,native_id:'done-newest',cwd:'/done',updated_at:'2026-12-09T00:00:00Z',existing_id:'gui/old'},
 {...row,native_id:'mixed-done',cwd:'/mixed',updated_at:'2026-12-08T00:00:00Z',existing_id:'observe/old'},
 {...row,native_id:'mixed-new',cwd:'/mixed',updated_at:'2026-11-01T00:00:00Z'},
 {...row,native_id:'other-new',cwd:'/other',updated_at:'2026-12-01T00:00:00Z'},
];
assert.deepEqual(importRows(mixed,'','').map(r=>r.native_id),['other-new','mixed-new','done-newest','mixed-done'],'not imported precedes imported, with recency retained in each tier');
const timed=[...mixed,{...row,native_id:'unknown-time',updated_at:'bad'},
 {...row,native_id:'archived',updated_at:'2026-12-10T00:00:00Z',archived:true}];
assert.deepEqual(importRows(timed,'','','','time').map(r=>r.native_id),
 ['archived','done-newest','mixed-done','other-new','mixed-new','unknown-time'],
 'time view puts the latest session first across all workspaces, irrespective of import or archive state');
const grouped=importWorkspaces(mixed);assert.deepEqual(grouped.map(g=>g.cwd),['/mixed','/other','/done'],'fully imported workspaces follow groups with outstanding sessions');
assert.deepEqual(grouped[0].rows.map(r=>r.native_id),['mixed-new','mixed-done'],'each workspace also puts outstanding sessions first');
assert.equal(mixed[0].native_id,'done-newest','ordering does not mutate the source catalog');
assert.equal(importRows([{...row,cwd:'C:\\Work\\Project'}],'','c:/work/project/').length,1,'Windows workspace identity follows the source path, not the viewer OS');
const choices=importAgentChoices({agents:[{agent:'codex-acp',at_ms:null},{agent:'claude-acp',at_ms:null},{agent:'custom',at_ms:null}]},
 {agents:[{id:'codex',registry:'codex-acp',program:'/bin/codex',road:'registry-acp'},{id:'claude',registry:'claude-acp',program:null,road:null}]});
assert.deepEqual(choices.map(a=>a.agent),['codex-acp','custom'],'uninstalled defaults are not confused with installed/custom sources');
const builtinFleet={agents:[{id:'codex',registry:'codex-acp',program:'C:\\Users\\admin\\codex.exe',road:'builtin'}]};
assert(discoveredImportAgents(builtinFleet).has('codex-acp'),'installed built-in providers are still identified even without a package runner');
assert.deepEqual(importAgentChoices({agents:[{agent:'codex-acp',at_ms:null}]},builtinFleet).map(a=>a.agent),['codex-acp']);
const desktopFleet={agents:[{id:'codex',registry:'codex-acp',program:null,config:'C:\\Users\\admin\\.codex',road:null,capabilities:['list','read']},{id:'dsh',registry:null,program:null,config:'C:\\Users\\admin\\.dsh',road:null,capabilities:['list','read']}]};
assert.deepEqual([...discoveredImportAgents(desktopFleet)],['codex','codex-acp','dsh'],'shared desktop stores qualify independently of CLI installation');
assert.deepEqual(importAgentChoices({agents:[{agent:'codex-acp',at_ms:null},{agent:'dsh',at_ms:null}]},desktopFleet).map(source=>source.agent),['codex-acp','dsh']);
const remote={at_ms:100_000,agents:[{agent:'codex-acp',at_ms:45_000,create:true}],rows:[{...row,reason:'restore_unsupported'}]};
assert.deepEqual(importRefreshChoices(remote,builtinFleet,false),[],'negotiated negative stays valid despite wall clock skew');
assert.deepEqual(importRefreshChoices({...remote,at_ms:105_001},builtinFleet,false),remote.agents,'freshness uses the execution clock');
assert.equal(importPreviewRefreshRequired({at_ms:105_001,agents:[],rows:[]},{...remote.agents[0],at_ms:null},{...row,reason:'restore_unsupported'}),true,'a null legacy capability timestamp still requires a fresh handshake');
assert.equal(importPreviewRefreshRequired({at_ms:105_001,agents:[],rows:[]},{...remote.agents[0],at_ms:105_001},{...row,reason:'owner_unknown'}),false,'a current positive capability does not refresh on every preview');
const fallback={...remote,agents:[{...remote.agents[0],create:false}],rows:[{...row,reason:'adapter_unavailable'}]};
assert.deepEqual(importRefreshChoices(fallback,builtinFleet,false),fallback.agents,'recent native discovery still needs a capability check');
const stale={...remote,agents:[{...remote.agents[0],at_ms:100_000}],rows:[{...row,reason:'stale'}]};
assert.deepEqual(importRefreshChoices(stale,builtinFleet,false),stale.agents,'legacy stale rows trigger a capability refresh');
assert.equal(importPreviewRefreshRequired(stale,stale.agents[0],{...row,reason:'restore_unsupported'}),false,'a current restore-negative capability stays stable');
const confirmedNegative={...remote,agents:[{...remote.agents[0],create:true,load:false,resume:false,fork:false}],rows:[{...row,reason:'restore_unsupported'}]};
assert.equal(importPreviewRefreshRequired(confirmedNegative,confirmedNegative.agents[0],confirmedNegative.rows[0]),false,'a current negotiated negative stays stable');
console.log('Session import: source identity, read/control routing, recent order, exact workspace groups and installed agent choices passed');

// Exercise the real discovery transport owner. Two UI consumers must not
// launch two listing adapters; another machine remains an independent source.
const requests=[],events=[];
globalThis.window={dispatchEvent:event=>events.push(event.detail)};
globalThis.__importRequest=(home,action)=>new Promise((resolve,reject)=>requests.push({home,action,resolve,reject}));
const transport=await build({entryPoints:['src/lib/session-import-source.ts'],bundle:true,write:false,format:'esm',platform:'node',logLevel:'silent',plugins:[{name:'isolated-import-transport',setup(build){
 build.onResolve({filter:/^@\/api$/},()=>({path:'api',namespace:'fixture'}));
 build.onResolve({filter:/^@\/gen\/catalog$/},()=>({path:'words',namespace:'fixture'}));
 build.onLoad({filter:/.*/,namespace:'fixture'},args=>({contents:args.path==='api'?'export const sessionImport=(home,action)=>globalThis.__importRequest(home,action);':'export const gui={import_source_changed:"source changed"};',loader:'js'}));
}}]});
const {refreshImportCatalog,readImportCatalog,receiveImportCatalog}=await import('data:text/javascript;base64,'+Buffer.from(transport.outputFiles[0].text).toString('base64'));
const nativeOnly={...agent,status:'sessions',at_ms:10,history:true,create:false,load:false,resume:false,fork:false};
const terminalSource={...nativeOnly,agent:'native-cli:pi',source:'native-cli',resume:true,read:true,cli:true};
const terminalRow={...row,agent:terminalSource.agent,native_id:'s:generation',intent:'import',preview:true,takeover:true};
const terminalCatalog={home:'A',at_ms:10,agents:[terminalSource],rows:[terminalRow]};
assert.deepEqual(importRefreshChoices(terminalCatalog,builtinFleet,true),[],'terminal histories never start an ACP handshake');
assert.equal(importPreviewRefreshRequired(terminalCatalog,terminalSource,terminalRow,999999),false);
assert.equal(importAction(terminalRow,terminalSource),'import');
assert.equal(importAction({...terminalRow,intent:null,takeover:false},terminalSource),'preview');
assert.equal(importPreviewRevision('A',terminalRow,terminalSource),importPreviewRevision('A',terminalRow,{...terminalSource,at_ms:111}));
assert.notEqual(importPreviewRevision('A',terminalRow,terminalSource),importPreviewRevision('A',{...terminalRow,native_id:'s:next'},terminalSource));
assert.notEqual(importPreviewRevision('A',row,agent),importPreviewRevision('A',{...row,size_bytes:98765n},agent),'a growing history invalidates a cached excerpt even without a new timestamp');
const custom={...agent,agent:'custom',status:'failed',at_ms:10,source:'custom',version:'2.0',authenticated:false,load:true};
const snapshot={home:'A',at_ms:10,agents:[nativeOnly,custom],rows:[
  {...row,reason:'restore_unsupported'},
  {...row,agent:'custom',takeover:true,intent:'import',terminal_key:'cached',switch_key:'cached-switch'},
]};
const current=receiveImportCatalog({},'A',snapshot,null).A.catalog;
assert.deepEqual(current.agents,[nativeOnly,custom]);
assert.equal(current.rows[0].reason,'adapter_unavailable');
assert.equal(current.rows[1].reason,'auth_required');
assert.equal(current.rows[1].terminal_key,undefined);
assert.equal(current.rows[1].switch_key,undefined);
assert.equal(importAction(current.rows[1],custom),'preview','a readable failed source cannot grant takeover');
const first=refreshImportCatalog('A','opaque'),joined=refreshImportCatalog('A','opaque'),other=refreshImportCatalog('B','opaque');
assert.equal(first,joined);assert.equal(requests.length,2);
requests[0].resolve({kind:'catalog',value:{home:'A',rows:[]}});requests[1].resolve({kind:'catalog',value:{home:'B',rows:[]}});
await Promise.all([first,other]);assert.deepEqual(events.map(event=>event.home),['A','B']);
const bad=refreshImportCatalog('A','opaque');requests[2].resolve({kind:'catalog',value:{home:'B',rows:[]}});await assert.rejects(bad,/source changed/);assert.equal(events.length,2);
const retry=readImportCatalog('A');requests[3].reject(new Error('offline'));await assert.rejects(retry,/offline/);
console.log('Session import transport: per-source coalescing, identity validation, publication and failed-read feedback passed');

// A list excerpt follows public message boundaries; a later tool or thought
// must not become the subtitle, and a second user message replaces the first.
const previewModule=await build({entryPoints:['src/lib/session-import-preview.ts'],bundle:true,write:false,format:'esm',platform:'node',logLevel:'silent',plugins:[{name:'preview-transport',setup(build){
 build.onResolve({filter:/^@\/api$/},()=>({path:'preview-api',namespace:'preview-test'}));
 build.onResolve({filter:/^@\/gen\/catalog$/},()=>({path:'preview-words',namespace:'preview-test'}));
 build.onLoad({filter:/.*/,namespace:'preview-test'},args=>({contents:args.path==='preview-words'?'export const gui={import_source_changed:"source changed"};':`export const sessionImport=(home,action)=>globalThis.__previewRequest(home,action);export const beginHistoryRequest=()=>{};export const cancelHistoryRequest=()=>{};export const fetchHistoryPage=(...args)=>globalThis.__excerptPage(...args);export const fetchHistoryRecord=()=>{};export const fetchSessionContent=()=>({kind:'available',binding:'local'});`,loader:'js'}));
}}]});
const {latestImportMessage,openImportPreview,readImportMessage}=await import('data:text/javascript;base64,'+Buffer.from(previewModule.outputFiles[0].text).toString('base64'));
const note=(kind,text,start=false)=>({starts_message:start,frame:{kind:'note',update:{update:{sessionUpdate:kind,content:{type:'text',text}}}}});
const status=note('agent_message_chunk','Checking career fields',true);
const receipt='::browser-complete{title="Prepared OpenReview sign in"}';
const reply=note('agent_message_chunk','Public reply',true);
assert.equal(latestImportMessage([reply,note('agent_message_chunk',receipt,true)]),'Public reply');
const byId=(text,id)=>{const entry=note('agent_message_chunk',text);entry.frame.update.update.messageId=id;return entry;};
assert.equal(latestImportMessage([byId('Public reply','one'),byId(receipt,'two')]),'Public reply');
assert.equal(latestImportMessage([reply,note('agent_message_chunk',receipt.slice(0,15),true),note('agent_message_chunk',receipt.slice(15))]),'Public reply');
assert.equal(latestImportMessage([reply,note('user_message_chunk',receipt,true)]),receipt);
assert.equal(latestImportMessage([reply,note('agent_message_chunk','Opening '+'x'.repeat(1024)+receipt,true)]),'Opening '+'x'.repeat(504),'long messages retain the beginning, never an activity-like suffix');
assert.equal(latestImportMessage([reply,note('agent_message_chunk','::browser-complete{title="'+'a'.repeat(1024)+'"}',true)]),'Public reply');
status.frame.update.update.content._meta={'io.khor.message':{kind:'reasoning_summary'}};
assert.equal(latestImportMessage([note('agent_message_chunk','Public reply',true),status]),'Public reply');
assert.equal(latestImportMessage([note('user_message_chunk','first',true),note('agent_message_chunk','Latest ',true),note('agent_message_chunk','message'),note('agent_thought_chunk','private thought'),note('tool_call_update','tool output')]),'Latest message');
assert.equal(latestImportMessage([note('user_message_chunk','first',true),note('user_message_chunk','second\nmessage',true)]),'second message');
const previewCalls=[];globalThis.__previewRequest=async(home,action)=>{previewCalls.push({home,action});return {kind:'previewed',home,id:'observe/exact',locator:'source-bound'};};
assert.equal((await openImportPreview('source-machine',row)).locator,'source-bound');
assert.deepEqual(previewCalls,[{home:'source-machine',action:{kind:'preview',agent:'codex-acp',native_id:'full/id'}}]);
globalThis.__previewRequest=async()=>({kind:'previewed',home:'different-machine',id:'observe/exact',locator:'wrong-source'});
await assert.rejects(openImportPreview('source-machine',row),/source changed/);

for (const marker of ['[Request interrupted by user]','[Request interrupted by user for tool use]','[external_agent_tool_call: Bash]\ncommand: ls\n[/external_agent_tool_call]','[external_agent_tool_result: error]\noutput\n[/external_agent_tool_result]','[external_agent_tool_result]\noutput\n[/external_agent_tool_result]']){
 assert.equal(latestImportMessage([reply,note('user_message_chunk',marker,true)]),'Public reply');
}
assert.equal(latestImportMessage([note('agent_message_chunk','Done.\n\n| header | other |\n|---|---|',true)]),'Done.');
assert.equal(latestImportMessage([note('agent_message_chunk','Done.\n[external_agent_tool_result: error] tool output',true)]),'Done.');
const messagePage=async pages=>{
 const cursors=[];
 globalThis.__excerptPage=async(_id,_binding,_request,cursor,newer,summary)=>{
  cursors.push(cursor);
  assert.equal(newer,false);
  assert.equal(summary,true);
  return {entries:[],encoded_bytes:200,older:'older-'+cursors.length,...pages[cursors.length-1]};
 };
 const text=await readImportMessage({id:'observe/exact',locator:'source-bound'},new AbortController().signal);
 return [text,cursors];
};
const formatted=note('agent_message_chunk','**已完成** [项目](https://example.org) 中的 `test()`。',true);
assert.deepEqual(await messagePage([{entries:[note('tool_call_update','output')]},{entries:[formatted]}]),['已完成 项目 中的 test()。',[null,'older-1']]);
assert.deepEqual(await messagePage([{entries:[reply]}]),['Public reply',[null]]);
assert.deepEqual(await messagePage([]),['',[null,'older-1','older-2']],'tool-only histories have a fixed lookup limit');
assert.deepEqual(await messagePage([{encoded_bytes:128*1024}]),['',[null]]);
assert.deepEqual(await messagePage([{older:null}]),['',[null]]);
assert.deepEqual(await messagePage([{}, {reset:true,entries:[reply]}]),['',[null,'older-1']]);
delete globalThis.__excerptPage;
console.log('Session import excerpts, public message boundaries, bounded lookback and source identity passed');

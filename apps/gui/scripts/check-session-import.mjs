import assert from 'node:assert/strict';
import {build} from 'esbuild';
const bundled=await build({entryPoints:['src/lib/session-import.ts'],bundle:true,write:false,format:'esm',platform:'node',logLevel:'silent'});
const {importAction,importRows,importWorkspaces,importAgentChoices,discoveredImportAgents,importRefreshChoices,importPreviewRefreshRequired}=await import('data:text/javascript;base64,'+Buffer.from(bundled.outputFiles[0].text).toString('base64'));
const row={agent:'codex-acp',native_id:'full/id',title:'Title',cwd:'/a/project',updated_at:null,intent:null,reason:null};
const agent={agent:'codex-acp',read:true};
assert.equal(importAction({...row,intent:'import',takeover:true},agent),'import','a resumable history does not silently become read-only');
assert.equal(importAction({...row,intent:'fork',execution:'live'},agent),'preview','watch an external writer; never silently fork it');
assert.equal(importAction({...row,intent:'import',execution:'live'},agent),'preview','positive writer evidence wins over a conflicting old intent');
assert.equal(importAction({...row,existing_id:'observe/already'},agent),'open','existing full identity opens without a duplicate admission');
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
const custom={...agent,agent:'custom',status:'failed',at_ms:10,source:'custom',version:'2.0',authenticated:false,load:true};
const snapshot={home:'A',at_ms:10,agents:[nativeOnly,custom],rows:[
  {...row,reason:'restore_unsupported'},
  {...row,agent:'custom',takeover:true,intent:'import'},
]};
const current=receiveImportCatalog({},'A',snapshot,null).A.catalog;
assert.deepEqual(current.agents,[nativeOnly,custom]);
assert.equal(current.rows[0].reason,'adapter_unavailable');
assert.equal(current.rows[1].reason,'auth_required');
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
 build.onLoad({filter:/.*/,namespace:'preview-test'},args=>({contents:args.path==='preview-words'?'export const gui={import_source_changed:"source changed"};':`export const sessionImport=(home,action)=>globalThis.__previewRequest(home,action);export const beginHistoryRequest=()=>{};export const cancelHistoryRequest=()=>{};export const fetchHistoryPage=()=>{};export const fetchHistoryRecord=()=>{};export const fetchSessionContent=()=>{};`,loader:'js'}));
}}]});
const {latestImportMessage,openImportPreview}=await import('data:text/javascript;base64,'+Buffer.from(previewModule.outputFiles[0].text).toString('base64'));
const note=(kind,text,start=false)=>({starts_message:start,frame:{kind:'note',update:{update:{sessionUpdate:kind,content:{type:'text',text}}}}});
const status=note('agent_message_chunk','Checking career fields',true);
const receipt='::browser-complete{title="Prepared OpenReview sign in"}';
const reply=note('agent_message_chunk','Public reply',true);
assert.equal(latestImportMessage([reply,note('agent_message_chunk',receipt,true)]),'Public reply');
const byId=(text,id)=>{const entry=note('agent_message_chunk',text);entry.frame.update.update.messageId=id;return entry;};
assert.equal(latestImportMessage([byId('Public reply','one'),byId(receipt,'two')]),'Public reply');
assert.equal(latestImportMessage([reply,note('agent_message_chunk',receipt.slice(0,15),true),note('agent_message_chunk',receipt.slice(15))]),'Public reply');
assert.equal(latestImportMessage([reply,note('user_message_chunk',receipt,true)]),receipt);
assert.equal(latestImportMessage([reply,note('agent_message_chunk','x'.repeat(1024)+receipt,true)]),'x'.repeat(512-receipt.length)+receipt);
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
console.log('Session import excerpts: public latest-message boundaries and non-publishing source identity passed');

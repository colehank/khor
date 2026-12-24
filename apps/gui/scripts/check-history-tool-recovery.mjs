// Real production effect body with deterministic hook/timer/transport seams.
import {readFileSync} from 'node:fs';
import {stripTypeScriptTypes} from 'node:module';
import assert from 'node:assert/strict';
const read=p=>readFileSync('src/'+p,'utf8');
const helpers=read('lib/history-tools.ts').split('\n').filter(s=>/^export (const toolPosition|function toolReferences)/.test(s)).join('\n');
const retry=read('lib/history-read-retry.ts');
const hook=read('hooks/use-history-tools.ts').replace(/^import .*$/gm,'');
const js=stripTypeScriptTypes((helpers+'\n'+retry+'\n'+hook).replace(/^export /gm,''));
{
 const represented=Function(js+'\nreturn representedRecords;')();
 const position={start:1,end:10,item:0},ref={start:20,end:30,item:null};
 const visible={summary:{position}},other={summary:{position:{start:11,end:18,item:0}}};
 const test=async(tools,handled=[ref],more=false)=>{
  const source={activity:async()=>({read:{state:'ready',handled,more},tools})};
  return [...(await represented(source,'snapshot',[ref],new Map([['call',visible]]),new AbortController().signal)).keys()];
 };
 assert.deepEqual(await test([visible]),['20:30:record']);
 assert.deepEqual(await test([other]),[],'a result for an off-page call remains accessible');
 assert.deepEqual(await test([visible],[]),[],'mixed and damaged records are never inferred from adjacency');
 assert.deepEqual(await test([visible],[ref],true),[],'incomplete proof');
}
// A multi-page result is returned in overlapping slices. The index certifies
// the complete source range, including portions that have not arrived yet.
{
 const {HISTORY_CACHE_LIMITS,historyRecordHidden}=await import('../src/lib/history-window.ts');
 const ranges=read('hooks/use-history-tool-ranges.ts').replace(/^import .*$/gm,'');
 const body=stripTypeScriptTypes((helpers+'\n'+ranges).replace(/^export /gm,''));
 const make=Function('useState','useMemo','useEffect','useHistoryForeground','historyApi','HISTORY_CACHE_LIMITS','historyRecordHidden',body+';return useHistoryToolRanges;');
 const range={start:100,end:500,item:0};
 const tool={summary:{id:'call',position:{start:40,end:100,item:0},selected:range}};
 let state,reads=0,cleanup,done;
 const api=()=>({activity:async()=>{reads++;return {read:{state:'ready',handled:[range],more:false},tools:[tool]}},dispose(){done.resolve()}});
 const hook=make(initial=>[state??initial,next=>{state=next}],fn=>fn(),effect=>{cleanup=effect()},()=>true,api,HISTORY_CACHE_LIMITS,historyRecordHidden);
 const slice=(start,end)=>({start,end,item:null,cursor:'page-'+start,missing_start:start>100,missing_end:end<500});
 const render=(references,epoch=1)=>{
  cleanup?.();
  done=Promise.withResolvers();
  return hook('reader','binding',epoch,{entries:[],references},'same-snapshot',600);
 };
 render([slice(400,500)]);await done.promise;
 const full=render([slice(100,250),slice(250,400),slice(400,500)]);
 assert.deepEqual(full?.references,[],'Paging through a known result must never temporarily unfold the turn');
 assert.deepEqual(full.entries.map(entry=>entry.key),['100:0'],'Repeated slices count once');
 assert.equal(reads,1,'No redundant index requests for the same physical result');
 assert.equal(render([slice(90,200)]),null,'A neighbouring record cannot inherit the proof');
 assert.equal(render([slice(400,500)],2),null,'A replaced reader must verify its own snapshot');
 cleanup?.();
}
const load=new Function('useState','useMemo','useEffect','useHistoryForeground','historyApi','window',js+'\nreturn useHistoryTools;');
// Paging into the same snapshot should not briefly expand a completed turn
// while the metadata for an unrelated older call is still in flight.
{
 const cells=[];
 let slot=0,run=true,done=Promise.withResolvers(),ranges=0;
 const ref={start:50,end:70,item:null},call={start:25,end:35,item:0},older={start:5,end:15,item:0};
 const source={activity:async(_snapshot,query)=>{
  if(query.kind==='ranges')ranges++;
  const calls=query.kind==='ranges'?[call]:query.positions;
  return {read:{state:'ready',more:false,handled:[ref]},tools:calls.map(position=>({summary:{position,selected:position}}))};
 },dispose(){done.resolve()}};
 const useTools=load(initial=>{
  const index=slot++;
  if(!(index in cells))cells[index]=initial;
  return [cells[index],next=>{cells[index]=next}];
 },fn=>fn(),fn=>{if(run)fn()},()=>true,()=>source,{});
 const render=(calls,snapshot='snapshot',epoch=1)=>{
  slot=0;
  return useTools('fixture','binding',snapshot,epoch,calls.map(record=>({who:'tool',historyRecords:[{record}]})),100,[ref]);
 };
 render([call]);await done.promise;run=false;
 assert(render([call]).covered.has(ref));
 assert(render([older,call]).covered.has(ref),'prepending another call must not unfold an already represented record');
 assert(!render([older]).covered.has(ref),'an evicted owner cannot hide its result');
 assert(!render([call],'snapshot',2).covered.has(ref),'a replacement cannot inherit a proof');
 done=Promise.withResolvers();run=true;
 render([older,call]);await done.promise;
 assert.equal(ranges,1,'same-snapshot paging only needs to classify new ranges');
}
const cells=[];let slot=0,cleanup,attempts=0,mount=true,done=Promise.withResolvers();
const recovery=[];
const source={activity:async(_snapshot,query)=>{
 attempts++;
 if(attempts<=3)throw Error('document transfer state busy');
 return {read:{state:'ready'},tools:[{summary:{selected:query.positions[0],group:{count:7,latest:{title:'fixture'}}}}]};
},dispose(){done.resolve()}};
const hookCall=load(initial=>{const i=slot++;if(!(i in cells))cells[i]=initial;return[cells[i],next=>{cells[i]=typeof next==='function'?next(cells[i]):next}]},f=>f(),f=>{if(mount)cleanup=f()},()=>true,()=>source,
 {setTimeout(fn,delay){if(delay<5000)queueMicrotask(fn);else recovery.push({fn,delay});return recovery.length},clearTimeout(){}});
const render=()=>{slot=0;return hookCall('fixture','binding','snapshot',0,[{who:'tool',historyRecords:[{record:{start:25,end:70}}]}],100)};
assert.equal(render().pending,true,'do not present the first loaded page as a count while metadata is pending');
await done.promise;mount=false;
assert.equal(render().pending,false,'after retries the explicit partial count is useful');
assert.equal(attempts,3);assert.equal(render().unavailable,true,'exhausted source explicitly permits a labelled loaded-range fallback');
assert.equal(recovery.length,1);assert.equal(recovery[0].delay,5000);
recovery[0].fn();cleanup();done=Promise.withResolvers();mount=true;
render();await done.promise;mount=false;
assert.equal(attempts,4,'recovery makes one foreground read rather than another immediate retry burst');
const state=render();assert.equal(state.pending,false);assert.equal(state.unavailable,false);assert.equal(state.tools.get('25:70:0').summary.group.count,7);cleanup();
console.log('PASS tool summaries: three transient failures become partial state, one bounded automatic recovery restores count and latest');

// Exercise the production record-loading effect. Optional tool indexes must
// not make a readable original message fail, while authority stays terminal.
{
 const component=read('components/history/HistoryRecordContent.tsx');
 const start=component.indexOf('  const lease=acquireHistoryRecordMedia(');
 const end=component.indexOf('  void lease.promise.then',start);
 assert(start>=0&&end>start);
 const effect=stripTypeScriptTypes(component.slice(start,end));
 const execute=Function('context',`
  const {source,reference,stop,admitHistoryRecord,readHistoryWithRetry,historyReadAuthorityChanged,toolPosition,
    presentHistoryRecord,summaryTool,emptyRecords,setItems,setError,historyRecordFailure}=context;
  const key='fixture',id='session',binding='binding',historyApi=()=>source;
  const acquireHistoryRecordMedia=(_key,load)=>({promise:load(stop.signal)});
  const transcriptBody=items=>items.filter(item=>item.semantic!=='reasoning_summary');
  ${effect}
  return lease.promise.then(setItems).catch(error=>setError(historyRecordFailure(error)));
 `);
 const policy=Function(stripTypeScriptTypes(retry.replace(/^export /gm,''))+'\nreturn {readHistoryWithRetry,historyReadAuthorityChanged};')();
 const reference={cursor:'fixture-record',start:0,end:100,item:null};
 for(const failure of [Error('index unavailable'),Object.assign(Error('permission denied'),{status:403}),Object.assign(Error('changed'),{name:'BackendReadChanged'})]){
  let displayed,fault,bodyReads=0,disposed=0,left=0,indexed=0;
  const authority=policy.historyReadAuthorityChanged(failure);
  const value=[{who:'tool',id:'fixture-tool',sourceRecords:[reference]}];
  await execute({
   ...policy,reference,stop:new AbortController(),
   source:{activity:async()=>{indexed++;throw failure;},dispose(){disposed++;}},
   admitHistoryRecord:async()=>()=>{left++;},toolPosition:ref=>ref,
   presentHistoryRecord:async()=>{bodyReads++;return value;},summaryTool:()=>{throw Error('unexpected summary');},
   emptyRecords:{remember(){}},setItems:items=>{displayed=items;},
   setError:error=>{fault=error;},historyRecordFailure:error=>error,
  });
  assert.equal(bodyReads,authority?0:1);
  assert.deepEqual(displayed,authority?undefined:value,'optional metadata failure leaves original content readable');
  assert.equal(fault,authority?failure:undefined);
  assert.equal(indexed,authority?1:2,'both optional lookups have a body fallback');
  assert.equal(disposed,1);assert.equal(left,1);
 }
 console.log('PASS record content: optional index fallback, terminal authority failures and admission cleanup');
}

// A scroll commit must not invalidate the transcript just because either
// hook had no new metadata. Exercise the projection used by ChatView.
const recordHook=stripTypeScriptTypes(read('hooks/use-record-tools.ts').replace(/^import .*$/gm,'').replace(/^export /gm,''));
const chat=read('views/ChatView.tsx');
const project=chat.slice(chat.indexOf('  const items=useMemo(()=>rawItems.map'),chat.indexOf('  const attachments=useMemo(()=>messageAttachments(items)'));
assert(project.includes('recordTools.patches'));
const renderHooks=Function('useMemo','useState','useRef','useLayoutEffect','useEffect','useHistoryForeground',
 js+'\n'+recordHook+'\n'+`
 return (owner,refs,opened,rawItems,sourceBytes)=>{
   const recordTools=useRecordTools(owner,refs,opened);
   const {tools:toolIndex}=useHistoryTools(owner,'binding','snapshot',1,rawItems,sourceBytes);
   ${stripTypeScriptTypes(project)}
   return {...recordTools,toolIndex,items};
 };`);
{
 const slots=[];
 let index=0,pending=[];
 const changed=(i,deps)=>!slots[i]||deps.some((value,j)=>!Object.is(value,slots[i].deps[j]));
 const memo=(factory,deps)=>{
   const i=index++;
   if(changed(i,deps))slots[i]={deps,value:factory()};
   return slots[i].value;
 };
 const useState=initial=>{
   const i=index++;
   slots[i]??={value:typeof initial==='function'?initial():initial};
   return [slots[i].value,next=>{slots[i].value=typeof next==='function'?next(slots[i].value):next}];
 };
 const useRef=value=>slots[index++]??={current:value};
 const layout=(fn,deps)=>{
   const i=index++;
   if(changed(i,deps))pending.push(()=>{slots[i]={deps};fn()});
 };
 const execute=renderHooks(memo,useState,useRef,layout,()=>{},()=>false);
 const raw=Array.from({length:1664},()=>({who:'user'}));
 const none=[],closed=new Set();
 const render=(owner,refs=none,opened=closed,commit=true)=>{
   const before=slots.slice();
   index=0;pending=[];
   const result=execute(owner,refs,opened,raw,0);
   if(commit)pending.forEach(apply=>apply());
   else slots.splice(0,slots.length,...before);
   return result;
 };
 const first=render('demo');
 const invalidations={tools:0,patches:0,items:0};
 for(let n=0;n<30;n++){
   const row=render('demo');
   if(row.toolIndex!==first.toolIndex)invalidations.tools++;
   if(row.patches!==first.patches)invalidations.patches++;
   if(row.items!==first.items)invalidations.items++;
 }
 assert.deepEqual(invalidations,{tools:0,patches:0,items:0},'unchanged tool facts must retain the projected items');
 const ref={start:4,end:11},refs=[ref],opened=new Set(['t']);
 // A mixed DeepSeek record can carry both reasoning and a tool start.
 // Its result is already in the visible window. Projecting the large
 // record must never move the result ahead of that record and remount it.
 const result={who:'tool',id:'t',historyKey:'12:0:0',displayKey:'row:12',atMs:42,
   historyEntries:['12:0'],historyRecords:[{entry:'12:0',record:{start:12,end:20,item:0}}],
   title:'t',kind:'other',status:'completed',where:[],raw:null};
 raw.push(result);
 const active=render('demo',refs);
 const full={who:'tool',id:'t',status:'done',title:'visible',kind:'execute',
   historyKey:'projection:1:0',displayKey:'local',atMs:12,historyEntries:['projection:1'],
   historyRecords:[{entry:'projection:1',record:null}],sourceRecords:[ref]};
 render('interrupted',none,closed,false);
 active.offer('demo',ref,[full],true);
 const loaded=render('demo',refs);
 assert.equal(loaded.patches.get('t').title,full.title,'discarded renders cannot reject a committed source');
 const projected=loaded.items.at(-1);
 for(const key of ['historyKey','displayKey','historyEntries','historyRecords','atMs']){
   assert.equal(projected[key],result[key],`the window owns ${key} after tool hydration`);
 }
 assert.equal(projected.title,full.title);
 assert.deepEqual(projected.sourceRecords,[ref]);
 assert.notEqual(loaded.items,active.items);
 const expanded=render('demo',refs,opened);
 assert(expanded.requested.has('4:11:record'));
 assert.equal(expanded.items,loaded.items);
 expanded.offer('demo',ref,[full],false);
 assert.deepEqual(render('demo',refs).patches.get('t'),{id:'t',status:'done'});
 assert.equal(render('demo').patches.size,0,'evicting records drops the patch');
 active.offer('demo',ref,[full],true);
 assert.equal(render('demo',refs).patches.size,0,'late evicted source cannot be resurrected');
 render('other',refs);
 active.offer('demo',ref,[full],true);
 assert.equal(render('other',refs).patches.size,0,'old owners cannot publish after a switch');
 console.log('PASS 30 unchanged renders retained 1664 projected items, verified eviction and ownership');
}

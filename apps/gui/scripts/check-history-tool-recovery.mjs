// Real production effect body with deterministic hook/timer/transport seams.
import {readFileSync} from 'node:fs';
import {stripTypeScriptTypes} from 'node:module';
import assert from 'node:assert/strict';
const read=p=>readFileSync('src/'+p,'utf8');
const helpers=read('lib/history-tools.ts').split('\n').filter(s=>/^export (const toolPosition|function toolReferences)/.test(s)).join('\n');
const retry=read('lib/history-read-retry.ts');
const hook=read('hooks/use-history-tools.ts').replace(/^import .*$/gm,'');
const js=stripTypeScriptTypes((helpers+'\n'+retry+'\n'+hook).replace(/^export /gm,''));
const load=new Function('useState','useMemo','useEffect','useHistoryForeground','historyApi','window',js+'\nreturn useHistoryTools;');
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
render();await done.promise;mount=false;
assert.equal(attempts,3);assert.equal(render().unavailable,true,'exhausted source explicitly permits a labelled loaded-range fallback');
assert.equal(recovery.length,1);assert.equal(recovery[0].delay,5000);
recovery[0].fn();cleanup();done=Promise.withResolvers();mount=true;
render();await done.promise;mount=false;
assert.equal(attempts,4,'recovery makes one foreground read rather than another immediate retry burst');
const state=render();assert.equal(state.unavailable,false);assert.equal(state.tools.get('25:70:0').summary.group.count,7);cleanup();
console.log('PASS tool summaries: three transient failures become partial state, one bounded automatic recovery restores count and latest');

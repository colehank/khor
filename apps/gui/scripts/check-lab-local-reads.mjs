import assert from 'node:assert/strict';
import http from 'node:http';
import {once} from 'node:events';
import {localReadSource} from '../dev/lab/local-read-source.mjs';
let handler,calls=0,failure=null,credential='server-only-test-credential';
const source=localReadSource({origin:'http://127.0.0.1:5467',token:()=>credential,request:async(url,options)=>{
 calls++;assert.equal(options.headers.Authorization,'Bearer '+credential);
 assert(!options.headers.Cookie);await new Promise(resolve=>setTimeout(resolve,15));
 return failure?new Response(failure.body,{status:failure.status}):Response.json({path:new URL(url).pathname,body:JSON.parse(options.body),reading:new URL(url).pathname.startsWith('/api/history_')?calls:47});
}});
source.configureServer({middlewares:{use(_prefix,next){handler=next;}}});
const server=http.createServer((req,res)=>void handler(req,res));server.listen(0,'127.0.0.1');await once(server,'listening');
const origin='http://127.0.0.1:'+server.address().port;
const read=async(command,body={},method='POST')=>{const response=await fetch(origin+'/'+command,{method,headers:{'Content-Type':'application/json',Authorization:'Bearer caller-supplied'},...(method==='POST'?{body:JSON.stringify(body)}:{})});return{status:response.status,value:await response.json()};};
try{
 const first=await Promise.all([read('devices'),read('devices')]);assert.deepEqual(first[0],first[1]);assert.equal(calls,1,'Concurrent readers coalesce');
 assert.equal((await read('devices')).value.reading,47);assert.equal(calls,1,'Polling shares a bounded short-lived cache');
 credential='replacement-test-credential';
 assert.equal((await read('devices')).status,200,'The server uses the current local receipt');
 assert.equal(calls,2,'Rotated credentials invalidate cached reads');
 const home='local-fixture';
 for(const kind of ['read','inventory','refresh','preview']){
  const result=await read('session_import',{home,action:{kind,agent:'codex',native_id:'fixture'}});
  assert.equal(result.value.body.action.kind,kind);
 }
 // A second Lab window can open while discovery holds the desktop's
 // per-agent refresh lock. Only share the matching in-flight refresh.
 const refresh=(machine=home,agent='codex')=>read('session_import',{home:machine,action:{kind:'refresh',agent}});
 const start=calls;
 const [one,two]=await Promise.all([refresh(),refresh(),refresh('other'),refresh(home,'claude')]);
 assert.deepEqual(one,two);
 assert.equal(calls,start+3,'Same credential, home and agent share discovery across windows');
 await refresh();
 assert.equal(calls,start+4,'Completed discoveries are not cached');
 const importPreview=()=>read('session_import',{home,action:{kind:'preview',agent:'codex',native_id:'fixture'}});
 await Promise.all([importPreview(),importPreview()]);
 assert.equal(calls,start+6,'Preview readers keep independent bindings');
 failure={status:400,body:'This source is already refreshing its catalog PRIVATE-UPSTREAM-DETAIL'};
 const refusals=await Promise.all([refresh(),refresh()]);
 assert.equal(calls,start+7);
 assert(refusals.every(result=>result.status===400&&!JSON.stringify(result).includes('PRIVATE-UPSTREAM-DETAIL')));
 failure=null;
 assert.equal((await refresh()).status,200,'A failed shared discovery must release the in-flight slot');
 assert.equal((await read('sessions',{by:'recent'})).status,200);
 const historyBefore=calls;
 const leaseA=await read('history_begin',{id:'session',binding:'binding'});
 const leaseB=await read('history_begin',{id:'session',binding:'binding'});
 assert.equal(calls,historyBefore+2,'History leases never use the ordinary cache');
 assert.notDeepEqual(leaseA.value,leaseB.value,'History leases are independent');
 const before=calls;
 for(const kind of ['observe','apply','apply_terminal','switch_mode','apply_in_directory','switch_mode','unknown']){
  assert.equal((await read('session_import',{home,action:{kind}})).status,403);
 }
 for(const [command,body] of [['remove_account',{}],['devices?command=remove_account',{}],['../api/remove_account',{}],['khor_agent',{action:'configure'}],['load',{machine:'',top:10000}],['devices',null]])assert((await read(command,body)).status>=400);
 assert.equal((await read('devices',{},'GET')).status,405);assert.equal(calls,before,'No refused command reaches the desktop service');
 assert.deepEqual((await read('khor_agent',{action:'read',payload:{ignored:true}})).value.body,{action:'read'});
 assert.equal((await read('load',{machine:'',top:200,by:'cpu',desc:true})).value.body.top,200);
 const projectionBefore=calls;
 const scaffold=JSON.stringify({text:'x'.repeat(46*1024)});
 const envelope={id:'session',binding:'binding',requestKey:'projection',cursor:'{}',start:0,end:1,scaffold};
 const projection=await read('history_projection',envelope);
 assert.equal(projection.status,200,'History projection envelopes above the old 8 KiB proxy limit are forwarded');
 assert.equal(projection.value.body.scaffold,scaffold);
 await read('history_projection',envelope);
 assert.equal(calls,projectionBefore+2,'Projection requests are independent');
 assert.equal((await read('history_projection',{...envelope,scaffold:'x'.repeat(193*1024)})).status,413);
 assert.equal((await read('devices',{extra:scaffold})).status,413,'Ordinary reads retain their small request budget');
 assert.equal(calls,projectionBefore+2,'Oversized requests stop at the proxy boundary');
 const preview={machine:'local-fixture',provider:'newapi',name:'Draft',kind:'bill',key:'fixture-query'};
 const previewBefore=calls;await read('preview_account',preview);await read('preview_account',preview);assert.equal(calls,previewBefore+2,'temporary query previews are not cached');
 assert.equal((await read('preview_account',{...preview,key:12})).status,400);
 assert.equal((await read('subscription_candidates',{machine:'local-fixture'})).status,200);
 for(const status of [400,401,403,429,503]){
  failure={status,body:'PRIVATE-UPSTREAM-DETAIL'};
  const failed=await read('usage');assert.equal(failed.status,status,'Upstream status survives the local proxy');
  assert(!JSON.stringify(failed).includes('PRIVATE-UPSTREAM-DETAIL'),'Backend refusals do not leak private transport details');
 }
 for(const prefix of ['read-generation-changed: ','read-authority-denied: ']){
  failure={status:409,body:prefix+'PRIVATE-UPSTREAM-DETAIL'};
  const failed=await read('usage');assert(failed.value.startsWith(prefix));assert(!failed.value.includes('PRIVATE-UPSTREAM-DETAIL'));
 }
 failure={status:400,body:'document transfer state busy PRIVATE-UPSTREAM-DETAIL'};
 const busy=await read('usage');assert.equal(busy.status,400);assert.equal(busy.value,'document transfer state busy','transient storage refusal retains a safe retry category');
 assert.throws(()=>localReadSource({origin:'http://example.com',token:'unused'}),/loopback/);
 console.log('Local Lab reads: allowlist, credential boundary, coalescing, cache and failures pass');
}finally{server.closeAllConnections();await new Promise(resolve=>server.close(resolve));}

// Source-only regression: production reader, real cancellation, synthetic IO.
import {readFileSync,writeFileSync,mkdtempSync,rmSync} from 'node:fs';
import {stripTypeScriptTypes} from 'node:module';
import {join} from 'node:path';
import {setImmediate as tick} from 'node:timers/promises';
import assert from 'node:assert/strict';
const dir=mkdtempSync(join(process.env.TMPDIR??'/tmp','khor-read-retry-'));
try{
 for(const name of ['history-page-cache','history-window','history-source','history-read-retry','history-reader']){
  const js=stripTypeScriptTypes(readFileSync('src/lib/'+name+'.ts','utf8'),{mode:'strip'}).replace(/from '(\.\/history-[a-z-]+)'/g,"from '$1.mjs'");
  writeFileSync(join(dir,name+'.mjs'),js);
 }
 const {historyReader}=await import(join(dir,'history-reader.mjs'));
 const {readHistoryWithRetry}=await import(join(dir,'history-read-retry.mjs'));
 const page=old=>({entries:[{key:old?'past':'tail',frame:{kind:'note'}}],older:old?null:'before',newer:old?'before':'tip',encoded_bytes:100,has_more:false,reset:false,references:[]});
 for(const mode of ['prefetch-success','failure-before-wait','failure-during-wait','persistent']){
  let state,reads=0;const request=Promise.withResolvers();
  const reader=historyReader({page:async(cursor)=>{reads++;if(cursor===null)return page(false);if(reads===2)return request.promise;if(mode==='persistent')throw Error('document transfer state busy');return page(true);},dispose(){}},s=>state=s,()=>true,{schedule(){return 1},cancel(){}},false);
  await reader.start();const original=state.window;
  reader.prefetch('older');let loading;
  if(mode!=='failure-before-wait')loading=reader.older();
  if(mode==='prefetch-success')request.resolve(page(true));else request.reject(Error('document transfer state busy'));
  await tick();if(mode==='failure-before-wait')loading=reader.older();await loading;
  if(mode==='persistent'){assert.equal(reads,3);assert.strictEqual(state.window,original);assert.equal(state.errorDirection,'older');assert(state.error);}
  else {assert.equal(state.error,null);assert.deepEqual(state.window.pages.flatMap(p=>p.entries.map(e=>e.key)),['past','tail']);assert.equal(reads,mode==='prefetch-success'?2:3);}
  await reader.dispose();
 }
 for(const message of ['permission denied','source changed','unreadable history']){
  let reads=0;await assert.rejects(readHistoryWithRetry(async()=>{reads++;throw Error(message)},new AbortController().signal));assert.equal(reads,1);
 }
 const stopped=new AbortController();let reads=0;
 assert.equal(await readHistoryWithRetry(async()=>{reads++;throw Error('temporary error')},stopped.signal,async()=>stopped.abort()),null);assert.equal(reads,1);
 console.log('PASS history retry: prefetch reuse, failed-before/during wait, finite failure, cancellation and terminal source errors');
}finally{rmSync(dir,{recursive:true,force:true});}

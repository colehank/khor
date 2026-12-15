// Evaluate inside the owned installed page. No rejection text, stack, response
// body, session id or token crosses the browser boundary; only fixed numbers.
// HTTP window transport returns a JSON string with status 400 for business Err.
export async function inspectTakeoverRefusal({home,agent,native_id,token,timeout=60_000}){
 const result={transportCode:0,status:0,outcomeCode:7,reasonCode:0,errorKindCode:0};
 const reason=value=>{
  if(typeof value!=='string')return 0;
  const text=value.trim();
  if(text==='The source cannot confirm a writable import')return 1;
  const reasons=['stale','directory_unknown','directory_unavailable','running_elsewhere','restore_unsupported','owner_unknown','auth_required','identity_conflict','already_managed','action_changed'];
  const prefix='Session import is unavailable: ';
  if(!text.startsWith(prefix))return 0;
  const index=reasons.indexOf(text.slice(prefix.length));return index<0?0:index+2;
 };
 const errorKind=value=>value?.name==='AbortError'?1:value?.name==='TimeoutError'?2:value?.name==='TypeError'?3:value instanceof Error?4:typeof value==='string'?5:6;
 if(![home,agent,native_id,token].every(value=>typeof value==='string'&&value.length>0)||!Number.isFinite(timeout)||timeout<1)throw Error('invalid isolated refusal probe arguments');
 const args={home,action:{kind:'apply',agent,native_id,intent:'import',token}};
 const bridge=window.__KHOR_WINDOW_TRANSPORT__;
 if(bridge){
  result.transportCode=1;
  try{const url=new URL(bridge.url);if(url.protocol!=='http:'||url.hostname!=='127.0.0.1')return result;}catch{return result;}
  let reply;
  try{reply=await fetch(bridge.url+'/session_import',{method:'POST',headers:{'content-type':'application/json','X-Khor-Window-Token':bridge.token},body:JSON.stringify(args),signal:AbortSignal.timeout(timeout)});}
  catch(error){result.outcomeCode=3;result.errorKindCode=errorKind(error);return result;}
  result.status=reply.status;
  if(reply.ok){result.outcomeCode=2;return result;}
  if(reply.status!==400){result.outcomeCode=6;return result;}
  let value;try{value=await reply.json();}catch(error){result.outcomeCode=5;result.errorKindCode=errorKind(error);return result;}
  if(typeof value!=='string'){result.outcomeCode=5;return result;}
  result.reasonCode=reason(value);result.outcomeCode=result.reasonCode?1:4;return result;
 }
 if(window.__TAURI_INTERNALS__?.invoke){
  result.transportCode=2;
  try{await window.__TAURI_INTERNALS__.invoke('session_import',args);result.outcomeCode=2;}
  catch(error){
   result.errorKindCode=errorKind(error);
   if(result.errorKindCode<=3){result.outcomeCode=3;return result;}
   result.reasonCode=reason(error instanceof Error?error.message:error);result.outcomeCode=result.reasonCode?1:4;
  }
 }
 return result;
}

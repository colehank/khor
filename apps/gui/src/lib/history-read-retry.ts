/** Only idempotent reads use this policy. Cancellation and source/auth failures
 * are terminal; a short transport/storage interruption gets one fresh lease. */
export function retryableHistoryRead(error:unknown):boolean {
  const value=error as {name?:string;message?:string;cause?:unknown}|null;
  if(value?.name==='AbortError')return false;
  if(value?.name==='TimeoutError'||value?.name==='BackendUnavailable')return true;
  return /document transfer state busy|temporar(?:y|ily)|timed? out|timeout|network error|failed to fetch|connection reset/i.test(value?.message??'');
}
export async function readHistoryWithRetry<T>(read:()=>Promise<T>,signal:AbortSignal,wait=(ms:number)=>new Promise<void>(resolve=>{
  const finish=()=>{clearTimeout(timer);signal.removeEventListener('abort',finish);resolve();};
  const timer=setTimeout(finish,ms);signal.addEventListener('abort',finish,{once:true});
})):Promise<T|null>{
  for(let attempt=0;;attempt++){
    if(signal.aborted)return null;
    try{return await read();}
    catch(error){
      if(signal.aborted)return null;
      if(attempt||!retryableHistoryRead(error))throw error;
      await wait(120);
    }
  }
}

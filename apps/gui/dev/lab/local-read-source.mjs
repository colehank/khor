import {isLocalRead,localReadVolatileCommands} from './local-read-policy.mjs';

// The 64 KiB projection scaffold is a JSON string inside the history
// envelope. Allow for escaping as well as the binding, cursor and lease.
function requestLimit(command){
 if(command==='history_projection')return 192*1024;
 if(command.startsWith('history_')||command==='session_content'||command==='session_import')return 64*1024;
 return 8192;
}

/** A server-side allowlist in front of the already running desktop service.
 * Its credential never enters runtime metadata, browser JavaScript or replies. */
export function localReadSource({origin,token,request=fetch}){
 const address=new URL(origin);
 if(address.protocol!=='http:'||!['127.0.0.1','[::1]','localhost'].includes(address.hostname))throw new Error('Local Lab reads require a loopback service');
 let current;
 const ttl=command=>command==='usage'?30000:['load','devices','sessions'].includes(command)?2000:5000;
 function source(){
  const credential=typeof token==='function'?token():token;
  if(!credential)throw new Error('Local credential unavailable');
  if(current?.credential!==credential)current={credential,cache:new Map(),pending:new Map()};
  return current;
 }
 return {name:'local-read-source',configureServer(server){
  server.middlewares.use('/__real_data',async(req,res)=>{
   const reply=(status,value)=>{res.writeHead(status,{'Content-Type':'application/json','Cache-Control':'no-store','X-Khor-Lab-Source':'local-read'});res.end(JSON.stringify(value));};
   try{
    if(req.method!=='POST'){reply(405,'本机数据只接受只读查询');return;}
    const path=new URL(req.url,'http://localhost'),command=path.pathname.slice(1);
    const chunks=[],limit=requestLimit(command);
    let bytes=0;
    for await(const chunk of req){
     bytes+=chunk.length;
     if(bytes>limit){reply(413,'查询内容过大');return;}
     chunks.push(Buffer.from(chunk));
    }
    let body;try{body=JSON.parse(Buffer.concat(chunks).toString('utf8')||'{}');}catch{reply(400,'查询格式错误');return;}
    if(!body||typeof body!=='object'||Array.isArray(body)||path.search||!isLocalRead(command,body)){reply(403,'此入口只提供本机真实数据的只读查询');return;}
    const args=command==='preview_account'?{machine:body.machine,provider:body.provider,name:body.name,kind:body.kind,base_url:body.base_url??null,key:body.key??null}:command==='subscription_candidates'?{machine:body.machine}:command==='load'?{machine:body.machine,top:body.top,by:body.by,desc:body.desc}:command==='khor_agent'?{action:'read'}:command==='session_import'?{home:body.home,action:body.action}:body;
    if(command==='load'&&(typeof args.machine!=='string'||!Number.isInteger(args.top)||args.top<1||args.top>1000)){reply(400,'机器指标查询格式错误');return;}
    if(['subscription_candidates','preview_account','session_import'].includes(command)){
     if(command==='session_import'){
      if(typeof args.home!=='string'||!args.home.trim()){reply(400,'请选择机器');return;}
     }else if(typeof args.machine!=='string'||!args.machine.trim()){reply(400,'请选择机器');return;}
     if(command==='preview_account'&&(!['sub','bill'].includes(args.kind)||typeof args.provider!=='string'||typeof args.name!=='string'||[args.base_url,args.key].some(value=>value!==null&&typeof value!=='string'))){reply(400,'查询内容格式错误');return;}
    }
    const {credential,cache,pending}=source();
    const fetchLocal=async()=>{
     const response=await request(new URL('/api/'+command,address),{
      method:'POST',headers:{'Content-Type':'application/json',Authorization:'Bearer '+credential},
      body:JSON.stringify(args),redirect:'error',signal:AbortSignal.timeout(command==='usage'||command==='session_import'&&args.action.kind==='refresh'?60000:20000),
     });
     if(!response.ok){
      const failure=await response.text();
      const known=failure.match(/cancelled|expired|already dispatched|too many pending|invalid activity|another snapshot|already refreshing|another content binding|byte budget|wire budget|refused or disconnected|busy|timed out|not admitted|unavailable|no longer|invalid history|invalid content|source changed|does not match|permission denied/i);
      const category=String(response.status)+'-'+(known?.[0]??'unknown');
      const message=failure.startsWith('read-generation-changed: ')?'read-generation-changed: 本机读取来源已变化，请重新打开会话':
        failure.startsWith('read-authority-denied: ')?'read-authority-denied: 本机读取权限已变化，请重新连接':
        response.status===401||response.status===403?'本机读取授权失效，请重新连接':
        /document transfer state busy/i.test(failure)?'document transfer state busy':
        '暂时无法读取本机数据，请确认正式 Khor 正在运行';
      throw Object.assign(new Error(message),{status:response.status,category});
     }
     return response.json();
    };
    // The desktop takes an exclusive per-agent discovery lock. Windows
    // with the same credential can join a matching in-flight refresh, but
    // never reuse its result or share preview bindings and history leases.
    const refresh=command==='session_import'&&args.action.kind==='refresh';
    if(!refresh&&localReadVolatileCommands.has(command)){
     reply(200,await fetchLocal());
     return;
    }
    const key=command+JSON.stringify(args),held=!refresh&&cache.get(key);
    if(held&&Date.now()-held.at<ttl(command)){reply(200,held.value);return;}
    if(!pending.has(key)){
     const read=(async()=>{
      const value=await fetchLocal();
      if(refresh)return value;
      cache.delete(key);cache.set(key,{at:Date.now(),value});
      while(cache.size>64)cache.delete(cache.keys().next().value);
      return value;
     })();
     pending.set(key,read);void read.finally(()=>pending.delete(key)).catch(()=>{});
    }
    reply(200,await pending.get(key));
   }catch(error){
    if(res.headersSent)return;
    if(error.category)res.setHeader('X-Khor-Lab-Failure',error.category);
    reply(error.status??503,error.status?error.message:'暂时无法读取本机数据，请确认正式 Khor 正在运行');
   }
  });
 }};
}

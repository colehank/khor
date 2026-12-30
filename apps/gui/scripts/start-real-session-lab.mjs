#!/usr/bin/env node

import {existsSync,readFileSync,readdirSync,writeFileSync,mkdtempSync,rmSync} from 'node:fs';
import {spawn} from 'node:child_process';
import {homedir,tmpdir} from 'node:os';
import {dirname,join,resolve} from 'node:path';
import {fileURLToPath} from 'node:url';

const here=dirname(fileURLToPath(import.meta.url));
const app=resolve(here,'..');
const port=Number(process.env.KHOR_LAB_VITE_PORT??process.argv.find(arg=>arg.startsWith('--port='))?.slice(7)??25002);
const source=process.env.KHOR_LAB_LOCAL_SOURCE??findSourceReceipt();
const origin=process.env.KHOR_LAB_LOCAL_ORIGIN??'http://127.0.0.1:5479';
if(!source||!existsSync(source)){
  console.error('KHOR_LAB_LOCAL_SOURCE must point to the private local-data-source.json receipt.');
  console.error('Example: KHOR_LAB_LOCAL_SOURCE=/path/to/latest-local-data-source.json npm run lab:real-session');
  process.exit(2);
}
const receipt=JSON.parse(readFileSync(source,'utf8'));
const receiptUrl=new URL(receipt.url??'');
if(!receiptUrl.searchParams.get('k')){
  console.error('The local data source receipt has no key. Refresh the local Khor web service and retry.');
  process.exit(2);
}
const runtimeDir=mkdtempSync(join(tmpdir(),'khor-real-session-lab-'));
const runtime=join(runtimeDir,'runtime.json');
writeFileSync(runtime,JSON.stringify({mode:'frontend',scene:'list',tree:'local-session-lab',revision:'real-local'}));
const child=spawn(process.env.npm_execpath??'npm',['exec','vite','--','--config','dev/lab/vite.config.ts','--host','127.0.0.1','--port',String(port),'--strictPort'],{
  cwd:app,
  env:{...process.env,KHOR_LAB_VITE_PORT:String(port),KHOR_LAB_RUNTIME:runtime,KHOR_LAB_LOCAL_SOURCE:source,KHOR_LAB_LOCAL_ORIGIN:origin},
  stdio:'inherit',
});
let stopped=false;
const stop=code=>{if(stopped)return;stopped=true;try{child.kill('SIGTERM');}catch{}try{rmSync(runtimeDir,{recursive:true,force:true});}catch{}if(code!==undefined)process.exitCode=code;};
process.once('SIGINT',()=>stop(130));
process.once('SIGTERM',()=>stop(143));
child.once('exit',(code,signal)=>{stop(code??(signal?'1':0));});
await waitUntilReady(`http://127.0.0.1:${port}/lab/runtime`);
console.log(`\nReal local-session Lab ready: http://127.0.0.1:${port}/app/?theme=dark&scene=list`);
console.log('Source: local-read, read-only. The credential stays in the Vite server process.');
console.log('Use + > 导入 to browse the machine\'s actual session catalog.');

async function waitUntilReady(url){
  for(let attempt=0;attempt<80;attempt++){
    try{const response=await fetch(url,{signal:AbortSignal.timeout(800)});if(response.ok)return;}catch{}
    await new Promise(resolve=>setTimeout(resolve,250));
  }
  console.error(`Lab did not become ready on ${url}`);
  stop(1);
  process.exit(1);
}

function findSourceReceipt(){
  const roots=['/Volumes/disk0/Khor/caches/tmp',join(homedir(),'Library','Caches','khor-code-quality')];
  for(const root of roots){
    if(!existsSync(root))continue;
    for(const entry of readdirSync(root,{withFileTypes:true})){
      if(!entry.isDirectory()||!entry.name.startsWith('selected-session-lab.'))continue;
      const latest=join(root,entry.name,'latest-local-data-source.json');
      if(existsSync(latest))return latest;
      const fallback=join(root,entry.name,'aliyun-forward/local-data-source.json');
      if(existsSync(fallback))return fallback;
    }
  }
}

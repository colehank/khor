import {createRequire} from 'node:module';import {spawn} from 'node:child_process';import {mkdir,writeFile} from 'node:fs/promises';
const repo=process.cwd(),gui=repo+'/apps/gui';
const require=createRequire(gui+'/package.json');const {chromium}=require('playwright-core');
const {checkLongHistory}=await import(gui+'/dev/lab/history-checks.mjs');
const report=process.env.HISTORY_LAB_OUT;await mkdir(report,{recursive:true});
const port=23615;const server=spawn('python3',['-m','khor_lab.preview',process.env.HISTORY_LAB_BUNDLE,'--port',String(port)],{cwd:repo,env:{...process.env,PYTHONPATH:'scripts',TMPDIR:process.env.RUNNER_TEMP},stdio:'ignore'});
let browser;const results=[];
try{let ready=false;for(let i=0;i<100;i++){try{ready=(await fetch(`http://127.0.0.1:${port}/lab/status`)).ok;}catch{}if(ready)break;await new Promise(r=>setTimeout(r,100));}if(!ready)throw Error('Pinned Lab failed to start');browser=await chromium.launch({headless:true,channel:(process.env.PLAYWRIGHT_CHROMIUM_CHANNEL??'')||undefined});for(const mobile of process.env.HISTORY_LAB_ONLY==='small'?[false]:[false,true])for(const short of process.env.HISTORY_LAB_ONLY==='small'?[true]:[false,true]){const r=await checkLongHistory(browser,{port,report,mobile,short});results.push(r);console.log(JSON.stringify(r));}if(results.some(r=>r.errors.length))process.exitCode=1;}finally{await browser?.close();server.kill('SIGTERM');await writeFile(report+'/results.json',JSON.stringify(results,null,2));}

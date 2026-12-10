import {createRequire} from 'node:module';import {spawn} from 'node:child_process';import {mkdir,writeFile} from 'node:fs/promises';
const repo=process.env.READINESS_REPO??process.cwd(),gui=repo+'/apps/gui';
const require=createRequire(gui+'/package.json');const {chromium,webkit}=require('playwright-core');
const {checkLiquidGlass,checkComparison}=await import(gui+'/dev/lab/glisse-checks.mjs');const {checkLongHistory}=await import(gui+'/dev/lab/history-checks.mjs');
const report=process.env.READINESS_OUT;await mkdir(report,{recursive:true});const port=23615;
const bundle=process.env.READINESS_BUNDLE;
const server=spawn('python3',['-m','khor_lab.preview',bundle,'--port',String(port)],{cwd:repo,env:{...process.env,PYTHONPATH:'scripts',TMPDIR:process.env.RUNNER_TEMP},stdio:'ignore'});
const results=[];let browser;
try{let ready=false;for(let i=0;i<100;i++){try{ready=(await fetch(`http://127.0.0.1:${port}/lab/status`)).ok;}catch{}if(ready)break;await new Promise(r=>setTimeout(r,100));}if(!ready)throw Error('Pinned Lab failed to start');
for(const engine of (process.env.READINESS_ENGINES??'chromium,webkit').split(',')){
 browser=await ({chromium,webkit}[engine]).launch({headless:true,...engine==='chromium'?{channel:(process.env.PLAYWRIGHT_CHROMIUM_CHANNEL??'')||undefined}:{}});
 results.push(await checkLiquidGlass(browser,{port,report,engine}));
 try{results.push({name:`material-comparison-${engine}-light`,measurements:await checkComparison(browser,{port,report,engine,theme:'light'}),errors:[]});}catch(e){results.push({name:`material-comparison-${engine}-light`,errors:[String(e)]});}
 if(engine==='chromium')for(const mobile of [false,true])for(const short of [false,true])results.push(await checkLongHistory(browser,{port,report,mobile,short,engine}));
 await browser.close();browser=null;await writeFile(report+'/results.json',JSON.stringify(results,null,2));}
 if(results.some(r=>r.errors.length))process.exitCode=1;
}finally{await browser?.close();server.kill('SIGTERM');await writeFile(report+'/results.json',JSON.stringify(results,null,2));console.log(JSON.stringify(results.map(r=>({name:r.name,errors:r.errors}))));}

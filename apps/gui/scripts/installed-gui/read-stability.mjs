// Observe ordinary application requests. No request interception, data injection,
// login, or synchronous calls to the store from the measurement code.
import assert from 'node:assert/strict';
import {spawn} from 'node:child_process';
import {readFile,writeFile} from 'node:fs/promises';
import {join} from 'node:path';
import {setTimeout as delay} from 'node:timers/promises';
import {assessReadStability} from './stability-metrics.mjs';

const now=()=>Math.round(performance.now());
const errorType=error=>['Error','AbortError','TimeoutError','TypeError','SyntaxError','AssertionError'].indexOf(error?.name);
export async function navigate(page, destination, mark=()=>{}) {
    const item = page.locator('[data-landing="'+destination+'"]:visible').first();
    await item.waitFor({timeout:20_000});
    mark('navigation_ready');
    if (await item.getAttribute('data-on')!=='true') await item.click();
    await page.locator('[data-landing="'+destination+'"][data-on=true]:visible').first().waitFor();
    if(destination==='sessions'){
        await page.locator('[data-row^="shell/rc44-"]:visible').first().waitFor();
        mark('first_fixture_visible');
    }
}

export function observeLaunchRequests(page, timeline){
    let first;
    const request=req=>{try{if(!first&&req.method()==='POST'&&/\/(?:api\/)?sessions$/.test(new URL(req.url()).pathname)){first=req;timeline.mark('first_sessions_request');}}catch{}};
    const response=reply=>{if(reply.request()===first)timeline.mark('first_sessions_response',{status:reply.status()});};
    const finished=req=>{if(req===first)timeline.mark('first_sessions_finished');};
    page.on('request',request).on('response',response).on('requestfinished',finished);
    return()=>page.off('request',request).off('response',response).off('requestfinished',finished);
}

export async function checkInstalledReads(nativePage, {startWeb, out, build, cli, root, helper,
    scheduler, python, env, guiPid, launchMs, seconds=1800}) {
    assert(process.env.GITHUB_ACTIONS==='true' && process.platform==='win32');
    const marker=JSON.parse(await readFile(join(root,'rc44-fixture.json'),'utf8'));
    assert(marker.scope==='rc44-isolated-read-fixture-v1' && marker.candidate===build.sha);
    assert.equal(marker.seed.seeded,139);
    const expected=Array.from({length:marker.seed.seeded},(_,n)=>
        'shell/rc44-'+marker.instance+'-'+String(n).padStart(4,'0'));
    const bridge=await nativePage.evaluate(()=>window.__KHOR_WINDOW_TRANSPORT__);
    assert(/^http:\/\/127\.0\.0\.1:\d+$/.test(bridge.url) && bridge.token);
    let phase='starting';
    const readings=[], events=[], renderSamples=[], noncommits=[], faults=[], pending=new Set(), monitors=[];
    async function observe(page,window) {
        const requests=new WeakMap();
        const seen=new Set();
        const normal=()=>phase.startsWith('single_') || phase.startsWith('double_');
        function request(req) {
            if (req.method()==='POST' && /\/(?:api\/)?sessions$/.test(new URL(req.url()).pathname))
                requests.set(req,{window,phase,start:now()});
        }
        function failed(req) {
            const record=requests.get(req);
            if(record){
                const reason=req.failure()?.errorText??'';
                const request_error_code=reason.includes('ABORTED')?1:reason.includes('TIMED_OUT')?2:reason.includes('CONNECTION_REFUSED')?3:reason.includes('CONNECTION_RESET')?4:0;
                readings.push({...record,at:now(),ok:false,failed:true,failure_code:1,request_error_code});
            }
        }
        async function response(req) {
            const record=requests.get(req);
            if(!record) return;
            let ok=false, stale=true, rows=0,status=-1,failure_code=0,error_type_code=-1,step=2;
            try {
                const result=await req.response();
                status=result?.status()??-1;
                if(result?.ok()) {
                    step=3;
                    const ids=(await result.json()).map(row=>row.id);
                    const unique=new Set(ids); rows=ids.length;
                    ok=unique.size===ids.length && expected.every(id=>unique.has(id));
                    if(!ok)failure_code=4;
                }else failure_code=2;
                step=5;
                stale=await page.evaluate(()=>document.body.innerText.includes('document transfer state busy') ||
                    /Couldn.t refresh sessions|Can.t reach khor on this machine|会话刷新失败|无法连接本机/.test(document.body.innerText));
                if(normal() && stale) faults.push({window,phase,kind:'status',at:now()});
            } catch(error) {ok=false;failure_code=step;error_type_code=errorType(error);}
            const at=now();
            readings.push({...record,at,ok,stale,rows,status,failure_code,error_type_code,duration:Math.max(0,at-record.start)});
        }
        function finished(req) {
            if(!requests.has(req)) return;
            const promise=response(req).finally(()=>pending.delete(promise));pending.add(promise);
        }
        const error=error=>faults.push({window,phase,kind:'page',at:now(),error_type_code:errorType(error)});
        page.on('request',request).on('requestfinished',finished).on('requestfailed',failed).on('pageerror',error);
        await page.evaluate(()=>window.__khorPerformance.start());
        monitors.push({
            async sample(){
                const sample=await page.evaluate(()=>window.__khorPerformance.snapshot().samples
                    .filter(s=>s.stage==='sessions.commit' || (s.stage==='sessions.read' && s.result))
                    .map(({request,duration,count,result})=>({request,duration,count,result})));
                for(const row of sample) if(!seen.has(row.request)){
                    seen.add(row.request);
                    if(row.result!=='ready') {
                        noncommits.push({window,phase,at:now(),result:row.result});
                        if(normal() && row.result!=='cancelled')faults.push({window,phase,kind:'failed',at:now()});
                        continue;
                    }
                    if(!Number.isFinite(row.duration)||row.duration<0||!Number.isFinite(row.count)||row.count<expected.length)
                        faults.push({window,phase,kind:'commit',at:now()});
                    else renderSamples.push({window,phase,at:now(),duration:row.duration,count:row.count});
                }
            },
            async stop(){
                page.off('request',request).off('requestfinished',finished).off('requestfailed',failed).off('pageerror',error);
                await page.evaluate(()=>window.__khorPerformance.stop());
            }
        });
    }
    await observe(nativePage,'native');
    const command=spawn(python,[scheduler,'--root',root,'--cli',cli,'--helper',helper,'--gui-owned-readers',
        '--backend-url',bridge.url,'--transport','window','--gui-pid',String(guiPid),
        '--evidence-dir',out,'--single-seconds',String(seconds),'--stress-seconds',String(seconds)],
        {env:{...env,RC44_API_TOKEN:bridge.token},stdio:['ignore','ignore','inherit']});
    const exited=new Promise(resolve=>{command.once('exit',resolve);command.once('error',()=>resolve(-1));});
    let web=null,offset=0,nextSample=0,nextNavigation=Infinity;
    const file=join(out,'read-stability.jsonl');
    async function tick(){
        let source;
        try {source=await readFile(file,'utf8');} catch(e){if(e.code==='ENOENT')return;throw e;}
        const end=source.lastIndexOf('\n')+1;
        const active=source.slice(offset,end).split('\n').filter(Boolean);offset=end;
        for(const entry of active) {
            const {operation,phase:next}=JSON.parse(entry);
            if(phase!==next){
                for(const m of monitors) await m.sample();
                phase=next;
            }
            if(!['phase_begin','phase_end','navigation_depart','navigation_return','lock_held','lock_released'].includes(operation))continue;
            events.push({operation,phase,at:now()});
            if(phase.startsWith('double_') && !web){
                web=await startWeb();await navigate(web,'sessions');await observe(web,'web');
                nextNavigation=now()+30_000;
            }
            if(operation==='navigation_depart') await navigate(nativePage,'devices');
            if(operation==='navigation_return') await navigate(nativePage,'sessions');
        }
        if(now()>nextNavigation && phase.startsWith('double_')){
            await navigate(nativePage,'devices');await delay(500);await navigate(nativePage,'sessions');
            nextNavigation=now()+30_000;
        }
        if(now()>nextSample) {
            for(const m of monitors) await m.sample();
            nextSample=now()+5000;
        }
    }
    let code;
    try {
        while(command.exitCode===null && command.signalCode===null && command.pid){
            await tick();await delay(phase==='forced_lock_22s'?80:500);
        }
        code=await exited;await tick();
        for(const m of monitors) {await m.sample();await m.stop();}
        await Promise.all([...pending]);
    } finally {
        if(command.exitCode===null && command.signalCode===null) command.kill();
        await writeFile(join(out,'window-observations.json'),JSON.stringify({build,readings,renderSamples,noncommits,events,faults}));
    }
    const result=assessReadStability({readings,renderSamples,events,faults,launchMs,seconds});
    await writeFile(join(out,'window-results.json'),JSON.stringify({...result,build,backgroundExit:code},null,2));
    assert.equal(code,0,'independent CLI, locking and draft checks');
    if(seconds>=1800)assert(result.passed,JSON.stringify(result.failures));
    else assert(readings.some(r=>r.ok && r.window==='native') && readings.some(r=>r.ok && r.window==='web'));
}

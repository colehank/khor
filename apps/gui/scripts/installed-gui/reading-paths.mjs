// Real installed histories. Each shape runs even when a previous one missed
// a threshold. Preserve the failure in the suite and export only numeric facts.
import assert from 'node:assert/strict';
import {writeFile} from 'node:fs/promises';
import {join} from 'node:path';
import {setTimeout as delay} from 'node:timers/promises';
import {openRow} from './reading-matrix.mjs';
import {checkInstalledReadingPath} from './reading-performance.mjs';

const viewport=page=>page.locator('[data-chat-scroll]:visible').first();
const offset=view=>view.evaluate(node=>node.scrollTop);
async function settle(page){
 await page.evaluate(()=>new Promise(resolve=>requestAnimationFrame(()=>requestAnimationFrame(()=>resolve()))));
}
async function prepareViewport(page,source){
 await openRow(page,source,source.legacyId);
 const view=viewport(page);
 await view.locator('[data-history-row][data-history-entry]').first().waitFor();
 await view.getByText('RC44 '+source.shape+' paragraph '+(source.turns-1)+'.',{exact:false}).first().waitFor();
 if(source.shape==='tools')await view.locator('[data-history-tool-directory],[data-chat-activity-count]').first().waitFor();
 await page.evaluate(()=>document.fonts.ready);
 await settle(page);
 await view.hover();
 await page.mouse.wheel(0,-360);
 await delay(700);
 const spare=await view.evaluate(node=>Math.min(node.scrollTop,node.scrollHeight-node.clientHeight-node.scrollTop));
 assert(spare>=180,'no usable loaded range around the sample');
}

async function exercise(page){
 const view=viewport(page),start=await offset(view);
 for(const direction of [1,-1]){
  for(let step=0;step<3;step++){await page.mouse.wheel(0,direction*50);await delay(100);}
  await delay(250);
  if(direction===1)assert((await offset(view))-start>=100,'wheel input did not move the history');
 }
 assert(Math.abs((await offset(view))-start)<=1,'history did not return to its original offset');
}

export async function checkLoadedPaths(page,{manifest,out,build}){
 assert(manifest.homeId&&manifest.legacyPrepared);
 assert.deepEqual(manifest.sources.map(source=>source.shape),['short','long','tools']);
 const outcomes=[];
 for(const source of manifest.sources){
  assert(source.legacyId&&source.role==='legacy'&&source.provider==='codex');
  if(source.shape==='long')assert(source.decodedBytes>16*1024*1024);
  const result={stage:0,completed:0,passed:false};
  outcomes.push(result);
  try{
   await checkInstalledReadingPath(page,{
    out,build,isolatedHomeId:manifest.homeId,name:'reading-'+source.shape,kind:'loaded',repetitions:30,
    open:async(page,{iteration})=>{
     if(iteration===0){result.stage=1;await prepareViewport(page,source);}
     result.stage=2;
    },
    settle,exercise,
    verify:()=>{result.completed++;result.stage=result.completed===30?3:2;},
   });
   result.passed=true;
  }catch(error){
   result.failureLine=Number(String(error.stack).match(/reading-(?:paths|metrics|performance)\.mjs:(\d+):/)?.[1]??0);
   result.timeout=error.name==='TimeoutError';
  }
  await writeFile(join(out,'reading-paths.json'),JSON.stringify(outcomes));
 }
 assert(outcomes.every(result=>result.passed),'an installed reading path failed');
}

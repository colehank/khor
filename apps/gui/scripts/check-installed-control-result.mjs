import assert from 'node:assert/strict';
import {controlFailure,controlNumericVerdict} from './installed-gui/control-result.mjs';
import {summarizeInstalledControl} from './installed-gui/metrics.mjs';
import {readFile} from 'node:fs/promises';
import {controlNumericError} from './installed-gui/control-result.mjs';
const metrics={baselineFrameMs:15.599999999998545,frames:{n:50,p95:15.7,max:46.80000000000291},firstFeedbackMs:{n:30,p95:25}};
assert(controlNumericVerdict(metrics).passed);
assert(!controlNumericVerdict({...metrics,firstFeedbackMs:{n:30,p95:42}}).passed,'real wide-import feedback delay must still fail');
assert(!controlNumericVerdict({...metrics,frames:{n:50,p95:46.8,max:109.5}}).passed,'real wide-new frame delay must still fail');
assert(!controlNumericVerdict({...metrics,frames:{n:0,p95:null,max:null}}).passed);
const timeout=Object.assign(new Error('private-window-title'),{name:'TimeoutError',stack:'TimeoutError: private-window-title\n at run (C:\\private-home\\installed-gui\\glisse-exercise.mjs:34:7)\n at other (C:\\private-home\\other.mjs:2:3)'});
const failure=controlFailure(timeout,3,2);assert.deepEqual(failure,{stageCode:3,kindCode:1,iteration:2,locations:[{source:'glisse-exercise.mjs',line:34,column:7}]});assert(!JSON.stringify(failure).includes('private-'));
const trace={samples:[{stage:'frame',at:1,duration:metrics.baselineFrameMs},{stage:'input.down',at:5},{stage:'frame',at:10,duration:metrics.frames.max}]};
assert.equal(summarizeInstalledControl(trace).gapsOver3T,0,'equal 3T must not fail due only to floating subtraction');
// Execute the real control runner's failure flow: late numeric/capture trouble
// must not replace the original interaction timeout and its source location.
const source=await readFile(new URL('./installed-gui/performance.mjs',import.meta.url),'utf8'),start=source.indexOf('export async function checkInstalledControl'),end=source.indexOf('\nasync function railBaseline',start);
const output=[];let captureBroken=false;
const run=new Function('assert','native','controlState','clickExercise','begin','delay','collect','exerciseSpecialInputs','buttons','selected','finish','summarizeInstalledControl','controlFailure','controlNumericVerdict','controlNumericError','mkdir','writeFile','join','safe',source.slice(start,end).replace('export ','')+';return checkInstalledControl;')(
 assert,async()=>{},async()=>({entries:[{index:0,landing:'sessions'},{index:1,landing:'devices'}]}),()=>async()=>{throw timeout},async()=>{},async()=>{},async()=>{},async()=>{},()=>{},()=>{},async()=>{if(captureBroken)throw new Error('capture failed');return trace},summarizeInstalledControl,controlFailure,controlNumericVerdict,controlNumericError,async()=>{},async(_path,text)=>output.push(JSON.parse(text)),(...parts)=>parts.join('/'),value=>value);
const page={locator:()=>({filter(){return this},first(){return this},async waitFor(){}})};
await assert.rejects(run(page,{out:'isolated',build:{},name:'wide-main',selector:'main'}),error=>error===timeout&&error.controlFailure.stageCode===3&&error.controlFailure.iteration===0);
assert.equal(output.at(-1).failure.kindCode,1);assert.equal(output.at(-1).numeric.passed,false);
captureBroken=true;await assert.rejects(run(page,{out:'isolated',build:{},name:'wide-main',selector:'main'}),error=>error===timeout);assert.equal(output.at(-1).secondaryFailures[0].stageCode,7);
console.log('PASS control gates retain real latency failures, exact 3T arithmetic, and private-safe original failure locations');

export function summarizeInstalledControl(trace){
 const percentile=(values,q)=>values.length?[...values].sort((a,b)=>a-b)[Math.max(0,Math.ceil(values.length*q)-1)]:null;
 const stats=values=>({n:values.length,p50:percentile(values,.5),p95:percentile(values,.95),max:values.length?Math.max(...values):null});
 const events=trace.samples,inputs=events.filter(e=>e.stage==='input.down'||e.stage==='input.key'),frames=events.filter(e=>e.stage==='frame');
 const T=percentile(frames.filter(e=>!inputs.length||e.at<inputs[0].at).map(e=>e.duration),.5);
 const feedback=inputs.map((input,index)=>{
  const end=Math.min(input.at+1200,inputs[index+1]?.at??Infinity),range=events.filter(e=>e.at>=input.at&&e.at<end);
  const first=range.find(e=>e.stage==='lens.position'||(e.stage==='selection.commit'||e.stage==='selection.dom'));
  const drawn=first&&range.find(e=>e.stage==='frame'&&e.at>=first.at);
  return drawn?drawn.at-input.at:null;
 }).filter(value=>value!==null);
 const active=frames.filter(frame=>inputs.some(input=>frame.at>=input.at&&frame.at<input.at+1200)).map(e=>e.duration);
 return{baselineFrameMs:T,frames:stats(active),firstFeedbackMs:stats(feedback),gapsOver3T:T?active.filter(value=>value-3*T>1e-6).length:null};
}

export function installedControlActions(trace){
 const percentile=(values,q)=>values.length?[...values].sort((a,b)=>a-b)[Math.max(0,Math.ceil(values.length*q)-1)]:null;
 const stats=values=>({n:values.length,p50:percentile(values,.5),p95:percentile(values,.95),max:values.length?Math.max(...values):null});
 const events=trace.samples,inputs=events.filter(event=>event.stage==='input.down'||event.stage==='input.key');
 return inputs.map((input,index)=>{
  const end=Math.min(inputs[index+1]?.at??Infinity,input.at+1200),range=events.filter(event=>event.at>=input.at&&event.at<end),up=range.find(event=>event.stage==='input.up');
  const reference=input.stage==='input.key'?input.at:up?.at,commit=range.find(event=>(event.stage==='selection.commit'||event.stage==='selection.dom')&&(reference===undefined||event.at>=reference));
  const drawn=commit&&range.find(event=>event.stage==='frame'&&event.at>=commit.at),lens=range.filter(event=>event.stage==='lens.position').map(event=>({x:event.x,at:event.at}));
  const released=up&&[...lens].reverse().find(event=>event.at<=up.at),last=lens.at(-1),after=up?lens.filter(event=>event.at>=up.at).map(event=>event.x):[];
  const backtrack=released&&last&&after.length?last.x>=released.x?Math.max(0,released.x-Math.min(...after)):Math.max(0,Math.max(...after)-released.x):null;
  return{input:input.request,inputType:input.stage,phase:index===0?'first-interaction':'repeat',confirmationMs:reference!==undefined&&commit?commit.at-reference:null,confirmedFrameMs:reference!==undefined&&drawn?drawn.at-reference:null,backtrackPx:backtrack,frames:stats(range.filter(event=>event.stage==='frame').map(event=>event.duration)),resizes:range.filter(event=>event.stage==='control.resize').length,mounts:range.filter(event=>event.stage==='control.mount').length,unmounts:range.filter(event=>event.stage==='control.unmount').length};
 });
}

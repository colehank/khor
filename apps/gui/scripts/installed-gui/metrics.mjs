export function summarizeInstalledControl(trace){
 const percentile=(values,q)=>values.length?[...values].sort((a,b)=>a-b)[Math.max(0,Math.ceil(values.length*q)-1)]:null;
 const stats=values=>({n:values.length,p50:percentile(values,.5),p95:percentile(values,.95),max:values.length?Math.max(...values):null});
 const events=trace.samples,inputs=events.filter(e=>e.stage==='input.down'),frames=events.filter(e=>e.stage==='frame');
 const T=percentile(frames.filter(e=>!inputs.length||e.at<inputs[0].at).map(e=>e.duration),.5);
 const feedback=inputs.map((input,index)=>{
  const end=Math.min(input.at+1200,inputs[index+1]?.at??Infinity),range=events.filter(e=>e.at>=input.at&&e.at<end);
  const first=range.find(e=>e.stage==='lens.position'||e.stage==='selection.commit');
  const drawn=first&&range.find(e=>e.stage==='frame'&&e.at>=first.at);
  return drawn?drawn.at-input.at:null;
 }).filter(value=>value!==null);
 const active=frames.filter(frame=>inputs.some(input=>frame.at>=input.at&&frame.at<input.at+1200)).map(e=>e.duration);
 return{baselineFrameMs:T,frames:stats(active),firstFeedbackMs:stats(feedback),gapsOver3T:T?active.filter(value=>value>3*T).length:null};
}

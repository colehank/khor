// An isolated stream-json CLI. No network, account or model turn.
const fs=require('node:fs'),path=require('node:path');
const args=process.argv.slice(2),home=process.env.CLAUDE_CONFIG_DIR;
if(args[0]==='--version'){console.log('9.99.1 (Claude Code)');process.exit(0);}
if(args.join(' ')==='auth status')process.exit(0);
const at=args.indexOf('--resume');
if(at<0)process.exit(2);
const transcript=args[at+1];
if(!path.isAbsolute(transcript)||!fs.existsSync(transcript))process.exit(3);
const sessionId=path.basename(transcript,'.jsonl');
if(JSON.parse(fs.readFileSync(transcript,'utf8').split('\n')[0]).sessionId!==sessionId)process.exit(4);
const file=path.join(home,'sessions',process.pid+'.json');
fs.writeFileSync(file,JSON.stringify({pid:process.pid,sessionId}));
fs.writeFileSync(path.join(home,'launch.json'),JSON.stringify({sessionId,cwd:process.cwd()}));
require('node:readline').createInterface({input:process.stdin}).on('line',line=>{
  const request=JSON.parse(line);
  if(request.type==='control_request')console.log(JSON.stringify({type:'control_response',response:{subtype:'success',request_id:request.request_id,response:{models:[],pid:process.pid}}}));
  else fs.writeFileSync(path.join(home,'unexpected-turn'),request.type);
});

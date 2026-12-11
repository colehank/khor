"""Passive resource telemetry; executes the supplied build exactly once."""
import datetime,json,os,re,subprocess,sys,threading,time
from pathlib import Path
from urllib.request import Request,urlopen

stop=threading.Event();samples=[];check_id=None
path=Path(os.environ['RUNNER_TEMP'])/'mac-resources.jsonl'
url='https://api.github.com/repos/'+os.environ['GITHUB_REPOSITORY']+'/check-runs'
token=os.environ['GH_TOKEN']
def api(method,endpoint,value):
    request=Request(endpoint,data=json.dumps(value).encode(),method=method,headers={'Authorization':'Bearer '+token,'Accept':'application/vnd.github+json','X-GitHub-Api-Version':'2022-11-28','Content-Type':'application/json'})
    with urlopen(request,timeout=10) as response:return json.load(response)
def read(args):
    try:return subprocess.check_output(args,text=True,timeout=5).strip()
    except (subprocess.SubprocessError,OSError):return 'unavailable'
def sample():
    rows=[]
    for line in read(['ps','-A','-o','pid=,ppid=,rss=,comm=']).splitlines():
        parts=line.split(None,3)
        if len(parts)==4 and any(name in parts[3].lower() for name in ['rustc','cargo','/ld','runner.worker']):
            rows.append({'pid':parts[0],'parent':parts[1],'rss_kib':int(parts[2]),'program':parts[3]})
    value={'at':datetime.datetime.now(datetime.timezone.utc).isoformat(),'memory_bytes':read(['sysctl','-n','hw.memsize']),'swap':read(['sysctl','vm.swapusage']),'vm_stat':read(['vm_stat']),'processes':sorted(rows,key=lambda p:p['rss_kib'],reverse=True)[:10]}
    samples.append(value)
    with path.open('a') as stream:stream.write(json.dumps(value)+'\n')
    return value
def publish(conclusion=None):
    global check_id
    payload={'output':{'title':'Passive Intel Mac build resource observations','summary':'Build parameters and assertions are unchanged. This check stores telemetry only.','text':'```json\n'+json.dumps(samples[-12:],indent=2)+'\n```'}}
    try:
        if check_id is None:
            payload.update(name='Intel Mac resource observations',head_sha=os.environ['GITHUB_SHA'],status='in_progress')
            check_id=api('POST',url,payload)['id'];print('Resource observation check:',check_id,flush=True)
        else:
            if conclusion:payload.update(status='completed',conclusion='neutral',completed_at=datetime.datetime.now(datetime.timezone.utc).isoformat())
            api('PATCH',url+'/'+str(check_id),payload)
    except Exception as error:print('Resource telemetry update unavailable:',type(error).__name__,flush=True)
sample();publish()
if check_id is None:raise RuntimeError('Persistent resource telemetry must be ready before compiling')
def observe():
    while not stop.wait(60):
        sample();publish()
worker=threading.Thread(target=observe,daemon=True);worker.start()
result=None
try:
    child_env={key:value for key,value in os.environ.items() if key not in {'GH_TOKEN','GITHUB_TOKEN'}}
    result=subprocess.run(sys.argv[1:],env=child_env)
finally:
    stop.set();worker.join(timeout=12)
    if not worker.is_alive():sample();publish('complete')
if result is None:raise SystemExit(1)
raise SystemExit(result.returncode)

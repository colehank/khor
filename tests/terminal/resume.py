#!/usr/bin/env python3
"""Resume after the real Shell echo, then abruptly lose the controller process."""
import json
import os
from pathlib import Path
import select
import subprocess
import sys
import time

if not __debug__:raise RuntimeError('acceptance assertions require Python without -O')
peer,node,host=[str(Path(x).resolve()) for x in sys.argv[1:4]]
root=Path(sys.argv[4]).resolve();root.mkdir(mode=0o700);os.umask(0o077)
mode=sys.argv[5] if len(sys.argv)>5 else 'kill'
if mode not in ['kill','eof','kill-readers']:raise RuntimeError('mode must be kill|eof|kill-readers')
children,buffers=[],{}
completed=0

def run(binary,*args):
    r=subprocess.run([binary,*map(str,args)],capture_output=True,timeout=10)
    if r.returncode:raise RuntimeError(f'{Path(binary).name} {args[0]}: {r.stderr.decode()}')
    return [json.loads(x) for x in r.stdout.splitlines()]

def launch(binary,*args):
    log=(root/f'process-{len(children)}.stderr').open('wb')
    p=subprocess.Popen([binary,*map(str,args)],stdin=subprocess.PIPE,stdout=subprocess.PIPE,stderr=log)
    log.close();children.append(p);buffers[p.pid]=b'';return p

def receive(p):
    end=time.monotonic()+8
    while b'\n' not in buffers[p.pid]:
        left=end-time.monotonic()
        if left<=0 or not select.select([p.stdout],[],[],left)[0]:raise TimeoutError('missing terminal reply')
        data=os.read(p.stdout.fileno(),262144)
        if not data:raise RuntimeError(f'terminal closed at attempt {completed+1}, exit={p.wait(timeout=5)}')
        buffers[p.pid]+=data
    line,buffers[p.pid]=buffers[p.pid].split(b'\n',1);return json.loads(line)

def act(p,value):p.stdin.write((json.dumps(value)+'\n').encode());p.stdin.flush();return receive(p)

runtime=root/'runtime';runtime.mkdir(mode=0o700);session=None
try:
    launch(node,'serve',runtime,host)
    end=time.monotonic()+8
    while not (runtime/'node.json').exists():
        if time.monotonic()>end:raise TimeoutError('Node startup')
        time.sleep(.02)
    session=run(node,'request',runtime,json.dumps({'Create':{'request':'resume','cwd':str(root),'program':'/bin/sh','args':['-i']}}))[0]['value']
    a,b=root/'a',root/'b'
    aid,bid=[run(peer,'init',d)[0]['id'] for d in [a,b]]
    run(peer,'pair',a,bid);run(peer,'pair',b,aid)
    run(peer,'grant-terminal',b,runtime,aid,session['id'],'write')
    server=launch(peer,'serve-terminal',b,'127.0.0.1:0',runtime);address=receive(server)['addresses'][0]
    readers=[]
    if mode=='kill-readers':
        for index in range(2):
            reader=launch(peer,'terminal',a,'127.0.0.1:0',bid,address,session['id'],session['generation'],f'reader-{index}','read')
            assert receive(reader)['ok'];readers.append(reader)
    cursor=0
    for index in range(32):
        client=launch(peer,'terminal',a,'127.0.0.1:0',bid,address,session['id'],session['generation'],'same-view','resume')
        attached=receive(client);assert attached['ok'] and attached['value']['session']['shell_pid']==session['shell_pid']
        command=f"printf 'ROUND_%s\\n' \"$(({1000+index}))\"\n".encode()
        assert act(client,{'op':'input','request':str(index+1),'bytes':list(command)})['ok']
        marker=f'ROUND_{1000+index}'.encode();end=time.monotonic()+5
        while True:
            output=act(client,{'op':'read','cursor':cursor});assert output['ok'];value=output['value']
            if marker in bytes(value['bytes']):cursor=value['next'];break
            if time.monotonic()>end:raise TimeoutError('actual Shell echo missing')
            time.sleep(.01)
        if mode.startswith('kill'):client.kill();client.wait(timeout=5)
        else:client.stdin.close();assert client.wait(timeout=5)==0
        for reader in readers:assert act(reader,{'op':'read','cursor':cursor})['ok']
        completed+=1;time.sleep(.03)
    report={'passed':True,'mode':mode,'completed':completed,'readers':len(readers),'scope':'32 resumes of one actual Shell; each controller leaves only after matching echo'}
    (root/'result.json').write_text(json.dumps(report)+'\n');print(json.dumps(report))
except Exception:
    report={'passed':False,'mode':mode,'completed':completed,'failed_attempt':completed+1}
    (root/'result.json').write_text(json.dumps(report)+'\n');print(json.dumps(report),flush=True)
    raise
finally:
    if session:
        try:run(node,'request',runtime,json.dumps({'End':{'session':session['id'],'generation':session['generation']}}))
        except Exception:pass
    for child in children:
        if child.poll() is None:child.kill();child.wait(timeout=5)

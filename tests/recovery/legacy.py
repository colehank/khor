#!/usr/bin/env python3
"""Real old/new binaries: TLS ALPN fallback precedes any status/catalog request."""
import json
import os
from pathlib import Path
import select
import signal
import socket
import subprocess
import sys
import time

if not __debug__: raise RuntimeError('run without Python -O')
new,old=map(lambda s:str(Path(s).resolve()),sys.argv[1:3])
root=Path(sys.argv[3]).resolve();runtime=Path(sys.argv[4]).resolve();root.mkdir(mode=0o700);runtime.mkdir(mode=0o700);os.umask(0o077)
children=[];buffers={};passed=[]
optional=socket.socket();optional.bind(('127.0.0.1',0));optional.listen()
profile=runtime/'auto.json';profile.write_text(json.dumps({'mode':'auto_direct_relay','relay_url':'http://127.0.0.1:%s/'%optional.getsockname()[1]}))

def command(binary,*args,auto=False):return [binary,*(['--network',str(profile)] if auto else []),*map(str,args)]
def launch(argv):
    log=(root/f'process-{len(children)}.stderr').open('wb')
    p=subprocess.Popen(argv,stdin=subprocess.PIPE,stdout=subprocess.PIPE,stderr=log);log.close()
    children.append(p);buffers[p.pid]=b'';return p

def receive(p,within=7):
    end=time.monotonic()+within
    while b'\n' not in buffers[p.pid]:
        left=end-time.monotonic()
        if left<=0 or not select.select([p.stdout],[],[],left)[0]:raise TimeoutError('legacy business response missing')
        data=os.read(p.stdout.fileno(),1024*1024)
        if not data:raise RuntimeError('peer closed')
        buffers[p.pid]+=data
    line,buffers[p.pid]=buffers[p.pid].split(b'\n',1);return json.loads(line)

def run(binary,*args,auto=False):
    result=subprocess.run(command(binary,*args,auto=auto),capture_output=True,timeout=9)
    assert result.returncode==0,result.stderr.decode()
    return [json.loads(line) for line in result.stdout.splitlines()]

try:
    for caller_binary,server_binary,caller_auto,server_auto,label in [(new,old,True,False,'auto-to-old'),(old,new,False,True,'old-to-new-auto')]:
        caller,server=[runtime/(label+'-'+n) for n in ['caller','server']]
        aid=run(caller_binary,'init',caller)[0]['id'];bid=run(server_binary,'init',server)[0]['id']
        run(caller_binary,'pair',caller,bid);run(server_binary,'pair',server,aid)
        serving=launch(command(server_binary,'serve',server,'127.0.0.1:0',auto=server_auto));address=receive(serving)['addresses'][0]
        for op in ['probe','catalog']:
            reply=run(caller_binary,op,caller,'127.0.0.1:0',bid,address,auto=caller_auto)[0]
            assert reply['ok'] and reply['reply']['node']==bid and reply['reply']['subject']==aid
            if op=='catalog': assert reply['reply']['entries']==[]
            passed.append(label+'-'+op)
        active=launch(command(caller_binary,'probe',caller,'127.0.0.1:0',bid,address,'2','500',auto=caller_auto))
        assert receive(active)['ok']
        run(server_binary,'revoke',server,aid)
        try: receive(active);raise AssertionError('revoked peer obtained another status')
        except RuntimeError: pass
        assert active.wait(timeout=7)!=0
        denied=subprocess.run(command(caller_binary,'catalog',caller,'127.0.0.1:0',bid,address,auto=caller_auto),capture_output=True,timeout=8)
        assert denied.returncode!=0 and not denied.stdout,'ALPN fallback swallowed authorization failure'
        passed.append(label+'-revocation')
    result={'passed':True,'cases':passed,'old_protocol':'status/catalog JSON over khor/status/1','failed_operation_probes':0}
    (root/'results.json').write_text(json.dumps(result,indent=2)+'\n');print(json.dumps(result))
finally:
    optional.close()
    for p in reversed(children):
        if p.poll() is None:
            p.send_signal(signal.SIGINT)
            try:p.wait(timeout=7)
            except subprocess.TimeoutExpired:p.kill();p.wait(timeout=3)

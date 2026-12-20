#!/usr/bin/env python3
"""Actual prior peer executable validates upgrade and explicit rollback compatibility."""
import json
import os
from pathlib import Path
import select
import signal
import subprocess
import sys

if not __debug__:
    raise RuntimeError('run without Python -O; assertions are acceptance checks')

old, new, root = sys.argv[1:]
root = Path(root); root.mkdir(mode=0o700); os.umask(0o077)
children=[]
def run(binary,*args,success=True):
    result=subprocess.run([binary,*map(str,args)],capture_output=True,timeout=15)
    if (result.returncode==0)!=success:raise RuntimeError(result.stderr.decode())
    return [json.loads(line) for line in result.stdout.splitlines()]
def serve(binary,data):
    process=subprocess.Popen([binary,'serve',str(data),'127.0.0.1:0'],stdout=subprocess.PIPE,stderr=subprocess.PIPE)
    children.append(process)
    if not select.select([process.stdout],[],[],10)[0]:raise TimeoutError('peer startup')
    return process,json.loads(process.stdout.readline())['addresses'][0]
def stop(process):
    process.send_signal(signal.SIGINT);process.wait(timeout=10)
try:
    a,b=root/'a',root/'b'
    aid=run(old,'init',a)[0]['id'];bid=run(old,'init',b)[0]['id']
    run(old,'pair',a,bid);run(old,'pair',b,aid)
    service,address=serve(old,b)
    assert run(new,'probe',a,'127.0.0.1:0',bid,address)[0]['reply']['node']==bid
    stop(service)
    # Explicit administrative operation upgrades the local schema.
    run(new,'pair',b,aid)
    assert json.loads((b/'peers.json').read_text())['version']==2
    run(new,'rollback-pairing',b)
    record=json.loads((b/'peers.json').read_text())
    assert record['version']==1 and 'admissions' not in record
    service,address=serve(old,b)
    assert run(new,'probe',a,'127.0.0.1:0',bid,address)[0]['reply']['node']==bid
    stop(service)
    assert run(old,'id',b)[0]['id']==bid
    print(json.dumps({'passed':['actual_v1_gateway_upgrade','explicit_v1_rollback_without_identity_rotation']}))
finally:
    for child in children:
        if child.poll() is None:child.kill();child.wait(timeout=5)

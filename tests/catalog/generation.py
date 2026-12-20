#!/usr/bin/env python3
"""Linux lock-controlled preview/edit race against the real grant CLI."""
import fcntl
import json
import os
from pathlib import Path
import secrets
import select
import signal
import subprocess
import sys
import time

if not __debug__:
    raise RuntimeError('run without Python -O; assertions are acceptance checks')

peer, fixture = sys.argv[1:]
root=Path(fixture);root.mkdir(mode=0o700);os.umask(0o077)
children=[]
def run(*args):
    result=subprocess.run([peer,*map(str,args)],capture_output=True,timeout=15)
    if result.returncode:raise RuntimeError(result.stderr.decode())
    return json.loads(result.stdout.splitlines()[0])
try:
    owner,visitor=root/'owner',root/'visitor'
    owner_id=run('init',owner)['id'];visitor_id=run('init',visitor)['id']
    run('pair',owner,visitor_id);run('pair',visitor,owner_id)
    service=subprocess.Popen([peer,'serve',str(owner),'127.0.0.1:0'],stdout=subprocess.PIPE,stderr=subprocess.PIPE)
    children.append(service)
    assert select.select([service.stdout],[],[],10)[0]
    address=json.loads(service.stdout.readline())['addresses'][0]
    source=root/'source';source.write_text('private content')
    run('publish-resource',owner,'file','target',source)
    with (owner/'catalog-admin.lock').open('r+b') as lock:
        fcntl.flock(lock,fcntl.LOCK_EX)
        grant=subprocess.Popen([peer,'grant-resource',str(owner),'file','target',visitor_id,'60000'],stdout=subprocess.PIPE,stderr=subprocess.PIPE)
        children.append(grant)
        deadline=time.monotonic()+10
        while True:
            if grant.poll() is not None:raise RuntimeError('grant did not wait for policy edit lock')
            channel=Path(f'/proc/{grant.pid}/wchan').read_text().strip()
            if channel in ('hrtimer_nanosleep','do_nanosleep'):break
            if time.monotonic()>deadline:raise TimeoutError('grant did not reach serialized edit')
            time.sleep(.005)
        # Apply the same replacement transaction while we own the serialization lock.
        record=json.loads((owner/'catalog.json').read_text())
        publication=record['publications'][0]
        publication['generation']=secrets.token_hex(32);publication['grants']=[]
        temporary=owner/'replacement.json';temporary.write_text(json.dumps(record))
        temporary.replace(owner/'catalog.json')
        fcntl.flock(lock,fcntl.LOCK_UN)
    stdout,stderr=grant.communicate(timeout=15)
    assert grant.returncode!=0 and b'publication changed' in stderr, (grant.returncode,stderr)
    response=run('catalog',visitor,'127.0.0.1:0',owner_id,address)['reply']
    assert response['sources_confirmed'] and response['entries']==[]
    print(json.dumps({'passed':['replacement_between_preview_and_edit_rejects_grant']}))
finally:
    for child in reversed(children):
        if child.poll() is None:
            child.send_signal(signal.SIGINT)
            try:child.wait(timeout=5)
            except subprocess.TimeoutExpired:child.kill();child.wait()

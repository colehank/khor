#!/usr/bin/env python3
"""Real PTY + real authenticated QUIC. Only fresh private fixture directories."""
import json
import os
from pathlib import Path
import select
import signal
import subprocess
import sys
import time

if not __debug__:
    raise RuntimeError('run without Python -O; assertions are acceptance checks')

peer, node, host_binary = [str(Path(x).resolve()) for x in sys.argv[1:4]]
root = Path(sys.argv[4]).resolve()
root.mkdir(mode=0o700)
os.umask(0o077)
children, buffers, sessions, passed = [], {}, [], []

def run(binary, *args, success=True):
    r = subprocess.run([binary, *map(str,args)], capture_output=True, timeout=15)
    if (r.returncode == 0) != success:
        raise RuntimeError(f'{Path(binary).name} {args[0]} exit {r.returncode}: {r.stderr.decode()}')
    return [json.loads(x) for x in r.stdout.splitlines()]

def launch(binary, *args):
    log = (root / f'process-{len(children)}.stderr').open('wb')
    p = subprocess.Popen([binary, *map(str,args)], stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=log)
    log.close(); children.append(p); buffers[p.pid] = b''
    return p

def receive(p, within=10):
    end=time.monotonic()+within
    while b'\n' not in buffers[p.pid]:
        remaining=end-time.monotonic()
        if remaining<=0 or not select.select([p.stdout],[],[],remaining)[0]: raise TimeoutError('missing CLI reply')
        data=os.read(p.stdout.fileno(),262144)
        if not data: raise RuntimeError(f'CLI closed: {p.wait(timeout=5)}')
        buffers[p.pid]+=data
    line,buffers[p.pid]=buffers[p.pid].split(b'\n',1)
    return json.loads(line)

def act(p, value):
    p.stdin.write((json.dumps(value)+'\n').encode());p.stdin.flush()
    return receive(p)

def denied_or_closed(p,value):
    if p.poll() is not None:
        assert p.returncode!=0
        return
    try:
        reply=act(p,value)
    except (BrokenPipeError,RuntimeError):
        assert p.wait(timeout=5)!=0
        return
    assert not reply['ok']

def stop(p):
    if p.poll() is None:
        p.send_signal(signal.SIGINT)
        p.wait(timeout=10)

def view(data, target, address, session, attachment='owner-view', mode='write'):
    return launch(peer,'terminal',data,'127.0.0.1:0',target,address,session['id'],session['generation'],attachment,mode)

runtime=root/'runtime';runtime.mkdir(mode=0o700)
try:
    serving_node=launch(node,'serve',runtime,host_binary)
    end=time.monotonic()+10
    while not (runtime/'node.json').exists():
        if time.monotonic()>end: raise TimeoutError('node startup')
        time.sleep(.02)
    created=run(node,'request',runtime,json.dumps({'Create':{'request':'catalog1','cwd':str(root),'program':'/bin/sh','args':['-i']}}))[0]
    assert created['ok']; session=created['value'];sessions.append(session)
    a,b,c=[root/x for x in ['a','b','c']]
    aid,bid,cid=[run(peer,'init',d)[0]['id'] for d in [a,b,c]]
    for d,i in [(a,bid),(b,aid),(c,bid),(b,cid)]:run(peer,'pair',d,i)
    run(peer,'grant-terminal',b,runtime,aid,session['id'],'read')
    service=launch(peer,'serve-terminal',b,'127.0.0.1:0',runtime)
    address=receive(service)['addresses'][0]
    def catalog(data):
        return run(peer,'catalog',data,'127.0.0.1:0',bid,address)[0]['reply']['entries']
    # Legacy pairing records remain readable without discovery writes.
    pairing=json.loads((b/'peers.json').read_text())
    pairing.pop('admissions',None);pairing['version']=1
    (b/'peers.json').write_text(json.dumps(pairing))
    run(peer,'grant-terminal',b,runtime,aid,session['id'],'read')
    legacy=json.loads((b/'peers.json').read_text())
    assert legacy['version']==1 and 'admissions' not in legacy
    entries=catalog(a)
    assert len(entries)==1 and entries[0]['resource']==session['id']
    assert entries[0]['kind']=='session' and entries[0]['capability']=='view'
    assert entries[0]['availability']=='available'
    assert catalog(c)==[]
    passed.append('authenticated_subject_filtered_live_session')
    from concurrent.futures import ThreadPoolExecutor
    did=run(peer,'init',root/'d')[0]['id']
    def unrelated_updates():
        for _ in range(8):
            run(peer,'pair',b,did)
            run(peer,'revoke',b,did)
    def stable_reader():
        for _ in range(8):
            observed=catalog(a)
            assert len(observed)==1 and observed[0]['resource']==session['id']
    with ThreadPoolExecutor(max_workers=2) as executor:
        updates=executor.submit(unrelated_updates)
        reads=executor.submit(stable_reader)
        updates.result(); reads.result()
    passed.append('unrelated_policy_updates_preserve_reader')
    run(peer,'grant-terminal',b,runtime,aid,session['id'],'write')
    assert {entry['capability'] for entry in catalog(a)}=={'view','input'}
    assert 'admissions' not in json.loads((b/'peers.json').read_text())
    input_entry=next(entry for entry in catalog(a) if entry['capability']=='input')
    assert input_entry.get('writer_attached') is False
    run(peer,'revoke-terminal',b,aid,session['id'])
    assert catalog(a)==[]
    run(peer,'grant-terminal',b,runtime,cid,session['id'],'read')
    assert len(catalog(c))==1 and catalog(a)==[]
    passed.append('fresh_policy_grant_change_revocation_and_other_subject')
    stop(serving_node)
    entries=catalog(c)
    assert entries and entries[0]['availability']=='unknown'
    passed.append('ipc_failure_is_unknown')
    serving_node=launch(node,'serve',runtime,host_binary)
    end=time.monotonic()+10
    while True:
        try:
            if run(node,'request',runtime,'"Ping"')[0]['ok']:break
        except Exception:
            if time.monotonic()>end:raise
            time.sleep(.02)
    run(node,'request',runtime,json.dumps({'End':{'session':session['id'],'generation':session['generation']}}))
    print(json.dumps({'passed':passed}))
finally:
    for session in sessions:
        try:run(node,'request',runtime,json.dumps({'End':{'session':session['id'],'generation':session['generation']}}))
        except Exception:pass
    for p in reversed(children):
        try: stop(p)
        except Exception:
            p.kill();p.wait()

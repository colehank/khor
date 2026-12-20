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

try:
    a,b,c=[root/x for x in ['a','b','c']]
    aid,bid,cid=[run(peer,'init',d)[0]['id'] for d in [a,b,c]]
    for d,i in [(a,bid),(b,aid),(c,bid),(b,cid)]:run(peer,'pair',d,i)
    document=root/'private-document';document.write_text('CONTENT-MUST-NOT-SYNC')
    counter=root/'quota-counter';counter.write_text('17')
    service=launch(peer,'serve',b,'127.0.0.1:0'); address=receive(service)['addresses'][0]
    for kind,source in [('file',document),('agent',Path('/bin/sh')),('quota',counter)]:
        run(peer,'publish-resource',b,kind,'same-id',source)
    legacy=json.loads((b/'peers.json').read_text());legacy.pop('admissions',None);legacy['version']=1
    (b/'peers.json').write_text(json.dumps(legacy))
    run(peer,'grant-resource',b,'file','same-id',aid,60000)
    run(peer,'grant-resource',b,'quota','same-id',aid,60000)
    run(peer,'grant-resource',b,'agent','same-id',cid,60000)
    def catalog(data):return run(peer,'catalog',data,'127.0.0.1:0',bid,address)[0]['reply']['entries']
    run(peer,'init',b)
    run(peer,'id',b)
    duplicate=launch(peer,'serve',b,'127.0.0.1:0')
    assert duplicate.wait(timeout=10)!=0
    entries=catalog(a)
    assert {e['kind'] for e in entries}=={'file','quota'}
    assert 'CONTENT-MUST-NOT-SYNC' not in json.dumps(entries) and str(root) not in json.dumps(entries)
    assert next(e for e in entries if e['kind']=='quota')['amount']==17
    agent=catalog(c);assert len(agent)==1 and agent[0]['kind']=='agent'
    assert agent[0]['availability']=='unknown' and agent[0]['evidence']=='executable_present'
    replacement=root/'replacement-counter';replacement.write_text('23');replacement.replace(counter)
    assert next(e for e in catalog(a) if e['kind']=='quota')['amount']==23
    unrelated=root/'unrelated-number';unrelated.write_text('999999')
    counter.unlink();counter.symlink_to(unrelated)
    protected=next(e for e in catalog(a) if e['kind']=='quota')
    assert 'amount' not in protected and protected['availability']!='available'
    counter.unlink();counter.write_text('17')
    counter.write_text('0'); quota=next(e for e in catalog(a) if e['kind']=='quota')
    assert quota['availability']=='unavailable' and quota['amount']==0
    counter.write_text('invalid');quota=next(e for e in catalog(a) if e['kind']=='quota')
    assert quota['availability']=='unknown' and 'amount' not in quota
    document.unlink();assert next(e for e in catalog(a) if e['kind']=='file')['availability']=='unavailable'
    document.write_text('REPLACEMENT')
    run(peer,'publish-resource',b,'file','same-id',document)
    assert {e['kind'] for e in catalog(a)}=={'quota'}
    run(peer,'grant-resource',b,'quota','same-id',aid,0)
    assert catalog(a)==[]
    run(peer,'grant-resource',b,'file','same-id',aid,300)
    time.sleep(.4);assert catalog(a)==[]
    # Removing admission and admitting the same identity cannot revive old grants.
    run(peer,'grant-resource',b,'file','same-id',aid,60000)
    run(peer,'revoke',b,aid)
    run(peer,'pair',b,aid)
    assert catalog(a)==[]
    run(peer,'grant-resource',b,'file','same-id',aid,0)
    # A gateway restart invalidates old temporary publication grants.
    stop(service)
    before_pairing=(b/'peers.json').read_bytes()
    run(peer,'grant-resource',b,'file','same-id',aid,60000,success=False)
    run(peer,'grant-resource',b,'file','missing',aid,60000,success=False)
    assert (b/'peers.json').read_bytes()==before_pairing
    service=launch(peer,'serve',b,'127.0.0.1:0');address=receive(service)['addresses'][0]
    assert catalog(c)==[]
    # Corrupt independent metadata cannot prevent authenticated status startup.
    stop(service)
    metadata=(b/'catalog.json').read_bytes()
    (b/'catalog.json').write_text('invalid-json')
    service=launch(peer,'serve',b,'127.0.0.1:0');address=receive(service)['addresses'][0]
    assert run(peer,'probe',a,'127.0.0.1:0',bid,address)[0]['reply']['node']==bid
    degraded=run(peer,'catalog',a,'127.0.0.1:0',bid,address)[0]['reply']
    assert degraded['entries']==[] and degraded['sources_confirmed'] is False
    stop(service);(b/'catalog.json').write_bytes(metadata)
    service=launch(peer,'serve',b,'127.0.0.1:0');address=receive(service)['addresses'][0]
    # Large metadata workload backed by a real file, with concurrent unrelated grants.
    for index in range(509):
        resource=f'bulk-{index:03}'+'x'*120
        run(peer,'publish-resource',b,'file',resource,document)
        run(peer,'grant-resource',b,'file',resource,aid,600000)
    from concurrent.futures import ThreadPoolExecutor
    def reader():
        for _ in range(6):
            entries=catalog(a)
            assert len(entries)==509 and all(e['kind']=='file' for e in entries)
    def updater():
        for _ in range(6):
            run(peer,'grant-resource',b,'file',('bulk-000'+'x'*120),cid,60000)
            run(peer,'grant-resource',b,'file',('bulk-000'+'x'*120),cid,0)
    with ThreadPoolExecutor(max_workers=2) as executor:
        reads=executor.submit(reader); updates=executor.submit(updater)
        reads.result();updates.result()
    run(peer,'grant-resource',b,'file',('bulk-000'+'x'*120),aid,0)
    assert len(catalog(a))==508
    print(json.dumps({'passed':['real_sources_kind_scope','quota_unknown_exhausted','replacement_revoke_expiry','metadata_contains_no_content_credentials_or_paths','large_real_source_snapshot_with_unrelated_grants_and_revocation']}))
finally:
    for p in reversed(children):
        try:stop(p)
        except Exception:p.kill();p.wait()

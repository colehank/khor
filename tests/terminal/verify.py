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
    created=run(node,'request',runtime,json.dumps({'Create':{'request':'terminal1','cwd':str(root),'program':'/bin/sh','args':['-i']}}))[0]
    assert created['ok']; session=created['value'];sessions.append(session)
    a,b,c=[root/x for x in ['a','b','c']]
    aid,bid,cid=[run(peer,'init',d)[0]['id'] for d in [a,b,c]]
    for d,i in [(a,bid),(b,aid),(c,bid),(b,cid)]:run(peer,'pair',d,i)
    service=launch(peer,'serve-terminal',b,'127.0.0.1:0',runtime)
    address=receive(service)['addresses'][0]
    status=launch(peer,'serve',b,'127.0.0.1:0')
    status_address=receive(status)['addresses'][0]
    status_view=view(a,bid,status_address,session)
    assert status_view.wait(timeout=10)!=0
    stop(status)
    passed.append('status_service_rejects_terminal_alpn')
    # Different identity/data directory must not make a second writer gateway.
    duplicate=launch(peer,'serve-terminal',c,'127.0.0.1:0',runtime)
    assert duplicate.wait(timeout=5)!=0
    p=view(a,bid,address,session)
    assert not receive(p)['ok'];assert p.wait(timeout=5)!=0
    passed.append('pairing_alone_does_not_authorize_terminal')
    run(peer,'grant-terminal',b,runtime,aid,session['id'],'read')
    reader=view(a,bid,address,session,mode='read');assert receive(reader)['ok']
    assert act(reader,{'op':'read','cursor':0})['ok']
    reader.stdin.write((json.dumps({'op':'input','request':'1','bytes':[65]})+'\n').encode());reader.stdin.flush()
    assert reader.wait(timeout=5)!=0
    run(peer,'grant-terminal',b,runtime,aid,session['id'],'write')
    for stale in [dict(session,id='missing-session'),dict(session,generation='stale-generation')]:
        denied=view(a,bid,address,stale);assert not receive(denied)['ok'];assert denied.wait(timeout=5)!=0
    assert not (b/'terminal-missing-session.lock').exists()
    writer=view(a,bid,address,session);attached=receive(writer);assert attached['ok']
    assert attached['value']['session']['shell_pid']==session['shell_pid']
    other=view(a,bid,address,session);assert not receive(other)['ok'];assert other.wait(timeout=5)!=0
    other=view(a,bid,address,session,attachment='different');assert not receive(other)['ok'];assert other.wait(timeout=5)!=0
    run(peer,'grant-terminal',b,runtime,cid,session['id'],'write',success=False)
    passed.append('exclusive_gateway_and_subject_attachment_competition')
    counter=root/'counter'
    command=f"printf X >> '{counter}'; printf 'P22_%s\\n' \"$((23+19))\"\n".encode()
    # Do not read the input result: observe the real side effect, disconnect,
    # then recover by querying that original request, never by retransmitting.
    writer.stdin.write((json.dumps({'op':'input','request':'100','bytes':list(command)})+'\n').encode());writer.stdin.flush()
    end=time.monotonic()+5
    while not counter.exists():
        if time.monotonic()>end: raise TimeoutError('input side effect missing')
        time.sleep(.01)
    writer.kill();writer.wait(timeout=5)
    writer=view(a,bid,address,session,mode='resume');assert receive(writer)['ok']
    for _ in range(100):
        receipt=act(writer,{'op':'receipt','request':'100'})
        if receipt['ok'] and receipt['value']['state']=='delivered':break
        time.sleep(.02)
    else:raise RuntimeError('receipt not published')
    assert counter.read_bytes()==b'X'
    assert act(writer,{'op':'input','request':'100','bytes':list(command)})['ok']
    assert counter.read_bytes()==b'X'
    for _ in range(100):
        output=act(writer,{'op':'read','cursor':0});assert output['ok']
        if 'P22_42' in bytes(output['value']['bytes']).decode(errors='replace'):break
        time.sleep(.02)
    else:raise RuntimeError('PTY command output missing')
    cursor=output['value']['next']
    assert not any(x in json.dumps(output) for x in ['cookie','endpoint','port'])
    passed.append('real_shell_output_receipt_and_duplicate_input_once')
    # 127 writes require 255 wire operations including attach and preflights.
    boundary=view(a,bid,address,session,mode='resume');assert receive(boundary)['ok']
    latencies=[]
    for sequence in range(1000,1127):
        started=time.monotonic()
        result=act(boundary,{'op':'input','request':str(sequence),'bytes':list(b':\n')})
        latencies.append((time.monotonic()-started)*1000)
        assert result['ok'],sequence
    assert boundary.wait(timeout=10)==0
    passed.append('127_user_writes_fit_the_bounded_wire_budget')
    # Explicit resume fences the still-open writer; no PTY restart.
    resumed=view(a,bid,address,session,mode='resume');r=receive(resumed);assert r['ok']
    assert r['value']['session']==attached['value']['session']
    denied_or_closed(writer,{'op':'input','request':'2000','bytes':[10]})
    denied_or_closed(writer,{'op':'detach'})
    continuation=b"printf 'P22_%s\\n' CONTINUE\n"
    assert act(resumed,{'op':'input','request':'1500','bytes':list(continuation)})['ok']
    for _ in range(100):
        continued=act(resumed,{'op':'read','cursor':cursor});assert continued['ok']
        assert not continued['value']['gap']
        if b'P22_CONTINUE' in bytes(continued['value']['bytes']):break
        time.sleep(.02)
    else:raise RuntimeError('saved cursor did not recover new PTY output')
    cursor=continued['value']['next']
    assert act(resumed,{'op':'detach'})['ok']
    resumed.stdin.write((json.dumps({'op':'input','request':'2000','bytes':[10]})+'\n').encode());resumed.stdin.flush()
    assert resumed.wait(timeout=5)!=0
    passed.append('explicit_resume_fences_old_writer_and_detach_clears_local_write')
    # A live old grant must not block a different explicitly reauthorized subject.
    writer=view(a,bid,address,session);assert receive(writer)['ok']
    run(peer,'revoke-terminal',b,aid,session['id'])
    run(peer,'grant-terminal',b,runtime,cid,session['id'],'write')
    replacement=view(c,bid,address,session,attachment='new-owner');assert receive(replacement)['ok']
    assert not act(writer,{'op':'input','request':'2001','bytes':[10]})['ok']
    assert not act(writer,{'op':'detach'})['ok']
    assert act(replacement,{'op':'read','cursor':cursor})['ok']
    passed.append('revoke_regrant_and_late_old_controls_do_not_steal_writer')
    run(peer,'revoke',b,cid);run(peer,'pair',b,cid)
    assert not act(replacement,{'op':'read','cursor':cursor})['ok']
    p=view(c,bid,address,session,attachment='new-owner',mode='resume');assert not receive(p)['ok'];assert p.wait(timeout=5)!=0
    passed.append('status_repair_does_not_restore_terminal_grant')
    assert run(node,'request',runtime,json.dumps({'History':{'session':session['id']}}))[0]['value']['session']==attached['value']['session']
    # A live SessionHost must not let a dead Node bypass the WriteReady path.
    run(peer,'grant-terminal',b,runtime,cid,session['id'],'write')
    live=view(c,bid,address,session,attachment='node-live');assert receive(live)['ok']
    serving_node.kill();serving_node.wait(timeout=5)
    os.kill(session['host_pid'],0)
    started=time.monotonic()
    denied=act(live,{'op':'input','request':'3000','bytes':list(command)})
    assert not denied['ok'] and time.monotonic()-started<6
    assert counter.read_bytes()==b'X'
    serving_node=launch(node,'serve',runtime,host_binary)
    end=time.monotonic()+10
    while True:
        try:
            if run(node,'request',runtime,'"Ping"')[0]['ok']:break
        except Exception:
            if time.monotonic()>end:raise
            time.sleep(.02)
    run(node,'request',runtime,json.dumps({'End':{'session':session['id'],'generation':session['generation']}}))
    ended=view(c,bid,address,session,attachment='node-live',mode='resume');assert receive(ended)['ok']
    denied=act(ended,{'op':'input','request':'3001','bytes':list(command)})
    assert not denied['ok'] and counter.read_bytes()==b'X'
    passed.append('node_down_and_exited_host_preflight_reject_before_input')
    samples=sorted(latencies[:70])
    report={'passed':True,'cases':passed,'sequential_shell_batches':{'count':70,'p50_ms':round(samples[34],3),'p95_ms':round(samples[66],3)},'scope':'isolated real PTY/QUIC processes; physical Mac-to-Linux acceptance separate'}
    (root/'result.json').write_text(json.dumps(report,indent=2)+'\n');print(json.dumps(report))
finally:
    for s in sessions:
        try:run(node,'request',runtime,json.dumps({'End':{'session':s['id'],'generation':s['generation']}}))
        except Exception:pass
    for p in children:
        if p.poll() is None:
            p.kill();p.wait(timeout=5)

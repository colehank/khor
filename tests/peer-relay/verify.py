#!/usr/bin/env python3
"""Explicit A→M→B carrier, real inner QUIC and original PTY authorization."""
import json
import os
from pathlib import Path
import select
import signal
import socket
import struct
import subprocess
import sys
import time

if not __debug__:
    raise RuntimeError('run without Python -O; assertions are acceptance checks')

peer, node, host_binary = [str(Path(x).resolve()) for x in sys.argv[1:4]]
root = Path(sys.argv[4]).resolve()
root.mkdir(mode=0o700)
extra=sys.argv[5:]
prefetch='--prefetch-peer-initial' in extra
if prefetch:extra.remove('--prefetch-peer-initial')
if len(extra)>1:raise ValueError('unexpected Peer Relay fixture arguments')
work_root=Path(extra[0]).resolve() if extra else root
if work_root!=root:work_root.mkdir(mode=0o700)
os.umask(0o077)
children, buffers, sessions, passed, logs = [], {}, [], [], {}

def run(binary, *args, success=True):
    r = subprocess.run([binary, *map(str,args)], capture_output=True, timeout=15)
    if (r.returncode == 0) != success:
        raise RuntimeError(f'{Path(binary).name} {args[0]} exit {r.returncode}: {r.stderr.decode()}')
    return [json.loads(x) for x in r.stdout.splitlines()]

def launch(binary, *args):
    path = root / f'process-{len(children)}.stderr'
    log = path.open('wb')
    p = subprocess.Popen([binary, *map(str,args)], stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=log)
    log.close(); children.append(p); buffers[p.pid] = b''; logs[p.pid] = path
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

def cfg(name,value):
    path=root/name;path.write_text(json.dumps(value));return path

def grant(session,ttl=60000):
    bg=run(peer,'forward-allow',b,'target',cfg('target.json',dict(source=aid,middle=mid,session=session['id'],generation=session['generation'])),ttl)[0]['grant']
    mg=run(peer,'forward-allow',m,'middle',cfg('middle.json',dict(source=aid,target=bid,target_hint=baddr,target_grant=bg,session=session['id'],generation=session['generation'])),ttl)[0]['grant']
    return bg,mg

def via(session,mg,mode='write',attachment='forward-view',observe=False):
    options=['--observe-network'] if observe else []
    if prefetch:options.append('--prefetch-peer-initial')
    return launch(peer,*options,'terminal-via',a,'127.0.0.1:0',mid,maddr,mg,bid,session['id'],session['generation'],attachment,mode)

def denied_start(p):
    try:r=receive(p);assert not r['ok']
    except RuntimeError:pass
    assert p.wait(timeout=10)!=0

def slots(data):
    import fcntl
    used=0
    for i in range(8):
        path=data/f'peer-relay-slot-{i}.lock'
        if not path.exists():continue
        with path.open('rb') as f:
            try:fcntl.flock(f,fcntl.LOCK_EX|fcntl.LOCK_NB)
            except BlockingIOError:used+=1
    return used

def reclaimed(expected=0):
    until=time.monotonic()+10
    while [slots(d) for d in [a,m,b]]!=[expected]*3:
        if time.monotonic()>until:raise AssertionError('forwarding resource slots not reclaimed')
        time.sleep(.02)

runtime=work_root/'runtime';runtime.mkdir(mode=0o700)
try:
    serving_node=launch(node,'serve',runtime,host_binary)
    end=time.monotonic()+10
    while not (runtime/'node.json').exists():
        if time.monotonic()>end:raise TimeoutError('node startup')
        time.sleep(.02)
    for i in range(2):
        created=run(node,'request',runtime,json.dumps({'Create':{'request':f'forward{i}','cwd':str(work_root),'program':'/bin/sh','args':['-i']}}))[0]
        assert created['ok'];sessions.append(created['value'])
    s,t=sessions
    a,m,b=[work_root/x for x in ['source','middle','target']]
    aid,mid,bid=[run(peer,'init',d)[0]['id'] for d in [a,m,b]]
    for data,ids in [(a,[mid,bid]),(m,[aid,bid]),(b,[aid,mid])]:
        for identity in ids:run(peer,'pair',data,identity)
    target=launch(peer,'serve-terminal-relay',b,'127.0.0.1:0',runtime);baddr=receive(target)['addresses'][0]
    middle=launch(peer,'serve-peer-relay',m,'127.0.0.1:0');maddr=receive(middle)['addresses'][0]
    duplicate=launch(peer,'serve-peer-relay',m,'127.0.0.1:0');assert duplicate.wait(timeout=5)!=0
    # Pairing is neither a forwarding grant nor a terminal grant.
    denied=via(s,'missing-forward-grant',observe=True)
    denied_start(denied)
    observations=[json.loads(line)['peer_relay_setup_failure'] for line in logs[denied.pid].read_text().splitlines() if line.startswith('{"peer_relay_setup_failure":')]
    assert len(observations)==1
    failure=observations[0]
    assert failure['error_class']=='operation_failed' and failure['outcome']=='unconfirmed'
    assert failure['setup']['phase']=='upstream_ready' and not failure['setup']['attach_response_received']
    for secret in [aid,mid,bid,s['id'],s['generation'],'missing-forward-grant',maddr,baddr]:
        assert secret not in json.dumps(failure)
    run(peer,'forward-allow',b,'target',cfg('target.json',dict(source=aid,middle=mid,session=s['id'],generation=s['generation'])),60000,success=False)
    passed.append('pairing_neither_terminal_nor_forwarding_authority')
    for session in sessions:run(peer,'grant-terminal',b,runtime,aid,session['id'],'write')
    bg,mg=grant(s)
    denied_start(via(t,mg))
    writer=via(s,mg,observe=True);reply=receive(writer);assert reply['ok']
    setup=reply['_network']['setup']
    assert setup['attach_response_received'] and setup['phase']=='terminal_attach'
    assert type(setup['timings_overlap']) is bool
    if not prefetch:assert not setup['timings_overlap']
    assert {x['phase'] for x in setup['steps']}=={'endpoint_bind','local_admission','carrier_prepare','outer_connect','upstream_ready','inner_connect','terminal_attach'}
    assert all(x['calls']==x['completed'] and x['elapsed_ms']>=0 for x in setup['steps'])
    assert next(x for x in setup['steps'] if x['phase']=='local_admission')['calls']==2
    passed.append('opt_in_setup_stages_fixed_shape_and_redacted_failure')
    assert reply['value']['session']['shell_pid']==s['shell_pid']
    network=reply['_network']['inner']
    assert network['mode']=='peer_relay' and network['local_addresses']==[]
    assert network['paths'] and all(x['kind']=='peer_relay' for x in network['paths'])
    assert [slots(d) for d in [a,m,b]]==[1]*3
    passed.append('real_two_outer_legs_inner_authenticated_terminal_custom_only')
    assert not act(writer,{'op':'receipt','request':'19'})['ok']
    assert act(writer,{'op':'read','cursor':0})['ok']
    counter=work_root/'effect'
    command=f"printf X >> '{counter}'; printf 'FORWARD_%s\\n' OK\n".encode()
    # Do not consume the response. The side effect proves acceptance, not its receipt.
    writer.stdin.write((json.dumps({'op':'input','request':'100','bytes':list(command)})+'\n').encode());writer.stdin.flush()
    end=time.monotonic()+5
    while not counter.exists():
        if time.monotonic()>end:raise TimeoutError('real PTY side effect')
        time.sleep(.01)
    writer.kill();writer.wait(timeout=5)
    resumed=via(s,mg,'resume');resumed_reply=receive(resumed);assert resumed_reply['ok']
    assert 'setup' not in resumed_reply['_network']
    receipt=act(resumed,{'op':'receipt','request':'100'});assert receipt['ok'] and receipt['value']['state']=='delivered'
    assert act(resumed,{'op':'input','request':'100','bytes':list(command)})['ok']
    assert counter.read_bytes()==b'X'
    output=act(resumed,{'op':'read','cursor':0});assert output['ok']
    assert b'FORWARD_OK' in bytes(output['value']['bytes'])
    passed.append('lost_receipt_reconnect_same_shell_original_request_once')
    bg2,mg2=grant(t)
    sibling=via(t,mg2);assert receive(sibling)['ok']
    # Keep old inner connection and another target session alive across revoke/regrant.
    run(peer,'forward-revoke',b,bg)
    denied_or_closed(resumed,{'op':'input','request':'101','bytes':list(command)})
    denied_start(via(s,mg,'resume'))
    newbg,newmg=grant(s)
    replacement=via(s,newmg,'resume');assert receive(replacement)['ok']
    denied_or_closed(resumed,{'op':'input','request':'102','bytes':list(command)})
    assert act(sibling,{'op':'read','cursor':0})['ok']
    assert act(replacement,{'op':'read','cursor':0})['ok']
    assert counter.read_bytes()==b'X'
    passed.append('target_revoke_regrant_cannot_revive_old_connection_or_sibling_scope')
    run(peer,'forward-revoke',m,newmg)
    denied_or_closed(replacement,{'op':'read','cursor':0})
    assert act(sibling,{'op':'read','cursor':0})['ok']
    passed.append('middle_manual_revoke_stops_original_carrier_only')
    # Epoch reset clears forwarding, but preserves original pairing/terminal grants.
    run(peer,'forward-reset',b)
    denied_or_closed(sibling,{'op':'read','cursor':0})
    denied_start(via(t,mg2,'resume'))
    shortbg,shortmg=grant(s,2000)
    short=via(s,shortmg,'resume');assert receive(short)['ok']
    time.sleep(2.1)
    denied_or_closed(short,{'op':'input','request':'103','bytes':list(command)})
    assert counter.read_bytes()==b'X'
    reclaimed()
    passed.append('absolute_expiry_and_same_process_epoch_reset_fail_closed')
    # Revoking/re-pairing M cannot revive old B forwarding authority.
    bg3,mg3=grant(s)
    old=via(s,mg3,'resume');assert receive(old)['ok']
    run(peer,'revoke',b,mid);run(peer,'pair',b,mid)
    denied_or_closed(old,{'op':'read','cursor':0})
    denied_start(via(s,mg3,'resume'))
    freshbg,freshmg=grant(s,300000)
    fresh=via(s,freshmg,'resume');assert receive(fresh)['ok']
    assert act(fresh,{'op':'read','cursor':0})['ok']
    fresh.stdin.close();assert fresh.wait(timeout=10)==0
    reclaimed()
    passed.append('pairing_nonce_change_requires_new_carrier_grant')
    # The same grant may back independent read views of its exact session.
    # Capacity belongs to the node, not a grant, session or temporary Endpoint.
    resident_before=[]
    def resident(process):
        path=Path(f'/proc/{process.pid}/status')
        if not path.exists():return None
        fields={line.split(':',1)[0]:line.split(':',1)[1].strip() for line in path.read_text().splitlines() if ':' in line}
        return int(fields['VmRSS'].split()[0])*1024,int(fields['Threads'])
    resident_before=[resident(p) for p in [middle,target]]
    for round in range(3):
        readers=[via(s,freshmg,'read',attachment=f'reader-{round}-{i}') for i in range(8)]
        for reader in readers:assert receive(reader)['ok']
        assert [slots(d) for d in [a,m,b]]==[8]*3
        denied_start(via(s,freshmg,'read',attachment='ninth'))
        for reader in readers:assert act(reader,{'op':'read','cursor':0})['ok']
        for reader in readers:reader.stdin.close()
        for reader in readers:assert reader.wait(timeout=10)==0
        reclaimed()
    resident_after=[resident(p) for p in [middle,target]]
    for before,after in zip(resident_before,resident_after):
        if before is not None:
            assert after[0]-before[0]<64*1024*1024,(before,after)
            assert after[1]<=before[1]+8,(before,after)
    passed.append('three_rounds_eight_live_flows_ninth_refused_slots_tasks_memory_bounded')
    print(json.dumps({'passed':passed,'shell_identity_preserved':True,'effect_once':counter.read_bytes()==b'X','resource_slots_reclaimed':True}))
finally:
    for session in sessions:
        try:run(node,'request',runtime,json.dumps({'End':{'session':session['id'],'generation':session['generation']}}))
        except Exception:pass
    for p in reversed(children):
        try:stop(p)
        except Exception:
            if p.poll() is None:p.kill();p.wait(timeout=5)

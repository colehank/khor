#!/usr/bin/env python3
"""One explicit M, original native business stalled, real inner QUIC and PTY."""
import fcntl
import json
import hashlib
import mmap
import os
from pathlib import Path
import select
import signal
import struct
import subprocess
import sys
import time
from create_receipt import create_session
from local_trace import LocalTrace, refusal_rows
import threading
from urllib.parse import urlparse
sys.path.insert(0, str(Path(__file__).resolve().parents[1] / 'recovery'))
from relay_gate import RelayGate
from effect import wait_for_effect
from runtime_gate import RuntimeGate
from gate_timeline import Timeline, category, reply_category
from native_return_proof import check_sibling, confirm as confirm_native_return
from ready_timing import confirm_original_deadline, segments as ready_segments

if not __debug__: raise RuntimeError('run without Python -O')
peer,node,host,relay_binary,interposer=map(lambda p:str(Path(p).resolve()),sys.argv[1:6])
root=Path(sys.argv[6]).resolve();root.mkdir(mode=0o700);os.umask(0o077)
case=sys.argv[7] if len(sys.argv)>7 else 'fallback'
matrix_child=sys.argv[8:]==['--ready-matrix-child'] and case=='ready-race'
legacy_preflight=sys.argv[8:]==['--legacy-read-preflight']
if sys.argv[8:] and not (matrix_child or (legacy_preflight and case=='preflight-then-input')):
    raise ValueError('unknown fallback fixture option')
if case not in ['fallback','baseline','native-return','relay-return','healthy-slow','ready-race','retired-ip-dual-udp','retired-ip-blocked-control','ready-one-way-loss','deadline-handoff','unknown-input','revoke','cancel','no-grant','preflight-old-id','conflicting-input','preflight-then-input','cancel-restored','relay-unblock-observe','native-unblock-observe','healthy-500','active-recovery']:
    raise ValueError('unknown fallback fixture')
if case=='ready-race' and not matrix_child:
    from ready_matrix import run
    sys.exit(run(Path(__file__),[peer,node,host,relay_binary,interposer],root))
created_sessions=[]
race_started=time.monotonic();timeline=Timeline(race_started);race_times={};preparation_reads=0;preparation_observations=[]
input_observations=[];input_confirmed=False;input_started=None
admin_refusals=[];diagnostic_roles={}
native_proof=dict(passed=False,kind='primary_business_not_confirmed',stage='setup') if case=='native-return' else None
native_proof_verified=False
traces={};business_observation=None;business_reply=None;original_entered=None
children=[];buffers={};session=None;sibling=None;gate=RelayGate();mapping=None;server_mapping=None;runtime_gate=None;fault_at=None;read_arrivals=[];unblocked_ms=None

def launch(argv,env=None,capture=False):
    # Diagnostic-only opt-in: every owned stderr drains to bounded memory;
    # no new trace writes to the run's NFS directory during business timing.
    if os.environ.get('KHOR_QA_RECOVERY_SPANS')=='1':capture=True
    if case in ['ready-race','retired-ip-dual-udp','retired-ip-blocked-control','ready-one-way-loss'] and str(argv[0])==peer:
        env=dict(os.environ if env is None else env,KHOR_DIAG_TRACE='1')
    if case in ['ready-race','retired-ip-dual-udp','retired-ip-blocked-control','ready-one-way-loss'] and ('serve-peer-relay' in argv or 'serve-terminal-relay' in argv):capture=True
    path=root/f'process-{len(children)}.stderr'
    diagnostic_roles[path]='middle' if 'serve-peer-relay' in argv else 'target' if 'serve-terminal-relay' in argv else 'client_or_admin'
    if capture:
        p=subprocess.Popen(list(map(str,argv)),stdin=subprocess.PIPE,stdout=subprocess.PIPE,stderr=subprocess.PIPE,env=env)
        traces[path]=LocalTrace(p.stderr,timeline=timeline,origin=diagnostic_roles[path])
    else:
        with path.open('wb') as log:
            p=subprocess.Popen(list(map(str,argv)),stdin=subprocess.PIPE,stdout=subprocess.PIPE,stderr=log,env=env)
    children.append(p);buffers[p.pid]=b'';return p


def stderr_bytes(path):
    return traces[path].snapshot() if path in traces else path.read_bytes()

def receive(p,within=9):
    until=time.monotonic()+within
    while b'\n' not in buffers[p.pid]:
        left=until-time.monotonic()
        if left<=0 or not select.select([p.stdout],[],[],left)[0]:raise TimeoutError('business response missing')
        data=os.read(p.stdout.fileno(),262144)
        if not data:raise RuntimeError('CLI exited before business response')
        buffers[p.pid]+=data
    line,buffers[p.pid]=buffers[p.pid].split(b'\n',1);return json.loads(line)

def call(*argv):
    observed=case in ['ready-race','retired-ip-dual-udp','retired-ip-blocked-control','ready-one-way-loss'] and str(argv[0])==peer
    p=subprocess.run(list(map(str,argv)),capture_output=True,timeout=15,env=dict(os.environ,KHOR_DIAG_TRACE='1') if observed else None)
    if observed:admin_refusals.extend(refusal_rows(p.stderr,'client_or_admin'))
    if p.returncode:raise RuntimeError('fixture command failed: '+p.stderr.decode())
    return [json.loads(line) for line in p.stdout.splitlines()]

def act(p,value,within=9):
    at=time.monotonic();p.stdin.write((json.dumps(value)+'\n').encode());p.stdin.flush()
    return receive(p,within),(time.monotonic()-at)*1000

def wait(predicate,within=8):
    until=time.monotonic()+within
    while time.monotonic()<until:
        if predicate():return
        time.sleep(.01)
    raise TimeoutError('fixture prerequisite missing')

def config(name,value):
    path=root/name;path.write_text(json.dumps(value));return path

def slots(data):
    used=0
    for i in range(8):
        path=data/f'peer-relay-slot-{i}.lock'
        if not path.exists():continue
        with path.open('r+b') as file:
            try:fcntl.flock(file,fcntl.LOCK_EX|fcntl.LOCK_NB)
            except BlockingIOError:used+=1
    return used

try:
    token=root/'relay.token';token.write_text(os.urandom(24).hex()+'\n')
    relay=launch([relay_binary,'http',token,'127.0.0.1:0',gate.url])
    parsed=urlparse(receive(relay)['listen_url']);gate.backend=(parsed.hostname,parsed.port)
    profile=config('auto.json',dict(mode='auto_direct_relay',relay_url=gate.url,token_file='relay.token'))
    runtime=root/'runtime';runtime.mkdir(mode=0o700)
    serving_node=launch([node,'serve',runtime,host]);wait(lambda:(runtime/'node.json').exists())
    session=create_session(node, runtime, {'request':'fallback','cwd':str(root),'program':'/bin/sh','args':['-i']}, created_sessions.append)
    a,m,b=[root/x for x in ['source','middle','target']]
    aid,mid,bid=[call(peer,'init',d)[0]['id'] for d in [a,m,b]]
    for data,identities in [(a,[mid,bid]),(m,[aid,bid]),(b,[aid,mid])]:
        for identity in identities:call(peer,'pair',data,identity)
    sibling=create_session(node, runtime, {'request':'fallback-sibling','cwd':str(root),'program':'/bin/sh','args':['-i']}, created_sessions.append)
    runtime_gate=RuntimeGate(root/'gateway-runtime',runtime,session,timeline=timeline)
    runtime_gate.add_session(sibling)
    gateway_runtime=runtime_gate.root
    call(peer,'grant-terminal',b,gateway_runtime,aid,session['id'],'write')
    server_path=root/'server-udp-gate';server_path.write_bytes(struct.pack('QQQ',0,0,0))
    with server_path.open('r+b') as file:server_mapping=mmap.mmap(file.fileno(),24)
    target=launch([peer,'--network',profile,'serve-terminal-relay',b,'127.0.0.1:0',gateway_runtime],dict(os.environ,LD_PRELOAD=interposer,KHOR_TEST_UDP_GATE=str(server_path)))
    baddr=receive(target)['addresses'][0]
    call(peer,'grant-terminal',b,gateway_runtime,aid,sibling['id'],'write')
    healthy=launch([peer,'terminal',a,'127.0.0.1:0',bid,baddr,sibling['id'],sibling['generation'],'healthy-sibling-view','write']);assert receive(healthy)['ok']
    middle=launch([peer,'serve-peer-relay',m,'127.0.0.1:0']);maddr=receive(middle)['addresses'][0]
    middle_bind='127.0.0.1:%d' % int(maddr.rsplit(':',1)[1])
    bg=call(peer,'forward-allow',b,'target',config('target.json',dict(source=aid,middle=mid,session=session['id'],generation=session['generation'])),60000)[0]['grant']
    mg=call(peer,'forward-allow',m,'middle',config('middle.json',dict(source=aid,target=bid,target_hint=baddr,target_grant=bg,session=session['id'],generation=session['generation'])),60000)[0]['grant']
    fallback=config('fallback.json',dict(enabled=True,middle=mid,hint=maddr,grant='missing-grant' if case=='no-grant' else mg))
    # Active-recovery must begin with a real, installed Peer Relay carrier.
    # Block the native target path before the first business request so the
    # explicit fallback cannot accidentally complete over direct transport and
    # leave the later stale-carrier step exercising the cold-candidate branch.
    initial_udp_fault = case == 'active-recovery'
    path=root/'udp-gate';path.write_bytes(struct.pack('QQQ',
        (4|(int(baddr.rsplit(':',1)[1])<<16)) if case in ['relay-return','ready-race','retired-ip-dual-udp','retired-ip-blocked-control'] else 0,
        0,0))
    with path.open('r+b') as file:mapping=mmap.mmap(file.fileno(),24)
    client=launch([peer,'--network',profile,*([] if case=='baseline' else ['--peer-relay-fallback',fallback]),'terminal',a,'127.0.0.1:0',bid,baddr,session['id'],session['generation'],'fallback-view','write'],dict(os.environ,LD_PRELOAD=interposer,KHOR_TEST_UDP_GATE=str(path),**({'KHOR_DIAG_TRACE':'1'} if case in ['ready-race','retired-ip-dual-udp','retired-ip-blocked-control','ready-one-way-loss'] else {})),capture=True)
    attached=receive(client);assert attached['ok']
    assert any(p['selected'] and p['kind']==('relay' if case in ['relay-return','ready-race','retired-ip-dual-udp','retired-ip-blocked-control'] else 'ip') for p in attached['_network']['after']['paths'])
    original_metadata=json.loads((runtime/'sessions'/session['id']/'session.json').read_text())
    caller_port=int(attached['_network']['after']['local_addresses'][0].rsplit(':',1)[1])
    if case in ['ready-race','retired-ip-dual-udp','retired-ip-blocked-control']:
        # Establish the actual Relay carrier before breaking it. A fast local
        # attach over IP alone need not have a validated Relay alternative.
        mapping[:8]=struct.pack('Q',0)
        race_times['relay_business_attached']=time.monotonic()
        prepared_until=time.monotonic()+8
        for preparation_reads in range(1,65):
            remaining=prepared_until-time.monotonic()
            assert remaining>0, 'native IP business path did not become ready after Relay attach'
            warmed,_=act(client,{'op':'read','cursor':0},within=remaining)
            assert warmed['ok'] and warmed['_network']['after']['mode']=='auto_direct_relay'
            paths=warmed['_network']['after']['paths']
            before={p['id']:p for p in warmed['_network']['before']['paths']}
            deltas=[dict(kind=p['kind'],selected=p['selected'],
                tx=p['stream_frames_tx']-before.get(p['id'],{}).get('stream_frames_tx',0),
                rx=p['stream_frames_rx']-before.get(p['id'],{}).get('stream_frames_rx',0)) for p in paths]
            assert all(p['tx']>=0 and p['rx']>=0 for p in deltas), 'native connection counters restarted during preparation'
            ip_tx=sum(p['tx'] for p in deltas if p['kind']=='ip' and p['selected'])
            ip_rx=sum(p['rx'] for p in deltas if p['kind']=='ip')
            relay_rx=sum(p['rx'] for p in deltas if p['kind']=='relay')
            carriage=('no_ip_transmit' if not ip_tx else 'ip_and_relay_return' if ip_rx and relay_rx else 'bidirectional_ip' if ip_rx else 'ip_out_relay_in' if relay_rx else 'unproven')
            preparation_observations.append(dict(read=preparation_reads,observed_ms=round((time.monotonic()-race_started)*1000,3),paths=deltas,carriage=carriage))
            if ip_tx>0 and ip_rx+relay_rx>0 and any(p['kind']=='relay' and p['stream_frames_rx']>0 for p in paths):
                race_times['ip_business_ready']=time.monotonic()
                break
            time.sleep(.1)  # bounded observation cadence, never a readiness claim
        else:raise AssertionError('native IP business preparation exceeded 64 read observations')
    if initial_udp_fault:
        # Let attach establish the native path. The first business operation
        # must then be the deterministic handoff trigger. Disable the public
        # Relay as well so native auto-repair cannot win the race and leave a
        # cold candidate in place of the active Peer Relay carrier.
        mapping[:8]=struct.pack('Q',4|(int(baddr.rsplit(':',1)[1])<<16))
        gate.wedged=True
    reply,_=act(client,{'op':'read','cursor':0});assert reply['ok']
    if initial_udp_fault:
        # The first request must have installed the explicit fallback carrier.
        # Keep this assertion close to setup so a future fixture change cannot
        # silently turn the active-carrier regression into a cold-start test.
        initial_log=stderr_bytes(root/f'process-{children.index(client)}.stderr')
        assert b'restored_original_binding' in initial_log, initial_log
        assert reply['_network']['after']['mode']=='peer_relay', reply
    if not initial_udp_fault:
        assert [slots(d) for d in [a,m,b]]==[0,0,0], 'healthy primary warmed an unauthorized idle carrier'
    effect=root/'effect'
    command={'op':'input','request':'1','bytes':list(f"printf X >> '{effect}'\n".encode())}
    def fault():
        global fault_at
        fault_at=time.monotonic()
        mapping[:8]=struct.pack('Q',4|(int(baddr.rsplit(':',1)[1])<<16));gate.wedged=True
    def observe_read(scope):
        if scope['session']==session['id'] and scope.get('cursor')==0:
            log=root/f'process-{children.index(client)}.stderr'
            read_arrivals.append({'before_fault':fault_at is None,'after_fault_ms':(time.monotonic()-fault_at)*1000 if fault_at is not None else None,
                'before_restore_marker':b'restored_original_binding' not in stderr_bytes(log)})
    if case in ['native-return','native-unblock-observe']:runtime_gate.on_read=observe_read
    if case=='unknown-input':
        runtime_gate.pause=('Input','1')
        client.stdin.write((json.dumps(command)+'\n').encode());client.stdin.flush()
        wait(lambda:runtime_gate.entered.is_set());wait_for_effect(effect)
        fault();server_mapping[:8]=struct.pack('Q',4|(caller_port<<16));runtime_gate.release.set()
        at=time.monotonic();reply=receive(client);elapsed=(time.monotonic()-at)*1000
        assert reply['ok'] and reply['value']['state']=='delivered' and elapsed<5000
    else:
        input_started=time.monotonic()
        until=input_started+5
        input_observations.append(dict(operation='input_sent',elapsed_ms=0))
        reply,_=act(client,command,within=5);assert reply['ok']
        input_observations.append(dict(operation='input',elapsed_ms=round((time.monotonic()-input_started)*1000,3),state=reply['value'].get('state') if reply['value'].get('state') in ('unknown','delivered') else 'other'))
        while reply['value']['state']=='unknown':
            time.sleep(.05);left=until-time.monotonic();assert left>0
            input_observations.append(dict(operation='original_receipt_sent',elapsed_ms=round((time.monotonic()-input_started)*1000,3)))
            reply,_=act(client,{'op':'receipt','request':'1'},within=left);assert reply['ok']
            input_observations.append(dict(operation='original_receipt',elapsed_ms=round((time.monotonic()-input_started)*1000,3),state=reply['value'].get('state') if reply['value'].get('state') in ('unknown','delivered') else 'other'))
        assert reply['value']['state']=='delivered'
        assert reply['value']['generation']==session['generation']
        assert reply['value']['digest']==hashlib.sha256(bytes(command['bytes'])).hexdigest()
        wait_for_effect(effect);assert effect.read_bytes()==b'X'
        input_confirmed=True
        if case=='healthy-500':
            # Cross the 256-wire lease segments with the opt-in controller,
            # preserving the original two-request cost of every input.
            for number in range(2,503):
                payload=b' ' if number<502 else b'\n'
                limit=time.monotonic()+5
                result,_=act(client,{'op':'input','request':str(number),'bytes':list(payload)},within=5)
                assert result['ok']
                while result['value']['state']=='unknown':
                    time.sleep(.05);left=limit-time.monotonic();assert left>0
                    result,_=act(client,{'op':'receipt','request':str(number)},within=left);assert result['ok']
                assert result['value']['state']=='delivered' and result['value']['generation']==session['generation']
                assert result['value']['digest']==hashlib.sha256(payload).hexdigest()
                assert result['_network']['after']['mode']=='auto_direct_relay'
            assert sum(kind=='Input' for kind,_ in runtime_gate.calls)==502
            assert effect.read_bytes()==b'X' and [slots(d) for d in [a,m,b]]==[0,0,0]
            assert json.loads((runtime/'sessions'/session['id']/'session.json').read_text())==original_metadata
            client.stdin.close();assert client.wait(timeout=7)==0
            print(json.dumps({'case':case,'passed':True,'input_dispatches':502,'same_shell':True,'no_carrier_started':True}));sys.exit(0)
        if case=='cancel-restored':
            entered,release=runtime_gate.pause_operation('Read',cursor=0)
            fault()
            client.stdin.write((json.dumps({'op':'read','cursor':0})+'\n').encode());client.stdin.flush()
            log=root/f'process-{children.index(client)}.stderr'
            wait(lambda:b'restored_original_binding' in stderr_bytes(log),within=4)
            wait(entered.is_set)
            client.send_signal(signal.SIGINT);assert client.wait(timeout=6)==0
            release.set();wait(lambda:[slots(d) for d in [a,m,b]]==[0,0,0])
            # The candidate's writer is gone: a fresh same-authority connection
            # can attach without the manual resume/steal operation.
            fresh=launch([peer,'terminal',a,'127.0.0.1:0',bid,baddr,session['id'],session['generation'],'fallback-view','write'])
            assert receive(fresh)['ok'];fresh.stdin.close();assert fresh.wait(timeout=7)==0
            assert json.loads((runtime/'sessions'/session['id']/'session.json').read_text())==original_metadata
            health,_=act(healthy,{'op':'write_ready'});assert health['ok'] and health['value']['writable'] is True
            assert effect.read_bytes()==b'X' and sum(kind=='Input' for kind,_ in runtime_gate.calls)==1
            print(json.dumps({'case':case,'passed':True,'candidate_writer_released':True,'slots_reclaimed':True}));sys.exit(0)
        if case in ['preflight-old-id','conflicting-input','preflight-then-input']:
            next_command={'op':'input','request':'2' if case=='preflight-then-input' else '1','bytes':list(f"printf Y >> '{effect}'\n".encode())}
            if case=='preflight-old-id':
                receipts=sum(kind=='Receipt' for kind,_ in runtime_gate.calls)
                fault();server_mapping[:8]=struct.pack('Q',4|(caller_port<<16))
                result,elapsed=act(client,next_command)
                assert not result['ok'] and result['value']['state']=='not_dispatched'
                assert sum(kind=='Input' for kind,_ in runtime_gate.calls)==1
                assert sum(kind=='Receipt' for kind,_ in runtime_gate.calls)==receipts
                assert effect.read_bytes()==b'X'
            elif case=='conflicting-input':
                receipts_before=len(runtime_gate.receipts)
                entered,release=runtime_gate.pause_operation('Input','1')
                client.stdin.write((json.dumps(next_command)+'\n').encode());client.stdin.flush()
                wait(entered.is_set)
                fault();server_mapping[:8]=struct.pack('Q',4|(caller_port<<16));release.set()
                try:
                    result=receive(client)
                    assert not result['ok'], 'old content receipt reported new input success'
                except RuntimeError:pass
                assert client.wait(timeout=9)!=0
                queried=runtime_gate.receipts[receipts_before:]
                assert len(queried)==1 and queried[0]['request']=='1' and queried[0]['ok'] is True
                assert queried[0]['state']=='delivered' and queried[0]['generation']==session['generation']
                assert queried[0]['digest']==hashlib.sha256(bytes(command['bytes'])).hexdigest()
                assert queried[0]['digest']!=hashlib.sha256(bytes(next_command['bytes'])).hexdigest()
                fixed_rejection=b'input receipt does not match this input and generation'
                assert fixed_rejection in stderr_bytes(root/f'process-{children.index(client)}.stderr')
                assert effect.read_bytes()==b'X'
                assert sum(kind=='Input' for kind,_ in runtime_gate.calls)==2
                wait(lambda:[slots(d) for d in [a,m,b]]==[0,0,0])
                print(json.dumps({'case':case,'passed':True,'original_receipt_observed':True,'rejection':'input_receipt_binding_mismatch'}));sys.exit(0)
            else:
                ready_entered,ready_release=runtime_gate.pause_write_ready(legacy_read=legacy_preflight)
                input_entered,input_release=runtime_gate.pause_operation('Input','2')
                at=time.monotonic()
                client.stdin.write((json.dumps(next_command)+'\n').encode());client.stdin.flush()
                wait(ready_entered.is_set)
                fault();server_mapping[:8]=struct.pack('Q',4|(caller_port<<16))
                wait(lambda:slots(a)>0,within=3)
                mapping[:8]=struct.pack('Q',0);server_mapping[:8]=struct.pack('Q',0);ready_release.set()
                wait(input_entered.is_set)
                wait(lambda:effect.read_bytes()==b'XY')
                fault();server_mapping[:8]=struct.pack('Q',4|(caller_port<<16));input_release.set()
                result=receive(client);elapsed=(time.monotonic()-at)*1000
                assert result['ok'] and result['value']['state']=='delivered' and elapsed<5000
                assert result['value']['digest']==hashlib.sha256(bytes(next_command['bytes'])).hexdigest()
                assert result['_network']['after']['mode']=='peer_relay'
                assert sum(kind=='Input' for kind,_ in runtime_gate.calls)==2 and effect.read_bytes()==b'XY'
            health,_=act(healthy,{'op':'write_ready'});assert health['ok'] and health['value']['writable'] is True
            client.stdin.close();assert client.wait(timeout=7)==0
            healthy.stdin.close();assert healthy.wait(timeout=7)==0
            wait(lambda:[slots(d) for d in [a,m,b]]==[0,0,0])
            print(json.dumps({'case':case,'passed':True,'response_ms':elapsed,'explicit_inputs_only':True,'slots_reclaimed':True}));sys.exit(0)
        if case=='native-return':
            original_entered,original_release=runtime_gate.pause_operation('Read',cursor=0)
            preparing,prepare_release=runtime_gate.pause_operation('Read',cursor=2**64-1)
            sibling_ready,_=act(healthy,{'op':'write_ready'})
            sibling_isolated=check_sibling(sibling_ready, original_entered=original_entered.is_set(),
                candidate_entered=preparing.is_set(), original_hits=original_entered.hits,candidate_hits=preparing.hits)
            native_proof['sibling_isolated']=sibling_isolated
            at=time.monotonic()
            client.stdin.write((json.dumps({'op':'read','cursor':0})+'\n').encode());client.stdin.flush()
            wait(original_entered.is_set)
            assert original_entered.reply['ok'] and original_entered.reply['value']['bytes'], 'business_failure: original Node snapshot missing'
            native_proof['stage']='original_read_buffered'
            # Carrier Ready is a separate sentinel Read, not terminal WriteReady.
            # Hold it until the exact original business response is confirmed.
            fault_at=time.monotonic();gate.wedged=True
            server_mapping[:8]=struct.pack('Q',4|(caller_port<<16))
            wait(preparing.is_set,within=1.5)
            assert preparing.reply['ok'], 'business_failure: carrier Node preflight rejected'
            assert slots(a)>0 and not runtime_gate.errors
            assert struct.unpack('QQQ',server_mapping)[1]>0, 'original business return traffic was not blocked'
            native_proof['stage']='carrier_preflight_held'
            # Restore every original carrier, including Relay: retired IP does
            # not become ready merely because its UDP gates have been opened.
            server_mapping[:8]=struct.pack('Q',0);mapping[:8]=struct.pack('Q',0);gate.wedged=False
            carriers_restored=struct.unpack('QQQ',server_mapping)[0]==0 and struct.unpack('QQQ',mapping)[0]==0 and not gate.wedged
            original_release.set()
            reply=receive(client);elapsed=(time.monotonic()-at)*1000
            native_proof.update(confirm_native_return(original_entered.reply,preparing.reply,reply,
                original_hits=original_entered.hits,candidate_hits=preparing.hits,elapsed_ms=elapsed,
                candidate_held=not prepare_release.is_set(),
                candidate_ready=b'candidate_ready' in stderr_bytes(root/f'process-{children.index(client)}.stderr'),
                barrier_errors=runtime_gate.errors,sibling_isolated=sibling_isolated,carriers_restored=carriers_restored))
            native_proof['stage']='original_confirmed'
            prepare_release.set()
        elif case in ['ready-race','retired-ip-dual-udp','retired-ip-blocked-control','ready-one-way-loss']:
            log=root/f'process-{children.index(client)}.stderr';trace=traces[log]
            offset=len(trace.snapshot())
            original_entered,original_release=runtime_gate.pause_operation('Read',cursor=0)
            business_observation=dict(case=case,passed=False,candidate_ready_before_release=False,
                outbound_udp_restored=False,return_udp_restored=False,configured_relay_restored=False)
            race_times['original_read_sent']=time.monotonic()
            client.stdin.write((json.dumps({'op':'read','cursor':0})+'\n').encode());client.stdin.flush()
            wait(original_entered.is_set)
            race_times['node_read_buffered']=time.monotonic()
            assert original_entered.reply['ok'] and original_entered.reply['value']['bytes']
            # These are fixture mmap writes backed by the run directory (NFS
            # on the current lab). Measure them; do not reset the business clock
            # or prewarm a real candidate to hide cold authorization/transport.
            race_times['fault_write_started']=time.monotonic()
            timeline.emit('fault_install_begin')
            fault();server_mapping[:8]=struct.pack('Q',4|(caller_port<<16))
            race_times['fault_write_finished']=time.monotonic()
            timeline.emit('fault_install_end')
            at=time.monotonic();race_times['fault_installed']=at
            trace.wait(b'candidate_ready',within=4,after=offset,prerequisite=lambda:not runtime_gate.errors)
            if case in ['retired-ip-dual-udp','retired-ip-blocked-control']:
                trace.wait(b'"path_report":"accepted"',within=max(0,at+4-time.monotonic()),after=offset,prerequisite=lambda:not runtime_gate.errors)
            assert not runtime_gate.errors, 'typed original Read barrier failed before candidate Ready'
            # Restore the surviving original carrier in the same-name positive.
            # The retired-IP and one-way controls leave its Relay broken.
            if case!='retired-ip-blocked-control':mapping[:8]=struct.pack('Q',0)
            if case not in ['ready-one-way-loss','retired-ip-blocked-control']:server_mapping[:8]=struct.pack('Q',0)
            if case=='ready-race':gate.wedged=False
            business_observation.update(candidate_ready_before_release=True,
                outbound_udp_restored=case!='retired-ip-blocked-control',return_udp_restored=case not in ['ready-one-way-loss','retired-ip-blocked-control'],
                configured_relay_restored=case=='ready-race')
            race_times['old_carriers_kept_blocked' if case=='retired-ip-blocked-control' else 'carriers_restored']=time.monotonic()
            original_release.set();race_times['node_read_released']=time.monotonic()
            reply=receive(client);race_times['business_received']=time.monotonic();business_reply=reply;elapsed=(time.monotonic()-at)*1000
            assert reply['ok'] and elapsed<5000
            business_observation['original_read_ms']=confirm_original_deadline(
                race_times['original_read_sent'],race_times['business_received'])
            business_observation['original_snapshot_matches']=reply['value']==original_entered.reply['value']
            if case in ['ready-one-way-loss','retired-ip-dual-udp','retired-ip-blocked-control']:
                events=[json.loads(line)['business_handoff'] for line in trace.snapshot()[offset:].splitlines() if b'"business_handoff"' in line]
                assert len(events)==1, 'actual native handoff observation missing or ambiguous'
                observation=events[0]
                assert observation['progress_invalidated'] is False, 'native progress invalidated the handoff'
                if case in ['retired-ip-dual-udp','retired-ip-blocked-control']:
                    assert observation==dict(original_path_present=False,path_count=1,relay_only=True,progress_invalidated=False), 'retired-IP handoff prerequisite not met'
                else:
                    assert type(observation['path_count']) is int and observation['path_count']>0, 'one-way loss did not retain a native carrier'
                business_observation['handoff_prerequisite']=observation
                assert original_entered.hits==2, 'handoff did not complete the one safe replacement Read'
                assert gate.wedged and (struct.unpack('QQQ',mapping)[0]!=0)==(case=='retired-ip-blocked-control')
                assert (struct.unpack('QQQ',server_mapping)[0]!=0)==(case in ['ready-one-way-loss','retired-ip-blocked-control'])
                assert reply['_network']['after']['mode']=='peer_relay'
            else:
                assert original_entered.hits==1, 'the original Read was replaced by a Peer Read'
                assert business_observation['original_snapshot_matches'], 'the original Node snapshot did not return'
                assert reply['_network']['after']['mode']=='auto_direct_relay'
        elif case in ['relay-return','deadline-handoff']:
            runtime_gate.pause=('Read',None);runtime_gate.pause_cursor=0
            client.stdin.write((json.dumps({'op':'read','cursor':0})+'\n').encode());client.stdin.flush()
            wait(lambda:runtime_gate.entered.is_set())
            fault();server_mapping[:8]=struct.pack('Q',4|(caller_port<<16))
            def release_at_ready():
                log=root/f'process-{children.index(client)}.stderr'
                wait(lambda:b'candidate_ready' in stderr_bytes(log),within=4)
                if case=='relay-return':gate.wedged=False
                elif case=='deadline-handoff':pass
                else:mapping[:8]=struct.pack('Q',0);server_mapping[:8]=struct.pack('Q',0)
                runtime_gate.release.set()
            timer=threading.Thread(target=release_at_ready);timer.start()
            at=time.monotonic();reply=receive(client);elapsed=(time.monotonic()-at)*1000;timer.join(timeout=1)
            assert reply['ok'] and elapsed < (7000 if case=='deadline-handoff' else 5000)
        elif case=='healthy-slow':
            runtime_gate.pause=('Read',None)
            timer=threading.Timer(.8,runtime_gate.release.set);timer.start()
        elif case == 'active-recovery':
            # Establish an active Peer Relay carrier first.  The initial
            # input above may legitimately complete over the native path, so
            # failing both paths at once would not exercise active recovery.
            mapping[:8]=struct.pack('Q',4|(int(baddr.rsplit(':',1)[1])<<16))
            gate.wedged=True
        else:
            fault()
            if case in ['native-unblock-observe','relay-unblock-observe']:
                def restore():
                    global unblocked_ms
                    if case=='native-unblock-observe':mapping[:8]=struct.pack('Q',0)
                    else:gate.wedged=False
                    unblocked_ms=(time.monotonic()-fault_at)*1000
                timer=threading.Timer(.9,restore);timer.start()
        if case in ['revoke','cancel']:
            client.stdin.write((json.dumps({'op':'read','cursor':0})+'\n').encode());client.stdin.flush()
            wait(lambda:slots(a)>0,within=3)
            if case=='cancel':
                client.send_signal(signal.SIGINT);assert client.wait(timeout=6)==0
            else:
                call(peer,'revoke-terminal',b,aid,session['id'])
                try:assert not receive(client)['ok']
                except RuntimeError:pass
                assert client.wait(timeout=9)!=0
            wait(lambda:[slots(d) for d in [a,m,b]]==[0,0,0])
            assert effect.read_bytes()==b'X' and sum(kind=='Input' for kind,_ in runtime_gate.calls)==1
            print(json.dumps({'case':case,'passed':True,'input_once':True,'slots_reclaimed':True}));sys.exit(0)
        if case in ['no-grant','baseline']:
            try:
                reply,elapsed=act(client,{'op':'read','cursor':0})
                raise AssertionError('ungranted carrier returned a business reply')
            except RuntimeError:pass
            assert client.wait(timeout=9)!=0
            wait(lambda:[slots(d) for d in [a,m,b]]==[0,0,0])
            assert effect.read_bytes()==b'X'
            print(json.dumps({'case':case,'passed':True,'fallback_disabled_or_ungranted':True}));sys.exit(0)
        if case not in ['native-return','ready-race','retired-ip-dual-udp','retired-ip-blocked-control','ready-one-way-loss','relay-return']:reply,elapsed=act(client,{'op':'read','cursor':0})
        if case in ['native-unblock-observe','relay-return','relay-unblock-observe','healthy-slow']:timer.join(timeout=1)
        assert reply['ok'] and elapsed<5000, reply
    if case=='active-recovery':
        # The first fault has already installed the explicit Peer Relay
        # carrier. Fail only that existing carrier and allow a fresh Peer
        # Relay candidate to restore the same bound view. The replacement
        # intentionally uses the middle node. Stop that relay process after
        # the active carrier is in use, then restart it on the same address.
        # This models a stale relay endpoint more faithfully than dropping an
        # arbitrary UDP destination from the client process.
        assert reply['_network']['after']['mode']=='peer_relay', reply
        log=root/f'process-{children.index(client)}.stderr'
        before_recovery_log=stderr_bytes(log)
        read_cursor=reply['value']['next']
        entered,release=runtime_gate.pause_operation('Read',cursor=read_cursor)
        # Keep both the direct middle path and the public Relay fallback
        # unavailable. Otherwise iroh can silently move the existing carrier
        # to the public Relay and the active-carrier recovery branch is never
        # exercised.
        gate.wedged=True
        outcome={}
        def recover():
            try:
                outcome['value']=act(
                    client,
                    {'op':'read','cursor':read_cursor},
                    within=5,
                )
            except BaseException as error:
                outcome['error']=error
        worker=threading.Thread(target=recover)
        worker.start()
        wait(entered.is_set,within=4)
        middle.send_signal(signal.SIGINT)
        try: middle.wait(timeout=4)
        except subprocess.TimeoutExpired:
            middle.kill(); middle.wait(timeout=3)
        try:
            wait(lambda:b'active_path_failed' in stderr_bytes(log),within=4)
        except TimeoutError as error:
            raise AssertionError(f'active carrier failure was not classified: {stderr_bytes(log)!r}') from error
        replacement_middle=launch([peer,'serve-peer-relay',m,middle_bind])
        replacement_address=receive(replacement_middle)['addresses'][0]
        assert replacement_address.rsplit(':',1)[1]==middle_bind.rsplit(':',1)[1]
        # Candidate setup still runs under the original five-second business
        # budget. Allow a little scheduler slack while waiting for its marker,
        # then let the response assertion enforce that hard budget.
        wait(lambda:b'replacement_ready' in stderr_bytes(log),within=8)
        release.set()
        worker.join(timeout=6)
        if worker.is_alive(): raise TimeoutError('active recovery response missing')
        if 'error' in outcome: raise outcome['error']
        replacement, replacement_elapsed=outcome['value']
        assert replacement['ok'] and replacement_elapsed<5000
        recovery_log=stderr_bytes(log)
        assert b'active_path_failed' not in before_recovery_log
        assert b'active_path_failed' in recovery_log
        assert b'replacement_ready' in recovery_log
        assert replacement['_network']['after']['mode']=='peer_relay', replacement
        reply=replacement
    actual_mode=reply['_network']['after']['mode']
    native_won=case in ['native-return','relay-return','healthy-slow','ready-race'] or (case in ['native-unblock-observe','relay-unblock-observe'] and actual_mode=='auto_direct_relay')
    if native_won:
        assert actual_mode=='auto_direct_relay', reply
        wait(lambda:[slots(d) for d in [a,m,b]]==[0,0,0])
    else:
        assert reply['_network']['after']['mode']=='peer_relay', reply
        paths=reply['_network']['after']['paths']
        assert paths and all(p['kind']=='peer_relay' for p in paths)
        assert any(p['selected'] and p['stream_frames_rx']>0 for p in paths)
        assert reply['_network']['after']['local_addresses']==[]
        assert struct.unpack('QQQ',mapping)[1]>0 and gate.data_dropped>0 and gate.control_pongs>=2
    if case in ['native-return','native-unblock-observe']:
        assert read_arrivals, 'no real business Read reached the executing Node'
        if native_won:assert any(item['before_restore_marker'] for item in read_arrivals)
    receipt,_=act(client,{'op':'receipt','request':'1'})
    assert receipt['ok'] and receipt['value']['state']=='delivered' and effect.read_bytes()==b'X'
    assert sum(kind=='Input' for kind,_ in runtime_gate.calls)==1, 'input was replayed'
    assert json.loads((runtime/'sessions'/session['id']/'session.json').read_text())==original_metadata
    health,_=act(healthy,{'op':'write_ready'});assert health['ok'] and health['value']['writable'] is True
    health,_=act(healthy,{'op':'read','cursor':0});assert health['ok']
    if case in ['ready-race','retired-ip-dual-udp','retired-ip-blocked-control','ready-one-way-loss','relay-return','deadline-handoff']:
        observed=stderr_bytes(root/f'process-{children.index(client)}.stderr')
        assert b'candidate_ready' in observed
        if case in ['deadline-handoff','ready-one-way-loss','retired-ip-dual-udp','retired-ip-blocked-control']:assert b'restored_original_binding' in observed
        else:assert b'restored_original_binding' not in observed
    client.stdin.close();assert client.wait(timeout=7)==0
    healthy.stdin.close();assert healthy.wait(timeout=7)==0
    wait(lambda:[slots(d) for d in [a,m,b]]==[0,0,0])
    if native_proof is not None:
        assert original_entered.hits==1 and preparing.hits==1, 'wrong_dispatch: late Read or preflight replay'
        native_proof.update(same_shell=True,original_receipt=True,input_dispatches=1,one_input_effect=True,
            sibling_healthy=True,slots_reclaimed=True)
        native_proof['stage']='shared_checks_complete'
        native_proof_verified=True
    if business_observation is not None:business_observation['passed']=True
    print(json.dumps({'case':case,'passed':True,'response_ms':elapsed,'actual_mode':actual_mode,'same_shell':True,'input_once':True,'slots_reclaimed':True,'read_arrivals':read_arrivals,'physical_unblock_ms':unblocked_ms,'native_recovery':actual_mode=='auto_direct_relay'}))
except BaseException as error:
    if not isinstance(error,SystemExit) or error.code not in (None,0):timeline.fail(category(error))
    raise
finally:
    timeline.begin_cleanup()
    cleanup_completed=False
    try:
        if case in ['ready-race','retired-ip-dual-udp','retired-ip-blocked-control','ready-one-way-loss']:
            # No bytes, digests, session IDs, cookies or endpoint addresses.
            events=[] if runtime_gate is None else [dict(event=e['event'],kind=e['kind'],original_request=e.get('request')=='1',elapsed_ms=round((e['at']-race_started)*1000,3),**{k:e[k] for k in ('ok','state') if k in e}) for e in list(runtime_gate.events)]
            (root/'input-preparation.json').write_text(json.dumps(dict(confirmed=input_confirmed,fault_installed='fault_installed' in race_times,observations=input_observations,runtime_events=events,runtime_gate_errors=[] if runtime_gate is None else list(runtime_gate.errors)),indent=2)+'\n')
        if case in ['ready-race','retired-ip-dual-udp','retired-ip-blocked-control','ready-one-way-loss']:
            (root/'preparation-observations.json').write_text(json.dumps(dict(reads=preparation_reads,ip_business_ready='ip_business_ready' in race_times,observations=preparation_observations),indent=2)+'\n')
        if business_observation is not None:
            actual=business_reply.get('_network',{}).get('after',{}).get('mode') if business_reply is not None else None
            business_observation.update(actual_mode=actual if actual in ('auto_direct_relay','peer_relay') else None,
                original_read_dispatches=original_entered.hits,runtime_gate_errors=list(runtime_gate.errors),
                input_dispatches=sum(kind=='Input' for kind,_ in runtime_gate.calls))
            business_observation['fixture_prerequisites']=dict(input_confirmed=input_confirmed,original_read_buffered='node_read_buffered' in race_times,barrier_valid=not runtime_gate.errors,candidate_ready=business_observation['candidate_ready_before_release'])
            business_observation['preparation_reads']=preparation_reads
            business_observation['segments_ms']=ready_segments(race_times)
            business_observation['timing_ms']={name:round((at-race_started)*1000,3) for name,at in race_times.items()}
            business_observation['carrier_events']=[dict(stage=e['stage'],observed_ms=round((e['at']-race_started)*1000,3),**({'setup':e['setup']} if 'setup' in e else {}),**({'failure':e['failure']} if 'failure' in e else {})) for e in trace.events if e['offset']>=offset]
            business_observation['handoff_observed_before_business']=any(e['stage']=='handoff_decided' and e['at']<race_times.get('business_received',0) for e in trace.events if e['offset']>=offset)
            (root/'business-observation.json').write_text(json.dumps(business_observation,indent=2)+'\n')
        if case in ['native-return','native-unblock-observe']:
            observed_mode=reply.get('_network',{}).get('after',{}).get('mode') if 'reply' in globals() else None
            if observed_mode not in ['auto_direct_relay','peer_relay']:observed_mode=None
            (root/'return-observations.json').write_text(json.dumps({'case':case,'actual_mode':observed_mode,'read_arrivals':read_arrivals,'physical_unblock_ms':unblocked_ms,'input_dispatches':sum(kind=='Input' for kind,_ in runtime_gate.calls) if runtime_gate is not None else None},indent=2)+'\n')
        for current in created_sessions:
            if current is not None:
                role='original_session' if session is not None and current['id']==session['id'] else 'sibling_session'
                timeline.emit('end_started',role)
                try:
                    ended=call(node,'request',runtime,json.dumps({'End':{'session':current['id'],'generation':current['generation']}}))
                    timeline.emit('end_finished',role,reply_category(ended[0]) if ended else 'invalid_reply')
                except Exception as error:timeline.emit('end_finished',role,category(error))
        if mapping is not None:mapping[:8]=struct.pack('Q',0);mapping.close()
        if server_mapping is not None:server_mapping[:8]=struct.pack('Q',0);server_mapping.close()
        timeline.emit('faults_reset')
        timeline.emit('relay_close')
        gate.close()
        if runtime_gate is not None:runtime_gate.close()
        for p in reversed(children):
            if p.poll() is None:
                timeline.emit('cancel_requested')
                p.send_signal(signal.SIGINT)
                try:p.wait(timeout=8)
                except subprocess.TimeoutExpired:
                    timeline.emit('kill_requested')
                    p.kill();p.wait(timeout=3)
                timeline.emit('child_stopped')

        for path,trace in traces.items():
            path.write_bytes(trace.finish())
            if case in ['ready-race','retired-ip-dual-udp','retired-ip-blocked-control','ready-one-way-loss'] and path==root/f'process-{children.index(client)}.stderr':
                (root/'candidate-trace.json').write_text(json.dumps([dict(stage=e['stage'],observed_ms=round((e['at']-race_started)*1000,3),**({'setup':e['setup']} if 'setup' in e else {}),**({'failure':e['failure']} if 'failure' in e else {})) for e in trace.events],indent=2)+'\n')

        if case in ['ready-race','retired-ip-dual-udp','retired-ip-blocked-control','ready-one-way-loss']:
            server=[]
            refusals=list(admin_refusals)
            for path in root.glob('process-*.stderr'):
                data=path.read_bytes()
                refusals.extend(refusal_rows(data,diagnostic_roles.get(path,'client_or_admin')))
                for line in data.splitlines():
                    if b'peer_candidate_server' not in line:continue
                    event=json.loads(line)['peer_candidate_server']
                    assert event.get('stage') in ('accept_stream','hello_header','grant_check','slot_admission','middle_connect','target_ready','middle_grant_recheck','serving','target_terminal_check','target_inner_handshake')
                    assert event.get('outcome') in (None,'preparation_failed','serving_error','serving_completed')
                    assert event.get('failure') in (None,'connection_unavailable','local_contention','deadline','stream_or_application_closed','protocol_or_policy')
                    assert event.get('outer_closed') in (None,True,False)
                    server.append(dict(origin=diagnostic_roles.get(path,'client_or_admin'),stage=event['stage'],outcome=event.get('outcome'),failure=event.get('failure'),outer_closed=event.get('outer_closed')))
            (root/'candidate-refusals.json').write_text(json.dumps(refusals,indent=2)+'\n')
            (root/'candidate-server-trace.json').write_text(json.dumps(server,indent=2)+'\n')

        if native_proof is not None:
            # Reached only after owned cleanup and bounded stderr collection succeed.
            # A pre-existing business exception keeps the evidence explicitly red.
            native_proof['passed']=native_proof_verified and sys.exc_info()[0] is None
            native_proof['cleanup_completed']=True
            (root/'business-proof.json').write_text(json.dumps(native_proof,indent=2)+'\n')
        cleanup_completed=True
    finally:
        if not cleanup_completed and sys.exc_info()[1] is not None:timeline.fail(category(sys.exc_info()[1]))
        timeline.emit('cleanup_finished',result='completed' if cleanup_completed else 'interrupted')
        (root/'gate-timeline.json').write_text(json.dumps(timeline.snapshot(),indent=2)+'\n')

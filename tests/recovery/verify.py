#!/usr/bin/env python3
"""Native Relay controls stay alive while real QUIC/PTY business datagrams stop."""
import json
import hashlib
import fcntl
import mmap
import os
from pathlib import Path
import select
import signal
import struct
import subprocess
import sys
import time
import threading
from urllib.parse import urlparse
from relay_gate import RelayGate
from runtime_gate import RuntimeGate
from effect import wait_for_effect
from receipt import confirm_delivery
from startup_barrier import receipt_captured
sys.path.insert(0,str(Path(__file__).resolve().parents[1]/'peer-relay'))
from create_receipt import create_session
sys.path.insert(0,str(Path(__file__).resolve().parents[1]/'runtime'))
from fixture_cleanup import FixtureCleanup, require_cleanup
from cleanup_diagnostics import note_failure

if not __debug__: raise RuntimeError('run without Python -O')
peer,node,host,relay_binary,interposer=[str(Path(x).resolve()) for x in sys.argv[1:6]]
root,runtime_root=map(lambda x:Path(x).resolve(),sys.argv[6:8]);root.mkdir(mode=0o700);runtime_root.mkdir(mode=0o700)
direction=sys.argv[8] if len(sys.argv)>8 else 'relay-to-direct'
requested_direction=direction
boundary=direction in ['boundary-server','boundary-client']
if boundary:direction='server-only' if direction.endswith('server') else 'client-only'
cold=direction in ['cold-server','cold-client']
if cold:direction='unprepared-server' if direction.endswith('server') else 'unprepared-client'
repeated=direction in ['repeat-server','repeat-client']
if repeated:direction='server-only' if direction.endswith('server') else 'client-only'
unprepared=direction in ['unprepared-server','unprepared-client']
original_direction=requested_direction
if unprepared:direction='server-only' if direction.endswith('server') else 'client-only'
if (direction[:-7] if direction.endswith('-return') else direction) not in ['relay-to-direct','direct-to-relay','high-rtt-healthy','high-rtt-relay-to-direct','final-reply','server-only','client-only','backup-dead','both-dead-final']:raise ValueError('unknown recovery case')
return_route=direction.endswith('-return')
if return_route:direction=direction[:-7]
ip_bind="[::1]:0" if "ipv6" in sys.argv[9:] else "127.0.0.1:0"
start_relay=direction not in ['direct-to-relay','server-only','client-only','backup-dead'];runtime_gate=None
os.umask(0o077)
children=[];buffers={};sessions=[];gate=RelayGate();gates=[];named_gates={};token=os.urandom(24).hex();results=[]
phase="setup"
early="early" in sys.argv[9:]
startup_receipt="startup-receipt" in sys.argv[9:]
if unprepared or boundary:gate.wedged=True

def launch(argv,env=None):
    log=(root/f'process-{len(children)}.stderr').open('wb')
    p=subprocess.Popen(list(map(str,argv)),stdin=subprocess.PIPE,stdout=subprocess.PIPE,stderr=log,env=env)
    log.close();children.append(p);buffers[p.pid]=b'';return p

def receive(p,within=9):
    end=time.monotonic()+within
    while b'\n' not in buffers[p.pid]:
        left=end-time.monotonic()
        if left<=0 or not select.select([p.stdout],[],[],left)[0]:raise TimeoutError('real business reply missing')
        data=os.read(p.stdout.fileno(),262144)
        if token.encode() in data:raise AssertionError('credential leaked')
        if not data:raise RuntimeError('fixture/CLI closed before response')
        buffers[p.pid]+=data
    line,buffers[p.pid]=buffers[p.pid].split(b'\n',1);return json.loads(line)

def call(argv):
    p=subprocess.run(list(map(str,argv)),capture_output=True,timeout=15)
    if p.returncode:raise RuntimeError('fixture command failed: '+p.stderr.decode())
    if token.encode() in p.stdout+p.stderr:raise AssertionError('credential leaked')
    return [json.loads(line) for line in p.stdout.splitlines()]

def act(p,value,within=9):
    start=time.monotonic();p.stdin.write((json.dumps(value)+'\n').encode());p.stdin.flush()
    value=receive(p,within=max(0,within-(time.monotonic()-start)));return value,(time.monotonic()-start)*1000

def wait(fn,within=8):
    end=time.monotonic()+within
    while time.monotonic()<end:
        value=fn()
        if value:return value
        time.sleep(.01)
    raise TimeoutError('fixture prerequisite or side effect missing')

def udp_gate(name):
    path=runtime_root/name;path.write_bytes(struct.pack('QQQ',int(start_relay),0,0));file=path.open('r+b');mapping=mmap.mmap(file.fileno(),24)
    gates.append((file,mapping));named_gates[name]=mapping;return dict(os.environ,LD_PRELOAD=interposer,KHOR_TEST_UDP_GATE=str(path))

def block_udp(value,only=None):
    mappings=[named_gates[only]] if only else [mapping for _,mapping in gates]
    for mapping in mappings:mapping[:8]=struct.pack('Q',int(value))

def selected(reply,kind):
    paths=reply['_network']['after']['paths']
    return any(path['selected'] and path['kind']==kind for path in paths)

def cli(*args,profile=None):return [peer,*(['--network',profile] if profile else []),*args]

try:
    config=root/'private';config.mkdir(mode=0o700);(config/'relay.token').write_text(token+'\n')
    relay=launch([relay_binary,'http',config/'relay.token',ip_bind,gate.url]);ready=receive(relay)
    backend=urlparse(ready['listen_url']);gate.backend=(backend.hostname,backend.port)
    cfg=config/'auto.json';cfg.write_text(json.dumps({'mode':'auto_direct_relay','relay_url':gate.url,'token_file':'relay.token'}))
    runtime=runtime_root/'runtime';runtime.mkdir(mode=0o700)
    node_process=launch([node,'serve',runtime,host]);wait(lambda:(runtime/'node.json').exists())
    fixture_cleanup=FixtureCleanup(runtime,node,host)
    create_spec=dict(request='recovery-session',cwd=str(runtime_root),program='/bin/sh',args=['-i'])
    fixture_cleanup.register(create_spec)
    # Creation has one durable request identity too. A nonzero CLI exit may
    # carry the exact pending outcome; reconcile it only by CreateReceipt.
    session=create_session(node,runtime,create_spec,sessions.append)
    phase='session_created'
    a,b=[runtime_root/x for x in ['caller','server']]
    aid,bid=[call(cli('init',data))[0]['id'] for data in [a,b]]
    call(cli('pair',a,bid));call(cli('pair',b,aid))
    gateway_runtime=runtime
    if direction in ['final-reply','both-dead-final'] or startup_receipt:
        runtime_gate=RuntimeGate(runtime_root/'gateway-runtime',runtime,session);gateway_runtime=runtime_gate.root
    call(cli('grant-terminal',b,gateway_runtime,aid,session['id'],'write'))
    serving=launch(cli('serve-terminal',b,ip_bind,gateway_runtime,profile=cfg),env=udp_gate('server-udp'))
    address=receive(serving)['addresses'][0]
    status_process=launch(cli('probe',a,ip_bind,bid,address,profile=cfg),env=udp_gate('status-udp'))
    phase='status'
    status=receive(status_process);assert status_process.wait(timeout=7)==0
    assert status['ok'] and status['reply']['node']==bid and status['reply']['subject']==aid,status
    client=launch(cli('terminal',a,ip_bind,bid,address,session['id'],session['generation'],'recovery-view','write',profile=cfg),env=udp_gate('caller-udp'))
    phase='attach_reply'
    attached=receive(client);assert attached['ok'] and selected(attached,'relay' if start_relay else 'ip'),attached
    phase='attached'
    counter=runtime_root/'counter'
    command=f"printf X >> '{counter}'; printf 'RECOVERY_%s\\n' \"$((20+22))\"\n".encode()
    phase='input_reply'
    revoke_fds=[arg.split('=',1)[1] for arg in sys.argv[9:] if arg.startswith('startup-revoke-fds=')]
    assert len(revoke_fds)<=1
    if revoke_fds:
        assert startup_receipt and runtime_gate is not None
        notify_fd,release_fd=map(int,revoke_fds[0].split(','))
        startup_hold=receipt_captured(notify_fd,release_fd,session['generation'],hashlib.sha256(command).hexdigest())
        (root/'revocation-target.json').write_text(json.dumps(dict(caller=aid,session=session['id'],generation=session['generation']))+'\n')
    initial_started=time.monotonic();initial_deadline=initial_started+5
    startup_input_submissions=1;initial_receipt_queries=0
    before,_=act(client,{'op':'input','request':'1','bytes':list(command)},within=max(0,initial_deadline-time.monotonic()))
    initial_input_ok=before.get('ok')
    initial_input_state=before['value'].get('state') if isinstance(before.get('value'),dict) else None
    initial_observation={'ok':initial_input_ok,'state':initial_input_state if initial_input_state in ['unknown','delivered'] else 'other'}
    if startup_receipt:(root/'initial-input-observation.json').write_text(json.dumps(initial_observation)+'\n')
    def query_initial_receipt(request,within):
        global initial_receipt_queries
        initial_receipt_queries+=1
        reply=act(client,{'op':'receipt','request':request},within=within)[0]
        if revoke_fds and initial_receipt_queries==1:
            # The real receipt has reached this client. Do not block local
            # Runtime IPC: the server serializes its reply with revocation.
            startup_hold(reply,request,initial_deadline)
        return reply
    if initial_input_ok and initial_input_state=='unknown':phase='input_confirmation'
    try:
        confirm_delivery(before,'1',session['generation'],hashlib.sha256(command).hexdigest(),initial_deadline,query_initial_receipt)
    finally:
        initial_confirmation_ms=(time.monotonic()-initial_started)*1000
        if startup_receipt:(root/'startup-confirmation.json').write_text(json.dumps({'initial_input_ok':initial_input_ok,'initial_input_state':initial_observation['state'],'initial_receipt_queries':initial_receipt_queries,'initial_confirmation_ms':initial_confirmation_ms,'startup_input_submissions':startup_input_submissions})+'\n')
    phase='effect_wait'
    wait_for_effect(counter);assert counter.read_bytes()==b'X';effect_observed=time.monotonic();phase='input_delivered'
    if boundary:
        # Match a cold physical sequence: read immediately after the one input,
        # start one-way loss at effect+55ms, then read every 920ms across restore.
        # The timer is independent of blocked requests; no write is replayed.
        target='server-udp' if direction=='server-only' else 'caller-udp'
        gate.data_delay=.045
        stop_fault=threading.Event();fault_events=[]
        def boundary_fault():
            if stop_fault.wait(max(0,effect_observed+.055-time.monotonic())):return
            gate.wedged=False;block_udp(True,only=target);fault_events.append(time.monotonic()-effect_observed)
            if stop_fault.wait(8):return
            block_udp(False,only=target);fault_events.append(time.monotonic()-effect_observed)
        fault_thread=threading.Thread(target=boundary_fault,daemon=True);fault_thread.start()
        samples=[];previous={};saw_relay=False;saw_ip_after_restore=False
        try:
            while time.monotonic()-effect_observed<18:
                reply,elapsed=act(client,{'op':'read','cursor':0});at=time.monotonic()-effect_observed
                assert reply['ok'] and reply['_network']['after'].get('recoveries',0)==0,reply
                paths=reply['_network']['after']['paths']
                fresh=lambda kind:any(p['kind']==kind and p['selected'] and p['stream_frames_rx']>previous.get(p['id'],0) for p in paths)
                saw_relay|=fresh('relay')
                saw_ip_after_restore|=at>8.055 and fresh('ip')
                samples.append({'at':at,'ms':elapsed,'paths':paths})
                previous.update({p['id']:p['stream_frames_rx'] for p in paths})
                (root/'boundary-progress.json').write_text(json.dumps({'fault_events':fault_events,'samples':samples},indent=2)+'\n')
                assert counter.read_bytes()==b'X'
                time.sleep(.92)
        finally:
            stop_fault.set();fault_thread.join(timeout=1);block_udp(False)
        receipt,_=act(client,{'op':'receipt','request':'1'})
        assert receipt['ok'] and receipt['value']['state']=='delivered' and counter.read_bytes()==b'X'
        assert saw_relay and saw_ip_after_restore and len(fault_events)==2
        result={'case':original_direction,'passed':True,'same_shell':True,'input_once':True,'read_count':len(samples),'max_ms':max(row['ms'] for row in samples),'original_connection':True,'relay_then_fresh_ip':True}
        (root/'results.json').write_text(json.dumps(result,indent=2)+'\n');print(json.dumps(result));sys.exit(0)
    if repeated:
        # One original controller, five 8s one-way faults, 21s apart. This
        # schedule is independent of blocking reads and does not replay Input.
        gate.data_delay=.075 if 'wan' in sys.argv[9:] else 0
        warm=before
        wait_end=time.monotonic()+5
        while not any(p['kind']=='relay' and p['rx_datagrams']>0 for p in warm['_network']['after']['paths']):
            assert time.monotonic()<wait_end,'native Relay backup was not established'
            warm,_=act(client,{'op':'read','cursor':0});assert warm['ok']
            time.sleep(.02)
        stop_fault=threading.Event();clock=time.monotonic();fault_events=[]
        target='server-udp' if direction=='server-only' else 'caller-udp'
        def faults():
            for cycle in range(5):
                if stop_fault.wait(max(0,clock+.055+cycle*21-time.monotonic())):return
                block_udp(True,only=target);fault_events.append({'cycle':cycle,'blocked_at':time.monotonic()-clock})
                if stop_fault.wait(8):return
                block_udp(False,only=target);fault_events[-1]['restored_at']=time.monotonic()-clock
        fault_thread=threading.Thread(target=faults,daemon=True);fault_thread.start()
        samples=[];prior={p['id']:p['stream_frames_rx'] for p in warm['_network']['after']['paths']}
        try:
            while time.monotonic()-clock<104:
                reply,elapsed=act(client,{'op':'read','cursor':0});at=time.monotonic()-clock
                assert reply['ok'] and reply['_network']['after'].get('recoveries',0)==0,reply
                paths=reply['_network']['after']['paths']
                fresh_ip=any(p['kind']=='ip' and p['selected'] and p['stream_frames_rx']>prior.get(p['id'],0) for p in paths)
                samples.append({'at':at,'ms':elapsed,'fresh_ip_business':fresh_ip,'paths':paths})
                prior.update({p['id']:p['stream_frames_rx'] for p in paths})
                (root/'repeat-progress.json').write_text(json.dumps({'faults':fault_events,'samples':samples},indent=2)+'\n')
                assert counter.read_bytes()==b'X'
                time.sleep(.92)
        finally:
            stop_fault.set();fault_thread.join(timeout=1);block_udp(False)
        cycles=[]
        for cycle in range(5):
            start=.055+cycle*21
            matches=[row for row in samples if start+8<=row['at']<start+16 and row['fresh_ip_business']]
            cycles.append({'cycle':cycle,'fresh_ip_before_16s':bool(matches),'first_ip_s':matches[0]['at']-start if matches else None})
        receipt,_=act(client,{'op':'receipt','request':'1'})
        assert receipt['ok'] and receipt['value']['state']=='delivered' and counter.read_bytes()==b'X'
        result={'case':original_direction,'passed':all(c['fresh_ip_before_16s'] for c in cycles),'cycles':cycles,'read_count':len(samples),'max_ms':max(row['ms'] for row in samples),'peak_visible_paths':max(len(row['paths']) for row in samples),'same_shell':True,'input_once':True}
        (root/'results.json').write_text(json.dumps(result,indent=2)+'\n');print(json.dumps(result),flush=True)
        assert result['passed'],'one or more fault cycles did not regain actual IP business within 16s'
        sys.exit(0)
    if unprepared:
        last=None
        for _ in range(1 if early else 12):
            last,_=act(client,{'op':'read','cursor':0})
            assert last['ok'] and selected(last,'ip'),last
            assert not any(p['kind']=='relay' and p['rx_datagrams']>0 for p in last['_network']['after']['paths']),'fixture accidentally prepared the backup'
            time.sleep(.055 if early else .3)
        cold_paths=last['_network']['after']['paths']
        assert gate.data_dropped>0 and gate.control_pongs>0
        gate.probing=True;gate.data_delay=.15
        release_alternate=None
        if cold:
            release_alternate=threading.Timer(2.4,lambda:setattr(gate,'wedged',False));release_alternate.start()
        else:gate.wedged=False
        block_udp(True,only='server-udp' if direction=='server-only' else 'caller-udp')
        started=time.monotonic();client.stdin.write(b'{"op":"read","cursor":0}\n');client.stdin.flush()
        response=receive(client);elapsed=(time.monotonic()-started)*1000
        if release_alternate:release_alternate.join(timeout=1)
        assert response['ok'] and selected(response,'relay') and elapsed<5000,response
        receipt,_=act(client,{'op':'receipt','request':'1'})
        assert receipt['ok'] and receipt['value']['state']=='delivered' and counter.read_bytes()==b'X'
        assert not gate.errors,gate.errors
        results.append({'case':original_direction,'passed':True,'backup_unprepared_before_fault':True,'original_response_ms':elapsed,'input_once':True,'control_pongs':gate.control_pongs,'same_shell':True,'initial_paths':cold_paths,'early':early,'cold_alternate_release_s':2.4 if cold else 0,'fault_after_effect_ms':(started-effect_observed)*1000})
        (root/'results.json').write_text(json.dumps(results,indent=2)+'\n');print(json.dumps(results));sys.exit(0)
    if direction.startswith('high-rtt'):
        # A concurrent bounded queue delays real V3 datagrams, not a synthetic
        # RTT field. Four legs add at least 600ms to the round trip.
        gate.data_delay=.15
        for _ in range(4):
            warm,elapsed=act(client,{'op':'read','cursor':0})
            assert warm['ok'] and elapsed>500 and warm['_network']['after'].get('recoveries',0)==0,warm
        assert max(p['rtt_ms'] for p in warm['_network']['after']['paths'] if p['selected'])>187.5,warm
        if direction=='high-rtt-healthy':
            with (b/f"terminal-{session['id']}.lock").open('r+') as held:
                fcntl.flock(held,fcntl.LOCK_EX)
                started=time.monotonic();client.stdin.write(b'{"op":"read","cursor":0}\n');client.stdin.flush()
                time.sleep(1.2);fcntl.flock(held,fcntl.LOCK_UN)
                response=receive(client);elapsed=(time.monotonic()-started)*1000
            assert response['ok'] and response['_network']['after'].get('recoveries',0)==0,response
            assert 1200<elapsed<5000 and counter.read_bytes()==b'X'
            assert not gate.errors,gate.errors
            assert not any(('"applied":true' in f.read_text() or '"path_report":"accepted"' in f.read_text()) for f in root.glob('process-*.stderr')),'healthy slow operation triggered path feedback'
            results.append({'case':direction,'passed':True,'response_ms':elapsed,'actual_rtt_ms':max(p['rtt_ms'] for p in response['_network']['after']['paths'] if p['selected']),'recoveries':0})
            (root/'results.json').write_text(json.dumps(results,indent=2)+'\n');print(json.dumps(results));sys.exit(0)
    if direction in ['final-reply','both-dead-final']:
        runtime_gate.pause=('Input','2')
        command=f"printf Y >> '{counter}'\n".encode()
        started=time.monotonic();client.stdin.write((json.dumps({'op':'input','request':'2','bytes':list(command)})+'\n').encode());client.stdin.flush()
        wait(lambda:runtime_gate.entered.is_set() and counter.read_bytes()==b'XY')
        assert not select.select([client.stdout],[],[],0)[0], 'final response was already delivered'
        # Request reached the real PTY and its real result is held on local IPC.
        # Drop only B -> A Relay datagrams. A -> B requests still arrive.
        gate.drop_from=bytes.fromhex(bid);gate.probing=True
        runtime_gate.release.set();wait(lambda:gate.data_dropped>0 and gate.control_pongs>=2,within=1)
        if direction=='both-dead-final':
            # UDP has been disabled explicitly from startup. The Relay final
            # reply now drops too, while WebSocket controls still answer.
            observed=None
            try:observed=receive(client)
            except RuntimeError:pass
            assert observed is None or not observed['ok'],'unavailable transports reported success'
            failed_ms=(time.monotonic()-started)*1000
            assert failed_ms<8500 and counter.read_bytes()==b'XY'
            gate.drop_from=None;gate.wedged=False;block_udp(False)
            recovered=launch(cli('terminal',a,ip_bind,bid,address,session['id'],session['generation'],'recovery-view','resume',profile=cfg),env=udp_gate('reconnect-udp'))
            assert receive(recovered)['ok']
            receipt,_=act(recovered,{'op':'receipt','request':'2'})
            assert receipt['ok'] and receipt['value']['state']=='delivered',receipt
            assert counter.read_bytes()==b'XY' and runtime_gate.calls.count(('Input','2'))==1
            assert not runtime_gate.errors and not gate.errors,(runtime_gate.errors,gate.errors)
            results.append({'case':direction,'passed':True,'no_success_during_blackhole':True,'process_exit_ms':failed_ms,'unknown_input_not_replayed':True,'explicit_resume_original_receipt':'delivered','actual_input_dispatches':1,'input_once':True,'relay_data_dropped':gate.data_dropped,'control_pongs':gate.control_pongs})
            (root/'results.json').write_text(json.dumps(results,indent=2)+'\n');print(json.dumps(results));sys.exit(0)
        block_udp(False)
        response=receive(client);elapsed=(time.monotonic()-started)*1000
        assert response['ok'],response
        receipt,_=act(client,{'op':'receipt','request':'2'})
        assert receipt['ok'] and receipt['value']['state']=='delivered',receipt
        assert counter.read_bytes()==b'XY' and runtime_gate.calls.count(('Input','2'))==1
        assert not runtime_gate.errors and not gate.errors,(runtime_gate.errors,gate.errors)
        results.append({'case':direction,'passed':True,'response_ms':elapsed,'input_once':True,'actual_input_dispatches':runtime_gate.calls.count(('Input','2')),'final_reply_data_dropped':gate.data_dropped,'control_pongs':gate.control_pongs})
        (root/'results.json').write_text(json.dumps(results,indent=2)+'\n');print(json.dumps(results));sys.exit(0)
    if direction=='backup-dead':
        phase='backup_prepare'
        until=time.monotonic()+5
        while True:
            warm,_=act(client,{'op':'read','cursor':0})
            if any(path['kind']=='relay' and path['rx_datagrams']>0 for path in warm['_network']['after']['paths']):break
            if time.monotonic()>until:raise AssertionError('native Relay backup was never verified')
            time.sleep(.05)
        phase='backup_fault'
        relay_drop_before=gate.data_dropped;control_pongs_before=gate.control_pongs
        gate.probing=True;gate.wedged=True
        block_udp(True,only='server-udp')
        started=time.monotonic();client.stdin.write(b'{"op":"read","cursor":0}\n');client.stdin.flush()
        evidence_deadline=started+3
        caller_log=root/f"process-{children.index(client)}.stderr"
        phase='backup_wait_report'
        wait(lambda:caller_log.exists() and '"path_report":"accepted"' in caller_log.read_text(),within=max(0,evidence_deadline-time.monotonic()))
        native_report_observed=True;native_report_ms=(time.monotonic()-started)*1000
        # Native path feedback and actual Relay frame observation run on
        # independent workers. Neither proves the other's progress. Preserve
        # the original total observation deadline while requiring both.
        phase='backup_wait_evidence'
        wait(lambda:gate.data_dropped>relay_drop_before and gate.control_pongs>=control_pongs_before+2,
             within=max(0,evidence_deadline-time.monotonic()))
        fault_evidence_ms=(time.monotonic()-started)*1000
        assert gate.data_dropped>relay_drop_before and gate.control_pongs>=control_pongs_before+2
        phase='backup_restore'
        block_udp(False,only='server-udp');main_restored_ms=(time.monotonic()-started)*1000
        # A distinct paired status-only device proves the original direct service
        # is responsive without stealing the caller's Relay identity/registration.
        diagnostic=runtime_root/'diagnostic'
        did=call(cli('init',diagnostic))[0]['id']
        call(cli('pair',diagnostic,bid));call(cli('pair',b,did))
        check_started=time.monotonic()
        phase='backup_status'
        fresh_direct_status=call(cli('probe',diagnostic,ip_bind,bid,address))[0]['ok']
        fresh_direct_ms=(time.monotonic()-check_started)*1000
        assert fresh_direct_status
        phase='backup_read'
        read=receive(client);elapsed=(time.monotonic()-started)*1000
        assert read['ok'] and selected(read,'ip') and elapsed<5000,read
        phase='backup_receipt'
        receipt,_=act(client,{'op':'receipt','request':'1'})
        assert receipt['ok'] and receipt['value']['state']=='delivered' and counter.read_bytes()==b'X'
        results.append({'case':direction,'passed':True,'response_ms':elapsed,'main_restored_ms':main_restored_ms,'native_report_ms':native_report_ms,'fault_evidence_ms':fault_evidence_ms,'fresh_direct_status':fresh_direct_status,'fresh_direct_ms':fresh_direct_ms,'relay_data_dropped':gate.data_dropped,'control_pongs':gate.control_pongs,'same_shell':True,'input_once':True})
        (root/'results.json').write_text(json.dumps(results,indent=2)+'\n');print(json.dumps(results));sys.exit(0)
    # Demand evidence from this original connection, not just a successful dial.
    if not start_relay:
        until=time.monotonic()+5
        while True:
            warm,_=act(client,{'op':'read','cursor':0})
            if any(path['kind']=='relay' and path['rx_datagrams']>0 for path in warm['_network']['after']['paths']):break
            if time.monotonic()>until:raise AssertionError('native Relay backup was never verified')
            time.sleep(.05)
        gate.probing=True
        if direction in ['server-only','client-only','backup-dead']:
            gate.data_delay=.15
            block_udp(True,only='server-udp' if direction=='server-only' else 'caller-udp')
        else: block_udp(True)
    else:gate.wedged=True
    fault_started=time.monotonic()
    started=time.monotonic();client.stdin.write(b'{"op":"read","cursor":0}\n');client.stdin.flush()
    if start_relay:
        wait(lambda:gate.data_dropped>0 and gate.control_pongs>=2,within=1)
        assert not buffers[client.pid] and not select.select([client.stdout],[],[],0)[0], 'business already completed before the fault was removed'
        block_udp(False)
    read=receive(client);elapsed=(time.monotonic()-started)*1000
    assert read['ok'] and selected(read,'ip' if start_relay else 'relay'),read
    assert elapsed<(5000 if direction.startswith('high-rtt') or direction in ['server-only','client-only','backup-dead'] else 1000),('original request exceeded its recovery budget',elapsed)
    assert not gate.errors,gate.errors
    assert attached['value']['session']['shell_pid']==session['shell_pid']
    receipt,_=act(client,{'op':'receipt','request':'1'});assert receipt['ok'] and receipt['value']['state']=='delivered'
    assert counter.read_bytes()==b'X'
    if return_route:
        restored=None;ip_reply=None;reads=0
        while time.monotonic()-fault_started<20:
            if restored is None and time.monotonic()-fault_started>=8:
                block_udp(False);restored=time.monotonic()
            following,duration=act(client,{'op':'read','cursor':0});reads+=1
            assert following['ok'] and following['_network']['after'].get('recoveries',0)==0,following
            if restored is not None and selected(following,'ip'):
                ip_reply=(time.monotonic()-restored)*1000;break
            time.sleep(.055 if early else .3)
        assert restored is not None and ip_reply is not None,'original connection never regained usable Direct'
        assert counter.read_bytes()==b'X'
        results.append({'case':direction+'-return','passed':True,'same_shell':True,'input_once':True,'first_recovery_ms':elapsed,'direct_after_restore_ms':ip_reply,'reads':reads,'udp_drops':[struct.unpack('Q',mapping[8:16])[0] for _,mapping in gates]})
        (root/'results.json').write_text(json.dumps(results,indent=2)+'\n');print(json.dumps(results));sys.exit(0)
    results.append({'case':direction,'passed':True,'recovery_ms':elapsed,'dropped_data_frames':gate.data_dropped,'control_pongs':gate.control_pongs,'same_shell':True,'input_once':True,'application_recoveries':read['_network']['after'].get('recoveries',0),'probe_attempts':read['_network']['after'].get('probe_attempts',0)})
    (root/'results.json').write_text(json.dumps(results,indent=2)+'\n');print(json.dumps(results))
except Exception as error:
    failure={'case':direction,'passed':False,'error':type(error).__name__,'phase':phase,
             'initial_input_ok':locals().get('initial_input_ok'),'initial_input_state':locals().get('initial_input_state'),'initial_receipt_queries':locals().get('initial_receipt_queries'),'initial_confirmation_ms':locals().get('initial_confirmation_ms'),'startup_input_submissions':locals().get('startup_input_submissions'),
             'control_pongs':gate.control_pongs,'dropped_relay_data_frames':gate.data_dropped,
             'udp_drops':[struct.unpack('Q',mapping[8:16])[0] for _,mapping in gates],
             'native_report_ms':locals().get('native_report_ms'),'fault_evidence_ms':locals().get('fault_evidence_ms'),'relay_drop_before':locals().get('relay_drop_before'),'control_pongs_before':locals().get('control_pongs_before'),'native_report_observed':locals().get('native_report_observed',False),'main_restored_ms':locals().get('main_restored_ms'),'fresh_direct_status':locals().get('fresh_direct_status',False),'fresh_direct_ms':locals().get('fresh_direct_ms'),'known_paths':locals().get('warm',locals().get('attached',{})).get('_network',{}).get('after',{}).get('paths',[])}
    (root/'failure.json').write_text(json.dumps(failure,indent=2)+'\n')
    raise
finally:
    active_error=sys.exc_info()[1]
    if active_error is None or isinstance(active_error,SystemExit) and active_error.code in (None,0):
        phase='fixture_cleanup'
    primary=active_error is not None and not (isinstance(active_error,SystemExit) and active_error.code in (None,0))
    cleanup_errors=[]
    cleanup_details=[]
    def cleanup_attempt(action,stage):
        try:action()
        except Exception as error:
            diagnostic={'failures':cleanup_errors,'failure_details':cleanup_details}
            note_failure(diagnostic,stage,error)
    cleanup_attempt(lambda:block_udp(False),'udp_restore');gate.wedged=False
    for child in reversed(children):
        def stop(child=child):
            if child.poll() is None:
                child.send_signal(signal.SIGINT)
                try:child.wait(timeout=8)
                except subprocess.TimeoutExpired:child.kill();child.wait(timeout=3)
        cleanup_attempt(stop,'child_stop')
    if runtime_gate:cleanup_attempt(runtime_gate.close,'runtime_gate_close')
    if startup_receipt and runtime_gate:
        cleanup_attempt(lambda:(root/'dispatch-observation.json').write_text(json.dumps({'input_dispatches':runtime_gate.calls.count(('Input','1')),'receipt_queries':runtime_gate.calls.count(('Receipt','1')),'events':runtime_gate.events,'gate_errors':runtime_gate.errors})+'\n'),'dispatch_observation')
    cleanup_attempt(gate.close,'relay_gate_close')
    for file,mapping in gates:
        cleanup_attempt(mapping.close,'mapping_close');cleanup_attempt(file.close,'mapping_file_close')
    if 'fixture_cleanup' in locals():
        cleanup_report=fixture_cleanup.cleanup()
        cleanup_report['failures'].extend(cleanup_errors)
        cleanup_report.setdefault('failure_details',[]).extend(cleanup_details[:max(0,64-len(cleanup_report.get('failure_details',[])))])
        fixture_cleanup.publish(cleanup_report,fixture_cleanup.root/'fixture-cleanup.json')
        if not primary:require_cleanup(cleanup_report)
    elif cleanup_errors and not primary:
        raise RuntimeError('isolated fixture cleanup not confirmed')

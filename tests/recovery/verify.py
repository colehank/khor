#!/usr/bin/env python3
"""Native Relay controls stay alive while real QUIC/PTY business datagrams stop."""
import json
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
from urllib.parse import urlparse
from relay_gate import RelayGate
from runtime_gate import RuntimeGate

if not __debug__: raise RuntimeError('run without Python -O')
peer,node,host,relay_binary,interposer=[str(Path(x).resolve()) for x in sys.argv[1:6]]
root,runtime_root=map(lambda x:Path(x).resolve(),sys.argv[6:8]);root.mkdir(mode=0o700);runtime_root.mkdir(mode=0o700)
direction=sys.argv[8] if len(sys.argv)>8 else 'relay-to-direct'
if direction not in ['relay-to-direct','direct-to-relay','high-rtt-healthy','high-rtt-relay-to-direct','final-reply','server-only','client-only']:raise ValueError('unknown recovery case')
start_relay=direction not in ['direct-to-relay','server-only','client-only'];runtime_gate=None
os.umask(0o077)
children=[];buffers={};sessions=[];gate=RelayGate();gates=[];named_gates={};token=os.urandom(24).hex();results=[]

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

def act(p,value):
    start=time.monotonic();p.stdin.write((json.dumps(value)+'\n').encode());p.stdin.flush()
    value=receive(p);return value,(time.monotonic()-start)*1000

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
    relay=launch([relay_binary,'http',config/'relay.token','127.0.0.1:0',gate.url]);ready=receive(relay)
    backend=urlparse(ready['listen_url']);gate.backend=(backend.hostname,backend.port)
    cfg=config/'auto.json';cfg.write_text(json.dumps({'mode':'auto_direct_relay','relay_url':gate.url,'token_file':'relay.token'}))
    runtime=runtime_root/'runtime';runtime.mkdir(mode=0o700)
    node_process=launch([node,'serve',runtime,host]);wait(lambda:(runtime/'node.json').exists())
    session=call([node,'request',runtime,json.dumps({'Create':{'request':'recovery-session','cwd':str(runtime_root),'program':'/bin/sh','args':['-i']}})])[0]
    assert session['ok'];session=session['value'];sessions.append(session)
    a,b=[runtime_root/x for x in ['caller','server']]
    aid,bid=[call(cli('init',data))[0]['id'] for data in [a,b]]
    call(cli('pair',a,bid));call(cli('pair',b,aid))
    gateway_runtime=runtime
    if direction=='final-reply':
        runtime_gate=RuntimeGate(runtime_root/'gateway-runtime',runtime,session);gateway_runtime=runtime_gate.root
    call(cli('grant-terminal',b,gateway_runtime,aid,session['id'],'write'))
    serving=launch(cli('serve-terminal',b,'127.0.0.1:0',gateway_runtime,profile=cfg),env=udp_gate('server-udp'))
    address=receive(serving)['addresses'][0]
    status_process=launch(cli('probe',a,'127.0.0.1:0',bid,address,profile=cfg),env=udp_gate('status-udp'))
    status=receive(status_process);assert status_process.wait(timeout=7)==0
    assert status['ok'] and status['reply']['node']==bid and status['reply']['subject']==aid,status
    client=launch(cli('terminal',a,'127.0.0.1:0',bid,address,session['id'],session['generation'],'recovery-view','write',profile=cfg),env=udp_gate('caller-udp'))
    attached=receive(client);assert attached['ok'] and selected(attached,'relay' if start_relay else 'ip'),attached
    counter=runtime_root/'counter'
    command=f"printf X >> '{counter}'; printf 'RECOVERY_%s\\n' \"$((20+22))\"\n".encode()
    before,_=act(client,{'op':'input','request':'1','bytes':list(command)});assert before['ok'] and before['value']['state']=='delivered'
    wait(lambda:counter.exists());assert counter.read_bytes()==b'X'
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
            results.append({'case':direction,'passed':True,'response_ms':elapsed,'actual_rtt_ms':max(p['rtt_ms'] for p in response['_network']['after']['paths'] if p['selected']),'recoveries':0})
            (root/'results.json').write_text(json.dumps(results,indent=2)+'\n');print(json.dumps(results));sys.exit(0)
    if direction=='final-reply':
        runtime_gate.pause=('Input','2')
        command=f"printf Y >> '{counter}'\n".encode()
        started=time.monotonic();client.stdin.write((json.dumps({'op':'input','request':'2','bytes':list(command)})+'\n').encode());client.stdin.flush()
        wait(lambda:runtime_gate.entered.is_set() and counter.read_bytes()==b'XY')
        assert not select.select([client.stdout],[],[],0)[0], 'final response was already delivered'
        # Request reached the real PTY and its real result is held on local IPC.
        # Drop only B -> A Relay datagrams. A -> B requests still arrive.
        gate.drop_from=bytes.fromhex(bid);gate.probing=True
        runtime_gate.release.set();wait(lambda:gate.data_dropped>0 and gate.control_pongs>=2,within=1)
        block_udp(False)
        response=receive(client);elapsed=(time.monotonic()-started)*1000
        assert response['ok'],response
        receipt,_=act(client,{'op':'receipt','request':'2'})
        assert receipt['ok'] and receipt['value']['state']=='delivered',receipt
        assert counter.read_bytes()==b'XY' and runtime_gate.calls.count(('Input','2'))==1
        assert not runtime_gate.errors and not gate.errors,(runtime_gate.errors,gate.errors)
        results.append({'case':direction,'passed':True,'response_ms':elapsed,'input_once':True,'actual_input_dispatches':runtime_gate.calls.count(('Input','2')),'final_reply_data_dropped':gate.data_dropped,'control_pongs':gate.control_pongs})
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
        if direction in ['server-only','client-only']:
            gate.data_delay=.15
            block_udp(True,only='server-udp' if direction=='server-only' else 'caller-udp')
        else: block_udp(True)
    else:gate.wedged=True
    started=time.monotonic();client.stdin.write(b'{"op":"read","cursor":0}\n');client.stdin.flush()
    if start_relay:
        wait(lambda:gate.data_dropped>0 and gate.control_pongs>=2,within=1)
        assert not buffers[client.pid] and not select.select([client.stdout],[],[],0)[0], 'business already completed before the fault was removed'
        block_udp(False)
    read=receive(client);elapsed=(time.monotonic()-started)*1000
    assert read['ok'] and selected(read,'ip' if start_relay else 'relay'),read
    assert elapsed<(5000 if direction.startswith('high-rtt') or direction in ['server-only','client-only'] else 1000),('original request exceeded its recovery budget',elapsed)
    assert not gate.errors,gate.errors
    assert attached['value']['session']['shell_pid']==session['shell_pid']
    receipt,_=act(client,{'op':'receipt','request':'1'});assert receipt['ok'] and receipt['value']['state']=='delivered'
    assert counter.read_bytes()==b'X'
    results.append({'case':direction,'passed':True,'recovery_ms':elapsed,'dropped_data_frames':gate.data_dropped,'control_pongs':gate.control_pongs,'same_shell':True,'input_once':True,'application_recoveries':read['_network']['after'].get('recoveries',0),'probe_attempts':read['_network']['after'].get('probe_attempts',0)})
    (root/'results.json').write_text(json.dumps(results,indent=2)+'\n');print(json.dumps(results))
except Exception as error:
    failure={'case':direction,'passed':False,'error':type(error).__name__,
             'control_pongs':gate.control_pongs,'dropped_relay_data_frames':gate.data_dropped,
             'udp_drops':[struct.unpack('Q',mapping[8:16])[0] for _,mapping in gates],
             'known_paths':locals().get('warm',locals().get('attached',{})).get('_network',{}).get('after',{}).get('paths',[])}
    (root/'failure.json').write_text(json.dumps(failure,indent=2)+'\n')
    raise
finally:
    block_udp(False);gate.wedged=False
    for session in sessions:
        try:call([node,'request',runtime_root/'runtime',json.dumps({'End':{'session':session['id'],'generation':session['generation']}})])
        except Exception:pass
    for child in reversed(children):
        if child.poll() is None:
            child.send_signal(signal.SIGINT)
            try:child.wait(timeout=8)
            except subprocess.TimeoutExpired:child.kill();child.wait(timeout=3)
    if runtime_gate:runtime_gate.close()
    gate.close()
    for file,mapping in gates:mapping.close();file.close()

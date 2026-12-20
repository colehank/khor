#!/usr/bin/env python3
"""A living controller renews scope-bound budgets without replacing its PTY."""
import json
import os
from pathlib import Path
import select
import signal
import subprocess
import sys
import time

if not __debug__:raise RuntimeError('run without Python -O')
peer,node,host,relay_binary=[str(Path(p).resolve()) if p!='-' else '-' for p in sys.argv[1:5]]
root,work=[Path(p).resolve() for p in sys.argv[5:7]]
case,transport=sys.argv[7:9]
assert case in ['quota','idle','lifetime','compatibility'] and transport in ['direct','relay','auto']
observe='observe' in sys.argv[9:]
route=next((str(Path(arg[6:]).resolve()) for arg in sys.argv[9:] if arg.startswith('route=')),None)
legacy_client=next((str(Path(arg[14:]).resolve()) for arg in sys.argv[9:] if arg.startswith('legacy_client=')),None)
legacy_server=next((str(Path(arg[14:]).resolve()) for arg in sys.argv[9:] if arg.startswith('legacy_server=')),None)
os.umask(0o077);root.mkdir(mode=0o700);work.mkdir(mode=0o700)
children=[];buffers={};session=None;profile=None;completed=0;events=[]

def command(*args):return [peer,*(['--observe-network'] if observe else []),*(['--network',str(profile)] if profile else []),*map(str,args)]
def controller_command(*args):
    if legacy_client:return [legacy_client,*(['--network',str(profile)] if profile else []),*map(str,args)]
    return [route,*(['--network',str(profile)] if profile else []),*map(str,args)] if route else command(*args)
def launch(argv):
    log=(root/f'process-{len(children)}.stderr').open('wb')
    p=subprocess.Popen(list(map(str,argv)),stdin=subprocess.PIPE,stdout=subprocess.PIPE,stderr=log);log.close()
    children.append(p);buffers[p.pid]=b'';return p

def receive(p,within=8):
    end=time.monotonic()+within
    while b'\n' not in buffers[p.pid]:
        left=end-time.monotonic()
        if left<=0 or not select.select([p.stdout],[],[],left)[0]:raise TimeoutError('controller reply missing')
        data=os.read(p.stdout.fileno(),262144)
        if not data:raise RuntimeError('controller ended before EOF')
        buffers[p.pid]+=data
    line,buffers[p.pid]=buffers[p.pid].split(b'\n',1);return json.loads(line)

def act(p,value):
    p.stdin.write((json.dumps(value)+'\n').encode());p.stdin.flush();reply=receive(p)
    assert reply['ok'],reply
    return reply

def run(argv):
    result=subprocess.run(list(map(str,argv)),capture_output=True,timeout=12)
    assert result.returncode==0,result.stderr.decode()
    return [json.loads(line) for line in result.stdout.splitlines()]

def wait(fn,within=8):
    end=time.monotonic()+within
    while time.monotonic()<end:
        value=fn()
        if value:return value
        time.sleep(.01)
    raise TimeoutError('fixture prerequisite missing')

def counters(reply,edge):
    paths=reply.get('_network',{}).get(edge,{}).get('paths',[])
    return {key:sum(path[key] for path in paths) for key in ['tx_datagrams','rx_datagrams','tx_bytes','rx_bytes']} if paths else None

try:
    if transport in ['relay','auto']:
        config=work/'config';config.mkdir(mode=0o700)
        (config/'relay.token').write_text(os.urandom(24).hex()+'\n')
        relay=launch([relay_binary,'http',config/'relay.token']);url=receive(relay)['relay_url']
        profile=config/'network.json';profile.write_text(json.dumps({'mode':'relay_only' if transport=='relay' else 'auto_direct_relay','relay_url':url,'token_file':'relay.token'}))
    runtime=work/'runtime';runtime.mkdir(mode=0o700)
    serving_node=launch([node,'serve',runtime,host]);wait(lambda:(runtime/'node.json').exists())
    created=run([node,'request',runtime,json.dumps({'Create':{'request':'lifetime','cwd':str(work),'program':'/bin/sh','args':['-i']}})])[0]
    assert created['ok'];session=created['value']
    caller,owner=work/'caller',work/'owner'
    aid,bid=[run(command('init',p))[0]['id'] for p in [caller,owner]]
    run(command('pair',caller,bid));run(command('pair',owner,aid))
    run(command('grant-terminal',owner,runtime,aid,session['id'],'write'))
    bind='relay' if transport=='relay' else '127.0.0.1:0'
    gateway_argv=command('serve-terminal',owner,bind,runtime)
    if legacy_server:gateway_argv=[legacy_server,*(['--network',str(profile)] if profile else []),'serve-terminal',str(owner),bind,str(runtime)]
    gateway=launch(gateway_argv);ready=receive(gateway)
    hint='relay' if transport=='relay' else ready['addresses'][0]
    controller=launch(controller_command('terminal',caller,bind,bid,hint,session['id'],session['generation'],'lifetime-view','write'))
    attached=receive(controller);assert attached['ok'] and attached['value']['session']['shell_pid']==session['shell_pid']
    if route:
        # Preserve route's existing larger JSON-line budget; wire JSON stays compact.
        controller.stdin.write(b' '*12000+json.dumps({'op':'read','cursor':0}).encode()+b'\n');controller.stdin.flush()
        assert receive(controller)['ok']
    grant_record=(owner/'peers.json').read_bytes()
    grant=json.loads(grant_record)['terminals'][0]['id']
    if not route:assert attached['value']['grant']==grant
    counter=work/'counter'
    initial=act(controller,{'op':'input','request':'1','bytes':list(f"printf X >> '{counter}'\n".encode())})
    wait(lambda:counter.exists() and counter.read_bytes()==b'X')
    started=time.monotonic();before=counters(initial,'after');after=None
    if case=='quota':
        for sequence in range(2,502):
            result=act(controller,{'op':'input','request':str(sequence),'bytes':list(b':\n')});completed+=1
            if completed%50==0:(root/'progress.json').write_text(json.dumps({'case':case,'completed':completed}))
        assert controller.poll() is None,'CLI stopped at a local command count'
    elif case=='idle':
        pending=json.dumps({'op':'input','request':'2','bytes':list(f"printf Y >> '{counter}'\n".encode())}).encode()
        split=len(pending)//2;controller.stdin.write(pending[:split]);controller.stdin.flush()
        time.sleep(35)
        assert not buffers[controller.pid] and not select.select([controller.stdout],[],[],0)[0], 'background renewal added stdout events'
        controller.stdin.write(pending[split:]+b'\n');controller.stdin.flush();result=receive(controller);assert result['ok'],result
        after=counters(result,'before');wait(lambda:counter.read_bytes()==b'XY')
        completed=1
    elif case=='compatibility':
        result=act(controller,{'op':'read','cursor':0});completed=1
    else:
        while time.monotonic()-started<310:
            target=started+min(310,(completed+1)*4)
            time.sleep(max(0,target-time.monotonic()))
            result=act(controller,{'op':'read','cursor':0});completed+=1
            (root/'progress.json').write_text(json.dumps({'case':case,'elapsed_s':time.monotonic()-started,'completed':completed}))
        assert time.monotonic()-started>=310
    receipt=act(controller,{'op':'receipt','request':'1'})
    assert receipt['value']['state']=='delivered' and counter.read_bytes()==(b'XY' if case=='idle' else b'X')
    current=run([node,'request',runtime,json.dumps({'History':{'session':session['id']}})])[0]
    assert current['ok'] and current['value']['session']==attached['value']['session']
    elapsed=time.monotonic()-started
    if before and after:
        delta={key:after[key]-before[key] for key in before}
        assert all(value>=0 for value in delta.values())
        traffic={'window_s':35,'quic_delta':delta,'quic_per_minute':{key:round(value*60/35,3) for key,value in delta.items()}}
    else:traffic=None
    if route:controller.stdin.write(b'\n');controller.stdin.flush()
    else:controller.stdin.close()
    assert controller.wait(timeout=8)==0
    if route:controller.stdin.close()
    # EOF stops renewal and releases the connection. The explicit attachment reservation remains.
    other=launch(controller_command('terminal',caller,bind,bid,hint,session['id'],session['generation'],'lifetime-view','write'))
    reopened=receive(other);assert reopened['ok'] and (owner/'peers.json').read_bytes()==grant_record
    if not route:assert reopened['value']['grant']==grant
    other.stdin.close();assert other.wait(timeout=8)==0
    report={'passed':True,'case':case,'transport':transport,'elapsed_s':elapsed,'completed':completed,'same_session_shell_host_generation':True,'same_grant':(owner/'peers.json').read_bytes()==grant_record,'controller':'route' if route else 'peer','input_once':True,'eof_releases_connection':True,'idle_traffic':traffic}
    (root/'result.json').write_text(json.dumps(report,indent=2)+'\n');print(json.dumps(report))
except Exception as error:
    (root/'failure.json').write_text(json.dumps({'passed':False,'case':case,'transport':transport,'completed':completed,'error':type(error).__name__,'elapsed_s':time.monotonic()-locals().get('started',time.monotonic())},indent=2)+'\n')
    raise
finally:
    if session:
        try:run([node,'request',runtime,json.dumps({'End':{'session':session['id'],'generation':session['generation']}})])
        except Exception:pass
    for child in reversed(children):
        if child.poll() is None:
            child.send_signal(signal.SIGINT)
            try:child.wait(timeout=7)
            except subprocess.TimeoutExpired:child.kill();child.wait(timeout=3)

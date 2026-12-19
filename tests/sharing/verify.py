#!/usr/bin/env python3
"""Private real QUIC/PTY lab. No installed identities, credentials, or public services."""
import json
import os
from pathlib import Path
import select
import signal
import socket
import subprocess
import sys
import threading
import time

if not __debug__:
    raise RuntimeError('acceptance requires Python assertions; do not use -O')
peer,node,host_binary=[str(Path(x).resolve()) for x in sys.argv[1:4]]
root=Path(sys.argv[4]).resolve();root.mkdir(mode=0o700);os.umask(0o077)
children,buffers,sessions,passed=[],{},[],[]

def run(binary,*args,success=True):
    r=subprocess.run([binary,*map(str,args)],capture_output=True,timeout=15)
    if (r.returncode==0)!=success:raise RuntimeError(f'{Path(binary).name} {args[0]} exit {r.returncode}: {r.stderr.decode()}')
    return [json.loads(x) for x in r.stdout.splitlines()]

def launch(binary,*args):
    log=(root/f'process-{len(children)}.stderr').open('wb')
    p=subprocess.Popen([binary,*map(str,args)],stdin=subprocess.PIPE,stdout=subprocess.PIPE,stderr=log)
    log.close();children.append(p);buffers[p.pid]=b'';return p

def receive(p,within=10):
    end=time.monotonic()+within
    while b'\n' not in buffers[p.pid]:
        left=end-time.monotonic()
        if left<=0 or not select.select([p.stdout],[],[],left)[0]:raise TimeoutError('missing CLI result')
        data=os.read(p.stdout.fileno(),262144)
        if not data:raise RuntimeError(f'CLI closed {p.wait(timeout=5)}')
        buffers[p.pid]+=data
    line,buffers[p.pid]=buffers[p.pid].split(b'\n',1);return json.loads(line)

def send(p,value):p.stdin.write((json.dumps(value)+'\n').encode());p.stdin.flush()
def act(p,value):send(p,value);return receive(p)
def stop(p):
    if p.poll() is None:p.send_signal(signal.SIGINT);p.wait(timeout=10)
def eof(p):p.stdin.close();assert p.wait(timeout=10)==0

def wait(fn,within=8):
    end=time.monotonic()+within
    while time.monotonic()<end:
        result=fn()
        if result:return result
        time.sleep(.02)
    raise TimeoutError('condition did not become true')

def local(op):
    result=run(node,'request',runtime,json.dumps(op))[0];assert result['ok'],result;return result['value']

def guest(data,grant):
    p=launch(peer,'guest',data,'127.0.0.1:0',bid,address,grant['id']);return p,receive(p)
def target(resource):return {'resource':resource['id'],'generation':resource['generation']}
def command(resource,op,**extra):return {'target':target(resource),'action':dict(op=op,**extra)}
def mint(ids,rights,ttl=60,subject=None):return run(peer,'share-machine',b,subject or cid,','.join(ids),rights,ttl)[0]
def revoke(grant):run(peer,'revoke-share',b,grant['id'])

class FixedHTTP:
    def __init__(self):
        self.socket=socket.socket();self.socket.bind(('127.0.0.1',0));self.socket.listen();self.socket.settimeout(.1)
        self.target='127.0.0.1:'+str(self.socket.getsockname()[1]);self.requests=[];self.release=threading.Event();self.release.set();self.status=200;self.closed=False
        self.thread=threading.Thread(target=self.serve,daemon=True);self.thread.start()
    def serve(self):
        while not self.closed:
            try:c,_=self.socket.accept()
            except socket.timeout:continue
            except OSError:break
            threading.Thread(target=self.reply,args=(c,),daemon=True).start()
    def reply(self,c):
        try:
            c.settimeout(5);data=b''
            while True:
                part=c.recv(4096)
                if not part:break
                data+=part
            assert data.startswith(b'GET / HTTP/1.0\r\nHost: ')
            assert b'CONNECT' not in data and b'Authorization' not in data
            self.requests.append(data)
            self.release.wait(6)
            status=self.status
            c.sendall(f'HTTP/1.0 {status} test\r\nContent-Length: 4\r\n\r\n'.encode()+b'P23!')
        except (OSError,TimeoutError):pass
        finally:c.close()
    def close(self):self.closed=True;self.release.set();self.socket.close();self.thread.join(timeout=2)

runtime=root/'runtime';runtime.mkdir(mode=0o700);http=FixedHTTP();serving_node=None
try:
    serving_node=launch(node,'serve',runtime,host_binary);wait(lambda:(runtime/'node.json').exists())
    session=local({'Create':{'request':'share-session','cwd':str(root),'program':'/bin/sh','args':['-i']}});sessions.append(session)
    scope={'session':session['id'],'generation':session['generation']}
    local({'Input':dict(scope,request='10',bytes=list(b"printf 'PAST_%s\\n' MARKER\n"))})
    wait(lambda:b'PAST_MARKER' in bytes(local({'Read':dict(scope,cursor=0)})['bytes']))
    a,b,c,d=[root/x for x in ['a','b','c','d']]
    aid,bid,cid,did=[run(peer,'init',p)[0]['id'] for p in [a,b,c,d]]
    run(peer,'pair',a,bid);run(peer,'pair',b,aid)
    service=launch(peer,'serve-sharing',b,'127.0.0.1:0',runtime);address=receive(service)['addresses'][0]
    run(peer,'grant-terminal',b,runtime,aid,session['id'],'write')
    owner=launch(peer,'terminal',a,'127.0.0.1:0',bid,address,session['id'],session['generation'],'owner','write');assert receive(owner)['ok']
    alternate=root/'alternate';alternate.mkdir(mode=0o700)
    duplicate=launch(peer,'serve-sharing',b,'127.0.0.1:0',alternate);assert duplicate.wait(timeout=5)!=0
    duplicate=launch(peer,'serve-sharing',a,'127.0.0.1:0',runtime);assert duplicate.wait(timeout=5)!=0
    notes=run(peer,'publish-inbox',b,'notes')[0];other=run(peer,'publish-inbox',b,'other')[0];exit_resource=run(peer,'publish-exit',b,'health',http.target)[0]
    run(peer,'share-session',b,runtime,cid,session['id'],'input',60,'--raw-output',success=False)
    sharing=run(peer,'share-session',b,runtime,cid,session['id'],'view',60,'--raw-output')[0]
    reader,inspect=guest(c,sharing);assert inspect['ok'];resource=inspect['value']['resources'][0];assert resource['start']>0
    assert not act(reader,command(resource,'read',cursor=0))['ok']
    assert not act(reader,command(resource,'export',cursor=resource['start']))['ok']
    assert not act(reader,command(resource,'input',request=1,text='touch forbidden'))['ok']
    sibling=dict(resource,id='unshared-session');assert not act(reader,command(sibling,'read',cursor=0))['ok']
    wrong=dict(resource,generation='wrong-generation');assert not act(reader,command(wrong,'read',cursor=resource['start']))['ok']
    local({'Input':dict(scope,request='11',bytes=list(b"printf 'AFTER_%s\\n' MARKER\n"))})
    def new_output():
        r=act(reader,command(resource,'read',cursor=resource['start']));assert r['ok'];return r if b'AFTER_MARKER' in bytes(r['value']['bytes']) else None
    output=wait(new_output);assert b'PAST_MARKER' not in bytes(output['value']['bytes'])
    private=act(reader,command(resource,'read',cursor=2**64-1))
    assert private['ok'] and 'input_ready' not in private['value'], 'local writer capacity leaked to guest'
    eof(reader);reader,again=guest(c,sharing);assert again['ok'] and again['value']['resources']==inspect['value']['resources']
    wrong_guest,rejected=guest(d,sharing);assert not rejected['ok'];assert wrong_guest.wait(timeout=5)!=0
    run(peer,'pair',c,bid)
    run(peer,'probe',c,'127.0.0.1:0',bid,address,success=False)
    wrong_protocol=launch(peer,'terminal',c,'127.0.0.1:0',bid,address,session['id'],session['generation'],'visitor','read');assert wrong_protocol.wait(timeout=8)!=0
    passed.append('single_gateway_guest_identity_scope_cursor_and_no_personal_protocols')
    inbox_grant=mint(['notes'],'view,input,export');writer,info=guest(c,inbox_grant);assert info['ok'];note=info['value']['resources'][0]
    # The guest quota leaves established service slots for the owner's protocols.
    eof(reader)
    pool=[writer]
    for _ in range(11):
        extra,extra_info=guest(c,inbox_grant);assert extra_info['ok'];pool.append(extra)
    excess=launch(peer,'guest',c,'127.0.0.1:0',bid,address,inbox_grant['id']);assert excess.wait(timeout=8)!=0
    assert act(owner,{'op':'read','cursor':0})['ok']
    assert run(peer,'probe',a,'127.0.0.1:0',bid,address)[0]['ok']
    for extra in pool[1:]:eof(extra)
    reader,again=guest(c,sharing);assert again['ok']
    passed.append('guest_connection_quota_keeps_owner_terminal_and_status_available')
    text='$(touch must-not-execute); just a note'
    result=act(writer,command(note,'input',request=1,text=text));assert result['ok'] and result['value']['state']=='accepted'
    assert act(writer,command(note,'input',request=1,text=text))['ok']
    assert not act(writer,command(note,'input',request=1,text='changed'))['ok']
    receipt=act(writer,command(note,'receipt',request=1,operation='input'));assert receipt['ok'] and receipt['value']['state']=='accepted'
    inbox=run(peer,'inbox',b,'notes')[0];assert len(inbox)==1 and inbox[0]['text']==text and not (root/'must-not-execute').exists()
    value=act(writer,command(note,'read',cursor=note['start']));assert value['ok'];assert value['value']['messages']==[{'sequence':0,'text':text}]
    assert act(writer,command(note,'export',cursor=note['start']))['ok']
    assert not act(writer,command(exit_resource,'egress',request=2))['ok']
    read_grant=mint(['notes'],'view',subject=did);read_view,read_info=guest(d,read_grant);assert read_info['ok'];read_note=read_info['value']['resources'][0]
    assert not act(read_view,command(read_note,'input',request=1,text='denied'))['ok']
    assert not act(read_view,command(read_note,'export',cursor=read_note['start']))['ok']
    other_grant=mint(['other'],'input');other_view,other_info=guest(c,other_grant);other_note=other_info['value']['resources'][0]
    assert act(other_view,command(other_note,'input',request=1,text='private sibling'))['ok']
    value=act(writer,command(note,'read',cursor=note['start']));assert value['value']['next']==1 and len(value['value']['messages'])==1
    assert not act(writer,command(other_note,'read',cursor=0))['ok']
    revoke(other_grant);revoke(read_grant)
    passed.append('inbox_input_is_data_deduplicated_and_view_export_egress_are_separate')
    exit_grant=mint(['health'],'egress');exit_view,exit_info=guest(c,exit_grant);assert exit_info['ok'];ex=exit_info['value']['resources'][0]
    assert 'target' not in json.dumps(exit_info) and http.target not in json.dumps(exit_info)
    fetched=act(exit_view,command(ex,'egress',request=1));assert fetched['ok'] and b'P23!' in bytes(fetched['value']['bytes']);assert len(http.requests)==1
    assert act(exit_view,command(ex,'egress',request=1))['ok'] and len(http.requests)==1
    assert not act(exit_view,command(ex,'read',cursor=0))['ok']
    http.status=302;assert not act(exit_view,command(ex,'egress',request=2))['ok'];assert len(http.requests)==2;http.status=200
    revoke(exit_grant)
    slow=mint(['health'],'egress');slow_view,slow_info=guest(c,slow);slow_target=slow_info['value']['resources'][0]
    http.release.clear();send(slow_view,command(slow_target,'egress',request=1));wait(lambda:len(http.requests)==3)
    started=time.monotonic();revoke(slow);rejected=receive(slow_view,within=2);assert not rejected['ok'] and time.monotonic()-started<2;http.release.set()
    passed.append('fixed_http_egress_has_no_arbitrary_proxy_or_redirect_and_revokes_in_flight')
    # Slow Runtime work is outside policy locks, and late data is discarded.
    serving_node.send_signal(signal.SIGSTOP)
    send(reader,command(resource,'read',cursor=resource['start']));time.sleep(.1)
    started=time.monotonic();revoke(sharing);assert time.monotonic()-started<1
    serving_node.send_signal(signal.SIGCONT)
    assert not receive(reader)['ok']
    assert act(owner,{'op':'read','cursor':0})['ok']
    export_grant=run(peer,'share-session',b,runtime,cid,session['id'],'export',60,'--raw-output')[0]
    exporter,export_info=guest(c,export_grant);assert export_info['ok'];export_target=export_info['value']['resources'][0]
    serving_node.send_signal(signal.SIGSTOP)
    send(exporter,command(export_target,'export',cursor=export_target['start']));time.sleep(.1)
    revoke(export_grant);serving_node.send_signal(signal.SIGCONT)
    assert not receive(exporter)['ok']
    passed.append('late_runtime_output_and_export_are_discarded_without_blocking_revocation_or_owner')
    expiry=mint(['notes'],'input',1);expired,expired_info=guest(c,expiry);assert expired_info['ok'];expired_target=expired_info['value']['resources'][0]
    time.sleep(1.1);assert not act(expired,command(expired_target,'input',request=1,text='too late'))['ok']
    denied,denied_info=guest(c,expiry);assert not denied_info['ok'];assert denied.wait(timeout=5)!=0
    # Node restart is independent from the sharing gateway generation.
    serving_node.kill();serving_node.wait(timeout=5)
    serving_node=launch(node,'serve',runtime,host_binary)
    wait(lambda:json.loads((runtime/'node.json').read_text())['pid']==serving_node.pid)
    assert act(writer,command(note,'input',request=2,text='after Node restart'))['ok']
    assert len(run(peer,'inbox',b,'notes')[0])==2
    run(peer,'unpublish',b,'notes');run(peer,'publish-inbox',b,'notes')
    refreshed=act(writer,{'target':None,'action':{'op':'inspect'}});assert refreshed['ok'] and refreshed['value']['resources']==[]
    assert not act(writer,command(note,'input',request=3,text='stale service'))['ok']
    revoke(inbox_grant)
    capacity=mint(['notes'],'input');full,full_info=guest(c,capacity);full_note=full_info['value']['resources'][0]
    for seq in range(1,10):
        result=act(full,command(full_note,'input',request=seq,text='\x00'*256))
        if not result['ok']:break
    assert (b/'sharing.json').stat().st_size<=16384
    revoke(capacity);run(peer,'unpublish',b,'notes')
    survivor=mint(['other'],'input');survivor_view,survivor_info=guest(c,survivor);assert survivor_info['ok']
    stop(service)
    service=launch(peer,'serve-sharing',b,'127.0.0.1:0',runtime);address=receive(service)['addresses'][0]
    obsolete,obsolete_info=guest(c,survivor);assert not obsolete_info['ok'];assert obsolete.wait(timeout=5)!=0
    own=launch(peer,'terminal',a,'127.0.0.1:0',bid,address,session['id'],session['generation'],'owner','resume');assert receive(own)['ok'];assert act(own,{'op':'read','cursor':0})['ok']
    passed.append('expiry_snapshot_replacement_capacity_and_gateway_restart_fail_closed_without_owner_loss')
    report={'passed':True,'cases':passed,'scope':'private real QUIC/PTy plus fixed HTTP fixture; physical devices separate'}
    (root/'result.json').write_text(json.dumps(report,indent=2)+'\n');print(json.dumps(report))
finally:
    if serving_node and serving_node.poll() is None:
        serving_node.send_signal(signal.SIGCONT)
        for s in sessions:
            try:local({'End':{'session':s['id'],'generation':s['generation']}})
            except Exception:pass
    for p in children:
        if p.poll() is None:p.kill();p.wait(timeout=5)
    http.close()

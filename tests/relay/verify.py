#!/usr/bin/env python3
"""Real private iroh Relay V3, certificate verification, and isolated QUIC/PTY business."""
import sys
sys.dont_write_bytecode=True
import json
import os
from pathlib import Path
import select
import shutil
import signal
import socket
import subprocess
import threading
import time
import urllib.request

if not __debug__:raise RuntimeError('acceptance requires Python without -O')
if len(sys.argv) not in (6,7) or sys.argv[5].startswith('--') or sys.argv[6:] not in ([],['--infrastructure-v1']):
    raise RuntimeError('unknown Relay fixture option or missing private root')
infrastructure_v1=sys.argv[6:]==['--infrastructure-v1']
def require_v1_cleanup():
    # bf90c72da is an integration prerequisite, never copied into this branch.
    # Validate before root creation, certificate generation or any product process.
    import importlib.util
    path=Path(__file__).resolve().parents[1]/'runtime/fixture_cleanup.py'
    try:
        if not path.is_file() or path.is_symlink():raise RuntimeError('missing cleanup')
        sys.dont_write_bytecode=True
        spec=importlib.util.spec_from_file_location('khor_infra_fixture_cleanup',path)
        module=importlib.util.module_from_spec(spec);spec.loader.exec_module(module)
        own=module.FixtureCleanup
        if (not own._valid_id('relay-shell') or own._valid_id('relay_shell')
                or any(not callable(getattr(own,name,None)) for name in ('register','cleanup','publish'))):
            raise RuntimeError('incompatible cleanup')
        return own
    except Exception:
        raise RuntimeError('V1 Relay fixture requires reviewed cleanup prerequisite bf90c72da') from None

if infrastructure_v1:FixtureCleanup=require_v1_cleanup()
peer,node,host,fixture=[str(Path(x).resolve()) for x in sys.argv[1:5]]
root=Path(sys.argv[5]).resolve();root.mkdir(mode=0o700);os.umask(0o077)
children,buffers,secrets,sessions,passed=[],{},[],[],[]
owned_runtimes=[]
child_environment=None
if infrastructure_v1:
    child_environment=dict(os.environ)
    for key in ('HTTP_PROXY','HTTPS_PROXY','ALL_PROXY','http_proxy','https_proxy','all_proxy','NO_PROXY','no_proxy'):
        child_environment.pop(key,None)

def no_secret(data):
    if any(s.encode() in data for s in secrets):raise RuntimeError('credential appeared in process output')
def launch(argv):
    log=(root/f'process-{len(children)}.stderr').open('wb')
    p=subprocess.Popen(list(map(str,argv)),stdin=subprocess.PIPE,stdout=subprocess.PIPE,stderr=log,env=child_environment)
    log.close();children.append(p);buffers[p.pid]=b'';return p
def receive(p,within=10):
    end=time.monotonic()+within
    while b'\n' not in buffers[p.pid]:
        left=end-time.monotonic()
        if left<=0 or not select.select([p.stdout],[],[],left)[0]:raise TimeoutError('missing fixture/CLI result')
        data=os.read(p.stdout.fileno(),262144);no_secret(data)
        if not data:raise RuntimeError(f'process closed before result ({p.wait(timeout=5)})')
        buffers[p.pid]+=data
    line,buffers[p.pid]=buffers[p.pid].split(b'\n',1);return json.loads(line)
def send(p,value):p.stdin.write((json.dumps(value)+'\n').encode());p.stdin.flush()
def act(p,value):send(p,value);return receive(p)
def run(argv,success=True,within=12,env=None):
    started=time.monotonic();p=subprocess.run(list(map(str,argv)),capture_output=True,timeout=within,env=child_environment if env is None else env)
    no_secret(p.stdout+p.stderr)
    if (p.returncode==0)!=success:raise RuntimeError(f'unexpected {Path(str(argv[0])).name} exit={p.returncode}: {p.stderr.decode()}')
    return [json.loads(x) for x in p.stdout.splitlines()],p.stderr.decode(),time.monotonic()-started

def cli(*args,profile=None):return [peer,*(['--network',profile] if profile else []),*args]
def owner(*args):return run(cli(*args))[0]
def stop(p):
    if p.poll() is None:p.send_signal(signal.SIGINT);p.wait(timeout=10)
def close(p):p.stdin.close();assert p.wait(timeout=10)==0

def wait(fn,within=8):
    end=time.monotonic()+within
    while time.monotonic()<end:
        value=fn()
        if value:return value
        time.sleep(.02)
    raise TimeoutError('business side effect/output missing')

def certs(directory):
    directory.mkdir(mode=0o700)
    (directory/'ca.cnf').write_text('[req]\nprompt=no\ndistinguished_name=dn\nx509_extensions=ca_ext\n[dn]\nCN=Private fixture CA\n[ca_ext]\nbasicConstraints=critical,CA:TRUE,pathlen:0\nkeyUsage=critical,keyCertSign,cRLSign\nsubjectKeyIdentifier=hash\n')
    (directory/'leaf.cnf').write_text('[req]\nprompt=no\ndistinguished_name=dn\n[dn]\nCN=127.0.0.1\n')
    (directory/'leaf.ext').write_text('basicConstraints=critical,CA:FALSE\nkeyUsage=critical,digitalSignature,keyEncipherment\nextendedKeyUsage=serverAuth\nsubjectAltName=IP:127.0.0.1\nauthorityKeyIdentifier=keyid,issuer\nsubjectKeyIdentifier=hash\n')
    commands=[['req','-x509','-newkey','rsa:2048','-nodes','-sha256','-days','2','-config','ca.cnf','-keyout','ca.key','-out','ca.pem'],['req','-new','-newkey','rsa:2048','-nodes','-config','leaf.cnf','-keyout','leaf.key','-out','leaf.csr'],['x509','-req','-in','leaf.csr','-CA','ca.pem','-CAkey','ca.key','-CAcreateserial','-days','1','-sha256','-extfile','leaf.ext','-out','leaf.pem'],['verify','-CAfile','ca.pem','-verify_ip','127.0.0.1','leaf.pem'],['x509','-in','ca.pem','-outform','DER','-out','ca.der']]
    for command in commands:
        p=subprocess.run(['openssl',*command],cwd=directory,capture_output=True,timeout=30)
        if p.returncode:raise RuntimeError('fixture certificate generation or openssl verify failed')

class Trap:
    def __init__(self,location=None):
        self.sock=socket.socket();self.sock.bind(('127.0.0.1',0));self.sock.listen();self.sock.settimeout(.1)
        self.url='http://127.0.0.1:'+str(self.sock.getsockname()[1])+'/'
        self.location=location;self.count=0;self.closed=False
        self.thread=threading.Thread(target=self.loop,daemon=True);self.thread.start()
    def loop(self):
        while not self.closed:
            try:c,_=self.sock.accept()
            except socket.timeout:continue
            except OSError:break
            self.count+=1  # Count accepted sockets, including incomplete HTTP handshakes.
            with c:
                try:
                    c.settimeout(2);data=b''
                    while b'\r\n\r\n' not in data and len(data)<8192:
                        chunk=c.recv(4096)
                        if not chunk:break
                        data+=chunk
                    if self.location:c.sendall(('HTTP/1.1 302 Found\r\nLocation: '+self.location+'\r\nContent-Length: 0\r\nConnection: close\r\n\r\n').encode())
                    else:c.sendall(b'HTTP/1.1 200 OK\r\nContent-Length: 0\r\nConnection: close\r\n\r\n')
                except OSError:pass
    def close(self):
        self.closed=True;self.sock.close();self.thread.join(timeout=3)
        assert not self.thread.is_alive(), 'owned fixture trap did not close'

class Relay:
    def __init__(self,directory,mode,cert=None,bind=None):
        self.directory=directory;self.mode=mode;self.cert=cert
        args=[fixture,mode,directory/'relay.token']
        if mode=='https':args += [cert/'leaf.pem',cert/'leaf.key']
        if bind:args.append(bind)
        self.process=launch(args);self.ready=receive(self.process);self.url=self.ready['relay_url']
    def stats(self):self.process.stdin.write(b'stats\n');self.process.stdin.flush();return receive(self.process)
    def stop(self):
        if self.process.poll() is None:
            self.process.stdin.write(b'stop\n');self.process.stdin.flush();assert self.process.wait(timeout=10)==0

def profile(directory,url,token=True,ca=None,name='network.json'):
    value={'mode':'relay_only','relay_url':url}
    if token:value['token_file']='relay.token'
    if ca:shutil.copyfile(ca,directory/'ca.der');value['ca_file']='ca.der'
    if infrastructure_v1:
        value={'mode':'infrastructure_v1','enabled':True,
               'source':dict(kind='self_hosted_relay',selection='force',**{key:item for key,item in value.items() if key!='mode'})}
    path=directory/name;path.write_text(json.dumps(value));return path

def set_infrastructure_enabled(path,enabled):
    value=json.loads(path.read_text())
    assert value['mode']=='infrastructure_v1' and type(enabled) is bool
    value['enabled']=enabled;path.write_text(json.dumps(value))

def evidence(result):
    assert result['ok'],result
    n=result['_network'];assert n['mode']=='relay_only' and not n['udp_bound']
    before,after=n['before'],n['after'];assert before['local_addresses']==after['local_addresses']==[]
    paths=after['paths'];assert paths and sum(p['selected'] for p in paths)==1
    assert all(p['kind']=='relay' and p['on_configured_relay'] for p in paths)
    previous={p['id']:p for p in before['paths']}
    assert any(p['stream_frames_tx']>previous.get(p['id'],{}).get('stream_frames_tx',0) and p['stream_frames_rx']>previous.get(p['id'],{}).get('stream_frames_rx',0) for p in paths)
    timing=n['timing_ms'];assert timing['overall']>=timing['endpoint_ready']+timing['dial']+timing['response']
    assert timing['first_response'] is not None

traps=[]
try:
    valid_ca=root/'certificates';certs(valid_ca)
    wrong_ca=root/'wrong-certificates';certs(wrong_ca)
    for scheme in ['http','https']:
        lab=root/scheme;lab.mkdir(mode=0o700);token=os.urandom(32).hex();secrets.append(token);(lab/'relay.token').write_text(token+'\n')
        relay=Relay(lab,scheme,valid_ca);cfg=profile(lab,relay.url,ca=valid_ca/'ca.der' if scheme=='https' else None)
        a,b,c=[lab/x for x in ['a','b','visitor']];aid,bid,cid=[owner('init',d)[0]['id'] for d in [a,b,c]]
        owner('pair',a,bid);owner('pair',b,aid);owner('pair',c,bid)
        serving=launch(cli('serve',b,'relay',profile=cfg));ready=receive(serving)
        assert ready['addresses']==[] and ready['_network']['udp_bound'] is False
        # The child environment names only a local trap; no system proxy is modified.
        sink=Trap();traps.append(sink);env=dict(child_environment if child_environment is not None else os.environ);env.update({'HTTP_PROXY':sink.url,'HTTPS_PROXY':sink.url,'http_proxy':sink.url,'https_proxy':sink.url})
        if infrastructure_v1:env.update(ALL_PROXY=sink.url,all_proxy=sink.url,NO_PROXY='',no_proxy='')
        result=run(cli('probe',a,'relay',bid,'relay',profile=cfg),env=env)[0][0];evidence(result);assert sink.count==0
        assert result['reply']['node']==bid and result['reply']['subject']==aid
        assert relay.stats()['accepted']>=2
        run(cli('probe',c,'relay',bid,'relay',profile=cfg),success=False)
        run(cli('probe',a,'relay',bid,'127.0.0.1:9',profile=cfg),success=False)
        run(cli('probe-hints',a,'relay',bid,profile=cfg),success=False)
        # A normal HTTP endpoint response is explicitly separate from Relay admission.
        if scheme=='http':
            try:
                open_http=urllib.request.build_opener(urllib.request.ProxyHandler({})).open if infrastructure_v1 else urllib.request.urlopen
                http_probe=open_http(relay.url,timeout=2).status
            except Exception:http_probe='not_http_success'
            (lab/'http-probe.json').write_text(json.dumps({'http_only':http_probe})+'\n')
        bad=profile(lab,relay.url,token=False,ca=valid_ca/'ca.der' if scheme=='https' else None,name='missing-token.json')
        _,error,elapsed=run(cli('serve',a,'relay',profile=bad),success=False);assert elapsed<6.5 and 'relay_registration' in error
        if scheme=='https':
            bad=profile(lab,relay.url,ca=wrong_ca/'ca.der',name='wrong-root.json')
            _,error,elapsed=run(cli('serve',a,'relay',profile=bad),success=False);assert elapsed<6.5 and 'relay_registration' in error
            shutil.copyfile(valid_ca/'ca.der',lab/'ca.der')
        stop(serving)
        runtime=lab/'runtime';runtime.mkdir(mode=0o700);serving_node=launch([node,'serve',runtime,host]);wait(lambda:(runtime/'node.json').exists())
        spec={'request':'relay-shell','cwd':str(lab),'program':'/bin/sh','args':['-i']}
        if infrastructure_v1:
            own=FixtureCleanup(runtime,node,host);own.register(spec);owned_runtimes.append(own)
        created=run([node,'request',runtime,json.dumps({'Create':spec})])[0][0]
        assert created['ok'];session=created['value'];sessions.append((runtime,session))
        serving=launch(cli('serve-sharing',b,'relay',runtime,profile=cfg));assert receive(serving)['addresses']==[]
        owner('grant-terminal',b,runtime,aid,session['id'],'write')
        owner('publish-inbox',b,'visitor-inbox')
        grant=owner('share-machine',b,cid,'visitor-inbox','view',60)[0]
        guest=launch(cli('guest',c,'relay',bid,'relay',grant['id'],profile=cfg));assert receive(guest)['ok']
        owner('revoke-share',b,grant['id']);assert not act(guest,{'target':None,'action':{'op':'inspect'}})['ok'];close(guest)
        # Guest access has not paired the visitor or authorized the owner's Shell.
        run(cli('probe',c,'relay',bid,'relay',profile=cfg),success=False)
        controller=launch(cli('terminal',a,'relay',bid,'relay',session['id'],session['generation'],'relay-view','write',profile=cfg));attached=receive(controller);evidence(attached);assert attached['value']['session']['shell_pid']==session['shell_pid']
        counter=lab/'counter';command=f"printf X >> '{counter}'; printf 'RELAY_%s\\n' \"$((6*7))\"\n".encode()
        result=act(controller,{'op':'input','request':'1','bytes':list(command)});evidence(result)
        wait(lambda:counter.exists() and counter.read_bytes()==b'X')
        def output():
            r=act(controller,{'op':'read','cursor':0});evidence(r);return r if b'RELAY_42' in bytes(r['value']['bytes']) else None
        wait(output)
        # Lose the control result after the real side effect, then recover by receipt.
        next_command=f"printf Y >> '{counter}'\n".encode();send(controller,{'op':'input','request':'2','bytes':list(next_command)})
        wait(lambda:counter.read_bytes()==b'XY');controller.kill();controller.wait(timeout=5)
        controller=launch(cli('terminal',a,'relay',bid,'relay',session['id'],session['generation'],'relay-view','resume',profile=cfg));evidence(receive(controller))
        receipt=act(controller,{'op':'receipt','request':'2'});evidence(receipt);assert receipt['value']['state']=='delivered'
        evidence(act(controller,{'op':'input','request':'2','bytes':list(next_command)}));assert counter.read_bytes()==b'XY'
        # Stop the only transport. A failed preflight must not send new Shell input.
        relay.stop()
        send(controller,{'op':'input','request':'3','bytes':list(f"printf Z >> '{counter}'\n".encode())})
        assert controller.wait(timeout=7)!=0;assert counter.read_bytes()==b'XY'
        # Recreate the same private URL without changing machine networking.
        from urllib.parse import urlparse
        bind=urlparse(relay.url).netloc
        relay=Relay(lab,scheme,valid_ca,bind)
        registration_started=time.monotonic()
        wait(lambda:relay.stats()['active']==1,within=10)
        (lab/'re-registration.json').write_text(json.dumps({'gateway_re_registration_ms':(time.monotonic()-registration_started)*1000,'budget_ms':10000})+'\n')
        controller=launch(cli('terminal',a,'relay',bid,'relay',session['id'],session['generation'],'relay-view','resume',profile=cfg));evidence(receive(controller))
        query=act(controller,{'op':'receipt','request':'3'});assert not query['ok'];assert counter.read_bytes()==b'XY'
        established=act(controller,{'op':'receipt','request':'2'});evidence(established);assert established['value']['state']=='delivered'
        owner('revoke',b,aid)
        assert not act(controller,{'op':'read','cursor':0})['ok']
        close(controller);stop(serving);relay.stop()
        passed.append(scheme+'_native_relay_status_pty_receipt_guest_and_failure_boundaries')
    # Native 1.7 configured to offer only V2 is a real compatibility negative.
    legacy=root/'legacy';legacy.mkdir(mode=0o700);token=os.urandom(32).hex();secrets.append(token);(legacy/'relay.token').write_text(token+'\n')
    relay=Relay(legacy,'http-v2');cfg=profile(legacy,relay.url);data=legacy/'peer';owner('init',data)
    _,error,elapsed=run(cli('serve',data,'relay',profile=cfg),success=False);assert elapsed<6.5 and 'protocol_incompatible_observed' in error;relay.stop();passed.append('v2_only_native_server_is_explicitly_rejected_without_downgrade')
    sink=Trap();traps.append(sink);redirect=Trap(sink.url);traps.append(redirect)
    cfg=profile(legacy,redirect.url,name='redirect.json')
    _,error,elapsed=run(cli('serve',data,'relay',profile=cfg),success=False);assert elapsed<6.5 and 'relay_registration' in error and redirect.count>0 and sink.count==0
    passed.append('websocket_redirect_does_not_forward_credentials_or_follow_another_host')
    switch_evidence=None
    if infrastructure_v1:
        lab=root/'source-switch';lab.mkdir(mode=0o700)
        token=os.urandom(32).hex();secrets.append(token);(lab/'relay.token').write_text(token+'\n')
        relay=Relay(lab,'http');cfg=profile(lab,relay.url)
        a,b=[lab/name for name in ('a','b')];aid,bid=[owner('init',data)[0]['id'] for data in (a,b)]
        owner('pair',a,bid);owner('pair',b,aid)
        serving=launch(cli('serve',b,'relay',profile=cfg));assert receive(serving)['addresses']==[]
        evidence(run(cli('probe',a,'relay',bid,'relay',profile=cfg))[0][0])
        stop(serving);wait(lambda:relay.stats()['active']==0)
        before=relay.stats()['accepted']
        retained=json.loads(cfg.read_text())['source']
        set_infrastructure_enabled(cfg,False)
        (lab/'relay.token').rename(lab/'held-token')  # Disabled must not read it.
        sink=Trap();traps.append(sink)
        env=dict(child_environment,HTTP_PROXY=sink.url,HTTPS_PROXY=sink.url,ALL_PROXY=sink.url,http_proxy=sink.url,https_proxy=sink.url,all_proxy=sink.url,NO_PROXY='',no_proxy='')
        run(cli('serve',b,'relay',profile=cfg),success=False,env=env)
        serving=launch(cli('serve',b,'127.0.0.1:0',profile=cfg));ready=receive(serving)
        assert ready['mode']=='direct-private' and len(ready['addresses'])==1
        direct=run(cli('probe',a,'127.0.0.1:0',bid,ready['addresses'][0],profile=cfg),env=env)[0][0]
        assert direct['ok'] and direct['reply']['node']==bid and direct['reply']['subject']==aid
        assert direct['_network']['mode']=='direct_private'
        owner('revoke',b,aid)
        run(cli('probe',a,'127.0.0.1:0',bid,ready['addresses'][0],profile=cfg),success=False,env=env)
        assert relay.stats()['active']==0 and relay.stats()['accepted']==before and sink.count==0
        stop(serving);owner('pair',b,aid)
        set_infrastructure_enabled(cfg,True)
        run(cli('serve',b,'relay',profile=cfg),success=False)
        assert relay.stats()['active']==0 and relay.stats()['accepted']==before
        (lab/'held-token').rename(lab/'relay.token')
        assert json.loads(cfg.read_text())['source']==retained
        serving=launch(cli('serve',b,'relay',profile=cfg));assert receive(serving)['addresses']==[]
        evidence(run(cli('probe',a,'relay',bid,'relay',profile=cfg))[0][0])
        stop(serving);wait(lambda:relay.stats()['active']==0)
        assert relay.stats()['accepted']>before and sink.count==0
        relay.stop()
        switch_evidence=dict(retained_source=True,disabled_credentials_unread=True,disabled_new_registrations=0,
                             forbidden_receiver_connections=0,disabled_direct_business=True,disabled_revocation_denied=True,
                             explicit_reenable=True,reenable_requires_credentials=True,relay_registrations_reclaimed=True)
        passed.append('versioned_source_disable_reopen_reenable_and_revocation')
    for log in root.glob('*.stderr'):no_secret(log.read_bytes())
    report={'passed':True,'cases':passed,'scope':'isolated native iroh Relay 1.7 HTTP/verified HTTPS and real PTY; public production checks separate',
            'configuration':'infrastructure_v1' if infrastructure_v1 else 'legacy','source_switch':switch_evidence}
finally:
    active_error=sys.exc_info()[1]
    primary=active_error is not None and not (isinstance(active_error,SystemExit) and active_error.code in (None,0))
    cleanup_errors=[]
    if not infrastructure_v1:
        for runtime,session in sessions:
            try:run([node,'request',runtime,json.dumps({'End':{'session':session['id'],'generation':session['generation']}})])
            except Exception:pass
    for p in children:
        try:
            if p.poll() is None:p.kill();p.wait(timeout=5)
        except Exception as error:cleanup_errors.append(type(error).__name__)
    for trap in traps:
        try:trap.close()
        except Exception as error:cleanup_errors.append(type(error).__name__)
    for own in owned_runtimes:
        cleanup=own.cleanup();own.publish(cleanup,own.root/'fixture-cleanup.json')
        cleanup_errors.extend(cleanup['failures'])
    if cleanup_errors and not primary:raise RuntimeError('owned Relay fixture cleanup failed')
(root/'result.json').write_text(json.dumps(report,indent=2)+'\n');print(json.dumps(report))

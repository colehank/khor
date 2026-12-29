#!/usr/bin/env python3
"""Opt-in Linux local Relay pool contract. No builds, installed data, or public services."""
import argparse
import hashlib
from http.server import BaseHTTPRequestHandler, HTTPServer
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
import threading
from urllib.parse import urlsplit
from tcp_scope import TcpScope
from pool_observation import PoolObservation,validate_pty_evidence,selected_pool_source
sys.dont_write_bytecode=True
sys.path.insert(0,str(Path(__file__).resolve().parents[1]/'runtime'))
from verify import Lab,wait_for
sys.path.insert(0,str(Path(__file__).resolve().parents[1]/'peer-relay'))
from local_trace import LocalTrace


def main():
    parser=argparse.ArgumentParser(description=__doc__)
    for name in ('peer','node','host','relay','tcp-scope','udp-gate','root'):parser.add_argument('--'+name,required=True,type=Path)
    parser.add_argument('--sources',type=int,choices=(2,3,4),default=2,help='freeze this independent owned pool size before starting (default: 2)')
    parser.add_argument('--observe-pool-routes',action='store_true',help='optional same-CLI bounded pool index observations; no route/control change')
    args=parser.parse_args()
    assert __debug__ and sys.platform.startswith('linux') and sys.byteorder=='little'
    for name in ('peer','node','host','relay','tcp_scope','udp_gate'):setattr(args,name,getattr(args,name).resolve(strict=True))
    for key in ('HTTP_PROXY','HTTPS_PROXY','ALL_PROXY','http_proxy','https_proxy','all_proxy','NO_PROXY','no_proxy','LD_PRELOAD'):
        os.environ.pop(key,None)
    root=args.root.resolve();os.umask(0o077);root.mkdir(mode=0o700)
    children=[];buffers={};scopes=[];secrets=[];ipc=set();relays=[];servers=[];sockets=[];observer_controls=set()
    run_started=time.monotonic()
    business=dict(input_submissions=0,original_receipt_delivered=False,original_receipt_after_fault=False,
                  exact_effect_count=None,original_shell_binding=False,original_generation_digest=False,
                  read_after_fault=False,revoke_read_denied=False,revoke_input_denied=False)
    report=dict(passed=False,scope='owned IPv4 loopback TCP; native UDP suppressed; no discovery',cases=[],
                business_evidence=business,timing=dict(input_and_effect_ms=None,failover_read_ms=None),
                pool_policy=dict(sources=args.sources,selected_before=None,selected_after=None,force_others_idle=False,disabled_no_network=False))
    lab=Lab(root/'runtime',args.node,args.host)
    phase='setup';error=None;observations=PoolObservation(args.observe_pool_routes);traces={}
    udp=root/'udp';udp.write_bytes(struct.pack('QQQ',1,0,0))

    def port(origin):
        value=urlsplit(origin)
        assert value.scheme=='http' and value.hostname=='127.0.0.1' and value.port
        return value.port

    def environment(ports):
        scope=TcpScope(root/f'scope-{len(scopes)}',set(ports)|ipc);scopes.append(scope)
        return scope.environment(args.tcp_scope,udp_library=args.udp_gate,udp_gate=udp),scope

    def launch(command,ports=None,role=None):
        env,scope=environment(ports) if ports is not None else (None,None)
        log_path=root/f'child-{len(children)}.stderr'
        if role is None:
            with log_path.open('wb') as log:
                process=subprocess.Popen(list(map(str,command)),stdin=subprocess.PIPE,stdout=subprocess.PIPE,stderr=log,env=env)
        else:
            process=subprocess.Popen(list(map(str,command)),stdin=subprocess.PIPE,stdout=subprocess.PIPE,stderr=subprocess.PIPE,env=env)
            traces[process]=(LocalTrace(process.stderr,observer=observations.observer(role)),log_path)
        children.append(process);buffers[process.pid]=b''
        return process,scope

    def receive(process,seconds=5):
        deadline=time.monotonic()+seconds
        while b'\n' not in buffers[process.pid]:
            left=deadline-time.monotonic()
            assert left>0 and select.select([process.stdout],[],[],left)[0],'fixture reply deadline'
            data=os.read(process.stdout.fileno(),262144)
            assert data and not any(secret.encode() in data for secret in secrets),'fixture closed or credential leaked'
            buffers[process.pid]+=data
        row,buffers[process.pid]=buffers[process.pid].split(b'\n',1)
        return json.loads(row)

    def act(process,action,seconds=5):
        process.stdin.write((json.dumps(action)+'\n').encode());process.stdin.flush()
        return receive(process,seconds)

    def stop(process):
        if process.poll() is not None:return
        process.send_signal(signal.SIGINT)
        try:process.wait(timeout=5)
        except subprocess.TimeoutExpired:
            process.terminate()
            try:process.wait(timeout=1)
            except subprocess.TimeoutExpired:process.kill();process.wait(timeout=1)
            raise RuntimeError('owned child required forced cleanup') from None

    def run(command,ok=True,ports=None,reason=None):
        env,scope=environment([] if ports is None else ports)
        result=subprocess.run(list(map(str,command)),capture_output=True,timeout=12,env=env)
        assert not any(secret.encode() in result.stdout+result.stderr for secret in secrets),'credential leaked'
        assert (result.returncode==0)==ok,'unexpected local command outcome'
        if reason is not None:assert reason.encode() in result.stderr,'wrong rejection category'
        return ([json.loads(row) for row in result.stdout.splitlines()] if ok else []),scope

    def peer(*command,profile=None):return [args.peer,*(['--network',profile] if profile else []),*(['--observe-network'] if args.observe_pool_routes and profile else []),*command]
    def stats(index):
        process=relays[index][0];process.stdin.write(b'stats\n');process.stdin.flush();return receive(process)
    def clean(scope):assert scope.counters()['denied']==0,'unapproved TCP attempt'
    def profile(name,source,enabled=True):
        path=root/(name+'.json');path.write_text(json.dumps(dict(mode='infrastructure_v1',enabled=enabled,source=source)));return path
    def evidence(reply):return selected_pool_source(reply,args.sources)

    try:
        for index in range(args.sources):
            token=os.urandom(24).hex();secrets.append(token)
            token_path=root/f'token-{index}';token_path.write_text(token+'\n')
            process,_=launch([args.relay,'http',token_path]);ready=receive(process)
            assert ready['native_version']=='1.7.0' and not ready['tls']
            relays.append((process,ready['relay_url'],token_path.name))
            port(ready['relay_url'])
        entries=[dict(relay_url=url,token_file=token) for _,url,token in relays]
        ports=[port(url) for _,url,_ in relays]
        # Prove the observer works, without contacting any port80 listener.
        phase='scope_calibration'
        env,calibration=environment([ports[0]]);observer_controls.add(calibration)
        code='import socket; s=socket.socket(); s.settimeout(1); s.connect(("127.0.0.1",80))'
        result=subprocess.run([sys.executable,'-I','-c',code],env=env,capture_output=True,timeout=3)
        assert result.returncode!=0 and calibration.counters()['denied']==calibration.counters()['port80']==1
        a,b=root/'caller',root/'provider'
        aid=run(peer('init',a))[0][0]['id'];bid=run(peer('init',b))[0][0]['id']
        run(peer('pair',a,bid));run(peer('pair',b,aid))
        # A legacy automatic endpoint is a native-stack positive observer control.
        legacy=root/'legacy.json';legacy.write_text(json.dumps(dict(mode='auto_direct_relay',**entries[0])))
        control,control_scope=launch(peer('serve',b,'127.0.0.1:0',profile=legacy),[ports[0]])
        observer_controls.add(control_scope)
        receive(control);wait_for(lambda:control_scope.counters()['port80']>0,timeout=2);stop(control)
        assert control_scope.counters()['denied']==control_scope.counters()['port80']
        report['cases'].append('legacy_optional_port80_attempt_observed_and_blocked')
        force=profile('force',dict(kind='self_hosted_relay',selection='force',**entries[0]))
        forced,force_scope=launch(peer('serve',b,'relay',profile=force),[ports[0]])
        assert receive(forced)['addresses']==[];time.sleep(.4);stop(forced);clean(force_scope)
        wait_for(lambda:all(stats(index)['active']==0 for index in range(args.sources)),timeout=2)
        report['pool_policy']['force_others_idle']=True
        report['cases'].append('force_never_adds_an_origin')
        phase='pool_setup'
        config=profile('pool',dict(kind='self_hosted_auto_pool',selection='automatic',relays=entries))
        lab.start();lab.ready();session=lab.create('pool-shell',args=['-i'])
        ipc.add(lab.endpoint()['port'])
        record=json.loads((lab.root/'sessions'/session['id']/'session.json').read_text())
        assert record['id']==session['id'] and record['generation']==session['generation']
        ipc.add(record['endpoint']['port'])
        run(peer('grant-terminal',b,lab.root,aid,session['id'],'write'))
        # A bad approved origin may redirect only to an owned forbidden trap.
        # Neither observer blocking nor a ready status can count as business success.
        phase='bad_entry_and_redirect'
        trap=socket.socket();trap.bind(('127.0.0.1',0));trap.listen();trap.setblocking(False);sockets.append(trap)
        target=f'http://127.0.0.1:{trap.getsockname()[1]}/'
        hits=[0]
        class Redirect(BaseHTTPRequestHandler):
            timeout=.5
            def do_GET(self):
                hits[0]+=1
                self.send_response(302);self.send_header('Location',target);self.send_header('Content-Length','0');self.end_headers()
            def log_message(self,*unused):pass
        redirect=HTTPServer(('127.0.0.1',0),Redirect);redirect.timeout=.2
        thread=threading.Thread(target=redirect.serve_forever,daemon=True);thread.start();servers.append((redirect,thread))
        bad_port=redirect.server_address[1]
        bad=profile('bad-entry',dict(kind='self_hosted_auto_pool',selection='automatic',relays=[dict(relay_url=f'http://127.0.0.1:{bad_port}/',token_file=entries[0]['token_file']),*entries[1:]]))
        bad_server,bad_server_scope=launch(peer('serve-terminal',b,'native-auto',lab.root,profile=bad),[bad_port,*ports[1:]])
        receive(bad_server)
        bad_client,bad_client_scope=launch(peer('terminal',a,'native-auto',bid,'native-auto',session['id'],session['generation'],'bad-view','read',profile=bad),[bad_port,*ports[1:]])
        assert evidence(receive(bad_client)) in range(1,args.sources)
        assert evidence(act(bad_client,dict(op='read',cursor=0))) in range(1,args.sources)
        bad_client.stdin.close();assert bad_client.wait(timeout=5)==0;stop(bad_server)
        clean(bad_client_scope);clean(bad_server_scope)
        wait_for(lambda:all(stats(index)['active']==0 for index in range(1,args.sources)),timeout=2)
        assert hits[0]>0,'bad source was not exercised'
        try:
            unexpected,_=trap.accept();unexpected.close();raise AssertionError('redirect reached forbidden receiver')
        except BlockingIOError:pass
        report['cases'].append('bad_approved_source_preserves_target_and_never_follows_redirect')
        serving,serving_scope=launch(peer('serve-terminal',b,'native-auto',lab.root,profile=config),ports,role='target')
        ready=receive(serving);assert ready['id']==bid and ready['_network']['udp_bound']
        client,client_scope=launch(peer('terminal',a,'native-auto',bid,'native-auto',session['id'],session['generation'],'pool-view','write',profile=config),ports,role='controller')
        attached=receive(client);selected=evidence(attached)
        assert attached['value']['session']['shell_pid']==session['shell_pid'] and selected in range(args.sources)
        business['original_shell_binding']=True
        phase='one_input'
        command=b"printf 'X:%s\\n' $$ >> pool-effects; printf 'POOL_DONE\\n'\n"
        started=time.monotonic();business['input_submissions']+=1
        answer=act(client,dict(op='input',request='1',bytes=list(command)))
        while True:
            assert answer['ok'],'input or original receipt denied'
            receipt=answer['value'];assert receipt['generation']==session['generation'] and receipt['digest']==hashlib.sha256(command).hexdigest()
            if receipt['state']=='delivered':break
            assert receipt['state']=='unknown' and time.monotonic()-started<4.98
            time.sleep(.02);answer=act(client,dict(op='receipt',request='1'),5-(time.monotonic()-started))
        business['original_receipt_delivered']=True
        assert time.monotonic()-started<5,'original input budget exhausted'
        effect=lab.root/'pool-effects';expected=f"X:{session['shell_pid']}\n".encode()
        wait_for(lambda:effect.exists() and effect.read_bytes()==expected,timeout=5-(time.monotonic()-started))
        business['exact_effect_count']=1
        report['timing']['input_and_effect_ms']=(time.monotonic()-started)*1000
        before=act(client,dict(op='read',cursor=0));selected=evidence(before)
        assert effect.read_bytes()==expected
        report['pool_policy']['selected_before']=selected
        phase='selected_relay_failure'
        relays[selected][0].stdin.write(b'stop\n');relays[selected][0].stdin.flush();assert relays[selected][0].wait(timeout=5)==0
        # Exactly one pending Read, under the original five-second business budget.
        observations.mark('selected_read_begin');read_started=time.monotonic()
        after=act(client,dict(op='read',cursor=before['value']['next']))
        report['timing']['failover_read_ms']=(time.monotonic()-read_started)*1000
        observations.mark('selected_read_returned')
        recovered=evidence(after);assert recovered!=selected
        report['pool_policy']['selected_after']=recovered
        business['read_after_fault']=True
        original=act(client,dict(op='receipt',request='1'));assert original['ok'] and original['value']['state']=='delivered'
        business['original_receipt_after_fault']=True
        assert original['value']['generation']==session['generation'] and original['value']['digest']==hashlib.sha256(command).hexdigest()
        business['original_generation_digest']=True
        assert effect.read_bytes()==expected
        clean(client_scope);clean(serving_scope)
        survivors=[index for index in range(args.sources) if index!=selected]
        assert all(stats(index)['denied']==0 for index in survivors),'per-source token not isolated'
        report['cases'].append('native_pool_original_read_original_receipt_one_effect_after_selected_relay_loss')
        phase='withdrawal'
        run(peer('revoke-terminal',b,aid,session['id']))
        assert not act(client,dict(op='read',cursor=0))['ok']
        business['revoke_read_denied']=True
        denied=act(client,dict(op='input',request='2',bytes=list(b'printf BAD >> pool-effects\n')))
        assert not denied['ok'] and effect.read_bytes()==expected
        business['revoke_input_denied']=True
        stop(client);stop(serving)
        wait_for(lambda:all(stats(index)['active']==0 for index in survivors),timeout=2)
        phase='disabled'
        disabled=profile('disabled',dict(kind='self_hosted_auto_pool',selection='automatic',relays=entries),False)
        for _,_,token in relays:(root/token).rename(root/(token+'-held'))
        direct,direct_scope=launch(peer('serve',b,'127.0.0.1:0',profile=disabled),[])
        assert receive(direct)['mode']=='direct-private';time.sleep(.4);stop(direct)
        assert direct_scope.counters()==dict(allowed=0,denied=0,port80=0)
        report['pool_policy']['disabled_no_network']=True
        report['cases'].append('disabled_pool_never_reads_credentials_or_attempts_infrastructure')
        assert struct.unpack('QQQ',udp.read_bytes())[1]>0,'native UDP suppression was not exercised'
        validate_pty_evidence(business)
        report['passed']=True
    except Exception as caught:
        observations.mark('first_failure')
        error=caught;report['failure']=dict(phase=phase,kind=type(caught).__name__)
    finally:
        observations.mark('cleanup_begin')
        cleanup=[];diagnostics=[];fixture_clean=False
        for server,thread in servers:
            server.shutdown();server.server_close();thread.join(timeout=1)
            if thread.is_alive():cleanup.append('ServerThreadAlive')
        for owned in sockets:owned.close()
        for child in reversed(children):
            try:stop(child)
            except Exception as caught:cleanup.append(type(caught).__name__)
        for child,(trace,log_path) in traces.items():
            try:log_path.write_bytes(trace.finish())
            except Exception:diagnostics.append('DiagnosticCollectionFailed')
            finally:child.stderr.close()
        try:lab.cleanup();fixture_clean=True
        except Exception as caught:cleanup.append(type(caught).__name__)
        for scope in scopes:
            if scope not in observer_controls and scope.counters()['denied']:cleanup.append('UnapprovedTcpAttempt')
        report['tcp_scopes']=[scope.counters() for scope in scopes]
        observations.mark('cleanup_end')
        report['network_observation']=observations.snapshot()
        if report['network_observation']['invalid'] or report['network_observation']['overflow']:diagnostics.append('DiagnosticBoundsOrSchema')
        report['diagnostic_errors']=diagnostics
        report['cleanup_errors']=cleanup
        report['cleanup_evidence']=dict(owned_children=len(children),reaped_children=sum(child.poll() is not None for child in children),fixture_confirmed=fixture_clean)
        report['total_elapsed_ms']=(time.monotonic()-run_started)*1000
        if cleanup or diagnostics:report['passed']=False
        (root/'result.json').write_text(json.dumps(report,indent=2)+'\n')
    if error is not None or not report['passed']:raise RuntimeError('local pool contract failed; inspect private result') from None
    print(json.dumps(dict(passed=True,cases=report['cases'])))


if __name__=='__main__':main()

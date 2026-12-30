#!/usr/bin/env python3
"""Opt-in Linux real PTY/QUIC NAT rebinding, using owned loopback sockets only."""
import argparse
import hashlib
import importlib.util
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
sys.dont_write_bytecode=True
from address_flow import AddressFlow,loopback,migration_proof


class ChannelClosed(RuntimeError):pass


def fixture_api():
    """Reviewed integration is required before directory writes or processes."""
    root=Path(__file__).resolve().parents[1]
    sys.path.insert(0,str(root/'runtime'));sys.path.insert(0,str(root/'recovery'))
    try:
        path=root/'runtime/verify.py'
        spec=importlib.util.spec_from_file_location('khor_g6_runtime',path)
        module=importlib.util.module_from_spec(spec);spec.loader.exec_module(module)
        helper=module.FixtureCleanup
        assert helper._valid_id('g6-shell') and not helper._valid_id('g6_shell')
        assert all(callable(getattr(helper,name,None)) for name in ('register','cleanup','publish'))
        from receipt import confirm_delivery
        from effect import wait_for_effect
        return module,confirm_delivery,wait_for_effect
    except Exception:
        raise RuntimeError('G6 fixture requires reviewed cleanup integration bf90c72da / 5d242c459') from None


def main():
    parser=argparse.ArgumentParser(description=__doc__)
    for name in ('peer','node','host','gate','root'):parser.add_argument('--'+name,type=Path,required=True)
    parser.add_argument('--family',choices=('ipv4','ipv6'),required=True)
    parser.add_argument('--case',choices=('stable','rebind','blackhole'),required=True)
    args=parser.parse_args()
    run_case(args)


def run_case(args,*,isolated=None,application=None):
    api,confirm_delivery,wait_for_effect=fixture_api()
    if not __debug__ or not sys.platform.startswith('linux') or sys.byteorder!='little':
        raise RuntimeError('G6 real fixture requires Linux little endian without Python -O')
    for name in ('peer','node','host','gate'):setattr(args,name,getattr(args,name).resolve(strict=True))
    for key in ('HTTP_PROXY','HTTPS_PROXY','ALL_PROXY','http_proxy','https_proxy','all_proxy','NO_PROXY','no_proxy','LD_PRELOAD'):
        os.environ.pop(key,None)
    os.umask(0o077);root=args.root.resolve();root.mkdir(mode=0o700)
    family=socket.AF_INET if args.family=='ipv4' else socket.AF_INET6
    host='127.0.0.1' if family==socket.AF_INET else '::1'
    children=[];buffers={};gates=[];flow=None;reserved=None;lab=None;phase='setup';failure=None
    result=dict(passed=False,family=args.family,case=args.case,scope='owned_loopback_nat_rebinding',
                input_submissions=0,withdrawn_input_submissions=0,nic_change='unmeasured',prefix_change='unmeasured',energy='unmeasured')

    if isolated is not None:
        isolated.recheck()
        result.update(isolated.summary())

    def text(address):return f'{address[0]}:{address[1]}' if family==socket.AF_INET else f'[{address[0]}]:{address[1]}'
    def parsed(value):
        hostname,port=value.rsplit(':',1)
        return loopback((hostname.strip('[]'),int(port)),family)
    def gate(name,port):
        path=root/(name+'.udp');path.write_bytes(struct.pack('QQQ',4|(port<<16),0,0));gates.append(path)
        return dict(os.environ,LD_PRELOAD=str(args.gate),KHOR_TEST_UDP_GATE=str(path))
    def launch(command,env=None):
        with (root/f'child-{len(children)}.stderr').open('wb') as log:
            process=subprocess.Popen(list(map(str,command)),stdin=subprocess.PIPE,stdout=subprocess.PIPE,stderr=log,env=env)
        children.append(process);buffers[process.pid]=b'';return process
    def peer(*command):return [args.peer,'--observe-network',*command]
    def run(*command):
        completed=subprocess.run(peer(*command),capture_output=True,timeout=10)
        assert completed.returncode==0,'owned preparation command failed'
        return [json.loads(row) for row in completed.stdout.splitlines()]
    def receive(process,deadline):
        while b'\n' not in buffers[process.pid]:
            remaining=deadline-time.monotonic()
            if remaining<=0 or not select.select([process.stdout],[],[],remaining)[0]:raise TimeoutError('original reply deadline')
            data=os.read(process.stdout.fileno(),262144)
            if not data:raise ChannelClosed('owned channel closed')
            buffers[process.pid]+=data
            assert len(buffers[process.pid])<=524288,'oversized owned fixture reply'
        row,buffers[process.pid]=buffers[process.pid].split(b'\n',1)
        reply=json.loads(row)
        if time.monotonic()>=deadline:raise TimeoutError('late original reply')
        return reply
    def act(process,command,deadline):
        assert time.monotonic()<deadline
        process.stdin.write((json.dumps(command)+'\n').encode());process.stdin.flush()
        return receive(process,deadline)
    def evidence(reply):
        assert reply.get('ok') is True,'business reply rejected'
        after=reply['_network']['after'];route=after['route_evidence']
        selected=[path for path in after['paths'] if path['selected']]
        assert len(selected)==1 and selected[0]['kind']=='ip'
        assert after['mode']=='direct_private' and not after['isolated'] and after.get('recoveries',0)==0
        assert route['selected_executor']=='primary_endpoint' and route['authenticated_reconnections']==0
        return reply['value']
    def stop(process):
        if process.poll() is not None:return
        process.send_signal(signal.SIGINT)
        try:process.wait(timeout=5)
        except subprocess.TimeoutExpired:
            process.kill();process.wait(timeout=1)
            raise RuntimeError('owned child required forced cleanup') from None

    try:
        lab=api.Lab(root/'runtime',args.node,args.host)
        assert isinstance(lab.fixture_cleanup,api.FixtureCleanup)
        lab.start();lab.ready();session=lab.create('g6-shell',args=['-i'])
        node_before=lab.endpoint();record=lab.root/'sessions'/session['id']/'session.json'
        host_before=json.loads(record.read_text())
        a,b=root/'caller',root/'provider'
        aid,bid=[run('init',store)[0]['id'] for store in (a,b)]
        run('pair',a,bid);run('pair',b,aid)
        if application is not None:
            result['task_context']=application.report
            application.prepare(root=root,lab=lab,session=session,provider=b,provider_id=bid,host=host,peer=run)
        # Reserve only our own client port; a failed handoff remains preparation failure.
        reserved=socket.socket(family,socket.SOCK_DGRAM)
        if family==socket.AF_INET6:reserved.setsockopt(socket.IPPROTO_IPV6,socket.IPV6_V6ONLY,1)
        reserved.bind((host,0));client_address=reserved.getsockname()[:2]
        service=(peer('serve-terminal',b,text((host,0)),lab.root) if application is None
                 else application.server_command(text((host,0)),lab.root))
        serving=launch(service,gate('provider',client_address[1]))
        ready=receive(serving,time.monotonic()+8)
        assert ready['id']==bid and len(ready['addresses'])==1
        target=parsed(ready['addresses'][0]);assert target[0]==host
        if application is not None:application.ready(text(target))
        flow=(AddressFlow(family,client_address,target,second_host='127.0.0.2' if family==socket.AF_INET else None)
              if isolated is None else isolated.flow(family,client_address,target))
        run('grant-terminal',b,lab.root,aid,session['id'],'write')
        env=gate('caller',target[1]);reserved.close();reserved=None
        client=launch(peer('terminal',a,text(client_address),bid,text(flow.hint),session['id'],session['generation'],'g6-view','write'),env)
        phase='attach'
        attached=evidence(receive(client,time.monotonic()+5))
        assert attached['session']['shell_pid']==session['shell_pid']
        phase='one_input'
        command=b"printf 'G6:%s\\n' $$ >> g6-effects; printf 'G6_DONE\\n'\n"
        deadline=time.monotonic()+5;result['input_submissions']+=1
        initial=act(client,dict(op='input',request='1',bytes=list(command)),deadline)
        confirm_delivery(initial,'1',session['generation'],hashlib.sha256(command).hexdigest(),deadline,
                         lambda request,left:act(client,dict(op='receipt',request=request),time.monotonic()+left))
        expected=f"G6:{session['shell_pid']}\n".encode();effect=lab.root/'g6-effects'
        remaining=deadline-time.monotonic();assert remaining>0
        wait_for_effect(effect,expected,within=remaining)
        before_reply=act(client,dict(op='read',cursor=0),time.monotonic()+5)
        assert b'G6_DONE' in bytes(evidence(before_reply)['bytes'])
        assert flow.snapshot()['routes'][0]['sent']>0 and flow.snapshot()['routes'][0]['received']>0
        phase='original_read_after_change'
        started=time.monotonic();deadline=started+5
        before=flow.snapshot() if args.case=='stable' else flow.switch(blackhole=args.case=='blackhole')
        read_sent=1
        try:
            reply=act(client,dict(op='read',cursor=0),deadline)
        except (TimeoutError,ChannelClosed) as error:
            assert args.case=='blackhole','original Read did not recover'
            result['read_result']='no_business_reply_under_blackhole'
            result['read_failure']=type(error).__name__
        else:
            assert args.case!='blackhole','blackholed fixture still completed business'
            assert b'G6_DONE' in bytes(evidence(reply)['bytes'])
            result['read_result']='same_primary_connection_business_reply'
        result['read_elapsed_ms']=(time.monotonic()-started)*1000
        result['read_submissions_after_change']=read_sent
        if isolated is not None:
            result['tuple_change']=isolated.tuple_proof(flow)
            if result['tuple_change']['actual_source_address_change']:
                result['prefix_change']=result['tuple_change']['configured_prefix_relation']
        after=flow.snapshot()
        if args.case!='stable':migration_proof(before,after,blackhole=args.case=='blackhole')
        else:assert after['active']==0 and after['routes'][1]['sent']==after['routes'][1]['received']==0
        assert lab.processes[0].poll() is None and serving.poll() is None
        assert lab.endpoint()==node_before and json.loads(record.read_text())==host_before
        receipt=lab.call({'Receipt':lab.target(session,request='1')})
        assert receipt['state']=='delivered' and receipt['generation']==session['generation'] and receipt['digest']==hashlib.sha256(command).hexdigest()
        assert effect.read_bytes()==expected and result['input_submissions']==1
        result['original_node_host_shell_and_receipt']=True
        if application is not None:
            phase='independent_original_task_context'
            application.after_change()
            assert lab.processes[0].poll() is None and serving.poll() is None
            assert lab.endpoint()==node_before and json.loads(record.read_text())==host_before
            assert lab.call({'Receipt':lab.target(session,request='1')})==receipt and effect.read_bytes()==expected
            result['task_context_original_owner_intact']=True
        if args.case!='blackhole':
            phase='withdrawal'
            run('revoke-terminal',b,aid,session['id'])
            assert not act(client,dict(op='read',cursor=0),time.monotonic()+5)['ok']
            result['withdrawn_input_submissions']+=1
            assert not act(client,dict(op='input',request='2',bytes=list(b'printf BAD >> g6-effects\n')),time.monotonic()+5)['ok']
            assert effect.read_bytes()==expected
            result['withdrawal_denied']=True
        result['passed']=True
    except Exception as error:
        failure=error;result['failure']=dict(phase=phase,kind=type(error).__name__)
    finally:
        cleanup=[]
        for child in reversed(children):
            try:stop(child)
            except Exception as error:cleanup.append(type(error).__name__)
        if flow is not None:
            try:flow.close()
            except Exception as error:cleanup.append(type(error).__name__)
            result['forwarding']=flow.snapshot()
        if reserved is not None:reserved.close()
        if lab is not None:
            try:lab.cleanup()
            except Exception as error:cleanup.append(type(error).__name__)
        result['bypass_dropped_packets']=[struct.unpack('QQQ',path.read_bytes())[1] for path in gates]
        result['cleanup_errors']=cleanup
        if cleanup:result['passed']=False
        (root/'result.json').write_text(json.dumps(result,indent=2)+'\n')
    if failure is not None or not result['passed']:raise RuntimeError('G6 real fixture failed; inspect private fixed-phase result') from None
    print(json.dumps(dict(passed=True,family=args.family,case=args.case,read_result=result['read_result'])))


if __name__=='__main__':main()

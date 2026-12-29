#!/usr/bin/env python3
"""Prerequisite only: real read-only two-leg candidate must not steal a live writer."""
import argparse
import fcntl
import json
import os
from pathlib import Path
import select
import signal
import subprocess
import sys
import time
from create_receipt import create_session
sys.path.insert(0,str(Path(__file__).resolve().parents[1]/'recovery'))
from runtime_gate import RuntimeGate


def main():
    p=argparse.ArgumentParser(description=__doc__)
    for name in ('peer','node','host','root'):p.add_argument('--'+name,type=Path,required=True)
    p.add_argument('--legacy-peer',type=Path)
    args=p.parse_args();os.umask(0o077);root=args.root.resolve();root.mkdir(mode=0o700)
    peer,node,host=(str(getattr(args,name).resolve()) for name in ('peer','node','host'))
    children=[];buffers={};sessions=[];gate=None
    result=dict(passed=False,phase='setup',product_choice_enabled=False,legacy_writer=args.legacy_peer is not None)
    def launch(binary,*cmd,env=None):
        with (root/('child-%d.stderr'%len(children))).open('wb') as log:
            child=subprocess.Popen([binary,*map(str,cmd)],stdin=subprocess.PIPE,stdout=subprocess.PIPE,stderr=log,env=env)
        children.append(child);buffers[child.pid]=b'';return child
    def receive(child,seconds=7):
        until=time.monotonic()+seconds
        while b'\n' not in buffers[child.pid]:
            left=until-time.monotonic()
            if left<=0 or not select.select([child.stdout],[],[],left)[0]:raise TimeoutError('fixture_reply')
            block=os.read(child.stdout.fileno(),262144)
            if not block:raise EOFError('fixture_child_exited')
            buffers[child.pid]+=block
        line,buffers[child.pid]=buffers[child.pid].split(b'\n',1);return json.loads(line)
    def run(*cmd):
        child=subprocess.run([peer,*map(str,cmd)],capture_output=True,timeout=15)
        assert child.returncode==0,'fixture_admin_failed'
        return json.loads(child.stdout)
    def act(child,value):
        child.stdin.write((json.dumps(value)+'\n').encode());child.stdin.flush();return receive(child)
    def wait(check,seconds=8):
        until=time.monotonic()+seconds
        while time.monotonic()<until:
            if check():return
            time.sleep(.02)
        raise TimeoutError('fixture_condition')
    def config(name,value):
        path=root/name;path.write_text(json.dumps(value));return path
    def slots(data):
        count=0
        for i in range(8):
            path=data/('peer-relay-slot-%d.lock'%i)
            if not path.exists():continue
            with path.open('r+b') as file:
                try:fcntl.flock(file,fcntl.LOCK_EX|fcntl.LOCK_NB)
                except BlockingIOError:count+=1
        return count
    try:
        runtime=root/'runtime';runtime.mkdir(mode=0o700)
        serving=launch(node,'serve',runtime,host);wait(lambda:(runtime/'node.json').exists())
        create_session(node,runtime,dict(request='read-candidate',cwd=str(root),program='/bin/sh',args=['-i']),sessions.append)
        session=sessions[0]
        gate=RuntimeGate(root/'gateway',runtime,session)
        arrivals=[];gate.on_read=lambda scope:arrivals.append(scope.get('cursor'))
        a,m,b=(root/name for name in ('a','m','b'))
        aid,mid,bid=[run('init',data)['id'] for data in (a,m,b)]
        for data,ids in ((a,(mid,bid)),(m,(aid,bid)),(b,(aid,mid))):
            for identity in ids:run('pair',data,identity)
        run('grant-terminal',b,gate.root,aid,session['id'],'write')
        target=launch(peer,*(['--allow-read-candidate-lease'] if args.legacy_peer else []),'serve-terminal-relay',b,'127.0.0.1:0',gate.root);baddr=receive(target)['addresses'][0]
        middle=launch(peer,'serve-peer-relay',m,'127.0.0.1:0');maddr=receive(middle)['addresses'][0]
        writer=launch(str(args.legacy_peer.resolve()) if args.legacy_peer else peer,'terminal',a,'127.0.0.1:0',bid,baddr,session['id'],session['generation'],'same-view','write')
        attached_writer=receive(writer);assert attached_writer['ok']
        if args.legacy_peer:assert attached_writer['value']['read_candidate_lease_version']==1,'new_capability_not_seen_by_old_cli'
        before=act(writer,dict(op='write_ready'));assert before['ok'] and before['value']['writable'] is True
        before_offer=before['value']['next_request'];assert before_offer==1
        bg=run('forward-allow',b,'target',config('target.json',dict(source=aid,middle=mid,session=session['id'],generation=session['generation'])),60000)['grant']
        mg=run('forward-allow',m,'middle',config('middle.json',dict(source=aid,target=bid,target_hint=baddr,target_grant=bg,session=session['id'],generation=session['generation'])),60000)['grant']
        result['phase']='readonly-attach'
        sentinel_before=arrivals.count(2**64-1)
        candidate=launch(peer,'--observe-network','terminal-via',a,'127.0.0.1:0',mid,maddr,mg,bid,session['id'],session['generation'],'same-view','read')
        attached=receive(candidate);assert attached['ok']
        setup_reads=arrivals.count(2**64-1)-sentinel_before
        result['setup_sentinel_reads']=setup_reads
        assert setup_reads==1,'fixed_setup_read_cap_not_met'
        result['phase']='writer-preserved'
        ready=act(writer,dict(op='write_ready'))
        assert ready['ok'] and ready['value']['writable'] is True and ready['value']['next_request']==before_offer
        assert not (root/'effects').exists()
        result['phase']='candidate-reads'
        for _ in range(3):
            reply=act(candidate,dict(op='read',cursor=0));assert reply['ok']
            assert reply['value']['start']==0 and reply['value']['next']==len(reply['value']['bytes'])
        assert act(writer,dict(op='write_ready'))['value']['writable'] is True
        result['phase']='original-input-once'
        command="printf X >> effects\n"
        original=act(writer,dict(op='input',request='1',bytes=list(command.encode())))
        if not original['ok'] or original['value'].get('state')!='delivered':
            wait(lambda:act(writer,dict(op='receipt',request='1'))['value'].get('state')=='delivered')
        wait(lambda:(root/'effects').exists() and (root/'effects').read_bytes()==b'X')
        result['phase']='candidate-write-refused'
        try:
            refused=act(candidate,dict(op='input',request='2',bytes=list(b'printf Y >> effects\n')))
            assert not refused['ok']
        except EOFError:assert candidate.wait(timeout=5)!=0
        candidate.stdin.close()
        if candidate.poll() is None:candidate.wait(timeout=7)
        assert act(writer,dict(op='write_ready'))['value']['writable'] is True
        assert sum(kind=='Input' for kind,_ in gate.calls)==1
        assert (root/'effects').read_bytes()==b'X'
        writer.stdin.close();assert writer.wait(timeout=7)==0
        wait(lambda:[slots(data) for data in (a,m,b)]==[0,0,0])
        history=subprocess.run([node,'request',str(runtime),json.dumps({'History':{'session':session['id']}})],capture_output=True,timeout=8)
        assert history.returncode==0
        current=json.loads(history.stdout);assert current['ok']
        current=current['value']['session']
        assert all(current[key]==session[key] for key in ('id','generation','host_pid','shell_pid'))
        result.update(passed=True,readonly_business_reads=3,original_input_dispatches=1,writer_preserved=True,same_original_pty=True,slots_reclaimed=True)
    except Exception as error:result['failure']=type(error).__name__
    finally:
        cleanup_errors=[]
        for session in sessions:
            try:
                value=subprocess.run([node,'request',str(root/'runtime'),json.dumps({'End':{'session':session['id'],'generation':session['generation']}})],capture_output=True,timeout=8)
                if value.returncode:cleanup_errors.append('end_refused')
            except Exception:cleanup_errors.append('end_failed')
        if gate:gate.close()
        for child in reversed(children):
            try:
                if child.stdin and not child.stdin.closed:child.stdin.close()
                if child.poll() is None:
                    child.send_signal(signal.SIGINT)
                    try:child.wait(timeout=8)
                    except subprocess.TimeoutExpired:child.kill();child.wait(timeout=3);cleanup_errors.append('forced_kill')
                child.stdout.close()
            except Exception:cleanup_errors.append('cleanup_failed')
        result['cleanup_errors']=cleanup_errors
        result['effect_after_stop_once']=(root/'effects').exists() and (root/'effects').read_bytes()==b'X'
        result['passed'] &= not cleanup_errors and result['effect_after_stop_once']
        (root/'admission.json').write_text(json.dumps(result,indent=2))
    return 0 if result['passed'] else 1


if __name__=='__main__':raise SystemExit(main())

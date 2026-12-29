#!/usr/bin/env python3
"""Two supplied real builds, separate synthetic stores, bidirectional rollback."""
import argparse
import hashlib
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile
sys.dont_write_bytecode = True
from vertical import Lab, act, receive, wait_for, run, serve
import approval

NAMES = ('khor-task', 'khor-peer', 'khor-route', 'khor-node', 'khor-session-host')


def task_cycle(first, other, parent):
    root=Path(tempfile.mkdtemp(prefix='task-rollback-',dir=parent));root.chmod(0o700)
    lab=Lab(root/'runtime',first/'khor-node',first/'khor-session-host')
    services=[];clients=[];serial=0;binary=first/'khor-task'
    try:
        node=lab.start();lab.ready()
        a,b=root/'a',root/'b'
        aid,bid=[run(first/'khor-peer','init',p)['id'] for p in (a,b)]
        run(first/'khor-peer','pair',a,bid);run(first/'khor-peer','pair',b,aid)
        run(binary,'init',b)
        gateway,address=serve(binary,b,root,runtime=lab.root);services.append(gateway)
        def rpc(action):
            nonlocal serial
            serial+=1;p=root/f'action-{serial}.json';p.write_text(json.dumps(action));p.chmod(0o600)
            return run(binary,'call',a,'127.0.0.1:0',bid,address,p)
        def ok(action):
            r=rpc(action);assert r['state']=='confirmed',r
            return r['value']
        generation=ok({'op':'info'})['identity']['generation']
        task=ok({'op':'submit','store':generation,'request':'original-task','definition':{
            'goal':'isolated rollback','criteria':['same Shell, original receipts, scoped permission'],
            'execution':{'node':bid,'capability':'terminal'}}})['progress']['task']
        session=lab.create('rollback-shell',args=['-i'])
        binding=dict(task=task,revision=1,node=bid,session=session['id'],generation=session['generation'])
        run(first/'khor-peer','grant-terminal',b,lab.root,aid,session['id'],'write')
        assert ok({'op':'bind_session','binding':binding})==binding
        def view(mode):
            p=subprocess.Popen([str(binary),'terminal',str(a),'127.0.0.1:0',bid,address,
                json.dumps(task),'rollback-view',mode],stdin=subprocess.PIPE,stdout=subprocess.PIPE,
                stderr=(root/f'client-{len(clients)}.stderr').open('w'),text=True)
            clients.append(p);return p,receive(p)
        writer,reply=view('write');assert reply['ok'],reply
        payload=list(b'printf X >> rollback-effect\n')
        assert act(writer,dict(op='input',request='100',bytes=payload))['ok']
        effect=lab.root/'rollback-effect';wait_for(lambda:effect.read_bytes()==b'X')
        writer.terminate();writer.wait(timeout=8)
        stages=[]
        for mode in ('write','revoked','read'):
            if mode=='revoked':run(first/'khor-peer','revoke-terminal',b,aid,session['id'])
            if mode=='read':run(first/'khor-peer','grant-terminal',b,lab.root,aid,session['id'],'read')
            for directory in (other,first):
                gateway.terminate();gateway.wait(timeout=8)
                node.terminate();node.wait(timeout=8)
                node=lab.start(binary=str(directory/'khor-node'));lab.ready()
                binary=directory/'khor-task'
                gateway,rebound=serve(binary,b,root,bind=address,runtime=lab.root);services.append(gateway)
                assert rebound==address
                assert lab.call({'History':{'session':session['id']}})['session']==session
                assert ok({'op':'lookup','request':'original-task'})['task']==task
                if mode=='revoked':
                    assert rpc({'op':'session','task':task})['state']=='denied'
                    p,r=view('read');assert r['state']=='denied',r;p.wait(timeout=8)
                else:
                    assert ok({'op':'session','task':task})==binding
                    assert rpc({'op':'bind_session','binding':dict(binding,generation='stale')})['state']=='denied'
                    p,r=view('resume' if mode=='write' else 'read');assert r['ok'],r
                    assert r['value']['session']['shell_pid']==session['shell_pid']
                    if mode=='write':
                        assert act(p,dict(op='receipt',request='100'))['value']['state']=='delivered'
                        assert not act(p,dict(op='input',request='100',bytes=[120]))['ok']
                    else:
                        assert rpc({'op':'session','task':task,'write':True})['state']=='denied'
                        assert act(p,dict(op='read',cursor=0))['ok']
                    p.terminate();p.wait(timeout=8)
                assert effect.read_bytes()==b'X'
                stages.append(dict(mode=mode,binary=str(directory),same_shell=True,effect_bytes=1))
        report=dict(passed=True,stages=stages,scope='loopback real processes; synthetic private state')
        (root/'result.json').write_text(json.dumps(report)+'\n')
        return report
    finally:
        for p in clients+services:
            if p.poll() is None:p.terminate()
        for p in clients+services:p.wait(timeout=10)
        lab.cleanup()


def main():
    p=argparse.ArgumentParser(description=__doc__)
    for name in ('first','second','root'):p.add_argument('--'+name,type=Path,required=True)
    p.add_argument('--scenario',choices=('all','task','approval'),default='all')
    p.add_argument('--control-same-build',action='store_true')
    args=p.parse_args()
    first,second=args.first.resolve(),args.second.resolve()
    hashes={str(d):{n:hashlib.sha256((d/n).read_bytes()).hexdigest() for n in NAMES} for d in (first,second)}
    if args.control_same_build and (first != second or args.scenario != 'approval'):
        p.error('same-build control requires identical directories and approval scenario')
    if not args.control_same_build and hashes[str(first)]['khor-task']==hashes[str(second)]['khor-task']:
        p.error('task builds must differ')
    args.root.mkdir(mode=0o700,parents=True,exist_ok=False)
    os.chmod(args.root,0o700)
    (args.root/'binary-hashes.json').write_text(json.dumps(hashes,indent=2)+'\n')
    results=[]
    for a,b in (((first,second),) if args.control_same_build else ((first,second),(second,first))):
        for name, test in (
            ('task',lambda:task_cycle(a,b,args.root)),
            *[(('approval-'+phase),lambda phase=phase:approval.verify(a/'khor-route',a/'khor-task',args.root,alternate_task=b/'khor-task',rollback_phase=phase)) for phase in ('pending','approved','revoked')]):
            if args.scenario != 'all' and not name.startswith(args.scenario):
                continue
            row=dict(direction=[str(a),str(b)],scenario=name)
            try:
                test();row['passed']=True
            except Exception as error:
                import traceback
                traceback.print_exc()
                row.update(passed=False,error=type(error).__name__)
            results.append(row)
            (args.root/'results.json').write_text(json.dumps(results,indent=2)+'\n')
    if not all(row['passed'] for row in results):
        raise SystemExit(1)
    (args.root/'passed.json').write_text(json.dumps({'passed':True,'both_directions':not args.control_same_build,'same_build_control':args.control_same_build,'scenario':args.scenario})+'\n')

if __name__=='__main__':
    if not __debug__:raise RuntimeError('acceptance requires assertions')
    main()

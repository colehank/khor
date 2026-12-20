#!/usr/bin/env python3
"""Run the same real effects through a private native Relay V3; no IP fallback."""
import argparse
import json
import os
from pathlib import Path
import secrets
import selectors
import subprocess
import sys
import tempfile
sys.dont_write_bytecode=True


def verify(args):
    root=Path(tempfile.mkdtemp(prefix='r-',dir=args.root));os.chmod(root,0o700)
    token=root/'relay.token';token.write_text(secrets.token_hex(32));os.chmod(token,0o600)
    process=subprocess.Popen([str(args.relay),'http',str(token)],stdin=subprocess.PIPE,stdout=subprocess.PIPE,stderr=(root/'relay.log').open('w'),text=True)
    try:
        ready=selectors.DefaultSelector();ready.register(process.stdout,selectors.EVENT_READ)
        assert ready.select(10),'private Relay not ready'
        line=process.stdout.readline();ready.close();assert line,'private Relay exited'
        network=root/'network.json';network.write_text(json.dumps({'mode':'relay_only','relay_url':json.loads(line)['relay_url'],'token_file':'relay.token'}));os.chmod(network,0o600)
        script=Path(__file__).with_name('delegation.py')
        result=subprocess.run([sys.executable,str(script),'--route',str(args.route),'--task',str(args.task),'--root',str(root),'--network',str(network)],capture_output=True,text=True,timeout=180)
        assert result.returncode==0,(result.stdout,result.stderr)
        value=json.loads(result.stdout);assert value['transport']=='relay_only',value
        # Exercise the exact role-local handoff driver used on physical machines.
        from delegation import Lab, BODY
        lab=Lab(args.route,args.task,root,network=network)
        try:
            state=lab.root/'handoff.json'
            route_file=lab.root/'route.json';route_file.write_text(json.dumps(lab.choice));os.chmod(route_file,0o600)
            target_file=lab.root/'target.json';target_file.write_text(json.dumps(lab.target));os.chmod(target_file,0o600)
            driver=Path(__file__).with_name('delegation_remote.py')
            def role(name,command,*options):
                result=subprocess.run([sys.executable,str(driver),'--task',str(args.task),'--network',str(network),'--data',str(lab.homes[name]),'--state',str(state),command,*map(str,options)],capture_output=True,text=True,timeout=90)
                assert result.returncode==0,(command,result.stdout,result.stderr)
                return json.loads(result.stdout)
            role('a','prepare','--authority',lab.ids['b'],'--hint','relay','--route-file',route_file,'--target-file',target_file,'--operation',1,'--request','role-driver')
            role('b','grant');role('c','executor')
            role('a','approve','--authority',lab.ids['b'],'--hint','relay')
            result=role('a','dispatch','--authority',lab.ids['b'],'--hint','relay','--target-hint','relay')
            assert result['phase']=='complete',result
            assert lab.publisher.posts()==1 and lab.publisher.body(result['operation'])==BODY
            again=role('a','dispatch','--authority',lab.ids['b'],'--hint','relay','--target-hint','relay')
            assert again==result and lab.publisher.posts()==1
            value['physical_role_driver_same_relay_smoke']=True
        finally:lab.close()
        print(json.dumps(value))
    finally:
        if process.poll() is None:
            process.stdin.write('stop\n');process.stdin.flush()
            try:process.wait(timeout=10)
            except subprocess.TimeoutExpired:process.kill();process.wait(timeout=10)


if __name__=='__main__':
    parser=argparse.ArgumentParser()
    for key in ('relay','route','task','root'):parser.add_argument('--'+key,type=Path,required=True)
    args=parser.parse_args()
    for key in ('relay','route','task','root'):setattr(args,key,getattr(args,key).resolve())
    verify(args)

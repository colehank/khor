#!/usr/bin/env python3
"""Cancel only private request futures around a real redb commit, not the Host."""
import argparse
import http.server
import json
import os
from pathlib import Path
import socket
import subprocess
import sys
import tempfile
import threading
import time
sys.dont_write_bytecode=True
sys.excepthook=sys.__excepthook__
sys.path.insert(0,str(Path(__file__).resolve().parents[1]/'routing'))
from egress import run,serve


def verify(route,task,interposer,parent):
    root=Path(tempfile.mkdtemp(prefix='cancel-',dir=parent));os.chmod(root,0o700)
    counts=[]
    class Target(http.server.BaseHTTPRequestHandler):
        def do_GET(self):
            counts.append(self.path);self.send_response(200);self.send_header('Content-Length','2');self.end_headers();self.wfile.write(b'ok')
        def log_message(self,*_):pass
    target=http.server.ThreadingHTTPServer(('127.0.0.1',0),Target)
    threading.Thread(target=target.serve_forever,daemon=True).start()
    a,b,c=root/'a',root/'b',root/'c';aid,bid,cid=[run(route,'init',p)['id'] for p in (a,b,c)]
    run(route,'pair',a,bid);run(route,'pair',b,aid)
    run(route,'pair',b,cid);run(route,'pair',c,bid);run(task,'init',b)
    destination='127.0.0.1:'+str(target.server_port)
    exit_info=run(route,'publish-exit',c,'exit',destination)
    processes=[];serial=0;gates=[]
    def admin(action):
        nonlocal serial
        serial+=1;path=root/f'{serial}.json';path.write_text(json.dumps(action));os.chmod(path,0o600)
        result=run(task,'admin',b,path);assert result['state']=='confirmed',result
        return result['value']
    def wait(test,seconds,message):
        deadline=time.monotonic()+seconds
        while time.monotonic()<deadline:
            value=test()
            if value:return value
            time.sleep(.03)
        raise AssertionError(message)
    try:
        cp,caddr=serve(route,c,root);processes.append(cp)
        choice=run(route,'publish-route',b,'route',cid,caddr,'exit',exit_info['generation'],destination)
        for mode in ('before','after','repair'):
            logs=root/mode;logs.mkdir(mode=0o700)
            gate=root/mode;gates.append(gate)
            env=dict(os.environ,LD_PRELOAD=str(interposer),KHOR_TASK_TEST_DATABASE=str(b/'tasks'/'tasks.redb'),KHOR_TASK_TEST_GATE=str(gate),KHOR_TASK_TEST_MODE='after' if mode=='repair' else mode)
            bp,baddr=serve(task,b,logs,env=env);processes.append(bp)
            run(route,'grant-route',b,'route',bid,60000);run(route,'grant-exit',c,'exit',bid,bid,60000)
            generation=admin({'op':'info'})['identity']['generation']
            definition={'goal':'cancel boundary','criteria':['one effect'],'input':{'bytes':list(json.dumps({'route':choice,'path':'/'+mode}).encode())},'execution':{'node':bid,'capability':'http-get'}}
            selected=admin({'op':'submit','store':generation,'request':mode+'-task','definition':definition})['progress']['task']
            if mode=='repair':
                run(route,'grant-route',b,'route',aid,60000);run(route,'grant-exit',c,'exit',bid,aid,60000)
                serial+=1;action_path=root/f'{serial}.json'
                action_path.write_text(json.dumps({'op':'submit','store':generation,'request':'visitor-task','definition':definition}));os.chmod(action_path,0o600)
                accepted=run(task,'call',a,'127.0.0.1:0',bid,baddr,action_path)
                assert accepted['state']=='confirmed',accepted
                selected=accepted['value']['progress']['task']
            Path(str(gate)+'.armed').touch(mode=0o600)
            action={'op':'start','task':selected,'revision':1,'request':mode+'-run','operation':1 if mode=='before' else 2}
            if mode=='repair':
                serial+=1;action_path=root/f'{serial}.json';action_path.write_text(json.dumps(action));os.chmod(action_path,0o600)
                client=subprocess.Popen([str(task),'call',str(a),'127.0.0.1:0',bid,baddr,str(action_path)],stdout=subprocess.PIPE,stderr=subprocess.PIPE,text=True)
                try:
                    wait(lambda:Path(str(gate)+'.entered').exists(),5,'visitor commit barrier not reached')
                    run(route,'revoke',b,aid);run(route,'pair',b,aid)
                    run(route,'grant-route',b,'route',aid,60000)
                    Path(str(gate)+'.release').touch(mode=0o600)
                    stdout,stderr=client.communicate(timeout=8);assert client.returncode==0,stderr
                    assert json.loads(stdout)['state']=='denied',stdout
                    observed=admin({'op':'inspect','task':selected})
                    assert observed['latest_run']['phase']=='denied',observed
                    assert '/repair' not in counts
                finally:
                    Path(str(gate)+'.release').touch(mode=0o600)
                    if client.poll() is None:client.kill()
                    client.wait(timeout=8)
                bp.terminate();bp.wait(timeout=8)
                continue
            payload=json.dumps(action).encode()
            with socket.socket(socket.AF_UNIX,socket.SOCK_STREAM) as connection:
                connection.settimeout(8);connection.connect(str(b/'tasks'/'admin.sock'))
                connection.sendall(b'POST /tasks HTTP/1.1\r\nHost: local\r\nContent-Length: '+str(len(payload)).encode()+b'\r\n\r\n'+payload)
                wait(lambda:Path(str(gate)+'.entered').exists(),5,'commit barrier was not reached')
                # Keep the original five-second HTTP deadline. The request future has
                # definitely ended before the real filesystem call is released.
                time.sleep(5.25)
            Path(str(gate)+'.release').touch(mode=0o600)
            original=wait(lambda:admin({'op':'run_lookup','task':selected,'request':mode+'-run'}),5,'accepted Run missing')
            def completed():
                result=admin({'op':'run','task':selected,'run':original['id']})
                return result if result['phase']=='completed' else None
            wait(completed,6,'accepted Run remained pending without a worker after caller cancellation')
            assert counts.count('/'+mode)==1,counts
            bp.terminate();bp.wait(timeout=8)
        print(json.dumps({'live_host_cancellation':['before_commit','after_flush'],'business_gets':len(counts),'business_retries':0,'repaired_before_claim_executed':False}))
    finally:
        for gate in gates:Path(str(gate)+'.release').touch(mode=0o600)
        for process in processes:
            if process.poll() is None:process.terminate()
        for process in processes:process.wait(timeout=10)
        target.shutdown();target.server_close()

if __name__=='__main__':
    parser=argparse.ArgumentParser();parser.add_argument('--route',type=Path,required=True);parser.add_argument('--task',type=Path,required=True);parser.add_argument('--interposer',type=Path,required=True);parser.add_argument('--root',type=Path,required=True)
    args=parser.parse_args();verify(args.route.resolve(),args.task.resolve(),args.interposer.resolve(),args.root.resolve())

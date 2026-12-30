"""One owned Runtime Shell through the same routing provider as discovery."""
import hashlib
import json
import os
from pathlib import Path
import select
import signal
import subprocess
import sys
import threading
import time
sys.dont_write_bytecode=True
TESTS=Path(__file__).resolve().parents[1]
sys.path.insert(0,str(TESTS/'recovery'));sys.path.insert(0,str(TESTS/'runtime'))
from verify import Lab
from receipt import confirm_delivery


def overlaps(first,second):
    return max(first[0],second[0])<min(first[1],second[1])


def require_overlap(events,listings):
    for kind in ('write_ready','input','receipt','read'):
        assert any(event['kind']==kind and any(overlaps(event['interval'],listing) for listing in listings)
                   for event in events),'real PTY operation did not overlap a directory request: '+kind


class WorkspacePTY:
    def __init__(self,root,node,host):
        self.lab=Lab(root,node,host);self.client=None;self.buffer=b''
        self.events=[];self.lock=threading.Lock();self.sequence=0;self.cursor=0
        self.initial=None

    def start(self):
        self.lab.start();self.lab.ready()
        self.session=self.lab.create('workspace-pty',args=['-i'])
        self.initial=self.lab.call({'History':{'session':self.session['id']}})['session']
        assert self.initial['shell_pid']==self.session['shell_pid']

    def receive(self,deadline):
        while b'\n' not in self.buffer:
            left=deadline-time.monotonic()
            if left<=0 or not select.select([self.client.stdout],[],[],left)[0]:raise TimeoutError('terminal_reply')
            data=os.read(self.client.stdout.fileno(),262144)
            if not data:raise RuntimeError('terminal_closed')
            self.buffer+=data
            assert len(self.buffer)<=262144,'terminal_reply_budget'
        line,self.buffer=self.buffer.split(b'\n',1)
        return json.loads(line)

    def attach(self,route,peer,owner,visitor,oid,vid,address,run):
        run('grant-terminal',owner,self.lab.root,vid,self.session['id'],'write')
        with (self.lab.root/'terminal.stderr').open('wb') as log:
            self.client=subprocess.Popen([route,'terminal',str(visitor),'127.0.0.1:0',oid,address,
                self.session['id'],self.session['generation'],'workspace-view','write'],
                stdin=subprocess.PIPE,stdout=subprocess.PIPE,stderr=log)
        attached=self.receive(time.monotonic()+5)
        assert attached['ok'] and attached['value']['session']['shell_pid']==self.session['shell_pid']

    def act(self,action,deadline,phase):
        started=time.monotonic_ns()
        self.client.stdin.write((json.dumps(action)+'\n').encode());self.client.stdin.flush()
        response=self.receive(deadline)
        assert response['ok'],'terminal_action_denied'
        with self.lock:self.events.append(dict(kind=action['op'],phase=phase,interval=(started,time.monotonic_ns())))
        return response

    def turn(self,phase):
        self.sequence+=1;request=str(self.sequence)
        deadline=time.monotonic()+5
        ready=self.act(dict(op='write_ready'),deadline,phase)
        assert ready['value']['writable'] is True
        # A fixed synthetic printf via the public PTY Input API. No process
        # termination, shell control injection, user command or replay.
        marker=('WS_PTY_'+request).encode()
        command=("printf '%s%s\\n' WS_PTY_ "+request+'\n').encode()
        assert marker not in command # PTY echo cannot fake command execution.
        initial=self.act(dict(op='input',request=request,bytes=list(command)),deadline,phase)
        confirm_delivery(initial,request,self.session['generation'],hashlib.sha256(command).hexdigest(),deadline,
            lambda number,left:self.act(dict(op='receipt',request=number),time.monotonic()+left,phase))
        # Always obtain a real receipt, even if Input already returned delivered.
        receipt=self.act(dict(op='receipt',request=request),deadline,phase)
        assert receipt['value']['state']=='delivered'
        assert receipt['value']['generation']==self.session['generation']
        assert receipt['value']['digest']==hashlib.sha256(command).hexdigest()
        data=b''
        while marker not in data:
            value=self.act(dict(op='read',cursor=self.cursor),deadline,phase)['value']
            self.cursor=value['next'];data+=bytes(value['bytes'])
            assert len(data)<=131072
            if marker not in data:
                remaining=deadline-time.monotonic()
                if remaining<=0:raise TimeoutError('terminal_output')
                time.sleep(min(.02,remaining))
        assert time.monotonic()<deadline

    def concurrent(self):
        for _ in range(3):self.turn('overlap')

    def verify_original(self):
        current=self.lab.call({'History':{'session':self.session['id']}})['session']
        assert current['id']==self.initial['id'] and current['generation']==self.initial['generation']
        assert current['shell_pid']==self.initial['shell_pid']
        self.lab.read(self.session,self.cursor)

    def evidence(self,listings):
        with self.lock:events=list(self.events)
        require_overlap([event for event in events if event['phase']=='overlap'],listings)
        return dict(real_pty=True,same_provider_identity=True,same_provider_process=True,
                    original_shell=True,input_submissions=self.sequence,
                    operations=events,directory_intervals=listings,all_operation_kinds_overlap=True)

    def cleanup(self):
        try:
            if self.client is not None:
                failure=None
                try:
                    if self.client.poll() is None:
                        try:self.client.send_signal(signal.SIGINT)
                        except OSError as error:failure=error
                        try:self.client.wait(timeout=5)
                        except subprocess.TimeoutExpired:
                            self.client.kill();self.client.wait(timeout=2)
                            failure=RuntimeError('owned_terminal_forced_stop')
                    if failure is not None:raise failure
                finally:
                    for pipe in (self.client.stdin,self.client.stdout):
                        if pipe is not None:pipe.close()
        finally:
            try:self.lab.cleanup()
            finally:
                with self.lock:events=list(self.events)
                (self.lab.root/'pty-observations.json').write_text(json.dumps(dict(
                    operations=events,input_submissions=self.sequence),indent=2)+'\n')

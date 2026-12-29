"""Owned, bounded QA orchestration; no product protocol replacements."""
import fcntl
import json
import os
from pathlib import Path
import select
import signal
import subprocess
import threading
import time
from local_trace import LocalTrace


class LegEvidence:
    """Relay V3 packet header evidence, never payload/address/identity output."""
    def __init__(self):
        self.peers=None;self.counts=[0,0,0,0];self.foreign=0;self.lock=threading.Lock()
    def bind(self,middle,target):
        self.peers=(bytes.fromhex(middle),bytes.fromhex(target))
        assert all(len(v)==32 for v in self.peers)
    def observe(self,from_server,payload):
        if not self.peers or not payload:return
        # iroh-relay 1.7.0 V3 FrameType: client single/batch 4/5,
        # server single/batch 6/7. Key starts at byte one in all four.
        allowed=(6,7) if from_server else (4,5)
        if payload[0] not in allowed:return
        header=36 if payload[0] in (5,7) else 34
        if len(payload)<=header:return  # require actual nonempty datagram bytes
        peer=payload[1:33]
        with self.lock:
            if peer not in self.peers:self.foreign+=1;return
            # out-to-middle / out-to-target / in-from-middle / in-from-target
            self.counts[(2 if from_server else 0)+self.peers.index(peer)]+=1
    def snapshot(self):
        with self.lock:
            return dict(zip(('out_to_middle','out_to_target','in_from_middle','in_from_target'),self.counts),foreign=self.foreign)
    def confirmed(self):
        value=self.snapshot()
        return value['foreign']==0 and all(value[k]>0 for k in ('out_to_middle','out_to_target','in_from_middle','in_from_target'))


def wait(check,within=8):
    until=time.monotonic()+within
    while time.monotonic()<until:
        if check():return
        time.sleep(.01)
    raise TimeoutError('condition')


def slots(data):
    value=0
    for i in range(8):
        path=data/('peer-relay-slot-%d.lock'%i)
        if not path.exists():continue
        with path.open('r+b') as file:
            try:fcntl.flock(file,fcntl.LOCK_EX|fcntl.LOCK_NB)
            except BlockingIOError:value+=1
    return value


class Owned:
    def __init__(self,root):self.root=root;self.children=[];self.buffers={};self.traces={};self.stopped=[];self.observers=[]
    def launch(self,*argv):
        child=subprocess.Popen(list(map(str,argv)),stdin=subprocess.PIPE,stdout=subprocess.PIPE,stderr=subprocess.PIPE,
            env=dict(os.environ,KHOR_DIAG_TRACE='1'))
        self.children.append(child);self.buffers[child.pid]=b'';self.traces[child.pid]=LocalTrace(child.stderr)
        return child
    def receive(self,child,within=8):
        until=time.monotonic()+within
        while b'\n' not in self.buffers[child.pid]:
            left=until-time.monotonic()
            if left<=0 or not select.select([child.stdout],[],[],left)[0]:raise TimeoutError('reply')
            block=os.read(child.stdout.fileno(),262144)
            if not block:raise EOFError('child_exit')
            self.buffers[child.pid]+=block
            if len(self.buffers[child.pid])>262144:raise RuntimeError('reply_bound')
        line,self.buffers[child.pid]=self.buffers[child.pid].split(b'\n',1);return json.loads(line)
    def send(self,child,value):
        child.stdin.write((json.dumps(value)+'\n').encode());child.stdin.flush()
    def act(self,child,value,within=5):
        self.send(child,value);return self.receive(child,within)
    @staticmethod
    def run(*argv,within=15):
        value=subprocess.run(list(map(str,argv)),capture_output=True,timeout=within)
        if value.returncode:raise RuntimeError('admin_refused')
        if len(value.stdout)>262144:raise RuntimeError('admin_bound')
        return json.loads(value.stdout)
    def observe(self,child,started,within=8):
        pending=PendingReply(lambda left:self.receive(child,left),started,within=within)
        pending.child=child
        self.observers.append(pending);return pending
    def freeze(self,child):
        child.send_signal(signal.SIGSTOP);self.stopped.append(child)
        def confirmed():
            pid,status=os.waitpid(child.pid,os.WNOHANG|os.WUNTRACED)
            if not pid:return False
            if os.WIFSTOPPED(status):return True
            if os.WIFEXITED(status) or os.WIFSIGNALED(status):
                child.returncode=os.waitstatus_to_exitcode(status)
                raise RuntimeError('owned_middle_exited_before_stop')
            return False
        wait(confirmed,within=.5)
    def cleanup(self):
        errors=[]
        for child in self.stopped:
            if child.poll() is None:child.send_signal(signal.SIGCONT)
        for child in reversed(self.children):
            try:
                if child.stdin and not child.stdin.closed:child.stdin.close()
                if child.poll() is None:
                    child.send_signal(signal.SIGINT);child.wait(timeout=5)
            except Exception:
                errors.append('owned_stop_failed')
                try:
                    if child.poll() is None:child.kill();child.wait(timeout=3)
                except Exception:errors.append("owned_kill_failed")
            try:
                data=self.traces[child.pid].finish()
                (self.root/('child-%d.stderr'%self.children.index(child))).write_bytes(data)
            except Exception:errors.append('trace_incomplete')
            try:
                if child.stdout:child.stdout.close()
                if child.stderr:child.stderr.close()
            except OSError:errors.append("owned_pipe_close_failed")
        return errors


class PendingReply:
    """Listen before send; observation duration never changes the five-second verdict."""
    def __init__(self,receive,started,within=8):
        self.until=started+within
        self.started=started;self.done=threading.Event();self.value=None;self.error=None;self.completed=None
        def collect():
            try:self.value=receive(max(.001,self.until-time.monotonic()))
            except Exception as error:self.error=error
            finally:self.completed=time.monotonic();self.done.set()
        self.thread=threading.Thread(target=collect,daemon=True);self.thread.start()
    def before(self,deadline):
        if not self.done.wait(max(0,deadline-time.monotonic())):raise TimeoutError('reply_deadline')
        if self.completed>=deadline:raise TimeoutError('late_reply')
        if self.error:raise self.error
        return self.value
    def finish(self):
        self.done.wait(max(0,self.until-time.monotonic()));self.thread.join(timeout=.1)
        if self.thread.is_alive():return dict(kind='incomplete',elapsed_ms=None)
        kind='reply' if self.error is None else 'eof' if isinstance(self.error,EOFError) else 'observer_timeout' if isinstance(self.error,TimeoutError) else 'observer_error'
        return dict(kind=kind,elapsed_ms=(self.completed-self.started)*1000,ok=self.value.get('ok') if isinstance(self.value,dict) else None)


def lifecycle_rows(data):
    stages={'action_started','action_reply','action_failed','response_published','carrier_close_started','carrier_close_finished','endpoint_close_started','endpoint_close_finished'}
    operations={'none','attach','read','input','receipt','detach','write_ready','keep_alive'}
    rows=[];incomplete=False
    for line in data.splitlines():
        try:value=json.loads(line)
        except (ValueError,UnicodeDecodeError):
            if b'terminal_via_lifecycle' in line:incomplete=True
            continue
        if not isinstance(value,dict) or 'terminal_via_lifecycle' not in value:continue
        row=value['terminal_via_lifecycle']
        if row==dict(incomplete=True):incomplete=True;continue
        if (not isinstance(row,dict) or set(row)!={'stage','operation','error_class','elapsed_us'}
            or row['stage'] not in stages or row['operation'] not in operations
            or row['error_class'] not in (None,'deadline','operation_failed')
            or type(row['elapsed_us']) is not int or not 0<=row['elapsed_us']<2**64
            or len(rows)>=64 or (rows and row['elapsed_us']<rows[-1]['elapsed_us'])):
            incomplete=True;continue
        rows.append(row)
    return dict(events=rows if rows else None,incomplete=incomplete or not rows)


def local_read_outcome(value):
    """Strict local-v1 classification, never a remote Reply or confirmation."""
    if not isinstance(value,dict) or set(value)!={'local_read_outcome'}:return None
    row=value['local_read_outcome']
    if (not isinstance(row,dict) or set(row)!={'version','status','cause','remote_result','cleanup'}
        or type(row['version']) is not int or row['version']!=1 or row['status']!='unconfirmed'
        or row['cause'] not in ('deadline','carrier_or_local_failure')
        or row['remote_result']!='unknown' or row['cleanup']!='pending'):return None
    return dict(row)

#!/usr/bin/env python3
"""Three authenticated Host processes and actual isolated HTTP publishing effects."""
import argparse
import concurrent.futures
import hashlib
import http.server
import json
import os
from pathlib import Path
import selectors
import socket
import subprocess
import sys
import tempfile
import threading
import time
sys.dont_write_bytecode = True
sys.path.insert(0,str(Path(__file__).resolve().parents[1]/'routing'))
from egress import run
from publisher import Publisher

BODY = b'\xff'*32768


def wait(check, label, seconds=15):
    deadline=time.monotonic()+seconds
    while time.monotonic()<deadline:
        value=check()
        if value: return value
        time.sleep(.04)
    raise AssertionError(label)


class Lab:
    def __init__(self,route,task,parent,gate=None,network=None,executor_task=None):
        self.route,self.task,self.gate,self.network=route,task,gate,network
        self.executor_task=executor_task or task
        self.root=Path(tempfile.mkdtemp(prefix='d-',dir=parent));os.chmod(self.root,0o700)
        self.serial=0; self.processes=[]; self.gets=[]
        self.publisher=Publisher(self.root/'publisher').start()
        lab=self
        class Input(http.server.BaseHTTPRequestHandler):
            def do_GET(self):
                lab.gets.append(self.path)
                self.send_response(200);self.send_header('Content-Length',str(len(BODY)));self.end_headers();self.wfile.write(BODY)
            def log_message(self,*_): pass
        self.input=http.server.ThreadingHTTPServer(('127.0.0.1',0),Input)
        threading.Thread(target=self.input.serve_forever,daemon=True).start()
        self.homes={name:self.root/name for name in 'abc'}
        self.ids={name:self.command(route,'init',home)['id'] for name,home in self.homes.items()}
        for name,other in [('a','b'),('b','a'),('b','c'),('c','b')]:self.command(route,'pair',self.homes[name],self.ids[other])
        for name in 'bc':self.command(self.executor_task if name=='c' else task,'init',self.homes[name])
        self.destination='127.0.0.1:'+str(self.input.server_port)
        exit_info=self.command(route,'publish-exit',self.homes['c'],'exit',self.destination)
        self.cp,self.caddr=self.serve('c')
        self.choice=self.command(route,'publish-route',self.homes['b'],'route',self.ids['c'],self.caddr,'exit',exit_info['generation'],self.destination)
        self.bp,self.baddr=self.serve('b')
        self.grant_input()
        self.generation=self.ok({'op':'info'})['identity']['generation']
        for name in 'bc':self.coord({'op':'initialize'},name)
        self.target=self.delegate({'op':'configure','resource':'publisher','address':self.publisher.address,'publisher':self.publisher.publisher},'c')
    def command(self,binary,*args):
        prefix=['--network',self.network] if self.network else []
        return run(binary,*prefix,*args)
    def grant_input(self):
        self.command(self.route,'grant-route',self.homes['b'],'route',self.ids['a'],600000)
        self.command(self.route,'grant-exit',self.homes['c'],'exit',self.ids['b'],self.ids['a'],600000)
    def serve(self,name,bind='127.0.0.1:0',injected=False):
        self.serial+=1;env=None
        if injected:
            assert self.gate
            env=os.environ.copy();env.update(LD_PRELOAD=str(self.gate),KHOR_TASK_TEST_DATABASE=str(self.homes[name]/'tasks'/'tasks.redb'),KHOR_TASK_TEST_GATE=str(self.root/'commit'),KHOR_TASK_TEST_MODE=(injected if isinstance(injected,str) else 'before'))
        if self.network and bind=='127.0.0.1:0':bind='relay'
        prefix=['--network',str(self.network)] if self.network else []
        process=subprocess.Popen([str(self.executor_task if name=='c' else self.task),*prefix,'serve',str(self.homes[name]),bind],stdout=subprocess.PIPE,stderr=(self.root/f'{name}-{self.serial}.log').open('w'),text=True,env=env)
        self.processes.append(process)
        ready=selectors.DefaultSelector();ready.register(process.stdout,selectors.EVENT_READ)
        assert ready.select(15),'Host not ready'
        line=process.stdout.readline();ready.close();assert line,'Host exited before ready'
        addresses=json.loads(line)['addresses']
        if self.network:assert addresses==[];return process,'relay'
        return process,addresses[0]
    def rpc(self,action,admin=None):
        self.serial+=1;path=self.root/f'action-{self.serial}.json';path.write_text(json.dumps(action));os.chmod(path,0o600)
        if admin:return self.command(self.executor_task if admin=='c' else self.task,'admin',self.homes[admin],path)
        return self.command(self.task,'call',self.homes['a'],'relay' if self.network else '127.0.0.1:0',self.ids['b'],self.baddr,path)
    def ok(self,action,admin=None):
        reply=self.rpc(action,admin);assert reply['state']=='confirmed',reply;return reply['value']
    def coord(self,action,admin=None):return self.ok({'op':'coordination','action':action},admin)
    def delegate(self,action,admin=None):return self.ok({'op':'delegation','action':action},admin)
    def new(self,name,grant=True,actor=None):
        payload=json.dumps({'route':self.choice,'path':'/artifact'}).encode()
        definition={'goal':'isolated delegation fixture','criteria':['exact artifact'],'input':{'bytes':list(payload),'source':None},'execution':{'node':self.ids['b'],'capability':'http-get'}}
        task=self.ok({'op':'submit','store':self.generation,'request':name,'definition':definition},actor)['progress']['task']
        accepted=self.ok({'op':'start','task':task,'revision':1,'request':name+'-run','operation':len(self.gets)+1},actor)
        def artifact():
            result=self.ok({'op':'run','task':task,'run':accepted['run']['id']},actor)
            assert result['phase'] in ('pending','working','completed'),result
            return result['artifacts'][0]['reference'] if result['phase']=='completed' else None
        reference=wait(artifact,'input GET did not complete')
        manifest=self.coord({'op':'prepare','request':{'task':task,'revision':1,'artifact':reference,'request':name+'-manifest','target':self.target}},actor)['manifest']
        self.delegate({'op':'grant_dispatch','manifest':manifest['id'],'ttl_seconds':300},'b')
        self.coord({'op':'grant_approver','manifest':manifest['id'],'device':self.ids[actor or 'a'],'ttl_seconds':300},'b')
        decision=self.coord({'op':'approve','request':{'manifest':manifest['id'],'request':name+'-decision','until':int(time.time())+250}},actor)['decision']['id']
        if grant:self.executor(manifest)
        return manifest,decision
    def executor(self,manifest,receipt=False):
        return self.delegate({'op':'grant_receipt' if receipt else 'grant_executor','manifest':manifest,'authority_device':self.ids['b'],'ttl_seconds':300},'c')
    def dispatch(self,manifest,decision,admin=None):
        return self.delegate({'op':'dispatch','manifest':manifest['id'],'decision':decision,'target_hint':self.caddr},admin)
    def status(self,manifest,admin=None):return self.delegate({'op':'status','manifest':manifest['id']},admin)
    def finish(self,manifest,phase='complete',admin=None):
        def done():
            value=self.status(manifest,admin)
            assert value['phase'] in ('pending','working','needs_reconciliation',phase),value
            return value if value['phase']==phase else None
        return wait(done,'dispatch did not reach '+phase,35)
    def local(self,manifest,missing=False):
        reply=self.rpc({'op':'delegation','action':{'op':'local_status','manifest':manifest}},'c')
        if missing and reply['state']=='rejected' and reply['error']=='not_ready':return None
        assert reply['state']=='confirmed',reply
        return reply['value']
    def reconcile(self,manifest,admin=None):return self.delegate({'op':'reconcile','manifest':manifest['id'],'target_hint':self.caddr},admin)
    def restart(self,name,injected=False):
        process,address=(self.bp,self.baddr) if name=='b' else (self.cp,self.caddr)
        process.kill();process.wait(timeout=8)
        process,again=self.serve(name,address,injected);assert again==address
        if name=='b':self.bp=process
        else:self.cp=process
    def close(self):
        for rule in self.publisher.rules.values():
            for key in ('release','after','receipt_release'):
                if key in rule:rule[key].set()
        (self.root/'commit.release').touch(mode=0o600)
        for process in self.processes:
            if process.poll() is None:
                process.terminate()
                try:process.wait(timeout=8)
                except subprocess.TimeoutExpired:process.kill();process.wait(timeout=8)
        self.publisher.close();self.input.shutdown();self.input.server_close()


def verify(route,task,parent,gate=None,network=None):
    lab=Lab(route,task,parent,gate,network)
    try:
        # C has paired B, but that alone grants neither delegation nor publishing.
        missing,decision=lab.new('no-executor-grant',False)
        assert lab.dispatch(missing,decision)['applied']
        assert lab.finish(missing,'denied')['receipt'] is None
        assert lab.publisher.posts()==0
        # A leaves after acceptance. Exactly one business POST reaches the fixture.
        manifest,decision=lab.new('actual-max-body')
        assert lab.dispatch(manifest,decision)['applied']
        result=lab.finish(manifest);operation=manifest['binding']['operation']
        assert result['receipt']['content_digest']==hashlib.sha256(BODY).hexdigest()
        task_ref = manifest['binding']['task']
        row = lab.ok({'op':'inspect','task':task_ref})
        ctx = lab.ok({'op':'activity','task':task_ref,'run':row['latest_run']['id']})
        assert len(ctx['handoffs'])==1
        handoff = ctx['handoffs'][0]
        assert handoff['operation']==operation and handoff['target']==manifest['binding']['target']
        assert handoff['phase']=='complete' and handoff['publication']==result['receipt']['publication']
        assert 'admission' not in json.dumps(ctx) and 'bytes_base64' not in json.dumps(ctx)
        assert lab.publisher.posts(operation)==1 and lab.publisher.body(operation)==BODY
        assert not lab.dispatch(manifest,decision)['applied']
        assert lab.publisher.posts(operation)==1
        assert lab.rpc({'op':'delegation','action':{'op':'local_status','manifest':manifest}})['state']=='denied'
        # First publisher answer disappears after its durable effect. Recovery is GET only.
        lost,decision=lab.new('lost-publisher-answer');operation=lost['binding']['operation']
        lab.publisher.rules[operation]={'drop_reply':True}
        lab.dispatch(lost,decision);lab.finish(lost)
        assert lab.publisher.posts(operation)==1 and lab.publisher.body(operation)==BODY
        # The C owner has not authorized access to any task body (C is a different store).
        assert lab.rpc({'op':'body','reference':lost['binding']['artifact']},'c')['state']!='confirmed'
        # A paused upstream may still complete after revocation. Unknown is never replayed.
        revoked,decision=lab.new('inflight-executor-withdraw');operation=revoked['binding']['operation']
        entered,release,committed=threading.Event(),threading.Event(),threading.Event()
        lab.publisher.rules[operation]={'entered':entered,'release':release,'committed':committed}
        lab.dispatch(revoked,decision);assert entered.wait(12),'publisher never received original POST'
        lab.delegate({'op':'revoke_executor','manifest':revoked['id']},'c')
        wait(lambda:lab.local(revoked)['phase']=='needs_reconciliation','withdraw did not settle C')
        release.set();assert committed.wait(5)
        assert lab.publisher.posts(operation)==1
        # Regranting publish is forbidden; explicit original-operation observation is separate.
        assert lab.rpc({'op':'delegation','action':{'op':'grant_executor','manifest':revoked,'authority_device':lab.ids['b'],'ttl_seconds':300}},'c')['state']!='confirmed'
        lab.executor(revoked,True)
        assert lab.reconcile(revoked)['phase']=='complete'
        assert lab.publisher.posts(operation)==1
        # A real short C execution grant expires while its accepted POST is gated.
        expired,decision=lab.new('executor-real-expiry',False);operation=expired['binding']['operation']
        lab.delegate({'op':'grant_executor','manifest':expired,'authority_device':lab.ids['b'],'ttl_seconds':6},'c')
        entered,release,committed=threading.Event(),threading.Event(),threading.Event()
        lab.publisher.rules[operation]={'entered':entered,'release':release,'committed':committed}
        lab.dispatch(expired,decision);assert entered.wait(10)
        wait(lambda:lab.local(expired)['phase']=='needs_reconciliation','real executor grant did not expire',12)
        release.set();assert committed.wait(5)
        lab.executor(expired,True)
        assert lab.reconcile(expired)['phase']=='complete'
        assert lab.publisher.posts(operation)==1
        # A native management client deliberately drops its first acceptance reply.
        # Only the original immutable operation is observed afterwards.
        lab.command(route,'grant-route',lab.homes['b'],'route',lab.ids['b'],600000)
        lab.command(route,'grant-exit',lab.homes['c'],'exit',lab.ids['b'],lab.ids['b'],600000)
        native,decision=lab.new('native-answer-lost',actor='b');operation=native['binding']['operation']
        payload=json.dumps({'op':'delegation','action':{'op':'dispatch','manifest':native['id'],'decision':decision,'target_hint':lab.caddr}}).encode()
        with socket.socket(socket.AF_UNIX,socket.SOCK_STREAM) as connection:
            connection.settimeout(5);connection.connect(str(lab.homes['b']/'tasks'/'admin.sock'))
            connection.sendall(b'POST /tasks HTTP/1.1\r\nHost: local\r\nConnection: close\r\nContent-Length: '+str(len(payload)).encode()+b'\r\n\r\n'+payload)
            assert connection.recv(1)==b'H'
        lab.finish(native,admin='b')
        assert lab.publisher.posts(operation)==1 and lab.publisher.body(operation)==BODY
        # Both Hosts die after the actual effect but before a response can reach C/B.
        crashed,decision=lab.new('both-hosts-crash');operation=crashed['binding']['operation']
        committed,after=threading.Event(),threading.Event()
        lab.publisher.rules[operation]={'committed':committed,'after':after}
        lab.dispatch(crashed,decision);assert committed.wait(12)
        lab.restart('b');lab.restart('c');after.set()
        assert lab.status(crashed)['phase']=='needs_reconciliation'
        # No inherited execution permission after restart. Native C grants metadata only.
        lab.reconcile(crashed)
        assert lab.status(crashed)['phase']=='needs_reconciliation'
        lab.executor(crashed,True)
        # An in-flight read cannot borrow a replacement read grant. C may privately
        # save the true receipt, while the request under the old grant remains denied.
        reading,answer=threading.Event(),threading.Event()
        lab.publisher.rules[operation].update(receipt_entered=reading,receipt_release=answer)
        with concurrent.futures.ThreadPoolExecutor(max_workers=1) as reader:
            pending=reader.submit(lab.reconcile,crashed,'b')
            try:
                assert reading.wait(10),'original receipt query not reached'
                lab.delegate({'op':'revoke_executor','manifest':crashed['id']},'c')
                lab.executor(crashed,True)
            finally: answer.set()
            assert pending.result(timeout=12)['phase']=='needs_reconciliation'
        recovered=lab.reconcile(crashed);assert recovered['phase']=='complete',recovered
        assert lab.publisher.posts(operation)==1 and lab.publisher.body(operation)==BODY
        assert not lab.dispatch(crashed,decision)['applied']
        assert lab.publisher.posts(operation)==1
        # C withdraw/re-pair of B cannot let a new admission read the old result.
        lab.command(route,'revoke',lab.homes['c'],lab.ids['b']);lab.command(route,'pair',lab.homes['c'],lab.ids['b'])
        assert lab.rpc({'op':'delegation','action':{'op':'grant_receipt','manifest':crashed,'authority_device':lab.ids['b'],'ttl_seconds':300}},'c')['state']!='confirmed'
        print(json.dumps({'authenticated_hosts':3,'artifact_bytes':len(BODY),'business_gets':len(lab.gets),'publisher_posts':lab.publisher.posts(),'publisher_effects':lab.publisher.count(),
            'no_executor_grant_denied':True,'first_native_reply_lost_original_status':True,'first_publisher_reply_lost_read_only_recovery':True,'real_expired_execution_scope_did_not_republish':True,'revoked_inflight_read_only_recovery':True,'inflight_old_read_grant_cannot_borrow_regrant':True,'both_hosts_restart_read_only_recovery':True,'repaired_executor_admission_denied':True,'transport':'relay_only' if network else 'direct_private','fixture_only':True}))
    finally:lab.close()


if __name__=='__main__':
    parser=argparse.ArgumentParser();parser.add_argument('--route',type=Path,required=True);parser.add_argument('--task',type=Path,required=True);parser.add_argument('--root',type=Path,required=True);parser.add_argument('--gate',type=Path);parser.add_argument('--network',type=Path)
    args=parser.parse_args();args.root.mkdir(mode=0o700,parents=True,exist_ok=True)
    verify(args.route.resolve(),args.task.resolve(),args.root.resolve(),args.gate.resolve() if args.gate else None,args.network.resolve() if args.network else None)

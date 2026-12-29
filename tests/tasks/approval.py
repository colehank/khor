#!/usr/bin/env python3
"""Real authenticated approval RPCs. No publish adapter or external effect is enabled."""
import argparse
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
sys.path.insert(0, str(Path(__file__).resolve().parents[1] / 'routing'))
from egress import run


def verify(route_bin, task_bin, parent, client_bin=None, inspect_inbox=None, alternate_task=None, rollback_phase=None):
    client_bin = client_bin or task_bin
    ttl = 600 if alternate_task else 30
    root = Path(tempfile.mkdtemp(prefix='approvals-', dir=parent))
    os.chmod(root, 0o700)
    counts = []
    class Target(http.server.BaseHTTPRequestHandler):
        def do_GET(self):
            counts.append(self.path)
            data = b'private approved artifact'
            self.send_response(200)
            self.send_header('Content-Length', str(len(data)))
            self.end_headers()
            self.wfile.write(data)
        def log_message(self, *_):
            pass
    target = http.server.ThreadingHTTPServer(('127.0.0.1', 0), Target)
    threading.Thread(target=target.serve_forever, daemon=True).start()
    processes, serial = [], 0
    a,b,c = [root/name for name in ('a','b','c')]
    aid,bid,cid = [run(route_bin,'init',home)['id'] for home in (a,b,c)]
    for home,other in ((a,bid),(b,aid),(b,cid),(c,bid)):
        run(route_bin,'pair',home,other)
    run(task_bin,'init',b)
    destination = f'127.0.0.1:{target.server_port}'
    exit_info = run(route_bin,'publish-exit',c,'exit',destination)
    def serve(binary,home,bind='127.0.0.1:0'):
        nonlocal serial
        serial += 1
        process = subprocess.Popen([str(binary),'serve',str(home),bind],stdout=subprocess.PIPE,
                                   stderr=(root/f'service-{serial}.log').open('w'),text=True)
        processes.append(process)
        ready = selectors.DefaultSelector()
        ready.register(process.stdout,selectors.EVENT_READ)
        assert ready.select(12), 'Host not ready'
        line = process.stdout.readline()
        ready.close()
        assert line, 'Host exited before ready'
        return process,json.loads(line)['addresses'][0]
    def cross_version(phase, check):
        nonlocal bp, baddr
        if alternate_task is None or rollback_phase not in (None, phase):
            return
        failures, observations = [], []
        for binary in (alternate_task, task_bin):
            bp.terminate(); bp.wait(timeout=8)
            bp, rebound = serve(binary, b, baddr)
            assert rebound == baddr
            try:
                check()
                observations.append({'binary':str(binary),'passed':True})
            except Exception as error:
                failures.append(error)
                observations.append({'binary':str(binary),'passed':False,'error':type(error).__name__})
            (root / ('rollback-' + phase + '.json')).write_text(json.dumps(observations)+'\n')
        if failures:
            raise failures[0]
    def pending_check(manifest, original):
        assert ok({'op':'manifest_lookup','request':'original-manifest'})['manifest']==manifest
        assert not ok({'op':'manifest_lookup','request':'original-manifest'})['applicable']
        assert coord(original)['state']=='denied'
        assert coord({'op':'approve','request':{'manifest':manifest['id'],
            'request':'rollback-ungranted','until':int(time.time())+ttl-10}})['state']=='denied'
    def rollback_recovery(phase, old_manifest, old_decision=None):
        # Service startup removes non-workspace publication grants. Reauthorization
        # is explicit and changes the body-authority fingerprint; old intent stays stale.
        if phase == 'revoked':
            run(route_bin,'pair',b,cid)
        run(route_bin,'grant-route',b,'route',aid,ttl*1000)
        assert not ok({'op':'manifest','manifest':old_manifest['id']},True)['applicable']
        if old_decision:
            old = ok({'op':'approval_lookup','request':'original-decision'})
            assert old['id']==old_decision and not old['applicable']
        assert coord(prepare(task1,artifact,'rollback-stale-artifact-'+phase))['state']=='denied'
        assert counts==['/artifact'], 'old task must not be automatically replayed'
        recovery_task,recovery_artifact=task('rollback-new-task-'+phase)
        assert recovery_task!=task1 and recovery_artifact!=artifact
        fresh=ok(prepare(recovery_task,recovery_artifact,'rollback-fresh-'+phase))['manifest']
        assert fresh['id'] != old_manifest['id']
        ok({'op':'grant_approver','manifest':fresh['id'],'device':aid,'ttl_seconds':ttl},True)
        accepted=ok({'op':'approve','request':{'manifest':fresh['id'],
            'request':'rollback-fresh-decision-'+phase,'until':int(time.time())+ttl-5}})
        assert accepted['applied'] and accepted['decision']['applicable']
        assert counts==['/artifact','/artifact'], 'only one explicit new synthetic GET is allowed'
        report={'passed':True,'phase':phase,'original_records_readable':True,
            'old_authority_stale':True,'fresh_artifact_intent_and_explicit_approval':True,'original_task_replayed':False,'http_gets':2}
        (root/'result.json').write_text(json.dumps(report)+'\n')
        print(json.dumps(report))
    def rpc(action,admin=False):
        nonlocal serial
        serial += 1
        path = root/f'action-{serial}.json'
        path.write_text(json.dumps(action)); os.chmod(path,0o600)
        return run(client_bin,'admin',b,path) if admin else run(client_bin,'call',a,'127.0.0.1:0',bid,baddr,path)
    def confirmed(action,admin=False):
        reply = rpc(action,admin)
        assert reply['state']=='confirmed',reply
        return reply['value']
    def coord(action,admin=False):
        return rpc({'op':'coordination','action':action},admin)
    def ok(action,admin=False):
        reply = coord(action,admin)
        assert reply['state']=='confirmed',reply
        return reply['value']
    def task(request):
        payload = json.dumps({'route':choice,'path':'/artifact'}).encode()
        definition = {'goal':'approval fixture','criteria':['exact artifact'],
                      'input':{'bytes':list(payload),'source':None},
                      'execution':{'node':bid,'capability':'http-get'}}
        task = confirmed({'op':'submit','store':generation,'request':request,'definition':definition})['progress']['task']
        accepted = confirmed({'op':'start','task':task,'revision':1,'request':request+'-run','operation':len(counts)+1})
        deadline = time.monotonic()+12
        while time.monotonic()<deadline:
            result = confirmed({'op':'run','task':task,'run':accepted['run']['id']})
            if result['phase']=='completed':
                return task,result['artifacts'][0]['reference']
            assert result['phase'] in ('pending','working'),result
            time.sleep(.03)
        raise AssertionError('real GET did not complete')
    def prepare(task,artifact,request):
        return {'op':'prepare','request':{'task':task,'revision':1,'artifact':artifact,'request':request,
                'target':{'node':cid,'resource':'publisher','generation':'fixture-generation','capability':'fixture_publish'}}}
    try:
        _,caddr = serve(route_bin,c)
        choice = run(route_bin,'publish-route',b,'route',cid,caddr,'exit',exit_info['generation'],destination)
        bp,baddr = serve(task_bin,b)
        run(route_bin,'grant-route',b,'route',aid,max(60,ttl)*1000)
        run(route_bin,'grant-exit',c,'exit',bid,aid,max(60,ttl)*1000)
        generation = confirmed({'op':'info'})['identity']['generation']
        assert coord({'op':'initialize'})['state']=='denied'
        assert ok({'op':'initialize'},True)['initialized']
        task1,artifact = task('task-one')
        original = prepare(task1,artifact,'original-manifest')
        submitted = ok(original)
        manifest = submitted['manifest']
        assert submitted['applied']
        cross_version('pending', lambda: pending_check(manifest, original))
        if alternate_task and rollback_phase=='pending':
            rollback_recovery('pending',manifest);return
        assert not ok(original)['applied']
        assert ok({'op':'manifest_lookup','request':'original-manifest'})['manifest']==manifest
        if client_bin == task_bin:
            assert confirmed({'op':'info'})['approval_inbox']==1
            run_id = confirmed({'op':'inspect','task':task1})['latest_run']['id']
            def related(mid):
                ctx = confirmed({'op':'activity','task':task1,'run':run_id})
                assert 0 < ctx['display_ms'] <= 5000
                assert all(k not in json.dumps(ctx) for k in ('admission','authority','bytes_base64','/artifact'))
                return next(h for h in ctx['handoffs'] if h['operation']==mid)
            inbox = {'op':'approval_inbox'}
            assert ok(inbox)=={'entry':None}
            for review_choice in (False, True):
                review = ok(prepare(task1, artifact, 'review-' + str(review_choice)))['manifest']
                mid = review['id']
                issue = {'op':'request_approval','device':aid,'manifest':mid}
                assert coord(issue)['state']=='denied'
                assert coord(issue,True)['state']=='denied'
                grant = {'op':'grant_approver','manifest':mid,'device':aid,'ttl_seconds':ttl}
                ok(grant,True)
                assert ok(inbox)=={'entry':None}
                rid = ok(issue,True)['request']
                entry = ok(inbox)['entry']
                assert entry['manifest']==mid and entry['request']==rid
                assert entry['artifact']==artifact and entry['target']['node']==cid
                assert 'admission' not in json.dumps(entry) and entry['applicable']
                assert entry['outcome']=={'state':'pending'}
                op = review['binding']['operation']
                assert related(op)['review']=='pending'
                assert ok({'op':'approval_inbox','after':mid})=={'entry':None}
                answer = {'op':'resolve_review','manifest':mid,'request':rid,'approve':review_choice}
                assert coord(answer,True)['state']=='denied'
                # Deliberately discard the first application reply. Only query its original request.
                coord(answer)
                status = {'op':'review_status','manifest':mid,'request':rid}
                saved = ok(status)
                assert saved['outcome']['state']==('approved' if review_choice else 'declined')
                assert saved['applicable']==review_choice
                assert related(op)['review']==('approved' if review_choice else 'declined')
                assert ok(dict(status, device=aid),True)['outcome']==saved['outcome']
                assert coord(dict(status, device=aid))['state']=='denied'
                assert coord(answer)['state']=='rejected'
                assert coord(dict(answer, approve=not review_choice))['state']=='rejected'
                assert coord({'op':'approve','request':{'request':'bypass','manifest':mid,'until':entry['until']}})['state']=='rejected'
                if review_choice:
                    assert ok({'op':'approval','decision':saved['outcome']['decision']})['applicable']
                ok(dict(grant,ttl_seconds=0),True)
                assert ok(inbox)=={'entry':None} and coord(status)['state']=='denied'
                assert related(op)['review'] is None
                ok(grant,True)
                assert ok(issue,True)['request']!=rid
                assert coord(answer)['state']=='rejected'
                ok(dict(grant,ttl_seconds=0),True)
            if inspect_inbox:
                inspect_inbox(b, bid, baddr, ok, lambda name: ok(prepare(task1, artifact, name))['manifest'])
                assert counts==['/artifact']
                return
        approve = {'op':'approve','request':{'manifest':manifest['id'],'request':'original-decision','until':int(time.time())+ttl-5}}
        assert coord(approve)['state']=='denied'
        ok({'op':'grant_approver','manifest':manifest['id'],'device':aid,'ttl_seconds':ttl},True)
        accepted = ok(approve)
        assert accepted['applied'] and accepted['decision']['applicable']
        assert not ok(approve)['applied']
        decision = accepted['decision']['id']
        assert ok({'op':'approval_lookup','request':'original-decision'})['id']==decision
        changed = json.loads(json.dumps(approve)); changed['request']['until']-=1
        assert coord(changed)['state']=='rejected'
        def approved_check():
            assert ok({'op':'approval_lookup','request':'original-decision'})['id']==decision
            assert not ok({'op':'approval_lookup','request':'original-decision'})['applicable']
            assert not ok({'op':'approval','decision':decision})['applicable']
            assert coord(approve)['state']=='denied'
            assert coord(changed)['state']=='denied'
        cross_version('approved', approved_check)
        if alternate_task and rollback_phase=='approved':
            rollback_recovery('approved',manifest,decision);return
        # Target C's authenticated pairing lifetime is independent from A/approver.
        # Prove the old approval was applicable immediately before withdrawing C.
        assert ok({'op':'approval','decision':decision},True)['applicable']
        run(route_bin,'revoke',b,cid)
        assert not ok({'op':'manifest','manifest':manifest['id']},True)['applicable']
        assert not ok({'op':'approval','decision':decision},True)['applicable']
        assert not ok({'op':'manifest_lookup','request':'original-manifest'})['applicable']
        assert coord(approve)['state']=='denied'
        def revoked_check():
            assert not ok({'op':'approval','decision':decision},True)['applicable']
            assert coord(approve)['state']=='denied'
        cross_version('revoked', revoked_check)
        if alternate_task and rollback_phase=='revoked':
            rollback_recovery('revoked',manifest,decision);return
        run(route_bin,'pair',b,cid)
        assert not ok({'op':'manifest','manifest':manifest['id']},True)['applicable']
        assert not ok({'op':'approval','decision':decision},True)['applicable']
        assert not ok({'op':'approval_lookup','request':'original-decision'})['applicable']
        assert coord(original)['state']=='denied'
        assert coord(approve)['state']=='denied'
        # A fresh intent pins the new C admission and needs separate approval rights.
        previous=manifest
        original=prepare(task1,artifact,'after-target-repair')
        manifest=ok(original)['manifest']
        assert manifest['id']!=previous['id']
        approve={'op':'approve','request':{'manifest':manifest['id'],'request':'after-target-decision','until':int(time.time())+ttl-5}}
        assert coord(approve)['state']=='denied'
        ok({'op':'grant_approver','manifest':manifest['id'],'device':aid,'ttl_seconds':ttl},True)
        accepted=ok(approve);decision=accepted['decision']['id']
        assert accepted['decision']['applicable']
        # Native management discards the first response; only the original index is queried.
        lost = {'op':'coordination','action':{'op':'approve','request':{'manifest':manifest['id'],
                'request':'lost-decision','until':int(time.time())+ttl-10}}}
        payload = json.dumps(lost).encode()
        with socket.socket(socket.AF_UNIX,socket.SOCK_STREAM) as connection:
            connection.settimeout(5); connection.connect(str(b/'tasks'/'admin.sock'))
            connection.sendall(b'POST /tasks HTTP/1.1\r\nHost: local\r\nConnection: close\r\nContent-Length: '+str(len(payload)).encode()+b'\r\n\r\n'+payload)
            assert connection.recv(1)==b'H'
        recovered = ok({'op':'approval_lookup','request':'lost-decision'},True)
        assert recovered['applicable']
        ok({'op':'grant_approver','manifest':manifest['id'],'device':aid,'ttl_seconds':0},True)
        assert not ok({'op':'approval','decision':decision})['applicable']
        assert coord(approve)['state']=='denied'
        ok({'op':'grant_approver','manifest':manifest['id'],'device':aid,'ttl_seconds':ttl},True)
        assert not ok({'op':'approval','decision':decision})['applicable']
        assert not ok(approve)['decision']['applicable']
        confirmed({'op':'progress_access','task':task1,'allowed':False},True)
        assert coord({'op':'manifest','manifest':manifest['id']})['state']=='denied'
        assert not ok({'op':'approval','decision':recovered['id']},True)['applicable']
        confirmed({'op':'progress_access','task':task1,'allowed':True},True)
        assert not ok({'op':'manifest','manifest':manifest['id']})['applicable']
        assert coord(original)['state']=='denied'
        fresh = ok(prepare(task1,artifact,'fresh-manifest'))['manifest']
        # Keep enough real TTL for the positive path; actual elapsed time proves expiry.
        ok({'op':'grant_approver','manifest':fresh['id'],'device':aid,'ttl_seconds':6},True)
        expiry = int(time.time())+3
        short = ok({'op':'approve','request':{'manifest':fresh['id'],'request':'expires','until':expiry}})['decision']
        assert short['applicable']
        time.sleep(max(0,expiry-time.time())+.1)
        assert not ok({'op':'approval','decision':short['id']},True)['applicable']
        assert not ok({'op':'approval_lookup','request':'expires'})['applicable']
        run(route_bin,'revoke',b,aid); run(route_bin,'pair',b,aid)
        run(route_bin,'grant-route',b,'route',aid,max(60,ttl)*1000)
        assert coord({'op':'manifest','manifest':fresh['id']})['state']=='denied'
        assert ok({'op':'manifest_lookup','request':'fresh-manifest'}) is None
        assert not ok({'op':'approval','decision':short['id']},True)['applicable']
        bp.kill(); bp.wait(timeout=8)
        bp,again = serve(task_bin,b,baddr)
        assert again==baddr
        assert not ok({'op':'approval','decision':recovered['id']},True)['applicable']
        assert counts==['/artifact']
        print(json.dumps({'authenticated_devices':3,'business_gets':1,'publish_requests':0,
                          'lost_approval_reply_original_query':True,'view_regrant_did_not_revive':True,
                          'approval_regrant_did_not_revive':True,'expired_decision_denied':True,
                          'repaired_admission_denied':True,'target_revoke_and_repair_denied':True,
                          'reopened_old_decision_applicable':False}))
    finally:
        for process in processes:
            if process.poll() is None:
                process.terminate()
                try: process.wait(timeout=8)
                except subprocess.TimeoutExpired: process.kill(); process.wait(timeout=8)
        target.shutdown(); target.server_close()


if __name__=='__main__':
    parser = argparse.ArgumentParser()
    parser.add_argument('--route',type=Path,required=True)
    parser.add_argument('--task',type=Path,required=True)
    parser.add_argument('--root',type=Path,required=True)
    parser.add_argument('--client-task',type=Path)
    args = parser.parse_args()
    args.root.mkdir(parents=True,exist_ok=True)
    verify(args.route.resolve(),args.task.resolve(),args.root.resolve(),args.client_task.resolve() if args.client_task else None)

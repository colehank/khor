#!/usr/bin/env python3
"""Real private A/B/C processes; no business retries, and no system proxy changes.

The release-boundary interposer is intentionally Linux-only.  Failing fast on
other hosts avoids reporting a misleading journal timeout when the dynamic
loader cannot provide the ``LD_PRELOAD`` fsync hook used by this test.
"""
import argparse
import base64
import concurrent.futures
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


def verify(route_bin, task_bin, interposer, parent):
    if sys.platform != 'linux':
        raise SystemExit('tests/tasks/verify.py requires Linux: release_gate.c uses LD_PRELOAD/fsync')
    root = Path(tempfile.mkdtemp(prefix='tasks-', dir=parent))
    os.chmod(root, 0o700)
    counts, entered, release = [], threading.Event(), threading.Event()
    class Target(http.server.BaseHTTPRequestHandler):
        def do_GET(self):
            counts.append(self.path)
            if self.path == '/detached':
                entered.set()
                assert release.wait(12)
            data = b'\xff' * 32768 if self.path == '/maximum' else b'private-result'
            self.send_response(200)
            self.send_header('Content-Length', str(len(data)))
            self.end_headers()
            if self.path == '/uncertain':
                self.wfile.write(data[:1]); self.wfile.flush(); self.close_connection = True
            else:
                self.wfile.write(data)
        def log_message(self, *_):
            pass
    target = http.server.ThreadingHTTPServer(('127.0.0.1', 0), Target)
    target.daemon_threads = True
    threading.Thread(target=target.serve_forever, daemon=True).start()
    processes, serial = [], 0
    a, b, c = [root / name for name in ('a', 'b', 'c')]
    aid, bid, cid = [run(route_bin, 'init', path)['id'] for path in (a, b, c)]
    for home, other in [(a,bid),(b,aid),(b,cid),(c,bid)]:
        run(route_bin, 'pair', home, other)
    run(task_bin, 'init', b)
    destination = '127.0.0.1:' + str(target.server_port)
    exit_info = run(route_bin, 'publish-exit', c, 'exit', destination)
    def serve(binary, data, bind='127.0.0.1:0', env=None):
        nonlocal serial
        serial += 1
        process = subprocess.Popen([str(binary),'serve',str(data),bind], stdout=subprocess.PIPE,
                                   stderr=(root / f'service-{serial}.log').open('w'), text=True, env=env)
        processes.append(process)
        ready = selectors.DefaultSelector()
        ready.register(process.stdout, selectors.EVENT_READ)
        assert ready.select(12), 'service not ready'
        line = process.stdout.readline()
        assert line, 'service exited before ready'
        return process, json.loads(line)['addresses'][0]
    def wait(predicate, message):
        deadline = time.monotonic() + 15
        while time.monotonic() < deadline:
            value = predicate()
            if value:
                return value
            time.sleep(.03)
        raise AssertionError(message)
    files_lock = threading.Lock()
    def rpc(action, admin=False, caller=None):
        # One send only. Any following loop in this test contains only read operations.
        nonlocal serial
        with files_lock:
            serial += 1
            path = root / f'action-{serial}.json'
        path.write_text(json.dumps(action)); os.chmod(path, 0o600)
        return run(task_bin, 'admin', b, path) if admin else run(task_bin, 'call', caller or a, '127.0.0.1:0', bid, baddr, path)
    def confirmed(action, admin=False):
        reply = rpc(action, admin)
        assert reply['state'] == 'confirmed', reply
        return reply['value']
    def definition(path):
        payload = json.dumps({'route': choice, 'path': path}).encode()
        return {'goal':'private goal/argument', 'criteria':['retain actual response'],
                'input':{'bytes':list(payload),'source':{'device':aid,'revision':'caller-declared-source'}},
                'execution':{'node':bid,'capability':'http-get'}}
    def submit(request, path):
        return confirmed({'op':'submit','store':generation,'request':request,'definition':definition(path)})['progress']['task']
    def start(task, request, operation):
        return confirmed({'op':'start','task':task,'revision':1,'request':request,'operation':operation})
    def done(task, run_id, admin=False):
        def query():
            reply = rpc({'op':'run','task':task,'run':run_id}, admin)
            if reply['state'] == 'confirmed' and reply['value']['phase'] in ('completed','needs_reconciliation','denied'):
                return reply['value']
        return wait(query, 'run never reached a terminal observation')
    def grants():
        run(route_bin,'grant-route',b,'route',aid,60000)
        run(route_bin,'grant-exit',c,'exit',bid,aid,60000)
    try:
        cp, caddr = serve(route_bin, c)
        choice = run(route_bin,'publish-route',b,'route',cid,caddr,'exit',exit_info['generation'],destination)
        gate = root / 'commit-gate'
        env = dict(os.environ, LD_PRELOAD=str(interposer), KHOR_ROUTE_TEST_ROOT=str(b),
                   KHOR_ROUTE_TEST_GATE=str(gate), KHOR_ROUTE_TEST_MODE='complete')
        # Keep D in B's pairing record before the routing service starts.
        # The explicit route grant is issued after startup below.
        d = root / 'd'
        did = run(route_bin, 'init', d)['id']
        run(route_bin, 'pair', d, bid)
        run(route_bin, 'pair', b, did)
        bp, baddr = serve(task_bin,b,env=env)
        grants()
        run(route_bin, 'grant-route', b, 'route', did, 60000)
        info = confirmed({'op':'info'})
        assert info['body_check'] == 1 and info['task_activity'] == 1
        generation = info['identity']['generation']
        task = submit('original-task','/maximum')
        Path(str(gate)+'.armed').touch(mode=0o600)
        accepted = start(task,'original-run',1)
        assert accepted['applied']
        wait(lambda:Path(str(gate)+'.entered').exists(), 'original journal commit was not observed')
        assert counts == ['/maximum']
        bp.kill(); bp.wait(timeout=8)
        bp, resumed = serve(task_bin,b,baddr)
        assert resumed == baddr
        # Starting a routing service fences its previous route grants. Re-issue
        # D's explicit route grant before the cross-device read below.
        run(route_bin, 'grant-route', b, 'route', did, 60000)
        assert confirmed({'op':'lookup','request':'original-task'})['task'] == task
        original = confirmed({'op':'run_lookup','task':task,'request':'original-run'})
        assert original['id'] == accepted['run']['id'] and original['phase'] == 'needs_reconciliation'
        restored = confirmed({'op':'reconcile','task':task,'run':original['id']})
        assert restored['phase'] == 'completed' and restored['input_version'] == original['input_version']
        reference = restored['artifacts'][0]['reference']
        # A second device can inspect the same completed run and fetch only the
        # exact artifact reference granted to it. Both operations are read-only
        # and must not create another business request.
        task_ref = json.dumps({'node': bid, 'store': generation, 'task': task['task']}, separators=(',', ':'))
        # Progress visibility is an owner-controlled capability. Verify the
        # paired reader is denied while revoked, then exercise the positive
        # path after the owner explicitly re-enables it.
        confirmed({'op':'progress_access','task':task,'allowed':False}, True)
        blocked = run(task_bin, 'result', d, '127.0.0.1:0', bid, baddr, task_ref, original['id'])
        assert blocked['run']['state'] == 'denied', blocked
        activity = {'op':'activity','task':task,'run':original['id']}
        assert rpc(activity,caller=d)['state'] == 'denied'
        confirmed({'op':'progress_access','task':task,'allowed':True}, True)
        def check_read_only(request):
            assert rpc({'op':'inspect','task':task}, caller=d)['value']['revision'] == 1
            visible = rpc(activity,caller=d)['value']
            assert visible['run'] == restored and visible['phase']=='results_available'
            assert visible['plan'] is None and not visible['sessions'] and not visible['handoffs']
            assert all(k not in json.dumps(visible) for k in ('private goal','bytes_base64','/maximum','admission'))
            change = definition('/viewer-edit')
            change['input']['source']['device'] = did
            assert rpc({'op':'revise','task':task,'revision':1,'request':request,
                        'definition':change}, caller=d)['state'] == 'denied'
        check_read_only('progress-only')
        restricted = run(task_bin, 'result', d, '127.0.0.1:0', bid, baddr, task_ref, original['id'], '0')
        assert restricted['run']['state'] == 'confirmed'
        assert restricted['body']['state'] == 'denied' and restricted['body']['value'] is None
        visibility = {'op':'body_check','reference':reference}
        assert rpc(visibility, caller=d)['state'] == 'denied'
        confirmed({'op':'body_grant','reference':reference,'device':did,'ttl_seconds':30}, True)
        check_read_only('with-body')
        cross_device = run(task_bin, 'result', d, '127.0.0.1:0', bid, baddr, task_ref, original['id'], '0')
        assert cross_device['run']['state'] == 'confirmed', cross_device
        assert cross_device['body']['state'] == 'confirmed', cross_device
        assert base64.b64decode(cross_device['body']['value']['bytes_base64']) == b'\xff' * 32768
        takeover = run(task_bin, 'takeover', d, '127.0.0.1:0', bid, baddr, task_ref, original['id'])
        assert takeover['state'] == 'confirmed' and takeover['value']['phase'] == 'completed', takeover
        run(route_bin, 'revoke', b, did)
        run(route_bin, 'pair', b, did)
        assert rpc({'op':'body','reference':reference}, caller=d)['state'] == 'denied'
        assert rpc(visibility, caller=d)['state'] == 'denied'
        check_read_only('after-repair')
        assert counts == ['/maximum']
        assert rpc({'op':'body','reference':reference})['state'] == 'denied'
        private = confirmed({'op':'body','reference':reference},True)
        assert base64.b64decode(private['bytes_base64']) == b'\xff' * 32768
        grants()
        assert rpc({'op':'body','reference':reference})['state'] == 'denied'
        confirmed({'op':'body_grant','reference':reference,'device':aid,'ttl_seconds':30},True)
        assert len(base64.b64decode(confirmed({'op':'body','reference':reference})['bytes_base64'])) == 32768
        confirmed({'op':'progress_access','task':task,'allowed':False},True)
        assert rpc({'op':'inspect','task':task})['state'] == 'denied'
        assert confirmed({'op':'body','reference':reference})
        confirmed({'op':'body_access','reference':reference,'allowed':False},True)
        assert rpc({'op':'body','reference':reference})['state'] == 'denied'
        confirmed({'op':'progress_access','task':task,'allowed':True},True)
        # The server stores floor(now_seconds) + TTL. Start just after a wall-second
        # boundary so this real positive read has almost the full two-second TTL.
        # Every RPC remains one send; expiry below uses real elapsed time.
        time.sleep(1 - time.time() % 1 + .02)
        short_ttl = 2
        confirmed({'op':'body_grant','reference':reference,'device':aid,'ttl_seconds':short_ttl},True)
        assert confirmed({'op':'body','reference':reference})
        time.sleep(short_ttl + .1)
        assert rpc({'op':'body','reference':reference})['state'] == 'denied'
        assert rpc(visibility)['state'] == 'denied'
        assert rpc({'op':'run','task':task,'run':original['id']})['state'] == 'confirmed'
        # A completed Run remains bound to its original input even after a Task revision.
        changed = confirmed({'op':'revise','task':task,'revision':1,'request':'edit','definition':definition('/new-input')})['progress']
        assert changed['revision'] == 2 and changed['phase'] == 'ready'
        assert changed['input_version'] != restored['input_version']
        assert changed['latest_run']['artifacts'] == restored['artifacts']
        context = confirmed(activity)
        assert context['revision'] == 2 and context['run'] == restored and context['phase']=='ready'
        assert context['plan']['criteria'] == ['retain actual response']
        assert '/maximum' not in json.dumps(context) and 'caller-declared-source' not in json.dumps(context)
        task2 = submit('detached-task','/detached')
        accepted2 = start(task2,'detached-run',2)
        assert entered.wait(6), 'target not reached after acknowledgement and client exit'
        release.set()
        finished = done(task2,accepted2['run']['id'])
        assert finished['phase'] == 'completed'
        duplicate = start(task2,'detached-run',2)
        assert not duplicate['applied'] and duplicate['run'] == finished
        assert rpc({'op':'start','task':task2,'revision':1,'request':'detached-run','operation':3})['state'] == 'rejected'
        assert counts.count('/detached') == 1
        task3 = submit('uncertain-task','/uncertain')
        accepted3 = start(task3,'uncertain-run',3)
        uncertain = done(task3,accepted3['run']['id'])
        assert uncertain['phase'] == 'needs_reconciliation'
        confirmed({'op':'progress_access','task':task3,'allowed':True}, True)
        viewed = rpc({'op':'run','task':task3,'run':uncertain['id']}, caller=d)
        assert viewed['value']['phase'] == 'needs_reconciliation'
        observer = rpc({'op':'activity','task':task3,'run':uncertain['id']}, caller=d)['value']
        assert observer['phase'] == 'needs_reconciliation' and not observer['run']['artifacts']
        assert rpc({'op':'reconcile','task':task3,'run':uncertain['id']}, caller=d)['state'] == 'denied'
        assert confirmed({'op':'reconcile','task':task3,'run':uncertain['id']})['phase'] == 'needs_reconciliation'
        assert not start(task3,'uncertain-run',3)['applied']
        assert counts.count('/uncertain') == 1
        # Discard a real local management HTTP response after its first header byte.
        # Only the original Run request index is queried afterwards; Start is never resent.
        run(route_bin,'grant-route',b,'route',bid,60000)
        run(route_bin,'grant-exit',c,'exit',bid,bid,60000)
        assert rpc({'op':'start','task':task,'revision':2,'request':'owner-not-delegated','operation':2},True)['state']=='denied'
        assert '/new-input' not in counts
        local = confirmed({'op':'submit','store':generation,'request':'lost-answer-task','definition':definition('/lost-answer')},True)['progress']['task']
        action = {'op':'start','task':local,'revision':1,'request':'lost-answer-run','operation':1}
        payload = json.dumps(action).encode()
        with socket.socket(socket.AF_UNIX,socket.SOCK_STREAM) as connection:
            connection.settimeout(5)
            connection.connect(str(b / 'tasks' / 'admin.sock'))
            connection.sendall(b'POST /tasks HTTP/1.1\r\nHost: local\r\nConnection: close\r\nContent-Length: '+str(len(payload)).encode()+b'\r\n\r\n'+payload)
            assert connection.recv(1) == b'H'
        original_local = confirmed({'op':'run_lookup','task':local,'request':'lost-answer-run'},True)
        assert done(local,original_local['id'],True)['phase']=='completed'
        assert counts.count('/lost-answer') == 1
        assert rpc({'op':'body_access','reference':reference,'allowed':True})['state']=='denied'
        empty = {'op':'submit','store':generation,'request':'concurrent-empty','definition':{}}
        with concurrent.futures.ThreadPoolExecutor(max_workers=8) as pool:
            responses = list(pool.map(lambda _:rpc(empty), range(8)))
        assert any(r['state']=='confirmed' for r in responses), responses
        draft = confirmed({'op':'lookup','request':'concurrent-empty'})
        assert draft['phase']=='draft' and draft['latest_run'] is None
        assert counts == ['/maximum','/detached','/uncertain','/lost-answer']
        # Progress and bodies do not cross an unpair/re-pair admission boundary.
        confirmed({'op':'body_grant','reference':reference,'device':aid,'ttl_seconds':30},True)
        run(route_bin,'revoke',b,aid)
        run(route_bin,'pair',b,aid)
        assert rpc({'op':'inspect','task':task})['state']=='denied'
        assert rpc({'op':'body','reference':reference})['state']=='denied'
        assert confirmed({'op':'lookup','request':'original-task'}) is None
        assert rpc(activity)['state']=='denied'
        print(json.dumps({'device_processes':3,'business_gets':len(counts),'max_body':32768,
                          'crash_reconciled_original_id':True,'detached_client_completed':True,'native_first_reply_discarded':True,
                          'unknown_not_replayed':True,'concurrent_submissions':8,
                          'viewer_control_denied':True,'separate_progress_and_body':True,'expired_body_denied':True,'repaired_old_access':False}))
    finally:
        release.set()
        for process in processes:
            if process.poll() is None:
                process.terminate()
        for process in processes:
            process.wait(timeout=10)
        target.shutdown(); target.server_close()


if __name__ == '__main__':
    parser = argparse.ArgumentParser()
    parser.add_argument('--route',type=Path,required=True)
    parser.add_argument('--task',type=Path,required=True)
    parser.add_argument('--interposer',type=Path,required=True)
    parser.add_argument('--root',type=Path,required=True)
    args = parser.parse_args()
    verify(args.route.resolve(),args.task.resolve(),args.interposer.resolve(),args.root.resolve())

#!/usr/bin/env python3
"""Private Linux child-only fsync barriers; no injection hook in shipped code."""
import argparse
import json
import os
from pathlib import Path
import subprocess
import sys
import time
sys.dont_write_bytecode=True
from delegation import Lab, BODY, wait


def clear(lab):
    for suffix in ('armed','entered','release'):
        path=lab.root/('commit.'+suffix)
        if path.exists():path.unlink()


def not_ready(key):
    return {'request': key, 'state': 'rejected', 'error': 'not_ready', 'value': None}


def finish_interrupted(manifest, decision, read_status, clock=time.monotonic, pause=time.sleep):
    """Only the caller-kill fixture may observe the original dispatch before commit."""
    deadline = clock() + 35
    key = manifest['id']
    request = {'op': 'delegation', 'action': {'op': 'status', 'manifest': key}}
    absent = not_ready(key)

    def remaining():
        left = deadline - clock()
        if left <= 0:
            raise AssertionError('interrupted dispatch did not reach complete in 35 seconds')
        return left

    def status():
        reply = read_status(request, min(remaining(), 15))
        remaining()  # A late success does not satisfy the original budget.
        return reply

    visible = False
    while True:
        reply = status()
        if visible or reply != absent:
            value = reply['value']
            assert reply == {'request': key, 'state': 'confirmed', 'error': None, 'value': value}, reply
            assert value['manifest'] == key and value['decision'] == decision, value
            assert value['operation'] == manifest['binding']['operation'], value
            assert value['phase'] in ('pending', 'working', 'needs_reconciliation', 'complete'), value
            if value['phase'] == 'complete':
                return value
            visible = True  # An already visible operation must never disappear.
        pause(min(.04, remaining()))


def controls():
    manifest = {'id': 'original', 'binding': {'operation': 'effect'}}
    absent = dict(request='original', state='rejected', error='not_ready', value=None)
    value = dict(manifest='original', decision='approval', operation='effect', phase='complete')
    done = dict(request='original', state='confirmed', error=None, value=value)
    pending = dict(done, value=dict(value, phase='pending'))

    def check(replies, fails=False, duration=0):
        now, calls = [0], []
        def read(request, timeout):
            calls.append((request, timeout))
            now[0] += duration
            return replies[len(calls)-1]
        def pause(dt):
            now[0] += dt
        try:
            result = finish_interrupted(manifest, 'approval', read, lambda: now[0], pause)
        except AssertionError:
            if not fails:
                raise
        else:
            assert not fails and result == value
        assert len(calls) == len(replies)
        assert all(q == {'op':'delegation', 'action':{'op':'status', 'manifest':'original'}}
                   and 0 < timeout <= 15 for q, timeout in calls)
        return calls

    check([absent, absent, pending, done])
    check([done])
    for bad in [dict(absent, request='other'), dict(absent, error='busy'),
                dict(absent, state='denied'), dict(absent, state='unknown'),
                dict(absent, value={}), dict(done, request='other'),
                dict(done, value=dict(value, operation='other')),
                dict(done, value=dict(value, decision='other')),
                dict(done, value=dict(value, manifest='other')),
                dict(done, value=dict(value, phase='denied'))]:
        check([absent, bad], True)
    check([absent, pending, absent], True)
    for late in (absent, done):
        calls = check([absent, absent, late], True, duration=12)
        assert 10 < calls[-1][1] < 11


def verify(route,task,parent,gate,probe_held=False):
    lab=Lab(route,task,parent,gate)
    try:
        for mode in ('before','after'):
            clear(lab);lab.restart('b',mode);lab.grant_input()
            manifest,decision=lab.new('cancel-dispatch-'+mode)
            status={'op':'delegation','action':{'op':'status','manifest':manifest['id']}}
            operation=manifest['binding']['operation']
            if not probe_held:
                # The separate --probe-held control deliberately reads while a
                # database write is suspended. Keep the normal race unperturbed.
                initial=lab.rpc(status)
                assert initial==not_ready(manifest['id']),initial
            path=lab.root/('cancel-'+mode+'.json')
            path.write_text(json.dumps({'op':'delegation','action':{'op':'dispatch','manifest':manifest['id'],'decision':decision,'target_hint':lab.caddr}}));os.chmod(path,0o600)
            status_path=lab.root/('status-'+mode+'.json')
            status_path.write_text(json.dumps(status));os.chmod(status_path,0o600)
            (lab.root/'commit.armed').touch(mode=0o600)
            call=[str(task),'call',str(lab.homes['a']),'127.0.0.1:0',lab.ids['b'],lab.baddr]
            client=subprocess.Popen([*call,str(path)],stdout=subprocess.PIPE,stderr=subprocess.PIPE)
            try:
                wait(lambda:(lab.root/'commit.entered').exists(),'dispatch commit barrier not reached')
                # Kill the task CLI. Host B owns the dispatch once admitted.
                client.kill();client.wait(timeout=8)
                if probe_held:
                    initial=lab.rpc(status)
                    assert initial==not_ready(manifest['id']),initial
                    assert lab.publisher.posts(operation)==0
            finally:
                (lab.root/'commit.release').touch(mode=0o600)
                if client.poll() is None:client.kill();client.wait(timeout=8)
            def read_status(request, timeout):
                assert request==status
                response=subprocess.run([*call,str(status_path)],capture_output=True,check=True,timeout=timeout)
                return json.loads(response.stdout)
            finish_interrupted(manifest,decision,read_status)
            assert lab.publisher.posts(operation)==1 and lab.publisher.body(operation)==BODY
            assert not lab.dispatch(manifest,decision)['applied']
            assert lab.publisher.posts(operation)==1
        if probe_held:
            print(json.dumps({'held_fsync_not_ready':2, 'held_posts':0, 'posts_per_cancelled_dispatch':1, 'fixture_only':True}))
            return
        for mode in ('before','after'):
            clear(lab);lab.restart('c',mode);lab.grant_input()
            manifest,decision=lab.new('executor-answer-timeout-'+mode)
            (lab.root/'commit.armed').touch(mode=0o600)
            lab.dispatch(manifest,decision)
            wait(lambda:(lab.root/'commit.entered').exists(),'executor commit barrier not reached')
            # The unchanged five-second Execute deadline expires while C's owned
            # acceptance is blocked. Only receipt queries follow; no Execute replay.
            time.sleep(6)
            (lab.root/'commit.release').touch(mode=0o600)
            lab.finish(manifest)
            operation=manifest['binding']['operation']
            assert lab.publisher.posts(operation)==1 and lab.publisher.body(operation)==BODY
        clear(lab)
        # C is durably accepting, but has not claimed the operation. B withdraws
        # approval before C's second permit check: no publishing bytes may be sent.
        lab.restart('c','before');lab.grant_input()
        manifest,decision=lab.new('withdraw-before-executor-claim')
        operation=manifest['binding']['operation']
        (lab.root/'commit.armed').touch(mode=0o600)
        lab.dispatch(manifest,decision)
        wait(lambda:(lab.root/'commit.entered').exists(),'executor admission barrier not reached')
        lab.coord({'op':'revoke_manifest','manifest':manifest['id']},'b')
        (lab.root/'commit.release').touch(mode=0o600)
        wait(lambda:(lab.local(manifest,True) or {}).get('phase')=='denied','unclaimed C operation not settled')
        assert lab.publisher.posts(operation)==0
        lab.executor(manifest,True)
        assert lab.reconcile(manifest)['phase']=='denied'
        assert lab.publisher.posts(operation)==0
        print(json.dumps({'uncommitted_status_not_ready':2,'caller_cancelled_before_and_after_commit':True,'accepted_jobs_completed_without_host_restart':4,'executor_acceptance_deadline_before_and_after_commit':True,'posts_per_cancelled_dispatch':1,'withdraw_before_claim_posts':0,'fixture_only':True}))
    finally:lab.close()


if __name__=='__main__':
    if not __debug__:raise RuntimeError('run acceptance without -O')
    controls()
    parser=argparse.ArgumentParser()
    parser.add_argument('--probe-held', action='store_true',
        help='Only test caller cancellation, querying once at each held fsync gate. Unknown is a failure.')
    for name in ('route','task','root','gate'):parser.add_argument('--'+name,type=Path,required=True)
    args=parser.parse_args();args.root.mkdir(mode=0o700,parents=True,exist_ok=True)
    verify(args.route.resolve(),args.task.resolve(),args.root.resolve(),args.gate.resolve(),args.probe_held)

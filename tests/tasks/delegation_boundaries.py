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


def verify(route,task,parent,gate):
    lab=Lab(route,task,parent,gate)
    try:
        for mode in ('before','after'):
            clear(lab);lab.restart('b',mode);lab.grant_input()
            manifest,decision=lab.new('cancel-dispatch-'+mode)
            path=lab.root/('cancel-'+mode+'.json')
            path.write_text(json.dumps({'op':'delegation','action':{'op':'dispatch','manifest':manifest['id'],'decision':decision,'target_hint':lab.caddr}}));os.chmod(path,0o600)
            (lab.root/'commit.armed').touch(mode=0o600)
            client=subprocess.Popen([str(task),'call',str(lab.homes['a']),'127.0.0.1:0',lab.ids['b'],lab.baddr,str(path)],stdout=subprocess.PIPE,stderr=subprocess.PIPE)
            try:
                wait(lambda:(lab.root/'commit.entered').exists(),'dispatch commit barrier not reached')
                client.kill();client.wait(timeout=8)
            finally:
                (lab.root/'commit.release').touch(mode=0o600)
                if client.poll() is None:client.kill();client.wait(timeout=8)
            lab.finish(manifest)
            operation=manifest['binding']['operation']
            assert lab.publisher.posts(operation)==1 and lab.publisher.body(operation)==BODY
            assert not lab.dispatch(manifest,decision)['applied']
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
        print(json.dumps({'caller_cancelled_before_and_after_commit':True,'accepted_jobs_completed_without_host_restart':4,'executor_acceptance_deadline_before_and_after_commit':True,'posts_per_cancelled_dispatch':1,'withdraw_before_claim_posts':0,'fixture_only':True}))
    finally:lab.close()


if __name__=='__main__':
    parser=argparse.ArgumentParser()
    for name in ('route','task','root','gate'):parser.add_argument('--'+name,type=Path,required=True)
    args=parser.parse_args();args.root.mkdir(mode=0o700,parents=True,exist_ok=True)
    verify(args.route.resolve(),args.task.resolve(),args.root.resolve(),args.gate.resolve())

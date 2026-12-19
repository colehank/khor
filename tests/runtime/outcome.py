#!/usr/bin/env python3
"""Real CLI/PTY loss-of-reply regression. SIGSTOP only the Node started by this lab."""
import argparse
import json
import os
from pathlib import Path
import signal
import subprocess
import time
from verify import Lab, wait_for


def main():
    parser=argparse.ArgumentParser()
    parser.add_argument('node',type=Path)
    parser.add_argument('host',type=Path)
    parser.add_argument('root',type=Path)
    parser.add_argument('--case',choices=('create','input'))
    args=parser.parse_args()
    root=args.root.resolve()
    os.umask(0o077)
    lab=Lab(root,args.node,args.host)
    os.environ['HOME']=str(root)
    os.environ.pop('ENV',None)
    os.environ.pop('BASH_ENV',None)
    owner=lab.start()
    try:
        lab.ready()
        def request(op):
            return subprocess.run([lab.node,'request',str(root),json.dumps(op)],capture_output=True,timeout=7)
        def paused(op):
            owner.send_signal(signal.SIGSTOP)
            try:
                wait_for(lambda:Path('/proc',str(owner.pid),'stat').read_text().split(') ')[1].startswith('T'))
                start=time.monotonic()
                result=request(op)
                assert time.monotonic()-start<3.5, 'original two-second transport deadline changed'
                return result
            finally:
                owner.send_signal(signal.SIGCONT)
        def unknown(result,operation,token):
            assert result.returncode!=0
            assert result.stdout, 'missing structured outcome after a possibly delivered request'
            reply=json.loads(result.stdout)
            assert not reply['ok'] and reply['value']['state']=='unknown', reply
            assert reply['value']['operation']==operation and reply['value']['request']==token
            assert 'WouldBlock' not in result.stderr.decode()
            return reply['value']['reconcile']
        spec={'Create':dict(request='lost-create',cwd=str(root),program='/bin/sh',args=['-i'])}
        created=paused(spec)
        wait_for(lambda:list((root/'sessions').glob('*/session.json')))
        records=list((root/'sessions').glob('*/session.json'))
        assert len(records)==1
        record=json.loads(records[0].read_text())
        session={k:record[k] for k in ('id','generation','host_pid','shell_pid')}
        session['protocol']=record['endpoint']['version']
        lab.sessions.append(session)
        if args.case!='input':
            reconcile=unknown(created,'create','lost-create')
            assert reconcile=={'CreateReceipt':{'request':'lost-create'}}
            confirmed=json.loads(request(reconcile).stdout)
            assert confirmed['ok'] and confirmed['value']['state']=='confirmed',confirmed
            assert confirmed['value']['session']==session
        if args.case=='create':
            print(json.dumps({'passed':True,'create_unknown':True}));return
        before=list((root/'sessions').glob('*/session.json'))
        missing=lab.call({'CreateReceipt':{'request':'never-created'}})
        assert missing['state']=='not_found' and list((root/'sessions').glob('*/session.json'))==before
        assert not (root/'creates'/'never-created').exists()
        command='printf X >> outcome-count\n'
        op={'Input':lab.target(session,request='122',bytes=list(command.encode()))}
        applied=paused(op)
        wait_for(lambda:(root/'outcome-count').exists())
        reconcile=unknown(applied,'input','122')
        assert reconcile=={'Receipt':lab.target(session,request='122')}
        assert command not in applied.stdout.decode()
        assert record['endpoint']['cookie'] not in applied.stdout.decode()
        receipt=wait_for(lambda:lab.receipt_delivered(session,122))
        assert receipt['state']=='delivered',receipt
        # Restart Node, then reconcile through read-only operations; never re-send a write.
        owner.terminate();owner.wait(timeout=5)
        owner=lab.start();lab.ready()
        recovered=lab.call({'CreateReceipt':{'request':'lost-create'}})
        assert recovered['session']==session
        assert lab.call(reconcile)['state']=='delivered'
        assert len(list((root/'sessions').glob('*/session.json')))==1
        assert (root/'outcome-count').read_text()=='X'
        # Explicit denial is authoritative and cannot become outcome unknown.
        denied=request({'Input':dict(lab.target(session,request='123',bytes=list(command.encode())),generation='wrong')})
        rejection=json.loads(denied.stdout)
        assert denied.returncode!=0 and not rejection['ok']
        assert not isinstance(rejection['value'],dict) or rejection['value'].get('state')!='unknown'
        assert not (records[0].parent/'receipts'/'123').exists()
        endpoint_path=root/'node.json'
        original=endpoint_path.read_text()
        try:
            endpoint=json.loads(original);endpoint['cookie']='revoked-test-credential'
            endpoint_path.write_text(json.dumps(endpoint))
            denied=request({'Input':lab.target(session,request='124',bytes=list(command.encode()))})
            rejection=json.loads(denied.stdout)
            assert denied.returncode!=0 and not rejection['ok'] and rejection['value']=='access denied'
            assert not (records[0].parent/'receipts'/'124').exists()
            endpoint=json.loads(original);endpoint['version']=999
            endpoint_path.write_text(json.dumps(endpoint))
            not_sent=json.loads(request({'Create':dict(spec['Create'],request='not-sent')}).stdout)
            assert not_sent['value']['state']=='not_sent'
        finally:
            endpoint_path.write_text(original)
        assert not (root/'creates'/'not-sent').exists()
        assert (root/'outcome-count').read_text()=='X'
        def inconsistent(token,value=None,link=False):
            intent=root/'creates'/token
            if link:
                intent.symlink_to(root/'missing-target')
            else:
                intent.write_text(json.dumps(value));intent.chmod(0o600)
            before=intent.lstat()
            lookup=json.loads(request({'CreateReceipt':{'request':token}}).stdout)
            assert lookup['value'].get('state') not in ('confirmed','not_found'),lookup
            attempted=json.loads(request({'Create':dict(spec['Create'],request=token)}).stdout)
            assert not attempted['ok'],attempted
            assert intent.lstat().st_ino==before.st_ino
            assert len(list((root/'sessions').glob('*/session.json')))==1
        inconsistent('dangling',link=True)
        inconsistent('bad-id',[dict(spec['Create'],request='bad-id'),'../unsafe'])
        inconsistent('wrong-request',[dict(spec['Create'],request='other'),session['id']])
        inconsistent('accepted-no-host',[dict(spec['Create'],request='accepted-no-host'),'pending-session'])
        assert not (root/'sessions'/'pending-session').exists()
        # A syntactically valid binding must not confirm a different Session record.
        saved=records[0].read_text()
        try:
            mismatched=json.loads(saved);mismatched['id']='other-session'
            records[0].write_text(json.dumps(mismatched))
            inconsistent('wrong-session',[dict(spec['Create'],request='wrong-session'),session['id']])
        finally:
            records[0].write_text(saved)
        # ENOTDIR and unreadable files are not genuine missing records.
        creates=root/'creates';held=root/'creates-held'
        creates.rename(held);creates.write_text('not a directory')
        try:
            lookup=json.loads(request({'CreateReceipt':{'request':'unreachable'}}).stdout)
            assert lookup['value']['state']=='unavailable',lookup
            assert not json.loads(request({'Create':dict(spec['Create'],request='unreachable')}).stdout)['ok']
        finally:
            creates.unlink();held.rename(creates)
        if os.geteuid()!=0:
            blocked=creates/'unreadable'
            blocked.write_text(json.dumps([dict(spec['Create'],request='unreadable'),session['id']]))
            blocked.chmod(0)
            try:
                lookup=json.loads(request({'CreateReceipt':{'request':'unreadable'}}).stdout)
                assert lookup['value']['state']=='unavailable',lookup
                assert not json.loads(request({'Create':dict(spec['Create'],request='unreadable')}).stdout)['ok']
            finally:
                blocked.chmod(0o600)
        assert len(list((root/'sessions').glob('*/session.json')))==1
        # A valid but different existing session cannot satisfy the original intent.
        other_spec={'Create':dict(spec['Create'],request='other-session')}
        other_reply=json.loads(request(other_spec).stdout)
        if other_reply['ok']:
            other=other_reply['value']
        else:
            assert other_reply['value']['state']=='unknown',other_reply
            def other_confirmed():
                reply=lab.call({'CreateReceipt':{'request':'other-session'}})
                return reply['session'] if reply['state']=='confirmed' else None
            other=wait_for(other_confirmed)
        lab.sessions.append(other)
        original_intent=root/'creates'/'lost-create'
        saved=original_intent.read_text()
        try:
            redirected=json.loads(saved);redirected[1]=other['id']
            original_intent.write_text(json.dumps(redirected))
            lookup=json.loads(request({'CreateReceipt':{'request':'lost-create'}}).stdout)
            assert lookup['value']['state']=='unknown',lookup
            assert not json.loads(request(spec).stdout)['ok']
            assert len(list((root/'sessions').glob('*/session.json')))==2
            assert json.loads(original_intent.read_text())[1]==other['id']
        finally:
            original_intent.write_text(saved)
        assert lab.call({'CreateReceipt':{'request':'lost-create'}})['session']==session
        print(json.dumps({'passed':True,'create_unknown':True,'input_unknown':True,'read_only_reconciliation':True,'restart_same_process':True,'one_input_effect':True,'explicit_denial':True,'damaged_records_do_not_start_or_confirm':True}))
    finally:
        if owner.poll() is None:
            owner.send_signal(signal.SIGCONT)
        lab.cleanup()


if __name__=='__main__':
    main()

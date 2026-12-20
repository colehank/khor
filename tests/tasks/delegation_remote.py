#!/usr/bin/env python3
"""Role-local driver for three physical devices. No SSH, secret copying or write retries."""
import argparse
import json
import os
from pathlib import Path
import stat
import subprocess
import sys
import tempfile
import time
sys.dont_write_bytecode=True


def load(path):
    metadata=path.lstat()
    assert stat.S_ISREG(metadata.st_mode) and metadata.st_uid==os.getuid() and metadata.st_mode&0o077==0 and metadata.st_size<=128*1024
    return json.loads(path.read_text())


def main(args):
    network=load(args.network)
    assert network['mode']=='relay_only' and network.get('relay_url'),'this physical-device fixture requires an explicitly selected relay_only profile'
    assert args.data.is_dir() and args.data.stat().st_mode&0o077==0
    directory=args.state.parent if args.state else args.data
    assert directory.is_dir() and directory.stat().st_mode&0o077==0
    def cli(binary,*values):
        result=subprocess.run([str(binary),'--network',str(args.network),*map(str,values)],capture_output=True,text=True,timeout=20)
        assert result.returncode==0, 'CLI failed without replay; inspect its original request before doing anything else'
        return json.loads(result.stdout)
    def call(action,admin=False):
        fd,name=tempfile.mkstemp(prefix='delegation-action-',suffix='.json',dir=directory)
        try:
            with os.fdopen(fd,'w') as file:json.dump(action,file)
            return cli(args.task,'admin',args.data,name) if admin else cli(args.task,'call',args.data,'relay',args.authority,args.hint,name)
        finally:Path(name).unlink()
    def ok(action,admin=False):
        reply=call(action,admin)
        assert reply['state']=='confirmed',reply
        return reply['value']
    def coordinate(action,admin=False):return ok({'op':'coordination','action':action},admin)
    def delegate(action,admin=False):return ok({'op':'delegation','action':action},admin)
    def save(value):
        assert args.state
        fd,name=tempfile.mkstemp(prefix='delegation-state-',dir=directory)
        with os.fdopen(fd,'w') as file:
            json.dump(value,file);file.flush();os.fsync(file.fileno())
        os.replace(name,args.state)
    def observed_once(action,query):
        # A lost answer can be reconciled only by the original read-only index.
        reply=call(action)
        if reply['state']=='confirmed':return reply['value']
        assert reply['state']=='unknown',reply
        deadline=time.monotonic()+30
        while time.monotonic()<deadline:
            reply=call(query)
            if reply['state']=='confirmed' and reply['value'] is not None:return reply['value']
            assert reply['state'] in ('confirmed','unknown','rejected'),reply
            time.sleep(.25)
        raise AssertionError('original result remains unknown; state preserved; business request was not replayed')
    if args.command=='initialize':return coordinate({'op':'initialize'},True)
    if args.command=='configure':return delegate({'op':'configure','resource':args.resource,'address':args.address,'publisher':args.publisher},True)
    if args.command=='prepare':
        assert args.state and not os.path.lexists(args.state),'keep the original state; use read-only queries, never replace it to repeat a request'
        state={'request':args.request,'operation':args.operation,'authority':args.authority,'hint':args.hint,'target':load(args.target_file)}
        save(state)
        identity=ok({'op':'info'})['identity']
        definition={'goal':'isolated physical-device delegation','criteria':['exact 32768-byte fixture artifact'],'input':{'bytes':list(json.dumps({'route':load(args.route_file),'path':'/artifact'}).encode()),'source':None},'execution':{'node':args.authority,'capability':'http-get'}}
        submitted=observed_once({'op':'submit','store':identity['generation'],'request':args.request,'definition':definition},{'op':'lookup','request':args.request})
        state['task']=submitted.get('progress',submitted)['task'];save(state)
        start=observed_once({'op':'start','task':state['task'],'revision':1,'request':args.request+'-run','operation':args.operation},{'op':'run_lookup','task':state['task'],'request':args.request+'-run'})
        run=start.get('run',start);state['run']=run['id'];save(state)
        deadline=time.monotonic()+35
        while True:
            run=ok({'op':'run','task':state['task'],'run':state['run']})
            if run['phase']=='completed':break
            assert run['phase'] in ('pending','working') and time.monotonic()<deadline,run
            time.sleep(.25)
        state['artifact']=run['artifacts'][0]['reference'];save(state)
        manifest=observed_once({'op':'coordination','action':{'op':'prepare','request':{'task':state['task'],'revision':1,'artifact':state['artifact'],'request':args.request+'-manifest','target':state['target']}}},{'op':'coordination','action':{'op':'manifest_lookup','request':args.request+'-manifest'}})
        state['manifest']=manifest['manifest'];save(state)
        return state
    assert args.state,'this role needs the exact original handoff state'
    state=load(args.state);manifest=state['manifest'];mid=manifest['id']
    if args.command=='grant':
        delegate({'op':'grant_dispatch','manifest':mid,'ttl_seconds':args.ttl},True)
        return coordinate({'op':'grant_approver','manifest':mid,'device':manifest['binding']['initiator']['device'],'ttl_seconds':args.ttl},True)
    if args.command in ('executor','receipt'):
        return delegate({'op':'grant_executor' if args.command=='executor' else 'grant_receipt','manifest':manifest,'authority_device':manifest['binding']['task']['node'],'ttl_seconds':args.ttl},True)
    if args.command=='withdraw':return delegate({'op':'revoke_executor','manifest':mid},True)
    if args.command=='approve':
        assert 'decision' not in state and 'approval_until' not in state,'already sent; query original decision request instead of sending again'
        state['approval_until']=int(time.time())+args.ttl;save(state)
        result=observed_once({'op':'coordination','action':{'op':'approve','request':{'manifest':mid,'request':state['request']+'-decision','until':state['approval_until']}}},{'op':'coordination','action':{'op':'approval_lookup','request':state['request']+'-decision'}})
        decision=result.get('decision',result);assert decision['applicable'],decision
        state['decision']=decision['id'];save(state);return state
    if args.command=='dispatch':
        if not state.get('dispatch_sent'):
            state['dispatch_sent']=True;save(state)
            reply=call({'op':'delegation','action':{'op':'dispatch','manifest':mid,'decision':state['decision'],'target_hint':args.target_hint}})
            assert reply['state'] in ('confirmed','unknown'),reply
        deadline=time.monotonic()+40
        while True:
            result=delegate({'op':'status','manifest':mid})
            if result['phase'] in ('complete','denied','needs_reconciliation'):return result
            assert time.monotonic()<deadline,'original dispatch still unresolved; use status/reconcile, never replay it'
            time.sleep(.25)
    if args.command=='local-status':return delegate({'op':'local_status','manifest':manifest},True)
    return delegate({'op':args.command,'manifest':mid,**({'target_hint':args.target_hint} if args.command=='reconcile' else {})})


if __name__=='__main__':
    parser=argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--task',type=Path,required=True);parser.add_argument('--network',type=Path,required=True);parser.add_argument('--data',type=Path,required=True);parser.add_argument('--state',type=Path)
    sub=parser.add_subparsers(dest='command',required=True)
    sub.add_parser('initialize')
    command=sub.add_parser('configure');command.add_argument('--resource',default='publisher');command.add_argument('--address',required=True);command.add_argument('--publisher',required=True)
    command=sub.add_parser('prepare')
    for key in ('authority','hint','request'):command.add_argument('--'+key,required=True)
    command.add_argument('--operation',type=int,required=True)
    for key in ('route-file','target-file'):command.add_argument('--'+key,type=Path,required=True)
    for name in ('grant','executor','receipt'):
        command=sub.add_parser(name);command.add_argument('--ttl',type=int,default=900)
    sub.add_parser('withdraw');sub.add_parser('local-status')
    for name in ('approve','dispatch','status','reconcile'):
        command=sub.add_parser(name);command.add_argument('--authority',required=True);command.add_argument('--hint',required=True)
        if name=='approve':command.add_argument('--ttl',type=int,default=600)
        if name in ('dispatch','reconcile'):command.add_argument('--target-hint',required=True)
    args=parser.parse_args()
    print(json.dumps(main(args),separators=(',',':')),flush=True)

#!/usr/bin/env python3
"""Foreground, local-only QA channel. Short A/B bridges carry synthetic frames."""
import argparse
import json
import os
from pathlib import Path
import re
import select
import signal
import stat
import subprocess
import sys
import time
from uuid import uuid4
import delayed_handoff as original

EVENTS={
 'outer':('identities','creator_stopped','creator_prepared','begin_b','original_observed','body_read','body_denied','reader_closed'),
 'executor':('executor_ready','creator_ready','prepare_original','phase_a_complete','reader_ready','body_regranted','body_withdrawn','progress_withdrawn','executor_closed')}
BOUND=32768


class Invalid(RuntimeError):pass


def need(value,why='invalid_channel'):
    if not value:raise Invalid(why)


def private(path,directory=False):
    info=path.lstat()
    need(info.st_uid==os.getuid() and not info.st_mode&0o077
         and (stat.S_ISDIR(info.st_mode) if directory else stat.S_ISREG(info.st_mode)),'private_channel_required')
    return info


def unique(pairs):
    value={}
    for key,item in pairs:
        need(key not in value,'duplicate_json_key');value[key]=item
    return value


def read(path):
    need(private(path).st_size<=BOUND,'oversized_frame')
    with path.open('rb') as source:value=json.loads(source.read(BOUND+1),object_pairs_hook=unique)
    return value


def put(path,value):
    raw=(json.dumps(value,separators=(',',':'))+'\n').encode()
    need(len(raw)<=BOUND,'oversized_frame')
    temporary=path.parent/('.frame-'+uuid4().hex)
    fd=os.open(temporary,os.O_WRONLY|os.O_CREAT|os.O_EXCL,0o600)
    try:
        with os.fdopen(fd,'wb') as output:output.write(raw)
        # Publish only complete frames; link is exclusive even with two writers.
        # No crash adoption is supported, so this is not product persistence.
        os.link(temporary,path)
    finally:temporary.unlink(missing_ok=True)


def initialize(root,side,run):
    need(re.fullmatch('[A-Za-z0-9-]{1,48}',run) is not None,'invalid_run_label')
    root.mkdir(mode=0o700)
    for name in ('in','out'): (root/name).mkdir(mode=0o700)
    for name in ('in.notify','out.notify','continue.fifo'):os.mkfifo(root/name,0o600)
    put(root/'meta.json',dict(schema=1,side=side,run=run))


def meta(root):
    private(root,True);value=read(root/'meta.json')
    need(type(value) is dict and set(value)=={'schema','side','run'} and type(value['schema']) is int and value['schema']==1
        and value['side'] in EVENTS and re.fullmatch('[A-Za-z0-9-]{1,48}',value['run']) is not None)
    return value


def fifo(root,name):
    info=(root/name).lstat()
    need(stat.S_ISFIFO(info.st_mode) and info.st_uid==os.getuid() and not info.st_mode&0o077,'private_fifo_required')
    return os.open(root/name,os.O_RDWR|os.O_NONBLOCK)


def notify(fd):os.write(fd,b'x')


def frame(value,run,side,number):
    need(type(value) is dict and set(value)=={'schema','run','side','seq','kind','value'})
    need(type(value['schema']) is int and type(value['schema']) is int and value['schema']==1 and value['run']==run
        and value['side']==side and type(value['seq']) is int and value['seq']==number,'wrong_frame_sequence')
    need(value['kind'] in ('data','a_ack','exit','abort'),'unknown_frame')
    if value['kind']=='data':
        try:original.safe_channel(value['value'])
        except RuntimeError:raise Invalid('private_original_packet') from None
        need(type(value['value']) is dict and len(json.dumps(value['value'],separators=(',',':')))<=16384,'invalid_original_packet')
    elif value['kind']=='exit':
        need(side=='executor' and type(value['value']) is dict and set(value['value'])=={'code'}
            and type(value['value']['code']) is int and -127<=value['value']['code']<=255,'invalid_exit')
    else:need(value['value'] is None,'invalid_control')
    return value


class Protocol:
    def __init__(self,run,side):
        self.run,self.side=run,side;self.peer='executor' if side=='outer' else 'outer'
        self.sent=self.received=0;self.out_index=self.in_index=0;self.ack=False

    def outgoing(self,kind,value=None):
        if kind=='data':
            need(value.get('event')==EVENTS[self.side][self.out_index],'unexpected_original_event')
            if value['event'] in ('begin_b','reader_ready'):need(self.ack,'batch_a_not_closed')
            self.out_index+=1
        elif kind=='a_ack':
            need(self.side=='outer' and self.in_index==4 and self.out_index==3 and not self.ack,'unexpected_ack')
            self.ack=True
        elif kind=='exit':
            need(self.side=='executor','wrong_exit_role')
            if value['code']==0:need(self.out_index==9 and self.in_index==8 and self.ack,'premature_success_exit')
        self.sent+=1
        return frame(dict(schema=1,run=self.run,side=self.side,seq=self.sent,kind=kind,value=value),self.run,self.side,self.sent)

    def incoming(self,value):
        value=frame(value,self.run,self.peer,self.received+1)
        if value['kind']=='data':
            need(value['value'].get('event')==EVENTS[self.peer][self.in_index],'unexpected_original_event')
            if value['value']['event'] in ('begin_b','reader_ready'):need(self.ack,'batch_a_not_closed')
            self.in_index+=1
        elif value['kind']=='a_ack':
            need(self.side=='executor' and self.out_index==4 and self.in_index==3 and not self.ack,'unexpected_ack')
            self.ack=True
        elif value['kind']=='exit' and value['value']['code']==0:
            need(self.side=='outer' and self.in_index==9 and self.out_index==8 and self.ack,'premature_success_exit')
        self.received+=1
        return value


def write_bytes(fd,raw,until):
    while raw:
        remaining=until-time.monotonic();need(remaining>0,'local_write_deadline')
        need(select.select([], [fd], [], remaining)[1],'local_write_deadline')
        count=os.write(fd,raw);need(count>0,'local_write_failed');raw=raw[count:]


def failure(root):
    if not (root/'failed.json').exists():put(root/'failed.json',dict(failed=True))
    try:
        fd=os.open(root/'in.notify',os.O_WRONLY|os.O_NONBLOCK)
        try:notify(fd)
        finally:os.close(fd)
    except OSError:pass


def link(root,outbound,inbound,child=None):
    info=meta(root);protocol=Protocol(info['run'],info['side'])
    incoming=fifo(root,'in.notify');outgoing=fifo(root,'out.notify')
    buffer=b''
    def publish(kind,value=None):
        packet=protocol.outgoing(kind,value)
        put(root/'out'/f'{packet["seq"]:04}.json',packet);notify(outgoing)
    try:
        while True:
            need(not (root/'failed.json').exists(),'bridge_failed')
            path=root/'in'/f'{protocol.received+1:04}.json'
            if path.exists():
                packet=protocol.incoming(read(path));kind=packet['kind']
                if kind=='data':
                    raw=(json.dumps(packet['value'],separators=(',',':'))+'\n').encode()
                    write_bytes(inbound,raw,time.monotonic()+10)
                    if packet['value']['event']=='phase_a_complete':publish('a_ack')
                elif kind=='abort':raise Invalid('peer_aborted')
                elif kind=='exit':return packet['value']['code']
                continue
            ready=select.select([outbound,incoming],[],[])[0]
            if incoming in ready:
                os.read(incoming,4096)
            if outbound in ready:
                chunk=os.read(outbound,4096)
                if not chunk:
                    need(not buffer,'partial_original_packet')
                    if child is None:publish('abort');raise Invalid('outer_closed')
                    code=child.wait(timeout=5);publish('exit',dict(code=code));return code
                buffer+=chunk;need(len(buffer)<=BOUND,'oversized_original_packet')
                while b'\n' in buffer:
                    raw,buffer=buffer.split(b'\n',1)
                    need(len(raw)<=16384,'oversized_original_packet')
                    publish('data',json.loads(raw,object_pairs_hook=unique))
    except BaseException:
        failure(root)
        raise
    finally:
        os.close(incoming);os.close(outgoing)


def bridge(root,batch):
    need(not sys.stdin.isatty() and not sys.stdout.isatty(),'wire_refuses_tty')
    info=meta(root);side=info['side'];peer='executor' if side=='outer' else 'outer'
    need(batch in ('a','b'))
    if batch=='a':sent=received=0
    else:
        previous=read(root/'batch-a-done.json');sent=previous['sent'];received=previous['received']
    put(root/f'batch-{batch}-started.json',dict(started=True))
    outfd=fifo(root,'out.notify');infd=fifo(root,'in.notify')
    buffer=b'';until=time.monotonic()+720
    def complete(packet,outward):
        if batch=='a':return packet['kind']=='a_ack' and ((side=='outer')==outward)
        return packet['kind']=='exit' and ((side=='executor')==outward)
    try:
        while True:
            need(time.monotonic()<until,'batch_deadline')
            need(not (root/'failed.json').exists(),'role_failed')
            path=root/'out'/f'{sent+1:04}.json'
            if path.exists():
                packet=frame(read(path),info['run'],side,sent+1)
                write_bytes(sys.stdout.fileno(),(json.dumps(packet,separators=(',',':'))+'\n').encode(),until)
                sent+=1
                if complete(packet,True):
                    need((sent,received)==((4,4) if batch=='a' else (10,9)),'incomplete_batch_boundary')
                    put(root/f'batch-{batch}-done.json',dict(sent=sent,received=received))
                    return packet['value']['code'] if packet['kind']=='exit' else 0
                if packet['kind']=='abort':raise Invalid('local_aborted')
                continue
            ready=select.select([sys.stdin.fileno(),outfd],[],[],min(1,max(0,until-time.monotonic())))[0]
            if outfd in ready:os.read(outfd,4096)
            if sys.stdin.fileno() in ready:
                chunk=os.read(sys.stdin.fileno(),4096);need(chunk,'bridge_eof_before_boundary')
                buffer+=chunk;need(len(buffer)<=BOUND,'oversized_frame')
                while b'\n' in buffer:
                    raw,buffer=buffer.split(b'\n',1)
                    packet=frame(json.loads(raw,object_pairs_hook=unique),info['run'],peer,received+1)
                    put(root/'in'/f'{received+1:04}.json',packet);notify(infd);received+=1
                    if complete(packet,False):
                        need((sent,received)==((4,4) if batch=='a' else (9,10)),'incomplete_batch_boundary')
                        need(not buffer,'data_after_boundary')
                        put(root/f'batch-{batch}-done.json',dict(sent=sent,received=received))
                        return packet['value']['code'] if packet['kind']=='exit' else 0
                    if packet['kind']=='abort':raise Invalid('peer_aborted')
    except BaseException:
        failure(root);raise
    finally:os.close(outfd);os.close(infd)


PUBLIC={'phase_a_complete','waiting_for_explicit_continue','passed','native_simulator','creator_terminated',
 'original_task','original_run','original_body','gets','gets_observed','target_stage','target_cli_exit',
 'target_reply_state','target_failure_kind','old_body_grant_denied','explicit_body_regrant','body_withdrawn',
 'old_review_not_revived','progress_withdrawn','published','physical_phone','real_gpui','cleanup_confirmed',
 'gap_seconds','hours_observed','owned_simulator_closed'}
STRINGS={'target_stage':{'unreached','initialize','configure'},'target_reply_state':{'unobserved','confirmed','denied','rejected','unknown','invalid'},
 'target_failure_kind':{'none','command_timeout','command_unavailable','command_exit','reply_oversized','reply_invalid','reply_not_confirmed'}}


def public(value):
    need(type(value) is dict and set(value)<=PUBLIC,'invalid_public_summary')
    for key,item in value.items():
        need(item is None or type(item) in (bool,int) or (key in STRINGS and item in STRINGS[key]),'invalid_public_summary')
    return value


def finish_child(root,child):
    try:original.stop(child)
    except BaseException:
        failure(root);raise
    finally:
        child.stdout.close()
    put(root/'role-exit.json',dict(returncode=child.returncode,local_child_reaped=child.poll() is not None))


def supervisor(root,command):
    need(command and '--' not in command,'original_local_command_required')
    child=subprocess.Popen([*command,'--',sys.executable,'-BS',str(Path(__file__).resolve()),'relay','--exchange',str(root)],
        stdin=subprocess.PIPE,stdout=subprocess.PIPE,stderr=subprocess.DEVNULL)
    control=fifo(root,'continue.fifo');buffer=b'';typed=b'';sent=False;gap=False
    try:
        while True:
            ready=select.select([child.stdout.fileno(),control],[],[])[0]
            if control in ready:
                typed+=os.read(control,64)
                need(len(typed)<=32 and not sent,'duplicate_continue')
                if b'\n' in typed:
                    need(typed==b'continue\n' and gap,'invalid_manual_continue')
                    manual_ready(root)
                    put(root/'continue-sent.json',dict(sent=True))
                    write_bytes(child.stdin.fileno(),typed,time.monotonic()+5);sent=True
            if child.stdout.fileno() in ready:
                chunk=os.read(child.stdout.fileno(),4096)
                if not chunk:
                    need(not buffer,'partial_public_summary');return child.wait(timeout=5)
                buffer+=chunk;need(len(buffer)<=BOUND,'oversized_public_summary')
                while b'\n' in buffer:
                    raw,buffer=buffer.split(b'\n',1);value=public(json.loads(raw,object_pairs_hook=unique))
                    if value.get('phase_a_complete') is True and value.get('waiting_for_explicit_continue') is True:
                        gap=True;put(root/'outer-gap.json',dict(waiting=True))
                    print(json.dumps(value),flush=True)
    except BaseException:
        failure(root);raise
    finally:
        os.close(control)
        finish_child(root,child)


def manual_ready(root):
    need(meta(root)['side']=='outer' and not (root/'failed.json').exists()
        and not (root/'batch-b-done.json').exists()
        and not (root/'continue-sent.json').exists(),'not_ready_for_manual_continue')
    need(read(root/'outer-gap.json')==dict(waiting=True)
        and read(root/'batch-a-done.json')==dict(sent=4,received=4)
        and read(root/'batch-b-started.json')==dict(started=True),'not_ready_for_manual_continue')


def continue_once(root):
    manual_ready(root)
    put(root/'continue-command.json',dict(explicit=True))
    info=(root/'continue.fifo').lstat()
    need(stat.S_ISFIFO(info.st_mode) and info.st_uid==os.getuid() and not info.st_mode&0o077,'private_fifo_required')
    fd=os.open(root/'continue.fifo',os.O_WRONLY|os.O_NONBLOCK)
    try:write_bytes(fd,b'continue\n',time.monotonic()+5)
    finally:os.close(fd)


def main():
    parser=argparse.ArgumentParser(description=__doc__)
    parser.add_argument('mode',choices=('outer','executor','relay','bridge','continue','status'))
    parser.add_argument('--exchange',type=Path,required=True)
    parser.add_argument('--run',help='same public synthetic trial label on both machines')
    parser.add_argument('--batch',choices=('a','b'))
    args,command=parser.parse_known_args()
    def interrupted(*_):raise Invalid('local_interrupted')
    for number in (signal.SIGTERM,signal.SIGHUP):signal.signal(number,interrupted)
    root=args.exchange.absolute()
    if args.mode in ('outer','executor'):
        need(args.run is not None and command and command[0]=='--' and len(command)>1)
        initialize(root,'outer' if args.mode=='outer' else 'executor',args.run)
        # Only the original local role is executable; no SSH/host-command layer.
        original_command=[sys.executable,'-BS',str(Path(original.__file__).resolve()),
            'run' if args.mode=='outer' else 'executor',*command[1:]]
        if args.mode=='outer':return supervisor(root,original_command)
        child=subprocess.Popen(original_command,stdin=subprocess.PIPE,stdout=subprocess.PIPE,stderr=subprocess.DEVNULL)
        try:return link(root,child.stdout.fileno(),child.stdin.fileno(),child)
        finally:
            finish_child(root,child)
    need(not command,'unexpected_arguments')
    if args.mode=='relay':
        need(not sys.stdin.isatty() and not sys.stdout.isatty(),'wire_refuses_tty')
        return link(root,sys.stdin.fileno(),sys.stdout.fileno())
    if args.mode=='bridge':return bridge(root,args.batch)
    if args.mode=='status':
        value=meta(root)
        result=dict(side=value['side'],a_closed=(root/'batch-a-done.json').exists(),
            b_started=(root/'batch-b-started.json').exists(),b_closed=(root/'batch-b-done.json').exists(),
            waiting_for_manual_continue=(root/'outer-gap.json').exists() and not (root/'continue-sent.json').exists(),
            continue_sent=(root/'continue-sent.json').exists(),failed=(root/'failed.json').exists(),
            role_exited=(root/'role-exit.json').exists(),peer_liveness='unobserved')
        if result['role_exited']:result.update(read(root/'role-exit.json'))
        print(json.dumps(result),flush=True);return 0
    continue_once(root);print(json.dumps(dict(continue_written=True)),flush=True);return 0


if __name__=='__main__':
    try:code=main()
    except SystemExit:raise
    except BaseException as error:
        reason=str(error) if isinstance(error,Invalid) else 'local_fixture_unconfirmed'
        print(json.dumps(dict(passed=False,reason=reason)),file=sys.stderr,flush=True);code=1
    raise SystemExit(code if code>=0 else 128-code)

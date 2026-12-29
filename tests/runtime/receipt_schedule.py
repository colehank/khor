#!/usr/bin/env python3
"""Fixed ABBA receipt schedule experiment; synthetic fresh Lab per sample."""
import argparse
from collections import Counter
from concurrent.futures import ThreadPoolExecutor
import hashlib
import json
import os
from pathlib import Path
import threading
import time
from verify import Lab, wire, wait_for

STAGES = ('writer_scope', 'highwater', 'pending', 'pty', 'delivered')
EVENTS = {p+'_'+q for p in STAGES for q in ('begin', 'end')} | {p+'_'+q for p in ('client_authorize', 'server_lock', 'server_authorize', 'local', 'response', 'preflight_recheck') for q in ('begin', 'end')} | {'client_send', 'client_reply', 'server_received'}


def delay(group, query):
    if query == 0:
        return 0
    if group == 'A':
        return .02
    if query < 4:
        return (0, .02, .05, .1)[query]
    return .25 * 2 ** min(query - 3, 5)


class Trace:
    def __init__(self, stream):
        self.rows = []; self.incomplete = False; self.stream = stream
        self.thread = threading.Thread(target=self.drain, daemon=True)
        self.thread.start()

    def drain(self):
        while True:
            line = self.stream.readline(2049)
            if not line:
                break
            if len(line) > 2048:
                self.incomplete = True
                continue
            try:
                row = json.loads(line)['qa_input']
                assert set(row) == {'operation', 'event', 'elapsed_us'}
                assert row['operation'] in ('input', 'receipt', 'write_ready')
                assert row['event'] in EVENTS and type(row['elapsed_us']) is int
                if len(self.rows) < 1024:
                    self.rows.append(row)
                else:
                    self.incomplete = True
            except (ValueError, KeyError, TypeError, AssertionError):
                self.incomplete = True  # discard arbitrary stderr, never export it

    def result(self):
        self.thread.join(3)
        stages = {}
        for stage in STAGES:
            begin = [r['elapsed_us'] for r in self.rows if r['operation']=='input' and r['event']==stage+'_begin']
            end = [r['elapsed_us'] for r in self.rows if r['operation']=='input' and r['event']==stage+'_end']
            stages[stage] = end[0]-begin[0] if len(begin)==len(end)==1 and end[0]>=begin[0] else None
        return dict(events=self.rows, stages_us=stages, complete=not (self.incomplete or self.thread.is_alive() or len(self.rows)>=256 or any(v is None for v in stages.values())), saturation_possible=len(self.rows)>=256)


def sample(root, node, host, group):
    lab = Lab(root, node, host); trace = None
    counts = Counter(); red = False; confirmed_ms = None; failure = None
    try:
        process = lab.start(); trace = Trace(process.stderr); lab.ready()
        shell = lab.create(program='/bin/sh', args=['-i']); ep = lab.endpoint()
        assert not wire(ep, {'Read':lab.target(shell,cursor=0)}, cookie='qa-invalid-cookie')['ok']
        assert not wire(ep, {'Read':dict(lab.target(shell,cursor=0),generation='qa-wrong-generation')})['ok']
        target = lab.target(shell, request='1')
        payload = b"printf 'one\\n' >> effects; printf '%01024d\\n' 1\n"
        op = {'Input': dict(target, bytes=list(payload))}; query = {'Receipt':target}
        digest = hashlib.sha256(payload).hexdigest()
        def call(action, deadline):
            counts[next(iter(action))] += 1
            return wire(ep, action, deadline=deadline)
        def delivered(reply):
            if not reply['ok']:
                return False
            value=reply['value']
            assert value['generation']==shell['generation'] and value['digest']==digest
            assert value['state'] in ('unknown', 'delivered')
            return value['state']=='delivered'
        with ThreadPoolExecutor(max_workers=8) as pool:
            started=time.monotonic(); end=started+8
            reads=[pool.submit(call, {'Read':lab.target(shell,cursor=0)}, end) for _ in range(8)]
            try:
                reply=call(op,end)
                if not reply['ok']:
                    assert reply['value'].get('reconcile')==query and reply['value'].get('state')=='unknown'
                done=delivered(reply); q=0
                while not done:
                    pause=delay(group,q)
                    left=end-time.monotonic()
                    if left<=0: raise TimeoutError()
                    time.sleep(min(pause,left))
                    if time.monotonic()>=end: raise TimeoutError()
                    reply=call(query,end); q+=1; done=delivered(reply)
                confirmed_ms=(time.monotonic()-started)*1000
                if confirmed_ms>=8000: red=True
            except (TimeoutError, OSError):
                red=True
            # Never resend Input. Late results classify the failed sample only.
            if confirmed_ms is None:
                late_end=time.monotonic()+16
                while time.monotonic()<late_end:
                    try:
                        if delivered(call(query,late_end)):
                            confirmed_ms=(time.monotonic()-started)*1000; break
                    except (TimeoutError, OSError): pass
                    time.sleep(.1)
            read_results=[r.result() for r in reads]
            assert all(r['ok'] and r['value']['next']>=0 for r in read_results)
        wait_for(lambda:(root/'effects').exists() and (root/'effects').read_bytes()==b'one\n', timeout=8)
        assert counts['Input']==1 and counts['Read']==8
        if confirmed_ms is None: red=True
    except Exception as error:
        red=True; failure=type(error).__name__
    finally:
        lab.cleanup()
    return dict(group=group, red=red, failure=failure, confirmed_ms=confirmed_ms, requests=dict(counts), trace=trace.result() if trace else {'complete':False})


def main():
    parser=argparse.ArgumentParser(description=__doc__)
    for name in ('root','node','host'): parser.add_argument('--'+name,type=Path,required=True)
    parser.add_argument('--blocks',type=int,default=4)
    args=parser.parse_args(); assert 1<=args.blocks<=1000
    os.umask(0o077); os.environ['KHOR_QA_INPUT_TRACE']='1'
    args.root.mkdir(mode=0o700)  # exclusive NFS root; never reuse an existing run
    schedule=list('ABBA')*args.blocks
    hashes={name:hashlib.sha256(path.read_bytes()).hexdigest() for name,path in [('node',args.node),('host',args.host)]}
    (args.root/'plan.json').write_text(json.dumps(dict(schedule=schedule,node=str(args.node.resolve()),host=str(args.host.resolve()),deadline_ms=8000,sha256=hashes)))
    for index,group in enumerate(schedule):
        row=sample(args.root/('s%05d'%index),args.node,args.host,group)
        with (args.root/'results.jsonl').open('a') as output: output.write(json.dumps(dict(index=index,**row))+'\n')


if __name__=='__main__': main()

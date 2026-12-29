#!/usr/bin/env python3
"""Fixed ABBA receipt schedule experiment; synthetic fresh Lab per sample."""
import argparse
from collections import Counter
from concurrent.futures import ThreadPoolExecutor
import hashlib
import json
import os
import errno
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
            try:
                line = self.stream.readline(2049)
            except Exception:
                self.incomplete = True
                break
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


def error_category(error):
    if isinstance(error, TimeoutError): return 'timeout'
    if isinstance(error, PermissionError): return 'permission'
    if isinstance(error, ConnectionError): return 'connection'
    if isinstance(error, OSError):
        return {errno.ENOSPC:'storage_full', errno.EIO:'storage_io', errno.ESTALE:'storage_stale',
                errno.ENOENT:'missing', errno.EMFILE:'descriptor_limit'}.get(error.errno, 'os_other')
    if isinstance(error, AssertionError): return 'validation'
    return 'unexpected'


class Requests:
    def __init__(self):
        self.lock = threading.Lock(); self.counts = Counter(); self.errors = Counter()
    def add(self, kind):
        with self.lock: self.counts[kind] += 1
    def failed(self, error):
        with self.lock: self.errors[error_category(error)] += 1


def accepted(row):
    return (not row['red'] and row.get('trace', {}).get('complete') is True
            and row.get('stopped') is True and row.get('effect_after_stop') is True
            and not row.get('failures'))


def summary(rows, planned):
    return dict(planned=planned, recorded=len(rows), accepted=sum(accepted(r) for r in rows),
                red=sum(bool(r['red']) for r in rows),
                incomplete_trace=sum(r.get('trace',{}).get('complete') is not True for r in rows),
                requests=dict(sum((Counter(r.get('requests',{})) for r in rows), Counter())),
                passed=len(rows)==planned and all(accepted(r) for r in rows))


def sample(root, node, host, group):
    lab = None; trace = None; shell = None; process = None
    requests = Requests(); counts = requests.counts
    red = False; confirmed_ms = None; failure = None; failures = []
    stopped = False; effect_after_stop = False
    try:
        lab = Lab(root, node, host)
        process = lab.start(); trace = Trace(process.stderr); lab.ready()
        shell = lab.create(program='/bin/sh', args=['-i']); ep = lab.endpoint()
        assert not wire(ep, {'Read':lab.target(shell,cursor=0)}, cookie='qa-invalid-cookie')['ok']
        assert not wire(ep, {'Read':dict(lab.target(shell,cursor=0),generation='qa-wrong-generation')})['ok']
        target = lab.target(shell, request='1')
        payload = b"printf 'one\\n' >> effects; printf '%01024d\\n' 1\n"
        op = {'Input': dict(target, bytes=list(payload))}; query = {'Receipt':target}
        digest = hashlib.sha256(payload).hexdigest()
        def call(action, deadline):
            requests.add(next(iter(action)))
            try:
                return wire(ep, action, deadline=deadline)
            except Exception as error:
                requests.failed(error)
                raise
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
            except (TimeoutError, OSError) as error:
                red=True; failures.append(error_category(error))
            # Never resend Input. Late results classify the failed sample only.
            if confirmed_ms is None:
                late_end=time.monotonic()+16
                while time.monotonic()<late_end:
                    try:
                        if delivered(call(query,late_end)):
                            confirmed_ms=(time.monotonic()-started)*1000; break
                    except (TimeoutError, OSError) as error:
                        failures.append("late_"+error_category(error))
                    time.sleep(.1)
            read_results=[r.result() for r in reads]
            assert all(r['ok'] and r['value']['next']>=0 for r in read_results)
        wait_for(lambda:(root/'effects').exists() and (root/'effects').read_bytes()==b'one\n', timeout=8)
        assert counts['Input']==1 and counts['Read']==8
        if confirmed_ms is None: red=True
    except Exception as error:
        red=True; failure=error_category(error); failures.append(failure)
    finally:
        try:
            if lab is not None: lab.cleanup()
        except Exception as error:
            red=True; failures.append('cleanup_'+error_category(error))
        # Linux experiment: only test-owned PIDs. No installed processes inspected.
        try:
            pids = ([process.pid] if process else []) + ([shell['host_pid'], shell['shell_pid']] if shell else [])
            if not pids: raise AssertionError()
            wait_for(lambda: all(not Path('/proc',str(pid)).exists() for pid in pids), timeout=12)
            stopped=True
            effect_after_stop=(root/'effects').read_bytes()==b'one\n'
            if not effect_after_stop: failures.append('effect_after_stop')
        except Exception as error:
            failures.append('stop_verification_'+error_category(error)); red=True
    try:
        trace_result=trace.result() if trace else {'complete':False}
    except Exception as error:
        failures.append('trace_'+error_category(error)); trace_result={'complete':False}
    return dict(group=group, red=red, failure=failure, failures=failures, stopped=stopped,
                effect_after_stop=effect_after_stop, confirmed_ms=confirmed_ms,
                requests=dict(counts), request_errors=dict(requests.errors), trace=trace_result)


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
    rows=[]
    for index,group in enumerate(schedule):
        row=sample(args.root/('s%05d'%index),args.node,args.host,group)
        rows.append(row)
        with (args.root/'results.jsonl').open('a') as output: output.write(json.dumps(dict(index=index,**row))+'\n')
    totals=summary(rows,len(schedule))
    (args.root/'summary.json').write_text(json.dumps(totals))
    return 0 if totals['passed'] else 1


if __name__=='__main__': raise SystemExit(main())

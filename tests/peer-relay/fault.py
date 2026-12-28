#!/usr/bin/env python3
"""A real B→M UDP outage, acknowledged input, then EOF or process termination."""
import sys
from pathlib import Path
import time


def wait_original_receipt(query, effect, timeout=8, clock=time.monotonic, pause=time.sleep):
    """Observe one original receipt and its single effect; never dispatch input."""
    started = clock()
    deadline = started + timeout
    queries = 0
    while True:
        remaining = deadline - clock()
        if remaining <= 0:
            raise TimeoutError('original request 21 receipt/effect deadline')
        reply = query(remaining)
        queries += 1
        if clock() >= deadline:
            raise TimeoutError('original request 21 receipt arrived after deadline')
        assert reply.get('ok') is True, reply
        state = reply.get('value', {}).get('state')
        assert state in ('unknown', 'delivered'), reply
        data = effect()
        assert data in (None, b'', b'X'), 'original input executed more than once'
        if clock() >= deadline:
            raise TimeoutError('original request 21 effect arrived after deadline')
        if state == 'delivered' and data == b'X':
            return {'request':'21', 'queries':queries, 'elapsed_ms':(clock()-started)*1000}
        pause(min(.02, deadline-clock()))


def receipt_checks(verbose=False):
    """Deterministic positive/negative controls without processes or real sleeps."""
    def case(states, effects, expected=None, query_delay=0, effect_delay=0):
        now, calls = [0.0], []
        def query(remaining):
            assert 0 < remaining <= .1
            now[0] += query_delay
            calls.append({'op':'receipt', 'request':'21'})
            state = states[min(len(calls)-1, len(states)-1)]
            return {'ok':state != 'not-ok', 'value':{'state':state}}
        def effect():
            now[0] += effect_delay
            return effects[min(len(calls)-1, len(effects)-1)]
        def pause(duration): now[0] += duration
        try:
            wait_original_receipt(query, effect, .1, lambda:now[0], pause)
        except (AssertionError, TimeoutError) as error:
            assert expected is not None and isinstance(error, expected), (states, error)
        else:
            assert expected is None, states
        assert calls and all(call == {'op':'receipt', 'request':'21'} for call in calls)
        return len(calls)
    assert case(['unknown','unknown','delivered'], [None,b'',b'X']) == 3
    assert case(['delivered'], [None,b'',b'X']) == 3
    assert case(['unknown','denied'], [None], AssertionError) == 2
    assert case(['not-ok'], [None], AssertionError) == 1
    assert case(['failed'], [b'X'], AssertionError) == 1
    assert case(['unknown'], [b'XX'], AssertionError) == 1
    assert case(['unknown'], [b'X'], TimeoutError) >= 2
    assert case(['delivered'], [None], TimeoutError) >= 2
    assert case(['delivered'], [b'X'], TimeoutError, query_delay=.11) == 1
    assert case(['delivered'], [b'X'], TimeoutError, effect_delay=.11) == 1
    if verbose: print('receipt controls passed: delayed receipt/effect, denial, terminal error, duplicate effect, permanent unknown/missing effect, late receipt/effect')


if not __debug__: raise RuntimeError('run acceptance without -O')
if sys.argv[1:] == ['--receipt-checks']:
    receipt_checks(verbose=True)
    raise SystemExit(0)

receipt_checks()
args=sys.argv[:]
gate=str(Path(args[5]).resolve());duration=float(args[6]);ending=args[7]
sys.argv=args[:5]
# Shared fixture helpers only; do not execute verify.py's test body.
exec(compile(Path(__file__).with_name('verify.py').read_text().split('runtime=work_root')[0],str(Path(__file__).with_name('verify.py')),'exec'))
import threading
original_launch=launch
mapping=root/'udp-gate';mapping.write_bytes(struct.pack('QQQ',0,0,0))
def launch(binary,*args):
    if args[0]!='serve-terminal-relay':return original_launch(binary,*args)
    log=(root/f'process-{len(children)}.stderr').open('wb')
    env=os.environ.copy();env.update(LD_PRELOAD=gate,KHOR_TEST_UDP_GATE=str(mapping))
    p=subprocess.Popen([binary,*map(str,args)],stdin=subprocess.PIPE,stdout=subprocess.PIPE,stderr=log,env=env)
    log.close();children.append(p);buffers[p.pid]=b'';return p
def observe_original_receipt(process, counter):
    def query(remaining):
        started = time.monotonic()
        process.stdin.write((json.dumps({'op':'receipt','request':'21'})+'\n').encode())
        process.stdin.flush()
        left = remaining - (time.monotonic()-started)
        if left <= 0: raise TimeoutError('receipt query write exceeded deadline')
        return receive(process, within=left)
    observation = wait_original_receipt(query, lambda:counter.read_bytes() if counter.exists() else None)
    print(json.dumps({'original_receipt_observation':observation}), file=sys.stderr, flush=True)

runtime=work_root/'runtime';runtime.mkdir(mode=0o700)
try:
    serving_node=launch(node,'serve',runtime,host_binary)
    until=time.monotonic()+10
    while not (runtime/'node.json').exists():
        if time.monotonic()>until:raise TimeoutError('node startup')
        time.sleep(.02)
    session=run(node,'request',runtime,json.dumps({'Create':{'request':'forward-fault','cwd':str(work_root),'program':'/bin/sh','args':['-i']}}))[0]['value'];sessions.append(session)
    a,m,b=[work_root/x for x in ['source','middle','target']]
    aid,mid,bid=[run(peer,'init',d)[0]['id'] for d in [a,m,b]]
    for data,ids in [(a,[mid,bid]),(m,[aid,bid]),(b,[aid,mid])]:
        for identity in ids:run(peer,'pair',data,identity)
    target=launch(peer,'serve-terminal-relay',b,'127.0.0.1:0',runtime);baddr=receive(target)['addresses'][0]
    middle=launch(peer,'serve-peer-relay',m,'127.0.0.1:0');maddr=receive(middle)['addresses'][0]
    run(peer,'grant-terminal',b,runtime,aid,session['id'],'write')
    bg=run(peer,'forward-allow',b,'target',cfg('target.json',dict(source=aid,middle=mid,session=session['id'],generation=session['generation'])),120000)[0]['grant']
    mg=run(peer,'forward-allow',m,'middle',cfg('middle.json',dict(source=aid,target=bid,target_hint=baddr,target_grant=bg,session=session['id'],generation=session['generation'])),120000)[0]['grant']
    writer=via(session,mg);assert receive(writer)['ok']
    counter=work_root/'effect';command=b'printf X >> effect\n'
    with mapping.open('r+b') as file:file.write(struct.pack('Q',1))
    def restore():
        time.sleep(duration)
        with mapping.open('r+b') as file:file.write(struct.pack('Q',0))
    timer=threading.Thread(target=restore);timer.start()
    reply=act(writer,{'op':'input','request':'21','bytes':list(command)});assert reply['ok']
    timer.join()
    observe_original_receipt(writer, counter)
    assert counter.read_bytes()==b'X'
    started=time.monotonic()
    if ending=='eof':writer.stdin.close();assert writer.wait(timeout=7)==0
    elif ending=='signal':
        stop(writer)
        resumed=via(session,mg,'resume');assert receive(resumed)['ok']
        observe_original_receipt(resumed, counter)
        assert act(resumed,{'op':'input','request':'21','bytes':list(command)})['ok']
        assert counter.read_bytes()==b'X'
        resumed.stdin.close();assert resumed.wait(timeout=7)==0
    else:raise ValueError('ending eof|signal')
    elapsed=time.monotonic()-started
    reclaimed()
    assert struct.unpack('QQQ',mapping.read_bytes())[1]>0
    print(json.dumps({'outage_s':duration,'ending':ending,'close_and_resume_s':round(elapsed,3),'all_slots_reclaimed':True,'effect_once':True}))
finally:
    for s in sessions:
        try:run(node,'request',runtime,json.dumps({'End':{'session':s['id'],'generation':s['generation']}}))
        except Exception:pass
    for p in reversed(children):
        try:stop(p)
        except Exception:
            if p.poll() is None:p.kill();p.wait(timeout=5)
